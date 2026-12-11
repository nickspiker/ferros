//! A typed instruction builder for the Mali-G715's Valhall ISA (architecture v11).
//!
//! GPU kernels are written as Rust calls on a [`Kernel`], one method per instruction form, and come out as the 64-bit words the shader core executes.
//! There is no text anywhere: registers, uniforms and LUT immediates are distinct types, so a uniform can never be passed where a register pair is meant.
//! Only the forms the device-verified kernels use are here (the 3-instruction compute shader, the Mandelbrot loop, the present stage); the encodings are hand-written from Mesa's ISA.xml, each citing its lines.
//!
//! # Word layout (ISA.xml, va_pack.c)
//! src0 7:0, src1 15:8, src2 23:16; destination 47:40 (register 45:40, write mask 47:46); opcode 56:48; FAU page 58:57; flow 62:59.
//! A source byte is a register (G#00 | r), a uniform word (G#80 | slot << 1 | word) or a LUT immediate (G#C0 | index).
//!
//! # The flow rule
//! The flow field (bits 62:59) acts AFTER the instruction that carries it, never before.
//! Measured on the device: a `.wait0` placed on a load's consumer came one instruction too late, so the consumer read the register before the load landed.
//! To let instruction N read what a load on slot S wrote, put `.wait(S)` on instruction N - 1 (the load itself is fine when the consumer follows it directly).
//! Mesa does the same: va_insert_flow.c inserts a `NOP.wait` before the consumer and va_merge_flow.c folds it into the previous instruction.
//! The `.reconverge` flow goes on the last instruction before any change to the active-thread mask: every divergent branch, and the last instruction of a block whose fallthrough is a branch target.
//! The `.end` flow goes on the last instruction of the shader.
//! Every method returns a [`Placed`] handle that sets these on the instruction just emitted: `k.store_i32(r(0), pair(2), 0, Slot::S0).end();`.
//!
//! # The FAU rule
//! An ALU instruction may read one 64-bit uniform slot, and at most two distinct 32-bit words of uniforms and LUT immediates together (va_validate.c:10-17).
//! Breaking it is a construction-time panic: the hardware has one 64-bit FAU port per instruction, and an over-subscribed word would silently read the wrong constant.
//!
//! # Example
//! ```
//! use valhall::*;
//! let mut k = Kernel::<8>::new();
//! k.iadd_imm_i32(r(0), r(60), 0xC0FF_EE00);
//! k.shaddx_u64(pair(2), u(0), pair(60), 2);
//! k.store_i32(r(0), pair(2), 0, Slot::S0).end();
//! assert_eq!(k.finish(), &[0x0110_C0C0_FFEE_003C, 0x01A3_C200_2027_3C80, 0x7861_4002_1800_0002]);
//! ```

#![cfg_attr(not(test), no_std)]
#[cfg(feature = "ssa")]
extern crate alloc;
#[cfg(feature = "ssa")]
pub mod ssa;
#[cfg(feature = "sim")]
pub mod sim;
/// The descriptors a texture instruction reads: the resource table, a texture, its plane, a sampler.
pub mod tex;

// ---------------------------------------------------------------------------
// Operands
// ---------------------------------------------------------------------------

/// A 32-bit general register, r0 to r63.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Reg(u8);

/// Register `n`.
pub const fn r(n: u8) -> Reg {
    // WHY: the register field is 6 bits and bits 7:6 of a source byte are its type, so r64 would silently encode as a uniform or a discard; a construction-time panic keeps that out of the shader.
    assert!(n < 64, "valhall: registers are r0 to r63");
    Reg(n)
}

impl Reg {
    /// The register number.
    pub const fn index(self) -> u8 {
        self.0
    }
}

/// An aligned 64-bit register pair `[rN:rN+1]`, N even, low word in rN.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Pair(u8);

/// The pair whose low register is `lo`.
pub const fn pair(lo: u8) -> Pair {
    // WHY: Valhall encodes a pair by its low register and requires it even (va_pack.c:46-63); an odd one would name a pair the hardware does not have.
    assert!(lo < 64 && lo & 1 == 0, "valhall: a register pair starts at an even register below r64");
    Pair(lo)
}

impl Pair {
    /// The low register.
    pub const fn lo(self) -> Reg {
        Reg(self.0)
    }
    /// The high register.
    pub const fn hi(self) -> Reg {
        Reg(self.0 + 1)
    }
}

/// Which 32-bit half of a 64-bit uniform slot.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Word {
    W0 = 0,
    W1 = 1,
}

/// A 64-bit fast-access uniform slot `uN` (the FAU buffer is an array of 64-bit entries).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Uniform64(u8);

/// Uniform slot `slot` (0 to 127; slots 32 and up go through the FAU page field).
pub const fn u(slot: u8) -> Uniform64 {
    // WHY: a slot index is 7 bits, 5 in the source byte and 2 in the page field (va_compiler.h:30-42); slot 128 would wrap to slot 0.
    assert!(slot < 128, "valhall: uniform slots are u0 to u127");
    Uniform64(slot)
}

impl Uniform64 {
    /// The low 32-bit word, `uN.w0`.
    pub const fn w0(self) -> Uniform {
        Uniform { slot: self.0, word: Word::W0 }
    }
    /// The high 32-bit word, `uN.w1`.
    pub const fn w1(self) -> Uniform {
        Uniform { slot: self.0, word: Word::W1 }
    }
    /// The slot index.
    pub const fn slot(self) -> u8 {
        self.0
    }
}

/// One 32-bit word of a uniform slot.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Uniform {
    slot: u8,
    word: Word,
}

/// The hardware's immediate lookup table (ISA.xml:8-48): any entry is a source without a register or a uniform slot.
pub const LUT: [u32; 32] = [
    0x0000_0000, 0xFFFF_FFFF, 0x7FFF_FFFF, 0xFAFC_FDFE, 0x0100_0000, 0x8000_2000, 0x7060_5030, 0xC0B0_A090,
    0x0302_0100, 0x0706_0504, 0x0B0A_0908, 0x0F0E_0D0C, 0x1312_1110, 0x1716_1514, 0x1B1A_1918, 0x1F1E_1D1C,
    0x3F80_0000, 0x3DCC_CCCD, 0x3EA2_F983, 0x3F31_7218, 0x4049_0FDB, 0x0000_0000, 0x477F_FF00, 0x5C00_5BF8,
    0x2E66_0000, 0x3400_0000, 0x3800_0000, 0x3C00_0000, 0x4000_0000, 0x4400_0000, 0x4800_0000, 0x4248_0000,
];

/// An f32 to f16 bits, rounded to nearest even as the GPU's FADD into a half register rounds it (Rust's f16 is unstable): past f16's range to infinity, below it to subnormals and zero, NaN kept quiet.
pub const fn f32_to_f16(x: f32) -> u16 {
    let b = x.to_bits();
    let sign = ((b >> 16) & 0x8000) as u16;
    let exp = ((b >> 23) & 0xFF) as i32;
    let man = b & 0x7F_FFFF;
    if exp == 0xFF {
        return sign | 0x7C00 | if man != 0 { 0x200 } else { 0 };
    }
    // f16's biased exponent.
    let e = exp - 112;
    if e >= 0x1F {
        return sign | 0x7C00;
    }
    if e <= 0 {
        // A subnormal f16 (or zero): the 24-bit significand in units of 2^-24, rounded.
        if e < -10 {
            return sign;
        }
        let m = man | 0x80_0000;
        let shift = (14 - e) as u32;
        let half = 1u32 << (shift - 1);
        let rem = m & ((1 << shift) - 1);
        let mut h = m >> shift;
        if rem > half || (rem == half && h & 1 == 1) {
            h += 1;
        }
        return sign | h as u16;
    }
    let mut h = (e as u32) << 10 | man >> 13;
    let rem = man & 0x1FFF;
    // A carry out of the mantissa steps the exponent, to infinity at the top: the rounding of the binary form itself.
    if rem > 0x1000 || (rem == 0x1000 && h & 1 == 1) {
        h += 1;
    }
    sign | h as u16
}

/// f16 bits to the f32 they are, exactly.
pub fn f16_to_f32(h: u16) -> f32 {
    let sign = (h as u32 & 0x8000) << 16;
    let exp = (h >> 10) as u32 & 0x1F;
    let man = h as u32 & 0x3FF;
    if exp == 0 {
        // Zero or a subnormal: the mantissa in units of 2^-24, exact in f32.
        let v = man as f32 * (1. / (1u32 << 24) as f32);
        return f32::from_bits(v.to_bits() | sign);
    }
    let bits = if exp == 0x1F { sign | 0x7F80_0000 | man << 13 } else { sign | (exp + 112) << 23 | man << 13 };
    f32::from_bits(bits)
}

/// An entry of the immediate lookup table, by index.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Lut(u8);

/// LUT entry `index` (0 to 31).
pub const fn lut(index: u8) -> Lut {
    // WHY: the table has 32 entries; index 32 and up encode the special FAU pages (ISA.xml:87-160), a different source entirely.
    assert!(index < 32, "valhall: the LUT has entries 0 to 31");
    Lut(index)
}

