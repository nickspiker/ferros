//! The view tree (docs/APK.md "Views"): each view's state, `ViewGroup`'s children and `LayoutParams`, `MeasureSpec`, the measure, layout and draw passes with the app's overrides run first (the library dispatch's callbacks) and the platform's own where a class keeps them, `FrameLayout`'s and `LinearLayout`'s own algorithms, `ViewTreeObserver`, and the `Window` with its decor and content frame.
//!
//! A view's area keeps view.rs's words (its context, its dirty box) and word 6, its `ViewState` (a Rust box, traced and freed by the collector); a LayoutParams' area its eight numbers (width, height, the four margins, its gravity, its weight's bits).
//! The passes are Android's: `measure` runs the class's `onMeasure`, `layout` sets the frame (`onSizeChanged` where the size changed) and runs `onLayout`, `draw` draws the background, runs `onDraw`, then `dispatchDraw` (each child translated to its place).
//! Not yet: clipping (a child draws whole past its parent), scrolling, the foreground, animations, transformations other than translation, accessibility.

use crate::object::{self, set_word, word};
use crate::{Ret, RetF, abi, jstring};
use alloc::boxed::Box;
use alloc::vec::Vec;

/// The view area's word holding its `ViewState`.
const STATE: usize = 6;

/// A view's state beyond view.rs's words.
#[derive(Default)]
pub struct ViewState {
    pub parent: i64,
    pub children: Vec<i64>,
    pub lp: i64,
    pub frame: [i32; 4],
    pub measured: [i32; 2],
    pub padding: [i32; 4],
    pub visibility: i32,
    pub id: i32,
    pub tag: i64,
    pub tags: Vec<(i32, i64)>,
    pub background: i64,
    pub background_colour: Option<u32>,
    pub enabled: bool,
    pub clickable: bool,
    pub selected: bool,
    pub alpha: f32,
    pub elevation: f32,
    pub translation: [f32; 2],
    pub min: [i32; 2],
    pub on_click: i64,
    pub on_long_click: i64,
    pub on_touch: i64,
    pub layout_requested: bool,
    pub attached: bool,
    pub content_description: i64,
    pub observer: i64,
    pub orientation: i32,
    pub gravity: i32,
    pub layout_direction: i32,
    pub attach_listeners: Vec<i64>,
    /// A TextView's own state (text.rs), made at its first use.
    pub text: Option<Box<crate::text::TextState>>,
}

impl ViewState {
    fn new() -> ViewState {
        ViewState { enabled: true, alpha: 1., layout_requested: true, ..ViewState::default() }
    }
    /// Every reference the state holds, for the collector.
    pub fn refs(&self, mut f: impl FnMut(i64)) {
        for r in [self.parent, self.lp, self.tag, self.background, self.on_click, self.on_long_click, self.on_touch, self.content_description, self.observer] {
            f(r);
        }
        for &c in &self.children {
            f(c);
        }
        for &(_, t) in &self.tags {
            f(t);
        }
        for &l in &self.attach_listeners {
            f(l);
        }
    }
}

/// A view's state, made at first use.
///
/// # Safety
/// `view` is a View (or below).
pub unsafe fn state<'a>(view: i64) -> &'a mut ViewState {
    let p = unsafe { word(view, STATE) } as *mut ViewState;
    if p.is_null() {
        let b = Box::into_raw(Box::new(ViewState::new()));
        unsafe { set_word(view, STATE, b as i64) };
        return unsafe { &mut *b };
    }
    unsafe { &mut *p }
}

/// A view's state, if it has one (the collector's read: never made by it).
///
/// # Safety
/// As `state`.
pub unsafe fn state_if<'a>(view: i64) -> Option<&'a ViewState> {
    let p = unsafe { word(view, STATE) } as *const ViewState;
    if p.is_null() { None } else { Some(unsafe { &*p }) }
}

/// A dead view's state freed (the collector's finaliser).
///
/// # Safety
/// `view` is a dead View.
pub unsafe fn free_state(view: i64) {
    let p = unsafe { word(view, STATE) } as *mut ViewState;
    if !p.is_null() {
        drop(unsafe { Box::from_raw(p) });
        unsafe { set_word(view, STATE, 0) };
    }
}

/// Android's View constants.
pub const VISIBLE: i32 = 0;
pub const INVISIBLE: i32 = 4;
pub const GONE: i32 = 8;
const MATCH_PARENT: i32 = -1;
const WRAP_CONTENT: i32 = -2;
/// MeasureSpec's modes (the top two bits) and its size's mask.
const UNSPECIFIED: i32 = 0;
const EXACTLY: i32 = 1 << 30;
const AT_MOST: i32 = 2 << 30;
const MODE_MASK: i32 = 3 << 30;
/// The measured state's "too small" bit (MEASURED_STATE_TOO_SMALL), above a measured size's.
const TOO_SMALL: i32 = 0x0100_0000;
const SIZE_MASK: i32 = 0x00FF_FFFF;
/// Gravity's bits (android.view.Gravity): the horizontal and vertical axes.
const CENTER_HORIZONTAL: i32 = 0x01;
const LEFT: i32 = 0x03;
const RIGHT: i32 = 0x05;
const CENTER_VERTICAL: i32 = 0x10;
const TOP: i32 = 0x30;
const BOTTOM: i32 = 0x50;
const HORIZONTAL_MASK: i32 = 0x07;
const VERTICAL_MASK: i32 = 0x70;
/// RELATIVE_LAYOUT_DIRECTION: START and END are LEFT and RIGHT with it; left to right here.
const RELATIVE: i32 = 0x0080_0000;

/// `MeasureSpec.makeMeasureSpec(II)I`, `getMode(I)I`, `getSize(I)I`.
pub fn make_measure_spec(size: i64, mode: i64) -> Ret {
    Ret::of(i64::from((size as i32 & !MODE_MASK) | (mode as i32 & MODE_MASK)))
}
pub fn spec_mode(spec: i64) -> Ret {
    Ret::of(i64::from(spec as i32 & MODE_MASK))
}
pub fn spec_size(spec: i64) -> Ret {
    Ret::of(i64::from(spec as i32 & !MODE_MASK))
}
fn mode(spec: i32) -> i32 {
    spec & MODE_MASK
}
fn size(spec: i32) -> i32 {
    spec & !MODE_MASK
}
fn spec(size: i32, mode: i32) -> i32 {
    (size & !MODE_MASK) | mode
}

/// `View.getDefaultSize(II)I`: the spec's size where it fixes or bounds one, else the view's own.
pub fn default_size(own: i64, spec: i64) -> Ret {
    let s = spec as i32;
    Ret::of(i64::from(match mode(s) {
        UNSPECIFIED => own as i32,
        _ => size(s),
    }))
}
/// `View.resolveSizeAndState(III)I`: the size within the spec, with the too-small bit where the spec cut it, Android's rule.
pub fn resolve_size_and_state(own: i64, spec: i64, child_state: i64) -> Ret {
    let (own, s) = (own as i32, spec as i32);
    let r = match mode(s) {
        AT_MOST if size(s) < own => size(s) | TOO_SMALL,
        AT_MOST => own,
        EXACTLY => size(s),
        _ => own,
    };
    Ret::of(i64::from(r | (child_state as i32 & !SIZE_MASK)))
}
/// `View.resolveSize(II)I`.
pub fn resolve_size(own: i64, spec: i64) -> Ret {
    Ret::of(resolve_size_and_state(own, spec, 0).value & i64::from(SIZE_MASK))
}
/// `ViewGroup.getChildMeasureSpec(III)I`: the spec a child gets from its parent's, the padding used, and its own dimension (a size, MATCH_PARENT or WRAP_CONTENT), Android's table.
pub fn child_measure_spec(parent: i64, padding: i64, dimension: i64) -> Ret {
    let (p, pad, dim) = (parent as i32, padding as i32, dimension as i32);
    let room = (size(p) - pad).max(0);
    let r = match (mode(p), dim) {
        (_, d) if d >= 0 => spec(d, EXACTLY),
        (EXACTLY, MATCH_PARENT) => spec(room, EXACTLY),
        (EXACTLY, _) | (AT_MOST, _) => spec(room, AT_MOST),
        _ => spec(0, UNSPECIFIED),
    };
    Ret::of(i64::from(r))
}

/// The library class a view is of, for the platform's own behaviour where the app keeps it: the nearest of TextView, LinearLayout, FrameLayout, ViewGroup, View up its chain.
fn class_kind(view: i64) -> usize {
    let c = unsafe { object::class_of(view) };
    [abi::TEXT_VIEW, abi::LINEAR_LAYOUT, abi::FRAME_LAYOUT, abi::VIEW_GROUP].into_iter().find(|&k| object::extends(c, object::id(k))).unwrap_or(abi::VIEW)
}

/// Whether a library kind (gc.rs's) is a view's.
pub fn is_view_kind(k: usize) -> bool {
    matches!(k, abi::VIEW | abi::VIEW_GROUP | abi::FRAME_LAYOUT | abi::LINEAR_LAYOUT | abi::TEXT_VIEW)
}

