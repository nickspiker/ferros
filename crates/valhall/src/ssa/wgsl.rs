//! A recording as a WebGPU compute shader (in every build but the bare device's): the second back end, for the page that runs ferros in a browser (tools/web-kernel), where the GPU is whatever the browser has and takes no Valhall words.
//! The same recording the Valhall compiler takes, lowered a node a statement, every value a u32 holding the bits its register would.
//!
//! # What a run gives the shader
//! The form's third word holds the workgroup storage's bytes, and bit 32 when the kernel has a barrier.
//! Binding 0, `J`, the job's record, words: [0] the invocations in all, [1] the invocations a dispatch row (a browser's dispatch is at most 65535 workgroups a dimension, so a long job is folded into rows and the global id is row times this plus x), [2] and [3] the resource table's word (valhall::tex `srt`), then four windows of GPU addresses from word 4, four words each (the address's low word, its high word, the window's bytes, 0), then the job's uniforms from word 32, two words a slot.
//! Bindings 1 to 4, `M0` to `M3`: each window's memory, a word an element.
//! An address is worked out as the device works it out: 32 bits of arithmetic on the slot's low word, its high word kept; the window that holds it gives the word, and an address in no window reads 0 and writes nothing (on the device the GPU's MMU faults it).
//!
//! # What differs from the device
//! The special function unit's values are the browser's (`1 / x`, `inverseSqrt`, `log2`, `exp2`), each within the browser's own error of the device's; a half is rounded by `pack2x16float`, whose rounding the browser chooses.
//! An atomic add is a load, an add and a store: two invocations adding to one word in the same job may lose one.
//! A kernel with a barrier has no test of the invocation against the job's count (`barred`), so its jobs are at most one dispatch row long.
//!
//! # Each sum and product as recorded
//! A browser's shader compiler may regroup float arithmetic: Mesa turns `(x + c) - c` into `x`, which is the rounding a recording does by adding and taking away 1.5 times 2^23, and the attest mark came out washed to white for it (2026-12-20, found node by node against ssa/eval.rs).
//! So every sum, product and fused multiply-add is xored with `z`, a word of the job's record that is always 0 (the fourth word of the first window, [`ZERO_AT`]): the compiler cannot know it is 0, so it cannot see thru the result, and each value is the one its node names.

use super::{Op, Rec, SHARED};
use crate::Cond;
use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

/// The page's form of a kernel, three words in place of Valhall words: this mark with the workgroup's size (log 2) above it, the recording's key, the workgroup storage's bytes (bit 32 a barrier, bit 33 constants that follow: [`loose`]).
/// The shader's text is not in it: a kernel's room in a client's block is sized for Valhall words, which the text is many times longer than, so the page's GPU service finds the text by the key among the files the build wrote.
pub const MARK: u32 = u32::from_le_bytes(*b"fwgs");

/// Where the job's uniforms start in `J`, in words.
pub const UNIFORMS_AT: u32 = 32;

/// A word of `J` that is always 0: the fourth word of the first window.
pub const ZERO_AT: u32 = 7;

/// Where a kernel's own constants start in `J`, in words, when its shader reads them from there ([`loose`]): after the 64 uniform slots.
pub const CONSTS_AT: u32 = UNIFORMS_AT + 128;

/// Whether the recordings compiled from here on keep their constants out of the shader's text.
static LOOSE: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

/// From here on (`on`), a recording's page form keeps its constants out of the shader: the text reads each from `J` ([`CONSTS_AT`], in the order recorded), the form carries their values after its three words (their count, then two a word), and the key leaves their values out.
/// For a program that compiles the same code again and again with other numbers (the attest mark: a kernel a pass and a handle): a browser takes most of 100 ms to compile a shader, and with the constants in the text every one of those is a new shader.
/// A kernel whose shader is compiled once keeps them in the text, where the browser's compiler can work with them, so this is off until a program asks.
pub fn loose(on: bool) {
    LOOSE.store(on, core::sync::atomic::Ordering::Relaxed);
}

/// Whether [`loose`] is on.
pub(super) fn is_loose() -> bool {
    LOOSE.load(core::sync::atomic::Ordering::Relaxed)
}

