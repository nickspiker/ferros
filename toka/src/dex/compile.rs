//! Dalvik bytecode to Cranelift IR, then the same masked image as a WebAssembly module's (docs/APK.md "The runtime model").
//!
//! Registers: every Dalvik register is one 64-bit variable. A 32-bit int (and a boolean, byte, char, short) is held sign-extended, so a 64-bit compare of two ints or of two references agrees with Java's; a float is its 32 bits, zero-extended; a long, a double or a reference fills the variable (a pair's second register goes unused, as the verifier keeps code from reading it alone).
//! Calls: every method, the app's and the library's, is Cranelift's tail convention with the receiver (if any) and each parameter as an i64 (ints, longs, references) or an f64 (floats and doubles), and returns its value (if any) and then the thrown object's address, 0 for a normal return.
//! Every call site tests the thrown word: inside a try range it goes to that range's handler, which matches the catches in order; outside one it returns it to the caller.
//! The runtime raises Java's own exceptions as objects of well-known classes (classes.rs `WELL_KNOWN`): a null receiver or array, an index out of bounds, a negative array size, a failed cast, an integer division by zero.
//! Every register an instruction names and every index it carries (a type, string, field or method) is the bytecode's, untrusted: each is checked against its table before use, and one past it refuses the method (the WHY of every such test below).
//! The collector's roots (docs/APK.md "The collector"): a method whose registers ever hold a reference keeps a shadow-stack frame on its machine stack, linked into the app's top cell on entry and unlinked before every return, and stores its references into it at every call that can allocate (refs.rs says which registers hold references where).

use super::classes::{self, FieldTarget, Kind as ClassKind, MethodTarget, Model};
use super::refs::{self, Kinds};
use super::insn::{self, BinOp, Cmp, Cond, Insn, Invoke, Kind, Num, Op, UnOp, Width};
use super::{ACC_STATIC, Code, Dex, EncodedMethod, abi};
use crate::elf::Library;
use crate::environ::*;
use crate::link::{Blob, Data, Fixup, Image};
use crate::{Compiled, Options, compile_function, runtime};
use cranelift_codegen::ir::condcodes::{FloatCC, IntCC};
use cranelift_codegen::ir::immediates::Offset32;
use cranelift_codegen::ir::types::*;
use cranelift_codegen::ir::{self, AbiParam, Block, InstBuilder, MemFlagsData, Value};
use cranelift_codegen::isa::{CallConv, TargetFrontendConfig};
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext, Switch, Variable};

/// The heap's reserve is spent: `ferros.alloc` has no collector behind it yet, so running out ends the process (a clear refusal, never an overlapping object).
const TRAP_HEAP_EXHAUSTED: ir::TrapCode = ir::TrapCode::unwrap_user(5);
/// An exception no handler caught reached the image's entry.
const TRAP_UNCAUGHT: ir::TrapCode = ir::TrapCode::unwrap_user(6);
/// `brk #1`: the stub every unresolved library member is bound to until the library is linked in.
const BRK_1: u32 = 0xD420_0020;

/// A value's type at a call's boundary and in a register.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ty {
    Void,
    Int,
    Long,
    Float,
    Double,
    Ref,
}

fn ty_of(desc: &str) -> Ty {
    match desc.as_bytes()[0] {
        b'V' => Ty::Void,
        b'Z' | b'B' | b'S' | b'C' | b'I' => Ty::Int,
        b'J' => Ty::Long,
        b'F' => Ty::Float,
        b'D' => Ty::Double,
        _ => Ty::Ref,
    }
}

/// The Cranelift type a value crosses a call as: i64 for ints, longs and references, f64 for floats and doubles.
fn abi(t: Ty) -> Option<ir::Type> {
    match t {
        Ty::Void => None,
        Ty::Float | Ty::Double => Some(F64),
        _ => Some(I64),
    }
}

fn wide(t: Ty) -> bool {
    matches!(t, Ty::Long | Ty::Double)
}

/// A method's signature from its proto: the receiver unless static, each parameter, then its value (if any) and the thrown word.
fn signature(dex: &Dex, proto: u32, is_static: bool) -> ir::Signature {
    let p = &dex.protos[proto as usize];
    let mut sig = ir::Signature::new(CallConv::Tail);
    if !is_static {
        sig.params.push(AbiParam::new(I64));
    }
    for &t in &p.params {
        sig.params.push(AbiParam::new(abi(ty_of(dex.type_desc(t))).unwrap()));
    }
    if let Some(r) = abi(ty_of(dex.type_desc(p.ret))) {
        sig.returns.push(AbiParam::new(r));
    }
    sig.returns.push(AbiParam::new(I64));
    sig
}

/// A library member's signature (docs/APK.md "The library"): AAPCS64, so the library is plain Rust `extern "C"`; the receiver unless static and each parameter as `signature` passes them (i64, or f64 for a float or double), and back the thrown word alone for a void member, else the value's 64 bits and then the thrown word, in x0 and x1 (a Rust `#[repr(C)]` pair of two words; a float or double comes back as its f64's bits, which a pair of an f64 and an i64 returns in x0 by AAPCS64's rule for a mixed 16-byte struct).
fn library_signature(dex: &Dex, proto: u32, is_static: bool) -> ir::Signature {
    let p = &dex.protos[proto as usize];
    let mut sig = ir::Signature::new(CallConv::SystemV);
    if !is_static {
        sig.params.push(AbiParam::new(I64));
    }
    for &t in &p.params {
        sig.params.push(AbiParam::new(abi(ty_of(dex.type_desc(t))).unwrap()));
    }
    if abi(ty_of(dex.type_desc(p.ret))).is_some() {
        sig.returns.push(AbiParam::new(I64));
    }
    sig.returns.push(AbiParam::new(I64));
    sig
}

/// What every method's translation adds to the image: the library names it calls, the string constants, class objects and array payloads it reaches.
#[derive(Default)]
struct Shared {
    imports: Vec<String>,
    strings: Vec<u32>,
    class_objects: Vec<u32>,
    arrays: Vec<Vec<u8>>,
}

impl Shared {
    /// An entry's index in a list, appended if new (linear: a method names a handful, an app a few hundred).
    fn intern<T: PartialEq>(list: &mut Vec<T>, x: T) -> u32 {
        match list.iter().position(|y| *y == x) {
            Some(k) => k as u32,
            None => {
                list.push(x);
                (list.len() - 1) as u32
            }
        }
    }
}

/// One method's translation.
struct Tr<'a, 'f> {
    m: &'a Model<'a>,
    sh: &'a mut Shared,
    b: FunctionBuilder<'f>,
    code: &'a Code,
    /// The method, for refusals.
    method: u32,
    ret: Ty,
    regs: Vec<Variable>,
    /// The last invoke's or filled-new-array's value, for move-result.
    result: Variable,
    /// The caught exception, for move-exception.
    exc: Variable,
    /// The block each leader (a branch target, a handler, the instruction after a branch) starts, by code unit.
    blocks: Vec<Option<Block>>,
    /// One block per catch handler, its parameter the thrown object.
    handlers: Vec<Block>,
    /// The block that returns a thrown object to the caller.
    propagate: Block,
    /// The blocks that raise a well-known exception, one per (handler or none, class id).
    raises: Vec<(Option<usize>, u32, Block)>,
    symbols: Vec<(u32, ir::GlobalValue)>,
    /// Every register's kind on entry to each instruction (refs.rs).
    kinds: Kinds,
    /// The shadow-stack frame, where the method has registers that ever hold a reference: [the previous frame][the slot count][a slot per `kinds.slotted` register].
    frame: Option<ir::StackSlot>,
    /// Objects come from the linked library's collector (`LIB_ALLOC`), else from toka's bump allocator.
    gc: bool,
}

/// A shadow-stack frame's words before its slots: the previous frame, the slot count.
const FRAME_HEAD: i32 = 16;

fn err(dex: &Dex, method: u32, pc: u32, why: impl core::fmt::Display) -> String {
    format!("{} at code unit {pc}: {why}", dex.method_desc(method))
}