/// `View.<init>(Landroid/content/Context;Landroid/util/AttributeSet;)V` and the three- and four-argument forms: view.rs's `<init>`, then the attributes the inflater gave (inflate.rs reads the ones every view has).
pub unsafe fn view_init_attrs(this: i64, context: i64, attrs: i64) -> i64 {
    unsafe { crate::view::view_init(this, context) };
    unsafe { state(this) };
    if attrs != 0 {
        unsafe { crate::inflate::apply_view_attrs(this, attrs) };
    }
    0
}
pub unsafe fn view_init_attrs_style(this: i64, context: i64, attrs: i64, _style: i64) -> i64 {
    unsafe { view_init_attrs(this, context, attrs) }
}
pub unsafe fn view_init_attrs_style_res(this: i64, context: i64, attrs: i64, _style: i64, _res: i64) -> i64 {
    unsafe { view_init_attrs(this, context, attrs) }
}

/// `View.getContext()`, `getId()`, `setId(I)`, `getTag()`, `setTag(Object)`, `getTag(I)`, `setTag(I, Object)`.
pub unsafe fn get_context(this: i64) -> Ret {
    Ret::of(unsafe { crate::view::context(this) })
}
pub unsafe fn get_id(this: i64) -> Ret {
    Ret::of(i64::from(unsafe { state(this) }.id))
}
pub unsafe fn set_id(this: i64, id: i64) -> i64 {
    unsafe { state(this) }.id = id as i32;
    0
}
pub unsafe fn get_tag(this: i64) -> Ret {
    Ret::of(unsafe { state(this) }.tag)
}
pub unsafe fn set_tag(this: i64, tag: i64) -> i64 {
    unsafe { state(this) }.tag = tag;
    0
}
pub unsafe fn get_tag_keyed(this: i64, key: i64) -> Ret {
    Ret::of(unsafe { state(this) }.tags.iter().find(|(k, _)| *k == key as i32).map_or(0, |&(_, v)| v))
}
/// Android's rule: a key that is no resource id (its package byte 0) is refused with IllegalArgumentException.
pub unsafe fn set_tag_keyed(this: i64, key: i64, tag: i64) -> i64 {
    if (key as u32) >> 24 < 2 {
        return object::throw_named("java.lang.IllegalArgumentException", jstring::from_str("The key must be an application-specific resource id."));
    }
    let tags = &mut unsafe { state(this) }.tags;
    match tags.iter_mut().find(|(k, _)| *k == key as i32) {
        Some(e) => e.1 = tag,
        None => tags.push((key as i32, tag)),
    }
    0
}
/// `View.getVisibility()I`, `setVisibility(I)V` (a change asks for a layout, as Android's).
pub unsafe fn get_visibility(this: i64) -> Ret {
    Ret::of(i64::from(unsafe { state(this) }.visibility))
}
pub unsafe fn set_visibility(this: i64, v: i64) -> i64 {
    let s = unsafe { state(this) };
    if s.visibility != v as i32 {
        s.visibility = v as i32;
        unsafe { request_layout(this) };
    }
    0
}
/// `View.getParent()Landroid/view/ViewParent;`, `getRootView()`.
pub unsafe fn get_parent(this: i64) -> Ret {
    Ret::of(unsafe { state(this) }.parent)
}
pub unsafe fn root_of(view: i64) -> i64 {
    let mut v = view;
    // Each step goes to a parent, and a view is added to one parent at a time (addView refuses a view that has one), so the chain ends.
    loop {
        let p = unsafe { state(v) }.parent;
        if p == 0 {
            return v;
        }
        v = p;
    }
}
pub unsafe fn get_root_view(this: i64) -> Ret {
    Ret::of(unsafe { root_of(this) })
}
/// `View.getLayoutParams()`, `setLayoutParams(LayoutParams)` (a layout asked for).
pub unsafe fn get_layout_params(this: i64) -> Ret {
    Ret::of(unsafe { state(this) }.lp)
}
pub unsafe fn set_layout_params(this: i64, lp: i64) -> i64 {
    if lp == 0 {
        return object::throw_named("java.lang.NullPointerException", jstring::from_str("Layout parameters cannot be null"));
    }
    unsafe { state(this) }.lp = lp;
    unsafe { request_layout(this) };
    0
}
/// `View.getPaddingLeft()I` and the rest, `setPadding(IIII)V`, `setPaddingRelative(IIII)V` (start and end are left and right: left to right).
pub unsafe fn padding_left(this: i64) -> Ret {
    Ret::of(i64::from(unsafe { state(this) }.padding[0]))
}
pub unsafe fn padding_top(this: i64) -> Ret {
    Ret::of(i64::from(unsafe { state(this) }.padding[1]))
}
pub unsafe fn padding_right(this: i64) -> Ret {
    Ret::of(i64::from(unsafe { state(this) }.padding[2]))
}
pub unsafe fn padding_bottom(this: i64) -> Ret {
    Ret::of(i64::from(unsafe { state(this) }.padding[3]))
}
pub unsafe fn set_padding(this: i64, l: i64, t: i64, r: i64, b: i64) -> i64 {
    unsafe { state(this) }.padding = [l as i32, t as i32, r as i32, b as i32];
    unsafe { request_layout(this) };
    0
}
/// `View.getLeft()I` and the frame's other edges, `getWidth()I`, `getHeight()I`, `getMeasuredWidth()I`, `getMeasuredHeight()I` (without the state bits), `getMeasuredWidthAndState()I`, `getMeasuredState()I`.
pub unsafe fn get_left(this: i64) -> Ret {
    Ret::of(i64::from(unsafe { state(this) }.frame[0]))
}
pub unsafe fn get_top(this: i64) -> Ret {
    Ret::of(i64::from(unsafe { state(this) }.frame[1]))
}
pub unsafe fn get_right(this: i64) -> Ret {
    Ret::of(i64::from(unsafe { state(this) }.frame[2]))
}
pub unsafe fn get_bottom(this: i64) -> Ret {
    Ret::of(i64::from(unsafe { state(this) }.frame[3]))
}
pub unsafe fn get_width(this: i64) -> Ret {
    let f = unsafe { state(this) }.frame;
    Ret::of(i64::from(f[2] - f[0]))
}
pub unsafe fn get_height(this: i64) -> Ret {
    let f = unsafe { state(this) }.frame;
    Ret::of(i64::from(f[3] - f[1]))
}
pub unsafe fn get_measured_width(this: i64) -> Ret {
    Ret::of(i64::from(unsafe { state(this) }.measured[0] & SIZE_MASK))
}
pub unsafe fn get_measured_height(this: i64) -> Ret {
    Ret::of(i64::from(unsafe { state(this) }.measured[1] & SIZE_MASK))
}
pub unsafe fn get_measured_width_and_state(this: i64) -> Ret {
    Ret::of(i64::from(unsafe { state(this) }.measured[0]))
}
pub unsafe fn get_measured_height_and_state(this: i64) -> Ret {
    Ret::of(i64::from(unsafe { state(this) }.measured[1]))
}
pub unsafe fn get_measured_state(this: i64) -> Ret {
    let m = unsafe { state(this) }.measured;
    Ret::of(i64::from((m[0] & !SIZE_MASK) | ((m[1] >> 16) & (!SIZE_MASK >> 16))))
}
/// `View.setMeasuredDimension(II)V`.
pub unsafe fn set_measured_dimension(this: i64, w: i64, h: i64) -> i64 {
    unsafe { state(this) }.measured = [w as i32, h as i32];
    0
}
/// `View.getSuggestedMinimumWidth()I`, `getSuggestedMinimumHeight()I`, `setMinimumWidth(I)V`, `setMinimumHeight(I)V`.
pub unsafe fn suggested_min_width(this: i64) -> Ret {
    Ret::of(i64::from(unsafe { state(this) }.min[0]))
}
pub unsafe fn suggested_min_height(this: i64) -> Ret {
    Ret::of(i64::from(unsafe { state(this) }.min[1]))
}
pub unsafe fn set_min_width(this: i64, w: i64) -> i64 {
    unsafe { state(this) }.min[0] = w as i32;
    0
}
pub unsafe fn set_min_height(this: i64, h: i64) -> i64 {
    unsafe { state(this) }.min[1] = h as i32;
    0
}

/// Whether the host must measure and lay the tree out again (some view asked, `requestLayout`).
static mut LAYOUT_NEEDED: bool = true;
/// Take the request: true where a layout was asked since the last.
pub fn take_layout_needed() -> bool {
    unsafe { core::mem::replace(&mut *core::ptr::addr_of_mut!(LAYOUT_NEEDED), false) }
}
/// `View.requestLayout()V` (and `forceLayout()V`): this view and the tree laid out again at the host's next pass.
pub unsafe fn request_layout(this: i64) -> i64 {
    unsafe { state(this) }.layout_requested = true;
    unsafe { LAYOUT_NEEDED = true };
    0
}
pub unsafe fn is_layout_requested(this: i64) -> Ret {
    Ret::of(unsafe { state(this) }.layout_requested as i64)
}

