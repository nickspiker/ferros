//! The fastboot transport on a real device: nusb (plain Rust on Linux, macOS and Windows, no libusb), the crate the bridge already uses.
//! A bootloader in fastboot shows one interface of class G#FF, subclass G#42, protocol G#03 with a bulk endpoint each way; that triple finds it, whatever its USB ids.
//! On Windows nusb needs the WinUSB driver bound to that interface; when it is not, the guide installs Google's own USB driver package (the CLI's driver.rs).
//! `watch` is the live detector (the GUI's device silhouette): nusb's hotplug stream, a scan on each arrival or departure, never a poll; `wait` is the same stream with a deadline, for a device the tool has just restarted.
//! The same pipe carries ADB (adb.rs): a device in Android shows an interface of class G#FF, subclass G#42, protocol G#01 when USB debugging is on.

use crate::fastboot::Transport;
use crate::runlog::Ev;
use nusb::transfer::{Direction, EndpointType, RequestBuffer};
use std::sync::Arc;
use std::time::Duration;

const CLASS: u8 = 0xFF;
const SUBCLASS: u8 = 0x42;
const PROTOCOL: u8 = 0x03;

/// A device in fastboot as the computer lists it, before it is opened.
#[derive(Clone, Debug)]
pub struct Found {
    pub vid: u16,
    pub pid: u16,
    pub serial: String,
    pub bus: u8,
    pub interface: u8,
    /// The interface's protocol: G#03 fastboot, G#01 ADB (both class G#FF, subclass G#42), so it is named as it is.
    pub protocol: u8,
    pub info: nusb::DeviceInfo,
}

/// A Google device as this computer sees it.
#[derive(Clone, Debug)]
pub enum Seen {
    /// A bootloader in fastboot, its interface found.
    Fastboot(Found),
    /// A Google device this computer cannot open (on Windows: no WinUSB driver bound to it; on Linux: no udev rule), with the system's own words.
    NoDriver { vid: u16, pid: u16, why: String },
    /// A Google device that is not in fastboot (the device in Android): its USB ids, the product its descriptor names ("Pixel 8a"), and its ADB interface when USB debugging is on (absent: debugging is off, or the device is set to charge only and shows no ADB).
    Other { vid: u16, pid: u16, product: String, adb: Option<Found> },
    /// A device already running ferros (its own USB ids).
    Ferros { product: String },
}

const GOOGLE: u16 = 0x18D1;
/// ferros's own USB ids (pid.codes, docs/FLASHER.md).
pub const FERROS_VID: u16 = 0x1209;
pub const FERROS_PID: u16 = 0x4665;
/// The ADB interface (G#FF, G#42, G#01) of a device in Android, checked on Windows so the driver goes on before the device is even in its bootloader.
const ADB_PROTOCOL: u8 = 0x01;

fn found(d: &nusb::DeviceInfo, interface: u8, protocol: u8) -> Found {
    Found {
        vid: d.vendor_id(),
        pid: d.product_id(),
        serial: d.serial_number().unwrap_or("").to_string(),
        bus: d.bus_number(),
        interface,
        protocol,
        info: d.clone(),
    }
}

/// The number of the interface with this protocol (fastboot's or ADB's, both class G#FF subclass G#42) in an opened device's active configuration.
fn interface_in(dev: &nusb::Device, protocol: u8) -> Option<u8> {
    let config = dev.active_configuration().ok()?;
    for i in config.interfaces() {
        for a in i.alt_settings() {
            if a.class() == CLASS && a.subclass() == SUBCLASS && a.protocol() == protocol {
                return Some(a.interface_number());
            }
        }
    }
    None
}

