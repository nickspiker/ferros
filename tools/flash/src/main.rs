//! ferros-flash: the CLI over the library (lib.rs and its modules).
//!   ferros-flash guide [--release <url|dir>]   the walk thru for a person, every station in order (docs/FLASHER.md "The installer"): in Android over ADB, the bootloader and its unlock, Google's base, ferros on both slots, thru the door (backup, slots read back, carve, firmware, programs, status), the lock; each step said before it is done
//!   ferros-flash devices                       every device in fastboot on this computer, by product and serial (read only)
//!   ferros-flash getvar <name|all> [serial]    one bootloader variable, or all of them (read only)
//!   ferros-flash board <product> <out.vsf>     the built-in board manifest as its VSF document
//!   ferros-flash log show <run.log.vsf>        a run's records, rendered
//!   ferros-flash log report <run.log.vsf> <out.vsf>    the one document a person submits (the serial always blinded)
//!   ferros-flash log unpack <report.vsf> <out.log.vsf>    a received report's records back as a run log (tools/flash/reports.sh fetches them)
//!   ferros-flash log send [run.log.vsf]    that document sent to fgtw.org/report on a typed yes (the newest run when none is named)
//!   ferros-flash release verify <release.vsf>  a release checked against the ferros key, its files listed
//!   ferros-flash release make ...              (built with `publish`) a release signed with a key from keys/
//!   ferros-flash show  <head> <tail> <tail-lba> [block]
//!   ferros-flash carve <head> <tail> <tail-lba> <userdata-GiB> <out-dir> [block]
//!   ferros-flash uncarve <head> <tail> <tail-lba> <out-dir> [block]
//! `carve` writes <out-dir>/head.bin and tail.bin (the images with the new table), reads them back as a disk would, and prints the block ranges to write as `write <first-lba> <blocks>` lines, the primary's first.
//! `uncarve` the same for the carve undone (lib.rs `uncarve`: the ferros entry gone, userdata to the end, the count back), for giving a device back to Google's own table thru the door (`ferros-bridge door uncarve-check|uncarve-write`).
//! Every command that talks to a device keeps a run log (runlog.rs) from its first step, and a panic is logged before the tool ends.

use ferros_flash::board::Board;
use ferros_flash::release::Release;
use ferros_flash::runlog::{self, Ev, RunLog};
use ferros_flash::Gpt;
use std::io::{BufRead, Write};
use std::process::exit;
use std::sync::{Arc, Mutex};

const VERSION: &str = env!("CARGO_PKG_VERSION");

fn platform() -> String {
    format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH)
}

/// This run's log, once one is open: every way out names it and how to send it.
static RUN: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();

fn die(msg: impl core::fmt::Display) -> ! {
    eprintln!("ferros-flash: {msg}");
    if let Some(p) = RUN.get() {
        eprintln!(
            "This run's log is {}. To send it to the ferros developers: ferros-flash log send",
            p.display()
        );
    }
    exit(1)
}

fn read(path: &str) -> Vec<u8> {
    std::fs::read(path).unwrap_or_else(|e| die(format!("{path}: {e}")))
}

fn num(s: &str) -> u64 {
    s.parse()
        .unwrap_or_else(|_| die(format!("not a number: {s}")))
}

/// The run's log, shared with the panic hook so a crash still leaves its last words.
type Log = Arc<Mutex<RunLog>>;

fn open_log(what: &str) -> Log {
    let start = vsf::eagle_time_oscillations();
    let facts = Ev::info("start", "ferros-flash {} on {}: {}")
        .t(VERSION)
        .t(&platform())
        .t(what)
        .id("tool", VERSION)
        .id("platform", &platform());
    let l = RunLog::create(&runlog::default_dir(), start, facts)
        .unwrap_or_else(|e| die(format!("cannot keep a log: {e}")));
    eprintln!("ferros-flash: this run's log is {}", l.path().display());
    let _ = RUN.set(l.path().to_path_buf());
    let log = Arc::new(Mutex::new(l));
    let hook = log.clone();
    std::panic::set_hook(Box::new(move |p| {
        let at = p
            .location()
            .map(|l| format!("{}:{}", l.file(), l.line()))
            .unwrap_or_default();
        let msg = p
            .payload()
            .downcast_ref::<&str>()
            .map(|s| s.to_string())
            .or_else(|| p.payload().downcast_ref::<String>().cloned())
            .unwrap_or_default();
        if let Ok(mut l) = hook.lock() {
            let _ = l.append(
                &Ev::error("crash", "the tool crashed at {}: {}")
                    .t(&at)
                    .t(&msg),
            );
            eprintln!(
                "ferros-flash crashed ({msg} at {at}); the log is {}",
                l.path().display()
            );
        }
    }));
    log
}

fn note(log: &Log, ev: Ev) {
    if let Err(e) = log.lock().unwrap().append(&ev) {
        eprintln!("ferros-flash: the log could not be written: {e}");
    }
}

/// Say it, log it.
fn say(log: &Log, ev: Ev, words: &str) {
    println!("{words}");
    note(log, ev);
}

/// The erase warning, said once at the start before the run's one typed yes (the window says the same above its Install ferros).
const ERASE_WARNING: &str = "Installing erases the device: every app, photo and file on it goes. Copy off anything you want to keep, then type yes.";

fn ask(question: &str) -> bool {
    print!("{question} Type yes to go on: ");
    let _ = std::io::stdout().flush();
    let mut line = String::new();
    let _ = std::io::stdin().lock().read_line(&mut line);
    line.trim().eq_ignore_ascii_case("yes")
}

#[cfg(feature = "usb")]
mod phone {
    use super::*;
    use ferros_flash::adb;
    use ferros_flash::door::{Door, LinkDoor};
    use ferros_flash::factory::{self, Factory};
    use ferros_flash::fastboot::{Fastboot, LockYes};
    use ferros_flash::install::{self, Android, Bootloader, Lock, Report, Resume, Stop};
    use ferros_flash::usb::{self, Usb};

    /// The devices in fastboot with the product each answers; one a line.
    pub fn devices() {
        let found = usb::list().unwrap_or_else(|e| die(e));
        if found.is_empty() {
            println!("no device in fastboot on this computer");
        }
        for f in found {
            let product = Usb::open(&f)
                .ok()
                .and_then(|u| Fastboot::new(u, Board::akita()).getvar("product").ok())
                .unwrap_or_else(|| "?".into());
            println!(
                "{product}\t{}\tG#{:04X}:{:04X}\tbus A#{}",
                f.serial, f.vid, f.pid, f.bus
            );
        }
    }

    /// The one device to talk to: the serial asked for, else the only one there is.
    fn one(serial: Option<&str>) -> Result<usb::Found, String> {
        let found = usb::list()?;
        let mut m: Vec<_> = found
            .into_iter()
            .filter(|f| serial.is_none_or(|s| f.serial == s))
            .collect();
        match m.len() {
            0 => Err("no device in fastboot (plugged in, and in its bootloader: hold power and volume down)".into()),
            1 => Ok(m.remove(0)),
            _ => Err("more than one device in fastboot: name one by its serial".into()),
        }
    }

