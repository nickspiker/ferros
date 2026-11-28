//! android.app: `Activity`, whose content view the host draws.

use crate::object::{set_word, word};

/// `Activity`'s area: word 0 its content view (0 until `setContentView`).
const CONTENT: usize = 0;

/// `android.app.Activity.<init>()V`.
///
/// # Safety
/// `this` is an Activity object (all these: their receiver is one).
pub unsafe fn activity_init(this: i64) -> i64 {
    unsafe { set_word(this, CONTENT, 0) };
    0
}

/// `android.app.Activity.onCreate(Landroid/os/Bundle;)V`: the super call an app's own `onCreate` makes; nothing of the activity's needs setting up here yet.
pub fn activity_on_create(_this: i64, _saved: i64) -> i64 {
    0
}

/// `android.app.Activity.setContentView(Landroid/view/View;)V`: the view the host lays out, draws and hands the touches to.
///
/// # Safety
/// As `activity_init`.
pub unsafe fn activity_set_content_view(this: i64, view: i64) -> i64 {
    unsafe { set_word(this, CONTENT, view) };
    0
}

/// The activity's content view, 0 for none.
///
/// # Safety
/// As `activity_init`.
pub unsafe fn content_view(activity: i64) -> i64 {
    unsafe { word(activity, CONTENT) }
}