/// Every device in fastboot on this computer, and every other Google device with why it is not one.
/// Windows lists no interfaces for a device with one interface (nusb reads them only from a composite device's children), so a Google device listed with none is opened and its configuration read: a bootloader without the WinUSB driver fails that open, which is how a missing driver shows.
pub fn scan() -> Result<Vec<Seen>, String> {
    let all = nusb::list_devices().map_err(|e| format!("listing USB devices: {e}"))?;
    let mut out = Vec::new();
    for d in all {
        if let Some(i) = d
            .interfaces()
            .find(|i| i.class() == CLASS && i.subclass() == SUBCLASS && i.protocol() == PROTOCOL)
        {
            out.push(Seen::Fastboot(found(&d, i.interface_number(), PROTOCOL)));
            continue;
        }
        // A device already running ferros (its own USB ids): not in its bootloader either.
        if d.vendor_id() == FERROS_VID && d.product_id() == FERROS_PID {
            out.push(Seen::Ferros { product: d.product_string().unwrap_or("ferros").to_string() });
            continue;
        }
        if d.vendor_id() != GOOGLE {
            continue;
        }
        let (vid, pid) = (d.vendor_id(), d.product_id());
        let product = d.product_string().unwrap_or("").to_string();
        if d.interfaces().next().is_none() {
            match d.open() {
                Err(e) => out.push(Seen::NoDriver {
                    vid,
                    pid,
                    why: e.to_string(),
                }),
                Ok(dev) => match interface_in(&dev, PROTOCOL) {
                    Some(n) => out.push(Seen::Fastboot(found(&d, n, PROTOCOL))),
                    None => {
                        let adb = interface_in(&dev, ADB_PROTOCOL).map(|n| found(&d, n, ADB_PROTOCOL));
                        out.push(Seen::Other { vid, pid, product, adb })
                    }
                },
            }
            continue;
        }
        // A device in Android: on Windows, whether its ADB interface has a driver (the same package covers it and the bootloader).
        let adb = d
            .interfaces()
            .find(|i| {
                i.class() == CLASS && i.subclass() == SUBCLASS && i.protocol() == ADB_PROTOCOL
            })
            .map(|i| i.interface_number());
        match adb {
            Some(n) if cfg!(windows) => {
                match d.open().and_then(|dev| dev.claim_interface(n).map(|_| ())) {
                    // Held by another program (an adb server): a driver is bound, or nothing could hold it; the Android station frees it when it opens it.
                    Err(e) if busy(&e) => out.push(Seen::Other { vid, pid, product, adb: Some(found(&d, n, ADB_PROTOCOL)) }),
                    Err(e) => out.push(Seen::NoDriver {
                        vid,
                        pid,
                        why: e.to_string(),
                    }),
                    Ok(()) => out.push(Seen::Other { vid, pid, product, adb: Some(found(&d, n, ADB_PROTOCOL)) }),
                }
            }
            Some(n) => out.push(Seen::Other { vid, pid, product, adb: Some(found(&d, n, ADB_PROTOCOL)) }),
            None => out.push(Seen::Other { vid, pid, product, adb: None }),
        }
    }
    Ok(out)
}

/// A waker that unparks the thread waiting on the hotplug stream.
struct Unpark(std::thread::Thread);

impl std::task::Wake for Unpark {
    fn wake(self: Arc<Self>) {
        self.0.unpark();
    }
}

/// The devices on this computer as they change: `seen` is called once with what is there now, and again after every USB arrival or departure (nusb's hotplug stream: udev's netlink on Linux, IOKit on macOS, device notifications on Windows), each time with a fresh `scan`.
/// Nothing is asked on a timer: between events the thread is parked, woken by the stream's own waker.
/// It holds the thread it runs on and returns only when the stream ends, or when `seen` returns false.
pub fn watch(mut seen: impl FnMut(Result<Vec<Seen>, String>) -> bool) -> Result<(), String> {
    use std::task::{Context, Poll};
    let mut stream = Box::pin(nusb::watch_devices().map_err(|e| format!("watching USB devices: {e}"))?);
    if !seen(scan()) {
        return Ok(());
    }
    let waker = std::task::Waker::from(Arc::new(Unpark(std::thread::current())));
    let mut cx = Context::from_waker(&waker);
    loop {
        match futures_core::Stream::poll_next(stream.as_mut(), &mut cx) {
            Poll::Ready(Some(_)) => {
                if !seen(scan()) {
                    return Ok(());
                }
            }
            Poll::Ready(None) => return Ok(()),
            Poll::Pending => std::thread::park(),
        }
    }
}