    pub fn getvar(name: &str, serial: Option<&str>) {
        let log = open_log("getvar");
        let f = one(serial).unwrap_or_else(|e| {
            note(&log, Ev::error("find", "{}").t(&e));
            die(e)
        });
        let mut fb = Fastboot::new(Usb::open(&f).unwrap_or_else(|e| die(e)), Board::akita());
        let lines = if name == "all" {
            fb.getvar_all()
        } else {
            fb.getvar(name).map(|v| vec![format!("{name}: {v}")])
        };
        match lines {
            Ok(ls) => {
                for l in &ls {
                    println!("{l}");
                }
                note(
                    &log,
                    Ev::info("getvar", "{} answered {} lines")
                        .t(name)
                        .n(ls.len() as u64)
                        .id("serial", &f.serial),
                );
            }
            Err(e) => {
                note(
                    &log,
                    Ev::error("getvar", "{}")
                        .t(&e.to_string())
                        .id("serial", &f.serial),
                );
                die(e)
            }
        }
    }

    /// The device in fastboot, opened: on Windows, Google's USB driver installed first when the device cannot be opened (driver.rs), with the person's yes.
    fn find(log: &Log) -> (usb::Found, Usb) {
        loop {
            let seen = usb::scan().unwrap_or_else(|e| die(e));
            let fastboot: Vec<_> = seen
                .iter()
                .filter_map(|s| {
                    if let usb::Seen::Fastboot(f) = s {
                        Some(f.clone())
                    } else {
                        None
                    }
                })
                .collect();
            let nodriver: Vec<_> = seen
                .iter()
                .filter_map(|s| {
                    if let usb::Seen::NoDriver { vid, pid, why } = s {
                        Some((*vid, *pid, why.clone()))
                    } else {
                        None
                    }
                })
                .collect();
            let other = seen.iter().any(|s| matches!(s, usb::Seen::Other { .. }));
            let ferros = seen.iter().any(|s| matches!(s, usb::Seen::Ferros { .. }));
            for (vid, pid, why) in &nodriver {
                note(
                    log,
                    Ev::warn("find", "a Google device this computer cannot open: {}")
                        .t(why)
                        .u("vid", *vid as u64)
                        .u("pid", *pid as u64),
                );
            }
            if fastboot.len() == 1 {
                let f = fastboot[0].clone();
                match Usb::open(&f) {
                    Ok(u) => {
                        note(
                            log,
                            Ev::info("find", "the bootloader opened")
                                .u("vid", f.vid as u64)
                                .u("pid", f.pid as u64),
                        );
                        return (f, u);
                    }
                    Err(e) => {
                        note(
                            log,
                            Ev::error("find", "the bootloader is there but cannot be opened: {}")
                                .t(&e)
                                .u("vid", f.vid as u64)
                                .u("pid", f.pid as u64),
                        );
                        if cfg!(windows) {
                            offer_driver(log, &e);
                            continue;
                        }
                        die(format!(
                            "the device's bootloader is there but cannot be opened: {e}"
                        ));
                    }
                }
            }
            let why = if fastboot.len() > 1 {
                "More than one device is in fastboot: leave one plugged in.".to_string()
            } else if let Some((_, _, why)) = nodriver.first() {
                if cfg!(windows) {
                    offer_driver(log, why);
                    continue;
                }
                format!("This computer sees the device but cannot open it ({why}). On Linux, reaching it without root needs a udev rule for USB vendor 18d1 (most distributions' android-udev package has it).")
            } else if other {
                "The device is plugged in but not in its bootloader. Power it off, then hold power and volume down until the bootloader screen shows.".to_string()
            } else if ferros {
                "The device plugged in is already running ferros.".to_string()
            } else {
                "No device found. Plug it in, in its bootloader (power it off, then hold power and volume down).".to_string()
            };
            note(log, Ev::warn("find", "{}").t(&why));
            println!("{why}");
            if !ask("Try again?") {
                die("stopped: no device");
            }
        }
    }

    /// Windows cannot open the device: offer Google's own USB driver, said in full first, installed only on a typed yes; then the person replugs and the search runs again.
    fn offer_driver(log: &Log, why: &str) {
        use ferros_flash::driver;
        println!();
        println!("Windows cannot open the device yet: it has no driver for it ({why}).");
        println!("ferros-flash can install Google's own USB driver for it:");
        println!(
            "  0. download it from Google: {} (A#{} bytes),",
            driver::URL,
            driver::SIZE
        );
        println!(
            "  1. check it is exactly the file Google published (SHA-256 {}),",
            driver::SHA256
        );
        println!("  2. install it with Windows' own pnputil, which asks you once for administrator rights.");
        println!("Nothing else is installed: no Android tools, no adb.");
        note(
            log,
            Ev::info("driver", "offered Google's USB driver")
                .id("url", driver::URL)
                .words("why", why),
        );
        if !ask("Install Google's USB driver?") {
            note(
                log,
                Ev::info("driver", "the person chose not to install it"),
            );
            println!("{}", driver::BY_HAND);
            die("stopped: no driver");
        }
        let r = driver::install(
            |url| {
                let r = ureq::get(url).call().map_err(|e| e.to_string())?;
                let mut b = Vec::new();
                std::io::Read::read_to_end(&mut r.into_reader(), &mut b)
                    .map_err(|e| e.to_string())?;
                Ok(b)
            },
            |st| {
                println!(
                    "  {} {}: {}",
                    if st.ok { "done" } else { "FAILED" },
                    st.what,
                    st.words
                );
                let ev = if st.ok {
                    Ev::info("driver", "{}: {}")
                } else {
                    Ev::error("driver", "{}: {}")
                };
                note(log, ev.t(st.what).t(&st.words).flag("ok", st.ok));
            },
        );
        match r {
            Ok(()) => {
                say(
                    log,
                    Ev::info("driver", "installed; asked the person to replug"),
                    "Google's USB driver is installed. Unplug the device and plug it back in.",
                );
                print!("Then press Enter: ");
                let _ = std::io::stdout().flush();
                let mut line = String::new();
                let _ = std::io::stdin().lock().read_line(&mut line);
            }
            Err(e) => {
                println!("Google's USB driver could not be installed: {e}");
                println!("{}", driver::BY_HAND);
                die("stopped: no driver");
            }
        }
    }

    /// The station's words and records: each record to the run's log, progress as a percentage on one line.
    struct Cli {
        log: Log,
        last: (String, u64),
    }

    impl Report for Cli {
        fn ev(&mut self, ev: Ev) {
            note(&self.log, ev);
        }
        fn progress(&mut self, what: &str, done: u64, total: u64) {
            let pct = if total == 0 { 100 } else { done * 100 / total };
            if (what.to_string(), pct) != self.last {
                print!("\r  {what}: {pct}%   ");
                let _ = std::io::stdout().flush();
                if done >= total {
                    println!();
                }
                self.last = (what.to_string(), pct);
            }
        }
    }

