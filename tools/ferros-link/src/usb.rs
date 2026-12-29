//! The USB link to a ferros device (docs/USB.md, docs/BRIDGE.md): found by its IDs (`FERROS_BUS` picks one of several), its bulk endpoints claimed, packets and queued runs of them moved. The development vendor requests (the debug blocks, the gate) are the bridge's own (tools/ferros-bridge usb.rs), not here.

use nusb::transfer::{RequestBuffer, TransferError};

// VID G#1209 (pid.codes), PID G#4665 (ferros, pid.codes PR #1208, merged 2026-09-28). Same PID used by every ferros-shipped USB device; the VSF document's "PIPE message" section disambiguates protocol/role, so PID-level multiplexing isn't needed.
const FERROS_VID: u16 = 0x1209;
const FERROS_PID: u16 = 0x4665;
const INTERFACE: u8 = 0;
/// The device's vendor session request (ferros_hal usb.rs `VENDOR_REQ_SESSION`, bmRequestType G#40, no data).
const VENDOR_REQ_SESSION: u8 = 0x5D;

/// Bulk transfers kept in flight by the queued send and receive, and each one's size (a multiple of 512).
const QUEUE_DEPTH: usize = 4;
const QUEUE_PIECE: usize = 1 << 17;

/// The device's sysfs name (`1-2.2`), which `FERROS_PORT` picks by: Linux only, since no other system has sysfs (elsewhere `FERROS_PORT` matches nothing, and `FERROS_BUS` or a single device is the way).
#[cfg(target_os = "linux")]
fn sysfs_name(d: &nusb::DeviceInfo) -> Option<String> {
    d.sysfs_path().file_name().map(|n| n.to_string_lossy().into_owned())
}

#[cfg(not(target_os = "linux"))]
fn sysfs_name(_d: &nusb::DeviceInfo) -> Option<String> {
    None
}

pub struct UsbLink {
    way: Way,
}

/// How the link reaches the device.
enum Way {
    Usb { interface: nusb::Interface, ep_out: u8, ep_in: u8 },
    /// Another carrier (`carry`): whole commands and whole replies, with no packets of this crate's.
    /// `reply` holds what the device answered the command sent last, until it is received.
    Carried { carried: Box<dyn Carried>, reply: std::sync::Mutex<Option<Vec<u8>>> },
}

/// A CARRIER OTHER THAN USB for the device's commands (docs/FLEET-SESSION.md "The cable's commands over a session"; the owner, 2026-12-07: "USB, LAN, WAN, those are just connection priorities"): a command goes whole and its reply comes back whole.
/// This crate knows nothing of what carries them: the bridge registers its fleet session (`carry`).
pub trait Carried: Send + Sync {
    /// One command ([cap 32][op][params]) sent and the device's reply to it; `Ok(None)` when the device gave that command no reply at all.
    fn call<'a>(&'a self, command: &'a [u8]) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<Option<Vec<u8>>, String>> + 'a>>;
}

/// What opens the registered carrier.
pub type Opener = fn() -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<Box<dyn Carried>, String>>>>;

static OPENER: std::sync::OnceLock<Opener> = std::sync::OnceLock::new();

/// From now `UsbLink::open` opens this carrier in place of the USB device: every command that goes through `pt::send` and `pt::recv` is carried by it. Once a process.
pub fn carry(open: Opener) {
    let _ = OPENER.set(open);
}

impl UsbLink {
    /// Find and open the ferros device, and start a session on it (`session`). Returns None if not found.
    /// With two ferros devices on the host (the Pro and the 8a, 2026-11-10) the first found was taken, whichever it was: `FERROS_BUS=<bus number>` (lsusb's) picks one.
    pub async fn open() -> Result<Self, String> {
        if let Some(open) = OPENER.get() {
            return Ok(UsbLink { way: Way::Carried { carried: open().await?, reply: std::sync::Mutex::new(None) } });
        }
        Self::open_usb().await
    }

    /// The USB device itself, whatever carrier is registered: for the carrier that rides the cable.
    pub async fn open_usb() -> Result<Self, String> {
        let link = Self::find()?;
        link.session().await;
        Ok(link)
    }

