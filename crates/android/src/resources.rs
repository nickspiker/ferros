//! android.content.res over the APK's own resource table (res.rs) for this device (docs/APK.md "Resources"): `Resources`' values (colours, dimensions, strings, booleans, integers), `Resources.Theme`'s styled attributes thru its style's chain, and `TypedArray`.
//! The platform's own resources (package 0x01: its themes, its colours, its dimensions) are ferros's to give, and ferros has none yet: a value that resolves to one is no value (a TypedArray's default, or Resources.NotFoundException from Resources), said where it happens.
//!
//! The device: the panel's pixels from the display, its density chosen so the panel's short side is `LAYOUT_DP` density-independent pixels wide (the width phones are laid out for; the owner's to change), English (US), portrait, not night, SDK 34 (the platform shape the library implements).

use crate::object::{self, set_word, word};
use crate::res::{self, Device, Entry, Table, Value};
use crate::{Ret, RetF, abi, jstring};
use alloc::boxed::Box;
use alloc::vec::Vec;

/// The short side of the panel in density-independent pixels: the density is chosen from it.
const LAYOUT_DP: u32 = 412;

/// The table and the device, made at first use (the table read once from the APK's file).
struct Res {
    table: Table<'static>,
    device: Device,
    width: u32,
    height: u32,
}

static mut RES: Option<Res> = None;
static mut PANEL: (u32, u32) = (0, 0);

/// The panel's size in pixels (the host, at launch, before any resource is read).
pub fn set_panel(w: u32, h: u32) {
    unsafe { PANEL = (w, h) };
}

/// The device's configuration for this panel.
fn device(w: u32, h: u32) -> Device {
    let short = w.min(h).max(1);
    let density = (short * 160 / LAYOUT_DP) as u16;
    let dp = |px: u32| (px * 160 / u32::from(density.max(1))) as u16;
    Device { language: *b"en", country: *b"US", orientation: if h >= w { 1 } else { 2 }, density, sdk: 34, night: 0x10, smallest_width_dp: dp(short), width_dp: dp(w), height_dp: dp(h) }
}

/// The table and device, or None where the app carries no resource table (or a malformed one: said once on the console).
fn res() -> Option<&'static Res> {
    let slot = unsafe { &mut *core::ptr::addr_of_mut!(RES) };
    if slot.is_none() {
        let bytes = object::file("resources.arsc")?;
        match Table::read(bytes) {
            Ok(table) => {
                let (w, h) = unsafe { PANEL };
                *slot = Some(Res { table, device: device(w, h), width: w, height: h });
            }
            Err(e) => {
                crate::say_line(&alloc::format!("android: {e}"));
                return None;
            }
        }
    }
    slot.as_ref()
}

/// The device's density (dots per inch, Android's densityDpi), 160 before the table is read.
pub fn density() -> u16 {
    res().map_or(160, |r| r.device.density)
}

/// The Resources.NotFoundException for resource `id`.
fn not_found(id: i64) -> i64 {
    object::throw_named("android.content.res.Resources$NotFoundException", jstring::from_str(&alloc::format!("Resource ID #0x{:x}", id as u32)))
}

/// A value with its references followed to the simple value they name (a theme's attributes, `?attr`, followed thru `theme` where one is given); None for a value that names nothing here (the platform's, or no entry for this device).
/// WHY the bound: the table is the APK's, and a reference that names itself (or a cycle of them) would be followed forever; Android refuses such a cycle too.
fn follow(mut v: Value, theme: Option<i64>) -> Option<Value> {
    let r = res()?;
    for _ in 0..(1 << 5) {
        match v.ty {
            res::TYPE_REFERENCE if v.data != 0 => match r.table.resolve(v.data, &r.device).ok()?? {
                Entry::Simple(x) => {
                    // A file (a layout, a colour list, a drawable) is a string naming it: the reference is the answer.
                    if x.ty == res::TYPE_STRING && is_file(&r.table, x.data) {
                        return Some(v);
                    }
                    v = x;
                }
                Entry::Map { .. } => return Some(v),
            },
            res::TYPE_ATTRIBUTE => v = theme_attr(theme?, v.data)?,
            res::TYPE_NULL => return None,
            _ => return Some(v),
        }
    }
    None
}