    /// A station's stop: said, logged, and the run ends (its log offered).
    fn stopped(cli: &mut Cli, s: Stop) -> ! {
        note(&cli.log, Ev::error("stop", "{}").t(&s.to_string()));
        println!();
        println!("Stopped: {s}");
        offer_send(&cli.log);
        exit(1)
    }

    fn offer_send(log: &Log) {
        let path = log.lock().unwrap().path().to_path_buf();
        println!();
        send(&path);
    }

    /// The release the guide installs from: `--release <url or staged dir>`, else get.ferros.org.
    fn release_base(args: &[String]) -> String {
        args.iter().position(|a| a == "--release").and_then(|i| args.get(i + 1)).cloned().unwrap_or_else(|| ferros_flash::release::HOST.to_string())
    }

    /// The name this computer gives itself on the device's Allow prompt.
    fn computer_name() -> String {
        let host = std::env::var("COMPUTERNAME").or_else(|_| std::env::var("HOSTNAME")).unwrap_or_else(|_| "computer".into());
        format!("ferros-flash@{host}")
    }

    /// Station 0, in Android: debugging, the Allow prompt, the facts; ready, the device goes to its bootloader.
    fn in_android(cli: &mut Cli, release: &Release, adb: Option<usb::Found>) -> bool {
        let Some(f) = adb else {
            let out = Android::DebuggingOff;
            note(&cli.log, Ev::warn("android", "a Pixel in Android with no ADB interface"));
            println!("{}", out.words(release));
            return false;
        };
        let key = adb::Key::load_or_make(&runlog::tool_dir().join("adb.key.vsf")).unwrap_or_else(|e| stopped(cli, Stop::Computer(e)));
        let log = cli.log.clone();
        let u = Usb::open_noting(&f, &mut |ev| note(&log, ev)).unwrap_or_else(|e| stopped(cli, e.stop("android")));
        let mut r = Cli { log: cli.log.clone(), last: Default::default() };
        // Each CLI run is the person's own go: never a refusal remembered from an earlier one, so the bootloader is asked every time.
        let out = install::android(u, &key, &computer_name(), release, false, || println!("The device is asking \"Allow USB debugging?\": tap Allow (tick \"Always allow from this computer\")."), &mut r)
            .unwrap_or_else(|s| stopped(cli, s));
        println!("{}", out.words(release));
        match out {
            Android::Ready { .. } => {
                println!("The device is restarting into its bootloader.");
                true
            }
            Android::UnlockOff { .. } => {
                for l in install::FIRST_STEP {
                    println!("  {l}");
                }
                false
            }
            _ => false,
        }
    }

    /// The device in fastboot, opened, named, and its lock read; locked, the unlock walkthrough. Returns the client and the serial, or None when the person must do something first.
    fn at_bootloader(cli: &mut Cli) -> Option<(Fastboot<Usb>, String)> {
        let (f, u) = find(&cli.log);
        let mut fb = Fastboot::new(u, Board::akita());
        let mut r = Cli { log: cli.log.clone(), last: Default::default() };
        match install::bootloader(&mut fb, &f.serial, &mut r).unwrap_or_else(|s| stopped(cli, s)) {
            Bootloader::NotABoard { product } => stopped(cli, Stop::Mismatch { step: "name", why: format!("this device answers `{product}`: ferros runs on the Pixel 8a (akita) and the Pixel 8 Pro (husky) only; nothing was written") }),
            Bootloader::Unlocked { board } => {
                println!("This is a {} ({}), serial {}. Its bootloader is unlocked.", board.model, board.product, f.serial);
                for t in &board.traps {
                    println!("  Note: {t}");
                }
                Some((fb, f.serial))
            }
            Bootloader::Locked { board, able: false } => {
                say(&cli.log, Ev::warn("lock", "the bootloader says unlocking is not allowed"), &install::refused_words(&board.model));
                None
            }
            Bootloader::Locked { board, able: true } => {
                println!("This is a {}. Its bootloader is locked.", board.model);
                // The yes was the run's own, typed at its start under the erase warning (`guide`): the request goes now, and the device asks on its own screen.
                println!("Sending the unlock request.");
                println!("{}", install::UNLOCK_ASKS);
                note(&cli.log, Ev::info("lock", "sent flashing unlock"));
                fb.unlock().unwrap_or_else(|e| stopped(cli, Stop::Phone { step: "lock", why: e.to_string() }));
                if fb.unlocked().unwrap_or(false) {
                    say(&cli.log, Ev::info("lock", "unlocked"), "Unlocked. The device erased itself.");
                    Some((fb, f.serial))
                } else {
                    say(&cli.log, Ev::info("lock", "still locked after the request"), "The device is still locked (the request was declined on its screen). Run this again when you want to go on.");
                    None
                }
            }
        }
    }

