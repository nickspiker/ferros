//! The compose on the GPU (docs/GPU-COMPOSE.md, step 2, 2026-11-21): the display's GPU block's map and the compose kernel's uniform slots, shared by the device (gpu.rs) and the kernel's recording on the host (gpu_kernel.rs, run by build.rs).
//!
//! Step 2's frame: today's windows (op 22, each a single surface, Normal, folded front to back where they overlap), the glass and the bars in front of them as one layer the CPU makes (`FRONT_AT`), presented into one phase a job. Everything else (formats 0 and 1, blend modes, overlapping windows, the capture, the hit map's view) stays NEON's.

/// Where each buffer lies in the block (bytes from its start; the GPU sees the block at `ferros_sys::gpu::ARENA_VA`).
/// The queue: a header page and 2^2 records.
pub const Q_AT: usize = 0;
pub const Q_DEPTH_LOG2: u32 = 2;
/// The kernel's words (2^16 bytes of room).
pub const K_AT: usize = 64 << 10;
#[allow(dead_code)]
pub const K_ROOM: usize = 1 << 16;
/// The fade view's kernel's words (gpu_fade.rs), in the third quarter of the compose kernel's room (build.rs holds the compose kernel to its half and this one to its quarter).
pub const FADE_AT: usize = K_AT + (K_ROOM >> 1);

/// The fade view's kernel's uniform slots (gpu_fade.rs), and its step.
pub mod fade {
    /// The phase's word 0.
    pub const PHASE: u8 = 0;
    /// [the phase's words: the glass's pixels].
    pub const COUNT: u8 = 1;
    pub const RESERVED: u8 = 2;
    /// The step a showing takes off each channel: 1 of the phase's own 10-bit codes, his "saturating_sub(1)" as he said it (2026-12-11, of a first build that took 4: "I thought I said -1"), so white is black after 1023 showings of its phase.
    pub const STEP: u32 = 1;
}
/// The hit map's view's kernel's words (gpu_view.rs), in the last quarter of the compose kernel's room (build.rs holds the fade's and this one to a quarter each).
pub const VIEW_AT: usize = FADE_AT + (K_ROOM >> 2);

/// The hit map's view's kernel's uniform slots (gpu_view.rs).
pub mod view {
    /// The view's phase's word 0.
    pub const PHASE: u8 = 0;
    /// [the phase's words: the glass's pixels].
    pub const COUNT: u8 = 1;
    /// The hit map's word 0 (hit.rs `MAP`).
    pub const MAP: u8 = 2;
    /// [the palette's seed, turned 16 bits][the channels' mask].
    pub const SEED: u8 = 3;
    pub const RESERVED: u8 = 4;
}
/// The present's blue-noise thresholds (neon.rs `BLUE`), a byte each, 16 × 16.
pub const BLUE_AT: usize = 128 << 10;
/// The front layer: the glass's edge, the camera hole's knockout and the bars, composed front to back once on the CPU (gpu.rs `front_row`), a u64 a pixel at the screen's width: the channels so far (bits 0-47), the no-dither bit (48), and what of the scene still shows (bits 49-63, Q14, 0 to 2^14), or `PASS` where nothing is in front.
pub const FRONT_AT: usize = 1 << 20;
/// The check's output (op 86's `4`): one phase's words, a u32 a pixel.
pub const CHECK_AT: usize = 33 << 20;
/// The layered kernel's words (gpu_layers.rs, step 4).
pub const L_AT: usize = 256 << 10;
/// The bake's tables for the layered kernel's noise (bake.rs `Bake::tables`): 2^16 f16, then 2^12 + 2 f32.
pub const LIGHT_AT: usize = 49 << 20;
pub const CODE_AT: usize = (49 << 20) + (128 << 10);
/// The present's tables (present.rs): each canvas code's light (`present::lin`, 2^16 + 2^4 f16, both sets'), and the panel's code by a light's f16 bits (2^16 u16).
pub const P_LIGHT_AT: usize = (49 << 20) + (256 << 10);
pub const P_CODE_AT: usize = (49 << 20) + (512 << 10);
/// The room's set's words (`set_words`) where the layered kernel reads them (it has no uniform slots to spare).
pub const P_SETS_AT: usize = (49 << 20) + (768 << 10);
/// A working value's g2t code (bake.rs `Bake::working_row`, the identity): 2^16 u16, by the value, which a window shown in working values (ferros_sys `window::WORKING`) is read thru.
pub const W_BAKE_AT: usize = (49 << 20) + (832 << 10);
const _: () = assert!(P_SETS_AT + 8 * SET_SLOTS as usize <= W_BAKE_AT && W_BAKE_AT + (2 << 16) <= SHARED_AT, "the working values' table lies past the sets' words and under the workgroup storage");

/// The roll-off on the GPU (present.rs, gpu_kernel.rs `present`): the literal tanh² (sqrt, exp, a reciprocal: three special-function ops a channel) when built with FERROS_PRESENT_EXACT, else the set's polynomial in r = q / (1 + q) as NEON runs it (one reciprocal and FMAs).
pub const PRESENT_EXACT: bool = option_env!("FERROS_PRESENT_EXACT").is_some();
/// The uniform slots a set's words take (`set_words`).
pub const SET_SLOTS: u8 = 8;
/// The layered kernel's workgroup storage, 2^`SHARED_ROOM_LOG2` bytes set aside (as compbench's, for every core's workgroups: about 3.2 MiB on the Pro).
pub const SHARED_AT: usize = 50 << 20;
pub const SHARED_ROOM_LOG2: u8 = 23;
/// The deck's kernels' words (gpu_deck.rs, 2^16 bytes of room): without the pucks' circles from `D_AT`, with them from `DI_AT`, half the room each.
pub const D_AT: usize = 512 << 10;
pub const DI_AT: usize = D_AT + (K_ROOM >> 1);
/// The deck's kernel with the pucks' circles and their fills (gpu_deck.rs `fill`), 2^16 bytes of room past the other two.
pub const DF_AT: usize = D_AT + K_ROOM;
/// The keys' kernel's words (gpu_keys.rs; docs/GPU.md "The keys"), 2^16 bytes of room past the deck's kernels', under the arrow table.
pub const KEYS_K_AT: usize = DF_AT + K_ROOM;
const _: () = assert!(KEYS_K_AT + K_ROOM <= ITEMS_AT, "the keys' kernel's room lies under the arrow table");
/// The block's size, log 2, for the compose's buffers alone (64 MiB, GPU-COMPOSE.md knob 20): the block grows past it to hold the deck's layers (`deck_layout`).
pub const BLOCK_LOG2: u32 = 26;

/// The deck's layers in the block (GPU-COMPOSE.md step 6, 2026-12-05): the canvas, an open circle's front layer (the sprite arena when no region is up), the wallpaper with its record, a scrolled page's ring (6.14), the wallpaper's second buffer (2026-12-11, main.rs `WALL_BACK`: a wallpaper is read into the one not shown and the layer flips to it) and the input windows docked under the deck (2026-12-11, main.rs `DOCK_BUF`: the system keyboard's pixels as the canvas holds a pixel, in front of everything of the deck's on its rows), in that order (`DECK_LAYERS` of them), where the GPU reads what the CPU draws.
/// With no region up the ring's layer is the deck's overlay (main.rs `over_frame`, docs/PUCK-LAYERS.md "The deck's overlay"): what the map draws in front of the deck (its drop targets), read as the text layer, in front of the pucks' circles.
pub const DECK_LAYERS: usize = 10 + CIRCLE_LAYERS;
/// And one past the keys', 2026-12-22: the layered windows' noise (gpu.rs `noise_job`), a screen of g2t codes the layered kernel writes alone (`lslot::SCREEN` bit 4) and the windows' kernel reads as an opaque window behind a layered window's pixel layers, so a layered window composes among other windows on the GPU.
/// And one past the card's, the same day: the keys' (main.rs `GKEYS_BUF`, docs/GPU.md "The keys"), a screen of canvas pixels the keys' kernel writes and the windows' kernel reads as a window in front of the keyboard's own.
/// One more since 2026-12-22, past the circles' room: the permission card's (main.rs `CARD_BUF`, docs/WINDOWS.md "The card"), a screen of canvas pixels the windows' kernel reads as a window between the input windows and the app's.
/// The layers that are the circles' own buffers' room (sized.rs), past the seven first.
/// WHY three: a circle's buffer is its square, and circles packed as close as circles go (0.9069 of the glass) have squares of 1.155 screens; each circle is drawn anew into room no arrow points at before the old is given back, so twice that at the worst moment, 2.31 screens. Three hold it. A view that still asks for more (a circle zoomed past the glass) is refused its sharper buffer and keeps the one it has: a refusal, not a ceiling on the deck.
pub const CIRCLE_LAYERS: usize = 3;

