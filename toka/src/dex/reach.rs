//! What the launch path reaches (docs/APK.md "The launch path"): a static walk of the app's own code from the methods the platform calls first, in the order it calls them, as rapid type analysis does it: a virtual or interface call reaches the method of every class made so far that the call could land on, and a class made later reaches what the calls already found would land on in it.
//!
//! Its two uses: the methods it reaches are the ones compiled (the rest are each a stub that says so, `compile.rs` `missing_function`), and the platform members it reaches, in first-reach order with the chain of calls that reached each, are the library's build order (toka/tests/apk/keep-launch.md).
//! What it cannot see it says: a class made by reflection is taken as made when its name is a string constant or a class literal of the code reached, and every override of a platform method on a class made is taken as reached, since the platform may call any of them.

use super::classes::{Kind, MethodTarget, Model, OBJECT, OBJECT_METHODS, STRING};
use super::insn::{Invoke, Op};
use super::{ACC_ABSTRACT, ACC_INTERFACE, ACC_NATIVE, dotted};
use std::collections::VecDeque;

/// A root: a class the platform makes (or only initialises) and the methods it calls on it, by selector, in order.
pub struct Phase {
    pub class: String,
    /// Whether the platform makes an object of the class (an Application, an Activity), or only uses it.
    pub made: bool,
    pub methods: Vec<String>,
}

/// Why a method was reached: the method that reached it, or the phase that is its root.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum From {
    Root(usize),
    Method(u32),
}

pub struct Reach {
    /// Per method reference: reached (a method the DEX defines with code or native).
    pub methods: Vec<bool>,
    /// Per class id: an object of it made on the path (by `new-instance`, by the platform as a root, or by reflection as above).
    pub made: Vec<bool>,
    /// Each method reached, in first-reach order, with why.
    pub order: Vec<(u32, From)>,
    /// Each platform member the path references, in first-reach order: its import name, and the method that first referenced it.
    pub platform: Vec<(String, u32)>,
    /// Each named platform service the path asks for: the member that asks (`getSystemService`), the name (a string constant or a class literal), and the method that asks.
    pub services: Vec<(String, String, u32)>,
    /// Classes taken as made by reflection: the class and the method whose constant named it.
    pub reflected: Vec<(u32, u32)>,
    /// A method of a root that its class does not have.
    pub missing_roots: Vec<String>,
}

struct Walk<'m, 'd> {
    m: &'m Model<'d>,
    r: Reach,
    queue: VecDeque<u32>,
    /// Per class id: the made classes at or below it (the app's chains), and the vtable slots a virtual call through it reached.
    below: Vec<Vec<u32>>,
    slots: Vec<Vec<u32>>,
    /// Per interface id: the made classes that implement it, and the selectors (their place in `Model::selectors`) an interface call through it reached.
    implementers: Vec<Vec<u32>>,
    sels: Vec<Vec<usize>>,
    /// Platform members already listed (sorted, for a halving search).
    seen: Vec<String>,
    /// Per method reference, its definition where the DEX has one.
    defs: Vec<Option<&'d super::EncodedMethod>>,
}

impl<'m, 'd> Walk<'m, 'd> {
    fn reach(&mut self, method: u32, from: From) {
        let k = method as usize;
        if self.r.methods[k] || !(self.m.has_code[k] || self.m.native[k]) {
            return;
        }
        self.r.methods[k] = true;
        self.r.order.push((method, from));
        self.queue.push_back(method);
    }

    fn platform(&mut self, name: String, from: u32) {
        if let Err(k) = self.seen.binary_search(&name) {
            self.seen.insert(k, name.clone());
            self.r.platform.push((name, from));
        }
    }

    /// A class's initialisers, its own and its app superclasses', reached (Java runs each before the class's first use).
    fn init(&mut self, class: u32, from: From) {
        let mut c = class;
        while let Kind::Defined(_) = self.m.classes[c as usize].kind {
            if let Some(cl) = self.m.clinit[c as usize] {
                self.reach(cl, from);
            }
            if self.m.classes[c as usize].interface {
                break;
            }
            c = self.m.classes[c as usize].superclass;
        }
    }

