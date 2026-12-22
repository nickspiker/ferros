#[path = "src/gpu_layout.rs"]
#[allow(dead_code)]
mod gpu_layout;
#[path = "src/gpu_kernel.rs"]
mod gpu_kernel;
#[path = "src/gpu_layers.rs"]
mod gpu_layers;
#[path = "src/gpu_deck.rs"]
mod gpu_deck;
#[path = "src/gpu_fade.rs"]
mod gpu_fade;
#[path = "src/gpu_view.rs"]
mod gpu_view;
#[path = "src/gpu_letters.rs"]
#[allow(dead_code)]
mod gpu_letters;
#[path = "src/gpu_keys.rs"]
mod gpu_keys;
/// The face's table of signed distances as tools/glyph-table makes it (docs/GPU.md "The glyph tables").
#[path = "../../tools/glyph-table/src/table.rs"]
#[allow(dead_code)]
mod table;
/// The background noise's parallel form (the Photon session's generator, as compbench copies it; fluor's own constants stay private until the Photon session makes them public, GPU-COMPOSE.md 3.4).
#[path = "../compbench/src/noise.rs"]
#[allow(dead_code)]
mod noise;

fn main() {
    compose_kernel();
    keys_face();
    let ld = std::path::Path::new("payloads/display/payload.ld");
    // The native image's link: its script, position independence and the relocations left for `relocate`. A WebAssembly build (docs/TOKA.md) links as a module and takes none of them.
    if std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("aarch64") {
        println!("cargo:rustc-link-arg=-T{}", ld.display());
        // Position-independent link: absolute addresses in data become .rela.dyn entries that ferros_sys::relocate() applies at entry (the vtables of `dyn` traits, for one — fontdue's outline builder faulted at an unrelocated one on 2026-10-16).
        println!("cargo:rustc-link-arg=-pie");
        println!("cargo:rustc-link-arg=--no-dynamic-linker");
        println!("cargo:rustc-link-arg=-z");
        println!("cargo:rustc-link-arg=norelro");
        // The absolute words live in .rodata; lld only leaves relocations in a read-only section with `-z notext`.
        println!("cargo:rustc-link-arg=-z");
        println!("cargo:rustc-link-arg=notext");
        println!("cargo:rerun-if-changed={}", ld.display());
    }
    // No kist's icon is built in (owner, 2026-11-20): the map hands each over by its `hp` and the display keeps them in its cache (main.rs `ICON_SLOT`). Until then the bundle (tools/app-icons `bundle`, target/icons/icons.bin) went in here, numbered, and two builds with different numbering swapped the settings and Kūaha icons on the Pro.
    let manifest = std::path::PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    // The ferros mark (logo.vsf, tools/logo-vsf's analytic pieces) as a table the display draws at any size (draw::logo), in place of the bundle's raster (owner, 2026-11-07). Each piece: its inner and outer radius as fractions of the mark's outer radius, where it starts and how far it sweeps (turns, from +x toward +y, the sweep made positive), and its colour as working values (gamma 2, white at Q14), lit and at rest (the grey: photopic luminance, VSF RGB's weights R 0.2584, G 0.6346, B 0.1070, as tools/app-icons makes the map's greys).
    let mark = manifest.join("../../assets/logo.vsf");
    println!("cargo:rerun-if-changed={}", mark.display());
    let bytes = std::fs::read(&mark).expect("logo.vsf");
    let vsf::VsfType::ron(node) = vsf::types::renderable::read_scene(&bytes).expect("logo.vsf: its scene") else { panic!("logo.vsf: the scene is not a node") };
    let mut pieces = Vec::new();
    let (mut centre, mut rmax) = (None, 0f64);
    for child in &node.children {
        let vsf::VsfType::roe(e) = child else { panic!("logo.vsf: a piece is not an ellipse") };
        let g = e.geometry.to_f64();
        // One centre for every piece (logo-vsf fits one): the table keeps none.
        let c = (g[0], g[1]);
        let c0 = *centre.get_or_insert(c);
        assert!((c.0 - c0.0).abs() < 1e-3 && (c.1 - c0.1).abs() < 1e-3, "logo.vsf: the pieces do not share a centre");
        let inner = if e.is_ring() { g[4] } else { 0. };
        let (start, sweep) = (e.start.as_ref().map_or(0., |s| s.to_f64()), e.sweep.as_ref().map_or(1., |s| s.to_f64()));
        let (start, sweep) = if sweep < 0. { (start + sweep, -sweep) } else { (start, sweep) };
        let Some(vsf::types::Paint::Colour(colour)) = e.fill.as_ref() else { panic!("logo.vsf: a piece without a colour fill") };
        let lin = colour.to_rgb_linear_f32().expect("logo.vsf: a fill that is not a colour");
        let code = |l: f32| (l.sqrt() * 16384. + 0.5) as u16;
        let grey = code(0.2584 * lin.r + 0.6346 * lin.g + 0.1070 * lin.b);
        rmax = rmax.max(g[2]);
        pieces.push((inner, g[2], start - start.floor(), sweep, [code(lin.r), code(lin.g), code(lin.b)], grey));
    }
    let mut table = format!("/// The ferros mark's pieces (build.rs, from logo.vsf): (inner, outer, start, sweep, lit colour, grey).\npub const LOGO: [(f32, f32, f32, f32, [u16; 3], u16); {}] = [\n", pieces.len());
    for (i, o, s, w, c, g) in &pieces {
        table += &format!("    ({:?}, {:?}, {:?}, {:?}, [{}, {}, {}], {}),\n", (i / rmax) as f32, (o / rmax) as f32, *s as f32, *w as f32, c[0], c[1], c[2], g);
    }
    table += "];\n";
    std::fs::write(std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("logo.rs"), table).unwrap();
}

