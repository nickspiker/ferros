//! android.content and android.app: the context chain (`Context`, `ContextWrapper` and its base, `Application`, `Activity`) and the lifecycle the host drives.
//!
//! A context's area is laid out down the chain, so every class below keeps its ancestors' words: `ContextWrapper`'s word 0 its base context, word 1 its theme; an `Activity`'s word 3 its window and word 4 its application.
//! The base context is one object the library makes at launch, of class `Context` (ContextImpl's place: what every wrapper's calls reach in the end), and the application one the app's manifest names (or the platform's own Application where it names none).

use crate::object::{self, set_word, word};
use crate::{Ret, abi, jstring};

/// `ContextWrapper`'s area: word 0 its base context, word 1 its theme (ContextThemeWrapper's, made at first `getTheme`; an Application's too).
pub const BASE: usize = 0;
const THEME: usize = 1;
/// `Activity`'s area: word 3 its window (whose decor holds its content view), word 4 its application, word 5 its intent.
const CONTENT: usize = 3;
const APPLICATION: usize = 4;
const INTENT: usize = 5;

/// The base context and the application (0 until the host makes them).
static mut BASE_CONTEXT: i64 = 0;
static mut THE_APPLICATION: i64 = 0;

/// Keep the base context and the application the host made (both rooted by the host).
pub fn set_launch(base: i64, application: i64) {
    unsafe {
        BASE_CONTEXT = base;
        THE_APPLICATION = application;
    }
}

/// The base context, 0 before launch.
pub fn base_context() -> i64 {
    unsafe { BASE_CONTEXT }
}

/// The application, 0 before launch.
pub fn application() -> i64 {
    unsafe { THE_APPLICATION }
}

/// `android.content.ContextWrapper.<init>(Landroid/content/Context;)V`.
///
/// # Safety
/// `this` is a ContextWrapper (all these: their receiver is one, or a Context where the member is Context's).
pub unsafe fn wrapper_init(this: i64, base: i64) -> i64 {
    unsafe { set_word(this, BASE, base) };
    0
}

/// `android.content.ContextWrapper.attachBaseContext(Landroid/content/Context;)V`: once, as Android's ("Base context already set" the second time).
pub unsafe fn attach_base_context(this: i64, base: i64) -> i64 {
    if unsafe { word(this, BASE) } != 0 {
        return object::throw_named("java.lang.IllegalStateException", jstring::from_str("Base context already set"));
    }
    unsafe { set_word(this, BASE, base) };
    0
}

/// `android.content.ContextWrapper.getBaseContext()Landroid/content/Context;`.
pub unsafe fn get_base_context(this: i64) -> Ret {
    Ret::of(unsafe { word(this, BASE) })
}

/// `android.app.Application.<init>()V`: a wrapper whose base the platform attaches.
pub unsafe fn application_init(this: i64) -> i64 {
    unsafe { set_word(this, BASE, 0) };
    0
}

/// `android.app.Application.onCreate()V`, and an Activity's `onStart()V`, `onResume()V`, `onPostResume()V`, `onPostCreate(Landroid/os/Bundle;)V`, `onCreate(Landroid/os/Bundle;)V`: the platform's own part of each is the lifecycle's state, which the host keeps; nothing more to do here.
pub fn lifecycle(_this: i64) -> i64 {
    0
}
pub fn lifecycle_bundle(_this: i64, _saved: i64) -> i64 {
    0
}

/// `android.content.Context.getApplicationContext()Landroid/content/Context;`: the application, for every context of the app (the base context's answer, which every wrapper's delegation reaches).
pub fn get_application_context(_this: i64) -> Ret {
    Ret::of(application())
}

/// `android.content.Context.getPackageName()Ljava/lang/String;`: the manifest's package.
pub fn get_package_name(_this: i64) -> Ret {
    Ret::of(object::package_name())
}

/// `android.app.Activity.<init>()V`: its words cleared (its base and application the host sets as Android's `attach` does).
///
/// # Safety
/// `this` is an Activity.
pub unsafe fn activity_init(this: i64) -> i64 {
    for k in 0..abi::AREA_WORDS {
        unsafe { set_word(this, k, 0) };
    }
    0
}

/// What Android's `Activity.attach` gives an activity before its `attachBaseContext` and `onCreate`: its application (its base comes thru `attachBaseContext`, which the app may override).
///
/// # Safety
/// As `activity_init`.
pub unsafe fn attach(activity: i64, application: i64) {
    unsafe { set_word(activity, APPLICATION, application) };
    unsafe { set_word(activity, INTENT, crate::intent::launch_intent(activity)) };
}

/// `android.app.Activity.getIntent()…`, `setIntent(…)V`.
pub unsafe fn get_intent(this: i64) -> Ret {
    Ret::of(unsafe { word(this, INTENT) })
}
pub unsafe fn set_intent(this: i64, i: i64) -> i64 {
    unsafe { set_word(this, INTENT, i) };
    0
}

/// `android.app.Activity.getApplication()Landroid/app/Application;`.
pub unsafe fn get_application(this: i64) -> Ret {
    Ret::of(unsafe { word(this, APPLICATION) })
}

