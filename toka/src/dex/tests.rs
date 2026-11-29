//! Host tests on the scribble pad (toka/tests/apk/pad): its classes.dex parsed, decoded, scanned and compiled.
//! The DEX and the APK are fixtures beside the source (tests/apk/pad/pad.dex, pad.apk), copied from build/ after toka/tests/apk/pad/build.sh (the Android SDK, on the developer's machine only): the pad is ferros's own code, 12 KB in all, so the tests run on a fresh clone.
//! The decoder's tests read pad-0.dex, the pad as stage 0 built it (2026-11-28, before its strokes invalidated a box): a frozen DEX whose every instruction those tests spell out; the surface, compile and link tests read the pad as it is now.

use super::insn::{BinOp, Cmp, Cond, Invoke, Kind, Num, Op, UnOp, Width};
use super::*;
use crate::Options;

fn pad_path(file: &str) -> String {
    format!("{}/tests/apk/pad/{file}", env!("CARGO_MANIFEST_DIR"))
}

fn pad_bytes() -> Vec<u8> {
    let path = pad_path("pad.dex");
    std::fs::read(&path).unwrap_or_else(|e| panic!("{path}: {e} (the fixture copied from build/ after toka/tests/apk/pad/build.sh)"))
}

fn pad() -> Dex {
    parse(&pad_bytes()).unwrap()
}

/// The frozen stage-0 pad, for the decoder's tests.
fn pad0_bytes() -> Vec<u8> {
    let path = pad_path("pad-0.dex");
    std::fs::read(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
}

fn pad0() -> Dex {
    parse(&pad0_bytes()).unwrap()
}

/// A method of the pad by class and name.
fn method<'a>(dex: &'a Dex, class: &str, name: &str) -> &'a EncodedMethod {
    let def = dex.classes.iter().find(|c| dex.type_desc(c.class) == class).unwrap();
    dex.methods_of(def).find(|m| dex.method_name(m.method) == name).unwrap()
}

/// The stage-0 pad's members (pad-0.dex): what it called of the library and the one static field it read.
const SURFACE0: [&str; 23] = [
    "android.app.Activity.<init>()V",
    "android.app.Activity.onCreate(Landroid/os/Bundle;)V",
    "android.app.Activity.setContentView(Landroid/view/View;)V",
    "android.graphics.Canvas.drawColor(I)V",
    "android.graphics.Canvas.drawLine(FFFFLandroid/graphics/Paint;)V",
    "android.graphics.Canvas.drawRect(FFFFLandroid/graphics/Paint;)V",
    "android.graphics.Color.rgb(III)I",
    "android.graphics.Paint$Cap.ROUND:Landroid/graphics/Paint$Cap;",
    "android.graphics.Paint.<init>()V",
    "android.graphics.Paint.setAntiAlias(Z)V",
    "android.graphics.Paint.setColor(I)V",
    "android.graphics.Paint.setStrokeCap(Landroid/graphics/Paint$Cap;)V",
    "android.graphics.Paint.setStrokeWidth(F)V",
    "android.view.MotionEvent.getActionMasked()I",
    "android.view.MotionEvent.getX()F",
    "android.view.MotionEvent.getY()F",
    "android.view.View.<init>(Landroid/content/Context;)V",
    "android.view.View.invalidate()V",
    "java.util.ArrayList.<init>()V",
    "java.util.ArrayList.add(Ljava/lang/Object;)Z",
    "java.util.ArrayList.clear()V",
    "java.util.ArrayList.get(I)Ljava/lang/Object;",
    "java.util.ArrayList.size()I",
];

/// SURFACE.md's members, as import names: what the pad calls of the library and the one static field it reads.
const SURFACE: [&str; 28] = [
    "android.app.Activity.<init>()V",
    "android.app.Activity.onCreate(Landroid/os/Bundle;)V",
    "android.app.Activity.setContentView(Landroid/view/View;)V",
    "android.graphics.Canvas.drawColor(I)V",
    "android.graphics.Canvas.drawLine(FFFFLandroid/graphics/Paint;)V",
    "android.graphics.Canvas.drawRect(FFFFLandroid/graphics/Paint;)V",
    "android.graphics.Color.rgb(III)I",
    "android.graphics.Paint$Cap.ROUND:Landroid/graphics/Paint$Cap;",
    "android.graphics.Paint.<init>()V",
    "android.graphics.Paint.setAntiAlias(Z)V",
    "android.graphics.Paint.setColor(I)V",
    "android.graphics.Paint.setStrokeCap(Landroid/graphics/Paint$Cap;)V",
    "android.graphics.Paint.setStrokeWidth(F)V",
    "android.graphics.Rect.<init>()V",
    "android.graphics.Rect.set(IIII)V",
    "android.view.MotionEvent.getActionMasked()I",
    "android.view.MotionEvent.getX()F",
    "android.view.MotionEvent.getY()F",
    "android.view.View.<init>(Landroid/content/Context;)V",
    "android.view.View.invalidate()V",
    "android.view.View.invalidate(Landroid/graphics/Rect;)V",
    "java.lang.Math.max(FF)F",
    "java.lang.Math.min(FF)F",
    "java.util.ArrayList.<init>()V",
    "java.util.ArrayList.add(Ljava/lang/Object;)Z",
    "java.util.ArrayList.clear()V",
    "java.util.ArrayList.get(I)Ljava/lang/Object;",
    "java.util.ArrayList.size()I",
];

#[test]
fn header_verifies() {
    let bytes = pad0_bytes();
    assert_eq!(bytes.len(), 3172);
    let dex = parse(&bytes).unwrap();
    assert_eq!(dex.version, 38);
    assert_eq!(dex.checksum, 0x0456_ED61);
    assert_eq!(dex.checksum, sha1::adler32(&bytes[12..]));
    assert_eq!(dex.signature, sha1::digest(&bytes[32..]));
    assert_eq!((dex.strings.len(), dex.types.len(), dex.protos.len(), dex.fields.len(), dex.methods.len()), (67, 19, 18, 9, 29));
}

#[test]
fn strings_decode() {
    let dex = pad0();
    let has = |s: &str| dex.strings.iter().any(|x| x.text == s && x.exact);
    // Descriptors, names, a source file, and drawLine's shorty.
    for s in ["Lorg/ferros/pad/PadView;", "Lorg/ferros/pad/PadActivity;", "onTouchEvent", "<init>", "[F", "Landroid/graphics/Paint$Cap;", "ROUND", "PadView.java", "VFFFFL"] {
        assert!(has(s), "{s}");
    }
    assert_eq!(dex.proto_desc(dex.methods[3].proto), "(FFFFLandroid/graphics/Paint;)V");
    assert_eq!(dex.type_desc(dex.classes[1].class), "Lorg/ferros/pad/PadView;");
    // Every string's UTF-16 units agree with its text (the pad's are all ASCII).
    assert!(dex.strings.iter().all(|s| s.units.len() == s.text.chars().count()));
}

