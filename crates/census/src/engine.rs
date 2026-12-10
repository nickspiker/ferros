//! The vault process's side of the vault's census (feature `engine`; payloads/vault `census`), over the engine itself so the host runs the same code against a vault in files (tests/vault_host.rs).
//!
//! - `take`: the census from the engine's own bookkeeping, what it holds in memory and the clips' table: no block is read for it.
//! - `classify` and `Tally`: what the plaintext scan makes of each 4 KiB block it reads, and the count and the list it keeps.
//!
//! What is meant to be in the clear on the vault process's disk is one thing only: the engine's own envelope.
//! Every block the engine writes (a spine entry, an index node, a leaf, a furrow) starts with VSF's magic and the hash of its body, then its fields: the key it is kept under (a hash), its place, and its value, which for everything the vault process stores is ciphertext sealed by ferros_store.
//! So a block that starts with the magic is told apart here: the engine's own with a value that does not start with the magic (counted, not named), the engine's own with a value that does (named: a value kept in the clear), and any other (named).
//! The seed and the boot images, the other places meant to be in the clear, lie outside the vault process's windows: it cannot read them, and this scan says nothing of them.

use crate::vault::{clip_runs, ring_runs, Area, Events, Finding, Found, Run, Scan, ScanState, Tenant, VaultCensus};
use alloc::vec::Vec;
use manifestus::{Block, BlockDev, Extents, Vault};
use vsf::decoding::parse::parse;
use vsf::VsfType;

/// The census of a vault of two rings of `half` blocks each and a clips area of `clips` blocks whose table is `extents` (None when it did not read), with the events counted since the process started.
/// None when the engine's numbers do not describe a ring or the table's extents do not lie in the area (`ring_runs`, `clip_runs`): a bug in the engine or a table of another area, never guessed around.
pub fn take<A: BlockDev, B: BlockDev>(v: &mut Vault<A, B>, half: u64, clips: u64, extents: Option<&Extents>, events: Events) -> Option<VaultCensus> {
    let st = v.engine_stats();
    let (hashed, by_position) = v.live_counts();
    let ring = ring_runs(half, v.tract_base(), st.tract_blocks, st.plow, st.reap)?;
    let mut runs: Vec<Run> = Vec::with_capacity(ring.len() * 2);
    // Both rings hold the same blocks at the same places: the engine writes every block to each.
    runs.extend_from_slice(&ring);
    runs.extend_from_slice(&ring);
    let mut owners: Vec<[u8; 32]> = Vec::new();
    match extents {
        Some(t) => {
            // Each extent's owner by its place among the owners met so far: a search of a list as long as the domains that hold clips, a handful.
            let mut placed = Vec::with_capacity(t.list().len());
            for e in t.list() {
                let at = match owners.iter().position(|o| *o == e.owner) {
                    Some(at) => at,
                    None => {
                        owners.push(e.owner);
                        owners.len() - 1
                    }
                };
                placed.push((e.first, e.blocks, at as u64));
            }
            runs.extend(clip_runs(clips, placed.into_iter())?);
        }
        None => crate::vault::push(&mut runs, clips, Tenant::Unread, None),
    }
    Some(VaultCensus {
        block: st.block_bytes,
        generation: st.generation,
        copies: if v.degraded() { 1 } else { 2 },
        settled: v.settled(),
        tract: st.tract_blocks,
        live: (hashed + by_position) as u64,
        plow: st.plow,
        reap: st.reap,
        events,
        areas: alloc::vec![(Area::RingA, half), (Area::RingB, half), (Area::Clips, clips)],
        owners,
        runs,
    })
}

/// What the scan makes of one block.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Seen {
    /// All zeros.
    Zero,
    /// It does not start with VSF's magic and is not all zeros: ciphertext, or anything else.
    Opaque,
    /// The engine's own sealed block, its value (if it has one) not starting with the magic.
    Sealed,
    /// The engine's own sealed block whose value starts with the magic, and the key it is kept under.
    Value(Option<[u8; 32]>),
    /// It starts with the magic and is no sealed block of the engine's.
    Bare,
}

