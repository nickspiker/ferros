//! The coarse cell: a place rounded before a puck keeps it or it leaves the device.
//!
//! A cell is vsf's `WorldCell` (the Morton-coded Dymaxion coordinate) cut to a depth: 4 bits name one of the icosahedron's ten diamonds, then two bits a level halve the diamond's two axes, so a cell at depth d is one of 4^d to a diamond and about 7087 km / 2^d across.
//! Owner, 2026-12-13, of the latitude and longitude grid this replaces (2^12 rows a turn, a column count to each row, a cap at each pole): the coarse place "was supposed to" be the Dymaxion code; "let's use morton, pick a default and let the user adjust".
//! A coarser cell is a prefix of a finer one, so the same place at two depths is one mask apart and a kept cell is made coarser without a new fix.
//! Nothing here is latitude or longitude: those appear only where a fix comes in (`Cell::of`) and where an engine wants a centre (`Cell::centre`).
//!
//! fgtw.org reads the same two values (`cell`, `depth`) and computes the same centre from them, so the ask can name nothing finer than the cell.

use vsf::WorldCell;

/// The depth a puck's place has unless the person chose another: 2^10 cells along a diamond's edge, about 6.9 km across (a town, not a street).
pub const DEPTH_DEFAULT: u8 = 10;

/// The finest a cell is: depth 27, some 5 cm. WHY a bound: a cell's depth rides with it in one word where the puck's threads share it (the low six bits, which a prefix of at most 4 + 54 bits leaves clear); nothing coarse is anywhere near it.
pub const DEPTH_FINEST: u8 = 27;

/// A cell: the prefix (the bits past the depth zero) and the depth.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cell {
    at: u64,
    depth: u8,
}

/// The bits a cell at `depth` keeps: the diamond's four and two a level.
fn mask(depth: u8) -> u64 {
    !0u64 << (60 - 2 * depth as u32)
}

impl Cell {
    /// The cell at `depth` holding a place given in degrees (the GPS fix, which never leaves the device unrounded).
    /// None for a latitude outside [-90, 90], a place that is not finite, or a depth past `DEPTH_FINEST`: a fix is a sensor's word, validated here before it names a cell.
    pub fn of(lat_deg: f64, lon_deg: f64, depth: u8) -> Option<Cell> {
        if !(lat_deg >= -90. && lat_deg <= 90.) || !lon_deg.is_finite() || depth > DEPTH_FINEST {
            return None;
        }
        Some(Cell { at: WorldCell::from_lat_lon(lat_deg, lon_deg).raw() & mask(depth), depth })
    }

    /// The cell two values name (a document's `cell` and `depth`), None where they name none: a depth past the finest, a diamond past the ten, or bits past the depth.
    pub fn from_parts(at: u64, depth: u64) -> Option<Cell> {
        let c = Cell { at, depth: u8::try_from(depth).ok()? };
        c.is_real().then_some(c)
    }

    /// Does this cell exist? The worker asks this of every cell it is sent; the device makes only real ones.
    pub fn is_real(&self) -> bool {
        self.depth <= DEPTH_FINEST && self.at >> 60 < 10 && self.at & !mask(self.depth) == 0
    }

    /// The prefix, as vsf's type.
    pub fn at(&self) -> WorldCell {
        WorldCell::from_raw(self.at)
    }

    pub fn depth(&self) -> u8 {
        self.depth
    }

    /// The cell that holds this one at `depth`; itself where it is already as coarse.
    pub fn coarser(&self, depth: u8) -> Cell {
        if depth >= self.depth { *self } else { Cell { at: self.at & mask(depth), depth } }
    }

    /// The cell's centre in degrees: latitude, and longitude in (-180, 180].
    pub fn centre(&self) -> (f64, f64) {
        self.at().center_at(self.depth).to_lat_lon()
    }

    /// The cell in one word, its depth plus one in the low six bits (never zero, so zero is no cell): how a puck's threads share it.
    pub fn word(&self) -> u64 {
        self.at | (self.depth as u64 + 1)
    }

    /// The cell a word holds (`word`), None for zero or a word that names none.
    pub fn from_word(w: u64) -> Option<Cell> {
        let d = w & 63;
        if d == 0 {
            return None;
        }
        Cell::from_parts(w & !63, d - 1)
    }
}