/// Whether value string `k` is a file of the APK (res/...).
fn is_file(t: &Table, k: u32) -> bool {
    t.strings.text(k as usize).is_ok_and(|s| s.starts_with("res/"))
}

/// A colour from a value: a colour's ARGB, or a colour list file's default colour (its first item with no state: the colour for the empty state set).
fn colour_of(v: Value, theme: Option<i64>) -> Option<u32> {
    let v = follow(v, theme)?;
    match v.ty {
        res::TYPE_FIRST_COLOR..=res::TYPE_LAST_COLOR => Some(v.data),
        res::TYPE_REFERENCE => list_default(v.data, theme),
        _ => None,
    }
}

/// A colour list's (res/color/*.xml) default colour, its alpha applied.
fn list_default(id: u32, theme: Option<i64>) -> Option<u32> {
    let r = res()?;
    let Entry::Simple(f) = r.table.resolve(id, &r.device).ok()?? else { return None };
    let path = r.table.strings.text(f.data as usize).ok()?;
    let doc = crate::xml::Doc::read(object::file(&path)?).ok()?;
    for e in &doc.events {
        let crate::xml::Event::Start { name, attrs } = e else { continue };
        if doc.text(*name) != "item" {
            continue;
        }
        // An item with any state attribute (android:state_*, ids 0x0101009c and the like) is not the default; the colour and the alphas are android:color (0x010101a5), android:alpha (0x0101031f) and app:alpha.
        let stateful = attrs.iter().any(|a| doc.text(a.name).starts_with("state_"));
        if stateful {
            continue;
        }
        let colour = attrs.iter().find(|a| a.id == 0x0101_01a5).and_then(|a| colour_of(a.value, theme))?;
        let alpha = attrs.iter().find(|a| doc.text(a.name) == "alpha").and_then(|a| follow(a.value, theme)).filter(|v| v.ty == res::TYPE_FLOAT).map(|v| f32::from_bits(v.data));
        return Some(match alpha {
            Some(a) => {
                let base = (colour >> 24) as f32;
                (colour & 0x00FF_FFFF) | ((libm::roundf(base * a) as u32) << 24)
            }
            None => colour,
        });
    }
    None
}

/// `Resources.getColor(I)I`, `getColor(ILandroid/content/res/Resources$Theme;)I`, `Context.getColor(I)I`.
pub fn get_color(_this: i64, id: i64) -> Ret {
    match colour_of(Value { ty: res::TYPE_REFERENCE, data: id as u32 }, None) {
        Some(c) => Ret::of(i64::from(c as i32)),
        None => Ret::throw(not_found(id)),
    }
}
pub fn get_color_theme(_this: i64, id: i64, theme: i64) -> Ret {
    match colour_of(Value { ty: res::TYPE_REFERENCE, data: id as u32 }, (theme != 0).then_some(theme)) {
        Some(c) => Ret::of(i64::from(c as i32)),
        None => Ret::throw(not_found(id)),
    }
}

/// A dimension resource's pixels.
fn dimension_of(id: i64) -> Option<f32> {
    let v = follow(Value { ty: res::TYPE_REFERENCE, data: id as u32 }, None)?;
    (v.ty == res::TYPE_DIMENSION).then(|| res::dimension(v.data, density()))
}
/// Android's `getDimensionPixelSize` rounding: to the nearest, and a size that is not zero never 0 pixels.
fn pixel_size(f: f32) -> i64 {
    let n = libm::roundf(f) as i64;
    if n == 0 && f != 0. { if f > 0. { 1 } else { -1 } } else { n }
}
/// `Resources.getDimension(I)F`, `getDimensionPixelSize(I)I`, `getDimensionPixelOffset(I)I` (truncated).
pub fn get_dimension(_this: i64, id: i64) -> RetF {
    match dimension_of(id) {
        Some(f) => RetF { value: f64::from(f), thrown: 0 },
        None => RetF { value: 0., thrown: not_found(id) },
    }
}
pub fn get_dimension_pixel_size(_this: i64, id: i64) -> Ret {
    dimension_of(id).map_or_else(|| Ret::throw(not_found(id)), |f| Ret::of(pixel_size(f)))
}
pub fn get_dimension_pixel_offset(_this: i64, id: i64) -> Ret {
    dimension_of(id).map_or_else(|| Ret::throw(not_found(id)), |f| Ret::of(f as i64))
}

