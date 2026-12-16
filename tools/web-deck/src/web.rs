//! The page's side: the canvas, the pointer, the clock and the frames.
//! A frame is drawn when something changed and at no other time: a pointer event, a circle still easing, or the moment a face says it next looks different (its deadline, a real one: the device's puck wakes at the same moment).

use crate::deck::Deck;
use crate::gpu::Gpu;
use crate::puck::Env;
use ferros_glyphs::Glyphs;
use std::cell::RefCell;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;

/// The latitude the demo's device stands at, degrees north: the page does not ask where its reader is.
const LATITUDE: f64 = (1 << 5) as f64;

/// A deadline nearer than this many milliseconds is met by the next shown frame instead of a timeout.
const NEXT_FRAME_MS: f64 = (1 << 4) as f64;

struct App {
    gpu: Gpu,
    deck: Deck,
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
        self.moving = self.deck.step(dt) || dt == 0. && self.deck.pucks.iter().any(|p| p.pos != p.goal || p.r != p.goal_r);
        if self.deck.relaid {
            let widest = self.gpu.widest();
            if self.deck.atlas.0 > widest || self.deck.atlas.1 > widest {
                say("This browser's GPU makes no texture as large as this deck's squares need.");
                return;
            }
            self.gpu.relay(self.deck.atlas);
            self.deck.relaid = false;
        }
        let App { gpu, deck, glyphs, theme, base, .. } = self;
        let mut env = env(glyphs, *theme, *base);
        let now = env.now;
        let soonest = deck.paint(&mut env, |p| gpu.upload(p));
        let field = ferros_puck::square::solid(ferros_theme::THEMES[*theme].field());
        if let Err(e) = gpu.frame(deck, field) {
            say(&e);
            return;
        }
        let wait = (soonest - now) * 1000.;
        if self.moving || wait < NEXT_FRAME_MS {
            self.ask();
        } else if wait.is_finite() {
            self.timeout = window().set_timeout_with_callback_and_timeout_and_arguments_0(&self.frame, wait as i32).ok();
        }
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

/// A listener on `target` for `kind`, kept for the page's life.
fn listen<E: wasm_bindgen::convert::FromWasmAbi + 'static>(target: &web_sys::EventTarget, kind: &str, f: impl FnMut(E) + 'static) {
    let c = Closure::<dyn FnMut(E)>::new(f);
    target.add_event_listener_with_callback(kind, c.as_ref().unchecked_ref()).expect("a listener is taken");
    c.forget();
}

#[wasm_bindgen(start)]
pub fn start() {
    console_error_panic_hook::set_once();
    wasm_bindgen_futures::spawn_local(async {
        if let Err(e) = run().await {
            say(&e);
        }
    });
}

async fn run() -> Result<(), String> {
    let canvas: web_sys::HtmlCanvasElement = window().document().and_then(|d| d.get_element_by_id("deck")).ok_or("the page has no canvas named deck")?.dyn_into().map_err(|_| "deck is not a canvas")?;
    let (w, h) = pixels(&canvas);
    canvas.set_width(w);
    canvas.set_height(h);
    let gpu = Gpu::new(canvas.clone(), w, h).await?;
    let glyphs = Glyphs::with_arena(ferros_glyphs::FONT, 1 << 15).ok_or("the typeface does not load")?;
    let faces = crate::faces::all();
    // The clock and the calculator a quarter larger than the rest: they hold the most to read.
    let sizes: Vec<f64> = faces.iter().map(|f| if matches!(f.name(), "clock" | "basecalc") { 1.25 } else { 1. }).collect();
    let deck = Deck::new(faces, &sizes, w as f64, h as f64);
    let frame = Closure::<dyn FnMut()>::new(|| with(App::draw));
    let frame_fn: js_sys::Function = frame.as_ref().unchecked_ref::<js_sys::Function>().clone();
    frame.forget();
    APP.with(|a| *a.borrow_mut() = Some(App { gpu, deck, glyphs, canvas: canvas.clone(), theme: 0, base: 10, last: 0., moving: false, asked: false, timeout: None, frame: frame_fn }));

    // The pointer, in device pixels of the canvas.
    let at = |e: &web_sys::PointerEvent| {
        let k = window().device_pixel_ratio();
        (e.offset_x() as f64 * k, e.offset_y() as f64 * k)
    };
    listen(&canvas, "pointerdown", move |e: web_sys::PointerEvent| {
        with(|app| {
            let (x, y) = at(&e);
            if app.deck.press(x, y) {
                // The canvas keeps the pointer until it lifts, wherever it goes.
                let _ = app.canvas.set_pointer_capture(e.pointer_id());
                e.prevent_default();
            }
        })
    });
    listen(&canvas, "pointermove", move |e: web_sys::PointerEvent| {
        with(|app| {
            let (x, y) = at(&e);
            let App { deck, glyphs, theme, base, .. } = app;
            if deck.moved(x, y, &mut env(glyphs, *theme, *base)) {
                app.ask();
            }
        })
    });
    listen(&canvas, "pointerup", move |e: web_sys::PointerEvent| {
        with(|app| {
            let (x, y) = at(&e);
            let App { deck, glyphs, theme, base, .. } = app;
            if deck.release(x, y, &mut env(glyphs, *theme, *base)) {
                app.ask();
            }
        })
    });
    listen(&canvas, "pointercancel", move |_: web_sys::PointerEvent| {
        with(|app| {
            if app.deck.cancel() {
                app.ask();
            }
        })
    });
    listen(&window(), "resize", move |_: web_sys::Event| {
        with(|app| {
            let (w, h) = pixels(&app.canvas);
            if (w, h) != (app.canvas.width(), app.canvas.height()) && w > 0 && h > 0 {
                app.canvas.set_width(w);
                app.canvas.set_height(h);
                app.gpu.resize(w, h);
                app.deck.resize(w as f64, h as f64);
                app.ask();
            }
        })
    });
    with(App::ask);
    Ok(())
}
