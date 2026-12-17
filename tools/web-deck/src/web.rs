//! The page's side: the canvas, the pointer, the keys, the clock and the frames.
//! The glass opens on the attest screen; a handle presented there is taken as it stands, its seed becomes the demo device's, and the deck comes up over that seed's wallpaper.
//! In front of the deck is the system's own layer (chrome.rs: the glass's trim, the helm, the console, the drawer), which takes the pointer first; what it leaves is the deck's.
//! Everything the person arranges is kept as it is made, at the lift: the deck's places, a face's own state, the settings; a reload under the same handle finds them (keep.rs, work.rs).
//! A frame is drawn when something changed and at no other time: a pointer or key event, a circle still easing, wallpaper rows still to draw, or the moment a face says it next looks different (its deadline, a real one: the device's puck wakes at the same moment).

use crate::attest::{Attest, Did};
use crate::chrome::{Act, Chrome, Sys};
use crate::deck::Deck;
use crate::gpu::Gpu;
use crate::pixel::Codes;
use crate::puck::Env;
use crate::wall::Wall;
use ferros_glyphs::Glyphs;
use std::cell::RefCell;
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

/// The device's body round the glass (chrome.rs `body`: the trim's corners carried out by the rim, fluor's walk), sent to the compose whole, once a size.
/// The glass's own pixels are marked in it: every pixel of the glass's box that the trim does not mask whole, and the camera's knockout, which the trim masks but which is the glass's.
/// What is left of the box is its corners outside the glass's curve, where the body's rubber and its edge show.
fn body(gpu: &Gpu, chrome: &Chrome, codes: &Codes, rim: u32) {
    let rim = rim as usize;
    let (across, _, mut px) = chrome.body(rim, codes.grey(BODY_GREY), codes.grey(BODY_LINE));
    let ((w, h), trim, (hx, hy, hr)) = (chrome.size(), chrome.trim(), chrome.hole());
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

/// The page's address mark that says to wipe the device before anything else: how a killed device, which has no worker, starts over.
const WIPE_FIRST: &str = "#wipe";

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
    /// The killswitch is thrown: the power is cut, the glass is dark and takes nothing, until the power is back and the device starts cold.
    dead: bool,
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
    /// The worker has been asked what the device keeps and has not said: nothing is drawn until it does, so a bound device never shows the unbound screen first.
    probing: bool,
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
}

fn window() -> web_sys::Window {
    web_sys::window().expect("a page has a window")
}