#[test]
fn classes_and_methods() {
    let dex = pad0();
    // d8 emits the two classes and nothing else: no R class (no resources), no lambdas, no synthetic accessors.
    let names: Vec<&str> = dex.classes.iter().map(|c| dex.type_desc(c.class)).collect();
    assert_eq!(names, ["Lorg/ferros/pad/PadActivity;", "Lorg/ferros/pad/PadView;"]);
    assert_eq!(dex.type_desc(dex.classes[0].superclass.unwrap()), "Landroid/app/Activity;");
    assert_eq!(dex.type_desc(dex.classes[1].superclass.unwrap()), "Landroid/view/View;");
    assert_eq!(dex.classes[1].instance_fields.len(), 8);
    // (class, method, registers, ins, outs, code units, instructions), as dexdump reads them.
    let want = [
        ("Lorg/ferros/pad/PadActivity;", "<init>", 1, 1, 1, 4, 2),
        ("Lorg/ferros/pad/PadActivity;", "onCreate", 2, 2, 2, 12, 5),
        ("Lorg/ferros/pad/PadView;", "<init>", 4, 2, 3, 48, 22),
        ("Lorg/ferros/pad/PadView;", "inSquare", 6, 3, 0, 33, 20),
        ("Lorg/ferros/pad/PadView;", "onDraw", 10, 2, 6, 71, 41),
        ("Lorg/ferros/pad/PadView;", "onSizeChanged", 5, 5, 2, 22, 15),
        ("Lorg/ferros/pad/PadView;", "onTouchEvent", 11, 2, 3, 89, 46),
    ];
    for (class, name, regs, ins, outs, units, count) in want {
        let code = method(&dex, class, name).code.as_ref().unwrap();
        assert_eq!((code.registers, code.ins, code.outs, code.insns.len()), (regs, ins, outs, units), "{class}.{name}");
        let insns = insn::decode(&code.insns).unwrap();
        assert_eq!(insns.len(), count, "{class}.{name}");
        assert_eq!(insns.iter().map(|i| i.len as usize).sum::<usize>(), units, "{class}.{name}: every code unit decoded");
        assert!(code.tries.is_empty());
    }
}

#[test]
fn on_touch_event_decodes_whole() {
    let dex = pad0();
    let code = method(&dex, "Lorg/ferros/pad/PadView;", "onTouchEvent").code.as_ref().unwrap();
    let got: Vec<(u32, Op)> = insn::decode(&code.insns).unwrap().into_iter().map(|i| (i.at, i.op)).collect();
    let iv = |method: u32, args: &[u16]| Op::Invoke { kind: Invoke::Virtual, method, args: args.to_vec() };
    let c = |dst: u16, value: i32| Op::Const { dst, value };
    let aput = |src: u16, array: u16, index: u16| Op::ArrayPut { kind: Kind::Int, src, array, index };
    let iput = |src: u16, field: u32| Op::InstancePut { kind: Kind::Int, src, obj: 9, field };
    let want: Vec<(u32, Op)> = vec![
        (0x00, iv(0x0B, &[10])),
        (0x03, Op::MoveResult { dst: 0, width: Width::Single }),
        (0x04, iv(0x0C, &[10])),
        (0x07, Op::MoveResult { dst: 1, width: Width::Single }),
        (0x08, iv(0x0D, &[10])),
        (0x0B, Op::MoveResult { dst: 10, width: Width::Single }),
        (0x0C, c(2, 3)),
        (0x0D, c(3, 0)),
        (0x0E, c(4, 4)),
        (0x0F, c(5, 2)),
        (0x10, c(6, 1)),
        (0x11, Op::IfZ { cond: Cond::Ne, a: 0, target: 0x38 }),
        (0x13, Op::Invoke { kind: Invoke::Direct, method: 0x18, args: vec![9, 1, 10] }),
        (0x16, Op::MoveResult { dst: 0, width: Width::Single }),
        (0x17, Op::BinaryLit { op: BinOp::Xor, dst: 7, a: 0, lit: 1 }),
        (0x19, Op::InstancePut { kind: Kind::Boolean, src: 7, obj: 9, field: 2 }),
        (0x1B, Op::InstanceGet { kind: Kind::Object, dst: 7, obj: 9, field: 6 }),
        (0x1D, Op::IfZ { cond: Cond::Ne, a: 0, target: 0x2D }),
        (0x1F, Op::NewArray { dst: 0, size: 4, ty: 0x12 }),
        (0x21, aput(1, 0, 3)),
        (0x23, aput(10, 0, 6)),
        (0x25, aput(1, 0, 5)),
        (0x27, aput(10, 0, 2)),
        (0x29, iv(0x10, &[7, 0])),
        (0x2C, Op::Goto { target: 0x30 }),
        (0x2D, iv(0x11, &[7])),
        (0x30, iput(1, 4)),
        (0x32, iput(10, 5)),
        (0x34, iv(0x19, &[9])),
        (0x37, Op::Goto { target: 0x58 }),
        (0x38, Op::If { cond: Cond::Ne, a: 0, b: 5, target: 0x58 }),
        (0x3A, Op::InstanceGet { kind: Kind::Boolean, dst: 0, obj: 9, field: 2 }),
        (0x3C, Op::IfZ { cond: Cond::Eq, a: 0, target: 0x58 }),
        (0x3E, Op::InstanceGet { kind: Kind::Object, dst: 0, obj: 9, field: 6 }),
        (0x40, Op::InstanceGet { kind: Kind::Int, dst: 7, obj: 9, field: 4 }),
        (0x42, Op::InstanceGet { kind: Kind::Int, dst: 8, obj: 9, field: 5 }),
        (0x44, Op::NewArray { dst: 4, size: 4, ty: 0x12 }),
        (0x46, aput(7, 4, 3)),
        (0x48, aput(8, 4, 6)),
        (0x4A, aput(1, 4, 5)),
        (0x4C, aput(10, 4, 2)),
        (0x4E, iv(0x10, &[0, 4])),
        (0x51, iput(1, 4)),
        (0x53, iput(10, 5)),
        (0x55, iv(0x19, &[9])),
        (0x58, Op::Return { src: 6, width: Width::Single }),
    ];
    assert_eq!(got, want);
    assert_eq!(dex.method_desc(0x10), "Ljava/util/ArrayList;.add(Ljava/lang/Object;)Z");
    assert_eq!(dex.field_desc(2), "Lorg/ferros/pad/PadView;.drawing:Z");
    assert_eq!(dex.type_desc(0x12), "[F");
}