impl Lut {
    /// G#0000_0000: integer 0, float +0.0.
    pub const ZERO: Lut = Lut(0);
    /// G#FFFF_FFFF: all ones, integer -1.
    pub const ALL_ONES: Lut = Lut(1);
    /// Bytes 0, 1, 2, 3.
    pub const BYTES_0_3: Lut = Lut(8);
    /// Bytes 4, 5, 6, 7.
    pub const BYTES_4_7: Lut = Lut(9);
    /// Bytes 8, 9, 10, 11.
    pub const BYTES_8_11: Lut = Lut(10);
    /// Bytes 12, 13, 14, 15.
    pub const BYTES_12_15: Lut = Lut(11);
    /// Bytes 16, 17, 18, 19.
    pub const BYTES_16_19: Lut = Lut(12);
    /// Bytes 20, 21, 22, 23.
    pub const BYTES_20_23: Lut = Lut(13);
    /// Bytes 24, 25, 26, 27.
    pub const BYTES_24_27: Lut = Lut(14);
    /// Bytes 28, 29, 30, 31.
    pub const BYTES_28_31: Lut = Lut(15);
    /// Float 1.0.
    pub const F32_ONE: Lut = Lut(16);

    /// The 32-bit value this entry supplies.
    pub const fn value(self) -> u32 {
        LUT[self.0 as usize]
    }

    /// Entry `i` of [`LUT`] (the SSA compiler finds constants there by value).
    pub const fn index(i: u8) -> Lut {
        // WHY: the table has 32 entries; a larger index would name a source byte that is not an immediate.
        assert!(i < 32, "valhall: the LUT has 32 entries");
        Lut(i)
    }
}

/// A special FAU value (ISA.xml "FAU special page 0/1/3"): a 64-bit entry the hardware fills per invocation or per workgroup, encoded as if it were LUT entry 32 + its index, its page in the FAU page field (va_pack.c `va_pack_fau_64`: G#E0 | index << 1).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Special {
    /// Page 0, 2: the warp's id and the warps a core less one.
    WarpId,
    /// Page 1, 1: thread-local storage's base.
    TlsPointer,
    /// Page 1, 3: this workgroup's own workgroup-local storage (shared memory) base, a 64-bit GPU address; Mesa adds a 32-bit offset to its low word and keeps its high word (bifrost_compile.c `bi_handle_segment`).
    WlsPointer,
    /// Page 3, 1: the invocation's lane in its warp (0 to 15).
    LaneId,
    /// Page 3, 3: the shader core's id.
    CoreId,
}

impl Special {
    /// (page, index in the page).
    const fn place(self) -> (u8, u8) {
        match self {
            Special::WarpId => (0, 2),
            Special::TlsPointer => (1, 1),
            Special::WlsPointer => (1, 3),
            Special::LaneId => (3, 1),
            Special::CoreId => (3, 3),
        }
    }
    /// The low 32-bit word.
    pub const fn w0(self) -> SpecialWord {
        SpecialWord { which: self, word: Word::W0 }
    }
    /// The high 32-bit word.
    pub const fn w1(self) -> SpecialWord {
        SpecialWord { which: self, word: Word::W1 }
    }
}

/// One 32-bit word of a special FAU value.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct SpecialWord {
    which: Special,
    word: Word,
}

/// A 32-bit source: a register, a uniform word, a LUT immediate, or a word of a special FAU value.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Src {
    Reg(Reg),
    Uniform(Uniform),
    Lut(Lut),
    Special(SpecialWord),
}

impl From<SpecialWord> for Src {
    fn from(x: SpecialWord) -> Src {
        Src::Special(x)
    }
}

impl From<Reg> for Src {
    fn from(x: Reg) -> Src {
        Src::Reg(x)
    }
}
impl From<Uniform> for Src {
    fn from(x: Uniform) -> Src {
        Src::Uniform(x)
    }
}
impl From<Lut> for Src {
    fn from(x: Lut) -> Src {
        Src::Lut(x)
    }
}

/// A 64-bit source: a register pair or a whole uniform slot.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Src64 {
    Pair(Pair),
    Uniform(Uniform64),
}

impl From<Pair> for Src64 {
    fn from(x: Pair) -> Src64 {
        Src64::Pair(x)
    }
}
impl From<Uniform64> for Src64 {
    fn from(x: Uniform64) -> Src64 {
        Src64::Uniform(x)
    }
}

/// A destination: a full register, or one 16-bit half of it (write mask 47:46, va_pack.c:146-158).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Dst {
    /// The whole register (write mask 3).
    Full(Reg),
    /// The low half only (write mask 1); an f32 result is narrowed to f16 on the way (bifrost_compile.c:263-281).
    H0(Reg),
    /// The high half only (write mask 2).
    H1(Reg),
}

impl From<Reg> for Dst {
    fn from(x: Reg) -> Dst {
        Dst::Full(x)
    }
}

/// A 16-bit swizzle of a v2f16 source (ISA.xml:227-244): which halves feed lanes 0 and 1.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Swz16 {
    /// Both lanes from the low half.
    H00 = 0,
    /// Lanes swapped.
    H10 = 1,
    /// Identity.
    H01 = 2,
    /// Both lanes from the high half.
    H11 = 3,
}

/// Which part of a register an f32 operand reads (the `Widen` enum, ISA.xml:410-419): all 32 bits, or one f16 half widened to f32 on the way in.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Widen {
    None = 0,
    H0 = 1,
    H1 = 2,
}

/// An f32 operand: a source with optional negate and absolute value (applied as -|x| when both are set), and a widen from one of its f16 halves.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Float {
    pub src: Src,
    pub neg: bool,
    pub abs: bool,
    pub widen: Widen,
}

impl Float {
    /// Negated (toggles, so `.neg().neg()` is the plain value).
    pub const fn neg(self) -> Float {
        Float { neg: !self.neg, ..self }
    }
    /// Absolute value (clears a negate taken before it, since |-x| = |x|).
    pub const fn abs(self) -> Float {
        Float { abs: true, neg: false, ..self }
    }
    /// The low f16 half of the source, widened to f32 (Mesa's test vector `FADD.f32 r0, r1, r0.h0`, `01 00 00 04 00 c0 a4 00`).
    pub const fn lo16(self) -> Float {
        Float { widen: Widen::H0, ..self }
    }
    /// The high f16 half, widened (`FADD.f32 r0, r1, r0.h1`, `01 00 00 08 00 c0 a4 00`).
    pub const fn hi16(self) -> Float {
        Float { widen: Widen::H1, ..self }
    }
    /// As a v2f16 operand with both lanes from the low half.
    pub const fn h00(self) -> Half2 {
        Half2 { src: self.src, swz: Swz16::H00, neg: self.neg, abs: self.abs }
    }
    /// As a v2f16 operand with the lanes swapped.
    pub const fn h10(self) -> Half2 {
        Half2 { src: self.src, swz: Swz16::H10, neg: self.neg, abs: self.abs }
    }
    /// As a v2f16 operand, identity swizzle.
    pub const fn h01(self) -> Half2 {
        Half2 { src: self.src, swz: Swz16::H01, neg: self.neg, abs: self.abs }
    }
    /// As a v2f16 operand with both lanes from the high half.
    pub const fn h11(self) -> Half2 {
        Half2 { src: self.src, swz: Swz16::H11, neg: self.neg, abs: self.abs }
    }
}

/// A v2f16 operand: a source with a 16-bit swizzle, negate and absolute value.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Half2 {
    pub src: Src,
    pub swz: Swz16,
    pub neg: bool,
    pub abs: bool,
}

impl Half2 {
    /// Negated (toggles).
    pub const fn neg(self) -> Half2 {
        Half2 { neg: !self.neg, ..self }
    }
    /// Absolute value (clears a negate taken before it).
    pub const fn abs(self) -> Half2 {
        Half2 { abs: true, neg: false, ..self }
    }
}

impl From<Float> for Half2 {
    fn from(f: Float) -> Half2 {
        f.h01()
    }
}

/// Modifier methods on every plain 32-bit source, so a negated register reads `r(2).neg()` and a broadcast half reads `r(13).h00()`.
pub trait Operand: Copy + Into<Src> {
    /// As an f32 operand, negated.
    fn neg(self) -> Float {
        Float { src: self.into(), neg: true, abs: false, widen: Widen::None }
    }
    /// As an f32 operand, absolute value.
    fn abs(self) -> Float {
        Float { src: self.into(), neg: false, abs: true, widen: Widen::None }
    }
    /// As a v2f16 operand with both lanes from the low half.
    fn h00(self) -> Half2 {
        Half2 { src: self.into(), swz: Swz16::H00, neg: false, abs: false }
    }
    /// As a v2f16 operand with the lanes swapped.
    fn h10(self) -> Half2 {
        Half2 { src: self.into(), swz: Swz16::H10, neg: false, abs: false }
    }
    /// As a v2f16 operand, identity swizzle.
    fn h01(self) -> Half2 {
        Half2 { src: self.into(), swz: Swz16::H01, neg: false, abs: false }
    }
    /// As a v2f16 operand with both lanes from the high half.
    fn h11(self) -> Half2 {
        Half2 { src: self.into(), swz: Swz16::H11, neg: false, abs: false }
    }
}

