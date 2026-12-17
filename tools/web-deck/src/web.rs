//! The page's side: the canvas, the pointer, the keys, the clock and the frames.
//! The device ships off: its body and a dark glass are the first thing drawn, before anything else is made (`Shell`), and the page's power control starts it.
//! The boot is the work itself (the typeface, the system's layer, the deck, the attest screen, and beside them the worker's start and its word on what the device keeps), each step a wedge of the kernel's boot ring as it ends (boot.rs).
//! The boot ends on the attest screen; a handle presented there is taken as it stands, its seed becomes the demo device's, and the deck comes up over that seed's wallpaper.
//! In front of the deck is the system's own layer (chrome.rs: the glass's trim, the helm, the console, the drawer), which takes the pointer first; what it leaves is the deck's.
//! Everything the person arranges is kept as it is made, at the lift: the deck's places, a face's own state, the settings; a reload under the same handle finds them (keep.rs, work.rs).
//! A frame is drawn when something changed and at no other time: a pointer or key event, a circle still easing, wallpaper rows still to draw, or the moment a face says it next looks different (its deadline, a real one: the device's puck wakes at the same moment).

use crate::attest::{Attest, Did};
use crate::boot::{Boot, Step, BLACK};
use crate::chrome::{Act, Chrome, Sys};
use crate::deck::Deck;
use crate::gpu::Gpu;
use crate::pixel::Codes;
use crate::puck::Env;
use crate::wall::Wall;
use ferros_glyphs::Glyphs;
use std::cell::{Cell, RefCell};
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;

/// The latitude the demo's device stands at, degrees north: the page does not ask where its reader is.
const LATITUDE: f64 = (1 << 5) as f64;

/// A deadline nearer than this many milliseconds is met by the next shown frame instead of a timeout.
const NEXT_FRAME_MS: f64 = (1 << 4) as f64;

/// The milliseconds of a frame the wallpaper's rows may take: half of a frame at 60 a second, so the deck's own drawing and a finger on it keep the rest.
const WALL_MS: f64 = (1 << 3) as f64;

/// What the demo device's seed is made from a handle's identity seed under: BLAKE3's key derivation in a context of the demo's own, so nothing here (the wallpaper, a key) is what the same handle has on a device.
const DEVICE_CONTEXT: &str = "ferros.org demo 2026-12-16 device seed";
/// The key a demo device no one has attested on draws its mark and its keys' colours from, where a device has one its ira derives: the same for every reader until they present a handle.
const MARK_CONTEXT: &str = "ferros.org demo 2026-12-16 attest mark";

/// A notch of the wheel is about 2^7 of its counts: the plane grows or shrinks by 2^(counts / 2^WHEEL_SHIFT), a quarter of a doubling a notch.
const WHEEL_SHIFT: u32 = 9;
/// A wheel that counts in lines (its mode 1) counts about 2^5 times fewer.
const WHEEL_LINE_SHIFT: u32 = 5;

/// What a kept value asked for at the unlock is: the answer's values come back in the order asked.
#[derive(Clone, Copy)]
enum Asked {
    Places,
    Settings,
    Face(usize),
}

/// The body's rim along the glass's straight edges: 32 of the body's 1408 columns, 1.5 mm on a 6 inch face (docs/GLYPH.md), so its width over 44.
const RIM_PART: u32 = 44;
/// The body's rubber and its hairline, working greys (white 2^14): near black, and the page's own line.
const BODY_GREY: u16 = 1 << 10;
const BODY_LINE: u16 = 3 << 10;

/// The canvas is the device from the front, its rim a 44th of its width along the straight edges (the glass 1344 of the body's 1408): the rim, and the glass's width and height inside it, for a canvas `w` by `h` pixels.
fn glass(w: u32, h: u32) -> (u32, u32, u32) {
    let rim = w / RIM_PART;
    (rim, w - 2 * rim, h - 2 * rim)
}

/// The body layer's mark for a pixel that is the glass's (shader.wgsl): no opacity under whole darkness, which no drawn pixel has.
const GLASS_HERE: u64 = 0x0000_FFFF_FFFF_FFFF;

/// The device's body round a glass `w` by `h` (chrome.rs `body_of`: the trim's corners carried out by the rim, fluor's walk), sent to the compose whole, once a size.
/// The glass's own pixels are marked in it: every pixel of the glass's box that `trim` does not mask whole, and the camera's knockout, which the trim masks but which is the glass's.
/// What is left of the box is its corners outside the glass's curve, where the body's rubber and its edge show.
fn body(gpu: &Gpu, (w, h): (usize, usize), trim: &[u64], codes: &Codes, rim: u32) {
    let rim = rim as usize;
    let (across, _, mut px) = crate::chrome::body_of(w, h, rim, codes.grey(BODY_GREY), codes.grey(BODY_LINE));
    let (hx, hy, hr) = crate::chrome::hole_of(w, h);
    for y in 0..h {
        for x in 0..w {
            let (dx, dy) = (x as f32 + 0.5 - hx, y as f32 + 0.5 - hy);
            // A pixel within a pixel of the knockout's disc is the glass's whatever the mask says.
            if trim[y * w + x] >> 48 != 0xFFFF || dx * dx + dy * dy < (hr + 1.) * (hr + 1.) {
                px[(y + rim) * across + x + rim] = GLASS_HERE;
            }
        }
    }
    gpu.body(&px);
}

/// The page's address marks, each read once as the page loads.
/// To wipe the device before anything else, and stay off: how it starts over, since a worker that was ended keeps its hold on the vault's two files for as long as its page lives.
const WIPE_FIRST: &str = "#wipe";
/// The power is on: how a killed device starts again, for the same reason. The press was before the page loaded, so the boot's zero is the page's own.
const POWER_ON: &str = "#on";

/// Whether the device has power.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Power {
    /// Off, as it ships, and no worker of this page has held the vault: the power control starts it where it stands.
    Off,
    /// Off, and being wiped: the control waits for that.
    Wiping,
    /// The power just cut by start over, and being wiped by the worker that held the vault: the control waits, and the device is then dead.
    Ending,
    /// The boot is under way, its ring on the glass.
    Booting,
    On,
    /// The killswitch cut the power: the glass is dark and takes nothing, and the power back on is the page loaded again.
    Dead,
}

