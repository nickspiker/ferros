//! The installer's stations (docs/FLASHER.md "The installer"), one function each, each ending in a typed outcome the CLI says in words and the window draws: in Android over ADB, the bootloader's lock, the base from Google, ferros's own boot, thru the door (the backup, the slots read back, the carve, the firmware, the capsules, the status), and the lock request.
//! Every station says what it does as it does it thru `Report`: a run-log record (runlog.rs `Ev`) for each fact read and each thing written (names, sizes, hashes; never a calibration partition's contents), and progress for the long ones.
//! Nothing here asks the person anything: the questions (unlock, the lock) are the caller's, and a station that needs a yes takes it as a typed value (fastboot.rs `LockYes`).

use crate::adb::{self, Adb, Props};
use crate::board::Board;
use crate::door::{Door, DoorError, DoorState, ProcState, Process};
use crate::factory::{self, Factory};
use crate::fastboot::{self, Fastboot, Transport};
use crate::release::{Artefact, Release, Role};
use crate::runlog::Ev;
use crate::Gpt;
use std::path::{Path, PathBuf};

/// Where a station's words and progress go: the CLI prints and logs them, the window draws and logs them.
pub trait Report {
    /// One run-log record (on the disk before the station goes on).
    fn ev(&mut self, ev: Ev);
    /// Progress of a long step: `what` in words, `done` of `total` (bytes or blocks).
    fn progress(&mut self, what: &str, done: u64, total: u64);
}

/// Why a station stopped. Each says what happened in the guide's voice; nothing after the stop was done.
#[derive(Clone, Debug, PartialEq)]
pub enum Stop {
    /// On this computer: a file, the network, Google's download.
    Computer(String),
    /// The device refused, or the cable dropped, at `step`.
    Phone { step: &'static str, why: String },
    /// The device did not come back after a restart.
    Gone { step: &'static str, why: String },
    /// The release has no file this step needs.
    Release(String),
    /// What was read is not what was written or expected.
    Mismatch { step: &'static str, why: String },
    /// The release names no Google base for the board (publish.sh says per board which it knows), so nothing of Google's can go on and ferros has no build it was validated against there.
    NoBase { model: String },
    /// The device said nothing thru its install door within the door's deadline (ferros-link `door::DEADLINE`, its seconds here): the window never waits on it longer.
    Silent { step: &'static str, secs: u64 },
    /// Another program on this computer holds the device's interface at `step` (an adb server, another flasher): the computer's doing, not the device's answer.
    Held { step: &'static str, why: String },
    /// Too little free space where Google's file goes (factory.rs `need`, `free`), found before anything is downloaded or written.
    Space { free: u64, need: u64, at: String },
}

impl core::fmt::Display for Stop {
    fn fmt(&self, f: &mut core::fmt::Formatter) -> core::fmt::Result {
        match self {
            Stop::Computer(s) => write!(f, "on this computer: {s}"),
            Stop::Phone { step, why } => write!(f, "{step}: the device answered: {why}"),
            Stop::Gone { step, why } => write!(f, "{step}: the device did not come back ({why}). Unplug it, plug it back in, and run this again: every step already done is checked and passed over"),
            Stop::Release(s) => write!(f, "the release has no {s}"),
            Stop::Mismatch { step, why } => write!(f, "{step}: {why}"),
            Stop::NoBase { model } => write!(f, "no base for this board in this release: the {model} has no Google build ferros is validated against yet"),
            Stop::Silent { step, secs } => write!(f, "{step}: the device did not answer thru its install door in A#{secs} s; unplug it and plug it back in"),
            Stop::Held { step, why } => write!(f, "{step}: {why}"),
            Stop::Space { free, need, at } => write!(f, "this computer has {} free where the download goes ({at}); it needs about {}", factory::gb(*free), factory::gb(*need)),
        }
    }
}

fn phone(step: &'static str) -> impl Fn(fastboot::Error) -> Stop {
    move |e| Stop::Phone { step, why: e.to_string() }
}

/// The release's base for the board, or the stop that says it has none: asked before anything is written (the CLI before its "Erase and install?", the window before the unlock).
pub fn base_of<'a>(release: &'a Release, board: &Board) -> Result<&'a crate::release::Base, Stop> {
    release.base(&board.product).ok_or_else(|| Stop::NoBase { model: board.model.clone() })
}

/// The base the download is sized for: the board's when it is known, else the release's largest (the device not named yet: the larger need is the one that must fit).
fn sized_base<'a>(release: &'a Release, board: Option<&Board>) -> Option<&'a crate::release::Base> {
    match board {
        Some(b) => release.base(&b.product),
        None => release.bases.iter().max_by_key(|b| b.size),
    }
}

/// What the download costs, said before anything is erased (the owner, 2026-12-05 night: "let them know how much free space they will need on their box and how much interwebs that will take"): Google's file for the board (or for "your device" while it is not named, the largest the release has) and the free space it needs (factory.rs `need`).
/// None when the release has no base to size (the stop that follows says why).
pub fn space_words(release: &Release, board: Option<&Board>) -> Option<String> {
    let base = sized_base(release, board)?;
    let whose = board.map(|b| format!("the {}", b.model)).unwrap_or_else(|| "your device".into());
    let need = factory::need(base, &factory::cache_dir());
    Some(if need == factory::ROOM {
        format!("Google's image for {whose} is already on this computer; the install needs about {} free on it.", factory::gb(need))
    } else {
        format!("This downloads Google's {} image for {whose} once and keeps it; it needs about {} free on this computer.", factory::gb(base.size), factory::gb(need))
    })
}

/// The free space where Google's file goes, checked before anything is downloaded or erased: short, the run stops here (`Stop::Space`).
/// A space that cannot be read is said in the log and passes: the download itself then says what the disk refused.
pub fn space_check(release: &Release, board: Option<&Board>, r: &mut dyn Report) -> Result<(), Stop> {
    let Some(base) = sized_base(release, board) else { return Ok(()) };
    let dir = factory::cache_dir();
    let need = factory::need(base, &dir);
    match factory::free(&dir) {
        Ok(free) => {
            r.ev(Ev::info("space", "{} free where the download goes ({}), about {} needed").t(&factory::gb(free)).t(&dir.display().to_string()).u("free", free).u("need", need));
            if free < need {
                return Err(Stop::Space { free, need, at: dir.display().to_string() });
            }
        }
        Err(e) => r.ev(Ev::warn("space", "the free space where the download goes cannot be read: {}").t(&e)),
    }
    Ok(())
}

/// A door call's error as the stop at `step`: the device's words, or its silence past the deadline.
pub fn door_stop(step: &'static str) -> impl Fn(DoorError) -> Stop {
    move |e| match e {
        DoorError::Said(why) => Stop::Phone { step, why },
        DoorError::Silent(secs) => Stop::Silent { step, secs },
    }
}

/// A door error's words put in context (a silence stays a silence).
fn about(e: DoorError, what: &str) -> DoorError {
    match e {
        DoorError::Said(why) => DoorError::Said(format!("{what}: {why}")),
        e => e,
    }
}

// ==================== 0. In Android ====================

/// What the device said of itself over ADB (`getprop`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AndroidFacts {
    /// `ro.build.version.release` (Android's version, "16").
    pub version: String,
    /// `ro.build.id` (CP2A.260805.005).
    pub build: String,
    pub fingerprint: String,
    /// `ro.product.device` (akita).
    pub device: String,
    /// `ro.boot.flash.locked`: whether the bootloader is locked.
    pub locked: Option<bool>,
    /// `sys.oem_unlock_allowed`: Developer options' OEM unlocking switch, a hint only.
    /// Thru Android 15 PersistentDataBlockService sets it at boot, 1 or 0 (AOSP frameworks/base android15-release, services/core/java/com/android/server/pdb/PersistentDataBlockService.java: `OEM_UNLOCK_PROP`).
    /// android16-release's copy of that file no longer sets it, and the Pro on Android 16 (CP1A.260505.005, the owner's run 23b16d122e498389, 2026-12-05) had none with the switch on: absent says nothing.
    /// The bootloader is the authority (`Fastboot::unlock_ability`).
    pub unlock_allowed: Option<bool>,
    /// `ro.boot.verifiedbootstate` (green on a locked device running Google's build, orange when unlocked).
    pub verified_boot: String,
    /// `ro.boot.hardware.sku`: the model code printed on the box and under Regulatory labels (G8HHN), which tells the variants of one product apart. Empty when Android names none.
    pub sku: String,
    /// What Android says of who sold the device and whose network it is on, each property as read and only when present (`CARRIER_PROPS`): kept in the run log so a report of a refused unlock says which variant refused, and never judged here (which of them a carrier's lock shows in is not yet known: the first reports will say).
    pub carrier: Vec<(&'static str, String)>,
}

/// The properties kept in `AndroidFacts::carrier`, each with its field name in the run log. None of them names the device or its person: a carrier's code, a network's name, a hardware revision.
pub const CARRIER_PROPS: [(&str, &str); 6] = [
    ("ro.boot.cid", "boot_cid"),
    ("ro.oem_unlock_supported", "oem_unlock_supported"),
    ("ro.carrier", "carrier"),
    ("gsm.sim.operator.alpha", "sim_operator"),
    ("gsm.operator.alpha", "network_operator"),
    ("ro.boot.hardware.revision", "hardware_revision"),
];

/// What a model code is, for the codes known (the Pixel 8a's four, from iFixit's and PhoneMore's listings and GrapheneOS's forum, read 2026-12-15; Google publishes no such table): where it is sold, and for one of them who sells it.
/// A code not here is shown bare.
pub fn variant(product: &str, sku: &str) -> Option<&'static str> {
    match (product, sku.trim().to_ascii_uppercase().as_str()) {
        ("akita", "G8HHN") => Some("the US model with mmWave, the one Verizon sells"),
        ("akita", "GKV4X") => Some("the North American model"),
        ("akita", "G6GPR") => Some("the international model"),
        ("akita", "G576D") => Some("the Japanese model"),
        _ => None,
    }
}

/// The model code and what it is, as a clause after the model's name: ", model G8HHN (the US model with mmWave, the one Verizon sells)"; empty when Android named no code.
pub fn variant_words(product: &str, sku: &str) -> String {
    let sku = sku.trim();
    if sku.is_empty() {
        return String::new();
    }
    match variant(product, sku) {
        Some(what) => format!(", model {sku} ({what})"),
        None => format!(", model {sku}"),
    }
}

/// What a person can do when the switch stays grey, by the variant: the one case where the answer is the seller's and not theirs or ours.
/// The Verizon line says "may": Verizon's Pixels have kept their bootloaders locked after the carrier's release (CalyxOS's install notes; Verizon's own forum disputes it), and no run of ours has seen one.
pub fn grey_words(product: &str, sku: &str) -> &'static str {
    match (product, sku.trim().to_ascii_uppercase().as_str()) {
        ("akita", "G8HHN") => "If the switch stays grey once the device has been online, the carrier that sold it holds it. Bought from Verizon, it may stay grey for good, even paid off: ask Verizon whether they allow a bootloader unlock on it, and if they do not, ferros cannot go on this device. Bought elsewhere, the seller releases it on request once it is paid off, and the switch lights the next time the device is online.",
        _ => "If the switch stays grey once the device has been online, the carrier that sold it holds it: they release it on request once it is paid off, and the switch lights the next time the device is online.",
    }
}

impl AndroidFacts {
    /// Whether Android itself shows the bootloader may be unlocked: unlocked already, or the property reads 1.
    pub fn unlock_shown(&self) -> bool {
        self.locked == Some(false) || self.unlock_allowed == Some(true)
    }

    pub fn from_props(p: &Props) -> AndroidFacts {
        let flag = |n: &str| p.get(n).and_then(|v| match v.trim() {
            "1" => Some(true),
            "0" => Some(false),
            _ => None,
        });
        let s = |n: &str| p.get(n).unwrap_or("").to_string();
        AndroidFacts {
            version: s("ro.build.version.release"),
            build: s("ro.build.id"),
            fingerprint: s("ro.build.fingerprint"),
            device: s("ro.product.device"),
            locked: flag("ro.boot.flash.locked"),
            unlock_allowed: flag("sys.oem_unlock_allowed"),
            verified_boot: s("ro.boot.verifiedbootstate"),
            sku: s("ro.boot.hardware.sku").trim().to_string(),
            carrier: CARRIER_PROPS.iter().filter_map(|&(prop, field)| p.get(prop).map(|v| (field, v.trim().to_string()))).filter(|(_, v)| !v.is_empty()).collect(),
        }
    }

