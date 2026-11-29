//! `LayoutInflater` over the APK's compiled layouts (docs/APK.md "Views"): each element made into a view (the inflater's factory first, as AppCompat sets one; a platform class the library makes; an app class thru its `(Context, AttributeSet)` constructor), its LayoutParams from its parent's `generateLayoutParams` over its attributes, added to its parent, `onFinishInflate` once its children are in; `merge` and `include` as Android has them.
//! `AttributeSet` is the library's own class (abi.rs `OWN_ATTRS`) over one element of a parsed layout; `obtainStyledAttributes` with one takes each attribute from the element, then its `style`, then the default style the theme names, then the default style resource, then the theme, Android's order.

use crate::object::{self, set_word, word};
use crate::res::{self, Value};
use crate::xml::{Doc, Event};
use crate::{Ret, abi, jstring, resources, widget};
use alloc::boxed::Box;
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;

/// The platform's attribute ids the inflater and every view read (android.R.attr's).
const ID: u32 = 0x0101_00d0;
const BACKGROUND: u32 = 0x0101_00d4;
const PADDING: u32 = 0x0101_00d5;
const PADDING_LEFT: u32 = 0x0101_00d6;
const PADDING_TOP: u32 = 0x0101_00d7;
const PADDING_RIGHT: u32 = 0x0101_00d8;
const PADDING_BOTTOM: u32 = 0x0101_00d9;
const PADDING_START: u32 = 0x0101_03b3;
const PADDING_END: u32 = 0x0101_03b4;
const VISIBILITY: u32 = 0x0101_00dc;
const MIN_WIDTH: u32 = 0x0101_013f;
const MIN_HEIGHT: u32 = 0x0101_0140;
const CONTENT_DESCRIPTION: u32 = 0x0101_0273;
const ORIENTATION: u32 = 0x0101_00c4;
const GRAVITY: u32 = 0x0101_00af;
const LAYOUT_WIDTH: u32 = 0x0101_00f4;
const LAYOUT_HEIGHT: u32 = 0x0101_00f5;
const LAYOUT_MARGIN: u32 = 0x0101_00f6;
const LAYOUT_MARGINS: [u32; 4] = [0x0101_00f7, 0x0101_00f8, 0x0101_00f9, 0x0101_00fa];
const LAYOUT_MARGIN_START: u32 = 0x0101_03b5;
const LAYOUT_MARGIN_END: u32 = 0x0101_03b6;
const LAYOUT_GRAVITY: u32 = 0x0101_00b3;
const LAYOUT_WEIGHT: u32 = 0x0101_0181;
const LAYOUT: u32 = 0x0101_00f2;

/// One element of a parsed layout: the document (shared by every element of it) and the element's place among its events.
pub struct Element {
    pub doc: Rc<Doc<'static>>,
    pub at: usize,
}

impl Element {
    fn attrs(&self) -> &[crate::xml::Attr] {
        match &self.doc.events[self.at] {
            Event::Start { attrs, .. } => attrs,
            Event::End { .. } => &[],
        }
    }
    /// The attribute of resource id `id`, its value.
    pub fn by_id(&self, id: u32) -> Option<Value> {
        self.attrs().iter().find(|a| a.id == id).map(|a| a.value)
    }
    /// The attribute named `name` (one without a resource id: `style`, `class`, `layout`), its value, and its raw text.
    pub fn by_name(&self, name: &str) -> Option<(Value, Option<String>)> {
        self.attrs().iter().find(|a| a.id == 0 && self.doc.text(a.name) == name).map(|a| (a.value, a.raw.map(|r| self.doc.text(r))))
    }
}