/// The words the display loads for a kernel: its Valhall words on the device; for a browser's build (docs/TOKA.md, tools/web-kernel) the page's three (valhall::ssa::wgsl `MARK`), the shader's text written under its key into the directory `FERROS_WEB_KERNELS` names, where the page's GPU service finds it.
fn loaded(k: &valhall::ssa::Compiled) -> &[u64] {
    if std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() != Ok("wasm32") {
        return &k.words;
    }
    println!("cargo:rerun-if-env-changed=FERROS_WEB_KERNELS");
    let dir = std::path::PathBuf::from(std::env::var("FERROS_WEB_KERNELS").expect("a browser's build of the display writes its kernels' shaders into the directory FERROS_WEB_KERNELS names (tools/web-os.sh sets it)"));
    std::fs::write(dir.join(format!("{:016X}.wgsl", k.page[1])), &k.wgsl).expect("a kernel's shader written");
    &k.page
}

/// The compose kernel (GPU-COMPOSE.md step 2, src/gpu_kernel.rs) recorded on the host into words for the display to load: `WORDS`, `CONSTS` (its uniforms past the caller's), `REGS64`.
fn compose_kernel() {
    use std::fmt::Write;
    println!("cargo:rerun-if-changed=src/gpu_kernel.rs");
    println!("cargo:rerun-if-changed=src/gpu_layout.rs");
    println!("cargo:rerun-if-env-changed=FERROS_PRESENT_EXACT");
    let k = gpu_kernel::record();
    assert!(loaded(&k).len() * 8 <= gpu_layout::K_ROOM / 2, "the compose kernel's {} words pass its room", loaded(&k).len());
    let mut s = String::new();
    let _ = writeln!(s, "/// {} words, peak {} registers.", loaded(&k).len(), k.peak);
    let _ = writeln!(s, "pub const REGS64: bool = {};", k.regs64);
    s.push_str("pub static WORDS: &[u64] = &[");
    for x in loaded(&k) {
        let _ = write!(s, "{x},");
    }
    s.push_str("];\npub static CONSTS: &[u64] = &[");
    for x in &k.consts {
        let _ = write!(s, "{x},");
    }
    s.push_str("];\n");
    // The layered window's kernel (step 4, src/gpu_layers.rs): `L_WORDS`, `L_CONSTS`, `L_REGS64`, its workgroup and storage.
    println!("cargo:rerun-if-changed=src/gpu_layers.rs");
    println!("cargo:rerun-if-changed=../compbench/src/noise.rs");
    let l = gpu_layers::record();
    assert!(loaded(&l).len() * 8 <= gpu_layout::K_ROOM, "the layered kernel's {} words pass its room", loaded(&l).len());
    let _ = writeln!(s, "/// The layered kernel: {} words, peak {} registers, workgroup 2^{}, {} bytes of storage.", loaded(&l).len(), l.peak, l.wg_log2, l.shared_bytes);
    let _ = writeln!(s, "pub const L_REGS64: bool = {};\npub const L_WG_LOG2: u32 = {};\npub const L_SHARED: u32 = {};", l.regs64, l.wg_log2, l.shared_bytes);
    s.push_str("pub static L_WORDS: &[u64] = &[");
    for x in loaded(&l) {
        let _ = write!(s, "{x},");
    }
    s.push_str("];\npub static L_CONSTS: &[u64] = &[");
    for x in &l.consts {
        let _ = write!(s, "{x},");
    }
    s.push_str("];\n");
    // The deck's kernels (step 6, src/gpu_deck.rs): without the pucks' circles `D_WORDS`, `D_CONSTS`, `D_REGS64`; with them (docs/PUCK-LAYERS.md) `DI_WORDS`, `DI_CONSTS`, `DI_REGS64`, each in half the deck's room; with them and their fills (ferros_puck::fill) `DF_WORDS`, `DF_CONSTS`, `DF_REGS64`, in a room of its own.
    println!("cargo:rerun-if-changed=src/gpu_deck.rs");
    for (name, items, fills, room) in [("D", false, false, gpu_layout::K_ROOM / 2), ("DI", true, false, gpu_layout::K_ROOM / 2), ("DF", true, true, gpu_layout::K_ROOM)] {
        let d = gpu_deck::record(items, fills);
        assert!(loaded(&d).len() * 8 <= room, "the deck's kernel {name}'s {} words pass its room", loaded(&d).len());
        let _ = writeln!(s, "/// The deck's kernel {name}: {} words, peak {} registers.", loaded(&d).len(), d.peak);
        let _ = writeln!(s, "pub const {name}_REGS64: bool = {};", d.regs64);
        let _ = write!(s, "pub static {name}_WORDS: &[u64] = &[");
        for x in loaded(&d) {
            let _ = write!(s, "{x},");
        }
        let _ = write!(s, "];\npub static {name}_CONSTS: &[u64] = &[");
        for x in &d.consts {
            let _ = write!(s, "{x},");
        }
        s.push_str("];\n");
    }
    // The fade view's kernel (src/gpu_fade.rs): `FADE_WORDS`, `FADE_CONSTS`, `FADE_REGS64`, in the third quarter of the compose kernel's room.
    println!("cargo:rerun-if-changed=src/gpu_fade.rs");
    let f = gpu_fade::record();
    assert!(loaded(&f).len() * 8 <= gpu_layout::K_ROOM / 4, "the fade kernel's {} words pass its room", loaded(&f).len());
    let _ = writeln!(s, "/// The fade view's kernel: {} words, peak {} registers.", loaded(&f).len(), f.peak);
    let _ = writeln!(s, "pub const FADE_REGS64: bool = {};", f.regs64);
    s.push_str("pub static FADE_WORDS: &[u64] = &[");
    for x in loaded(&f) {
        let _ = write!(s, "{x},");
    }
    s.push_str("];\npub static FADE_CONSTS: &[u64] = &[");
    for x in &f.consts {
        let _ = write!(s, "{x},");
    }
    s.push_str("];\n");
    // The hit map's view's kernel (src/gpu_view.rs): `VIEW_WORDS`, `VIEW_CONSTS`, `VIEW_REGS64`, in the last quarter of the compose kernel's room.
    println!("cargo:rerun-if-changed=src/gpu_view.rs");
    let v = gpu_view::record();
    assert!(loaded(&v).len() * 8 <= gpu_layout::K_ROOM / 4, "the view kernel's {} words pass its room", loaded(&v).len());
    let _ = writeln!(s, "/// The hit map's view's kernel: {} words, peak {} registers.", loaded(&v).len(), v.peak);
    let _ = writeln!(s, "pub const VIEW_REGS64: bool = {};", v.regs64);
    s.push_str("pub static VIEW_WORDS: &[u64] = &[");
    for x in loaded(&v) {
        let _ = write!(s, "{x},");
    }
    s.push_str("];\npub static VIEW_CONSTS: &[u64] = &[");
    for x in &v.consts {
        let _ = write!(s, "{x},");
    }
    s.push_str("];\n");
    // The keys' kernel (src/gpu_keys.rs, its labels by src/gpu_letters.rs): `KEYS_WORDS`, `KEYS_CONSTS`, `KEYS_REGS64`, in its own room (`KEYS_K_AT`).
    println!("cargo:rerun-if-changed=src/gpu_keys.rs");
    println!("cargo:rerun-if-changed=src/gpu_letters.rs");
    println!("cargo:rerun-if-changed=src/gpu_deck.rs");
    let ky = gpu_keys::record();
    assert!(loaded(&ky).len() * 8 <= gpu_layout::K_ROOM, "the keys' kernel's {} words pass its room", loaded(&ky).len());
    let _ = writeln!(s, "/// The keys' kernel: {} words, peak {} registers.", loaded(&ky).len(), ky.peak);
    let _ = writeln!(s, "pub const KEYS_REGS64: bool = {};", ky.regs64);
    s.push_str("pub static KEYS_WORDS: &[u64] = &[");
    for x in loaded(&ky) {
        let _ = write!(s, "{x},");
    }
    s.push_str("];\npub static KEYS_CONSTS: &[u64] = &[");
    for x in &ky.consts {
        let _ = write!(s, "{x},");
    }
    s.push_str("];\n");
    std::fs::write(std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("compose.rs"), s).unwrap();
}