    /// A class made: its initialisers, every virtual and interface call found so far that may land on it, and every override of a platform method it has (which the platform may call).
    fn make(&mut self, class: u32, from: From) {
        let m = self.m;
        let c = &m.classes[class as usize];
        let Kind::Defined(d) = c.kind else { return };
        if self.r.made[class as usize] || m.dex.classes[d].access & (ACC_ABSTRACT | ACC_INTERFACE) != 0 {
            return;
        }
        self.r.made[class as usize] = true;
        self.init(class, from);
        let vtable = c.vtable.clone();
        // Up the app's chain: each class's registered slots land on this class's vtable.
        let mut a = class;
        let mut top = class;
        while let Kind::Defined(_) = m.classes[a as usize].kind {
            self.below[a as usize].push(class);
            for s in self.slots[a as usize].clone() {
                self.reach(vtable[s as usize], from);
            }
            top = a;
            a = m.classes[a as usize].superclass;
        }
        // The platform's calls into it: the methods its topmost app class has above the platform's class (all of them, as the platform's members are not listed here; under Object only Object's own), and every method of a platform interface it implements.
        let boundary = m.classes[top as usize].vtable.len();
        let under_object = m.classes[top as usize].superclass == OBJECT;
        for &meth in &vtable[..boundary] {
            if !under_object || OBJECT_METHODS.contains(&m.sel_text[m.method_sel[meth as usize] as usize].as_str()) {
                self.reach(meth, from);
            }
        }
        for i in m.implements[class as usize].clone() {
            self.implementers[i as usize].push(class);
            for sel in self.sels[i as usize].clone() {
                if let super::classes::Slot::App(t) = m.itable_slot(class, i, sel) {
                    self.reach(t, from);
                }
            }
            if matches!(m.classes[i as usize].kind, Kind::Library | Kind::Runtime) {
                if let Some(shape) = m.platform.shape(&m.classes[i as usize].desc) {
                    for text in shape.methods() {
                        let Some(s) = m.sel_of(text) else { continue };
                        if let Some(&t) = vtable.iter().find(|&&v| m.method_sel[v as usize] == s) {
                            self.reach(t, from);
                        }
                    }
                }
            }
        }
    }

    /// A virtual call thru class `class`'s vtable slot `slot`: every made class at or below it.
    fn virtual_site(&mut self, class: u32, slot: u32, from: From) {
        if self.slots[class as usize].contains(&slot) {
            return;
        }
        self.slots[class as usize].push(slot);
        for c in self.below[class as usize].clone() {
            let t = self.m.classes[c as usize].vtable[slot as usize];
            self.reach(t, from);
        }
    }

    /// An interface call of selector `sel` (its place in the interface's selectors) thru interface `iface`: every made class that implements it.
    fn interface_site(&mut self, iface: u32, sel: usize, from: From) {
        if self.sels[iface as usize].contains(&sel) {
            return;
        }
        self.sels[iface as usize].push(sel);
        for c in self.implementers[iface as usize].clone() {
            if let super::classes::Slot::App(t) = self.m.itable_slot(c, iface, sel) {
                self.reach(t, from);
            }
        }
    }

    /// An app class a string constant names (`com.example.Foo`), if the DEX defines one: reflection's way to make it.
    fn named_class(&self, text: &str) -> Option<u32> {
        if text.len() < 3 || !text.contains('.') || text.contains(['/', ' ', ';', '(']) {
            return None;
        }
        let id = self.m.id_of(&format!("L{};", text.replace('.', "/")))?;
        matches!(self.m.classes[id as usize].kind, Kind::Defined(_)).then_some(id)
    }

