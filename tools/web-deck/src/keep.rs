//! What the demo device keeps: the device's own vault, over two block devices.
//! - **What is the device's**: all of the storage. manifestus is the vault's engine (the spine, the root ring of 2^8 blocks, the tract, write, read back, then the second copy), and ferros_store its values (a head and its pieces, each sealed with XChaCha20-Poly1305 under the domain's key, addressed under the domain's address key). The first value kept is the device's own too: the wallpaper seed as ahau keeps it (ferros_kept::secret, the document `ahau.wallpaper`).
//! - **What is this file's**: where the keys come from. On a device the kernel issues a domain's two keys from the identity's root, which the hardware holds; here both are BLAKE3 key derivations of the demo device's seed, which is made from the handle typed (web.rs). So the handle is the only thing that opens what is kept, and a seal here is as strong as the handle is hard to guess, which the page says.
//! - **Bound**: a vault with anything in it is a bound device. The handle that opens it is the one whose keys find `ahau.wallpaper` and whose wallpaper seed it holds; any other finds nothing, and is denied.
//! No browser here: the two devices are the caller's (opfs.rs in a browser, memory in the tests).

use crate::chrome::Sys;
use ferros_kept::secret::{self, Kind};
use vsf::file_format::{VsfHeader, VsfSection};
use vsf::VsfType;
use ferros_store::{Domain, Nonces, Store};
use manifestus::{BlockDev, DeletePolicy, Mirror, Vault};

/// The root ring's length as a power of two (owner, 2026-12-10: ring 2^8).
pub const RING_LOG2: u8 = 8;
/// The blocks a new device starts with: the ring and as much again for the tract, the least genesis takes with room to write; the engine grows the tract from there as it is used.
pub const FIRST_BLOCKS: u64 = 1 << (RING_LOG2 + 1);

/// The contexts the domain's two keys are derived under.
const ADDRESS_CONTEXT: &str = "ferros.org demo 2026-12-16 vault address key";
const SEAL_CONTEXT: &str = "ferros.org demo 2026-12-16 vault sealing key";

/// The contexts the device's own two keys are derived under: the kernel's store, which holds what the device keeps for itself before anyone has presented a handle.
/// On a device those keys come from its ira, which only its own chip can make; a page has no such thing, so here they are the same for every reader, and what is kept under them is sealed in form only. It holds one number, how long the last boot took.
const KERNEL_ADDRESS_CONTEXT: &str = "ferros.org demo 2026-12-16 kernel store address key";
const KERNEL_SEAL_CONTEXT: &str = "ferros.org demo 2026-12-16 kernel store sealing key";

/// The last boot's length, as the device's kernel names it (kernel checklist.rs `SPAN_KEY`): the document `boot`, one section `boot` with `span_us`.
const BOOT: &[u8] = b"boot";

/// A boot's length as that document: a complete VSF file stamped `now` (Eagle oscillations).
pub fn span_document(us: u64, now: i64) -> Option<Vec<u8>> {
    let mut s = VsfSection::new("boot");
    s.add_field("span_us", VsfType::u(us as usize, false));
    vsf::VsfBuilder::new().creation_time_oscillations(now).provenance_only().add_section_direct(s).build().ok()
}

/// The length read back from a document that is whole.
pub fn span_read(doc: &[u8]) -> Option<u64> {
    vsf::verification::is_original(doc).ok()?;
    let (h, end) = VsfHeader::decode(doc).ok()?;
    let sections = h.sections(doc, end).ok()?;
    sections.iter().find(|s| s.name == "boot")?.get_field("span_us")?.values.iter().find_map(|v| v.as_u64())
}

/// The wallpaper seed's name, as the device names it: the scope `ahau.` and the value `wallpaper`.
const WALLPAPER: &[u8] = b"ahau.wallpaper";

/// The deck's places, as the device's map names them: its scope `map.` and ferros_kept::deck's `deck`.
pub const DECK: &[u8] = b"map.deck";
/// The settings the chrome shows and changes (chrome.rs `Sys`), one document of the demo's own.
/// On a device each is a preference the kernel keeps (ferros_sys `PREF_BRIGHTNESS`, `PREF_SOUND`, the torch's level, `PREF_RADIOS_OFF`) and do not disturb is the identity's; a page has no kernel, so they are kept together here.
pub const SETTINGS: &[u8] = b"demo.settings";