/// A string resource's text as a new string.
pub fn string_of(id: i64) -> Option<i64> {
    let v = follow(Value { ty: res::TYPE_REFERENCE, data: id as u32 }, None)?;
    if v.ty != res::TYPE_STRING {
        return None;
    }
    let u = res()?.table.strings.units(v.data as usize).ok()?;
    Some(jstring::new(&u))
}
/// `Resources.getString(I)Ljava/lang/String;`, `getText(I)Ljava/lang/CharSequence;`, `Context.getString(I)`.
pub fn get_string(_this: i64, id: i64) -> Ret {
    string_of(id).map_or_else(|| Ret::throw(not_found(id)), Ret::of)
}
/// `Resources.getBoolean(I)Z`, `getInteger(I)I`.
pub fn get_boolean(_this: i64, id: i64) -> Ret {
    match follow(Value { ty: res::TYPE_REFERENCE, data: id as u32 }, None) {
        Some(v) if v.ty == res::TYPE_INT_BOOLEAN => Ret::of((v.data != 0) as i64),
        _ => Ret::throw(not_found(id)),
    }
}
pub fn get_integer(_this: i64, id: i64) -> Ret {
    match follow(Value { ty: res::TYPE_REFERENCE, data: id as u32 }, None) {
        Some(v) if matches!(v.ty, res::TYPE_INT_DEC | res::TYPE_INT_HEX) => Ret::of(i64::from(v.data as i32)),
        _ => Ret::throw(not_found(id)),
    }
}

/// The one Resources object (made at first use and kept): the app's resources, for every context.
static mut RESOURCES: i64 = 0;
/// `Context.getResources()Landroid/content/res/Resources;`.
pub fn get_resources(_this: i64) -> Ret {
    let r = unsafe { &mut *core::ptr::addr_of_mut!(RESOURCES) };
    if *r == 0 {
        *r = object::new(object::id_named("android.content.res.Resources"));
        object::keep(*r);
    }
    Ret::of(*r)
}

/// `Resources.Theme`'s area: word 0 a Rust `Vec<u32>` of its styles (its base first, each `applyStyle` after: a later one's items win).
const STYLES: usize = 0;

/// A theme's styles.
unsafe fn styles<'a>(theme: i64) -> &'a mut Vec<u32> {
    unsafe { &mut *(word(theme, STYLES) as *mut Vec<u32>) }
}
/// A new Theme of style `style` (0 for none), its styles' Vec the library's (freed with it by the collector's finaliser, abi.rs `THEME`).
pub fn new_theme(style: u32) -> i64 {
    let t = object::new(object::id(abi::THEME));
    let v: Vec<u32> = if style == 0 { Vec::new() } else { alloc::vec![style] };
    unsafe { set_word(t, STYLES, Box::into_raw(Box::new(v)) as i64) };
    t
}
/// A dead theme's styles freed.
///
/// # Safety
/// `theme` is a dead Theme.
pub unsafe fn free_theme(theme: i64) {
    let p = unsafe { word(theme, STYLES) } as *mut Vec<u32>;
    if !p.is_null() {
        drop(unsafe { Box::from_raw(p) });
        unsafe { set_word(theme, STYLES, 0) };
    }
}
/// `Resources.newTheme()Landroid/content/res/Resources$Theme;`: a theme of no style.
pub fn new_theme_member(_this: i64) -> Ret {
    Ret::of(new_theme(0))
}
/// `Resources.Theme.applyStyle(IZ)V`: the style's items over the theme's (`force` false keeps an item the theme already has, true replaces it; both kept as an applied style here, later ones winning, which is `force`'s meaning: said).
pub unsafe fn theme_apply_style(this: i64, style: i64, _force: i64) -> i64 {
    unsafe { styles(this) }.push(style as u32);
    0
}
/// `Resources.Theme.setTo(Landroid/content/res/Resources$Theme;)V`: this theme's styles become the other's.
pub unsafe fn theme_set_to(this: i64, other: i64) -> i64 {
    let v = unsafe { styles(other) }.clone();
    *unsafe { styles(this) } = v;
    0
}