    /// The walk thru, every station in order, each said before it is done; a stop ends the run and offers its log.
    pub fn guide(args: &[String]) {
        let log = open_log("guide");
        let mut cli = Cli { log: log.clone(), last: Default::default() };
        println!("ferros-flash {VERSION}: put ferros on a Pixel.");
        println!("It unlocks the device's bootloader, puts Google's base and ferros on it, and locks it back to ferros; the device asks you itself before it unlocks and before it locks.");
        println!("Everything this run does is kept in the log named above; you can send it to us at any point (ferros-flash log send).");
        let base_url = release_base(args);
        let release = ferros_flash::release::fetch(&base_url).unwrap_or_else(|e| stopped(&mut cli, Stop::Computer(format!("the release at {base_url}: {e}"))));
        let mut ev = Ev::info("release", "the release from {}: {}, commit {}").t(&base_url).t(&release.channel).t(&hex(&release.commit)).commit("commit", &release.commit);
        // The number, typed, so a later run here can name a device's commit by it (runlog `releases_known`).
        if let Some(n) = release.ordinal {
            ev = ev.u("ordinal", n);
        }
        note(&log, ev);
        println!();
        // The one typed yes of the run (the owner, 2026-12-05 night: "they already started the installer, they have been warned"): it covers the erase, the install and the lock; the device's own screen still asks before the unlock and the lock.
        // Before it, what the download costs and whether this computer has the room (the device not named yet: the larger of the release's bases), so nothing is erased for a download that cannot land.
        println!("{ERASE_WARNING}");
        if let Some(w) = install::space_words(&release, None) {
            println!("{w}");
        }
        install::space_check(&release, None, &mut cli).unwrap_or_else(|s| stopped(&mut cli, s));
        print!("Erase and install? Type yes to go on: ");
        let _ = std::io::stdout().flush();
        let mut line = String::new();
        let _ = std::io::stdin().lock().read_line(&mut line);
        let Some(yes) = LockYes::typed(&line) else {
            say(&log, Ev::info("consent", "the person chose not to install"), "Stopped. Nothing was written.");
            offer_send(&log);
            return;
        };
        note(&log, Ev::info("consent", "the person typed yes: erase and install").flag("erase", true));
        println!();

        // A device already running ferros: where it stands in the install.
        let seen = usb::scan().unwrap_or_else(|e| stopped(&mut cli, Stop::Computer(e)));
        if seen.iter().any(|s| matches!(s, usb::Seen::Ferros { .. })) {
            return from_ferros(&mut cli, &release, &base_url, board_arg(args), "", None, yes);
        }

        say(&log, Ev::info("find", "looking for a device"), "Step 0: the device. In Android with USB debugging on, or already in its bootloader, plugged in.");
        let android = seen.iter().find_map(|s| match s {
            usb::Seen::Other { adb, .. } => Some(adb.clone()),
            _ => None,
        });
        if let Some(adb) = android {
            if !in_android(&mut cli, &release, adb) {
                offer_send(&log);
                return;
            }
            usb::wait_fastboot("", install::COME_BACK).unwrap_or_else(|why| stopped(&mut cli, Stop::Gone { step: "android", why }));
        }
        println!();
        println!("Step 1: the bootloader.");
        let Some((fb, serial)) = at_bootloader(&mut cli) else {
            offer_send(&log);
            return;
        };
        let board = fb.board.clone();
        let base = install::base_of(&release, &board).cloned().unwrap_or_else(|s| stopped(&mut cli, s));

        println!();
        println!("Step 2: what will be done. ferros replaces Android entirely.");
        println!("  Google's factory image for {} ({}, A#{} MiB) is downloaded from Google and checked against the SHA-256 Google publishes.", board.model, base.build.to_uppercase(), base.size >> 20);
        println!("  Its bootloader, radio and the parts ferros reads from it go on the device; then the ferros key and ferros itself, on both boot slots.");
        println!("  ferros starts, and the device's own calibration (persist, efs and the rest) is copied to this computer before anything else changes.");
        println!("  userdata shrinks to A#{} MiB and a new partition, ferros, takes the rest of the flash.", board.userdata_floor >> 20);
        println!("  Last, the lock, which you confirm on the device.");

        println!();
        println!("Step 3: Google's factory image.");
        let (path, how) = factory::fetch(&base, &factory::cache_dir(), &mut |stage, d, t| cli.progress(if stage == 0 { "downloading from Google" } else { "checking it" }, d, t)).unwrap_or_else(|e| stopped(&mut cli, Stop::Computer(e)));
        note(&log, Ev::info("base", "Google's factory image ({:?}) at {}").t(&format!("{how:?}")).t(&path.display().to_string()).id("build", &base.build).u("bytes", base.size));
        let mut f = Factory::open(&path).unwrap_or_else(|e| stopped(&mut cli, Stop::Computer(e)));
        let mut reopen = || -> Result<Fastboot<Usb>, String> {
            let found = usb::wait_fastboot(&serial, install::COME_BACK)?;
            Ok(Fastboot::new(Usb::open(&found)?, Board::akita()))
        };
        let mut r = Cli { log: log.clone(), last: Default::default() };
        let (fb, done) = install::base(fb, &mut reopen, &mut f, &release, &base_url, &mut r).unwrap_or_else(|s| stopped(&mut cli, s));
        say(&log, Ev::info("base", "the base is on"), &format!("The base is on: bootloader {}, radio {}.", done.bootloader, done.baseband));

        println!();
        println!("Step 4: ferros on both boot slots, then it starts.");
        install::ferros(fb, &release, &base_url, &mut r).unwrap_or_else(|s| stopped(&mut cli, s));
        from_ferros(&mut cli, &release, &base_url, Some(board), &serial, Some(&mut f), yes);
    }

    /// `--board <product>`: the board of a device found already running ferros, needed only when its door does not name it (a kernel from before 2026-12-04).
    fn board_arg(args: &[String]) -> Option<Board> {
        args.iter().position(|a| a == "--board").and_then(|i| args.get(i + 1)).and_then(|p| Board::for_product(p))
    }

    /// The stations thru the door, from wherever the device stands; the board the door names, else the one the run knows (`--board`, or the bootloader's).
    fn from_ferros(cli: &mut Cli, release: &Release, base_url: &str, known: Option<Board>, serial: &str, given: Option<&mut Factory>, yes: LockYes) {
        let log = cli.log.clone();
        let mut r = Cli { log: log.clone(), last: Default::default() };
        println!();
        println!("Waiting for ferros on USB.");
        usb::wait_ferros(install::COME_BACK * 2).unwrap_or_else(|why| stopped(cli, Stop::Gone { step: "door", why }));
        let mut door = LinkDoor::open().unwrap_or_else(|e| stopped(cli, install::door_stop("door")(e)));
        let st = door.state().unwrap_or_else(|e| stopped(cli, install::door_stop("door")(e)));
        let mut ev = Ev::info("door", "the install door: {}").t(&st.words).flag("open", st.open).flag("ferros_partition", st.ferros_partition).flag("vault", st.vault).flag("init", st.init);
        if let Some(b) = &st.board {
            ev = ev.id("product", &b.product);
        }
        note(&log, ev);
        let board = st.board.clone().or(known).unwrap_or_else(|| stopped(cli, Stop::Mismatch { step: "door", why: "this device's door does not name its board: name it with --board akita or --board husky".into() }));
        let board = &board;
        let at = install::resume(&st);
        match at {
            Resume::Installed => {
                say(&log, Ev::info("door", "the device is installed"), &format!("This device runs ferros and is installed ({}).", st.words));
                return lock_step(cli, release, board, &mut door, yes);
            }
            Resume::NoVault => stopped(cli, Stop::Mismatch { step: "door", why: format!("the device has its ferros partition but no vault open ({}): restart it and run this again", st.words) }),
            Resume::Backup | Resume::Firmware => {}
        }
        // Google's image is needed again for the firmware: the one this run opened, else the cached file checked again.
        let mut opened;
        let f: &mut Factory = match given {
            Some(f) => f,
            None => {
                let base = install::base_of(release, board).cloned().unwrap_or_else(|s| stopped(cli, s));
                let (path, _) = factory::fetch(&base, &factory::cache_dir(), &mut |stage, d, t| r.progress(if stage == 0 { "downloading from Google" } else { "checking Google's file" }, d, t)).unwrap_or_else(|e| stopped(cli, Stop::Computer(e)));
                opened = Factory::open(&path).unwrap_or_else(|e| stopped(cli, Stop::Computer(e)));
                &mut opened
            }
        };
        let persist = match at {
            Resume::Installed | Resume::NoVault => unreachable!("answered above"),
            Resume::Backup => {
                println!();
                println!("Step 5: the device's own calibration, copied to this computer.");
                let (b, persist) = install::backup(&mut door, board, serial, &install::backup_dir(), &mut r).unwrap_or_else(|s| stopped(cli, s));
                say(&log, Ev::info("backup", "kept"), &format!("Kept: {} (A#{} partitions). Keep this file: it is the only copy of the device's calibration off the device.", b.path.display(), b.parts.len()));
                println!("Step 6: both boot slots read back.");
                install::check_slots(&mut door, release, board, &mut r).unwrap_or_else(|s| stopped(cli, s));
                println!("Step 7: the carve: userdata shrinks, ferros takes the rest.");
                let c = install::carve(&mut door, board, &mut r).unwrap_or_else(|s| stopped(cli, s));
                say(&log, Ev::info("carve", "carved"), &format!("Carved: ferros is LBA A#{}..=A#{}. The device restarts and makes its vault.", c.ferros_first, c.ferros_last));
                drop(door);
                usb::wait_ferros(install::COME_BACK * 2).unwrap_or_else(|why| stopped(cli, Stop::Gone { step: "carve", why }));
                door = LinkDoor::open().unwrap_or_else(|e| stopped(cli, install::door_stop("door")(e)));
                persist
            }
            Resume::Firmware => {
                let p = install::latest_backup(&install::backup_dir(), &board.product).unwrap_or_else(|| stopped(cli, Stop::Computer("no backup of this device on this computer: its calibration is needed for the sensors".into())));
                let parts = install::read_backup(&std::fs::read(&p).unwrap_or_else(|e| stopped(cli, Stop::Computer(format!("{}: {e}", p.display()))))).unwrap_or_else(|e| stopped(cli, Stop::Computer(e)));
                note(&log, Ev::info("backup", "persist from {}").t(&p.display().to_string()));
                parts.into_iter().find(|(n, _)| n == "persist").map(|(_, b)| b).unwrap_or_else(|| stopped(cli, Stop::Computer(format!("{} holds no persist", p.display()))))
            }
        };
        println!("Step 8: the firmware ferros takes from Google's image and the device's calibration, into its vault.");
        let n = install::ingest(&mut door, f, board, &persist, &mut r).unwrap_or_else(|s| stopped(cli, s));
        say(&log, Ev::info("firmware", "stored"), &format!("Stored A#{n} pieces."));
        let n = install::values(&mut door, release, base_url, board, &mut r).unwrap_or_else(|s| stopped(cli, s));
        say(&log, Ev::info("values", "stored"), &if n == 0 { "This release carries no board values for this device.".to_string() } else { format!("The release's A#{n} board values are in the vault.") });
        println!("Step 9: ferros's programs, into its vault.");
        let n = install::capsules(&mut door, release, base_url, board, &mut r).unwrap_or_else(|s| stopped(cli, s));
        say(&log, Ev::info("capsules", "stored"), &format!("Stored and sealed A#{n} programs."));
        let procs = install::status(&mut door, &mut r).unwrap_or_else(|s| stopped(cli, s));
        println!("The device's programs:");
        for p in &procs {
            println!("  {} {}{}", p.name, p.state.words(), if p.kist { " (a kist)" } else { "" });
        }
        lock_step(cli, release, board, &mut door, yes);
    }

