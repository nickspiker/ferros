//! Ferros kernel, the demo build: the same kernel for a browser page (owner, 2026-12-18: "Production, development and demo").
//! main.rs is the device's root (the vectors, the boot from ABL, the hardware's own files); this is the page's root over the same files, each named here as it is there.
//! What stands under them is `machine` (machine/page.rs) and the stand-ins in page/, each offering only what the kept files call.

#![no_std]
#![no_main]

extern crate alloc;

mod machine;
mod process;
mod frames;
mod settings;
mod zone;
mod lang;
mod base;
mod follow;
mod devsched;
mod schedrule;
mod oracle;
mod system;
mod kheap;
mod kvault;
mod flashlog;
mod update;
mod session;
mod proving;
mod onevault;
mod ptlink;
mod frp;
mod sources;
mod text;
mod ufs_device;
mod vault_boot;
mod sensorlink;
#[path = "page/platform.rs"]
mod platform;
#[path = "page/board.rs"]
mod board;
#[path = "page/keys.rs"]
mod keys;
mod rtc;
mod glass;
mod wairua;
mod slot;
mod partfs;
mod irqarm;
mod pcie_guard;
mod restart;
mod install;
#[path = "page/ira.rs"]
mod ira;
#[path = "page/kohi.rs"]
mod kohi;
#[path = "page/thermal.rs"]
mod thermal;
#[path = "page/checklist.rs"]
mod checklist;
