//! The display's compose kernel (payloads/display/src/gpu_kernel.rs) on the host, in valhall's emulator, against the same frame worked out the way the display's NEON path works it (main.rs `publish_app_rows` with `glass_front` and `bars_front`, neon.rs `present_app16`): every word of the owed rect equal, none outside it written.
//! The frame: a small screen, a front layer of every kind (nothing in front, the mask whole, an edge or a bar partly covering), windows that overlap (codes and fluor's pixels, opaque and partly see-through, one with a ring) and then the ones among them that do not, black elsewhere, two phases' turns, a channel off.

#[path = "../../../payloads/display/src/gpu_layout.rs"]
#[allow(dead_code)]
mod gpu_layout;
#[path = "../../../payloads/map/src/reach.rs"]
mod reach;
#[path = "../../../payloads/display/src/gpu_kernel.rs"]
mod gpu_kernel;
#[path = "../../../payloads/display/src/gpu_layers.rs"]
mod gpu_layers;
#[path = "../../../payloads/display/src/gpu_deck.rs"]
mod gpu_deck;
#[path = "../../../payloads/display/src/gpu_fade.rs"]
mod gpu_fade;
#[path = "../../../payloads/display/src/gpu_view.rs"]
mod gpu_view;
#[path = "../../../payloads/display/src/gpu_letters.rs"]
mod gpu_letters;
#[path = "../../../payloads/display/src/gpu_keys.rs"]
mod gpu_keys;
#[path = "../../../payloads/display/src/keys_fill.rs"]
mod keys_fill;
#[path = "../../glyph-table/src/table.rs"]
#[allow(dead_code)]
mod table;
#[path = "../../../payloads/display/src/gpu_fill.rs"]
mod gpu_fill;
#[path = "../../../payloads/compbench/src/noise.rs"]
#[allow(dead_code)]
mod noise;
#[path = "../../../payloads/compbench/src/layout.rs"]
#[allow(dead_code)]
mod layout;
#[path = "../../../payloads/compbench/src/tables.rs"]
#[allow(dead_code)]
mod tables;
#[path = "../../../payloads/display/src/rollfit.rs"]
mod rollfit;

use gpu_layout::{slot, PASS};
use valhall::sim::{run, Memory};

const W: usize = 100;
const H: usize = 40;
const VA: u64 = 0x1000_0000;
const PHASE: usize = 0;
const FRONT: usize = 1 << 16;
const BLUE: usize = 2 << 16;
const SURF: usize = 3 << 16;
const SURF_BYTES: usize = W * H * 8;

/// neon.rs `BLUE` and `TURN`.
const BLUE_T: [[u8; 16]; 16] = [
    [78, 190, 245, 170, 143, 39, 192, 90, 172, 247, 163, 138, 7, 187, 133, 236],
    [3, 152, 47, 71, 210, 120, 234, 0, 213, 114, 20, 203, 83, 55, 208, 98],
    [221, 112, 135, 229, 17, 96, 159, 70, 140, 48, 97, 232, 176, 121, 23, 165],
    [41, 201, 26, 82, 174, 50, 200, 30, 184, 243, 155, 66, 33, 149, 240, 69],
    [88, 252, 158, 195, 129, 248, 108, 224, 80, 118, 15, 188, 91, 215, 110, 183],
    [14, 123, 60, 102, 5, 73, 147, 13, 169, 44, 207, 130, 251, 8, 51, 142],
    [168, 218, 34, 209, 238, 186, 38, 217, 134, 239, 100, 59, 160, 77, 199, 235],
    [99, 74, 179, 139, 53, 164, 122, 92, 64, 180, 4, 227, 31, 173, 119, 29],
    [154, 246, 11, 113, 84, 22, 233, 191, 25, 153, 115, 193, 141, 94, 220, 57],
    [136, 43, 194, 231, 151, 211, 105, 54, 253, 85, 219, 72, 49, 249, 12, 189],
    [212, 81, 124, 65, 35, 178, 2, 145, 204, 36, 131, 19, 205, 157, 76, 111],
    [228, 6, 167, 206, 95, 241, 128, 67, 166, 109, 185, 237, 101, 127, 181, 32],
    [150, 106, 250, 21, 146, 46, 216, 89, 244, 10, 63, 161, 45, 1, 242, 62],
    [177, 40, 137, 61, 196, 116, 18, 182, 42, 148, 230, 87, 214, 144, 198, 93],
    [226, 202, 86, 223, 175, 79, 156, 225, 107, 197, 125, 28, 171, 68, 117, 16],
    [56, 126, 27, 104, 9, 254, 58, 132, 24, 75, 52, 222, 103, 255, 37, 162],
];
const TURN: [u8; 4] = [0, 2, 3, 1];

fn rng(s: &mut u64) -> u64 {
    *s ^= *s << 13;
    *s ^= *s >> 7;
    *s ^= *s << 17;
    *s
}

struct Win {
    rect: (usize, usize, usize, usize),
    ring: (usize, usize, usize, usize, usize),
    opaque: bool,
    /// The window's colour is absolute (bit 1 of its flags).
    absolute: bool,
    /// fluor's G2t16 (α and darkness) rather than g2t codes (bit 2).
    g2t: bool,
    /// Canvas pixels (bit 4): the permission card's layer.
    canvas: bool,
    /// The panel's own codes (bit 6): past the present where nothing stands in front.
    panel: bool,
    /// A layered window's pixel layer (bit 8).
    layer: bool,
    /// Black, whatever the entry's pixels hold (bit 7): a layered window past its noise.
    black: bool,
    /// A layer of the display's own that is not canvas pixels (bit 5 without bit 4): a layered window's noise.
    own: bool,
}

/// The most a channel of the noise alone may be off the scalar bake, of 65536: one step, the bake's f32 rounding (the kernel's sum of three products against the reference's fused ones), as measured (5 of 6490 pixels, each by 1).
const NOISE_FAR: u64 = 1;

/// One set of the present as present.rs builds it: the matrix, the roll-off on the pixel's norm (rollfit.rs, the display's own file) or paper's clip, as gpu.rs writes its words.
struct PSet {
    m: [[f32; 3]; 3],
    clip: bool,
    gain: f32,
    scale: f32,
    lim: f32,
    c: [f32; 7],
}

/// The present's tables and sets (the display's present.rs, made the same way): each canvas code's light (f16 bits, v² · 2^6, its entries past 2^16 − 1 the top's), the code by a light's f16 bits, the two sets.
struct Pres {
    lin: Vec<u16>,
    code16: Vec<u16>,
    sets: [PSet; 2],
}

/// husky's ODT (odt.rs `ODT_HUSKY`).
const ODT: [[f32; 3]; 3] = [[1.359550, -0.372458, 0.012909], [-0.098444, 0.863965, -0.026116], [0.001826, -0.001101, 0.816481]];
/// present.rs `LIN_SCALE` and `LIN_LEN`.
const LIN_SCALE: f32 = (1 << 6) as f32;
const LIN_LEN: usize = (1 << 16) + (1 << 4);

/// present.rs `norm8`.
fn norm8(p: [f32; 3]) -> f32 {
    p.iter().map(|&x| x.abs().powf(8.)).sum::<f32>().powf(1. / 8.)
}

/// present.rs `build` and gpu.rs `present_update`: a roll-off at gain `k`, or paper's clip at scale `clip`.
fn pset(m: [[f32; 3]; 3], k: f64, clip: Option<f32>) -> PSet {
    let w: [f32; 3] = core::array::from_fn(|r| m[r][0] + m[r][1] + m[r][2]);
    let tw = norm8(w);
    let v = libm::atanh(65535. / 65536.);
    let span = 3f64.powf(1. / 8.) * (0..3).map(|r| (0..3).map(|c| m[r][c].abs()).sum::<f32>()).fold(0., f32::max) as f64 * v * v;
    let top = 16384. / LIN_SCALE;
    match clip {
        Some(sc) => PSet { m, clip: true, gain: 0., scale: 16384. * sc * tw / LIN_SCALE, lim: tw, c: [0.; 7] },
        None => {
            let t = (k as f32).tanh();
            let kz = ((t * t * tw).min(0.999) as f64).sqrt().atanh() as f32 / tw.sqrt();
            let cq = kz * kz / 4.;
            let (c, worst, rel) = rollfit::fit(cq as f64 * span);
            println!("the roll-off at k {k:.3} (K {kz:.3} on the norm): degree 6, worst error {worst:.1e} of the peak ({rel:.1e} relative)");
            if gpu_layout::PRESENT_EXACT {
                PSet { m, clip: false, gain: kz, scale: top, lim: top * kz * kz, c }
            } else {
                PSet { m, clip: false, gain: cq, scale: 16384. * cq / LIN_SCALE, lim: 0., c }
            }
        }
    }
}

impl Pres {
    fn new(paper: bool) -> Pres {
        let gm = 1. / tables::gamma(false);
        let lin = (0..LIN_LEN)
            .map(|c| {
                let v = libm::atanh(c.min(65535) as f64 / 65536.);
                valhall::f32_to_f16((v * v) as f32 * LIN_SCALE)
            })
            .collect();
        let code16 = (0..1u32 << 16)
            .map(|h| {
                let ex = h >> 10 & 31;
                if h & 0x8000 != 0 || ex == 0 {
                    0
                } else if ex == 31 {
                    0xFFFF
                } else {
                    (tables::pow(valhall::f16_to_f32(h as u16) * (1. / 16384.), gm) * tables::TOP + 0.5) as u16
                }
            })
            .collect();
        // The room's: the ODT after a warm adaptation (a 3 by 3 with every entry non-zero); the absolute windows' the ODT alone.
        let ad = [[1.08, 0.03, -0.01], [0.02, 0.98, 0.01], [-0.02, -0.04, 0.82]];
        let room = core::array::from_fn(|r| core::array::from_fn(|c| (0..3).map(|k| ODT[r][k] * ad[k][c]).sum()));
        let rs = if paper { pset(room, 0., Some(0.9)) } else { pset(room, tables::gain(0.18), None) };
        Pres { lin, code16, sets: [rs, pset(ODT, tables::gain(0.4), None)] }
    }

    /// A composed pixel's g2t codes to its word, as the kernel works it: the light by the table (f16), the matrix in f16 (each product and sum rounded as v2f16 rounds it), each panel light widened and rolled off in f32 (gpu_kernel.rs `roll`, the special function unit's results as valhall's emulator gives them), narrowed to f16, the code by its bits, the dither and the pack.
    /// `raw`: the panel's own codes, past the light, the set and the code table.
    fn word(&self, c: [u64; 3], flag: u64, abs: bool, raw: bool, x: usize, y: usize, phase: usize, cm: u32) -> u32 {
        let st = &self.sets[abs as usize];
        let h = |v: f32| valhall::f16_to_f32(valhall::f32_to_f16(v));
        // A code past 2^16 − 1 (the front's sum rounded up) reads the table's tail, the top's light.
        let l: [f32; 3] = core::array::from_fn(|i| valhall::f16_to_f32(self.lin[c[i] as usize]));
        let m = st.m.map(|r| r.map(h));
        let fma = |a: f32, b: f32, c: f32| h(a.mul_add(b, c));
        let red = fma(m[0][2], l[2], fma(m[0][1], l[1], h(m[0][0] * l[0])));
        let green = fma(m[1][2], l[2], fma(m[1][1], l[1], h(m[1][0] * l[0])));
        let (p0, p1) = (h(m[2][0] * l[0]), h(m[2][1] * l[1]));
        let blue = fma(m[2][2], l[2], h(p0 + p1));
        // The emulator's FRSQ is correctly rounded: F::sqrt is x · (1 / √x), x where x is 0.
        let sqrt = |a: f32| if a > 0. { a * (1. / (a as f64).sqrt()) as f32 } else { a };
        let rcp = |a: f32| (1. / a as f64) as f32;
        let p = [red, green, blue];
        let e8 = |x: f32| {
            let s = x * (1. / LIN_SCALE);
            let a = s * s;
            let b = a * a;
            b * b
        };
        let t = sqrt(sqrt(sqrt(e8(p[0]) + e8(p[1]) + e8(p[2]))));
        let f = if st.clip {
            st.scale * rcp(t.max(st.lim))
        } else if gpu_layout::PRESENT_EXACT {
            let z = sqrt(t) * st.gain;
            let arg = z * (2. * core::f32::consts::LOG2_E);
            let fixed = (arg * (1u32 << 24) as f32) as i32;
            let e = ((fixed as f64) / (1u32 << 24) as f64).exp2() as f32;
            let th = 1. - rcp(e + 1.) * 2.;
            if t > 0. { th * th * st.scale * rcp(t) } else { st.lim }
        } else {
            let q = t * st.gain;
            let u = rcp(q + 1.);
            let r = q * u;
            let mut acc = st.c[6];
            for i in (0..6).rev() {
                acc = acc.mul_add(r, st.c[i]);
            }
            u * acc * st.scale
        };
        let o = p.map(|x| x * f);
        let code = |v: f32| self.code16[valhall::f32_to_f16(v) as usize] as u64;
        let q = if raw { c } else { [code(o[0]), code(o[1]), code(o[2])] };
        let th = if flag == 1 { 0 } else { (BLUE_T[y & 15][x & 15] ^ TURN[phase]) as u64 };
        let on = |b: u32| if cm >> b & 1 == 1 { 0xFFu32 } else { 0 };
        let code8 = |i: usize| (((q[i] + th).min(0xFFFF) >> 8) as u32) & on(i as u32);
        code8(2) << 24 | code8(1) << 14 | code8(0) << 4 | 3
    }

    /// The tables into the emulator's memory at `light_at` and `code_at`, and the room's set's words at `sets_at` (the layered kernel's).
    fn put(&self, mem: &mut Memory, light_at: usize, code_at: usize, sets_at: usize) {
        for (c, &l) in self.lin.iter().enumerate() {
            mem.bytes[light_at + 2 * c..light_at + 2 * c + 2].copy_from_slice(&l.to_le_bytes());
        }
        for (i, &c) in self.code16.iter().enumerate() {
            mem.bytes[code_at + 2 * i..code_at + 2 * i + 2].copy_from_slice(&c.to_le_bytes());
        }
        for (i, w) in self.words(0).iter().enumerate() {
            mem.bytes[sets_at + 8 * i..sets_at + 8 * i + 8].copy_from_slice(&w.to_le_bytes());
        }
    }

    /// A set's words (gpu_layout.rs `set_words`), as gpu.rs `present_update` makes them.
    fn words(&self, s: usize) -> [u64; gpu_layout::SET_SLOTS as usize] {
        let st = &self.sets[s];
        gpu_layout::set_words(&st.m, st.clip, st.gain, st.scale, st.lim, &st.c, valhall::f32_to_f16)
    }
}

/// The largest difference of two words' three 8-bit codes.
fn codes_apart(a: u32, b: u32) -> u32 {
    [4u32, 14, 24].iter().map(|&sh| ((a >> sh) & 0xFF).abs_diff((b >> sh) & 0xFF)).max().unwrap()
}