/// The settings as a document: a complete VSF file, one section `settings`, stamped `now` (Eagle oscillations).
pub fn settings_document(sys: &Sys, now: i64) -> Option<Vec<u8>> {
    let mut s = VsfSection::new("settings");
    s.add_field("brightness", VsfType::u(sys.brightness as usize, false));
    s.add_field("sound", VsfType::u(sys.sound as usize, false));
    s.add_field("torch", VsfType::u(sys.torch as usize, false));
    s.add_field("quiet", VsfType::u0(sys.dnd));
    s.add_field("radios_off", VsfType::u(sys.radios_off as usize, false));
    vsf::VsfBuilder::new().creation_time_oscillations(now).provenance_only().add_section_direct(s).build().ok()
}

/// The settings read back from a document that is whole. None for anything else: a field missing or past its range (a sound mode there is none of).
pub fn settings_read(doc: &[u8]) -> Option<Sys> {
    vsf::verification::is_original(doc).ok()?;
    let (h, end) = VsfHeader::decode(doc).ok()?;
    let sections = h.sections(doc, end).ok()?;
    let s = sections.iter().find(|s| s.name == "settings")?;
    let byte = |name: &str| s.get_field(name)?.values.iter().find_map(|v| v.as_u64()).and_then(|v| u8::try_from(v).ok());
    Some(Sys { brightness: byte("brightness")?, sound: byte("sound").filter(|m| *m < 3)?, torch: byte("torch")?, dnd: byte("quiet")? != 0, radios_off: byte("radios_off")? })
}

/// What presenting a seed did.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Unlocked {
    /// Nothing was kept: the device is now bound to this seed.
    Bound,
    /// The seed is the one the device is bound to.
    Opened,
    /// The device is bound to another.
    Denied,
}

pub struct Keep<A: BlockDev, B: BlockDev, N: Nonces> {
    store: Store<A, B, N>,
    /// Eagle time in oscillations, as the store stamps its documents.
    clock: fn() -> i64,
    /// The identity's domain, once its seed has opened the device: what every later value is kept under.
    pub domain: Option<Domain>,
}

impl<A: BlockDev, B: BlockDev, N: Nonces> Keep<A, B, N> {
    /// The vault on the two devices: opened where there is one, made where both are empty (the engine's open ladder). `now` is Eagle time in oscillations.
    pub fn open(a: A, b: B, nonces: N, now: fn() -> i64) -> Result<Self, String> {
        let vault = Vault::open(Mirror::new(a, b), RING_LOG2, now(), DeletePolicy::UnlinkOnly).map_err(|e| format!("the vault did not open: {e}"))?;
        Ok(Keep { store: Store::new(vault, nonces, now), clock: now, domain: None })
    }

    /// Whether anything is kept: a device with a vault that holds something is bound.
    pub fn bound(&mut self) -> bool {
        self.store.engine().live_blocks() > 0
    }

    /// The device seed presented: binds an empty device to it, opens a device bound to it, and is denied by a device bound to another.
    pub fn unlock(&mut self, device: &[u8; 32]) -> Result<Unlocked, String> {
        let d = Domain { addr: blake3::derive_key(ADDRESS_CONTEXT, device), seal: blake3::derive_key(SEAL_CONTEXT, device) };
        let seed = ahau_core::wallpaper_seed(device);
        if !self.bound() {
            let doc = secret::build(Kind::WallpaperSeed, &seed, (self.clock)()).ok_or("the wallpaper seed's document was not made")?;
            self.store.put(&d, WALLPAPER, &doc).map_err(|e| format!("the vault did not take the first value: {e:?}"))?;
            self.domain = Some(d);
            return Ok(Unlocked::Bound);
        }
        // Another seed's keys address nothing here, or open nothing: either way this is not the seed.
        let held = self.store.get(&d, WALLPAPER).ok().flatten().and_then(|doc| secret::parse(Kind::WallpaperSeed, &doc));
        if held.is_some_and(|h| ahau_core::same(&h, &seed)) {
            self.domain = Some(d);
            Ok(Unlocked::Opened)
        } else {
            Ok(Unlocked::Denied)
        }
    }

    /// The device's own domain (the kernel's store).
    fn kernel() -> Domain {
        Domain { addr: blake3::derive_key(KERNEL_ADDRESS_CONTEXT, &[]), seal: blake3::derive_key(KERNEL_SEAL_CONTEXT, &[]) }
    }

    /// The last boot's length, microseconds, when the device kept one: read at the boot, before any handle, as the kernel reads it right after its vault opens.
    pub fn span(&mut self) -> Option<u64> {
        self.store.get(&Self::kernel(), BOOT).ok().flatten().and_then(|doc| span_read(&doc))
    }

    /// This boot's length kept for the next one's scale. A device no one is bound to keeps nothing, this included: its vault stays empty, which is what says it is unbound.
    pub fn put_span(&mut self, us: u64) -> Result<(), String> {
        if !self.bound() {
            return Ok(());
        }
        let doc = span_document(us, (self.clock)()).ok_or("the boot's document was not made")?;
        self.store.put(&Self::kernel(), BOOT, &doc).map_err(|e| format!("the vault did not take the boot's length: {e:?}"))
    }

