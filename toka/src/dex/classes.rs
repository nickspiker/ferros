//! The class model (docs/APK.md "The runtime model"): every class the DEX names given an id, each defined class its object layout and vtable, and every method and field reference resolved to the app's own code or to a library member by name.
//!
//! Class ids are the image's own: 0 is no class, the runtime's well-known classes come next (Object, the throwables the runtime itself raises, String, Class), then every other reference type the DEX names, in type_ids order.
//! A platform class's superclass and interfaces come from the platform's shape (platform.txt, docs/APK.md "The platform's shape"): its nearest ancestor the DEX names is its superclass here, and every interface the DEX names among those above it is its own, so a type test the DEX can write finds the answer Java gives.
//! Methods are compared by selector, a name and a proto descriptor as one id (`Model::method_sel`), never by building their text again.

use super::{ACC_ABSTRACT, ACC_INTERFACE, ACC_NATIVE, ACC_STATIC, Dex, Value, abi, dotted};

/// The class-id word every object starts with.
pub const HEADER: u32 = 8;
/// Every instance and static field takes one 8-byte slot in this stage (ints, floats and references alike), holding the register's 64 bits as they stand.
pub const FIELD: u32 = 8;
/// A library class's instance fields, opaque to the app: a fixed area right after the header whose size the library will declare; 8 words for every library class for now (provisional: the library's own layout replaces it).
pub const LIBRARY_AREA: u32 = (1 << 3) * FIELD;
/// An array: the class-id word, the length word, then the elements at their natural size.
pub const ARRAY_HEADER: u32 = 16;
/// A string: the class-id word, the length word, then its UTF-16 code units.
pub const STRING_HEADER: u32 = 16;
/// The class table's entry per class id (dex/abi.rs `CLASS_*` names each field).
pub const CLASS_ENTRY: u32 = abi::CLASS_ENTRY as u32;

/// The runtime's well-known classes, at fixed ids, each with its superclass's id where the platform's shape names none the DEX does: what the runtime itself allocates (the exceptions it raises, strings, class objects), and the throwable chain a catch of them walks.
pub const WELL_KNOWN: [(&str, u32); 16] = [
    ("", 0),
    ("Ljava/lang/Object;", 0),
    ("Ljava/lang/Throwable;", 1),
    ("Ljava/lang/Exception;", 2),
    ("Ljava/lang/RuntimeException;", 3),
    ("Ljava/lang/NullPointerException;", 4),
    ("Ljava/lang/IndexOutOfBoundsException;", 4),
    ("Ljava/lang/ArrayIndexOutOfBoundsException;", 6),
    ("Ljava/lang/NegativeArraySizeException;", 4),
    ("Ljava/lang/ClassCastException;", 4),
    ("Ljava/lang/ArithmeticException;", 4),
    ("Ljava/lang/String;", 1),
    ("Ljava/lang/Class;", 1),
    // An interface call on an object whose class does not implement the interface (a LinkageError and an Error, when the DEX names those).
    ("Ljava/lang/IncompatibleClassChangeError;", 2),
    // What the library throws for an argument out of range (a bitmap's size, a pixel past its edge).
    ("Ljava/lang/IllegalArgumentException;", 4),
    // A native method reached: its code is a .so's, which ferros does not run yet (docs/APK.md "Keep").
    ("Ljava/lang/UnsatisfiedLinkError;", 2),
];
pub const OBJECT: u32 = 1;
pub const THROWABLE: u32 = 2;
pub const NULL_POINTER: u32 = 5;
pub const ARRAY_INDEX: u32 = 7;
pub const NEGATIVE_SIZE: u32 = 8;
pub const CLASS_CAST: u32 = 9;
pub const ARITHMETIC: u32 = 10;
pub const STRING: u32 = 11;
pub const CLASS: u32 = 12;
pub const INCOMPATIBLE_CLASS_CHANGE: u32 = 13;
pub const ILLEGAL_ARGUMENT: u32 = 14;
pub const UNSATISFIED_LINK: u32 = 15;

/// java.lang.Object's public and protected methods, by selector: what an interface's slot may find in Object itself.
pub const OBJECT_METHODS: [&str; 11] = ["clone()Ljava/lang/Object;", "equals(Ljava/lang/Object;)Z", "finalize()V", "getClass()Ljava/lang/Class;", "hashCode()I", "notify()V", "notifyAll()V", "toString()Ljava/lang/String;", "wait()V", "wait(J)V", "wait(JI)V"];

/// The platform's shape (toka/src/bin/platform-gen.rs from the SDK's android.jar): per line `c` or `i`, a class's descriptor, its superclass's (`-` for none), its interfaces', an interface's abstract methods' selectors; sorted by descriptor.
const PLATFORM: &str = include_str!("platform.txt");

/// A platform class's shape.
#[derive(Clone, Copy, Debug)]
pub struct Shape<'a> {
    pub interface: bool,
    pub superclass: Option<&'a str>,
    line: &'a str,
}

impl<'a> Shape<'a> {
    /// Its interfaces' descriptors.
    pub fn interfaces(&self) -> impl Iterator<Item = &'a str> {
        self.line.split(' ').skip(3).filter(|x| !x.contains('('))
    }
    /// An interface's abstract methods, as selectors (`onClick(Landroid/view/View;)V`): what a class implementing it gives the platform to call.
    pub fn methods(&self) -> impl Iterator<Item = &'a str> {
        self.line.split(' ').skip(3).filter(|x| x.contains('('))
    }
}