/// The fill alone (gpu_deck.rs `fill`, a week spiral) in the emulator against its sum on the CPU (`ferros_puck::fill::WeekSpiral::px`), lane for lane of the 16-bit pixel, at the sizes a calendar is shown at: a kernel of the fill and nothing else, an invocation a point of a grid over the square.
/// The two run the same sum in f32, so they differ by the rounding of the lanes' integer arithmetic (the kernel's `under` and `scale` against ferros_puck's) and by an ulp of the floats where the GPU's reciprocal root stands for a division: a few steps of 65535. True when a lane is further off than `FILL_STEPS`.
fn fills() -> bool {
    use ferros_puck::fill::WeekSpiral;
    use gpu_layout::dslot as ds;
    use valhall::ssa::{self, F, U};
    /// The most a lane may differ, steps of 65535: 2^-10 of white.
    const FILL_STEPS: u64 = 1 << 6;
    const SIDE_LOG2: u32 = 9;
    ssa::begin();
    ssa::reserve(ds::RESERVED);
    ssa::uniform_slots(64);
    let g = ssa::gid();
    let step = F::from_bits(ssa::uniform(ds::GRID, 0));
    let fx = F::from_u32(g & U::splat((1 << SIDE_LOG2) - 1)) * step + F::from_bits(ssa::uniform(ds::RECT, 0));
    let fy = F::from_u32(g >> SIDE_LOG2) * step + F::from_bits(ssa::uniform(ds::RECT, 1));
    let p = gpu_deck::fill(U::splat(0), fx, fy);
    ssa::store_at(ds::PHASE, g, 3, 0, p.0);
    ssa::store_at(ds::PHASE, g, 3, 4, p.1);
    let k = ssa::compile();
    println!("the fill alone: {} words, peak {} registers", k.words.len(), k.peak);
    let n = 1usize << (2 * SIDE_LOG2);
    let (items_at, out_at) = (0usize, 1usize << 16);
    let mut mem = Memory { base: VA, bytes: vec![0; out_at + 8 * n] };
    // A face of diameter d as the calendar makes one (ferros_faces::calendar `fill`: the hole a quarter of the radius, the rim inside the names' ring), `turns` weeks on it, in a dark theme's colours.
    let spiral = |d: f32, turns: f32, turn: f32, ray: f32, width: f32| {
        let r = d * 0.5;
        let (hole, rim) = (r * 0.25, r - r * (1. / 16.) - d * (3. / 64.));
        WeekSpiral { hole, rim, edge: r, turn, per_thick: turns / (rim - hole), ray: (ray.cos(), ray.sin()), width, line: [0x3E00, 0x4A00, 0x6100, 0x3FFF], ground: [[7400., 9100., 12800.], [-1840., -2260., -3170.], [-6., -9., -17.]] }
    };
    // (the face, glass pixels a square pixel, the grid's origin from the centre, its step): each whole face at a coarse step, then patches at a pixel and at a quarter pixel where the lines are.
    let cases: [(WeekSpiral, f32, (f32, f32), f32, &str); 8] = [
        (spiral(1344., 4., 0.371, 0.6123, 1.), 1., (-671.5, -671.5), 2.625, "1344 pixels, 4 weeks, whole"),
        (spiral(1344., 4., 0.371, 0.6123, 1.), 1., (-600.5, -100.5), 1., "1344 pixels, 4 weeks, a patch at the rim"),
        (spiral(1344., 4., 0.371, 0.6123, 1.), 1., (100.25, 120.25), 0.25, "1344 pixels, 4 weeks, a patch at a quarter pixel"),
        (spiral(1344., 1.3, 0.93, 4.1, 1.), 1., (-671.5, -671.5), 2.625, "1344 pixels, 1.3 weeks, whole"),
        (spiral(1344., 23.7, 0.11, 2.9, 1.), 1., (-200.5, -520.5), 1., "1344 pixels, 23.7 weeks, a patch"),
        (spiral(2046., 6., 0.59, 5.5, 1.), 0.657, (-1022.5, -1022.5), 3.996, "2046 pixels shown at 1344, 6 weeks, whole"),
        (spiral(606., 4., 0.205, 1.7, 1.), 1., (-302.5, -302.5), 1.184, "606 pixels, 4 weeks, whole"),
        (spiral(96., 4., 0.77, 0.3, 1.5), 2.2, (-47.875, -47.875), 0.1875, "96 pixels shown at 211, a line 1.5 pixels, whole"),
    ];
    let mut bad = false;
    for (f, per_glass, (ox, oy), step, name) in &cases {
        let words = gpu_fill::words(f, (2. * f.edge) as u32, *per_glass);
        for (i, w) in words.iter().enumerate() {
            let at = items_at + 4 * (gpu_layout::FILLS_WORD as usize + i);
            mem.bytes[at..at + 4].copy_from_slice(&w.to_le_bytes());
        }
        let mut u = [0u64; 64];
        u[ds::PHASE as usize] = VA + out_at as u64;
        u[ds::ITEMS as usize] = VA + items_at as u64;
        u[ds::GRID as usize] = step.to_bits() as u64;
        u[ds::RECT as usize] = ox.to_bits() as u64 | (oy.to_bits() as u64) << 32;
        let nu = ds::RESERVED as usize + k.consts.len();
        u[ds::RESERVED as usize..nu].copy_from_slice(&k.consts);
        for g in 0..n as u32 {
            run(&k.words, &u[..nu], [g, 0], &mut mem);
        }
        let c = f.consts(*per_glass);
        let (mut differ, mut over, mut far, mut lit) = (0usize, 0usize, 0u64, 0usize);
        for g in 0..n {
            let (x, y) = ((g & ((1 << SIDE_LOG2) - 1)) as f32 * step + ox, (g >> SIDE_LOG2) as f32 * step + oy);
            let got = u64::from_le_bytes(mem.bytes[out_at + 8 * g..out_at + 8 * g + 8].try_into().unwrap());
            let want = g2t_light(f.px(&c, x, y));
            let d = (0..4).map(|l| (got >> (16 * l) & 0xFFFF).abs_diff(want >> (16 * l) & 0xFFFF)).max().unwrap();
            differ += (d != 0) as usize;
            far = far.max(d);
            // A point on a line, between the hole and the rim: the reference's pixel is not black there.
            lit += (want & 0xFFFF_FFFF_FFFF != 0 && x * x + y * y > c.hole2 && x * x + y * y < c.rim2) as usize;
            if d > FILL_STEPS {
                if over < 3 {
                    println!("the fill, {name}, at {x},{y}: the kernel G#{got:016X}, the reference G#{want:016X}");
                }
                over += 1;
            }
        }
        println!("the fill, {name}: {differ} of {n} pixels differ, the most by {far} steps of 65535, {over} by more than {FILL_STEPS}; {lit} on a line of the spiral");
        bad |= over != 0;
    }
    bad
}

/// The tile lists alone (gpu_layout.rs `tile_lists`) on a glass of several tiles each way at each side a tile may have, whose width and height are no whole number of tiles: random circles and glows, some off an edge, some far larger than a tile, and jobs over the whole glass and over random rects.
/// Every pixel of the job's rect that a circle or a glow reaches (the kernel's own tests: the circle's q4 under d², the glow's between its circle and its reach) must find it in its tile's list, the circles before the glows and each in its table's order. Also said: how many entries a pixel's tile names for each it reaches (the walk's waste).
fn tile_lists() -> bool {
    use gpu_layout::{glow as g, item as e, GLOW_WORDS, ITEM_WORDS};
    let (w, h) = (500usize, 333usize);
    let mut s = 0x2545_F491_4F6C_DD1Du64;
    let (mut missing, mut disorder, mut named, mut hits) = (0usize, 0usize, 0usize, 0usize);
    for run in 0..24 {
        // Tiles of 32, 64 and 128 pixels in turn.
        let log2 = 5 + run as u32 % 3;
        let (tw, th) = gpu_layout::tiles(w, h, log2);
        let n = 1 + (rng(&mut s) % 40) as usize;
        let mut items = vec![0u32; n * ITEM_WORDS as usize];
        let mut glows = vec![[0u32; GLOW_WORDS as usize]; n];
        for k in 0..n {
            let d = 2 + (rng(&mut s) % if k % 7 == 0 { 700 } else { 120 }) as i32;
            let (x0, y0) = ((rng(&mut s) % (w as u64 + 200)) as i32 - 100 - d / 2, (rng(&mut s) % (h as u64 + 200)) as i32 - 100 - d / 2);
            // The circle anywhere in a pixel and its radius up to a pixel more (Q8 pixels), placed by the display's own function.
            let (cx, cy, r) = ((((2 * x0 + d) as i64) << 7) + (rng(&mut s) % 256) as i64, (((2 * y0 + d) as i64) << 7) + (rng(&mut s) % 256) as i64, ((d as i64) << 7) + (rng(&mut s) % 256) as i64);
            gpu_layout::item_place(&mut items[k * ITEM_WORDS as usize..], w as i64, h as i64, cx, cy, r, r, r, r, 1., 0.);
            // Its glow, reaching 1/frac of the radius: about the same circle.
            let frac = (1 + rng(&mut s) % 12) as f32;
            let q_max = (d * d) as f32 * (2. * frac + 1.) / (frac * frac);
            let out: f32 = ((d * d) as f32 + q_max).sqrt() * 0.5 + 1.;
            let (cx2, cy2) = (2 * x0 + d, 2 * y0 + d);
            let gl = &mut glows[k];
            gl[g::CX2 as usize] = (cx2 as f32).to_bits();
            gl[g::CY2 as usize] = (cy2 as f32).to_bits();
            gl[g::RAD as usize] = (d as f32).to_bits();
            gl[g::REACH as usize] = q_max.to_bits();
            gl[g::X0 as usize] = (cx2 as f32 * 0.5 - out).floor() as i32 as u32;
            gl[g::Y0 as usize] = (cy2 as f32 * 0.5 - out).floor() as i32 as u32;
            gl[g::SIDE as usize] = (2. * out).ceil() as u32 + 1;
        }
        let rect = if run % 3 == 0 {
            (0, 0, w as i32, h as i32)
        } else {
            let (a, b) = ((rng(&mut s) % w as u64) as i32, (rng(&mut s) % h as u64) as i32);
            (a, b, a + 1 + (rng(&mut s) % (w as u64 - a as u64)) as i32, b + 1 + (rng(&mut s) % (h as u64 - b as u64)) as i32)
        };
        let mut tiles = vec![0xDEAD_BEEFu32; 2 * tw * th];
        let mut lists = vec![0xFFFFu16; tw * th * 2 * gpu_layout::ITEMS_MAX as usize];
        gpu_layout::tile_lists(w, log2, rect, &items, &glows, None, &mut tiles, &mut lists);
        for y in rect.1..rect.3 {
            for x in rect.0..rect.2 {
                let t = (y as usize >> log2) * tw + (x as usize >> log2);
                let (first, ni, ng) = (tiles[2 * t] as usize, (tiles[2 * t + 1] & 0xFFFF) as usize, (tiles[2 * t + 1] >> 16) as usize);
                let (li, lg) = (&lists[first..first + ni], &lists[first + ni..first + ni + ng]);
                disorder += (!li.windows(2).all(|p| p[0] < p[1]) || !lg.windows(2).all(|p| p[0] < p[1])) as usize;
                named += ni + ng;
                for k in 0..n {
                    let it = &items[k * ITEM_WORDS as usize..];
                    // The kernel's own test (gpu_deck.rs `item`): in the box, and the pixel's centre nearer the circle's than its radius, whole numbers in the circle's units.
                    let ((bx, by), d) = (gpu_layout::item_corner(it), gpu_layout::item_side(it));
                    let (ii, jj) = (x - bx, y - by);
                    let half = it[e::RESAMPLE as usize] >> e::HALF_AT & e::HALF_MASK;
                    let (xx, yy) = ((((2 * ii + 1) as i64) << half) - it[e::CX as usize] as i32 as i64, (((2 * jj + 1) as i64) << half) - it[e::CY as usize] as i32 as i64);
                    if ii >= 0 && jj >= 0 && ii < d && jj < d && xx * xx + yy * yy < (gpu_layout::item_radius(it) as i64).pow(2) {
                        hits += 1;
                        missing += !li.contains(&(k as u16)) as usize;
                    }
                    let gl = &glows[k];
                    let (xf, yf) = ((2 * x + 1) as f32 - f32::from_bits(gl[g::CX2 as usize]), (2 * y + 1) as f32 - f32::from_bits(gl[g::CY2 as usize]));
                    let (dist, rad) = (xf.mul_add(xf, yf * yf).sqrt(), f32::from_bits(gl[g::RAD as usize]));
                    let q4 = (dist - rad) * (dist + rad);
                    if q4 > 0. && q4 < f32::from_bits(gl[g::REACH as usize]) {
                        hits += 1;
                        missing += !lg.contains(&(k as u16)) as usize;
                    }
                }
            }
        }
    }
    println!("the tile lists: {hits} pixel hits of circles and glows, {missing} not in the pixel's tile's list, {disorder} lists out of the tables' order; {:.2} entries named a hit", named as f64 / hits as f64);
    missing != 0 || disorder != 0
}

/// The fade view's kernel (gpu_fade.rs) against the loop it took the place of (hit.rs `fade_on_layer` until 2026-12-13): a phase of 1000 words, not a multiple of 16, random words and the ends (all zero, all ones, each channel at 0 and at 1), three showings; every word as the loop leaves it and nothing written past the phase. True if any differs.
fn fade() -> bool {
    use gpu_layout::fade as fs;
    let k = gpu_fade::record();
    println!("the fade view's kernel: {} words, peak {} registers", k.words.len(), k.peak);
    let n = 1000usize;
    let mut s = 0xD1B5_4A32_D192_ED03u64;
    let mut want: Vec<u32> = (0..n).map(|i| match i { 0 => 0, 1 => u32::MAX, 2 => 1 << 2 | 1 << 12 | 1 << 22, 3 => 3, _ => rng(&mut s) as u32 }).collect();
    let marker = 0xA5A5_5A5Au32;
    let mut mem = valhall::sim::Memory { base: VA, bytes: vec![0; 4 * (n + 64)] };
    for (i, w) in want.iter().chain(core::iter::repeat(&marker).take(64)).enumerate() {
        mem.bytes[4 * i..4 * i + 4].copy_from_slice(&w.to_le_bytes());
    }
    let mut u = [0u64; 64];
    u[fs::PHASE as usize] = VA;
    u[fs::COUNT as usize] = n as u64;
    let nu = fs::RESERVED as usize + k.consts.len();
    u[fs::RESERVED as usize..nu].copy_from_slice(&k.consts);
    let (mut off, mut past) = (0usize, 0usize);
    for _ in 0..3 {
        for g in 0..((n as u32 + 15) >> 4) * 16 {
            valhall::sim::run(&k.words, &u[..nu], [g, 0], &mut mem);
        }
        for v in want.iter_mut() {
            let step = fs::STEP;
            *v = (*v & 0x3FF << 22).saturating_sub(step << 22) | (*v & 0x3FF << 12).saturating_sub(step << 12) | (*v & 0x3FF << 2).saturating_sub(step << 2) | *v & 3;
        }
        let got = |i: usize| u32::from_le_bytes(mem.bytes[4 * i..4 * i + 4].try_into().unwrap());
        off += (0..n).filter(|&i| got(i) != want[i]).count();
        past += (n..n + 64).filter(|&i| got(i) != marker).count();
    }
    println!("the fade view: {off} of {n} words differ from the loop's over three showings, {past} written past the phase");
    off != 0 || past != 0
}

/// The hit map's view's kernel (gpu_view.rs) against the loop it took the place of (hit.rs `paint_stripe` and `colour` until 2026-12-13, the same steps here): a map of 1000 words, not a multiple of 16, random words and the ends, under three seeds and two channel masks; every word of the phase as the loop colours it, the map as it was, and nothing written past the phase. True if any differs.
fn view() -> bool {
    use gpu_layout::view as vs;
    let k = gpu_view::record();
    println!("the hit map's view's kernel: {} words, peak {} registers", k.words.len(), k.peak);
    let n = 1000usize;
    let mut s = 0xC2B2_AE3D_27D4_EB4Fu64;
    let map: Vec<u32> = (0..n).map(|i| match i { 0 => 0, 1 => u32::MAX, 2 => 1 << 16, 3 => 1, _ => rng(&mut s) as u32 }).collect();
    // The loop's colour: a hash of the word and the seed, one channel full, every code halved, the panel's word, the channels that are on.
    let colour = |id: u32, seed: u32, mask: u32| {
        let mut h = (id ^ seed.rotate_left(16)).wrapping_mul(0x9E37_79B9);
        h ^= h >> 15;
        h = h.wrapping_mul(0x85EB_CA6B);
        h ^= h >> 13;
        let mut c = [h & 1023, h >> 10 & 1023, h >> 20 & 1023];
        c[[0, 1, 2, 1][(h >> 30) as usize]] = 1023;
        ((c[2] >> 1) << 22 | (c[1] >> 1) << 12 | (c[0] >> 1) << 2 | 3) & mask
    };
    let marker = 0xA5A5_5A5Au32;
    let (mut off, mut past, mut moved) = (0usize, 0usize, 0usize);
    for (seed, mask) in [(1u32, u32::MAX), (0x1234_5678, u32::MAX), (0xFFFF_FFFF, 3 | 0x3FF << 12)] {
        // The phase, the marker past it, then the map.
        let mut mem = valhall::sim::Memory { base: VA, bytes: vec![0; 4 * (2 * n + 64)] };
        for (i, w) in core::iter::repeat(&marker).take(n + 64).chain(map.iter()).enumerate() {
            mem.bytes[4 * i..4 * i + 4].copy_from_slice(&w.to_le_bytes());
        }
        let mut u = [0u64; 64];
        u[vs::PHASE as usize] = VA;
        u[vs::COUNT as usize] = n as u64;
        u[vs::MAP as usize] = VA + 4 * (n as u64 + 64);
        u[vs::SEED as usize] = seed.rotate_left(16) as u64 | (mask as u64) << 32;
        let nu = vs::RESERVED as usize + k.consts.len();
        u[vs::RESERVED as usize..nu].copy_from_slice(&k.consts);
        for g in 0..((n as u32 + 15) >> 4) * 16 {
            valhall::sim::run(&k.words, &u[..nu], [g, 0], &mut mem);
        }
        let got = |i: usize| u32::from_le_bytes(mem.bytes[4 * i..4 * i + 4].try_into().unwrap());
        off += (0..n).filter(|&i| got(i) != colour(map[i], seed, mask)).count();
        past += (n..n + 64).filter(|&i| got(i) != marker).count();
        moved += (0..n).filter(|&i| got(n + 64 + i) != map[i]).count();
    }
    println!("the hit map's view: {off} of {} words differ from the loop's over three palettes, {past} written past the phase, {moved} of the map changed", 3 * n);
    off != 0 || past != 0 || moved != 0
}

