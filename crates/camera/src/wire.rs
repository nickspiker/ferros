//! The camera endpoint's bytes (docs/CAMERA.md "The endpoint"): the operations, a frame's header, the view an open gives, a MAP's answer, a SLITS answer, the slit's mode block, RAW10 unpacking. Taken whole from Lumis's camera.rs (its first ferros front, rust/lumis-ferros, retired; then std/lumis), so every app speaks what Lumis proved on the Pro. Portable: nothing here makes a call, so the parsing is tested on the host.

/// The cameras the driver can stream, as a VSF document (no input). An empty document is a device whose cameras ferros does not drive yet.
pub const OP_LIST: u8 = 0;
/// `[1][id]` opens camera `id` for frames by copy; `[1][id][OPEN_VIEW]` for the view (a ring of frame buffers mapped into the caller, read in place), then optionally a mode block (`MODE_BLOCK` bytes) and the view flags.
pub const OP_OPEN: u8 = 1;
/// `[2][bin]`: the next frame, binned `bin` x `bin`, by copy: a `FRAME_HEADER` then the samples.
pub const OP_FRAME: u8 = 2;
/// `[3][what][value: 8 bytes]`: one of the manual controls (`SET_EXPOSURE`, `SET_GAIN`, `SET_FOCUS`, `SET_FRAME`), taken at the next frame the sensor can. Reply [0] taken, [1] outside the range.
pub const OP_SET: u8 = 3;
/// `[4]`: the camera stops, the view taken back, the module powered down.
pub const OP_CLOSE: u8 = 4;
/// `[5][buffer to give back, or NONE]`: with the view, waits for a frame newer than the last mapped and holds its buffer; a `FRAME_HEADER` with the buffer at +40, the format at +41, a line's bytes at +44, the buffer's place in the view at +48, its phase-detect rows at +56 (where, u32) and +60 (how many, u16).
pub const OP_MAP: u8 = 5;
/// `[6][buffer]`: a held buffer given back without mapping the next.
pub const OP_RELEASE: u8 = 6;
/// Asked after the camera's id in an open: the view.
pub const OPEN_VIEW: u8 = 1;
/// A mode block's bytes after `[1][id][OPEN_VIEW]`: `[kind][rows: 2][fll: 2][exposure: 2][flags][ring][line length: 2][cols: 2]` (docs/CAMERA.md "Modes, the bench and the slit"); all zeros is the readout's own.
pub const MODE_BLOCK: usize = 13;
/// The view flags byte after the mode block: bit 0 asks the view write-back (docs/CAMERA.md "A cacheable view"), 0 non-cacheable.
pub const OPEN_VIEW_CACHED: u8 = 1 << 0;
/// An open with a mode block is answered with this many bytes: the view's `VIEW_REPLY`, the ring's count (u32 at 48), whether the open is a slit ring (1 at 52), whether the view is write-back (1 at 53).
pub const VIEW_REPLY_MODE: usize = 64;
/// `[9][after: u32]`, a slit ring open: waits for a frame past `after`; `Slits`.
pub const OP_SLITS: u8 = 9;
/// The mode block's kind of a binned slit (rows across the frame's middle).
pub const KIND_SLIT: u8 = 3;
/// The mode block's kind of the 1:1 readout (docs/CAMERA.md "1:1 on the main").
pub const KIND_FULL: u8 = 2;
/// The slit asked by default: 64 rows (the driver's floor on the main at 2026-11-18).
pub const SLIT_ROWS: u16 = 1 << 6;

/// A slit's mode block: `rows` across the frame's middle at frame length `fll` lines (0 the driver's default), the rest the driver's.
pub fn slit_block(rows: u16, fll: u16) -> [u8; MODE_BLOCK] {
    let mut b = [0u8; MODE_BLOCK];
    b[0] = KIND_SLIT;
    b[1..3].copy_from_slice(&rows.to_le_bytes());
    b[3..5].copy_from_slice(&fll.to_le_bytes());
    b
}

