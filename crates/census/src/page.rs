//! The Device page's pure halves (docs/DEVICE-PAGE.md "The vault and disk half", "The page"), kept here so the host tests them: the deck's program (payloads/map device.rs) only asks, draws and hands over.
//!
//! - `cut` and `cells`: how many blocks of the disk one cell of its picture stands for, so the picture is no wider than the page and never scaled.
//! - `texels`: runs of things held alike (the RAM's frames, the disk's blocks) laid on the curve as texels, one a panel pixel; `contents` lays the RAM image over them.
//! - `rows`: the vault's tenants as the page lists them, coming to the capacity exactly.
//! - `under`: the run under a finger on the disk picture.

use crate::hilbert::Layout;
use crate::vault::{Area, Run, Tenant, VaultCensus};
use crate::PIXEL;
use alloc::vec::Vec;

/// A texel's bytes: red, green, blue (ferros_kept `picture::TEXEL`, the codes a page op's colour carries).
pub const TEXEL: usize = 3;

/// The cells `blocks` blocks make at 2^`cut` blocks a cell, the last one holding what is left.
pub fn cells(blocks: u64, cut: u32) -> u64 {
    (blocks >> cut) + (blocks & ((1u64 << cut) - 1) != 0) as u64
}

/// How coarse the disk's picture is: the fewest halvings of the block count whose cells, laid out (`Layout::of`), are no wider than `wide` panel pixels.
/// `blocks` and `wide` are each at least 1 (a vault with no block is not drawn, and a page has a width).
/// It ends: at 63 halvings there are at most 2 cells, whose layout is 1 wide.
pub fn cut(blocks: u64, wide: u64) -> u32 {
    let mut cut = 0;
    while Layout::of(cells(blocks, cut)).width(0) as u64 > wide {
        cut += 1;
    }
    cut
}

/// The light a gamma 2 code stands for is its square, so the mean light of a cell's blocks is the root of the mean of the squares.
fn mean(sum: u128, n: u128) -> u8 {
    (sum / n).isqrt() as u8
}

/// A picture's texels, row by row from the top left: `runs` (so many units in a row, and their colour) laid on `layout`, 2^`cut` units a cell, each cell a square 2^`sub` texels a side at its own place on the curve.
/// A cell wholly one run's is that run's colour exactly; a cell several runs share is the mean light of its units' colours.
/// The picture is `layout.width(sub)` across and `rows << sub` down (`rows` the layout's `height(0)`); a place where no cell lies is `none`.
/// The runs are the census's: they come to the units the layout's cells hold (`cells(units, cut) == layout.cells`), and a cell past the layout's last indexes past the texels, loud.
/// None when there is no memory for the texels.
pub fn texels(layout: Layout, rows: u64, cut: u32, sub: u32, runs: impl Iterator<Item = (u64, [u8; 3])>, none: [u8; 3]) -> Option<Vec<u8>> {
    let (w, h, side) = (layout.width(sub) as usize, (rows << sub) as usize, 1usize << sub);
    let mut t = Vec::new();
    t.try_reserve_exact(w * h * TEXEL).ok()?;
    for _ in 0..w * h {
        t.extend_from_slice(&none);
    }
    let mut square = |cell: u64, c: [u8; 3]| {
        let (x, y) = layout.at(0, cell);
        for j in 0..side {
            let row = ((y as usize * side + j) * w + x as usize * side) * TEXEL;
            for k in 0..side {
                t[row + k * TEXEL..row + (k + 1) * TEXEL].copy_from_slice(&c);
            }
        }
    };
    let per = 1u128 << cut;
    // The cell being filled: its number, the units it has so far, and the sums of their colours' squares.
    let (mut cell, mut have, mut sum) = (0u64, 0u128, [0u128; 3]);
    for (units, c) in runs {
        let mut left = units as u128;
        while left != 0 {
            if have == 0 && left >= per {
                // A whole cell of this run: its colour as it is.
                square(cell, c);
                cell += 1;
                left -= per;
                continue;
            }
            // WHY the min: the run fills what the cell still lacks, or ends inside it, whichever is less. PROOF: taking the cell's lack from a shorter run would count units the run does not have, and the cells would run past the runs' end.
            let take = left.min(per - have);
            for k in 0..3 {
                sum[k] += c[k] as u128 * c[k] as u128 * take;
            }
            have += take;
            left -= take;
            if have == per {
                square(cell, [mean(sum[0], have), mean(sum[1], have), mean(sum[2], have)]);
                cell += 1;
                (have, sum) = (0, [0; 3]);
            }
        }
    }
    // The last cell, when the units do not come to a whole one: the mean of what it has.
    if have != 0 {
        square(cell, [mean(sum[0], have), mean(sum[1], have), mean(sum[2], have)]);
    }
    Some(t)
}

