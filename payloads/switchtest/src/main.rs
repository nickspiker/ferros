//! switchtest: asks the one power switch it is granted for on (input byte 1, or no input) or off (0) and prints the kernel's answer, for testing a switch's own rules from the host: `ferros-bridge spawn switchtest.bin 01 --power torch`. Grant slots: 0 console, 1 the switch.
//! It was written for the `android` switch, which went on 2026-12-12 (owner: Android starts only from the settings' Android page or by `diag android` over the cable; docs/BOOT.md "The two ways into Android"), and printed SYS_FACTS 82 for it.
#![no_std]
#![no_main]

use ferros_sys::{cap, console, exit};

#[unsafe(no_mangle)]
pub extern "C" fn payload_main(grants: u64, input: u64, input_len: u64) -> ! {
    unsafe { ferros_sys::relocate() };
    let on = input_len == 0 || unsafe { core::ptr::read_volatile((ferros_sys::arc_base() + input) as *const u8) } == 1;
    let ok = ferros_sys::power(cap(grants, 1), on);
    console(grants, match (on, ok) {
        (true, true) => b"switchtest: on: accepted\n",
        (true, false) => b"switchtest: on: refused\n",
        (false, true) => b"switchtest: off: accepted\n",
        (false, false) => b"switchtest: off: refused\n",
    });
    exit(0);
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    ferros_sys::panic_report(env!("CARGO_BIN_NAME"), info)
}

// The entry and its image header (ferros_sys::entry!: the kernel sizes the arc from the image and its .bss).
ferros_sys::entry!(payload_main);