#[test]
fn other_methods_decode_their_formats() {
    let dex = pad0();
    let ops = |name| insn::decode(&method(&dex, "Lorg/ferros/pad/PadView;", name).code.as_ref().unwrap().insns).unwrap();
    let draw = ops("onDraw");
    assert_eq!(draw[1].op, Op::Invoke { kind: Invoke::Virtual, method: 2, args: vec![9, 0] });
    assert_eq!(draw[7].op, Op::If { cond: Cond::Ge, a: 7, b: 2, target: 0x30 });
    assert_eq!(draw[11].op, Op::CheckCast { reg: 2, ty: 0x12 });
    assert_eq!(draw[13].op, Op::ArrayGet { kind: Kind::Int, dst: 2, array: 3, index: 0 });
    assert_eq!(draw[26].op, Op::Invoke { kind: Invoke::Virtual, method: 3, args: vec![1, 2, 3, 4, 5, 6] });
    assert_eq!(draw[27].op, Op::BinaryLit { op: BinOp::Add, dst: 7, a: 7, lit: 1 });
    assert_eq!(draw[28].op, Op::Goto { target: 7 });
    assert_eq!(draw[30].op, Op::Const { dst: 1, value: 0x4180_0000 });
    assert_eq!(draw[31].op, Op::Binary { op: BinOp::Div, num: Num::Float, dst: 3, a: 0, b: 1 });
    let square = ops("inSquare");
    assert_eq!(square[2].op, Op::Binary { op: BinOp::Div, num: Num::Float, dst: 0, a: 0, b: 1 });
    assert_eq!(square[7].op, Op::Cmp { cmp: Cmp::LFloat, dst: 2, a: 4, b: 2 });
    assert_eq!(square[10].op, Op::Cmp { cmp: Cmp::GFloat, dst: 3, a: 4, b: 3 });
    assert_eq!(square[8].op, Op::IfZ { cond: Cond::Lt, a: 2, target: 0x1F });
    let size = ops("onSizeChanged");
    assert_eq!(size[0].op, Op::Unary { op: UnOp::IntToFloat, dst: 3, src: 1 });
    assert_eq!(size[6].op, Op::Binary { op: BinOp::Add, num: Num::Int, dst: 1, a: 1, b: 2 });
    let init = ops("<init>");
    assert_eq!(init[19].op, Op::StaticGet { kind: Kind::Object, dst: 2, field: 0 });
    assert_eq!(init[8].op, Op::Invoke { kind: Invoke::Static, method: 5, args: vec![0, 0, 0] });
}

#[test]
fn decoder_refuses() {
    // An unused opcode, named with its code unit.
    let e = insn::decode(&[0x0012, 0x003E]).unwrap_err();
    assert!(e.why.contains("G#3E") && e.why.contains("code unit 1"), "{}", e.why);
    // A method-handle opcode, named.
    let e = insn::decode(&[0x00FA]).unwrap_err();
    assert!(e.why.contains("invoke-polymorphic"), "{}", e.why);
    // An instruction cut off by the method's end.
    assert!(insn::decode(&[0x0013]).is_err());
    // A branch into the middle of an instruction, and one before the start.
    assert!(insn::decode(&[0x0013, 0x0005, 0xFF28]).unwrap_err().why.contains("no instruction starts"));
    assert!(insn::decode(&[0xFE28]).is_err());
    // A packed-switch whose payload is not one.
    assert!(insn::decode(&[0x002B, 0x0003, 0x0000, 0x000E]).is_err());
    // A sparse-switch with keys out of order.
    let sparse = [0x002C, 0x0004, 0x0000, 0x000E, 0x0200, 0x0002, 0x0005, 0x0000, 0x0001, 0x0000, 0x0003, 0x0000, 0x0003, 0x0000];
    assert!(insn::decode(&sparse).unwrap_err().why.contains("ascending"));
    // And a well-formed packed-switch: two keys from 7, both to the return after it.
    let packed = [0x002B, 0x0004, 0x0000, 0x000E, 0x0100, 0x0002, 0x0007, 0x0000, 0x0003, 0x0000, 0x0003, 0x0000];
    let ok = insn::decode(&packed).unwrap();
    assert_eq!(ok[0].op, Op::PackedSwitch { reg: 0, first_key: 7, targets: vec![3, 3] });
    assert_eq!(ok[2].op, Op::Payload { kind: insn::PayloadKind::PackedSwitch });
}

#[test]
fn parser_refuses() {
    let good = pad0_bytes();
    let mut bad = good.clone();
    bad[2000] ^= 1;
    assert!(parse(&bad).unwrap_err().why.contains("checksum"));
    let mut bad = good.clone();
    bad[6] = b'4';
    bad[7] = b'1';
    assert!(parse(&bad).is_err());
    assert!(parse(&good[..1000]).unwrap_err().why.contains("file_size"));
    assert!(parse(b"not a dex at all").is_err());
}

#[test]
fn scan_agrees_with_surface() {
    let dex = pad();
    let s = scan::scan(&dex).unwrap();
    let mut want: Vec<String> = SURFACE.iter().map(|s| s.to_string()).collect();
    want.sort();
    assert_eq!(s.imports(), want);
    let classes: Vec<&str> = s.library.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(classes, ["android.app.Activity", "android.content.Context", "android.graphics.Canvas", "android.graphics.Color", "android.graphics.Paint", "android.graphics.Paint$Cap", "android.graphics.Rect", "android.os.Bundle", "android.view.MotionEvent", "android.view.View", "java.lang.Math", "java.lang.Object", "java.util.ArrayList"]);
    assert_eq!(s.arrays, ["[F"]);
    let over: Vec<&str> = s.overrides.iter().map(|(_, m)| m.as_str()).collect();
    assert_eq!(over, ["Lorg/ferros/pad/PadActivity;.onCreate(Landroid/os/Bundle;)V", "Lorg/ferros/pad/PadView;.onDraw(Landroid/graphics/Canvas;)V", "Lorg/ferros/pad/PadView;.onSizeChanged(IIII)V", "Lorg/ferros/pad/PadView;.onTouchEvent(Landroid/view/MotionEvent;)Z"]);
    assert!(s.notes.is_empty());
}

#[cfg(feature = "apk")]
#[test]
fn apk_unpacks_to_the_dex() {
    let apk = std::fs::read(pad_path("pad.apk")).unwrap();
    assert_eq!(dex_bytes(apk).unwrap(), pad_bytes());
}

