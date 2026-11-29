//! The library surface a DEX needs (docs/APK.md "The measure"): every method and field it references that it does not define, grouped by the library class that must provide it, with the classes it defines and the totals.
//! Members are resolved as the compiler resolves them (classes.rs), so the scan's list is the compiled image's unresolved imports, name for name.

use super::classes::{FieldTarget, Kind, MethodTarget, Model};
use super::insn::{self, Op};
use super::axml::Launch;
use super::{ACC_ABSTRACT, ACC_INTERFACE, ACC_NATIVE, ACC_PRIVATE, ACC_STATIC, Dex, Table, dotted};

/// java.lang.Object's methods a class may override.
const OBJECT_METHODS: [&str; 5] = ["equals(Ljava/lang/Object;)Z", "hashCode()I", "toString()Ljava/lang/String;", "finalize()V", "clone()Ljava/lang/Object;"];

/// An annotation type's access flag (AOSP's access_flags table).
const ACC_ANNOTATION: u32 = 0x2000;

/// The platform's packages the summary counts by, the most particular first (a class falls in the first whose prefix it has); a library class in none of them is "other".
/// Kotlin's runtime and AndroidX ship inside the app's own DEX, so they are the app's classes, never in this table.
pub const PACKAGES: [&str; 11] = ["android.view.", "android.widget.", "android.", "java.lang.reflect.", "java.lang.", "java.util.concurrent.", "java.util.", "java.io.", "javax.", "org.", "dalvik."];

/// A list's distinct member names (the listing keeps one line per app class a member is reached thru; the platform provides it once).
fn distinct(list: &[Member]) -> usize {
    // The list is sorted by name, so equal names are neighbours.
    list.iter().enumerate().filter(|&(k, m)| k == 0 || list[k - 1].name != m.name).count()
}

/// The library surface by package: per `PACKAGES` entry and then "other", the classes, and the distinct methods and fields referenced.
pub fn by_package(s: &Surface) -> Vec<(&'static str, usize, usize, usize)> {
    let mut rows: Vec<(&'static str, usize, usize, usize)> = PACKAGES.iter().map(|p| (*p, 0, 0, 0)).chain([("other", 0, 0, 0)]).collect();
    for c in &s.library {
        let k = PACKAGES.iter().position(|p| c.name.starts_with(p)).unwrap_or(PACKAGES.len());
        rows[k].1 += 1;
        rows[k].2 += distinct(&c.methods);
        rows[k].3 += distinct(&c.fields);
    }
    rows
}

/// The app's own code in numbers: its classes, interfaces, annotation types, abstract classes, methods (and how many have code), native methods, and its static fields whose initial values wait for the compiler's later stage.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Own {
    pub classes: usize,
    pub interfaces: usize,
    pub annotations: usize,
    pub abstract_classes: usize,
    pub methods: usize,
    pub with_code: usize,
    pub native: usize,
    pub code_units: usize,
}

pub fn own(dex: &Dex) -> Own {
    let mut o = Own { classes: dex.classes.len(), ..Own::default() };
    for c in &dex.classes {
        if c.access & ACC_ANNOTATION != 0 {
            o.annotations += 1;
        }
        if c.access & ACC_INTERFACE != 0 {
            o.interfaces += 1;
        } else if c.access & ACC_ABSTRACT != 0 {
            o.abstract_classes += 1;
        }
        for m in dex.methods_of(c) {
            o.methods += 1;
            if m.access & ACC_NATIVE != 0 {
                o.native += 1;
            }
            if let Some(code) = &m.code {
                o.with_code += 1;
                o.code_units += code.insns.len();
            }
        }
    }
    o
}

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
    /// Members called on array types (an array's `clone()`, Object's methods thru an array): the runtime's own, not a platform class's; their count.
    pub array_members: usize,
    /// Static fields whose initial values are strings or class objects (classes.rs `deferred`): read by the scan, refused by the compiler until its later stage.
    pub deferred: Vec<String>,
}