/// The device before its boot has ended: a body, a glass, and nothing running on it.
/// It is drawn first, before anything else is made, so the device is on the page as soon as the GPU is; the boot then draws its ring here, and at its end the GPU goes to the app and this is gone.
struct Shell {
    gpu: Gpu,
    canvas: web_sys::HtmlCanvasElement,
    codes: Codes,
    /// The glass's trim, all the front there is until the system's layer is made.
    trim: Vec<u64>,
    /// The boot under way.
    boot: Option<Boot>,
    worker: Option<web_sys::Worker>,
    /// The worker's word on what the device keeps (work.rs job 1's state and words), once it has come.
    kept: Option<(u32, String)>,
    /// The boot path waiting on that word: what to call when it comes, or when the power goes.
    waiting: Option<js_sys::Function>,
}

impl Shell {
    /// Everything that is the canvas's size, made for the size it has now: the trim, the body, the front, and the ring when a boot is under way.
    fn lay(&mut self) {
        let (rim, w, h) = glass(self.canvas.width(), self.canvas.height());
        self.trim = crate::chrome::trim_of(w as usize, h as usize);
        body(&self.gpu, (w as usize, h as usize), &self.trim, &self.codes, rim);
        self.gpu.front_rows(0, &self.trim);
        if let Some(boot) = self.boot.as_mut() {
            boot.size(w as usize);
        }
    }

    /// The glass as it stands: the boot's ring with every step that has ended, or with no boot a glass that gives no light.
    fn show(&mut self) {
        let light = match self.boot.as_mut() {
            Some(boot) => {
                boot.draw_new();
                let (top, px) = boot.band();
                self.gpu.ground_rows(top as u32, px);
                dim(&Sys::default())
            }
            None => 0.,
        };
        if let Err(e) = self.gpu.frame(None, BLACK, light) {
            say(&e);
        }
    }
}

/// Which screen has the glass.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Screen {
    Attest,
    Deck,
}

struct App {
    gpu: Gpu,
    deck: Deck,
    /// The system's layer in front of the deck, and the screen whose front the GPU holds whole (None: none yet at this size).
    chrome: Chrome,
    fronted: Option<Screen>,
    /// The pointers down on the glass, the first down first: each one's number and where it is, pixels of the glass.
    fingers: Vec<(i32, f64, f64)>,
    /// A second finger landed on the deck: the first two move and size the plane together, and nothing else is touched, until every finger is off.
    pinching: bool,
    /// The chrome took the pointer that is down: its moves and its lift are the chrome's.
    system: bool,
    /// What was asked of the vault with the seed now presented.
    asked_of: Vec<Asked>,
    attest: Attest,
    screen: Screen,
    codes: Codes,
    /// The attest screen changed since its ground was sent.
    stale: bool,
    /// The worker holds a vault this page may keep things in.
    keeps: bool,
    /// A device seed is with the vault, its answer not back yet.
    unlocking: Option<[u8; 32]>,
    /// The worker that draws the mark's fine pass and holds the vault (work.rs), when the browser gave one; without it the mark keeps its quick pass and nothing is kept.
    worker: Option<web_sys::Worker>,
    /// The handle the mark was last drawn for.
    shown: String,
    /// The mark's generation: one more at every change to what it shows. A fine pass that comes back for an older one is dropped.
    mark_gen: u32,
    /// The worker is drawing a pass, and the generation it was asked for.
    fining: Option<u32>,
    /// The person's wallpaper and the seed it is drawn from, once a handle is presented.
    wall: Option<(Wall, [u8; 32])>,
    glyphs: Glyphs,
    canvas: web_sys::HtmlCanvasElement,
    theme: usize,
    base: u8,
    /// The last frame's moment (performance.now, milliseconds) and whether a circle was still easing then.
    last: f64,
    moving: bool,
    /// A frame is asked for; the timeout waiting on a face's deadline.
    asked: bool,
    timeout: Option<i32>,
    frame: js_sys::Function,
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
    static SHELL: RefCell<Option<Shell>> = const { RefCell::new(None) };
    static POWER: Cell<Power> = const { Cell::new(Power::Off) };
}

/// `f` with the shell, while the device is one.
fn shell<T>(f: impl FnOnce(&mut Shell) -> T) -> Option<T> {
    SHELL.with(|s| s.borrow_mut().as_mut().map(f))
}

/// The browser's clock, milliseconds since the page began.
fn now() -> f64 {
    window().performance().expect("a page has a clock").now()
}

/// The power control's word (index.html `kill`): what it does next.
fn label(words: &str) {
    if let Some(e) = window().document().and_then(|d| d.get_element_by_id("kill")) {
        e.set_text_content(Some(words));
    }
}

fn window() -> web_sys::Window {
    web_sys::window().expect("a page has a window")
}

/// What the page's reader is told when the deck cannot be shown, in the page's own words.
fn say(words: &str) {
    if let Some(e) = window().document().and_then(|d| d.get_element_by_id("deck-says")) {
        e.set_text_content(Some(words));
    }
}

/// The moment and the place the faces draw: Eagle seconds from the browser's clock (the one boundary where its POSIX time is read), the clock's own offset from UTC, and a place on that offset's meridian.
fn env(glyphs: &mut Glyphs, theme: usize, base: u8) -> Env<'_> {
    let zone = -(js_sys::Date::new_0().get_timezone_offset() * 60.) as i64;
    Env { now: ferros_tide::eagle_from_unix(0) + js_sys::Date::now() * (1. / 1000.), zone, base, place: ferros_sky::Place::deg(LATITUDE, zone as f64 * (15. / 3600.)), theme, glyphs }
}

/// The canvas's size in device pixels: its laid-out size by the screen's pixel ratio.
fn pixels(canvas: &web_sys::HtmlCanvasElement) -> (u32, u32) {
    let k = window().device_pixel_ratio();
    ((canvas.client_width() as f64 * k) as u32, (canvas.client_height() as f64 * k) as u32)
}

impl App {
    /// A frame at the browser's next one, once however often it is asked.
    fn ask(&mut self) {
        if let Some(t) = self.timeout.take() {
            window().clear_timeout_with_handle(t);
        }
        if !self.asked {
            self.asked = true;
            window().request_animation_frame(&self.frame).expect("the page gives frames");
        }
    }

