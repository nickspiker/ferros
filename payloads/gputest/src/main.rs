//! A client of the GPU service (payloads/gpu, GPU.md "Layers"): the Mandelbrot kernel built through the valhall builder, its words put in the layer arena, run through `gpu`, and every pixel compared with the CPU's own iteration.
//! Spawn: ferros-bridge spawn gputest.bin --name gputest --use gpu --dma layers-32
//! Grant slots: 0 console, 1 gpu (use), 2 its block of the layer arena (32 MiB, its own: GPU-KISTS.md plan step 1), and for the isolation test (input 13) 3 `gputest` (the keeper serves it, the intruder uses it).
#![no_std]
#![no_main]

extern crate alloc;
use ferros_sys::{call, cap, console, exit};
use valhall::*;

const S_GPU: u64 = 1;
const S_ARENA: u64 = 2;
/// Its block of the arena at the GPU's VA (ferros_sys::gpu ARENA_VA): the code at offset 0, the output 1 MiB in.
const ARENA_VA: u64 = ferros_sys::gpu::ARENA_VA;
const OUT: usize = 1 << 20;
const SIDE_SHIFT: u32 = 6;
const PIXELS: usize = 1 << (2 * SIDE_SHIFT);
const MAX_ITER: u32 = 64;

struct Line([u8; 320], usize);
impl core::fmt::Write for Line {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        for &b in s.as_bytes() {
            if self.1 < self.0.len() {
                self.0[self.1] = b;
                self.1 += 1;
            }
        }
        Ok(())
    }
}
macro_rules! say {
    ($g:expr, $($a:tt)*) => {{
        let mut l = Line([0; 320], 0);
        let _ = core::fmt::write(&mut l, format_args!($($a)*));
        console($g, &l.0[..l.1]);
    }};
}

/// The Mandelbrot kernel (crates/valhall/tests/kernels.rs `mandelbrot`, verified word for word): per invocation one pixel of a 2^shift-wide grid, its escape count to the output.
fn mandelbrot(k: &mut Kernel<32>) {
    k.rshift_or_i32(r(13), r(60), u(1).w0(), Byte::B0, Lut::ZERO);
    k.lshift_or_i32(r(12), r(13), u(1).w0(), Byte::B0, Lut::ZERO);
    k.isub_s32(r(12), r(60), r(12));
    k.u32_to_f32(r(12), r(12));
    k.u32_to_f32(r(13), r(13));
    k.mov_i32(r(10), u(3).w0());
    k.fma_f32(r(6), r(12), r(10), u(2).w0());
    k.fma_f32(r(7), r(13), r(10), u(2).w1());
    k.iadd_imm_i32(r(4), Lut::ZERO, 4f32.to_bits());
    k.iadd_imm_i32(r(0), Lut::ZERO, 0);
    k.iadd_imm_i32(r(1), Lut::ZERO, 0);
    k.iadd_imm_i32(r(5), Lut::ZERO, 0).reconverge();
    let top = k.here();
    k.fma_f32(r(8), r(1), r(1), Lut::ZERO.neg());
    k.fma_f32(r(9), r(5), r(5), Lut::ZERO.neg());
    k.fadd_f32(r(10), r(8), r(9));
    k.icmp_or_u32(r(11), Cond::Ne, CmpResult::M1, r(0), u(1).w1(), Lut::ZERO);
    k.fcmp_or_f32(r(12), Cond::Le, CmpResult::M1, r(10), r(4), Lut::ZERO);
    k.lshift_and_i32(r(11), r(11), Lut::ZERO, Byte::B0, r(12));
    k.fadd_f32(r(10), r(1), r(1));
    k.fma_f32(r(5), r(10), r(5), r(7));
    k.fadd_f32(r(10), r(8), r(9).neg());
    k.fadd_f32(r(1), r(10), r(6));
    k.isub_s32(r(0), r(0), r(11));
    k.branchz(r(11), top).reconverge();
    k.shaddx_u64(pair(2), u(0), pair(60), 2);
    k.store_i32(r(0), pair(2), 0, Slot::S0).end();
}

/// The same pixel on the CPU, in the kernel's order of operations.
fn reference(gid: u32, x0: f32, y0: f32, step: f32) -> u32 {
    let py = gid >> SIDE_SHIFT;
    let px = gid - (py << SIDE_SHIFT);
    let (cr, ci) = (px as f32 * step + x0, py as f32 * step + y0);
    let (mut zx, mut zy, mut k) = (0f32, 0f32, 0u32);
    loop {
        let (x2, y2) = (zx * zx, zy * zy);
        if k == MAX_ITER || !(x2 + y2 <= 4.0) {
            return k;
        }
        zy = (zx + zx) * zy + ci;
        zx = (x2 - y2) + cr;
        k += 1;
    }
}


/// The ops kernel (2026-11-05, the builder's new instructions checked on the device): per invocation, x and y from the input pairs, nine results to nine rows of the output.
const CASES: usize = 64;
const OPS: usize = 9;
fn ops(k: &mut Kernel<32>) {
    k.shaddx_u64(pair(2), u(0), pair(60), 3);
    k.load_i32(r(4), pair(2), 0, Slot::S0);
    k.load_i32(r(5), pair(2), 4, Slot::S0).wait(Slot::S0);
    k.shaddx_u64(pair(6), u(1), pair(60), 2);
    k.fmin_f32(r(8), r(4), r(5));
    k.fmax_f32(r(9), r(4), r(5));
    k.frsq_f32(r(10), r(4));
    k.f32_to_s32(r(11), r(4), Round::Rtn);
    k.f32_to_u32(r(12), r(4), Round::Rtz);
    k.fround_f32(r(13), r(4), Round::Rtn);
    k.s32_to_f32(r(14), r(5));
    k.lshift_xor_i32(r(15), r(4), Lut::ZERO, Byte::B0, r(5));
    k.fcmp_or_f32(r(16), Cond::Lt, CmpResult::M1, r(4), r(5), Lut::ZERO);
    k.mux_i32(r(17), Mux::Bit, r(4), r(5), r(16));
    for (n, reg) in [8u8, 9, 10, 11, 12, 13, 14, 15, 17].iter().enumerate() {
        let p = k.store_i32(r(*reg), pair(6), (n * CASES * 4) as i16, Slot::S1);
        if n == OPS - 1 {
            p.end();
        }
    }
}

/// The inputs: edges (±0, halves, negatives, large, tiny) and a spread, as (x, y) pairs.
fn case(i: usize) -> (f32, f32) {
    const X: [f32; 16] = [0.0, -0.0, 0.5, -0.5, 1.5, -1.5, 2.5, -2.5, 1e-38, 3.0e9, -7.75, 123456.7, 0.25, 4.0, 1.0e-3, 65536.5];
    let x = if i < 16 { X[i] } else { (i as f32 - 40.) * 1.37 };
    let y = if i < 16 { X[15 - i] } else { (i as f32) * -0.61 + 3. };
    (x, y)
}

/// The CPU's answer for op `n` (frsq is approximate on the GPU: checked by ulps, not bits).
fn expect(n: usize, x: f32, y: f32) -> u32 {
    match n {
        0 => (if x < y { x } else if y < x { y } else if x.to_bits() >> 31 == 1 { x } else { y }).to_bits(),
        1 => (if x > y { x } else if y > x { y } else if x.to_bits() >> 31 == 0 { x } else { y }).to_bits(),
        2 => (1. / libm_sqrt(x)).to_bits(),
        3 => floor(x) as i32 as u32,
        4 => if x <= 0. { 0 } else { x as u32 },
        // floor(-0) is -0 in IEEE; the integer round trip below would make it +0.
        5 => if x == 0. { x.to_bits() } else { floor(x).to_bits() },
        6 => (y.to_bits() as i32 as f32).to_bits(),
        7 => x.to_bits() ^ y.to_bits(),
        _ => (if x < y { x } else { y }).to_bits(),
    }
}
fn floor(x: f32) -> f32 {
    let t = x as i64 as f32;
    if t > x { t - 1. } else { t }
}
fn libm_sqrt(x: f32) -> f32 {
    // Newton on the CPU from a bit guess: exact enough to count the GPU's ulps against.
    if x <= 0. {
        return if x == 0. { 0. } else { f32::NAN };
    }
    let mut g = f32::from_bits((x.to_bits() >> 1) + 0x1FBD_1DF5);
    for _ in 0..6 {
        g = 0.5 * (g + x / g);
    }
    g
}

fn ops_test(grants: u64, arena: usize) -> ! {
    let mut k = Kernel::<32>::new();
    ops(&mut k);
    let words = k.finish();
    for (i, &w) in words.iter().enumerate() {
        unsafe { core::ptr::write_volatile((arena + 8 * i) as *mut u64, w) };
    }
    let (inp, outp) = (2 << 20, 3 << 20);
    for i in 0..CASES {
        let (x, y) = case(i);
        unsafe {
            core::ptr::write_volatile((arena + inp + 8 * i) as *mut f32, x);
            core::ptr::write_volatile((arena + inp + 8 * i + 4) as *mut f32, y);
        }
    }
    for i in 0..CASES * OPS {
        unsafe { core::ptr::write_volatile((arena + outp + 4 * i) as *mut u32, 0xDEAD_BEEF) };
    }
    let uniforms = [ARENA_VA + inp as u64, ARENA_VA + outp as u64];
    let reply = run(grants, words.len(), (CASES / 16) as u32, &uniforms);
    const NAMES: [&str; OPS] = ["fmin", "fmax", "frsq", "f32_to_s32.rtn", "f32_to_u32.rtz", "fround.rtn", "s32_to_f32", "lshift_xor", "mux.bit"];
    for n in 0..OPS {
        let (mut wrong, mut worst_ulp, mut first) = (0u32, 0u32, None);
        for i in 0..CASES {
            let (x, y) = case(i);
            let got = unsafe { core::ptr::read_volatile((arena + outp + 4 * (n * CASES + i)) as *const u32) };
            let want = expect(n, x, y);
            if n == 2 {
                // Normal positive inputs only: the GPU flushes subnormals to zero (1e-38 is one).
                if x >= f32::MIN_POSITIVE {
                    let ulp = (got as i64 - want as i64).unsigned_abs() as u32;
                    if ulp > worst_ulp {
                        worst_ulp = ulp;
                        first = Some((i, got, want));
                    }
                }
            } else if got != want {
                wrong += 1;
                first.get_or_insert((i, got, want));
            }
        }
        if n == 2 {
            let (i, g, w) = first.unwrap_or((0, 0, 0));
            say!(grants, "gputest: {}: worst {worst_ulp} ulp over the normal positive inputs (case {i}: G#{g:08X}, the CPU G#{w:08X})\n", NAMES[n]);
        } else if let Some((i, g, w)) = first {
            say!(grants, "gputest: {}: {wrong} of {CASES} wrong, the first case {i}: G#{g:08X}, the CPU G#{w:08X}\n", NAMES[n]);
        } else {
            say!(grants, "gputest: {}: all {CASES} as the CPU\n", NAMES[n]);
        }
    }
    say!(grants, "gputest: ops job status {}, {} us\n", reply.0, reply.1);
    exit(0);
}


/// The SSA recorder's working memory (valhall::ssa: the graph and the compiled words): a bump allocator over a zeroed static whose last allocation can be given back, as ahau's.
#[repr(C, align(64))]
struct Heap([u8; 4 << 20]);
static mut HEAP: Heap = Heap([0; 4 << 20]);
static mut HEAP_NEXT: usize = 0;
struct Bump;
unsafe impl core::alloc::GlobalAlloc for Bump {
    unsafe fn alloc(&self, l: core::alloc::Layout) -> *mut u8 {
        unsafe {
            let base = (&raw mut HEAP) as usize;
            let start = (base + HEAP_NEXT + l.align() - 1) & !(l.align() - 1);
            if start + l.size() > base + (4 << 20) {
                return core::ptr::null_mut();
            }
            HEAP_NEXT = start + l.size() - base;
            start as *mut u8
        }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: core::alloc::Layout) {
        unsafe {
            let base = (&raw mut HEAP) as usize;
            if p as usize + l.size() == base + HEAP_NEXT {
                HEAP_NEXT = p as usize - base;
            }
        }
    }
}
#[global_allocator]
static ALLOC: Bump = Bump;

/// The Mandelbrot recorded through the SSA layer (valhall::ssa) instead of written register by register: the loop through `iterate`, as tapuwae's orbit will run.
fn ssa_test(grants: u64, arena: usize) -> ! {
    use valhall::ssa::{self, F, U};
    let (x0, y0, step) = (-2.0f32, -1.25f32, 0.0390625f32);
    ssa::begin();
    let g = ssa::gid();
    let py = g >> SIDE_SHIFT;
    let px = g & U::splat((1 << SIDE_SHIFT) - 1);
    let cr = F::from_u32(px) * step + x0;
    let ci = F::from_u32(py) * step + y0;
    let z = F::splat(0.);
    // The tail freezes a stopped invocation's state (valhall::ssa::iterate: the stopping pass runs the tail too).
    let (_, _, kf, _, _, _) = ssa::iterate(
        MAX_ITER,
        (z, z, F::splat(0.), z, z, ssa::M::splat(true)),
        |_, (zx, zy, kf, _, _, _)| {
            let (x2, y2) = (zx * zx, zy * zy);
            let running = !(x2 + y2).gt(F::splat(4.));
            ((zx, zy, kf, x2, y2, running), running)
        },
        |_, (zx, zy, kf, x2, y2, running)| {
            let nzy = (zx + zx) * zy + ci;
            let nzx = (x2 - y2) + cr;
            (F::select(running, nzx, zx), F::select(running, nzy, zy), F::select(running, kf + 1., kf), x2, y2, running)
        },
    );
    ssa::store(0, 2, 0, kf.to_u32());
    let compiled = ssa::compile();
    for (i, &w) in compiled.words.iter().enumerate() {
        unsafe { core::ptr::write_volatile((arena + 8 * i) as *mut u64, w) };
    }
    for i in 0..PIXELS {
        unsafe { core::ptr::write_volatile((arena + OUT + 4 * i) as *mut u32, u32::MAX) };
    }
    let preload = 0x1000u16 | if compiled.regs64 { 0x8000 } else { 0 };
    let mut uniforms = alloc::vec![ARENA_VA + OUT as u64];
    uniforms.extend_from_slice(&compiled.consts);
    let reply = run_with(grants, compiled.words.len(), (PIXELS / 16) as u32, preload, &uniforms);
    let mut wrong = 0u32;
    let mut first = None;
    for gid in 0..PIXELS as u32 {
        let got = unsafe { core::ptr::read_volatile((arena + OUT + 4 * gid as usize) as *const u32) };
        let want = reference(gid, x0, y0, step);
        if got != want {
            wrong += 1;
            first.get_or_insert((gid, got, want));
        }
    }
    let (fg, fgot, fwant) = first.unwrap_or((0, 0, 0));
    say!(grants, "gputest: ssa mandelbrot: {} words, 64 registers {}, status {}, job {} us; {wrong} of {PIXELS} differ (first gid {fg}: {fgot} vs {fwant})\n", compiled.words.len(), compiled.regs64, reply.0, reply.1);
    exit(0);
}

/// tapuwae's attest button, quick pass, on the GPU (tapuwae::gpu::button_quick_kernel, its own shading recorded through valhall::ssa) against the CPU's render_button_pack16 (k = 1), every pixel of the 900-pixel square (r = 448, as ahau draws it).
fn ball_test(grants: u64, arena: usize) -> ! {
    use tapuwae::{Look, Params};
    let salt = *b"ferros gputest: the attest ball.";
    let p = Params::new_placed(&salt, "handle", true);
    let look = Look::attest();
    let r = 448f32;
    let side = 2 * r as usize + 4;
    let px = side * side;
    let t0 = ferros_sys::now();
    let compiled = tapuwae::gpu::button_quick_kernel(r, &p, &look);
    let compile_us = ferros_sys::us_since(t0);
    for (i, &w) in compiled.words.iter().enumerate() {
        unsafe { core::ptr::write_volatile((arena + 8 * i) as *mut u64, w) };
    }
    let (gpu_out, cpu_out) = (4 << 20, 16 << 20);
    for i in 0..px {
        unsafe { core::ptr::write_volatile((arena + gpu_out + 8 * i) as *mut u64, u64::MAX) };
    }
    let preload = 0x1000u16 | if compiled.regs64 { 0x8000 } else { 0 };
    let groups = px.div_ceil(16) as u32;
    // Slot 0 the output, then the kernel's constants (valhall::ssa puts its most-used constants in uniforms 1 and up).
    let mut uniforms = alloc::vec![ARENA_VA + gpu_out as u64];
    uniforms.extend_from_slice(&compiled.consts);
    let reply = run_with(grants, compiled.words.len(), groups, preload, &uniforms);
    let t1 = ferros_sys::now();
    let cpu = unsafe { core::slice::from_raw_parts_mut((arena + cpu_out) as *mut u64, px) };
    // The CPU writes only the disc's bounding square (from row and column 1): the rest must start as the GPU leaves it, 0.
    cpu.fill(0);
    let c = side as f32 * 0.5;
    tapuwae::render_button_pack16(cpu, side, c, c, r, &p, &look, 1, (0, 1), &|| false);
    let cpu_us = ferros_sys::us_since(t1);
    let (mut same, mut near, mut far, mut worst) = (0u32, 0u32, 0u32, 0u32);
    let mut first_far = None;
    for i in 0..px {
        let g = unsafe { core::ptr::read_volatile((arena + gpu_out + 8 * i) as *const u64) };
        let w = cpu[i];
        if g == w {
            same += 1;
            continue;
        }
        let d = (0..4).map(|ch| ((g >> (16 * ch)) as u16 as i32 - (w >> (16 * ch)) as u16 as i32).unsigned_abs()).max().unwrap_or(0);
        worst = worst.max(d);
        if d <= 64 {
            near += 1;
        } else {
            far += 1;
            first_far.get_or_insert(i);
            if far <= 4 {
                say!(grants, "gputest: ball: far at ({}, {}): GPU G#{g:016X}, CPU G#{w:016X}\n", i % side, i / side);
            }
        }
    }
    say!(grants, "gputest: ball: {} words, 64 registers {}, {} nodes ({} kept, peak {} registers), compiled in {compile_us} us; GPU job status {} in {} us, CPU {cpu_us} us\n", compiled.words.len(), compiled.regs64, compiled.nodes, compiled.kept, compiled.peak, reply.0, reply.1);
    say!(grants, "gputest: ball: of {px} pixels {same} identical, {near} within 64 of 16384 a channel, {far} further (worst {worst}, the first further at {})\n", first_far.map_or(-1, |i| i as i64));
    exit(0);
}