/// An AttributeSet's element (its area's word 0, a Rust box freed by the collector).
pub unsafe fn element<'a>(attrs: i64) -> Option<&'a Element> {
    let p = unsafe { word(attrs, 0) } as *const Element;
    if p.is_null() { None } else { Some(unsafe { &*p }) }
}
/// A dead AttributeSet's element let go.
///
/// # Safety
/// `attrs` is a dead AttributeSet.
pub unsafe fn free_attrs(attrs: i64) {
    let p = unsafe { word(attrs, 0) } as *mut Element;
    if !p.is_null() {
        drop(unsafe { Box::from_raw(p) });
        unsafe { set_word(attrs, 0, 0) };
    }
}
fn new_attrs(e: Element) -> i64 {
    let a = object::new(object::own_id(abi::OWN_ATTRS));
    unsafe { set_word(a, 0, Box::into_raw(Box::new(e)) as i64) };
    a
}

/// A value's integer where it is one (a dimension in pixels, rounded as Android's pixel sizes).
fn pixels(v: Value) -> Option<i32> {
    match v.ty {
        res::TYPE_DIMENSION => Some(libm::roundf(res::dimension(v.data, resources::density())) as i32),
        res::TYPE_INT_DEC | res::TYPE_INT_HEX => Some(v.data as i32),
        res::TYPE_REFERENCE | res::TYPE_ATTRIBUTE => resources::follow_value(v, 0).and_then(pixels),
        _ => None,
    }
}

/// The attributes every view reads, from its element (View's constructor): its id, padding, visibility, minimum size, background, content description; and a LinearLayout's orientation and gravity.
pub unsafe fn apply_view_attrs(view: i64, attrs: i64) {
    let Some(e) = (unsafe { element(attrs) }) else { return };
    let s = unsafe { widget::state(view) };
    if let Some(v) = e.by_id(ID) {
        s.id = v.data as i32;
    }
    if let Some(p) = e.by_id(PADDING).and_then(pixels) {
        s.padding = [p; 4];
    }
    for (k, id) in [PADDING_LEFT, PADDING_TOP, PADDING_RIGHT, PADDING_BOTTOM].into_iter().enumerate() {
        if let Some(p) = e.by_id(id).and_then(pixels) {
            s.padding[k] = p;
        }
    }
    if let Some(p) = e.by_id(PADDING_START).and_then(pixels) {
        s.padding[0] = p;
    }
    if let Some(p) = e.by_id(PADDING_END).and_then(pixels) {
        s.padding[2] = p;
    }
    if let Some(v) = e.by_id(VISIBILITY) {
        // The attribute's enum: 0 visible, 1 invisible, 2 gone.
        s.visibility = [widget::VISIBLE, widget::INVISIBLE, widget::GONE].get(v.data as usize).copied().unwrap_or(widget::VISIBLE);
    }
    if let Some(p) = e.by_id(MIN_WIDTH).and_then(pixels) {
        s.min[0] = p;
    }
    if let Some(p) = e.by_id(MIN_HEIGHT).and_then(pixels) {
        s.min[1] = p;
    }
    if let Some(v) = e.by_id(BACKGROUND) {
        if let Some(c) = resources::colour_value(v, 0) {
            s.background_colour = Some(c);
        }
    }
    if let Some(v) = e.by_id(ORIENTATION) {
        s.orientation = v.data as i32;
    }
    if let Some(v) = e.by_id(GRAVITY) {
        s.gravity = v.data as i32;
    }
    if let Some((v, raw)) = e.by_id(CONTENT_DESCRIPTION).map(|v| (v, None::<String>)) {
        let _ = raw;
        if let Some(t) = resources::text_value(v, &e.doc) {
            s.content_description = t;
        }
    }
}

