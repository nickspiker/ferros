//! The boot ring: the circle a start draws as it goes, a wedge a step, each as long as its share of the start's time.
//! The geometry and the pixels only, in whole numbers, with no panel and no clock of its own: the device's kernel (kernel/src/checklist.rs) and the page's (tools/web-kernel) draw the same ring with it, each putting the pixels on its own glass and timing its own steps.
#![no_std]

/// The centre disc's colour by why the device started, in the order of the kernel's `Reason`: cold, restart, jump from Android, reload, after a panic.
pub const REASON_RGB: [u32; 5] = [0x003C_0200, 0x003C_2C00, 0x0000_1A3C, 0x002C_003C, 0x009C_0000];

/// Quarter-wave sine, Q14, 257 entries over 0..=90 degrees.
const SIN_Q14: [i32; 257] = [0, 101, 201, 302, 402, 503, 603, 704, 804, 904, 1005, 1105, 1205, 1306, 1406, 1506, 1606, 1706, 1806, 1906, 2006, 2105, 2205, 2305, 2404, 2503, 2603, 2702, 2801, 2900, 2999, 3098, 3196, 3295, 3393, 3492, 3590, 3688, 3786, 3883, 3981, 4078, 4176, 4273, 4370, 4467, 4563, 4660, 4756, 4852, 4948, 5044, 5139, 5235, 5330, 5425, 5520, 5614, 5708, 5803, 5897, 5990, 6084, 6177, 6270, 6363, 6455, 6547, 6639, 6731, 6823, 6914, 7005, 7096, 7186, 7276, 7366, 7456, 7545, 7635, 7723, 7812, 7900, 7988, 8076, 8163, 8250, 8337, 8423, 8509, 8595, 8680, 8765, 8850, 8935, 9019, 9102, 9186, 9269, 9352, 9434, 9516, 9598, 9679, 9760, 9841, 9921, 10001, 10080, 10159, 10238, 10316, 10394, 10471, 10549, 10625, 10702, 10778, 10853, 10928, 11003, 11077, 11151, 11224, 11297, 11370, 11442, 11514, 11585, 11656, 11727, 11797, 11866, 11935, 12004, 12072, 12140, 12207, 12274, 12340, 12406, 12472, 12537, 12601, 12665, 12729, 12792, 12854, 12916, 12978, 13039, 13100, 13160, 13219, 13279, 13337, 13395, 13453, 13510, 13567, 13623, 13678, 13733, 13788, 13842, 13896, 13949, 14001, 14053, 14104, 14155, 14206, 14256, 14305, 14354, 14402, 14449, 14497, 14543, 14589, 14635, 14680, 14724, 14768, 14811, 14854, 14896, 14937, 14978, 15019, 15059, 15098, 15137, 15175, 15213, 15250, 15286, 15322, 15357, 15392, 15426, 15460, 15493, 15525, 15557, 15588, 15619, 15649, 15679, 15707, 15736, 15763, 15791, 15817, 15843, 15868, 15893, 15917, 15941, 15964, 15986, 16008, 16029, 16049, 16069, 16088, 16107, 16125, 16143, 16160, 16176, 16192, 16207, 16221, 16235, 16248, 16261, 16273, 16284, 16295, 16305, 16315, 16324, 16332, 16340, 16347, 16353, 16359, 16364, 16369, 16373, 16376, 16379, 16381, 16383, 16384, 16384];
/// Angles in 1/1024 turns for the table, 0 at 12 o'clock, clockwise.
const TURN: i32 = 1024;
fn sin_t(t: i32) -> i32 {
    let t = t.rem_euclid(TURN);
    match t / 256 {
        0 => SIN_Q14[t as usize],
        1 => SIN_Q14[(512 - t) as usize],
        2 => -SIN_Q14[(t - 512) as usize],
        _ => -SIN_Q14[(TURN - t) as usize],
    }
}
/// Fine angles: 1/2^18 turn (a quarter is 2^16), the table interpolated across its 256ths, so a wedge's angle follows its µs rather than whole milliseconds.
pub const FINE: i32 = 1 << 18;
pub const QUARTER: i32 = 1 << 16;
fn sin_f(a: i32) -> i32 {
    let (t, f) = (a >> 8, a & 255);
    let (s0, s1) = (sin_t(t), sin_t(t + 1));
    s0 + ((s1 - s0) * f >> 8)
}
/// The screen direction of fine angle `a`, Q14: x right, y down, 0 straight up.
fn dir(a: i32) -> (i32, i32) {
    (sin_f(a), -sin_f(a + QUARTER))
}

/// Integer square root (Newton), for the lanes' equal-area boundary.
fn isqrt(n: i32) -> i32 {
    let mut x = n;
    let mut y = (x + 1) / 2;
    while y < x {
        x = y;
        y = (x + n / x) / 2;
    }
    x
}