/// Attribute `attr` in a theme: up each of its styles (the last applied first) and their parents, the first item naming it.
/// WHY the bound on a chain: a style's parent is the APK's claim, and a cycle of parents would be walked forever.
fn theme_attr(theme: i64, attr: u32) -> Option<Value> {
    let r = res()?;
    let list = unsafe { styles(theme) }.clone();
    for &style in list.iter().rev() {
        let mut s = style;
        for _ in 0..(1 << 6) {
            if s == 0 {
                break;
            }
            let Ok(Some(Entry::Map { parent, items })) = r.table.resolve(s, &r.device) else { break };
            if let Some(&(_, v)) = items.iter().find(|(n, _)| *n == attr) {
                return Some(v);
            }
            s = parent;
        }
    }
    None
}

/// `TypedArray`'s area: word 0 a Rust `Vec<Option<Value>>` of the values (each its attribute's in the request's order, None for none), word 1 its theme (a reference, for colours that name a theme's attribute), word 2 a Rust `Vec<i64>` of the strings a layout wrote (each a string the collector traces, named by a value of type `TYPE_JAVA_STRING`).
const VALUES: usize = 0;
const THEME: usize = 1;
const STRINGS: usize = 2;
/// A value that is a string a layout wrote: its data the place in the TypedArray's strings (no Res_value type uses it).
pub const TYPE_JAVA_STRING: u8 = 0xFE;

/// A new TypedArray of a theme, its values and the layout's strings they name.
pub fn typed_array(theme: i64, vals: Vec<Option<Value>>, strings: Vec<i64>) -> i64 {
    let a = object::new(object::id(abi::TYPED_ARRAY));
    unsafe {
        set_word(a, VALUES, Box::into_raw(Box::new(vals)) as i64);
        set_word(a, THEME, theme);
        set_word(a, STRINGS, Box::into_raw(Box::new(strings)) as i64);
    }
    a
}

/// A TypedArray's layout strings, for the collector (empty where it has none).
///
/// # Safety
/// `a` is a TypedArray.
pub unsafe fn typed_strings<'a>(a: i64) -> &'a [i64] {
    let p = unsafe { word(a, STRINGS) } as *const Vec<i64>;
    if p.is_null() { &[] } else { unsafe { &*p } }
}

/// A value followed (a reference to its simple value, a theme's attribute thru `theme`, 0 for none): `follow` for the inflater.
pub fn follow_value(v: Value, theme: i64) -> Option<Value> {
    follow(v, (theme != 0).then_some(theme))
}
/// A value's colour (`colour_of` for the inflater).
pub fn colour_value(v: Value, theme: i64) -> Option<u32> {
    colour_of(v, (theme != 0).then_some(theme))
}
/// A value's text as a new string: a layout's own string (from its document), or a string resource.
pub fn text_value(v: Value, doc: &crate::xml::Doc) -> Option<i64> {
    match v.ty {
        res::TYPE_STRING => Some(jstring::from_str(&doc.text(v.data))),
        res::TYPE_REFERENCE => string_of(i64::from(v.data)),
        _ => None,
    }
}
/// The APK path of a file resource (a layout, a drawable, a colour list): its value's string.
pub fn file_path(id: u32) -> Option<alloc::string::String> {
    let r = res()?;
    let Entry::Simple(v) = r.table.resolve(id, &r.device).ok()?? else { return None };
    (v.ty == res::TYPE_STRING).then(|| r.table.strings.text(v.data as usize).ok()).flatten()
}
/// An attribute's value in a theme (`theme_attr` for the inflater).
pub fn theme_value(theme: i64, attr: u32) -> Option<Value> {
    theme_attr(theme, attr)
}
/// Attribute `attr` in style `style` or its parents.
/// WHY the bound on the chain: as `theme_attr`'s.
pub fn style_item(style: u32, attr: u32) -> Option<Value> {
    let r = res()?;
    let mut s = style;
    for _ in 0..(1 << 6) {
        if s == 0 {
            return None;
        }
        let Ok(Some(Entry::Map { parent, items })) = r.table.resolve(s, &r.device) else { return None };
        if let Some(&(_, v)) = items.iter().find(|(n, _)| *n == attr) {
            return Some(v);
        }
        s = parent;
    }
    None
}