/// `ViewGroup.generateLayoutParams(Landroid/util/AttributeSet;)…` as the platform's own: the size and margins and gravity and weight from the element's layout_ attributes.
pub unsafe fn layout_params_from(_group: i64, attrs: i64) -> Ret {
    let lp = object::new(object::id(abi::LAYOUT_PARAMS));
    // WRAP_CONTENT where the element gives no size (a merge's child, a mistake Android refuses with an exception: said, kept lenient here).
    unsafe { widget::lp_init(lp, -2, -2) };
    let Some(e) = (unsafe { element(attrs) }) else { return Ret::of(lp) };
    let dim = |id: u32| e.by_id(id).and_then(|v| match v.ty {
        // MATCH_PARENT (-1) and WRAP_CONTENT (-2) are ints.
        res::TYPE_INT_DEC | res::TYPE_INT_HEX => Some(v.data as i32),
        _ => pixels(v),
    });
    if let Some(w) = dim(LAYOUT_WIDTH) {
        unsafe { set_word(lp, 0, i64::from(w)) };
    }
    if let Some(h) = dim(LAYOUT_HEIGHT) {
        unsafe { set_word(lp, 1, i64::from(h)) };
    }
    if let Some(m) = e.by_id(LAYOUT_MARGIN).and_then(pixels) {
        for k in 2..6 {
            unsafe { set_word(lp, k, i64::from(m)) };
        }
    }
    for (k, id) in LAYOUT_MARGINS.into_iter().enumerate() {
        if let Some(m) = e.by_id(id).and_then(pixels) {
            unsafe { set_word(lp, 2 + k, i64::from(m)) };
        }
    }
    if let Some(m) = e.by_id(LAYOUT_MARGIN_START).and_then(pixels) {
        unsafe { set_word(lp, 2, i64::from(m)) };
    }
    if let Some(m) = e.by_id(LAYOUT_MARGIN_END).and_then(pixels) {
        unsafe { set_word(lp, 4, i64::from(m)) };
    }
    if let Some(g) = e.by_id(LAYOUT_GRAVITY) {
        unsafe { set_word(lp, 6, i64::from(g.data as i32)) };
    }
    if let Some(w) = e.by_id(LAYOUT_WEIGHT).filter(|v| v.ty == res::TYPE_FLOAT) {
        unsafe { set_word(lp, 7, i64::from(w.data)) };
    }
    Ret::of(lp)
}

/// The InflateException Android throws, with the reason.
fn fail(why: &str) -> Ret {
    Ret::throw(object::throw_named("android.view.InflateException", jstring::from_str(why)))
}

/// An inflater's area: word 0 its context, word 1 its Factory2 (AppCompat's, set by `setFactory2`), word 2 its Factory.
pub const REFS: u8 = 0b111;

/// `LayoutInflater.from(Landroid/content/Context;)…` and `Activity.getLayoutInflater()`, `Context.getSystemService("layout_inflater")`: an inflater of the context (one per context, as Android's are, kept in a short list).
pub fn from(context: i64) -> Ret {
    static mut INFLATERS: Vec<(i64, i64)> = Vec::new();
    let list = unsafe { &mut *core::ptr::addr_of_mut!(INFLATERS) };
    if let Some(&(_, i)) = list.iter().find(|(c, _)| *c == context) {
        return Ret::of(i);
    }
    let i = object::new(object::id(abi::LAYOUT_INFLATER));
    unsafe { set_word(i, 0, context) };
    object::keep(i);
    object::keep(context);
    list.push((context, i));
    Ret::of(i)
}
/// `LayoutInflater.cloneInContext(Landroid/content/Context;)…`: a new inflater of the other context with the same factories.
pub unsafe fn clone_in_context(this: i64, context: i64) -> Ret {
    let i = object::new(object::id(abi::LAYOUT_INFLATER));
    unsafe {
        set_word(i, 0, context);
        set_word(i, 1, word(this, 1));
        set_word(i, 2, word(this, 2));
    }
    Ret::of(i)
}
/// `LayoutInflater.getContext()`, `setFactory2(…)V`, `getFactory2()…`, `setFactory(…)V`, `getFactory()…` (a factory once only, as Android's).
pub unsafe fn get_context(this: i64) -> Ret {
    Ret::of(unsafe { word(this, 0) })
}
pub unsafe fn set_factory2(this: i64, f: i64) -> i64 {
    if unsafe { word(this, 1) } != 0 || unsafe { word(this, 2) } != 0 {
        return object::throw_named("java.lang.IllegalStateException", jstring::from_str("A factory has already been set on this LayoutInflater"));
    }
    unsafe { set_word(this, 1, f) };
    0
}
pub unsafe fn get_factory2(this: i64) -> Ret {
    Ret::of(unsafe { word(this, 1) })
}
pub unsafe fn set_factory(this: i64, f: i64) -> i64 {
    if unsafe { word(this, 1) } != 0 || unsafe { word(this, 2) } != 0 {
        return object::throw_named("java.lang.IllegalStateException", jstring::from_str("A factory has already been set on this LayoutInflater"));
    }
    unsafe { set_word(this, 2, f) };
    0
}
pub unsafe fn get_factory(this: i64) -> Ret {
    let f = unsafe { word(this, 2) };
    Ret::of(if f != 0 { f } else { unsafe { word(this, 1) } })
}

