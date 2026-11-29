//! Which Dalvik registers hold references where (docs/APK.md "The collector"): the verifier's register kinds, by a dataflow over one method's instructions, so the compiled method's shadow-stack frame holds exactly its references at every safepoint.
//!
//! A register's kind on entry to an instruction is one of `NONE` (nothing written yet), `ZERO` (the constant 0, which Java's verifier lets serve as null or as a number), `PRIM` (a number), `REF` (a reference or null), or `CONFLICT` (kinds two paths disagree on, which no instruction may read); paths join as the verifier joins them.
//! The join only ever climbs (the zero constant to a number or a reference, anything to a conflict), so a kind found at an instruction holds for every path that reaches it, and a use refused on some paths is refused on all.
//! Kinds flow along every edge: the next instruction, each branch and switch target, and from each instruction that can throw in a try range to the range's handlers (an instruction throws before it writes, so the handler sees its entry kinds).
//! A use that needs a reference (a receiver, an object or array operand, a reference argument or a stored reference, `return-object`, `throw`) and finds a number, a conflict or nothing refuses the method: no number ever reaches the heap as a reference, so the collector's map of the heap is exact.

use super::classes::Model;
use super::insn::{BinOp, Insn, Invoke, Kind, Num, Op, UnOp, Width};
use super::{Code, Dex};

pub const NONE: u8 = 0;
pub const ZERO: u8 = 1;
pub const PRIM: u8 = 2;
pub const REF: u8 = 3;
pub const CONFLICT: u8 = 4;

/// Two paths' kinds of one register joined: the same kind stays, the zero constant yields to a number or a reference, and any other pair is a conflict (a register written on one path and not on the other among them, as the verifier has it).
pub fn join(a: u8, b: u8) -> u8 {
    match (a, b) {
        _ if a == b => a,
        (ZERO, x) | (x, ZERO) if x == PRIM || x == REF => x,
        _ => CONFLICT,
    }
}

/// Whether a register of this kind holds a reference (or null) the frame must carry.
pub fn holds_ref(k: u8) -> bool {
    k == REF || k == ZERO
}

fn name(k: u8) -> &'static str {
    match k {
        NONE => "nothing written",
        ZERO => "the zero constant",
        PRIM => "a number",
        REF => "a reference",
        _ => "a number on one path and a reference on another",
    }
}

/// One method's kinds.
pub struct Kinds {
    /// Per code unit an instruction starts at, every register's kind on entry to it; None where no path reaches the instruction.
    pub at: Vec<Option<Vec<u8>>>,
    /// The registers that hold a reference on entry to some instruction: the frame's slots, in register order.
    pub slotted: Vec<u16>,
}

/// Whether the compiled instruction can leave for a handler (toka's translation raises from it, or a call it makes returns a thrown word): a subset of the instructions Java's verifier counts as throwing, so a method the verifier passes passes here.
fn can_throw(op: &Op) -> bool {
    match op {
        Op::MonitorEnter { .. } | Op::MonitorExit { .. } | Op::CheckCast { .. } | Op::ArrayLength { .. } | Op::NewArray { .. } | Op::FilledNewArray { .. } | Op::FillArrayData { .. } | Op::Throw { .. } => true,
        Op::ArrayGet { .. } | Op::ArrayPut { .. } | Op::InstanceGet { .. } | Op::InstancePut { .. } | Op::StaticGet { .. } | Op::Invoke { .. } => true,
        // A class's initializer may throw before the object or the field is reached (docs/APK.md "Class initialisation"), and a library field's setter returns a thrown word.
        Op::NewInstance { .. } | Op::StaticPut { .. } => true,
        Op::Binary { op: BinOp::Div | BinOp::Rem, num: Num::Int | Num::Long, .. } | Op::BinaryLit { op: BinOp::Div | BinOp::Rem, .. } => true,
        _ => false,
    }
}

/// Whether a unary operation's result is a register pair.
pub fn wide_result(op: UnOp) -> bool {
    use UnOp::*;
    matches!(op, NegLong | NotLong | NegDouble | IntToLong | IntToDouble | LongToDouble | FloatToLong | FloatToDouble | DoubleToLong)
}