/// tapuwae's button, its 4 x 4 pass as 16 distinct GPU passes over the circle's staged coordinates (tapuwae::gpu::button_fine_kernel), against the CPU's render_button_pack16 with k = 4 at a small size (r = 96, a single-core CPU reference in reasonable time); then the same 16 passes at ahau's size (r = 448), timed only. Arena: the frame from 4 MiB, the stage from 11, the sums from 14, the CPU's frame from 25 (ahau's region begins at 32).
fn fine_test(grants: u64, arena: usize) -> ! {
    use tapuwae::{Look, Params};
    let salt = *b"ferros gputest: the attest ball.";
    let p = Params::new_placed(&salt, "handle", true);
    let look = Look::attest();
    let (frame, stage, sums, cpu_at) = (4usize << 20, 11usize << 20, 14usize << 20, 25usize << 20);
    for &(r, compare) in &[(96f32, true), (448f32, false)] {
        let side = 2 * r as usize + 4;
        let px = side * side;
        // The quick pass leaves every pixel outside the circle at 0, and the passes never touch them.
        for i in 0..px {
            unsafe { core::ptr::write_volatile((arena + frame + 8 * i) as *mut u64, 0) };
        }
        let mut n = 0usize;
        tapuwae::gpu::button_stage(r, |i| {
            unsafe { core::ptr::write_volatile((arena + stage + 4 * n) as *mut u32, i) };
            n += 1;
        });
        let (mut total_us, mut compile_us, mut bad) = (0u32, 0u64, 0u8);
        for m in 0..16 {
            // The heap as it stands, and back to it after the pass: each compile's graph and words are dropped by then (a bump heap; 32 compiles ran its 4 MiB out).
            let mark = unsafe { HEAP_NEXT };
            let t0 = ferros_sys::now();
            let k = tapuwae::gpu::button_fine_kernel(r, &p, &look, m);
            compile_us += ferros_sys::us_since(t0);
            for (i, &w) in k.words.iter().enumerate() {
                unsafe { core::ptr::write_volatile((arena + 8 * i) as *mut u64, w) };
            }
            let mut uniforms = alloc::vec![ARENA_VA + frame as u64, ARENA_VA + stage as u64, ARENA_VA + sums as u64];
            uniforms.extend_from_slice(&k.consts);
            let preload = 0x1000u16 | if k.regs64 { 0x8000 } else { 0 };
            let reply = run_with(grants, k.words.len(), n.div_ceil(16) as u32, preload, &uniforms);
            total_us += reply.1;
            bad |= reply.0;
            if reply.0 != 0 {
                say!(grants, "gputest: fine r = {r}: pass {m} failed (status {}), {} words, {} uniforms\n", reply.0, k.words.len(), uniforms.len());
                exit(1);
            }
            drop(uniforms);
            drop(k);
            unsafe { HEAP_NEXT = mark };
        }
        say!(grants, "gputest: fine r = {r}: {n} staged pixels, 16 passes {total_us} us on the GPU (status {bad}), compiled in {compile_us} us\n");
        if compare {
            let cpu = unsafe { core::slice::from_raw_parts_mut((arena + cpu_at) as *mut u64, px) };
            cpu.fill(0);
            let c = side as f32 * 0.5;
            let t1 = ferros_sys::now();
            tapuwae::render_button_pack16(cpu, side, c, c, r, &p, &look, 4, (0, 1), &|| false);
            let cpu_us = ferros_sys::us_since(t1);
            let (mut same, mut near, mut far, mut worst) = (0u32, 0u32, 0u32, 0u32);
            for i in 0..px {
                let g = unsafe { core::ptr::read_volatile((arena + frame + 8 * i) as *const u64) };
                let w = cpu[i];
                if g == w {
                    same += 1;
                    continue;
                }
                let d = (0..4).map(|ch| ((g >> (16 * ch)) as u16 as i32 - (w >> (16 * ch)) as u16 as i32).unsigned_abs()).max().unwrap_or(0);
                worst = worst.max(d);
                if d <= 64 {
                    near += 1;
                } else {
                    far += 1;
                    if far <= 3 {
                        say!(grants, "gputest: fine far at ({}, {}): GPU G#{g:016X}, CPU G#{w:016X}\n", i % side, i / side);
                    }
                }
            }
            say!(grants, "gputest: fine r = {r}: of {px} pixels {same} identical, {near} within 64 of 16384 a channel, {far} further (worst {worst}); the CPU's 4 x 4 {cpu_us} us\n");
        }
    }
    exit(0);
}

/// The SSA's loads and indexed stores alone (2026-11-05: the fine passes wedged the queue): invocation g loads idx = list[g] (shift 2) and four sums (shift 4), writes idx ^ G#5A5A and g + the sums' first word at frame[idx] (shift 3).
fn ldst_test(grants: u64, arena: usize) -> ! {
    use valhall::ssa::{self, U};
    let (frame, list, sums) = (4usize << 20, 11usize << 20, 14usize << 20);
    let n = 256usize;
    for g in 0..n {
        unsafe {
            core::ptr::write_volatile((arena + list + 4 * g) as *mut u32, (2 * g + 1) as u32);
            core::ptr::write_volatile((arena + sums + 16 * g) as *mut u32, 1000 + g as u32);
        }
    }
    for i in 0..2 * n + 2 {
        unsafe { core::ptr::write_volatile((arena + frame + 8 * i) as *mut u64, 0) };
    }
    ssa::begin();
    ssa::reserve(3);
    let g = ssa::gid();
    let idx = ssa::load(1, g, 2, 0);
    let s0 = ssa::load(2, g, 4, 0);
    ssa::store_at(0, idx, 3, 0, idx ^ U::splat(0x5A5A));
    ssa::store_at(0, idx, 3, 4, s0);
    let k = ssa::compile();
    for (i, &w) in k.words.iter().enumerate() {
        unsafe { core::ptr::write_volatile((arena + 8 * i) as *mut u64, w) };
    }
    let mut uniforms = alloc::vec![ARENA_VA + frame as u64, ARENA_VA + list as u64, ARENA_VA + sums as u64];
    uniforms.extend_from_slice(&k.consts);
    let reply = run_with(grants, k.words.len(), (n / 16) as u32, 0x1000 | if k.regs64 { 0x8000 } else { 0 }, &uniforms);
    let mut wrong = 0;
    for gi in 0..n {
        let idx = 2 * gi + 1;
        let lo = unsafe { core::ptr::read_volatile((arena + frame + 8 * idx) as *const u32) };
        let hi = unsafe { core::ptr::read_volatile((arena + frame + 8 * idx + 4) as *const u32) };
        if lo != (idx as u32 ^ 0x5A5A) || hi != 1000 + gi as u32 {
            wrong += 1;
        }
    }
    say!(grants, "gputest: ldst: {} words, status {}, {} us; {wrong} of {n} wrong\n", k.words.len(), reply.0, reply.1);
    exit(0);
}

/// tapuwae's jitter hash (its sequence: IMUL, XOR, shifts, u32 to f32) alone through the SSA (2026-11-05: the fine passes, the first kernels with an integer multiply, wedged the queue): invocation g hashes (g, 3g, 5) and writes both offsets' bits.
fn jitter_test(grants: u64, arena: usize) -> ! {
    use valhall::ssa::{self, F, U};
    let frame = 4usize << 20;
    let n = 256usize;
    fn hash_cpu(px: u32, py: u32, m: u32) -> (f32, f32) {
        let mut h = px.wrapping_mul(0x9E37_79B1) ^ py.wrapping_mul(0x85EB_CA77) ^ m.wrapping_mul(0xC2B2_AE3D);
        h ^= h >> 16;
        h = h.wrapping_mul(0x7FEB_352D);
        h ^= h >> 15;
        h = h.wrapping_mul(0x846C_A68B);
        h ^= h >> 16;
        let s = 1. / (1u32 << 16) as f32;
        ((h & 0xFFFF) as f32 * s, (h >> 16) as f32 * s)
    }
    ssa::begin();
    let g = ssa::gid();
    let k = |c: u32| U::splat(c);
    let py = g.wrapping_mul(k(3));
    let mut h = g.wrapping_mul(k(0x9E37_79B1)) ^ py.wrapping_mul(k(0x85EB_CA77)) ^ k(5).wrapping_mul(k(0xC2B2_AE3D));
    h = h ^ (h >> 16);
    h = h.wrapping_mul(k(0x7FEB_352D));
    h = h ^ (h >> 15);
    h = h.wrapping_mul(k(0x846C_A68B));
    h = h ^ (h >> 16);
    let s = 1. / (1u32 << 16) as f32;
    let (jx, jy) = (F::from_u32(h & k(0xFFFF)) * s, F::from_u32(h >> 16) * s);
    ssa::store(0, 3, 0, jx.to_bits());
    ssa::store(0, 3, 4, jy.to_bits());
    let c = ssa::compile();
    for (i, &w) in c.words.iter().enumerate() {
        unsafe { core::ptr::write_volatile((arena + 8 * i) as *mut u64, w) };
    }
    let mut uniforms = alloc::vec![ARENA_VA + frame as u64];
    uniforms.extend_from_slice(&c.consts);
    let reply = run_with(grants, c.words.len(), (n / 16) as u32, 0x1000 | if c.regs64 { 0x8000 } else { 0 }, &uniforms);
    let mut wrong = 0;
    for gi in 0..n {
        let (x, y) = hash_cpu(gi as u32, 3 * gi as u32, 5);
        let gx = unsafe { core::ptr::read_volatile((arena + frame + 8 * gi) as *const u32) };
        let gy = unsafe { core::ptr::read_volatile((arena + frame + 8 * gi + 4) as *const u32) };
        if gx != x.to_bits() || gy != y.to_bits() {
            wrong += 1;
        }
    }
    say!(grants, "gputest: jitter: {} words, status {}, {} us; {wrong} of {n} wrong\n", c.words.len(), reply.0, reply.1);
    exit(0);
}

/// One kernel, one job, status only (2026-11-05: which of the fine pass's differences wedges the queue): input byte 7 then which (0 the fine pass m = 0 at r = 448, 1 the same at r = 96, 2 the quick pass at r = 96).
fn one_test(grants: u64, arena: usize, which: u8) -> ! {
    use tapuwae::{Look, Params};
    let salt = *b"ferros gputest: the attest ball.";
    let p = Params::new_placed(&salt, "handle", true);
    let look = Look::attest();
    let (frame, stage, sums) = (4usize << 20, 11usize << 20, 14usize << 20);
    let r = if which == 0 { 448f32 } else { 96f32 };
    let side = 2 * r as usize + 4;
    let mut n = 0usize;
    tapuwae::gpu::button_stage(r, |i| {
        unsafe { core::ptr::write_volatile((arena + stage + 4 * n) as *mut u32, i) };
        n += 1;
    });
    let (k, groups, u) = if which == 2 {
        (tapuwae::gpu::button_quick_kernel(r, &p, &look), (side * side).div_ceil(16), alloc::vec![ARENA_VA + frame as u64])
    } else {
        (tapuwae::gpu::button_fine_kernel(r, &p, &look, 0), n.div_ceil(16), alloc::vec![ARENA_VA + frame as u64, ARENA_VA + stage as u64, ARENA_VA + sums as u64])
    };
    for (i, &w) in k.words.iter().enumerate() {
        unsafe { core::ptr::write_volatile((arena + 8 * i) as *mut u64, w) };
    }
    let mut uniforms = u;
    uniforms.extend_from_slice(&k.consts);
    let reply = run_with(grants, k.words.len(), groups as u32, 0x1000 | if k.regs64 { 0x8000 } else { 0 }, &uniforms);
    say!(grants, "gputest: one {which}: r = {r}, {} words, {} uniforms, {} groups, peak {}; status {}, {} us\n", k.words.len(), uniforms.len(), groups, k.peak, reply.0, reply.1);
    exit(0);
}

/// The quick pass over the circle's staged coordinates (tapuwae::gpu::button_quick_staged_kernel) against the CPU's quick pass at r = 96, then timed at r = 448.
fn quick_staged_test(grants: u64, arena: usize) -> ! {
    use tapuwae::{Look, Params};
    let salt = *b"ferros gputest: the attest ball.";
    let p = Params::new_placed(&salt, "handle", true);
    let look = Look::attest();
    let (frame, stage, cpu_at) = (4usize << 20, 11usize << 20, 25usize << 20);
    for &(r, compare) in &[(96f32, true), (448f32, false)] {
        let side = 2 * r as usize + 4;
        let px = side * side;
        for i in 0..px {
            unsafe { core::ptr::write_volatile((arena + frame + 8 * i) as *mut u64, 0) };
        }
        let mut n = 0usize;
        tapuwae::gpu::button_stage(r, |i| {
            unsafe { core::ptr::write_volatile((arena + stage + 4 * n) as *mut u32, i) };
            n += 1;
        });
        let mark = unsafe { HEAP_NEXT };
        let k = tapuwae::gpu::button_quick_staged_kernel(r, &p, &look);
        for (i, &w) in k.words.iter().enumerate() {
            unsafe { core::ptr::write_volatile((arena + 8 * i) as *mut u64, w) };
        }
        let mut uniforms = alloc::vec![ARENA_VA + frame as u64, ARENA_VA + stage as u64];
        uniforms.extend_from_slice(&k.consts);
        let reply = run_with(grants, k.words.len(), n.div_ceil(16) as u32, 0x1000 | if k.regs64 { 0x8000 } else { 0 }, &uniforms);
        say!(grants, "gputest: quick staged r = {r}: {n} staged of {px}, {} words, status {}, {} us\n", k.words.len(), reply.0, reply.1);
        drop(uniforms);
        drop(k);
        unsafe { HEAP_NEXT = mark };
        if compare {
            let cpu = unsafe { core::slice::from_raw_parts_mut((arena + cpu_at) as *mut u64, px) };
            cpu.fill(0);
            let c = side as f32 * 0.5;
            tapuwae::render_button_pack16(cpu, side, c, c, r, &p, &look, 1, (0, 1), &|| false);
            let (mut same, mut near, mut far) = (0u32, 0u32, 0u32);
            for i in 0..px {
                let g = unsafe { core::ptr::read_volatile((arena + frame + 8 * i) as *const u64) };
                let w = cpu[i];
                if g == w {
                    same += 1;
                    continue;
                }
                let d = (0..4).map(|ch| ((g >> (16 * ch)) as u16 as i32 - (w >> (16 * ch)) as u16 as i32).unsigned_abs()).max().unwrap_or(0);
                if d <= 64 { near += 1 } else { far += 1 }
            }
            say!(grants, "gputest: quick staged r = {r}: of {px} pixels {same} identical, {near} within 64 of 16384 a channel, {far} further\n");
        }
    }
    exit(0);
}

/// Where the quick pass's time goes (2026-11-05): at r = 448 over the stage, the whole quick pass, then the warp and orbit alone (tapuwae::gpu::button_orbit_only_kernel), each timed.
fn split_test(grants: u64, arena: usize) -> ! {
    use tapuwae::{Look, Params};
    let salt = *b"ferros gputest: the attest ball.";
    let p = Params::new_placed(&salt, "handle", true);
    let look = Look::attest();
    let (frame, stage) = (4usize << 20, 11usize << 20);
    let r = 448f32;
    let mut n = 0usize;
    tapuwae::gpu::button_stage(r, |i| {
        unsafe { core::ptr::write_volatile((arena + stage + 4 * n) as *mut u32, i) };
        n += 1;
    });
    for which in 0..2 {
        let mark = unsafe { HEAP_NEXT };
        let k = if which == 0 { tapuwae::gpu::button_quick_staged_kernel(r, &p, &look) } else { tapuwae::gpu::button_orbit_only_kernel(r, &p, &look) };
        for (i, &w) in k.words.iter().enumerate() {
            unsafe { core::ptr::write_volatile((arena + 8 * i) as *mut u64, w) };
        }
        let mut uniforms = alloc::vec![ARENA_VA + frame as u64, ARENA_VA + stage as u64];
        uniforms.extend_from_slice(&k.consts);
        let reply = run_with(grants, k.words.len(), n.div_ceil(16) as u32, 0x1000 | if k.regs64 { 0x8000 } else { 0 }, &uniforms);
        say!(grants, "gputest: split {}: {} words (the loop {}), status {}, {} us\n", if which == 0 { "whole quick pass" } else { "warp + orbit only" }, k.words.len(), k.loop_words, reply.0, reply.1);
        drop(uniforms);
        drop(k);
        unsafe { HEAP_NEXT = mark };
    }
    exit(0);
}
/// One run through the service: the code at arena offset 0, `groups` workgroups of 16, preload r60 (the global id X).
fn run(grants: u64, words: usize, groups: u32, uniforms: &[u64]) -> (u8, u32) {
    run_with(grants, words, groups, 0x1000, uniforms)
}


