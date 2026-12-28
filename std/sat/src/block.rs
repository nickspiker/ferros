//! A cell's block: every scan of one cell in one span of the day as one AV1 stream, the scans coded against each other (owner, 2026-12-26: "a two hour keyframe ... encode/decode what we need with the video compress"; a trial).
//!
//! - **The document** (`build`, `parse`): a VSF section `sat_block` naming the bird, the picture, the cell (its depth and world cell) and the tone, each scan's start (Eagle time) in the order of the stream's frames, the stream under VSF's code for AV1 (`v`, code `a`), and which texels hold a value.
//! - **The stream**: one picture a scan and one key frame, the block's first; the others are coded against their neighbours in whatever order the encoder picks, and come back in the scans' order. A picture is the cell's texels as they lie in memory, 2 x `TEX` wide and `TEX` tall, a texel's two triangles side by side, so neighbours in the picture are neighbours on the ground (measured 2026-12-26: a sixth smaller than the two triangle sets stacked).
//! - **The channels** travel as they are, each at full size, with no colour transform between them: AV1's identity matrix (4:4:4), whose planes are green, blue, red in that order. A cell's channels are three band values, not a colour, and the cells keep them apart the same way.
//! - **No value** (a cell's byte 0) cannot survive a lossy stream, so the document says which texels hold one: no `mask` when every texel of every scan does, one mask when the scans all lack the same texels, else one a scan. A texel that holds a value comes back as 1 at least.
//!
//! `encode` (feature `encode`, rav1e) is the host's; `decode` (rav1d) is the host's and the device's.

use mahere_tiles::{CellKey, ImgCell, TEX, TRI};
use vsf::VsfType;

/// A picture's width and height: a cell's texels as they lie in memory.
pub const WIDE: usize = 2 * TEX;
pub const TALL: usize = TEX;

/// A cell's block read back: the cell, and each scan's start with the cell as that scan had it.
pub struct Block {
    pub key: CellKey,
    pub scans: Vec<(VsfType, ImgCell)>,
}

/// The block's document from its cell, its scans oldest first and their stream (`encode`).
#[cfg(feature = "encode")]
pub fn build(bird: usize, picture: crate::Picture, key: CellKey, scans: &[(VsfType, &ImgCell)], quantizer: usize, speed: u8) -> Result<Vec<u8>, String> {
    let tone = scans.first().ok_or("a block of no scans")?.1.tone;
    if scans.iter().any(|(_, c)| c.tone != tone) {
        return Err("a block's scans are of more than one tone".into());
    }
    let cells: Vec<&ImgCell> = scans.iter().map(|(_, c)| *c).collect();
    let stream = encode(&cells, quantizer, speed)?;
    // Which texels hold a value, a scan: all three channels, as the paint asks.
    let held = |c: &ImgCell| -> Vec<u8> { (0..TRI).map(|i| (c.red[i] != 0 && c.green[i] != 0 && c.blue[i] != 0) as u8).collect() };
    let masks: Vec<Vec<u8>> = cells.iter().map(|c| held(c)).collect();
    let masks: Vec<Vec<u8>> = if masks.iter().all(|m| m.iter().all(|&b| b == 1)) {
        Vec::new()
    } else if masks.iter().all(|m| *m == masks[0]) {
        vec![masks[0].clone()]
    } else {
        masks
    };
    let mut s = vsf::VsfSection::new("sat_block");
    s.add_field("bird", VsfType::u(bird, false));
    s.add_field("picture", VsfType::u(picture as usize, false));
    s.add_field("depth", VsfType::u(key.depth as usize, false));
    s.add_field("cell", VsfType::wm(vsf::types::WorldCell::from_raw(key.raw())));
    s.add_field("tone", VsfType::u(tone as usize, false));
    s.add_field_multi("starts", scans.iter().map(|(t, _)| t.clone()).collect());
    s.add_field("stream", VsfType::v(b'a', stream));
    if !masks.is_empty() {
        s.add_field_multi("mask", masks.iter().map(|m| VsfType::p(vsf::types::BitPackedTensor::pack(1, vec![TRI], m))).collect());
    }
    vsf::VsfBuilder::new().add_section_direct(s).build().map_err(|e| format!("block: {e:?}"))
}

