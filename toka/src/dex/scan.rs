//! The library surface a DEX needs (docs/APK.md "The measure"): every method and field it references that it does not define, grouped by the library class that must provide it, with the classes it defines and the totals.
//! Members are resolved as the compiler resolves them (classes.rs), so the scan's list is the compiled image's unresolved imports, name for name.

use super::classes::{FieldTarget, Kind, MethodTarget, Model};
use super::insn::{self, Op};
use super::{ACC_PRIVATE, ACC_STATIC, Dex, dotted};

/// A library member the DEX references, by its import name's member part (`drawLine(FFFFLandroid/graphics/Paint;)V`, `ROUND:Landroid/graphics/Paint$Cap;`).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Member {
    pub name: String,
    /// The app class it is referenced thru when that is not the library class itself (an inherited member: `PadView.invalidate` is View's).
    pub via: Option<String>,
}

#[derive(Clone, Debug)]
pub struct LibraryClass {
    /// Dotted: `android.graphics.Canvas`.
    pub name: String,
    pub methods: Vec<Member>,
    pub fields: Vec<Member>,
}

#[derive(Clone, Debug)]
pub struct Surface {
    /// The classes the DEX defines (descriptor, superclass descriptor).
    pub defined: Vec<(String, String)>,
    /// Every library class the DEX names, sorted by name; those with no member referenced are types only (a parameter's, a field's, a cast's).
    pub library: Vec<LibraryClass>,
    /// The array types it names (the runtime's own, no library class).
    pub arrays: Vec<String>,
    /// Virtual methods new to an app class's chain whose superclass is a library class: those the library calls are its overrides (onCreate, onDraw); which ones is the library's API to say.
    pub overrides: Vec<(String, String)>,
    /// References the compiler would refuse (a native method, a primitive's member), each with its reason.
    pub notes: Vec<String>,
}

impl Surface {
    /// Every member as an import name (`android.graphics.Canvas.drawLine(...)V`), sorted: the compiled image's unresolved list.
    pub fn imports(&self) -> Vec<String> {
        let mut v: Vec<String> = self.library.iter().flat_map(|c| c.methods.iter().chain(&c.fields).map(move |m| format!("{}.{}", c.name, m.name))).collect();
        v.sort();
        v
    }
}

/// Scan a DEX for its library surface.
pub fn scan(dex: &Dex) -> Result<Surface, String> {
    let model = Model::new(dex)?;
    let mut library: Vec<LibraryClass> = vec![];
    let mut arrays = vec![];
    let mut notes = vec![];
    let used = used_types(dex, &mut notes);
    for (t, &u) in used.iter().enumerate() {
        let c = &model.classes[model.class_of_type(t as u32) as usize];
        match c.kind {
            Kind::Library | Kind::Runtime if u => library.push(LibraryClass { name: dotted(&c.desc), methods: vec![], fields: vec![] }),
            Kind::Array(_) if u => arrays.push(c.desc.clone()),
            _ => {}
        }
    }
    let mut add = |class: u32, member: Member, method: bool| {
        let name = dotted(&model.classes[class as usize].desc);
        // Linear: a library class list of a few dozen, each member placed once.
        let c = match library.iter().position(|c| c.name == name) {
            Some(k) => &mut library[k],
            None => {
                library.push(LibraryClass { name, methods: vec![], fields: vec![] });
                library.last_mut().unwrap()
            }
        };
        let list = if method { &mut c.methods } else { &mut c.fields };
        if !list.contains(&member) {
            list.push(member);
        }
    };
    let via = |referenced: u32, owner: u32| {
        let r = model.class_of_type(referenced);
        (r != owner).then(|| dotted(&model.classes[r as usize].desc))
    };
    for (k, id) in dex.methods.iter().enumerate() {
        match model.resolve_method(k as u32) {
            Ok(MethodTarget::Library { class, import }) => {
                let member = import[dotted(&model.classes[class as usize].desc).len() + 1..].to_string();
                add(class, Member { name: member, via: via(id.class, class) }, true);
            }
            Ok(MethodTarget::App { .. }) => {}
            Err(e) => notes.push(e),
        }
    }
    for (k, id) in dex.fields.iter().enumerate() {
        // A field the DEX defines resolves in one of the two lists; only one that neither finds is the library's.
        let (s, i) = match (model.resolve_field(k as u32, true), model.resolve_field(k as u32, false)) {
            (Ok(s), Ok(i)) => (s, i),
            (Err(e), _) | (_, Err(e)) => {
                notes.push(e);
                continue;
            }
        };
        if let (FieldTarget::Library { class, import }, FieldTarget::Library { .. }) = (s, i) {
            let member = import[dotted(&model.classes[class as usize].desc).len() + 1..].to_string();
            add(class, Member { name: member, via: via(id.class, class) }, false);
        }
    }
    for c in &mut library {
        c.methods.sort();
        c.fields.sort();
    }
    library.sort_by(|a, b| a.name.cmp(&b.name));
    arrays.sort();

    let mut defined = vec![];
    let mut overrides = vec![];
    for def in &dex.classes {
        let sup = def.superclass.map_or(String::new(), |s| dex.type_desc(s).to_string());
        defined.push((dex.type_desc(def.class).to_string(), sup));
        let Some(s) = def.superclass else { continue };
        let sup_id = model.class_of_type(s);
        if matches!(model.classes[sup_id as usize].kind, Kind::Defined(_)) {
            continue;
        }
        for m in &def.virtual_methods {
            if m.access & (ACC_PRIVATE | ACC_STATIC) == 0 {
                overrides.push((dotted(&model.classes[sup_id as usize].desc), dex.method_desc(m.method)));
            }
        }
    }
    Ok(Surface { defined, library, arrays, overrides, notes })
}

