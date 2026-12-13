//! Lumis's frames drawn on the GPU (the owner's GPU plan, 2026-11-20: "you render every px all at once thru the gpu when anything within that damage rectangle changes, that's it. Straight shot."; 2026-11-21: the GPU composes full frames): every pixel of a frame a job, straight into one of two surfaces of Lumis's own that fluor's host shows in turn (`FluorApp::own_surface`, a layer's mailbox). The menu is lumis_gpu's `menu_kernel` from its parts (the splash, the slots, the ink lumis_core draws as `ui::draw::set_ink` has it); the camera screen is Lumis's own frame (lumis_core's PixelSurface, drawn here in the block) thru `frame_kernel`, in place of the CPU's present.
//!
//! Lumis's part of the GPU block is its first 2^`UI_LOG` bytes: the queue, the kernels' words, the code table, the slots, the rows, the coverage, the splash, the ink and the camera screen's frame, each on its own place below; the recorder's kernel and frames after it (ferros_clip `gpu::set_base`). The block is grown to that before the queue opens, the two surfaces asked for before it too: a client's memory is its key to the GPU service (ferros_sys `gpu::Stamp::key`), so a block grown later (the recorder's) or a surface asked later is another client, and the queue is opened again for it (`Gpu::run`).

use ferros_sys::gpu::queue::{Job, Queue, E_CAMERA, S_DONE, S_LOST};
use ferros_sys::gpu::{ARENA_VA, PRELOAD_REGS64, PRELOAD_X, SURFACES_PA, SURFACES_VA};
use lumis_gpu::{develop, layers, menu, stack, tiles, Compiled};

/// Lumis's part of the GPU block, 2^26 bytes (64 MiB): the Pro's menu's parts take 29 MiB of it, the camera screen's frame 12 more.
pub const UI_LOG: u32 = 26;
/// The queue at the block's start, 2^1 jobs deep (a frame's job at a time, and the next).
const QUEUE_AT: usize = 0;
const DEPTH_LOG2: u32 = 1;
/// The kernels' words (kernel k at CODE_AT + k 2^CODE_SLOT_LOG: the menu's, the frame's, the stack written and added), the code table, the slots' records (2^10 - 2^6 bytes after the table: two drawings of NUM_SLOTS rows and the empty one fit many times over), each pixel row's slot.
/// From 2^19, past the tile map and under the coverage: seven slots of 2^14 bytes (lumis_gpu `CODE_SLOT_LOG`). Until 0.2.121 they were 2^13 from 2^16, under the table, and the quad develop with the display's tone (8864 bytes) passed its slot: Lumis 0.2.120 panicked at its open on the Pro (2026-12-12).
const CODE_AT: usize = 1 << 19;
const CODE_SLOT_LOG: u32 = lumis_gpu::CODE_SLOT_LOG;
const _: () = assert!(CODE_AT >= TILES_AT + (1 << 12) && CODE_AT + (7 << CODE_SLOT_LOG) <= COVER_AT);
/// The camera's integrator's shared memory (lumis_core `platform::set_shared_place`: its header, its image slots, the slitscan ring) from 2^28, the block grown to 2^29 for it: past the recorder's part (from 2^UI_LOG, the main's 137 MB), so a RAW clip and the stack never meet. The GPU stacks each frame into the plane in progress there (`Gpu::stack`).
pub const INTEGRATOR_AT: usize = 1 << 28;
const CAMERA_LOG: u32 = 29;
const LUT_AT: usize = 1 << 17;
const SLOTS_AT: usize = LUT_AT + (1 << 10);
const SLOTS_MOST: usize = ((1 << 18) - SLOTS_AT) / (menu::RECORD_WORDS * 4);
const ROWS_AT: usize = 1 << 18;
/// The develop kernel's plan (lumis_core ui::fit::FitPlan as its words, lumis_gpu develop::PLAN_WORDS u32) past the rows.
const PLAN_AT: usize = ROWS_AT + (1 << 16);
/// The tile map past the plan (lumis_gpu tiles: a byte a tile of 2^TILE_LOG pixels square, 1 where the controls touch it; `mark_tiles`).
const TILES_AT: usize = PLAN_AT + (1 << 12);
/// The coverage from 2^20, then the splash, the ink and the camera screen's frame, each on a MiB.
const COVER_AT: usize = 1 << 20;

/// Lumis holds the GPU's grants but no GPU service answers (`Gpu::open`): RAW video does not start (the recorder's GPU runs would wait for the service forever), and says why.
pub static NO_SERVICE: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

fn mib(n: usize) -> usize {
    n.div_ceil(1 << 20) << 20
}