/// The starts of the scans a block's document holds, oldest first, with nothing decoded: for a baker to see what an earlier run made.
pub fn starts(doc: &[u8]) -> Option<Vec<VsfType>> {
    let starts = mahere_tiles::section_fields(doc, "sat_block")?.get("starts")?.clone();
    starts.iter().all(|s| matches!(s, VsfType::e(_))).then_some(starts)
}

/// The block from its document, checked to be the one asked for (its bird, its picture and its cell); None for anything else, a stream that does not decode to as many pictures as it names scans included.
pub fn parse(doc: &[u8], bird: usize, picture: crate::Picture, key: CellKey) -> Option<Block> {
    let fields = mahere_tiles::section_fields(doc, "sat_block")?;
    let number = |n: &str| match fields.get(n)?.first()? {
        VsfType::u(v, _) => Some(*v),
        VsfType::u3(v) => Some(*v as usize),
        VsfType::u4(v) => Some(*v as usize),
        _ => None,
    };
    let VsfType::wm(cell) = fields.get("cell")?.first()? else { return None };
    // WHY the depth's bound: it is a server's number, and a cell's prefix is a shift by twice it; Mahere's cells end at depth 30. The key's own depth is within it, so one equal to it is too.
    if number("bird")? != bird || number("picture")? != picture as usize || number("depth")? != key.depth as usize || cell.raw() >> (60 - 2 * key.depth as u32) != key.prefix {
        return None;
    }
    let tone = u8::try_from(number("tone")?).ok()?;
    let starts = fields.get("starts")?;
    if starts.is_empty() || !starts.iter().all(|s| matches!(s, VsfType::e(_))) {
        return None;
    }
    let VsfType::v(b'a', stream) = fields.get("stream")?.first()? else { return None };
    // No mask, one for every scan, or one a scan; each a bit a texel.
    let masks: Vec<Vec<u8>> = match fields.get("mask") {
        None => Vec::new(),
        Some(ms) => ms
            .iter()
            .map(|m| match m {
                VsfType::p(t) if t.bit_depth == 1 && t.shape == [TRI] => Some(t.unpack().into_u64().into_iter().map(|b| b as u8).collect()),
                _ => None,
            })
            .collect::<Option<_>>()?,
    };
    if masks.len() > 1 && masks.len() != starts.len() {
        return None;
    }
    let pictures = decode(stream, starts.len())?;
    let scans = starts
        .iter()
        .zip(pictures)
        .enumerate()
        .map(|(n, (start, [green, blue, red]))| {
            let mut c = ImgCell::new();
            c.tone = tone;
            let mask = match masks.len() {
                0 => None,
                1 => Some(&masks[0]),
                _ => Some(&masks[n]),
            };
            for i in 0..TRI {
                if mask.is_none_or(|m| m[i] != 0) {
                    // WHY at least 1: 0 is a cell's word for no value, and a lossy stream may bring a dark texel that holds one back as 0.
                    (c.red[i], c.green[i], c.blue[i]) = (red[i].max(1), green[i].max(1), blue[i].max(1));
                }
            }
            (start.clone(), c)
        })
        .collect();
    Some(Block { key, scans })
}

/// The cells of one block, oldest first, as one stream: one key frame and the rest coded against their neighbours, the planes green, blue, red (AV1's identity matrix).
#[cfg(feature = "encode")]
pub fn encode(cells: &[&ImgCell], quantizer: usize, speed: u8) -> Result<Vec<u8>, String> {
    use rav1e::prelude::*;
    let cfg = EncoderConfig {
        width: WIDE,
        height: TALL,
        bit_depth: 8,
        chroma_sampling: ChromaSampling::Cs444,
        pixel_range: PixelRange::Full,
        color_description: Some(ColorDescription { color_primaries: ColorPrimaries::Unspecified, transfer_characteristics: TransferCharacteristics::Unspecified, matrix_coefficients: MatrixCoefficients::Identity }),
        still_picture: false,
        // One key frame, the block's first: no other is asked for or allowed inside it.
        min_key_frame_interval: cells.len() as u64,
        max_key_frame_interval: cells.len() as u64,
        // The encoder may code the pictures out of their order and against later ones; the decoder hands them back in order. Measured on the trial day, 2026-12-26: a block a third smaller than with each picture coded against earlier ones only.
        low_latency: false,
        time_base: Rational::new(1, 1),
        speed_settings: SpeedSettings::from_preset(speed),
        quantizer,
        min_quantizer: 0,
        ..Default::default()
    };
    let mut ctx: Context<u8> = Config::new().with_encoder_config(cfg).with_threads(1).new_context().map_err(|e| format!("av1: rav1e context: {e}"))?;
    for cell in cells {
        let mut frame = ctx.new_frame();
        for (p, plane) in [&cell.green, &cell.blue, &cell.red].into_iter().enumerate() {
            frame.planes[p].copy_from_raw_u8(plane, WIDE, 1);
        }
        ctx.send_frame(frame).map_err(|e| format!("av1: send_frame: {e}"))?;
    }
    ctx.flush();
    let mut out = Vec::new();
    loop {
        match ctx.receive_packet() {
            Ok(packet) => out.extend_from_slice(&packet.data),
            Err(EncoderStatus::LimitReached) => break,
            Err(EncoderStatus::Encoded | EncoderStatus::NeedMoreData) => continue,
            Err(e) => return Err(format!("av1: encoding: {e:?}")),
        }
    }
    Ok(out)
}

