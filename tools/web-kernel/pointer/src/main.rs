//! The pointers of the demo build, the kernel in a browser page (kernel/src/demo.rs): the page's fingers and mouse, handed to the device's touch server.
//! On a device a finger reaches the touch server from its controller, over SPI, and a page has no such controller. A development build of the touch server takes contacts from another process too (payloads/touch op 3, docs/INPUT-INJECT.md, as payloads/inject plays a script on a device), and they go to every reader by the path a real finger's take.
//! So this program is that injector for a page: the page's script writes each pointer event into the ring below (tools/web-kernel/host/os.js) and wakes this program, which sends what is new to the touch server in the order it was written.
//! Grant slots: 0 console, 1 the `touch` endpoint (use).

#![no_std]
#![no_main]

use core::sync::atomic::{AtomicU64, Ordering::*};

#[link(wasm_import_module = "page")]
unsafe extern "C" {
    /// The page is told where the ring lies. It returns at once.
    #[link_name = "pointer"]
    safe fn page_pointer(at: usize);
}

const S_TOUCH: u64 = 1;
/// The touch endpoint's injection op, its answer when a batch was taken, a record's bytes and a finger's kind (crates/inject `touch`).
const OP_INJECT: u8 = 3;
const OK: u8 = 0;
const REC: usize = 12;
const FINGER_KIND: u8 = 1;
/// The fingers an injector may hold (crates/inject `FINGERS`): a call carries a record a finger at most.
const FINGERS: usize = 1 << 3;
/// An injected finger's pressure and axes, as payloads/inject sends them: a light touch of a fingertip.
const PRESSURE: u8 = 1 << 6;
const MAJOR: u16 = 1 << 8;
const MINOR: u16 = 1 << 7;
/// The events the ring holds.
const EVENTS: usize = 1 << 8;

/// What the page writes: how many events it has written since the start, and the latest `EVENTS` of them, event n at place n mod `EVENTS`.
/// An event is one word: bits 0 to 7 the phase (0 enter, 1 move, 2 leave), 8 to 15 the finger, 16 to 31 x and 32 to 47 y in the panel's pixels.
#[repr(C)]
struct Ring {
    written: AtomicU64,
    events: [AtomicU64; EVENTS],
}

static RING: Ring = Ring { written: AtomicU64::new(0), events: [const { AtomicU64::new(0) }; EVENTS] };

#[unsafe(no_mangle)]
pub extern "C" fn payload_main(grants: u64, _input: u64, _input_len: u64) -> ! {
    let touch = ferros_sys::cap(grants, S_TOUCH);
    page_pointer(&raw const RING as usize);
    ferros_sys::console(grants, b"pointer: the page's pointers go to the touch server\n");
    let (mut read, mut refused) = (0u64, false);
    loop {
        let written = RING.written.load(Acquire);
        if written == read {
            ferros_sys::wait(&RING.written, written, 0);
            continue;
        }
        // The page wrote more than the ring holds since this last looked: the oldest are gone, and what is left is sent.
        if written - read > EVENTS as u64 {
            read = written - EVENTS as u64;
        }
        let mut msg = [0u8; 2 + REC * FINGERS];
        let mut count = 0;
        while read < written && count < FINGERS {
            let e = RING.events[read as usize % EVENTS].load(Acquire);
            let rec = &mut msg[2 + REC * count..2 + REC * (count + 1)];
            rec[..4].copy_from_slice(&[(e >> 8) as u8, e as u8, FINGER_KIND, PRESSURE]);
            for (i, v) in [(e >> 16) as u16, (e >> 32) as u16, MAJOR, MINOR].into_iter().enumerate() {
                rec[4 + 2 * i..6 + 2 * i].copy_from_slice(&v.to_le_bytes());
            }
            read += 1;
            count += 1;
        }
        msg[..2].copy_from_slice(&[OP_INJECT, count as u8]);
        let mut r = [0u8; 4];
        let n = ferros_sys::call(touch, &msg[..2 + REC * count], &mut r);
        // Said once: a touch server that is not up yet, or one that refused a batch (a production build has no injection op).
        if (n != 3 || r[0] != OK) && !refused {
            refused = true;
            ferros_sys::console(grants, b"pointer: the touch server did not take a batch of the page's pointers\n");
        }
    }
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    ferros_sys::panic_report("pointer", info)
}

ferros_sys::entry!(payload_main);