impl<'a, 'f> Tr<'a, 'f> {
    fn dex(&self) -> &'a Dex {
        self.m.dex
    }
    fn refuse<T>(&self, pc: u32, why: impl core::fmt::Display) -> Result<T, String> {
        Err(err(self.dex(), self.method, pc, why))
    }

    // ---- registers ----

    /// A register's variable; a register past the method's count is refused (WHY: the number is the bytecode's, untrusted; past `registers` it names nothing).
    fn reg(&self, pc: u32, r: u16) -> Result<Variable, String> {
        match self.regs.get(usize::from(r)) {
            Some(&v) => Ok(v),
            None => self.refuse(pc, format!("register v{r} of {}", self.regs.len())),
        }
    }
    /// A wide value's first register; its pair's second must exist too (WHY: as `reg`, the bytecode names the pair, untrusted).
    fn reg_wide(&self, pc: u32, r: u16) -> Result<Variable, String> {
        if usize::from(r) + 1 >= self.regs.len() {
            return self.refuse(pc, format!("register pair v{r} of {}", self.regs.len()));
        }
        self.reg(pc, r)
    }
    fn get64(&mut self, pc: u32, r: u16) -> Result<Value, String> {
        let v = self.reg(pc, r)?;
        Ok(self.b.use_var(v))
    }
    fn get_wide(&mut self, pc: u32, r: u16) -> Result<Value, String> {
        let v = self.reg_wide(pc, r)?;
        Ok(self.b.use_var(v))
    }
    fn get_i32(&mut self, pc: u32, r: u16) -> Result<Value, String> {
        let v = self.get64(pc, r)?;
        Ok(self.b.ins().ireduce(I32, v))
    }
    fn get_f32(&mut self, pc: u32, r: u16) -> Result<Value, String> {
        let v = self.get_i32(pc, r)?;
        Ok(self.b.ins().bitcast(F32, MemFlagsData::new(), v))
    }
    fn get_f64(&mut self, pc: u32, r: u16) -> Result<Value, String> {
        let v = self.get_wide(pc, r)?;
        Ok(self.b.ins().bitcast(F64, MemFlagsData::new(), v))
    }
    fn set64(&mut self, pc: u32, r: u16, v: Value) -> Result<(), String> {
        let var = self.reg(pc, r)?;
        self.b.def_var(var, v);
        Ok(())
    }
    fn set_wide(&mut self, pc: u32, r: u16, v: Value) -> Result<(), String> {
        let var = self.reg_wide(pc, r)?;
        self.b.def_var(var, v);
        Ok(())
    }
    fn set_i32(&mut self, pc: u32, r: u16, v: Value) -> Result<(), String> {
        let v = self.b.ins().sextend(I64, v);
        self.set64(pc, r, v)
    }
    fn set_f32(&mut self, pc: u32, r: u16, v: Value) -> Result<(), String> {
        let bits = self.b.ins().bitcast(I32, MemFlagsData::new(), v);
        let v = self.b.ins().uextend(I64, bits);
        self.set64(pc, r, v)
    }
    fn set_f64(&mut self, pc: u32, r: u16, v: Value) -> Result<(), String> {
        let v = self.b.ins().bitcast(I64, MemFlagsData::new(), v);
        self.set_wide(pc, r, v)
    }

    /// A value crossing a call, from its register form.
    fn to_abi(&mut self, t: Ty, r: Value) -> Value {
        match t {
            Ty::Int => {
                let v = self.b.ins().ireduce(I32, r);
                self.b.ins().sextend(I64, v)
            }
            Ty::Float => {
                let v = self.b.ins().ireduce(I32, r);
                let f = self.b.ins().bitcast(F32, MemFlagsData::new(), v);
                self.b.ins().fpromote(F64, f)
            }
            Ty::Double => self.b.ins().bitcast(F64, MemFlagsData::new(), r),
            _ => r,
        }
    }
    /// A library member's value as it crosses (`library_signature`: always the 64 bits of an x register) to the type `signature` gives it: a float's or a double's f64 from its bits.
    fn from_library(&mut self, t: Ty, v: Value) -> Value {
        match t {
            Ty::Float | Ty::Double => self.b.ins().bitcast(F64, MemFlagsData::new(), v),
            _ => v,
        }
    }
    /// A value from a call (a parameter, a result), to its register form.
    fn from_abi(&mut self, t: Ty, v: Value) -> Value {
        match t {
            Ty::Int => {
                let v = self.b.ins().ireduce(I32, v);
                self.b.ins().sextend(I64, v)
            }
            Ty::Float => {
                let f = self.b.ins().fdemote(F32, v);
                let bits = self.b.ins().bitcast(I32, MemFlagsData::new(), f);
                self.b.ins().uextend(I64, bits)
            }
            Ty::Double => self.b.ins().bitcast(I64, MemFlagsData::new(), v),
            _ => v,
        }
    }

    // ---- the image's symbols and runtime ----

    fn data_address(&mut self, index: u32) -> Value {
        let gv = match self.symbols.iter().find(|(k, _)| *k == index) {
            Some(&(_, gv)) => gv,
            None => {
                let name = self.b.func.declare_imported_user_function(ir::UserExternalName::new(NS_DATA, index));
                let gv = self.b.func.create_global_value(ir::GlobalValueData::Symbol { name: ir::ExternalName::user(name), offset: ir::immediates::Imm64::new(0), colocated: true, tls: false });
                self.symbols.push((index, gv));
                gv
            }
        };
        self.b.ins().symbol_value(I64, gv)
    }
    fn call_named(&mut self, name: ir::UserExternalName, sig: ir::Signature, args: &[Value]) -> Vec<Value> {
        let sig = self.b.func.import_signature(sig);
        let fname = self.b.func.declare_imported_user_function(name);
        let f = self.b.func.import_function(ir::ExtFuncData { name: ir::ExternalName::user(fname), signature: sig, colocated: true, patchable: false });
        let call = self.b.ins().call(f, args);
        self.b.inst_results(call).to_vec()
    }
    /// An object's `bytes`, zeroed: from the library's collector where the app is linked with it (`quiet` never collects, for the raise blocks, which are no safepoint), else toka's bump.
    fn alloc(&mut self, bytes: Value, quiet: bool) -> Value {
        if self.gc {
            let mut sig = ir::Signature::new(CallConv::SystemV);
            sig.params.push(AbiParam::new(I64));
            sig.returns.push(AbiParam::new(I64));
            let which = if quiet { LIB_ALLOC_QUIET } else { LIB_ALLOC };
            return self.call_named(ir::UserExternalName::new(NS_LIBRARY, which), sig, &[bytes])[0];
        }
        let mut sig = ir::Signature::new(CallConv::Tail);
        sig.params.push(AbiParam::new(I64));
        sig.returns.push(AbiParam::new(I64));
        self.call_named(ir::UserExternalName::new(NS_RUNTIME, RUNTIME_ALLOC), sig, &[bytes])[0]
    }

    // ---- the shadow stack ----

    /// The frame linked in at the method's entry: the previous frame and the slot count stored, every slot zeroed, the frame's address in the top cell.
    fn push_frame(&mut self) {
        let Some(ss) = self.frame else { return };
        let top = self.data_address(DATA_SHADOW_TOP);
        let f = MemFlagsData::trusted();
        let prev = self.b.ins().load(I64, f, top, Offset32::new(0));
        self.b.ins().stack_store(I64, prev, ss, 0);
        let k = self.b.ins().iconst(I64, self.kinds.slotted.len() as i64);
        self.b.ins().stack_store(I64, k, ss, 8);
        let zero = self.b.ins().iconst(I64, 0);
        for s in 0..self.kinds.slotted.len() {
            self.b.ins().stack_store(I64, zero, ss, FRAME_HEAD + 8 * s as i32);
        }
        let at = self.b.ins().stack_addr(I64, ss, 0);
        self.b.ins().store(f, at, top, Offset32::new(0));
    }

    /// The frame unlinked before a return: the previous frame back in the top cell.
    fn pop_frame(&mut self) {
        let Some(ss) = self.frame else { return };
        let top = self.data_address(DATA_SHADOW_TOP);
        let prev = self.b.ins().stack_load(I64, I64, ss, 0);
        self.b.ins().store(MemFlagsData::trusted(), prev, top, Offset32::new(0));
    }

    /// A safepoint at instruction `pc`, before a call that can allocate (and so collect): each slotted register's value stored where it holds a reference (or the null constant) on entry to the instruction, 0 where it does not.
    /// Why this covers every live reference of the method: a collection runs only inside the library's `alloc`, which is called only after a safepoint; between a safepoint and its call no register changes (an instruction writes its result after its call); every reference the method holds is in a Dalvik register at the call (a move-result or a caught exception is moved into one before any call follows, the verifier's rule); and refs.rs gives a register a slot wherever it may hold a reference, so each one is in the frame, and every other slot is 0, a root of nothing.
    fn safepoint(&mut self, pc: u32) {
        let Some(ss) = self.frame else { return };
        // Code no path reaches never runs: its safepoint stores nothing.
        let Some(state) = self.kinds.at[pc as usize].clone() else { return };
        for s in 0..self.kinds.slotted.len() {
            let r = self.kinds.slotted[s];
            let v = if refs::holds_ref(state[r as usize]) { self.b.use_var(self.regs[r as usize]) } else { self.b.ins().iconst(I64, 0) };
            self.b.ins().stack_store(I64, v, ss, FRAME_HEAD + 8 * s as i32);
        }
    }
    fn instance_of(&mut self, obj: Value, class: u32) -> Value {
        let mut sig = ir::Signature::new(CallConv::Tail);
        sig.params.extend([AbiParam::new(I64), AbiParam::new(I64)]);
        sig.returns.push(AbiParam::new(I64));
        let c = self.b.ins().iconst(I64, i64::from(class));
        self.call_named(ir::UserExternalName::new(NS_RUNTIME, RUNTIME_INSTANCE_OF), sig, &[obj, c])[0]
    }
    /// The object's class's (interface, table) pair for `iface`, or 0 where its class does not implement it.
    fn itable_find(&mut self, obj: Value, iface: u32) -> Value {
        let mut sig = ir::Signature::new(CallConv::Tail);
        sig.params.extend([AbiParam::new(I64), AbiParam::new(I64)]);
        sig.returns.push(AbiParam::new(I64));
        let c = self.b.ins().iconst(I64, i64::from(iface));
        self.call_named(ir::UserExternalName::new(NS_RUNTIME, RUNTIME_ITABLE), sig, &[obj, c])[0]
    }
    /// Whether a non-null object's class is `class` or below it: an interface by its class's interface table, a class by its chain.
    fn is_a(&mut self, obj: Value, class: u32) -> Value {
        if self.m.iface[class as usize] {
            let pair = self.itable_find(obj, class);
            let found = self.b.ins().icmp_imm_s(IntCC::NotEqual, pair, 0);
            self.b.ins().uextend(I64, found)
        } else {
            self.instance_of(obj, class)
        }
    }
    fn import(&mut self, name: String) -> ir::UserExternalName {
        ir::UserExternalName::new(NS_IMPORT, Shared::intern(&mut self.sh.imports, name))
    }

    // ---- exceptions ----

    /// The handler covering code unit `pc`, if a try range does.
    fn handler_at(&self, pc: u32) -> Option<usize> {
        self.code.tries.iter().find(|t| t.start <= pc && pc < t.start + t.count).map(|t| t.handler)
    }
    /// Where a throw at `pc` goes: its handler's block, else the return to the caller.
    fn throw_block(&self, pc: u32) -> Block {
        match self.handler_at(pc) {
            Some(h) => self.handlers[h],
            None => self.propagate,
        }
    }
    /// The block that allocates a well-known exception and throws it from `pc`'s place (shared by every site under the same handler).
    fn raise_block(&mut self, pc: u32, class: u32) -> Block {
        let h = self.handler_at(pc);
        if let Some(&(_, _, b)) = self.raises.iter().find(|(x, c, _)| *x == h && *c == class) {
            return b;
        }
        let b = self.b.create_block();
        self.raises.push((h, class, b));
        b
    }
    /// Raise `class` from `pc` when `cond` is true; translation continues in a fresh block.
    fn raise_if(&mut self, pc: u32, cond: Value, class: u32) {
        let raise = self.raise_block(pc, class);
        let ok = self.b.create_block();
        self.b.ins().brif(cond, raise, &[], ok, &[]);
        self.b.switch_to_block(ok);
    }
    /// A NullPointerException for a null receiver, array or monitor (Java's semantics: the reference is the app's, and null is a value it may hold).
    fn null_check(&mut self, pc: u32, v: Value) {
        let null = self.b.ins().icmp_imm_s(IntCC::Equal, v, 0);
        self.raise_if(pc, null, classes::NULL_POINTER);
    }
    /// After a call: a nonzero thrown word goes to `pc`'s handler or up to the caller.
    fn check_thrown(&mut self, pc: u32, thrown: Value) {
        let to = self.throw_block(pc);
        let ok = self.b.create_block();
        self.b.ins().brif(thrown, to, &[thrown.into()], ok, &[]);
        self.b.switch_to_block(ok);
    }
    fn block_at(&self, pc: u32, target: u32) -> Result<Block, String> {
        match self.blocks.get(target as usize).copied().flatten() {
            Some(b) => Ok(b),
            None => self.refuse(pc, format!("no instruction starts at code unit {target}")),
        }
    }

    // ---- the method ----

    fn method_ret(&self) -> Option<ir::Type> {
        abi(self.ret)
    }
    fn zero_ret(&mut self) -> Option<Value> {
        match self.method_ret() {
            Some(F64) => Some(self.b.ins().f64const(ir::immediates::Ieee64::with_bits(0))),
            Some(t) => Some(self.b.ins().iconst(t, 0)),
            None => None,
        }
    }

    fn translate(&mut self, insns: &[Insn]) -> Result<(), String> {
        // The entry block has already jumped to code unit 0.
        let mut filled = true;
        for i in insns {
            let pc = i.at;
            if let Op::Payload { .. } = i.op {
                if !filled {
                    return self.refuse(pc, "execution falls into a payload");
                }
                continue;
            }
            match self.blocks[pc as usize] {
                Some(b) => {
                    if !filled {
                        self.b.ins().jump(b, &[]);
                    }
                    self.b.switch_to_block(b);
                }
                // Code no branch reaches after a return, throw or goto: kept in a block of its own that nothing enters.
                None if filled => {
                    let b = self.b.create_block();
                    self.b.switch_to_block(b);
                }
                None => {}
            }
            filled = self.op(i)?;
        }
        if !filled {
            // The verifier forbids falling off a method's end; were it reached, the process ends here.
            self.b.ins().trap(TRAP_UNREACHABLE);
        }
        Ok(())
    }

    /// Translate one instruction; true when it ended its block (a return, throw, branch or switch).
    fn op(&mut self, i: &Insn) -> Result<bool, String> {
        let pc = i.at;
        let next = pc + i.len;
        match &i.op {
            Op::Nop | Op::Payload { .. } => {}
            Op::Move { dst, src, width } => match width {
                Width::Wide => {
                    let v = self.get_wide(pc, *src)?;
                    self.set_wide(pc, *dst, v)?;
                }
                _ => {
                    let v = self.get64(pc, *src)?;
                    self.set64(pc, *dst, v)?;
                }
            },
            Op::MoveResult { dst, width } => {
                let v = self.b.use_var(self.result);
                if *width == Width::Wide { self.set_wide(pc, *dst, v)? } else { self.set64(pc, *dst, v)? }
            }
            Op::MoveException { dst } => {
                let v = self.b.use_var(self.exc);
                self.set64(pc, *dst, v)?;
            }
            Op::ReturnVoid => {
                if self.ret != Ty::Void {
                    return self.refuse(pc, "return-void in a method that returns a value");
                }
                self.pop_frame();
                let zero = self.b.ins().iconst(I64, 0);
                self.b.ins().return_(&[zero]);
                return Ok(true);
            }
            Op::Return { src, width } => {
                let v = if *width == Width::Wide { self.get_wide(pc, *src)? } else { self.get64(pc, *src)? };
                if self.ret == Ty::Void || wide(self.ret) != (*width == Width::Wide) {
                    return self.refuse(pc, format!("a {width:?} return in a method returning {:?}", self.ret));
                }
                let v = self.to_abi(self.ret, v);
                self.pop_frame();
                let zero = self.b.ins().iconst(I64, 0);
                self.b.ins().return_(&[v, zero]);
                return Ok(true);
            }
            Op::Const { dst, value } => {
                let v = self.b.ins().iconst(I64, i64::from(*value));
                self.set64(pc, *dst, v)?;
            }
            Op::ConstWide { dst, value } => {
                let v = self.b.ins().iconst(I64, *value);
                self.set_wide(pc, *dst, v)?;
            }
            Op::ConstString { dst, string } => {
                if *string as usize >= self.dex().strings.len() {
                    return self.refuse(pc, format!("const-string of string {string}, past the table"));
                }
                let k = Shared::intern(&mut self.sh.strings, *string);
                let v = self.data_address(DATA_STRING | k);
                self.set64(pc, *dst, v)?;
            }
            Op::ConstClass { dst, ty } => {
                let c = self.class_of(pc, *ty)?;
                let k = Shared::intern(&mut self.sh.class_objects, c);
                let v = self.data_address(DATA_CLASS_OBJECT | k);
                self.set64(pc, *dst, v)?;
            }
            // One thread per image today (TOKA.md): a monitor has nothing to exclude, and only its null check is Java's to keep.
            Op::MonitorEnter { reg } | Op::MonitorExit { reg } => {
                let v = self.get64(pc, *reg)?;
                self.null_check(pc, v);
            }
            Op::CheckCast { reg, ty } => {
                let c = self.class_of(pc, *ty)?;
                if c != classes::OBJECT {
                    self.m.testable(c).map_err(|e| err(self.dex(), self.method, pc, e))?;
                    let v = self.get64(pc, *reg)?;
                    let test = self.b.create_block();
                    let done = self.b.create_block();
                    self.b.ins().brif(v, test, &[], done, &[]);
                    self.b.switch_to_block(test);
                    let is = self.is_a(v, c);
                    let not = self.b.ins().icmp_imm_s(IntCC::Equal, is, 0);
                    self.raise_if(pc, not, classes::CLASS_CAST);
                    self.b.ins().jump(done, &[]);
                    self.b.switch_to_block(done);
                }
            }
            Op::InstanceOf { dst, obj, ty } => {
                let c = self.class_of(pc, *ty)?;
                let v = self.get64(pc, *obj)?;
                let r = if c == classes::OBJECT {
                    let nonnull = self.b.ins().icmp_imm_s(IntCC::NotEqual, v, 0);
                    self.b.ins().uextend(I64, nonnull)
                } else {
                    self.m.testable(c).map_err(|e| err(self.dex(), self.method, pc, e))?;
                    let test = self.b.create_block();
                    let done = self.b.create_block();
                    let r = self.b.append_block_param(done, I64);
                    let zero = self.b.ins().iconst(I64, 0);
                    self.b.ins().brif(v, test, &[], done, &[zero.into()]);
                    self.b.switch_to_block(test);
                    let is = self.is_a(v, c);
                    self.b.ins().jump(done, &[is.into()]);
                    self.b.switch_to_block(done);
                    r
                };
                self.set64(pc, *dst, r)?;
            }
            Op::ArrayLength { dst, array } => {
                let a = self.get64(pc, *array)?;
                self.null_check(pc, a);
                let n = self.b.ins().load(I64, MemFlagsData::trusted(), a, Offset32::new(8));
                self.set64(pc, *dst, n)?;
            }
            Op::NewInstance { dst, ty } => {
                let c = self.class_of(pc, *ty)?;
                let size = self.m.instance_size(c).map_err(|e| err(self.dex(), self.method, pc, e))?;
                self.safepoint(pc);
                let obj = self.new_object(c, size, false);
                self.set64(pc, *dst, obj)?;
            }
            Op::NewArray { dst, size, ty } => {
                let c = self.array_class(pc, *ty)?;
                let n = self.get_i32(pc, *size)?;
                let a = self.new_array(pc, c, n);
                self.set64(pc, *dst, a)?;
            }
            Op::FilledNewArray { args, ty } => {
                let c = self.array_class(pc, *ty)?;
                let desc = self.m.classes[c as usize].desc.clone();
                if !matches!(desc.as_bytes()[1], b'I' | b'L' | b'[') {
                    return self.refuse(pc, format!("filled-new-array of {desc} (the format allows int and reference arrays only)"));
                }
                let n = self.b.ins().iconst(I32, args.len() as i64);
                let a = self.new_array(pc, c, n);
                let size = classes::element_size(&desc);
                for (k, &r) in args.iter().enumerate() {
                    let at = Offset32::new((classes::ARRAY_HEADER + size * k as u32) as i32);
                    if size == 4 {
                        let v = self.get_i32(pc, r)?;
                        self.b.ins().store(MemFlagsData::trusted(), v, a, at);
                    } else {
                        let v = self.get64(pc, r)?;
                        self.b.ins().store(MemFlagsData::trusted(), v, a, at);
                    }
                }
                self.b.def_var(self.result, a);
            }
            Op::FillArrayData { array, width, count, data } => {
                let a = self.get64(pc, *array)?;
                self.null_check(pc, a);
                // WHY: the array's length is a runtime value and the payload's count the bytecode's; Java throws ArrayIndexOutOfBoundsException when the payload does not fit, and the copy would otherwise run past the array.
                let len = self.b.ins().load(I64, MemFlagsData::trusted(), a, Offset32::new(8));
                let short = self.b.ins().icmp_imm_u(IntCC::UnsignedLessThan, len, i64::from(*count));
                self.raise_if(pc, short, classes::ARRAY_INDEX);
                let k = Shared::intern(&mut self.sh.arrays, data.clone());
                let src = self.data_address(DATA_ARRAY | k);
                let dst = self.b.ins().iadd_imm_s(a, i64::from(classes::ARRAY_HEADER));
                let n = self.b.ins().iconst(I64, i64::from(*width) * i64::from(*count));
                let mut sig = ir::Signature::new(CallConv::Tail);
                sig.params.extend([AbiParam::new(I64), AbiParam::new(I64), AbiParam::new(I64)]);
                self.call_named(ir::UserExternalName::new(NS_RUNTIME, RUNTIME_MEMMOVE), sig, &[dst, src, n]);
            }
            Op::Throw { reg } => {
                let v = self.get64(pc, *reg)?;
                self.null_check(pc, v);
                let to = self.throw_block(pc);
                self.b.ins().jump(to, &[v.into()]);
                return Ok(true);
            }
            Op::Goto { target } => {
                let b = self.block_at(pc, *target)?;
                self.b.ins().jump(b, &[]);
                return Ok(true);
            }
            Op::PackedSwitch { reg, first_key, targets } => {
                let v = self.get_i32(pc, *reg)?;
                let mut sw = Switch::new();
                for (k, &t) in targets.iter().enumerate() {
                    // The decoder refused a table whose keys pass i32::MAX, so this sum stays an int.
                    let key = first_key + k as i32;
                    sw.set_entry(u128::from(key as u32), self.block_at(pc, t)?);
                }
                let fall = self.block_at(pc, next)?;
                sw.emit(&mut self.b, v, fall);
                return Ok(true);
            }
            Op::SparseSwitch { reg, keys, targets } => {
                let v = self.get_i32(pc, *reg)?;
                let mut sw = Switch::new();
                for (&key, &t) in keys.iter().zip(targets) {
                    sw.set_entry(u128::from(key as u32), self.block_at(pc, t)?);
                }
                let fall = self.block_at(pc, next)?;
                sw.emit(&mut self.b, v, fall);
                return Ok(true);
            }
            Op::Cmp { cmp, dst, a, b } => {
                let (one, zero, minus) = (self.b.ins().iconst(I32, 1), self.b.ins().iconst(I32, 0), self.b.ins().iconst(I32, -1));
                let r = match cmp {
                    Cmp::Long => {
                        let (x, y) = (self.get_wide(pc, *a)?, self.get_wide(pc, *b)?);
                        let gt = self.b.ins().icmp(IntCC::SignedGreaterThan, x, y);
                        let lt = self.b.ins().icmp(IntCC::SignedLessThan, x, y);
                        let low = self.b.ins().select(lt, minus, zero);
                        self.b.ins().select(gt, one, low)
                    }
                    _ => {
                        let (x, y) = match cmp {
                            Cmp::LFloat | Cmp::GFloat => (self.get_f32(pc, *a)?, self.get_f32(pc, *b)?),
                            _ => (self.get_f64(pc, *a)?, self.get_f64(pc, *b)?),
                        };
                        let eq = self.b.ins().fcmp(FloatCC::Equal, x, y);
                        if matches!(cmp, Cmp::LFloat | Cmp::LDouble) {
                            // cmpl: greater is 1, equal 0, less or unordered (a NaN) -1.
                            let rest = self.b.ins().select(eq, zero, minus);
                            let gt = self.b.ins().fcmp(FloatCC::GreaterThan, x, y);
                            self.b.ins().select(gt, one, rest)
                        } else {
                            // cmpg: less is -1, equal 0, greater or unordered 1.
                            let rest = self.b.ins().select(eq, zero, one);
                            let lt = self.b.ins().fcmp(FloatCC::LessThan, x, y);
                            self.b.ins().select(lt, minus, rest)
                        }
                    }
                };
                self.set_i32(pc, *dst, r)?;
            }
            Op::If { cond, a, b, target } => {
                // eq and ne compare all 64 bits (two references, or two ints held sign-extended); the orderings are ints only.
                let c = match cond {
                    Cond::Eq | Cond::Ne => {
                        let (x, y) = (self.get64(pc, *a)?, self.get64(pc, *b)?);
                        self.b.ins().icmp(int_cc(*cond), x, y)
                    }
                    _ => {
                        let (x, y) = (self.get_i32(pc, *a)?, self.get_i32(pc, *b)?);
                        self.b.ins().icmp(int_cc(*cond), x, y)
                    }
                };
                let (t, f) = (self.block_at(pc, *target)?, self.block_at(pc, next)?);
                self.b.ins().brif(c, t, &[], f, &[]);
                return Ok(true);
            }
            Op::IfZ { cond, a, target } => {
                let x = self.get64(pc, *a)?;
                let c = self.b.ins().icmp_imm_s(int_cc(*cond), x, 0);
                let (t, f) = (self.block_at(pc, *target)?, self.block_at(pc, next)?);
                self.b.ins().brif(c, t, &[], f, &[]);
                return Ok(true);
            }
            Op::ArrayGet { kind, dst, array, index } => {
                let at = self.element(pc, *kind, *array, *index)?;
                let f = MemFlagsData::trusted();
                let v = match kind {
                    Kind::Int => self.b.ins().sload32(f, at, Offset32::new(0)),
                    Kind::Wide | Kind::Object => self.b.ins().load(I64, f, at, Offset32::new(0)),
                    Kind::Boolean => self.b.ins().uload8(I64, f, at, Offset32::new(0)),
                    Kind::Byte => self.b.ins().sload8(I64, f, at, Offset32::new(0)),
                    Kind::Char => self.b.ins().uload16(I64, f, at, Offset32::new(0)),
                    Kind::Short => self.b.ins().sload16(I64, f, at, Offset32::new(0)),
                };
                if *kind == Kind::Wide { self.set_wide(pc, *dst, v)? } else { self.set64(pc, *dst, v)? }
            }
            Op::ArrayPut { kind, src, array, index } => {
                let at = self.element(pc, *kind, *array, *index)?;
                let v = if *kind == Kind::Wide { self.get_wide(pc, *src)? } else { self.get64(pc, *src)? };
                let f = MemFlagsData::trusted();
                match kind {
                    Kind::Int => self.b.ins().istore32(f, v, at, Offset32::new(0)),
                    Kind::Wide | Kind::Object => self.b.ins().store(f, v, at, Offset32::new(0)),
                    Kind::Boolean | Kind::Byte => self.b.ins().istore8(f, v, at, Offset32::new(0)),
                    Kind::Char | Kind::Short => self.b.ins().istore16(f, v, at, Offset32::new(0)),
                };
            }
            Op::InstanceGet { kind, dst, obj, field } => {
                let off = self.instance_field(pc, *field)?;
                let o = self.get64(pc, *obj)?;
                self.null_check(pc, o);
                let v = self.b.ins().load(I64, MemFlagsData::trusted(), o, Offset32::new(off as i32));
                if *kind == Kind::Wide { self.set_wide(pc, *dst, v)? } else { self.set64(pc, *dst, v)? }
            }
            Op::InstancePut { kind, src, obj, field } => {
                let off = self.instance_field(pc, *field)?;
                let v = if *kind == Kind::Wide { self.get_wide(pc, *src)? } else { self.get64(pc, *src)? };
                let o = self.get64(pc, *obj)?;
                self.null_check(pc, o);
                self.b.ins().store(MemFlagsData::trusted(), v, o, Offset32::new(off as i32));
            }
            Op::StaticGet { kind, dst, field } => {
                let v = match self.m.resolve_field(*field, true).map_err(|e| err(self.dex(), self.method, pc, e))? {
                    FieldTarget::Static(slot) => {
                        let area = self.data_address(DATA_STATICS);
                        self.b.ins().load(I64, MemFlagsData::trusted(), area, Offset32::new((classes::FIELD * slot) as i32))
                    }
                    // A library static: a getter the library provides (its class may need initialising first), returning the value and the thrown word.
                    FieldTarget::Library { import, .. } => {
                        // A field's type is never void (the parser refuses one), so it has an ABI type.
                        let t = ty_of(self.dex().type_desc(self.dex().fields[*field as usize].ty));
                        let mut sig = ir::Signature::new(CallConv::SystemV);
                        sig.returns.extend([AbiParam::new(I64), AbiParam::new(I64)]);
                        let name = self.import(import);
                        self.safepoint(pc);
                        let r = self.call_named(name, sig, &[]);
                        self.check_thrown(pc, r[1]);
                        let v = self.from_library(t, r[0]);
                        self.from_abi(t, v)
                    }
                    FieldTarget::Instance(_) => unreachable!(),
                };
                if *kind == Kind::Wide { self.set_wide(pc, *dst, v)? } else { self.set64(pc, *dst, v)? }
            }
            Op::StaticPut { kind, src, field } => match self.m.resolve_field(*field, true).map_err(|e| err(self.dex(), self.method, pc, e))? {
                FieldTarget::Static(slot) => {
                    let v = if *kind == Kind::Wide { self.get_wide(pc, *src)? } else { self.get64(pc, *src)? };
                    let area = self.data_address(DATA_STATICS);
                    self.b.ins().store(MemFlagsData::trusted(), v, area, Offset32::new((classes::FIELD * slot) as i32));
                }
                FieldTarget::Library { import, .. } => return self.refuse(pc, format!("sput to {import}, a library static (setters come with the library)")),
                FieldTarget::Instance(_) => unreachable!(),
            },
            Op::Invoke { kind, method, args } => self.invoke(pc, *kind, *method, args)?,
            Op::Unary { op, dst, src } => self.unary(pc, *op, *dst, *src)?,
            Op::Binary { op, num, dst, a, b } => self.binary(pc, *op, *num, *dst, *a, Operand::Reg(*b))?,
            Op::BinaryLit { op, dst, a, lit } => self.binary(pc, *op, Num::Int, *dst, *a, Operand::Lit(*lit))?,
        }
        Ok(false)
    }

    fn class_of(&self, pc: u32, ty: u32) -> Result<u32, String> {
        match self.dex().types.get(ty as usize).map(|_| self.m.class_of_type(ty)) {
            Some(c) if c != 0 => Ok(c),
            _ => self.refuse(pc, format!("type {ty} is not a class or array type in the table")),
        }
    }
    fn array_class(&self, pc: u32, ty: u32) -> Result<u32, String> {
        let c = self.class_of(pc, ty)?;
        match self.m.classes[c as usize].kind {
            ClassKind::Array(_) => Ok(c),
            _ => self.refuse(pc, format!("{} is not an array type", self.m.classes[c as usize].desc)),
        }
    }
    /// A new object of `class`: allocated (`quiet` from a raise block, never collecting; else after the caller's safepoint), its class id stored.
    fn new_object(&mut self, class: u32, size: u32, quiet: bool) -> Value {
        let n = self.b.ins().iconst(I64, i64::from(size));
        let obj = self.alloc(n, quiet);
        let id = self.b.ins().iconst(I64, i64::from(class));
        self.b.ins().store(MemFlagsData::trusted(), id, obj, Offset32::new(0));
        obj
    }
    /// A new array of `n` elements (an i32): a negative count raises NegativeArraySizeException (WHY: the count is the app's value, and Java's semantics demand the exception; unchecked, it would size the allocation from a wrapped length).
    fn new_array(&mut self, pc: u32, class: u32, n: Value) -> Value {
        let negative = self.b.ins().icmp_imm_s(IntCC::SignedLessThan, n, 0);
        self.raise_if(pc, negative, classes::NEGATIVE_SIZE);
        let size = match self.m.classes[class as usize].kind {
            ClassKind::Array(s) => s,
            _ => unreachable!(),
        };
        let n64 = self.b.ins().sextend(I64, n);
        let body = self.b.ins().imul_imm_s(n64, i64::from(size));
        let bytes = self.b.ins().iadd_imm_s(body, i64::from(classes::ARRAY_HEADER));
        self.safepoint(pc);
        let a = self.alloc(bytes, false);
        let id = self.b.ins().iconst(I64, i64::from(class));
        self.b.ins().store(MemFlagsData::trusted(), id, a, Offset32::new(0));
        self.b.ins().store(MemFlagsData::trusted(), n64, a, Offset32::new(8));
        a
    }
    /// An element's address, after the null check and the bounds check.
    /// WHY the bounds check: the index is the app's value; Java's semantics demand an ArrayIndexOutOfBoundsException for one outside the array, and unchecked the access would land on whatever lies past it (masking keeps it in the arc, not in the array).
    /// PROOF it is needed: `aget v2, v3, v0` in PadView.onDraw indexes a float[] taken from the ArrayList, whose length nothing in the bytecode bounds.
    fn element(&mut self, pc: u32, kind: Kind, array: u16, index: u16) -> Result<Value, String> {
        let a = self.get64(pc, array)?;
        let i = self.get_i32(pc, index)?;
        self.null_check(pc, a);
        let len = self.b.ins().load(I64, MemFlagsData::trusted(), a, Offset32::new(8));
        // A negative index, sign-extended, compares as a huge unsigned one: one test covers both ends.
        let i64v = self.b.ins().sextend(I64, i);
        let out = self.b.ins().icmp(IntCC::UnsignedGreaterThanOrEqual, i64v, len);
        self.raise_if(pc, out, classes::ARRAY_INDEX);
        let size: i64 = match kind {
            Kind::Int => 4,
            Kind::Wide | Kind::Object => 8,
            Kind::Boolean | Kind::Byte => 1,
            Kind::Char | Kind::Short => 2,
        };
        let scaled = self.b.ins().ishl_imm_u(i64v, size.trailing_zeros() as i64);
        let base = self.b.ins().iadd(a, scaled);
        Ok(self.b.ins().iadd_imm_s(base, i64::from(classes::ARRAY_HEADER)))
    }
    fn instance_field(&self, pc: u32, field: u32) -> Result<u32, String> {
        if field as usize >= self.dex().fields.len() {
            return self.refuse(pc, format!("field {field}, past the table"));
        }
        match self.m.resolve_field(field, false).map_err(|e| err(self.dex(), self.method, pc, e))? {
            FieldTarget::Instance(off) => Ok(off),
            FieldTarget::Library { import, .. } => self.refuse(pc, format!("{import}: a library class's instance field (its layout is the library's, a later stage)")),
            FieldTarget::Static(_) => unreachable!(),
        }
    }

    fn invoke(&mut self, pc: u32, kind: Invoke, method: u32, args: &[u16]) -> Result<(), String> {
        if method as usize >= self.dex().methods.len() {
            return self.refuse(pc, format!("method {method}, past the table"));
        }
        let dex = self.dex();
        let id = dex.methods[method as usize];
        let is_static = kind == Invoke::Static;
        let mut vals = vec![];
        let mut k = 0;
        if !is_static {
            let Some(&r) = args.first() else { return self.refuse(pc, "an instance call with no receiver") };
            vals.push(self.get64(pc, r)?);
            k = 1;
        }
        for &t in &dex.protos[id.proto as usize].params {
            let ty = ty_of(dex.type_desc(t));
            let Some(&r) = args.get(k) else { return self.refuse(pc, format!("{} takes more arguments than the call passes", dex.method_desc(method))) };
            let v = if wide(ty) { self.get_wide(pc, r)? } else { self.get64(pc, r)? };
            vals.push(self.to_abi(ty, v));
            k += if wide(ty) { 2 } else { 1 };
        }
        if k != args.len() {
            return self.refuse(pc, format!("{} passed {} argument registers for {k}", dex.method_desc(method), args.len()));
        }
        if !is_static {
            self.null_check(pc, vals[0]);
        }
        self.safepoint(pc);
        let sig = signature(dex, id.proto, is_static);
        let ret = ty_of(dex.type_desc(dex.protos[id.proto as usize].ret));
        if kind == Invoke::Interface {
            let results = self.invoke_interface(pc, method, sig, &vals)?;
            let thrown = *results.last().unwrap();
            self.check_thrown(pc, thrown);
            if ret != Ty::Void {
                let v = self.from_abi(ret, results[0]);
                self.b.def_var(self.result, v);
            }
            return Ok(());
        }
        let target = self.m.resolve_method(method).map_err(|e| err(dex, self.method, pc, e))?;
        let results = match target {
            MethodTarget::App { method: m, is_static: s, slot } => {
                if s != is_static {
                    return self.refuse(pc, format!("{kind:?} call of {}, which is {}static", dex.method_desc(m), if s { "" } else { "not " }));
                }
                match (kind, slot) {
                    (Invoke::Virtual, Some(slot)) => {
                        // The receiver's class id, its class table entry, its vtable, the slot: an offset from the class table to the method.
                        let table = self.data_address(DATA_CLASSES);
                        let f = MemFlagsData::trusted();
                        // The class id is the header's low 32 bits (its bit 32 the collector's mark, set only while a collection runs).
                        let id = self.b.ins().uload32(f, vals[0], Offset32::new(0));
                        let at = self.b.ins().imul_imm_s(id, i64::from(classes::CLASS_ENTRY));
                        let entry = self.b.ins().iadd(table, at);
                        let vt = self.b.ins().sload32(f, entry, Offset32::new(4));
                        let vt = self.b.ins().iadd(table, vt);
                        let rel = self.b.ins().sload32(f, vt, Offset32::new(4 * slot as i32));
                        let callee = self.b.ins().iadd(table, rel);
                        let sig = self.b.func.import_signature(sig);
                        let call = self.b.ins().call_indirect(sig, callee, &vals);
                        self.b.inst_results(call).to_vec()
                    }
                    _ => self.call_named(ir::UserExternalName::new(NS_FUNC, m), sig, &vals),
                }
            }
            MethodTarget::Library { import, .. } => {
                if kind == Invoke::Virtual {
                    let over = self.m.app_overrides(method);
                    if !over.is_empty() {
                        return self.refuse(pc, format!("a virtual call of {import}, which the app overrides ({}): reaching both needs the library's dispatch, a later stage", over.join(", ")));
                    }
                }
                let name = self.import(import);
                let sig = library_signature(dex, id.proto, is_static);
                let mut r = self.call_named(name, sig, &vals);
                if ret != Ty::Void {
                    r[0] = self.from_library(ret, r[0]);
                }
                r
            }
        };
        let thrown = *results.last().unwrap();
        self.check_thrown(pc, thrown);
        if ret != Ty::Void {
            let v = self.from_abi(ret, results[0]);
            self.b.def_var(self.result, v);
        }
        Ok(())
    }

    /// An interface call: the receiver's class's table for the interface (its (interface, table) pair, found by `itable_find`), the selector's slot in it, an offset from the class table to the method (an app method, or a thunk to a library member); a class that does not implement the interface raises IncompatibleClassChangeError, as Java's does.
    fn invoke_interface(&mut self, pc: u32, method: u32, sig: ir::Signature, vals: &[Value]) -> Result<Vec<Value>, String> {
        let dex = self.dex();
        let id = dex.methods[method as usize];
        let i = self.m.class_of_type(id.class);
        if i == 0 || !self.m.iface[i as usize] {
            return self.refuse(pc, format!("invoke-interface of {}, whose class is no interface", dex.method_desc(method)));
        }
        let key = format!("{}{}", dex.string(id.name), dex.proto_desc(id.proto));
        // Every method reference of an interface is one of its selectors (classes.rs `interfaces`).
        let sel = self.m.selectors[i as usize].iter().position(|(k, _)| *k == key).unwrap();
        let pair = self.itable_find(vals[0], i);
        let none = self.b.ins().icmp_imm_s(IntCC::Equal, pair, 0);
        self.raise_if(pc, none, classes::INCOMPATIBLE_CLASS_CHANGE);
        let f = MemFlagsData::trusted();
        let table = self.data_address(DATA_CLASSES);
        let at = self.b.ins().sload32(f, pair, Offset32::new(4));
        let methods = self.b.ins().iadd(table, at);
        let rel = self.b.ins().sload32(f, methods, Offset32::new(4 * sel as i32));
        let callee = self.b.ins().iadd(table, rel);
        let sig = self.b.func.import_signature(sig);
        let call = self.b.ins().call_indirect(sig, callee, vals);
        Ok(self.b.inst_results(call).to_vec())
    }

    fn unary(&mut self, pc: u32, op: UnOp, dst: u16, src: u16) -> Result<(), String> {
        use UnOp::*;
        match op {
            NegInt | NotInt | IntToByte | IntToChar | IntToShort => {
                let x = self.get_i32(pc, src)?;
                let v = match op {
                    NegInt => self.b.ins().ineg(x),
                    NotInt => self.b.ins().bnot(x),
                    IntToByte => {
                        let n = self.b.ins().ireduce(I8, x);
                        self.b.ins().sextend(I32, n)
                    }
                    IntToChar => {
                        let n = self.b.ins().ireduce(I16, x);
                        self.b.ins().uextend(I32, n)
                    }
                    _ => {
                        let n = self.b.ins().ireduce(I16, x);
                        self.b.ins().sextend(I32, n)
                    }
                };
                self.set_i32(pc, dst, v)
            }
            NegLong | NotLong => {
                let x = self.get_wide(pc, src)?;
                let v = if op == NegLong { self.b.ins().ineg(x) } else { self.b.ins().bnot(x) };
                self.set_wide(pc, dst, v)
            }
            NegFloat => {
                let x = self.get_f32(pc, src)?;
                let v = self.b.ins().fneg(x);
                self.set_f32(pc, dst, v)
            }
            NegDouble => {
                let x = self.get_f64(pc, src)?;
                let v = self.b.ins().fneg(x);
                self.set_f64(pc, dst, v)
            }
            IntToLong => {
                let x = self.get_i32(pc, src)?;
                let v = self.b.ins().sextend(I64, x);
                self.set_wide(pc, dst, v)
            }
            IntToFloat | IntToDouble => {
                let x = self.get_i32(pc, src)?;
                if op == IntToFloat {
                    let v = self.b.ins().fcvt_from_sint(F32, x);
                    self.set_f32(pc, dst, v)
                } else {
                    let v = self.b.ins().fcvt_from_sint(F64, x);
                    self.set_f64(pc, dst, v)
                }
            }
            LongToInt => {
                let x = self.get_wide(pc, src)?;
                let v = self.b.ins().ireduce(I32, x);
                self.set_i32(pc, dst, v)
            }
            LongToFloat | LongToDouble => {
                let x = self.get_wide(pc, src)?;
                if op == LongToFloat {
                    let v = self.b.ins().fcvt_from_sint(F32, x);
                    self.set_f32(pc, dst, v)
                } else {
                    let v = self.b.ins().fcvt_from_sint(F64, x);
                    self.set_f64(pc, dst, v)
                }
            }
            // Java's float-to-integer conversions saturate and take a NaN to 0: Cranelift's `_sat` forms, exactly.
            FloatToInt | FloatToLong | FloatToDouble => {
                let x = self.get_f32(pc, src)?;
                match op {
                    FloatToInt => {
                        let v = self.b.ins().fcvt_to_sint_sat(I32, x);
                        self.set_i32(pc, dst, v)
                    }
                    FloatToLong => {
                        let v = self.b.ins().fcvt_to_sint_sat(I64, x);
                        self.set_wide(pc, dst, v)
                    }
                    _ => {
                        let v = self.b.ins().fpromote(F64, x);
                        self.set_f64(pc, dst, v)
                    }
                }
            }
            DoubleToInt | DoubleToLong | DoubleToFloat => {
                let x = self.get_f64(pc, src)?;
                match op {
                    DoubleToInt => {
                        let v = self.b.ins().fcvt_to_sint_sat(I32, x);
                        self.set_i32(pc, dst, v)
                    }
                    DoubleToLong => {
                        let v = self.b.ins().fcvt_to_sint_sat(I64, x);
                        self.set_wide(pc, dst, v)
                    }
                    _ => {
                        let v = self.b.ins().fdemote(F32, x);
                        self.set_f32(pc, dst, v)
                    }
                }
            }
        }
    }

    fn binary(&mut self, pc: u32, op: BinOp, num: Num, dst: u16, a: u16, b: Operand) -> Result<(), String> {
        match num {
            Num::Int | Num::Long => {
                let ty = if num == Num::Int { I32 } else { I64 };
                let x = if num == Num::Int { self.get_i32(pc, a)? } else { self.get_wide(pc, a)? };
                let y = match b {
                    Operand::Lit(l) => self.b.ins().iconst(ty, i64::from(l)),
                    // A long shift's amount is an int register; the others take a long.
                    Operand::Reg(r) if num == Num::Long && matches!(op, BinOp::Shl | BinOp::Shr | BinOp::Ushr) => self.get_i32(pc, r)?,
                    Operand::Reg(r) if num == Num::Long => self.get_wide(pc, r)?,
                    Operand::Reg(r) => self.get_i32(pc, r)?,
                };
                // Cranelift's shifts take the amount modulo the width, as Java's do (the low 5 bits for an int, 6 for a long).
                let v = match op {
                    BinOp::Add => self.b.ins().iadd(x, y),
                    BinOp::Sub => self.b.ins().isub(x, y),
                    BinOp::RSub => self.b.ins().isub(y, x),
                    BinOp::Mul => self.b.ins().imul(x, y),
                    BinOp::And => self.b.ins().band(x, y),
                    BinOp::Or => self.b.ins().bor(x, y),
                    BinOp::Xor => self.b.ins().bxor(x, y),
                    BinOp::Shl => self.b.ins().ishl(x, y),
                    BinOp::Shr => self.b.ins().sshr(x, y),
                    BinOp::Ushr => self.b.ins().ushr(x, y),
                    BinOp::Div | BinOp::Rem => {
                        // WHY the zero test: Java's integer division by zero throws ArithmeticException, and Cranelift's sdiv would trap (the process ends) where Java's code may catch it.
                        let zero = self.b.ins().icmp_imm_s(IntCC::Equal, y, 0);
                        self.raise_if(pc, zero, classes::ARITHMETIC);
                        // WHY the -1 test: MIN / -1 overflows, which Java defines (MIN, remainder 0) and Cranelift's sdiv traps on; dividing by 1 in its place and negating gives Java's answer.
                        let minus = self.b.ins().icmp_imm_s(IntCC::Equal, y, -1);
                        let one = self.b.ins().iconst(ty, 1);
                        let safe = self.b.ins().select(minus, one, y);
                        if op == BinOp::Div {
                            let q = self.b.ins().sdiv(x, safe);
                            let neg = self.b.ins().ineg(x);
                            self.b.ins().select(minus, neg, q)
                        } else {
                            let r = self.b.ins().srem(x, safe);
                            let z = self.b.ins().iconst(ty, 0);
                            self.b.ins().select(minus, z, r)
                        }
                    }
                };
                if num == Num::Int { self.set_i32(pc, dst, v) } else { self.set_wide(pc, dst, v) }
            }
            Num::Float | Num::Double => {
                let Operand::Reg(r) = b else { unreachable!() };
                let single = num == Num::Float;
                let (x, y) = if single { (self.get_f32(pc, a)?, self.get_f32(pc, r)?) } else { (self.get_f64(pc, a)?, self.get_f64(pc, r)?) };
                let v = match op {
                    BinOp::Add => self.b.ins().fadd(x, y),
                    BinOp::Sub => self.b.ins().fsub(x, y),
                    BinOp::Mul => self.b.ins().fmul(x, y),
                    BinOp::Div => self.b.ins().fdiv(x, y),
                    _ => return self.refuse(pc, format!("{op:?} on a {num:?} (Java's floating remainder is an exact fmod, which the runtime does not have yet)")),
                };
                if single { self.set_f32(pc, dst, v) } else { self.set_f64(pc, dst, v) }
            }
        }
    }

    /// The blocks made on demand: each well-known raise (allocate the exception, then throw it), each handler (its catches in order, then the catch-all or up to the caller), and the return of a thrown object.
    fn finish_exceptions(&mut self) -> Result<(), String> {
        let mut k = 0;
        while k < self.raises.len() {
            let (h, class, block) = self.raises[k];
            self.b.switch_to_block(block);
            let size = self.m.classes[class as usize].size;
            let obj = self.new_object(class, size, true);
            let to = match h {
                Some(h) => self.handlers[h],
                None => self.propagate,
            };
            self.b.ins().jump(to, &[obj.into()]);
            k += 1;
        }
        for h in 0..self.handlers.len() {
            let block = self.handlers[h];
            self.b.switch_to_block(block);
            let exc = self.b.block_params(block)[0];
            let handler = self.code.handlers[h].clone();
            let pc = handler.offset;
            let mut caught = false;
            for (ty, addr) in handler.catches {
                let target = self.block_at(pc, addr)?;
                let c = self.class_of(pc, ty)?;
                if c == classes::OBJECT || c == classes::THROWABLE {
                    self.b.def_var(self.exc, exc);
                    self.b.ins().jump(target, &[]);
                    caught = true;
                    break;
                }
                self.m.testable(c).map_err(|e| err(self.dex(), self.method, pc, e))?;
                let is = self.instance_of(exc, c);
                let hit = self.b.create_block();
                let miss = self.b.create_block();
                self.b.ins().brif(is, hit, &[], miss, &[]);
                self.b.switch_to_block(hit);
                self.b.def_var(self.exc, exc);
                self.b.ins().jump(target, &[]);
                self.b.switch_to_block(miss);
            }
            if !caught {
                match handler.catch_all {
                    Some(addr) => {
                        let target = self.block_at(pc, addr)?;
                        self.b.def_var(self.exc, exc);
                        self.b.ins().jump(target, &[]);
                    }
                    None => {
                        self.b.ins().jump(self.propagate, &[exc.into()]);
                    }
                }
            }
        }
        self.b.switch_to_block(self.propagate);
        let exc = self.b.block_params(self.propagate)[0];
        let mut rets = vec![];
        if let Some(z) = self.zero_ret() {
            rets.push(z);
        }
        rets.push(exc);
        self.pop_frame();
        self.b.ins().return_(&rets);
        Ok(())
    }
}