unsafe fn values<'a>(a: i64) -> &'a Vec<Option<Value>> {
    unsafe { &*(word(a, VALUES) as *const Vec<Option<Value>>) }
}
/// A dead TypedArray's values and strings freed.
///
/// # Safety
/// `a` is a dead TypedArray.
pub unsafe fn free_typed_array(a: i64) {
    let p = unsafe { word(a, VALUES) } as *mut Vec<Option<Value>>;
    if !p.is_null() {
        drop(unsafe { Box::from_raw(p) });
        unsafe { set_word(a, VALUES, 0) };
    }
    let q = unsafe { word(a, STRINGS) } as *mut Vec<i64>;
    if !q.is_null() {
        drop(unsafe { Box::from_raw(q) });
        unsafe { set_word(a, STRINGS, 0) };
    }
}

/// `Resources.Theme.obtainStyledAttributes([I)Landroid/content/res/TypedArray;`: each attribute's value in the theme.
pub unsafe fn theme_obtain(this: i64, attrs: i64) -> Ret {
    if attrs == 0 {
        return Ret::throw(object::throw(abi::NULL_POINTER));
    }
    let n = unsafe { word(attrs, 0) } as usize;
    let ids: Vec<u32> = (0..n).map(|k| unsafe { ((attrs as *const u8).add(16 + 4 * k) as *const u32).read() }).collect();
    let vals: Vec<Option<Value>> = ids.iter().map(|&a| theme_attr(this, a).and_then(|v| follow(v, Some(this)).or(Some(v)))).collect();
    Ret::of(typed_array(this, vals, Vec::new()))
}

/// The value at `index`, followed, or None (an index past the array is none, as a TypedArray's getters answer their default for it).
unsafe fn value_at(a: i64, index: i64) -> Option<Value> {
    let v = unsafe { values(a) }.get(usize::try_from(index).ok()?).copied().flatten()?;
    follow(v, Some(unsafe { word(a, THEME) }))
}
/// `TypedArray.hasValue(I)Z`, `length()I`, `recycle()V` (the collector takes it).
pub unsafe fn ta_has_value(this: i64, index: i64) -> Ret {
    Ret::of(unsafe { value_at(this, index) }.is_some() as i64)
}
pub unsafe fn ta_length(this: i64) -> Ret {
    Ret::of(unsafe { values(this) }.len() as i64)
}
pub fn ta_recycle(_this: i64) -> i64 {
    0
}
/// `TypedArray.getBoolean(IZ)Z`, `getInt(II)I`, `getInteger(II)I`, `getFloat(IF)F`.
pub unsafe fn ta_get_boolean(this: i64, index: i64, default: i64) -> Ret {
    match unsafe { value_at(this, index) } {
        Some(v) if v.ty == res::TYPE_INT_BOOLEAN => Ret::of((v.data != 0) as i64),
        _ => Ret::of(default),
    }
}
pub unsafe fn ta_get_int(this: i64, index: i64, default: i64) -> Ret {
    match unsafe { value_at(this, index) } {
        Some(v) if matches!(v.ty, res::TYPE_INT_DEC | res::TYPE_INT_HEX | res::TYPE_INT_BOOLEAN) || (res::TYPE_FIRST_COLOR..=res::TYPE_LAST_COLOR).contains(&v.ty) => Ret::of(i64::from(v.data as i32)),
        _ => Ret::of(default),
    }
}
pub unsafe fn ta_get_float(this: i64, index: i64, default: f64) -> RetF {
    match unsafe { value_at(this, index) } {
        Some(v) if v.ty == res::TYPE_FLOAT => RetF { value: f64::from(f32::from_bits(v.data)), thrown: 0 },
        Some(v) if v.ty == res::TYPE_DIMENSION => RetF { value: f64::from(res::dimension(v.data, density())), thrown: 0 },
        _ => RetF { value: default, thrown: 0 },
    }
}
/// `TypedArray.getColor(II)I`: a colour, or a colour list's default.
pub unsafe fn ta_get_color(this: i64, index: i64, default: i64) -> Ret {
    let theme = unsafe { word(this, THEME) };
    let raw = unsafe { values(this) }.get(index as usize).copied().flatten();
    match raw.and_then(|v| colour_of(v, Some(theme))) {
        Some(c) => Ret::of(i64::from(c as i32)),
        None => Ret::of(default),
    }
}
/// `TypedArray.getDimension(IF)F`, `getDimensionPixelSize(II)I`, `getDimensionPixelOffset(II)I`.
pub unsafe fn ta_get_dimension(this: i64, index: i64, default: f64) -> RetF {
    match unsafe { value_at(this, index) } {
        Some(v) if v.ty == res::TYPE_DIMENSION => RetF { value: f64::from(res::dimension(v.data, density())), thrown: 0 },
        _ => RetF { value: default, thrown: 0 },
    }
}
pub unsafe fn ta_get_dimension_pixel_size(this: i64, index: i64, default: i64) -> Ret {
    match unsafe { value_at(this, index) } {
        Some(v) if v.ty == res::TYPE_DIMENSION => Ret::of(pixel_size(res::dimension(v.data, density()))),
        _ => Ret::of(default),
    }
}
pub unsafe fn ta_get_dimension_pixel_offset(this: i64, index: i64, default: i64) -> Ret {
    match unsafe { value_at(this, index) } {
        Some(v) if v.ty == res::TYPE_DIMENSION => Ret::of(res::dimension(v.data, density()) as i64),
        _ => Ret::of(default),
    }
}
/// `TypedArray.getResourceId(II)I`: the resource a value names (a reference not followed further where it names a file or a style).
pub unsafe fn ta_get_resource_id(this: i64, index: i64, default: i64) -> Ret {
    let theme = unsafe { word(this, THEME) };
    let mut v = unsafe { values(this) }.get(index as usize).copied().flatten();
    // A theme's attribute is followed to what it names; a reference is the id.
    for _ in 0..(1 << 5) {
        match v {
            Some(x) if x.ty == res::TYPE_ATTRIBUTE => v = theme_attr(theme, x.data),
            _ => break,
        }
    }
    match v {
        Some(x) if x.ty == res::TYPE_REFERENCE && x.data != 0 => Ret::of(i64::from(x.data as i32)),
        _ => Ret::of(default),
    }
}
/// `TypedArray.getString(I)Ljava/lang/String;`, `getText(I)Ljava/lang/CharSequence;`: null where none.
pub unsafe fn ta_get_string(this: i64, index: i64) -> Ret {
    match unsafe { value_at(this, index) } {
        Some(v) if v.ty == TYPE_JAVA_STRING => Ret::of(unsafe { typed_strings(this) }.get(v.data as usize).copied().unwrap_or(0)),
        Some(v) if v.ty == res::TYPE_STRING => Ret::of(res().and_then(|r| r.table.strings.units(v.data as usize).ok()).map_or(0, |u| jstring::new(&u))),
        _ => Ret::of(0),
    }
}