/// One block read. Pure: the same block is always seen alike, wherever it lies.
pub fn classify(block: &Block) -> Seen {
    let magic = manifestus::ring::MAGIC;
    if block[..4] != magic {
        return if block.iter().all(|&b| b == 0) { Seen::Zero } else { Seen::Opaque };
    }
    // The engine's seal: the magic, the hash of the body, the header's end, and the body hashing to it (manifestus `sealed_hp`, the reap's own test).
    if manifestus::sealed_hp(block).is_none() {
        return Seen::Bare;
    }
    // The fields, as the engine lays them (manifestus hamt.rs `begin_block`, `put_field`): the schema's name, then a name and a value each, to the zero padding.
    let mut at = 4;
    if parse(block, &mut at).is_err() {
        return Seen::Sealed;
    }
    at += 1;
    if parse(block, &mut at).is_err() {
        return Seen::Sealed;
    }
    let mut key = None;
    // WHY the `get`: `at` is moved by the parser over bytes read from the disk, and the seal is an unkeyed hash anyone can make. PROOF: a block whose last field ends at its last byte leaves `at` at 4096, and indexing there panics, which in the vault process ends the vault.
    while block.get(at) == Some(&b'd') {
        let Ok(VsfType::d(name)) = parse(block, &mut at) else { break };
        let Ok(value) = parse(block, &mut at) else { break };
        match (name.as_str(), value) {
            ("key", VsfType::hp(k)) => key = k.as_slice().try_into().ok(),
            ("v", VsfType::v(_, bytes)) if bytes.starts_with(&magic) => return Seen::Value(key),
            _ => {}
        }
    }
    Seen::Sealed
}

/// The scan's count and list as it reads: every block fed once, in order within an area.
pub struct Tally {
    pub scan: Scan,
    /// The key of the engine's own table of the clips' extents, which it keeps in the clear (manifestus `extent::table_key`): named as itself.
    table: [u8; 32],
}

impl Tally {
    /// A scan of `total` blocks begun at `began` (Eagle time in oscillations).
    pub fn new(total: u64, began: i64) -> Tally {
        Tally { scan: Scan { state: ScanState::Running, began, total, ..Scan::default() }, table: manifestus::extent::table_key() }
    }

    /// Block `at` of `area` read: counted, and named when it is a find, joined to the find before it when it is the next block and alike.
    /// False when the device has no memory for another find: the scan stops there (`ScanState::Refused`), what it found standing.
    pub fn feed(&mut self, area: Area, at: u64, block: &Block) -> bool {
        let (kind, key) = match classify(block) {
            Seen::Zero => {
                self.scan.zero += 1;
                self.scan.read += 1;
                return true;
            }
            Seen::Opaque => {
                self.scan.opaque += 1;
                self.scan.read += 1;
                return true;
            }
            Seen::Sealed => {
                self.scan.sealed += 1;
                self.scan.read += 1;
                return true;
            }
            Seen::Bare => (Found::Bare, None),
            Seen::Value(Some(k)) if k == self.table => (Found::Table, Some(k)),
            Seen::Value(k) => (Found::Value, k),
        };
        match self.scan.found.last_mut() {
            Some(f) if f.area == area && f.kind == kind && f.key == key && f.first + f.blocks == at => f.blocks += 1,
            _ => {
                // A find more is memory more, and the vault process ends on a refused allocation: asked for first, so the scan ends instead and the vault serves on.
                if self.scan.found.try_reserve(1).is_err() {
                    self.scan.state = ScanState::Refused;
                    return false;
                }
                self.scan.found.push(Finding { area, first: at, blocks: 1, kind, key });
            }
        }
        self.scan.read += 1;
        true
    }

    /// The scan ended at `ended`: done when every block was read, else failed at the block it stands at (a state already set, the refusal, is kept).
    pub fn end(&mut self, ended: i64) {
        self.scan.ended = ended;
        if self.scan.state == ScanState::Running {
            self.scan.state = if self.scan.read == self.scan.total { ScanState::Done } else { ScanState::Failed };
        }
    }
}