    fn draw(&mut self) {
        self.asked = false;
        let at = window().performance().expect("a page has a clock").now();
        // A frame after stillness starts the ease from no time passed, not from however long the deck sat.
        let dt = if self.moving { (at - self.last) * (1. / 1000.) } else { 0. };
        self.last = at;
        // No power: the body, and a glass that gives no light.
        if POWER.get() != Power::On {
            if let Err(e) = self.gpu.frame(None, BLACK, 0.) {
                say(&e);
            }
            return;
        }
        if self.screen == Screen::Attest {
            if self.stale {
                self.attest.draw(&mut self.glyphs, &self.codes);
                self.gpu.ground_rows(0, &self.attest.out);
                self.stale = false;
            }
            // In front of it the glass's trim alone: the attest screen has no helm and no console.
            if self.fronted != Some(Screen::Attest) {
                self.gpu.front_rows(0, self.chrome.trim());
                self.fronted = Some(Screen::Attest);
            }
            // The ground is the whole glass, opaque: no circle, and a field nothing shows of.
            if let Err(e) = self.gpu.frame(None, BLACK, dim(&self.chrome.sys)) {
                say(&e);
            }
            return;
        }
        // The wallpaper's next rows, for as long as this frame can spare, each band sent as it lands.
        let mut more = false;
        if let Some((wall, _)) = self.wall.as_mut() {
            let perf = window().performance().expect("a page has a clock");
            let rows = wall.step(&self.codes, || perf.now() - at < WALL_MS);
            if !rows.is_empty() {
                let w = wall.size().0;
                self.gpu.ground_rows(rows.start as u32, &wall.out[rows.start * w..rows.end * w]);
            }
            more = !wall.done();
        }
        self.moving = self.deck.step(dt) || dt == 0. && self.deck.pucks.iter().any(|p| p.pos != p.goal || p.r != p.goal_r);
        // The chrome's own motion, a step a shown frame: the drawer settling, the helm's light going down.
        self.moving |= self.chrome.step();
        if self.deck.relaid {
            let widest = self.gpu.widest();
            if self.deck.atlas.0 > widest || self.deck.atlas.1 > widest {
                say("This browser's GPU makes no texture as large as this deck's squares need.");
                return;
            }
            self.gpu.relay(self.deck.atlas);
            self.deck.relaid = false;
        }
        let App { gpu, deck, chrome, fronted, glyphs, theme, base, .. } = self;
        let mut env = env(glyphs, *theme, *base);
        let now = env.now;
        let w = chrome.size().0;
        // The front: what the chrome drew again, or all of it when the GPU's front is another screen's.
        let drew = chrome.draw(&mut env);
        if *fronted != Some(Screen::Deck) {
            gpu.front_rows(0, &chrome.out);
            *fronted = Some(Screen::Deck);
        } else if let Some(rows) = drew {
            gpu.front_rows(rows.start as u32, &chrome.out[rows.start * w..rows.end * w]);
        }
        let soonest = first(deck.paint(&mut env, |p| gpu.upload(p)), chrome.deadline(&env));
        let field = ferros_puck::square::solid(ferros_theme::THEMES[*theme].field());
        if let Err(e) = gpu.frame(Some(deck), field, dim(&chrome.sys)) {
            say(&e);
            return;
        }
        let wait = (soonest - now) * 1000.;
        if self.moving || more || wait < NEXT_FRAME_MS {
            self.ask();
        } else if wait.is_finite() {
            self.timeout = window().set_timeout_with_callback_and_timeout_and_arguments_0(&self.frame, wait as i32).ok();
        }
    }

    /// The mark's fine pass asked of the worker, for the mark as it stands: when the worker is free and has not drawn this generation yet. A pass under way is let finish (a worker cannot be reached while it draws) and this is asked again when it comes back.
    fn refine(&mut self) {
        let Some(worker) = &self.worker else { return };
        if self.fining.is_some() || self.screen != Screen::Attest {
            return;
        }
        let msg = js_sys::Array::new();
        msg.push(&JsValue::from(crate::work::JOB_MARK));
        msg.push(&JsValue::from(self.mark_gen));
        msg.push(&JsValue::from(self.attest.mark.radius() as u32));
        msg.push(&JsValue::from(self.attest.is_bound() as u32));
        msg.push(&js_sys::Uint8Array::from(&self.attest.salt()[..]));
        msg.push(&JsValue::from(self.attest.handle()));
        if worker.post_message(&msg).is_ok() {
            self.fining = Some(self.mark_gen);
        }
    }

    /// The worker's answer: a fine pass for generation `generation`. Taken when the mark is still that one; either way the worker is free, and a newer mark is asked for.
    fn refined(&mut self, generation: u32, px: &[u64]) {
        let was = self.fining.take();
        if generation == self.mark_gen && self.screen == Screen::Attest {
            if self.attest.mark.take(px) {
                self.stale = true;
                self.ask();
            }
        } else if was.is_some() {
            self.refine();
        }
    }

    /// What the attest screen did with a touch or a key: drawn again, or the handle presented and the deck brought up.
    fn did(&mut self, did: Did) {
        match did {
            Did::Nothing => {}
            Did::Drew => {
                // The mark shows the handle: a handle that changed is a new mark, to be cleared up by the worker.
                if self.attest.handle() != self.shown {
                    self.shown = self.attest.handle().into();
                    self.mark_gen += 1;
                    self.refine();
                }
                self.stale = true;
                self.ask();
            }
            // One handle at a time is with the vault.
            Did::Attested(_) if self.unlocking.is_some() => {}
            Did::Attested(identity) => {
                let device = blake3::derive_key(DEVICE_CONTEXT, &identity);
                // The vault says whether this device takes the seed (and binds an empty one to it); a page that keeps nothing takes any.
                // With it, what the deck comes up from: the places, the settings, and each face's own value.
                let names = js_sys::Array::new();
                self.asked_of.clear();
                let mut ask = |what: Asked, name: &[u8]| {
                    names.push(&js_sys::Uint8Array::from(name));
                    self.asked_of.push(what);
                };
                ask(Asked::Places, crate::keep::DECK);
                ask(Asked::Settings, crate::keep::SETTINGS);
                for i in 0..self.deck.pucks.len() {
                    if let Some((key, _)) = self.deck.pucks[i].face.kept(0) {
                        ask(Asked::Face(i), &self.deck.kept_name(i, key));
                    }
                }
                let msg = js_sys::Array::of3(&JsValue::from(crate::work::JOB_UNLOCK), &js_sys::Uint8Array::from(&device[..]), &names);
                match &self.worker {
                    Some(worker) if self.keeps && worker.post_message(&msg).is_ok() => self.unlocking = Some(device),
                    _ => self.open(&device),
                }
            }
        }
    }