/// Where the deck's layers lie and how big the block must be, from the screen (no constant: a larger glass or another layer makes the block larger):
/// - a layer is a full screen of 8-byte pixels plus `extra` (the wallpaper's record past its pixels, main.rs `WallHeld`), in whole 2 MiB frames (the pool's unit, ferros_sys::gpu `FRAME`);
/// - the first starts at the first frame past the compose's buffers (the workgroups' storage, `SHARED_AT` and its room), the rest one after another;
/// - the block is the least power of two that holds the last (the kernel grows a block by its log 2, `gpu_block_ask`).
/// - the keys' tables (`keys_layout`: about 1.6 MiB on husky, the face's page most of it) follow the hit map.
/// - the tile lists (`tiles_bytes`) follow the last layer, in whole frames: 4 MiB on husky (3948 tiles of 32 pixels, the smallest), to 254 MiB, the block still 2^28.
/// On husky's 1344 by 2992: a layer 32 MiB (30.7 MiB of pixels and the record), the layers from 58 MiB to 282 MiB, the block 2^29, 512 MiB: the seventh layer (the open page's text, `page`, 2026-12-13) is the first the 2^28 block had no room for (six ended at 250 MiB), and a block grows by its log 2. On akita's 1080 by 2400: a layer 22 MiB, the layers to 212 MiB, the block 2^28 as before.
#[derive(Clone, Copy)]
pub struct DeckLayout {
    pub canvas: usize,
    /// The circles' buffers' room, `CIRCLE_LAYERS` layers.
    pub circles: usize,
    pub text: usize,
    pub wall: usize,
    pub ring: usize,
    pub wall_back: usize,
    pub input: usize,
    /// The open page's text (main.rs `PAGE_BUF`; owner, 2026-12-13, of the circles going back to their icons round a page: "Can we make sure that goes to the current puck buffer?"): a layer of its own, so the circles' buffers keep the arena (`text`) while a page is up and a flight samples both.
    pub page: usize,
    /// The permission card's layer (main.rs `CARD_BUF`), past the circles' room.
    pub card: usize,
    /// The keys' layer (main.rs `GKEYS_BUF`), past the card's.
    pub keys_layer: usize,
    /// The layered windows' noise (gpu.rs `noise_job`), past the keys'.
    pub noise_layer: usize,
    pub layer: usize,
    /// The tile lists (`tiles_bytes`), after the layers.
    pub tiles: usize,
    /// The hit map (hit.rs `MAP`: a u32 a pixel, 16 MiB on husky), after the tile lists, where the GPU reads it for the development view (gpu_view.rs).
    pub hit: usize,
    /// What the keys' kernel reads (`keys_layout`), after the hit map.
    pub keys: usize,
    pub log2: u32,
}

/// The tile lists (docs/PUCK-LAYERS.md "How a pixel finds the items over it"; the Pro, 2026-12-13, with every pixel testing every circle and glow: the GPU 7.4 ms a whole frame's job, 48 frames a second): the glass in tiles of 2^`TILE_LOG2` pixels a side, each naming the circles and the glows that reach it, so a pixel tests those alone.
/// Tile t (rows of tiles from the top, each row left to right) is two u32: where its list starts (entries from the lists' start) and [how many circles | how many glows << 16]. Its list is u16 entries: the circles' places in the arrow table, in the table's order (front first), then the glows' in the glow table, in its order.
/// The lists follow the tiles' words. Their room is every tile naming every circle and every glow, so no list is ever cut: `ITEMS_MAX` of each a tile.
/// The side a display starts with, and the smallest it may be set to (the room is sized for that one, `tiles_bytes`): the side is a job's uniform (`dslot::TILES_W`), so the Pro can be measured at 32, 64 and 128 without another build (owner, 2026-12-13: "do we try 32x32 and 128x128 and bench it?"; display op 86, gpu.rs `op`).
pub const TILE_LOG2: u32 = 6;
pub const TILE_LOG2_LEAST: u32 = 5;
/// The tiles across and down a glass, at tiles of 2^`log2` pixels a side.
pub const fn tiles(width: usize, height: usize, log2: u32) -> (usize, usize) {
    ((width + (1 << log2) - 1) >> log2, (height + (1 << log2) - 1) >> log2)
}
/// The tile lists for a job over rect (x0, y0, x1, y1) of a glass `width` across (gpu.rs `deck`, before each job; tools/compose-check): the words of every tile the rect touches, and their lists one after another from the lists' start. `items` is the arrow table (`ITEM_WORDS` a circle), `glows` the glow table.
/// A circle is named in a tile its disc reaches; a glow in a tile its ring of light reaches (the tile's nearest point inside the reach, its farthest outside the circle): a tile wholly inside a circle holds none of that circle's glow. Lengths in half pixels, as the kernel's tests.
/// Three passes over the entries, no scratch: the counts into the tiles' second words, the starts from their running sum, then the counts again as each entry is put at its tile's start plus what the tile holds so far.
/// Returns how many entries the lists hold in all (a measure: over the rect's tiles, the mean list).
/// `lift`: the entry of the circle composed in front of the text layer (`dslot::ONLY_D`'s second word), named in no tile: the kernel puts it under the accumulator by itself, before the text, and a tile that named it would have it composed a second time behind.
pub fn tile_lists(width: usize, log2: u32, rect: (i32, i32, i32, i32), items: &[u32], glows: &[[u32; GLOW_WORDS as usize]], lift: Option<u16>, tiles: &mut [u32], lists: &mut [u16]) -> u32 {
    let tw = (width + (1 << log2) - 1) >> log2;
    let (tx0, ty0, tx1, ty1) = (rect.0 >> log2, rect.1 >> log2, (rect.2 - 1) >> log2, (rect.3 - 1) >> log2);
    // The tiles of the rect a box (corner and side) reaches, each with how far its nearest and its farthest points lie from (cx, cy), squared, in half pixels: `f(tile, near, far)`.
    // WHY the max and min: the box's tiles within the rect's, the meet of two ranges of tiles; a box off the rect meets none (an empty range).
    let over = |x0: i32, y0: i32, side: i32, cx: f64, cy: f64, f: &mut dyn FnMut(usize, f64, f64)| {
        let (a0, b0, a1, b1) = ((x0 >> log2).max(tx0), (y0 >> log2).max(ty0), ((x0 + side - 1) >> log2).min(tx1), ((y0 + side - 1) >> log2).min(ty1));
        // A tile's span on an axis in half pixels, lo to hi, against the centre c: the gap to its nearest point (0 with c inside) and to its farthest end.
        let span = |t: i32, c: f64| {
            let (lo, hi) = (((t as i64) << (log2 + 1)) as f64, (((t as i64) + 1) << (log2 + 1)) as f64);
            (if c < lo { lo - c } else if c > hi { c - hi } else { 0. }, if c - lo > hi - c { c - lo } else { hi - c })
        };
        for ty in b0..=b1 {
            let (ny, fy) = span(ty, cy);
            for tx in a0..=a1 {
                let (nx, fx) = span(tx, cx);
                f(ty as usize * tw + tx as usize, nx * nx + ny * ny, fx * fx + fy * fy);
            }
        }
    };
    // Each circle's tiles, then each glow's, in the tables' order: `f(tile, glow?, its place in its table)`.
    let each = |f: &mut dyn FnMut(usize, bool, u16)| {
        for (n, e) in items.chunks_exact(ITEM_WORDS as usize).enumerate().filter(|(n, _)| lift != Some(*n as u16)) {
            let ((x0, y0), d) = (item_corner(e), item_side(e));
            // The circle in half pixels, as the tiles' reckoning is: its units are 2^-s of a pixel, s − 1 the entry's shift.
            let half = 1. / (1u32 << (e[item::RESAMPLE as usize] >> item::HALF_AT & item::HALF_MASK)) as f64;
            let rad = item_radius(e) as f64 * half;
            over(x0, y0, d, 2. * x0 as f64 + e[item::CX as usize] as i32 as f64 * half, 2. * y0 as f64 + e[item::CY as usize] as i32 as f64 * half, &mut |t, near, _| {
                if near < rad * rad {
                    f(t, false, n as u16);
                }
            });
        }
        for (n, g) in glows.iter().enumerate() {
            let rad = f32::from_bits(g[glow::RAD as usize]) as f64;
            let (in2, out2) = (rad * rad, rad * rad + f32::from_bits(g[glow::REACH as usize]) as f64);
            over(g[glow::X0 as usize] as i32, g[glow::Y0 as usize] as i32, g[glow::SIDE as usize] as i32, f32::from_bits(g[glow::CX2 as usize]) as f64, f32::from_bits(g[glow::CY2 as usize]) as f64, &mut |t, near, far| {
                if near < out2 && far > in2 {
                    f(t, true, n as u16);
                }
            });
        }
    };
    for ty in ty0..=ty1 {
        for tx in tx0..=tx1 {
            tiles[2 * (ty as usize * tw + tx as usize) + 1] = 0;
        }
    }
    each(&mut |t, glow, _| tiles[2 * t + 1] += if glow { 1 << 16 } else { 1 });
    let mut at = 0u32;
    for ty in ty0..=ty1 {
        for tx in tx0..=tx1 {
            let t = ty as usize * tw + tx as usize;
            tiles[2 * t] = at;
            at += (tiles[2 * t + 1] & 0xFFFF) + (tiles[2 * t + 1] >> 16);
            tiles[2 * t + 1] = 0;
        }
    }
    // The circles all come before the glows (`each`), so a tile's circles are counted whole when its first glow is placed after them.
    each(&mut |t, glow, n| {
        let w = tiles[2 * t + 1];
        lists[(tiles[2 * t] + (w & 0xFFFF) + (w >> 16)) as usize] = n;
        tiles[2 * t + 1] = w + if glow { 1 << 16 } else { 1 };
    });
    at
}