/// Which frame a job draws, for its line on the console.
#[derive(Clone, Copy)]
enum Kind {
    Menu = 0,
    Camera = 1,
    Stack = 2,
    StackAdd = 3,
    Develop = 4,
    DevelopQuad = 5,
    Tiles = 6,
}

/// Lumis's GPU: the queue on its part of the block, the two kernels, the two surfaces of Lumis's layer.
pub struct Gpu {
    service: u64,
    block: u64,
    /// The block's CPU address and its size when the queue was opened (a size since is another client).
    base: *mut u8,
    size: u64,
    q: Queue,
    /// Each kernel's handle in the queue and its recording: the menu's, the frame's, the stack written, the stack added.
    kernels: [u32; 7],
    compiled: [Compiled; 7],
    /// The two surfaces, each its base as Lumis's own `dma` of it (what the show names), and the one the next frame goes into.
    surfaces: [u64; 2],
    next: usize,
    /// The frame's size and the parts' places in the block.
    w: usize,
    h: usize,
    bg_at: usize,
    ink_at: usize,
    frame_at: usize,
    /// The splash is in the block (written once a menu).
    bg_written: bool,
    /// The slots as lumis_core gave them (`MainMenu::ink_frame`).
    slots: Vec<lumis_core::ui::draw::Slot>,
    /// The GPU's time of each kind's frames since its last line, counter ticks, and how many.
    ticks: [u64; 7],
    frames: [u64; 7],
    /// The camera screen's damage the pass before drew (rects x0, y0, x1, y1), which the next surface lacks: None, the whole frame (a menu frame, the first pass).
    /// What each surface was last developed with (the plan's words, its source's place, its rows, the image's counter): a pass whose plan is the same develops nothing into it.
    developed: [Option<([u32; develop::PLAN_WORDS], usize, (usize, usize), u64)>; 2],
    drawn: Option<Vec<(usize, usize, usize, usize)>>,
}

// SAFETY: the block is this process's for its life (the kernel never takes a GPU block back); only the UI thread draws into it.
unsafe impl Send for Gpu {}

impl Gpu {
    /// The GPU, when Lumis holds its grants (ferros_clip `ferros::gpu_grants`: a kist's GPU slots, a spawn's --use gpu --dma layers), for a `w` x `h` frame: the block grown to Lumis's part, the surfaces asked for, the queue opened, the kernels recorded and given to it, the code table written. Err: why not, for the console.
    pub fn open(surface: u64, w: usize, h: usize, lut: &[u32; 256]) -> Result<Gpu, String> {
        let (service, block) = ferros_clip::ferros::gpu_grants().ok_or("no GPU grants")?;
        let (service, block) = (crate::sys::cap(service), crate::sys::cap(block));
        // The GPU service running at all, asked live first: the queue's calls (and the recorder's runs) wait for a server, and after a jump from Android ferros starts none, so Lumis sat at its open (the owner, 2026-11-22). A live call fails at once only when the service's process is gone (a busy one is waited for as ever); op 5, the service told this process's memory now, does nothing else before a queue.
        let mut r = [1u8; 2];
        if ferros_sys::call_live(service, &[5, 1], &mut r) == ferros_sys::ERR {
            NO_SERVICE.store(true, core::sync::atomic::Ordering::Relaxed);
            return Err("no GPU service running (ferros starts none after a jump from Android): the menu and the camera screen on the CPU, and no RAW video (its coder is the GPU's)".into());
        }
        let bg_at = COVER_AT + mib(w * h);
        let ink_at = bg_at + mib(w * h * 3);
        let frame_at = ink_at + mib(w * h * 3);
        // The camera screen's layers: the image plane (six bytes a pixel) at frame_at, the controls over black in the ink's MiBs and over white in the splash's (the menu is not shown then; its splash is written again on return, `layers`).
        if frame_at + mib(w * h * 6) > 1 << UI_LOG {
            return Err(format!("a A#{w} x A#{h} frame's parts pass Lumis's 2^A#{UI_LOG} bytes of the block"));
        }
        // The recorder's part after Lumis's: its kernel and frames from 2^UI_LOG.
        ferros_clip::gpu::set_base(1 << UI_LOG);
        let size = ferros_sys::gpu_block_ask(block, UI_LOG).ok_or("the GPU block did not grow")?;
        let mut t = [[0u8; 32]; 2];
        let mut surfaces = [0u64; 2];
        for k in 0..2 {
            surfaces[k] = ferros_sys::surface_ask(surface, &mut t[k]).ok_or("no surface of Lumis's own (at most four a process)")?;
        }
        let base = ferros_sys::dma(block) as *mut u8;
        let compiled = [lumis_gpu::menu_kernel(), lumis_gpu::layers_kernel(), lumis_gpu::stack_kernel(false), lumis_gpu::stack_kernel(true), lumis_gpu::develop_kernel(false), lumis_gpu::develop_kernel(true), lumis_gpu::tiles_kernel()];
        let (q, kernels) = Self::queue(service, block, base, &compiled)?;
        // SAFETY: the table's 2^10 bytes at LUT_AT, under Lumis's 2^UI_LOG of the block.
        unsafe { core::ptr::copy_nonoverlapping(lut.as_ptr() as *const u8, base.add(LUT_AT), 1 << 10) };
        *PLACE.lock().unwrap() = Some((block, base as usize));
        Ok(Gpu { service, block, base, size, q, kernels, compiled, surfaces, next: 0, w, h, bg_at, ink_at, frame_at, bg_written: false, slots: Vec::new(), ticks: [0; 7], frames: [0; 7], drawn: None, developed: [None, None] })
    }