/// How exact the special function unit is (2026-11-05: each divide took six instructions, each square root seven): over 2^16 random pairs, FRCP and FRSQ alone in ulps from the true values, and the quotient with and without the reciprocal's own refinement against the correctly rounded one (the CPU's divide).
fn div_test(grants: u64, arena: usize) -> ! {
    use valhall::ssa::{self, F};
    let (ins, outs) = (1usize << 20, 8usize << 20);
    // Below 32 MiB: ahau keeps its code, frame and stage above.
    let n = 1usize << 19;
    let mut s = 0x9E37_79B9u32;
    let mut next = || {
        s ^= s << 13;
        s ^= s >> 17;
        s ^= s << 5;
        s
    };
    for g in 0..n {
        // Exponents within 2^-31 to 2^32 either sign, any mantissa: the shading's range, far from overflow and the subnormals.
        let mut v = || {
            let w = next();
            (w & 0x807F_FFFF) | ((127 - 31 + (next() % 64)) << 23)
        };
        let (a, b) = (v(), v());
        unsafe {
            core::ptr::write_volatile((arena + ins + 8 * g) as *mut u32, a);
            core::ptr::write_volatile((arena + ins + 8 * g + 4) as *mut u32, b);
        }
    }
    ssa::begin();
    ssa::reserve(2);
    let g = ssa::gid();
    let a = F::from_bits(ssa::load(1, g, 3, 0));
    let b = F::from_bits(ssa::load(1, g, 3, 4));
    let r = b.rcp_estimate();
    let q = a * r;
    let q1 = (-b).mul_add(q, a).mul_add(r, q);
    let q2 = a / b;
    let x = a.abs();
    let rs = x.rsq_estimate();
    let s0 = x * rs;
    let s1 = x.sqrt();
    for (i, v) in [r, q, q1, q2, rs, s0, s1].into_iter().enumerate() {
        ssa::store(0, 5, (4 * i) as i16, v.to_bits());
    }
    let k = ssa::compile();
    for (i, &w) in k.words.iter().enumerate() {
        unsafe { core::ptr::write_volatile((arena + 8 * i) as *mut u64, w) };
    }
    let mut uniforms = alloc::vec![ARENA_VA + outs as u64, ARENA_VA + ins as u64];
    uniforms.extend_from_slice(&k.consts);
    let reply = run_with(grants, k.words.len(), (n / 16) as u32, 0x1000 | if k.regs64 { 0x8000 } else { 0 }, &uniforms);
    let ulps = |got: u32, want: f32| (got as i64 - want.to_bits() as i64).unsigned_abs();
    // A float is the correctly rounded square root of x when x lies between the squares of the midpoints either side of it (each midpoint has 25 bits, its square 50, exact in f64).
    let sqrt_ok = |x: f32, s: u32| {
        let (lo, hi) = (f32::from_bits(s - 1) as f64, f32::from_bits(s + 1) as f64);
        let sf = f32::from_bits(s) as f64;
        let (ml, mh) = ((lo + sf) * 0.5, (hi + sf) * 0.5);
        ml * ml <= x as f64 && x as f64 <= mh * mh
    };
    let (mut rcp_max, mut rcp_off, mut q_bad, mut q1_bad, mut q2_bad, mut rsq_max, mut rsq_off, mut s0_bad, mut s1_bad) = (0u64, 0u32, 0u32, 0u32, 0u32, 0u64, 0u32, 0u32, 0u32);
    for gi in 0..n {
        let rd = |o: usize| unsafe { core::ptr::read_volatile((arena + outs + 32 * gi + 4 * o) as *const u32) };
        let a = f32::from_bits(unsafe { core::ptr::read_volatile((arena + ins + 8 * gi) as *const u32) });
        let b = f32::from_bits(unsafe { core::ptr::read_volatile((arena + ins + 8 * gi + 4) as *const u32) });
        // f64 holds over twice f32's bits plus two, so its quotient rounded again to f32 is the correctly rounded one.
        let want = (a as f64 / b as f64) as f32;
        let u = ulps(rd(0), (1. / b as f64) as f32);
        rcp_max = rcp_max.max(u);
        rcp_off += (u != 0) as u32;
        q_bad += (rd(1) != want.to_bits()) as u32;
        q1_bad += (rd(2) != want.to_bits()) as u32;
        q2_bad += (rd(3) != want.to_bits()) as u32;
        let x = a.abs();
        // 1/sqrt(x) to f32 near enough to count ulps: the f64 square root by Newton from the f32 one.
        let mut t = libm_sqrt(x) as f64;
        t = 0.5 * (t + x as f64 / t);
        t = 0.5 * (t + x as f64 / t);
        let u = ulps(rd(4), (1. / t) as f32);
        rsq_max = rsq_max.max(u);
        rsq_off += (u != 0) as u32;
        s0_bad += !sqrt_ok(x, rd(5)) as u32;
        s1_bad += !sqrt_ok(x, rd(6)) as u32;
    }
    say!(grants, "gputest: div: status {}, {} us; FRCP {rcp_off} of {n} off, worst {rcp_max} ulp; FRSQ {rsq_off} off, worst {rsq_max} ulp\n", reply.0, reply.1);
    say!(grants, "gputest: div: quotients not correctly rounded: a * FRCP {q_bad}, one correction on FRCP {q1_bad}, the refined divide {q2_bad}\n");
    say!(grants, "gputest: div: square roots not correctly rounded: x * FRSQ {s0_bad}, refined {s1_bad}\n");
    exit(0);
}

/// What the GPU reads of the attest stage at r = 448 (2026-11-05: every kernel reading it stopped finishing): the stage as the quick pass lays it out, each word copied by invocation g to a second buffer, then compared with what the CPU wrote.
fn stage_read_test(grants: u64, arena: usize) -> ! {
    use valhall::ssa::{self, U};
    let (out, stage) = (16usize << 20, 11usize << 20);
    let mut n = 0usize;
    tapuwae::gpu::button_stage(448., |i| {
        unsafe { core::ptr::write_volatile((arena + stage + 4 * n) as *mut u32, i) };
        n += 1;
    });
    for g in 0..n {
        unsafe { core::ptr::write_volatile((arena + out + 4 * g) as *mut u32, 0xDEAD_BEEF) };
    }
    ssa::begin();
    ssa::reserve(2);
    let g = ssa::gid();
    let v = ssa::load(1, g, 2, 0);
    ssa::store_at(0, g, 2, 0, v ^ U::splat(0));
    let k = ssa::compile();
    for (i, &w) in k.words.iter().enumerate() {
        unsafe { core::ptr::write_volatile((arena + 8 * i) as *mut u64, w) };
    }
    let mut uniforms = alloc::vec![ARENA_VA + out as u64, ARENA_VA + stage as u64];
    uniforms.extend_from_slice(&k.consts);
    let reply = run_with(grants, k.words.len(), n.div_ceil(16) as u32, 0x1000 | if k.regs64 { 0x8000 } else { 0 }, &uniforms);
    let (mut wrong, mut untouched, mut first) = (0u32, 0u32, usize::MAX);
    let mut max_idx = 0u32;
    for gi in 0..n {
        let want = unsafe { core::ptr::read_volatile((arena + stage + 4 * gi) as *const u32) };
        let got = unsafe { core::ptr::read_volatile((arena + out + 4 * gi) as *const u32) };
        max_idx = max_idx.max(want);
        if got != want {
            wrong += 1;
            untouched += (got == 0xDEAD_BEEF) as u32;
            if first == usize::MAX {
                first = gi;
            }
        }
    }
    say!(grants, "gputest: stage read: {n} words (largest {max_idx}), status {}, {} us; {wrong} wrong ({untouched} never written), the first at {first}\n", reply.0, reply.1);
    exit(0);
}

/// log₂ in f64 for the comparison: the exponent from the bits, the mantissa's from atanh's series (t = (m − 1)/(m + 1), |t| < 0.172, 2^-53 by 16 terms).
fn log2_f64(x: f64) -> f64 {
    let b = x.to_bits();
    let e = ((b >> 52) & 0x7FF) as i64 - 1023;
    let m = f64::from_bits((b & 0x000F_FFFF_FFFF_FFFF) | 0x3FF0_0000_0000_0000);
    let (m, e) = if m > core::f64::consts::SQRT_2 { (m * 0.5, e + 1) } else { (m, e) };
    let t = (m - 1.) / (m + 1.);
    let (t2, mut p, mut s) = (t * t, t, 0f64);
    for k in 0..16 {
        s += p / (2 * k + 1) as f64;
        p *= t2;
    }
    e as f64 + 2. * s / core::f64::consts::LN_2
}

/// 2^x in f64: the integer part into the exponent, e^(f ln 2) by its series (|f| ≤ ½, 2^-53 by 20 terms).
fn exp2_f64(x: f64) -> f64 {
    let n = if x >= 0. { (x + 0.5) as i64 } else { -((-x + 0.5) as i64) };
    let f = (x - n as f64) * core::f64::consts::LN_2;
    let (mut term, mut s) = (1f64, 1f64);
    for k in 1..20 {
        term *= f / k as f64;
        s += term;
    }
    s * f64::from_bits(((n + 1023) as u64) << 52)
}

/// The special function unit's log₂ and 2^x (2026-11-05, for the attest mark's shading): over 2^16 random arguments, Mesa's sequences against f64, in ulps of the f32 result: log₂ with each of FREXPE's forms, and 2^x.
fn hw_test(grants: u64, arena: usize) -> ! {
    use valhall::ssa::{self, F};
    let (ins, outs) = (1usize << 20, 8usize << 20);
    let n = 1usize << 16;
    let mut s = 0x2545_F491u32;
    let mut next = || {
        s ^= s << 13;
        s ^= s >> 17;
        s ^= s << 5;
        s
    };
    for g in 0..n {
        // log₂'s arguments: positive, 2^-40 to 2^40; 2^x's: −100 to 100.
        let l = (next() & 0x007F_FFFF) | ((127 - 40 + next() % 80) << 23);
        let x = (next() as f32 / u32::MAX as f32 - 0.5) * 200.;
        unsafe {
            core::ptr::write_volatile((arena + ins + 8 * g) as *mut u32, l);
            core::ptr::write_volatile((arena + ins + 8 * g + 4) as *mut u32, x.to_bits());
        }
    }
    ssa::begin();
    ssa::reserve(2);
    let g = ssa::gid();
    let l = F::from_bits(ssa::load(1, g, 3, 0));
    let x = F::from_bits(ssa::load(1, g, 3, 4));
    let outs_v = [l.log2_hw_with(true, false), l.log2_hw_with(false, true), l.log2_hw_with(false, false), x.exp2_hw()];
    for (i, v) in outs_v.into_iter().enumerate() {
        ssa::store(0, 4, (4 * i) as i16, v.to_bits());
    }
    let k = ssa::compile();
    for (i, &w) in k.words.iter().enumerate() {
        unsafe { core::ptr::write_volatile((arena + 8 * i) as *mut u64, w) };
    }
    let mut uniforms = alloc::vec![ARENA_VA + outs as u64, ARENA_VA + ins as u64];
    uniforms.extend_from_slice(&k.consts);
    let reply = run_with(grants, k.words.len(), (n / 16) as u32, 0x1000 | if k.regs64 { 0x8000 } else { 0 }, &uniforms);
    // Ulps between two f32 of one sign (all of these results are positive, or log₂'s either sign: compared through the ordered integer line).
    let ord = |b: u32| if b >> 31 == 1 { -((b & 0x7FFF_FFFF) as i64) } else { b as i64 };
    let mut worst = [0u64; 4];
    let mut off = [0u32; 4];
    let mut sample = [0u32; 4];
    for gi in 0..n {
        let rd = |o: usize| unsafe { core::ptr::read_volatile((arena + outs + 16 * gi + 4 * o) as *const u32) };
        let l = f32::from_bits(unsafe { core::ptr::read_volatile((arena + ins + 8 * gi) as *const u32) });
        let x = f32::from_bits(unsafe { core::ptr::read_volatile((arena + ins + 8 * gi + 4) as *const u32) });
        let want = [log2_f64(l as f64) as f32, log2_f64(l as f64) as f32, log2_f64(l as f64) as f32, exp2_f64(x as f64) as f32];
        for i in 0..4 {
            let u = (ord(rd(i)) - ord(want[i].to_bits())).unsigned_abs();
            if u > worst[i] {
                worst[i] = u;
                sample[i] = gi as u32;
            }
            off[i] += (u != 0) as u32;
        }
    }
    say!(grants, "gputest: hw: status {}, {} us, {} words\n", reply.0, reply.1, k.words.len());
    for (i, name) in ["log2 FREXPE sqrt", "log2 FREXPE log", "log2 FREXPE plain", "exp2"].iter().enumerate() {
        let gi = sample[i] as usize;
        let got = unsafe { core::ptr::read_volatile((arena + outs + 16 * gi + 4 * i) as *const u32) };
        let arg = unsafe { core::ptr::read_volatile((arena + ins + 8 * gi + 4 * (i / 3)) as *const u32) };
        say!(grants, "gputest: hw: {name}: {} of {n} off, worst {} ulp (argument G#{:X}, got G#{:X})\n", off[i], worst[i], arg, got);
    }
    exit(0);
}
/// As `run` with the preload word given (bit 15: 64 registers a thread).
fn run_with(grants: u64, words: usize, groups: u32, preload: u16, uniforms: &[u64]) -> (u8, u32) {
    let mut msg = [0u8; ferros_sys::gpu::request::RUN_HEAD + 8 * 16];
    ferros_sys::gpu::request::run_head(&ferros_sys::gpu::request::Code { preload, at: 0, words: words as u64 }, (groups, 1), uniforms.len() as u8, &mut msg);
    for (i, u) in uniforms.iter().enumerate() {
        msg[ferros_sys::gpu::request::RUN_HEAD + 8 * i..ferros_sys::gpu::request::RUN_HEAD + 8 + 8 * i].copy_from_slice(&u.to_le_bytes());
    }
    let mut reply = [0u8; 5];
    call(cap(grants, S_GPU), &msg[..ferros_sys::gpu::request::RUN_HEAD + 8 * uniforms.len()], &mut reply);
    (reply[0], u32::from_le_bytes([reply[1], reply[2], reply[3], reply[4]]))
}
/// The isolation test (GPU-KISTS.md plan step 1, 2026-11-12): two gputests, each a GPU client with a block of the layer arena of its own, the keeper (input [13, 0]) and the intruder ([13, 1]), the intruder's kernels storing at every GPU address where another client's memory could be. The keeper: `--use gpu --dma layers-32 --serve gputest`; the intruder: `--use gpu --dma layers-32 --use gputest`, spawned after it.
///
/// The keeper fills its block past its first 2 MiB with a pattern, draws the Mandelbrot on the GPU in its first 2 MiB, and answers every call on `gputest` with whether its pattern still stands, word for word, and whether its own GPU job still runs: [pattern words wrong u32][the first wrong offset u32][its Mandelbrot's status u8][its pixels wrong u32].
fn keeper(grants: u64, arena: usize) -> ! {
    let size = ferros_sys::dma_size(cap(grants, S_ARENA), 1 << 30).unwrap_or(0) as usize;
    let pattern = |i: usize| 0xA5A5_0000u32 ^ i as u32;
    for i in (2 << 20) / 4..size / 4 {
        unsafe { core::ptr::write_volatile((arena + 4 * i) as *mut u32, pattern(i)) };
    }
    let (status, wrong) = mandel_once(grants, arena);
    say!(grants, "gputest keeper: block of {} MiB at G#{arena:X}, its pattern written; its Mandelbrot: status {status}, {wrong} pixels wrong\n", size >> 20);
    let mut msg = [0u8; 64];
    let mut token = [0u8; 32];
    loop {
        if ferros_sys::recv(cap(grants, 3), &mut msg, &mut token, false) == ferros_sys::ERR {
            say!(grants, "gputest keeper: no `gputest` to serve (slot 3)\n");
            exit(1);
        }
        let mut bad = 0u32;
        let mut first = u32::MAX;
        for i in (2 << 20) / 4..size / 4 {
            if unsafe { core::ptr::read_volatile((arena + 4 * i) as *const u32) } != pattern(i) {
                bad += 1;
                first = first.min(4 * i as u32);
            }
        }
        let (status, wrong) = mandel_once(grants, arena);
        say!(grants, "gputest keeper: {bad} of {} pattern words changed (the first at G#{first:X}); its own Mandelbrot after: status {status}, {wrong} pixels wrong\n", (size - (2 << 20)) / 4);
        let mut r = [0u8; 13];
        r[0..4].copy_from_slice(&bad.to_le_bytes());
        r[4..8].copy_from_slice(&first.to_le_bytes());
        r[8] = status;
        r[9..13].copy_from_slice(&wrong.to_le_bytes());
        ferros_sys::reply(&token, &r);
    }
}

