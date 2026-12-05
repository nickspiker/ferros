//! The present's roll-off fitted (present.rs, owner 2026-12-05): tanh²(z) as r · P(r), r = q / (1 + q), q = z² / 4, P a polynomial fitted per set over the set's own range of q.
//! Plain f64 and libm, so the display builds it at each set and tools/compose-check builds the same for its reference.

/// P's terms: degree 6 (present.rs `DEG`, neon.rs `ROLL_TERMS`).
pub const TERMS: usize = 7;

/// P for gain `k` over q from 0 to `q_max` (r = q / (1 + q) from 0 to r_max): the coefficients in r, lowest first, so that tanh²(2√q) = r · P(r); and the worst error over the range of the peak and relative, the coefficients rounded to f32 and P evaluated as NEON does (f32 Horner).
/// Lawson's iteration on a weighted least-squares fit at 2^8 Chebyshev nodes in u = r / r_max, in the Chebyshev basis (well conditioned), its weights the relative error's so far: near minimax in relative error.
/// Then the Chebyshev series to powers of u and of r.
pub fn fit(q_max: f64) -> ([f32; TERMS], f32, f32) {
    const N: usize = 1 << 8;
    const D: usize = TERMS;
    let r_max = q_max / (1. + q_max);
    // tanh²(z) / r at r: q = r / (1 − r), z = 2√q; its limit 4 at r = 0.
    let g = |r: f64| -> f64 {
        let q = r / (1. - r);
        let t = libm::tanh(2. * libm::sqrt(q));
        t * t / r
    };
    let mut u = [0f64; N];
    let mut gv = [0f64; N];
    for j in 0..N {
        u[j] = 0.5 * (1. - libm::cos(core::f64::consts::PI * (j as f64 + 0.5) / N as f64));
        gv[j] = g(u[j] * r_max);
    }
    // T_i(2u − 1) at each node.
    let mut t = [[0f64; D]; N];
    for j in 0..N {
        let y = 2. * u[j] - 1.;
        t[j][0] = 1.;
        t[j][1] = y;
        for i in 2..D {
            t[j][i] = 2. * y * t[j][i - 1] - t[j][i - 2];
        }
    }
    let mut w = [1. / N as f64; N];
    let mut a = [0f64; D];
    for _ in 0..1 << 5 {
        // The normal equations of the weighted fit, relative: rows over g.
        let mut n = [[0f64; D + 1]; D];
        for j in 0..N {
            let s = w[j] / (gv[j] * gv[j]);
            for i in 0..D {
                for l in 0..D {
                    n[i][l] += s * t[j][i] * t[j][l];
                }
                n[i][D] += s * t[j][i] * gv[j];
            }
        }
        // Gaussian elimination with partial pivoting.
        for c in 0..D {
            let p = (c..D).fold(c, |b, i| if libm::fabs(n[i][c]) > libm::fabs(n[b][c]) { i } else { b });
            n.swap(c, p);
            for i in c + 1..D {
                let f = n[i][c] / n[c][c];
                for l in c..=D {
                    n[i][l] -= f * n[c][l];
                }
            }
        }
        for c in (0..D).rev() {
            let s = (c + 1..D).fold(n[c][D], |s, l| s - n[c][l] * a[l]);
            a[c] = s / n[c][c];
        }
        // Lawson: each node's weight times its error, normalised.
        let mut sum = 0.;
        for j in 0..N {
            let e = (0..D).fold(0., |s, i| s + a[i] * t[j][i]) / gv[j] - 1.;
            w[j] *= libm::fabs(e);
            sum += w[j];
        }
        for e in w.iter_mut() {
            *e /= sum;
        }
    }
    // The Chebyshev series to powers of y = 2u − 1 (T's recurrence on coefficient vectors), then of u ((2u − 1)^i expanded), then of r (u = r / r_max).
    let mut tp = [[0f64; D]; D];
    tp[0][0] = 1.;
    tp[1][1] = 1.;
    for i in 2..D {
        for l in 0..D {
            tp[i][l] = -tp[i - 2][l] + if l > 0 { 2. * tp[i - 1][l - 1] } else { 0. };
        }
    }
    let mut py = [0f64; D];
    for i in 0..D {
        for l in 0..D {
            py[l] += a[i] * tp[i][l];
        }
    }
    let mut pu = [0f64; D];
    for l in 0..D {
        // (2u − 1)^l = Σ_m C(l, m) 2^m u^m (−1)^(l − m).
        let mut binom = 1f64;
        for m in 0..=l {
            let sign = if (l - m) & 1 == 1 { -1. } else { 1. };
            pu[m] += py[l] * binom * libm::pow(2., m as f64) * sign;
            binom = binom * (l - m) as f64 / (m + 1) as f64;
        }
    }
    let c: [f32; D] = core::array::from_fn(|m| (pu[m] / libm::pow(r_max, m as f64)) as f32);
    // The worst error, every 2^-12 of the range in u and its end, as NEON evaluates P.
    let (mut worst, mut rel) = (0f64, 0f64);
    for j in 0..=1 << 12 {
        let r = j as f64 * (1. / (1 << 12) as f64) * r_max;
        let rf = r as f32;
        let p = (0..D).rev().fold(0f32, |s, i| s * rf + c[i]);
        let q = r / (1. - r);
        let tz = libm::tanh(2. * libm::sqrt(q));
        let exact = tz * tz;
        let got = rf as f64 * p as f64;
        let e = libm::fabs(got - exact);
        worst = worst.max(e);
        // Relative where the light is above 2^-20 of the peak (below that a code's thousandth).
        if exact > 1. / (1 << 20) as f64 {
            rel = rel.max(e / exact);
        }
    }
    (c, worst as f32, rel as f32)
}