/// The analysis of one method with code: `proto` and `is_static` its signature's, `insns` its decoded instructions.
pub fn analyse(m: &Model, code: &Code, insns: &[Insn], proto: u32, is_static: bool, method: &str) -> Result<Kinds, String> {
    let dex: &Dex = m.dex;
    let n = code.registers as usize;
    let units = code.insns.len();
    // The instruction starting at each code unit, by index.
    let mut index = vec![usize::MAX; units + 1];
    for (k, i) in insns.iter().enumerate() {
        index[i.at as usize] = k;
    }

    // The entry: the ins are the last registers, the receiver first, then each parameter (a wide one a pair).
    let mut entry = vec![NONE; n];
    let mut r = n - code.ins as usize;
    if !is_static {
        entry[r] = REF;
        r += 1;
    }
    for &t in &dex.protos[proto as usize].params {
        let d = dex.type_desc(t);
        // The translator refuses ins that do not hold the proto's words; here a parameter past the registers only stops the marking.
        if r >= n {
            break;
        }
        if d.starts_with('J') || d.starts_with('D') {
            entry[r] = PRIM;
            if r + 1 < n {
                entry[r + 1] = PRIM;
            }
            r += 2;
        } else {
            entry[r] = if Model::is_ref_desc(d) { REF } else { PRIM };
            r += 1;
        }
    }

    let mut at: Vec<Option<Vec<u8>>> = vec![None; units + 1];
    at[0] = Some(entry);
    let mut work: Vec<usize> = vec![0];
    let mut refused: Vec<Option<String>> = vec![None; units + 1];
    // Join `state` into the instruction at code unit `to`, and queue it when its kinds changed.
    let flow = |at: &mut Vec<Option<Vec<u8>>>, work: &mut Vec<usize>, to: u32, state: &[u8]| {
        let to = to as usize;
        match &mut at[to] {
            None => {
                at[to] = Some(state.to_vec());
                work.push(to);
            }
            Some(old) => {
                let mut changed = false;
                for (o, &s) in old.iter_mut().zip(state) {
                    let j = join(*o, s);
                    if j != *o {
                        *o = j;
                        changed = true;
                    }
                }
                if changed {
                    work.push(to);
                }
            }
        }
    };
    while let Some(pc) = work.pop() {
        let k = index[pc];
        // WHY: every edge comes from a decoded target (checked to land on an instruction) or a handler address (the translator refuses one that does not); a code unit no instruction starts at has no transfer.
        if k == usize::MAX {
            continue;
        }
        let i = &insns[k];
        let state = at[pc].clone().unwrap();
        let mut out = state.clone();
        // A register number past the method's: the translator refuses it with its own words, so the analysis only stops following the path.
        let mut bad = false;
        let mut set = |out: &mut Vec<u8>, r: usize, kind: u8| match out.get_mut(r) {
            Some(x) => *x = kind,
            None => bad = true,
        };
        let get = |r: u16| state.get(r as usize).copied().unwrap_or(NONE);
        // A use's refusal is kept per instruction and taken only once the kinds are final (an instruction is visited again whenever its kinds climb), so it names the kind every path gives.
        let mut fail: Option<String> = None;
        let mut need = |r: u16, what: &str| {
            let kind = get(r);
            if fail.is_none() && !holds_ref(kind) {
                fail = Some(format!("{method} at code unit {pc}: v{r}, {what}, holds {} where a reference is needed", name(kind)));
            }
        };
        match &i.op {
            Op::Move { dst, src, width } => {
                if *width == Width::Wide {
                    set(&mut out, *dst as usize, PRIM);
                    set(&mut out, *dst as usize + 1, PRIM);
                } else {
                    set(&mut out, *dst as usize, get(*src));
                }
            }
            Op::MoveResult { dst, width } => match width {
                Width::Object => set(&mut out, *dst as usize, REF),
                Width::Single => set(&mut out, *dst as usize, PRIM),
                Width::Wide => {
                    set(&mut out, *dst as usize, PRIM);
                    set(&mut out, *dst as usize + 1, PRIM);
                }
            },
            Op::MoveException { dst } => set(&mut out, *dst as usize, REF),
            Op::Return { src, width: Width::Object } => need(*src, "the returned object"),
            Op::Const { dst, value } => set(&mut out, *dst as usize, if *value == 0 { ZERO } else { PRIM }),
            Op::ConstWide { dst, .. } => {
                set(&mut out, *dst as usize, PRIM);
                set(&mut out, *dst as usize + 1, PRIM);
            }
            Op::ConstString { dst, .. } | Op::ConstClass { dst, .. } | Op::NewInstance { dst, .. } => set(&mut out, *dst as usize, REF),
            Op::MonitorEnter { reg } | Op::MonitorExit { reg } => need(*reg, "a monitor"),
            Op::CheckCast { reg, .. } => need(*reg, "the object cast"),
            Op::InstanceOf { dst, obj, .. } => {
                need(*obj, "the object tested");
                set(&mut out, *dst as usize, PRIM);
            }
            Op::ArrayLength { dst, array } => {
                need(*array, "the array");
                set(&mut out, *dst as usize, PRIM);
            }
            Op::NewArray { dst, .. } => set(&mut out, *dst as usize, REF),
            Op::FilledNewArray { args, ty } => {
                if (*ty as usize) < dex.types.len() && dex.type_desc(*ty)[1..].starts_with(['L', '[']) {
                    for &a in args {
                        need(a, "an element");
                    }
                }
            }
            Op::FillArrayData { array, .. } => need(*array, "the array"),
            Op::Throw { reg } => need(*reg, "the thrown object"),
            Op::Cmp { dst, .. } | Op::BinaryLit { dst, .. } => set(&mut out, *dst as usize, PRIM),
            Op::ArrayGet { kind, dst, array, .. } => {
                need(*array, "the array");
                match kind {
                    Kind::Object => set(&mut out, *dst as usize, REF),
                    Kind::Wide => {
                        set(&mut out, *dst as usize, PRIM);
                        set(&mut out, *dst as usize + 1, PRIM);
                    }
                    _ => set(&mut out, *dst as usize, PRIM),
                }
            }
            Op::ArrayPut { kind, src, array, .. } => {
                need(*array, "the array");
                if *kind == Kind::Object {
                    need(*src, "the element stored");
                }
            }
            Op::InstanceGet { kind, dst, obj, .. } => {
                need(*obj, "the object");
                match kind {
                    Kind::Object => set(&mut out, *dst as usize, REF),
                    Kind::Wide => {
                        set(&mut out, *dst as usize, PRIM);
                        set(&mut out, *dst as usize + 1, PRIM);
                    }
                    _ => set(&mut out, *dst as usize, PRIM),
                }
            }
            Op::InstancePut { kind, src, obj, .. } => {
                need(*obj, "the object");
                if *kind == Kind::Object {
                    need(*src, "the value stored");
                }
            }
            Op::StaticGet { kind, dst, .. } => match kind {
                Kind::Object => set(&mut out, *dst as usize, REF),
                Kind::Wide => {
                    set(&mut out, *dst as usize, PRIM);
                    set(&mut out, *dst as usize + 1, PRIM);
                }
                _ => set(&mut out, *dst as usize, PRIM),
            },
            Op::StaticPut { kind: Kind::Object, src, .. } => need(*src, "the value stored"),
            Op::Invoke { kind, method: mref, args } => {
                // The translator refuses a method past the table and a call whose registers do not match its proto; here only the words that are references are checked.
                if (*mref as usize) < dex.methods.len() {
                    let mut k = 0;
                    if *kind != Invoke::Static {
                        if let Some(&r) = args.first() {
                            need(r, "the receiver");
                        }
                        k = 1;
                    }
                    for &t in &dex.protos[dex.methods[*mref as usize].proto as usize].params {
                        let d = dex.type_desc(t);
                        let Some(&r) = args.get(k) else { break };
                        if Model::is_ref_desc(d) {
                            need(r, "a reference argument");
                        }
                        k += if d.starts_with('J') || d.starts_with('D') { 2 } else { 1 };
                    }
                }
            }
            Op::Unary { op, dst, .. } => {
                set(&mut out, *dst as usize, PRIM);
                if wide_result(*op) {
                    set(&mut out, *dst as usize + 1, PRIM);
                }
            }
            Op::Binary { num, dst, .. } => {
                set(&mut out, *dst as usize, PRIM);
                if matches!(num, Num::Long | Num::Double) {
                    set(&mut out, *dst as usize + 1, PRIM);
                }
            }
            _ => {}
        }
        refused[pc] = fail;
        if bad {
            continue;
        }
        if can_throw(&i.op) {
            for t in code.tries.iter().filter(|t| t.start <= i.at && i.at < t.start + t.count) {
                // WHY: a try's handler index and its addresses are the file's; the translator refuses one past the method, and here such an edge is not followed.
                let Some(h) = code.handlers.get(t.handler) else { continue };
                for &a in h.catches.iter().map(|(_, a)| a).chain(&h.catch_all) {
                    if (a as usize) < units {
                        flow(&mut at, &mut work, a, &state);
                    }
                }
            }
        }
        for t in i.op.targets() {
            flow(&mut at, &mut work, t, &out);
        }
        let next = (i.at + i.len) as usize;
        if !i.op.ends_block() && next < units {
            flow(&mut at, &mut work, next as u32, &out);
        }
    }
    if let Some(e) = refused.into_iter().flatten().next() {
        return Err(e);
    }
    let mut slotted = vec![];
    for r in 0..n {
        if at.iter().flatten().any(|s| s[r] == REF) {
            slotted.push(r as u16);
        }
    }
    Ok(Kinds { at, slotted })
}