/// A SLITS answer: the newest slit's count, the ring's buffers, a buffer's bytes, a slit's rows, a line's bytes, its width; slit k is in buffer (k - 1) mod `ring`, its record (count, counter, Eagle ns, landed) right after its rows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Slits {
    pub newest: u64,
    pub ring: u64,
    pub buffer: usize,
    pub rows: usize,
    pub line: usize,
    pub width: usize,
}

/// A SLITS reply; None when it is not one (the driver ended: no slit came in its wait, or the camera closed).
pub fn parse_slits(r: &[u8]) -> Option<Slits> {
    if r.len() < 1 << 6 {
        return None;
    }
    let w = |k: usize| u64::from_le_bytes(r[8 * k..8 * k + 8].try_into().unwrap());
    Some(Slits { newest: w(0), ring: w(1), buffer: w(2) as usize, rows: w(3) as usize, line: w(4) as usize, width: w(5) as usize })
}

/// The slits a reader takes from a SLITS answer, after it took every slit up to `after`: those newer than `after` and among the newest half of the ring, as the range of their counts. The driver's rule is the newest ring - 2 (the two oldest buffers are the engine's next); half the ring keeps well clear of it, and a reader that fell behind by more skips to there.
pub fn slits_to_take(after: u64, s: &Slits) -> std::ops::RangeInclusive<u64> {
    // WHY the max: the oldest slit to take is the newer of the one after `after` and the oldest in the ring's newest half; early in a run (`newest` under half the ring) that half reaches before slit 1, which the first term then is.
    (after + 1).max((s.newest + 1).max(s.ring / 2) - s.ring / 2)..=s.newest
}

/// No buffer, in `OP_MAP`'s release byte.
pub const NONE: u8 = 0xFF;
/// An open's reply with the view: [0], the view's token (32 bytes at 1), the ring's buffers (33), the format (34), width and height (u16 at 36, 38), a line's bytes (u32 at 40), a buffer's bytes in the view (u32 at 44).
pub const VIEW_REPLY: usize = 48;
/// The view's format: MIPI RAW10, four samples in five bytes.
pub const FORMAT_RAW10: u8 = 1;

/// `OP_SET`'s controls: the exposure in ns.
pub const SET_EXPOSURE: u8 = 0;
/// The analogue gain, `GAIN_UNITY` one.
pub const SET_GAIN: u8 = 1;
/// The lens actuator's position, in the camera's own range (`focus_min`..=`focus_max`).
pub const SET_FOCUS: u8 = 2;
/// The frame held at a period (ns): `[3][5][period: 8]`, answered `[status][period: 8][exposure: 8]`, status 0 held, 2 held with the exposure cut to fit, 1 refused; 0 ns lets the frame go (docs/CAMERA.md "The frame held").
pub const SET_FRAME: u8 = 5;

/// Gain is sent in 1/1024ths: 1024 is unity.
pub const GAIN_UNITY: u32 = 1 << 10;

/// The bytes before a frame's samples.
pub const FRAME_HEADER: usize = 1 << 6;

/// What a frame's header says (by copy, the samples follow it, 16 bits each, little-endian, row by row).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FrameHeader {
    /// The driver's count of frames since the camera opened.
    pub count: u32,
    pub width: usize,
    pub height: usize,
    pub bin: u8,
    pub cfa: u8,
    pub black: u16,
    pub white: u16,
    pub exposure_ns: u64,
    pub gain: u32,
    /// The focus target in force when the frame was taken (the driver's `NOW_FOCUS`), not the lens's position read back.
    pub focus: u32,
    /// When its exposure ended, Eagle time in nanoseconds.
    pub time: i64,
    /// The colour filter's period (+14: 2 a Bayer cell, 4 a quad); 0 from a driver before, which is Bayer.
    pub cfa_period: u8,
}

impl FrameHeader {
    /// A quad colour filter (2 x 2 same-colour blocks in a 4 x 4 tile).
    pub fn quad(&self) -> bool {
        self.cfa_period == 4
    }

    /// The bytes of the samples that follow the header, by copy.
    pub fn samples_bytes(&self) -> usize {
        self.width * self.height * 2
    }
}

