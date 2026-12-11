//! The kernel form (valhall::ssa::form, GPU-KISTS.md Decided 2026-12-08): a recorded kernel written as VSF, read back and compiled to the same words; a form written by hand run in the emulator; and hostile forms, each refused with its reason and no panic.
#![cfg(all(feature = "form", feature = "sim"))]

use valhall::sim::{run, Memory};
use valhall::ssa::form::{from_vsf, to_vsf, Refusal, Ty, Why};
use valhall::ssa::{self, Refused, F, H, M, U};
use vsf::{VsfSection, VsfType, F16};

/// The recorder holds one recording at a time.
static RECORDING: std::sync::Mutex<()> = std::sync::Mutex::new(());

const OUT: u64 = 0x8000_0000;
const IN: u64 = OUT + (1 << 12);

type Field = (&'static str, Option<VsfType>);
type Section = (&'static str, Vec<Field>);

fn u(n: u64) -> Option<VsfType> {
    Some(VsfType::u(n as usize, false))
}
fn i(n: i64) -> Option<VsfType> {
    Some(VsfType::i(n as isize))
}
fn f(x: f32) -> Option<VsfType> {
    Some(VsfType::f5(x))
}
/// One f16, the nearest to `x`.
fn h(x: f32) -> Option<VsfType> {
    Some(VsfType::f4(F16::from_f32(x)))
}

/// One section, each field as given (None: a flag), by no schema: what a hostile writer can make.
fn section((name, fields): &Section) -> VsfSection {
    let mut s = VsfSection::new(*name);
    for (field, v) in fields {
        match v {
            Some(v) => s.add_field(*field, v.clone()),
            None => s.add_flag(*field),
        }
    }
    s
}

/// A document of these sections, each with its own table-of-contents entry.
fn file(tops: Vec<VsfSection>) -> Vec<u8> {
    let mut b = vsf::VsfBuilder::new().creation_time_oscillations(0).provenance_only();
    for s in tops {
        b = b.add_section_direct(s);
    }
    b.build().unwrap()
}

/// The first of `sections` with the rest nested in it, in order.
fn nest(sections: &[Section]) -> VsfSection {
    let mut top = section(&sections[0]);
    for s in &sections[1..] {
        top.add_nested_section(section(s));
    }
    top
}

/// A document of one section, the first of `sections`, the rest nested in it: the form's shape when the first is `kernel`.
fn doc(sections: &[Section]) -> Vec<u8> {
    file(vec![nest(sections)])
}

fn refused(bytes: &[u8]) -> Why {
    match from_vsf(bytes) {
        Ok(_) => panic!("a hostile form was taken"),
        Err(Refusal { why, .. }) => why,
    }
}

fn kernel(caller: u64, shared: u64) -> Section {
    ("kernel", vec![("caller_slots", u(caller)), ("uniform_slots", u(16)), ("workgroup_log2", u(4)), ("shared_bytes", u(shared))])
}

/// out[g] = in[g] · 2: slot 0 the output, slot 1 the input.
fn doubling() -> Vec<Section> {
    vec![
        kernel(2, 0),
        ("binding", vec![("slot", u(0)), ("store", None)]),
        ("binding", vec![("slot", u(1)), ("load", None)]),
        ("gid", vec![("at", u(0))]),
        ("load32", vec![("at", u(1)), ("binding", u(1)), ("shift", u(2)), ("offset", i(0)), ("index", u(0))]),
        ("as_f32", vec![("at", u(2)), ("of", u(1))]),
        ("const_f32", vec![("at", u(3)), ("value", f(2.))]),
        ("fmul", vec![("at", u(4)), ("a", u(2)), ("b", u(3))]),
        ("store", vec![("at", u(5)), ("binding", u(0)), ("shift", u(2)), ("offset", i(0)), ("index", u(0)), ("value", u(4))]),
    ]
}

fn why(sections: &[Section]) -> Why {
    refused(&doc(sections))
}

/// `doubling` with section `n` replaced.
fn with(n: usize, s: Section) -> Vec<Section> {
    let mut d = doubling();
    d[n] = s;
    d
}

#[test]
fn a_form_by_hand_runs() {
    let c = from_vsf(&doc(&doubling())).unwrap().try_compile().unwrap();
    let mut mem = Memory { base: OUT, bytes: vec![0; 1 << 13] };
    for g in 0..64u32 {
        mem.write32(IN + 4 * g as u64, (g as f32 * 1.5).to_bits());
    }
    let mut uniforms = vec![OUT, IN];
    uniforms.extend_from_slice(&c.consts);
    for g in 0..64u32 {
        run(&c.words, &uniforms, [g, 0], &mut mem);
    }
    for g in 0..64u32 {
        assert_eq!(f32::from_bits(mem.read32(OUT + 4 * g as u64)), g as f32 * 3.);
    }
}

/// A loop, a block, params, f16 pairs with a narrowed half, a shared word, an atomic and the narrow loads, recorded.
fn record(light: f32) {
    ssa::begin();
    ssa::reserve(3);
    ssa::workgroup(4, 64);
    let g = ssa::gid();
    let x = F::from_bits(ssa::load(1, g, 2, 0));
    let k = F::from_bits(ssa::param(light.to_bits()));
    let (acc, _) = ssa::iterate(
        8,
        (x, M::splat(true)),
        |n, (acc, _)| {
            let running = (acc * acc + n).lt(F::splat(64.));
            ((acc, running), running)
        },
        |_, (acc, running)| (F::select(running, acc * k + 0.25, acc), running),
    );
    let big = acc.gt(F::splat(4.));
    let (shaded,) = ssa::when(big, (acc,), || ((acc.sqrt() - 1.).max(F::splat(0.)).min(F::splat(1.)),));
    let h = H::pack(shaded, x) * H::splat2(0.5, 2.) + H::splat_f(k) + H::param2(light, 1.);
    let byte = ssa::load8(1, g, 0, 1) + ssa::load16(1, g, 1, 2);
    ssa::shared_store(ssa::local_id(), 2, 0, byte);
    ssa::barrier();
    let other = ssa::shared_load(ssa::local_id() ^ U::splat(1), 2, 0);
    ssa::atomic_add(2, other & U::splat(7), 2, 4, U::splat(1));
    ssa::store(0, 3, 0, h.to_bits());
    ssa::store(0, 3, 4, (h.hi_f() + F::from_u32(ssa::uniform(2, 1))).to_bits() ^ (other << 3));
}

#[test]
fn a_recording_comes_back_to_the_same_words() {
    let _turn = RECORDING.lock().unwrap_or_else(|e| e.into_inner());
    record(0.75);
    let first = ssa::finish();
    let form = to_vsf(&first, 0).unwrap();
    let back = from_vsf(&form).unwrap();
    assert_eq!(first.key(), back.key());
    assert_eq!(first.params(), back.params());
    let (mut a, mut b) = (first.compile(), back.try_compile().unwrap());
    assert!(a.words.len() > 40 && a.words == b.words && a.consts == b.consts && a.regs64 == b.regs64);
    assert_eq!((b.wg_log2, b.shared_bytes), (4, 64));
    // Another frame's params bind into both alike: the form's kernel is the one compiled kernel.
    record(0.5);
    let next = ssa::finish();
    assert_eq!(next.key(), first_key(&form));
    a.bind(next.params());
    b.bind(next.params());
    assert!(a.words == b.words && a.consts == b.consts);
    // The form says the same thing twice: written again from what was read, the same bytes.
    assert_eq!(to_vsf(&from_vsf(&form).unwrap(), 0).unwrap(), form);
}

/// A recording with a texture sample has no form: a form is what a stowed kist's kernel is read from, and a kist has no sampler.
#[test]
fn a_sample_has_no_form() {
    let _turn = RECORDING.lock().unwrap_or_else(|e| e.into_inner());
    ssa::begin();
    ssa::reserve(2);
    let x = F::from_u32(ssa::gid());
    ssa::store(0, 2, 0, ssa::sample(1, x, x, 0).to_bits());
    assert_eq!(to_vsf(&ssa::finish(), 0).map_err(|r| r.why), Err(Why::Unwritable));
}

fn first_key(form: &[u8]) -> u64 {
    from_vsf(form).unwrap().key()
}

#[test]
fn truncated_and_flipped_forms_are_refused() {
    let good = doc(&doubling());
    for cut in 0..good.len() {
        assert!(from_vsf(&good[..cut]).is_err(), "a form cut to {cut} bytes was taken");
    }
    // Any one byte changed: refused, or (never seen) a form that still checks; no panic either way, and what is taken still compiles or is refused by the back end.
    let mut taken = 0;
    for at in 0..good.len() {
        for bit in [1u8, 0x10, 0x80] {
            let mut bad = good.clone();
            bad[at] ^= bit;
            if let Ok(r) = from_vsf(&bad) {
                taken += 1;
                let _ = r.try_compile();
            }
        }
    }
    assert_eq!(taken, 0, "the provenance hash covers every byte");
}

#[test]
fn references() {
    // Its own place, and one after it.
    assert_eq!(why(&with(7, ("fmul", vec![("at", u(4)), ("a", u(4)), ("b", u(3))]))), Why::Forward);
    assert_eq!(why(&with(7, ("fmul", vec![("at", u(4)), ("a", u(2)), ("b", u(9))]))), Why::Forward);
    // A store makes no value.
    let mut d = doubling();
    d.push(("store", vec![("at", u(6)), ("binding", u(0)), ("shift", u(2)), ("offset", i(4)), ("index", u(0)), ("value", u(5))]));
    assert_eq!(why(&d), Why::Undefined);
    // A place twice, and one out of order.
    assert_eq!(why(&with(6, ("const_f32", vec![("at", u(2)), ("value", f(2.))]))), Why::Order);
    assert_eq!(why(&with(3, ("gid", vec![("at", u(7))]))), Why::Order);
}

#[test]
fn types() {
    // The load's u32 multiplied as an f32 with no `as_f32`.
    assert_eq!(why(&with(7, ("fmul", vec![("at", u(4)), ("a", u(1)), ("b", u(3))]))), Why::Type { want: Ty::F32, got: Ty::U32 });
    // An f32 as an index.
    assert_eq!(why(&with(8, ("store", vec![("at", u(5)), ("binding", u(0)), ("shift", u(2)), ("offset", i(0)), ("index", u(4)), ("value", u(4))]))), Why::Type { want: Ty::U32, got: Ty::F32 });
    // A select of an f32 and a u32, on a mask that is none.
    let mut d = doubling();
    d.insert(8, ("select", vec![("at", u(5)), ("mask", u(0)), ("a", u(4)), ("b", u(1))]));
    d[9].1[0].1 = u(6);
    assert_eq!(why(&d), Why::Type { want: Ty::Mask, got: Ty::U32 });
    // A lone narrowed half read as a pair, and shown as a u32: its high half was never written.
    let mut d = doubling();
    d.insert(8, ("hnarrow", vec![("at", u(5)), ("a", u(4))]));
    d.insert(9, ("hadd", vec![("at", u(6)), ("a", u(5)), ("b", u(5))]));
    d[10].1[0].1 = u(7);
    assert_eq!(why(&d), Why::Type { want: Ty::F16x2, got: Ty::F16 });
    d[9] = ("as_u32", vec![("at", u(6)), ("of", u(5))]);
    assert_eq!(why(&d), Why::Type { want: Ty::F16x2, got: Ty::F16 });
    d[9] = ("hbroadcast", vec![("at", u(6)), ("of", u(5)), ("high", None)]);
    assert_eq!(why(&d), Why::Type { want: Ty::F16x2, got: Ty::F16 });
    // Its low half broadcast is a pair.
    d[9] = ("hbroadcast", vec![("at", u(6)), ("of", u(5))]);
    d[10] = ("store", vec![("at", u(7)), ("binding", u(0)), ("shift", u(2)), ("offset", i(0)), ("index", u(0)), ("value", u(6))]);
    assert!(from_vsf(&doc(&d)).unwrap().try_compile().is_ok());
    // A constant half said as an f32 or an f64: a half is an `f4`, so what no f16 is cannot be written as one.
    assert_eq!(why(&with(6, ("const_f16x2", vec![("at", u(3)), ("lo", f(0.1)), ("hi", h(1.))]))), Why::Field("lo"));
    assert_eq!(why(&with(6, ("const_f16x2", vec![("at", u(3)), ("lo", h(1.)), ("hi", f(1.))]))), Why::Field("hi"));
    assert_eq!(why(&with(6, ("const_f16x2", vec![("at", u(3)), ("lo", h(1.)), ("hi", Some(VsfType::f6(1.)))]))), Why::Field("hi"));
    assert_eq!(why(&with(6, ("const_f16x2", vec![("at", u(3)), ("lo", h(1.)), ("hi", u(1))]))), Why::Section);
    assert_eq!(why(&with(6, ("const_f16x2", vec![("at", u(3)), ("lo", h(1.))]))), Why::Field("hi"));
    assert_eq!(why(&with(6, ("param_f16x2", vec![("at", u(3)), ("index", u(0)), ("lo", h(1.)), ("hi", f(1.))]))), Why::Field("hi"));
    // An f16 where an f32 is read.
    assert_eq!(why(&with(6, ("const_f32", vec![("at", u(3)), ("value", h(2.))]))), Why::Field("value"));
}

#[test]
fn halves_keep_their_bits() {
    // A quiet NaN with a payload, a signalling one, a subnormal, the greatest half and minus zero: each half's own 16 bits, there and back.
    for (lo, hi) in [(0x7E01u16, 0x8000u16), (0x7C01, 0x0001), (0x7BFF, 0xFC00), (0x3C00, 0xFFFF)] {
        let half = |bits: u16| Some(VsfType::f4(F16::from_bits(bits)));
        let mut d = doubling();
        d.insert(8, ("param_f16x2", vec![("at", u(5)), ("index", u(0)), ("lo", half(lo)), ("hi", half(hi))]));
        d.insert(9, ("const_f16x2", vec![("at", u(6)), ("lo", half(hi)), ("hi", half(lo))]));
        d.insert(10, ("hadd", vec![("at", u(7)), ("a", u(5)), ("b", u(6))]));
        d[11] = ("store", vec![("at", u(8)), ("binding", u(0)), ("shift", u(2)), ("offset", i(0)), ("index", u(0)), ("value", u(7))]);
        let back = from_vsf(&doc(&d)).unwrap();
        assert_eq!(back.params(), [(hi as u32) << 16 | lo as u32]);
        // Written by `to_vsf` and read again: the same kernel and the same params.
        let again = from_vsf(&to_vsf(&back, 0).unwrap()).unwrap();
        assert_eq!((again.key(), again.params()), (back.key(), back.params()));
        let (a, b) = (back.try_compile().unwrap(), again.try_compile().unwrap());
        assert!(a.words == b.words && a.consts == b.consts);
    }
}

/// A section nested `deep` levels under itself, by no schema.
fn chain(name: &'static str, deep: usize) -> VsfSection {
    let mut inner = VsfSection::new(name);
    inner.add_field("at", VsfType::u3(0));
    for _ in 0..deep {
        let mut outer = VsfSection::new(name);
        outer.add_nested_section(inner);
        inner = outer;
    }
    inner
}

#[test]
fn nesting() {
    // The form nests one level: a section inside an operation is refused wherever it sits, under a name the operation does not have, as an operand, as a flag, and under the operation's own name.
    let inside = |op: &Section, name: &'static str| -> Why {
        let mut top = nest(&doubling()[..7]);
        let mut bad = section(op);
        bad.add_nested_section_as(name, chain("gid", 0));
        top.add_nested_section(bad);
        refused(&file(vec![top]))
    };
    let fmul: Section = ("fmul", vec![("at", u(4)), ("a", u(2))]);
    assert_eq!(inside(&fmul, "gid"), Why::Section);
    assert_eq!(inside(&fmul, "b"), Why::Section);
    assert_eq!(inside(&fmul, "fmul"), Why::Section);
    assert_eq!(inside(&("hbroadcast", vec![("at", u(4)), ("of", u(2))]), "high"), Why::Field("high"));
    assert_eq!(inside(&("binding", vec![("slot", u(1))]), "load"), Why::Field("load"));
    // Under one of `kernel`'s own fields: a flag's place, and a number's.
    let under = |name: &'static str, deep: usize| -> Why {
        let mut top = section(&doubling()[0]);
        top.add_nested_section_as(name, chain("gid", deep));
        for s in &doubling()[1..] {
            top.add_nested_section(section(s));
        }
        refused(&file(vec![top]))
    };
    assert_eq!(under("exact", 0), Why::Field("exact"));
    assert_eq!(under("shared_bytes", 0), Why::Section);
    // One of `kernel`'s own fields after a nested section: the layout must be known before any operation is checked.
    let mut top = nest(&doubling());
    top.add_flag("exact");
    assert_eq!(refused(&file(vec![top])), Why::Header);
    let mut late = doubling();
    let shared = late[0].1.pop().unwrap();
    let mut top = nest(&late);
    top.add_field(shared.0, shared.1.unwrap());
    // A field the layout needs, put last: missing where the first nested section needs it.
    assert_eq!(refused(&file(vec![top])), Why::Field("shared_bytes"));
    // A wrapped payload and a bit-packed plane where `kernel` has a number.
    let mut top = section(&doubling()[0]);
    top.add_field("exact", VsfType::v(b'e', vec![1, 2, 3]));
    assert_eq!(refused(&file(vec![top])), Why::Section);
    // As deep as the input is long, 2^16 levels: refused, on no more stack than any other form (vsf reads it on the heap, and the schema never enters it).
    let mut top = nest(&doubling());
    top.add_nested_section(chain("gid", 1 << 16));
    assert_eq!(refused(&file(vec![top])), Why::Section);
    assert_eq!(under("exact", 1 << 16), Why::Field("exact"));
    // The flat form of 2026-12-08, every operation a section of the document: refused at its second section, with no reader kept for it.
    assert_eq!(refused(&file(doubling().iter().map(section).collect())), Why::Kind);
}