    /// The queue opened on the block as it is now and the kernels' words given to it.
    fn queue(service: u64, block: u64, base: *mut u8, compiled: &[Compiled; 7]) -> Result<(Queue, [u32; 7]), String> {
        let q = Queue::open(service, block, QUEUE_AT, DEPTH_LOG2).map_err(|s| format!("the GPU queue did not open (status G#{s:X})"))?;
        let mut kernels = [0u32; 7];
        for (k, c) in compiled.iter().enumerate() {
            let at = CODE_AT + (k << CODE_SLOT_LOG);
            // A kernel of a few hundred words (8 bytes each) in its 2^CODE_SLOT_LOG bytes.
            assert!(c.words.len() * 8 <= 1 << CODE_SLOT_LOG, "a kernel's words pass their room");
            // SAFETY: the words at their place, in their slot under COVER_AT.
            unsafe { core::ptr::copy_nonoverlapping(c.words.as_ptr() as *const u8, base.add(at), c.words.len() * 8) };
            let preload = PRELOAD_X | if c.regs64 { PRELOAD_REGS64 } else { 0 };
            // A kernel recorded with a workgroup wider than a warp is loaded with it (valhall::ssa `workgroup`; the service then counts a job's grid in such workgroups).
            kernels[k] = if c.wg_log2 > 4 { q.kernel_group(at, c.words.len(), preload, c.wg_log2 as u8, 0, 0, 0).ok_or("the GPU service took no kernel with a workgroup")?.0 } else { q.kernel(at, c.words.len(), preload).ok_or("the GPU service took no kernel")? };
        }
        Ok((q, kernels))
    }

    /// Whether the parts were laid out for a `w` x `h` frame.
    pub fn fits(&self, w: usize, h: usize) -> bool {
        (self.w, self.h) == (w, h)
    }

    /// The camera screen's layers in the block (lumis_core ui::screen::Layers), which `camera` composes from: the image plane (`w` x `h` x 3 u16 at frame_at), the controls over black (the ink's MiBs) and over white (the splash's: the splash is written again at the menu's next frame).
    pub fn layers(&mut self) -> (*mut u16, *mut u8, *mut u8) {
        self.bg_written = false;
        // SAFETY: each part inside Lumis's part of the block (`open` checked).
        unsafe { (self.base.add(self.frame_at) as *mut u16, self.base.add(self.ink_at), self.base.add(self.bg_at)) }
    }

    /// A new menu: its splash written again at the next frame.
    pub fn new_menu(&mut self) {
        self.bg_written = false;
    }