#[test]
fn model_lays_out_the_pad0() {
    let dex = pad0();
    let m = classes::Model::new(&dex).unwrap();
    let view = m.classes.iter().find(|c| c.desc == "Lorg/ferros/pad/PadView;").unwrap();
    // The class-id word, View's opaque 8 words, then the 8 fields of 8 bytes each in class_data's order (background first, width last).
    assert_eq!(view.size, classes::HEADER + classes::LIBRARY_AREA + 8 * classes::FIELD);
    assert_eq!(view.fields.first().map(|f| f.1), Some(classes::HEADER + classes::LIBRARY_AREA));
    assert_eq!(dex.field_name(view.fields[0].0), "background");
    // Its vtable: its three virtual methods, each new (View's are the library's).
    let slots: Vec<&str> = view.vtable.iter().map(|&v| dex.method_name(v)).collect();
    assert_eq!(slots, ["onDraw", "onSizeChanged", "onTouchEvent"]);
    assert_eq!(m.resolve_method(0x19).unwrap(), classes::MethodTarget::Library { class: m.class_of_type(dex.methods[0x0E].class), import: "android.view.View.invalidate()V".into() });
}

fn sorted(v: &[String]) -> Vec<String> {
    let mut v = v.to_vec();
    v.sort();
    v
}

#[test]
fn pad_compiles_checker_clean() {
    let bytes = pad_bytes();
    let want = sorted(&SURFACE.map(String::from));
    for opts in [Options::default(), Options { bti: true, ..Options::default() }, Options { mask: crate::Mask::Fixed(32), ..Options::default() }] {
        // `compile` returns an image only once the checker has passed every function and the whole text.
        let image = compile::compile(&bytes, &opts, None).unwrap();
        assert!(image.checked > 0);
        assert_eq!(sorted(&image.unresolved), want, "{opts:?}");
        // No entry: a library image, word 0 `brk #0`.
        assert_eq!(&image.bytes[0..4], &0xD420_0000u32.to_le_bytes());
        assert_eq!(&image.bytes[8..16], b"ferrosRT");
        // The pad's seven methods, the runtime's five (alloc, instance_of, itable_find, memmove, memset) and the unresolved stub.
        assert_eq!(image.functions.len(), 13);
        assert_eq!(image.tail, 1 << opts.memory_reserve_log2);
    }
}

/// The class table in the image: PadView's entry points at its vtable, and each slot at the function compiled from that method.
#[test]
fn vtable_cells_point_at_the_methods() {
    let dex = pad0();
    let m = classes::Model::new(&dex).unwrap();
    let image = compile::compile(&pad0_bytes(), &Options::default(), None).unwrap();
    // The class table is the first data area, on the page after the text.
    let table = image.text_len.next_multiple_of(1 << 12);
    let word = |at: usize| u32::from_le_bytes(image.bytes[at..at + 4].try_into().unwrap());
    let id = m.classes.iter().position(|c| c.desc == "Lorg/ferros/pad/PadView;").unwrap();
    let entry = table + id * classes::CLASS_ENTRY as usize;
    assert_eq!(word(entry), m.class_of_type(dex.classes[1].superclass.unwrap()));
    assert_eq!(word(entry + 8), m.classes[id].size);
    let vt = table + word(entry + 4) as usize;
    for (slot, &method) in m.classes[id].vtable.iter().enumerate() {
        let target = (table as i64 + i64::from(word(vt + 4 * slot) as i32)) as usize;
        let f = image.functions.iter().find(|f| f.offset == target).unwrap();
        assert_eq!(f.name, cranelift_codegen::ir::UserExternalName::new(crate::environ::NS_FUNC, method), "slot {slot}");
    }
    // The well-known NullPointerException's entry: its superclass RuntimeException, its size the header and a library area.
    let npe = table + classes::NULL_POINTER as usize * classes::CLASS_ENTRY as usize;
    assert_eq!((word(npe), word(npe + 8)), (4, classes::HEADER + classes::LIBRARY_AREA));
}

#[test]
fn entry_must_be_static() {
    let Err(e) = compile::compile(&pad_bytes(), &Options::default(), Some("Lorg/ferros/pad/PadView;.onDraw")) else { panic!("onDraw taken as an entry") };
    assert!(e.contains("not a static method"), "{e}");
    assert!(compile::compile(&pad_bytes(), &Options::default(), Some("Lorg/ferros/pad/Nope;.main")).is_err());
}

/// The pad with a static method added in memory (no SDK step): `main()V` throws null inside a try whose catch-all returns, and the image gets an entry that calls it.
/// It reaches what the pad alone does not: the entry, a raised NullPointerException, a handler, move-exception.
#[test]
fn entry_and_handlers_compile() {
    let mut dex = pad0();
    let push_string = |dex: &mut Dex, s: &str| {
        let units: Vec<u16> = s.encode_utf16().collect();
        dex.strings.push(DexString { units, text: s.into(), exact: true });
        (dex.strings.len() - 1) as u32
    };
    let name = push_string(&mut dex, "main");
    let view = dex.classes[1].class;
    // ()V is PadActivity.<init>'s proto.
    let proto = dex.methods[0].proto;
    assert_eq!(dex.proto_desc(proto), "()V");
    dex.methods.push(MethodId { class: view, proto, name });
    let method = (dex.methods.len() - 1) as u32;
    let npe = push_string(&mut dex, "Ljava/lang/NullPointerException;");
    dex.types.push(npe);
    let npe_type = (dex.types.len() - 1) as u32;
    // const/4 v0, 0; throw v0; move-exception v0; return-void; the try covers the first two, an NPE catch and a catch-all both at 2.
    let code = Code {
        registers: 1,
        ins: 0,
        outs: 0,
        tries: vec![Try { start: 0, count: 2, handler: 0 }],
        handlers: vec![Handler { offset: 1, catches: vec![(npe_type, 2)], catch_all: Some(2) }],
        insns: vec![0x0012, 0x0027, 0x000D, 0x000E],
        insns_at: 0,
        pool: 0,
    };
    dex.classes[1].direct_methods.push(EncodedMethod { method, access: ACC_STATIC, code: Some(code) });
    let image = compile::compile_dex(&dex, &Options::default(), Some("Lorg/ferros/pad/PadView;.main")).unwrap();
    // An entry: word 0 branches to the first function, the entry.
    assert_eq!(u32::from_le_bytes(image.bytes[0..4].try_into().unwrap()) >> 26, 0b000101);
    assert_eq!(image.functions[0].name, cranelift_codegen::ir::UserExternalName::new(crate::environ::NS_RUNTIME, crate::environ::RUNTIME_ENTRY));
    // The pad's 13 functions, the entry, main, and the syscall stub.
    assert_eq!(image.functions.len(), 16);
    assert_eq!(sorted(&image.unresolved), sorted(&SURFACE0.map(String::from)));
}

// ---- the collector's roots (docs/APK.md "The collector"): which registers hold references where ----