/// `LayoutInflater.inflate(ILandroid/view/ViewGroup;)…` and `inflate(ILandroid/view/ViewGroup;Z)…`.
pub unsafe fn inflate_member(this: i64, layout: i64, root: i64) -> Ret {
    unsafe { inflate_with(this, layout, root, root != 0) }
}
pub unsafe fn inflate_member_attach(this: i64, layout: i64, root: i64, attach: i64) -> Ret {
    unsafe { inflate_with(this, layout, root, attach != 0) }
}
/// `View.inflate(Landroid/content/Context;ILandroid/view/ViewGroup;)…` (static).
pub unsafe fn view_inflate(context: i64, layout: i64, root: i64) -> Ret {
    unsafe { inflate(context, layout, root, root != 0) }
}

/// A layout inflated with the context's inflater.
pub unsafe fn inflate(context: i64, layout: i64, root: i64, attach: bool) -> Ret {
    let i = from(context).value;
    unsafe { inflate_with(i, layout, root, attach) }
}

/// A layout's document, read from the APK.
fn layout_doc(layout: i64) -> Option<Rc<Doc<'static>>> {
    let path = resources::file_path(layout as u32)?;
    let bytes = object::file(&path)?;
    Doc::read(bytes).ok().map(Rc::new)
}

/// The view for element `name`: the inflater's factories first (Factory2's `onCreateView(parent, name, context, attrs)`, then Factory's), else the class it names made: a platform class by the library, an app class thru its `(Context, AttributeSet)` constructor.
unsafe fn create(inflater: i64, parent: i64, name: &str, context: i64, attrs: i64) -> Ret {
    let jname = jstring::from_str(name);
    for (k, cb, args) in [(1usize, abi::ON_CREATE_VIEW_PARENT, [parent, jname, context, attrs]), (2, abi::ON_CREATE_VIEW, [jname, context, attrs, 0])] {
        let f = unsafe { word(inflater, k) };
        if f != 0 {
            if let Some(r) = unsafe { object::call(cb, f, args) } {
                if r.thrown != 0 || r.value != 0 {
                    return r;
                }
            }
        }
    }
    // A name without a package is the platform's: android.view's few, else android.widget's, as Android's PhoneLayoutInflater looks.
    let full = if name.contains('.') {
        String::from(name)
    } else if matches!(name, "View" | "ViewStub" | "SurfaceView" | "TextureView" | "ViewGroup") {
        alloc::format!("android.view.{name}")
    } else if name == "WebView" {
        String::from("android.webkit.WebView")
    } else {
        alloc::format!("android.widget.{name}")
    };
    let class = object::id_named(&full);
    if class == 0 {
        return fail(&alloc::format!("Binary XML: Error inflating class {full} (no such class in the app or the platform's shape)"));
    }
    // An app class: its constructor taking the context and the attributes.
    for (proto, method) in object::ctors_of(class) {
        if unsafe { jstring::to_rust(proto) } == "(Landroid/content/Context;Landroid/util/AttributeSet;)V" {
            let t = object::initialise(class);
            if t != 0 {
                return Ret::throw(t);
            }
            let v = object::alloc(object::instance_size(class));
            unsafe { (v as *mut u64).write(u64::from(class)) };
            object::keep(v);
            let r = object::invoke(method, &[v, context, attrs], true);
            object::let_go(v);
            return if r.thrown != 0 { r } else { Ret::of(v) };
        }
    }
    if object::ctors_of(class).is_empty() && object::extends(class, object::id(abi::VIEW)) {
        // A platform view: made by the library, its attributes read.
        let v = object::new(class);
        unsafe { widget::view_init_attrs(v, context, attrs) };
        return Ret::of(v);
    }
    fail(&alloc::format!("Binary XML: Error inflating class {full} (no constructor taking a Context and an AttributeSet)"))
}

