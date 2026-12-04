//! A camera held (docs/CAMERA.md "The endpoint", "The view", "The ring drained"): the open, each frame read in place with every plane it carries, the manual controls, the close; or the slit ring, drained. Everything here calls the kernel, so it builds on ferros alone; the bytes it speaks are `wire`'s, tested on the host. The shape is Lumis's camera thread's, as it ran on the Pro (std/lumis main.rs `open`, `Source::next`, `close_camera`), made the holder's own.
//! No automation: a plane is handed over as the driver gives it, and the app decides what to do with it (the owner, 2026-11-30).

use crate::list::{parse_list, Camera};
use crate::wire::*;
use core::marker::PhantomData;

/// The camera endpoint, as one grant of this process.
#[derive(Clone, Copy)]
pub struct Endpoint {
    cap: u64,
}

/// Why an open was refused.
#[derive(Debug)]
pub enum Refused {
    /// The driver answered, with a reason in words (no such camera, another holder, a format the holder does not read, the view's token refused).
    Why(String),
    /// A slit ring was asked and the driver gave none (a driver from before the slit, or a camera without one): whole frames are the fallback.
    NoSlit,
    /// A view was asked and the driver gave none: frames come by copy, or (at 1:1, or paced) not at all.
    NoView,
}

/// How to open a camera.
pub enum Ask {
    /// Whole frames read in place: the readout `Camera::mode` names (0 the binned init's own, `KIND_FULL` the 1:1), with the mode block's other bytes as given (zeros: the readout's own frame and exposure), the view write-back when `cached` (docs/CAMERA.md "A cacheable view": the rows read thru the caches).
    View { block: [u8; MODE_BLOCK], cached: bool },
    /// The binned slit's ring (`rows` across the frame's middle, at frame length `fll` lines, 0 the driver's default), drained by SLITS; asked non-cacheable, as a slit's rows are few and never handed over by a MAP.
    Slits { rows: u16, fll: u16 },
    /// Frames by copy at `bin` (header and samples in each reply; the driver gives none at 1:1).
    Copy { bin: u8 },
    /// The open's message as the caller built it, whole (RAW video's paced open, ferros_clip `Pacing::open_msg`), its frames read in place.
    Message(Vec<u8>),
}

impl Endpoint {
    /// The camera grant in `slot` of this process (a kist's slot 7 when the camera is its first asked right, docs/KISTS.md "The slots").
    pub fn at_slot(slot: u64) -> Endpoint {
        Endpoint { cap: ferros_sys::cap(0, slot) }
    }

    /// One call that fails at once when no driver serves the endpoint: the reply's length, or None.
    fn call(&self, msg: &[u8], reply: &mut [u8]) -> Option<usize> {
        let n = ferros_sys::call_live(self.cap, msg, reply);
        (n != ferros_sys::ERR).then_some(n as usize)
    }

    /// `call`, for the ranger's session (ranger.rs).
    pub(crate) fn call_raw(&self, msg: &[u8], reply: &mut [u8]) -> Option<usize> {
        self.call(msg, reply)
    }

    /// The driver's list: a `Camera` per readout it can stream (none: a device whose cameras ferros does not drive yet), or why it did not answer.
    pub fn list(&self) -> Result<Vec<Camera>, String> {
        // The list is a few KiB (nine readouts on the Pro); 64 KiB leaves room for every camera a device could carry.
        let mut r = vec![0u8; 1 << 16];
        let n = self.call(&[OP_LIST], &mut r).ok_or("the camera driver did not answer the list")?;
        parse_list(&r[..n])
    }