/// The circles' test at every size (gpu_layout.rs `item_room`, gpu_deck.rs `item`): circles from a pixel's radius to 2^18 pixels on the Pro's glass, their edges thru it, their centres on it, and anywhere; the kernel's own steps, every one modulo 2^32, against the circle itself in f64 at pixels by the edge, at the glass's corners and at random. A pixel more than a pixel and a half from the edge must be inside or outside as the circle is, and one more than two and a half pixels inside whole; the ring's product under 2^32. True if any fails.
fn item_bounds() -> bool {
    use gpu_layout::item as e;
    let (gw, gh) = (1344i64, 2992i64);
    let mut s = 0x9E37_79B9_7F4A_7C15u64;
    let (mut bad, mut n, mut px, mut refused, mut least, mut stand, mut coarse) = (0usize, 0usize, 0usize, 0usize, i64::MAX, 0usize, 0usize);
    for k in 0..(1usize << 15) {
        let r = 256 + (rng(&mut s) % ((1u64 << (9 + k % 18)) - 256)) as i64;
        // A point of the glass, and the circle's edge within three pixels of it, or its centre there, or its centre anywhere within two radii.
        let (ax, ay) = ((rng(&mut s) % (gw as u64 * 256)) as i64, (rng(&mut s) % (gh as u64 * 256)) as i64);
        let turn = (rng(&mut s) % 4096) as f64 * core::f64::consts::TAU / 4096.;
        let off = match k % 4 {
            0 | 1 => r as f64 + (rng(&mut s) % 1536) as f64 - 768.,
            2 => 0.,
            _ => (rng(&mut s) % (2 * r as u64)) as f64,
        };
        let (cx, cy) = (ax + (off * turn.cos()) as i64, ay + (off * turn.sin()) as i64);
        let mut w = [0u32; gpu_layout::ITEM_WORDS as usize];
        if !gpu_layout::item_fits(gw, gh, cx, cy, r) {
            refused += 1;
            least = least.min(r);
            continue;
        }
        gpu_layout::item_place(&mut w, gw, gh, cx, cy, r, r, r, r, 1., 0.);
        n += 1;
        let half = w[e::RESAMPLE as usize] >> e::HALF_AT & e::HALF_MASK;
        let ((bx, by), d) = (gpu_layout::item_corner(&w), gpu_layout::item_side(&w) as u32);
        let (rs, wide) = (gpu_layout::item_radius(&w) as u32, 2u32 << half);
        bad += (w[e::RR as usize] != rs.wrapping_mul(rs) || w[e::RING as usize] != wide * (2 * rs - wide)) as usize;
        // The stand-in for a square wholly inside, and the circles past the old ceiling.
        stand += (r >> 8 >= 16384 && rs as i64 != r >> 7) as usize;
        coarse += (r >> 8 >= 16384) as usize;
        bad += (rs < wide || w[e::RECIP as usize] as u64 != (1u64 << 32) / (wide as u64 * (2 * rs as u64 - wide as u64)) || bx < 0 || by < 0) as usize;
        let mut at = |x: i64, y: i64| {
            if x < 0 || y < 0 || x >= gw || y >= gh {
                return;
            }
            px += 1;
            // The kernel's steps (gpu_deck.rs `item`).
            let (ii, jj) = ((x as u32).wrapping_sub(bx as u32), (y as u32).wrapping_sub(by as u32));
            let xx = ((ii << 1) + 1).wrapping_shl(half).wrapping_sub(w[e::CX as usize]);
            let yy = ((jj << 1) + 1).wrapping_shl(half).wrapping_sub(w[e::CY as usize]);
            let q = xx.wrapping_mul(xx).wrapping_add(yy.wrapping_mul(yy));
            let ee = w[e::RR as usize].wrapping_sub(q);
            let hit = ii < d && jj < d && ee < w[e::D as usize];
            let whole = hit && ee >= w[e::RING as usize];
            if hit && !whole {
                bad += (ee as u64 * w[e::RECIP as usize] as u64 >> 32 != 0) as usize;
            }
            // The circle itself: the pixel's centre from the circle's, in pixels.
            let (dx, dy) = (x as f64 + 0.5 - cx as f64 / 256., y as f64 + 0.5 - cy as f64 / 256.);
            let gap = r as f64 / 256. - dx.hypot(dy);
            bad += (gap > 1.5 && !hit || gap < -1.5 && hit || gap > 2.5 && !whole) as usize;
        };
        for j in -4..=4 {
            for i in -4..=4 {
                at((ax >> 8) + i, (ay >> 8) + j);
            }
        }
        for (x, y) in [(0, 0), (gw - 1, 0), (0, gh - 1), (gw - 1, gh - 1)] {
            at(x, y);
        }
        for _ in 0..64 {
            at((rng(&mut s) % gw as u64) as i64, (rng(&mut s) % gh as u64) as i64);
        }
    }
    // The map's zoom stops under `reach::reach` (payloads/map/src/reach.rs): no circle under it is refused, on this glass and on others, its edge thru a point of the glass or its centre anywhere within two radii.
    let mut under = 0usize;
    for (k, (w, h)) in [(1344i64, 2992i64), (1080, 2400), (2992, 1344), (3840, 2160), (400, 400)].into_iter().enumerate() {
        let top = reach::reach(w as u64, h as u64) as i64;
        for j in 0..(1usize << 14) {
            // Radii in the reach's last eighth, where the window is nearest its end, and its very top.
            let r = if j == 0 { (top << 8) - 1 } else { (top << 8) - 1 - (rng(&mut s) % ((top as u64) << 5)) as i64 };
            let (ax, ay) = ((rng(&mut s) % (w as u64 * 256)) as i64, (rng(&mut s) % (h as u64 * 256)) as i64);
            let turn = (rng(&mut s) % 4096) as f64 * core::f64::consts::TAU / 4096.;
            let off = if j % 4 != 3 { r as f64 + (rng(&mut s) % 1536) as f64 - 768. } else { (rng(&mut s) % (2 * r as u64)) as f64 };
            under += !gpu_layout::item_fits(w, h, ax + (off * turn.cos()) as i64, ay + (off * turn.sin()) as i64, r) as usize;
        }
        if k == 0 {
            println!("the map's reach on a glass {w} by {h}: {top} pixels of radius");
        }
    }
    println!("the map's reach: {under} circles under it refused, of 81920 on five glasses");
    bad += under;
    println!("the circles' entries on a glass {gw} by {gh}: {n} circles from 1 to 262143 pixels of radius ({coarse} of 16384 pixels and more, {stand} of them on the stand-in), {px} pixels tried, {bad} wrong; {refused} circles refused, the least of {} pixels", if refused == 0 { 0 } else { least >> 8 });
    bad != 0
}

/// Measuring (2026-12-13, the pans' floor: 1.37 ns a pixel on the Pro with every layer left out): the deck kernels' executed instructions a pixel, as valhall's sim counts them, by the kernel's length in words, the run's layers word, and how many circles and glows the pixel's tile names.
/// A list searched in line, no table: a few dozen classes.
static STEPS: std::sync::Mutex<Vec<((usize, u64, u32, u32), (u64, u64))>> = std::sync::Mutex::new(Vec::new());

fn steps_say() {
    let mut v = STEPS.lock().unwrap().clone();
    v.sort();
    println!("the deck kernels' executed instructions a pixel (kernel words, layers word, circles and glows in the pixel's tile: pixels, mean):");
    for ((words, layers, nc, ng), (px, steps)) in v {
        println!("  {words} words, layers {layers:2}, {nc} circles {ng} glows: {px:7} pixels, {:6.1}", steps as f64 / px as f64);
    }
}

fn main() {
    // The room's set a roll-off, then paper's clip; the absolute windows' a roll-off both times.
    let mut bad = fills();
    bad |= tile_lists();
    bad |= item_bounds();
    bad |= fade();
    bad |= view();
    // The lettering kernel: a lane may be one step of 65535 off (the coverage's f32 rounding), no more, and nothing outside the rect.
    let (_, lfar, lout) = letters();
    bad |= lfar > 1 || lout != 0;
    // The keys' kernel: the same allowance for its pixels; its keys and distances are honeycomb's own.
    // Letters, then each page of symbols: a label with no glyph in the face's table fails the check, since a key would stand blank.
    for (alt, shift, sym) in [(false, honeycomb::Shift::Off, 0), (true, honeycomb::Shift::Once, 0), (true, honeycomb::Shift::Off, 1), (true, honeycomb::Shift::Lock, 2)] {
        bad |= keys(alt, shift, sym);
    }
    for paper in [false, true] {
        println!("the room's set: {}", if paper { "paper's clip" } else { "a roll-off" });
        // All six windows, overlapping, the card's layer among them, over a layered window's four entries (the kernel walks a table, as many as are up); the card over the three that do not overlap; those three; the layered window alone; and none at all.
        bad |= check(&Pres::new(paper), paper, 0);
        bad |= check(&Pres::new(paper), paper, 2);
        bad |= check(&Pres::new(paper), paper, 3);
        bad |= check(&Pres::new(paper), paper, 6);
        bad |= check(&Pres::new(paper), paper, 10);
    }
    steps_say();
    std::process::exit(bad as i32);
}

/// The step 2 kernel and the layered one against the reference for one present; true when a word is off by more than a code or written outside its rect.
fn check(pres: &Pres, nearest: bool, skip: usize) -> bool {
    let k = gpu_kernel::record();
    println!("the compose kernel: {} words, peak {} registers", k.words.len(), k.peak);
    const LIGHT: usize = 1 << 20;
    const CODE: usize = (1 << 20) + (256 << 10);
    const SETS: usize = (1 << 20) + (384 << 10);
    // The frame alone's buffer (`slot::SCREEN` bit 4 of its second word, the capture's job): eight bytes a pixel past the sets.
    const CAP: usize = SETS + (1 << 10);
    // The windows' table past it: eight words an entry.
    const TABLE: usize = CAP + 8 * W * H;
    let mut mem = Memory { base: VA, bytes: vec![0; TABLE + (1 << 10)] };
    pres.put(&mut mem, LIGHT, CODE, SETS);
    let mut s = 0x9E37_79B9_7F4A_7C15u64;
    // The front: a quarter nothing in front, an eighth the mask whole (with and without its no-dither bit), the rest partly covering with what of the scene shows from 0 to 2^14.
    let mut front = vec![0u64; W * H];
    for f in front.iter_mut() {
        let r = rng(&mut s);
        let ch = |r: u64| (r & 0x3FFF) | (r >> 14 & 0x3FFF) << 16 | (r >> 28 & 0x3FFF) << 32;
        *f = match r >> 61 {
            0 | 1 => PASS,
            2 => ch(r) | (r >> 50 & 1) << 48,
            _ => {
                // What shows, and the channels so far no more than what the front covers (`under_pm`'s sum is at most one whole, so no channel passes its field).
                let t = (r >> 40) % 16385;
                let most = ((16384 - t) * 65535 >> 14) + 1;
                (0..3).fold(t << 49, |a, c| a | (rng(&mut s) % most) << (16 * c))
            }
        };
    }
    for (i, f) in front.iter().enumerate() {
        mem.bytes[FRONT + 8 * i..FRONT + 8 * i + 8].copy_from_slice(&f.to_le_bytes());
    }
    for y in 0..16 {
        mem.bytes[BLUE + 16 * y..BLUE + 16 * y + 16].copy_from_slice(&BLUE_T[y]);
    }
    // Frontmost first: a see-through window of codes over the others' corners, a fluor window that is not opaque over the middle, the card's layer (canvas pixels), then the three that do not overlap each other.
    let wins = [
        Win { rect: (40, 5, 75, 30), ring: (0, 0, 0, 0, 0), opaque: false, absolute: false, g2t: false, canvas: false, panel: false, layer: false, black: false, own: false },
        Win { rect: (10, 15, 90, 35), ring: (0, 0, 0, 0, 0), opaque: false, absolute: true, g2t: true, canvas: false, panel: false, layer: false, black: false, own: false },
        Win { rect: (20, 8, 70, 33), ring: (0, 0, 0, 0, 0), opaque: false, absolute: false, g2t: false, canvas: true, panel: false, layer: false, black: false, own: false },
        Win { rect: (0, 0, 60, 25), ring: (5, 55, 3, 23, 7), opaque: false, absolute: false, g2t: false, canvas: false, panel: true, layer: false, black: false, own: false },
        Win { rect: (60, 10, 100, 40), ring: (0, 0, 0, 0, 0), opaque: true, absolute: true, g2t: false, canvas: false, panel: false, layer: false, black: false, own: false },
        Win { rect: (0, 25, 60, 40), ring: (0, 0, 0, 0, 0), opaque: true, absolute: false, g2t: true, canvas: false, panel: false, layer: false, black: false, own: false },
        // A layered window behind them all, as gpu.rs `eligible` enters one: a pixel layer with a ring, an opaque pixel layer, its noise (codes in a layer of the display's own, opaque) and the black past it.
        Win { rect: (0, 0, 100, 30), ring: (10, 90, 2, 28, 5), opaque: false, absolute: false, g2t: false, canvas: false, panel: false, layer: true, black: false, own: false },
        Win { rect: (0, 0, 50, 40), ring: (0, 0, 0, 0, 0), opaque: true, absolute: false, g2t: false, canvas: false, panel: false, layer: true, black: false, own: false },
        Win { rect: (55, 0, 100, 36), ring: (0, 0, 0, 0, 0), opaque: true, absolute: false, g2t: false, canvas: false, panel: false, layer: false, black: false, own: true },
        Win { rect: (0, 0, 100, 40), ring: (0, 0, 0, 0, 0), opaque: true, absolute: false, g2t: false, canvas: false, panel: false, layer: false, black: true, own: true },
    ];
    // `skip` 0: all six over the layered window; 2: the card over the three that do not overlap; 3: those three; 6: the layered window alone; 10: none.
    let wins = &wins[skip..];
    // The surfaces: g2t codes, some see-through (bit 63), some with the no-dither bit, channels up to the field's top; the fluor window's α and darkness, a few pixels breaking darkness ≤ α.
    let mut surf = vec![vec![0u64; W * H]; wins.len()];
    for (j, sf) in surf.iter_mut().enumerate() {
        for (i, p) in sf.iter_mut().enumerate() {
            let r = rng(&mut s);
            *p = if wins[j].canvas {
                // A canvas pixel: α whole (the marker), none or between, each channel at most α (premultiplied).
                let a = match r & 7 { 0 => 0, 1 | 2 => 0xFFFF, _ => r >> 48 };
                let c = |sh: u32| ((r >> sh) & 0xFFFF) * a >> 16;
                a << 48 | c(0) | c(16) << 16 | c(32) << 32
            } else if wins[j].g2t {
                let a = (r >> 48) | if r & 3 == 0 { 0 } else { 0xF000 };
                let d = |sh: u32| if (r >> 40) & 31 == 0 { (r >> sh) & 0xFFFF } else { ((r >> sh) & 0xFFFF) * a >> 16 };
                a << 48 | d(0) << 32 | d(16) << 16 | d(32)
            } else {
                (r & 0xFFFF_FFFF_FFFF) | (r >> 50 & 1) << 48 | if r >> 59 == 0 { 1 << 63 } else { 0 }
            };
            mem.bytes[SURF + j * SURF_BYTES + 8 * i..SURF + j * SURF_BYTES + 8 * i + 8].copy_from_slice(&p.to_le_bytes());
        }
    }
    let (x0, y0, x1, y1) = (3usize, 1usize, 97usize, 38usize);
    let (mut wrong, mut far, mut outside, mut total) = (0usize, 0u32, 0usize, 0usize);
    // The frame alone, counted apart: the pixels that differ from the reference's before its present, and the words written outside the rect or into the phase.
    let (mut cap_wrong, mut cap_outside, mut cap_total) = (0usize, 0usize, 0usize);
    for (phase, cm, alone) in [(1usize, 0b111u32, false), (2, 0b101, false), (1, 0b111, true)] {
        let marker = 0xA5A5_A5A5u32;
        const UNWRITTEN: u64 = 0x1234_5678_9ABC_DEF0;
        for i in 0..W * H {
            mem.bytes[PHASE + 4 * i..PHASE + 4 * i + 4].copy_from_slice(&marker.to_le_bytes());
            mem.bytes[CAP + 8 * i..CAP + 8 * i + 8].copy_from_slice(&UNWRITTEN.to_le_bytes());
        }
        let blocks = ((x1 - x0) as u32).div_ceil(16);
        let mut u = [0u64; 64];
        let on = |b: u32| if cm >> b & 1 == 1 { 0xFFu64 } else { 0 };
        u[slot::PHASE as usize] = VA + if alone { CAP } else { PHASE } as u64;
        u[slot::FRONT as usize] = VA + FRONT as u64;
        u[slot::BLUE as usize] = VA + BLUE as u64;
        u[slot::RECT as usize] = (x0 as u64 | (y0 as u64) << 16) | (x1 as u64 | (y1 as u64) << 16) << 32;
        u[slot::GRID as usize] = blocks as u64 | ((1. / blocks as f32).to_bits() as u64) << 32;
        u[slot::SCREEN as usize] = W as u64 | (TURN[phase] as u64 | (alone as u64) << 4 | on(0) << 8 | on(1) << 16 | on(2) << 24) << 32;
        // The table: an app's surface reckoned from the surfaces' base, the card's layer (a layer of the display's own, bit 5) from the block's, which here is the memory's start.
        for (i, w) in wins.iter().enumerate() {
            use gpu_layout::win;
            let at = SURF + i * SURF_BYTES;
            let mut e = [0u32; gpu_layout::WIN_WORDS];
            e[win::PIXEL0 as usize] = if w.canvas || w.own { at / 8 } else { i * SURF_BYTES / 8 } as u32;
            e[win::FLAGS as usize] = w.opaque as u32 | (w.absolute as u32) << 1 | (w.g2t as u32) << 2 | (w.canvas as u32) << 4 | ((w.canvas || w.own) as u32) << 5 | (w.panel as u32) << 6 | (w.black as u32) << 7 | (w.layer as u32) << 8;
            e[win::RECT0 as usize] = w.rect.0 as u32 | (w.rect.1 as u32) << 16;
            e[win::RECT1 as usize] = w.rect.2 as u32 | (w.rect.3 as u32) << 16;
            e[win::RING0 as usize] = w.ring.0 as u32 | (w.ring.1 as u32) << 16;
            e[win::RING1 as usize] = w.ring.2 as u32 | (w.ring.3 as u32) << 16;
            e[win::ORIGIN as usize] = w.ring.4 as u32;
            for (j, x) in e.iter().enumerate() {
                mem.bytes[TABLE + 32 * i + 4 * j..TABLE + 32 * i + 4 * j + 4].copy_from_slice(&x.to_le_bytes());
            }
        }
        u[slot::WINS as usize] = VA + TABLE as u64;
        u[slot::SURF as usize] = VA + SURF as u64;
        u[slot::OWN as usize] = VA;
        u[slot::COUNT as usize] = wins.len() as u64;
        u[slot::PLIGHT as usize] = VA + LIGHT as u64;
        u[slot::PCODE as usize] = VA + CODE as u64;
        let n = gpu_layout::SET_SLOTS as usize;
        u[slot::SET as usize..slot::SET as usize + n].copy_from_slice(&pres.words(0));
        u[slot::SET_ABS as usize..slot::SET_ABS as usize + n].copy_from_slice(&pres.words(1));
        let n = slot::RESERVED as usize + k.consts.len();
        u[slot::RESERVED as usize..n].copy_from_slice(&k.consts);
        let rows = (y1 - y0) as u32;
        for g in 0..rows * blocks * 16 {
            run(&k.words, &u[..n], [g, 0], &mut mem);
        }
        for y in 0..H {
            for x in 0..W {
                let i = y * W + x;
                let got = u32::from_le_bytes(mem.bytes[PHASE + 4 * i..PHASE + 4 * i + 4].try_into().unwrap());
                let got_alone = u64::from_le_bytes(mem.bytes[CAP + 8 * i..CAP + 8 * i + 8].try_into().unwrap());
                if alone {
                    // The frame alone writes no word of the phase.
                    cap_outside += (got != marker) as usize;
                } else {
                    outside += (got_alone != UNWRITTEN) as usize;
                }
                if !(x >= x0 && x < x1 && y >= y0 && y < y1) {
                    outside += (!alone && got != marker) as usize;
                    cap_outside += (alone && got_alone != UNWRITTEN) as usize;
                    continue;
                }
                // The scene: each window's pixel read as main.rs `src_row` reads it and folded front to back in codes (main.rs `fold` in Normal), a transparency of one step taken as none (`PARTIAL`); the frontmost window covering the pixel says whether it is absolute.
                let (mut acc, mut t, mut flag, mut abs, mut raw, mut seen) = ([0u64; 3], 16384u64, 0u64, false, false, false);
                for (j, w) in wins.iter().enumerate() {
                    if x >= w.rect.0 && x < w.rect.2 && y >= w.rect.1 && y < w.rect.3 && t != 0 {
                        let (rx0, rx1, ry0, ry1, o) = w.ring;
                        let sy = if x >= rx0 && x < rx1 && y >= ry0 && y < ry1 { let (r, h) = (y - ry0 + o, ry1 - ry0); ry0 + if r >= h { r - h } else { r } } else { y };
                        let v = surf[j][sy * W + x];
                        let (c, tp, fl) = if w.black {
                            // Black past a layered window's noise: nothing of the entry's pixels.
                            ([0; 3], 0, None)
                        } else if w.layer {
                            // A layered window's pixel layer (layered.rs `row`): see-through adds nothing though the layer is opaque, and no no-dither bit.
                            if v >> 63 != 0 { ([0; 3], 16384, None) } else { ([v & 0xFFFF, v >> 16 & 0xFFFF, v >> 32 & 0xFFFF], v >> 49 & 0x3FFF, None) }
                        } else if w.canvas {
                            ([v & 0xFFFF, v >> 16 & 0xFFFF, v >> 32 & 0xFFFF], 16384 - (v >> 50), None)
                        } else if w.g2t {
                            let a = v >> 48;
                            let c = |sh: u32| a.saturating_sub(v >> sh & 0xFFFF);
                            ([c(32), c(16), c(0)], 16384 - (a >> 2), None)
                        } else if v >> 63 != 0 && !w.opaque {
                            ([0; 3], 16384, None)
                        } else {
                            ([v & 0xFFFF, v >> 16 & 0xFFFF, v >> 32 & 0xFFFF], if v >> 63 != 0 { 16384 } else { v >> 49 & 0x3FFF }, Some(v >> 48 & 1))
                        };
                        let tp = if w.opaque || tp < 2 { 0 } else { tp };
                        if t == 16384 && tp != 16384 {
                            flag |= fl.unwrap_or(0);
                        }
                        for k in 0..3 {
                            acc[k] += c[k] * t >> 14;
                        }
                        t = t * tp >> 14;
                        abs |= w.absolute && !seen;
                        raw |= w.panel && !seen;
                        seen = true;
                    }
                }
                let p = acc[0].min(0xFFFF) | acc[1].min(0xFFFF) << 16 | acc[2].min(0xFFFF) << 32 | flag << 48;
                // `glass_front` / `bars_front` from the front's (channels, what shows), then the present.
                let f = front[i];
                let t = f >> 49;
                let pass = t == 0x7FFF;
                let px = if pass { p } else { (0..3).fold(f & 1 << 48, |a, c| a | (((f >> (16 * c)) & 0xFFFF) + (((p >> (16 * c)) & 0xFFFF) * t >> 14)) << (16 * c)) };
                if alone {
                    // The pixel as it stands before the present: its codes and its no-dither bit.
                    cap_total += 1;
                    if got_alone != px {
                        if cap_wrong < 4 {
                            println!("the frame alone at {x},{y}: the kernel G#{got_alone:016X}, the reference G#{px:016X} (front G#{f:016X}, scene G#{p:016X})");
                        }
                        cap_wrong += 1;
                    }
                    continue;
                }
                let c = [px & 0xFFFF, px >> 16 & 0xFFFF, px >> 32 & 0xFFFF];
                let want = pres.word(c, px >> 48 & 1, abs && pass, raw && pass, x, y, phase, cm);
                total += 1;
                if got != want {
                    let d = codes_apart(got, want);
                    far = far.max(d);
                    if wrong < 4 && d > 1 {
                        println!("phase {phase} at {x},{y}: the kernel G#{got:08X}, the reference G#{want:08X} (front G#{f:016X}, scene G#{p:016X})");
                    }
                    wrong += 1;
                }
            }
        }
    }
    println!("{wrong} of {total} words of the owed rects differ (the most by {far} 8-bit codes: f16's rounding order), {outside} written outside them");
    println!("the frame alone: {cap_wrong} of {cap_total} pixels differ from the reference's before its present, {cap_outside} words written outside the rect or into the phase");
    let (_, lfar, lout) = layered(pres);
    // The circles' sampler linear with the first set, nearest with the second (the display's op 86 chooses).
    let (_, dfar, dout) = deck(pres, nearest);
    outside + lout + dout + cap_wrong + cap_outside != 0 || far > 1 || lfar > 1 || dfar > 1
}