/// A frame's header from a copy's reply; None when the reply is shorter than its own header says (a driver bug).
pub fn parse_frame(r: &[u8]) -> Option<FrameHeader> {
    if r.len() < FRAME_HEADER {
        return None;
    }
    let h = parse_frame_header(r[..FRAME_HEADER].try_into().unwrap());
    (r.len() >= FRAME_HEADER + h.samples_bytes()).then_some(h)
}

/// The view an open gave: the kernel's token for it and the ring's shape.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    pub token: [u8; 32],
    pub buffers: u8,
    pub format: u8,
    pub width: usize,
    pub height: usize,
    /// A line's bytes, and a buffer's place from the next one's in the view.
    pub line: usize,
    pub buffer: usize,
    /// The view is mapped write-back (asked with `OPEN_VIEW_CACHED` after the mode block, answered 1 at 53 of a 64-byte reply): the driver has each buffer's lines cleaned and invalidated as MAP hands it over, so its rows are read in place thru the caches.
    pub cached: bool,
}

/// The view from an open's reply; None for a plain open (`[0]` alone: the kernel or the driver gave none, and frames come by copy).
pub fn parse_view(r: &[u8]) -> Option<View> {
    if r.len() < VIEW_REPLY || r[0] != 0 {
        return None;
    }
    let u16_at = |k: usize| u16::from_le_bytes([r[k], r[k + 1]]) as usize;
    let u32_at = |k: usize| u32::from_le_bytes([r[k], r[k + 1], r[k + 2], r[k + 3]]) as usize;
    Some(View { token: r[1..33].try_into().unwrap(), buffers: r[33], format: r[34], width: u16_at(36), height: u16_at(38), line: u32_at(40), buffer: u32_at(44), cached: r.len() >= VIEW_REPLY_MODE && r[53] == 1 })
}

/// A MAP's answer: the frame's header, the buffer that holds it (what the next MAP or a RELEASE gives back), and where its samples start in the view.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MapHeader {
    pub frame: FrameHeader,
    pub buffer: u8,
    pub offset: usize,
    /// The frame's own phase-detect rows in the same buffer (docs/CAMERA.md "Phase detect as data"): their offset from the image's start (+56) and how many (+60); both 0 from a driver without them, or a camera whose rows are off.
    pub pd_offset: usize,
    pub pd_rows: usize,
}

/// A MAP's header; None when it is not one (no frame: the driver closed).
pub fn parse_map(r: &[u8]) -> Option<MapHeader> {
    if r.len() < FRAME_HEADER {
        return None;
    }
    // The header's samples are not in the reply: parsed as a frame of none.
    let frame = parse_frame_header(r[..FRAME_HEADER].try_into().unwrap());
    Some(MapHeader {
        frame,
        buffer: r[40],
        offset: u64::from_le_bytes(r[48..56].try_into().unwrap()) as usize,
        pd_offset: u32::from_le_bytes(r[56..60].try_into().unwrap()) as usize,
        pd_rows: u16::from_le_bytes([r[60], r[61]]) as usize,
    })
}

/// One MIPI RAW10 line into 16-bit samples: each five bytes four samples, `(high << 2) | low bits`.
pub fn unpack_raw10(line: &[u8], out: &mut [u16]) {
    for (px, b) in out.chunks_exact_mut(4).zip(line.chunks_exact(5)) {
        let lo = b[4];
        for i in 0..4 {
            px[i] = (b[i] as u16) << 2 | ((lo >> (2 * i)) & 3) as u16;
        }
    }
}

fn parse_frame_header(r: &[u8; FRAME_HEADER]) -> FrameHeader {
    let u16_at = |k: usize| u16::from_le_bytes([r[k], r[k + 1]]);
    let u32_at = |k: usize| u32::from_le_bytes([r[k], r[k + 1], r[k + 2], r[k + 3]]);
    FrameHeader {
        count: u32_at(0),
        width: u16_at(4) as usize,
        height: u16_at(6) as usize,
        bin: r[8],
        cfa: r[9],
        black: u16_at(10),
        white: u16_at(12),
        exposure_ns: u64::from_le_bytes(r[16..24].try_into().unwrap()),
        gain: u32_at(24),
        focus: u32_at(28),
        time: u64::from_le_bytes(r[32..40].try_into().unwrap()) as i64,
        cfa_period: r[14],
    }
}

