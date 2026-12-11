//! A recorded kernel as typed VSF, and back (GPU-KISTS.md, Decided, 2026-12-08: "the kernel's form in a capsule is typed VSF").
//!
//! [`to_vsf`] is the developer's side: a [`Recording`] to a complete VSF document.
//! [`from_vsf`] is the device's side: it treats the bytes as hostile, checks the document and every operation in it, and only then yields a [`Recording`] for the back end ([`Recording::try_compile`]).
//! No text is parsed and nothing here panics on any input.
//!
//! # The form
//! One document a kernel, its provenance hash the kernel's identity, and one section in it, `kernel`.
//! The section's own fields are the uniform layout, the workgroup and its storage.
//! Nested in it, in the program's order, are a `binding` section for each of the caller's uniform slots the kernel uses (its uses as flags) and a section for every operation, named for what it does (`fadd`, `load16`, `loop_break`), its operands named fields.
//! A nested section has no table-of-contents entry: its bytes lie inside `kernel`'s, under the document's hash.
//! The order of the nested sections is the program's order (the format defines the order of a section's fields and of a field's values), and that is all the order says: which operation runs after which.
//! What a value is called is not told by position: an operation's `at` is its name, each greater than the one before, and an operand names the `at` of the value it reads.
//! So a form whose sections were moved, dropped or gathered by kind is refused by its `at`s and never read as another program.
//! The form's own nesting is one level; a section nested any deeper is refused.
//! A pair of f16 (a constant's or a param's two halves) is two `f4`, each half's own bits.
//! The recorder's handles are bare words; the form's values are typed (`f32`, `f16x2` a pair of f16 in one register, `f16` a lone narrowed half, `u32` which the signed operations read as i32, `mask`), and a change of type is a section too (`as_f32` and the rest: no instruction, the same bits).
//!
//! # What the validator checks
//! See [`from_vsf`]; what it leaves to the GPU's own walls is there too.

use super::{Loop, Op, Rec, Recording, SHARED};
use crate::Cond;
use alloc::vec::Vec;
use vsf::container::skip::{section_open, skip_field, ValueKind};
use vsf::schema::{SectionBuilder, SectionSchema, TypeConstraint};
use vsf::{VsfField, VsfSection, VsfType, F16};

#[cfg(feature = "form-check")]
extern crate std;

/// A value's type in the form.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Ty {
    F32,
    /// Two f16 in one register (v2f16).
    F16x2,
    /// One f16 in a register's low half, its high half never written (`hnarrow`): read only by `hbroadcast` of the low half.
    F16,
    /// 32 bits; the signed operations read them as i32.
    U32,
    /// All ones or zero in the recorder's own code; any bits a `as_mask` makes one.
    Mask,
}

/// Why a form is refused, or a recording cannot be written as one.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Why {
    /// Not a VSF document whose provenance holds.
    Document,
    /// A table-of-contents entry that is no section of this document's bytes.
    Entry,
    /// A section the form does not have: a second section of the document, or a field or a nested section of `kernel` of no kind.
    Kind,
    /// The bytes are not the schema's: a field a nested section does not have, a value of another type, a section nested deeper than the form goes, an operation's field that holds no section.
    Section,
    /// This field is missing, repeated, of the wrong VSF type or out of its range.
    Field(&'static str),
    /// The document has no section, its first is not `kernel`, `kernel` comes again, or one of `kernel`'s own fields comes after a section nested in it.
    Header,
    /// An `at` not greater than the one before.
    Order,
    /// An operand names an `at` not before its reader's.
    Forward,
    /// An operand names an `at` that made no value.
    Undefined,
    /// An operand of another type than the operation reads.
    Type { want: Ty, got: Ty },
    /// A value read where some invocation that gets there never made it (out of its block, or a loop's tail after the loop).
    Scope,
    /// A uniform slot not declared by a `binding`, or used as its binding does not say.
    Binding,
    /// The workgroup's storage used with none declared.
    Shared,
    /// A param whose index is not the count of params before it.
    Param,
    /// A loop or a block out of shape: what is wrong.
    Structure(&'static str),
    /// A barrier some invocations would never reach (in a block or a loop).
    Barrier,
    /// A recording holds what the form does not carry (the developer's side only).
    Unwritable,
}

/// A refusal: why, and which of `kernel`'s nested sections (the bindings and the operations counted together in their order, from 0).
/// A refusal of the document or of `kernel`'s own fields says 0.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Refusal {
    pub why: Why,
    pub section: usize,
}

impl core::fmt::Display for Refusal {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "section A#{}: ", self.section)?;
        match self.why {
            Why::Document => write!(f, "not a VSF document whose provenance holds"),
            Why::Entry => write!(f, "a table-of-contents entry that is no section of these bytes"),
            Why::Kind => write!(f, "a section the kernel form does not have"),
            Why::Section => write!(f, "a section that is not its schema's"),
            Why::Field(n) => write!(f, "field `{n}` missing, repeated, of the wrong type or out of range"),
            Why::Header => write!(f, "the document's one section must be `kernel`, its own fields before what is nested in it"),
            Why::Order => write!(f, "an `at` not greater than the one before"),
            Why::Forward => write!(f, "an operand not made before its reader"),
            Why::Undefined => write!(f, "an operand that names no value"),
            Why::Type { want, got } => write!(f, "an operand of type {got:?} where {want:?} is read"),
            Why::Scope => write!(f, "a value read where not every invocation made it"),
            Why::Binding => write!(f, "a uniform slot not declared, or not for this use"),
            Why::Shared => write!(f, "workgroup storage used with none declared"),
            Why::Param => write!(f, "a param out of its order"),
            Why::Structure(s) => write!(f, "{s}"),
            Why::Barrier => write!(f, "a barrier not every invocation reaches"),
            Why::Unwritable => write!(f, "the recording holds what the form does not carry"),
        }
    }
}

/// What a field holds.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Fd {
    /// The section's place in the program.
    At,
    /// The `at` of a value.
    Ref,
    Uint,
    /// A uint that may be absent.
    OptUint,
    Int,
    F32,
    /// One f16, as its bits (`f4`).
    Half,
    Bool,
    /// Present with no value, or absent.
    Flag,
}

/// The kinds of nested section.
#[derive(Clone, Copy, PartialEq, Eq)]
enum K {
    Binding,
    ConstF32,
    ConstU32,
    ConstMask,
    ConstH,
    ParamF32,
    ParamU32,
    ParamH,
    Uniform,
    As(Ty),
    Select,
    /// and, or, xor: 0, 1, 2.
    Logic(u8),
    Frexpe,
    HBroadcast,
    HWiden,
    /// The load's size as the recorder holds it: 3 for 32 bits, 1 for 16, 0 for 8.
    Load(u8),
    Store,
    AtomicAdd,
    Barrier,
    BlockBegin,
    BlockEnd,
    Phi,
    LoopHead,
    LoopExit,
    LoopBreak,
    LoopUpdate,
    LoopEnd,
    /// An entry of [`SIMPLE`].
    Simple(usize),
}

const AT: (&str, Fd) = ("at", Fd::At);

/// `kernel`'s own fields.
const HEAD: &[(&str, Fd)] = &[("caller_slots", Fd::Uint), ("uniform_slots", Fd::Uint), ("workgroup_log2", Fd::Uint), ("shared_bytes", Fd::Uint), ("exact", Fd::Flag)];