/// A binary operation's second operand: a register, or a literal (the /lit8 and /lit16 forms).
#[derive(Clone, Copy)]
enum Operand {
    Reg(u16),
    Lit(i32),
}

fn int_cc(c: Cond) -> IntCC {
    match c {
        Cond::Eq => IntCC::Equal,
        Cond::Ne => IntCC::NotEqual,
        Cond::Lt => IntCC::SignedLessThan,
        Cond::Ge => IntCC::SignedGreaterThanOrEqual,
        Cond::Gt => IntCC::SignedGreaterThan,
        Cond::Le => IntCC::SignedLessThanOrEqual,
    }
}

/// One method with code to a Cranelift function named `NS_FUNC` and its method_ids index.
fn translate_method(m: &Model, sh: &mut Shared, em: &EncodedMethod, gc: bool, config: TargetFrontendConfig) -> Result<ir::Function, String> {
    let dex = m.dex;
    let code = em.code.as_ref().unwrap();
    let id = dex.methods[em.method as usize];
    let is_static = em.access & ACC_STATIC != 0;
    let insns = insn::decode(&code.insns).map_err(|e| format!("{}: {}", dex.method_desc(em.method), e.why))?;
    let name = ir::UserExternalName::new(NS_FUNC, em.method);
    let mut func = ir::Function::with_name_signature(ir::UserFuncName::User(name), signature(dex, id.proto, is_static));
    let mut ctx = FunctionBuilderContext::new();
    let mut b = FunctionBuilder::new(&mut func, &mut ctx);

    // Leaders: the start, every branch and switch target, the instruction after a conditional branch or switch, every handler's address.
    let n = code.insns.len();
    let mut leader = vec![false; n + 1];
    leader[0] = true;
    for i in &insns {
        for t in i.op.targets() {
            leader[t as usize] = true;
        }
        if matches!(i.op, Op::If { .. } | Op::IfZ { .. } | Op::PackedSwitch { .. } | Op::SparseSwitch { .. }) {
            leader[(i.at + i.len) as usize] = true;
        }
    }
    for h in &code.handlers {
        for &a in h.catches.iter().map(|(_, a)| a).chain(&h.catch_all) {
            // WHY: a handler's address is the file's claim; one outside the method is refused here, and `block_at` refuses one that starts no instruction.
            if a as usize >= n {
                return Err(err(dex, em.method, 0, format!("a catch at code unit {a}, past the method's {n}")));
            }
            leader[a as usize] = true;
        }
    }
    let mut blocks = vec![None; n + 1];
    for i in &insns {
        if leader[i.at as usize] && !matches!(i.op, Op::Payload { .. }) {
            blocks[i.at as usize] = Some(b.create_block());
        }
    }
    // A conditional branch or switch as the last instruction would fall past the end: the verifier forbids it.
    if leader[n] {
        return Err(err(dex, em.method, n as u32, "a conditional branch or switch falls off the method's end"));
    }

    let entry = b.create_block();
    b.append_block_params_for_function_params(entry);
    b.switch_to_block(entry);
    let regs: Vec<Variable> = (0..code.registers).map(|_| b.declare_var(I64)).collect();
    let result = b.declare_var(I64);
    let exc = b.declare_var(I64);
    let zero = b.ins().iconst(I64, 0);
    for &v in regs.iter().chain([&result, &exc]) {
        b.def_var(v, zero);
    }
    let handlers: Vec<Block> = code
        .handlers
        .iter()
        .map(|_| {
            let h = b.create_block();
            b.append_block_param(h, I64);
            h
        })
        .collect();
    let propagate = b.create_block();
    b.append_block_param(propagate, I64);
    let ret = ty_of(dex.type_desc(dex.protos[id.proto as usize].ret));
    let kinds = refs::analyse(m, code, &insns, id.proto, is_static, &dex.method_desc(em.method))?;
    let frame = if kinds.slotted.is_empty() {
        None
    } else {
        let bytes = FRAME_HEAD as u32 + 8 * kinds.slotted.len() as u32;
        Some(b.create_sized_stack_slot(ir::StackSlotData::new(ir::StackSlotKind::ExplicitSlot, bytes, 3)))
    };
    let mut t = Tr { m, sh, b, code, method: em.method, ret, regs, result, exc, blocks, handlers, propagate, raises: vec![], symbols: vec![], kinds, frame, gc };
    t.push_frame();

    // The ins are the last registers: the receiver, then each parameter (a wide one takes two).
    let params: Vec<Value> = t.b.block_params(entry).to_vec();
    let mut r = code.registers - code.ins;
    let mut p = 0;
    if !is_static {
        let v = params[0];
        t.set64(0, r, v)?;
        r += 1;
        p = 1;
    }
    for &ty in &dex.protos[id.proto as usize].params {
        let ty = ty_of(dex.type_desc(ty));
        if r >= code.registers {
            return Err(err(dex, em.method, 0, format!("{} ins hold fewer words than the proto's parameters", code.ins)));
        }
        let v = t.from_abi(ty, params[p]);
        if wide(ty) { t.set_wide(0, r, v)? } else { t.set64(0, r, v)? }
        r += if wide(ty) { 2 } else { 1 };
        p += 1;
    }
    if r != code.registers {
        return Err(err(dex, em.method, 0, format!("{} ins for parameters of {} words", code.ins, code.ins - (code.registers - r))));
    }
    let first = t.blocks[0].unwrap();
    t.b.ins().jump(first, &[]);
    t.translate(&insns)?;
    t.finish_exceptions()?;
    t.b.seal_all_blocks();
    t.b.finalize(config);
    Ok(func)
}