/// Wait for what `pick` finds among the devices on this computer, rescanning on each USB arrival or departure (nusb's hotplug stream, as `watch`), never on a timer; `deadline` is the one bound, how long a person is told the device has to come back before the tool says it has not (a device restarting into its bootloader or into ferros reappears within about a minute).
pub fn wait<T>(deadline: std::time::Duration, mut pick: impl FnMut(&[Seen]) -> Option<T>) -> Result<T, String> {
    use std::task::{Context, Poll};
    let end = std::time::Instant::now() + deadline;
    let mut stream = Box::pin(nusb::watch_devices().map_err(|e| format!("watching USB devices: {e}"))?);
    if let Some(t) = pick(&scan()?) {
        return Ok(t);
    }
    let waker = std::task::Waker::from(Arc::new(Unpark(std::thread::current())));
    let mut cx = Context::from_waker(&waker);
    loop {
        match futures_core::Stream::poll_next(stream.as_mut(), &mut cx) {
            Poll::Ready(Some(_)) => {
                if let Some(t) = pick(&scan()?) {
                    return Ok(t);
                }
            }
            Poll::Ready(None) => return Err("the USB watch ended".into()),
            Poll::Pending => {
                let now = std::time::Instant::now();
                if now >= end {
                    return Err(format!("nothing came back on USB in A#{} s", deadline.as_secs()));
                }
                std::thread::park_timeout(end - now);
            }
        }
    }
}

/// The device in fastboot with this serial, once it is there (after a `reboot-bootloader` or an ADB `reboot:bootloader`).
pub fn wait_fastboot(serial: &str, deadline: std::time::Duration) -> Result<Found, String> {
    wait(deadline, |seen| {
        seen.iter().find_map(|s| match s {
            Seen::Fastboot(f) if serial.is_empty() || f.serial == serial => Some(f.clone()),
            _ => None,
        })
    })
}

/// A device in Android with its ADB interface up: the first one seen.
pub fn wait_adb(deadline: std::time::Duration) -> Result<Found, String> {
    wait(deadline, |seen| {
        seen.iter().find_map(|s| match s {
            Seen::Other { adb: Some(f), .. } => Some(f.clone()),
            _ => None,
        })
    })
}

/// A device running ferros, once it has enumerated.
pub fn wait_ferros(deadline: std::time::Duration) -> Result<(), String> {
    wait(deadline, |seen| seen.iter().any(|s| matches!(s, Seen::Ferros { .. })).then_some(()))
}

/// Every device in fastboot on this computer.
pub fn list() -> Result<Vec<Found>, String> {
    Ok(scan()?
        .into_iter()
        .filter_map(|s| {
            if let Seen::Fastboot(f) = s {
                Some(f)
            } else {
                None
            }
        })
        .collect())
}

/// An opened device: its claimed interface and bulk endpoints.
pub struct Usb {
    rt: tokio::runtime::Runtime,
    interface: nusb::Interface,
    ep_out: u8,
    ep_in: u8,
}

/// Why a device's interface could not be opened.
#[derive(Clone, Debug, PartialEq)]
pub enum OpenError {
    /// Another program on this computer holds the interface (the claim was refused as busy), in words that say what usually holds it.
    Held(String),
    /// Anything else, in the system's own words.
    Failed(String),
}

impl OpenError {
    /// The station's stop: a held interface is this computer's doing, not the device's answer.
    pub fn stop(self, step: &'static str) -> crate::install::Stop {
        match self {
            OpenError::Held(why) => crate::install::Stop::Held { step, why },
            OpenError::Failed(why) => crate::install::Stop::Phone { step, why },
        }
    }
}

impl From<OpenError> for String {
    fn from(e: OpenError) -> String {
        match e {
            OpenError::Held(s) | OpenError::Failed(s) => s,
        }
    }
}