/// A layout inflated by inflater `inflater` into `root`: the tree its elements make, attached to `root` where asked (then `root` is the answer), else the tree's top view with the LayoutParams `root` would give it.
pub unsafe fn inflate_with(inflater: i64, layout: i64, root: i64, attach: bool) -> Ret {
    let Some(doc) = layout_doc(layout) else {
        return Ret::throw(object::throw_named("android.content.res.Resources$NotFoundException", jstring::from_str(&alloc::format!("Resource ID #0x{:x}", layout as u32))));
    };
    let context = unsafe { word(inflater, 0) };
    // Each open element: its view (0 for one that made none), whether its children go into the root (a merge).
    let mut stack: Vec<i64> = Vec::new();
    let mut top = 0i64;
    for k in 0..doc.events.len() {
        match &doc.events[k] {
            Event::Start { name, .. } => {
                let tag = doc.text(*name);
                let parent = stack.iter().rev().find(|&&v| v != 0).copied().unwrap_or(root);
                let attrs = new_attrs(Element { doc: doc.clone(), at: k });
                match tag.as_str() {
                    "merge" => {
                        if root == 0 || !attach {
                            return fail("<merge /> can be used only with a valid ViewGroup root and attachToRoot=true");
                        }
                        stack.push(0);
                        continue;
                    }
                    "include" => {
                        let Some(e) = (unsafe { element(attrs) }) else { continue };
                        let inner = e.by_name("layout").map(|(v, _)| v.data).or_else(|| e.by_id(LAYOUT).map(|v| v.data));
                        let Some(inner) = inner else { return fail("You must specify a layout in the include tag") };
                        let r = unsafe { inflate_with(inflater, i64::from(inner), parent, true) };
                        if r.thrown != 0 {
                            return r;
                        }
                        // An include's own id and layout_ attributes go to the included view: its last child.
                        if let Some(&last) = unsafe { widget::state(parent) }.children.last() {
                            if let Some(id) = e.by_id(ID) {
                                unsafe { widget::state(last) }.id = id.data as i32;
                            }
                        }
                        stack.push(0);
                        continue;
                    }
                    "requestFocus" | "tag" => {
                        stack.push(0);
                        continue;
                    }
                    _ => {}
                }
                let name = if tag == "view" { unsafe { element(attrs) }.and_then(|e| e.by_name("class")).and_then(|(_, r)| r).unwrap_or(tag) } else { tag };
                let r = unsafe { create(inflater, parent, &name, context, attrs) };
                if r.thrown != 0 {
                    return r;
                }
                let v = r.value;
                if v == 0 {
                    return fail(&alloc::format!("Binary XML: Error inflating class {name} (its factory made nothing)"));
                }
                // The view held while its subtree is made (the factories and constructors below may collect).
                object::keep(v);
                if parent != 0 {
                    let lp = match unsafe { object::call(abi::GENERATE_LAYOUT_PARAMS, parent, [attrs, 0, 0, 0]) } {
                        Some(r) if r.thrown != 0 => return r,
                        Some(r) => r.value,
                        None => unsafe { layout_params_from(parent, attrs) }.value,
                    };
                    let is_top = stack.iter().all(|&x| x == 0) && top == 0;
                    if is_top && !attach {
                        unsafe { widget::state(v) }.lp = lp;
                    } else {
                        let t = unsafe { widget::add_view_lp(parent, v, lp) };
                        if t != 0 {
                            return Ret::throw(t);
                        }
                    }
                }
                if top == 0 {
                    top = v;
                }
                stack.push(v);
            }
            Event::End { .. } => {
                if let Some(v) = stack.pop() {
                    if v != 0 {
                        object::let_go(v);
                        if let Some(r) = unsafe { object::call(abi::ON_FINISH_INFLATE, v, [0; 4]) } {
                            if r.thrown != 0 {
                                return r;
                            }
                        }
                    }
                }
            }
        }
    }
    Ret::of(if attach && root != 0 { root } else { top })
}