macro_rules! operand {
    ($($t:ty),*) => {$(
        impl Operand for $t {}
        impl From<$t> for Float {
            fn from(x: $t) -> Float {
                Float { src: x.into(), neg: false, abs: false, widen: Widen::None }
            }
        }
        impl From<$t> for Half2 {
            fn from(x: $t) -> Half2 {
                Half2 { src: x.into(), swz: Swz16::H01, neg: false, abs: false }
            }
        }
    )*};
}
operand!(Reg, Uniform, Lut, Src, SpecialWord);

// ---------------------------------------------------------------------------
// Instruction fields
// ---------------------------------------------------------------------------

/// A dependency slot of a message instruction (ISA.xml:591-605); a later reader of its destination waits on it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Slot {
    S0 = 0,
    S1 = 1,
    S2 = 2,
}

/// The flow field, bits 62:59 (ISA.xml:50-85).
/// Values 1 to 7 are the wait sets of slots 0, 1 and 2 as a bit mask, which is how [`Placed::wait`] combines them.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Flow {
    None = 0,
    Wait0 = 1,
    Wait1 = 2,
    Wait01 = 3,
    Wait2 = 4,
    Wait02 = 5,
    Wait12 = 6,
    Wait012 = 7,
    Wait0126 = 8,
    /// Slots 0, 1, 2, 6 and 7: barriers.
    Wait = 9,
    Reconverge = 10,
    WaitResource = 12,
    Discard = 13,
    End = 15,
}

/// One 16-bit half of a register, for sources that take a lane select.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Half {
    H0 = 0,
    H1 = 1,
}

/// Which byte of the shift source holds the shift amount (`Lanes (8-bit)`, ISA.xml:184-202; b00 to b33 are encodings 4 to 7).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Byte {
    B0 = 4,
    B1 = 5,
    B2 = 6,
    B3 = 7,
}

/// A compare condition (ISA.xml:461-476).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Cond {
    Eq = 0,
    Gt = 1,
    Ge = 2,
    Ne = 3,
    Lt = 4,
    Le = 5,
    GtLt = 6,
    Total = 7,
}

/// How a compare writes its boolean (ISA.xml:395-409).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CmpResult {
    /// 0 or 1.
    I1 = 0,
    /// 0.0 or 1.0.
    F1 = 1,
    /// 0 or all ones.
    M1 = 2,
    /// Low half of a 64-bit compare.
    U1 = 3,
}

/// What `MUX` tests in its mask (ISA.xml:665-680, in the enum's order).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mux {
    /// The mask's sign bit.
    Neg = 0,
    /// The mask is 0x00000000.
    IntZero = 1,
    /// The mask is ±0.0.
    FpZero = 2,
    /// Each bit: a's where the mask's is set, b's elsewhere.
    Bit = 3,
}

/// IEEE 754 rounding (ISA.xml:387-393, in the enum's order).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Round {
    /// To nearest, ties to even.
    Rte = 0,
    /// Towards +∞ (ceil).
    Rtp = 1,
    /// Towards −∞ (floor).
    Rtn = 2,
    /// Towards zero (truncate).
    Rtz = 3,
}

/// A float instruction's destination clamp (ISA.xml:421-460): min/max with NaN taken as the other operand, so a NaN result clamps to the low end.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Clamp {
    None = 0,
    /// max(x, 0).
    ZeroInf = 1,
    /// clamp(x, -1, 1).
    MinusOneOne = 2,
    /// clamp(x, 0, 1).
    ZeroOne = 3,
}

/// A branch target, bound to an instruction index by [`Kernel::bind`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Label(usize);

// ---------------------------------------------------------------------------
// One instruction under construction
// ---------------------------------------------------------------------------

/// Field positions shared by the ALU forms (va_pack.c `va_pack_alu`).
const OPCODE: u32 = 48;
const DEST: u32 = 40;
const PAGE: u32 = 57;
const FLOW: u32 = 59;
/// Write mask in 47:46: full, low half, high half (va_pack.c:146-158).
const MASK_FULL: u64 = 3;
const MASK_H0: u64 = 1;
const MASK_H1: u64 = 2;
/// A staging register's flags in 47:46: read for a store, write for a load (valhall.py:166-172).
const SR_READ: u64 = 1;
const SR_WRITE: u64 = 2;

/// One instruction word plus the FAU it has claimed so far.
struct Ins {
    word: u64,
    /// The one 64-bit FAU entry this instruction reads, if any: a uniform slot (0 to 127), or a special value (G#200 | page << 4 | index).
    slot: Option<u16>,
    /// The distinct 32-bit FAU words read: G#0xx = uniform (slot << 1 | word), G#1xx = LUT index.
    words: [u16; 2],
    used: usize,
}

impl Ins {
    fn new(opcode: u64) -> Ins {
        Ins { word: opcode << OPCODE, slot: None, words: [0; 2], used: 0 }
    }

    fn bits(&mut self, value: u64, at: u32) {
        self.word |= value << at;
    }

    /// Claims one 32-bit FAU word, enforcing the two-word budget.
    fn fau_word(&mut self, key: u16) {
        if self.words[..self.used].contains(&key) {
            return;
        }
        // WHY: an instruction reads at most 64 bits of uniforms and LUT immediates combined (va_validate.c:12-13); a third distinct word has no port to come in on.
        assert!(self.used < 2, "valhall: an instruction may read at most two distinct 32-bit uniform/LUT words");
        self.words[self.used] = key;
        self.used += 1;
    }

    /// Claims a uniform slot, enforcing the one-slot rule, and sets its FAU page.
    fn fau_slot(&mut self, slot: u8) {
        self.fau_entry(slot as u16, slot >> 5);
    }

    /// Claims a 64-bit FAU entry (keyed as `slot` holds it) on FAU page `page`, enforcing the one-entry rule.
    fn fau_entry(&mut self, key: u16, page: u8) {
        match self.slot {
            None => {
                self.slot = Some(key);
                self.bits(page as u64, PAGE);
            }
            // WHY: the hardware fetches one 64-bit FAU entry per instruction from one page (va_validate.c:10-11); a second entry would read whatever the first one's port carries.
            Some(s) => assert!(s == key, "valhall: an instruction may read only one 64-bit uniform slot or special value"),
        }
    }

    /// Encodes a 32-bit source byte at bit `at`.
    fn src(&mut self, s: impl Into<Src>, at: u32) {
        let byte = match s.into() {
            Src::Reg(x) => x.0 as u64,
            Src::Uniform(x) => {
                self.fau_slot(x.slot);
                self.fau_word(((x.slot as u16) << 1) | x.word as u16);
                // The low 5 bits of the slot go in the byte; the top 2 are the page (va_pack.c:117-130).
                0x80 | ((x.slot & 31) as u64) << 1 | x.word as u64
            }
            Src::Lut(x) => {
                self.fau_word(0x100 | x.0 as u16);
                0xC0 | x.0 as u64
            }
            Src::Special(x) => {
                let (page, idx) = x.which.place();
                let key = 0x200 | (page as u16) << 4 | idx as u16;
                self.fau_entry(key, page);
                self.fau_word(0x400 | (page as u16) << 4 | (idx as u16) << 1 | x.word as u16);
                // As LUT entry 32 + its index, the word in bit 0 (va_pack.c `va_pack_fau_64`: (0x7 << 5) | special << 1).
                0xE0 | (idx as u64) << 1 | x.word as u64
            }
        };
        self.bits(byte, at);
    }

    /// Encodes a 64-bit source byte at bit `at`; a whole uniform slot claims both its words.
    fn src64(&mut self, s: impl Into<Src64>, at: u32) {
        let byte = match s.into() {
            Src64::Pair(p) => p.0 as u64,
            Src64::Uniform(x) => {
                self.fau_slot(x.0);
                self.fau_word((x.0 as u16) << 1);
                self.fau_word(((x.0 as u16) << 1) | 1);
                0x80 | ((x.0 & 31) as u64) << 1
            }
        };
        self.bits(byte, at);
    }

    /// An f32 source in ALU position `i`: byte 8i, negate at 38 - 2i, abs at 39 - 2i, the widen at 28 - 2i (va_pack.c `va_pack_alu`: the swizzle field of a 32-bit source, `va_pack_widen_f32`).
    fn float(&mut self, f: impl Into<Float>, i: u32) {
        let f = f.into();
        self.src(f.src, 8 * i);
        self.bits(f.widen as u64, 28 - 2 * i);
        self.bits(f.neg as u64, 38 - 2 * i);
        self.bits(f.abs as u64, 39 - 2 * i);
    }

