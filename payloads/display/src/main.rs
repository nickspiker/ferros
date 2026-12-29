//! The display server, first cut (DISPLAY-DESIGN.md §3, SHELL.md): an EL0 process that owns the framebuffer and the base layer, paints the shell's first-boot screen with fluor and a real typeface, and presents it on the panel's TE through DECON's trigger — the frame loop that was the kernel's `display::show` until now, as a process.
//!
//! What it owns: the `display-fb` DMA region (the surface the layer DMA reads), a heap region, DECON0's main/win/wincon blocks, layer 0's DMA / DPP / SRAMC / HDR-common blocks, DSIM0 with its PHY, and the GPIO bank with the TE pin. What it takes from the pipe as found: the raster (the layer DMA's image size) and the modeset ABL or the kernel left — the panel, DSIM's link and DECON's own geometry stay as they are. The layer it programs itself, every word (`Pipe::program_layer`), so nothing about window 5 is inherited.
//!
//! Spawn: ferros-bridge spawn display.bin 00 --name display --serve display --hw decon0-main --hw decon0-win --hw decon0-wincon --hw dpu-dma0 --hw dpp0 --hw gpio-gpp0 --dma display-fb --dma display-heap --hw dsim0 --hw dphy0 --hw sramc0 --hw hdrcomm0
//! Grant slots, in that order: 0 console, 1 the `display` endpoint (serve), 2 DECON main, 3 DECON win, 4 DECON wincon, 5 DMA0, 6 DPP0, 7 GPP0, 8 the framebuffer region, 9 the pucks' endpoint (serve; docs/PUCKS.md, puck.rs: the old heap region until 2026-11-17, not read since 2026-11-11), 10 DSIM0, 11 its PHY (the link rate for the TE timers), 12 SRAMC0, 13 HDRCOMM0 (the layer's geometry words); then 14-22 below (the phases, the app surfaces, the frame-start line, the sprites, the canvas, and the modeset's blocks).
//!
//! The `display` endpoint (SHELL.md: the shell draws lists, this process paints). One op per call, first byte the op, coordinates u16 little-endian in panel pixels, colours u32 little-endian G#00RRGGBB, one status byte back (0 = ok, 1 = bad message, 2 = too big):
//! - 1 `begin`: a new frame — the whole surface transparent. Until a client's first `begin`, this process paints its own first-boot screen.
//! - 2 `text [x i16][y baseline i16][px][colour][align: 0 left, 1 centre at x, 2 right edge at x][utf-8…]`: x and y signed (since 2026-11-05: the settings pages slide off either edge), so text may start off the screen and is clipped by pixel.
//! - 3 `rect [x][y][w][h][colour]` (w or h = 0: a one-pixel rule).
//! - 4 `present`: the frame goes to the panel (what nothing painted shows black). Reply byte 1 = whether DECON advanced.
//! - 5 `info` → `[w u16][h u16][frames u32][uptime s u32][app in front u8][escapes unused u8][features u8]` (`FEATURES`).
//! - 75 `front watch [seen u32]` → `[0][count u32][front u8]`: op 5's byte 12 (an app window in front) as a doorbell, held until it changed past `seen` (front.rs).
//! - 6 `brightness [dbv u16]`: the panel's DBV (196 = 2 nits … 3307 = 1000 nits; DISPLAY-HK3.md §4), through DSIM from this process.
//! - 7 `refresh [hz u8]`: 60 or 120, the panel's own command set plus DSIM's command-TE timers.
//! - 8 `idle [floor u8: 30, 10, 1, 0 = off]`: the panel's auto-rate floor.
//! - 9 `dcs [bytes…]`: one raw DCS write (dev). 10 `read [reg u8][len u8]` → the bytes (dev).
//! - 11 `testcard`: the highlight shoulder on the glass (DISPLAY-CALIB.md, DISPLAY-DESIGN.md §6): a log ramp of scene light from −6 to +3.3 stops; the top half through the max-brightness curve (encoded gamma2tanh value as the gamma-2 signal: white at 57 % of peak, highlights rolled by tanh), the bottom half linear with a hard clip at the same white; ticks at 1×, 2×, 4×, 8× white; everything through the panel's measured 2.185. Replaces the frame; `begin` takes it back.
//! - 12 `scene clear`: empty the map's retained scene (SHELL.md: the device is a map of your life).
//! - 13 `scene add [count u8][count x circle]`: append circles, each 30 bytes — `x i32`, `y i32` (world units), `r u16`, `ring u8` (0 none, 1 thin, 2 heavy — importance), `lit u8` (1 = changed since last seen, the only colour on the map), `icon u8` (n = the n-th icon in the embedded bundle, 7 the ferros mark the display draws itself, 0 = none), `len u8`, `label [16]`. Since 2026-12-11 no circle shows a name (every kist and puck has an icon; a circle with none is slate grey): the bytes that held it are not read, but for 13 and 14, since 2026-12-14 the place's 256ths of a world unit (`fx u8`, `fy u8`; 0 from a map before then).
//! - 14 `camera [cx i32][cy i32][zoom u32, 16.16]`, the centre in world units ×256 (24.8, so a pan at high zoom moves by a pixel, not a world unit): draw the scene through the camera and present. Reply byte 1 = whether DECON advanced.
//!   Optional flag byte 13, bit 0: keep the frame's overlay (see 15). Optional bytes 14-17: the turn, `[cos i16][sin i16]` in Q14 (world to screen is that rotation, then the zoom); absent = upright. Optional byte 18 (2026-12-28): the scene index of the circle the deck holds focused (the puck a tap centred), G#FF or absent = none; the display tells that puck so (`puck::seen`) and only it may ask for the panel's rate.
//! - 15 `batch [len u16][op…]…`: several ops in one call, in order — a frame with an overlay is `begin`, its text and rects and discs, then `camera` with the keep flag, which draws the scene under them and presents. One call per frame rather than one per op: each call is a round trip through the scheduler. While the GPU composes the pucks' circles, a plain frame's page ops before its camera op are a layer of their own in front of those circles too (`over_frame`, docs/PUCK-LAYERS.md "The deck's overlay": the map's drop targets), no longer part of the canvas. The reply is the last op's, its status the first failure's.
//! - 16 `disc [x i16][y i16][r u16][colour]`: a filled circle in panel pixels (the shell's shapes are circles; a ring is a smaller disc of the ground colour sent first, since what is sent first is on top).
//! - 17 `scene move [index u8][x i32][y i32][r u16]` (optionally `[cos i16][sin i16]`, the circle's own turn in Q14, and after it `[fx u8][fy u8]`, the place's 256ths of a world unit, and `[fr u8]`, the radius's): one circle of the scene moved, resized and turned in place (the owner arranging by hand).
//! - 105 `scene lift [index u8]` (alone: none): one circle of the scene composed in front of the deck's overlay, the circle a finger carries over the map's drop targets.
//! - 57 `scene state [count u8][count x (index u8, glow u8, count u16)]`: circles' states as the colour of their glow (ferros_glow; owner, 2026-11-11: "black-none, running, 500nm, stopped, 600 and for you 400"): `glow` 0 none (the theme's glow by `ring`), 1 not running (no light: a ring of darkness, half of what is behind at the rim), 2 running, 3 stopped, 4 for you (`count` things waiting widen its reach), 5 system (the settings circle, 703 nm, VSF red; owner, 2026-11-11: "For the ferros settings specifically, I think 703nm"). The map sends its kist circles' states and the settings circle's on every scene and at every change of a kist's state. Cleared with the scene (op 12); kept by `scene move`.
//! - 18 `region [cx i16][cy i16][r u16][ground]`: in place of `begin`, the open circle, landed, as an app's region (COMPOSITOR.md): the page's ops up to the camera op are its front layer, drawn only where they changed; the camera op makes the clean window (the ground, the scene under it) once and then draws no scene. A camera op with no region op before it ends the region.
//! - 19 `text turned [cx i16][cy i16][px u16][colour][alpha u8][cos i16][sin i16][utf8…]`: text centred on (cx, cy), turned about it (Q14, positive sin clockwise), at opacity alpha (255 opaque): the settings' titles riding the circle.
//! - 20 `band [y0 i16][y1 i16]`: the page ops after it in the frame are drawn only in rows y0 to y1 (until the next band op, or the frame's end): the settings' list scrolled under its title band (owner, 2026-11-28; COMPOSITOR.md "Cards"), what is above the band never drawn thru the title.
//! - 91 `logo [cx i16][cy i16][r u16]`: a page op, the ferros logo upright in a circle at the point (the settings picker's head; owner, 2026-11-28).
//! - 47 `button [cx i16][cy i16][w u16][h u16][px u16][fill][edge top-left][edge bottom-right][ink][utf8 label]` and 48 `slider [x0 i16][x1 i16][cy i16][track r u16 Q8][knob r u16 Q8][at u16 Q16][left][right][knob]`: fluor's button and slider as a page's elements (COMPOSITOR.md "Controls"), drawn like the page's text, in the front layer while a region is up.
//! - 49 `radio` and 50 `check [cx i16][cy i16][px u16][mark u16][stroke u16 Q8][state u8][stroke colour][fill][ink][tick][utf8 label]`: a radio button or a checkbox with its label, centred together (COMPOSITOR.md "Controls").
//! - 22 `app [x u16][y u16][w u16][h u16]`: the app in front's frame, its 16-bit pixels in the `app-surface` region (R, G, B in bits 0-15, 16-31, 32-47; bit 48 = no dither), by the optional format byte: 0 working values (gamma 2, white = Q14), 1 fluor's G2T16, both baked by the display every frame; 2 `BAKED`, already the panel's codes (bake.rs), presented as they are; 23 `app done`: the screen is the map's again. Op 5's reply carries whether an app is in front (byte 12) and the forms this display reads (byte 14, `FEATURES`: bit 0, the 50-byte form's ring; byte 13 is the Escapes the apps did not use, op 76).
//! - 65 `bake` → [0][generation u32][k f32][m 9 × f32][g f32]: the bake a `BAKED` surface is made with (bake.rs, ferros_sys `window::bake`): since the present stage (2026-12-04, present.rs) the identity, so an app that bakes passes its working values thru; it never changes.
//! - 21 `ramps [column u8]`: the present stage's test screen, or one column of it alone on black between two thin white lines (dithered bands: our 4×4 to 8 bits, 12 effective; undithered: the 8-bit truncation), straight from 16-bit working values (see `ramps`); status 3 when the pipe is not in 10 bits.
//! - 56 `quick [offset i32][flags u8][torch level u8][held u8][unused u8][brightness ring u16 Q16][torch ring u16 Q16][unused u16]`: the quick row's state from the map (quick.rs `set`, docs/QUICK.md): its slide offset in whole pixels and its circles' looks, composed by the console's worker; answered at once with [0][the slide's length u16]. Op 41 answers the row's circles (32 + k, then x, y, r u16) while it is open, its doorway (10), the top's other ground (11) and behind it (12).
//! - 27 `whose point` and 41 `what of the system's` read the hit map (hit.rs: a u16 a pixel, the owner the compose wrote there, front to back); 58 `hit view [0 off, 1 on, 2 toggle, 3 ask]` → [0][on]: the map shown in the fourth temporal phase, a new palette each redraw (development builds; status 1 on a release build).
//! - 24 `frame wait`: returns once the panel's next frame has started, or after a hundred-and-twentieth of a second when no frame is in flight (a command-mode panel starts a frame only when one is armed); the reply is the frame-start count, u32. A client that draws once per return is locked to the panel's refresh: it reads its input right after a frame starts and its update is ready for the next one (the map, while a finger is down).
//! - 73 `puck bind [count u8][count x (developer 32, option 32, icon u8)]`: the deck's pucks in order, the j-th drawn for scene icon G#90 + j from the list its kist sends on the `puck` endpoint (slot 9; puck.rs, docs/PUCKS.md), each with its own icon as a scene icon (a slot of the icon cache as a kist's circle names one, 0 none: what its circle shows until its first square is ready, 2026-12-11); the system's alone. A scene circle with icon G#90 + j is that puck's circle; op 25 with that icon is its focus, its fuller face, still at the 10 Hz flips.
//! - 92 `white` → [0][v f32]: the white in force in 32nds of a stop below the brightest (ambient.rs `WHITE_V`); the map reads it leaving paper.
//! - 102 `absolute watch [seen u32]` → `[0][count u32][white f32][peak f32][k f32]`: what an absolute window (`window::ABSOLUTE`) is presented with, as a doorbell held until it changed past `seen` (absolute.rs): a working value g is shown at peak · tanh²(k g) cd/m² of E, white the light of g = 1.
//! - 103 `card [x i16][y i16][w u16][h u16][surface u8][generation u8][serial u32]`, inside a batch, the system's alone (docs/WINDOWS.md "The card"): the permission card over the app window in front, its region in glass pixels; the page's drawing ops after it in that batch draw it, and the batch's end publishes its frame and posts `EV_CARD_SHOWN` with the serial on the deck's events (op 100) once that frame has started. A w or h of 0 takes it down. → `[0]`, `[1]` malformed, a region not wholly on the glass or a batch with a camera op, `[2]` no card can be shown now, `[3]` that window is not the app in front, `[4]` not the system's
//! - 104 `keys [flags u8][base u64][layout u8][page u8][shift u8][lit u64]`, then the tints and the bar's words (ferros_sys `window::OP_KEYS`), the system's alone (docs/GPU.md "The keys"): the keyboard as its program says it stands, drawn on the GPU into the keys' layer and composed directly in front of the caller's window on that surface; the caller's next show publishes it. Without the up flag the keys are taken down.
//! - 94 `screen` (2026-12-08, docs/FLEET-SESSION.md "The screen"): the finished frame for a fleet session, the identity service's alone: [94][0] takes one fresh → [0][number u32][width u16][height u16]; [94][1][number u32][byte u64] → its bytes from there on.
//! - 95 to 98, a picture on a page (2026-12-10, docs/DEVICE-PAGE.md "The picture op"; ferros_kept::picture), the system's alone: texels of 3 bytes (red, green, blue, the codes a page op's colour carries), row by row, named by their BLAKE3, held one picture at a time and drawn one texel a panel pixel.
//!   - 95 `picture have [name 32]` → [1] held whole, [0] not.
//!   - 96 `picture put [name 32][length u64][offset u64][texels…]`: a piece, in order from 0; a piece at 0 lets go of the picture held and asks the arc for room for `length` → [0] more due, [1] whole, [2] no room, [3] refused (out of order, past the length, or whole and not its name's), [4] not the system's.
//!   - 97 `picture drop`: the picture held let go, its bytes wiped.
//!   - 98 `picture [x i16][y i16][columns u32][rows u32][name 32]`: a page op, the picture `name` with its top left at (x, y), under what is drawn in front of it; nothing when that picture is not held whole at that size.
//! - 106 `orb [cx i16][cy i16][d u16][token u32]` (2026-12-29, docs/PUCK-LAYERS.md "An orb"), a page op in a scroll band, the system's alone: the orb `token` (a square handed over on the puck endpoint, ferros_puck `call::ORB`) as a circle `d` pixels across centred (cx, cy) in the page's rows, composed by the GPU from the square where it lies, in front of the page's own pixels and cut to its band. The op draws nothing itself; nothing shows while the orb's square is not readable.
//! - 90 `puck drag [scene index u8][x u16][y u16][phase u8]`: a finger dragged on the centred puck's circle (phase 0 where it landed, 1 each frame it moves, 2 where it lifted), passed thru to the puck's held watch in the face's own frame as op 74's taps are (puck.rs `drag`); the system's alone.
//! The scene is retained here so a frame costs the client three numbers rather than one call per circle: nothing on the map ever moves, so between scene changes only the camera does.
//! fluor's order holds inside a frame: what a client sends first is on top.
//!
//! Pixels are BGRX8888 as the layer reads them (G#xxRRGGBB); fluor draws into the same words with colours packed as G#FF_RRGGBB — its α + darkness convention is only a convention, every blend it does is linear, and the X byte is ignored by the DMA — so there is no conversion pass. What is not a convention is fluor's order: it composites **front to back**, a paint goes *under* what is already there and an opaque pixel is left alone, so a frame starts from transparent (α = 0), the text goes down first and the background last. (The first cut filled black over raw DRAM: every word that happened to carry α = FF survived, a random-colour matrix at 1 in 256 — the owner's "green speckle wallpaper", 2026-10-16.)

#![no_std]
#![no_main]

extern crate alloc;

/// The vector unit's types and operations: the cores' own, and where there is no NEON (a WebAssembly build, docs/TOKA.md) the same names in plain Rust (crates/neon).
#[cfg(target_arch = "aarch64")]
use core::arch::aarch64 as simd;
#[cfg(target_arch = "wasm32")]
use ferros_neon as simd;
mod absolute;
mod bake;
/// The screenshot's degauss (owner, 2026-11-22): its factors and its end.
mod degauss;
mod draw;
mod events;
mod front;
mod glyphs;
mod hit;
mod keyboard;
mod keys;
// The keys' fill (docs/GPU.md "The keys"): its glyph record is the face's table's here; the fill itself runs once the display draws the keys.
#[allow(dead_code)]
mod keys_fill;
mod modeset;
mod neon;
mod odt;
mod present;
mod rollfit;
mod quick;
mod beads;
mod indicators;
mod puck;
mod sized;
/// The compose on the GPU (docs/GPU-COMPOSE.md step 2, behind op 86).
mod gpu;
mod gpu_fill;
mod gpu_layout;
/// The layered show (docs/GPU-COMPOSE.md 3.1, step 4).
mod layered;
/// The room's light and the display's white (preference 11; owner, 2026-12-04).
mod ambient;
/// The panel's brightness law, shared with the sensors process.
mod panel;
use panel::{brightness, brightness_f, e_light, HBM_NITS};
use odt::{panel_gamma, pow};

use core::alloc::{GlobalAlloc, Layout};
use core::cell::UnsafeCell;
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use ferros_sys::{cap, console, freq, mmio_read, mmio_write, now};
use draw::Px;

/// The 16-bit canvas as the text and rectangle calls see it (they once drew on fluor's 8-bit canvas; the shapes of those calls are kept).
struct Canvas<'a> {
    pixels: &'a mut [Px],
    width: usize,
    height: usize,
}
impl<'a> Canvas<'a> {
    fn new(pixels: &'a mut [Px], width: usize, height: usize, _damage: &mut Damage) -> Canvas<'a> {
        Canvas { pixels, width, height }
    }
}
/// Kept for the call shape; the scene tracks its damage itself.
struct Damage;
impl Damage {
    fn new() -> Damage {
        Damage
    }
}
mod paint {
    use super::{draw, Canvas};
    /// A rectangle of `colour` (G#AARRGGBB, 8-bit codes; alpha its coverage) under what is there; a zero width or height is one pixel (the rules).
    pub fn fill_rect(c: &mut Canvas, x: isize, y: isize, w: isize, h: isize, colour: u32, _: Option<()>, _: Option<()>) {
        let (w, h) = (w.max(1), h.max(1));
        let (bx0, by0, bx1, by1) = draw::bounds(c.width, c.height);
        let px = draw::cover8(draw::opaque(colour & 0x00FF_FFFF), colour >> 24);
        for yy in (y as i64).max(by0)..((y + h) as i64).min(by1) {
            for xx in (x as i64).max(bx0)..((x + w) as i64).min(bx1) {
                let p = &mut c.pixels[yy as usize * c.width + xx as usize];
                *p = draw::under(*p, px);
            }
        }
    }
}

const S_CONSOLE: u64 = 0;
const S_DISPLAY: u64 = 1;
const S_DECON: u64 = 2;
const S_WIN: u64 = 3;
const S_WINCON: u64 = 4;
const S_DMA0: u64 = 5;
const S_DPP0: u64 = 6;
const S_GPP0: u64 = 7;
const S_FB: u64 = 8;
/// 9: the `display-heap` region until 2026-11-11, not read since (the heap is the display's own arc, `heap_init`); since 2026-11-17 the pucks' endpoint, served by puck.rs (`puck::S_PUCK`).
const S_DSIM: u64 = 10;
const S_DPHY: u64 = 11;
const S_SRAMC0: u64 = 12;
const S_HDRCOMM0: u64 = 13;
/// 14: the `display-phases` region (64 MiB, non-cacheable): the four temporal dither frames.
const S_PHASES: u64 = 14;
/// 15: the `surfaces` region (128 MiB, cacheable): the four apps' surfaces, each a full screen of 64-bit pixels (WINDOWS.md).
const S_APPSURF: u64 = 15;
/// DECON0's frame-start interrupt line (kernel `decon0-frame-start`): the `vsync` thread waits on it and moves FRAME_STARTS, which `settle` and `present` wait on instead of polling FRAME_COUNT.
const S_IRQ_FS: u64 = 16;
/// 17: the `display-sprites` region (32 MiB, cacheable): the sprite arena. Absent (a display spawned by hand with fewer slots), the arena comes from the heap at its old 6 MiB.
const S_SPRITES: u64 = 17;
/// 18: the `display-canvas` region (32 MiB, cacheable): the 16-bit back buffer. Without it there is no canvas: the server says so and leaves.
const S_CANVAS: u64 = 18;
/// 19-22: what the boot modeset (modeset.rs) needs beyond the blocks above: DECON0's sub block (the DSC encoders, the DSIM interface select), its DQE, the DQE's CGC, the DPU sysreg (the D-PHY's resets).
const S_DECON_SUB: u64 = 19;
const S_DQE: u64 = 20;
const S_DQE_CGC: u64 = 21;
const S_DPU_SYSREG: u64 = 22;
/// Grant slot 23: the `dpu` power switch (init's 101; dpu_power.rs): the DPU powered up from off.
const S_DPU_POWER: u64 = 23;
/// The panel's switches (kernel panel_power.rs, grants 102 and 103): VCI and the reset pulse; VDDD after the init set.
const S_PANEL_POWER: u64 = 24;
const S_PANEL_VDDD: u64 = 25;
/// 26: the vault scope `map.` (the person's space, AUTH.md: readable only once they attest), for their own wallpaper, `map.wallpaper` (a VSF visual); the display reads nothing else there.
const S_MAP_SCOPE: u64 = 26;
const INT_EN: u64 = 0x0060;
const INT_EN_FRAME_START: u32 = 1 << 12;
static FRAME_STARTS: AtomicU64 = AtomicU64::new(0);
/// The panel's refresh rate as last set (op 7, and the start's 120 on husky): what the map paces its motion by (op 7 with no rate answers it). ABL leaves the HK3 at 60, which every cold boot kept until 2026-12-03 (the owner: "I was under the assumption that touch was 1:1 with the panel 120hz").
static PANEL_HZ: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(60);
/// The frame-start count, as `present`, `arm` and `settle` compare it (truncated: they look only for a change). They read DECON's FRAME_COUNT register until 2026-11-01, which on this pipe stays at 1: `settle` never saw its frame start, left the TE trigger unmasked until a later pass, and the panel re-sent the same frame at up to 120 Hz meanwhile — 68 frame starts a second for the attest screen's 12 presents, which held the kernel's clock policy in its active profile (it counts 24 a second as animating) and the device warm at rest.
fn frame_no() -> u32 {
    FRAME_STARTS.load(Ordering::Acquire) as u32
}
/// A frame armed (`arm`, `present`): the frame-start thread masks the trigger again when it starts.
static ONE_FRAME: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);
/// 1 while the panel holds a frame it was sent (husky's HK3), so the trigger is masked once each armed frame starts; 0 on akita, whose AK3B as ABL leaves it shows a single frame for about 18 of 60 refreshes (docs/AK3B.md): there DECON stays triggered on every TE once armed, as the kernel's gate does, until that is understood.
static PANEL_HOLDS: AtomicU64 = AtomicU64::new(1);
/// Whether this board's pipe is kept as its bootloader lit it: akita's AK3B and komodo's KM4, whose power-up from reset and own scripts are not written here.
/// There the modeset checks the bootloader's raster and changes only the blend, the panel is sent its brightness, its sleep and its wake and nothing of HK3's, and DECON stays triggered on every TE.
/// komodo's KM4 (2026-12-16) is taken the way akita's AK3B was on its first day; whether it holds a frame is not measured yet.
pub(crate) fn kept() -> bool {
    ferros_sys::akita() || ferros_sys::komodo()
}
/// TRIG_CON with the TE trigger masked, where the panel holds a frame; as it is, where it does not.
fn trigger_masked(t: u32) -> u32 {
    if PANEL_HOLDS.load(Ordering::Acquire) == 1 { (t & !HW_TRIG_EN) | HW_TRIG_MASK } else { t }
}
static mut VSYNC_STACK: [u8; 16384] = [0; 16384];
static mut FRAME_WAIT_STACK: [u8; 16384] = [0; 16384];

/// Op 24's callers waiting for a frame start (2026-12-05): the receive thread no longer holds itself in their wait, which held every other client's call behind it for up to a refresh (the map's page frames came every other refresh while the input injector waited on op 24: its op 15 call took 8.3 ms). Each entry 48 bytes: the reply token, the frame starts when it called, its deadline (a refresh period on); appended by the receive thread, answered by the frame-wait thread (`frame_waiter`), under `WAIT24_LOCK`. Grown as callers come (a calling thread has one call at a time).
static mut WAIT24: Room = NO_ROOM;
static mut WAIT24_N: usize = 0;
static WAIT24_LOCK: AtomicU64 = AtomicU64::new(0);
static WAIT24_BELL: AtomicU64 = AtomicU64::new(0);
const WAIT24_E: usize = 48;

fn wait24_lock() {
    while WAIT24_LOCK.compare_exchange(0, 1, Ordering::Acquire, Ordering::Relaxed).is_err() {
        ferros_sys::wait(&WAIT24_LOCK, 1, 0);
    }
}
fn wait24_unlock() {
    WAIT24_LOCK.store(0, Ordering::Release);
    ferros_sys::wake(&WAIT24_LOCK, 1);
}

/// The frame-wait thread: op 24 as the receive thread answered it until 2026-12-05 (a caller answered at the first frame start after its call, or a refresh period on with none), for every waiting caller at once, so the receive thread takes the next call at once.
extern "C" fn frame_waiter(_: u64) -> ! {
    loop {
        let bell = WAIT24_BELL.load(Ordering::Acquire);
        wait24_lock();
        let n = unsafe { WAIT24_N };
        // The earliest deadline among the waiting.
        let mut due = u64::MAX;
        let mut seen = u64::MAX;
        for i in 0..n {
            let e = unsafe { (*(&raw const WAIT24)).get((i + 1) * WAIT24_E) };
            let e = &e[i * WAIT24_E..];
            due = due.min(u64::from_le_bytes(e[40..48].try_into().unwrap()));
            seen = seen.min(u64::from_le_bytes(e[32..40].try_into().unwrap()));
        }
        wait24_unlock();
        if n == 0 {
            ferros_sys::wait(&WAIT24_BELL, bell, 0);
            continue;
        }
        // The oldest caller's frame start count: any later start answers it; or its deadline. A new caller rings the bell, which this wait does not see: it is answered at this wake or the next.
        while FRAME_STARTS.load(Ordering::Acquire) == seen && now() < due {
            ferros_sys::wait(&FRAME_STARTS, seen, due);
        }
        let starts = FRAME_STARTS.load(Ordering::Acquire);
        let t = now();
        wait24_lock();
        let room = unsafe { &mut *(&raw mut WAIT24) };
        let n = unsafe { WAIT24_N };
        let mut kept = 0;
        for i in 0..n {
            let (tok, at, dl) = {
                let e = &room.get((i + 1) * WAIT24_E)[i * WAIT24_E..];
                let mut tok = [0u8; 32];
                tok.copy_from_slice(&e[..32]);
                (tok, u64::from_le_bytes(e[32..40].try_into().unwrap()), u64::from_le_bytes(e[40..48].try_into().unwrap()))
            };
            if starts != at || t >= dl {
                ferros_sys::reply(&tok, &(starts as u32).to_le_bytes());
            } else {
                if kept != i {
                    room.get_mut(n * WAIT24_E).copy_within(i * WAIT24_E..(i + 1) * WAIT24_E, kept * WAIT24_E);
                }
                kept += 1;
            }
        }
        unsafe { WAIT24_N = kept };
        wait24_unlock();
    }
}

/// The frame-start thread: each start of a frame at DECON clears its pending bit, counts it and wakes whoever waits for it.
extern "C" fn vsync(grants: u64) -> ! {
    let (irq, decon) = (cap(grants, S_IRQ_FS), cap(grants, S_DECON));
    let mut said = 0u32;
    loop {
        let r = ferros_sys::irq_wait(irq, 0);
        // The first returns, and any error, on the console: a wait that comes back at once forever is a spinning thread that costs everyone their slices (2026-10-23).
        if (r != 0 && said < 4) || said < 2 {
            said += 1;
            let mut l = Log { grants, buf: [0; 256], n: 0 };
            l.s(b"display: vsync irq_wait -> ");
            l.hex(r as u32);
            l.s(if r == ferros_sys::ERR { b" (ERR: no such capability)\n" } else { b"\n" });
            l.flush();
            if r == ferros_sys::ERR {
                ferros_sys::thread_exit(1);
            }
        }
        // Everything pending is cleared (write-1-to-clear), not only frame-start: a stale frame-done bit left the line asserted and the loop ran 162,000 times a second (2026-10-23).
        let pend = ferros_sys::mmio_read(decon, INT_PEND) as u32;
        ferros_sys::mmio_write(decon, INT_PEND, pend);
        let extra = ferros_sys::mmio_read(decon, INT_PEND_EXTRA) as u32;
        if extra != 0 {
            ferros_sys::mmio_write(decon, INT_PEND_EXTRA, extra);
        }
        if pend & INT_EN_FRAME_START != 0 {
            // An armed frame has started: the TE trigger masked again at once, so the panel gets that one frame. Left to `settle` on the main loop's next pass (up to a sixteenth of a second later), the 120 Hz TE re-sent it meanwhile: about 7 frame starts per 10 Hz dither flip, 70 a second at rest, which held the kernel's clock policy in its active profile (it counts 24 a second as animating) and the device warm (2026-11-01).
            if ONE_FRAME.swap(false, Ordering::AcqRel) {
                let t = ferros_sys::mmio_read(decon, TRIG_CON) as u32;
                ferros_sys::mmio_write(decon, TRIG_CON, trigger_masked(t));
            }
            FRAME_STARTS.fetch_add(1, Ordering::Release);
            ferros_sys::wake(&FRAME_STARTS, 4);
        }
        ferros_sys::irq_ack(irq);
    }
}

// ---------------------------------------------------------------- the panel thread
//
// The third thread (KERNEL.md "Servers: receive and work are different threads"): everything that talks to the panel over DSI and takes milliseconds — the brightness setting (DBV/HBM) and the screen off/on sequences, whose sleep-out needs 120 ms — runs here, so the render thread never stalls a frame on it. The render thread posts a request (a word each, a sequence bump, a wake) and carries on; screen-on ends with a re-present it asks the render thread for. The DSI link is shared with the dev ops the render thread still runs (6-10): one futex mutex orders them.
static PANEL_SEQ: AtomicU64 = AtomicU64::new(0);
/// The brightness wanted: u64::MAX none, else hbm << 16 | dbv.
static PANEL_BRIGHT: AtomicU64 = AtomicU64::new(u64::MAX);
/// The panel setting the present last chose (`present_take`), HBM << 16 | DBV, u64::MAX until its first: what a wake sends (`panel_wanted`).
static PANEL_WANT: AtomicU64 = AtomicU64::new(u64::MAX);
/// The settings sent to the panel so far (`set_panel`) and the last of them (HBM << 16 | DBV), for the kept lines (`white_line`, ambient.rs).
static PANEL_SENT: AtomicU64 = AtomicU64::new(0);
static PANEL_SENT_LAST: AtomicU64 = AtomicU64::new(u64::MAX);
/// The setting a wake gives the panel: the one the present last chose, the room's in paper; before the present's first, the brightness preference's (the same setting then: the start's present is absolute at that stop).
/// Until 2026-12-07 every wake sent the brightness preference's (the screen on after a sleep, the pipe brought up again, the panel found asleep at start), whatever the white: in paper the present had set the panel for the room's white and sends again only when that setting moves, so after a screen off and on the panel stood at the slider's setting (never under 184 cd/m2, up to high brightness mode) under pixels scaled for the room's, and in a dark room, where paper holds the panel's lowest setting and so never sends again, it stayed there.
fn panel_wanted() -> (bool, u16) {
    let w = PANEL_WANT.load(Ordering::Acquire);
    if w == u64::MAX {
        let (_, _, hbm, dbv) = brightness(ferros_sys::pref(ferros_sys::PREF_BRIGHTNESS));
        (hbm, dbv)
    } else {
        (w >> 16 & 1 == 1, w as u16)
    }
}
/// A panel setting (HBM << 16 | DBV) in words into `l`: "HBM" or "DBV A#n", or "none" for the u64::MAX of none yet.
fn say_panel(l: &mut Log, b: u64) {
    if b == u64::MAX {
        l.s(b"none");
    } else if b >> 16 & 1 == 1 {
        l.s(b"HBM");
    } else {
        l.s(b"DBV A#");
        l.dec(b & 0xFFFF);
    }
}
/// The screen wanted: 0 on, 1 off.
static PANEL_SCREEN: AtomicU64 = AtomicU64::new(0);
/// The panel thread's "screen on again, present the frame the layer holds" to the render thread.
static PANEL_REPRESENT: AtomicU64 = AtomicU64::new(0);
static DSI_LOCK: AtomicU64 = AtomicU64::new(0);
/// The panel powered up from off (state B): display on (`29`) is the panel thread's once a frame has gone out, so the panel never shows the memory it woke with.
static PANEL_ON_DUE: AtomicU64 = AtomicU64::new(0);
/// The layer pointed at a buffer of this server's (`program_layer`): from then on every frame it sends went thru the present stage.
static LAYER_POINTED: AtomicBool = AtomicBool::new(false);
/// The frame-start count just before the first shadow update that carries a buffer of this server's (`ours_requested`), u64::MAX until then: the first frame start past it is the first frame of the present stage's on the glass.
/// The panel's brightness waits for it (the panel thread's loop; docs/DISPLAY.md "The first frame from ferros").
/// Until then the layer shows the kernel's boot surface, raw 8-bit codes meant for the brightness ABL left: the start's setting is the present stage's, its peak in high brightness mode on husky (panel.rs `brightness`: up to 1472 cd/m² where the present stage puts white at a sixteenth to a half of it), so sent at the start it lit the kernel's frame at the present stage's peak for the tenth of a second until the attest screen's first frame (the owner, 2026-12-06: "a blinding screen").
static LAYER_OURS_AT: AtomicU64 = AtomicU64::new(u64::MAX);
/// The kernel has been told a frame of the present stage's started on the panel (the panel thread's loop): this server's proof for a boot slot that is proving itself.
static FRAME_PROVED: AtomicBool = AtomicBool::new(false);

/// A shadow update about to be requested (`present`, `arm`), the frame-start count read before it: the first one after the layer was pointed at a buffer of this server's is kept, and the panel thread told, so the brightness owed goes out once that frame has started.
/// On husky the trigger is masked between presents, so no frame can start between `program_layer` and this request; on akita, whose trigger stays on, a frame of the old buffer could start in the few instructions between them.
fn ours_requested(f0: u64) {
    if LAYER_POINTED.load(Ordering::Acquire) && LAYER_OURS_AT.load(Ordering::Acquire) == u64::MAX {
        LAYER_OURS_AT.store(f0, Ordering::Release);
        PANEL_SEQ.fetch_add(1, Ordering::AcqRel);
        ferros_sys::wake(&PANEL_SEQ, 1);
    }
}

/// Whether the brightness owed may go to the panel: the present stage's first frame has started (`LAYER_OURS_AT`, the count `starts` past it).
fn brightness_may_go(ours_at: u64, starts: u64) -> bool {
    ours_at != u64::MAX && starts > ours_at
}
/// The last `PANEL_SEQ` a pass of the panel thread took that ended with the screen on (a screen on finished: `screen_light` returned, woken or the pipe brought up again and display on; or the screen on already).
/// The render thread tells the app window it put behind at screen off that it is in front again only once this reaches the sequence its screen on was posted under, so its first frame lands on a live panel. A sequence, not a count: a pass that took the screen before the render thread's off and ended after it never stands for the screen on that follows.
static PANEL_LIT: AtomicU64 = AtomicU64::new(0);
/// The render thread holds a window told it is behind at screen off (`dark_front`): only then does a pass ending with the screen on ring its bell (a brightness change while on rings nothing).
static DARK_TOLD: AtomicBool = AtomicBool::new(false);

/// The panel thread's pass under sequence `seq` ended with the screen on: kept, and the render thread rung when it holds a window to tell.
fn lit(seq: u64) {
    PANEL_LIT.fetch_max(seq, Ordering::AcqRel);
    if DARK_TOLD.load(Ordering::Acquire) {
        ring_bell();
    }
}
static mut PANEL_STACK: [u8; 16384] = [0; 16384];

fn dsi_lock() {
    while DSI_LOCK.compare_exchange(0, 1, Ordering::Acquire, Ordering::Relaxed).is_err() {
        ferros_sys::wait(&DSI_LOCK, 1, 0);
    }
}
fn dsi_unlock() {
    DSI_LOCK.store(0, Ordering::Release);
    ferros_sys::wake(&DSI_LOCK, 1);
}

extern "C" fn panel(grants: u64) -> ! {
    let dsi = ferros_dsi::Dsim(DsiGrant { grants });
    if PANEL_ON_DUE.load(Ordering::Acquire) == 1 {
        // The first frame out (the frame-start interrupt's count), or a quarter second: display on, then the brightness with TE2, as after the power key.
        first_frame();
        dsi_lock();
        let on = dsi.dcs(&[0x29]).is_ok();
        let (hbm, dbv) = panel_wanted();
        set_panel(&dsi, hbm, dbv);
        // The panel's own word on it (DCS get_power_mode, G#0A: bit 7 booster, 4 sleep out, 3 normal mode, 2 display on; G#9C when all is well), and the frames seen.
        let mut pm = [0u8; 1];
        let read = dsi.read(0x0A, &mut pm).is_ok();
        dsi_unlock();
        PANEL_ON_DUE.store(0, Ordering::Release);
        let mut l = Log { grants, buf: [0; 256], n: 0 };
        l.s(if on { b"display: panel on after its first frame; power mode " } else { b"display: panel display-on stuck; power mode " });
        if read { l.hex(pm[0] as u32) } else { l.s(b"unread") }
        l.s(b", frame starts ");
        l.dec(FRAME_STARTS.load(Ordering::Acquire));
        l.s(b"\n");
        l.flush();
    }
    // akita: the panel's state as ABL left it, once frames run (the reference a later wake is read against).
    if ferros_sys::akita() {
        first_frame();
        let mut l = Log { grants, buf: [0; 256], n: 0 };
        l.s(b"display: AK3B at start");
        dsi_lock();
        ak3b_state(&dsi, &mut l);
        dsi_unlock();
        l.flush();
    }
    // The panel held to the screen wanted from the start (PANEL_SCREEN: the kernel's preference 2, the power key's, as the render thread took it before spawning this thread), not taken as awake.
    // A restarted server (`diag restart display`) finds the panel as the last one left it, which need not be the screen wanted: a power press while no server ran (the restart's kill, vault read and spawn) changes the preference with nobody to act on it, and a server killed inside its wake leaves the panel between sleep out and display on. The panel came back asleep under a screen that should be on, until 11 and 29 were sent by hand (2026-11-11).
    // Not showing with the screen wanted on: woken here as the power key wakes it. Showing with the screen wanted off: the loop's first pass puts it to sleep.
    first_frame();
    dsi_lock();
    let pm = power_mode(&dsi);
    // Showing: booster, sleep out, normal mode and display on (G#9C, as the modeset's check after a jump asks). Unread: taken as showing, as before this check.
    let mut screen_off = pm.is_some_and(|p| p & 0x9C != 0x9C);
    let wake = screen_off && PANEL_SCREEN.load(Ordering::Acquire) == 0;
    if wake {
        panel_wake(&dsi);
        screen_off = false;
    }
    dsi_unlock();
    if wake || pm.is_none() {
        let mut l = Log { grants, buf: [0; 256], n: 0 };
        match pm {
            Some(p) => {
                l.s(b"display: the panel was not showing at start with the screen on (power mode ");
                l.hex(p as u32);
                l.s(b"): woken\n");
            }
            None => l.s(b"display: the panel's power mode unread at start; taken as showing\n"),
        }
        l.flush();
    }
    // One pass of the loop before its first wait, so the screen wanted is compared with the panel as found.
    let mut seen = u64::MAX;
    loop {
        let seq = PANEL_SEQ.load(Ordering::Acquire);
        if seq == seen {
            ferros_sys::wait(&PANEL_SEQ, seq, 0);
            continue;
        }
        seen = seq;
        // The brightness only once the glass shows a frame of the present stage's (`LAYER_OURS_AT`): until then it stays owed, and the layer shows the kernel's boot surface at the brightness ABL left.
        // The request is after the frame's start, so the panel takes the new setting at a refresh after the new pixels, never before them: at worst one refresh of the new frame at the old setting.
        let ours = LAYER_OURS_AT.load(Ordering::Acquire);
        let owed = PANEL_BRIGHT.load(Ordering::Acquire) != u64::MAX;
        if ours != u64::MAX && (owed || !FRAME_PROVED.load(Ordering::Acquire)) {
            frame_after(ours);
            let started = brightness_may_go(ours, FRAME_STARTS.load(Ordering::Acquire));
            // The proof this server owes a boot slot that is proving itself (kernel proving.rs; docs/BOOT.md "The slot proves itself"): a frame the present stage composed is on the layer and the panel has started it (the frame-start interrupt's count past the shadow update that carried it). Said once, at the event; with no frame started nothing is said.
            if started && !FRAME_PROVED.swap(true, Ordering::AcqRel) {
                ferros_sys::proving::proved(ferros_sys::proving::FRAME);
            }
            if !owed {
                // Nothing owed to the panel this pass: the proof alone was looked at.
            } else if started {
                let b = PANEL_BRIGHT.swap(u64::MAX, Ordering::AcqRel);
                if b != u64::MAX {
                    dsi_lock();
                    set_panel(&dsi, b >> 16 & 1 == 1, b as u16);
                    dsi_unlock();
                }
            } else {
                // No frame started (a panel asleep sends no TE): the setting stays owed, and the next post (a screen on, the next present's) takes it.
                let mut l = Log { grants, buf: [0; 256], n: 0 };
                l.s(b"display: the brightness owed: no frame of the present stage's has started yet\n");
                l.flush();
            }
        }
        let off = PANEL_SCREEN.load(Ordering::Acquire) == 1;
        if off == screen_off {
            // The screen on already: an off and an on that came between two of this thread's passes leave nothing to do, and the window told it is behind at that off still hears the screen is back.
            if !off {
                lit(seq);
            }
            continue;
        }
        // Every screen change taken, whatever the link: until 2026-11-21 it ran only while `dsi.alive()` held and was dropped otherwise, silently and for good (nothing asked again), and the Pro's panel stayed asleep after a night's screen off until the display was restarted.
        // Each said with the link as found (console and flash log).
        screen_off = off;
        dsi_lock();
        let found = link_state(grants, &dsi);
        dsi_unlock();
        let mut l = Log { grants, buf: [0; 256], n: 0 };
        l.s(if off { b"display: screen off asked; " } else { b"display: screen on asked; " });
        found.say(&mut l);
        l.s(b"\n");
        l.flush_flash();
        if off {
            screen_dark(grants, &dsi, &found);
        } else {
            screen_light(grants, &dsi, &found);
            lit(seq);
            // Kept: what the wake left the panel at, beside the white preference (the wake's setting was the slider's in every mode until 2026-12-07, `panel_wanted`).
            // In `Log`'s own buffer: this thread never allocates (the heap is the render thread's bump).
            let mut l = Log { grants, buf: [0; 256], n: 0 };
            l.s(b"display: screen on: white preference A#");
            l.dec(ferros_sys::pref(ferros_sys::PREF_WHITE) as u64);
            l.s(b", the panel's setting sent last ");
            say_panel(&mut l, PANEL_SENT_LAST.load(Ordering::Acquire));
            l.s(b" (A#");
            l.dec(PANEL_SENT.load(Ordering::Relaxed));
            l.s(b" sent so far), the present's ");
            say_panel(&mut l, PANEL_WANT.load(Ordering::Acquire));
            l.s(b"\n");
            l.flush_flash();
        }
    }
}

/// The panel's display off and sleep in. With the link down nothing can reach the panel: said, and the next screen on brings the link up (`screen_light`).
fn screen_dark(grants: u64, dsi: &ferros_dsi::Dsim<DsiGrant>, found: &LinkState) {
    let mut l = Log { grants, buf: [0; 256], n: 0 };
    if !found.up() {
        l.s(b"display: screen off: the link is down, nothing sent; the next screen on brings it up\n");
        l.flush_flash();
        return;
    }
    dsi_lock();
    if ferros_sys::akita() {
        let mut a = Log { grants, buf: [0; 256], n: 0 };
        a.s(b"display: AK3B before its sleep");
        ak3b_state(dsi, &mut a);
        a.flush();
    }
    let _ = dsi.dcs(&[0x28]);
    let _ = dsi.dcs(&[0x10]);
    let pm = power_mode(dsi);
    dsi_unlock();
    l.s(b"display: screen off; power mode now ");
    say_pm(&mut l, pm);
    l.s(b"\n");
    l.flush_flash();
}

/// The panel showing again, from whatever state the screen's time off left it in. The link up and the panel answering: woken as the power key always woke it (`panel_wake`). The link down (the DPU's domains, DSIM_CONFIG, the TE pin, the panel's rails) or the panel not showing after its wake: the render thread brings the pipe up again as a restart does (`relink`: the modeset from reset, the panel reset and powered up when it is not showing), then display on after its first frame.
fn screen_light(grants: u64, dsi: &ferros_dsi::Dsim<DsiGrant>, found: &LinkState) {
    let mut l = Log { grants, buf: [0; 256], n: 0 };
    if found.up() {
        dsi_lock();
        panel_wake(dsi);
        let pm = power_mode(dsi);
        // akita: the panel's state after it woke (ak3b_state), against the one logged before it slept.
        if ferros_sys::akita() {
            l.s(b"display: AK3B after its wake");
            ak3b_state(dsi, &mut l);
            l.s(b"\n");
        }
        dsi_unlock();
        l.s(b"display: screen on; power mode now ");
        say_pm(&mut l, pm);
        if pm.is_some_and(showing) {
            l.s(b"\n");
            l.flush_flash();
            return;
        }
        l.s(b": not showing; the pipe brought up again\n");
        l.flush_flash();
    } else {
        l.s(b"display: screen on: the link is down; the pipe brought up again\n");
        l.flush_flash();
    }
    // akita's AK3B has no power-up from reset in ferros (docs/AK3B.md), nor has komodo's KM4: the pipe is ABL's, never rebuilt.
    if kept() {
        l.s(b"display: this panel's power-up from reset is not written; the panel left as it is\n");
        l.flush_flash();
        return;
    }
    // The render thread owns DECON: it runs the modeset between its passes and says when it is done (RELINK_DONE moves).
    let done = RELINK_DONE.load(Ordering::Acquire);
    let frames = FRAME_STARTS.load(Ordering::Acquire);
    RELINK.store(1, Ordering::Release);
    ring_bell();
    while RELINK_DONE.load(Ordering::Acquire) == done {
        ferros_sys::wait(&RELINK_DONE, done, 0);
    }
    // Powered up from reset (the modeset's `panel_on`): display on once a frame has gone out, as at the server's start, so the panel never shows the memory it woke with.
    let due = PANEL_ON_DUE.swap(0, Ordering::AcqRel) == 1;
    if due {
        frame_after(frames);
    }
    dsi_lock();
    if due {
        let _ = dsi.dcs(&[0x29]);
        let (hbm, dbv) = panel_wanted();
        set_panel(dsi, hbm, dbv);
    }
    // Left as it was by the modeset (it answered showing then) but not showing now: woken.
    let woke = !due && !power_mode(dsi).is_some_and(showing);
    if woke {
        panel_wake(dsi);
    }
    let after = link_state(grants, dsi);
    dsi_unlock();
    l.s(if due { b"display: screen on after the pipe came up again: powered up from reset, display on after a frame; " } else if woke { b"display: screen on after the pipe came up again: woken; " } else { b"display: screen on after the pipe came up again: showing; " });
    after.say(&mut l);
    l.s(b"\n");
    l.flush_flash();
}

/// Showing: booster, sleep out, normal mode and display on (G#9C, as the modeset's check after a jump asks).
fn showing(pm: u8) -> bool {
    pm & 0x9C == 0x9C
}

fn say_pm(l: &mut Log, pm: Option<u8>) {
    match pm {
        Some(p) => l.hex(p as u32),
        None => l.s(b"unread"),
    }
}

/// A frame started after `seen` (the frame-start count), or a quarter second without one, as `first_frame`.
fn frame_after(seen: u64) {
    let end = now() + freq() / 4;
    while FRAME_STARTS.load(Ordering::Acquire) == seen && now() < end {
        ferros_sys::wait(&FRAME_STARTS, seen, end);
    }
}

/// The panel thread's ask (1) for the pipe brought up again by the render thread (`relink`), and the count of those done, which the panel thread waits on.
static RELINK: AtomicU64 = AtomicU64::new(0);
static RELINK_DONE: AtomicU64 = AtomicU64::new(0);

/// The pipe brought up again as the server's start brings it up after a restart, for a screen on that found the link down or the panel not waking (`screen_light`): the DPU's domains switched on if down, the panel's rails if off, the modeset from reset (DSIM_CONFIG not running or the DPU down: `modeset::from_off`) or from the cold boot's tables (`modeset::ten_bpc` forced), the panel asked its power mode and reset and powered up when not showing, then what the server's start sets after its modeset: the other windows off, DECON's frame-start interrupt, the panel's idle floor and fixed TE, the brightness. On the render thread (it owns DECON), with the DSI lock held. Returns what it did, for the console.
fn relink(grants: u64, pipe: &Pipe, win: u32) -> alloc::vec::Vec<u8> {
    let dsi = ferros_dsi::Dsim(DsiGrant { grants });
    let mut rep = alloc::vec::Vec::new();
    let t0 = now();
    let dpu_down = ferros_sys::facts().0[30] == 1;
    if dpu_down {
        if !ferros_sys::power(cap(grants, S_DPU_POWER), true) || ferros_sys::facts().0[30] != 2 {
            rep.extend_from_slice(b"display: relink: the DPU is down and its switch did not bring it up; its registers are not touched\n");
            return rep;
        }
        rep.extend_from_slice(b"display: relink: the DPU was down: switched on\n");
    }
    let panel_cold = ferros_sys::facts().0[81] == 1;
    if panel_cold {
        if !ferros_sys::power(cap(grants, S_PANEL_POWER), true) {
            rep.extend_from_slice(b"display: relink: the panel is off and its switch did not bring it up\n");
            return rep;
        }
        PANEL_ON_DUE.store(1, Ordering::Release);
        rep.extend_from_slice(b"display: relink: the panel was off: rails on, reset, its init set next\n");
    }
    let vddd = || ferros_sys::power(cap(grants, S_PANEL_VDDD), true);
    let cold: Option<&dyn Fn() -> bool> = if panel_cold { Some(&vddd) } else { None };
    let reset = || ferros_sys::power(cap(grants, S_PANEL_POWER), true);
    let awake: Option<(&dyn Fn() -> bool, &dyn Fn() -> bool)> = if panel_cold { None } else { Some((&reset, &vddd)) };
    let from_off = dpu_down || !dsi.alive();
    // As the server's start calls it after this boot's kind (SYS_FACTS 31 = 6, the jump from Android: its DQE taken to the cold state too), so a relink leaves the pipe as a restart would.
    let android = ferros_sys::facts().0[31] == 6;
    let r = if from_off { modeset::from_off(pipe, &dsi, android, cold, awake) } else { modeset::ten_bpc(pipe, &dsi, true, true, android, cold, awake) };
    rep.extend_from_slice(&r);
    for w in 0..8u64 {
        if w != win as u64 {
            pipe.wr(S_WINCON, w * 0x1000, 0);
        }
    }
    pipe.wr(S_DECON, SHD_REG_UP_REQ, pipe.rd(S_DECON, SHD_REG_UP_REQ) | SHD_GLOBAL | 0xFF);
    pipe.wr(S_DECON, INT_EN, 0);
    pipe.wr(S_DECON, INT_PEND, !0);
    pipe.wr(S_DECON, INT_PEND_EXTRA, !0);
    pipe.wr(S_DECON, INT_EN, 1 | INT_EN_FRAME_START);
    let (_, f1) = dsi.sequence(ferros_dsi::hk3::IDLE_10);
    if f1.is_none() {
        PANEL_FLOOR.store(10, Ordering::Release);
    }
    let (_, f2) = dsi.sequence(ferros_dsi::hk3::TE_FIXED);
    let (hbm, dbv) = panel_wanted();
    let b = set_panel(&dsi, hbm, dbv);
    rep.extend_from_slice(alloc::format!("display: relink {} in {} ms; idle floor and TE {}, brightness {}\n", if from_off { "from reset" } else { "from the cold tables" }, crate::us_since(t0) / 1000, if f1.is_none() && f2.is_none() { "set" } else { "stuck" }, if b { "set" } else { "stuck" }).as_bytes());
    rep
}

/// The link and the panel as a screen change finds them: DSIM_CONFIG (and `alive`, its test), the DPU's domains (SYS_FACTS 30: 2 on, 1 down), the panel's VCI (81: 1 off), the TE pin's function (2 is DECON's) and level, the frames started, and the panel's power mode (G#0A) when it answers.
struct LinkState {
    cfg: u32,
    alive: bool,
    dpu: u64,
    vci: u64,
    te_fn: u32,
    te: u32,
    frames: u64,
    pm: Option<u8>,
}

/// The DSI lock held by the caller. The DPU's domains are read first: with them down no DSIM or DECON register is touched (the EL3 poison rule).
fn link_state(grants: u64, dsi: &ferros_dsi::Dsim<DsiGrant>) -> LinkState {
    let f = ferros_sys::facts().0;
    let mut s = LinkState { cfg: 0, alive: false, dpu: f[30], vci: f[81], te_fn: 0, te: 0, frames: FRAME_STARTS.load(Ordering::Acquire), pm: None };
    let gpp = mmio_read(cap(grants, S_GPP0), 0) as u32;
    s.te_fn = gpp >> 12 & 0xF;
    s.te = mmio_read(cap(grants, S_GPP0), GPP0_DAT) as u32 >> 3 & 1;
    if s.dpu != 1 {
        s.cfg = mmio_read(cap(grants, S_DSIM), ferros_dsi::DSIM_CONFIG as u64) as u32;
        s.alive = dsi.alive();
        s.pm = power_mode(dsi);
    }
    s
}

impl LinkState {
    /// The link up and the panel answering: the DPU's domains on, DSIM running, the TE pin DECON's, the panel's rails on, its power mode read. akita as before 2026-11-21 (the DPU on and DSIM running): its pipe is ABL's and never rebuilt (`screen_light`), and its reads may answer the previous read's.
    fn up(&self) -> bool {
        if kept() {
            return self.dpu != 1 && self.alive;
        }
        self.dpu != 1 && self.alive && self.te_fn == 2 && self.vci != 1 && self.pm.is_some()
    }
    fn say(&self, l: &mut Log) {
        l.s(b"DSIM_CONFIG ");
        l.hex(self.cfg);
        l.s(if self.alive { b" (alive)" } else { b" (NOT alive)" });
        l.s(b", DPU fact ");
        l.dec(self.dpu);
        l.s(b", panel VCI fact ");
        l.dec(self.vci);
        l.s(b", TE pin function ");
        l.dec(self.te_fn as u64);
        l.s(b" level ");
        l.dec(self.te as u64);
        l.s(b", frames ");
        l.dec(self.frames);
        l.s(b", power mode ");
        match self.pm {
            Some(p) => l.hex(p as u32),
            None => l.s(b"unread"),
        }
    }
}

/// The first frame out (the frame-start count, which the vsync thread wakes), or a quarter second without one (a frame starts on the panel's TE, which a panel asleep or off may not send).
fn first_frame() {
    let end = now() + freq() / 4;
    while FRAME_STARTS.load(Ordering::Acquire) == 0 && now() < end {
        ferros_sys::wait(&FRAME_STARTS, 0, end);
    }
}

/// The panel's power mode (DCS get_power_mode, G#0A: bit 7 booster, 4 sleep out, 3 normal mode, 2 display on), read as op 10 reads it (under the test key), twice and the second kept: a read can return the previous read's answer (akita, 2026-11-10, every register in turn). None when the panel did not answer. The DSI lock held by the caller.
fn power_mode(dsi: &ferros_dsi::Dsim<DsiGrant>) -> Option<u8> {
    let mut pm = [0u8; 1];
    let _ = dsi.dcs(&[0xF0, 0x5A, 0x5A]);
    let _ = dsi.read(0x0A, &mut pm);
    let got = dsi.read(0x0A, &mut pm).is_ok();
    let _ = dsi.dcs(&[0xF0, 0xA5, 0xA5]);
    got.then_some(pm[0])
}

/// The panel woken from its sleep in, as the power key wakes it: sleep out, its settling, on akita GPO_DC and its own, display on, the brightness; then the frame the layer holds presented again (the render thread's). The DSI lock held by the caller.
fn panel_wake(dsi: &ferros_dsi::Dsim<DsiGrant>) {
    let _ = dsi.dcs(&[0x11]);
    // The panel's sleep-out settling time before display on (DCS, 120 ms): this thread sleeps, the frames go on.
    ferros_sys::sleep_until(now() + freq() * 120 / 1000);
    // akita: GPO_DC again, as Google sends it after every sleep out (`ak3b_init_cmds`, then 110 ms). The sleep drops it from FF to 7F (read back 2026-11-10, before and after a screen off and on), and the panel lights its picture bright at the top and black at the bottom, flickering at half the rate; these five packets sent by hand brought FF and the power mode G#9F back.
    if ferros_sys::akita() {
        for p in [&[0xF0, 0x5A, 0x5A][..], &[0xB0, 0x00, 0x1F, 0xCB], &[0xCB, 0xFF], &[0xF7, 0x0F], &[0xF0, 0xA5, 0xA5]] {
            let _ = dsi.dcs(p);
        }
        ferros_sys::sleep_until(now() + freq() * 110 / 1000);
    }
    let _ = dsi.dcs(&[0x29]);
    // The brightness again, with TE2: the panel woke very dark (owner, 2026-11-01), its DBV/HBM sent only when the preference changed.
    // The setting the present last chose (`panel_wanted`), which in paper is the room's, not the slider's.
    let (hbm, dbv) = panel_wanted();
    set_panel(dsi, hbm, dbv);
    PANEL_REPRESENT.store(1, Ordering::Release);
}

/// Wait for a frame to start — the interrupt, or half a millisecond, whichever first (the count register stays the truth; the fallback keeps a missed interrupt from costing more than it used to).
fn frame_wait() {
    let seen = FRAME_STARTS.load(Ordering::Acquire);
    ferros_sys::wait(&FRAME_STARTS, seen, now() + freq() / 2000);
}

/// DSIM0 through its grant: one syscall per register access, the generic timer for the waits.
struct DsiGrant {
    grants: u64,
}

impl ferros_dsi::Link for DsiGrant {
    fn rd(&self, off: usize) -> u32 {
        mmio_read(cap(self.grants, S_DSIM), off as u64) as u32
    }
    fn wr(&self, off: usize, v: u32) {
        mmio_write(cap(self.grants, S_DSIM), off as u64, v);
    }
    fn now(&self) -> u64 {
        now()
    }
    fn freq(&self) -> u64 {
        freq()
    }
}

// DECON main (cal_9865 regs-decon.h).
const TRIG_CON: u64 = 0x0030;
const HW_TRIG_EN: u32 = 1 << 0;
const HW_TRIG_MASK: u32 = 1 << 4;
const SHD_REG_UP_REQ: u64 = 0x0050;
const SHD_GLOBAL: u32 = 1 << 31;
const SHD_CMP: u32 = 1 << 20;
const INT_PEND: u64 = 0x0070;
const INT_PEND_EXTRA: u64 = 0x0074;
// Layer DMA (regs-dpp.h).
const RDMA_IRQ: u64 = 0x0004;
const RDMA_IN_CTRL_0: u64 = 0x0008;
const RDMA_SRC_WIDTH: u64 = 0x0010;
const RDMA_SRC_OFFSET: u64 = 0x0018;
const RDMA_IMG_SIZE: u64 = 0x001C;
const RDMA_BASEADDR_P0: u64 = 0x0040;
const IDMA_FORMAT_MASK: u32 = 0x3F << 8;
const IDMA_BGRX8888: u32 = 4 << 8;
const IDMA_ROT_MASK: u32 = 0x7 << 4;
const IDMA_COMP_MASK: u32 = 0xF;
/// RDMA_IN_CTRL_0's frame alpha (bits 24-31), and opaque.
const IDMA_ALPHA_MASK: u32 = 0xFF << 24;
const IDMA_ALPHA_OPAQUE: u32 = 0xFF << 24;
/// DPP_COM_IO_CON bit 7: the DPP takes the DMA's frame alpha.
const DPP_ALPHA_SEL: u32 = 1 << 7;
const IDMA_IRQ_CLEAR: u32 = 0xDFB << 16;
/// RDMA_ENABLE: the engine busy (bit 2), and the force copying every SFR into its shadow at once (bit 4, self-clearing).
const IDMA_OP_STATUS: u32 = 1 << 2;
const IDMA_SFR_UPDATE_FORCE: u32 = 1 << 4;
/// The TE pin: GPP0 DAT bit 3.
const GPP0_DAT: u64 = 0x0004;

/// The heap's ceiling: the most the display's arc grows to for its heap (docs/ARCS.md step 2), declared in its image header (`ferros_sys::entry!` below, `grows`), so the kernel sizes the arc's window for it and maps frames only as they are asked for.
/// Until 2026-11-11 the heap was a fixed 32 MiB region the kernel granted (cachemap DISPLAY_HEAP, `display-heap`), and on the Pro that night the display panicked at start, "memory allocation of 2097152 bytes failed": the quick row's band (+4.2 MiB) and the night's other additions had taken it past 32 MiB. Nothing in the heap is DMA (the back buffer is the canvas region, the framebuffers and the phases their own), so it may lie in any frames of the pool, and move.
/// A power of two, four times the start as estimated that night (about 27 MiB in this heap on husky, COMPOSITOR.md "Memory"): room for the hit map and what comes after without a rebuild, while the window (the next power of two above it) costs addresses only.
/// 2^28 since 2026-11-18: the screenshot's offer (`offer_keep`) grows the arc by a screen's frame at the first screenshot (30.7 MiB on the Pro), on top of a heap past 64 MiB by then (the flight's plane image alone is another 30.7); under 2^27 that left the render heap's own growth a few MiB. Addresses only, as before: nothing is mapped until asked.
/// Since docs/NO-CEILINGS.md step 3 what the device holds (ferros_sys::HEAP_DEVICE; the kernel takes the least of it and its pool), refused only when the device is out.
const HEAP_CEILING: usize = ferros_sys::HEAP_DEVICE;
/// The least one grow asks for: four frames, so a heap that keeps growing asks a few times rather than once an allocation (ferros_rt asks the same way).
const HEAP_GROW_MIN: usize = 8 << 20;
/// What the kernel maps after .bss at spawn for an image whose heap grows (process.rs `HEAP_START`, 4 MiB): the console worker's and the wallpaper loader's fixed arenas live there (`heap_init`), the rest of the heap above the first stack, where the arc grows.
const HEAP_SPARE: usize = 4 << 20;
const _: () = assert!((1 << 20) + LOAD_HEAP_BYTES <= HEAP_SPARE, "the console's and the loader's arenas must fit the spare the kernel maps after .bss");

/// A bump allocator with a mark: everything allocated before `mark()` (the parsed typeface, the bars, the hit map) lives for the process; everything after it is the frame's scratch (glyph bitmaps), thrown away by `reset()` after each frame. The render thread's (`ALLOC`) grows the arc when it runs out (`more`); the console worker's and the loader's are fixed arenas.
struct Bump {
    base: UnsafeCell<usize>,
    next: UnsafeCell<usize>,
    mark: UnsafeCell<usize>,
    end: UnsafeCell<usize>,
    /// The most it ever held (`next − base`), for the heap's log lines.
    peak: UnsafeCell<usize>,
    /// Whether it may grow the arc (`ALLOC` and `RECV_HEAP`, on a kernel with SYS_ARC).
    grows: UnsafeCell<bool>,
    /// Where `reset()` takes `next` back to: the mark, or the start of the run the bump last grew into when that run does not go on from the one before (`more`).
    /// Until 2026-11-29 `reset()` went back to the mark always, and after a run of its own the frame's scratch ran from the mark's run thru every grow made for others in between (the ring's rooms, the render thread's copy of the request it runs, the offer) up to the new run: the Pro that day, a sync op's bytes written over while it ran, its reply never made, and every caller after it queued on a receive thread waiting for it.
    floor: UnsafeCell<usize>,
    /// The least one grow asks for (`more`).
    least: UnsafeCell<usize>,
}
/// A bump not yet set up (non-zero initialisers keep it in `.data`, see `ALLOC`).
const BUMP_NONE: Bump = Bump { base: UnsafeCell::new(1), next: UnsafeCell::new(1), mark: UnsafeCell::new(1), end: UnsafeCell::new(1), peak: UnsafeCell::new(1), grows: UnsafeCell::new(false), floor: UnsafeCell::new(1), least: UnsafeCell::new(HEAP_GROW_MIN) };
unsafe impl Sync for Bump {}

unsafe impl GlobalAlloc for Bump {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        // The console's worker allocates from its own arena (COMPOSITOR.md, step 1: producers off the render thread), told by its stack pointer: this bump is not shared between threads, and the render thread resets it every frame. Swash allocates as it scales a glyph, so the worker cannot draw text without a heap of its own.
        let sp = ferros_sys::stack_pointer();
        if sp.wrapping_sub(CON_STACK_LO) < CON_STACK_LEN {
            return CON_HEAP.bump(l);
        }
        // The wallpaper's loader likewise (`wall_loader`, `LOAD_HEAP`).
        if sp.wrapping_sub(LOAD_STACK_LO) < LOAD_STACK_LEN {
            return LOAD_HEAP.bump(l);
        }
        // The receive thread likewise (`RECV_HEAP`): the hit list (op 89) and the app ids' table it sweeps, and the console lines it formats.
        // Until 2026-11-29 it took from this bump, the render thread's: two threads moving one `next` with no lock, and the render thread's reset at every pass handing the list's tree to the pass's scratch while the list still walked it (the Pro that day, the display's fault in the tree's drop at the end of `hit::list`, its node's pointer a pixel's channels).
        if sp.wrapping_sub((&raw const RECV_STACK) as usize) < RECV_STACK_LEN {
            return RECV_HEAP.bump(l);
        }
        self.bump(l)
    }
    unsafe fn dealloc(&self, _: *mut u8, _: Layout) {}
}

/// The console worker's stack (its allocations are told by it) and heap. Non-zero initialisers (see `ALLOC`): until `init` no stack pointer falls in the range.
static mut CON_STACK_LO: usize = usize::MAX;
static mut CON_STACK_LEN: usize = 1;
static mut CON_STACK: [u8; 1 << 18] = [0; 1 << 18];
static CON_HEAP: Bump = BUMP_NONE;
/// The receive thread's heap (`receive`): grown from the arc as it needs, never shared, and reset after every request, so nothing on it outlives the request that made it (the app ids' table lives in an arc run of its own, hit.rs `Table`).
static RECV_HEAP: Bump = BUMP_NONE;
/// The least the receive thread's heap grows by: a list's walk of the glass holds a few KiB.
const RECV_HEAP_GROW_MIN: usize = 1 << 16;

impl Bump {
    /// The bump itself: the next aligned bytes of this arena, null when it is full (and cannot grow) or not yet set up.
    unsafe fn bump(&self, l: Layout) -> *mut u8 {
        unsafe {
            let base = *self.base.get();
            if base <= 1 {
                return core::ptr::null_mut();
            }
            loop {
                let start = (*self.next.get() + l.align() - 1) & !(l.align() - 1);
                if start + l.size() <= *self.end.get() {
                    *self.next.get() = start + l.size();
                    // WHY the max: the high water, for the log; next falls back at every reset.
                    *self.peak.get() = (*self.peak.get()).max(start + l.size() - base);
                    return start as *mut u8;
                }
                if !*self.grows.get() || !self.more(start + l.size() - *self.end.get()) {
                    return core::ptr::null_mut();
                }
            }
        }
    }

    /// The arc grown by at least `short` bytes (SYS_ARC, docs/ARCS.md): the new frames are mapped right above the old top, which is this bump's end, so the run goes on unbroken. False when the kernel refuses (the ceiling, or the pool out of frames): the allocation fails as it always did, loudly (the panic names the size).
    unsafe fn more(&self, short: usize) -> bool {
        unsafe {
            let held = *self.end.get() - *self.base.get();
            // WHY the sizes: the least a grow asks for, a quarter of what the heap holds when that is more (a heap that keeps growing asks a few times), and only what is short when that much would pass the ceiling (the kernel refuses the lot, and `short` alone may fit).
            let want = short.max(*self.least.get()).max(held / 4);
            let r = match ferros_sys::arc::grow(want) {
                Err(_) if want > short => ferros_sys::arc::grow(short),
                r => r,
            };
            let Ok((top, was)) = r else { return false };
            let arc = ferros_sys::arc_base() as usize;
            // Not where this run ends (something else grew the arc): the new frames start a run of their own, the old one's tail left unused.
            // A reset comes back to this run's start, never to the mark's run, whose end is not where this one begins (`floor`); what lies before the mark stays where it is.
            if arc + was != *self.end.get() {
                *self.next.get() = arc + was;
                *self.floor.get() = arc + was;
            }
            *self.end.get() = arc + top;
            true
        }
    }
}

impl Bump {
    fn init_at(&self, base: usize, len: usize) {
        unsafe {
            *self.base.get() = base;
            *self.next.get() = base;
            *self.mark.get() = base;
            *self.end.get() = base + len;
            *self.peak.get() = 0;
            *self.floor.get() = base;
        }
    }
    fn mark(&self) {
        unsafe {
            *self.mark.get() = *self.next.get();
            *self.floor.get() = *self.next.get();
        }
    }
    /// The scratch thrown away: `next` back to the floor, the mark or the start of the run grown since (`floor`).
    fn reset(&self) {
        unsafe { *self.next.get() = *self.floor.get() };
    }
    fn used(&self) -> usize {
        unsafe { *self.next.get() - *self.base.get() }
    }
    /// What lives for the process (to the mark), the most it ever held, and how much is mapped for it.
    fn kept(&self) -> usize {
        unsafe { *self.mark.get() - *self.base.get() }
    }
    fn peak(&self) -> usize {
        unsafe { *self.peak.get() }
    }
    fn mapped(&self) -> usize {
        unsafe { *self.end.get() - *self.base.get() }
    }
}

/// The heaps set up, first thing (owner, 2026-11-11: room that scales; docs/ARCS.md, COMPOSITOR.md "Memory"):
/// - The kernel maps `HEAP_SPARE` zeroed bytes right after .bss at spawn (an image whose heap grows starts with that much of it): the console worker's 1 MiB arena and the wallpaper loader's 2 MiB go there.
/// - The render thread's heap (`ALLOC`) starts empty at the arc's top, above the first stack, and grows the arc a few frames at a time as it fills.
/// - A kernel from before ARCS (no SYS_ARC) maps the whole declared heap after .bss instead: the render thread's heap is then the rest of it, fixed.
/// Returns the arc's top and ceiling as the kernel answered them (the top G#FFFF… on a kernel without SYS_ARC).
fn heap_init() -> (usize, usize) {
    #[cfg(target_arch = "aarch64")]
    unsafe extern "C" {
        static __image_end: u8;
    }
    // A WebAssembly module's data ends at the linker's `__heap_base`: the same place by its own name.
    #[cfg(target_arch = "wasm32")]
    unsafe extern "C" {
        #[link_name = "__heap_base"]
        static __image_end: u8;
    }
    // WHY the rounding: the kernel's zeroed tail runs to .bss's end plus 16 (payload.ld `__ferros_tail`), and the arenas start on a cache line past it.
    let spare = ((&raw const __image_end) as usize + 16 + 63) & !63;
    CON_HEAP.init_at(spare, 1 << 20);
    LOAD_HEAP.init_at(spare + (1 << 20), LOAD_HEAP_BYTES);
    let used = (1 << 20) + LOAD_HEAP_BYTES;
    let (top, ceiling) = ferros_sys::arc::size();
    if top as u64 == ferros_sys::ERR {
        // A kernel without SYS_ARC (before 2026-11-11) mapped the whole declared heap here, which is the device's since docs/NO-CEILINGS.md step 3: no such kernel runs this, and one that did is said at once.
        panic!("display: the kernel answered no arc size (SYS_ARC): the display needs a kernel from 2026-11-11 or later");
    } else {
        ALLOC.init_at(ferros_sys::arc_base() as usize + top, 0);
        unsafe { *ALLOC.grows.get() = true };
    }
    (top, ceiling)
}

/// The start's steps the heap is measured after (`heap_start_log`): the typeface parsed (and its glyph cache), the tables and the icons' mips, the bars' buffers and the quick row's sprites, the hit map (hit.rs: the glass's, and the bars' two), the rest up to the mark.
const HEAP_STEPS: usize = 5;
const HEAP_STEP_NAMES: [&[u8]; HEAP_STEPS] = [b"typeface and glyph cache ", b", tables and icons ", b", bars and quick row ", b", hit map ", b", the rest "];

/// The heap at start, once, after the mark (owner, 2026-11-11: measure it, at start and once the console and the quick row are up): what each step kept, what is mapped for it, and the arc's top and ceiling as the kernel answered them.
fn heap_start_log(log: &mut Log, at: &[usize; HEAP_STEPS], top: usize, ceiling: usize) {
    log.s(b"display: heap at start ");
    log.dec(ALLOC.kept() as u64 >> 10);
    log.s(b" KiB kept (");
    let mut was = 0;
    for (k, name) in HEAP_STEP_NAMES.iter().enumerate() {
        log.s(name);
        log.dec((at[k] - was) as u64 >> 10);
        was = at[k];
    }
    log.s(b" KiB), ");
    log.dec(ALLOC.mapped() as u64 >> 10);
    log.s(b" KiB mapped for it; console arena ");
    log.dec(CON_HEAP.mapped() as u64 >> 10);
    log.s(b" KiB, loader ");
    log.dec(LOAD_HEAP.mapped() as u64 >> 10);
    log.s(b" KiB, after .bss; ");
    if top as u64 == ferros_sys::ERR {
        log.s(b"no SYS_ARC: the whole heap mapped at spawn\n");
    } else {
        log.s(b"arc top G#");
        log.hex(top as u32);
        log.s(b" at the start, ceiling G#");
        log.hex(ceiling as u32);
        log.s(b"\n");
    }
    log.flush();
}

/// The heaps' high water as last said (`heap_water`): the render thread's, the console worker's and the loader's, in KiB.
static mut HEAP_SAID: [u64; 3] = [0; 3];

/// Said again whenever a heap's high water passed a new MiB (the frame's scratch growing, the console's arena filling as the quick row and its words come up), from the render loop's pass top; nothing on a pass where none did. One line, no allocation.
fn heap_water(log: &mut Log) {
    let now = [ALLOC.peak() as u64 >> 10, CON_HEAP.peak() as u64 >> 10, LOAD_HEAP.peak() as u64 >> 10];
    let said = unsafe { HEAP_SAID };
    if now.iter().zip(said.iter()).all(|(n, s)| n >> 10 <= s >> 10) {
        return;
    }
    unsafe { HEAP_SAID = now };
    log.s(b"display: heap high water ");
    log.dec(now[0]);
    log.s(b" KiB (kept ");
    log.dec(ALLOC.kept() as u64 >> 10);
    log.s(b", mapped ");
    log.dec(ALLOC.mapped() as u64 >> 10);
    log.s(b" of ");
    log.dec(ferros_sys::arc::size().1 as u64 >> 10);
    log.s(b"), console arena ");
    log.dec(now[1]);
    log.s(b" of ");
    log.dec(CON_HEAP.mapped() as u64 >> 10);
    log.s(b", loader ");
    log.dec(now[2]);
    log.s(b" of ");
    log.dec(LOAD_HEAP.mapped() as u64 >> 10);
    log.s(b" KiB\n");
    log.flush();
}

/// Non-zero initialisers keep these in `.data`: the flat image carries no `.bss`, and whatever the kernel copies after the code (the input) would otherwise share their bytes. `heap_init` sets the real values.
#[global_allocator]
static ALLOC: Bump = BUMP_NONE;

/// Oxanium (OFL, assets/fonts), the owner's choice for ferros's face — the same family as the "Ready?" screen — in its +glyphs cut, which adds tatau's twelve dozenal digit glyphs at G#10–G#1B, so numbers draw in the device base as glyphs (SETTINGS.md).
static FONT: &[u8] = include_bytes!("../../../assets/fonts/Oxanium-Regular+glyphs.ttf");

/// One circle of the map (SHELL.md), in world units.
#[derive(Clone, Copy)]
struct Circle {
    x: i32,
    y: i32,
    /// The place's part of a world unit, 256ths (ops 13 and 17): a circle on its way is shown where it is, not on the whole unit under it.
    fx: u8,
    fy: u8,
    /// The radius's part of a world unit, 256ths (op 17): a circle changing size on its way.
    fr: u8,
    r: u16,
    ring: u8,
    lit: u8,
    icon: u8,
    /// The circle's own turn (its icon), (cos, sin) in Q14, on top of the camera's: set by `scene move`.
    c: i16,
    s: i16,
    /// Its state (op 57, `ferros_glow::Glow` as its byte; 0 none, the theme's glow by `ring` as ever) and the count of things waiting on the person that widens a for-you glow.
    glow: u8,
    count: u16,
    /// Its loading pie (op 87, ferros_glow::pie): the three stages' shares, `Shares::DONE` while it is ready (all three whole is the icon itself); all three 0 is the not-loaded look with no pie (ferros_glow::look).
    pie: ferros_glow::pie::Shares,
}
const NO_CIRCLE: Circle = Circle { x: 0, y: 0, fx: 0, fy: 0, fr: 0, r: 0, ring: 0, lit: 0, icon: 0, c: 16384, s: 0, glow: 0, count: 0, pie: ferros_glow::pie::Shares::DONE };

/// A circle's glow, as (colour, peak, reach divisor, multiply Q16): its state's (`state_glow`), else the theme's by its ring (the lit colour for a lit circle), else none.
fn circle_glow(cir: &Circle, th: &ferros_sys::theme::Theme) -> Option<(u32, u32, i64, u32)> {
    state_glow(cir, th).or_else(|| {
        // WHY the min: `ring` is the map's byte (op 12), and the theme has three peaks; a heavier ring than the heaviest is the heaviest.
        (cir.ring > 0).then(|| (if cir.lit != 0 { th.lit & 0x00FF_FFFF } else { th.ring & 0x00FF_FFFF }, th.glow_peak[(cir.ring as usize).min(2)], GLOW_FRACTION, 0))
    })
}

/// A circle's state glow (owner, 2026-11-11, on the device: "we just need to change the colour and add the multiply for the negative channel"; then "black-none, running, 500nm, stopped, 600 and for you 400"): the theme's glow (`draw::glow_log`, its falloff, its reach of 1/`GLOW_FRACTION` of the radius, its peaks) with its colour, peak and multiply from ferros_glow, as (colour, peak, reach divisor, multiply Q16). None for a circle with no state; not running is no light, a ring of darkness (owner, 2026-11-11, on the Pro: "Glow states are perfect except for the black, needs more cowbell").
/// - Colour: the state's wavelength, its positive channels (linear VSF RGB) at the photopic luminance of the theme's ring colour (the glow every circle had), as 8-bit gamma 2 codes as the theme's colours are.
/// - Peak: running, stopped and system (the settings circle's 703 nm) the theme's thin peak (`glow_peak[1]`), for you its heavy one (`[2]`).
/// - Reach: 1/`GLOW_FRACTION` of the radius; a for-you glow's divisor shrinks with what is waiting (ferros_glow `reach`), and not running reaches `waiting_reach(1)`.
/// - Multiply: each channel the wavelength leaves negative darkens that channel of what is behind by `MULT_SHARE` at full intensity. The canvas cannot hold that per channel: a pixel is R, G, B and one α (draw.rs), `under` gives what lands behind it the same room, 1 − α, on every channel, and the wallpaper goes in at the publish thru that one room; a darkening of one channel alone needs that room per channel, three opacities a pixel. So the multiply goes in as a neutral one of the same photopic strength (what it would take from a grey plane: ferros_glow `photopic`).
fn state_glow(cir: &Circle, th: &ferros_sys::theme::Theme) -> Option<(u32, u32, i64, u32)> {
    let g = ferros_glow::Glow::from_u8(cir.glow);
    let spec = ferros_glow::spec(g)?;
    let frac = (GLOW_FRACTION as f32 / ferros_glow::reach(g, cir.count)) as i64;
    let dark = (ferros_glow::photopic(spec.mult) * 65535.) as u32;
    let peak = match spec.level {
        // Not running: no light, its darkness alone (ferros_glow `NOT_RUNNING_DEPTH`), black at α = depth times the glow's profile, under like any layer.
        ferros_glow::Level::Off => return Some((0, 0, frac, dark)),
        ferros_glow::Level::Thin => th.glow_peak[1],
        ferros_glow::Level::Heavy => th.glow_peak[2],
    };
    let lin = |v: u32| {
        let c = (v & 0xFF) as f32 * (1. / 255.);
        c * c
    };
    let y = ferros_glow::photopic([lin(th.ring >> 16), lin(th.ring >> 8), lin(th.ring)]);
    let l = ferros_glow::at_luminance(spec.colour, y).map(|v| v * ferros_glow::light(g));
    let code = |v: f32| (libm::sqrtf(v) * 255. + 0.5) as u32;
    let colour = code(l[0]) << 16 | code(l[1]) << 8 | code(l[2]);
    Some((colour, peak, frac, dark))
}


/// An icon's codes to canvas values, 16 bits: icons hold VSF RGB gamma2tanh codes (tanh(√L), bucket bottom c/256; KISTS.md "Icons"), the canvas gamma 2 working values with white at Q14, so atanh(c/256) × 16384, highlights above white kept (to about 3× white at code 255).
/// The range: c/256 is 0 to 255/256, so atanh is 0 to 3.12 and the value 0.5 to A#51_1xx, inside a u16.
fn icon_decode() -> [u16; 256] {
    let mut t = [0u16; 256];
    for (c, e) in t.iter_mut().enumerate() {
        *e = (libm::atanhf(c as f32 / 256.) * 16384. + 0.5) as u16;
    }
    t
}

/// The ferros mark's scene icon: drawn from logo.vsf's geometry (`draw::logo`), the one icon the display carries.
const ICON_FERROS: u8 = 7;
/// The scene icon of the cache's first slot; slot k is `ICON_SLOT0 + k` (owner, 2026-11-20: the display keeps the icons it is handed by their `hp`, and carries no kist's icon of its own).
const ICON_SLOT0: u8 = 0x40;
/// The cache's slots: one for each scene icon from `ICON_SLOT0` up to G#80, where the map's scene icons end (payloads/map notes.rs takes G#80 and up as none; the pucks' are from G#90), so the count is the scene's byte's, not a size chosen here.
/// A slot holds one icon at its own size, 256 x 256, as the map handed it over (256 KiB of `g2t` RGBA) and its chain (`draw::Mips`: the levels from 256 down to 4, A#91_552 texels of 8 bytes, 716 KiB), in memory asked of the arc when the slot first takes an icon (`Room`), so a deck pays for the icons it has and no more.
/// Until 2026-12-12 there were 16, made whole at the start: the Pro's deck then had 19 icons (its kists' and its pucks' own), three pairs of circles were handed one slot each, a circle showed another's icon, and every rest of the deck handed thirteen icons over again, each put throwing away every sprite and the last frame.
const ICON_SLOTS: usize = 1 << 6;
/// An icon's side in texels (ferros_kept::icon `SIDE`).
const ICON_SIDE: usize = ferros_kept::icon::SIDE;

/// One slot of the icon cache: the texels (straight `g2t` RGBA, 256 x 256) and the chain made from them.
struct IconSlot {
    texels: &'static mut [u8],
    mips: draw::Mips,
}

/// The cache's slots, made at the start; which icon each holds, by `hp` (ferros_kept::icon `Cache`); and the icon arriving in pieces (op 79). Touched on the render thread only, between frames (ops 78 and 79), as the bundle's chains were filled at a brightness change.
static mut ICON_SLOT: Option<&'static mut [Option<IconSlot>]> = None;
static mut ICON_CACHE: Option<ferros_kept::icon::Cache<()>> = None;
static mut ICON_PIECES: Option<ferros_kept::icon::Pieces> = None;

/// The one picture a page shows (ops 95 to 98, ferros_kept::picture; docs/DEVICE-PAGE.md "The picture op"): which it is and how much of it has come, and the room its texels lie in.
/// The room is asked of the arc at the length the put names (no size of its own), and is this display's from then on, as every `Room` is: let go, the picture's bytes are wiped in it and the next picture is taken into it.
/// Let go when the map says so (op 97: the Device page left, a map started again) and when another picture's first piece comes (op 96 at offset 0).
/// Touched on the render thread only (the ops run there, and `page_op` draws there).
static mut PICTURE: ferros_kept::picture::Held = ferros_kept::picture::Held::NONE;
static mut PICTURE_ROOM: Room = NO_ROOM;

/// The slot a scene icon names, when it is a slot that holds an icon.
fn icon_slot(icon: u8) -> Option<usize> {
    let k = (icon as usize).wrapping_sub(ICON_SLOT0 as usize);
    // SAFETY: the render thread's alone (ops 78 and 79 run on it, between frames).
    (k < ICON_SLOTS && unsafe { (*(&raw const ICON_CACHE)).as_ref() }.is_some_and(|c| c.get(k).is_some())).then_some(k)
}

/// A scene icon's chain, when it names a slot that holds an icon.
fn icon_mips(icon: u8) -> Option<&'static draw::Mips> {
    let k = icon_slot(icon)?;
    // SAFETY: as `icon_slot`; the slots live for the process.
    let slots: &'static [Option<IconSlot>] = unsafe { (*(&raw const ICON_SLOT)).as_deref()? };
    slots[k].as_ref().map(|s| &s.mips)
}

/// A scene icon's texels (straight `g2t` RGBA) and its side, when it names a slot that holds an icon.
fn icon(icon: u8) -> Option<(&'static [u8], usize)> {
    let k = icon_slot(icon)?;
    // SAFETY: as `icon_mips`.
    let slots: &'static [Option<IconSlot>] = unsafe { (*(&raw const ICON_SLOT)).as_deref()? };
    let t: &'static [u8] = &*slots[k].as_ref()?.texels;
    Some((t, ICON_SIDE))
}

/// A box between frames (a puck's, puck.rs `phase_due`): Some(k) while the last camera op is replayed with `draw::CLIP` set to the box, to publish that region alone into phase k (the one the next flip shows): no clear beyond the clip, no frame armed, no interaction counted, the frame's damage left as the last full op made it.
static mut CLIP_PHASE: Option<usize> = None;
/// The last frame a client sent — a camera op alone, or a batch holding one (the map's: `begin`, its overlay, the camera with the keep flag) — as it came: the boxes between frames replay it.
static mut LAST_FRAME: (Room, usize) = (NO_ROOM, 0);
/// The last plain deck frame (a batch from `begin`, or a camera op alone) as the map sent it, never emptied by the glows, the pies or the words (ops 57, 87, 17 empty `LAST_FRAME` until the next frame): what the pucks' squares are drawn again with when `LAST_FRAME` is empty, the camera as the map last showed it, the glows as they are now. A scene change (ops 12, 13) empties it as well, since its camera belongs to the scene that went: the map draws a frame after every scene it sends (the 8a, 2026-11-18: the map sent glows with no frame after them, and the pucks' squares stopped reaching the glass).
static mut LAST_DECK: (Room, usize) = (NO_ROOM, 0);
/// A frame kept for replay (`LAST_FRAME`, `LAST_DECK`): its bytes in the room, grown as frames need; refused by the arc, none kept (nothing replays, the next frame from the map draws it).
fn keep_frame(to: &mut (Room, usize), m: &[u8]) {
    to.1 = if to.0.fit(m.len()) {
        to.0.get_mut(m.len()).copy_from_slice(m);
        m.len()
    } else {
        0
    };
}
/// The op that last emptied `LAST_FRAME` (a measure, 2026-11-18: the pucks' squares stopped reaching the glass on the 8a while nothing drew the deck again).
static LAST_FRAME_CLEARED: AtomicU32 = AtomicU32::new(0);
/// Back's Escapes the apps did not use (op 76), counted; its low byte rides on op 5.
static ESC_UNUSED: AtomicU32 = AtomicU32::new(0);

/// Whether a batch (op 15) holds a camera op.
fn batch_has_camera(m: &[u8]) -> bool {
    let mut at = 1usize;
    while at + 2 <= m.len() {
        let l = u16::from_le_bytes([m[at], m[at + 1]]) as usize;
        if at + 2 + l > m.len() {
            return false;
        }
        if m.get(at + 2) == Some(&14) {
            return true;
        }
        at += 2 + l;
    }
    false
}

/// The time of day as the console's corner circle writes it, from local wall time, into `text`; returns its length. Decimal: twelve-hour h:mm:ss (the hour without a leading zero, 12 at noon and midnight). Dozenal: the day in twelfths four places deep (the dozenal hour, its twelfth, the 50 s unit, its twelfth), from the hour down, without trailing zils (owner: noon is Lun, not Lun:Zil:Zil:Zil), each place one of tatau's glyphs (U+0010 to U+001B). Hex (owner, 2026-11-10: the time follows the base): the seconds since midnight in hex, linear.
fn time_text(text: &mut [u8; 32]) -> usize {
    let (civil, sub) = ferros_sys::civil_now_or_epoch();
    let hz = freq() as i64;
    // Ticks of the counter since local midnight.
    let t = civil.second_of_day as i64 * hz + sub as i64;
    let mut n = 0;
    let mut put = |c: char, n: &mut usize| {
        let mut b = [0u8; 4];
        for &x in c.encode_utf8(&mut b).as_bytes() {
            text[*n] = x;
            *n += 1;
        }
    };
    let base = ferros_sys::pref(ferros_sys::PREF_BASE) & 0x7F;
    if base == 12 {
        // 50 s / 12 in ticks (the counter runs at 24.576 MHz: 102,400,000, exact).
        let u = t / (50 * hz / 12);
        let d = [u / 1728, (u / 144) % 12, (u / 12) % 12, u % 12];
        // The last place that is not zil; the hour always shows.
        let last = (1..4).rev().find(|&k| d[k] != 0).unwrap_or(0);
        for (k, v) in d.iter().enumerate().take(last + 1) {
            if k > 0 {
                put(':', &mut n);
            }
            put(char::from(0x10 + *v as u8), &mut n);
        }
    } else if base == 16 {
        let sod = t / hz;
        let mut started = false;
        for k in (0..5).rev() {
            let v = (sod >> (4 * k)) & 0xF;
            if v != 0 || started || k == 0 {
                started = true;
                put(char::from_digit(v as u32, 16).unwrap_or('?').to_ascii_uppercase(), &mut n);
            }
        }
    } else {
        let sod = t / hz;
        let (h, m, sec) = (sod / 3600, (sod / 60) % 60, sod % 60);
        let h12 = if h % 12 == 0 { 12 } else { h % 12 };
        if h12 >= 10 {
            put((b'0' + (h12 / 10) as u8) as char, &mut n);
        }
        put((b'0' + (h12 % 10) as u8) as char, &mut n);
        for v in [m, sec] {
            put(':', &mut n);
            put((b'0' + (v / 10) as u8) as char, &mut n);
            put((b'0' + (v % 10) as u8) as char, &mut n);
        }
    }
    n
}

/// Text centred on (cx, cy) and turned by (c, s), front to back: a squareless puck's name, which turns with its circle.
/// Draw `s` at `px` pixels with its baseline starting at (x, y), turned by (c, s) on the screen (clockwise for positive s, y down; (1, 0) upright), in `colour` (G#RRGGBB) under what is there. Returns the advance along the baseline. (The glyph engine's canvas draw, kept here since its source is shared with the pucks thru ferros_glyphs, 2026-11-18.)
#[allow(clippy::too_many_arguments)]
fn glyph_draw(g: &mut glyphs::Glyphs, px_buf: &mut [Px], width: usize, height: usize, text: &str, x: f32, y: f32, px: f32, turn: (f32, f32), colour: u32) -> f32 {
    let (bx0, by0, bx1, by1) = draw::bounds(width, height);
    let solid = draw::opaque(colour & 0x00FF_FFFF);
    g.cover(text, x, y, px, turn, |sx, sy, a| {
        // WHY the bounds: a glyph's pixels come from its outline at a pen the caller placed anywhere, so they can fall outside the canvas (or this thread's band of it); the index would then be past the buffer.
        if sx >= bx0 && sy >= by0 && sx < bx1 && sy < by1 {
            let p = &mut px_buf[sy as usize * width + sx as usize];
            *p = draw::under(*p, draw::cover(solid, a));
        }
    })
}

fn text_turned_centre(pixels: &mut [Px], width: usize, height: usize, s: &str, cx: f32, cy: f32, px: f32, turn: (f32, f32), colour: u32) {
    let g = glyph_engine();
    let tw = g.width(s, px);
    // The baseline's start in the text's own frame, (−width/2, +0.36 em) from the centre, turned onto the screen.
    let (fx, fy) = (-tw * 0.5, px * 0.36);
    let (tc, ts) = turn;
    glyph_draw(g, pixels, width, height, s, cx + tc * fx - ts * fy, cy + ts * fx + tc * fy, px, turn, colour);
}

/// A circle with no art's colour, slate grey (G#708090; owner, 2026-12-11: "slate grey for the blanks"): a kist or a puck whose icon the display does not hold.
const SLATE: u32 = 0x70_8090;

/// The map's retained scene. A static, not a heap vector: this process's heap is a bump allocator that every op resets to the mark after the typeface, so anything kept across calls on it would be overwritten by the next text op.
static mut SCENE: [Circle; 256] = [NO_CIRCLE; 256];
static mut SCENE_N: usize = 0;
/// Whether the layer is 10-bit (set once at start; `program_layer` reads it).
static mut TEN: bool = false;
/// What DECON said when a settle timed out: TRIG_CON, SHD_REG_UP_REQ, the frame-start count, the count it was waiting to move.
static mut SETTLE_TIMEOUT: [u32; 4] = [0; 4];
/// The first op 22 (a window shown), µs: [chrome, layout, settle, publish, whole], logged once by the slow-call line (2026-11-05: where the first attest frame's 177 ms goes).
static mut OP22_US: [u64; 5] = [0; 5];
/// The counter when the first window's frame was armed (raw, to line up against the kernel's press in `diag boot`).
static mut OP22_AT: u64 = 0;
/// Main loop passes, and those that could not sleep: a flip due, or a phase still owed (diagnostic, logged every ten seconds).
static mut PASSES: [u64; 3] = [0; 3];
/// The op being handled (G#EE outside the handler), and the first four times the layer was pointed at this server's buffers [counter, op] (2026-11-05: what shows ~80 ms of black before the attest screen).
static mut CUR_OP: u8 = 0xEE;
static mut FIRST_SHOWS: [(u64, u8); 4] = [(0, 0); 4];
static mut FIRST_SHOWS_N: usize = 0;
/// The camera op's last phases, microseconds: the scene, the arena reset, the copy to the framebuffer, the present.
static mut PHASE_US: [u64; 4] = [1; 4];
/// A motion's account (measuring; owner, 2026-12-23: "The pack to fit almost always jitters"; komodo on bf83a846: a pack of 13 shown frames in 217 ms with no pass over 30 ms, so no line said where the time between its camera frames went): from the first camera frame flagged moving to the first that is not, what the render thread's time went to, said in one line at that frame.
/// Whether one runs, its first frame's start, whether a frame that is not moving has ended it, and the sums: camera frames, their µs, their publishes' µs, the longest; whole replays, their µs; the pucks' boxes' µs; calls, their µs (the camera frames' among them); the flips' µs; the idle fills' µs; the passes' µs.
static mut MOTION: (bool, u64, bool, [u64; 12]) = (false, 0, false, [0; 12]);
/// The deck's last frame is being drawn again (the pass's replay): its camera op is not one of a motion's own.
static mut REPLAYING: bool = false;
/// The lifted circle (op 105): the scene circle the GPU composes in front of the deck's overlay, None for none. The render thread's alone.
pub static mut SCENE_LIFT: Option<u8> = None;
/// The deck's whole replays since the ten seconds' line, by the cause that asked (puck.rs `WHY`).
static mut AGAIN_BY: [u32; 15] = [0; 15];
/// Inside the scene: icons, discs, labels (µs, the last camera op).
static mut SCENE_US: [u64; 3] = [1; 3];
/// Measuring the pucks' redraws between frames (a clipped replay, `CLIP_PHASE`): the last one's scene (the circles reaching the clip and the list drawn), the list's part across the cores, the publish, the clear and the clip's pixels, in µs; summed by the pass that runs them and told every 64 (2026-11-20, the Pro: passes of 31 to 38 ms with no calls, several puck boxes at about 7 ms each).
static mut BOX_LAST: [u64; 5] = [0; 5];
/// A puck drag's boxes (count, µs), redrawn or published, from the finger's down: for the one kept line at its lift (`DRAG_MEASURE`).
static mut DRAG_BOX: [u64; 2] = [0; 2];
/// The circles' flips on the GPU (docs/PUCK-LAYERS.md "What is measured"): flips, their deck jobs, the GPU's µs, pixels and the render thread's own µs, summed; over a puck drag (its kept line at the lift) and since the ten-second line.
static mut DRAG_FLIP: [u64; 5] = [0; 5];
static mut FLIP_SUM: [u64; 5] = [0; 5];
/// The scene loop's µs in the last camera op by what each circle was: 0 and 1 unused since 2026-12-13 (a puck's square by bands and into its sprite, when the CPU drew them), 2 a puck's name, 3 anything else; and their sums over the redraws since the last line.
static mut SCENE_PART: [u64; 4] = [0; 4];
static mut BOX_PARTS: [u64; 4] = [0; 4];
static mut BOX_PASS: [u64; 3] = [0; 3];
/// The map's colours, the glow's strength: the theme (ferros_sys::theme).
/// The glow that replaced the ring (owner, 2026-10-23: no stroke, so circles can touch; additive glow, 1/distance): its colour, how bright one pixel out by importance (ring 1, ring 2), the distance it holds that brightness (Q8 px), and the floor where it stops. Tunables, by eye.
const GLOW_SCALE_Q8: i64 = 256;
const GLOW_FLOOR: u32 = 2;
/// The log glow (`draw::glow_log`) in place of the 1/distance one: on; how far it reaches, 1/GLOW_FRACTION of the circle's radius past its edge at every size (owner, 2026-10-24: 1/12, no minimum, no maximum); and its fade, 2^GLOW_OCT_LOG2 octaves of squared distance from full light to none (2 = four). Tunables, by eye.
const GLOW_LOG: bool = true;
const GLOW_FRACTION: i64 = 12;
/// A row's icon on a page (op 77's longer form) carries its state glow reaching 1/`PAGE_GLOW` of its radius past its edge: the deck's twelfth is a hairline at a row's size. A tunable, by eye on the Pro.
const PAGE_GLOW: i64 = 1 << 2;
const GLOW_OCT_LOG2: u32 = 2;

struct Log {
    grants: u64,
    buf: [u8; 256],
    n: usize,
}

impl Log {
    fn s(&mut self, t: &[u8]) {
        for &b in t {
            if self.n < self.buf.len() {
                self.buf[self.n] = b;
                self.n += 1;
            }
        }
    }
    /// G# hex: eight digits for a 32-bit value, sixteen when it needs them (a counter).
    fn hex(&mut self, v: impl Into<u64>) {
        let v: u64 = v.into();
        self.s(b"G#");
        for i in (0..if v >> 32 == 0 { 8 } else { 16 }).rev() {
            self.s(&[b"0123456789ABCDEF"[((v >> (i * 4)) & 0xF) as usize]]);
        }
    }
    /// A counter stamp line, to line the server's start up against the kernel's press (diag boot prints its counter).
    fn at(&mut self, what: &[u8]) {
        self.s(b"display: at ");
        self.hex(now());
        self.s(b" ");
        self.s(what);
        self.s(b"\n");
        self.flush();
    }
    fn dec(&mut self, mut v: u64) {
        let mut d = [0u8; 20];
        let mut i = d.len();
        loop {
            i -= 1;
            d[i] = b'0' + (v % 10) as u8;
            v /= 10;
            if v == 0 {
                break;
            }
        }
        let t = d;
        self.s(&t[i..]);
    }
    fn flush(&mut self) {
        let n = self.n;
        let buf = self.buf;
        console(self.grants, &buf[..n]);
        self.n = 0;
    }
    /// `flush`, and the line into the flash log too (rare lines only: each is a flash write).
    fn flush_flash(&mut self) {
        let n = self.n;
        let buf = self.buf;
        ferros_sys::console_flash(self.grants, &buf[..n]);
        self.n = 0;
    }
}

struct Pipe {
    grants: u64,
}

impl Pipe {
    fn rd(&self, slot: u64, off: u64) -> u32 {
        mmio_read(cap(self.grants, slot), off) as u32
    }
    fn wr(&self, slot: u64, off: u64, v: u32) {
        mmio_write(cap(self.grants, slot), off, v);
    }
    /// The whole layer, every word, as the kernel's modeset programs it from the oracle (dpu::decon_init) — nothing inherited: window `win` non-secure, ABL's blend function for an opaque base layer (FUNC_CON_0 G#102: function 1, alpha-multiply source 2; proven on this pipe), the full raster from (0,0), no colour map; WINCON enable on channel 0 (DMA0/DPP0); the DMA linear BGRX8888 at `fb` (translation is off, so the DMA address is the physical one), stride = width, no offset, image = raster; DPP0, SRAMC0 and HDRCOMM0 told the same size.
    /// While the phases hold no frame (`PHASE_HOLDS`) nothing is written: the layer stays on what it shows, and the frame armed after this is that one again.
    fn program_layer(&self, win: u32, fb: usize, width: u32, height: u32) {
        if unsafe { TEMPORAL && !PHASE_HOLDS } {
            return;
        }
        LAYER_POINTED.store(true, Ordering::Release);
        unsafe {
            if FIRST_SHOWS_N < 4 {
                FIRST_SHOWS[FIRST_SHOWS_N] = (now(), CUR_OP);
                FIRST_SHOWS_N += 1;
            }
        }
        let w = (win * 0x1000) as u64;
        self.wr(S_WIN, w + 0x00, 1);
        self.wr(S_WIN, w + 0x04, 0x0102);
        self.wr(S_WIN, w + 0x08, 0);
        self.wr(S_WIN, w + 0x0C, 0);
        self.wr(S_WIN, w + 0x10, (height - 1) << 16 | (width - 1));
        self.wr(S_WIN, w + 0x14, 0);
        self.wr(S_WIN, w + 0x18, 0);
        self.wr(S_WIN, w + 0x1C, 0);
        self.wr(S_WINCON, w, 1);
        let ctrl = self.rd(S_DMA0, RDMA_IN_CTRL_0);
        let ten = unsafe { TEN };
        // The layer's frame alpha opaque (IN_CTRL_0 bits 24-31, IDMA_ALPHA) and the DPP taking it (DPP_COM_IO_CON bit 7, DPP_ALPHA_SEL), as ABL leaves them (G#FF, 1; regs-dpp.h, cal_9865). Kept from whatever was there until 2026-11-04, when a jump from a screen-off Android left both 0 and every frame went out fully transparent: black.
        self.wr(S_DMA0, RDMA_IN_CTRL_0, (ctrl & !(IDMA_FORMAT_MASK | IDMA_ROT_MASK | IDMA_COMP_MASK | IDMA_ALPHA_MASK)) | IDMA_ALPHA_OPAQUE | if ten { 19 << 8 } else { IDMA_BGRX8888 });
        // A 10-bit layer keeps its two low bits only if the DPP and HDR-common blocks are told the format too (bits [2:0] = 1, ARGB8101010) with their 10 bpc bit (6); measured 2026-10-22.
        let fmt = if ten { 1 | 1 << 6 } else { 0 };
        self.wr(S_DPP0, 0x0038, (self.rd(S_DPP0, 0x0038) & !(7 | 1 << 6)) | fmt | DPP_ALPHA_SEL);
        self.wr(S_HDRCOMM0, 0x000C, (self.rd(S_HDRCOMM0, 0x000C) & !(7 | 1 << 6)) | fmt);
        self.wr(S_DMA0, RDMA_SRC_WIDTH, width);
        self.wr(S_DMA0, 0x0014, height);
        self.wr(S_DMA0, RDMA_SRC_OFFSET, 0);
        self.wr(S_DMA0, RDMA_IMG_SIZE, height << 16 | width);
        self.wr(S_DMA0, RDMA_BASEADDR_P0, fb as u32);
        self.wr(S_DPP0, 0x003C, height << 16 | width);
        // The scaler off at 1:1 (DPP_COM_SCL_* in regs-dpp.h): Android leaves it on at its last layer's ratio, which drew ferros's full-raster layer blown up (the thirty-fifth jump).
        self.wr(S_DPP0, 0x0080, 0);
        self.wr(S_DPP0, 0x0084, height << 16 | width);
        self.wr(S_DPP0, 0x0088, 1 << 20);
        self.wr(S_DPP0, 0x008C, 1 << 20);
        self.wr(S_DPP0, 0x0090, 0);
        self.wr(S_DPP0, 0x0094, 0);
        self.wr(S_SRAMC0, 0x0014, (height - 1) << 16);
        self.wr(S_HDRCOMM0, 0x0020, height << 16 | width);
    }
    /// After a jump, before the first frame: layer 0 wholly ferros's, never a word of Android's.
    /// The jump of 2026-11-20 (the Pro, b1053): the first frame was armed on DMA0 as Android left it (AFBC, both planes at its IOVA G#F900_0000, the scaler on in DPP0 and SRAMC0); that frame fetched G#F900_1F80 as a physical address, the DPU's S2MPU denied it, DMA0 stayed busy, and no frame started again.
    /// `program_layer`, then every other word ferros depends on as ferros wants it (cal_9865 regs-dpp.h): IN_CTRL_0, the DPP's IO_CON and HDR-common's format exact (no bit of Android's kept), no block mode, planes 1-3 and every stride 0, no SBWC or AFBC parameter, no AFBC recovery, the DPP's colour conversion and sub-sampling off, SRAMC's mode 0 (Android left its scaler and alpha bits on, G#3100).
    /// Then DMA0's update forced while it is idle (RDMA_ENABLE bit 4: its shadow, the copy it fetches with, takes the SFRs at once; measured on the jumped Pro), so the first frame cannot latch anything else; the DPP, SRAMC and HDR-common shadows take theirs at that frame's start.
    /// Returns RDMA_ENABLE before the force (bit 2: busy, then not forced) and the shadow's IN_CTRL_0, P0 and P1 after it.
    fn own_layer(&self, win: u32, fb: usize, width: u32, height: u32) -> [u32; 4] {
        self.program_layer(win, fb, width, height);
        let ten = unsafe { TEN };
        self.wr(S_DMA0, RDMA_IN_CTRL_0, IDMA_ALPHA_OPAQUE | 0x40 << 16 | if ten { 19 << 8 } else { IDMA_BGRX8888 });
        for off in [0x0020, 0x0024, 0x0044, 0x0048, 0x004C, 0x0050, 0x0054, 0x0058, 0x005C, 0x0064, 0x0070, 0x0080] {
            self.wr(S_DMA0, off, 0);
        }
        let fmt = if ten { 1 | 1 << 6 } else { 0 };
        self.wr(S_DPP0, 0x0038, fmt | DPP_ALPHA_SEL);
        for off in [0x0040, 0x0044, 0x0048, 0x004C, 0x0050, 0x0054, 0x0060, 0x0064] {
            self.wr(S_DPP0, off, 0);
        }
        self.wr(S_SRAMC0, 0x0010, 0);
        self.wr(S_HDRCOMM0, 0x000C, fmt);
        let en = self.rd(S_DMA0, 0x0000);
        if en & IDMA_OP_STATUS == 0 {
            self.wr(S_DMA0, 0x0000, en | IDMA_SFR_UPDATE_FORCE);
        }
        [en, self.rd(S_DMA0, 0x0408), self.rd(S_DMA0, 0x0440), self.rd(S_DMA0, 0x0444)]
    }
    /// One frame: the window's and the global shadow update, the TE trigger unmasked until a frame starts (the frame-start interrupt's count, `frame_no`) (or a quarter second), then masked again. Returns (frames advanced, RDMA_IRQ).
    fn present(&self, win: u32) -> (bool, u32) {
        let f0 = frame_no();
        ours_requested(FRAME_STARTS.load(Ordering::Acquire));
        ONE_FRAME.store(true, Ordering::Release);
        self.wr(S_DECON, SHD_REG_UP_REQ, self.rd(S_DECON, SHD_REG_UP_REQ) | SHD_GLOBAL | SHD_CMP | (1 << win));
        let t = self.rd(S_DECON, TRIG_CON);
        self.wr(S_DECON, TRIG_CON, (t & !HW_TRIG_MASK) | HW_TRIG_EN);
        let t0 = now();
        let limit = freq() / 4;
        let mut moved = false;
        while now().wrapping_sub(t0) < limit {
            if frame_no() != f0 {
                moved = true;
                break;
            }
            // Asleep between looks, not spinning: on one core a spin here starved the touch server (its reads took two and three time slices, 2026-10-23).
            frame_wait();
        }
        let t = self.rd(S_DECON, TRIG_CON);
        self.wr(S_DECON, TRIG_CON, trigger_masked(t));
        let irq = self.rd(S_DMA0, RDMA_IRQ);
        self.wr(S_DMA0, RDMA_IRQ, irq & IDMA_IRQ_CLEAR);
        (moved, irq)
    }
    /// Start a frame and return at once: the shadow update and the TE trigger unmasked; `settle` masks it again once the frame has started. Returns the frame-start count as it was, for `settle`.
    fn arm(&self, win: u32) -> u32 {
        let f0 = frame_no();
        ours_requested(FRAME_STARTS.load(Ordering::Acquire));
        ONE_FRAME.store(true, Ordering::Release);
        self.wr(S_DECON, SHD_REG_UP_REQ, self.rd(S_DECON, SHD_REG_UP_REQ) | SHD_GLOBAL | SHD_CMP | (1 << win));
        let t = self.rd(S_DECON, TRIG_CON);
        self.wr(S_DECON, TRIG_CON, (t & !HW_TRIG_MASK) | HW_TRIG_EN);
        f0
    }
    /// An armed frame that has started: mask the trigger (so the TE does not keep re-sending the same frame) and forget it. With `wait`, spin until it starts (a quarter second at most); otherwise only look.
    fn settle(&self, armed: &mut Option<u32>, wait: bool) {
        let Some(f0) = *armed else { return };
        let t0 = now();
        loop {
            if frame_no() != f0 {
                break;
            }
            if wait {
                frame_wait();
            }
            if !wait || now().wrapping_sub(t0) > freq() / 4 {
                if !wait {
                    return;
                }
                unsafe {
                    SETTLE_TIMEOUT = [self.rd(S_DECON, TRIG_CON), self.rd(S_DECON, SHD_REG_UP_REQ), frame_no(), f0];
                }
                break;
            }
        }
        let t = self.rd(S_DECON, TRIG_CON);
        self.wr(S_DECON, TRIG_CON, trigger_masked(t));
        *armed = None;
    }
    /// The first enabled window on channel 0 (the base layer ABL draws on; 5 on a cold boot).
    fn base_window(&self) -> u32 {
        for w in 0..8u32 {
            let con = self.rd(S_WINCON, (w * 0x1000) as u64);
            if con & 1 == 1 && (con >> 4) & 0xF == 0 {
                return w;
            }
        }
        5
    }
    fn te(&self) -> bool {
        self.rd(S_GPP0, GPP0_DAT) >> 3 & 1 == 1
    }
}

/// The typeface's glyph engine (glyphs.rs: swash, outlines turned before rasterising, cached), made once at start.
static mut GLYPHS: Option<glyphs::Glyphs> = None;
fn glyph_engine() -> &'static mut glyphs::Glyphs {
    unsafe { (*(&raw mut GLYPHS)).as_mut().expect("glyphs") }
}
/// A handle standing for the typeface at the call sites (the engine itself is the static above).
struct Font;

/// Text into the canvas, front to back (under what is there), upright, left-aligned at (x, baseline). Returns the advance.
fn text(c: &mut Canvas, _font: &Font, s: &str, x: f32, baseline: f32, px: f32, colour: u32) -> f32 {
    let (w, h) = (c.width, c.height);
    glyph_draw(glyph_engine(), c.pixels, w, h, s, x, baseline, px, (1.0, 0.0), colour)
}

/// Square root by Newton on plain multiplies and divides. On husky, 2026-10-17, both `libm::sqrtf` and an inline `fsqrt` returned 0 for every input in this process while `libm::tanhf`/`exp2f`/`log2f` and fontdue's arithmetic were right — unexplained; `fsqrt_probe` records it per boot.
fn sqrt(x: f32) -> f32 {
    if x <= 0.0 {
        return 0.0;
    }
    let mut r = if x > 1.0 { x } else { 1.0 };
    for _ in 0..24 {
        r = 0.5 * (r + x / r);
    }
    r
}

#[cfg(target_arch = "aarch64")]
fn fsqrt_probe(x: f32) -> f32 {
    let r: f32;
    unsafe { core::arch::asm!("fsqrt {0:s}, {1:s}", out(vreg) r, in(vreg) x, options(pure, nomem, nostack)) };
    r
}

/// The WebAssembly build's twin: the machine's own root there.
#[cfg(target_arch = "wasm32")]
fn fsqrt_probe(x: f32) -> f32 {
    libm::sqrtf(x)
}

/// tanh from the exp2 that works: tanh(x) = (e^{2x} − 1) / (e^{2x} + 1).
fn tanh(x: f32) -> f32 {
    if x > 10.0 {
        return 1.0;
    }
    let e = libm::exp2f(2.0 * x * core::f32::consts::LOG2_E);
    (e - 1.0) / (e + 1.0)
}


/// The panel's measured transfer (DISPLAY-CALIB.md): relative luminance → 8-bit code, γ 2.185.
fn panel_code(y: f32) -> u32 {
    let y = if y.is_nan() || y < 0.0 { 0.0 } else if y > 1.0 { 1.0 } else { y };
    let c = pow(y, 1.0 / 2.185) * 255.0 + 0.5;
    if c.is_nan() { 0 } else if c > 255.0 { 255 } else { c as u32 }
}

/// The display curve with a knee (DISPLAY-DESIGN.md §6): linear up to white, the tanh shoulder only above it, reaching the peak at gamma2tanh's top (9.6× white). `white` = white's share of the peak (1/H); `k` sets how gently the shoulder begins (0.35: half-way to the peak near 4× white). Below white this is exactly the linear curve — same black, same slope — so SDR is untouched; the encoding's own tanh(√L)² curve was tried first and lifts the midtones by up to 1.74× (the owner saw it on the card, 2026-10-17).
fn knee(l: f32, white: f32, k: f32) -> f32 {
    if l <= 1.0 {
        return white * l;
    }
    let h = 1.0 / white;
    let top = tanh(k * (9.6 - 1.0));
    white * (1.0 + (h - 1.0) * tanh(k * (l - 1.0)) / top)
}

/// The highlight test card. Scene light L across the width on a log scale, −6 stops to +3.26 (9.6× white, gamma2tanh's top). Top half: the display curve, Y/peak = tanh²(√(L/H)) with H = 1.75 — slope 1 at black, white at 41 % of the peak, the stops above rolled smoothly, nothing clipped. Bottom half: linear at the same white, clipped at the peak. A 12-pixel line of code 255 between them is the peak itself. Ticks (dark lines) at L = 1, 2, 4, 8.
fn testcard(pixels: &mut [Px], width: usize, height: usize) {
    let stops_lo = -6.0f32;
    let stops_hi = libm::log2f(9.6);
    for x in 0..width {
        let stops = stops_lo + (stops_hi - stops_lo) * x as f32 / (width - 1) as f32;
        let l = libm::exp2f(stops);
        // The owner's curve (2026-10-17): Y/peak = tanh(L/H), H = peak ÷ white — smooth everywhere, never clips, white at tanh(1/H) of the peak (52 % at H = 1.75 against 57 % linear).
        // Top: the display curve (DISPLAY-DESIGN.md §6), tanh in gamma-2 space, Y/peak = tanh²(√(L/H)). Bottom: linear at the same white, clipped at the peak — the reference the roll-off is judged against.
        let b = tanh(sqrt(l / 1.75));
        let white = tanh(sqrt(1.0 / 1.75));
        let top = panel_code(b * b);
        let bottom = panel_code(l * white * white);
        let tick = [0.0f32, 1.0, 2.0, 3.0].iter().any(|t| libm::fabsf(stops - t) < 0.004);
        for y in 0..height {
            let band = y * 8 / height;
            let c = if y < height / 2 { top } else { bottom };
            // A hairline tick where L is a power of two from white, in the two middle bands only.
            let c = if tick && (band == 3 || band == 4) { 0 } else { c };
            // The panel's peak, code 255, as a 12-pixel line between the halves: the reference both ramps' tops are judged against.
            let c = if y >= height / 2 - 6 && y < height / 2 + 6 { 255 } else { c };
            // The panel's code itself, baked as it is (bake.rs: the canvas holds the panel's codes, `code << 8`), no bake on it: the card is the panel's measured curve, applied above.
            pixels[y * width + x] = 0xFFFF << 48 | (c as u64) << 8 | (c as u64) << 24 | (c as u64) << 40;
        }
    }
}

/// The present stage's policy (DISPLAY-CALIB.md, "Decided", 2026-10-22): the panel driven at its measured peak (HBM: 1467 cd/m² of native white on this unit) and white at 133 cd/m².
const PEAK_NITS: f32 = 1467.0;
const WHITE_NITS: f32 = 133.0;
/// White is equal-energy E (owner): solved from the panel's measured spectra under VSF's observer (Stockman & Sharpe 10°, `tools/panel-white`, the DBV 3307 readings), E needs R 1.0, G 0.7394, B 0.8172 of each channel's light — the ODT's row sums below; E keeps 80.1 % of native white's light, which is the peak the roll-off lands on. On the code they are g^(1/2.19), Q15: the ramps (op 21) apply them to the one table directly.
fn e_code_q15() -> [u32; 3] {
    // akita's from its own profile (tools/panel-white at DBV 3175, γ 2.23, 2026-11-08): E white keeps 81.1 % of its native white's light.
    if ferros_sys::akita() { [32768, 28858, 29589] } else { [32768, 28548, 29883] }
}

/// The present stage's one table: a 16-bit working value (gamma 2, white = 1.0 = Q14 16384, up to 4.0 = 16× white in light) to a 10-bit panel code with 4 fraction bits (Q4, 0..16368), before the white point. One entry folds the whole display transform: the roll-off, Y/peak = tanh²(a·v), always on, with infinity on the panel's peak and `a` solved so white lands exactly on its share of it, tanh²(a) = white ÷ peak, a = atanh(√(white/peak)) (owner, 2026-10-22: at the brightest setting white is half the peak); then the panel's 1/2.19. Shared by the three channels (their curves agree within the instrument's noise); E's per-channel gains come after it. Built once, here, with f32; everything per pixel is integer.
/// The brightness (preference 3) the one table was last built for: a brightness change builds only the present stage's tables (`odt_tables`), and the ramps (op 21), the table's one reader, build it again when it is stale (owner, 2026-11-08: 65536 tanh and pow at every 32nd of a stop of the slider, for nothing).
static mut LUT_FOR: u8 = 0;

fn build_lut(lut: &mut [u16], white: f32, peak_e: f32) {
    let k = libm::atanhf(sqrt((white / peak_e).min(0.999)));
    let g = 2.0 / panel_gamma();
    for (i, e) in lut.iter_mut().enumerate() {
        let y = tanh(i as f32 / 16384.0 * k);
        let q = pow(y, g) * 1023.0 * 16.0 + 0.5;
        *e = if q.is_nan() || q < 0.0 { 0 } else if q > 16368.0 { 16368 } else { q as u16 };
    }
}

/// The panel's brightness: high brightness mode with DBV G#FFF, or normal mode at `dbv`. TE2 with it.
/// On akita's AK3B only the DBV, as Google's `ak3b_set_brightness` sends it (`51`, big-endian, no test key): WRCTRLD stays ABL's G#20 (BCTRL, no dimming, no HBM, read back 2026-11-08), and HK3's TE2 is not sent (AK3B's B9 is its TE select).
fn set_panel(dsi: &ferros_dsi::Dsim<DsiGrant>, hbm: bool, dbv: u16) -> bool {
    PANEL_SENT.fetch_add(1, Ordering::Relaxed);
    PANEL_SENT_LAST.store((hbm as u64) << 16 | dbv as u64, Ordering::Release);
    if kept() {
        // WRCTRLD as Google's ak3b_update_wrctrld: BCTRL always, HBM G#C0 with it.
        // komodo's KM4 takes the same two packets (Google's `km4_update_wrctrld` and `gs_dcs_set_brightness`: G#53 with G#20 and the HBM bits, G#51 big-endian, no test key).
        return dsi.dcs(&[0x53, if hbm { 0xE0 } else { 0x20 }]).and_then(|_| dsi.dcs(&[0x51, (dbv >> 8) as u8, dbv as u8])).is_ok();
    }
    let r = dsi.dcs(&[0xF0, 0x5A, 0x5A]).and_then(|_| dsi.dcs(&[0x53, if hbm { 0xE0 } else { 0x20 }])).and_then(|_| dsi.dcs(&[0x51, (dbv >> 8) as u8, dbv as u8])).and_then(|_| dsi.dcs(&[0xF0, 0xA5, 0xA5]));
    te2(dsi);
    r.is_ok()
}

/// akita's AK3B read back into `l` (owner, 2026-11-10: after a screen off and on the 8a showed the picture bright at the top and black at the bottom, flickering at half the rate, until a reboot; its power mode read G#9F, awake and on, so the readback is of what Google's driver sends at every wake and ferros does not): the power mode, the DSI error count, DBV, WRCTRLD, the frequency select, the TE select, the pulse settings (F2 at G#0B, BD at G#01 and G#2F), AOD without blink (BB at G#03) and GPO_DC (CB at G#1F), the offset ones addressed by `B0` as Google writes them. Each read twice and the second kept: on akita a read returned the previous read's answer (2026-11-10, op 10, every register in turn).
fn ak3b_state(dsi: &ferros_dsi::Dsim<DsiGrant>, l: &mut Log) {
    const READS: [(u8, u8, u8); 11] = [(0x0A, 0, 1), (0x05, 0, 1), (0x52, 0, 2), (0x54, 0, 1), (0x60, 0, 2), (0xB9, 0, 1), (0xF2, 0x0B, 3), (0xBD, 0x01, 4), (0xBD, 0x2F, 1), (0xBB, 0x03, 2), (0xCB, 0x1F, 1)];
    let mut h = |l: &mut Log, b: u8| l.s(&[b"0123456789ABCDEF"[(b >> 4) as usize], b"0123456789ABCDEF"[(b & 15) as usize]]);
    let _ = dsi.dcs(&[0xF0, 0x5A, 0x5A]);
    l.s(b" (G#)");
    for &(reg, off, n) in READS.iter() {
        let mut b = [0u8; 4];
        let mut got = Err(0);
        for _ in 0..2 {
            if off != 0 {
                let _ = dsi.dcs(&[0xB0, 0x00, off, reg]);
            }
            got = dsi.read(reg, &mut b[..n as usize]);
        }
        l.s(b" ");
        h(l, reg);
        if off != 0 {
            l.s(b"@");
            h(l, off);
        }
        l.s(b":");
        match got {
            Ok(k) => b[..k].iter().for_each(|&v| h(l, v)),
            Err(_) => l.s(b"--"),
        }
    }
    let _ = dsi.dcs(&[0xF0, 0xA5, 0xA5]);
    l.s(b"\n");
}

/// What Google's driver sends AK3B at every wake after its sleep out (panel-google-ak3b.c `ak3b_enable`), less the reset, the DSC and PPS (the picture decodes right) and the local HBM: GPO_DC and its 110 ms, HS60, TE on, the column and page window, AOD without blink, then `ak3b_update_wrctrld`'s pulse settings (EVT1 and later, no local HBM) and WRCTRLD. ferros sends none of it at a wake; a test by hand (op 26 with 1) until the readback says which part a sleep loses.
fn ak3b_wake(dsi: &ferros_dsi::Dsim<DsiGrant>, hbm: bool) -> bool {
    let on = [0xF0, 0x5A, 0x5A];
    let off = [0xF0, 0xA5, 0xA5];
    let steps: [&[u8]; 25] = [
        &on, &[0xB0, 0x00, 0x1F, 0xCB], &[0xCB, 0xFF], &[0xF7, 0x0F], &off,
        &on, &[0x60, 0x08, 0x00], &[0xF7, 0x0F], &off,
        &[0x35], &[0x2A, 0x00, 0x00, 0x04, 0x37], &[0x2B, 0x00, 0x00, 0x09, 0x5F],
        &on, &[0xB0, 0x00, 0x03, 0xBB], &[0xBB, 0x01, 0x0C], &off,
        &on, &[0xB0, 0x00, 0x0B, 0xF2], &[0xF2, 0x0C, 0x00, 0x24], &[0xB0, 0x00, 0x01, 0xBD], &[0xBD, 0x81, 0x01, 0x03, 0x03], &[0xB0, 0x00, 0x2F, 0xBD], &[0xBD, 0x02], &[0x60, 0x08, 0x00], &[0xF7, 0x0F],
    ];
    let mut ok = true;
    for (i, s) in steps.iter().enumerate() {
        ok &= dsi.dcs(s).is_ok();
        // GPO_DC's settling (Google: "Delay 110 ms after sending GPO_DC settings").
        if i == 4 {
            ferros_sys::sleep_until(now() + freq() * 110 / 1000);
        }
    }
    ok &= dsi.dcs(&off).is_ok();
    ok & dsi.dcs(&[0x53, if hbm { 0xE0 } else { 0x20 }]).is_ok()
}

/// The panel's TE2 output, the beat the under-display light and proximity sensor (TMD3719) times its bursts to: on, changeable, rising edge G#10 and falling G#30 lines into the frame (panel-google-hk3.c `hk3_update_te2_internal`; ABL leaves it off, and without it the sensor never measured, 2026-10-24). Sent with the brightness and after every display on.
/// The panel's auto-rate floor as its scripts last set it (HK3's IDLE scripts: 30, 10 or 1 Hz), 0 for a manual rate (REFRESH_120, REFRESH_60, IDLE_EXIT); `te2` chose TE2's option by it until TE2 went fixed in every state (2026-12-05).
static PANEL_FLOOR: AtomicU32 = AtomicU32::new(0);

/// TE2 fixed in every state (G#51, both edge pairs at G#22, the HS edges rising G#10 and falling G#30), so TE2 marks the panel's own emission cycle at a fixed time and the light sensor's integration lands in the dark slot at a fixed delay.
/// A deliberate departure from Google's rule (`hk3_get_te2_option`: fixed only with early exit and a floor under 30 Hz, changeable otherwise): their sensor window never used the slot; ours does. Measured by the duty agent (DISPLAY-CALIB.md section 8, commit 36413c4f): with TE2 fixed the dark slot sits 260 to 555 µs after the rise at the idle floor, at a manual 60 and at a manual 120 Hz, 5 percent deep each; with TE2 changeable it smeared to a quarter at the idle floor and moved to 7942 µs at 60 Hz, where the sensors' window (366 to 515 µs) caught lit integrations.
/// Until 2026-12-05 it always wrote changeable (undoing the IDLE scripts' fixed TE2); that morning by the floor, as Google; since the measurement fixed always. The rate and idle ops send it after their scripts (`PANEL_FLOOR` is kept for them and the console).
fn te2(dsi: &ferros_dsi::Dsim<DsiGrant>) {
    if kept() {
        return;
    }
    let _ = dsi.dcs(&[0xF0, 0x5A, 0x5A]);
    let _ = dsi.dcs(&[0xB0, 0x00, 0x42, 0xF2]);
    let _ = dsi.dcs(&[0xF2, 0x0D]);
    let _ = dsi.dcs(&[0xB0, 0x00, 0x01, 0xB9]);
    let _ = dsi.dcs(&[0xB9, 0x51]);
    let _ = dsi.dcs(&[0xB0, 0x00, 0x22, 0xB9]);
    let _ = dsi.dcs(&[0xB9, 0x00, 0x10, 0x00, 0x30, 0x00, 0x10, 0x00, 0x30]);
    let _ = dsi.dcs(&[0xF0, 0xA5, 0xA5]);
}

/// The present's parameters as the render thread last set them (`present_take`), and what a pass owes the console and the glass for them.
struct PresentState {
    bright: u8,
    white_mode: u8,
    applied: ambient::Target,
    /// The panel's setting last sent (HBM, DBV): a change of the present that keeps it sends nothing to the panel.
    panel: (bool, u16),
    /// The phase current when the last change was taken: a frame published since carried it.
    phase: usize,
    /// The last change this pass, a person's own among them (`said`), and how many were taken in all and between calls.
    last: Option<PresentSet>,
    said: bool,
    steps: u32,
    in_calls: u32,
    /// When the roll-off's fit was last said (`fit_line`): with a person's change, else at most once a second as the room moves.
    fit_said: u64,
}

/// One change of the present (`present_take`), for the console.
#[derive(Clone, Copy)]
struct PresentSet {
    said: bool,
    b: u8,
    wm: u8,
    /// The white preference before this change (the same as `wm` when only the brightness or the room moved).
    was: u8,
    want: ambient::Target,
    white: f32,
    peak_e: f32,
    hbm: bool,
    dbv: u16,
    set_us: u64,
    /// The roll-off polynomials' worst errors (present.rs `set`): the room's and the absolute windows', of the peak and relative; None for paper's clip or no set of their own.
    fit: (Option<(f32, f32)>, Option<(f32, f32)>),
}

/// The brightness (preference 3) and the display's white (preference 11, ambient.rs) as the present stage's parameters (present.rs), taken when either or the room's target moved: the room's roll-off for the white, the ODT after the room's adaptation, the absolute windows' own set (the set stop thru the ODT alone) while the white is not absolute; the panel's setting when it moved; every phase owed the whole screen. Nothing is baked again and no window is told. About a millisecond (a new light table when the white moved); the publish is the caller's, once a shown frame. The render thread's, before each call and at the pass's end.
fn present_take(st: &mut PresentState, width: usize, height: usize) -> Option<PresentSet> {
    let b = ferros_sys::pref(ferros_sys::PREF_BRIGHTNESS);
    let wm = ferros_sys::pref(ferros_sys::PREF_WHITE);
    let want = ambient::target(wm, b);
    if b == st.bright && wm == st.white_mode && want == st.applied {
        return None;
    }
    // A change of the person's own (the slider, the preference) says its line; the room's moves say theirs on the ambient thread's line.
    let said = b != st.bright || wm != st.white_mode;
    let was = st.white_mode;
    st.bright = b;
    st.white_mode = wm;
    st.applied = want;
    st.steps += 1;
    let t0 = now();
    // One law for every mode (the owner, 2026-12-08: "paper should def max out where absolute does and have the high end rolloff so we don't crush highlights."): the white (the slider's, or the room's for paper, `ambient::target`) thru `brightness_f`, so the panel never goes under an eighth of its peak, every dimmer step is the pixels', and light past white rolls off into the panel's headroom.
    // Until then paper set the panel so its full code was the room's white and clipped above it (his word of 2026-12-04, "Should be no highlight headroom either"), which took the panel to its dimmest setting in a dim room (DBV 196, 1.9 cd/m², the Pro's kept log of 2026-12-08), far under the eighth he capped the dim at on 2026-11-08, where he saw every black of the deck a dark grey green and absolute, at the bottom of its slider, black.
    let (how, white, peak_e, hbm, dbv) = {
        let (white, peak_e, hbm, dbv) = brightness_f(want.v);
        (present::Light::Tanh(odt::roll_off(white, peak_e)), white, peak_e, hbm, dbv)
    };
    // The absolute windows (ferros_sys `window::ABSOLUTE`; owner, 2026-12-04, the camera): E at the set stop thru the ODT alone, on the panel setting the room's white chose. The paper white sets the slider aside (`ambient::target`), so in a dim room the panel's peak (never under an eighth of HBM) can be under a bright set stop's white: the roll-off then holds their white at the peak (`odt::roll_off`), its headroom gone until the room's white rises.
    let abs = (wm != ferros_sys::WHITE_ABSOLUTE).then(|| (odt::roll_off(brightness(b).0, peak_e), odt::odt()));
    // What an absolute window is presented with, for whoever watches (op 102, absolute.rs): its own set's white and gain, or the room's while the white is absolute and such a window takes the room's set.
    {
        let w = if abs.is_some() { brightness(b).0 } else { white };
        absolute::set(w, peak_e, odt::roll_off(w, peak_e));
    }
    let o = odt::odt();
    let ad = want.adapt();
    // The ODT after the adaptation: panel rows by VSF columns, o · adapt.
    let m: [[f32; 3]; 3] = core::array::from_fn(|r| core::array::from_fn(|c| o[r][0] * ad[0][c] + o[r][1] * ad[1][c] + o[r][2] * ad[2][c]));
    let fit = present::set(how, m, abs);
    ambient::PANEL_NITS.store((peak_e / e_light()).to_bits(), Ordering::Release);
    ambient::WHITE_V.store(want.v.to_bits(), Ordering::Release);
    PANEL_WANT.store((hbm as u64) << 16 | dbv as u64, Ordering::Release);
    // The panel's own setting, by the panel thread, only when it moved.
    if (hbm, dbv) != st.panel {
        st.panel = (hbm, dbv);
        PANEL_BRIGHT.store((hbm as u64) << 16 | dbv as u64, Ordering::Release);
        PANEL_SEQ.fetch_add(1, Ordering::AcqRel);
        ferros_sys::wake(&PANEL_SEQ, 1);
    }
    let full = draw::Rect::full(width, height);
    unsafe {
        PHASE_DIRTY = [full; PHASES];
        clean_reset_all();
    }
    Some(PresentSet { said, b, wm, was, want, white, peak_e, hbm, dbv, set_us: crate::us_since(t0), fit })
}

/// A change of the white preference, kept (the flash log; 2026-12-07, the owner's Pro in paper: "when I move around, nothing happens. Dark room, no change", and nothing in the device's log to tell why): what the present set for it, what went to the panel, and the estimate's own account (ambient.rs `MADE`, `SEEN_AT`), so the line at the switch into paper and the one at the switch out of it say between them whether the estimates kept coming, whether they moved, and whether the panel was sent them.
/// The render thread's, a line a change of the preference.
fn white_line(grants: u64, t: &PresentSet) {
    let name = |m: u8| if m == ferros_sys::WHITE_PAPER { "paper" } else if m == ferros_sys::WHITE_AMBIENT { "ambient" } else { "absolute" };
    // An age in ms, or "never" for the zero of none yet.
    let age = |at: u64| if at == 0 { alloc::string::String::from("never") } else { alloc::format!("A#{} ms ago", crate::us_since(at) / 1000) };
    let e = ambient::est();
    let panel_words = |b: u64| {
        let mut l = Log { grants, buf: [0; 256], n: 0 };
        say_panel(&mut l, b);
        alloc::string::String::from_utf8_lossy(&l.buf[..l.n]).into_owned()
    };
    ferros_sys::console_flash(
        grants,
        alloc::format!(
            "display: white {} to {}: white {:.3} cd/m2, E peak {:.1}, the panel {} (sent last {}, A#{} sent so far), illuminant {:.3} {:.3} {:.3}; the room's estimate lux {:.2} weight {:.3}, A#{} made (the newest {}), A#{} published, sums begun again A#{}; the chip's integrations to A#{} (the newest frame {})\n",
            name(t.was),
            name(t.wm),
            t.white,
            t.peak_e,
            panel_words((t.hbm as u64) << 16 | t.dbv as u64),
            panel_words(PANEL_SENT_LAST.load(Ordering::Acquire)),
            PANEL_SENT.load(Ordering::Relaxed),
            t.want.gains[0],
            t.want.gains[1],
            t.want.gains[2],
            e.lux,
            e.weight,
            ambient::MADE.load(Ordering::Relaxed),
            age(ambient::MADE_AT.load(Ordering::Acquire)),
            ambient::MOVED.load(Ordering::Relaxed),
            ambient::BEGUN_AGAIN.load(Ordering::Relaxed),
            ambient::SEEN_TOTAL.load(Ordering::Relaxed),
            age(ambient::SEEN_AT.load(Ordering::Acquire)),
        )
        .as_bytes(),
    );
}

/// The roll-off's fit on the console (present.rs `fit`, owner 2026-12-05): its degree and worst error over the set's range, of the peak and relative, the room's and the absolute windows'.
fn fit_line(log: &mut Log, fit: (Option<(f32, f32)>, Option<(f32, f32)>)) {
    let one = |f: Option<(f32, f32)>| match f {
        Some((w, r)) => alloc::format!("worst error {w:.1e} of the peak ({r:.1e} relative)"),
        None => alloc::string::String::from("a clip at white, no curve"),
    };
    let abs = match fit.1 {
        Some(_) => one(fit.1),
        None => alloc::string::String::from("the room's"),
    };
    log.s(alloc::format!("display: present roll-off poly: degree A#{}, the room's {}; the absolute windows' {}\n", present::DEG, one(fit.0), abs).as_bytes());
    log.flush();
}

/// The old present's dither, kept for the ramps (op 21) and the start-up bench's "before" (the present's own since 2026-11-12 is neon.rs `BLUE` and `TURN`: a 16 × 16 blue-noise field of every 256th of a code, its two low bits turned each phase). The ordered 4×4 dither (Bayer), in sixteenths. The table's Q4 10-bit code is a Q6 8-bit code; the threshold (×4, in 64ths) is added before the six fraction bits are dropped, so each 4×4 cell (0.2 mm at 489 ppi) carries four bits below the 8-bit code the link takes: 12 bits effective. The DQE's own dither is in shift mode (kernel `start_home`), passing these 8 bits thru untouched: two ordered dithers stacked partly cancelled into visible steps (owner's eyes, 2026-10-22).
const BAYER: [[u16; 4]; 4] = [[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]];

/// A Q4 10-bit code (= Q6 8-bit) to the 10-bit word's code: dithered to 8 bits by the threshold `th` (0-63, in 64ths of an 8-bit step), the two low bits zero for the DQE's truncation.
#[inline(always)]
fn dither8(q4: u32, th: u32) -> u32 {
    ((q4 + th) >> 6).min(255) << 2
}

/// The temporal dither (owner, 2026-10-22): four frames, flipped every 100 ms. The old one (the ramps' and the bench's; the present's since 2026-11-12 is neon.rs `TURN`): each pixel's threshold is its 4×4 Bayer level (4 bits, ×4) plus a temporal rank (2 bits) that differs from frame to frame, so over the four frames the pixel shows all 64 levels of the six fraction bits: 8-bit codes on the link, 14 bits effective. The rank's order is offset per 4×4 cell, so no frame is darker or lighter than another as a whole.
const PHASES: usize = 4;
const TEMPORAL_RANK: [u32; 4] = [0, 2, 1, 3];

#[inline(always)]
fn threshold(x: usize, y: usize, k: usize) -> u32 {
    BAYER[y & 3][x & 3] as u32 * 4 + TEMPORAL_RANK[(k + (x >> 2) + (y >> 2)) & 3]
}

/// The four phase frames (`display-phases`), each 16 MiB apart; set at start when the region is granted.
static mut PHASE_BASE: [usize; PHASES] = [1; PHASES];
static mut TEMPORAL: bool = false;
/// A client has drawn (the op handler's `client_owned`, readable outside its closure): until then nothing flips, so the boot ring stays up.
static mut CLIENT_DREW: bool = false;
/// The phase on the layer now.
static mut CUR_PHASE: usize = 0;
/// The phase `CUR_PHASE` names holds a frame: set where a phase that was published becomes the current one (`publish_next`, an app's show, a flip, a degauss step), or the phases were written whole some other way (the ramps, a development drawing, the layer owned after a jump).
/// Until then the layer is not pointed at a phase (`Pipe::program_layer`): the phases start as black words, and a deck frame the GPU has not taken yet writes none (`publish10x4`), so the layer stays on the kernel's boot ring (owner, 2026-12-10: "GPU doesn't come up, sticks on boot circle").
static mut PHASE_HOLDS: bool = false;

/// The buffer the layer should show: the current phase when the temporal dither is on, else the one framebuffer.
fn layer_fb(fb: usize) -> usize {
    unsafe {
        if TEMPORAL {
            // The hit map's development view: its phase painted whole as it comes round (hit.rs `on_layer`), before the layer reads it.
            // The fade view (op 101): the phase darkened a step first, so the hit map's own paint, when this is its phase, is not darkened.
            hit::fade_on_layer(CUR_PHASE);
            hit::on_layer(CUR_PHASE);
            PHASE_BASE[CUR_PHASE]
        } else {
            fb
        }
    }
}

/// The framebuffer's address (`S_FB`), for `shown_words` without the temporal dither.
static FB_ADDR: core::sync::atomic::AtomicUsize = core::sync::atomic::AtomicUsize::new(0);

/// The words the panel shows now (the phase on the layer, or the one framebuffer), read by the ambient thread for the panel's own light at the light sensor (ambient.rs `leak`): a read of what the layer scans out, racing only the publish into it, which changes a few pixels' dither at most.
fn shown_words(width: usize, height: usize) -> &'static [u32] {
    // SAFETY: both are set once at start, before the ambient thread is spawned; the phase index is a word the render thread writes.
    let at = unsafe { if (&raw const TEMPORAL).read_volatile() { PHASE_BASE[(&raw const CUR_PHASE).read_volatile()] } else { FB_ADDR.load(Ordering::Acquire) } };
    unsafe { core::slice::from_raw_parts(at as *const u32, width * height) }
}

fn phase_slice(k: usize, n: usize) -> &'static mut [u32] {
    unsafe { core::slice::from_raw_parts_mut(PHASE_BASE[k] as *mut u32, n) }
}

/// FERROS_FPS_DOT=1 (dev builds): the centre pixel of each phase frame stamped red, green, blue, black for phases 0-3 after every publish into it, so the dot cycles R G B K at whatever rate the layer flips (10 Hz at rest, the frame rate under a finger) and a stall shows as a stuck colour. Absent from other builds.
const FPS_DOT: bool = option_env!("FERROS_FPS_DOT").is_some();
/// The four colours as BGRA1010102 words (B[31:22] G[21:12] R[11:2] A[1:0]).
const FPS_DOT_WORDS: [u32; PHASES] = [0x3FF << 2 | 3, 0x3FF << 12 | 3, 0x3FF << 22 | 3, 3];

/// The dev dot into the phases in `mask` (bit k = phase k), when built in.
#[inline(always)]
fn fps_dot(mask: u32, width: usize, height: usize) {
    if FPS_DOT && RAW_HOLD.load(Ordering::Acquire) == 0 {
        for k in 0..PHASES {
            if mask >> k & 1 == 1 {
                phase_slice(k, width * height)[height / 2 * width + width / 2] = FPS_DOT_WORDS[k] & word_mask();
            }
        }
    }
}

/// What each phase frame has not yet been given of the current content, as one rectangle (empty = current): a present writes only the phase on the layer (all four took 71 ms a frame, 2026-10-22) and adds what it changed to the others' rectangles; the idle loop brings the others up to date one at a time; the flip only moves to a phase that is current.
static mut PHASE_DIRTY: [draw::Rect; PHASES] = [draw::Rect { x0: 0, y0: 0, x1: 4096, y1: 4096 }; PHASES];
/// Compose once (COMPOSITOR.md step 2): a byte per 16-pixel block of the screen. Bits 4-7, one a phase (`WALL_BIT`): phase k holds there only the background as it was published (the wallpaper, or black), whatever the screen is doing, so a block with nothing in front of the background is not written again. Bits 0-3: phase k holds there what the mode's own skip asks (an open circle's region: its clean window with no text in front), cleared at every change of mode (`clean_reset`). Both cleared whenever the background itself or the table changes (`clean_reset_all`): a new wallpaper, a brightness, windows, full screen. (Until 2026-11-08 one bit served both, and every open, close and flight forgot the wallpaper the phases held: the next four frames presented the whole screen again, 24 ms each.)
/// A byte per whole block only: a row's tail past them (a width that is not a multiple of 16, akita's last 8 columns) is the glass's, never skipped, composed by every publish that reaches it.
static mut CLEAN: usize = 1;
static mut CLEAN_W: usize = 0;

/// Phase k's background bit in a `CLEAN` byte.
#[inline(always)]
fn wall_bit(k: usize) -> u8 {
    1 << (4 + k)
}

/// A change of mode (a region opened or closed, a flight begun or ended): the mode's bits forgotten, the background's kept.
fn clean_reset() {
    unsafe {
        if CLEAN_W > 0 {
            core::slice::from_raw_parts_mut(CLEAN as *mut u8, CLEAN_W * SCREEN_WH.1 as usize).iter_mut().for_each(|b| *b &= 0xF0);
        }
    }
}

/// The background or the table changed: everything forgotten.
fn clean_reset_all() {
    unsafe {
        if CLEAN_W > 0 {
            core::slice::from_raw_parts_mut(CLEAN as *mut u8, CLEAN_W * SCREEN_WH.1 as usize).fill(0);
        }
    }
}

/// The 8-bit canvas into the phase frames in `mask` (bit k = phase k), over `r` only (widened to 16-pixel steps): NEON, 16 pixels per step (neon.rs), a row at a time through a cached buffer, then wide copies out. The scalar `publish10` below is the reference.
// ---------------------------------------------------------------- the publish workers
//
// A tall publish is cut into stripes of rows that the render thread and the worker cores take until none are left (KERNEL.md "Cores": tiled rendering across the workers — the publish is the first pass split this way; the pattern for the effects to come). Taken, not dealt: a core that is busy or slow (the A715s run the map and touch, and at 1.07 GHz) simply takes fewer, and nothing waits on a share it was given. The render thread waits until every stripe taken has been finished — never gives up on one, so a phase is never left half written (a 20 ms deadline did that under a pan: the late worker then wrote its stale band over newer content, 2026-10-24). A stripe is claimed by a compare-and-swap on (job, next stripe), so a worker that wakes late for a finished job finds the job number changed and claims nothing. Phase frames are non-cacheable and the canvas is inner-shareable: no maintenance between cores.
const PUB_WORKERS: usize = 3;
/// Rows below which one thread does the whole rect (the wake and the wait cost more than a short rect saves).
const PUB_SPLIT_ROWS: i32 = 64;
/// Rows a stripe: small enough that the cores' different rates even out, large enough that claiming is noise.
const PUB_STRIPE: i32 = 32;
static PUB_JOB: AtomicU64 = AtomicU64::new(0);
static PUB_UP: AtomicU64 = AtomicU64::new(0);
/// The current job and its next stripe: job << 32 | stripe.
static PUB_CLAIM: AtomicU64 = AtomicU64::new(0);
/// Stripes of the current job finished (job << 32 | count).
static PUB_FINISHED: AtomicU64 = AtomicU64::new(0);
/// The job: canvas base, width, height, phase mask, the rect, the stripe count.
static mut PUB_PARAMS: (usize, usize, usize, u32, draw::Rect, usize) = (0, 0, 0, 0, draw::Rect::EMPTY, 1);
static mut PUB_TABS: neon::Odt = unsafe { core::mem::zeroed() };
/// A publish worker's stack, bytes: 32 KiB since 2026-11-11, when the hit map's row (`hit::row`, its 2 KiB of free runs) joined the publish's own 5 KiB row buffer and the flight's scratch on the same stack (16 KiB before).
const PUB_STACK: usize = 1 << 15;
static mut PUB_STACKS: [[u8; PUB_STACK]; PUB_WORKERS] = [[0; PUB_STACK]; PUB_WORKERS];

/// Take stripes of job `job` until none are left; each one finished is counted. Returns when the job has no stripe left to take (others may still be finishing theirs).
fn pub_take(job: u64) {
    loop {
        let c = PUB_CLAIM.load(Ordering::Acquire);
        if c >> 32 != job & 0xFFFF_FFFF {
            return;
        }
        let (base, w, h, mask, r, n) = unsafe { PUB_PARAMS };
        let i = (c & 0xFFFF_FFFF) as usize;
        if i >= n {
            return;
        }
        if PUB_CLAIM.compare_exchange(c, c + 1, Ordering::AcqRel, Ordering::Relaxed).is_err() {
            continue;
        }
        let y0 = r.y0 + i as i32 * PUB_STRIPE;
        let stripe = draw::Rect { x0: r.x0, y0, x1: r.x1, y1: (y0 + PUB_STRIPE).min(r.y1) };
        if unsafe { PUB_KIND } == 1 {
            // The scene's list (`scene_split`): this stripe's rows drawn into the canvas, which no other stripe touches.
            let px = unsafe { core::slice::from_raw_parts_mut(base as *mut Px, w * h) };
            scene_stripe(px, w, h, stripe);
        } else if unsafe { PUB_KIND } == 2 {
            // The hit map written again (`hit::refresh`): this stripe's rows of it.
            hit::stripe(w, h, stripe);
        } else if unsafe { PUB_KIND } == 4 {
            // An app's publish (`publish_app_mask`): this stripe's rows into the phases.
            publish_app_rows(stripe, unsafe { &*(&raw const PUB_TABS) }, mask, w, h, unsafe { PUB_APP_HITS });
        } else if unsafe { PUB_KIND } == 6 {
            // A step of the screenshot's degauss (`degauss_publish`): this stripe's rows of the offer into the one phase the mask names.
            degauss_rows(base, w, unsafe { &*(&raw const PUB_TABS) }, mask.trailing_zeros() as usize, stripe);
        }
        PUB_FINISHED.fetch_add(1, Ordering::AcqRel);
        ferros_sys::wake(&PUB_FINISHED, 1);
    }
}

extern "C" fn pub_worker(_idx: u64) -> ! {
    PUB_UP.fetch_add(1, Ordering::AcqRel);
    let mut seen = 0u64;
    loop {
        let job = PUB_JOB.load(Ordering::Acquire);
        if job == seen {
            ferros_sys::wait(&PUB_JOB, job, 0);
            continue;
        }
        seen = job;
        pub_take(job);
    }
}

/// The display's GPU block when the display's start found one (`gpu::block_early`): the deck's layers live in it and the GPU presents them; 0 none.
static mut DECK_BLOCK: usize = 0;

/// The canvas through the present stage into the phases `mask` names, over `r`: on the GPU (`gpu::deck`, GPU-COMPOSE.md step 6), and nowhere else (owner, 2026-12-10: "we should have zero CPU fallbacks for the deck. We know the hardware...").
/// Whether the phases now hold the frame there. False when the GPU did not take it (not ready yet at the display's start, its setup failed, a failed job; gpu.rs `deck_held` keeps a line): nothing is written, the phases keep what they held, and each owes `r` again (`PHASE_DIRTY`), so no flip goes to one and the next publish of it asks the GPU again.
fn publish10x4(back: &[Px], width: usize, height: usize, tabs: &neon::Odt, mask: u32, r: draw::Rect, only: Option<(i32, i32, i32)>) -> bool {
    let r = r.clip(width, height);
    if r.is_empty() || RAW_HOLD.load(Ordering::Acquire) == 1 {
        return true;
    }
    // A flight to or from the open page (`FLY`): the page is then a circle of the arrow table (sized.rs `front`), not the text layer one to one, and its ring is not read.
    let page_rest = unsafe { REGION_ON && (*(&raw const FLY)).is_none() };
    let (text, wall) = unsafe { (if page_rest { PAGE_BUF } else { 0 }, if WALL_ON { WALL_BUF } else { 0 }) };
    // The keyboard docked under the deck (`DOCK`): on the GPU's path the input windows are the deck job's front layer on the rows from the dock down (`DOCK_BUF`, `dock_bake`), so the page shows wherever they are see-through; the job writes the hit map's rows with its own, the windows' from the dock down (gpu.rs `deck`, hit.rs `stripe`).
    let d = dock(height);
    // The hit map's development view (hit.rs): its phase is painted whole from the map as it comes round (`hit::on_layer`, a GPU job), so the deck's job writes the other phases alone; the frame is the GPU's all the same (until 2026-12-13 the view sent every frame to NEON).
    let mask = if hit::view() && unsafe { CAPTURE } == 0 { mask & !(1 << hit::PHASE) } else { mask };
    let input = unsafe { if d < height && DOCK_BUF != 0 { Some((DOCK_BUF, d as i32, height as i32)) } else { None } };
    // The text layer: an open circle's text on every row, or on the deck what was drawn in front of it (`over_frame`), in the ring's layer on the rows it reaches.
    let over = over_up();
    let (text, text_rows) = if over { (unsafe { RING_BUF }, unsafe { OVER_ROWS }) } else { (text, [(0, height as i32), (0, 0)]) };
    // The scrolled page's ring (`ring_frame`): its rows on the glass and where the scroll puts its first row.
    let ring = unsafe { if page_rest { PAGE_RING.map(|(y0, y1, sc)| (RING_BUF, y0, y1, sc.rem_euclid(y1 - y0))) } else { None } };
    if !gpu::deck(r, mask, width, height, back.as_ptr() as usize, text, text_rows, wall, ring, unsafe { CANVAS_OFF }, input, only) {
        // Not composed: each phase named owes the rect again.
        for k in (0..PHASES).filter(|&k| mask >> k & 1 != 0) {
            unsafe { PHASE_DIRTY[k] = PHASE_DIRTY[k].union(r) };
        }
        return false;
    }
    // The phases written hold the frame, not the background alone: NEON's block skip (`CLEAN`) must not take them for it.
    let clean_w = unsafe { CLEAN_W };
    let clean = unsafe { core::slice::from_raw_parts_mut(CLEAN as *mut u8, clean_w * height) };
    // WHY the min: a width that is not a multiple of 16 (akita's 1080) has its tail past the last whole block, which `CLEAN` has no byte for.
    let (b0, b1) = ((r.x0 as usize) / 16, (r.x1 as usize).div_ceil(16).min(clean_w));
    let bits = (0..PHASES).filter(|&k| mask >> k & 1 != 0).fold(0u8, |a, k| a | 1 << k | wall_bit(k));
    for y in r.y0 as usize..r.y1 as usize {
        for c in &mut clean[y * clean_w + b0..y * clean_w + b1] {
            *c &= !bits;
        }
    }
    fps_dot(mask, width, height);
    true
}

/// Blocks of 16 a row the composed scratch holds (`codes_row`): a power of two past the widest glass's (husky's 1344 columns, 84 blocks).
const CODES_BLOCKS: usize = 1 << 7;
/// Each publishing thread's composed blocks for one row (`codes_row`), set at start; non-zero initialiser (see `ALLOC`).
static mut CODES_ROWS: usize = 1;

/// This thread's scratch of composed blocks (16 baked pixels each), by its place among the publish threads (`draw::thread_slot`: a worker by its stack, else the render thread, the last): a row's glass and bars blocks composed once, by the first phase a publish writes, and only presented by the rest (an app's rows; the deck's NEON band, which shared it, went 2026-12-14). Until the bake (2026-11-12) it held each block's codes, the ODT's work the phases shared; the codes are the pixels now.
fn codes_row() -> &'static mut [[u64; 16]; CODES_BLOCKS] {
    unsafe { &mut *((CODES_ROWS as *mut [[u64; 16]; CODES_BLOCKS]).add(draw::thread_slot())) }
}

/// Each publishing thread's rows for a chain of windows' layers, baked (`layer_row`), set at start; non-zero initialiser (see `ALLOC`). 43 KiB a thread: more than a worker's stack holds beside its row.
static mut LAYER_ROWS: usize = 1;

/// This thread's layer rows (`LAYER_ROWS`), by its place among the publish threads (`draw::thread_slot`).
fn layer_rows() -> &'static mut [[u64; 1344]; SURFACES] {
    unsafe { &mut *((LAYER_ROWS as *mut [[u64; 1344]; SURFACES]).add(draw::thread_slot())) }
}

/// The bars in front of the scene where the glass's edge and the camera hole's knockout are not (`glass_front` with no edge pixel): the bars' pixel `c` in front by `under_pm`, the scene `p` under it, or `p` as it came where the bars have nothing. A column of `[el, er)` (`edge_cols`) outside the hole's range has no edge pixel by `edge_cols`'s construction (every left edge pixel is left of `el`, every right one at `er` or past it), so this is exactly `glass_front` there, without its walk of the row's edge pixels (a pixel's walk, every pixel of the bars' blocks, in every phase: on the corner rows the walk is long).
#[inline(always)]
fn bars_front(c: u64, p: u64) -> u64 {
    if c >> 63 != 0 { p } else { under_pm(c & ((1 << 48) - 1), trans(c), p & ((1 << 48) - 1), 0).0 }
}

/// Per second (the frames/s line): the camera ops' scene, -, publish and wait times summed, and their count.
/// [scene, glow, publish, wait, ops, icons drawn, blits, clear].
static mut SEC_US: [u64; 8] = [0; 8];
/// The last camera op's clear of the previous frame's rectangle, µs.
static mut CLEAR_US: u64 = 0;
/// The publish's own split, in counter ticks since the last camera op: the NEON loop, the copy out, and pixels.
static mut PUB_TICKS: [u64; 3] = [1; 3];
/// Measuring compose-once: 16-pixel blocks skipped, made with an empty canvas, made with something drawn, since the last report.
static mut PUB_BLOCKS: [u64; 3] = [0; 3];

/// Content changed inside `r`: every phase owes it; the one on the layer is paid now (with whatever it already owed).
/// A frame into the ring: the next phase in turn, never the one on the layer (which the panel may still be reading), and it becomes the current one. Every frame goes this way — a camera op, an app's frame, the status line — so the frame after can be armed at once (the buffer it writes was on screen three frames before) and consecutive frames carry consecutive phases' thresholds: the temporal dither at whatever rate frames come, 120 Hz under a finger, 10 Hz at rest (the flip below, which publishes nothing once the ring holds the image).
/// A frame the GPU did not take (`publish10x4` false) changes nothing: the next phase still owes it, the phase on the layer stays the current one, and the frame the caller arms after this is the one the glass already shows.
fn publish_next(back: &[Px], width: usize, height: usize, tabs: &neon::Odt, r: draw::Rect) {
    // The glass is the app's while one is in front (op 22 to op 23). The map's frames still draw into the back buffer but reach no phase: one that did put the map in one phase of four and the app in the rest, and the 10 Hz flips showed both (2026-10-27). Op 23 marks every phase dirty, so the map's next frame repaints all of it.
    if unsafe { (*(&raw const APP)).is_some() } {
        return;
    }
    // The keyboard docked under the deck: the deck shows wherever the input windows are see-through (`DOCK_BUF`), so a frame's rows from the keyboard's top down are owed as the rows above are.
    unsafe {
        for k in 0..PHASES {
            PHASE_DIRTY[k] = PHASE_DIRTY[k].union(r);
        }
        let k = (CUR_PHASE + 1) % PHASES;
        if publish10x4(back, width, height, tabs, 1 << k, PHASE_DIRTY[k], None) {
            PHASE_DIRTY[k] = draw::Rect::EMPTY;
            CUR_PHASE = k;
            PHASE_HOLDS = true;
        }
    }
}

/// Each scene circle's rendered pixels (icon, fill, ring — premultiplied, from transparent), kept while its size, turn, colour and icon stay the same, so a pan blits instead of drawing again. Circles over 1100 pixels across are drawn directly. In a 10 MiB arena of the heap; when it fills, everything is drawn again into it from the start.
#[derive(Clone, Copy)]
struct Sprite {
    /// Word offset into the arena, words reserved, side in pixels.
    off: usize,
    cap: usize,
    d: usize,
    key: [i64; 6],
    valid: bool,
}
const NO_SPRITE: Sprite = Sprite { off: 0, cap: 0, d: 0, key: [0; 6], valid: false };
static mut SPRITES: [Sprite; 256] = [NO_SPRITE; 256];
/// Each circle's key in the last frame: a circle whose key just changed (a pinch, a twist) is drawn directly — drawing it into its sprite and blitting would cost more than drawing it — and only cached once it holds still for a frame.
static mut LAST_KEY: [[i64; 6]; 256] = [[0; 6]; 256];
static mut ARENA: usize = 1;
/// The open page's text layer (gpu_layout.rs `deck_layout`'s `page`), a full screen of pixels in the GPU block, 0 with no block. Its own since 2026-12-13 (owner, of the circles going back to their icons round a page: "dumps buffers and goes to the icons ... Can we make sure that goes to the current puck buffer?"): until then the arena was the text layer while a page was up, so every circle's buffer was dropped when one opened and drawn again when it closed.
static mut PAGE_BUF: usize = 0;
static mut ARENA_NEXT: usize = 1;
/// The arena's size in words: the `display-sprites` region's 32 MiB when granted (a screen packed with circles needs ~20 MB of square sprites; 6 MiB thrashed at 200, 2026-10-24), else 6 MiB of the heap (the 16 MiB below the back buffer, where the 256-px icon mips, 4.4 MB, and the glyph cache, 2 MiB, left no room for 10, 2026-10-23).
static mut ARENA_WORDS: usize = (6 << 20) / 8;
/// The wallpaper (owner, 2026-11-07): under everything on the deck, a full screen of working values (premultiplied, opaque) in the upper half of the `display-sprites` region; 0 when there is no region for it. Unlocked with the person: their own (`map.wallpaper` in their space, a VSF visual) if they set one, else the one made from their wallpaper seed (the `wallpaper` crate's Julia set, the same on every device of theirs and theirs alone), which wallgen draws on the GPU and keeps (`map.wallpaper.made`, op 44); before attest there is none. The display draws no picture itself (owner, 2026-11-11: "We should be using GPU path for the brot in all cases and never 'falling back' to the CPU"): until wallgen has made it, or with no GPU to make it on, the buffer holds the plain field (`wall_field`), never black (owner, 2026-12-06: the panel is never black while ferros holds it; the Pro's first production install showed its deck on black).
static mut WALL_BUF: usize = 0;
/// The wallpaper's second buffer (owner, 2026-12-11: "do the wallpaper flip"; his rule of 2026-12-09, a layer writes to one buffer and flips, "so we get a clean arrow pointing to its buffer"): a full screen like `WALL_BUF`, in the GPU block (`deck_layout`'s `wall_back`); 0 with no block, where one buffer is all there is.
/// A load reads the person's wallpaper whole into this one, which nothing shows, and the render loop then swaps the two (`wall_step`): the wallpaper appears in one frame, never row by row under the deck (the Pro, 2026-12-11, boot b87: 535 ms of the new wallpaper's rows going into the buffer on the glass, the deck drawn over it from 70 ms).
/// The render thread's to swap, between a load's result and the next load's start; the loader reads both only inside a load.
static mut WALL_BACK: usize = 0;
/// The bytes a wallpaper's buffer has, its record at their end (`wall_held`): a deck layer's in the GPU block (`deck_layout`'s `layer`), 32 MiB in the `display-sprites` region.
static mut WALL_ROOM: usize = 32 << 20;
/// The buffer the loader's last found wallpaper lies whole in (`wall_own`): the one shown when nothing was read or with no second buffer, else the one not shown; the render loop shows it (`wall_step`), and a refresh rewrites it (`wall_loader`).
static WALL_LOADED: core::sync::atomic::AtomicUsize = core::sync::atomic::AtomicUsize::new(0);
/// Whether `WALL_BUF` holds a finished wallpaper or the plain field (publishing puts it under the canvas only then).
static mut WALL_ON: bool = false;
/// The plain field is what `WALL_BUF` holds (`wall_field`), filled in the theme of this index: a theme change fills it again, a wallpaper read in replaces it.
static mut WALL_FIELD: Option<usize> = None;
const SPRITE_MAX: usize = 1100;

/// The arena ran out during a scene (`sprite_room`): it starts over at the next scene's start (`arena_turn`), never in the middle of one.
static mut ARENA_FULL: bool = false;

/// Whether circle i's sprite of side d can be drawn this scene without moving any other: its own space is big enough, or the arena has room past what is taken. When it has not, the arena is marked full and the circle is drawn straight this scene. Starting the arena over here, as `sprite` once did, drew new sprites over ones this scene's list still blits from (the 8a, 2026-11-18: "range end index 410119 out of range for slice of length 409600", a 640-pixel puck's sprite blitted with another's pixels for its row extents).
fn sprite_room(i: usize, d: usize) -> bool {
    unsafe {
        let words = d * d + d;
        if SPRITES[i].cap >= words || ARENA_NEXT + words <= ARENA_WORDS {
            return true;
        }
        ARENA_FULL = true;
        false
    }
}

/// At a scene's start, with nothing in its list yet: an arena that ran out in an earlier scene starts over, every sprite drawn again as it is next wanted.
fn arena_turn() {
    unsafe {
        if ARENA_FULL {
            for k in 0..256 {
                SPRITES[k].valid = false;
                SPRITES[k].cap = 0;
            }
            ARENA_NEXT = 0;
            ARENA_FULL = false;
        }
    }
}

/// Whether circle i's sprite is current for this key and side (`sprite` would blit it, not draw it).
fn sprite_current(i: usize, key: [i64; 6], d: usize) -> bool {
    let sp = unsafe { &*(&raw const SPRITES[i]) };
    sp.valid && sp.key == key && sp.d == d
}

/// Circle i's sprite for this key: reused if it is current, else drawn (into its own space if that is big enough, otherwise new space; `sprite_room` first says there is room). The sprite is d × d pixels with the circle at its centre pixel, followed by d words of row extents (first | last << 16, both inclusive; first > last for an empty row). Returns the sprite's words and extents.
fn sprite(i: usize, key: [i64; 6], d: usize, draw_into: impl FnOnce(&mut [Px], usize)) -> (&'static [Px], &'static [Px]) {
    unsafe {
        let words = d * d + d;
        let sp = &mut *(&raw mut SPRITES[i]);
        if !(sp.valid && sp.key == key && sp.d == d) {
            if sp.cap < words {
                sp.off = ARENA_NEXT;
                sp.cap = words;
                ARENA_NEXT += words;
            }
            let buf = core::slice::from_raw_parts_mut((ARENA as *mut Px).add(sp.off), words);
            let (px, ext) = buf.split_at_mut(d * d);
            px.fill(0);
            // A sprite is drawn whole, in its own coordinates: the screen's clip (a widget's redraw) does not apply. Built under it, a sprite came out mostly empty and was cached that way (2026-10-24: black corners where the clock's redraw met its neighbours).
            let clip = draw::CLIP;
            draw::CLIP = draw::Rect { x0: 0, y0: 0, x1: i32::MAX, y1: i32::MAX };
            draw_into(px, d);
            draw::CLIP = clip;
            for (r, e) in ext.iter_mut().enumerate() {
                let row = &px[r * d..(r + 1) * d];
                match (row.iter().position(|&p| p != 0), row.iter().rposition(|&p| p != 0)) {
                    (Some(a), Some(b)) => *e = a as u64 | (b as u64) << 16,
                    _ => *e = 1,
                }
            }
            sp.key = key;
            sp.d = d;
            sp.valid = true;
        }
        let buf = core::slice::from_raw_parts((ARENA as *const Px).add(sp.off), words);
        (&buf[..d * d], &buf[d * d..])
    }
}

/// A sprite under what is there, its top-left at (ox, oy).
fn blit(px: &mut [Px], width: usize, height: usize, spr: &[Px], ext: &[Px], d: usize, ox: i64, oy: i64) {
    let (bx0, by0, bx1, by1) = draw::bounds(width, height);
    for r in 0..d {
        let y = oy + r as i64;
        if y < by0 || y >= by1 {
            continue;
        }
        let (a, b) = ((ext[r] & 0xFFFF) as i64, (ext[r] >> 16) as i64);
        if a > b {
            continue;
        }
        let (x0, x1) = ((ox + a).max(bx0), (ox + b).min(bx1 - 1));
        if x0 > x1 {
            continue;
        }
        let row = &mut px[y as usize * width + x0 as usize..=y as usize * width + x1 as usize];
        let src = &spr[r * d + (x0 - ox) as usize..=r * d + (x1 - ox) as usize];
        // Two at a time (neon.rs `under2`, branch-free), the row's last one alone.
        let n2 = row.len() & !1;
        let mut i = 0;
        while i < n2 {
            unsafe { neon::under2(row.as_mut_ptr().add(i), src.as_ptr().add(i)) };
            i += 2;
        }
        for (p, &q) in row[n2..].iter_mut().zip(src[n2..].iter()) {
            *p = draw::under(*p, q);
        }
    }
}

// ---------------------------------------------------------------- the open circle as an app's region
//
// COMPOSITOR.md "The open circle is an app's region", as built: the map's open circle, landed, is two layers. The front is the page's text, a full screen of working values in the sprite arena (no circle on the map is sprite-sized while a circle is open, so the arena is free; the sprites are dropped when a region opens). Behind it the clean window, in the canvas: the circle's ground, then the scene through the camera under it, made once for the circle, its ground, the camera, the theme and the scene, and kept. The wallpaper stays under both.

/// A region is up: the front layer is composed in front of the canvas, and the canvas holds the clean window.
static mut REGION_ON: bool = false;
/// Measuring the region's frames: count, front layer µs, wait µs, publish µs (summed), the worst whole frame µs, damaged pixels (summed).
static mut REGION_US: [u64; 6] = [0; 6];
/// The region op of the frame being received (op 18: its bytes after the op), taken by the frame's camera op; the page's drawing ops between the two are the front layer's.
static mut REGION_REQ: Option<[u8; 10]> = None;
/// What the clean window in the canvas was made for: the region op's bytes, the camera op's (padded), the theme and the scene's generation. None while the canvas holds anything else.
static mut CLEAN_KEY: Option<([u8; 10], [u8; 18], u8, u32)> = None;
/// Counts every change to the retained scene (ops 12, 13, 17): a clean window made before one is stale.
static mut SCENE_GEN: u32 = 0;
/// A frame's front ops, kept so the next frame draws only what changed: the ops' bytes back to back (`buf`), and each op's place in them and the rectangle it may touch (`at`, a run of `OpAt`).
/// Both grow by the arc as a page needs (founding rule 3: no fixed count of ops or bytes; until 2026-11-24 a page past 128 ops or 4 KiB had the rest refused, status 2).
#[derive(Clone, Copy)]
struct FrontOps {
    buf: Room,
    n: usize,
    at: Room,
    k: usize,
}
/// One kept op: its offset and length in `buf`, and its rectangle.
#[derive(Clone, Copy)]
struct OpAt {
    o: usize,
    l: usize,
    r: draw::Rect,
}
impl FrontOps {
    const EMPTY: FrontOps = FrontOps { buf: NO_ROOM, n: 0, at: NO_ROOM, k: 0 };
    /// The kept ops' places, in the frame's order.
    fn ops(&self) -> &[OpAt] {
        let b = self.at.get(self.k * core::mem::size_of::<OpAt>());
        // SAFETY: the room's run starts on a page (the arc grows by pages), so it is aligned for `OpAt`, and its first `k` entries were written by `push`.
        unsafe { core::slice::from_raw_parts(b.as_ptr() as *const OpAt, self.k) }
    }
    fn op(&self, i: usize) -> &[u8] {
        let a = self.ops()[i];
        &self.buf.get(a.o + a.l)[a.o..]
    }
    /// An op kept with its rectangle; false when the arc refused the room (the op then not kept, said by the caller's status).
    fn push(&mut self, m: &[u8], r: draw::Rect) -> bool {
        let e = core::mem::size_of::<OpAt>();
        if !self.buf.fit_keep(self.n + m.len(), self.n) || !self.at.fit_keep((self.k + 1) * e, self.k * e) {
            return false;
        }
        self.buf.get_mut(self.n + m.len())[self.n..].copy_from_slice(m);
        let entry = OpAt { o: self.n, l: m.len(), r };
        // SAFETY: as `ops`; entry k is inside the run just fitted.
        unsafe { (self.at.get_mut((self.k + 1) * e).as_mut_ptr() as *mut OpAt).add(self.k).write(entry) };
        self.n += m.len();
        self.k += 1;
        true
    }
}
/// The band the page ops being received are drawn in (op 20), the whole screen until a band op; set back to the whole screen by each `begin` and region op, so a frame's band never outlives it.
static mut PAGE_BAND: draw::Rect = draw::Rect { x0: i32::MIN, y0: i32::MIN, x1: i32::MAX, y1: i32::MAX };
/// The whole screen as a band: no band op seen.
const NO_BAND: draw::Rect = draw::Rect { x0: i32::MIN, y0: i32::MIN, x1: i32::MAX, y1: i32::MAX };
/// A band op's rows as a rectangle across the screen.
fn band_of(m: &[u8], width: usize) -> draw::Rect {
    draw::Rect { x0: 0, y0: i16::from_le_bytes([m[1], m[2]]) as i32, x1: width as i32, y1: i16::from_le_bytes([m[3], m[4]]) as i32 }
}
/// Last frame's front ops (what the front layer holds) and this frame's (being received).
static mut FRONT_OLD: FrontOps = FrontOps::EMPTY;
static mut FRONT_NEW: FrontOps = FrontOps::EMPTY;
/// `front_frame`'s working lists, grown as pages need: which of last frame's ops this frame matched (a byte each), and the rectangles to draw again.
static mut FRONT_MATCHED: Room = NO_ROOM;
static mut FRONT_DMG: Room = NO_ROOM;

/// The front layer: the open page's text layer (`PAGE_BUF`) as a full screen, or None with no GPU block (the page then goes into the canvas, of a deck no frame of which goes out).
fn front_layer(width: usize, height: usize) -> Option<&'static mut [Px]> {
    // SAFETY: `PAGE_BUF`, when not 0, is a layer of the display's block, which holds a full screen (`deck_layout`), the render thread's alone, and no deck job is in flight while it draws (each is waited for).
    unsafe { if PAGE_BUF != 0 { Some(core::slice::from_raw_parts_mut(PAGE_BUF as *mut Px, width * height)) } else { None } }
}

/// A page's drawing op (2 text, 3 rect, 16 disc, 19 turned text, 20 band, 47 button, 48 slider, 49 radio, 50 checkbox): the rectangle it may touch (a band op its band, drawing nothing), and, given pixels, the op drawn into them under what is there, inside `draw::CLIP`. None for an op that is not one of these or is malformed.
/// The page's pixels as a ferros_puck drawing target (op 92, a dial): each covered pixel takes the op's colour under what is there, the theme's slots named by a list read from the theme now, its words in the display's own face.
struct PageFace<'a> {
    px: &'a mut [Px],
    width: usize,
    height: usize,
    /// The theme's colours a list may name, by `ferros_puck::theme` slot: text, text2, plane, ring, lit.
    theme: [u32; ferros_puck::theme::END as usize],
}

impl PageFace<'_> {
    /// A list's colour as G#RRGGBB and its opacity.
    fn rgb(&self, c: ferros_puck::Colour) -> u32 {
        match c {
            ferros_puck::Colour::Rgb { r, g, b, .. } => (r as u32) << 16 | (g as u32) << 8 | b as u32,
            // WHY `get`: the slot is the client's list's; a slot past the theme's is no colour, drawn as the text's.
            ferros_puck::Colour::Theme { slot, .. } => self.theme.get(slot as usize).copied().unwrap_or(self.theme[0]) & 0x00FF_FFFF,
        }
    }
}

impl ferros_puck::draw::Target for PageFace<'_> {
    fn clip(&self) -> (i32, i32, i32, i32) {
        let (x0, y0, x1, y1) = draw::bounds(self.width, self.height);
        (x0 as i32, y0 as i32, x1 as i32, y1 as i32)
    }
    fn under(&mut self, x: i32, y: i32, cov: f32, c: ferros_puck::Colour) {
        // Inside the clip by `shade`'s own box (it never hands a pixel past `clip`), so the index is the page's.
        let i = y as usize * self.width + x as usize;
        self.px[i] = draw::under(self.px[i], draw::cover(draw::opaque(self.rgb(c)), (cov * 65536.) as u16 as u32));
    }
    fn text(&mut self, cx: f32, cy: f32, px: f32, turn: (f32, f32), c: ferros_puck::Colour, s: &str) {
        let rgb = self.rgb(c);
        text_turned_centre(self.px, self.width, self.height, s, cx, cy, px, turn, rgb);
    }
}

fn page_op(m: &[u8], px: Option<&mut [Px]>, width: usize, height: usize) -> Option<draw::Rect> {
    let i16le = |i: usize| i16::from_le_bytes([m[i], m[i + 1]]) as i64;
    let u16le = |i: usize| u16::from_le_bytes([m[i], m[i + 1]]) as i64;
    let colour = |i: usize| u32::from_le_bytes([m[i], m[i + 1], m[i + 2], m[i + 3]]) & 0x00FF_FFFF;
    match m.first() {
        Some(2) if m.len() >= 12 => {
            let (x, y, size) = (i16le(1) as f32, i16le(3) as f32, u16le(5) as f32);
            let t = core::str::from_utf8(&m[12..]).ok()?;
            if !(4.0..=512.0).contains(&size) {
                return None;
            }
            let tw = glyph_engine().width(t, size);
            let left = match m[11] { 1 => x - tw * 0.5, 2 => x - tw, _ => x };
            if let Some(px) = px {
                let mut d = Damage::new();
                let mut c = Canvas::new(px, width, height, &mut d);
                text(&mut c, &Font, t, left, y, size, 0xFF00_0000 | colour(7));
                ALLOC.reset();
            }
            Some(draw::Rect { x0: left as i32 - 2, y0: (y - size) as i32 - 2, x1: (left + tw) as i32 + 3, y1: (y + size * 0.4) as i32 + 3 })
        }
        Some(20) if m.len() >= 5 => Some(band_of(m, width)),
        Some(3) if m.len() >= 13 => {
            let (x, y, w, h) = (u16le(1) as isize, u16le(3) as isize, u16le(5) as isize, u16le(7) as isize);
            if let Some(px) = px {
                let mut d = Damage::new();
                let mut c = Canvas::new(px, width, height, &mut d);
                paint::fill_rect(&mut c, x, y, w, h, 0xFF00_0000 | colour(9), None, None);
            }
            Some(draw::Rect { x0: x as i32, y0: y as i32, x1: (x + w.max(1)) as i32, y1: (y + h.max(1)) as i32 })
        }
        // 77 `icon [cx i16][cy i16][r u16][scene index u8]`, optionally `[glow u8][count u16][blue u16][green u16][red u16]`, then optionally `[hp 32]`: scene circle i's own picture, upright, in a circle of radius r at (cx, cy) on the page (owner, 2026-11-18: "icons in the settings/deck page ... Just names is bland"): its bundle icon, the ferros mark, a puck's square as it is now (its name's plane until it has one), else the theme's fill.
        // The longer form (2026-11-24, the Deck page made legible) carries the circle's state as op 57 says it and its loading pie as op 87 says it, so the page's bytes change when they do (the front layer draws again only ops whose bytes changed), and its state glow is drawn round it as on the deck, reaching a quarter of its radius (`PAGE_GLOW`) so it reads at a row's size. Index G#FF in that form is a thing with no circle yet (a kist being stowed from the pandok): its pie on the slate's not-loaded look, or a plain disc.
        Some(77) if m.len() >= 8 => {
            let (x, y, r, i) = (i16le(1), i16le(3), u16le(5), m[7] as usize);
            let long = m.len() >= 17;
            // WHY the bound: the index is the client's, and the scene holds SCENE_N circles; G#FF stands for none only in the longer form.
            let mut cir = if i < unsafe { SCENE_N } {
                unsafe { SCENE[i] }
            } else if long && i == 0xFF {
                NO_CIRCLE
            } else {
                return None;
            };
            if long {
                cir.glow = m[8];
                cir.count = u16::from_le_bytes([m[9], m[10]]);
                cir.pie = ferros_glow::pie::Shares::read(m[11..17].try_into().unwrap()).unwrap_or(ferros_glow::pie::Shares::DONE);
            }
            // The longest form, `[hp 32]` after the pie, for index G#FF (owner, 2026-12-29: the pandok's cards show a kist's icon before it is on the deck): the picture is that icon when the cache holds it, the plain fill when it does not.
            // Named by its `hp` and looked up here at each draw, never by a slot's number: a slot handed on to another icon since would draw that one under this card's name.
            // WHY the length test: the message is the client's; the shorter forms carry no `hp`.
            if i == 0xFF && m.len() >= 49 {
                let hp = ferros_thing::Hp::from_bytes(m[17..49].try_into().unwrap());
                // SAFETY: the render thread's alone, as ops 78 and 79.
                if let Some(k) = unsafe { (*(&raw mut ICON_CACHE)).as_mut() }.and_then(|c| c.slot(&hp)) {
                    cir.icon = ICON_SLOT0 + k as u8;
                }
            }
            let (cx, cy, rr) = ((x << 8) + 128, (y << 8) + 128, r << 8);
            let th = ferros_sys::theme::current();
            // WHY the max: `glow_log` divides the radius by the fraction, and a for-you glow with many things waiting reaches far enough (ferros_glow `reach`) that its scene fraction scaled to the page's rounds to 0; 1 is a glow reaching a whole radius out.
            let glow = state_glow(&cir, &th).map(|(colour, peak, frac, dark)| (colour, peak, (frac * PAGE_GLOW / GLOW_FRACTION).max(1), dark));
            // How far the glow reaches past the icon, as `draw::glow_log` draws it.
            let reach = glow.map_or(0, |g| (r << 8) / g.2 + 256) >> 8;
            if let Some(px) = px {
                // Loading: its pie, as the deck shows it (op 87).
                if cir.pie != ferros_glow::pie::Shares::DONE {
                    draw::pie(px, width, height, cx, cy, rr, 1 << 14, 0, icon_mips(if puck::is_puck(cir.icon) { puck::icon((cir.icon - puck::PUCK0) as usize) } else { cir.icon }), cir.pie);
                } else if puck::is_puck(cir.icon) {
                    // A puck's own icon, never its square (owner, 2026-12-12, of the Deck page: "The deck page shows the actual puck previews, which is meh, but more importanly it then draws slow. Let's do just the icons there."), or the slate where it has none.
                    match icon_mips(puck::icon((cir.icon - puck::PUCK0) as usize)) {
                        Some(mp) => {
                            draw::icon(px, width, height, cx, cy, rr, 1 << 14, 0, mp);
                        }
                        None => {
                            draw::disc(px, width, height, cx, cy, rr, SLATE);
                        }
                    }
                } else if cir.icon == ICON_FERROS {
                    draw::logo(px, width, height, cx, cy, rr, 1 << 14, 0, true);
                    draw::disc(px, width, height, cx, cy, rr, 0);
                // The icon the scene names by a slot of the cache that holds one (`icon_mips`); a kist whose icon the display does not hold (0, or a slot empty) falls to the plain fill below.
                } else if let Some(mp) = icon_mips(cir.icon) {
                    draw::icon(px, width, height, cx, cy, rr, 1 << 14, 0, mp);
                } else {
                    draw::disc(px, width, height, cx, cy, rr, th.ring & 0x00FF_FFFF);
                }
                // Its state's glow, under the picture (front to back: the picture went in first), as the deck's circles carry it.
                if let Some((colour, peak, frac, dark)) = glow {
                    draw::glow_log(px, width, height, cx, cy, rr, colour, peak, frac, GLOW_OCT_LOG2, dark);
                }
            }
            Some(draw::Rect { x0: (x - r - reach - 2) as i32, y0: (y - r - reach - 2) as i32, x1: (x + r + reach + 3) as i32, y1: (y + r + reach + 3) as i32 })
        }
        Some(16) if m.len() >= 11 => {
            let (x, y, r) = (i16le(1), i16le(3), u16le(5));
            if let Some(px) = px {
                draw::disc(px, width, height, (x << 8) + 128, (y << 8) + 128, r << 8, colour(7));
            }
            Some(draw::Rect { x0: (x - r - 2) as i32, y0: (y - r - 2) as i32, x1: (x + r + 3) as i32, y1: (y + r + 3) as i32 })
        }
        // 92 `dial [cx i16][cy i16][r u16][a ferros_puck list]` (2026-11-29, the Sound page's per-kist dials; owner: "each a rotary dial"): a face as a puck writes one (ferros_faces::rotary, the pucks' gauge), drawn by ferros_puck's own drawing straight onto the page in a circle of radius r at (cx, cy), front to back, the theme's plane under it, trimmed to the circle by the list's drawing itself.
        Some(92) if m.len() >= 9 => {
            let (x, y, r) = (i16le(1), i16le(3), u16le(5));
            let list = &m[7..];
            // WHY the check: the list is the client's; one ferros_puck does not take (a bad header, an op past its length, too many ops) draws nothing, as a puck's square would be refused.
            ferros_puck::check(list).ok()?;
            if let Some(px) = px {
                let g = ferros_puck::draw::Geom { cx: x as f32 + 0.5, cy: y as f32 + 0.5, r: r as f32, cos: 1., sin: 0. };
                let ctx = ferros_puck::draw::Ctx { now: 0, zone: 0, base: tatau::base().code() };
                let th = ferros_sys::theme::current();
                let mut t = PageFace { px, width, height, theme: [th.text, th.text2, th.plane, th.ring, th.lit] };
                ferros_puck::draw::draw(list, &g, &ctx, &mut t);
                // The plane last, under everything the list drew.
                draw::disc(t.px, width, height, (x << 8) + 128, (y << 8) + 128, r << 8, th.plane & 0x00FF_FFFF);
            }
            Some(draw::Rect { x0: (x - r - 2) as i32, y0: (y - r - 2) as i32, x1: (x + r + 3) as i32, y1: (y + r + 3) as i32 })
        }
        // 106 `orb [cx i16][cy i16][d u16][token u32]`: nothing is drawn here; the op holds the circle's rows in the page, and `ring_frame` gives its place to the arrow table (puck.rs `orbs_at`), from which the GPU composes it.
        Some(106) if m.len() >= 11 => {
            let (x, y, d) = (i16le(1), i16le(3), u16le(5));
            let r = (d + 1) / 2;
            Some(draw::Rect { x0: (x - r) as i32, y0: (y - r) as i32, x1: (x + r) as i32, y1: (y + r) as i32 })
        }
        // 98 `picture [x i16][y i16][columns u32][rows u32][name 32]` (2026-12-10; owner: "literally draw it 1:1"): the picture held under that name (ops 95 and 96) with its top left at (x, y), one texel a pixel, each texel the pixel an op 3 rectangle of its colour makes, under what is there.
        // Nothing is drawn when that picture is not held whole; the rectangle is the op's either way, so the op's rows are the same every frame.
        Some(98) if m.len() >= 45 => {
            let (x, y) = (i16le(1), i16le(3));
            let u32le = |i: usize| u32::from_le_bytes([m[i], m[i + 1], m[i + 2], m[i + 3]]) as i64;
            let (cols, rows) = (u32le(5), u32le(9));
            // WHY the test: the op is the client's. PROOF: a picture of no texel has no rectangle, and a side past 2^30 added to its corner wraps the rectangle's i32 fields, which hold a screen's coordinates.
            if cols == 0 || rows == 0 || cols > 1 << 30 || rows > 1 << 30 {
                return None;
            }
            if let Some(px) = px {
                let name: &[u8; 32] = m[13..45].try_into().expect("32 bytes, by the arm's guard");
                // SAFETY: the render thread's alone (`PICTURE`).
                let (held, room) = unsafe { (&*(&raw const PICTURE), &*(&raw const PICTURE_ROOM)) };
                // WHY the length's test: the sides are the client's. PROOF: with any other count of texels than the picture holds, a row's texels would be read from another row or past the room.
                if held.whole(name) && (cols * rows) as usize * ferros_kept::picture::TEXEL == held.len() {
                    ferros_kept::picture::draw(px, width, draw::bounds(width, height), x, y, cols as usize, rows as usize, room.get(held.len()), draw::opaque, draw::under);
                }
            }
            Some(draw::Rect { x0: x as i32, y0: y as i32, x1: (x + cols) as i32, y1: (y + rows) as i32 })
        }
        // 91 `logo [cx i16][cy i16][r u16]`: the ferros logo upright in a circle of radius r at (cx, cy), antialiased (the page picker's head; owner, 2026-11-28: "just put the ferros logo up top, no words").
        Some(91) if m.len() >= 7 => {
            let (x, y, r) = (i16le(1), i16le(3), u16le(5));
            if let Some(px) = px {
                draw::logo(px, width, height, (x << 8) + 128, (y << 8) + 128, r << 8, 1 << 14, 0, true);
            }
            Some(draw::Rect { x0: (x - r - 2) as i32, y0: (y - r - 2) as i32, x1: (x + r + 3) as i32, y1: (y + r + 3) as i32 })
        }
        // 19 `text turned [cx i16][cy i16][px u16][colour][alpha u8, 255 opaque][cos i16][sin i16, Q14][utf8…]`: text centred on (cx, cy) and turned about that centre, at the opacity asked (the titles turning in, COMPOSITOR.md).
        Some(19) if m.len() >= 16 => {
            let (cx, cy, size) = (i16le(1) as f32, i16le(3) as f32, u16le(5) as f32);
            let t = core::str::from_utf8(&m[16..]).ok()?;
            if !(4.0..=512.0).contains(&size) {
                return None;
            }
            let (alpha, tc, ts) = (m[11] as u32, i16le(12) as f32 / 16384.0, i16le(14) as f32 / 16384.0);
            let g = glyph_engine();
            let tw = g.width(t, size);
            if let Some(px) = px {
                // The baseline's start in the text's own frame, (−width/2, +0.36 em) from the centre, turned onto the screen (as `text_turned_centre`).
                let (fx, fy) = (-tw * 0.5, size * 0.36);
                let (bx0, by0, bx1, by1) = draw::bounds(width, height);
                // The opacity's 8 bits as a 16-bit field (255 the marker for whole), which `both` multiplies each glyph sample's coverage by.
                let k = draw::field8(alpha);
                let solid = draw::opaque(colour(7));
                g.cover(t, cx + tc * fx - ts * fy, cy + ts * fx + tc * fy, size, (tc, ts), |sx, sy, a| {
                    // WHY the test: a turned title's pixels come from its layout and can fall past the screen's or the clip's edge; outside them the index is another row or past the buffer.
                    if sx >= bx0 && sy >= by0 && sx < bx1 && sy < by1 {
                        let p = &mut px[sy as usize * width + sx as usize];
                        *p = draw::under(*p, draw::cover(solid, draw::both(a, k)));
                    }
                });
                ALLOC.reset();
            }
            // Every pixel of the turned text lies within its unturned box's reach from the centre: half its width across, an em up or down at most.
            let reach = sqrt(tw * tw * 0.25 + size * size) as i32 + 3;
            Some(draw::Rect { x0: cx as i32 - reach, y0: cy as i32 - reach, x1: cx as i32 + reach + 1, y1: cy as i32 + reach + 1 })
        }
        // 47 `button [cx i16][cy i16][w u16][h u16][px u16][fill][edge top-left][edge bottom-right][ink][utf8 label]`: fluor's button (widgets/button.rs) as a region element: its label centred in front, then the pill under it, a squircle rounded rect (`SHAPE_POWER`, the house's asymmetric corners: top-left and bottom-right at half the height, the other two at a quarter) filled `fill` inside a two-tone edge, one colour on each side of the box's anti-diagonal, the edge's width fluor's (a 32nd of the label's size, plus the pixel floor). The pill is `w` wide, or wider when the label and half the height each side would not fit.
        Some(47) if m.len() >= 27 => {
            let (cx, cy, h, size) = (i16le(1), i16le(3), u16le(7), u16le(9) as f32);
            let t = core::str::from_utf8(&m[27..]).ok()?;
            // WHY the tests: the op is the client's; a size the glyph engine does not draw, or a pill too short to hold its edge and its corners, is refused as malformed.
            if !(4.0..=512.0).contains(&size) || h < 4 {
                return None;
            }
            let tw = glyph_engine().width(t, size);
            // WHY the max: the page asks one width for its buttons so a column of them lines up; a label too long for it grows its own pill rather than running past the edge.
            let w = u16le(5).max(tw as i64 + h);
            let (x0, y0) = (cx - w / 2, cy - h / 2);
            let rect = draw::Rect { x0: x0 as i32, y0: y0 as i32, x1: (x0 + w) as i32, y1: (y0 + h) as i32 };
            if let Some(px) = px {
                let (bx0, by0, bx1, by1) = draw::bounds(width, height);
                let seen = rect.intersect(draw::Rect { x0: bx0 as i32, y0: by0 as i32, x1: bx1 as i32, y1: by1 as i32 });
                if !seen.is_empty() {
                    // The label first, nearest the viewer: its ink's middle about 0.36 em over the baseline, as turned text centres.
                    let mut d = Damage::new();
                    let mut c = Canvas::new(px, width, height, &mut d);
                    text(&mut c, &Font, t, cx as f32 - tw * 0.5, cy as f32 + size * 0.36, size, 0xFF00_0000 | colour(23));
                    // Then the pill under it, drawn by fluor's own squircle kernels into a scratch the pill's size in fluor's 16-bit α + darkness. Its three colours go in as three channels (the fill pure red, the edge's two tones pure green and pure blue): fluor's blends are linear, so each pixel's light comes out as how much of each colour it holds (α − darkness, 65280 whole), and the pixel is that mix of the three colours baked (bake.rs), premultiplied, under what is there. The shape is fluor's to the pixel, the colours the bake's.
                    let (wu, hu) = (w as usize, h as usize);
                    let mut buf = alloc::vec![0u64; wu * hu];
                    {
                        use fluor::paint::squircle as sq;
                        let mut fd = fluor::canvas::Damage::new();
                        let mut fc = fluor::canvas::Canvas::new(&mut buf[..], wu, hu, &mut fd);
                        let dark = |c: u32| c ^ 0xFF_FFFF | 0xFF00_0000;
                        let e = (size as i64 >> 5) + 1;
                        let (wi, hi, ei) = (w as isize, h as isize, e as isize);
                        // The fill first, in front, one edge's width inside; then the edge ring under it.
                        if wi > 2 * ei && hi > 2 * ei {
                            sq::draw_squircle_rrect(&mut fc, ei, ei, wi - 2 * ei, hi - 2 * ei, dark(0xFF_0000), sq::asymmetric_radii((h - 2 * e) as f32 * 0.5), sq::SHAPE_POWER);
                        }
                        sq::draw_squircle_rrect_two_tone(&mut fc, 0, 0, wi, hi, dark(0x00_FF00), dark(0x00_00FF), sq::asymmetric_radii(h as f32 * 0.5), sq::SHAPE_POWER, None, 0);
                    }
                    let tones = [draw::opaque(colour(11)), draw::opaque(colour(15)), draw::opaque(colour(19))];
                    for y in seen.y0..seen.y1 {
                        let (row, src) = (y as usize * width, (y as i64 - y0) as usize * wu);
                        for x in seen.x0..seen.x1 {
                            let p = buf[src + (x as i64 - x0) as usize];
                            let a = p >> 48;
                            if a == 0 {
                                continue;
                            }
                            // Each colour's share from darkness, channel by channel (fluor's R is bits 32-47). Darkness never exceeds α here: the scratch is fluor's own drawing, and its `under` keeps darkness ≤ α. A colour whole is 65280 of light (fluor widens a dark byte d to 256·d + 255, `from_g2t8`), and the three shares sum to at most α × 65280 / 65535, so no channel passes its colour's code.
                            let w = [32u32, 16, 0].map(|sh| a - (p >> sh & 0xFFFF));
                            let mix = |sh: u32| (0..3).map(|i| (tones[i] >> sh & 0xFFFF) * w[i]).sum::<u64>() / 65280 << sh;
                            let q = &mut px[row + x as usize];
                            *q = draw::under(*q, a << 48 | mix(0) | mix(16) | mix(32));
                        }
                    }
                    drop(buf);
                    ALLOC.reset();
                }
            }
            Some(draw::Rect { x0: rect.x0 - 1, y0: rect.y0 - 1, x1: rect.x1 + 1, y1: rect.y1 + 1 })
        }
        // 48 `slider [x0 i16][x1 i16][cy i16][track r u16, Q8][knob r u16, Q8][at u16, Q16][left][right][knob]`: fluor's slider (widgets/slider.rs) as a region element: the knob, a disc at `at` of the way from x0 to x1 (sub-pixel, so it follows a finger smoothly), in front; under it the track, a stadium of half-thickness `track r` (its ends round, C¹ where they meet the straight sides), `left` from x0 to the knob and `right` from the knob to x1.
        Some(48) if m.len() >= 25 => {
            let (x0, x1, cy, tr, kr, t) = (i16le(1), i16le(3), i16le(5), u16le(7), u16le(9), u16le(11));
            // WHY the test: the op is the client's; a track that runs backwards is malformed.
            if x1 < x0 {
                return None;
            }
            // Q8 pixels, a pixel's centre at its ·256 + 128.
            let (a, b, yc) = ((x0 << 8) + 128, (x1 << 8) + 128, (cy << 8) + 128);
            let k = a + (b - a) * t / 65535;
            if let Some(px) = px {
                draw::disc(px, width, height, k, yc, kr, colour(21));
                draw::capsule(px, width, height, a, yc, k, yc, tr, colour(13));
                draw::capsule(px, width, height, k, yc, b, yc, tr, colour(17));
            }
            let reach = (kr.max(tr) >> 8) + 3;
            Some(draw::Rect { x0: (x0 - reach) as i32, y0: (cy - reach) as i32, x1: (x1 + reach + 1) as i32, y1: (cy + reach + 1) as i32 })
        }
        // 49 `radio` and 50 `check [cx i16][cy i16][px u16][mark u16][stroke u16, Q8][state u8][stroke colour][fill][ink][tick][utf8 label]`: a radio button or a checkbox with its label, the mark `mark` pixels across and the label (at `px`, in `ink`) half its size to the right, the two centred together on (cx, cy) (state bit 2: the mark's left edge at cx, a group's column). The radio is a ring `stroke` wide whose outer edge is the mark's, black inside, with a disc of `fill` half its width in it when chosen (state bit 0). The checkbox is fluor's squircle box (its asymmetric corners, `SHAPE_POWER`) edged `stroke` wide (whole pixels, a hairline at least), black inside, filled with `fill` when checked (bit 0), with a tick in `tick` over the fill when bit 1 is set too.
        Some(op @ (49 | 50)) if m.len() >= 28 => {
            let (cx, cy, size, mk, sw, state) = (i16le(1), i16le(3), u16le(5) as f32, u16le(7), u16le(9), m[11]);
            let t = core::str::from_utf8(&m[28..]).ok()?;
            // WHY the tests: the op is the client's; a size the glyph engine does not draw, or a mark too small to hold its stroke, is refused as malformed.
            if !(4.0..=512.0).contains(&size) || mk < 4 || sw < 16 || sw >> 7 >= mk {
                return None;
            }
            let tw = if t.is_empty() { 0 } else { glyph_engine().width(t, size) as i64 };
            let gap = if t.is_empty() { 0 } else { mk / 2 };
            // State bit 2: a radio group's column, the mark's left edge at cx (so the group's marks line up), else the mark and label centred together on it.
            let left = if state & 4 != 0 { cx } else { cx - (mk + gap + tw) / 2 };
            let (mx, reach) = (left + mk / 2, (mk / 2).max(size as i64) + 2);
            let rect = draw::Rect { x0: left as i32 - 2, y0: (cy - reach) as i32, x1: (left + mk + gap + tw) as i32 + 3, y1: (cy + reach) as i32 + 1 };
            if let Some(px) = px {
                if !t.is_empty() {
                    let mut d = Damage::new();
                    let mut c = Canvas::new(px, width, height, &mut d);
                    text(&mut c, &Font, t, (left + mk + gap) as f32, cy as f32 + size * 0.36, size, 0xFF00_0000 | colour(20));
                    ALLOC.reset();
                }
                // The mark's centre in Q8, on a pixel's centre when the mark is an odd number across, between two when even.
                let (qx, qy) = ((left << 8) + (mk << 7), (cy << 8) + 128 - (mk & 1 ^ 1) * 128);
                if *op == 49 {
                    if state & 1 != 0 {
                        draw::disc(px, width, height, qx, qy, mk << 6, colour(16));
                    }
                    // Black inside the ring, behind the dot (owner, 2026-11-08: "background for radio and checkbox should be black, not dk grey"), out to the ring's inner edge.
                    draw::disc(px, width, height, qx, qy, (mk << 7) - sw, 0);
                    draw::ring(px, width, height, qx, qy, (mk << 7) - sw / 2, sw, colour(12));
                } else {
                    let (filled, tick) = (state & 1 != 0, state & 3 == 3);
                    if tick {
                        // Two strokes, short then long, a 16th of the box thick, inside its middle.
                        let at = |fx: i64, fy: i64| (qx + (mk * fx >> 3), qy + (mk * fy >> 3));
                        let ((ax, ay), (bx, by), (ex, ey)) = (at(-512, 0), at(-128, 384), at(576, -448));
                        draw::capsule(px, width, height, ax, ay, bx, by, mk << 4, colour(24));
                        draw::capsule(px, width, height, bx, by, ex, ey, mk << 4, colour(24));
                    }
                    // The box's two squircles by fluor's own kernel, each into a scratch the box's size: their coverages alone matter. The edge is the band between them (the outer's coverage less the inner's, exact for one shape inside the other), the fill the inner's.
                    let (x0, y0, s) = (left, cy - mk / 2, mk as usize);
                    // WHY the max: the edge is the band between two squircles a whole number of pixels apart; a stroke under a pixel is drawn as one, the hairline.
                    let e = ((sw + 128) >> 8).max(1) as isize;
                    let mut outer = alloc::vec![0u64; s * s];
                    let mut inner = alloc::vec![0u64; s * s];
                    {
                        use fluor::paint::squircle as sq;
                        // The big corners' radius: 0.64 of the box (owner, 2026-11-08: "2x bigger radius for the checkboxes", from 0.32). Each side carries a big and a small corner (fluor's asymmetric radii, big and half), 1.5 × 0.64 = 0.96 of the side, so the corners still meet within it.
                        let big = mk as f32 * 0.64;
                        let mut fd = fluor::canvas::Damage::new();
                        sq::draw_squircle_rrect(&mut fluor::canvas::Canvas::new(&mut outer[..], s, s, &mut fd), 0, 0, mk as isize, mk as isize, 0xFF00_0000, sq::asymmetric_radii(big), sq::SHAPE_POWER);
                        if (mk as isize) > 2 * e {
                            sq::draw_squircle_rrect(&mut fluor::canvas::Canvas::new(&mut inner[..], s, s, &mut fd), e, e, mk as isize - 2 * e, mk as isize - 2 * e, 0xFF00_0000, sq::asymmetric_radii(big - e as f32), sq::SHAPE_POWER);
                        }
                    }
                    let (bx0, by0, bx1, by1) = draw::bounds(width, height);
                    let (inside, edge) = (draw::opaque(if filled { colour(16) } else { 0 }), draw::opaque(colour(12)));
                    // WHY the bounds: the box is placed by the page and may run past the screen or the redraw's clip; outside them the index is another row or past the buffer.
                    for y in y0.max(by0)..(y0 + mk).min(by1) {
                        for x in x0.max(bx0)..(x0 + mk).min(bx1) {
                            let i = (y - y0) as usize * s + (x - x0) as usize;
                            let (ao, ai) = ((outer[i] >> 48) as u32, (inner[i] >> 48) as u32);
                            let q = &mut px[y as usize * width + x as usize];
                            // The inside: the fill when checked, else black (owner, 2026-11-08: "background for radio and checkbox should be black, not dk grey").
                            if ai != 0 {
                                *q = draw::under(*q, draw::cover(inside, ai));
                            }
                            // The inner squircle lies inside the outer, so its coverage never passes the outer's.
                            if ao > ai {
                                *q = draw::under(*q, draw::cover(edge, ao - ai));
                            }
                        }
                    }
                    drop((outer, inner));
                    ALLOC.reset();
                }
            }
            Some(rect)
        }
        _ => None,
    }
}

/// The front layer brought to this frame's ops (`FRONT_NEW`) from last frame's (`FRONT_OLD`): an op sent again byte for byte stays as drawn; the rectangles of the ops that went and of the ops that came, merged until no two overlap, are cleared and every op touching one is drawn again inside it, in the frame's order (front first). Returns their union, the frame's damage; `FRONT_NEW` becomes `FRONT_OLD`.
fn front_frame(front: &mut [Px], width: usize, height: usize) -> draw::Rect {
    let (old, new) = unsafe { (&mut *(&raw mut FRONT_OLD), &mut *(&raw mut FRONT_NEW)) };
    ops_frame(front, old, new, width, height)
}

/// `front_frame`'s work on any layer of kept ops: `front` brought from the ops `old` lists to the ops `new` lists, the two swapped. The open circle's front layer and the deck's overlay (`over_frame`) both go thru it, one after the other on the render thread, so they share its working lists.
fn ops_frame(front: &mut [Px], old: &mut FrontOps, new: &mut FrontOps, width: usize, height: usize) -> draw::Rect {
    let (mroom, droom) = unsafe { (&mut *(&raw mut FRONT_MATCHED), &mut *(&raw mut FRONT_DMG)) };
    let rect = core::mem::size_of::<draw::Rect>();
    // Refused by the arc (the device out of memory): the whole front drawn again, which needs no lists.
    if !mroom.fit(old.k) || !droom.fit((old.k + new.k) * rect) {
        let all = draw::Rect::full(width, height);
        draw::clear(front, width, all);
        // Each op inside the band the last band op before it set (op 20), the whole screen before any.
        let mut band = NO_BAND;
        for i in 0..new.k {
            if new.op(i)[0] == 20 {
                band = new.ops()[i].r;
                continue;
            }
            let c = all.intersect(band);
            // Nothing of a band that misses the screen is drawn: the op is skipped, its scratch (a pill's, a checkbox's) never made.
            if c.is_empty() {
                continue;
            }
            unsafe { draw::CLIP = c };
            page_op(new.op(i), Some(&mut *front), width, height);
        }
        unsafe { draw::CLIP = draw::Rect { x0: 0, y0: 0, x1: i32::MAX, y1: i32::MAX } };
        core::mem::swap(old, new);
        return all;
    }
    let matched = mroom.get_mut(old.k);
    matched.fill(0);
    // SAFETY: the room's run starts on a page, aligned for `Rect`, and holds old.k + new.k of them (fitted above).
    let dmg = unsafe { core::slice::from_raw_parts_mut(droom.get_mut((old.k + new.k) * rect).as_mut_ptr() as *mut draw::Rect, old.k + new.k) };
    let mut nd = 0usize;
    for i in 0..new.k {
        match (0..old.k).find(|&j| matched[j] == 0 && old.op(j) == new.op(i)) {
            Some(j) => matched[j] = 1,
            None => {
                dmg[nd] = new.ops()[i].r;
                nd += 1;
            }
        }
    }
    for j in 0..old.k {
        if matched[j] == 0 {
            dmg[nd] = old.ops()[j].r;
            nd += 1;
        }
    }
    // Merged until disjoint: an op drawn into two overlapping rectangles in turn would lay its antialiased edge under itself twice where they overlap. Each merge takes one away, so this ends.
    let mut merged = true;
    while merged {
        merged = false;
        let mut a = 0;
        while a < nd {
            let mut b = a + 1;
            while b < nd {
                if !dmg[a].intersect(dmg[b]).is_empty() {
                    dmg[a] = dmg[a].union(dmg[b]);
                    dmg[b] = dmg[nd - 1];
                    nd -= 1;
                    merged = true;
                } else {
                    b += 1;
                }
            }
            a += 1;
        }
    }
    let mut all = draw::Rect::EMPTY;
    for d in dmg[..nd].iter().map(|d| d.clip(width, height)).filter(|d| !d.is_empty()) {
        draw::clear(front, width, d);
        let mut band = NO_BAND;
        for i in 0..new.k {
            if new.op(i)[0] == 20 {
                band = new.ops()[i].r;
                continue;
            }
            let c = d.intersect(band);
            if !new.ops()[i].r.intersect(c).is_empty() {
                unsafe { draw::CLIP = c };
                page_op(new.op(i), Some(&mut *front), width, height);
            }
        }
        all = all.union(d);
    }
    unsafe { draw::CLIP = draw::Rect { x0: 0, y0: 0, x1: i32::MAX, y1: i32::MAX } };
    // This frame's ops are what the front holds now; the other lists' rooms are kept for the next frame's (`FRONT_NEW` emptied at its region op).
    core::mem::swap(old, new);
    all
}

// ---------------------------------------------------------------- the deck's overlay
//
// docs/PUCK-LAYERS.md "The deck's overlay" (owner, 2026-12-10: "The about, kill and unstow options are not in front of all the deck items..."): what a client draws in front of the deck (a `begin`, its page ops, the camera op: the map's drop targets) is a layer of its own in front of the pucks' circles while the GPU composes them.
// Until then those ops went into the canvas, in front of every circle the CPU draws there and behind every circle the GPU composes from its puck's square, so a puck under a target covered it.
// The layer is the ring's (`RING_BUF`), idle while no region is up; the deck's kernel reads it as the text layer, on the rows the ops reach alone (`OVER_ROWS`).
// Its ops are kept and drawn at the frame's end as the open circle's front layer is (`ops_frame`): a frame that sends the same ops again draws nothing.

/// The overlay's ops as the layer holds them (`OVER_OLD`) and this frame's, being received (`OVER_NEW`).
static mut OVER_OLD: FrontOps = FrontOps::EMPTY;
static mut OVER_NEW: FrontOps = FrontOps::EMPTY;
/// Where this frame's ops in front of the deck go: 0 not yet chosen (none has come), 1 the overlay's layer, 2 the canvas (as before the layer, `over_wanted` false at the first of them).
static mut OVER_PICK: u8 = 0;
/// The last finished frame's choice was the layer: a box redrawn between frames (`CLIP_PHASE`) then draws none of those ops into the canvas.
static mut OVER_ON: bool = false;
/// The ring's layer holds nothing but what `OVER_OLD` lists: false until the overlay's first use clears it, and again once a page's ring has drawn in it (`ring_frame`).
static mut RING_OURS: bool = false;
/// The rows the overlay holds anything on, for the deck's kernel (`gpu_layout::dslot::TEXTB`): the ops in the glass's top half, and those in its bottom half.
static mut OVER_ROWS: [(i32, i32); 2] = [(0, 0); 2];

/// Whether a frame's ops in front of the deck go into the overlay's layer: the GPU composes the pucks' circles (else the canvas holds every circle and the ops in it are in front of them all), the frames go out thru the phases (`TEMPORAL`: the other publishes read the canvas alone), the ring's layer is there and idle (no region up or asked), and no flight's image is being made.
fn over_wanted() -> bool {
    let idle = unsafe { TEMPORAL && RING_BUF != 0 && !REGION_ON && { REGION_REQ }.is_none() && FLIGHT_PRE == 0 };
    idle && gpu::arrows()
}

/// Whether the overlay holds anything a publish must read.
fn over_up() -> bool {
    unsafe { OVER_ON && OVER_OLD.k > 0 && !REGION_ON }
}

/// The overlay brought to this frame's ops, at the frame's end (its camera op, or op 4): drawn only where they changed. Returns the glass's damage.
fn over_frame(width: usize, height: usize) -> draw::Rect {
    let (old, new) = unsafe { (&mut *(&raw mut OVER_OLD), &mut *(&raw mut OVER_NEW)) };
    // The frame's choice kept for the boxes between frames, and the next frame's not yet made.
    unsafe {
        OVER_ON = OVER_PICK == 1;
        OVER_PICK = 0;
    }
    // Nothing held and nothing sent: every frame without an overlay ends here.
    if old.k == 0 && new.k == 0 {
        return draw::Rect::EMPTY;
    }
    // SAFETY: `RING_BUF` is a full screen of pixels in the GPU block (`deck_layout`), the render thread's alone; an op is kept only while it is not 0 (`over_wanted`), and what is held was kept.
    let layer = unsafe { core::slice::from_raw_parts_mut(RING_BUF as *mut Px, width * height) };
    // A page's ring drew here since (or nothing ever cleared it): the whole layer cleared once, and nothing of the overlay is in it.
    if !unsafe { RING_OURS } {
        layer.fill(0);
        old.k = 0;
        old.n = 0;
        unsafe { RING_OURS = true };
    }
    let dmg = ops_frame(layer, old, new, width, height);
    // The lists swapped: `old` is this frame's, and the next frame's start empty.
    new.k = 0;
    new.n = 0;
    // The rows for the kernel: each op's by the half of the glass its middle row lies in, so the three targets (two at the bottom's corners, one at the top) leave the rows between unread.
    let mut rows = [(i32::MAX, i32::MIN); 2];
    for o in old.ops() {
        let r = o.r.clip(width, height);
        if r.is_empty() {
            continue;
        }
        // The middle row at or past the glass's: twice it is the two ends' sum.
        let b = &mut rows[((r.y0 + r.y1) as usize >= height) as usize];
        // WHY the min and max: a band is the union of its ops' rows.
        *b = (b.0.min(r.y0), b.1.max(r.y1));
    }
    // A half no op reaches is still (most, least): said as the empty band.
    unsafe { OVER_ROWS = rows.map(|b| if b.0 < b.1 { b } else { (0, 0) }) };
    dmg
}

/// A region is asked (op 18): the ring's layer is the page's from here, so the overlay holds nothing and its next use clears the layer.
fn over_drop() {
    unsafe {
        OVER_OLD.k = 0;
        OVER_OLD.n = 0;
        OVER_NEW.k = 0;
        OVER_NEW.n = 0;
        OVER_PICK = 0;
        OVER_ON = false;
        OVER_ROWS = [(0, 0); 2];
        RING_OURS = false;
    }
}

/// The region ends (a camera op with no region op before it: the flight out, the plane): the canvas is the map's again and every phase owes the whole screen once.
/// The scrolled page (op 93, 2026-12-05, GPU-COMPOSE.md 6.14): the ops a scroll band holds, in the page's own coordinates (the scroll mod 2^14 added by the map, `Batch::scroll_band`), this frame's and last frame's; the band and scroll this frame asked (`SCROLL_REQ`) and the ring as drawn (`PAGE_RING`); whether the ops being received are in the band (`SCROLLED`).
static mut RING_NEW: FrontOps = FrontOps::EMPTY;
static mut RING_OLD: FrontOps = FrontOps::EMPTY;
static mut SCROLL_REQ: Option<(i32, i32, i32)> = None;
static mut SCROLLED: bool = false;
/// The orbs (op 106) of a scroll band whose ops went into the canvas this frame (a page whose circle is moving, so no region and no ring): token, centre and radius on the glass in Q8, as `puck::orbs_at` takes them, and the band's rows within the glass.
/// Emptied at a frame's start (op 1) and given to the arrow table at its camera op (`orbs_plain`), so the key's picture stays on its card while the card moves (the Pro, 2026-12-29: gone for as long as the circle took to settle after each change of the scale).
static mut ORB_PLAIN: Kept<(u32, i64, i64, i64)> = Kept::NEW;
static mut ORB_PLAIN_ROWS: Option<(i32, i32)> = None;

/// This frame's canvas page's orbs to the arrow table (the camera op of a frame with no ring).
fn orbs_plain() {
    let list = unsafe { &*(&raw const ORB_PLAIN) };
    puck::orbs_at(unsafe { ORB_PLAIN_ROWS }.filter(|_| !list.is_empty()), list.iter().copied());
}
/// The ring layer as drawn: its rows (the band on the glass) and the scroll it holds; None when it holds nothing to show.
static mut PAGE_RING: Option<(i32, i32, i32)> = None;
/// The ring layer's pixels (a deck layer in the GPU block, `gpu_layout::deck_layout`), 0 with no block: then the scroll band's ops go into the front layer at the scroll, as before.
static mut RING_BUF: usize = 0;
/// The ring's working lists (`ring_frame`): which of last frame's ops this frame matched, the owed rows, an op moved.
static mut RING_MATCHED: Room = NO_ROOM;
static mut RING_ROWS: Room = NO_ROOM;
static mut RING_OP: Room = NO_ROOM;

/// Op `m` with its rows moved by `dy` into `out` (a page op's y: bytes 3 and 4, signed, for text, discs, turned text, buttons, marks, icons, the logo, dials and a picture; the slider's at 5 and 6; a rectangle's, unsigned, cut first to the rows `keep` so it never goes negative): None for an op that has none of these, or no room.
/// No overflow: a scroll band's ops are in the page's rows mod 2^14 plus the glass's (under 2^15), and the rows they move to are the glass's.
fn op_moved<'a>(m: &[u8], dy: i32, keep: (i32, i32), out: &'a mut Room) -> Option<&'a [u8]> {
    if !out.fit(m.len()) {
        return None;
    }
    let o = out.get_mut(m.len());
    o.copy_from_slice(m);
    let mv = |o: &mut [u8], at: usize| {
        let v = i16::from_le_bytes([o[at], o[at + 1]]) as i32 + dy;
        o[at..at + 2].copy_from_slice(&(v as i16).to_le_bytes());
    };
    match m[0] {
        2 | 16 | 19 | 47 | 49 | 50 | 77 | 91 | 92 | 98 | 106 if m.len() >= 5 => mv(o, 3),
        48 if m.len() >= 7 => mv(o, 5),
        3 if m.len() >= 9 => {
            let (t, h) = (u16::from_le_bytes([m[3], m[4]]) as i32, u16::from_le_bytes([m[7], m[8]]) as i32);
            // WHY the cut: the rectangle's fields are unsigned; the part outside the rows drawn is not drawn anyway (the clip), and moved whole its top could go under 0 and wrap.
            let (a, b) = (t.max(keep.0), (t + h).min(keep.1));
            if a >= b {
                return None;
            }
            o[3..5].copy_from_slice(&((a + dy) as u16).to_le_bytes());
            o[7..9].copy_from_slice(&((b - a) as u16).to_le_bytes());
        }
        _ => return None,
    }
    Some(out.get(m.len()))
}

/// The ring brought to this frame (GPU-COMPOSE.md 6.14): the scroll band's rows on the glass hold the page as a ring of rows, page row Y at ring row y0 + (Y − y0) mod (y1 − y0), so a scroll moves no pixel: the GPU reads row y of the glass at the page's row y + s (`gpu::deck`'s ring). Drawn anew: the rows coming into view (the window's move), and the rows of ops that came, went or changed (`front_frame`'s diff); everything when the band moved or nothing was drawn. Returns the glass's damage: the band when anything moved or was drawn.
fn ring_frame(width: usize, height: usize) -> draw::Rect {
    let (old, new) = unsafe { (&mut *(&raw mut RING_OLD), &mut *(&raw mut RING_NEW)) };
    let was = unsafe { PAGE_RING };
    let Some((b0, b1, sc)) = (unsafe { SCROLL_REQ }) else {
        // No scroll band this frame: the ring shows nothing, and the band it showed is owed.
        unsafe { PAGE_RING = None };
        puck::orbs_at(None, core::iter::empty());
        core::mem::swap(old, new);
        new.k = 0;
        new.n = 0;
        return was.map_or(draw::Rect::EMPTY, |(y0, y1, _)| draw::Rect { x0: 0, y0, x1: width as i32, y1 });
    };
    // WHY the clamp: the band is the client's rows; the ring holds the glass's rows, so the band is cut to them.
    let (y0, y1) = (b0.clamp(0, height as i32), b1.clamp(0, height as i32));
    let h = y1 - y0;
    let band = draw::Rect { x0: 0, y0, x1: width as i32, y1 };
    if h <= 0 {
        unsafe { PAGE_RING = None };
        puck::orbs_at(None, core::iter::empty());
        core::mem::swap(old, new);
        return was.map_or(draw::Rect::EMPTY, |(a, b, _)| draw::Rect { x0: 0, y0: a, x1: width as i32, y1: b });
    }
    let ring = unsafe { core::slice::from_raw_parts_mut(RING_BUF as *mut Px, width * height) };
    // The layer is the page's: the deck's overlay clears it before its next use (`over_frame`).
    unsafe { RING_OURS = false };
    let win = (y0 + sc, y1 + sc);
    let (rows, matched, opr) = unsafe { (&mut *(&raw mut RING_ROWS), &mut *(&raw mut RING_MATCHED), &mut *(&raw mut RING_OP)) };
    let pair = core::mem::size_of::<(i32, i32)>();
    // The owed page rows, a pair each: at most one a changed op and the window's move.
    if !rows.fit((old.k + new.k + 1) * pair) || !matched.fit(old.k) {
        // Refused by the arc: nothing drawn; the ring stays as it was and the next frame draws it whole.
        unsafe { PAGE_RING = None };
        puck::orbs_at(None, core::iter::empty());
        core::mem::swap(old, new);
        return band;
    }
    // SAFETY: the room's run starts on a page, aligned for the pairs, and holds old.k + new.k + 1 of them (fitted above).
    let owed = unsafe { core::slice::from_raw_parts_mut(rows.get_mut((old.k + new.k + 1) * pair).as_mut_ptr() as *mut (i32, i32), old.k + new.k + 1) };
    let mut n = 0usize;
    let cut = |r: (i32, i32)| (r.0.max(win.0), r.1.min(win.1));
    match was {
        Some((a, b, s0)) if (a, b) == (y0, y1) => {
            // The rows coming into view.
            let shown = (y0 + s0, y1 + s0);
            let fresh = if sc > s0 { (shown.1.max(win.0), win.1) } else { (win.0, shown.0.min(win.1)) };
            if fresh.0 < fresh.1 {
                owed[n] = fresh;
                n += 1;
            }
            // The ops that came, went or changed: their rows in the window.
            let mt = matched.get_mut(old.k);
            mt.fill(0);
            // The search for each op starts just past the last match and goes once round (owner, 2026-12-10: the Device page's contents picture, some 24,000 rectangles, "super laggy when you scroll").
            // A scrolled page sends the same ops in the same order, so each is found at the first place looked: one pass, where a search from 0 each time walked every op already matched, n squared over 2 flag tests a frame.
            // The same rows are owed either way: equal ops have equal rectangles (`page_op` of the same bytes), and any pairing of equals leaves the same count of each unmatched on both sides.
            let mut from = 0;
            for i in 0..new.k {
                match (from..old.k).chain(0..from).find(|&j| mt[j] == 0 && old.op(j) == new.op(i)) {
                    Some(j) => {
                        mt[j] = 1;
                        from = j + 1;
                    }
                    None => {
                        let r = new.ops()[i].r;
                        owed[n] = cut((r.y0, r.y1));
                        n += 1;
                    }
                }
            }
            for j in 0..old.k {
                if mt[j] == 0 {
                    let r = old.ops()[j].r;
                    owed[n] = cut((r.y0, r.y1));
                    n += 1;
                }
            }
        }
        _ => {
            owed[0] = win;
            n = 1;
        }
    }
    // The owed rows merged until disjoint (each merge takes one away, so this ends), the empty ones dropped.
    let mut i = 0;
    while i < n {
        if owed[i].0 >= owed[i].1 {
            owed[i] = owed[n - 1];
            n -= 1;
            continue;
        }
        let mut j = i + 1;
        let mut grew = false;
        while j < n {
            if owed[j].0 < owed[j].1 && owed[j].0 <= owed[i].1 && owed[i].0 <= owed[j].1 {
                owed[i] = (owed[i].0.min(owed[j].0), owed[i].1.max(owed[j].1));
                owed[j] = owed[n - 1];
                n -= 1;
                grew = true;
            } else {
                j += 1;
            }
        }
        if !grew {
            i += 1;
        }
    }
    for &(a, b) in &owed[..n] {
        // Each run of page rows that lands on consecutive ring rows (a run ends where the ring wraps).
        let mut y = a;
        while y < b {
            let r = y0 + (y - y0).rem_euclid(h);
            let len = (b - y).min(y1 - r);
            let dy = r - y;
            let rows_r = draw::Rect { x0: 0, y0: r, x1: width as i32, y1: r + len };
            draw::clear(ring, width, rows_r);
            for k in 0..new.k {
                let o = new.ops()[k].r;
                if o.y1 <= y || o.y0 >= y + len {
                    continue;
                }
                if let Some(mv) = op_moved(new.op(k), dy, (y, y + len), opr) {
                    unsafe { draw::CLIP = rows_r };
                    page_op(mv, Some(&mut *ring), width, height);
                }
            }
            y += len;
        }
    }
    unsafe {
        draw::CLIP = draw::Rect { x0: 0, y0: 0, x1: i32::MAX, y1: i32::MAX };
        PAGE_RING = Some((y0, y1, sc));
    }
    // The page's orbs (op 106) where they lie on the glass this frame: an op's rows are the page's, the scroll under the glass's (page row Y shows at glass row Y − scroll), the centre between pixels (d is across it), Q8.
    puck::orbs_at(None, (0..new.k).map(|k| new.op(k)).filter(|m| m.first() == Some(&106) && m.len() >= 11).map(|m| {
        let (x, y, d) = (i16::from_le_bytes([m[1], m[2]]) as i64, i16::from_le_bytes([m[3], m[4]]) as i64, u16::from_le_bytes([m[5], m[6]]) as i64);
        (u32::from_le_bytes([m[7], m[8], m[9], m[10]]), x << 8, (y - sc as i64) << 8, d << 7)
    }));
    core::mem::swap(old, new);
    if n > 0 || was != unsafe { PAGE_RING } { band } else { draw::Rect::EMPTY }
}

/// The ring shows nothing from now (the GPU stopped serving): the band it showed is owed, its lists start over.
fn ring_frame_off(width: usize) -> draw::Rect {
    unsafe {
        let was = core::mem::replace(&mut *(&raw mut PAGE_RING), None);
        puck::orbs_at(None, core::iter::empty());
        RING_OLD.k = 0;
        RING_OLD.n = 0;
        was.map_or(draw::Rect::EMPTY, |(y0, y1, _)| draw::Rect { x0: 0, y0, x1: width as i32, y1 })
    }
}

/// Without a ring (no GPU block, or the GPU not serving): the scroll band's ops into this frame's front list at the scroll, as the page's ops went before op 93 (op 20 first, then each op moved up by the scroll and cut to the band).
fn ring_into_front(width: usize) {
    let Some((y0, y1, sc)) = (unsafe { SCROLL_REQ }) else { return };
    let (new, front, opr) = unsafe { (&*(&raw const RING_NEW), &mut *(&raw mut FRONT_NEW), &mut *(&raw mut RING_OP)) };
    let band = draw::Rect { x0: 0, y0, x1: width as i32, y1 };
    let mut b20 = [20u8, 0, 0, 0, 0];
    b20[1..3].copy_from_slice(&(y0 as i16).to_le_bytes());
    b20[3..5].copy_from_slice(&(y1 as i16).to_le_bytes());
    let _ = front.push(&b20, band);
    for k in 0..new.k {
        let r = new.ops()[k].r;
        let moved = draw::Rect { x0: r.x0, y0: r.y0 - sc, x1: r.x1, y1: r.y1 - sc }.intersect(band);
        if moved.is_empty() {
            continue;
        }
        if let Some(mv) = op_moved(new.op(k), -sc, (y0 + sc, y1 + sc), opr) {
            let _ = front.push(mv, moved);
        }
    }
}

fn region_off(width: usize, height: usize) {
    unsafe {
        PAGE_RING = None;
        puck::orbs_at(None, core::iter::empty());
        RING_OLD.k = 0;
        RING_OLD.n = 0;
        REGION_ON = false;
        hit::region_gone();
        CLEAN_KEY = None;
        FRONT_OLD.k = 0;
        FRONT_OLD.n = 0;
        PHASE_DIRTY = [draw::Rect::full(width, height); PHASES];
        clean_reset();
    }
}

// ---------------------------------------------------------------- pans from the last frame
//
// COMPOSITOR.md "Pans from the last frame": while the plane moves by a pan alone (the zoom and the turn as they were, nothing over the scene, the map's moving flag on), the canvas is the last whole frame shifted by whole pixels and only the strips the shift uncovers are drawn; at rest the frame is drawn whole again.

/// The camera op the canvas was last drawn whole at (its flags cleared), the theme and scene generation it was drawn in, and the whole-pixel shift the canvas holds from it now.
static mut PAN: Option<([u8; 18], u8, u32, (i64, i64))> = None;
/// A `begin` whose clear waits for the camera op: a pan keeps the canvas, a whole frame clears what the last one drew.
static mut CLEAR_PENDING: bool = false;
/// Measuring pans: frames shifted, their µs summed (the shift, the strips), the worst.
static mut PAN_US: [u64; 4] = [0; 4];
/// Measuring why a moving frame is or is not a pan: 0 a puck with no ring, 1 no begin's clear pending, 2 something drawn over the scene, 3 a region or a flight, 4 the keep flag off, 5 no anchor, 6 the theme or scene moved, 7 the zoom or turn moved, 8 a pan (or past the bound).
static mut PAN_WHY: [u32; 9] = [0; 9];
/// Measuring frames drawn while something moves: count, the scene µs and the publish µs summed, the worst whole frame.
static mut MOVE_US: [u64; 4] = [0; 4];
/// Measuring with it (owner, 2026-12-13: "our deck interactions are creeping down there. I'd guess 50fps at this point."): of those 64 moving frames, the ones drawn whole (count, their scene µs, their publish µs), and when the first of the 64 began (counter ticks), so the line says the rate they ran at.
static mut MOVE_WHOLE: [u64; 3] = [0; 3];
static mut MOVE_T0: u64 = 0;
/// What last moved the scene's generation (`SCENE_GEN`): 1 op 12, 2 op 13, 3 an icon put, 4 states (op 57), 5 pies (op 87), 6 a circle moved (op 17). And the moving frames that were not pans for want of the anchor's theme or scene (why 6), by that cause, 0 the theme.
static mut GEN_OP: usize = 0;
static mut GEN_BY: [u32; 7] = [0; 7];

/// The canvas as a ring the GPU reads at an offset (GPU-COMPOSE.md 6.15, 2026-12-05; owner: "CPU layers the GPU composes, drawn only when they change"): screen pixel (x, y) is canvas pixel ((x + ox) mod W, (y + oy) mod H). A pan moves the offset and draws only the strips it uncovers (into `plane_image`, copied into the ring, `ring_put`); no pixel of the canvas moves. (0, 0) whenever anything else draws into the canvas or reads it as the screen (`canvas_home`).
static mut CANVAS_OFF: (i32, i32) = (0, 0);

/// Screen rectangle `r` of `src` (screen coordinates) into the canvas ring at its offset, a row at a time, each row in one or two runs where it wraps.
fn ring_put(src: &[Px], canvas: &mut [Px], width: usize, height: usize, r: draw::Rect) {
    let r = r.clip(width, height);
    if r.is_empty() {
        return;
    }
    let (ox, oy) = unsafe { CANVAS_OFF };
    let (w, h) = (width as i32, height as i32);
    for y in r.y0..r.y1 {
        let cy = (y + oy).rem_euclid(h) as usize;
        let cx = (r.x0 + ox).rem_euclid(w) as usize;
        let len = (r.x1 - r.x0) as usize;
        let first = len.min(width - cx);
        let s0 = y as usize * width + r.x0 as usize;
        canvas[cy * width + cx..cy * width + cx + first].copy_from_slice(&src[s0..s0 + first]);
        if first < len {
            canvas[cy * width..cy * width + len - first].copy_from_slice(&src[s0 + first..s0 + len]);
        }
    }
}

/// The canvas back to the screen's own coordinates (offset (0, 0)), before anything draws into it or reads it as the screen: its pixels unrolled thru `plane_image` when `keep`, else cleared (a whole frame draws everything again). Every phase is owed nothing by it: the screen shows the same.
fn canvas_home(canvas: &mut [Px], width: usize, height: usize, keep: bool) {
    let (ox, oy) = unsafe { CANVAS_OFF };
    if (ox, oy) == (0, 0) {
        return;
    }
    if keep {
        // The plane image is the flights' and the capture's scratch; a flight's is made again at its next start.
        unsafe {
            if let Some(f) = (*(&raw mut FLIGHT)).as_mut() {
                f.plane = None;
            }
        }
        let tmp = plane_image(width, height);
        let (w, h) = (width as i32, height as i32);
        for y in 0..h {
            let cy = (y + oy).rem_euclid(h) as usize;
            let cx = ox.rem_euclid(w) as usize;
            let row = &canvas[cy * width..(cy + 1) * width];
            let out = &mut tmp[y as usize * width..(y as usize + 1) * width];
            out[..width - cx].copy_from_slice(&row[cx..]);
            out[width - cx..].copy_from_slice(&row[..cx]);
        }
        canvas.copy_from_slice(&tmp[..width * height]);
    } else {
        canvas.fill(0);
    }
    unsafe {
        CANVAS_OFF = (0, 0);
        PREV_DMG = draw::Rect::full(width, height);
    }
}

/// The canvas moved by (dx, dy) whole pixels in place (a pixel at (x, y) goes to (x + dx, y + dy)); what nothing moves into is cleared. Rows in the order that never reads a row already written.
fn canvas_shift(px: &mut [Px], width: usize, height: usize, dx: i64, dy: i64) {
    let (w, h) = (width as i64, height as i64);
    // The columns that receive a pixel: [x0, x1), from x0 − dx on.
    let (x0, x1) = (dx.max(0), (w + dx).min(w));
    for k in 0..h {
        let y = if dy > 0 { h - 1 - k } else { k };
        let row = y as usize * width;
        let sy = y - dy;
        // WHY the tests: a row with no source row (uncovered by the shift) and a shift wider than the screen have nothing to move; their pixels are cleared.
        if sy < 0 || sy >= h || x0 >= x1 {
            px[row..row + width].fill(0);
            continue;
        }
        let src = sy as usize * width + (x0 - dx) as usize;
        unsafe { core::ptr::copy(px.as_ptr().add(src), px.as_mut_ptr().add(row + x0 as usize), (x1 - x0) as usize) };
        px[row..row + x0 as usize].fill(0);
        px[row + x1 as usize..row + width].fill(0);
    }
}

// ---------------------------------------------------------------- the scene by rows across the cores
//
// COMPOSITOR.md "The scene by rows" (owner, 2026-11-07: "split across cores"): the scene loop works out each circle's place and makes its sprite on the render thread, and lists what it draws (`Item`); the list is then drawn in stripes of rows taken by the publish workers and the render thread, each inside its own clip (`draw::BAND_CLIP`), in the list's order, so each pixel sees the same layers in the same order as one thread would give it.

/// One thing the scene draws, with what it needs: a sprite blitted (its pixels, its row extents, its side, its top left), the ferros mark (centre, radius, turn, hard), a disc (centre, radius, colour, hard), a bundle icon (centre, radius, turn, its mips, lit), a glow (centre, radius, colour, peak). Q8 pixels as the draw functions take them.
#[derive(Clone, Copy)]
enum Item {
    Blit(usize, usize, usize, i64, i64),
    Logo(i64, i64, i64, i64, i64, bool),
    Disc(i64, i64, i64, u32, bool),
    Icon(i64, i64, i64, i64, i64, usize, bool),
    /// A glow: centre, radius, colour, peak, its reach divisor (`GLOW_FRACTION`, a for-you glow's smaller) and its multiply (Q16, 0 none; `state_glow`).
    Glow(i64, i64, i64, u32, u32, i64, u32),
    /// A loading circle (`draw::pie`): centre, radius (Q8), turn (Q14), its icon's chain (0 for none: the grey), its shares (`Shares::key`).
    Pie(i64, i64, i64, i64, i64, usize, u64),
}
const ITEMS: usize = 1024;
static mut SCENE_ITEMS: [Item; ITEMS] = [Item::Disc(0, 0, 0, 0, false); ITEMS];
static mut SCENE_NI: usize = 0;
/// The publish workers' job: 0 a publish, 1 the scene's list (`scene_stripe`), 2 and 3 the hit map (`stripes`), 4 an app's publish (`publish_app_mask`), 5 the wallpaper baked again (`rebake`), 6 a step of the screenshot's degauss (`degauss_publish`).
static mut PUB_KIND: u8 = 0;

impl Item {
    /// The rows it may touch, [y0, y1).
    fn rows(&self) -> (i64, i64) {
        match *self {
            Item::Blit(_, _, d, _, oy) => (oy, oy + d as i64),
            Item::Logo(_, y, r, _, _, _) | Item::Disc(_, y, r, _, _) | Item::Icon(_, y, r, _, _, _, _) | Item::Pie(_, y, r, _, _, _, _) => ((y - r) >> 8, ((y + r) >> 8) + 3),
            Item::Glow(_, y, r, _, _, frac, _) => {
                let reach = r + r / frac + 256;
                ((y - reach) >> 8, ((y + reach) >> 8) + 3)
            }
        }
    }
    fn draw(&self, px: &mut [Px], width: usize, height: usize) {
        match *self {
            Item::Blit(spr, ext, d, ox, oy) => {
                let (spr, ext) = unsafe { (core::slice::from_raw_parts(spr as *const Px, d * d), core::slice::from_raw_parts(ext as *const Px, d)) };
                blit(px, width, height, spr, ext, d, ox, oy);
            }
            Item::Logo(x, y, r, c, s, hard) => {
                if hard { draw::logo_hard(px, width, height, x, y, r, c, s, true) } else { draw::logo(px, width, height, x, y, r, c, s, true) };
            }
            Item::Disc(x, y, r, colour, hard) => {
                if hard { draw::disc_hard(px, width, height, x, y, r, colour) } else { draw::disc(px, width, height, x, y, r, colour) };
            }
            Item::Icon(x, y, r, c, s, mp, _) => {
                draw::icon(px, width, height, x, y, r, c, s, unsafe { &*(mp as *const draw::Mips) });
            }
            Item::Pie(x, y, r, c, s, mp, key) => {
                let shares = ferros_glow::pie::Shares { blue: key as u16, green: (key >> 16) as u16, red: (key >> 32) as u16 };
                draw::pie(px, width, height, x, y, r, c, s, (mp != 0).then(|| unsafe { &*(mp as *const draw::Mips) }), shares);
            }
            Item::Glow(x, y, r, colour, peak, frac, dark) => {
                if GLOW_LOG {
                    draw::glow_log(px, width, height, x, y, r, colour, peak, frac, GLOW_OCT_LOG2, dark);
                } else {
                    draw::glow(px, width, height, x, y, r, colour, peak, GLOW_SCALE_Q8, GLOW_FLOOR);
                }
            }
        }
    }
}

/// One more thing on the scene's list; drawn at once on this thread if the list is full.
fn scene_push(it: Item, px: &mut [Px], width: usize, height: usize) {
    unsafe {
        // WHY the test: a scene of more things than the list holds (256 circles, each at most two things, and their glows, fit) would write past it; the rest are drawn here, in order after what the list holds only where they overlap it.
        if SCENE_NI < ITEMS {
            SCENE_ITEMS[SCENE_NI] = it;
            SCENE_NI += 1;
        } else {
            it.draw(px, width, height);
        }
    }
}

/// One stripe of rows of the scene's list, drawn inside this thread's clip: the stripe within the frame's own clip.
fn scene_stripe(px: &mut [Px], width: usize, height: usize, stripe: draw::Rect) {
    unsafe {
        let band = stripe.intersect(draw::CLIP);
        draw::BAND_CLIP[draw::thread_slot()] = band;
        if band.is_empty() {
            return;
        }
        let items = &(&*(&raw const SCENE_ITEMS))[..SCENE_NI];
        for it in items {
            let (y0, y1) = it.rows();
            if y1 > band.y0 as i64 && y0 < band.y1 as i64 {
                it.draw(px, width, height);
            }
        }
    }
}

/// The scene's list drawn by rows across the publish workers and this thread (as `publish10x4` splits a publish), then emptied.
fn scene_split(px: &mut [Px], width: usize, height: usize) {
    unsafe {
        if SCENE_NI == 0 {
            return;
        }
        draw::BANDED = true;
        stripes(1, px.as_mut_ptr() as usize, width, height, draw::Rect::full(width, height));
        draw::BANDED = false;
        SCENE_NI = 0;
    }
}

/// A job of `kind` (`PUB_KIND`: 1 the scene's list, 2 the hit map) over `r`, by stripes of rows taken by the publish workers and this thread, as `publish10x4` splits a publish; returns when every stripe is done. With no workers up, this thread does it all.
fn stripes(kind: u8, base: usize, width: usize, height: usize, r: draw::Rect) {
    unsafe {
        let workers = PUB_UP.load(Ordering::Acquire) as usize;
        if workers == 0 {
            match kind {
                1 => scene_stripe(core::slice::from_raw_parts_mut(base as *mut Px, width * height), width, height, r),
                _ => hit::stripe(width, height, r),
            }
            return;
        }
        let n = ((r.y1 - r.y0 + PUB_STRIPE - 1) / PUB_STRIPE) as usize;
        let job = PUB_JOB.load(Ordering::Acquire) + 1;
        PUB_KIND = kind;
        PUB_PARAMS = (base, width, height, 0, r, n);
        PUB_FINISHED.store((job & 0xFFFF_FFFF) << 32, Ordering::Release);
        PUB_CLAIM.store((job & 0xFFFF_FFFF) << 32, Ordering::Release);
        PUB_JOB.store(job, Ordering::Release);
        ferros_sys::wake(&PUB_JOB, PUB_WORKERS as u64);
        pub_take(job);
        loop {
            let f = PUB_FINISHED.load(Ordering::Acquire);
            if (f & 0xFFFF_FFFF) as usize >= n {
                break;
            }
            ferros_sys::wait(&PUB_FINISHED, f, now() + freq() / 1000);
        }
        PUB_KIND = 0;
    }
}

// ---------------------------------------------------------------- the flight, prerendered
//
// COMPOSITOR.md "The flight, prerendered": opening or closing the open circle, two images made once — the page image (the clean window in the canvas and the text in the front layer, the region as landing shows it) and the plane image (the display's own buffer, `PLANE`) — and each frame of the flight samples them through the camera, nearest, inside the publish. No scene is drawn while it flies.

/// The flight's images: the camera op the plane image (in `PLANE`) was made at (None until made), the page image's camera op (the region's clean window must be current for it), and the theme and scene generation the plane image was made in.
/// A flight between two scenes (op 45's form 2, COMPOSITOR.md "The flight on the plane"): `land` is Some, the camera it lands at; the image it starts from is the canvas itself, a plane frame at `page`, and the one it lands on is the scene at `land` drawn into `PLANE` (`plane` is Some(land) while `PLANE` holds it, None once a capture took the buffer).
#[derive(Clone, Copy)]
struct FlightImages {
    plane: Option<[u8; 18]>,
    page: [u8; 18],
    theme: u8,
    scene: u32,
    land: Option<[u8; 18]>,
}
static mut FLIGHT: Option<FlightImages> = None;
/// A flight to or from the open page, flown on the GPU (owner, 2026-12-13, of the CPU's paths behind the compose: "All the things"): Some from its first frame (op 46) until a frame that is not one ends it (`flight_end`). Each of its frames is a deck frame at the camera the map sends, every circle composed from its own buffer as on the deck, with the page as one more circle of the arrow table in front of them (sized.rs `front`): its buffer the page's text layer as the page at rest holds it, its plane the page's ground, its place the page's circle as this camera shows it, its coverage the flight's fade; the deck's circles and glows show by what the fade leaves. Until then a flight was sampled on the CPU, at half resolution, from two pictures made before it, the deck's with every puck as its icon.
/// The page's camera op and its region op's bytes (`[cx i16][cy i16][r u16][ground u32]`), as the page landed.
/// While it is Some the canvas is not the deck's: it holds the page's ground as the page at rest shows it, kept for the landing, and no deck job reads it (gpu.rs `CANVAS_OUT`); a flight's frame draws nothing into it.
#[derive(Clone, Copy)]
struct Fly {
    page: [u8; 18],
    q: [u8; 10],
}
static mut FLY: Option<Fly> = None;

/// The page's circle for a flight's frame at camera `now` (op 14's bytes): its entry of the arrow table, and its place on the glass (centre and radius, Q8 pixels), or None when it has none this frame (under a pixel across, or past what an entry holds, gpu_layout.rs `item_fits`).
/// The page's text layer was drawn under the page's camera `f.page`, its ground a disc centred (gx, gy) with radius gr on that glass. World to glass is the turn, the zoom, then the glass's centre, so a point of that glass lies on this one at C + (z / zi) · R(θ − θi) · (P − C) + R(θ) · (cam_i − cam) · z / 2^38 (as `flight_map`, the other way round). The entry reads the layer at the page's own place under its own turn (gpu_layout.rs `item_place`).
/// A point of the disc lies on the page's glass wherever the disc does (the circle an app lives in is inside the glass), so no read leaves the layer; where a disc reaches past the glass the sampler gives the layer's edge pixel.
fn fly_entry(f: &Fly, now: &[u8; 18], alpha: u16, width: usize, height: usize) -> Option<([u32; gpu_layout::ITEM_WORDS as usize], (i64, i64, i64))> {
    use gpu_layout::item as e;
    let (x, y, z, c, s) = cam_of(now);
    let (xi, yi, zi, ci, si) = cam_of(&f.page);
    let i16q = |i: usize| i16::from_le_bytes([f.q[i], f.q[i + 1]]) as f64;
    let (gx, gy, gr) = (i16q(0) + 0.5, i16q(2) + 0.5, u16::from_le_bytes([f.q[4], f.q[5]]) as f64);
    let (hw, hh) = (width as f64 * 0.5, height as f64 * 0.5);
    let q14 = (1u64 << 14) as f64;
    let q38 = (1u64 << 38) as f64;
    // The disc's centre back to the world (×256) thru the page's camera, then onto this glass thru this one.
    let (px, py) = ((gx - hw) * 65536. / zi, (gy - hh) * 65536. / zi);
    let (wx, wy) = ((ci * px + si * py) / q14 * 256. + xi, (ci * py - si * px) / q14 * 256. + yi);
    let (dx, dy) = (wx - x, wy - y);
    let (sx, sy) = ((c * dx - s * dy) * z / q38 + hw, (s * dx + c * dy) * z / q38 + hh);
    let sr = gr * z / zi;
    let q8 = |v: f64| libm::round(v * 256.) as i64;
    let (sx, sy, sr) = (q8(sx), q8(sy), q8(sr));
    if sr < 256 || !gpu_layout::item_fits(width as i64, height as i64, sx, sy, sr) {
        return None;
    }
    let q28 = (1u64 << 28) as f64;
    // The turn from this glass's face to the page's, as a circle's buffer's is told (sized.rs `place`); the same turn is exactly none.
    let (kc, ks) = if (ci, si) == (c, s) { (1., 0.) } else { (((ci * c + si * s) / q28) as f32, ((si * c - ci * s) / q28) as f32) };
    let mut w = [0u32; gpu_layout::ITEM_WORDS as usize];
    gpu_layout::item_place(&mut w, width as i64, height as i64, sx, sy, sr, q8(gx), q8(gy), q8(gr), kc, ks);
    let (block, page) = unsafe { (DECK_BLOCK, PAGE_BUF) };
    // The layer's pixel 0 as a u64 index from the arrow table's start, as a circle's own buffer is named (sized.rs `place`): the layer lies past the table in the block (`deck_layout`).
    w[e::SQUARE as usize] = ((page - (block + gpu_layout::ITEMS_AT)) / 8) as u32;
    w[e::SIDE as usize] = width as u32 | (height as u32) << 16;
    w[e::RESAMPLE as usize] |= e::OWN | e::PAGE;
    let ground = draw::opaque(u32::from_le_bytes([f.q[6], f.q[7], f.q[8], f.q[9]]) & 0x00FF_FFFF);
    w[e::PLANE_LO as usize] = ground as u32;
    w[e::PLANE_HI as usize] = (ground >> 32) as u32;
    gpu_layout::item_whole(&mut w, fly_whole(alpha));
    Some((w, (sx, sy, sr)))
}

/// A fade's 16 bits (65536ths, the field's 65535 the marker for one whole) as an entry's Q15 (2^15 whole): halved, floored, the marker to 2^15 by the one `draw::whole` gives it.
/// Until 2026-12-14 a divide by 65535 to the nearest.
fn fly_whole(alpha: u16) -> u32 {
    draw::whole(alpha as u32) >> 1
}
/// The plane image's buffer (and the capture's, op 30, which leaves the flight none): a full screen of 64-bit pixels of the display's own heap, allocated at start (2026-11-12; until then a free app surface, which made a flight wait for one, and with surfaces given out on demand a free one has no memory behind it).
static mut PLANE: usize = 1;
/// What the camera op inside an op 45 does: 0 nothing (not inside one), 1 the page image (the region path, no publish), 2 the plane image (the scene into the flight's surface), 3 nothing to make (both images current).
static mut FLIGHT_PRE: u8 = 0;
/// The camera op whose plane frame the canvas holds whole (byte 13, the flags, zeroed), None when it holds anything else (a page, a region's clean window, a frame begun and not finished, the test card): the image a flight between two scenes starts from, taken only when the map's start camera is this one.
/// Set by a whole camera op into the canvas with no region; cleared by what else writes the canvas (a `begin`, a page op drawn into it, a region op, the test card, a page image made); a box redrawn between frames is drawn at this same camera and keeps it.
static mut CANVAS_CAM: Option<[u8; 18]> = None;
/// When the last flight between two scenes was taken (op 45's form 2 answered 0), counter ticks: a window that comes to the front under it says how long after (a kist's launch flight: the map's tap is a launch call and that op 45 before it).
static mut FLIGHT_T0: u64 = 0;
/// A camera op's camera (op 14's bytes: x i32, y i32 in world units ×256, z u32 16.16, the turn Q14 at 14-17) as floats.
fn cam_of(m: &[u8; 18]) -> (f64, f64, f64, f64, f64) {
    let i32le = |i: usize| i32::from_le_bytes([m[i], m[i + 1], m[i + 2], m[i + 3]]) as f64;
    let i16le = |i: usize| i16::from_le_bytes([m[i], m[i + 1]]) as f64;
    (i32le(1), i32le(5), u32::from_le_bytes([m[9], m[10], m[11], m[12]]) as f64, i16le(14), i16le(16))
}

/// The flight may fly: no app is in front.
fn flight_free() -> bool {
    unsafe { (*(&raw const APP)).is_none() }
}

/// The deck's scene for a capture (op 30), composed by the GPU as it composes the glass's frames (gpu.rs `SCENE_ONLY`: the docked input windows, the text or the overlay, a page's ring, the circles from their buffers, the canvas, the wallpaper), into `out`, a full screen of canvas pixels. The layers named as `publish10x4` names them for a frame. A band of rows a job, as many as the job's buffer holds, each copied out before the next. False when the GPU does not take a band: `out` is then not the scene, and the caller makes it from the canvas.
fn scene_capture(back: &[Px], width: usize, height: usize, out: &mut [u64]) -> bool {
    let Some(buf) = gpu::scene_buf() else { return false };
    let page_rest = unsafe { REGION_ON && (*(&raw const FLY)).is_none() };
    let (text, wall) = unsafe { (if page_rest { PAGE_BUF } else { 0 }, if WALL_ON { WALL_BUF } else { 0 }) };
    let d = dock(height);
    let input = unsafe { if d < height && DOCK_BUF != 0 { Some((DOCK_BUF, d as i32, height as i32)) } else { None } };
    let (text, text_rows) = if over_up() { (unsafe { RING_BUF }, unsafe { OVER_ROWS }) } else { (text, [(0, height as i32), (0, 0)]) };
    let ring = unsafe { if page_rest { PAGE_RING.map(|(y0, y1, sc)| (RING_BUF, y0, y1, sc.rem_euclid(y1 - y0))) } else { None } };
    // Rows a job: what the job's buffer holds at eight bytes a pixel (at least one for any glass under two million pixels wide).
    let band = gpu::SCENE_ROOM / (width * 8);
    let mut y0 = 0;
    while y0 < height {
        // WHY the min: the last band ends at the glass's last row, short of a whole band.
        let y1 = (y0 + band).min(height);
        let r = draw::Rect { x0: 0, y0: y0 as i32, x1: width as i32, y1: y1 as i32 };
        if !gpu::deck(r, gpu::SCENE_ONLY, width, height, back.as_ptr() as usize, text, text_rows, wall, ring, unsafe { CANVAS_OFF }, input, None) {
            return false;
        }
        // SAFETY: the job's buffer holds `SCENE_ROOM` bytes in the block, the band's rows are within it by `band`, and the job is done (`deck` waits for it).
        out[y0 * width..y1 * width].copy_from_slice(unsafe { core::slice::from_raw_parts(buf as *const u64, (y1 - y0) * width) });
        y0 = y1;
    }
    true
}

/// An app's frame for a capture (op 30), composed by the GPU as it composes the glass's frames (gpu.rs `compose` with `SCENE_ONLY`: the windows folded front to back, the permission card among them, under the bars and the glass's edge), into `out`, a full screen of g2t codes as the cores' capture leaves them (`CAPTURE`). A band of rows a job, as many as the job's buffer holds. False, with `out` as far as it got, where the kernel does not take the frame.
/// Owner, 2026-12-22, of reading a capture back from a shown phase instead: the phases hold the panel's own codes, the room's adaptation, the brightness and the roll-off in them, so the capture is taken before the present.
fn frame_capture(width: usize, height: usize, out: &mut [u64]) -> bool {
    let Some(buf) = gpu::scene_buf() else { return false };
    // Rows a job: what the job's buffer holds at eight bytes a pixel (at least one for any glass under two million pixels wide).
    let band = gpu::SCENE_ROOM / (width * 8);
    let mut y0 = 0;
    while y0 < height {
        // WHY the min: the last band ends at the glass's last row, short of a whole band.
        let y1 = (y0 + band).min(height);
        let r = draw::Rect { x0: 0, y0: y0 as i32, x1: width as i32, y1: y1 as i32 };
        if !gpu::compose(r, gpu::SCENE_ONLY, width, height, hit::Write::Nothing) {
            return false;
        }
        // SAFETY: the job's buffer holds `SCENE_ROOM` bytes in the block, the band's rows are within it by `band`, and the job is done (`compose` waits for it).
        out[y0 * width..y1 * width].copy_from_slice(unsafe { core::slice::from_raw_parts(buf as *const u64, (y1 - y0) * width) });
        y0 = y1;
    }
    true
}

/// The plane image's buffer and the capture's (`PLANE`): a full screen of the display's own pixels.
fn plane_image(width: usize, height: usize) -> &'static mut [u64] {
    unsafe { core::slice::from_raw_parts_mut(PLANE as *mut u64, width * height) }
}

/// The flight ends (a frame that is not a flight frame): the images go, and every phase owes the whole screen once, its compose-once bits gone with what they knew.
fn flight_end(width: usize, height: usize, log: &mut Log) {
    unsafe {
        FLIGHT = None;
        FLY = None;
        gpu::CANVAS_OUT.store(false, Ordering::Release);
        PHASE_DIRTY = [draw::Rect::full(width, height); PHASES];
        clean_reset();
    }
}

/// Whether any window is up (WINDOWS.md): the whole screen while one is, `None` while the map has it. The widgets and the map's frames check it.
static mut APP: Option<draw::Rect> = None;

/// The permission card (docs/WINDOWS.md "The card"; KISTS.md "Asking at use"; owner, 2026-12-22): the system's question drawn over the app in front, a layer of the display's own and no window, so the app never leaves the front for it.
/// `rect` its region on the glass, `base` and `generation` the app window it is over, `serial` the map's name for it, `shown` once a frame holding it has started on the panel (`EV_CARD_SHOWN` posted).
/// In the picture and on the hit map alike it lies behind the system's and the input windows and in front of the app's; nothing is drawn around it (owner: "0 nothing"), and the GPU alone composes it (owner: "GPU").
#[derive(Clone, Copy)]
struct Card {
    rect: draw::Rect,
    base: usize,
    generation: u8,
    serial: u32,
    shown: bool,
}
static mut CARD: Option<Card> = None;
/// The card's layer (gpu_layout.rs `deck_layout`'s `card`), a full screen of canvas pixels in the GPU block; 0 with no block, where no card is taken.
static mut CARD_BUF: usize = 0;
/// Inside a batch after its op 103: the page's drawing ops go into the card's layer, cut to its region.
static mut CARD_DRAW: bool = false;
/// A frame is owed for the card (taken or taken down by op 103): published and armed as the batch ends (`handle`'s 103 end).
static mut CARD_DUE: bool = false;
/// The GPU composed a frame with the card's layer in it (gpu.rs `compose`), since the card's op cleared it.
static CARD_COMPOSED: AtomicBool = AtomicBool::new(false);

/// The card's region, for the GPU's window list (gpu.rs `eligible`).
fn card_layer() -> Option<draw::Rect> {
    unsafe { (*(&raw const CARD)).map(|c| c.rect) }
}

/// The card's region on the hit map with the windows in front of it as they stand (hit.rs `card`), and the map's rows owed again.
fn card_hits() {
    let Some(c) = (unsafe { *(&raw const CARD) }) else {
        hit::card(None);
        return;
    };
    let (ord, n) = front_order();
    let mut above = [(0u8, 0u8, draw::Rect::EMPTY); SURFACES];
    let mut na = 0;
    for &(k, w) in ord[..n].iter().filter(|(_, w)| w.level != ferros_sys::window::APP) {
        above[na] = (k as u8, w.format, w.rect);
        na += 1;
    }
    hit::card(Some((c.rect, above, na)));
    unsafe { HITS_STALE = true };
}

/// The card taken down: its region the app's again on the map, every phase owing the whole screen. `gone` when the display took it down by itself, said to the map (`EV_CARD_GONE` with its serial); the map's own taking down (op 103 with no size) is not said back to it.
fn card_down(gone: bool, width: usize, height: usize) {
    let Some(c) = (unsafe { (*(&raw mut CARD)).take() }) else { return };
    hit::card(None);
    unsafe {
        HITS_STALE = true;
        PHASE_DIRTY = [draw::Rect::full(width, height); PHASES];
    }
    if gone {
        events::deck_post((ferros_sys::window::EV_CARD_GONE as u16) << 8, &c.serial.to_le_bytes());
    }
}

/// The card follows the windows (`layout_build`): it stays only while the window it was asked over is the app in front under the same owner, since a card over another kist is the one thing it must never be; else it is taken down and the map told. While it stays, the windows in front of it are named again for the hit map.
fn card_follow(width: usize, height: usize) {
    let Some(c) = (unsafe { *(&raw const CARD) }) else { return };
    let stays = front_app() == Some(c.base) && unsafe { WINS[c.base] }.is_some_and(|w| w.generation == c.generation) && live_gen(c.base) == c.generation;
    if stays {
        card_hits();
    } else {
        card_down(true, width, height);
    }
}
/// The keys on the GPU (docs/GPU.md "The keys"; op 104; owner, 2026-12-22: "I'd like as much as possible on the GPU unless timings say otherwise"): the keyboard as its program last said it, drawn by the keys' kernel into a layer of the display's own and composed directly in front of that program's window.
/// `rect` the keyboard's rows on the glass, `base` and `generation` the window it is in front of.
#[derive(Clone, Copy)]
struct GKeys {
    rect: draw::Rect,
    base: usize,
    generation: u8,
}
static mut GKEYS: Option<GKeys> = None;
/// The keys' layer (gpu_layout.rs `deck_layout`'s `keys_layer`), a full screen of canvas pixels in the GPU block; 0 with no block, where no keys are taken.
static mut GKEYS_BUF: usize = 0;
/// The bar's words of the keys' last op, which its keyboard's labels point into while the op is handled.
static mut GKEYS_TEXT: alloc::vec::Vec<u8> = alloc::vec::Vec::new();

/// The keys' rows and the window they stand in front of, for the GPU's window list (gpu.rs `eligible`).
fn gkeys_layer() -> Option<(draw::Rect, usize)> {
    unsafe { (*(&raw const GKEYS)).map(|k| (k.rect, k.base)) }
}

/// The keys taken down: their layer's rows emptied, every phase owing them.
fn gkeys_down(width: usize, height: usize) {
    let Some(k) = (unsafe { (*(&raw mut GKEYS)).take() }) else { return };
    // SAFETY: `GKEYS_BUF` is a layer of the display's block, which holds a full screen (`deck_layout`), the render thread's alone, and no job is in flight (each is waited for); keys were up, so it is not 0.
    let layer = unsafe { core::slice::from_raw_parts_mut(GKEYS_BUF as *mut Px, width * height) };
    draw::clear(layer, width, k.rect);
    #[cfg(target_arch = "wasm32")]
    ferros_sys::gpu::wrote(unsafe { GKEYS_BUF as *const u8 }, width * height * 8);
    for d in unsafe { (*(&raw mut PHASE_DIRTY)).iter_mut() } {
        *d = d.union(k.rect);
    }
}

/// The keys follow the windows (`layout_build`): they stay while the window they were said for is shown under the same generation, else they are taken down.
fn gkeys_follow(width: usize, height: usize) {
    let Some(k) = (unsafe { *(&raw const GKEYS) }) else { return };
    if !(unsafe { WINS[k.base] }.is_some_and(|w| w.generation == k.generation) && live_gen(k.base) == k.generation) {
        gkeys_down(width, height);
    }
}

/// The keys' op's keyboard (op 104's bytes past its flags): the glass's own honeycomb as the caller's stands, its bar fitted to the glass the eye sees as the caller fits its own (op 53's columns), and the keys lit. None for a message cut short, a layout, page or shift past honeycomb's, or words that are not UTF-8.
/// The words are kept in `GKEYS_TEXT` and the keyboard's labels point into it: the keyboard is the handler's alone and gone before the next op replaces them.
fn gkeys_keyboard(flags: u8, m: &[u8], width: usize, height: usize) -> Option<(honeycomb::Keyboard, u64)> {
    use ferros_sys::window::{KEYS_ALT, KEYS_TINTS};
    // WHY every length test here: the message is the caller's.
    if m.len() < 11 {
        return None;
    }
    let (layout, page) = (m[0] as usize, m[1] as usize);
    if layout >= honeycomb::LAYOUTS || page >= honeycomb::PAGES.len() {
        return None;
    }
    let shift = match m[2] {
        0 => honeycomb::Shift::Off,
        1 => honeycomb::Shift::Once,
        2 => honeycomb::Shift::Lock,
        _ => return None,
    };
    let lit = u64::from_le_bytes(m[3..11].try_into().unwrap());
    let mut at = 11;
    let mut kb = honeycomb::Keyboard::new(width, ferros_sys::active_circle(width, height));
    (kb.layout, kb.page, kb.shift, kb.alt) = (layout, page, shift, flags & KEYS_ALT != 0);
    if flags & KEYS_TINTS != 0 {
        if m.len() < at + 64 * 6 {
            return None;
        }
        kb.tint = Some(core::array::from_fn(|k| core::array::from_fn(|c| u16::from_le_bytes([m[at + 6 * k + 2 * c], m[at + 6 * k + 2 * c + 1]]))));
        at += 64 * 6;
    }
    // The seven words: each checked whole before any is kept.
    let mut spans = [(0usize, 0usize); 7];
    for s in spans.iter_mut() {
        let n = *m.get(at)? as usize;
        if m.len() < at + 1 + n || core::str::from_utf8(&m[at + 1..at + 1 + n]).is_err() {
            return None;
        }
        *s = (at + 1, n);
        at += 1 + n;
    }
    // SAFETY: the render thread's alone; the labels made below are read by the caller's fill and dropped with its keyboard before any later op writes here.
    let text = unsafe { &mut *(&raw mut GKEYS_TEXT) };
    text.clear();
    text.extend_from_slice(m);
    let text: &'static [u8] = unsafe { core::slice::from_raw_parts(text.as_ptr(), text.len()) };
    // Checked UTF-8 above, the same bytes.
    let word = |k: usize| unsafe { core::str::from_utf8_unchecked(&text[spans[k].0..spans[k].0 + spans[k].1]) };
    kb.left = word(0);
    kb.bar = core::array::from_fn(|k| word(1 + k));
    // The bar on the glass the eye sees (ahau `fit_bar`, op 53): the glass's first and last columns averaged over the bar's top and foot; left as made where either row is off the glass.
    let (top, foot) = kb.bar_rows();
    if top < height && foot < height {
        let row = |y: usize| unsafe { &*(GLASS_ROWS as *const GlassRow).add(y) };
        kb.fit_bar((row(top).mask_l as f32 + row(foot).mask_l as f32) * 0.5, (row(top).mask_r as f32 + row(foot).mask_r as f32) * 0.5);
    }
    Some((kb, lit))
}

/// The keyboard docked under the deck (WINDOWS.md "The deck's text fields"): the first row of the input windows while the deck is the one that wants the keyboard, else the screen's height (nothing docked).
/// A third state beside the deck's glass and the windows': `APP` stays None, the rows above this one are the deck's and published as the deck's are, the rows from it down are the input windows' and published as windows' rows are (`publish10x4` splits there; hit.rs `stripe` likewise).
/// Written by the render thread alone (`keys_follow`); the publish workers read it as they read `APP`.
static mut DOCK: usize = usize::MAX;

/// The first row the docked keyboard holds, or the screen's height when none is docked (`DOCK`).
fn dock(height: usize) -> usize {
    let d = unsafe { DOCK };
    if d < height { d } else { height }
}
/// The docked input windows as a layer of the deck's (WINDOWS.md "The deck's text fields" step 3; owner, 2026-12-11, of the keyboard docked under the WiFi page: "top keyboard honeycomb cutout is missing, shows a big black rectangle behind the keyboard rather than conforming to keys"): a full screen of canvas pixels in the display's GPU block (gpu_layout.rs `deck_layout`'s `input`), written on the rows from `DOCK` down by `dock_bake`, read by the deck's job in front of everything of the deck's there (gpu_deck.rs), so the page shows wherever the keyboard's window is see-through. 0 with no GPU block: then nothing composes the deck at all (gpu.rs `deck`).
/// The render thread's alone to write, and only between deck jobs (each is waited for).
static mut DOCK_BUF: usize = 0;
/// Whether `dock_bake` wrote every row of the dock since this was last cleared: a show whose `keys_follow` already baked them all does not bake them again.
static mut DOCK_WHOLE: bool = false;

/// The docked input windows' pixels over `r` into their layer (`DOCK_BUF`), front to back from empty: each window's row baked as any window's is (`layer_row`: a working surface's values to codes), then as the canvas holds a pixel, its α from the window's transparency, `under` what is in front of it (draw.rs `under`). Columns of `r` no input window covers are left clear, so the deck shows there.
/// Called when a docked window shows (op 22, its changed rect) and when the dock or its windows change (`keys_follow`, the whole dock). The pixels are the window's as its owner last showed them: the layer is the display's own copy, so a deck frame composed later (a scroll above, the bars) reads none of a frame the owner is still drawing.
fn dock_bake(width: usize, height: usize, r: draw::Rect) {
    let (d, buf) = (dock(height), unsafe { DOCK_BUF });
    if d == height || buf == 0 {
        return;
    }
    let below = draw::Rect { x0: 0, y0: d as i32, x1: width as i32, y1: height as i32 };
    let r = r.intersect(below);
    if r.is_empty() {
        return;
    }
    let (ord, n) = front_order();
    // SAFETY: the layer is a full screen of pixels in the display's block (`deck_layout`: a layer holds one), this thread its one writer, and no deck job is in flight.
    let out = unsafe { core::slice::from_raw_parts_mut(buf as *mut u64, width * height) };
    let row = &mut layer_rows()[0];
    let mut cuts = [0usize; 2 * SURFACES + 2];
    for y in r.y0 as usize..r.y1 as usize {
        let line = &mut out[y * width..(y + 1) * width];
        line[r.x0 as usize..r.x1 as usize].fill(0);
        for &(k, w) in ord[..n].iter().filter(|(_, w)| w.level == ferros_sys::window::INPUT) {
            let c = w.rect.clip(width, height).intersect(draw::Rect { x0: r.x0, y0: y as i32, x1: r.x1, y1: y as i32 + 1 });
            if c.is_empty() {
                continue;
            }
            // Each run of the row reads the window from one source row (its ring, if it has one: `ring_cuts`).
            let nc = ring_cuts(&[0], &[(k as u8, 0, 0)], y, c.x0 as usize, c.x1 as usize, &mut cuts);
            for run in cuts[..nc].windows(2) {
                layer_row(k, w.format, y, run[0], run[1], width, height, row);
            }
            for x in c.x0 as usize..c.x1 as usize {
                // A window that declares itself opaque has no transparency in its pixels' fourth lane (`OPAQUE`).
                let t = if w.mode & OPAQUE != 0 { 0 } else { trans(row[x]) };
                if t < 16384 {
                    line[x] = draw::under(line[x], row[x] & ((1 << 48) - 1) | (((16384 - t) * 0xFFFF) >> 14) << 48);
                }
            }
        }
    }
    if r == below {
        unsafe { DOCK_WHOLE = true };
    }
}
/// The surfaces' base (the `surfaces` region, the kernel's surfaces' window since 2026-11-12): surface k is the `SURFACE_BYTES` from `SURFS + k * SURFACE_BYTES`, a full screen of 64-bit pixels laid out at the screen's width, its frames wherever the kernel took them from its pool (a slot nobody holds maps a blank frame, so reading one never faults).
static mut SURFS: usize = 1;
/// The surface slots (ferros_sys `SURFACE_SLOTS`: sixteen, given out on demand; four fixed ones until 2026-11-12): a window each at most.
pub const SURFACES: usize = ferros_sys::SURFACE_SLOTS;
const SURFACE_BYTES: usize = ferros_sys::SURFACE_BYTES;
/// The porch before each surface's pixel 0 (the kernel's SURFACE_PORCH): clients name their surface by its address past it.
const PORCH: usize = 64;
/// A window (WINDOWS.md), one per surface: the surface's generation when it was shown (its four bits in the windows' bell, `SURF_LIVE`; a change or a 0 means its process ended), its level (0 an app, 1 input, 2 the system: higher is in front), when it was last shown (later is in front within a level), and the part of the screen it covers. Outside its rectangle, and wherever a pixel has `CLEAR` set, what is behind it shows.
/// Its surface's `format` says what its pixels are (op 22's optional last byte): 0 the display's own working values (gamma 2, white = Q14, bit 63 see-through); 1 fluor's 16-bit `g2t` (`G2T16`), which the display decodes itself so a fluor app hands its buffer over as it drew it (owner, 2026-10-29: fluor the one compositor, passed straight through); 2 `BAKED`, the panel's own codes (bake.rs). The first two are baked by the display every frame (`layer_row`), the third presented as it is.
#[derive(Clone, Copy)]
struct Win {
    generation: u8,
    level: u8,
    order: u32,
    rect: draw::Rect,
    format: u8,
    /// Its mode byte (`MODE_MASK`, `OPAQUE`).
    mode: u8,
    /// Behind (op 60; owner, 2026-11-11: "Home backgrounds the kist so depending on how it was designed, like Photon, it doesn't die but it stops rendering everything"): kept in the table with its surface and its process, never composed, never an owner in the hit map, its shows taken (place and format) but published nowhere, until op 59 brings it to the front.
    back: bool,
    /// Full screen for this window (op 43, deck's swipe; the quick row's middle circle from 2026-11-11 to 2026-11-26, permissions since): no bars and no privacy indicators while it is the app in front (`bar_line`; `FULL` follows the front app window's); the system's alone to switch since 2026-12-10.
    full: bool,
}
/// A surface of fluor's 16-bit pixels (fluor `pixel::G2t16`): α in bits 48-63, then each channel's darkness (the top code less the channel's VSF `g2t` code, scaled by α) in bits 32-47 (R), 16-31 (G) and 0-15 (B); α 0 is see-through.
const G2T16: u8 = 1;
/// A surface already in the panel's codes (bake.rs; COMPOSITOR.md "Baked"): R, G, B in bits 0-15, 16-31, 32-47 as the canvas holds them (the panel's own codes in Q16 of its top, premultiplied), then the flags a working surface has: bit 63 see-through, bits 49-62 the transparency (Q14), bit 48 no dither. Composed and presented as they are: no per-pixel bake (2026-11-12: what a full-screen GPU app's frame cost the display).
const BAKED: u8 = ferros_sys::window::BAKED;
/// A working (or baked) surface's pixel as it composes: see-through is clear whatever its channels hold (a client clears by the bit alone and may leave old values under it); the fold adds channels, so they must be nothing. A fluor (`G2T16`) pixel is decoded and baked by the row (bake.rs `g2t_row`, `layer_row`): its light over black is α − darkness, channel by channel (fluor's pixels hold premultiplied darkness: `under` deposits darkness × α, so darkness ≤ α), and α 0 is see-through. (Until 2026-11-07 the darkness was taken as straight, (1 − darkness) × α: right only where α is whole, and every partly covered pixel came out too bright, a bright fringe on every translucent edge.)
#[inline]
fn working(p: u64) -> u64 {
    if p >> 63 != 0 { CLEAR } else { p }
}
static mut WINS: [Option<Win>; SURFACES] = [None; SURFACES];
static mut RAISES: u32 = 0;
/// The windows' owners as the kernel holds them (SYS_BELL `BELL_SLOTS`): bits 4k to 4k + 3 slot k's live generation (0 once the process it was given to has ended, however it ended; ferros_sys `surface_generation`). Written by the kernel as a surface changes hands, which wakes `reaper` waiting here.
static SURF_LIVE: AtomicU64 = AtomicU64::new(0);
/// Whether that bell is registered: with a kernel from before 2026-11-12 (four surfaces, their generations in the preference bytes) it is not, and no window counts as live (this display needs the kernel of its day).
static SURF_BELL: AtomicBool = AtomicBool::new(false);
/// The windows up, for the receive thread (it never reads `WINS`): bits 4k to 4k + 3 the generation `WINS[k]` was shown under, 0 for none (`wins_mirror`).
static WIN_GENS: AtomicU64 = AtomicU64::new(0);
static mut REAP_STACK: [u8; 16384] = [0; 16384];

/// Surface k's live generation, from the windows' bell (the kernel's word, rung as a surface changes hands); 0 when its owner is gone or nobody holds it, and always without the bell.
fn live_gen(k: usize) -> u8 {
    if SURF_BELL.load(Ordering::Acquire) { ferros_sys::surface_generation(SURF_LIVE.load(Ordering::Acquire), k) } else { 0 }
}

/// `WINS` as `WIN_GENS`, after every change to it: the windows on the glass (one behind is not in front, so op 5 does not count it and the map has the glass).
/// The app's and the system's levels only: an input window (the keyboard) is up only for whoever wants it, an app in front, which is counted itself, or the deck, where the glass above it stays the map's and op 5 must not say an app is in front (WINDOWS.md "The deck's text fields").
fn wins_mirror() {
    let mut v = 0u64;
    for k in 0..SURFACES {
        if let Some(w) = unsafe { WINS[k] }.filter(|w| !w.back && w.level != ferros_sys::window::INPUT) {
            v |= (w.generation as u64) << (4 * k);
        }
    }
    WIN_GENS.store(v, Ordering::Release);
    // The GPU's view of the windows follows (gpu.rs): a window gone is named no more.
    gpu::windows_changed();
    // Op 75's doorbell: whether an app is in front may have changed with the table (front.rs).
    front::changed();
}

/// Op 5's byte 12, an app in front: a window up whose owner lives. From `WIN_GENS` and the live generations, not `APP`, so the map hears the moment a front app's process ends (owner, 2026-11-11, on the Pro: Mahere killed with `diag kill`, op 5 kept saying an app was in front, and the map ignored every gesture but the corners until the display was restarted), whatever the render thread is doing; its next pass drops the window and gives the map the glass (`reaper`).
fn app_live() -> bool {
    let w = WIN_GENS.load(Ordering::Acquire);
    (0..SURFACES).any(|k| {
        let g = ferros_sys::surface_generation(w, k);
        g != 0 && g == live_gen(k)
    })
}

/// The app window in front as this display last composed it (ferros_sys `BELL_FRONT`, `front_word`; WINDOWS.md "Stop"), kept by `full_follow` and registered with the kernel at start, which reads it at power + volume down and ends that app without asking anything of this process.
static FRONT: AtomicU64 = AtomicU64::new(0);

/// The windows' owners' doorbell: asleep on the bell word until the kernel rings it (a surface freed as its process ends, or given out), then the render thread woken by its doorbell (`ring_bell`) for a pass, whose top drops every window whose owner is gone. No timer: a process's end is the only thing that wakes it.
extern "C" fn reaper(_: u64) -> ! {
    let mut seen = SURF_LIVE.load(Ordering::Acquire);
    loop {
        ferros_sys::wait(&SURF_LIVE, seen, 0);
        let v = SURF_LIVE.load(Ordering::Acquire);
        if v != seen {
            seen = v;
            // Op 5's byte 12 reads the owners at once (`app_live`), so op 75's doorbell rings now too, before the render thread drops the window (front.rs).
            front::changed();
            ring_bell();
        }
    }
}
/// Bit 63 of a surface pixel: see-through.
const CLEAR: u64 = 1 << 63;
/// The rows outside the app's circle at the top and at the bottom (`chrome_rows`): the bars' rows.
static mut CHROME_TOP: usize = 0;
/// The console's rows, the bars' top band: `CHROME_TOP`, or down to the quick row's floor where that is lower (quick.rs `rows`; since 2026-11-11 the row reaches past the chrome rows to touch the glass's sides).
static mut BAR_TOP: usize = 0;
/// Full screen (owner, 2026-11-07, then the deck swipe; 2026-11-11 the quick row's middle circle too, and later that day the deck swipe again with an app in front: "the swipe in on home whilist in a kist needs to show/hide controls"; since 2026-11-26 the deck swipe alone, the middle circle permissions): the console and the helm hidden (the app's circle no longer clips anything since 2026-11-12, "Drawn under the controls", so full screen is only the controls hidden), only the glass's edge left (black, and orange on development builds). The app window in front's own flag (`Win::full`, switched by op 43), followed by `full_follow` whenever the windows change; off with no app in front. The helm is hidden but stays the system's on the hit map, undrawn, so deck's swipe there switches it back; the console and the quick row are gone, not drawn (`bar_line`) and not on the hit map (hit.rs `row`, which reads the bars' ids on the helm's rows alone while this is on), so the app has those pixels and their touches (owner, 2026-11-11, on the Pro: "helm should be functional but not visible in full screen, whilist console should be gone gone"), and the privacy indicators beside the camera go with them (owner, 2026-12-10; until then drawn in full screen too, 2026-11-26, so that a full-screen app could not hide a live microphone: answered since by op 43 being the system's alone, so only the person hides the controls). The map shuts the quick row at once when it turns this on itself (deck's swipe).
static mut FULL: bool = false;
static mut CHROME_BOT: usize = 0;
/// The bars (owner, 2026-11-07): the console, the circles at the top of the screen (the radios' switches and the system's indicators), over the `BAR_TOP` rows (the quick row with them), then the helm, deck and back at the bottom, over the `CHROME_BOT` rows. They are the frontmost layer but the glass's edge, over the deck and every app alike, in screen coordinates, so nothing transforms them. Drawn as fluor draws: front to back from empty, into fluor's 16-bit α + darkness (`G2T16`), by fluor's one `under`; redrawn only when what they show changes (`console_draw`, `helm_draw`).
static mut BAR: usize = 1;
/// The bars decoded once a redraw to working values with their transparency (`working`), so a publish folds the scene under them with no table walk; and each row's columns holding any of them, (from, to), so the rest of a row passes untouched.
static mut BAR_W: usize = 1;
static mut BAR_SPAN: usize = 1;
/// The bars as a mailbox (COMPOSITOR.md, step 1): the console's worker draws `BAR` and decodes the whole of it into these back buffers, then says so (`CON_READY`, with the rectangle that changed against the front, `CON_RECT`); the render thread swaps them with the front ones at a pass's top, where no publish is reading, and publishes that rectangle. The worker draws again only once the render thread has taken the last.
static mut BAR_W_BACK: usize = 1;
static mut BAR_SPAN_BACK: usize = 1;
static CON_READY: AtomicU64 = AtomicU64::new(0);
/// Bumped by the render thread every pass, to wake the worker to look at the console's key.
static CON_NUDGE: AtomicU64 = AtomicU64::new(0);
static mut CON_RECT: [draw::Rect; 2] = [draw::Rect::EMPTY; 2];
/// The worker's own glyph engine: its cache is not shared with the render thread's.
static mut CON_GLYPHS: Option<glyphs::Glyphs> = None;
/// What the console last drew (the minute, the radios, their measures, the switches), so it redraws when one changes.
static mut CONSOLE_KEY: i64 = -1;
/// Each console circle's look at its last draw (`console_draw`; 0 not drawn), whether the console was ever drawn whole, and the rows the last draw changed, [lo, hi) of the bars' rows.
static mut CON_CIRCLE_KEYS: [u64; CON_CIRCLES] = [0; CON_CIRCLES];
/// Each console circle's body key at its last body draw (`console_draw`; 0 not drawn), the bodies drawn and the blits' time since the last report (the 32-draw line).
static mut CON_BODY_KEYS: [u64; CON_CIRCLES] = [0; CON_CIRCLES];
static mut CON_BODIES: u64 = 0;
static mut CON_BLIT_US: u64 = 0;
/// The console's bodies (2026-11-11, owner: "they get drawn once into a buffer and then that circle RGBA just gets blit px for px right to the screen"): each circle's vessel and switched-off art, fluor's α + darkness, over the chrome rows at the top (`console_draw`).
static mut BODY: usize = 1;
/// Each console circle where it was last drawn (x, y, r): a circle that moved empties where it was as well as where it is (none moves today: the quick row moved until 2026-11-11, and slides in its own sprite now).
static mut CON_CIRCLE_AT: [(f32, f32, f32); CON_CIRCLES] = [(0., 0., 0.); CON_CIRCLES];
/// The console's circles: the corners' (at most 16).
const CON_CIRCLES: usize = 16;
static mut CON_DRAWN: bool = false;
static mut CON_ROWS: (usize, usize) = (0, 0);
/// Measuring the console's redraws: the parts of its key at the last draw, how often each has moved, the draws' summed time and their count.
static mut CONSOLE_PARTS: [u64; 5] = [0; 5];
static mut CONSOLE_WHY: [u32; 5] = [0; 5];
static mut CONSOLE_US: [u64; 2] = [0; 2];
static mut CONSOLE_SLOW: [u64; 3] = [0; 3];

/// A screen row's row in the bars (`BAR`): the console's `BAR_TOP` rows first, then the helm's `CHROME_BOT`; none for the rows between.
#[inline]
fn bar_row(y: usize, height: usize) -> Option<usize> {
    let (top, bot) = unsafe { (BAR_TOP, CHROME_BOT) };
    if y < top { Some(y) } else if y >= height - bot { Some(top + y - (height - bot)) } else { None }
}

/// The bars at screen row `y`: the columns holding any of them (from, to) and the row's decoded pixels (`BAR_W`); an empty span and no pixels off their rows.
#[inline]
fn bar_line(y: usize, width: usize, height: usize) -> ((usize, usize), &'static [u64]) {
    // Full screen: the bars hidden, the quick row with them, every publish passing their rows untouched (owner, 2026-11-11: the console "gone gone"; until then its rows showed while the bars held any of the quick row, pulled from the doorway, so the row's circle could switch full screen off; deck's swipe is the way back now).
    // The privacy indicators go with them (owner, 2026-12-10: "The ring around the cam needs to go, same with any other permissions indicators or anything else while the controls are hidden").
    // That is safe because only the person hides the controls: op 43 is the system's alone since the same day (the owner's choice, "Apps can't hide controls"), so no app can hide a live microphone by itself, which was the 2026-11-26 worry.
    if unsafe { FULL } {
        return ((0, 0), &[]);
    }
    match bar_row(y, height) {
        Some(b) => unsafe {
            let s = *(BAR_SPAN as *const (u16, u16)).add(b);
            ((s.0 as usize, s.1 as usize), core::slice::from_raw_parts((BAR_W as *const u64).add(b * width), width))
        },
        None => ((0, 0), &[]),
    }
}

/// Surface k's pixels.
fn surface(k: usize, width: usize, height: usize) -> &'static mut [u64] {
    unsafe { core::slice::from_raw_parts_mut((SURFS + k * SURFACE_BYTES + PORCH) as *mut u64, width * height) }
}

/// The surface a client names by its base (its own `dma` of the surface it was given). A message from another process: the base is checked, not trusted.
fn surface_of(base: u64) -> Option<usize> {
    let off = base.wrapping_sub(unsafe { SURFS } as u64) as usize;
    if off % SURFACE_BYTES == PORCH && off / SURFACE_BYTES < SURFACES { Some(off / SURFACE_BYTES) } else { None }
}

// ---- whose surface (2026-11-12, found by the GPU's isolation work: a client's op 22 named a surface by its base and the display never asked whose it was, so one app could show another's surface as its own window, draw text into it, take its events, raise it or send it behind) ----

/// A reply's status: the surface the op names, or the window it acts on, is not the caller's.
const NOT_YOURS: u8 = ferros_sys::window::NOT_YOURS;
/// What the caller of the request being run holds (`caller_of`), for the render thread's ops: set from the ring's slot before its request runs, 0 for the display's own runs (a frame replayed, the quick row's capture), so an op that names a surface refuses there.
static mut HOLDS: u64 = 0;
/// Each ring slot's caller's holdings, written with the slot's message (`RING_ROOM`).
static mut RING_HOLDS: [u64; RING] = [0; RING];
/// How many ops were refused as not the caller's, for the console (a line at the 1st, 2nd, 4th, 8th...: an app that keeps asking does not flood it, and no clock is needed).
static NOT_YOURS_COUNT: AtomicU64 = AtomicU64::new(0);

/// The ops that name a surface or act on another's window, or carry such ops (a batch, a flight), the system's own (78 and 79, the icon cache; 80, the windows as they stood; 87, the loading pies; 95 to 98, a page's picture; 99 and 100, the deck's keyboard and its events; 101, the fade view) and the system's alone on a release build (58 the hit view, 84 the screenshot, 85 the offer): their caller's holdings are asked of the kernel as they arrive.
/// An op left off this list runs with holdings 0, so a system-only op left off is refused to everyone (2026-11-20: 78 and 79 were, and no kist icon ever reached the glass).
fn names_surface(op: u8) -> bool {
    matches!(op, 15 | 22 | 23 | 26 | 27 | 29 | 43 | 45 | 54 | 56 | 58 | 59 | 60 | 61 | 62 | 66 | 67 | 68 | 69 | 70 | 71 | 73 | 74 | 76 | 78 | 79 | 80 | 84 | 85 | 87 | 88 | 89 | 90 | 95 | 96 | 97 | 98 | 99 | 100 | 101 | 106)
}

/// What the process behind the call holds (kernel SYS_CALLER: bit `CALLER_SURFACE0` + k surface slot k, `CALLER_SETTINGS`, `CALLER_KIST`), asked with its reply token before the reply; 0 when the kernel says nothing (a kernel from before the call: every op that names a surface is then refused, never trusted to the client's word).
fn caller_of(tok: &[u8; 32]) -> u64 {
    ferros_sys::caller(tok).unwrap_or(0)
}

/// Whether holdings `h` hold surface k: the caller's own window, its own pixels.
#[inline]
fn holds(h: u64, k: usize) -> bool {
    ferros_sys::caller_holds_surface(h, k)
}

/// Whether holdings `h` may move the window on surface k (front, behind, full screen, a key): its holder, or the system's window management (the Settings holder: the map, the attest screen).
#[inline]
fn manages(h: u64, k: usize) -> bool {
    holds(h, k) || h & ferros_sys::CALLER_SETTINGS != 0
}

/// The surface op `m` names that holdings `h` do not reach, if any: a show's surface or its mailbox's buffer (22), a done (23), text drawn into it (26, 29), the keyboard wanted for it (68), a window to the front (59, its holder's or the system's). The ops on the app window in front (43, 60, 61) are checked where the front is known, as they run.
fn not_theirs(m: &[u8], h: u64) -> Option<usize> {
    let at = |i: usize| surface_of(u64::from_le_bytes(m[i..i + 8].try_into().unwrap())).filter(|&k| !holds(h, k));
    match m.first() {
        // The layered form's pixel layers (layered.rs): each source the caller's too.
        Some(22) if m.len() > layered::TAIL => at(9).or_else(|| at(28)).or_else(|| layered::sources(m).find_map(|b| surface_of(b).filter(|&k| !holds(h, k)))),
        Some(22) if m.len() >= 36 => at(9).or_else(|| at(28)),
        Some(22) if m.len() >= 18 => at(9),
        Some(23) if m.len() >= 9 => at(1),
        Some(26 | 29) if m.len() >= 17 => at(1),
        // The keyboard wanted for a window: its holder's alone (WINDOWS.md "The keyboard").
        Some(68) if m.len() >= 10 => at(1),
        Some(59) if m.len() >= 3 => Some(m[1] as usize).filter(|&k| k < SURFACES && !manages(h, k)),
        _ => None,
    }
}

/// How many shows were refused a level above the app's, for the console (a line at the 1st, 2nd, 4th, 8th..., as `NOT_YOURS_COUNT`).
static LEVEL_REFUSED_COUNT: AtomicU64 = AtomicU64::new(0);

/// Whether holdings `h` are the system's: the Settings holder (the map, the attest screen), never a kist. The kernel hands a kist no Settings (`kist_object`), so the kist bit states the rule rather than catching a case: a kist is never the system, whatever it is handed later.
#[inline]
fn system(h: u64) -> bool {
    h & ferros_sys::CALLER_SETTINGS != 0 && h & ferros_sys::CALLER_KIST == 0
}

/// The level a show (op 22, alone or inside a batch or a flight) asks that holdings `h` may not have, if any: above the app's (input, the system's) is the system's alone (2026-11-12: any client could pick any level, so a kist could put its window in front of the attest screen or the keyboard and pass for them). The level byte is the client's own word, so it is held to what the kernel says the caller holds.
fn level_not_theirs(m: &[u8], h: u64) -> Option<u8> {
    match m.first() {
        Some(22) if m.len() >= 18 && m[17] != ferros_sys::window::APP && !system(h) => Some(m[17]),
        _ => None,
    }
}

/// One show refused its level: counted, and on the console at every power of two. Its status is `NOT_YOURS`: the level is not the caller's to take.
fn level_refused(level: u8, h: u64) -> u8 {
    let n = LEVEL_REFUSED_COUNT.fetch_add(1, Ordering::Relaxed) + 1;
    if n & (n - 1) == 0 {
        let mut l = Log { grants: unsafe { PANIC_GRANTS }, buf: [0; 256], n: 0 };
        l.s(b"display: a show at level A#");
        l.dec(level as u64);
        l.s(if h & ferros_sys::CALLER_KIST != 0 { b" from a kist".as_slice() } else { b" from no system process".as_slice() });
        l.s(b", above the app's: refused (A#");
        l.dec(n);
        l.s(b" so far)\n");
        l.flush();
    }
    NOT_YOURS
}

/// One refusal as not the caller's: counted, and on the console at every power of two.
fn not_yours(op: u8, k: usize) -> u8 {
    let n = NOT_YOURS_COUNT.fetch_add(1, Ordering::Relaxed) + 1;
    if n & (n - 1) == 0 {
        let mut l = Log { grants: unsafe { PANIC_GRANTS }, buf: [0; 256], n: 0 };
        l.s(b"display: op A#");
        l.dec(op as u64);
        l.s(b" names surface A#");
        l.dec(k as u64);
        l.s(b", not the caller's: refused (A#");
        l.dec(n);
        l.s(b" so far)\n");
        l.flush();
    }
    NOT_YOURS
}

/// Where each window's pixels are, by the surface the window is on: itself, or the other buffer of a mailbox (op 22's 36-byte form, GPU-KISTS.md 1.4), a surface its owner draws its next frame into while the display reads this one.
pub static mut PIXELS: [u8; SURFACES] = {
    let mut p = [0u8; SURFACES];
    let mut k = 0;
    while k < SURFACES {
        p[k] = k as u8;
        k += 1;
    }
    p
};

/// The pixels of the window on surface k (`PIXELS`).
fn window_pixels(k: usize, width: usize, height: usize) -> &'static mut [u64] {
    surface(unsafe { PIXELS[k] } as usize, width, height)
}

/// What this display reads beyond the forms every client may send, op 5's byte 14 (a client of an older display gets 14 bytes and assumes none; byte 13 is the Escapes count, op 76): bit 0, a ring in op 22's 50-byte form (`Ring`); bit 1 (2026-11-21), the layered form after it (layered.rs, GPU-COMPOSE.md 3.1).
const FEATURES: u8 = 1 | 2;

/// A window's scrolling pane as a ring of rows (op 22's 50-byte form; DISPLAY-SCROLL.md section 2, option B, 2026-11-17): screen row y inside the rect's rows and columns is read from surface row `y0 + (y − y0 + o) mod H`, H = y1 − y0, and every other pixel where it is.
/// A scroll then moves the origin, never the pixels (fluor's ferros host, `paint::ring`, writes its damage thru the same map).
/// Stated with every show: a show without the form has none (`NO_RING`), so nothing of it is held that its window did not just say; the idle fill reads thru the ring its window's last show named.
#[derive(Clone, Copy)]
struct Ring {
    x0: usize,
    x1: usize,
    y0: usize,
    y1: usize,
    o: usize,
}
/// No ring: no row is inside it (y1 = 0), so every row is read where it is.
const NO_RING: Ring = Ring { x0: 0, x1: 0, y0: 0, y1: 0, o: 0 };
/// Each window's ring, by its surface (as `WINS`); written by op 22 on the render thread, read by the publish's threads while the render thread waits for them.
static mut RINGS: [Ring; SURFACES] = [NO_RING; SURFACES];

/// The ring op 22's 50-byte form names (`[x u16][y u16][w u16][h u16][origin u16]` at byte 40), or `NO_RING` for a shorter form or a height of 0.
/// WHY the checks: the rect and the origin are the client's word, and the reader indexes the surface at `y0 + (y − y0 + o) mod H` for rows and columns inside the rect; a rect past the screen or an origin past its height would read past the surface (a panic in the display for every window).
/// Such a ring is refused, read as none, and said on the console at every power of two.
fn ring_of(m: &[u8], width: usize, height: usize) -> Ring {
    if m.len() < 50 {
        return NO_RING;
    }
    let v = |i: usize| u16::from_le_bytes([m[i], m[i + 1]]) as usize;
    let (x, y, w, h, o) = (v(40), v(42), v(44), v(46), v(48));
    if h == 0 {
        return NO_RING;
    }
    if w == 0 || x + w > width || y + h > height || o >= h {
        let n = RING_REFUSED.fetch_add(1, Ordering::Relaxed) + 1;
        if n & (n - 1) == 0 {
            let mut l = Log { grants: unsafe { PANIC_GRANTS }, buf: [0; 256], n: 0 };
            l.s(b"display: a show's ring outside the screen or past its height (A#");
            l.dec(n);
            l.s(b" so far): read as none\n");
            l.flush();
        }
        return NO_RING;
    }
    Ring { x0: x, x1: x + w, y0: y, y1: y + h, o }
}
static RING_REFUSED: AtomicU64 = AtomicU64::new(0);

/// The surface row screen row `y` of window `k`'s pixels is read from at column `x`: thru its ring inside the ring's rect, else `y`.
/// One compare and one subtraction past the rect test (`y − y0 + o` is under 2H): a row's or a run's, never a pixel's, except in the hit map's rows, written only when the layout changes.
#[inline]
fn src_row(k: usize, y: usize, x: usize) -> usize {
    let g = unsafe { RINGS[k] };
    if y >= g.y0 && y < g.y1 && x >= g.x0 && x < g.x1 {
        let (r, h) = (y - g.y0 + g.o, g.y1 - g.y0);
        g.y0 + if r >= h { r - h } else { r }
    } else {
        y
    }
}

/// Columns `a..b` of screen row `y` cut where any ring of the chain's windows starts or ends on that row, into `cuts` (the first `a`, the last `b`), so each run reads every window from one source row (`src_row` at the run's first column holds for the whole run).
/// Returns how many cuts; one run, `a..b`, when no ring of the chain reaches the row.
fn ring_cuts(chain: &[u8], order: &[(u8, u8, u8)], y: usize, a: usize, b: usize, cuts: &mut [usize; 2 * SURFACES + 2]) -> usize {
    cuts[0] = a;
    let mut n = 1;
    for &i in chain {
        let g = unsafe { RINGS[order[i as usize].0 as usize] };
        if y < g.y0 || y >= g.y1 {
            continue;
        }
        for e in [g.x0, g.x1] {
            if e > a && e < b && !cuts[..n].contains(&e) {
                // In order: each new edge goes in where it belongs.
                let mut at = n;
                while cuts[at - 1] > e {
                    cuts[at] = cuts[at - 1];
                    at -= 1;
                }
                cuts[at] = e;
                n += 1;
            }
        }
    }
    cuts[n] = b;
    n + 1
}

/// The windows up, frontmost first: (surface, window), at most one a slot.
fn front_order() -> ([(usize, Win); SURFACES], usize) {
    let mut v = [(0usize, Win { generation: 0, level: 0, order: 0, rect: draw::Rect::EMPTY, format: 0, mode: 0, back: false, full: false }); SURFACES];
    let mut n = 0;
    for k in 0..SURFACES {
        // A window behind is in no stack: nothing of it is composed or owns a pixel.
        if let Some(w) = unsafe { WINS[k] }.filter(|w| !w.back) {
            // Insertion by (level, order), highest first.
            let mut at = n;
            while at > 0 && (v[at - 1].1.level, v[at - 1].1.order) < (w.level, w.order) {
                v[at] = v[at - 1];
                at -= 1;
            }
            v[at] = (k, w);
            n += 1;
        }
    }
    (v, n)
}

/// The layer stack as bands and spans (WINDOWS.md, "The layer stack", 2026-11-02; the geometry is fluor's `layout`, shared with Photon's stacking), rebuilt only when the windows change (`layout_build`), never per frame.
/// A span's chain is the windows covering it, frontmost first, cut after the first opaque one: nothing behind an opaque window is ever read. Publishing a row walks its band's spans: a span with one opaque working window is a copy, a chain of working windows in Normal is the branchless select, anything else (a 16-bit fluor surface with its alpha, a blend mode) is the general fold.
/// At most a window a slot (sixteen), so at most 33 bands and 33 spans a band; the chains index `ORDER`.
type Band = fluor::layout::Band<SURFACES, { 2 * SURFACES + 1 }>;
static mut BANDS: [Band; 2 * SURFACES + 1] = [Band::NONE; 2 * SURFACES + 1];
static mut NBANDS: usize = 0;
/// The layout's layers, frontmost first, as its chains index them: (surface, format, mode).
static mut ORDER: [(u8, u8, u8); SURFACES] = [(0, 0, 0); SURFACES];
/// A window's mode byte (op 22, `ferros_sys::window`): bits 0-2 the blend mode in fluor's order (0 Normal, 1 Multiply, 2 Screen, 3 Add, 4 Subtract, 5 Overlay, 6 Darken, 7 Lighten), bit 3 opaque (no see-through pixel anywhere: the chain stops at it).
/// Bit 4 (`IDS`) is the show's, not the window's: the frame's hit ids were written into its plane this frame, and is taken off before the byte is kept (`ids_bit`).
const MODE_MASK: u8 = 7;
const OPAQUE: u8 = 8;
/// The mode byte's bit 5 (ferros_sys `window::ABSOLUTE`): the window's colour is absolute, presented with the absolute set (present.rs: E at the set stop thru the ODT alone) whatever the room's white does.
const ABSOLUTE: u8 = ferros_sys::window::ABSOLUTE;
/// The mode byte's bit 6 (ferros_sys `window::PANEL`): the window's `BAKED` pixels are the panel's own codes, passed thru the present untouched (Cal's sweep).
const PANEL: u8 = ferros_sys::window::PANEL;
/// Op 22's mode byte, bit 4: this show's frame wrote its hit ids into the window's plane (docs/HITMAP.md "The plane is the map, written at rest"), so its present copies them into the map's low half over the rows it composes (hit.rs `Write::Ids`); a show without it leaves the map's ids as the last show with it did. The app writes ids at rest only (no finger down, no glide), so the bit is clear through a scroll or a drag and set the frame after.
const IDS: u8 = 1 << 4;

/// A show's mode byte split (op 22's byte 27, 0 for a shorter form): the window's own mode, kept and compared from show to show, and whether this show's frame wrote its ids (`IDS`). Kept with the mode, the bit would differ from one show to the next and every show would raise the window and lay the stack out again.
fn ids_bit(m: &[u8]) -> (u8, bool) {
    let b = if m.len() > 27 { m[27] } else { 0 };
    (b & !IDS, b & IDS != 0)
}
fn layout_build(width: usize, height: usize) {
    unsafe { HITS_STALE = true };
    let (ord, n) = front_order();
    let mut layers = [fluor::layout::Layer { x0: 0, y0: 0, x1: 0, y1: 0, opaque: false }; SURFACES];
    for (i, &(k, w)) in ord[..n].iter().enumerate() {
        // A system window over the whole screen is the only thing on the glass, whatever its pixels say (the owner, 2026-12-08: "mahere is showing between the attest orb and the keyboard"; the attest screen's keyboard was see-through above its top row, the display composed the kist behind it there and the hit map gave the kist those pixels).
        // Taken as opaque here, the chain ends at it: nothing behind is read, composed or given a pixel's touch, and a see-through pixel of its own is black and nobody's.
        // The system level is the system's alone (`level_not_theirs`), so no kist's window is ever cut in front of another by this.
        let alone = w.level == ferros_sys::window::SYSTEM && w.rect == draw::Rect::full(width, height);
        layers[i] = fluor::layout::Layer { x0: w.rect.x0, y0: w.rect.y0, x1: w.rect.x1, y1: w.rect.y1, opaque: alone || w.mode & OPAQUE != 0 };
        unsafe { ORDER[i] = (k as u8, w.format, w.mode) };
    }
    unsafe { NBANDS = fluor::layout::layout(&layers[..n], width, height, core::slice::from_raw_parts_mut(&raw mut BANDS as *mut Band, 2 * SURFACES + 1)) };
    card_follow(width, height);
    gkeys_follow(width, height);
}

/// A working pixel's transparency, Q14: 0 opaque, 16384 clear (bit 63, the see-through bit every working surface may set), between from bits 49-62 (a decoded fluor surface's alpha; a working surface's own clients declare only the bit, and the display's text ops leave a glyph's fringe over a clear pixel there, premultiplied as a decoded fluor pixel is).
#[inline]
fn trans(p: u64) -> u64 {
    if p >> 63 != 0 { 16384 } else { p >> 49 & 0x3FFF }
}

/// One layer folded under the composite so far (`acc` with transparency `t`), as fluor's `Blend::under` does it front to back, on the working values: each channel gains the mode's value of (composite, layer) by what the layer's alpha fills of what was still transparent, and the transparency is the product. The mode is the one of the layer above (how that layer sits on what is beneath it). Modes are defined against white (Q14 16384) as fluor's are against the top code; brighter working values (the canvas goes to four times white) are taken as the math gives, and a channel saturates at the field: 16 bits is what a working value holds, and Add past the field is the mode's own definition, as fluor's Add saturates at its one.
/// The composite `acc` is premultiplied (what is still transparent is black), and so is the layer: `working` decodes a fluor pixel as its light over black, α − darkness. fluor's `under` takes its top as the accumulated value and its bottom's colour straight (the bottom's α comes in once, through `consumed`), so the mode here sees the layer straight, b / α with α = 1 − its transparency, and its value is deposited by t · α. Written out, mode(a, b / α) · α is fluor's `visible` on (a · α, b) with α itself as the unit, the same function scaled: Normal gives b, Multiply a·b, Screen α − (1 − a)(α − b), Add a·α + b and so on, so no division by α is ever taken and Normal is exactly `acc + b · t`, `under_pm`. (Until 2026-11-07 the layer went in as it was decoded, premultiplied, and was multiplied by its α again: a translucent fluor window behind another came out too dark, and the other modes ran on premultiplied colour.) A working surface's pixel is opaque or see-through, α 1 or nothing, so it folds exactly as before.
/// Baked (bake.rs), the modes other than Normal are taken against the bake's own white (`Bake::white`, a channel's code for white): the codes go into the mode as Q14 of white and come back by it, so Multiply by white is still no change. Normal needs no unit (it is `b`) and takes no division.
#[inline]
fn fold(acc: u64, t: u64, p: u64, mode: u8) -> (u64, u64) {
    let tp = trans(p);
    // The layer's α, Q14.
    let la = 16384 - tp;
    // WHY: a see-through layer pixel (bit 63; a fluor pixel whose α is under a Q14 step decodes the same, `working`) adds nothing and leaves the transparency as it was, and `visible` with α 0 as its unit would divide by zero in Multiply, Screen and Overlay (a panic in the display server for every app).
    if la == 0 {
        return (acc, t);
    }
    let normal = mode & MODE_MASK == 0;
    let white = bake::now().white;
    let ch = |sh: u32, c: usize| -> u64 {
        let (a, b) = ((acc >> sh & 0xFFFF) as i64, (p >> sh & 0xFFFF) as i64);
        // The mode's value on the composite and the straight layer, times the layer's α: fluor's one definition of the eight modes (BlendMode::visible) with the layer's α as its white.
        let m = if normal {
            b
        } else {
            // No guard on the divisor: white's code is the bake's, and at the dimmest the slider reaches (white 1/64 of its E peak, `brightness`) it is still about 9800 of 65472 on every channel.
            let w = white[c] as i64;
            fluor::pixel::BlendMode::from_byte(mode).visible((a * la as i64 >> 14) * 16384 / w, b * 16384 / w, la as i64) * w / 16384
        };
        let v = a + (m * t as i64 >> 14);
        (if v < 0 { 0 } else if v > 0xFFFF { 0xFFFF } else { v } as u64) << sh
    };
    let t2 = (t * tp) >> 14;
    ((acc & 1 << 48) | ch(0, 0) | ch(16, 1) | ch(32, 2) | t2 << 49 | if t2 == 16384 { 1 << 63 } else { 0 }, t2)
}

/// A composed pixel's transparency bits from its second step up (bits 50-62): non-zero, with the see-through bit clear, on a partly covered pixel. A transparency of one step (bit 49 alone) is opaque: fluor marks every opaque pixel so (its α 65535 has no Q14 form, 16384 − 65535 / 4 = 1; fluor host/panel.rs), and what that step lets thru is at most a working step of what is behind (1/16384 of it), so taking it as opaque changes no pixel by more than the field's own rounding while sparing the walk every pixel of a baked window (on the Pro, 2026-11-21: every Photon pixel beside the keyboard carries it).
const PARTIAL: u64 = 0x1FFF << 50;
/// The partly covered pixels `partial_run` composed and its ticks, since `show_parts`' last line.
static APP_PARTIAL: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// A selected run's see-through pixels emptied (their channels nothing: black where every window is see-through, as the select has always left them), and each 16-pixel block holding a partly covered pixel (`PARTIAL`) marked, bit j for the block from 16j: the only blocks `partial_run` visits. A run is at most a row (`px` holds 1344 pixels, 84 blocks), so every block has its bit. Each block is one OR of its pixels and one bit set, branch free, in the pass that has always cleared the see-through pixels.
#[inline(always)]
fn clear_mark(run: &mut [u64]) -> u128 {
    let mut blocks = 0u128;
    for (j, c) in run.chunks_mut(16).enumerate() {
        let mut o = 0u64;
        for p in c.iter_mut() {
            *p &= ((*p >> 63) ^ 1).wrapping_neg();
            o |= *p;
        }
        blocks |= ((o & PARTIAL != 0) as u128) << j;
    }
    blocks
}

/// A run's partly covered pixels composed whole, in working values (owner, 2026-11-21, the keyboard's antialiased edge over Photon: "Sure on the edge pixels."). The plain and select paths take each pixel from its frontmost window that is not see-through, by the see-through bit alone: exact for an opaque pixel and a clear one, but a partly covered pixel (its transparency in bits 49-62) went out as its own light over black, a dark staircase wherever it stands over a window (the keyboard's surround along its 30° key tops, 0542ee39).
/// Here each such pixel (`px[x]`, as the select left it) is walked front to back over the chain's windows by fluor's `under` in working values: the layer's premultiplied working value by what is still transparent, the transparency the product with the layer's own, until a layer is opaque; what is still transparent at the end is over black. The sum is then baked as a working surface's row is (`neon::bake16`, 16 pixels at a time), so a pixel the front covers whole comes out as `layer_row` bakes it. Never in the panel's codes: the bake is not linear (the roll-off, the ODT, the panel's 1/2.19), so codes mixed by a share are not the codes of the light mixed by it.
/// Where the working values come from: a working (format 0) window's are its own pixels, as its client wrote them (ahau's keyboard). A baked window's (Photon's) exist only in its client, which bakes in its own process (fluor's host, op 65): the display holds codes. They are unbaked (`Bake::unbake_px`): the bake is one monotone function a channel (the roll-off, then the panel's 1/2.19 after the ODT, a matrix with an inverse), so the unbake is its inverse up to the rounding of the code, which is finer than the working field's step over most of the range; a premultiplied pixel's codes are its light over black, and their unbake its premultiplied working value. Lost only where the bake lost it: past the panel's gamut and in the roll-off's last stops.
/// A partly covered pixel over nothing (no window behind it shows) is left as it came, its light over black. The opaque and clear pixels pay one OR each, in the pass that has always cleared the see-through ones (`clear_mark`), which marks the 16-pixel blocks holding a partly covered pixel (`blocks`, bit j for the block from `a` + 16j); this walk visits only those blocks.
/// GPU-COMPOSE: the same per-pixel rule (front to back, `under` in working values, then the bake) is what a compose kernel does for every pixel of a partly covered window; the baked window behind is unbaked there the same way, or held as working values until the compose's last step.
#[inline(never)]
fn partial_run(px: &mut [u64], blocks: u128, chain: &[u8], order: &[(u8, u8, u8)], y: usize, a: usize, b: usize, width: usize, height: usize) {
    let t0 = now();
    // Each layer's source row for this run (`ring_cuts`: one source row a window in a run) and its format.
    let mut srcs: [&[u64]; SURFACES] = [&[]; SURFACES];
    let mut fmts = [0u8; SURFACES];
    // The display's bake, the identity (bake.rs): a `BAKED` window's g2t codes unbaked to working values and the sum converted back. Absolute windows are the present's to tell apart (present.rs), not the bake's.
    let bk = bake::now();
    for (n, &i) in chain.iter().enumerate() {
        let (k, f, _) = order[i as usize];
        let sy = src_row(k as usize, y, a);
        srcs[n] = &window_pixels(k as usize, width, height)[sy * width..(sy + 1) * width];
        fmts[n] = f;
    }
    let (mut blk, mut at, mut m, mut count) = ([0u64; 16], [0usize; 16], 0usize, 0u64);
    let mut flush = |blk: &mut [u64; 16], at: &[usize; 16], m: usize, px: &mut [u64]| {
        unsafe { neon::bake16(&bk.odt, blk.as_ptr(), blk.as_mut_ptr()) };
        for j in 0..m {
            px[at[j]] = blk[j];
        }
    };
    // The marked blocks' columns, lowest first. WHY the min: the run's last block is short when its length is no multiple of 16; past `b` are the next run's pixels, another chain's, which must not be composed with this chain's windows.
    let xs = core::iter::successors(Some(blocks), |&s| Some(s & s.wrapping_sub(1))).take_while(|&s| s != 0).flat_map(|s| {
        let x0 = a + ((s.trailing_zeros() as usize) << 4);
        x0..(x0 + 16).min(b)
    });
    for x in xs {
        if px[x] & PARTIAL == 0 {
            continue;
        }
        let (mut acc, mut t, mut shown) = ([0f32; 3], 1f32, 0u32);
        for (s, &f) in srcs[..chain.len()].iter().zip(&fmts) {
            let p = s[x];
            if p >> 63 != 0 {
                continue;
            }
            let w = if f == BAKED { bk.unbake_px(p) } else { [(p & 0xFFFF) as f32, (p >> 16 & 0xFFFF) as f32, (p >> 32 & 0xFFFF) as f32] };
            for c in 0..3 {
                acc[c] += w[c] * t;
            }
            let lt = p >> 49 & 0x3FFF;
            t *= lt as f32 * (1. / 16384.);
            shown += 1;
            if lt == 0 {
                break;
            }
        }
        if shown < 2 {
            continue;
        }
        // To the working field, rounded (a working surface's own step); the sum is at most the field's top (each layer's value at most its share of it), and the cast holds a rounding past it there.
        let q = |v: f32| (v + 0.5) as u16 as u64;
        blk[m] = (px[x] & 1 << 48) | q(acc[0]) | q(acc[1]) << 16 | q(acc[2]) << 32;
        at[m] = x;
        m += 1;
        count += 1;
        if m == 16 {
            flush(&mut blk, &at, m, px);
            m = 0;
        }
    }
    if m > 0 {
        flush(&mut blk, &at, m, px);
    }
    APP_PARTIAL[0].fetch_add(count, Ordering::Relaxed);
    APP_PARTIAL[1].fetch_add(now() - t0, Ordering::Relaxed);
}

/// Window layer (surface `k`, its `format`) row `y`, columns `a..b`, into `out[a..b]` as baked pixels with their transparency (bits 49-62; the see-through bit, a see-through pixel's channels nothing whatever the client left under the bit): a baked surface's (`BAKED`) as they are, a working one's (format 0) and fluor's (`G2T16`) baked here, every frame (bake.rs): the work a baked surface spares the display.
/// `a..b` is one run of `ring_cuts`: its source row is the window's ring's row for `y` (`src_row`).
fn layer_row(k: usize, format: u8, y: usize, a: usize, b: usize, width: usize, height: usize, out: &mut [u64]) {
    // A layered window (layered.rs): its layers and its noise composed into the row.
    if format == layered::FORMAT {
        layered::row(k, y, a, b, width, height, out);
        return;
    }
    let y = src_row(k, y, a);
    let src = &window_pixels(k, width, height)[y * width + a..y * width + b];
    let dst = &mut out[a..b];
    let bk = bake::now();
    if format == G2T16 {
        bk.g2t_row(src, dst);
        return;
    }
    for (d, &p) in dst.iter_mut().zip(src) {
        *d = if p >> 63 != 0 { CLEAR } else { p };
    }
    if format != BAKED {
        bk.working_row(dst);
    }
}

/// The glass's own corner radius, in panel pixels: a fact of this panel to be tuned on the device (owner, 2026-11-02: "we'll fine tune the radius on this device to squeeze as much out of it"). Android reports 68 at its 1008-wide frame, 91 at the full raster. Tuned by eye to 80; then measured (owner, 2026-11-08, tools/cutout-scan, counting a pixel dead unless it shows pure white: the top-left and bottom-left corners row by row, mirror images of each other and each symmetric about its diagonal): the smallest glass radius whose mask covers every dead pixel whole at the small corners is 80.5 (80 left a few uncovered; the big corners alone would need about 40).
const GLASS_RADIUS: f32 = 80.5;
/// akita's AK3B (1080 × 2400): Android reports 128 (its device overlay's rounded_corner_radius, device/google/akita) where it reports husky's 91. First taken in husky's tuned proportion (80 of 91), 112.5; on the glass the small corners then had about 8 px to spare (owner, 2026-11-08), and 98 cut the small corner's diagonal 8.1 px less (64.8 to 56.7 px along it, exponent 4); then the owner, on the glass: "Let's try 2px smaller radius", 96 (fluor's exponent goes to 5 there: the small corner 303.7 px long and squarer, its diagonal cut 55.6 px). Then "1 more px smaller and then I think we got it": 95, by eye. Then measured (owner, 2026-11-08, tools/cutout-scan: the dead pixels of the top-left and bottom-left corners marked row by row, the two mirror images of each other to the pixel): the smallest glass radius whose mask (fluor's corner walk, as `plan_glass` runs it) covers every dead pixel whole at the small corners is 93.5 (the big corners, twice the small, would need only 45.5); "maximize the squircle". Measured again under the white rule (a pixel dead unless it shows pure white; the fringe red and blue count dead), the bottom-left the top-left mirrored to the pixel, checked dark with the green subpixels alone in a pitch-black room: 95.25.
const GLASS_RADIUS_AKITA: f32 = 95.25;

/// 1 while a development drawing (op 52) holds every phase: nothing else is published until it is released.
static RAW_HOLD: AtomicU64 = AtomicU64::new(0);

/// Whether a pixel centre lies outside the glass's corners at glass radius `g`, as `plan_glass` shapes them (fluor `glass_corner_params`: the superellipse ((R−x)/R)^n + ((R−y)/R)^n = 1 from each corner, the top-left and bottom-right corners twice the others).
fn outside_corners(x: usize, y: usize, w: f32, h: f32, rs: f32, rb: f32, n: i32) -> bool {
    let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
    let (left, top) = (fx < w * 0.5, fy < h * 0.5);
    let r = if left == top { rb } else { rs };
    let (dx, dy) = (if left { fx } else { w - fx }, if top { fy } else { h - fy });
    if dx >= r || dy >= r {
        return false;
    }
    let (u, v) = ((r - dx) / r, (r - dy) / r);
    libm::powf(u, n as f32) + libm::powf(v, n as f32) > 1.0
}

/// Op 52's corners: every phase grey inside the glass's corners at glass radius `g` and the development orange outside them, no mask, no antialiasing (each pixel by its centre). Where orange shows on the glass, the mask at `g` cuts glass; where the grey's corner meets the glass's own edge with no orange, it does not. Returns the corners' (small, big, exponent).
fn raw_corners(width: usize, height: usize, g: f32) -> (f32, f32, i32) {
    let (rs, rb, n) = fluor::paint::edge::glass_corner_params(g, width as f32, height as f32);
    let (inside, outside) = (pack10(800, 800, 800), pack10(1020, 512, 0));
    for k in 0..PHASES {
        let dst = phase_slice(k, width * height);
        for y in 0..height {
            for x in 0..width {
                dst[y * width + x] = if outside_corners(x, y, width as f32, height as f32, rs, rb, n) { outside } else { inside };
            }
        }
    }
    (rs, rb, n)
}

/// Op 52's cutout: every phase black but a white ring 16 px wide from radius `r` out, round (`cx`, `cy`), and a red crosshair through the centre beyond the ring (16 to 64 px past it), no antialiasing. Where the ring's inner edge meets the camera hole with no black between, all round, the hole's edge is `r` about that centre; black showing on one side means the hole sits off that way, the ring cut into on a side means the hole reaches past `r` there.
fn raw_cutout(width: usize, height: usize, cx: f32, cy: f32, r: f32) {
    let (white, red, black) = (pack10(1020, 1020, 1020), pack10(1020, 0, 0), pack10(0, 0, 0));
    let (r0, r1) = (r * r, (r + 16.) * (r + 16.));
    let (c0, c1) = (r + 16., r + 64.);
    for k in 0..PHASES {
        let dst = phase_slice(k, width * height);
        for y in 0..height {
            let dy = y as f32 + 0.5 - cy;
            for x in 0..width {
                let dx = x as f32 + 0.5 - cx;
                let d2 = dx * dx + dy * dy;
                // The crosshair: the pixel row and column holding the centre, beyond the ring.
                let on_axis = (libm::fabsf(dy) < 0.5 && libm::fabsf(dx) >= c0 && libm::fabsf(dx) <= c1) || (libm::fabsf(dx) < 0.5 && libm::fabsf(dy) >= c0 && libm::fabsf(dy) <= c1);
                dst[y * width + x] = if d2 >= r0 && d2 < r1 { white } else if on_axis { red } else { black };
            }
        }
    }
}
/// The cutout's marked map checked on the glass (op 52 mode 4; owner, 2026-11-08: "Draw just the white and black pixels with no anti-aliasing or anything to double check ... I want to make sure it's black"): every pixel black but the rows' spans, white, whole pixels: where the map is right the hole hides every white pixel and the device shows nothing (in a dark room it cannot be found); a lit pixel is the map reaching past the hole. (Drawn the other way round first, white with the spans black: blinding, and a black pixel under a bright screen is the wrong test.) `spans` is (row, first column, last column) each.
/// The dead corners checked in green alone (op 52 mode 5; owner, 2026-11-08: "show just green and no red or blue ... since only red and blue are out of bounds ... if we did it right I shouldn't see a thing in a pitch black room"): every pixel black but the spans, their green subpixels only, whole pixels. `spans` is (row, first column, last column) each, any number a row.
/// Mode 6 draws the same spans white: the camera hole's ring check (owner, 2026-11-08: at the hole the marked pixels show cyan, magenta and the rest, so a dark test proves nothing there): the ring of pixels just outside the hole's map, each of which must show pure white if the map is whole.
fn raw_green(width: usize, height: usize, spans: &[(usize, usize, usize)], white: bool) {
    let (green, black) = (if white { pack10(1020, 1020, 1020) } else { pack10(0, 1020, 0) }, pack10(0, 0, 0));
    for k in 0..PHASES {
        let dst = phase_slice(k, width * height);
        dst.fill(black);
        for &(y, l, r) in spans {
            // WHY the bounds: the spans are the host's; one off the panel draws nothing rather than writing past the frame.
            if y < height && l <= r && r < width {
                dst[y * width + l..y * width + r + 1].fill(green);
            }
        }
    }
}
/// The present stage's colour ramps (op 52's 9, development; owner, 2026-12-05: "Highlights are smashed"): seven columns, red, green, blue, yellow, magenta, cyan and white, each its canvas code from 0 at the top to the field's top (65535, past white's 49911, the whole headroom) at the bottom, presented by the room's set (`present::panel16`, NEON) undithered into every phase.
/// Said on the console: each column's panel codes (16 bits, the top 65472) at its centre down the rows: where its channels first reach the top and for how many rows, how often a channel falls from one row to the next (a ramp's panel codes never fall: 0 is the bar), and the codes at a quarter, a half, three quarters and the last row.
fn raw_present_ramps(width: usize, height: usize) -> alloc::string::String {
    use core::fmt::Write;
    const NAMES: [&str; 7] = ["red", "green", "blue", "yellow", "magenta", "cyan", "white"];
    // Each column's channels on (bit 0 red, 1 green, 2 blue).
    const ON: [u64; 7] = [1, 2, 4, 3, 5, 6, 7];
    let pr = present::now();
    let col = width / 7;
    let zero = unsafe { crate::simd::vdupq_n_u16(0) };
    let cm = neon::Chans::new(7);
    let mut row = alloc::vec![0u32; width];
    // Per column: the previous row's codes, the first row at the top, rows at the top, falls per channel, the codes at the four rows said.
    let mut prev = [[0u16; 3]; 7];
    let mut first = [usize::MAX; 7];
    let mut top = [0usize; 7];
    let mut falls = [[0u32; 3]; 7];
    let mut at = [[[0u16; 3]; 4]; 7];
    for y in 0..height {
        let c = (y as u64 * 65535 / (height as u64 - 1)) as u64;
        for x0 in (0..width & !15).step_by(16) {
            let mut src = [0u64; 16];
            for (j, p) in src.iter_mut().enumerate() {
                // WHY the min: the width is not a multiple of seven (1344 = 7 · 192, 1080 is not), and the few pixels past the seventh column's end are the seventh column's.
                let k = ((x0 + j) / col).min(6);
                *p = (0..3).fold(0u64, |a, ch| a | if ON[k] >> ch & 1 != 0 { c << (16 * ch) } else { 0 });
            }
            let mut panel = [0u64; 16];
            unsafe {
                present::panel16(&pr, src.as_ptr(), panel.as_mut_ptr(), 0);
                neon::present16(panel.as_ptr(), row.as_mut_ptr().add(x0), zero, zero, cm);
            }
            for j in 0..16 {
                let x = x0 + j;
                // WHY the min: as above, the pixels past the seventh column's end.
                let k = (x / col).min(6);
                if x != k * col + col / 2 {
                    continue;
                }
                let p: [u16; 3] = core::array::from_fn(|ch| (panel[j] >> (16 * ch)) as u16);
                for ch in 0..3 {
                    falls[k][ch] += (y > 0 && p[ch] < prev[k][ch]) as u32;
                }
                if p.iter().any(|&v| v >= 65472) {
                    top[k] += 1;
                    first[k] = first[k].min(y);
                }
                for (q, &r) in [height / 4, height / 2, height * 3 / 4, height - 1].iter().enumerate() {
                    if y == r {
                        at[k][q] = p;
                    }
                }
                prev[k] = p;
            }
        }
        for k in 0..PHASES {
            phase_slice(k, width * height)[y * width..(y + 1) * width].copy_from_slice(&row);
        }
    }
    let mut s = alloc::string::String::new();
    let _ = writeln!(s, "display: op 52 present ramps, A#{height} rows, white at row A#{}, phase 0 at G#{:X}", 49911 * (height - 1) / 65535, unsafe { PHASE_BASE[0] });
    for k in 0..7 {
        let _ = write!(s, "display: ramp {}: top from row ", NAMES[k]);
        if first[k] == usize::MAX {
            let _ = write!(s, "none");
        } else {
            let _ = write!(s, "A#{}", first[k]);
        }
        let _ = write!(s, " (A#{} rows), falls A#{} A#{} A#{}; codes at 1/4 1/2 3/4 end:", top[k], falls[k][0], falls[k][1], falls[k][2]);
        for q in 0..4 {
            let _ = write!(s, " {}/{}/{}", at[k][q][0], at[k][q][1], at[k][q][2]);
        }
        let _ = writeln!(s);
    }
    s
}
/// A measurement patch (op 52 mode 8; the panel profiled with the i1 Pro, docs/DISPLAY-CALIB.md, owner 2026-11-08): a disc of radius `r` pixels at the panel's centre in 10-bit codes `fg` on `bg`, whole pixels (a pixel is the disc's when its centre is inside), or the whole panel in `fg` when `r` is 0. Raw codes, past the present table: the panel's own response is what is measured.
fn raw_patch(width: usize, height: usize, fg: (u32, u32, u32), bg: (u32, u32, u32), r: usize) {
    let (f, b) = (pack10(fg.0, fg.1, fg.2), pack10(bg.0, bg.1, bg.2));
    let (cx, cy) = (width as i64, height as i64);
    let rr = (r * r * 4) as i64;
    for k in 0..PHASES {
        let dst = phase_slice(k, width * height);
        if r == 0 {
            dst.fill(f);
            continue;
        }
        dst.fill(b);
        // In half pixels: a pixel's centre (2x + 1, 2y + 1) against the panel's centre (w, h), within 2r.
        for y in 0..height {
            let dy = (2 * y as i64 + 1) - cy;
            if dy * dy > rr {
                continue;
            }
            for x in 0..width {
                let dx = (2 * x as i64 + 1) - cx;
                if dx * dx + dy * dy <= rr {
                    dst[y * width + x] = f;
                }
            }
        }
    }
}
fn raw_spans(width: usize, height: usize, spans: &[(usize, usize, usize)]) {
    let (white, black) = (pack10(1020, 1020, 1020), pack10(0, 0, 0));
    for k in 0..PHASES {
        let dst = phase_slice(k, width * height);
        dst.fill(black);
        for &(y, l, r) in spans {
            // WHY the bounds: the spans are the host's; one off the panel draws nothing rather than writing past the frame.
            if y < height && l <= r && r < width {
                dst[y * width + l..y * width + r + 1].fill(white);
            }
        }
    }
}
/// The cutout's row-by-row map (op 52 mode 3; owner, 2026-11-08: "right arrow until it disappears then go to the next line and repeat", the glass's pixels being on or off): black, one white pixel at (x, y), and dim red guides along its row and column from 8 to 64 pixels away, so the eye finds the place without a guide pixel near the hole's edge.
fn raw_dot(width: usize, height: usize, x0: usize, y0: usize) {
    let (white, red, black) = (pack10(1020, 1020, 1020), pack10(255, 0, 0), pack10(0, 0, 0));
    for k in 0..PHASES {
        let dst = phase_slice(k, width * height);
        for y in 0..height {
            for x in 0..width {
                let (dx, dy) = ((x as i64 - x0 as i64).abs(), (y as i64 - y0 as i64).abs());
                let guide = (dy == 0 && (8..=64).contains(&dx)) || (dx == 0 && (8..=64).contains(&dy));
                dst[y * width + x] = if dx == 0 && dy == 0 { white } else if guide { red } else { black };
            }
        }
    }
}
fn glass_radius() -> f32 {
    // A page's glass is the Glyph's (docs/GLYPH.md), its corner radius a fourteenth of its width as the page before this one had it (tools/web-deck chrome/layout.rs `GLASS_PART`); the page walks its body from the same figure (web/alumina/index.html).
    #[cfg(target_arch = "wasm32")]
    return ferros_sys::page_glass().0 as f32 * (1. / 14.);
    #[cfg(not(target_arch = "wasm32"))]
    if ferros_sys::akita() { GLASS_RADIUS_AKITA } else { GLASS_RADIUS }
}
/// Whether this is a development build.
const DEV: bool = option_env!("FERROS_PRODUCTION").is_none();
/// Whether it starts looking like one (the orange outside the edge and on the hairlines): a development build built with FERROS_RELEASE_LOOK set starts in the release look, for screen captures to show (owner, 2026-11-10: "so I don't get orange in my screencaps"), and keeps every development tool.
const DEV_LOOK: bool = DEV && option_env!("FERROS_RELEASE_LOOK").is_none();
/// The development look as it stands (owner, 2026-11-11: "a good spot for the release look, we can have it always be off and show orange, upon tap in UI it goes black and stays until a reboot"): on from `DEV_LOOK`, off for good by op 64 (the Developer page's "release look"), never on again until the display starts again; never stored. A release build has it off from the start and can never turn it on.
static LOOK: AtomicBool = AtomicBool::new(DEV_LOOK);
/// Whether the glass looks like a development build's now (`LOOK`); a constant false on release builds and on FERROS_RELEASE_LOOK builds, so their paths fold the orange away.
#[inline(always)]
fn dev_look() -> bool {
    DEV_LOOK && LOOK.load(Ordering::Relaxed)
}
/// Outside the screen's edge: black on release; on development builds an orange (full red over the root of two, green at half: VSF RGB codes, half the light of full orange at gamma 2), so a dev image is told at a glance and the mask is still a mask. The edge's hairline is drawn in it too (`glass_front`).
/// Two stops darker since 2026-11-09 (owner: "a bit bright and makes it hard to compose"): a quarter of the light, half the working value (gamma 2), red full over 2√2 and green a quarter.
/// The orange's working values (VSF RGB, gamma 2, white at Q14): red at full over 2√2, green a quarter.
const EDGE_ORANGE_V: [u16; 3] = [11585 >> 1, 8192 >> 1, 0];
/// The orange baked (bake.rs), bit 48 (no dither) with it: set with every bake (`bake_consts`), read per pixel of the glass's edge.
static EDGE_ORANGE: AtomicU64 = AtomicU64::new(1 << 48);
/// The mask's colour now: the orange in the development look, black (no dither) otherwise.
#[inline(always)]
fn edge_mask() -> u64 {
    if dev_look() { EDGE_ORANGE.load(Ordering::Relaxed) } else { 1 << 48 }
}
/// The bake's constants the publish reads per pixel, made once with the identity bake at start: the edge's orange.
fn bake_consts() {
    let v = EDGE_ORANGE_V.map(|c| c as f32 * (1. / 16384.));
    EDGE_ORANGE.store(1 << 48 | bake::now().px(v), Ordering::Relaxed);
}

/// The panel's channels (owner, 2026-11-11: "a channel picker in debug that enables/disables red/green/blue of the panel output so I can look at channels"): bit 0 red, 1 green, 2 blue, set = on; all on from the start and after every restart, never stored. Op 59 (the Developer page's three checkboxes) sets it; development builds only. An off channel is code 0 on every pixel the panel gets, in every phase: the console, the windows, the map, a flight, the hit map's view and the test patterns alike.
/// Where: in the present, each dithered code ANDed with its channel's byte mask before the pack (neon.rs `Chans`, `present_pack`), three instructions per 16 pixels; until the bake (2026-11-12) the ODT's matrix row was zeroed and the table rebuilt, which a baked canvas no longer passes through. The words written without the present (`pack10`: the hit map's view, the patterns; the dev dot; the 8 bpc path) take the mask as one AND a word.
static CHANNELS: AtomicU32 = AtomicU32::new(7);
/// The mask as a 10-bit word's (B[31:22] G[21:12] R[11:2] A[1:0]): each channel's ten bits where it is on, the alpha bits always.
#[inline(always)]
fn word_mask() -> u32 {
    let m = CHANNELS.load(Ordering::Relaxed);
    3 | (m & 1) * 0x3FF << 2 | (m >> 1 & 1) * 0x3FF << 12 | (m >> 2 & 1) * 0x3FF << 22
}
/// Each change of the look or the channels counted (ops 59, 60), so the render thread rebuilds the table and owes every phase the whole screen (`dev_step`).
static DEV_GEN: AtomicU64 = AtomicU64::new(0);

/// Op 59 `channels [what u8]` → [0][mask u8]: bits 0-2 of `what` the panel's red, green and blue on (set) or off; bit 7 set asks, changing nothing. Status 1 on a release build, which has every channel on always. The receive thread's, answered at once; the render thread is woken to apply it.
fn channels_op(what: u8) -> [u8; 2] {
    if !DEV {
        return [1, 7];
    }
    let was = CHANNELS.load(Ordering::Acquire);
    if what & 0x80 == 0 && what as u32 & 7 != was {
        CHANNELS.store(what as u32 & 7, Ordering::Release);
        DEV_GEN.fetch_add(1, Ordering::AcqRel);
        ring_bell();
    }
    [0, CHANNELS.load(Ordering::Acquire) as u8]
}

/// Op 60 `look [what u8: 0 ask, 1 release]` → [0][release u8]: the release look from now until the display starts again (no way back, and nothing stored: a reboot is the way back). Status 1 on a release build, which is in the release look always. The receive thread's, answered at once.
fn look_op(what: u8) -> [u8; 2] {
    if !DEV {
        return [1, 1];
    }
    if what == 1 && LOOK.swap(false, Ordering::AcqRel) {
        DEV_GEN.fetch_add(1, Ordering::AcqRel);
        ring_bell();
    }
    [0, !dev_look() as u8]
}

/// The glass's shape, planned once per screen size (owner, 2026-11-02: "maintain a global compressed mask since most will be opaque for the OS in general"): the screen's own edge, as Photon draws its window on Android glass (fluor paint/edge.rs `glass_corner_params`, Nick 2026-09-17: a superellipse corner inside the glass's circular arc, cutting one and a half glass insets deeper at the diagonal, exponent 6 or the first lower one whose corners fit, nine tenths of the fitted size; the top-left and bottom-right corners twice the top-right and bottom-left, the 2:1 asymmetry), and the camera hole's knockout.
/// Per row: the columns masked from the left and from the right (the edge's outside), then the row's antialiased pixels in the order they apply (column, shape, coverage Q16, hairline alpha Q16): the edge's, then the camera hole's knockout (every column of its range). `GLASS_ROWS` has height + 1 entries; a row's pixels run from its `first` to the next row's. Everything else on a row is glass, untouched: the publish path does no geometry at all, it copies runs and blends the listed pixels.
/// The edge comes from fluor's walk of the corners' crossings (`walk_window_edges`, the one walk Photon's chrome draws with: a four-corner mirror and a single-pixel alias per axis), at plan time only.
/// Until 2026-11-12 the plan held the app's circle too (the columns outside it on the chrome rows, and its antialiased pixels), and a kist's window was cut to it; a window fills the glass now, the controls in front of it (WINDOWS.md "Drawn under the controls").
struct GlassRow {
    first: u32,
    mask_l: u16,
    mask_r: u16,
    /// The camera hole's knockout on this row: columns hole_l..hole_r, every one of them listed (`SHAPE_HOLE`, the row's last pixels, in column order); empty (0, 0) on rows without it.
    hole_l: u16,
    hole_r: u16,
}
/// A listed pixel's shape: the edge (its base the mask colour, its hairline the edge's).
const SHAPE_EDGE: u16 = 1;
/// The camera hole's knockout (owner, 2026-11-08: "an anti-aliased orange knockout that is as small as possible without touching the dead px", on "the same front/first layer mask with the asymmetric squircle edges"): its base the mask colour, no hairline; listed after the edge's pixels, every column of the row's hole range, so `glass_front` finds one by its column less `hole_l`.
const SHAPE_HOLE: u16 = 2;
/// husky's knockout: on since its hole was measured on its glass (owner, 2026-11-08, tools/cutout-scan, as akita's was; `ferros_sys::CUTOUT_HOLE`).
const HOLE_HUSKY: bool = true;
/// Non-zero initialisers (see `ALLOC`): `plan_glass` sets them.
static mut GLASS_ROWS: usize = 1;
static mut GLASS_PX: usize = 1;
fn plan_glass(width: usize, height: usize) {
    use fluor::paint::edge::{compute_squircle_crossings, glass_corner_params, walk_window_edges};
    let (rs, rb, n) = glass_corner_params(glass_radius(), width as f32, height as f32);
    let (ss, cs) = compute_squircle_crossings(rs, n);
    let (sb, cb) = compute_squircle_crossings(rb, n);
    // The rows the edge's corners reach, at the top and at the bottom: the big cap and the inner pixel past it. Those rows are kept whole while the walk runs, in the sprite arena (empty at init, 64 MiB; the walk's writes land in any order and a pixel can be written more than once, so the rows are compacted afterwards, not as they come); the rows between get only the straight edges' pixels, which arrive one per row per edge.
    let band = sb + cb.len() + 2;
    let dense = band * width;
    assert!(2 * 2 * 2 * dense <= unsafe { ARENA_WORDS } * 8, "glass plan: the arena is smaller than two bands of clip and hairline");
    let clip = unsafe { core::slice::from_raw_parts_mut(ARENA as *mut u16, 2 * dense) };
    let hair = unsafe { core::slice::from_raw_parts_mut((ARENA as *mut u16).add(2 * dense), 2 * dense) };
    clip.fill(0xFFFF);
    hair.fill(0);
    let mut mid: alloc::vec::Vec<(u32, u16, u16, u16)> = alloc::vec::Vec::new();
    let at = |idx: usize| -> Result<usize, (u32, u16)> {
        let (y, x) = (idx / width, idx % width);
        if y < band {
            Ok(idx)
        } else if y >= height - band {
            Ok((band + y - (height - band)) * width + x)
        } else {
            Err((y as u32, x as u16))
        }
    };
    let mut on_clip = |idx: usize, cov: u32| match at(idx) {
        Ok(d) => clip[d] = cov as u16,
        Err((y, x)) => mid.push((y, x, cov as u16, 0)),
    };
    let mut mid_h: alloc::vec::Vec<(u32, u16, u16, u16)> = alloc::vec::Vec::new();
    let mut on_hair = |idx: usize, _side: fluor::paint::edge::EdgeSide, alpha: u32| match at(idx) {
        // A pixel the walk reports twice (where a corner's row walk and column walk meet) carries both hairline alphas composed one under the other, as the chrome composes them: a + b - ab, the product rounded up so full under full stays full.
        Ok(d) => {
            let u = hair[d] as u32;
            hair[d] = (u + alpha - ((u * alpha + 0xFFFF) >> 16)) as u16;
        }
        Err((y, x)) => mid_h.push((y, x, 0xFFFF, alpha as u16)),
    };
    walk_window_edges(width as u32, height as u32, sb, &cb, ss, &cs, &mut on_clip, &mut on_hair);
    mid.extend_from_slice(&mid_h);
    mid.sort_unstable_by_key(|e| (e.0, e.1));
    let mut rows: alloc::vec::Vec<GlassRow> = alloc::vec::Vec::with_capacity(height + 1);
    let mut px: alloc::vec::Vec<(u16, u16, u16, u16)> = alloc::vec::Vec::new();
    // The camera hole, where its knockout is on (`HOLE_HUSKY`).
    let hole = if ferros_sys::akita() || HOLE_HUSKY { Some(ferros_sys::cutout_hole()) } else { None };
    let mut mi = 0;
    for y in 0..height {
        let first = px.len() as u32;
        let (mut ml, mut mr) = (0usize, width);
        let d = if y < band { Some(y) } else if y >= height - band { Some(band + y - (height - band)) } else { None };
        if let Some(d) = d {
            let (c, h) = (&clip[d * width..(d + 1) * width], &hair[d * width..(d + 1) * width]);
            while ml < width && c[ml] == 0 {
                ml += 1;
            }
            while mr > ml && c[mr - 1] == 0 {
                mr -= 1;
            }
            for x in ml..mr {
                if c[x] != 0xFFFF || h[x] != 0 {
                    px.push((x as u16, SHAPE_EDGE, c[x], h[x]));
                }
            }
        } else {
            while mi < mid.len() && mid[mi].0 == y as u32 {
                let e = mid[mi];
                // The same pixel from both lists (never, today: the middle rows carry one pixel per edge): the last clip, the hairlines composed.
                let same = px.len() > first as usize && px[px.len() - 1].0 == e.1 && px[px.len() - 1].1 == SHAPE_EDGE;
                match px.last_mut() {
                    Some(l) if same => {
                        l.2 = e.2.min(l.2);
                        let (u, a) = (l.3 as u32, e.3 as u32);
                        l.3 = (u + a - ((u * a + 0xFFFF) >> 16)) as u16;
                    }
                    _ => px.push((e.1, SHAPE_EDGE, e.2, e.3)),
                }
                mi += 1;
            }
        }
        // The camera hole's knockout: every column whose pixel the disc touches at all, contiguous on a row (a disc's chord), each with the glass's coverage left by it. The disc's coverage of a pixel is R + 0.5 − d with d its centre's distance to the hole's centre, 1 half a pixel or more inside the radius, 0 half a pixel or more outside, the ramp between (by the definition of coverage, not a guard), so the radius measured on the glass (`ferros_sys::cutout_hole`, the smallest covering every dead pixel whole) puts the ramp on live pixels only.
        let (mut hl, mut hr) = (0usize, 0usize);
        if let Some((hx, hy, hrad)) = hole {
            let dy = y as f32 + 0.5 - hy;
            let reach = hrad + 0.5;
            if dy * dy < reach * reach {
                let half = libm::sqrtf(reach * reach - dy * dy);
                // The chord's columns, a column wider each side than the reach (the pixels there have coverage 0 and are dropped below): the hole lies inside the glass by the panel's facts, so these are on the row.
                let (x0, x1) = ((hx - half) as usize - 1, (hx + half) as usize + 2);
                let disc = |x: usize| -> u32 {
                    let dx = x as f32 + 0.5 - hx;
                    let cov = reach - libm::sqrtf(dx * dx + dy * dy);
                    let cov = if cov > 1.0 { 1.0 } else if cov < 0.0 { 0.0 } else { cov };
                    (cov * 65536.0) as u32
                };
                let l = (x0..x1).find(|&x| disc(x) > 0);
                if let Some(l) = l {
                    let r = (l..x1).rev().find(|&x| disc(x) > 0).unwrap() + 1;
                    // A listed pixel has the disc's coverage 1 or more in Q16 (found so), so the glass's 65536 − it fits the u16.
                    for x in l..r {
                        px.push((x as u16, SHAPE_HOLE, (65536 - disc(x)) as u16, 0));
                    }
                    (hl, hr) = (l, r);
                }
            }
        }
        rows.push(GlassRow { first, mask_l: ml as u16, mask_r: mr as u16, hole_l: hl as u16, hole_r: hr as u16 });
    }
    rows.push(GlassRow { first: px.len() as u32, mask_l: 0, mask_r: width as u16, hole_l: 0, hole_r: 0 });
    unsafe {
        GLASS_ROWS = rows.leak().as_ptr() as usize;
        GLASS_PX = px.leak().as_ptr() as usize;
    }
}

/// The circle an app lives in (ferros_sys::active_circle, shared with the apps that inscribe their pages in it): tangent to the bottom of the camera cutout and to the bottom of the screen, centred, so the corners outside it belong to the system (owner, 2026-11-02). Its centre and radius, in pixels. (Until 2026-11-02 it was tangent to the top of the screen, through the cutout.)
fn circle(width: usize, height: usize) -> (f32, f32, f32) {
    ferros_sys::active_circle(width, height)
}

/// How many rows at the top and at the bottom reach outside the circle: where the circle's chord is narrower than the screen, plus the hairline's own width and a row of slack.
fn chrome_rows(width: usize, height: usize) -> (usize, usize) {
    let (cx, cy, r) = circle(width, height);
    let half = libm::sqrtf(r * r - cx * cx);
    ((cy - half) as usize + 3, (height as f32 - (cy + half)) as usize + 3)
}

/// A plan weight as Q16 with 65536 whole (the plan keeps full as G#FFFF in its u16).
#[inline]
fn q16(v: u16) -> u64 {
    if v == 0xFFFF { 65536 } else { v as u64 }
}

/// A premultiplied working pixel's channels scaled by `q` (Q16, 65536 whole); the product fits u32 (65535 × 65536 < 2³²).
#[inline]
fn scale_q16(p: u64, q: u64) -> u64 {
    let ch = |sh: u32| ((p >> sh & 0xFFFF) * q >> 16) << sh;
    ch(0) | ch(16) | ch(32)
}

/// fluor's under on premultiplied working values: the composite so far `acc` with transparency `t` (Q14) gains the layer's channels by what is still transparent, and the transparency is the product with the layer's own `lt`. The layers sum to at most one whole, so no channel passes its field.
#[inline]
fn under_pm(acc: u64, t: u64, layer: u64, lt: u64) -> (u64, u64) {
    let ch = |sh: u32| ((acc >> sh & 0xFFFF) + ((layer >> sh & 0xFFFF) * t >> 14)) << sh;
    (ch(0) | ch(16) | ch(32), t * lt >> 14)
}

/// The columns of a row the glass's edge touches: everything left of `el` and from `er` on (its masked columns and its listed edge pixels; the hole's knockout, listed after them, is the row's own range, `hole_in`).
fn edge_cols(g: &GlassRow, edge_px: &[(u16, u16, u16, u16)], width: usize) -> (usize, usize) {
    let (mut el, mut er) = (g.mask_l as usize, g.mask_r as usize);
    for e in &edge_px[..edge_px.len() - (g.hole_r - g.hole_l) as usize] {
        let x = e.0 as usize;
        if x < width / 2 { el = el.max(x + 1) } else { er = er.min(x) }
    }
    (el, er)
}

/// What the glass shows at column `x` of a row (`g`, its listed edge pixels `edge_px`), front to back, each layer under the ones before (`under_pm`): the glass's edge and the camera hole's knockout first, then the console's decoded pixel `c` (`CLEAR` where it has none), then the scene `p` (working values, opaque) last. Outside the masked columns the mask is opaque, so nothing behind it is read. On a listed edge pixel the mask is in front by its coverage's complement, and the edge's hairline under it in the mask's own colour (as Photon's release build on Android draws its hairline black, so the glass's corner is black to the curve). On development builds too, since the mask itself turned orange: a full-light orange hairline there stood a stop brighter than the mask beside it, a bright jagged stroke along the curve (owner, 2026-11-07). The hole's knockout (`edge_px`'s last `hole_r − hole_l` pixels, one a column from `hole_l`) is the mask by its coverage the same way, with no hairline; where it covers the pixel whole it is the mask as outside the edge, undithered.
#[inline]
fn glass_front(x: usize, g: &GlassRow, edge_px: &[(u16, u16, u16, u16)], c: u64, p: u64) -> u64 {
    let mask = edge_mask();
    if x < g.mask_l as usize || x >= g.mask_r as usize {
        return mask;
    }
    let (hl, hr) = (g.hole_l as usize, g.hole_r as usize);
    let (edge_px, hole_px) = edge_px.split_at(edge_px.len() - (hr - hl));
    // WHY the range test: it selects the knockout's columns (not a guard); inside them `x - hl` indexes the hole's pixels, one a column by `plan_glass`'s construction, and no edge pixel shares a column with them.
    let edge = if x >= hl && x < hr {
        let e = &hole_px[x - hl];
        if e.2 == 0 {
            return mask;
        }
        Some(e)
    } else {
        edge_px.iter().find(|e| e.0 as usize == x)
    };
    // Nothing in front here: the pixel as it came, its flag bits (no dither) kept.
    if edge.is_none() && c >> 63 != 0 {
        return p;
    }
    let (mut acc, mut t) = (0u64, 16384u64);
    if let Some(&(_, _, cov, h)) = edge {
        acc = scale_q16(mask, 65536 - q16(cov));
        t = q16(cov) >> 2;
        (acc, t) = under_pm(acc, t, scale_q16(mask, q16(h)), 16384 - (q16(h) >> 2));
    }
    if c >> 63 == 0 {
        (acc, t) = under_pm(acc, t, c & ((1 << 48) - 1), trans(c));
    }
    under_pm(acc, t, p & ((1 << 48) - 1), 0).0
}
/// The windows into phase `k` over `r` (screen coordinates): each row composed frontmost first (a pixel comes from the first window that covers it; nothing behind the windows but black), to the glass's edge (since 2026-11-12, "Drawn under the controls": no longer cut to the app's circle), the bars in front of it; each window's pixels baked first unless its surface already is (`layer_row`), so the compose is in the panel's codes; then each pixel presented, the dither and the pack (neon.rs `present_app16`), bit 48 set = no dither for that pixel.
/// `hits`: what this call writes into the hit map with the rows it composes (hit.rs `Write`: the rows whole, one window's own ids, or nothing for a capture), once for all the phases published together; in development the map's phase shows the map instead of the image.
fn publish_app(r: draw::Rect, tabs: &neon::Odt, k: usize, width: usize, height: usize, hits: hit::Write) -> bool {
    publish_app_mask(r, tabs, 1 << k, width, height, hits)
}

/// `publish_app` into every phase `mask` names at once (2026-11-11, owner on the Pro: "no reason we can't hit 120fps with a sliding console row"): each row composed once, and only the dither and the pack done per phase (the codes are the composed pixels, bake.rs). The bars' changes go into all four phases, and until then each phase composed the windows, the glass and the bars, and coded every pixel, again.
/// False when the GPU did not compose the frame (owner, 2026-12-22: "GPU off, no UI"): nothing is composed on the CPU for the glass, the phases keep what they hold, and the caller keeps the frame owed, as a deck frame the GPU did not take is (`publish10x4`); `gpu::compose` kept the cause (`gpu::app_untaken`).
/// The cores' rows below are left for a capture the GPU's frame alone did not take (op 30) and for the development check (op 86's 4), until those go.
fn publish_app_mask(r: draw::Rect, tabs: &neon::Odt, mask: u32, width: usize, height: usize, hits: hit::Write) -> bool {
    let r = r.clip(width, height);
    if r.is_empty() || RAW_HOLD.load(Ordering::Acquire) == 1 {
        return true;
    }
    // The GPU's compose (GPU-COMPOSE.md step 2, `gpu::compose`). A check asked (op 86's 4) takes this one on NEON and then again on the GPU.
    let check = gpu::check_take(mask);
    if check.is_none() && gpu::compose(r, mask, width, height, hits) {
        fps_dot(mask, width, height);
        return true;
    }
    if check.is_none() && unsafe { CAPTURE } == 0 {
        return false;
    }
    let t_neon = now();
    // The rows by stripes across the publish workers and this thread, as `publish10x4` splits the deck's (2026-11-11: an app's whole-screen frame, Mahere's map from the GPU every frame, took 28 ms of one thread a show on the Pro). Each row is its own: its composition, its codes (`codes_row`, a scratch a thread), its hit map row and its phases' words. A capture (op 30) stays on this thread.
    let workers = PUB_UP.load(Ordering::Acquire) as usize;
    if r.y1 - r.y0 < PUB_SPLIT_ROWS || workers == 0 || unsafe { CAPTURE } != 0 {
        publish_app_rows(r, tabs, mask, width, height, hits);
    } else {
        let n = ((r.y1 - r.y0 + PUB_STRIPE - 1) / PUB_STRIPE) as usize;
        let job = PUB_JOB.load(Ordering::Acquire) + 1;
        unsafe {
            PUB_TABS = *tabs;
            PUB_KIND = 4;
            PUB_APP_HITS = hits;
            PUB_PARAMS = (0, width, height, mask, r, n);
        }
        PUB_FINISHED.store((job & 0xFFFF_FFFF) << 32, Ordering::Release);
        PUB_CLAIM.store((job & 0xFFFF_FFFF) << 32, Ordering::Release);
        PUB_JOB.store(job, Ordering::Release);
        ferros_sys::wake(&PUB_JOB, PUB_WORKERS as u64);
        pub_take(job);
        let t_tail = now();
        // Every stripe taken, finished: no deadline, as `publish10x4` (a stripe in a worker's hands is being written).
        loop {
            let f = PUB_FINISHED.load(Ordering::Acquire);
            if (f & 0xFFFF_FFFF) as usize >= n {
                break;
            }
            ferros_sys::wait(&PUB_FINISHED, f, now() + freq() / 1000);
        }
        APP_TAIL.fetch_add(now() - t_tail, Ordering::Relaxed);
        unsafe { PUB_KIND = 0 };
    }
    // The rows written here of each phase said as written (ferros_sys::gpu `wrote`, nothing on a device): a page's GPU shows its own copy of the phases, which no job of its wrote for this frame.
    #[cfg(target_arch = "wasm32")]
    for k in (0..PHASES).filter(|&k| mask >> k & 1 != 0) {
        ferros_sys::gpu::wrote(unsafe { (PHASE_BASE[k] + r.y0 as usize * width * 4) as *const u8 }, (r.y1 - r.y0) as usize * width * 4);
    }
    // NEON's cost while the GPU compose is on (gpu.rs `cost_add`), for the stats line.
    if check.is_none() {
        gpu::neon_took(r, mask, crate::us_since(t_neon));
    }
    if unsafe { CAPTURE } != 0 {
        return true;
    }
    if let Some(k) = check {
        gpu::check_say(k, width, height);
    }
    fps_dot(mask, width, height);
    true
}

/// The apps' shows since the last stats line: how many, their publishes' µs, their waits for the armed frame's start.
static mut SHOW_US: [u64; 3] = [0; 3];

/// The frame counter (op 72; owner, 2026-11-13: "can we get a fps counter?"), a development measure off at every start: while on, the console's USB circle shows the frames a second of what is in front and the time it takes to make one (`frame_lines`), worked out on the once-a-second stats tick and nowhere else.
/// The word the tick leaves for the console's worker: bit 63 on; bit 62 measured (a tick has run since it went on); bit 61 the deck's (no app in front: the map's camera frames and the display's scene time for each); bit 60 a time per frame known; bits 32-59 frames a second in thousandths; bits 0-31 the time per frame in µs, mean.
/// The console's key mixes it in, so the circle is drawn again only when what it says changed: at most once a second, and never while nothing moves.
static FRAME_WORD: AtomicU64 = AtomicU64::new(0);
const FW_ON: u64 = 1 << 63;
const FW_MEASURED: u64 = 1 << 62;
const FW_DECK: u64 = 1 << 61;
const FW_TIMED: u64 = 1 << 60;

/// Each surface's shows since the last tick (op 22, published): how many, the host's own time for the frames that said it (op 22's 40-byte form) summed in µs, and how many said it.
/// The render thread's alone: op 22 and the tick both run there.
static mut WIN_SHOWS: [(u64, u64, u64); SURFACES] = [(0, 0, 0); SURFACES];

/// Op 72 `frames [what u8: 0 off, 1 on, 2 toggle, 3 ask]` → [0][on u8]: the frame counter (`FRAME_WORD`).
/// Turned on, the circle says "fps" alone until the next tick has measured a second; turned off, the USB circle is USB's again at the worker's next look.
fn frames_op(what: u8) -> [u8; 2] {
    let was = FRAME_WORD.load(Ordering::Acquire) & FW_ON != 0;
    let on = match what {
        0 => false,
        1 => true,
        2 => !was,
        _ => was,
    };
    if on != was {
        FRAME_WORD.store(if on { FW_ON } else { 0 }, Ordering::Release);
        ring_bell();
    }
    [0, on as u8]
}

/// What the app publish the workers are running writes into the hit map (`publish_app_mask`'s `hits`).
static mut PUB_APP_HITS: hit::Write = hit::Write::Nothing;

/// `publish_app_mask`'s rows `r` (one stripe of them, or all), into the phases `mask` names.
fn publish_app_rows(r: draw::Rect, _tabs: &neon::Odt, mask: u32, width: usize, height: usize, hits: hit::Write) {
    // The development view's phase is painted whole from the hit map as it comes round (`hit::on_layer`), never here: the phases written are the others.
    let write = if hit::view() && unsafe { CAPTURE } == 0 { mask & !(1 << hit::PHASE) } else { mask };
    let cm = neon::Chans::new(CHANNELS.load(Ordering::Relaxed));
    let mut row = [3u32; 1344];
    let mut px = [0u64; 1344];
    let (xa, xb) = (r.x0 as usize, r.x1 as usize);
    let mut parts = [0u64; 4];
    let t_in = now();
    let c_in = ferros_sys::pmu::cycles();
    let mut codes_cyc = 0u64;
    // A capture (op 30) takes the whole composed row from `px`; otherwise an opaque front window over the whole row is read in place (`direct`).
    let can_direct = unsafe { CAPTURE } == 0;
    // The present's sets for this publish (present.rs), and the row in the panel's codes, made once a row for every phase (this thread's composed blocks, `codes_row`, which only the deck's publish uses otherwise: 2048 pixels, past any row).
    let pr = present::now();
    let prow = unsafe { core::slice::from_raw_parts_mut(codes_row().as_mut_ptr() as *mut u64, CODES_BLOCKS * 16) };
    for y in r.y0 as usize..r.y1 as usize {
        hits.put(y, xa, xb, width, height);
        if write == 0 {
            continue;
        }
        // Columns (from xa) shown from an absolute window (ferros_sys `window::ABSOLUTE`), bit x of word x / 64: the spans whose frontmost window says so, less every column the glass, the bars or the hole stand in front of (those are the room's).
        let mut absb = [0u64; ABS_WORDS];
        let mut any_abs = false;
        // And the columns shown from a window of the panel's own codes (ferros_sys `window::PANEL`): passed thru the present untouched.
        let mut rawb = [0u64; ABS_WORDS];
        let mut any_raw = false;
        let t0 = now();
        // The front window's row when it is opaque, in working values and covers the whole of xa..xb: its pixels go to the codes from the surface itself, and only the 16-pixel blocks something composes over (the glass, the chrome, the bars, the hole) are copied into `px` (2026-11-12: the copy of every pixel was 1.6 cycles a pixel of a whole-screen app's publish on the X3, for the few dozen a row the glass touches).
        let mut direct: Option<&[u64]> = None;
        // The row's spans (`layout_build`): each one's chain, frontmost first, into the row.
        let bands = unsafe { core::slice::from_raw_parts(&raw const BANDS as *const Band, NBANDS) };
        let order = unsafe { core::slice::from_raw_parts(&raw const ORDER as *const (u8, u8, u8), SURFACES) };
        let Some(band) = bands.iter().find(|b| (y as u16) >= b.y0 && (y as u16) < b.y1) else {
            // Every row is in a band by construction (fluor::layout covers 0..height); a row outside them all is a bug, said whole before the panic (2026-11-08 on akita, at start).
            let mut s = alloc::format!("display: no band for row {y} (phases G#{mask:X}, rect {},{} to {},{}); {} bands:", r.x0, r.y0, r.x1, r.y1, bands.len());
            for b in bands { s += &alloc::format!(" {}..{}", b.y0, b.y1); }
            s += "; windows:";
            for w in unsafe { (*(&raw const WINS)).iter() }.flatten() { s += &alloc::format!(" ({},{} to {},{})", w.rect.x0, w.rect.y0, w.rect.x1, w.rect.y1); }
            ferros_sys::console(unsafe { PANIC_GRANTS }, s.as_bytes());
            panic!("no band for row {y}");
        };
        let mut cuts = [0usize; 2 * SURFACES + 2];
        for sp in band.spans() {
            let (a, b) = ((sp.x0 as usize).max(xa), (sp.x1 as usize).min(xb));
            if a >= b {
                continue;
            }
            let chain = sp.chain();
            if chain.is_empty() {
                // Nothing here: black.
                px[a..b].fill(0);
                continue;
            }
            // The span in runs, cut where a window's ring starts or ends on this row (`ring_cuts`): in each run every window's row comes from one source row (`src_row`).
            // One run, the span, without a ring.
            let nc = ring_cuts(chain, order, y, a, b, &mut cuts);
            if order[chain[0] as usize].2 & ABSOLUTE != 0 {
                abs_bits(&mut absb, a - xa, b - xa, true);
                any_abs = true;
            }
            if order[chain[0] as usize].2 & PANEL != 0 {
                abs_bits(&mut rawb, a - xa, b - xa, true);
                any_raw = true;
            }
            for c in 0..nc - 1 {
                let (a, b) = (cuts[c], cuts[c + 1]);
                let layer = |i: u8| order[i as usize];
                let plain = chain.iter().all(|&i| layer(i).1 == BAKED && layer(i).2 & MODE_MASK == 0);
                // Working windows in Normal (format 0: the attest screen, the keyboard): opaque or see-through by the bit alone, as baked ones, so the same select once their rows are baked.
                let select = chain.iter().all(|&i| layer(i).1 != G2T16 && layer(i).2 & MODE_MASK == 0);
                let (k0, f0, m0) = layer(chain[0]);
                let sy = src_row(k0 as usize, y, a);
                let front = &window_pixels(k0 as usize, width, height)[sy * width..(sy + 1) * width];
                if m0 & OPAQUE != 0 && f0 == BAKED && can_direct && a == xa && b == xb {
                    direct = Some(front);
                } else if m0 & OPAQUE != 0 && f0 == BAKED {
                    px[a..b].copy_from_slice(&front[a..b]);
                } else if m0 & OPAQUE != 0 {
                    // An opaque window not yet baked (a format 0 or 1 surface): baked here, every frame, what the old present did for every pixel.
                    layer_row(k0 as usize, f0, y, a, b, width, height, &mut px);
                } else if plain {
                    // Baked windows in Normal: see-through is the bit alone, so the fold is a select. Branchless: an uncovered pixel takes this window's, a covered one keeps its own; black where every window is see-through.
                    px[a..b].copy_from_slice(&front[a..b]);
                    for &i in &chain[1..] {
                        let si = src_row(layer(i).0 as usize, y, a);
                        let src = &window_pixels(layer(i).0 as usize, width, height)[si * width..(si + 1) * width];
                        for x in a..b {
                            let p = px[x];
                            let m = (p >> 63).wrapping_neg();
                            px[x] = (p & !m) | (src[x] & m);
                        }
                    }
                    // The select is exact for opaque and see-through pixels; a partly covered one (`PARTIAL`) is composed whole after (`partial_run`), its 16-pixel block marked in the pass that clears the see-through ones (`clear_mark`).
                    let blocks = clear_mark(&mut px[a..b]);
                    if chain.len() > 1 && blocks != 0 {
                        partial_run(&mut px, blocks, chain, order, y, a, b, width, height);
                    }
                } else if select {
                    // The same select over the chain's rows baked first (`layer_row`).
                    let rows = layer_rows();
                    for (n, &i) in chain.iter().enumerate() {
                        let (k, f, _) = layer(i);
                        layer_row(k as usize, f, y, a, b, width, height, &mut rows[n]);
                    }
                    px[a..b].copy_from_slice(&rows[0][a..b]);
                    for row in &rows[1..chain.len()] {
                        for x in a..b {
                            let p = px[x];
                            let m = (p >> 63).wrapping_neg();
                            px[x] = (p & !m) | (row[x] & m);
                        }
                    }
                    // As the plain path: a partly covered pixel (the keyboard's antialiased edge over a window) composed whole after the select.
                    let blocks = clear_mark(&mut px[a..b]);
                    if chain.len() > 1 && blocks != 0 {
                        partial_run(&mut px, blocks, chain, order, y, a, b, width, height);
                    }
                } else {
                    // Each layer's row baked first (`layer_row`: as it is when its surface is baked), then folded front to back pixel by pixel.
                    let rows = layer_rows();
                    for (n, &i) in chain.iter().enumerate() {
                        let (k, f, _) = layer(i);
                        layer_row(k as usize, f, y, a, b, width, height, &mut rows[n]);
                    }
                    for x in a..b {
                        let mut acc = rows[0][x];
                        let mut t = trans(acc);
                        let mut mode = m0;
                        for (n, &i) in chain.iter().enumerate().skip(1) {
                            if t == 0 {
                                break;
                            }
                            (acc, t) = fold(acc, t, rows[n][x], mode);
                            mode = layer(i).2;
                        }
                        // What is still transparent at the end is over black: the premultiplied channels are the light, the transparency is spent.
                        px[x] = acc & !(0x7FFF << 49);
                    }
                }
            }
        }
        let t1 = now();
        parts[0] += t1 - t0;
        // The 16-pixel blocks (from xa) the glass composes over, bit j block j: with a `direct` row they come from `px`, the rest from the surface.
        let mut touched = 0u128;
        // The glass's shape, from the plan (`plan_glass`), front to back over the windows: the glass's edge and the camera hole's knockout, the bars (the console and the helm), and that pixel last (`glass_front`), on the columns any of them touches. Nothing cuts the windows to the app's circle (owner, 2026-11-12, "Should we draw under the controls?", then "Agreed. Build it!"): a window reaches the glass's edge, and the console's circles and the helm's wedges float in front of its corners, the circle its safe area (`safe_follow`, WINDOWS.md "Drawn under the controls"). Until then everything outside the circle was black under the bars, and the circle's coverage was taken on its edge.
        {
            let rows = unsafe { core::slice::from_raw_parts(GLASS_ROWS as *const GlassRow, height + 1) };
            let g = &rows[y];
            let (first, next) = (g.first as usize, rows[y + 1].first as usize);
            let (ml, mr) = (g.mask_l as usize, g.mask_r as usize);
            let ((bl, br), bw) = bar_line(y, width, height);
            if ml > 0 || mr < width || first != next || bl < br {
                let plan = unsafe { core::slice::from_raw_parts(GLASS_PX as *const (u16, u16, u16, u16), next) };
                let edge_px = &plan[first..next];
                let (el, er) = edge_cols(g, edge_px, width);
                let (hl, hr) = (g.hole_l as usize, g.hole_r as usize);
                if let Some(front) = direct {
                    let mut mark = |a: usize, b: usize| {
                        if a < b {
                            for j in (a - xa) >> 4..=(b - 1 - xa) >> 4 {
                                touched |= 1 << j;
                            }
                        }
                    };
                    for (a, b) in glass_cols(xa, xb, [(0, el), (er, width), (bl, br), (hl, hr)]) {
                        mark(a, b);
                    }
                    let mut t = touched;
                    while t != 0 {
                        let a = xa + ((t.trailing_zeros() as usize) << 4);
                        let b = (a + 16).min(xb);
                        px[a..b].copy_from_slice(&front[a..b]);
                        t &= t - 1;
                    }
                }
                // Only the columns something is in front of: left of the edge's columns, right of them, the bars, the hole (`glass_cols`); every other pixel of the row is the scene as it came. Each pixel was tested against all four until 2026-11-12, 4 cycles a pixel of a whole-screen app's publish on the X3 for a few dozen pixels a row.
                for (a, b) in glass_cols(xa, xb, [(0, el), (er, width), (bl, br), (hl, hr)]) {
                    if any_abs {
                        abs_bits(&mut absb, a - xa, b - xa, false);
                    }
                    if any_raw {
                        abs_bits(&mut rawb, a - xa, b - xa, false);
                    }
                    for x in a..b {
                        let c = if x >= bl && x < br { bw[x] } else { CLEAR };
                        // Between the edge's columns and off the hole, no edge pixel: the bars in front of the pixel, it under them, without the walk (`bars_front`).
                        px[x] = if x >= el && x < er && !(x >= hl && x < hr) { bars_front(c, px[x]) } else { glass_front(x, g, edge_px, c, px[x]) };
                    }
                }
            }
        }
        // A screencap (op 30): the finished row, baked, into the capture surface instead of thru the dither (op 30 unbakes the surface once it is whole).
        if unsafe { CAPTURE } != 0 {
            let cap = unsafe { core::slice::from_raw_parts_mut(CAPTURE as *mut u64, width * height) };
            cap[y * width + xa..y * width + xb].copy_from_slice(&px[xa..xb]);
            continue;
        }
        let t2 = now();
        parts[1] += t2 - t1;
        let c2 = ferros_sys::pmu::cycles();
        // The row's last block's tail (under 16), padded once for every phase.
        let tail = (xb - xa) & 15;
        // Block j from the surface itself when the row is `direct` and the glass left it alone, else from `px`.
        let (src, keep) = match direct {
            Some(f) => (f.as_ptr(), !touched),
            None => (px.as_ptr(), 0),
        };
        let at = |x: usize, j: usize| unsafe { if keep >> j & 1 == 1 { src.add(x) } else { px.as_ptr().add(x) } };
        let mut pin = [0u64; 16];
        if tail != 0 {
            let j = (xb - xa) >> 4;
            pin[..tail].copy_from_slice(unsafe { core::slice::from_raw_parts(at(xb - tail, j), tail) });
        }
        // The row into the panel's codes once (present.rs `panel16`: the roll-off, the matrix, the power law; an absolute window's columns by their own set), for every phase it goes into.
        let bits = |w: &[u64; ABS_WORDS], x: usize| -> u32 { (w[x >> 6] >> (x & 63)) as u32 & 0xFFFF };
        // A panel window's pixels (`PANEL`) as they came, over what the present made of them.
        let raw = |src: *const u64, dst: *mut u64, rb: u32| unsafe {
            for i in 0..16 {
                if rb >> i & 1 != 0 {
                    *dst.add(i) = *src.add(i);
                }
            }
        };
        unsafe {
            let (mut x, mut j) = (xa, 0usize);
            while x + 16 <= xb {
                present::panel16(&pr, at(x, j), prow.as_mut_ptr().add(x - xa), bits(&absb, x - xa));
                if any_raw {
                    raw(at(x, j), prow.as_mut_ptr().add(x - xa), bits(&rawb, x - xa));
                }
                x += 16;
                j += 1;
            }
            if tail != 0 {
                let came = pin;
                present::panel16(&pr, pin.as_ptr(), pin.as_mut_ptr(), bits(&absb, x - xa));
                if any_raw {
                    raw(came.as_ptr(), pin.as_mut_ptr(), bits(&rawb, x - xa));
                }
            }
        }
        let t3 = now();
        parts[2] += t3 - t2;
        // Each phase: the row's panel codes dithered with its thresholds and packed (neon.rs `present_app16`), and its words out.
        for k in 0..PHASES {
            if write >> k & 1 == 0 {
                continue;
            }
            let dst = phase_slice(k, width * height);
            let (t0, t1) = neon::row_thresholds_at(y, k, xa);
            unsafe {
                let mut x = xa;
                while x + 16 <= xb {
                    neon::present_app16(prow.as_ptr().add(x - xa), row.as_mut_ptr().add(x), t0, t1, cm);
                    x += 16;
                }
                if tail != 0 {
                    let mut pout = [0u32; 16];
                    neon::present_app16(pin.as_ptr(), pout.as_mut_ptr(), t0, t1, cm);
                    row[x..xb].copy_from_slice(&pout[..tail]);
                }
            }
            dst[y * width + xa..y * width + xb].copy_from_slice(&row[xa..xb]);
        }
        codes_cyc += ferros_sys::pmu::cycles() - c2;
        parts[3] += now() - t3;
    }
    let slot = draw::thread_slot();
    for (a, p) in APP_PARTS.iter().zip(parts) {
        a.fetch_add(p, Ordering::Relaxed);
    }
    APP_SLOT[slot].fetch_add(now() - t_in, Ordering::Relaxed);
    if slot == PUB_WORKERS {
        APP_CYC.fetch_add(ferros_sys::pmu::cycles() - c_in, Ordering::Relaxed);
        APP_CODES_CYC.fetch_add(codes_cyc, Ordering::Relaxed);
        APP_CODES_T.fetch_add(parts[2], Ordering::Relaxed);
    }
    APP_ROWS[slot].fetch_add((r.y1 - r.y0) as u64, Ordering::Relaxed);
}

/// Words of a row's absolute-window bits (`publish_app_rows`): a bit a column, past the widest glass's 1344.
const ABS_WORDS: usize = 1 << 5;

/// Bits `a..b` of a row's absolute-window bits set (`on`) or cleared, a word at a time.
fn abs_bits(w: &mut [u64; ABS_WORDS], a: usize, b: usize, on: bool) {
    let mut x = a;
    while x < b {
        // The run to this word's end or to b, whichever is first: the loop's step, not a guard.
        let n = (64 - (x & 63)).min(b - x);
        // WHY the test: a whole word is n = 64, and 1 << 64 is past the shift's width (it would panic in a debug build and wrap to 1 in release, an empty mask).
        let m = if n == 64 { u64::MAX } else { ((1u64 << n) - 1) << (x & 63) };
        w[x >> 6] = if on { w[x >> 6] | m } else { w[x >> 6] & !m };
        x += n;
    }
}

/// The column ranges of `xa..xb` inside any of `r` (half-open; an empty one, start at or past its end, adds nothing), in order and merged so no column comes twice: what a row's glass, bars and hole cover.
fn glass_cols(xa: usize, xb: usize, r: [(usize, usize); 4]) -> impl Iterator<Item = (usize, usize)> {
    let mut v = r.map(|(a, b)| (a.max(xa), b.min(xb)));
    v.sort_unstable_by_key(|e| e.0);
    let mut out = [(0usize, 0usize); 4];
    let mut n = 0;
    for (a, b) in v {
        if a >= b {
            continue;
        }
        if n > 0 && a <= out[n - 1].1 {
            out[n - 1].1 = out[n - 1].1.max(b);
        } else {
            out[n] = (a, b);
            n += 1;
        }
    }
    out.into_iter().take(n)
}

/// The app publish's parts over the publishing threads, counter ticks (measure, 2026-11-11): the composition of the windows, the glass and the bars, the codes, the dither and the store.
static APP_PARTS: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];
/// Each publishing thread's (the workers, then the render thread) time in app rows and how many rows.
static APP_SLOT: [AtomicU64; PUB_WORKERS + 1] = [const { AtomicU64::new(0) }; PUB_WORKERS + 1];
static APP_ROWS: [AtomicU64; PUB_WORKERS + 1] = [const { AtomicU64::new(0) }; PUB_WORKERS + 1];
/// The render thread's cycles in app rows (it is pinned to the X3, so its cycle counter is its own).
static APP_CYC: AtomicU64 = AtomicU64::new(0);
/// The render thread's codes alone: cycles and ticks (their ratio is the X3's clock while it computes).
static APP_CODES_CYC: AtomicU64 = AtomicU64::new(0);
static APP_CODES_T: AtomicU64 = AtomicU64::new(0);
/// The render thread's wait for the workers' last stripes after its own run out, ticks.
static APP_TAIL: AtomicU64 = AtomicU64::new(0);

/// The shows counted for `show_parts`' line, and their publish and wait, ticks.
static mut PARTS_N: [u64; 3] = [0; 3];

/// Every 512 shows (counted, never timed) a line of where their publish went, mean us a show: the parts summed over the threads (composition, glass and bars, codes, dither and store), each thread's rows and time (the workers, then the render thread), the render thread's wait for the last stripes, the publish and the wait for the armed frame.
fn show_parts(log: &mut Log, t_pub: u64, t_wait: u64) {
    let n = unsafe {
        PARTS_N[0] += 1;
        PARTS_N[1] += t_wait - t_pub;
        PARTS_N[2] += now() - t_wait;
        PARTS_N[0]
    };
    if n < 1 << 9 {
        return;
    }
    let us = |t: u64| t * 1_000_000 / freq() / n;
    log.s(b"display: shows parts us: compose ");
    for (k, name) in [b"".as_slice(), b" glass ", b" codes ", b" store "].iter().enumerate() {
        log.s(name);
        log.dec(us(APP_PARTS[k].swap(0, Ordering::Relaxed)));
    }
    // The partly covered pixels composed whole (`partial_run`, inside the compose above): how many a show and their time, ns a show summed over the threads.
    log.s(b"; partial px ");
    log.dec(APP_PARTIAL[0].swap(0, Ordering::Relaxed) / n);
    log.s(b" ns ");
    log.dec(APP_PARTIAL[1].swap(0, Ordering::Relaxed) * 1_000_000_000 / freq() / n);
    log.s(b"; threads");
    for k in 0..=PUB_WORKERS {
        log.s(b" ");
        log.dec(APP_ROWS[k].swap(0, Ordering::Relaxed) / n);
        log.s(b"r ");
        log.dec(us(APP_SLOT[k].swap(0, Ordering::Relaxed)));
    }
    log.s(b"; X3 kcyc ");
    log.dec(APP_CYC.swap(0, Ordering::Relaxed) / n / 1000);
    log.s(b" (codes kcyc ");
    log.dec(APP_CODES_CYC.swap(0, Ordering::Relaxed) / n / 1000);
    log.s(b" in us ");
    log.dec(us(APP_CODES_T.swap(0, Ordering::Relaxed)));
    log.s(b")");
    // The X3's clock right now, under the load: a dependent chain of 2^16 adds (one a cycle), its cycles and its time (2026-11-12: the firmware held the X3 at 364 MHz for seconds at a time with the SoC near 95 C, the kernel's throttle not engaged).
    {
        let (c0, t0) = (ferros_sys::pmu::cycles(), now());
        let mut v = 0u64;
        for _ in 0..1 << 14 {
            #[cfg(target_arch = "aarch64")]
            unsafe {
                core::arch::asm!("add {v}, {v}, #1", "add {v}, {v}, #1", "add {v}, {v}, #1", "add {v}, {v}, #1", v = inout(reg) v, options(nomem, nostack))
            };
            // The WebAssembly build's twin: the four adds as one the compiler may not fold away.
            #[cfg(target_arch = "wasm32")]
            {
                v = core::hint::black_box(v + 4);
            }
        }
        let (c1, t1) = (ferros_sys::pmu::cycles(), now());
        log.s(b"; chain MHz by cycles ");
        log.dec((c1 - c0) * freq() / (t1 - t0) / 1_000_000);
        log.s(b" by count ");
        log.dec(v * freq() / (t1 - t0) / 1_000_000);
    }
    log.s(b"; tail ");
    log.dec(us(APP_TAIL.swap(0, Ordering::Relaxed)));
    log.s(b"; publish ");
    log.dec(us(unsafe { PARTS_N[1] }));
    log.s(b" wait ");
    log.dec(us(unsafe { PARTS_N[2] }));
    log.s(b"\n");
    log.flush();
    unsafe { PARTS_N = [0; 3] };
}

/// Where op 30 has the finished frame written instead of a phase (a free surface's pixels), 0 when not capturing.
static mut CAPTURE: usize = 0;

/// A screenshot asked (op 84, the map's two-finger slide on the helm): taken at the next pass's top (`offer_keep`).
static SHOT_WANT: AtomicBool = AtomicBool::new(false);
/// The offer (WINDOWS.md "Screenshot"; the clipboard's model, a capability handoff the input path brokers, Claude memories/clipboard_capability_handoff.md): the one item held for the next paste, a screenshot today, in the frame op 30 makes (working values, a u64 a pixel, white at Q14, the screen's width × height, rows top first).
/// Its frames are the arc's, grown for it at the first screenshot (`ferros_sys::arc::grow`), never before, and used again by every later one: one screen's worth (30.7 MiB on the Pro, 19.8 on the 8a) from the first screenshot on, none until then. RAM only: nothing of it is ever written to the vault (owner, 2026-11-07: "no 'save to file' stuff").
/// `OFFER_AT` its address (0 none yet), `OFFER_GEN` a count of offers made (0 none), each kept by the render thread and read by the receive thread (op 85).
static OFFER_AT: AtomicU64 = AtomicU64::new(0);
static OFFER_GEN: AtomicU32 = AtomicU32::new(0);
/// The offer's kind (op 85): none yet, or a screenshot.
const OFFER_NONE: u8 = 0;
const OFFER_SHOT: u8 = 1;

/// The screen for a fleet session (op 94, docs/FLEET-SESSION.md "The screen"): asked by the identity service for a verified session of the person's own fleet, taken at the next pass's top as op 30 takes one.
/// A frame of its own, never the offer's: a screen taken from afar does not replace what the person holds for a paste.
/// `SCREEN_WANT` is set by the receive thread once `SCREEN_TOK` holds the asker's reply token, and cleared by the render thread once it has answered it: one ask at a time.
static SCREEN_WANT: AtomicBool = AtomicBool::new(false);
static mut SCREEN_TOK: [u8; 32] = [0; 32];
/// The session's frame as the offer's is kept (working values, a u64 a pixel, the screen's width × height, rows top first): `SCREEN_AT` its address (0 none yet; its room grown in the arc at the first ask and used again by every later one), `SCREEN_GEN` a count of frames taken, which a read names so it never reads another take's bytes.
static SCREEN_AT: AtomicU64 = AtomicU64::new(0);
static SCREEN_GEN: AtomicU32 = AtomicU32::new(0);

/// The frame op 30 just made (`PLANE`) kept as the session's (`SCREEN_AT`). The answer to the ask: [0][number u32][width u16][height u16], or [4] when the arc refused the room.
fn screen_keep(width: usize, height: usize, grants: u64) -> [u8; 9] {
    let mut l = Log { grants, buf: [0; 256], n: 0 };
    let words = width * height;
    let mut at = SCREEN_AT.load(Ordering::Acquire) as usize;
    let mut r = [0u8; 9];
    if at == 0 {
        match ferros_sys::arc::grow(words * 8) {
            Ok((_, was)) => at = ferros_sys::arc_base() as usize + was,
            Err(why) => {
                l.s(b"display: a session's screen not taken: the arc refused its room (why ");
                l.dec(why);
                l.s(b")\n");
                l.flush();
                r[0] = 4;
                return r;
            }
        }
        SCREEN_AT.store(at as u64, Ordering::Release);
    }
    // SAFETY: `at` is the start of `words` u64s this process grew its arc by (above, or at an earlier ask), held by nothing else, as the offer's room is (`offer_keep`).
    let to = unsafe { core::slice::from_raw_parts_mut(at as *mut u64, words) };
    to.copy_from_slice(plane_image(width, height));
    let g = SCREEN_GEN.fetch_add(1, Ordering::AcqRel) + 1;
    l.s(b"display: the screen taken for a fleet session, number ");
    l.dec(g as u64);
    l.s(b", ");
    l.dec(width as u64);
    l.s(b" x ");
    l.dec(height as u64);
    l.s(b" working values\n");
    l.flush();
    r[1..5].copy_from_slice(&g.to_le_bytes());
    r[5..7].copy_from_slice(&(width as u16).to_le_bytes());
    r[7..9].copy_from_slice(&(height as u16).to_le_bytes());
    r
}

/// The frame op 30 just made (`PLANE`) kept as the offer (`OFFER_AT`), replacing the one before; its room grown in the arc the first time. Said on the console with where it came from. False when the arc refused the room (past the ceiling, or the pool out of frames): no offer is made and the one before stays.
fn offer_keep(width: usize, height: usize, grants: u64, from: &[u8]) -> bool {
    let mut l = Log { grants, buf: [0; 256], n: 0 };
    let words = width * height;
    let mut at = OFFER_AT.load(Ordering::Acquire) as usize;
    if at == 0 {
        match ferros_sys::arc::grow(words * 8) {
            Ok((_, was)) => at = ferros_sys::arc_base() as usize + was,
            Err(why) => {
                l.s(b"display: screenshot from ");
                l.s(from);
                l.s(b" not kept: the arc refused its room (why ");
                l.dec(why);
                l.s(b")\n");
                l.flush();
                return false;
            }
        }
        OFFER_AT.store(at as u64, Ordering::Release);
    }
    // SAFETY: `at` is the start of `words` u64s this process grew its arc by (above, or at an earlier screenshot), held by nothing else: the bump heaps start a run of their own above any grow they did not make (`Bump::more`).
    let to = unsafe { core::slice::from_raw_parts_mut(at as *mut u64, words) };
    to.copy_from_slice(plane_image(width, height));
    let g = OFFER_GEN.fetch_add(1, Ordering::AcqRel) + 1;
    l.s(b"display: screenshot from ");
    l.s(from);
    l.s(b" kept as the offer, number ");
    l.dec(g as u64);
    l.s(b", ");
    l.dec(width as u64);
    l.s(b" x ");
    l.dec(height as u64);
    l.s(b" working values at ");
    l.hex(at as u64);
    l.s(b"\n");
    l.flush();
    true
}

/// The screenshot's degauss (degauss.rs; owner, 2026-11-22: "a degauss effect, first frame, values *2, then /1.5 then *1.25 then /1.125, etc."), from the helm's slide's screenshot kept as the offer until its last step is shown. The render thread's alone.
/// Each shown frame k after the capture is the offer (the captured frame, as working values) baked with its light times `degauss::factor(k)` (`Bake::gained`) into the next phase in turn and armed (`degauss_step` in the render loop); frame `end` is the true image again, from the canvas or the windows as the idle fill publishes it. The screenshot is the offer itself, taken before the first step, and no step writes it: the effect is never in a screenshot.
struct Degauss {
    /// The frame-start count at the first step (`FRAME_STARTS`): step k is the frame started k frames after it. None until the first step.
    start: Option<u64>,
    /// The step the true image comes back at (`degauss::end`, for the bake in use at the capture).
    end: u32,
}

impl Degauss {
    fn new() -> Degauss {
        Degauss { start: None, end: degauss::end(present::now().room.k, panel_gamma(), bake::TOP) }
    }
}

/// The widest row a degauss step presents (husky's 1344 columns, akita's 1080): a publish worker's stack holds it (8 KiB of its 32).
const DEGAUSS_ROW: usize = 1 << 11;

/// The degauss's rows `r` (whole rows) into phase `k`: the offer at `at` (working values, a u64 a pixel, `width` a row) baked with `tabs` (`Bake::gained`: the step's light factor thru the roll-off) and presented with the phase's own thresholds, bit 48 kept as the capture composed it (the glass's flat pixels undithered, `present_app16`).
fn degauss_rows(at: usize, width: usize, tabs: &neon::Odt, k: usize, r: draw::Rect) {
    let (y0, y1) = (r.y0 as usize, r.y1 as usize);
    // SAFETY: `at` is the offer, `width` × the screen's height u64s of this process's arc (`offer_keep`), written only by `offer_keep` on the render thread, which waits until every stripe is done (`degauss_publish`).
    let src = unsafe { core::slice::from_raw_parts(at as *const u64, width * y1) };
    let dst = phase_slice(k, width * y1);
    let cm = neon::Chans::new(CHANNELS.load(Ordering::Relaxed));
    let w16 = width & !15;
    let mut row = [0u32; DEGAUSS_ROW];
    let mut baked = [0u64; 16];
    // The present's sets (present.rs): the step's g2t codes (the identity bake's, the light's factor in its gain) thru the room's.
    let pr = present::now();
    for y in y0..y1 {
        let line = &src[y * width..(y + 1) * width];
        let (t0, t1) = neon::row_thresholds(y, k);
        unsafe {
            let mut x = 0;
            while x < w16 {
                neon::bake16(tabs, line.as_ptr().add(x), baked.as_mut_ptr());
                present::app16(&pr, baked.as_ptr(), row.as_mut_ptr().add(x), t0, t1, cm);
                x += 16;
            }
            // The row's tail past the whole blocks (akita's last 8 columns), from a padded copy, as `publish10`: nothing read past the row; its 16 words land inside `row`, and only the row's own are copied out.
            if w16 < width {
                let mut pad = [0u64; 16];
                pad[..width - w16].copy_from_slice(&line[w16..]);
                neon::bake16(tabs, pad.as_ptr(), baked.as_mut_ptr());
                present::app16(&pr, baked.as_ptr(), row.as_mut_ptr().add(w16), t0, t1, cm);
            }
        }
        dst[y * width..(y + 1) * width].copy_from_slice(&row[..width]);
    }
}

/// A degauss step's frame into phase `k`: the whole screen of the offer at `at` thru `tabs` (`degauss_rows`), in stripes taken by the publish workers and this thread, as `publish10x4` splits a publish; returns when every stripe is done.
fn degauss_publish(at: usize, width: usize, height: usize, tabs: &neon::Odt, k: usize) {
    let r = draw::Rect::full(width, height);
    let workers = PUB_UP.load(Ordering::Acquire) as usize;
    if workers == 0 {
        degauss_rows(at, width, tabs, k, r);
    } else {
        let n = ((r.y1 - r.y0 + PUB_STRIPE - 1) / PUB_STRIPE) as usize;
        let job = PUB_JOB.load(Ordering::Acquire) + 1;
        unsafe {
            PUB_TABS = *tabs;
            PUB_KIND = 6;
            PUB_PARAMS = (at, width, height, 1 << k, r, n);
        }
        PUB_FINISHED.store((job & 0xFFFF_FFFF) << 32, Ordering::Release);
        PUB_CLAIM.store((job & 0xFFFF_FFFF) << 32, Ordering::Release);
        PUB_JOB.store(job, Ordering::Release);
        ferros_sys::wake(&PUB_JOB, PUB_WORKERS as u64);
        pub_take(job);
        // Every stripe taken, finished: no deadline, as `publish10x4` (a stripe in a worker's hands is being written).
        loop {
            let f = PUB_FINISHED.load(Ordering::Acquire);
            if (f & 0xFFFF_FFFF) as usize >= n {
                break;
            }
            ferros_sys::wait(&PUB_FINISHED, f, now() + freq() / 1000);
        }
        unsafe { PUB_KIND = 0 };
    }
    fps_dot(1 << k, width, height);
}

/// Phase `k`'s compose-once bits forgotten (`CLEAN`: its background's and its mode's): a degauss step wrote the whole phase, so it holds neither any more.
fn clean_forget(k: usize) {
    unsafe {
        if CLEAN_W > 0 {
            let keep = !(1u8 << k | wall_bit(k));
            core::slice::from_raw_parts_mut(CLEAN as *mut u8, CLEAN_W * SCREEN_WH.1 as usize).iter_mut().for_each(|b| *b &= keep);
        }
    }
}

/// The notice that the GPU did not start, drawn into the plane image's buffer (`PLANE`, the display's scratch screen: no flight frame is being shown from it, the caller's condition) as working values, for `degauss_publish`: its address.
/// Owner, 2026-12-10: "Not opposed to having the CPU draw attest, I think we have a GPU worker run the orb... I'd say it'd be nice to print something and tell the user rather than just black if the GPU is not online after they attest."
/// Not a compose of the deck: words on the theme's field (`Theme::field`, what the deck shows with no wallpaper), front to back, the words first and the field under them (`draw::under`), every pixel opaque.
/// The fixed words in the person's language (ferros_lang), then the cause in the flash log's own words (`gpu::Held::words`, English as the log is), so what the person reads out is what `ferros-bridge log kept` shows.
/// Sizes from the screen's span (the harmonic mean of its sides): the text a 2^5th of it, the margins a 2^4th, the block centred between the top and the bottom.
fn notice_draw(width: usize, height: usize, cause: gpu::Held) -> usize {
    // The buffer is taken, as a capture takes it: a flight's plane image held there is made again when it is next wanted.
    if let Some(f) = unsafe { (*(&raw mut FLIGHT)).as_mut() } {
        f.plane = None;
    }
    let buf = plane_image(width, height);
    buf.fill(0);
    let th = ferros_sys::theme::current();
    let span = 2. * width as f32 * height as f32 / (width + height) as f32;
    let px = span * (1. / (1 << 5) as f32);
    let margin = span * (1. / (1 << 4) as f32);
    let pitch = px * (1. + 1. / (1 << 2) as f32);
    let room = width as f32 - 2. * margin;
    let g = glyph_engine();
    let (ascent, _) = g.line_metrics(px);
    let gap = g.width(" ", px);
    // Each paragraph, its colour and the lines left empty above it.
    let paragraphs = [(ferros_lang::t(ferros_lang::Msg::DeckNoGpu), th.text, 0usize), (ferros_lang::t(ferros_lang::Msg::DeckNoGpuCause), th.text2, 1), (cause.words(), th.text2, 0)];
    // The words laid out a line at a time, a word that does not fit the line's room opening the next: counted first (`top` None), then drawn from `top`. Returns the lines.
    let mut lay = |top: Option<f32>| -> usize {
        let mut line = 0;
        for (text, colour, above) in paragraphs {
            line += above;
            let solid = draw::working(colour);
            let mut x = 0f32;
            for word in text.split([' ', '\n']).filter(|w| !w.is_empty()) {
                let w = g.width(word, px);
                if x > 0. && x + w > room {
                    line += 1;
                    x = 0.;
                }
                if let Some(top) = top {
                    g.cover(word, margin + x, top + line as f32 * pitch + ascent, px, (1., 0.), |sx, sy, a| {
                        // WHY the bounds: a word wider than the line's room (a long word of a translation on a narrow glass) runs past the margin and may pass the glass's edge, and a glyph's pixels come from its outline, so the index could fall past the row or the buffer.
                        if sx >= 0 && sy >= 0 && sx < width as i64 && sy < height as i64 {
                            let p = &mut buf[sy as usize * width + sx as usize];
                            *p = draw::under(*p, draw::cover(solid, a));
                        }
                    });
                }
                x += w + gap;
            }
            line += 1;
        }
        line
    };
    let lines = lay(None);
    lay(Some((height as f32 - lines as f32 * pitch) * 0.5));
    // The field under the words, and the fourth lane off: it is the presenter's flags there (bit 48 no dither, `present_app16`), and every pixel of this frame is dithered.
    let field = draw::working(th.field());
    for p in buf.iter_mut() {
        *p = draw::under(*p, field) & ((1 << 48) - 1);
    }
    buf.as_ptr() as usize
}

/// The hit map's rows no longer match the windows' layout (`layout_build` sets it, an app publish of the whole screen with the hit map's rows clears it): an app's show writes them whole only then, and otherwise only its own window's ids in the rows it composes (hit.rs `Write::Ids`).
static mut HITS_STALE: bool = true;

/// After a window left: every phase owes the whole screen; with none left, the map has the screen again and its next frame repaints all of it.
fn windows_changed(width: usize, height: usize) {
    let full = draw::Rect::full(width, height);
    keys_follow(width, height);
    layout_build(width, height);
    wins_mirror();
    full_follow();
    safe_follow(width, height);
    unsafe {
        PHASE_DIRTY = [full; PHASES];
        clean_reset_all();
        // None on the glass (all gone, or all behind): the map's again. One brought to the front: the glass is the windows'.
        // An input window alone on the glass is the keyboard docked under the deck (`keys_follow` keeps one up only for an app in front or for the deck): the glass stays the map's above it (`DOCK`).
        if (*(&raw const WINS)).iter().flatten().all(|w| w.back || w.level == ferros_sys::window::INPUT) {
            APP = None;
            PREV_DMG = full;
        } else {
            APP = Some(full);
        }
    }
}

/// The keyboard follows the windows (WINDOWS.md "The keyboard"), after any change to them and to who wants it: the window that wants it must still be the app in front under the same owner, the deck must still have the glass (no window of the app's or the system's level on it), or nobody does; the input level shows only while someone does (its windows kept behind otherwise, so the keyboard never stands over the map or an app that did not ask); and whoever wants it is told the rows the keyboard covers from the screen's bottom as they change (`EV_INSET`), the one that wanted it before told they are none.
/// `DOCK` follows: the input windows' top while the deck is the wanter, nothing docked otherwise. True when an input window went behind or came back, or the dock moved: the caller rebuilds the layout (`windows_changed`, or the show's own).
fn keys_follow(width: usize, height: usize) -> bool {
    use ferros_sys::window::{EV_INSET, INPUT};
    use keyboard::Who;
    let wins = unsafe { &mut *(&raw mut WINS) };
    match keyboard::want() {
        Some(Who::Window(k, g)) => {
            if front_app() != Some(k) || wins[k].is_none_or(|w| w.generation != g) || live_gen(k) != g {
                keyboard::set(None);
            }
        }
        // The deck's only while the glass is the deck's: an app or a system window coming onto it takes the keyboard from the deck, as an app in front takes it from the one before.
        Some(Who::Deck) => {
            if wins.iter().flatten().any(|w| !w.back && w.level != INPUT) {
                keyboard::set(None);
                // What was typed for the deck does not outlive its want (events.rs `deck_forget`).
                events::deck_forget();
            }
        }
        None => {}
    }
    let want = keyboard::want();
    let mut changed = false;
    for w in wins.iter_mut().flatten().filter(|w| w.level == INPUT) {
        if w.back != want.is_none() {
            w.back = want.is_none();
            changed = true;
        }
    }
    // The rows from the input windows' highest top to the screen's bottom.
    let top = wins.iter().flatten().filter(|w| w.level == INPUT && !w.back).map(|w| w.rect.clip(width, height)).filter(|r| !r.is_empty()).map(|r| r.y0 as usize).min().unwrap_or(height);
    // The dock: those rows are the input windows' on the glass while the deck is the wanter.
    let docked = if want == Some(Who::Deck) && top < height { top } else { usize::MAX };
    unsafe {
        if DOCK != docked {
            DOCK = docked;
            changed = true;
        }
    }
    // The docked windows' layer follows (`dock_bake`): written whole when the dock moved or an input window came or went.
    if changed {
        dock_bake(width, height, draw::Rect::full(width, height));
    }
    let now = want.map(|who| (who, (height - top) as u16));
    let was = keyboard::told(now);
    // Only to a window whose owner lives: an event under a generation the surface no longer has would start the next owner's events over (events.rs `own`). The deck's queue has no owner to outlive.
    let inset = |who: Who, rows: u16| match who {
        Who::Window(k, g) => {
            if live_gen(k) == g {
                events::post_with(k, g, (EV_INSET as u16) << 8, &rows.to_le_bytes());
            }
        }
        Who::Deck => events::deck_post((EV_INSET as u16) << 8, &rows.to_le_bytes()),
    };
    // The one told before, when it is no longer the one: its keyboard gone.
    if let Some((who, rows)) = was {
        if rows != 0 && now.is_none_or(|(who2, _)| who2 != who) {
            inset(who, 0);
        }
    }
    if let Some((who, rows)) = now {
        let before = was.filter(|w| w.0 == who).map_or(0, |w| w.1);
        if rows != before {
            inset(who, rows);
        }
    }
    changed
}

/// The app window in front (WINDOWS.md "The helm"): the last shown of level 0 (an app) that is not behind. What deck sends behind (op 60), what back's Escape goes to (op 61), whose full screen op 43 switches.
fn front_app() -> Option<usize> {
    let wins = unsafe { &*(&raw const WINS) };
    (0..SURFACES).filter(|&k| wins[k].is_some_and(|w| w.level == 0 && !w.back)).max_by_key(|&k| wins[k].map_or(0, |w| w.order))
}

/// `FULL` as the app window in front has it (none in front: off, so the deck always has its bars). True when that changed.
fn full_follow() -> bool {
    let front = front_app();
    // The app in front for the kernel's stop (`FRONT`): read at power + volume down, so it follows every change of the windows, here, where `FULL` does.
    let word = front.and_then(|k| unsafe { (*(&raw const WINS))[k] }.map(|w| ferros_sys::front_word(k, w.generation))).unwrap_or(0);
    FRONT.store(word, Ordering::Release);
    // No full screen under a system window (the attest screen): the helm stays, its Back the way out of an approve, whatever the person had hidden over the app behind (op 43 is the system's alone since 2026-12-10, and since 2026-12-08 an app keeps running under an approve).
    let system = unsafe { (*(&raw const WINS)).iter().flatten().any(|w| w.level == ferros_sys::window::SYSTEM && !w.back) };
    let f = !system && front.is_some_and(|k| unsafe { (*(&raw const WINS))[k] }.is_some_and(|w| w.full));
    unsafe {
        let was = FULL;
        FULL = f;
        // The missed indicators hide with the controls (indicators.rs `HIDDEN`); the layer is drawn again by its key at the next pass.
        indicators::HIDDEN.store(f, core::sync::atomic::Ordering::Release);
        HITS_STALE |= was != f;
        was != f
    }
}

/// What each surface's window was last told of its safe area (`EV_SAFE`): the generation it was told under (0 never) and the payload.
static mut SAFE_TOLD: [(u8, [u8; ferros_sys::window::SAFE_BYTES]); SURFACES] = [(0, [0; ferros_sys::window::SAFE_BYTES]); SURFACES];

/// Each app window's safe area (WINDOWS.md "Drawn under the controls"; owner, 2026-11-12, "Should we draw under the controls?", then "Agreed. Build it!"): the window fills the glass and the system's controls float in front of its corners, so it is told where they are not, `EV_SAFE`: the app's circle in the window's own pixels and which halves of the glass outside it the system holds.
/// The top's outside is the console's (its circles drawn and touched there) unless the window is full screen, where the console is gone and its rows are the window's (hit.rs `row`); the bottom's is the helm's always, drawn or not (its wedges stay the system's on the hit map in full screen).
/// Told when it differs from what the window was last told under its generation: at its first show, and as its full screen turns; only while its owner lives (an event under a generation the surface no longer has would start the next owner's events over, events.rs `own`). Apps alone (level 0): the levels above are the system's own windows, which lay themselves out in the circle.
fn safe_follow(width: usize, height: usize) {
    use ferros_sys::window::{EV_SAFE, SAFE_BOTTOM, SAFE_BYTES, SAFE_TOP};
    let (cx, cy, r) = circle(width, height);
    let wins = unsafe { &*(&raw const WINS) };
    let told = unsafe { &mut *(&raw mut SAFE_TOLD) };
    for k in 0..SURFACES {
        let Some(w) = wins[k] else { continue };
        if w.level != 0 || live_gen(k) != w.generation {
            continue;
        }
        // 256ths of a pixel, from the window's own top-left corner.
        let q8 = |v: f32| libm::roundf(v * (1 << 8) as f32) as i32;
        let mut p = [0u8; SAFE_BYTES];
        p[0..4].copy_from_slice(&q8(cx - w.rect.x0 as f32).to_le_bytes());
        p[4..8].copy_from_slice(&q8(cy - w.rect.y0 as f32).to_le_bytes());
        p[8..12].copy_from_slice(&(q8(r) as u32).to_le_bytes());
        p[12] = if w.full { SAFE_BOTTOM } else { SAFE_TOP | SAFE_BOTTOM };
        if told[k] != (w.generation, p) {
            told[k] = (w.generation, p);
            events::post_with(k, w.generation, (EV_SAFE as u16) << 8, &p);
        }
    }
}

/// The corners' circles (WINDOWS.md, "The corners", owner 2026-11-03: "tangent on all sides, three for each"): in each corner a middle circle, the largest that fits between the glass's own edge (its fat corner, exactly as `plan_glass` drew it) and the app's circle, so tangent to both; and on each side of it one more, tangent to the glass, the app's circle and the middle one. Planned once per screen size from the glass plan, then cached.
/// The fit: `clear(p)` is a point's distance to the nearer of the two (the glass boundary, from each row's masked columns and the screen's own edges; the app's circle, |p − C| − R). The middle circle maximises it (a coarse grid, then a fine one around the best). A side circle's centre lies where the two distances are equal (between the glass and the app's circle), found by bisection across the corner's strip at each step along the edge, and is the point there whose clearance also equals its distance to the middle circle's edge: the root of that difference, stepped out from the middle circle and bisected.
#[derive(Clone, Copy, PartialEq)]
enum Corner {
    Clock,
    Cellular,
    Wifi,
    Bluetooth,
    Nfc,
    Gps,
    Usb,
    Battery,
    Deck,
    Back,
    Spare,
    /// The frame counter (op 72), drawn in the USB circle's place while it is on (`console_draw`); never in the layout itself, so the dash's zone and a tap there stay USB's.
    Frames,
}

/// The glass's own outline, exact (owner, 2026-11-08: "make sure the console circles are all dimensioned properly in regards to the new screen curves and center big circle"): fluor's corners as `plan_glass` draws them, superellipses ((R − a)/R)^n + ((R − b)/R)^n = 1 with a and b the distances in from the corner's two edges, R the big radius at the top-left and bottom-right and the small at the other two (`glass_corner_params`), each a polyline of `GLASS_SEGS` segments (chord error under a thousandth of a pixel at these radii), joined by the screen's straight edges. Until 2026-11-08 the solver measured to each row's whole masked columns at the row's centre, which misses the edge between rows where the curve runs nearly flat: circles reached into the mask in one corner and stopped short of it in another.
const GLASS_SEGS: usize = 1 << 9;
/// The edge's hairline, in pixels: one, the outermost pixel of the glass (fluor's walk_window_edges, opaque along the straight edges and on the curve's outer pixel).
const EDGE_HAIRLINE: f32 = 1.;
/// A console circle's rim past its radius, its antialiasing (`corner_layout`).
const CIRCLE_RIM: f32 = 1.;

struct GlassOutline {
    w: f32,
    h: f32,
    /// Radii: top-left, top-right, bottom-left, bottom-right.
    r: [f32; 4],
    n: f32,
    /// Each corner's curve in screen pixels (pixel edges), GLASS_SEGS + 1 points from the vertical edge to the horizontal one.
    pts: [alloc::vec::Vec<(f32, f32)>; 4],
    /// Each corner's segments in runs of GLASS_RUN, each run's bounding box (x0, y0, x1, y1): a run whose box is no nearer than the nearest found holds nothing nearer, so `dist` skips it whole (2026-11-09: the console's first layout took 1.48 s on an A715, every point walking all 512 segments).
    boxes: [alloc::vec::Vec<(f32, f32, f32, f32)>; 4],
}

/// Segments a run of `GlassOutline::boxes`.
const GLASS_RUN: usize = 1 << 4;

impl GlassOutline {
    fn new(width: usize, height: usize) -> GlassOutline {
        let (rs, rb, n) = fluor::paint::edge::glass_corner_params(glass_radius(), width as f32, height as f32);
        let (w, h) = (width as f32, height as f32);
        let r = [rb, rs, rs, rb];
        let nf = n as f32;
        let mk = |k: usize| -> alloc::vec::Vec<(f32, f32)> {
            let rr = r[k];
            (0..=GLASS_SEGS)
                .map(|i| {
                    // The cosine as the sine of the mirrored step, so both ends are exact: cosf(π/2) in f32 is −4.4e-8, and its fractional power a NaN that dropped the curve's last segment, where it meets the edge (2026-11-08: the WiFi circle, solved there, sat 1.9 px off the cellular one).
                    let step = core::f32::consts::FRAC_PI_2 / GLASS_SEGS as f32;
                    let (s, c) = (libm::sinf(i as f32 * step), libm::sinf((GLASS_SEGS - i) as f32 * step));
                    // a, b: in from the vertical and the horizontal edge.
                    let a = rr * (1. - libm::powf(c, 2. / nf));
                    let b = rr * (1. - libm::powf(s, 2. / nf));
                    match k {
                        0 => (a, b),
                        1 => (w - a, b),
                        2 => (a, h - b),
                        _ => (w - a, h - b),
                    }
                })
                .collect()
        };
        let pts = [mk(0), mk(1), mk(2), mk(3)];
        let boxes = core::array::from_fn(|k| {
            let p: &alloc::vec::Vec<(f32, f32)> = &pts[k];
            (0..GLASS_SEGS / GLASS_RUN)
                .map(|j| {
                    // Points j·RUN ..= (j + 1)·RUN: the run's segments and both their ends.
                    let run = &p[j * GLASS_RUN..=(j + 1) * GLASS_RUN];
                    run.iter().fold((f32::MAX, f32::MAX, f32::MIN, f32::MIN), |(x0, y0, x1, y1), &(x, y)| (x0.min(x), y0.min(y), x1.max(x), y1.max(y)))
                })
                .collect()
        });
        GlassOutline { w, h, r, n: nf, pts, boxes }
    }

    /// The signed distance from a point to the outline: positive inside the glass, negative outside. Every corner is looked at, not only the one on the point's side of the screen: a big corner's box reaches past the screen's middle (akita's top-left to column 602.7 of 1080: 2026-11-08, a point at column 602.7 on row 0 was in neither the top edge's run nor the right-hand corner's box, read as roomy, and the top-right's circles were solved onto row 0).
    fn dist(&self, x: f32, y: f32) -> f32 {
        let (w, h) = (self.w, self.h);
        let mut outside = x < 0. || y < 0. || x > w || y > h;
        // The straight edges where they run (between the corners' boxes).
        let mut d = f32::MAX;
        if x >= self.r[0] && x <= w - self.r[1] { d = d.min(y.abs()); }
        if x >= self.r[2] && x <= w - self.r[3] { d = d.min((h - y).abs()); }
        if y >= self.r[0] && y <= h - self.r[2] { d = d.min(x.abs()); }
        if y >= self.r[1] && y <= h - self.r[3] { d = d.min((w - x).abs()); }
        for k in 0..4 {
            let rk = self.r[k];
            // The point in from the corner's two edges; inside its box, the superellipse says which side of the curve it is on.
            let (a, b) = (if k & 1 == 0 { x } else { w - x }, if k < 2 { y } else { h - y });
            if a >= 0. && b >= 0. && a < rk && b < rk && libm::powf((rk - a) / rk, self.n) + libm::powf((rk - b) / rk, self.n) > 1. {
                outside = true;
            }
            // The corner's curve lies in its box: a box farther than the nearest found cannot hold anything nearer.
            let (da, db) = (if a > rk { a - rk } else if a < 0. { -a } else { 0. }, if b > rk { b - rk } else if b < 0. { -b } else { 0. });
            if da * da + db * db >= d * d {
                continue;
            }
            let p = &self.pts[k];
            for (j, &(bx0, by0, bx1, by1)) in self.boxes[k].iter().enumerate() {
                // The run's box no nearer than the nearest found: nothing in it is nearer.
                let (ex, ey) = (if x < bx0 { bx0 - x } else if x > bx1 { x - bx1 } else { 0. }, if y < by0 { by0 - y } else if y > by1 { y - by1 } else { 0. });
                if ex * ex + ey * ey >= d * d {
                    continue;
                }
            for i in j * GLASS_RUN..(j + 1) * GLASS_RUN {
                let (x0, y0) = p[i];
                let (x1, y1) = p[i + 1];
                let (dx, dy) = (x1 - x0, y1 - y0);
                let l2 = dx * dx + dy * dy;
                // WHY the guard: two points of the polyline can coincide where the curve meets its edge; the segment is then a point.
                let t = if l2 > 0. { ((x - x0) * dx + (y - y0) * dy) / l2 } else { 0. };
                let t = if t < 0. { 0. } else if t > 1. { 1. } else { t };
                let (ex, ey) = (x0 + t * dx - x, y0 + t * dy - y);
                d = d.min(libm::sqrtf(ex * ex + ey * ey));
            }
            }
        }
        if outside { -d } else { d }
    }
}

/// The screen's corner circles: (x, y, radius, what), up to sixteen.
static mut CORNERS: [(f32, f32, f32, Corner); 16] = [(0.0, 0.0, 0.0, Corner::Spare); 16];
static mut CORNERS_N: usize = 0;
static mut CORNERS_FOR: (usize, usize) = (0, 0);

fn corner_layout(width: usize, height: usize) -> ([(f32, f32, f32, Corner); 16], usize) {
    unsafe {
        if CORNERS_FOR == (width, height) {
            return (CORNERS, CORNERS_N);
        }
    }
    let outline = GlassOutline::new(width, height);
    let (cx, cy, rr) = circle(width, height);
    let (w, h) = (width as f32, height as f32);
    let app = |x: f32, y: f32| libm::sqrtf((x - cx) * (x - cx) + (y - cy) * (y - cy)) - rr;
    // The glass the eye sees ends a pixel inside its outline: the edge's hairline is the outermost glass pixel, drawn in the mask's colour (black on release; 2026-11-08, on the Pro the circles' rims lay a pixel into it, row 0 black over WiFi's top). So the circles are tangent to the hairline's inner side.
    // And one pixel more for the circle's own antialiased rim, which reaches past its radius: tangent at the hairline, the rim fell under the edge mask in front and the bottom-right deck circle came out darkened and trimmed (owner, 2026-11-09).
    let glass = |x: f32, y: f32| outline.dist(x, y) - EDGE_HAIRLINE - CIRCLE_RIM;
    let clear = |x: f32, y: f32| { let (a, g) = (app(x, y), glass(x, y)); if a < g { a } else { g } };
    let mut out = [(0.0f32, 0.0f32, 0.0f32, Corner::Spare); 16];
    let mut n = 0;
    // Each corner: (left?, top?, middle, along the horizontal edge, along the vertical edge, the next along the horizontal edge). The indicators up top, navigation at the bottom (owner, 2026-11-03); IP is no radio, its measures are the links'. Bluetooth has more to show than NFC, so it takes the larger place, the next along the top (owner, 2026-11-04).
    // The right corner: cellular, WiFi and Bluetooth along the top, NFC down the side, on every board (owner, 2026-11-11: "I'd also think NFC is rarely used so let's move it back to the bottom right like we do on the 8a so we have the same open spot where the camera is"). From 2026-11-09 to then the Pro had NFC along the top left of Bluetooth (owner: "I'd put NFC to the left of BT"); akita never did, its fatter glass corners leaving no room for a fourth along the top. The spot by the camera that leaves open is the quick row's doorway (`quick_doorway`).
    let jobs: [(bool, bool, Corner, Corner, Option<Corner>, &[Corner]); 4] = [
        (true, true, Corner::Clock, Corner::Battery, Some(Corner::Usb), &[Corner::Gps]),
        (false, true, Corner::Cellular, Corner::Wifi, Some(Corner::Nfc), &[Corner::Bluetooth]),
        (true, false, Corner::Back, Corner::Spare, Some(Corner::Spare), &[]),
        (false, false, Corner::Deck, Corner::Spare, Some(Corner::Spare), &[]),
    ];
    for &(left, top, mid_what, hor_what, ver_what, next_whats) in &jobs {
        // The corner's quarter of the screen, as far as the app's circle leaves room: the strip above (below) the circle's chord at the screen's edge.
        let strip = if top { cy - libm::sqrtf(rr * rr - cx * cx) } else { h - (cy + libm::sqrtf(rr * rr - cx * cx)) };
        let (xa, xb) = if left { (0.0, w * 0.5) } else { (w * 0.5, w) };
        let (ya, yb) = if top { (0.0, strip) } else { (h - strip, h) };
        // The middle circle: coarse, then fine.
        let (mut bx, mut by, mut br) = (0.0f32, 0.0f32, -1.0f32);
        let step = 4.0;
        let mut y = ya + step * 0.5;
        while y < yb {
            let mut x = xa + step * 0.5;
            while x < xb {
                // The clearance is the nearer of the app's circle and the glass: where the app's alone is no better than the best, the glass (the costly half) cannot make it better, and is not asked.
                if app(x, y) > br {
                    let c = clear(x, y);
                    if c > br { (bx, by, br) = (x, y, c); }
                }
                x += step;
            }
            y += step;
        }
        // Then a shrinking search around the best: a 5 × 5 pattern at each step, the step halved down to a sixty-fourth of a pixel.
        let mut st = 2.0f32;
        while st >= 1. / (1 << 6) as f32 {
            let (cx0, cy0) = (bx, by);
            for j in -2..=2 {
                for i in -2..=2 {
                    let (x, y) = (cx0 + i as f32 * st, cy0 + j as f32 * st);
                    let c = clear(x, y);
                    if c > br { (bx, by, br) = (x, y, c); }
                }
            }
            st *= 0.5;
        }
        out[n] = (bx, by, br, mid_what);
        n += 1;
        // A side circle: along `horizontal` (x moves toward the screen's middle) or the vertical edge (y moves toward the app's circle), the centre on the equal-distance line (so tangent to the glass and the app's circle), from `s0` on until its clearance meets the edge of the circle `prev`, the one it chains from.
        let side = |horizontal: bool, prev: (f32, f32, f32), s0: f32| -> Option<(f32, f32, f32)> {
            let dir = if horizontal { if left { 1.0 } else { -1.0 } } else if top { 1.0 } else { -1.0 };
            // The equal-distance point at a coordinate `s` along the edge: bisection across the strip, between the edge and the middle circle's centre line (the strip only narrows away from the middle circle).
            let medial = |s: f32| -> (f32, f32) {
                let (mut lo, mut hi) = if horizontal { (if top { 0.5 } else { h - 0.5 }, by) } else { (if left { 0.5 } else { w - 0.5 }, bx) };
                for _ in 0..40 {
                    let mid = (lo + hi) * 0.5;
                    let (x, y) = if horizontal { (s, mid) } else { (mid, s) };
                    if glass(x, y) < app(x, y) { lo = mid } else { hi = mid }
                }
                let m = (lo + hi) * 0.5;
                if horizontal { (s, m) } else { (m, s) }
            };
            let gap = |s: f32| -> f32 {
                let (x, y) = medial(s);
                let c = glass(x, y);
                libm::sqrtf((x - prev.0) * (x - prev.0) + (y - prev.1) * (y - prev.1)) - prev.2 - c
            };
            // Bracketed four pixels at a time (each `gap` is a 40-step bisection, and a pixel at a time cost the first layout most of a second on an A715), then bisected to the same precision.
            let (mut a, mut found) = (s0, false);
            let mut s = s0 + 4.0 * dir;
            for _ in 0..512 {
                if gap(s) >= 0.0 {
                    found = true;
                    break;
                }
                a = s;
                s += 4.0 * dir;
            }
            if !found {
                return None;
            }
            let (mut lo, mut hi) = (a, s);
            for _ in 0..32 {
                let mid = (lo + hi) * 0.5;
                if gap(mid) >= 0.0 { hi = mid } else { lo = mid }
            }
            let (x, y) = medial(hi);
            Some((x, y, glass(x, y)))
        };
        let mid = (bx, by, br);
        let hor = side(true, mid, bx);
        if let Some(c) = hor {
            out[n] = (c.0, c.1, c.2, hor_what);
            n += 1;
        }
        if let (Some(what), Some(c)) = (ver_what, side(false, mid, by)) {
            out[n] = (c.0, c.1, c.2, what);
            n += 1;
        }
        // The next ones along the top, in turn: each tangent to the glass, the app's circle and the circle before it.
        let mut prev = hor;
        for &what in next_whats {
            let Some(c) = prev else { break };
            prev = side(true, c, c.0);
            if let Some(d) = prev {
                out[n] = (d.0, d.1, d.2, what);
                n += 1;
            }
        }
    }
    // The solved circles, once per size, to the console: (x, y, r) in pixels.
    let mut b = [0u8; 512];
    let mut k = 0;
    let mut put = |t: &[u8]| { for &c in t { if k < b.len() { b[k] = c; k += 1; } } };
    put(b"display: corners");
    for c in &out[..n] {
        put(b" (");
        for (j, v) in [c.0, c.1, c.2].iter().enumerate() {
            let mut d = [0u8; 8];
            let (mut m, mut i) = (if *v > 0.0 { *v as u32 } else { 0 }, 8);
            loop { i -= 1; d[i] = b'0' + (m % 10) as u8; m /= 10; if m == 0 { break; } }
            if *v < 0.0 { put(b"-"); }
            put(&d[i..]);
            // To a hundredth of a pixel: a tangency is checked against the screen to under half a pixel, which the whole pixels alone cannot place.
            let f = if *v > 0.0 { ((*v - (*v as u32) as f32) * 100.0) as u32 } else { 0 };
            put(&[b'.', b'0' + (f / 10) as u8, b'0' + (f % 10) as u8]);
            if j < 2 { put(b","); }
        }
        put(b")");
    }
    put(b"\n");
    ferros_sys::console(unsafe { PANIC_GRANTS }, &b[..k]);
    unsafe {
        CORNERS = out;
        CORNERS_N = n;
        CORNERS_FOR = (width, height);
    }
    (out, n)
}

/// The dash's zones (owner, 2026-11-11: "ideally we make each zone in the console always map to a circle, USB, clock, battery, etc. ... and then closest to circle wins if it's in the dash area"; then, on the hit map's view: "I literally meant on the hitmap just square the diff, x and y of the two in question to pick closer"): every pixel of the top's chrome rows belongs to the top console circle whose centre is nearest, dx² + dy² against each, smallest wins, no root and no radius (the plain Voronoi diagram: straight borders). A pixel inside a circle is that circle's first (d² ≤ r²): by centres alone a big circle's rim next to a small neighbour would go to the neighbour (owner: "a pixel inside a circle is that circle's anyway"). Until this the rim's distance |p − c| − r picked (borders hyperbolas bending round each circle, read on the view as more circles). Found per pixel once per screen size and kept as runs per row (`DASH`, at most `DASH_RUNS` a row), the console's ids (op 41): 0-4 the radios, 5 USB, 13 the clock, 14 the battery. The hit map takes them from here (hit.rs `bars_row`), the camera hole's centre one more point (the doorway, 10; owner: "that should be a point and a dist from BT and GPS").
const DASH_RUNS: usize = 1 << 4;
/// The table, fixed in size so the worker never allocates it from its arena (reset each pass): chrome rows up to `DASH_ROWS` (husky 288, akita 239).
const DASH_ROWS: usize = 1 << 9;
static mut DASH: [[(u16, u16, u16); DASH_RUNS]; DASH_ROWS] = [[(0, 0, 0); DASH_RUNS]; DASH_ROWS];
static mut DASH_FOR: (usize, usize) = (0, 0);

/// A top console circle's id in the hit map (op 41's answer); None for one that is nobody's (spares).
fn dash_id(what: Corner) -> Option<u16> {
    Some(match what {
        Corner::Cellular => 0,
        Corner::Wifi => 1,
        Corner::Bluetooth => 2,
        Corner::Nfc => 3,
        Corner::Gps => 4,
        Corner::Usb => 5,
        Corner::Clock => 13,
        Corner::Battery => 14,
        _ => return None,
    })
}

/// Row `y` of the dash (a chrome row at the top): its runs (from, to, id), left to right over the whole width; empty past the chrome rows. Built whole at the first call for a size (the console's worker, at its first decode).
fn dash_row(y: usize, width: usize, height: usize) -> &'static [(u16, u16, u16)] {
    let top = unsafe { CHROME_TOP };
    if y >= top {
        return &[];
    }
    unsafe {
        if DASH_FOR != (width, height) {
            let (circles, n) = corner_layout(width, height);
            let tops: alloc::vec::Vec<(f32, f32, f32, u16)> = circles[..n].iter().filter(|c| c.1 < height as f32 * 0.5).filter_map(|&(x, y, r, w)| dash_id(w).map(|id| (x, y, r, id))).collect();
            // The doorway is one more centre, the camera hole's, with no disc of its own (owner, 2026-11-11: "I still see a circle around the camera, that should be a point and a dist from BT and GPS"): its zone is the pixels nearer it than any console circle's centre, op 41's 10.
            let (hx, hy, _) = ferros_sys::cutout_hole();
            let sites: alloc::vec::Vec<(f32, f32, u16)> = tops.iter().map(|&(x, y, _, id)| (x, y, id)).chain(core::iter::once((hx, hy, 10))).collect();
            assert!(top <= DASH_ROWS, "dash: more chrome rows than the table holds");
            let runs = &mut *(&raw mut DASH);
            let mut longest = 0;
            for row in 0..top {
                runs[row] = [(0, 0, 0); DASH_RUNS];
                let fy = row as f32 + 0.5;
                let mut k = 0;
                let mut start = 0usize;
                let mut cur = u16::MAX;
                for x in 0..=width {
                    let id = if x == width {
                        u16::MAX - 1
                    } else {
                        let fx = x as f32 + 0.5;
                        // Inside a circle, that circle (d² ≤ r², the circles never overlap); else the nearest centre by d², no root.
                        let d2 = |cx: f32, cy: f32| (fx - cx) * (fx - cx) + (fy - cy) * (fy - cy);
                        match tops.iter().find(|&&(cx, cy, r, _)| d2(cx, cy) <= r * r) {
                            Some(c) => c.3,
                            None => sites.iter().map(|&(cx, cy, id)| (d2(cx, cy), id)).fold((f32::MAX, 11), |a, b| if b.0 < a.0 { b } else { a }).1,
                        }
                    };
                    if id != cur {
                        // WHY the bound: a row holds at most DASH_RUNS zones (eight circles, each crossing a row once or twice); a ninth run would only come from a layout that has more circles than the console draws, and it joins the last.
                        if cur != u16::MAX && k < DASH_RUNS {
                            runs[row][k] = (start as u16, x as u16, cur);
                            k += 1;
                        } else if cur != u16::MAX {
                            runs[row][k - 1].1 = x as u16;
                        }
                        start = x;
                        cur = id;
                    }
                }
                longest = longest.max(k);
            }
            DASH_FOR = (width, height);
            let mut l = Log { grants: PANIC_GRANTS, buf: [0; 256], n: 0 };
            l.s(b"display: dash zones over ");
            l.dec(top as u64);
            l.s(b" rows, at most ");
            l.dec(longest as u64);
            l.s(b" a row\n");
            l.flush();
        }
        let row = &(*(&raw const DASH))[y];
        let n = row.iter().position(|r| r.0 == r.1).unwrap_or(DASH_RUNS);
        &row[..n]
    }
}

/// Each radio's flavour (owner, 2026-11-07): WiFi 497 nm, cellular 598 nm, Bluetooth VSF blue, NFC VSF RGB 7F00FF (gamma-2 codes), GPS 550 nm (owner, 2026-11-09; VSF green before), USB VSF red. A wavelength is its cone response (vsf LMS_2000_10DEG_1NM) in VSF RGB, moved toward white (E, equal codes) just far enough that no channel is negative: the same hue at the most saturation the primaries reach, its third channel black. Each scaled to the light of the grey it replaces by VSF's photopic weights (R 0.2584, G 0.6346, B 0.1070): the ring at RING_ON's light (0.3017 linear), the name at INK's (0.4507), or as far as the colour goes with its brightest channel full (blue 0.107, NFC 0.171, red 0.258; cellular's name stops at its red). As working values, gamma 2, white at Q14. The rest grey, equal codes.
fn flavour(what: Corner) -> ((f32, f32, f32), (f32, f32, f32)) {
    const RING_ON: f32 = 9000.0;
    const INK: f32 = 11000.0;
    match what {
        Corner::Cellular => ((13932.0, 6972.0, 0.0), (16384.0, 8199.0, 0.0)),
        Corner::Wifi => ((0.0, 10918.0, 7075.0), (0.0, 13344.0, 8647.0)),
        Corner::Bluetooth => ((0.0, 0.0, 16384.0), (0.0, 0.0, 16384.0)),
        Corner::Nfc => ((8160.0, 0.0, 16384.0), (8160.0, 0.0, 16384.0)),
        Corner::Gps => ((6938.0, 10393.0, 0.0), (8479.0, 12703.0, 0.0)),
        Corner::Usb => ((16384.0, 0.0, 0.0), (16384.0, 0.0, 0.0)),
        _ => ((RING_ON, RING_ON, RING_ON), (INK, INK, INK)),
    }
}

/// The calendar clock's rings (owner, 2026-11-10), as fractions of the circle's inner radius, outer and inner edge each: the months, the week, the day; the text inside the innermost (`CAL_TEXT`). The swept part's light and the rest's, as the ink's opacity.
const CAL_RINGS: [(f32, f32); 3] = [(0.97, 0.88), (0.85, 0.77), (0.74, 0.66)];
const CAL_TEXT: f32 = 0.62;
const CAL_SWEPT: f32 = 0.6;
const CAL_REST: f32 = 0.18;

/// The clock corner's calendar now: the date line and each ring's (sweep, divisions).
struct Cal {
    date: Txt,
    rings: [(f32, u32); 3],
}

/// The local date and time as the clock corner shows them (owner, 2026-11-10: "the outer ring being the month Zil-Stelor (or Jan-Dec if they pick arabic) and the middle ring being the week, Mon-Sun for all, then the inner ring being the first time digit in dozenal (one spinney), or the hour hand (two spinneys) in arabic. Should read top row month day, Stela Tue, Nov Tue"): the month a dozenal digit (months counted from Zil) in a dozenal base, else its three letters; the weekday's three letters in every base. The rings: the year by months (the month and how far thru it), the week from Monday, and the day (dozenal) or the twelve hours.
fn calendar() -> Cal {
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    const DAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
    let (civil, sub) = ferros_sys::civil_now_or_epoch();
    let dayf = (civil.second_of_day as f32 + sub as f32 / freq() as f32) * (1.0 / 86400.0);
    // Months counted from 0 here, the weekday from Monday.
    let (year, m, d, wd) = (civil.year, civil.month - 1, civil.day, civil.weekday);
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    // Months counted from 0: February 1, April 3, June 5, September 8, November 10.
    let dim = match m {
        1 => if leap { 29 } else { 28 },
        3 | 5 | 8 | 10 => 30,
        _ => 31,
    };
    let dozenal = ferros_sys::pref(ferros_sys::PREF_BASE) & 0x7F == 12;
    let mut date = Txt::new();
    if dozenal {
        let mut b = [0u8; 4];
        date.s(char::from_u32(0x10 + m).unwrap_or('?').encode_utf8(&mut b));
    } else {
        date.s(MONTHS[m as usize]);
    }
    date.s(" ").s(DAYS[wd as usize]);
    let monthf = (m as f32 + ((d - 1) as f32 + dayf) / dim as f32) * (1.0 / 12.0);
    let weekf = (wd as f32 + dayf) * (1.0 / 7.0);
    let hours = if dozenal { dayf } else { dayf * 2.0 - libm::floorf(dayf * 2.0) };
    Cal { date, rings: [(monthf, 12), (weekf, 7), (hours, 12)] }
}

/// A line of a corner's text, on the stack (the chrome draws without the heap's growth). 64 bytes hold the longest line `measure_text` makes in any base (a DMS value is an arrow, a few digits, the point and the unit), so a write past it is a bug there and panics.
#[derive(Clone, Copy)]
struct Txt {
    b: [u8; 64],
    n: usize,
}
impl core::fmt::Write for Txt {
    fn write_str(&mut self, t: &str) -> core::fmt::Result {
        self.s(t);
        Ok(())
    }
}
impl Txt {
    const fn new() -> Txt {
        Txt { b: [0; 64], n: 0 }
    }
    fn s(&mut self, t: &str) -> &mut Txt {
        for &c in t.as_bytes() {
            self.b[self.n] = c;
            self.n += 1;
        }
        self
    }
    /// `v / unit` in the device's base (tatau, owner 2026-11-10: "the console seems to not respect my base choice"): Arabic with `places` digits after the point, rounded half away from zero; hex the whole value; DMS its doublings, signed. Zero in DMS has no doublings and is written 0.
    fn num(&mut self, v: i64, unit: i64, places: u32) -> &mut Txt {
        use core::fmt::Write as _;
        let f = ferros_sys::numbers(tatau::Style::Glyphs);
        let whole = (v.unsigned_abs() + unit.unsigned_abs() / 2) / unit.unsigned_abs();
        match f.base {
            tatau::Base::Arabic => {}
            tatau::Base::Hex => {
                if v < 0 && whole != 0 {
                    self.s("-");
                }
                let _ = write!(self, "{whole:X}");
                return self;
            }
            tatau::Base::Dms => {
                if v < 0 && whole != 0 {
                    self.s("-");
                }
                if let Ok(tatau::Out::Nothing) = tatau::count(self, f, whole, 1) {
                    self.s("0");
                }
                return self;
            }
        }
        let p = 10i64.pow(places);
        let scaled = (v.unsigned_abs() as i128 * p as i128 * 2 + unit as i128) / (unit as i128 * 2);
        if v < 0 && scaled != 0 {
            self.s("-");
        }
        let (whole, frac) = ((scaled / p as i128) as u64, (scaled % p as i128) as u64);
        let mut d = [0u8; 20];
        let (mut m, mut i) = (whole, 20);
        loop {
            i -= 1;
            d[i] = b'0' + (m % 10) as u8;
            m /= 10;
            if m == 0 {
                break;
            }
        }
        self.s(core::str::from_utf8(&d[i..]).unwrap_or(""));
        if places > 0 {
            self.s(".");
            let mut f = [0u8; 8];
            let mut m = frac;
            for k in (0..places as usize).rev() {
                f[k] = b'0' + (m % 10) as u8;
                m /= 10;
            }
            self.s(core::str::from_utf8(&f[..places as usize]).unwrap_or(""));
        }
        self
    }
    fn str(&self) -> &str {
        core::str::from_utf8(&self.b[..self.n]).unwrap_or("")
    }
}

/// One measure as a person reads it: the value in its unit, the kind named where the unit alone does not say it.
// Kept for the radios' detail pages (tap a circle, slide to the centre, release: owner, 2026-11-07), where the numbers live now that the circles carry none.
#[allow(dead_code)]
fn measure_text(t: &mut Txt, kind: u16, v: i64) {
    use ferros_sys::measure as k;
    let _ = match kind {
        k::RSSI => t.num(v, 1000, 0).s(" dBm"),
        k::NOISE => t.s("noise ").num(v, 1000, 0),
        k::SNR => t.s("SNR ").num(v, 1000, 0).s(" dB"),
        k::RSRP => t.s("RSRP ").num(v, 1000, 0),
        k::RSRQ => t.s("RSRQ ").num(v, 1000, 1),
        k::SINR => t.s("SINR ").num(v, 1000, 0).s(" dB"),
        k::VSWR => t.s("VSWR ").num(v, 1000, 2),
        k::TX_POWER => t.s("tx ").num(v, 1000, 0).s(" dBm"),
        k::FREQ if v >= 1_000_000 => t.num(v, 1_000_000, 3).s(" GHz"),
        k::FREQ if v >= 100_000 => t.num(v, 1000, 0).s(" MHz"),
        k::FREQ => t.num(v, 1000, 2).s(" MHz"),
        k::BANDWIDTH => t.num(v, 1000, 0).s(" MHz wide"),
        k::CHANNEL => t.s("ch ").num(v, 1, 0),
        k::RATE_DOWN | k::RATE_UP => {
            if kind == k::RATE_UP {
                t.s("up ");
            }
            if v >= 1_000_000_000 { t.num(v, 1_000_000_000, 2).s(" Gb/s") } else if v >= 1_000_000 { t.num(v, 1_000_000, 0).s(" Mb/s") } else { t.num(v, 1000, 0).s(" kb/s") }
        }
        k::LATENCY => t.num(v, 1_000_000, 1).s(" ms"),
        k::LOSS => t.num(v, 10_000, 2).s(" % loss"),
        k::MCS => t.s("MCS ").num(v, 1, 0),
        k::STREAMS => t.num(v, 1, 0).s(" streams"),
        k::SATS_SEEN => t.num(v, 1, 0).s(" seen"),
        k::SATS_USED => t.num(v, 1, 0).s(" in fix"),
        k::CN0 => t.num(v, 1000, 0).s(" dB-Hz"),
        k::ACCURACY => t.s("\u{B1}").num(v, 1000, 0).s(" m"),
        _ => t.s("kind ").num(kind as i64, 1, 0).s(": ").num(v, 1, 0),
    };
}

/// Measuring an attest (owner, 2026-11-09: "why the wallpaper still takes about 1s to show and the console 2s after attest"): when op 42 came (timer ticks, 0 never), and which of its marks have been said (bits).
static mut ATTEST_T: (u64, u32) = (0, 0);

/// Said once an attest: `what` and the milliseconds since op 42.
fn attest_mark(grants: u64, bit: u32, what: &[u8]) {
    unsafe {
        if ATTEST_T.0 == 0 || ATTEST_T.1 & bit != 0 {
            return;
        }
        ATTEST_T.1 |= bit;
        let mut l = Log { grants, buf: [0; 256], n: 0 };
        l.s(b"display: attest +");
        l.dec((now() - ATTEST_T.0) * 1000 / freq());
        l.s(b" ms: ");
        l.s(what);
        l.s(b"\n");
        l.flush();
    }
}

/// The render loop's side of the wallpaper, each pass of the loop: a load wanted is started, and a load's result is shown the pass it arrives; a refresh finished (`wall_refresh`) is published whole. Each with its line to the console. The display draws no wallpaper itself: the one made from the person's seed is wallgen's, drawn on the GPU (op 44 when it is kept).
fn wall_step(grants: u64, width: usize, height: usize) {
    unsafe {
        // The plain field in the theme now: filled again at a theme change, between loads (a load may be putting a wallpaper into the buffer row by row).
        if { WALL_FIELD }.is_some_and(|t| t != ferros_sys::theme::index()) && !LOADING {
            wall_field(width, height);
        }
        // The refresh wrote its rows under the phases' feet: every phase owes the whole screen once, so none keeps rows baked from the codes.
        let fresh = WALL_FRESH.load(Ordering::Acquire);
        if fresh != WALL_FRESH_SEEN {
            WALL_FRESH_SEEN = fresh;
            if WALL_ON {
                PHASE_DIRTY = [draw::Rect::full(width, height); PHASES];
                clean_reset_all();
            }
        }
        if LOADING {
            let d = LOAD_DONE.load(Ordering::Acquire);
            let r = LOAD_REQ.load(Ordering::Acquire);
            if d >> 8 != r >> 8 {
                return;
            }
            LOADING = false;
            // A newer load wanted meanwhile (another attest, or wallgen's op 44): this result is not shown; that load starts next pass.
            if LOAD_WANTED != 0 {
                return;
            }
            // Already in the buffer whole (the same document, `FOUND_HELD`): nothing was read, and a wallpaper on the glass stays as it is.
            let held = d & FOUND_HELD != 0;
            match d & FOUND_KIND {
                k @ (FOUND_OWN | FOUND_MADE) => {
                    WALL_OWN = k == FOUND_OWN;
                    WALL_FIELD = None;
                    console(
                        grants,
                        match (k == FOUND_OWN, held) {
                            (true, false) => b"display: wallpaper: the person's own\n",
                            (false, false) => b"display: wallpaper: the person's, kept on this device\n",
                            (true, true) => b"display: wallpaper: the person's own, the document the display already holds: not read again\n",
                            (false, true) => b"display: wallpaper: the person's, kept on this device, the document the display already holds: not read again\n",
                        },
                    );
                    // The layer flips to the buffer the load left the wallpaper whole in, when that is not the one shown: every phase owes the whole screen (`wall_ready`), so the next frame has all of it. The buffer left is whole too, but only the one shown keeps a record (`wall_adopt` finds one).
                    let at = WALL_LOADED.load(Ordering::Acquire);
                    let flipped = at != WALL_BUF;
                    if flipped {
                        // WHY: the loader names only the two buffers; any other address shown would be read by the GPU as a screen of pixels.
                        assert!(at != 0 && at == WALL_BACK, "the loader left the wallpaper in neither of its buffers");
                        WALL_BACK = WALL_BUF;
                        WALL_BUF = at;
                        held_drop(WALL_BACK);
                        console(grants, b"display: wallpaper: the layer flipped to the buffer the load filled; shown whole from the next frame\n");
                    }
                    if flipped || !(held && WALL_ON) {
                        wall_ready(width, height);
                    }
                    attest_mark(grants, 2, b"wallpaper shown");
                }
                // Nothing of theirs to show (their space closed, or nothing kept yet): one shown until now goes, and the plain field takes its place, never black (owner, 2026-12-06). Said, not silent (the Pro, 2026-11-10: the deck without its wallpaper mid-boot, nothing in the log to say why), and kept in the flash log the first time, so a device with nobody at its console says why its deck has no picture.
                _ => {
                    WALL_OWN = false;
                    let was = { WALL_FIELD }.is_some();
                    wall_field(width, height);
                    // The buffer not shown may hold a wallpaper whole from a load whose result was never taken: its record goes too, so nothing of a person whose space has closed is shown again without being read again.
                    if WALL_BACK != 0 {
                        held_drop(WALL_BACK);
                    }
                    let line: &[u8] = b"display: wallpaper: none kept yet; the plain field shown until wallgen has made one on the GPU (op 44)\n";
                    if was { console(grants, line) } else { ferros_sys::console_flash(grants, line) }
                }
            }
            return;
        }
        if LOAD_WANTED != 0 {
            LOADING = true;
            // A wallpaper on the glass stays there thru the load (2026-11-21, the Pro: the attest read the one already shown again and the screen was black for its 558 ms): the loader keeps it when the document is the same, and otherwise reads the new one into the buffer not shown, for the flip above (2026-12-11); with one buffer alone it goes in row by row, each row whole (`wall_own`).
            attest_mark(grants, 1, if WALL_ON { b"wallpaper load started; the one shown stays" } else { b"wallpaper load started" });
            let seq = (LOAD_REQ.load(Ordering::Acquire) >> 8) + 1;
            LOAD_REQ.store(seq << 8 | (WALL_ON as u64) * LOAD_SHOWN | LOAD_WANTED, Ordering::Release);
            LOAD_WANTED = 0;
            loader_bell();
        }
    }
}

/// The plain field into the wallpaper's buffer and shown: the theme's field (ferros_theme `Theme::field`, its `plane` a stop darker), every pixel, opaque (owner, 2026-12-06: "the panel never black"; a plain field in the deck's own colour while no wallpaper exists: before wallgen has made one, or with no GPU to make it on). Not a picture: the display still draws none of the person's (owner, 2026-11-11). The record of a document held is dropped first, so the next load reads one in and a display started again adopts no field as a wallpaper (`wall_adopt`). On the render thread, between loads.
fn wall_field(width: usize, height: usize) {
    unsafe {
        if WALL_BUF == 0 {
            return;
        }
        let t = ferros_sys::theme::index();
        let px = draw::opaque(ferros_sys::theme::current().field());
        wall_lock();
        held_drop(WALL_BUF);
        // SAFETY: `WALL_BUF` is a screen of pixels (its half of the region, or its place in the GPU block, `deck_layout`), and no load writes it now (between loads).
        core::slice::from_raw_parts_mut(WALL_BUF as *mut u64, width * height).fill(px);
        wall_unlock();
        WALL_FIELD = Some(t);
        wall_ready(width, height);
    }
}

/// The wallpaper is finished: publishing puts it under the canvas from now, and every phase owes the whole screen so the next frames show it.
fn wall_ready(width: usize, height: usize) {
    unsafe {
        // The buffer shown from here is whole, by a fill or a load that ended: all of it is said (ferros_sys::gpu `wrote`, nothing on a device).
        ferros_sys::gpu::wrote(WALL_BUF as *const u8, width * height * 8);
        WALL_ON = true;
        PHASE_DIRTY = [draw::Rect::full(width, height); PHASES];
        clean_reset_all();
    }
}

/// The vault as a byte source for vsf's container (`Document`): the value under `key` in a store scope, read straight into the caller's buffer (the display's heap is a DMA region outside its arc, which the kernel resolves as it does the arc since 2026-11-08) a transfer at a time (`TRANSFER`). vsf reads only what it needs: the trailer, the header and the plane's place, in small reads (64 bytes, the header, the section a step at a time), each of which was a round trip to the vault: they come from `win` instead, one of the vault's pieces (`WIN`) read whole the first time one of them falls inside it (2026-11-11: the document's opening took 25 to 52 ms of the load).
struct VaultSource {
    cap: u64,
    key: &'static [u8],
    len: u64,
    /// The piece-aligned stretch of the value small reads come from: its offset, its length, the bytes.
    win: core::cell::RefCell<(u64, usize, alloc::vec::Vec<u8>)>,
    /// The value's first and last stretches, read whole before the document opens (`wall_own`, the loader's two stretch buffers): each its offset, length and bytes. vsf's opening reads (the trailer, the header, the plane's section stepped through to its end) fall in them, so the opening is two vault calls; until 2026-11-11 each of its small reads that missed the window was a call of its own, 28 of them and 276 ms on a cold attest, each waiting for the vault's thread to get the X3.
    spans: [(u64, usize, *const u8); 2],
}

/// A small read's window (`VaultSource::win`): one of the vault's pieces (ferros_store PIECE, 64 KiB), so a fill opens one piece; a read this large or larger goes straight to the vault.
const WIN: usize = 1 << 16;

/// The transfer a vault read moves: ferros_sys::STORE_GET_MAX (1 MiB) on a kernel from 2026-11-11 on, STORE_MAX (256 KiB) on one from 2026-11-08, 4 KiB before; each refusal drops to the next for good.
static TRANSFER: AtomicU64 = AtomicU64::new(ferros_sys::STORE_GET_MAX as u64);
/// The vault calls a load made (`vault_read`), for its console line: how many, the timer ticks inside them (each store call from its start to its return: the kernel's stamp and hand-off, the wait for the vault's serving thread to be given a core, its serving, the reply's copy and the hand-back), and the longest (2026-11-11: the display waited 283 ms on a read the vault served in a fraction of that).
static VAULT_CALLS: AtomicU64 = AtomicU64::new(0);
static VAULT_CALL_TICKS: AtomicU64 = AtomicU64::new(0);
static VAULT_CALL_MAX: AtomicU64 = AtomicU64::new(0);

/// `buf.len()` bytes of the value under `key` from `offset`, a transfer a call; whether the vault gave them.
fn vault_read(cap: u64, key: &[u8], offset: u64, buf: &mut [u8]) -> bool {
    let mut at = 0;
    while at < buf.len() {
        let n = (buf.len() - at).min(TRANSFER.load(Ordering::Relaxed) as usize);
        VAULT_CALLS.fetch_add(1, Ordering::Relaxed);
        let t = now();
        let got = ferros_sys::store_get_at(cap, key, offset as usize + at, &mut buf[at..at + n]);
        let took = now() - t;
        VAULT_CALL_TICKS.fetch_add(took, Ordering::Relaxed);
        VAULT_CALL_MAX.fetch_max(took, Ordering::Relaxed);
        if got.is_none() {
            let smaller = if n > ferros_sys::STORE_MAX { ferros_sys::STORE_MAX } else { 1 << 12 };
            if n > smaller {
                TRANSFER.store(smaller as u64, Ordering::Relaxed);
                continue;
            }
            return false;
        }
        at += n;
    }
    true
}

impl vsf::container::ByteSource for VaultSource {
    fn len(&self) -> u64 {
        self.len
    }
    fn read_at(&self, offset: u64, buf: &mut [u8]) -> Result<(), vsf::container::SourceError> {
        let refused = || vsf::container::SourceError::Io("the vault refused a read".into());
        // WHY: the range is vsf's, read from the document's own bytes; past the value's end there is nothing to read, and the window's arithmetic below assumes the range inside it.
        if offset.checked_add(buf.len() as u64).is_none_or(|end| end > self.len) {
            return Err(vsf::container::SourceError::OutOfRange { offset, len: buf.len() as u64, size: self.len });
        }
        for &(at, n, bytes) in &self.spans {
            // Whether this span holds the whole range (the copy reads only inside it).
            if offset >= at && offset + buf.len() as u64 <= at + n as u64 {
                // SAFETY: the span's `n` bytes were read before the document opened and stay until the document is dropped, before the plane's reads reuse the buffers (`wall_own`).
                let span = unsafe { core::slice::from_raw_parts(bytes, n) };
                let from = (offset - at) as usize;
                buf.copy_from_slice(&span[from..from + buf.len()]);
                return Ok(());
            }
        }
        let start = offset & !(WIN as u64 - 1);
        // A large read, or one across a piece's edge: straight to the vault.
        if buf.len() >= WIN || offset + buf.len() as u64 > start + WIN as u64 {
            return if vault_read(self.cap, self.key, offset, buf) { Ok(()) } else { Err(refused()) };
        }
        let mut w = self.win.borrow_mut();
        if !(offset >= w.0 && offset + buf.len() as u64 <= w.0 + w.1 as u64) {
            // The value's last piece is shorter: the window ends with it.
            let n = (self.len - start).min(WIN as u64) as usize;
            if w.2.len() < WIN {
                w.2.resize(WIN, 0);
            }
            if !vault_read(self.cap, self.key, start, &mut w.2[..n]) {
                w.1 = 0;
                return Err(refused());
            }
            (w.0, w.1) = (start, n);
        }
        let from = (offset - w.0) as usize;
        buf.copy_from_slice(&w.2[from..from + buf.len()]);
        Ok(())
    }
}

/// The wallpaper's loader (owner, 2026-11-08: "4 seconds from attest to showing homescreen. that's real bad... should be milliseconds"): the person's wallpaper read from the vault on a thread of its own, so the deck is drawn at once and the wallpaper appears under it in the first frame after it is whole (no fade). Until then the 24 MB read held the render thread for 2.9 s, and the attest screen's call (op 42) with it. The render loop starts a load (`LOAD_REQ`: a sequence number, then what to try in the low byte) when one is wanted, and takes its result (`LOAD_DONE`: the same number, then what was found) in `wall_step`; meanwhile nothing publishes `WALL_BUF` (`WALL_ON` is false).
static LOAD_REQ: AtomicU64 = AtomicU64::new(0);
static LOAD_DONE: AtomicU64 = AtomicU64::new(0);
/// What a load tries (`LOAD_REQ`'s low byte): their own, then the one made on this device.
const LOAD_KEPT: u64 = 1;
/// Beside it: a wallpaper was on the glass when the load started (`WALL_ON`), which stays there until another is whole (`wall_own`).
const LOAD_SHOWN: u64 = 2;
/// What a load found (`LOAD_DONE`'s low byte): which (`FOUND_KIND`), and whether the buffer already held that document whole, so nothing was read (`FOUND_HELD`).
const FOUND_OWN: u64 = 1;
const FOUND_MADE: u64 = 2;
const FOUND_NONE: u64 = 3;
const FOUND_KIND: u64 = 3;
const FOUND_HELD: u64 = 4;

/// What the wallpaper's buffer holds, kept at the end of its half of the `display-sprites` region, past the screen's pixels (husky's 1344 × 2992 × 8 bytes leave 1.3 MiB there): written by the loader once a wallpaper is whole in the buffer, its mark cleared before anything makes the buffer less than one whole wallpaper. A load whose document is the one held reads nothing (`wall_own`); a display started again finds it, since the region is the same memory (`wall_adopt`).
/// `pages`: BLAKE3 of the buffer's first word in every 4 KiB, made again whenever its pixels change in place (a re-bake, a refresh): the region is ordinary memory before ferros has it (Android's, before a jump), and a page of it reused there changes its first word.
#[repr(C)]
struct WallHeld {
    mark: u64,
    /// The screen it was made for: width << 32 | height.
    size: u64,
    /// The value's length in the person's space when it was read.
    len: u64,
    /// 1 the person's own (`map.wallpaper`), 0 the one made on this device.
    own: u64,
    /// The document's content identity (its header's `hp`).
    hp: [u8; 32],
    pages: [u8; 32],
}
/// `WallHeld::mark` when the buffer holds the wallpaper it names.
const WALL_HELD_MARK: u64 = u64::from_le_bytes(*b"wallheld");

/// The record of the wallpaper buffer at `at` (`WALL_BUF` or `WALL_BACK`): at the end of the buffer's own room.
/// Until 2026-12-11 it was looked for 32 MiB past the buffer's start whatever the layer's size: right on husky, whose layer is 32 MiB, and on a smaller screen (akita's layer is 22 MiB) inside the layer after it, the ring's pixels.
fn wall_held(at: usize) -> *mut WallHeld {
    unsafe { (at + WALL_ROOM - core::mem::size_of::<WallHeld>()) as *mut WallHeld }
}

/// The sampled pages of the buffer at `at` (`WallHeld::pages`).
fn wall_pages(at: usize, width: usize, height: usize) -> [u8; 32] {
    let buf = unsafe { core::slice::from_raw_parts(at as *const u64, width * height) };
    let mut h = blake3::Hasher::new();
    for i in (0..width * height).step_by(1 << 9) {
        h.update(&buf[i].to_le_bytes());
    }
    *h.finalize().as_bytes()
}

/// The buffer at `at` no longer one whole wallpaper (a load about to write it), or no longer the one shown (a flip): the mark goes first.
fn held_drop(at: usize) {
    unsafe { core::ptr::write_volatile(&raw mut (*wall_held(at)).mark, 0) };
    core::sync::atomic::fence(Ordering::SeqCst);
}

/// The buffer holds the document `hp` whole: said in the record, the mark last. A document with no content identity (no 32-byte `hp`, or a zero one) leaves the record dropped, so it is read again each load. Under `WALL_LOCK`: a re-bake on the render thread changes the pixels the pages are sampled from.
fn held_keep(at: usize, hp: Option<[u8; 32]>, own: bool, len: u64, width: usize, height: usize) {
    let Some(hp) = hp.filter(|h| *h != [0; 32]) else { return };
    wall_lock();
    unsafe {
        let p = wall_held(at);
        core::ptr::write_volatile(p, WallHeld { mark: 0, size: (width as u64) << 32 | height as u64, len, own: own as u64, hp, pages: wall_pages(at, width, height) });
        core::sync::atomic::fence(Ordering::SeqCst);
        core::ptr::write_volatile(&raw mut (*p).mark, WALL_HELD_MARK);
    }
    wall_unlock();
}

/// The pixels changed in place, the wallpaper the same (a re-bake, a refresh): its pages sampled again. The caller holds `WALL_LOCK`.
fn held_pages_again(at: usize, width: usize, height: usize) {
    unsafe {
        if core::ptr::read_volatile(&raw const (*wall_held(at)).mark) == WALL_HELD_MARK {
            (*wall_held(at)).pages = wall_pages(at, width, height);
        }
    }
}

/// Whether the buffer at `at` holds document `hp` from value `key` whole, for this screen.
fn held_is(at: usize, hp: &[u8; 32], own: bool, len: u64, width: usize, height: usize) -> bool {
    unsafe {
        let p = &*wall_held(at);
        core::ptr::read_volatile(&p.mark) == WALL_HELD_MARK && p.size == (width as u64) << 32 | height as u64 && p.len == len && p.own == own as u64 && p.hp == *hp
    }
}

/// A display started again (`diag "restart display"`, a crash) while its person is unlocked: the wallpaper its last run left whole in the region shown at once, before the first frame, so the restart puts no black between it and itself. Only when the record is whole for this screen, its pages are as recorded (nothing reused the memory since), and the person's space still holds a value of that length under its key (their space open: a locked device shows nobody's wallpaper). The load that follows checks the document's identity (`wall_own`): the same, it is baked again from its source (`wall_refresh`, its bake was the last run's); another, that one goes in row by row. A record that fails its pages is dropped.
fn wall_adopt(grants: u64, width: usize, height: usize, log: &mut Log) {
    unsafe {
        // Either buffer may be the one the run before showed (it flipped between them); a record whole in the second makes it the one shown. Both whole is a run that ended between a load's end and its flip: the first is taken, and the load that follows reads again if the person's space holds another.
        for at in [WALL_BUF, WALL_BACK] {
            if at == 0 {
                continue;
            }
            let p = &*wall_held(at);
            if core::ptr::read_volatile(&p.mark) != WALL_HELD_MARK {
                continue;
            }
            if WALL_ON {
                held_drop(at);
                continue;
            }
            if p.size != (width as u64) << 32 | height as u64 || p.pages != wall_pages(at, width, height) {
                held_drop(at);
                log.s(b"display: the wallpaper's record from a run before does not match its buffer; dropped\n");
                log.flush();
                continue;
            }
            let key: &[u8] = if p.own == 1 { b"wallpaper" } else { b"wallpaper.made" };
            if ferros_sys::store_get(cap(grants, S_MAP_SCOPE), key, &mut []) != Some(p.len as usize) {
                continue;
            }
            if at != WALL_BUF {
                WALL_BACK = WALL_BUF;
                WALL_BUF = at;
            }
            WALL_OWN = p.own == 1;
            wall_ready(width, height);
            log.s(b"display: the wallpaper held from the run before shown at once; checked against the person's space and baked again from its source behind it\n");
            log.flush();
        }
    }
}
/// The screen's size, for the loader.
static mut LOAD_SIZE: (usize, usize) = (0, 0);
/// A load wanted and not started yet (the render loop starts it next pass): its low byte as `LOAD_REQ`'s.
static mut LOAD_WANTED: u64 = 0;
/// Whether the wallpaper shown is the person's own (`map.wallpaper`), which wallgen's made one never replaces (op 44).
static mut WALL_OWN: bool = false;
/// A load running (from its start in `wall_step` to its result taken there).
static mut LOADING: bool = false;
/// The loader's stack (its allocations are told by it, as the console worker's are) and heap: vsf's header parse and the transfer buffer, dropped after each load. Non-zero initialisers (see `ALLOC`).
static mut LOAD_STACK: [u8; 1 << 18] = [0; 1 << 18];
static mut LOAD_STACK_LO: usize = usize::MAX;
static mut LOAD_STACK_LEN: usize = 1;
static LOAD_HEAP: Bump = BUMP_NONE;
const LOAD_HEAP_BYTES: usize = 2 << 20;

/// The loader's reader (2026-11-11, owner: "2.9s for a 24MB read is embarassing"): the vault's next stretch of the plane is read on this thread while the loader turns the last into working values, so the conversion (28 ms of a 24 MB load, 2026-11-09) no longer waits between the vault's reads. A job: `READ_JOB` (the capability, the key, the offset, the length, the buffer), then `READ_REQ` a fresh sequence number; done: `READ_DONE`, the number shifted up one with whether the vault gave every byte in bit 0. It allocates nothing (`vault_read` makes only store calls), so it needs no heap of its own.
static READ_REQ: AtomicU64 = AtomicU64::new(0);
static READ_DONE: AtomicU64 = AtomicU64::new(0);
static mut READ_JOB: (u64, &'static [u8], u64, usize, usize) = (0, b"", 0, 0, 0);
static mut READ_STACK: [u8; 1 << 15] = [0; 1 << 15];
/// The reader thread started; without it a job is read on the loader's own thread, at once.
static READER_UP: AtomicBool = AtomicBool::new(false);
/// The plane's stretches: a get's largest (ferros_sys STORE_GET_MAX, 1 MiB), each a batch of sixteen of the vault's pieces. Half that until 2026-11-11: measured on the Pro, the display waited 283 ms on 48 such reads; the vault's serving thread is pinned to the X3 for a large value's read, and every request waits for that core to come round (behind the display's own render thread and the kernel's service pass), so the count of requests sets the wait as much as their bytes.
const STRETCH: usize = 1 << 20;
/// The loader's two stretches (`wall_load_kept`), each `STRETCH` bytes, read into in turn.
static mut STRETCH_BUFS: [[u8; STRETCH]; 2] = [[0; STRETCH]; 2];

extern "C" fn wall_reader(_: u64) -> ! {
    let mut seen = 0;
    loop {
        let r = READ_REQ.load(Ordering::Acquire);
        if r == seen {
            ferros_sys::wait(&READ_REQ, r, 0);
            continue;
        }
        seen = r;
        let ok = read_job();
        READ_DONE.store(r << 1 | ok as u64, Ordering::Release);
        ferros_sys::wake(&READ_DONE, 1);
    }
}

/// The posted job read now: whether the vault gave every byte.
fn read_job() -> bool {
    let (cap, key, at, buf, len) = unsafe { READ_JOB };
    // SAFETY: the loader posted `len` bytes at `buf` of a buffer it keeps, and touches none of them until the job's done word says so (`read_wait`).
    vault_read(cap, key, at, unsafe { core::slice::from_raw_parts_mut(buf as *mut u8, len) })
}

/// Post the read of `len` bytes of `key` from `at` into `buf` (on the reader thread, or here when it is not up): its sequence number.
fn read_post(cap: u64, key: &'static [u8], at: u64, buf: *mut u8, len: usize) -> u64 {
    let seq = READ_REQ.load(Ordering::Relaxed) + 1;
    unsafe { READ_JOB = (cap, key, at, buf as usize, len) };
    if READER_UP.load(Ordering::Relaxed) {
        READ_REQ.store(seq, Ordering::Release);
        ferros_sys::wake(&READ_REQ, 1);
    } else {
        READ_REQ.store(seq, Ordering::Relaxed);
        READ_DONE.store(seq << 1 | read_job() as u64, Ordering::Release);
    }
    seq
}

/// Wait for job `seq`: whether the vault gave every byte.
fn read_wait(seq: u64) -> bool {
    loop {
        let d = READ_DONE.load(Ordering::Acquire);
        if d >> 1 == seq {
            return d & 1 != 0;
        }
        ferros_sys::wait(&READ_DONE, d, 0);
    }
}

extern "C" fn wall_loader(grants: u64) -> ! {
    let (mut seen, mut bell_seen) = (0, 0);
    // The kept wallpaper the last load found (its key), which a refresh reads again; none before a load found one.
    let mut shown: &'static [u8] = b"";
    // A load just finished: its wallpaper baked again from its source if it is not exact with the bake in use (one held from a display's run before, or a brightness change during the load).
    let mut due = false;
    loop {
        let bell = LOADER_BELL.load(Ordering::Acquire);
        let r = LOAD_REQ.load(Ordering::Acquire);
        let (width, height) = unsafe { LOAD_SIZE };
        if r != seen {
            seen = r;
            let on_glass = r & LOAD_SHOWN != 0;
            let mut found = FOUND_NONE;
            for (key, kind) in [(&b"wallpaper"[..], FOUND_OWN), (&b"wallpaper.made"[..], FOUND_MADE)] {
                match wall_own(grants, width, height, key, kind == FOUND_OWN, on_glass) {
                    Got::None => continue,
                    Got::Held => found = kind | FOUND_HELD,
                    Got::Read => found = kind,
                }
                break;
            }
            shown = match found & FOUND_KIND {
                FOUND_OWN => b"wallpaper",
                FOUND_MADE => b"wallpaper.made",
                _ => b"",
            };
            LOAD_HEAP.reset();
            LOAD_DONE.store(r & !0xFF | found, Ordering::Release);
            // The render thread waits on its doorbell between passes (`BELL`).
            ring_bell();
            due = true;
            continue;
        }
        if bell != bell_seen || due {
            // The brightness settled (`loader_bell` from the render loop), or a load finished: the wallpaper baked again from its source, unless it already is with this bake.
            bell_seen = bell;
            due = false;
            if !shown.is_empty() && WALL_EXACT.load(Ordering::Acquire) != bake::generation() {
                // The buffer the last load left it in (`WALL_LOADED`): the one shown once the render loop has taken that load's result.
                let at = WALL_LOADED.load(Ordering::Acquire);
                wall_refresh(grants, width, height, shown, false, at);
                // Its rows changed in place, whether it finished or not.
                wall_lock();
                held_pages_again(at, width, height);
                wall_unlock();
                LOAD_HEAP.reset();
            }
            continue;
        }
        ferros_sys::wait(&LOADER_BELL, bell, 0);
    }
}

/// The loader's doorbell: a load posted (`wall_step`) or the brightness settled after a change (the render loop) counts it up and wakes the loader (`wall_loader`).
static LOADER_BELL: AtomicU64 = AtomicU64::new(0);
fn loader_bell() {
    LOADER_BELL.fetch_add(1, Ordering::Release);
    ferros_sys::wake(&LOADER_BELL, 1);
}

/// A load of the kept wallpaper wanted, started by `wall_step` next pass. A wallpaper on the glass stays there thru it (2026-11-21): the load reads nothing when its document is the one held (`WallHeld`), and otherwise reads the new one into the buffer not shown, which the layer then flips to (`wall_own`, `wall_step`). A read already under way is kept unless `again` (wallgen's op 44: it has just stored what that read may have missed): a display started after the person unlocked reads at once, and the attest's op 42 follows; until 2026-11-09 the second request threw the first read away and read the 24 MB again (shown at +1716 ms where one read takes about 420).
fn wall_load(again: bool) {
    unsafe {
        if LOADING && !again && LOAD_REQ.load(Ordering::Acquire) & LOAD_KEPT != 0 {
            return;
        }
        LOAD_WANTED = LOAD_KEPT;
    }
}

/// The kept wallpaper's plane in its value (`wall_open`): its samples' first byte and the byte past their last; how much of the value's start the first stretch buffer holds (read for the opening) and whether the opening's two stretches were read; their time, µs; the document's content identity (its header's `hp`), None when it carries no 32-byte one.
struct WallPlane {
    first: u64,
    end: u64,
    head: usize,
    spans_ok: bool,
    t_spans: u64,
    hp: Option<[u8; 32]>,
}

/// The kept wallpaper's document opened over the vault (`VaultSource`) and its plane located and checked against this screen (`wall_own`'s load, `wall_refresh`'s), on the loader's thread: the value's first stretch and its last read whole first, into the loader's two stretch buffers, which the plane's own reads reuse once the document is dropped here. None, with its line, when the value is not such a document.
fn wall_open(c: u64, key: &'static [u8], len: usize, width: usize, height: usize, l: &mut Log) -> Option<WallPlane> {
    let t0 = now();
    // The value's first stretch and its last, read whole before the document opens (two vault calls, the reader thread taking the first while this one reads the last), into the loader's two stretch buffers: vsf's opening reads come from them (`VaultSource::spans`). The last starts at a piece's boundary past the value's end less a stretch, so it is never longer than a stretch. A value no longer than a stretch is all in the first.
    let ptrs = unsafe { [(*(&raw mut STRETCH_BUFS))[0].as_mut_ptr(), (*(&raw mut STRETCH_BUFS))[1].as_mut_ptr()] };
    let whole = len as u64;
    // WHY the min: a value shorter than a stretch is read whole.
    let head = whole.min(STRETCH as u64) as usize;
    let tail_at = if whole > STRETCH as u64 { (whole - STRETCH as u64 + WIN as u64 - 1) & !(WIN as u64 - 1) } else { whole };
    let seq = read_post(c, key, 0, ptrs[0], head);
    // SAFETY: the second buffer is no job's; `whole - tail_at` is at most a stretch.
    let tail_ok = tail_at == whole || vault_read(c, key, tail_at, unsafe { core::slice::from_raw_parts_mut(ptrs[1], (whole - tail_at) as usize) });
    let spans_ok = read_wait(seq) && tail_ok;
    let spans = if spans_ok { [(0, head, ptrs[0] as *const u8), (tail_at, (whole - tail_at) as usize, ptrs[1] as *const u8)] } else { [(0, 0, ptrs[0] as *const u8); 2] };
    let t_spans = crate::us_since(t0);
    let doc = match vsf::container::Document::open(VaultSource { cap: c, key, len: len as u64, win: core::cell::RefCell::new((0, 0, alloc::vec::Vec::new())), spans }) {
        Ok(d) => d,
        Err(e) => {
            // What vsf refused, and where: until 2026-11-08 the error was dropped, and the made wallpaper (24 MB, written whole by wallgen) was refused with no word why.
            l.s(b"display: the person's ");
            l.s(key);
            l.s(b" (");
            l.dec(len as u64);
            l.s(b" B) is not a VSF document the display can open: ");
            let why = alloc::format!("{e}");
            l.s(&why.as_bytes()[..why.len().min(160)]);
            l.s(b"; theirs from the seed shows\n");
            l.flush();
            return None;
        }
    };
    let span = doc.entries().iter().find(|e| e.name.starts_with("plane.")).and_then(|e| doc.packed(e, "samples").ok().flatten());
    let n = width * height;
    // The plane's bytes: two a sample, big-endian (vsf's bit packing), three planes of the screen. WHY the length too: the document is the vault's, and with exactly 6 × n bytes every sample lands in one of the three planes, inside `WALL_BUF`.
    let Some(span) = span.filter(|s| s.bit_depth == 16 && s.shape[..] == [3, height, width] && s.data_len == (6 * n) as u64) else {
        l.s(b"display: the person's own wallpaper is not one 16-bit plane of this screen's size; theirs from the seed shows\n");
        l.flush();
        return None;
    };
    let hp = match &doc.header().provenance_hash {
        vsf::types::VsfType::hp(h) => <[u8; 32]>::try_from(&h[..]).ok(),
        _ => None,
    };
    // The document is done with: its source's spans are the stretch buffers the plane's reads now reuse.
    drop(doc);
    Some(WallPlane { first: span.data_offset, end: span.data_offset + span.data_len, head, spans_ok, t_spans, hp })
}

/// What a load of one value did (`wall_own`).
enum Got {
    /// No such document of this screen's size (or it could not be read whole).
    None,
    /// The buffer already held this document whole (`WallHeld`): nothing read.
    Held,
    /// Read into the buffer.
    Read,
}

/// The person's own wallpaper (`map.wallpaper` in their space: a VSF visual, one plane of VSF RGB gamma2tanh codes at 16 bits, planar [3, height, width], as tools/wallpaper and tools/screencap write one), or the one made on this device (`map.wallpaper.made`), into `WALL_BUF`. On the loader's thread (`wall_loader`). vsf's container locates the plane over the vault (`wall_open`), and the document's content identity (`hp`) is compared with the one the buffer holds whole (`WallHeld`): the same, nothing is read (2026-11-21, the Pro: a boot that unlocked the identity loaded the wallpaper at start, and the attest's op 42 read the same 24 MB again with the screen black for its 558 ms).
/// Otherwise it is read into the buffer not shown (`WALL_BACK`, 2026-12-11), the plane from its first byte to its last as below, and the render loop flips the layer to it (`wall_step`): what is on the glass stays whole until the frame that shows the new one whole. `WALL_LOADED` says which buffer the wallpaper lies in, read or held.
/// With one buffer alone (no GPU block) and a wallpaper on the glass (`shown`), the new one goes in row by row in place (`wall_refresh` replacing), each row whole and baked before it goes in, so every pixel is the old wallpaper's or the new one's and never none. Into a buffer nothing shows the plane is read from its first byte to its last, a transfer at a time at the transfer's own boundaries in the value (so the vault opens each of its pieces once, sixteen at a time on a kernel from 2026-11-11), and each code put in its pixel's lane as it arrives (the three planes one after another, red setting each pixel opaque), the whole baked in place once the plane is in (`wall_bake_rows`).
fn wall_own(grants: u64, width: usize, height: usize, key: &'static [u8], own: bool, shown: bool) -> Got {
    let c = cap(grants, S_MAP_SCOPE);
    let Some(len) = ferros_sys::store_get(c, key, &mut []) else { return Got::None };
    let t0 = now();
    let (calls0, call_t0) = (VAULT_CALLS.load(Ordering::Relaxed), VAULT_CALL_TICKS.load(Ordering::Relaxed));
    VAULT_CALL_MAX.store(0, Ordering::Relaxed);
    let mut l = Log { grants, buf: [0; 256], n: 0 };
    let Some(WallPlane { first, end, head, spans_ok, t_spans, hp }) = wall_open(c, key, len, width, height, &mut l) else { return Got::None };
    unsafe { WALL_PLANE = (len as u64, first) };
    let t_open = crate::us_since(t0);
    // The two buffers as they are for this load: the render loop swaps them only between a load's result and the next load's start.
    let (front, back) = unsafe { (WALL_BUF, WALL_BACK) };
    // Held whole already: by the one shown, or by the other (a load whose result the render loop did not take, a newer one wanted: the flip is all that is left to do).
    for at in [front, back] {
        if at != 0 && hp.is_some_and(|h| held_is(at, &h, own, len as u64, width, height)) {
            WALL_LOADED.store(at, Ordering::Release);
            l.s(b"display: the person's ");
            l.s(key);
            l.s(if at == front { b" is the document the display holds (its hp the same): not read again; opened in " } else { b" is the document the buffer not shown holds (its hp the same): not read again, the layer flips to it; opened in " });
            l.dec(t_open / 1000);
            l.s(b" ms\n");
            l.flush();
            return Got::Held;
        }
    }
    // Where it is read to: the buffer nothing shows when there are two, else the one buffer.
    let into = if back != 0 { back } else { front };
    held_drop(into);
    if back == 0 && shown {
        let ok = wall_refresh(grants, width, height, key, true, into);
        if ok {
            held_keep(into, hp, own, len as u64, width, height);
            WALL_LOADED.store(into, Ordering::Release);
        }
        return if ok { Got::Read } else { Got::None };
    }
    let n = width * height;
    let ptrs = unsafe { [(*(&raw mut STRETCH_BUFS))[0].as_mut_ptr(), (*(&raw mut STRETCH_BUFS))[1].as_mut_ptr()] };
    // Each code into its pixel's lane as it comes (the planes one after another, red setting the pixel opaque), and the whole baked in place once the plane is in (`wall_bake_rows`).
    let buf = unsafe { core::slice::from_raw_parts_mut(into as *mut u64, n) };
    // Stretches of a MiB at their own boundaries in the value (sixteen of the vault's pieces, opened as one batch; on an older kernel `vault_read` moves one in its own smaller calls, still at piece boundaries), two buffers: the reader thread fills one (`read_post`) while this thread converts the other.
    // The two stretches are statics, not the loader's arena (2026-11-11, the Pro: "memory allocation of 524288 bytes failed" at start, the 2 MiB arena already holding ~1.87 MiB of the document's reading): one load at a time uses them (`LOADING`).
    // To the next stretch boundary of the value, or the plane's end.
    let next_to = |at: u64| ((at / STRETCH as u64 + 1) * STRETCH as u64).min(end);
    // The plane's first stretch is already in the first buffer (read for the opening, at the value's own offsets): converted from there, not read again.
    let first_held = spans_ok && next_to(first) <= head as u64;
    // The sample being filled (all three planes in a row), and a byte carried over a stretch's edge (a plane starting at an odd offset of the value).
    let (mut s, mut carry): (usize, Option<u8>) = (0, None);
    let mut at = first;
    let (mut t_wait, mut t_conv) = (0u64, 0u64);
    let t_reads = now();
    let mut seq = if first_held { 0 } else { read_post(c, key, at, ptrs[0], (next_to(at) - at) as usize) };
    let mut k = 0;
    while at < end {
        let to = next_to(at);
        let held = k == 0 && first_held;
        let t = now();
        if !held && !read_wait(seq) {
            l.s(b"display: the person's own wallpaper could not be read whole; theirs from the seed shows\n");
            l.flush();
            return Got::None;
        }
        t_wait += now() - t;
        // The next stretch into the other buffer while this one becomes working values.
        if to < end {
            seq = read_post(c, key, to, ptrs[(k + 1) & 1], (next_to(to) - to) as usize);
        }
        // SAFETY: the job just waited for filled these `to - at` bytes and is done (or, the first stretch held, the opening's read put them at the value's own offsets in the first buffer); the job posted after it writes only the other buffer, and this one is not posted again until it has been converted.
        let bytes = unsafe { core::slice::from_raw_parts((ptrs[k & 1] as *const u8).add(if held { at as usize } else { 0 }), (to - at) as usize) };
        let t = now();
        let mut i = 0;
        if let Some(hi) = carry.take() {
            wall_sample(buf, n, s, u16::from_be_bytes([hi, bytes[0]]));
            s += 1;
            i = 1;
        }
        // The pairs whole in this transfer, run by run within one plane, each code into its pixel's lane as it is (big-endian in the value).
        while i + 1 < bytes.len() {
            let (plane, p0) = (s / n, s % n);
            let run = ((bytes.len() - i) >> 1).min(n - p0);
            let codes = bytes[i..i + 2 * run].chunks_exact(2).map(|b| u16::from_be_bytes([b[0], b[1]]) as u64);
            let px = &mut buf[p0..p0 + run];
            match plane {
                0 => px.iter_mut().zip(codes).for_each(|(p, v)| *p = 0xFFFF << 48 | v),
                _ => px.iter_mut().zip(codes).for_each(|(p, v)| *p |= v << (16 * plane)),
            }
            s += run;
            i += 2 * run;
        }
        if i < bytes.len() {
            carry = Some(bytes[i]);
        }
        t_conv += now() - t;
        at = to;
        k += 1;
    }
    let t_plane = now() - t_reads;
    // Baked whole, here on the loader's thread, before the render loop shows it (`wall_ready`).
    let t_bake = now();
    let g = bake::generation();
    wall_bake_rows(into, width, height, 0, height);
    // Exact with the bake in use, unless a brightness change came while it baked (the render thread does not bake a wallpaper still loading): then a refresh reads it again (`wall_refresh`).
    WALL_EXACT.store(if bake::generation() == g { g } else { 0 }, Ordering::Release);
    t_conv += now() - t_bake;
    // Measuring (owner, 2026-11-08: "the unlock process took way too long"): the whole load over the vault, and where it went.
    let ms = |t: u64| t * 1000 / freq();
    let total = crate::us_since(t0);
    l.s(b"display: the person's ");
    l.s(key);
    l.s(b" loaded in ");
    l.dec(total / 1000);
    l.s(b" ms (");
    l.dec(len as u64 / total);
    l.s(b" MB/s): opening the document ");
    l.dec(t_open / 1000);
    l.s(b" ms (its ends ");
    l.dec(t_spans / 1000);
    l.s(b"), the plane ");
    l.dec(ms(t_plane));
    l.s(b" ms (waiting on the vault ");
    l.dec(ms(t_wait));
    l.s(b" ms, the codes ");
    l.dec(ms(t_conv));
    l.s(b" ms beside its reads); ");
    l.dec(VAULT_CALLS.load(Ordering::Relaxed) - calls0);
    l.s(b" calls of up to ");
    l.dec(TRANSFER.load(Ordering::Relaxed) >> 10);
    l.s(b" KiB, ");
    l.dec(ms(VAULT_CALL_TICKS.load(Ordering::Relaxed) - call_t0));
    l.s(b" ms in them, longest ");
    l.dec(VAULT_CALL_MAX.load(Ordering::Relaxed) * 1_000_000 / freq());
    l.s(b" us\n");
    l.flush();
    held_keep(into, hp, own, len as u64, width, height);
    WALL_LOADED.store(into, Ordering::Release);
    Got::Read
}

/// The present before and after the bake, measured once at start on the render thread's core (development builds; COMPOSITOR.md "Baked", the owner's "measure"): 64 rows of the screen's width, warm in the caches, each kernel over them eight times and the fastest pass kept, in the core's own cycles (`pmu::cycles`) a pixel:
/// - before: the old present on working values (light by Lambert's tanh, the ODT, the code, the old dither and pack, `sixteen_canvas`), what every pixel paid every frame until 2026-11-12;
/// - after: the present on baked values (the dither and the pack, `present16`);
/// - the owner's root first, on light-like values: `fsqrt`, and the estimate with one Newton step (`present_sqrt16`);
/// - the bake itself (`bake16`), what an image or a surface that is not baked pays once per bake or per frame.
fn present_bench(width: usize, log: &mut Log) {
    let (rows, w) = (1usize << 6, width & !15);
    let n = rows * width;
    let mut src = alloc::vec![0u64; n];
    // Black, white, mid greys and random channels to 4× white, as the GPU driver's check of the present kernel has them.
    let mut rng = 0x2545_F491_4F6C_DD1Du64;
    for (i, p) in src.iter_mut().enumerate() {
        rng ^= rng << 13;
        rng ^= rng >> 7;
        rng ^= rng << 17;
        *p = match i % 11 {
            0 => 0,
            1 => 0x4000 | 0x4000 << 16 | 0x4000 << 32,
            2 => 0x2000 | 0x2000 << 16 | 0x2000 << 32,
            _ => rng & 0x0000_FFFF_FFFF_FFFF,
        };
    }
    let mut baked = src.clone();
    let mut out = alloc::vec![0u32; width];
    let b = bake::now();
    let cm = neon::Chans::new(7);
    let best = |f: &mut dyn FnMut()| -> u64 {
        (0..8)
            .map(|_| {
                let c0 = ferros_sys::pmu::cycles();
                f();
                ferros_sys::pmu::cycles() - c0
            })
            .min()
            .unwrap_or(0)
    };
    // Cycles a pixel, in hundredths.
    let per = |c: u64| c * 100 / (rows * w) as u64;
    let bake_c = best(&mut || {
        baked.copy_from_slice(&src);
        for y in 0..rows {
            b.working_row(&mut baked[y * width..y * width + w]);
        }
    });
    // The light-like values for the root: each baked code squared (Q16).
    let light: alloc::vec::Vec<u64> = baked.iter().map(|&p| (0..3).fold(p & 0xFFFF << 48, |a, c| a | ((p >> (16 * c) & 0xFFFF) * (p >> (16 * c) & 0xFFFF) >> 16) << (16 * c))).collect();
    // The present's sets now (present.rs): the room's roll-off, matrix and code tables, for the old present too.
    let pr = present::now();
    let before = best(&mut || unsafe {
        for y in 0..rows {
            let th = neon::thresholds(y, 0, &BAYER, &TEMPORAL_RANK);
            let thv = crate::simd::vld1q_u8(th.as_ptr());
            for x in (0..w).step_by(16) {
                neon::sixteen_canvas(&pr.room.odt, src.as_ptr().add(y * width + x), out.as_mut_ptr().add(x), thv);
            }
        }
    });
    // The present since 2026-12-04 (present.rs): the canvas's g2t codes (`baked`, the identity bake's) thru the light tables, the matrix, the code, the dither and the pack; then with every other pixel an absolute window's (both matrices, the pixels' tables by pixel).
    let mut panel = [0u64; 16];
    let mut stage = |abs: u32| {
        best(&mut || unsafe {
            for y in 0..rows {
                let (t0, t1) = neon::row_thresholds(y, 0);
                for x in (0..w).step_by(16) {
                    present::panel16(&pr, baked.as_ptr().add(y * width + x), panel.as_mut_ptr(), abs);
                    neon::present16(panel.as_ptr(), out.as_mut_ptr().add(x), t0, t1, cm);
                }
            }
        })
    };
    let (stage_room, stage_abs) = (stage(0), stage(0x5555));
    let after = best(&mut || unsafe {
        for y in 0..rows {
            let (t0, t1) = neon::row_thresholds(y, 0);
            for x in (0..w).step_by(16) {
                neon::present16(baked.as_ptr().add(y * width + x), out.as_mut_ptr().add(x), t0, t1, cm);
            }
        }
    });
    let mut root = |newton: bool| {
        best(&mut || unsafe {
            for y in 0..rows {
                let (t0, t1) = neon::row_thresholds(y, 0);
                for x in (0..w).step_by(16) {
                    neon::present_sqrt16(light.as_ptr().add(y * width + x), out.as_mut_ptr().add(x), t0, t1, cm, newton);
                }
            }
        })
    };
    let (fsqrt, rsqrte) = (root(false), root(true));
    let dec2 = |log: &mut Log, v: u64| {
        log.dec(v / 100);
        log.s(b".");
        log.s(&[b'0' + (v / 10 % 10) as u8, b'0' + (v % 10) as u8]);
    };
    log.s(b"display: present bench (64 rows warm, cycles a pixel): before (light, ODT, code, dither, pack) ");
    dec2(log, per(before));
    log.s(b", after (dither, pack) ");
    dec2(log, per(after));
    log.s(b"; with a root first, fsqrt ");
    dec2(log, per(fsqrt));
    log.s(b", rsqrte and a Newton step ");
    dec2(log, per(rsqrte));
    log.s(b"; the bake ");
    dec2(log, per(bake_c));
    log.s(b"\n");
    log.flush();
    log.s(b"display: present stage bench (cycles a pixel): tables, matrix, code, dither, pack ");
    dec2(log, per(stage_room));
    log.s(b", half the pixels absolute ");
    dec2(log, per(stage_abs));
    log.s(b"\n");
    log.flush();
}

/// B+'s compose measured once at start beside the present's bench (DISPLAY-SCROLL.md section 5, "Bench before building"): the `under` walk of two layers (the content over the noise) and three (the chrome, the content, the noise) on baked pixels in NEON (`neon::under_walk8`), 64 rows of the screen's width warm in the caches, each eight times and the fastest kept, in the core's own cycles a pixel; then each with the present after it (`present_app16`), the whole of B+'s per-pixel work.
/// The layers are made to be like Photon's: the content a quarter see-through, a quarter opaque and half partly covered (text's edges), the chrome see-through but an eighth, the noise opaque.
/// Every walk is checked against the scalar walk (`under_pm`, as `fold` does Normal), and the count of pixels that differ is said with the numbers (0 is the bar).
fn under_bench(width: usize, log: &mut Log) {
    let (rows, w) = (1usize << 6, width & !15);
    let n = rows * width;
    let mut rng = 0x9E37_79B9_7F4A_7C15u64;
    let mut next = || {
        rng ^= rng << 13;
        rng ^= rng >> 7;
        rng ^= rng << 17;
        rng
    };
    // A baked pixel of transparency t (Q14; 16384 see-through) with premultiplied channels: each at most the covered part of the top code.
    let px = |r: u64, t: u64| -> u64 {
        if t == 16384 {
            return 1 << 63 | (r & 0xFFFF_FFFF_FFFF);
        }
        let cover = 16384 - t;
        let ch = |sh: u32| ((r >> sh & 0xFFFF) * cover >> 14) << sh;
        ch(0) | ch(16) | ch(32) | t << 49
    };
    let mut chrome = alloc::vec![0u64; n];
    let mut content = alloc::vec![0u64; n];
    let mut noise = alloc::vec![0u64; n];
    for i in 0..n {
        let (a, b, c) = (next(), next(), next());
        chrome[i] = if a >> 61 == 0 { px(a, b >> 50) } else { px(a, 16384) };
        content[i] = match b >> 62 {
            0 => px(b, 16384),
            1 => px(b, 0),
            _ => px(b, c >> 50),
        };
        noise[i] = px(c, 0);
    }
    let mut out = alloc::vec![0u64; n];
    let mut row = alloc::vec![0u32; width];
    let cm = neon::Chans::new(7);
    let best = |f: &mut dyn FnMut()| -> u64 {
        (0..8)
            .map(|_| {
                let c0 = ferros_sys::pmu::cycles();
                f();
                ferros_sys::pmu::cycles() - c0
            })
            .min()
            .unwrap_or(0)
    };
    let per = |c: u64| c * 100 / (rows * w) as u64;
    // The scalar walk, front to back, as `fold` does Normal.
    let reference = |ls: &[&[u64]], i: usize| -> u64 {
        let take = |p: u64| (if p >> 63 != 0 { 0 } else { p & 0xFFFF_FFFF_FFFF }, trans(p));
        let (mut acc, mut t) = take(ls[0][i]);
        for l in &ls[1..] {
            let (c, lt) = take(l[i]);
            (acc, t) = under_pm(acc, t, c, lt);
        }
        acc | t << 49
    };
    let mut walk = |ls: &[&[u64]], present: bool| -> (u64, u64) {
        let c = best(&mut || unsafe {
            for y in 0..rows {
                let (t0, t1) = neon::row_thresholds_at(y, 0, 0);
                for x in (0..w).step_by(16) {
                    let i = y * width + x;
                    for h in [0usize, 8] {
                        match ls.len() {
                            2 => neon::under_walk8::<2>(&[ls[0].as_ptr().add(i + h), ls[1].as_ptr().add(i + h)], out.as_mut_ptr().add(i + h)),
                            _ => neon::under_walk8::<3>(&[ls[0].as_ptr().add(i + h), ls[1].as_ptr().add(i + h), ls[2].as_ptr().add(i + h)], out.as_mut_ptr().add(i + h)),
                        }
                    }
                    if present {
                        neon::present_app16(out.as_ptr().add(i), row.as_mut_ptr().add(x), t0, t1, cm);
                    }
                }
            }
        });
        let wrong = (0..rows).flat_map(|y| (0..w).map(move |x| y * width + x)).filter(|&i| out[i] != reference(ls, i)).count() as u64;
        (c, wrong)
    };
    let (two, two_wrong) = walk(&[&content, &noise], false);
    let (three, three_wrong) = walk(&[&chrome, &content, &noise], false);
    let (two_p, _) = walk(&[&content, &noise], true);
    let (three_p, _) = walk(&[&chrome, &content, &noise], true);
    let dec2 = |log: &mut Log, v: u64| {
        log.dec(v / 100);
        log.s(b".");
        log.s(&[b'0' + (v / 10 % 10) as u8, b'0' + (v % 10) as u8]);
    };
    log.s(b"display: under bench (B+, 64 rows warm, cycles a pixel): two layers ");
    dec2(log, per(two));
    log.s(b", three ");
    dec2(log, per(three));
    log.s(b"; with the present after, two ");
    dec2(log, per(two_p));
    log.s(b", three ");
    dec2(log, per(three_p));
    log.s(b"; pixels unlike the scalar walk A#");
    log.dec(two_wrong + three_wrong);
    log.s(b"\n");
    log.flush();
}

/// Sample `s` of the three planes (each `n` pixels) into its pixel's lane as the code it is: the first plane sets the pixel opaque with its red, the others add theirs.
#[inline(always)]
fn wall_sample(buf: &mut [u64], n: usize, s: usize, code: u16) {
    let (plane, p) = (s / n, s % n);
    buf[p] = if plane == 0 { 0xFFFF << 48 | code as u64 } else { buf[p] | (code as u64) << (16 * plane) };
}

/// Rows `y0..y1` of the wallpaper in the buffer at `at`, each pixel's three g2t codes in its lanes as the loader put them, baked in place (bake.rs `codes_in_place`), on the loader's thread as a load finishes.
/// The wallpaper keeps no copy of its codes (a copy in the display's heap, 15 MiB on akita and 23 on husky, was tried first and dropped: the arc pool is tight, and on the 8a that day wallgen was refused for room with or without it): a brightness change bakes it again from what it holds at once (`wall_rebake_rows`), then from its source in the vault once the brightness settles (`wall_refresh`).
fn wall_bake_rows(at: usize, width: usize, height: usize, y0: usize, y1: usize) {
    let buf = unsafe { core::slice::from_raw_parts_mut(at as *mut u64, width * height) };
    let b = bake::now();
    for y in y0..y1 {
        b.codes_in_place(&mut buf[y * width..(y + 1) * width]);
    }
}

/// The unbake's root table's steps (`Bake::unbake_tables`).
const UNBAKE_V: usize = 1 << 12;

/// The bake generation every row of the wallpaper was baked with from its source (a load's, or a whole refresh's); 0 when they are not all one bake's from the source. A brightness change moves the generation past it, and the loader reads the source again once the brightness settles (`wall_refresh`).
static WALL_EXACT: AtomicU32 = AtomicU32::new(0);
/// Counts each refresh finished: the render loop publishes every phase again (`wall_step`).
static WALL_FRESH: AtomicU64 = AtomicU64::new(0);
static mut WALL_FRESH_SEEN: u64 = 0;
/// The wallpaper's rows between a refresh's writes (`wall_refresh`, a row at a time) and a brightness change on the render thread (`bake::set` and the re-bake from the codes, `rebake`): 0 free, 1 held, 2 held with a waiter. A refresh's row goes in only under it and only if the bake it was made with is still the one in use, so every row the re-bake undoes was made with the bake it undoes with.
static WALL_LOCK: AtomicU64 = AtomicU64::new(0);

fn wall_lock() {
    if WALL_LOCK.compare_exchange(0, 1, Ordering::Acquire, Ordering::Relaxed).is_ok() {
        return;
    }
    while WALL_LOCK.swap(2, Ordering::Acquire) != 0 {
        ferros_sys::wait(&WALL_LOCK, 2, 0);
    }
}

fn wall_unlock() {
    if WALL_LOCK.swap(0, Ordering::Release) == 2 {
        ferros_sys::wake(&WALL_LOCK, 1);
    }
}

/// The kept wallpaper's value as the last load found it (`wall_own`): its length, and its plane's first byte in it. The loader's.
static mut WALL_PLANE: (u64, u64) = (0, 0);
/// Refreshes superseded (a brightness change or a load before they finished), said with the next one that finishes.
static mut WALL_SUPERSEDED: u64 = 0;

/// A refresh's row, baked before it goes into the wallpaper (husky's 1344, the widest screen, fits).
static mut WALL_ROW: [u64; 1 << 11] = [0; 1 << 11];

/// The wallpaper baked again from its source, the plane in the vault, with the bake in use (owner, 2026-11-12, on the 8a: "The moment you adjust the brightness on the 8a it bands terribly bad"). On the loader's thread, once the brightness has settled after a change (`loader_bell`), or after a load that left it not exact.
/// Why: a brightness change re-bakes the wallpaper from its own codes (`wall_rebake_rows`) at once, so it changes with everything else, but that is a round trip thru a bake that lost what it lost (a dim bake keeps far fewer steps of a smooth gradient than the source has), and each change starts from the last one's result. Measured on the 8a before this: brightness 0 to 128 and back moved 97 % of a smooth stretch of the wallpaper, 46 g2t codes darker on average, and halved its distinct values. The source is wallgen's (or the person's own), kept in the vault in VSF RGB; no copy of it is held (the arc pool has no 15 to 23 MiB to spare).
/// How: band by band of rows (as many as three planes' rows fill the loader's two stretch buffers: 323 on akita, 260 on husky), each band's three plane stretches read, each row made from its samples and baked in `WALL_ROW` (`Bake::codes_in_place`), then copied in under `WALL_LOCK` if the bake in use is still the one it was made with. Any brightness change meanwhile, or a load wanted, ends it: the rows done stay (the re-bake carries them), and the next settling starts it again. A whole pass marks the wallpaper exact (`WALL_EXACT`) and has every phase published again (`WALL_FRESH`). Whether it finished.
/// `replace`: another wallpaper put in place of the one on the glass (`wall_own`, a load with one shown, 2026-11-21), the same way, so every row on the glass stays one wallpaper's or the other's, whole and baked, and none goes black; a brightness change then bakes the row again with the new bake and goes on (the render thread re-bakes the rows already in from their codes, as it does any shown wallpaper's), and only a failed read ends it. The result's `wall_ready` publishes it whole.
fn wall_refresh(grants: u64, width: usize, height: usize, key: &'static [u8], replace: bool, into: usize) -> bool {
    let c = cap(grants, S_MAP_SCOPE);
    let t0 = now();
    let (g, req) = (bake::generation(), LOAD_REQ.load(Ordering::Acquire));
    let mut l = Log { grants, buf: [0; 256], n: 0 };
    // Where a replacement's time goes, for its line (owner, 2026-12-11, of the 535 ms the Pro took to put the person's wallpaper in after attest: "if we have a key the moment the user presses attest, xchacha ain't that slow, is it?"): the vault's calls, the rows made from their samples and baked, and the rows put in under the lock, in timer ticks.
    let (calls0, call_t0) = (VAULT_CALLS.load(Ordering::Relaxed), VAULT_CALL_TICKS.load(Ordering::Relaxed));
    if replace {
        VAULT_CALL_MAX.store(0, Ordering::Relaxed);
    }
    let (mut t_made, mut t_put) = (0u64, 0u64);
    // The plane where the load found it (`WALL_PLANE`), so a start costs no opening: one started after every step of a drag, and superseded by the next, reads at most one plane's band. A value of another length (its document written again since) is opened again.
    let (len0, mut first) = unsafe { WALL_PLANE };
    let Some(len) = ferros_sys::store_get(c, key, &mut []) else { return false };
    if len as u64 != len0 {
        let Some(p) = wall_open(c, key, len, width, height, &mut l) else { return false };
        first = p.first;
        unsafe { WALL_PLANE = (len as u64, first) };
    }
    let n = width * height;
    // The two stretch buffers as one area (they are one static, back to back): a band's three planes, each `band` rows of 16-bit samples.
    let area = unsafe { core::slice::from_raw_parts_mut((&raw mut STRETCH_BUFS) as *mut u8, 2 * STRETCH) };
    let band = 2 * STRETCH / (6 * width);
    // The buffer whose rows are rewritten (`into`): the one the last load left the wallpaper in, or, replacing, the one buffer there is.
    let buf = unsafe { core::slice::from_raw_parts_mut(into as *mut u64, n) };
    let row = unsafe { &mut (&mut *(&raw mut WALL_ROW))[..width] };
    // Superseded: a brightness change since it began (the next settling starts it again with that bake), or a load wanted (it reads the plane whole). A replacement is never superseded: it runs inside a load, and stopping it would leave two wallpapers on the glass.
    let gone = || !replace && (bake::generation() != g || LOAD_REQ.load(Ordering::Acquire) != req);
    let mut y = 0;
    while y < height {
        // WHY the min: the last band is what is left of the screen.
        let y1 = (y + band).min(height);
        for p in 0..3 {
            if gone() {
                unsafe { WALL_SUPERSEDED += 1 };
                return false;
            }
            let at = first + 2 * (p * n + y * width) as u64;
            if !vault_read(c, key, at, &mut area[2 * p * band * width..2 * (p * band + y1 - y) * width]) {
                l.s(if replace { b"display: the new wallpaper could not be read whole; the one shown goes\n" } else { b"display: the wallpaper could not be read again after a brightness change; it stays baked from its codes\n" });
                l.flush();
                return false;
            }
        }
        for yy in y..y1 {
            let o = 2 * (yy - y) * width;
            loop {
                // The bake this row is made with: its generation first, then the bake (`bake::set` publishes the bake before the generation moves, so a generation read is never newer than the bake read after it).
                let gy = bake::generation();
                let b = bake::now();
                let t = now();
                for (x, px) in row.iter_mut().enumerate() {
                    let s = |p: usize| {
                        let i = 2 * p * band * width + o + 2 * x;
                        u16::from_be_bytes([area[i], area[i + 1]]) as u64
                    };
                    *px = 0xFFFF << 48 | s(0) | s(1) << 16 | s(2) << 32;
                }
                b.codes_in_place(row);
                let t_baked = now();
                wall_lock();
                // The bake checked under the lock, which the render thread holds from its `bake::set` to the end of its re-bake: a row made with a bake that was replaced meanwhile never goes in.
                let same = bake::generation() == if replace { gy } else { g };
                if same {
                    buf[yy * width..(yy + 1) * width].copy_from_slice(row);
                }
                wall_unlock();
                t_made += t_baked - t;
                t_put += now() - t_baked;
                if same {
                    break;
                }
                if !replace {
                    unsafe { WALL_SUPERSEDED += 1 };
                    return false;
                }
            }
        }
        y = y1;
    }
    // Exact when no brightness change came during it (a replacement's rows in before one were re-baked from their codes: the next settling reads them again).
    WALL_EXACT.store(if bake::generation() == g { g } else { 0 }, Ordering::Release);
    if replace {
        l.s(b"display: the person's ");
        l.s(key);
        l.s(b" put in place of the one shown, row by row, in ");
        l.dec(crate::us_since(t0) / 1000);
        l.s(b" ms: ");
        l.dec(VAULT_CALLS.load(Ordering::Relaxed) - calls0);
        l.s(b" vault calls, ");
        l.dec((VAULT_CALL_TICKS.load(Ordering::Relaxed) - call_t0) * 1000 / freq());
        l.s(b" ms in them (the longest ");
        l.dec(VAULT_CALL_MAX.load(Ordering::Relaxed) * 1_000_000 / freq());
        l.s(b" us); the rows made and baked ");
        l.dec(t_made * 1000 / freq());
        l.s(b" ms, put in under the lock ");
        l.dec(t_put * 1000 / freq());
        l.s(b" ms\n");
        l.flush();
        return true;
    }
    WALL_FRESH.fetch_add(1, Ordering::Release);
    ring_bell();
    l.s(b"display: wallpaper baked again from its source (");
    l.s(key);
    l.s(b") in ");
    l.dec(crate::us_since(t0) / 1000);
    l.s(b" ms, ");
    l.dec(unsafe { core::mem::replace(&mut *(&raw mut WALL_SUPERSEDED), 0) });
    l.s(b" superseded before it\n");
    l.flush();
    true
}

/// Whether the helm has been drawn (it shows nothing that changes; drawn once, at the first pass).
static mut HELM_DRAWN: bool = false;
/// The helm's light (the bottom corners' two buttons; owner, 2026-11-09: light them up), deck [0] and back [1]: the level a client last reported (op 54, Q16: a finger landed, how far its swipe has come, acted), and the level drawn, which follows a rise at once and halves what is left of a fall each render pass, so a release fades out by frames and never by a timer.
static HELM_TARGET: [AtomicU32; 2] = [AtomicU32::new(0), AtomicU32::new(0)];
static mut HELM_LEVEL: [f32; 2] = [0.0; 2];
/// How far the helm's marks are put away (op 54 corner 10, Q16; owner, 2026-11-18, via ferros-52: while an item is dragged on the deck its drop targets grow out of the bottom corners): the map's level a shown frame, on its own spring, so the marks fade as the targets grow and come back as they shrink, C¹ with them. 0 the helm as ever.
static HELM_HIDE: AtomicU32 = AtomicU32::new(0);
static mut HELM_HIDE_DRAWN: u32 = 0;
/// The Deck button as the deck's summary (op 66, docs/NOTIFY.md "The Deck button"; owner, 2026-11-12: "if anything on the deck has changed state, specifically 400nm notifications, we change the deck circle in the helm and then the user knows to go to the deck", then "So ideally the deck circle shows the latest item icon preview and shows the violet ring?"): the latest note's source's icon in bits 16-23 (0 none), how many wait in the deck's resting view below (0: the plain Deck mark), and the ring's glow in bits 24-31 (ferros_glow's state byte: 4 for you, 400 nm; 6 a question, 703 nm, the system waiting on the person, docs/NOTIFY.md "System questions"; 0 from a map before it: for you). As the map last sent it, and as last drawn.
static HELM_NOTE: AtomicU32 = AtomicU32::new(0);
static mut HELM_NOTE_DRAWN: u32 = 0;

/// The note's colour as the helm draws it (fluor's darkness, straight), its glow's peak (0 to 1) and its reach divisor, for `count` waiting: a for-you circle's on the deck (`state_glow`: ferros_glow 400 nm at the theme's ring light), or a question's, the same glow at 703 nm (`glow`, ferros_glow's state byte). None for a theme with no glow.
fn note_ink(glow: u8, count: u16) -> Option<(u64, f32, i64)> {
    let cir = Circle { glow, count, ..NO_CIRCLE };
    let (colour, peak, frac, _) = state_glow(&cir, ferros_sys::theme::current())?;
    // The colour's 8-bit gamma 2 codes as working values (white at Q14).
    let w8 = |c: u32| (c & 0xFF) as f32 * (16384.0 / 255.0);
    Some((g2t_colour((w8(colour >> 16), w8(colour >> 8), w8(colour))), peak as f32 * (1.0 / 255.0), frac))
}

/// The Deck button's note (`HELM_NOTE`) into the bars' bottom rows (`bar`, `bot` rows of `width` from screen row `height - bot`), front to back after the marks: the source's icon inside the button's circle (centre (x, y), radius `r`, inside its 2-pixel stroke), then the for-you glow around it (ferros_glow 400 nm at the theme's ring light, as a for-you circle's on the deck, `state_glow`; a question's at 703 nm, `glow`), reaching farther with the count. No content, ever: the source's icon alone (owner: "shows the latest item icon preview"). Every edge a C∞ step (`draw::bump_step`), every layer by fluor's `under`.
fn helm_note_draw(bar: &mut [u64], width: usize, height: usize, bot: usize, (x, y, r): (f32, f32, f32), icon_n: u8, count: u16, glow: u8) {
    use fluor::pixel::{Blend, BlendMode};
    let Some((ink, peak, frac)) = note_ink(glow, count) else { return };
    // The glow's reach past the circle: the circle glows' own, a `frac`th of the radius (frac already shrunk by the count, ferros_glow `reach`).
    let reach = r / frac as f32;
    // The icon's disc inside the stroke (2 pixels wide on the radius's inside).
    let ri = r - 2.0;
    let art = icon(icon_n).map(|(px, size)| (px, size, icon_decode()));
    let (x0, x1, y0, y1) = ((x - r - reach - 2.0) as i64, (x + r + reach + 2.0) as i64, (y - r - reach - 2.0) as i64, (y + r + reach + 2.0) as i64);
    for py in y0..=y1 {
        // WHY the test: the glow's box comes from the layout's float geometry and can reach past the screen's sides or bottom; an index from there would land in another row or past the buffer.
        if px_out(py, height) {
            continue;
        }
        let row = py as usize - (height - bot);
        for px in x0..=x1 {
            if px < 0 || px >= width as i64 {
                continue;
            }
            let (fx, fy) = (px as f32 + 0.5, py as f32 + 0.5);
            let d = libm::sqrtf((fx - x) * (fx - x) + (fy - y) * (fy - y));
            let i = row * width + px as usize;
            // The icon: the texels under this pixel's footprint averaged (a box as wide as one pixel of the disc in texels), straight colour from their premultiplied sum, at the disc's coverage.
            if let Some((rgba, size, dec)) = &art {
                let cov = draw::bump_step((ri - d) * 0.5 + 0.5);
                if cov > 0.0 {
                    let k = *size as f32 / (2.0 * ri);
                    let (u, v) = ((fx - (x - ri)) * k, (fy - (y - ri)) * k);
                    let (u0, v0) = (u - 0.5 * k, v - 0.5 * k);
                    // WHY the floor: an icon smaller than the disc (k under 1 texel a pixel) would average no texel at all; one sample (the nearest) is the footprint then.
                    let n = (k as usize).max(1);
                    let (mut sr, mut sg, mut sb, mut sa) = (0f32, 0f32, 0f32, 0f32);
                    for ty in 0..n {
                        for tx in 0..n {
                            let (tu, tv) = ((u0 + (tx as f32 + 0.5) * k / n as f32) as i64, (v0 + (ty as f32 + 0.5) * k / n as f32) as i64);
                            // WHY the test: a footprint at the disc's rim reaches past the art's square by up to half a pixel's texels; outside it there is no art (the bundle's circle cut is transparent there anyway).
                            if tu < 0 || tv < 0 || tu >= *size as i64 || tv >= *size as i64 {
                                continue;
                            }
                            let t = (tv as usize * size + tu as usize) * 4;
                            let a = rgba[t + 3] as f32;
                            sr += dec[rgba[t] as usize] as f32 * a;
                            sg += dec[rgba[t + 1] as usize] as f32 * a;
                            sb += dec[rgba[t + 2] as usize] as f32 * a;
                            sa += a;
                        }
                    }
                    if sa > 0.0 {
                        let alpha = sa / (255.0 * (n * n) as f32) * cov;
                        let c = g2t_colour((sr / sa, sg / sa, sb / sa));
                        bar[i] = bar[i].under(c | ((alpha * 65535.0) as u64) << 48, BlendMode::Normal);
                    }
                }
            }
            // The glow: full at the rim and inside it (under the icon, showing only where the art leaves room), down to nothing at its reach on the C∞ step.
            let a = peak * draw::bump_step(1.0 - (d - r) / reach);
            if a > 0.0 {
                bar[i] = bar[i].under(ink | ((a * 65535.0) as u64) << 48, BlendMode::Normal);
            }
        }
    }
}

/// The helm (owner, 2026-11-07): the bottom corners' marks into the bars' bottom rows, front to back from empty in fluor's α + darkness, then decoded. Deck, at the bottom right: a 2-pixel stroked circle tangent to the glass's edge and the app's circle (the corner's middle circle, which `corner_layout` solved tangent to both), the stroke inside it. Back, at the bottom left: a left arrow, 2-pixel strokes, on that corner's middle circle. A stroke's coverage is the C∞ step across two pixels on each side (`bump_step`, slope 1 at its edge as area coverage), from the distance to its centre line. Returns whether it drew.
fn helm_draw(width: usize, height: usize) -> bool {
    use fluor::pixel::{Blend, BlendMode};
    // The corners' light a pass on: a change redraws the helm.
    for k in 0..2 {
        let target = HELM_TARGET[k].load(Ordering::Acquire) as f32 * (1.0 / 65535.0);
        let cur = unsafe { HELM_LEVEL[k] };
        let mut next = if target >= cur { target } else { target + (cur - target) * 0.5 };
        // At rest once under a 256th of the way: nothing more would show.
        if libm::fabsf(next - target) < 1.0 / 256.0 {
            next = target;
        }
        if next != cur {
            unsafe { HELM_LEVEL[k] = next };
            unsafe { HELM_DRAWN = false };
        }
    }
    // The Deck button's note changed (op 66): the helm drawn again.
    let note = HELM_NOTE.load(Ordering::Acquire);
    if note != unsafe { HELM_NOTE_DRAWN } {
        unsafe {
            HELM_NOTE_DRAWN = note;
            HELM_DRAWN = false;
        }
    }
    // The marks put away (a drag's drop targets): a change redraws the helm.
    let hide = HELM_HIDE.load(Ordering::Acquire);
    if hide != unsafe { HELM_HIDE_DRAWN } {
        unsafe {
            HELM_HIDE_DRAWN = hide;
            HELM_DRAWN = false;
        }
    }
    // What of the marks shows: all of it at rest, nothing once the targets have grown whole.
    let shown = 1. - hide as f32 * (1.0 / 65535.0);
    let (note_icon, note_count) = ((note >> 16) as u8, note as u16);
    // The ring's glow: a map from before op 66 carried it sends none (0), which is for you.
    let note_glow = match (note >> 24) as u8 {
        0 => ferros_glow::Glow::ForYou as u8,
        g => g,
    };
    // While something waits in the deck's resting view, the Deck button's ring is the for-you colour (owner, 2026-11-12: "shows the violet ring"); while the system waits on the person's answer, the system's red (owner, 2026-11-12: "only difference is it would be 700nm red, rather than the regular 400nm notification glow").
    let note_ring = if note_count > 0 { note_ink(note_glow, note_count).map(|v| v.0) } else { None };
    if unsafe { HELM_DRAWN } {
        return false;
    }
    unsafe { HELM_DRAWN = true };
    let (top, bot) = unsafe { (CHROME_TOP, CHROME_BOT) };
    let bar = unsafe { core::slice::from_raw_parts_mut((BAR as *mut u64).add(top * width), bot * width) };
    bar.fill(0);
    // The strokes' grey: the console's lit grey (working values, white at Q14).
    let ink = g2t_colour((9000.0, 9000.0, 9000.0));
    // A stroke 2 pixels wide: covered whole within 1 pixel of its centre line, the step across the 2 pixels beyond.
    const HALF: f32 = 1.0;
    let stroke = |d: f32| draw::bump_step((HALF + 1.0 - d) * 0.5);
    let (circles, n) = corner_layout(width, height);
    for &(x, y, r, what) in &circles[..n] {
        if y < height as f32 * 0.5 {
            continue;
        }
        // Deck and back are the bottom corners' middle circles (both solved the same way, tangent to the glass and the app's circle); the corners' other circles show nothing.
        let back = match what {
            Corner::Deck => false,
            Corner::Back => true,
            _ => continue,
        };
        // Lit: the stroke brightens toward white by the button's level (its wedge's light, below).
        let lvl = unsafe { HELM_LEVEL[back as usize] };
        let lit_ink = g2t_colour((9000.0 + 7000.0 * lvl, 9000.0 + 7000.0 * lvl, 9000.0 + 7000.0 * lvl));
        // The Deck button with a note: its ring the note's colour (violet, or a question's red), the icon and the glow under it (`helm_note_draw`), all front to back before the wedge.
        let ring_ink = match note_ring {
            Some(v) if !back => v,
            _ => if lvl > 0.0 { lit_ink } else { ink },
        };
        // The distance from a point to the mark's centre line.
        let dist = |px: f32, py: f32| -> f32 {
            if !back {
                // The ring's centre line one half-stroke inside the radius, so its outer edge is the tangent circle.
                return libm::fabsf(libm::sqrtf((px - x) * (px - x) + (py - y) * (py - y)) - (r - HALF));
            }
            // The arrow: a shaft across 1.2 r, its tip on the left, and two heads 0.5 r long at 45° back from the tip.
            let seg = |ax: f32, ay: f32, bx: f32, by: f32| {
                let (vx, vy, wx, wy) = (bx - ax, by - ay, px - ax, py - ay);
                let t = (vx * wx + vy * wy) / (vx * vx + vy * vy);
                // The nearest point of the segment: the projection's parameter held to the segment's own ends (the segment's definition).
                let t = if t < 0.0 { 0.0 } else if t > 1.0 { 1.0 } else { t };
                let (dx, dy) = (wx - vx * t, wy - vy * t);
                libm::sqrtf(dx * dx + dy * dy)
            };
            let (tip, tail, head) = (x - 0.6 * r, x + 0.6 * r, 0.5 * r * core::f32::consts::FRAC_1_SQRT_2);
            seg(tip, y, tail, y).min(seg(tip, y, tip + head, y - head)).min(seg(tip, y, tip + head, y + head))
        };
        let (x0, x1, y0, y1) = ((x - r - 2.0) as i64, (x + r + 2.0) as i64, (y - r - 2.0) as i64, (y + r + 2.0) as i64);
        for py in y0..=y1 {
            // WHY the test: the mark's box comes from the layout's float geometry and can reach past the screen's sides or bottom; an index from there would land in another row or past the buffer.
            if px_out(py, height) {
                continue;
            }
            let row = py as usize - (height - bot);
            for px in x0..=x1 {
                if px < 0 || px >= width as i64 {
                    continue;
                }
                let (fx, fy) = (px as f32 + 0.5, py as f32 + 0.5);
                let cov = stroke(dist(fx, fy)) * shown;
                let i = row * width + px as usize;
                if cov > 0.0 {
                    bar[i] = bar[i].under(ring_ink | ((cov * 65535.0) as u64) << 48, BlendMode::Normal);
                }
            }
        }
        if !back && note_ring.is_some() {
            helm_note_draw(bar, width, height, bot, (x, y, r), note_icon, note_count, note_glow);
        }
        // The mark's dark glow (2026-11-12, "Drawn under the controls": a kist's own pixels show under the helm now, and over bright ones a grey mark on a wedge an eighth black is hard to read): a layer of black at its own α, under the mark and the note, `peak` hugging the stroke and nothing `reach` past it, falling off in log distance as the theme's glows do (draw::glow_log: down by the same step every octave), each octave of (d / d0)² counted from the stroke's outer edge d0. On the C∞ step (`bump_step`): no kink at the stroke, none where it ends. Over black (the deck with no wallpaper) it is black on black.
        let reach = r * (1. / (1 << 2) as f32);
        let (d0, peak) = (HALF + 1.0, 1. - 1. / (1 << 2) as f32);
        let octaves = libm::log2f(1. + (reach / d0) * (reach / d0));
        let black = g2t_colour((0., 0., 0.));
        let (x0, x1, y0, y1) = ((x - r - reach - 2.0) as i64, (x + r + reach + 2.0) as i64, (y - r - reach - 2.0) as i64, (y + r + reach + 2.0) as i64);
        for py in y0..=y1 {
            // WHY the test: the glow's box comes from the layout's float geometry and can reach past the screen's sides or bottom; an index from there would land in another row or past the buffer.
            if px_out(py, height) {
                continue;
            }
            let row = py as usize - (height - bot);
            for px in x0..=x1 {
                if px < 0 || px >= width as i64 {
                    continue;
                }
                let q = dist(px as f32 + 0.5, py as f32 + 0.5) / d0;
                let a = peak * draw::bump_step(1. - libm::log2f(1. + q * q) / octaves) * shown;
                if a > 0.0 {
                    let i = row * width + px as usize;
                    bar[i] = bar[i].under(black | ((a * 65535.0) as u64) << 48, BlendMode::Normal);
                }
            }
        }
    }
    // Each button's whole wedge (owner, 2026-11-09: "everything in that wedge should light up", "1/8 opacity black when the helm is showing, that turns white at same said opacity when tapped"): the bars' rows outside the app's circle, the left half back's and the right half deck's (op 41's regions), a layer behind the marks (front to back) at an eighth of opacity, its colour black at rest and white by the button's level; its edge along the circle a pixel wide.
    let lv = unsafe { HELM_LEVEL };
    {
        let shade = |l: f32| g2t_colour((16384.0 * l, 16384.0 * l, 16384.0 * l));
        let wedge = [shade(lv[0]), shade(lv[1])];
        let (ccx, ccy, cr) = circle(width, height);
        for row in 0..bot {
            let fy = (height - bot + row) as f32 + 0.5;
            for px in 0..width {
                let fx = px as f32 + 0.5;
                let side = (fx < width as f32 * 0.5) as usize;
                let out = draw::bump_step((libm::sqrtf((fx - ccx) * (fx - ccx) + (fy - ccy) * (fy - ccy)) - cr) * 0.5 + 0.5);
                if out > 0.0 {
                    let i = row * width + px;
                    bar[i] = bar[i].under(wedge[side] | ((out * (1.0 / (1 << 3) as f32) * 65535.0) as u64) << 48, BlendMode::Normal);
                }
            }
        }
    }
    true
}

/// Whether screen row `y` is off the helm's rows (above them or past the screen's bottom).
#[inline]
fn px_out(y: i64, height: usize) -> bool {
    y < (height - unsafe { CHROME_BOT }) as i64 || y >= height as i64
}

/// The bars' producer (COMPOSITOR.md, step 1: producers never draw on the render thread). Woken on every render pass (`CON_NUDGE`), it looks at the console's key; when it changed, and the render thread has taken the last result, it draws the console (and the helm, the first time) into `BAR`, decodes the whole of the bars into the back buffers, finds what differs from the front (the top bar's and the bottom bar's rectangles), and says so (`CON_READY`), waking the render thread. On its own stack and heap (`CON_STACK`, `CON_HEAP`).
/// A quick row step as the console's worker made it, for the render thread's slide line (`SLIDE`): the offset, when op 56 moved the row to it (counter ticks) and the frame-start count then (quick.rs `MOVE_T`, `MOVE_FS`), the worker's parts in µs (the console's circles looked at, the row's sprites, the rows copied and composed, the changed rectangle, the whole pass), and the rows composed and the rows published. Set before `CON_READY`, taken by the render thread at the swap.
#[derive(Clone, Copy)]
struct Step {
    off: i64,
    t: u64,
    fs: u64,
    us: [u64; 5],
    rows: [u64; 2],
}
static mut CON_STEP: Option<Step> = None;

/// The slide's measurement (owner, 2026-11-11, on the Pro: "it's still ridiculously slow. no reason we can't hit 120fps with a sliding console row"), the render thread's, said once a slide lands (open or hidden, `slide_shown`): the steps shown, the moves op 56 had made when the last slide landed (so the steps the map sent), the frame-start counts at the first step's move and at the frame that shows the last, how many steps were shown on the frame after their move, one late, and later, and per part the sum and the worst (the worker's five, the bars' publish, the move to the arm, the rows composed and published).
struct Slide {
    shown: u64,
    moves: u64,
    fs0: u64,
    fs1: u64,
    late: [u64; 3],
    sum: [u64; 9],
    max: [u64; 9],
}
static mut SLIDE: Slide = Slide { shown: 0, moves: 0, fs0: 0, fs1: 0, late: [0; 3], sum: [0; 9], max: [0; 9] };

/// A step the render thread armed (`step`, as the worker sent it, and the bars' publish in µs): counted into `SLIDE`, `shows` the frame-start count of the frame that shows it (the next to start after the arm, which waits for the last armed one to have started). The line said when the step lands the row open or hidden.
fn slide_shown(step: Step, publish_us: u64, shows: u64, grants: u64) {
    unsafe {
        let s = &mut *(&raw mut SLIDE);
        if s.shown == 0 {
            s.fs0 = step.fs;
        }
        s.shown += 1;
        s.fs1 = shows;
        // How many frames after its move it shows: 1, the next (the map moved it as a frame started, and it is on the glass at the one after).
        let late = shows.wrapping_sub(step.fs);
        s.late[if late <= 1 { 0 } else if late == 2 { 1 } else { 2 }] += 1;
        let parts = [step.us[0], step.us[1], step.us[2], step.us[3], step.us[4], publish_us, crate::us_since(step.t), step.rows[0], step.rows[1]];
        for j in 0..parts.len() {
            s.sum[j] += parts[j];
            s.max[j] = s.max[j].max(parts[j]);
        }
        let slide = quick::SLIDE.load(Ordering::Acquire) as i64;
        if step.off != 0 && step.off != slide {
            return;
        }
        let moves = quick::MOVES.load(Ordering::Acquire);
        let mut l = Log { grants, buf: [0; 256], n: 0 };
        l.s(if step.off == 0 { b"display: slide: hidden: " } else { b"display: slide: open: " });
        l.dec(moves.wrapping_sub(s.moves));
        l.s(b" steps sent, ");
        l.dec(s.shown);
        l.s(b" shown in ");
        l.dec(s.fs1.wrapping_sub(s.fs0));
        l.s(b" frame starts; on the next frame ");
        l.dec(s.late[0]);
        l.s(b", one late ");
        l.dec(s.late[1]);
        l.s(b", later ");
        l.dec(s.late[2]);
        l.s(b"\n");
        l.flush();
        // The parts, a step's mean and the worst, in two lines (a console line holds 256 bytes).
        for (line, parts) in [(b"display: slide: worker us mean/worst: circles " as &[u8], 0..5), (b"display: slide: publish us mean/worst ", 5..9)] {
            let last = parts.end == 9;
            let mut l = Log { grants, buf: [0; 256], n: 0 };
            l.s(line);
            for j in parts {
                l.s([b"" as &[u8], b", sprites ", b", compose ", b", rect ", b", pass ", b"", b", move to arm ", b"; rows composed ", b", published "][j]);
                l.dec(s.sum[j] / s.shown);
                l.s(b"/");
                l.dec(s.max[j]);
            }
            if last {
                // The row's sprites drawn meanwhile (a look that changed: a tap, the torch answering): a slide alone draws none.
                l.s(b"; sprites drawn ");
                l.dec(quick::RENDERS.swap(0, Ordering::Relaxed));
            }
            l.s(b"\n");
            l.flush();
        }
        *s = Slide { shown: 0, moves, fs0: 0, fs1: 0, late: [0; 3], sum: [0; 9], max: [0; 9] };
    }
}
/// The console's draws said so far (the first few are logged).
static mut CON_DRAWS: u64 = 0;


extern "C" fn console_worker(arg: u64) -> ! {
    let (width, height) = ((arg >> 32) as usize, (arg & 0xFFFF_FFFF) as usize);
    let mut seen = 0u64;
    // The rows the last draw changed, and whether the helm drew then (the first console draw is whole, and the helm counts as drawn before it, so every row of the bars is decoded first).
    let mut prev_rows = (0usize, 0usize);
    let mut helm_prev = true;
    // The bake the bars were last baked with (bake.rs): a brightness change draws the console again and bakes every row of the bars again, front and back (two passes).
    let mut baked = (bake::generation(), 0u32);
    loop {
        let n = CON_NUDGE.load(Ordering::Acquire);
        if n == seen {
            ferros_sys::wait(&CON_NUDGE, n, 0);
            continue;
        }
        seen = n;
        // The last result not taken yet: its back buffers are still the render thread's to swap in.
        if CON_READY.load(Ordering::Acquire) != 0 {
            continue;
        }
        let t_draw = now();
        let g = bake::generation();
        if g != baked.0 {
            baked = (g, 2);
        }
        let rebake = baked.1 > 0;
        let console = console_draw(width, height, rebake);
        // The console's changed rows decoded once, here, into its own decoded layer (`CON_DEC`): a quick row step copies them from there rather than decoding the console again (2026-11-11: decoding the console's rows was most of a step's 2.8 ms compose on the Pro, for a console that had not changed).
        if console {
            let (a, b) = unsafe { CON_ROWS };
            con_decode(a, b, width);
        }
        let t_q = now();
        // The quick row: a circle drawn into its sprite only when its look changed, and the rows its slide owes (quick.rs `update`); whether the row moved (a step of the slide).
        let was = quick::composed();
        let quick = quick::update(width, height);
        // The privacy indicators: their layer drawn again only when what is lit changed (indicators.rs `update`), its rows owed a compose with the quick row's, the union of the two ranges.
        // WHY the min and max: the rows owed are the union of the two layers' ranges, an extent, never a clamp.
        let quick = match (quick, indicators::update(width, height)) {
            (Some((a, b)), Some((c, d))) => Some((a.min(c), b.max(d))),
            (q, i) => q.or(i),
        };
        // The first compose at start (from none, −1) is not a step.
        let moved = quick::composed() != was && was >= 0;
        let q_us = crate::us_since(t_q);
        let helm = helm_draw(width, height) || rebake;
        CON_HEAP.reset();
        let draw_us = crate::us_since(t_draw);
        if !console && !helm && quick.is_none() {
            continue;
        }
        // The second buffer's pass comes with the render thread's nudge after it takes this one.
        if rebake {
            baked.1 -= 1;
        }
        let (top, bot) = unsafe { (BAR_TOP, CHROME_BOT) };
        // Only the quick row changed: what differs from the front is known without looking (below).
        let quick_only = !console && !helm && !helm_prev;
        // The rows to decode: the console's drawn this time and the last (the back buffer is the front of two draws ago), the quick row's owed, and the helm's whole when it drew. Decoding every row of the bars each draw was a few ms of the worker's for one circle's change.
        let mut now_rows = if console { unsafe { CON_ROWS } } else { (0, 0) };
        if let Some((a, b)) = quick {
            now_rows = if now_rows.0 < now_rows.1 { (now_rows.0.min(a), now_rows.1.max(b)) } else { (a, b) };
        }
        let (mut lo, mut hi) = (now_rows.0.min(prev_rows.0), now_rows.1.max(prev_rows.1));
        if now_rows.0 >= now_rows.1 {
            (lo, hi) = prev_rows;
        } else if prev_rows.0 >= prev_rows.1 {
            (lo, hi) = now_rows;
        }
        prev_rows = now_rows;
        if helm || helm_prev {
            hi = top + bot;
            if lo >= hi {
                lo = top;
            }
        }
        helm_prev = helm;
        let t_dec = now();
        if lo < hi {
            bar_decode(lo, hi - lo, width, height);
        }
        let dec_us = crate::us_since(t_dec);
        let con_us = (t_q - t_draw) * 1_000_000 / freq();
        // Measuring (owner, 2026-11-09: "the console 2s after attest"): the first draws, when (ms since boot) and what each took.
        unsafe {
            if CON_DRAWS < 2 && (console || helm) {
                CON_DRAWS += 1;
                let mut l = Log { grants: PANIC_GRANTS, buf: [0; 256], n: 0 };
                l.s(b"display: console draw ");
                l.dec(CON_DRAWS);
                l.s(b" at ");
                l.dec(now() * 1000 / freq());
                l.s(b" ms: draw ");
                l.dec(draw_us);
                l.s(b" us, decode ");
                l.dec(crate::us_since(t_dec));
                l.s(b" us\n");
                l.flush();

            }
        }
        let t_diff = now();
        let mut rects = [draw::Rect::EMPTY; 2];
        let (front, back) = unsafe { (core::slice::from_raw_parts(BAR_W as *const u64, (top + bot) * width), core::slice::from_raw_parts(BAR_W_BACK as *const u64, (top + bot) * width)) };
        if quick_only {
            // Only the quick row moved or changed its look (owner, 2026-11-11: "no reason we can't hit 120fps with a sliding console row"): the rows that differ are the row's band where the front has it and where the back has it now (quick.rs `update`; the console's rows re-decoded from `CON_DEC` are the front's again), and within a row only the columns where either holds anything of the bars, each row's span (`BAR_SPAN`, front and back; outside its span a decoded row is clear), with any whose owner changed in the hit map's bars' ids (`hit::bars_changed`). No pixel compared: the diff that did it was 1.4 ms of a step on the Pro.
            let (fs, ks) = unsafe { (core::slice::from_raw_parts(BAR_SPAN as *const (u16, u16), top + bot), core::slice::from_raw_parts(BAR_SPAN_BACK as *const (u16, u16), top + bot)) };
            let (a, b) = quick.unwrap_or((0, 0));
            // Every row composed is asked of the hit map (its owners are written there, `hit::bars_row`); the spans only where the row's band was or is.
            for row in lo..hi {
                let band = row >= a && row < b;
                let (mut x0, mut x1) = (width, 0usize);
                for s in [if band { fs[row] } else { (0, 0) }, if band { ks[row] } else { (0, 0) }, hit::bars_changed(row, width).map_or((0, 0), |(p, q)| (p as u16, q as u16))] {
                    if s.0 < s.1 {
                        x0 = x0.min(s.0 as usize);
                        x1 = x1.max(s.1 as usize);
                    }
                }
                if x0 < x1 {
                    let (which, y) = if row < top { (0, row) } else { (1, height - bot + (row - top)) };
                    rects[which] = rects[which].union(draw::Rect { x0: x0 as i32, y0: y as i32, x1: x1 as i32, y1: y as i32 + 1 });
                }
            }
        } else {
            // What changed, row by row, back against front: the columns from the first differing pixel to the last, and those whose owner changed in the hit map's bars' ids (`hit::bars_changed`: an owner can change where no pixel does, the quick row's circles counting as open only on its last step), so the map is written there all the same.
            for b in lo..hi {
                let (f, k) = (&front[b * width..(b + 1) * width], &back[b * width..(b + 1) * width]);
                let px = (0..width).find(|&x| f[x] != k[x]).map(|x0| (x0, (0..width).rev().find(|&x| f[x] != k[x]).map_or(x0, |x| x) + 1));
                let (x0, x1) = match (px, hit::bars_changed(b, width)) {
                    (Some(p), Some(i)) => (p.0.min(i.0), p.1.max(i.1)),
                    (Some(p), None) | (None, Some(p)) => p,
                    (None, None) => continue,
                };
                let (which, y) = if b < top { (0, b) } else { (1, height - bot + (b - top)) };
                rects[which] = rects[which].union(draw::Rect { x0: x0 as i32, y0: y as i32, x1: x1 as i32, y1: y as i32 + 1 });
            }
        }
        // A step of the slide, for the render thread's slide line (`slide_shown`): the move it shows (quick.rs `MOVE_T`, `MOVE_FS`: the latest, which is the one composed) and this pass's parts.
        unsafe {
            CON_STEP = moved.then(|| Step {
                off: quick::composed(),
                t: quick::MOVE_T.load(Ordering::Acquire),
                fs: quick::MOVE_FS.load(Ordering::Acquire),
                us: [con_us, q_us, dec_us, crate::us_since(t_diff), crate::us_since(t_draw)],
                rows: [(hi - lo) as u64, if rects[0].is_empty() { 0 } else { (rects[0].y1 - rects[0].y0) as u64 }],
            });
        }
        unsafe { CON_RECT = rects };
        CON_READY.store(1, Ordering::Release);
        ring_bell();
    }
}

/// One drawn row of the bars (`BAR`, fluor's α + darkness) baked into `out` (bake.rs `g2t_row`: what was the decode to working values, the bake after it); returns the columns holding anything, (from, to), (width, 0) for none.
fn decode_row(bar: &[u64], out: &mut [u64]) -> (usize, usize) {
    let width = out.len();
    let (mut l, mut rr) = (width, 0);
    bake::now().g2t_row(bar, out);
    for xx in 0..width {
        if bar[xx] >> 48 != 0 {
            if l == width {
                l = xx;
            }
            rr = xx + 1;
        }
    }
    (l, rr)
}

/// The console's decoded layer (owner, 2026-11-11, on the Pro: "no reason we can't hit 120fps with a sliding console row"): the console's drawn rows (`BAR`'s first `CHROME_TOP`) decoded once each draw that changed them (`con_decode`), and each row's columns holding any of it (from, to), (width, 0) for none. `bar_decode` copies a row from here, so a step of the quick row's slide decodes nothing of a console that did not change. On husky 288 rows, 3.0 MiB.
static mut CON_DEC: usize = 1;
static mut CON_DEC_SPAN: usize = 1;

/// The console's rows `lo..hi` (`CON_ROWS`, inside its chrome rows by `console_draw`'s construction) decoded into `CON_DEC`.
fn con_decode(lo: usize, hi: usize, width: usize) {
    for b in lo..hi {
        let (bar, out, span) = unsafe { (core::slice::from_raw_parts((BAR as *const u64).add(b * width), width), core::slice::from_raw_parts_mut((CON_DEC as *mut u64).add(b * width), width), &mut *(CON_DEC_SPAN as *mut (usize, usize)).add(b)) };
        *span = decode_row(bar, out);
    }
}

/// The bars' rows `b0..b0 + rows` decoded for publishing (`BAR_W`, by `working`), and each row's columns holding any of them (`BAR_SPAN`). A decoded row is a screen row of the top band (`BAR_TOP` rows) or of the helm's; the drawn ones (`BAR`) are the chrome rows of the top (`CHROME_TOP`) and the helm's, so the top band's rows past the chrome rows are empty of the console, and only the quick row's sprites go there. On every row of the top band the quick row is composed under the console's circles (quick.rs `compose`).
fn bar_decode(b0: usize, rows: usize, width: usize, height: usize) {
    let (ct, bt) = unsafe { (CHROME_TOP, BAR_TOP) };
    let (cw, span) = unsafe { (core::slice::from_raw_parts_mut((BAR_W_BACK as *mut u64).add(b0 * width), rows * width), core::slice::from_raw_parts_mut((BAR_SPAN_BACK as *mut (u16, u16)).add(b0), rows)) };
    for yy in 0..rows {
        let b = b0 + yy;
        let out = &mut cw[yy * width..(yy + 1) * width];
        // Where this decoded row comes from: the console's decoded layer in the chrome rows (`CON_DEC`, a copy), nothing below them in the top band, and the helm's drawn row after the gap.
        let (mut l, mut rr) = if b < ct {
            out.copy_from_slice(unsafe { core::slice::from_raw_parts((CON_DEC as *const u64).add(b * width), width) });
            unsafe { *(CON_DEC_SPAN as *const (usize, usize)).add(b) }
        } else if b < bt {
            out.fill(CLEAR);
            (width, 0)
        } else {
            decode_row(unsafe { core::slice::from_raw_parts((BAR as *const u64).add((b - (bt - ct)) * width), width) }, out)
        };
        if b < bt {
            // Front to back: the console's circles (already in), the privacy indicators under them, the quick row under both (indicators.rs `compose`; the indicators' columns kept for full screen, `bar_line`).
            let (il, ir) = indicators::compose(b, out);
            if il < ir {
                // WHY the min and max: the row's changed columns are the union of the console's and the indicators', an extent, never a clamp.
                l = l.min(il);
                rr = rr.max(ir);
            }
            let (ql, qr) = quick::compose(b, out, width, height);
            if ql < qr {
                l = l.min(ql);
                rr = rr.max(qr);
            }
        }
        span[yy] = if l < rr { (l as u16, rr as u16) } else { (0, 0) };
        // The system's places on this row of the bars, for the hit map (the console's ids at its own compose step).
        hit::bars_row(b, width, height);
    }
}

/// A colour in working values (gamma 2, white at Q14) as fluor's 16-bit darkness, straight (α is the caller's): each channel's `g2t` code is 2¹⁶ · tanh(v / 2¹⁴), the inverse of `G2T16_Q14`, and its darkness the complement. The console's colours are all under white, where tanh stays below 0.77, so the code never reaches 2¹⁶.
fn g2t_colour(c: (f32, f32, f32)) -> u64 {
    let dark = |v: f32| 65535 - (libm::tanhf(v * (1.0 / 16384.0)) * 65536.0) as u64;
    dark(c.0) << 32 | dark(c.1) << 16 | dark(c.2)
}

/// The console (`BAR`): when the minute, a radio's state, a measure or a switch changed (or `force`), every top circle drawn again, front to back from empty in fluor's α + darkness, each by fluor's `under` and nothing else: its text first, in front, then its disc under the text. A disc is solid, no stroke, no glow (owner, 2026-11-07): the radio's flavour while it is on and linked, one stop darker while up and searching, grey when it does not run, and grey and darker with no text once switched off by a tap (preference 15). The text is dark on a lit disc, light on a grey one. Then the layer is decoded once into `BAR_W` and each row's columns into `BAR_SPAN`. Returns whether it drew.
/// The battery's colour (owner, 2026-11-07): the spectrum between VSF red (703 nm, empty) and VSF blue (462 nm, full), its wavelength log-spaced by the charge (703 · (462/703)^(charge/100) nm). A wavelength is its cone response (vsf's 1 nm table, linear between its samples) in VSF RGB, moved toward white (E) by its most negative channel (a spectral colour lies outside the primaries' gamut but at the primaries themselves, where that channel is 0): the hue exact, the most saturation the primaries reach. Then, as the radios' flavours, at the grey's photopic light (RING_ON's) where the colour reaches it, else its brightest channel full. As working values, gamma 2, white at Q14.
fn battery_flavour(charge: u64) -> (f32, f32, f32) {
    spectral_flavour(703.0 * libm::powf(462.0 / 703.0, charge as f32 * (1.0 / 100.0)))
}

/// A wavelength as a console colour, the battery's way (`battery_flavour`): its cone response in VSF RGB moved toward white by its most negative channel, at the grey's photopic light where it reaches it, else its brightest channel full; working values, gamma 2, white at Q14.
fn spectral_flavour(nm: f32) -> (f32, f32, f32) {
    use vsf::colour::spectral::constants::{LMS2VSF_RGB, LMS_2000_10DEG_1NM};
    let s = &LMS_2000_10DEG_1NM;
    let f = nm - s.start_nm;
    let (i, w) = (f as usize, f - (f as usize) as f32);
    let lms = [0, 1, 2].map(|c| s.data[3 * i + c] * (1.0 - w) + s.data[3 * i + 3 + c] * w);
    let rgb = vsf::colour::convert::apply_matrix_3x3_f32(&LMS2VSF_RGB, &lms);
    let m = rgb[0].min(rgb[1]).min(rgb[2]);
    let lin = rgb.map(|v| v - m);
    let light = 0.2584 * lin[0] + 0.6346 * lin[1] + 0.1070 * lin[2];
    let k = (9000.0f32 / 16384.0) * (9000.0 / 16384.0) / light;
    // WHY the cap: a colour whose photopic weight is low (deep red, deep blue) cannot reach the grey's light within the primaries; its brightest channel stops at full, as the radios' flavours do.
    let top = lin[0].max(lin[1]).max(lin[2]) * k;
    let k = if top > 1.0 { k / top } else { k };
    let code = |v: f32| libm::sqrtf(v * k) * 16384.0;
    (code(lin[0]), code(lin[1]), code(lin[2]))
}

/// The vessel's rim, in the circle's radius (the defaults of tools/tune's orbs page, Lumis's proportions: its rings at 0.052h, 0.048h, 0.039h of a box h tall): the green ring's depth from the edge; each ring's inner tail λ (it fades e-fold every λ inward: Lumis's v = k³w⁹ moves e-fold every 0.0063h) and its outer sharpness s (the profile exp(−s(e^{t/s} − 1 − t/s)), at s = ¼ down to 0.5 % where Lumis's reaches zero); and the channels' separation (blue that much further out, red half of it further in; the orbs page's default at its band 1, 0.018 widened half a stop).
const VESSEL_DEPTH: f32 = 0.096;
/// NFC's symbol lit by the inverse square of the distance instead of its log (owner, 2026-11-07: to compare the two).
const NFC_INV_SQ: bool = false;
const VESSEL_LAMBDA: f32 = 0.0126;
const VESSEL_SHARP: f32 = 1.0 / (1 << 2) as f32;
const VESSEL_SEP: f32 = 0.018 * core::f32::consts::SQRT_2;

/// The orbs' grid spacing, pixels: a radio's orb is worked out at every other pixel and read back smoothly a row at a time (`orb::look::grid_read_row`, a C¹ B-spline), a quarter of the work of every pixel. At one sample a pixel the six orbs took 40 ms on the desktop (2026-11-07), and the device's cores are slower.
const ORB_STEP: f32 = (1 << 1) as f32;

/// Each radio's orb grid, in the facts' radio order (cellular, WiFi, Bluetooth, NFC, GPS, USB): the key of the inputs it was made from (u64::MAX none yet), its base in the console worker's arena (1 none), and its points.
/// Allocated at the worker's first draw and kept below the arena's mark, so a redraw for the clock or the battery reuses every orb, and a radio's orb is made again only when its own measures change. Non-zero initialisers (see `ALLOC`).
static mut ORB_GRIDS: [(u64, usize, usize); 6] = [(u64::MAX, 1, 1); 6];
/// The orbs made since the last report, and their time (µs).
static mut ORB_MADE: [u64; 2] = [0; 2];
/// The vessels' pixels drawn since the last report, their time (µs): the circles without an orb, and with one (rings, the orb read from its grid, body).
static mut VESSEL_US: [u64; 2] = [1; 2];
/// The worker's arena at its fullest since the last report, bytes.
static mut CON_PEAK: usize = 1;

/// A corner's radio, in the facts' order (facts 33 + 8 · radio): cellular, WiFi, Bluetooth, NFC, GPS, USB.
fn radio_of(what: Corner) -> Option<usize> {
    match what {
        Corner::Cellular => Some(0),
        Corner::Wifi => Some(1),
        Corner::Bluetooth => Some(2),
        Corner::Nfc => Some(3),
        Corner::Gps => Some(4),
        Corner::Usb => Some(5),
        _ => None,
    }
}

/// A live radio's orb (owner, 2026-11-07: the circles' orbs drawn from the radios' live measures, by the maths of tools/tune's orbs page): the `orb` crate's knobs from the driver's measures (`ms`, its eight slots), as the orbs page's sliders read them.
/// A measure the driver does not publish keeps the orbs page's own starting value (`orb::Look::new`: SNR 30 dB, signal −55 dBm, noise floor −92 dBm, the middle band, the radio's typical channel width and constellation, delay spread 32 ns, no loss), unless the radio's kind says better (below). Not animated: frame 0.
/// The meaning of each knob: SNR the bulb's depth (how firmly orbits settle, and the constellation's sharpness); the signal the orb's light (a stop every 10 dB); the noise floor its turbulence and the grain in its hue; the band a small turn of its hue; the channel's width how far the I/Q phase swings the hue; the period (the bulb's arms) the spatial streams; loss the sparks; delay spread the multipath fringes.
fn orb_look(ri: usize, ms: &[u64], state: i64) -> orb::Look {
    use ferros_sys::measure as k;
    let get = |kind: u16| ms.iter().filter_map(|&m| ferros_sys::measure_of(m)).find(|m| m.0 == kind).map(|m| m.1);
    // A measure in thousandths (milli-dBm, milli-dB, kHz) in its whole unit (dBm, dB, MHz).
    let milli = |kind: u16| get(kind).map(|v| v as f32 * (1.0 / 1000.0));
    // the orbs page's radios: WiFi 0, LTE 1, NR 2, Bluetooth 3, NFC 4, GPS 5, USB 6; cellular is LTE unless the modem says NR.
    let radio = match ri {
        0 if get(k::TECH) == Some(ferros_sys::TECH_NR as i64) => 2,
        0 => 1,
        1 => 0,
        2 => 3,
        3 => 4,
        4 => orb::GPS,
        _ => 6,
    };
    let mut l = orb::Look::new(radio);
    l.orb = true;
    l.frame = 0;
    // Connected (2) or up and searching (1); a live radio with no word yet is searching.
    l.state = if state == 2 { 2 } else { 1 };
    match ri {
        0 => {
            // Cellular: RSSI the light, or RSRP 32 dB up (a 20 MHz carrier's 1200 subcarriers, fully loaded, are 10·log₁₀ 1200 = 30.8 dB over one), else −90 dBm. SNR as it is, else 10 dB. RSRQ (−3 dB a clean cell, −20 a loaded or interfered one) is the roughness: the noise floor −100 dBm at −3 dB, 2 dB up for each dB worse, else RSRQ −10 dB. Streams by technology: LTE 2 × 2, NR 4 × 4 (husky's NR receive). The channel width and constellation the orbs page's typical ones (LTE 20 MHz 64-QAM, NR 100 MHz 256-QAM): the modem publishes neither. Delay spread 256 ns, an urban macro cell's.
            l.rssi_dbm = milli(k::RSSI).or(milli(k::RSRP).map(|v| v + (1 << 5) as f32)).unwrap_or(-90.0);
            l.snr_db = milli(k::SNR).unwrap_or(10.0);
            l.noise_dbm = -100.0 + (1 << 1) as f32 * (-3.0 - milli(k::RSRQ).unwrap_or(-10.0));
            l.period = if radio == 2 { 4 } else { 2 };
            l.delay_ns = (1 << 8) as f32;
        }
        1 => {
            // WiFi: RSSI and the noise floor as they are (else −60 and −92 dBm), SNR as published (else their difference). The band from the centre frequency: 2.4 GHz (under 3 GHz) 0, 5 GHz 1, 6 GHz (from 5925 MHz) 2. The width from BANDWIDTH (else 80 MHz). The streams from the rate's spectral efficiency: one stream carries at most about 8 bit/s/Hz (1024-QAM at 5/6), so one more arm for each 8 the rate shows over the width (else 2, husky's 2 × 2). Loss from LOSS (parts per million to per cent). Delay spread 32 ns, indoors.
            let rssi = milli(k::RSSI).unwrap_or(-60.0);
            let noise = milli(k::NOISE).unwrap_or(-92.0);
            l.rssi_dbm = rssi;
            l.noise_dbm = noise;
            l.snr_db = milli(k::SNR).unwrap_or(rssi - noise);
            l.band = match get(k::FREQ) {
                Some(f) if f < 3_000_000 => 0,
                Some(f) if f < 5_925_000 => 1,
                Some(_) => 2,
                None => 1,
            };
            let bw = milli(k::BANDWIDTH).unwrap_or(80.0);
            l.bw_log2 = libm::log2f(bw);
            // WHY the min: a period is a count of the bulb's arms, and the driver's rate is external input; past 8 (the orbs page's top) a bulb is under a pixel at the console's size, and a misread rate (a counter in the wrong unit) would ask for hundreds, each a Newton solve of 2⁶ · 2⁵ · p steps.
            l.period = match get(k::RATE_DOWN) {
                Some(rate) => (1 + (rate as f32 / (bw * 1_000_000.0) * (1.0 / (1 << 3) as f32)) as u32).min(8),
                None => 2,
            };
            l.loss_pct = get(k::LOSS).map_or(0.0, |v| v as f32 * (1.0 / 10_000.0));
            l.delay_ns = (1 << 5) as f32;
        }
        2 => {
            // Bluetooth: the beacon's own transmit power is the only level the driver has, so the light is that 64 dB down (0 dBm out shows as a −64 dBm link); no beacon going out, −80 dBm, dim. One stream.
            l.rssi_dbm = milli(k::TX_POWER).map_or(-80.0, |tx| tx - (1 << 6) as f32);
            l.period = 1;
        }
        3 => {
            // NFC: a card's field present (STATE 2) is the strongest link the device has, −44 dBm; polling (its 13.56 MHz carrier published) −60; up and idle −76. One stream, and no multipath in the near field.
            l.rssi_dbm = if state == 2 { -44.0 } else if get(k::FREQ).is_some() { -60.0 } else { -76.0 };
            l.period = 1;
            l.delay_ns = 0.0;
        }
        4 => {
            // GPS: the sky dome with no satellites (the driver does not decode them yet): searching the dome alone, fixed a round knot whose RMS radius is the error estimate (ACCURACY, mm; else 32 m).
            l.sats = [0; 6];
            l.used = 0;
            l.herr_m = milli(k::ACCURACY).unwrap_or((1 << 5) as f32);
        }
        _ => {
            // USB: a wire, so a strong clean link (−44 dBm, SNR 40 dB, noise floor −100 dBm, no multipath); the streams by the signalling rate, one arm up to USB 2's 480 Mb/s and one more each time it doubles from 5 Gb/s (USB 3 5 Gb/s two, 10 Gb/s three, 20 Gb/s four).
            l.rssi_dbm = -44.0;
            l.snr_db = 40.0;
            l.noise_dbm = -100.0;
            l.delay_ns = 0.0;
            let mut p = 1;
            let mut rate = get(k::RATE_DOWN).unwrap_or(0);
            while rate >= 5_000_000_000 {
                p += 1;
                rate >>= 1;
            }
            l.period = p;
        }
    }
    l
}

/// An orb's inputs and its circle's radius, hashed: its grid is made again only when this changes.
fn orb_key(l: &orb::Look, r: f32) -> u64 {
    let mut h = 0u64;
    let words = [l.radio as u64, l.state as u64, l.period as u64, l.band as u64, l.qam_bits as u64, l.snr_db.to_bits() as u64, l.rssi_dbm.to_bits() as u64, l.noise_dbm.to_bits() as u64, l.bw_log2.to_bits() as u64, l.loss_pct.to_bits() as u64, l.delay_ns.to_bits() as u64, l.herr_m.to_bits() as u64, r.to_bits() as u64];
    for w in words {
        h = (h.rotate_left(7) ^ w).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    }
    h
}

fn console_draw(width: usize, height: usize, force: bool) -> bool {
    use fluor::pixel::{Blend, BlendMode};
    // The orbs' grids, once: at the worker's first draw, before anything of the draw is allocated (the arena was reset to its mark after the last), a grid for each radio circle of the console from the worker's arena, then the mark moved above them so the reset after every draw keeps them.
    unsafe {
        if ORB_GRIDS.map(|g| g.1).iter().all(|&b| b == 1) {
            let (circles, n) = corner_layout(width, height);
            for &(_, y, r, what) in &circles[..n] {
                if let (Some(ri), true) = (radio_of(what), y < height as f32 * 0.5) {
                    let gs = orb::look::grid_side(r, ORB_STEP);
                    ORB_GRIDS[ri] = (u64::MAX, alloc::vec![0u64; gs * gs].leak().as_mut_ptr() as usize, gs * gs);
                }
            }
            CON_HEAP.mark();
        }
    }
    let mut tb = [0u8; 32];
    let t_cs = ferros_sys::now();
    let tn = time_text(&mut tb);
    let cs_us = crate::us_since(t_cs);
    // The clock's circle shows the time's first two places (h:mm, or the dozenal hour and its twelfth), without trailing zils (noon is Lun, not Lun:Zil): `time_text` drops them only when every lower place is zil too, so the cut drops its own (it showed "Lun" for a few seconds, then "Lun:Zil" for the rest of the twelfth). A dozenal place is one byte (U+0010 to U+001B), and no decimal digit is that byte.
    let line = tb[..tn].split(|&c| c == b'\n').next().unwrap_or(&[]);
    let mut colons = 0;
    let mut end = line.iter().position(|&c| { colons += (c == b':') as u32; colons == 2 }).unwrap_or(line.len());
    while end >= 2 && line[end - 2] == b':' && line[end - 1] == 0x10 {
        end -= 2;
    }
    let time = core::str::from_utf8(&line[..end]).unwrap_or("");
    let cal = calendar();
    let t_f = ferros_sys::now();
    let facts = ferros_sys::facts().0;
    let f_us = crate::us_since(t_f);
    // The rights in use (fact 90) for the privacy indicators' layer and the quick row's permissions circle, which the worker looks at after this (indicators.rs `update`, quick.rs `look`): read here with the rest, every pass, whether or not the console draws.
    indicators::WORD.store(facts[ferros_sys::uses::FACT], Ordering::Release);
    // Measuring: a slow time or facts call, said once in 64.
    unsafe {
        CONSOLE_SLOW[0] = CONSOLE_SLOW[0].max(cs_us);
        CONSOLE_SLOW[1] = CONSOLE_SLOW[1].max(f_us);
        CONSOLE_SLOW[2] += 1;
        if CONSOLE_SLOW[2] == 64 {
            let mut l = Log { grants: PANIC_GRANTS, buf: [0; 256], n: 0 };
            l.s(b"display: console key: the longest of 64, time_text ");
            l.dec(CONSOLE_SLOW[0]);
            l.s(b" us, facts ");
            l.dec(CONSOLE_SLOW[1]);
            l.s(b" us\n");
            l.flush();
            CONSOLE_SLOW = [0; 3];
        }
    }
    let radios = facts[32];
    let off = ferros_sys::pref(ferros_sys::PREF_RADIOS_OFF);
    // The battery's (facts 1-4) and the links' measures (facts 33-80) folded into the key, with the switches: the console redraws when one changes, at most every two seconds (the drivers' pace).
    let mut mh = 0u64;
    for &m in facts[1..5].iter().chain(&facts[33..81]) {
        mh = (mh.rotate_left(7) ^ m).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    }
    // The time by what it shows, not by the clock's count: the count is seconds only for decimal (a dozenal count is in 50/12 s, and its sixtieths never lined up with the twelfth the circle shows, which turned over up to four minutes late).
    let mut time_h = 0u64;
    for &c in time.as_bytes().iter().chain(cal.date.str().as_bytes()) {
        time_h = (time_h.rotate_left(7) ^ c as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    }
    // A person present or not (fact 83) too: GPS on is lit by it, its driver running or not.
    // The frame counter's word (`FRAME_WORD`, the stats tick's), keyed by the words it makes, not by the word itself: a count that moves by less than the circle shows (a thousandth of a frame a second, a µs) draws nothing again (owner, 2026-11-13: drawing it must not change what it measures).
    let fw = FRAME_WORD.load(Ordering::Acquire);
    let fk = if fw & FW_ON != 0 {
        let (mut nm, mut ls) = (Txt::new(), [Txt::new(); 9]);
        let nl = frame_lines(fw, &mut nm, &mut ls, 1);
        let mut h = 0x9E37_79B9_7F4A_7C15u64;
        for &c in nm.str().as_bytes().iter().chain(ls[1..nl].iter().flat_map(|l| l.str().as_bytes().iter().chain(b"\n"))) {
            h = (h.rotate_left(7) ^ c as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        }
        h | 1
    } else {
        0
    };
    let k = (((time_h >> 9) as i64) << 8 | (radios & 0x7F) as i64) ^ (mh >> 1) as i64 ^ (off as i64) << 40 ^ ((facts[83] & 3) as i64) << 48 ^ fk as i64;
    if !force && k == unsafe { CONSOLE_KEY } {
        return false;
    }
    unsafe { CONSOLE_KEY = k };
    // Measuring (owner, 2026-11-07: the UI is slow, and the bars took 49 ms a pass): what moved since the last draw, counted by part (the time, the radios running, the battery, a link's measures, the switches), and the draw's own time, reported every 32 draws.
    let mut lh = 0u64;
    for &m in &facts[33..81] {
        lh = (lh.rotate_left(7) ^ m).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    }
    let parts = [time_h, radios, facts[1] ^ facts[2] << 8 ^ facts[3] << 24 ^ facts[4] << 40, lh, off as u64];
    unsafe {
        for j in 0..5 {
            CONSOLE_WHY[j] += (parts[j] != CONSOLE_PARTS[j]) as u32;
        }
        CONSOLE_PARTS = parts;
    }
    let t_draw = ferros_sys::now();
    let rows = unsafe { CHROME_TOP };
    let console = unsafe { core::slice::from_raw_parts_mut(BAR as *mut u64, rows * width) };
    // Only the circles whose own look changed are drawn again (2026-11-08: the battery's live readings every two seconds redrew every circle, the off radios' fields with them, 61 ms a draw); the first draw, or a forced one, starts from empty.
    let whole = force || !unsafe { CON_DRAWN };
    if whole {
        console.fill(0);
        unsafe {
            CON_CIRCLE_KEYS = [0; CON_CIRCLES];
            CON_CIRCLE_AT = [(0., 0., 0.); CON_CIRCLES];
            CON_DRAWN = true;
        }
    }
    // The console's rows drawn this time, [lo, hi).
    let (mut dirty_lo, mut dirty_hi) = (rows, 0usize);
    // Working values (gamma 2, white at Q14): the grey of a lit indicator that is no radio, the grey of one that does not run, and the dark and light inks.
    const LIT_GREY: f32 = 9000.0;
    const OFF_GREY: f32 = 3200.0;
    const LIVE_INK: f32 = 11000.0;
    const LIGHT_INK: f32 = 7000.0;
    // The corners' circles. The quick row is not among them since 2026-11-11: it is drawn once into its own sprite and slid (quick.rs).
    let (circles, n) = corner_layout(width, height);
    // Each circle draws out to two and a half pixels past its radius (its vessel's table runs to r + 2), and tangent circles' reaches overlap there. So a redraw is of a region, not of a circle (owner, 2026-11-08: "it flickers between the GPS being on top or the battery being on top where they overlap": a circle redrawn alone emptied its neighbour's rim and drew over the rest): the first pass finds the circles whose look changed, the region is their discs out to that reach, emptied; the second pass draws every circle that reaches into the region, each pixel only inside it, all of them front to back by `under` in the layout's order. Every pixel of the region is then composed from empty by the same circles in the same order however the redraw came about.
    const REACH: f32 = 2.5;
    let mut changed = [false; CON_CIRCLES];
    let mut touched = [false; CON_CIRCLES];
    // The region: each changed circle's (x, y, r + REACH) where it is and where it was, and its bounding box in pixels (x0, x1, y0, y1).
    let mut region = [(0.0f32, 0.0f32, 0.0f32); 2 * CON_CIRCLES];
    let mut nreg = 0;
    let mut rbox = (i64::MAX, i64::MIN, i64::MAX, i64::MIN);
    // The bodies (owner, 2026-11-11: "like once you attest, they get drawn once into a buffer and then that circle RGBA just gets blit px for px right to the screen"): each circle's vessel and its switched-off art drawn once into the body layer (`BODY`, the chrome rows' size) and again only when that body's own key moves (its fill, its art, its size); the console's region is then its words and numbers drawn from empty, and the bodies blit under them (after the loop). `bregion` the discs of the circles whose body changed, `body_touched` the circles that reach into them.
    let body = unsafe { core::slice::from_raw_parts_mut(BODY as *mut u64, rows * width) };
    if whole {
        body.fill(0);
        unsafe { CON_BODY_KEYS = [0; CON_CIRCLES] };
    }
    let mut body_changed = [false; CON_CIRCLES];
    let mut body_touched = [false; CON_CIRCLES];
    let mut bregion = [(0.0f32, 0.0f32, 0.0f32); CON_CIRCLES];
    let mut nbreg = 0;
    for pass in 0..2 {
    for (ci, &(x, y, r, what)) in circles[..n].iter().enumerate() {
        if y >= height as f32 * 0.5 || pass == 1 && !touched[ci] {
            continue;
        }
        // The frame counter on: it takes the USB circle's place (the console has no free place at the top: the spot by the camera is the quick row's doorway, QUICK.md).
        // USB is the development link, so the development measure stands where a person who switched it on already looks for one.
        let what = if what == Corner::Usb && fw & FW_ON != 0 { Corner::Frames } else { what };
        let live = match what {
            Corner::Clock | Corner::Frames => true,
            Corner::Cellular => radios & 1 != 0,
            Corner::Wifi => radios & 2 != 0,
            Corner::Bluetooth => radios & 4 != 0,
            Corner::Nfc => radios & 8 != 0,
            // GPS on demand (owner, 2026-11-10: "GPS stays green but no visuals for satellites since we're not rx'ing"): lit while it is allowed (its switch on) and a person has attested (fact 83), its driver running or not; the driver runs only while something claims it (kernel CLAIMS), and only then are its satellites drawn (`receiving` below).
            Corner::Gps => radios & 16 != 0 || off >> 4 & 1 == 0 && facts[83] == 2,
            // The usb driver's own word (its measure STATE): connected once the host configured it.
            Corner::Usb => ferros_sys::measure_of(facts[33 + 8 * 5]) == Some((ferros_sys::measure::STATE, 2)),
            // The gauge answered (facts 1-4, the kernel's two-second poll of the MAX77759 on hsi2c_11).
            Corner::Battery => facts[1] != u64::MAX,
            Corner::Deck | Corner::Back | Corner::Spare => false,
        };
        // The radio's measures, as its driver published them (facts 33 + 8 · radio): every one shown as itself, in its unit, a line each; none folded into a level, no bars (owner, 2026-11-03).
        let radio = radio_of(what);
        // GPS's satellites as its driver tracks them (the kernel's TRACKS for its link): each one's azimuth and elevation in degrees, its weight in the rings (`gps_rings`) and whether it is only predicted (2026-11-18, GPS.md "Predicted birds": the driver publishes every bird above the horizon from the orbits, C/N0 0 and not used, before the chip hears any).
        // - Used in the fix: full weight.
        // - Heard, not used: by its carrier to noise, a logistic step about 28 dB-Hz (a signal the chip can hold) four dB-Hz wide, at most half: 1/(1 + e^(−(C/N0 − 28)/4)) / 2, about 0.06 at 20 dB-Hz and 0.48 at 40.
        // - Predicted: an eighth, drawn as a layer of its own behind the heard ones (`gps_rings`).
        // Whether the GPS driver runs (fact 32 bit 4): on but unclaimed, the circle is the plain lit one, no rings and no numbers.
        let receiving = what == Corner::Gps && radios & 16 != 0;
        let sats: alloc::vec::Vec<(f32, f32, f32, bool)> = if receiving {
            let mut b = [0u64; ferros_sys::TRACKS_MAX];
            // WHY the min: the count is the kernel's answer; only the words the buffer holds are read.
            let n = ferros_sys::tracks(ferros_sys::control::GPS, &mut b).min(b.len());
            let heard = |cn0: f32| 0.5 / (1.0 + libm::expf(-(cn0 - 28.0) * (1.0 / (1 << 2) as f32)));
            b[..n]
                .iter()
                .filter_map(|&w| ferros_sys::sat_of(w))
                .map(|s| {
                    let predicted = s.cn0 == 0 && !s.used;
                    let wt = if s.used { 1.0 } else if predicted { 1.0 / (1 << 3) as f32 } else { heard(s.cn0 as f32) };
                    (s.azimuth as f32, s.elevation as f32, wt, predicted)
                })
                .collect()
        } else {
            alloc::vec::Vec::new()
        };
        // The radio's state as its driver says it (measure STATE): connected the flavour's full colour, up and searching one stop darker.
        // NFC (2026-11-24): 1 listening (the chip's tag detector), 2 a tag or a reader's field, 0 not listening (the chip being brought up again), drawn as a circle that does not run.
        let state = radio.and_then(|ri: usize| facts[33 + 8 * ri..41 + 8 * ri].iter().filter_map(|&m| ferros_sys::measure_of(m)).find(|m| m.0 == ferros_sys::measure::STATE).map(|m| m.1));
        // How many clients hold NFC open with the screen off (measure HOLDS), for its mark (`hold_mark`).
        let holds = radio.and_then(|ri: usize| facts[33 + 8 * ri..41 + 8 * ri].iter().filter_map(|&m| ferros_sys::measure_of(m)).find(|m| m.0 == ferros_sys::measure::HOLDS).map(|m| m.1)).unwrap_or(0);
        // Switched off by a tap (preference 15, the radios' bits in facts 32's order; USB is no switch).
        let switched_off = match radio {
            Some(ri) if ri < 5 => off >> ri & 1 != 0,
            _ => false,
        };
        let (flav, _) = flavour(what);
        let stop = core::f32::consts::FRAC_1_SQRT_2;
        let fill = if switched_off {
            (OFF_GREY * stop, OFF_GREY * stop, OFF_GREY * stop)
        } else if !live || (what == Corner::Nfc && state == Some(0)) {
            (OFF_GREY, OFF_GREY, OFF_GREY)
        } else if what == Corner::Battery {
            battery_flavour(facts[1])
        } else if radio.is_none() {
            (LIT_GREY, LIT_GREY, LIT_GREY)
        } else if state == Some(1) {
            (flav.0 * stop, flav.1 * stop, flav.2 * stop)
        } else {
            flav
        };
        // Light ink on the vessel's dark body: brighter while the circle is live.
        let ink = g2t_colour(if live && !switched_off { (LIVE_INK, LIVE_INK, LIVE_INK) } else { (LIGHT_INK, LIGHT_INK, LIGHT_INK) });
        // This circle's look, as one key: what it is, whether it runs and is switched off, its colours, and what it shows (the clock its time, the battery its readings, a radio its measures, which its orb and its words come from). Unchanged since its last draw, its pixels stay as they are.
        let mut key = 0x9E37_79B9_7F4A_7C15u64 ^ ci as u64;
        let mut mix = |v: u64| key = (key.rotate_left(7) ^ v).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        mix(live as u64 | (switched_off as u64) << 1 | (receiving as u64) << 2);
        mix(fill.0.to_bits() as u64 | (fill.1.to_bits() as u64) << 32);
        mix(fill.2.to_bits() as u64);
        mix(ink);
        match what {
            Corner::Clock => mix(time_h),
            Corner::Battery => facts[1..5].iter().for_each(|&f| mix(f)),
            Corner::Frames => mix(fk),
            _ => {}
        }
        if let Some(ri) = radio {
            facts[33 + 8 * ri..41 + 8 * ri].iter().for_each(|&f| mix(f));
        }
        for &(az, el, wt, predicted) in &sats {
            mix(az.to_bits() as u64 | (el.to_bits() as u64) << 32);
            mix(wt.to_bits() as u64 | (predicted as u64) << 32);
        }
        // Never 0, which is "not drawn yet".
        let key = key | 1;
        // The body's own key (`BODY`): what is drawn once and blit after (the vessel by its fill and size, and the art a radio shows switched off, or GPS's pin), never the words or numbers over it. With the orbs on, the measures they come from too.
        let art = OFF_ART && !(live && !switched_off) && matches!(what, Corner::Wifi | Corner::Bluetooth | Corner::Cellular | Corner::Nfc | Corner::Gps);
        let mut bkey = 0x9E37_79B9_7F4A_7C15u64 ^ ci as u64;
        let mut bmix = |v: u64| bkey = (bkey.rotate_left(7) ^ v).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        bmix(fill.0.to_bits() as u64 | (fill.1.to_bits() as u64) << 32);
        bmix(fill.2.to_bits() as u64 | (r.to_bits() as u64) << 32);
        bmix(ink ^ (art as u64) << 63);
        if let (true, Some(ri)) = (ORBS, radio) {
            facts[33 + 8 * ri..41 + 8 * ri].iter().for_each(|&f| bmix(f));
        }
        let bkey = bkey | 1;
        if pass == 0 {
            changed[ci] = whole || unsafe { CON_CIRCLE_KEYS[ci] } != key;
            unsafe { CON_CIRCLE_KEYS[ci] = key };
            body_changed[ci] = whole || unsafe { CON_BODY_KEYS[ci] } != bkey;
            unsafe { CON_BODY_KEYS[ci] = bkey };
            // A body that changed changes the circle's look: its region is drawn again whole.
            changed[ci] |= body_changed[ci];
            continue;
        }
        let drawing_body = body_touched[ci];
        // A screen pixel's place in the console, inside the region. WHY the bounds test: glyph and disc positions come from the layout's float geometry, and a disc's box or a glyph's edge can reach past the screen's sides or below the console's rows; an index from there would land in another row or past the buffer. WHY the region test: outside it the console holds every circle's last draw, composed already; drawing there again would lay this circle under itself.
        // Only the region's discs this circle reaches are asked at each pixel (2026-11-11: every pixel asked every disc of the region).
        let mut near = [(0f32, 0f32, 0f32); 2 * CON_CIRCLES];
        let mut nn = 0;
        for &(cx, cy, re) in &region[..nreg] {
            let s = r + REACH + re;
            if (x - cx) * (x - cx) + (y - cy) * (y - cy) < s * s {
                near[nn] = (cx, cy, re);
                nn += 1;
            }
        }
        let at = |px: i64, py: i64| -> Option<usize> {
            if px < 0 || px >= width as i64 || py < 0 || py >= rows as i64 {
                return None;
            }
            let (fx, fy) = (px as f32 + 0.5, py as f32 + 0.5);
            if whole || near[..nn].iter().any(|&(cx, cy, re)| (fx - cx) * (fx - cx) + (fy - cy) * (fy - cy) <= re * re) {
                Some(py as usize * width + px as usize)
            } else {
                None
            }
        };
        // A box of pixels (x0, x1, y0, y1) cut to the region's: only the work, as `at` alone keeps the drawing inside the region.
        let cut = |b: (i64, i64, i64, i64)| (b.0.max(rbox.0), b.1.min(rbox.1), b.2.max(rbox.2), b.3.min(rbox.3));
        // The same for the body layer: its region is the discs of the circles whose body changed (`bregion`), a part of the region; none at all while this circle's body is not drawn (an empty box).
        let mut bnear = [(0f32, 0f32, 0f32); CON_CIRCLES];
        let mut bn = 0;
        for &(cx, cy, re) in &bregion[..nbreg] {
            let s = r + REACH + re;
            if (x - cx) * (x - cx) + (y - cy) * (y - cy) < s * s {
                bnear[bn] = (cx, cy, re);
                bn += 1;
            }
        }
        let at_b = |px: i64, py: i64| -> Option<usize> {
            if px < 0 || px >= width as i64 || py < 0 || py >= rows as i64 {
                return None;
            }
            let (fx, fy) = (px as f32 + 0.5, py as f32 + 0.5);
            if whole || bnear[..bn].iter().any(|&(cx, cy, re)| (fx - cx) * (fx - cx) + (fy - cy) * (fy - cy) <= re * re) {
                Some(py as usize * width + px as usize)
            } else {
                None
            }
        };
        let cut_b = |b: (i64, i64, i64, i64)| if drawing_body { cut(b) } else { (0, -1, 0, -1) };
        // The text first: it is in front of its vessel. Since 2026-11-09 (owner: "switch to the most useful stats, similar to the battery for all the radios except for GPS") a radio on carries its name and its measures, a line each, as the battery its readings; GPS on draws its satellites' rings (`gps_rings`); a radio switched off or not running its name alone, plain text centred in the circle (owner, 2026-11-17: "For the radio icons, let's just put the plaintext in the circle rather than the waves for now when off. LTE, WiFi, etc."; its field and GPS's pin before, kept behind `OFF_ART`). Before 2026-11-09: a radio carried words only while off (2026-11-07), its orb speaking for it on (`ORBS`), and its numbers are on its detail page. The clock and the battery keep theirs.
        {
            let mut lines = [Txt::new(); 9];
            let mut nl = 1;
            // The battery: its charge as the name, then the cell's voltage, the current (+ charging), their product and the temperature, as the gauge measures them (facts 1-4: per cent, hundredths of a degree, µV, µA).
            let mut charge = Txt::new();
            if what == Corner::Battery && facts[1] != u64::MAX {
                // A share of the whole charge in the device's base (tatau: Arabic a percentage, hex its fraction digits, dozenal after the point).
                let _ = tatau::share(&mut charge, ferros_sys::numbers(tatau::Style::Glyphs), facts[1], 100, 2);
                let (cc, uv, ua) = (facts[2] as i64, facts[3] as i64, facts[4] as i64);
                lines[nl].num(uv, 1_000_000, 3).s(" V");
                nl += 1;
                if ua >= 0 {
                    lines[nl].s("+");
                }
                lines[nl].num(ua, 1000, 0).s(" mA");
                nl += 1;
                lines[nl].num(uv * ua / 1_000_000, 1_000_000, 2).s(" W");
                nl += 1;
                lines[nl].num(cc, 100, 1).s(" \u{B0}C");
                nl += 1;
            }
            // The frame counter: frames a second as the name, then the time a frame took.
            let mut fps = Txt::new();
            if what == Corner::Frames {
                nl = frame_lines(fw, &mut fps, &mut lines, nl);
            }
            let mut tech = None;
            if let Some(ri) = radio {
                for &m in &facts[33 + 8 * ri..41 + 8 * ri] {
                    let Some((kind, v)) = ferros_sys::measure_of(m) else { continue };
                    match kind {
                        ferros_sys::measure::STATE => {}
                        ferros_sys::measure::TECH => tech = Some(v),
                        _ => {}
                    }
                }
            }
            // A radio on: its most useful measures (`radio_lines`).
            if live && !switched_off && (what != Corner::Gps || receiving) {
                if let Some(ri) = radio {
                    nl = radio_lines(what, &facts[33 + 8 * ri..41 + 8 * ri], state, &mut lines, nl);
                }
            }
            let name: &str = match what {
                Corner::Clock => time,
                // Off, cellular has no technology to name: LTE, its usual short name (owner, 2026-11-17).
                Corner::Cellular if !(live && !switched_off) => "LTE",
                Corner::Cellular => match tech {
                    Some(14) => "LTE",
                    Some(20) => "NR",
                    _ => "cell",
                },
                Corner::Wifi => "WiFi",
                Corner::Bluetooth => "BT",
                Corner::Nfc => "NFC",
                Corner::Gps => "GPS",
                Corner::Usb => "USB",
                Corner::Battery if charge.n > 0 => charge.str(),
                Corner::Battery => "batt",
                Corner::Frames => fps.str(),
                Corner::Deck | Corner::Back | Corner::Spare => "",
            };
            // A client holds NFC open with the screen off (nfc op 12, measure HOLDS; owner, 2026-11-24): the mark inside the rim, so the person sees it before the screen goes dark.
            if what == Corner::Nfc && live && !switched_off && holds > 0 {
                hold_mark(x, y, r * (1.0 - 2.0 * VESSEL_DEPTH), &mut |px, py| at(px, py), console, cut);
            }
            if what == Corner::Gps && live && !switched_off && !sats.is_empty() {
                gps_rings(&sats, x, y, r * (1.0 - 2.0 * VESSEL_DEPTH), flav, &mut |px, py| at(px, py), console, cut);
            } else if OFF_ART && what == Corner::Gps && !(live && !switched_off) {
                // GPS switched off shows its symbol, not its name (owner, 2026-11-07: "the classic teardrop with a hole punch"): a map pin, the convex hull of a round head and the tip below it (its sides the tangents from the tip), a hole through the head's centre, in the ink, its edge the C∞ step across two pixels. By its signed distance (the orb crate's `pin_sd`, in the circle's radius, the one tools/tune's orbs page draws), so it is sharp at any size.
                let (a, l) = (r * 0.3, r * 0.6);
                // The head's centre, so the pin from the head's top to the tip sits centred in the circle.
                let (cx, cy) = (x, y - (l - a) * 0.5);
                let (x0, x1, y0, y1) = cut_b(((cx - a - 2.0) as i64, (cx + a + 2.0) as i64, (cy - a - 2.0) as i64, (cy + l + 2.0) as i64));
                for py in y0..=y1 {
                    for px in x0..=x1 {
                        let Some(i) = at_b(px, py) else { continue };
                        let sd = orb::sky::pin_sd((px as f32 + 0.5 - x) / r, (py as f32 + 0.5 - y) / r) * r;
                        let cov = draw::bump_step((1.0 - sd) * 0.5);
                        body[i] = body[i].under(ink | ((cov * 65535.0) as u64) << 48, BlendMode::Normal);
                    }
                }
            } else if OFF_ART && matches!(what, Corner::Wifi | Corner::Bluetooth | Corner::Cellular | Corner::Nfc) && !(live && !switched_off) {
                // The radio's own field, switched off, in the ink and posterised to near black and white (owner, 2026-11-07): WiFi a single emitter's waves; Bluetooth the same waves from two poles side by side, interfering (owner, 2026-11-08: "like the wifi icon but has two poles instead of one"); cellular a mesh of emitters at random places, their ripples interfering; NFC the magnetic dipole's field lines, the figure-eight, its light falling off with the log of the distance. Posterised by tanh (the bands near flat, their edges C∞); faded out before the rim by the C∞ bump exp(1 − 1/(1 − t²)).
                let ri = r * (1.0 - 2.0 * VESSEL_DEPTH);
                let post = |v: f32| 0.5 + 0.5 * libm::tanhf((1 << 2) as f32 * v);
                let env = |q2: f32| {
                    let t2 = q2 / (ri * ri);
                    if t2 >= 1.0 { 0.0 } else { libm::expf(1.0 - 1.0 / (1.0 - t2)) }
                };
                let tau = core::f32::consts::TAU;
                // Cellular's emitters: fixed places (a hash of their number) inside the inner disc, each with its own phase.
                let emitters: [(f32, f32, f32); 6] = core::array::from_fn(|k| {
                    let h = (k as u64 + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15);
                    let u = |s: u32| ((h >> s) & 0xFFFF) as f32 * (1.0 / 65536.0);
                    let (a, rr) = (tau * u(0), 0.7 * libm::sqrtf(u(16)));
                    (rr * libm::cosf(a) * ri, rr * libm::sinf(a) * ri, tau * u(32))
                });
                let field = |dx: f32, dy: f32| -> f32 {
                    match what {
                        Corner::Wifi => {
                            // The emitter a little below the centre, its wavelength a third of the field, the 2-D wave's amplitude falling as 1/√d.
                            let lam = ri * (1.0 / 3.0);
                            let d = libm::sqrtf(dx * dx + (dy - ri * 0.35) * (dy - ri * 0.35));
                            post(libm::sinf(tau * d / lam) / libm::sqrtf(1.0 + d / lam))
                        }
                        Corner::Bluetooth => {
                            // WiFi's wave from two poles in phase, either side of WiFi's emitter at a third of a wavelength's spacing each way: their fringes fan out between and around them. The sum over √2 keeps one pole's amplitude.
                            let lam = ri * (1.0 / 3.0);
                            let (sx, sy) = (lam * (1.0 / 3.0), dy - ri * 0.35);
                            let d0 = libm::sqrtf((dx - sx) * (dx - sx) + sy * sy);
                            let d1 = libm::sqrtf((dx + sx) * (dx + sx) + sy * sy);
                            let w = |d: f32| libm::sinf(tau * d / lam) / libm::sqrtf(1.0 + d / lam);
                            post((w(d0) + w(d1)) * core::f32::consts::FRAC_1_SQRT_2)
                        }
                        Corner::Cellular => {
                            let lam = ri * (1.0 / (1 << 2) as f32);
                            let mut s = 0.0;
                            for &(ex, ey, ph) in &emitters {
                                let d = libm::sqrtf((dx - ex) * (dx - ex) + (dy - ey) * (dy - ey));
                                s += libm::cosf(tau * d / lam + ph) / libm::sqrtf(1.0 + d / lam);
                            }
                            post(s * libm::sqrtf(1.0 / 6.0))
                        }
                        _ => {
                            // The dipole upright at the centre: its field lines ρ = C sin²θ, banded by the stream function sin²θ/ρ; ρ softened by a small core so the centre is finite.
                            let (ux, uy) = (dx / ri, dy / ri);
                            let core2 = 1.0 / (1 << 6) as f32;
                            let rho = libm::sqrtf(ux * ux + uy * uy + core2);
                            let psi = (ux * ux / (rho * rho)) / rho;
                            // The light by the distance: the log falloff (ln(1/ρ) over its range), or, NFC_INV_SQ, the inverse square.
                            let light = if NFC_INV_SQ { core2 / (rho * rho) } else { libm::logf(1.0 / rho) / libm::logf(1.0 / libm::sqrtf(core2)) };
                            post(libm::sinf(tau * (1 << 1) as f32 * psi)) * light
                        }
                    }
                };
                let (x0, x1, y0, y1) = cut_b(((x - ri) as i64, (x + ri) as i64 + 1, (y - ri) as i64, (y + ri) as i64 + 1));
                for py in y0..=y1 {
                    for px in x0..=x1 {
                        let Some(i) = at_b(px, py) else { continue };
                        let (dx, dy) = (px as f32 + 0.5 - x, py as f32 + 0.5 - y);
                        let a = field(dx, dy) * env(dx * dx + dy * dy);
                        body[i] = body[i].under(ink | ((a * 65535.0) as u64) << 48, BlendMode::Normal);
                    }
                }
            } else if !name.is_empty() {
                // The clock: the date over the time, inside the calendar's rings (`CAL_TEXT` of the circle), the two lines alike.
                let clock = what == Corner::Clock;
                if clock {
                    lines[0].s(cal.date.str());
                    lines[1].s(name);
                    nl = 2;
                } else {
                    lines[0].s(name);
                }
                let r = if clock { r * CAL_TEXT } else { r };
                let eng = unsafe { (*(&raw mut CON_GLYPHS)).as_mut().expect("console glyphs") };
                // The lines stacked about the centre, a pitch each; each line as large as fits its own chord (seven tenths of the circle's width at the line's far edge), the name half again as large as a measure.
                let weight = |j: usize| if j == 0 && nl > 1 && !clock { 1.5 } else { 1.0 };
                let total: f32 = (0..nl).map(weight).sum();
                // The clock's two lines close together (owner, 2026-11-10: "bigger text and put the text spacing much closer together"): a pitch of half its text radius each, the glyphs a fifth larger than the pitch.
                let pitch = if clock { r * 0.5 } else if nl == 1 { r * 0.66 } else { r * 1.5 / total };
                let size = if clock { 1.2 } else { 0.9 };
                let mut top_y = y - pitch * total * 0.5;
                for j in 0..nl {
                    let text = lines[j].str();
                    let lh = pitch * weight(j);
                    let far = libm::fabsf(top_y - y).max(libm::fabsf(top_y + lh - y));
                    // The lines span 1.5 r about the centre, so a line's far edge is at most 0.75 r out and the root's argument stays positive.
                    let chord = 2.0 * libm::sqrtf(r * r - far * far) * 0.7;
                    let mut px = lh * size;
                    let tw0 = eng.width(text, px);
                    if tw0 > chord {
                        px *= chord / tw0;
                    }
                    let tw = eng.width(text, px);
                    let base = top_y + lh * 0.5 + px * 0.36;
                    eng.cover(text, x - tw * 0.5, base, px, (1.0, 0.0), |gx, gy, a| {
                        if let Some(i) = at(gx, gy) {
                            // The glyph's 16-bit coverage is the ink's α.
                            console[i] = console[i].under(ink | (a as u64) << 48, BlendMode::Normal);
                        }
                    });
                    top_y += lh;
                }
            }
            // The calendar's rings, behind the clock's text (front to back): outermost the year's months, then the week, then the day (dozenal, the time's first place, one turn a day) or the twelve hours (the hour hand, two turns a day). Each a sweep from twelve o'clock to where it stands, lighter than the rest of its ring, with a tick at each of its divisions in front; every edge the C∞ step across a pixel's width.
            if what == Corner::Clock && live {
                let ri = r * (1.0 - 2.0 * VESSEL_DEPTH);
                let tau = core::f32::consts::TAU;
                let (x0, x1, y0, y1) = cut(((x - ri) as i64, (x + ri) as i64 + 1, (y - ri) as i64, (y + ri) as i64 + 1));
                for py in y0..=y1 {
                    for px in x0..=x1 {
                        let Some(i) = at(px, py) else { continue };
                        let (dx, dy) = (px as f32 + 0.5 - x, py as f32 + 0.5 - y);
                        let d = libm::sqrtf(dx * dx + dy * dy);
                        // The turn's fraction clockwise from twelve o'clock, 0 to 1.
                        let a = libm::atan2f(dx, -dy);
                        let f = if a < 0.0 { a + tau } else { a } * (1.0 / tau);
                        for (k, &(frac, ticks)) in cal.rings.iter().enumerate() {
                            let (r1, r0) = (ri * CAL_RINGS[k].0, ri * CAL_RINGS[k].1);
                            let band = draw::bump_step(r1 - d + 0.5) * draw::bump_step(d - r0 + 0.5);
                            if band <= 0.0 {
                                continue;
                            }
                            // Arc lengths in pixels at this radius: past the start of the sweep (twelve o'clock) and short of its end.
                            let swept = draw::bump_step(f * tau * d + 0.5) * draw::bump_step((frac - f) * tau * d + 0.5);
                            let g = f * ticks as f32;
                            let off = libm::fabsf(g - libm::roundf(g)) * (tau / ticks as f32) * d;
                            let tick = draw::bump_step(1.0 - off);
                            let level = CAL_SWEPT * swept + CAL_REST * (1.0 - swept);
                            console[i] = console[i].under(ink | ((band * tick * 65535.0) as u64) << 48, BlendMode::Normal);
                            console[i] = console[i].under(ink | ((band * level * 65535.0) as u64) << 48, BlendMode::Normal);
                        }
                    }
                }
            }
        }
        // Then the vessel, under its text (the orb crate's `Vessel`, the defaults of tools/tune's orbs page; owner, 2026-11-07: Lumis's camera-picker button made round): each channel of the fill a ring of its own at its own depth from the edge (blue outermost, red innermost: a prism; a channel the fill does not have draws nothing), Lumis's shape made smooth (a cliff on its outer side, a tail e-folding every λ on its inner) widened by the pixel's footprint, the outermost ring the fill has at half its light exactly at the circle's radius (its cliff is the circle's edge, so tangent circles meet rim to rim at the tangent point) and nothing drawn outside; then under them the body, the fill four stops darker, opaque but for a sixteenth, rising by a logistic under the green ring. Between the edge and the body the scene shows through. Every term C∞.
        // Only when this circle's body is drawn again (its fill, its art or its size changed; owner, 2026-11-11: "they get drawn once into a buffer and then that circle RGBA just gets blit"), into the body layer (`BODY`); a redraw of its words alone takes the body as it is (the blit after the loop).
        if !drawing_body {
            continue;
        }
        unsafe { CON_BODIES += 1 };
        let fl = [fill.0, fill.1, fill.2].map(|v| { let c = v * (1.0 / 16384.0); c * c });
        let vessel = orb::Vessel::new(fl, VESSEL_DEPTH, VESSEL_LAMBDA, VESSEL_SHARP, VESSEL_SEP, 0.0, 4.0);
        let fs = 1.0 / r;
        // The vessel depends on the distance from the centre alone, so its two layers (the rings, the body) are worked out once a draw for each sixteenth of a pixel of radius, and each pixel is then a root and a lookup. Worked out per pixel, the transcendentals cost 33 ms a console draw (2026-11-07, measured), a stutter at every battery reading.
        const SUB: f32 = (1 << 4) as f32;
        let n = ((r + 2.0) * SUB) as usize;
        let mut lut = alloc::vec![(0u64, 0u64); n];
        for (j, e) in lut.iter_mut().enumerate() {
            *e = vessel.at(1.0 - (j as f32 + 0.5) * (1.0 / SUB) * fs, fs);
        }
        // The orb, between the rings and the body as tools/tune's orbs page layers it (the rings are the glass, in front), on a live radio not switched off: its grid made again only when its measures changed (`ORB_GRIDS`), each pixel read from it. A circle with text (off, or no radio) has none, so the text and the orb never meet.
        let orb_grid: Option<&[u64]> = match radio {
            Some(ri) if ORBS && live && !switched_off => unsafe {
                let (key, base, len) = ORB_GRIDS[ri];
                if base == 1 {
                    None
                } else {
                    let look = orb_look(ri, &facts[33 + 8 * ri..41 + 8 * ri], state.unwrap_or(1));
                    let grid = core::slice::from_raw_parts_mut(base as *mut u64, len);
                    let k = orb_key(&look, r);
                    if k != key {
                        let t_orb = ferros_sys::now();
                        orb::look::grid_fill(&orb::Prep::new(&look), r, ORB_STEP, grid);
                        ORB_GRIDS[ri].0 = k;
                        ORB_MADE[0] += crate::us_since(t_orb);
                        ORB_MADE[1] += 1;
                    }
                    Some(&*grid)
                }
            },
            _ => None,
        };
        let t_ves = ferros_sys::now();
        let (x0, x1, y0, y1) = cut_b(((x - r - 1.0) as i64, (x + r + 1.0) as i64, (y - r - 1.0) as i64, (y + r + 1.0) as i64));
        // A circle whose reach meets the region only past its box (its last pixel and a half, where the vessel is nothing) has nothing to draw there.
        if x0 > x1 || y0 > y1 {
            continue;
        }
        // The orb's row (its composites across the box, read from the grid a row at a time) and the read's column scratch, from the worker's arena for this draw.
        let mut orb_row = alloc::vec![0u64; if orb_grid.is_some() { (x1 - x0 + 1) as usize } else { 0 }];
        let mut orb_col = alloc::vec![[0u64; 2]; if orb_grid.is_some() { orb::look::grid_side(r, ORB_STEP) } else { 0 }];
        for py in y0..=y1 {
            let dy = py as f32 + 0.5 - y;
            if let Some(g) = orb_grid {
                // Every pixel of the box is within r + 1.5 of the centre in each axis, which is all `grid_read_row` asks.
                orb::look::grid_read_row(g, r, ORB_STEP, x0 as f32 + 0.5 - x, dy, &mut orb_row, &mut orb_col);
            }
            for px in x0..=x1 {
                let Some(i) = at_b(px, py) else { continue };
                let dx = px as f32 + 0.5 - x;
                // The box's corners lie past r + 2 (outside the circle, where the vessel is nothing): their entries are past the table's end.
                let Some(&(ring, inner)) = lut.get((libm::sqrtf(dx * dx + dy * dy) * SUB) as usize) else { continue };
                let mut c = body[i].under(ring, BlendMode::Normal);
                if orb_grid.is_some() {
                    c = c.under_premult(orb_row[(px - x0) as usize], BlendMode::Normal);
                }
                body[i] = c.under(inner, BlendMode::Normal);
            }
        }
        unsafe { VESSEL_US[orb_grid.is_some() as usize] += crate::us_since(t_ves) };
    }
    if pass == 0 {
        // The region: every changed circle's disc out to its reach, where it is and where it was last drawn (a quick circle moves), emptied, its rows owed a decode; and the circles that reach into it, to be drawn there.
        for (ci, &(cx, cy, cr, _)) in circles[..n].iter().enumerate() {
            if !changed[ci] {
                continue;
            }
            let was = unsafe { CON_CIRCLE_AT[ci] };
            unsafe { CON_CIRCLE_AT[ci] = (cx, cy, cr) };
            for (j, (x, y, r)) in [(cx, cy, cr), was].into_iter().enumerate() {
            // Nothing drawn there (a quick circle shut, or never drawn), or its last place the same as now.
            if r <= 0. || (j == 1 && was == (cx, cy, cr)) {
                continue;
            }
            let re = r + REACH;
            region[nreg] = (x, y, re);
            nreg += 1;
            let (bx0, bx1, by0, by1) = ((x - re) as i64, (x + re) as i64, (y - re) as i64, (y + re) as i64);
            rbox = (rbox.0.min(bx0), rbox.1.max(bx1), rbox.2.min(by0), rbox.3.max(by1));
            // WHY the bounds: a disc's box reaches past the screen's sides and, for a circle near the console's foot, below its rows; only the console's own pixels are emptied.
            for py in by0.max(0)..=by1.min(rows as i64 - 1) {
                for px in bx0.max(0)..=bx1.min(width as i64 - 1) {
                    let (dx, dy) = (px as f32 + 0.5 - x, py as f32 + 0.5 - y);
                    if dx * dx + dy * dy <= re * re {
                        console[py as usize * width + px as usize] = 0;
                    }
                }
            }
            // WHY the bounds: as above, only the console's rows are owed a decode.
            if by0.max(0) <= by1.min(rows as i64 - 1) {
                dirty_lo = dirty_lo.min(by0.max(0) as usize);
                dirty_hi = dirty_hi.max(by1.min(rows as i64 - 1) as usize + 1);
            }
            }
        }
        for (cj, &(xj, yj, rj, _)) in circles[..n].iter().enumerate() {
            touched[cj] = region[..nreg].iter().any(|&(x, y, re)| {
                let s = rj + REACH + re;
                (xj - x) * (xj - x) + (yj - y) * (yj - y) < s * s
            });
        }
        // The bodies' region: every circle whose body changed, its disc out to its reach, emptied in the body layer; and the circles whose bodies reach into it, drawn there again.
        for (ci, &(x, y, r, _)) in circles[..n].iter().enumerate() {
            if !body_changed[ci] || y >= height as f32 * 0.5 {
                continue;
            }
            let re = r + REACH;
            bregion[nbreg] = (x, y, re);
            nbreg += 1;
            // WHY the bounds: as the console's, only the layer's own pixels are emptied.
            for py in ((y - re) as i64).max(0)..=((y + re) as i64).min(rows as i64 - 1) {
                for px in ((x - re) as i64).max(0)..=((x + re) as i64).min(width as i64 - 1) {
                    let (dx, dy) = (px as f32 + 0.5 - x, py as f32 + 0.5 - y);
                    if dx * dx + dy * dy <= re * re {
                        body[py as usize * width + px as usize] = 0;
                    }
                }
            }
        }
        for (cj, &(xj, yj, rj, _)) in circles[..n].iter().enumerate() {
            body_touched[cj] = bregion[..nbreg].iter().any(|&(x, y, re)| {
                let s = rj + REACH + re;
                (xj - x) * (xj - x) + (yj - y) * (yj - y) < s * s
            });
        }
    }
    }
    // The bodies blit under the words and numbers, pixel for pixel, over the region (front to back: what the circles show, then their bodies under it).
    let t_blit = ferros_sys::now();
    if nreg > 0 {
        // WHY the bounds: the region's discs reach past the screen's sides and below the console's rows; only its own pixels are composed.
        for py in rbox.2.max(0)..=rbox.3.min(rows as i64 - 1) {
            let fy = py as f32 + 0.5;
            for px in rbox.0.max(0)..=rbox.1.min(width as i64 - 1) {
                let fx = px as f32 + 0.5;
                if whole || region[..nreg].iter().any(|&(cx, cy, re)| (fx - cx) * (fx - cx) + (fy - cy) * (fy - cy) <= re * re) {
                    let i = py as usize * width + px as usize;
                    console[i] = console[i].under(body[i], BlendMode::Normal);
                }
            }
        }
    }
    unsafe { CON_BLIT_US += crate::us_since(t_blit) };
    // The worker's own heap: this draw's tables and glyphs gone (`CON_HEAP`, the render thread's bump untouched). Measured first: the most it held (the orbs' grids below its mark included).
    unsafe { CON_PEAK = CON_PEAK.max(CON_HEAP.used()) };
    CON_HEAP.reset();
    unsafe {
        CONSOLE_US[0] += crate::us_since(t_draw);
        CONSOLE_US[1] += 1;
        if CONSOLE_US[1] == 32 {
            let mut l = Log { grants: PANIC_GRANTS, buf: [0; 256], n: 0 };
            l.s(b"display: console: 32 draws, ");
            l.dec(CONSOLE_US[0] / 32);
            l.s(b" us each; moved: time ");
            for (j, name) in [b"" as &[u8], b", radios ", b", battery ", b", links ", b", switches "].iter().enumerate() {
                l.s(name);
                l.dec(CONSOLE_WHY[j] as u64);
            }
            // The orbs made again (a radio's measures changed), their time, and the worker's arena at its fullest.
            l.s(b"; orbs ");
            l.dec(ORB_MADE[1]);
            l.s(b" in ");
            l.dec(ORB_MADE[0]);
            l.s(b" us; vessels ");
            l.dec(VESSEL_US[0] / 32);
            l.s(b" + ");
            l.dec(VESSEL_US[1] / 32);
            l.s(b" us a draw; arena ");
            l.dec(CON_PEAK as u64 >> 10);
            l.s(b" KiB; bodies drawn ");
            l.dec(CON_BODIES);
            l.s(b", their blit ");
            l.dec(CON_BLIT_US / 32);
            l.s(b" us a draw\n");
            l.flush();
            CONSOLE_US = [0; 2];
            CONSOLE_WHY = [0; 5];
            ORB_MADE = [0; 2];
            VESSEL_US = [0; 2];
            CON_BODIES = 0;
            CON_BLIT_US = 0;
            CON_PEAK = 1;
        }
        CON_ROWS = if whole { (0, rows) } else { (dirty_lo, dirty_hi) };
    }
    true
}

/// The rectangle the last frame drew (cleared before the next one draws), and the one this frame is drawing.
static mut PREV_DMG: draw::Rect = draw::Rect { x0: 0, y0: 0, x1: 4096, y1: 4096 };
static mut CUR_DMG: draw::Rect = draw::Rect::EMPTY;
/// What the GPU composes of a scene's circle (its buffer or its puck's square, and its glow), as the last whole scene left it: the pixels it reaches, and what it was (`DeckStamp`). A circle whose stamp stands shows the same pixels, and the scene owes none of them; one that changed owes where it was and where it is (owner, 2026-12-13: "Your call on the compose only. bench and test always."). `DECK_SEEN_OK`: the list is of the frame on the glass.
static mut DECK_SEEN: [(draw::Rect, DeckStamp); 256] = [(draw::Rect::EMPTY, DECK_NONE); 256];
static mut DECK_SEEN_OK: bool = false;
/// The scene under way's list, set against `DECK_SEEN` at its end and then copied over it. A static and not the scene's own variable: the list is some 20 KiB, and on the render thread's stack it left too little under it for the lettering (the Pro, 2026-12-13, eff01928: swash's outline scaler's first touch of its frame faulted on the first drag, four starts running).
static mut DECK_NOW: [(draw::Rect, DeckStamp); 256] = [(draw::Rect::EMPTY, DECK_NONE); 256];
/// Who composes the circle (0 the canvas or no one, 1 its own buffer, 2 its puck's square) and that one's count of changes (sized.rs `serial`, puck.rs `serial`), and its glow as the scene tells it (centre, radius, colour, peak, reach divisor, multiply).
#[derive(Clone, Copy, PartialEq, Eq)]
struct DeckStamp {
    kind: u8,
    serial: u64,
    glow: Option<(i64, i64, i64, u32, u32, i64, u32)>,
}
const DECK_NONE: DeckStamp = DeckStamp { kind: 0, serial: 0, glow: None };

/// A 10-bit pixel as the hardware takes it once DMA, DPP and HDR-common agree (measured with the kernel's `Panel::set_10bit`, gone since 2026-11-22; DISPLAY.md): B[31:22] G[21:12] R[11:2] A[1:0]; the panel's channels that are off (`CHANNELS`, op 63) at code 0.
#[inline(always)]
fn pack10(r: u32, g: u32, b: u32) -> u32 {
    (b << 22 | g << 12 | r << 2 | 3) & word_mask()
}

/// The canvas thru the present with the spatial dither only (temporal off): phase 0's thresholds, 16 pixels a step (neon.rs `present16`), a row at a time thru a cached buffer, then one wide copy into the non-cacheable framebuffer.
fn publish10(back: &[Px], screen: &mut [u32], width: usize, _tabs: &neon::Odt) {
    // The hit map with it (hit.rs): this path publishes the whole screen, with no phases to write it in.
    hit::refresh(width, back.len() / width, draw::Rect::full(width, back.len() / width));
    let mut row = [0u32; 4096];
    let w16 = width & !15;
    let cm = neon::Chans::new(CHANNELS.load(Ordering::Relaxed));
    let pr = present::now();
    for (y, (src, dst)) in back.chunks(width).zip(screen.chunks_mut(width)).enumerate() {
        let (t0, t1) = neon::row_thresholds(y, 0);
        unsafe {
            let mut x = 0;
            while x < w16 {
                present::canvas16(&pr, src.as_ptr().add(x), row.as_mut_ptr().add(x), t0, t1, cm);
                x += 16;
            }
            // The row's tail past the whole blocks (akita's last 8 columns), from a padded copy: the row's own pixels and black past them, so nothing is read past the row.
            if w16 < width {
                let mut pad = [0u64; 16];
                pad[..width - w16].copy_from_slice(&src[w16..]);
                present::canvas16(&pr, pad.as_ptr(), row.as_mut_ptr().add(w16), t0, t1, cm);
            }
        }
        dst.copy_from_slice(&row[..width]);
    }
}

/// The ramps (op 21): straight from 16-bit working values to the panel, to see the present stage do its whole job. Columns, left to right, each a ramp from the top (black) to the bottom (the owner, 2026-10-22: vertical, for the longer run between steps), with 4-pixel white lines between them: grey to white dithered, and undithered (the fraction dropped); near-black (v to 1/8, light to 1/64 of white) dithered, undithered, and as an 8-bit canvas would hand it over (v in 1/255 steps); the headroom (v to 4.0, light to 16× white) through the roll-off; then red, green and blue to white. Written into every phase frame, each with its own thresholds (or the one framebuffer, spatial only).
fn ramps(outs: &mut [&mut [u32]], width: usize, height: usize, lut: &[u16], only: Option<usize>) {
    const COLS: usize = 9;
    const LINE: usize = 4;
    let col = (width - LINE * (COLS + 1)) / COLS;
    // One column alone (the owner, 2026-10-22: the dim ones against black, without their bright neighbours): a strip three eighths of the width down the middle, a thin white line each side, black elsewhere.
    let strip = width * 3 / 8;
    let (s0, s1) = ((width - strip) / 2, (width + strip) / 2);
    let n = outs.len();
    let mut rows = [[0u32; 1344]; PHASES];
    let w = width.min(1344);
    for y in 0..height {
        // The ramp's position, 0..=65535 down the height.
        let f = (y as u32 * 65535 / (height as u32 - 1)) as u32;
        for x in 0..w {
            let (k, inside, black) = match only {
                Some(k) => (k, x >= s0 && x < s1, x + LINE < s0 || x >= s1 + LINE),
                None => {
                    let k = x.saturating_sub(LINE) / (col + LINE);
                    (k, x >= LINE && (x - LINE) % (col + LINE) < col && k < COLS, false)
                }
            };
            let (v, dither, chan) = if black {
                (0u32, false, 3usize)
            } else if !inside {
                (16384u32, true, 3usize)
            } else {
                let (top, dither, eight) = match k {
                    0 | 1 => (16384u32, k == 0, false),
                    2 | 3 | 4 => (2048, k != 3, k == 4),
                    5 => (65535, true, false),
                    _ => (16384, true, false),
                };
                let mut v = f * top / 65535;
                if eight {
                    v = (v * 255 + 8192) / 16384 * 16384 / 255;
                }
                (v, dither, match k { 6 => 0, 7 => 1, 8 => 2, _ => 3 })
            };
            let base = lut[v.min(65535) as usize] as u32;
            let e = e_code_q15();
            let q4 = [base * e[0] >> 15, base * e[1] >> 15, base * e[2] >> 15];
            for (p, row) in rows.iter_mut().enumerate().take(n) {
                let th = if !dither { 0 } else if n == PHASES { threshold(x, y, p) } else { BAYER[y & 3][x & 3] as u32 * 4 };
                let c = |ch: usize| dither8(q4[ch], th);
                row[x] = match chan {
                    0 => pack10(c(0), 0, 0),
                    1 => pack10(0, c(1), 0),
                    2 => pack10(0, 0, c(2)),
                    _ => pack10(c(0), c(1), c(2)),
                };
            }
        }
        for (p, out) in outs.iter_mut().enumerate() {
            out[y * width..y * width + w].copy_from_slice(&rows[p][..w]);
        }
    }
}

/// The finished frame out to the framebuffer. There is no black pass: the layer is BGRX, so the panel never sees the alpha byte, an empty pixel (0) already shows black, and black blended under an antialiased edge adds nothing to its colour — only to the alpha the panel ignores. The pass that did it cost 15-25 ms a frame and changed no visible pixel (2026-10-22).
fn publish(back: &[Px], screen: &mut [u32]) {
    // The hit map with it, as `publish10` writes it.
    let (w, h) = unsafe { SCREEN_WH };
    hit::refresh(w as usize, h as usize, draw::Rect::full(w as usize, h as usize));
    // Thru the present (present.rs), the code is the panel value's high byte.
    let c8 = |v: u64| (v >> 8 & 0xFF) as u32;
    // The panel's channels that are off (`CHANNELS`, op 63) at 0, in this path's XRGB bytes.
    let m = CHANNELS.load(Ordering::Relaxed);
    let keep = 0xFF00_0000 | (m & 1) * 0xFF << 16 | (m >> 1 & 1) * 0xFF << 8 | (m >> 2 & 1) * 0xFF;
    let pr = present::now();
    for (d, s) in screen.chunks_mut(16).zip(back.chunks(16)) {
        let mut c = [0u64; 16];
        c[..s.len()].copy_from_slice(s);
        unsafe { present::panel16(&pr, c.as_ptr(), c.as_mut_ptr(), 0) };
        for (d, &p) in d.iter_mut().zip(c.iter()) {
            *d = (0xFF00_0000 | c8(p) << 16 | c8(p >> 16) << 8 | c8(p >> 32)) & keep;
        }
    }
}

fn isqrt(v: i64) -> i64 {
    if v <= 0 {
        return 0;
    }
    let mut x = v;
    let mut y = (x + 1) / 2;
    while y < x {
        x = y;
        y = (x + v / x) / 2;
    }
    x
}



// ---------------------------------------------------------------- the receive thread and the request ring
//
// Two threads (KERNEL.md "Threads, interrupts and cores": receive and work are different threads). The receive thread blocks in `recv` and never touches hardware or the canvas: it answers `5` (the query) from statics, and puts every other message into this ring for the render thread, replying at once — so a client's call costs microseconds whatever the panel is doing. A frame (op 14, or a batch, 15) that arrives while the previous frame still waits in the ring replaces it: the client outran the renderer, and only the newest scene matters. The dev and hardware ops that answer with data (a DSI read, "moved") wait for the render thread to run them and reply with its result.
const RING: usize = 16;
/// A message taken in place: one this long or shorter needs no room of its own (`Room`).
const SLOT: usize = 4096;

/// A run of bytes grown by the arc as its messages need (docs/NO-CEILINGS.md decision 5, founding rule 3: no fixed message size), never given back: it holds the most it was asked to.
/// One thread writes each room at a time (the ring's slots are handed over by `RING_HEAD` and `RING_TAIL`).
/// A grow maps a fresh run at the arc's top and the old one is left behind, so a room that keeps growing costs at most twice its largest message (each run a power of two).
#[derive(Clone, Copy)]
struct Room {
    at: usize,
    cap: usize,
}
const NO_ROOM: Room = Room { at: 0, cap: 0 };
impl Room {
    /// At least `n` bytes: false when the arc refuses (the device out of memory), the room as it was.
    fn fit(&mut self, n: usize) -> bool {
        if n <= self.cap {
            return true;
        }
        match ferros_sys::arc::grow(n.next_power_of_two()) {
            Ok((top, was)) => {
                self.at = ferros_sys::arc_base() as usize + was;
                self.cap = top - was;
                true
            }
            Err(_) => false,
        }
    }
    /// At least `n` bytes with its first `keep` as they were (copied into the new run when it grows).
    fn fit_keep(&mut self, n: usize, keep: usize) -> bool {
        if n <= self.cap {
            return true;
        }
        let was = *self;
        if !self.fit(n) {
            return false;
        }
        self.get_mut(keep).copy_from_slice(was.get(keep));
        true
    }
    /// Its first `n` bytes (`n` at most what `fit` was given).
    fn get(&self, n: usize) -> &[u8] {
        // WHY: a room never grown has no run (`at` 0), and a slice of none must not be made from a null pointer; only an empty one is asked of it.
        if n == 0 {
            return &[];
        }
        // SAFETY: `at` is the start of `cap` bytes this process grew its arc by, held by this room alone, and `n` <= `cap` (the caller fitted it).
        unsafe { core::slice::from_raw_parts(self.at as *const u8, n) }
    }
    fn get_mut(&mut self, n: usize) -> &mut [u8] {
        if n == 0 {
            return &mut [];
        }
        // SAFETY: as `get`.
        unsafe { core::slice::from_raw_parts_mut(self.at as *mut u8, n) }
    }
}
/// The heap of what is kept across frames and requests in lists that grow (`Kept`): a bump of its own that is never reset, grown by the arc, any thread's under `KEEP_LOCK`.
/// WHY not the global heap: that is the render thread's bump, thrown away after every frame's scratch (`ALLOC.reset`) and moved by no other thread; a `Vec` in a static, or one pushed to on the pucks' receive thread, lies in bytes the next glyph is drawn into.
/// On the Pro, 2026-12-29, that was an orb's entry read back as pixel words (token G#FEFFFE), dropped as soon as it was made, and no key picture on any card.
static KEEP: Bump = BUMP_NONE;
static KEEP_LOCK: AtomicBool = AtomicBool::new(false);

/// `bytes` of the kept heap, aligned to 16, never given back. The device out of memory is a panic that says so, as a failed allocation is.
fn keep(bytes: usize) -> usize {
    while KEEP_LOCK.compare_exchange_weak(false, true, Ordering::Acquire, Ordering::Relaxed).is_err() {
        core::hint::spin_loop();
    }
    // SAFETY: the bump's words are this lock's; set up at the first use, empty at the arc's top, as the receive thread's heap is.
    let at = unsafe {
        if *KEEP.base.get() <= 1 {
            let (top, _) = ferros_sys::arc::size();
            KEEP.init_at(ferros_sys::arc_base() as usize + top, 0);
            *KEEP.least.get() = RECV_HEAP_GROW_MIN;
            *KEEP.grows.get() = true;
        }
        KEEP.bump(Layout::from_size_align_unchecked(bytes, 16))
    };
    KEEP_LOCK.store(false, Ordering::Release);
    if at.is_null() {
        panic!("the device is out of memory: the display's kept lists asked for A#{bytes} bytes more");
    }
    at as usize
}

/// A list kept across frames in the kept heap (`KEEP`): as long as it needs to be, its room doubled when it fills and the old room left behind (so at most twice its longest, as a `Room`), read as a slice.
/// One thread at a time, as whatever lock or thread its owner names.
pub(crate) struct Kept<T: Copy> {
    at: usize,
    cap: usize,
    n: usize,
    t: core::marker::PhantomData<T>,
}
impl<T: Copy> Kept<T> {
    pub(crate) const NEW: Kept<T> = Kept { at: 0, cap: 0, n: 0, t: core::marker::PhantomData };
    const FITS: () = assert!(core::mem::align_of::<T>() <= 16 && core::mem::size_of::<T>() > 0, "a kept list's entries are aligned to 16 at most and are not empty");
    /// Room for `n` entries, the ones it holds kept.
    fn room(&mut self, n: usize) {
        let () = Self::FITS;
        if n <= self.cap {
            return;
        }
        // The first room four entries: a list of one is the common one, and doubling from one costs four rooms to reach eight.
        let cap = n.next_power_of_two().max(1 << 2);
        let at = keep(cap * core::mem::size_of::<T>());
        // SAFETY: both rooms hold `self.n` entries, and the new one is this list's alone.
        unsafe { core::ptr::copy_nonoverlapping(self.at as *const T, at as *mut T, self.n) };
        (self.at, self.cap) = (at, cap);
    }
    pub(crate) fn push(&mut self, v: T) {
        self.room(self.n + 1);
        // SAFETY: entry `n` lies in the room fitted above.
        unsafe { (self.at as *mut T).add(self.n).write(v) };
        self.n += 1;
    }
    pub(crate) fn clear(&mut self) {
        self.n = 0;
    }
    /// Its first `n` entries alone, when it holds more.
    pub(crate) fn truncate(&mut self, n: usize) {
        if n < self.n {
            self.n = n;
        }
    }
    pub(crate) fn extend(&mut self, from: impl Iterator<Item = T>) {
        for v in from {
            self.push(v);
        }
    }
    /// The list made `from`.
    pub(crate) fn set(&mut self, from: &[T]) {
        self.n = 0;
        self.room(from.len());
        // SAFETY: the room holds `from.len()` entries, and `from` is no part of it (it is borrowed apart from `self`).
        unsafe { core::ptr::copy_nonoverlapping(from.as_ptr(), self.at as *mut T, from.len()) };
        self.n = from.len();
    }
    /// `n` entries: the ones it holds, then `v`.
    pub(crate) fn resize(&mut self, n: usize, v: T) {
        self.room(n);
        for k in self.n..n {
            // SAFETY: entry `k` lies in the room fitted above.
            unsafe { (self.at as *mut T).add(k).write(v) };
        }
        self.n = n;
    }
    /// Entry `k` taken out, the last put in its place.
    pub(crate) fn swap_remove(&mut self, k: usize) -> T {
        let last = self.n - 1;
        let v = self[k];
        self[k] = self[last];
        self.n = last;
        v
    }
    /// The entries `f` says to keep, in order; `f` may change one it keeps.
    pub(crate) fn retain_mut(&mut self, mut f: impl FnMut(&mut T) -> bool) {
        let mut w = 0;
        for r in 0..self.n {
            let mut v = self[r];
            if f(&mut v) {
                self[w] = v;
                w += 1;
            }
        }
        self.n = w;
    }
}
impl<T: Copy> core::ops::Deref for Kept<T> {
    type Target = [T];
    fn deref(&self) -> &[T] {
        // WHY: a list never pushed to has no room (`at` 0), and no slice is made from a null pointer.
        if self.n == 0 {
            return &[];
        }
        // SAFETY: `at` is the start of `cap` entries of the kept heap, this list's alone, the first `n` written.
        unsafe { core::slice::from_raw_parts(self.at as *const T, self.n) }
    }
}
impl<T: Copy> core::ops::DerefMut for Kept<T> {
    fn deref_mut(&mut self) -> &mut [T] {
        if self.n == 0 {
            return &mut [];
        }
        // SAFETY: as `deref`.
        unsafe { core::slice::from_raw_parts_mut(self.at as *mut T, self.n) }
    }
}

/// Each slot's message, grown by the arc as its messages need (docs/NO-CEILINGS.md decision 5), and its length.
static mut RING_ROOM: [Room; RING] = [NO_ROOM; RING];
static mut RING_LEN: [usize; RING] = [0; RING];
static mut RING_REPLY: [[u8; 16]; RING] = [[0; 16]; RING];
static mut RING_RLEN: [u8; RING] = [0; RING];
/// When the receive thread took each slot's message in (counter ticks, as `recv` returned it): the render thread's take less this is the time it waited in the ring.
static mut RING_AT: [u64; RING] = [0; RING];
/// Op 22's call on the receive thread since the last stats line, counter ticks: how many, from `recv` returning it to its reply summed, and the longest (DISPLAY-SCROLL.md recommendation step 1: the call apart from the publish).
/// A wait for room in the ring is inside it; the time before `recv` returns (the receive thread getting a core) is not, and is the client's call less this.
static CALL22: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];
/// Op 22's shows taken by the render thread since the last stats line: how many, their wait in the ring summed (`RING_AT`, counter ticks), and how many the receive thread took in before the publish of the same window's show before them had ended (`READ_END`).
static mut SHOW_QUEUE: [u64; 3] = [0; 3];
/// Each window's last publish of a show: when it ended (counter ticks).
/// A show received before it was made while the display still read that window's surface: the app's present for it wrote the surface during the read (the 28-byte and the ring forms are answered before the publish, DISPLAY-SCROLL.md knob 2).
/// A lower bound: a present that began during the read but called after it ended is not counted.
static mut READ_END: [u64; SURFACES] = [0; SURFACES];
/// Slots consumed (the render thread advances it) and filled (the receive thread advances it); the difference is the queue.
static RING_HEAD: AtomicU64 = AtomicU64::new(0);
static RING_TAIL: AtomicU64 = AtomicU64::new(0);
/// The render thread's doorbell: every thread with work for it (a request in the ring, the console's worker's bars, a window's end, the wallpaper, a dev switch) counts it up and wakes it (`ring_bell`), and the render thread sleeps on it between passes, from the count it read at the pass's top. Until 2026-11-11 it slept on the ring's tail, which only the receive thread moves: the console's worker woke it without changing the word, so bars made while a pass ran (the 10 Hz flip's present holds a pass up to a frame) were not seen until the pass after the next deadline, the flip a tenth of a second later, and a sliding quick row stood still until then (owner, 2026-11-11, on the Pro: "It looks WAY less than that. is it a 10-120hz flip issue?").
static BELL: AtomicU64 = AtomicU64::new(0);
#[inline]
fn ring_bell() {
    BELL.fetch_add(1, Ordering::Release);
    ferros_sys::wake(&BELL, 1);
}
/// Per slot, how many requests the render thread has completed in it: a waiting receive thread sees it move.
static RING_DONE: [AtomicU64; RING] = [const { AtomicU64::new(0) }; RING];
static FRAMES: AtomicU64 = AtomicU64::new(0);
static mut SCREEN_WH: (u16, u16) = (0, 0);
static mut RECV_STACK: [u8; RECV_STACK_LEN] = [0; RECV_STACK_LEN];
/// The receive thread's stack's bytes: its allocations are told by it (`RECV_HEAP`).
const RECV_STACK_LEN: usize = 1 << 15;

/// The facts' doorbell word (SYS_BELL `BELL_FACTS`; 2026-11-26, the privacy indicators): the kernel writes its count here and wakes the waiter when a fact the pages show changes, the rights in use (fact 90) among them.
static FACTS_WORD: AtomicU64 = AtomicU64::new(0);
static mut FACTS_STACK: [u8; 1 << 12] = [0; 1 << 12];
/// The ambient thread's stack (ambient.rs `thread`): the mailbox's words, the light table and a console line, no heap.
static mut AMBIENT_STACK: [u8; 1 << 14] = [0; 1 << 14];

/// The facts' doorbell, on a thread of its own: each ring asks the render thread for a pass (`ring_bell`), whose console pass reads the facts, so an indicator lights on the frame after the kernel marks a microphone or a camera open, not at the next idle look. Nothing rings on a kernel without the bell, and the indicators wait for that look as before.
extern "C" fn facts_bell(_: u64) -> ! {
    ferros_sys::bell(ferros_sys::BELL_FACTS, &FACTS_WORD);
    loop {
        let seen = FACTS_WORD.load(Ordering::Acquire);
        ferros_sys::wait_world(&FACTS_WORD, seen, 0);
        ring_bell();
    }
}

/// Ops whose reply carries the render thread's result (a DSI read, whether a frame moved, full screen's new state, the glass's columns, an icon's slot): the receive thread waits for them. An op left out is answered 0 at once and its reply dropped (2026-11-08: op 43's state and op 53's columns never reached the map and the keyboard; 2026-11-20: ops 78 and 79, so no icon slot ever came back).
fn op_is_sync(op: u8) -> bool {
    matches!(op, 4 | 6 | 7 | 8 | 9 | 10 | 11 | 21 | 26 | 28 | 29 | 30 | 31 | 43 | 45 | 53 | 59 | 60 | 61 | 67 | 68 | 70 | 71 | 78 | 79 | 95 | 96 | 99)
}

extern "C" fn receive(grants: u64) -> ! {
    let ep = cap(grants, S_DISPLAY);
    let mut msg = [0u8; SLOT];
    let mut tok = [0u8; 32];
    // A message longer than `msg` (a page of many rows, docs/NO-CEILINGS.md decision 5): told "too long" with its length, and taken whole into this run, grown by the arc as needed.
    let mut rx = NO_ROOM;
    // This thread's heap (`RECV_HEAP`): empty at the arc's top as it stands now, grown at its first allocation.
    let (top, _) = ferros_sys::arc::size();
    RECV_HEAP.init_at(ferros_sys::arc_base() as usize + top, 0);
    unsafe {
        *RECV_HEAP.least.get() = RECV_HEAP_GROW_MIN;
        *RECV_HEAP.grows.get() = true;
    }
    loop {
        // What the last request allocated went with its reply.
        RECV_HEAP.reset();
        let r = ferros_sys::recv_long(ep, &mut msg, &mut tok, false);
        let (long, n) = match ferros_sys::too_long(r) {
            Some(len) if rx.fit(len) => (true, ferros_sys::recv_long(ep, rx.get_mut(len), &mut tok, false)),
            Some(len) => {
                // No room for it: taken by a plain receive, which the kernel refuses for us (its caller answered ERR, the console and the flash log naming the length).
                let _ = len;
                let _ = ferros_sys::recv(ep, &mut msg, &mut tok, false);
                continue;
            }
            None => (false, r),
        };
        if n == ferros_sys::ERR || n == 0 || ferros_sys::too_long(n).is_some() {
            continue;
        }
        let t_in = now();
        let n = n as usize;
        let m: &[u8] = if long { rx.get(n) } else { &msg[..n] };
        let op = m[0];
        // Whose surfaces the caller holds, asked of the kernel while its token is live (before the reply), for the ops that need it.
        let h = if names_surface(op) { caller_of(&tok) } else { 0 };
        if op == 5 {
            let (w, h) = unsafe { SCREEN_WH };
            let mut out = [0u8; 15];
            out[0..2].copy_from_slice(&w.to_le_bytes());
            out[2..4].copy_from_slice(&h.to_le_bytes());
            out[4..8].copy_from_slice(&(FRAMES.load(Ordering::Relaxed) as u32).to_le_bytes());
            out[8..12].copy_from_slice(&((now() / freq()) as u32).to_le_bytes());
            out[12] = app_live() as u8;
            // 13: the Escapes the apps did not use, counted (op 76), its low byte: the deck tells by a change that the app in front was at its top already (PREF_HELM `BACK_OUT`).
            out[13] = ESC_UNUSED.load(Ordering::Relaxed) as u8;
            // 14: the forms this display reads (`FEATURES`).
            out[14] = FEATURES;
            ferros_sys::reply(&tok, &out);
            continue;
        }
        // 76 `escape unused [base u64]`: the app on that surface was handed Back's Escape and did not use it, at its top already (fluor's ferros host, owner 2026-11-18): counted for the deck (op 5 byte 13). Only the surface's holder; anyone else's word is not counted. → [0], or [4] `NOT_YOURS`.
        if op == 76 && n >= 9 {
            let mine = surface_of(u64::from_le_bytes(m[1..9].try_into().unwrap())).filter(|&k| holds(h, k));
            if mine.is_some() {
                ESC_UNUSED.fetch_add(1, Ordering::Relaxed);
            }
            ferros_sys::reply(&tok, &[if mine.is_some() { 0 } else { NOT_YOURS }]);
            continue;
        }
        if op == 27 && n >= 13 {
            // Whose is this point (WINDOWS.md): [base u64][x u16][y u16] → 1 if the caller's window owns it on the glass, else 0: one read of the hit map (hit.rs), where a window owns the pixels it is frontmost and not see-through at, inside the circle (in full screen to the glass's edge but the helm's two wedges, the console's rows the app's), and never one the system holds (the corners, the quick row and what is behind it while it shows). Answered here: a client asks it on every finger down.
            // Only the caller's own surface: another app's window is never "mine" to it.
            let mine = surface_of(u64::from_le_bytes(m[1..9].try_into().unwrap())).filter(|&k| holds(h, k));
            let (x, y) = (u16::from_le_bytes([m[9], m[10]]) as i64, u16::from_le_bytes([m[11], m[12]]) as i64);
            let yes = mine.is_some_and(|k| hit::owner(x, y) == hit::WINDOW + k as u16);
            ferros_sys::reply(&tok, &[yes as u8]);
            continue;
        }
        // 54 `corner light [corner u8: 8 deck, 9 back, 10 the marks put away][level u16 Q16]`: a client's finger on a bottom corner (owner, 2026-11-09: light up corners), the helm drawing it (`helm_draw`). → [0].
        // The system's alone (the audit of 2026-11-24): the deck and the attest screen light the helm; a kist that could hide it or light it could dress its own window as the system's. [4] (`NOT_YOURS`) from another caller.
        if op == 54 && n >= 4 && !system(h) {
            ferros_sys::reply(&tok, &[NOT_YOURS]);
            continue;
        }
        if op == 54 && n >= 4 {
            let level = u16::from_le_bytes([m[2], m[3]]) as u32;
            match m[1] {
                8 => HELM_TARGET[0].store(level, Ordering::Release),
                9 => HELM_TARGET[1].store(level, Ordering::Release),
                10 => HELM_HIDE.store(level, Ordering::Release),
                _ => {}
            }
            ferros_sys::reply(&tok, &[0]);
            continue;
        }
        // 66 `helm note [icon u8][count u16][glow u8]`: the Deck button as the deck's summary (docs/NOTIFY.md "The Deck button"), the system's alone: the latest note's source's icon and how many wait in the deck's resting view, or the system's question waiting (`glow` 6, ferros_glow `Question`: the ring red, docs/NOTIFY.md "System questions"), drawn by the helm (`helm_draw`). A map from before sends no glow byte: for you. → [0], or [4] (`NOT_YOURS`) from a caller that is not the system's.
        if op == 66 && n >= 4 {
            if !system(h) {
                ferros_sys::reply(&tok, &[NOT_YOURS]);
                continue;
            }
            let glow = if n >= 5 { m[4] as u32 } else { 0 };
            HELM_NOTE.store(glow << 24 | (m[1] as u32) << 16 | u16::from_le_bytes([m[2], m[3]]) as u32, Ordering::Release);
            // A pass now, so the bars' worker (nudged on every pass) draws the helm with it: an idle screen (a kist in front drawing nothing new) had no pass to show it until the next minute (2026-11-12, on the 8a: a question waited with the Deck button still grey).
            ring_bell();
            ferros_sys::reply(&tok, &[0]);
            continue;
        }
        // 73 `puck bind [count u8][count × (developer 32, option 32, icon u8)]`: the deck's pucks in order, the j-th drawn for scene icon G#90 + j from the list its kist sends on `puck` (puck.rs; docs/PUCKS.md). The system's alone: [4] (`NOT_YOURS`) from anyone else.
        if op == 73 {
            let r = if system(h) { puck::bind(&m[1..n]) } else { NOT_YOURS };
            ferros_sys::reply(&tok, &[r]);
            continue;
        }
        // 74 `puck tap [scene index u8][x u16][y u16]`: a tap on a puck's circle at that screen pixel, passed thru to the puck (puck.rs `tap`; owner, 2026-11-18: "a simple tap passes thru so we can make our dozenal calculator work"). The system's alone: [4] (`NOT_YOURS`) from anyone else.
        if op == 74 {
            let r = if system(h) { puck::tap(&m[1..n]) } else { NOT_YOURS };
            ferros_sys::reply(&tok, &[r]);
            continue;
        }
        // 90 `puck drag [scene index u8][x u16][y u16][phase u8]`: a finger dragged on the centred puck's circle (phase 0 where it landed, 1 each frame it moves, 2 where it lifted), passed thru to the puck as a tap is (puck.rs `drag`; owner, 2026-11-28: a drag is the puck's own only while it is centred, else it moves the puck as before). The system's alone, as 74: [4] (`NOT_YOURS`) from anyone else.
        // 92 `white` → [0][v f32]: the white in force, in 32nds of a stop below the brightest (ambient.rs `WHITE_V`), answered at once to anyone (the panel's brightness is no secret). The map reads it as the person leaves paper and sets the brightness slider there, so the white does not step (owner, 2026-12-04).
        if op == 92 {
            let mut out = [0u8; 5];
            out[1..5].copy_from_slice(&ambient::WHITE_V.load(Ordering::Acquire).to_le_bytes());
            ferros_sys::reply(&tok, &out);
            continue;
        }
        if op == 90 {
            let r = if system(h) { puck::drag(&m[1..n]) } else { NOT_YOURS };
            ferros_sys::reply(&tok, &[r]);
            continue;
        }
        // 56 `quick`: the quick row's state from the map (quick.rs `set`, QUICK.md). → [0][the slide's length u16].
        // The system's alone (the audit of 2026-11-24): until then any caller could open the row, over the attest screen as well (its circles then hid the attest screen's keys from its own touches, the row taking them), and set its screenshot bit, a screenshot op 84 keeps from every kist. [4] (`NOT_YOURS`) from another caller.
        if op == 56 && n >= 15 && !system(h) {
            ferros_sys::reply(&tok, &[NOT_YOURS]);
            continue;
        }
        if op == 56 && n >= 15 {
            let r = quick::set(&m[..15]);
            ferros_sys::reply(&tok, &r);
            continue;
        }
        if op == 41 && n >= 5 {
            // What the system has at this point: [x u16][y u16] → its place, one read of the hit map (hit.rs, the system's ids as the bars' compose leaves them): in the lower half outside the app's circle, a region (owner, 2026-11-07): 9 back on the left, 8 deck on the right, whole (the arrow and the ring are only drawn there, nothing to aim at), in front of the deck's circles as they are on the glass (hit.rs `row`, owner 2026-11-17); in the upper half, the doorway by the camera 10, else the console circle whose zone it is (every pixel of the dash is the nearest circle's, `dash_row`): the radios by their bit (facts 32's order: 0 cellular, 1 WiFi, 2 Bluetooth, 3 NFC, 4 GPS), 5 USB, 13 the clock, 14 the battery; 11 where no zone reaches (none on these screens). The quick row (QUICK.md), in front of what is inside the app's circle: its circle under the point while it stands open as 32 + its index, with its centre and radius after (x, y, r u16 each, as `quick::layout` draws it), or 12 anywhere else inside the app's circle while any of it shows (behind the row). G#FF for nothing of the system's: inside the circle with the row shut (an app's window, the map's plane), or off the glass; and in full screen everywhere on the console's rows (the console and the doorway gone, their pixels the app's; owner, 2026-11-11: "whilist console should be gone gone"), so a touch there is no corner's and the row cannot be pulled.
            let (w, h) = unsafe { SCREEN_WH };
            let (x, y) = (u16::from_le_bytes([m[1], m[2]]) as i64, u16::from_le_bytes([m[3], m[4]]) as i64);
            let id = hit::owner(x, y);
            let code = if (hit::SYS..hit::WINDOW).contains(&id) { (id - hit::SYS) as u8 } else { 0xFF };
            if (32..32 + quick::N as u8).contains(&code) {
                let c = quick::layout(w as usize, h as usize)[(code - 32) as usize];
                let mut r = [code, 0, 0, 0, 0, 0, 0];
                r[1..3].copy_from_slice(&(c.0 as u16).to_le_bytes());
                r[3..5].copy_from_slice(&(c.1 as u16).to_le_bytes());
                r[5..7].copy_from_slice(&(c.2 as u16).to_le_bytes());
                ferros_sys::reply(&tok, &r);
                continue;
            }
            ferros_sys::reply(&tok, &[code]);
            continue;
        }
        // 62 `events [base u64][seen u32]`: the caller's window's events after `seen`, held until there is one (events.rs; a doorbell, never a poll). Answered here or later by whoever posts the event; a base that names no surface, [3] at once; another's surface, [4] (`NOT_YOURS`).
        if op == 62 && n >= 13 {
            match surface_of(u64::from_le_bytes(m[1..9].try_into().unwrap())) {
                Some(k) if !holds(h, k) => {
                    ferros_sys::reply(&tok, &[not_yours(op, k)]);
                }
                Some(k) => events::watch(k, live_gen(k), u32::from_le_bytes(m[9..13].try_into().unwrap()), &tok),
                None => {
                    ferros_sys::reply(&tok, &[3]);
                }
            }
            continue;
        }
        // 80 `windows as they stood [surface u8][generation u8]` (2026-11-20, WINDOWS.md "A display started again"): from the deck after this display started again, the window that was in front (generation 0: none). Every app of the display before, held at its first watch until now, hears it: the one in front that the display's bake changed (it makes its frame again and shows it), the others that they are behind (events.rs `restore`). The system's alone: [4] (`NOT_YOURS`) from another caller.
        if op == 80 && n >= 3 {
            if system(h) {
                let front = (m[2] != 0 && (m[1] as usize) < SURFACES).then_some((m[1] as usize, m[2]));
                let (told, fronted) = events::restore(front);
                ferros_sys::reply(&tok, &[0]);
                ferros_sys::console_flash(unsafe { PANIC_GRANTS }, alloc::format!("display: the deck says how the windows stood (in front: {}); re-attached apps told G#{told:X}, of them in front G#{fronted:X}", front.map_or(alloc::string::String::from("none"), |(k, g)| alloc::format!("surface A#{k} generation A#{g}"))).as_bytes());
            } else {
                ferros_sys::reply(&tok, &[NOT_YOURS]);
            }
            continue;
        }
        // 69 `keyboard watch [seen u32]`: the system keyboard's doorbell (keyboard.rs; WINDOWS.md "The keyboard"), held until whether an app wants the keyboard changed past `seen` → [0][count u32][wanted u8]. The system's alone: [4] (`NOT_YOURS`) from another caller.
        if op == 69 && n >= 5 {
            if system(h) {
                keyboard::watch(u32::from_le_bytes(m[1..5].try_into().unwrap()), &tok);
            } else {
                ferros_sys::reply(&tok, &[NOT_YOURS]);
            }
            continue;
        }
        // 100 `deck events [seen u32]`: the deck's events after `seen` (events.rs `deck_watch`; WINDOWS.md "The deck's text fields"), held until there is one, answered as op 62 is: what the system keyboard typed while the deck wants it (`EV_TEXT`, `EV_KEY`) and the keyboard's place (`EV_INSET`). The system's alone: [4] (`NOT_YOURS`) from another caller, so no kist reads what is typed for the deck.
        if op == 100 && n >= 5 {
            if system(h) {
                events::deck_watch(u32::from_le_bytes(m[1..5].try_into().unwrap()), &tok);
            } else {
                ferros_sys::reply(&tok, &[NOT_YOURS]);
            }
            continue;
        }
        // 102 `absolute watch [seen u32]`: what an absolute window is presented with as a doorbell (absolute.rs), held until it changed past `seen` → [0][count u32][white f32][peak f32][k f32].
        // Anyone's, as op 92 is.
        if op == 102 && n >= 5 {
            absolute::watch(u32::from_le_bytes(m[1..5].try_into().unwrap()), &tok);
            continue;
        }
        // 75 `front watch [seen u32]`: op 5's byte 12 as a doorbell (front.rs), held until whether an app window is in front changed past `seen` → [0][count u32][front u8].
        // Anyone's, as op 5 is: init waits on it for the attest screen's window.
        if op == 75 && n >= 5 {
            front::watch(u32::from_le_bytes(m[1..5].try_into().unwrap()), &tok);
            continue;
        }
        // 94 `screen`: the screen for a fleet session (docs/FLEET-SESSION.md "The screen"). The identity service's alone, by the kernel's word (`CALLER_IDENTITY`: the process named `fgtw` and no kist): [4] (`NOT_YOURS`) from any other caller, on every build.
        // [94][0] → [0][number u32][width u16][height u16]: a frame taken fresh at the render thread's next pass, as op 30 takes one, and kept for the reads; answered once it is kept (the call is held until then), [4] when one ask is already held or the arc refused the room.
        // [94][1][number u32][byte u64] → that frame's bytes from `byte` on (little-endian u64 working values, rows top first), as many as one reply carries (2^18), and none at its end; an empty reply for a number that is not the frame kept.
        if op == 94 {
            if caller_of(&tok) & ferros_sys::CALLER_IDENTITY == 0 {
                ferros_sys::reply(&tok, &[NOT_YOURS]);
            } else if n >= 2 && m[1] == 0 {
                if SCREEN_WANT.load(Ordering::Acquire) {
                    ferros_sys::reply(&tok, &[4]);
                } else {
                    // The token first, then the flag the render thread reads it behind.
                    unsafe { SCREEN_TOK = tok };
                    SCREEN_WANT.store(true, Ordering::Release);
                    ring_bell();
                }
            } else if n >= 14 && m[1] == 1 {
                let number = u32::from_le_bytes(m[2..6].try_into().unwrap());
                let byte = u64::from_le_bytes(m[6..14].try_into().unwrap());
                let (w, ht) = unsafe { SCREEN_WH };
                let whole = w as u64 * ht as u64 * 8;
                let at = SCREEN_AT.load(Ordering::Acquire);
                // WHY the checks: the number and the place are another process's words. PROOF they are needed: a place past the frame's end would read past the room this process grew for it.
                if at == 0 || number != SCREEN_GEN.load(Ordering::Acquire) || byte >= whole {
                    ferros_sys::reply(&tok, &[]);
                } else {
                    let rest = whole - byte;
                    let len = if rest > 1 << 18 { 1 << 18 } else { rest as usize };
                    // SAFETY: [at + byte, at + byte + len) lies inside the frame's room (`byte` < `whole`, `len` at most what is left of it).
                    ferros_sys::reply(&tok, unsafe { core::slice::from_raw_parts((at + byte) as *const u8, len) });
                }
            } else {
                ferros_sys::reply(&tok, &[4]);
            }
            continue;
        }
        // 84 `shot` → [0]: a screenshot (WINDOWS.md "Screenshot"; owner, 2026-11-18: "screenshot is the two finger slide"), taken at the render thread's next pass as op 30 takes one and kept as the offer (`offer_keep`). The system's alone: [4] (`NOT_YOURS`) from another caller, so no kist can make one.
        if op == 84 {
            if system(h) {
                SHOT_WANT.store(true, Ordering::Release);
                ring_bell();
                ferros_sys::reply(&tok, &[0]);
            } else {
                ferros_sys::reply(&tok, &[NOT_YOURS]);
            }
            continue;
        }
        // 85 `offer` → [0][kind u8: 0 none, 1 a screenshot][number u32][width u16][height u16][address u64]: the offer held for the next paste (`OFFER_AT`), its number counting every offer made; the address is its frame's in this process's arc, on a development build only (the bridge reads it there, tools/screencap `--offer`), 0 on a release build, where only a paste will ever reach it. The system's alone, or anyone's on a development build: [4] otherwise.
        if op == 85 {
            if DEV || system(h) {
                let g = OFFER_GEN.load(Ordering::Acquire);
                let at = if DEV { OFFER_AT.load(Ordering::Acquire) } else { 0 };
                let mut r = [0u8; 18];
                r[1] = if g == 0 { OFFER_NONE } else { OFFER_SHOT };
                r[2..6].copy_from_slice(&g.to_le_bytes());
                let (w, ht) = unsafe { SCREEN_WH };
                r[6..8].copy_from_slice(&w.to_le_bytes());
                r[8..10].copy_from_slice(&ht.to_le_bytes());
                r[10..18].copy_from_slice(&at.to_le_bytes());
                ferros_sys::reply(&tok, &r);
            } else {
                ferros_sys::reply(&tok, &[NOT_YOURS]);
            }
            continue;
        }
        // 58 `hit view [what u8: 0 off, 1 on, 2 toggle, 3 ask]` → [0][on u8]: the hit map in the fourth temporal phase (hit.rs), the Developer page's switch. On every build since 2026-11-18, the page being the gate; on a release build the system's alone ([4], `NOT_YOURS`, from another caller), on a development build anyone's (the bridge's tools), as before. Answered here, at once.
        // 88 `hit plane [base u64]` → [0][view id u64][plane bytes u32][width u16][height u16], all little-endian (docs/HITMAP.md): the caller's surface's hit plane, a run of the display's pool given it read-write: a head of `hit::PLANE_HEAD` bytes (its first u32 the plane that goes with the frame shown, 0 or 1), then two planes of u16 ids in screen coordinates, `plane bytes` apart. [NOT_YOURS] for a surface the caller does not hold, [4] when the pool could not grow or the run could not be given (the kernel's console says why).
        if op == 88 && n >= 9 {
            let mine = surface_of(u64::from_le_bytes(m[1..9].try_into().unwrap())).filter(|&k| holds(h, k));
            match mine.map(|k| hit::plane_give(k, &tok, grants)) {
                Some(Ok((id, bytes))) => {
                    let (w, hh) = unsafe { SCREEN_WH };
                    let mut out = [0u8; 17];
                    out[1..9].copy_from_slice(&id.to_le_bytes());
                    out[9..13].copy_from_slice(&(bytes as u32).to_le_bytes());
                    out[13..15].copy_from_slice(&w.to_le_bytes());
                    out[15..17].copy_from_slice(&hh.to_le_bytes());
                    ferros_sys::reply(&tok, &out);
                }
                Some(Err(e)) => {
                    ferros_sys::reply(&tok, &[e]);
                }
                None => {
                    ferros_sys::reply(&tok, &[NOT_YOURS]);
                }
            }
            continue;
        }
        // 89 `hits` → `hit::list`: everything a touch can land on, the apps' own widgets among it (docs/HITMAP.md), for accessibility and the test harness. The system's, or anyone's on a development build, as the view (58).
        if op == 89 {
            if DEV || system(h) {
                ferros_sys::reply(&tok, &hit::list());
            } else {
                ferros_sys::reply(&tok, &[NOT_YOURS]);
            }
            continue;
        }
        if op == 58 && n >= 2 {
            if DEV || system(h) {
                ferros_sys::reply(&tok, &hit::view_op(m[1]));
            } else {
                ferros_sys::reply(&tok, &[NOT_YOURS, 0]);
            }
            continue;
        }
        if op == 101 && n >= 2 {
            if DEV || system(h) {
                ferros_sys::reply(&tok, &hit::fade_op(m[1]));
            } else {
                ferros_sys::reply(&tok, &[NOT_YOURS, 0]);
            }
            continue;
        }
        // 72 `frames [what u8: 0 off, 1 on, 2 toggle, 3 ask]` → [0][on u8]: the frame counter in the console's USB circle (`frames_op`).
        // Answered here, at once, on every build: it shows only how fast frames come, nobody's pixels.
        if op == 72 && n >= 2 {
            ferros_sys::reply(&tok, &frames_op(m[1]));
            continue;
        }
        // 86 `gpu compose [what u8: 0 off, 1 on, 2 toggle, 3 ask, 4 check, 5 the phases GPU-cached, 6 the phases coherent, 7 8 9 the deck's tiles 32, 64, 128 pixels a side, 10 11 the circles' sampler linear, nearest, 64 to 127 what a deck job leaves out (gpu.rs `op`)]` → [0][on u8][state u8: 0 not started, 2 ready, 3 failed] (docs/GPU-COMPOSE.md step 2, 2026-11-21): the windows' frames composed on the GPU (`gpu::compose`), on at every start since 2026-12-04 (the owner's default; NEON below the crossover and with no GPU service); 4 asks the render thread to compose the next app frame on NEON and again on the GPU, and to say how many words differ (`gpu::check`); 5 and 6 (2026-12-03, docs/GPU.md "GPU-cached buffers") map the phases on the GPU cached (the default) or coherent, the measure between them.
        // Development builds only (status 1 on a release build), as op 63.
        // Answered here, at once.
        if op == 86 && n >= 2 {
            if DEV {
                if m[1] == 4 {
                    gpu::check_next();
                }
                ferros_sys::reply(&tok, &gpu::op(if m[1] == 4 { 3 } else { m[1] }));
            } else {
                ferros_sys::reply(&tok, &[1, 0, 0]);
            }
            continue;
        }
        // 63 `channels [what u8: bits 0-2 red, green, blue on; G#80 ask]` → [0][mask u8]: the panel's channels (`channels_op`; development builds only, status 1 on a release build). Answered here, at once.
        if op == 63 && n >= 2 {
            ferros_sys::reply(&tok, &channels_op(m[1]));
            continue;
        }
        // 64 `look [what u8: 0 ask, 1 release]` → [0][release u8]: the release look until the display starts again (`look_op`; development builds only, status 1 on a release build). Answered here, at once.
        if op == 64 && n >= 2 {
            ferros_sys::reply(&tok, &look_op(m[1]));
            continue;
        }
        // 65 `bake` → [0][generation u32][k f32][m 9 × f32][g f32] (ferros_sys `window::bake`): since the present stage (2026-12-04, COMPOSITOR.md "The present") the display's own bake, the identity (bake.rs: k 1, m the code's own scale, g 1/2), so an app that still bakes its frames makes the g2t codes the canvas holds and its `BAKED` window passes thru as it is. Answered here, at once, by anyone; the numbers never change.
        // `[65, 1]` (`window::bake_absolute`) has the same answer: an absolute window is the present's to tell apart (its mode's bit 5), not its app's.
        if op == 65 {
            let b = bake::now();
            let mut out = [0u8; 49];
            out[1..5].copy_from_slice(&bake::generation().to_le_bytes());
            out[5..9].copy_from_slice(&b.k.to_le_bytes());
            for (i, v) in b.m.iter().flatten().enumerate() {
                out[9 + 4 * i..13 + 4 * i].copy_from_slice(&v.to_le_bytes());
            }
            out[45..49].copy_from_slice(&b.g.to_le_bytes());
            ferros_sys::reply(&tok, &out);
            continue;
        }
        if op == 24 {
            // Handed to the frame-wait thread (`frame_waiter`), never queued and never waited on here: the next call is taken at once. With no room for the entry (the arc refused), answered here as before, the wait the reply.
            let seen = FRAME_STARTS.load(Ordering::Acquire);
            let deadline = now() + freq() / 120;
            wait24_lock();
            let n = unsafe { WAIT24_N };
            let room = unsafe { &mut *(&raw mut WAIT24) };
            let kept = room.fit_keep((n + 1) * WAIT24_E, n * WAIT24_E);
            if kept {
                let e = &mut room.get_mut((n + 1) * WAIT24_E)[n * WAIT24_E..];
                e[..32].copy_from_slice(&tok);
                e[32..40].copy_from_slice(&seen.to_le_bytes());
                e[40..48].copy_from_slice(&deadline.to_le_bytes());
                unsafe { WAIT24_N = n + 1 };
            }
            wait24_unlock();
            if kept {
                WAIT24_BELL.fetch_add(1, Ordering::Release);
                ferros_sys::wake(&WAIT24_BELL, 1);
                continue;
            }
            while FRAME_STARTS.load(Ordering::Acquire) == seen && now() < deadline {
                ferros_sys::wait(&FRAME_STARTS, seen, deadline);
            }
            ferros_sys::reply(&tok, &(FRAME_STARTS.load(Ordering::Acquire) as u32).to_le_bytes());
            continue;
        }
        // A surface that is not the caller's, named by the op itself: refused here, with its status, never queued (a show is otherwise answered 0 before it is drawn). One inside a batch or a flight is refused as it runs (`not_theirs` in the render thread).
        if let Some(k) = not_theirs(m, h) {
            ferros_sys::reply(&tok, &[not_yours(op, k)]);
            continue;
        }
        // A show above the app level from a caller that is not the system's: refused the same way (`level_not_theirs`; one inside a batch or a flight as it runs).
        if let Some(level) = level_not_theirs(m, h) {
            ferros_sys::reply(&tok, &[level_refused(level, h)]);
            continue;
        }
        // Room: wait for the render thread to consume a slot.
        let mut head = RING_HEAD.load(Ordering::Acquire);
        let mut tail = RING_TAIL.load(Ordering::Relaxed);
        while tail - head >= RING as u64 {
            ferros_sys::wait(&RING_HEAD, head, 0);
            head = RING_HEAD.load(Ordering::Acquire);
        }
        // A flight frame sent alone (op 46, the plane's form) is a frame as a camera op or a batch is: the map paces it by the panel's frames, and when the render thread falls behind the newest replaces the one waiting instead of a queue of them building up behind it (inside a batch, the open circle's op 46 always was).
        let frame = matches!(op, 14 | 15 | 46);
        // A frame behind another unconsumed frame replaces it (the slot being overwritten is never the one the render thread is copying: at least two are queued, and it works on the oldest).
        let (slot, append) = if frame && tail - head >= 2 && matches!(unsafe { RING_ROOM[((tail - 1) % RING as u64) as usize].get(1)[0] }, 14 | 15 | 46) { (((tail - 1) % RING as u64) as usize, false) } else { ((tail % RING as u64) as usize, true) };
        unsafe {
            // WHY: the slot grows to hold the message; refused by the arc, the request is dropped with an empty reply below (said on the console).
            if !RING_ROOM[slot].fit(n) {
                ferros_sys::console(grants, b"display: a request dropped: the arc gave no room for its bytes\n");
                ferros_sys::reply(&tok, &[]);
                continue;
            }
            RING_ROOM[slot].get_mut(n).copy_from_slice(m);
            RING_LEN[slot] = n;
            RING_HOLDS[slot] = h;
            RING_AT[slot] = t_in;
        }
        let done = RING_DONE[slot].load(Ordering::Acquire);
        if append {
            tail += 1;
            RING_TAIL.store(tail, Ordering::Release);
        }
        ring_bell();
        // A buffer of 0 in the 40-byte form (a host saying its frame's time of a frame in its own surface) is no mailbox: answered at once, as the shorter forms are.
        if op == 22 && n >= 36 && m[28..36] != [0; 8] {
            // A mailbox show (op 22's 36-byte form): answered once the render thread has taken it, so every show before it, and the publish of the buffer shown before it, is done, and that buffer is its owner's to draw into again (GPU-KISTS.md 1.4). A wait on the ring's head, which the render thread rings as it takes each request: a doorbell, never a poll.
            let mut h = RING_HEAD.load(Ordering::Acquire);
            while h < tail {
                ferros_sys::wait(&RING_HEAD, h, 0);
                h = RING_HEAD.load(Ordering::Acquire);
            }
            ferros_sys::reply(&tok, &[0]);
        } else if op_is_sync(op) {
            while RING_DONE[slot].load(Ordering::Acquire) == done {
                ferros_sys::wait(&RING_DONE[slot], done, 0);
            }
            let len = unsafe { RING_RLEN[slot] } as usize;
            let reply = unsafe { RING_REPLY[slot] };
            ferros_sys::reply(&tok, &reply[..len.min(16)]);
        } else {
            // Replied before it is drawn: status 0, and "moved" for a frame as before.
            ferros_sys::reply(&tok, if frame { &[0, 1] } else { &[0] });
        }
        if op == 22 {
            let t = now() - t_in;
            CALL22[0].fetch_add(1, Ordering::Relaxed);
            CALL22[1].fetch_add(t, Ordering::Relaxed);
            CALL22[2].fetch_max(t, Ordering::Relaxed);
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn display_main(grants: u64, _input: u64, _input_len: u64) -> ! {
    // First: the image's own relocations (fontdue's `dyn OutlineBuilder` vtable is an absolute address in .rodata).
    unsafe { ferros_sys::relocate() };
    unsafe { PANIC_GRANTS = grants };
    // The stack is the kernel's, above the image now that the image carries its .bss (payload.ld): it had been landing on the last statics (2026-11-08). A server thread on its own static stack was tried that night and broke the capture op (op 30 faulted in its NEON compose); back to the one thread.
    // The gap between the image's end and this stack: the entry's header gives the kernel the .bss (payload.ld `__ferros_tail`), so the arc holds both; should that ever fail, the overlap is caught here, loud, not met later as corrupt statics.
    {
        #[cfg(target_arch = "aarch64")]
        unsafe extern "C" {
            static __image_end: u8;
        }
        #[cfg(target_arch = "wasm32")]
        unsafe extern "C" {
            #[link_name = "__heap_base"]
            static __image_end: u8;
        }
        let sp = ferros_sys::stack_pointer();
        let end = unsafe { &raw const __image_end } as usize;
        let gap = sp.wrapping_sub(end);
        if gap < 1 << 16 {
            ferros_sys::console(grants, alloc::format!("display: the image ends G#{:X} under the stack's top, less than its 64 KiB: the statics would be overwritten; refusing to start\n", gap).as_bytes());
            ferros_sys::exit(4);
        }
    }
    server(grants)
}

/// What a counter tick is worth in microseconds, 32.32, set once at the display's start (the first thing `server` does, before any thread of it is up): the counter's frequency does not change, so the one divide is taken there.
static US_A_TICK: AtomicU64 = AtomicU64::new(0);

/// Microseconds since `t0` (a `now()` value), floored: the ticks times `US_A_TICK`, a widening multiply and a shift.
/// Until 2026-12-14 every measuring mark was `ferros_sys::us_since`, a multiply by a million and a divide by the frequency, some thirty a frame (owner, of the display's 388 divides: "that sounds hot"; of these: "can we do those?").
/// The floor of a floored factor: at most one microsecond under the divide's answer for an interval under an hour, which is what a measuring line needs.
#[inline(always)]
pub(crate) fn us_since(t0: u64) -> u64 {
    ((now().wrapping_sub(t0) as u128 * US_A_TICK.load(Ordering::Relaxed) as u128) >> 32) as u64
}

fn server(grants: u64) -> ! {
    US_A_TICK.store((1_000_000 << 32) / freq(), Ordering::Relaxed);
    let mut log = Log { grants, buf: [0; 256], n: 0 };
    let pipe = Pipe { grants };
    let fb = ferros_sys::dma(cap(grants, S_FB)) as usize;
    FB_ADDR.store(fb, Ordering::Release);
    if fb == 0 || fb == u64::MAX as usize {
        log.s(b"display: no framebuffer region\n");
        log.flush();
        ferros_sys::exit(1);
    }
    // The heap in the display's own arc (`heap_init`); slot 9, the `display-heap` region it was until 2026-11-11, is not read.
    let (arc_top, arc_ceiling) = heap_init();

    // The DPU powered down (SYS_FACTS 30 = 1: Android's DECON hibernation at a jump, or ferros's own `dpu off`): no DECON or DSIM register may be touched before the kernel's `dpu` switch has powered it (the EL3 poison rule, the kernel's display.rs); then the whole pipe from reset (modeset::from_off, DISPLAY-DESIGN.md §8).
    // On the X3 for the power switches and the modeset: the kernel takes SYS_POWER only from its own core, and a thread nobody pinned runs on the workers. Unpinned, this thread started on the X3 (where init spawned it), took the `dpu` and `panel` switches there, and was on a worker by the modeset's `panel-vddd`, refused without the switch ever running: the panel came up without VDDD after two jumps, ran a few frames and stopped (2026-11-04). Unpinned again before any thread is spawned: they inherit the mask.
    ferros_sys::pin(ferros_sys::CORES_BIG);
    ferros_sys::sleep_until(now() + freq() / 1000);
    // akita's AK3B (docs/AK3B.md): the server takes ABL's lit pipe — its 8 bpc link at 60 Hz, ABL's raster, PPS and brightness — and sends the panel nothing of HK3's (no idle floor or TE mode, no brightness or TE2). The modeset takes DECON to the 10 bpc blend on that same link and raster only after checking ABL's every raster word against AK3B's (modeset.rs `akita_check`), and sends the panel nothing. 120 Hz and the brightness policy wait on the owner's design (AK3B.md "For the owner"). A DPU or panel left off, or a jump from Android, needs AK3B's own power-up and init, not written: refused.
    let akita = ferros_sys::akita();
    // komodo's KM4 the same way (`kept`).
    let kept = kept();
    if kept {
        let f = ferros_sys::facts().0;
        if f[30] == 1 || f[81] == 1 || f[31] == 6 {
            log.s(b"display: the panel is not as ABL lit it (DPU or panel off, or a jump), and its power-up is not written (docs/AK3B.md)\n");
            log.flush();
            ferros_sys::exit(3);
        }
        PANEL_HOLDS.store(0, Ordering::Release);
    }
    let from_off = ferros_sys::facts().0[30] == 1;
    if from_off {
        if !ferros_sys::power(cap(grants, S_DPU_POWER), true) || ferros_sys::facts().0[30] != 2 {
            log.s(b"display: the DPU is powered down and its switch did not bring it up; its registers are not touched\n");
            log.flush();
            ferros_sys::exit(3);
        }
        log.s(b"display: the DPU was powered down: switched on, the pipe from reset\n");
        log.flush();
    }

    // ABL's 8 bpc pipe to the 10 bpc blend, once (modeset.rs; the kernel did this before init until 2026-11-01): before the raster is read and before any frame or panel thread.
    let t_ms = now();
    // After the jump from a running Android (SYS_FACTS 31 = 6) the pipe runs Android's raster and panel mode (already 10 bpc). The raster below is then DECON's own output (the blender's background size), not the layer DMA's, which holds whatever layer Android drew last (1008x2023 on the sixth jump, 2026-11-01). The modeset is not forced: forcing it under Android's panel state was followed by the APM watchdog on jumps seven to nine.
    // Fact 31 = 7, ferros's own restart: the pipe is the last session's, and the whole modeset runs again the same way (on akita the panel's power-up is still not written, so there the pipe is taken as it stands).
    let jumped = match ferros_sys::facts().0[31] { 6 => true, 7 => !kept, _ => false };
    // Android switches the panel between 1008x2244 (its default "high resolution") and 1344x2992. A jump from 1008x2244 is drawn at that raster (touch then lands off: the controller reports in 1344x2992). Forcing the WQHD modeset there switched DECON and the DSC encoders but not the panel, which kept decoding in its scaled mode (the picture three-up, garbage below; the thirteenth jump, 2026-11-01): the stock driver changes the panel's resolution inside a full re-initialisation (reset, init set, PPS, C3/F2), not yet ported. Android set to "Full resolution" jumps clean.
    // After the jump the whole modeset runs again (force): with DECON left as Android configured it, ferros's frames never completed (the frame counter stood still, "settle timeout", the panel holding Android's last frame: the thirty-fifth jump). From Android's scaled mode as well: the modeset's PPS and resolution commands take the panel to its full raster (jump 37, 2026-11-02; the thirteenth jump's three-up had other causes, the X3 never launched among them).
    // The panel off (SYS_FACTS 81 = 1: its VCI off, a jump from a screen Android had timed out, or ferros's own `panel off`): its rails and reset pulse through the `panel` switch now, its init set inside the modeset after the link starts, display on after the first frame (DISPLAY-DESIGN.md §8 state B). The modeset is forced then: a running pipe needs the panel's PPS and init all the same.
    let panel_cold = ferros_sys::facts().0[81] == 1;
    if panel_cold {
        if !ferros_sys::power(cap(grants, S_PANEL_POWER), true) {
            log.s(b"display: the panel is off and its switch did not bring it up\n");
            log.flush();
            ferros_sys::exit(3);
        }
        PANEL_ON_DUE.store(1, Ordering::Release);
        log.s(b"display: the panel was off: rails on, reset, its init set next\n");
        log.flush();
    }
    // VDDD, asked again on a refusal: after three jumps it was refused at the kernel's door while `dpu` and `panel` just before it were taken, and a panel without VDDD stays black and stops its TE (2026-11-04). Each refusal is said; the kernel's flash log says which check refused it.
    let vddd = || {
        for _ in 0..4 {
            if ferros_sys::power(cap(grants, S_PANEL_VDDD), true) {
                return true;
            }
            console(grants, b"display: VDDD refused; asking again in 16 ms\n");
            ferros_sys::sleep_until(now() + freq() / 64);
        }
        false
    };
    let cold: Option<&dyn Fn() -> bool> = if panel_cold { Some(&vddd) } else { None };
    // On its rails with the DPU off, or after any jump: the modeset asks the panel whether it is showing, and wakes it through this switch if not (Android's screen off left it dozing with the DPU on as well as off).
    let reset = || ferros_sys::power(cap(grants, S_PANEL_POWER), true);
    let awake: Option<(&dyn Fn() -> bool, &dyn Fn() -> bool)> = if (from_off || jumped) && !panel_cold { Some((&reset, &vddd)) } else { None };
    log.at(b"modeset begins");
    // The jump from Android itself (fact 31 = 6, not ferros's own restart): its DQE and its panel are taken to the cold boot's state, never adopted (the panel left awake as Android set it showed the picture more contrasty than a cold boot's, 2026-11-12).
    let android = ferros_sys::facts().0[31] == 6;
    let rep = if from_off { modeset::from_off(&pipe, &ferros_dsi::Dsim(DsiGrant { grants }), android, cold, awake) } else { modeset::ten_bpc(&pipe, &ferros_dsi::Dsim(DsiGrant { grants }), jumped || panel_cold, jumped, android, cold, awake) };
    log.at(b"modeset done");
    if !rep.is_empty() {
        log.s(b"display: ");
        log.s(&rep);
        log.s(b"display: start to 10 bpc took ");
        log.dec(crate::us_since(t_ms) / 1000);
        log.s(b" ms\n");
        log.flush();
    }
    ferros_sys::pin(0);

    // The raster as the pipe runs it.
    let img = if jumped { pipe.rd(S_DECON, 0x0220) } else { pipe.rd(S_DMA0, RDMA_IMG_SIZE) };
    let (width, height) = ((img & 0xFFFF) as usize, (img >> 16) as usize);
    // After the jump, window 5 (the base layer ferros owns on a cold boot) and no other: Android leaves its own layers enabled (window 0 on the thirteenth jump, its blend word G#00FF0D02 still in place), and the first enabled one carried ferros's pixels too bright and posterized. Every other window off, from here.
    let win = if jumped {
        for w in 0..8u64 {
            if w != 5 {
                pipe.wr(S_WINCON, w * 0x1000, 0);
            }
        }
        // Their shadow copies latch at the next frame only with their own update bits.
        pipe.wr(S_DECON, SHD_REG_UP_REQ, pipe.rd(S_DECON, SHD_REG_UP_REQ) | SHD_GLOBAL | 0xFF);
        5
    } else {
        pipe.base_window()
    };
    log.s(b"display: ");
    log.dec(width as u64);
    log.s(b"x");
    log.dec(height as u64);
    log.s(b" window ");
    log.dec(win as u64);
    log.s(b" fb ");
    log.hex(fb as u32);
    log.s(b"\n");
    log.flush();
    if width == 0 || height == 0 || width > 4096 || height > 4096 {
        ferros_sys::exit(2);
    }
    // The back buffer: every frame is composited here, in cacheable memory, and copied to the framebuffer only at present. fluor reads every pixel it blends onto, and a read from the non-cacheable framebuffer costs about 300 ns: drawing straight into it took 2.7 s for one dashboard frame (2026-10-22: a screen-sized disc 394 ms, the scene 2.3 s, while clearing all 16 MB took 1 ms — the writes are combined, the reads are not).
    // The back buffer: the 16-bit canvas in its own region (8 bytes a pixel); the heap keeps its whole region.
    // With a GPU block at the start (GPU-COMPOSE.md step 6; owner, 2026-12-05: "don't put the CPU in the final compose path"), the canvas, the sprite arena (an open circle's text) and the wallpaper live in it, where the GPU composes and presents them (gpu.rs `deck`); without one (no GPU service at the start, as after a jump, or the pool too full) in the display's own regions, where no GPU job reaches them: the deck is then not drawn for the display's life (gpu.rs `deck_held`; owner, 2026-12-10: "GPU doesn't come up, sticks on boot circle"), and only the windows' frames and a flight's go out. Chosen here, once.
    let gblock = gpu::block_early(grants, width, height, core::mem::size_of::<WallHeld>());
    unsafe {
        DECK_BLOCK = gblock.map_or(0, |b| b.0);
        RING_BUF = gblock.map_or(0, |(b, d)| b + d.ring);
    }
    if gblock.is_some() {
        log.s(b"display: the deck's frames: composed and presented on the GPU alone (its layers in the GPU block); none goes out until the GPU is ready\n");
        log.flush();
    } else {
        // Kept: a production device keeps no console, and this start draws no deck.
        log.s(b"display: no GPU block at the start (no GPU service, as after a jump, or the pool too full): the deck is not drawn for this display's life, nothing of it is composed on the CPU\n");
        log.flush_flash();
    }
    let back = match gblock {
        Some((b, d)) => (b + d.canvas) as u64,
        None => ferros_sys::dma(cap(grants, S_CANVAS)),
    };
    if back == 0 || back == ferros_sys::ERR || (gblock.is_none() && (width * height * 8) > (32 << 20)) {
        log.s(b"display: no canvas region (display-canvas): cannot draw\n");
        log.flush();
        ferros_sys::exit(3);
    }
    let back = back as usize;

    // The core's clock, measured: 2^20 dependent adds take 2^20 cycles (1.8 ms at the 576 MHz measured 2026-10-22), so cycles per microsecond is the MHz this process runs at.
    let t_clk = now();
    let mut acc = 0u64;
    for _ in 0..(1u64 << 20) {
        #[cfg(target_arch = "aarch64")]
        unsafe {
            core::arch::asm!("add {0}, {0}, #1", inout(reg) acc)
        };
        #[cfg(target_arch = "wasm32")]
        {
            acc = core::hint::black_box(acc + 1);
        }
    }
    let us = crate::us_since(t_clk).max(1);
    log.s(b"display: core clock ~");
    log.dec((1u64 << 20) / us + (acc & 0));
    log.s(b" MHz\n");
    log.flush();
    let t_font = now();
    match glyphs::Glyphs::new(FONT) {
        Some(g) => unsafe { GLYPHS = Some(g) },
        None => {
            log.s(b"display: typeface failed to parse\n");
            log.flush();
            ferros_sys::exit(3);
        }
    }
    // The heap at each step of the start (`HEAP_STEP_NAMES`' order), for the budget line below (COMPOSITOR.md "Memory").
    let mut heap_at = [0usize; HEAP_STEPS];
    let mut hit_bytes = (0usize, 0usize);
    heap_at[0] = ALLOC.used();
    // The present stage's table and its 8-bit slice, built before the mark so they live for the process.
    let t_lut = now();
    let lut: &'static mut [u16] = alloc::vec![0u16; 65536].leak();
    let bright = ferros_sys::pref(ferros_sys::PREF_BRIGHTNESS);
    // The white preference and the room's target the present was last set for (ambient.rs): absolute and the set stop at start, so a start with another white sets its present at the first pass.
    let white_mode = ferros_sys::WHITE_ABSOLUTE;
    let applied = ambient::target(white_mode, bright);
    ambient::WHITE_V.store(applied.v.to_bits(), Ordering::Release);
    // The panel setting last sent (HBM, DBV): a change of the present that keeps it sends nothing to the panel.
    let (white0, peak0, hbm0, dbv0) = brightness(bright);
    let mut pst = PresentState { bright, white_mode, applied, panel: (hbm0, dbv0), phase: usize::MAX, last: None, said: false, steps: 0, in_calls: 0, fit_said: 0 };
    build_lut(lut, white0, peak0);
    unsafe { LUT_FOR = bright };
    // The display's own bake, the identity (bake.rs): working values to g2t codes, set before anything is drawn (the icons below are converted as they are built), and never again.
    bake::set_identity();
    // The not-loaded look's curves (draw.rs `look`), before any circle is drawn.
    draw::look_init();
    bake_consts();
    let tabs = bake::now().odt;
    // The present stage (present.rs): the canvas's g2t codes to the panel's codes, the roll-off for this white, the ODT, the power law; set before anything is presented, and again at each change of the brightness, the white preference or the room's light.
    present::init();
    let fit0 = present::set(present::Light::Tanh(odt::roll_off(white0, peak0)), odt::odt(), None);
    fit_line(&mut log, fit0);
    ambient::PANEL_NITS.store((peak0 / e_light()).to_bits(), Ordering::Release);
    // The f16 app light against the f32 one, over every value, once (neon.rs `light_check`), at this white's roll-off.
    {
        let (rel, at, steps) = neon::light_check(&odt::odt_tables(white0, peak0));
        log.s(b"display: f16 light against f32: worst ");
        log.dec(rel as u64);
        log.s(b" in 2^20 of the light at value ");
        log.dec(at as u64);
        log.s(b", most f16 steps ");
        log.dec(steps as u64);
        log.s(b"\n");
        log.flush();
    }
    // The ops 59 and 60 changes the render loop has applied (`DEV_GEN`).
    let mut dev_seen = 0u64;
    let lut_ms = crate::us_since(t_lut) / 1000;
    // Each app icon's mip chain (draw::Mips), premultiplied, built once and kept.
    // The icon cache's slots (`IconSlot`): the list alone, kept for the process, every slot empty; a slot's texels and chain are asked of the arc when the map first hands it an icon (op 79).
    {
        let slots: alloc::vec::Vec<Option<IconSlot>> = (0..ICON_SLOTS).map(|_| None).collect();
        unsafe {
            ICON_SLOT = Some(slots.leak());
            ICON_CACHE = Some(ferros_kept::icon::Cache::new(ICON_SLOTS));
            ICON_PIECES = Some(ferros_kept::icon::Pieces::default());
        }
    }
    heap_at[1] = ALLOC.used();
    unsafe {
        // The sprite arena and the wallpaper in the GPU block when it is there (above), the text layer the GPU reads; else the region.
        let sprites = match gblock {
            Some((b, d)) => (b + d.text) as u64,
            None => ferros_sys::dma(cap(grants, S_SPRITES)),
        };
        if let Some((b, d)) = gblock {
            // Each layer holds a screen and the wallpaper's record by `deck_layout`'s construction.
            ARENA = sprites as usize;
            ARENA_WORDS = d.layer / 8;
            sized::room(b + d.circles, gpu_layout::CIRCLE_LAYERS * d.layer / 8);
            WALL_BUF = b + d.wall;
            WALL_BACK = b + d.wall_back;
            WALL_ROOM = d.layer;
            DOCK_BUF = b + d.input;
            PAGE_BUF = b + d.page;
            CARD_BUF = b + d.card;
            GKEYS_BUF = b + d.keys_layer;
        } else if sprites != 0 && sprites != ferros_sys::ERR {
            // The region's lower 32 MiB are the sprites', its upper 32 MiB the wallpaper's (a full screen of baked pixels, 1344 × 2992 × 8 bytes, just fits).
            ARENA = sprites as usize;
            ARENA_WORDS = (32 << 20) / 8;
            WALL_BUF = sprites as usize + (32 << 20);
            // The wallpaper's record sits past the screen's pixels in the same 32 MiB (`WallHeld`): a screen too large for both is a bug here, not a case to fall back from.
            assert!(width * height * 8 + core::mem::size_of::<WallHeld>() <= 32 << 20, "the wallpaper and its record outgrow the region's upper half");
        } else {
            ARENA = alloc::vec![0u64; ARENA_WORDS].leak().as_mut_ptr() as usize;
        }
        ARENA_NEXT = 0;
        // The bars' rows and buffers, kept across calls (before the mark).
        let (top, bot) = chrome_rows(width, height);
        CHROME_TOP = top;
        CHROME_BOT = bot;
        plan_glass(width, height);
        // The console's circles are drawn in `BAR` over the chrome rows alone; the bars' decoded rows (`BAR_W`, its spans, its back buffers) reach the quick row's floor (quick.rs `rows`), where the row's sprites are composed (`bar_decode`). The sprites, kept for the process (quick.rs `init`).
        BAR = alloc::vec![0u64; (top + bot) * width].leak().as_mut_ptr() as usize;
        // The console's bodies (`BODY`), the chrome rows at the top: on husky 288 × 1344 × 8 bytes, 3.0 MiB; akita 239 × 1080, 2.0 MiB.
        let body_at = ALLOC.used();
        BODY = alloc::vec![0u64; top * width].leak().as_mut_ptr() as usize;
        log.s(b"display: console bodies ");
        log.dec((ALLOC.used() - body_at) as u64 >> 10);
        log.s(b" KiB\n");
        log.flush();
        // The console's decoded layer (`CON_DEC`), its chrome rows: clear until its first draw, which is whole.
        CON_DEC = alloc::vec![CLEAR; top * width].leak().as_mut_ptr() as usize;
        CON_DEC_SPAN = alloc::vec![(width, 0usize); top].leak().as_mut_ptr() as usize;
        let top = quick::rows(width, height, top);
        BAR_TOP = top;
        quick::init(width, height);
        // The privacy indicators' layer and the columns of it the bars carry, over the hole's rows (indicators.rs `init`).
        indicators::init(width, height);
        BAR_W = alloc::vec![CLEAR; (top + bot) * width].leak().as_mut_ptr() as usize;
        BAR_SPAN = alloc::vec![(0u16, 0u16); top + bot].leak().as_mut_ptr() as usize;
        BAR_W_BACK = alloc::vec![CLEAR; (top + bot) * width].leak().as_mut_ptr() as usize;
        // The compose-once bitmap (`CLEAN`), all clear: nothing is known to hold the background yet.
        CLEAN_W = width / 16;
        CLEAN = alloc::vec![0u8; (width / 16) * height].leak().as_mut_ptr() as usize;
        BAR_SPAN_BACK = alloc::vec![(0u16, 0u16); top + bot].leak().as_mut_ptr() as usize;
        heap_at[2] = ALLOC.used();
        // The hit map (hit.rs): the glass's, a u32 a pixel (owner and local id zipped), and the bars' ids, front and back.
        let (glass_b, bars_b) = hit::alloc(width, height, gblock.map(|(b, d)| b + d.hit));
        hit_bytes = (glass_b, bars_b);
        heap_at[3] = ALLOC.used();
        // The console worker's heap (1 MiB: a draw's tables and the glyphs it rasterises, reset after each draw) is in the spare the kernel maps after .bss (`heap_init`); its stack (its allocations are told by it), and its own glyph engine.
        CON_STACK_LEN = (*(&raw const CON_STACK)).len();
        CON_STACK_LO = (&raw const CON_STACK) as usize;
        CON_GLYPHS = glyphs::Glyphs::with_arena(FONT, 1 << 17);
        // The wallpaper loader's stack (`wall_loader`); its heap is in the spare too.
        LOAD_STACK_LEN = (*(&raw const LOAD_STACK)).len();
        LOAD_STACK_LO = (&raw const LOAD_STACK) as usize;
        LOAD_SIZE = (width, height);
    }
    unsafe {
        // Each publishing thread's row of composed blocks (`codes_row`): 16 KiB a thread; and its windows' baked layer rows (`layer_rows`): 43 KiB a thread.
        CODES_ROWS = alloc::vec![[0u64; 16]; CODES_BLOCKS * (PUB_WORKERS + 1)].leak().as_mut_ptr() as usize;
        LAYER_ROWS = alloc::vec![[0u64; 1344]; SURFACES * (PUB_WORKERS + 1)].leak().as_mut_ptr() as usize;
        // The flight's plane image and the capture's buffer (`PLANE`): a full screen, 30.7 MiB on the Pro, 19.8 MiB on the 8a.
        PLANE = alloc::vec![0u64; width * height].leak().as_mut_ptr() as usize;
    }
    heap_at[4] = ALLOC.used();
    // The publish workers' stacks, so the draw functions tell a worker's band of the scene by the stack it runs on (`draw::thread_slot`).
    unsafe { draw::WORKER_STACKS = (&raw const PUB_STACKS as usize, PUB_STACK, PUB_WORKERS) };
    ALLOC.mark();
    log.s(b"display: present table (E peak ");
    log.dec(peak0 as u64);
    log.s(b" cd/m2, white ");
    log.dec(white0 as u64);
    log.s(b", white at 10-bit code ");
    log.dec((lut[16384] >> 4) as u64);
    log.s(b") in ");
    log.dec(lut_ms);
    log.s(b" ms\n");
    log.flush();
    log.s(b"display: typeface up in ");
    log.dec(crate::us_since(t_font) / 1000);
    log.s(b" ms\n");
    log.flush();
    heap_start_log(&mut log, &heap_at, arc_top, arc_ceiling);
    log.s(b"display: hit map ");
    log.dec(hit_bytes.0 as u64 >> 10);
    log.s(b" KiB (a u16 a pixel), the bars' ids ");
    log.dec(hit_bytes.1 as u64 >> 10);
    log.s(if DEV { b" KiB (two); its view in the fourth phase by op 58\n" } else { b" KiB (two)\n" });
    log.flush();
    // The camera hole's knockout as planned: its rows and pixels (none while the board's hole is unmeasured, `HOLE_HUSKY`).
    {
        let rows = unsafe { core::slice::from_raw_parts(GLASS_ROWS as *const GlassRow, height + 1) };
        let mut held = rows[..height].iter().enumerate().filter(|(_, g)| g.hole_r > g.hole_l);
        let top = held.next();
        let (n, last, px) = held.fold((top.is_some() as u64, top.map_or(0, |t| t.0), top.map_or(0, |t| (t.1.hole_r - t.1.hole_l) as u64)), |(n, _, p), (y, g)| (n + 1, y, p + (g.hole_r - g.hole_l) as u64));
        log.s(b"display: the camera hole's knockout: ");
        log.dec(n);
        log.s(b" rows (");
        log.dec(top.map_or(0, |t| t.0 as u64));
        log.s(b" to ");
        log.dec(last as u64);
        log.s(b"), ");
        log.dec(px);
        log.s(b" pixels\n");
        log.flush();
    }

    let pixels: &mut [Px]= unsafe { core::slice::from_raw_parts_mut(back as *mut Px, width * height) };
    let screen: &mut [u32] = unsafe { core::slice::from_raw_parts_mut(fb as *mut u32, width * height) };

    // The layer is left on the boot ring's surface until a client's first frame: every present points it here first, so the ring stays up until the attest screen replaces it, with no black between (owner, 2026-11-05). The back buffer starts black.
    pixels.fill(0);

    // The panel's command path, and the link rate its TE timers are figured from (the DPHY PLL at +G#100 of the dphy0 grant).
    let dsi = ferros_dsi::Dsim(DsiGrant { grants });
    let hs_mbps = ferros_dsi::pll_hs_clk(|off| mmio_read(cap(grants, S_DPHY), 0x100 + off as u64) as u32);
    log.s(b"display: dsim ");
    log.s(if dsi.alive() { b"alive, link " } else { b"NOT alive, link " });
    log.dec(hs_mbps as u64);
    log.s(b" Mbps\n");
    log.flush();
    // The panel to 120 Hz (owner, 2026-12-03): the HK3's own script and DSIM's command-TE timers for it, as op 7 does from the host. ABL leaves it at 60 and a jump leaves it as Android had it, so every cold boot ran at 60 and a jumped one at 120, and the frame-counted flings came out a quarter as long after a jump.
    if !kept {
        let (_, fail) = dsi.sequence(ferros_dsi::hk3::REFRESH_120);
        dsi.set_cmd_te(120, hs_mbps, width as u32);
        if fail.is_none() {
            PANEL_HZ.store(120, Ordering::Release);
            PANEL_FLOOR.store(0, Ordering::Release);
        }
        log.s(if fail.is_none() { b"display: the panel at 120 Hz\n" as &[u8] } else { b"display: the panel's 120 Hz script failed; left as it was\n" });
    }
    // Nothing moves between presents, so the panel may rest: the 10 Hz auto-rate floor (its own engine drops the refresh when frames stop and comes back for the next one; DISPLAY-POWER.md: 150–190 mW under 120 Hz) — with the TE kept fixed at 120 Hz, as Android runs it: DECON triggers on TE, so a changeable TE at the floor would make every present wait for the next 100 ms tick (measured 10 Hz on the pin, 2026-10-16 night). Fixed, the panel inserts the frame at once and the saving stays. A client can change the floor (op 8).
    if dsi.alive() && !kept {
        log.at(b"panel idle + TE commands");
        let (_, f1) = dsi.sequence(ferros_dsi::hk3::IDLE_10);
        if f1.is_none() {
            PANEL_FLOOR.store(10, Ordering::Release);
        }
        let (_, f2) = dsi.sequence(ferros_dsi::hk3::TE_FIXED);
        log.s(if f1.is_none() && f2.is_none() { b"display: panel idle floor 10 Hz, TE fixed 120\n" } else { b"display: idle floor / TE command stuck\n" });
        log.flush();
    }

    // 10 bits when the kernel has put DECON in the 10 bpc blend (GLOBAL_CON bit 20, set by the modeset before the shell starts): the layer becomes 10-bit and every frame goes through the present stage, with the panel at its peak (HBM) so the table's headroom is real. Otherwise the 8-bit copy, as before.
    let ten = pipe.rd(S_DECON, 0x0020) & (1 << 20) != 0;
    // akita reaches 10 bits only through the modeset with ABL's own raster (modeset.rs `akita_check`); the 8-bit copy no longer feeds the compositor's phases (the publish writes them unconditionally), so without the blend there is nothing to draw with.
    if kept && !ten {
        log.s(b"display: the pipe is not in the 10 bpc blend; the 8-bit path cannot draw the shell\n");
        log.flush();
        ferros_sys::exit(3);
    }
    // The panel's setting for the white and its headroom is owed, not sent: the panel thread sends it once the present stage's first frame has started (`LAYER_OURS_AT`), so the kernel's boot surface, still on the layer, is never lit at the present stage's peak (the owner, 2026-12-06: "a blinding screen").
    if ten && dsi.alive() {
        PANEL_BRIGHT.store((hbm0 as u64) << 16 | dbv0 as u64, Ordering::Release);
        log.s(if akita { alloc::format!("display: 10 bits, the AK3B's DBV {dbv0} owed until the first frame of the present stage's\n").into_bytes().leak() as &[u8] } else { b"display: 10 bits, the panel's brightness owed until the first frame of the present stage's\n" });
    } else {
        log.s(b"display: 8 bits (DECON not in the 10 bpc blend)\n");
    }
    log.flush();
    unsafe { TEN = ten };
    // The temporal dither's four frames, when the region is granted and the pipe is in 10 bits.
    let phases = ferros_sys::dma(cap(grants, S_PHASES)) as usize;
    if ten && phases != 0 && phases != u64::MAX as usize && width * height * 4 <= 16 << 20 {
        unsafe {
            for k in 0..PHASES {
                PHASE_BASE[k] = phases + k * (16 << 20);
                phase_slice(k, width * height).fill(3);
            }
            TEMPORAL = true;
        }
        log.s(b"display: temporal dither on: four frames, flipped every 100 ms\n");
    } else {
        log.s(b"display: no temporal dither (spatial only)\n");
    }
    log.flush();
    let surf = ferros_sys::dma(cap(grants, S_APPSURF)) as usize;
    if surf != 0 && surf != u64::MAX as usize {
        // The surfaces' window: the whole region at its base, from init's spawn (the kernel keeps it whole for the server of `display` since 2026-11-12) and from a restart (the kernel's shell grants) alike. Rounded down to the slot size, a kernel from before that handed a surface of the region past its porch gives the same start.
        unsafe { SURFS = surf & !(SURFACE_BYTES - 1) };
    }
    let mut next_flip = now() + freq() / 10;
    // The screen as the kernel wants it (preference 2, the power key's), taken before the panel thread is spawned: that thread holds the panel to it from its start (a restarted server finds the panel as the last one left it), and this loop passes it each change after.
    let mut screen_off = ferros_sys::pref(ferros_sys::PREF_SCREEN_OFF) == 1;
    PANEL_SCREEN.store(screen_off as u64, Ordering::Release);
    // Before the receive thread starts: an app re-attaching while the screen is dark hears it is behind (events.rs `reattach`).
    events::DARK.store(screen_off, Ordering::Release);
    // The app window in front while the screen is dark (its surface and generation), told it is behind (`EV_BEHIND`) so it draws nothing for a dark panel (2026-11-21: apps drew all night on the Pro with the screen off): the one in front at screen off, one brought to the front while dark (op 59, its `EV_FRONT` held), or one that re-attached from an earlier display while dark and was in front (`events::dark_front_take`). Told it is in front (`EV_FRONT`) once the panel thread has the screen back (`PANEL_LIT` reaches `on_seq`, the sequence the screen on was posted under), and only if it is still the one in front. The window itself never leaves the front for this: the deck's order, `FULL` and the kernel's stop word are as they were.
    // The third field: no window of its own here yet (an app re-attached, or op 59 for a surface with none), whose show makes it once it is told it is in front.
    let mut dark_front: Option<(usize, u8, bool)> = None;
    let mut on_seq = 0u64;
    // A frame armed and not yet seen to start (Pipe::arm / settle).
    // The modeset re-sent the panel its PPS, raster and rate, and the panel drops what it was showing: black from here to the first client frame (464 to 1033 ms after the press, measured 2026-11-05). The layer is still on the boot ring's surface, so one frame now puts the ring back until the attest screen replaces it. Armed, not waited for (the frame-start count is not running yet; waiting cost a quarter second): the main loop's settle masks the trigger once the frame has started. A cold or jumped panel has shown nothing yet: the same frame is its first.
    // After a jump there is no ring of ferros's on the layer, only what Android left there: layer 0 is made wholly ferros's first (`own_layer`), on the phase or framebuffer the first frame shows (near black until the first client frame).
    if jumped {
        // The layer goes to phase 0 as it stands (black words), so nothing of Android's is fetched: the hold on an unwritten phase is not for this start.
        unsafe { PHASE_HOLDS = true };
        let r = pipe.own_layer(win, layer_fb(fb), width as u32, height as u32);
        log.s(if r[0] & IDMA_OP_STATUS != 0 { b"display: layer 0 owned after the jump, but DMA0 was busy: not forced; RDMA_ENABLE " as &[u8] } else { b"display: layer 0 owned after the jump, DMA0's update forced; RDMA_ENABLE " });
        log.hex(r[0]);
        log.s(b", its shadow IN_CTRL_0 ");
        log.hex(r[1]);
        log.s(b" P0 ");
        log.hex(r[2]);
        log.s(b" P1 ");
        log.hex(r[3]);
        log.s(b"\n");
        log.flush();
    }
    let mut armed: Option<u32> = Some(pipe.arm(win));
    // Whether this pass swapped in bars that changed: armed for the next frame at the pass's end (the flip's place).
    let mut bars_present = false;
    // The quick row's step those bars carry, with their publish in µs: counted into the slide line when armed (`slide_shown`).
    let mut bars_step: Option<(Step, u64)> = None;
    // The screenshot's degauss while it runs (`Degauss`, degauss.rs).
    let mut degauss: Option<Degauss> = None;
    // The notice that the GPU did not start (`notice_draw`): the cause it was drawn for while it is what the glass shows, None while it is not up or something else has written the phases since (a window, a flight, a degauss, a development drawing).
    let mut notice: Option<gpu::Held> = None;

    let mut frames = 0u64;
    // A puck drag under way: when the finger came down, and the frames shown by then (`puck::fingered`).
    let mut drag_measure: Option<(u64, u64)> = None;
    // A scaling measured, first stretched frame to the last (puck.rs `stretched`): when it began and the frame count then.
    let mut scale_measure: Option<(u64, u64)> = None;
    // A client owns the surface from its first `begin` on; until then this process paints its own screen and clock.
    let mut client_owned = false;
    // When the map last moved its camera: while someone is touching, poll the endpoint fast enough to follow a finger; at rest, slowly, so the core sleeps.
    let mut last_interaction = 0u64;
    let mut next_tick = (now() / freq() + 1) * freq();
    // The last tick's time: the frame counter divides by the time since it, so a late tick does not read as more frames a second.
    let mut frames_tick_at = now();
    // The request being run, copied out of its ring slot (`RING_ROOM`): grown by the arc as requests need.
    let mut msg = NO_ROOM;
    // The last frame copied out for a replay (`replay`), grown as frames need.
    let mut replay_room = NO_ROOM;
    let mut last_slow_log = 0u64;
    let mut last_reply = 0u64;
    // A second console writer: `log` is lent to the op handler for the whole pass.
    let mut tlog = Log { grants, buf: [0; 256], n: 0 };
    unsafe { SCREEN_WH = (width as u16, height as u16) };
    // The surfaces' owners known before the first call is taken (`live_gen`): registered after the receive thread, a display started again took its apps' first watches under generation 0, then dropped them as another owner's when the generation came (2026-11-20, the Pro).
    let surf_bell = ferros_sys::bell(ferros_sys::BELL_SLOTS, &SURF_LIVE);
    if surf_bell {
        SURF_BELL.store(true, Ordering::Release);
    }
    if ferros_sys::thread_spawn(receive, unsafe { &mut *(&raw mut RECV_STACK) }, grants) != 0 {
        log.s(b"display: no receive thread\n");
        log.flush();
    }
    // The facts' doorbell for the privacy indicators (`facts_bell`).
    if ferros_sys::thread_spawn(facts_bell, unsafe { &mut *(&raw mut FACTS_STACK) }, 0) != 0 {
        log.s(b"display: no facts doorbell thread: the privacy indicators follow the next idle look\n");
        log.flush();
    }
    // The room's light (ambient.rs): husky alone, where the leak and the matrix were measured; asleep on the light mailbox, and idle while the white preference is absolute.
    if !kept && ferros_sys::thread_spawn(ambient::thread, unsafe { &mut *(&raw mut AMBIENT_STACK) }, grants) != 0 {
        log.s(b"display: no ambient thread: the white preference stays absolute\n");
        log.flush();
    }
    // The pucks' lists arrive on their own endpoint (slot 9; puck.rs), each behind its kist's identity.
    puck::start(grants);
    // Frame-start interrupts, and only those, on at DECON (the bootloader leaves every source enabled, INT_EN G#303011, with frame-done pending and never cleared); the pending bits cleared first; then the thread that takes them.
    pipe.wr(S_DECON, INT_EN, 0);
    pipe.wr(S_DECON, INT_PEND, !0);
    pipe.wr(S_DECON, INT_PEND_EXTRA, !0);
    pipe.wr(S_DECON, INT_EN, 1 | INT_EN_FRAME_START);
    if ferros_sys::thread_spawn(vsync, unsafe { &mut *(&raw mut VSYNC_STACK) }, grants) != 0 {
        log.s(b"display: no vsync thread\n");
        log.flush();
    }
    // Op 24's waits, off the receive thread (`frame_waiter`).
    if ferros_sys::thread_spawn(frame_waiter, unsafe { &mut *(&raw mut FRAME_WAIT_STACK) }, 0) != 0 {
        log.s(b"display: no frame-wait thread\n");
        log.flush();
    }
    if ferros_sys::thread_spawn(panel, unsafe { &mut *(&raw mut PANEL_STACK) }, grants) != 0 {
        log.s(b"display: no panel thread\n");
        log.flush();
    }
    // The loader's reader (`wall_reader`), before the loader, idle until a stretch is posted; without it the loader reads on its own thread.
    if ferros_sys::thread_spawn(wall_reader, unsafe { &mut *(&raw mut READ_STACK) }, 0) == 0 {
        READER_UP.store(true, Ordering::Relaxed);
    } else {
        log.s(b"display: no wallpaper reader; the loader reads and converts in turn\n");
        log.flush();
    }
    // The wallpaper's loader (`wall_loader`), idle until a load.
    if ferros_sys::thread_spawn(wall_loader, unsafe { &mut *(&raw mut LOAD_STACK) }, grants) != 0 {
        log.s(b"display: no wallpaper loader\n");
        log.flush();
    }
    if !sized::start() {
        log.s(b"display: no circles' thread\n");
        log.flush();
    }
    for i in 0..PUB_WORKERS {
        if ferros_sys::thread_spawn(pub_worker, unsafe { &mut (*(&raw mut PUB_STACKS))[i] }, i as u64) != 0 {
            log.s(b"display: no publish worker\n");
            log.flush();
        }
    }
    // The GPU compose's thread (gpu.rs): its setup at once (the compose is on from the start), then asleep on its bell.
    gpu::start(grants);
    // The bars' producer (`console_worker`), on the workers with the rest.
    if ferros_sys::thread_spawn(console_worker, unsafe { &mut *(&raw mut CON_STACK) }, (width as u64) << 32 | height as u64) != 0 {
        log.s(b"display: no console worker\n");
        log.flush();
    }
    // The windows' owners (`reaper`): the kernel's bell on the surfaces changing hands, then the thread asleep on it. A kernel without the bell: the preference bytes alone, read each pass, as before.
    if surf_bell {
        if ferros_sys::thread_spawn(reaper, unsafe { &mut *(&raw mut REAP_STACK) }, 0) != 0 {
            log.s(b"display: no reaper thread\n");
            log.flush();
        }
    } else {
        log.s(b"display: no slots bell (a kernel from before 2026-11-12): no window counts as live, this display needs the kernel of its day\n");
        log.flush();
    }
    // The app in front for the kernel (`FRONT`, WINDOWS.md "Stop"): power + volume down reads it. A kernel from before refuses it: the chord then stops nothing.
    if !ferros_sys::bell_front(&FRONT) {
        log.s(b"display: the kernel takes no word for the app in front (a kernel from before 2026-11-18): power + volume down stops nothing\n");
        log.flush();
    }
    // The render thread on the big core (KERNEL.md "Cores": pinning by latency class — this is the one real compute path; receive and vsync stay on the workers, where the map and the touch server run, so a call hands off on the caller's own core). After the other threads are spawned: they inherit the mask.
    ferros_sys::pin(ferros_sys::CORES_BIG);
    // The present before and after the bake, and B+'s under walk (`under_bench`), measured on this core once (development builds), their scratch freed with the frame's.
    if DEV {
        ferros_sys::sleep_until(now() + freq() / 1000);
        present_bench(width, &mut log);
        under_bench(width, &mut log);
        ALLOC.reset();
    }
    // A person already unlocked (a display restarted after attest): their wallpaper as their space keeps it, their own or the one made on this device, so a restart does not lose it until the next attest; read by the loader while the screen is drawn. Before attest their space is closed, nothing is read, and the attest screen says when it opens (op 42).
    // A wallpaper this display's run before left whole in the region shown before the first frame, when the person's space still holds it (`wall_adopt`): a restart puts no black between it and itself.
    if unsafe { WALL_BUF } != 0 {
        wall_adopt(grants, width, height, &mut log);
        // None held from a run before: the plain field from the first frame, never black (owner, 2026-12-06); a load that finds the person's puts theirs in its place.
        if unsafe { !WALL_ON } {
            wall_field(width, height);
        }
        wall_load(false);
    }
    let (mut frames_last_tick, mut starts_last_tick) = (0u64, 0u64);
    loop {
        // The doorbell as this pass starts (`BELL`): the wait at its end sleeps only while nobody has rung since.
        let bell = BELL.load(Ordering::Acquire);
        // The process watchdog's pet, once a pass (ferros_sys::pet; measuring, `diag pets`).
        ferros_sys::pet();
        // One op, as the endpoint's header lists them: the reply's first byte is the status, the return the reply's length.
        let mut handle = |m: &[u8], out: &mut [u8; 16]| -> usize {
            let mut len = 1usize;
            out[0] = 0;
            unsafe { CUR_OP = m.first().copied().unwrap_or(0) };
            // 46 `flight frame [camera op, 18 bytes][α u16]`: one frame of a flight to or from the open page (op 45 took it), the camera now and the page's opacity (65535 whole). It is a deck frame at that camera with the page's circle in front of the deck's (`FLY`): the camera op below draws it, told the fade, keeping what the canvas holds (flag bit 0) and as one of a motion (bit 1), so the circles' buffers are sampled as they are. Status 3 with no flight to fly (none taken, an app in front, the page no longer up as the flight took it): the map draws the frame whole.
            let mut fly_cam = [0u8; 18];
            let mut fly_alpha = None;
            let m = if m.first() == Some(&46) && m.len() >= 21 && m.get(21) != Some(&2) {
                let page = unsafe { (*(&raw const FLIGHT)).filter(|f| f.land.is_none()).map(|f| f.page) };
                let key = unsafe { (*(&raw const CLEAN_KEY)).filter(|_| REGION_ON) };
                match (page, key) {
                    (Some(page), Some(key)) if flight_free() && key.1 == page && gpu::arrows() => {
                        unsafe {
                            if (*(&raw const FLY)).is_none() {
                                FLY = Some(Fly { page, q: key.0 });
                                gpu::CANVAS_OUT.store(true, Ordering::Release);
                            }
                        }
                        fly_cam.copy_from_slice(&m[1..19]);
                        fly_cam[13] = 3;
                        fly_alpha = Some(u16::from_le_bytes([m[19], m[20]]));
                        last_interaction = now();
                        &fly_cam[..]
                    }
                    _ => {
                        out[0] = 3;
                        return len;
                    }
                }
            } else {
                m
            };
            // A surface that is not the caller's (`HOLDS`, the request's): refused, whether the op came alone or inside a batch or a flight.
            if let Some(k) = not_theirs(m, unsafe { HOLDS }) {
                out[0] = not_yours(m[0], k);
                return len;
            }
            // A level above the app's from a caller that is not the system's: refused the same way.
            if let Some(level) = level_not_theirs(m, unsafe { HOLDS }) {
                out[0] = level_refused(level, unsafe { HOLDS });
                return len;
            }
            match m.first() {
                Some(1) => {
                    client_owned = true;
                    unsafe { CLIENT_DREW = true };
                    // A plain frame: no region op is pending, and the clear below takes the clean window out of the canvas.
                    unsafe {
                        REGION_REQ = None;
                        CLEAN_KEY = None;
                        PAGE_BAND = NO_BAND;
                        SCROLL_REQ = None;
                        SCROLLED = false;
                        // The ops in front of the deck (`over_frame`): a frame's start empty and their place not yet chosen; a box redrawn between frames follows the frame it replays (the layer holds them, or the canvas does); the ops that make a flight's image go where they went, the overlay as it stands.
                        if { CLIP_PHASE }.is_some() {
                            OVER_PICK = if OVER_ON { 1 } else { 2 };
                        } else if FLIGHT_PRE == 0 {
                            OVER_NEW.k = 0;
                            OVER_NEW.n = 0;
                            OVER_PICK = 0;
                        }
                    }
                    // Only what the last frame drew needs clearing; the rest of the back buffer is still empty. Between frames (the clock's redraw), only the clip.
                    unsafe {
                        if { CLIP_PHASE }.is_some() {
                            // A box redrawn between frames: on the canvas, or while the canvas is a ring (`CANVAS_OFF`) on the scratch it is drawn on and copied from (the camera op).
                            let target = if CANVAS_OFF != (0, 0) { plane_image(width, height) } else { &mut *pixels };
                            draw::clear(target, width, draw::CLIP.clip(width, height));
                        } else {
                            // A frame begun: the canvas holds no finished plane frame until its camera op.
                            CANVAS_CAM = None;
                            (*(&raw mut ORB_PLAIN)).clear();
                            ORB_PLAIN_ROWS = None;
                            // Held until the frame shows whether it is a pan from the last (`PAN`, the camera op) or whole: a pan keeps what the canvas holds.
                            CLEAR_PENDING = true;
                            CUR_DMG = draw::Rect::EMPTY;
                        }
                    }
                }
                // The page's drawing ops (2 text, 3 rect, 16 disc, 19 turned text, 47 button, 48 slider, 49 radio, 50 checkbox; `page_op`): after a region op, kept for the front layer and drawn at the camera op, only where they changed (`front_frame`); otherwise drawn into the canvas now.
                // A band op (20) sets the rows the ops after it are drawn in: kept in the front list in its place (its rectangle the band, so a band that moved redraws it), and the ops after it kept with their rectangles cut to it, one wholly outside it not kept at all.
                // 93 `scroll band [y0 i16][y1 i16][scroll i32]` (2026-12-05, GPU-COMPOSE.md 6.14): a band as op 20 whose ops are in the page's own rows, the scroll added (the map's `Batch::scroll_band`); after a region op they are the ring's (`ring_frame`), drawn only where rows come into view.
                Some(93) if m.len() >= 9 => {
                    let band = band_of(m, width);
                    unsafe {
                        PAGE_BAND = band;
                        SCROLL_REQ = Some((band.y0, band.y1, i32::from_le_bytes([m[5], m[6], m[7], m[8]])));
                        SCROLLED = true;
                        // The deck's overlay keeps no band: the ops from here go into the canvas, behind the frame's ops before them as their order asks.
                        OVER_PICK = 2;
                    }
                }
                Some(20) if m.len() >= 5 => {
                    let band = band_of(m, width);
                    unsafe {
                        PAGE_BAND = band;
                        SCROLLED = false;
                        // As op 93: the overlay keeps no band.
                        OVER_PICK = 2;
                    }
                    let collect = unsafe { { REGION_REQ }.is_some() } && front_layer(width, height).is_some();
                    if collect && !unsafe { &mut *(&raw mut FRONT_NEW) }.push(m, band) {
                        out[0] = 2;
                    }
                }
                // A picture (98) is the system's alone, as its texels are (ops 95 to 97): [4] (`NOT_YOURS`) from another caller, alone or inside a batch, and nothing drawn.
                Some(98 | 106) if !system(unsafe { HOLDS }) => out[0] = NOT_YOURS,
                // After op 103 in its batch: the op drawn into the card's layer under what the batch drew there before, cut to the card's region.
                Some(2 | 3 | 16 | 19 | 47 | 48 | 49 | 50 | 77 | 91 | 98) if unsafe { CARD_DRAW } => {
                    // SAFETY: `CARD_BUF` is a layer of the display's block, which holds a full screen (`deck_layout`), the render thread's alone, and no job is in flight while it draws (each is waited for); `CARD_DRAW` is set only with a card up and the layer there.
                    let (card, rect) = unsafe { (core::slice::from_raw_parts_mut(CARD_BUF as *mut Px, width * height), (*(&raw const CARD)).map_or(draw::Rect::EMPTY, |c| c.rect)) };
                    let held = unsafe { core::mem::replace(&mut *(&raw mut draw::CLIP), rect) };
                    if page_op(m, Some(card), width, height).is_none() {
                        out[0] = 1;
                    }
                    unsafe { draw::CLIP = held };
                }
                Some(2 | 3 | 16 | 19 | 47 | 48 | 49 | 50 | 77 | 91 | 98 | 106) => {
                    let collect = unsafe { { REGION_REQ }.is_some() } && front_layer(width, height).is_some();
                    let band = unsafe { PAGE_BAND };
                    if collect && unsafe { SCROLLED } {
                        // A scroll band's op: kept for the ring in the page's rows (`ring_frame`), its rectangle the page's.
                        match page_op(m, None, width, height) {
                            Some(r) if unsafe { &mut *(&raw mut RING_NEW) }.push(m, r) => {}
                            Some(_) => out[0] = 2,
                            None => out[0] = 1,
                        }
                    } else if collect {
                        let f = unsafe { &mut *(&raw mut FRONT_NEW) };
                        match page_op(m, None, width, height).map(|r| r.intersect(band)) {
                            // Wholly outside the band: nothing of it is ever drawn.
                            Some(r) if r.is_empty() => {}
                            Some(r) if f.push(m, r) => {}
                            // The arc gave no room to keep it (the device out of memory): refused, status 2.
                            Some(_) => out[0] = 2,
                            None => out[0] = 1,
                        }
                    } else if unsafe { OVER_PICK == 1 && { CLIP_PHASE }.is_some() } {
                        // A box redrawn between frames, the frame's ops in front of the deck in the overlay's layer: it holds them as the frame drew them, and nothing of them goes into the canvas.
                    } else if unsafe { { CLIP_PHASE }.is_none() && (OVER_PICK == 1 || (OVER_PICK == 0 && over_wanted())) } {
                        // In front of the deck while the GPU composes the pucks' circles (`over_frame`): kept for the overlay's layer, drawn at the frame's end where they changed; the canvas is not drawn on.
                        unsafe { OVER_PICK = 1 };
                        match page_op(m, None, width, height) {
                            Some(r) if unsafe { &mut *(&raw mut OVER_NEW) }.push(m, r) => {}
                            Some(_) => out[0] = 2,
                            None => out[0] = 1,
                        }
                    } else {
                        // Into the canvas, and every op after it in this frame: one put in the overlay's layer later would lie in front of this one, sent before it.
                        unsafe { OVER_PICK = 2 };
                        // The frame's held clear first: something is drawn into the canvas, so the frame is whole.
                        unsafe {
                            if { CLIP_PHASE }.is_none() {
                                CANVAS_CAM = None;
                            }
                            // Drawn into at the screen's own coordinates: a ring's offset undone first (`canvas_home`).
                            canvas_home(pixels, width, height, true);
                            if CLEAR_PENDING {
                                draw::clear(pixels, width, PREV_DMG.clip(width, height));
                                CLEAR_PENDING = false;
                            }
                        }
                        // Inside the band as well as whatever clip holds (a puck's box between frames), the clip as it was after.
                        let held = unsafe { draw::CLIP };
                        let c = held.intersect(band);
                        // An op wholly outside the band (or the clip) is skipped, as the front path does not keep it.
                        if !c.is_empty() {
                            unsafe { draw::CLIP = c };
                            // A scroll band's op drawn straight: moved up by the scroll first (none left of it in the band: nothing drawn).
                            let moved = match unsafe { (SCROLLED, SCROLL_REQ) } {
                                (true, Some((_, _, sc))) => op_moved(m, -sc, (c.y0 + sc, c.y1 + sc), unsafe { &mut *(&raw mut RING_OP) }),
                                _ => Some(m),
                            };
                            // An orb of a scroll band drawn straight: nothing goes into the canvas for it, and its circle on the glass (the page's row less the scroll, the centre between pixels) is the arrow table's at the camera op, on the band's rows (`c`: from row 0 on by the clip, its end the band's own i16, so each fits its half of the kernel's word).
                            if let (Some(&106), true, Some((_, _, sc)), true) = (m.first(), unsafe { SCROLLED }, unsafe { SCROLL_REQ }, m.len() >= 11) {
                                let (x, y, d) = (i16::from_le_bytes([m[1], m[2]]) as i64, i16::from_le_bytes([m[3], m[4]]) as i64, u16::from_le_bytes([m[5], m[6]]) as i64);
                                unsafe {
                                    (*(&raw mut ORB_PLAIN)).push((u32::from_le_bytes([m[7], m[8], m[9], m[10]]), x << 8, (y - sc as i64) << 8, d << 7));
                                    ORB_PLAIN_ROWS = Some((c.y0, c.y1));
                                }
                            }
                            if let Some(m) = moved {
                                match page_op(m, Some(&mut *pixels), width, height) {
                                    Some(r) => unsafe { CUR_DMG = CUR_DMG.union(r.intersect(band).clip(width, height)) },
                                    None => out[0] = 1,
                                }
                            }
                            unsafe { draw::CLIP = held };
                        }
                    }
                }
                // 18 `region [cx i16][cy i16][r u16][ground u32]`: the open circle, landed, as an app's region (COMPOSITOR.md): in place of `begin`. The page's ops that follow are the front layer; the camera op after them makes the clean window (this ground, the scene under it) if it is not current, and publishes only what the page changed.
                Some(18) if m.len() >= 11 => {
                    client_owned = true;
                    unsafe { CLIENT_DREW = true };
                    let mut q = [0u8; 10];
                    q.copy_from_slice(&m[1..11]);
                    unsafe {
                        REGION_REQ = Some(q);
                        over_drop();
                        FRONT_NEW.k = 0;
                        FRONT_NEW.n = 0;
                        RING_NEW.k = 0;
                        RING_NEW.n = 0;
                        SCROLL_REQ = None;
                        SCROLLED = false;
                        CANVAS_CAM = None;
                        PAGE_BAND = NO_BAND;
                    }
                    // No room for a front layer: the frame as before, the page into the canvas from a clear frame (the ground goes under it at the camera op).
                    if front_layer(width, height).is_none() {
                        unsafe {
                            draw::clear(pixels, width, PREV_DMG.clip(width, height));
                            CUR_DMG = draw::Rect::EMPTY;
                            CLEAN_KEY = None;
                        }
                    }
                }
                Some(4) => {
                    // The canvas as the screen: a ring's offset undone first.
                    canvas_home(pixels, width, height, true);
                    unsafe {
                        if CLEAR_PENDING {
                            draw::clear(pixels, width, PREV_DMG.clip(width, height));
                            CLEAR_PENDING = false;
                        }
                    }
                    // The frame's ops in front of the deck, when they went to the overlay's layer (the whole screen is published below).
                    let _ = over_frame(width, height);
                    // The finished frame to the framebuffer: reads from cache, writes combined.
                    if ten && unsafe { TEMPORAL } { publish_next(pixels, width, height, &tabs, draw::Rect::full(width, height)) } else if ten { publish10(pixels, screen, width, &tabs) } else { publish(pixels, screen) }
                    ferros_sys::dma_barrier();
                    pipe.program_layer(win, layer_fb(fb), width as u32, height as u32);
                    let (moved, _) = pipe.present(win);
                    frames += 1;
                        FRAMES.store(frames, Ordering::Relaxed);
                    out[1] = moved as u8;
                    len = 2;
                }
                Some(12) => {
                    // The scene changed: the last frame no longer matches it, so the clock is not redrawn from it until the client sends the frame that does (a pinch's renormalise rescaled the scene under the old camera, and the replay drew a clock and scenery at the wrong scale into the clock's square, 2026-10-24).
                    // The last deck frame goes too (2026-12-13, the owner: "Still blanks upon motion stop."): its camera is the old scene's. At a release the map rescales the world to zoom one and sends 12, 13, the turns, the glows, the pies and the pucks as calls of their own before the frame that matches (map `renormalise`, `send_scene`), and a pass of this loop between two of them with a puck's square due drew `LAST_DECK` again whole: no circle at all after 12, or the rescaled circles under the old zoom after 13, every puck told hidden or a wrong size and its circle dropped from the GPU's hands with no line (puck.rs `scene_end`). Measured on the Pro (target/farm/blank-stop/console.txt): "replays 2 whole" and "a square shrunk to A#296 and stretched to A#221 256ths" across two pinches, and both live pucks handed to the GPU again after each with no line for their leaving. Until the map's frame nothing is drawn again; a puck's square taken meanwhile shows in that frame.
                    unsafe { LAST_FRAME.1 = 0; LAST_DECK.1 = 0 };
                    unsafe { SCENE_LIFT = None };
                    LAST_FRAME_CLEARED.store(12, Ordering::Relaxed);
                    client_owned = true;
                    unsafe { CLIENT_DREW = true };
                    unsafe {
                        SCENE_N = 0;
                        SCENE_GEN = SCENE_GEN.wrapping_add(1);
                        GEN_OP = 1;
                    }
                }
                Some(13) if m.len() >= 2 => {
                    // The scene changed: the last frame no longer matches it, so the clock is not redrawn from it until the client sends the frame that does (a pinch's renormalise rescaled the scene under the old camera, and the replay drew a clock and scenery at the wrong scale into the clock's square, 2026-10-24).
                    // And the last deck frame, as op 12.
                    unsafe { LAST_FRAME.1 = 0; LAST_DECK.1 = 0 };
                    LAST_FRAME_CLEARED.store(13, Ordering::Relaxed);
                    client_owned = true;
                    unsafe { CLIENT_DREW = true };
                    unsafe { SCENE_GEN = SCENE_GEN.wrapping_add(1); GEN_OP = 2 };
                    // A sprite holds its circle's name (a kist's, a squareless puck's) and is kept by the circle's place in the scene, which may be another thing's now: every sprite drawn again, into the room it has.
                    // The circles' own buffers (sized.rs) are kept: each is known by what it shows (the theme, its state, its icon and art), so a circle that is the same thing goes on from its buffer, and one that is another thing's now is never shown from it (`place`'s `kin`). Until 2026-12-14 a scene handed over gave the whole arena out anew and every circle was drawn again, which the map's scene at the end of a two-finger turn made a frame of grey on every kist (owner: "occasional flickers of 1 frame grey on all the kists ... immediately upon release").
                    unsafe {
                        for s in 0..256 {
                            SPRITES[s].valid = false;
                        }
                    }
                    let count = m[1] as usize;
                    let mut at = 2usize;
                    for _ in 0..count {
                        if at + 30 > m.len() || unsafe { SCENE_N } >= 256 {
                            out[0] = 2;
                            break;
                        }
                        let i32le = |i: usize| i32::from_le_bytes([m[i], m[i + 1], m[i + 2], m[i + 3]]);
                        // Bytes 13 and 14 are the place's 256ths of a world unit (0 from a map before 2026-12-14, whose places are whole). Bytes 15 to 29 were the rest of the circle's name; no circle shows one since 2026-12-11 (owner: every kist and puck has an icon, and names on the deck are gone), and they are not read.
                        let c = Circle { x: i32le(at), y: i32le(at + 4), fx: m[at + 13], fy: m[at + 14], fr: 0, r: u16::from_le_bytes([m[at + 8], m[at + 9]]), ring: m[at + 10], lit: m[at + 11], icon: m[at + 12], c: 16384, s: 0, glow: 0, count: 0, pie: ferros_glow::pie::Shares::DONE };
                        unsafe {
                            SCENE[SCENE_N] = c;
                            SCENE_N += 1;
                        }
                        at += 30;
                    }
                }
                // 78 `icon have [hp 32]`: the cache's slot holding that icon as its scene icon (`ICON_SLOT0` + k), or 0 when it holds none (the map then hands it over, op 79). The system's alone, as op 79.
                Some(78) if m.len() >= 33 => {
                    let hp = ferros_thing::Hp::from_bytes(m[1..33].try_into().expect("33 bytes or more, by the arm's guard"));
                    // SAFETY: the render thread's alone, between frames.
                    let slot = unsafe { (*(&raw mut ICON_CACHE)).as_mut() }.and_then(|c| c.slot(&hp));
                    out[0] = if !system(unsafe { HOLDS }) { 0 } else { slot.map_or(0, |k| ICON_SLOT0 + k as u8) };
                }
                // 79 `icon put [hp 32][offset u32][texels…]`: a piece of an icon's texels (ferros_kept::icon: straight `g2t` RGBA at the icon's own size, `TEXELS` in all), in order from 0. → [0 more due][1 built, then its slot][2 dropped: out of order, past the size, no room, or not the system's].
                // Only the system hands icons over (the map, which read it from the vault under that `hp`): a kist's pieces would put its pixels under another kist's icon.
                Some(79) if m.len() >= 37 => {
                    let hp = ferros_thing::Hp::from_bytes(m[1..33].try_into().expect("33 bytes or more, by the arm's guard"));
                    let offset = u32::from_le_bytes([m[33], m[34], m[35], m[36]]) as usize;
                    len = 2;
                    // SAFETY: the render thread's alone, between frames (as `rebake` fills the chains).
                    let done = if system(unsafe { HOLDS }) { unsafe { (*(&raw mut ICON_PIECES)).as_mut() }.map(|p| p.take(&hp, offset, &m[37..])) } else { None };
                    match done {
                        Some(None) => out[0] = 0,
                        None => {
                            ferros_sys::console_flash(unsafe { PANIC_GRANTS }, alloc::format!("display: icon put refused: the caller is not the system (holds G#{:X})", unsafe { HOLDS }).as_bytes());
                            out[0] = 2;
                        }
                        Some(Some(texels)) => {
                            // The slots the scene shows now stay; the new icon takes its own slot, an empty one, or the one used longest ago.
                            let keep: alloc::vec::Vec<usize> = unsafe { (&*(&raw const SCENE))[..SCENE_N].iter().filter_map(|c| icon_slot(c.icon)).collect() };
                            // SAFETY: as above.
                            let slots = unsafe { (*(&raw mut ICON_SLOT)).as_mut() }.expect("the icon slots are made at the start");
                            let k = unsafe { (*(&raw mut ICON_CACHE)).as_mut() }.and_then(|c| c.put(hp, (), &keep));
                            // The slot's memory, the first time it takes an icon: its texels, then its chain, one run of the arc's, zeroed as the arc gives it and never given back. Refused by the arc (the device out of memory): the icon is dropped, said in the kept log, and its circle drawn in the fill (`icon_mips` finds no chain).
                            let k = k.filter(|&k| {
                                if slots[k].is_some() {
                                    return true;
                                }
                                let chain = draw::Mips::texels(ICON_SIDE) * core::mem::size_of::<Px>();
                                let mut room = NO_ROOM;
                                if !room.fit(ferros_kept::icon::TEXELS + chain) {
                                    ferros_sys::console_flash(unsafe { PANIC_GRANTS }, b"display: no memory for another icon's slot (the arc refused it): that circle is drawn in the theme's fill\n");
                                    return false;
                                }
                                // SAFETY: the run is `room.cap` bytes of this process's own, at least the texels and the chain, page aligned (the arc grows by frames), held by this slot alone for the process's life; `TEXELS` is a multiple of 8, so the chain after it is aligned for `Px`.
                                let held = unsafe { core::slice::from_raw_parts_mut(room.at as *mut u8, ferros_kept::icon::TEXELS) };
                                let mips = unsafe { draw::Mips::build_at((room.at + ferros_kept::icon::TEXELS) as *mut Px, held, ICON_SIDE, &icon_decode()) };
                                slots[k] = Some(IconSlot { texels: held, mips });
                                true
                            });
                            match k {
                                None => out[0] = 2,
                                Some(k) => {
                                    let slot = slots[k].as_mut().expect("made just above when it was empty");
                                    // The circles' thread may be drawing from this slot's mips: at rest first (sized.rs `settle`).
                                    sized::settle();
                                    slot.texels.copy_from_slice(&texels);
                                    slot.mips.fill(slot.texels, &icon_decode());
                                    // What was drawn from that slot before is another icon's: every sprite made again, the last frame and the plane's images not reused.
                                    unsafe {
                                        for s in 0..256 {
                                            SPRITES[s].valid = false;
                                            SPRITES[s].cap = 0;
                                        }
                                        ARENA_NEXT = 0;
                                        sized::forget();
                                        // SAFETY: the slot's chain lives for the process (its memory is never given back), and the circles' thread reads it only between this and the next `settle`.
                                        sized::icon_put(k, &*(&raw const slot.mips));
                                        LAST_FRAME.1 = 0;
                                        SCENE_GEN = SCENE_GEN.wrapping_add(1);
                                        GEN_OP = 3;
                                    }
                                    ferros_sys::console_flash(unsafe { PANIC_GRANTS }, alloc::format!("display: icon G#{:02X}{:02X}{:02X}{:02X} built in slot A#{k}", hp.as_bytes()[0], hp.as_bytes()[1], hp.as_bytes()[2], hp.as_bytes()[3]).as_bytes());
                                    out[0] = 1;
                                    out[1] = ICON_SLOT0 + k as u8;
                                }
                            }
                        }
                    }
                }
                // 95 `picture have [name 32]` → [1] the picture of that name is held whole, [0] it is not (the map then hands it over, op 96), or the caller is not the system's.
                Some(95) if m.len() >= 33 => {
                    let name: &[u8; 32] = m[1..33].try_into().expect("32 bytes, by the arm's guard");
                    // SAFETY: the render thread's alone, between frames.
                    out[0] = (system(unsafe { HOLDS }) && unsafe { (*(&raw const PICTURE)).whole(name) }) as u8;
                }
                // 96 `picture put [name 32][length u64][offset u64][texels…]`: a piece of a picture's texels (ferros_kept::picture: 3 bytes a texel, row by row), in order from 0. → [0] more due, [1] whole, [2] no room (the arc refused the length), [3] refused (out of order, past the length, a length of nought, or whole with bytes that are not its name's), [4] (`NOT_YOURS`) not the system's.
                // A piece at offset 0 begins a picture: the one held is let go first, its bytes wiped, and the room fitted to the new length by the arc; there is one picture at a time and no size of the display's own.
                // The system's alone (the map, which made the texels from the kernel's census): the picture is the person's memory, and a kist's pieces would put its pixels on the system's page.
                Some(96) if m.len() >= 49 => {
                    let name: &[u8; 32] = m[1..33].try_into().expect("32 bytes, by the arm's guard");
                    let u64le = |i: usize| u64::from_le_bytes(m[i..i + 8].try_into().expect("8 bytes, by the arm's guard")) as usize;
                    let (length, offset) = (u64le(33), u64le(41));
                    // SAFETY: the render thread's alone, between frames.
                    let (held, room) = unsafe { (&mut *(&raw mut PICTURE), &mut *(&raw mut PICTURE_ROOM)) };
                    out[0] = if !system(unsafe { HOLDS }) {
                        ferros_sys::console(unsafe { PANIC_GRANTS }, alloc::format!("display: picture put refused: the caller is not the system (holds G#{:X})\n", unsafe { HOLDS }).as_bytes());
                        NOT_YOURS
                    } else {
                        let mut room_ok = true;
                        if offset == 0 {
                            held.drop(room.get_mut(held.len()));
                            // WHY the first test: the length is the client's, and `Room::fit` asks the arc for the next power of two. PROOF: past 2^63 there is none, the ask would wrap to nought, be granted, and the room be taken for `length` bytes it does not have.
                            room_ok = length.checked_next_power_of_two().is_some() && room.fit(length) && held.begin(name, length);
                        }
                        if !room_ok {
                            // A length of nought is no picture (3); any other is one the arc gave no room for (2).
                            held.drop(&mut []);
                            if length == 0 { 3 } else { 2 }
                        } else {
                            match held.take(room.get_mut(held.len()), name, length, offset, &m[49..]) {
                                ferros_kept::picture::Took::More => 0,
                                ferros_kept::picture::Took::Whole => 1,
                                ferros_kept::picture::Took::Refused => 3,
                            }
                        }
                    };
                }
                // 97 `picture drop`: the picture held let go, its bytes wiped (the map, leaving the Device page, and at its own start). The system's alone; from another caller nothing is done.
                Some(97) => {
                    if system(unsafe { HOLDS }) {
                        // SAFETY: the render thread's alone, between frames.
                        let (held, room) = unsafe { (&mut *(&raw mut PICTURE), &mut *(&raw mut PICTURE_ROOM)) };
                        held.drop(room.get_mut(held.len()));
                    } else {
                        out[0] = NOT_YOURS;
                    }
                }
                Some(57) if m.len() >= 2 => {
                    // Circles' states (ferros_glow): the clean window and the flight's plane image hold the old glows, so the scene's generation moves.
                    unsafe { LAST_FRAME.1 = 0 };
                    LAST_FRAME_CLEARED.store(57, Ordering::Relaxed);
                    client_owned = true;
                    unsafe { CLIENT_DREW = true };
                    unsafe { SCENE_GEN = SCENE_GEN.wrapping_add(1); GEN_OP = 4 };
                    let count = m[1] as usize;
                    for k in 0..count {
                        let at = 2 + k * 4;
                        // WHY the tests: the message is the map's; a short one or an index past the scene would read or write past what is there.
                        if at + 4 > m.len() || m[at] as usize >= unsafe { SCENE_N } {
                            out[0] = 1;
                            break;
                        }
                        let c = unsafe { &mut *(&raw mut SCENE[m[at] as usize]) };
                        // An unknown state byte (a newer map) draws as none (`ferros_glow::Glow::from_u8`).
                        c.glow = m[at + 1];
                        c.count = u16::from_le_bytes([m[at + 2], m[at + 3]]);
                    }
                }
                // 87 `loading [count u8] then per circle [scene index u8][blue u16][green u16][red u16]`: each circle's loading pie (ferros_glow::pie, docs/KISTS.md "The loading pie"), its stages' shares in Q15 (whole 1 << 15); all three whole ends it (the circle's own icon again). Where a channel's sweep has not passed, the circle shows its not-loaded look (ferros_glow::look, owner 2026-12-12: the icon with no colour, half and half with a grey two stops under white), so all three 0 is that look with no pie: a kist known but not on this device, nothing arriving. The bytes are as they were; only what lies under the unswept part changed (black until then).
                // A fresh scene (op 13) starts every circle not loading.
                // The system's alone (the map), so in `names_surface`: a kist's would paint over another kist's circle.
                // → [0], or [1] refused: not the system's, a record short, past the scene or a share past whole (queued, so its caller is answered 0 before it runs).
                Some(87) if m.len() >= 2 => {
                    if !system(unsafe { HOLDS }) {
                        out[0] = 1;
                    } else {
                        unsafe { LAST_FRAME.1 = 0 };
                        LAST_FRAME_CLEARED.store(87, Ordering::Relaxed);
                        client_owned = true;
                        unsafe { CLIENT_DREW = true };
                        unsafe { SCENE_GEN = SCENE_GEN.wrapping_add(1); GEN_OP = 5 };
                        for k in 0..m[1] as usize {
                            let at = 2 + k * 7;
                            // WHY the tests: the message is the map's; a short one or an index past the scene would read or write past what is there, and a share past whole is outside the sweep's proven range (`Shares::read`).
                            let shares = if at + 7 <= m.len() && (m[at] as usize) < unsafe { SCENE_N } { ferros_glow::pie::Shares::read(m[at + 1..at + 7].try_into().expect("seven bytes, by the test")) } else { None };
                            let Some(shares) = shares else {
                                out[0] = 1;
                                break;
                            };
                            unsafe { (*(&raw mut SCENE[m[at] as usize])).pie = shares };
                        }
                    }
                }
                Some(14) if m.len() >= 13 => {
                    client_owned = true;
                    unsafe { CLIENT_DREW = true };
                    let clip_k = unsafe { CLIP_PHASE };
                    if clip_k.is_none() {
                        attest_mark(grants, 8, b"the map's first camera frame");
                        last_interaction = now();
                    }
                    let saved_dmg = unsafe { (PREV_DMG, CUR_DMG) };
                    // Inside an op 45 (COMPOSITOR.md "The flight, prerendered"): 1 makes the page image (the region path, no publish), 2 the plane image (the scene into the flight's surface), 3 nothing (both current).
                    let pre = unsafe { FLIGHT_PRE };
                    if pre == 3 {
                        unsafe { REGION_REQ = None };
                        return len;
                    }
                    // Any other frame while a flight was up ends it: every phase owes the whole screen.
                    let mut flight_ended = false;
                    if pre == 0 && clip_k.is_none() && fly_alpha.is_none() && unsafe { (*(&raw const FLIGHT)).is_some() } {
                        flight_end(width, height, &mut log);
                        flight_ended = true;
                    }
                    // The plane image is drawn into the flight's surface, from clear, not into the canvas (which holds the page image's clean window).
                    let pixels: &mut [Px] = match unsafe { *(&raw const FLIGHT) } {
                        Some(_) if pre == 2 => {
                            let s = plane_image(width, height);
                            s.fill(0);
                            s
                        }
                        _ => &mut *pixels,
                    };
                    // The camera, in integers: the centre in world units ×256, the zoom 16.16, the turn (cos, sin) Q14.
                    let cx = i32::from_le_bytes([m[1], m[2], m[3], m[4]]) as i64;
                    let cy = i32::from_le_bytes([m[5], m[6], m[7], m[8]]) as i64;
                    let z = u32::from_le_bytes([m[9], m[10], m[11], m[12]]) as i64;
                    let (rc, rs) = if m.len() >= 18 { (i16::from_le_bytes([m[14], m[15]]) as i64, i16::from_le_bytes([m[16], m[17]]) as i64) } else { (16384, 0) };
                    // The scene circle the deck holds focused, G#FF none.
                    // WHY the `get`: the byte is optional in a client's message (a flight's own camera and a map from before it carry 18 bytes), and absent is none.
                    let focus = m.get(18).copied().unwrap_or(0xFF);
                    // Pans from the last frame (COMPOSITOR.md): a plain plane frame (a `begin`, nothing drawn over the scene, no region, no flight, no widget on the map) with the moving flag (bit 1), at the zoom, turn, theme and scene the canvas was last drawn whole at, is that frame shifted by whole pixels; only the strips the shift uncovers are drawn. Shifted, the scene is drawn at the anchor's camera moved by the whole shift, so every circle's whole-pixel centre is where a whole frame at that camera would put it.
                    let t_pan = now();
                    let mut cam_key = [0u8; 18];
                    cam_key[..m.len().min(18)].copy_from_slice(&m[..m.len().min(18)]);
                    cam_key[13] = 0;
                    let theme_now = ferros_sys::theme::index() as u8;
                    // The canvas a ring the GPU reads at an offset (`CANVAS_OFF`, GPU-COMPOSE.md 6.15): a pan moves the offset and draws only its strips, pucks and all (their boxes between frames go thru the ring too); else a pan shifts the canvas's pixels and is taken only with no puck on the plane (a puck's square changes under the shift).
                    let ring_pan = unsafe { DECK_BLOCK != 0 } && gpu::serving();
                    // Not while the GPU composes the circles (sized.rs): a shifted frame moves every circle by whole pixels, the canvas's, and the circles are placed finer than that now and none of them is in the canvas; such a frame is drawn whole, its scene some hundreds of microseconds.
                    let plain = !sized::glows_on() && clip_k.is_none() && pre == 0 && unsafe { CLEAR_PENDING && { CUR_DMG }.is_empty() && (*(&raw const REGION_REQ)).is_none() && !REGION_ON } && m.get(13).copied().unwrap_or(0) & 1 == 1 && (ring_pan || unsafe { (&*(&raw const SCENE))[..SCENE_N].iter().all(|c| !puck::is_puck(c.icon)) });
                    let moving = m.get(13).copied().unwrap_or(0) & 2 != 0;
                    // Measuring (2026-12-05): why a moving frame is not a pan, said with the moving frames' line.
                    if moving && clip_k.is_none() && pre == 0 {
                        let why = unsafe {
                            if !CLEAR_PENDING { 1 } else if !{ CUR_DMG }.is_empty() { 2 } else if (*(&raw const REGION_REQ)).is_some() || REGION_ON { 3 } else if m.get(13).copied().unwrap_or(0) & 1 == 0 { 4 } else if !plain { 0 } else {
                                match *(&raw const PAN) {
                                    None => 5,
                                    Some((a, at, ag, _)) => if at != theme_now || ag != SCENE_GEN { 6 } else if a[9..13] != cam_key[9..13] || a[14..18] != cam_key[14..18] { 7 } else { 8 },
                                }
                            }
                        };
                        unsafe {
                            PAN_WHY[why] += 1;
                            if why == 6 {
                                GEN_BY[if (*(&raw const PAN)).is_some_and(|p| p.1 != theme_now) { 0 } else { GEN_OP }] += 1;
                            }
                        }
                    }
                    let shift = match unsafe { *(&raw const PAN) } {
                        Some((a, at, ag, prev)) if plain && moving && at == theme_now && ag == unsafe { SCENE_GEN } && a[9..13] == cam_key[9..13] && a[14..18] == cam_key[14..18] => {
                            let (ax, ay) = (i32::from_le_bytes([a[1], a[2], a[3], a[4]]) as i64, i32::from_le_bytes([a[5], a[6], a[7], a[8]]) as i64);
                            // The screen moves by −R·(camera − anchor)·z: world ×256 at 16.16 pixels a unit with the turn in Q14, 2³⁸ in all.
                            let (ddx, ddy) = ((cx - ax) as f64, (cy - ay) as f64);
                            let q38 = (1u64 << 38) as f64;
                            let (fx, fy) = (-(rc as f64 * ddx - rs as f64 * ddy) * z as f64 / q38, -(rs as f64 * ddx + rc as f64 * ddy) * z as f64 / q38);
                            let d = (libm::round(fx) as i64, libm::round(fy) as i64);
                            // WHY the bound: a shift of half the screen or more uncovers more than it keeps; the frame is drawn whole. On the ring only this frame's move counts (the offset wraps, so the shift from the anchor may grow without end).
                            let step = if ring_pan { (d.0 - prev.0, d.1 - prev.1) } else { d };
                            if step.0.abs() < (width as i64) / 2 && step.1.abs() < (height as i64) / 2 { Some((a, ax, ay, d, prev)) } else { None }
                        }
                        _ => None,
                    };
                    // The strips the shift uncovers, as clips (rows, then columns).
                    let mut strips = [draw::Rect::EMPTY; 2];
                    let mut nstrips = 1usize;
                    if let Some((a, _, _, d, prev)) = shift {
                        let (dx, dy) = (d.0 - prev.0, d.1 - prev.1);
                        if ring_pan {
                            // The ring's offset moves the other way: screen (x, y) now shows what (x − dx, y − dy) showed.
                            unsafe {
                                let (ox, oy) = CANVAS_OFF;
                                CANVAS_OFF = ((ox - dx as i32).rem_euclid(width as i32), (oy - dy as i32).rem_euclid(height as i32));
                            }
                        } else {
                            canvas_shift(pixels, width, height, dx, dy);
                        }
                        let (w, h) = (width as i32, height as i32);
                        let (dx, dy) = (dx as i32, dy as i32);
                        let rows = if dy > 0 { draw::Rect { x0: 0, y0: 0, x1: w, y1: dy } } else { draw::Rect { x0: 0, y0: h + dy, x1: w, y1: h } };
                        // The columns only on the rows the row strip leaves: drawn twice, a corner would take its edges and glows under themselves twice.
                        let (ry0, ry1) = if dy > 0 { (dy, h) } else { (0, h + dy) };
                        let cols = if dx > 0 { draw::Rect { x0: 0, y0: ry0, x1: dx, y1: ry1 } } else { draw::Rect { x0: w + dx, y0: ry0, x1: w, y1: ry1 } };
                        nstrips = 0;
                        for r in [rows, cols] {
                            if !r.is_empty() {
                                strips[nstrips] = r;
                                nstrips += 1;
                            }
                        }
                        unsafe {
                            CLEAR_PENDING = false;
                            PAN = Some((a, theme_now, SCENE_GEN, d));
                        }
                    } else {
                        unsafe {
                            // Not a pan: a box between frames draws on the ring (below); a whole frame on the screen's own coordinates, the ring's pixels cleared (it draws everything again).
                            if clip_k.is_none() {
                                canvas_home(pixels, width, height, false);
                            }
                            if CLEAR_PENDING {
                                draw::clear(pixels, width, PREV_DMG.clip(width, height));
                                CLEAR_PENDING = false;
                            }
                            // Drawn whole: the anchor of the pans to come, if it is a plain plane frame.
                            PAN = if plain { Some((cam_key, theme_now, SCENE_GEN, (0, 0))) } else { None };
                        }
                    }
                    // On the ring (`CANVAS_OFF`): a pan's strips and a box between frames are drawn on the scratch (`plane_image`) at the screen's own coordinates and copied into the ring after the scene (`ring_put`); the canvas itself is never drawn on at an offset.
                    let canvas_at = pixels.as_mut_ptr() as usize;
                    let ringed = (ring_pan && shift.is_some()) || (clip_k.is_some() && unsafe { CANVAS_OFF } != (0, 0));
                    let pixels: &mut [Px] = if ringed {
                        unsafe {
                            if let Some(f) = (*(&raw mut FLIGHT)).as_mut() {
                                f.plane = None;
                            }
                        }
                        let sc = plane_image(width, height);
                        if shift.is_some() {
                            for &r in &strips[..nstrips] {
                                draw::clear(sc, width, r.clip(width, height));
                            }
                        }
                        sc
                    } else {
                        pixels
                    };
                    // Shifted: the scene at the anchor's camera, every centre moved by the whole shift (Q8).
                    let (cx, cy, (ox, oy)) = match shift {
                        Some((_, ax, ay, d, _)) => (ax, ay, (d.0 << 8, d.1 << 8)),
                        None => (cx, cy, (0, 0)),
                    };
                    // Flag bit 0: keep what the frame already holds (a `begin` and the client's overlay, sent first in the same batch), so the scene goes under it; without it the frame starts from the last frame's rectangle cleared.
                    // The frame's ops in front of the deck brought into the overlay's layer (`over_frame`); a frame that keeps nothing (flag bit 0 clear) keeps none of them. Not a box between frames (the layer stands), nor a flight's image.
                    let over_dmg = if clip_k.is_none() && pre == 0 {
                        if m.get(13).copied().unwrap_or(0) & 1 == 0 {
                            unsafe {
                                OVER_NEW.k = 0;
                                OVER_NEW.n = 0;
                                OVER_PICK = 0;
                            }
                        }
                        over_frame(width, height)
                    } else {
                        draw::Rect::EMPTY
                    };
                    if m.get(13).copied().unwrap_or(0) & 1 == 0 && pre != 2 {
                        let t_c = now();
                        unsafe {
                            draw::clear(pixels, width, if clip_k.is_some() { draw::CLIP.clip(width, height) } else { PREV_DMG.clip(width, height) });
                            CUR_DMG = draw::Rect::EMPTY;
                            CLEAR_US = crate::us_since(t_c);
                        }
                    }
                    // The open circle as an app's region (a region op before this one, COMPOSITOR.md): the front layer brought up to this frame, and the clean window made if it is not current; while it is, no scene is drawn and only what the front changed is published. A full frame without a region op ends the region.
                    let region = if clip_k.is_none() { unsafe { core::mem::take(&mut *(&raw mut REGION_REQ)) } } else { None };
                    let (mut skip_scene, mut remade, mut front_dmg, mut front_us, t_frame) = (false, false, draw::Rect::EMPTY, 0u64, now());
                    let ground = |q: &[u8; 10]| {
                        let i16q = |i: usize| i16::from_le_bytes([q[i], q[i + 1]]) as i64;
                        ((i16q(0) << 8) + 128, (i16q(2) << 8) + 128, (u16::from_le_bytes([q[4], q[5]]) as i64) << 8, u32::from_le_bytes([q[6], q[7], q[8], q[9]]) & 0x00FF_FFFF)
                    };
                    match (region, front_layer(width, height)) {
                        (Some(q), Some(front)) => unsafe {
                            if !REGION_ON {
                                REGION_ON = true;
                                // The page's layer starts empty. The arena stays the circles' (the page's text has a layer of its own, `PAGE_BUF`): no sprite and no circle's buffer is dropped for a page.
                                front.fill(0);
                                FRONT_OLD.k = 0;
                                FRONT_OLD.n = 0;
                                CLEAN_KEY = None;
                            }
                            let mut cam = [0u8; 18];
                            // WHY the bound: a camera op is 13 to 18 bytes (its turn optional); the key holds 18.
                            let n = m.len().min(18);
                            cam[..n].copy_from_slice(&m[..n]);
                            let key = (q, cam, ferros_sys::theme::index() as u8, SCENE_GEN);
                            if CLEAN_KEY == Some(key) {
                                skip_scene = true;
                            } else {
                                // The clean window: the canvas cleared and the circle's ground, once.
                                draw::clear(pixels, width, PREV_DMG.clip(width, height));
                                let (gx, gy, gr, gc) = ground(&q);
                                CUR_DMG = draw::disc(pixels, width, height, gx, gy, gr, gc);
                                CLEAN_KEY = Some(key);
                                remade = true;
                            }
                            let t_front = now();
                            // The scroll band's rows: a ring the GPU reads at the scroll when it composes the deck (`ring_frame`), else into the front at the scroll as before (`ring_into_front`). A change between the two: the ring's lists start over, and the front's diff clears what the front held of the page.
                            let ring = RING_BUF != 0 && gpu::serving();
                            if !ring {
                                ring_into_front(width);
                                if { PAGE_RING }.is_some() {
                                    front_dmg = ring_frame_off(width);
                                }
                            }
                            front_dmg = front_dmg.union(front_frame(front, width, height));
                            if ring {
                                front_dmg = front_dmg.union(ring_frame(width, height));
                            }
                            front_us = crate::us_since(t_front);
                        },
                        (Some(q), None) => {
                            // No room for a front layer: the page went into the canvas (op 18 cleared it first), the ground under it now, the scene under both as ever.
                            let (gx, gy, gr, gc) = ground(&q);
                            let r = draw::disc(pixels, width, height, gx, gy, gr, gc);
                            unsafe { CUR_DMG = CUR_DMG.union(r) };
                            orbs_plain();
                        }
                        (None, _) => {
                            // Not a flight's frame (`FLY`): the page stays up under it, its text layer and its ground kept for the landing.
                            if clip_k.is_none() && pre == 0 && fly_alpha.is_none() && unsafe { REGION_ON } {
                                region_off(width, height);
                                log.s(b"display: region: ended\n");
                                log.flush();
                            }
                            // A frame of its own on the glass (no box drawn again between frames, which sends no page; no page made ahead of a flight or flown, whose ops are drawn at another camera): its canvas page's orbs, none when it drew none.
                            if clip_k.is_none() && pre == 0 && fly_alpha.is_none() {
                                orbs_plain();
                            }
                        }
                    }
                    // The clean window is the open circle's ground alone (owner, 2026-11-07: "can we not draw any other circles other than the nav and console?"): no circle of the map, not the open one's own mark, no glow; the bars are their own layer.
                    let scene_n = if skip_scene || remade { 0 } else { unsafe { SCENE_N } };
                    let mut t_phase = now();
                    unsafe { SCENE_US = [0; 3]; PUB_TICKS = [0; 3]; PUB_BLOCKS = [0; 3]; SCENE_PART = [0; 4] };
                    let (wq, hq) = ((width as i64) << 7, (height as i64) << 7);
                    arena_turn();
                    // The hit map's circles (hit.rs): every circle this frame shows, where it shows it, front first, by the same transform the loop below draws with (a shifted frame's circles all at the anchor's camera moved by the shift, as its canvas holds them); and the open circle's ground in front of them while a region is up. A redraw between frames (a clip) moves nothing.
                    // What each puck's circle shows of itself this frame (puck.rs `scene_end`: a held WATCH answered when it changes), gathered in the same pass.
                    // Not for the image a flight between two scenes lands on: nothing on the glass stands where it draws until the flight lands, so the pucks keep their sizes and the hits keep the canvas's circles until the landing frame tells them.
                    let landing_image = pre == 2 && unsafe { (*(&raw const FLIGHT)).is_some_and(|f| f.land.is_some()) };
                    // Nor for a page made ahead of a flight to it (`pre` 1): nothing of it is on the glass yet, which still shows the deck, so the pucks are not told they are hidden and the circles' entries stay as the deck's last scene left them.
                    if clip_k.is_none() && !landing_image && pre != 1 {
                        puck::scene_start();
                        // Not for a flight's image (`pre` 2), which is drawn whole on the CPU at another camera: the deck's circles stay as its last scene left them.
                        // The pucks' circles the GPU composes this frame (docs/PUCK-LAYERS.md): while it serves the deck, not for a flight's image (a surface of the CPU's own).
                        let arrows_on = pre != 2 && gpu::arrows();
                        // A page open at rest shows no circle of the deck; a flight's frame (`FLY`) shows them all, from their buffers.
                        let page_rest = unsafe { REGION_ON } && fly_alpha.is_none();
                        if pre != 2 {
                            sized::scene_start(arrows_on && !page_rest);
                        }
                        // A flight's frame: the page's circle in front of the deck's at the flight's fade, the deck's by what it leaves (sized.rs `front`).
                        let fly_disc = match (fly_alpha, unsafe { *(&raw const FLY) }) {
                            (Some(a), Some(f)) => {
                                let mut cam = [0u8; 18];
                                // WHY the bound: a camera op is 13 to 18 bytes (its turn optional); a flight's frame is always 18.
                                let n = m.len().min(18);
                                cam[..n].copy_from_slice(&m[..n]);
                                let page = fly_entry(&f, &cam, a, width, height);
                                sized::front(page.map(|p| p.0), (1 << 15) - fly_whole(a));
                                page.map(|p| p.1)
                            }
                            _ => None,
                        };
                        // The glows are the GPU's with the circles (sized.rs `glow`; owner, 2026-12-13: "glows need worked out on a GPU kernel"): each circle's told here, in the scene's order, and the loop below draws none.
                        let glows_gpu = pre != 2 && sized::glows_on();
                        // A circle's centre on the glass: where the camera puts it, to a 256th of a pixel, while the GPU composes the circles (every one sampled; owner, 2026-12-13: "do implement the subpixel"); else on a whole pixel's centre, so a cached sprite and a fresh drawing line up.
                        let place = |v: i64| if glows_gpu { v } else { v & !255 | 128 };
                        let th_glow = ferros_sys::theme::current();
                        let discs = hit::discs();
                        let mut n = 0;
                        let plane = draw::opaque(ferros_sys::theme::current().plane & 0x00FF_FFFF);
                        for i in 0..scene_n {
                            let cir = unsafe { SCENE[i] };
                            let (dx, dy) = (((cir.x as i64) << 8 | cir.fx as i64) - cx, ((cir.y as i64) << 8 | cir.fy as i64) - cy);
                            let sx = place((((rc * dx - rs * dy) >> 14) * z >> 16) + wq) + ox;
                            let sy = place((((rs * dx + rc * dy) >> 14) * z >> 16) + hq) + oy;
                            let sr = ((cir.r as i64) << 8 | cir.fr as i64) * z >> 16;
                            // Drawn only as the loop draws it: at least a pixel across and on the screen.
                            if sr < 256 || sx + sr < 0 || sx - sr > (width as i64) << 8 || sy + sr < 0 || sy - sr > (height as i64) << 8 {
                                // A circle just off the screen still lights its edge: its glow about the circle as the camera places it.
                                if glows_gpu && sr >= 256 {
                                    if let Some((colour, peak, frac, dark)) = circle_glow(&cir, &th_glow) {
                                        sized::glow(width, height, sx, sy, sr, colour, peak, frac, GLOW_OCT_LOG2, dark);
                                    }
                                }
                                continue;
                            }
                            if puck::is_puck(cir.icon) {
                                // Its face's turn: the camera's and the circle's own, as a kist's icon turns (owner, 2026-11-18: "use it for the screen orientation instead so it rotates with the kists and then we don't have to update with the gravity and then re-render everything every movement and it'll be crisp"; until then gravity's).
                                let (cc, cs) = (cir.c as i64, cir.s as i64);
                                let (fc, fs) = ((rc * cc - rs * cs) >> 14, (rs * cc + rc * cs) >> 14);
                                puck::seen((cir.icon - puck::PUCK0) as usize, i, sx, sy, sr, fc, fs, width, focus != 0xFF && i == focus as usize);
                                if pre != 2 {
                                    let loading = cir.pie != ferros_glow::pie::Shares::DONE;
                                    puck::arrow((cir.icon - puck::PUCK0) as usize, arrows_on, loading, width, height, sx, sy, sr, fc, fs, plane, shift.is_some());
                                }
                            }
                            // Every circle that is not a puck's square on the GPU: left to the GPU from a buffer at its own size (sized.rs; owner, 2026-12-13), drawn here when one is owed, by what the circle shows: its pie while it loads, the ferros mark on black, its icon (a puck's own until its square is ready), or the slate. Drawn two pixels past the circle's edge, so the edge the GPU makes lands on whole art.
                            if pre != 2 && !(puck::is_puck(cir.icon) && puck::is_arrow((cir.icon - puck::PUCK0) as usize)) {
                                let (cc, cs) = (cir.c as i64, cir.s as i64);
                                let (tc, ts) = ((rc * cc - rs * cs) >> 14, (rs * cc + rc * cs) >> 14);
                                let th = ferros_sys::theme::current();
                                let lit = cir.lit != 0;
                                let fill = if lit { th.lit & 0x00FF_FFFF } else { SLATE };
                                let art = if puck::is_puck(cir.icon) { puck::icon((cir.icon - puck::PUCK0) as usize) } else { cir.icon };
                                let mp = icon_mips(art);
                                let loading = cir.pie != ferros_glow::pie::Shares::DONE;
                                let key = [ferros_sys::theme::index() as i64, lit as i64 | (cir.pie.key() as i64) << 1, cir.icon as i64 | (art as i64) << 8];
                                // What its buffer shows, for whoever draws it (sized.rs `paint`): here when the circle has none, the circles' thread when it rests at another size.
                                let what = match mp {
                                    _ if loading => sized::What::Pie(mp, cir.pie),
                                    _ if cir.icon == ICON_FERROS => sized::What::Logo,
                                    Some(mp) => sized::What::Icon(mp),
                                    None => sized::What::Disc(fill),
                                };
                                sized::place(i, arrows_on && !page_rest, moving, width, height, sx, sy, sr, tc, ts, key, what, icon_slot(art));
                            }
                            // Its glow about the square the GPU composes it from (sized.rs `circle`, puck.rs `arrow_circle`), so it meets the ring the GPU makes.
                            if glows_gpu {
                                if let Some((colour, peak, frac, dark)) = circle_glow(&cir, &th_glow) {
                                    let (gx, gy, gr) = if let Some(g) = sized::circle(i) { g } else if puck::is_puck(cir.icon) { puck::arrow_circle((cir.icon - puck::PUCK0) as usize).unwrap_or((sx, sy, sr)) } else { (sx, sy, sr) };
                                    sized::glow(width, height, gx, gy, gr, colour, peak, frac, GLOW_OCT_LOG2, dark);
                                }
                            }
                            discs[n] = (i as u16, sx, sy, sr);
                            n += 1;
                        }
                        if pre != 2 {
                            sized::scene_end(moving);
                        }
                        puck::scene_end(pre != 2, moving);
                        // The open circle's ground in front of the deck's circles: the region's, or in a flight the page's circle where this frame shows it.
                        let disc = region.map(|q| { let (gx, gy, gr, _) = ground(&q); (gx, gy, gr) }).or(fly_disc);
                        hit::scene(n, disc, moving);
                    }
                    // Shifted (a pan from the last frame), once for each strip the shift uncovered, clipped to it; else once, whole.
                    for si in 0..nstrips {
                        if shift.is_some() {
                            unsafe { draw::CLIP = strips[si] };
                        }
                        // A circle's centre on the glass, as the scene's first loop places it (`place` there).
                        let free = pre != 2 && sized::glows_on();
                        let place = |v: i64| if free { v } else { v & !255 | 128 };
                        // The glows, collected as the circles go and drawn after all of them, so they land behind every circle (front to back: what is drawn later goes under). Each: centre, radius (Q8), colour, peak.
                        let mut glows = [Item::Disc(0, 0, 0, 0, false); 256];
                        let mut nglow = 0usize;
                        // A whole scene whose circles and glows the GPU composes owes only the ones that changed (`DECK_SEEN`): each one's reach and stamp here as the loop goes, set against the last scene's after it. `glow_kept[n]`: glow n is told there and its box is not owed by the glows' loop.
                        let track = free && clip_k.is_none() && shift.is_none() && pre == 0;
                        // A flight's frame draws nothing into the canvas, which holds the page's ground for the landing (`FLY`): every circle is the GPU's, from its buffer, and one with none (no room in the arena at any side) is not shown until the flight lands.
                        let draw_n = if fly_alpha.is_some() { 0 } else { scene_n };
                        // SAFETY: the render thread's alone, as every static of the scene's.
                        let seen = unsafe { &mut *(&raw mut DECK_NOW) };
                        if track {
                            seen.fill((draw::Rect::EMPTY, DECK_NONE));
                        }
                        let mut glow_kept = [false; 256];
                        // The theme (ferros_sys::theme, device preference 5): every colour the scene chooses.
                        let th = ferros_sys::theme::current();
                        // Measuring (2026-11-20): each circle's time in this loop by what it was (`SCENE_PART`), the last one's added as the next starts.
                        let (mut t_part, mut part) = (now(), 3usize);
                        for i in 0..draw_n {
                            unsafe { SCENE_PART[part] += crate::us_since(t_part) };
                            (t_part, part) = (now(), 3);
                            let cir = unsafe { SCENE[i] };
                            // World to screen, Q8 pixels: offset, turn, zoom, centre.
                            // Floored by the shift on both sides of the centre (until 2026-12-14 a divide, which cuts toward nought: a cell twice as wide at the centre's row and column).
                            let (dx, dy) = (((cir.x as i64) << 8 | cir.fx as i64) - cx, ((cir.y as i64) << 8 | cir.fy as i64) - cy);
                            let sx = place((((rc * dx - rs * dy) >> 14) * z >> 16) + wq) + ox;
                            let sy = place((((rs * dx + rc * dy) >> 14) * z >> 16) + hq) + oy;
                            let sr = ((cir.r as i64) << 8 | cir.fr as i64) * z >> 16;
                            // Its glow (`circle_glow`): its state's (op 57), else the theme's by its ring.
                            let state = circle_glow(&cir, &th);
                            // Between frames, only what reaches the clip (the circle and its glow, 1/12 of the radius out, a for-you glow's farther) is drawn.
                            if clip_k.is_some() || shift.is_some() {
                                let reach = sr + sr / state.map_or(GLOW_FRACTION, |s| s.2) + 512;
                                let c = unsafe { draw::CLIP };
                                if (sx + reach) >> 8 < c.x0 as i64 || (sx - reach) >> 8 >= c.x1 as i64 || (sy + reach) >> 8 < c.y0 as i64 || (sy - reach) >> 8 >= c.y1 as i64 {
                                    continue;
                                }
                            }
                            // A puck's circle the GPU composes: its glow about the circle's square (puck.rs `arrow_circle`), so it meets the ring the GPU makes, half a pixel off the centre for an even side.
                            // As is any circle the GPU composes from its own buffer (sized.rs `circle`).
                            let (gx, gy, gr) = if pre == 2 { (sx, sy, sr) } else if let Some(g) = sized::circle(i) { g } else if puck::is_puck(cir.icon) { puck::arrow_circle((cir.icon - puck::PUCK0) as usize).unwrap_or((sx, sy, sr)) } else { (sx, sy, sr) };
                            // Its glow, before the visibility cut: a circle just off the screen still lights its edge.
                            if sr >= 256 && nglow < glows.len() {
                                if let Some((colour, peak, frac, dark)) = state {
                                    glows[nglow] = Item::Glow(gx, gy, gr, colour, peak, frac, dark);
                                    if track {
                                        // Its reach, as the glows' loop below owes it.
                                        let reach = gr + gr / frac + 256;
                                        seen[i] = (draw::Rect { x0: ((gx - reach) >> 8) as i32 - 1, y0: ((gy - reach) >> 8) as i32 - 1, x1: ((gx + reach) >> 8) as i32 + 2, y1: ((gy + reach) >> 8) as i32 + 2 }.clip(width, height), DeckStamp { kind: 0, serial: 0, glow: Some((gx, gy, gr, colour, peak, frac, dark)) });
                                        glow_kept[nglow] = true;
                                    }
                                    nglow += 1;
                                }
                            }
                            if sr < 256 || sx + sr < 0 || sx - sr > (width as i64) << 8 || sy + sr < 0 || sy - sr > (height as i64) << 8 {
                                continue;
                            }
                            // Importance is the ring's weight, in screen pixels so it stays legible at every zoom: thin 4 % (at least a pixel), heavy 12 % (at least two).
                            // No stroke: the circle's image reaches its radius, so circles touch; importance is the glow, drawn after every circle (below).
                            // No stroke any more; the slot in the sprite's key holds the theme, which colours a plain circle's fill.
                            let stroke = ferros_sys::theme::index() as i64;
                            let lit = cir.lit != 0;
                            let ri = sr;
                            // Loading (op 87): the pie, below, in place of a puck's square or the plain icon.
                            let loading = cir.pie != ferros_glow::pie::Shares::DONE;
                            // A puck (puck.rs, docs/PUCKS.md): the square its kist drew, trimmed to its circle and placed, turned and scaled from the turn and size it was drawn at to the face's now, the theme's plane under it; cached as an icon is while its key (the square, the size, the turn) stays, drawn straight onto the canvas while the circle moves.
                            // A puck's circle the GPU composes from its square (docs/PUCK-LAYERS.md): nothing of it on the canvas, not its plane either; its box owed.
                            if puck::is_puck(cir.icon) && !loading && pre != 2 && puck::is_arrow((cir.icon - puck::PUCK0) as usize) {
                                if track {
                                    seen[i] = (seen[i].0.union(puck::box_of(sx, sy, sr, width, height)), DeckStamp { kind: 2, serial: puck::serial((cir.icon - puck::PUCK0) as usize), glow: seen[i].1.glow });
                                } else {
                                    unsafe { CUR_DMG = CUR_DMG.union(puck::box_of(sx, sy, sr, width, height)) };
                                }
                                continue;
                            }
                            // Any other circle the GPU composes from the buffer at its size (sized.rs): nothing of it on the canvas either; its box owed.
                            if pre != 2 && sized::is_arrow(i) {
                                if track {
                                    seen[i] = (seen[i].0.union(puck::box_of(sx, sy, sr, width, height)), DeckStamp { kind: 1, serial: sized::serial(i), glow: seen[i].1.glow });
                                } else {
                                    unsafe { CUR_DMG = CUR_DMG.union(puck::box_of(sx, sy, sr, width, height)) };
                                }
                                continue;
                            }
                            // A puck's circle the GPU does not compose (its square not readable there yet, a fill with no kernel for it, the GPU's circles off, a flight's image): its own icon below, as a kist's, or the slate where it has none, until the GPU reads its square (owner, 2026-12-13: "A circle the GPU cannot read yet shows its icon until it works."). No square is drawn on the CPU: until that day `puck::draw_into` sampled it into the canvas here, a second way to draw the same circle.
                            // Front to back: the name, the icon, the fill, the ring's larger disc beneath them all.
                            // Zoom is semantic: a name appears only once the circle is big enough to read it (36 px of radius).
                            let t_i = now();
                            let (cc, cs) = (cir.c as i64, cir.s as i64);
                            // The face's turn, the camera's and the circle's own: the name's too (`circle_name`).
                            let (tc, ts) = ((rc * cc - rs * cs) >> 14, (rs * cc + rc * cs) >> 14);
                            // A circle with no art (a kist or a puck whose icon the display does not hold): slate grey (owner, 2026-12-11: "slate grey for the blanks").
                            let fill = if lit { th.lit & 0x00FF_FFFF } else { SLATE };
                            // Its art: a kist's icon, or a puck's own (the bind's) while its square is not ready or it loads.
                            let art = if puck::is_puck(cir.icon) { puck::icon((cir.icon - puck::PUCK0) as usize) } else { cir.icon };
                            let mp = icon_mips(art);
                            let d = (2 * ((sr >> 8) + 3)) as usize;
                            let mut r = draw::Rect::EMPTY;
                            // The loading pie's shares ride in the key beside `lit` (48 bits above it), so a sprite is drawn again whenever a stage moves.
                            let key = [sr, stroke, tc, ts, lit as i64 | (cir.pie.key() as i64) << 1, cir.icon as i64 | (art as i64) << 8];
                            let still = unsafe { LAST_KEY[i] == key };
                            unsafe { LAST_KEY[i] = key };
                            if d <= SPRITE_MAX && still && !unsafe { REGION_ON } && sprite_room(i, d) {
                                // Cached: drawn at the sprite's centre pixel, then blitted.
                                let (spr, ext) = sprite(i, key, d, |px, d| {
                                    let c = ((d as i64 / 2) << 8) | 128;
                                    // The fill only where there is no art: under an icon it showed as a dark rim along the edge.
                                    match mp {
                                        // Not ready: its icon (or the slate, for a circle with no art) in its not-loaded look, its three sweeps bringing the colour in.
                                        _ if loading => {
                                            draw::pie(px, d, d, c, c, ri, tc, ts, mp, cir.pie);
                                        }
                                        // The ferros mark in its own colours, on black (owner, 2026-11-07): the mark first, the black disc under it.
                                        _ if cir.icon == ICON_FERROS => {
                                            draw::logo(px, d, d, c, c, ri, tc, ts, true);
                                            draw::disc(px, d, d, c, c, ri, 0);
                                        }
                                        Some(mp) => {
                                            draw::icon(px, d, d, c, c, ri, tc, ts, mp);
                                        }
                                        None => {
                                            draw::disc(px, d, d, c, c, ri, fill);
                                        }
                                    }
    
                                });
                                unsafe { SCENE_US[0] += crate::us_since(t_i) };
                                let t_b = now();
                                scene_push(Item::Blit(spr.as_ptr() as usize, ext.as_ptr() as usize, d, (sx >> 8) - d as i64 / 2, (sy >> 8) - d as i64 / 2), pixels, width, height);
                                unsafe { SCENE_US[1] += crate::us_since(t_b) };
                            } else {
                                // Drawn straight: its body on the list.
                                if loading {
                                    scene_push(Item::Pie(sx, sy, ri, tc, ts, mp.map_or(0, |m| m as *const draw::Mips as usize), cir.pie.key()), pixels, width, height);
                                } else if cir.icon == ICON_FERROS {
                                    // While something moves, by rings and segments without antialiasing (`draw::logo_hard`); at rest antialiased.
                                    scene_push(Item::Logo(sx, sy, ri, tc, ts, moving), pixels, width, height);
                                    scene_push(Item::Disc(sx, sy, ri, 0, moving), pixels, width, height);
                                } else if let Some(mp) = mp {
                                    scene_push(Item::Icon(sx, sy, ri, tc, ts, mp as *const draw::Mips as usize, lit), pixels, width, height);
                                }
                                let t_d = now();
                                unsafe { SCENE_US[0] += crate::us_since(t_i) };
                                if mp.is_none() && cir.icon != ICON_FERROS && !loading {
                                    scene_push(Item::Disc(sx, sy, ri, fill, moving), pixels, width, height);
                                }
                                r = draw::Rect::EMPTY;
                                unsafe { SCENE_US[1] += crate::us_since(t_d) };
                            }
                            let whole = draw::Rect { x0: ((sx - sr) >> 8) as i32 - 3, y0: ((sy - sr) >> 8) as i32 - 3, x1: ((sx + sr) >> 8) as i32 + 4, y1: ((sy + sr) >> 8) as i32 + 4 }.clip(width, height);
                            unsafe { CUR_DMG = CUR_DMG.union(whole).union(r) };
                        }
                        unsafe { SCENE_PART[part] += crate::us_since(t_part) };
                        let t_g = now();
                        // The glows the GPU composes (sized.rs `glow`) are not drawn into the canvas; their boxes are owed all the same.
                        let glows_gpu = pre != 2 && sized::glows_on();
                        for (n, &g) in glows[..nglow].iter().enumerate() {
                            if !glows_gpu {
                                scene_push(g, pixels, width, height);
                            }
                            // Told with its circle above: owed below only if it changed.
                            if glow_kept[n] {
                                continue;
                            }
                            // Its reach, as `draw::glow_log` gives it back.
                            let Item::Glow(gx, gy, gr, _, _, frac, _) = g else { continue };
                            let reach = gr + gr / frac + 256;
                            let gr_rect = draw::Rect { x0: ((gx - reach) >> 8) as i32 - 1, y0: ((gy - reach) >> 8) as i32 - 1, x1: ((gx + reach) >> 8) as i32 + 2, y1: ((gy + reach) >> 8) as i32 + 2 }.clip(width, height);
                            unsafe { CUR_DMG = CUR_DMG.union(gr_rect) };
                        }
                        unsafe {
                            if track {
                                // Each circle that is not what it was: where it was and where it is. With no list of the frame on the glass, every one is owed where it is; where each was, the last scene owed whole (`PREV_DMG`).
                                for i in 0..seen.len() {
                                    if !DECK_SEEN_OK {
                                        CUR_DMG = CUR_DMG.union(seen[i].0);
                                    } else if DECK_SEEN[i] != seen[i] {
                                        CUR_DMG = CUR_DMG.union(DECK_SEEN[i].0).union(seen[i].0);
                                    }
                                }
                                DECK_SEEN = *seen;
                                DECK_SEEN_OK = true;
                            } else if !free && clip_k.is_none() && pre == 0 && DECK_SEEN_OK {
                                // The GPU's circles went off: this scene drew every circle into the canvas and owed each where it is; where the GPU's were is owed too, and the list is of no frame.
                                for s in &*(&raw const DECK_SEEN) {
                                    CUR_DMG = CUR_DMG.union(s.0);
                                }
                                DECK_SEEN_OK = false;
                            }
                        }
                        // The list drawn by rows across the cores.
                        scene_split(pixels, width, height);
                        unsafe { SCENE_US[2] = crate::us_since(t_g) };
                    }
                    if shift.is_some() {
                        unsafe {
                            draw::CLIP = draw::Rect { x0: 0, y0: 0, x1: i32::MAX, y1: i32::MAX };
                            // Everything moved: the whole screen is this frame's, and the canvas may hold something anywhere.
                            CUR_DMG = draw::Rect::full(width, height);
                            let us = crate::us_since(t_pan);
                            PAN_US[0] += 1;
                            PAN_US[1] += us;
                            PAN_US[2] = PAN_US[2].max(us);
                            if PAN_US[0] == 64 {
                                log.s(if ring_pan { b"display: pans, 64 frames on the ring: the strips drawn and copied in " } else { b"display: pans, 64 frames shifted: the shift and its strips " });
                                log.dec(PAN_US[1] / 64);
                                log.s(b" us a frame, worst ");
                                log.dec(PAN_US[2]);
                                log.s(b" us\n");
                                log.flush();
                                PAN_US = [0; 4];
                            }
                        }
                    }
                    // The ring's strips (or the box) from the scratch into the canvas at its offset; from here on `pixels` is the canvas again (the publishes read it).
                    let pixels: &mut [Px] = if ringed {
                        // SAFETY: `canvas_at` is the canvas this op was handed (a full screen of the display's own, only this thread's); the scratch borrow above ends here.
                        let canvas = unsafe { core::slice::from_raw_parts_mut(canvas_at as *mut Px, width * height) };
                        if shift.is_some() {
                            for &r in &strips[..nstrips] {
                                ring_put(pixels, canvas, width, height, r);
                            }
                        } else {
                            ring_put(pixels, canvas, width, height, unsafe { draw::CLIP }.clip(width, height));
                        }
                        canvas
                    } else {
                        pixels
                    };
                    unsafe { PHASE_US[0] = crate::us_since(t_phase) };
                    t_phase = now();
                    unsafe { PHASE_US[1] = 0 };
                    // What changed on screen: what the last frame drew and what this one drew.
                    // A box redrawn between frames (a puck's, `CLIP_PHASE`): only its own rectangle changed, published into that phase.
                    if let Some(k) = clip_k {
                        unsafe {
                            let t_pub = now();
                            let c = draw::CLIP.clip(width, height);
                            publish10x4(pixels, width, height, &tabs, 1 << k, c, None);
                            BOX_LAST = [PHASE_US[0], SCENE_US[2], crate::us_since(t_pub), CLEAR_US, ((c.x1 - c.x0).max(0) * (c.y1 - c.y0).max(0)) as u64];
                            for q in 0..4 {
                                BOX_PARTS[q] += SCENE_PART[q];
                            }
                            (PREV_DMG, CUR_DMG) = saved_dmg;
                        }
                        ferros_sys::dma_barrier();
                        return len;
                    }
                    // A region: its clean window current, only what the front changed; just made, every phase owes the whole screen once (the background its blocks were known to hold is gone). The pucks under the region stay as the clean window caught them: nothing redraws them between frames while it is up.
                    let changed = if fly_alpha.is_some() {
                        // A flight's frame: the whole glass (the camera moved every circle and the page's), and the canvas's own record of what it holds left as it was, since nothing was drawn into it.
                        unsafe { (PREV_DMG, CUR_DMG) = saved_dmg };
                        draw::Rect::full(width, height)
                    } else if skip_scene {
                        front_dmg
                    } else if remade {
                        log.s(b"display: region: clean window made in ");
                        log.dec(crate::us_since(t_frame) / 1000);
                        log.s(b" ms\n");
                        log.flush();
                        unsafe {
                            PREV_DMG = CUR_DMG;
                            PHASE_DIRTY = [draw::Rect::full(width, height); PHASES];
                            clean_reset();
                        }
                        draw::Rect::full(width, height)
                    } else {
                        let c = unsafe { PREV_DMG.union(CUR_DMG).clip(width, height) };
                        unsafe { PREV_DMG = CUR_DMG };
                        c
                    };
                    // A flight's image made (op 45): nothing published; the plane image leaves the canvas's own record of what it holds as it was.
                    if pre != 0 {
                        unsafe {
                            if pre == 2 {
                                (PREV_DMG, CUR_DMG) = saved_dmg;
                            }
                            // The page image went into the canvas: it holds no plane frame now.
                            if pre == 1 {
                                CANVAS_CAM = None;
                            }
                        }
                        return len;
                    }
                    // What the canvas now holds (`CANVAS_CAM`): a whole plane frame at this camera, or with a region (the clean window, or a page drawn into it for want of a front layer) no plane frame; a box between frames leaves it as it was.
                    if clip_k.is_none() {
                        unsafe { CANVAS_CAM = if region.is_none() && !REGION_ON { Some(cam_key) } else { None } };
                    }
                    // And where the overlay's layer changed.
                    let changed = if flight_ended { draw::Rect::full(width, height) } else { changed.union(over_dmg) };
                    // The finished frame out. Temporal: into the next phase, armed without waiting for it to go out (only for the previous frame to have started); the layer flips to it at the next TE.
                    if ten && unsafe { TEMPORAL } {
                        pipe.settle(&mut armed, true);
                        unsafe { PHASE_US[3] = crate::us_since(t_phase) };
                        t_phase = now();
                        publish_next(pixels, width, height, &tabs, changed);
                        ferros_sys::dma_barrier();
                        unsafe { PHASE_US[2] = crate::us_since(t_phase) };
                        pipe.program_layer(win, layer_fb(fb), width as u32, height as u32);
                        armed = Some(pipe.arm(win));
                        frames += 1;
                        FRAMES.store(frames, Ordering::Relaxed);
                        unsafe {
                            for k in 0..4 {
                                SEC_US[k] += PHASE_US[k];
                            }
                            SEC_US[1] += SCENE_US[2];
                            SEC_US[4] += 1;
                            SEC_US[5] += SCENE_US[0];
                            SEC_US[6] += SCENE_US[1];
                            SEC_US[7] += CLEAR_US;
                        }
                        // Measuring frames drawn while something moves (the camera op's flag): every 64, the scene's draw (or the pan's shift and strips), the publish and the worst whole frame.
                        // The motion's account (`MOTION`): this frame one of its own, or the one that ends it.
                        if unsafe { !REPLAYING } {
                            unsafe {
                                if moving {
                                    if !MOTION.0 {
                                        MOTION = (true, t_pan, false, [0; 12]);
                                        // The deck's frames' parts from here (gpu.rs `frame_parts`): what stood before, this frame's own among it, is of no motion.
                                        let _ = gpu::frame_parts();
                                        let _ = gpu::trail();
                                    }
                                    let whole = crate::us_since(t_pan);
                                    MOTION.3[0] += 1;
                                    MOTION.3[1] += whole;
                                    MOTION.3[2] += PHASE_US[2];
                                    // WHY the test: the longest of the motion's frames is a maximum by its meaning; nothing is held to a range.
                                    if whole > MOTION.3[3] {
                                        MOTION.3[3] = whole;
                                    }
                                } else if MOTION.0 {
                                    MOTION.2 = true;
                                }
                            }
                        }
                        if moving {
                            unsafe {
                                let whole = crate::us_since(t_pan);
                                if MOVE_US[0] == 0 {
                                    MOVE_T0 = t_pan;
                                }
                                MOVE_US[0] += 1;
                                if shift.is_none() {
                                    MOVE_WHOLE[0] += 1;
                                    MOVE_WHOLE[1] += PHASE_US[0];
                                    MOVE_WHOLE[2] += PHASE_US[2];
                                }
                                MOVE_US[1] += PHASE_US[0];
                                MOVE_US[2] += PHASE_US[2];
                                MOVE_US[3] = MOVE_US[3].max(whole);
                                if MOVE_US[0] == 64 {
                                    log.s(b"display: moving, 64 frames: scene ");
                                    log.dec(MOVE_US[1] / 64);
                                    log.s(b" us, publish ");
                                    log.dec(MOVE_US[2] / 64);
                                    log.s(b" us a frame; worst whole frame ");
                                    log.dec(MOVE_US[3]);
                                    log.s(b" us; not pans by why ");
                                    for k in 0..9 {
                                        log.dec(PAN_WHY[k] as u64);
                                        log.s(b" ");
                                    }
                                    PAN_WHY = [0; 9];
                                    log.s(b"; the scene moved by (theme, 12, 13, icon, states, pies, a circle) ");
                                    for k in 0..7 {
                                        log.dec(GEN_BY[k] as u64);
                                        log.s(b" ");
                                    }
                                    GEN_BY = [0; 7];
                                    log.s(b"; drawn whole ");
                                    log.dec(MOVE_WHOLE[0]);
                                    // WHY the test: an average over no whole frames has no value to say (and would divide by zero).
                                    if MOVE_WHOLE[0] > 0 {
                                        log.s(b", each scene ");
                                        log.dec(MOVE_WHOLE[1] / MOVE_WHOLE[0]);
                                        log.s(b" us, publish ");
                                        log.dec(MOVE_WHOLE[2] / MOVE_WHOLE[0]);
                                        log.s(b" us");
                                    }
                                    log.s(b"; the 64 took ");
                                    log.dec(crate::us_since(MOVE_T0) / 1000);
                                    log.s(b" ms");
                                    MOVE_WHOLE = [0; 3];
                                    log.s(b"\n");
                                    log.flush();
                                    MOVE_US = [0; 4];
                                }
                            }
                        }
                        // Measuring the region's frames (COMPOSITOR.md): every 128 of them, the average front layer's draw, wait for the last frame and publish, the worst whole frame, and the pixels damaged a frame.
                        if skip_scene {
                            unsafe {
                                let whole = crate::us_since(t_frame);
                                REGION_US[0] += 1;
                                REGION_US[1] += front_us;
                                REGION_US[2] += PHASE_US[3];
                                REGION_US[3] += PHASE_US[2];
                                REGION_US[4] = REGION_US[4].max(whole);
                                REGION_US[5] += if changed.is_empty() { 0 } else { ((changed.x1 - changed.x0) as u64) * ((changed.y1 - changed.y0) as u64) };
                                if REGION_US[0] == 128 {
                                    log.s(b"display: region, 128 frames: front ");
                                    log.dec(REGION_US[1] / 128);
                                    log.s(b" us, wait ");
                                    log.dec(REGION_US[2] / 128);
                                    log.s(b" us, publish ");
                                    log.dec(REGION_US[3] / 128);
                                    log.s(b" us a frame; worst frame ");
                                    log.dec(REGION_US[4]);
                                    log.s(b" us; damage ");
                                    log.dec(REGION_US[5] / 128 / 1000);
                                    log.s(b" kpx a frame\n");
                                    log.flush();
                                    REGION_US = [0; 6];
                                }
                            }
                        }
                        out[1] = 1;
                        len = 2;
                    } else {
                        if ten { publish10(pixels, screen, width, &tabs) } else { publish(pixels, screen) }
                        ferros_sys::dma_barrier();
                        unsafe { PHASE_US[2] = crate::us_since(t_phase) };
                        t_phase = now();
                        pipe.program_layer(win, layer_fb(fb), width as u32, height as u32);
                        let (moved, _) = pipe.present(win);
                        unsafe { PHASE_US[3] = crate::us_since(t_phase) };
                        frames += 1;
                        FRAMES.store(frames, Ordering::Relaxed);
                        out[1] = moved as u8;
                        len = 2;
                    }
                }
                // 45 `flight [way u8: 1 opening, 0 closing][the plane's camera op, 18 bytes][the page's camera op, 18 bytes]`, then the ops that make the page where it is not up (COMPOSITOR.md "The flight, prerendered"): this header decides whether they run (`FLIGHT_PRE` 1: the page's text into its layer and its ground, by the region's path, nothing published), and the batch runner runs them after it. The flight's frames (op 46) are then deck frames with the page as a circle in front (`FLY`), composed on the GPU. Status 3: no flight here (an app in front, no page layer, the GPU not composing the deck's circles, or the page not on the glass to close from); the map draws each frame whole.
                // Form 2 (`[2]`, a flight between two views of the deck) is always status 3: it was flown from two pictures sampled on the CPU, and the deck's frames are the GPU's, each circle from its own buffer (owner, 2026-12-13); the map draws those frames whole, which is what they now are.
                Some(45) if m.len() >= 38 => {
                    let mut page = [0u8; 18];
                    page.copy_from_slice(&m[20..38]);
                    let theme = ferros_sys::theme::index() as u8;
                    let scene = unsafe { SCENE_GEN };
                    unsafe { FLIGHT_PRE = 0 };
                    let ok = m[1] != 2 && flight_free() && front_layer(width, height).is_some() && gpu::arrows();
                    if ok {
                        unsafe {
                            let page_up = REGION_ON && CLEAN_KEY.is_some_and(|c| c.1 == page);
                            if m[1] == 1 {
                                // Opening: the page is made by the ops that follow, unless it is already up.
                                FLIGHT_PRE = if page_up { 3 } else { 1 };
                            } else if page_up {
                                FLIGHT_PRE = 3;
                            } else {
                                // Closing from a page that is not on the glass as asked.
                                out[0] = 3;
                            }
                            if out[0] == 0 {
                                // A flight still on the glass (the map turned it round without a frame between) goes on as this one: the same page, its layer and its ground as they are.
                                FLIGHT = Some(FlightImages { plane: None, page, theme, scene, land: None });
                            }
                        }
                    } else {
                        out[0] = 3;
                    }
                }
                // 46 with no flight's frame to draw: a flight's frame is taken at the handler's top and drawn as a camera op (`FLY`); what reaches here is the form between two views of the deck (byte 21 of 2), which no flight is flown in any more.
                Some(46) if m.len() >= 21 => out[0] = 3,
                Some(21) => {
                    client_owned = true;
                    unsafe { CLIENT_DREW = true };
                    // `[column u8]`: that column alone (0-8); absent or past 8: all of them.
                    let only = m.get(1).map(|&c| c as usize).filter(|&c| c < 9);
                    // The ramps' table, for the brightness as it is now (built only here: nothing else reads it).
                    let b = ferros_sys::pref(ferros_sys::PREF_BRIGHTNESS);
                    if unsafe { LUT_FOR } != b {
                        let (white, peak_e, _, _) = brightness(b);
                        build_lut(lut, white, peak_e);
                        unsafe { LUT_FOR = b };
                    }
                    if ten {
                        if unsafe { TEMPORAL } {
                            let (a, b, c, d) = (phase_slice(0, width * height), phase_slice(1, width * height), phase_slice(2, width * height), phase_slice(3, width * height));
                            ramps(&mut [a, b, c, d], width, height, lut, only);
                            // Every phase now holds the ramps; the next frame of the map starts from a clear screen (its first publish covers everything).
                            unsafe {
                                PHASE_DIRTY = [draw::Rect::EMPTY; PHASES];
                                PHASE_HOLDS = true;
                                clean_reset_all();
                                PREV_DMG = draw::Rect::full(width, height);
                            }
                        } else {
                            ramps(&mut [&mut *screen], width, height, lut, only);
                        }
                        ferros_sys::dma_barrier();
                        pipe.program_layer(win, layer_fb(fb), width as u32, height as u32);
                        let (moved, _) = pipe.present(win);
                        frames += 1;
                        FRAMES.store(frames, Ordering::Relaxed);
                        out[1] = moved as u8;
                        len = 2;
                    } else {
                        out[0] = 3;
                    }
                }
                // 52 (development, tools/akita-glass.sh): the glass's own measures drawn raw into every phase, and nothing else published until released: `[52, 1, g u16]` the corners at glass radius g (16ths of a pixel, `raw_corners`); `[52, 2, cx u16, cy u16, r u16]` the cutout's ring (16ths, `raw_cutout`); `[52, 9]` the present stage's colour ramps (`raw_present_ramps`); `[52, 0]` back to the shell, every phase owed whole. Replies 0; the console says what was drawn.
                Some(52) if m.len() >= 2 && option_env!("FERROS_PRODUCTION").is_none() && ten && unsafe { TEMPORAL } => {
                    // WHY `get`: the message is the client's, of any length; a value it did not send reads 0 rather than past its bytes.
                    let v = |i: usize| m.get(i..i + 2).map(|b| u16::from_le_bytes([b[0], b[1]]) as f32 * (1. / (1 << 4) as f32)).unwrap_or(0.);
                    let full = draw::Rect::full(width, height);
                    match m[1] {
                        0 => {
                            RAW_HOLD.store(0, Ordering::Release);
                            unsafe {
                                PHASE_DIRTY = [full; PHASES];
                                clean_reset_all();
                                PREV_DMG = full;
                            }
                            log.s(b"display: op 52 released: the shell again\n");
                        }
                        1 | 2 | 3 | 4 | 5 | 6 | 7 | 8 | 9 => {
                            RAW_HOLD.store(1, Ordering::Release);
                            // The development drawings write the phases themselves.
                            unsafe { PHASE_HOLDS = true };
                            if m[1] == 9 {
                                // [9]: the present stage's colour ramps (`raw_present_ramps`), what each column's panel codes did said on the console.
                                let said = raw_present_ramps(width, height);
                                for line in said.split_inclusive('\n') {
                                    log.s(line.as_bytes());
                                    log.flush();
                                }
                            } else if m[1] == 8 {
                                // [8][fg r, g, b u16][bg r, g, b u16][radius u16]: 10-bit codes, the radius in pixels (0 the whole panel).
                                let w = |i: usize| m.get(i..i + 2).map(|b| u16::from_le_bytes([b[0], b[1]]) as u32).unwrap_or(0);
                                raw_patch(width, height, (w(2), w(4), w(6)), (w(8), w(10), w(12)), w(14) as usize);
                                log.s(alloc::format!("display: op 52 patch {} {} {} on {} {} {}, radius {}\n", w(2), w(4), w(6), w(8), w(10), w(12), w(14)).as_bytes());
                            } else if m[1] == 7 {
                                // [7][x u16][y u16]: a white crosshair one pixel wide on black, column x and row y the whole panel (owner, 2026-11-08: "gimme a 1px white crosshair on black so I can look for duty cycle").
                                let w = |i: usize| m.get(i..i + 2).map(|b| u16::from_le_bytes([b[0], b[1]]) as usize).unwrap_or(0);
                                let (x, y) = (w(2), w(4));
                                let mut spans: alloc::vec::Vec<(usize, usize, usize)> = (0..height).map(|r| (r, x, x)).collect();
                                spans.push((y, 0, width - 1));
                                raw_green(width, height, &spans, true);
                                log.s(alloc::format!("display: op 52 crosshair at ({x}, {y})\n").as_bytes());
                            } else if m[1] == 5 || m[1] == 6 {
                                // [5] then per span [row u16][first column u16][last column u16], whole pixels.
                                let w = |i: usize| m.get(i..i + 2).map(|b| u16::from_le_bytes([b[0], b[1]]) as usize).unwrap_or(0);
                                let spans: alloc::vec::Vec<(usize, usize, usize)> = (0..(m.len() - 2) / 6).map(|k| (w(2 + 6 * k), w(4 + 6 * k), w(6 + 6 * k))).collect();
                                raw_green(width, height, &spans, m[1] == 6);
                                log.s(alloc::format!("display: op 52 green spans: {}\n", spans.len()).as_bytes());
                            } else if m[1] == 4 {
                                // [4][first row u16][count u16] then per row [first column u16][last column u16], whole pixels.
                                let w = |i: usize| m.get(i..i + 2).map(|b| u16::from_le_bytes([b[0], b[1]]) as usize).unwrap_or(0);
                                let (y0, n) = (w(2), w(4));
                                let spans: alloc::vec::Vec<(usize, usize, usize)> = (0..n).filter(|k| 6 + 4 * k + 4 <= m.len()).map(|k| (y0 + k, w(6 + 4 * k), w(8 + 4 * k))).collect();
                                raw_spans(width, height, &spans);
                                log.s(alloc::format!("display: op 52 spans: {} rows from {y0}\n", spans.len()).as_bytes());
                            } else if m[1] == 3 {
                                // WHY the bounds: the dot's place is the host's; one off the panel draws nothing rather than writing past the frame.
                                let (x, y) = (v(2) as usize, v(4) as usize);
                                if x < width && y < height {
                                    raw_dot(width, height, x, y);
                                }
                                // Then the points the person has logged, white too, whole pixels [x u16][y u16] each after the dot (owner, 2026-11-08: "wherever we log, can we leave it white? would be nice to see where I marked").
                                let w = |i: usize| m.get(i..i + 2).map(|b| u16::from_le_bytes([b[0], b[1]]) as usize).unwrap_or(usize::MAX);
                                let white = pack10(1020, 1020, 1020);
                                let mut i = 6;
                                while i + 4 <= m.len() {
                                    let (px, py) = (w(i), w(i + 2));
                                    // WHY the bounds: the points are the host's; one off the panel is skipped.
                                    if px < width && py < height {
                                        for k in 0..PHASES {
                                            phase_slice(k, width * height)[py * width + px] = white;
                                        }
                                    }
                                    i += 4;
                                }
                                log.s(alloc::format!("display: op 52 dot at ({x}, {y})\n").as_bytes());
                            } else if m[1] == 1 {
                                let g = v(2);
                                let (rs, rb, n) = raw_corners(width, height, g);
                                log.s(alloc::format!("display: op 52 corners at glass radius {g}: small {rs:.1}, big {rb:.1}, exponent {n}; the small corner's diagonal cut {:.1} px\n", rs * (1. - libm::exp2f(-1. / n as f32)) * core::f32::consts::SQRT_2).as_bytes());
                            } else {
                                let (cx, cy, r) = (v(2), v(4), v(6));
                                raw_cutout(width, height, cx, cy, r);
                                log.s(alloc::format!("display: op 52 cutout ring from radius {r} round ({cx}, {cy})\n").as_bytes());
                            }
                            ferros_sys::dma_barrier();
                            pipe.program_layer(win, layer_fb(fb), width as u32, height as u32);
                            let _ = pipe.present(win);
                        }
                        _ => out[0] = 1,
                    }
                    log.flush();
                }
                Some(22) if m.len() >= 18 => {
                    // A window shown or redrawn (WINDOWS.md): [x u16][y u16][w u16][h u16] the part of the screen it covers, [base u64] its surface (the client's own `dma` of it), [level u8] 0 an app, 1 input, 2 the system (above 0 the system's alone, `level_not_theirs`), and optionally [format u8] its pixels (`Win::format`: 0, the default, the display's working values; 1 fluor's 16-bit g2t; 2 baked, the panel's codes); then the forms below by their length: 27 bytes [changed x u16][y u16][w u16][h u16], 28 [mode u8], 36 [buf u64] (a mailbox's buffer, 0 none: the window's own surface), 40 [frame us u32] (the host's own time making this frame, its draw and its present: the frame counter's, op 72), 50 [ring x u16][y u16][w u16][h u16][origin u16] (its scrolling pane as a ring of rows, `Ring`; a height of 0 none; op 5 byte 14 bit 0 says this display reads it). It goes in front of its level; every phase owes the whole screen; the next one is published now, the others while idle.
                    client_owned = true;
                    unsafe { CLIENT_DREW = true };
                    last_interaction = now();
                    let v = |i: usize| u16::from_le_bytes([m[i], m[i + 1]]) as i32;
                    let rect = draw::Rect { x0: v(1), y0: v(3), x1: v(1) + v(5), y1: v(3) + v(7) };
                    let base = u64::from_le_bytes(m[9..17].try_into().unwrap());
                    // The layered form (layered.rs, GPU-COMPOSE.md 3.1): the window kept by its layers, under its own format; a tail that does not parse is a plain show.
                    let stack = layered::parse(m, width, height);
                    let fmt = if stack.is_some() { layered::FORMAT } else if m.len() > 18 { m[18] } else { 0 };
                    if stack.is_some() {
                        layered::scratch_for(width, height);
                    }
                    // The surface's live generation read once: read twice (once to refuse a dead surface, once to keep), a process ending between the two reads left a window kept under generation 0, which no later byte ever differed from, so it stayed in front for good. 0, its owner gone (a show queued before it ended): refused.
                    match surface_of(base).map(|sk| (sk, live_gen(sk))) {
                        // A window behind (op 60): its place and format kept for when it comes to the front, nothing published (the glass is another's), not raised by its own show.
                        Some((sk, generation)) if generation != 0 && unsafe { WINS[sk] }.is_some_and(|w| w.back && w.generation == generation) => unsafe {
                            if let Some(w) = (*(&raw mut WINS))[sk].as_mut() {
                                w.rect = rect;
                                w.level = m[17];
                                w.format = fmt;
                                w.mode = ids_bit(m).0;
                            }
                            RINGS[sk] = ring_of(m, width, height);
                            layered::STACKS[sk] = stack;
                        },
                        // The input level while no app wants the keyboard (WINDOWS.md "The keyboard"): refused, nothing kept or published, so the keyboard never stands over the map or an app that did not ask (the system keyboard shows again when one does).
                        Some(_) if m[17] == ferros_sys::window::INPUT && keyboard::want().is_none() => out[0] = 3,
                        Some((sk, generation)) if ten && unsafe { TEMPORAL } && generation != 0 => {
                            let full = draw::Rect::full(width, height);
                            // What changed (ferros_sys `show_changed`: [x u16][y u16][w u16][h u16] after the format byte): only that part is published and owed by the other phases — when the window is already up as it was (same generation, place and level) and the screen composed. Otherwise, and for a plain show, the whole screen.
                            let (mode, ids) = ids_bit(m);
                            // The mailbox's buffer (the 36-byte form, [buf u64] after the mode byte): a live surface the window's pixels come from from this show on, else the window's own. The receive thread answers the call once this show is taken, so the buffer shown before it is no longer read and its owner may draw there again.
                            let pixels = if m.len() >= 36 { surface_of(u64::from_le_bytes(m[28..36].try_into().unwrap())).filter(|&b| live_gen(b) != 0).unwrap_or(sk) } else { sk };
                            unsafe { PIXELS[sk] = pixels as u8 };
                            // The window's ring (the 50-byte form, `ring_of`), read by this show's publish and the idle fill after it; none for a shorter form.
                            // A ring's change moves rows of its rect for the reader, which the host names in `changed` (the ring's rect with its damage).
                            unsafe {
                                RINGS[sk] = ring_of(m, width, height);
                                layered::STACKS[sk] = stack;
                            }
                            let same = unsafe { WINS[sk] }.is_some_and(|w| w.generation == generation && w.rect == rect && w.level == m[17] && w.mode == mode && w.format == fmt) && (unsafe { APP }.is_some() || dock(height) < height);
                            let changed = if m.len() >= 27 && same { draw::Rect { x0: v(19), y0: v(21), x1: v(19) + v(23), y1: v(21) + v(25) }.intersect(rect) } else { full };
                            let t22 = now();
                            let t_chrome = now();
                            unsafe {
                                // Whether this show's own `keys_follow` writes the docked windows' layer whole is asked below: a bake from before this show does not count.
                                DOCK_WHOLE = false;
                                if !same || m.len() < 27 {
                                    RAISES += 1;
                                    // Its full screen kept across shows (op 43), a new owner's window starting without.
                                    let full_was = WINS[sk].is_some_and(|w| w.generation == generation && w.full);
                                    WINS[sk] = Some(Win { generation, level: m[17], order: RAISES, rect, format: fmt, mode, back: false, full: full_was });
                                    // The keyboard follows: another app in front takes it from the one that wanted it, an input window shows only while one does, and the keyboard's own show tells that app its place.
                                    keys_follow(width, height);
                                    layout_build(width, height);
                                    wins_mirror();
                                    // A new window in front may be full screen, or the one it covers was: the circle and the bars follow, every phase owing the whole screen (`changed` is already all of it).
                                    // The keyboard coming up docked under the deck likewise: its rows change hands in every phase, and none of their compose-once bits hold.
                                    if full_follow() || dock(height) < height {
                                        clean_reset_all();
                                    }
                                    // A window shown for the first time (or at a new place) is told its safe area.
                                    safe_follow(width, height);
                                }
                                if OP22_US[4] == 0 {
                                    OP22_US[0] = t_chrome - t22;
                                }
                                // A window in front while a flight's images are up (a kist's launch flight, COMPOSITOR.md "The flight on the plane"): the window wins at once, landed or not, and the flight ends here, said with its frames, so the console marks the window's arrival.
                                if (*(&raw const FLIGHT)).is_some() {
                                    log.s(b"display: a window came to the front: the flight under it ends");
                                    if (*(&raw const FLIGHT)).is_some_and(|f| f.land.is_some()) {
                                        log.s(b", A#");
                                        log.dec(crate::us_since(FLIGHT_T0) / 1000);
                                        log.s(b" ms after it was taken (op 45)");
                                    }
                                    log.s(b"\n");
                                    flight_end(width, height, &mut log);
                                }
                                // The glass is the windows' from here, but for the keyboard docked under the deck (`DOCK`, set by `keys_follow` above or at an earlier show): the glass above it stays the map's.
                                if dock(height) == height {
                                    APP = Some(full);
                                }
                                for k in 0..PHASES {
                                    PHASE_DIRTY[k] = PHASE_DIRTY[k].union(changed);
                                }
                            }
                            let docked = dock(height) < height;
                            // A docked input window's show: what it changed goes into the deck's layer of them (`dock_bake`) before the publish below reads it, unless this show's `keys_follow` already wrote the layer whole.
                            if docked && m[17] == ferros_sys::window::INPUT && !unsafe { core::mem::replace(&mut *(&raw mut DOCK_WHOLE), false) } {
                                dock_bake(width, height, changed);
                            }
                            // Phase k is neither the frame on the glass (CUR_PHASE - 1, whose start the last show waited for) nor the one armed after it (CUR_PHASE): it is published first, while that armed frame comes round, and only then is its start waited for (2026-11-11: the wait came first, up to a panel frame of nothing before a publish of a whole screen, Mahere's map every frame).
                            let k = unsafe { (CUR_PHASE + 1) % PHASES };
                            let t_settle = now();
                            let t_pub = now();
                            // Everything phase k owes, which now holds `changed`: it is about to be shown, and its dirty region is cleared below. Publishing `changed` alone dropped what it still owed from earlier shows, and stale strips of older frames flashed as the phases rotated (2026-11-01).
                            // The hit map's rows whole with it only when the windows' layout changed since they were last written whole (`HITS_STALE`): a window shown again where it was owns the same pixels, and its rows were 1.5 us each of every frame, 4.4 ms of a full screen's (2026-11-11, Mahere's map from the GPU every frame).
                            // Otherwise this window's own ids in the rows composed (owner, 2026-11-28: the ids follow the pixels), on a show whose frame wrote them (`IDS`): its plane changed with its frame, the owners did not. A show without the bit (a finger down, a glide) writes nothing into the map: its plane was not written (docs/HITMAP.md "The plane is the map, written at rest").
                            let dirty = unsafe { PHASE_DIRTY[k] };
                            let hits = if unsafe { HITS_STALE } { hit::Write::Rows } else if ids { hit::Write::Ids(sk) } else { hit::Write::Nothing };
                            // Docked under the deck: what the phase owes may hold the deck's rows too, so it goes as a deck publish, whose job reads the keyboard's rows from the layer just baked (`publish10x4`, `dock_bake`) and writes the hit map's rows with its own. False when the GPU did not take the deck's part: the phase then keeps what it owes and is not the one shown.
                            let took = if docked {
                                // SAFETY: the canvas, the display's own, only read here (`pixels` in this arm is the window's surface slot).
                                publish10x4(unsafe { core::slice::from_raw_parts(back as *const Px, width * height) }, width, height, &tabs, 1 << k, dirty, None)
                            } else {
                                // False when the GPU did not compose the windows' frame (`publish_app_mask`): the phase keeps what it owes and is not the one shown, as the deck's.
                                publish_app(dirty, &tabs, k, width, height, hits)
                            };
                            unsafe {
                                READ_END[sk] = now();
                                if took && !docked && hits == hit::Write::Rows && dirty.clip(width, height) == full {
                                    HITS_STALE = false;
                                }
                                if took {
                                    PHASE_DIRTY[k] = draw::Rect::EMPTY;
                                }
                            }
                            let t_wait = now();
                            pipe.settle(&mut armed, true);
                            unsafe {
                                // The frame counter's count of this window's shows, and the host's own time for this frame when it said it (the 40-byte form).
                                let ws = &mut (*(&raw mut WIN_SHOWS))[sk];
                                ws.0 += 1;
                                if m.len() >= 40 {
                                    ws.1 += u32::from_le_bytes(m[36..40].try_into().unwrap()) as u64;
                                    ws.2 += 1;
                                }
                                SHOW_US[0] += 1;
                                SHOW_US[1] += crate::us_since(t_pub) - crate::us_since(t_wait);
                                SHOW_US[2] += crate::us_since(t_wait);
                            }
                            show_parts(&mut log, t_pub, t_wait);
                            unsafe {
                                if took {
                                    CUR_PHASE = k;
                                    PHASE_HOLDS = true;
                                }
                                // When the windows are gone, the map's next frame starts from a clear screen. Not under a docked keyboard: the map's frames go on above it, each from its own damage.
                                if !docked {
                                    PREV_DMG = full;
                                }
                            }
                            ferros_sys::dma_barrier();
                            pipe.program_layer(win, layer_fb(fb), width as u32, height as u32);
                            armed = Some(pipe.arm(win));
                            unsafe {
                                if OP22_US[4] == 0 {
                                    let (te, us) = (now(), |t: u64| t * 1_000_000 / freq());
                                    OP22_US[0] = us(OP22_US[0]);
                                    OP22_US[1] = us(t_settle - t_chrome);
                                    OP22_US[2] = us(t_pub - t_settle);
                                    OP22_US[3] = us(te - t_pub);
                                    OP22_US[4] = us(te - t22);
                                    OP22_AT = te;
                                }
                            }
                            frames += 1;
                            FRAMES.store(frames, Ordering::Relaxed);
                        }
                        _ => out[0] = 3,
                    }
                }
                // Measure: [size u16 px][utf8…] → [0][width u32, quarter pixels]: the advance of the text at that size in the one typeface (the pen moves by each glyph's advance, as op 26 draws it), so an app puts its caret where the letters end and finds the character under a tap (the attest screen, 2026-11-01: placed by an estimate of the advance, its caret wandered off the letters). Synchronous (`op_is_sync`): the reply is the width. Was op 27 for its first day, which was already "whose point" (answered by the receive thread for any call of 13 bytes or more): with that and no wait for its reply, every measure fell back to the estimate.
                Some(28) if m.len() >= 3 => {
                    let px = u16::from_le_bytes([m[1], m[2]]) as f32;
                    let t = core::str::from_utf8(&m[3..]).unwrap_or("");
                    let w = (glyph_engine().width(t, px) * 4.0) as u32;
                    out[1..5].copy_from_slice(&w.to_le_bytes());
                    len = 5;
                }
                // Text into a window's surface, in its 16-bit working values: [base u64] the surface, [x i16][baseline i16][size u16 px][value u16 Q14, white = 16384][utf8…] in screen coordinates (a surface is the whole screen). The text is the front layer where it draws, grey at its glyph coverage, and what the surface held goes under it by what the coverage leaves (until 2026-11-07 the brighter grey of the two won, a painter's choice that dropped the colour under a glyph's fringe and hid dark text); in a G2T16 window's surface the same in fluor's α + darkness. The app shows the window (op 22) when it is done drawing. Apps have no font of their own yet; the display's is the one typeface (SHELL.md). Synchronous, so the text is in the surface before the app writes it again. Was op 24 until 2026-10-27: the frame wait took that number on 2026-10-24 (answered by the receive thread, never queued), and every text call since had been a frame wait that drew nothing.
                // Op 29, the same with x the centre of the text's ink (window::text_centred, the keyboard's labels, 2026-11-01): the glyphs' coverage found once at a pen of 0 (the cache keeps them for the draw), its leftmost and rightmost pixels' middle put on x. Left and right only: the baseline stays where it is asked.
                Some(op @ (26 | 29)) if m.len() >= 17 => {
                    let i16le = |k: usize| i16::from_le_bytes([m[k], m[k + 1]]) as i32;
                    let (x0, base, px, val) = (i16le(9), i16le(11), u16::from_le_bytes([m[13], m[14]]) as f32, u16::from_le_bytes([m[15], m[16]]) as u32);
                    match surface_of(u64::from_le_bytes(m[1..9].try_into().unwrap())) {
                        // Not into a window whose last show named a ring (`RINGS`): the text is drawn at screen rows, which a ring's rows are not (DISPLAY-SCROLL.md: fluor's host, the one writer of rings, never draws text here).
                        Some(sk) if px >= 4.0 && px <= 512.0 && unsafe { RINGS[sk].y1 } == 0 => {
                            let surf = surface(sk, width, height);
                            let t = core::str::from_utf8(&m[17..]).unwrap_or("");
                            let x0 = if *op == 29 {
                                let (mut lo, mut hi) = (i64::MAX, i64::MIN);
                                glyph_engine().cover(t, 0.0, 0.0, px, (1.0, 0.0), |x, _, a| {
                                    if a != 0 {
                                        lo = lo.min(x);
                                        hi = hi.max(x);
                                    }
                                });
                                // No ink (a space): centred on its advance instead.
                                if lo > hi { x0 - (glyph_engine().width(t, px) / 2.0) as i32 } else { x0 - ((lo + hi + 1) / 2) as i32 }
                            } else {
                                x0
                            };
                            // The surface's format, by its window; a surface not shown yet (an app draws before op 22) is taken as working values, the format every caller of these ops uses.
                            let g2t = unsafe { WINS[sk] }.is_some_and(|w| w.format == G2T16);
                            // The text's grey as fluor's straight 16-bit darkness, for a G2T16 surface: the code 2¹⁶ · tanh(v / 2¹⁴) (`G2T16_Q14` inverted, as `g2t_colour`), its complement the darkness. tanh stays under 1 for every value the u16 can hold, so the code stays under 2¹⁶.
                            let ink = 65535 - (libm::tanhf(val as f32 * (1.0 / 16384.0)) * 65536.0) as u64;
                            // The grey in the surface's own values: baked for a baked surface (bake.rs), the working value itself in each channel for a working one.
                            let grey = if unsafe { WINS[sk] }.is_some_and(|w| w.format == BAKED) { bake::now().px([val as f32 * (1. / 16384.); 3]) } else { val as u64 * 0x0000_0001_0001_0001 };
                            glyph_engine().cover(t, x0 as f32, base as f32, px, (1.0, 0.0), |x, y, a| {
                                if x < 0 || y < 0 || x >= width as i64 || y >= height as i64 {
                                    return;
                                }
                                if a == 0 {
                                    return;
                                }
                                let d = &mut surf[y as usize * width + x as usize];
                                // The text is the front layer of its pixels, the surface's pixel under it (owner, 2026-11-07: front to back, `under` only): the text at its coverage first, then what was there by what the text leaves, as fluor's `under` steps (2¹⁶ − coverage, so a whole glyph pixel leaves nothing). A see-through pixel adds nothing under the text, which then stands over nothing at its own coverage.
                                let (a, room) = (a as u64, 65536 - a as u64);
                                if g2t {
                                    // α + premultiplied darkness: α the coverage plus the old α by the room, each darkness the ink by the coverage plus the old darkness by the room. Neither passes 2¹⁶ − 1 (the floor proof on fluor's `under`): the old field by the room is at most 2¹⁶ − 1 − coverage, and the text's share at most the coverage (α) or one under it (darkness, ink < 2¹⁶), whether or not the pixel keeps darkness ≤ α.
                                    let f = |sh: u32, top: u64| (top + ((*d >> sh & 0xFFFF) * room >> 16)) << sh;
                                    let dk = ink * a >> 16;
                                    *d = f(48, a) | f(32, dk) | f(16, dk) | f(0, dk);
                                } else {
                                    // Working values, premultiplied: the text's grey by its coverage, the pixel under it by the room with its own transparency (`working` empties a see-through pixel's channels), the transparency the product. Each channel is a weighted mean of two values in the field, so it stays in it. A working surface's pixel is opaque or clear; a glyph's fringe over a clear one keeps what the glyph leaves as transparency (bits 49-62, `trans`), which a chain folds by and the plain path, by the see-through bit alone, shows over black.
                                    let old = working(*d);
                                    let v = |sh: u32| ((grey >> sh & 0xFFFF) * a >> 16) << sh;
                                    let (acc, tr) = under_pm(v(0) | v(16) | v(32), room >> 2, old & ((1 << 48) - 1), trans(old));
                                    *d = (*d & 1 << 48) | acc | tr << 49;
                                }
                            });
                            ALLOC.reset();
                        }
                        _ => out[0] = 3,
                    }
                }
                Some(23) if m.len() >= 9 => {
                    // A window is done: [base u64] its surface. The windows behind it show (the idle fill republishes every phase), or with none left the screen is the map's again (its next frame repaints everything).
                    match surface_of(u64::from_le_bytes(m[1..9].try_into().unwrap())) {
                        Some(sk) => unsafe {
                            WINS[sk] = None;
                            windows_changed(width, height);
                            last_interaction = 0;
                        },
                        None => out[0] = 3,
                    }
                }
                Some(43) => {
                    // Full screen on or off for the app window in front (`Win::full`, `FULL`; deck's swipe, and the quick row's middle circle from 2026-11-11, owner: full screen "moves to a quick-row circle", until 2026-11-26, when that circle became permissions): every phase republished, the bars gone or back, the window told its safe area (`safe_follow`), and with the publish every row of the hit map written again (hit.rs `row`: the console's rows the app's in full screen, the helm's still the system's). Replies the new state; status 3 and the state unchanged with no app in front (the deck always has its bars), 4 (`NOT_YOURS`) when the app in front is neither the caller's nor the caller the system's.
                    match front_app() {
                        // The system's alone (owner, 2026-12-10: "Apps can't hide controls"): deck's swipe thru the map; a window's own holder is refused, since hiding the controls hides the privacy indicators too.
                        Some(k) if unsafe { HOLDS } & ferros_sys::CALLER_SETTINGS == 0 => out[0] = not_yours(43, k),
                        Some(k) => unsafe {
                            if let Some(w) = (*(&raw mut WINS))[k].as_mut() {
                                w.full = !w.full;
                            }
                            full_follow();
                            safe_follow(width, height);
                            PHASE_DIRTY = [draw::Rect::full(width, height); PHASES];
                            clean_reset_all();
                        },
                        None => out[0] = 3,
                    }
                    // The state is the reply's second byte (2026-11-08: replied with one, the map logged "full screen off" for every toggle).
                    out[1] = unsafe { FULL } as u8;
                    len = 2;
                    last_interaction = 0;
                }
                // 103 `card [x i16][y i16][w u16][h u16][surface u8][generation u8][serial u32]` (docs/WINDOWS.md "The card"), the system's alone: the permission card over the app window shown on that surface under that generation, its region in glass pixels. The page ops after it in the same batch draw the card; the batch's end publishes its frame, waits for that frame's start and posts `EV_CARD_SHOWN` with the serial on the deck's events (op 100).
                // With w or h 0 the card is taken down (the surface, generation and serial not read).
                // → [0], [1] malformed or a region not wholly on the glass, [2] no card can be shown now (no GPU block, the screen dark, the GPU did not compose its frame), [3] that window is not the app in front, [4] not the system's.
                Some(103) if m.len() >= 15 => {
                    let i16le = |i: usize| i16::from_le_bytes([m[i], m[i + 1]]) as i32;
                    let u16le = |i: usize| u16::from_le_bytes([m[i], m[i + 1]]) as i32;
                    let (x, y, w, h) = (i16le(1), i16le(3), u16le(5), u16le(7));
                    let (sk, g) = (m[9] as usize, m[10]);
                    let rect = draw::Rect { x0: x, y0: y, x1: x + w, y1: y + h };
                    let up = unsafe { (*(&raw const CARD)).is_some() };
                    if !system(unsafe { HOLDS }) {
                        out[0] = NOT_YOURS;
                    } else if w == 0 || h == 0 {
                        if up {
                            card_down(false, width, height);
                            unsafe { CARD_DUE = true };
                        }
                    } else if rect.clip(width, height) != rect {
                        out[0] = 1;
                    } else if unsafe { CARD_BUF } == 0 || screen_off || !(ten && unsafe { TEMPORAL }) {
                        out[0] = 2;
                    } else if !(sk < SURFACES && front_app() == Some(sk) && unsafe { WINS[sk] }.is_some_and(|w| w.generation == g) && live_gen(sk) == g && g != 0) {
                        out[0] = 3;
                    } else {
                        // SAFETY: as the page ops' arm above; the layer's rows of the card before and of this one emptied, so the batch draws from nothing.
                        let card = unsafe { core::slice::from_raw_parts_mut(CARD_BUF as *mut Px, width * height) };
                        if let Some(old) = unsafe { *(&raw const CARD) } {
                            draw::clear(card, width, old.rect);
                        }
                        draw::clear(card, width, rect);
                        unsafe {
                            CARD = Some(Card { rect, base: sk, generation: g, serial: u32::from_le_bytes([m[11], m[12], m[13], m[14]]), shown: false });
                            PHASE_DIRTY = [draw::Rect::full(width, height); PHASES];
                            CARD_DRAW = true;
                            CARD_DUE = true;
                        }
                        card_hits();
                    }
                }
                // 104 `keys` (ferros_sys `window::OP_KEYS`, docs/GPU.md "The keys"), the system's alone: the keyboard as its program says it stands, drawn by the keys' kernel into the keys' layer, which the GPU composes directly in front of the caller's window on the surface it names by its base. Nothing is published here: the caller's next show of its window is the frame.
                // → [0], [1] malformed, [2] the keys cannot be drawn now (they are taken down), [3] no window is shown on that surface, [4] not the system's or not the caller's surface.
                Some(104) if m.len() >= 10 => {
                    let flags = m[1];
                    // Only the caller's own surface, as every op that names one.
                    let mine = surface_of(u64::from_le_bytes(m[2..10].try_into().unwrap())).filter(|&k| holds(unsafe { HOLDS }, k));
                    let shown = mine.and_then(|k| unsafe { WINS[k] }.map(|w| (k, w.generation))).filter(|&(k, g)| live_gen(k) == g);
                    if !system(unsafe { HOLDS }) || mine.is_none() {
                        out[0] = NOT_YOURS;
                    } else if flags & ferros_sys::window::KEYS_UP == 0 {
                        gkeys_down(width, height);
                    } else if unsafe { GKEYS_BUF } == 0 {
                        out[0] = 2;
                    } else if let (Some((sk, g)), Some((kb, lit))) = (shown, gkeys_keyboard(flags, &m[10..], width, height)) {
                        let rect = draw::Rect { x0: 0, y0: kb.top as i32, x1: width as i32, y1: kb.bottom as i32 };
                        // The rows of keys that stood elsewhere emptied first (another layout's, or another window's).
                        if unsafe { *(&raw const GKEYS) }.is_some_and(|k| k.rect != rect) {
                            gkeys_down(width, height);
                        }
                        if rect.clip(width, height) != rect {
                            // A keyboard whose rows are not all on this glass: honeycomb's own for it, so never, and refused rather than written past the layer.
                            gkeys_down(width, height);
                            out[0] = 2;
                        } else if gpu::keys(&kb, lit, flags & ferros_sys::window::KEYS_SURROUND != 0, width) {
                            unsafe { GKEYS = Some(GKeys { rect, base: sk, generation: g }) };
                            for d in unsafe { (*(&raw mut PHASE_DIRTY)).iter_mut() } {
                                *d = d.union(rect);
                            }
                        } else {
                            // The job may have written part of the rows: they are emptied as keys that stood there are.
                            unsafe { GKEYS = Some(GKeys { rect, base: sk, generation: g }) };
                            gkeys_down(width, height);
                            out[0] = 2;
                        }
                    } else {
                        out[0] = if shown.is_none() { 3 } else { 1 };
                    }
                }
                // 103's end, run by the display itself when the batch that held an op 103 ends (never a client's: it does nothing without `CARD_DUE`): the frame owed for the card published and armed as a show's is, and for a card taken its frame's start waited for before the map is told it shows.
                Some(103) if m.len() == 2 && m[1] == 1 => {
                    unsafe { CARD_DRAW = false };
                    if unsafe { core::mem::replace(&mut *(&raw mut CARD_DUE), false) } && !screen_off && ten && unsafe { TEMPORAL } && unsafe { (*(&raw const APP)).is_some() } {
                        CARD_COMPOSED.store(false, Ordering::Release);
                        // A card taken by this message (not one taken down): what the publish must leave standing.
                        let taken = unsafe { (*(&raw const CARD)).is_some() };
                        // The card's layer said as written, a screen of it (ferros_sys::gpu `wrote`, nothing on a device): this thread drew it and the job reads it.
                        #[cfg(target_arch = "wasm32")]
                        ferros_sys::gpu::wrote(unsafe { CARD_BUF as *const u8 }, width * height * 8);
                        let k = unsafe { (CUR_PHASE + 1) % PHASES };
                        let dirty = unsafe { PHASE_DIRTY[k] };
                        // A frame the GPU did not compose (`publish_app_mask`): the phase keeps what it owes and is not the one shown, and the card below finds itself not composed.
                        let took = publish_app(dirty, &tabs, k, width, height, hit::Write::Rows);
                        pipe.settle(&mut armed, true);
                        if took {
                            unsafe {
                                if dirty.clip(width, height) == draw::Rect::full(width, height) {
                                    HITS_STALE = false;
                                }
                                PHASE_DIRTY[k] = draw::Rect::EMPTY;
                                CUR_PHASE = k;
                                PHASE_HOLDS = true;
                            }
                            ferros_sys::dma_barrier();
                            pipe.program_layer(win, layer_fb(fb), width as u32, height as u32);
                            armed = Some(pipe.arm(win));
                            frames += 1;
                            FRAMES.store(frames, Ordering::Relaxed);
                        }
                        // A card taken: shown only if the GPU composed it into that frame; then the frame's start is waited for, so the map hears only once the card is on the panel, and marks the fingers down before that as dead for it.
                        if let Some(c) = unsafe { (*(&raw mut CARD)).as_mut() } {
                            if CARD_COMPOSED.load(Ordering::Acquire) {
                                pipe.settle(&mut armed, true);
                                c.shown = true;
                                events::deck_post((ferros_sys::window::EV_CARD_SHOWN as u16) << 8, &c.serial.to_le_bytes());
                            } else {
                                card_down(false, width, height);
                                out[0] = 2;
                            }
                        } else if taken {
                            out[0] = 2;
                        }
                    }
                }
                Some(59) if m.len() >= 3 => {
                    // Front (WINDOWS.md "The helm"): [surface u8][generation u8] → [0], or [3] with no such window: the window shown on that surface under that generation to the front of its level, out from behind if it was (a running kist's circle tapped, back's swipe flipping to it), and told so (`EV_FRONT`). Every phase owes the whole screen; the next is published now, as a show's.
                    let sk = m[1] as usize;
                    let found = sk < SURFACES && unsafe { WINS[sk] }.is_some_and(|w| w.generation == m[2] && live_gen(sk) == m[2]);
                    if found {
                        unsafe {
                            RAISES += 1;
                            if let Some(w) = (*(&raw mut WINS))[sk].as_mut() {
                                w.back = false;
                                w.order = RAISES;
                            }
                        }
                        windows_changed(width, height);
                        // The screen dark: the window in front now, its `EV_FRONT` held until the panel is back (`dark_front`), so it draws nothing for a dark panel meanwhile.
                        if screen_off {
                            dark_front = Some((sk, m[2], false));
                            DARK_TOLD.store(true, Ordering::Release);
                            ferros_sys::console_flash(grants, alloc::format!("display: op 59 for surface A#{sk} generation A#{} while the screen is dark: in front, told so once the panel is back\n", m[2]).as_bytes());
                        } else {
                            events::post(sk, m[2], (ferros_sys::window::EV_FRONT as u16) << 8);
                        }
                        last_interaction = now();
                        if ten && unsafe { TEMPORAL } {
                            pipe.settle(&mut armed, true);
                            let k = unsafe { (CUR_PHASE + 1) % PHASES };
                            // A frame the GPU did not compose (`publish_app_mask`): the phase keeps what it owes and the glass what it shows, the idle fill asks again.
                            if publish_app(unsafe { PHASE_DIRTY[k] }, &tabs, k, width, height, hit::Write::Rows) {
                                unsafe {
                                    PHASE_DIRTY[k] = draw::Rect::EMPTY;
                                    CUR_PHASE = k;
                                    PHASE_HOLDS = true;
                                }
                                ferros_sys::dma_barrier();
                                pipe.program_layer(win, layer_fb(fb), width as u32, height as u32);
                                armed = Some(pipe.arm(win));
                                frames += 1;
                                FRAMES.store(frames, Ordering::Relaxed);
                            }
                        }
                    } else if sk < SURFACES && m[2] != 0 && live_gen(sk) == m[2] {
                        // No window yet, but the surface lives under that generation: an app from before this display started again (WINDOWS.md "A display started again"), told it was behind when it re-attached (events.rs `watch`). Told it is in front now, it draws whole and shows, and its show makes its window here, in front.
                        // The screen dark: held as the one in front until the panel is back, as above.
                        if screen_off {
                            dark_front = Some((sk, m[2], true));
                            DARK_TOLD.store(true, Ordering::Release);
                        } else {
                            events::post(sk, m[2], (ferros_sys::window::EV_FRONT as u16) << 8);
                        }
                        last_interaction = now();
                        ferros_sys::console_flash(grants, alloc::format!("display: op 59 for surface A#{sk} generation A#{}: no window yet, {}", m[2], if screen_off { "the screen dark: told it is in front once the panel is back" } else { "told it is in front" }).as_bytes());
                    } else {
                        out[0] = 3;
                        ferros_sys::console_flash(grants, alloc::format!("display: op 59 for surface A#{sk} generation A#{}: refused (live generation A#{}, a window {})", m[2], if sk < SURFACES { live_gen(sk) } else { 0 }, if sk < SURFACES { unsafe { WINS[sk] }.map_or(alloc::string::String::from("none"), |w| alloc::format!("of generation A#{}", w.generation)) } else { alloc::string::String::from("none") }).as_bytes());
                    }
                }
                Some(60) => {
                    // Behind (WINDOWS.md "The helm"; owner, 2026-11-11: "Home backgrounds the kist ... it doesn't die but it stops rendering everything and stops playing anything except for notifications"): the app window in front leaves the glass and stays in the table, its process alive, told so (`EV_BEHIND`). → [0][surface][generation], or [3] with no app window in front. With none left on the glass the map has it again: its next frame repaints everything (`windows_changed`). [4] (`NOT_YOURS`) when that window is neither the caller's nor the caller the system's.
                    match front_app() {
                        Some(sk) if !manages(unsafe { HOLDS }, sk) => out[0] = not_yours(60, sk),
                        Some(sk) => {
                            let g = unsafe { (*(&raw mut WINS))[sk].as_mut() }.map_or(0, |w| {
                                w.back = true;
                                w.generation
                            });
                            windows_changed(width, height);
                            events::post(sk, g, (ferros_sys::window::EV_BEHIND as u16) << 8);
                            out[1] = sk as u8;
                            out[2] = g;
                            len = 3;
                            last_interaction = now();
                        }
                        None => out[0] = 3,
                    }
                }
                Some(61) if m.len() >= 2 => {
                    // A key (WINDOWS.md "The helm"; owner, 2026-11-11: "back should signal escape to the app and go up one page"): [usage u8], by its USB HID usage, to the app window in front (`EV_KEY`). → [0][surface][generation], or [3] with no app window in front, [4] (`NOT_YOURS`) when that window is neither the caller's nor the caller the system's.
                    // Escape while that window has the keyboard up puts the keyboard away and goes no further (WINDOWS.md "The keyboard"): back's first tap is the keyboard's, the next the app's, as on Android.
                    match front_app() {
                        Some(sk) if !manages(unsafe { HOLDS }, sk) => out[0] = not_yours(61, sk),
                        Some(sk) if m[1] == ferros_sys::window::KEY_ESCAPE && keyboard::window(sk) => {
                            keyboard::set(None);
                            if keys_follow(width, height) {
                                windows_changed(width, height);
                            }
                            out[1] = sk as u8;
                            out[2] = unsafe { WINS[sk] }.map_or(0, |w| w.generation);
                            len = 3;
                        }
                        Some(sk) => {
                            let g = unsafe { WINS[sk] }.map_or(0, |w| w.generation);
                            events::post(sk, g, (ferros_sys::window::EV_KEY as u16) << 8 | m[1] as u16);
                            out[1] = sk as u8;
                            out[2] = g;
                            len = 3;
                        }
                        None => out[0] = 3,
                    }
                }
                Some(67) if m.len() >= 2 => {
                    // Open at (docs/NOTIFY.md "A tap"; owner, 2026-11-12: a tap on a glowing circle opens the kist where the note points): [note u8], the note's number among the kist's own, to the app window in front (`EV_OPEN_AT`; the kist reads the note it names from the kernel, ferros_sys::notify::opened). → [0][surface][generation], or [3] with no app window in front, [4] (`NOT_YOURS`) when that window is neither the caller's nor the caller the system's.
                    match front_app() {
                        Some(sk) if !manages(unsafe { HOLDS }, sk) => out[0] = not_yours(67, sk),
                        Some(sk) => {
                            let g = unsafe { WINS[sk] }.map_or(0, |w| w.generation);
                            events::post(sk, g, (ferros_sys::window::EV_OPEN_AT as u16) << 8 | m[1] as u16);
                            out[1] = sk as u8;
                            out[2] = g;
                            len = 3;
                        }
                        None => out[0] = 3,
                    }
                }
                Some(68) if m.len() >= 10 => {
                    // Text wanted (WINDOWS.md "The keyboard"): [base u64][on u8] from the window's own process (the receive thread checked it holds the surface): on, the keyboard is this window's while it is the app in front, the system keyboard rung (keyboard.rs); off, no longer, when it was. → [0], or [3] for an on from a window that is not the app in front (the keyboard is the front app's alone) or a base that names no surface.
                    match surface_of(u64::from_le_bytes(m[1..9].try_into().unwrap())) {
                        Some(sk) => {
                            let g = unsafe { WINS[sk] }.map_or(0, |w| w.generation);
                            if m[9] != 0 {
                                if front_app() == Some(sk) && g != 0 && live_gen(sk) == g {
                                    // An app in front takes the keyboard from the deck as from another app; what was typed for the deck goes with its want.
                                    if keyboard::deck() {
                                        events::deck_forget();
                                    }
                                    keyboard::set(Some(keyboard::Who::Window(sk, g)));
                                } else {
                                    out[0] = 3;
                                }
                            } else if keyboard::window(sk) {
                                keyboard::set(None);
                            }
                            if keys_follow(width, height) {
                                windows_changed(width, height);
                            }
                        }
                        None => out[0] = 3,
                    }
                }
                Some(70) if m.len() >= 2 => {
                    // Typed (WINDOWS.md "The keyboard"): [usage u8][utf8…] from the system keyboard: usage 0 and the text (at most `PIECE` bytes, `EV_TEXT`), or a key's USB HID usage alone (`EV_KEY`: enter, backspace), to the window that wants the keyboard while it is the app in front, or to the deck while it is the one that wants it (its own queue, events.rs `deck_post`), never another. → [0][surface][generation] ([0][G#FF][0] for the deck), [3] with no such wanter, [1] for text past `PIECE`, [4] (`NOT_YOURS`) from a caller that is not the system's.
                    // WHY the length check: the message is another process's word, and a payload past PIECE would break the events' ring's proof (every payload the ring of events holds is still whole in the bytes' ring), which `post_with` asserts: refused here, never a panic in the display.
                    let piece = m.len() - 2 <= ferros_sys::window::PIECE;
                    match keyboard::want() {
                        _ if !system(unsafe { HOLDS }) => out[0] = NOT_YOURS,
                        _ if !piece => out[0] = 1,
                        // The deck's: `keys_follow` keeps its want only while no app's or system's window is on the glass, so the strokes reach the map only while its page is what shows above the keyboard.
                        Some(keyboard::Who::Deck) => {
                            if m[1] == 0 {
                                events::deck_post((ferros_sys::window::EV_TEXT as u16) << 8, &m[2..]);
                            } else {
                                events::deck_post((ferros_sys::window::EV_KEY as u16) << 8 | m[1] as u16, &[]);
                            }
                            out[1] = 0xFF;
                            out[2] = 0;
                            len = 3;
                        }
                        Some(keyboard::Who::Window(sk, g)) if front_app() == Some(sk) && live_gen(sk) == g => {
                            if m[1] == 0 {
                                events::post_with(sk, g, (ferros_sys::window::EV_TEXT as u16) << 8, &m[2..]);
                            } else {
                                events::post(sk, g, (ferros_sys::window::EV_KEY as u16) << 8 | m[1] as u16);
                            }
                            out[1] = sk as u8;
                            out[2] = g;
                            len = 3;
                        }
                        _ => out[0] = 3,
                    }
                }
                Some(71) => {
                    // The keyboard put away by the system keyboard itself (its own key for it; WINDOWS.md "The keyboard"): no window wants it until one asks again, and the one that did is told it is gone (`keys_follow`). → [0], [4] (`NOT_YOURS`) from a caller that is not the system's.
                    if system(unsafe { HOLDS }) {
                        if keyboard::deck() {
                            events::deck_forget();
                        }
                        keyboard::set(None);
                        if keys_follow(width, height) {
                            windows_changed(width, height);
                        }
                    } else {
                        out[0] = NOT_YOURS;
                    }
                }
                Some(99) if m.len() >= 2 => {
                    // Deck text wanted (WINDOWS.md "The deck's text fields"): [on u8] from the map, a text field of one of its pages gaining or losing focus: on, the keyboard is the deck's while no app's or system's window is on the glass, the system keyboard rung (keyboard.rs) and its strokes posted to the deck's own queue (op 70, read with op 100); off, no longer, when it was, and what was typed for it zeroed in that queue. → [0], [3] for an on while a window of the app's or the system's level is on the glass (the keyboard is then that window's to ask for), [4] (`NOT_YOURS`) from a caller that is not the system's: a kist cannot pass for the deck.
                    if !system(unsafe { HOLDS }) {
                        out[0] = NOT_YOURS;
                    } else {
                        if m[1] != 0 {
                            if unsafe { (*(&raw const WINS)).iter().flatten().any(|w| !w.back && w.level != ferros_sys::window::INPUT) } {
                                out[0] = 3;
                            } else {
                                keyboard::set(Some(keyboard::Who::Deck));
                            }
                        } else if keyboard::deck() {
                            keyboard::set(None);
                            events::deck_forget();
                        }
                        if keys_follow(width, height) {
                            windows_changed(width, height);
                        }
                    }
                }
                // 105 `scene lift [index u8]`, or alone for none: the scene circle composed in front of the deck's overlay (the map's drop targets) while it stands, every other circle behind the overlay as before (docs/PUCK-LAYERS.md "The lifted circle"; owner, 2026-12-23: "whatever is currently being moved on the top so that we can show it over the drop targets"). Of the frames that follow; a new scene (op 12) ends it, its indices being the old scene's.
                Some(105) => {
                    unsafe {
                        LAST_FRAME.1 = 0;
                        LAST_FRAME_CLEARED.store(105, Ordering::Relaxed);
                        SCENE_GEN = SCENE_GEN.wrapping_add(1);
                        GEN_OP = 6;
                        // The circle that changed hands shows other pixels where it meets the overlay with its entry as it was, so no stamp says it: the next scene owes every circle where it is (`DECK_SEEN_OK`), once.
                        DECK_SEEN_OK = false;
                        // WHY the test: an index past the scene's circles names none (the map's, from outside this process), and is refused, not kept.
                        match m.get(1) {
                            Some(&i) if (i as usize) < SCENE_N => SCENE_LIFT = Some(i),
                            Some(_) => out[0] = 1,
                            None => SCENE_LIFT = None,
                        }
                    }
                }
                Some(17) if m.len() >= 12 => {
                    unsafe {
                        LAST_FRAME.1 = 0;
                        LAST_FRAME_CLEARED.store(17, Ordering::Relaxed);
                        SCENE_GEN = SCENE_GEN.wrapping_add(1);
                        GEN_OP = 6;
                    }
                    let i = m[1] as usize;
                    if i < unsafe { SCENE_N } {
                        let i32le = |k: usize| i32::from_le_bytes([m[k], m[k + 1], m[k + 2], m[k + 3]]);
                        unsafe {
                            SCENE[i].x = i32le(2);
                            SCENE[i].y = i32le(6);
                            SCENE[i].r = u16::from_le_bytes([m[10], m[11]]);
                            // The place's 256ths of a world unit; a move without them is on the whole unit.
                            (SCENE[i].fx, SCENE[i].fy) = if m.len() >= 18 { (m[16], m[17]) } else { (0, 0) };
                            // The radius's 256ths the same way.
                            SCENE[i].fr = if m.len() >= 19 { m[18] } else { 0 };
                            if m.len() >= 16 {
                                SCENE[i].c = i16::from_le_bytes([m[12], m[13]]);
                                SCENE[i].s = i16::from_le_bytes([m[14], m[15]]);
                            }
                        }
                    } else {
                        out[0] = 1;
                    }
                }
                // 30 `capture`: the frame as it is composed for the panel (windows, the corners, the glass) but in working values, before the panel's table and dither, into a surface no window holds; replies its physical address as text, `G#…` (tools/screencap reads it; the reply holds 16 bytes). With no window up the canvas is the screen: replies `canvas`.
                // 42 `wallpaper` [seed 32]: a person attested (the attest screen sends their wallpaper seed, which the display no longer needs: wallgen has it from the kernel and draws it on the GPU). Their own wallpaper if they set one (`map.wallpaper`, in their space, readable now), else the one made from the seed and kept on this device (payloads/wallgen; owner, 2026-11-07: not drawn again at every attest); else none until wallgen has made it (op 44). Replies 0, or 1 with no wallpaper buffer.
                Some(42) if m.len() >= 33 => {
                    if unsafe { WALL_BUF } == 0 {
                        out[0] = 1;
                    } else {
                        unsafe { ATTEST_T = (now(), 0) };
                        // Read by the loader (`wall_loader`) and answered now: the deck does not wait for it (owner, 2026-11-08).
                        wall_load(false);
                        // The load starts at the next pass's top (`wall_step`), which the bell brings at once: without it the loop slept until its next deadline, and the read began 161 ms after the attest (2026-11-12, the 8a).
                        ring_bell();
                    }
                }
                // 44 `wallpaper kept`: wallgen has made the person's wallpaper on the GPU and kept it on this device (`map.wallpaper.made`): read by the loader and shown, unless their own is up. A read already under way (op 42's, which may have found nothing yet) gives way to this one.
                Some(44) => {
                    if unsafe { WALL_BUF != 0 && !(WALL_ON && WALL_OWN) } {
                        wall_load(true);
                        // Started at the next pass's top, at once (as op 42's).
                        ring_bell();
                    }
                }
                // 32 `wallpaper state` (2026-11-10, the Pro's wallpaper gone with no line to say why): out[1] bits, 0 a buffer, 1 shown, 2 a load under way, 3 the person's own shown, 5 a load wanted; logged the same. (Bits 3 and 4 were the display's own drawing job and its waiting seed until 2026-11-11, when the wallpaper went to the GPU.)
                Some(32) => {
                    let s = unsafe { (WALL_BUF != 0) as u8 | (WALL_ON as u8) << 1 | (LOADING as u8) << 2 | ((WALL_ON && WALL_OWN) as u8) << 3 | ((LOAD_WANTED != 0) as u8) << 5 };
                    out[1] = s;
                    len = 2;
                    let mut l = Log { grants, buf: [0; 256], n: 0 };
                    l.s(b"display: wallpaper state ");
                    l.hex(s as u32);
                    l.s(b"\n");
                    l.flush();
                }
                Some(30) => {
                    // The capture reads the canvas as the screen: the ring's offset undone first (`canvas_home`, which takes the plane image as its scratch before the capture does).
                    canvas_home(pixels, width, height, true);
                    // Into the plane image's buffer (`PLANE`): a flight's plane image is made again at its next flight.
                    if let Some(f) = unsafe { (*(&raw mut FLIGHT)).as_mut() } {
                        f.plane = None;
                    }
                    // `[30, 1]`: the glass's mask alone (owner, 2026-11-10, the website's screens: "pull that screen mask for the edges/cam, de premultiply it, apply alpha"): every pixel through `glass_front` with nothing in front but the mask and only white behind it, so with the release look's black mask each pixel's working value is white times the share of the glass that shows there (the edge's and the camera hole's antialiasing exact, as the panel gets them). Whatever is on the screen, an app included.
                    let mask = m.get(1) == Some(&1);
                    // `[30, 2]`: the frame as composed, baked (the panel's codes before the dither, bake.rs), not unbaked: what the glass gets, for comparing looks (COMPOSITOR.md "Baked"). Otherwise the capture is unbaked into working values (`Bake::unbake`), the format tools/screencap reads.
                    let raw = m.get(1) == Some(&2);
                    let unbake = |s: &mut [u64]| {
                        if !raw {
                            let mut to_p = alloc::vec![0f32; 1 << 16];
                            let mut to_v = alloc::vec![0u16; UNBAKE_V + 1];
                            let b = bake::now();
                            b.unbake_tables(&mut to_p, &mut to_v);
                            b.unbake_with(s, &to_p, &to_v);
                        }
                    };
                    let text: alloc::string::String = match unsafe { APP }.is_some() && !mask {
                        // The deck: each row as the glass gets it (the edge, then the console, then the canvas), in working values, into the free surface.
                        false => {
                            let s = plane_image(width, height);
                            // The scene as the GPU composes it for the glass, every circle it samples from a buffer among it (the pucks' squares, sized.rs: none of those is in the canvas), by the deck's own kernel into the capture, a band of rows a job (`scene_capture`). Without it (no GPU side, a flight's frame, the mask alone) the rows are made from the canvas below, as they were.
                            let from_gpu = !mask && scene_capture(pixels, width, height, s);
                            let rows = unsafe { core::slice::from_raw_parts(GLASS_ROWS as *const GlassRow, height + 1) };
                            for y in 0..height {
                                let g = &rows[y];
                                let plan = unsafe { core::slice::from_raw_parts(GLASS_PX as *const (u16, u16, u16, u16), rows[y + 1].first as usize) };
                                let edge_px = &plan[g.first as usize..];
                                if mask {
                                    // White at Q14 in each of R, G and B: the mask's compose is linear (`glass_front`, `under_pm`), so this is the glass's share of white exactly, and it is not unbaked (the release look's mask is black, nothing baked in it).
                                    const WHITE: u64 = 16384 | 16384 << 16 | 16384 << 32;
                                    for x in 0..width {
                                        s[y * width + x] = glass_front(x, g, edge_px, CLEAR, WHITE);
                                    }
                                    continue;
                                }
                                let ((cl, cr), bw) = bar_line(y, width, height);
                                if from_gpu {
                                    // The scene is in the capture already: the bars and the glass's edge over it, as the deck's kernel's front does.
                                    for x in 0..width {
                                        let c = if x >= cl && x < cr { bw[x] } else { CLEAR };
                                        s[y * width + x] = glass_front(x, g, edge_px, c, s[y * width + x] & ((1 << 48) - 1));
                                    }
                                    continue;
                                }
                                for x in 0..width {
                                    let c = if x >= cl && x < cr { bw[x] } else { CLEAR };
                                    // The canvas with the wallpaper under it, as the deck's compose puts it.
                                    // A scrolled page's ring in front of the canvas on its rows, read at the scroll (`ring_frame`), as the deck's kernel reads it.
                                    let mut under_px = pixels[y * width + x];
                                    if let (true, Some((y0, y1, sc))) = unsafe { (REGION_ON, PAGE_RING) } {
                                        if (y as i32) >= y0 && (y as i32) < y1 {
                                            let row = y0 + (y as i32 - y0 + sc).rem_euclid(y1 - y0);
                                            under_px = draw::under(unsafe { *(RING_BUF as *const u64).add(row as usize * width + x) }, under_px);
                                        }
                                    }
                                    let canvas = if unsafe { REGION_ON } {
                                        draw::under(unsafe { *(PAGE_BUF as *const u64).add(y * width + x) }, under_px)
                                    } else if over_up() {
                                        // The deck's overlay (`over_frame`) in front of the canvas, as the deck's kernel reads it.
                                        draw::under(unsafe { *(RING_BUF as *const u64).add(y * width + x) }, under_px)
                                    } else {
                                        under_px
                                    };
                                    let scene = if unsafe { WALL_ON } { draw::under(canvas, unsafe { *(WALL_BUF as *const u64).add(y * width + x) }) } else { canvas };
                                    s[y * width + x] = glass_front(x, g, edge_px, c, scene & ((1 << 48) - 1));
                                }
                            }
                            if !mask {
                                unbake(s);
                            }
                            alloc::format!("G#{:X}\n", s.as_ptr() as usize)
                        }
                        true => {
                            let s = plane_image(width, height);
                            // The frame as the GPU composes it for the glass, before its present (`frame_capture`): the windows, the card and the front, by the windows' own kernel. Where that kernel does not take the frame (a layered window, a blend mode, more windows than it folds, no GPU side) the rows are the cores', as that frame's are on the glass.
                            if !frame_capture(width, height, s) {
                                unsafe { CAPTURE = s.as_mut_ptr() as usize };
                                let _ = publish_app(draw::Rect::full(width, height), &tabs, 0, width, height, hit::Write::Nothing);
                                unsafe { CAPTURE = 0 };
                            }
                            unbake(s);
                            alloc::format!("G#{:X}\n", s.as_ptr() as usize)
                        }
                    };
                    let b = text.as_bytes();
                    let n = b.len().min(out.len());
                    out[..n].copy_from_slice(&b[..n]);
                    len = n;
                }
                // 31 `panel off` (development: the bench for state B, DISPLAY-DESIGN.md §8): display off, sleep in, the 100 ms the panel needs, then its rails and reset through the `panel` switch; the screen stays dark until a display server starts and powers it up again (`diag "restart display"`). Replies 0, or 1 if the switch refused.
                Some(31) if option_env!("FERROS_PRODUCTION").is_none() && !kept => {
                    dsi_lock();
                    let _ = dsi.dcs(&[0x28]);
                    let _ = dsi.dcs(&[0x10]);
                    dsi_unlock();
                    ferros_sys::sleep_until(now() + freq() / 10);
                    out[0] = !ferros_sys::power(cap(grants, S_PANEL_POWER), false) as u8;
                    len = 1;
                }
                // 53 `[53, row u16]` (49, first chosen, is the radio op: 2026-11-08 the bar never moved): the glass's own columns on that row, first and last visible (the mask's columns, the edge's hairline inside them), u16 each; for a client that lays itself out on the glass the eye sees (honeycomb's bar, owner 2026-11-08: "go off center intersect of squircle for divisions").
                Some(53) if m.len() >= 3 => {
                    let y = u16::from_le_bytes([m[1], m[2]]) as usize;
                    // WHY the bounds: the row is the client's.
                    if y < height {
                        let row = unsafe { &*(GLASS_ROWS as *const GlassRow).add(y) };
                        out[0..2].copy_from_slice(&row.mask_l.to_le_bytes());
                        out[2..4].copy_from_slice(&row.mask_r.to_le_bytes());
                        len = 4;
                    } else {
                        out[0] = 1;
                    }
                }
                Some(5) => {
                    out[0..2].copy_from_slice(&(width as u16).to_le_bytes());
                    out[2..4].copy_from_slice(&(height as u16).to_le_bytes());
                    out[4..8].copy_from_slice(&(frames as u32).to_le_bytes());
                    out[8..12].copy_from_slice(&((now() / freq()) as u32).to_le_bytes());
                    out[12] = app_live() as u8;
                    len = 13;
                }
                // The panel, through DSIM: every write bracketed by the hk3 level-2 unlock/lock as the stock driver does.
                Some(6) if m.len() >= 3 => {
                    let dbv = u16::from_le_bytes([m[1], m[2]]).min(4095);
                    let r = dsi.dcs(&[0xF0, 0x5A, 0x5A]).and_then(|_| dsi.dcs(&[0x51, (dbv >> 8) as u8, dbv as u8])).and_then(|_| dsi.dcs(&[0xF0, 0xA5, 0xA5]));
                    out[0] = r.is_err() as u8 * 3;
                }
                // akita's refresh (owner, 2026-11-08: "Let's do some power checks and bringup checks"): `[7, fps, rate byte]`, AK3B's frequency select as Google's ak3b_change_frequency sends it (test key on, `60 <byte> 00`, TE select `B9 31` at 120 else `B9 30`, `F7 0F` frequency update, test key off), then DSIM's TE timers for fps. The byte is the panel's: G#00 HS120, G#08 HS60, G#18 NS60; any other is a probe (docs/AK3B.md), read back by the frame starts a second the server logs.
                Some(7) if m.len() >= 3 && akita => {
                    let fps = m[1] as u32;
                    let te = if fps == 120 { 0x31 } else { 0x30 };
                    let script = [0x39, 3, 0xF0, 0x5A, 0x5A, 0, 0x39, 3, 0x60, m[2], 0x00, 0, 0x15, 2, 0xB9, te, 0, 0x15, 2, 0xF7, 0x0F, 0, 0x39, 3, 0xF0, 0xA5, 0xA5, 0];
                    let (_, fail) = dsi.sequence(&script);
                    // WHY the guard: fps is the host's; the TE timers divide by it.
                    if fps != 0 {
                        dsi.set_cmd_te(fps, hs_mbps, width as u32);
                    }
                    log.s(alloc::format!("display: akita refresh: 60 {:02X} 00, TE select {:02X}, DSIM timers for {} Hz{}\n", m[2], te, fps, if fail.is_some() { ", a packet failed" } else { "" }).as_bytes());
                    out[0] = fail.is_some() as u8 * 3;
                }
                // 7 and 8 are HK3's scripts: refused on akita (`_`).
                Some(7) if m.len() >= 2 && !kept => {
                    let (script, fps) = match m[1] {
                        60 => (ferros_dsi::hk3::REFRESH_60, 60),
                        120 => (ferros_dsi::hk3::REFRESH_120, 120),
                        _ => (&[][..], 0),
                    };
                    if fps == 0 {
                        out[0] = 1;
                    } else {
                        let (_, fail) = dsi.sequence(script);
                        dsi.set_cmd_te(fps, hs_mbps, width as u32);
                        if fail.is_none() {
                            PANEL_HZ.store(fps, Ordering::Release);
                            PANEL_FLOOR.store(0, Ordering::Release);
                            // TE2 as the state wants it (REFRESH_60 ends with the fixed form; a manual rate is changeable).
                            te2(&dsi);
                        }
                        out[0] = fail.is_some() as u8 * 3;
                    }
                }
                // 7 alone: the panel's rate as last set, for the map's pacing.
                Some(7) if m.len() == 1 => {
                    out[0] = PANEL_HZ.load(Ordering::Acquire) as u8;
                    len = 1;
                }
                Some(8) if m.len() >= 2 && !kept => {
                    let script = match m[1] {
                        30 => Some(ferros_dsi::hk3::IDLE_30),
                        10 => Some(ferros_dsi::hk3::IDLE_10),
                        1 => Some(ferros_dsi::hk3::IDLE_1),
                        0 => Some(ferros_dsi::hk3::IDLE_EXIT),
                        _ => None,
                    };
                    match script {
                        Some(sc) => {
                            let fail = dsi.sequence(sc).1;
                            if fail.is_none() {
                                // IDLE_EXIT (0) is a manual rate; the IDLE scripts end with TE2 as `te2` chooses it for their floor.
                                PANEL_FLOOR.store(m[1] as u32, Ordering::Release);
                                // TE2 as the floor wants it (IDLE_30 ends with the fixed form, which Google sends only under 30 Hz).
                                te2(&dsi);
                            }
                            out[0] = fail.is_some() as u8 * 3;
                        }
                        None => out[0] = 1,
                    }
                }
                Some(9) if m.len() >= 2 => {
                    out[0] = dsi.dcs(&m[1..]).is_err() as u8 * 3;
                }
                Some(11) => {
                    // The arithmetic the card is built from, logged (2026-10-17: a card came out all code 0 once; a NaN cast is 0).
                    let probe = |l: f32| {
                        let v = tanh(sqrt(l));
                        (v, panel_code(v * v))
                    };
                    let (v0, c0) = probe(1.0 / 64.0);
                    let (v1, c1) = probe(1.0);
                    let (v2, c2) = probe(9.6);
                    log.s(b"display: testcard tanh(sqrt L) at L=1/64,1,9.6: ");
                    for v in [v0, v1, v2] {
                        log.dec((v * 1000.0) as u64);
                        log.s(b"/1000 ");
                    }
                    log.s(b"codes ");
                    for c in [c0, c1, c2] {
                        log.dec(c as u64);
                        log.s(b" ");
                    }
                    log.s(b"libm sqrtf(4)*1000=");
                    log.dec((libm::sqrtf(4.0) * 1000.0) as u64);
                    log.s(b" fsqrt(4)*1000=");
                    log.dec((fsqrt_probe(4.0) * 1000.0) as u64);
                    log.s(b" newton sqrt(4)*1000=");
                    log.dec((sqrt(4.0) * 1000.0) as u64);
                    log.s(b" libm tanhf(1)*1000=");
                    log.dec((libm::tanhf(1.0) * 1000.0) as u64);
                    log.s(b"\n");
                    log.flush();
                    testcard(pixels, width, height);
                    unsafe { CANVAS_CAM = None };
                    // The finished frame to the framebuffer: reads from cache, writes combined.
                    if ten && unsafe { TEMPORAL } { publish_next(pixels, width, height, &tabs, draw::Rect::full(width, height)) } else if ten { publish10(pixels, screen, width, &tabs) } else { publish(pixels, screen) }
                    ferros_sys::dma_barrier();
                    pipe.program_layer(win, layer_fb(fb), width as u32, height as u32);
                    let (moved, _) = pipe.present(win);
                    frames += 1;
                        FRAMES.store(frames, Ordering::Relaxed);
                    client_owned = true;
                    unsafe { CLIENT_DREW = true };
                    out[1] = moved as u8;
                    len = 2;
                }
                // akita's panel by hand (2026-11-10, the gradient after a wake): `[26]` its state logged (ak3b_state), `[26, 1]` Google's wake set sent first (ak3b_wake). out[1] 1 when every packet of the wake set went.
                Some(26) if akita => {
                    let mut l = Log { grants, buf: [0; 256], n: 0 };
                    dsi_lock();
                    if m.get(1) == Some(&1) {
                        let (_, _, hbm, _) = brightness(ferros_sys::pref(ferros_sys::PREF_BRIGHTNESS));
                        out[1] = ak3b_wake(&dsi, hbm) as u8;
                        l.s(b"display: AK3B after Google's wake set");
                    } else {
                        l.s(b"display: AK3B now");
                    }
                    ak3b_state(&dsi, &mut l);
                    dsi_unlock();
                    l.flush();
                    len = 2;
                }
                Some(10) if m.len() >= 3 => {
                    let n = (m[2] as usize).clamp(1, 15);
                    let _ = dsi.dcs(&[0xF0, 0x5A, 0x5A]);
                    match dsi.read(m[1], &mut out[1..1 + n]) {
                        Ok(k) => len = 1 + k,
                        Err(_) => out[0] = 3,
                    }
                    let _ = dsi.dcs(&[0xF0, 0xA5, 0xA5]);
                }
                _ => out[0] = 1,
            }
            len
        };
        // A pass of this loop that runs long holds every client up (touch reads wait for the core): timed, and logged when over 30 ms with its parts.
        let t_pass = now();
        let mut calls_us = 0u64;
        // Where a long pass went (measuring, owner 2026-11-07: "why is the UI stupidly slow"): everything before the wallpaper's step (the pucks' boxes between frames, windows), the wallpaper's step, the bars drawn and published.
        let mut stage_us = [0u64; 3];
        let mut ncalls = 0u32;
        // Which ops the pass ran (a batch by its first), and the surfaces its shows (op 22) were on, bit k surface k (`diag arcs` names their owners): who a long pass waited on (2026-11-12, "long pass 4747 ms: 285 calls" with no caller named).
        let mut pass_ops = [0u16; 1 << 7];
        let mut shows_on = 0u32;
        // A clock on the screen, spatial dither only (no flips): a new second, the last plain frame drawn again, as if the map had sent it (the clock reads the time as it draws).
        // The last frame again: a camera op, or each op of a batch in order.
        let mut replay = |handle: &mut dyn FnMut(&[u8], &mut [u8; 16]) -> usize| {
            // Copied out first (`replay_room`): an op it runs may empty or rewrite the last frame.
            let (b, n) = unsafe { *(&raw const LAST_FRAME) };
            if !replay_room.fit(n) {
                return;
            }
            replay_room.get_mut(n).copy_from_slice(b.get(n));
            let m = replay_room.get(n);
            let mut out = [0u8; 16];
            if m.first() == Some(&15) {
                let mut at = 1usize;
                while at + 2 <= m.len() {
                    let l = u16::from_le_bytes([m[at], m[at + 1]]) as usize;
                    if at + 2 + l > m.len() {
                        break;
                    }
                    let _ = handle(&m[at + 2..at + 2 + l], &mut out);
                    at += 2 + l;
                }
            } else if !m.is_empty() {
                let _ = handle(m, &mut out);
            }
        };
        // The pucks (puck.rs): an app in front hides every puck's circle and the deck coming back shows them (`covered`); a binding, a puck gone or, without the flips, a new square (`due`): the deck's last frame drawn again, the pucks' sprites keyed afresh. Only when the deck is what shows; under an app the next frame of the deck draws them.
        let app_up = unsafe { (*(&raw const APP)).is_some() };
        puck::covered(app_up || screen_off);
        // Circles left to the GPU when it no longer composes them: the deck drawn again with them on their icons (puck.rs `check`).
        sized::check(gpu::arrows());
        puck::check(gpu::arrows(), "the GPU no longer composes the deck (op 86 off, the service not ready, or a failed job with circles)");
        // With the temporal flips a new square is drawn into each phase at its flip, the puck's box alone (below, `puck::phase_due`); without them only a whole redraw carries it.
        let flips = unsafe { TEMPORAL } && ferros_sys::pref(ferros_sys::PREF_DITHER) == 0;
        let puck_due = puck::due(!flips);
        // The open page's orbs changed (a newer square, one gone): their rectangle owed to every phase, composed again by the fill below from the table as it now stands. Cut to the glass, as every owed rectangle is.
        let orbs_owed = puck::orbs_owed().clip(width, height);
        if !orbs_owed.is_empty() {
            for d in unsafe { (*(&raw mut PHASE_DIRTY)).iter_mut() } {
                *d = d.union(orbs_owed);
            }
        }
        // A puck drag measured, down to lift (owner, 2026-12-09: "when the finger is down, it should run at 120, not 10"): one line kept in the flash log at the lift, so a production device, which keeps no console, says what rate a drag ran at (read with `ferros-bridge log kept`). A line a gesture, never a line a frame.
        let fingered = puck::fingered();
        match (drag_measure, fingered) {
            (None, true) => {
                unsafe { DRAG_BOX = [0; 2] };
                unsafe { DRAG_FLIP = [0; 5] };
                drag_measure = Some((now(), FRAMES.load(Ordering::Relaxed)));
            }
            (Some((t0, f0)), false) => {
                drag_measure = None;
                let us = crate::us_since(t0);
                let n = FRAMES.load(Ordering::Relaxed) - f0;
                let (nb, bus) = unsafe { (DRAG_BOX[0], DRAG_BOX[1]) };
                // WHY the tests: a drag with no time or no boxes has no rate or average to say (and would divide by zero).
                let rate = if us > 0 { n * 1_000_000 / us } else { 0 };
                let each = if nb > 0 { bus / nb } else { 0 };
                ferros_sys::console_flash(grants, alloc::format!("display: a puck drag, A#{n} frames shown in A#{} ms, A#{rate} a second; A#{nb} puck boxes, A#{each} us each\n", us / 1000).as_bytes());
                // The circles' flips on the GPU in the same gesture (docs/PUCK-LAYERS.md "What is measured"): the flips that published a new square, their jobs, each job's GPU µs and pixels, and the render thread's own µs a flip.
                let [flips, jobs, gus, px, cus] = unsafe { DRAG_FLIP };
                if flips > 0 {
                    // WHY the test: as above, a gesture whose flips' jobs all failed counted none, and has no average.
                    let (g, p) = if jobs > 0 { (gus / jobs, px / jobs / 1000) } else { (0, 0) };
                    ferros_sys::console_flash(grants, alloc::format!("display: puck flips, A#{n} shown in A#{} ms, A#{rate} a second; A#{jobs} jobs, A#{g} us GPU a job, A#{p} kpx a job; render thread A#{} us a flip\n", us / 1000, cus / flips).as_bytes());
                }
            }
            _ => {}
        }
        // A scaling measured (the owner, 2026-12-09, on a puck that lags a zoom: "I'd keep render stats fo sho"): from the first frame that shows a circle at a size its square was not drawn at (resampled) to the first that shows none, one line kept in the flash log: the frames shown, how many squares the pucks answered with and how long each took (from the frame that first stretched it to the square taken, a hold for its stamp included, docs/PUCK-LAYERS.md "A square's frames"), and how far a square was shrunk or stretched at most. A line a scaling, never a line a frame.
        let stretched = puck::stretched();
        match (scale_measure, stretched) {
            (None, true) => {
                scale_measure = Some((now(), FRAMES.load(Ordering::Relaxed)));
            }
            (Some((t0, f0)), false) => {
                scale_measure = None;
                let us = crate::us_since(t0);
                let n = FRAMES.load(Ordering::Relaxed) - f0;
                let [answers, sum, most, shrunk, grown] = puck::scale_stats();
                // WHY the test: a scaling that ended with no square taken (its circles went back to their squares' sizes) has no average.
                let each = if answers > 0 { sum / answers / 1000 } else { 0 };
                ferros_sys::console_flash(grants, alloc::format!("display: pucks scaled, A#{n} frames shown resampled in A#{} ms; A#{answers} squares answered, A#{each} ms each, A#{} ms the longest; a square shrunk to A#{shrunk} and stretched to A#{grown} 256ths of its side at most\n", us / 1000, most / 1000).as_bytes());
            }
            _ => {}
        }
        // A flight's images up (op 45 took one, COMPOSITOR.md "The flight, prerendered"): its frames hold every phase until a frame that is not one ends it, and that frame draws every puck's newest square whole; a replay now would end the flight under the map (a whole frame) or publish into its phases what it does not show (a box), so neither runs.
        let flying = unsafe { (*(&raw const FLIGHT)).is_some() };
        // The last frame, or when the glows or the scene have come since and emptied it, the last plain deck frame (`LAST_DECK`), drawn with the scene and glows as they are now.
        // Measuring (2026-12-14, a pack's two passes of 32 ms with 14 ms of them here): the deck's last frame drawn again, and the pucks' boxes, each by itself in the long pass's line.
        let t_again = now();
        // Who asked (puck.rs `WHY`), taken whether or not the frame is drawn again, so a cause is of the pass it was asked in; and the frame's own parts when it was (`PHASE_US`: the scene, the publish, the wait for the frame before).
        let again_why = puck::asked();
        let mut again_parts = [0u64; 3];
        let mut again_ran = false;
        if puck_due && !screen_off && !app_up && !flying {
            if unsafe { LAST_FRAME.1 == 0 && LAST_DECK.1 > 0 } {
                unsafe { keep_frame(&mut *(&raw mut LAST_FRAME), { LAST_DECK.0 }.get(LAST_DECK.1)) };
            }
            if unsafe { LAST_FRAME.1 > 0 } {
                puck::count(3);
                for k in 0..puck::WHY.len() {
                    unsafe { AGAIN_BY[k] += (again_why >> k) & 1 };
                }
                unsafe { PHASE_US = [0; 4] };
                unsafe { REPLAYING = true };
                replay(&mut handle);
                unsafe { REPLAYING = false };
                again_ran = true;
                again_parts = unsafe { [PHASE_US[0], PHASE_US[2], PHASE_US[3]] };
                // A whole frame: every phase gets every puck's newest square as it is published.
                puck::phase_drew(0, true);
            }
        }
        let again_us = crate::us_since(t_again);
        let t_boxes = now();
        // A flip due this pass: the phase it will show is published and its time has come.
        // Its time has come, or a puck under a finger (or in the motion one started) has a new square: then at once, so a dragged puck runs at the panel's rate, its box drawn into the phase below before the flip shows it (`puck::quick`).
        let flip_due = unsafe { CLIENT_DREW && TEMPORAL } && !screen_off && ferros_sys::pref(ferros_sys::PREF_DITHER) == 0 && unsafe { PHASE_DIRTY[(CUR_PHASE + 1) % PHASES].is_empty() } && (now() >= next_flip || puck::quick());
        // The pucks between frames (puck.rs): when this pass will flip, each puck whose newest square the phase about to show does not hold yet is drawn again there, its box alone (`draw::CLIP`, `CLIP_PHASE`), so a square costs its own circle's pixels, not the deck's (the 8a, 2026-11-18: a whole redraw per square was 35 to 46 ms of scene and 34 to 41 ms of publish at about ten squares a second).
        if flip_due && !screen_off && !flying && unsafe { (*(&raw const APP)).is_none() } {
            if unsafe { LAST_FRAME.1 == 0 && LAST_DECK.1 > 0 } {
                unsafe { keep_frame(&mut *(&raw mut LAST_FRAME), { LAST_DECK.0 }.get(LAST_DECK.1)) };
            }
            if unsafe { LAST_FRAME.1 > 0 } {
                let k = unsafe { (CUR_PHASE + 1) % PHASES };
                let mut boxes = [(0usize, draw::Rect::EMPTY); puck::N];
                let nb = puck::phase_due(k, width, height, &mut boxes);
                let t_box = now();
                // The circles the GPU composes (docs/PUCK-LAYERS.md): each new square one deck job over its circle's box into this phase, read straight from the puck's memory by the arrow table; nothing drawn on the CPU.
                let arrow_flip = boxes[..nb].iter().any(|&(j, c)| !c.is_empty() && puck::is_arrow(j));
                if arrow_flip {
                    gpu::FLIP.store(true, Ordering::Relaxed);
                    let _ = gpu::flip_stats();
                }
                // Only the circles the GPU composes: a circle it does not shows its icon, which a new square does not change (2026-12-13; until then its box was drawn again on the CPU from the last frame, or published from the canvas).
                for &(j, _) in boxes[..nb].iter().filter(|(j, c)| !c.is_empty() && puck::is_arrow(*j)) {
                    puck::count(4);
                    if let Some((sx, sy, sd)) = puck::arrow_square(j) {
                        // SAFETY: as below: the canvas, the display's own, only read.
                        let canvas = unsafe { core::slice::from_raw_parts(back as *const Px, width * height) };
                        // The circle alone: the job over its square (no margin: the ring lies inside it), writing only inside the circle.
                        publish10x4(canvas, width, height, &tabs, 1 << k, draw::Rect { x0: sx, y0: sy, x1: sx + sd, y1: sy + sd }, Some((sx, sy, sd)));
                        continue;
                    }
                }
                if arrow_flip {
                    gpu::FLIP.store(false, Ordering::Relaxed);
                    let (jobs, gus, px, cus) = gpu::flip_stats();
                    unsafe {
                        for (q, v) in [1, jobs, gus, px, cus].into_iter().enumerate() {
                            DRAG_FLIP[q] += v;
                            FLIP_SUM[q] += v;
                        }
                    }
                }
                if nb > 0 {
                    puck::phase_drew(k, false);
                    let us = crate::us_since(t_box);
                    puck::count_us(us);
                    unsafe {
                        BOX_PASS[0] += 1;
                        BOX_PASS[1] += us;
                        BOX_PASS[2] = BOX_PASS[2].max(us);
                    }
                }
            }
        }
        let boxes_us = crate::us_since(t_boxes);
        // The heaps' high water, said when one passed a new MiB (`heap_water`).
        heap_water(&mut tlog);
        // The hit map's development view switched (op 58): its phase owes the whole screen.
        hit::view_step(width, height);
        // The fade view switched (op 101): going off, every phase owes the whole screen.
        hit::fade_step(width, height);
        // Windows whose process ended (the kernel cleared or renewed its surface's generation, `live_gen`; `reaper` wakes this pass when it does): gone, and what was behind them shows; the last one gone, the map has the glass again. Then the corners' clock, once a minute while windows are up, into every phase over its corner.
        unsafe {
            let mut gone = false;
            for sk in 0..SURFACES {
                if let Some(w) = WINS[sk] {
                    if live_gen(sk) != w.generation {
                        WINS[sk] = None;
                        gone = true;
                        let mut l = Log { grants, buf: [0; 256], n: 0 };
                        l.s(b"display: the window on surface ");
                        l.dec(sk as u64);
                        l.s(b" dropped: its process ended\n");
                        l.flush();
                    }
                }
            }
            // Apps that re-attached from an earlier display (events.rs `watch`) heard they are behind: a window one already made here by a show goes behind too, so the glass and the app agree until the deck brings it to the front (op 59).
            let reattached = events::reattached();
            for sk in (0..SURFACES).filter(|&sk| reattached >> sk & 1 == 1) {
                if let Some(w) = (*(&raw mut WINS))[sk].as_mut().filter(|w| !w.back) {
                    w.back = true;
                    gone = true;
                }
            }
            if gone {
                // The idle fill republishes every phase within an eighth of a second of the last window op.
                windows_changed(width, height);
            }
            stage_us[0] = crate::us_since(t_pass);
            // The person's wallpaper: its job started, shown and finished from here (`wall_step`); its threads do the drawing.
            let t_w = now();
            wall_step(grants, width, height);
            stage_us[1] = crate::us_since(t_w);
            let t_bars = now();
            // The bars on every screen (in front of the deck and of every app), drawn by their worker, never here (COMPOSITOR.md, step 1): nudged on every pass to look at what they show; when it has drawn, their buffers swap here, at a pass's top where no publish is reading, and only the rectangles that changed go into every phase.
            let changed = if CON_READY.load(Ordering::Acquire) != 0 {
                let (w, s) = (BAR_W, BAR_SPAN);
                BAR_W = BAR_W_BACK;
                BAR_SPAN = BAR_SPAN_BACK;
                BAR_W_BACK = w;
                BAR_SPAN_BACK = s;
                // The privacy indicators' columns go with the bars (`bar_line` gives them in full screen).
                indicators::swap();
                let mut r = CON_RECT;
                // The front layer the GPU composes under (gpu.rs) made again on those rows.
                gpu::bars_changed(r);
                // Whether the bars now on the screen hold any of the quick row (a screencap it asked for waits until they hold none).
                quick::EMPTY_FRONT = quick::EMPTY_BACK.load(Ordering::Acquire);
                // The hit map's share of the bars with them; the whole map again when the row came or went (everything inside the app's circle changed hands).
                hit::bars_swap(width, height);
                // A step of the quick row's slide, for its line at the arm (`slide_shown`).
                bars_step = (*(&raw mut CON_STEP)).take().map(|s| (s, 0));
                CON_READY.store(0, Ordering::Release);
                attest_mark(grants, 4, b"console frame taken");
                r
            } else {
                [draw::Rect::EMPTY; 2]
            };
            // The nudge after the swap, so the worker's look comes with its back buffers free: a step op 56 sent while the last result waited here was dropped by the worker (it only draws once the last is taken) and shown a step late, two halvings at once (2026-11-11). Now it makes the next step while this pass publishes the last.
            CON_NUDGE.fetch_add(1, Ordering::Release);
            ferros_sys::wake(&CON_NUDGE, 1);
            for r in changed {
                if r.is_empty() {
                    continue;
                }
                if { APP }.is_some() {
                    // Every phase in one pass of the rows: composed and coded once, dithered four times (`publish_app_mask`).
                    // A frame the GPU did not compose: every phase owes the bars' rows.
                    if !publish_app_mask(r, &tabs, (1 << PHASES) - 1, width, height, hit::Write::Rows) {
                        for k in 0..PHASES {
                            PHASE_DIRTY[k] = PHASE_DIRTY[k].union(r);
                        }
                    }
                } else {
                    // The deck: the canvas by its address (`pixels` is held by the request handler's closure here).
                    let canvas = core::slice::from_raw_parts(back as *const Px, width * height);
                    publish10x4(canvas, width, height, &tabs, (1 << PHASES) - 1, r, None);
                }
            }
            // The bars changed: on the glass at the next frame, not the next 10 Hz flip (owner, 2026-11-11: "the fps is stupidly bad, especially the console second row slide up/down"; the Pro showed the slide at 10 frames a second, the phases holding each step until a flip sent one). The panel is in command mode: a frame reaches the glass only when one is armed. Every phase holds the change (published into all four above), so the phase on the layer is armed again as it is, as a camera op's frame is, waiting only for the last armed one to have started. A slide's next step comes from the map once this frame has started (its count of shown frames, op 24), so the slide runs at the rate frames are shown.
            // Armed at the pass's end (`bars_present`), where the flip arms.
            bars_present = !changed[0].is_empty() || !changed[1].is_empty();
            stage_us[2] = crate::us_since(t_bars);
            if let Some((_, us)) = bars_step.as_mut() {
                *us = stage_us[2];
            }
        }
        // A screenshot (WINDOWS.md "Screenshot"): the two-finger slide on the helm (op 84), or the quick row's screencap (QUICK.md; op 56 flag bit 1), the latter the pass the bars on the screen hold none of the row, so the row that asked for it is not in it. Taken as op 30 takes one, then kept as the offer (`offer_keep`): the clipboard's one held item until the next replaces it (owner, 2026-11-07: "when we get the clipboard running that's where the screencap will live").
        let quick_shot = quick::CAPTURE.load(Ordering::Acquire) && unsafe { quick::EMPTY_FRONT };
        if quick_shot || SHOT_WANT.swap(false, Ordering::AcqRel) {
            if quick_shot {
                quick::CAPTURE.store(false, Ordering::Release);
            }
            let mut out = [0u8; 16];
            handle(&[30], &mut out);
            let kept = offer_keep(width, height, grants, if quick_shot { b"the quick row" } else { b"the helm's slide" });
            // The helm's slide shows it was taken (owner, 2026-11-22): the degauss, its first step at this pass's end. Not the quick row's screencap (the owner named the slide); a screenshot during a degauss starts it again from its first step, on the new offer.
            if kept && !quick_shot {
                degauss = Some(Degauss::new());
            }
        }
        // The screen for a fleet session (op 94): taken as the screenshot above is, kept in its own frame, and its asker answered.
        if SCREEN_WANT.load(Ordering::Acquire) {
            let mut out = [0u8; 16];
            handle(&[30], &mut out);
            let r = screen_keep(width, height, grants);
            let tok = unsafe { SCREEN_TOK };
            SCREEN_WANT.store(false, Ordering::Release);
            ferros_sys::reply(&tok, &r);
        }
        // Clients first: every request the receive thread has queued, oldest first. The slot is copied out and released before it is run, so the receive thread can refill it meanwhile.
        loop {
            let head = RING_HEAD.load(Ordering::Relaxed);
            if head == RING_TAIL.load(Ordering::Acquire) {
                break;
            }
            let slot = (head % RING as u64) as usize;
            let n = unsafe { RING_LEN[slot] };
            // The request copied into this thread's own room, grown as it needs; refused by the arc, it runs as nothing (an empty request), said on the console.
            let n = if msg.fit(n) {
                n
            } else {
                tlog.s(b"display: a request not run: the arc gave no room to copy it\n");
                tlog.flush();
                0
            };
            msg.get_mut(n).copy_from_slice(unsafe { RING_ROOM[slot].get(n) });
            // Its caller's holdings, for the ops it runs (`not_theirs`); back to none once it has run.
            unsafe { HOLDS = RING_HOLDS[slot] };
            RING_HEAD.store(head + 1, Ordering::Release);
            ferros_sys::wake(&RING_HEAD, 1);
            let m = msg.get(n);
            // The brightness and the white taken before each call (`present_take`): a slider's live writes (SYS_SET_PREF with its live bit, every 32nd of a stop under the finger) reach the next frame the map sends, not the pass's end, which a finger keeps away.
            if ten {
                if let Some(t) = present_take(&mut pst, width, height) {
                    if t.was != t.wm {
                        white_line(grants, &t);
                    }
                    pst.said = pst.said || t.said;
                    pst.phase = unsafe { CUR_PHASE };
                    pst.in_calls += 1;
                    pst.last = Some(t);
                }
            }
            let mut out = [0u8; 16];
            let t_call = now();
            ncalls += 1;
            if let Some(&op) = m.first() {
                // WHY the mask: the op byte is the client's; the table covers every op there is (under 128).
                pass_ops[(op & 127) as usize] += 1;
                if op == 22 && m.len() >= 17 {
                    if let Some(sk) = surface_of(u64::from_le_bytes(m[9..17].try_into().unwrap())) {
                        shows_on |= 1 << sk;
                    }
                    // How long the show waited in the ring, from the receive thread taking it in to this thread taking it out (`SHOW_QUEUE`); and whether it came while this window's last show was still being published (`READ_END`): its present wrote the surface while the display read it (DISPLAY-SCROLL.md knob 2, measured, not closed).
                    unsafe {
                        SHOW_QUEUE[0] += 1;
                        SHOW_QUEUE[1] += t_call - RING_AT[slot];
                        if let Some(sk) = surface_of(u64::from_le_bytes(m[9..17].try_into().unwrap())) {
                            if RING_AT[slot] < READ_END[sk] {
                                SHOW_QUEUE[2] += 1;
                            }
                        }
                    }
                }
            }
            // The time since the last reply: what the client spent between calls (its own work, the scheduler, this loop's own sleep).
            let gap_us = (t_call.wrapping_sub(last_reply) * 1_000_000 / freq()).min(999_999);
            let mut op_us = [0u64; 32];
            let dsi_op = m.first().is_some_and(|&op| (6..=10).contains(&op));
            if dsi_op {
                dsi_lock();
            }
            let len = if m.first() == Some(&45) && m.get(1) == Some(&2) && m.len() >= 38 {
                // A flight between two scenes (op 45's form 2): its header takes the canvas as where it starts, and the image it lands on is the scene at its landing camera, drawn into `PLANE` by that camera op (`FLIGHT_PRE` 2); nothing after the header runs.
                let mut len = handle(&m[..38], &mut out);
                if out[0] == 0 && unsafe { FLIGHT_PRE } == 2 {
                    let mut o = [0u8; 16];
                    len = handle(&m[20..38], &mut o);
                }
                unsafe { FLIGHT_PRE = 0 };
                len
            } else if m.first() == Some(&46) && m.get(21) == Some(&2) && m.len() >= 22 && !flight_free() {
                // A frame of a flight between two scenes with a window in front (a kist's launch flight whose window came before the map heard of it): nothing made, nothing drawn; the glass is the window's.
                out[0] = 3;
                1
            } else if m.first() == Some(&46) && m.get(21) == Some(&2) && m.len() >= 22 {
                // A frame of a flight between two scenes: the image it lands on made again first if the scene or the theme moved since (a glow turned, a circle stowed, a capture took `PLANE`), so a kist starting mid-flight costs one scene, not every frame.
                let theme = ferros_sys::theme::index() as u8;
                let stale = unsafe { (*(&raw const FLIGHT)).and_then(|f| f.land.filter(|_| f.plane.is_none() || f.scene != SCENE_GEN || f.theme != theme)) };
                if let Some(to) = stale {
                    unsafe {
                        if let Some(f) = (*(&raw mut FLIGHT)).as_mut() {
                            (f.plane, f.scene, f.theme) = (Some(to), SCENE_GEN, theme);
                        }
                        FLIGHT_PRE = 2;
                    }
                    let mut o = [0u8; 16];
                    handle(&to, &mut o);
                    unsafe { FLIGHT_PRE = 0 };
                }
                let len = handle(m, &mut out);
                // Still no images (the flight ended under it: a brightness change's replay, an app in front, the canvas written): the frame drawn whole from its camera op, as the map would have drawn it, so the glass never stands still under a flight the display let go.
                if out[0] == 3 {
                    // Its camera op without the keep flag, so it clears what the last frame drew as a frame of its own does; kept as the last frame (and the last deck frame), so a replay between frames draws where the glass now is, not where the flight began.
                    let mut c = [0u8; 18];
                    c.copy_from_slice(&m[1..19]);
                    c[13] = 0;
                    out = [0u8; 16];
                    let len = handle(&c, &mut out);
                    unsafe {
                        keep_frame(&mut *(&raw mut LAST_FRAME), &c);
                        keep_frame(&mut *(&raw mut LAST_DECK), &c);
                    }
                    len
                } else {
                    len
                }
            } else if m.first() == Some(&45) {
                // A flight's start (op 45): its header decides what the ops after it make, and they run as a batch's do; refused, they do not run.
                let mut len = handle(&m[..m.len().min(38)], &mut out);
                if out[0] == 0 {
                    let mut at = 38usize;
                    while at + 2 <= m.len() {
                        let l = u16::from_le_bytes([m[at], m[at + 1]]) as usize;
                        if at + 2 + l > m.len() || matches!(m.get(at + 2), Some(&15) | Some(&45)) {
                            out[0] = 1;
                            break;
                        }
                        let mut o = [0u8; 16];
                        len = handle(&m[at + 2..at + 2 + l], &mut o);
                        at += 2 + l;
                    }
                }
                unsafe { FLIGHT_PRE = 0 };
                len
            } else if m.first() == Some(&15) {
                // A batch: [len u16][op…] after [len u16][op…], run in order; the reply is the last op's, with the first failure's status if any failed.
                let (mut at, mut fail, mut len) = (1usize, 0u8, 1usize);
                while at + 2 <= m.len() {
                    let l = u16::from_le_bytes([m[at], m[at + 1]]) as usize;
                    // A card's op in a batch with a camera op is refused with the rest of that batch: such a batch is kept and run again as the deck's last frame (`replay`), and a card is taken once, by its own batch.
                    if at + 2 + l > m.len() || m.get(at + 2) == Some(&15) || (m.get(at + 2) == Some(&103) && batch_has_camera(m)) {
                        fail = 1;
                        break;
                    }
                    let t_op = now();
                    len = handle(&m[at + 2..at + 2 + l], &mut out);
                    let op = m.get(at + 2).copied().unwrap_or(0) as usize;
                    op_us[op.min(31)] += crate::us_since(t_op);
                    if fail == 0 {
                        fail = out[0];
                    }
                    at += 2 + l;
                }
                out[0] = fail;
                len
            } else {
                handle(m, &mut out)
            };
            // A card's op was in that message: its frame goes out now, with everything its batch drew (`handle`'s 103 end), and its refusal there is the reply's status if nothing before it failed.
            let len = if unsafe { CARD_DUE || CARD_DRAW } {
                let was = out[0];
                let mut o = [0u8; 16];
                handle(&[103, 1], &mut o);
                out[0] = if was != 0 { was } else { o[0] };
                len
            } else {
                len
            };
            unsafe {
                CUR_OP = 0xEE;
                HOLDS = 0;
            }
            if m.first() == Some(&14) || (m.first() == Some(&15) && batch_has_camera(m)) {
                unsafe {
                    keep_frame(&mut *(&raw mut LAST_FRAME), m);
                    // A plain deck frame (no page, no region: its batch opens with `begin`) kept for the pucks as well.
                    if m.first() == Some(&14) || m.get(3) == Some(&1) {
                        keep_frame(&mut *(&raw mut LAST_DECK), m);
                    }
                }
            }
            if dsi_op {
                dsi_unlock();
            }
            // How long a call took, by its first op (a batch by its last), logged when slow and at most every two seconds: the frame budget is the thing to watch.
            let took = crate::us_since(t_call);
            if took > 8_000 && now().wrapping_sub(last_slow_log) > 2 * freq() {
                last_slow_log = now();
                tlog.s(b"display: call op ");
                tlog.dec(m.first().copied().unwrap_or(0) as u64);
                tlog.s(b" (");
                tlog.dec(n as u64);
                tlog.s(b" bytes, ");
                tlog.dec(gap_us / 1000);
                tlog.s(b" ms after the last reply) took ");
                tlog.dec(took / 1000);
                tlog.s(b" ms;");
                for (op, &us) in op_us.iter().enumerate() {
                    if us >= 1000 {
                        tlog.s(b" op ");
                        tlog.dec(op as u64);
                        tlog.s(b" ");
                        tlog.dec(us / 1000);
                        tlog.s(b" ms");
                    }
                }
                // A camera frame's own parts (`PHASE_US`, the last one this call drew), measuring (2026-12-23, komodo: a pack's camera ops of 12 to 28 ms whose line named no part of them): the scene, the publish (the GPU's job, waited for) and the wait for the frame before to have started.
                if op_us[14] >= 1000 {
                    tlog.s(b"; the last camera frame: scene ");
                    tlog.dec(unsafe { PHASE_US[0] });
                    tlog.s(b" us, publish ");
                    tlog.dec(unsafe { PHASE_US[2] });
                    tlog.s(b" us, wait for the frame before ");
                    tlog.dec(unsafe { PHASE_US[3] });
                    tlog.s(b" us");
                }
                // Only when a settle has timed out (until 2026-11-05 the record started at ones and was printed every time, so every slow call read "settle timeout TRIG G#1 SHD G#1 FC G#1 was G#1" when none had).
                if unsafe { SETTLE_TIMEOUT[3] } != 0 {
                    tlog.s(b"; settle timeout TRIG ");
                    tlog.hex(unsafe { SETTLE_TIMEOUT[0] });
                    tlog.s(b" SHD ");
                    tlog.hex(unsafe { SETTLE_TIMEOUT[1] });
                    tlog.s(b" FC ");
                    tlog.hex(unsafe { SETTLE_TIMEOUT[2] });
                    tlog.s(b" was ");
                    tlog.hex(unsafe { SETTLE_TIMEOUT[3] });
                }
                // The first window shown, by part, once.
                if unsafe { OP22_US[4] } != 0 && unsafe { OP22_US[4] } != u64::MAX {
                    for (name, &us) in [b"; first op 22: chrome ".as_slice(), b" ms, layout ", b" ms, settle ", b" ms, publish ", b" ms, whole "].iter().zip(unsafe { OP22_US }.iter()) {
                        tlog.s(name);
                        tlog.dec(us / 1000);
                    }
                    tlog.s(b" ms");
                    tlog.s(b", armed at counter ");
                    tlog.hex(unsafe { OP22_AT });
                    for k in 0..unsafe { FIRST_SHOWS_N } {
                        let (t, op) = unsafe { FIRST_SHOWS[k] };
                        tlog.s(b"; shown at ");
                        tlog.hex(t);
                        tlog.s(b" op ");
                        tlog.hex(op as u32);
                    }
                    tlog.s(b")");
                    unsafe { OP22_US[4] = u64::MAX };
                }
                tlog.s(b"; icons ");
                tlog.dec(unsafe { SCENE_US[0] } / 1000);
                tlog.s(b" ms (drawn; cached: sprites), discs or blits ");
                tlog.dec(unsafe { SCENE_US[1] } / 1000);
                tlog.s(b" ms; publish neon ");
                tlog.dec(unsafe { PUB_TICKS[0] } * 1000 / freq());
                tlog.s(b" ms, copy ");
                tlog.dec(unsafe { PUB_TICKS[1] } * 1000 / freq());
                tlog.s(b" ms, kpx ");
                tlog.dec(unsafe { PUB_TICKS[2] } / 1000);
                tlog.s(b", blocks skipped ");
                tlog.dec(unsafe { PUB_BLOCKS[0] });
                tlog.s(b" empty ");
                tlog.dec(unsafe { PUB_BLOCKS[1] });
                tlog.s(b" drawn ");
                tlog.dec(unsafe { PUB_BLOCKS[2] });
                tlog.s(b"; camera: scene ");
                for (k, name) in [b" ms, - " as &[u8], b" ms, publish ", b" ms, waited for the last frame ", b" ms\n"].iter().enumerate() {
                    tlog.dec(unsafe { PHASE_US[k] } / 1000);
                    tlog.s(name);
                }
                tlog.flush();
            }
            if m.first().is_some_and(|&op| op_is_sync(op)) {
                unsafe {
                    RING_REPLY[slot] = out;
                    RING_RLEN[slot] = len.min(16) as u8;
                }
                RING_DONE[slot].fetch_add(1, Ordering::Release);
                ferros_sys::wake(&RING_DONE[slot], 1);
            }
            last_reply = now();
            calls_us += crate::us_since(t_call);
        }

        let t = now();
        if t >= next_tick {
            let secs = t / freq();
            next_tick = (secs + 1) * freq();
            // The frame rate, once a second while frames are coming (presents and flips both count), with the frame starts DECON reported through its interrupt: the two agree when every frame goes out.
            let fs = FRAME_STARTS.load(Ordering::Relaxed);
            if secs % 10 == 0 {
                tlog.s(b"display: passes ");
                tlog.dec(unsafe { PASSES[0] });
                tlog.s(b", no sleep for a flip ");
                tlog.dec(unsafe { PASSES[1] });
                tlog.s(b", for an owed phase ");
                tlog.dec(unsafe { PASSES[2] });
                // The pucks since the last line (puck.rs `COUNTS`): squares handed over and taken, the frames told to the pucks that move, the views told, the replays they caused.
                let pc = puck::counts();
                tlog.s(b"; pucks: squares ");
                tlog.dec(pc[0]);
                tlog.s(b" taken, frames ");
                tlog.dec(pc[1]);
                tlog.s(b" told, views ");
                tlog.dec(pc[2]);
                tlog.s(b" told, replays ");
                tlog.dec(pc[3]);
                tlog.s(b" whole and ");
                tlog.dec(pc[4]);
                tlog.s(b" of a box (");
                tlog.dec(if pc[4] > 0 { pc[5] / pc[4] } else { 0 });
                tlog.s(b" us each)");
                // The whole replays by who asked (puck.rs `WHY`'s numbers; one replay may have several).
                if pc[3] > 0 {
                    tlog.s(b"; whole replays by cause");
                    for k in 0..puck::WHY.len() {
                        let c = unsafe { AGAIN_BY[k] };
                        if c > 0 {
                            tlog.s(b" ");
                            tlog.dec(k as u64);
                            tlog.s(b" x");
                            tlog.dec(c as u64);
                        }
                    }
                }
                unsafe { AGAIN_BY = [0; 15] };
                tlog.s(b"; last frame held ");
                tlog.dec(unsafe { LAST_FRAME.1 } as u64);
                tlog.s(b" bytes, last emptied by op ");
                tlog.dec(LAST_FRAME_CLEARED.load(Ordering::Relaxed) as u64);
                tlog.s(b"\n");
                tlog.flush();
                unsafe { PASSES = [0; 3] };
            }
            // The stats line every ten seconds rather than every one: at one a second it alone filled the kernel's console ring and hid every other process's lines (2026-10-26).
            if frames != frames_last_tick && client_owned && secs % 10 == 0 {
                tlog.s(b"display: ");
                tlog.dec(frames - frames_last_tick);
                tlog.s(b" frames/s, ");
                tlog.dec(fs - starts_last_tick);
                tlog.s(b" frame starts/s; camera frames: scene ");
                tlog.dec(unsafe { SEC_US[0] } / 1000);
                tlog.s(b" ms (glow ");
                tlog.dec(unsafe { SEC_US[1] } / 1000);
                tlog.s(b" ms, icons ");
                tlog.dec(unsafe { SEC_US[5] } / 1000);
                tlog.s(b" ms, blits ");
                tlog.dec(unsafe { SEC_US[6] } / 1000);
                tlog.s(b" ms, clear ");
                tlog.dec(unsafe { SEC_US[7] } / 1000);
                tlog.s(b" ms)");
                tlog.s(b" ms, publish ");
                tlog.dec(unsafe { SEC_US[2] } / 1000);
                tlog.s(b" ms, waited for the last frame ");
                tlog.dec(unsafe { SEC_US[3] } / 1000);
                tlog.s(b" ms, in ");
                tlog.dec(unsafe { SEC_US[4] });
                // The apps' shows (op 22): how many; the call on the receive thread (from `recv` to the reply, mean and longest, `CALL22`), the wait in the ring until the render thread took it (`SHOW_QUEUE`), then each one's publish and its wait for the armed frame's start, mean us (DISPLAY-SCROLL.md recommendation step 1: the call apart from the publish).
                // WHY the max(1) on each count: ten seconds with frames but no show (the map's alone) have no mean, and the division by their count of 0 would panic the display; the sums are 0 then, so the means print 0.
                let n = unsafe { SHOW_US[0] }.max(1);
                let us = |t: u64| t * 1_000_000 / freq();
                let calls = CALL22[0].swap(0, Ordering::Relaxed);
                let (call_t, call_max) = (CALL22[1].swap(0, Ordering::Relaxed), CALL22[2].swap(0, Ordering::Relaxed));
                let (queued, queue_t, during) = unsafe { (SHOW_QUEUE[0], SHOW_QUEUE[1], SHOW_QUEUE[2]) };
                tlog.s(b" camera ops; app shows A#");
                tlog.dec(unsafe { SHOW_US[0] });
                tlog.s(b": call A#");
                tlog.dec(us(call_t) / calls.max(1));
                tlog.s(b" us (longest A#");
                tlog.dec(us(call_max));
                tlog.s(b" us, A#");
                tlog.dec(calls);
                tlog.s(b" calls), in the ring A#");
                tlog.dec(us(queue_t) / queued.max(1));
                tlog.s(b" us, publish A#");
                tlog.dec(unsafe { SHOW_US[1] } / n);
                tlog.s(b" us, waited for the armed frame A#");
                tlog.dec(unsafe { SHOW_US[2] } / n);
                tlog.s(b" us each; A#");
                tlog.dec(during);
                tlog.s(b" came while the window's last show was still being read");
                unsafe {
                    SHOW_US = [0; 3];
                    SHOW_QUEUE = [0; 3];
                }
                // The hit map's rows (hit.rs) over these ten seconds: their time summed over the publishing threads, and how many.
                tlog.s(b"; hit map ");
                tlog.dec(hit::TICKS.swap(0, Ordering::Relaxed) * 1_000_000 / freq());
                tlog.s(b" us in ");
                tlog.dec(hit::ROWS.swap(0, Ordering::Relaxed));
                tlog.s(b" rows");
                // Its development view: the frames painted whole, and their time on the render thread (the workers sharing it).
                let paints = hit::PAINTS.swap(0, Ordering::Relaxed);
                if paints > 0 {
                    tlog.s(b"; its view painted ");
                    tlog.dec(paints);
                    tlog.s(b" times, ");
                    tlog.dec(hit::PAINT_US.swap(0, Ordering::Relaxed) / paints);
                    tlog.s(b" us each");
                }
                // The fade view: the showings darkened, and their time on the render thread. A line of its own: the frame line is already past the log's 256 bytes here, and what is written past them is dropped (run on the Pro, boot b88: no word of this reached the console from inside the frame line).
                let fades = hit::FADES.swap(0, Ordering::Relaxed);
                if fades > 0 {
                    let mut l = Log { grants, buf: [0; 256], n: 0 };
                    l.s(b"display: fade view darkened A#");
                    l.dec(fades);
                    l.s(b" showings, A#");
                    l.dec(hit::FADE_US.swap(0, Ordering::Relaxed) / fades);
                    l.s(b" us each\n");
                    l.flush();
                }
                // The compose on the GPU (gpu.rs, op 86): its jobs, the GPU's own and the queue's round each, and the frames it left to NEON while on.
                // The deck on the GPU (gpu.rs `deck`, step 6): its frames and their costs, a line of its own.
                let [ff, fj, fg, fp, fc] = unsafe { FLIP_SUM };
                unsafe { FLIP_SUM = [0; 5] };
                if ff > 0 {
                    tlog.s(b"\n");
                    tlog.flush();
                    // WHY the max: a flip whose job failed counts no job, and a divide by 0 would panic the display.
                    tlog.s(alloc::format!("display: puck flips A#{ff}, A#{fj} jobs: the GPU A#{} us a job, A#{} kpx a job; render thread A#{} us a flip\n", fg / fj.max(1), fp / fj.max(1) / 1000, fc / ff).as_bytes());
                    tlog.flush();
                }
                let (df, dj, dg, dc, dw) = gpu::deck_stats();
                if df > 0 {
                    // A line of its own, flushed before and after: the line before fills the log's 256 bytes.
                    tlog.s(b"\n");
                    tlog.flush();
                    tlog.s(alloc::format!("display: GPU deck A#{df} frames A#{dj} jobs: the GPU A#{dg} us a job; a frame A#{dc} us of the render thread, A#{dw} us whole\n").as_bytes());
                    tlog.flush();
                    // Every job by its kernel, with its pixels (gpu.rs `kernel_stats`; measuring the pans, 2026-12-13): a job's mean rect and the GPU's time a pixel, so the fills' kernel is compared with the circles' whatever the rects.
                    // WHY the max: a kernel no job ran this second has no mean, and a divide by 0 would panic the display.
                    let ks = gpu::kernel_stats();
                    let part = |k: usize| alloc::format!("A#{} jobs of A#{} kpx at A#{} ps a pixel", ks[k][0], ks[k][1] / ks[k][0].max(1) / 1000, ks[k][2] * 1_000_000 / ks[k][1].max(1));
                    tlog.s(alloc::format!("display: GPU deck by kernel: plain {}; circles {}; fills {}\n", part(0), part(1), part(2)).as_bytes());
                    tlog.flush();
                    // The jobs over the whole glass alone, with the tiles' side and what the lists held (measuring the tiles' side, 2026-12-13).
                    let (wf, wj, wg, ww, wl, wu, side) = gpu::whole_stats();
                    if wf > 0 {
                        let (side, skip, nearest) = (side & 0xFF, side >> 8 & 0xFF, side >> 16 != 0);
                        let (tw, th) = gpu_layout::tiles(width, height, side);
                        tlog.s(alloc::format!("display: GPU deck, whole glass: A#{wf} frames A#{wj} jobs: the GPU A#{wg} us a job, A#{ww} us a frame from the call; tiles of A#{} pixels, A#{} of them, their lists A#{wl} entries made in A#{wu} us; left out (wallpaper, canvas, front, present, circles, glows) G#{skip:X}; the circles' sampler {}\n", 1 << side, tw * th, if nearest { "nearest" } else { "linear" }).as_bytes());
                        tlog.flush();
                        // What those frames held and where a frame's time went (gpu.rs `whole_held`; measuring the pans, 2026-12-13), means a frame: two lines, a console line holding 256 bytes.
                        let h = gpu::whole_held();
                        let glass = (width * height) as u64;
                        use gpu::held as hh;
                        tlog.s(alloc::format!("display: GPU deck, whole glass, a frame held: A#{} circles (A#{} filled), A#{} glows; boxes A#{}/256 of the glass the circles', A#{}/256 the glows'; A#{} tiles listed, naming A#{} circles and A#{} glows, the longest list A#{}\n", h[hh::CIRCLES] / wf, h[hh::FILLED] / wf, h[hh::GLOWS] / wf, (h[hh::CIRCLE_PX] << 8) / glass / wf, (h[hh::GLOW_PX] << 8) / glass / wf, h[hh::TILES_LISTED] / wf, h[hh::LIST_CIRCLES] / wf, h[hh::LIST_GLOWS] / wf, h[hh::LONGEST]).as_bytes());
                        tlog.flush();
                        let p = |k: usize| h[hh::PARTS + k] / wf;
                        tlog.s(alloc::format!("display: GPU deck, whole glass, a frame's us: front A#{}, tables A#{}, lists A#{}, textures A#{}, submit A#{}, hit map A#{}, wait A#{}; frames by kernel: plain A#{}, circles A#{}, fills A#{}\n", p(0), p(1), p(2), p(3), p(4), p(5), p(6), h[hh::KERNEL], h[hh::KERNEL + 1], h[hh::KERNEL + 2]).as_bytes());
                        tlog.flush();
                    }
                }
                let (jobs, gpu_us, round_us, neon) = gpu::stats();
                if jobs + neon > 0 {
                    // A line of its own: the line before it is cut at the log's 256 bytes.
                    tlog.s(b"\n");
                    tlog.flush();
                    tlog.s(b"display: GPU compose A#");
                    tlog.dec(jobs);
                    tlog.s(b" jobs, A#");
                    tlog.dec(gpu_us);
                    tlog.s(b" us the GPU's own and A#");
                    tlog.dec(round_us);
                    tlog.s(b" us the round each, A#");
                    tlog.dec(neon);
                    tlog.s(b" frames not composed and owed");
                    let c = gpu::costs();
                    tlog.s(b" (NEON A#");
                    tlog.dec(c[0].0);
                    tlog.s(b" us + A#");
                    tlog.dec(c[0].1);
                    tlog.s(b" ns a pixel, the GPU A#");
                    tlog.dec(c[1].0);
                    tlog.s(b" us + A#");
                    tlog.dec(c[1].1);
                    tlog.s(b" ns)");
                    // Its frames' own CPU on a line of its own (the line above fills the log's 256 bytes).
                    tlog.s(b"\n");
                    tlog.flush();
                    let (cpu, frames) = gpu::cpu_stats();
                    tlog.s(b"display: GPU compose A#");
                    tlog.dec(frames);
                    tlog.s(b" frames, the render thread's own A#");
                    tlog.dec(cpu);
                    tlog.s(b" us each");
                }
                tlog.s(b"\n");
                tlog.flush();
            }
            // The frame counter (`FRAME_WORD`): what is in front over the second since the last tick.
            // An app in front: the display's count of its window's shows and the time its host said each frame took; on the deck, the map's camera frames published and the scene's time for each (`SEC_US` 4 and 0), the display's own drawing of the map's frame.
            let since = t - frames_tick_at;
            frames_tick_at = t;
            let fw = FRAME_WORD.load(Ordering::Acquire);
            if fw & FW_ON != 0 {
                let (n, sum, timed, deck) = match front_app() {
                    Some(k) => {
                        let s = unsafe { (*(&raw const WIN_SHOWS))[k] };
                        (s.0, s.1, s.2, 0)
                    }
                    None => unsafe { (SEC_US[4], SEC_US[0], SEC_US[4], FW_DECK) },
                };
                // Thousandths of a frame a second over the time the tick actually took; 28 bits hold up to 268 thousand a second, so no count a panel can show reaches past them.
                let mfps = n * 1000 * freq() / since;
                // WHY the test: no frame that said its time this second has no mean.
                let (us, flag) = if timed > 0 { (sum / timed, FW_TIMED) } else { (0, 0) };
                let word = FW_ON | FW_MEASURED | deck | flag | mfps << 32 | us;
                // Only while still on: op 72 on the receive thread may have turned it off since the load.
                let _ = FRAME_WORD.try_update(Ordering::AcqRel, Ordering::Acquire, |w| (w & FW_ON != 0).then_some(word));
            }
            unsafe { WIN_SHOWS = [(0, 0, 0); SURFACES] };
            unsafe { SEC_US = [0; 8] };
            frames_last_tick = frames;
            starts_last_tick = fs;
            // No client yet: nothing is presented, so the boot ring stays on the glass until a client's first frame replaces it (until 2026-11-05 a black frame went up here each second, and with the layer pointed at it at the start and the dither's black phases it blanked the screen between the ring and the attest screen).
        }
        // Asleep until the next poll or the next tick, whichever is first; the service loop has the CPU meanwhile. A sixteenth of a second at rest — a client waits at most that long — but a hundred-and-twentieth for two seconds after the map moves its camera, since a 62 ms wait per call caps a pinch at sixteen frames a second.
        // The temporal dither: the next phase frame on the layer every 100 ms, once a client owns the surface (the frames are only written by its presents). Measured 2026-10-24 with the screen on (DISPLAY-POWER.md): with the 10 Hz floor set the flips cost nothing (3.03 W against 3.05 without them) — the panel idles at its floor between them; held at 120 Hz they would cost 0.37 W.
        // A frame armed by the last camera op: masked again once it has started.
        pipe.settle(&mut armed, false);
        // Brightness (preference 3) and the display's white (preference 11, ambient.rs): the present stage's parameters (present.rs), taken by this pass's frames: the room's roll-off for the white, the ODT after the room's adaptation, and the absolute windows' own set (the set stop thru the ODT alone) while the white is not absolute; the panel's setting when it moved. Nothing is baked again (the canvas, the wallpaper, the icons, the console and every window hold working values), no window is told; every phase is owed the whole screen and presented again.
        // The room's estimate moves the target as each light sample lands (the ambient thread rings the bell at each one); every change is taken, the newest sample in the next composed frame, nothing animated (owner, 2026-12-04).
        // A change taken here, or by a call this pass (`present_take` in the calls' loop: a slider under a finger keeps the map's calls coming, and the pass would not end until the finger lifts), is published into the next phase here unless a frame of this pass already went into one since (that frame carried it whole: every phase was owed the whole screen): one publish a shown frame, never one a 32nd of a stop.
        let took = if ten { present_take(&mut pst, width, height) } else { None };
        if let Some(t) = took {
            if t.was != t.wm {
                white_line(grants, &t);
            }
            pst.said = pst.said || t.said;
            pst.phase = unsafe { CUR_PHASE };
            pst.last = Some(t);
        }
        if let Some(t) = pst.last.take() {
            let mut pub_us = 0u64;
            if unsafe { TEMPORAL } && client_owned && unsafe { CUR_PHASE } == pst.phase {
                pipe.settle(&mut armed, true);
                let t_p = now();
                // The deck's next phase now; with an app in front the idle fill brings the phases round (as a change of the channels, `DEV_GEN`).
                publish_next(pixels, width, height, &tabs, draw::Rect::full(width, height));
                pub_us = crate::us_since(t_p);
                ferros_sys::dma_barrier();
                pipe.program_layer(win, layer_fb(fb), width as u32, height as u32);
                armed = Some(pipe.arm(win));
            }
            let said_now = pst.said;
            if core::mem::take(&mut pst.said) {
                log.s(b"display: present set in ");
                log.dec(t.set_us);
                log.s(b" us (A#");
                log.dec(pst.steps as u64);
                log.s(b" this pass, A#");
                log.dec(pst.in_calls as u64);
                log.s(b" between calls); full publish ");
                log.dec(pub_us);
                log.s(b" us; brightness ");
                log.dec(t.b as u64);
                if t.wm != ferros_sys::WHITE_ABSOLUTE {
                    // The room's part: the white in 32nds of a stop (Q4), the cone gains in 2^-10.
                    log.s(if t.wm == ferros_sys::WHITE_PAPER { b", paper at " } else { b", ambient at " });
                    log.dec((t.want.v * (1 << 4) as f32) as u64);
                    log.s(b" Q4, gains ");
                    for g in t.want.gains {
                        log.dec((g * (1 << 10) as f32) as u64);
                        log.s(b" ");
                    }
                }
                log.s(b": white ");
                log.dec(t.white as u64);
                log.s(b" cd/m2, E peak ");
                log.dec(t.peak_e as u64);
                log.s(if t.hbm { b" (HBM)\n" } else { b" (DBV " });
                if !t.hbm {
                    log.dec(t.dbv as u64);
                    log.s(b")\n");
                }
                log.flush();
            }
            if said_now || crate::us_since(pst.fit_said) >= 1 << 20 {
                pst.fit_said = now();
                fit_line(&mut log, t.fit);
            }
            pst.steps = 0;
            pst.in_calls = 0;
        }
        // The panel's channels or the look switched (ops 59, 60; development builds): every pixel published again from the back buffer (the present masks the channels, `neon::Chans`), so no phase keeps the old channels or the orange. With an app in front the idle fill brings the phases round.
        let g = DEV_GEN.load(Ordering::Acquire);
        if g != dev_seen {
            dev_seen = g;
            let full = draw::Rect::full(width, height);
            unsafe {
                PHASE_DIRTY = [full; PHASES];
                clean_reset_all();
            }
            if ten && unsafe { TEMPORAL } && client_owned {
                pipe.settle(&mut armed, true);
                publish_next(pixels, width, height, &tabs, full);
                ferros_sys::dma_barrier();
                pipe.program_layer(win, layer_fb(fb), width as u32, height as u32);
                armed = Some(pipe.arm(win));
            }
            let m = CHANNELS.load(Ordering::Acquire);
            log.s(b"display: panel channels");
            log.s(if m & 1 != 0 { b" red" } else { b" -" });
            log.s(if m & 2 != 0 { b" green" } else { b" -" });
            log.s(if m & 4 != 0 { b" blue" } else { b" -" });
            log.s(if dev_look() { b"; development look\n" } else { b"; release look until a restart\n" });
            log.flush();
        }
        // The power key (kernel preference 2): the panel's display off and sleep in while the screen is off, sleep out and display on when it comes back, with the frame the layer already holds. No flips while dark.
        // The power key (kernel preference 2): the panel thread does the DSI work; the frame the layer holds is presented again once it says the screen is back.
        // The panel thread found the link down, or the panel not waking, at a screen on (`screen_light`): the pipe brought up again here, where DECON is driven, under the DSI lock; then the frame the layer holds presented, which the panel's display on waits for.
        if RELINK.swap(0, Ordering::AcqRel) == 1 {
            armed = None;
            dsi_lock();
            let rep = relink(grants, &pipe, win);
            dsi_unlock();
            pipe.program_layer(win, layer_fb(fb), width as u32, height as u32);
            let (moved, _) = pipe.present(win);
            for line in rep.split(|&c| c == b'\n').filter(|t| !t.is_empty()) {
                let mut t = line.to_vec();
                t.push(b'\n');
                ferros_sys::console_flash(grants, &t);
            }
            ferros_sys::console_flash(grants, if moved { b"display: relink: a frame went out\n" } else { b"display: relink: no frame went out in a quarter second\n" });
            RELINK_DONE.fetch_add(1, Ordering::AcqRel);
            ferros_sys::wake(&RELINK_DONE, 1);
        }
        let off = ferros_sys::pref(ferros_sys::PREF_SCREEN_OFF) == 1;
        if off != screen_off {
            screen_off = off;
            PANEL_SCREEN.store(off as u64, Ordering::Release);
            events::DARK.store(off, Ordering::Release);
            let seq = PANEL_SEQ.fetch_add(1, Ordering::AcqRel) + 1;
            ferros_sys::wake(&PANEL_SEQ, 1);
            ferros_sys::console_flash(grants, alloc::format!("display: the power key's screen {}: the panel thread asked (sequence A#{seq})\n", if off { "off" } else { "on" }).as_bytes());
            // Screen on: the sequence it went to the panel thread under, which the screen back is read against (below).
            // Screen off: the app window in front told it is behind. One already told at an earlier screen off whose screen on has not finished yet keeps that: it was never told it is in front again.
            if !off {
                on_seq = seq;
            } else if dark_front.is_none() {
                match front_app() {
                    Some(sk) => {
                        let g = unsafe { WINS[sk] }.map_or(0, |w| w.generation);
                        dark_front = Some((sk, g, false));
                        DARK_TOLD.store(true, Ordering::Release);
                        events::post(sk, g, (ferros_sys::window::EV_BEHIND as u16) << 8);
                        ferros_sys::console_flash(grants, alloc::format!("display: screen off: surface A#{sk} generation A#{g}, the app in front, told it is behind (EV_BEHIND)\n").as_bytes());
                    }
                    None => ferros_sys::console_flash(grants, b"display: screen off: no app window in front, nothing told\n"),
                }
            }
        }
        // An app that re-attached from an earlier display while the screen was dark and was the one in front (events.rs `reattach`): held as the window in front unless one was brought to the front since (op 59 while dark, the later word).
        if let Some((sk, g)) = events::dark_front_take() {
            if dark_front.is_none() {
                dark_front = Some((sk, g, true));
            }
            ferros_sys::console_flash(grants, alloc::format!("display: surface A#{sk} generation A#{g}, in front, re-attached while the screen was dark: told it is behind, {}\n", if dark_front.is_some_and(|d| d == (sk, g, true)) { "told it is in front once the panel is back" } else { "another brought to the front since" }).as_bytes());
        }
        // The screen back (a pass of the panel thread under the screen on's sequence, or a later one, ended with the screen on): the window held while dark told it is in front, if it still is (live under the same generation; its window, if it has one here, still the app in front: not sent behind or passed by another meanwhile; with none yet, one that never had a window here, whose show makes it). Dark again before that: nothing told until the next screen on is back.
        if !screen_off && dark_front.is_some() && PANEL_LIT.load(Ordering::Acquire) >= on_seq {
            DARK_TOLD.store(false, Ordering::Release);
            if let Some((sk, g, fresh)) = dark_front.take() {
                let still = live_gen(sk) == g
                    && match unsafe { WINS[sk] } {
                        Some(w) => w.generation == g && front_app() == Some(sk),
                        None => fresh,
                    };
                if still {
                    events::post(sk, g, (ferros_sys::window::EV_FRONT as u16) << 8);
                    last_interaction = now();
                }
                ferros_sys::console_flash(grants, alloc::format!("display: screen on, the panel back: surface A#{sk} generation A#{g} {}\n", if still { "told it is in front again (EV_FRONT)" } else { "no longer the app in front, nothing told" }).as_bytes());
            }
        }
        if PANEL_REPRESENT.swap(0, Ordering::AcqRel) == 1 {
            pipe.program_layer(win, layer_fb(fb), width as u32, height as u32);
            let _ = pipe.present(win);
        }
        // The quick row moving is the person's hand on the glass, as a camera op is (owner, 2026-11-11, on the Pro: "I thought finger down triggered the 120..."): the stale phases wait for it to stop. The fill below publishes a whole phase in a pass before this pass's arm, and ran between the steps of a slide, since op 56 never counted as an interaction.
        if bars_step.is_some() {
            last_interaction = now();
        }
        // The screenshot's degauss (`Degauss`, degauss.rs): a step each pass while it runs, each into the next phase in turn with that phase's own thresholds (the temporal dither goes on thru it) and armed, as a camera op's frame is. Step k is the frame that starts k frames after the first step's (`FRAME_STARTS`): shown frames, never time. Every phase owes the whole screen meanwhile, so neither a 10 Hz flip nor the idle fill (held off by `last_interaction`) shows a phase from before or in the middle of it; at `end` the true image goes into the next phase and the idle fill brings the rest up to date once the frames stop.
        // Whether its step armed this pass's frame: then nothing else arms one.
        let mut degauss_armed = false;
        if let Some(d) = degauss.as_mut() {
            let at = OFFER_AT.load(Ordering::Acquire) as usize;
            let full = draw::Rect::full(width, height);
            // Only into the four phases (the temporal dither on, the panel lit, the screen the display's, no development drawing holding the phases): otherwise there is no next phase to step into, and the effect is let go, every phase owing the whole screen in case a step is in one.
            if !(ten && unsafe { TEMPORAL } && client_owned && !screen_off && RAW_HOLD.load(Ordering::Acquire) == 0 && at != 0) {
                if d.start.is_some() {
                    unsafe { PHASE_DIRTY = [full; PHASES] };
                    clean_reset_all();
                }
                degauss = None;
            } else {
                let t_settle = now();
                pipe.settle(&mut armed, true);
                let t_step = now();
                let starts = FRAME_STARTS.load(Ordering::Acquire);
                let start = *d.start.get_or_insert(starts);
                let k = (starts - start) as u32;
                let kk = unsafe { (CUR_PHASE + 1) % PHASES };
                let last = k >= d.end;
                unsafe { PHASE_DIRTY = [full; PHASES] };
                // Whether phase `kk` holds this step's image: always, but for a deck's true image the GPU did not take (`publish10x4`).
                let mut took = true;
                if !last {
                    degauss_publish(at, width, height, &bake::now().gained(degauss::scale(k)), kk);
                    // The phase holds a step, not the screen: none of its compose-once bits hold any more.
                    clean_forget(kk);
                } else {
                    // The true image, from what the screen holds now, as the idle fill publishes a phase.
                    // A deck image the GPU did not take leaves every phase owed whole (set above) and the phase on the layer the current one: the idle fill and the flips bring the true image once the GPU takes it.
                    took = match unsafe { APP } {
                        Some(_) => publish_app(full, &tabs, kk, width, height, hit::Write::Rows),
                        None => publish10x4(pixels, width, height, &tabs, 1 << kk, full, None),
                    };
                    if took {
                        unsafe { PHASE_DIRTY[kk] = draw::Rect::EMPTY };
                    }
                }
                let (settle_us, pub_us) = ((t_step - t_settle) * 1_000_000 / freq(), crate::us_since(t_step));
                if took {
                    unsafe {
                        CUR_PHASE = kk;
                        PHASE_HOLDS = true;
                    }
                }
                ferros_sys::dma_barrier();
                pipe.program_layer(win, layer_fb(fb), width as u32, height as u32);
                armed = Some(pipe.arm(win));
                frames += 1;
                FRAMES.store(frames, Ordering::Relaxed);
                degauss_armed = true;
                last_interaction = now();
                tlog.s(b"display: degauss step A#");
                tlog.dec(k as u64);
                if last {
                    tlog.s(b": the true image");
                } else {
                    tlog.s(if k & 1 == 0 { b": light times 1 + 2^-A#" } else { b": light over 1 + 2^-A#" });
                    tlog.dec(k as u64);
                }
                tlog.s(b" (A#");
                tlog.dec(d.end as u64);
                tlog.s(b" steps), into phase A#");
                tlog.dec(kk as u64);
                tlog.s(b", the last frame's start waited A#");
                tlog.dec(settle_us);
                tlog.s(b" us, published in A#");
                tlog.dec(pub_us);
                tlog.s(b" us\n");
                tlog.flush();
                if last {
                    degauss = None;
                }
            }
        }
        // A stale phase first, from the back buffer, one per pass so a call waiting on the endpoint is never held up by more than one.
        let t_idle = now();
        // The fill asked the GPU for the deck's next phase this pass and it did not take it: the wait at the pass's end does not wake for that phase (below).
        let mut fill_refused = false;
        // Only once the frames have stopped coming (an eighth of a second without a camera op): while a finger moves, the phases wait and the frames go out spatial only, rather than every frame also paying for a stale phase.
        // A window's frame the GPU did not compose is owed now (`gpu::app_owed`): asked again at this pass, whatever started it (the GPU ready, a surface named), with no rest first.
        if unsafe { TEMPORAL } && client_owned && (now().wrapping_sub(last_interaction) > freq() / 8 || (gpu::app_owed() && unsafe { (*(&raw const APP)).is_some() })) {
            let k = unsafe { (CUR_PHASE + 1) % PHASES };
            if unsafe { !PHASE_DIRTY[k].is_empty() } {
                // A deck phase the GPU did not take stays owed (`publish10x4`), asked again at the next pass that comes here.
                let took = match unsafe { APP } {
                    Some(_) => publish_app(unsafe { PHASE_DIRTY[k] }, &tabs, k, width, height, hit::Write::Rows),
                    None => publish10x4(pixels, width, height, &tabs, 1 << k, unsafe { PHASE_DIRTY[k] }, None),
                };
                if took {
                    unsafe { PHASE_DIRTY[k] = draw::Rect::EMPTY };
                } else {
                    fill_refused = true;
                }
            }
        }
        let idle_us = crate::us_since(t_idle);
        // The notice that the GPU did not start (owner, 2026-12-10: "it'd be nice to print something and tell the user rather than just black if the GPU is not online after they attest").
        // Up when all of these hold: the last deck frame asked was refused and the GPU has never taken one for this display's life, for a cause that is not the setup still under way (`gpu::untaken`); the layer is off the kernel's boot ring (`PHASE_HOLDS`: a window's frame, the attest screen's, was shown; before that the ring stays, owner: "GPU doesn't come up, sticks on boot circle"); and nothing else owns the glass (no window, no flight's frame, no degauss, no development drawing), the panel lit.
        // Drawn once, and again only for another cause or after something else wrote the phases: no timer and no redraw, this is asked at each pass that something else started.
        // As a degauss step goes out: one whole frame into the next phase in turn, which becomes the current one, armed. Every phase owes the whole screen (that phase holds the notice, not the deck, and the rest owed it already), so no flip moves off it, the idle fill keeps asking the GPU for the deck, and the first deck frame the GPU takes replaces it whole (`publish_next`, then the fill for the other phases).
        let mut notice_armed = false;
        // A window's frame owed for a cause that does not end by itself (`gpu::app_untaken`; owner, 2026-12-22: "GPU off, no UI") is told the same way: the glass is then not the windows', and the notice does not wait for a first frame shown (at a start whose GPU never comes up none ever is, and the kernel's ring would stay for good).
        let app_cause = gpu::app_untaken().filter(|_| unsafe { (*(&raw const APP)).is_some() });
        let glass_taken = (unsafe { (*(&raw const APP)).is_some() } && app_cause.is_none()) || degauss.is_some() || RAW_HOLD.load(Ordering::Acquire) == 1;
        if glass_taken {
            notice = None;
        } else if ten && unsafe { TEMPORAL && (PHASE_HOLDS || app_cause.is_some()) } && !screen_off {
            if let Some(cause) = app_cause.or_else(gpu::untaken).filter(|&c| notice != Some(c)) {
                let full = draw::Rect::full(width, height);
                let at = notice_draw(width, height, cause);
                pipe.settle(&mut armed, true);
                let kk = unsafe { (CUR_PHASE + 1) % PHASES };
                unsafe { PHASE_DIRTY = [full; PHASES] };
                degauss_publish(at, width, height, &bake::now().gained(1.), kk);
                // The phase holds the notice, not the screen: none of its compose-once bits hold any more.
                clean_forget(kk);
                // The phases hold a frame from here, the notice: at a start where no window's frame was ever composed the layer leaves the kernel's ring for it (`program_layer`).
                unsafe {
                    CUR_PHASE = kk;
                    PHASE_HOLDS = true;
                }
                ferros_sys::dma_barrier();
                pipe.program_layer(win, layer_fb(fb), width as u32, height as u32);
                armed = Some(pipe.arm(win));
                frames += 1;
                FRAMES.store(frames, Ordering::Relaxed);
                notice_armed = true;
                notice = Some(cause);
                // Kept: the log says the person was told, and in which words.
                ferros_sys::console_flash(grants, alloc::format!("display: the notice that the GPU did not start is on the glass, with the cause: {}\n", cause.words()).as_bytes());
            }
        }
        let t_flip = now();
        let next_clean = unsafe { PHASE_DIRTY[(CUR_PHASE + 1) % PHASES].is_empty() };
        // Spatial only (preference 4): no flips, so the panel can rest at its idle floor; the phase on the layer already carries a complete spatial dither.
        let temporal_on = ferros_sys::pref(ferros_sys::PREF_DITHER) == 0;
        // The flip this pass decided at its top, when the pucks' boxes were drawn into the phase it shows: re-reading the time here would flip, now and then, to a phase they had not been drawn into (the display's old clock showed its edge 400 ms behind, 2026-10-24).
        // Bars that changed this pass go out armed, not on a flip (below): a flip's present holds this thread until its frame starts, and the next step of a slide with it.
        // Neither when a degauss step armed this pass's frame: the bars come back in the true image, and arming again would show the step twice.
        // Nor when the notice armed it (above): the bars are not in that frame, and nothing of the deck is on the glass for them to be in front of.
        let bars_arm = bars_present && !screen_off && RAW_HOLD.load(Ordering::Acquire) == 0 && !degauss_armed && !notice_armed;
        if unsafe { TEMPORAL } && client_owned && !screen_off && temporal_on && next_clean && flip_due && !bars_arm && !degauss_armed {
            // The 10 Hz flips, and a flip at once for a dragged puck's new square (`puck::quick`). (akita's flips at the panel's rate, tried 2026-11-08, showed phases before their insides were published: every column the circle's top row repeated down the screen, orange in a dev build. At 10 Hz until the phases are published in step with the flips: the owner's "proper rotating synchronous dither buffer". A puck's quick flip is in step: it is decided at the pass's top, the next phase clean, and the puck's box drawn into that phase in this pass before the present.)
            next_flip = now() + freq() / 10;
            pipe.settle(&mut armed, true);
            // The next phase is clean (`next_clean`): published whole since it was last owed anything.
            unsafe {
                CUR_PHASE = (CUR_PHASE + 1) % PHASES;
                PHASE_HOLDS = true;
            }
            pipe.program_layer(win, layer_fb(fb), width as u32, height as u32);
            let _ = pipe.present(win);
            puck::flipped();
            frames += 1;
                        FRAMES.store(frames, Ordering::Relaxed);
            // The deck showed a frame: the pucks that move continuously (the clock) hear it and draw their next square (puck.rs `frame`). Only while the deck is what shows.
            if unsafe { (*(&raw const APP)).is_none() } {
                puck::frame();
            }
        } else if bars_arm {
            // The bars changed this pass (`bars_present`): the phase on the layer, which holds the change (published into all four), armed again for the next frame, as a camera op's frame is (owner, 2026-11-11: "the fps is stupidly bad, especially the console second row slide up/down": the slide showed at the 10 Hz flips). The map steps the slide by these shown frames (op 24), so it runs at the rate they go out.
            pipe.settle(&mut armed, true);
            // The frame starts so far, the last armed one's among them: this one is the next.
            let starts = FRAME_STARTS.load(Ordering::Acquire);
            ferros_sys::dma_barrier();
            pipe.program_layer(win, layer_fb(fb), width as u32, height as u32);
            armed = Some(pipe.arm(win));
            frames += 1;
            FRAMES.store(frames, Ordering::Relaxed);
            // The 10 Hz flip waits a tenth of a second after the last bars armed, so none falls between the steps of a slide (a flip's present holds this thread until its frame starts: the next step's publish waited behind it, 2026-11-11). Once the bars stop changing the flips come back.
            next_flip = now() + freq() / 10;
            if let Some((s, us)) = bars_step.take() {
                slide_shown(s, us, starts + 1, grants);
            }
        }
        bars_present = false;
        bars_step = None;
        let flip_us = crate::us_since(t_flip);
        let pass_us = crate::us_since(t_pass);
        // The motion's account (`MOTION`): this pass's parts while one runs, and its line when a frame that is not moving ended it.
        if unsafe { MOTION.0 } {
            let m = unsafe { &mut (*(&raw mut MOTION)).3 };
            for (k, v) in [again_ran as u64, again_us, boxes_us, ncalls as u64, calls_us, flip_us, idle_us, pass_us].into_iter().enumerate() {
                m[4 + k] += v;
            }
            if unsafe { MOTION.2 } {
                let all = crate::us_since(unsafe { MOTION.1 });
                let m = *m;
                unsafe { MOTION.0 = false };
                // WHY the test: the first pass's start lies before the motion's first frame, so the passes' sum may pass the motion's length by that much, and a time asleep under zero has no meaning to say.
                let asleep = if all > m[11] { all - m[11] } else { 0 };
                // On the console, not the kept log: a line a motion is a line a fling.
                ferros_sys::console(grants, alloc::format!("display: a motion, A#{} camera frames in A#{} us: the camera frames A#{} us (their publishes A#{} us, the longest frame A#{} us); the deck drawn again whole A#{} times in A#{} us; the pucks' boxes A#{} us; A#{} calls in A#{} us, the camera frames among them; flips A#{} us; idle fills A#{} us; the passes A#{} us, so asleep or between passes A#{asleep} us\n", m[0], all, m[1], m[2], m[3], m[4], m[5], m[6], m[7], m[8], m[9], m[10], m[11]).as_bytes());
                // The deck's GPU frames of the motion by their parts (gpu.rs `frame_parts`): the whole replays' among them, the motion's first frame not (its sums start after it).
                let (fp, gpu_us) = gpu::frame_parts();
                let us = |k: usize| fp[k] * 1_000_000 / freq();
                ferros_sys::console(grants, alloc::format!("display: that motion's deck frames on the GPU after its first: A#{} frames, A#{} jobs, A#{} kpx, A#{} us in all: front A#{}, tables A#{}, lists A#{}, textures A#{}, submit A#{}, hit map A#{}, wait for the jobs A#{} us, of which the GPU ran A#{gpu_us} us\n", fp[7], fp[8], fp[9] / 1000, us(10), us(0), us(1), us(2), us(3), us(4), us(5), us(6)).as_bytes());
                // Each of those frames by itself and the flips between them, in order (gpu.rs `trail`): the µs since the frame before ended, its whole µs, its pixels, the GPU's own µs, the hit map's, its kernel (0 plain, 1 circles, 2 fills) and the phases it wrote; a console line holds 256 bytes, so in pieces cut between frames.
                let (trail, all_frames) = gpu::trail();
                // WHY the test: the trail keeps the first 64 of a motion's frames and counts them all (gpu.rs `TRAIL`), so the frames to say are the fewer of the two.
                let kept = if all_frames < trail.len() { all_frames } else { trail.len() };
                let mut piece = alloc::string::String::from("display: that motion's deck frames, each: ");
                for e in &trail[..kept] {
                    if piece.len() > 200 {
                        piece.push('\n');
                        ferros_sys::console(grants, piece.as_bytes());
                        piece = alloc::string::String::from("display: (more) ");
                    }
                    let _ = core::fmt::Write::write_fmt(&mut piece, format_args!("+{} {}us {}kpx gpu{} hit{} k{}{} p{:X} | ", e[5], e[3], e[1], e[2], e[4], (e[0] >> 1) & 3, if e[0] & 1 != 0 { " flip" } else { "" }, e[0] >> 4));
                }
                let _ = core::fmt::Write::write_fmt(&mut piece, format_args!("A#{all_frames} frames in all\n"));
                ferros_sys::console(grants, piece.as_bytes());
            }
        }
        if pass_us > 30_000 {
            tlog.s(b"display: long pass ");
            tlog.dec(pass_us / 1000);
            tlog.s(b" ms: ");
            tlog.dec(ncalls as u64);
            tlog.s(b" calls ");
            tlog.dec(calls_us / 1000);
            tlog.s(b" ms, idle fill ");
            tlog.dec(idle_us / 1000);
            tlog.s(b" ms, flip ");
            tlog.dec(flip_us / 1000);
            tlog.s(b" ms; before the bars ");
            tlog.dec(stage_us[0] / 1000);
            tlog.s(b" ms (the deck's last frame drawn again ");
            tlog.dec(again_us / 1000);
            tlog.s(b" ms, the pucks' boxes ");
            tlog.dec(boxes_us / 1000);
            tlog.s(b" ms)");
            if again_why != 0 {
                tlog.s(b"; the deck asked again by:");
                for (k, w) in puck::WHY.iter().enumerate().filter(|(k, _)| (again_why >> k) & 1 != 0) {
                    tlog.s(if k == again_why.trailing_zeros() as usize { b" " } else { b", " });
                    tlog.s(w.as_bytes());
                }
                tlog.s(b" (that frame's scene ");
                tlog.dec(again_parts[0]);
                tlog.s(b" us, publish ");
                tlog.dec(again_parts[1]);
                tlog.s(b" us, wait for the frame before ");
                tlog.dec(again_parts[2]);
                tlog.s(b" us)");
            }
            tlog.s(b", wallpaper ");
            tlog.dec(stage_us[1] / 1000);
            tlog.s(b" ms, bars ");
            tlog.dec(stage_us[2] / 1000);
            tlog.s(b" ms\n");
            tlog.flush();
            if ncalls > 0 {
                tlog.s(b"display: that pass's calls by op:");
                for (op, &c) in pass_ops.iter().enumerate().filter(|(_, c)| **c > 0) {
                    tlog.s(b" ");
                    tlog.dec(op as u64);
                    tlog.s(b" x");
                    tlog.dec(c as u64);
                }
                if shows_on != 0 {
                    tlog.s(b"; shows on surfaces (bits) ");
                    tlog.hex(shows_on);
                }
                tlog.s(b"\n");
                tlog.flush();
            }
        }
        // Until the doorbell rings (`BELL`: a request, the bars, a window's end) or the next deadline: the second's tick; the flip, only while a flip can happen (while a finger moves the next phase stays dirty and `next_flip` falls into the past — a wake set from it made the old sleep return at once and this loop spin its slice, 2026-10-23); and a stale phase to refill once the frames have stopped coming.
        let flip_possible = unsafe { TEMPORAL } && client_owned && !screen_off && temporal_on && next_clean;
        let mut wake = next_tick;
        if flip_possible {
            wake = wake.min(next_flip.max(now()));
        }
        // A degauss running: its next step at once (the step itself waits for its last frame's start, `settle`), so no sleep.
        if degauss.is_some() {
            wake = now();
        }
        // Only for what the idle fill above can do this pass: the next phase owed. Woken for any owed phase, the loop never slept while one it does not fill was owed and nothing flipped (~15,700 passes a second at rest, 2026-11-05).
        // Nor for a deck phase the GPU just refused (`fill_refused`): the phase stays owed, this wake would be now at every pass, and the loop would spin for as long as the GPU takes no frame (for good when it never came up). It is asked again at the next pass something else starts: the GPU thread's bell when it is ready (gpu.rs `gpu_thread`), a request, the bars, the second's tick.
        if unsafe { TEMPORAL } && client_owned && !fill_refused && unsafe { !PHASE_DIRTY[(CUR_PHASE + 1) % PHASES].is_empty() } {
            wake = wake.min((last_interaction + freq() / 8).max(now()));
        }
        // Diagnostic (2026-11-05: ~15,700 passes a second at rest): which deadline left nothing to sleep.
        unsafe {
            PASSES[0] += 1;
            if wake <= now() {
                if flip_possible && next_flip <= now() {
                    PASSES[1] += 1;
                } else {
                    PASSES[2] += 1;
                }
            }
        }
        // Anything rung since this pass's top (`ring_bell`: a request, the bars, a window's end) found this thread busy, not waiting: the word moved, so the wait returns at once and the next pass takes it.
        ferros_sys::wait(&BELL, bell, wake);
    }
}

/// A panic says where and why on the console before the process ends with G#DEAD.
#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    struct Buf([u8; 240], usize);
    impl core::fmt::Write for Buf {
        fn write_str(&mut self, s: &str) -> core::fmt::Result {
            for &b in s.as_bytes() {
                if self.1 < self.0.len() {
                    self.0[self.1] = b;
                    self.1 += 1;
                }
            }
            Ok(())
        }
    }
    let grants = unsafe { PANIC_GRANTS };
    console(grants, b"display: panic handler entered\n");
    let mut b = Buf([0; 240], 0);
    let _ = core::fmt::write(&mut b, format_args!("display: PANIC {info}\n"));
    console(grants, &b.0[..b.1]);
    ferros_sys::panic_report(env!("CARGO_BIN_NAME"), info)
}
/// The console grant for the panic handler (set first thing in `_entry`; `.data`, see ALLOC).
static mut PANIC_GRANTS: u64 = 1;

// The entry and its image header (ferros_sys::entry!: the kernel sizes the arc from the image and its .bss), its heap growing on demand up to `HEAP_CEILING` (`heap_init`).
ferros_sys::entry!(display_main, grows HEAP_CEILING);

/// The radios' orbs (`orb_look`, the console's orb grids): off since 2026-11-09 (owner: "I haven't thought thru what I want it to look like and get used to the numbers so switch to the most useful stats"), kept for when the look is decided.
const ORBS: bool = false;

/// The radios' art while off (their fields, GPS's pin; `console_draw`): off since 2026-11-17 (owner: "For the radio icons, let's just put the plaintext in the circle rather than the waves for now when off. LTE, WiFi, etc."), so a radio off shows its name alone, centred in its circle, as every one-line circle does.
/// Kept for when the art comes back.
const OFF_ART: bool = false;

/// A radio's most useful measures for its circle, a line each after its name, as the battery shows its readings (owner, 2026-11-09): WiFi its signal, signal over noise, rate down and transmit power; cellular its reference signal's power, signal over interference (or noise), quality and signal; Bluetooth its transmit power; NFC its carrier; GPS (with no satellite to draw) the satellites in its fix and tracked, the best carrier to noise and its accuracy. WiFi not joined or cellular not registered says so first. Each measure only where its driver publishes it. Returns the line count.
fn radio_lines(what: Corner, ms: &[u64], state: Option<i64>, lines: &mut [Txt; 9], mut nl: usize) -> usize {
    use ferros_sys::measure as m;
    let order: &[u16] = match what {
        Corner::Wifi => &[m::RSSI, m::SNR, m::RATE_DOWN, m::TX_POWER],
        Corner::Cellular => &[m::RSRP, m::SINR, m::SNR, m::RSRQ, m::RSSI],
        Corner::Bluetooth => &[m::TX_POWER],
        Corner::Nfc => &[m::FREQ],
        Corner::Gps => &[m::SATS_USED, m::SATS_SEEN, m::CN0, m::ACCURACY],
        // USB: the link's signalling rate and its power state, as the USB process publishes them (owner, 2026-11-10: "why do I not get any stats on that? it just says usb").
        Corner::Usb => &[m::RATE_DOWN, m::LINK_POWER],
        _ => &[],
    };
    // Not linked yet: WiFi not joined (its STATE 1), cellular not registered (no technology yet; its STATE says only whether the data call is up).
    let searching = match what {
        Corner::Wifi => state == Some(1),
        // GPS receiving with no fix yet (its STATE 1): searching, rather than "no satellites" (owner, 2026-11-11: "there's zero satellites showing on this page is the thing"). The chip names no satellite before its first fix (GPS.md "What the chip sends before a fix"), so there are no rings to draw until then.
        Corner::Gps => state == Some(1),
        Corner::Cellular => !ms.iter().filter_map(|&w| ferros_sys::measure_of(w)).any(|x| x.0 == m::TECH),
        _ => false,
    };
    if searching {
        lines[nl].s("searching");
        nl += 1;
    }
    let first = nl;
    for &k in order {
        // Four lines under the name at most, as the battery has: the circle's chord holds no more at a readable size.
        if nl >= 5 {
            break;
        }
        let Some(v) = ms.iter().filter_map(|&w| ferros_sys::measure_of(w)).find(|x| x.0 == k).map(|x| x.1) else { continue };
        let l = &mut lines[nl];
        match k {
            m::RSSI | m::NOISE | m::RSRP | m::TX_POWER => l.num(v, 1000, 0).s(" dBm"),
            m::SNR | m::RSRQ | m::SINR => l.num(v, 1000, 0).s(" dB"),
            m::RATE_DOWN | m::RATE_UP => l.num(v, 1_000_000, 0).s(" Mb/s"),
            m::FREQ => l.num(v, 1000, 2).s(" MHz"),
            m::SATS_USED => l.num(v, 1, 0).s(" in fix"),
            m::SATS_SEEN => l.num(v, 1, 0).s(" seen"),
            m::CN0 => l.num(v, 1000, 0).s(" dB-Hz"),
            m::ACCURACY => l.num(v, 1000, 1).s(" m"),
            // DSTS.USBLNKST as the USB process gives it: 0 U0 (or on), 1 U1, 2 U2 (or L1), 3 U3 (or L2).
            m::LINK_POWER => l.s(match v { 0 => "active", 1 => "standby", 2 => "asleep", 3 => "suspended", _ => continue }),
            _ => continue,
        };
        nl += 1;
    }
    // On but nothing measured yet: what it is doing, so the circle never stands with a bare name (owner, 2026-11-09: the circles with names alone looked broken).
    if nl == first && !searching {
        let doing = match what {
            Corner::Gps => "no satellites",
            Corner::Cellular => "registered",
            Corner::Bluetooth | Corner::Nfc | Corner::Wifi => "on",
            _ => "",
        };
        if !doing.is_empty() {
            lines[nl].s(doing);
            nl += 1;
        }
    }
    nl
}

/// The frame counter's lines (`FRAME_WORD`), in the device's base as every console number: the frames a second as the circle's name ("fps" alone until a tick has measured a second), then the time a frame took when it is known (an app's host said it, op 22's 40-byte form; on the deck the display's scene), then "deck" on the deck, so whose frames they are is never a guess.
/// Returns the line count.
fn frame_lines(fw: u64, name: &mut Txt, lines: &mut [Txt; 9], mut nl: usize) -> usize {
    if fw & FW_MEASURED == 0 {
        name.s("fps");
        return nl;
    }
    name.num((fw >> 32 & ((1 << 28) - 1)) as i64, 1000, 0).s(" fps");
    if fw & FW_TIMED != 0 {
        lines[nl].s("draw ").num((fw & 0xFFFF_FFFF) as i64, 1000, 1).s(" ms");
        nl += 1;
    }
    if fw & FW_DECK != 0 {
        lines[nl].s("deck");
        nl += 1;
    }
    nl
}

/// GPS's satellites as rings that all meet over the person (owner, 2026-11-09: "arcs like the edge of a bubble ... imagine refractive index of a smooth sphere, fresnel ... those should intersect over me and if I get more ... the point gets brighter"). Each satellite (azimuth, elevation in degrees, weight) is a circle through the disc's centre: its centre toward the satellite's azimuth (north up), its radius from a quarter of the disc's radius `ri` at the zenith to half at the horizon. Its light is a bubble's limb, dense at its edge and faint inside: w / √(s² + w²) with s = 1 − (d/ρ)² across the circle, w its width (an eighth of a 16th of the disc, in s), C∞ everywhere and 1 on the edge. The satellites' light adds as depth, its opacity 1 − e^(−depth), so where every ring meets (the centre) the light grows with each one; the disc's own edge fades it by exp(1 − 1/(1 − t²)), as the radios' fields fade.
/// Predicted birds (2026-11-18, the fourth of each tuple; GPS.md "Predicted birds") are a second layer behind the heard ones, in the flavour moved halfway toward white, their depth faded near the disc's centre by 1 − e^(−(r/r₀)²) with r₀ a quarter of the disc (C∞, 0 at the centre): faint arcs pointing where each bird is, while the point over the person brightens only with real signal.
/// The NFC circle's mark while a client holds NFC open with the screen off (nfc op 12, measure HOLDS; owner, 2026-11-24): a dot inside the rim at the top, an eighth of the inner radius, in the "for you" wavelength (ferros_glow `FOR_YOU_NM`, 400 nm, `spectral_flavour`), its edge the C∞ step across two pixels, under what is drawn in front of it.
fn hold_mark(x: f32, y: f32, ri: f32, at: &mut dyn FnMut(i64, i64) -> Option<usize>, console: &mut [u64], cut: impl Fn((i64, i64, i64, i64)) -> (i64, i64, i64, i64)) {
    use fluor::pixel::{Blend, BlendMode};
    let colour = g2t_colour(spectral_flavour(ferros_glow::FOR_YOU_NM));
    let rm = ri * (1.0 / (1 << 3) as f32);
    let (cx, cy) = (x, y - ri + 2.0 * rm);
    let (x0, x1, y0, y1) = cut(((cx - rm - 2.0) as i64, (cx + rm + 2.0) as i64 + 1, (cy - rm - 2.0) as i64, (cy + rm + 2.0) as i64 + 1));
    for py in y0..=y1 {
        for px in x0..=x1 {
            let Some(i) = at(px, py) else { continue };
            let (dx, dy) = (px as f32 + 0.5 - cx, py as f32 + 0.5 - cy);
            let cov = draw::bump_step((rm - libm::sqrtf(dx * dx + dy * dy)) * 0.5 + 0.5);
            console[i] = console[i].under(colour | ((cov * 65535.0) as u64) << 48, BlendMode::Normal);
        }
    }
}

fn gps_rings(sats: &[(f32, f32, f32, bool)], x: f32, y: f32, ri: f32, flav: (f32, f32, f32), at: &mut dyn FnMut(i64, i64) -> Option<usize>, console: &mut [u64], cut: impl Fn((i64, i64, i64, i64)) -> (i64, i64, i64, i64)) {
    use fluor::pixel::{Blend, BlendMode};
    let colour = g2t_colour(flav);
    // White in the working values is Q14.
    let toward_white = |v: f32| v + (16384.0 - v) * 0.5;
    let colour_predicted = g2t_colour((toward_white(flav.0), toward_white(flav.1), toward_white(flav.2)));
    let band = ri * (1.0 / (1 << 5) as f32);
    let rings: alloc::vec::Vec<(f32, f32, f32, f32, bool)> = sats
        .iter()
        .map(|&(az, el, wt, predicted)| {
            let (a, e) = (az.to_radians(), el.to_radians());
            let rho = ri * (1.0 + libm::cosf(e)) * 0.25;
            (libm::sinf(a) * rho, -libm::cosf(a) * rho, rho, wt, predicted)
        })
        .collect();
    // (r/r₀)² = t² · 16 with r₀ = ri / 4.
    let fade_k = (1 << 4) as f32;
    let (x0, x1, y0, y1) = cut(((x - ri) as i64, (x + ri) as i64 + 1, (y - ri) as i64, (y + ri) as i64 + 1));
    for py in y0..=y1 {
        for px in x0..=x1 {
            let Some(i) = at(px, py) else { continue };
            let (dx, dy) = (px as f32 + 0.5 - x, py as f32 + 0.5 - y);
            let t2 = (dx * dx + dy * dy) / (ri * ri);
            if t2 >= 1.0 {
                continue;
            }
            let env = libm::expf(1.0 - 1.0 / (1.0 - t2));
            let (mut depth, mut depth_predicted) = (0.0, 0.0);
            for &(cx, cy, rho, wt, predicted) in &rings {
                let s = 1.0 - ((dx - cx) * (dx - cx) + (dy - cy) * (dy - cy)) / (rho * rho);
                let w = 2.0 * band / rho;
                let d = wt * w / libm::sqrtf(s * s + w * w);
                if predicted {
                    depth_predicted += d;
                } else {
                    depth += d;
                }
            }
            depth_predicted *= 1.0 - libm::expf(-t2 * fade_k);
            let a = (1.0 - libm::expf(-depth)) * env;
            let ap = (1.0 - libm::expf(-depth_predicted)) * env;
            // Front to back: the heard rings first, the predicted under them.
            console[i] = console[i].under(colour | ((a * 65535.0) as u64) << 48, BlendMode::Normal).under(colour_predicted | ((ap * 65535.0) as u64) << 48, BlendMode::Normal);
        }
    }
}