#[test]
fn order_is_the_programs_and_names_are_the_ats() {
    // Two operations exchanged, the operations gathered by kind, one dropped: each refused, never read as another program.
    let mut d = doubling();
    d.swap(5, 6);
    assert_eq!(why(&d), Why::Order);
    let mut d = doubling();
    d[3..].sort_by_key(|s| s.0);
    // Gathered, `as_f32` comes first and names a load not yet made.
    assert_eq!(why(&d), Why::Undefined);
    // Three that read nothing, gathered: `gid` after the constants is out of its order.
    let mut d = doubling();
    d.truncate(4);
    d.push(("const_u32", vec![("at", u(1)), ("value", u(1))]));
    d.push(("gid", vec![("at", u(2))]));
    d.push(("const_u32", vec![("at", u(3)), ("value", u(2))]));
    assert!(from_vsf(&doc(&d)).is_ok());
    d[3..].sort_by_key(|s| s.0);
    assert_eq!(why(&d), Why::Order);
    let mut d = doubling();
    d.remove(5);
    assert_eq!(why(&d), Why::Undefined);
    // Two constants of one type exchanged: with operands named by count this would be another program; here it is refused.
    let mut d = doubling();
    d.insert(7, ("const_f32", vec![("at", u(4)), ("value", f(3.))]));
    d[8] = ("fmul", vec![("at", u(5)), ("a", u(2)), ("b", u(3))]);
    d[9] = ("store", vec![("at", u(6)), ("binding", u(0)), ("shift", u(2)), ("offset", i(0)), ("index", u(0)), ("value", u(5))]);
    assert!(from_vsf(&doc(&d)).is_ok());
    d.swap(6, 7);
    assert_eq!(why(&d), Why::Order);
    // A binding may come anywhere before its first use, and not after it.
    let mut d = doubling();
    let b = d.remove(2);
    d.insert(3, b.clone());
    assert!(from_vsf(&doc(&d)).is_ok());
    let mut d = doubling();
    d.remove(2);
    d.push(b);
    assert_eq!(why(&d), Why::Binding);
    // Several sections in one field (the format's `(name:[...],[...])`) are read in their order, as if each had its own field: the same kernel.
    let two = |first: u64, second: u64| -> Vec<u8> {
        let mut top = nest(&doubling()[..4]);
        let add = |at: u64, a: u64| VsfType::section(section(&("iadd", vec![("at", u(at)), ("a", u(a)), ("b", u(0))])).into());
        top.add_field_multi("iadd", vec![add(first, 0), add(second, first)]);
        top.add_nested_section(section(&("store", vec![("at", u(9)), ("binding", u(0)), ("shift", u(2)), ("offset", i(0)), ("index", u(0)), ("value", u(2))])));
        file(vec![top])
    };
    let mut apart = doubling();
    apart.truncate(4);
    apart.push(("iadd", vec![("at", u(1)), ("a", u(0)), ("b", u(0))]));
    apart.push(("iadd", vec![("at", u(2)), ("a", u(1)), ("b", u(0))]));
    apart.push(("store", vec![("at", u(9)), ("binding", u(0)), ("shift", u(2)), ("offset", i(0)), ("index", u(0)), ("value", u(2))]));
    assert_eq!(from_vsf(&two(1, 2)).unwrap().key(), from_vsf(&doc(&apart)).unwrap().key());
    assert_eq!(refused(&two(2, 1)), Why::Order);
    // A kind's field that holds no section, and one that holds a number.
    let mut top = nest(&doubling());
    top.add_flag("gid");
    assert_eq!(refused(&file(vec![top])), Why::Section);
    let mut top = nest(&doubling());
    top.add_field("gid", VsfType::u3(9));
    assert_eq!(refused(&file(vec![top])), Why::Section);
}