/// The ring's geometry, from the panel's width `w` as the attest circle's (ahau `mark_at`): centre x, centre y, and the radii — the reason disc, the inner lane, the outer lane — each lane's (from, to).
pub struct Ring {
    pub cx: i32,
    pub cy: i32,
    pub disc: i32,
    pub lanes: [(i32, i32); 2],
    /// The dark line along each wedge's start, so neighbouring steps read apart.
    pub seam: i32,
}
pub fn ring(w: i32) -> Ring {
    let r = w / 3;
    let top = w * 473 / 5376 + w / 64;
    // The lanes span r/2 to r, split where the areas match (r_mid² is the mean of r_in² and r_out²), with a gap of r/64 between them.
    let r_in = r / 2;
    let mid = isqrt((r_in * r_in + r * r) / 2);
    let gap = r >> 6;
    Ring { cx: w / 2, cy: top + r, disc: r_in - (r >> 4), lanes: [(r_in, mid - gap / 2), (mid + gap - gap / 2, r)], seam: r >> 8 }
}

/// The colour ramp's stops, warm side only.
pub const RAMP: [u32; 4] = [0x003C_0200, 0x00BB_3700, 0x00E4_B200, 0x00B4_FF00];

pub fn ramp(i: u32, n: u32) -> u32 {
    let n = n.max(2);
    let pos = (i.min(n - 1) * 3 * 256) / (n - 1);
    let (seg, f) = ((pos / 256).min(2) as usize, if pos >= 768 { 256 } else { pos % 256 });
    let (a, b) = (RAMP[seg], RAMP[seg + 1]);
    let ch = |sh: u32| -> u32 {
        let (x, y) = (((a >> sh) & 0xFF) as i32, ((b >> sh) & 0xFF) as i32);
        ((x + (y - x) * f as i32 / 256) as u32) << sh
    };
    ch(16) | ch(8) | ch(0)
}

/// The centre disc in `rgb`, each of its pixels given to `put`.
pub fn disc(g: &Ring, rgb: u32, put: &mut impl FnMut(i32, i32, u32)) {
    for y in -g.disc..=g.disc {
        for x in -g.disc..=g.disc {
            if x * x + y * y <= g.disc * g.disc {
                put(g.cx + x, g.cy + y, rgb);
            }
        }
    }
}

/// One wedge, each of its pixels given to `put` as (x, y, colour): the annulus [r1, r2) between fine angles a0 and a1, split into pieces of at most a quarter turn so each is a convex sector the cross-product test can take. The first `seam` pixels along the start ray stay dark.
pub fn wedge(g: &Ring, r1: i32, r2: i32, a0: i32, a1: i32, rgb: u32, put: &mut impl FnMut(i32, i32, u32)) {
    let mut a = a0;
    while a < a1 {
        let b = (a + QUARTER).min(a1);
        let (d0, d1) = (dir(a), dir(b));
        // Bounding box: the four corners, plus any axis extreme the piece crosses.
        let mut xs = [0i32; 8];
        let mut ys = [0i32; 8];
        let mut n = 0;
        for &(d, r) in [(d0, r1), (d0, r2), (d1, r1), (d1, r2)].iter() {
            xs[n] = d.0 * r >> 14;
            ys[n] = d.1 * r >> 14;
            n += 1;
        }
        for q in [0, QUARTER, 2 * QUARTER, 3 * QUARTER] {
            let qa = if q < a { q + FINE } else { q };
            if qa > a && qa < b {
                let d = dir(q);
                xs[n] = d.0 * r2 >> 14;
                ys[n] = d.1 * r2 >> 14;
                n += 1;
            }
        }
        let (x0, x1) = (*xs[..n].iter().min().unwrap() - 1, *xs[..n].iter().max().unwrap() + 1);
        let (y0, y1) = (*ys[..n].iter().min().unwrap() - 1, *ys[..n].iter().max().unwrap() + 1);
        // The seam on the wedge's first piece only: c0 is the distance from the start ray in Q14 (the direction is unit length in Q14).
        let seam = if a == a0 { (g.seam as i64) << 14 } else { 0 };
        for y in y0..=y1 {
            for x in x0..=x1 {
                let rr = x * x + y * y;
                if rr < r1 * r1 || rr >= r2 * r2 {
                    continue;
                }
                // Inside the piece: on the clockwise side of its start ray and the anticlockwise side of its end ray.
                let c0 = d0.0 as i64 * y as i64 - d0.1 as i64 * x as i64;
                let c1 = x as i64 * d1.1 as i64 - y as i64 * d1.0 as i64;
                if c0 >= seam && c1 >= 0 {
                    put(g.cx + x, g.cy + y, rgb);
                }
            }
        }
        a = b;
    }
}