    /// A method's instructions and its register count, for a walk of it (None for a native method or one that does not decode).
    fn decoded(&self, method: u32) -> Option<(Vec<super::insn::Insn>, usize)> {
        let em = self.defs[method as usize]?;
        if em.access & ACC_NATIVE != 0 {
            return None;
        }
        let code = em.code.as_ref()?;
        Some((self.m.dex.decode_code(code).ok()?, code.registers as usize))
    }

    /// One method's instructions walked.
    fn walk(&mut self, method: u32) {
        let Some((insns, registers)) = self.decoded(method) else { return };
        // The string constant or class literal each register last held, for the services a call names.
        let mut consts: Vec<Option<String>> = vec![None; registers];
        for i in &insns {
            self.step(method, i, &mut consts);
        }
    }

    /// Everything reached walked depth first: each method reached is walked when it is reached, before the rest of the method that reached it, so the platform members come in the order the code would meet them if every branch ran its first way (an approximation of the order they run in; `walk`'s breadth-first order says what reaches what).
    fn depth_first(&mut self) {
        let mut frames: Vec<(u32, Vec<super::insn::Insn>, usize, Vec<Option<String>>)> = vec![];
        loop {
            let newly: Vec<u32> = self.queue.drain(..).collect();
            for &meth in newly.iter().rev() {
                if let Some((insns, registers)) = self.decoded(meth) {
                    frames.push((meth, insns, 0, vec![None; registers]));
                }
            }
            let Some(top) = frames.last_mut() else { break };
            if top.2 >= top.1.len() {
                frames.pop();
                continue;
            }
            let (meth, i) = (top.0, top.1[top.2].clone());
            top.2 += 1;
            let mut consts = core::mem::take(&mut top.3);
            self.step(meth, &i, &mut consts);
            if let Some(top) = frames.last_mut() {
                top.3 = consts;
            }
        }
    }

    /// One instruction of `method` walked: what it reaches and makes, the platform members it names, the constants its registers hold.
    fn step(&mut self, method: u32, i: &super::insn::Insn, consts: &mut [Option<String>]) {
        let m = self.m;
        let dex = m.dex;
        let from = From::Method(method);
        match &i.op {
            Op::ConstString { dst, string } => {
                let text = dex.strings.get(*string as usize).map(|s| s.text.clone());
                if let Some(t) = &text {
                    if let Some(c) = self.named_class(t) {
                        if !self.r.made[c as usize] {
                            self.r.reflected.push((c, method));
                        }
                        self.make(c, from);
                    }
                }
                if let Some(x) = consts.get_mut(*dst as usize) {
                    *x = text;
                }
            }
            Op::ConstClass { dst, ty } => {
                if let Some(&c) = m.type_class.get(*ty as usize) {
                    if let Kind::Defined(_) = m.classes[c as usize].kind {
                        if !self.r.made[c as usize] {
                            self.r.reflected.push((c, method));
                        }
                        self.make(c, from);
                    }
                    if let Some(x) = consts.get_mut(*dst as usize) {
                        *x = Some(dotted(&m.classes[c as usize].desc));
                    }
                }
            }
            Op::NewInstance { ty, .. } => {
                if let Some(&c) = m.type_class.get(*ty as usize) {
                    self.make(c, from);
                }
            }
            Op::StaticGet { field, .. } | Op::StaticPut { field, .. } => match m.resolve_field(*field, true) {
                Ok(super::classes::FieldTarget::Static(_, owner)) => self.init(owner, from),
                Ok(super::classes::FieldTarget::Library { import, .. }) => self.platform(import, method),
                _ => {}
            },
            Op::InstanceGet { field, .. } | Op::InstancePut { field, .. } => {
                if let Ok(super::classes::FieldTarget::Library { import, .. }) = m.resolve_field(*field, false) {
                    self.platform(import, method);
                }
            }
            Op::Invoke { kind, method: mref, args } => {
                let Some(id) = dex.methods.get(*mref as usize) else { return };
                let class = m.class_of_type(id.class);
                if *kind == Invoke::Direct && class == STRING && dex.string(id.name) == "<init>" {
                    let params: String = dex.protos[id.proto as usize].params.iter().map(|&t| dex.type_desc(t)).collect();
                    self.platform(format!("java.lang.String.<init>({params})Ljava/lang/String;"), method);
                    return;
                }
                if *kind == Invoke::Interface {
                    if class != 0 && m.iface[class as usize] {
                        let s = m.method_sel[*mref as usize];
                        if let Some(sel) = m.iface_sels[class as usize].iter().position(|&x| x == s) {
                            self.interface_site(class, sel, from);
                        }
                        if matches!(m.classes[class as usize].kind, Kind::Library | Kind::Runtime) {
                            self.platform(format!("{}.{}", dotted(&m.classes[class as usize].desc), m.sel_text[s as usize]), method);
                        }
                    }
                    return;
                }
                match m.resolve_method(*mref) {
                    Ok(MethodTarget::App { method: t, is_static, slot }) => {
                        if is_static {
                            self.init(m.class_of_type(dex.methods[t as usize].class), from);
                        }
                        match (kind, slot) {
                            (Invoke::Virtual, Some(s)) => self.virtual_site(class, s, from),
                            _ => self.reach(t, from),
                        }
                    }
                    Ok(MethodTarget::Library { import, .. }) => {
                        // A service asked for by name: the name is the string constant or class literal its last argument register held.
                        let name = dex.string(id.name);
                        if name == "getSystemService" || name == "getSystemServiceName" {
                            if let Some(Some(n)) = args.last().and_then(|&r| consts.get(r as usize)) {
                                self.r.services.push((import.clone(), n.clone(), method));
                            }
                        }
                        self.platform(import, method);
                    }
                    Err(_) => {}
                }
            }
            _ => {}
        }
        // A register a later instruction writes no longer holds its constant (the move-result of a call, an arithmetic result): only the forms above set one, and any other write clears it.
        if let Some(dst) = written(&i.op) {
            if !matches!(i.op, Op::ConstString { .. } | Op::ConstClass { .. }) {
                if let Some(x) = consts.get_mut(dst as usize) {
                    *x = None;
                }
            }
        }
    }
}