    /// The menu's parts now into the block (`fresh`: it changed since the last frame) and a frame of it drawn whole on the GPU into the next surface: that surface's base, for the show. Err: why not (the frame is then the CPU's).
    pub fn menu(&mut self, m: &mut lumis_core::ui_main_menu::MainMenu, fresh: bool) -> Result<u64, String> {
        let (w, h) = (self.w, self.h);
        if !self.bg_written {
            // SAFETY: the splash's w h 3 bytes at bg_at, its MiBs under ink_at.
            unsafe { core::ptr::copy_nonoverlapping(m.background().as_ptr(), self.base.add(self.bg_at), w * h * 3) };
            self.bg_written = true;
        }
        if fresh {
            // SAFETY: each part at its own place in Lumis's part of the block (`open` checked they fit), none overlapping another.
            let (ink, cover, rows) = unsafe { (core::slice::from_raw_parts_mut(self.base.add(self.ink_at), w * h * 3), core::slice::from_raw_parts_mut(self.base.add(COVER_AT), w * h), core::slice::from_raw_parts_mut(self.base.add(ROWS_AT) as *mut u32, h)) };
            m.ink_frame(ink, cover, rows, &mut self.slots);
            assert!(self.slots.len() < SLOTS_MOST, "the menu's slots pass their room in the block");
            // SAFETY: the records under ROWS_AT (SLOTS_MOST), record 0 the empty one.
            let records = unsafe { core::slice::from_raw_parts_mut(self.base.add(SLOTS_AT) as *mut u32, (self.slots.len() + 1) * menu::RECORD_WORDS) };
            records[..menu::RECORD_WORDS].fill(0);
            for (k, s) in self.slots.iter().enumerate() {
                let r = menu::record(s.x0 as u32, s.y0 as u32, s.x1 as u32, s.y1 as u32, s.big, s.glow, s.ch.map(|c| (c.k, c.f, c.colour)), s.fa);
                records[(k + 1) * menu::RECORD_WORDS..(k + 2) * menu::RECORD_WORDS].copy_from_slice(&r);
            }
        }
        let at = |o: usize| ARENA_VA + o as u64;
        let mut u = [0u64; menu::SLOT_COUNT as usize];
        u[menu::BG as usize] = at(self.bg_at);
        u[menu::INK as usize] = at(self.ink_at);
        u[menu::COVER as usize] = at(COVER_AT);
        u[menu::ROWS as usize] = at(ROWS_AT);
        u[menu::SLOTS as usize] = at(SLOTS_AT);
        u[menu::LUT as usize] = at(LUT_AT);
        u[menu::SIZE as usize] = w as u64 | ((w * h) as u64) << 32;
        u[menu::STRIDE as usize] = w as u64;
        // The menu fills both buffers in turn: the camera screen after it draws them whole, and develops its image into each again (a camera opened after Back starts its image counter over, so a key of the camera before could match).
        self.drawn = None;
        self.developed = [None, None];
        self.run(Kind::Menu, &mut u, (w * h) as u32)
    }