    /// The lock: said in full and sent from the bootloader on the run's one yes, with how to answer the device's own screen.
    fn lock_step(cli: &mut Cli, release: &Release, board: &Board, door: &mut LinkDoor, yes: LockYes) {
        let log = cli.log.clone();
        println!();
        println!("Step 10: the lock.");
        if release.find(ferros_flash::release::Role::Vbmeta, &board.product, "").is_none() {
            say(&log, Ev::warn("lock", "the release has no ferros vbmeta: not offered"), "This release cannot lock the device yet (it carries no ferros-signed vbmeta for this build), so it stays unlocked. That is all for now.");
            offer_send(&log);
            return;
        }
        // No second yes: the run's own, typed at its start, is the go (the owner's road ships locked); the device's own screen asks before it locks.
        println!("{}", install::LOCK_WORDS);
        door.reboot_bootloader().unwrap_or_else(|e| stopped(cli, install::door_stop("lock")(e)));
        let found = usb::wait_fastboot("", install::COME_BACK).unwrap_or_else(|why| stopped(cli, Stop::Gone { step: "lock", why }));
        let mut fb = Fastboot::new(Usb::open(&found).unwrap_or_else(|e| stopped(cli, Stop::Phone { step: "lock", why: e })), board.clone());
        let mut r = Cli { log: log.clone(), last: Default::default() };
        println!("{}", install::LOCK_ASKS);
        match install::lock(&mut fb, release, yes, &mut r).unwrap_or_else(|s| stopped(cli, s)) {
            Lock::Locked => say(&log, Ev::info("lock", "locked"), "Locked. The device starts ferros, and only ferros."),
            Lock::StillUnlocked => say(&log, Ev::info("lock", "still unlocked"), "Still unlocked (declined on the device's screen). The device runs ferros unlocked; run this again to lock it."),
            Lock::NotReady(why) => say(&log, Ev::warn("lock", "not ready"), &why),
        }
        let _ = fb.reboot();
        offer_send(&log);
    }
}

fn log_cmd(a: &[String]) {
    match (a.get(2).map(String::as_str), a.get(3)) {
        (Some("show"), Some(p)) => {
            let bytes = read(p);
            let (recs, whole) = runlog::read(&bytes);
            for r in &recs {
                let lvl = match r.level {
                    4 => "error",
                    3 => "warn",
                    _ => "info",
                };
                println!("{:016x} {lvl:<5} {:<10} {}", r.osc, r.step, r.msg);
            }
            if whole < bytes.len() {
                println!(
                    "(the last A#{} bytes are a record cut short: the run ended mid-write)",
                    bytes.len() - whole
                );
            }
        }
        (Some("report"), Some(p)) => {
            let out = a
                .get(4)
                .unwrap_or_else(|| die("log report <run.log.vsf> <out.vsf>"));
            let doc = runlog::report(
                &read(p),
                &format!("ferros-flash {VERSION} {}", platform()),
                vsf::eagle_time_oscillations(),
            )
            .unwrap_or_else(|e| die(e));
            std::fs::write(out, &doc).unwrap_or_else(|e| die(format!("{out}: {e}")));
            println!(
                "{out}: A#{} bytes, the device's serial replaced by a 32-bit keyed hash",
                doc.len()
            );
        }
        (Some("unpack"), Some(p)) => {
            let out = a.get(4).unwrap_or_else(|| die("log unpack <report.vsf> <out.log.vsf>"));
            let run = runlog::unpack(&read(p)).unwrap_or_else(|e| die(e));
            std::fs::write(out, &run).unwrap_or_else(|e| die(format!("{out}: {e}")));
            println!("{out}: A#{} records", runlog::read(&run).0.len());
        }
        (Some("send"), _) => {
            let path = match a.get(3) {
                Some(p) => std::path::PathBuf::from(p),
                None => runlog::newest(&runlog::default_dir()).unwrap_or_else(|| die("no run on this computer to send")),
            };
            send(&path);
        }
        // The device's own log thru its door (a person attested on it), kept beside the runs (devlog.rs): the window's "Save device log".
        #[cfg(feature = "usb")]
        (Some("device"), n) => {
            let n = n.map(|n| n.parse::<u32>().unwrap_or_else(|_| die("log device [entries]"))).unwrap_or(ferros_flash::devlog::ENTRIES);
            let mut door = ferros_flash::door::LinkDoor::open().unwrap_or_else(|e| match e {
                ferros_flash::door::DoorError::Said(why) => die(why),
                ferros_flash::door::DoorError::Silent(secs) => die(format!("no ferros device answered in A#{secs} s")),
            });
            let s = ferros_flash::devlog::save(&mut door, &runlog::default_dir(), n, vsf::eagle_time_oscillations()).unwrap_or_else(|e| die(e));
            println!("{}: the device's log, A#{} bytes (`ferros-bridge log-render` shows it)", s.path.display(), s.size);
        }
        _ => die("log show <run.log.vsf> | log report <run.log.vsf> <out.vsf> | log send [run.log.vsf] | log device [entries]"),
    }
}