/// Whether a refused claim means another program holds the interface.
/// Linux says EBUSY (std's ResourceBusy); nusb on macOS turns IOKit's exclusive-access refusal into an error of kind Other whose words are its only mark; Windows refuses a WinUSB interface another process has open with ERROR_ACCESS_DENIED (A#5).
pub fn busy(e: &std::io::Error) -> bool {
    e.kind() == std::io::ErrorKind::ResourceBusy
        || (cfg!(target_os = "macos") && e.to_string().contains("exclusive access"))
        || (cfg!(windows) && e.raw_os_error() == Some(5))
}

/// The interface as a person is told it, from its protocol.
pub fn interface_name(protocol: u8) -> &'static str {
    match protocol {
        PROTOCOL => "fastboot",
        ADB_PROTOCOL => "ADB",
        _ => "USB",
    }
}

/// The words when another program still holds the interface, naming what usually does.
pub fn held_words(protocol: u8) -> String {
    let who = match protocol {
        ADB_PROTOCOL => "an adb server, or another flasher",
        PROTOCOL => "fastboot, or another flasher",
        _ => "another flasher",
    };
    format!("another program on this computer holds the device's {} interface ({who}): close it and run this again", interface_name(protocol))
}

/// The same device listed again after another program let it go: by its bus and address, else by its serial and USB ids should it have enumerated anew.
fn listed_again(f: &Found) -> Option<nusb::DeviceInfo> {
    let all: Vec<_> = nusb::list_devices().ok()?.collect();
    let same = |d: &&nusb::DeviceInfo| d.vendor_id() == f.vid && d.product_id() == f.pid;
    all.iter()
        .filter(same)
        .find(|d| d.bus_number() == f.bus && d.device_address() == f.info.device_address())
        .or_else(|| all.iter().filter(same).find(|d| !f.serial.is_empty() && d.serial_number() == Some(f.serial.as_str())))
        .cloned()
}