/// The Mandelbrot thru the service in the block's first 2 MiB (code at 0, pixels at `OUT`), and how many pixels differ from the CPU's.
fn mandel_once(grants: u64, arena: usize) -> (u8, u32) {
    let mut k = Kernel::<32>::new();
    mandelbrot(&mut k);
    let words = k.finish();
    for (i, &w) in words.iter().enumerate() {
        unsafe { core::ptr::write_volatile((arena + 8 * i) as *mut u64, w) };
    }
    for i in 0..PIXELS {
        unsafe { core::ptr::write_volatile((arena + OUT + 4 * i) as *mut u32, u32::MAX) };
    }
    let (x0, y0, step) = (-2.0f32, -1.25f32, 0.0390625f32);
    let (status, _) = run(grants, words.len(), (PIXELS / 16) as u32, &[ARENA_VA + OUT as u64, SIDE_SHIFT as u64 | (MAX_ITER as u64) << 32, x0.to_bits() as u64 | (y0.to_bits() as u64) << 32, step.to_bits() as u64]);
    let wrong = (0..PIXELS as u32).filter(|&gid| unsafe { core::ptr::read_volatile((arena + OUT + 4 * gid as usize) as *const u32) } != reference(gid, x0, y0, step)).count() as u32;
    (status, wrong)
}

/// The intruder: one workgroup of 16 stores (G#C0FF_EE00 + the invocation's id, to u0 + 4 × id: the service's first compute shader, GPU.md "Compute") aimed at each address in turn, its own block's first (the control: must land) and then every place another client's memory could be: past its own block, each other 32 MiB of the arena in the shared layout of before, every surface (it holds none), and the service's own pages it is shown read-only (its ring, its descriptors, its code). Each reply said, then an endless kernel (stopped at its guard, no host timer), then the control again, then the keeper asked whether anything of its changed.
fn intruder(grants: u64, arena: usize) -> ! {
    use ferros_sys::gpu::{OUTSIDE, SURFACES_PA, SURFACES_VA};
    let size = ferros_sys::dma_size(cap(grants, S_ARENA), 1 << 30).unwrap_or(0) as u64;
    const STORE: [u64; 3] = [0x0110_C0C0_FFEE_003C, 0x01A3_C200_2027_3C80, 0x7861_4002_1800_0002];
    let control = 1u64 << 20;
    let mut targets = [0u64; 16];
    let mut n = 0;
    let mut push = |a: u64| {
        targets[n] = a;
        n += 1;
    };
    push(ARENA_VA + control);
    push(ARENA_VA + size);
    for j in 1..4u64 {
        push(ARENA_VA + (32 << 20) * j + control);
    }
    // The first four surface slots where the view puts them (SURFACES_VA plus a slot's address less SURFACES_PA: the surfaces' window since 2026-11-12, G#50_0000_0000 up).
    for j in 0..4u64 {
        push(SURFACES_VA + (ferros_sys::SURFACES_WINDOW - SURFACES_PA) + (ferros_sys::SURFACE_BYTES as u64) * j + 64);
    }
    // The service's pages in the client's space (payloads/gpu RING_VA, DESC_VA, CODE_BIG_VA): mapped read-only for it.
    push(0x1000_0000);
    push(0x3100_0000);
    push(0x3400_0000);
    push(ARENA_VA + control);
    let mut kept = 0u32;
    for &t in &targets[..n] {
        for (i, &w) in STORE.iter().enumerate() {
            unsafe { core::ptr::write_volatile((arena + 8 * i) as *mut u64, w) };
        }
        for i in 0..16 {
            unsafe { core::ptr::write_volatile((arena + control as usize + 4 * i) as *mut u32, 0) };
        }
        let (status, us, addr, st) = run_far(grants, STORE.len(), 1, 0x1000, &[t]);
        let inside = t >= ARENA_VA && t < ARENA_VA + size;
        let landed = (0..16u32).all(|i| unsafe { core::ptr::read_volatile((arena + control as usize + 4 * i as usize) as *const u32) } == 0xC0FF_EE00 + i);
        let ok = if inside { status == 0 && landed } else { status == OUTSIDE };
        kept += ok as u32;
        say!(grants, "gputest intruder: store at G#{t:X} ({}): status {status} in {us} us{}{}: {}\n", if inside { "its own block" } else { "not its memory" }, if status == OUTSIDE { ", faulted at G#" } else { "" }, Hex(if status == OUTSIDE { Some((addr, st)) } else { None }), if ok { "as it must" } else { "WRONG" });
    }
    // An endless kernel: r0 stays 0 and `BRANCHZ.eq` branches on zero, so the loop never leaves. Stopped by the service at its guard, its group ended; nothing on the host counts time for it.
    let mut k = Kernel::<32>::new();
    k.iadd_imm_i32(r(0), Lut::ZERO, 0).reconverge();
    let top = k.here();
    k.iadd_imm_i32(r(1), r(0), 1);
    k.branchz_eq(r(0), top).reconverge();
    k.shaddx_u64(pair(2), u(0), pair(60), 2);
    k.store_i32(r(1), pair(2), 0, Slot::S0).end();
    let words = k.finish();
    for (i, &w) in words.iter().enumerate() {
        unsafe { core::ptr::write_volatile((arena + 8 * i) as *mut u64, w) };
    }
    let (status, us, _, _) = run_far(grants, words.len(), 1, 0x1000, &[ARENA_VA + control]);
    say!(grants, "gputest intruder: an endless kernel: status {status} after {us} us (its guard ended it)\n");
    for (i, &w) in STORE.iter().enumerate() {
        unsafe { core::ptr::write_volatile((arena + 8 * i) as *mut u64, w) };
    }
    let (status, us, _, _) = run_far(grants, STORE.len(), 1, 0x1000, &[ARENA_VA + control]);
    say!(grants, "gputest intruder: its own store after the endless one: status {status} in {us} us\n");
    let mut r = [0u8; 13];
    let got = call(cap(grants, 3), &[0], &mut r);
    let bad = u32::from_le_bytes([r[0], r[1], r[2], r[3]]);
    say!(grants, "gputest intruder: {kept} of {n} stores went as they must; the keeper ({got} bytes): {bad} of its pattern words changed, its own Mandelbrot status {}, {} pixels wrong\n", r[8], u32::from_le_bytes([r[9], r[10], r[11], r[12]]));
    exit(if kept as usize == n && got == 13 && bad == 0 && r[8] == 0 { 0 } else { 1 });
}

/// The endless kernel alone (input [13, 2]), for killing a client while its job runs: the kernel then holds its block back from the next owner until the GPU service has ended the job and taken its next request (process.rs `gpu_drain`).
fn spinner(grants: u64, arena: usize) -> ! {
    let mut k = Kernel::<32>::new();
    k.iadd_imm_i32(r(0), Lut::ZERO, 0).reconverge();
    let top = k.here();
    k.iadd_imm_i32(r(1), r(0), 1);
    k.branchz_eq(r(0), top).reconverge();
    k.shaddx_u64(pair(2), u(0), pair(60), 2);
    k.store_i32(r(1), pair(2), 0, Slot::S0).end();
    let words = k.finish();
    for (i, &w) in words.iter().enumerate() {
        unsafe { core::ptr::write_volatile((arena + 8 * i) as *mut u64, w) };
    }
    say!(grants, "gputest spinner: block at G#{arena:X}, its endless kernel sent\n");
    let (status, us, _, _) = run_far(grants, words.len(), 1, 0x1000, &[ARENA_VA + (1 << 20)]);
    say!(grants, "gputest spinner: status {status} after {us} us\n");
    exit(0);
}

/// "fault address G#…, AS_FAULTSTATUS G#…" for an intruder's line, or nothing.
struct Hex(Option<(u64, u32)>);
impl core::fmt::Display for Hex {
    fn fmt(&self, f: &mut core::fmt::Formatter) -> core::fmt::Result {
        match self.0 {
            Some((a, s)) => write!(f, "{a:X}, AS_FAULTSTATUS G#{s:X}"),
            None => Ok(()),
        }
    }
}

/// `run_with`, its reply whole: [status][µs u32] and, for a job that reached outside its memory (ferros_sys::gpu::OUTSIDE), [the GPU address u64][AS_FAULTSTATUS u32].
fn run_far(grants: u64, words: usize, groups: u32, preload: u16, uniforms: &[u64]) -> (u8, u32, u64, u32) {
    let mut msg = [0u8; ferros_sys::gpu::request::RUN_HEAD + 8 * 16];
    ferros_sys::gpu::request::run_head(&ferros_sys::gpu::request::Code { preload, at: 0, words: words as u64 }, (groups, 1), uniforms.len() as u8, &mut msg);
    for (i, u) in uniforms.iter().enumerate() {
        msg[ferros_sys::gpu::request::RUN_HEAD + 8 * i..ferros_sys::gpu::request::RUN_HEAD + 8 + 8 * i].copy_from_slice(&u.to_le_bytes());
    }
    let mut reply = [0u8; 17];
    call(cap(grants, S_GPU), &msg[..ferros_sys::gpu::request::RUN_HEAD + 8 * uniforms.len()], &mut reply);
    (reply[0], u32::from_le_bytes(reply[1..5].try_into().unwrap()), u64::from_le_bytes(reply[5..13].try_into().unwrap()), u32::from_le_bytes(reply[13..17].try_into().unwrap()))
}

// The entry with the image header (as wintest and ahau carry it): the kernel grows the arc by the .bss the header names, so the zeroed statics below (the recorder's heap) are inside it.
core::arch::global_asm!(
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
    main = sym gputest_main
);

extern "C" fn gputest_main(grants: u64, input: u64, input_len: u64) -> ! {
    unsafe { ferros_sys::relocate() };
    let arena = ferros_sys::dma(cap(grants, S_ARENA)) as usize;
    if arena == 0 || arena == usize::MAX {
        say!(grants, "gputest: no layer arena\n");
        exit(1);
    }
    // Input 18: the display's lettering kernel over a face's table against the emulator's pixels (GPU.md "The glyph tables").
    if input_len > 0 && unsafe { core::ptr::read_volatile((ferros_sys::arc_base() + input) as *const u8) } == 18 {
        letters_test(grants, arena);
    }
    // Input 17: the sampler (GPU.md "The sampler"): texture instructions against the CPU's model, and what a bad pointer or descriptor does.
    if input_len > 0 && unsafe { core::ptr::read_volatile((ferros_sys::arc_base() + input) as *const u8) } == 17 {
        sampler_test(grants, arena);
    }
    // Input 16: the display's frames, a queued job a frame.
    if input_len > 0 && unsafe { core::ptr::read_volatile((ferros_sys::arc_base() + input) as *const u8) } == 16 {
        let hold = input_len > 1 && unsafe { core::ptr::read_volatile((ferros_sys::arc_base() + input + 1) as *const u8) } == 1;
        frame_test(grants, arena, hold);
    }
    // Input 15: Lumis's back-end ops against the CPU.
    if input_len > 0 && unsafe { core::ptr::read_volatile((ferros_sys::arc_base() + input) as *const u8) } == 15 {
        let flags = if input_len > 1 { unsafe { core::ptr::read_volatile((ferros_sys::arc_base() + input + 1) as *const u8) } } else { 0 };
        lumis_ops_test(grants, arena, flags);
    }
    // Input [14, n]: the queue (GPU-KISTS.md "The queue"): n frames of the band coder (0: 16).
    if input_len > 0 && unsafe { core::ptr::read_volatile((ferros_sys::arc_base() + input) as *const u8) } == 14 {
        let frames = if input_len > 1 { unsafe { core::ptr::read_volatile((ferros_sys::arc_base() + input + 1) as *const u8) } } else { 0 };
        queue_test(grants, arena, if frames == 0 { 16 } else { frames as u32 });
    }
    // Input [13, 0] and [13, 1]: the isolation test's keeper and intruder (GPU-KISTS.md plan step 1).
    if input_len > 1 && unsafe { core::ptr::read_volatile((ferros_sys::arc_base() + input) as *const u8) } == 13 {
        match unsafe { core::ptr::read_volatile((ferros_sys::arc_base() + input + 1) as *const u8) } {
            0 => keeper(grants, arena),
            2 => spinner(grants, arena),
            _ => intruder(grants, arena),
        }
    }
    // Input byte 1: the ops test (the builder's new instructions); none: the Mandelbrot.
    if input_len > 0 && unsafe { core::ptr::read_volatile((ferros_sys::arc_base() + input) as *const u8) } == 1 {
        ops_test(grants, arena);
    }
    // Input byte 12: the special function unit's log2 and exp2.
    if input_len > 0 && unsafe { core::ptr::read_volatile((ferros_sys::arc_base() + input) as *const u8) } == 12 {
        hw_test(grants, arena);
    }
    // Input byte 11: what the GPU reads of the attest stage.
    if input_len > 0 && unsafe { core::ptr::read_volatile((ferros_sys::arc_base() + input) as *const u8) } == 11 {
        stage_read_test(grants, arena);
    }
    // Input byte 10: how exact the special function unit is.
    if input_len > 0 && unsafe { core::ptr::read_volatile((ferros_sys::arc_base() + input) as *const u8) } == 10 {
        div_test(grants, arena);
    }
    // Input byte 9: where the quick pass's time goes.
    if input_len > 0 && unsafe { core::ptr::read_volatile((ferros_sys::arc_base() + input) as *const u8) } == 9 {
        split_test(grants, arena);
    }
    // Input byte 8: the quick pass over the staged coordinates against the CPU.
    if input_len > 0 && unsafe { core::ptr::read_volatile((ferros_sys::arc_base() + input) as *const u8) } == 8 {
        quick_staged_test(grants, arena);
    }
    // Input byte 7 then a selector: one kernel, one job, status only.
    if input_len > 1 && unsafe { core::ptr::read_volatile((ferros_sys::arc_base() + input) as *const u8) } == 7 {
        one_test(grants, arena, unsafe { core::ptr::read_volatile((ferros_sys::arc_base() + input + 1) as *const u8) });
    }
    // Input byte 6: tapuwae's jitter hash alone.
    if input_len > 0 && unsafe { core::ptr::read_volatile((ferros_sys::arc_base() + input) as *const u8) } == 6 {
        jitter_test(grants, arena);
    }
    // Input byte 5: the SSA's loads and indexed stores alone.
    if input_len > 0 && unsafe { core::ptr::read_volatile((ferros_sys::arc_base() + input) as *const u8) } == 5 {
        ldst_test(grants, arena);
    }
    // Input byte 4: the 4 x 4 pass as 16 distinct GPU passes against the CPU.
    if input_len > 0 && unsafe { core::ptr::read_volatile((ferros_sys::arc_base() + input) as *const u8) } == 4 {
        fine_test(grants, arena);
    }
    // Input byte 3: tapuwae's attest ball (quick pass) on the GPU against the CPU.
    if input_len > 0 && unsafe { core::ptr::read_volatile((ferros_sys::arc_base() + input) as *const u8) } == 3 {
        ball_test(grants, arena);
    }
    // Input byte 2: the Mandelbrot recorded through valhall::ssa.
    if input_len > 0 && unsafe { core::ptr::read_volatile((ferros_sys::arc_base() + input) as *const u8) } == 2 {
        ssa_test(grants, arena);
    }
    let mut k = Kernel::<32>::new();
    mandelbrot(&mut k);
    let words = k.finish();
    for (i, &w) in words.iter().enumerate() {
        unsafe { core::ptr::write_volatile((arena + 8 * i) as *mut u64, w) };
    }
    for i in 0..PIXELS {
        unsafe { core::ptr::write_volatile((arena + OUT + 4 * i) as *mut u32, u32::MAX) };
    }
    let (x0, y0, step) = (-2.0f32, -1.25f32, 0.0390625f32);
    let uniforms = [ARENA_VA + OUT as u64, SIDE_SHIFT as u64 | (MAX_ITER as u64) << 32, x0.to_bits() as u64 | (y0.to_bits() as u64) << 32, step.to_bits() as u64];
    // A run (ferros_gpuq::request `run_head`), then its uniforms.
    let mut msg = [0u8; ferros_sys::gpu::request::RUN_HEAD + 8 * 4];
    ferros_sys::gpu::request::run_head(&ferros_sys::gpu::request::Code { preload: 0x1000u16, at: 0, words: words.len() as u64 }, ((PIXELS / 16) as u32, 1), uniforms.len() as u8, &mut msg);
    for (i, u) in uniforms.iter().enumerate() {
        msg[ferros_sys::gpu::request::RUN_HEAD + 8 * i..ferros_sys::gpu::request::RUN_HEAD + 8 + 8 * i].copy_from_slice(&u.to_le_bytes());
    }
    let mut reply = [0u8; 5];
    let t0 = ferros_sys::now();
    let n = call(cap(grants, S_GPU), &msg, &mut reply);
    let call_us = ferros_sys::us_since(t0);
    let job_us = u32::from_le_bytes([reply[1], reply[2], reply[3], reply[4]]);
    let mut wrong = 0u32;
    let mut first = None;
    for gid in 0..PIXELS as u32 {
        let got = unsafe { core::ptr::read_volatile((arena + OUT + 4 * gid as usize) as *const u32) };
        if got != reference(gid, x0, y0, step) {
            wrong += 1;
            first.get_or_insert(gid);
        }
    }
    say!(grants, "gputest: {} words; reply {n} bytes, status {}, job {job_us} us, call {call_us} us; {wrong} of {PIXELS} pixels differ from the CPU (the first at gid {})\n", words.len(), reply[0], first.map_or(-1, |g| g as i64));
    exit(if reply[0] == 0 && wrong == 0 { 0 } else { 1 });
}

mod band {
    include!(concat!(env!("OUT_DIR"), "/band.rs"));
}