/// The platform's shapes, parsed once per model: each line's descriptor and the line.
pub struct Platform {
    lines: Vec<(&'static str, &'static str)>,
}

impl Platform {
    pub fn new() -> Platform {
        let lines = PLATFORM.lines().filter_map(|l| Some((l.split(' ').nth(1)?, l))).collect();
        Platform { lines }
    }
    /// A platform class's shape by its descriptor, or None for a class the platform's public API has not.
    pub fn shape(&self, desc: &str) -> Option<Shape<'static>> {
        let k = self.lines.binary_search_by(|(d, _)| (*d).cmp(desc)).ok()?;
        let line = self.lines[k].1;
        let sup = line.split(' ').nth(2).filter(|s| *s != "-");
        Some(Shape { interface: line.starts_with('i'), superclass: sup, line })
    }
}

impl Default for Platform {
    fn default() -> Self {
        Platform::new()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Id 0.
    None,
    /// A well-known class (the runtime's layout and chain).
    Runtime,
    /// A class the DEX references and does not define: the library's.
    Library,
    /// Defined by the DEX: its class_defs index.
    Defined(usize),
    /// An array type: its element size in bytes.
    Array(u32),
}

#[derive(Clone, Debug)]
pub struct Class {
    pub desc: String,
    pub kind: Kind,
    /// The superclass's id; 0 for none. A library class's is its nearest platform ancestor the DEX names (Object where the platform's shape has it not).
    pub superclass: u32,
    /// An instance's size in bytes (an array's or a string's is per instance: 0 here).
    pub size: u32,
    /// Its own instance fields (field_ids index) and their offsets, in class_data's order.
    pub fields: Vec<(u32, u32)>,
    /// Its static fields (field_ids index) and their slots in the statics area.
    pub statics: Vec<(u32, u32)>,
    /// Its vtable: per slot the method (method_ids index) that runs for this class, inherited slots first.
    pub vtable: Vec<u32>,
    pub interface: bool,
}

/// Where a method reference lands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MethodTarget {
    /// The app's own: the defining method (method_ids index), whether it is static, and its vtable slot if it is virtual.
    App { method: u32, is_static: bool, slot: Option<u32> },
    /// A library member, by its import name: `android.graphics.Canvas.drawLine(FFFFLandroid/graphics/Paint;)V`.
    Library { class: u32, import: String },
}

/// Where a field reference lands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FieldTarget {
    /// An app instance field at this offset in the object.
    Instance(u32),
    /// An app static field's slot in the statics area, and the class that defines it (whose initializer runs before the field is used).
    Static(u32, u32),
    /// A library field, by its import name: `android.graphics.Paint$Cap.ROUND:Landroid/graphics/Paint$Cap;`.
    Library { class: u32, import: String },
}

pub struct Model<'d> {
    pub dex: &'d Dex,
    pub platform: Platform,
    pub classes: Vec<Class>,
    /// Each type_ids entry's class id (0 for a primitive or void).
    pub type_class: Vec<u32>,
    /// Every static field's initial 8 bytes, by slot.
    pub statics: Vec<u64>,
    /// Per class id, whether it is an interface: an app interface, a platform interface, or a library type the DEX uses as one (an `invoke-interface` names a method of it, an app class implements it).
    pub iface: Vec<bool>,
    /// Per interface id, its selectors: each method called thru it or declared by it (its name and proto, and a proto index of the DEX for its signature), whose position is its slot in every class's table for the interface.
    pub selectors: Vec<Vec<(String, u32)>>,
    /// `selectors` as selector ids, in the same order.
    pub iface_sels: Vec<Vec<u32>>,
    /// Per class id (not an interface), every interface it implements, its superclasses' and the interfaces above them included, in id order.
    pub implements: Vec<Vec<u32>>,
    /// The static fields whose initial values are a string or a class object, said for the scan: the image's entry sets each (`static_inits`), as Java's preparation does before any code can read it.
    pub deferred: Vec<String>,
    /// Those statics' slots and values, which the entry stores before anything runs.
    pub static_inits: Vec<(u32, Value)>,
    /// Each method reference's selector id: its name and proto descriptor as one id, shared by every reference of the same name and proto.
    pub method_sel: Vec<u32>,
    /// Each selector's text, `name(params)ret`, sorted: a selector id is its place here.
    pub sel_text: Vec<String>,
    /// Per method reference: whether the DEX defines it with code, and whether it defines it native.
    pub has_code: Vec<bool>,
    pub native: Vec<bool>,
    /// Per class id, its `<clinit>` with code (a method index), if it has one.
    pub clinit: Vec<Option<u32>>,
    /// Per class id, whether it needs initialising before first use (docs/APK.md "Class initialisation"): an app class with a `<clinit>`, or one whose superclass needs it.
    pub needs_init: Vec<bool>,
    /// The library dispatch's selectors (docs/APK.md "Library dispatch"), by dispatch index: abi.rs `CALLBACKS` first (u32::MAX where no method of the DEX has that selector), then every selector a virtual call of a library member uses and an app method also has, sorted.
    pub dispatch: Vec<u32>,
    /// Class ids by descriptor, for `id_of`.
    by_desc: Vec<u32>,
    /// The primitive types' class ids, by descriptor (abi.rs `PRIMITIVES`).
    pub primitive_ids: Vec<(String, u32)>,
}

