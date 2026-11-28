// The library's exports (docs/APK.md "The library"): every member this crate implements, by the descriptor toka imports it as, generated into $OUT_DIR/exports.rs as a `#[no_mangle] extern "C"` function whose name is the descriptor's symbol (toka/src/dex/abi.rs `symbol`, the one rule, included here by path) and whose body calls the Rust function that implements it.
// The C signature comes from the descriptor as toka's `library_signature` reads it: the receiver unless static, an i64 per int, boolean, long or reference, an f64 per float or double, and back the thrown word alone (void) or a value and the thrown word (`Ret`, or `RetF` for a float or double); a static field's getter takes nothing and returns `Ret`.
// The same linker arguments a payload's build.rs passes (payloads/clock/build.rs), so cargo's own link of the image (the masked build's `--emit=asm,link`) succeeds; the masked build links the masked objects itself with the same script.

#[allow(dead_code)]
mod abi {
    include!("../../toka/src/dex/abi.rs");
}

use std::fmt::Write;

/// Each member: its descriptor, whether it is static, and the Rust function that implements it (a path in this crate).
const MEMBERS: &[(&str, bool, &str)] = &[
    ("java.lang.Object.<init>()V", false, "lang::object_init"),
    ("java.util.ArrayList.<init>()V", false, "lang::array_list_init"),
    ("java.util.ArrayList.add(Ljava/lang/Object;)Z", false, "lang::array_list_add"),
    ("java.util.ArrayList.get(I)Ljava/lang/Object;", false, "lang::array_list_get"),
    ("java.util.ArrayList.size()I", false, "lang::array_list_size"),
    ("java.util.ArrayList.clear()V", false, "lang::array_list_clear"),
    ("android.graphics.Color.rgb(III)I", true, "graphics::color_rgb"),
    ("android.graphics.Paint.<init>()V", false, "graphics::paint_init"),
    ("android.graphics.Paint.setColor(I)V", false, "graphics::paint_set_color"),
    ("android.graphics.Paint.setAntiAlias(Z)V", false, "graphics::paint_set_anti_alias"),
    ("android.graphics.Paint.setStrokeWidth(F)V", false, "graphics::paint_set_stroke_width"),
    ("android.graphics.Paint.setStrokeCap(Landroid/graphics/Paint$Cap;)V", false, "graphics::paint_set_stroke_cap"),
    ("android.graphics.Paint$Cap.ROUND:Landroid/graphics/Paint$Cap;", true, "graphics::cap_round"),
    ("android.graphics.Canvas.drawColor(I)V", false, "graphics::draw_color"),
    ("android.graphics.Canvas.drawLine(FFFFLandroid/graphics/Paint;)V", false, "graphics::draw_line"),
    ("android.graphics.Canvas.drawRect(FFFFLandroid/graphics/Paint;)V", false, "graphics::draw_rect"),
    ("android.view.MotionEvent.getActionMasked()I", false, "view::motion_event_get_action_masked"),
    ("android.view.MotionEvent.getX()F", false, "view::motion_event_get_x"),
    ("android.view.MotionEvent.getY()F", false, "view::motion_event_get_y"),
    ("android.view.View.<init>(Landroid/content/Context;)V", false, "view::view_init"),
    ("android.view.View.invalidate()V", false, "view::view_invalidate"),
    ("android.app.Activity.<init>()V", false, "app::activity_init"),
    ("android.app.Activity.onCreate(Landroid/os/Bundle;)V", false, "app::activity_on_create"),
    ("android.app.Activity.setContentView(Landroid/view/View;)V", false, "app::activity_set_content_view"),
];

/// The C types of a descriptor's parameters and its return: a method's from its proto, a static field getter's from its type.
fn shape(desc: &str) -> (Vec<&'static str>, &'static str) {
    let one = |c: u8| -> &'static str {
        match c {
            b'F' | b'D' => "f64",
            _ => "i64",
        }
    };
    let ret = |r: &str| -> &'static str {
        match r.as_bytes()[0] {
            b'V' => "i64",
            b'F' | b'D' => "ferros_android::RetF",
            _ => "ferros_android::Ret",
        }
    };
    if let Some((_, ty)) = desc.split_once(':') {
        return (vec![], ret(ty));
    }
    let open = desc.find('(').expect("a member's descriptor has a proto");
    let (params, r) = desc[open + 1..].split_once(')').expect("a proto ends its parameters");
    let mut out = vec![];
    let p = params.as_bytes();
    let mut k = 0;
    while k < p.len() {
        out.push(one(p[k]));
        // An array or a class name is one reference: past its brackets, past its `;`.
        while p[k] == b'[' {
            k += 1;
        }
        if p[k] == b'L' {
            while p[k] != b';' {
                k += 1;
            }
        }
        k += 1;
    }
    (out, ret(r))
}

fn main() {
    let dir = std::env::var("CARGO_MANIFEST_DIR").unwrap();
    let mut s = String::new();
    for &(desc, is_static, path) in MEMBERS {
        let (mut params, ret) = shape(desc);
        if !is_static {
            params.insert(0, "i64");
        }
        // Parameters named by letter, in order: a member takes at most a handful.
        let names: Vec<String> = (0..params.len()).map(|k| ((b'a' + k as u8) as char).to_string()).collect();
        let decl: Vec<String> = names.iter().zip(&params).map(|(n, t)| format!("{n}: {t}")).collect();
        writeln!(s, "/// `{desc}`").unwrap();
        writeln!(s, "#[unsafe(no_mangle)]").unwrap();
        writeln!(s, "#[allow(unused_unsafe)]").unwrap();
        writeln!(s, "pub extern \"C\" fn {}({}) -> {ret} {{", abi::symbol(desc), decl.join(", ")).unwrap();
        writeln!(s, "    unsafe {{ ferros_android::{path}({}) }}", names.join(", ")).unwrap();
        writeln!(s, "}}").unwrap();
    }
    let out = std::path::Path::new(&std::env::var("OUT_DIR").unwrap()).join("exports.rs");
    std::fs::write(&out, s).unwrap();

    // Only for the device's target: a host build (the lib's tests) links with the host's own linker and no script.
    let ld = std::path::Path::new(&dir).join("payload.ld");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("none") {
        println!("cargo:rustc-link-arg-bins=-T{}", ld.display());
        for a in ["-pie", "--no-dynamic-linker", "-z", "norelro", "-z", "notext"] {
            println!("cargo:rustc-link-arg-bins={a}");
        }
    }
    println!("cargo:rerun-if-changed={}", ld.display());
    println!("cargo:rerun-if-changed=../../toka/src/dex/abi.rs");
    println!("cargo:rerun-if-changed=build.rs");
}