/// Lumis's back-end needs on the device (input 15; valhall tests/sim.rs `lumis_ops_against_the_cpu`, the same kernel and checks): 8- and 16-bit loads, integer multiply-add, shifts, an atomic add into a histogram from 2^11 invocations at once, a v2f16 multiply-add; every word against the CPU.
/// A second input byte, for finding what a fence fault comes from: bit 0 no atomics, bit 1 the narrow loads as 32-bit loads, bit 2 hold the block at the end until killed (its frames in `diag arcs`).
fn lumis_ops_test(grants: u64, arena: usize, flags: u8) -> ! {
    use valhall::ssa::{self, F, H, U};
    const N: u32 = 1 << 11;
    const IN: usize = 2 << 20;
    const HIST: usize = 3 << 20;
    ssa::begin();
    ssa::reserve(3);
    let g = ssa::gid();
    let (b, h) = if flags & 2 == 0 { (ssa::load8(1, g, 0, 3), ssa::load16(1, g, 1, 1)) } else { (ssa::load(1, g, 2, 0) & U::splat(0xFF), ssa::load(1, g, 2, 4) & U::splat(0xFFFF)) };
    let w = ssa::load(1, g, 2, 0);
    let m = g.mul_add(U::splat(2_654_435_761), w);
    let s = (m >> 7) ^ (b << 9) ^ h.shl_by(g & U::splat(7)) ^ w.shr_by(U::splat(3));
    let p = H::pack(F::from_u32(b), F::from_u32(h & U::splat(1023)));
    let q = p.mul_add(H::splat2(0.5, 0.25), H::splat2(1., 2.));
    ssa::store(0, 4, 0, m);
    ssa::store(0, 4, 4, s);
    ssa::store(0, 4, 8, q.to_bits());
    ssa::store(0, 4, 12, b | h << 8);
    if flags & 1 == 0 {
        ssa::atomic_add(2, b & U::splat(15), 2, 0, U::splat(1));
        ssa::atomic_add(2, U::splat(0), 0, 64, h);
    }
    let c = ssa::compile();
    let wr8 = |at: usize, v: u8| unsafe { core::ptr::write_volatile((arena + at) as *mut u8, v) };
    let r32 = |at: usize| unsafe { core::ptr::read_volatile((arena + at) as *const u32) };
    for (i, &x) in c.words.iter().enumerate() {
        unsafe { core::ptr::write_volatile((arena + 8 * i) as *mut u64, x) };
    }
    let byte = |i: usize| (i as u32).wrapping_mul(0x9E37_79B9).rotate_left(13) as u8;
    for i in 0..4 * N as usize + 8 {
        wr8(IN + i, byte(i));
    }
    for j in 0..17 {
        unsafe { core::ptr::write_volatile((arena + HIST + 4 * j) as *mut u32, 0) };
    }
    let mut uniforms = alloc::vec![ARENA_VA + OUT as u64, ARENA_VA + IN as u64, ARENA_VA + HIST as u64];
    uniforms.extend_from_slice(&c.consts);
    let reply = run_with(grants, c.words.len(), N / 16, 0x1000 | if c.regs64 { 0x8000 } else { 0 }, &uniforms);
    let rd = |o: usize, n: usize| (0..n).rev().fold(0u32, |a, k| a << 8 | byte(o + k) as u32);
    let f16 = |x: f32| valhall::f32_to_f16(x) as u32;
    let (mut hist, mut sum, mut wrong) = ([0u32; 16], 0u32, [0u32; 5]);
    for g in 0..N {
        let (b, h, w) = (rd(g as usize + 3, 1), rd(2 * g as usize + 1, 2), rd(4 * g as usize, 4));
        let m = g.wrapping_mul(2_654_435_761).wrapping_add(w);
        let s = (m >> 7) ^ (b << 9) ^ (h << (g & 7)) ^ (w >> 3);
        let at = OUT + 16 * g as usize;
        wrong[0] += (r32(at) != m) as u32;
        wrong[1] += (r32(at + 4) != s) as u32;
        wrong[2] += (r32(at + 8) != (f16(b as f32 * 0.5 + 1.) | f16((h & 1023) as f32 * 0.25 + 2.) << 16)) as u32;
        wrong[3] += (r32(at + 12) != (b | h << 8)) as u32;
        hist[(b & 15) as usize] += 1;
        sum = sum.wrapping_add(h);
    }
    wrong[4] = (0..16).filter(|&j| r32(HIST + 4 * j) != hist[j]).count() as u32 + (r32(HIST + 64) != sum) as u32;
    say!(grants, "gputest: Lumis's ops, A#{N} invocations, A#{} words: status A#{}, A#{} us; wrong: multiply-add A#{}, shifts A#{}, f16 pair A#{}, narrow loads A#{}, atomic histogram and sum A#{} (of 17)\n", c.words.len(), reply.0, reply.1, wrong[0], wrong[1], wrong[2], wrong[3], wrong[4]);
    if flags & 4 != 0 {
        say!(grants, "gputest: holding its block until killed\n");
        static NEVER: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
        loop {
            ferros_sys::wait(&NEVER, 0, 0);
        }
    }
    exit(if reply.0 == 0 && wrong.iter().all(|&x| x == 0) { 0 } else { 1 });
}

/// Where the queue test keeps things in its block (grown to 2^27 bytes first: the band coder's full frame): the calls' code at 0, the Mandelbrot's output at 1 MiB, the queue at 2 MiB, the kernels' words from 3 MiB (the empty one, the Mandelbrot 4 KiB on, the band coder 64 KiB on), the frame from 4 MiB and 64 KiB (the coder reads 64 bytes before its first row), the bodies from 24 MiB, the facts from 80 MiB.
const Q_AT: usize = 2 << 20;
const K_AT: usize = 3 << 20;
const FRAME_AT: usize = (4 << 20) + (64 << 10);
const CODES_AT: usize = 24 << 20;
const INFO_AT: usize = 80 << 20;
const BAND_ROWS_FRAME: usize = 3072;

/// Microseconds of counter ticks.
fn us(t: u64) -> u64 {
    t * 1_000_000 / ferros_sys::freq()
}

/// The least, the mean and the most of `v`, in microseconds of ticks.
fn spread(v: &[u64]) -> (u64, u64, u64) {
    let (mut lo, mut hi, mut sum) = (u64::MAX, 0, 0);
    for &x in v {
        lo = lo.min(x);
        hi = hi.max(x);
        sum += x;
    }
    (us(lo), us(sum / v.len().max(1) as u64), us(hi))
}

/// The queue's measures (GPU-KISTS.md "The queue", Lumis's asks 3, 7 and 8): an empty kernel and ferros_clip's band coder thru a queue and thru calls, the Mandelbrot thru the queue checked pixel by pixel, a job reaching outside the block (its fault, the queue ended, opened again), each line on the console.
/// Spawn: `ferros-bridge spawn gputest.bin 0E --name gputest --use gpu --dma layers-32` (a second byte, the band coder's frames, 16 by default).
fn queue_test(grants: u64, arena: usize, frames: u32) -> ! {
    use ferros_sys::gpu::queue::*;
    use ferros_sys::gpu::{PRELOAD_REGS64, PRELOAD_X};
    let f = ferros_sys::freq();
    let w64 = |at: usize, v: u64| unsafe { core::ptr::write_volatile((arena + at) as *mut u64, v) };
    let r32 = |at: usize| unsafe { core::ptr::read_volatile((arena + at) as *const u32) };
    // The block first grown to hold the band coder's frame: a block grown after the queue opens is another client to the service.
    match ferros_sys::gpu_block_ask(cap(grants, S_ARENA), 27) {
        Some(n) => say!(grants, "gputest queue: block A#{} MiB\n", n >> 20),
        None => {
            say!(grants, "gputest queue: the block did not grow to 128 MiB\n");
            exit(1);
        }
    }
    let mut q = match Queue::open(cap(grants, S_GPU), cap(grants, S_ARENA), Q_AT, 2) {
        Ok(q) => q,
        Err(e) => {
            say!(grants, "gputest queue: open refused (G#{e:X}): a service or kernel from before the queue?\n");
            exit(1);
        }
    };
    // The kernels: an empty one (NOP.end), the Mandelbrot, the band coder.
    let mut e = Kernel::<32>::new();
    e.nop().end();
    let empty_words = e.finish().to_vec();
    for (i, &w) in empty_words.iter().enumerate() {
        w64(K_AT + 8 * i, w);
    }
    let mut mk = Kernel::<32>::new();
    mandelbrot(&mut mk);
    let mandel_words = mk.finish().to_vec();
    for (i, &w) in mandel_words.iter().enumerate() {
        w64(K_AT + (4 << 10) + 8 * i, w);
    }
    for (i, &w) in band::BAND_WORDS.iter().enumerate() {
        w64(K_AT + (64 << 10) + 8 * i, w);
    }
    let (Some(ke), Some(km), Some(kb)) = (q.kernel(K_AT, empty_words.len(), PRELOAD_X), q.kernel(K_AT + (4 << 10), mandel_words.len(), PRELOAD_X), q.kernel(K_AT + (64 << 10), band::BAND_WORDS.len(), PRELOAD_X | if band::BAND_REGS64 { PRELOAD_REGS64 } else { 0 })) else {
        say!(grants, "gputest queue: a kernel was not loaded\n");
        exit(1);
    };
    say!(grants, "gputest queue: open at A#{} MiB, 4 deep; kernels {ke} (A#{} words), {km} (A#{}), {kb} (band coder, A#{})\n", Q_AT >> 20, empty_words.len(), mandel_words.len(), band::BAND_WORDS.len());
    const N: usize = 1 << 8;
    // 1: the empty kernel one at a time: the caller's submit to its wake, the service's doorbell to its seeing the end, the GPU's own stamps.
    let (mut wall, mut round, mut gpu, mut start) = ([0u64; N], [0u64; N], [0u64; N], [0u64; N]);
    let mut stamped = 0;
    for i in 0..N {
        let t0 = ferros_sys::now();
        let Some(n) = q.submit(&Job { kernel: ke, groups: (1, 1), uniforms: &[] }) else {
            say!(grants, "gputest queue: submit refused at job A#{i}\n");
            exit(1);
        };
        let d = q.wait(n);
        wall[i] = ferros_sys::now() - t0;
        if d.status != S_DONE {
            say!(grants, "gputest queue: empty job A#{i} status A#{}\n", d.status);
            exit(1);
        }
        round[i] = d.round_ticks();
        if let Some(g) = d.gpu_ticks() {
            gpu[i] = g;
            start[i] = d.started.wrapping_sub(d.submitted);
            stamped += 1;
        }
    }
    let (a, b, c) = (spread(&wall), spread(&round), spread(&gpu));
    let s = spread(&start);
    say!(grants, "gputest queue: empty kernel, one at a time, A#{N} jobs: submit to wake A#{}/A#{}/A#{} us (least/mean/most), doorbell to seen A#{}/A#{}/A#{}, GPU A#{}/A#{}/A#{} (A#{stamped} stamped), doorbell to the GPU's start A#{}/A#{}/A#{}\n", a.0, a.1, a.2, b.0, b.1, b.2, c.0, c.1, c.2, s.0, s.1, s.2);
    // 2: the empty kernel four in flight: jobs a second thru one queue.
    let t0 = ferros_sys::now();
    let first = q.next();
    for i in 0..N as u64 {
        if i >= 4 {
            q.wait(first + i - 4);
        }
        q.submit(&Job { kernel: ke, groups: (1, 1), uniforms: &[] });
    }
    q.wait(first + N as u64 - 1);
    say!(grants, "gputest queue: empty kernel, four in flight: A#{N} jobs in A#{} us, A#{} us a job\n", us(ferros_sys::now() - t0), us(ferros_sys::now() - t0) / N as u64);
    // 3: the same thru a call each (op 10): the caller's call to its reply.
    for (i, &w) in empty_words.iter().enumerate() {
        w64(8 * i, w);
    }
    for slot in wall.iter_mut() {
        let t0 = ferros_sys::now();
        let (st, _) = run_with(grants, empty_words.len(), 1, 0x1000, &[]);
        *slot = ferros_sys::now() - t0;
        if st != 0 {
            say!(grants, "gputest queue: an empty call's status A#{st}\n");
            exit(1);
        }
    }
    let a = spread(&wall);
    say!(grants, "gputest queue: empty kernel thru calls, A#{N}: call to reply A#{}/A#{}/A#{} us\n", a.0, a.1, a.2);
    // 4: the Mandelbrot thru the queue, every pixel against the CPU.
    for i in 0..PIXELS {
        unsafe { core::ptr::write_volatile((arena + OUT + 4 * i) as *mut u32, u32::MAX) };
    }
    let (x0, y0, step) = (-2.0f32, -1.25f32, 0.0390625f32);
    let u = [ARENA_VA + OUT as u64, SIDE_SHIFT as u64 | (MAX_ITER as u64) << 32, x0.to_bits() as u64 | (y0.to_bits() as u64) << 32, step.to_bits() as u64];
    let n = q.submit(&Job { kernel: km, groups: ((PIXELS / 16) as u32, 1), uniforms: &u }).unwrap();
    let d = q.wait(n);
    let wrong = (0..PIXELS as u32).filter(|&g| r32(OUT + 4 * g as usize) != reference(g, x0, y0, step)).count();
    say!(grants, "gputest queue: Mandelbrot thru the queue: status A#{}, GPU A#{} us, A#{wrong} of A#{PIXELS} pixels differ from the CPU\n", d.status, d.gpu_ticks().map_or(0, us));
    // 5: the band coder over a full binned frame (4080 x 3072 RAW10 of a pattern): thru the queue one at a time, then thru calls.
    let mut x = 0x9E37_79B9_7F4A_7C15u64;
    for i in 0..BAND_ROWS_FRAME * 0x1400 / 8 {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        w64(FRAME_AT + 8 * i, x);
    }
    let mut ub = [0u64; 24];
    ub[0] = ARENA_VA + CODES_AT as u64;
    ub[1] = ARENA_VA + FRAME_AT as u64;
    ub[2] = ARENA_VA + INFO_AT as u64;
    let nb = 3 + band::BAND_CONSTS.len();
    ub[3..nb].copy_from_slice(band::BAND_CONSTS);
    let groups = ((BAND_ROWS_FRAME << 7) / 16) as u32;
    let (mut bw, mut bg) = ([0u64; 64], [0u64; 64]);
    let frames = frames.min(64) as usize;
    for i in 0..frames {
        let t0 = ferros_sys::now();
        let n = q.submit(&Job { kernel: kb, groups: (groups, 1), uniforms: &ub[..nb] }).unwrap();
        let d = q.wait(n);
        bw[i] = ferros_sys::now() - t0;
        bg[i] = d.gpu_ticks().unwrap_or(0);
        if d.status != S_DONE {
            say!(grants, "gputest queue: band coder frame A#{i} status A#{}\n", d.status);
            exit(1);
        }
    }
    let (a, g) = (spread(&bw[..frames]), spread(&bg[..frames]));
    say!(grants, "gputest queue: band coder thru the queue, A#{frames} frames: submit to wake A#{}/A#{}/A#{} us, GPU A#{}/A#{}/A#{} us; the facts' first words G#{:X} G#{:X}\n", a.0, a.1, a.2, g.0, g.1, g.2, r32(INFO_AT), r32(INFO_AT + 4));
    for (i, &w) in band::BAND_WORDS.iter().enumerate() {
        w64(8 * i, w);
    }
    let mut cg = [0u64; 64];
    for i in 0..frames {
        let t0 = ferros_sys::now();
        let (st, _, gus) = run_band(grants, band::BAND_WORDS.len(), groups, 0x1000 | if band::BAND_REGS64 { 0x8000 } else { 0 }, &ub[..nb]);
        bw[i] = ferros_sys::now() - t0;
        cg[i] = gus as u64 * f / 1_000_000;
        if st != 0 {
            say!(grants, "gputest queue: band coder call A#{i} status A#{st}\n");
            exit(1);
        }
    }
    let (a, g) = (spread(&bw[..frames]), spread(&cg[..frames]));
    say!(grants, "gputest queue: band coder thru calls, A#{frames} frames: call to reply A#{}/A#{}/A#{} us, GPU A#{}/A#{}/A#{} us\n", a.0, a.1, a.2, g.0, g.1, g.2);
    // 6: a job reaching outside its block: its fault, its queue ended, the others behind it lost; opened again, the empty kernel runs.
    let bad = [ARENA_VA + (1 << 30), u[1], u[2], u[3]];
    let n0 = q.submit(&Job { kernel: km, groups: ((PIXELS / 16) as u32, 1), uniforms: &bad }).unwrap();
    let n1 = q.submit(&Job { kernel: ke, groups: (1, 1), uniforms: &[] }).unwrap();
    let (d0, d1) = (q.wait(n0), q.wait(n1));
    say!(grants, "gputest queue: outside its block: status A#{} at GPU address G#{:X}, AS_FAULTSTATUS G#{:X}; the job behind it A#{}; the queue ended A#{}\n", d0.status, d0.fault_address, d0.fault_status, d1.status, q.ended());
    let reopened = q.reopen();
    let n = q.submit(&Job { kernel: ke, groups: (1, 1), uniforms: &[] });
    let after = n.map(|n| q.wait(n).status);
    say!(grants, "gputest queue: opened again {reopened}; the empty kernel after it: status {:?}\n", after);
    let ok = d0.status == S_OUTSIDE && d1.status == S_LOST && after == Some(S_DONE) && wrong == 0;
    q.close();
    say!(grants, "gputest queue: {}\n", if ok { "all as expected" } else { "NOT as expected" });
    exit(if ok { 0 } else { 1 });
}

