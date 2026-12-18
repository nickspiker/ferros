//! The page's boot checklist: the names the boot path marks its steps by.
//! The device draws them as the boot ring (checklist.rs over the scanned buffer); the page's ring is not drawn from here yet, so a step marked is a step not shown. To do with the display step: checklist.rs itself over the page's buffer.

#[derive(Clone, Copy)]
#[repr(u8)]
pub enum Step {
    Repeater,
    Panel,
    Board,
    Disk,
    Log,
    Ira,
    Vault,
    Verify,
    Protect,
    Slot,
    Settings,
    Wairua,
    Init,
    Kohi,
}

pub fn step(_s: Step) {}

pub fn dot(_n: u32) {}

/// The ring's items the wairua marks itself on.
#[derive(Clone, Copy)]
pub enum Item {
    Wairua,
}

pub fn mark_interim(_i: Item) {}

pub fn suffix(_i: Item, _s: &[u8]) {}