/// The recording's constants, in the order recorded.
fn constants(rec: &Rec) -> Vec<u32> {
    rec.nodes.iter().filter_map(|op| if let Op::Const(b) = op { Some(*b) } else { None }).collect()
}

const HEAD: &str = "
@group(0) @binding(0) var<storage, read> J: array<u32>;
@group(0) @binding(1) var<storage, read_write> M0: array<u32>;
@group(0) @binding(2) var<storage, read_write> M1: array<u32>;
@group(0) @binding(3) var<storage, read_write> M2: array<u32>;
@group(0) @binding(4) var<storage, read_write> M3: array<u32>;
var<private> Z: u32 = 0u;
fn rt(x: u32) -> u32 { return x ^ Z; }
fn rd(lo: u32, hi: u32) -> u32 {
    var o = lo - J[4];
    if (hi == J[5] && o < J[6]) { return M0[o >> 2u]; }
    o = lo - J[8];
    if (hi == J[9] && o < J[10]) { return M1[o >> 2u]; }
    o = lo - J[12];
    if (hi == J[13] && o < J[14]) { return M2[o >> 2u]; }
    o = lo - J[16];
    if (hi == J[17] && o < J[18]) { return M3[o >> 2u]; }
    return 0u;
}
fn wr(lo: u32, hi: u32, v: u32) {
    var o = lo - J[4];
    if (hi == J[5] && o < J[6]) { M0[o >> 2u] = v; return; }
    o = lo - J[8];
    if (hi == J[9] && o < J[10]) { M1[o >> 2u] = v; return; }
    o = lo - J[12];
    if (hi == J[13] && o < J[14]) { M2[o >> 2u] = v; return; }
    o = lo - J[16];
    if (hi == J[17] && o < J[18]) { M3[o >> 2u] = v; return; }
}
fn rd8(lo: u32, hi: u32) -> u32 { return (rd(lo, hi) >> ((lo & 3u) * 8u)) & 0xFFu; }
fn rd16(lo: u32, hi: u32) -> u32 { return (rd(lo, hi) >> ((lo & 2u) * 8u)) & 0xFFFFu; }
// x as m times 2 to the e with m in [0.75, 1.5): the special function unit's split (valhall::sim `split`).
fn split_m(x: f32) -> f32 {
    if (x == 0.0) { return x; }
    let r = frexp(x);
    let m = r.fract * 2.0;
    return select(m, m * 0.5, abs(m) >= 1.5);
}
fn split_e(x: f32) -> i32 {
    if (x == 0.0) { return 0; }
    let r = frexp(x);
    return select(r.exp - 1, r.exp, abs(r.fract) >= 0.75);
}
fn flogd(x: f32) -> f32 {
    let m = split_m(x);
    return select(log2(m) / (m - 1.0), 1.4426950408889634, m == 1.0);
}
// A descriptor's address: entry `table` of the job's resource table, descriptor `index` of it (valhall::tex).
fn desc(table: u32, index: u32) -> vec2<u32> {
    let e = (J[2] & 0xFFFFFFC0u) + 16u * table;
    return vec2<u32>(rd(e, J[3]) + 32u * index, rd(e + 4u, J[3]) & 0xFFFFFFu);
}
fn texel(p: vec2<u32>, rgba: bool, row: u32, x: i32, y: i32) -> vec4<f32> {
    let a = p.x + u32(y) * row + u32(x) * select(2u, 8u, rgba);
    if (rgba) {
        let l = rd(a, p.y);
        let h = rd(a + 4u, p.y);
        return vec4<f32>(f32(l & 0xFFFFu), f32(l >> 16u), f32(h & 0xFFFFu), f32(h >> 16u));
    }
    return vec4<f32>(f32(rd16(a, p.y)), 0.0, 0.0, 65535.0);
}
fn wrapped(i: i32, n: i32, wrap: u32) -> i32 {
    if (wrap == 8u) { return ((i % n) + n) % n; }
    if (wrap == 12u) {
        let m = ((i % (2 * n)) + 2 * n) % (2 * n);
        return select(m, 2 * n - 1 - m, m >= n);
    }
    return clamp(i, 0, n - 1);
}
// One sample of a 2D texture thru a sampler, as the device's texture unit gives it (valhall::sim `texel`, valhall::tex `linear`): the place rounded to 2^-8 of a texel, the four texels round it weighed by whole 256ths.
fn tex(handle: u32, s: f32, t: f32) -> vec4<f32> {
    let td = desc(handle >> 27u, (handle >> 16u) & 0x7FFu);
    let size = rd(td.x + 4u, td.y);
    let wd = i32(size & 0xFFFFu) + 1;
    let ht = i32(size >> 16u) + 1;
    let rgba = (rd(td.x, td.y) >> 10u) == (188u << 12u);
    let pl = vec2<u32>(rd(td.x + 16u, td.y), rd(td.x + 20u, td.y));
    let at = vec2<u32>(rd(pl.x + 8u, pl.y), rd(pl.x + 12u, pl.y) & 0xFFFFu);
    let row = rd(pl.x + 16u, pl.y) & 0x7FFFFFFu;
    let sd = desc((handle >> 11u) & 31u, handle & 0x7FFu);
    let sw = rd(sd.x, sd.y);
    let wrap = (sw >> 16u) & 15u;
    var x = s;
    var y = t;
    if (((sw >> 25u) & 1u) == 1u) {
        x = x * f32(wd);
        y = y * f32(ht);
    }
    if (((sw >> 27u) & 1u) == 1u) {
        return texel(at, rgba, row, wrapped(i32(floor(x * 256.0)) >> 8u, wd, wrap), wrapped(i32(floor(y * 256.0)) >> 8u, ht, wrap)) / 65535.0;
    }
    let fx = i32(round(x * 256.0)) - 128;
    let fy = i32(round(y * 256.0)) - 128;
    let x0 = wrapped(fx >> 8u, wd, wrap);
    let x1 = wrapped((fx >> 8u) + 1, wd, wrap);
    let y0 = wrapped(fy >> 8u, ht, wrap);
    let y1 = wrapped((fy >> 8u) + 1, ht, wrap);
    let a = fx & 255;
    let b = fy & 255;
    let w = (a * b + 128) >> 8u;
    let sum = texel(at, rgba, row, x0, y0) * f32(256 + w - a - b) + texel(at, rgba, row, x1, y0) * f32(a - w) + texel(at, rgba, row, x0, y1) * f32(b - w) + texel(at, rgba, row, x1, y1) * f32(w);
    return sum / (256.0 * 65535.0);
}
";