    /// The camera screen into the next surface on the GPU: `plan`, the Average view the pass left to the GPU with its source plane's place in the block, developed straight into the surface first (the whole frame, black outside the image: lumis_gpu `develop_kernel`), then the controls composed over it in place where they lie (the tile map, `mark_tiles`; `tiles_kernel`) over `damage`, the rects the frame changed this pass (None: the whole frame), and the rects the pass before changed (that surface last showed the frame before it: the two buffers take turns). Without a plan (the CPU drew the image into its plane: 1:1, the phase view, a mask view, a frozen frame) the layers kernel composes the plane with the controls over those rects. Each rect its own job, not one box around them all (the Pro, 2026-11-22: the counters at the top and the exposure's progress at the bottom tick every frame, and the box around them was most of the screen). Columns to whole quads of four. The surface's base, for the show.
    pub fn camera(&mut self, damage: Option<&[(usize, usize, usize, usize)]>, plan: Option<(&lumis_core::ui::fit::FitPlan, usize)>) -> Result<u64, String> {
        let whole = [(0, 0, self.w, self.h)];
        let now = damage.unwrap_or(&whole).to_vec();
        let rects: Vec<_> = match self.drawn.take() {
            Some(before) => now.iter().chain(&before).map(|&(x0, y0, x1, y1)| (x0 & !3, y0, (x1 + 3) & !3, y1)).filter(|r| r.2 > r.0 && r.3 > r.1).collect(),
            None => whole.to_vec(),
        };
        self.drawn = Some(now);
        let k = self.next;
        let dst = SURFACES_VA + (self.surfaces[k] - SURFACES_PA);
        let mut rects = rects;
        if let Some((plan, src_at)) = plan {
            // The whole frame on a whole pass (black outside the image, the controls composed over all of it below), else the image's rows alone (the controls outside them stay as the surface holds them); nothing when this surface was last developed with the same plan (a pass with no new image).
            // A surface's first develop is whole too (0.2.99 on the Pro: the second surface kept the menu's pixels outside the image's rows).
            let rows = if damage.is_none() || self.developed[k].is_none() { (0, self.h) } else { (plan.offset_y.min(self.h), (plan.offset_y + (plan.eh as f32 * plan.scale).ceil() as usize).min(self.h)) };
            let words = Self::plan_words(plan);
            let key = (words, src_at, rows, plan.counter);
            let mut done = (0, 0);
            if self.developed[k].as_ref() != Some(&key) {
                self.develop_into(dst, &words, src_at, rows)?;
                self.developed[k] = Some(key);
                done = rows;
                // The rows written again are composed again, whole: the controls that lie in them, in or out of the image.
                if damage.is_some() {
                    rects.push((0, rows.0, self.w, rows.1));
                }
            }
            // The rows under the controls that changed (this pass's and the pass before's, which this surface has not seen) developed again, whatever `developed` says: the tiles kernel composes the controls in place over what the surface holds and leaves a tile they no longer touch as it is, so without this an old label stayed under the new one, and one taken away stayed wherever the develop did not write those rows again (the owner, 2026-12-09, Lumis 0.2.113 on the production Pro: "text stays behind on the buffer"). Outside the image the develop writes black, so a row anywhere is put back.
            let mut spans: Vec<(usize, usize)> = rects.iter().map(|r| (r.1, r.3)).collect();
            spans.sort_unstable();
            let mut merged: Vec<(usize, usize)> = Vec::new();
            for (y0, y1) in spans {
                match merged.last_mut() {
                    // WHY the max: two overlapping spans joined, the union's end is the later of the two (a union, not a bound).
                    Some(m) if y0 <= m.1 => m.1 = m.1.max(y1),
                    _ => merged.push((y0, y1)),
                }
            }
            for &(y0, y1) in &merged {
                if !(done.0 <= y0 && y1 <= done.1) {
                    self.develop_into(dst, &words, src_at, (y0, y1))?;
                }
            }
            // The controls composed over each span whole, once: the develop wrote the span's whole width, so a control in those rows beside the rect that changed was wiped and is put back here (0.2.114 composed only the changed rects, and on the Pro a button sharing their rows was there on one surface and gone on the other: "The butons flicker"); and the spans do not overlap, so no pixel is composed twice in place (the tiles kernel composes over what the surface holds).
            rects = merged.iter().map(|&(y0, y1)| (0, y0, self.w, y1)).collect();
        }
        let at = |o: usize| ARENA_VA + o as u64;
        for (j, &(x0, y0, x1, y1)) in rects.iter().enumerate() {
            let quads = (x1 - x0) / 4 * (y1 - y0);
            let last = j + 1 == rects.len();
            if plan.is_some() {
                let mut u = [0u64; tiles::SLOT_COUNT as usize];
                u[tiles::DST as usize] = dst;
                u[tiles::BLACK as usize] = at(self.ink_at);
                u[tiles::WHITE as usize] = at(self.bg_at);
                u[tiles::TILES as usize] = at(TILES_AT);
                u[tiles::SIZE as usize] = ((x1 - x0) / 4) as u64 | (quads as u64) << 32;
                u[tiles::ORIGIN as usize] = x0 as u64 | (y0 as u64) << 32;
                u[tiles::STRIDE as usize] = self.w as u64 | (self.w as u64) << 32;
                u[tiles::TPR as usize] = self.w.div_ceil(1 << tiles::TILE_LOG) as u64;
                self.exec(Kind::Tiles, &u, quads as u32, last)?;
            } else {
                let mut u = [0u64; layers::SLOT_COUNT as usize];
                u[layers::DST as usize] = dst;
                u[layers::IMG as usize] = at(self.frame_at);
                u[layers::BLACK as usize] = at(self.ink_at);
                u[layers::WHITE as usize] = at(self.bg_at);
                u[layers::SIZE as usize] = ((x1 - x0) / 4) as u64 | (quads as u64) << 32;
                u[layers::ORIGIN as usize] = x0 as u64 | (y0 as u64) << 32;
                u[layers::STRIDE as usize] = self.w as u64 | (self.w as u64) << 32;
                self.exec(Kind::Camera, &u, quads as u32, last)?;
            }
        }
        self.next ^= 1;
        Ok(self.surfaces[k])
    }

    /// A job of `kind`'s kernel with uniforms `u` (its DST, slot 0, set here to the next surface) over `invocations`, waited for: the surface it drew.
    fn run(&mut self, kind: Kind, u: &mut [u64], invocations: u32) -> Result<u64, String> {
        let k = self.next;
        u[0] = SURFACES_VA + (self.surfaces[k] - SURFACES_PA);
        self.exec(kind, u, invocations, true)?;
        self.next ^= 1;
        Ok(self.surfaces[k])
    }

