//! The class model (docs/APK.md "The runtime model"): every class the DEX names given an id, each defined class its object layout and vtable, and every method and field reference resolved to the app's own code or to a library member by name.
//!
//! Class ids are the image's own: 0 is no class, the runtime's well-known classes come next (Object, the throwables the runtime itself raises, String, Class), then every other reference type the DEX names, in type_ids order.
//! A library class's superclass is the library's to say: the model records none (0), and a walk up from an app class stops at the first library class.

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
/// The class table's entry per class id (dex/abi.rs `CLASS_*` names each field): superclass id, vtable, instance size, array element size, reference map, flags, interface table.
pub const CLASS_ENTRY: u32 = 32;

/// The runtime's well-known classes, at fixed ids, each with its superclass's id: what the runtime itself allocates (the exceptions it raises, strings, class objects), and the throwable chain a catch of them walks.
pub const WELL_KNOWN: [(&str, u32); 15] = [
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
    // An Error, under Throwable here (LinkageError and Error are not the runtime's to make): an interface call on an object whose class does not implement the interface.
    ("Ljava/lang/IncompatibleClassChangeError;", 2),
    // What the library throws for an argument out of range (a bitmap's size, a pixel past its edge).
    ("Ljava/lang/IllegalArgumentException;", 4),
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
    /// The superclass's id; 0 for none, or for a library class (its chain is the library's).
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
    /// An app static field's slot in the statics area.
    Static(u32),
    /// A library field, by its import name: `android.graphics.Paint$Cap.ROUND:Landroid/graphics/Paint$Cap;`.
    Library { class: u32, import: String },
}