/// The types the code and its signatures use: every method's class and proto, every field's class and type, every class's superclass and interfaces, every type an instruction or a catch names.
/// A type named only by an annotation (`dalvik.annotation.Signature`, d8's record of a generic type) is not the library's to provide, and is left out.
fn used_types(dex: &Dex, notes: &mut Vec<String>) -> Vec<bool> {
    let mut used = vec![false; dex.types.len()];
    let mut mark = |t: u32| used[t as usize] = true;
    for m in &dex.methods {
        mark(m.class);
        let p = &dex.protos[m.proto as usize];
        mark(p.ret);
        p.params.iter().for_each(|&t| mark(t));
    }
    for f in &dex.fields {
        mark(f.class);
        mark(f.ty);
    }
    for def in &dex.classes {
        mark(def.class);
        def.superclass.into_iter().chain(def.interfaces.iter().copied()).for_each(&mut mark);
        for em in dex.methods_of(def) {
            let Some(code) = &em.code else { continue };
            code.handlers.iter().flat_map(|h| h.catches.iter().map(|&(t, _)| t)).for_each(&mut mark);
            match insn::decode(&code.insns) {
                Ok(insns) => {
                    for i in insns {
                        match i.op {
                            Op::ConstClass { ty, .. } | Op::CheckCast { ty, .. } | Op::InstanceOf { ty, .. } | Op::NewInstance { ty, .. } | Op::NewArray { ty, .. } | Op::FilledNewArray { ty, .. } if (ty as usize) < dex.types.len() => mark(ty),
                            _ => {}
                        }
                    }
                }
                Err(e) => notes.push(format!("{}: {}", dex.method_desc(em.method), e.why)),
            }
        }
    }
    used
}

/// The scan as the `dex-scan` tool prints it.
pub fn report(dex: &Dex, s: &Surface) -> String {
    use core::fmt::Write;
    let mut o = String::new();
    let methods: usize = s.library.iter().map(|c| c.methods.len()).sum();
    let fields: usize = s.library.iter().map(|c| c.fields.len()).sum();
    let _ = writeln!(o, "DEX {:03}, checksum and SHA-1 verified: {} strings, {} types, {} methods referenced, {} fields referenced", dex.version, dex.strings.len(), dex.types.len(), dex.methods.len(), dex.fields.len());
    let _ = writeln!(o, "\nDefined ({}):", s.defined.len());
    for (c, sup) in &s.defined {
        let _ = writeln!(o, "  {} extends {}", dotted(c), dotted(sup));
    }
    let _ = writeln!(o, "\nThe library surface ({} classes, {} methods, {} fields):", s.library.len(), methods, fields);
    for c in &s.library {
        let _ = writeln!(o, "  {}", c.name);
        if c.methods.is_empty() && c.fields.is_empty() {
            let _ = writeln!(o, "    (a type only: no member referenced)");
        }
        for m in &c.methods {
            let via = m.via.as_ref().map_or(String::new(), |v| format!("  (thru {v})"));
            let _ = writeln!(o, "    {}{via}", m.name);
        }
        for f in &c.fields {
            let via = f.via.as_ref().map_or(String::new(), |v| format!("  (thru {v})"));
            let _ = writeln!(o, "    field {}{via}", f.name);
        }
    }
    if !s.arrays.is_empty() {
        let _ = writeln!(o, "\nArrays (the runtime's own): {}", s.arrays.join(", "));
    }
    if !s.overrides.is_empty() {
        let _ = writeln!(o, "\nVirtual methods new under a library class (the library calls those that are its overrides):");
        for (lib, m) in &s.overrides {
            let _ = writeln!(o, "  {}  under {lib}", dotted_method(m));
        }
    }
    for n in &s.notes {
        let _ = writeln!(o, "\nNot compiled in this stage: {n}");
    }
    let _ = writeln!(o, "\nTotals: {} classes defined, {} library classes, {} library methods, {} library fields, {} array types", s.defined.len(), s.library.len(), methods, fields, s.arrays.len());
    o
}

/// `Lorg/ferros/pad/PadView;.onDraw(...)V` as `org.ferros.pad.PadView.onDraw(...)V`.
fn dotted_method(m: &str) -> String {
    match m.split_once(";.") {
        Some((c, rest)) => format!("{}.{rest}", dotted(&format!("{c};"))),
        None => m.to_string(),
    }
}