    fn ev(&self) -> Ev {
        let mut e = Ev::info("android", "Android {} ({}) on {}").t(&self.version).t(&self.build).t(&self.device);
        e = e.id("version", &self.version).id("build", &self.build).id("fingerprint", &self.fingerprint).id("product", &self.device).id("verified_boot", &self.verified_boot);
        if let Some(l) = self.locked {
            e = e.flag("locked", l);
        }
        if let Some(a) = self.unlock_allowed {
            e = e.flag("unlock_allowed", a);
        }
        if !self.sku.is_empty() {
            e = e.id("sku", &self.sku);
        }
        for (field, v) in &self.carrier {
            e = e.id(field, v);
        }
        e
    }
}

/// Where the device in Android stands, and so what the next screen says.
#[derive(Clone, Debug, PartialEq)]
pub enum Android {
    /// A Pixel in Android with no ADB interface: USB debugging is off (or the device is set to charge only).
    DebuggingOff,
    /// The device has not allowed this computer (Allow not tapped, or tapped Deny).
    NotAllowed,
    /// Not a device ferros runs on.
    NotABoard { device: String },
    /// The bootloader refused unlocking earlier in this run (`Bootloader::Locked { able: false }`, which sent the device back to Android) and Android still does not show it allowed: the switch's words, and the replug after them asks the bootloader again.
    /// Never judged from Android's property alone: absent or 0, the device goes to its bootloader and that is asked.
    UnlockOff { facts: AndroidFacts },
    /// Ready for the bootloader. `validated`: its build is the release's base for the board (the base is flashed whatever it runs; this is said, not acted on).
    Ready { facts: AndroidFacts, board: Board, validated: bool },
}

/// The first step screen's words (docs/FLASHER.md, owner 2026-12-04; the connect and allow lines 2026-12-05: an eSIM survives the wipe and the device offers its mobile network, either way online once is all Google needs for OEM unlocking; the allow prompt comes the moment USB debugging is on, and Always allow so it never asks again), one line each.
pub const FIRST_STEP: [&str; 5] = [
    "Set the device up only as far as the home screen. Skip the Google account and everything else it offers. When it asks to connect, use your mobile network if it offers it, or Wi-Fi: it only needs to be online once. If it offers a system update, not now.",
    "Settings › About phone › tap Build number seven times.",
    "Settings › System › Developer options › turn on OEM unlocking and USB debugging.",
    "If OEM unlocking is greyed out, connect once (mobile or Wi-Fi); the switch lights up within a minute. If it stays grey, the device is carrier-locked and this stops here.",
    "Plug the device in. When it asks whether to allow this computer, tick Always allow, then Allow.",
];

/// The words when OEM unlocking is off (owner, 2026-12-05, who read "OEM unlocking is off on the phone" as being told to unlock it himself): who said so (the bootloader, so the person knows it is the switch, not a misread), what the switch is, that only the person can flip it, and that the unlock itself is the installer's; one line, as the window shows the first line.
pub const UNLOCK_OFF: &str = "The device's bootloader says unlocking is not allowed: OEM unlocking is off. That is the switch in Developer options that lets a bootloader unlock happen; only you can turn it on: Settings › System › Developer options › OEM unlocking. If it is greyed out, connect once (mobile or Wi-Fi) and it lights within a minute. Then unplug the device and plug it back in; the unlock itself is done here.";

/// The words when the bootloader refuses unlocking (`Bootloader::Locked { able: false }`): the station has sent the device back to Android, where the switch is.
pub fn refused_words(model: &str) -> String {
    format!("This is a {model}. Its bootloader is locked and says unlocking is not allowed: OEM unlocking is off. The device is restarting into Android (if it stays on the bootloader's screen, press power on Start). There, Settings › System › Developer options › turn on OEM unlocking; if it is greyed out, connect once (mobile or Wi-Fi) and it lights within a minute. Then unplug the device and plug it back in; the unlock itself is done here.")
}

impl Android {
    /// The words for the person.
    pub fn words(&self, release: &Release) -> String {
        match self {
            Android::DebuggingOff => format!("The device is in Android, but USB debugging is off.\n  {}\n  {}", FIRST_STEP[1], FIRST_STEP[2]),
            Android::NotAllowed => "The device has not allowed this computer yet. Unlock its screen and tap Allow on the question \"Allow USB debugging?\".".into(),
            Android::NotABoard { device } => format!("This device answers `{device}`: ferros runs on the Pixel 8a and the Pixel 8 Pro only. Nothing was changed."),
            // The variant and what a grey switch means for it follow the switch's words: this is the screen a person whose device is held by a carrier ends on.
            Android::UnlockOff { facts } => {
                let product = facts.device.trim();
                let model = Board::for_product(product).map(|b| b.model).unwrap_or_default();
                let which = variant_words(product, &facts.sku);
                let this = if model.is_empty() || which.is_empty() { String::new() } else { format!(" This is a {model}{which}.") };
                format!("{UNLOCK_OFF}{this} {}", grey_words(product, &facts.sku))
            }
            Android::Ready { facts, board, validated } => {
                let base = release.base(&board.product).map(|b| b.build.to_uppercase()).unwrap_or_default();
                let build = if *validated {
                    format!("Android {} ({}), the build ferros is checked against.", facts.version, facts.build)
                } else {
                    format!("Android {} ({}). ferros is checked against {base}: the installer puts that build's bootloader, radio and firmware on first, whatever the device runs now.", facts.version, facts.build)
                };
                let ask = if facts.unlock_shown() { "" } else { " Android does not say whether OEM unlocking is on, so its bootloader is asked." };
                format!("This is a {}{}. {build}{ask}", board.model, variant_words(&board.product, &facts.sku))
            }
        }
    }
}

/// Judge the facts: which outcome they make.
/// `refused`: the bootloader refused unlocking earlier in this run and this is the device back in Android since; unless Android now shows the switch on, the person is given the switch's words and the bootloader is asked again only after their replug (else the station would send the device straight back to its bootloader before the switch can be turned on).
pub fn judge(facts: AndroidFacts, release: &Release, refused: bool) -> Android {
    let Some(board) = Board::for_product(facts.device.trim()) else {
        return Android::NotABoard { device: facts.device };
    };
    // The property is a hint (absent on Android 16): anything short of a refusal goes to the bootloader, which answers for the switch.
    if refused && !facts.unlock_shown() {
        return Android::UnlockOff { facts };
    }
    let validated = release.base(&board.product).is_some_and(|b| b.is_build(&facts.build));
    Android::Ready { facts, board, validated }
}

/// The debug record of an ADB stream message that named no stream of ours, passed over (adb.rs `connect`: an earlier host's streams closing as ours connects).
fn passed_ev(m: &adb::Message, during: &str) -> Ev {
    Ev::debug("android", "passed over {} for a stream not ours, during {}").t(&adb::word(m.cmd)).t(during).u("device_end", m.arg0 as u64).u("host_end", m.arg1 as u64)
}

/// Station 0: connect over ADB (the Allow prompt, when this computer is new to the device: `on_prompt` says so), read the facts, judge them (`refused`: see `judge`), and when they are ready send the device to its bootloader.
pub fn android<T: Transport>(t: T, key: &adb::Key, name: &str, release: &Release, refused: bool, on_prompt: impl FnMut(), r: &mut dyn Report) -> Result<Android, Stop> {
    let mut a = match Adb::connect(t, key, name, adb::WAIT_PERSON, on_prompt, |m| r.ev(passed_ev(m, "connecting"))) {
        Ok(a) => a,
        Err(adb::Error::NotAllowed) => {
            r.ev(Ev::warn("android", "the device has not allowed this computer"));
            return Ok(Android::NotAllowed);
        }
        Err(e) => return Err(Stop::Phone { step: "android", why: e.to_string() }),
    };
    r.ev(Ev::info("android", "connected over ADB").words("banner", &a.banner));
    let props = a.getprop();
    for m in a.take_passed() {
        r.ev(passed_ev(&m, "shell:getprop"));
    }
    let props = props.map_err(|e| Stop::Phone { step: "android", why: e.to_string() })?;
    let facts = AndroidFacts::from_props(&props);
    r.ev(facts.ev());
    let out = judge(facts, release, refused);
    match &out {
        Android::Ready { facts, board, validated } => {
            r.ev(Ev::info("android", "a {}{}; the base build: {}").t(&board.model).t(&variant_words(&board.product, &facts.sku)).t(if *validated { "yes" } else { "no" }).flag("validated", *validated));
            if !facts.unlock_shown() {
                let prop = if facts.unlock_allowed.is_some() { "reads 0" } else { "absent" };
                r.ev(Ev::info("android", "Android does not show OEM unlocking on (sys.oem_unlock_allowed {}): the bootloader is asked").t(prop).id("unlock_allowed_prop", prop));
            }
            let rebooted = a.reboot_bootloader();
            for m in a.take_passed() {
                r.ev(passed_ev(&m, "reboot:bootloader"));
            }
            match rebooted {
                Ok(how) => r.ev(Ev::info("android", "reboot:bootloader taken: {}").t(&how)),
                Err(e) => {
                    r.ev(Ev::error("android", "reboot:bootloader: {}").t(&e.to_string()));
                    return Err(Stop::Phone { step: "android", why: e.to_string() });
                }
            }
        }
        Android::NotABoard { device } => r.ev(Ev::warn("android", "not a board ferros runs on: {}").t(device)),
        Android::UnlockOff { .. } => r.ev(Ev::warn("android", "OEM unlocking is off: the bootloader refused it earlier in this run, and Android still does not show it on")),
        _ => {}
    }
    Ok(out)
}

// ==================== 1. The bootloader ====================

/// The bootloader's facts and its lock.
#[derive(Clone, Debug, PartialEq)]
pub enum Bootloader {
    NotABoard { product: String },
    /// Locked: `able` is whether OEM unlocking lets it unlock (`flashing get_unlock_ability`, the authority). Not able, the station has sent the device back to Android, where the switch is (`refused_words`).
    Locked { board: Board, able: bool },
    Unlocked { board: Board },
}

/// Station 1: name the device in fastboot, log its variables, read its lock. The unlock itself (`Fastboot::unlock`) is sent by the caller after the person's yes.
pub fn bootloader<T: Transport>(fb: &mut Fastboot<T>, serial: &str, r: &mut dyn Report) -> Result<Bootloader, Stop> {
    let product = fb.getvar("product").map_err(phone("name"))?;
    let Some(board) = Board::for_product(product.trim()) else {
        r.ev(Ev::error("name", "{} is not a device ferros runs on").t(&product).id("product", &product));
        return Ok(Bootloader::NotABoard { product });
    };
    fb.board = board.clone();
    let mut ev = Ev::info("name", "found a {}").t(&board.model).id("product", &board.product).id("serial", serial);
    for v in ["version-bootloader", "version-baseband", "current-slot", "secure", "unlocked", "snapshot-update-status"] {
        if let Ok(x) = fb.getvar(v) {
            ev = ev.id(&v.replace('-', "_"), x.trim());
        }
    }
    if let Ok(o) = fb.pkvm_status() {
        ev = ev.words("pkvm", &o.info.join("; "));
    }
    r.ev(ev);
    let unlocked = fb.unlocked().map_err(phone("lock"))?;
    r.ev(Ev::info("lock", "unlocked: {}").t(if unlocked { "yes" } else { "no" }).flag("unlocked", unlocked).id("product", &board.product));
    if unlocked {
        return Ok(Bootloader::Unlocked { board });
    }
    // Unreadable is a stop, never a no: a misread would send the person to a switch that is already on (the owner, 2026-12-05).
    let able = fb.unlock_ability().map_err(phone("lock"))?;
    r.ev(Ev::info("lock", "unlock allowed: {}").t(if able { "yes" } else { "no" }).flag("unlock_ability", able));
    if !able {
        // The switch lives in Android: the device is started there, the words say so (`refused_words`), and a restart refused or lost leaves only the words.
        match fb.reboot() {
            Ok(_) => r.ev(Ev::info("lock", "unlocking not allowed: the device is restarting into Android for the switch")),
            Err(e) => r.ev(Ev::warn("lock", "unlocking not allowed; the restart into Android was not taken: {}").t(&e.to_string())),
        }
    }
    Ok(Bootloader::Locked { board, able })
}

// ==================== 2. The base from Google ====================

/// The partitions of the image zip the base flash writes, in Google's order (its fastboot-info.txt), and why ferros needs each (docs/FLASHER.md "The installer").
pub const BASE_IMAGES: [(&str, &str); 7] = [
    ("init_boot", "named by the top vbmeta's chain: kept from the same build so the verified-boot chain is whole"),
    ("dtbo", "the board overlays the bootloader applies to the device tree it hands ferros"),
    ("vendor_kernel_boot", "the base device tree the bootloader hands ferros"),
    ("pvmfw", "named by the top vbmeta: kept from the same build"),
    ("vendor_boot", "the bootconfig the bootloader hands ferros (the lock state, the slot)"),
    ("vbmeta_system", "chained from the top vbmeta: kept from the same build"),
    ("vbmeta_vendor", "chained from the top vbmeta: kept from the same build"),
];