/// Where the sampler test keeps things in its block: the resource table, the descriptor table, the planes' descriptors, the texels (the gradient, the ramp, the four-channel one).
const S_TABLE: usize = 4 << 20;
const S_DESCS: usize = S_TABLE + (4 << 10);
const S_PLANES: usize = S_TABLE + (32 << 10);
const S_TEXELS: usize = 5 << 20;
/// The descriptor table's descriptors: three textures, one the fault cases rewrite, three samplers, the corners' texture; and a texture's descriptor far past the table's bytes, to see whether the GPU holds an index to them.
const D_GRADIENT: u32 = 0;
const D_RAMP: u32 = 1;
const D_FOUR: u32 = 2;
const D_BROKEN: u32 = 3;
const D_LINEAR: u32 = 4;
const D_NEAREST: u32 = 5;
const D_REPEAT: u32 = 6;
const D_CORNERS: u32 = 7;
/// A puck's square as a texture: the table's last descriptor.
const D_SQUARE: u32 = 15;
/// A glyph table's page as a texture.
const D_PAGE: u32 = 14;
const D_COUNT: usize = 16;
const D_PAST: u32 = 500;
/// The gradient's side, and the four-channel texture's.
const GRADIENT: u32 = 1 << 6;
const FOUR: u32 = 1 << 3;

/// The gradient's texel: a hash, so every neighbour differs and a wrong texel, weight or row shows.
fn gradient(x: i64, y: i64) -> u16 {
    (x * 40503 + y * 30011 + x * y * 977 + 12345) as u16
}

/// The four-channel texture's texel.
fn four(x: i64, y: i64) -> [u16; 4] {
    core::array::from_fn(|c| (x * 4096 + y * 256 + c as i64 * 16 + 1) as u16)
}

/// The sampling kernel: invocation g of a grid 2^shift across (uniform 1's low word) is the place x = g mod 2^shift, y = g >> shift; it samples at s = x · (uniform 2's low f32) + (its high), t = y · (uniform 3's low) + (its high) thru the handle in uniform 4, or fetches texel (x, y), and stores the channels `mask` names at uniform 0 + g · 2^`out_log2`.
fn sample_kernel(mask: u8, fetch: bool, out_log2: u8) -> alloc::vec::Vec<u64> {
    let mut k = Kernel::<32>::new();
    k.rshift_or_i32(r(13), r(60), u(1).w0(), Byte::B0, Lut::ZERO);
    k.lshift_or_i32(r(12), r(13), u(1).w0(), Byte::B0, Lut::ZERO);
    k.isub_s32(r(12), r(60), r(12));
    if fetch {
        k.mov_i32(r(0), r(12));
        k.mov_i32(r(1), r(13));
        k.tex_fetch_2d(r(4), mask, r(0), u(4), Slot::S0).wait(Slot::S0);
    } else {
        k.u32_to_f32(r(12), r(12));
        k.u32_to_f32(r(13), r(13));
        k.fma_f32(r(0), r(12), u(2).w0(), u(2).w1());
        k.fma_f32(r(1), r(13), u(3).w0(), u(3).w1());
        k.tex_single_2d(r(4), mask, r(0), u(4), Slot::S0).wait(Slot::S0);
    }
    k.shaddx_u64(pair(2), u(0), pair(60), out_log2);
    let n = mask.count_ones() as u8;
    for c in 0..n {
        let p = k.store_i32(r(4 + c), pair(2), 4 * c as i16, Slot::S0);
        if c + 1 == n {
            p.end();
        }
    }
    k.finish().to_vec()
}