/// rav1e's speed preset for a block unless the baker names another: 10, the fastest of its 0 to 10.
/// Measured on six hours of a view's cells, two pictures, 544 blocks (2026-12-27): 6 took 1187 thread-seconds for 25.49 MB, 8 took 917 for 25.42 MB, 9 took 720 for 25.61 MB and 10 took 411 for 26.57 MB, so a third of the work for a twenty-fourth more bytes.
#[cfg(feature = "encode")]
pub const SPEED: u8 = 10;

/// The sequence header the baker's encoder writes for a block, its 13 bytes whole: profile 1 (4:4:4), 8 bits, `WIDE` by `TALL` at most (511 and 255 in 9 and 8 bits), one operating point, no timing or decoder model, no frame numbers, 64 by 64 superblocks, no screen content tools (so no palette and no copy within a frame), no warped motion, no superresolution, the identity matrix at full range, no film grain.
/// Two forms, one bit apart: loop restoration off, as rav1e's speed 10 writes it (`SPEED`), and on, as its slower presets do.
/// Read out of every block of two bakes, 9756 documents (2026-12-28): no other form among them.
const SEQUENCES: [[u8; 13]; 2] = [[0x20, 0x00, 0x00, 0xFA, 0x1F, 0xFF, 0xFE, 0x21, 0x0A, 0x90, 0x20, 0x20, 0x0D], [0x20, 0x00, 0x00, 0xFA, 0x1F, 0xFF, 0xFE, 0x21, 0x0A, 0xD0, 0x20, 0x20, 0x0D]];