/// The layered kernel (gpu_layers.rs, step 4) in the emulator, a workgroup a half-row with its storage and barriers, against the same frame worked out on the CPU: the parallel noise by its scalar reference (compbench noise.rs `reference_row`), baked by compbench's scalar bake (tables.rs `bake_px`, the display's bake in the kernel's order), the pixel layers front to back in codes, the front layer and the present. → (words that differ, the most by in 8-bit codes, words written outside the owed rect).
fn layered(pres: &Pres) -> (usize, u32, usize) {
    use gpu_layout::lslot as ls;
    use valhall::sim::run_group;
    const LW: usize = 300;
    const LH: usize = 24;
    let k = gpu_layers::record();
    println!("the layered kernel: {} words, peak {} registers, workgroup 2^{}, {} B of storage", k.words.len(), k.peak, k.wg_log2, k.shared_bytes);
    let (front_at, blue_at, light_at, code_at, lay_at, phase_at) = (0usize, 1 << 20, 2 << 20, 3 << 20, 4 << 20, 6 << 20);
    let (plight_at, pcode_at, psets_at) = (8 << 20, (8 << 20) + (256 << 10), (8 << 20) + (384 << 10));
    let mut mem = Memory { base: VA, bytes: vec![0; (8 << 20) + (512 << 10)] };
    pres.put(&mut mem, plight_at, pcode_at, psets_at);
    let mut s = 0x2545_F491_4F6C_DD1Du64;
    let put64 = |m: &mut Memory, at: usize, v: u64| m.bytes[at..at + 8].copy_from_slice(&v.to_le_bytes());
    // The bake: compbench's tables for white two stops under the E peak (as its bench), the Pro's ODT.
    let odt = tables::odt_scaled(false);
    let kg = tables::gain(0.25);
    let light: Vec<u16> = (0..1 << 16).map(|c| tables::light_entry(kg, c, valhall::f32_to_f16)).collect();
    let code: Vec<f32> = (0..layout::CODE_STEPS + 2).map(|i| tables::code_entry(i, false)).collect();
    for (c, &l) in light.iter().enumerate() {
        mem.bytes[light_at + 2 * c..light_at + 2 * c + 2].copy_from_slice(&l.to_le_bytes());
    }
    for (i, &c) in code.iter().enumerate() {
        mem.bytes[code_at + 4 * i..code_at + 4 * i + 4].copy_from_slice(&c.to_bits().to_le_bytes());
    }
    for y in 0..16 {
        mem.bytes[blue_at + 16 * y..blue_at + 16 * y + 16].copy_from_slice(&BLUE_T[y]);
    }
    // The front: nothing in front but the first and last two columns (the mask, an edge), and a bar over the top three rows.
    let mut front = vec![PASS; LW * LH];
    for y in 0..LH {
        for x in 0..LW {
            let f = &mut front[y * LW + x];
            if x < 2 || x >= LW - 2 {
                *f = 0x1000 | 0x0800 << 16 | 1 << 48;
            } else if y < 3 && x > 40 && x < 90 {
                let t = (rng(&mut s) % 16385) as u64;
                let most = ((16384 - t) * 65535 >> 14) + 1;
                *f = (0..3).fold(t << 49, |a, c| a | (rng(&mut s) % most) << (16 * c));
            }
        }
    }
    for (i, &f) in front.iter().enumerate() {
        put64(&mut mem, front_at + 8 * i, f);
    }
    // Two layers: the chrome over the top 6 rows (opaque, partly covered and see-through pixels), the content under it with a ring and see-through gaps.
    let mut lay = vec![vec![0u64; LW * LH]; 2];
    for y in 0..LH {
        for x in 0..LW {
            let r = rng(&mut s);
            let lt = match r >> 62 {
                0 => 0,
                1 => (r >> 30) & 0x3FFF,
                _ => 0,
            };
            let see = r >> 60 == 0xF;
            // Premultiplied: a channel no more than what the pixel covers.
            let most = ((16384 - lt) * 65535 >> 14) + 1;
            let ch = (0..3).fold(0u64, |a, c| a | (rng(&mut s) % most) << (16 * c));
            lay[0][y * LW + x] = if see { 1 << 63 | ch } else { ch | lt << 49 };
            let r2 = rng(&mut s);
            lay[1][y * LW + x] = if r2 >> 61 == 0 { 1 << 63 } else { (r2 & 0xFFFF_FFFF_FFFF) | 1 << 49 };
        }
    }
    for (l, px) in lay.iter().enumerate() {
        for (i, &p) in px.iter().enumerate() {
            put64(&mut mem, lay_at + l * LW * LH * 8 + 8 * i, p);
        }
    }
    let layers = [((0usize, 0usize, LW, 6usize), (0usize, 0usize, 0usize, 0usize, 0usize)), ((0, 0, LW, LH), (10, 290, 2, 22, 5))];
    let walk = (0x0FFF_0FFF_1FFFu64, 0x3FFF_3FFF_3FFFu64, 0x1000_1800_2000u64);
    let (axis, scroll, texh, frame) = (LW / 2, 5u32, LH as u32, 0u32);
    let clip = (2usize, 1usize, LW - 2, LH - 1);
    let (x0, y0, x1, y1) = (1usize, 0usize, 297usize, 23usize);
    let marker = 0xA5A5_A5A5u32;
    let mut far = 0u32;
    let (mut wrong, mut outside) = (0usize, 0usize);
    // The noise alone (`lslot::SCREEN` bit 4, gpu.rs `noise_job`), the third run: its buffer past the phase's, each pixel's baked noise against the same scalar bake, the most a channel is off in 16-bit codes, and what was written outside the rect's share of the clip or into the phase.
    let noise_at = 7usize << 20;
    const UNWRITTEN: u64 = 0x1234_5678_9ABC_DEF0;
    let (mut nwrong, mut nfar, mut noutside, mut ntotal) = (0usize, 0u64, 0usize, 0usize);
    for (phase, cm, alone) in [(1usize, 0b111u32, false), (3, 0b011, false), (1, 0b111, true)] {
        for i in 0..LW * LH {
            mem.bytes[phase_at + 4 * i..phase_at + 4 * i + 4].copy_from_slice(&marker.to_le_bytes());
            put64(&mut mem, noise_at + 8 * i, UNWRITTEN);
        }
        let on = |b: u32| if cm >> b & 1 == 1 { 0xFFu64 } else { 0 };
        let mut u = [0u64; 64];
        let pair = |a: u64, b: u64| a | b << 32;
        let xy = |x: usize, y: usize| (x | y << 16) as u64;
        u[ls::PHASE as usize] = VA + if alone { noise_at } else { phase_at } as u64;
        u[ls::FRONT as usize] = VA + front_at as u64;
        u[ls::BLUE as usize] = VA + blue_at as u64;
        u[ls::RECT as usize] = pair(xy(x0, y0), xy(x1, y1));
        u[ls::SCREEN as usize] = pair(LW as u64, TURN[phase] as u64 | (alone as u64) << 4 | on(0) << 8 | on(1) << 16 | on(2) << 24);
        let rows = (y1 - y0) as u32;
        // Both sides: right first; each reaches from the axis to the rect's far edge on its side.
        u[ls::SIDE as usize] = pair(0, rows as u64);
        u[ls::STEPS as usize] = pair((x1 - axis) as u64, (axis - x0) as u64);
        u[ls::AXIS as usize] = pair(axis as u64, scroll as u64);
        u[ls::TEX as usize] = pair(texh as u64, frame as u64);
        u[ls::MASK as usize] = walk.0;
        u[ls::SPECKLE as usize] = walk.1;
        u[ls::BASE as usize] = walk.2;
        u[ls::SHIMMER as usize] = 0;
        u[ls::CLIP as usize] = pair(xy(clip.0, clip.1), xy(clip.2, clip.3));
        u[ls::LIGHT as usize] = VA + light_at as u64;
        u[ls::CODE as usize] = VA + code_at as u64;
        for i in 0..5 {
            let w = |j: usize| if j < 9 { odt[j].to_bits() as u64 } else { 0 };
            u[ls::ODT as usize + i] = pair(w(2 * i), w(2 * i + 1));
        }
        for (l, &(r, ring)) in layers.iter().enumerate() {
            let b = ls::LAYER as usize + 4 * l;
            u[b] = VA + (lay_at + l * LW * LH * 8) as u64;
            u[b + 1] = pair(xy(r.0, r.1), xy(r.2, r.3));
            u[b + 2] = pair(xy(ring.0, ring.1), xy(ring.2, ring.3));
            u[b + 3] = ring.4 as u64;
        }
        u[ls::PLIGHT as usize] = VA + plight_at as u64;
        u[ls::PCODE as usize] = VA + pcode_at as u64;
        u[ls::PSET as usize] = VA + psets_at as u64;
        let n = ls::RESERVED as usize + k.consts.len();
        u[ls::RESERVED as usize..n].copy_from_slice(&k.consts);
        for g in 0..2 * rows {
            run_group(&k.words, &u[..n], g << k.wg_log2, 0, 1 << k.wg_log2, k.shared_bytes as usize, &mut mem);
        }
        // The reference.
        let mut half = vec![0u64; LW];
        for y in 0..LH {
            let t = ((y as i64 - scroll as i64).rem_euclid(texh as i64)) as u32;
            let mut nzr = vec![0u64; LW];
            noise::reference_row(t, false, LW - axis, walk.0, walk.1, walk.2, frame, &mut half);
            nzr[axis..].copy_from_slice(&half[..LW - axis]);
            noise::reference_row(t, true, axis, walk.0, walk.1, walk.2, frame, &mut half);
            for j in 0..axis {
                nzr[axis - 1 - j] = half[j];
            }
            for x in 0..LW {
                let i = y * LW + x;
                let got = u32::from_le_bytes(mem.bytes[phase_at + 4 * i..phase_at + 4 * i + 4].try_into().unwrap());
                let got_noise = u64::from_le_bytes(mem.bytes[noise_at + 8 * i..noise_at + 8 * i + 8].try_into().unwrap());
                if alone {
                    // No phase word, and a pixel only inside the rect and the clip.
                    noutside += (got != marker) as usize;
                    if !(x >= x0 && x < x1 && y >= y0 && y < y1 && x >= clip.0 && x < clip.2 && y >= clip.1 && y < clip.3) {
                        noutside += (got_noise != UNWRITTEN) as usize;
                        continue;
                    }
                    let nb = tables::bake_px(nzr[x], &light, &code, &odt, valhall::f16_to_f32);
                    ntotal += 1;
                    let d = (0..3).map(|c| (got_noise >> (16 * c) & 0xFFFF).abs_diff(nb[c] as u64)).max().unwrap();
                    nfar = nfar.max(d).max(got_noise >> 48);
                    nwrong += (d != 0 || got_noise >> 48 != 0) as usize;
                    continue;
                }
                outside += (got_noise != UNWRITTEN) as usize;
                if !(x >= x0 && x < x1 && y >= y0 && y < y1) {
                    outside += (got != marker) as usize;
                    continue;
                }
                let (mut acc, mut clear) = ([0u64; 3], 16384u64);
                for (l, &(r, ring)) in layers.iter().enumerate() {
                    if !(x >= r.0 && x < r.2 && y >= r.1 && y < r.3) || clear == 0 {
                        continue;
                    }
                    let (rx0, rx1, ry0, ry1, o) = ring;
                    let sy = if x >= rx0 && x < rx1 && y >= ry0 && y < ry1 { let (rr, h) = (y - ry0 + o, ry1 - ry0); ry0 + if rr >= h { rr - h } else { rr } } else { y };
                    let v = lay[l][sy * LW + x];
                    let see = v >> 63 != 0;
                    let lt = if see { 16384 } else { v >> 49 & 0x3FFF };
                    for c in 0..3 {
                        let ch = if see { 0 } else { (v >> (16 * c)) & 0xFFFF };
                        acc[c] += ch * clear >> 14;
                    }
                    clear = clear * lt >> 14;
                }
                if x >= clip.0 && x < clip.2 && y >= clip.1 && y < clip.3 && clear != 0 {
                    let nb = tables::bake_px(nzr[x], &light, &code, &odt, valhall::f16_to_f32);
                    for c in 0..3 {
                        acc[c] += nb[c] as u64 * clear >> 14;
                    }
                }
                let f = front[i];
                let ft = f >> 49;
                let px = if ft == 0x7FFF { acc[0] | acc[1] << 16 | acc[2] << 32 } else { (0..3).fold(f & 1 << 48, |a, c| a | (((f >> (16 * c)) & 0xFFFF) + (acc[c] * ft >> 14)) << (16 * c)) };
                let want = pres.word([px & 0xFFFF, px >> 16 & 0xFFFF, px >> 32 & 0xFFFF], px >> 48 & 1, false, false, x, y, phase, cm);
                if got != want {
                    let d = codes_apart(got, want);
                    far = far.max(d);
                    if wrong < 3 && d > 1 {
                        println!("layered, phase {phase} at {x},{y}: the kernel G#{got:08X}, the reference G#{want:08X}");
                    }
                    wrong += 1;
                }
            }
        }
    }
    println!("layered: {wrong} words of the owed rects differ (the most by {far} 8-bit codes: the bake's f32 rounding and f16's order), {outside} written outside them");
    println!("layered, the noise alone: {nwrong} of {ntotal} pixels differ from the scalar bake (the most by {nfar} of 65536), {noutside} words written outside the rect's share of the clip or into the phase");
    (wrong, far, outside + noutside + (nfar > NOISE_FAR) as usize)
}