/// The register an instruction writes, if one.
fn written(op: &Op) -> Option<u16> {
    match op {
        Op::Move { dst, .. } | Op::MoveResult { dst, .. } | Op::MoveException { dst } | Op::Const { dst, .. } | Op::ConstWide { dst, .. } => Some(*dst),
        Op::ConstString { dst, .. } | Op::ConstClass { dst, .. } | Op::InstanceOf { dst, .. } | Op::ArrayLength { dst, .. } | Op::NewInstance { dst, .. } | Op::NewArray { dst, .. } => Some(*dst),
        Op::Cmp { dst, .. } | Op::ArrayGet { dst, .. } | Op::InstanceGet { dst, .. } | Op::StaticGet { dst, .. } | Op::Unary { dst, .. } | Op::Binary { dst, .. } | Op::BinaryLit { dst, .. } => Some(*dst),
        _ => None,
    }
}

/// Walk the path: each phase's class made (or initialised), its methods reached in order, and everything they reach walked before the next phase's roots go in, so first-reach order follows the launch.
pub fn walk<'d>(m: &Model<'d>, phases: &[Phase], depth_first: bool) -> Reach {
    let n = m.classes.len();
    let r = Reach { methods: vec![false; m.dex.methods.len()], made: vec![false; n], order: vec![], platform: vec![], services: vec![], reflected: vec![], missing_roots: vec![] };
    let mut defs = vec![None; m.dex.methods.len()];
    for d in &m.dex.classes {
        for e in m.dex.methods_of(d) {
            defs[e.method as usize] = Some(e);
        }
    }
    let mut w = Walk { m, r, queue: VecDeque::new(), below: vec![vec![]; n], slots: vec![vec![]; n], implementers: vec![vec![]; n], sels: vec![vec![]; n], seen: vec![], defs };
    for (k, p) in phases.iter().enumerate() {
        let from = From::Root(k);
        let Some(class) = m.id_of(&p.class) else {
            w.r.missing_roots.push(format!("{}: the DEX names no such class", p.class));
            continue;
        };
        w.init(class, from);
        if p.made {
            w.make(class, from);
        }
        for sel in &p.methods {
            let found = m.sel_of(sel).and_then(|s| {
                // A constructor or a static method of the class itself, else the method its vtable runs.
                let direct = match m.classes[class as usize].kind {
                    Kind::Defined(d) => m.dex.classes[d].direct_methods.iter().find(|e| m.method_sel[e.method as usize] == s).map(|e| e.method),
                    _ => None,
                };
                direct.or_else(|| m.classes[class as usize].vtable.iter().copied().find(|&v| m.method_sel[v as usize] == s))
            });
            match found {
                Some(t) => w.reach(t, from),
                None => w.r.missing_roots.push(format!("{}.{sel}: its class has no such method of the app's (the platform's own runs)", dotted(&p.class))),
            }
        }
        if depth_first {
            w.depth_first();
        } else {
            while let Some(meth) = w.queue.pop_front() {
                w.walk(meth);
            }
        }
    }
    w.r
}