    /// The device opened by its seed: the deck comes up over the seed's wallpaper.
    fn open(&mut self, device: &[u8; 32]) {
        let seed = ahau_core::wallpaper_seed(device);
        let (w, h) = self.chrome.size();
        self.wall = Some((Wall::new(&seed, w, h), seed));
        self.gpu.clear_ground();
        self.screen = Screen::Deck;
        self.ask();
    }

    /// What changed at this lift kept: the deck's places, the faces a finger left changed, the settings. Each is a whole document to the vault's worker, which writes it thru before it takes the next job.
    /// A page that keeps nothing drops them.
    fn keep(&mut self) {
        let now = ((ferros_tide::eagle_from_unix(0) + js_sys::Date::now() * (1. / 1000.)) * vsf::OSCILLATIONS_PER_SECOND as f64) as i64;
        let mut puts: Vec<(Vec<u8>, Vec<u8>)> = Vec::new();
        if core::mem::take(&mut self.deck.arranged) {
            if let Some(doc) = ferros_kept::deck::document(&self.deck.places(), now) {
                puts.push((crate::keep::DECK.to_vec(), doc));
            }
        }
        for i in core::mem::take(&mut self.deck.touched) {
            if let Some((key, doc)) = self.deck.pucks[i].face.kept(now) {
                puts.push((self.deck.kept_name(i, key), doc));
            }
        }
        if core::mem::take(&mut self.chrome.changed) {
            if let Some(doc) = crate::keep::settings_document(&self.chrome.sys, now) {
                puts.push((crate::keep::SETTINGS.to_vec(), doc));
            }
        }
        let Some(worker) = self.worker.as_ref().filter(|_| self.keeps && self.screen == Screen::Deck) else { return };
        for (name, doc) in puts {
            let _ = worker.post_message(&js_sys::Array::of3(&JsValue::from(crate::work::JOB_PUT), &js_sys::Uint8Array::from(&name[..]), &js_sys::Uint8Array::from(&doc[..])));
        }
    }

    /// A finger of two came off: once both are, the plane rests where they left it, and that is kept.
    fn rested(&mut self) {
        if self.fingers.is_empty() {
            self.pinching = false;
            self.deck.rest();
            self.keep();
        }
        self.ask();
    }

    /// The canvas has a new size and the GPU has it: everything that is the glass's size, made again for it.
    fn relaid(&mut self) {
        let (rim, w, h) = glass(self.canvas.width(), self.canvas.height());
        self.chrome = Chrome::new(w as usize, h as usize, self.chrome.sys);
        self.fronted = None;
        self.system = false;
        body(&self.gpu, (w as usize, h as usize), self.chrome.trim(), &self.codes, rim);
        let (cx, cy, cr) = self.chrome.circle();
        self.deck.resize(w as f64, h as f64, (cx, cy), cr);
        self.attest.resize(w as usize, h as usize);
        self.stale = true;
        self.mark_gen += 1;
        self.refine();
        // The wallpaper is a picture of its frame's size: the same seed's, drawn again.
        if let Some((wall, seed)) = self.wall.as_mut() {
            *wall = Wall::new(seed, w as usize, h as usize);
        }
        self.ask();
    }

    /// What the helm asked of the deck (payloads/map `helm_tap` and its swipes, on the deck): Deck's tap fits every circle to the screen and its swipe packs them into it; Back's tap goes back a gesture and its swipe forward again.
    fn act(&mut self, act: Act) {
        match act {
            Act::DeckTap => self.deck.fit(),
            Act::DeckSwipe => self.deck.packed(),
            Act::BackTap => {
                self.deck.undo();
            }
            Act::BackSwipe => {
                self.deck.again();
            }
        }
    }

    /// The device as the vault kept it, each value where it was asked for (`asked_of`): a value that is not there, or not whole, leaves its part as it comes up new.
    fn restore(&mut self, values: &js_sys::Array) {
        for (what, value) in core::mem::take(&mut self.asked_of).into_iter().zip(values.iter()) {
            if value.is_null() {
                continue;
            }
            let doc = js_sys::Uint8Array::new(&value).to_vec();
            match what {
                Asked::Places => {
                    if let Some(kept) = ferros_kept::deck::read(&doc) {
                        self.deck.restore(&kept);
                    }
                }
                Asked::Settings => {
                    if let Some(sys) = crate::keep::settings_read(&doc) {
                        // The chrome anew from the settings kept: its whole layer is drawn from them.
                        let (w, h) = self.chrome.size();
                        self.chrome = Chrome::new(w, h, sys);
                        self.fronted = None;
                    }
                }
                Asked::Face(i) => {
                    self.deck.pucks[i].face.restore(&doc);
                    self.deck.pucks[i].stale = true;
                }
            }
        }
    }

    /// What the worker said the device keeps (work.rs job 1), which the boot waited for, so a bound device never shows the unbound screen first: the attest screen made to say it, and its first frame asked.
    fn probed(&mut self, state: u32, words: &str) {
        self.keeps = state != 0;
        if state == 0 {
            say(&format!("Nothing is kept in this tab ({words})."));
        }
        if state == 2 {
            self.attest.bind();
            self.mark_gen += 1;
        }
        self.stale = true;
        self.refine();
        self.ask();
    }

    /// The vault's answer to a seed presented (work.rs job 2).
    fn unlocked(&mut self, result: u32, words: &str, values: &js_sys::Array) {
        let Some(device) = self.unlocking.take() else { return };
        match result {
            // Denied: the screen says so, and stays.
            3 => {
                self.attest.deny();
                self.stale = true;
                self.ask();
            }
            // The vault failed: the device opens with nothing kept, and the page says why.
            0 => {
                self.keeps = false;
                say(&format!("Nothing is kept in this tab ({words})."));
                self.open(&device);
            }
            _ => {
                self.restore(values);
                self.open(&device);
            }
        }
    }
}

/// The earlier of two moments.
fn first(a: f64, b: f64) -> f64 {
    if a < b {
        a
    } else {
        b
    }
}