/// `View.measure(II)V`: the class's `onMeasure` (the app's override, else the platform's own for its class).
pub unsafe fn measure(this: i64, w: i64, h: i64) -> i64 {
    let r = unsafe { object::call(abi::ON_MEASURE, this, [w, h, 0, 0]) };
    match r {
        Some(r) => r.thrown,
        None => unsafe { on_measure_own(this, w as i32, h as i32) },
    }
}
/// The platform's own `onMeasure` for the view's class.
unsafe fn on_measure_own(this: i64, w: i32, h: i32) -> i64 {
    match class_kind(this) {
        abi::TEXT_VIEW => unsafe { crate::text::on_measure(this, i64::from(w), i64::from(h)) },
        abi::LINEAR_LAYOUT => unsafe { linear_on_measure(this, i64::from(w), i64::from(h)) },
        abi::FRAME_LAYOUT => unsafe { frame_on_measure(this, i64::from(w), i64::from(h)) },
        _ => unsafe { view_on_measure(this, i64::from(w), i64::from(h)) },
    }
}
/// `View.onMeasure(II)V`: the suggested minimum within the specs (`getDefaultSize`).
pub unsafe fn view_on_measure(this: i64, w: i64, h: i64) -> i64 {
    let s = unsafe { state(this) };
    let (mw, mh) = (default_size(i64::from(s.min[0]), w).value, default_size(i64::from(s.min[1]), h).value);
    unsafe { set_measured_dimension(this, mw, mh) }
}

/// A child's LayoutParams' eight numbers (abi.rs `LAYOUT_PARAMS`' area: width, height, margins left, top, right, bottom, gravity, weight's bits); a child with none has the defaults (WRAP_CONTENT both, no margins).
unsafe fn lp_of(child: i64) -> [i32; 8] {
    let lp = unsafe { state(child) }.lp;
    if lp == 0 {
        return [WRAP_CONTENT, WRAP_CONTENT, 0, 0, 0, 0, -1, 0];
    }
    core::array::from_fn(|k| unsafe { word(lp, k) } as i32)
}

/// `ViewGroup.measureChildWithMargins(Landroid/view/View;IIII)V`, `measureChild(Landroid/view/View;II)V`.
pub unsafe fn measure_child_with_margins(this: i64, child: i64, w: i64, used_w: i64, h: i64, used_h: i64) -> i64 {
    let p = unsafe { state(this) }.padding;
    let l = unsafe { lp_of(child) };
    let cw = child_measure_spec(w, i64::from(p[0] + p[2] + l[2] + l[4]) + used_w, i64::from(l[0])).value;
    let ch = child_measure_spec(h, i64::from(p[1] + p[3] + l[3] + l[5]) + used_h, i64::from(l[1])).value;
    unsafe { measure(child, cw, ch) }
}
pub unsafe fn measure_child(this: i64, child: i64, w: i64, h: i64) -> i64 {
    let p = unsafe { state(this) }.padding;
    let l = unsafe { lp_of(child) };
    let cw = child_measure_spec(w, i64::from(p[0] + p[2]), i64::from(l[0])).value;
    let ch = child_measure_spec(h, i64::from(p[1] + p[3]), i64::from(l[1])).value;
    unsafe { measure(child, cw, ch) }
}

/// `FrameLayout.onMeasure(II)V`: each child measured with its margins, the frame as big as its biggest child and its padding (within its specs), then the children that match the parent measured again to the frame's size where the frame was not fixed both ways, Android's algorithm.
pub unsafe fn frame_on_measure(this: i64, w: i64, h: i64) -> i64 {
    let children = unsafe { state(this) }.children.clone();
    let p = unsafe { state(this) }.padding;
    let (mut max_w, mut max_h, mut child_state) = (0i32, 0i32, 0i32);
    let not_exact = mode(w as i32) != EXACTLY || mode(h as i32) != EXACTLY;
    let mut matching = Vec::new();
    for &c in &children {
        if unsafe { state(c) }.visibility == GONE {
            continue;
        }
        let t = unsafe { measure_child_with_margins(this, c, w, 0, h, 0) };
        if t != 0 {
            return t;
        }
        let l = unsafe { lp_of(c) };
        let m = unsafe { state(c) }.measured;
        max_w = max_w.max((m[0] & SIZE_MASK) + l[2] + l[4]);
        max_h = max_h.max((m[1] & SIZE_MASK) + l[3] + l[5]);
        child_state |= (m[0] & !SIZE_MASK) | ((m[1] >> 16) & (!SIZE_MASK >> 16));
        if not_exact && (l[0] == MATCH_PARENT || l[1] == MATCH_PARENT) {
            matching.push(c);
        }
    }
    let min = unsafe { state(this) }.min;
    max_w = (max_w + p[0] + p[2]).max(min[0]);
    max_h = (max_h + p[1] + p[3]).max(min[1]);
    let mw = resolve_size_and_state(i64::from(max_w), w, i64::from(child_state)).value;
    let mh = resolve_size_and_state(i64::from(max_h), h, i64::from(child_state << 16)).value;
    unsafe { set_measured_dimension(this, mw, mh) };
    if matching.len() > 1 {
        let (fw, fh) = ((mw as i32) & SIZE_MASK, (mh as i32) & SIZE_MASK);
        for c in matching {
            let l = unsafe { lp_of(c) };
            let cw = if l[0] == MATCH_PARENT { spec((fw - p[0] - p[2] - l[2] - l[4]).max(0), EXACTLY) } else { child_measure_spec(w, i64::from(p[0] + p[2] + l[2] + l[4]), i64::from(l[0])).value as i32 };
            let ch = if l[1] == MATCH_PARENT { spec((fh - p[1] - p[3] - l[3] - l[5]).max(0), EXACTLY) } else { child_measure_spec(h, i64::from(p[1] + p[3] + l[3] + l[5]), i64::from(l[1])).value as i32 };
            let t = unsafe { measure(c, i64::from(cw), i64::from(ch)) };
            if t != 0 {
                return t;
            }
        }
    }
    0
}

/// A box of `size` placed in [start, end) by the gravity's axis bits (`centre`, `after`; anything else is the start), with the margins on each side.
fn place(start: i32, end: i32, size: i32, gravity: i32, centre: i32, after: i32, m0: i32, m1: i32) -> i32 {
    if gravity == after {
        end - size - m1
    } else if gravity == centre {
        start + (end - start - size) / 2 + m0 - m1
    } else {
        start + m0
    }
}

/// `FrameLayout.onLayout(ZIIII)V`: each child where its gravity puts it inside the padding (top and start without one).
pub unsafe fn frame_on_layout(this: i64, _changed: i64, l: i64, t: i64, r: i64, b: i64) -> i64 {
    let p = unsafe { state(this) }.padding;
    let (pl, pt, pr, pb) = (p[0], p[1], (r - l) as i32 - p[2], (b - t) as i32 - p[3]);
    for c in unsafe { state(this) }.children.clone() {
        if unsafe { state(c) }.visibility == GONE {
            continue;
        }
        let lp = unsafe { lp_of(c) };
        let m = unsafe { state(c) }.measured;
        let (cw, ch) = (m[0] & SIZE_MASK, m[1] & SIZE_MASK);
        let g = if lp[6] == -1 { TOP | LEFT } else { lp[6] & !RELATIVE };
        let x = place(pl, pr, cw, g & HORIZONTAL_MASK, CENTER_HORIZONTAL, RIGHT, lp[2], lp[4]);
        let y = place(pt, pb, ch, g & VERTICAL_MASK, CENTER_VERTICAL, BOTTOM, lp[3], lp[5]);
        let th = unsafe { layout(c, i64::from(x), i64::from(y), i64::from(x + cw), i64::from(y + ch)) };
        if th != 0 {
            return th;
        }
    }
    0
}

/// `LinearLayout.setOrientation(I)V`, `getOrientation()I` (0 horizontal, 1 vertical), `setGravity(I)V`.
pub unsafe fn set_orientation(this: i64, o: i64) -> i64 {
    unsafe { state(this) }.orientation = o as i32;
    unsafe { request_layout(this) }
}
pub unsafe fn get_orientation(this: i64) -> Ret {
    Ret::of(i64::from(unsafe { state(this) }.orientation))
}
pub unsafe fn set_gravity(this: i64, g: i64) -> i64 {
    unsafe { state(this) }.gravity = g as i32;
    unsafe { request_layout(this) }
}