/// Stops the adb server on this computer when an `adb` is on PATH: true when one ran and succeeded (no `adb` on PATH is a failed spawn, so false).
/// `adb kill-server` returns once the server has closed its end of the socket, so the server is exiting by then and its claim goes with it.
fn stop_adb_server() -> bool {
    use std::process::{Command, Stdio};
    Command::new("adb")
        .arg("kill-server")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

/// One open and claim of `interface`, or why not: a busy claim apart from every other failure.
fn claim(info: &nusb::DeviceInfo, f: &Found) -> Result<(nusb::Device, nusb::Interface), OpenError> {
    let device = info.open().map_err(|e| OpenError::Failed(format!("opening the device: {e}")))?;
    match device.claim_interface(f.interface) {
        Ok(i) => Ok((device, i)),
        Err(e) if busy(&e) => Err(OpenError::Held(held_words(f.protocol))),
        Err(e) => Err(OpenError::Failed(format!("claiming its {} interface: {e}", interface_name(f.protocol)))),
    }
}

impl Usb {
    /// The device's interface opened and claimed; one another program holds is said so in `held_words`, with no attempt to free it.
    pub fn open(f: &Found) -> Result<Usb, String> {
        let (device, interface) = claim(&f.info, f)?;
        Self::bind(device, interface, f)
    }

    /// As `open`, and when the device's ADB interface is held, the adb server is stopped once (a running adb server claims every ADB interface it sees, and only those), noted as a record, and the claim made again once the interface is free.
    /// Still held after that, or no `adb` on PATH to stop, it is `OpenError::Held`.
    pub fn open_noting(f: &Found, note: &mut dyn FnMut(Ev)) -> Result<Usb, OpenError> {
        let mut got = claim(&f.info, f);
        if matches!(got, Err(OpenError::Held(_))) && f.protocol == ADB_PROTOCOL && stop_adb_server() {
            note(Ev::info("usb", "a running adb server held the device; stopped it"));
            // WHY a bound: this waits on another process (the exiting adb server) to let go of the interface, not on the device or the person, and a process that never lets go is a stop, never a wait without end.
            // PROOF of its size: the server is already exiting when kill-server returns and its claim goes with its file handles within milliseconds; A#16 tries A#128 ms apart (about two seconds) is ample, and an adb another program restarts (an IDE) holds it past any bound, which is the stop.
            for _ in 0..1 << 4 {
                std::thread::sleep(Duration::from_millis(1 << 7));
                let Some(info) = listed_again(f) else { continue };
                got = claim(&info, f);
                if !matches!(got, Err(OpenError::Held(_))) {
                    break;
                }
            }
        }
        let (device, interface) = got?;
        Self::bind(device, interface, f).map_err(OpenError::Failed)
    }

    /// The claimed interface's bulk endpoints and the runtime its transfers run on.
    fn bind(device: nusb::Device, interface: nusb::Interface, f: &Found) -> Result<Usb, String> {
        let config = device
            .active_configuration()
            .map_err(|e| format!("reading its configuration: {e}"))?;
        let (mut ep_out, mut ep_in) = (None, None);
        for i in config.interfaces() {
            for alt in i
                .alt_settings()
                .filter(|a| a.interface_number() == f.interface)
            {
                for ep in alt.endpoints() {
                    match (ep.direction(), ep.transfer_type()) {
                        (Direction::Out, EndpointType::Bulk) => ep_out = Some(ep.address()),
                        (Direction::In, EndpointType::Bulk) => ep_in = Some(ep.address()),
                        _ => {}
                    }
                }
            }
        }
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .map_err(|e| e.to_string())?;
        Ok(Usb {
            rt,
            interface,
            ep_out: ep_out.ok_or("no bulk OUT endpoint")?,
            ep_in: ep_in.ok_or("no bulk IN endpoint")?,
        })
    }
}

impl Transport for Usb {
    fn write(&mut self, data: &[u8]) -> Result<(), String> {
        let (i, ep) = (&self.interface, self.ep_out);
        self.rt.block_on(async {
            tokio::select! {
                c = i.bulk_out(ep, data.to_vec()) => c.status.map(|_| ()).map_err(|e| e.to_string()),
                _ = tokio::time::sleep(crate::fastboot::WAIT) => Err("the device took no data for A#16 s".into()),
            }
        })
    }

    fn read(&mut self, max: usize, wait: Duration) -> Result<Vec<u8>, String> {
        let (i, ep) = (&self.interface, self.ep_in);
        self.rt.block_on(async {
            tokio::select! {
                c = i.bulk_in(ep, RequestBuffer::new(max)) => c.status.map(|_| c.data).map_err(|e| e.to_string()),
                _ = tokio::time::sleep(wait) => Err(format!("no answer in A#{} s", wait.as_secs())),
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::install::Stop;

    // The claim and the adb server's stop need a device on the cable and a running adb server; what is tested here is the reading of a refused claim and the words.
    #[test]
    fn a_busy_claim_is_held() {
        assert!(busy(&std::io::Error::from(std::io::ErrorKind::ResourceBusy)));
        assert!(!busy(&std::io::Error::from(std::io::ErrorKind::NotFound)));
        #[cfg(target_os = "linux")]
        assert!(busy(&std::io::Error::from_raw_os_error(16)));
    }

    #[test]
    fn the_interface_is_named_as_it_is() {
        assert_eq!(interface_name(ADB_PROTOCOL), "ADB");
        assert_eq!(interface_name(PROTOCOL), "fastboot");
        assert_eq!(
            held_words(ADB_PROTOCOL),
            "another program on this computer holds the device's ADB interface (an adb server, or another flasher): close it and run this again"
        );
        assert!(held_words(PROTOCOL).contains("fastboot interface"));
    }

    #[test]
    fn a_held_interface_stops_as_the_computers() {
        let s = OpenError::Held(held_words(ADB_PROTOCOL)).stop("android");
        assert!(matches!(s, Stop::Held { step: "android", .. }));
        assert_eq!(s.to_string(), format!("android: {}", held_words(ADB_PROTOCOL)));
        assert!(!s.to_string().contains("the device answered"));
        let f = OpenError::Failed("opening the device: gone".into()).stop("android");
        assert_eq!(f, Stop::Phone { step: "android", why: "opening the device: gone".into() });
    }
}