#[test]
fn bindings() {
    // A slot past the caller's, a slot no `binding` names, a slot named for another use, a slot named twice.
    assert_eq!(why(&with(4, ("load32", vec![("at", u(1)), ("binding", u(5)), ("shift", u(2)), ("offset", i(0)), ("index", u(0))]))), Why::Binding);
    let mut d = doubling();
    d.remove(2);
    assert_eq!(why(&d), Why::Binding);
    assert_eq!(why(&with(4, ("load32", vec![("at", u(1)), ("binding", u(0)), ("shift", u(2)), ("offset", i(0)), ("index", u(0))]))), Why::Binding);
    assert_eq!(why(&with(4, ("uniform", vec![("at", u(1)), ("binding", u(1))]))), Why::Binding);
    assert_eq!(why(&with(2, ("binding", vec![("slot", u(0)), ("load", None)]))), Why::Binding);
    assert_eq!(why(&with(2, ("binding", vec![("slot", u(2)), ("load", None)]))), Why::Binding);
    // The workgroup's storage with none declared; a place that is both, and neither.
    assert_eq!(why(&with(4, ("load32", vec![("at", u(1)), ("shared", None), ("shift", u(2)), ("offset", i(0)), ("index", u(0))]))), Why::Shared);
    assert_eq!(why(&with(4, ("load32", vec![("at", u(1)), ("binding", u(1)), ("shared", None), ("shift", u(2)), ("offset", i(0)), ("index", u(0))]))), Why::Field("binding"));
    assert_eq!(why(&with(4, ("load32", vec![("at", u(1)), ("shift", u(2)), ("offset", i(0)), ("index", u(0))]))), Why::Field("binding"));
    // An atomic to a slot declared only to store.
    let mut d = doubling();
    d.insert(8, ("atomic_add", vec![("at", u(5)), ("binding", u(0)), ("shift", u(2)), ("offset", u(0)), ("index", u(0)), ("value", u(0))]));
    d[9].1[0].1 = u(6);
    assert_eq!(why(&d), Why::Binding);
}

