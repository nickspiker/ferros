//! Dalvik bytecode: a method's 16-bit code units decoded into instructions (AOSP's dalvik-bytecode and instruction-formats pages).
//! Every opcode is decoded by its format; an opcode the decoder does not know is refused with its value and its code unit, never skipped.
//! Branch and switch targets are made absolute (code units from the method's start) and checked to land on an instruction; a switch's or fill-array-data's payload is read into the instruction that names it.

use super::{Error, Result};

/// How many registers a move or a return carries, and whether it is a reference.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Width {
    /// 32 bits: an int, a float, a boolean, a byte, a char or a short.
    Single,
    /// 64 bits in a register pair: a long or a double.
    Wide,
    Object,
}

/// An array element's or a field's kind, as the opcode names it (aget, aget-wide, aget-object, aget-boolean, ...).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// 32 bits: an int or a float.
    Int,
    Wide,
    Object,
    Boolean,
    Byte,
    Char,
    Short,
}

const KINDS: [Kind; 7] = [Kind::Int, Kind::Wide, Kind::Object, Kind::Boolean, Kind::Byte, Kind::Char, Kind::Short];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Invoke {
    Virtual,
    Super,
    Direct,
    Static,
    Interface,
}

const INVOKES: [Invoke; 5] = [Invoke::Virtual, Invoke::Super, Invoke::Direct, Invoke::Static, Invoke::Interface];

/// An arithmetic operation's operand type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Num {
    Int,
    Long,
    Float,
    Double,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    And,
    Or,
    Xor,
    Shl,
    Shr,
    Ushr,
    /// `rsub-int`: the literal less the register (the literal forms only).
    RSub,
}

const INT_OPS: [BinOp; 11] = [BinOp::Add, BinOp::Sub, BinOp::Mul, BinOp::Div, BinOp::Rem, BinOp::And, BinOp::Or, BinOp::Xor, BinOp::Shl, BinOp::Shr, BinOp::Ushr];
const FLOAT_OPS: [BinOp; 5] = [BinOp::Add, BinOp::Sub, BinOp::Mul, BinOp::Div, BinOp::Rem];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnOp {
    NegInt,
    NotInt,
    NegLong,
    NotLong,
    NegFloat,
    NegDouble,
    IntToLong,
    IntToFloat,
    IntToDouble,
    LongToInt,
    LongToFloat,
    LongToDouble,
    FloatToInt,
    FloatToLong,
    FloatToDouble,
    DoubleToInt,
    DoubleToLong,
    DoubleToFloat,
    IntToByte,
    IntToChar,
    IntToShort,
}

const UNOPS: [UnOp; 21] = [
    UnOp::NegInt,
    UnOp::NotInt,
    UnOp::NegLong,
    UnOp::NotLong,
    UnOp::NegFloat,
    UnOp::NegDouble,
    UnOp::IntToLong,
    UnOp::IntToFloat,
    UnOp::IntToDouble,
    UnOp::LongToInt,
    UnOp::LongToFloat,
    UnOp::LongToDouble,
    UnOp::FloatToInt,
    UnOp::FloatToLong,
    UnOp::FloatToDouble,
    UnOp::DoubleToInt,
    UnOp::DoubleToLong,
    UnOp::DoubleToFloat,
    UnOp::IntToByte,
    UnOp::IntToChar,
    UnOp::IntToShort,
];

/// The comparisons that answer -1, 0 or 1: cmpl answers -1 for a NaN, cmpg 1.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cmp {
    LFloat,
    GFloat,
    LDouble,
    GDouble,
    Long,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cond {
    Eq,
    Ne,
    Lt,
    Ge,
    Gt,
    Le,
}

const CONDS: [Cond; 6] = [Cond::Eq, Cond::Ne, Cond::Lt, Cond::Ge, Cond::Gt, Cond::Le];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PayloadKind {
    PackedSwitch,
    SparseSwitch,
    FillArrayData,
}