/// `LinearLayout.onMeasure(II)V`: the children along its orientation, each measured with the room the ones before left, then the room left shared by weight among the children that have one, Android's algorithm in its plain form (no baseline alignment, no dividers).
pub unsafe fn linear_on_measure(this: i64, w: i64, h: i64) -> i64 {
    let vertical = unsafe { state(this) }.orientation == 1;
    let (along, across) = if vertical { (h as i32, w as i32) } else { (w as i32, h as i32) };
    let p = unsafe { state(this) }.padding;
    let (pad_along, pad_across) = if vertical { (p[1] + p[3], p[0] + p[2]) } else { (p[0] + p[2], p[1] + p[3]) };
    let children = unsafe { state(this) }.children.clone();
    let (mut total, mut widest, mut weights, mut child_state) = (0i32, 0i32, 0f32, 0i32);
    let pick = |m: [i32; 2], v: bool| if v { (m[1] & SIZE_MASK, m[0] & SIZE_MASK) } else { (m[0] & SIZE_MASK, m[1] & SIZE_MASK) };
    for &c in &children {
        if unsafe { state(c) }.visibility == GONE {
            continue;
        }
        let l = unsafe { lp_of(c) };
        let weight = f32::from_bits(l[7] as u32);
        let (m0, m1) = if vertical { (l[3], l[5]) } else { (l[2], l[4]) };
        let dim = if vertical { l[1] } else { l[0] };
        weights += weight;
        // A weighted child of no size where the length is fixed waits for the share of the room left.
        if mode(along) == EXACTLY && dim == 0 && weight > 0. {
            total += m0 + m1;
            continue;
        }
        let t = if vertical { unsafe { measure_child_with_margins(this, c, w, 0, h, i64::from(total)) } } else { unsafe { measure_child_with_margins(this, c, w, i64::from(total), h, 0) } };
        if t != 0 {
            return t;
        }
        let (a, x) = pick(unsafe { state(c) }.measured, vertical);
        let (x0, x1) = if vertical { (l[2], l[4]) } else { (l[3], l[5]) };
        total += a + m0 + m1;
        widest = widest.max(x + x0 + x1);
        child_state |= unsafe { state(c) }.measured[0] & !SIZE_MASK;
    }
    total += pad_along;
    let own_along = resolve_size_and_state(i64::from(total.max(0)), i64::from(along), 0).value as i32 & SIZE_MASK;
    let left = own_along - total;
    if weights > 0. && left != 0 {
        let mut share_left = left;
        let mut weight_left = weights;
        let mut total2 = 0;
        for &c in &children {
            if unsafe { state(c) }.visibility == GONE {
                continue;
            }
            let l = unsafe { lp_of(c) };
            let weight = f32::from_bits(l[7] as u32);
            let (m0, m1) = if vertical { (l[3], l[5]) } else { (l[2], l[4]) };
            if weight > 0. {
                let share = ((share_left as f32) * weight / weight_left) as i32;
                share_left -= share;
                weight_left -= weight;
                let (a, _) = pick(unsafe { state(c) }.measured, vertical);
                let dim = if vertical { l[1] } else { l[0] };
                let base = if dim == 0 && mode(along) == EXACTLY { 0 } else { a };
                let child_along = spec((base + share).max(0), EXACTLY);
                let (x0, x1) = if vertical { (l[2], l[4]) } else { (l[3], l[5]) };
                let child_across = child_measure_spec(i64::from(across), i64::from(pad_across + x0 + x1), i64::from(if vertical { l[0] } else { l[1] })).value as i32;
                let t = if vertical { unsafe { measure(c, i64::from(child_across), i64::from(child_along)) } } else { unsafe { measure(c, i64::from(child_along), i64::from(child_across)) } };
                if t != 0 {
                    return t;
                }
            }
            let (a, x) = pick(unsafe { state(c) }.measured, vertical);
            let (x0, x1) = if vertical { (l[2], l[4]) } else { (l[3], l[5]) };
            total2 += a + m0 + m1;
            widest = widest.max(x + x0 + x1);
        }
        total = total2 + pad_along;
    }
    let min = unsafe { state(this) }.min;
    let (min_along, min_across) = if vertical { (min[1], min[0]) } else { (min[0], min[1]) };
    let a = resolve_size_and_state(i64::from(total.max(min_along)), i64::from(along), 0).value;
    let x = resolve_size_and_state(i64::from((widest + pad_across).max(min_across)), i64::from(across), i64::from(child_state)).value;
    if vertical { unsafe { set_measured_dimension(this, x, a) } } else { unsafe { set_measured_dimension(this, a, x) } }
}

/// `LinearLayout.onLayout(ZIIII)V`: the children one after another along its orientation from its start (its gravity's start, centre or end for the whole run), each placed across by its own gravity or the layout's.
pub unsafe fn linear_on_layout(this: i64, _changed: i64, l: i64, t: i64, r: i64, b: i64) -> i64 {
    let s = unsafe { state(this) };
    let (vertical, gravity, p) = (s.orientation == 1, s.gravity, s.padding);
    let children = s.children.clone();
    let (w, h) = ((r - l) as i32, (b - t) as i32);
    // The run's length, for a centred or end gravity along.
    let mut run = 0;
    for &c in &children {
        if unsafe { state(c) }.visibility != GONE {
            let lp = unsafe { lp_of(c) };
            let m = unsafe { state(c) }.measured;
            run += if vertical { (m[1] & SIZE_MASK) + lp[3] + lp[5] } else { (m[0] & SIZE_MASK) + lp[2] + lp[4] };
        }
    }
    let (g_along, room) = if vertical { (gravity & VERTICAL_MASK, h - p[1] - p[3]) } else { (gravity & HORIZONTAL_MASK, w - p[0] - p[2]) };
    let mut at = if vertical { p[1] } else { p[0] }
        + if (vertical && g_along == BOTTOM) || (!vertical && g_along == RIGHT) {
            room - run
        } else if (vertical && g_along == CENTER_VERTICAL) || (!vertical && g_along == CENTER_HORIZONTAL) {
            (room - run) / 2
        } else {
            0
        };
    for c in children {
        if unsafe { state(c) }.visibility == GONE {
            continue;
        }
        let lp = unsafe { lp_of(c) };
        let m = unsafe { state(c) }.measured;
        let (cw, ch) = (m[0] & SIZE_MASK, m[1] & SIZE_MASK);
        let g = if lp[6] == -1 { gravity } else { lp[6] } & !RELATIVE;
        let (x, y) = if vertical {
            at += lp[3];
            let x = place(p[0], w - p[2], cw, g & HORIZONTAL_MASK, CENTER_HORIZONTAL, RIGHT, lp[2], lp[4]);
            (x, at)
        } else {
            at += lp[2];
            let y = place(p[1], h - p[3], ch, g & VERTICAL_MASK, CENTER_VERTICAL, BOTTOM, lp[3], lp[5]);
            (at, y)
        };
        let th = unsafe { layout(c, i64::from(x), i64::from(y), i64::from(x + cw), i64::from(y + ch)) };
        if th != 0 {
            return th;
        }
        at += if vertical { ch + lp[5] } else { cw + lp[4] };
    }
    0
}

/// `View.layout(IIII)V`: the frame set (`onSizeChanged` where the size changed), then the class's `onLayout`.
pub unsafe fn layout(this: i64, l: i64, t: i64, r: i64, b: i64) -> i64 {
    let s = unsafe { state(this) };
    let old = s.frame;
    let new = [l as i32, t as i32, r as i32, b as i32];
    let changed = old != new;
    s.frame = new;
    s.layout_requested = false;
    let (ow, oh, nw, nh) = (old[2] - old[0], old[3] - old[1], new[2] - new[0], new[3] - new[1]);
    if (ow, oh) != (nw, nh) {
        if let Some(r) = unsafe { object::call(abi::ON_SIZE_CHANGED, this, [i64::from(nw), i64::from(nh), i64::from(ow), i64::from(oh)]) } {
            if r.thrown != 0 {
                return r.thrown;
            }
        }
    }
    match unsafe { object::call6(abi::ON_LAYOUT, this, [changed as i64, l, t, r, b, 0]) } {
        Some(r) => r.thrown,
        None => unsafe { on_layout_own(this, changed as i64, l, t, r, b) },
    }
}
unsafe fn on_layout_own(this: i64, changed: i64, l: i64, t: i64, r: i64, b: i64) -> i64 {
    match class_kind(this) {
        abi::LINEAR_LAYOUT => unsafe { linear_on_layout(this, changed, l, t, r, b) },
        abi::FRAME_LAYOUT => unsafe { frame_on_layout(this, changed, l, t, r, b) },
        _ => 0,
    }
}
/// `View.onLayout(ZIIII)V`: a view has no children to place.
pub fn view_on_layout(_this: i64, _changed: i64, _l: i64, _t: i64, _r: i64, _b: i64) -> i64 {
    0
}