#[test]
fn sections_and_fields() {
    assert_eq!(why(&with(7, ("jump", vec![("at", u(4)), ("to", u(0))]))), Why::Kind);
    // A field the section does not have, one missing, one twice, one of another VSF type, one out of range.
    assert_eq!(why(&with(7, ("fmul", vec![("at", u(4)), ("a", u(2)), ("b", u(3)), ("c", u(3))]))), Why::Section);
    assert_eq!(why(&with(7, ("fmul", vec![("at", u(4)), ("a", u(2))]))), Why::Field("b"));
    assert_eq!(why(&with(7, ("fmul", vec![("at", u(4)), ("a", u(2)), ("b", u(3)), ("b", u(3))]))), Why::Field("b"));
    assert_eq!(why(&with(6, ("const_f32", vec![("at", u(3)), ("value", Some(VsfType::f6(2.)))]))), Why::Field("value"));
    assert_eq!(why(&with(6, ("const_f32", vec![("at", u(3)), ("value", u(2))]))), Why::Section);
    assert_eq!(why(&with(3, ("gid", vec![("at", Some(VsfType::u0(false)))]))), Why::Field("at"));
    assert_eq!(why(&with(4, ("load32", vec![("at", u(1)), ("binding", u(1)), ("shift", u(8)), ("offset", i(0)), ("index", u(0))]))), Why::Field("shift"));
    assert_eq!(why(&with(4, ("load32", vec![("at", u(1)), ("binding", u(1)), ("shift", u(2)), ("offset", i(40000)), ("index", u(0))]))), Why::Field("offset"));
    assert_eq!(why(&with(4, ("load32", vec![("at", u(1)), ("binding", u(1)), ("shift", u(2)), ("offset", i(-40000)), ("index", u(0))]))), Why::Field("offset"));
    assert_eq!(why(&with(6, ("const_u32", vec![("at", u(3)), ("value", u(1 << 32))]))), Why::Field("value"));
    // The header: missing (the one section is another), nested in itself, twice, with another section beside it, no section at all.
    assert_eq!(why(&doubling()[1..]), Why::Header);
    assert_eq!(why(&with(1, kernel(2, 0))), Why::Kind);
    assert_eq!(refused(&file(vec![nest(&doubling()), nest(&doubling())])), Why::Header);
    assert_eq!(refused(&file(vec![nest(&doubling()), section(&("gid", vec![("at", u(9))]))])), Why::Kind);
    assert_eq!(refused(&file(vec![section(&("gid", vec![("at", u(9))])), nest(&doubling())])), Why::Header);
    assert_eq!(refused(&file(vec![])), Why::Header);
    // A field of `kernel` missing, twice, of another type, one it does not have, a flag with a value.
    assert_eq!(why(&with(0, ("kernel", vec![("caller_slots", u(2)), ("uniform_slots", u(16)), ("workgroup_log2", u(4))]))), Why::Field("shared_bytes"));
    assert_eq!(why(&with(0, ("kernel", vec![("caller_slots", u(2)), ("caller_slots", u(2)), ("uniform_slots", u(16)), ("workgroup_log2", u(4)), ("shared_bytes", u(0))]))), Why::Field("caller_slots"));
    assert_eq!(why(&with(0, ("kernel", vec![("caller_slots", f(2.)), ("uniform_slots", u(16)), ("workgroup_log2", u(4)), ("shared_bytes", u(0))]))), Why::Section);
    assert_eq!(why(&with(0, ("kernel", vec![("caller_slots", u(2)), ("uniform_slots", u(16)), ("workgroup_log2", u(4)), ("shared_bytes", u(0)), ("colour", u(0))]))), Why::Kind);
    assert_eq!(why(&with(0, ("kernel", vec![("caller_slots", u(2)), ("uniform_slots", u(16)), ("workgroup_log2", u(4)), ("shared_bytes", u(0)), ("exact", u(1))]))), Why::Field("exact"));
    // A refusal says which nested section, from 0: the two bindings, then `gid`, then the load.
    let r = from_vsf(&doc(&with(4, ("load32", vec![("at", u(1)), ("binding", u(1)), ("shift", u(8)), ("offset", i(0)), ("index", u(0))])))).err().unwrap();
    assert_eq!((r.why, r.section), (Why::Field("shift"), 3));
    // Out of the back end's ranges.
    assert_eq!(why(&with(0, ("kernel", vec![("caller_slots", u(65)), ("uniform_slots", u(65)), ("workgroup_log2", u(4)), ("shared_bytes", u(0))]))), Why::Field("caller_slots"));
    assert_eq!(why(&with(0, ("kernel", vec![("caller_slots", u(2)), ("uniform_slots", u(1)), ("workgroup_log2", u(4)), ("shared_bytes", u(0))]))), Why::Field("uniform_slots"));
    assert_eq!(why(&with(0, ("kernel", vec![("caller_slots", u(2)), ("uniform_slots", u(16)), ("workgroup_log2", u(9)), ("shared_bytes", u(0))]))), Why::Field("workgroup_log2"));
    assert_eq!(why(&with(0, ("kernel", vec![("caller_slots", u(2)), ("uniform_slots", u(16)), ("workgroup_log2", u(3)), ("shared_bytes", u(0))]))), Why::Field("workgroup_log2"));
    // Params from 0, in order.
    assert_eq!(why(&with(6, ("param_f32", vec![("at", u(3)), ("index", u(1)), ("value", f(2.))]))), Why::Param);
    // Not a document at all.
    assert_eq!(from_vsf(b"fadd 2 3").err().map(|r| r.why), Some(Why::Document));
    assert_eq!(from_vsf(&[]).err().map(|r| r.why), Some(Why::Document));
}