/// The launch path's phases for an app: its Application (made, attached, created), then its launcher activity (made, created, started, resumed), as Android's ActivityThread runs them; the first measure, layout and draw of the activity's views are the overrides each made view class has, which `make` reaches.
pub fn launch_phases(application: Option<&str>, providers: &[String], activity: &str) -> Vec<Phase> {
    let desc = |dotted: &str| format!("L{};", dotted.replace('.', "/"));
    let mut out = vec![];
    if let Some(a) = application {
        out.push(Phase { class: desc(a), made: true, methods: vec!["<init>()V".into(), "attachBaseContext(Landroid/content/Context;)V".into()] });
    }
    // The content providers, made and attached between the application's attachBaseContext and its onCreate (ActivityThread.handleBindApplication's order).
    for p in providers {
        out.push(Phase { class: desc(p), made: true, methods: vec!["<init>()V".into(), "attachInfo(Landroid/content/Context;Landroid/content/pm/ProviderInfo;)V".into(), "onCreate()Z".into()] });
    }
    if let Some(a) = application {
        out.push(Phase { class: desc(a), made: true, methods: vec!["onCreate()V".into()] });
    }
    out.push(Phase {
        class: desc(activity),
        made: true,
        methods: vec![
            "<init>()V".into(),
            "attachBaseContext(Landroid/content/Context;)V".into(),
            "onCreate(Landroid/os/Bundle;)V".into(),
            "onPostCreate(Landroid/os/Bundle;)V".into(),
            "onStart()V".into(),
            "onResume()V".into(),
            "onPostResume()V".into(),
            "onAttachedToWindow()V".into(),
            "onWindowFocusChanged(Z)V".into(),
        ],
    });
    out
}

/// A method as the report names it: `com.example.Foo.bar(I)V`.
fn named(m: &Model, method: u32) -> String {
    let id = m.dex.methods[method as usize];
    format!("{}.{}", dotted(m.dex.type_desc(id.class)), m.sel_text[m.method_sel[method as usize] as usize])
}

impl Reach {
    /// The chain of calls from a root phase to `method`, root first.
    pub fn chain(&self, m: &Model, method: u32) -> (usize, Vec<u32>) {
        // Each method's place in `order`, by a sort of the reached methods.
        let mut at: Vec<(u32, usize)> = self.order.iter().enumerate().map(|(k, &(x, _))| (x, k)).collect();
        at.sort_unstable();
        let place = |x: u32| at.binary_search_by_key(&x, |p| p.0).ok().map(|k| at[k].1);
        let mut out = vec![method];
        let mut x = method;
        // Each step goes to an earlier entry of `order` (a method is reached only from one reached before it), so the walk ends at a root.
        loop {
            let Some(k) = place(x) else { return (0, out) };
            match self.order[k].1 {
                From::Root(p) => {
                    out.reverse();
                    let _ = m;
                    return (p, out);
                }
                From::Method(f) => {
                    out.push(f);
                    x = f;
                }
            }
        }
    }