/// `ferros.alloc(bytes) -> address`: the heap's bump allocator, every object 8-aligned and zeroed (the heap is the image's zeroed tail, and nothing is handed back until the collector comes).
/// WHY the reserve test: past the reserve the bump would hand out addresses past the heap, where masking wraps them inside the arc onto the image itself; Java's objects must never overlap, so running out is a trap (a clear refusal).
/// PROOF it is needed: the pad allocates a float[4] per touch move and frees nothing, so a long enough scribble reaches any reserve.
fn alloc_function(reserve_log2: u32, config: TargetFrontendConfig) -> ir::Function {
    let name = ir::UserExternalName::new(NS_RUNTIME, RUNTIME_ALLOC);
    let mut sig = ir::Signature::new(CallConv::Tail);
    sig.params.push(AbiParam::new(I64));
    sig.returns.push(AbiParam::new(I64));
    let mut func = ir::Function::with_name_signature(ir::UserFuncName::User(name), sig);
    let mut ctx = FunctionBuilderContext::new();
    let mut b = FunctionBuilder::new(&mut func, &mut ctx);
    let entry = b.create_block();
    b.append_block_params_for_function_params(entry);
    b.switch_to_block(entry);
    let n = b.block_params(entry)[0];
    let sym = |b: &mut FunctionBuilder, index: u32| {
        let name = b.func.declare_imported_user_function(ir::UserExternalName::new(NS_DATA, index));
        let gv = b.func.create_global_value(ir::GlobalValueData::Symbol { name: ir::ExternalName::user(name), offset: ir::immediates::Imm64::new(0), colocated: true, tls: false });
        b.ins().symbol_value(I64, gv)
    };
    let cell = sym(&mut b, DATA_HEAP_NEXT);
    let f = MemFlagsData::trusted();
    let off = b.ins().load(I64, f, cell, Offset32::new(0));
    let up = b.ins().iadd_imm_s(n, 7);
    let n8 = b.ins().band_imm_s(up, -8);
    let next = b.ins().iadd(off, n8);
    let over = b.ins().icmp_imm_u(IntCC::UnsignedGreaterThan, next, 1i64 << reserve_log2);
    b.ins().trapnz(over, TRAP_HEAP_EXHAUSTED);
    b.ins().store(f, next, cell, Offset32::new(0));
    let heap = sym(&mut b, DATA_HEAP);
    let at = b.ins().iadd(heap, off);
    b.ins().return_(&[at]);
    b.seal_all_blocks();
    b.finalize(config);
    func
}