impl Surface {
    /// Every member as an import name (`android.graphics.Canvas.drawLine(...)V`), sorted: the compiled image's unresolved list.
    pub fn imports(&self) -> Vec<String> {
        let mut v: Vec<String> = self.library.iter().flat_map(|c| c.methods.iter().chain(&c.fields).map(move |m| format!("{}.{}", c.name, m.name))).collect();
        v.sort();
        // A member referenced thru several app classes is listed once per class it is reached thru, and imported once.
        v.dedup();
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
    let mut array_members = 0;
    let mut add = |class: u32, member: Member, method: bool| {
        // A member of an array type is the runtime's (an array's clone, Object's methods), never a platform class's.
        if matches!(model.classes[class as usize].kind, Kind::Array(_)) {
            array_members += 1;
            return;
        }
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
        // Under java.lang.Object only Object's own overridable methods are overrides: every other virtual method of a class that extends Object directly is the app's own.
        let object = model.classes[sup_id as usize].desc == "Ljava/lang/Object;";
        for m in &def.virtual_methods {
            let mine = object && !OBJECT_METHODS.contains(&format!("{}{}", dex.method_name(m.method), dex.proto_desc(dex.methods[m.method as usize].proto)).as_str());
            if m.access & (ACC_PRIVATE | ACC_STATIC) == 0 && !mine {
                overrides.push((dotted(&model.classes[sup_id as usize].desc), dex.method_desc(m.method)));
            }
        }
    }
    Ok(Surface { defined, library, arrays, overrides, notes, array_members, deferred: model.deferred.clone() })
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
                            Op::ConstClass { ty, .. } | Op::CheckCast { ty, .. } | Op::InstanceOf { ty, .. } | Op::NewInstance { ty, .. } | Op::NewArray { ty, .. } | Op::FilledNewArray { ty, .. } => {
                                // The instruction's index names its own file's table (merge.rs); one past it is the compiler's to refuse.
                                if let Some(t) = dex.insn_index(code, Table::Type, ty).filter(|&t| (t as usize) < dex.types.len()) {
                                    mark(t);
                                }
                            }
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

/// The scan as the `dex-scan` tool prints it: the program's tables, its classes, the surface class by class, then the summary (`summary`), with the manifest's launch path where an APK gave one.
pub fn report(dex: &Dex, s: &Surface, launch: Option<&Launch>) -> String {
    let mut o = listing(dex, s);
    o.push_str(&summary(dex, s, launch));
    o
}

/// The summary after the listing: the surface by package, its totals, the app's own code in numbers, and the launch path.
pub fn summary(dex: &Dex, s: &Surface, launch: Option<&Launch>) -> String {
    use core::fmt::Write;
    let mut o = String::new();
    let files = dex.pools.len().max(1);
    let _ = writeln!(o, "\nThe surface by package (classes, methods, fields referenced):");
    let rows = by_package(s);
    for (p, c, m, f) in &rows {
        let name = if *p == "other" { "other".to_string() } else { format!("{p}*") };
        let _ = writeln!(o, "  {name:<24} {c:>6} {m:>7} {f:>6}");
    }
    let (c, m, f) = rows.iter().fold((0, 0, 0), |a, r| (a.0 + r.1, a.1 + r.2, a.2 + r.3));
    let _ = writeln!(o, "  {:<24} {c:>6} {m:>7} {f:>6}", "the whole surface");
    // What "other" holds, by its first two names (java.nio, java.text, androidx.window ...), the most classes first.
    let mut other: Vec<(String, usize, usize, usize)> = vec![];
    for cl in s.library.iter().filter(|cl| !PACKAGES.iter().any(|p| cl.name.starts_with(p))) {
        let head: String = cl.name.split('.').take(2).collect::<Vec<_>>().join(".");
        match other.iter_mut().find(|r| r.0 == head) {
            Some(r) => {
                r.1 += 1;
                r.2 += distinct(&cl.methods);
                r.3 += distinct(&cl.fields);
            }
            None => other.push((head, 1, distinct(&cl.methods), distinct(&cl.fields))),
        }
    }
    other.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    if !other.is_empty() {
        let _ = writeln!(o, "\n\"other\" by its first two names (classes, methods, fields):");
        for (h, c, m, f) in &other {
            let _ = writeln!(o, "  {:<24} {c:>6} {m:>7} {f:>6}", format!("{h}.*"));
        }
    }
    let w = own(dex);
    let _ = writeln!(o, "\nThe app's own code ({files} DEX file(s), one program): {} classes ({} interfaces, {} of them annotation types; {} abstract classes), {} methods ({} with code, A#{} code units; {} native), {} array types named", w.classes, w.interfaces, w.annotations, w.abstract_classes, w.methods, w.with_code, w.code_units, w.native, s.arrays.len());
    let _ = writeln!(o, "Members called on array types (the runtime's own: an array's clone): {}", s.array_members);
    let _ = writeln!(o, "Static fields with a string or a class object for their initial value (read here, refused by the compiler until its later stage): {}", s.deferred.len());
    let _ = writeln!(o, "Overrides of library methods (virtual methods new under a library class): {}", s.overrides.len());
    let _ = writeln!(o, "References the compiler would refuse: {}", s.notes.len());
    match launch {
        Some(l) => {
            let _ = writeln!(o, "\nThe launch path (AndroidManifest.xml): package {}", l.package);
            let _ = writeln!(o, "  application: {}", l.application.as_deref().unwrap_or("(none: android.app.Application itself)"));
            if l.launchers.is_empty() {
                let _ = writeln!(o, "  launcher: none (no activity has MAIN and LAUNCHER)");
            }
            for (a, target) in &l.launchers {
                match target {
                    Some(t) => {
                        let _ = writeln!(o, "  launcher: {a}, an alias of {t}");
                    }
                    None => {
                        let _ = writeln!(o, "  launcher: {a}");
                    }
                }
            }
        }
        None => {
            let _ = writeln!(o, "\nThe launch path: no manifest (a DEX alone)");
        }
    }
    o
}

/// The listing part of the report: the program's tables, the classes it defines, the surface class by class, the arrays, the overrides, the notes and the totals.
fn listing(dex: &Dex, s: &Surface) -> String {
    use core::fmt::Write;
    let mut o = String::new();
    let methods: usize = s.library.iter().map(|c| distinct(&c.methods)).sum();
    let fields: usize = s.library.iter().map(|c| distinct(&c.fields)).sum();
    if dex.pools.is_empty() {
        let _ = writeln!(o, "DEX {:03}, checksum and SHA-1 verified: {} strings, {} types, {} methods referenced, {} fields referenced", dex.version, dex.strings.len(), dex.types.len(), dex.methods.len(), dex.fields.len());
    } else {
        let _ = writeln!(o, "{} DEX files (up to {:03}), each one's checksum and SHA-1 verified, merged into one program: {} strings, {} types, {} methods referenced, {} fields referenced", dex.pools.len(), dex.version, dex.strings.len(), dex.types.len(), dex.methods.len(), dex.fields.len());
    }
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
    for d in &s.deferred {
        let _ = writeln!(o, "\nRead, not compiled in this stage: {d}");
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