    /// Camera `cam` opened as `ask` says: its stream, or why not.
    pub fn open(&self, cam: &Camera, ask: Ask) -> Result<Stream, Refused> {
        let (msg, slit, copy_bin) = match &ask {
            Ask::View { block, cached } => {
                let mut m = vec![OP_OPEN, cam.id, OPEN_VIEW];
                m.extend_from_slice(block);
                // A readout of its own (the 1:1) is asked by its kind in the block's first byte.
                if cam.mode != 0 {
                    m[3] = cam.mode;
                }
                m.push(if *cached { OPEN_VIEW_CACHED } else { 0 });
                (m, false, None)
            }
            Ask::Slits { rows, fll } => {
                let mut m = vec![OP_OPEN, cam.id, OPEN_VIEW];
                m.extend_from_slice(&slit_block(*rows, *fll));
                m.push(0);
                (m, true, None)
            }
            Ask::Copy { bin } => (vec![OP_OPEN, cam.id], false, Some(*bin)),
            Ask::Message(m) => (m.clone(), false, None),
        };
        // An open with a mode block is answered with 64 bytes (the ring's count and the slit's facts after the view's 48).
        let mut r = [0u8; VIEW_REPLY_MODE];
        let n = self.call(&msg, &mut r).ok_or_else(|| Refused::Why("the camera driver did not answer the open".into()))?;
        match r[0] {
            0 => {}
            1 => return Err(Refused::Why("the driver has no such camera".into())),
            2 => return Err(Refused::Why("another kist has this camera open".into())),
            k => return Err(Refused::Why(format!("the driver refused the open ({k})"))),
        }
        let view = match parse_view(&r[..n]) {
            Some(v) if v.format != FORMAT_RAW10 => return Err(Refused::Why(format!("the view's format {} is not one this reads", v.format))),
            Some(v) => Some(v),
            None => None,
        };
        let Some(v) = view else {
            return match copy_bin {
                // A frame's reply: the header and up to 8 MiB of samples (the kernel's REPLY_MAX).
                Some(bin) => Ok(Stream::Copy(CopyStream { ep: *self, bin, buf: vec![0u8; FRAME_HEADER + (1 << 23)] })),
                None if slit => Err(Refused::NoSlit),
                None => Err(Refused::NoView),
            };
        };
        if slit && (n < VIEW_REPLY_MODE || r[52] != 1) {
            return Err(Refused::NoSlit);
        }
        // The view's token stays in this process's memory for the life of the camera: the kernel answers the view's base from it (32 bytes an open).
        let token: &'static [u8; 32] = Box::leak(Box::new(v.token));
        let base = ferros_sys::dma(token.as_ptr() as u64 - ferros_sys::arc_base());
        if base == ferros_sys::ERR {
            return Err(Refused::Why("the view's token was refused".into()));
        }
        if slit {
            let ring = u32::from_le_bytes(r[48..52].try_into().unwrap()) as u64;
            let slits = Slits { newest: 0, ring, buffer: v.buffer, rows: v.height, line: v.line, width: v.width };
            return Ok(Stream::Slits(SlitStream { ep: *self, base: base as usize, slits, after: 0, take: 1..=0, skipped: 0 }));
        }
        Ok(Stream::View(ViewStream { ep: *self, base: base as usize, view: v, held: NONE }))
    }

    /// One manual control (`SET_EXPOSURE` ns, `SET_GAIN` 1024ths, `SET_FOCUS` the actuator's target in the camera's range), taken at the next frame the sensor can: true taken, false outside the range or no driver.
    pub fn set(&self, what: u8, value: u64) -> bool {
        let mut m = [0u8; 10];
        m[0] = OP_SET;
        m[1] = what;
        m[2..].copy_from_slice(&value.to_le_bytes());
        let mut r = [0u8; 4];
        matches!(self.call(&m, &mut r), Some(n) if n >= 1 && r[0] == 0)
    }

    /// The camera's frame held at `period_ns` from its next frame (`SET_FRAME`; 0 lets it go): the period in force (floored to whole lines; status 2: the exposure cut to fit it), or None when refused (outside the readout's range, or a driver from before the hold).
    pub fn hold_frame(&self, period_ns: u64) -> Option<u64> {
        let mut m = [0u8; 10];
        m[0] = OP_SET;
        m[1] = SET_FRAME;
        m[2..].copy_from_slice(&period_ns.to_le_bytes());
        let mut r = [0u8; 17];
        let n = self.call(&m, &mut r)?;
        (n >= 9 && (r[0] == 0 || r[0] == 2)).then(|| u64::from_le_bytes(r[1..9].try_into().unwrap()))
    }

    /// The camera closed: the view taken back (nothing reads a frame after this), the stream stopped, the module down. False when the driver did not answer (it closes when the holder ends).
    pub fn close(&self) -> bool {
        let mut r = [0u8; 4];
        self.call(&[OP_CLOSE], &mut r).is_some()
    }
}

/// A camera open, one of three ways.
pub enum Stream {
    View(ViewStream),
    Copy(CopyStream),
    Slits(SlitStream),
}

/// One plane of a held frame in the view: its rows at `at` in this process, `line` bytes apart, RAW10. Read in place thru the caches when the view is write-back; else copied out of the non-cacheable view a row at a time, 64 bytes a load.
#[derive(Clone, Copy, Debug)]
pub struct Plane {
    at: usize,
    line: usize,
    cached: bool,
    /// Samples across (the row's width), rows down.
    pub width: usize,
    pub rows: usize,
}