/// `instance_of(object, class) -> 0 or 1`: up the object's superclass chain in the class table until the class, or 0 (no superclass, or a library class's unknown one).
fn instance_of_function(config: TargetFrontendConfig) -> ir::Function {
    let name = ir::UserExternalName::new(NS_RUNTIME, RUNTIME_INSTANCE_OF);
    let mut sig = ir::Signature::new(CallConv::Tail);
    sig.params.extend([AbiParam::new(I64), AbiParam::new(I64)]);
    sig.returns.push(AbiParam::new(I64));
    let mut func = ir::Function::with_name_signature(ir::UserFuncName::User(name), sig);
    let mut ctx = FunctionBuilderContext::new();
    let mut b = FunctionBuilder::new(&mut func, &mut ctx);
    let f = MemFlagsData::trusted();
    let entry = b.create_block();
    let head = b.create_block();
    let check = b.create_block();
    let up = b.create_block();
    let yes = b.create_block();
    let no = b.create_block();
    b.append_block_params_for_function_params(entry);
    let id = b.append_block_param(head, I64);
    b.switch_to_block(entry);
    let (obj, want) = (b.block_params(entry)[0], b.block_params(entry)[1]);
    // The header's low 32 bits: the class id, without the collector's mark.
    let first = b.ins().uload32(f, obj, Offset32::new(0));
    b.ins().jump(head, &[first.into()]);
    b.switch_to_block(head);
    let hit = b.ins().icmp(IntCC::Equal, id, want);
    b.ins().brif(hit, yes, &[], check, &[]);
    b.switch_to_block(check);
    let end = b.ins().icmp_imm_s(IntCC::Equal, id, 0);
    b.ins().brif(end, no, &[], up, &[]);
    b.switch_to_block(up);
    let name = b.func.declare_imported_user_function(ir::UserExternalName::new(NS_DATA, DATA_CLASSES));
    let gv = b.func.create_global_value(ir::GlobalValueData::Symbol { name: ir::ExternalName::user(name), offset: ir::immediates::Imm64::new(0), colocated: true, tls: false });
    let table = b.ins().symbol_value(I64, gv);
    let at = b.ins().imul_imm_s(id, i64::from(classes::CLASS_ENTRY));
    let entry_at = b.ins().iadd(table, at);
    let sup = b.ins().uload32(f, entry_at, Offset32::new(0));
    b.ins().jump(head, &[sup.into()]);
    b.switch_to_block(yes);
    let one = b.ins().iconst(I64, 1);
    b.ins().return_(&[one]);
    b.switch_to_block(no);
    let zero = b.ins().iconst(I64, 0);
    b.ins().return_(&[zero]);
    b.seal_all_blocks();
    b.finalize(config);
    func
}

