//! komodo's bit-banged SPMI bus to the modem's chips: the CP's PMIC (target 0) and the S5910 (target 5), on two pins of the alive block (its tree's `s5910_bb`: clk gpa3-2, dat gpa3-3, 10 us a half clock).
//!
//! The signalling is Google's `spmi_bit_bang.c` (soc-gs drivers/spmi), step for step: both lines driven low, the bus arbitration, the sequence start, a 12-bit command frame and 8-bit address and data frames each with odd parity, the bus park, and the target's acknowledge bit for a write.
//! One thing is not Google's: a read here samples the data line (theirs clocks the bits and keeps none of them).
//! For bring-up, behind `diag spmi`: what the S5910 and the PMIC hold when a CP falls, and the steps Android takes before it restarts one (docs/oracle/MODEM-BOOT-RECON.md).

/// gpa3 in the alive block (pinctrl-gs.c: gpa3 at G#60): CON +0, DAT +4.
const GPA3: usize = 0x154D_0060;
const CLK: u32 = 2;
const DAT: u32 = 3;
/// The tree's `delay_us`.
const DELAY_US: u64 = 10;
/// Extended long write and read (a 16-bit register address), the byte count less one in the low bits.
const EXT_WRITEL: u8 = 0x30;
const EXT_READL: u8 = 0x38;

fn rd(a: usize) -> u32 {
    unsafe { core::ptr::read_volatile(a as *const u32) }
}
fn wr(a: usize, v: u32) {
    unsafe { core::ptr::write_volatile(a as *mut u32, v) }
}
fn delay() {
    let t0 = crate::platform::cntpct();
    while crate::platform::cntpct().wrapping_sub(t0) < crate::platform::cntfrq() / 1_000_000 * DELAY_US {
        core::hint::spin_loop();
    }
}
/// A pin's mode: 1 an output, 0 an input.
fn mode(pin: u32, out: bool) {
    wr(GPA3, (rd(GPA3) & !(0xF << (pin * 4))) | (out as u32) << (pin * 4));
}
fn set(pin: u32, high: bool) {
    let v = rd(GPA3 + 4);
    wr(GPA3 + 4, if high { v | 1 << pin } else { v & !(1 << pin) });
}
fn clk(high: bool) {
    set(CLK, high);
}
fn dat(high: bool) {
    set(DAT, high);
}
fn dat_out(high: bool) {
    set(DAT, high);
    mode(DAT, true);
}
fn dat_in() {
    mode(DAT, false);
}
fn dat_get() -> bool {
    rd(GPA3 + 4) & 1 << DAT != 0
}
/// One clock with nothing on the data line.
fn pulse() {
    clk(true);
    delay();
    clk(false);
    delay();
}

/// `bits` of `data`, the highest first: the line set as the clock rises.
fn send(data: u32, bits: u32) {
    clk(false);
    for k in (0..bits).rev() {
        clk(true);
        dat(data >> k & 1 != 0);
        delay();
        clk(false);
        delay();
    }
}
/// Odd parity over `bits` of `data`.
fn parity(data: u32, bits: u32) -> u32 {
    (data & ((1 << bits) - 1)).count_ones() + 1 & 1
}
fn send_frame(data: u32, bits: u32) {
    send(data << 1 | parity(data, bits), bits + 1);
}
/// A data frame from the target: eight bits and its parity, each sampled while the clock is high. Whether the parity held, and the byte.
fn recv_frame() -> (bool, u8) {
    clk(false);
    let mut v = 0u32;
    for _ in 0..9 {
        clk(true);
        delay();
        v = v << 1 | dat_get() as u32;
        clk(false);
        delay();
    }
    (parity(v >> 1, 8) == v & 1, (v >> 1) as u8)
}
fn bus_park() {
    clk(true);
    dat(false);
    delay();
    dat_in();
    clk(false);
    delay();
}
/// The target's acknowledge after a write: one bit between two bus parks.
fn ack() -> bool {
    bus_park();
    clk(true);
    delay();
    clk(false);
    let bit = dat_get();
    delay();
    bus_park();
    bit
}
/// The bus taken (`spmi_bus_arbitrate`) and the sequence start sent (`spmi_send_ssc`).
fn start() {
    // spmi_enable: both lines outputs, low.
    set(CLK, false);
    mode(CLK, true);
    dat_out(false);
    // The arbitration.
    clk(false);
    delay();
    delay();
    dat(true);
    for _ in 0..5 {
        delay();
    }
    pulse();
    clk(true);
    dat(false);
    delay();
    clk(false);
    delay();
    clk(true);
    dat(true);
    delay();
    clk(false);
    delay();
    clk(true);
    dat(false);
    dat_in();
    delay();
    clk(false);
    delay();
    for _ in 0..4 {
        pulse();
    }
    clk(true);
    dat_out(true);
    delay();
    clk(false);
    delay();
    dat(false);
    // The sequence start: a pulse of the data line with the clock low.
    dat_out(false);
    clk(false);
    dat(true);
    delay();
    dat(false);
    delay();
}
/// Both lines back to inputs (`spmi_disable`).
fn release() {
    mode(CLK, false);
    dat_in();
}

/// One register written. Whether the target acknowledged.
pub fn write(target: u8, reg: u16, val: u8) -> bool {
    start();
    send_frame((target as u32 & 0xF) << 8 | EXT_WRITEL as u32, 12);
    send_frame(reg as u32 >> 8, 8);
    send_frame(reg as u32 & 0xFF, 8);
    send_frame(val as u32, 8);
    let ok = ack();
    release();
    ok
}
/// One register read: whether its frame's parity held, and the byte.
pub fn read(target: u8, reg: u16) -> (bool, u8) {
    start();
    send_frame((target as u32 & 0xF) << 8 | EXT_READL as u32, 12);
    send_frame(reg as u32 >> 8, 8);
    send_frame(reg as u32 & 0xFF, 8);
    bus_park();
    let r = recv_frame();
    bus_park();
    release();
    r
}