/// `View.draw(Landroid/graphics/Canvas;)V` as the platform's own: the background, `onDraw` (the app's override), then `dispatchDraw` (the app's, else each child at its place).
pub unsafe fn view_draw(this: i64, canvas: i64) -> i64 {
    let s = unsafe { state(this) };
    if let Some(c) = s.background_colour {
        let (w, h) = ((s.frame[2] - s.frame[0]) as f64, (s.frame[3] - s.frame[1]) as f64);
        unsafe { crate::canvas::fill_rect(canvas, 0., 0., w, h, c) };
    } else if s.background != 0 {
        let t = unsafe { crate::drawable::draw_background(s.background, canvas, s.frame) };
        if t != 0 {
            return t;
        }
    }
    let t = match unsafe { object::call(abi::ON_DRAW, this, [canvas, 0, 0, 0]) } {
        Some(r) => r.thrown,
        None if class_kind(this) == abi::TEXT_VIEW => unsafe { crate::text::on_draw(this, canvas) },
        None => 0,
    };
    if t != 0 {
        return t;
    }
    match unsafe { object::call(abi::DISPATCH_DRAW, this, [canvas, 0, 0, 0]) } {
        Some(r) => r.thrown,
        None => unsafe { dispatch_draw(this, canvas) },
    }
}
/// A view drawn as its class draws (its `draw` override, else the platform's own).
pub unsafe fn draw(view: i64, canvas: i64) -> i64 {
    match unsafe { object::call(abi::DRAW, view, [canvas, 0, 0, 0]) } {
        Some(r) => r.thrown,
        None => unsafe { view_draw(view, canvas) },
    }
}
/// `ViewGroup.dispatchDraw(Landroid/graphics/Canvas;)V`: each visible child, in order, translated to its place.
pub unsafe fn dispatch_draw(this: i64, canvas: i64) -> i64 {
    for c in unsafe { state(this) }.children.clone() {
        let t = unsafe { draw_child(this, canvas, c, 0) }.value;
        if t != 0 {
            return t;
        }
    }
    0
}
/// `ViewGroup.drawChild(Landroid/graphics/Canvas;Landroid/view/View;J)Z`: the child drawn at its place (a thrown word as the value: the caller passes it on).
pub unsafe fn draw_child(_this: i64, canvas: i64, child: i64, _time: i64) -> Ret {
    let s = unsafe { state(child) };
    if s.visibility != VISIBLE {
        return Ret::of(0);
    }
    let (x, y) = (f64::from(s.frame[0]) + f64::from(s.translation[0]), f64::from(s.frame[1]) + f64::from(s.translation[1]));
    let saved = unsafe { crate::canvas::save(canvas) }.value;
    unsafe { crate::canvas::translate(canvas, x, y) };
    let t = unsafe { draw(child, canvas) };
    unsafe { crate::canvas::restore_to_count(canvas, saved) };
    if t != 0 { Ret::throw(t) } else { Ret::of(0) }
}
/// `View.onDraw(Landroid/graphics/Canvas;)V`, `ViewGroup.dispatchDraw` as a super call: the platform's own (nothing for a plain view; the children for a group).
pub fn view_on_draw(_this: i64, _canvas: i64) -> i64 {
    0
}

/// `View.setBackgroundColor(I)V`, `setBackground(Landroid/graphics/drawable/Drawable;)V` (and `setBackgroundDrawable`), `getBackground()`.
pub unsafe fn set_background_colour(this: i64, argb: i64) -> i64 {
    let s = unsafe { state(this) };
    s.background_colour = Some(argb as u32);
    s.background = 0;
    unsafe { crate::view::view_invalidate(this) }
}
pub unsafe fn set_background(this: i64, d: i64) -> i64 {
    let s = unsafe { state(this) };
    s.background = d;
    s.background_colour = None;
    unsafe { crate::view::view_invalidate(this) }
}
pub unsafe fn get_background(this: i64) -> Ret {
    Ret::of(unsafe { state(this) }.background)
}

/// `View.setEnabled(Z)V`, `isEnabled()Z`, `setClickable(Z)V`, `isClickable()Z`, `setSelected(Z)V`, `isSelected()Z`, `setAlpha(F)V`, `getAlpha()F`, `setElevation(F)V`, `getElevation()F`, `setTranslationX(F)V`, `setTranslationY(F)V`, `getTranslationX()F`, `getTranslationY()F`.
pub unsafe fn set_enabled(this: i64, v: i64) -> i64 {
    unsafe { state(this) }.enabled = v != 0;
    0
}
pub unsafe fn is_enabled(this: i64) -> Ret {
    Ret::of(unsafe { state(this) }.enabled as i64)
}
pub unsafe fn set_clickable(this: i64, v: i64) -> i64 {
    unsafe { state(this) }.clickable = v != 0;
    0
}
pub unsafe fn is_clickable(this: i64) -> Ret {
    Ret::of(unsafe { state(this) }.clickable as i64)
}
pub unsafe fn set_selected(this: i64, v: i64) -> i64 {
    unsafe { state(this) }.selected = v != 0;
    0
}
pub unsafe fn is_selected(this: i64) -> Ret {
    Ret::of(unsafe { state(this) }.selected as i64)
}
pub unsafe fn set_alpha(this: i64, a: f64) -> i64 {
    unsafe { state(this) }.alpha = a as f32;
    0
}
pub unsafe fn get_alpha(this: i64) -> RetF {
    RetF { value: f64::from(unsafe { state(this) }.alpha), thrown: 0 }
}
pub unsafe fn set_elevation(this: i64, e: f64) -> i64 {
    unsafe { state(this) }.elevation = e as f32;
    0
}
pub unsafe fn get_elevation(this: i64) -> RetF {
    RetF { value: f64::from(unsafe { state(this) }.elevation), thrown: 0 }
}
pub unsafe fn set_translation_x(this: i64, v: f64) -> i64 {
    unsafe { state(this) }.translation[0] = v as f32;
    unsafe { crate::view::view_invalidate(this) }
}
pub unsafe fn set_translation_y(this: i64, v: f64) -> i64 {
    unsafe { state(this) }.translation[1] = v as f32;
    unsafe { crate::view::view_invalidate(this) }
}
pub unsafe fn get_translation_x(this: i64) -> RetF {
    RetF { value: f64::from(unsafe { state(this) }.translation[0]), thrown: 0 }
}
pub unsafe fn get_translation_y(this: i64) -> RetF {
    RetF { value: f64::from(unsafe { state(this) }.translation[1]), thrown: 0 }
}
/// `View.setOnClickListener(…)V` (clickable too, as Android's), `setOnLongClickListener(…)V`, `setOnTouchListener(…)V`, `performClick()Z`, `hasOnClickListeners()Z`.
pub unsafe fn set_on_click(this: i64, l: i64) -> i64 {
    let s = unsafe { state(this) };
    s.on_click = l;
    if l != 0 {
        s.clickable = true;
    }
    0
}
pub unsafe fn set_on_long_click(this: i64, l: i64) -> i64 {
    unsafe { state(this) }.on_long_click = l;
    0
}
pub unsafe fn set_on_touch(this: i64, l: i64) -> i64 {
    unsafe { state(this) }.on_touch = l;
    0
}
pub unsafe fn perform_click(this: i64) -> Ret {
    let l = unsafe { state(this) }.on_click;
    if l == 0 {
        return Ret::of(0);
    }
    match unsafe { object::call(abi::ON_CLICK, l, [this, 0, 0, 0]) } {
        Some(r) if r.thrown != 0 => r,
        _ => Ret::of(1),
    }
}
pub unsafe fn has_on_click(this: i64) -> Ret {
    Ret::of((unsafe { state(this) }.on_click != 0) as i64)
}
/// `View.setContentDescription(Ljava/lang/CharSequence;)V`, `getContentDescription()`.
pub unsafe fn set_content_description(this: i64, d: i64) -> i64 {
    unsafe { state(this) }.content_description = d;
    0
}
pub unsafe fn get_content_description(this: i64) -> Ret {
    Ret::of(unsafe { state(this) }.content_description)
}
/// `View.isAttachedToWindow()Z`, `getLayoutDirection()I` (0, left to right), `setLayoutDirection(I)V`.
pub unsafe fn is_attached(this: i64) -> Ret {
    Ret::of(unsafe { state(this) }.attached as i64)
}
pub unsafe fn get_layout_direction(this: i64) -> Ret {
    Ret::of(i64::from(unsafe { state(this) }.layout_direction))
}
pub unsafe fn set_layout_direction(this: i64, d: i64) -> i64 {
    unsafe { state(this) }.layout_direction = d as i32;
    0
}
/// What the platform keeps of a view only for what ferros does not do yet (accessibility, system-bar insets, outlines, focus, drawing caches, haptics): each accepted and answered as a view that has it unset, said by its name here: `setImportantForAccessibility`, `setFitsSystemWindows`, `setOutlineProvider`, `setClipToOutline`, `setWillNotDraw`, `setFocusable`, `setFocusableInTouchMode`, `setSaveEnabled`, `setHapticFeedbackEnabled`, `setAccessibilityDelegate`, `setOnApplyWindowInsetsListener`, `setSystemUiVisibility`.
pub fn accept_int(_this: i64, _v: i64) -> i64 {
    0
}
pub fn accept_ref(_this: i64, _v: i64) -> i64 {
    0
}
/// `View.isInEditMode()Z` (never: this is no layout editor), `hasFocus()Z` (no focus yet), `requestFocus()Z` (refused: no focus yet).
pub fn answer_false(_this: i64) -> Ret {
    Ret::of(0)
}

/// `View.post(Ljava/lang/Runnable;)Z`, `postDelayed(Ljava/lang/Runnable;J)Z`, `removeCallbacks(Ljava/lang/Runnable;)Z`, `getHandler()` (the main looper's queue, as an attached view's is).
pub fn post(this: i64, r: i64) -> Ret {
    crate::os::handler_post(this, r)
}
pub fn post_delayed(this: i64, r: i64, ms: i64) -> Ret {
    crate::os::handler_post_delayed(this, r, ms)
}
pub fn remove_callbacks(this: i64, r: i64) -> Ret {
    Ret::of((crate::os::handler_remove_callbacks(this, r) == 0) as i64)
}
pub unsafe fn get_handler(_this: i64) -> Ret {
    static mut HANDLER: i64 = 0;
    let h = unsafe { &mut *core::ptr::addr_of_mut!(HANDLER) };
    if *h == 0 {
        *h = object::new(object::id(abi::HANDLER));
        unsafe { crate::os::handler_init(*h) };
        object::keep(*h);
    }
    Ret::of(*h)
}