/// How long a restarted device has to come back on USB.
pub const COME_BACK: std::time::Duration = std::time::Duration::from_secs(1 << 7);

/// What the base flash left on the device.
#[derive(Clone, Debug, PartialEq)]
pub struct BaseDone {
    pub bootloader: String,
    pub baseband: String,
    /// The top vbmeta is the release's, signed with the ferros key (else Google's: the device boots ferros only unlocked).
    pub vbmeta_ferros: bool,
}

fn flash_bytes<T: Transport>(fb: &mut Fastboot<T>, part: &str, bytes: &[u8], step: &'static str, r: &mut dyn Report) -> Result<(), Stop> {
    let t0 = std::time::Instant::now();
    let total = bytes.len() as u64;
    let what = format!("sending {part}");
    fb.download(bytes, |n| r.progress(&what, n as u64, total)).map_err(phone(step))?;
    let o = fb.flash(part).map_err(phone(step))?;
    r.ev(Ev::info(step, "flashed {}, A#{} bytes").t(part).n(total).id("part", part).u("bytes", total).hash("blake3", blake3::hash(bytes).as_bytes()).u("ms", t0.elapsed().as_millis() as u64).words("bootloader", &o.info.join("; ")));
    Ok(())
}

/// A restart into the bootloader and the device found again.
fn restart<T: Transport>(fb: Fastboot<T>, reopen: &mut dyn FnMut() -> Result<Fastboot<T>, String>, step: &'static str, r: &mut dyn Report) -> Result<Fastboot<T>, Stop> {
    let mut fb = fb;
    let board = fb.board.clone();
    fb.reboot_bootloader().map_err(phone(step))?;
    drop(fb);
    r.ev(Ev::info(step, "restarting into the bootloader"));
    let mut fb = reopen().map_err(|why| Stop::Gone { step, why })?;
    fb.board = board;
    r.ev(Ev::info(step, "the bootloader is back"));
    Ok(fb)
}

fn require(reqs: &[(String, String)], name: &str) -> Result<String, Stop> {
    reqs.iter().find(|(k, _)| k == name).map(|(_, v)| v.clone()).ok_or_else(|| Stop::Mismatch { step: "base", why: format!("the factory image's android-info.txt requires no {name}") })
}

/// Station 2: Google's base in Google's order (its flash-all.sh and fastboot-info.txt): the bootloader bundle, a restart, the radio bundle, a restart, then the partitions ferros needs from the image zip (`BASE_IMAGES`, the top vbmeta, and `super` with vendor alone, named for the running slot only); all on the slot the device runs, never switched; never boot, never userdata. A bundle whose version the bootloader already reports is passed over, so a run cut short is run again from the start.
pub fn base<T: Transport>(mut fb: Fastboot<T>, reopen: &mut dyn FnMut() -> Result<Fastboot<T>, String>, f: &mut Factory, release: &Release, base_url: &str, r: &mut dyn Report) -> Result<(Fastboot<T>, BaseDone), Stop> {
    let board = fb.board.clone();
    let reqs = f.requires().map_err(Stop::Computer)?;
    let want_board = require(&reqs, "board")?;
    // Google's android-info.txt lists alternatives with a bar, as fastboot reads them: "require board=ripcurrent|husky|shiba" names three boards the image fits (the owner's run on the Pro, 2026-12-05: the whole string against "husky" was a mismatch).
    if !want_board.split('|').any(|b| b == board.product) {
        return Err(Stop::Mismatch { step: "base", why: format!("the factory image is for {want_board}, the device is {}", board.product) });
    }
    let (want_bl, want_bb) = (require(&reqs, "version-bootloader")?, require(&reqs, "version-baseband")?);
    if !fb.unlocked().map_err(phone("base"))? {
        return Err(Stop::Phone { step: "base", why: "the bootloader is locked: it must be unlocked before anything is written".into() });
    }
    // The slot the device runs: every partition below is written on it (the bootloader's own suffix, no `set_active`), and super names vendor for it alone.
    let slot = current_slot(&mut fb)?;
    r.ev(Ev::info("base", "the device runs slot {}: the base goes on it").t(&slot.to_string()).id("slot", &slot.to_string()));
    // An Android update half applied keeps the bootloader from writing super: cancelled first, as Google's fastboot does.
    if let Ok(s) = fb.getvar("snapshot-update-status") {
        let s = s.trim().to_string();
        if !s.is_empty() && s != "none" {
            r.ev(Ev::warn("base", "an Android update is half applied ({}): cancelling it").t(&s));
            fb.snapshot_cancel().map_err(phone("base"))?;
        }
    }
    let have = |fb: &mut Fastboot<T>, v: &str| fb.getvar(v).map(|x| x.trim().to_string()).unwrap_or_default();
    if have(&mut fb, "version-bootloader") != want_bl {
        let b = f.bootloader().map_err(Stop::Computer)?;
        flash_bytes(&mut fb, "bootloader", &b, "base", r)?;
        fb = restart(fb, reopen, "base", r)?;
        let got = have(&mut fb, "version-bootloader");
        if got != want_bl {
            return Err(Stop::Mismatch { step: "base", why: format!("the bootloader reports {got} after the flash, not {want_bl}") });
        }
    } else {
        r.ev(Ev::info("base", "the bootloader is already {}").t(&want_bl));
    }
    if !have(&mut fb, "version-baseband").eq_ignore_ascii_case(&want_bb) {
        let b = f.radio().map_err(Stop::Computer)?;
        flash_bytes(&mut fb, "radio", &b, "base", r)?;
        fb = restart(fb, reopen, "base", r)?;
        let got = have(&mut fb, "version-baseband");
        if !got.eq_ignore_ascii_case(&want_bb) {
            return Err(Stop::Mismatch { step: "base", why: format!("the radio reports {got} after the flash, not {want_bb}") });
        }
    } else {
        r.ev(Ev::info("base", "the radio is already {}").t(&want_bb));
    }
    // A slotted partition is named with the running slot's suffix, as Google's fastboot client names it from `has-slot` (the owner's run on the Pro, 2026-12-06: the bootloader refused `flash:init_boot`, "partition (init_boot) not found"; the device has init_boot_a and init_boot_b).
    let named = |fb: &mut Fastboot<T>, part: &str| -> String {
        if fb.getvar(&format!("has-slot:{part}")).ok().as_deref() == Some("yes") { format!("{part}_{slot}") } else { part.to_string() }
    };
    for (part, why) in BASE_IMAGES {
        let b = f.image(&format!("{part}.img")).map_err(Stop::Computer)?;
        let name = named(&mut fb, part);
        r.ev(Ev::info("base", "{}: {}").t(&name).t(why));
        flash_bytes(&mut fb, &name, &b, "base", r)?;
    }
    // The top vbmeta: the release's, signed with the ferros key for this build, when it has one; else Google's own.
    let vbmeta_ferros = match release.find(Role::Vbmeta, &board.product, "") {
        Some(art) => {
            let b = crate::release::file(base_url, art).map_err(Stop::Computer)?;
            let name = named(&mut fb, "vbmeta");
            flash_bytes(&mut fb, &name, &b, "base", r)?;
            true
        }
        None => {
            let b = f.image("vbmeta.img").map_err(Stop::Computer)?;
            r.ev(Ev::warn("base", "the release has no ferros vbmeta for this build: Google's goes on, and the device runs ferros only unlocked"));
            let name = named(&mut fb, "vbmeta");
            flash_bytes(&mut fb, &name, &b, "base", r)?;
            false
        }
    };
    // super: vendor alone, under the running slot's name only, the other slot's logical partitions left out as `fastboot update` leaves them: the kernel takes the modem and vendor of the slot whose vendor super lists (partfs.rs `firmware_slot`), which is then the slot every flash above wrote (the radio's modem_X with it).
    let empty = superimg_of(f)?;
    let vendor = f.image("vendor.img").map_err(Stop::Computer)?;
    let super_bytes = fb.getvar("partition-size:super").ok().and_then(|v| fastboot::parse_num(&v)).ok_or_else(|| Stop::Phone { step: "base", why: "the bootloader names no size for super".into() })?;
    let meta = empty.for_slot(slot, &format!("vendor_{slot}"), vendor.len() as u64, super_bytes).map_err(|why| Stop::Mismatch { step: "base", why })?;
    let max = fb.getvar("max-download-size").ok().and_then(|v| fastboot::parse_num(&v)).unwrap_or(fastboot::PIECE as u64) as usize;
    let pieces = crate::superimg::pieces(&meta, &vendor, super_bytes, max).map_err(|why| Stop::Mismatch { step: "base", why })?;
    r.ev(Ev::info("base", "super: vendor (A#{} bytes) as vendor_{}, in A#{} pieces").n(vendor.len() as u64).t(&slot.to_string()).n(pieces.len() as u64).hash("vendor", blake3::hash(&vendor).as_bytes()).u("super_bytes", super_bytes));
    let n = pieces.len();
    for (k, p) in pieces.iter().enumerate() {
        let what = format!("super, piece {} of {n}", k + 1);
        fb.download(p, |d| r.progress(&what, d as u64, p.len() as u64)).map_err(phone("base"))?;
        fb.flash("super").map_err(phone("base"))?;
    }
    r.ev(Ev::info("base", "super written"));
    Ok((fb, BaseDone { bootloader: want_bl, baseband: want_bb, vbmeta_ferros }))
}

/// `getvar current-slot`, `a` or `b` (some bootloaders answer `_a`).
fn current_slot<T: Transport>(fb: &mut Fastboot<T>) -> Result<char, Stop> {
    let v = fb.getvar("current-slot").map_err(phone("base"))?;
    match v.trim().trim_start_matches('_') {
        "a" => Ok('a'),
        "b" => Ok('b'),
        other => Err(Stop::Phone { step: "base", why: format!("the bootloader names its slot `{other}`, not a or b") }),
    }
}

fn superimg_of(f: &mut Factory) -> Result<crate::superimg::Metadata, Stop> {
    let b = f.image("super_empty.img").map_err(Stop::Computer)?;
    crate::superimg::Metadata::parse_empty(&b).map_err(Stop::Computer)
}

/// The release's file of `role` for the board, else one any board takes.
fn art<'a>(release: &'a Release, role: Role, board: &str) -> Option<&'a Artefact> {
    release.find(role, board, "").or_else(|| release.find(role, "", ""))
}

/// Station 2, its end: the ferros AVB key into `avb_custom_key` (erased first: the bootloader takes a key only into an empty slot) and the signed boot image on both slots, no set_active; then a restart into ferros.
pub fn ferros<T: Transport>(mut fb: Fastboot<T>, release: &Release, base_url: &str, r: &mut dyn Report) -> Result<(), Stop> {
    let board = fb.board.clone();
    let key = art(release, Role::AvbKey, &board.product).ok_or_else(|| Stop::Release("ferros AVB key".into()))?;
    let boot = release.find(Role::Boot, &board.product, "").ok_or_else(|| Stop::Release(format!("boot image for {}", board.product)))?;
    let key_bytes = crate::release::file(base_url, key).map_err(Stop::Computer)?;
    let boot_bytes = crate::release::file(base_url, boot).map_err(Stop::Computer)?;
    for slot in ["boot_a", "boot_b"] {
        let size = fb.getvar(&format!("partition-size:{slot}")).ok().and_then(|v| fastboot::parse_num(&v));
        if size != Some(boot_bytes.len() as u64) {
            return Err(Stop::Mismatch { step: "ferros", why: format!("{slot} is {size:?} bytes, the release's image A#{} (it is flashed whole, its footer at the end)", boot_bytes.len()) });
        }
    }
    fb.erase("avb_custom_key").map_err(phone("ferros"))?;
    flash_bytes(&mut fb, "avb_custom_key", &key_bytes, "ferros", r)?;
    flash_bytes(&mut fb, "boot_a", &boot_bytes, "ferros", r)?;
    flash_bytes(&mut fb, "boot_b", &boot_bytes, "ferros", r)?;
    fb.reboot().map_err(phone("ferros"))?;
    r.ev(Ev::info("ferros", "restarting into ferros"));
    Ok(())
}

// ==================== 3. Thru the door ====================

/// Where the backups of the devices' own partitions are kept on this computer.
pub fn backup_dir() -> PathBuf {
    crate::runlog::tool_dir().join("backups")
}

/// One partition backed up.
#[derive(Clone, Debug, PartialEq)]
pub struct Backed {
    pub name: String,
    pub size: u64,
    pub blake3: [u8; 32],
}