/// neon.rs `under2` on one pixel (R, G, B, α at 16 bits): `f` in front of `b`, fluor's kernel (one whole 65536, floored, a plain add).
/// The reference's layers are premultiplied, so no lane passes 65535 (gpu_deck.rs `under`'s proof); one that did would say so here, not carry.
fn under16(f: u64, b: u64) -> u64 {
    let room = 65536 - (f >> 48);
    (0..4).fold(0u64, |a, c| {
        let s = ((f >> (16 * c)) & 0xFFFF) + (((b >> (16 * c)) & 0xFFFF) * room >> 16);
        assert!(s <= 0xFFFF, "under16: a lane past 65535: front G#{f:X} back G#{b:X}");
        a | s << (16 * c)
    })
}

/// A circle as the arrow table holds it (gpu_layout.rs `item`), for the reference: the circle on the glass (corner x0, y0 and diameter d in whole pixels, moved and grown by `sub`, Q8 pixels, to place it finer), its square's pixel 0 (u64 index) and side (the square's circle at its centre, its radius half the side), the turn from the glass's face to the square's (None: none), the plane's pixel.
struct Item {
    x0: i64,
    y0: i64,
    d: i64,
    sub: (i64, i64, i64),
    square: usize,
    side: i64,
    turn: Option<f64>,
    plane: u64,
    /// The fill under its square in place of the plane (ferros_puck::fill), None for the plane.
    fill: Option<ferros_puck::fill::WeekSpiral>,
    /// The display's own buffer (gpu_layout.rs `item::OWN`): canvas pixels, read from the arrow table's base, `own` its pixel 0 as an index from there.
    own: Option<u32>,
    /// How much of the circle shows (gpu_layout.rs `item::WHOLE_AT`), Q15: whole, or a flight's fade.
    whole: u32,
}

impl Item {
    /// The circle: centre and radius, Q8 pixels.
    fn circle(&self) -> (i64, i64, i64) {
        (((2 * self.x0 + self.d) << 7) + self.sub.0, ((2 * self.y0 + self.d) << 7) + self.sub.1, (self.d << 7) + self.sub.2)
    }

    /// The glass's whole pixels its entry reaches (gpu_layout.rs `item_room`: the circle's box cut to the glass).
    fn boxed(&self) -> (i64, i64, i64) {
        let w = self.words();
        let (x, y) = gpu_layout::item_corner(&w);
        (x as i64, y as i64, gpu_layout::item_side(&w) as i64)
    }

    /// The circle's diameter over its square's side: a fill's lines keep their width on the glass by it.
    fn shown(&self) -> f32 {
        self.circle().2 as f32 / (self.side << 7) as f32
    }

    /// Its table entry, its place by the display's own function (gpu_layout.rs `item_place`).
    fn words(&self) -> [u32; gpu_layout::ITEM_WORDS as usize] {
        use gpu_layout::item as e;
        let mut w = [0u32; gpu_layout::ITEM_WORDS as usize];
        let (cx, cy, r) = self.circle();
        let half = self.side << 7;
        let (kc, ks) = self.turn.map_or((1., 0.), |t| (t.cos() as f32, t.sin() as f32));
        gpu_layout::item_place(&mut w, W as i64, H as i64, cx, cy, r, half, half, half, kc, ks);
        w[e::SQUARE as usize] = self.own.unwrap_or(self.square as u32);
        w[e::RESAMPLE as usize] |= if self.own.is_some() { e::OWN } else { 0 } | if self.fill.is_some() { e::FILLED } else { 0 };
        w[e::SIDE as usize] = self.side as u32;
        w[e::PLANE_LO as usize] = self.plane as u32;
        w[e::PLANE_HI as usize] = (self.plane >> 32) as u32;
        gpu_layout::item_whole(&mut w, self.whole);
        w
    }

    /// Glass (x, y)'s pixel index in the square, Q16, by the kernel's own whole-number steps from the entry's words (gpu_deck.rs `item`).
    fn index(&self, x: i64, y: i64) -> (i32, i32) {
        use gpu_layout::item as e;
        let w = self.words();
        let g = |k: u32| w[k as usize];
        let (bx, by, _) = self.boxed();
        let (i, j) = ((x - bx) as u32, (y - by) as u32);
        let u = g(e::U0).wrapping_add(i.wrapping_mul(g(e::CU))).wrapping_sub(j.wrapping_mul(g(e::SU)));
        let v = g(e::V0).wrapping_add(i.wrapping_mul(g(e::SU))).wrapping_add(j.wrapping_mul(g(e::CU)));
        (u as i32, v as i32)
    }

    /// What lies under its square's pixel at glass (x, y), as the canvas holds a pixel: the plane, or its fill at the pixel's place in the square (the index the kernel makes, Q16, plus the square's centre: gpu_deck.rs `item`).
    fn ground(&self, x: i64, y: i64) -> u64 {
        let Some(f) = &self.fill else { return self.plane };
        let (u, v) = self.index(x, y);
        let off = 0.5 - self.side as f32 * 0.5;
        let at = |q: i32| q as f32 * (1. / (1 << 16) as f32) + off;
        g2t_light(f.px(&f.consts(self.shown()), at(u), at(v)))
    }

    /// Its coverage at glass (x, y), Q15 (docs/PUCK-LAYERS.md "The per-pixel test"), None outside its circle: whole numbers in the circle's units, reckoned here in 64 bits from the entry's words, so a kernel whose 32 bits wrapped would differ.
    fn coverage(&self, x: i64, y: i64, smooth: bool) -> Option<u64> {
        use gpu_layout::item as e;
        let w = self.words();
        // The centre's words are two's complement (it may lie outside the entry's pixels).
        let g = |k: u32| w[k as usize] as i32 as i64;
        let (bx, by, d) = self.boxed();
        let (i, j) = (x - bx, y - by);
        if i < 0 || j < 0 || i >= d || j >= d {
            return None;
        }
        let half = g(e::RESAMPLE) >> e::HALF_AT & e::HALF_MASK as i64;
        let (xx, yy) = (((2 * i + 1) << half) - g(e::CX), ((2 * j + 1) << half) - g(e::CY));
        let (q, r, wide) = (xx * xx + yy * yy, gpu_layout::item_radius(&w) as i64, 2i64 << half);
        if q >= r * r {
            return None;
        }
        // How much of the circle shows (`item::WHOLE_AT`): the coverage by it, as the kernel's last step.
        let whole = (w[e::RESAMPLE as usize] >> e::WHOLE_AT) as u64;
        if q <= (r - wide) * (r - wide) {
            return Some(whole);
        }
        assert_eq!(w[e::RECIP as usize] as i64, (1i64 << 32) / (wide * (2 * r - wide)));
        let t = ((r * r - q) * w[e::RECIP as usize] as i64) as u64 >> 17;
        assert!(t <= 1 << 15);
        let s = ((t * t) >> 15) * (3 * (1 << 15) - 2 * t) >> 15;
        Some((if smooth { s } else { t }) * whole >> 15)
    }

    /// Its square's pixel under glass (x, y) (G2t16), the square's rows `ferros_puck::row` apart, thru the transform as the GPU's sampler reads it (valhall::tex `linear` or `nearest`, held at the square's side), at the place the kernel's own steps give (the index in whole numbers, a float only for the sampler) and each channel back to 16 bits as the kernel rounds it.
    fn sample(&self, sq: &[u64], x: i64, y: i64, nearest: bool) -> u64 {
        let row = ferros_puck::row(self.side as u64) as i64;
        let (u, v) = self.index(x, y);
        // The place in 2^-8 of a texel as the emulator's sampler takes it (valhall sim.rs): to the nearest for the linear filter, down for the nearest one.
        let place = |q: i32| {
            let p = (q as f32 * (1. / 65536.) + 0.5) as f64 * 256.;
            if nearest { p.floor() as i64 } else { p.round_ties_even() as i64 }
        };
        let filter = if nearest { valhall::tex::nearest } else { valhall::tex::linear };
        let c = filter(place(u), place(v), (self.side, self.side), valhall::tex::Wrap::Edge, |a, b| {
            let g = sq[(b * row + a) as usize];
            [g as u16, (g >> 16) as u16, (g >> 32) as u16, (g >> 48) as u16]
        });
        (0..4).fold(0u64, |a, k| a | (c[k].mul_add(65535., 0.5) as u32 as u64) << (16 * k))
    }
}

/// A G2t16 pixel's light as the canvas holds it: each channel α less its darkness, held at 0 (bake.rs `g2t_identity`), R G B α.
fn g2t_light(g: u64) -> u64 {
    let a = g >> 48;
    let c = |sh: u32| a.saturating_sub(g >> sh & 0xFFFF);
    c(32) | c(16) << 16 | c(0) << 32 | a << 48
}

/// Every lane times `c` (Q15), floored.
fn scale16(p: u64, c: u64) -> u64 {
    (0..4).fold(0u64, |a, k| a | ((p >> (16 * k) & 0xFFFF) * c >> 15) << (16 * k))
}

