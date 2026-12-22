//! The test kist of asking at use (docs/KISTS.md "Asking at use": "A yes goes live"; tools/asktest-kist.sh): it declares one asked want, registers a word for its rights' bell, asks for the want once at its start (no gesture behind it), and says on the console whether that want's slot holds a token at its start and after each ring.
//! Launched with the want refused, its slot is empty; a yes written to the person's list and init's OP_GRANT must fill the slot under it and ring the bell, with nothing killed.
#![no_std]
#![no_main]

use core::sync::atomic::{AtomicU64, Ordering};

/// udp's code in ferros_kist::RIGHTS, the want this kist declares.
const UDP: u64 = 7;

/// The word the kernel rings when it grants this kist a right while it runs.
static RIGHTS: AtomicU64 = AtomicU64::new(0);

/// Whether the first asked want's slot holds a token (32 zero bytes is an empty slot).
fn held(grants: u64) -> bool {
    let tok = ferros_sys::cap(grants, ferros_sys::kist::asked(0));
    (0..32).any(|i| ferros_sys::arc_u8(tok + i) != 0)
}

fn say(grants: u64, what: &[u8], held: bool) {
    ferros_sys::console(grants, b"asktest: ");
    ferros_sys::console(grants, what);
    ferros_sys::console(grants, if held { b": its slot holds the right\n".as_slice() } else { b": its slot is empty\n" });
}

#[unsafe(no_mangle)]
pub extern "C" fn payload_main(grants: u64, _input: u64, _input_len: u64) -> ! {
    unsafe { ferros_sys::relocate() };
    say(grants, b"started", held(grants));
    if !ferros_sys::bell(ferros_sys::BELL_RIGHTS, &RIGHTS) {
        ferros_sys::console(grants, b"asktest: the kernel refused a word for the rights' bell\n");
        ferros_sys::exit(1);
    }
    // Asked at its start, with no gesture of the person's behind it: the question must never be put, and the bell must ring all the same, its slot empty.
    ferros_sys::console(grants, match ferros_sys::claim::ask(UDP) {
        Some(true) => b"asktest: asked for udp\n".as_slice(),
        Some(false) => b"asktest: holds udp already, nothing asked\n",
        None => b"asktest: the kernel refused the ask\n",
    });
    loop {
        let seen = RIGHTS.load(Ordering::Acquire);
        ferros_sys::wait_world(&RIGHTS, seen, 0);
        if RIGHTS.load(Ordering::Acquire) != seen {
            say(grants, b"the rights' bell rang", held(grants));
        }
    }
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    ferros_sys::panic_report(env!("CARGO_BIN_NAME"), info)
}

// The entry and its image header (ferros_sys::entry!: the kernel sizes the arc from the image and its .bss).
ferros_sys::entry!(payload_main);