/// The keys' face (Oxanium, the +glyphs cut, the face the keyboard's labels are in) as its table of signed distances (tools/glyph-table's `build`, the same the keys' check runs the kernel over): the page as it ships, each texel's difference from the one before (owner, 2026-12-11: "if we ship and do the diff from previous px for our maps, the ROM should compress that itself well"), two bytes a texel, low byte first, in `keys_page.bin`; and the glyphs' records with the table's numbers in `keys_face.rs`.
/// The display sums the differences into its GPU block once at its start (src/keys.rs).
fn keys_face() {
    use std::fmt::Write;
    let manifest = std::path::PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let out = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let ttf = manifest.join("../../assets/fonts/Oxanium-Regular+glyphs.ttf");
    println!("cargo:rerun-if-changed={}", ttf.display());
    println!("cargo:rerun-if-changed=../../tools/glyph-table/src/table.rs");
    let bytes = std::fs::read(&ttf).expect("the keys' face");
    let (glyphs, page, rows) = table::build(swash::FontRef::from_index(&bytes, 0).expect("the keys' face: a face"));
    let d = table::differences(&page);
    assert!(table::whole(&d) == page, "the page's differences do not sum back to the page");
    std::fs::write(out.join("keys_page.bin"), d.iter().flat_map(|t| t.to_le_bytes()).collect::<Vec<u8>>()).unwrap();
    let mut s = String::new();
    let _ = writeln!(s, "/// The page: {} texels a row, {rows} rows; {} texels an em, the distance to {} texels either side of the edge.", table::PAGE_W, table::EM, table::SPAN);
    let _ = writeln!(s, "pub const PAGE_W: usize = {};\npub const PAGE_ROWS: usize = {rows};\npub const EM: f32 = {}.;\npub const SPAN: f32 = {}.;", table::PAGE_W, table::EM, table::SPAN);
    let _ = writeln!(s, "pub static GLYPHS: [Metric; {}] = [", glyphs.len());
    for g in &glyphs {
        let _ = writeln!(s, "    Metric {{ ch: {:?}, at: [{}, {}, {}, {}], bearing: ({}, {}), advance: {} }},", g.ch, g.at.0, g.at.1, g.at.2, g.at.3, g.bearing.0, g.bearing.1, g.advance);
    }
    s.push_str("];\n");
    std::fs::write(out.join("keys_face.rs"), s).unwrap();
}