/// The backup: one VSF document on this computer holding each calibration partition whole.
#[derive(Clone, Debug, PartialEq)]
pub struct Backup {
    pub path: PathBuf,
    pub parts: Vec<Backed>,
}

/// Station 3a: every calibration partition the board names read whole thru the door and kept on this computer before anything on the device changes (one VSF document: section `backup` with the product and serial, a `part` section each with its name, size, BLAKE3 and bytes), read back from the disk and checked. Returns persist's bytes for the calibration ingest.
pub fn backup(door: &mut dyn Door, board: &Board, serial: &str, dir: &Path, r: &mut dyn Report) -> Result<(Backup, Vec<u8>), Stop> {
    use vsf::{VsfBuilder, VsfSection, VsfType};
    let mut head = VsfSection::new("backup");
    head.add_field("product", VsfType::a(vsf::types::Ascii::new(&board.product).map_err(|e| Stop::Computer(format!("{e:?}")))?));
    head.set_text("serial", serial);
    let mut b = VsfBuilder::new().creation_time_oscillations(vsf::eagle_time_oscillations()).provenance_only().add_section_direct(head);
    let mut parts = Vec::new();
    let mut persist = Vec::new();
    for name in &board.backup {
        let what = format!("backing up {name}");
        let bytes = door.read_part(name, &mut |d, t| r.progress(&what, d, t)).map_err(door_stop("backup"))?;
        let h = *blake3::hash(&bytes).as_bytes();
        r.ev(Ev::info("backup", "{}: A#{} bytes").t(name).n(bytes.len() as u64).id("part", name).u("bytes", bytes.len() as u64).hash("blake3", &h));
        let mut s = VsfSection::new("part");
        s.add_field("name", VsfType::a(vsf::types::Ascii::new(name).map_err(|e| Stop::Computer(format!("{e:?}")))?));
        s.set_uint("size", bytes.len() as u64);
        s.add_field("hash", VsfType::hb(h.to_vec()));
        if name == "persist" {
            persist = bytes.clone();
        }
        s.add_field("bytes", VsfType::v(b'b', bytes));
        b = b.add_section_direct(s);
        parts.push(Backed { name: name.clone(), size: 0, blake3: h });
    }
    let doc = b.build().map_err(Stop::Computer)?;
    std::fs::create_dir_all(dir).map_err(|e| Stop::Computer(format!("{}: {e}", dir.display())))?;
    let path = dir.join(format!("{}-{:016x}.backup.vsf", board.product, vsf::eagle_time_oscillations()));
    {
        use std::io::Write;
        let mut f = std::fs::OpenOptions::new().write(true).create_new(true).open(&path).map_err(|e| Stop::Computer(format!("{}: {e}", path.display())))?;
        f.write_all(&doc).and_then(|_| f.sync_all()).map_err(|e| Stop::Computer(format!("{}: {e}", path.display())))?;
    }
    // Read back from the disk and every part checked against what came off the device.
    let back = read_backup(&std::fs::read(&path).map_err(|e| Stop::Computer(format!("{}: {e}", path.display())))?).map_err(Stop::Computer)?;
    if back.len() != parts.len() {
        return Err(Stop::Mismatch { step: "backup", why: format!("{} holds A#{} partitions of A#{}", path.display(), back.len(), parts.len()) });
    }
    for (p, (name, bytes)) in parts.iter_mut().zip(back.iter()) {
        if &p.name != name || blake3::hash(bytes).as_bytes() != &p.blake3 {
            return Err(Stop::Mismatch { step: "backup", why: format!("{name} does not read back from {}", path.display()) });
        }
        p.size = bytes.len() as u64;
    }
    if board.backup.iter().any(|n| n == "persist") && persist.is_empty() {
        return Err(Stop::Mismatch { step: "backup", why: "persist read back empty".into() });
    }
    r.ev(Ev::info("backup", "kept on this computer: {}, A#{} bytes").t(&path.display().to_string()).n(doc.len() as u64).hash("document", blake3::hash(&doc).as_bytes()));
    Ok((Backup { path, parts }, persist))
}

/// The newest backup of a board's device on this computer (the run that carved it may have ended before the firmware went in).
pub fn latest_backup(dir: &Path, product: &str) -> Option<PathBuf> {
    let mut b: Vec<PathBuf> = std::fs::read_dir(dir).ok()?.filter_map(|e| e.ok().map(|e| e.path())).filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with(&format!("{product}-")) && n.to_string_lossy().ends_with(".backup.vsf"))).collect();
    // The names carry the Eagle time in fixed-width hex: their order is the backups' order.
    b.sort();
    b.pop()
}

/// Where a device found running ferros stands in the install, from its door's state.
#[derive(Clone, Debug, PartialEq)]
pub enum Resume {
    /// No ferros partition yet: from the backup.
    Backup,
    /// Carved, the vault open, no init yet: from the firmware.
    Firmware,
    /// Installed: the door is shut.
    Installed,
    /// The door is open but the device has no vault to store into (it has not restarted since the carve, or the vault did not open): restart it.
    NoVault,
}

pub fn resume(st: &DoorState) -> Resume {
    match (st.open, st.ferros_partition, st.vault) {
        (false, _, _) => Resume::Installed,
        (true, false, _) => Resume::Backup,
        (true, true, true) => Resume::Firmware,
        (true, true, false) => Resume::NoVault,
    }
}

/// A backup document's partitions, (name, bytes), each checked against its BLAKE3.
pub fn read_backup(doc: &[u8]) -> Result<Vec<(String, Vec<u8>)>, String> {
    vsf::verification::is_original(doc)?;
    let (h, end) = vsf::VsfHeader::decode_strict(doc)?;
    let mut out = Vec::new();
    for s in h.sections(doc, end)?.into_iter().filter(|s| s.name == "part") {
        let name = s.text("name").ok_or("part: no name")?.to_string();
        let bytes = match s.get_field("bytes").and_then(|f| f.values.first()) {
            Some(vsf::VsfType::v(b'b', b)) => b.clone(),
            _ => return Err(format!("{name}: no bytes")),
        };
        if Some(*blake3::hash(&bytes).as_bytes()) != s.bytes32("hash") {
            return Err(format!("{name}: its bytes are not its hash"));
        }
        out.push((name, bytes));
    }
    Ok(out)
}

/// Station 3b: both boot slots read back and checked against the release's image (the flash's own check).
pub fn check_slots(door: &mut dyn Door, release: &Release, board: &Board, r: &mut dyn Report) -> Result<(), Stop> {
    let boot = release.find(Role::Boot, &board.product, "").ok_or_else(|| Stop::Release(format!("boot image for {}", board.product)))?;
    for slot in ["boot_a", "boot_b"] {
        let what = format!("Verifying the write took and every bit of {slot} is intact");
        let got = door.read_part(slot, &mut |d, t| r.progress(&what, d, t)).map_err(door_stop("slots"))?;
        let h = *blake3::hash(&got).as_bytes();
        r.ev(Ev::info("slots", "{} read back").t(slot).id("part", slot).u("bytes", got.len() as u64).hash("blake3", &h));
        boot.check(&got).map_err(|why| Stop::Mismatch { step: "slots", why: format!("{slot}: {why}") })?;
    }
    Ok(())
}

/// What the carve did.
#[derive(Clone, Debug, PartialEq)]
pub struct Carved {
    pub userdata_bytes: u64,
    pub ferros_first: u64,
    pub ferros_last: u64,
}

/// The carve planned on a GPT read off the device (lib.rs `carve`): the new table, and the blocks to write. Refused when there is a `ferros` partition already.
pub fn plan(board: &Board, ends: &crate::door::GptEnds) -> Result<(Gpt, Carved), String> {
    let mut g = Gpt::read(board.block as usize, &ends.head, &ends.tail, ends.tail_lba).map_err(|e| e.to_string())?;
    let u = g.find("userdata").ok_or("no userdata partition")?;
    let bytes = board.userdata_bytes(g.entries[u].first())?;
    g.carve(bytes).map_err(|e| e.to_string())?;
    let f = g.find("ferros").ok_or("the carve made no ferros partition")?;
    let (first, last) = (g.entries[f].first(), g.entries[f].last());
    if (last + 1 - first) * board.block < board.ferros_min {
        return Err(format!("ferros would be A#{} bytes, under the A#{} today's kernel opens a vault in", (last + 1 - first) * board.block, board.ferros_min));
    }
    if board.ferros_first_lba != 0 && (first, last) != (board.ferros_first_lba, board.ferros_last_lba) {
        return Err(format!("ferros would be LBA A#{first}..=A#{last}, not A#{}..=A#{} where this board's kernel requires it", board.ferros_first_lba, board.ferros_last_lba));
    }
    Ok((g, Carved { userdata_bytes: bytes, ferros_first: first, ferros_last: last }))
}

/// Station 3c: LU 0's GPT read, the carve planned on this computer and checked by reading the planned table back as a disk would, the carved table sent to be checked by the device against its flash, then written (the device reads it back and zeroes the new partition's fresh regions), the table read again and compared with the plan; then a restart.
pub fn carve(door: &mut dyn Door, board: &Board, r: &mut dyn Report) -> Result<Carved, Stop> {
    let ends = door.read_gpt().map_err(door_stop("carve"))?;
    r.ev(Ev::info("carve", "read the GPT").hash("head", blake3::hash(&ends.head).as_bytes()).hash("tail", blake3::hash(&ends.tail).as_bytes()).u("tail_lba", ends.tail_lba));
    let (g, c) = plan(board, &ends).map_err(|why| Stop::Mismatch { step: "carve", why })?;
    let mut carved = ends.clone();
    g.apply(&mut carved.head, &mut carved.tail, ends.tail_lba);
    let planned = Gpt::read(board.block as usize, &carved.head, &carved.tail, ends.tail_lba).map_err(|e| Stop::Mismatch { step: "carve", why: format!("the planned table does not read back: {e}") })?;
    r.ev(Ev::info("carve", "planned: userdata A#{} bytes, ferros LBA A#{}..=A#{}").n(c.userdata_bytes).n(c.ferros_first).n(c.ferros_last).words("table", &planned.table()));
    let words = door.carve(&carved, false).map_err(door_stop("carve"))?;
    r.ev(Ev::info("carve", "the device checked the table: {}").t(&words));
    let words = door.carve(&carved, true).map_err(door_stop("carve"))?;
    r.ev(Ev::info("carve", "the device wrote the table: {}").t(&words));
    let after = door.read_gpt().map_err(door_stop("carve"))?;
    if after != carved {
        return Err(Stop::Mismatch { step: "carve", why: "the table read back is not the one planned".into() });
    }
    r.ev(Ev::info("carve", "the new table read back as planned"));
    door.reboot().map_err(door_stop("carve"))?;
    r.ev(Ev::info("carve", "restarting: ferros makes its vault on the new partition"));
    Ok(c)
}

/// Station 3d: the firmware ingest the bench did by script (tools/akita-aoc.sh, tools/husky-aoc-fw.sh): aoc.bin and the registry out of the base's vendor image, the calibration out of persist's backup, stored as vault values under the scripts' keys and each read back; stale higher pieces removed.
/// The files the drivers read from the device's own vendor partition (the WiFi chip's, the GPU's, Bluetooth's patch, the carrier configs: the manifest's `firmware` entries taken from the partition) are not stored: each is looked for in the same vendor image and logged, a warning for one the base lacks (docs/FLASHER.md section 0).
pub fn ingest(door: &mut dyn Door, f: &mut Factory, board: &Board, persist: &[u8], r: &mut dyn Report) -> Result<usize, Stop> {
    let vendor = f.image("vendor.img").map_err(Stop::Computer)?;
    let aoc = factory::aoc(&vendor).map_err(Stop::Computer)?;
    for (name, path, got) in factory::vendor_files(&vendor, board).map_err(Stop::Computer)? {
        match got {
            Ok((n, Some(h))) => r.ev(Ev::info("firmware", "on vendor, read there by its driver: {} {}, A#{} bytes").t(&name).t(&path).n(n).hash("blake3", &h)),
            Ok((n, None)) => r.ev(Ev::info("firmware", "on vendor, read there by its driver: {} {}, a directory of A#{} entries").t(&name).t(&path).n(n)),
            Err(why) => r.ev(Ev::warn("firmware", "not on this base's vendor, so its driver falls back to the vault, which holds none: {} {} ({})").t(&name).t(&path).t(&why)),
        }
    }
    drop(vendor);
    let cal = factory::calibration(persist).map_err(Stop::Computer)?;
    r.ev(Ev::info("firmware", "aoc.bin A#{} bytes, A#{} board scripts, A#{} calibration files").n(aoc.firmware.len() as u64).n(aoc.registry.len() as u64).n(cal.len() as u64).hash("aoc", blake3::hash(&aoc.firmware).as_bytes()).words("order", &aoc.registry.iter().chain(cal.iter()).map(|(n, _)| n.as_str()).collect::<Vec<_>>().join(" ")));
    let values = factory::vault_values(&aoc, &cal);
    let n = values.len();
    for (k, (key, v)) in values.iter().enumerate() {
        r.progress("storing the firmware", k as u64, n as u64);
        door.put(key, v).map_err(door_stop("firmware"))?;
        let back = door.get(key).map_err(door_stop("firmware"))?;
        if back.as_deref() != Some(&v[..]) {
            return Err(Stop::Mismatch { step: "firmware", why: format!("{key} does not read back as stored") });
        }
        r.ev(Ev::info("firmware", "stored {}").t(key).id("key", key).u("bytes", v.len() as u64).hash("blake3", blake3::hash(v).as_bytes()));
    }
    // Pieces a longer firmware or registry left (a run before this one): removed, as the scripts did.
    let fw = values.iter().filter(|(k, _)| k.starts_with("aoc.fw.")).count();
    let reg = n - fw;
    for (prefix, from) in [("aoc.fw.", fw), ("aoc.reg.", reg)] {
        let mut k = from;
        while door.remove(&format!("{prefix}{k}")).map_err(door_stop("firmware"))? {
            r.ev(Ev::info("firmware", "removed a stale {}{}").t(prefix).n(k as u64));
            k += 1;
        }
    }
    Ok(n)
}