    /// A v2f16 source in ALU position `i`: as [`Ins::float`] plus the 16-bit swizzle at 28 - 2i.
    fn half2(&mut self, h: impl Into<Half2>, i: u32) {
        let h = h.into();
        self.src(h.src, 8 * i);
        self.bits(h.swz as u64, 28 - 2 * i);
        self.bits(h.neg as u64, 38 - 2 * i);
        self.bits(h.abs as u64, 39 - 2 * i);
    }

    fn dst(&mut self, d: impl Into<Dst>) {
        let (x, mask) = match d.into() {
            Dst::Full(x) => (x, MASK_FULL),
            Dst::H0(x) => (x, MASK_H0),
            Dst::H1(x) => (x, MASK_H1),
        };
        self.bits(x.0 as u64 | mask << 6, DEST);
    }

    fn dst64(&mut self, p: Pair) {
        self.bits(p.0 as u64 | MASK_FULL << 6, DEST);
    }
}

// ---------------------------------------------------------------------------
// The builder
// ---------------------------------------------------------------------------

/// Where a kernel under construction keeps its words, its labels and its branches: a fixed array with no allocator ([`Fixed`], what [`Kernel`] names) or storage that grows with the kernel ([`Heap`], what [`Grown`] names).
/// Sealed: the two kinds here are the only ones.
pub trait Store: store::Sealed {
    /// The word of the next instruction, at index `at`: the kernel's length before it.
    #[doc(hidden)]
    fn put(&mut self, at: usize, word: u64);
    /// The word at `at`, an instruction already emitted.
    #[doc(hidden)]
    fn word(&mut self, at: usize) -> &mut u64;
    /// The first `len` words.
    #[doc(hidden)]
    fn words(&self, len: usize) -> &[u64];
    /// Label `l`, the next one, not yet bound.
    #[doc(hidden)]
    fn new_label(&mut self, l: usize);
    /// Where label `l` is bound, if it is.
    #[doc(hidden)]
    fn label(&mut self, l: usize) -> &mut Option<usize>;
    /// Branch `n`, the next one: (its instruction's index, its label).
    #[doc(hidden)]
    fn new_branch(&mut self, n: usize, branch: (usize, usize));
    /// Branch `n`.
    #[doc(hidden)]
    fn branch(&self, n: usize) -> (usize, usize);
    /// Every branch resolved: none kept.
    #[doc(hidden)]
    fn no_branches(&mut self);
}

mod store {
    pub trait Sealed {}
    impl<const N: usize> Sealed for super::Fixed<N> {}
    #[cfg(feature = "ssa")]
    impl Sealed for super::Heap {}
}

/// At most `N` instruction words, in arrays, with no allocator.
/// Its labels and branches are sized by `N` too, never by a count of their own (2026-11-27: a fixed 2^6 labels refused Mahere's still frames at nine samples a pixel): every branch is one of the words, so `N` holds them all; every label a caller makes is some branch's target, so its labels never outnumber its words.
/// Running past `N` words, or making more labels than `N`, panics on the array index: a kernel that does not fit is a bug in the caller's sizing.
pub struct Fixed<const N: usize> {
    words: [u64; N],
    labels: [Option<usize>; N],
    branches: [(usize, usize); N],
}

impl<const N: usize> Store for Fixed<N> {
    fn put(&mut self, at: usize, word: u64) {
        self.words[at] = word;
    }
    fn word(&mut self, at: usize) -> &mut u64 {
        &mut self.words[at]
    }
    fn words(&self, len: usize) -> &[u64] {
        &self.words[..len]
    }
    fn new_label(&mut self, l: usize) {
        // Already None; the write is here so a kernel past `N` labels panics on this index, at the label's creation.
        self.labels[l] = None;
    }
    fn label(&mut self, l: usize) -> &mut Option<usize> {
        &mut self.labels[l]
    }
    fn new_branch(&mut self, n: usize, branch: (usize, usize)) {
        self.branches[n] = branch;
    }
    fn branch(&self, n: usize) -> (usize, usize) {
        self.branches[n]
    }
    fn no_branches(&mut self) {}
}

/// As many instruction words, labels and branches as the kernel has, on the heap: no length of its own, so memory is the only bound, and running out of it is the allocator's refusal (the owner, 2026-12-09, on the compiler's fixed 16384 words: "proof or a fix").
#[cfg(feature = "ssa")]
#[derive(Default)]
pub struct Heap {
    words: alloc::vec::Vec<u64>,
    labels: alloc::vec::Vec<Option<usize>>,
    branches: alloc::vec::Vec<(usize, usize)>,
}

#[cfg(feature = "ssa")]
impl Store for Heap {
    fn put(&mut self, at: usize, word: u64) {
        // The builder's length is this vector's: a word is put only at the end.
        debug_assert_eq!(at, self.words.len());
        self.words.push(word);
    }
    fn word(&mut self, at: usize) -> &mut u64 {
        &mut self.words[at]
    }
    fn words(&self, len: usize) -> &[u64] {
        &self.words[..len]
    }
    fn new_label(&mut self, l: usize) {
        debug_assert_eq!(l, self.labels.len());
        self.labels.push(None);
    }
    fn label(&mut self, l: usize) -> &mut Option<usize> {
        &mut self.labels[l]
    }
    fn new_branch(&mut self, n: usize, branch: (usize, usize)) {
        debug_assert_eq!(n, self.branches.len());
        self.branches.push(branch);
    }
    fn branch(&self, n: usize) -> (usize, usize) {
        self.branches[n]
    }
    fn no_branches(&mut self) {
        self.branches.clear();
    }
}

/// A kernel under construction: one method an instruction form, over the storage `S`.
pub struct Builder<S> {
    store: S,
    len: usize,
    nlabels: usize,
    /// Branches not yet resolved by `finish`.
    nbranches: usize,
}

/// A kernel under construction, holding at most `N` instruction words with no allocator ([`Fixed`]).
pub type Kernel<const N: usize> = Builder<Fixed<N>>;

/// A kernel under construction of any length ([`Heap`]): what the SSA compiler emits into.
#[cfg(feature = "ssa")]
pub type Grown = Builder<Heap>;

/// A branch whose target lies past what its offset field holds: the instruction at `at` to the one at `to` ([`Grown::finish`]).
#[cfg(feature = "ssa")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OutOfReach {
    pub at: usize,
    pub to: usize,
}

/// A branch's offset field: 27 bits at 34:8, signed, in instructions from the next one (ISA.xml:810-822), so a branch reaches 2^26 instructions back and 2^26 - 1 forward of the instruction after it.
const OFFSET_BITS: u32 = 27;

/// The offset of a branch at `at` to `target`, relative to the next instruction, in instructions.
fn offset(at: usize, target: usize) -> i64 {
    target as i64 - (at as i64 + 1)
}

/// Whether `offset` is one the field holds.
#[cfg(feature = "ssa")]
fn reaches(offset: i64) -> bool {
    offset >= -(1 << (OFFSET_BITS - 1)) && offset < 1 << (OFFSET_BITS - 1)
}

/// The instruction just emitted, for setting its flow field.
pub struct Placed<'k> {
    word: &'k mut u64,
}

impl Placed<'_> {
    fn current(&self) -> u64 {
        (*self.word >> FLOW) & 15
    }

    /// Waits on `slot` after this instruction (so the NEXT instruction sees the slot's result); repeated calls build wait01, wait012 and so on.
    pub fn wait(self, slot: Slot) -> Self {
        let f = self.current();
        // WHY: the flow field holds one value, and only 0 to 7 are wait sets of slots 0-2; OR-ing a slot bit into reconverge or end would make a different flow.
        assert!(f <= 7, "valhall: a wait cannot share the flow field with reconverge, end or a special wait");
        *self.word |= (1u64 << slot as u64) << FLOW;
        self
    }

    /// Marks the last instruction before a possible change of the active-thread mask.
    pub fn reconverge(self) -> Self {
        self.flow(Flow::Reconverge)
    }

    /// Ends the shader after this instruction.
    pub fn end(self) -> Self {
        self.flow(Flow::End)
    }

    /// The destination clamp of a float instruction that has one (FADD, FMA, FMIN, FMAX, f32 and v2f16; ISA.xml's `Clamp`, bits 33:32, va_pack.c:699-700): free where a max with 0 or a clamp to [0, 1] would be an instruction.
    pub fn clamp(self, c: Clamp) -> Self {
        // WHY: two clamps on one instruction would OR into a third (0_inf | m1_1 is 0_1); the caller means one.
        assert!((*self.word >> 32) & 3 == 0, "valhall: this instruction already carries a clamp");
        *self.word |= (c as u64) << 32;
        self
    }

    /// Sets any flow value.
    pub fn flow(self, f: Flow) -> Self {
        // WHY: the flow field holds one value; overwriting a wait with end (or the reverse) would silently drop the first.
        assert!(self.current() == 0, "valhall: this instruction already carries a flow");
        *self.word |= (f as u64) << FLOW;
        self
    }
}

impl<const N: usize> Default for Builder<Fixed<N>> {
    fn default() -> Self {
        Self::new()
    }
}