    /// A plan as the develop kernel's words (lumis_gpu develop), the rows left for `develop_into`.
    fn plan_words(plan: &lumis_core::ui::fit::FitPlan) -> [u32; develop::PLAN_WORDS] {
        let mut words = [0u32; develop::PLAN_WORDS];
        words[develop::W] = plan.w as u32;
        words[develop::H] = plan.h as u32;
        words[develop::OFF_X] = plan.offset_x as u32;
        words[develop::OFF_Y] = plan.offset_y as u32;
        words[develop::SCALE] = plan.scale.to_bits();
        words[develop::EW] = plan.ew as u32;
        words[develop::EH] = plan.eh as u32;
        words[develop::AX] = plan.ax.0 as u32 | (plan.ax.1 as u32) << 1;
        words[develop::AXS] = plan.ax.2 as u32;
        words[develop::AY] = plan.ay.0 as u32 | (plan.ay.1 as u32) << 1;
        words[develop::AYS] = plan.ay.2 as u32;
        words[develop::MASK] = !(plan.region as u32 - 1);
        words[develop::RB_SHIFT] = plan.rb_shift;
        words[develop::SRC_W] = plan.src_w as u32;
        words[develop::SRC_H_MASK] = if plan.is_slitscan { plan.src_h as u32 - 1 } else { u32::MAX };
        words[develop::HEAD] = plan.head as u32;
        words[develop::SLIT] = plan.is_slitscan as u32;
        words[develop::BLACK] = plan.black as u32;
        words[develop::CLIP] = plan.clip as u32;
        words[develop::CV] = plan.controls_visible as u32;
        for (k, q) in plan.qm.iter().enumerate() {
            words[develop::QM + k] = q.to_bits();
        }
        for (k, &(dx, dy)) in plan.picks.iter().enumerate() {
            words[develop::PICKS + 2 * k] = dx;
            words[develop::PICKS + 2 * k + 1] = dy;
        }
        words[develop::TONE_R] = plan.tone.0.to_bits();
        words[develop::TONE_K] = plan.tone.1.to_bits();
        words
    }

    /// The Average fit view developed on the GPU straight into the surface at `dst` (lumis_gpu `develop_kernel`; the plan's `words`), its source plane at `src_at` in the block, over `rows` (the first, one past the last); counted as frames of its own kind for the console's line.
    fn develop_into(&mut self, dst: u64, words: &[u32; develop::PLAN_WORDS], src_at: usize, rows: (usize, usize)) -> Result<(), String> {
        let mut words = *words;
        words[develop::Y0] = rows.0 as u32;
        words[develop::H] = (rows.1 - rows.0) as u32;
        // SAFETY: the plan's words at PLAN_AT, under TILES_AT, Lumis's part of the block.
        unsafe { core::ptr::copy_nonoverlapping(words.as_ptr() as *const u8, self.base.add(PLAN_AT), develop::PLAN_WORDS * 4) };
        let w = words[develop::W] as usize;
        let pairs = w / 2 * (rows.1 - rows.0);
        let quad = words[develop::MASK] == !3;
        let mut u = [0u64; develop::SLOT_COUNT as usize];
        u[develop::DST as usize] = dst;
        u[develop::SRC as usize] = ARENA_VA + src_at as u64;
        u[develop::PLAN as usize] = ARENA_VA + PLAN_AT as u64;
        u[develop::SIZE as usize] = (w / 2) as u64 | (pairs as u64) << 32;
        self.exec(if quad { Kind::DevelopQuad } else { Kind::Develop }, &u, pairs as u32, true)
    }