/// The page's line that says something is kept here, with its way to wipe it (index.html `kept`): shown while this browser holds a vault.
fn show_kept(shown: bool) {
    if let Some(e) = window().document().and_then(|d| d.get_element_by_id("kept")) {
        let _ = if shown { e.remove_attribute("hidden") } else { e.set_attribute("hidden", "") };
    }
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
        if self.probing {
            return;
        }
        // Killed: the body, and a glass that gives no light.
        if self.dead {
            if let Err(e) = self.gpu.frame(&self.deck, false, 0xFFFF << 48, 0.) {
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
            if let Err(e) = self.gpu.frame(&self.deck, false, 0xFFFF << 48, dim(&self.chrome.sys)) {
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
        if let Err(e) = gpu.frame(deck, true, field, dim(&chrome.sys)) {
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

    /// The worker's answer to what the device keeps (work.rs job 1): the first frame waits for it.
    fn probed(&mut self, state: u32, words: &str) {
        // Another tab is the device: this one shows nothing and takes nothing, for as long as it is open.
        if state == 3 {
            say("This device is open in another tab. It is one device with one glass: use it there, or close that tab and load this one again.");
            return;
        }
        self.probing = false;
        self.keeps = state != 0;
        if state == 0 {
            say(&format!("Nothing is kept in this tab ({words})."));
        }
        if state == 2 {
            self.attest.bind();
            self.mark_gen += 1;
            show_kept(true);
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
                show_kept(true);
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

impl App {
    /// The killswitch (docs/GLYPH.md "Killswitch": the device's one physical control, a power cut with no firmware in the loop; docs/KILLSWITCH.md: the keys are gone with the power, the sealed blocks stay).
    /// Thrown: the worker is ended where it stands, and with it the vault's open keys, the only copy this page has of them; the device's seed and its wallpaper are dropped; the glass is dark and takes no touch. Nothing is asked and nothing is tidied, as a power cut asks nothing.
    /// Thrown back, the power is on and the device starts cold: the page loads again, and a bound device asks for its handle.
    fn kill(&mut self) {
        if self.dead {
            window().location().reload().expect("a page reloads");
            return;
        }
        self.dead = true;
        if let Some(worker) = self.worker.take() {
            worker.terminate();
        }
        (self.wall, self.unlocking, self.fining, self.keeps) = (None, None, None, false);
        if let Some(e) = window().document().and_then(|d| d.get_element_by_id("kill")) {
            e.set_text_content(Some("Power on"));
        }
        say("The killswitch cut the power. The keys were only in memory and are gone; what the device kept stays sealed on the disk. Power on starts it cold.");
        self.ask();
    }

    /// Start over: the vault's two files removed and the page loaded again, a device no one has used. The worker does it (work.rs job 3); a killed device has none, so the next page's does.
    fn start_over(&mut self) {
        let wipe = js_sys::Array::of1(&JsValue::from(crate::work::JOB_WIPE));
        if let Some(worker) = &self.worker {
            let _ = worker.post_message(&wipe);
            return;
        }
        // Its ended worker's hold on the two files goes only with the page, so the page loads again marked to wipe before anything else (`run`).
        let _ = window().location().set_hash(WIPE_FIRST);
        window().location().reload().expect("a page reloads");
    }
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
    with(|app| {
        if !app.dead {
            f(app)
        }
    });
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
    let (rim, w, h) = glass(across, down);
    let gpu = Gpu::new(canvas.clone(), across, down, rim).await?;
    let glyphs = Glyphs::with_arena(ferros_glyphs::FONT, 1 << 15).ok_or("the typeface does not load")?;
    let faces = crate::faces::all();
    // The clock and the calculator a quarter larger than the rest: they hold the most to read.
    let sizes: Vec<f64> = faces.iter().map(|f| if matches!(f.name(), "clock" | "basecalc") { 1.25 } else { 1. }).collect();
    let chrome = Chrome::new(w as usize, h as usize, Sys::default());
    body(&gpu, &chrome, &Codes::new(), rim);
    let (cx, cy, cr) = chrome.circle();
    let deck = Deck::new(faces, &sizes, w as f64, h as f64, (cx, cy), cr);
    let frame = Closure::<dyn FnMut()>::new(|| with(App::draw));
    let frame_fn: js_sys::Function = frame.as_ref().unchecked_ref::<js_sys::Function>().clone();
    frame.forget();
    let attest = Attest::new(w as usize, h as usize, blake3::derive_key(MARK_CONTEXT, &[]));
    APP.with(|a| *a.borrow_mut() = Some(App { gpu, deck, chrome, fronted: None, dead: false, fingers: Vec::new(), pinching: false, system: false, asked_of: Vec::new(), attest, screen: Screen::Attest, codes: Codes::new(), stale: true, probing: false, keeps: false, unlocking: None, worker: None, mark_gen: 0, fining: None, shown: String::new(), wall: None, glyphs, canvas: canvas.clone(), theme: 0, base: 10, last: 0., moving: false, asked: false, timeout: None, frame: frame_fn }));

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
        with(|app| {
            let (across, down) = pixels(&app.canvas);
            if (across, down) != (app.canvas.width(), app.canvas.height()) && across > 0 && down > 0 {
                app.canvas.set_width(across);
                app.canvas.set_height(down);
                let (rim, w, h) = glass(across, down);
                app.gpu.resize(across, down, rim);
                app.chrome = Chrome::new(w as usize, h as usize, app.chrome.sys);
                app.fronted = None;
                app.system = false;
                body(&app.gpu, &app.chrome, &app.codes, rim);
                let (cx, cy, cr) = app.chrome.circle();
                app.deck.resize(w as f64, h as f64, (cx, cy), cr);
                app.attest.resize(w as usize, h as usize);
                app.stale = true;
                app.mark_gen += 1;
                app.refine();
                // The wallpaper is a picture of its frame's size: the same seed's, drawn again.
                if let Some((wall, seed)) = app.wall.as_mut() {
                    *wall = Wall::new(seed, w as usize, h as usize);
                }
                app.ask();
            }
        })
    });
    // The second thread, for the mark's fine pass. A browser that gives none leaves the mark at its quick pass.
    let options = web_sys::WorkerOptions::new();
    options.set_type(web_sys::WorkerType::Module);
    if let Ok(worker) = web_sys::Worker::new_with_options("./worker.js", &options) {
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
                crate::work::JOB_PROBE => with(|app| app.probed(num(1), &words)),
                crate::work::JOB_UNLOCK => with(|app| app.unlocked(num(1), &words, &msg.get(3).unchecked_into())),
                // A value the vault did not take: the page says so, and goes on.
                crate::work::JOB_PUT => say(&format!("The device did not keep that ({words}).")),
                // Wiped: the page starts again, on a device no one has used. Not wiped: the page says why.
                crate::work::JOB_WIPE if num(1) == 1 => {
                    // The worker ended first, so the device's name is free for the page that loads next.
                    with(|app| {
                        if let Some(worker) = app.worker.take() {
                            worker.terminate();
                        }
                    });
                    let _ = window().location().set_hash("");
                    window().location().reload().expect("a page reloads")
                }
                crate::work::JOB_WIPE => say(&format!("The device was not wiped ({words}).")),
                job => panic!("no answer {job}"),
            }
        });
        // A worker whose script does not load answers nothing: the page goes on without one.
        listen(&worker, "error", move |_: web_sys::Event| {
            with(|app| {
                app.worker = None;
                app.fining = None;
                app.probed(0, "the page's worker did not start");
            })
        });
        with(|app| {
            // What the device keeps, before the first frame; or, marked so, the wipe before that, whose answer loads the page again unmarked.
            let first = if window().location().hash().as_deref() == Ok(WIPE_FIRST) { crate::work::JOB_WIPE } else { crate::work::JOB_PROBE };
            if worker.post_message(&js_sys::Array::of1(&JsValue::from(first))).is_ok() {
                app.probing = true;
            }
            app.worker = Some(worker);
            app.refine();
        });
    }
    // The page's two controls beside the device (index.html): the killswitch, and start over.
    if let Some(kill) = window().document().and_then(|d| d.get_element_by_id("kill")) {
        listen(&kill, "click", move |_: web_sys::Event| with(App::kill));
    }
    if let Some(wipe) = window().document().and_then(|d| d.get_element_by_id("wipe")) {
        listen(&wipe, "click", move |_: web_sys::Event| with(App::start_over));
    }
    with(App::ask);
    Ok(())
}