impl<const N: usize> Builder<Fixed<N>> {
    /// An empty kernel.
    pub const fn new() -> Self {
        // A branch offset is a 27-bit signed field in instructions (ISA.xml:822); with N at most 2^26, every offset between two of this kernel's instructions fits, so no branch needs a range check.
        const { assert!(N <= 1 << 26, "valhall: a kernel is at most 2^26 instructions") };
        Builder { store: Fixed { words: [0; N], labels: [None; N], branches: [(0, 0); N] }, len: 0, nlabels: 0, nbranches: 0 }
    }

    /// Resolves every branch and returns the words.
    pub fn finish(&mut self) -> &[u64] {
        for n in 0..self.nbranches {
            let (at, l) = self.store.branch(n);
            let target = (*self.store.label(l)).expect("valhall: branch to a label never bound");
            *self.store.word(at) |= (offset(at, target) as u64 & ((1 << OFFSET_BITS) - 1)) << 8;
        }
        self.nbranches = 0;
        self.store.words(self.len)
    }
}

#[cfg(feature = "ssa")]
impl Builder<Heap> {
    /// An empty kernel.
    pub fn new() -> Self {
        Builder { store: Heap::default(), len: 0, nlabels: 0, nbranches: 0 }
    }

    /// Resolves every branch and returns the words, or the first branch whose target is past its reach.
    pub fn finish(&mut self) -> Result<&[u64], OutOfReach> {
        for n in 0..self.nbranches {
            let (at, l) = self.store.branch(n);
            let target = (*self.store.label(l)).expect("valhall: branch to a label never bound");
            let offset = offset(at, target);
            // WHY: this kernel has no length of its own, so a branch may span more than its offset field holds, and one compiled from a form someone else wrote (`ssa::form::from_vsf`) is any length.
            // PROOF: the field is 27 bits and the mask below keeps the low 27, so an offset outside it would be written as another: a branch to an instruction 2^27 away from the one meant, silently.
            if !reaches(offset) {
                return Err(OutOfReach { at, to: target });
            }
            *self.store.word(at) |= (offset as u64 & ((1 << OFFSET_BITS) - 1)) << 8;
        }
        self.nbranches = 0;
        self.store.no_branches();
        Ok(self.store.words(self.len))
    }
}

#[cfg(feature = "ssa")]
impl Default for Builder<Heap> {
    fn default() -> Self {
        Self::new()
    }
}

impl<S: Store> Builder<S> {
    /// Number of instructions emitted so far.
    pub const fn len(&self) -> usize {
        self.len
    }