/// `itable_find(object, interface) -> pair or 0`: the object's class's interface table ([count u32][0 u32] then each (interface u32, table i32 from the class table) pair), searched for the interface; 0 where the class has no table or the interface is not in it.
fn itable_find_function(config: TargetFrontendConfig) -> ir::Function {
    let name = ir::UserExternalName::new(NS_RUNTIME, RUNTIME_ITABLE);
    let mut sig = ir::Signature::new(CallConv::Tail);
    sig.params.extend([AbiParam::new(I64), AbiParam::new(I64)]);
    sig.returns.push(AbiParam::new(I64));
    let mut func = ir::Function::with_name_signature(ir::UserFuncName::User(name), sig);
    let mut ctx = FunctionBuilderContext::new();
    let mut b = FunctionBuilder::new(&mut func, &mut ctx);
    let f = MemFlagsData::trusted();
    let entry = b.create_block();
    let has = b.create_block();
    let head = b.create_block();
    let check = b.create_block();
    let hit = b.create_block();
    let no = b.create_block();
    b.append_block_params_for_function_params(entry);
    let p = b.append_block_param(head, I64);
    b.switch_to_block(entry);
    let (obj, want) = (b.block_params(entry)[0], b.block_params(entry)[1]);
    let tname = b.func.declare_imported_user_function(ir::UserExternalName::new(NS_DATA, DATA_CLASSES));
    let gv = b.func.create_global_value(ir::GlobalValueData::Symbol { name: ir::ExternalName::user(tname), offset: ir::immediates::Imm64::new(0), colocated: true, tls: false });
    let table = b.ins().symbol_value(I64, gv);
    // The header's low 32 bits: the class id, without the collector's mark.
    let id = b.ins().uload32(f, obj, Offset32::new(0));
    let at = b.ins().imul_imm_s(id, i64::from(classes::CLASS_ENTRY));
    let e = b.ins().iadd(table, at);
    let it = b.ins().sload32(f, e, Offset32::new(abi::CLASS_ITABLE as i32));
    b.ins().brif(it, has, &[], no, &[]);
    b.switch_to_block(has);
    let base = b.ins().iadd(table, it);
    let n = b.ins().uload32(f, base, Offset32::new(0));
    let first = b.ins().iadd_imm_s(base, 8);
    let span = b.ins().ishl_imm_u(n, 3);
    let end = b.ins().iadd(first, span);
    b.ins().jump(head, &[first.into()]);
    b.switch_to_block(head);
    let done = b.ins().icmp(IntCC::Equal, p, end);
    b.ins().brif(done, no, &[], check, &[]);
    b.switch_to_block(check);
    let i = b.ins().uload32(f, p, Offset32::new(0));
    let same = b.ins().icmp(IntCC::Equal, i, want);
    let next = b.ins().iadd_imm_s(p, 8);
    b.ins().brif(same, hit, &[], head, &[next.into()]);
    b.switch_to_block(hit);
    b.ins().return_(&[p]);
    b.switch_to_block(no);
    let zero = b.ins().iconst(I64, 0);
    b.ins().return_(&[zero]);
    b.seal_all_blocks();
    b.finalize(config);
    func
}

/// A thunk (`RUNTIME_THUNK` + its index) from toka's tail convention to a library member, for an interface table's slot: the receiver and arguments passed as they come (both conventions take them as i64 or f64), the member's value taken back from its x0 bits to the type `signature` returns, and the thrown word.
fn thunk_function(dex: &Dex, k: u32, import: u32, proto: u32, config: TargetFrontendConfig) -> ir::Function {
    let name = ir::UserExternalName::new(NS_RUNTIME, RUNTIME_THUNK + k);
    let sig = signature(dex, proto, false);
    let mut func = ir::Function::with_name_signature(ir::UserFuncName::User(name), sig);
    let mut ctx = FunctionBuilderContext::new();
    let mut b = FunctionBuilder::new(&mut func, &mut ctx);
    let block = b.create_block();
    b.append_block_params_for_function_params(block);
    b.switch_to_block(block);
    let args: Vec<Value> = b.block_params(block).to_vec();
    let lsig = b.func.import_signature(library_signature(dex, proto, false));
    let fname = b.func.declare_imported_user_function(ir::UserExternalName::new(NS_IMPORT, import));
    let callee = b.func.import_function(ir::ExtFuncData { name: ir::ExternalName::user(fname), signature: lsig, colocated: true, patchable: false });
    let call = b.ins().call(callee, &args);
    let mut r = b.inst_results(call).to_vec();
    let ret = ty_of(dex.type_desc(dex.protos[proto as usize].ret));
    if matches!(ret, Ty::Float | Ty::Double) {
        r[0] = b.ins().bitcast(F64, MemFlagsData::new(), r[0]);
    }
    b.ins().return_(&r);
    b.seal_all_blocks();
    b.finalize(config);
    func
}

/// What the image's entry runs after the `<clinit>`s: a static method of the DEX, or a linked library's host loop.
#[derive(Clone, Copy)]
enum Start {
    Method(u32),
    Library,
}

/// The image's entry (AAPCS64, from the header's branch with the kernel's x0 to x2): every class's `<clinit>` in class_defs order, then the named static method (`()V`, or `(JJJ)V` taking the grants offset, the input's offset and its length), or a linked library's host loop (dex/abi.rs `MAIN`: the kernel's three words and the app table's address), then exit (syscall 0); an exception reaching here ends the process.
fn entry_function(m: &Model, start: Start, config: TargetFrontendConfig) -> ir::Function {
    let dex = m.dex;
    let name = ir::UserExternalName::new(NS_RUNTIME, RUNTIME_ENTRY);
    let mut sig = ir::Signature::new(CallConv::SystemV);
    sig.params.extend((0..3).map(|_| AbiParam::new(I64)));
    let mut func = ir::Function::with_name_signature(ir::UserFuncName::User(name), sig);
    let mut ctx = FunctionBuilderContext::new();
    let mut b = FunctionBuilder::new(&mut func, &mut ctx);
    let block = b.create_block();
    b.append_block_params_for_function_params(block);
    b.switch_to_block(block);
    let p: Vec<Value> = b.block_params(block).to_vec();
    let call = |b: &mut FunctionBuilder, method: u32, args: &[Value]| {
        let sig = b.func.import_signature(signature(dex, dex.methods[method as usize].proto, true));
        let fname = b.func.declare_imported_user_function(ir::UserExternalName::new(NS_FUNC, method));
        let f = b.func.import_function(ir::ExtFuncData { name: ir::ExternalName::user(fname), signature: sig, colocated: true, patchable: false });
        let c = b.ins().call(f, args);
        let thrown = *b.inst_results(c).last().unwrap();
        b.ins().trapnz(thrown, TRAP_UNCAUGHT);
    };
    for def in &dex.classes {
        for em in &def.direct_methods {
            if dex.method_name(em.method) == "<clinit>" && em.code.is_some() {
                call(&mut b, em.method, &[]);
            }
        }
    }
    match start {
        Start::Method(entry) => {
            let takes = dex.protos[dex.methods[entry as usize].proto as usize].params.len();
            call(&mut b, entry, if takes == 0 { &[] } else { &p });
        }
        Start::Library => {
            let mut sig = ir::Signature::new(CallConv::SystemV);
            sig.params.extend((0..4).map(|_| AbiParam::new(I64)));
            let sig = b.func.import_signature(sig);
            let fname = b.func.declare_imported_user_function(ir::UserExternalName::new(NS_LIBRARY, LIB_MAIN));
            let f = b.func.import_function(ir::ExtFuncData { name: ir::ExternalName::user(fname), signature: sig, colocated: true, patchable: false });
            let name = b.func.declare_imported_user_function(ir::UserExternalName::new(NS_DATA, DATA_APP));
            let gv = b.func.create_global_value(ir::GlobalValueData::Symbol { name: ir::ExternalName::user(name), offset: ir::immediates::Imm64::new(0), colocated: true, tls: false });
            let app = b.ins().symbol_value(I64, gv);
            b.ins().call(f, &[p[0], p[1], p[2], app]);
        }
    }
    let mut ssig = ir::Signature::new(CallConv::SystemV);
    ssig.params.extend((0..7).map(|_| AbiParam::new(I64)));
    ssig.returns.extend([AbiParam::new(I64), AbiParam::new(I64)]);
    let ssig = b.func.import_signature(ssig);
    let sname = b.func.declare_imported_user_function(ir::UserExternalName::new(NS_RUNTIME, RUNTIME_SYSCALL));
    let sf = b.func.import_function(ir::ExtFuncData { name: ir::ExternalName::user(sname), signature: ssig, colocated: true, patchable: false });
    let zero = b.ins().iconst(I64, 0);
    b.ins().call(sf, &[zero; 7]);
    b.ins().trap(TRAP_UNREACHABLE);
    b.seal_all_blocks();
    b.finalize(config);
    func
}