/// The lettering kernel (gpu_letters.rs) in the emulator against the same run worked out on the CPU: Oxanium's own table (tools/glyph-table) as the page, a line of words at a size that is no whole number of texels a pixel, kerned tighter than the face sets it so neighbours' ink overlaps, lettered in a colour in front of a layer of random pixels.
/// The reference reads the page as the Pro's sampler does (valhall::tex `linear`) at the places the kernel's f32 arithmetic gives, takes the largest of the three glyphs' values, and makes the coverage and the pixel by the kernel's own steps in f32 and integers.
/// Returns (pixels of the rect that differ, the most a 16-bit lane is apart, pixels written outside the rect).
fn letters() -> (usize, u64, usize) {
    use gpu_layout::tslot as ts;
    use valhall::tex::{self, Format, Plane, Sampler, Texture, Wrap};
    let font = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/fonts/Oxanium-Regular+glyphs.ttf")).expect("the face");
    let (glyphs, page, rows) = table::build(swash::FontRef::from_index(&font, 0).expect("a face"));
    let k = gpu_letters::record();
    println!("the lettering kernel: {} words, peak {} registers", k.words.len(), k.peak);
    let (w, h) = (W, H);
    let (out_at, cols_at, recs_at, table_at, descs_at, plane_at, page_at) = (0usize, 1 << 16, (1 << 16) + (1 << 12), 1 << 17, (1 << 17) + (1 << 10), (1 << 17) + (1 << 11), 1 << 18);
    let mut mem = Memory { base: VA, bytes: vec![0; (1 << 18) + 2 * table::PAGE_W * rows] };
    let va = |at: usize| VA + at as u64;
    let put32 = |mem: &mut Memory, at: usize, v: &[u32]| {
        for (i, x) in v.iter().enumerate() {
            mem.bytes[at + 4 * i..at + 4 * i + 4].copy_from_slice(&x.to_le_bytes());
        }
    };
    for (i, t) in page.iter().enumerate() {
        mem.bytes[page_at + 2 * i..page_at + 2 * i + 2].copy_from_slice(&t.to_le_bytes());
    }
    put32(&mut mem, table_at, &tex::entry(va(descs_at), 2 * tex::DESC as u64));
    put32(&mut mem, descs_at, &Texture { format: Format::R16, width: table::PAGE_W as u32, height: rows as u32, plane: va(plane_at) }.words());
    put32(&mut mem, descs_at + tex::DESC, &Sampler { nearest: false, wrap: Wrap::Edge, normalized: false }.words());
    put32(&mut mem, plane_at, &Plane { format: Format::R16, width: table::PAGE_W as u32, height: rows as u32, row_bytes: 2 * table::PAGE_W as u32, texels: va(page_at) }.words());
    let srt = tex::srt(va(table_at), 1);
    // The run: 21.3 pixels an em, the pen from 3.4 pixels in, the baseline at row 27.6, every advance 0.8 of the face's.
    let (px, base) = (21.3f32, 27.6f32);
    let scale = px / table::EM as f32;
    let tpp = 1. / scale;
    let gain = 2. * table::SPAN as f32 * scale;
    let mut recs: Vec<[f32; 6]> = vec![[0., 0., 0., 0., 1., 1.]];
    let mut pens = Vec::new();
    let mut pen = 3.4f32;
    for c in "AVA fjord".chars() {
        let g = glyphs.iter().find(|g| g.ch == c).expect("the face has it");
        pens.push(pen);
        recs.push([pen + g.bearing.0 as f32 * scale, base - g.bearing.1 as f32 * scale, g.at.0 as f32, g.at.1 as f32, if g.at.2 == 0 { 1. } else { g.at.2 as f32 }, if g.at.3 == 0 { 1. } else { g.at.3 as f32 }]);
        pen += g.advance as f32 / 64. * scale * 0.8;
    }
    recs.push([0., 0., 0., 0., 1., 1.]);
    let (x0, y0, x1, y1) = (2usize, 3usize, 97usize, 38usize);
    // A column's glyph: the last whose pen is at or left of the column's centre (the first before any pen); the record before it is its index, since record 0 is the guard.
    let slot_of = |x: usize| pens.iter().rposition(|&p| p <= x as f32 + 0.5).unwrap_or(0);
    for x in x0..x1 {
        mem.bytes[cols_at + 2 * (x - x0)..cols_at + 2 * (x - x0) + 2].copy_from_slice(&(slot_of(x) as u16).to_le_bytes());
    }
    for (i, r) in recs.iter().enumerate() {
        put32(&mut mem, recs_at + 32 * i, &r.map(f32::to_bits));
    }
    let mut s = 0x9E37_79B9_7F4A_7C15u64;
    let mut dst = vec![0u64; w * h];
    for p in dst.iter_mut() {
        let r = rng(&mut s);
        let a = match r >> 62 {
            0 => 0,
            1 => 0xFFFF,
            _ => r >> 46 & 0xFFFF,
        };
        *p = (0..3).fold(a << 48, |acc, c| acc | (rng(&mut s) % (a + 1)) << (16 * c));
    }
    for (i, p) in dst.iter().enumerate() {
        mem.bytes[out_at + 8 * i..out_at + 8 * i + 8].copy_from_slice(&p.to_le_bytes());
    }
    let colour = 0xE000_D000_B000_9000u64;
    let blocks = ((x1 - x0) as u32).div_ceil(16);
    let mut u = [0u64; 64];
    u[ts::OUT as usize] = va(out_at);
    u[ts::RECT as usize] = (x0 as u64 | (y0 as u64) << 16) | (x1 as u64 | (y1 as u64) << 16) << 32;
    u[ts::GRID as usize] = blocks as u64 | ((1. / blocks as f32).to_bits() as u64) << 32;
    u[ts::SCREEN as usize] = w as u64;
    u[ts::COLS as usize] = va(cols_at);
    u[ts::GLYPHS as usize] = va(recs_at);
    u[ts::SCALE as usize] = tpp.to_bits() as u64 | (gain.to_bits() as u64) << 32;
    u[ts::COLOUR as usize] = colour;
    u[ts::PAGE as usize] = valhall::tex_handle(0, 0, 0, 1);
    let nu = ts::RESERVED as usize + k.consts.len();
    u[ts::RESERVED as usize..nu].copy_from_slice(&k.consts);
    for g in 0..(y1 - y0) as u32 * blocks * 16 {
        valhall::sim::run_srt(&k.words, &u[..nu], [g, 0], &mut mem, srt);
    }
    let texel = |x: i64, y: i64| [page[y as usize * table::PAGE_W + x as usize], 0, 0, 65535];
    let (mut wrong, mut far, mut outside, mut inked) = (0usize, 0u64, 0usize, 0usize);
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            let got = u64::from_le_bytes(mem.bytes[out_at + 8 * i..out_at + 8 * i + 8].try_into().unwrap());
            if !(x >= x0 && x < x1 && y >= y0 && y < y1) {
                outside += (got != dst[i]) as usize;
                continue;
            }
            let first = slot_of(x);
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            let mut v = 0f32;
            for r in &recs[first..first + 3] {
                let sx = ((fx - r[0]) * tpp + r[2]).max(r[2] + 0.5).min(r[2] + r[4] - 0.5);
                let sy = ((fy - r[1]) * tpp + r[3]).max(r[3] + 0.5).min(r[3] + r[5] - 0.5);
                let fix = |c: f32| (c as f64 * 256.).round_ties_even() as i64;
                v = v.max(tex::linear(fix(sx), fix(sy), (table::PAGE_W as i64, rows as i64), Wrap::Edge, texel)[0]);
            }
            let t = ((v - 0.5) * gain + 0.5).max(0.).min(1.);
            let c = ((t * t * (3. - t - t)) * 32768.) as u64;
            inked += (c != 0) as usize;
            // The kernel's lanes: R | G << 16 in its first word, B | α << 16 in its second, so the pixel's lanes in order.
            let ink = (0..4).fold(0u64, |a, l| a | ((colour >> (16 * l) & 0xFFFF) * c >> 15) << (16 * l));
            let want = under16(ink, dst[i]);
            if got != want {
                wrong += 1;
                far = (0..4).map(|l| (got >> (16 * l) & 0xFFFF).abs_diff(want >> (16 * l) & 0xFFFF)).fold(far, u64::max);
                if wrong <= 3 {
                    println!("letters at {x},{y}: the kernel G#{got:016X}, the reference G#{want:016X}");
                }
            }
        }
    }
    println!("letters: {wrong} of {} pixels of the run's rect differ (the most by {far} of 65535 in a lane), {inked} with ink, {outside} written outside it", (x1 - x0) * (y1 - y0));
    (wrong, far, outside)
}

/// The keys' kernel (gpu_keys.rs) in the emulator against the same pixels worked out here in the kernel's own order of arithmetic, and its keys and distances against crates/honeycomb's `nearest`, for a keyboard 320 pixels wide in the Pro's circle scaled to it, with Oxanium's table for the labels. `alt` and `shift` set the keyboard's face: with alt on, the chooser's blank keys and a page's symbols; with shift on, the mark.
/// True when something is wrong: a lane more than one step of 65535 from the reference, a pixel written outside the rect, a point inside a key (a sixteenth of a pixel or more by honeycomb) given to another key, or a hex's distance more than a sixteenth of a pixel from honeycomb's.
fn keys(alt: bool, shift: honeycomb::Shift, sym: usize) -> bool {
    use gpu_layout::{key as kw, kslot as ks, KEY_WORDS};
    use honeycomb::{Key, Keyboard};
    use valhall::tex::{self, Format, Plane, Sampler, Texture, Wrap};
    const KW: usize = 320;
    let mut kb = Keyboard::new(KW, (160., 370.2, 342.1));
    kb.alt = alt;
    kb.page = sym;
    kb.shift = shift;
    let kh = kb.bottom;
    let font = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/fonts/Oxanium-Regular+glyphs.ttf")).expect("the face");
    let (glyphs, page, rows) = table::build(swash::FontRef::from_index(&font, 0).expect("a face"));
    let k = gpu_keys::record();
    println!("the keys' kernel: {} words, peak {} registers", k.words.len(), k.peak);
    let q = |v: i64| v as f32 / 256.;
    // The fill the display makes (payloads/display/src/keys_fill.rs), with honeycomb's own greys as g2t codes, a few keys lit and every key tinted: what the kernel reads on a device.
    let metrics: Vec<keys_fill::Metric> = glyphs.iter().map(|g| keys_fill::Metric { ch: g.ch, at: [g.at.0 as u16, g.at.1 as u16, g.at.2 as u16, g.at.3 as u16], bearing: (g.bearing.0 as i16, g.bearing.1 as i16), advance: g.advance }).collect();
    let face = keys_fill::Face { em: table::EM as f32, span: table::SPAN as f32, glyphs: &metrics };
    let mut s = 0x2545_F491_4F6C_DD1Du64;
    kb.tint = Some(core::array::from_fn(|_| core::array::from_fn(|_| 12000 + (rng(&mut s) % 4384) as u16)));
    let lit = 1 << 3 | 1 << 17 | 1 << (48 + honeycomb::B_SPACE);
    let code = |v: u64| (65536. * (v as f64 / 16384.).tanh()) as u64;
    let mut recs_flat = vec![0u32; keys_fill::KEYS * KEY_WORDS as usize];
    let mut grecs_flat = vec![0f32; 8 << 8];
    let mut cols = vec![0u16; 5 * KW];
    let mut colt_flat = vec![0f32; 2 * KW];
    let nums = keys_fill::fill(&kb, KW, lit, true, &face, &code, keys_fill::Room { keys: &mut recs_flat, glyphs: &mut grecs_flat, cols: &mut cols, colt: &mut colt_flat }).expect("room for the labels' glyphs");
    let missing = nums.missing;
    let recs: Vec<[u32; KEY_WORDS as usize]> = recs_flat.chunks(KEY_WORDS as usize).map(|c| c.try_into().unwrap()).collect();
    let grecs: Vec<[f32; 8]> = grecs_flat.chunks(8).map(|c| c.try_into().unwrap()).collect();
    let colt: Vec<[f32; 2]> = colt_flat.chunks(2).map(|c| [c[0], c[1]]).collect();
    let slot_of = |r: usize, x: usize| cols[r * KW + x] as usize;
    let f2 = |v: u64| (f32::from_bits(v as u32), f32::from_bits((v >> 32) as u32));
    let ((px, ipx), (py, ipy), (cy0, a), (bar1, _)) = (f2(nums.pitch_x), f2(nums.pitch_y), f2(nums.top), f2(nums.foot));
    let mark = [f2(nums.mark).0, f2(nums.mark).1, f2(nums.mark_size).0];
    let mark_colour = nums.mark_colour;
    let key_of = |r: usize, c: usize| if r == 4 { Key::Bar(honeycomb::BAR_OF[c]) } else { Key::Hex(10 * r - r / 2 + c) };
    // The emulator's memory: the layer, the tables, the page.
    let n = KW * kh;
    let (out_at, cols_at, colt_at, keys_at, grecs_at, table_at, descs_at, plane_at) = (0usize, 8 * n, 8 * n + (1 << 14), 8 * n + (2 << 14), 8 * n + (3 << 14), 8 * n + (5 << 14), 8 * n + (5 << 14) + (1 << 10), 8 * n + (5 << 14) + (1 << 11));
    let page_at = 8 * n + (6 << 14);
    let mut mem = Memory { base: VA, bytes: vec![0; page_at + 2 * table::PAGE_W * rows] };
    let va = |at: usize| VA + at as u64;
    let put32 = |mem: &mut Memory, at: usize, v: &[u32]| {
        for (i, x) in v.iter().enumerate() {
            mem.bytes[at + 4 * i..at + 4 * i + 4].copy_from_slice(&x.to_le_bytes());
        }
    };
    for (i, t) in page.iter().enumerate() {
        mem.bytes[page_at + 2 * i..page_at + 2 * i + 2].copy_from_slice(&t.to_le_bytes());
    }
    put32(&mut mem, table_at, &tex::entry(va(descs_at), 2 * tex::DESC as u64));
    put32(&mut mem, descs_at, &Texture { format: Format::R16, width: table::PAGE_W as u32, height: rows as u32, plane: va(plane_at) }.words());
    put32(&mut mem, descs_at + tex::DESC, &Sampler { nearest: false, wrap: Wrap::Edge, normalized: false }.words());
    put32(&mut mem, plane_at, &Plane { format: Format::R16, width: table::PAGE_W as u32, height: rows as u32, row_bytes: 2 * table::PAGE_W as u32, texels: va(page_at) }.words());
    let srt = tex::srt(va(table_at), 1);
    for r in 0..5 {
        for x in 0..KW {
            let at = cols_at + 2 * (r * KW + x);
            mem.bytes[at..at + 2].copy_from_slice(&(slot_of(r, x) as u16).to_le_bytes());
        }
    }
    put32(&mut mem, colt_at, &colt.iter().flat_map(|c| c.map(f32::to_bits)).collect::<Vec<_>>());
    put32(&mut mem, keys_at, &recs.concat());
    put32(&mut mem, grecs_at, &grecs.iter().flat_map(|g| g.map(f32::to_bits)).collect::<Vec<_>>());
    // The layer before: a mark in every pixel, so one the kernel does not write shows.
    const UNWRITTEN: u64 = 0x1234_5678_9ABC_DEF0;
    for i in 0..n {
        mem.bytes[out_at + 8 * i..out_at + 8 * i + 8].copy_from_slice(&UNWRITTEN.to_le_bytes());
    }
    let (x0, y0, x1, y1) = (3usize, kb.top - 3, KW - 2, kh);
    let blocks = ((x1 - x0) as u32).div_ceil(16);
    let pair = |a: f32, b: f32| a.to_bits() as u64 | (b.to_bits() as u64) << 32;
    let mut u = [0u64; 64];
    u[ks::OUT as usize] = va(out_at);
    u[ks::RECT as usize] = (x0 as u64 | (y0 as u64) << 16) | (x1 as u64 | (y1 as u64) << 16) << 32;
    u[ks::GRID as usize] = blocks as u64 | ((1. / blocks as f32).to_bits() as u64) << 32;
    u[ks::SCREEN as usize] = KW as u64;
    u[ks::COLS as usize] = va(cols_at);
    u[ks::GLYPHS as usize] = va(grecs_at);
    u[ks::COLT as usize] = va(colt_at);
    u[ks::KEYS as usize] = va(keys_at);
    u[ks::PAGE as usize] = valhall::tex_handle(0, 0, 0, 1);
    u[ks::PITCH_X as usize] = pair(px, ipx);
    u[ks::PITCH_Y as usize] = pair(py, ipy);
    u[ks::TOP as usize] = pair(cy0, a);
    u[ks::FOOT as usize] = pair(bar1, 0.);
    u[ks::MARK as usize] = pair(mark[0], mark[1]);
    u[ks::MARK_SIZE as usize] = pair(mark[2], 0.);
    u[ks::MARK_COLOUR as usize] = mark_colour;
    let nu = ks::RESERVED as usize + k.consts.len();
    u[ks::RESERVED as usize..nu].copy_from_slice(&k.consts);
    for g in 0..(y1 - y0) as u32 * blocks * 16 {
        valhall::sim::run_srt(&k.words, &u[..nu], [g, 0], &mut mem, srt);
    }
    // COMPOSE_KEYS_RAW=<file>: the layer as the kernel left it, raw (8 bytes a pixel, 320 across), for a look at it on the host.
    if let Ok(f) = std::env::var("COMPOSE_KEYS_RAW") {
        std::fs::write(format!("{f}.{}", alt as u8), &mem.bytes[out_at..out_at + 8 * n]).expect("the raw layer");
    }
    // The reference, in the kernel's own order of arithmetic.
    let texel = |x: i64, y: i64| [page[y as usize * table::PAGE_W + x as usize], 0, 0, 65535];
    let share = |d: f32| {
        let t = (d + 0.5).max(0.).min(1.);
        t * t * (3. - t - t)
    };
    let q15 = |v: f32| (v * 32768.) as u64;
    let scale16 = |p: u64, c: u64| (0..4).fold(0u64, |acc, l| acc | ((p >> (16 * l) & 0xFFFF) * c >> 15) << (16 * l));
    let rec64 = |k: usize, n: i16| recs[k][n as usize] as u64 | (recs[k][n as usize + 1] as u64) << 32;
    let recf = |k: usize, n: i16| f32::from_bits(recs[k][n as usize]);
    let (mut wrong, mut far, mut outside, mut keyed_px, mut inked) = (0usize, 0u64, 0usize, 0usize, 0usize);
    let (mut other_key, mut hex_far, mut bar_far) = (0usize, 0f32, 0f32);
    for y in 0..kh {
        for x in 0..KW {
            let i = y * KW + x;
            let got = u64::from_le_bytes(mem.bytes[out_at + 8 * i..out_at + 8 * i + 8].try_into().unwrap());
            if !(x >= x0 && x < x1 && y >= y0 && y < y1) {
                outside += (got != UNWRITTEN) as usize;
                continue;
            }
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            let [sag, top] = colt[x];
            let uy = fy - sag;
            let rf = ((uy - cy0) * ipy).floor();
            let half_px = px * 0.5;
            let near = |r: f32| {
                let ru = r as usize;
                let odd = (ru & 1) as f32;
                let ox = odd * half_px;
                let c = ((fx - ox) * ipx).floor().max(0.).min(9. - odd);
                (ru, c as usize, fx - (ox + half_px + c * px), uy - (cy0 + r * py))
            };
            let p = near(rf.max(0.).min(4.));
            let qq = near((rf + 1.).max(0.).min(4.));
            let (ru, c, dx, dy) = if qq.2 * qq.2 + qq.3 * qq.3 < p.2 * p.2 + p.3 * p.3 { qq } else { p };
            let kk = 10 * ru - ru / 2 + c;
            let bar = ru == 4;
            let (sl, sr) = (fx - recf(kk, kw::LEFT), recf(kk, kw::RIGHT) - fx);
            let side = sl.min(sr);
            let cap = a - (dx.abs() * 0.5 + (if bar { -dy } else { dy.abs() }) * 0.866_025_4);
            let foot = if bar { bar1 - uy } else { 1e9 };
            let d = side.min(cap).min(foot);
            let left = sl < sr;
            let down = if bar { foot < cap } else { dy >= 0. };
            let line = if side < cap.min(foot) { if left { 1 } else { 2 } } else if down { if left { 2 } else { 3 } } else if dx < 0. { 0 } else { 1 };
            let lit = under16(scale16(rec64(kk, kw::LINES + 2 * line), q15(1. - share(d - 1.))), rec64(kk, kw::FACE));
            let keyed = scale16(lit, q15(share(d)));
            let surround = scale16(0xFFFF << 48, q15(share(fy - top)));
            let first = slot_of(ru, x);
            let (tpp, gain) = (recf(kk, kw::TPP), recf(kk, kw::GAIN));
            let mut v = 0f32;
            for r in &grecs[first..first + 3] {
                let sx = ((fx - r[0]) * tpp + r[2]).max(r[2] + 0.5).min(r[2] + r[4] - 0.5);
                let sy = ((fy - r[1]) * tpp + r[3]).max(r[3] + 0.5).min(r[3] + r[5] - 0.5);
                let fix = |c: f32| (c as f64 * 256.).round_ties_even() as i64;
                v = v.max(tex::linear(fix(sx), fix(sy), (table::PAGE_W as i64, rows as i64), Wrap::Edge, texel)[0]);
            }
            let t = ((v - 0.5) * gain + 0.5).max(0.).min(1.);
            let lc = q15(t * t * (3. - t - t));
            let ink = scale16(rec64(kk, kw::LABEL), lc);
            let half_h = mark[2] * 0.5;
            let md = (mark[1] + half_h - fy).min(((fy - (mark[1] - half_h)) * (37. / 64.) - (fx - mark[0]).abs()) * 0.866_025_4);
            let mk = scale16(mark_colour, q15(share(md)));
            let want = under16(mk, under16(ink, under16(keyed, surround)));
            keyed_px += (q15(share(d)) != 0) as usize;
            inked += (ink != 0 || mk != 0) as usize;
            if got != want {
                wrong += 1;
                far = (0..4).map(|l| (got >> (16 * l) & 0xFFFF).abs_diff(want >> (16 * l) & 0xFFFF)).fold(far, u64::max);
                if wrong <= 3 {
                    println!("keys at {x},{y}: the kernel G#{got:016X}, the reference G#{want:016X}");
                }
            }
            // honeycomb's own key and distance for the point.
            let (hk, hd) = kb.nearest(((x as i64) << 8) + 128, ((y as i64) << 8) + 128);
            if hk != key_of(ru, c) {
                other_key += (hd >= 16) as usize;
            } else if bar {
                bar_far = bar_far.max((d - q(hd)).abs());
            } else {
                hex_far = hex_far.max((d - q(hd)).abs());
            }
        }
    }
    println!("keys (alt {alt}, page {sym}, shift {shift:?}): {wrong} of {} pixels of the rect differ (the most by {far} of 65535 in a lane), {keyed_px} on a key, {inked} lettered or marked, {outside} written outside it, {missing} labels with a character the face has not", (x1 - x0) * (y1 - y0));
    println!("keys against honeycomb's nearest: {other_key} points a sixteenth of a pixel or more inside a key given to another; a hex's distance at most {hex_far:.4} px from honeycomb's, a bar key's {bar_far:.4} (its foot is measured down its column here, across the circle there)");
    far > 1 || outside != 0 || other_key != 0 || hex_far > 1. / 16. || missing != 0
}