/// The pad's onDraw at its drawLine call: the canvas and the paint are references, the four coordinates numbers; every register that ever holds a reference has a frame slot.
#[test]
fn register_kinds_at_a_call() {
    let dex = pad0();
    let m = classes::Model::new(&dex).unwrap();
    let em = method(&dex, "Lorg/ferros/pad/PadView;", "onDraw");
    let code = em.code.as_ref().unwrap();
    let insns = insn::decode(&code.insns).unwrap();
    let k = refs::analyse(&m, code, &insns, dex.methods[em.method as usize].proto, false, "onDraw").unwrap();
    let call = &insns[26];
    assert_eq!(call.op, Op::Invoke { kind: Invoke::Virtual, method: 3, args: vec![1, 2, 3, 4, 5, 6] });
    let at = k.at[call.at as usize].as_ref().unwrap();
    assert_eq!((at[1], at[2], at[5], at[6]), (refs::REF, refs::PRIM, refs::PRIM, refs::REF));
    // `this` (v8, the first in) and the canvas (v9) are references from the entry on.
    let entry = k.at[0].as_ref().unwrap();
    assert_eq!((entry[8], entry[9], entry[0]), (refs::REF, refs::REF, refs::NONE));
    for r in [1u16, 6, 8, 9] {
        assert!(k.slotted.contains(&r), "v{r}");
    }
    assert!(!k.slotted.contains(&5));
}

/// A number used as a reference refuses the method: it could never reach the heap as one.
#[test]
fn a_number_used_as_a_reference_is_refused() {
    let mut dex = pad0();
    let units: Vec<u16> = "bad".encode_utf16().collect();
    dex.strings.push(DexString { units, text: "bad".into(), exact: true });
    let name = (dex.strings.len() - 1) as u32;
    let proto = dex.methods[0].proto;
    dex.methods.push(MethodId { class: dex.classes[1].class, proto, name });
    let method = (dex.methods.len() - 1) as u32;
    // const/4 v0, 1; throw v0.
    let code = Code { registers: 1, ins: 0, outs: 0, tries: vec![], handlers: vec![], insns: vec![0x1012, 0x0027], insns_at: 0, pool: 0 };
    dex.classes[1].direct_methods.push(EncodedMethod { method, access: ACC_STATIC, code: Some(code) });
    let Err(e) = compile::compile_dex(&dex, &Options::default(), None) else { panic!("a number thrown was compiled") };
    assert!(e.contains("v0, the thrown object, holds a number"), "{e}");
    // And a register a number on one path and a reference on the other: const/4 v1, 0; if-eqz v1 to 5; const/4 v0, 1; goto 7; (5) const-string v0, string 0; (7) throw v0.
    let code = Code { registers: 2, ins: 0, outs: 0, tries: vec![], handlers: vec![], insns: vec![0x0112, 0x0138, 0x0004, 0x1012, 0x0328, 0x001A, 0x0000, 0x0027], insns_at: 0, pool: 0 };
    dex.classes[1].direct_methods.last_mut().unwrap().code = Some(code);
    let Err(e) = compile::compile_dex(&dex, &Options::default(), None) else { panic!("a conflict thrown was compiled") };
    assert!(e.contains("v0, the thrown object, holds a number on one path and a reference on another"), "{e}");
}

// ---- the library (docs/APK.md "The library"): the symbols, the app table, and the link ----