/// Where an interface table's slot lands: an app method, a library member (thru a thunk from toka's convention to the library's), or nothing (the unresolved stub, Java's AbstractMethodError).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Slot {
    App(u32),
    Library { import: String, proto: u32 },
    None,
}

/// An array element's size from its array descriptor (`[F` is 4): the parser checked every descriptor's form, so an array's has a second byte.
pub fn element_size(desc: &str) -> u32 {
    match desc.as_bytes()[1] {
        b'Z' | b'B' => 1,
        b'C' | b'S' => 2,
        b'I' | b'F' => 4,
        _ => 8,
    }
}

impl<'d> Model<'d> {
    pub fn new(dex: &'d Dex) -> Result<Model<'d>, String> {
        let platform = Platform::new();
        let mut classes: Vec<Class> = WELL_KNOWN
            .iter()
            .enumerate()
            .map(|(k, (desc, sup))| Class {
                desc: desc.to_string(),
                kind: if k == 0 { Kind::None } else { Kind::Runtime },
                superclass: *sup,
                size: match k as u32 {
                    0 | STRING => 0,
                    OBJECT => HEADER,
                    CLASS => HEADER + FIELD,
                    _ => HEADER + LIBRARY_AREA,
                },
                fields: vec![],
                statics: vec![],
                vtable: vec![],
                interface: false,
            })
            .collect();
        let mut type_class = vec![0u32; dex.types.len()];
        // Each type's first type of the same descriptor (a well-formed DEX names each once; a malformed one may twice, and both get one class): by a sort of the descriptors, so a program of tens of thousands of types is not a quadratic search.
        let mut by_type: Vec<u32> = (0..dex.types.len() as u32).collect();
        by_type.sort_by(|&a, &b| dex.type_desc(a).cmp(dex.type_desc(b)).then(a.cmp(&b)));
        let mut first = vec![0u32; dex.types.len()];
        for (k, &t) in by_type.iter().enumerate() {
            first[t as usize] = if k > 0 && dex.type_desc(by_type[k - 1]) == dex.type_desc(t) { first[by_type[k - 1] as usize] } else { t };
        }
        for t in 0..dex.types.len() {
            let desc = dex.type_desc(t as u32);
            let reference = desc.starts_with('L') || desc.starts_with('[');
            if !reference {
                continue;
            }
            if first[t] as usize != t {
                type_class[t] = type_class[first[t] as usize];
                continue;
            }
            // Linear over the runtime's few well-known classes only.
            type_class[t] = match WELL_KNOWN.iter().position(|(d, _)| *d == desc) {
                Some(id) => id as u32,
                None => {
                    let kind = if desc.starts_with('[') { Kind::Array(element_size(desc)) } else { Kind::Library };
                    let size = if desc.starts_with('[') { 0 } else { HEADER + LIBRARY_AREA };
                    let superclass = if desc.starts_with('[') { OBJECT } else { 0 };
                    classes.push(Class { desc: desc.to_string(), kind, superclass, size, fields: vec![], statics: vec![], vtable: vec![], interface: false });
                    (classes.len() - 1) as u32
                }
            };
        }
        // The primitive types' classes (abi.rs `PRIMITIVES`): no superclass, no instances, a class object and a name each.
        for (desc, _) in abi::PRIMITIVES {
            classes.push(Class { desc: desc.to_string(), kind: Kind::Library, superclass: 0, size: 0, fields: vec![], statics: vec![], vtable: vec![], interface: false });
        }
        // The library's own classes (abi.rs `OWN_CLASSES`), each a class of the library's under Object.
        for (desc, _) in abi::OWN_CLASSES {
            classes.push(Class { desc: desc.to_string(), kind: Kind::Library, superclass: OBJECT, size: HEADER + LIBRARY_AREA, fields: vec![], statics: vec![], vtable: vec![], interface: false });
        }
        // The library classes the library makes objects of (abi.rs `LIBRARY_CLASSES`: a canvas, an event, the decor's FrameLayout, an executor's task) get a class where the DEX names them not, so each object the library makes carries its class (2026-11-29, the Pro: the pad names no FrameLayout, its decor was made an Object, never laid out, and every touch landed on it).
        for desc in abi::LIBRARY_CLASSES {
            if !classes.iter().any(|c| c.desc == desc) {
                classes.push(Class { desc: desc.to_string(), kind: Kind::Library, superclass: 0, size: HEADER + LIBRARY_AREA, fields: vec![], statics: vec![], vtable: vec![], interface: false });
            }
        }
        // An array of references' element type, which a covariant type test walks, gets a class of its own where the DEX names it not.
        let mut k = 0;
        while k < classes.len() {
            if let Kind::Array(_) = classes[k].kind {
                let elem = classes[k].desc[1..].to_string();
                if (elem.starts_with('L') || elem.starts_with('[')) && !classes.iter().any(|c| c.desc == elem) && WELL_KNOWN.iter().all(|(d, _)| *d != elem) {
                    let kind = if elem.starts_with('[') { Kind::Array(element_size(&elem)) } else { Kind::Library };
                    let (size, superclass) = if elem.starts_with('[') { (0, OBJECT) } else { (HEADER + LIBRARY_AREA, 0) };
                    classes.push(Class { desc: elem, kind, superclass, size, fields: vec![], statics: vec![], vtable: vec![], interface: false });
                }
            }
            k += 1;
        }
        for (k, def) in dex.classes.iter().enumerate() {
            let id = type_class[def.class as usize];
            if id == 0 {
                return Err(format!("class_def {k} defines {}, not a class type", dex.type_desc(def.class)));
            }
            match classes[id as usize].kind {
                Kind::Library => {}
                Kind::Runtime => return Err(format!("the DEX defines {}, a class the runtime provides (the library's own classes come in a later stage)", classes[id as usize].desc)),
                _ => return Err(format!("{} is defined twice, or is not a class", classes[id as usize].desc)),
            }
            classes[id as usize].kind = Kind::Defined(k);
            classes[id as usize].interface = def.access & ACC_INTERFACE != 0;
            classes[id as usize].superclass = match def.superclass {
                Some(s) => type_class[s as usize],
                None => return Err(format!("{} has no superclass (only java.lang.Object may, and it is the runtime's)", classes[id as usize].desc)),
            };
        }
        let mut by_desc: Vec<u32> = (0..classes.len() as u32).collect();
        // The primitive classes' ids by descriptor, for a class literal or a static value naming one (a type index of a primitive keeps class id 0 elsewhere: it is no reference type).
        let primitive_ids: Vec<(String, u32)> = classes.iter().enumerate().filter(|(_, c)| c.desc.len() == 1).map(|(k, c)| (c.desc.clone(), k as u32)).collect();
        by_desc.sort_by(|&a, &b| classes[a as usize].desc.cmp(&classes[b as usize].desc));

        // Selectors: every method reference's name and proto as one id, by a sort of their texts.
        let keys: Vec<String> = dex.methods.iter().map(|m| format!("{}{}", dex.string(m.name), dex.proto_desc(m.proto))).collect();
        let mut sel_text: Vec<String> = keys.clone();
        sel_text.sort_unstable();
        sel_text.dedup();
        let method_sel: Vec<u32> = keys.iter().map(|k| sel_text.binary_search(k).expect("every key is in the sorted list") as u32).collect();
        let mut has_code = vec![false; dex.methods.len()];
        let mut native = vec![false; dex.methods.len()];
        for def in &dex.classes {
            for em in dex.methods_of(def) {
                has_code[em.method as usize] |= em.code.is_some();
                native[em.method as usize] |= em.access & ACC_NATIVE != 0;
            }
        }

        let n = classes.len();
        let mut model = Model {
            dex,
            platform,
            classes,
            type_class,
            statics: vec![],
            iface: vec![],
            selectors: vec![],
            iface_sels: vec![],
            implements: vec![],
            deferred: vec![],
            static_inits: vec![],
            method_sel,
            sel_text,
            has_code,
            native,
            clinit: vec![None; n],
            needs_init: vec![false; n],
            dispatch: vec![],
            by_desc,
            primitive_ids,
        };
        model.platform_chains();
        // Layouts and vtables, each class after its superclass (a cycle in the chain is refused).
        let mut state = vec![0u8; model.classes.len()];
        for id in 0..model.classes.len() {
            model.lay_out(id as u32, &mut state)?;
        }
        // The statics area: every static field a slot, its initial value from static_values (the rest zero).
        for def in &dex.classes {
            let id = model.type_class[def.class as usize];
            for (k, f) in def.static_fields.iter().enumerate() {
                let slot = model.statics.len() as u32;
                let init = match def.static_values.get(k) {
                    // Fewer values than fields is the format's way of saying the rest start at zero.
                    None | Some(Value::Null) => 0,
                    Some(Value::Int(v)) => *v as u64,
                    Some(Value::Float(bits)) => u64::from(*bits),
                    Some(Value::Double(bits)) => *bits,
                    Some(Value::Boolean(b)) => u64::from(*b),
                    // A string or a class object is an object of the image, whose address the entry stores before anything runs.
                    Some(v @ (Value::String(_) | Value::Type(_))) => {
                        if let Value::Type(t) = v {
                            if model.class_object_id(*t) == 0 {
                                return Err(format!("static field {}: a class object of {}, no type", dex.field_desc(f.field), dex.type_desc(*t)));
                            }
                        }
                        model.deferred.push(format!("static field {}: an initial value {v:?}, set by the image's entry", dex.field_desc(f.field)));
                        model.static_inits.push((slot, *v));
                        0
                    }
                    Some(v) => return Err(format!("static field {}: an initial value {v:?} (a field, method, enum or method handle) has no place among static values", dex.field_desc(f.field))),
                };
                model.statics.push(init);
                model.classes[id as usize].statics.push((f.field, slot));
            }
            if let Some(em) = def.direct_methods.iter().find(|em| dex.method_name(em.method) == "<clinit>" && em.code.is_some()) {
                model.clinit[id as usize] = Some(em.method);
            }
        }
        // A class needs initialising when it or a superclass of the app's has a `<clinit>` (an interface's own initializer runs at its own first use, never for its implementers).
        for id in 0..n {
            let mut c = id;
            while let Kind::Defined(_) = model.classes[c].kind {
                if model.clinit[c].is_some() && (c == id || !model.classes[c].interface) {
                    model.needs_init[id] = true;
                    break;
                }
                c = model.classes[c].superclass as usize;
            }
        }
        model.interfaces();
        Ok(model)
    }

    /// The class id whose class object a class literal of type `ty` names: a reference type's class, a primitive type's class (abi.rs `PRIMITIVES`), 0 for none.
    pub fn class_object_id(&self, ty: u32) -> u32 {
        let c = self.type_class[ty as usize];
        if c != 0 {
            return c;
        }
        let d = self.dex.type_desc(ty);
        self.primitive_ids.iter().find(|(x, _)| x == d).map_or(0, |&(_, id)| id)
    }

    /// The class id of a descriptor the DEX names, if it names it.
    pub fn id_of(&self, desc: &str) -> Option<u32> {
        let k = self.by_desc.binary_search_by(|&id| self.classes[id as usize].desc.as_str().cmp(desc)).ok()?;
        Some(self.by_desc[k])
    }

    /// The selector id of `name(params)ret`, if a method reference of the DEX has it.
    pub fn sel_of(&self, text: &str) -> Option<u32> {
        self.sel_text.binary_search_by(|t| t.as_str().cmp(text)).ok().map(|k| k as u32)
    }

    /// Each library and well-known class's superclass, its nearest platform ancestor the DEX names (the well-known table's where the platform has it not; Object for a class the platform's public API has not), and whether the platform says it is an interface.
    fn platform_chains(&mut self) {
        for id in 1..self.classes.len() {
            if !matches!(self.classes[id].kind, Kind::Library | Kind::Runtime) || id as u32 == OBJECT {
                continue;
            }
            let desc = self.classes[id].desc.clone();
            // The library's own classes stay under Object, the primitives' under nothing.
            if abi::OWN_CLASSES.iter().any(|(d, _)| *d == desc) || desc.len() == 1 {
                continue;
            }
            let Some(shape) = self.platform.shape(&desc) else {
                if self.classes[id].kind == Kind::Library {
                    self.classes[id].superclass = OBJECT;
                }
                continue;
            };
            self.classes[id].interface = shape.interface;
            let mut sup = shape.superclass;
            // Up the platform's chain (a finite chain to Object, each step a different class) to the first ancestor the DEX names.
            while let Some(s) = sup {
                if let Some(c) = self.id_of(s) {
                    self.classes[id].superclass = c;
                    break;
                }
                sup = self.platform.shape(s).and_then(|x| x.superclass);
            }
            if sup.is_none() && self.classes[id].kind == Kind::Library {
                self.classes[id].superclass = if shape.interface { 0 } else { OBJECT };
            }
        }
    }

    /// Every interface the DEX names among those above a platform class (its own, its superinterfaces', its superclasses'), whether or not the DEX names the ones between.
    fn platform_interfaces(&self, desc: &str) -> Vec<u32> {
        let mut out = vec![];
        let mut todo: Vec<&str> = vec![];
        let mut seen: Vec<&str> = vec![];
        if let Some((_, own)) = abi::OWN_CLASSES.iter().find(|(d, _)| *d == desc) {
            todo.extend(own.iter().copied());
        }
        let mut c = self.platform.shape(desc);
        // The superclass chain, each class's interfaces queued.
        while let Some(s) = c {
            todo.extend(s.interfaces());
            c = s.superclass.and_then(|x| self.platform.shape(x));
        }
        while let Some(i) = todo.pop() {
            if seen.contains(&i) {
                continue;
            }
            seen.push(i);
            if let Some(id) = self.id_of(i) {
                out.push(id);
            }
            if let Some(s) = self.platform.shape(i) {
                todo.extend(s.interfaces());
            }
        }
        out
    }

    /// The interfaces: which ids are interfaces, each interface's selectors, each class's interfaces (docs/APK.md "Interfaces"), and the library dispatch's selectors (docs/APK.md "Library dispatch").
    fn interfaces(&mut self) {
        let dex = self.dex;
        let n = self.classes.len();
        let mut iface: Vec<bool> = self.classes.iter().map(|c| c.interface).collect();
        // Each class's interfaces as its definition or the platform's shape gives them, before flattening.
        let mut direct: Vec<Vec<u32>> = vec![vec![]; n];
        for def in &dex.classes {
            let id = self.type_class[def.class as usize] as usize;
            for &t in &def.interfaces {
                let i = self.type_class[t as usize];
                if i != 0 {
                    iface[i as usize] = true;
                    direct[id].push(i);
                }
            }
        }
        for id in 1..n {
            if matches!(self.classes[id].kind, Kind::Library | Kind::Runtime) {
                let found = self.platform_interfaces(&self.classes[id].desc);
                for &i in &found {
                    iface[i as usize] = true;
                }
                direct[id].extend(found);
            }
        }
        // Arrays are Cloneable and Serializable (JLS 10.8).
        let array_ifaces: Vec<u32> = ["Ljava/lang/Cloneable;", "Ljava/io/Serializable;"].iter().filter_map(|d| self.id_of(d)).collect();
        for id in 1..n {
            if let Kind::Array(_) = self.classes[id].kind {
                direct[id].extend_from_slice(&array_ifaces);
            }
        }
        // A library type a method reference names thru invoke-interface is one; and every virtual call of a library member says which selectors the library dispatch needs.
        let mut called = vec![false; self.sel_text.len()];
        for def in &dex.classes {
            for em in dex.methods_of(def) {
                let Some(code) = &em.code else { continue };
                let Ok(insns) = dex.decode_code(code) else { continue };
                for i in insns {
                    let super::insn::Op::Invoke { kind, method, .. } = i.op else { continue };
                    let Some(m) = dex.methods.get(method as usize) else { continue };
                    let c = self.type_class[m.class as usize];
                    match kind {
                        super::insn::Invoke::Interface if c != 0 => iface[c as usize] = true,
                        super::insn::Invoke::Virtual => {
                            if let Ok(MethodTarget::Library { .. }) = self.resolve_method(method) {
                                called[self.method_sel[method as usize] as usize] = true;
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
        // Selectors: every method reference whose class is an interface, and an app interface's own methods.
        let mut selectors: Vec<Vec<(String, u32)>> = vec![vec![]; n];
        let mut iface_sels: Vec<Vec<u32>> = vec![vec![]; n];
        for (k, m) in dex.methods.iter().enumerate() {
            let c = self.type_class[m.class as usize] as usize;
            if c != 0 && iface[c] {
                let s = self.method_sel[k];
                if !iface_sels[c].contains(&s) {
                    iface_sels[c].push(s);
                    selectors[c].push((self.sel_text[s as usize].clone(), m.proto));
                }
            }
        }
        // Flattened: a class's interfaces, each interface's own above it, and its superclass's.
        let mut implements: Vec<Vec<u32>> = vec![vec![]; n];
        for id in 0..n {
            let mut out: Vec<u32> = vec![];
            let mut c = id as u32;
            let mut steps = 0;
            // Up the superclass chain (toka refused a cycle in an app chain; a library chain is the platform's, each step its nearest named ancestor), each class's interfaces and theirs.
            loop {
                let mut todo: Vec<u32> = direct[c as usize].clone();
                while let Some(i) = todo.pop() {
                    if !out.contains(&i) {
                        out.push(i);
                        todo.extend_from_slice(&direct[i as usize]);
                    }
                }
                steps += 1;
                if c == 0 || self.classes[c as usize].superclass == 0 || steps > n {
                    break;
                }
                c = self.classes[c as usize].superclass;
            }
            out.sort_unstable();
            implements[id] = out;
        }
        // The library dispatch: the callbacks first, then each selector both a virtual call of a library member and an app virtual method with code have.
        let mut app_has = vec![false; self.sel_text.len()];
        for def in &dex.classes {
            for em in &def.virtual_methods {
                if em.code.is_some() || em.access & ACC_NATIVE != 0 {
                    app_has[self.method_sel[em.method as usize] as usize] = true;
                }
            }
        }
        let mut dispatch: Vec<u32> = abi::CALLBACKS.iter().map(|cb| self.sel_of(cb).unwrap_or(u32::MAX)).collect();
        let more: Vec<u32> = (0..self.sel_text.len() as u32).filter(|&s| called[s as usize] && app_has[s as usize] && !dispatch[..abi::CALLBACKS.len()].contains(&s)).collect();
        dispatch.extend(more);
        self.iface = iface;
        self.selectors = selectors;
        self.iface_sels = iface_sels;
        self.implements = implements;
        self.dispatch = dispatch;
    }

    /// A selector's dispatch index (docs/APK.md "Library dispatch"), if a virtual call of a library member with it may need to reach an app override.
    pub fn dispatch_of(&self, sel: u32) -> Option<u32> {
        let c = abi::CALLBACKS.len();
        if let Some(k) = self.dispatch[..c].iter().position(|&s| s == sel) {
            return Some(k as u32);
        }
        self.dispatch[c..].binary_search(&sel).ok().map(|k| (c + k) as u32)
    }

    /// A class's overrides of the library dispatch's selectors: (dispatch index, the app method that runs) for each its vtable has with code, sorted by index.
    pub fn overrides(&self, id: u32) -> Vec<(u32, u32)> {
        let mut out: Vec<(u32, u32)> = self.classes[id as usize]
            .vtable
            .iter()
            .filter(|&&m| self.has_code[m as usize] || self.native[m as usize])
            .filter_map(|&m| self.dispatch_of(self.method_sel[m as usize]).map(|d| (d, m)))
            .collect();
        out.sort_unstable();
        out.dedup_by_key(|x| x.0);
        out
    }

    /// The slot of interface `iface`'s selector `sel` for class `class`: up the class's chain, the first app class that defines the method, else the first library class's member of that name, else an app interface's default method, else nothing.
    pub fn itable_slot(&self, class: u32, iface: u32, sel: usize) -> Slot {
        let s = self.iface_sels[iface as usize][sel];
        let proto = self.selectors[iface as usize][sel].1;
        let dex = self.dex;
        let mut c = class;
        while c != 0 {
            let k = &self.classes[c as usize];
            match k.kind {
                Kind::Defined(d) => {
                    if let Some(m) = dex.classes[d].virtual_methods.iter().find(|m| (m.code.is_some() || m.access & ACC_NATIVE != 0) && self.method_sel[m.method as usize] == s) {
                        return Slot::App(m.method);
                    }
                    c = k.superclass;
                }
                // java.lang.Object has only its own methods: any other selector goes on to the default methods.
                Kind::Runtime if c == OBJECT && !OBJECT_METHODS.contains(&self.sel_text[s as usize].as_str()) => break,
                Kind::Library | Kind::Runtime => {
                    let key = &self.sel_text[s as usize];
                    let name = &key[..key.find('(').unwrap()];
                    return Slot::Library { import: format!("{}.{}{}", super::dotted(&k.desc), name, &key[name.len()..]), proto };
                }
                _ => break,
            }
        }
        // A default method: an app interface the class implements that defines the selector with code.
        for &i in &self.implements[class as usize] {
            if let Kind::Defined(d) = self.classes[i as usize].kind {
                if let Some(m) = dex.classes[d].virtual_methods.iter().find(|m| m.code.is_some() && self.method_sel[m.method as usize] == s) {
                    return Slot::App(m.method);
                }
            }
        }
        Slot::None
    }

    /// A defined class's layout and vtable, its superclass's first; `state` 1 while on the walk (a second visit is a cycle), 2 when done.
    fn lay_out(&mut self, id: u32, state: &mut [u8]) -> Result<(), String> {
        let Kind::Defined(k) = self.classes[id as usize].kind else { return Ok(()) };
        match state[id as usize] {
            2 => return Ok(()),
            1 => return Err(format!("{}'s superclass chain is a cycle", self.classes[id as usize].desc)),
            _ => {}
        }
        state[id as usize] = 1;
        let sup = self.classes[id as usize].superclass;
        self.lay_out(sup, state)?;
        let s = &self.classes[sup as usize];
        let (base, mut vtable) = match s.kind {
            Kind::Defined(_) => (s.size, s.vtable.clone()),
            _ if sup == OBJECT => (HEADER, vec![]),
            Kind::Array(_) => return Err(format!("{} extends an array type", self.classes[id as usize].desc)),
            _ => (HEADER + LIBRARY_AREA, vec![]),
        };
        let def = &self.dex.classes[k];
        let fields: Vec<(u32, u32)> = def.instance_fields.iter().enumerate().map(|(n, f)| (f.field, base + FIELD * n as u32)).collect();
        let size = base + FIELD * def.instance_fields.len() as u32;
        // Each slot's selector beside the table, so an override finds its slot by one id.
        let mut sels: Vec<u32> = vtable.iter().map(|&m| self.method_sel[m as usize]).collect();
        for m in &def.virtual_methods {
            let s = self.method_sel[m.method as usize];
            match sels.iter().position(|&v| v == s) {
                Some(slot) => vtable[slot] = m.method,
                None => {
                    vtable.push(m.method);
                    sels.push(s);
                }
            }
        }
        // An app interface's methods the class neither defines nor inherits take slots of their own (Java's miranda methods): an abstract class that implements an interface can call them virtually, and its subclasses fill the slots.
        let mut todo: Vec<u32> = def.interfaces.clone();
        let mut seen: Vec<u32> = vec![];
        while let Some(t) = todo.pop() {
            let i = self.type_class[t as usize];
            if seen.contains(&i) {
                continue;
            }
            seen.push(i);
            if let Kind::Defined(k) = self.classes[i as usize].kind {
                let idef = &self.dex.classes[k];
                for m in &idef.virtual_methods {
                    let s = self.method_sel[m.method as usize];
                    if !sels.contains(&s) {
                        vtable.push(m.method);
                        sels.push(s);
                    }
                }
                todo.extend_from_slice(&idef.interfaces);
            }
        }
        let c = &mut self.classes[id as usize];
        c.fields = fields;
        c.size = size;
        c.vtable = vtable;
        state[id as usize] = 2;
        Ok(())
    }

    /// Whether a type descriptor names a reference (a class or an array), the kind a register or slot holding it has.
    pub fn is_ref_desc(desc: &str) -> bool {
        desc.starts_with('L') || desc.starts_with('[')
    }

    /// A class's reference map (docs/APK.md "The collector"): one bit per 8-byte word of an instance past its header, set where the word is an app field of reference type, its own or a superclass's, in u64 words; empty where no word holds one.
    /// A library superclass's opaque area is the library's to trace, so its words are never set here.
    pub fn ref_map(&self, id: u32) -> Vec<u64> {
        let c = &self.classes[id as usize];
        if !matches!(c.kind, Kind::Defined(_)) {
            return vec![];
        }
        let words = ((c.size - HEADER) / FIELD) as usize;
        let mut map = vec![0u64; words.div_ceil(64)];
        let mut at = id;
        while let Kind::Defined(_) = self.classes[at as usize].kind {
            for &(f, off) in &self.classes[at as usize].fields {
                if Model::is_ref_desc(self.dex.type_desc(self.dex.fields[f as usize].ty)) {
                    let w = ((off - HEADER) / FIELD) as usize;
                    map[w >> 6] |= 1 << (w & 63);
                }
            }
            at = self.classes[at as usize].superclass;
        }
        if map.iter().all(|&m| m == 0) { vec![] } else { map }
    }

    /// The statics slots whose fields are of reference type: roots of the collector.
    pub fn static_refs(&self) -> Vec<u32> {
        let mut out = vec![];
        for c in &self.classes {
            for &(f, slot) in &c.statics {
                if Model::is_ref_desc(self.dex.type_desc(self.dex.fields[f as usize].ty)) {
                    out.push(slot);
                }
            }
        }
        out.sort_unstable();
        out
    }

    /// Whether two method references have the same name and proto (the identity an override matches on).
    pub fn same_method(&self, a: u32, b: u32) -> bool {
        self.method_sel[a as usize] == self.method_sel[b as usize]
    }

    pub fn class_of_type(&self, ty: u32) -> u32 {
        self.type_class[ty as usize]
    }

    /// Whether `sub` is `sup` or below it by superclasses (an app chain, then the platform's).
    pub fn extends(&self, mut sub: u32, sup: u32) -> bool {
        let mut steps = 0;
        while sub != 0 && steps <= self.classes.len() {
            if sub == sup {
                return true;
            }
            sub = self.classes[sub as usize].superclass;
            steps += 1;
        }
        false
    }

    /// A method reference resolved: up the referenced class's chain to the class that defines it, or to the first library class, whose member it then is.
    pub fn resolve_method(&self, mref: u32) -> Result<MethodTarget, String> {
        let id = self.dex.methods[mref as usize];
        let mut c = self.class_of_type(id.class);
        if c == 0 {
            return Err(format!("{}: a method of a primitive type", self.dex.method_desc(mref)));
        }
        let s = self.method_sel[mref as usize];
        loop {
            let class = &self.classes[c as usize];
            match class.kind {
                Kind::Defined(k) => {
                    let def = &self.dex.classes[k];
                    if let Some(m) = self.dex.methods_of(def).find(|m| self.method_sel[m.method as usize] == s) {
                        let is_static = m.access & ACC_STATIC != 0;
                        let slot = if def.virtual_methods.iter().any(|v| v.method == m.method) { class.vtable.iter().position(|&v| self.method_sel[v as usize] == s).map(|x| x as u32) } else { None };
                        return Ok(MethodTarget::App { method: m.method, is_static, slot });
                    }
                    // A method the class does not define but has a slot for (an interface's, its miranda slot): a virtual call thru the slot.
                    if let Some(slot) = class.vtable.iter().position(|&v| self.method_sel[v as usize] == s) {
                        return Ok(MethodTarget::App { method: class.vtable[slot], is_static: false, slot: Some(slot as u32) });
                    }
                    c = class.superclass;
                }
                _ => {
                    let import = format!("{}.{}{}", dotted(&class.desc), self.dex.string(id.name), self.dex.proto_desc(id.proto));
                    return Ok(MethodTarget::Library { class: c, import });
                }
            }
        }
    }

    /// A field reference resolved: up the referenced class's chain to the class that defines it, or to the first library class.
    pub fn resolve_field(&self, fref: u32, is_static: bool) -> Result<FieldTarget, String> {
        let id = self.dex.fields[fref as usize];
        let mut c = self.class_of_type(id.class);
        if c == 0 {
            return Err(format!("{}: a field of a primitive type", self.dex.field_desc(fref)));
        }
        let same = |f: u32| {
            let x = self.dex.fields[f as usize];
            self.dex.string(x.name) == self.dex.string(id.name) && self.dex.type_desc(x.ty) == self.dex.type_desc(id.ty)
        };
        loop {
            let class = &self.classes[c as usize];
            match class.kind {
                Kind::Defined(_) => {
                    let found = if is_static { class.statics.iter().find(|(f, _)| same(*f)).map(|&(_, s)| FieldTarget::Static(s, c)) } else { class.fields.iter().find(|(f, _)| same(*f)).map(|&(_, o)| FieldTarget::Instance(o)) };
                    if let Some(t) = found {
                        return Ok(t);
                    }
                    // A static field of an interface the class implements (Java's field lookup reaches superinterfaces).
                    if is_static {
                        if let Kind::Defined(k) = class.kind {
                            for &t in &self.dex.classes[k].interfaces {
                                let i = self.type_class[t as usize];
                                if let Kind::Defined(_) = self.classes[i as usize].kind {
                                    if let Some(&(_, s)) = self.classes[i as usize].statics.iter().find(|(f, _)| same(*f)) {
                                        return Ok(FieldTarget::Static(s, i));
                                    }
                                }
                            }
                        }
                    }
                    c = class.superclass;
                }
                _ => {
                    let import = format!("{}.{}:{}", dotted(&class.desc), self.dex.string(id.name), self.dex.type_desc(id.ty));
                    return Ok(FieldTarget::Library { class: c, import });
                }
            }
        }
    }

    /// Whether `new-instance` may make an object of this class here, and its size: an app class not abstract nor an interface, a library class (its opaque area), or a well-known one.
    pub fn instance_size(&self, id: u32) -> Result<u32, String> {
        let c = &self.classes[id as usize];
        match c.kind {
            Kind::Defined(k) => {
                if self.dex.classes[k].access & (ACC_ABSTRACT | ACC_INTERFACE) != 0 {
                    return Err(format!("new-instance of {}, abstract or an interface", c.desc));
                }
                Ok(c.size)
            }
            Kind::Library => Ok(c.size),
            Kind::Runtime if id != STRING => Ok(c.size),
            _ => Err(format!("new-instance of {}, which has no fixed size (an array, a string or no class)", c.desc)),
        }
    }

    /// Whether `instance-of`, `check-cast` and a catch can test against this class: every class and array type can (an interface by the class's interface table, a class by its chain, the platform's included, an array of references by its element's class).
    pub fn testable(&self, id: u32) -> Result<(), String> {
        match self.classes[id as usize].kind {
            Kind::None => Err("a type test against no class".into()),
            _ => Ok(()),
        }
    }

    /// Each platform descriptor above `desc` by its superclasses, nearest first: where the library may define a member that a class below it inherits (`android.widget.FrameLayout.setVisibility` is View's).
    pub fn platform_supers(&self, desc: &str) -> Vec<&'static str> {
        let mut out = vec![];
        let mut c = self.platform.shape(desc).and_then(|s| s.superclass);
        while let Some(s) = c {
            out.push(s);
            c = self.platform.shape(s).and_then(|x| x.superclass);
        }
        out
    }
}