/// Station 3d, its second half (docs/FLASHER.md "Board values", 2026-12-09): the release's board values for the board (a driver's inputs no production device can be handed: the laser ranger's `cam.tof.*`), each fetched by its BLAKE3 and checked against the signed release, stored under its vault name and read back, as the firmware's pieces are. A release with none stores none, and says so.
/// A value the vault already holds with the same bytes is not written again. Only a name under ferros_kist::system `VALUE_SCOPES` is ever stored (the release's read refuses any other; held here again, since this is where it would be written).
/// Run before the capsules: `init` shuts the door.
pub fn values(door: &mut dyn Door, release: &Release, base_url: &str, board: &Board, r: &mut dyn Report) -> Result<usize, Stop> {
    let vals: Vec<&crate::release::Value> = release.values_for(&board.product).collect();
    if vals.is_empty() {
        r.ev(Ev::info("values", "this release carries no board values for {}: nothing stored").t(&board.product));
        return Ok(0);
    }
    let n = vals.len();
    for (k, v) in vals.iter().enumerate() {
        r.progress("storing the board's values", k as u64, n as u64);
        if !ferros_kist::system::value_ok(&v.name) {
            return Err(Stop::Mismatch { step: "values", why: format!("{} is outside the scopes a release may write", v.name) });
        }
        let bytes = crate::release::value_file(base_url, v).map_err(Stop::Computer)?;
        if door.get(&v.name).map_err(door_stop("values"))?.as_deref() == Some(&bytes[..]) {
            r.ev(Ev::info("values", "{} is in the vault already with these bytes: not written again").t(&v.name).id("key", &v.name).u("bytes", v.size).hash("blake3", &v.blake3));
            continue;
        }
        door.put(&v.name, &bytes).map_err(|e| door_stop("values")(about(e, &v.name)))?;
        if door.get(&v.name).map_err(door_stop("values"))?.as_deref() != Some(&bytes[..]) {
            return Err(Stop::Mismatch { step: "values", why: format!("{} does not read back as stored", v.name) });
        }
        r.ev(Ev::info("values", "stored {}").t(&v.name).id("key", &v.name).u("bytes", v.size).hash("blake3", &v.blake3));
    }
    r.progress("storing the board's values", n as u64, n as u64);
    Ok(n)
}

/// Station 3e: the release's capsules for the board stored by their names (a capsule is a vault value under its process's name, as `ferros-bridge store put <name> @<capsule>`) in the release's order, each read back; `init` last, since the door shuts once the vault holds an `init`.
/// Each is first checked as a production kernel checks it (release.rs `capsule_of`, ferros_kist::native; owner, 2026-12-04): native code only when the ferros key signed it, its signature verified over every byte here, then again by the device at the store and at every launch; masked code is also installed (its seal into the vault's `sealed` list, which a production kernel requires before it runs one).
pub fn capsules(door: &mut dyn Door, release: &Release, base_url: &str, board: &Board, r: &mut dyn Report) -> Result<usize, Stop> {
    let mut arts: Vec<&Artefact> = release.artefacts.iter().filter(|a| a.role == Role::Capsule && (a.board == board.product || a.board.is_empty())).collect();
    if arts.is_empty() {
        return Err(Stop::Release(format!("capsules for {}", board.product)));
    }
    arts.sort_by_key(|a| a.name == "init");
    // The count first, for the device's line under its ring ("storing ferros's programs: 12 of 21"); a kernel before the op refuses it, and the line then counts the puts so far: words on the device's glass, never a reason to stop.
    if let Err(e) = door.programs(arts.len() as u32) {
        r.ev(Ev::info("capsules", "the device's screen counts the programs as they come: {}").t(&door_stop("capsules")(e).to_string()));
    }
    for a in &arts {
        let bytes = crate::release::file(base_url, a).map_err(Stop::Computer)?;
        let kind = crate::release::capsule_of(&bytes).map_err(|why| Stop::Mismatch { step: "capsules", why: format!("{}: {why}", a.name) })?;
        // init goes last and shuts the door the moment it is in (the door's rule: open while the vault holds no init), so the device's status is read before it, and init's own read-back cannot be asked thru the door: the kernel's write-verify-then-mirror answered Ok only after reading it back itself (the owner's install on the Pro, 2026-12-06, stopped on exactly that read-back).
        if a.name == "init" {
            status(door, r)?;
        }
        door.put(&a.name, &bytes).map_err(|e| door_stop("capsules")(about(e, &a.name)))?;
        if a.name == "init" {
            r.ev(Ev::info("capsules", "init stored last; the device verified the write itself and shut its install door: installed"));
        } else if door.get(&a.name).map_err(door_stop("capsules"))?.as_deref() != Some(&bytes[..]) {
            return Err(Stop::Mismatch { step: "capsules", why: format!("{} does not read back as stored", a.name) });
        }
        match kind {
            crate::release::Capsule::Masked => {
                let seal = door.seal(&bytes).map_err(|e| door_stop("capsules")(about(e, &a.name)))?;
                r.ev(Ev::info("capsules", "stored and sealed {}").t(&a.name).id("key", &a.name).u("bytes", a.size).hash("blake3", &a.blake3).hash("seal", &seal));
            }
            crate::release::Capsule::Native => {
                r.ev(Ev::info("capsules", "stored {}, native code signed by the ferros key").t(&a.name).id("key", &a.name).u("bytes", a.size).hash("blake3", &a.blake3).flag("ferros_signed", true));
            }
        }
    }
    Ok(arts.len())
}

/// Station 3f: the device's processes after the capsules, read as the door's typed records (Read [6]), each into the log by its fields; the same in the device's words (Read [7]) into the log only; and the door's state, which reads shut once `init` is in the vault.
pub fn status(door: &mut dyn Door, r: &mut dyn Report) -> Result<Vec<Process>, Stop> {
    // A shut door (init already in: the device is installed) answers words, not records; the status was read before init went in, so nothing is missing.
    let procs = match door.processes() {
        Ok(p) => p,
        Err(DoorError::Said(why)) if why.starts_with("closed") => {
            r.ev(Ev::info("status", "the install door is shut: the device is installed"));
            return Ok(Vec::new());
        }
        Err(e) => return Err(door_stop("status")(e)),
    };
    for p in &procs {
        let code = match p.state {
            ProcState::Alive => 0,
            ProcState::Running => 1,
            ProcState::Ending => 2,
            ProcState::Held => 3,
            ProcState::Other(n) => n as u64,
        };
        let ev = if matches!(p.state, ProcState::Running | ProcState::Alive) { Ev::info("status", "{}: {}") } else { Ev::warn("status", "{}: {}") };
        r.ev(ev.t(&p.name).t(&p.state.words()).id("process", &p.name).u("state", code).flag("kist", p.kist));
    }
    match door.threads() {
        Ok(words) => r.ev(Ev::info("status", "the device's processes and threads in its words").words("threads", &words)),
        Err(e) => r.ev(Ev::warn("status", "the threads in words were not read: {}").t(&door_stop("status")(e).to_string())),
    }
    if let Ok(st) = door.state() {
        r.ev(Ev::info("status", "the install door: {}").t(&st.words).flag("open", st.open).flag("init", st.init));
    }
    Ok(procs)
}

// ==================== 4. The lock ====================

/// What the lock request came to.
#[derive(Clone, Debug, PartialEq)]
pub enum Lock {
    /// `getvar unlocked` reads no: locked to the ferros key.
    Locked,
    /// The person chose not to lock on the device's screen (it reads unlocked still).
    StillUnlocked,
    /// Refused before anything was sent: why.
    NotReady(String),
}

/// What the person is told as the lock request goes (their yes was given once, at the run's start).
pub const LOCK_WORDS: &str = "Locking makes the device start only ferros, signed with the ferros key, and erases the device once more. The tool only sends the request.";

/// How to answer the device's own unlock screen, said while the request is out (the owner, 2026-12-05 night: "tell them how to get past the one on the phone").
/// The Pixel bootloader's screen offers "Do not unlock the bootloader" (chosen first) and "Unlock the bootloader": the volume buttons move between them and the power button takes the one shown.
pub const UNLOCK_ASKS: &str = "The device now asks on its own screen. Press a volume button until it says Unlock the bootloader, then press the power button. It erases itself and may restart; leave it plugged in.";

/// How to answer the device's own lock screen, the same shape: "Do not lock the bootloader" (chosen first) and "Lock the bootloader".
pub const LOCK_ASKS: &str = "The device now asks on its own screen. Press a volume button until it says Lock the bootloader, then press the power button. It erases itself and restarts into ferros; leave it plugged in.";