/// The RAM image laid over a picture's texels made at the same `sub`: each pixel the kernel read any of (its fourth byte) in its bytes' mean colour, the rest left as they are (their holder's colour).
/// `px` is the kernel's answer for `layout.pixels(sub)` pixels, `PIXEL` bytes each, in the curve's order.
pub fn contents(t: &mut [u8], layout: Layout, sub: u32, px: &[u8]) {
    let w = layout.width(sub) as usize;
    for q in 0..layout.pixels(sub) {
        let at = q as usize * PIXEL;
        if px[at + 3] != 0 {
            let (x, y) = layout.at(sub, q);
            let o = (y as usize * w + x as usize) * TEXEL;
            t[o..o + TEXEL].copy_from_slice(&px[at..at + TEXEL]);
        }
    }
}

/// A row of the vault's list: a tenant with all its blocks (`owner` None), or under the clips one owner's share of them.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Row {
    pub tenant: Tenant,
    pub owner: Option<u64>,
    pub blocks: u64,
}

/// The vault's list: every tenant in `Tenant::ALL`'s order with its blocks, and right under the clips each owner's, the one holding most first.
/// The tenants' rows (`owner` None) come to the capacity exactly and the owners' rows to the clips' row, each being a regrouping of the runs, which cover every block once.
pub fn rows(c: &VaultCensus) -> Vec<Row> {
    let mut out = Vec::new();
    for tenant in Tenant::ALL {
        out.push(Row { tenant, owner: None, blocks: c.count(tenant, None) });
        if tenant == Tenant::Clip {
            let mut owners: Vec<Row> = (0..c.owners.len() as u64).map(|o| Row { tenant, owner: Some(o), blocks: c.count(tenant, Some(o)) }).collect();
            owners.sort_by(|a, b| b.blocks.cmp(&a.blocks));
            out.extend(owners);
        }
    }
    out
}

/// What lies under a finger on the disk's picture.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Under {
    /// The run: its blocks, its tenant, a clip's owner.
    pub run: Run,
    /// The area it lies in, and its first block counted from that area's first.
    pub area: Area,
    pub first: u64,
}