/// The deck's kernel (gpu_deck.rs, step 6) in the emulator against the same frame worked out on the CPU (main.rs `publish_band`'s order): the front layer, the text layer on its rows (an open circle's text, or the deck's overlay on its two bands) in front of the pucks' circles (docs/PUCK-LAYERS.md, by `Item`'s integer reference), the canvas, the wallpaper under all, the present; with the text, the wallpaper and the circles each on and off, both edges' curves. → (words that differ, the most by in 8-bit codes, words written outside the owed rect).
fn deck(pres: &Pres, nearest: bool) -> (usize, u32, usize) {
    use gpu_layout::dslot as ds;
    // The three kernels: without the circles (D), with them (DI, gpu.rs `deck` runs it where a circle reaches the job's rect), and with their fills (DF, where one of those circles has a fill).
    let kernels = [gpu_deck::record(false, false), gpu_deck::record(true, false), gpu_deck::record(true, true)];
    for (name, k) in ["D", "DI", "DF"].iter().zip(&kernels) {
        println!("the deck's kernel {name}: {} words, peak {} registers", k.words.len(), k.peak);
    }
    let n = W * H;
    let (front_at, blue_at, canvas_at, text_at, wall_at, phase_at, ring_at) = (0usize, 1 << 20, 2 << 20, 3 << 20, 4 << 20, 5 << 20, 6 << 20);
    let (plight_at, pcode_at) = (8 << 20, (8 << 20) + (256 << 10));
    // The docked input windows' layer (gpu_layout.rs `dslot::INPUT`) and its rows.
    let input_at = 9usize << 20;
    let (iy0, iy1) = (20usize, H);
    let mut mem = Memory { base: VA, bytes: vec![0; 12 << 20] };
    pres.put(&mut mem, plight_at, pcode_at, (8 << 20) + (384 << 10));
    let mut s = 0xD1B5_4A32_D192_ED03u64;
    // The front as compose-check's step 2 frame makes it.
    let front: Vec<u64> = (0..n)
        .map(|_| {
            let r = rng(&mut s);
            match r >> 61 {
                0 | 1 | 2 => PASS,
                3 => (r & 0x3FFF) | (r >> 14 & 0x3FFF) << 16 | (r >> 28 & 0x3FFF) << 32 | (r >> 50 & 1) << 48,
                _ => {
                    let t = (r >> 40) % 16385;
                    let most = ((16384 - t) * 65535 >> 14) + 1;
                    (0..3).fold(t << 49, |a, c| a | (rng(&mut s) % most) << (16 * c))
                }
            }
        })
        .collect();
    // A premultiplied pixel: α, each channel at most α; a quarter of them empty, a quarter opaque.
    let mut pm = |s: &mut u64| -> u64 {
        let r = rng(s);
        let a = match r >> 62 {
            0 => 0,
            1 => 0xFFFF,
            _ => r >> 46 & 0xFFFF,
        };
        (0..3).fold(a << 48, |acc, c| acc | (rng(s) % (a + 1)) << (16 * c))
    };
    let canvas: Vec<u64> = (0..n).map(|_| pm(&mut s)).collect();
    let text: Vec<u64> = (0..n).map(|_| pm(&mut s)).collect();
    let wall: Vec<u64> = (0..n).map(|_| pm(&mut s) | 0xFFFF << 48).collect();
    let ring: Vec<u64> = (0..n).map(|_| pm(&mut s)).collect();
    let input: Vec<u64> = (0..n).map(|_| pm(&mut s)).collect();
    // The ring's rows and the scroll's place in it.
    let (ry0, ry1, ro) = (8usize, 30usize, 7usize);
    let put = |mem: &mut Memory, at: usize, v: &[u64]| {
        for (i, w) in v.iter().enumerate() {
            mem.bytes[at + 8 * i..at + 8 * i + 8].copy_from_slice(&w.to_le_bytes());
        }
    };
    put(&mut mem, front_at, &front);
    put(&mut mem, canvas_at, &canvas);
    put(&mut mem, text_at, &text);
    put(&mut mem, wall_at, &wall);
    put(&mut mem, ring_at, &ring);
    put(&mut mem, input_at, &input);
    // The pucks' circles (docs/PUCK-LAYERS.md): squares of premultiplied G2t16 (a few with a darkness past their α, as a careless puck might write), the plane opaque under them, smallest first as the display orders them:
    // one to one, partly off the glass's left edge, resampled at a turn and a scale (its rim's neighbours past the square's side), two overlapping (the smaller in front), one of side 2 (no interior), one even and one odd.
    let (items_at, pucks_at) = (7usize << 20, (7usize << 20) + (256 << 10));
    let mut squares: Vec<u64> = Vec::new();
    let mut items: Vec<Item> = Vec::new();
    let mut add = |x0: i64, y0: i64, d: i64, sub: (i64, i64, i64), side: i64, turn: Option<f64>, fill: Option<ferros_puck::fill::WeekSpiral>, own: bool, s: &mut u64| {
        // Each square starts at a multiple of 64 bytes, as a puck's does in its slot, its rows `ferros_puck::row` apart, the pixels past its side random too: nothing reads them.
        squares.resize(squares.len().div_ceil(8) * 8, 0);
        let square = squares.len();
        for _ in 0..ferros_puck::row(side as u64) as i64 * side {
            let r = rng(s);
            let a = if r >> 62 == 0 { 0xFFFF } else { r >> 46 & 0xFFFF };
            // One of the display's own is premultiplied as the canvas is: no channel past its α.
            let g = (0..3).fold(a << 48, |acc, c| acc | (if !own && rng(s) % 61 == 0 { rng(s) & 0xFFFF } else { rng(s) % (a + 1) }) << (16 * c));
            squares.push(g);
        }
        let plane = (0..3).fold(0xFFFFu64 << 48, |acc, c| acc | (rng(s) & 0xFFFF) << (16 * c));
        // One of the display's own: no plane under it (its art is whole where its circle shows; here part clear, so what lies behind is checked thru it), its pixel 0 named from the arrow table's base.
        let own = own.then(|| ((pucks_at - items_at) / 8 + square) as u32);
        // One in three shows in part, as a circle does in a flight to or from an open page: any Q15 from none to whole.
        let whole = if rng(s) % 3 == 0 { (rng(s) % ((1 << 15) + 1)) as u32 } else { 1 << 15 };
        items.push(Item { x0, y0, d, sub, square, side, turn, plane: if own.is_some() { 0 } else { plane }, fill, own, whole });
    };
    let whole = (0, 0, 0);
    add(70, 30, 2, whole, 2, None, None, false, &mut s);
    add(62, 12, 9, whole, 9, None, None, false, &mut s);
    add(-6, 20, 15, whole, 15, None, None, false, &mut s);
    // A puck's circle placed finer than a pixel and a little larger than its square was drawn for: its centre 200 and 13 256ths of a pixel off, its radius 70 over.
    add(60, 8, 14, (200, 13, 70), 14, None, None, false, &mut s);
    add(8, 3, 21, whole, 21, None, None, false, &mut s);
    // Shown at 30 from a square of 26 turned about 0.2 radians.
    add(32, 4, 30, whole, 26, Some(0.2), None, false, &mut s);
    // Two of the display's own buffers (gpu_layout.rs `item::OWN`; sized.rs): at its own size at 24, and shown at 28 and a part of a pixel off from a buffer of 22 turned about 0.4 radians.
    add(12, 10, 24, whole, 24, None, None, true, &mut s);
    add(40, 6, 28, (37, 91, -55), 22, Some(0.4), None, true, &mut s);
    // The circles with a fill under their squares (ferros_puck::fill), after the plain ones (they are the largest): at its square's own size, and shown at about 34 and a part of a pixel off from a square of 30 turned about 0.3 radians. Only the kernel with fills runs them. `plain`: how many circles come before them.
    let plain = 8;
    {
        let spiral = |r: f32, turn: f32, ray: f32| ferros_puck::fill::WeekSpiral { hole: r * 0.25, rim: r * 0.84, edge: r, turn, per_thick: 4. / (r * 0.59), ray: (ray.cos(), ray.sin()), width: 1., line: [0x5A00, 0x6200, 0x7000, 0x3FFF], ground: [[9000., 10000., 12000.], [-2200., -2500., -3000.], [50., 60., 70.]] };
        add(55, 1, 38, whole, 38, None, Some(spiral(19., 0.371, 0.6123)), false, &mut s);
        add(18, 5, 34, (101, 222, 40), 30, Some(0.3), Some(spiral(15., 0.842, 2.2)), false, &mut s);
    }
    for (n, it) in items.iter().enumerate() {
        for (k, w) in it.words().iter().enumerate() {
            let at = items_at + 4 * (n * gpu_layout::ITEM_WORDS as usize + k);
            mem.bytes[at..at + 4].copy_from_slice(&w.to_le_bytes());
        }
        if let Some(f) = &it.fill {
            for (k, w) in gpu_fill::words(f, it.side as u32, it.shown()).iter().enumerate() {
                let at = items_at + 4 * (gpu_layout::FILLS_WORD as usize + n * gpu_layout::FILL_WORDS as usize + k);
                mem.bytes[at..at + 4].copy_from_slice(&w.to_le_bytes());
            }
        }
    }
    put(&mut mem, pucks_at, &squares);
    // The glows (gpu_layout.rs `glow`, gpu_deck.rs `glow`), under every circle, in every run with circles: one about the first circles reaching a quarter radius, one with a multiply and a centre on a half pixel reaching half a radius, one whose circle is off the glass's right edge, and one with no light and a multiply alone.
    // (centre and radius in half pixels, reach divisor, peak of 1, multiply Q16.) Each as a circle the GPU composes lies: a centre on a whole pixel with an even side, on a half with an odd one, so no pixel's centre is exactly on the edge (odd² + odd² is 2 more than a multiple of 8, never an even side's square; even² + even² is never an odd side's), where the kernel's root, within an ulp, could fall either side.
    let glows: Vec<[u32; gpu_layout::GLOW_WORDS as usize]> = [(60i32, 36i32, 20u32, 4u32, 0.8f32, 0u32), (131, 41, 27, 2, 0.5, 30000), (2 * W as i32 + 6, 30, 24, 1, 1., 65535), (90, 20, 14, 2, 0., 50000)]
        .iter()
        .map(|&(cx2, cy2, d, frac, peak, dark)| {
            use gpu_layout::glow as e;
            let colour = pm(&mut s) | 0xFFFF << 48;
            // glow_log's q_max = r² (2 frac + 1) / frac², four octaves above q0, in pixels squared; times 4 in half pixels.
            let q_max4 = (d * d * (2 * frac + 1)) as f32 / (frac * frac) as f32;
            let mut w = [0u32; gpu_layout::GLOW_WORDS as usize];
            w[e::CX2 as usize] = (cx2 as f32).to_bits();
            w[e::CY2 as usize] = (cy2 as f32).to_bits();
            w[e::RAD as usize] = (d as f32).to_bits();
            w[e::REACH as usize] = q_max4.to_bits();
            w[e::L0 as usize] = (q_max4 / 16.).log2().to_bits();
            w[e::PER_SPAN as usize] = 0.25f32.to_bits();
            w[e::PEAK as usize] = (peak * 32768.).to_bits();
            w[e::DARK as usize] = (dark as f32).to_bits();
            w[e::COLOUR_LO as usize] = colour as u32;
            w[e::COLOUR_HI as usize] = (colour >> 32) as u32;
            // Its box on the glass, as sized.rs `glow` gives it: the reach about the centre, a pixel over.
            let out = ((d * d) as f32 + q_max4).sqrt() * 0.5 + 1.;
            let (bx, by) = (((cx2 as f32) * 0.5 - out).floor() as i32, ((cy2 as f32) * 0.5 - out).floor() as i32);
            w[e::X0 as usize] = bx as u32;
            w[e::Y0 as usize] = by as u32;
            w[e::SIDE as usize] = (2. * out).ceil() as u32 + 1;
            w
        })
        .collect();
    for (g, w) in glows.iter().flatten().enumerate() {
        let at = items_at + 4 * (gpu_layout::GLOWS_WORD as usize + g);
        mem.bytes[at..at + 4].copy_from_slice(&w.to_le_bytes());
    }
    let (mut glow_px, mut edge_off) = (0usize, 0usize);
    // The tile lists' place, and the longest list a run made.
    let tiles_at = 10usize << 20;
    let mut tile_most = 0u32;
    // The textures the kernel samples a resampled square thru, as gpu.rs `deck` writes them: the table's one entry, the sampler, a texture and a plane an item.
    let srt = {
        use valhall::tex;
        let off = |at: usize| items_at + at - gpu_layout::ITEMS_AT;
        let mut put32 = |at: usize, w: &[u32]| {
            for (k, w) in w.iter().enumerate() {
                mem.bytes[at + 4 * k..at + 4 * k + 4].copy_from_slice(&w.to_le_bytes());
            }
        };
        put32(off(gpu_layout::TEX_TABLE_AT), &tex::entry(VA + off(gpu_layout::TEX_DESCS_AT) as u64, (tex::DESC * (gpu_layout::TEX_FIRST + gpu_layout::ITEMS_MAX) as usize) as u64));
        put32(off(gpu_layout::TEX_DESCS_AT), &tex::Sampler { nearest, wrap: tex::Wrap::Edge, normalized: false }.words());
        for (n, it) in items.iter().enumerate() {
            let side = it.side as u32;
            let plane = off(gpu_layout::TEX_PLANES_AT) + tex::DESC * n;
            put32(plane, &tex::Plane { format: tex::Format::Rgba16, width: side, height: side, row_bytes: ferros_puck::row(side as u64) as u32 * 8, texels: VA + (pucks_at + 8 * it.square) as u64 }.words());
            put32(off(gpu_layout::TEX_DESCS_AT) + tex::DESC * (gpu_layout::TEX_FIRST as usize + n), &tex::Texture { format: tex::Format::Rgba16, width: side, height: side, plane: VA + plane as u64 }.words());
        }
        tex::srt(VA + off(gpu_layout::TEX_TABLE_AT) as u64, 1)
    };
    for y in 0..16 {
        mem.bytes[blue_at + 16 * y..blue_at + 16 * y + 16].copy_from_slice(&BLUE_T[y]);
    }
    let (x0, y0, x1, y1) = (5usize, 2usize, 93usize, 37usize);
    let (mut wrong, mut far, mut outside, mut flip_px) = (0usize, 0u32, 0usize, 0usize);
    // The scene alone (the capture's job): the pixels checked and the most a lane was off, of 65535.
    let (mut cap_px, mut cap_lane) = (0usize, 0u64);
    // Each run without circles by all three kernels (DI and DF with an empty table must be D), each with the plain circles by DI and DF (DF with no fill in the table must be DI), each with the filled circles as well by DF.
    // The text layer's rows (`TEXTB`), two bands: every row (an open circle's text), or the deck's overlay's (the top rows and the bottom rows, the rows between reading nothing of the layer, its pixels there never seen), or one band alone, or none.
    let whole = [(0usize, H), (0, 0)];
    let edges = [(0usize, 9), (27, H)];
    let all = items.len();
    let runs = [(0u64, 0usize, 0b111u32, 0usize, true, whole), (1, 1, 0b111, 0, true, whole), (2, 2, 0b110, 0, true, whole), (3, 3, 0b111, 0, true, whole), (4, 0, 0b111, 0, true, whole), (7, 1, 0b111, 0, true, whole), (0, 0, 0b111, plain, true, whole), (2, 1, 0b111, plain, false, whole), (7, 2, 0b111, plain, true, whole), (3, 3, 0b011, 3, false, whole), (1, 0, 0b111, 0, true, edges), (3, 1, 0b111, plain, true, edges), (11, 0, 0b111, 0, true, whole), (15, 1, 0b111, plain, true, whole), (9, 2, 0b111, 3, false, edges), (10, 3, 0b111, all, true, whole), (7, 3, 0b111, plain, false, [(0, 0), (11, 23)]), (1, 2, 0b111, plain, true, [(0, 0), (0, 0)]), (0, 0, 0b111, all, true, whole), (2, 1, 0b111, all, false, whole), (7, 2, 0b111, all, true, whole), (3, 3, 0b111, all, false, edges), (16 | 7, 0, 0b111, all, true, whole), (16 | 11, 1, 0b111, plain, false, edges), (16, 2, 0b111, 0, true, whole)];
    for (layers, phase, cm, nit, smooth, tb, k) in runs.iter().flat_map(|&(l, p, c, n, sm, tb)| kernels.iter().enumerate().filter(move |&(ki, _)| n == 0 || (ki >= 1 && n <= plain) || ki == 2).map(move |(_, k)| (l, p, c, n, sm, tb, k))) {
        // With circles, once whole and once as a flip of the largest in the table (`dslot::ONLY`): that circle alone written.
        // And each of those with no circle lifted and with one lifted (`dslot::ONLY_D`'s second word: composed in front of the text layer, in no tile's list): the second smallest of the table, or its one circle.
        let lifted = (nit.max(1) - 1).min(1);
        // And, with none lifted, with the table's first entry or its first two as a page's orbs (`dslot::FRONTN`): in front of the ring on the ring's rows and nowhere else, whole and as a flip.
        let fores = (nit.max(1)).min(2);
        for (only, lift, fore) in if nit > 0 { vec![(None, None, 0), (Some(nit - 1), None, 0), (None, Some(lifted), 0), (Some(nit - 1), Some(lifted), 0), (None, None, 1), (None, None, fores), (Some(nit - 1), None, fores)] } else { vec![(None, None, 0usize)] } {
        let marker = 0x5A5A_5A5Au32;
        // The scene alone (`dslot::LAYERS` bit 4, the capture's job): a canvas pixel of eight bytes a pixel at `PHASE`, so twice the words are marked and read.
        let cap = layers & 16 != 0;
        for i in 0..2 * n {
            mem.bytes[phase_at + 4 * i..phase_at + 4 * i + 4].copy_from_slice(&marker.to_le_bytes());
        }
        let blocks = ((x1 - x0) as u32).div_ceil(16);
        let on = |b: u32| if cm >> b & 1 == 1 { 0xFFu64 } else { 0 };
        let mut u = [0u64; 64];
        u[ds::PHASE as usize] = VA + phase_at as u64;
        u[ds::FRONT as usize] = VA + front_at as u64;
        u[ds::BLUE as usize] = VA + blue_at as u64;
        u[ds::RECT as usize] = (x0 as u64 | (y0 as u64) << 16) | (x1 as u64 | (y1 as u64) << 16) << 32;
        u[ds::GRID as usize] = blocks as u64 | ((1. / blocks as f32).to_bits() as u64) << 32;
        u[ds::SCREEN as usize] = W as u64 | (TURN[phase] as u64 | on(0) << 8 | on(1) << 16 | on(2) << 24) << 32;
        u[ds::CANVAS as usize] = VA + canvas_at as u64;
        u[ds::TEXT as usize] = VA + text_at as u64;
        u[ds::WALL as usize] = VA + wall_at as u64;
        u[ds::LAYERS as usize] = layers | (H as u64) << 32;
        // The canvas as a ring at an offset (6.15) in the runs with the ring: (37, 11).
        let (cox, coy) = if layers & 4 != 0 { (37usize, 11usize) } else { (0, 0) };
        u[ds::CANVAS_OFF as usize] = cox as u64 | (coy as u64) << 32;
        u[ds::RING as usize] = VA + ring_at as u64;
        u[ds::RINGB as usize] = (ry0 as u64 | (ry1 as u64) << 16) | (ro as u64) << 32;
        u[ds::ITEMS as usize] = VA + items_at as u64;
        u[ds::ITEMN as usize] = nit as u64 | (smooth as u64) << 32;
        u[ds::PUCKS as usize] = VA + pucks_at as u64;
        u[ds::TEXTB as usize] = (tb[0].0 as u64 | (tb[0].1 as u64) << 16) | (tb[1].0 as u64 | (tb[1].1 as u64) << 16) << 32;
        u[ds::INPUT as usize] = VA + input_at as u64;
        u[ds::INPUTB as usize] = iy0 as u64 | (iy1 as u64) << 16;
        // The glows with the circles, and the tile lists for this run's circles and glows over the owed rect, as gpu.rs `deck` makes them before a job.
        let ng = if nit > 0 { glows.len() } else { 0 };
        let (mut t_words, mut t_tw, mut t_log2) = (Vec::new(), 0usize, 0u32);
        {
            // Tiles of 32 pixels in the runs with the wallpaper off, 64 in the others, so both sides are run thru the kernel.
            let log2 = if layers & 2 == 0 { gpu_layout::TILE_LOG2_LEAST } else { gpu_layout::TILE_LOG2 };
            let (tw, th) = gpu_layout::tiles(W, H, log2);
            let words: Vec<u32> = (0..nit).flat_map(|n| items[n].words()).collect();
            let mut tiles = vec![0u32; 2 * tw * th];
            let mut lists = vec![0u16; tw * th * 2 * gpu_layout::ITEMS_MAX as usize];
            gpu_layout::tile_lists(W, log2, (x0 as i32, y0 as i32, x1 as i32, y1 as i32), &words, &glows[..ng], lift.map(|l| l as u16), &mut tiles, &mut lists);
            for (i, w) in tiles.iter().enumerate() {
                mem.bytes[tiles_at + 4 * i..tiles_at + 4 * i + 4].copy_from_slice(&w.to_le_bytes());
            }
            let lists_at = tiles_at + 8 * tw * th;
            for (i, w) in lists.iter().enumerate() {
                mem.bytes[lists_at + 2 * i..lists_at + 2 * i + 2].copy_from_slice(&w.to_le_bytes());
            }
            u[ds::TILES as usize] = VA + tiles_at as u64;
            u[ds::TILE_LISTS as usize] = VA + lists_at as u64;
            u[ds::TILES_W as usize] = tw as u64 | (log2 as u64) << 32;
            tile_most = tile_most.max(tiles.chunks(2).map(|t| (t[1] & 0xFFFF) + (t[1] >> 16)).max().unwrap());
            (t_words, t_tw, t_log2) = (tiles, tw, log2);
        }
        if let Some(it) = only.map(|n| &items[n]) {
            // As puck.rs `arrow_square`: the circle's box a pixel wider all round, so the circle in it holds the circle the table places.
            let (bx, by, bd) = it.boxed();
            u[ds::ONLY as usize] = (bx - 1) as u32 as u64 | ((by - 1) as u32 as u64) << 32;
            u[ds::ONLY_D as usize] = (bd + 2) as u64;
        }
        if let Some(l) = lift {
            u[ds::ONLY_D as usize] |= (l as u64 + 1) << 32;
        }
        u[ds::FRONTN as usize] = fore as u64 | (ry0 as u64 | (ry1 as u64) << 16) << 32;
        u[ds::PLIGHT as usize] = VA + plight_at as u64;
        u[ds::PCODE as usize] = VA + pcode_at as u64;
        let ns = gpu_layout::SET_SLOTS as usize;
        u[ds::SET as usize..ds::SET as usize + ns].copy_from_slice(&pres.words(0));
        let nu = ds::RESERVED as usize + k.consts.len();
        u[ds::RESERVED as usize..nu].copy_from_slice(&k.consts);
        for g in 0..(y1 - y0) as u32 * blocks * 16 {
            let steps = valhall::sim::run_srt(&k.words, &u[..nu], [g, 0], &mut mem, srt);
            // Measuring (`STEPS`): a whole job's pixels inside the rect, by their tile's list.
            let (gx, gy) = (x0 + (g % (blocks * 16)) as usize, y0 + (g / (blocks * 16)) as usize);
            if only.is_none() && gx < x1 {
                let t = t_words[2 * ((gy >> t_log2) * t_tw + (gx >> t_log2)) + 1];
                let key = (k.words.len(), layers, t & 0xFFFF, t >> 16);
                let mut v = STEPS.lock().unwrap();
                match v.iter_mut().find(|e| e.0 == key) {
                    Some(e) => e.1 = (e.1 .0 + 1, e.1 .1 + steps),
                    None => v.push((key, (1, steps))),
                }
            }
        }
        for y in 0..H {
            for x in 0..W {
                let i = y * W + x;
                let got = u32::from_le_bytes(mem.bytes[phase_at + 4 * i..phase_at + 4 * i + 4].try_into().unwrap());
                let got64 = u64::from_le_bytes(mem.bytes[phase_at + 8 * i..phase_at + 8 * i + 8].try_into().unwrap());
                let in_only = only.map_or(true, |n| {
                    let it = &items[n];
                    let (bx, by, bd) = it.boxed();
                    let (ii, jj, od) = (x as i64 - (bx - 1), y as i64 - (by - 1), bd + 2);
                    let (xx, yy) = (2 * ii + 1 - od, 2 * jj + 1 - od);
                    ii >= 0 && ii < od && jj >= 0 && jj < od && xx * xx + yy * yy < od * od
                });
                flip_px += (only.is_some() && in_only && x >= x0 && x < x1 && y >= y0 && y < y1) as usize;
                if !(x >= x0 && x < x1 && y >= y0 && y < y1) || !in_only {
                    outside += if cap { got64 != (marker as u64 | (marker as u64) << 32) } else { got != marker } as usize;
                    continue;
                }
                // Front to back from an empty accumulator, each layer only while it is not opaque (the kernel's order and its early stops), nothing where the front covers the pixel whole.
                let mut p = 0u64;
                let open = |p: u64| p >> 48 < 0xFFFF;
                if front[i] >> 49 != 0 || cap {
                    if layers & 8 != 0 && y >= iy0 && y < iy1 {
                        p = input[i];
                    }
                    // The circle of one item under the accumulator, as the kernel's `item`.
                    let put = |p: u64, it: &Item| match it.coverage(x as i64, y as i64, smooth) {
                        Some(c) => {
                            let g = it.sample(&squares[it.square..], x as i64, y as i64, nearest);
                            // The display's own buffer is the canvas's pixel already; a puck's square is darkness, turned to light.
                            let lit = if it.own.is_some() { g } else { g2t_light(g) };
                            under16(p, scale16(under16(lit, it.ground(x as i64, y as i64)), c))
                        }
                        None => p,
                    };
                    // The lifted circle, in front of the text.
                    if let Some(l) = lift {
                        if open(p) {
                            p = put(p, &items[l]);
                        }
                    }
                    if layers & 1 != 0 && tb.iter().any(|&(a, b)| y >= a && y < b) && open(p) {
                        p = under16(p, text[i]);
                    }
                    // A page's orbs, on the rows `FRONTN` names: in front of the ring where there is one, and of the circles and the canvas in the runs without it (a page drawn into the canvas while its circle moves).
                    if y >= ry0 && y < ry1 {
                        for it in &items[..fore] {
                            if !open(p) {
                                break;
                            }
                            p = put(p, it);
                        }
                    }
                    if layers & 4 != 0 && y >= ry0 && y < ry1 && open(p) {
                        let row = ry0 + (y - ry0 + ro) % (ry1 - ry0);
                        p = under16(p, ring[row * W + x]);
                    }
                    for (n, it) in items[..nit].iter().enumerate() {
                        if !open(p) {
                            break;
                        }
                        if lift != Some(n) && n >= fore {
                            p = put(p, it);
                        }
                    }
                    for w in &glows[..ng] {
                        use gpu_layout::glow as e;
                        if !open(p) {
                            break;
                        }
                        let (xx, yy) = (2 * x as i64 + 1 - f32::from_bits(w[e::CX2 as usize]) as i64, 2 * y as i64 + 1 - f32::from_bits(w[e::CY2 as usize]) as i64);
                        // The kernel's own f32 steps; the test of the edge itself in whole numbers beside it (`edge_off`): the two must agree on every pixel.
                        let f = |k: u32| f32::from_bits(w[k as usize]);
                        let (xf, yf) = (xx as f32, yy as f32);
                        let dist = xf.mul_add(xf, yf * yf).sqrt();
                        let q4 = (dist - f(e::RAD)) * (dist + f(e::RAD));
                        let r2 = f(e::RAD) as i64;
                        edge_off += ((q4 > 0.) != (xx * xx + yy * yy > r2 * r2)) as usize;
                        if !(q4 > 0. && q4 < f(e::REACH)) {
                            continue;
                        }
                        glow_px += 1;
                        let k = 1. - ((q4.log2() - f(e::L0)) * f(e::PER_SPAN)).max(0.).min(1.);
                        let colour = w[e::COLOUR_LO as usize] as u64 | (w[e::COLOUR_HI as usize] as u64) << 32;
                        p = under16(p, scale16(colour, (k * f(e::PEAK)) as u64));
                        p = under16(p, ((k * f(e::DARK)) as u64) << 48);
                    }
                    if open(p) {
                        p = under16(p, canvas[((y + coy) % H) * W + (x + cox) % W]);
                    }
                    if layers & 2 != 0 && open(p) {
                        p = under16(p, wall[i]);
                    }
                }
                // The scene alone: the pixel as it is, whatever is in front.
                // A lane may be one step of 65535 off (a fill's f32 sum, which the present's 8-bit codes hide in the other runs), no more.
                if cap {
                    let off = (0..4).map(|c| ((got64 >> (16 * c) & 0xFFFF) as i64 - (p >> (16 * c) & 0xFFFF) as i64).unsigned_abs()).max().unwrap();
                    cap_lane = cap_lane.max(off);
                    if off > 1 {
                        if wrong < 3 {
                            println!("deck, the scene alone, layers {layers} at {x},{y}: the kernel G#{got64:016X}, the reference G#{p:016X}");
                        }
                        far = far.max(2);
                        wrong += 1;
                    }
                    cap_px += 1;
                    continue;
                }
                let f = front[i];
                let t = f >> 49;
                let pass = t == 0x7FFF;
                let px = if pass { p & ((1 << 48) - 1) } else { (0..3).fold(f & 1 << 48, |a, c| a | (((f >> (16 * c)) & 0xFFFF) + (((p >> (16 * c)) & 0xFFFF) * t >> 14)) << (16 * c)) };
                let want = pres.word([px & 0xFFFF, px >> 16 & 0xFFFF, px >> 32 & 0xFFFF], px >> 48 & 1, false, false, x, y, phase, cm);
                if got != want {
                    let d = codes_apart(got, want);
                    far = far.max(d);
                    if wrong < 3 && d > 1 {
                        println!("deck, layers {layers} at {x},{y}: the kernel G#{got:08X}, the reference G#{want:08X}");
                    }
                    wrong += 1;
                }
            }
        }
        }
    }
    println!("deck, the tile lists: the longest A#{tile_most} entries");
    println!("deck, the glows: {glow_px} pixels of the references inside a glow, {edge_off} where the f32 edge is not the whole numbers' edge");
    assert!(edge_off == 0, "a glow's edge in f32 is not its circle's");
    println!("deck, the scene alone: {cap_px} pixels checked, a lane at most {cap_lane} of 65535 off");
    println!("deck: {wrong} words of the owed rects differ (the most by {far} 8-bit codes), {outside} written outside them or outside a flip's circle ({flip_px} pixels inside the flips' circles checked)");
    (wrong, far, outside)
}