/// The stops the whole of the brightness's range takes off the picture here: three, an eighth of the light at the dimmest.
const DIM_STOPS: f32 = 3.;

/// The share of its light the picture keeps at a brightness (ferros_sys `PREF_BRIGHTNESS`, 0 the brightest to 255).
/// On the device the setting is 32nds of a stop of the white's luminance, eight stops in all, and the panel itself is never driven under an eighth of its peak (payloads/display panel.rs `brightness_f`); the rest is the present stage's.
/// A page has no panel to drive and the reader's screen is already as dim as they keep it, so here the whole range is spread over those three stops: 2^(-3 v / 256), smooth along all of it, and a glass turned all the way down can still be read to turn it up.
fn dim(sys: &Sys) -> f32 {
    libm::exp2f(-(sys.brightness as f32) * DIM_STOPS * (1. / (1 << 8) as f32))
}

/// The killswitch (docs/GLYPH.md "Killswitch": the device's one physical control, a power cut with no firmware in the loop; docs/KILLSWITCH.md: the keys are gone with the power, the sealed blocks stay).
/// The worker is ended where it stands, and with it the vault's open keys, the only copy this page has of them; the device's seed and its wallpaper are dropped; a boot under way stops where it is; the glass is dark and takes no touch. Nothing is asked and nothing is tidied, as a power cut asks nothing.
fn cut() {
    shell(|s| {
        if let Some(worker) = s.worker.take() {
            worker.terminate();
        }
    });
    with(|app| {
        if let Some(worker) = app.worker.take() {
            worker.terminate();
        }
    });
    dark();
    say("The killswitch cut the power. The keys were only in memory and are gone; what the device kept stays sealed on the disk. Power on starts it cold.");
}

/// The power gone from everything but the worker: a boot under way stops where it is, the device's seed and its wallpaper are dropped, the glass is dark and takes no touch.
fn dark() {
    POWER.set(Power::Dead);
    shell(|s| {
        s.boot = None;
        s.gpu.clear_ground();
        s.show();
        // The boot path, if it waits on the worker's word, goes on to find the power gone.
        if let Some(go) = s.waiting.take() {
            let _ = go.call0(&JsValue::NULL);
        }
    });
    with(|app| {
        (app.wall, app.unlocking, app.fining, app.keeps) = (None, None, None, false);
        app.ask();
    });
    label("Power on");
}

/// The page's power control: on a device that is off, the power on; on one that has power, the killswitch.
fn power() {
    match POWER.get() {
        Power::Off => {
            POWER.set(Power::Booting);
            label("Killswitch");
            say("");
            let zero = now();
            wasm_bindgen_futures::spawn_local(async move {
                if let Err(e) = boot(zero).await {
                    say(&e);
                }
            });
        }
        // A killed device's ended worker holds the vault's files until its page goes: the power on is the page again, marked.
        Power::Dead => {
            let _ = window().location().set_hash(POWER_ON);
            window().location().reload().expect("a page reloads");
        }
        Power::Wiping | Power::Ending => {}
        Power::Booting | Power::On => cut(),
    }
}

/// Start over: the killswitch, then the vault's two files removed, and the device left off, one no one has used (owner, 2026-12-16: "start over should trigger a killswitch and requiring the user to power it on").
/// Who wipes is whoever can: a file held open cannot be removed, and a worker that was ended keeps its hold for a while after.
/// - A device with power: the glass goes dark at once, and the worker that holds the vault closes it and removes the files itself, then is ended. Until 2026-12-16 the worker was ended first and the page loaded again to wipe, and the wipe could meet the files still held.
/// - A killed device: its worker is ended already, so the page loads again marked to wipe (`run`), and the next page's worker does it.
/// - A device that is off and never had power in this page: a worker of its own, here.
fn start_over() {
    let wipe = js_sys::Array::of1(&JsValue::from(crate::work::JOB_WIPE));
    match POWER.get() {
        Power::Wiping | Power::Ending => {}
        Power::Dead => {
            let _ = window().location().set_hash(WIPE_FIRST);
            window().location().reload().expect("a page reloads");
        }
        Power::Booting | Power::On => {
            let mut asked = shell(|s| s.worker.as_ref().is_some_and(|k| k.post_message(&wipe).is_ok())) == Some(true);
            with(|app| asked |= app.worker.as_ref().is_some_and(|k| k.post_message(&wipe).is_ok()));
            dark();
            if asked {
                POWER.set(Power::Ending);
                say("");
            } else {
                // No worker to ask: nothing was ever kept by this page, and whatever an earlier one kept is the next page's to remove.
                let _ = window().location().set_hash(WIPE_FIRST);
                window().location().reload().expect("a page reloads");
            }
        }
        Power::Off => {
            POWER.set(Power::Wiping);
            let asked = shell(|s| {
                s.worker = worker().filter(|k| k.post_message(&wipe).is_ok());
                s.worker.is_some()
            });
            if asked != Some(true) {
                wiped(false, "this browser gave the page no worker");
            }
        }
    }
}

/// The worker's answer to the wipe (work.rs job 3): that worker is ended, and the device is off, to be powered on.
/// A device that had power in this page is dead, and its power on is the page again: its ended worker held the device's name, which the browser frees in its own time.
fn wiped(done: bool, words: &str) {
    shell(|s| {
        if let Some(worker) = s.worker.take() {
            worker.terminate();
        }
    });
    with(|app| {
        if let Some(worker) = app.worker.take() {
            worker.terminate();
        }
    });
    let _ = window().location().set_hash("");
    POWER.set(if POWER.get() == Power::Ending { Power::Dead } else { Power::Off });
    if done {
        say("Started over: this device keeps nothing and is bound to no one. Power on starts it.");
    } else {
        say(&format!("The device was not wiped ({words})."));
    }
}

/// The worker's word on what the device keeps, and the last boot's length it kept (microseconds, 0 for none): the worker's step ends, the ring has its scale, and the boot path goes on if it was waiting.
/// The ring is drawn by the boot path's next step, as the kernel's draws what another core finished.
fn probed(state: u32, words: &str, span_us: f64) {
    shell(|s| {
        if s.kept.is_some() {
            return;
        }
        s.kept = Some((state, words.into()));
        if let Some(boot) = s.boot.as_mut() {
            boot.end(Step::Worker, now());
            boot.scale(span_us * (1. / 1000.));
        }
        if let Some(go) = s.waiting.take() {
            let _ = go.call0(&JsValue::NULL);
        }
    });
}