/// Whether a stream is of the one shape the baker makes, judged before the decoder reads a byte of it (owner, 2026-12-28, of a key for the feed held by a rented machine: "Right. the decoder", and of refusing what we would not have made: "Yup").
/// A stream is signed data, but the signer's key may be stolen, and the decoder is the largest thing a stolen key could reach: what is refused here, the decoder's seldom-run paths, is where a decoder's faults have been found.
/// Admitted, a stream is:
/// - units of four kinds only, each with its size and no extension (the header bytes G#12, G#0A, G#1A, G#32): a temporal delimiter, the sequence header, a frame header, a frame; nothing of metadata, tile lists, padding or layers; the sizes cover the stream to its last byte;
/// - a delimiter first, empty as every delimiter is, then the sequence header, one of `SEQUENCES` to the byte, and no other sequence header after;
/// - every frame header a show of a frame already decoded, nothing else (its first bit);
/// - the first frame a shown key frame and no other key frame; every other an inter frame; none intra-only, none a switch frame; none with a size of its own (`frame_size_override_flag` 0), so every frame, shown or not, is `WIDE` by `TALL` and no reference is ever scaled;
/// - exactly `scans` pictures shown.
/// The bits read of a frame are its header's first eight at most, laid out as the pinned sequence header fixes them (no frame numbers, no decoder model, the screen content choice forced off): `show_existing_frame`, `frame_type` (2), `show_frame`, then `showable_frame` where it is not shown, `error_resilient_mode` but for a shown key frame, `disable_cdf_update`, `frame_size_override_flag`.
fn admit(stream: &[u8], scans: usize) -> bool {
    let (mut at, mut units, mut frames, mut shown) = (0usize, 0usize, 0usize, 0usize);
    while at < stream.len() {
        let head = stream[at];
        at += 1;
        // The unit's size, LEB128: four bytes at most (2^28, past any block), so the shift below stays inside the word.
        let (mut size, mut shift) = (0usize, 0);
        loop {
            // WHY the `get`, here and below: the stream is a server's bytes, and a size or a unit cut short must refuse, not panic.
            let Some(&b) = stream.get(at) else { return false };
            at += 1;
            size |= ((b & 0x7F) as usize) << shift;
            shift += 7;
            if b & 0x80 == 0 {
                break;
            }
            if shift == 28 {
                return false;
            }
        }
        let Some(body) = stream.get(at..at + size) else { return false };
        at += size;
        let ok = match (head, units) {
            (0x12, _) => body.is_empty(),
            (0x0A, 1) => SEQUENCES.iter().any(|s| s == body),
            (0x1A, 2..) => {
                shown += 1;
                body.first().is_some_and(|b| b & 0x80 != 0)
            }
            (0x32, 2..) => {
                let Some(&b) = body.first() else { return false };
                let bit = |n: u32| b >> (7 - n) & 1;
                let (existing, kind, show) = (bit(0), bit(1) << 1 | bit(2), bit(3));
                frames += 1;
                shown += show as usize;
                // Where the size override lies: after `disable_cdf_update`, which follows `error_resilient_mode` (absent in a shown key frame), which follows `showable_frame` (present where the frame is not shown).
                let over = match (kind, show) {
                    (0, 1) => bit(5),
                    (1, 1) => bit(6),
                    (1, _) => bit(7),
                    _ => 1,
                };
                existing == 0 && (kind == 0) == (frames == 1) && over == 0
            }
            _ => false,
        };
        if !ok {
            return false;
        }
        units += 1;
    }
    frames >= 1 && shown == scans
}

/// A block's stream back to its pictures, each its three planes (green, blue, red) of `TRI` bytes; None unless it is of the baker's shape (`admit`) and holds exactly `scans` pictures, every one 8 bits, 4:4:4, `WIDE` by `TALL`.
pub fn decode(stream: &[u8], scans: usize) -> Option<Vec<[Vec<u8>; 3]>> {
    if !admit(stream, scans) {
        return None;
    }
    decode_any(stream, scans)
}

/// `decode` with no look at the stream's shape first: the decoder alone, for the fuzzing that tells what `admit` keeps from it (tools/sat-fuzz).
#[cfg(feature = "fuzz")]
pub fn decode_unadmitted(stream: &[u8], scans: usize) -> Option<Vec<[Vec<u8>; 3]>> {
    decode_any(stream, scans)
}

/// Whether `decode` would hand a stream to the decoder, for the same.
#[cfg(feature = "fuzz")]
pub fn admits(stream: &[u8], scans: usize) -> bool {
    admit(stream, scans)
}