/// `android.app.Activity.getWindow()Landroid/view/Window;`: its window, made at first use (kept in word 3, where Android's activity keeps its window; the content view lives in the window's content frame).
pub unsafe fn get_window(this: i64) -> Ret {
    let mut w = unsafe { word(this, CONTENT) };
    if w == 0 {
        w = unsafe { crate::widget::new_window(this) };
        unsafe { set_word(this, CONTENT, w) };
    }
    Ret::of(w)
}

/// `android.app.Activity.setContentView(Landroid/view/View;)V`, `setContentView(I)V`, `findViewById(I)…`: thru its window, as Android's.
///
/// # Safety
/// As `activity_init`.
pub unsafe fn activity_set_content_view(this: i64, view: i64) -> i64 {
    let w = unsafe { get_window(this) }.value;
    unsafe { crate::widget::window_set_content_view(w, view) }
}
pub unsafe fn activity_set_content_layout(this: i64, layout: i64) -> i64 {
    let w = unsafe { get_window(this) }.value;
    unsafe { crate::widget::window_set_content_layout(w, layout) }
}
pub unsafe fn activity_find_view_by_id(this: i64, id: i64) -> Ret {
    let w = unsafe { get_window(this) }.value;
    unsafe { crate::widget::window_find_view_by_id(w, id) }
}
/// `android.app.Activity.getLayoutInflater()…`.
pub fn get_layout_inflater(this: i64) -> Ret {
    crate::inflate::from(this)
}

/// The view the host draws for the activity: its window's decor, 0 where the activity set no content.
///
/// # Safety
/// As `activity_init`.
pub unsafe fn content_view(activity: i64) -> i64 {
    unsafe { crate::widget::decor_if(word(activity, CONTENT)) }
}

/// The words of a context's area that hold references, for the collector: a wrapper's base; an activity's base, content view and application.
pub const WRAPPER_REFS: u8 = (1 << BASE) | (1 << THEME);
pub const ACTIVITY_REFS: u8 = (1 << BASE) | (1 << THEME) | (1 << CONTENT) | (1 << APPLICATION) | (1 << INTENT);

/// The manifest's themes: the application's, and each activity's (its class name, its style), read once.
struct Themes {
    application: u32,
    activities: alloc::vec::Vec<(alloc::string::String, u32)>,
}
static mut THEMES: Option<Themes> = None;

fn themes() -> &'static Themes {
    let slot = unsafe { &mut *core::ptr::addr_of_mut!(THEMES) };
    if slot.is_none() {
        let mut t = Themes { application: 0, activities: alloc::vec::Vec::new() };
        if let Some(doc) = object::file("AndroidManifest.xml").and_then(|b| crate::xml::Doc::read(b).ok()) {
            let package = unsafe { jstring::to_rust(object::package_name()) };
            for e in &doc.events {
                let crate::xml::Event::Start { name, attrs } = e else { continue };
                let element = doc.text(*name);
                // android:theme (0x01010000), android:name (0x01010003).
                let theme = attrs.iter().find(|a| a.id == 0x0101_0000).map(|a| a.value.data).unwrap_or(0);
                let class = attrs.iter().find(|a| a.id == 0x0101_0003).and_then(|a| a.raw).map(|k| doc.text(k));
                match element.as_str() {
                    "application" => t.application = theme,
                    "activity" | "activity-alias" if theme != 0 => {
                        if let Some(c) = class {
                            let full = if c.starts_with('.') { alloc::format!("{package}{c}") } else { c };
                            t.activities.push((full, theme));
                        }
                    }
                    _ => {}
                }
            }
        }
        *slot = Some(t);
    }
    slot.as_ref().unwrap()
}

/// The manifest's theme for a context: its activity's own where the manifest gives one, else the application's.
fn manifest_theme(context: i64) -> u32 {
    let t = themes();
    let name = unsafe { jstring::to_rust(object::class_name(object::class_of(context))) };
    t.activities.iter().find(|(n, _)| *n == name).map_or(t.application, |&(_, s)| s)
}

/// `android.content.Context.getTheme()Landroid/content/res/Resources$Theme;` (a ContextThemeWrapper's, an Activity's, the base context's): the context's theme, made at first use from the manifest's.
pub unsafe fn get_theme(this: i64) -> Ret {
    let wrapper = object::extends(unsafe { object::class_of(this) }, object::id(abi::CONTEXT_WRAPPER));
    if !wrapper {
        // The base context's: the application's theme, one for the app.
        static mut BASE_THEME: i64 = 0;
        let b = unsafe { &mut *core::ptr::addr_of_mut!(BASE_THEME) };
        if *b == 0 {
            *b = crate::resources::new_theme(themes().application);
            object::keep(*b);
        }
        return Ret::of(*b);
    }
    let mut t = unsafe { word(this, THEME) };
    if t == 0 {
        t = crate::resources::new_theme(manifest_theme(this));
        unsafe { set_word(this, THEME, t) };
    }
    Ret::of(t)
}

/// `android.content.Context.setTheme(I)V`: the context's theme made of that style (Android's ContextThemeWrapper keeps the style and makes its theme from it).
pub unsafe fn set_theme(this: i64, style: i64) -> i64 {
    if object::extends(unsafe { object::class_of(this) }, object::id(abi::CONTEXT_WRAPPER)) {
        unsafe { set_word(this, THEME, crate::resources::new_theme(style as u32)) };
    }
    0
}