/// The worker did not start, or stopped on an error: the device goes on with nothing kept, and says so.
fn failed() {
    let words = "the page's worker did not start";
    if matches!(POWER.get(), Power::Wiping | Power::Ending) {
        return wiped(false, words);
    }
    shell(|s| s.worker = None);
    probed(0, words, 0.);
    with(|app| {
        (app.worker, app.fining, app.unlocking, app.keeps) = (None, None, None, false);
        say(&format!("Nothing is kept in this tab ({words})."));
    });
}

/// The second thread (work.rs, started by web/alumina/worker.js), its answers sent where they go. None from a browser that gives the page no worker.
fn worker() -> Option<web_sys::Worker> {
    let options = web_sys::WorkerOptions::new();
    options.set_type(web_sys::WorkerType::Module);
    // Under the page's mark for this load (index.html `ferrosFresh`), so the worker's script and the JavaScript it loads are this build's and not a copy the browser kept.
    let fresh = js_sys::Reflect::get(&js_sys::global(), &"ferrosFresh".into()).ok().and_then(|v| v.as_string()).unwrap_or_default();
    let worker = web_sys::Worker::new_with_options(&format!("./worker.js{fresh}"), &options).ok()?;
    listen(&worker, "message", move |e: web_sys::MessageEvent| {
        let msg: js_sys::Array = e.data().unchecked_into();
        // The worker is this crate too (work.rs): its answers have the shape written there.
        let num = |i: u32| msg.get(i).as_f64().expect("an answer's numbers are numbers") as u32;
        let words = msg.get(2).as_string().unwrap_or_default();
        match num(0) {
            crate::work::JOB_MARK => {
                let bytes = js_sys::Uint8Array::new(&msg.get(2)).to_vec();
                let px: Vec<u64> = bytemuck::pod_collect_to_vec(&bytes);
                with(|app| app.refined(num(1), &px));
            }
            crate::work::JOB_PROBE => probed(num(1), &words, msg.get(3).as_f64().unwrap_or(0.)),
            crate::work::JOB_UNLOCK => with(|app| app.unlocked(num(1), &words, &msg.get(3).unchecked_into())),
            // A value the vault did not take: the page says so, and goes on.
            crate::work::JOB_PUT => say(&format!("The device did not keep that ({words}).")),
            crate::work::JOB_WIPE => wiped(num(1) == 1, &words),
            job => panic!("no answer {job}"),
        }
    });
    // A worker whose script does not load answers nothing.
    listen(&worker, "error", move |_: web_sys::Event| failed());
    Some(worker)
}

/// The browser's next shown frame.
async fn shown() {
    let frame = js_sys::Promise::new(&mut |go, _| {
        window().request_animation_frame(&go).expect("the page gives frames");
    });
    let _ = wasm_bindgen_futures::JsFuture::from(frame).await;
}

/// A step of the boot path has ended: on the ring, shown, and the path goes on from there, so the showing is the black between two wedges. False when the power went meanwhile.
async fn stepped(step: Step) -> bool {
    shell(|s| {
        if let Some(boot) = s.boot.as_mut() {
            boot.step(step, now());
        }
        s.show();
    });
    shown().await;
    shell(|s| {
        if let Some(boot) = s.boot.as_mut() {
            boot.path(now());
        }
    });
    POWER.get() == Power::Booting
}

/// The boot, from the press at `zero` (the browser's clock) to the attest screen's first frame: the device made, step by step, each step on the ring as it ends (boot.rs).
async fn boot(zero: f64) -> Result<(), String> {
    // The reason's disc answers the press; the worker starts beside the boot path, and is asked what the device keeps.
    let (w, h) = shell(|s| {
        let (_, w, h) = glass(s.canvas.width(), s.canvas.height());
        let mut boot = Boot::new(zero, w as usize);
        s.worker = worker().filter(|k| k.post_message(&js_sys::Array::of1(&JsValue::from(crate::work::JOB_PROBE))).is_ok());
        match s.worker {
            Some(_) => boot.begin(Step::Worker, now()),
            None => s.kept = Some((0, "this browser gave the page no worker".into())),
        }
        s.boot = Some(boot);
        s.show();
        (w as usize, h as usize)
    })
    .ok_or("the device has no glass")?;
    shown().await;
    shell(|s| s.boot.as_mut().map(|b| b.path(now())));
    let glyphs = Glyphs::with_arena(ferros_glyphs::FONT, 1 << 15).ok_or("the typeface does not load")?;
    if !stepped(Step::Typeface).await {
        return Ok(());
    }
    let chrome = Chrome::new(w, h, Sys::default());
    if !stepped(Step::Chrome).await {
        return Ok(());
    }
    let faces = crate::faces::all();
    // The clock and the calculator a quarter larger than the rest: they hold the most to read.
    let sizes: Vec<f64> = faces.iter().map(|f| if matches!(f.name(), "clock" | "basecalc") { 1.25 } else { 1. }).collect();
    let (cx, cy, cr) = chrome.circle();
    let deck = Deck::new(faces, &sizes, w as f64, h as f64, (cx, cy), cr);
    if !stepped(Step::Deck).await {
        return Ok(());
    }
    let attest = Attest::new(w, h, blake3::derive_key(MARK_CONTEXT, &[]));
    if !stepped(Step::Mark).await {
        return Ok(());
    }
    // The worker's word, when it has not come yet.
    let word = shell(|s| s.kept.is_none().then(|| js_sys::Promise::new(&mut |go, _| s.waiting = Some(go)))).flatten();
    if let Some(word) = word {
        let _ = wasm_bindgen_futures::JsFuture::from(word).await;
    }
    if !stepped(Step::Vault).await {
        return Ok(());
    }
    // Another tab is the device: this one stays on its ring and takes nothing, for as long as that one is open.
    if shell(|s| s.kept.as_ref().is_some_and(|k| k.0 == 3)) == Some(true) {
        say("This device is open in another tab. It is one device with one glass: use it there, or close that tab and load this one again.");
        return Ok(());
    }
    let Shell { mut gpu, canvas, codes, boot, worker, kept, .. } = SHELL.with(|s| s.borrow_mut().take()).ok_or("the device has no glass")?;
    let (mut boot, (state, words)) = (boot.ok_or("the boot has no ring")?, kept.ok_or("the worker gave no word")?);
    let frame = Closure::<dyn FnMut()>::new(|| with(App::draw));
    let frame_fn: js_sys::Function = frame.as_ref().unchecked_ref::<js_sys::Function>().clone();
    frame.forget();
    // The boot is over: its ring whole on the glass for the frame before the attest screen's, and its length kept for the next boot's scale.
    boot.step(Step::Init, now());
    let span = boot.close();
    let (top, px) = boot.band();
    gpu.ground_rows(top as u32, px);
    gpu.frame(None, BLACK, dim(&Sys::default()))?;
    if let Some(worker) = &worker {
        let _ = worker.post_message(&js_sys::Array::of2(&JsValue::from(crate::work::JOB_BOOT), &JsValue::from(libm::floor(span * 1000.))));
    }
    let mut app = App { gpu, deck, chrome, fronted: None, fingers: Vec::new(), pinching: false, system: false, asked_of: Vec::new(), attest, screen: Screen::Attest, codes, stale: true, keeps: false, unlocking: None, worker, mark_gen: 0, fining: None, shown: String::new(), wall: None, glyphs, canvas, theme: 0, base: 10, last: 0., moving: false, asked: false, timeout: None, frame: frame_fn };
    // A glass that changed size while the boot ran: everything made for the old one, made again.
    let (_, gw, gh) = glass(app.canvas.width(), app.canvas.height());
    if app.chrome.size() != (gw as usize, gh as usize) {
        app.relaid();
    }
    app.probed(state, &words);
    APP.with(|a| *a.borrow_mut() = Some(app));
    POWER.set(Power::On);
    Ok(())
}