/// `View.findViewById(I)Landroid/view/View;` (final in Android, so never the app's): this view, else its descendants depth first.
pub unsafe fn find_view_by_id(this: i64, id: i64) -> Ret {
    if id == -1 {
        return Ret::of(0);
    }
    let mut todo = alloc::vec![this];
    while let Some(v) = todo.pop() {
        let s = unsafe { state(v) };
        if s.id == id as i32 {
            return Ret::of(v);
        }
        todo.extend(s.children.iter().rev());
    }
    Ret::of(0)
}

/// `View.getViewTreeObserver()`: the tree's one observer (the root's), made at first use.
pub unsafe fn get_view_tree_observer(this: i64) -> Ret {
    let root = unsafe { root_of(this) };
    let s = unsafe { state(root) };
    if s.observer == 0 {
        s.observer = object::new(object::id(abi::VIEW_TREE_OBSERVER));
    }
    Ret::of(s.observer)
}

/// A child joined to a group: its parent set, its LayoutParams the group's default where it has none (the group's `generateDefaultLayoutParams`, the app's override first), attached where the group is, a layout asked for.
unsafe fn adopt(group: i64, child: i64, at: i64, lp: i64) -> i64 {
    if child == 0 {
        return object::throw_named("java.lang.IllegalArgumentException", jstring::from_str("Cannot add a null child view to a ViewGroup"));
    }
    if unsafe { state(child) }.parent != 0 {
        return object::throw_named("java.lang.IllegalStateException", jstring::from_str("The specified child already has a parent. You must call removeView() on the child's parent first."));
    }
    let lp = if lp != 0 {
        lp
    } else if unsafe { state(child) }.lp != 0 {
        unsafe { state(child) }.lp
    } else {
        match unsafe { object::call(abi::GENERATE_DEFAULT_LAYOUT_PARAMS, group, [0; 4]) } {
            Some(r) if r.thrown != 0 => return r.thrown,
            Some(r) => r.value,
            None => unsafe { default_layout_params(group) },
        }
    };
    {
        let c = unsafe { state(child) };
        c.parent = group;
        c.lp = lp;
    }
    let g = unsafe { state(group) };
    let k = if at < 0 || at as usize > g.children.len() { g.children.len() } else { at as usize };
    g.children.insert(k, child);
    let attached = g.attached;
    unsafe { request_layout(group) };
    if attached {
        return unsafe { attach(child) };
    }
    0
}
/// The platform's default LayoutParams for a group (WRAP_CONTENT both ways; a vertical LinearLayout's MATCH_PARENT wide, as Android's).
unsafe fn default_layout_params(group: i64) -> i64 {
    let lp = object::new(object::id(abi::LAYOUT_PARAMS));
    let (w, h) = match class_kind(group) {
        abi::LINEAR_LAYOUT if unsafe { state(group) }.orientation == 1 => (MATCH_PARENT, WRAP_CONTENT),
        abi::FRAME_LAYOUT => (MATCH_PARENT, MATCH_PARENT),
        _ => (WRAP_CONTENT, WRAP_CONTENT),
    };
    unsafe { lp_init(lp, i64::from(w), i64::from(h)) };
    lp
}
/// `ViewGroup.addView(Landroid/view/View;)V`, `addView(…;I)V`, `addView(…;Landroid/view/ViewGroup$LayoutParams;)V`, `addView(…;ILandroid/view/ViewGroup$LayoutParams;)V`, `addView(…;II)V`.
pub unsafe fn add_view(this: i64, child: i64) -> i64 {
    unsafe { adopt(this, child, -1, 0) }
}
pub unsafe fn add_view_at(this: i64, child: i64, at: i64) -> i64 {
    unsafe { adopt(this, child, at, 0) }
}
pub unsafe fn add_view_lp(this: i64, child: i64, lp: i64) -> i64 {
    unsafe { adopt(this, child, -1, lp) }
}
pub unsafe fn add_view_at_lp(this: i64, child: i64, at: i64, lp: i64) -> i64 {
    unsafe { adopt(this, child, at, lp) }
}
pub unsafe fn add_view_wh(this: i64, child: i64, w: i64, h: i64) -> i64 {
    let lp = unsafe { default_layout_params(this) };
    unsafe { lp_init(lp, w, h) };
    unsafe { adopt(this, child, -1, lp) }
}
/// `ViewGroup.removeView(Landroid/view/View;)V`, `removeViewAt(I)V`, `removeAllViews()V`.
pub unsafe fn remove_view(this: i64, child: i64) -> i64 {
    let g = unsafe { state(this) };
    if let Some(k) = g.children.iter().position(|&c| c == child) {
        g.children.remove(k);
        unsafe { state(child) }.parent = 0;
        let t = unsafe { detach(child) };
        unsafe { request_layout(this) };
        return t;
    }
    0
}
pub unsafe fn remove_view_at(this: i64, at: i64) -> i64 {
    let c = unsafe { state(this) }.children.get(at as usize).copied();
    match c {
        Some(c) => unsafe { remove_view(this, c) },
        None => object::throw(abi::INDEX_OUT_OF_BOUNDS),
    }
}
pub unsafe fn remove_all_views(this: i64) -> i64 {
    for c in unsafe { state(this) }.children.clone() {
        let t = unsafe { remove_view(this, c) };
        if t != 0 {
            return t;
        }
    }
    0
}
/// `ViewGroup.getChildCount()I`, `getChildAt(I)` (null outside the children, as Android's), `indexOfChild(Landroid/view/View;)I`.
pub unsafe fn child_count(this: i64) -> Ret {
    Ret::of(unsafe { state(this) }.children.len() as i64)
}
pub unsafe fn child_at(this: i64, k: i64) -> Ret {
    Ret::of(unsafe { state(this) }.children.get(usize::try_from(k).unwrap_or(usize::MAX)).copied().unwrap_or(0))
}
pub unsafe fn index_of_child(this: i64, c: i64) -> Ret {
    Ret::of(unsafe { state(this) }.children.iter().position(|&x| x == c).map_or(-1, |k| k as i64))
}
/// `ViewGroup.generateDefaultLayoutParams()…` as a super call, `generateLayoutParams(Landroid/view/ViewGroup$LayoutParams;)…`, `checkLayoutParams(…)Z` (every LayoutParams of the platform's is a ViewGroup's).
pub unsafe fn generate_default_layout_params(this: i64) -> Ret {
    Ret::of(unsafe { default_layout_params(this) })
}
pub unsafe fn generate_layout_params_from(this: i64, from: i64) -> Ret {
    let lp = unsafe { default_layout_params(this) };
    if from != 0 {
        for k in 0..abi::AREA_WORDS {
            unsafe { set_word(lp, k, word(from, k)) };
        }
    }
    Ret::of(lp)
}
pub fn check_layout_params(_this: i64, lp: i64) -> Ret {
    Ret::of((lp != 0) as i64)
}

/// A view and its subtree attached to the window: each one's `onAttachedToWindow` (the app's), its attach listeners told.
pub unsafe fn attach(view: i64) -> i64 {
    let mut todo = alloc::vec![view];
    while let Some(v) = todo.pop() {
        let s = unsafe { state(v) };
        if s.attached {
            continue;
        }
        s.attached = true;
        todo.extend(s.children.iter().copied());
        if let Some(r) = unsafe { object::call(abi::ON_ATTACHED_TO_WINDOW, v, [0; 4]) } {
            if r.thrown != 0 {
                return r.thrown;
            }
        }
    }
    0
}
/// A view and its subtree taken out of the window: each one's `onDetachedFromWindow`.
pub unsafe fn detach(view: i64) -> i64 {
    let mut todo = alloc::vec![view];
    while let Some(v) = todo.pop() {
        let s = unsafe { state(v) };
        if !s.attached {
            continue;
        }
        s.attached = false;
        todo.extend(s.children.iter().copied());
        if let Some(r) = unsafe { object::call(abi::ON_DETACHED_FROM_WINDOW, v, [0; 4]) } {
            if r.thrown != 0 {
                return r.thrown;
            }
        }
    }
    0
}