    /// A value kept under the identity's domain, written thru to both copies before this returns, as every write on the device is. Refused until a seed has opened the device.
    pub fn put(&mut self, name: &[u8], doc: &[u8]) -> Result<(), String> {
        let d = self.domain.as_ref().ok_or("no handle has opened this device")?;
        self.store.put(d, name, doc).map_err(|e| format!("the vault did not take the value: {e:?}"))
    }

    /// The value kept under `name`: None when there is none, or no seed has opened the device.
    pub fn get(&mut self, name: &[u8]) -> Option<Vec<u8>> {
        let d = self.domain.as_ref()?;
        self.store.get(d, name).ok().flatten()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use manifestus::block::{Block, BLOCK};

    /// A block device in memory, shared so a test can open the same blocks twice (a reload).
    #[derive(Clone)]
    struct Mem(std::sync::Arc<std::sync::Mutex<Vec<Block>>>);

    impl Mem {
        fn new() -> Mem {
            Mem(std::sync::Arc::new(std::sync::Mutex::new(vec![[0u8; BLOCK]; FIRST_BLOCKS as usize])))
        }
    }

    impl BlockDev for Mem {
        fn block_count(&self) -> u64 {
            self.0.lock().unwrap().len() as u64
        }
        fn read(&mut self, lba: u64, buf: &mut Block) -> manifestus::Result<()> {
            *buf = self.0.lock().unwrap()[lba as usize];
            Ok(())
        }
        fn write(&mut self, lba: u64, buf: &Block) -> manifestus::Result<()> {
            self.0.lock().unwrap()[lba as usize] = *buf;
            Ok(())
        }
        fn flush(&mut self) -> manifestus::Result<()> {
            Ok(())
        }
        fn grow(&mut self, new_blocks: u64) -> manifestus::Result<()> {
            self.0.lock().unwrap().resize(new_blocks as usize, [0u8; BLOCK]);
            Ok(())
        }
    }

    struct Count(u64);
    impl Nonces for Count {
        fn nonce(&mut self) -> [u8; 24] {
            self.0 += 1;
            let mut n = [0u8; 24];
            n[..8].copy_from_slice(&self.0.to_le_bytes());
            n
        }
    }

    fn now() -> i64 {
        1
    }

    #[test]
    fn the_settings_come_back() {
        let sys = Sys { brightness: 40, sound: 2, torch: 200, dnd: true, radios_off: 5 };
        let doc = settings_document(&sys, 1).expect("the settings make a document");
        assert_eq!(settings_read(&doc), Some(sys));
        assert_eq!(settings_read(&doc[..doc.len() - 1]), None);
    }

    #[test]
    fn binds_then_takes_its_seed_alone_across_a_reload() {
        let (a, b) = (Mem::new(), Mem::new());
        let (mine, other) = ([3u8; 32], [4u8; 32]);
        {
            let mut k = Keep::open(a.clone(), b.clone(), Count(0), now).expect("a new vault");
            assert!(!k.bound());
            // Unbound, the boot's length is not kept: nothing is written before a handle is presented.
            assert_eq!(k.put_span(1), Ok(()));
            assert!(!k.bound() && k.span().is_none());
            assert_eq!(k.unlock(&mine), Ok(Unlocked::Bound));
            assert!(k.bound());
            assert_eq!(k.put(b"map.deck", b"the places"), Ok(()));
        }
        // The same blocks again, as a reload finds them.
        let mut k = Keep::open(a.clone(), b.clone(), Count(1 << 32), now).expect("the vault again");
        assert!(k.bound());
        assert_eq!(k.unlock(&other), Ok(Unlocked::Denied));
        assert!(k.domain.is_none());
        // The device's own number is read with no handle, and a denied handle changes nothing of it.
        assert_eq!(k.span(), None);
        assert_eq!(k.put_span(412_000), Ok(()));
        assert_eq!(k.span(), Some(412_000));
        // Denied, the device gives nothing and takes nothing.
        assert!(k.get(b"map.deck").is_none() && k.put(b"map.deck", b"another's").is_err());
        assert_eq!(k.unlock(&mine), Ok(Unlocked::Opened));
        assert!(k.domain.is_some());
        assert_eq!(k.get(b"map.deck").as_deref(), Some(&b"the places"[..]));
        assert!(k.get(b"timer.timer").is_none());
        // The two copies hold the same blocks: the second is the first's mirror.
        assert!(*a.0.lock().unwrap() == *b.0.lock().unwrap());
    }
}