impl Plane {
    /// The plane's address in this process (for a reader of its own, or the GPU's view of the camera beside it).
    pub fn address(&self) -> usize {
        self.at
    }

    /// A line's bytes (RAW10, 5 per 4 samples, padded as the driver lays it).
    pub fn line_bytes(&self) -> usize {
        self.line
    }

    /// The view is write-back, so a row may be read in place (`row_bytes`).
    pub fn cached(&self) -> bool {
        self.cached
    }

    /// Row `y`'s RAW10 bytes in place; None when the view is not write-back (a read there must copy: `row`).
    /// The caller keeps `y` under `rows`: a row past the plane is the buffer after it, or past the view.
    pub fn row_bytes(&self, y: usize) -> Option<&[u8]> {
        // SAFETY: row y of the held buffer, `line` bytes inside the view (mapped read-only for the life of the camera, the buffer this process's until the next MAP); nothing writes it while it is held.
        self.cached.then(|| unsafe { std::slice::from_raw_parts((self.at + y * self.line) as *const u8, self.line) })
    }

    /// Row `y` unpacked into `out` (16-bit samples, `out.len()` of them from the row's start).
    pub fn row(&self, y: usize, out: &mut [u16]) {
        let at = self.at + y * self.line;
        if let Some(line) = self.row_bytes(y) {
            unpack_raw10(line, out);
            return;
        }
        // A RAW10 line of the widest readout fits: 8160 samples are 10200 bytes.
        let mut tmp = [0u8; 1 << 14];
        let line = &mut tmp[..self.line];
        copy_from_view(at, line);
        unpack_raw10(line, out);
    }
}

/// `len` bytes from the non-cacheable view at `src` into `dst`, 64 bytes a load (four NEON registers): each load of non-cacheable memory is its own bus transaction, and 8-byte loads were measured at 121 ms a frame against 14.4 ms (docs/CAMERA.md).
fn copy_from_view(src: usize, dst: &mut [u8]) {
    #[cfg(target_arch = "aarch64")]
    for i in 0..dst.len() / 64 {
        // SAFETY: 64 bytes at `src + 64 i` lie inside the view the caller holds (a row of a held buffer, `dst.len()` its line); `dst` has room for them.
        unsafe {
            let v = core::arch::aarch64::vld1q_u8_x4((src + i * 64) as *const u8);
            core::arch::aarch64::vst1q_u8_x4(dst.as_mut_ptr().add(i * 64), v);
        }
    }
    #[cfg(not(target_arch = "aarch64"))]
    unsafe {
        core::ptr::copy_nonoverlapping(src as *const u8, dst.as_mut_ptr(), dst.len())
    };
}

/// A frame held in the view, until the next frame is taken (the borrow): its facts and its planes.
pub struct Frame<'a> {
    pub header: FrameHeader,
    /// The image: `header.width` samples across, `header.height` rows.
    pub image: Plane,
    /// Its phase-detect rows, where the driver gives them (docs/CAMERA.md "Phase detect as data": the Pro's main binned, 768 rows of 2040 pairs, two samples a pair, a pair per Bayer cell across and per four binned rows down).
    pub pd: Option<Plane>,
    /// The frame in the GPU's view of the camera (ferros_sys::gpu `CAMERA_VA` plus its place in the view), for a holder that runs GPU jobs over it.
    pub gpu: u64,
    /// The buffer that holds it (the next take gives it back).
    pub buffer: u8,
    held: PhantomData<&'a mut ViewStream>,
}

/// Whole frames read in place.
pub struct ViewStream {
    ep: Endpoint,
    base: usize,
    pub view: View,
    held: u8,
}