/// `f` with the app, when it is up.
fn with(f: impl FnOnce(&mut App)) {
    APP.with(|a| {
        if let Some(app) = a.borrow_mut().as_mut() {
            f(app)
        }
    });
}

/// `f` with the app, when it is up and has power: a killed device takes no touch and no key.
fn live(f: impl FnOnce(&mut App)) {
    if POWER.get() == Power::On {
        with(f)
    }
}

/// A listener on `target` for `kind`, kept for the page's life.
fn listen<E: wasm_bindgen::convert::FromWasmAbi + 'static>(target: &web_sys::EventTarget, kind: &str, f: impl FnMut(E) + 'static) {
    let c = Closure::<dyn FnMut(E)>::new(f);
    target.add_event_listener_with_callback(kind, c.as_ref().unchecked_ref()).expect("a listener is taken");
    c.forget();
}

#[wasm_bindgen(start)]
pub fn start() {
    console_error_panic_hook::set_once();
    // In the worker (work.rs) there is no window and no glass: its jobs come as messages.
    if web_sys::window().is_none() {
        return;
    }
    wasm_bindgen_futures::spawn_local(async {
        if let Err(e) = run().await {
            say(&e);
        }
    });
}

async fn run() -> Result<(), String> {
    let canvas: web_sys::HtmlCanvasElement = window().document().and_then(|d| d.get_element_by_id("deck")).ok_or("the page has no canvas named deck")?.dyn_into().map_err(|_| "deck is not a canvas")?;
    let (across, down) = pixels(&canvas);
    canvas.set_width(across);
    canvas.set_height(down);
    let (rim, _, _) = glass(across, down);
    let gpu = Gpu::new(canvas.clone(), across, down, rim).await?;
    // The very first pass: the device itself, its body and the glass's edge round a glass that gives no light, before anything that runs on it is made.
    let mut first = Shell { gpu, canvas: canvas.clone(), codes: Codes::new(), trim: Vec::new(), boot: None, worker: None, kept: None, waiting: None };
    first.lay();
    first.show();
    SHELL.with(|s| *s.borrow_mut() = Some(first));

    // The pointer, in device pixels of the glass: the canvas's, less the rim.
    fn at(e: &web_sys::PointerEvent, canvas: &web_sys::HtmlCanvasElement) -> (f64, f64) {
        let (k, rim) = (window().device_pixel_ratio(), (canvas.width() / RIM_PART) as f64);
        (e.offset_x() as f64 * k - rim, e.offset_y() as f64 * k - rim)
    }
    listen(&canvas, "pointerdown", move |e: web_sys::PointerEvent| {
        live(|app| {
            let (x, y) = at(&e, &app.canvas);
            // The canvas keeps the pointer until it lifts, wherever it goes.
            let _ = app.canvas.set_pointer_capture(e.pointer_id());
            e.prevent_default();
            app.fingers.push((e.pointer_id(), x, y));
            if app.screen == Screen::Attest {
                // The attest screen's keys take one finger at a time: the first down.
                if app.fingers.len() == 1 {
                    let did = app.attest.press(x as i64, y as i64);
                    app.did(did);
                }
                return;
            }
            match app.fingers.len() {
                // The system's layer first, as the display's hit map has it in front; what it leaves is the deck's.
                1 => {
                    app.system = app.chrome.press(x, y);
                    if !app.system {
                        app.deck.press(x, y);
                    }
                }
                // A second finger: what the first was doing is let go with no tap made, and the two hold the plane (the device's two fingers on the plane; its two on one circle size and turn that circle alone, which the demo does not have).
                2 => {
                    if core::mem::take(&mut app.system) {
                        app.chrome.cancel();
                    } else {
                        app.deck.cancel();
                    }
                    app.pinching = true;
                }
                _ => {}
            }
            app.ask();
        })
    });
    listen(&canvas, "pointermove", move |e: web_sys::PointerEvent| {
        live(|app| {
            let (x, y) = at(&e, &app.canvas);
            let was = app.fingers.clone();
            let Some(k) = app.fingers.iter().position(|f| f.0 == e.pointer_id()) else { return };
            app.fingers[k] = (e.pointer_id(), x, y);
            if app.screen == Screen::Attest {
                return;
            }
            if app.pinching {
                // The first two fingers' middle and how far apart they are, before this move and after it.
                if k < 2 && was.len() >= 2 {
                    let span = |f: &[(i32, f64, f64)]| (((f[0].1 + f[1].1) * 0.5, (f[0].2 + f[1].2) * 0.5), libm::hypot(f[1].1 - f[0].1, f[1].2 - f[0].2));
                    let ((old, far), (now, apart)) = (span(&was), span(&app.fingers));
                    // WHY the test: two fingers the browser reports at one point are no distance apart, and their ratio a divide by zero; that move sizes nothing.
                    let f = if far > 0. && apart > 0. { apart / far } else { 1. };
                    app.deck.pinch(now.0, now.1, (now.0 - old.0, now.1 - old.1), f);
                    app.ask();
                }
                return;
            }
            // One finger, and the first: any other does nothing.
            if k != 0 {
                return;
            }
            if app.system {
                if app.chrome.moved(x, y) {
                    app.ask();
                }
                return;
            }
            let App { deck, glyphs, theme, base, .. } = app;
            if deck.moved(x, y, &mut env(glyphs, *theme, *base)) {
                app.ask();
            }
        })
    });
    listen(&canvas, "pointerup", move |e: web_sys::PointerEvent| {
        live(|app| {
            let (x, y) = at(&e, &app.canvas);
            let Some(k) = app.fingers.iter().position(|f| f.0 == e.pointer_id()) else { return };
            app.fingers.remove(k);
            if app.screen == Screen::Attest {
                if k == 0 {
                    let did = app.attest.release(x as i64, y as i64);
                    app.did(did);
                }
                return;
            }
            if app.pinching {
                return app.rested();
            }
            if k != 0 {
                return;
            }
            if core::mem::take(&mut app.system) {
                if let Some(act) = app.chrome.release(x, y) {
                    app.act(act);
                }
            } else {
                let App { deck, glyphs, theme, base, .. } = app;
                deck.release(x, y, &mut env(glyphs, *theme, *base));
            }
            app.keep();
            app.ask();
        })
    });
    listen(&canvas, "pointercancel", move |e: web_sys::PointerEvent| {
        live(|app| {
            let Some(k) = app.fingers.iter().position(|f| f.0 == e.pointer_id()) else { return };
            app.fingers.remove(k);
            if app.screen == Screen::Attest {
                if k == 0 {
                    let did = app.attest.cancel();
                    app.did(did);
                }
                return;
            }
            if app.pinching {
                return app.rested();
            }
            if k != 0 {
                return;
            }
            if core::mem::take(&mut app.system) {
                app.chrome.cancel();
            } else {
                app.deck.cancel();
            }
            app.keep();
            app.ask();
        })
    });
    // The wheel over the deck: the plane larger or smaller about the pointer, where the device has two fingers. The page does not scroll under it.
    listen(&canvas, "wheel", move |e: web_sys::Event| {
        live(|app| {
            if app.screen != Screen::Deck {
                return;
            }
            e.prevent_default();
            let num = |name: &str| js_sys::Reflect::get(&e, &name.into()).ok().and_then(|v| v.as_f64()).unwrap_or(0.);
            let (k, rim) = (window().device_pixel_ratio(), (app.canvas.width() / RIM_PART) as f64);
            let counts = num("deltaY") * if num("deltaMode") == 1. { (1 << WHEEL_LINE_SHIFT) as f64 } else { 1. };
            if app.deck.zoom(num("offsetX") * k - rim, num("offsetY") * k - rim, libm::exp2(-counts / (1u32 << WHEEL_SHIFT) as f64)) {
                app.keep();
                app.ask();
            }
        })
    });
    // The reader's own keyboard types on the attest screen as the glass's does: a character the honeycomb keyboard has, backspace, enter to present, escape to clear. A key held with control, alt or the command key is the browser's.
    listen(&window(), "keydown", move |e: web_sys::KeyboardEvent| {
        live(|app| {
            if app.screen != Screen::Attest || e.ctrl_key() || e.alt_key() || e.meta_key() {
                return;
            }
            let key = e.key();
            let mut chars = key.chars();
            let did = match (key.as_str(), chars.next(), chars.next()) {
                ("Backspace", ..) => app.attest.back(),
                ("Enter", ..) => app.attest.attest(),
                ("Escape", ..) => app.attest.clear(),
                (_, Some(c), None) => app.attest.typed(c),
                _ => return,
            };
            e.prevent_default();
            app.did(did);
        })
    });
    listen(&window(), "resize", move |_: web_sys::Event| {
        // Before its boot has ended the device is its shell: the body and the glass at the new size, and the ring when one is up.
        shell(|s| {
            let (across, down) = pixels(&s.canvas);
            if (across, down) != (s.canvas.width(), s.canvas.height()) && across > 0 && down > 0 {
                s.canvas.set_width(across);
                s.canvas.set_height(down);
                s.gpu.resize(across, down, glass(across, down).0);
                s.lay();
                s.show();
            }
        });
        with(|app| {
            let (across, down) = pixels(&app.canvas);
            if (across, down) != (app.canvas.width(), app.canvas.height()) && across > 0 && down > 0 {
                app.canvas.set_width(across);
                app.canvas.set_height(down);
                app.gpu.resize(across, down, glass(across, down).0);
                app.relaid();
            }
        })
    });
    // The page's two controls beside the device (index.html): the power, and start over.
    if let Some(kill) = window().document().and_then(|d| d.get_element_by_id("kill")) {
        listen(&kill, "click", move |_: web_sys::Event| power());
    }
    if let Some(wipe) = window().document().and_then(|d| d.get_element_by_id("wipe")) {
        listen(&wipe, "click", move |_: web_sys::Event| start_over());
    }
    // What the page before this one asked of it, each mark read once.
    match window().location().hash().as_deref() {
        // The wipe, by a worker of its own that is ended when it answers; the device stays off.
        Ok(WIPE_FIRST) => {
            POWER.set(Power::Wiping);
            let asked = shell(|s| {
                s.worker = worker().filter(|k| k.post_message(&js_sys::Array::of1(&JsValue::from(crate::work::JOB_WIPE))).is_ok());
                s.worker.is_some()
            });
            if asked != Some(true) {
                wiped(false, "this browser gave the page no worker");
            }
        }
        // The power back on after the killswitch: the press was the page before's, so the boot's zero is this page's own.
        Ok(POWER_ON) => {
            let _ = window().location().set_hash("");
            POWER.set(Power::Booting);
            label("Killswitch");
            boot(0.).await?;
        }
        _ => {}
    }
    Ok(())
}
