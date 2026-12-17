//! A window to exercise the display's layer stack (WINDOWS.md, "The layer stack"): a fluor-format (`G2T16`) surface with a half-transparent red block in its middle and nothing elsewhere, shown at the level and with the mode byte the input names, for a minute, then done.
//! Input: byte 0 the level (0 an app, 2 the system; above 0 the display refuses it with status 4, since wintest holds no Settings: a test of that rule, WINDOWS.md "Whose level"), byte 1 the mode byte (bits 0-2 the blend mode in fluor's order, bit 3 opaque).
//! Spawn: ferros-bridge spawn wintest.bin 0001 --name wintest --use display --use touch --dma surface   (level 0, Multiply)
//! Grant slots as an app's: 0 console, 1 display (use), 2 touch (use), 3 its surface.
#![no_std]
#![no_main]

#[cfg(target_arch = "aarch64")]
use core::arch::global_asm;
use ferros_sys::{call, cap, console, exit, freq, now, sleep_until, window};

#[cfg(target_arch = "aarch64")]
// The entry with the image header (as ahau, the modem driver and hive carry it), so the zeroed static below is in the arc and the arc lands in the big pool: this window is the smallest test of a masked process there.
global_asm!(
    r#"
    .section .text.entry, "ax"
    .globl _entry
    .type _entry, %function
_entry:
    b {main}
    .4byte 0
    .ascii "ferrosRT"
    .quad __ferros_tail
    .quad 0
    .quad 0
    .quad 0
    .quad 0
    .size _entry, . - _entry
"#,
    main = sym wintest_main
);
/// A WebAssembly build's entry (docs/TOKA.md "The image"; ferros_sys `entry!`'s twin): the module's exported `_ferros_main`.
#[cfg(target_arch = "wasm32")]
#[unsafe(no_mangle)]
pub extern "C" fn _ferros_main(grants: u64, input: u64, input_len: u64) {
    wintest_main(grants, input, input_len)
}

/// Twenty megabytes of nothing, so the arc is 32 MiB and lives in the big pool.
static mut BULK: [u64; (20 << 20) / 8] = [0; (20 << 20) / 8];

const S_DISPLAY: u64 = 1;
const S_SURF: u64 = 3;

extern "C" fn wintest_main(grants: u64, input: u64, input_len: u64) -> ! {
    unsafe { ferros_sys::relocate() };
    // Touched once, so it is not optimised away and the arc really holds it.
    unsafe { core::ptr::write_volatile((&raw mut BULK as *mut u64).add(1000), 1) };
    let display = cap(grants, S_DISPLAY);
    // The input is at an offset from the arc base (ferros_rt start.rs).
    let inp = unsafe { core::slice::from_raw_parts((ferros_sys::arc_base() + input) as *const u8, input_len as usize) };
    let (level, mode) = (if inp.is_empty() { 0 } else { inp[0] }, if inp.len() < 2 { 0 } else { inp[1] });
    let mut r = [0u8; 256];
    if call(display, &[5], &mut r) < 4 {
        console(grants, b"wintest: no display server\n");
        exit(1);
    }
    let (w, h) = (u16::from_le_bytes([r[0], r[1]]) as usize, u16::from_le_bytes([r[2], r[3]]) as usize);
    let base = ferros_sys::dma(cap(grants, S_SURF));
    if base == 0 || base == u64::MAX || w * h * 8 > 32 << 20 {
        console(grants, b"wintest: no app surface\n");
        exit(2);
    }
    // The surface through its handle (SANDBOX.md, "Handles"): the same instructions native and masked, so this window is the first process that reaches a granted region the way a sandboxed one must.
    type Surf = ferros_sys::Handle<S_SURF>;
    if Surf::len() < window::PORCH + (w * h * 8) as u64 {
        console(grants, b"wintest: the surface's handle is too small\n");
        exit(4);
    }
    Surf::fill64(window::PORCH, (w * h) as u64, 0);
    // A fluor 16-bit pixel: alpha in bits 48-63, then each channel's darkness scaled by alpha (R 32-47, G 16-31, B 0-15). Half-transparent red: alpha G#8000, red no darkness, green and blue full darkness at that alpha.
    let red = (0x8000u64) << 48 | 0x8000 << 16 | 0x8000;
    for y in h / 4..h {
        Surf::fill64(window::PORCH + ((y * w + w / 6) * 8) as u64, (w * 5 / 6 - w / 6) as u64, red);
    }
    if !window::show_full(display, base, 0, 0, w as u16, h as u16, level, window::G2T16, (0, 0, w as u16, h as u16), mode) {
        console(grants, b"wintest: the display refused the window\n");
        exit(3);
    }
    console(grants, b"wintest: shown\n");
    // Input byte 3 = 1: the exact-mode test (SANDBOX.md, "Modes"): read 30 MiB past the 20 MiB static, beyond the limit. Built in exact mode the address is poisoned and the read ends in a data abort; in any other mode it wraps inside the arc and returns.
    if inp.len() > 3 && inp[3] == 1 {
        let far = unsafe { (&raw const BULK as *const u64).add((30 << 20) / 8) };
        console(grants, b"wintest: reading past the limit\n");
        let v = unsafe { core::ptr::read_volatile(far) };
        console(grants, if v == 0 { b"wintest: the read past the limit returned 0\n" as &[u8] } else { b"wintest: the read past the limit returned data\n" });
    }
    // Input byte 2 = 1: the BTI test (SANDBOX.md, "BTI"): call `landing` four bytes past its entry, past its `bti c`. Built with BTI and run on guarded pages, this must end in a branch-target exception (EC G#0D); without BTI it simply returns.
    if inp.len() > 2 && inp[2] == 1 {
        let entry = unsafe { core::ptr::read_volatile(&(landing as extern "C" fn() -> u64)) } as usize;
        let past: extern "C" fn() -> u64 = unsafe { core::mem::transmute(entry + 4) };
        console(grants, b"wintest: calling past the landing pad\n");
        let v = past();
        console(grants, if v == 42 { b"wintest: the call past the pad returned: BTI is not enforced\n" as &[u8] } else { b"wintest: the call past the pad returned something\n" });
    }
    let end = now() + 60 * freq();
    while now() < end {
        sleep_until(now() + freq());
    }
    // One shot dead (owner, 2026-11-08): the display drops the window of a process that ended.
    exit(0)
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    ferros_sys::panic_report(env!("CARGO_BIN_NAME"), info)
}

/// The BTI test's target: a real function, its first instruction `bti c` when built with branch protection.
#[inline(never)]
extern "C" fn landing() -> u64 {
    unsafe { core::ptr::read_volatile(&42u64) }
}