/// A run's report sent to fgtw.org, only on the person's typed yes, said in full first; the consent and the answer are added to that run's own log.
/// One yes or no (the owner, 2026-12-05: "it's the whole thing or no log"): the whole run, once, at its end, or nothing.
fn send(path: &std::path::Path) {
    let run = std::fs::read(path).unwrap_or_else(|e| die(format!("{}: {e}", path.display())));
    let (recs, _) = runlog::read(&run);
    let doc = runlog::report(
        &run,
        &format!("ferros-flash {VERSION} {}", platform()),
        vsf::eagle_time_oscillations(),
    )
    .unwrap_or_else(|e| die(e));
    println!("Send this whole run's log to the ferros developers?");
    println!("  The whole run, once: one document of A#{} bytes to {}, A#{} records of what the tool did and what the device answered.", doc.len(), runlog::REPORT_URL, recs.len());
    println!("  No handle, key, location or file of yours; the device's serial becomes a 32-bit hash.");
    println!("  fgtw.org deletes it after 32 days and never keeps your computer's address. `ferros-flash log show {}` shows every line of it.", path.display());
    if !ask("Send it?") {
        if let Ok(mut l) = runlog::RunLog::append_to(path) {
            let _ = l.append(&Ev::info("send", "the person chose not to send this run's log").flag("send", false));
        }
        println!(
            "Not sent. You can send it later: ferros-flash log send {}",
            path.display()
        );
        return;
    }
    let mut log = runlog::RunLog::append_to(path).ok();
    if let Some(l) = log.as_mut() {
        let _ = l.append(
            &Ev::info("send", "the person chose to send this run's log")
                .u("bytes", doc.len() as u64)
                .flag("send", true),
        );
    }
    let answer = post(runlog::REPORT_URL, &doc).and_then(|b| runlog::reply(&b));
    match answer {
        Ok(h) => {
            println!("Sent. Its name at fgtw.org is {}; quote it to us.", hex(&h));
            if let Some(l) = log.as_mut() {
                let _ = l.append(&Ev::info("send", "fgtw.org took it").hash("report", &h));
            }
        }
        Err(e) => {
            println!(
                "Not sent: {e}. The log stays on this computer at {}.",
                path.display()
            );
            if let Some(l) = log.as_mut() {
                let _ = l.append(&Ev::error("send", "not sent: {}").t(&e));
            }
        }
    }
}

/// One POST of VSF bytes over HTTPS (rustls, the web's roots), its answer's bytes.
fn post(url: &str, body: &[u8]) -> Result<Vec<u8>, String> {
    let r = ureq::post(url)
        .set("Content-Type", "application/octet-stream")
        .send_bytes(body)
        .map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    std::io::Read::read_to_end(&mut r.into_reader(), &mut out).map_err(|e| e.to_string())?;
    Ok(out)
}