    /// True before the first instruction.
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    fn push(&mut self, ins: Ins) -> Placed<'_> {
        let at = self.len;
        self.store.put(at, ins.word);
        self.len = at + 1;
        Placed { word: self.store.word(at) }
    }

    /// A new label, not yet bound.
    pub fn label(&mut self) -> Label {
        let l = self.nlabels;
        self.store.new_label(l);
        self.nlabels = l + 1;
        Label(l)
    }

    /// Binds `l` to the next instruction emitted.
    pub fn bind(&mut self, l: Label) {
        let at = self.len;
        let place = self.store.label(l.0);
        // WHY: binding twice would leave earlier branches aimed at a target the caller no longer means.
        assert!(place.is_none(), "valhall: label bound twice");
        *place = Some(at);
    }

    /// A new label bound to the next instruction emitted (a loop head).
    pub fn here(&mut self) -> Label {
        let l = self.label();
        self.bind(l);
        l
    }

    /// The last instruction emitted, for setting its flow field after the fact (the SSA compiler ends a kernel this way). Panics on an empty kernel: there is nothing to end.
    pub fn last(&mut self) -> Placed<'_> {
        let at = self.len - 1;
        Placed { word: self.store.word(at) }
    }

    /// The flow field of the last instruction emitted (0 none, else a [`Flow`] value): whether a reconverge can still go on it.
    pub fn last_flow(&self) -> u64 {
        (self.store.words(self.len)[self.len - 1] >> FLOW) & 15
    }

    /// `NOP` (ISA.xml:793-802): nothing, a place for a flow (a reconverge where the last instruction of a block already waits on a load).
    pub fn nop(&mut self) -> Placed<'_> {
        let mut i = Ins::new(0x000);
        // No destination: Mesa's placeholder (`NOP.end`, `00 00 00 00 00 c0 00 78`).
        i.bits(0xC0, DEST);
        self.push(i)
    }

    // --- Integer ALU -------------------------------------------------------

    /// `IADD_IMM.i32 dst, a, #imm`: a + a 32-bit immediate (ISA.xml:3499-3513); with `a` = [`Lut::ZERO`] it is the canonical immediate move.
    pub fn iadd_imm_i32(&mut self, dst: impl Into<Dst>, a: impl Into<Src>, imm: u32) -> Placed<'_> {
        let mut i = Ins::new(0x110);
        i.src(a, 0);
        i.bits(imm as u64, 8);
        i.dst(dst);
        self.push(i)
    }

    /// `MOV.i32 dst, a` (ISA.xml:2053-2060).
    pub fn mov_i32(&mut self, dst: impl Into<Dst>, a: impl Into<Src>) -> Placed<'_> {
        let mut i = Ins::new(0x091);
        i.src(a, 0);
        i.dst(dst);
        self.push(i)
    }

    /// `IADD.u32 dst, a, b`: wrapping a + b (ISA.xml:2512-2517, opcode2 0 at 19:16).
    pub fn iadd_u32(&mut self, dst: impl Into<Dst>, a: impl Into<Src>, b: impl Into<Src>) -> Placed<'_> {
        self.int2(0x0A0, 0x0, dst, a, b)
    }

    /// `ISUB.s32 dst, a, b`: wrapping a - b (ISA.xml:2629-2634, opcode2 1 at 19:16).
    pub fn isub_s32(&mut self, dst: impl Into<Dst>, a: impl Into<Src>, b: impl Into<Src>) -> Placed<'_> {
        self.int2(0x0A8, 0x1, dst, a, b)
    }

    /// `IMUL.i32 dst, a, b`: the low 32 bits of a * b (ISA.xml:2710-2715, opcode2 G#A at 19:16).
    pub fn imul_i32(&mut self, dst: impl Into<Dst>, a: impl Into<Src>, b: impl Into<Src>) -> Placed<'_> {
        self.int2(0x0A0, 0xA, dst, a, b)
    }

    /// Two-source integer group: widen fields (36, 26) and saturate (30) left 0.
    fn int2(&mut self, opcode: u64, opcode2: u64, dst: impl Into<Dst>, a: impl Into<Src>, b: impl Into<Src>) -> Placed<'_> {
        let mut i = Ins::new(opcode);
        i.bits(opcode2, 16);
        i.src(a, 0);
        i.src(b, 8);
        i.dst(dst);
        self.push(i)
    }

    /// `SHADDX.u64 dst, a, b.w0, shift:s`: a + (zero-extended low word of b << s), for addresses (ISA.xml:2686-2703).
    /// `b` is named as a pair, as Mesa does, but only its low register is read.
    pub fn shaddx_u64(&mut self, dst: Pair, a: impl Into<Src64>, b: Pair, shift: u8) -> Placed<'_> {
        // WHY: the shift is a 3-bit field at 22:20; 8 or more would spill into the source byte above it.
        assert!(shift < 8, "valhall: SHADDX shifts by 0 to 7");
        let mut i = Ins::new(0x1A3);
        i.bits(0x7, 16);
        i.bits(shift as u64, 20);
        i.src64(a, 0);
        i.src64(b, 8);
        // B's widen at 29:26 = 8, `w0` in `Swizzles (64-bit)` (ISA.xml:257-274).
        i.bits(8, 26);
        i.dst64(dst);
        self.push(i)
    }

    /// `LSHIFT_AND.i32 dst, a, shift.bN, b`: (a << byte N of shift) & b (ISA.xml:2849-2854, opcode2 G#100 under mask G#703 at 24).
    pub fn lshift_and_i32(&mut self, dst: impl Into<Dst>, a: impl Into<Src>, shift: impl Into<Src>, byte: Byte, b: impl Into<Src>) -> Placed<'_> {
        self.shift(1 << 32, dst, a, shift, byte, b)
    }

    /// `LSHIFT_OR.i32 dst, a, shift.bN, b`: (a << byte N of shift) | b (ISA.xml:2946-2951, opcode2 G#101).
    pub fn lshift_or_i32(&mut self, dst: impl Into<Dst>, a: impl Into<Src>, shift: impl Into<Src>, byte: Byte, b: impl Into<Src>) -> Placed<'_> {
        self.shift(1 << 32 | 1 << 24, dst, a, shift, byte, b)
    }

    /// `RSHIFT_OR.i32 dst, a, shift.bN, b`: (a >> byte N of shift, logical) | b (ISA.xml:2981-2986, opcode2 G#001).
    pub fn rshift_or_i32(&mut self, dst: impl Into<Dst>, a: impl Into<Src>, shift: impl Into<Src>, byte: Byte, b: impl Into<Src>) -> Placed<'_> {
        self.shift(1 << 24, dst, a, shift, byte, b)
    }

    /// The shift group: sources in ISA order A, shift, B (Mesa's IR swaps 1 and 2, valhall.h `va_swap_12`); the shift byte's lane at 29:26; not-B (35), not-result (30) and A's widen (39:36) left 0.
    fn shift(&mut self, opcode2: u64, dst: impl Into<Dst>, a: impl Into<Src>, shift: impl Into<Src>, byte: Byte, b: impl Into<Src>) -> Placed<'_> {
        let mut i = Ins::new(0x0B4);
        i.word |= opcode2;
        i.src(a, 0);
        i.src(shift, 8);
        i.src(b, 16);
        i.bits(byte as u64, 26);
        i.dst(dst);
        self.push(i)
    }

    /// `LSHIFT_XOR.i32 dst, a, shift.bN, b`: (a << byte N of shift) ^ b (ISA.xml:3043-3048, opcode2 G#102).
    pub fn lshift_xor_i32(&mut self, dst: impl Into<Dst>, a: impl Into<Src>, shift: impl Into<Src>, byte: Byte, b: impl Into<Src>) -> Placed<'_> {
        self.shift(1 << 32 | 2 << 24, dst, a, shift, byte, b)
    }

    /// `RSHIFT_AND.i32 dst, a, shift.bN, b`: (a >> byte N of shift, logical) & b (ISA.xml:2883-2889, opcode2 G#000).
    pub fn rshift_and_i32(&mut self, dst: impl Into<Dst>, a: impl Into<Src>, shift: impl Into<Src>, byte: Byte, b: impl Into<Src>) -> Placed<'_> {
        self.shift(0, dst, a, shift, byte, b)
    }

    /// `RSHIFT_XOR.i32 dst, a, shift.bN, b`: (a >> byte N of shift, logical) ^ b (ISA.xml:3077-3083, opcode2 G#002); Mesa's vector `82 4c c0 52 00 cc b4 00` is the same form with not_result set (assembler-cases.txt:193).
    pub fn rshift_xor_i32(&mut self, dst: impl Into<Dst>, a: impl Into<Src>, shift: impl Into<Src>, byte: Byte, b: impl Into<Src>) -> Placed<'_> {
        self.shift(2 << 24, dst, a, shift, byte, b)
    }

    // --- Workgroups ----------------------------------------------------------

    /// `BARRIER.slot7.wait` (ISA.xml:857-865): every invocation of the workgroup waits here until all have arrived, and the workgroup's memory written before it is seen by all after it. Slot 7 and the `wait` flow are required (the ISA's own words); Mesa's vector is `00 00 00 c0 01 c0 45 48` (assembler-cases.txt:60).
    /// The instruction before it must wait on every slot with memory work outstanding (va_insert_flow.c: "We need to wait for all general slots before a barrier ... The DDK is observed to use the same workaround"): the caller's (the SSA compiler puts `.wait0` there).
    pub fn barrier(&mut self) -> Placed<'_> {
        let mut i = Ins::new(0x045);
        // No destination: the G#C0 placeholder, as Mesa's vector.
        i.bits(0xC0, DEST);
        i.bits(7, 30);
        i.bits(Flow::Wait as u64, FLOW);
        self.push(i)
    }

    /// `MUX.i32.mode dst, a, b, mask` (ISA.xml:3139-3154): [`Mux::Bit`] takes a's bits where the mask's are set and b's elsewhere, so a compare's all-ones/zero result selects whole words: `select(mask, a, b)`.
    pub fn mux_i32(&mut self, dst: impl Into<Dst>, mode: Mux, a: impl Into<Src>, b: impl Into<Src>, mask: impl Into<Src>) -> Placed<'_> {
        let mut i = Ins::new(0x0B8);
        i.src(a, 0);
        i.src(b, 8);
        i.src(mask, 16);
        i.bits(mode as u64, 32);
        i.dst(dst);
        self.push(i)
    }

    /// `ICMP_OR.u32.cond.result dst, a, b, or`: (a cond b) OR the boolean in `or`; tie `or` to [`Lut::ZERO`] for a plain compare (ISA.xml:3288-3293, group 3280-3312).
    pub fn icmp_or_u32(&mut self, dst: impl Into<Dst>, cond: Cond, result: CmpResult, a: impl Into<Src>, b: impl Into<Src>, or: impl Into<Src>) -> Placed<'_> {
        let mut i = Ins::new(0x0F0);
        i.src(a, 0);
        i.src(b, 8);
        i.src(or, 16);
        i.bits(result as u64, 30);
        i.bits(cond as u64, 32);
        i.dst(dst);
        self.push(i)
    }

    // --- Conversions -------------------------------------------------------

    /// `U32_TO_F32 dst, a`, round to nearest even (ISA.xml:1838-1843, opcode2 G#19 at 20:16).
    pub fn u32_to_f32(&mut self, dst: impl Into<Dst>, a: impl Into<Src>) -> Placed<'_> {
        let mut i = Ins::new(0x090);
        i.bits(0x19, 16);
        i.src(a, 0);
        i.dst(dst);
        self.push(i)
    }

    /// `S32_TO_F32 dst, a`, round to nearest even (ISA.xml:1823-1828, opcode2 9).
    pub fn s32_to_f32(&mut self, dst: impl Into<Dst>, a: impl Into<Src>) -> Placed<'_> {
        let mut i = Ins::new(0x090);
        i.bits(0x9, 16);
        i.src(a, 0);
        i.dst(dst);
        self.push(i)
    }

    /// `F32_TO_S32.round dst, a` (ISA.xml:1888-1893, opcode2 G#C; the round mode at 31:30, ISA.xml:387 and valhall.py `roundmode`).
    pub fn f32_to_s32(&mut self, dst: impl Into<Dst>, a: impl Into<Src>, round: Round) -> Placed<'_> {
        self.convert(0xC, dst, a, round)
    }

    /// `F32_TO_U32.round dst, a` (ISA.xml:1894-1899, opcode2 G#1C).
    pub fn f32_to_u32(&mut self, dst: impl Into<Dst>, a: impl Into<Src>, round: Round) -> Placed<'_> {
        self.convert(0x1C, dst, a, round)
    }

    /// `FROUND.f32.round dst, a`: a rounded to an integral value, as a float (ISA.xml:2034-2039, opcode2 G#D); [`Round::Rtn`] is floor.
    pub fn fround_f32(&mut self, dst: impl Into<Dst>, a: impl Into<Src>, round: Round) -> Placed<'_> {
        self.convert(0xD, dst, a, round)
    }

    fn convert(&mut self, opcode2: u64, dst: impl Into<Dst>, a: impl Into<Src>, round: Round) -> Placed<'_> {
        let mut i = Ins::new(0x090);
        i.bits(opcode2, 16);
        i.src(a, 0);
        i.bits(round as u64, 30);
        i.dst(dst);
        self.push(i)
    }

    /// `U16_TO_U32 dst, a.hN`: zero-extends one half (ISA.xml:1868-1873, opcode2 G#14 at 20:16, lane at 28).
    pub fn u16_to_u32(&mut self, dst: impl Into<Dst>, a: impl Into<Src>, half: Half) -> Placed<'_> {
        let mut i = Ins::new(0x090);
        i.bits(0x14, 16);
        i.src(a, 0);
        i.bits(half as u64, 28);
        i.dst(dst);
        self.push(i)
    }

    /// `MKVEC.v2i16 dst, a.hN, b.hM`: a's half | b's half << 16 (ISA.xml:2567-2575, opcode2 5 at 19:16, lanes at 28 and 26).
    pub fn mkvec_v2i16(&mut self, dst: impl Into<Dst>, a: impl Into<Src>, a_half: Half, b: impl Into<Src>, b_half: Half) -> Placed<'_> {
        let mut i = Ins::new(0x0A1);
        i.bits(0x5, 16);
        i.src(a, 0);
        i.src(b, 8);
        i.bits(a_half as u64, 28);
        i.bits(b_half as u64, 26);
        i.dst(dst);
        self.push(i)
    }

    // --- Float ALU ---------------------------------------------------------

    /// `FADD.f32 dst, a, b`, round to nearest even (ISA.xml:2361-2366, group 2360-2378); a [`Dst::H0`] destination narrows the sum to f16.
    pub fn fadd_f32(&mut self, dst: impl Into<Dst>, a: impl Into<Float>, b: impl Into<Float>) -> Placed<'_> {
        let mut i = Ins::new(0x0A4);
        i.float(a, 0);
        i.float(b, 1);
        i.dst(dst);
        self.push(i)
    }

    /// `FADD.v2f16 dst, a, b`, per lane (ISA.xml:2367-2372).
    pub fn fadd_v2f16(&mut self, dst: impl Into<Dst>, a: impl Into<Half2>, b: impl Into<Half2>) -> Placed<'_> {
        let mut i = Ins::new(0x0A5);
        i.half2(a, 0);
        i.half2(b, 1);
        i.dst(dst);
        self.push(i)
    }

    /// `FMA.f32 dst, a, b, c`: a * b + c with one rounding (ISA.xml:2830-2834, group 2829-2846); with `c` = `Lut::ZERO.neg()` it is Mesa's fmul.
    pub fn fma_f32(&mut self, dst: impl Into<Dst>, a: impl Into<Float>, b: impl Into<Float>, c: impl Into<Float>) -> Placed<'_> {
        let mut i = Ins::new(0x0B2);
        i.float(a, 0);
        i.float(b, 1);
        i.float(c, 2);
        i.dst(dst);
        self.push(i)
    }

    /// `FMA.v2f16 dst, a, b, c`, per lane (ISA.xml:2835-2839).
    pub fn fma_v2f16(&mut self, dst: impl Into<Dst>, a: impl Into<Half2>, b: impl Into<Half2>, c: impl Into<Half2>) -> Placed<'_> {
        let mut i = Ins::new(0x0B3);
        i.half2(a, 0);
        i.half2(b, 1);
        i.half2(c, 2);
        i.dst(dst);
        self.push(i)
    }

    /// `FRCP.f32 dst, a`: 1 / a (ISA.xml:2256-2261, source modifiers 2325).
    pub fn frcp_f32(&mut self, dst: impl Into<Dst>, a: impl Into<Float>) -> Placed<'_> {
        let mut i = Ins::new(0x09C);
        i.float(a, 0);
        i.dst(dst);
        self.push(i)
    }

    /// `FREXPE.f32 dst, a`: a's exponent as an integer (ISA.xml:2216-2249, opcode G#99, opcode2 2), the `sqrt` (bit 24) and `log` (bit 25) forms adjusting the split to Valhall's argument reductions.
    pub fn frexpe_f32(&mut self, dst: impl Into<Dst>, a: impl Into<Src>, sqrt: bool, log: bool) -> Placed<'_> {
        let mut i = Ins::new(0x099);
        i.bits(0x2, 16);
        i.bits(sqrt as u64, 24);
        i.bits(log as u64, 25);
        i.src(a, 0);
        i.dst(dst);
        self.push(i)
    }

    /// `FLOGD.f32 dst, a`: the special function unit's logarithm, which needs the argument reduction of Mesa's `bi_flog2_32` around it (ISA.xml:2280, opcode2 8 under G#9C).
    pub fn flogd_f32(&mut self, dst: impl Into<Dst>, a: impl Into<Float>) -> Placed<'_> {
        let mut i = Ins::new(0x09C);
        i.bits(0x8, 16);
        i.float(a, 0);
        i.dst(dst);
        self.push(i)
    }

    /// `FADD_LSCALE.f32 dst, a, b`: the addition specialised for the logarithm's reduction (ISA.xml:2477-2488, opcode G#A4, opcode2 9).
    pub fn fadd_lscale_f32(&mut self, dst: impl Into<Dst>, a: impl Into<Float>, b: impl Into<Float>) -> Placed<'_> {
        let mut i = Ins::new(0x0A4);
        i.bits(0x9, 16);
        i.float(a, 0);
        i.float(b, 1);
        i.dst(dst);
        self.push(i)
    }

    /// `FEXP.f32 dst, fixed, x`: 2 to the power of `fixed`, an 8:24 fixed-point number; `x` is the same argument as a float, for the special cases (ISA.xml:2462-2475, opcode G#A4, opcode2 8).
    pub fn fexp_f32(&mut self, dst: impl Into<Dst>, fixed: impl Into<Src>, x: impl Into<Float>) -> Placed<'_> {
        let mut i = Ins::new(0x0A4);
        i.bits(0x8, 16);
        i.src(fixed, 0);
        i.float(x, 1);
        i.dst(dst);
        self.push(i)
    }

    /// `FMIN.f32 dst, a, b` (ISA.xml:2382-2398, opcode G#A4 with opcode2 2 at 19:16).
    pub fn fmin_f32(&mut self, dst: impl Into<Dst>, a: impl Into<Float>, b: impl Into<Float>) -> Placed<'_> {
        let mut i = Ins::new(0x0A4);
        i.bits(0x2, 16);
        i.float(a, 0);
        i.float(b, 1);
        i.dst(dst);
        self.push(i)
    }

    /// `FMAX.f32 dst, a, b` (ISA.xml:2401-2417, opcode2 3).
    pub fn fmax_f32(&mut self, dst: impl Into<Dst>, a: impl Into<Float>, b: impl Into<Float>) -> Placed<'_> {
        let mut i = Ins::new(0x0A4);
        i.bits(0x3, 16);
        i.float(a, 0);
        i.float(b, 1);
        i.dst(dst);
        self.push(i)
    }

    /// `FMIN.v2f16 dst, a, b`, per lane (ISA.xml:2388-2393, opcode G#A5 with opcode2 2).
    pub fn fmin_v2f16(&mut self, dst: impl Into<Dst>, a: impl Into<Half2>, b: impl Into<Half2>) -> Placed<'_> {
        let mut i = Ins::new(0x0A5);
        i.bits(0x2, 16);
        i.half2(a, 0);
        i.half2(b, 1);
        i.dst(dst);
        self.push(i)
    }

    /// `FMAX.v2f16 dst, a, b`, per lane (ISA.xml:2407-2412, opcode2 3).
    pub fn fmax_v2f16(&mut self, dst: impl Into<Dst>, a: impl Into<Half2>, b: impl Into<Half2>) -> Placed<'_> {
        let mut i = Ins::new(0x0A5);
        i.bits(0x3, 16);
        i.half2(a, 0);
        i.half2(b, 1);
        i.dst(dst);
        self.push(i)
    }

    /// `FRSQ.f32 dst, a`: 1 / sqrt(a) (ISA.xml:2268-2273, opcode2 2 under SFU G#9C).
    pub fn frsq_f32(&mut self, dst: impl Into<Dst>, a: impl Into<Float>) -> Placed<'_> {
        let mut i = Ins::new(0x09C);
        i.bits(0x2, 16);
        i.float(a, 0);
        i.dst(dst);
        self.push(i)
    }

    /// `FCMP_OR.f32.cond.result dst, a, b, or` (ISA.xml:3355-3360, group 3347-3372).
    pub fn fcmp_or_f32(&mut self, dst: impl Into<Dst>, cond: Cond, result: CmpResult, a: impl Into<Float>, b: impl Into<Float>, or: impl Into<Src>) -> Placed<'_> {
        let mut i = Ins::new(0x0F4);
        i.float(a, 0);
        i.float(b, 1);
        i.src(or, 16);
        i.bits(result as u64, 30);
        i.bits(cond as u64, 32);
        i.dst(dst);
        self.push(i)
    }

    // --- Branches ----------------------------------------------------------

    /// `BRANCHZ cond, target`: branches when `cond` is NONZERO (the ISA's default sense, despite the name; ISA.xml:804-827).
    /// A divergent branch needs `.reconverge()`.
    pub fn branchz(&mut self, cond: impl Into<Src>, target: Label) -> Placed<'_> {
        self.branch(cond, target, false)
    }

    /// `BRANCHZ.eq cond, target`: branches when `cond` is zero (bit 36).
    pub fn branchz_eq(&mut self, cond: impl Into<Src>, target: Label) -> Placed<'_> {
        self.branch(cond, target, true)
    }

    /// An unconditional jump: `BRANCHZ.eq` on the LUT zero, Mesa's lowering of a jump (va_lower_isel.c).
    pub fn jump(&mut self, target: Label) -> Placed<'_> {
        self.branch(Lut::ZERO, target, true)
    }

    fn branch(&mut self, cond: impl Into<Src>, target: Label, eq: bool) -> Placed<'_> {
        let mut i = Ins::new(0x01F);
        i.src(cond, 0);
        i.bits(eq as u64, 36);
        // No destination: Mesa writes the G#C0 placeholder there (va_pack.c, "Placeholder").
        i.bits(0xC0, DEST);
        let n = self.nbranches;
        self.store.new_branch(n, (self.len, target.0));
        self.nbranches = n + 1;
        self.push(i)
    }

    // --- Memory ------------------------------------------------------------

    /// `LOAD.i8.w0.unsigned.slotS @dst, [addr], offset`: one byte, zero-extended to 32 bits (ISA.xml:1454-1468; lane `w0` = 6, ISA.xml:300-309).
    pub fn load_i8_w0(&mut self, dst: Reg, addr: Pair, offset: i16, slot: Slot) -> Placed<'_> {
        self.load(0, 6, 1, dst, addr, offset, slot)
    }

    /// `LOAD.i16.w0.unsigned.slotS @dst, [addr], offset`: one half-word, zero-extended to 32 bits (ISA.xml:1470-1484; lane `w0` = 2, ISA.xml:311-320).
    pub fn load_i16_w0(&mut self, dst: Reg, addr: Pair, offset: i16, slot: Slot) -> Placed<'_> {
        self.load(1, 2, 1, dst, addr, offset, slot)
    }

    /// `LOAD.i32.unsigned.slotS @dst, [addr], offset` (ISA.xml:1502-1516; lane `w0` = 0).
    pub fn load_i32(&mut self, dst: Reg, addr: Pair, offset: i16, slot: Slot) -> Placed<'_> {
        self.load(3, 0, 1, dst, addr, offset, slot)
    }

    /// `LOAD.i64.unsigned.slotS @dst, [addr], offset` (ISA.xml:1534-1548; lane `identity` = 7, ISA.xml:354-363).
    pub fn load_i64(&mut self, dst: Pair, addr: Pair, offset: i16, slot: Slot) -> Placed<'_> {
        self.load(5, 7, 2, dst.lo(), addr, offset, slot)
    }

    /// The LOAD form (va_pack.c `va_pack_instr` + `va_pack_load`): size at 29:27, staging write register at 45:40 with flags 47:46, count at 35:33, lane at 38:36, unsigned bit 39 (Mesa always sets it), slot at 32:30, memory access 25:24 (none), signed byte offset 23:8, address pair 7:0.
    #[allow(clippy::too_many_arguments)]
    fn load(&mut self, size: u64, lane: u64, count: u64, dst: Reg, addr: Pair, offset: i16, slot: Slot) -> Placed<'_> {
        let mut i = Ins::new(0x060);
        i.bits(size, 27);
        i.bits(dst.0 as u64 | SR_WRITE << 6, DEST);
        i.bits(count, 33);
        i.bits(lane, 36);
        i.bits(1, 39);
        i.bits(slot as u64, 30);
        i.bits(offset as u16 as u64, 8);
        i.bits(addr.0 as u64, 0);
        self.push(i)
    }

    /// `ATOM.i32.slotS.aadd @src, [addr], offset` (ISA.xml:3605-3617, `ATOM.i32`; 2026-11-20, Lumis's tile coverage and histograms): `src` added to the 32-bit word at the address, no value back. Opcode G#068 at 56:48, opcode2 3 at 29:27, the operation at 25:22 (valhall.py `atom_opc`, start 22 size 4; `aadd` 2, ISA.xml:745-765), the staging read register at 45:40 with flags 47:46, count 1 at 35:33, the slot at 32:30, an unsigned 8-bit offset at 15:8, the address pair at 7:0.
    /// Mesa's test vector `32 00 80 18 02 4c 68 08` (assembler-cases.txt) is `ATOM.i32.slot0.aadd.wait0 @r12, [r50:r51], offset:0x0`.
    pub fn atom_add_i32(&mut self, src: Reg, addr: Pair, offset: u8, slot: Slot) -> Placed<'_> {
        let mut i = Ins::new(0x068);
        i.bits(3, 27);
        i.bits(2, 22);
        i.bits(src.0 as u64 | SR_READ << 6, DEST);
        i.bits(1, 33);
        i.bits(slot as u64, 30);
        i.bits(offset as u64, 8);
        i.bits(addr.0 as u64, 0);
        self.push(i)
    }

    /// `STORE.i32.slotS @src, [addr], offset` (ISA.xml:1603-1608, group 1582-1638): staging read register at 45:40 with flags 47:46, count 1 at 35:33.
    pub fn store_i32(&mut self, src: Reg, addr: Pair, offset: i16, slot: Slot) -> Placed<'_> {
        let mut i = Ins::new(0x061);
        i.bits(3, 27);
        i.bits(src.0 as u64 | SR_READ << 6, DEST);
        i.bits(1, 33);
        i.bits(slot as u64, 30);
        i.bits(offset as u16 as u64, 8);
        i.bits(addr.0 as u64, 0);
        self.push(i)
    }

    // --- Textures ----------------------------------------------------------

    /// `TEX_SINGLE.slotS.f.32.2d.zero @dst.., @coords:coords+1, image` (ISA.xml:3738-3765, "Ordinary texturing instruction using a sampler"; owner, 2026-12-10: "we need the sampler anyways, I just do not want any polygonal floating point triangle raster disaster"): one sample of a 2D texture thru its sampler, at level 0, the channels as f32.
    /// A compute kernel has no neighbouring fragments to work a level out from, so the level is `zero` (ISA.xml:486-496), and no vertex or fragment stage is anywhere near it: the instruction is a message to the texture unit, as a LOAD is one to the load/store unit.
    /// `coords` and the register after it hold s and t as f32 (the staging registers read, in Mesa's order: pan_nir_lower_tex.c `valhall_tex_sreg`); the channels `mask` names (bit 0 the first, at least one) land in as many registers from `dst`; `image` holds the handle (`tex_handle`) in its low word and 0 in its high.
    /// Encoded from Mesa's packer and checked against its one texture vector by `tex_fetch_2d`, which differs in the opcode alone; not yet run on the device, whose jobs name no resource table yet (GPU.md).
    pub fn tex_single_2d(&mut self, dst: Reg, mask: u8, coords: Reg, image: impl Into<Src64>, slot: Slot) -> Placed<'_> {
        self.tex(0x128, dst, mask, coords, image, slot)
    }

    /// `TEX_FETCH.slotS.f.32.2d @dst.., @coords:coords+1, image` (ISA.xml:3711-3736, "Unfiltered textured instruction"): the texel at the integer place (s, t) in `coords` and the register after it, level 0, no sampler read, the channels as f32.
    /// Mesa's test vector `80 00 c0 17 34 7c 25 01` (assembler-cases.txt) is `TEX_FETCH.slot0.f.32.2d @r0:r1:r2:r3, @r60:r61, u0`.
    pub fn tex_fetch_2d(&mut self, dst: Reg, mask: u8, coords: Reg, image: impl Into<Src64>, slot: Slot) -> Placed<'_> {
        self.tex(0x125, dst, mask, coords, image, slot)
    }

    /// The texture form (va_pack.c `va_pack_instr`, its staging counts and its `BI_OPCODE_TEX_SINGLE` case; the fields' places in valhall.py): the image's 64-bit source at 7:0; no wide indices (8), array (10), texel offset (11) or shadow (12); the level's mode at 15:13, `zero` 0; the first register written at 21:16; the write mask at 25:22; the register type at 27:26, `f` 1 (ISA.xml:558-564); the dimension at 29:28, `2d` 1 (ISA.xml:478-484); the slot at 31:30; the staging registers read at 35:33, two; those written less one at 38:36; the first staging register at 45:40; the register width at 46, 32 bits 1.
    fn tex(&mut self, opcode: u64, dst: Reg, mask: u8, coords: Reg, image: impl Into<Src64>, slot: Slot) -> Placed<'_> {
        // WHY: the mask is the kernel writer's constant, four channels at most and one at least; the count of registers written is its bits, and a mask of none would encode a count of minus one.
        assert!(mask != 0 && mask < 16, "valhall: a texture instruction writes one to four channels");
        let mut i = Ins::new(opcode);
        i.src64(image, 0);
        i.bits(dst.0 as u64, 16);
        i.bits(mask as u64, 22);
        i.bits(1, 26);
        i.bits(1, 28);
        i.bits(slot as u64, 30);
        i.bits(2, 33);
        i.bits(mask.count_ones() as u64 - 1, 36);
        i.bits(coords.0 as u64, DEST);
        i.bits(1, 46);
        self.push(i)
    }
}