/// The nested sections with fields of their own.
static HAND: &[(&str, K, &[(&str, Fd)])] = &[
    ("binding", K::Binding, &[("slot", Fd::Uint), ("load", Fd::Flag), ("store", Fd::Flag), ("atomic", Fd::Flag), ("value", Fd::Flag)]),
    ("const_f32", K::ConstF32, &[AT, ("value", Fd::F32)]),
    ("const_u32", K::ConstU32, &[AT, ("value", Fd::Uint)]),
    ("const_mask", K::ConstMask, &[AT, ("value", Fd::Bool)]),
    ("const_f16x2", K::ConstH, &[AT, ("lo", Fd::Half), ("hi", Fd::Half)]),
    ("param_f32", K::ParamF32, &[AT, ("index", Fd::Uint), ("value", Fd::F32)]),
    ("param_u32", K::ParamU32, &[AT, ("index", Fd::Uint), ("value", Fd::Uint)]),
    ("param_f16x2", K::ParamH, &[AT, ("index", Fd::Uint), ("lo", Fd::Half), ("hi", Fd::Half)]),
    ("uniform", K::Uniform, &[AT, ("binding", Fd::Uint), ("high", Fd::Flag)]),
    ("as_f32", K::As(Ty::F32), &[AT, ("of", Fd::Ref)]),
    ("as_f16x2", K::As(Ty::F16x2), &[AT, ("of", Fd::Ref)]),
    ("as_u32", K::As(Ty::U32), &[AT, ("of", Fd::Ref)]),
    ("as_mask", K::As(Ty::Mask), &[AT, ("of", Fd::Ref)]),
    ("select", K::Select, &[AT, ("mask", Fd::Ref), ("a", Fd::Ref), ("b", Fd::Ref)]),
    ("and", K::Logic(0), &[AT, ("a", Fd::Ref), ("b", Fd::Ref)]),
    ("or", K::Logic(1), &[AT, ("a", Fd::Ref), ("b", Fd::Ref)]),
    ("xor", K::Logic(2), &[AT, ("a", Fd::Ref), ("b", Fd::Ref)]),
    ("frexpe", K::Frexpe, &[AT, ("a", Fd::Ref), ("sqrt", Fd::Flag), ("log", Fd::Flag)]),
    ("hbroadcast", K::HBroadcast, &[AT, ("of", Fd::Ref), ("high", Fd::Flag)]),
    ("hwiden", K::HWiden, &[AT, ("of", Fd::Ref), ("high", Fd::Flag)]),
    ("load32", K::Load(3), &[AT, ("binding", Fd::OptUint), ("shared", Fd::Flag), ("shift", Fd::Uint), ("offset", Fd::Int), ("index", Fd::Ref)]),
    ("load16", K::Load(1), &[AT, ("binding", Fd::OptUint), ("shared", Fd::Flag), ("shift", Fd::Uint), ("offset", Fd::Int), ("index", Fd::Ref)]),
    ("load8", K::Load(0), &[AT, ("binding", Fd::OptUint), ("shared", Fd::Flag), ("shift", Fd::Uint), ("offset", Fd::Int), ("index", Fd::Ref)]),
    ("store", K::Store, &[AT, ("binding", Fd::OptUint), ("shared", Fd::Flag), ("shift", Fd::Uint), ("offset", Fd::Int), ("index", Fd::Ref), ("value", Fd::Ref)]),
    ("atomic_add", K::AtomicAdd, &[AT, ("binding", Fd::Uint), ("shift", Fd::Uint), ("offset", Fd::Uint), ("index", Fd::Ref), ("value", Fd::Ref)]),
    ("barrier", K::Barrier, &[AT]),
    ("block_begin", K::BlockBegin, &[AT, ("mask", Fd::Ref)]),
    ("block_end", K::BlockEnd, &[AT]),
    ("phi", K::Phi, &[AT, ("init", Fd::Ref)]),
    ("loop_head", K::LoopHead, &[AT]),
    ("loop_exit", K::LoopExit, &[AT, ("phi", Fd::Ref), ("value", Fd::Ref)]),
    ("loop_break", K::LoopBreak, &[AT, ("running", Fd::Ref)]),
    ("loop_update", K::LoopUpdate, &[AT, ("phi", Fd::Ref), ("value", Fd::Ref)]),
    ("loop_end", K::LoopEnd, &[AT, ("again", Fd::Ref)]),
];

/// An operation whose operands and result have one type each: its name, its operands in the recorder's order, its result, the recorder's node.
struct Simple {
    name: &'static str,
    args: &'static [(&'static str, Ty)],
    out: Ty,
    make: fn([u32; 3]) -> Op,
}