/// One instruction: registers as their numbers, indices into the DEX's tables as they stand, targets in code units from the method's start.
#[derive(Clone, Debug, PartialEq)]
pub enum Op {
    Nop,
    Move { dst: u16, src: u16, width: Width },
    MoveResult { dst: u16, width: Width },
    MoveException { dst: u16 },
    ReturnVoid,
    Return { src: u16, width: Width },
    /// const/4, const/16, const, const/high16: the value as the register holds it.
    Const { dst: u16, value: i32 },
    /// const-wide/16, /32, const-wide, const-wide/high16.
    ConstWide { dst: u16, value: i64 },
    ConstString { dst: u16, string: u32 },
    ConstClass { dst: u16, ty: u32 },
    MonitorEnter { reg: u16 },
    MonitorExit { reg: u16 },
    CheckCast { reg: u16, ty: u32 },
    InstanceOf { dst: u16, obj: u16, ty: u32 },
    ArrayLength { dst: u16, array: u16 },
    NewInstance { dst: u16, ty: u32 },
    NewArray { dst: u16, size: u16, ty: u32 },
    /// filled-new-array and its /range form: the array lands in the result register.
    FilledNewArray { args: Vec<u16>, ty: u32 },
    /// fill-array-data, its payload read in: each element `width` bytes, `count` of them, little-endian in `data`.
    FillArrayData { array: u16, width: u16, count: u32, data: Vec<u8> },
    Throw { reg: u16 },
    Goto { target: u32 },
    PackedSwitch { reg: u16, first_key: i32, targets: Vec<u32> },
    /// The keys strictly ascending (the format's rule, checked).
    SparseSwitch { reg: u16, keys: Vec<i32>, targets: Vec<u32> },
    Cmp { cmp: Cmp, dst: u16, a: u16, b: u16 },
    If { cond: Cond, a: u16, b: u16, target: u32 },
    IfZ { cond: Cond, a: u16, target: u32 },
    ArrayGet { kind: Kind, dst: u16, array: u16, index: u16 },
    ArrayPut { kind: Kind, src: u16, array: u16, index: u16 },
    InstanceGet { kind: Kind, dst: u16, obj: u16, field: u32 },
    InstancePut { kind: Kind, src: u16, obj: u16, field: u32 },
    StaticGet { kind: Kind, dst: u16, field: u32 },
    StaticPut { kind: Kind, src: u16, field: u32 },
    /// invoke-kind and its /range form: the argument registers in order (a wide argument takes two).
    Invoke { kind: Invoke, method: u32, args: Vec<u16> },
    Unary { op: UnOp, dst: u16, src: u16 },
    /// binop and binop/2addr (whose dst is its a).
    Binary { op: BinOp, num: Num, dst: u16, a: u16, b: u16 },
    /// binop/lit16 and binop/lit8, ints only.
    BinaryLit { op: BinOp, dst: u16, a: u16, lit: i32 },
    /// A switch's or fill-array-data's table in the instruction stream: data, reached only thru the instruction that names it.
    Payload { kind: PayloadKind },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Insn {
    /// Its first code unit, from the method's start.
    pub at: u32,
    /// Its length in code units.
    pub len: u32,
    pub op: Op,
}

impl Op {
    /// Whether execution never continues to the next instruction (it returns, throws, or always branches).
    pub fn ends_block(&self) -> bool {
        matches!(self, Op::ReturnVoid | Op::Return { .. } | Op::Throw { .. } | Op::Goto { .. } | Op::Payload { .. })
    }
    /// Every code unit it may branch to (not counting the next instruction).
    pub fn targets(&self) -> Vec<u32> {
        match self {
            Op::Goto { target } | Op::If { target, .. } | Op::IfZ { target, .. } => vec![*target],
            Op::PackedSwitch { targets, .. } | Op::SparseSwitch { targets, .. } => targets.clone(),
            _ => vec![],
        }
    }
}

fn refuse<T>(pc: usize, why: impl Into<String>) -> Result<T> {
    // A decoding refusal names the code unit; the caller adds the method.
    Err(Error { at: pc, why: format!("code unit {pc}: {}", why.into()) })
}

/// A code unit at `pc`, refused past the method's end (WHY: a format's length is the opcode's claim, and the stream may end mid-instruction in a malformed DEX).
fn unit(code: &[u16], pc: usize) -> Result<u16> {
    match code.get(pc) {
        Some(&u) => Ok(u),
        None => refuse(pc, format!("an instruction runs past the method's end ({} code units)", code.len())),
    }
}

fn u32_at(code: &[u16], pc: usize) -> Result<u32> {
    Ok(u32::from(unit(code, pc)?) | (u32::from(unit(code, pc + 1)?) << 16))
}

/// A branch from `pc` by `off` code units, absolute; one before the method's start is refused (the target's landing on an instruction is checked once all are decoded).
fn target(pc: usize, off: i32) -> Result<u32> {
    let t = pc as i64 + i64::from(off);
    if t < 0 {
        return refuse(pc, format!("a branch by {off} lands before the method's start"));
    }
    Ok(t as u32)
}

/// A payload's code units `at ..`, checked to start with `ident`.
fn payload(code: &[u16], pc: usize, off: i32, ident: u16, what: &str) -> Result<usize> {
    let at = pc as i64 + i64::from(off);
    // WHY: the payload's place is the instruction's claim; one outside the method is a malformed DEX.
    if at < 0 || at as usize >= code.len() {
        return refuse(pc, format!("{what}'s payload at {at} is outside the method"));
    }
    let at = at as usize;
    if code[at] != ident {
        return refuse(pc, format!("{what}'s payload at {at} starts with G#{:04X}, not G#{ident:04X}", code[at]));
    }
    Ok(at)
}

/// A payload's length in code units, from its header at `pc`.
fn payload_len(code: &[u16], pc: usize, kind: PayloadKind) -> Result<usize> {
    let size = usize::from(unit(code, pc + 1)?);
    Ok(match kind {
        PayloadKind::PackedSwitch => 4 + 2 * size,
        PayloadKind::SparseSwitch => 2 + 4 * size,
        PayloadKind::FillArrayData => {
            // A width under 2^16 times a count under 2^32 is under 2^48: no overflow in a 64-bit usize.
            let bytes = size * u32_at(code, pc + 2)? as usize;
            4 + bytes.div_ceil(2)
        }
    })
}

/// Decode a method's code units into instructions, every one and in order; a payload is an entry of its own (`Op::Payload`).
pub fn decode(code: &[u16]) -> Result<Vec<Insn>> {
    let mut out = vec![];
    let mut pc = 0usize;
    while pc < code.len() {
        let u = code[pc];
        let op8 = u & 0xFF;
        let aa = u >> 8;
        let a4 = (u >> 8) & 0xF;
        let b4 = u >> 12;
        // The second and third units, read only by the formats that have them.
        let w1 = || unit(code, pc + 1);
        let w2 = || unit(code, pc + 2);
        let (len, op): (usize, Op) = match op8 {
            0x00 => match aa {
                0x00 => (1, Op::Nop),
                0x01 => (payload_len(code, pc, PayloadKind::PackedSwitch)?, Op::Payload { kind: PayloadKind::PackedSwitch }),
                0x02 => (payload_len(code, pc, PayloadKind::SparseSwitch)?, Op::Payload { kind: PayloadKind::SparseSwitch }),
                0x03 => (payload_len(code, pc, PayloadKind::FillArrayData)?, Op::Payload { kind: PayloadKind::FillArrayData }),
                _ => return refuse(pc, format!("opcode G#00 (nop) with G#{aa:02X} in its high byte, neither nop nor a payload")),
            },
            // move, move-wide, move-object: 12x, 22x, 32x.
            0x01..=0x09 => {
                let width = [Width::Single, Width::Wide, Width::Object][usize::from((op8 - 1) / 3)];
                match (op8 - 1) % 3 {
                    0 => (1, Op::Move { dst: a4, src: b4, width }),
                    1 => (2, Op::Move { dst: aa, src: w1()?, width }),
                    _ => (3, Op::Move { dst: w1()?, src: w2()?, width }),
                }
            }
            0x0A => (1, Op::MoveResult { dst: aa, width: Width::Single }),
            0x0B => (1, Op::MoveResult { dst: aa, width: Width::Wide }),
            0x0C => (1, Op::MoveResult { dst: aa, width: Width::Object }),
            0x0D => (1, Op::MoveException { dst: aa }),
            0x0E => (1, Op::ReturnVoid),
            0x0F => (1, Op::Return { src: aa, width: Width::Single }),
            0x10 => (1, Op::Return { src: aa, width: Width::Wide }),
            0x11 => (1, Op::Return { src: aa, width: Width::Object }),
            // const/4: a 4-bit literal, sign-extended.
            0x12 => (1, Op::Const { dst: a4, value: i32::from((b4 as i16) << 12 >> 12) }),
            0x13 => (2, Op::Const { dst: aa, value: i32::from(w1()? as i16) }),
            0x14 => (3, Op::Const { dst: aa, value: u32_at(code, pc + 1)? as i32 }),
            0x15 => (2, Op::Const { dst: aa, value: (u32::from(w1()?) << 16) as i32 }),
            0x16 => (2, Op::ConstWide { dst: aa, value: i64::from(w1()? as i16) }),
            0x17 => (3, Op::ConstWide { dst: aa, value: i64::from(u32_at(code, pc + 1)? as i32) }),
            0x18 => {
                let lo = u64::from(u32_at(code, pc + 1)?);
                let hi = u64::from(u32_at(code, pc + 3)?);
                (5, Op::ConstWide { dst: aa, value: (lo | (hi << 32)) as i64 })
            }
            0x19 => (2, Op::ConstWide { dst: aa, value: (u64::from(w1()?) << 48) as i64 }),
            0x1A => (2, Op::ConstString { dst: aa, string: u32::from(w1()?) }),
            0x1B => (3, Op::ConstString { dst: aa, string: u32_at(code, pc + 1)? }),
            0x1C => (2, Op::ConstClass { dst: aa, ty: u32::from(w1()?) }),
            0x1D => (1, Op::MonitorEnter { reg: aa }),
            0x1E => (1, Op::MonitorExit { reg: aa }),
            0x1F => (2, Op::CheckCast { reg: aa, ty: u32::from(w1()?) }),
            0x20 => (2, Op::InstanceOf { dst: a4, obj: b4, ty: u32::from(w1()?) }),
            0x21 => (1, Op::ArrayLength { dst: a4, array: b4 }),
            0x22 => (2, Op::NewInstance { dst: aa, ty: u32::from(w1()?) }),
            0x23 => (2, Op::NewArray { dst: a4, size: b4, ty: u32::from(w1()?) }),
            0x24 => (3, Op::FilledNewArray { args: args35c(b4, a4, w2()?, pc)?, ty: u32::from(w1()?) }),
            0x25 => (3, Op::FilledNewArray { args: args3rc(aa, w2()?, pc)?, ty: u32::from(w1()?) }),
            0x26 => {
                let at = payload(code, pc, u32_at(code, pc + 1)? as i32, 0x0300, "fill-array-data")?;
                let width = unit(code, at + 1)?;
                let count = u32_at(code, at + 2)?;
                let n = usize::from(width) * count as usize;
                // WHY: the payload's size is its own claim; checked whole against the method before anything is allocated for it.
                if at + 4 + n.div_ceil(2) > code.len() {
                    return refuse(pc, format!("fill-array-data's payload of {count} elements of {width} bytes runs past the method's end"));
                }
                let mut data = Vec::with_capacity(n);
                for k in 0..n {
                    let w = unit(code, at + 4 + k / 2)?;
                    data.push(if k % 2 == 0 { w as u8 } else { (w >> 8) as u8 });
                }
                (3, Op::FillArrayData { array: aa, width, count, data })
            }
            0x27 => (1, Op::Throw { reg: aa }),
            0x28 => (1, Op::Goto { target: target(pc, i32::from(aa as u8 as i8))? }),
            0x29 => (2, Op::Goto { target: target(pc, i32::from(w1()? as i16))? }),
            0x2A => (3, Op::Goto { target: target(pc, u32_at(code, pc + 1)? as i32)? }),
            0x2B => {
                let at = payload(code, pc, u32_at(code, pc + 1)? as i32, 0x0100, "packed-switch")?;
                let size = usize::from(unit(code, at + 1)?);
                let first_key = u32_at(code, at + 2)? as i32;
                let mut targets = Vec::with_capacity(size);
                for k in 0..size {
                    targets.push(target(pc, u32_at(code, at + 4 + 2 * k)? as i32)?);
                }
                // WHY: the keys run first_key .. first_key + size - 1, which must stay an int; past i32 the table is malformed.
                if size > 0 && i64::from(first_key) + size as i64 - 1 > i64::from(i32::MAX) {
                    return refuse(pc, "packed-switch keys run past the int range");
                }
                (3, Op::PackedSwitch { reg: aa, first_key, targets })
            }
            0x2C => {
                let at = payload(code, pc, u32_at(code, pc + 1)? as i32, 0x0200, "sparse-switch")?;
                let size = usize::from(unit(code, at + 1)?);
                let mut keys = Vec::with_capacity(size);
                let mut targets = Vec::with_capacity(size);
                for k in 0..size {
                    keys.push(u32_at(code, at + 2 + 2 * k)? as i32);
                }
                for k in 0..size {
                    targets.push(target(pc, u32_at(code, at + 2 + 2 * size + 2 * k)? as i32)?);
                }
                if keys.windows(2).any(|w| w[0] >= w[1]) {
                    return refuse(pc, "sparse-switch keys not strictly ascending");
                }
                (3, Op::SparseSwitch { reg: aa, keys, targets })
            }
            0x2D..=0x31 => {
                let cmp = [Cmp::LFloat, Cmp::GFloat, Cmp::LDouble, Cmp::GDouble, Cmp::Long][usize::from(op8 - 0x2D)];
                let w = w1()?;
                (2, Op::Cmp { cmp, dst: aa, a: w & 0xFF, b: w >> 8 })
            }
            0x32..=0x37 => (2, Op::If { cond: CONDS[usize::from(op8 - 0x32)], a: a4, b: b4, target: target(pc, i32::from(w1()? as i16))? }),
            0x38..=0x3D => (2, Op::IfZ { cond: CONDS[usize::from(op8 - 0x38)], a: aa, target: target(pc, i32::from(w1()? as i16))? }),
            0x44..=0x51 => {
                let k = usize::from(op8 - 0x44);
                let w = w1()?;
                let (array, index) = (w & 0xFF, w >> 8);
                let kind = KINDS[k % 7];
                (2, if k < 7 { Op::ArrayGet { kind, dst: aa, array, index } } else { Op::ArrayPut { kind, src: aa, array, index } })
            }
            0x52..=0x5F => {
                let k = usize::from(op8 - 0x52);
                let field = u32::from(w1()?);
                let kind = KINDS[k % 7];
                (2, if k < 7 { Op::InstanceGet { kind, dst: a4, obj: b4, field } } else { Op::InstancePut { kind, src: a4, obj: b4, field } })
            }
            0x60..=0x6D => {
                let k = usize::from(op8 - 0x60);
                let field = u32::from(w1()?);
                let kind = KINDS[k % 7];
                (2, if k < 7 { Op::StaticGet { kind, dst: aa, field } } else { Op::StaticPut { kind, src: aa, field } })
            }
            0x6E..=0x72 => (3, Op::Invoke { kind: INVOKES[usize::from(op8 - 0x6E)], method: u32::from(w1()?), args: args35c(b4, a4, w2()?, pc)? }),
            0x74..=0x78 => (3, Op::Invoke { kind: INVOKES[usize::from(op8 - 0x74)], method: u32::from(w1()?), args: args3rc(aa, w2()?, pc)? }),
            0x7B..=0x8F => (1, Op::Unary { op: UNOPS[usize::from(op8 - 0x7B)], dst: a4, src: b4 }),
            0x90..=0xAF => {
                let (op, num) = binop(op8 - 0x90);
                let w = w1()?;
                (2, Op::Binary { op, num, dst: aa, a: w & 0xFF, b: w >> 8 })
            }
            0xB0..=0xCF => {
                let (op, num) = binop(op8 - 0xB0);
                (1, Op::Binary { op, num, dst: a4, a: a4, b: b4 })
            }
            0xD0..=0xD7 => {
                let op = [BinOp::Add, BinOp::RSub, BinOp::Mul, BinOp::Div, BinOp::Rem, BinOp::And, BinOp::Or, BinOp::Xor][usize::from(op8 - 0xD0)];
                (2, Op::BinaryLit { op, dst: a4, a: b4, lit: i32::from(w1()? as i16) })
            }
            0xD8..=0xE2 => {
                let op = [BinOp::Add, BinOp::RSub, BinOp::Mul, BinOp::Div, BinOp::Rem, BinOp::And, BinOp::Or, BinOp::Xor, BinOp::Shl, BinOp::Shr, BinOp::Ushr][usize::from(op8 - 0xD8)];
                let w = w1()?;
                (2, Op::BinaryLit { op, dst: aa, a: w & 0xFF, lit: i32::from((w >> 8) as u8 as i8) })
            }
            0xFA..=0xFF => {
                let what = ["invoke-polymorphic", "invoke-polymorphic/range", "invoke-custom", "invoke-custom/range", "const-method-handle", "const-method-type"][usize::from(op8 - 0xFA)];
                return refuse(pc, format!("opcode G#{op8:02X} ({what}): method handles and call sites are not decoded in this stage"));
            }
            _ => return refuse(pc, format!("opcode G#{op8:02X} is unused in DEX 035 thru 039")),
        };
        out.push(Insn { at: pc as u32, len: len as u32, op });
        pc += len;
        if pc > code.len() {
            return refuse(pc - len, format!("an instruction of {len} code units runs past the method's end ({} code units)", code.len()));
        }
    }
    // Every branch must land on the first unit of an instruction, and never on a payload.
    for i in &out {
        for t in i.op.targets() {
            match out.binary_search_by_key(&t, |x| x.at) {
                Ok(k) if !matches!(out[k].op, Op::Payload { .. }) => {}
                _ => return refuse(i.at as usize, format!("a branch to code unit {t}, where no instruction starts")),
            }
        }
    }
    Ok(out)
}

/// The arithmetic opcodes' order: int, long, float, double, each in INT_OPS's or FLOAT_OPS's order.
fn binop(k: u16) -> (BinOp, Num) {
    let k = usize::from(k);
    match k {
        0..11 => (INT_OPS[k], Num::Int),
        11..22 => (INT_OPS[k - 11], Num::Long),
        22..27 => (FLOAT_OPS[k - 22], Num::Float),
        _ => (FLOAT_OPS[k - 27], Num::Double),
    }
}

/// Format 35c's argument registers: `count` of C, D, E, F, G (G from the first unit's bits 8 to 11).
fn args35c(count: u16, g: u16, w: u16, pc: usize) -> Result<Vec<u16>> {
    // WHY: the count is the instruction's claim; the format holds five registers, and a larger count is a malformed DEX.
    if count > 5 {
        return refuse(pc, format!("format 35c with {count} arguments (at most 5)"));
    }
    let regs = [w & 0xF, (w >> 4) & 0xF, (w >> 8) & 0xF, w >> 12, g];
    Ok(regs[..usize::from(count)].to_vec())
}

/// Format 3rc's argument registers: `count` from `first` up; a run past register 65535 is refused (WHY: the run is the instruction's claim, and a wrap would name registers it never meant).
fn args3rc(count: u16, first: u16, pc: usize) -> Result<Vec<u16>> {
    if u32::from(first) + u32::from(count) > 1 << 16 {
        return refuse(pc, format!("a /range of {count} registers from v{first} runs past v65535"));
    }
    Ok((0..count).map(|k| first + k).collect())
}