/// The run holding most of cell `cell`'s blocks at 2^`cut` blocks a cell (the earliest among equals), with its area and where in it the run starts.
/// None for a cell past the last block.
pub fn under(c: &VaultCensus, cell: u64, cut: u32) -> Option<Under> {
    // In 128 bits: a cell's end is a shift and a sum of 64-bit numbers, which the last cell of a very large disk could carry past 64.
    let lo = (cell as u128) << cut;
    let hi = lo + (1u128 << cut);
    let mut best: Option<(u128, Under)> = None;
    let mut areas = c.areas.iter().filter(|a| a.1 != 0);
    // The area being walked: what it is, its blocks not yet passed, and its first block of the whole.
    let (mut area, mut left, mut base) = (Area::RingA, 0u64, 0u128);
    let mut at = 0u128;
    for r in &c.runs {
        if left == 0 {
            // `vault::parse` refuses runs that do not cover the areas exactly, so a run always has an area to lie in.
            let a = areas.next()?;
            (area, left, base) = (a.0, a.1, at);
        }
        let end = at + r.blocks as u128;
        // WHY the max and min: the part of the run inside the cell is from the later of the two starts to the earlier of the two ends. PROOF: these are the bounds of an intersection, and without them a run outside the cell would count its distance from it as blocks in it.
        let (a, z) = (at.max(lo), end.min(hi));
        if a < z && best.is_none_or(|b| z - a > b.0) {
            best = Some((z - a, Under { run: *r, area, first: (at - base) as u64 }));
        }
        left -= r.blocks;
        at = end;
        if at >= hi {
            break;
        }
    }
    best.map(|b| b.1)
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use crate::vault::{clip_runs, ring_runs, Events};
    use alloc::vec;

    fn sample() -> VaultCensus {
        let half = 1 << 12;
        let mut runs = ring_runs(half, 256, 2000, 5300, 4100).unwrap();
        runs.extend(ring_runs(half, 256, 2000, 5300, 4100).unwrap());
        runs.extend(clip_runs(9000, [(0, 300, 0), (300, 50, 1), (1000, 10, 0), (1010, 400, 1), (8990, 7, 2)].into_iter()).unwrap());
        VaultCensus { block: 4096, generation: 77, copies: 2, settled: true, tract: 2000, live: 900, plow: 5300, reap: 4100, events: Events::default(), areas: vec![(Area::RingA, half), (Area::RingB, half), (Area::Clips, 9000)], owners: vec![[3; 32], [4; 32], [5; 32]], runs }
    }

    #[test]
    fn the_cut_is_the_finest_no_wider_than_the_page() {
        // husky: 64 GiB in 4 KiB blocks on a page 1344 wide: 8 blocks a cell, two squares 1024 a side, one under the other.
        assert_eq!(cut(1 << 24, 1344), 3);
        let l = Layout::of(cells(1 << 24, 3));
        assert_eq!((l.cells, l.width(0), l.height(0)), (1 << 21, 1024, 2048));
        assert_eq!(cut(1 << 24, 1024), 3);
        assert_eq!(cut(1 << 24, 1023), 5);
        // A disk that fits a block a cell is not cut.
        assert_eq!(cut(6144, 64), 0);
        // A page one pixel wide: at most three cells.
        assert_eq!(cut(5, 1), 1);
        assert_eq!(cut(u64::MAX, 1), 63);
        for blocks in [1u64, 2, 3, 5, 17, 4096, 17189, (1 << 24) + 1, u64::MAX] {
            for wide in [1u64, 2, 3, 64, 1344] {
                let k = cut(blocks, wide);
                assert!(Layout::of(cells(blocks, k)).width(0) as u64 <= wide);
                assert!(k == 0 || Layout::of(cells(blocks, k - 1)).width(0) as u64 > wide, "blocks {blocks} wide {wide}");
                // Every block is in a cell, and the last cell holds one at least.
                assert!((cells(blocks, k) as u128) << k >= blocks as u128 && ((cells(blocks, k) - 1) as u128) << k < blocks as u128);
            }
        }
    }

    /// The texels a block at a time: every block's colour found from the runs, summed into its cell.
    fn slow(layout: Layout, rows: u64, cut: u32, sub: u32, runs: &[(u64, [u8; 3])], none: [u8; 3]) -> Vec<u8> {
        let (w, side) = (layout.width(sub) as usize, 1usize << sub);
        let mut t: Vec<u8> = (0..w * (rows << sub) as usize).flat_map(|_| none).collect();
        let blocks: Vec<[u8; 3]> = runs.iter().flat_map(|r| (0..r.0).map(|_| r.1)).collect();
        for (cell, b) in blocks.chunks(1 << cut).enumerate() {
            let c: Vec<u8> = (0..3).map(|k| (b.iter().map(|c| c[k] as u128 * c[k] as u128).sum::<u128>() / b.len() as u128).isqrt() as u8).collect();
            let (x, y) = layout.at(0, cell as u64);
            for j in 0..side {
                for k in 0..side {
                    let o = ((y as usize * side + j) * w + x as usize * side + k) * TEXEL;
                    t[o..o + TEXEL].copy_from_slice(&c);
                }
            }
        }
        t
    }

    #[test]
    fn texels_are_each_cells_runs() {
        let (a, b, c, none) = ([200, 10, 0], [0, 90, 255], [7, 7, 7], [1, 2, 3]);
        for runs in [vec![(3u64, a), (7, b)], vec![(1, a), (1, b), (1, c), (40, a), (2, b), (19, c)], vec![(64, a)], vec![(5, b), (5, b), (6, c)], vec![(1, c)]] {
            let units: u64 = runs.iter().map(|r| r.0).sum();
            for cut in 0..=3 {
                let layout = Layout::of(cells(units, cut));
                let rows = layout.height(0);
                for sub in 0..=2 {
                    let t = texels(layout, rows, cut, sub, runs.iter().copied(), none).unwrap();
                    assert_eq!(t.len(), layout.width(sub) as usize * (rows << sub) as usize * TEXEL);
                    assert_eq!(t, slow(layout, rows, cut, sub, &runs, none), "units {units} cut {cut} sub {sub}");
                }
            }
        }
        // A cell one run fills is that run's colour exactly, a shared one the mean light, and where no cell lies the ground.
        let layout = Layout::of(5);
        let t = texels(layout, layout.height(0), 1, 0, [(3u64, a), (7, b)].into_iter(), none).unwrap();
        let at = |cell: u64| {
            let (x, y) = layout.at(0, cell);
            let o = (y as usize * 2 + x as usize) * TEXEL;
            [t[o], t[o + 1], t[o + 2]]
        };
        assert_eq!((at(0), at(2), at(4)), (a, b, b));
        assert_eq!(at(1), [141, 64, 180]);
        // Five cells on a curve two wide: three rows, the sixth place no cell's.
        assert_eq!(t.len(), 6 * TEXEL);
        assert_eq!(t.chunks(TEXEL).filter(|c| *c == none).count(), 1);
    }

    #[test]
    fn contents_cover_only_what_was_read() {
        let layout = Layout::of(5);
        let (rows, sub) = (layout.height(0), 1);
        let mut t = texels(layout, rows, 0, sub, [(5u64, [9, 9, 9])].into_iter(), [0, 0, 0]).unwrap();
        // Every other pixel read, each its own colour.
        let px: Vec<u8> = (0..layout.pixels(sub)).flat_map(|q| [q as u8, 100, 200, if q % 2 == 0 { 255 } else { 0 }]).collect();
        contents(&mut t, layout, sub, &px);
        for q in 0..layout.pixels(sub) {
            let (x, y) = layout.at(sub, q);
            let o = (y as usize * layout.width(sub) as usize + x as usize) * TEXEL;
            assert_eq!(t[o..o + TEXEL], if q % 2 == 0 { [q as u8, 100, 200] } else { [9, 9, 9] });
        }
    }

    #[test]
    fn rows_come_to_the_capacity() {
        let c = sample();
        let r = rows(&c);
        assert_eq!(r.iter().filter(|r| r.owner.is_none()).map(|r| r.blocks).sum::<u64>(), c.capacity());
        let clips = r.iter().find(|r| r.tenant == Tenant::Clip && r.owner.is_none()).unwrap().blocks;
        assert_eq!(clips, 300 + 50 + 10 + 400 + 7);
        assert_eq!(r.iter().filter(|r| r.owner.is_some()).map(|r| r.blocks).sum::<u64>(), clips);
        // Each tenant once, in order, the owners right under the clips with the largest first.
        let tenants: Vec<Tenant> = r.iter().filter(|r| r.owner.is_none()).map(|r| r.tenant).collect();
        assert_eq!(tenants, Tenant::ALL);
        let at = r.iter().position(|r| r.tenant == Tenant::Clip).unwrap();
        assert_eq!(r[at + 1..at + 4], [Row { tenant: Tenant::Clip, owner: Some(1), blocks: 450 }, Row { tenant: Tenant::Clip, owner: Some(0), blocks: 310 }, Row { tenant: Tenant::Clip, owner: Some(2), blocks: 7 }]);
        // A vault with no clips area and no owner.
        let mut bare = sample();
        bare.areas.pop();
        bare.owners.clear();
        bare.runs.retain(|r| !matches!(r.tenant, Tenant::Clip | Tenant::ClipFree));
        let r = rows(&bare);
        assert_eq!((r.len(), r.iter().map(|r| r.blocks).sum::<u64>()), (Tenant::ALL.len(), bare.capacity()));
    }

    #[test]
    fn under_a_finger() {
        let c = sample();
        // A block a cell: the run and the area the census's own walks name, a block at a time.
        let mut starts = vec![];
        let (mut at, mut k) = (0u64, 0u64);
        for r in &c.runs {
            starts.extend((0..r.blocks).map(|_| at));
            at += r.blocks;
            k += 1;
        }
        assert_eq!((at, k as usize), (c.capacity(), c.runs.len()));
        for b in 0..c.capacity() {
            let u = under(&c, b, 0).unwrap();
            let (area, place) = c.place(b).unwrap();
            assert_eq!((u.run, u.area), (*c.run_of(b).unwrap(), area));
            // The run starts where the walk says, counted from its area's first block.
            assert_eq!(u.first, place - (b - starts[b as usize]));
        }
        assert_eq!(under(&c, c.capacity(), 0), None);
        // Coarser: the run with the most blocks in the cell, found a block at a time.
        for cut in 1..=6 {
            for cell in 0..cells(c.capacity(), cut) {
                let mut tally: Vec<(u64, u64)> = vec![];
                for b in (cell << cut)..((cell + 1) << cut).min(c.capacity()) {
                    match tally.iter_mut().find(|t| t.0 == starts[b as usize]) {
                        Some(t) => t.1 += 1,
                        None => tally.push((starts[b as usize], 1)),
                    }
                }
                let most = tally.iter().map(|t| t.1).max().unwrap();
                let first = tally.iter().find(|t| t.1 == most).unwrap().0;
                let u = under(&c, cell, cut).unwrap();
                let (area, place) = c.place(first).unwrap();
                assert_eq!((u.run, u.area, u.first), (*c.run_of(first).unwrap(), area, place), "cut {cut} cell {cell}");
            }
            assert_eq!(under(&c, cells(c.capacity(), cut), cut), None);
        }
        // The clips area's second extent: 50 blocks from its block 300.
        let u = under(&c, (1 << 13) + 310, 0).unwrap();
        assert_eq!(u, Under { run: Run { blocks: 50, tenant: Tenant::Clip, owner: Some(1) }, area: Area::Clips, first: 300 });
    }
}