/// The entry method named `Lpkg/Class;.name`: a static method of the DEX with code, of type `()V` or `(JJJ)V`.
fn find_entry(dex: &Dex, named: &str) -> Result<u32, String> {
    let Some((class, name)) = named.rsplit_once(";.").map(|(c, n)| (format!("{c};"), n)) else {
        return Err(format!("entry {named}: name it as Lpkg/Class;.method"));
    };
    for def in &dex.classes {
        if dex.type_desc(def.class) != class {
            continue;
        }
        for em in dex.methods_of(def) {
            if dex.method_name(em.method) != name {
                continue;
            }
            let proto = dex.proto_desc(dex.methods[em.method as usize].proto);
            if em.access & ACC_STATIC == 0 {
                return Err(format!("entry {}: not a static method (the entry calls a static method; an activity is launched by the library, a later stage)", dex.method_desc(em.method)));
            }
            if em.code.is_none() || (proto != "()V" && proto != "(JJJ)V") {
                return Err(format!("entry {}: an entry is a static method with code of type ()V or (JJJ)V", dex.method_desc(em.method)));
            }
            return Ok(em.method);
        }
        return Err(format!("entry {named}: {class} has no method {name}"));
    }
    Err(format!("entry {named}: the DEX does not define {class}"))
}

/// A string constant as an object: the String class id, its length in UTF-16 units, the units, to 8 bytes.
fn string_object(units: &[u16]) -> Vec<u8> {
    let mut v = Vec::with_capacity(classes::STRING_HEADER as usize + 2 * units.len());
    v.extend_from_slice(&u64::from(classes::STRING).to_le_bytes());
    v.extend_from_slice(&(units.len() as u64).to_le_bytes());
    for u in units {
        v.extend_from_slice(&u.to_le_bytes());
    }
    v.resize(v.len().next_multiple_of(8), 0);
    v
}

/// Compile a DEX into a masked image: every method with code, the DEX runtime (alloc, instance_of, memmove), the unresolved stub, and with `entry` (`Lpkg/Class;.method`) an entry that calls it; without one the image is a library (`opts.library`'s brk at word 0).
pub fn compile(bytes: &[u8], opts: &Options, entry: Option<&str>) -> Result<Image, String> {
    let dex = super::parse(bytes).map_err(|e| e.to_string())?;
    compile_dex(&dex, opts, entry)
}

pub fn compile_dex(dex: &Dex, opts: &Options, entry: Option<&str>) -> Result<Image, String> {
    build(dex, opts, entry, None)
}

/// An app linked with the library (docs/APK.md "The library"): the DEX compiled as `compile_dex` compiles it, its imports bound to the library's members by their symbols (dex/abi.rs `symbol`), the library's host loop as the entry, and the app table it reads; `activity` names the launcher activity (`Lpkg/Class;`) where the DEX has more than one.
pub fn compile_app(bytes: &[u8], opts: &Options, library: &Library, activity: Option<&str>) -> Result<Image, String> {
    let dex = super::parse(bytes).map_err(|e| e.to_string())?;
    build(&dex, opts, None, Some((library, activity)))
}

fn build(dex: &Dex, opts: &Options, entry: Option<&str>, app: Option<(&Library, Option<&str>)>) -> Result<Image, String> {
    // The scan reads a program of several DEX files (merge.rs); compiling one is a later stage, as compiling a static's string or class object is.
    if !dex.pools.is_empty() {
        return Err(format!("a program of {} DEX files: multidex compiling comes in a later stage (dex-scan reads it)", dex.pools.len()));
    }
    let model = Model::new(dex)?;
    if let Some(d) = model.deferred.first() {
        return Err(d.clone());
    }
    let isa = crate::isa(opts)?;
    let config = isa.frontend_config();
    let mut sh = Shared::default();
    let mut compiled = vec![];
    let mut opts = opts.clone();
    let mut launch = None;
    if let Some(e) = entry {
        let method = find_entry(dex, e)?;
        let f = entry_function(&model, Start::Method(method), config);
        compiled.push(compile_function(&*isa, f, ir::UserExternalName::new(NS_RUNTIME, RUNTIME_ENTRY))?);
    } else if let Some((_, named)) = app {
        let f = entry_function(&model, Start::Library, config);
        compiled.push(compile_function(&*isa, f, ir::UserExternalName::new(NS_RUNTIME, RUNTIME_ENTRY))?);
        let (class, init) = launcher(&model, named)?;
        compiled.push(compile_function(&*isa, new_activity_function(&model, class, init, config)?, ir::UserExternalName::new(NS_RUNTIME, RUNTIME_NEW_ACTIVITY))?);
        for (k, cb) in abi::CALLBACKS.iter().enumerate() {
            let name = ir::UserExternalName::new(NS_RUNTIME, RUNTIME_CALLBACK + k as u32);
            compiled.push(compile_function(&*isa, callback_function(cb, name.clone(), config)?, name)?);
        }
        launch = Some(class);
        opts.library = false;
    } else {
        opts.library = true;
    }
    for def in &dex.classes {
        for em in dex.methods_of(def) {
            if em.access & super::ACC_NATIVE != 0 {
                return Err(format!("{}: a native method (native code comes with the .so stage)", dex.method_desc(em.method)));
            }
            if em.code.is_none() {
                continue;
            }
            let f = translate_method(&model, &mut sh, em, app.is_some(), config)?;
            compiled.push(compile_function(&*isa, f, ir::UserExternalName::new(NS_FUNC, em.method)).map_err(|e| format!("{}: {e}", dex.method_desc(em.method)))?);
        }
    }
    for f in [alloc_function(opts.memory_reserve_log2, config), instance_of_function(config), itable_find_function(config)].into_iter().chain(runtime::functions(config)) {
        let name = match &f.name {
            ir::UserFuncName::User(n) => n.clone(),
            _ => unreachable!(),
        };
        compiled.push(compile_function(&*isa, f, name)?);
    }
    if entry.is_some() || app.is_some() {
        compiled.push(Compiled { name: ir::UserExternalName::new(NS_RUNTIME, RUNTIME_SYSCALL), code: runtime::syscall_stub(opts.bti), relocs: vec![] });
    }
    let unresolved = ir::UserExternalName::new(NS_RUNTIME, RUNTIME_UNRESOLVED);
    compiled.push(Compiled { name: unresolved.clone(), code: BRK_1.to_le_bytes().to_vec(), relocs: vec![] });

    // The class table: per class id its entry (dex/abi.rs `CLASS_*`), then each defined class's vtable, each slot a method's offset from the table (an abstract method's slot is the unresolved stub), then each reference map (u64 words, 8-aligned).
    let n = model.classes.len();
    let entry = classes::CLASS_ENTRY as usize;
    let mut table = vec![0u8; n * entry];
    let mut fixups = vec![];
    let put = |t: &mut Vec<u8>, at: usize, v: u32| t[at..at + 4].copy_from_slice(&v.to_le_bytes());
    for (id, c) in model.classes.iter().enumerate() {
        let e = id * entry;
        put(&mut table, e + abi::CLASS_SUPER, c.superclass);
        if !c.vtable.is_empty() {
            let vt = table.len() as u32;
            put(&mut table, e + abi::CLASS_VTABLE, vt);
            for &method in &c.vtable {
                let has_code = model.dex.classes.iter().flat_map(|d| d.virtual_methods.iter()).any(|v| v.method == method && v.code.is_some());
                let target = if has_code { ir::UserExternalName::new(NS_FUNC, method) } else { unresolved.clone() };
                fixups.push(Fixup { blob: DATA_CLASSES, at: table.len(), target, base: ir::UserExternalName::new(NS_DATA, DATA_CLASSES) });
                table.extend_from_slice(&[0u8; 4]);
            }
        }
        put(&mut table, e + abi::CLASS_SIZE, c.size);
        let elem = match c.kind {
            ClassKind::Array(s) => s,
            _ => 0,
        };
        put(&mut table, e + abi::CLASS_ELEMENT, elem);
        let mut flags = 0;
        if matches!(c.kind, ClassKind::Array(_)) && c.desc[1..].starts_with(['L', '[']) {
            flags |= abi::FLAG_REF_ARRAY;
        }
        if c.kind == ClassKind::Library {
            flags |= abi::FLAG_LIBRARY;
        }
        put(&mut table, e + abi::CLASS_FLAGS, flags);
        let map = model.ref_map(id as u32);
        if !map.is_empty() {
            table.resize(table.len().next_multiple_of(8), 0);
            let at = table.len() as u32;
            put(&mut table, e + abi::CLASS_REFS, at);
            for w in map {
                table.extend_from_slice(&w.to_le_bytes());
            }
        }
    }
    // Each class's interface table (docs/APK.md "Interfaces"): [count u32][0 u32], each (interface u32, table i32 from the class table) pair, then each pair's methods, one cell per selector of the interface, an offset from the class table like a vtable's.
    let mut thunks: Vec<(u32, u32)> = vec![];
    for (id, c) in model.classes.iter().enumerate() {
        let ifaces = &model.implements[id];
        if ifaces.is_empty() || model.iface[id] || !matches!(c.kind, ClassKind::Defined(_) | ClassKind::Library) {
            continue;
        }
        table.resize(table.len().next_multiple_of(8), 0);
        let it = table.len();
        put(&mut table, id * entry + abi::CLASS_ITABLE, it as u32);
        table.extend_from_slice(&(ifaces.len() as u32).to_le_bytes());
        table.extend_from_slice(&[0u8; 4]);
        table.resize(it + 8 + 8 * ifaces.len(), 0);
        for (k, &i) in ifaces.iter().enumerate() {
            let methods = table.len() as u32;
            put(&mut table, it + 8 + 8 * k, i);
            put(&mut table, it + 12 + 8 * k, methods);
            for sel in 0..model.selectors[i as usize].len() {
                let target = match model.itable_slot(id as u32, i, sel) {
                    classes::Slot::App(m) => ir::UserExternalName::new(NS_FUNC, m),
                    classes::Slot::Library { import, proto } => {
                        let imp = Shared::intern(&mut sh.imports, import);
                        let k = match thunks.iter().position(|&(x, _)| x == imp) {
                            Some(k) => k,
                            None => {
                                thunks.push((imp, proto));
                                thunks.len() - 1
                            }
                        };
                        ir::UserExternalName::new(NS_RUNTIME, RUNTIME_THUNK + k as u32)
                    }
                    classes::Slot::None => unresolved.clone(),
                };
                fixups.push(Fixup { blob: DATA_CLASSES, at: table.len(), target, base: ir::UserExternalName::new(NS_DATA, DATA_CLASSES) });
                table.extend_from_slice(&[0u8; 4]);
            }
        }
    }
    for (k, &(imp, proto)) in thunks.iter().enumerate() {
        let f = thunk_function(dex, k as u32, imp, proto, config);
        compiled.push(compile_function(&*isa, f, ir::UserExternalName::new(NS_RUNTIME, RUNTIME_THUNK + k as u32))?);
    }
    let mut blobs = vec![Blob { sym: DATA_CLASSES, align: 16, bytes: table }, Blob { sym: DATA_SHADOW_TOP, align: 8, bytes: vec![0; 8] }];
    blobs.push(Blob { sym: DATA_STATICS, align: 8, bytes: model.statics.iter().flat_map(|v| v.to_le_bytes()).collect() });
    blobs.push(Blob { sym: DATA_HEAP_NEXT, align: 8, bytes: vec![0; 8] });
    for (k, &s) in sh.strings.iter().enumerate() {
        blobs.push(Blob { sym: DATA_STRING | k as u32, align: 8, bytes: string_object(&dex.strings[s as usize].units) });
    }
    for (k, &c) in sh.class_objects.iter().enumerate() {
        let mut v = u64::from(classes::CLASS).to_le_bytes().to_vec();
        v.extend_from_slice(&u64::from(c).to_le_bytes());
        blobs.push(Blob { sym: DATA_CLASS_OBJECT | k as u32, align: 8, bytes: v });
    }
    for (k, a) in sh.arrays.iter().enumerate() {
        blobs.push(Blob { sym: DATA_ARRAY | k as u32, align: 8, bytes: a.clone() });
    }
    if let Some(class) = launch {
        let (bytes, more) = app_table(&model, class);
        blobs.push(Blob { sym: DATA_APP, align: 8, bytes });
        fixups.extend(more);
    }
    // An app linked with the library takes its objects from the library's collector, whose heap grows past the image: no zeroed tail; a DEX image alone keeps toka's bump allocator over its reserve.
    let tail = if app.is_some() { 0 } else { 1u64 << opts.memory_reserve_log2 };
    let data = Data { blobs, fixups, heap: DATA_HEAP, imports: sh.imports, unresolved_stub: unresolved, library: app.map(|(l, _)| l), tail };
    crate::link::link_data(compiled, &data, &opts)
}