const fn simple(name: &'static str, args: &'static [(&'static str, Ty)], out: Ty, make: fn([u32; 3]) -> Op) -> Simple {
    Simple { name, args, out, make }
}

const FF: &[(&str, Ty)] = &[("a", Ty::F32), ("b", Ty::F32)];
const FFF: &[(&str, Ty)] = &[("a", Ty::F32), ("b", Ty::F32), ("c", Ty::F32)];
const F1: &[(&str, Ty)] = &[("a", Ty::F32)];
const UU: &[(&str, Ty)] = &[("a", Ty::U32), ("b", Ty::U32)];
const U1: &[(&str, Ty)] = &[("a", Ty::U32)];
const HH: &[(&str, Ty)] = &[("a", Ty::F16x2), ("b", Ty::F16x2)];
const HHH: &[(&str, Ty)] = &[("a", Ty::F16x2), ("b", Ty::F16x2), ("c", Ty::F16x2)];
const H1: &[(&str, Ty)] = &[("a", Ty::F16x2)];

static SIMPLE: &[Simple] = &[
    simple("gid", &[], Ty::U32, |_| Op::Gid),
    simple("fadd", FF, Ty::F32, |s| Op::FAdd(s[0], s[1])),
    simple("fmul", FF, Ty::F32, |s| Op::FMul(s[0], s[1])),
    simple("ffma", FFF, Ty::F32, |s| Op::FFma(s[0], s[1], s[2])),
    simple("fneg", F1, Ty::F32, |s| Op::FNeg(s[0])),
    simple("fmin", FF, Ty::F32, |s| Op::FMin(s[0], s[1])),
    simple("fmax", FF, Ty::F32, |s| Op::FMax(s[0], s[1])),
    simple("frcp", F1, Ty::F32, |s| Op::FRcp(s[0])),
    simple("frsq", F1, Ty::F32, |s| Op::FRsq(s[0])),
    simple("ffloor", F1, Ty::F32, |s| Op::FFloor(s[0])),
    simple("feq", FF, Ty::Mask, |s| Op::FCmp(Cond::Eq, s[0], s[1])),
    simple("fne", FF, Ty::Mask, |s| Op::FCmp(Cond::Ne, s[0], s[1])),
    simple("fgt", FF, Ty::Mask, |s| Op::FCmp(Cond::Gt, s[0], s[1])),
    simple("fge", FF, Ty::Mask, |s| Op::FCmp(Cond::Ge, s[0], s[1])),
    simple("flt", FF, Ty::Mask, |s| Op::FCmp(Cond::Lt, s[0], s[1])),
    simple("fle", FF, Ty::Mask, |s| Op::FCmp(Cond::Le, s[0], s[1])),
    simple("imul", UU, Ty::U32, |s| Op::IMul(s[0], s[1])),
    simple("iadd", UU, Ty::U32, |s| Op::IAdd(s[0], s[1])),
    simple("isub", UU, Ty::U32, |s| Op::ISub(s[0], s[1])),
    simple("shl", &[("a", Ty::U32), ("by", Ty::U32)], Ty::U32, |s| Op::Shl(s[0], s[1])),
    simple("shr", &[("a", Ty::U32), ("by", Ty::U32)], Ty::U32, |s| Op::Shr(s[0], s[1])),
    simple("ueq", UU, Ty::Mask, |s| Op::ICmp(Cond::Eq, s[0], s[1])),
    simple("une", UU, Ty::Mask, |s| Op::ICmp(Cond::Ne, s[0], s[1])),
    simple("ugt", UU, Ty::Mask, |s| Op::ICmp(Cond::Gt, s[0], s[1])),
    simple("uge", UU, Ty::Mask, |s| Op::ICmp(Cond::Ge, s[0], s[1])),
    simple("ult", UU, Ty::Mask, |s| Op::ICmp(Cond::Lt, s[0], s[1])),
    simple("ule", UU, Ty::Mask, |s| Op::ICmp(Cond::Le, s[0], s[1])),
    simple("f32_to_u32", F1, Ty::U32, |s| Op::F2U(s[0])),
    simple("f32_to_i32", F1, Ty::U32, |s| Op::F2I(s[0])),
    simple("u32_to_f32", U1, Ty::F32, |s| Op::U2F(s[0])),
    simple("i32_to_f32", U1, Ty::F32, |s| Op::S2F(s[0])),
    simple("flogd", F1, Ty::F32, |s| Op::FLogd(s[0])),
    simple("fadd_lscale", FF, Ty::F32, |s| Op::FAddLscale(s[0], s[1])),
    simple("fexp", &[("fixed", Ty::U32), ("x", Ty::F32)], Ty::F32, |s| Op::FExp(s[0], s[1])),
    simple("hadd", HH, Ty::F16x2, |s| Op::HAdd(s[0], s[1])),
    simple("hmul", HH, Ty::F16x2, |s| Op::HMul(s[0], s[1])),
    simple("hfma", HHH, Ty::F16x2, |s| Op::HFma(s[0], s[1], s[2])),
    simple("hmin", HH, Ty::F16x2, |s| Op::HMin(s[0], s[1])),
    simple("hmax", HH, Ty::F16x2, |s| Op::HMax(s[0], s[1])),
    simple("hneg", H1, Ty::F16x2, |s| Op::HNeg(s[0])),
    simple("hpack", &[("lo", Ty::F32), ("hi", Ty::F32)], Ty::F16x2, |s| Op::HPack(s[0], s[1])),
    simple("hnarrow", F1, Ty::F16, |s| Op::HNarrow(s[0])),
];

/// The kind whose schema is entry `i` of [`kinds`]: the two tables in the same order, so `i` is in one of them.
fn kind_at(i: usize) -> K {
    if i < HAND.len() {
        HAND[i].1
    } else {
        K::Simple(i - HAND.len())
    }
}

/// Every nested kind's schema, in the tables' order (A#76 names): [`HAND`], then [`SIMPLE`].
fn kinds() -> Vec<SectionSchema> {
    let mut all: Vec<SectionSchema> = HAND.iter().map(|h| schema(h.0, h.2)).collect();
    for e in SIMPLE {
        let mut fields = alloc::vec![AT];
        fields.extend(e.args.iter().map(|a| (a.0, Fd::Ref)));
        all.push(schema(e.name, &fields));
    }
    all
}

/// `kernel`'s schema: its own fields, and every kind it nests, each with its own schema.
fn kernel_schema(kinds: &[SectionSchema]) -> SectionSchema {
    kinds.iter().fold(schema("kernel", HEAD), |s, k| s.nested(k.clone()))
}

fn schema(name: &str, fields: &[(&'static str, Fd)]) -> SectionSchema {
    let mut s = SectionSchema::new(name);
    for &(f, d) in fields {
        let c = match d {
            Fd::At | Fd::Ref | Fd::Uint | Fd::OptUint | Fd::Bool => TypeConstraint::AnyUnsigned,
            Fd::Int => TypeConstraint::AnyInteger,
            Fd::F32 | Fd::Half => TypeConstraint::AnyFloat,
            Fd::Flag => TypeConstraint::Any,
        };
        s = s.field(f, c);
    }
    s
}

/// The [`SIMPLE`] entry that makes `op`, and its sources in order.
fn simple_of(op: &Op) -> Option<(usize, [u32; 3])> {
    let (mut s, mut n) = ([0u32; 3], 0);
    op.sources(|x| {
        s[n] = x;
        n += 1;
    });
    SIMPLE.iter().position(|e| e.args.len() == n && (e.make)(s) == *op).map(|i| (i, s))
}

// ---------------------------------------------------------------------------
// The developer's side
// ---------------------------------------------------------------------------

/// A field's value on its way into a section.
enum V {
    U(u64),
    I(i64),
    F(f32),
    /// One f16, as its bits.
    H(u16),
    B(bool),
    /// A flag: present when true.
    Flag(bool),
}

/// A section's fields set from `vals`, each checked by the section's schema as it goes in.
fn fill(mut b: SectionBuilder, vals: &[(&'static str, V)]) -> Option<SectionBuilder> {
    for (f, v) in vals {
        b = match *v {
            V::U(x) => b.set(f, VsfType::u(x as usize, false)),
            V::I(x) => b.set(f, VsfType::i(x as isize)),
            V::F(x) => b.set(f, VsfType::f5(x)),
            V::H(x) => b.set(f, VsfType::f4(F16::from_bits(x))),
            V::B(x) => b.set(f, VsfType::u0(x)),
            V::Flag(true) => b.set_empty(f),
            V::Flag(false) => Ok(b),
        }
        .ok()?;
    }
    Some(b)
}

struct Writer {
    /// Every nested kind's schema.
    kinds: Vec<SectionSchema>,
    /// `kernel`, as far as it is written; `None` only after a refusal.
    kernel: Option<SectionBuilder>,
    at: u64,
    sections: usize,
}

impl Writer {
    /// One section nested in `kernel`, by its schema; its `at` if it has one (a binding has none).
    fn put(&mut self, name: &'static str, vals: &[(&'static str, V)]) -> Result<u64, Refusal> {
        let no = Refusal { why: Why::Unwritable, section: self.sections };
        let mut b = self.kinds.iter().find(|k| k.name == name).ok_or(no)?.build();
        let at = self.at;
        if name != "binding" {
            b = b.set("at", VsfType::u(at as usize, false)).map_err(|_| no)?;
            self.at += 1;
        }
        let b = fill(b, vals).ok_or(no)?;
        self.kernel = Some(self.kernel.take().ok_or(no)?.add_nested(b).map_err(|_| no)?);
        self.sections += 1;
        Ok(at)
    }
}

/// The recorder's nodes carry no types: each value's, from the operations that make and read it.
/// A constant or a param takes the type of the first operation that reads it as one type; what nothing settles is `u32`.
fn infer(rec: &Rec) -> Vec<Ty> {
    let n = rec.nodes.len();
    let is_imm = |i: u32| matches!(rec.nodes[i as usize], Op::Const(_) | Op::Param(_));
    let mut ty: Vec<Option<Ty>> = rec
        .nodes
        .iter()
        .map(|op| match *op {
            Op::Gid | Op::Uniform(..) | Op::FrexpE(..) | Op::Load { .. } => Some(Ty::U32),
            Op::HBroadcast(..) => Some(Ty::F16x2),
            Op::HWiden(..) | Op::Sample { .. } | Op::Sample4 { .. } | Op::Chan { .. } => Some(Ty::F32),
            _ => simple_of(op).map(|(i, _)| SIMPLE[i].out),
        })
        .collect();
    // An untyped constant or param offered a type: taken if its bits can be said in it.
    let offer = |ty: &mut Vec<Option<Ty>>, src: u32, want: Ty| -> bool {
        if ty[src as usize].is_some() || !is_imm(src) {
            return false;
        }
        let ok = match (rec.nodes[src as usize], want) {
            // Any 32 bits are an f32, a u32, or two f16 (an `f4` carries a half's bits whole).
            (_, Ty::F32 | Ty::U32 | Ty::F16x2) => true,
            (Op::Const(b), Ty::Mask) => b == 0 || b == u32::MAX,
            _ => false,
        };
        if ok {
            ty[src as usize] = Some(want);
        }
        ok
    };
    loop {
        let mut changed = false;
        for i in 0..n {
            let op = rec.nodes[i];
            match op {
                Op::Sel(m, a, b) => {
                    changed |= offer(&mut ty, m, Ty::Mask);
                    let t = ty[i].or(ty[a as usize]).or(ty[b as usize]);
                    if let Some(t) = t {
                        changed |= ty[i].is_none();
                        ty[i] = Some(t);
                        changed |= offer(&mut ty, a, t) | offer(&mut ty, b, t);
                    }
                }
                Op::And(a, b) | Op::Or(a, b) | Op::Xor(a, b) => match (ty[a as usize], ty[b as usize]) {
                    (Some(x), Some(y)) => {
                        changed |= ty[i].is_none();
                        ty[i] = Some(if x == Ty::Mask && y == Ty::Mask { Ty::Mask } else { Ty::U32 });
                    }
                    (Some(x), None) => changed |= offer(&mut ty, b, if x == Ty::Mask { Ty::Mask } else { Ty::U32 }) || offer(&mut ty, b, Ty::U32),
                    (None, Some(y)) => changed |= offer(&mut ty, a, if y == Ty::Mask { Ty::Mask } else { Ty::U32 }) || offer(&mut ty, a, Ty::U32),
                    (None, None) => {}
                },
                Op::Phi(init) => {
                    if ty[i].is_none() && ty[init as usize].is_some() {
                        ty[i] = ty[init as usize];
                        changed = true;
                    }
                }
                Op::BlockBegin(m) | Op::LoopBreak(m) | Op::LoopEnd(m) => changed |= offer(&mut ty, m, Ty::Mask),
                Op::FrexpE(a, ..) => changed |= offer(&mut ty, a, Ty::F32),
                Op::HWiden(a, _) | Op::HBroadcast(a, _) => changed |= offer(&mut ty, a, Ty::F16x2),
                Op::Load { index, .. } => changed |= offer(&mut ty, index, Ty::U32),
                Op::Sample { s, t, .. } => changed |= offer(&mut ty, s, Ty::F32) | offer(&mut ty, t, Ty::F32),
                Op::Store { index, value, atom, .. } => {
                    changed |= offer(&mut ty, index, Ty::U32);
                    if atom {
                        changed |= offer(&mut ty, value, Ty::U32);
                    }
                }
                _ => {
                    if let Some((e, s)) = simple_of(&op) {
                        for (k, a) in SIMPLE[e].args.iter().enumerate() {
                            changed |= offer(&mut ty, s[k], a.1);
                        }
                    }
                }
            }
        }
        for l in &rec.loops {
            for &(phi, v) in l.carried.iter().chain(&l.exits) {
                if let Some(t) = ty[phi as usize] {
                    changed |= offer(&mut ty, v, t);
                }
            }
        }
        if changed {
            continue;
        }
        // Nothing more follows from what is known: what is still untyped and reads nothing is u32, and the rest follows from that on the next pass.
        let mut settled = false;
        for i in 0..n {
            if ty[i].is_none() && is_imm(i as u32) {
                ty[i] = Some(Ty::U32);
                settled = true;
            }
        }
        if !settled {
            break;
        }
    }
    // A node with no value has no type; u32 stands there and is never read.
    ty.into_iter().map(|t| t.unwrap_or(Ty::U32)).collect()
}

/// The kernel as a complete VSF document, stamped `made` (Eagle time, in oscillations).
/// Errs only for a recording that holds what the form does not carry (a compare the recorder never makes, a uniform slot past the caller's used as an address, a texture sample: a form is a stowed kist's kernel, and a kist has no sampler).
pub fn to_vsf(recording: &Recording, made: i64) -> Result<Vec<u8>, Refusal> {
    let rec = &recording.rec;
    let ty = infer(rec);
    let kinds = kinds();
    let head = [("caller_slots", V::U(rec.reserved as u64)), ("uniform_slots", V::U(rec.slots as u64)), ("workgroup_log2", V::U(rec.wg_log2 as u64)), ("shared_bytes", V::U(rec.wls as u64)), ("exact", V::Flag(rec.exact))];
    let kernel = fill(kernel_schema(&kinds).build(), &head).ok_or(Refusal { why: Why::Unwritable, section: 0 })?;
    let mut w = Writer { kinds, kernel: Some(kernel), at: 0, sections: 0 };
    // Each of the caller's slots the kernel uses, and how: bit 0 a load, 1 a store, 2 an atomic, 3 read as a value.
    let mut uses = alloc::vec![0u8; rec.reserved as usize];
    for op in &rec.nodes {
        let (slot, bit) = match *op {
            Op::Load { slot, .. } => (slot, LOAD),
            Op::Store { slot, atom, .. } => (slot, if atom { ATOMIC } else { STORE }),
            Op::Uniform(slot, _) => (slot, VALUE),
            _ => continue,
        };
        if slot == SHARED && bit != VALUE && bit != ATOMIC {
            continue;
        }
        // A slot past the caller's holds the kernel's own constants: an address read from one is not a binding the form can declare.
        if slot >= rec.reserved {
            return Err(Refusal { why: Why::Unwritable, section: w.sections });
        }
        uses[slot as usize] |= bit;
    }
    for (slot, &u) in uses.iter().enumerate() {
        if u != 0 {
            w.put("binding", &[("slot", V::U(slot as u64)), ("load", V::Flag(u & LOAD != 0)), ("store", V::Flag(u & STORE != 0)), ("atomic", V::Flag(u & ATOMIC != 0)), ("value", V::Flag(u & VALUE != 0))])?;
        }
    }
    // Each node's `at` in the form.
    let mut at = alloc::vec![0u64; rec.nodes.len()];
    let mut loop_no = 0usize;
    for (i, op) in rec.nodes.iter().enumerate() {
        // `src` as a value of type `want`: itself, or thru a change of type written just before its reader.
        let read = |w: &mut Writer, src: u32, want: Ty| -> Result<u64, Refusal> {
            let have = ty[src as usize];
            if have == want {
                return Ok(at[src as usize]);
            }
            let name = match want {
                Ty::F32 => "as_f32",
                Ty::F16x2 => "as_f16x2",
                Ty::U32 => "as_u32",
                Ty::Mask => "as_mask",
                Ty::F16 => return Err(Refusal { why: Why::Unwritable, section: w.sections }),
            };
            w.put(name, &[("of", V::U(at[src as usize]))])
        };
        let t = ty[i];
        let place = |slot: u8| if slot == SHARED { ("shared", V::Flag(true)) } else { ("binding", V::U(slot as u64)) };
        let lanes = |bits: u32| (V::H(bits as u16), V::H((bits >> 16) as u16));
        at[i] = match *op {
            Op::Const(bits) => match t {
                Ty::F32 => w.put("const_f32", &[("value", V::F(f32::from_bits(bits)))])?,
                Ty::Mask => w.put("const_mask", &[("value", V::B(bits != 0))])?,
                Ty::F16x2 => {
                    let (lo, hi) = lanes(bits);
                    w.put("const_f16x2", &[("lo", lo), ("hi", hi)])?
                }
                _ => w.put("const_u32", &[("value", V::U(bits as u64))])?,
            },
            Op::Param(p) => {
                let bits = rec.params[p as usize];
                match t {
                    Ty::F32 => w.put("param_f32", &[("index", V::U(p as u64)), ("value", V::F(f32::from_bits(bits)))])?,
                    Ty::F16x2 => {
                        let (lo, hi) = lanes(bits);
                        w.put("param_f16x2", &[("index", V::U(p as u64)), ("lo", lo), ("hi", hi)])?
                    }
                    _ => w.put("param_u32", &[("index", V::U(p as u64)), ("value", V::U(bits as u64))])?,
                }
            }
            Op::Uniform(slot, word) => w.put("uniform", &[("binding", V::U(slot as u64)), ("high", V::Flag(word != 0))])?,
            Op::Sel(m, a, b) => {
                let (m, a, b) = (read(&mut w, m, Ty::Mask)?, read(&mut w, a, t)?, read(&mut w, b, t)?);
                w.put("select", &[("mask", V::U(m)), ("a", V::U(a)), ("b", V::U(b))])?
            }
            Op::And(a, b) | Op::Or(a, b) | Op::Xor(a, b) => {
                let (a, b) = (read(&mut w, a, t)?, read(&mut w, b, t)?);
                let name = match op {
                    Op::And(..) => "and",
                    Op::Or(..) => "or",
                    _ => "xor",
                };
                w.put(name, &[("a", V::U(a)), ("b", V::U(b))])?
            }
            Op::FrexpE(a, sqrt, log) => {
                let a = read(&mut w, a, Ty::F32)?;
                w.put("frexpe", &[("a", V::U(a)), ("sqrt", V::Flag(sqrt)), ("log", V::Flag(log))])?
            }
            Op::HBroadcast(a, high) => {
                // A lone narrowed half is read as it is; anything else as a pair.
                let a = if ty[a as usize] == Ty::F16 { at[a as usize] } else { read(&mut w, a, Ty::F16x2)? };
                w.put("hbroadcast", &[("of", V::U(a)), ("high", V::Flag(high))])?
            }
            Op::HWiden(a, high) => {
                let a = read(&mut w, a, Ty::F16x2)?;
                w.put("hwiden", &[("of", V::U(a)), ("high", V::Flag(high))])?
            }
            Op::Load { slot, shift, offset, index, size } => {
                let index = read(&mut w, index, Ty::U32)?;
                let name = match size {
                    0 => "load8",
                    1 => "load16",
                    _ => "load32",
                };
                w.put(name, &[place(slot), ("shift", V::U(shift as u64)), ("offset", V::I(offset as i64)), ("index", V::U(index))])?
            }
            Op::Store { slot, shift, offset, index, value, atom } => {
                let index = read(&mut w, index, Ty::U32)?;
                if atom {
                    let value = read(&mut w, value, Ty::U32)?;
                    w.put("atomic_add", &[("binding", V::U(slot as u64)), ("shift", V::U(shift as u64)), ("offset", V::U(offset as u8 as u64)), ("index", V::U(index)), ("value", V::U(value))])?
                } else {
                    w.put("store", &[place(slot), ("shift", V::U(shift as u64)), ("offset", V::I(offset as i64)), ("index", V::U(index)), ("value", V::U(at[value as usize]))])?
                }
            }
            Op::Barrier => w.put("barrier", &[])?,
            Op::BlockBegin(m) => {
                let m = read(&mut w, m, Ty::Mask)?;
                w.put("block_begin", &[("mask", V::U(m))])?
            }
            Op::BlockEnd => w.put("block_end", &[])?,
            Op::Phi(init) => {
                let init = read(&mut w, init, t)?;
                w.put("phi", &[("init", V::U(init))])?
            }
            Op::LoopHead => w.put("loop_head", &[])?,
            Op::LoopBreak(running) => {
                for &(phi, out) in &rec.loops[loop_no].exits {
                    let v = read(&mut w, out, ty[phi as usize])?;
                    w.put("loop_exit", &[("phi", V::U(at[phi as usize])), ("value", V::U(v))])?;
                }
                let running = read(&mut w, running, Ty::Mask)?;
                w.put("loop_break", &[("running", V::U(running))])?
            }
            Op::LoopEnd(again) => {
                for &(phi, upd) in &rec.loops[loop_no].carried {
                    let v = read(&mut w, upd, ty[phi as usize])?;
                    w.put("loop_update", &[("phi", V::U(at[phi as usize])), ("value", V::U(v))])?;
                }
                loop_no += 1;
                let again = read(&mut w, again, Ty::Mask)?;
                w.put("loop_end", &[("again", V::U(again))])?
            }
            // The compiler's own fused node: never in a recording.
            Op::ShiftOp { .. } => return Err(Refusal { why: Why::Unwritable, section: w.sections }),
            // A sample has no section in the form, and `from_vsf` knows none: a stowed kist's kernel is read from its form, and a kist has no sampler (owner, 2026-12-10; GPU.md "The sampler").
            Op::Sample { .. } | Op::Sample4 { .. } | Op::Chan { .. } => return Err(Refusal { why: Why::Unwritable, section: w.sections }),
            _ => {
                let (e, s) = simple_of(op).ok_or(Refusal { why: Why::Unwritable, section: w.sections })?;
                let mut vals: Vec<(&'static str, V)> = Vec::new();
                for (k, a) in SIMPLE[e].args.iter().enumerate() {
                    vals.push((a.0, V::U(read(&mut w, s[k], a.1)?)));
                }
                w.put(SIMPLE[e].name, &vals)?
            }
        };
    }
    let end = Refusal { why: Why::Unwritable, section: w.sections };
    let body = w.kernel.ok_or(end)?.encode().map_err(|_| end)?;
    vsf::VsfBuilder::new().creation_time_oscillations(made).provenance_only().add_unboxed("kernel", body).build().map_err(|_| end)
}

// ---------------------------------------------------------------------------
// The device's side
// ---------------------------------------------------------------------------

const LOAD: u8 = 1 << 0;
const STORE: u8 = 1 << 1;
const ATOMIC: u8 = 1 << 2;
const VALUE: u8 = 1 << 3;
/// A slot a `binding` has named, whatever its uses.
const DECLARED: u8 = 1 << 7;

/// A value the form has made: its `at`, the recorder's node, its type, and the region it was made in.
#[derive(Clone, Copy)]
struct Val {
    at: u64,
    node: u32,
    ty: Ty,
    home: u32,
}

/// Code not every invocation runs: a block (its mask's node) or a loop's tail (none).
struct Region {
    mask: Option<u32>,
    closed: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Stage {
    Phis,
    Head,
    Exits,
    Tail,
    Updates,
}

struct PhiSt {
    at: u64,
    node: u32,
    ty: Ty,
    exit: bool,
    update: bool,
}

struct LoopSt {
    stage: Stage,
    phis: Vec<PhiSt>,
    /// Regions open at the loop's head: its exits, its break, its updates and its end lie at that depth (the tail one deeper).
    depth: usize,
    carried: Vec<(u32, u32)>,
    exits: Vec<(u32, u32)>,
}

struct State {
    rec: Rec,
    /// A use mask a caller's slot.
    slots: Vec<u8>,
    /// In `at` order, as they come.
    vals: Vec<Val>,
    last_at: Option<u64>,
    /// Entry 0 is the kernel's top level, never closed.
    regions: Vec<Region>,
    open: Vec<u32>,
    lp: Option<LoopSt>,
}

/// One field's values: absent, or there once.
fn values<'a>(s: &'a VsfSection, name: &'static str) -> Result<Option<&'a [VsfType]>, Why> {
    let mut named = s.fields.iter().filter(|f| f.name == name);
    match (named.next(), named.next()) {
        (None, _) => Ok(None),
        (Some(f), None) => Ok(Some(&f.values)),
        _ => Err(Why::Field(name)),
    }
}

fn one<'a>(s: &'a VsfSection, name: &'static str) -> Result<&'a VsfType, Why> {
    match values(s, name)? {
        Some([v]) => Ok(v),
        _ => Err(Why::Field(name)),
    }
}

/// An unsigned integer of any width the writer chose; a boolean is not one.
fn unsigned(v: &VsfType) -> Option<u64> {
    match *v {
        VsfType::u3(n) => Some(n as u64),
        VsfType::u4(n) => Some(n as u64),
        VsfType::u5(n) => Some(n as u64),
        VsfType::u6(n) => Some(n),
        VsfType::u(n, _) => Some(n as u64),
        _ => None,
    }
}

fn uint(s: &VsfSection, name: &'static str) -> Result<u64, Why> {
    unsigned(one(s, name)?).ok_or(Why::Field(name))
}

/// A uint no greater than `most`: the range the field's place in an instruction or the back end's tables has.
fn uint_to(s: &VsfSection, name: &'static str, most: u64) -> Result<u64, Why> {
    let v = uint(s, name)?;
    if v > most {
        return Err(Why::Field(name));
    }
    Ok(v)
}

fn int(s: &VsfSection, name: &'static str) -> Result<i64, Why> {
    let v = one(s, name)?;
    match *v {
        VsfType::i3(n) => Some(n as i64),
        VsfType::i4(n) => Some(n as i64),
        VsfType::i5(n) => Some(n as i64),
        VsfType::i6(n) => Some(n),
        VsfType::i(n) => i64::try_from(n).ok(),
        _ => unsigned(v).and_then(|n| i64::try_from(n).ok()),
    }
    .ok_or(Why::Field(name))
}

fn float(s: &VsfSection, name: &'static str) -> Result<f32, Why> {
    match *one(s, name)? {
        VsfType::f5(x) => Ok(x),
        _ => Err(Why::Field(name)),
    }
}

fn flag(s: &VsfSection, name: &'static str) -> Result<bool, Why> {
    match values(s, name)? {
        None => Ok(false),
        Some([]) => Ok(true),
        Some(_) => Err(Why::Field(name)),
    }
}

/// One f16's bits: an `f4` and nothing wider, so a half is said exactly or not at all.
fn half(s: &VsfSection, name: &'static str) -> Result<u32, Why> {
    match *one(s, name)? {
        VsfType::f4(h) => Ok(h.to_bits() as u32),
        _ => Err(Why::Field(name)),
    }
}

/// Two constant halves as the register holds them.
fn pair(s: &VsfSection) -> Result<u32, Why> {
    Ok(half(s, "hi")? << 16 | half(s, "lo")?)
}

/// `kernel`'s own fields: the recording they start, with nothing in it yet.
fn head(s: &VsfSection) -> Result<Rec, Why> {
    // WHY the ranges: the back end's own (a uniform slot's index is 7 bits and the service's descriptor page holds 2^6 after its own words; a workgroup is 2^4 to 2^8 invocations), which the recorder asserts and the compiler's arithmetic relies on.
    let reserved = uint_to(s, "caller_slots", 64)? as u8;
    let slots = uint_to(s, "uniform_slots", 64)? as u8;
    let wg_log2 = uint_to(s, "workgroup_log2", 8)? as u32;
    let wls = uint_to(s, "shared_bytes", u32::MAX as u64)? as u32;
    if slots < reserved {
        return Err(Why::Field("uniform_slots"));
    }
    if wg_log2 < 4 {
        return Err(Why::Field("workgroup_log2"));
    }
    Ok(Rec { nodes: Vec::new(), loops: Vec::new(), reserved, exact: flag(s, "exact")?, slots, params: Vec::new(), wg_log2, wls, open: 0 })
}

impl State {
    /// The value an operand names, made before its reader at `own`.
    fn named(&self, s: &VsfSection, name: &'static str, own: u64) -> Result<Val, Why> {
        let r = uint(s, name)?;
        if r >= own {
            return Err(Why::Forward);
        }
        match self.vals.binary_search_by_key(&r, |v| v.at) {
            Ok(i) => Ok(self.vals[i]),
            Err(_) => Err(Why::Undefined),
        }
    }

    /// The value an operand names, read here: its region must still be open, so every invocation here made it.
    fn any(&self, s: &VsfSection, name: &'static str, own: u64) -> Result<Val, Why> {
        let v = self.named(s, name, own)?;
        if self.regions[v.home as usize].closed {
            return Err(Why::Scope);
        }
        Ok(v)
    }

    /// As [`State::any`], of one type: its node.
    fn read(&self, s: &VsfSection, name: &'static str, own: u64, want: Ty) -> Result<u32, Why> {
        let v = self.any(s, name, own)?;
        if v.ty != want {
            return Err(Why::Type { want, got: v.ty });
        }
        Ok(v.node)
    }

    /// A node recorded; its index.
    fn push(&mut self, op: Op) -> Result<u32, Why> {
        let nodes = &mut self.rec.nodes;
        // WHY: a node is named by a u32; a document of more nodes than that (2^32 sections) would wrap the name onto another node.
        let i = u32::try_from(nodes.len()).map_err(|_| Why::Structure("more operations than a u32 names"))?;
        nodes.push(op);
        Ok(i)
    }

    /// A value made at `at` by `op`.
    fn value(&mut self, at: u64, op: Op, ty: Ty) -> Result<(), Why> {
        let node = self.push(op)?;
        let home = self.open.last().copied().unwrap_or(0);
        self.vals.push(Val { at, node, ty, home });
        Ok(())
    }

    /// A caller's slot, declared for `use_`.
    fn slot(&self, s: &VsfSection, use_: u8) -> Result<u8, Why> {
        let slot = uint(s, "binding")?;
        // WHY: the slot indexes the declared table, and the bytes are hostile; a slot past the table was never declared.
        match self.slots.get(slot as usize) {
            Some(&u) if u & use_ != 0 => Ok(slot as u8),
            _ => Err(Why::Binding),
        }
    }

    /// Where a load or a store goes: a declared binding, or the workgroup's storage where some is declared; never both.
    fn place(&self, s: &VsfSection, use_: u8) -> Result<u8, Why> {
        let shared = flag(s, "shared")?;
        match (values(s, "binding")?.is_some(), shared) {
            (true, false) => self.slot(s, use_),
            (false, true) if self.rec.wls != 0 => Ok(SHARED),
            (false, true) => Err(Why::Shared),
            _ => Err(Why::Field("binding")),
        }
    }

    fn take(&mut self, k: K, s: &VsfSection) -> Result<(), Why> {
        if k == K::Binding {
            let slot = uint(s, "slot")?;
            let mut uses = DECLARED;
            for (name, bit) in [("load", LOAD), ("store", STORE), ("atomic", ATOMIC), ("value", VALUE)] {
                if flag(s, name)? {
                    uses |= bit;
                }
            }
            // WHY: the slot indexes the table sized by `caller_slots`, and the bytes are hostile.
            return match self.slots.get_mut(slot as usize) {
                Some(u) if *u == 0 => {
                    *u = uses;
                    Ok(())
                }
                _ => Err(Why::Binding),
            };
        }
        // Every operation has its place, after the last one's.
        let at = uint(s, "at")?;
        if self.last_at.is_some_and(|l| at <= l) {
            return Err(Why::Order);
        }
        self.last_at = Some(at);
        // A loop's phis come together just before its head, its exits just before its break, its updates just before its end (a change of type among them makes no instruction).
        if let Some(lp) = &self.lp {
            let ok = match lp.stage {
                Stage::Phis => matches!(k, K::Phi | K::LoopHead),
                Stage::Exits => matches!(k, K::LoopExit | K::LoopBreak | K::As(_)),
                Stage::Updates => matches!(k, K::LoopUpdate | K::LoopEnd | K::As(_)),
                Stage::Head | Stage::Tail => true,
            };
            if !ok {
                return Err(Why::Structure("a loop's phis, exits or updates with something else among them"));
            }
        }
        let depth = self.open.len();
        match k {
            K::Binding => {}
            K::ConstF32 => {
                let bits = float(s, "value")?.to_bits();
                self.value(at, Op::Const(bits), Ty::F32)?
            }
            K::ConstU32 => {
                let bits = uint_to(s, "value", u32::MAX as u64)? as u32;
                self.value(at, Op::Const(bits), Ty::U32)?
            }
            K::ConstMask => match *one(s, "value")? {
                VsfType::u0(b) => self.value(at, Op::Const(if b { u32::MAX } else { 0 }), Ty::Mask)?,
                _ => return Err(Why::Field("value")),
            },
            K::ConstH => {
                let bits = pair(s)?;
                self.value(at, Op::Const(bits), Ty::F16x2)?
            }
            K::ParamF32 | K::ParamU32 | K::ParamH => {
                let (bits, ty) = match k {
                    K::ParamF32 => (float(s, "value")?.to_bits(), Ty::F32),
                    K::ParamU32 => (uint_to(s, "value", u32::MAX as u64)? as u32, Ty::U32),
                    _ => (pair(s)?, Ty::F16x2),
                };
                // A run binds its params by index (`Compiled::bind`): each index once, in order.
                let index = uint(s, "index")?;
                if index != self.rec.params.len() as u64 {
                    return Err(Why::Param);
                }
                self.rec.params.push(bits);
                self.value(at, Op::Param(index as u32), ty)?
            }
            K::Uniform => {
                let slot = self.slot(s, VALUE)?;
                self.value(at, Op::Uniform(slot, flag(s, "high")? as u8), Ty::U32)?
            }
            K::As(to) => {
                // The same node and the same region under another type: no scope is checked here, its reader's is.
                let v = self.named(s, "of", at)?;
                // A lone narrowed half has a high half nothing wrote: no other type may show it.
                if v.ty == Ty::F16 {
                    return Err(Why::Type { want: Ty::F16x2, got: Ty::F16 });
                }
                self.vals.push(Val { at, ty: to, ..v });
            }
            K::Select => {
                let mask = self.read(s, "mask", at, Ty::Mask)?;
                // The taken side may come out of a block just closed, when the select's mask is that block's: where the mask is set the invocation ran the block (the recorder's `when`).
                let a = self.named(s, "a", at)?;
                let home = &self.regions[a.home as usize];
                if home.closed && home.mask != Some(mask) {
                    return Err(Why::Scope);
                }
                let b = self.any(s, "b", at)?;
                if a.ty == Ty::F16 {
                    return Err(Why::Type { want: Ty::F16x2, got: Ty::F16 });
                }
                if b.ty != a.ty {
                    return Err(Why::Type { want: a.ty, got: b.ty });
                }
                self.value(at, Op::Sel(mask, a.node, b.node), a.ty)?
            }
            K::Logic(which) => {
                let (a, b) = (self.any(s, "a", at)?, self.any(s, "b", at)?);
                if a.ty != Ty::U32 && a.ty != Ty::Mask {
                    return Err(Why::Type { want: Ty::U32, got: a.ty });
                }
                if b.ty != a.ty {
                    return Err(Why::Type { want: a.ty, got: b.ty });
                }
                let op = match which {
                    0 => Op::And(a.node, b.node),
                    1 => Op::Or(a.node, b.node),
                    _ => Op::Xor(a.node, b.node),
                };
                self.value(at, op, a.ty)?
            }
            K::Frexpe => {
                let a = self.read(s, "a", at, Ty::F32)?;
                self.value(at, Op::FrexpE(a, flag(s, "sqrt")?, flag(s, "log")?), Ty::U32)?
            }
            K::HBroadcast => {
                let (of, high) = (self.any(s, "of", at)?, flag(s, "high")?);
                // A pair's either half; a lone narrowed half's low one only (its high half was never written).
                if !(of.ty == Ty::F16x2 || of.ty == Ty::F16 && !high) {
                    return Err(Why::Type { want: Ty::F16x2, got: of.ty });
                }
                self.value(at, Op::HBroadcast(of.node, high), Ty::F16x2)?
            }
            K::HWiden => {
                let of = self.read(s, "of", at, Ty::F16x2)?;
                self.value(at, Op::HWiden(of, flag(s, "high")?), Ty::F32)?
            }
            K::Load(size) => {
                let slot = self.place(s, LOAD)?;
                // The workgroup's storage is read in whole words, as the recorder reads it.
                if slot == SHARED && size != 3 {
                    return Err(Why::Field("shared"));
                }
                // WHY the ranges: the address's shift is one of the LUT's byte entries 0 to 7 (a greater one panics in the back end), and the offset is the instruction's signed 16-bit immediate.
                let shift = uint_to(s, "shift", 7)? as u8;
                let offset = i16::try_from(int(s, "offset")?).map_err(|_| Why::Field("offset"))?;
                let index = self.read(s, "index", at, Ty::U32)?;
                self.value(at, Op::Load { slot, shift, offset, index, size }, Ty::U32)?
            }
            K::Store => {
                let slot = self.place(s, STORE)?;
                let shift = uint_to(s, "shift", 7)? as u8;
                let offset = i16::try_from(int(s, "offset")?).map_err(|_| Why::Field("offset"))?;
                let index = self.read(s, "index", at, Ty::U32)?;
                let value = self.any(s, "value", at)?;
                if value.ty == Ty::F16 {
                    return Err(Why::Type { want: Ty::F16x2, got: Ty::F16 });
                }
                self.push(Op::Store { slot, shift, offset, index, value: value.node, atom: false })?;
            }
            K::AtomicAdd => {
                let slot = self.slot(s, ATOMIC)?;
                let shift = uint_to(s, "shift", 7)? as u8;
                // WHY: ATOM's offset is an unsigned 8-bit immediate.
                let offset = uint_to(s, "offset", u8::MAX as u64)? as i16;
                let index = self.read(s, "index", at, Ty::U32)?;
                let value = self.read(s, "value", at, Ty::U32)?;
                self.push(Op::Store { slot, shift, offset, index, value, atom: true })?;
            }
            K::Barrier => {
                // Every invocation of the workgroup must come to a barrier, or the rest wait for ever: none in a block, none in a loop (the recorder's own rule for blocks).
                if depth != 0 || self.lp.is_some() {
                    return Err(Why::Barrier);
                }
                self.push(Op::Barrier)?;
            }
            K::BlockBegin => {
                let mask = self.read(s, "mask", at, Ty::Mask)?;
                self.push(Op::BlockBegin(mask))?;
                self.open.push(self.regions.len() as u32);
                self.regions.push(Region { mask: Some(mask), closed: false });
            }
            K::BlockEnd => {
                // The innermost open region must be a block, and one opened inside the loop if a loop is open.
                let floor = self.lp.as_ref().map_or(0, |l| l.depth);
                let top = self.open.last().copied().filter(|&r| depth > floor && self.regions[r as usize].mask.is_some());
                let r = top.ok_or(Why::Structure("a block's end with no block open there"))?;
                self.regions[r as usize].closed = true;
                self.open.pop();
                self.push(Op::BlockEnd)?;
            }
            K::Phi => {
                if past_phis(&self.lp) {
                    return Err(Why::Structure("a loop inside a loop"));
                }
                let init = self.any(s, "init", at)?;
                if init.ty == Ty::F16 {
                    return Err(Why::Type { want: Ty::F16x2, got: Ty::F16 });
                }
                self.value(at, Op::Phi(init.node), init.ty)?;
                let node = self.vals[self.vals.len() - 1].node;
                let lp = self.lp.get_or_insert_with(|| LoopSt { stage: Stage::Phis, phis: Vec::new(), depth, carried: Vec::new(), exits: Vec::new() });
                lp.phis.push(PhiSt { at, node, ty: init.ty, exit: false, update: false });
            }
            K::LoopHead => {
                if past_phis(&self.lp) {
                    return Err(Why::Structure("a loop inside a loop"));
                }
                let lp = self.lp.get_or_insert_with(|| LoopSt { stage: Stage::Phis, phis: Vec::new(), depth, carried: Vec::new(), exits: Vec::new() });
                // A block opened or closed among the phis would put the head at another depth than they are.
                if lp.depth != depth {
                    return Err(Why::Structure("a loop's head at another depth than its phis"));
                }
                lp.stage = Stage::Head;
                self.push(Op::LoopHead)?;
            }
            K::LoopExit | K::LoopUpdate => {
                let exit = k == K::LoopExit;
                // An exit lies at the head's depth; an update one deeper, in the tail.
                let stages = if exit { [Stage::Head, Stage::Exits] } else { [Stage::Tail, Stage::Updates] };
                let ok = self.lp.as_ref().is_some_and(|l| stages.contains(&l.stage) && l.depth + (!exit) as usize == depth);
                if !ok {
                    return Err(Why::Structure("a loop's exit or update out of its place"));
                }
                let phi_at = uint(s, "phi")?;
                let lp = self.lp.as_ref().unwrap();
                // The loop's phis are in `at` order, as every value is.
                let p = lp.phis.binary_search_by_key(&phi_at, |p| p.at).map_err(|_| Why::Structure("an exit or update for what is no phi of this loop"))?;
                let (node, ty, had) = (lp.phis[p].node, lp.phis[p].ty, if exit { lp.phis[p].exit } else { lp.phis[p].update });
                if had {
                    return Err(Why::Structure("a phi with two exits or two updates"));
                }
                let v = self.read(s, "value", at, ty)?;
                let lp = self.lp.as_mut().unwrap();
                if exit {
                    lp.phis[p].exit = true;
                    lp.exits.push((node, v));
                    lp.stage = Stage::Exits;
                } else {
                    lp.phis[p].update = true;
                    lp.carried.push((node, v));
                    lp.stage = Stage::Updates;
                }
            }
            K::LoopBreak => {
                let ok = self.lp.as_ref().is_some_and(|l| matches!(l.stage, Stage::Head | Stage::Exits) && l.depth == depth);
                if !ok {
                    return Err(Why::Structure("a loop's break out of its place"));
                }
                let running = self.read(s, "running", at, Ty::Mask)?;
                self.push(Op::LoopBreak(running))?;
                // The tail: only the invocations still running go on into it.
                self.open.push(self.regions.len() as u32);
                self.regions.push(Region { mask: None, closed: false });
                self.lp.as_mut().unwrap().stage = Stage::Tail;
            }
            K::LoopEnd => {
                let ok = self.lp.as_ref().is_some_and(|l| matches!(l.stage, Stage::Tail | Stage::Updates) && l.depth + 1 == depth);
                if !ok {
                    return Err(Why::Structure("a loop's end out of its place"));
                }
                let again = self.read(s, "again", at, Ty::Mask)?;
                let lp = self.lp.take().unwrap();
                // Each phi keeps a register to the loop's end only by its update: one without would share its register with the next.
                if lp.phis.iter().any(|p| !p.update) {
                    return Err(Why::Structure("a phi with no update"));
                }
                let tail = self.open.pop().unwrap();
                self.regions[tail as usize].closed = true;
                self.rec.loops.push(Loop { carried: lp.carried, exits: lp.exits });
                self.push(Op::LoopEnd(again))?;
            }
            K::Simple(e) => {
                let e = &SIMPLE[e];
                let mut src = [0u32; 3];
                for (i, a) in e.args.iter().enumerate() {
                    src[i] = self.read(s, a.0, at, a.1)?;
                }
                self.value(at, (e.make)(src), e.out)?
            }
        }
        Ok(())
    }
}

/// A loop already open past its phis: another's phi or head here would be a loop inside it, which the back end does not place.
fn past_phis(lp: &Option<LoopSt>) -> bool {
    lp.as_ref().is_some_and(|l| l.stage != Stage::Phis)
}

/// The kernel a form holds, checked: a [`Recording`] the back end compiles ([`Recording::try_compile`], whose refusals are the last checks), or why not.
///
/// Checked here, in the document's order:
/// - the bytes are a VSF document whose provenance hash holds (vsf's `read_verified`), with one table-of-contents entry, `kernel`, a section inside them and all of its bytes;
/// - `kernel`'s own fields come before what is nested in it and are held strictly to their schema (vsf's `SectionSchema::check`), and each nested section to the schema of its kind: no field and no nested kind the form does not name, each value of its field's VSF type, and no section nested any deeper;
/// - each field is there once with one value and inside its range (a shift 0 to 7, an offset the instruction's immediate, the slots and the workgroup the back end's own); a `binding` names a caller's slot once;
/// - each `at` greater than the one before; each operand's `at` less than its reader's and one that made a value;
/// - each operand's type is the one its operation reads, a change of type only by an `as_` section, and never of a lone narrowed half;
/// - each value read where every invocation that gets there made it: inside the block or the loop's tail it was made in, or as the taken side of a `select` on that block's mask;
/// - each load, store, atomic and uniform word names a slot its `binding` declares for that use, and the workgroup's storage only where the kernel declares some;
/// - params in index order from 0; a constant half an `f4`, so exactly an f16 by its type;
/// - loops well formed (phis, head, exits, break, updates, end, in that order and at one depth, each phi updated once and left at most once, no loop in a loop), blocks closed where they were opened, nothing left open at the end;
/// - no barrier in a block or a loop.
///
/// Left to the back end, as refusals ([`super::Refused`]): the register budget, a tail that reads a phi its head changed, a branch past its reach, a kernel with nothing to run.
/// Left to the GPU: where a load or a store lands (the client's own address space is the bound, and a fault ends its job) and whether a loop ends (the firmware's progress timer).
/// The sizes here have no limit of their own: every table grows with the document.
/// Nothing here recurses: vsf reads a nested section on a heap stack and drops it the same way, a schema check goes only as deep as its schema (one level), and the walk below is one loop over `kernel`'s fields.
/// What is held at once is the recording and one nested section, never a tree of the document.
pub fn from_vsf(doc: &[u8]) -> Result<Recording, Refusal> {
    let top = |why| Refusal { why, section: 0 };
    let (header, _) = vsf::verification::read_verified(doc, None).map_err(|_| top(Why::Document))?;
    // One section a document: `kernel`.
    let f = match &header.fields[..] {
        [] => return Err(top(Why::Header)),
        [f, ..] if f.name != "kernel" => return Err(top(Why::Header)),
        [f] => f,
        [_, more, ..] => return Err(top(if more.name == "kernel" { Why::Header } else { Why::Kind })),
    };
    // WHY: the offset and the size are the document's own words; their sum may wrap, and the range may lie past the bytes.
    let body = f.offset_bytes.checked_add(f.size_bytes).and_then(|end| doc.get(f.offset_bytes..end)).ok_or(top(Why::Entry))?;
    if !f.inline_values.is_empty() {
        return Err(top(Why::Entry));
    }
    let no = |why, section| Refusal { why, section };
    let kinds = kinds();
    // `kernel`'s own fields as they come, held to their schema once the first nested section (or the end) says they are all there.
    let mut own = VsfSection::try_new("kernel").map_err(|_| top(Why::Section))?;
    let start = |own: &VsfSection| -> Result<State, Refusal> {
        schema("kernel", HEAD).check(own, true).map_err(|_| top(Why::Section))?;
        let rec = head(own).map_err(top)?;
        Ok(State { slots: alloc::vec![0; rec.reserved as usize], rec, vals: Vec::new(), last_at: None, regions: alloc::vec![Region { mask: None, closed: false }], open: Vec::new(), lp: None })
    };
    let mut st: Option<State> = None;
    // The section is walked a field at a time (vsf's `skip_field`), each nested section checked, taken and dropped before the next is read: no tree of the whole kernel is ever held.
    let mut at = 0;
    let name = section_open(body, &mut at).map_err(|_| top(Why::Section))?;
    // A section that names itself here names `kernel`.
    if !(name.is_empty() || name == "kernel") {
        return Err(top(Why::Section));
    }
    let mut section = 0usize;
    loop {
        // WHY the `get`: the bytes are hostile and may end here; past the end, or at anything but a field's `(`, `skip_field` refuses.
        if body.get(at) == Some(&b']') {
            at += 1;
            break;
        }
        let field = skip_field(body, &mut at).map_err(|_| no(Why::Section, section))?;
        if HEAD.iter().any(|h| h.0 == field.name) {
            // The uniform layout and the workgroup are needed before any operation is checked.
            if st.is_some() {
                return Err(no(Why::Header, section));
            }
            let mut values = Vec::new();
            for v in field.values {
                match v.kind {
                    ValueKind::Other(v) => values.push(v),
                    // A bit-packed plane or a wrapped payload: none of `kernel`'s fields is one.
                    _ => return Err(no(Why::Section, section)),
                }
            }
            own.fields.push(VsfField { name: field.name, values });
            continue;
        }
        let i = kinds.iter().position(|k| k.name == field.name).ok_or(no(Why::Kind, section))?;
        // A kind's field with no section in it says nothing.
        if field.values.is_empty() {
            return Err(no(Why::Section, section));
        }
        let state = match &mut st {
            Some(state) => state,
            None => st.insert(start(&own)?),
        };
        // A field may hold several sections; the format gives them in order.
        for v in field.values {
            let ValueKind::Other(VsfType::section(s)) = v.kind else { return Err(no(Why::Section, section)) };
            // Held strictly to its kind's schema, which nests nothing: a section inside this one is an unknown field or a value of the wrong type, and is never entered.
            kinds[i].check(&s, true).map_err(|_| no(Why::Section, section))?;
            state.take(kind_at(i), &s).map_err(|why| no(why, section))?;
            section += 1;
        }
    }
    // The entry's bytes are the section and nothing after it.
    if at != body.len() {
        return Err(no(Why::Section, section));
    }
    let st = match st {
        Some(st) => st,
        None => start(&own)?,
    };
    if st.lp.is_some() || !st.open.is_empty() {
        return Err(no(Why::Structure("a loop or a block left open at the end"), section));
    }
    Ok(Recording { rec: st.rec })
}

/// Host tests: the recording compiled, and its form written, read back and compiled too, the two compared word for word (`form-check`).
#[cfg(feature = "form-check")]
pub(super) fn checked(rec: Rec) -> Result<super::Compiled, super::Refused> {
    let r = Recording { rec };
    let doc = match to_vsf(&r, 0) {
        Ok(doc) => doc,
        // A recording the form does not carry (a test kernel that reads an address from a slot it never reserved): said, and compiled as it was.
        Err(e) => {
            std::eprintln!("valhall form-check: not written: {e}");
            return super::compile_rec(r.rec);
        }
    };
    let start = std::time::Instant::now();
    let back = from_vsf(&doc).unwrap_or_else(|e| panic!("valhall form-check: from_vsf: {e}"));
    let read = start.elapsed();
    assert_eq!(back.key(), r.key(), "valhall form-check: the recording read back has another key");
    let nodes = r.rec.nodes.len();
    let direct = super::compile_rec(r.rec);
    let start = std::time::Instant::now();
    let again = super::compile_rec(back.rec);
    let compiled = start.elapsed();
    match (&direct, &again) {
        (Ok(a), Ok(b)) => {
            let places = a.params.len() == b.params.len() && a.params.iter().zip(&b.params).all(|(x, y)| x.uniform == y.uniform && x.words == y.words);
            assert!(a.words == b.words && a.consts == b.consts && a.regs64 == b.regs64 && places && a.wg_log2 == b.wg_log2 && a.shared_bytes == b.shared_bytes, "valhall form-check: the form's kernel compiled to other words");
            std::eprintln!("valhall form-check: A#{nodes} nodes, A#{} words, A#{} bytes of form: the same words; from_vsf A#{} us, compile A#{} us", a.words.len(), doc.len(), read.as_micros(), compiled.as_micros());
        }
        (Err(a), Err(b)) => assert_eq!(a, b, "valhall form-check: another refusal"),
        _ => panic!("valhall form-check: one compiled and the other was refused"),
    }
    direct
}