/// AttributeSet's members on the element: `getAttributeCount()I`, `getAttributeNameResource(I)I`, `getAttributeName(I)…`, `getAttributeValue(Ljava/lang/String;Ljava/lang/String;)…` (the attribute's raw text by its local name), `getAttributeResourceValue(Ljava/lang/String;Ljava/lang/String;I)I`, `getAttributeIntValue(…;…;I)I`, `getAttributeBooleanValue(…;…;Z)Z`, `getIdAttributeResourceValue(I)I`, `getStyleAttribute()I`.
pub unsafe fn attrs_count(this: i64) -> Ret {
    Ret::of(unsafe { element(this) }.map_or(0, |e| e.attrs().len() as i64))
}
pub unsafe fn attrs_name_resource(this: i64, k: i64) -> Ret {
    Ret::of(unsafe { element(this) }.and_then(|e| e.attrs().get(k as usize).map(|a| i64::from(a.id))).unwrap_or(0))
}
pub unsafe fn attrs_name(this: i64, k: i64) -> Ret {
    Ret::of(unsafe { element(this) }.and_then(|e| e.attrs().get(k as usize).map(|a| jstring::from_str(&e.doc.text(a.name)))).unwrap_or(0))
}
/// The attribute of local name `name` on the element.
unsafe fn named(this: i64, name: i64) -> Option<(Value, Option<String>)> {
    let e = unsafe { element(this) }?;
    let n = unsafe { jstring::to_rust(name) };
    e.attrs().iter().find(|a| e.doc.text(a.name) == n).map(|a| (a.value, a.raw.map(|r| e.doc.text(r))))
}
pub unsafe fn attrs_value(this: i64, _ns: i64, name: i64) -> Ret {
    match unsafe { named(this, name) } {
        Some((_, Some(raw))) => Ret::of(jstring::from_str(&raw)),
        Some((v, None)) if v.ty == res::TYPE_REFERENCE => Ret::of(jstring::from_str(&alloc::format!("@{}", v.data))),
        Some((v, None)) => Ret::of(jstring::from_str(&alloc::format!("{}", v.data))),
        None => Ret::of(0),
    }
}
pub unsafe fn attrs_resource_value(this: i64, _ns: i64, name: i64, default: i64) -> Ret {
    match unsafe { named(this, name) } {
        Some((v, _)) if v.ty == res::TYPE_REFERENCE => Ret::of(i64::from(v.data as i32)),
        _ => Ret::of(default),
    }
}
pub unsafe fn attrs_int_value(this: i64, _ns: i64, name: i64, default: i64) -> Ret {
    match unsafe { named(this, name) } {
        Some((v, _)) if matches!(v.ty, res::TYPE_INT_DEC | res::TYPE_INT_HEX | res::TYPE_INT_BOOLEAN) => Ret::of(i64::from(v.data as i32)),
        _ => Ret::of(default),
    }
}
pub unsafe fn attrs_boolean_value(this: i64, _ns: i64, name: i64, default: i64) -> Ret {
    match unsafe { named(this, name) } {
        Some((v, _)) if v.ty == res::TYPE_INT_BOOLEAN => Ret::of((v.data != 0) as i64),
        _ => Ret::of(default),
    }
}
pub unsafe fn attrs_id_value(this: i64, default: i64) -> Ret {
    Ret::of(unsafe { element(this) }.and_then(|e| e.by_id(ID)).map_or(default, |v| i64::from(v.data as i32)))
}
pub unsafe fn attrs_style(this: i64) -> Ret {
    Ret::of(unsafe { element(this) }.and_then(|e| e.by_name("style")).map_or(0, |(v, _)| i64::from(v.data as i32)))
}

