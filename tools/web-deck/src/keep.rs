//! What the demo device keeps: the device's own vault, over two block devices.
//! - **What is the device's**: all of the storage. manifestus is the vault's engine (the spine, the root ring of 2^8 blocks, the tract, write, read back, then the second copy), and ferros_store its values (a head and its pieces, each sealed with XChaCha20-Poly1305 under the domain's key, addressed under the domain's address key). The first value kept is the device's own too: the wallpaper seed as ahau keeps it (ferros_kept::secret, the document `ahau.wallpaper`).
//! - **What is this file's**: where the keys come from. On a device the kernel issues a domain's two keys from the identity's root, which the hardware holds; here both are BLAKE3 key derivations of the demo device's seed, which is made from the handle typed (web.rs). So the handle is the only thing that opens what is kept, and a seal here is as strong as the handle is hard to guess, which the page says.
//! - **Bound**: a vault with anything in it is a bound device. The handle that opens it is the one whose keys find `ahau.wallpaper` and whose wallpaper seed it holds; any other finds nothing, and is denied.
//! No browser here: the two devices are the caller's (opfs.rs in a browser, memory in the tests).

use ferros_kept::secret::{self, Kind};
use ferros_store::{Domain, Nonces, Store};
use manifestus::{BlockDev, DeletePolicy, Mirror, Vault};

/// The root ring's length as a power of two (owner, 2026-12-10: ring 2^8).
pub const RING_LOG2: u8 = 8;
/// The blocks a new device starts with: the ring and as much again for the tract, the least genesis takes with room to write; the engine grows the tract from there as it is used.
pub const FIRST_BLOCKS: u64 = 1 << (RING_LOG2 + 1);

/// The contexts the domain's two keys are derived under.
const ADDRESS_CONTEXT: &str = "ferros.org demo 2026-12-16 vault address key";
const SEAL_CONTEXT: &str = "ferros.org demo 2026-12-16 vault sealing key";

/// The wallpaper seed's name, as the device names it: the scope `ahau.` and the value `wallpaper`.
const WALLPAPER: &[u8] = b"ahau.wallpaper";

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
    fn binds_then_takes_its_seed_alone_across_a_reload() {
        let (a, b) = (Mem::new(), Mem::new());
        let (mine, other) = ([3u8; 32], [4u8; 32]);
        {
            let mut k = Keep::open(a.clone(), b.clone(), Count(0), now).expect("a new vault");
            assert!(!k.bound());
            assert_eq!(k.unlock(&mine), Ok(Unlocked::Bound));
            assert!(k.bound());
        }
        // The same blocks again, as a reload finds them.
        let mut k = Keep::open(a.clone(), b.clone(), Count(1 << 32), now).expect("the vault again");
        assert!(k.bound());
        assert_eq!(k.unlock(&other), Ok(Unlocked::Denied));
        assert!(k.domain.is_none());
        assert_eq!(k.unlock(&mine), Ok(Unlocked::Opened));
        assert!(k.domain.is_some());
        // The two copies hold the same blocks: the second is the first's mirror.
        assert!(*a.0.lock().unwrap() == *b.0.lock().unwrap());
    }
}