/// `doubling` to the product, then `body`, then a store of value `read`.
fn then(body: Vec<Section>, read: u64) -> Vec<Section> {
    let mut d = doubling();
    d.truncate(8);
    d.extend(body);
    d.push(("store", vec![("at", u(90)), ("binding", u(0)), ("shift", u(2)), ("offset", i(0)), ("index", u(0)), ("value", u(read))]));
    d
}

#[test]
fn blocks() {
    let mask: Section = ("flt", vec![("at", u(10)), ("a", u(2)), ("b", u(3))]);
    let other: Section = ("fgt", vec![("at", u(11)), ("a", u(2)), ("b", u(3))]);
    let open: Section = ("block_begin", vec![("at", u(12)), ("mask", u(10))]);
    let inside: Section = ("fadd", vec![("at", u(13)), ("a", u(4)), ("b", u(3))]);
    let close: Section = ("block_end", vec![("at", u(14))]);
    // The block's value read after it: an invocation the mask skipped never made it.
    assert_eq!(why(&then(vec![mask.clone(), other.clone(), open.clone(), inside.clone(), close.clone()], 13)), Why::Scope);
    // Thru a change of type too, and as the side of a select on another mask, and as its other side.
    let cast: Section = ("as_u32", vec![("at", u(15)), ("of", u(13))]);
    assert_eq!(why(&then(vec![mask.clone(), other.clone(), open.clone(), inside.clone(), close.clone(), cast], 15)), Why::Scope);
    let sel = |m: u64, a: u64, b: u64| -> Section { ("select", vec![("at", u(16)), ("mask", u(m)), ("a", u(a)), ("b", u(b))]) };
    assert_eq!(why(&then(vec![mask.clone(), other.clone(), open.clone(), inside.clone(), close.clone(), sel(11, 13, 4)], 16)), Why::Scope);
    assert_eq!(why(&then(vec![mask.clone(), other.clone(), open.clone(), inside.clone(), close.clone(), sel(10, 4, 13)], 16)), Why::Scope);
    // As the taken side of a select on the block's own mask: the recorder's `when`.
    let good = then(vec![mask.clone(), other.clone(), open.clone(), inside.clone(), close.clone(), sel(10, 13, 4)], 16);
    let c = from_vsf(&doc(&good)).unwrap().try_compile().unwrap();
    let mut mem = Memory { base: OUT, bytes: vec![0; 1 << 13] };
    for g in 0..16u32 {
        mem.write32(IN + 4 * g as u64, (g as f32 - 4.).to_bits());
    }
    let mut uniforms = vec![OUT, IN];
    uniforms.extend_from_slice(&c.consts);
    for g in 0..16u32 {
        run(&c.words, &uniforms, [g, 0], &mut mem);
        let x = g as f32 - 4.;
        assert_eq!(f32::from_bits(mem.read32(OUT + 4 * g as u64)), if x < 2. { x * 2. + 2. } else { x * 2. });
    }
    // A block never closed, one closed twice, a barrier inside one.
    assert_eq!(why(&then(vec![mask.clone(), open.clone(), inside.clone()], 4)), Why::Structure("a loop or a block left open at the end"));
    assert_eq!(why(&then(vec![mask.clone(), open.clone(), close.clone(), ("block_end", vec![("at", u(15))])], 4)), Why::Structure("a block's end with no block open there"));
    assert_eq!(why(&then(vec![mask.clone(), open.clone(), ("barrier", vec![("at", u(13))]), close.clone()], 4)), Why::Barrier);
}