/// The tile lists' bytes for a glass: the tiles' words, then the lists' room, at the smallest tile (`TILE_LOG2_LEAST`), which has the most.
pub const fn tiles_bytes(width: usize, height: usize) -> usize {
    let (tw, th) = tiles(width, height, TILE_LOG2_LEAST);
    tw * th * (8 + 2 * 2 * ITEMS_MAX as usize)
}

/// What the keys' kernel reads, in the block (docs/GPU.md "The keys"; gpu_keys.rs, keys_fill.rs), bytes from the block's start, each start a multiple of 64:
/// - the job's resource table (one entry), the two descriptors it names (the face's page as a texture, then its sampler) and the page's plane, as tools/compose-check lays them for the same kernel;
/// - the keys' records (`keys_fill::KEYS` of `KEY_WORDS` u32) and the columns' two f32 (`kslot::COLT`), which change with the keyboard;
/// - the labels' columns (`kslot::COLS`, a u16 a screen column for each of the five rows) and their glyphs' records (`kslot::GLYPHS`);
/// - the face's page of distances (tools/glyph-table: `PAGE_W` u16 a row), summed from its differences once at the display's start.
#[allow(dead_code)]
#[derive(Clone, Copy)]
pub struct KeysLayout {
    pub table: usize,
    pub descs: usize,
    pub plane: usize,
    pub keys: usize,
    pub colt: usize,
    pub cols: usize,
    pub glyphs: usize,
    /// The glyphs' records' room, in records.
    pub glyph_room: usize,
    pub page: usize,
    pub end: usize,
}

/// The keys' tables from `at` for a glass `width` pixels wide and a page of `page` bytes.
/// The glyphs' room is a record a screen column of each of the five rows and the fill's four guards: a column names one glyph (`kslot::COLS`), so a row shows at most its width of them, and a fill that asks for more is refused (keys_fill.rs `fill`), nothing cut short.
pub const fn keys_layout(at: usize, width: usize, page: usize) -> KeysLayout {
    let table = at;
    let descs = table + 64;
    let plane = descs + 64;
    let keys = plane + 64;
    let colt = keys + KEY_RECORDS * KEY_WORDS as usize * 4;
    let cols = colt + (8 * width).next_multiple_of(64);
    let glyphs = cols + (10 * width).next_multiple_of(64);
    let glyph_room = 5 * width + 4;
    let page_at = glyphs + (glyph_room * LETTER_WORDS as usize * 4).next_multiple_of(64);
    KeysLayout { table, descs, plane, keys, colt, cols, glyphs, glyph_room, page: page_at, end: page_at + page }
}

/// `keys_page`: the bytes of the face's page of distances (the display's build knows them, build.rs).
pub fn deck_layout(width: usize, height: usize, extra: usize, keys_page: usize) -> DeckLayout {
    let frame = 1usize << 21;
    let layer = (width * height * 8 + extra).next_multiple_of(frame);
    let base = (SHARED_AT + (1 << SHARED_ROOM_LOG2)).next_multiple_of(frame);
    let tiles = base + DECK_LAYERS * layer;
    let hit = tiles + tiles_bytes(width, height).next_multiple_of(frame);
    let keys = hit + (width * height * 4).next_multiple_of(frame);
    let end = keys_layout(keys, width, keys_page).end;
    DeckLayout { canvas: base, text: base + layer, wall: base + 2 * layer, ring: base + 3 * layer, wall_back: base + 4 * layer, input: base + 5 * layer, page: base + 6 * layer, circles: base + 7 * layer, card: base + (7 + CIRCLE_LAYERS) * layer, keys_layer: base + (8 + CIRCLE_LAYERS) * layer, noise_layer: base + (9 + CIRCLE_LAYERS) * layer, layer, tiles, hit, keys, log2: usize::BITS - (end - 1).leading_zeros() }
}


/// A front pixel with nothing in front of the scene: the scene goes out as it came, its own no-dither bit kept (main.rs `glass_front`'s early return).
pub const PASS: u64 = 0x7FFF << 49;

/// The windows' table (gpu_kernel.rs step 1; owner, 2026-12-22: "Can we not do five hundred layers on the GPU?"): an entry a window or layer a job composes, frontmost first, `WIN_WORDS` u32 each (`win::*`), as many as are up; the kernel walks it, so no count is built into it.
/// In the block from `WIN_TABLE_AT`, past the thresholds and under the layered kernel's words: room for 3872 entries, which gpu.rs holds against the surfaces a display has (`table_put`).
pub const WIN_TABLE_AT: usize = BLUE_AT + (4 << 10);
pub const WIN_TABLE_ROOM: usize = L_AT - WIN_TABLE_AT;
pub const WIN_WORDS: usize = 1 << 3;
/// An entry's words: its pixel 0 as a u64 index from its base (an app's surface from `slot::SURF`, a layer of the display's own from `slot::OWN`); its flags (bit 0 opaque, bit 1 absolute (ferros_sys `window::ABSOLUTE`), bit 2 fluor's G2t16 (α and darkness) rather than g2t codes, bit 3 working values (ferros_sys `window::WORKING`), each channel read thru `WBAKE`'s table, bit 4 canvas pixels (draw.rs `Px`: the card's layer, the keys'), bit 5 a layer of the display's own, bit 6 the panel's own codes (ferros_sys `window::PANEL`): where nothing stands in front, its codes go to the panel past the present, bit 7 nothing but black (a layered window past its noise: its channels 0 whatever the entry's pixels hold), bit 8 a layered window's pixel layer (layered.rs: a see-through pixel adds nothing though the layer is opaque, and its pixels carry no no-dither bit)); its rect [x0 | y0 << 16], [x1 | y1 << 16]; its ring's rect [x0 | x1 << 16], [y0 | y1 << 16]; the ring's origin.
pub mod win {
    pub const PIXEL0: i16 = 0;
    pub const FLAGS: i16 = 1;
    pub const RECT0: i16 = 2;
    pub const RECT1: i16 = 3;
    pub const RING0: i16 = 4;
    pub const RING1: i16 = 5;
    pub const ORIGIN: i16 = 6;
}