/// A texture and its sampler as a texture instruction's `image` names them, the low word of the 64-bit source (pan_nir_lower_tex.c `va_pack_tex_handle`): the texture's resource table at 31:27 and its index in it at 26:16, the sampler's table at 15:11 and its index at 10:0. The high word, 0, is the narrow array index, offset and level, none of which a 2D sample at level 0 has.
/// A table is one of the job's resource table's first twelve entries (valhall.h `va_is_valid_const_table`; 60 to 63 are the hardware's own, not named here).
pub const fn tex_handle(tex_table: u32, tex_index: u32, samp_table: u32, samp_index: u32) -> u64 {
    // WHY: the fields' widths, checked where the kernel is built (a constant of the kernel writer's): a wider value would spill into its neighbour and name another texture.
    assert!(tex_table < 12 && samp_table < 12 && tex_index < 1024 && samp_index < 1024, "valhall: a texture handle names a table under 12 and an index under 1024");
    ((tex_table << 27) | (tex_index << 16) | (samp_table << 11) | samp_index) as u64
}

#[cfg(all(test, feature = "ssa"))]
mod tests {
    use super::*;

    /// A branch's reach at its two ends: 2^26 instructions back and 2^26 - 1 forward of the instruction after it, and one more either way refused.
    #[test]
    fn a_branch_reaches_its_27_bits() {
        let at = 1usize << 27;
        assert!(reaches(offset(at, at + 1)));
        assert!(reaches(offset(at, at + (1 << 26))));
        assert!(!reaches(offset(at, at + (1 << 26) + 1)));
        assert!(reaches(offset(at, at + 1 - (1 << 26))));
        assert!(!reaches(offset(at, at - (1 << 26))));
    }
}