/// `ViewGroup.LayoutParams.<init>(II)V` (and MarginLayoutParams', FrameLayout's, LinearLayout's), `<init>(Landroid/view/ViewGroup$LayoutParams;)V` (a copy), LinearLayout's `<init>(IIF)V`, FrameLayout's `<init>(III)V`.
pub unsafe fn lp_init(this: i64, w: i64, h: i64) -> i64 {
    unsafe {
        set_word(this, 0, w);
        set_word(this, 1, h);
        for k in 2..6 {
            set_word(this, k, 0);
        }
        set_word(this, 6, -1);
        set_word(this, 7, 0);
    }
    0
}
pub unsafe fn lp_init_copy(this: i64, from: i64) -> i64 {
    if from == 0 {
        return object::throw(abi::NULL_POINTER);
    }
    for k in 0..abi::AREA_WORDS {
        unsafe { set_word(this, k, word(from, k)) };
    }
    0
}
pub unsafe fn lp_init_weight(this: i64, w: i64, h: i64, weight: f64) -> i64 {
    unsafe { lp_init(this, w, h) };
    unsafe { set_word(this, 7, i64::from((weight as f32).to_bits())) };
    0
}
pub unsafe fn lp_init_gravity(this: i64, w: i64, h: i64, gravity: i64) -> i64 {
    unsafe { lp_init(this, w, h) };
    unsafe { set_word(this, 6, gravity) };
    0
}
/// The LayoutParams' fields (toka's accessors, docs/APK.md "Library fields"): `width`, `height`, `leftMargin`, `topMargin`, `rightMargin`, `bottomMargin`, `gravity`, `weight`; `setMargins(IIII)V`, `getMarginStart()I`, `getMarginEnd()I`, `setMarginStart(I)V`, `setMarginEnd(I)V` (start and end are left and right: left to right).
pub unsafe fn lp_get(this: i64, k: usize) -> Ret {
    Ret::of(unsafe { word(this, k) })
}
pub unsafe fn lp_set(this: i64, k: usize, v: i64) -> i64 {
    unsafe { set_word(this, k, v) };
    0
}
pub unsafe fn lp_width(this: i64) -> Ret {
    unsafe { lp_get(this, 0) }
}
pub unsafe fn lp_set_width(this: i64, v: i64) -> i64 {
    unsafe { lp_set(this, 0, v) }
}
pub unsafe fn lp_height(this: i64) -> Ret {
    unsafe { lp_get(this, 1) }
}
pub unsafe fn lp_set_height(this: i64, v: i64) -> i64 {
    unsafe { lp_set(this, 1, v) }
}
pub unsafe fn lp_left(this: i64) -> Ret {
    unsafe { lp_get(this, 2) }
}
pub unsafe fn lp_set_left(this: i64, v: i64) -> i64 {
    unsafe { lp_set(this, 2, v) }
}
pub unsafe fn lp_top(this: i64) -> Ret {
    unsafe { lp_get(this, 3) }
}
pub unsafe fn lp_set_top(this: i64, v: i64) -> i64 {
    unsafe { lp_set(this, 3, v) }
}
pub unsafe fn lp_right(this: i64) -> Ret {
    unsafe { lp_get(this, 4) }
}
pub unsafe fn lp_set_right(this: i64, v: i64) -> i64 {
    unsafe { lp_set(this, 4, v) }
}
pub unsafe fn lp_bottom(this: i64) -> Ret {
    unsafe { lp_get(this, 5) }
}
pub unsafe fn lp_set_bottom(this: i64, v: i64) -> i64 {
    unsafe { lp_set(this, 5, v) }
}
pub unsafe fn lp_gravity(this: i64) -> Ret {
    unsafe { lp_get(this, 6) }
}
pub unsafe fn lp_set_gravity(this: i64, v: i64) -> i64 {
    unsafe { lp_set(this, 6, v) }
}
pub unsafe fn lp_weight(this: i64) -> RetF {
    RetF { value: f64::from(f32::from_bits(unsafe { word(this, 7) } as u32)), thrown: 0 }
}
pub unsafe fn lp_set_weight(this: i64, v: f64) -> i64 {
    unsafe { set_word(this, 7, i64::from((v as f32).to_bits())) };
    0
}
pub unsafe fn lp_set_margins(this: i64, l: i64, t: i64, r: i64, b: i64) -> i64 {
    unsafe {
        set_word(this, 2, l);
        set_word(this, 3, t);
        set_word(this, 4, r);
        set_word(this, 5, b);
    }
    0
}

/// `ViewTreeObserver`'s listeners: on-pre-draw, global layout, draw (each a Rust list of kept objects, in its area's words 0 to 2 as `*mut Vec<i64>`).
unsafe fn listeners<'a>(o: i64, k: usize) -> &'a mut Vec<i64> {
    let p = unsafe { word(o, k) } as *mut Vec<i64>;
    if p.is_null() {
        let v = Box::into_raw(Box::new(Vec::<i64>::new()));
        unsafe { set_word(o, k, v as i64) };
        return unsafe { &mut *v };
    }
    unsafe { &mut *p }
}
const PRE_DRAW: usize = 0;
const GLOBAL_LAYOUT: usize = 1;
const ON_DRAW: usize = 2;
/// `ViewTreeObserver.addOnPreDrawListener(…)V`, `removeOnPreDrawListener(…)V`, `addOnGlobalLayoutListener(…)V`, `removeOnGlobalLayoutListener(…)V`, `addOnDrawListener(…)V`, `removeOnDrawListener(…)V`, `isAlive()Z` (always: the one tree lives as long as the app).
unsafe fn add_listener(o: i64, k: usize, l: i64) -> i64 {
    object::keep(l);
    unsafe { listeners(o, k) }.push(l);
    0
}
unsafe fn remove_listener(o: i64, k: usize, l: i64) -> i64 {
    let v = unsafe { listeners(o, k) };
    if let Some(i) = v.iter().position(|&x| x == l) {
        v.remove(i);
        object::let_go(l);
    }
    0
}
pub unsafe fn add_pre_draw(this: i64, l: i64) -> i64 {
    unsafe { add_listener(this, PRE_DRAW, l) }
}
pub unsafe fn remove_pre_draw(this: i64, l: i64) -> i64 {
    unsafe { remove_listener(this, PRE_DRAW, l) }
}
pub unsafe fn add_global_layout(this: i64, l: i64) -> i64 {
    unsafe { add_listener(this, GLOBAL_LAYOUT, l) }
}
pub unsafe fn remove_global_layout(this: i64, l: i64) -> i64 {
    unsafe { remove_listener(this, GLOBAL_LAYOUT, l) }
}
pub unsafe fn add_on_draw(this: i64, l: i64) -> i64 {
    unsafe { add_listener(this, ON_DRAW, l) }
}
pub unsafe fn remove_on_draw(this: i64, l: i64) -> i64 {
    unsafe { remove_listener(this, ON_DRAW, l) }
}
pub fn is_alive(_this: i64) -> Ret {
    Ret::of(1)
}
/// The root's observer told a layout happened (each global-layout listener), or a draw is about to (each pre-draw listener: false from any asks to skip the draw, as Android's, and each on-draw listener): the first exception, and whether to draw.
pub unsafe fn dispatch_observer(root: i64, layout: bool) -> (i64, bool) {
    let o = unsafe { state(root) }.observer;
    if o == 0 {
        return (0, true);
    }
    if layout {
        for l in unsafe { listeners(o, GLOBAL_LAYOUT) }.clone() {
            if let Some(r) = unsafe { object::call(abi::ON_GLOBAL_LAYOUT, l, [0; 4]) } {
                if r.thrown != 0 {
                    return (r.thrown, true);
                }
            }
        }
        return (0, true);
    }
    let mut proceed = true;
    for l in unsafe { listeners(o, PRE_DRAW) }.clone() {
        if let Some(r) = unsafe { object::call(abi::ON_PRE_DRAW, l, [0; 4]) } {
            if r.thrown != 0 {
                return (r.thrown, true);
            }
            proceed &= r.value != 0;
        }
    }
    (0, proceed)
}

/// `Window`'s area: word 0 its decor view, word 1 its callback, word 2 its activity; the decor is a FrameLayout of the library's whose one child is the content frame (android.R.id.content, 0x01020002).
const DECOR: usize = 0;
const CALLBACK: usize = 1;
pub const CONTENT_ID: i64 = 0x0102_0002;