#[test]
fn loops() {
    let zero: Section = ("const_f32", vec![("at", u(10)), ("value", f(0.))]);
    let phi: Section = ("phi", vec![("at", u(20)), ("init", u(10))]);
    let head: Section = ("loop_head", vec![("at", u(30))]);
    let running: Section = ("flt", vec![("at", u(40)), ("a", u(20)), ("b", u(4))]);
    let brk: Section = ("loop_break", vec![("at", u(50)), ("running", u(40))]);
    let next: Section = ("fadd", vec![("at", u(60)), ("a", u(20)), ("b", u(3))]);
    let update: Section = ("loop_update", vec![("at", u(70)), ("phi", u(20)), ("value", u(60))]);
    let end: Section = ("loop_end", vec![("at", u(80)), ("again", u(40))]);
    let whole = vec![zero.clone(), phi, head, running, brk, next, update, end.clone()];
    // The loop counts by 2 from 0 while below the product: out = the first even number not below in · 2.
    let runs = |sections: &[Section]| {
        let c = from_vsf(&doc(sections)).unwrap().try_compile().unwrap();
        let mut mem = Memory { base: OUT, bytes: vec![0; 1 << 13] };
        for g in 0..16u32 {
            mem.write32(IN + 4 * g as u64, (g as f32 * 0.75).to_bits());
        }
        let mut uniforms = vec![OUT, IN];
        uniforms.extend_from_slice(&c.consts);
        for g in 0..16u32 {
            run(&c.words, &uniforms, [g, 0], &mut mem);
            assert_eq!(f32::from_bits(mem.read32(OUT + 4 * g as u64)), ((g as f32 * 1.5) / 2.).ceil() * 2.);
        }
    };
    runs(&then(whole.clone(), 20));
    let without = |n: usize| -> Vec<Section> {
        let mut w = whole.clone();
        w.remove(n);
        w
    };
    let plus = |n: usize, s: Section| -> Vec<Section> {
        let mut w = whole.clone();
        w.insert(n, s);
        w
    };
    // With an exit for the phi (itself: the head changed nothing), the same.
    runs(&then(plus(4, ("loop_exit", vec![("at", u(45)), ("phi", u(20)), ("value", u(20))])), 20));
    // The tail's value read after the loop: an invocation that left at the first break never made it.
    assert_eq!(why(&then(whole.clone(), 60)), Why::Scope);
    // No head, no break, no update for the phi, no end.
    assert_eq!(why(&then(without(2), 20)), Why::Structure("a loop's phis, exits or updates with something else among them"));
    assert_eq!(why(&then(without(4), 20)), Why::Structure("a loop's exit or update out of its place"));
    assert_eq!(why(&then(without(6), 20)), Why::Structure("a phi with no update"));
    assert_eq!(why(&then(without(7), 20)), Why::Structure("a loop's phis, exits or updates with something else among them"));
    // An end with no loop; a loop in a loop; a block that straddles the break.
    assert_eq!(why(&then(vec![zero.clone(), ("flt", vec![("at", u(40)), ("a", u(10)), ("b", u(4))]), end.clone()], 4)), Why::Structure("a loop's end out of its place"));
    assert_eq!(why(&then(plus(4, ("loop_head", vec![("at", u(45))])), 20)), Why::Structure("a loop inside a loop"));
    assert_eq!(why(&then(plus(4, ("phi", vec![("at", u(45)), ("init", u(10))])), 20)), Why::Structure("a loop inside a loop"));
    assert_eq!(why(&then(plus(4, ("block_begin", vec![("at", u(45)), ("mask", u(40))])), 20)), Why::Structure("a loop's break out of its place"));
    assert_eq!(why(&then(plus(5, ("block_end", vec![("at", u(55))])), 20)), Why::Structure("a block's end with no block open there"));
    // An update of another type; one for what is no phi; two for one phi; an exit after the break.
    let mut typed = whole.clone();
    typed[6] = ("loop_update", vec![("at", u(70)), ("phi", u(20)), ("value", u(40))]);
    assert_eq!(why(&then(typed, 20)), Why::Type { want: Ty::F32, got: Ty::Mask });
    let mut stray = whole.clone();
    stray[6] = ("loop_update", vec![("at", u(70)), ("phi", u(10)), ("value", u(60))]);
    assert_eq!(why(&then(stray, 20)), Why::Structure("an exit or update for what is no phi of this loop"));
    assert_eq!(why(&then(plus(7, ("loop_update", vec![("at", u(75)), ("phi", u(20)), ("value", u(60))])), 20)), Why::Structure("a phi with two exits or two updates"));
    assert_eq!(why(&then(plus(5, ("loop_exit", vec![("at", u(55)), ("phi", u(20)), ("value", u(20))])), 20)), Why::Structure("a loop's exit or update out of its place"));
    // A barrier in a loop: an invocation that left never comes to it.
    assert_eq!(why(&then(plus(3, ("barrier", vec![("at", u(35))])), 20)), Why::Barrier);
    // A tail that reads a phi its head changed: the back end's refusal.
    let mut changed = plus(4, ("fadd", vec![("at", u(44)), ("a", u(20)), ("b", u(3))]));
    changed.insert(5, ("loop_exit", vec![("at", u(45)), ("phi", u(20)), ("value", u(44))]));
    assert!(matches!(from_vsf(&doc(&then(changed, 20))).unwrap().try_compile(), Err(Refused::TailReadsPhi { .. })));
}

#[test]
fn the_back_ends_refusals() {
    // More values live at once than the registers hold: A#60 loads all summed afterwards.
    let mut d = doubling();
    d.truncate(4);
    for k in 0..60u64 {
        d.push(("load32", vec![("at", u(10 + k)), ("binding", u(1)), ("shift", u(2)), ("offset", i(4 * k as i64)), ("index", u(0))]));
    }
    d.push(("iadd", vec![("at", u(100)), ("a", u(10)), ("b", u(11))]));
    for k in 2..60u64 {
        d.push(("iadd", vec![("at", u(100 + k - 1)), ("a", u(100 + k - 2)), ("b", u(10 + k))]));
    }
    d.push(("store", vec![("at", u(200)), ("binding", u(0)), ("shift", u(2)), ("offset", i(0)), ("index", u(0)), ("value", u(158))]));
    assert!(matches!(from_vsf(&doc(&d)).unwrap().try_compile(), Err(Refused::Registers { .. })));
    // More instructions than the builder's array held until 2026-12-09 (16384): 2^13 stores, each to an address of its own, and a kernel as any other now.
    let mut d = doubling();
    d.truncate(4);
    for k in 0..1u64 << 13 {
        d.push(("iadd", vec![("at", u(10 + 2 * k)), ("a", u(0)), ("b", u(0))]));
        d.push(("store", vec![("at", u(11 + 2 * k)), ("binding", u(0)), ("shift", u(k & 7)), ("offset", i(0)), ("index", u(10 + 2 * k)), ("value", u(0))]));
    }
    assert!(from_vsf(&doc(&d)).unwrap().try_compile().is_ok_and(|c| c.words.len() > 16384));
    // Nothing to run.
    let mut d = doubling();
    d.truncate(8);
    assert!(matches!(from_vsf(&doc(&d)).unwrap().try_compile(), Err(Refused::Empty)));
    assert!(matches!(from_vsf(&doc(&[kernel(0, 0)])).unwrap().try_compile(), Err(Refused::Empty)));
    // A constant index, in a uniform word: it panicked in the builder (three words on one instruction) before the form could say it.
    let mut d = doubling();
    d.insert(8, ("const_u32", vec![("at", u(5)), ("value", u(5))]));
    d[9] = ("store", vec![("at", u(6)), ("binding", u(0)), ("shift", u(2)), ("offset", i(0)), ("index", u(5)), ("value", u(4))]);
    let c = from_vsf(&doc(&d)).unwrap().try_compile().unwrap();
    let mut mem = Memory { base: OUT, bytes: vec![0; 1 << 13] };
    mem.write32(IN + 12, 7f32.to_bits());
    let mut uniforms = vec![OUT, IN];
    uniforms.extend_from_slice(&c.consts);
    run(&c.words, &uniforms, [3, 0], &mut mem);
    assert_eq!(f32::from_bits(mem.read32(OUT + 20)), 14.);
}