/// The recording in the page's form ([`MARK`]), `key` its key.
pub(super) fn page(rec: &Rec, key: u64) -> Vec<u64> {
    let loose = is_loose();
    let mut form = vec![MARK as u64 | (rec.wg_log2 as u64) << 32, key, rec.wls as u64 | (barred(rec) as u64) << 32 | (loose as u64) << 33];
    if loose {
        let c = constants(rec);
        form.push(c.len() as u64);
        form.extend(c.chunks(2).map(|p| p[0] as u64 | (*p.get(1).unwrap_or(&0) as u64) << 32));
    }
    form
}

/// Whether the kernel has a barrier: its shader then runs every invocation it is dispatched for (a browser takes no barrier after a return only some invocations take), so its jobs are dispatched in one row of exactly their workgroups, and one of more than a row holds (65535) is refused. Bit 32 of the form's third word.
fn barred(rec: &Rec) -> bool {
    rec.nodes.iter().any(|op| matches!(op, Op::Barrier))
}

/// The shader's text.
pub(super) fn shader(rec: &Rec) -> String {
    let n = rec.nodes.len();
    // Each node's scope (0 the function's, a new one at every block and loop), each scope's parent, and whether a node is read from a scope its own does not enclose: such a value is declared at the function's top, the rest where they are made.
    let mut scope_of = vec![0u32; n];
    let mut parent = vec![0u32];
    let mut stack = vec![0u32];
    let mut hoist = vec![false; n];
    let mut loop_at = 0;
    let encloses = |parent: &[u32], outer: u32, mut inner: u32| loop {
        if inner == outer {
            return true;
        }
        if inner == 0 {
            return false;
        }
        inner = parent[inner as usize];
    };
    for (i, op) in rec.nodes.iter().enumerate() {
        let here = *stack.last().unwrap();
        scope_of[i] = here;
        let mut used = Vec::new();
        op.sources(|s| used.push(s));
        match op {
            Op::LoopBreak(_) => used.extend(rec.loops[loop_at].exits.iter().map(|e| e.1)),
            Op::LoopEnd(_) => {
                used.extend(rec.loops[loop_at].carried.iter().map(|c| c.1));
                loop_at += 1;
            }
            _ => {}
        }
        for s in used {
            if !encloses(&parent, scope_of[s as usize], here) {
                hoist[s as usize] = true;
            }
        }
        match op {
            Op::BlockBegin(_) | Op::LoopHead => {
                parent.push(here);
                stack.push(parent.len() as u32 - 1);
            }
            Op::BlockEnd | Op::LoopEnd(_) => {
                stack.pop();
            }
            _ => {}
        }
    }
    // Loose constants: each node's place among the constants, and each read once at the function's top (a browser's compiler need not lift a read of `J` out of a loop).
    let loose = is_loose();
    let mut place = vec![0u32; n];
    let mut count = 0;
    for (i, op) in rec.nodes.iter().enumerate() {
        if matches!(op, Op::Const(_)) {
            place[i] = count;
            count += 1;
        }
    }
    // A value's name where it is read: a constant its literal (thru `rt` when its bits as a float are not finite, which a constant expression may not be), a param its value, anything else its variable.
    let v = |i: u32| -> String {
        match rec.nodes[i as usize] {
            Op::Const(_) if loose => format!("c{}", place[i as usize]),
            Op::Const(b) if b >> 23 & 0xFF == 0xFF => format!("rt({b}u)"),
            Op::Const(b) => format!("{b}u"),
            Op::Param(p) => format!("{}u", rec.params[p as usize]),
            _ => format!("v{i}"),
        }
    };
    let f = |i: u32| format!("bitcast<f32>({})", v(i));
    let h = |i: u32| format!("unpack2x16float({})", v(i));
    let cond = |c: Cond| match c {
        Cond::Eq => "==",
        Cond::Gt => ">",
        Cond::Ge => ">=",
        Cond::Ne => "!=",
        Cond::Lt => "<",
        Cond::Le => "<=",
        Cond::GtLt | Cond::Total => panic!("valhall::ssa::wgsl: a compare the recorder does not make"),
    };
    // An address's two words: the slot's low word plus the index shifted plus the offset, and its high word.
    let address = |slot: u8, shift: u8, offset: i16, index: u32| {
        let at = UNIFORMS_AT + 2 * slot as u32;
        format!("J[{at}] + ({} << {shift}u) + {}u, J[{}]", v(index), offset as i32 as u32, at + 1)
    };
    // A place in the workgroup's storage, in words.
    let shared = |shift: u8, offset: i16, index: u32| format!("W[((({} << {shift}u) + {}u) >> 2u)]", v(index), offset as i32 as u32);
    let mut body = String::new();
    let mut tops = String::new();
    let mut depth = 1;
    let mut loop_at = 0;
    for (i, op) in rec.nodes.iter().enumerate() {
        let i = i as u32;
        use Op::*;
        let expr: Option<String> = match *op {
            Const(_) | Param(_) => continue,
            Gid => Some("gid".into()),
            Phi(a) => Some(v(a)),
            FAdd(a, b) => Some(format!("bitcast<u32>({} + {}) ^ z", f(a), f(b))),
            FMul(a, b) => Some(format!("bitcast<u32>({} * {}) ^ z", f(a), f(b))),
            FFma(a, b, c) => Some(format!("bitcast<u32>(fma({}, {}, {})) ^ z", f(a), f(b), f(c))),
            FNeg(a) => Some(format!("{} ^ 2147483648u", v(a))),
            FMin(a, b) => Some(format!("bitcast<u32>(min({}, {}))", f(a), f(b))),
            FMax(a, b) => Some(format!("bitcast<u32>(max({}, {}))", f(a), f(b))),
            FRcp(a) => Some(format!("bitcast<u32>(1.0 / {})", f(a))),
            FRsq(a) => Some(format!("bitcast<u32>(inverseSqrt({}))", f(a))),
            FFloor(a) => Some(format!("bitcast<u32>(floor({}))", f(a))),
            FCmp(c, a, b) => Some(format!("select(0u, 4294967295u, {} {} {})", f(a), cond(c), f(b))),
            ICmp(c, a, b) => Some(format!("select(0u, 4294967295u, {} {} {})", v(a), cond(c), v(b))),
            Sel(m, a, b) => Some(format!("({} & {}) | ({} & ~{})", v(a), v(m), v(b), v(m))),
            IMul(a, b) => Some(format!("{} * {}", v(a), v(b))),
            IAdd(a, b) => Some(format!("{} + {}", v(a), v(b))),
            ISub(a, b) => Some(format!("{} - {}", v(a), v(b))),
            Uniform(slot, word) => Some(format!("J[{}]", UNIFORMS_AT + 2 * slot as u32 + word as u32)),
            And(a, b) => Some(format!("{} & {}", v(a), v(b))),
            Or(a, b) => Some(format!("{} | {}", v(a), v(b))),
            Xor(a, b) => Some(format!("{} ^ {}", v(a), v(b))),
            Shl(a, s) => Some(format!("{} << ({} & 31u)", v(a), v(s))),
            Shr(a, s) => Some(format!("{} >> ({} & 31u)", v(a), v(s))),
            ShiftOp { left, kind, a, s, b } => Some(format!("({} {} ({} & 31u)) {} {}", v(a), if left { "<<" } else { ">>" }, v(s), ["&", "|", "^"][kind as usize], v(b))),
            F2U(a) => Some(format!("u32({})", f(a))),
            // A NaN is 0, as the device's and Rust's are (a browser's own answer for one is not fixed: Mesa gave the least i32); told by its bits, since a shader compiler may take it that no float is a NaN and drop a float test for one.
            F2I(a) => Some(format!("select(bitcast<u32>(i32({})), 0u, ({} & 2147483647u) > 2139095040u)", f(a), v(a))),
            U2F(a) => Some(format!("bitcast<u32>(f32({}))", v(a))),
            S2F(a) => Some(format!("bitcast<u32>(f32(bitcast<i32>({})))", v(a))),
            FrexpE(a, sqrt, log) => {
                assert!(log && !sqrt, "valhall::ssa::wgsl: FREXPE other than the log form");
                Some(format!("bitcast<u32>(split_e({}))", f(a)))
            }
            FLogd(a) => Some(format!("bitcast<u32>(flogd({}))", f(a))),
            FAddLscale(a, b) => Some(format!("bitcast<u32>({} + split_m({}))", f(a), f(b))),
            FExp(fixed, _) => Some(format!("bitcast<u32>(exp2(f32(bitcast<i32>({})) / 16777216.0))", v(fixed))),
            HAdd(a, b) => Some(format!("pack2x16float({} + {})", h(a), h(b))),
            HMul(a, b) => Some(format!("pack2x16float({} * {})", h(a), h(b))),
            HFma(a, b, c) => Some(format!("pack2x16float({} * {} + {})", h(a), h(b), h(c))),
            HMin(a, b) => Some(format!("pack2x16float(min({}, {}))", h(a), h(b))),
            HMax(a, b) => Some(format!("pack2x16float(max({}, {}))", h(a), h(b))),
            HNeg(a) => Some(format!("{} ^ 2147516416u", v(a))),
            HPack(lo, hi) => Some(format!("pack2x16float(vec2<f32>({}, {}))", f(lo), f(hi))),
            HNarrow(a) => Some(format!("pack2x16float(vec2<f32>({}, 0.0))", f(a))),
            HBroadcast(a, hi) => Some(if hi { format!("({0} >> 16u) | ({0} & 4294901760u)", v(a)) } else { format!("({0} & 65535u) | ({0} << 16u)", v(a)) }),
            HWiden(a, hi) => Some(format!("bitcast<u32>({}.{})", h(a), if hi { "y" } else { "x" })),
            Load { slot: SHARED, shift, offset, index, .. } => Some(shared(shift, offset, index)),
            Load { slot, shift, offset, index, size } => Some(format!("{}({})", ["rd8", "rd16", "", "rd"][size as usize], address(slot, shift, offset, index))),
            Sample { slot, channel, s, t } => Some(format!("bitcast<u32>(tex(J[{}], {}, {})[{channel}])", UNIFORMS_AT + 2 * slot as u32, f(s), f(t))),
            Sample4 { handle, s, t } => {
                line(&mut body, depth, &format!("let q{i} = tex({}, {}, {});", v(handle), f(s), f(t)));
                Some(format!("bitcast<u32>(q{i}.x)"))
            }
            Chan { of, c } => Some(format!("bitcast<u32>(q{of}[{c}])")),
            Store { slot: SHARED, shift, offset, index, value, .. } => {
                line(&mut body, depth, &format!("{} = {};", shared(shift, offset, index), v(value)));
                None
            }
            Store { slot, shift, offset, index, value, atom } => {
                let at = address(slot, shift, offset, index);
                line(&mut body, depth, &if atom { format!("wr({at}, rd({at}) + {});", v(value)) } else { format!("wr({at}, {});", v(value)) });
                None
            }
            Barrier => {
                line(&mut body, depth, "workgroupBarrier();");
                None
            }
            BlockBegin(m) => {
                line(&mut body, depth, &format!("if ({} != 0u) {{", v(m)));
                depth += 1;
                None
            }
            BlockEnd => {
                depth -= 1;
                line(&mut body, depth, "}");
                None
            }
            LoopHead => {
                line(&mut body, depth, "loop {");
                depth += 1;
                None
            }
            LoopBreak(running) => {
                line(&mut body, depth, &format!("if ({} == 0u) {{", v(running)));
                moves(&mut body, depth + 1, &rec.loops[loop_at].exits, &v);
                line(&mut body, depth + 1, "break;");
                line(&mut body, depth, "}");
                None
            }
            LoopEnd(more) => {
                moves(&mut body, depth, &rec.loops[loop_at].carried, &v);
                line(&mut body, depth, &format!("if ({} == 0u) {{ break; }}", v(more)));
                loop_at += 1;
                depth -= 1;
                line(&mut body, depth, "}");
                None
            }
        };
        let Some(expr) = expr else { continue };
        if matches!(op, Phi(_)) {
            // A loop's carried value: a variable where the loop starts, or at the top when something outside its scope reads it.
            if hoist[i as usize] {
                line(&mut tops, 1, &format!("var v{i}: u32;"));
                line(&mut body, depth, &format!("v{i} = {expr};"));
            } else {
                line(&mut body, depth, &format!("var v{i}: u32 = {expr};"));
            }
        } else if hoist[i as usize] {
            line(&mut tops, 1, &format!("var v{i}: u32;"));
            line(&mut body, depth, &format!("v{i} = {expr};"));
        } else {
            line(&mut body, depth, &format!("let v{i}: u32 = {expr};"));
        }
    }
    let mut s = String::from(HEAD);
    if rec.wls != 0 {
        s += &format!("var<workgroup> W: array<u32, {}>;\n", rec.wls.div_ceil(4));
    }
    s += &format!("@compute @workgroup_size({}, 1, 1)\nfn main(@builtin(global_invocation_id) g: vec3<u32>) {{\n    let gid = g.y * J[1] + g.x;\n    let z = J[{}];\n{}", 1u32 << rec.wg_log2, ZERO_AT, if barred(rec) { "" } else { "    if (gid >= J[0]) { return; }\n" });
    if loose {
        for k in 0..count {
            line(&mut s, 1, &format!("let c{k}: u32 = J[{}];", CONSTS_AT + k));
        }
    }
    s += &tops;
    s += &body;
    s += "}\n";
    s
}

fn line(out: &mut String, depth: usize, text: &str) {
    for _ in 0..depth {
        out.push_str("    ");
    }
    out.push_str(text);
    out.push('\n');
}

/// Each carried variable takes its new value, all read before any is written (one may be another's old value).
fn moves(out: &mut String, depth: usize, pairs: &[(u32, u32)], v: &dyn Fn(u32) -> String) {
    let changed: Vec<&(u32, u32)> = pairs.iter().filter(|(phi, new)| phi != new).collect();
    for (phi, new) in &changed {
        line(out, depth, &format!("let n{phi}: u32 = {};", v(*new)));
    }
    for (phi, _) in &changed {
        line(out, depth, &format!("v{phi} = n{phi};"));
    }
}