/// `DisplayMetrics`' members the app reads: the panel's pixels and the density.
pub fn display_width() -> i64 {
    res().map_or(unsafe { PANEL.0 }, |r| r.width) as i64
}
pub fn display_height() -> i64 {
    res().map_or(unsafe { PANEL.1 }, |r| r.height) as i64
}

/// The one DisplayMetrics object (`Resources.getDisplayMetrics()`), made at first use and kept; its fields are read thru the getters below.
static mut METRICS: i64 = 0;
pub fn get_display_metrics(_this: i64) -> Ret {
    let m = unsafe { &mut *core::ptr::addr_of_mut!(METRICS) };
    if *m == 0 {
        *m = object::new(object::id_named("android.util.DisplayMetrics"));
        object::keep(*m);
    }
    Ret::of(*m)
}
/// `DisplayMetrics.density:F` (densityDpi over 160), `scaledDensity:F` (the same: a font scale of 1), `densityDpi:I`, `xdpi:F`, `ydpi:F` (the density, as Android reports a panel it does not know the dots of), `widthPixels:I`, `heightPixels:I`.
pub fn metrics_density(_this: i64) -> RetF {
    RetF { value: f64::from(density()) / 160., thrown: 0 }
}
pub fn metrics_density_dpi(_this: i64) -> Ret {
    Ret::of(i64::from(density()))
}
pub fn metrics_dpi(_this: i64) -> RetF {
    RetF { value: f64::from(density()), thrown: 0 }
}
pub fn metrics_width(_this: i64) -> Ret {
    Ret::of(display_width())
}
pub fn metrics_height(_this: i64) -> Ret {
    Ret::of(display_height())
}