pub struct Model<'d> {
    pub dex: &'d Dex,
    pub classes: Vec<Class>,
    /// Each type_ids entry's class id (0 for a primitive or void).
    pub type_class: Vec<u32>,
    /// Every static field's initial 8 bytes, by slot.
    pub statics: Vec<u64>,
    /// Per class id, whether it is an interface: an app interface, or a library type the DEX uses as one (an `invoke-interface` names a method of it, an app class implements it, or abi.rs `LIBRARY_INTERFACES` lists it).
    pub iface: Vec<bool>,
    /// Per interface id, its selectors: each method called thru it or declared by it (its name and proto, and a proto index of the DEX for its signature), whose position is its slot in every class's table for the interface.
    pub selectors: Vec<Vec<(String, u32)>>,
    /// Per class id (not an interface), every interface it implements, its superclasses' and the interfaces above them included, in id order.
    pub implements: Vec<Vec<u32>>,
    /// The static fields whose initial values (a string, a class object) the compiler cannot set yet, each said: a scan counts them, the compiler refuses the first.
    pub deferred: Vec<String>,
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
        let mut by_desc: Vec<u32> = (0..dex.types.len() as u32).collect();
        by_desc.sort_by(|&a, &b| dex.type_desc(a).cmp(dex.type_desc(b)).then(a.cmp(&b)));
        let mut first = vec![0u32; dex.types.len()];
        for (k, &t) in by_desc.iter().enumerate() {
            first[t as usize] = if k > 0 && dex.type_desc(by_desc[k - 1]) == dex.type_desc(t) { first[by_desc[k - 1] as usize] } else { t };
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
        let mut model = Model { dex, classes, type_class, statics: vec![], iface: vec![], selectors: vec![], implements: vec![], deferred: vec![] };
        // Layouts and vtables, each class after its superclass (a cycle in the chain is refused).
        let mut state = vec![0u8; model.classes.len()];
        for id in 0..model.classes.len() {
            model.lay_out(id as u32, &mut state)?;
        }
        // The statics area: every static field a slot, its initial value from static_values (the rest zero).
        for def in &dex.classes {
            let id = model.type_class[def.class as usize];
            for (k, f) in def.static_fields.iter().enumerate() {
                let init = match def.static_values.get(k) {
                    // Fewer values than fields is the format's way of saying the rest start at zero.
                    None | Some(Value::Null) => 0,
                    Some(Value::Int(v)) => *v as u64,
                    Some(Value::Float(bits)) => u64::from(*bits),
                    Some(Value::Double(bits)) => *bits,
                    Some(Value::Boolean(b)) => u64::from(*b),
                    // A string or a class object needs the runtime to make it: kept as 0 here and listed, so a scan reads the program and the compiler refuses it (`deferred`).
                    Some(v @ (Value::String(_) | Value::Type(_))) => {
                        model.deferred.push(format!("static field {}: an initial value {v:?} needs its class's initializer to set it (strings and class objects in static_values come in a later stage)", dex.field_desc(f.field)));
                        0
                    }
                    Some(v) => return Err(format!("static field {}: an initial value {v:?} needs its class's initializer to set it (strings and class objects in static_values come in a later stage)", dex.field_desc(f.field))),
                };
                let slot = model.statics.len() as u32;
                model.statics.push(init);
                model.classes[id as usize].statics.push((f.field, slot));
            }
        }
        model.interfaces();
        Ok(model)
    }

    /// The class id of a descriptor the DEX names, if it names it.
    pub fn id_of(&self, desc: &str) -> Option<u32> {
        self.classes.iter().position(|c| c.desc == desc).map(|k| k as u32)
    }

    /// The interfaces: which ids are interfaces, each interface's selectors, and each class's interfaces (docs/APK.md "Interfaces").
    fn interfaces(&mut self) {
        let dex = self.dex;
        let n = self.classes.len();
        let mut iface: Vec<bool> = self.classes.iter().map(|c| c.interface).collect();
        // Each class's interfaces as its definition or the library's table gives them, before flattening.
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
        for (class, ifaces) in abi::LIBRARY_INTERFACES {
            let Some(c) = self.id_of(class) else { continue };
            for i in ifaces.iter().filter_map(|d| self.id_of(d)) {
                iface[i as usize] = true;
                direct[c as usize].push(i);
            }
        }
        // A library type a method reference names thru invoke-interface is one; the instructions say so, the DEX's tables do not.
        for def in &dex.classes {
            for em in dex.methods_of(def) {
                let Some(code) = &em.code else { continue };
                let Ok(insns) = super::insn::decode(&code.insns) else { continue };
                for i in insns {
                    if let super::insn::Op::Invoke { kind: super::insn::Invoke::Interface, method, .. } = i.op {
                        if let Some(m) = dex.insn_index(code, super::Table::Method, method).and_then(|m| dex.methods.get(m as usize)) {
                            let c = self.type_class[m.class as usize];
                            if c != 0 {
                                iface[c as usize] = true;
                            }
                        }
                    }
                }
            }
        }
        // Selectors: every method reference whose class is an interface, and an app interface's own methods.
        let mut selectors: Vec<Vec<(String, u32)>> = vec![vec![]; n];
        let key = |m: u32| format!("{}{}", dex.string(dex.methods[m as usize].name), dex.proto_desc(dex.methods[m as usize].proto));
        for (k, m) in dex.methods.iter().enumerate() {
            let c = self.type_class[m.class as usize] as usize;
            if c != 0 && iface[c] {
                let s = key(k as u32);
                if !selectors[c].iter().any(|(x, _)| *x == s) {
                    selectors[c].push((s, m.proto));
                }
            }
        }
        // Flattened: a class's interfaces, each interface's own above it, and its superclass's.
        let mut implements: Vec<Vec<u32>> = vec![vec![]; n];
        for id in 0..n {
            let mut out: Vec<u32> = vec![];
            let mut c = id as u32;
            // Up the superclass chain (toka refused a cycle in it), each class's interfaces and theirs.
            loop {
                let mut todo: Vec<u32> = direct[c as usize].clone();
                while let Some(i) = todo.pop() {
                    if !out.contains(&i) {
                        out.push(i);
                        todo.extend_from_slice(&direct[i as usize]);
                    }
                }
                if c == 0 || self.classes[c as usize].superclass == 0 {
                    break;
                }
                c = self.classes[c as usize].superclass;
            }
            out.sort_unstable();
            implements[id] = out;
        }
        self.iface = iface;
        self.selectors = selectors;
        self.implements = implements;
    }

    /// The slot of interface `iface`'s selector `sel` for class `class`: up the class's chain, the first app class that defines the method, else the first library class's member of that name, else an app interface's default method, else nothing.
    pub fn itable_slot(&self, class: u32, iface: u32, sel: usize) -> Slot {
        let (key, proto) = &self.selectors[iface as usize][sel];
        let dex = self.dex;
        let mut c = class;
        while c != 0 {
            let k = &self.classes[c as usize];
            match k.kind {
                Kind::Defined(d) => {
                    if let Some(m) = dex.classes[d].virtual_methods.iter().find(|m| m.code.is_some() && format!("{}{}", dex.string(dex.methods[m.method as usize].name), dex.proto_desc(dex.methods[m.method as usize].proto)) == *key) {
                        return Slot::App(m.method);
                    }
                    c = k.superclass;
                }
                Kind::Library => {
                    let name = &key[..key.find('(').unwrap()];
                    return Slot::Library { import: format!("{}.{}{}", super::dotted(&k.desc), name, &key[name.len()..]), proto: *proto };
                }
                _ => break,
            }
        }
        // A default method: an app interface the class implements that defines the selector with code.
        for &i in &self.implements[class as usize] {
            if let Kind::Defined(d) = self.classes[i as usize].kind {
                if let Some(m) = dex.classes[d].virtual_methods.iter().find(|m| m.code.is_some() && format!("{}{}", dex.string(dex.methods[m.method as usize].name), dex.proto_desc(dex.methods[m.method as usize].proto)) == *key) {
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
        for m in &def.virtual_methods {
            let at = vtable.iter().position(|&v| self.same_method(v, m.method));
            match at {
                Some(slot) => vtable[slot] = m.method,
                None => vtable.push(m.method),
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
                    if !vtable.iter().any(|&v| self.same_method(v, m.method)) {
                        vtable.push(m.method);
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
        let (x, y) = (self.dex.methods[a as usize], self.dex.methods[b as usize]);
        self.dex.string(x.name) == self.dex.string(y.name) && self.dex.proto_desc(x.proto) == self.dex.proto_desc(y.proto)
    }

    pub fn class_of_type(&self, ty: u32) -> u32 {
        self.type_class[ty as usize]
    }

    /// A method reference resolved: up the referenced class's chain to the class that defines it, or to the first library class, whose member it then is.
    pub fn resolve_method(&self, mref: u32) -> Result<MethodTarget, String> {
        let id = self.dex.methods[mref as usize];
        let mut c = self.class_of_type(id.class);
        if c == 0 {
            return Err(format!("{}: a method of a primitive type", self.dex.method_desc(mref)));
        }
        loop {
            let class = &self.classes[c as usize];
            match class.kind {
                Kind::Defined(k) => {
                    let def = &self.dex.classes[k];
                    if let Some(m) = self.dex.methods_of(def).find(|m| self.same_method(m.method, mref)) {
                        if m.access & ACC_NATIVE != 0 {
                            return Err(format!("{}: a native method (native code comes with the .so stage)", self.dex.method_desc(m.method)));
                        }
                        let is_static = m.access & ACC_STATIC != 0;
                        let slot = if def.virtual_methods.iter().any(|v| v.method == m.method) { class.vtable.iter().position(|&v| self.same_method(v, m.method)).map(|s| s as u32) } else { None };
                        return Ok(MethodTarget::App { method: m.method, is_static, slot });
                    }
                    // A method the class does not define but has a slot for (an interface's, its miranda slot): a virtual call thru the slot.
                    if let Some(slot) = class.vtable.iter().position(|&v| self.same_method(v, mref)) {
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

    /// The app classes that override a library method by its name and proto: a virtual call of that method may need to reach them, which the library's dispatch does in a later stage.
    pub fn app_overrides(&self, mref: u32) -> Vec<String> {
        let mut out = vec![];
        for c in &self.classes {
            if let Kind::Defined(k) = c.kind {
                for m in &self.dex.classes[k].virtual_methods {
                    if self.same_method(m.method, mref) {
                        out.push(self.dex.method_desc(m.method));
                    }
                }
            }
        }
        out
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
                    let found = if is_static { class.statics.iter().find(|(f, _)| same(*f)).map(|&(_, s)| FieldTarget::Static(s)) } else { class.fields.iter().find(|(f, _)| same(*f)).map(|&(_, o)| FieldTarget::Instance(o)) };
                    if let Some(t) = found {
                        return Ok(t);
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

    /// Whether `instance-of`, `check-cast` and a catch can test against this class in this stage: an interface (by the object's class's interface table), an app class or a well-known class (by walking superclass ids), or an array of primitives.
    pub fn testable(&self, id: u32) -> Result<(), String> {
        let c = &self.classes[id as usize];
        match c.kind {
            _ if self.iface[id as usize] => Ok(()),
            Kind::Defined(_) | Kind::Runtime => Ok(()),
            Kind::Array(_) if !c.desc[1..].starts_with(['L', '[']) => Ok(()),
            Kind::Array(_) => Err(format!("a type test against {}, an array of references (covariant array tests come in a later stage)", c.desc)),
            Kind::Library => Err(format!("a type test against {}, a library class (its chain is the library's, a later stage)", c.desc)),
            Kind::None => Err("a type test against no class".into()),
        }
    }
}