/// xorshift: the same forms every run.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

/// Forms made at random, mostly well typed and now and then not: blocks, a loop, every kind of operand place. None may panic the validator or the back end; what the validator takes, the back end compiles or refuses.
#[test]
fn random_forms_never_panic() {
    const TYPED: &[(&str, &[(&str, Ty)], Ty)] = &[
        ("fadd", &[("a", Ty::F32), ("b", Ty::F32)], Ty::F32),
        ("fmul", &[("a", Ty::F32), ("b", Ty::F32)], Ty::F32),
        ("ffma", &[("a", Ty::F32), ("b", Ty::F32), ("c", Ty::F32)], Ty::F32),
        ("fneg", &[("a", Ty::F32)], Ty::F32),
        ("fmin", &[("a", Ty::F32), ("b", Ty::F32)], Ty::F32),
        ("fmax", &[("a", Ty::F32), ("b", Ty::F32)], Ty::F32),
        ("frcp", &[("a", Ty::F32)], Ty::F32),
        ("ffloor", &[("a", Ty::F32)], Ty::F32),
        ("flt", &[("a", Ty::F32), ("b", Ty::F32)], Ty::Mask),
        ("fge", &[("a", Ty::F32), ("b", Ty::F32)], Ty::Mask),
        ("imul", &[("a", Ty::U32), ("b", Ty::U32)], Ty::U32),
        ("iadd", &[("a", Ty::U32), ("b", Ty::U32)], Ty::U32),
        ("isub", &[("a", Ty::U32), ("b", Ty::U32)], Ty::U32),
        ("shl", &[("a", Ty::U32), ("by", Ty::U32)], Ty::U32),
        ("shr", &[("a", Ty::U32), ("by", Ty::U32)], Ty::U32),
        ("ult", &[("a", Ty::U32), ("b", Ty::U32)], Ty::Mask),
        ("ueq", &[("a", Ty::U32), ("b", Ty::U32)], Ty::Mask),
        ("and", &[("a", Ty::U32), ("b", Ty::U32)], Ty::U32),
        ("xor", &[("a", Ty::U32), ("b", Ty::U32)], Ty::U32),
        ("or", &[("a", Ty::Mask), ("b", Ty::Mask)], Ty::Mask),
        ("f32_to_u32", &[("a", Ty::F32)], Ty::U32),
        ("f32_to_i32", &[("a", Ty::F32)], Ty::U32),
        ("u32_to_f32", &[("a", Ty::U32)], Ty::F32),
        ("fexp", &[("fixed", Ty::U32), ("x", Ty::F32)], Ty::F32),
        ("fadd_lscale", &[("a", Ty::F32), ("b", Ty::F32)], Ty::F32),
        ("flogd", &[("a", Ty::F32)], Ty::F32),
        ("hadd", &[("a", Ty::F16x2), ("b", Ty::F16x2)], Ty::F16x2),
        ("hmul", &[("a", Ty::F16x2), ("b", Ty::F16x2)], Ty::F16x2),
        ("hfma", &[("a", Ty::F16x2), ("b", Ty::F16x2), ("c", Ty::F16x2)], Ty::F16x2),
        ("hmax", &[("a", Ty::F16x2), ("b", Ty::F16x2)], Ty::F16x2),
        ("hmin", &[("a", Ty::F16x2), ("b", Ty::F16x2)], Ty::F16x2),
        ("hneg", &[("a", Ty::F16x2)], Ty::F16x2),
        ("hpack", &[("lo", Ty::F32), ("hi", Ty::F32)], Ty::F16x2),
        ("hnarrow", &[("a", Ty::F32)], Ty::F16),
        ("hbroadcast", &[("of", Ty::F16)], Ty::F16x2),
        ("hwiden", &[("of", Ty::F16x2)], Ty::F32),
        ("frexpe", &[("a", Ty::F32)], Ty::U32),
        ("as_f32", &[("of", Ty::U32)], Ty::F32),
        ("as_u32", &[("of", Ty::F32)], Ty::U32),
        ("as_f16x2", &[("of", Ty::U32)], Ty::F16x2),
        ("as_mask", &[("of", Ty::U32)], Ty::Mask),
        ("as_u32", &[("of", Ty::Mask)], Ty::U32),
    ];
    struct Gen {
        rng: Rng,
        out: Vec<Section>,
        vals: Vec<(u64, Ty)>,
        at: u64,
    }
    impl Gen {
        fn at(&mut self) -> Option<VsfType> {
            self.at += 1 + self.rng.below(3);
            u(self.at)
        }
        /// A value of this type, mostly; now and then any value, or a place that made none.
        fn pick(&mut self, ty: Ty) -> Option<VsfType> {
            let of: Vec<u64> = self.vals.iter().filter(|v| v.1 == ty).map(|v| v.0).collect();
            match self.rng.below(64) {
                0 => u(self.rng.below(self.at + 4)),
                1 if !self.vals.is_empty() => u(self.vals[self.rng.below(self.vals.len() as u64) as usize].0),
                _ if !of.is_empty() => u(of[self.rng.below(of.len() as u64) as usize]),
                _ => u(self.rng.below(self.at + 1)),
            }
        }
        fn made(&mut self, ty: Ty) {
            self.vals.push((self.at, ty));
        }
        fn place(&mut self) -> Vec<Field> {
            let mut p: Vec<Field> = if self.rng.below(8) == 0 { vec![("shared", None)] } else { vec![("binding", u(self.rng.below(3)))] };
            let most = if self.rng.below(32) == 0 { 10 } else { 8 };
            p.push(("shift", u(self.rng.below(most))));
            p
        }
        fn op(&mut self) {
            let at = self.at();
            match self.rng.below(24) {
                0 => {
                    let bits = [0, 1, 5, 31, 32, 0x0302_0100, 0x3F80_0000, 0xFFFF_FFFF, 77][self.rng.below(9) as usize];
                    self.out.push(("const_u32", vec![("at", at), ("value", u(bits))]));
                    self.made(Ty::U32);
                }
                1 => {
                    let x = [0., 1., -0., 0.5, 3.25, f32::NAN, 1e30][self.rng.below(7) as usize];
                    self.out.push(("const_f32", vec![("at", at), ("value", f(x))]));
                    self.made(Ty::F32);
                }
                2 => {
                    self.out.push(("const_f16x2", vec![("at", at), ("lo", h(1.)), ("hi", h(0.))]));
                    self.made(Ty::F16x2);
                }
                3 => {
                    self.out.push(("const_mask", vec![("at", at), ("value", Some(VsfType::u0(self.rng.below(2) == 0)))]));
                    self.made(Ty::Mask);
                }
                4 => {
                    let ty = [Ty::F32, Ty::U32, Ty::F16x2, Ty::Mask][self.rng.below(4) as usize];
                    let (m, a, b) = (self.pick(Ty::Mask), self.pick(ty), self.pick(ty));
                    self.out.push(("select", vec![("at", at), ("mask", m), ("a", a), ("b", b)]));
                    self.made(ty);
                }
                5 | 6 => {
                    let name = ["load32", "load16", "load8"][self.rng.below(3) as usize];
                    let mut fs = vec![("at", at)];
                    fs.extend(self.place());
                    fs.push(("offset", i(self.rng.below(64) as i64 * 4 - 32)));
                    fs.push(("index", self.pick(Ty::U32)));
                    self.out.push((name, fs));
                    self.made(Ty::U32);
                }
                7 | 8 => {
                    let ty = [Ty::F32, Ty::U32, Ty::F16x2, Ty::Mask][self.rng.below(4) as usize];
                    let mut fs = vec![("at", at)];
                    fs.extend(self.place());
                    fs.push(("offset", i(self.rng.below(64) as i64 * 4 - 32)));
                    fs.push(("index", self.pick(Ty::U32)));
                    fs.push(("value", self.pick(ty)));
                    self.out.push(("store", fs));
                }
                9 => {
                    let (x, v) = (self.pick(Ty::U32), self.pick(Ty::U32));
                    self.out.push(("atomic_add", vec![("at", at), ("binding", u(2)), ("shift", u(2)), ("offset", u(self.rng.below(300))), ("index", x), ("value", v)]));
                }
                10 => {
                    let mut fs = vec![("at", at), ("binding", u(self.rng.below(3)))];
                    if self.rng.below(2) == 0 {
                        fs.push(("high", None));
                    }
                    self.out.push(("uniform", fs));
                    self.made(Ty::U32);
                }
                11 => {
                    self.out.push(("gid", vec![("at", at)]));
                    self.made(Ty::U32);
                }
                12 if self.rng.below(8) == 0 => self.out.push(("barrier", vec![("at", at)])),
                _ => {
                    let (name, args, ty) = TYPED[self.rng.below(TYPED.len() as u64) as usize];
                    let mut fs = vec![("at", at)];
                    for a in args {
                        fs.push((a.0, self.pick(a.1)));
                    }
                    self.out.push((name, fs));
                    self.made(ty);
                }
            }
        }
        fn ops(&mut self, most: u64) {
            for _ in 0..self.rng.below(most) {
                match self.rng.below(16) {
                    0 => {
                        let (at, m) = (self.at(), self.pick(Ty::Mask));
                        self.out.push(("block_begin", vec![("at", at), ("mask", m)]));
                        self.ops(6);
                        if self.rng.below(16) != 0 {
                            let at = self.at();
                            self.out.push(("block_end", vec![("at", at)]));
                        }
                    }
                    _ => self.op(),
                }
            }
        }
        fn a_loop(&mut self) {
            let mut phis = Vec::new();
            for _ in 0..self.rng.below(5) {
                let ty = [Ty::F32, Ty::U32, Ty::F16x2, Ty::Mask][self.rng.below(4) as usize];
                let (at, init) = (self.at(), self.pick(ty));
                self.out.push(("phi", vec![("at", at), ("init", init)]));
                self.made(ty);
                phis.push((self.at, ty));
            }
            let at = self.at();
            self.out.push(("loop_head", vec![("at", at)]));
            self.ops(8);
            for &(phi, ty) in &phis {
                if self.rng.below(2) == 0 {
                    let (at, v) = (self.at(), self.pick(ty));
                    self.out.push(("loop_exit", vec![("at", at), ("phi", u(phi)), ("value", v)]));
                }
            }
            let (at, m) = (self.at(), self.pick(Ty::Mask));
            self.out.push(("loop_break", vec![("at", at), ("running", m)]));
            self.ops(8);
            for &(phi, ty) in &phis {
                if self.rng.below(32) != 0 {
                    let (at, v) = (self.at(), self.pick(ty));
                    self.out.push(("loop_update", vec![("at", at), ("phi", u(phi)), ("value", v)]));
                }
            }
            let (at, m) = (self.at(), self.pick(Ty::Mask));
            self.out.push(("loop_end", vec![("at", at), ("again", m)]));
        }
    }
    let (mut taken, mut compiled, mut refused) = (0, 0, [0usize; 4]);
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    for _ in 0..1 << 12 {
        let mut g = Gen { rng: Rng(rng.next() | 1), out: Vec::new(), vals: Vec::new(), at: 0 };
        g.out.push(("kernel", vec![("caller_slots", u(3)), ("uniform_slots", u(3 + g.rng.below(14))), ("workgroup_log2", u(4)), ("shared_bytes", u(64))]));
        for slot in 0..3 {
            g.out.push(("binding", vec![("slot", u(slot)), ("load", None), ("store", None), ("atomic", None), ("value", None)]));
        }
        // A start of each type, so most operands have something to name.
        for (name, fields, ty) in [("gid", vec![], Ty::U32), ("const_f32", vec![("value", f(1.5))], Ty::F32), ("const_mask", vec![("value", Some(VsfType::u0(true)))], Ty::Mask), ("const_f16x2", vec![("lo", h(0.5)), ("hi", h(2.))], Ty::F16x2)] {
            let mut fs = vec![("at", g.at())];
            fs.extend(fields);
            g.out.push((name, fs));
            g.made(ty);
        }
        g.ops(24);
        if g.rng.below(2) == 0 {
            g.a_loop();
            g.ops(12);
        }
        if let Ok(r) = from_vsf(&doc(&g.out)) {
            taken += 1;
            match r.try_compile() {
                Ok(_) => compiled += 1,
                Err(Refused::Registers { .. }) => refused[0] += 1,
                Err(Refused::TailReadsPhi { .. }) => refused[1] += 1,
                Err(Refused::Branch { .. }) => refused[2] += 1,
                Err(Refused::Empty) => refused[3] += 1,
            }
        }
    }
    println!("random forms: A#{} made, A#{taken} taken by the validator, A#{compiled} compiled; refused by the back end for registers A#{}, a tail reading a changed phi A#{}, a branch past its reach A#{}, nothing to run A#{}", 1 << 12, refused[0], refused[1], refused[2], refused[3]);
    assert!(compiled > 1 << 6, "the generator makes too few forms the validator takes to test the back end");
}