    /// The tile map written again over `rects` (the controls drawn whole, or the parts that ticked): a tile is marked where any of its pixels has something drawn over the image (the black drawing not black, or the white not white), scanned whole so what else lies in it counts.
    pub fn mark_tiles(&mut self, rects: &[(usize, usize, usize, usize)]) {
        let (w, h) = (self.w, self.h);
        let t = 1usize << tiles::TILE_LOG;
        let tpr = w.div_ceil(t);
        // SAFETY: the overlays and the tile map at their places in Lumis's part of the block (`open` checked the overlays; the map's 2^12 bytes under COVER_AT hold tpr x rows tiles of a 1344 x 2992 frame, 42 x 94), this thread's alone now.
        let (black, white, map) = unsafe { (core::slice::from_raw_parts(self.base.add(self.ink_at), w * h * 3), core::slice::from_raw_parts(self.base.add(self.bg_at), w * h * 3), core::slice::from_raw_parts_mut(self.base.add(TILES_AT), 1 << 12)) };
        assert!(tpr * h.div_ceil(t) <= 1 << 12, "the tile map passes its room");
        // The tile rows of a rect across the worker cores (the owner, 2026-12-03: a finger down redraws the controls whole every pass, and the whole frame's scan on one core was most of a 40 ms pass).
        use rayon::prelude::*;
        for &(x0, y0, x1, y1) in rects {
            let (ty0, ty1, tx0, tx1) = (y0 / t, y1.min(h).div_ceil(t), x0 / t, x1.min(w).div_ceil(t));
            map[ty0 * tpr..ty1 * tpr].par_chunks_mut(tpr).enumerate().for_each(|(i, row_map)| {
                let ty = ty0 + i;
                for tx in tx0..tx1 {
                    let mut touched = false;
                    'scan: for y in ty * t..((ty + 1) * t).min(h) {
                        let row = (y * w + tx * t) * 3..(y * w + ((tx + 1) * t).min(w)) * 3;
                        if black[row.clone()].iter().any(|&b| b != 0) || white[row].iter().any(|&b| b != 255) {
                            touched = true;
                            break 'scan;
                        }
                    }
                    row_map[tx] = touched as u8;
                }
            });
        }
    }

    /// The camera's view mapped in this process's GPU space now (the GPU service's op 5): after each OPEN, at `CAMERA_VA` (a frame at its place in the view, the MAP header's +48); after a CLOSE, gone. None: the service did not answer.
    pub fn camera_mapped(&self) -> Option<bool> {
        self.q.refresh()
    }


    /// A camera frame stacked into the integrator's plane on the GPU (lumis_gpu `stack_kernel`): its RAW10 at `src` (`CAMERA_VA` plus its place in the view), `line` bytes a row, `width` x `height` samples, into the plane at `plane` bytes into the block (`INTEGRATOR_AT` on), written or added (`add`). Waited for.
    pub fn stack(&mut self, src: u64, line: usize, width: usize, height: usize, plane: usize, add: bool) -> Result<(), String> {
        let chunks = width / stack::CHUNK * height;
        let mut u = [0u64; stack::SLOT_COUNT as usize];
        u[stack::SRC as usize] = src;
        u[stack::PLANE as usize] = ARENA_VA + plane as u64;
        u[stack::SIZE as usize] = (width / stack::CHUNK) as u64 | (chunks as u64) << 32;
        u[stack::LINES as usize] = (line / 4) as u64 | (width as u64) << 32;
        self.exec(if add { Kind::StackAdd } else { Kind::Stack }, &u, chunks as u32, true)
    }

    /// A job of `kind`'s kernel with uniforms `u` over `invocations`, waited for; `ends_frame`: the last of its frame's jobs (the GPU time of all of them counted as one frame's).
    fn exec(&mut self, kind: Kind, u: &[u64], invocations: u32, ends_frame: bool) -> Result<(), String> {
        // The block grew since (the recorder's part for a clip, the integrator's for a camera): another client to the service, the queue opened again for it.
        let size = ferros_sys::dma_size(self.block, ferros_sys::GPU_BLOCK_MOST as u64).unwrap_or(0);
        if size != self.size {
            println!("lumis: the GPU block is G#{size:X} bytes now (G#{:X} at the queue's open): the queue opened again", self.size);
            (self.q, self.kernels) = Self::queue(self.service, self.block, self.base, &self.compiled)?;
            self.size = size;
        }
        let i = kind as usize;
        let mut uniforms = u.to_vec();
        uniforms.extend_from_slice(&self.compiled[i].consts);
        let groups = (invocations.div_ceil(1 << self.compiled[i].wg_log2), 1);
        let n = self.q.submit(&Job { kernel: self.kernels[i], groups, uniforms: &uniforms }).ok_or("the GPU queue took no job")?;
        let mut e = self.q.wait(n);
        // A menu or camera screen job (neither reads the camera) lost because the camera's view went while a job was in flight (E_CAMERA: the service ends the queue at a CLOSE or a view given anew) did nothing wrong: the queue opened again and the job run once more, the GPU kept (the Pro, 2026-11-22: the camera screen's job lost at the tele's CLOSE for Slitscan turned Lumis's screen over to the CPU for the rest of the session). `close_camera` holds the GPU across its CLOSE so none is in flight; this is for any other way the view goes.
        if e.status == S_LOST && self.q.ended() == E_CAMERA && matches!(kind, Kind::Menu | Kind::Camera | Kind::Develop | Kind::DevelopQuad | Kind::Tiles) {
            self.q.reopen();
            let n = self.q.submit(&Job { kernel: self.kernels[i], groups, uniforms: &uniforms }).ok_or("the GPU queue took no job")?;
            e = self.q.wait(n);
        }
        let name = ["the menu", "the camera screen", "the stack (a frame written)", "the stack (a frame added)", "the develop", "the develop (quad)", "the controls' tiles"][i];
        if e.status != S_DONE {
            // The queue ended with it (a fault ends a queue): opened again for the next frame.
            let why = format!("{name}'s GPU job ended with status A#{} (the GPU address G#{:X}, fault G#{:X})", e.status, e.fault_address, e.fault_status);
            self.q.reopen();
            return Err(why);
        }
        if matches!(kind, Kind::Stack | Kind::StackAdd) {
            STACK_GPU_US.store(e.gpu_ticks().unwrap_or(0) * 1_000_000 / ferros_sys::freq(), core::sync::atomic::Ordering::Relaxed);
        }
        self.ticks[i] += e.gpu_ticks().unwrap_or(0);
        self.frames[i] += ends_frame as u64;
        if self.frames[i] == 1 << 6 {
            println!("lumis: {name} on the GPU: {} us a frame on the GPU, the last {} frames", self.ticks[i] * 1_000_000 / (self.frames[i] * ferros_sys::freq()), self.frames[i]);
            (self.ticks[i], self.frames[i]) = (0, 0);
        }
        Ok(())
    }
}