/// The kernel's uniform slots (the caller's: the kernel's own constants follow from `RESERVED`).
pub mod slot {
    /// The phase's word 0 (the job's phase, or the check's buffer).
    pub const PHASE: u8 = 0;
    /// The front layer's pixel 0.
    pub const FRONT: u8 = 1;
    /// The thresholds.
    pub const BLUE: u8 = 2;
    /// [x0 | y0 << 16][x1 | y1 << 16]: the owed rect.
    pub const RECT: u8 = 3;
    /// [16-pixel blocks a row][1 / that, f32 bits]: the grid's shape (a warp a block, rows of blocks one after another).
    pub const GRID: u8 = 4;
    /// [the screen's width][the phase's turn of the thresholds (neon.rs `TURN`) | bit 4 the frame alone (the capture's job, gpu.rs `SCENE_ONLY`: each pixel as it stands before the present, its g2t codes and its no-dither bit, two words at `PHASE`, eight bytes a pixel, and no phase word) | the channels' masks << 8 (a byte each, R G B: G#FF on, 0 off)].
    pub const SCREEN: u8 = 5;
    /// The windows' table's word 0 (`WIN_TABLE_AT`).
    pub const WINS: u8 = 6;
    /// The bases an entry's pixel 0 is reckoned from: the apps' surfaces' (surface 0's first byte in the GPU's view) and the display's own block's.
    pub const SURF: u8 = 7;
    pub const OWN: u8 = 8;
    /// [the table's entries][0].
    pub const COUNT: u8 = 9;
    /// The present (present.rs, gpu_kernel.rs `Present`): the light table (`P_LIGHT_AT`), the code table (`P_CODE_AT`), the room's set's words and the absolute windows' (`set_words`, `SET_SLOTS` each).
    pub const PLIGHT: u8 = 10;
    pub const PCODE: u8 = PLIGHT + 1;
    pub const SET: u8 = PCODE + 1;
    pub const SET_ABS: u8 = SET + super::SET_SLOTS;
    /// The working values' table (`W_BAKE_AT`).
    pub const WBAKE: u8 = SET_ABS + super::SET_SLOTS;
    pub const RESERVED: u8 = WBAKE + 1;
}

/// The deck's kernel's uniform slots (gpu_deck.rs, step 6).
pub mod dslot {
    /// As the step 2 kernel's: the phase, the front layer, the thresholds, the owed rect, the grid, the screen word.
    pub const PHASE: u8 = 0;
    pub const FRONT: u8 = 1;
    pub const BLUE: u8 = 2;
    pub const RECT: u8 = 3;
    pub const GRID: u8 = 4;
    pub const SCREEN: u8 = 5;
    /// The deck's layers' pixel 0: the canvas, an open circle's text, the wallpaper.
    pub const CANVAS: u8 = 6;
    pub const TEXT: u8 = 7;
    pub const WALL: u8 = 8;
    /// [bit 0 the text is up, bit 1 the wallpaper is there, bit 2 the ring is, bit 3 input windows are docked (`INPUT`), bits 5 to 9 a measure (gpu.rs `op`: no canvas read, no front read, no present, no circles, no glows), bit 4 the scene alone (the capture's job, gpu.rs `SCENE_ONLY`: each pixel's scene as the canvas holds a pixel, two words at `PHASE`, eight bytes a pixel, no front over it and no present)][the screen's height, the canvas ring's rows].
    pub const LAYERS: u8 = 9;
    /// The scrolled page's ring (6.14): its pixel 0, and [its rows y0 | y1 << 16][the scroll's place in it, 0 to y1 − y0].
    pub const RING: u8 = 10;
    pub const RINGB: u8 = 11;
    /// The canvas as a ring (6.15): [ox][oy], screen pixel (x, y) at canvas pixel ((x + ox) mod W, (y + oy) mod H), each in [0, W) and [0, H).
    pub const CANVAS_OFF: u8 = 12;
    /// The present, the room's set alone (`set_words`).
    pub const PLIGHT: u8 = 13;
    pub const PCODE: u8 = 14;
    pub const SET: u8 = 15;
    /// The pucks' circles (docs/PUCK-LAYERS.md "An item"): the arrow table's entry 0 (`ITEMS_AT`), [how many entries][the edge's curve: 0 fluor's linear ramp, else the smoothstep (preference 8, `ferros_sys::PREF_EDGES`)], and the pucks' squares' base in the GPU's view (ferros_sys::gpu `PUCKS_VA`).
    pub const ITEMS: u8 = SET + super::SET_SLOTS;
    pub const ITEMN: u8 = ITEMS + 1;
    pub const PUCKS: u8 = ITEMN + 1;
    /// The rows the text layer holds anything on, two bands: [y0 | y1 << 16][y0 | y1 << 16], a band with y0 = y1 empty.
    /// An open circle's text names every row in the first; the deck's overlay (main.rs `over_frame`) names the rows its ops reach at the top of the glass and at the bottom, so the rows between read nothing of the layer.
    pub const TEXTB: u8 = PUCKS + 1;
    /// The input windows docked under the deck (WINDOWS.md "The deck's text fields" step 3; main.rs `DOCK_BUF`): the layer's pixel 0, a canvas pixel each at the screen's width (R | G << 16, B | α << 16, premultiplied), and [its rows y0 | y1 << 16][0]. In front of the text and everything behind it, under the front layer (the bars and the glass's edge).
    pub const INPUT: u8 = TEXTB + 1;
    pub const INPUTB: u8 = INPUT + 1;
    /// A puck's flip (docs/PUCK-LAYERS.md "A flip"; owner, 2026-12-11, of the fade view showing the square round a puck redrawn: "I thought we were doing a pick and sample straight thru the internal section only"): [the circle's square's corner x][y] (as the arrow table holds them) and [its side d][0]. With d not 0 the job writes only the pixels inside that circle (q4 < d², the interior and the ring), and nothing of the square's corners or the rect's margin; with d = 0 it writes its whole rect. Read by the kernels with the circles alone.
    pub const ONLY: u8 = INPUTB + 1;
    /// `ONLY_D`'s second word, the lifted circle (docs/PUCK-LAYERS.md "The lifted circle"; owner, 2026-12-23): 0 none, else one more than its entry in the arrow table. That circle is composed in front of the text layer (on the deck the map's drop targets), every other behind it, and no tile's list names it (`tile_lists`).
    pub const ONLY_D: u8 = ONLY + 1;
    /// The tile lists (`TILE_LOG2`): the tiles' words' address, and the lists' (u16 entries).
    pub const TILES: u8 = ONLY_D + 1;
    pub const TILE_LISTS: u8 = TILES + 1;
    /// [the tiles across the glass][a tile's side, log 2].
    pub const TILES_W: u8 = TILE_LISTS + 1;
    /// [how many of the arrow table's first entries stand in front of a scrolled page's ring (a page's orbs, puck.rs `table`; docs/PUCK-LAYERS.md "An orb")][the rows they are composed on, y0 | y1 << 16]: the ring's rows while the page is a ring, or the page's band while the page is drawn into the canvas (its circle moving: main.rs `ORB_PLAIN`), and no row with neither. They go under the accumulator before the ring is read, and the walk behind passes them by.
    pub const FRONTN: u8 = TILES_W + 1;
    pub const RESERVED: u8 = FRONTN + 1;
}