    /// The walk as toka/tests/apk/keep-launch.md has it: the totals, the services asked for, the platform members by package, then every platform member in first-reach order, the first `chains` with the whole chain of calls from their root, the rest with the method that first reaches them.
    pub fn report(&self, m: &Model, phases: &[Phase], chains: usize) -> String {
        use std::fmt::Write;
        let mut o = String::new();
        let mut units_of = vec![0usize; m.dex.methods.len()];
        for d in &m.dex.classes {
            for e in m.dex.methods_of(d) {
                if let Some(c) = &e.code {
                    units_of[e.method as usize] = c.insns.len();
                }
            }
        }
        let units: usize = self.order.iter().map(|&(x, _)| units_of[x as usize]).sum();
        let with_code = m.has_code.iter().zip(&m.native).filter(|&(&h, &n)| h || n).count();
        let _ = writeln!(o, "## The walk\n");
        let _ = writeln!(o, "- Methods reached: A#{} of the program's A#{} with code or native (A#{} code units).", self.order.len(), with_code, units);
        let _ = writeln!(o, "- Classes made: A#{} (A#{} of them taken as made by reflection: a string constant or a class literal of the path names them).", self.made.iter().filter(|&&x| x).count(), self.reflected.len());
        let _ = writeln!(o, "- Platform members referenced: A#{}.", self.platform.len());
        for p in phases {
            let _ = writeln!(o, "- Root: {} ({}): {}.", dotted(&p.class), if p.made { "made by the platform" } else { "used" }, p.methods.join(", "));
        }
        for x in &self.missing_roots {
            let _ = writeln!(o, "- Not the app's: {x}.");
        }
        let _ = writeln!(o, "\n## The services asked for\n");
        let _ = writeln!(o, "Each named service the path asks `getSystemService` for (by a string constant or a class literal in the asking method), with the method that asks.\n");
        for (call, name, from) in &self.services {
            let _ = writeln!(o, "- `{name}` thru `{call}`, from `{}`", named(m, *from));
        }
        let _ = writeln!(o, "\n## The platform members by package\n");
        let _ = writeln!(o, "| Package | Members |\n|---|---:|");
        let mut by: Vec<(String, usize)> = vec![];
        for (name, _) in &self.platform {
            let head = &name[..name.find(['(', ':']).unwrap_or(name.len())];
            let class = &head[..head.rfind('.').unwrap_or(0)];
            let pkg = class.rsplit_once('.').map_or(class, |(p, _)| p).to_string();
            match by.iter_mut().find(|(p, _)| *p == pkg) {
                Some(e) => e.1 += 1,
                None => by.push((pkg, 1)),
            }
        }
        by.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        for (p, n) in &by {
            let _ = writeln!(o, "| {p} | A#{n} |");
        }
        let _ = writeln!(o, "\n## The platform members, in first-reach order\n");
        let _ = writeln!(o, "Each: its place, the member, then (for the first A#{chains}) the chain of the app's methods that first reaches it from its root, or (for the rest) the method that first reaches it; `dex-scan --launch` gives every chain.\n");
        for (k, (name, from)) in self.platform.iter().enumerate() {
            if k < chains {
                let (p, chain) = self.chain(m, *from);
                let root = phases.get(p).map_or("?".to_string(), |x| dotted(&x.class));
                let steps: Vec<String> = chain.iter().map(|&x| named(m, x)).collect();
                let _ = writeln!(o, "{k}. `{name}` ← {root}: {}", steps.join(" → "));
            } else {
                let _ = writeln!(o, "{k}. `{name}` ← `{}`", named(m, *from));
            }
        }
        o
    }
}