/// The kernel of a boot image as the bootloader runs it: the image's header (version 4, tools/mkimg: "ANDROID!", the kernel's size at byte 8, the kernel from byte 4096) and the LZ4 legacy frame inside (the magic G#184C2102, then blocks, each its compressed size and an LZ4 block of at most 2^23 bytes opened).
/// Every length is the file's own word, so each is checked against what the file holds before it is used: a short or foreign file answers why, never a slice out of range.
fn boot_kernel(image: &[u8]) -> Result<Vec<u8>, String> {
    const HEADER: usize = 1 << 12;
    const BLOCK: usize = 1 << 23;
    if image.len() < HEADER || &image[..8] != b"ANDROID!" {
        return Err("not a boot image (no ANDROID! header)".into());
    }
    let size = u32::from_le_bytes(image[8..12].try_into().unwrap()) as usize;
    let Some(frame) = image.get(HEADER..HEADER + size) else { return Err(format!("its header names a kernel of A#{size} bytes, more than the file holds")) };
    if frame.len() < 4 || frame[..4] != 0x184C_2102u32.to_le_bytes() {
        return Err("its kernel is not an LZ4 legacy frame".into());
    }
    let mut out = Vec::new();
    let mut at = 4;
    while at < frame.len() {
        let Some(word) = frame.get(at..at + 4) else { return Err("its kernel's frame ends inside a block's size".into()) };
        let n = u32::from_le_bytes(word.try_into().unwrap()) as usize;
        let Some(block) = frame.get(at + 4..at + 4 + n) else { return Err("its kernel's frame ends inside a block".into()) };
        out.extend_from_slice(&lz4_flex::block::decompress(block, BLOCK).map_err(|e| format!("its kernel's frame does not open: {e}"))?);
        at += 4 + n;
    }
    Ok(out)
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn release_cmd(a: &[String]) {
    match a.get(2).map(String::as_str) {
        Some("verify") if a.len() >= 4 => {
            let r = Release::read(&read(&a[3])).unwrap_or_else(|e| die(e));
            let ordinal = if r.ordinal.is_some() { ferros_flash::update::version(&r) } else { "none (published before the field)".into() };
            println!("channel {}, commit {}, ordinal {ordinal}", r.channel, hex(&r.commit));
            for f in &r.artefacts {
                println!(
                    "  {:?}\t{}\t{}\t{}\tA#{}\t{}{}",
                    f.role,
                    f.name,
                    f.board,
                    f.platform,
                    f.size,
                    f.file_name(),
                    f.built.map_or(String::new(), |c| format!("\tbuilt at {}", hex(&c)))
                );
            }
            for b in &r.bases {
                println!("  base\t{}\t{}\tA#{}\t{}\tSHA-256 {}", b.board, b.build, b.size, b.url, hex(&b.sha256));
            }
            for v in &r.values {
                println!("  value\t{}\t{}\tA#{}\t{}", v.name, v.board, v.size, v.file_name());
            }
            if r.values.is_empty() {
                println!("  no board values");
            }
        }
        // The next release's ordinal (publish.sh): the one published at `base` plus one, printed as A#n; a release there that carries none, or no release reachable, is a refusal, and the publisher names it (FERROS_FLASH_ORDINAL).
        Some("next-ordinal") if a.len() >= 4 => {
            let r = ferros_flash::release::fetch(&a[3]).unwrap_or_else(|e| die(format!("the published release at {}: {e}", a[3])));
            match r.ordinal {
                Some(n) => println!("A#{}", n + 1),
                None => die(format!("the release published at {} carries no ordinal (published before the field, commit {}): name this one's with FERROS_FLASH_ORDINAL", a[3], hex(&r.commit))),
            }
        }
        #[cfg(feature = "publish")]
        Some("make") => publish::make(&a[3..]),
        #[cfg(feature = "publish")]
        Some("bundle") if a.len() >= 4 => publish::bundle(&a[3]),
        _ => die("release verify <release.vsf> | release next-ordinal <base> | release make | release bundle <key.vsf> (the last two built with --features publish)"),
    }
}

#[cfg(feature = "publish")]
mod publish {
    use super::*;
    use ferros_flash::release::{Artefact, Role};

    /// `release make --channel <c> --commit <hex40> --ordinal <A#n> --key <key.vsf> --out <release.vsf> --file <role> <board|-> <platform|-> <name> <path> ... --built <board> <hex40> ... --base <board> <build> <url> <sha256 hex> <size> ... --values <board> <directory> ...`
    /// Each file is hashed here and copied to `<out dir>/<blake3 hex>`, the name the host serves it under.
    /// `--values`: a board's values (release.rs `values_dir`: one file a value, its name the vault name), each hashed and copied the same way; a directory that is absent or empty gives the board none, said here. The board `-` is every board (the kernel's own values, ferros_kist::system `VALUE_NAMES`: the time zones).
    pub fn make(a: &[String]) {
        // A git commit, the full 40 hex digits: the release's own, and each boot image's.
        fn commit_of(h: &str, what: &str) -> [u8; 20] {
            // WHY: the argument is the publisher's typing; slicing it two bytes at a time needs 40 ASCII bytes, and anything else is refused by name rather than by a panic.
            if h.len() != 40 || !h.is_ascii() {
                die(format!("{what} {h}: the full 40 hex git SHA-1"));
            }
            core::array::from_fn(|k| u8::from_str_radix(&h[2 * k..2 * k + 2], 16).unwrap_or_else(|_| die(format!("{what} {h}: the full 40 hex git SHA-1"))))
        }
        let (mut channel, mut commit, mut ordinal, mut key, mut out) = (None, None, None, None, None);
        let mut files = Vec::new();
        let mut bases = Vec::new();
        let mut built: Vec<(String, [u8; 20])> = Vec::new();
        let mut value_dirs: Vec<(String, String)> = Vec::new();
        let mut i = 0;
        while i < a.len() {
            match a[i].as_str() {
                "--channel" => channel = a.get(i + 1).cloned(),
                "--commit" => commit = a.get(i + 1).cloned(),
                "--ordinal" => ordinal = a.get(i + 1).map(|n| num(n.strip_prefix("A#").unwrap_or(n))),
                "--key" => key = a.get(i + 1).cloned(),
                "--out" => out = a.get(i + 1).cloned(),
                "--file" if i + 5 < a.len() => {
                    files.push(a[i + 1..i + 6].to_vec());
                    i += 6;
                    continue;
                }
                // The commit a board's boot image was built at (publish.sh: FERROS_FLASH_BOOT_<BOARD>_COMMIT, or its production-<commit> directory), set on that board's boot artefact as `built`.
                "--built" if i + 2 < a.len() => {
                    built.push((a[i + 1].clone(), commit_of(&a[i + 2], "--built")));
                    i += 3;
                    continue;
                }
                "--values" if i + 2 < a.len() => {
                    // `-` for the board, as `--file` has it: a value every board carries (release.rs `values_for`: an empty board).
                    value_dirs.push((if a[i + 1] == "-" { String::new() } else { a[i + 1].clone() }, a[i + 2].clone()));
                    i += 3;
                    continue;
                }
                "--base" if i + 5 < a.len() => {
                    let sha: Vec<u8> = (0..32)
                        .map(|k| u8::from_str_radix(a[i + 4].get(2 * k..2 * k + 2).unwrap_or("zz"), 16).unwrap_or_else(|_| die("--base: the SHA-256 is 64 hex digits")))
                        .collect();
                    bases.push(ferros_flash::release::Base {
                        board: a[i + 1].clone(),
                        build: a[i + 2].to_ascii_lowercase(),
                        url: a[i + 3].clone(),
                        sha256: sha.try_into().unwrap(),
                        size: num(&a[i + 5]),
                    });
                    i += 6;
                    continue;
                }
                x => die(format!("release make: `{x}`?")),
            }
            i += 2;
        }
        let (Some(channel), Some(commit), Some(ordinal), Some(key), Some(out)) = (channel, commit, ordinal, key, out)
        else {
            die("release make needs --channel --commit --ordinal --key --out")
        };
        let commit = commit_of(&commit, "--commit");
        let dir = std::path::Path::new(&out)
            .parent()
            .map(|p| p.to_path_buf())
            .unwrap_or_default();
        let mut artefacts = Vec::new();
        // Each artefact's source path, beside it, for the `--built` check.
        let mut paths: Vec<String> = Vec::new();
        for f in files {
            let role = match f[0].as_str() {
                "tool" => Role::Tool,
                "board" => Role::Board,
                "boot" => Role::Boot,
                "capsule" => Role::Capsule,
                "avbkey" => Role::AvbKey,
                "logo" => Role::Logo,
                "vbmeta" => Role::Vbmeta,
                r => die(format!("role `{r}`?")),
            };
            let bytes = read(&f[4]);
            // A capsule a production kernel would refuse never goes into a release (ferros_kist::native: native code only when the ferros key signed it).
            if role == Role::Capsule {
                if let Err(why) = ferros_flash::release::capsule_of(&bytes) {
                    die(format!("{}: {why}", f[4]));
                }
            }
            let dash = |s: &str| {
                if s == "-" {
                    String::new()
                } else {
                    s.to_string()
                }
            };
            let art = Artefact {
                role,
                board: dash(&f[1]),
                platform: dash(&f[2]),
                name: f[3].clone(),
                size: bytes.len() as u64,
                blake3: *blake3::hash(&bytes).as_bytes(),
                built: None,
            };
            let to = dir.join(art.file_name());
            std::fs::write(&to, &bytes).unwrap_or_else(|e| die(format!("{}: {e}", to.display())));
            println!("{}\t{}", art.file_name(), art.name);
            artefacts.push(art);
            paths.push(f[4].clone());
        }
        // Each named commit checked against the image itself: a production kernel stamps its commit's 20 bytes into its image (kernel build.rs, update.rs `COMMIT`), so an image not carrying them was built at another commit (a directory named wrong), and the publish stops.
        for (board, c) in &built {
            let Some((f, path)) = artefacts.iter_mut().zip(&paths).find(|(f, _)| f.role == Role::Boot && &f.board == board) else { die(format!("--built {board}: the release has no boot image for {board}")) };
            // The boot image holds the kernel as an LZ4 legacy frame (tools/mkimg), so the stamp is looked for in the kernel opened, not in the image's bytes: until 2026-12-08 the image itself was searched, which found the stamp only while the compressor happened to leave those 20 bytes as literals (release 8a0ed825's were matched against earlier bytes, and its publish stopped on a kernel that carried the stamp).
            let image = read(path);
            let kernel = boot_kernel(&image).unwrap_or_else(|why| die(format!("--built {board}: {path}: {why}")));
            if !kernel.windows(20).any(|w| w == c) {
                die(format!("--built {board} {}: {path} does not carry that commit's stamp, so its kernel was built at another commit", hex(c)));
            }
            f.built = Some(*c);
            println!("{}\tboot for {board}, built at {} (its stamp found in the image)", f.file_name(), hex(c));
        }
        let mut values = Vec::new();
        for (board, from) in &value_dirs {
            let found = ferros_flash::release::values_dir(std::path::Path::new(from)).unwrap_or_else(|e| die(e));
            if found.is_empty() {
                println!("no board values for {}: {from} is absent or empty, so this release carries none for it", if board.is_empty() { "every board" } else { board });
            }
            for (name, bytes) in found {
                let v = ferros_flash::release::Value::of(board, &name, &bytes);
                let to = dir.join(v.file_name());
                std::fs::write(&to, &bytes).unwrap_or_else(|e| die(format!("{}: {e}", to.display())));
                println!("{}\tboard value {name} for {}, A#{} bytes", v.file_name(), if board.is_empty() { "every board" } else { board }, v.size);
                values.push(v);
            }
        }
        let signer = signer(&key);
        // The ferros key signs only what every build will take: its three public halves must be the ones pinned (ferros_kist::native `FERROS_BUNDLE`), or the release would be refused everywhere.
        if signer.public() == ferros_kist::native::FERROS_KEY {
            match ferros_kist::native::ferros_bundle() {
                Some(pinned) if pinned == signer.bundle() => {}
                Some(_) => die(format!("{key}: the ferros key's three public halves are not the ones this build pins (ferros_kist::native FERROS_BUNDLE): nothing signed")),
                None => die(format!("{key}: this build pins no bundle for the ferros key yet (ferros_kist::native FERROS_BUNDLE; `release bundle {key}` prints it): nothing signed")),
            }
        } else {
            println!("{key}: not the ferros key, so no installer and no device takes this release (a test's or a bench's)");
        }
        let r = Release {
            channel,
            made: vsf::eagle_time_oscillations(),
            commit,
            ordinal: Some(ordinal),
            artefacts,
            bases,
            values,
        };
        let doc = r.sign(&signer).unwrap_or_else(|e| die(e));
        std::fs::write(&out, &doc).unwrap_or_else(|e| die(format!("{out}: {e}")));
        println!("{out}: signed with three eggs (Ed25519, FN-DSA-512 in Spirix arithmetic, SLH-DSA), A#{} files, A#{} board values", r.artefacts.len(), r.values.len());
    }

    /// The release key in `key` (ferros_kist::secret: a label and a seed), its three halves derived; the seed's copy here is zeroed once they are.
    fn signer(key: &str) -> ferros_flash::eggs::Signer {
        let (label, mut seed) = ferros_kist::secret::read(&read(key)).unwrap_or_else(|e| die(format!("{key}: {e}")));
        let signer = ferros_flash::eggs::Signer::derive(&seed, &label);
        seed.fill(0);
        signer
    }

    /// `release bundle <key.vsf>`: the key's three public halves as the bytes a build pins (ferros_kist::native `FERROS_BUNDLE`, `fgtw::pq::KeyBundle::to_bytes`), printed as that constant's rows. Public keys only; nothing is signed.
    pub fn bundle(key: &str) {
        let b = signer(key).bundle().to_bytes();
        println!("pub const FERROS_BUNDLE: &[u8] = &[");
        for row in b.chunks(1 << 5) {
            println!("    {}", row.iter().map(|x| format!("0x{x:02x},")).collect::<Vec<_>>().join(" "));
        }
        println!("];");
    }
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    match a.get(1).map(String::as_str) {
        #[cfg(feature = "usb")]
        Some("guide") | None => phone::guide(&a),
        #[cfg(feature = "usb")]
        Some("devices") => phone::devices(),
        #[cfg(feature = "usb")]
        Some("getvar") if a.len() >= 3 => phone::getvar(&a[2], a.get(3).map(String::as_str)),
        Some("board") if a.len() >= 4 => {
            let b = Board::for_product(&a[2]).unwrap_or_else(|| die(format!("no built-in board `{}`", a[2])));
            let doc = b.to_vsf(vsf::eagle_time_oscillations()).unwrap_or_else(|e| die(e));
            std::fs::write(&a[3], &doc).unwrap_or_else(|e| die(format!("{}: {e}", a[3])));
            println!("{}: {} ({}), A#{} bytes", a[3], b.model, b.product, doc.len());
        }
        Some("log") => log_cmd(&a),
        Some("release") => release_cmd(&a),
        Some("show") if a.len() >= 5 => {
            let block = a.get(5).map_or(4096, |s| num(s) as usize);
            let g = Gpt::read(block, &read(&a[2]), &read(&a[3]), num(&a[4])).unwrap_or_else(|e| die(e));
            print!("{}", g.table());
        }
        Some("carve") if a.len() >= 7 => {
            let block = a.get(7).map_or(4096, |s| num(s) as usize);
            let (mut head, mut tail, tail_lba) = (read(&a[2]), read(&a[3]), num(&a[4]));
            let mut g = Gpt::read(block, &head, &tail, tail_lba).unwrap_or_else(|e| die(e));
            g.carve(num(&a[5]) << 30).unwrap_or_else(|e| die(e));
            g.apply(&mut head, &mut tail, tail_lba);
            // Read back from the images as the bootloader will: both CRCs, both copies the same.
            let back = Gpt::read(block, &head, &tail, tail_lba).unwrap_or_else(|e| die(format!("the new table does not read back: {e}")));
            let out = &a[6];
            std::fs::create_dir_all(out).unwrap_or_else(|e| die(e));
            std::fs::write(format!("{out}/head.bin"), &head).unwrap_or_else(|e| die(e));
            std::fs::write(format!("{out}/tail.bin"), &tail).unwrap_or_else(|e| die(e));
            eprint!("{}", back.table());
            for w in g.writes() {
                println!("write {} {}", w.lba, w.bytes.len() / block);
            }
        }
        Some("uncarve") if a.len() >= 6 => {
            let block = a.get(6).map_or(4096, |s| num(s) as usize);
            let (mut head, mut tail, tail_lba) = (read(&a[2]), read(&a[3]), num(&a[4]));
            let mut g = Gpt::read(block, &head, &tail, tail_lba).unwrap_or_else(|e| die(e));
            g.uncarve().unwrap_or_else(|e| die(e));
            g.apply(&mut head, &mut tail, tail_lba);
            let back = Gpt::read(block, &head, &tail, tail_lba).unwrap_or_else(|e| die(format!("the new table does not read back: {e}")));
            let out = &a[5];
            std::fs::create_dir_all(out).unwrap_or_else(|e| die(e));
            std::fs::write(format!("{out}/head.bin"), &head).unwrap_or_else(|e| die(e));
            std::fs::write(format!("{out}/tail.bin"), &tail).unwrap_or_else(|e| die(e));
            eprint!("{}", back.table());
            for w in g.writes() {
                println!("write {} {}", w.lba, w.bytes.len() / block);
            }
        }
        _ => die("usage: guide | devices | getvar <name|all> [serial] | board <product> <out.vsf> | log show|report ... | release verify|make ... | show ... | carve ... | uncarve ..."),
    }
}