/// The header's bytes for a frame (the driver's side of `parse_frame`, kept beside it so the two cannot drift; the tests use it).
pub fn frame_header(f: &FrameHeader) -> [u8; FRAME_HEADER] {
    let mut h = [0u8; FRAME_HEADER];
    h[0..4].copy_from_slice(&f.count.to_le_bytes());
    h[4..6].copy_from_slice(&(f.width as u16).to_le_bytes());
    h[6..8].copy_from_slice(&(f.height as u16).to_le_bytes());
    h[8] = f.bin;
    h[9] = f.cfa;
    h[10..12].copy_from_slice(&f.black.to_le_bytes());
    h[12..14].copy_from_slice(&f.white.to_le_bytes());
    h[14] = f.cfa_period;
    h[16..24].copy_from_slice(&f.exposure_ns.to_le_bytes());
    h[24..28].copy_from_slice(&f.gain.to_le_bytes());
    h[28..32].copy_from_slice(&f.focus.to_le_bytes());
    h[32..40].copy_from_slice(&f.time.to_le_bytes());
    h
}

/// Camera2's colour filter code (SENSOR_INFO_COLOR_FILTER_ARRANGEMENT: 0 RGGB, 1 GRBG, 2 GBRG, 3 BGGR) for the driver's 2 x 2 cell codes, None for a cell no Bayer arrangement has.
pub fn bayer_pattern(cfa: u8) -> Option<u32> {
    let cell = [cfa & 3, (cfa >> 2) & 3, (cfa >> 4) & 3, (cfa >> 6) & 3];
    match cell {
        [0, 1, 1, 2] => Some(0),
        [1, 0, 2, 1] => Some(1),
        [1, 2, 0, 1] => Some(2),
        [2, 1, 1, 0] => Some(3),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_view_and_a_map_read_back() {
        // The driver's OPEN reply with the view (payloads/camera `VIEW_REPLY`).
        let mut r = [0u8; VIEW_REPLY];
        r[1..33].copy_from_slice(&[7u8; 32]);
        r[33] = 4;
        r[34] = FORMAT_RAW10;
        r[36..38].copy_from_slice(&4080u16.to_le_bytes());
        r[38..40].copy_from_slice(&3072u16.to_le_bytes());
        r[40..44].copy_from_slice(&0x1400u32.to_le_bytes());
        r[44..48].copy_from_slice(&(1u32 << 24).to_le_bytes());
        let v = parse_view(&r).unwrap();
        assert_eq!((v.token, v.buffers, v.format, v.width, v.height, v.line, v.buffer, v.cached), ([7; 32], 4, FORMAT_RAW10, 4080, 3072, 0x1400, 1 << 24, false));
        assert!(parse_view(&r[..1]).is_none());
        // The 64-byte reply (a mode block, or write-back asked): 1 at 53 when the view is write-back.
        let mut m = [0u8; VIEW_REPLY_MODE];
        m[..VIEW_REPLY].copy_from_slice(&r);
        assert!(!parse_view(&m).unwrap().cached);
        m[53] = 1;
        assert!(parse_view(&m).unwrap().cached);
        // A MAP's header (payloads/camera `header` at bin 1), with the phase-detect rows' place and count.
        let f = FrameHeader { count: 9, width: 4080, height: 3072, bin: 1, cfa: 0x49, black: 64, white: 1023, exposure_ns: 1 << 26, gain: GAIN_UNITY, focus: 0x3800, time: 5, cfa_period: 2 };
        let mut h = frame_header(&f);
        h[40] = 2;
        h[48..56].copy_from_slice(&(2u64 << 24).to_le_bytes());
        h[56..60].copy_from_slice(&0xF00000u32.to_le_bytes());
        h[60..62].copy_from_slice(&768u16.to_le_bytes());
        let m = parse_map(&h).unwrap();
        assert_eq!((m.frame, m.buffer, m.offset, m.pd_offset, m.pd_rows), (f, 2, 2 << 24, 0xF00000, 768));
    }

    #[test]
    fn slits_read_back_and_keep_to_the_newest_half() {
        let mut r = [0u8; 64];
        for (k, v) in [300u64, 256, 327680, 64, 5120, 4080, 0, 1].iter().enumerate() {
            r[8 * k..8 * k + 8].copy_from_slice(&v.to_le_bytes());
        }
        let s = parse_slits(&r).unwrap();
        assert_eq!(s, Slits { newest: 300, ring: 256, buffer: 327680, rows: 64, line: 5120, width: 4080 });
        // Behind by more than half the ring: from the oldest of the newest 128.
        assert_eq!(slits_to_take(10, &s), 173..=300);
        // Close behind: from the one after the last taken.
        assert_eq!(slits_to_take(290, &s), 291..=300);
        // Early in a run, the newest under half the ring.
        assert_eq!(slits_to_take(0, &Slits { newest: 5, ..s }), 1..=5);
        // Nothing new.
        assert!(slits_to_take(300, &s).is_empty());
        let b = slit_block(SLIT_ROWS, 0);
        assert_eq!((b[0], u16::from_le_bytes([b[1], b[2]]), b[3..].iter().all(|&x| x == 0)), (KIND_SLIT, 64, true));
    }

    #[test]
    fn raw10_unpacks() {
        // Samples 0, 1023, 512, 3: high bytes 0, 255, 128, 0; low bits 0, 3, 0, 3 (low byte 0b11_00_11_00).
        let line = [0u8, 255, 128, 0, 0b1100_1100];
        let mut px = [0u16; 4];
        unpack_raw10(&line, &mut px);
        assert_eq!(px, [0, 1023, 512, 3]);
    }

    #[test]
    fn the_pro_main_cfa_is_gbrg() {
        // husky's main: G B / R G, G#49 (docs/CAMERA.md).
        assert_eq!(bayer_pattern(0x49), Some(2));
        assert_eq!(bayer_pattern(0b10_01_01_00), Some(0));
        assert_eq!(bayer_pattern(0), None);
    }

    #[test]
    fn a_frame_reads_back() {
        let f = FrameHeader { count: 7, width: 4, height: 2, bin: 2, cfa: 0b01_00_10_01, black: 64, white: 1023, exposure_ns: 1 << 26, gain: GAIN_UNITY, focus: 0x3800, time: -5, cfa_period: 4 };
        let samples: [u16; 8] = [1, 2, 3, 4, 5, 6, 7, 1023];
        let mut r = frame_header(&f).to_vec();
        for s in &samples {
            r.extend_from_slice(&s.to_le_bytes());
        }
        let g = parse_frame(&r).unwrap();
        assert_eq!((g.count, g.width, g.height, g.bin, g.cfa, g.black, g.white, g.exposure_ns, g.gain, g.focus, g.time), (7, 4, 2, 2, f.cfa, 64, 1023, 1 << 26, GAIN_UNITY, 0x3800, -5));
        assert!(g.quad());
        assert_eq!(&r[FRAME_HEADER..], &samples.iter().flat_map(|s| s.to_le_bytes()).collect::<Vec<u8>>()[..]);
        assert!(parse_frame(&r[..r.len() - 1]).is_none());
    }
}
/// The laser ranger's session (docs/CAMERA.md "The laser ranger"): RANGE_OPEN `[14][hz][integration]` answers `[0][generation]` (hz 0: ready, booted and asleep, a read on each frame asked; 1 to 15 a second); RANGE_FRAME `[15][after u32 LE][generation]` answers the newest frame past `after` (`RANGE_REPLY` bytes: status, its count, the die's temperature, the zones, then each zone); RANGE_CLOSE `[16][generation]`.
pub const OP_RANGE_OPEN: u8 = 14;
pub const OP_RANGE_FRAME: u8 = 15;
pub const OP_RANGE_CLOSE: u8 = 16;
/// The most zones a frame has (8 x 8), and a RANGE_FRAME reply's length: status, count (u32), temperature, zones, then each zone's distance (i16, mm), status, sigma (u16, mm), reflectance (u8, percent) and signal (u16, kcps a SPAD).
pub const RANGE_ZONES: usize = 64;
pub const RANGE_REPLY: usize = 5 + 2 + 8 * RANGE_ZONES;