/// `Context.obtainStyledAttributes(Landroid/util/AttributeSet;[III)…`, `obtainStyledAttributes(…;[I)…`, `Theme.obtainStyledAttributes(…;[III)…`: each attribute from the element, then its `style`, then the style the theme's `defStyleAttr` names, then `defStyleRes`, then the theme (Android's order), into a TypedArray of the context's theme.
pub unsafe fn context_obtain(this: i64, set: i64, attrs: i64, def_attr: i64, def_res: i64) -> Ret {
    let theme = unsafe { crate::app::get_theme(this) };
    if theme.thrown != 0 {
        return theme;
    }
    unsafe { theme_obtain(theme.value, set, attrs, def_attr, def_res) }
}
pub unsafe fn context_obtain_set(this: i64, set: i64, attrs: i64) -> Ret {
    unsafe { context_obtain(this, set, attrs, 0, 0) }
}
pub unsafe fn context_obtain_plain(this: i64, attrs: i64) -> Ret {
    let theme = unsafe { crate::app::get_theme(this) };
    if theme.thrown != 0 {
        return theme;
    }
    unsafe { resources::theme_obtain(theme.value, attrs) }
}
pub unsafe fn theme_obtain(theme: i64, set: i64, attrs: i64, def_attr: i64, def_res: i64) -> Ret {
    if attrs == 0 {
        return Ret::throw(object::throw(abi::NULL_POINTER));
    }
    let n = unsafe { word(attrs, 0) } as usize;
    let ids: Vec<u32> = (0..n).map(|k| unsafe { ((attrs as *const u8).add(16 + 4 * k) as *const u32).read() }).collect();
    let e = if set == 0 { None } else { unsafe { element(set) } };
    let style = e.and_then(|e| e.by_name("style")).map(|(v, _)| v.data).unwrap_or(0);
    let def_style = if def_attr != 0 { resources::theme_value(theme, def_attr as u32).filter(|v| v.ty == res::TYPE_REFERENCE).map(|v| v.data).unwrap_or(0) } else { 0 };
    let mut strings: Vec<i64> = Vec::new();
    let mut vals: Vec<Option<Value>> = Vec::with_capacity(n);
    for &id in &ids {
        let from_xml = e.and_then(|e| e.attrs().iter().find(|a| a.id == id).map(|a| (a.value, a.raw)));
        let v = match from_xml {
            // A string written in the layout: its text from the layout's own strings, kept beside the values.
            Some((v, raw)) if v.ty == res::TYPE_STRING || (v.ty == res::TYPE_NULL && raw.is_some()) => {
                let text = e.map(|e| e.doc.text(raw.unwrap_or(v.data))).unwrap_or_default();
                strings.push(jstring::from_str(&text));
                Some(Value { ty: resources::TYPE_JAVA_STRING, data: (strings.len() - 1) as u32 })
            }
            Some((v, _)) => Some(v),
            None => [style, def_style, def_res as u32].into_iter().filter(|&s| s != 0).find_map(|s| resources::style_item(s, id)).or_else(|| resources::theme_value(theme, id)),
        };
        vals.push(v);
    }
    Ret::of(resources::typed_array(theme, vals, strings))
}
