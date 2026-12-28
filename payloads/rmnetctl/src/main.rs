//! One request to the modem driver's `rmnet` endpoint from the host, its reply on the console: the driver's state (4), a call reset (6), a power-down (5) — payloads/modem's header has the requests.
//!
//! Spawn: ferros-bridge spawn rmnetctl.bin <request byte in hex> --name rmnetctl --use rmnet
//! Grant slots: 0 console, 1 rmnet (use). A reply that is text (STATE) is printed as it is; an eUICC answer whole in hex; any other as its first bytes in hex. INFO (3) is never printed: its addresses are the line's.

#![no_std]
#![no_main]

use ferros_sys::{cap, console, exit, CALL_LIVE, ERR};

#[unsafe(no_mangle)]
pub extern "C" fn payload_main(grants: u64, input: u64, input_len: u64) -> ! {
    let base = ferros_sys::arc_base();
    // The request is the input (up to 2^12 bytes: TRACE takes a count after its byte, an eUICC op one ES10 command); none is STATE.
    // WHY the cut at the room: the input's length is the host's.
    static mut REQUEST: [u8; 1 << 12] = [4; 1 << 12];
    let q = unsafe { &mut *(&raw mut REQUEST) };
    let ql = (input_len as usize).min(q.len()).max(1);
    for k in 0..(input_len as usize).min(q.len()) {
        q[k] = unsafe { core::ptr::read_volatile((base + input + k as u64) as *const u8) };
    }
    let req = q[0];
    if req == 3 {
        console(grants, b"rmnetctl: INFO is not printed (the call's addresses)\n");
        exit(0)
    }
    // The reply's room: 2^14 bytes, static so it is not on the stack; an eUICC's profile list carries each profile's icon (up to 2^10 bytes each by SGP.22).
    static mut REPLY: [u8; 1 << 14] = [0; 1 << 14];
    let r = unsafe { &mut *(&raw mut REPLY) };
    // CALL_LIVE: no driver serving rmnet is an answer too, not a wait.
    let n = ferros_sys::svc(ferros_sys::nr::CALL, cap(grants, 1), ferros_sys::off(q.as_ptr()), ql as u64, ferros_sys::off(r.as_mut_ptr()), r.len() as u64 | CALL_LIVE);
    if n == ERR {
        console(grants, b"rmnetctl: no driver serves rmnet\n");
        exit(1)
    }
    let n = n as usize;
    if req == 4 {
        console(grants, &r[..n]);
    } else {
        let h = b"0123456789ABCDEF";
        // An eUICC answer (ops G#12 to G#15) is printed whole: it may name the device or a line (the EID, an ICCID), which may be shown on the owner's machine and in the device's log and never committed (owner, 2026-12-27).
        // Any other reply: its first sixteen bytes.
        // WHY the cut by `n` and by the room: the length is the driver's (external to this program), and a reply longer than the room would index past it.
        let cut = if matches!(req, 0x12..=0x15) && n > 0 && r[0] == 0 { r.len() } else { 16 };
        // 2^5 bytes a line, each line one write so another process's line cannot land inside it: the first begins `reply G#`, each after it `+` (the host's relay reads them back in order, tools/esim-relay).
        for (i, row) in r[..n.min(cut)].chunks(1 << 5).enumerate() {
            let mut line = [0u8; 18 + 64 + 1];
            let head: &[u8] = if i == 0 { b"rmnetctl: reply G#" } else { b"+" };
            line[..head.len()].copy_from_slice(head);
            let mut k = head.len();
            for &b in row {
                line[k] = h[(b >> 4) as usize];
                line[k + 1] = h[(b & 15) as usize];
                k += 2;
            }
            line[k] = b'\n';
            console(grants, &line[..k + 1]);
        }
    }
    exit(0)
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    ferros_sys::panic_report(env!("CARGO_BIN_NAME"), info)
}

// The entry and its image header (ferros_sys::entry!: the kernel sizes the arc from the image and its .bss).
ferros_sys::entry!(payload_main);