/// The lettering kernel's uniform slots (gpu_letters.rs; docs/GPU.md "The glyph tables").
#[allow(dead_code)]
pub mod tslot {
    /// The layer written: its pixel 0, a canvas pixel each at the screen's width.
    pub const OUT: u8 = 0;
    /// [x0 | y0 << 16][x1 | y1 << 16]: the run's rect, and the grid's shape as the deck's kernel's.
    pub const RECT: u8 = 1;
    pub const GRID: u8 = 2;
    /// [the screen's width][0].
    pub const SCREEN: u8 = 3;
    /// The run's columns: a u16 a pixel column of the rect, the record before the glyph whose pen slot the column lies in (so that record and the two after it are the glyph's left neighbour, the glyph and its right neighbour).
    pub const COLS: u8 = 4;
    /// The run's records, `LETTER_WORDS` f32 each: the glyph's box on the glass (left, top, pixels), its box in the page (left, top, width, height, texels). The first and the last are guards: a box of one texel that reads far outside.
    pub const GLYPHS: u8 = 5;
    /// [texels a pixel, f32][the page's value to pixels of distance, f32: twice the span in texels times the pixels a texel].
    pub const SCALE: u8 = 6;
    /// The letters' colour as the canvas holds a pixel (R | G << 16, B | α << 16, premultiplied).
    pub const COLOUR: u8 = 7;
    /// The page and its sampler (valhall `tex_handle`).
    pub const PAGE: u8 = 8;
    pub const RESERVED: u8 = 9;
}
/// The keys' kernel's uniform slots (gpu_keys.rs; docs/GPU.md "The keys"). `OUT` to `SCREEN`, `COLS`, `GLYPHS` and `PAGE` are the lettering kernel's own numbers, since the labels are lettered by its `coverage_at`.
#[allow(dead_code)]
pub mod kslot {
    pub const OUT: u8 = super::tslot::OUT;
    pub const RECT: u8 = super::tslot::RECT;
    pub const GRID: u8 = super::tslot::GRID;
    pub const SCREEN: u8 = super::tslot::SCREEN;
    /// The labels' columns: a u16 a screen column for each of the five rows of keys (the four rows of hexes, then the bar), row r's from r times the screen's width, as `tslot::COLS` names a run's.
    pub const COLS: u8 = super::tslot::COLS;
    pub const GLYPHS: u8 = super::tslot::GLYPHS;
    /// Two f32 a screen column: how far the column is moved down onto the circle (honeycomb `sag`), and the keyboard's black surround's top there (`surround_top`), pixels.
    pub const COLT: u8 = 6;
    /// The keys' records, `KEY_WORDS` words each (`key::*`), the hexes' rows then the bar's ten cells: record 10 r − ⌊r / 2⌋ + c for column c of row r.
    pub const KEYS: u8 = 7;
    pub const PAGE: u8 = super::tslot::PAGE;
    /// The honeycomb, f32 pixels: [the column pitch][its reciprocal], [the row pitch][its reciprocal], [the top row's centre line][a key's half width], [the bar's foot at the screen's edge][0].
    pub const PITCH_X: u8 = 9;
    pub const PITCH_Y: u8 = 10;
    pub const TOP: u8 = 11;
    pub const FOOT: u8 = 12;
    /// The shift key's mark, an upright triangle: [its centre's x][its centre's y], [its height][0] (f32 pixels), and its colour as the canvas holds a pixel (all 0 for none).
    pub const MARK: u8 = 13;
    pub const MARK_SIZE: u8 = 14;
    pub const MARK_COLOUR: u8 = 15;
    pub const RESERVED: u8 = 16;
}
/// A key's record (`kslot::KEYS`): six colours as the canvas holds a pixel, two words each (its face, whole; the bevel's four lines, top-left, the half light, the half shadow, bottom-right; its label's), then four f32: its left and right sides (pixels), and its label's scale as `tslot::SCALE` (texels a pixel, the page's value to pixels of distance).
#[allow(dead_code)]
pub mod key {
    pub const FACE: i16 = 0;
    pub const LINES: i16 = 2;
    pub const LABEL: i16 = 10;
    pub const LEFT: i16 = 12;
    pub const RIGHT: i16 = 13;
    pub const TPP: i16 = 14;
    pub const GAIN: i16 = 15;
}
#[allow(dead_code)]
pub const KEY_WORDS: u32 = 1 << 4;
/// The records the keys take: the four rows of hexes (10, 9, 10 and 9 keys), then the bar's ten cells.
pub const KEY_RECORDS: usize = 48;

/// A lettering record's words (`tslot::GLYPHS`): 2^3 f32, the six above and two unused.
#[allow(dead_code)]
pub const LETTER_WORDS: u32 = 1 << 3;