/// The launcher activity: the class `named` (`Lpkg/Class;`), or the one class of the DEX whose chain reaches `android.app.Activity` (the manifest's MAIN/LAUNCHER is not read yet); its class id and its `<init>()V`.
pub(crate) fn launcher(m: &Model, named: Option<&str>) -> Result<(u32, u32), String> {
    let activity = |id: usize| {
        let mut c = id;
        while let ClassKind::Defined(_) = m.classes[c].kind {
            c = m.classes[c].superclass as usize;
        }
        m.classes[c].desc == "Landroid/app/Activity;"
    };
    let found: Vec<usize> = (0..m.classes.len()).filter(|&id| matches!(m.classes[id].kind, ClassKind::Defined(_)) && activity(id)).collect();
    let id = match named {
        Some(n) => *found.iter().find(|&&id| m.classes[id].desc == n).ok_or_else(|| format!("--activity {n}: not a class of the DEX that extends android.app.Activity"))?,
        None => match found.as_slice() {
            [one] => *one,
            [] => return Err("no class of the DEX extends android.app.Activity: nothing to launch".into()),
            more => return Err(format!("{} activities ({}): name the launcher with --activity", more.len(), more.iter().map(|&id| m.classes[id].desc.as_str()).collect::<Vec<_>>().join(", "))),
        },
    };
    let ClassKind::Defined(k) = m.classes[id].kind else { unreachable!() };
    let def = &m.dex.classes[k];
    let init = def
        .direct_methods
        .iter()
        .find(|em| m.dex.method_name(em.method) == "<init>" && m.dex.proto_desc(m.dex.methods[em.method as usize].proto) == "()V" && em.code.is_some())
        .ok_or_else(|| format!("{}: no constructor taking nothing (the library makes the activity as Android does)", m.classes[id].desc))?;
    Ok((id as u32, init.method))
}

/// `new_activity() -> (object, thrown)` as AAPCS64 (dex/abi.rs `APP_NEW_ACTIVITY`): the launcher activity allocated, its class id stored, its constructor run.
fn new_activity_function(m: &Model, class: u32, init: u32, config: TargetFrontendConfig) -> Result<ir::Function, String> {
    let size = m.instance_size(class)?;
    let mut sig = ir::Signature::new(CallConv::SystemV);
    sig.returns.extend([AbiParam::new(I64), AbiParam::new(I64)]);
    let mut func = ir::Function::with_name_signature(ir::UserFuncName::User(ir::UserExternalName::new(NS_RUNTIME, RUNTIME_NEW_ACTIVITY)), sig);
    let mut ctx = FunctionBuilderContext::new();
    let mut b = FunctionBuilder::new(&mut func, &mut ctx);
    let block = b.create_block();
    b.switch_to_block(block);
    let named = |b: &mut FunctionBuilder, name: ir::UserExternalName, sig: ir::Signature| {
        let sig = b.func.import_signature(sig);
        let fname = b.func.declare_imported_user_function(name);
        b.func.import_function(ir::ExtFuncData { name: ir::ExternalName::user(fname), signature: sig, colocated: true, patchable: false })
    };
    // The library's collector's allocator: no compiled frame holds anything yet, so a collection here has no roots of the app's to miss.
    let mut asig = ir::Signature::new(CallConv::SystemV);
    asig.params.push(AbiParam::new(I64));
    asig.returns.push(AbiParam::new(I64));
    let alloc = named(&mut b, ir::UserExternalName::new(NS_LIBRARY, LIB_ALLOC), asig);
    let n = b.ins().iconst(I64, i64::from(size));
    let c = b.ins().call(alloc, &[n]);
    let obj = b.inst_results(c)[0];
    let id = b.ins().iconst(I64, i64::from(class));
    let f = MemFlagsData::trusted();
    b.ins().store(f, id, obj, Offset32::new(0));
    // The new activity is in no Dalvik register of any frame until its constructor runs, and the constructor may drop `this` from its registers before it allocates: a frame of one slot holds it while the constructor runs.
    let ss = b.create_sized_stack_slot(ir::StackSlotData::new(ir::StackSlotKind::ExplicitSlot, FRAME_HEAD as u32 + 8, 3));
    let top = {
        let name = b.func.declare_imported_user_function(ir::UserExternalName::new(NS_DATA, DATA_SHADOW_TOP));
        let gv = b.func.create_global_value(ir::GlobalValueData::Symbol { name: ir::ExternalName::user(name), offset: ir::immediates::Imm64::new(0), colocated: true, tls: false });
        b.ins().symbol_value(I64, gv)
    };
    let prev = b.ins().load(I64, f, top, Offset32::new(0));
    b.ins().stack_store(I64, prev, ss, 0);
    let one = b.ins().iconst(I64, 1);
    b.ins().stack_store(I64, one, ss, 8);
    b.ins().stack_store(I64, obj, ss, FRAME_HEAD);
    let at = b.ins().stack_addr(I64, ss, 0);
    b.ins().store(f, at, top, Offset32::new(0));
    let ctor = named(&mut b, ir::UserExternalName::new(NS_FUNC, init), signature(m.dex, m.dex.methods[init as usize].proto, false));
    let c = b.ins().call(ctor, &[obj]);
    let thrown = b.inst_results(c)[0];
    let prev = b.ins().stack_load(I64, I64, ss, 0);
    b.ins().store(f, prev, top, Offset32::new(0));
    b.ins().return_(&[obj, thrown]);
    b.seal_all_blocks();
    b.finalize(config);
    Ok(func)
}

/// The trampoline for callback `cb` (`name(params)ret`, dex/abi.rs `CALLBACKS`) as AAPCS64: `(method, receiver, a, b, c, d) -> (value, thrown)`, the method called in toka's tail convention with the receiver and the words its proto takes (an int narrowed to its 32 bits and sign-extended, as `to_abi` passes one), its value (0 for void) and thrown word returned.
fn callback_function(cb: &str, name: ir::UserExternalName, config: TargetFrontendConfig) -> Result<ir::Function, String> {
    let proto = cb.find('(').map(|k| &cb[k..]).ok_or_else(|| format!("callback {cb}: no proto"))?;
    let (params, ret) = proto[1..].split_once(')').ok_or_else(|| format!("callback {cb}: no end to its parameters"))?;
    let mut kinds = vec![];
    let mut rest = params;
    while let Some(c) = rest.chars().next() {
        match c {
            'I' | 'Z' | 'B' | 'S' | 'C' => {
                kinds.push(Ty::Int);
                rest = &rest[1..];
            }
            'L' => {
                kinds.push(Ty::Ref);
                rest = &rest[rest.find(';').ok_or_else(|| format!("callback {cb}: a class name with no end"))? + 1..];
            }
            _ => return Err(format!("callback {cb}: a parameter of type {c}, which the trampolines do not pass (ints and references only)")),
        }
    }
    // WHY the bound: the trampoline carries four words after the receiver; a callback taking more is a change to dex/abi.rs that must widen it first.
    if kinds.len() > 4 {
        return Err(format!("callback {cb}: more than four parameters"));
    }
    let returns = match ret {
        "V" => false,
        "I" | "Z" => true,
        _ => return Err(format!("callback {cb}: a return of {ret}, which the trampolines do not carry")),
    };
    let mut sig = ir::Signature::new(CallConv::SystemV);
    sig.params.extend((0..6).map(|_| AbiParam::new(I64)));
    sig.returns.extend([AbiParam::new(I64), AbiParam::new(I64)]);
    let mut func = ir::Function::with_name_signature(ir::UserFuncName::User(name), sig);
    let mut ctx = FunctionBuilderContext::new();
    let mut b = FunctionBuilder::new(&mut func, &mut ctx);
    let block = b.create_block();
    b.append_block_params_for_function_params(block);
    b.switch_to_block(block);
    let p: Vec<Value> = b.block_params(block).to_vec();
    let mut tsig = ir::Signature::new(CallConv::Tail);
    tsig.params.push(AbiParam::new(I64));
    let mut args = vec![p[1]];
    for (k, t) in kinds.iter().enumerate() {
        tsig.params.push(AbiParam::new(I64));
        args.push(match t {
            Ty::Int => {
                let v = b.ins().ireduce(I32, p[2 + k]);
                b.ins().sextend(I64, v)
            }
            _ => p[2 + k],
        });
    }
    if returns {
        tsig.returns.push(AbiParam::new(I64));
    }
    tsig.returns.push(AbiParam::new(I64));
    let tsig = b.func.import_signature(tsig);
    let call = b.ins().call_indirect(tsig, p[0], &args);
    let r = b.inst_results(call).to_vec();
    let (value, thrown) = if returns { (r[0], r[1]) } else { (b.ins().iconst(I64, 0), r[0]) };
    b.ins().return_(&[value, thrown]);
    b.seal_all_blocks();
    b.finalize(config);
    Ok(func)
}

/// The app table (dex/abi.rs `APP_*`): its bytes, and the cells the linker fills with offsets from the table (the class table, the heap, the trampolines, the shadow stack's top, the statics).
/// The Java heap is the library's collector's (docs/APK.md "The collector"), so the table's reserve is 0 and the library's heap starts where the image ends.
pub(crate) fn app_table(m: &Model, activity: u32) -> (Vec<u8>, Vec<Fixup>) {
    let n = m.classes.len();
    let refs = m.static_refs();
    let list = abi::APP_SLOTS + 4 * n * abi::CALLBACKS.len();
    let mut t = vec![0u8; list + 4 + 4 * refs.len()];
    let put32 = |t: &mut Vec<u8>, at: usize, v: u32| t[at..at + 4].copy_from_slice(&v.to_le_bytes());
    put32(&mut t, abi::APP_ACTIVITY, activity);
    put32(&mut t, abi::APP_CLASS_COUNT, n as u32);
    let base = ir::UserExternalName::new(NS_DATA, DATA_APP);
    let cell = |at: usize, target: ir::UserExternalName| Fixup { blob: DATA_APP, at, target, base: base.clone() };
    let mut fixups = vec![
        cell(abi::APP_CLASSES, ir::UserExternalName::new(NS_DATA, DATA_CLASSES)),
        cell(abi::APP_HEAP, ir::UserExternalName::new(NS_DATA, DATA_HEAP)),
        cell(abi::APP_NEW_ACTIVITY, ir::UserExternalName::new(NS_RUNTIME, RUNTIME_NEW_ACTIVITY)),
        cell(abi::APP_SHADOW, ir::UserExternalName::new(NS_DATA, DATA_SHADOW_TOP)),
        cell(abi::APP_STATICS, ir::UserExternalName::new(NS_DATA, DATA_STATICS)),
    ];
    for k in 0..abi::CALLBACKS.len() {
        fixups.push(cell(abi::APP_CALLS + 4 * k, ir::UserExternalName::new(NS_RUNTIME, RUNTIME_CALLBACK + k as u32)));
    }
    for (k, desc) in abi::LIBRARY_CLASSES.iter().enumerate() {
        let id = m.classes.iter().position(|c| c.desc == *desc && c.kind == ClassKind::Library).unwrap_or(0);
        put32(&mut t, abi::APP_LIBRARY_IDS + 4 * k, id as u32);
    }
    for (id, c) in m.classes.iter().enumerate() {
        for (k, cb) in abi::CALLBACKS.iter().enumerate() {
            let slot = c.vtable.iter().position(|&v| {
                let mid = m.dex.methods[v as usize];
                format!("{}{}", m.dex.string(mid.name), m.dex.proto_desc(mid.proto)) == *cb
            });
            let v = slot.map_or(-1i32, |s| s as i32);
            t[abi::APP_SLOTS + 4 * (id * abi::CALLBACKS.len() + k)..][..4].copy_from_slice(&v.to_le_bytes());
        }
    }
    put32(&mut t, abi::APP_STATIC_REFS, list as u32);
    put32(&mut t, list, refs.len() as u32);
    for (k, &slot) in refs.iter().enumerate() {
        put32(&mut t, list + 4 + 4 * k, slot);
    }
    (t, fixups)
}