/// The table read from `bytes` for a host test (on the device it is the APK's file).
#[cfg(test)]
pub fn prime(bytes: &'static [u8], w: u32, h: u32) {
    let slot = unsafe { &mut *core::ptr::addr_of_mut!(RES) };
    *slot = Some(Res { table: Table::read(bytes).unwrap(), device: device(w, h), width: w, height: h });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Keep's launch theme (KeepAppThemeGM3.Splash, 0x7f140287) answers as aapt2's dump says: its own android:windowNoTitle (0x01010056) true, and colorPrimary (0x7f0401d6) a colour from its parents' chain; an attribute no style of the chain has is none.
    #[test]
    fn keeps_theme_answers() {
        let path = "/mnt/Harbor/ferros-ref/apk/keep-5.26.461/resources.arsc";
        let Ok(bytes) = std::fs::read(path) else {
            std::eprintln!("{path}: absent (unzip it from Keep's APK to run this test)");
            return;
        };
        prime(alloc::boxed::Box::leak(bytes.into_boxed_slice()), 1344, 2992);
        assert_eq!(density(), 521);
        let theme = new_theme(0x7f14_0287);
        assert_eq!(theme_attr(theme, 0x0101_0056), Some(Value { ty: res::TYPE_INT_BOOLEAN, data: u32::MAX }));
        let primary = theme_attr(theme, 0x7f04_01d6).and_then(|v| colour_of(v, Some(theme)));
        assert!(primary.is_some_and(|c| c >> 24 == 0xFF), "{primary:?}");
        assert_eq!(theme_attr(theme, 0x7f04_ffff), None);
    }
}

/// `Resources.getResourcePackageName(I)Ljava/lang/String;`, `getResourceTypeName(I)…`, `getResourceEntryName(I)…`, `getResourceName(I)…` (`package:type/entry`): the table's names; NotFoundException for an id it has not (the platform's own, package 1, among them: ferros has no framework table).
unsafe fn names(id: i64) -> Result<(alloc::string::String, alloc::string::String, alloc::string::String), i64> {
    let Some(r) = res() else { return Err(not_found(id)) };
    let id32 = id as u32;
    let pkg = r.table.package_name(id32);
    let ty = r.table.type_name(id32).ok().flatten();
    let entry = r.table.name(id32).ok().flatten();
    match (pkg, ty, entry) {
        (Some(p), Some(t), Some(e)) => Ok((p, t, e)),
        _ => Err(not_found(id)),
    }
}
pub unsafe fn get_resource_package_name(_this: i64, id: i64) -> Ret {
    match unsafe { names(id) } {
        Ok((p, _, _)) => Ret::of(jstring::from_str(&p)),
        Err(t) => Ret::throw(t),
    }
}
pub unsafe fn get_resource_type_name(_this: i64, id: i64) -> Ret {
    match unsafe { names(id) } {
        Ok((_, t, _)) => Ret::of(jstring::from_str(&t)),
        Err(t) => Ret::throw(t),
    }
}
pub unsafe fn get_resource_entry_name(_this: i64, id: i64) -> Ret {
    match unsafe { names(id) } {
        Ok((_, _, e)) => Ret::of(jstring::from_str(&e)),
        Err(t) => Ret::throw(t),
    }
}
pub unsafe fn get_resource_name(_this: i64, id: i64) -> Ret {
    match unsafe { names(id) } {
        Ok((p, t, e)) => Ret::of(jstring::from_str(&alloc::format!("{p}:{t}/{e}"))),
        Err(t) => Ret::throw(t),
    }
}
/// `Resources.getIdentifier(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)I`: the id of that name, 0 where none (Android's); the name may carry its package and type (`pkg:type/entry`), as Android's parses it.
pub unsafe fn get_identifier(_this: i64, name: i64, ty: i64, package: i64) -> Ret {
    if name == 0 {
        return Ret::throw(object::throw(abi::NULL_POINTER));
    }
    let text = unsafe { jstring::to_rust(name) };
    let (mut pkg, mut t) = (if package == 0 { alloc::string::String::new() } else { unsafe { jstring::to_rust(package) } }, if ty == 0 { alloc::string::String::new() } else { unsafe { jstring::to_rust(ty) } });
    let mut entry = text.as_str();
    if let Some((p, rest)) = entry.split_once(':') {
        pkg = alloc::string::String::from(p);
        entry = rest;
    }
    if let Some((tt, e)) = entry.split_once('/') {
        t = alloc::string::String::from(tt);
        entry = e;
    }
    let Some(r) = res() else { return Ret::of(0) };
    Ret::of(r.table.identifier(&pkg, &t, entry).ok().flatten().map_or(0, i64::from))
}