/// The arrow table (docs/PUCK-LAYERS.md "The flip: the arrow"): an entry a circle the deck's kernel composes (a puck's from its square, any other from the buffer the display keeps at its size, sized.rs), `ITEM_WORDS` u32 each, the smallest circle first; written by the render thread before each deck job (no job is in flight then: each is waited for), read by the deck's kernel.
/// The entry's words (`item::*`), all integers: the circle's square on the glass (its corner, floored, and its side d, the shown diameter), d² and (d − 2)² (the ring's outer and inner bounds on q4), ⌊2^32 / (4d − 4)⌋ (the ring's ramp by a multiply), the puck's square (its pixel 0 as a u64 index from `PUCKS`, its side, the stride), whether it is resampled, the resample's transform (Q16), and the plane's colour under it (the canvas's pixel: R | G << 16, B | α << 16).
pub const ITEMS_AT: usize = 768 << 10;
/// The deck's textures (valhall::tex), which its kernel with the circles samples a resampled square thru: the job's resource table (one entry, 64-aligned), the descriptors it names (the sampler, then a texture an item: `TEX_FIRST` + i is item i's), and each texture's plane, which points at the puck's square where it lies in the GPU's view of the pucks' slots. Past the arrow table and its fills (48 KiB with `ITEMS_MAX` at 2^8), the descriptors 8224 bytes and the planes 8 KiB, all under `FRONT_AT`. Written by gpu.rs `deck` with the arrow table, before each job.
pub const TEX_TABLE_AT: usize = ITEMS_AT + (64 << 10);
pub const TEX_DESCS_AT: usize = TEX_TABLE_AT + 64;
pub const TEX_PLANES_AT: usize = TEX_TABLE_AT + (16 << 10);
const _: () = assert!(((GLOWS_WORD + ITEMS_MAX * GLOW_WORDS) * 4) as usize <= TEX_TABLE_AT - ITEMS_AT && TEX_DESCS_AT + 32 * (TEX_FIRST + ITEMS_MAX) as usize <= TEX_PLANES_AT && TEX_PLANES_AT + 32 * ITEMS_MAX as usize <= FRONT_AT, "the arrow table, its fills, the glows, the descriptors and the planes each end before the next begins");
/// The descriptors: the sampler at 0, item i's texture at `TEX_FIRST` + i.
#[allow(dead_code)]
pub const TEX_SAMPLER: u32 = 0;
pub const TEX_FIRST: u32 = 1;
/// Item 0's handle (valhall `tex_handle`: the table 0, the texture's index at bit 16, the sampler's at bit 0): item i's is this plus i << 16, the index's field holding `TEX_FIRST` + `ITEMS_MAX` with room (10 bits).
#[allow(dead_code)]
pub const TEX_HANDLE: u32 = TEX_FIRST << 16;
pub const ITEM_WORDS: u32 = 16;
/// The most entries: every circle a scene can hold (main.rs `SCENE`: a circle's index is a byte), the walk's bound recorded into the kernel (valhall's `iterate` takes it at record time; the walk ends at the table's own count). 2^4, the pucks alone, until 2026-12-13.
pub const ITEMS_MAX: u32 = 1 << 8;
pub mod item {
    /// The corner of the whole pixels the entry reaches on the glass: x in the low 16 bits, y above (`item_corner`). Never left of or above the glass (`item_room` cuts the circle's box to the glass), and a glass's side is under 2^15 or the circle has no entry.
    pub const AT: u32 = 0;
    /// The ring's width in the squared distance, W (2R − W): a pixel is whole where R² − q is at least it. The radius comes back from it exactly (`item_radius`).
    pub const RING: u32 = 1;
    /// The side of the entry's square in its low 16 bits (`item_side`), and the whole word the top of the test's window (`item_room`): pixel (i, j) is in the circle where R² − q, taken modulo 2^32, is under it.
    pub const D: u32 = 2;
    /// The circle itself, placed finer than a pixel (owner, 2026-12-13: "do implement the subpixel"), in whole numbers (owner, the same day: "I'd perfer not to do anything float"): its centre from the square's corner and its radius, in 2^-s of a pixel, s the entry's (`HALF_AT`): 8 for a radius under 128 pixels, one less each time the radius doubles, so the radius is under 2^15 units and a pixel's squared distance fits 32 bits. `AT` and `D` are the whole pixels of the glass the entry reaches (`item_room`); the centre may lie outside them, so `CX` and `CY` are two's complement, and past 2^15 units of radius the units stay half pixels (`item_room`).
    pub const CX: u32 = 3;
    pub const CY: u32 = 4;
    /// R² modulo 2^32, R the radius in the entry's units.
    pub const RR: u32 = 5;
    pub const SQUARE: u32 = 6;
    pub const SIDE: u32 = 7;
    /// The entry's kind: bit 1 `OWN` (the inside read from a buffer of the display's own in its block, else from a puck's square in the pucks' slots), bit 2 `FILLED` (a fill under the square's pixel), bit 3 `PAGE` (the buffer is the open page's text layer), from bit 8 (`HALF_AT`) s − 1, the shift that puts a doubled pixel coordinate into the circle's units, and from bit 16 (`WHOLE_AT`) how much of the circle shows. Every inside is read thru the sampler and the entry's transform, always (owner, 2026-12-13: "Force all thru the sampler always"): a square shown at its own side and turn has the transform of no change.
    pub const RESAMPLE: u32 = 8;
    /// The display's own buffer at the circle's size (sized.rs; owner, 2026-12-13: "a second buffer that tracks the size of the deck item ... This second buffer is what the live deck circle interior points to"): canvas pixels (R | G << 16, B | α << 16, premultiplied), so no darkness is turned to light; `SQUARE` is its pixel 0 as a u64 index from the arrow table's start (`dslot::ITEMS`), its rows as a puck's square's.
    pub const OWN: u32 = 2;
    /// What lies under the square's pixel is a fill (ferros_puck::fill's week spiral), worked out at the pixel from fill entry i's words; else the plane's colour.
    pub const FILLED: u32 = 4;
    pub const HALF_AT: u32 = 8;
    /// s − 1 is 0 to 7; its field is the byte from `HALF_AT`.
    pub const HALF_MASK: u32 = 0xFF;
    /// The buffer is not a square: the open page's text layer, a glass wide and high, its rows a glass's width apart, and `SIDE` holds its width in the low 16 bits and its height above them (a glass's sides are under 2^16: main.rs refuses one past 4096).
    pub const PAGE: u32 = 8;
    /// From bit 16, how much of the circle shows, Q15 (2^15 whole): its coverage at every pixel is scaled by it. Whole for every circle but in a flight to or from an open page, where the page's circle holds the flight's fade and the deck's circles what the fade leaves (`item_whole`).
    pub const WHOLE_AT: u32 = 16;
    /// u = U0 + i · CU − j · SU, v = V0 + i · SU + j · CU: glass pixel (i, j) of the circle's square at buffer pixel index (u, v), Q16, two's complement (`item_place`).
    pub const U0: u32 = 9;
    pub const V0: u32 = 10;
    pub const CU: u32 = 11;
    pub const SU: u32 = 12;
    pub const PLANE_LO: u32 = 13;
    pub const PLANE_HI: u32 = 14;
    /// The ring's ramp: ⌊2^32 / (W (2R − W))⌋, W = 2^s a pixel in the circle's units, the divisor the squared distance's span across the one-pixel ring (docs/PUCK-LAYERS.md "The per-pixel test").
    pub const RECIP: u32 = 15;
}

/// An entry's corner on the glass (`item::AT`).
pub fn item_corner(e: &[u32]) -> (i32, i32) {
    ((e[item::AT as usize] & 0xFFFF) as i32, (e[item::AT as usize] >> 16) as i32)
}

/// The side of an entry's square (`item::D`'s low 16 bits).
pub fn item_side(e: &[u32]) -> i32 {
    (e[item::D as usize] & 0xFFFF) as i32
}

/// An entry's radius in its own units, from the ring's width W (2R − W), W = 2^s: exact, the width being a whole multiple of W and their quotient and W both even.
pub fn item_radius(e: &[u32]) -> u64 {
    let wide = 2u64 << (e[item::RESAMPLE as usize] >> item::HALF_AT & item::HALF_MASK);
    (e[item::RING as usize] as u64 / wide + wide) / 2
}

/// A circle's whole numbers for the kernel's test (gpu_deck.rs `item`): the corner and side of the glass's pixels it reaches, s (its units 2^-s of a pixel), its centre from that corner and its radius in those units, and the window's top's high 16 bits (the word's low 16 are the side).
pub struct Room {
    pub x0: i64,
    pub y0: i64,
    pub d: i64,
    pub s: u32,
    pub cx: i64,
    pub cy: i64,
    pub r: i64,
    pub top: u32,
}