fn decode_any(stream: &[u8], scans: usize) -> Option<Vec<[Vec<u8>; 3]>> {
    use core::ptr::NonNull;
    use rav1d::include::dav1d::data::Dav1dData;
    use rav1d::include::dav1d::dav1d::{Dav1dContext, Dav1dSettings};
    use rav1d::include::dav1d::headers::DAV1D_PIXEL_LAYOUT_I444;
    use rav1d::include::dav1d::picture::Dav1dPicture;
    use rav1d::src::lib::{dav1d_close, dav1d_data_create, dav1d_data_unref, dav1d_default_settings, dav1d_get_picture, dav1d_open, dav1d_picture_unref, dav1d_send_data};
    // rav1d answers with a negated errno, the host's own; again is 11 on Linux and on ferros (the fork's libc arm).
    const AGAIN: i32 = -11;
    let mut settings = core::mem::MaybeUninit::<Dav1dSettings>::uninit();
    // SAFETY: the pointer is to this frame's own settings, which the call fills whole.
    unsafe { dav1d_default_settings(NonNull::new(settings.as_mut_ptr()).unwrap()) };
    let mut settings = unsafe { settings.assume_init() };
    // One thread and no frame held back: a block is a dozen small pictures, and each is handed out as it is decoded.
    settings.n_threads = 1;
    settings.max_frame_delay = 1;
    // A stream that names a larger picture than a cell's is refused before its planes are made.
    settings.frame_size_limit = (WIDE * TALL) as u32;
    let mut ctx: Option<Dav1dContext> = None;
    // SAFETY: both pointers are to this frame's own values, alive for the call.
    if unsafe { dav1d_open(NonNull::new(&mut ctx as *mut _), NonNull::new(&settings as *const _ as *mut _)) }.0 < 0 {
        return None;
    }
    let ctx = ctx?;
    let mut d = Dav1dData::default();
    // SAFETY: rav1d makes a buffer of the stream's length and gives its start, or null.
    let data = unsafe { dav1d_data_create(NonNull::new(&mut d), stream.len()) };
    if data.is_null() {
        unsafe { dav1d_close(NonNull::new(&mut Some(ctx) as *mut _)) };
        return None;
    }
    // SAFETY: `data` is `stream.len()` bytes rav1d just made, apart from `stream`.
    unsafe { core::ptr::copy_nonoverlapping(stream.as_ptr(), data, stream.len()) };
    let mut out: Vec<[Vec<u8>; 3]> = Vec::new();
    let mut whole = true;
    // Each round sends what is left and takes one picture; a round that neither takes the stream further nor gives a picture ends it, so a stream that holds too few pictures cannot spin.
    loop {
        let before = d.sz;
        if d.sz > 0 {
            // SAFETY: the context is open and `d` is the data rav1d made above.
            let sent = unsafe { dav1d_send_data(Some(ctx), NonNull::new(&mut d)) };
            if sent.0 < 0 && sent.0 != AGAIN {
                whole = false;
                break;
            }
        }
        let mut pic = Dav1dPicture::default();
        // SAFETY: the context is open and `pic` is this round's own.
        let got = unsafe { dav1d_get_picture(Some(ctx), NonNull::new(&mut pic)) };
        if got.0 == AGAIN {
            // No picture yet: more of the stream next round, or its end.
            if d.sz == before {
                break;
            }
            continue;
        }
        if got.0 != 0 {
            whole = false;
            break;
        }
        let fits = pic.p.w as usize == WIDE && pic.p.h as usize == TALL && pic.p.bpc == 8 && pic.p.layout == DAV1D_PIXEL_LAYOUT_I444 && out.len() < scans;
        let planes: Option<Vec<Vec<u8>>> = if fits {
            (0..3)
                .map(|p| {
                    let ptr = pic.data[p]?.as_ptr() as *const u8;
                    let stride = pic.stride[(p != 0) as usize] as usize;
                    let mut plane = Vec::with_capacity(TRI);
                    for y in 0..TALL {
                        // SAFETY: an 8-bit 4:4:4 picture of the checked width and height holds `TALL` rows of `stride` bytes a plane, each at least `WIDE` samples.
                        plane.extend_from_slice(unsafe { core::slice::from_raw_parts(ptr.add(y * stride), WIDE) });
                    }
                    Some(plane)
                })
                .collect()
        } else {
            None
        };
        // SAFETY: `pic` holds the picture rav1d just gave.
        unsafe { dav1d_picture_unref(NonNull::new(&mut pic)) };
        match planes.and_then(|p| <[Vec<u8>; 3]>::try_from(p).ok()) {
            Some(p) => out.push(p),
            None => {
                whole = false;
                break;
            }
        }
    }
    // SAFETY: the data and the context are the ones made above, released once.
    unsafe {
        dav1d_data_unref(NonNull::new(&mut d));
        dav1d_close(NonNull::new(&mut Some(ctx) as *mut _));
    }
    (whole && out.len() == scans).then_some(out)
}

#[cfg(all(test, feature = "encode"))]
mod tests {
    use super::*;