/// A FrameLayout the library makes (the decor and the content frame), its context the activity.
unsafe fn new_frame(context: i64) -> i64 {
    let f = object::new(object::id(abi::FRAME_LAYOUT));
    unsafe { view_init_attrs(f, context, 0) };
    let lp = object::new(object::id(abi::LAYOUT_PARAMS));
    unsafe { lp_init(lp, i64::from(MATCH_PARENT), i64::from(MATCH_PARENT)) };
    unsafe { state(f) }.lp = lp;
    f
}
/// An activity's window (made at first `getWindow`, kept in the activity's area by app.rs).
pub unsafe fn new_window(activity: i64) -> i64 {
    let w = object::new(object::id(abi::WINDOW));
    unsafe {
        set_word(w, CALLBACK, activity);
        set_word(w, 2, activity);
    }
    w
}
/// `Window.getDecorView()Landroid/view/View;`: made at first use, with its content frame, attached.
pub unsafe fn get_decor_view(this: i64) -> Ret {
    let d = unsafe { word(this, DECOR) };
    if d != 0 {
        return Ret::of(d);
    }
    let activity = unsafe { word(this, 2) };
    let decor = unsafe { new_frame(activity) };
    let content = unsafe { new_frame(activity) };
    unsafe { state(content) }.id = CONTENT_ID as i32;
    unsafe { set_word(this, DECOR, decor) };
    let t = unsafe { adopt(decor, content, -1, 0) };
    if t != 0 {
        return Ret::throw(t);
    }
    let t = unsafe { attach(decor) };
    if t != 0 { Ret::throw(t) } else { Ret::of(decor) }
}
/// The window's content frame.
unsafe fn content_frame(window: i64) -> Result<i64, i64> {
    let d = unsafe { get_decor_view(window) };
    if d.thrown != 0 {
        return Err(d.thrown);
    }
    Ok(unsafe { find_view_by_id(d.value, CONTENT_ID) }.value)
}
/// `Window.setContentView(Landroid/view/View;)V`: the content frame's one child.
pub unsafe fn window_set_content_view(this: i64, view: i64) -> i64 {
    let c = match unsafe { content_frame(this) } {
        Ok(c) => c,
        Err(t) => return t,
    };
    let t = unsafe { remove_all_views(c) };
    if t != 0 {
        return t;
    }
    unsafe { adopt(c, view, -1, 0) }
}
/// `Window.setContentView(I)V`: the layout inflated into the content frame.
pub unsafe fn window_set_content_layout(this: i64, layout: i64) -> i64 {
    let c = match unsafe { content_frame(this) } {
        Ok(c) => c,
        Err(t) => return t,
    };
    let t = unsafe { remove_all_views(c) };
    if t != 0 {
        return t;
    }
    let context = unsafe { word(this, 2) };
    unsafe { crate::inflate::inflate(context, layout, c, true) }.thrown
}
/// `Window.findViewById(I)…`, `getCallback()…`, `setCallback(…)V`.
pub unsafe fn window_find_view_by_id(this: i64, id: i64) -> Ret {
    let d = unsafe { get_decor_view(this) };
    if d.thrown != 0 {
        return d;
    }
    unsafe { find_view_by_id(d.value, id) }
}
pub unsafe fn window_get_callback(this: i64) -> Ret {
    Ret::of(unsafe { word(this, CALLBACK) })
}
pub unsafe fn window_set_callback(this: i64, cb: i64) -> i64 {
    unsafe { set_word(this, CALLBACK, cb) };
    0
}
/// The window's decor where one was made (the host's root), else 0.
pub unsafe fn decor_if(window: i64) -> i64 {
    if window == 0 { 0 } else { unsafe { word(window, DECOR) } }
}
/// What a window keeps only for the system's bars and its own placement, which are ferros's (the panel is the app's whole surface): each accepted, nothing shown, said here: `setStatusBarColor`, `setNavigationBarColor`, `addFlags`, `clearFlags`, `setFlags`, `setSoftInputMode`, `setNavigationBarContrastEnforced`, `setDecorFitsSystemWindows`, `setBackgroundDrawable`, `requestFeature` (true, as a window that takes it).
pub fn window_accept_int(_this: i64, _v: i64) -> i64 {
    0
}
pub fn window_accept_two(_this: i64, _a: i64, _b: i64) -> i64 {
    0
}
pub fn window_request_feature(_this: i64, _f: i64) -> Ret {
    Ret::of(1)
}

/// The references a Window's area holds (its decor, callback, activity), for the collector.
pub const WINDOW_REFS: u8 = 0b111;

/// The view a gesture starting at (x, y) in the root goes to: the deepest visible view under the point that takes touches (its class overrides `onTouchEvent`, or it is clickable or has a touch listener), its children tried from the last drawn (the frontmost) first; the root where none does. Its place in the root comes with it.
pub unsafe fn touch_target(root: i64, x: f32, y: f32) -> (i64, f32, f32) {
    let mut best = (root, 0., 0.);
    let (mut v, mut ox, mut oy) = (root, 0f32, 0f32);
    loop {
        let s = unsafe { state(v) };
        let takes = s.clickable || s.on_touch != 0 || unsafe { object::override_of(v, abi::ON_TOUCH_EVENT) }.is_some();
        if takes {
            best = (v, ox, oy);
        }
        let mut next = None;
        for &c in s.children.iter().rev() {
            let cs = unsafe { state(c) };
            if cs.visibility != VISIBLE {
                continue;
            }
            let (l, t) = (ox + cs.frame[0] as f32 + cs.translation[0], oy + cs.frame[1] as f32 + cs.translation[1]);
            let (r, b) = (l + (cs.frame[2] - cs.frame[0]) as f32, t + (cs.frame[3] - cs.frame[1]) as f32);
            if x >= l && x < r && y >= t && y < b {
                next = Some((c, l, t));
                break;
            }
        }
        match next {
            Some((c, l, t)) => {
                v = c;
                ox = l;
                oy = t;
            }
            None => return best,
        }
    }
}

/// A touch event to a view: its touch listener's `onTouch` first (consumed where it answers true), then its class's `onTouchEvent` (the app's), else the platform's own (a clickable view clicked when the finger lifts); the thrown word.
pub unsafe fn dispatch_touch(view: i64, event: i64, action: i64) -> i64 {
    let s = unsafe { state(view) };
    if s.on_touch != 0 {
        if let Some(r) = unsafe { object::call(abi::ON_TOUCH, s.on_touch, [view, event, 0, 0]) } {
            if r.thrown != 0 || r.value != 0 {
                return r.thrown;
            }
        }
    }
    if let Some(r) = unsafe { object::call(abi::ON_TOUCH_EVENT, view, [event, 0, 0, 0]) } {
        return r.thrown;
    }
    if action == crate::view::ACTION_UP && unsafe { state(view) }.clickable {
        return unsafe { perform_click(view) }.thrown;
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A plain view with LayoutParams of (w, h).
    fn child(w: i32, h: i32) -> i64 {
        let v = object::new(0);
        unsafe { crate::view::view_init(v, 0) };
        let lp = object::new(0);
        unsafe { lp_init(lp, i64::from(w), i64::from(h)) };
        unsafe { state(v) }.lp = lp;
        v
    }
    fn exactly(n: i32) -> i64 {
        i64::from(spec(n, EXACTLY))
    }

    /// Android's child spec table: a fixed size is exact; MATCH_PARENT takes the room exactly or at most; WRAP_CONTENT at most the room.
    #[test]
    fn child_specs_follow_androids_table() {
        let s = |p: i32, pad: i64, d: i32| child_measure_spec(i64::from(p), pad, i64::from(d)).value as i32;
        assert_eq!(s(spec(100, EXACTLY), 10, 40), spec(40, EXACTLY));
        assert_eq!(s(spec(100, EXACTLY), 10, MATCH_PARENT), spec(90, EXACTLY));
        assert_eq!(s(spec(100, EXACTLY), 10, WRAP_CONTENT), spec(90, AT_MOST));
        assert_eq!(s(spec(100, AT_MOST), 10, MATCH_PARENT), spec(90, AT_MOST));
        assert_eq!(s(spec(0, UNSPECIFIED), 10, WRAP_CONTENT), spec(0, UNSPECIFIED));
        assert_eq!(resolve_size_and_state(50, i64::from(spec(40, AT_MOST)), 0).value as i32, 40 | TOO_SMALL);
    }

    /// A frame measures to its specs, its matching children to its inside, and lays a centred child in the middle.
    #[test]
    fn a_frame_measures_and_places_its_children() {
        let f = child(MATCH_PARENT, MATCH_PARENT);
        unsafe { state(f) }.padding = [10, 20, 10, 20];
        let a = child(MATCH_PARENT, 100);
        let b = child(200, 50);
        unsafe {
            for c in [a, b] {
                state(f).children.push(c);
                state(c).parent = f;
            }
            // b centred both ways (Gravity.CENTER).
            set_word(state(b).lp, 6, 0x11);
            assert_eq!(frame_on_measure(f, exactly(1000), exactly(2000)), 0);
            assert_eq!(state(f).measured, [1000, 2000]);
            assert_eq!(state(a).measured, [980, 100]);
            assert_eq!(state(b).measured, [200, 50]);
            assert_eq!(frame_on_layout(f, 1, 0, 0, 1000, 2000), 0);
            assert_eq!(state(a).frame, [10, 20, 990, 120]);
            assert_eq!(state(b).frame, [400, 975, 600, 1025]);
        }
    }

    /// A vertical linear layout stacks its children and shares the room left by weight.
    #[test]
    fn a_linear_layout_stacks_and_shares() {
        let l = child(MATCH_PARENT, MATCH_PARENT);
        unsafe { state(l) }.orientation = 1;
        let top = child(MATCH_PARENT, 300);
        let fill = child(MATCH_PARENT, 0);
        let bottom = child(MATCH_PARENT, 200);
        unsafe {
            set_word(state(fill).lp, 7, i64::from(1f32.to_bits()));
            for c in [top, fill, bottom] {
                state(l).children.push(c);
                state(c).parent = l;
            }
            assert_eq!(linear_on_measure(l, exactly(1000), exactly(2000)), 0);
            assert_eq!(state(l).measured, [1000, 2000]);
            assert_eq!(state(fill).measured, [1000, 1500]);
            assert_eq!(linear_on_layout(l, 1, 0, 0, 1000, 2000), 0);
            assert_eq!(state(top).frame, [0, 0, 1000, 300]);
            assert_eq!(state(fill).frame, [0, 300, 1000, 1800]);
            assert_eq!(state(bottom).frame, [0, 1800, 1000, 2000]);
        }
    }
}

/// A view's frame in its parent (left, top, right, bottom), for the console's lines.
pub unsafe fn frame_of(v: i64) -> [i32; 4] {
    unsafe { state(v) }.frame
}