/// The room a circle centred (cx, cy) with radius r (Q8 pixels, r at least a pixel) has in the kernel's 32-bit test on a glass gw by gh, or None where it has none (the circle is then not the GPU's: sized.rs `place`, puck.rs `arrow`, a refusal and not a wrong pixel).
/// The test is E = R² − q modulo 2^32, q the squared distance of the pixel's centre from the circle's: inside where E is 0 or more (a pixel at E = 0 has the ring's coverage 0 and adds nothing), whole where E is at least the ring's W (2R − W). Only the pixels the kernel visits matter: those of the entry's square that lie on the glass. Over them E runs from `emin` to `emax`, worked out here in 64 bits; while a top lies over emax and no higher than 2^32 plus the lesser of emin and 0, E modulo 2^32 is under it for every pixel inside and at or over it for every pixel outside (an outside pixel's E lies from emin to −1, so from 2^32 + emin up). The top is a whole 2^16 over emax with the square's side in its low 16 bits (one word, the kernel's two compares), so the window gives up under 2^17 of its 2^32. Until 2026-12-13 the test was q < R² with q itself under 2^32, which held a radius under 16384 pixels; the owner that day, of the ceiling: "All the things".
/// The square is the circle's box cut to the glass (so a pixel's index in it is under the glass's side, and the buffer's place worked out from it keeps its 16 bits of fraction), its side the longer of the cut box's two.
/// A square wholly inside the circle's interior takes the numbers of a stand-in circle that holds every pixel of it whole (centred on the square, radius its two sides' sum and one, in half pixels): the true E there may be far past 2^32.
/// The units are the finest the radius is under 2^15 in (s 8 under 128 pixels, one less each doubling), as before, then coarser while the window does not hold, to half pixels (a pixel's centre is whole in nothing coarser).
/// On a glass 1344 by 2992 the window holds at half pixels for every radius under some 160000 pixels wherever the edge crosses; past that it depends on where, and None is the answer where it does not.
pub fn item_room(gw: i64, gh: i64, cx: i64, cy: i64, r: i64) -> Option<Room> {
    // A glass's side past 2^15: the corner's 16 bits and the stand-in's radius would not hold. No such glass exists; a refusal if one does.
    if gw >= 1 << 15 || gh >= 1 << 15 {
        return None;
    }
    let (bx, by, bd) = item_box(cx, cy, r);
    let (bx, by, bd) = (bx as i64, by as i64, bd as i64);
    // WHY the max and min: the box's pixels that lie on the glass, the meet of two ranges; the kernel visits no other.
    let (x0, y0, x1, y1) = (bx.max(0), by.max(0), (bx + bd).min(gw), (by + bd).min(gh));
    // An entry no pixel is in (side 0, top 0).
    let none = Room { x0: 0, y0: 0, d: 0, s: 1, cx: 0, cy: 0, r: 2, top: 0 };
    if x1 <= x0 || y1 <= y0 {
        return Some(none);
    }
    let d = if x1 - x0 > y1 - y0 { x1 - x0 } else { y1 - y0 };
    // The pixels visited: the square's on the glass.
    let (nx, ny) = ((x0 + d).min(gw) - x0, (y0 + d).min(gh) - y0);
    // E's least and most over the visited pixels' centres, for a centre (cu, cv) and radius rs in units of 2^-s of a pixel.
    // In 128 bits: the caller's numbers are a camera's, and a centre far off the glass squares past 64.
    let range = |s: u32, cu: i64, cv: i64, rs: i64| {
        let (cu, cv, rs) = (cu as i128, cv as i128, rs as i128);
        // An axis: the centres are at (2i + 1) << (s − 1) for i from 0 to n − 1; the least and the most of the squared gap to c.
        let axis = |n: i64, c: i128| {
            let n = n as i128;
            let at = |i: i128| ((2 * i + 1) << (s - 1)) - c;
            // The centre's own pixel on the axis, held to the visited ones (WHY: the nearest of a range to a point outside it is the range's end); the least gap is there or at the next.
            let i = (c >> s).max(0).min(n - 1);
            let j = (i + 1).min(n - 1);
            let (a, b, lo, hi) = (at(i) * at(i), at(j) * at(j), at(0) * at(0), at(n - 1) * at(n - 1));
            (if a < b { a } else { b }, if lo > hi { lo } else { hi })
        };
        let ((nx0, fx), (ny0, fy)) = (axis(nx, cu), axis(ny, cv));
        (rs * rs - fx - fy, rs * rs - nx0 - ny0)
    };
    let mut s = 8u32;
    while s > 1 && r >> (8 - s) >= 1 << 15 {
        s -= 1;
    }
    loop {
        let (cu, cv, rs) = ((cx - (x0 << 8)) >> (8 - s), (cy - (y0 << 8)) >> (8 - s), r >> (8 - s));
        let (emin, emax) = range(s, cu, cv, rs);
        if emin >= ((1i64 << s) * (2 * rs - (1 << s))) as i128 {
            // Wholly in the interior: the stand-in, in half pixels. Its radius is at most 2^16 − 1 (each side under 2^15), so its E is under 2^32.
            let (cu, cv, rs) = (nx, ny, nx + ny + 1);
            let (_, emax) = range(1, cu, cv, rs);
            // A glass near 2^15 a side: the stand-in's E leaves no whole 2^16 over it.
            let top = (emax >> 16) + 1;
            return (top < 1 << 16).then_some(Room { x0, y0, d, s: 1, cx: cu, cy: cv, r: rs, top: top as u32 });
        }
        if emax < 0 {
            // No visited pixel is in the circle.
            return Some(none);
        }
        // The top's word is under (top + 1) << 16, which must not pass 2^32 + the lesser of emin and 0 (WHY the min: above).
        let top = (emax >> 16) + 1;
        if (top + 1) << 16 <= (1i128 << 32) + emin.min(0) {
            return Some(Room { x0, y0, d, s, cx: cu, cy: cv, r: rs, top: top as u32 });
        }
        if s == 1 {
            return None;
        }
        s -= 1;
    }
}

/// Whether a circle has an entry on a glass gw by gh (`item_room`).
pub fn item_fits(gw: i64, gh: i64, cx: i64, cy: i64, r: i64) -> bool {
    item_room(gw, gh, cx, cy, r).is_some()
}

/// The whole pixels that hold a circle centred (cx, cy) with radius r (Q8 pixels): the corner, floored, and a side that holds the circle wherever in a pixel its edge begins.
pub fn item_box(cx: i64, cy: i64, r: i64) -> (i32, i32, u32) {
    (((cx - r) >> 8) as i32, ((cy - r) >> 8) as i32, (((2 * r + 255) >> 8) + 1) as u32)
}

/// An entry's place words (`X0`, `Y0`, `D`, `CX`, `CY`, `R`, the shift in `RESAMPLE`, `RECIP`, `U0`, `V0`, `CU`, `SU`; `RESAMPLE`'s other bits are cleared) for a circle centred (cx, cy) with radius r on a glass gw by gh (Q8 pixels, r at least a pixel and `item_fits`: it panics where the circle has no room), read from a buffer in which the same circle is centred (bcx, bcy) with radius br (Q8 texels), turned (kc, ks) (the cosine and sine of the turn from the glass's face to the buffer's).
/// A glass point p from the circle's centre lies in the buffer at (bcx, bcy) + (br / r) · turn(p). With the buffer drawn for this very circle (br = r, no turn, the same part of a pixel) that is glass pixel (i, j) at texel (i, j) to the bit: the origin 0 and a step of 2^16.
pub fn item_place(w: &mut [u32], gw: i64, gh: i64, cx: i64, cy: i64, r: i64, bcx: i64, bcy: i64, br: i64, kc: f32, ks: f32) {
    let Room { x0, y0, d, s, cx: cu, cy: cv, r: rs, top } = item_room(gw, gh, cx, cy, r).unwrap();
    let (fxq, fyq) = (cx - (x0 << 8), cy - (y0 << 8));
    let (rs, wide) = (rs as u64, 1u64 << s);
    w[item::AT as usize] = x0 as u32 | (y0 as u32) << 16;
    w[item::RING as usize] = (wide * (2 * rs - wide)) as u32;
    w[item::D as usize] = d as u32 | top << 16;
    w[item::CX as usize] = cu as u32;
    w[item::CY as usize] = cv as u32;
    w[item::RR as usize] = (rs * rs) as u32;
    w[item::RESAMPLE as usize] = (s - 1) << item::HALF_AT | (1 << 15) << item::WHOLE_AT;
    // The divisor is at least W² (4 or more): r is at least a pixel, so R is at least W and 2R − W at least W.
    w[item::RECIP as usize] = ((1u64 << 32) / (wide * (2 * rs - wide))) as u32;
    let q8 = 1. / (1 << 8) as f32;
    let k = br as f32 / r as f32;
    // Pixel (0, 0)'s centre from the circle's.
    let (ox, oy) = (0.5 - fxq as f32 * q8, 0.5 - fyq as f32 * q8);
    let q16 = |v: f32| (v * (1 << 16) as f32) as i32 as u32;
    w[item::U0 as usize] = q16(bcx as f32 * q8 - 0.5 + k * (kc * ox - ks * oy));
    w[item::V0 as usize] = q16(bcy as f32 * q8 - 0.5 + k * (ks * ox + kc * oy));
    w[item::CU as usize] = q16(k * kc);
    w[item::SU as usize] = q16(k * ks);
}

/// How much of an entry's circle shows (`item::WHOLE_AT`), Q15: `whole` in place of what the entry held. The caller's `whole` is at most 2^15 (a fade's 16 bits brought to Q15), which the field's 16 bits hold.
pub fn item_whole(w: &mut [u32], whole: u32) {
    w[item::RESAMPLE as usize] = w[item::RESAMPLE as usize] & ((1 << item::WHOLE_AT) - 1) | whole << item::WHOLE_AT;
}