    /// A block of smooth scans that drift comes back with every scan, each texel near what went in, a texel with no value still none and one with a value never 0.
    #[test]
    fn block_round_trip() {
        let key = CellKey { depth: 2, prefix: 5 };
        let scan = |n: usize| {
            let mut c = ImgCell::new();
            for i in 0..TRI {
                let (x, y) = ((i % WIDE + 3 * n) as f32, (i / WIDE) as f32);
                // The first rows hold no value, as a cell at the disc's edge.
                if i / WIDE >= 16 {
                    c.red[i] = (128. + 100. * (x / 40.).sin() * (y / 30.).cos()) as u8;
                    c.green[i] = (128. + 100. * (x / 55.).cos()) as u8;
                    c.blue[i] = (1. + 2. * (y / 20.).sin().abs()) as u8;
                }
            }
            c
        };
        let cells: Vec<ImgCell> = (0..4).map(scan).collect();
        let starts: Vec<VsfType> = (0..4).map(|n| VsfType::e(vsf::EagleTime::from_seconds_f64(1.8e9 + 600. * n as f64).et_type().clone())).collect();
        let scans: Vec<(VsfType, &ImgCell)> = starts.iter().cloned().zip(&cells).collect();
        let doc = build(18, crate::Picture::Emitted, key, &scans, 60, SPEED).unwrap();
        assert!(parse(&doc, 19, crate::Picture::Emitted, key).is_none());
        assert!(parse(&doc, 18, crate::Picture::Emitted, CellKey { depth: 2, prefix: 6 }).is_none());
        let block = parse(&doc, 18, crate::Picture::Emitted, key).unwrap();
        assert_eq!(block.scans.len(), 4);
        for ((start, got), (want_start, want)) in block.scans.iter().zip(&scans) {
            assert!(start == want_start);
            let mut worst = 0i32;
            for i in 0..TRI {
                assert_eq!(got.red[i] == 0, want.red[i] == 0);
                assert_eq!(got.blue[i] == 0, want.blue[i] == 0);
                worst = worst.max((got.red[i] as i32 - want.red[i] as i32).abs()).max((got.green[i] as i32 - want.green[i] as i32).abs());
            }
            assert!(worst < 24, "a texel came back {worst} codes off");
        }
        // The four scans in one stream weigh less than four times the first alone.
        let one = build(18, crate::Picture::Emitted, key, &scans[..1], 60, SPEED).unwrap();
        assert!(doc.len() < 4 * one.len());
    }

    /// What the encoder writes is admitted at the baker's speed and at a slower one, for one scan and for several; and a stream changed in any of the ways `admit` names is refused before the decoder.
    #[test]
    fn only_the_baker_s_shape_is_admitted() {
        let mut c = ImgCell::new();
        for i in 0..TRI {
            (c.red[i], c.green[i], c.blue[i]) = ((i % 251) as u8 | 1, (i / WIDE) as u8 | 1, 77);
        }
        for speed in [SPEED, 6] {
            for n in [1, 2, 5, 12] {
                let stream = encode(&vec![&c; n], 80, speed).unwrap();
                assert!(admit(&stream, n), "speed {speed}, {n} scans");
                assert!(!admit(&stream, n + 1));
            }
        }
        let stream = encode(&[&c, &c, &c], 80, SPEED).unwrap();
        assert!(decode(&stream, 3).is_some());
        // The sequence header's place: after the delimiter's two bytes and its own two.
        assert_eq!(stream[..4], [0x12, 0x00, 0x0A, 13]);
        let changed = |f: &dyn Fn(&mut Vec<u8>)| {
            let mut s = stream.clone();
            f(&mut s);
            assert!(!admit(&s, 3));
            assert!(decode(&s, 3).is_none());
        };
        // Superresolution on, film grain on, a larger picture, 10 bits.
        changed(&|s| s[4 + 8] |= 1);
        changed(&|s| s[4 + 12] |= 2);
        changed(&|s| s[4 + 4] ^= 0x10);
        changed(&|s| s[4 + 9] |= 0x20);
        // The key frame with a size of its own; a second sequence header; a unit of metadata; a unit with an extension; a size past the end; the last byte gone.
        // The key frame's first byte lies past its unit's head and its size, which runs while a byte's top bit is set.
        let key = 18 + stream[18..].iter().position(|b| b & 0x80 == 0).unwrap() + 1;
        changed(&|s| s[key] |= 0x04);
        changed(&|s| { let seq = s[2..17].to_vec(); s.extend_from_slice(&seq) });
        changed(&|s| s.extend_from_slice(&[0x2A, 0x01, 0x00]));
        changed(&|s| s[0] |= 4);
        changed(&|s| s.extend_from_slice(&[0x32, 0x7F]));
        changed(&|s| { s.pop(); });
        assert_eq!(stream[17], 0x32, "the key frame follows the sequence header");
    }
}