    /// A new session (the device's VENDOR_REQ_SESSION, ferros_hal usb.rs): whatever an earlier host process left half done is dropped on the device before this one sends anything (a command half sent, a reply half read, a command still with the kernel, whose reply the device then drops). One host process holds the interface at a time (the claim is exclusive), so nothing live is cut. Until 2026-11-12 a `ferros send` killed in a held read left its reply in the device's IN endpoint, the next session read it as its SPEC ACK, and the port had to be kicked. A device from before stalls the request: passed over.
    async fn session(&self) {
        use nusb::transfer::{ControlOut, ControlType, Recipient};
        let c = self.interface().control_out(ControlOut { control_type: ControlType::Vendor, recipient: Recipient::Device, request: VENDOR_REQ_SESSION, value: 0, index: 0, data: &[] }).await;
        if crate::traced() {
            eprintln!("session: {}", if c.status.is_ok() { "started (the device dropped what an earlier session left)" } else { "not known to this device (a driver from before)" });
        }
    }

    fn find() -> Result<Self, String> {
        let bus: Option<u8> = std::env::var("FERROS_BUS").ok().and_then(|v| v.parse().ok());
        // `FERROS_PORT=<bus>-<port path>` (the sysfs name, as `lsusb -t` and /sys/bus/usb/devices show it, e.g. 1-2.2) picks one by the socket it is plugged into: with a hub both devices sit on one bus (2026-11-12, the owner's new five-port card put the Pro and the 8a on bus 1), where `FERROS_BUS` cannot tell them apart.
        let port: Option<String> = std::env::var("FERROS_PORT").ok();
        let device = nusb::list_devices()
            .map_err(|e| format!("USB enumeration failed: {e}"))?
            .find(|d| {
                d.vendor_id() == FERROS_VID
                    && d.product_id() == FERROS_PID
                    && bus.is_none_or(|b| d.bus_number() == b)
                    && port.as_deref().is_none_or(|p| sysfs_name(d).is_some_and(|n| n == p))
            })
            .ok_or_else(|| {
                format!("No device found with VID={FERROS_VID:04x} PID={FERROS_PID:04x}")
            })?;

        let device = device
            .open()
            .map_err(|e| format!("Failed to open device: {e}"))?;
        let interface = device
            .claim_interface(INTERFACE)
            .map_err(|e| format!("Failed to claim interface {INTERFACE}: {e}"))?;

        // Find bulk endpoints from the active config
        let config = device
            .active_configuration()
            .map_err(|e| format!("Failed to read config: {e}"))?;

        let mut ep_out = None;
        let mut ep_in = None;

        for iface in config.interfaces() {
            for alt in iface.alt_settings() {
                if alt.interface_number() == INTERFACE {
                    for ep in alt.endpoints() {
                        use nusb::transfer::Direction;
                        match (ep.direction(), ep.transfer_type()) {
                            (Direction::Out, nusb::transfer::EndpointType::Bulk) => {
                                ep_out = Some(ep.address());
                            }
                            (Direction::In, nusb::transfer::EndpointType::Bulk) => {
                                ep_in = Some(ep.address());
                            }
                            _ => {}
                        }
                    }
                }
            }
        }

        let ep_out = ep_out.ok_or("No bulk OUT endpoint found")?;
        let ep_in = ep_in.ok_or("No bulk IN endpoint found")?;

        if crate::traced() {
            eprintln!("Connected: VID=G#{FERROS_VID:04X} PID=G#{FERROS_PID:04X} EP_OUT=G#{ep_out:02X} EP_IN=G#{ep_in:02X}");
        }

        Ok(UsbLink { way: Way::Usb { interface, ep_out, ep_in } })
    }

    /// The USB interface and its bulk endpoints (out, in).
    /// A command that speaks to the USB port itself (its packets, its vendor requests) has no meaning over another carrier: said, and the process ends.
    fn usb(&self) -> (&nusb::Interface, u8, u8) {
        match &self.way {
            Way::Usb { interface, ep_out, ep_in } => (interface, *ep_out, *ep_in),
            Way::Carried { .. } => {
                eprintln!("This command speaks to the USB port itself, and the device is reached over a fleet session: it needs the cable (run it without FERROS_AT).");
                std::process::exit(1);
            }
        }
    }