/// The fills (ferros_puck::fill; owner, 2026-12-10: "we compute the spiral entirely on the GPU every frame and the CPU literally does lettering and lines"): entry i the numbers item i's fill is worked out from, `FILL_WORDS` u32 each, straight after the arrow table's `ITEMS_MAX` entries; written with it (puck.rs `table`, gpu_fill.rs `words`), read by the deck's kernel with fills (gpu_deck.rs `fill`).
/// No word of one is an address or an index: a puck's numbers reach nothing but its own circle's colours.
pub const FILL_WORDS: u32 = 1 << 5;
/// Entry 0 of the fills, in u32 words from the arrow table's start.
pub const FILLS_WORD: u32 = ITEMS_MAX * ITEM_WORDS;
/// The glows (owner, 2026-12-13: "glows need worked out on a GPU kernel"): entry g a circle's glow, `GLOW_WORDS` u32 each, straight after the fills, in the scene's order (the first in front); written with the arrow table (sized.rs `glows`), read by the deck's kernels with the circles after every circle (gpu_deck.rs `glow`): a glow lies under every circle.
/// draw.rs `glow_log` at the pixel: a layer of the glow's colour at α = its peak times a profile that falls by the same step every octave of q, the squared distance past the circle's edge, from 1 at q0 to 0 at the reach, and the state's multiply behind it (black at α = `DARK` times the same profile).
pub const GLOW_WORDS: u32 = 1 << 4;
/// Entry 0 of the glows, in u32 words from the arrow table's start.
pub const GLOWS_WORD: u32 = ITEMS_MAX * (ITEM_WORDS + FILL_WORDS);
/// A glow's words, lengths in half pixels (a pixel's own centre an odd count of halves): the circle's centre on the glass and its radius (f32 bits, placed as its circle is, to a 256th of a pixel), q at the reach (q4: (D − radius)(D + radius) for a pixel D from the centre, four times q in pixels squared), log 2 of q4 at q0 and 1 over the octaves from q0 to the reach (all f32 bits), the peak as Q15 and the multiply as Q16 (f32 bits, each times the profile), the colour as the canvas holds a pixel, opaque; then for the job's choice of kernel alone (gpu.rs `deck`), the glow's box on the glass: corner and side.
pub mod glow {
    pub const CX2: u32 = 0;
    pub const CY2: u32 = 1;
    pub const RAD: u32 = 2;
    pub const REACH: u32 = 3;
    pub const L0: u32 = 4;
    pub const PER_SPAN: u32 = 5;
    pub const PEAK: u32 = 6;
    pub const DARK: u32 = 7;
    pub const COLOUR_LO: u32 = 8;
    pub const COLOUR_HI: u32 = 9;
    pub const X0: u32 = 10;
    pub const Y0: u32 = 11;
    pub const SIDE: u32 = 12;
}

/// A week spiral's words (`ferros_puck::fill::Consts`, f32 bits unless said): the hole's and the rim's radius squared, the two circles' gains, the grounds' two scales and the rim, the twirl's turn and its turns a pixel, the spiral's and the rays' gains, the rays' turn (cos, sin); the lines' pixel as the canvas holds one (R | G << 16, B | α << 16, premultiplied); a pixel's place from the square's centre is its index plus `OFF` (1/2 less half the side); the grounds' light, lowest power first, R, G, B each (`G` to `G + 8`).
pub mod fill {
    pub const HOLE2: u32 = 0;
    pub const RIM2: u32 = 1;
    pub const KH: u32 = 2;
    pub const KR: u32 = 3;
    pub const PER_HOLE2: u32 = 4;
    pub const RIM: u32 = 5;
    pub const PER_RING: u32 = 6;
    pub const TURN: u32 = 7;
    pub const PER_THICK: u32 = 8;
    pub const KS: u32 = 9;
    pub const KD: u32 = 10;
    pub const RC: u32 = 11;
    pub const RS: u32 = 12;
    pub const LINE_LO: u32 = 13;
    pub const LINE_HI: u32 = 14;
    pub const OFF: u32 = 15;
    pub const G: u32 = 16;
}

/// The layered window's kernel's uniform slots (gpu_layers.rs, step 4).
#[allow(dead_code)]
pub mod lslot {
    /// As the step 2 kernel's: the phase, the front layer, the thresholds, the owed rect, [the screen's width][the turn | the channels' masks << 8].
    /// With bit 4 of `SCREEN`'s second word, the noise alone (gpu.rs `noise_job`): each pixel of the owed rect inside the noise's clip gets its baked noise, g2t codes, eight bytes a pixel at `PHASE` (the noise's layer), and nothing else is read or written: no pixel layer, no front, no phase word.
    pub const PHASE: u8 = 0;
    pub const FRONT: u8 = 1;
    pub const BLUE: u8 = 2;
    pub const RECT: u8 = 3;
    pub const SCREEN: u8 = 4;
    /// [first side: 0 right of the axis, 1 left][rows a side]: the grid, a workgroup a row a side.
    pub const SIDE: u8 = 5;
    /// [steps right][steps left]: how far each side reaches from the axis (to the owed rect's far edge on that side).
    pub const STEPS: u8 = 6;
    /// The noise: [its axis column][its scroll, texture rows], [the texture's height][its frame, the twinkle], the walk's mask, speckle and base (16-bit lanes, fluor's `widen_mask` and `widen_base`), [shimmer, 16-bit blue][0], [x0 | y0 << 16][x1 | y1 << 16] its clip.
    pub const AXIS: u8 = 7;
    pub const TEX: u8 = 8;
    pub const MASK: u8 = 9;
    pub const SPECKLE: u8 = 10;
    pub const BASE: u8 = 11;
    pub const SHIMMER: u8 = 12;
    pub const CLIP: u8 = 13;
    /// The bake's tables (bake.rs `Bake::light`, f16 a 16-bit code; `Bake::code`, 2^12 + 2 f32) and its ODT over the light table's scale, nine f32 in slots 16 to 20.
    pub const LIGHT: u8 = 14;
    pub const CODE: u8 = 15;
    pub const ODT: u8 = 16;
    /// Pixel layer l's four slots from `LAYER + 4 l`, as the step 2 kernel's windows: its pixel 0, its rect, its ring's rect, [origin][bit 0 opaque].
    pub const LAYER: u8 = 21;
    /// The present, as the step 2 kernel's (the room's set alone), its set's words read from the block (`P_SETS_AT`): the kernel's constants fill the slots past these.
    pub const PLIGHT: u8 = LAYER + 4 * 4;
    pub const PCODE: u8 = PLIGHT + 1;
    pub const PSET: u8 = PCODE + 1;
    pub const RESERVED: u8 = PSET + 1;
}

/// A 3 by 3 matrix (panel rows by VSF columns) as the present's three uniform slots (gpu_kernel.rs `Present`), each an f16 pair (lane 0 low): [(m00, m10) | (m01, m11) << 32], [(m02, m12) | (m20, m21) << 32], [(m22, 0)].
pub fn matrix_words(m: &[[f32; 3]; 3], to_f16: impl Fn(f32) -> u16) -> [u64; 3] {
    let h = |lo: f32, hi: f32| (to_f16(hi) as u64) << 16 | to_f16(lo) as u64;
    [h(m[0][0], m[1][0]) | h(m[0][1], m[1][1]) << 32, h(m[0][2], m[1][2]) | h(m[2][0], m[2][1]) << 32, h(m[2][2], 0.)]
}

/// One set of the present as `SET_SLOTS` slots (u32 words, two a slot, word 0 low): words 0 to 4 the matrix (`matrix_words`), word 5 the kind (0 a roll-off, 1 paper's clip), word 6 the gain on the pixel's norm t (cq: q = cq · t for the polynomial; K: z = K · √t for the literal tanh²), word 7 the ratio's scale, word 8 its limit (the literal tanh²'s ratio at t = 0, or the clip's knee t_w), words 9 to 15 the polynomial's coefficients, lowest first (f32) (neon.rs `Roll`).
pub fn set_words(m: &[[f32; 3]; 3], clip: bool, gain: f32, scale: f32, lim: f32, c: &[f32; 7], to_f16: impl Fn(f32) -> u16) -> [u64; SET_SLOTS as usize] {
    let mw = matrix_words(m, to_f16);
    let f = |x: f32| x.to_bits() as u64;
    [mw[0], mw[1], mw[2] | (clip as u64) << 32, f(gain) | f(scale) << 32, f(lim) | f(c[0]) << 32, f(c[1]) | f(c[2]) << 32, f(c[3]) | f(c[4]) << 32, f(c[5]) | f(c[6]) << 32]
}