#[test]
fn symbols_round_trip() {
    for d in SURFACE.iter().chain(&["java.lang.Object.<init>()V", "a_b", "\u{e9}t\u{e9}"]) {
        let s = abi::symbol(d);
        assert!(s.starts_with(abi::PREFIX));
        assert!(s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'), "{s}");
        assert_eq!(abi::descriptor(&s).as_deref(), Some(*d));
    }
    assert_eq!(abi::symbol("android.graphics.Color.rgb(III)I"), "ferros_java_android_2Egraphics_2EColor_2Ergb_28III_29I");
    // Names `symbol` never makes: no prefix, a stray byte, an escape cut short or not hex, bytes that are not UTF-8.
    for bad in ["android_2Eview", "ferros_java_a.b", "ferros_java_ab_2", "ferros_java_ab_G0", "ferros_java__FF"] {
        assert_eq!(abi::descriptor(bad), None, "{bad}");
    }
}

/// abi.rs restates what the library needs of classes.rs; the two must agree.
#[test]
fn abi_agrees_with_the_class_model() {
    assert_eq!(abi::HEADER, classes::HEADER);
    assert_eq!(abi::AREA_WORDS as u32 * classes::FIELD, classes::LIBRARY_AREA);
    assert_eq!(abi::CLASS_ENTRY as u32, classes::CLASS_ENTRY);
    assert_eq!(abi::NULL_POINTER, classes::NULL_POINTER);
    assert_eq!(abi::OBJECT, classes::OBJECT);
    assert_eq!(abi::ILLEGAL_ARGUMENT, classes::ILLEGAL_ARGUMENT);
    assert_eq!(classes::WELL_KNOWN[abi::ILLEGAL_ARGUMENT as usize].0, "Ljava/lang/IllegalArgumentException;");
    assert_eq!(classes::WELL_KNOWN[abi::NULL_POINTER as usize].0, "Ljava/lang/NullPointerException;");
    assert_eq!(classes::WELL_KNOWN[abi::INDEX_OUT_OF_BOUNDS as usize].0, "Ljava/lang/IndexOutOfBoundsException;");
}

/// The pad's app table: PadActivity launches, its onCreate and PadView's three callbacks have slots, every other class keeps the library's, and the library classes the library makes objects of have their ids.
#[test]
fn the_pad_has_its_app_table() {
    let dex = pad();
    let m = classes::Model::new(&dex).unwrap();
    let (activity, init) = compile::launcher(&m, None).unwrap();
    assert_eq!(m.classes[activity as usize].desc, "Lorg/ferros/pad/PadActivity;");
    assert_eq!(dex.method_name(init), "<init>");
    let (t, fixups) = compile::app_table(&m, activity);
    let u32_at = |at: usize| u32::from_le_bytes(t[at..at + 4].try_into().unwrap());
    assert_eq!(u32_at(abi::APP_ACTIVITY), activity);
    assert_eq!(u32_at(abi::APP_CLASS_COUNT) as usize, m.classes.len());
    // The Java heap is the library's collector's: no reserve.
    assert_eq!(u64::from_le_bytes(t[abi::APP_RESERVE..abi::APP_RESERVE + 8].try_into().unwrap()), 0);
    // The class table, the heap, the activity's maker, the shadow stack's top, the statics and one trampoline per callback.
    assert_eq!(fixups.len(), 5 + abi::CALLBACKS.len());
    // The pad's statics hold no reference: the list is empty.
    let list = u32_at(abi::APP_STATIC_REFS) as usize;
    assert_eq!(u32_at(list), 0);
    // Each library class the pad names has its id; the rest (a bitmap's, a paint style's) 0.
    for (k, desc) in abi::LIBRARY_CLASSES.iter().enumerate() {
        let id = u32_at(abi::APP_LIBRARY_IDS + 4 * k) as usize;
        if k <= abi::ARRAY_LIST {
            assert_eq!(&m.classes[id].desc, desc);
        } else {
            assert_eq!(id, 0, "{desc}");
        }
    }
    let slot = |class: &str, cb: usize| {
        let id = m.classes.iter().position(|c| c.desc == class).unwrap();
        u32_at(abi::APP_SLOTS + 4 * (id * abi::CALLBACKS.len() + cb)) as i32
    };
    let view = m.classes.iter().find(|c| c.desc == "Lorg/ferros/pad/PadView;").unwrap();
    let at = |name: &str| view.vtable.iter().position(|&v| dex.method_name(v) == name).unwrap() as i32;
    assert_eq!(slot("Lorg/ferros/pad/PadView;", abi::ON_DRAW), at("onDraw"));
    assert_eq!(slot("Lorg/ferros/pad/PadView;", abi::ON_SIZE_CHANGED), at("onSizeChanged"));
    assert_eq!(slot("Lorg/ferros/pad/PadView;", abi::ON_TOUCH_EVENT), at("onTouchEvent"));
    assert_eq!(slot("Lorg/ferros/pad/PadView;", abi::ON_CREATE), -1);
    assert_eq!(slot("Lorg/ferros/pad/PadActivity;", abi::ON_CREATE), 0);
    assert_eq!(slot("Lorg/ferros/pad/PadActivity;", abi::ON_DRAW), -1);
    assert_eq!(slot("Ljava/util/ArrayList;", abi::ON_DRAW), -1);
}

/// Every `bl` in toka's own functions (not the library's text), as (from, to) image offsets.
fn calls(image: &crate::link::Image) -> Vec<(usize, usize)> {
    let mut out = vec![];
    for f in image.functions.iter().filter(|f| f.name.namespace != crate::environ::NS_LIBRARY) {
        for at in (f.offset..f.offset + f.len).step_by(4) {
            let w = u32::from_le_bytes(image.bytes[at..at + 4].try_into().unwrap());
            if w & 0xFC00_0000 == 0x9400_0000 {
                let d = ((w << 6) as i32 >> 6) as isize * 4;
                out.push((at, (at as isize + d) as usize));
            }
        }
    }
    out
}

/// What every link of the pad with a library must show: no member unresolved, the header's branch and growing heap, the library's text inside the checked span, and each member's call landing on its symbol.
fn assert_linked(image: &crate::link::Image, lib: &crate::elf::Library) {
    assert!(image.unresolved.is_empty(), "{:?}", image.unresolved);
    assert!(image.checked > 0);
    assert_eq!(u32::from_le_bytes(image.bytes[0..4].try_into().unwrap()) >> 26, 0b000101);
    assert_eq!(u32::from_le_bytes(image.bytes[4..8].try_into().unwrap()) & 1, 1);
    assert_eq!(u64::from_le_bytes(image.bytes[48..56].try_into().unwrap()), crate::link::HEAP_DEVICE);
    let (place, text) = image.library;
    assert_eq!(place % (1 << 12), 0);
    assert_eq!(text, lib.text_len);
    assert_eq!(image.text_len, place + text);
    assert_eq!(&image.bytes[place..place + text], &lib.image[..text]);
    let targets: Vec<usize> = calls(image).into_iter().map(|(_, to)| to).collect();
    let stub = image.functions.iter().find(|f| f.name == cranelift_codegen::ir::UserExternalName::new(crate::environ::NS_RUNTIME, crate::environ::RUNTIME_UNRESOLVED)).unwrap().offset;
    assert!(!targets.contains(&stub), "a call still lands on the unresolved stub");
    for d in SURFACE.iter() {
        let at = place + lib.symbol(&abi::symbol(d)).unwrap() as usize;
        assert!(targets.contains(&at), "no call lands on {d}'s symbol");
    }
    assert!(targets.contains(&(place + lib.symbol(abi::MAIN).unwrap() as usize)), "the entry does not call the host loop");
}

/// A library made in memory: a text of `brk #0` (which the checker accepts), the host loop at 0 and each member the pad calls at a word of its own.
#[test]
fn pad_links_with_a_library_in_memory() {
    let mut symbols = vec![(abi::MAIN.to_string(), 0u64), (abi::ALLOC.to_string(), 4), (abi::ALLOC_QUIET.to_string(), 8)];
    for (k, d) in SURFACE.iter().enumerate() {
        symbols.push((abi::symbol(d), 4 * (k as u64 + 3)));
    }
    let text_len = 4 * (SURFACE.len() + 3);
    let mut image: Vec<u8> = (0..text_len / 4).flat_map(|_| 0xD420_0000u32.to_le_bytes()).collect();
    image.resize(1 << 12, 0);
    image.extend_from_slice(b"data");
    let lib = crate::elf::Library { image, text_len, symbols };
    let out = compile::compile_app(&pad_bytes(), &Options::default(), &lib, None).unwrap();
    assert_linked(&out, &lib);
    // The library's data at the same distance from its text as its own link put it.
    assert_eq!(&out.bytes[out.library.0 + (1 << 12)..][..4], b"data");
    // A member the library lacks stays unresolved, named.
    let mut short = crate::elf::Library { image: lib.image.clone(), text_len, symbols: lib.symbols.clone() };
    short.symbols.retain(|(n, _)| *n != abi::symbol("android.view.View.invalidate()V"));
    let out = compile::compile_app(&pad_bytes(), &Options::default(), &short, None).unwrap();
    assert_eq!(out.unresolved, ["android.view.View.invalidate()V"]);
}

/// The real library (crates/android, built masked): `TOKA_ANDROID_LIB`, or the masked build's default place (`tools/ferros-masked-build.sh crates/android android --entry ferros_android_main` → target/masked/android/android.elf).
/// Ignored by default: it needs the masked build (nightly, ferros-as); `cargo test -- --ignored` runs it.
#[test]
#[ignore = "needs crates/android built masked (TOKA_ANDROID_LIB or target/masked/android/android.elf)"]
fn pad_links_with_the_android_library() {
    let path = std::env::var("TOKA_ANDROID_LIB").unwrap_or_else(|_| format!("{}/../target/masked/android/android.elf", env!("CARGO_MANIFEST_DIR")));
    let elf = std::fs::read(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
    let lib = crate::elf::read(&elf).unwrap();
    // `compile_app` returns an image only once the checker passed every function and the whole text, the library's included.
    let image = compile::compile_app(&pad_bytes(), &Options::default(), &lib, None).unwrap();
    assert_linked(&image, &lib);
}

// ---- interfaces (docs/APK.md "Interfaces"): tests/apk/iface, plain Java built by its build.sh, the DEX kept as a fixture ----

fn iface_bytes() -> Vec<u8> {
    let path = format!("{}/tests/apk/iface/iface.dex", env!("CARGO_MANIFEST_DIR"));
    std::fs::read(&path).unwrap_or_else(|e| panic!("{path}: {e} (the fixture tests/apk/iface/build.sh copies)"))
}

/// Every class's interfaces, flattened, and the selectors each interface is called by.
#[test]
fn interfaces_are_modelled() {
    let dex = parse(&iface_bytes()).unwrap();
    let m = classes::Model::new(&dex).unwrap();
    let id = |d: &str| m.id_of(d).unwrap();
    let (shape, named, list, square, circle, round, array_list) = (id("Lorg/ferros/iface/Shape;"), id("Lorg/ferros/iface/Named;"), id("Ljava/util/List;"), id("Lorg/ferros/iface/Square;"), id("Lorg/ferros/iface/Circle;"), id("Lorg/ferros/iface/Round;"), id("Ljava/util/ArrayList;"));
    assert!(m.iface[shape as usize] && m.iface[named as usize] && m.iface[list as usize] && !m.iface[square as usize]);
    let mut both = vec![shape, named];
    both.sort_unstable();
    assert_eq!(m.implements[square as usize], both);
    // Circle's from Round, its superclass; ArrayList's from the library's table (List is the one of them this DEX names).
    assert_eq!(m.implements[circle as usize], [shape]);
    assert_eq!(m.implements[round as usize], [shape]);
    assert_eq!(m.implements[array_list as usize], [list]);
    let sels = |i: u32| m.selectors[i as usize].iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>();
    assert_eq!(sels(list), ["add(Ljava/lang/Object;)Z", "size()I"]);
    assert!(sels(shape).contains(&"area()F") && sels(shape).contains(&"scaled(F)F"));
    // Round has a slot for Shape's area (a miranda method), so its own call of area() is virtual.
    let r = m.classes[round as usize].vtable.iter().map(|&v| dex.method_name(v)).collect::<Vec<_>>();
    assert!(r.contains(&"area"), "{r:?}");
    let sel = |i: u32, k: &str| m.selectors[i as usize].iter().position(|(x, _)| x == k).unwrap();
    assert_eq!(m.itable_slot(circle, shape, sel(shape, "scaled(F)F")), classes::Slot::App(method(&dex, "Lorg/ferros/iface/Round;", "scaled").method));
    assert_eq!(m.itable_slot(array_list, list, sel(list, "size()I")), classes::Slot::Library { import: "java.util.ArrayList.size()I".into(), proto: m.selectors[list as usize][sel(list, "size()I")].1 });
    assert_eq!(m.itable_slot(round, shape, sel(shape, "area()F")), classes::Slot::None);
}

/// The fixture compiles checker-clean, and each class's interface table in the image points at the methods (an app method's function, or a thunk to the library member).
#[test]
fn interface_tables_point_at_the_methods() {
    let bytes = iface_bytes();
    let dex = parse(&bytes).unwrap();
    let m = classes::Model::new(&dex).unwrap();
    for opts in [Options::default(), Options { bti: true, ..Options::default() }] {
        compile::compile(&bytes, &opts, Some("Lorg/ferros/iface/Main;.main")).unwrap();
    }
    let image = compile::compile(&bytes, &Options::default(), Some("Lorg/ferros/iface/Main;.main")).unwrap();
    assert!(image.unresolved.contains(&"java.util.ArrayList.size()I".to_string()));
    let table = image.text_len.next_multiple_of(1 << 12);
    let word = |at: usize| u32::from_le_bytes(image.bytes[at..at + 4].try_into().unwrap());
    let function_at = |rel: u32| {
        let target = (table as i64 + i64::from(rel as i32)) as usize;
        image.functions.iter().find(|f| f.offset == target).unwrap().name.clone()
    };
    let id = |d: &str| m.id_of(d).unwrap();
    for (class, iface, sel, want) in [
        ("Lorg/ferros/iface/Square;", "Lorg/ferros/iface/Named;", "id()I", Some(("Lorg/ferros/iface/Square;", "id"))),
        ("Lorg/ferros/iface/Circle;", "Lorg/ferros/iface/Shape;", "area()F", Some(("Lorg/ferros/iface/Circle;", "area"))),
        ("Lorg/ferros/iface/Circle;", "Lorg/ferros/iface/Shape;", "scaled(F)F", Some(("Lorg/ferros/iface/Round;", "scaled"))),
        ("Ljava/util/ArrayList;", "Ljava/util/List;", "add(Ljava/lang/Object;)Z", None),
    ] {
        let (c, i) = (id(class), id(iface));
        let it = table + word(table + c as usize * classes::CLASS_ENTRY as usize + abi::CLASS_ITABLE) as usize;
        let n = word(it) as usize;
        let k = (0..n).find(|&k| word(it + 8 + 8 * k) == i).unwrap_or_else(|| panic!("{class} has no table for {iface}"));
        let methods = table + word(it + 12 + 8 * k) as usize;
        let s = m.selectors[i as usize].iter().position(|(x, _)| x == sel).unwrap();
        let got = function_at(word(methods + 4 * s));
        match want {
            Some((wc, wn)) => assert_eq!(got, cranelift_codegen::ir::UserExternalName::new(crate::environ::NS_FUNC, method(&dex, wc, wn).method), "{class} {sel}"),
            None => assert_eq!((got.namespace, got.index & !0xFF), (crate::environ::NS_RUNTIME, crate::environ::RUNTIME_THUNK), "{class} {sel}: a thunk"),
        }
    }
}

// ---- the second app (docs/APK.md "The second app"): tests/apk/toddler, its DEX a fixture copied from build/ after its build.sh ----

/// Toddler draw compiles checker-clean in ring, fixed and BTI mode, and its library members are exactly SURFACE.md's: linked against a library in memory that defines them all, nothing is left unresolved.
#[test]
fn toddler_compiles_and_links() {
    let path = format!("{}/tests/apk/toddler/toddler.dex", env!("CARGO_MANIFEST_DIR"));
    let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
    let dex = parse(&bytes).unwrap();
    let s = scan::scan(&dex).unwrap();
    let imports = s.imports();
    assert_eq!(imports.len(), 44, "{imports:?}");
    for opts in [Options::default(), Options { bti: true, ..Options::default() }, Options { mask: crate::Mask::Fixed(32), ..Options::default() }] {
        let image = compile::compile(&bytes, &opts, None).unwrap();
        assert_eq!(sorted(&image.unresolved), imports, "{opts:?}");
    }
    let mut symbols = vec![(abi::MAIN.to_string(), 0u64), (abi::ALLOC.to_string(), 4), (abi::ALLOC_QUIET.to_string(), 8)];
    for (k, d) in imports.iter().enumerate() {
        symbols.push((abi::symbol(d), 4 * (k as u64 + 3)));
    }
    let text_len = 4 * (imports.len() + 3);
    let mut image: Vec<u8> = (0..text_len / 4).flat_map(|_| 0xD420_0000u32.to_le_bytes()).collect();
    image.resize(1 << 12, 0);
    let lib = crate::elf::Library { image, text_len, symbols };
    let out = compile::compile_app(&bytes, &Options::default(), &lib, None).unwrap();
    assert!(out.unresolved.is_empty(), "{:?}", out.unresolved);
}

// ---- the scan of a whole program (docs/APK.md "Keep"): multidex, deferred statics, the manifest, the summary ----

fn fixture(path: &str) -> Vec<u8> {
    let p = format!("{}/tests/apk/{path}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read(&p).unwrap_or_else(|e| panic!("{p}: {e}"))
}

/// The interface fixture split in two DEX files (Circle in iface-b.dex extends Round in iface-a.dex) reads as one program: the merged scan is the single file's, member for member, and no app class is taken for the platform's.
#[test]
fn two_dex_files_scan_as_one_program() {
    let one = parse(&iface_bytes()).unwrap();
    let whole = scan::scan(&one).unwrap();
    let (a, b) = (parse(&fixture("iface/iface-a.dex")).unwrap(), parse(&fixture("iface/iface-b.dex")).unwrap());
    // Each file alone takes the other's classes for the library's.
    let alone = scan::scan(&b).unwrap();
    assert!(alone.library.iter().any(|c| c.name == "org.ferros.iface.Round"));
    let merged = merge::merge(vec![a, b]).unwrap();
    assert_eq!(merged.pools.len(), 2);
    let s = scan::scan(&merged).unwrap();
    assert_eq!(s.imports(), whole.imports());
    assert!(!s.library.iter().any(|c| c.name.starts_with("org.ferros")));
    let mut defined: Vec<&String> = s.defined.iter().map(|(c, _)| c).collect();
    defined.sort();
    let mut want: Vec<&String> = whole.defined.iter().map(|(c, _)| c).collect();
    want.sort();
    assert_eq!(defined, want);
    assert_eq!(s.arrays, whole.arrays);
    // Circle's chain crosses the files: its superclass is the app's Round, and Shape's selectors and Circle's table are as in one file.
    let m = classes::Model::new(&merged).unwrap();
    let circle = m.id_of("Lorg/ferros/iface/Circle;").unwrap();
    let round = m.id_of("Lorg/ferros/iface/Round;").unwrap();
    assert_eq!(m.classes[circle as usize].superclass, round);
    assert_eq!(m.implements[circle as usize], [m.id_of("Lorg/ferros/iface/Shape;").unwrap()]);
    // Every instruction's index of iface-b reaches the merged tables thru its pool: a type it names by its own index is the merged type of the same descriptor.
    let main = merged.classes.iter().find(|c| merged.type_desc(c.class) == "Lorg/ferros/iface/Main;").unwrap();
    let code = merged.methods_of(main).find(|em| merged.method_name(em.method) == "main").unwrap().code.as_ref().unwrap();
    assert_eq!(code.pool, 1);
    let news: Vec<String> = insn::decode(&code.insns).unwrap().into_iter().filter_map(|i| match i.op {
        Op::NewInstance { ty, .. } => merged.insn_index(code, Table::Type, ty).map(|t| merged.type_desc(t).to_string()),
        _ => None,
    }).collect();
    assert!(news.contains(&"Lorg/ferros/iface/Square;".to_string()), "{news:?}");
    // The compiler keeps its refusal of a program of several files.
    let e = compile::compile_dex(&merged, &Options::default(), Some("Lorg/ferros/iface/Main;.main")).err().unwrap();
    assert!(e.contains("multidex"), "{e}");
    // A class two files both define is refused.
    let e = merge::merge(vec![pad(), pad()]).err().unwrap();
    assert!(e.contains("defined in two DEX files"), "{e}");
}

/// A static field whose initial value is a string is read by the scan and counted, and refused by the compiler, its reason as before.
#[test]
fn a_string_static_is_scanned_and_refused_by_the_compiler() {
    let mut dex = pad0();
    let view = dex.classes[1].class;
    // A new static field of PadView's, named as a method name the pool already has.
    let ty = dex.fields[0].ty;
    dex.fields.push(FieldId { class: view, ty, name: dex.methods[0].name });
    let field = (dex.fields.len() - 1) as u32;
    dex.classes[1].static_fields.push(EncodedField { field, access: ACC_STATIC });
    dex.classes[1].static_values.push(Value::String(0));
    let s = scan::scan(&dex).unwrap();
    assert_eq!(s.deferred.len(), 1);
    assert!(scan::summary(&dex, &s, None).contains("initial value (read here, refused by the compiler until its later stage): 1"));
    let e = compile::compile_dex(&dex, &Options::default(), None).err().unwrap();
    assert!(e.contains("strings and class objects in static_values come in a later stage"), "{e}");
}

/// The pad's and Toddler draw's manifests: their packages and launcher activities, no application class of their own.
#[cfg(feature = "apk")]
#[test]
fn manifests_give_the_launch_path() {
    for (apk, package, launcher) in [("pad/pad.apk", "org.ferros.pad", "org.ferros.pad.PadActivity"), ("toddler/toddler.apk", "org.ferros.toddler", "org.ferros.toddler.DrawActivity")] {
        let (dexes, manifest) = program_files(fixture(apk)).unwrap();
        assert_eq!(dexes.len(), 1);
        let l = axml::launch(&manifest.unwrap()).unwrap();
        assert_eq!(l, axml::Launch { package: package.into(), application: None, launchers: vec![(launcher.into(), None)] });
    }
    // A DEX alone has no manifest; a file that is not binary XML is refused.
    assert!(program_files(pad_bytes()).unwrap().1.is_none());
    assert!(axml::launch(b"<manifest/>").is_err());
}

/// The summary's numbers on the pad: its surface by package, its own classes and methods.
#[test]
fn the_summary_counts_the_pad() {
    let dex = pad();
    let s = scan::scan(&dex).unwrap();
    let rows = scan::by_package(&s);
    let row = |p: &str| *rows.iter().find(|r| r.0 == p).unwrap();
    assert_eq!(row("android.view."), ("android.view.", 2, 6, 0));
    assert_eq!(row("android."), ("android.", 8, 14, 1));
    assert_eq!(row("java.util."), ("java.util.", 1, 5, 0));
    let (c, m, f) = rows.iter().fold((0, 0, 0), |a, r| (a.0 + r.1, a.1 + r.2, a.2 + r.3));
    assert_eq!((c, m + f), (s.library.len(), SURFACE.len()));
    let own = scan::own(&dex);
    assert_eq!((own.classes, own.methods, own.with_code, own.native, own.interfaces, own.annotations), (2, 7, 7, 0, 0, 0));
}