    /// The other carrier and where its last reply is kept, when the link is carried.
    pub(crate) fn carried(&self) -> Option<(&dyn Carried, &std::sync::Mutex<Option<Vec<u8>>>)> {
        match &self.way {
            Way::Carried { carried, reply } => Some((carried.as_ref(), reply)),
            Way::Usb { .. } => None,
        }
    }

    /// Whether the device is reached over another carrier than USB.
    pub fn is_carried(&self) -> bool {
        matches!(self.way, Way::Carried { .. })
    }

    /// Send data via bulk OUT. Always pads to 512 bytes (USB HS bulk MPS) so DWC3's TRB ring never sees short packets that break the chain.
    pub async fn send(&self, data: &[u8]) -> Result<(), TransferError> {
        let mut padded = vec![0u8; 512];
        let len = data.len().min(512);
        padded[..len].copy_from_slice(&data[..len]);
        let (interface, ep_out, _) = self.usb();
        let completion = interface.bulk_out(ep_out, padded).await;
        completion.status
    }

    /// Send whole 512-byte packets (`data`, a multiple of 512) with `QUEUE_DEPTH` bulk transfers of `QUEUE_PIECE` bytes in flight at once, so the host controller always has the next one when a transfer ends instead of waiting on this program.
    pub async fn send_queued(&self, data: &[u8]) -> Result<(), TransferError> {
        let (interface, ep_out, _) = self.usb();
        let mut q = interface.bulk_out_queue(ep_out);
        let mut pieces = data.chunks(QUEUE_PIECE);
        let mut pending = 0;
        loop {
            while pending < QUEUE_DEPTH {
                let Some(p) = pieces.next() else { break };
                q.submit(p.to_vec());
                pending += 1;
            }
            if pending == 0 {
                return Ok(());
            }
            q.next_complete().await.status?;
            pending -= 1;
        }
    }

    /// Receive exactly `len` bytes (a multiple of 512) with `QUEUE_DEPTH` bulk transfers in flight, each an exact run of whole packets: the queue completes in order, so the pieces join in order.
    pub async fn recv_queued(&self, len: usize) -> Result<Vec<u8>, TransferError> {
        let (interface, _, ep_in) = self.usb();
        let mut q = interface.bulk_in_queue(ep_in);
        let mut out = Vec::with_capacity(len);
        let (mut asked, mut pending) = (0usize, 0usize);
        while out.len() < len {
            while pending < QUEUE_DEPTH && asked < len {
                let n = (len - asked).min(QUEUE_PIECE);
                q.submit(RequestBuffer::new(n));
                asked += n;
                pending += 1;
            }
            let c = q.next_complete().await;
            pending -= 1;
            c.status?;
            out.extend_from_slice(&c.data);
        }
        Ok(out)
    }

    /// Receive data via bulk IN (up to 512 bytes).
    pub async fn recv(&self) -> Result<Vec<u8>, TransferError> {
        let (interface, _, ep_in) = self.usb();
        let completion = interface.bulk_in(ep_in, RequestBuffer::new(512)).await;
        completion.status.map(|_| completion.data)
    }

    /// Receive data via bulk IN with a timeout.
    pub async fn recv_timeout(&self, timeout: std::time::Duration) -> Result<Vec<u8>, String> {
        let (interface, _, ep_in) = self.usb();
        tokio::select! {
            completion = interface.bulk_in(ep_in, RequestBuffer::new(512)) => {
                completion.status
                    .map(|_| completion.data)
                    .map_err(|e| format!("USB read error: {e}"))
            }
            _ = tokio::time::sleep(timeout) => {
                Err("timeout".to_string())
            }
        }
    }

    /// The claimed interface, for a tool's own control transfers on it (the bridge's development vendor requests).
    pub fn interface(&self) -> &nusb::Interface {
        self.usb().0
    }
}