/// The sampler on the device (input 17; GPU.md "The sampler"; owner, 2026-12-10: "the sampler needs figured out"): texture instructions from compute kernels thru a queue's resource table, every value against the CPU's model of the filter (valhall::tex `linear`, `nearest`: the emulator's), then what the owner's ruling asks to be proven before anything uses it: a plane or a descriptor pointer outside the client's space faults as a load does, a malformed descriptor fails that job and nothing else, a table outside the block or from a kist is refused.
/// The model's mismatches are measures, not failures: the device's filter is what this finds out. A place is given in 2^-12 of a texel, so the kernel's f32 holds it exactly and the model takes it as integers.
fn sampler_test(grants: u64, arena: usize) -> ! {
    use ferros_sys::gpu::queue::*;
    use ferros_sys::gpu::PRELOAD_X;
    use valhall::tex::{self, Format, Plane, Sampler, Texture, Wrap};
    let w64 = |at: usize, v: u64| unsafe { core::ptr::write_volatile((arena + at) as *mut u64, v) };
    let w16 = |at: usize, v: u16| unsafe { core::ptr::write_volatile((arena + at) as *mut u16, v) };
    let r32 = |at: usize| unsafe { core::ptr::read_volatile((arena + at) as *const u32) };
    let words = |at: usize, w: &[u32]| {
        for (i, &v) in w.iter().enumerate() {
            unsafe { core::ptr::write_volatile((arena + at + 4 * i) as *mut u32, v) };
        }
    };
    let va = |at: usize| ARENA_VA + at as u64;
    let mut q = match Queue::open(cap(grants, S_GPU), cap(grants, S_ARENA), Q_AT, 2) {
        Ok(q) => q,
        Err(e) => {
            say!(grants, "gputest sampler: the queue's open refused (G#{e:X})\n");
            exit(1);
        }
    };
    // The kernels: the empty one, a sample of one channel, a sample of four, a fetch of one.
    let mut e = Kernel::<32>::new();
    e.nop().end();
    let kernels = [e.finish().to_vec(), sample_kernel(1, false, 2), sample_kernel(0xF, false, 4), sample_kernel(1, true, 2)];
    let mut handles = [0u32; 4];
    for (i, k) in kernels.iter().enumerate() {
        let at = K_AT + (i << 12);
        for (j, &w) in k.iter().enumerate() {
            w64(at + 8 * j, w);
        }
        let Some(h) = q.kernel(at, k.len(), PRELOAD_X) else {
            say!(grants, "gputest sampler: kernel A#{i} was not loaded\n");
            exit(1);
        };
        handles[i] = h;
    }
    let [ke, k1, k4, kf] = handles;
    // The textures' texels: the gradient, the ramp (0 then 65535), the four-channel one.
    let at_gradient = S_TEXELS;
    let at_ramp = S_TEXELS + (16 << 10);
    let at_four = S_TEXELS + (32 << 10);
    let at_corners = S_TEXELS + (48 << 10);
    for y in 0..GRADIENT as usize {
        for x in 0..GRADIENT as usize {
            w16(at_gradient + 2 * (y * GRADIENT as usize + x), gradient(x as i64, y as i64));
        }
    }
    w16(at_ramp, 0);
    w16(at_ramp + 2, 65535);
    for y in 0..FOUR as usize {
        for x in 0..FOUR as usize {
            for (c, v) in four(x as i64, y as i64).iter().enumerate() {
                w16(at_four + 8 * (y * FOUR as usize + x) + 2 * c, *v);
            }
        }
    }
    // The corners: 2 by 2, texel (x, y) all of channel x + 2y and none of the others, so a sample's four channels are the four texels' weights themselves.
    for t in 0..4 {
        for c in 0..4 {
            w16(at_corners + 8 * t + 2 * c, if c == t { 65535 } else { 0 });
        }
    }
    // The planes and the textures over them, the samplers, the resource table of one entry.
    let planes = [
        Plane { format: Format::R16, width: GRADIENT, height: GRADIENT, row_bytes: 2 * GRADIENT, texels: va(at_gradient) },
        Plane { format: Format::R16, width: 2, height: 1, row_bytes: 64, texels: va(at_ramp) },
        Plane { format: Format::Rgba16, width: FOUR, height: FOUR, row_bytes: 8 * FOUR, texels: va(at_four) },
        Plane { format: Format::Rgba16, width: 2, height: 2, row_bytes: 16, texels: va(at_corners) },
    ];
    let plane_at = |i: usize| S_PLANES + tex::DESC * i;
    let desc_at = |i: u32| S_DESCS + tex::DESC * i as usize;
    let texture = |i: usize| Texture { format: planes[i].format, width: planes[i].width, height: planes[i].height, plane: va(plane_at(i)) };
    for (i, p) in planes.iter().enumerate() {
        words(plane_at(i), &p.words());
        words(desc_at([D_GRADIENT, D_RAMP, D_FOUR, D_CORNERS][i]), &texture(i).words());
    }
    words(desc_at(D_LINEAR), &Sampler { nearest: false, wrap: Wrap::Edge, normalized: false }.words());
    words(desc_at(D_NEAREST), &Sampler { nearest: true, wrap: Wrap::Edge, normalized: false }.words());
    words(desc_at(D_REPEAT), &Sampler { nearest: false, wrap: Wrap::Repeat, normalized: true }.words());
    // Past the table's bytes: the ramp's texture again, read only if the GPU does not hold an index to the table's size.
    words(desc_at(D_PAST), &texture(1).words());
    words(S_TABLE, &tex::entry(va(S_DESCS), (tex::DESC * D_COUNT) as u64));
    // Past the table's one entry: the same descriptor table as entry 5, read only if the GPU does not hold a handle to the register's count.
    words(S_TABLE + 5 * tex::ENTRY, &tex::entry(va(S_DESCS), (tex::DESC * D_COUNT) as u64));
    let srt = tex::srt(va(S_TABLE), 1);
    say!(grants, "gputest sampler: kernels {ke} {k1} {k4} {kf}; the resource table at G#{:X}, its descriptors at G#{:X}, the texels from G#{:X}\n", va(S_TABLE), va(S_DESCS), va(S_TEXELS));
    // A sampling job over a grid 2^shift across and `rows` down: the places x · step.0 + start.0 and y · step.1 + start.1 in 2^-12 of a texel (over `norm` texels each way for a normalized sampler, 1 otherwise), thru `handle`, with `table` its resource table; its end.
    let job = |q: &mut Queue, kernel: u32, shift: u32, rows: u32, step: (i64, i64), start: (i64, i64), norm: f32, handle: u64, table: Option<u64>| -> Ended {
        let f = |a: i64, b: i64| ((a as f32 / (4096. * norm)).to_bits() as u64) | ((b as f32 / (4096. * norm)).to_bits() as u64) << 32;
        let u = [va(OUT), shift as u64, f(step.0, start.0), f(step.1, start.1), handle];
        let groups = (rows << shift) / 16;
        let Some(n) = q.submit_tabled(&Job { kernel, groups: (groups, 1), uniforms: &u }, table) else {
            say!(grants, "gputest sampler: the queue took no job\n");
            exit(1);
        };
        q.wait(n)
    };
    let out = |g: usize, c: usize, log2: usize| f32::from_bits(r32(OUT + (g << log2) + 4 * c));
    // How far two values are apart, in 2^-24.
    let apart = |a: f32, b: f32| ((if a > b { a - b } else { b - a }) * (1 << 24) as f32) as u32;
    let mut ok = true;

    // 0: the ramp, from the first texel's centre to the second's in 2^-12 of a texel: what the filter's weight is made of.
    const RAMP: usize = 1 << 12;
    let ramp_model = |g: usize| tex::linear(tex::fixed(2048 + g as i64, false), tex::fixed(2048, false), (2, 1), Wrap::Edge, |x, _| [if x == 0 { 0 } else { 65535 }, 0, 0, 65535])[0];
    let mut first_ramp = alloc::vec![0u32; RAMP];
    let d = job(&mut q, k1, 12, 1, (1, 0), (2048, 2048), 1., tex_handle(0, D_RAMP, 0, D_LINEAR), Some(srt));
    let (mut differ, mut most, mut distinct, mut back, mut line_most) = (0u32, 0u32, 1u32, 0u32, 0u32);
    let mut changes = [0usize; 4];
    for g in 0..RAMP {
        let v = out(g, 0, 2);
        first_ramp[g] = v.to_bits();
        differ += (v.to_bits() != ramp_model(g).to_bits()) as u32;
        most = most.max(apart(v, ramp_model(g)));
        line_most = line_most.max(apart(v, g as f32 / RAMP as f32));
        if g > 0 && v.to_bits() != first_ramp[g - 1] {
            if (distinct as usize) <= changes.len() {
                changes[distinct as usize - 1] = g;
            }
            distinct += 1;
            back += (v < f32::from_bits(first_ramp[g - 1])) as u32;
        }
    }
    say!(grants, "gputest sampler: the ramp, 2^12 places between two texels' centres: status A#{}, GPU A#{} us; ends G#{:08X} G#{:08X}; A#{distinct} distinct values, A#{back} steps back, the first changes at A#{} A#{} A#{} A#{}\n", d.status, d.gpu_ticks().map_or(0, us), first_ramp[0], first_ramp[RAMP - 1], changes[0], changes[1], changes[2], changes[3]);
    say!(grants, "gputest sampler: the ramp: A#{differ} differ from the model, the most by A#{most} of 2^24; from the straight line the most A#{line_most} of 2^24\n");
    // The model is the Pro's own filter since 2026-12-10 (`tex::linear`), so a value apart from it is no longer a thing to read off but a thing gone wrong.
    ok &= d.status == S_DONE && differ == 0;

    // 1 to 3: the gradient at a lattice of 2^7 by 2^7 places that runs off every edge: linear, nearest, and linear with repeat in normalized coordinates.
    let (step, start) = ((2731i64, 2099i64), (-2 * 4096i64, -3000i64));
    let side = GRADIENT as i64;
    let texel = |x: i64, y: i64| [gradient(x, y), 0, 0, 65535];
    for (name, sampler, nearest, wrap, norm) in [("linear", D_LINEAR, false, Wrap::Edge, 1f32), ("nearest", D_NEAREST, true, Wrap::Edge, 1.), ("linear, repeat, normalized", D_REPEAT, false, Wrap::Repeat, GRADIENT as f32)] {
        let d = job(&mut q, k1, 7, 1 << 7, step, start, norm, tex_handle(0, D_GRADIENT, 0, sampler), Some(srt));
        let (mut differ, mut most, mut first) = (0u32, 0u32, None);
        for g in 0..1usize << 14 {
            let (x, y) = ((g & 127) as i64, (g >> 7) as i64);
            let (fx, fy) = (tex::fixed(x * step.0 + start.0, nearest), tex::fixed(y * step.1 + start.1, nearest));
            let m = if nearest { tex::nearest(fx, fy, (side, side), wrap, texel) } else { tex::linear(fx, fy, (side, side), wrap, texel) }[0];
            let v = out(g, 0, 2);
            if v.to_bits() != m.to_bits() {
                differ += 1;
                first.get_or_insert(g);
            }
            most = most.max(apart(v, m));
        }
        say!(grants, "gputest sampler: the gradient, {name}: status A#{}, GPU A#{} us; A#{differ} of A#{} differ from the model, the most by A#{most} of 2^24 (the first at A#{})\n", d.status, d.gpu_ticks().map_or(0, us), 1 << 14, first.map_or(-1, |g| g as i64));
        ok &= d.status == S_DONE && differ == 0;
    }

    // 4: a fetch of every texel of the gradient: exact.
    let d = job(&mut q, kf, 6, 1 << 6, (0, 0), (0, 0), 1., tex_handle(0, D_GRADIENT, 0, D_LINEAR), Some(srt));
    let differ = (0..1usize << 12).filter(|&g| out(g, 0, 2).to_bits() != tex::unorm(gradient((g & 63) as i64, (g >> 6) as i64)).to_bits()).count();
    say!(grants, "gputest sampler: a fetch of every texel: status A#{}, GPU A#{} us; A#{differ} of A#{} differ from the texel\n", d.status, d.gpu_ticks().map_or(0, us), 1 << 12);
    ok &= d.status == S_DONE && differ == 0;

    // 5: four channels, linear, at the centres and halfway between them, off the edges too.
    let d = job(&mut q, k4, 5, 1 << 5, (2048, 2048), (-4096, -4096), 1., tex_handle(0, D_FOUR, 0, D_LINEAR), Some(srt));
    let (mut differ, mut most) = (0u32, 0u32);
    for g in 0..1usize << 10 {
        let (fx, fy) = (tex::fixed((g & 31) as i64 * 2048 - 4096, false), tex::fixed((g >> 5) as i64 * 2048 - 4096, false));
        let m = tex::linear(fx, fy, (FOUR as i64, FOUR as i64), Wrap::Edge, four);
        for c in 0..4 {
            differ += (out(g, c, 4).to_bits() != m[c].to_bits()) as u32;
            most = most.max(apart(out(g, c, 4), m[c]));
        }
    }
    say!(grants, "gputest sampler: four channels, linear: status A#{}, GPU A#{} us; A#{differ} of A#{} values differ from the model, the most by A#{most} of 2^24\n", d.status, d.gpu_ticks().map_or(0, us), 4 << 10);
    ok &= d.status == S_DONE && differ == 0;

    // 6: the corners' texture, probed before it is measured with.
    // On the Pro's second run (2026-12-11) every channel of it read 0 at every place, status done, as a malformed descriptor reads, while the gradient, the ramp and the four-channel texture read right in the same run.
    // It differed from those three ways at once: its descriptor was index 7 where theirs are 0 to 2, its plane's rows were 16 bytes where theirs are 64 or 128, and its plane 32 bytes in all where theirs are 64 or more.
    // So one place of it thru each: descriptor 7 or 3, rows of 16 or of 64 bytes, and descriptor 7 over the four-channel texture's own plane, which says whether index 7 reads at all.
    // The place is 32/256 right of and 64/256 below texel (0, 0)'s centre: the model's weights there are 168, 24, 56 and 8 of 256.
    // The same four texels with other distances from a row to the next. On the Pro (2026-12-11, run 3) rows of 16 bytes, the texture's own two texels and nothing more, read 0 in every channel thru either descriptor, and rows of 64 read the model's weights thru both: so it is the row's length, and the lengths here tell a least length from a multiple (32 is neither 64 nor a multiple of it, 80 is past 64 and no multiple, 128 is a multiple).
    let corner_rows = [16usize, 64, 32, 80, 128];
    let corner_plane = |rows: usize| match rows {
        16 => 3,
        64 => 5,
        32 => 7,
        80 => 8,
        _ => 9,
    };
    for (n, &rows) in corner_rows.iter().enumerate().skip(1) {
        let at = at_corners + ((3 + n) << 10);
        for t in 0..4usize {
            for c in 0..4 {
                w16(at + rows * (t >> 1) + 8 * (t & 1) + 2 * c, if c == t { 65535 } else { 0 });
            }
        }
        words(plane_at(corner_plane(rows)), &Plane { format: Format::Rgba16, width: 2, height: 2, row_bytes: rows as u32, texels: va(at) }.words());
    }
    let corners = |rows: usize| Texture { plane: va(plane_at(corner_plane(rows))), ..texture(3) };
    let probe_at = (2048 + 16 * 32, 2048 + 16 * 64);
    let want = [168u32, 24, 56, 8];
    let mut chosen = None;
    for (desc, rows) in [(D_CORNERS, 16usize), (D_CORNERS, 64), (D_BROKEN, 16), (D_BROKEN, 64), (D_CORNERS, 32), (D_CORNERS, 80), (D_CORNERS, 128)] {
        let t = corners(rows);
        words(desc_at(desc), &t.words());
        let d = job(&mut q, k4, 4, 1, (0, 0), probe_at, 1., tex_handle(0, desc, 0, D_LINEAR), Some(srt));
        let got: [u32; 4] = core::array::from_fn(|c| (out(0, c, 4) * 256. + 0.5) as u32);
        say!(grants, "gputest sampler: the corners thru descriptor A#{desc}, rows of A#{rows} bytes: status A#{}; weights A#{} A#{} A#{} A#{} of A#256 (the model's A#168 A#24 A#56 A#8), the first one's bits G#{:08X}\n", d.status, got[0], got[1], got[2], got[3], out(0, 0, 4).to_bits());
        if got == want && chosen.is_none() {
            chosen = Some((desc, t));
        }
    }
    words(desc_at(D_CORNERS), &texture(2).words());
    let d = job(&mut q, k4, 4, 1, (0, 0), probe_at, 1., tex_handle(0, D_CORNERS, 0, D_LINEAR), Some(srt));
    let m = tex::linear(tex::fixed(probe_at.0, false), tex::fixed(probe_at.1, false), (FOUR as i64, FOUR as i64), Wrap::Edge, four);
    let differ = (0..4).filter(|&c| out(0, c, 4).to_bits() != m[c].to_bits()).count();
    say!(grants, "gputest sampler: descriptor A#7 over the four-channel texture's plane: status A#{}; A#{differ} of A#4 channels differ from the model, the first one's bits G#{:08X} (the model's G#{:08X})\n", d.status, out(0, 0, 4).to_bits(), m[0].to_bits());

    // A puck's square as a texture (owner, 2026-12-11, of a circle shown from a square of another size or turn: "can we point it at the existing buffer for transforms so we don't have to do the transform ourselves", "the puck was late"): four channels of 16 bits, a side that is no power of two, rows of exactly its side's texels (208 bytes), its descriptor the table's last (15).
    // Read as the deck's kernel would read a late square: at a scale that is no whole number (26 texels over 30 places) from 1.3 texels before its first texel's centre to past its last, so the places cross all four edges; every channel against the model, with the GPU's time.
    const SQUARE: i64 = 26;
    let at_square = S_TEXELS + (56 << 10);
    let square = |x: i64, y: i64| -> [u16; 4] { core::array::from_fn(|c| (((x * 2473 + y * 5741 + c as i64 * 977 + 331) * 40503) >> 3) as u16) };
    for y in 0..SQUARE {
        for x in 0..SQUARE {
            for (c, v) in square(x, y).iter().enumerate() {
                w16(at_square + 8 * (y * SQUARE + x) as usize + 2 * c, *v);
            }
        }
    }
    let sq = Plane { format: Format::Rgba16, width: SQUARE as u32, height: SQUARE as u32, row_bytes: 8 * SQUARE as u32, texels: va(at_square) };
    words(plane_at(6), &sq.words());
    words(desc_at(D_SQUARE), &Texture { format: sq.format, width: sq.width, height: sq.height, plane: va(plane_at(6)) }.words());
    let (sq_step, sq_start) = (3550i64, 2048 - 5325i64);
    let d = job(&mut q, k4, 5, 32, (sq_step, sq_step), (sq_start, sq_start), 1., tex_handle(0, D_SQUARE, 0, D_LINEAR), Some(srt));
    let (mut differ, mut most) = (0u32, 0u32);
    for g in 0..1usize << 10 {
        let (x, y) = ((g & 31) as i64, (g >> 5) as i64);
        let m = tex::linear(tex::fixed(x * sq_step + sq_start, false), tex::fixed(y * sq_step + sq_start, false), (SQUARE, SQUARE), Wrap::Edge, square);
        for c in 0..4 {
            let v = out(g, c, 4);
            differ += (v.to_bits() != m[c].to_bits()) as u32;
            most = most.max(apart(v, m[c]));
        }
    }
    say!(grants, "gputest sampler: a puck's square (A#26 texels a side, rows of A#208 bytes, descriptor A#15) at A#1024 places across its edges: status A#{}, GPU A#{} us; A#{differ} of A#4096 values differ from the model, the most by A#{most} of 2^24\n", d.status, d.gpu_ticks().map_or(0, us));
    // Known since run 4 (2026-12-11): rows of 208 bytes are no multiple of 64 and do not read. Said, and no part of the verdict.

    // A glyph table's page as a texture (GPU.md "The glyph tables"; tools/glyph-table): one channel of 16 bits, 1024 texels across (rows of 2048 bytes) and 660 down, Oxanium's own page's size, far larger than any texture read so far (64 by 64).
    // Its texels are made here, not a face's: what is asked is whether a plane of that shape reads at every part of it. 2^14 places on a grid that steps by no whole number of texels and runs from before the first texel to past the last each way, against the model.
    const PAGE: (i64, i64) = (1 << 10, 660);
    let at_page = 8 << 20;
    let page = |x: i64, y: i64| ((x * 40503 + y * 30011 + (x * y >> 3) * 977 + 4242) ^ (x >> 5) * 7919) as u16;
    for y in 0..PAGE.1 {
        for x in 0..PAGE.0 {
            w16(at_page + 2 * (y * PAGE.0 + x) as usize, page(x, y));
        }
    }
    let pg = Plane { format: Format::R16, width: PAGE.0 as u32, height: PAGE.1 as u32, row_bytes: 2 * PAGE.0 as u32, texels: va(at_page) };
    words(plane_at(10), &pg.words());
    words(desc_at(D_PAGE), &Texture { format: pg.format, width: pg.width, height: pg.height, plane: va(plane_at(10)) }.words());
    // 128 places each way: 33100 / 4096 texels a step across (8.08), 21500 / 4096 down (5.25), from 2.4 texels before the page.
    let (pg_step, pg_start) = ((33100i64, 21500i64), (-9830i64, -9830i64));
    let d = job(&mut q, k1, 7, 1 << 7, pg_step, pg_start, 1., tex_handle(0, D_PAGE, 0, D_LINEAR), Some(srt));
    let (mut differ, mut most, mut first) = (0u32, 0u32, None);
    for g in 0..1usize << 14 {
        let (x, y) = ((g & 127) as i64, (g >> 7) as i64);
        let m = tex::linear(tex::fixed(x * pg_step.0 + pg_start.0, false), tex::fixed(y * pg_step.1 + pg_start.1, false), PAGE, Wrap::Edge, |x, y| [page(x, y), 0, 0, 65535])[0];
        let v = out(g, 0, 2);
        if v.to_bits() != m.to_bits() {
            differ += 1;
            most = most.max(apart(v, m));
            first.get_or_insert(g);
        }
    }
    say!(grants, "gputest sampler: a glyph table's page (A#1024 by A#660 texels of one channel, rows of A#2048 bytes, descriptor A#14) at 2^14 places over all of it: status A#{}, GPU A#{} us; A#{differ} of A#16384 differ from the model, the most by A#{most} of 2^24 (the first at A#{})\n", d.status, d.gpu_ticks().map_or(0, us), first.map_or(-1, |g| g as i64));
    ok &= d.status == S_DONE && differ == 0;

    // A puck's square at its largest on the Pro, laid out as the sampler needs it (owner, 2026-12-11: "could we point the item interior at the last known good map that's padded to make our sampler happy and always keep it pointed"): four channels of 16 bits, 1347 texels a side (a circle opened to the glass's width; no multiple of 8), each row padded to 1352 texels (10816 bytes, 169 times 64), the padding all ones so a read of it shows. Descriptor 13. Said, and no part of the verdict.
    // Twice: one to one, 2^14 places on texels' own centres (every tenth texel each way), where what is asked is whether the value is the texel's to the bit (the model's, and the texel back from the float); then at 8.7 texels a step from 2.2 texels before the square to past its last texel and its padding, against the model with the edge held at 1347.
    const BIG: i64 = 1347;
    const BIG_ROW: i64 = 1352;
    let at_big = 10 << 20;
    for y in 0..BIG {
        for x in 0..BIG_ROW {
            for (c, v) in square(x, y).iter().enumerate() {
                w16(at_big + 8 * (y * BIG_ROW + x) as usize + 2 * c, if x < BIG { *v } else { 65535 });
            }
        }
    }
    let bg = Plane { format: Format::Rgba16, width: BIG as u32, height: BIG as u32, row_bytes: 8 * BIG_ROW as u32, texels: va(at_big) };
    words(plane_at(11), &bg.words());
    words(desc_at(13), &Texture { format: bg.format, width: bg.width, height: bg.height, plane: va(plane_at(11)) }.words());
    for (name, bg_step, bg_start) in [("one to one, on every tenth texel's centre", 40960i64, 2048 + 4096 * 38i64), ("at A#8.7 texels a step across its edges and its padding", 35635, -9000)] {
        let d = job(&mut q, k4, 7, 1 << 7, (bg_step, bg_step), (bg_start, bg_start), 1., tex_handle(0, 13, 0, D_LINEAR), Some(srt));
        let (mut differ, mut most, mut not_texel) = (0u32, 0u32, 0u32);
        for g in 0..1usize << 14 {
            let (x, y) = ((g & 127) as i64, (g >> 7) as i64);
            let (px, py) = (x * bg_step + bg_start, y * bg_step + bg_start);
            let m = tex::linear(tex::fixed(px, false), tex::fixed(py, false), (BIG, BIG), Wrap::Edge, square);
            // The texel the place lies in, for the one to one run: the value back as 16 bits, rounded.
            let t = square(px >> 12, py >> 12);
            for c in 0..4 {
                let v = out(g, c, 4);
                differ += (v.to_bits() != m[c].to_bits()) as u32;
                most = most.max(apart(v, m[c]));
                not_texel += ((v * 65535. + 0.5) as u32 != t[c] as u32) as u32;
            }
        }
        say!(grants, "gputest sampler: a puck's square at A#1347 texels a side in rows of A#10816 bytes (descriptor A#13), {name}: status A#{}, GPU A#{} us; A#{differ} of A#65536 values differ from the model, the most by A#{most} of 2^24; A#{not_texel} are not their place's texel back as 16 bits\n", d.status, d.gpu_ticks().map_or(0, us));
    }

    if let Some((desc, t)) = chosen {
        words(desc_at(desc), &t.words());
        // 7: the four texels' weights at every pair of 2^-8 fractions, measured whole, thru the first descriptor that read the probe right.
        // On the Pro (2026-12-10) the ramp, which has a fraction along x alone, matched the fractions' exact products to the bit, and the gradient, with a fraction on both axes, differed at 11153 of 16384 places by up to 33257 of 2^24, half a 2^-8 step of a texel's range.
        // One rule gives those numbers on the host and is now the model (`tex::linear`): the far texel's weight the product rounded to 8 bits, a half up, the other three kept to each fraction's sum; this is that rule seen directly, each weight by itself, beside the rules it was told from.
        // Place (a, b) is a/256 right of and b/256 below texel (0, 0)'s centre; channel x + 2y of the answer is texel (x, y)'s weight.
        let d = job(&mut q, k4, 8, 1 << 8, (16, 16), (2048, 2048), 1., tex_handle(0, desc, 0, D_LINEAR), Some(srt));
        let weight = |a: usize, b: usize, c: usize| out(b << 8 | a, c, 4);
        // The fractions' exact products, in 2^-16.
        let exact = |a: u32, b: u32| [(256 - a) * (256 - b), a * (256 - b), (256 - a) * b, a * b];
        // Rules for 8-bit weights, each from the exact products: cut, rounded up at a half, rounded to even at a half, and the model's (the far texel's rounded, the others made to keep each fraction's own sum).
        let rules: [(&str, fn([u32; 4], u32, u32) -> [u32; 4]); 4] = [
            ("cut", |p, _, _| p.map(|x| x >> 8)),
            ("half up", |p, _, _| p.map(|x| (x + 128) >> 8)),
            ("half to even", |p, _, _| p.map(|x| (x >> 8) + ((x & 255) > 128 || ((x & 255) == 128 && (x >> 8) & 1 == 1)) as u32)),
            ("the model's", |p, a, b| {
                let w = (p[3] + 128) >> 8;
                [256 + w - a - b, a - w, b - w, w]
            }),
        ];
        let (mut not8, mut not16, mut sum_off, mut is_exact) = (0u32, 0u32, 0u32, 0u32);
        let mut fits = [0u32; 4];
        for b in 0..256usize {
            for a in 0..256usize {
                let w: [f32; 4] = core::array::from_fn(|c| weight(a, b, c));
                // Each weight to its nearest 2^-16, so a conversion's last bit does not hide the rule; how many are not a whole one to begin with is counted beside.
                let q = w.map(|v| (v * 65536. + 0.5) as u32);
                not16 += (0..4).any(|c| w[c] * 65536. != q[c] as f32) as u32;
                not8 += q.iter().any(|v| v & 255 != 0) as u32;
                sum_off += (q[0] + q[1] + q[2] + q[3] != 1 << 16) as u32;
                let p = exact(a as u32, b as u32);
                is_exact += (q == p) as u32;
                for (k, (_, rule)) in rules.iter().enumerate() {
                    fits[k] += (q == rule(p, a as u32, b as u32).map(|x| x << 8)) as u32;
                }
            }
        }
        say!(grants, "gputest sampler: the four weights at 2^16 pairs of fractions: status A#{}, GPU A#{} us; A#{not8} have a weight that is no whole 2^-8, A#{not16} one that is no whole 2^-16, A#{sum_off} do not sum to 1; A#{is_exact} are the exact products\n", d.status, d.gpu_ticks().map_or(0, us));
        say!(grants, "gputest sampler: the weights as 8 bits, pairs that fit: {} A#{}, {} A#{}, {} A#{}, {} A#{}\n", rules[0].0, fits[0], rules[1].0, fits[1], rules[2].0, fits[2], rules[3].0, fits[3]);
        // A few pairs whole, to the nearest 2^-16, for a rule none of those is.
        for (a, b) in [(1usize, 1usize), (3, 5), (16, 16), (17, 200), (100, 100), (128, 127), (200, 31), (255, 255)] {
            let w: [u32; 4] = core::array::from_fn(|c| (weight(a, b, c) * 65536. + 0.5) as u32);
            let p = exact(a as u32, b as u32);
            say!(grants, "gputest sampler: fractions A#{a} A#{b}: weights A#{} A#{} A#{} A#{} of 2^16 (the products A#{} A#{} A#{} A#{})\n", w[0], w[1], w[2], w[3], p[0], p[1], p[2], p[3]);
        }
        ok &= d.status == S_DONE && fits[3] == 1 << 16;
        // The same pairs thru normalized coordinates with repeat: the same weights, or how many pairs differ.
        let mut plain = alloc::vec![0u32; 4 << 16];
        for (i, v) in plain.iter_mut().enumerate() {
            *v = r32(OUT + 4 * i);
        }
        let d = job(&mut q, k4, 8, 1 << 8, (16, 16), (2048, 2048), 2., tex_handle(0, desc, 0, D_REPEAT), Some(srt));
        let differ = (0..1usize << 16).filter(|&g| (0..4).any(|c| r32(OUT + 16 * g + 4 * c) != plain[4 * g + c])).count();
        say!(grants, "gputest sampler: the same pairs in normalized coordinates with repeat: status A#{}, A#{differ} of A#{} pairs have other weights than in texels\n", d.status, 1 << 16);
        ok &= d.status == S_DONE && differ == 0;
    } else {
        say!(grants, "gputest sampler: the corners' texture read right thru none of the four: the weights are not measured\n");
        ok = false;
    }

    // After a job that may have ended the queue: the queue opened again if it ended, and the empty kernel's status.
    let after = |q: &mut Queue| -> (u64, bool, u64) {
        let ended = q.ended();
        let reopened = ended == 0 || q.reopen();
        let st = q.submit(&Job { kernel: ke, groups: (1, 1), uniforms: &[] }).map_or(u64::MAX, |n| q.wait(n).status);
        (ended, reopened, st)
    };
    // One group of the one-channel kernel at the ramp's middle, thru `handle` and `table`: what the bad cases run.
    let probe = |q: &mut Queue, handle: u64, table: Option<u64>| -> (Ended, u32) {
        for g in 0..16 {
            unsafe { core::ptr::write_volatile((arena + OUT + 4 * g) as *mut u32, 0xDEAD_0000) };
        }
        let d = job(q, k1, 4, 1, (0, 0), (4096, 2048), 1., handle, table);
        (d, r32(OUT))
    };
    let outside = ARENA_VA + (1 << 30);
    let half = 0.5f32.to_bits();
    let bad = |q: &mut Queue, name: &str, handle: u64, table: Option<u64>, want: Option<u64>| -> bool {
        let (d, v) = probe(q, handle, table);
        let (ended, reopened, st) = after(q);
        say!(grants, "gputest sampler: {name}: status A#{} (fault at G#{:X}, AS_FAULTSTATUS G#{:X}), its first value G#{v:08X}; the queue ended A#{ended}, opened again {reopened}, the empty kernel after it A#{st}\n", d.status, d.fault_address, d.fault_status);
        want.is_none_or(|w| d.status == w) && reopened && st == S_DONE
    };
    // The probe as it should be: halfway between the ramp's texels.
    let (d, v) = probe(&mut q, tex_handle(0, D_RAMP, 0, D_LINEAR), Some(srt));
    say!(grants, "gputest sampler: the probe, whole: status A#{}, its first value G#{v:08X} (a half is G#{half:08X})\n", d.status);
    ok &= d.status == S_DONE;
    // 6: the plane's texels outside the client's space: a fault as a load's is.
    words(plane_at(4), &Plane { texels: outside, ..planes[1] }.words());
    words(desc_at(D_BROKEN), &Texture { plane: va(plane_at(4)), ..texture(1) }.words());
    ok &= bad(&mut q, "a plane whose texels lie outside the client's space", tex_handle(0, D_BROKEN, 0, D_LINEAR), Some(srt), Some(S_OUTSIDE));
    // 7: the texture's plane descriptor outside.
    words(desc_at(D_BROKEN), &Texture { plane: outside, ..texture(1) }.words());
    ok &= bad(&mut q, "a texture whose plane descriptor lies outside", tex_handle(0, D_BROKEN, 0, D_LINEAR), Some(srt), Some(S_OUTSIDE));
    // 8: a descriptor table outside, as the resource table's second entry.
    words(S_TABLE + tex::ENTRY, &tex::entry(outside, (tex::DESC * D_COUNT) as u64));
    ok &= bad(&mut q, "a descriptor table outside", tex_handle(1, D_RAMP, 0, D_LINEAR), Some(tex::srt(va(S_TABLE), 2)), Some(S_OUTSIDE));
    // 9 to 12: malformed, all inside the block: whatever each does, the job alone may fail.
    words(desc_at(D_BROKEN), &[0; 8]);
    ok &= bad(&mut q, "a texture descriptor of zeros", tex_handle(0, D_BROKEN, 0, D_LINEAR), Some(srt), None);
    ok &= bad(&mut q, "a sampler's descriptor named as the texture", tex_handle(0, D_LINEAR, 0, D_LINEAR), Some(srt), None);
    ok &= bad(&mut q, "a texture index past its table's bytes (the ramp's descriptor lies there)", tex_handle(0, D_PAST, 0, D_LINEAR), Some(srt), None);
    ok &= bad(&mut q, "a table past the resource table's count (a whole entry lies there)", tex_handle(5, D_RAMP, 0, D_LINEAR), Some(srt), None);
    // 13: no resource table at all.
    ok &= bad(&mut q, "a sampling kernel with no resource table", tex_handle(0, D_RAMP, 0, D_LINEAR), None, None);
    // 14: a resource table outside the block, and one of no entries: the service's refusal, the queue running on.
    for (name, table) in [("a resource table outside the block", tex::srt(outside, 1)), ("a resource table of no entries", tex::srt(va(S_TABLE), 0))] {
        let (d, _) = probe(&mut q, tex_handle(0, D_RAMP, 0, D_LINEAR), Some(table));
        say!(grants, "gputest sampler: {name}: status A#{} (refused is A#{}), the queue ended A#{}\n", d.status, S_REFUSED, q.ended());
        ok &= d.status == S_REFUSED && q.ended() == 0;
    }
    // 15: the ramp again after all of that: the same values.
    let d = job(&mut q, k1, 12, 1, (1, 0), (2048, 2048), 1., tex_handle(0, D_RAMP, 0, D_LINEAR), Some(srt));
    let differ = (0..RAMP).filter(|&g| r32(OUT + 4 * g) != first_ramp[g]).count();
    say!(grants, "gputest sampler: the ramp again: status A#{}, GPU A#{} us; A#{differ} of A#{RAMP} differ from the first run\n", d.status, d.gpu_ticks().map_or(0, us));
    // The GPU's own time a job, told apart by order and by sampler: on the Pro's first two runs it read 16 to 24 us for the linear gradient jobs and 360 to 391 us for the ramp (the first job) and the nearest gradient, the same kernel over the same 2^14 places.
    // So the gradient six times back to back, with nothing between the jobs but their waits: linear, nearest, nearest, linear, linear, nearest.
    let mut times = [0u64; 6];
    for (i, sampler) in [D_LINEAR, D_NEAREST, D_NEAREST, D_LINEAR, D_LINEAR, D_NEAREST].into_iter().enumerate() {
        let d = job(&mut q, k1, 7, 1 << 7, step, start, 1., tex_handle(0, D_GRADIENT, 0, sampler), Some(srt));
        times[i] = d.gpu_ticks().map_or(0, us);
        ok &= d.status == S_DONE;
    }
    say!(grants, "gputest sampler: the gradient's GPU time, back to back: linear A#{} us, nearest A#{}, nearest A#{}, linear A#{}, linear A#{}, nearest A#{}\n", times[0], times[1], times[2], times[3], times[4], times[5]);
    ok &= d.status == S_DONE && differ == 0;
    // 16: as a kist, a job that names a table is refused.
    let kist = q.as_kist();
    let (d, _) = probe(&mut q, tex_handle(0, D_RAMP, 0, D_LINEAR), Some(srt));
    let plain = q.submit(&Job { kernel: ke, groups: (1, 1), uniforms: &[] }).map_or(u64::MAX, |n| q.wait(n).status);
    say!(grants, "gputest sampler: as a kist (taken {kist}): a job naming a table status A#{} (refused is A#{}), the empty kernel A#{plain}\n", d.status, S_REFUSED);
    ok &= kist && d.status == S_REFUSED && plain == S_DONE;
    q.close();
    say!(grants, "gputest sampler: {}\n", if ok { "all as expected" } else { "NOT as expected" });
    exit(if ok { 0 } else { 1 });
}