impl ViewStream {
    /// The next frame, the last one's buffer given back: None when the driver gave none (it closed, or ended). A held frame's planes are read until the next call.
    pub fn next(&mut self) -> Option<Frame<'_>> {
        let mut r = [0u8; FRAME_HEADER];
        let n = self.ep.call(&[OP_MAP, self.held], &mut r)?;
        let m = parse_map(&r[..n])?;
        self.held = m.buffer;
        let at = self.base + m.offset;
        let image = Plane { at, line: self.view.line, cached: self.view.cached, width: m.frame.width, rows: m.frame.height };
        // The PD rows are a plane of the image's line in the same buffer, at the driver's place; its width in pairs is the image's cells across (two samples a pair fill the line).
        let pd = (m.pd_rows != 0 && m.pd_offset != 0).then(|| Plane { at: at + m.pd_offset, line: self.view.line, cached: self.view.cached, width: m.frame.width, rows: m.pd_rows });
        Some(Frame { header: m.frame, image, pd, gpu: ferros_sys::gpu::CAMERA_VA + m.offset as u64, buffer: m.buffer, held: PhantomData })
    }

    /// The held buffer given back now, without taking the next frame (`OP_RELEASE`).
    pub fn release(&mut self) {
        if self.held != NONE {
            let mut r = [0u8; 4];
            let _ = self.ep.call(&[OP_RELEASE, self.held], &mut r);
            self.held = NONE;
        }
    }

    pub fn endpoint(&self) -> Endpoint {
        self.ep
    }
}

/// Frames by copy (the preview path of a driver without the view).
pub struct CopyStream {
    ep: Endpoint,
    bin: u8,
    buf: Vec<u8>,
}

impl CopyStream {
    /// The next frame: its header and its samples (16 bits each, little-endian, row by row), None when the driver gave none.
    pub fn next(&mut self) -> Option<(FrameHeader, &[u8])> {
        let n = self.ep.call(&[OP_FRAME, self.bin], &mut self.buf)?;
        let h = parse_frame(&self.buf[..n])?;
        Some((h, &self.buf[FRAME_HEADER..FRAME_HEADER + h.samples_bytes()]))
    }

    pub fn endpoint(&self) -> Endpoint {
        self.ep
    }
}

/// One slit of the ring: its count, the time its exposure ended (Eagle ns), whether it landed where the ring put it, and its rows.
pub struct Slit<'a> {
    pub count: u64,
    pub time: i64,
    pub landed: bool,
    pub plane: Plane,
    record: *const u64,
    held: PhantomData<&'a mut SlitStream>,
}

impl Slit<'_> {
    /// Still this slit, after its rows were read: the record after its rows (count, counter, Eagle ns, landed) reads its count, so the engine did not come round to its buffer meanwhile. A reader counts the ones that were written over and drops their rows.
    pub fn whole(&self) -> bool {
        // SAFETY: the record's first word is inside the slit's buffer of the view (mapped read-only for the life of the open; the driver leaves a slit buffer 64 bytes past its rows for it).
        unsafe { core::ptr::read_volatile(self.record) == self.count }
    }
}

/// The slit ring, drained: slit k in buffer (k - 1) mod the ring; a reader takes the newest half and skips to it when it fell behind (`skipped`).
pub struct SlitStream {
    ep: Endpoint,
    base: usize,
    pub slits: Slits,
    after: u64,
    take: std::ops::RangeInclusive<u64>,
    /// Slits passed over as too old to read safely (the reader behind by more than half the ring).
    pub skipped: u64,
}

impl SlitStream {
    /// The next slit, waiting for the driver when every slit of the last answer was taken: None when the driver gave none (the stream ended, or the camera closed).
    pub fn next(&mut self) -> Option<Slit<'_>> {
        let k = loop {
            if let Some(k) = self.take.next() {
                break k;
            }
            // Every slit of the last answer taken: wait for newer ones. The count crosses as a u32 (SLITS' `after`), 40 days of slits at the main's 1218 a second.
            let mut q = [OP_SLITS, 0, 0, 0, 0];
            q[1..5].copy_from_slice(&(self.after as u32).to_le_bytes());
            let mut r = [0u8; 1 << 6];
            let n = self.ep.call(&q, &mut r)?;
            self.slits = parse_slits(&r[..n])?;
            self.take = slits_to_take(self.after, &self.slits);
            self.skipped += self.take.start() - (self.after + 1);
            self.after = self.slits.newest;
        };
        let s = self.slits;
        let at = self.base + ((k - 1) % s.ring) as usize * s.buffer;
        let record = (at + s.rows * s.line) as *const u64;
        // SAFETY: the record's four words lie inside buffer (k - 1) mod the ring of the view (mapped read-only for the life of the open; the driver leaves a slit buffer 64 bytes past its rows for them).
        let (time, landed) = unsafe { (core::ptr::read_volatile(record.add(2)) as i64, core::ptr::read_volatile(record.add(3)) != 0) };
        Some(Slit { count: k, time, landed, plane: Plane { at, line: s.line, cached: false, width: s.width, rows: s.rows }, record, held: PhantomData })
    }

    pub fn endpoint(&self) -> Endpoint {
        self.ep
    }
}