/// Lumis's GPU, shared by the UI thread (the menu, the camera screen's frame) and the camera thread (the stack, the camera's view): None until `Gpu::open` (on the UI thread, with the first frame), and when there is none.
pub static SHARED: std::sync::Mutex<Option<Gpu>> = std::sync::Mutex::new(None);

/// The GPU block's grant and its CPU address, once the GPU is open: where the integrator's shared memory goes (`shared_place`).
static PLACE: std::sync::Mutex<Option<(u64, usize)>> = std::sync::Mutex::new(None);

/// lumis_core's `platform::set_shared_place`: the camera's integrator's `bytes` of shared memory at `INTEGRATOR_AT` in the GPU block (grown to 2^CAMERA_LOG for it) and zeroed, when the GPU is open and they fit under 2^CAMERA_LOG with the stack kernel's slack; None (the heap) otherwise: a readout too large (the 1:1 ones) is stacked on the CPU.
pub fn shared_place(bytes: usize) -> Option<*mut u64> {
    let (block, base) = (*PLACE.lock().unwrap())?;
    if INTEGRATOR_AT + bytes + stack::SLACK > 1 << CAMERA_LOG {
        return None;
    }
    let size = ferros_sys::gpu_block_ask(block, CAMERA_LOG)?;
    if size < 1 << CAMERA_LOG {
        return None;
    }
    let at = (base + INTEGRATOR_AT) as *mut u8;
    // SAFETY: the block is 2^CAMERA_LOG bytes at `base` (just grown), the process's for its life; the bytes from INTEGRATOR_AT are no one else's (the recorder's part ends under it, `INTEGRATOR_AT`), and the integrator they are for is the camera's only one (the one before it, of a camera since closed, never used again).
    unsafe { core::ptr::write_bytes(at, 0, bytes) };
    Some(at as *mut u64)
}

/// Where the integrator's plane at `plane` (`len` samples) lies in the block, in bytes from its start: Some when it is in the integrator's part (`shared_place` put it there) with the stack kernel's slack after it.
pub fn plane_in_block(plane: *const u16, len: usize) -> Option<usize> {
    let (_, base) = (*PLACE.lock().unwrap())?;
    let at = (plane as usize).checked_sub(base)?;
    (at >= INTEGRATOR_AT && at + len * 2 + stack::SLACK <= 1 << CAMERA_LOG).then_some(at)
}

/// The camera's view is mapped in Lumis's GPU space (`camera_changed` after an OPEN said so), so a frame can be stacked on the GPU from it.
pub static CAMERA_MAPPED: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);
/// A stack job failed: the stack is the CPU's for the rest of the process.
pub static STACK_OFF: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

/// The camera thread's last stack, us: its wait for `SHARED`, its job from submit to done, and the GPU's own time in it; and when the UI last took `SHARED` to draw (ferros_clip `micros`) and how long it held it: a camera frame not taken is said beside these (the coordinator, 2026-11-23: an integration of one frame's time looked like a wait behind the camera screen's job).
pub static STACK_LOCK_US: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
pub static STACK_JOB_US: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
pub static STACK_GPU_US: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
pub static UI_HELD_AT: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
pub static UI_HELD_US: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);

/// The camera opened (`open`) or closed: the GPU service told (op 5), which maps the camera's view in Lumis's GPU space after an OPEN and takes it away after a CLOSE, and whether frames can be stacked from it now.
pub fn camera_changed(open: bool) {
    let mapped = SHARED.lock().unwrap().as_ref().and_then(|g| g.camera_mapped()) == Some(true);
    CAMERA_MAPPED.store(open && mapped, core::sync::atomic::Ordering::Relaxed);
    if open {
        println!("lumis: the camera's view {} in the GPU", if mapped { "mapped: frames stacked there" } else { "not mapped: frames stacked on the CPU" });
    }
}