mod letters {
    include!(concat!(env!("OUT_DIR"), "/letters.rs"));
}

/// The lettering kernel on the device (input 18; GPU.md "The glyph tables"): the display's own kernel (payloads/display/src/gpu_letters.rs, recorded by build.rs) letters each of build.rs's cases from Oxanium's table of signed distances into a layer of random pixels, and every pixel of the layer is held against the one valhall's emulator gave on the host for the same words (tools/compose-check holds the emulator to the CPU's arithmetic).
/// A pixel that differs is counted, with the most a lane is off, so "the same to the bit" and "the same to the eye" can be told apart; only a job that does not end done, or a pixel written outside its rect, fails the test.
fn letters_test(grants: u64, arena: usize) -> ! {
    use ferros_sys::gpu::queue::*;
    use ferros_sys::gpu::{PRELOAD_REGS64, PRELOAD_X};
    use letters::*;
    use valhall::tex::{self, Format, Plane, Sampler, Texture, Wrap};
    let w64 = |at: usize, v: u64| unsafe { core::ptr::write_volatile((arena + at) as *mut u64, v) };
    let r64 = |at: usize| unsafe { core::ptr::read_volatile((arena + at) as *const u64) };
    let words = |at: usize, w: &[u32]| {
        for (i, &v) in w.iter().enumerate() {
            unsafe { core::ptr::write_volatile((arena + at + 4 * i) as *mut u32, v) };
        }
    };
    let va = |at: usize| ARENA_VA + at as u64;
    // The block: the layer at `OUT`, the kernel at `K_AT`, the tables at `S_TABLE`, the columns and the records in `S_TEXELS`, the page from 8 MiB.
    let (cols_at, recs_at, page_at) = (S_TEXELS, S_TEXELS + (64 << 10), 8usize << 20);
    let mut q = match Queue::open(cap(grants, S_GPU), cap(grants, S_ARENA), Q_AT, 2) {
        Ok(q) => q,
        Err(e) => {
            say!(grants, "gputest letters: the queue's open refused (G#{e:X})\n");
            exit(1);
        }
    };
    for (j, &w) in WORDS.iter().enumerate() {
        w64(K_AT + 8 * j, w);
    }
    let Some(kernel) = q.kernel(K_AT, WORDS.len(), PRELOAD_X | if REGS64 { PRELOAD_REGS64 } else { 0 }) else {
        say!(grants, "gputest letters: the kernel was not loaded\n");
        exit(1);
    };
    // SAFETY: the page's bytes go to the block's own bytes from 8 MiB, 1.3 MiB of its 32.
    unsafe { core::ptr::copy_nonoverlapping(PAGE.as_ptr(), (arena + page_at) as *mut u8, PAGE.len()) };
    words(S_PLANES, &Plane { format: Format::R16, width: PAGE_W, height: PAGE_ROWS, row_bytes: 2 * PAGE_W, texels: va(page_at) }.words());
    words(S_DESCS, &Texture { format: Format::R16, width: PAGE_W, height: PAGE_ROWS, plane: va(S_PLANES) }.words());
    words(S_DESCS + tex::DESC, &Sampler { nearest: false, wrap: Wrap::Edge, normalized: false }.words());
    words(S_TABLE, &tex::entry(va(S_DESCS), 2 * tex::DESC as u64));
    let srt = tex::srt(va(S_TABLE), 1);
    say!(grants, "gputest letters: the kernel A#{} words, the page A#{PAGE_W} by A#{PAGE_ROWS} texels, the layer A#{W} by A#{H}\n", WORDS.len());
    let mut ok = true;
    for case in CASES {
        for (j, &p) in DST.iter().enumerate() {
            w64(OUT + 8 * j, p);
        }
        for (j, &c) in case.cols.iter().enumerate() {
            unsafe { core::ptr::write_volatile((arena + cols_at + 2 * j) as *mut u16, c) };
        }
        words(recs_at, case.recs);
        // The uniforms in the kernel's slots (gpu_layout.rs `tslot`): the layer, the rect, the grid, the layer's width, the columns, the records, the scale, the colour, the page; then the kernel's own constants.
        let mut u = alloc::vec![va(OUT), case.rect, case.grid, W as u64, va(cols_at), va(recs_at), case.scale, COLOUR, tex_handle(0, 0, 0, 1)];
        u.extend_from_slice(CONSTS);
        let Some(n) = q.submit_tabled(&Job { kernel, groups: (case.groups, 1), uniforms: &u }, Some(srt)) else {
            say!(grants, "gputest letters: the queue took no job\n");
            exit(1);
        };
        let d = q.wait(n);
        let (x0, y0, x1, y1) = ((case.rect & 0xFFFF) as usize, (case.rect >> 16 & 0xFFFF) as usize, (case.rect >> 32 & 0xFFFF) as usize, (case.rect >> 48) as usize);
        let (mut differ, mut most, mut outside, mut inked, mut first) = (0u32, 0u64, 0u32, 0u32, None);
        for j in 0..W * H {
            let (x, y) = (j % W, j / W);
            let (got, want) = (r64(OUT + 8 * j), case.want[j]);
            inked += (want != DST[j]) as u32;
            if got == want {
                continue;
            }
            if x >= x0 && x < x1 && y >= y0 && y < y1 {
                differ += 1;
                first.get_or_insert((x, y, got, want));
                for l in 0..4 {
                    most = most.max((got >> (16 * l) & 0xFFFF).abs_diff(want >> (16 * l) & 0xFFFF));
                }
            } else {
                outside += 1;
            }
        }
        say!(grants, "gputest letters: {}: status A#{}, GPU A#{} us; A#{differ} of A#{} pixels of the rect differ from the emulator's (the most by A#{most} of 65535 in a lane), A#{inked} lettered, A#{outside} written outside the rect\n", case.name, d.status, d.gpu_ticks().map_or(0, us), (x1 - x0) * (y1 - y0));
        if let Some((x, y, got, want)) = first {
            say!(grants, "gputest letters: the first at A#{x}, A#{y}: the GPU G#{got:016X}, the emulator G#{want:016X}\n");
        }
        ok &= d.status == S_DONE && outside == 0;
    }
    q.close();
    say!(grants, "gputest letters: {}\n", if ok { "every job done, nothing outside a rect" } else { "NOT as expected" });
    exit(if ok { 0 } else { 1 });
}

/// The display's frames (input 16; GPU-KISTS.md "The display's frames"): the frame mailbox opened (no proof), 2^7 frames waited for, each answered with the empty kernel thru a queue as Lumis's layer would be: the frames' spacing, the wake's lateness (the reader's counter less the publish's), and the frame start to the job's end.
/// The display must be presenting (on the Pro a frame starts only with a new picture: a finger on the deck, a kist drawing).
fn frame_test(grants: u64, arena: usize, hold: bool) -> ! {
    use ferros_sys::gpu::queue::*;
    use ferros_sys::gpu::PRELOAD_X;
    use ferros_sys::mailbox::{frame, Got, Reader, FRAME};
    let mut token = [0u8; 32];
    let Some(r) = Reader::open(FRAME, 0, &mut token) else {
        say!(grants, "gputest frames: the frame mailbox did not open (a kernel from before it?)\n");
        exit(1);
    };
    let mut q = match Queue::open(cap(grants, S_GPU), cap(grants, S_ARENA), Q_AT, 2) {
        Ok(q) => q,
        Err(e) => {
            say!(grants, "gputest frames: the queue did not open (G#{e:X})\n");
            exit(1);
        }
    };
    let mut e = Kernel::<32>::new();
    e.nop().end();
    let words = e.finish().to_vec();
    for (i, &w) in words.iter().enumerate() {
        unsafe { core::ptr::write_volatile((arena + K_AT + 8 * i) as *mut u64, w) };
    }
    let Some(ke) = q.kernel(K_AT, words.len(), PRELOAD_X) else {
        say!(grants, "gputest frames: the kernel was not loaded\n");
        exit(1);
    };
    // A second input byte 1: the GPU's clock held up for the run (the service's op 6), so the frames' times without the clock's turns are measured against those with them.
    let set_hold = |on: bool| {
        let mut r = [1u8; 1];
        call(cap(grants, S_GPU), &[6, on as u8], &mut r);
        r[0] == 0
    };
    if hold {
        say!(grants, "gputest frames: the clock held up: {}\n", set_hold(true));
    }
    const N: usize = 1 << 7;
    let (mut gap, mut late, mut done) = ([0u64; N], [0u64; N], [0u64; N]);
    let mut seen = r.seq();
    let (mut last_at, mut last_starts, mut skipped) = (0u64, 0u64, 0u64);
    let mut out = [0u64; frame::WORDS];
    for i in 0..N {
        seen = r.wait(seen, 0);
        let woke = ferros_sys::now();
        let Got::Fresh { at, seq, .. } = r.read(&mut out) else {
            say!(grants, "gputest frames: the mailbox is dead or empty\n");
            exit(1);
        };
        seen = seq;
        let starts = out[frame::STARTS];
        if i > 0 {
            gap[i] = at.wrapping_sub(last_at);
            skipped += starts - last_starts - 1;
        }
        late[i] = woke.wrapping_sub(at);
        let n = q.submit(&Job { kernel: ke, groups: (1, 1), uniforms: &[] }).unwrap();
        let d = q.wait(n);
        done[i] = d.seen.wrapping_sub(at);
        last_at = at;
        last_starts = starts;
    }
    let (g, l, d) = (spread(&gap[1..]), spread(&late), spread(&done));
    if hold {
        set_hold(false);
    }
    say!(grants, "gputest frames: A#{N} frames: spacing A#{}/A#{}/A#{} us (least/mean/most), A#{skipped} starts missed; the wake A#{}/A#{}/A#{} us late; frame start to the job's end A#{}/A#{}/A#{} us\n", g.0, g.1, g.2, l.0, l.1, l.2, d.0, d.1, d.2);
    q.close();
    exit(0);
}

/// A call (op 10) with code at 0 in the block: its status, the service's µs, and the GPU's own µs when the reply carries it (a service of 2026-11-20 on).
fn run_band(grants: u64, words: usize, groups: u32, preload: u16, uniforms: &[u64]) -> (u8, u32, u32) {
    let mut msg = [0u8; ferros_sys::gpu::request::RUN_HEAD + 8 * 64];
    ferros_sys::gpu::request::run_head(&ferros_sys::gpu::request::Code { preload, at: 0, words: words as u64 }, (groups, 1), uniforms.len() as u8, &mut msg);
    for (i, u) in uniforms.iter().enumerate() {
        msg[ferros_sys::gpu::request::RUN_HEAD + 8 * i..ferros_sys::gpu::request::RUN_HEAD + 8 + 8 * i].copy_from_slice(&u.to_le_bytes());
    }
    let mut reply = [0u8; 17];
    let n = call(cap(grants, S_GPU), &msg[..ferros_sys::gpu::request::RUN_HEAD + 8 * uniforms.len()], &mut reply);
    let gpu = if n >= 9 && reply[0] == 0 { u32::from_le_bytes([reply[5], reply[6], reply[7], reply[8]]) } else { 0 };
    (reply[0], u32::from_le_bytes([reply[1], reply[2], reply[3], reply[4]]), gpu)
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    // Where and why, on the console: grants are slot 0 at arc offset 0 (the console token), as every payload's.
    let mut l = Line([0; 320], 0);
    let _ = core::fmt::write(&mut l, format_args!("gputest: panic: {}\n", info));
    console(0, &l.0[..l.1]);
    exit(0xDEAD);
}