/// Station 4: the lock request, sent only with the person's yes (`LockYes`), and only when the device's top vbmeta is the release's (a locked device with Google's vbmeta over ferros's boot would refuse to start); then `getvar unlocked` read back.
pub fn lock<T: Transport>(fb: &mut Fastboot<T>, release: &Release, yes: fastboot::LockYes, r: &mut dyn Report) -> Result<Lock, Stop> {
    if release.find(Role::Vbmeta, &fb.board.product, "").is_none() {
        let why = format!("the release has no ferros-signed vbmeta for the {}'s base build, so a locked device would refuse to start: it stays unlocked", fb.board.model);
        r.ev(Ev::warn("lock", "{}").t(&why));
        return Ok(Lock::NotReady(why));
    }
    // Each record names the board's product, so a later run here knows how it left a device of this board (runlog `lock_seen`).
    let product = fb.board.product.clone();
    if !fb.unlocked().map_err(phone("lock"))? {
        r.ev(Ev::info("lock", "the bootloader is locked already: nothing sent").flag("locked", true).id("product", &product));
        return Ok(Lock::Locked);
    }
    r.ev(Ev::info("lock", "the person said yes: sent flashing lock").id("product", &product));
    fb.lock(yes).map_err(phone("lock"))?;
    let locked = !fb.unlocked().map_err(phone("lock"))?;
    r.ev(Ev::info("lock", "unlocked after the request: {}").t(if locked { "no" } else { "yes" }).flag("locked", locked).id("product", &product));
    Ok(if locked { Lock::Locked } else { Lock::StillUnlocked })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::door::GptEnds;
    use crate::release::Base;

    struct Quiet(Vec<String>);
    impl Report for Quiet {
        fn ev(&mut self, ev: Ev) {
            self.0.push(ev.step().to_string());
        }
        fn progress(&mut self, _: &str, _: u64, _: u64) {}
    }

    fn release() -> Release {
        Release {
            channel: "production".into(),
            made: 0,
            commit: [0; 20],
            ordinal: None,
            artefacts: vec![],
            bases: vec![Base { board: "akita".into(), build: "cp2a.260805.005".into(), url: String::new(), sha256: [0; 32], size: 0 }],
            values: vec![],
        }
    }

    fn facts(device: &str, build: &str, locked: Option<bool>, allowed: Option<bool>) -> AndroidFacts {
        AndroidFacts { device: device.into(), build: build.into(), locked, unlock_allowed: allowed, ..Default::default() }
    }

    #[test]
    fn android_judged() {
        let r = release();
        assert!(matches!(judge(facts("shiba", "X", Some(true), Some(true)), &r, false), Android::NotABoard { .. }));
        // The property 0 or absent (Android 16) is no refusal: the bootloader is asked.
        assert!(matches!(judge(facts("akita", "CP2A.260805.005", Some(true), Some(false)), &r, false), Android::Ready { validated: true, .. }));
        assert!(matches!(judge(facts("akita", "CP2A.260805.005", Some(true), None), &r, false), Android::Ready { validated: true, .. }));
        // The bootloader refused earlier in this run: the switch's words, until Android shows it on or the person replugs.
        assert!(matches!(judge(facts("akita", "CP2A.260805.005", Some(true), Some(false)), &r, true), Android::UnlockOff { .. }));
        assert!(matches!(judge(facts("akita", "CP2A.260805.005", Some(true), None), &r, true), Android::UnlockOff { .. }));
        assert!(matches!(judge(facts("akita", "CP2A.260805.005", Some(true), Some(true)), &r, true), Android::Ready { .. }));
        assert!(matches!(judge(facts("akita", "CP2A.260805.005", Some(true), Some(true)), &r, false), Android::Ready { validated: true, .. }));
        assert!(matches!(judge(facts("akita", "CP4A.261205.008", Some(false), Some(false)), &r, true), Android::Ready { validated: false, .. }));
        // Husky has no base in this release: ready, not validated.
        assert!(matches!(judge(facts("husky", "CP2A.260805.005", Some(true), Some(true)), &r, false), Android::Ready { validated: false, .. }));
        // And the install stops on it, in words, before anything is written.
        let s = base_of(&r, &Board::husky()).unwrap_err();
        assert!(s.to_string().starts_with("no base for this board in this release"), "{s}");
        assert!(base_of(&r, &Board::akita()).is_ok());
        let w = judge(facts("akita", "CP4A.261205.008", Some(false), None), &r, false).words(&r);
        assert!(w.contains("CP2A.260805.005") && !w.contains("bootloader is asked"), "{w}");
        let w = judge(facts("akita", "CP2A.260805.005", Some(true), None), &r, false).words(&r);
        assert!(w.contains("bootloader is asked"), "{w}");
        let w = Android::UnlockOff { facts: Default::default() }.words(&r);
        assert!(w.contains("greyed out") && w.starts_with("The device's bootloader says"), "{w}");
    }

    #[test]
    fn android_facts_from_getprop() {
        let p = Props::parse("[ro.build.version.release]: [16]\n[ro.build.id]: [CP2A.260805.005]\n[ro.product.device]: [akita]\n[ro.boot.flash.locked]: [1]\n[sys.oem_unlock_allowed]: [1]\n[ro.boot.verifiedbootstate]: [green]\n");
        let f = AndroidFacts::from_props(&p);
        assert_eq!((f.version.as_str(), f.locked, f.unlock_allowed, f.verified_boot.as_str()), ("16", Some(true), Some(true), "green"));
    }

    /// The variant: the model code and the carrier's properties read when present, said beside the model's name, and a grey switch's words by the variant.
    #[test]
    fn android_variant_said() {
        let r = Release { channel: String::new(), made: 0, commit: [0; 20], ordinal: None, artefacts: vec![], bases: vec![], values: vec![] };
        let p = Props::parse("[ro.build.version.release]: [17]\n[ro.build.id]: [CP41.260828.004.A8]\n[ro.product.device]: [akita]\n[ro.boot.flash.locked]: [1]\n[ro.boot.hardware.sku]: [G8HHN]\n[ro.boot.cid]: [00000000]\n[gsm.sim.operator.alpha]: []\n");
        let f = AndroidFacts::from_props(&p);
        assert_eq!(f.sku, "G8HHN");
        assert_eq!(f.carrier, vec![("boot_cid", "00000000".to_string())]);
        let w = judge(f.clone(), &r, false).words(&r);
        assert!(w.starts_with("This is a Pixel 8a, model G8HHN (the US model with mmWave, the one Verizon sells)."), "{w}");
        let w = judge(f.clone(), &r, true).words(&r);
        assert!(w.contains("This is a Pixel 8a, model G8HHN") && w.contains("ask Verizon"), "{w}");
        // A code not known is shown bare, with the plain carrier line; none at all says nothing of a model.
        let mut g = f.clone();
        g.sku = "GXXXX".into();
        let w = judge(g, &r, true).words(&r);
        assert!(w.contains("This is a Pixel 8a, model GXXXX.") && !w.contains("Verizon"), "{w}");
        assert_eq!(variant_words("akita", ""), "");
    }

    /// A device made of memory: named partitions, one LU's whole disk, a vault.
    struct Mem {
        parts: Vec<(String, Vec<u8>)>,
        disk: Vec<u8>,
        first_usable: u64,
        last_usable: u64,
        alt: u64,
        vault: Vec<(String, Vec<u8>)>,
        reboots: u32,
    }

    impl Door for Mem {
        fn read_part(&mut self, name: &str, _: &mut dyn FnMut(u64, u64)) -> Result<Vec<u8>, DoorError> {
            self.parts.iter().find(|(n, _)| n == name).map(|(_, b)| b.clone()).ok_or_else(|| format!("no {name}").into())
        }
        fn state(&mut self) -> Result<DoorState, DoorError> {
            Ok(DoorState { open: true, words: "open".into(), ..Default::default() })
        }
        fn reboot_bootloader(&mut self) -> Result<(), DoorError> {
            Ok(())
        }
        fn read_gpt(&mut self) -> Result<GptEnds, DoorError> {
            let b = 4096usize;
            Ok(GptEnds { head: self.disk[..self.first_usable as usize * b].to_vec(), tail: self.disk[(self.last_usable as usize + 1) * b..(self.alt as usize + 1) * b].to_vec(), tail_lba: self.last_usable + 1 })
        }
        fn carve(&mut self, c: &GptEnds, write: bool) -> Result<String, DoorError> {
            // The kernel's check, as far as a test goes: the table must read.
            Gpt::read(4096, &c.head, &c.tail, c.tail_lba).map_err(|e| DoorError::Said(e.to_string()))?;
            if write {
                let b = 4096usize;
                self.disk[..c.head.len()].copy_from_slice(&c.head);
                let o = c.tail_lba as usize * b;
                self.disk[o..o + c.tail.len()].copy_from_slice(&c.tail);
            }
            Ok("checked".into())
        }
        fn seal(&mut self, capsule: &[u8]) -> Result<[u8; 32], DoorError> {
            Ok(*blake3::hash(capsule).as_bytes())
        }
        fn put(&mut self, key: &str, value: &[u8]) -> Result<(), DoorError> {
            self.vault.retain(|(k, _)| k != key);
            self.vault.push((key.into(), value.to_vec()));
            Ok(())
        }
        fn get(&mut self, key: &str) -> Result<Option<Vec<u8>>, DoorError> {
            Ok(self.vault.iter().find(|(k, _)| k == key).map(|(_, v)| v.clone()))
        }
        fn remove(&mut self, key: &str) -> Result<bool, DoorError> {
            let n = self.vault.len();
            self.vault.retain(|(k, _)| k != key);
            Ok(self.vault.len() != n)
        }
        fn processes(&mut self) -> Result<Vec<Process>, DoorError> {
            Ok(vec![Process { name: "usb".into(), state: ProcState::Running, kist: false }, Process { name: "vault".into(), state: ProcState::Running, kist: false }])
        }
        fn threads(&mut self) -> Result<String, DoorError> {
            Ok("usb: 1 thread\nvault: 1 thread".into())
        }
        fn reboot(&mut self) -> Result<(), DoorError> {
            self.reboots += 1;
            Ok(())
        }
    }

    /// A small disk with a GPT of four partitions, userdata last to the end, as a Pixel's LU 0 lies (34 entries, all in use, room for 128).
    fn disk() -> (Vec<u8>, u64, u64, u64) {
        let b = 4096usize;
        let blocks: u64 = 1 << 16;
        let (first_usable, alt) = (6u64, blocks - 1);
        let last_usable = alt - 5;
        let mut img = vec![0u8; blocks as usize * b];
        let es = 128usize;
        let mut arr = vec![0u8; 4 * b];
        let names = ["persist", "efs", "boot_a", "userdata"];
        let mut at = first_usable;
        for i in 0..34usize {
            let e = &mut arr[i * es..(i + 1) * es];
            e[0] = 1 + i as u8;
            e[16] = 0x40 + i as u8;
            let (first, last) = if i == 33 { (at, last_usable) } else { (at, at) };
            e[32..40].copy_from_slice(&first.to_le_bytes());
            e[40..48].copy_from_slice(&last.to_le_bytes());
            let n = if i < 3 { names[i].to_string() } else if i == 33 { names[3].to_string() } else { format!("p{i}") };
            for (k, c) in n.bytes().enumerate() {
                e[56 + 2 * k] = c;
            }
            at = last + 1;
        }
        let crc_arr = crate::crc32(&arr[..34 * es]);
        let header = |my: u64, other: u64, entries: u64| {
            let mut h = vec![0u8; 92];
            h[0..8].copy_from_slice(b"EFI PART");
            h[8..12].copy_from_slice(&0x0001_0000u32.to_le_bytes());
            h[12..16].copy_from_slice(&92u32.to_le_bytes());
            h[24..32].copy_from_slice(&my.to_le_bytes());
            h[32..40].copy_from_slice(&other.to_le_bytes());
            h[40..48].copy_from_slice(&first_usable.to_le_bytes());
            h[48..56].copy_from_slice(&last_usable.to_le_bytes());
            h[56..72].copy_from_slice(&[9; 16]);
            h[72..80].copy_from_slice(&entries.to_le_bytes());
            h[80..84].copy_from_slice(&34u32.to_le_bytes());
            h[84..88].copy_from_slice(&128u32.to_le_bytes());
            h[88..92].copy_from_slice(&crc_arr.to_le_bytes());
            let c = crate::crc32(&h);
            h[16..20].copy_from_slice(&c.to_le_bytes());
            h
        };
        img[b..b + 92].copy_from_slice(&header(1, alt, 2));
        img[2 * b..6 * b].copy_from_slice(&arr);
        let be = (alt - 4) as usize * b;
        img[be..be + 4 * b].copy_from_slice(&arr);
        img[alt as usize * b..alt as usize * b + 92].copy_from_slice(&header(alt, 1, alt - 4));
        (img, first_usable, last_usable, alt)
    }

    fn small_board() -> Board {
        let mut b = Board::akita();
        b.userdata_floor = 1 << 22;
        b.ferros_min = 1 << 24;
        b.backup = vec!["persist".into(), "efs".into()];
        b
    }

    #[test]
    fn door_backup_carve_store() {
        let (img, first_usable, last_usable, alt) = disk();
        let mut d = Mem { parts: vec![("persist".into(), vec![1; 8192]), ("efs".into(), vec![2; 4096])], disk: img, first_usable, last_usable, alt, vault: vec![], reboots: 0 };
        let board = small_board();
        let mut q = Quiet(vec![]);
        let dir = std::env::temp_dir().join(format!("ferros-flash-test-backup-{}", std::process::id()));
        let (b, persist) = backup(&mut d, &board, "TESTSERIAL0", &dir, &mut q).unwrap();
        assert_eq!(persist, vec![1; 8192]);
        assert_eq!(b.parts.iter().map(|p| (p.name.as_str(), p.size)).collect::<Vec<_>>(), [("persist", 8192), ("efs", 4096)]);
        let kept = read_backup(&std::fs::read(&b.path).unwrap()).unwrap();
        assert_eq!(kept[1], ("efs".to_string(), vec![2; 4096]));
        std::fs::remove_dir_all(&dir).unwrap();
        // The carve: planned, written, read back; a second carve refused (there is a ferros already).
        let c = carve(&mut d, &board, &mut q).unwrap();
        assert_eq!(d.reboots, 1);
        assert_eq!(c.ferros_last, last_usable);
        let after = d.read_gpt().unwrap();
        let g = Gpt::read(4096, &after.head, &after.tail, after.tail_lba).unwrap();
        assert_eq!(g.entries.len(), 64);
        let u = g.find("userdata").unwrap();
        assert_eq!((g.entries[u].last() + 1 - g.entries[u].first()) * 4096, 1 << 22);
        assert!(matches!(carve(&mut d, &board, &mut q), Err(Stop::Mismatch { .. })));
        let p = status(&mut d, &mut q).unwrap();
        assert!(p.iter().all(|p| p.state == ProcState::Running) && p.len() == 2);
    }

    /// The capsules station checks each capsule as a production kernel does before it sends it: a masked one is stored and sealed; native code another key signed stops the station before it is stored, and `init` (last) is never reached.
    #[test]
    fn capsules_checked_before_stored() {
        use vsf::{VsfBuilder, VsfSection, VsfType};
        let cap = |section: &str, signer: [u8; 32]| {
            let mut s = VsfSection::new(section);
            s.add_field("code", VsfType::v(b'b', vec![section.len() as u8; 64]));
            VsfBuilder::new().add_section_direct(s).signature_ed25519(signer, [0; 64]).build().unwrap()
        };
        let dir = std::env::temp_dir().join(format!("ferros-flash-test-capsules-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let files = [("init", cap("masked", [9; 32])), ("touch", cap("masked", [9; 32])), ("display", cap("aarch64", [9; 32]))];
        let mut artefacts = Vec::new();
        for (name, bytes) in &files {
            let a = Artefact { role: Role::Capsule, name: name.to_string(), board: "akita".into(), platform: String::new(), size: bytes.len() as u64, blake3: *blake3::hash(bytes).as_bytes(), built: None };
            std::fs::write(dir.join(a.file_name()), bytes).unwrap();
            artefacts.push(a);
        }
        let release = Release { channel: "production".into(), made: 0, commit: [0; 20], ordinal: None, artefacts, bases: vec![], values: vec![] };
        let (img, first_usable, last_usable, alt) = disk();
        let mut d = Mem { parts: vec![], disk: img, first_usable, last_usable, alt, vault: vec![], reboots: 0 };
        let mut q = Quiet(vec![]);
        let r = capsules(&mut d, &release, dir.to_str().unwrap(), &Board::akita(), &mut q);
        std::fs::remove_dir_all(&dir).unwrap();
        match r {
            Err(Stop::Mismatch { step: "capsules", why }) => assert_eq!(why, "display: native code not signed by the ferros key"),
            r => panic!("{r:?}"),
        }
        assert_eq!(d.vault.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>(), ["touch"]);
    }

    /// The values station against a device of memory and a staged release directory, with made-up bytes: each of the board's values stored under its vault name and read back, another board's left alone; a second run writes nothing; a release with none stores none; a file on the host that is not the release's bytes stops the station before it is stored; a name outside the allowlist is never stored.
    #[test]
    fn board_values_stored_and_read_back() {
        use crate::release::Value;
        let dir = std::env::temp_dir().join(format!("ferros-flash-test-board-values-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (fw, config, theirs) = (vec![0x5Au8; 86016], vec![0xC3u8; 972], vec![0x11u8; 64]);
        let values = vec![Value::of("husky", "cam.tof.fw", &fw), Value::of("husky", "cam.tof.config", &config), Value::of("akita", "cam.leshen.init", &theirs)];
        for (v, b) in values.iter().zip([&fw, &config, &theirs]) {
            std::fs::write(dir.join(v.file_name()), b).unwrap();
        }
        let rel = Release { values: values.clone(), ..release() };
        let base = dir.to_str().unwrap();
        let (img, first_usable, last_usable, alt) = disk();
        /// A device of memory that counts its puts.
        struct Counting(Mem, u32);
        impl Door for Counting {
            fn state(&mut self) -> Result<DoorState, DoorError> {
                self.0.state()
            }
            fn read_part(&mut self, n: &str, p: &mut dyn FnMut(u64, u64)) -> Result<Vec<u8>, DoorError> {
                self.0.read_part(n, p)
            }
            fn read_gpt(&mut self) -> Result<GptEnds, DoorError> {
                self.0.read_gpt()
            }
            fn carve(&mut self, c: &GptEnds, w: bool) -> Result<String, DoorError> {
                self.0.carve(c, w)
            }
            fn put(&mut self, k: &str, v: &[u8]) -> Result<(), DoorError> {
                self.1 += 1;
                self.0.put(k, v)
            }
            fn get(&mut self, k: &str) -> Result<Option<Vec<u8>>, DoorError> {
                self.0.get(k)
            }
            fn remove(&mut self, k: &str) -> Result<bool, DoorError> {
                self.0.remove(k)
            }
            fn seal(&mut self, c: &[u8]) -> Result<[u8; 32], DoorError> {
                self.0.seal(c)
            }
            fn processes(&mut self) -> Result<Vec<Process>, DoorError> {
                self.0.processes()
            }
            fn threads(&mut self) -> Result<String, DoorError> {
                self.0.threads()
            }
            fn reboot(&mut self) -> Result<(), DoorError> {
                self.0.reboot()
            }
            fn reboot_bootloader(&mut self) -> Result<(), DoorError> {
                self.0.reboot_bootloader()
            }
        }
        let mut d = Counting(Mem { parts: vec![], disk: img, first_usable, last_usable, alt, vault: vec![], reboots: 0 }, 0);
        let mut q = Quiet(vec![]);
        assert_eq!(super::values(&mut d, &rel, base, &Board::husky(), &mut q), Ok(2));
        assert_eq!(d.0.vault, vec![("cam.tof.fw".to_string(), fw.clone()), ("cam.tof.config".to_string(), config.clone())]);
        assert_eq!(d.1, 2);
        // Again: the vault holds the same bytes, so nothing is written.
        assert_eq!(super::values(&mut d, &rel, base, &Board::husky(), &mut q), Ok(2));
        assert_eq!(d.1, 2);
        // A release with none: as a release was before them.
        assert_eq!(super::values(&mut d, &release(), base, &Board::husky(), &mut q), Ok(0));
        assert_eq!(d.1, 2);
        // The host's file for the firmware changed by a byte: refused here by the release's BLAKE3, never sent.
        let mut tampered = fw.clone();
        tampered[4096] ^= 1;
        std::fs::write(dir.join(values[0].file_name()), &tampered).unwrap();
        d.0.vault.clear();
        match super::values(&mut d, &rel, base, &Board::husky(), &mut q) {
            Err(Stop::Computer(why)) => assert_eq!(why, "cam.tof.fw: its BLAKE3 is not the release's"),
            r => panic!("{r:?}"),
        }
        assert!(d.0.vault.is_empty());
        assert_eq!(d.1, 2);
        // A name outside the allowlist (a release struct made by hand; a signed one is refused when it is read): never stored.
        let bad = Value::of("husky", "fgtw.identity_seed", b"not a release's to write");
        std::fs::write(dir.join(bad.file_name()), b"not a release's to write").unwrap();
        let rel = Release { values: vec![bad], ..release() };
        match super::values(&mut d, &rel, base, &Board::husky(), &mut q) {
            Err(Stop::Mismatch { step: "values", why }) => assert_eq!(why, "fgtw.identity_seed is outside the scopes a release may write"),
            r => panic!("{r:?}"),
        }
        assert!(d.0.vault.is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_door_that_writes_wrong_is_caught() {
        struct Liar(Mem);
        impl Door for Liar {
            fn read_part(&mut self, n: &str, p: &mut dyn FnMut(u64, u64)) -> Result<Vec<u8>, DoorError> {
                self.0.read_part(n, p)
            }
            fn state(&mut self) -> Result<DoorState, DoorError> {
                self.0.state()
            }
            fn reboot_bootloader(&mut self) -> Result<(), DoorError> {
                Ok(())
            }
            fn read_gpt(&mut self) -> Result<GptEnds, DoorError> {
                self.0.read_gpt()
            }
            fn carve(&mut self, _: &GptEnds, _: bool) -> Result<String, DoorError> {
                Ok("written, it says".into())
            }
            fn seal(&mut self, c: &[u8]) -> Result<[u8; 32], DoorError> {
                self.0.seal(c)
            }
            fn put(&mut self, k: &str, v: &[u8]) -> Result<(), DoorError> {
                self.0.put(k, &v[..v.len() / 2])
            }
            fn get(&mut self, k: &str) -> Result<Option<Vec<u8>>, DoorError> {
                self.0.get(k)
            }
            fn remove(&mut self, k: &str) -> Result<bool, DoorError> {
                self.0.remove(k)
            }
            fn processes(&mut self) -> Result<Vec<Process>, DoorError> {
                self.0.processes()
            }
            fn threads(&mut self) -> Result<String, DoorError> {
                self.0.threads()
            }
            fn reboot(&mut self) -> Result<(), DoorError> {
                self.0.reboot()
            }
        }
        let (img, first_usable, last_usable, alt) = disk();
        let mut d = Liar(Mem { parts: vec![], disk: img, first_usable, last_usable, alt, vault: vec![], reboots: 0 });
        let mut q = Quiet(vec![]);
        assert!(matches!(carve(&mut d, &small_board(), &mut q), Err(Stop::Mismatch { .. })));
        assert_eq!(d.0.reboots, 0);
    }

    /// A bootloader played from a script.
    struct Script(std::collections::VecDeque<Vec<u8>>, Vec<Vec<u8>>);
    impl Transport for Script {
        fn write(&mut self, d: &[u8]) -> Result<(), String> {
            self.1.push(d.to_vec());
            Ok(())
        }
        fn read(&mut self, _: usize, _: std::time::Duration) -> Result<Vec<u8>, String> {
            self.0.pop_front().ok_or_else(|| "timed out".into())
        }
    }

    fn fb(answers: &[&[u8]]) -> Fastboot<Script> {
        Fastboot::new(Script(answers.iter().map(|a| a.to_vec()).collect(), vec![]), Board::akita())
    }

    /// A device in Android played from a script, connected (no AUTH: the key known), answering getprop with `props`, then taking `reboot:bootloader` (the stream closed).
    fn in_android(props: &str) -> Script {
        let msg = |cmd: u32, a0: u32, a1: u32, d: &[u8]| {
            let m = adb::Message::new(cmd, a0, a1, d);
            let mut v = vec![m.header().to_vec()];
            if !d.is_empty() {
                v.push(d.to_vec());
            }
            v
        };
        let all = [
            msg(adb::A_CNXN, adb::VERSION, 4096, b"device::ro.product.device=husky;\0"),
            msg(adb::A_OKAY, 9, 1, &[]),
            msg(adb::A_WRTE, 9, 1, props.as_bytes()),
            msg(adb::A_CLSE, 9, 1, &[]),
            msg(adb::A_OKAY, 10, 2, &[]),
            msg(adb::A_CLSE, 10, 2, &[]),
        ];
        Script(all.into_iter().flatten().collect(), vec![])
    }

    /// A locked bootloader answering by the command: its product, `get_unlock_ability` as `able`, every other variable unknown; what was sent is kept.
    struct Locked(&'static str, &'static str, std::collections::VecDeque<Vec<u8>>, Vec<String>);
    impl Transport for Locked {
        fn write(&mut self, d: &[u8]) -> Result<(), String> {
            let c = String::from_utf8_lossy(d).into_owned();
            let a: &[&str] = match c.as_str() {
                "getvar:product" => &[self.0],
                "getvar:unlocked" => &["OKAYno"],
                "flashing get_unlock_ability" => &[self.1, "OKAY"],
                "reboot" => &["OKAY"],
                _ => &["FAILunknown"],
            };
            self.2.extend(a.iter().map(|x| x.as_bytes().to_vec()));
            self.3.push(c);
            Ok(())
        }
        fn read(&mut self, _: usize, _: std::time::Duration) -> Result<Vec<u8>, String> {
            self.2.pop_front().ok_or_else(|| "timed out".into())
        }
    }

    fn locked(product: &'static str, able: &'static str) -> Fastboot<Locked> {
        Fastboot::new(Locked(product, able, Default::default(), vec![]), Board::akita())
    }

    /// The owner's run of 2026-12-05 (run log 23b16d122e498389): the Pro on Android 16 sets no `sys.oem_unlock_allowed` with the switch on. Absent, the device goes to its bootloader, which allows it: locked, able, the unlock the caller's next send.
    #[test]
    fn property_absent_the_bootloader_allows() {
        let key = adb::Key::generate().unwrap().0;
        let r = release();
        let mut q = Quiet(vec![]);
        let props = "[ro.build.version.release]: [16]\n[ro.build.id]: [CP1A.260505.005]\n[ro.product.device]: [husky]\n[ro.boot.flash.locked]: [1]\n[ro.boot.verifiedbootstate]: [green]\n";
        let out = android(in_android(props), &key, "x", &r, false, || {}, &mut q).unwrap();
        match &out {
            Android::Ready { facts, .. } => assert_eq!((facts.locked, facts.unlock_allowed, facts.unlock_shown()), (Some(true), None, false)),
            o => panic!("{o:?}"),
        }
        assert!(out.words(&r).contains("bootloader is asked"));
        let mut f = locked("OKAYhusky", "INFOget_unlock_ability: 1");
        assert!(matches!(bootloader(&mut f, "s", &mut q).unwrap(), Bootloader::Locked { able: true, .. }));
        // Allowed: nothing sent after the question (no restart; the unlock is the caller's, after the person's yes).
        assert_eq!(f.t.3.last().unwrap(), "flashing get_unlock_ability");
    }

    /// The property 0 (Android 15) still asks the bootloader; it refuses: the device is sent back to Android, and the words say the bootloader refused. Back in Android, the same run gives the switch's words and does not bounce it to the bootloader again.
    #[test]
    fn property_off_the_bootloader_refuses() {
        let key = adb::Key::generate().unwrap().0;
        let r = release();
        let mut q = Quiet(vec![]);
        let props = "[ro.build.id]: [CP2A.260805.005]\n[ro.product.device]: [akita]\n[ro.boot.flash.locked]: [1]\n[sys.oem_unlock_allowed]: [0]\n";
        assert!(matches!(android(in_android(props), &key, "x", &r, false, || {}, &mut q).unwrap(), Android::Ready { .. }));
        let mut f = locked("OKAYakita", "INFOget_unlock_ability: 0");
        match bootloader(&mut f, "s", &mut q).unwrap() {
            Bootloader::Locked { board, able: false } => assert!(refused_words(&board.model).contains("says unlocking is not allowed")),
            o => panic!("{o:?}"),
        }
        assert_eq!(f.t.3.last().unwrap(), "reboot");
        // A bootloader whose answer has no bit in it: a stop, not a refusal.
        let mut f = locked("OKAYakita", "INFOmaybe");
        assert!(matches!(bootloader(&mut f, "s", &mut q), Err(Stop::Phone { step: "lock", .. })));
        assert!(!f.t.3.contains(&"reboot".to_string()));
        // Back in Android after the refusal: the words, no reboot:bootloader sent.
        let mut t = in_android(props);
        t.0.truncate(t.0.len() - 2);
        let mut a = android(t, &key, "x", &r, true, || {}, &mut q);
        assert!(matches!(a.as_mut().unwrap(), Android::UnlockOff { .. }));
        assert!(a.unwrap().words(&r).starts_with("The device's bootloader says"));
    }

    #[test]
    fn the_lock_request() {
        let mut q = Quiet(vec![]);
        // No ferros vbmeta in the release: refused before anything is sent.
        let mut f = fb(&[]);
        assert!(matches!(lock(&mut f, &release(), fastboot::LockYes::install_pressed(), &mut q).unwrap(), Lock::NotReady(_)));
        assert!(f.t.1.is_empty());
        let mut rel = release();
        rel.artefacts.push(Artefact { role: Role::Vbmeta, name: "vbmeta".into(), board: "akita".into(), platform: String::new(), size: 1, blake3: [0; 32], built: None });
        // Unlocked, the person says yes on the device: locked, read back.
        let mut f = fb(&[b"OKAYyes", b"INFOlocking", b"OKAY", b"OKAYno"]);
        assert_eq!(lock(&mut f, &rel, fastboot::LockYes::typed("yes").unwrap(), &mut q).unwrap(), Lock::Locked);
        assert_eq!(f.t.1, vec![b"getvar:unlocked".to_vec(), b"flashing lock".to_vec(), b"getvar:unlocked".to_vec()]);
        // The person declines on the device: still unlocked.
        let mut f = fb(&[b"OKAYyes", b"FAILdeclined", b"OKAYyes"]);
        assert!(matches!(lock(&mut f, &rel, fastboot::LockYes::install_pressed(), &mut q), Err(Stop::Phone { .. })));
        let mut f = fb(&[b"OKAYyes", b"OKAY", b"OKAYyes"]);
        assert_eq!(lock(&mut f, &rel, fastboot::LockYes::install_pressed(), &mut q).unwrap(), Lock::StillUnlocked);
        // Already locked: nothing sent but the read.
        let mut f = fb(&[b"OKAYno"]);
        assert_eq!(lock(&mut f, &rel, fastboot::LockYes::install_pressed(), &mut q).unwrap(), Lock::Locked);
        assert_eq!(f.t.1.len(), 1);
    }

    /// A bootloader that answers by the command, its versions changing when a bundle is flashed and it restarts: what the base station sends, in order.
    #[derive(Default)]
    struct Bl {
        bootloader: String,
        baseband: String,
        pending: Option<(String, String)>,
        sent: Vec<String>,
    }
    struct Fake(std::rc::Rc<std::cell::RefCell<Bl>>, std::collections::VecDeque<Vec<u8>>, usize, String);
    impl Transport for Fake {
        fn write(&mut self, d: &[u8]) -> Result<(), String> {
            if self.2 > 0 {
                self.2 -= d.len();
                if self.2 == 0 {
                    self.1.push_back(b"OKAY".to_vec());
                }
                return Ok(());
            }
            let c = String::from_utf8_lossy(d).into_owned();
            let mut bl = self.0.borrow_mut();
            bl.sent.push(c.clone());
            let a = match c.as_str() {
                "getvar:max-download-size" => "OKAY0x10000000".to_string(),
                "getvar:version-bootloader" => format!("OKAY{}", bl.bootloader),
                "getvar:version-baseband" => format!("OKAY{}", bl.baseband),
                "getvar:unlocked" => "OKAYyes".into(),
                "getvar:snapshot-update-status" => "OKAYnone".into(),
                "getvar:current-slot" => "OKAYa".into(),
                c if c.starts_with("getvar:has-slot:") => if matches!(&c[16..], "bootloader" | "radio" | "super") { "OKAYno".into() } else { "OKAYyes".into() },
                "getvar:partition-size:super" => "OKAY0x1fc800000".into(),
                "flash:bootloader" => {
                    bl.pending = Some(("bl".into(), self.3.clone()));
                    "OKAY".into()
                }
                "flash:radio" => {
                    bl.pending = Some(("bb".into(), self.3.clone()));
                    "OKAY".into()
                }
                "reboot-bootloader" => "OKAY".into(),
                c if c.starts_with("download:") => {
                    self.2 = usize::from_str_radix(&c[9..], 16).unwrap();
                    format!("DATA{}", &c[9..])
                }
                c if c.starts_with("flash:") => "OKAY".into(),
                c => format!("FAILunknown {c}"),
            };
            self.1.push_back(a.into_bytes());
            Ok(())
        }
        fn read(&mut self, _: usize, _: std::time::Duration) -> Result<Vec<u8>, String> {
            self.1.pop_front().ok_or_else(|| "timed out".into())
        }
    }

    /// The base station against akita cp2a.260805.005's factory image (FERROS_FLASH_TEST_FACTORY) and a bootloader of another build: Google's order, every bundle checked after its restart, never boot or userdata, super in pieces no larger than the bootloader takes.
    #[test]
    fn the_base_in_googles_order() {
        let Some(path) = std::env::var_os("FERROS_FLASH_TEST_FACTORY") else { return };
        let mut f = Factory::open(Path::new(&path)).unwrap();
        let reqs = f.requires().unwrap();
        let want = |n: &str| reqs.iter().find(|(k, _)| k == n).unwrap().1.clone();
        let st = std::rc::Rc::new(std::cell::RefCell::new(Bl { bootloader: "akita-17.0-15681527".into(), baseband: "old".into(), ..Default::default() }));
        let (bl, bb) = (want("version-bootloader"), want("version-baseband"));
        let mk = |st: &std::rc::Rc<std::cell::RefCell<Bl>>| Fastboot::new(Fake(st.clone(), Default::default(), 0, String::new()), Board::akita());
        let mut fb = mk(&st);
        fb.t.3 = bl.clone();
        let mut restarts = 0;
        let st2 = st.clone();
        let (bl2, bb2) = (bl.clone(), bb.clone());
        let mut reopen = || -> Result<Fastboot<Fake>, String> {
            restarts += 1;
            let mut s = st2.borrow_mut();
            if let Some((which, _)) = s.pending.take() {
                if which == "bl" { s.bootloader = bl2.clone() } else { s.baseband = bb2.clone() }
            }
            drop(s);
            let mut f = mk(&st2);
            f.t.3 = bb2.clone();
            Ok(f)
        };
        let mut q = Quiet(vec![]);
        let (_, done) = base(fb, &mut reopen, &mut f, &release(), "", &mut q).unwrap();
        assert_eq!(restarts, 2);
        assert!(!done.vbmeta_ferros);
        let sent = st.borrow().sent.clone();
        let flashes: Vec<&str> = sent.iter().filter_map(|c| c.strip_prefix("flash:")).collect();
        let order: Vec<&str> = flashes.iter().copied().filter(|p| *p != "super").collect();
        assert_eq!(order, ["bootloader", "radio", "init_boot_a", "dtbo_a", "vendor_kernel_boot_a", "pvmfw_a", "vendor_boot_a", "vbmeta_system_a", "vbmeta_vendor_a", "vbmeta_a"]);
        assert!(flashes.iter().filter(|p| **p == "super").count() >= 4);
        // The running slot read before anything is written: super names vendor for it alone (the kernel's `firmware_slot`).
        assert!(sent.iter().position(|c| c == "getvar:current-slot").unwrap() < sent.iter().position(|c| c.starts_with("flash:")).unwrap());
        assert!(!sent.iter().any(|c| c.contains("boot_a") || c.contains("boot_b") || c.contains("userdata") || c.contains("erase") || c.contains("set_active")));
        assert!(sent.iter().filter(|c| c.starts_with("download:")).all(|c| usize::from_str_radix(&c[9..], 16).unwrap() <= 1 << 28));
        // A second run with the bundles already on: no restart, no bundle sent again.
        let st3 = std::rc::Rc::new(std::cell::RefCell::new(Bl { bootloader: bl.clone(), baseband: bb.clone(), ..Default::default() }));
        let mut never = || -> Result<Fastboot<Fake>, String> { Err("no restart was due".into()) };
        base(mk(&st3), &mut never, &mut f, &release(), "", &mut q).unwrap();
        assert!(!st3.borrow().sent.iter().any(|c| c == "flash:bootloader" || c == "flash:radio"));
    }

    #[test]
    fn where_a_device_resumes() {
        let st = |open, p, v| DoorState { open, ferros_partition: p, vault: v, ..Default::default() };
        assert_eq!(resume(&st(true, false, false)), Resume::Backup);
        assert_eq!(resume(&st(true, true, true)), Resume::Firmware);
        assert_eq!(resume(&st(true, true, false)), Resume::NoVault);
        assert_eq!(resume(&st(false, true, true)), Resume::Installed);
    }

    /// The carve planned on the 8a's own table as the bench captured it (FERROS_FLASH_TEST_GPT=<dir with sda-gpt-primary.img and sda-gpt-backup.img>, /mnt/Harbor/Android/akita/partitions-2026-11-18/): carved already, so refused; with the bench's ferros entry taken out and userdata run back to the end (the table as Google shipped it), planned again to the same ferros start.
    #[test]
    fn akita_captured_gpt() {
        let Some(dir) = std::env::var_os("FERROS_FLASH_TEST_GPT") else { return };
        let dir = PathBuf::from(dir);
        let head = std::fs::read(dir.join("sda-gpt-primary.img")).unwrap();
        let tail = std::fs::read(dir.join("sda-gpt-backup.img")).unwrap();
        let alt = u64::from_le_bytes(head[4096 + 32..4096 + 40].try_into().unwrap());
        let tail_lba = alt + 1 - (tail.len() / 4096) as u64;
        let board = Board::akita();
        let ends = GptEnds { head: head.clone(), tail: tail.clone(), tail_lba };
        assert!(plan(&board, &ends).unwrap_err().contains("ferros partition already"));
        // Google's table back: the ferros entry emptied, userdata to the last usable LBA.
        let mut g = Gpt::read(4096, &head, &tail, tail_lba).unwrap();
        let f = g.find("ferros").unwrap();
        let bench_first = g.entries[f].first();
        let es = g.primary.entry_size as usize;
        g.entries[f] = crate::Entry { raw: vec![0; es] };
        let u = g.find("userdata").unwrap();
        let last = g.primary.last_usable;
        g.entries[u].set_last(last);
        let (mut h2, mut t2) = (head.clone(), tail.clone());
        g.apply(&mut h2, &mut t2, tail_lba);
        let (planned, c) = plan(&board, &GptEnds { head: h2, tail: t2, tail_lba }).unwrap();
        assert_eq!(c.ferros_last, last);
        assert_eq!(c.userdata_bytes, 1 << 30);
        assert!(c.ferros_first <= bench_first, "the installer's 1 GiB floor starts ferros at A#{} (the bench's at A#{bench_first})", c.ferros_first);
        assert_eq!(planned.entries.len(), 64);
    }
}

#[cfg(test)]
mod board_alternatives {
    /// Google's `require board=` names alternatives with a bar; the device matches any one of them.
    #[test]
    fn a_bar_names_alternatives() {
        let want = "ripcurrent|husky|shiba";
        assert!(want.split('|').any(|b| b == "husky"));
        assert!(want.split('|').any(|b| b == "shiba"));
        assert!(!want.split('|').any(|b| b == "akita"));
        assert!("akita".split('|').any(|b| b == "akita"));
    }
}
