//! The person's identity space on this device (docs/IDENTITY-SPACE.md; ferros_space over fgtw::space): what of theirs follows them across their fleet, kept here, joined to the device's own copy, and handed to their other devices and to fgtw.org.
//!
//! - **Kept** in this service's scope, the person's class: `fgtw.space` (the space, a VSF document) and `fgtw.space_base` (the baseline: what this device's copy held when it last agreed with the space; device-local, never sent). Neither is a root: they stay whatever unlock-at-boot says.
//! - **First, a pull.** Once the device is a member with the fleet key, the space is asked of every fleet device heard (`space_want`) and of fgtw.org (`space_get`). The device's own copy is joined to it only after fgtw.org answered (a space, none, or no slot yet) or a fleet device's copy arrived: before that, a fresh device's empty copy holds nothing of the person, and its defaults (all off) must not go out as their choice.
//! - **Then on an event** (the first settle, op 34's doorbell, a copy merged in; every 4 s until the doorbell replaced it) the device's copy (kists.list, map.place.*, map.view) is joined to the space (ferros_space::sync): the person's changes here go into the space, the space's into the copy. A change goes to every fleet device heard (`space_push`) and to fgtw.org (pulled, merged, put back, so a sibling's copy there is never written over).
//! - **Every 64 s** fgtw.org is asked again, for a sibling's change made where this device could not hear it.
//! - **The map** reads the generation (op 17), bumped whenever the device's copy was written from the space, and reloads its circles; the Fleet page's switch "sync this device's deck" is op 18.
//! - **The person's zone** (the registry's "time zone"; owner, 2026-11-10: "it's per identity, you can uncheck and set per device tho"): chosen on the clock page of a device that follows it (op 22), and written to the kernel (SYS_ZONE op 4) at every join where it changed, never read back from the kernel (settings flow identity to device only). Whether this device follows it is the device's own switch, kept by the kernel.
//! - **The person's language** (the registry's "language"), as the zone: chosen on the language page of a device that follows it (op 23), written to the kernel (SYS_LANG op 2) at every join where it changed, never read back.
//! - **Do not disturb** (the registry's "do not disturb"; owner, 2026-11-11: "a fleet/identity preference so it follows the person"): switched on the quick row of any device (op 24), written to the kernel (preference 40) at every join where it changed, never read back. No device keeps its own.

//! - **The person's kept tags** (the registry's "kept NFC tag"; docs/AUTH.md "A tag is the person's"; owner, 2026-12-06: "my glasses should likely unlock my phone unless I re-register"): kept from the NFC page of any device (op 42), forgotten there (op 44), listed with whether each opens this device (op 43).
//! At each join this device's kernel makes its own wrap for every tag in the list it has none for (SYS_UNLOCK op 7, the same `tag_keep` as the page's add) and lets its wrap go for every tag forgotten (op 8 by UID), so a tag kept on one device opens every device of the person's after that device's first attest.

//! - **The person's WiFi networks** (the registry's "WiFi network"; docs/WIFI.md "Networks that travel with the identity"; owner, 2026-12-07: "Obviously that stays with our identiy once connected"): at each join this device's list of them (`wifi.cred`, the WiFi driver's, read and written thru the `wifi.` scope) is joined to the space (`space_wifi`, ferros_space::wifi): one joined here is sealed into its fact, one forgotten here is the fact's tombstone, and a sibling's lands in the list for the driver to join as any kept network.
//! A passphrase is in this process only for the length of that join, in the list as read and as written, and is overwritten after; in the space it is only ever sealed under a key of the fleet key.
//! The device's own list (`wifi.net`, networks joined while nobody was attested) is read at the same join: every network of it that has joined and that the person does not hold is copied into theirs, whoever attested before (docs/WIFI.md "The device's networks at attest").
//! A forget of the network joined now, or a disconnect from it, is asked of this service first (op 47, `space_wifi_ahead`): it goes to the fleet while the link is up, to fgtw.org when no fleet device acknowledges, and the map tells the driver as soon as one of them holds it.
//! Every join and every forget carries its Eagle time and the later one stands (ferros_space::wifi `sync`); the device's own entry takes the person's newer passphrase at the same join.

//! - **The person key** (docs/FACETS.md D0, D1; fgtw::person): opened from the space with the fleet key at each join once the first pull is done, minted here when the identity has none (its first device to run this), sealed again under a new fleet key after a shrink, and handed to the kernel (SYS_UNLOCK op 10), which derives each kist's alias from it. Held in RAM only; in the space it is only ever sealed under the fleet key.

use super::*;
use ferros_space::space::{Baseline, Sealed, Space};
use ferros_space::{KindKey, Scope};

/// Grant slot 9: the vault scope `map.` (the arrangement and the view); 10: the vault scope `kists.` (the person's list).
pub const S_MAP: u64 = 9;
pub const S_KISTS: u64 = 10;

/// Grant slot 12: the vault scope `wifi.` (init's slot 43, the WiFi driver's own; since 2026-12-11), for the two lists of networks: `cred`, the person's, and `net`, the device's own, which is copied from at each join and loses a network the person forgot. The chip's files in the same scope are never read here.
pub const S_WIFI: u64 = 12;
/// The person's list of networks in the `wifi.` scope (payloads/pcie1 `LISTS`).
const WIFI_LIST: &[u8] = b"cred";
/// The device's own list of networks in the same scope: those joined while nobody was attested.
const WIFI_DEVICE: &[u8] = b"net";

const SPACE_KEY: &[u8] = b"space";
const BASE_KEY: &[u8] = b"space_base";
/// How often the device's copy is joined to the space, and fgtw.org asked again (µs).
const LOCAL_US: u64 = 4_000_000;
const SEED_US: u64 = 64_000_000;
/// The most times the first pull's wait doubles while fgtw.org does not answer (`retry_us`): 16 s up to 2^6 times that, about 17 minutes.
const MISS_SHIFT_MAX: u8 = 6;
/// How long the fleet devices asked for a newer fan-out (`fanout_req`) have before fgtw.org is asked (µs, 2^23, about 8.4 s). A deadline, not a poll: a sibling with nothing newer stays silent by the protocol (fgtw 7785592 answers only a strictly newer fan-out), so its silence can be read only by a time. It covers a transfer's retries in Photon Transport (a SPEC tried again at half a second, doubling) and the sibling's own pass; fgtw.org comes sooner when every ask was given up (`space_ask_sent`).
const ASK_US: u64 = 1 << 23;

/// What was last said of the person key: nothing yet, opened (or minted) and held, sealed under a fleet key this device does not hold, a mint refused for want of an egg, the kernel refused it.
const P_NONE: u8 = 0;
const P_HELD: u8 = 1;
const P_ELSEWHERE: u8 = 2;
const P_NO_EGG: u8 = 3;
const P_KERNEL: u8 = 4;
const P_MINT_HELD: u8 = 5;

/// Set at build time (FGTW_NO_MINT=1): this build never mints a person key (`space_person`).
const NO_MINT: bool = option_env!("FGTW_NO_MINT").is_some();
/// How many timing samples the payload's own jitter egg takes (`jitter_egg`).
const JITTER_SAMPLES: usize = 1 << 10;

/// The sync's state, in the client.
pub struct SpaceSync {
    pub space: Space,
    base: Baseline,
    /// Loaded from the vault (once the person is present).
    loaded: bool,
    /// The first pull is done: fgtw.org answered, or a fleet device's copy arrived. Until then the device's copy is not joined.
    pub settled: bool,
    /// The digest fgtw.org was last seen or made to hold, and the one last handed to the fleet.
    seed_digest: [u8; 32],
    fleet_digest: [u8; 32],
    last_seed_us: u64,
    /// Bumped whenever the device's copy was written from the space: the map reloads its circles when it moves (op 17).
    generation: u32,
    /// Said once: no clock, no slot at fgtw.org.
    said_clock: bool,
    said_slot: bool,
    /// The last join failed and said why: said again only once one has succeeded (a vault that refuses every 4 s would otherwise fill the console).
    said_join: bool,
    /// The places and the view last said to be kept out of the sync (ferros_space::KeptOut: present, not a document this build reads): said again only when they change.
    said_out: Vec<Vec<u8>>,
    /// The person's zone as last written to the kernel (SYS_ZONE op 4): None not yet, Some(None) the person has chosen none.
    zone_told: Option<Option<(bool, alloc::string::String)>>,
    said_zone: bool,
    /// The person's language as last written to the kernel (SYS_LANG op 2): None not yet, Some(None) the person has none.
    lang_told: Option<Option<[u8; 3]>>,
    said_lang: bool,
    /// The person's number base as last written to the kernel (SYS_BASE op 2): None not yet, Some(None) the person has none.
    base_told: Option<Option<u8>>,
    said_base: bool,
    /// Do not disturb as last written to the kernel (preference 40): None not yet, Some(None) the person has never switched it.
    dnd_told: Option<Option<bool>>,
    said_dnd: bool,
    /// The settings that follow the person (ahau_core::follow `ALL`), each as last written to the kernel (SYS_FOLLOW op 0): None not yet, Some(None) the person has none.
    follow_told: [Option<Option<u64>>; ahau_core::follow::COUNT],
    /// The kists' sound as last written to the kernel (SYS_FOLLOW op 3): thing, level, muted. As many as the person has set.
    kist_sound_told: Vec<([u8; 32], u8, bool)>,
    said_follow: bool,
    /// The person key (docs/FACETS.md D0), opened from the space or minted here, with its mint stamp: in RAM only, as the roots, wiped with the identity (`forget_identity`). Never handed to any kist; the kernel gets it (SYS_UNLOCK op 10) and derives the aliases.
    pub person: Option<([u8; 32], i64)>,
    /// The id of the person key last handed to the kernel; None not yet (or since the kernel locked).
    person_told: Option<[u8; 32]>,
    /// What was last said of the person key (`P_*`), so each state is said once.
    person_said: u8,
    /// What was last said of the pull's three conditions (`space_ready`: the handle proof, bound, the fleet key), one bit each; 8 before the first line. Said on a change only (2026-11-17: a launch waited on readiness and nothing said why).
    said_ready: u8,
    /// Tries of the first pull at fgtw.org so far, said with each.
    pull_tries: u32,
    /// The first pull's wait for the network said.
    said_no_net: bool,
    /// The key fingerprint of a copy (fgtw.org's or a sibling's) that did not open here: while Some, nothing of ours is pushed to fgtw.org (G2, docs/IDENTITY-SPACE.md).
    pub held: Option<[u8; 32]>,
    /// The key fingerprint of a copy the published fan-out was read for (`space_rekey`) and held nothing to adopt (none newer, or no wrap for this device), and the fingerprint of the key held here then. While both still stand the first pull is not asked again on a timer: an event asks again (`space_wake`; the key changing lifts it by itself).
    checked: Option<([u8; 32], [u8; 32])>,
    /// The device's copy changed (fgtw op 34: the map or the stower wrote it): joined at the next pass. Also set by a copy merged in and by the first settle: the join runs on these, never on a timer.
    pub copy_rang: bool,
    /// The fleet devices asked for their fan-out (`fanout_ask`) for a copy sealed under `slot` while the key held here was `ours`: the frames' BLAKE3 (one per device asked), how many were given up, and when fgtw.org is asked instead (`ASK_US`).
    asking: Option<Asking>,
    /// fgtw.org's failures in a row (a pull or a fan-out read), since it last answered: the first pull's wait doubles with each (`retry_us`).
    misses: u8,
    /// A change the person made on this device (a map op: the base, the language, the zone, do not disturb, the deck switch, a person or a kist's people) owes fgtw.org a push: made at the next pass, after the caller has its answer (`space_seed_soon`).
    pub seed_owed: bool,
    /// The person's kept tags followed here (`space_tags`): which wraps the kernel was asked for this session.
    /// Gone with the lock, as the rest.
    tags: ferros_space::TagFollow,
    /// Tags kept on this device's page before the space could take them (before the first pull): their wraps made, their facts written at the first join.
    tags_owed: Vec<Vec<u8>>,
    /// The kernel refused a wrap: said once a session.
    said_tags: bool,
    /// What was last said of the person's list of networks when it could not be joined (`space_wifi`): 0 nothing, 1 the vault refused the read, 2 not a list, 3 the vault refused the write, 4 the list could not be made. Said again only when it changes.
    said_wifi: u8,
    /// How many of the person's WiFi facts were last said to be stamped later than this device's clock (`space_wifi`).
    said_wifi_future: usize,
    /// A forget of the network joined now, or a disconnect from it, on its way to the fleet and fgtw.org before the map tells the driver (`space_wifi_ahead`): the map's call held until a fleet device or fgtw.org holds the change.
    ahead: Option<Ahead>,
}

/// A change to the network joined now going out ahead of the link's drop (`SpaceSync::ahead`): the map's held call, the frame sent to the fleet devices heard (its BLAKE3, the same for each device), what has been tried and how it ended (ferros_space::wifi `Hold`, which says when the link may drop), and when the map asked.
pub struct Ahead {
    tok: [u8; 32],
    frame: Option<[u8; 32]>,
    hold: ferros_space::wifi::Hold,
    asked_us: u64,
}

impl SpaceSync {
    pub fn new() -> SpaceSync {
        SpaceSync { space: Space::new(), base: Baseline::default(), loaded: false, settled: false, seed_digest: [0; 32], fleet_digest: [0; 32], last_seed_us: 0, generation: 0, said_clock: false, said_slot: false, said_join: false, said_out: Vec::new(), zone_told: None, said_zone: false, lang_told: None, said_lang: false, base_told: None, said_base: false, dnd_told: None, said_dnd: false, follow_told: [None; ahau_core::follow::COUNT], kist_sound_told: Vec::new(), said_follow: false, person: None, person_told: None, person_said: P_NONE, said_ready: 8, pull_tries: 0, said_no_net: false, held: None, checked: None, copy_rang: false, asking: None, misses: 0, seed_owed: false, tags: ferros_space::TagFollow::default(), tags_owed: Vec::new(), said_tags: false, said_wifi: 0, said_wifi_future: 0, ahead: None }
    }
}

/// A `fanout_req` out to the fleet devices heard (`SpaceSync::asking`).
pub struct Asking {
    slot: [u8; 32],
    ours: [u8; 32],
    sent: Vec<[u8; 32]>,
    failed: usize,
    until_us: u64,
}

/// The device's copy through this process's `map.` and `kists.` grants. A refused read is an error, never absent (ferros_space::Store).
pub(crate) struct VaultCopy {
    map: u64,
    kists: u64,
}

impl VaultCopy {
    fn cap(&self, s: Scope) -> u64 {
        match s {
            Scope::Map => self.map,
            Scope::Kists => self.kists,
        }
    }
}

/// A value read whole thru Store capability `c`: Ok(None) when absent, Err when refused (nobody present for the identity's names, or no grant), never one taken for the other.
pub(crate) fn read_whole(c: u64, key: &[u8]) -> Result<Option<Vec<u8>>, ()> {
    let mut piece = [0u8; STORE_PIECE];
    let total = match ferros_sys::store_read_at(c, key, 0, &mut piece) {
        ferros_sys::NOTHING => return Ok(None),
        ERR => return Err(()),
        n => n as usize,
    };
    let mut v = Vec::with_capacity(total);
    loop {
        // WHY the min: the last piece is shorter than a transfer.
        let n = (total - v.len()).min(STORE_PIECE);
        v.extend_from_slice(&piece[..n]);
        if v.len() >= total {
            return Ok(Some(v));
        }
        if ferros_sys::store_get_at(c, key, v.len(), &mut piece).is_none() {
            return Err(());
        }
    }
}

/// A value written whole thru Store capability `c`, in pieces when it is larger than one transfer. True when the vault took it.
pub(crate) fn write_whole(c: u64, key: &[u8], value: &[u8]) -> bool {
    if value.len() <= STORE_PIECE {
        return ferros_sys::store_set(c, key, value);
    }
    let mut ok = true;
    for (k, piece) in value.chunks(STORE_PIECE).enumerate() {
        let at = k * STORE_PIECE;
        ok &= ferros_sys::store_set_at(c, key, at, piece, at + piece.len() < value.len());
    }
    ok
}

impl ferros_space::Store for VaultCopy {
    fn get(&mut self, s: Scope, key: &[u8]) -> Result<Option<Vec<u8>>, ()> {
        read_whole(self.cap(s), key)
    }

    fn set(&mut self, s: Scope, key: &[u8], value: &[u8]) -> bool {
        write_whole(self.cap(s), key, value)
    }

    fn remove(&mut self, s: Scope, key: &[u8]) -> bool {
        ferros_sys::store_delete(self.cap(s), key).is_some()
    }
}

impl Client {
    pub(crate) fn copy(&self) -> VaultCopy {
        VaultCopy { map: cap(self.log.grants, S_MAP), kists: cap(self.log.grants, S_KISTS) }
    }

    /// The person's kind key (fgtw::space::kinds), derived one way from the fleet key held here: what every fact's kind is hashed under. None while no fleet key is held.
    pub(crate) fn kind_key(&self) -> Option<KindKey> {
        self.fleet_key.as_ref().map(ferros_space::kind_key)
    }

    /// The fleet's facts in hand: a member with the key.
    pub(crate) fn space_ready(&self) -> Option<([u8; 32], [u8; 32])> {
        match (self.hp, self.bound, self.fleet_key) {
            (Some(hp), true, Some(k)) => Some((hp, k)),
            _ => None,
        }
    }

    /// The space and its baseline from the vault, once.
    fn space_load(&mut self) {
        if self.space.loaded {
            return;
        }
        self.space.loaded = true;
        if let Some(doc) = self.store_get_whole(SPACE_KEY) {
            match Space::from_doc(&doc) {
                Ok(s) => self.space.space = s,
                Err(e) => {
                    self.log.put(b"fgtw: space: the kept copy does not read (");
                    self.log.put(e.as_bytes());
                    self.log.put(b"); starting from the fleet's");
                    self.log.line();
                }
            }
        }
        if let Some(doc) = self.store_get_whole(BASE_KEY) {
            if let Ok(b) = Baseline::from_doc(&doc) {
                self.space.base = b;
            }
        }
        self.log.put(b"fgtw: space: ");
        self.log.dec(self.space.space.entries().len() as u64);
        self.log.put(b" fact(s) kept here");
        self.log.line();
    }

    pub(crate) fn space_keep(&mut self) {
        let t = eagle();
        let (Ok(s), Ok(b)) = (self.space.space.to_doc(t), self.space.base.to_doc(t)) else { return };
        if !self.store_set_whole(SPACE_KEY, &s) || !self.store_set_whole(BASE_KEY, &b) {
            self.log.put(b"fgtw: space: the vault did not take the space");
            self.log.line();
        }
    }

    /// A sealed copy merged in (a sibling's, or fgtw.org's): the digest of that copy as it came; None when it does not open or read.
    fn space_take(&mut self, sealed: &Sealed, from: &[u8]) -> Option<[u8; 32]> {
        let (hp, key) = self.space_ready()?;
        let doc = match fgtw::space::open(sealed, &hp, &key) {
            Ok(d) => d,
            Err(e) => {
                self.log.put(b"fgtw: space: a copy from ");
                self.log.put(from);
                self.log.put(b" does not open: ");
                self.log.put(e.as_bytes());
                self.log.line();
                return None;
            }
        };
        let mut theirs = match Space::from_doc(&doc) {
            Ok(s) => s,
            // A copy of an earlier version (version 0's numbered kinds, before 2026-12-01): no reader takes it (owner: "no backwards compatibility"), so nothing of it is merged, and it counts as no copy: ours goes over it, at fgtw.org and at the sibling that sent it.
            // A copy that opens is never held back for a key (`space_hold`): holding pushes for it would leave every device waiting on a copy none of them reads.
            Err(_) if fgtw::space::version_of(&doc).is_some_and(|v| v < fgtw::space::VERSION) => {
                self.log.put(b"fgtw: space: a copy from ");
                self.log.put(from);
                self.log.put(b" is a version A#");
                self.log.dec(fgtw::space::version_of(&doc).unwrap_or(0));
                self.log.put(b" document, before kinds were keyed hashes: none of it taken; ours goes over it");
                self.log.line();
                return Some([0; 32]);
            }
            Err(e) => {
                self.log.put(b"fgtw: space: a copy from ");
                self.log.put(from);
                self.log.put(b" does not read: ");
                self.log.put(e.as_bytes());
                self.log.line();
                return None;
            }
        };
        // Its kinds under this device's kind key: a copy written under the fleet key before a rotation reads as the person's still.
        theirs.rekey(&ferros_space::kind_key(&key));
        let digest = theirs.digest();
        if self.space.space.merge(theirs) {
            self.log.put(b"fgtw: space: ");
            self.log.put(from);
            self.log.put(b"'s copy merged, ");
            self.log.dec(self.space.space.entries().len() as u64);
            self.log.put(b" fact(s)");
            self.log.line();
            self.space_keep();
            // Joined at once, not at the next tick: a reset device puts the person's deck back as soon as it has it.
            self.space.copy_rang = true;
        }
        Some(digest)
    }

    fn space_sealed(&mut self) -> Option<Sealed> {
        let (hp, key) = self.space_ready()?;
        let doc = self.space.space.to_doc(eagle()).ok()?;
        fgtw::space::seal(&doc, &hp, &key).ok()
    }

    /// fgtw.org's copy pulled and merged; with `put`, ours put back when it holds what the seed's lacks. Settles the first pull on any answer the seed gives (a copy, none, no slot yet); a seed that does not answer leaves it unsettled.
    pub(crate) fn space_seed(&mut self, put: bool) {
        let Some((hp, _)) = self.space_ready() else { return };
        if !self.net_up {
            if !self.space.settled && !self.space.said_no_net {
                self.space.said_no_net = true;
                self.log.put(b"fgtw: space: the first pull waits for the network");
                self.log.line();
            }
            return;
        }
        // Each try of the first pull said, with its time and how it ended (the lines below, or this one's answer time): from 2026-11-17, when a launch waited on readiness and nothing said whether fgtw.org was asked.
        let first = !self.space.settled;
        let asked = now_us();
        if first {
            self.space.pull_tries += 1;
            self.log.put(b"fgtw: space: the first pull, try A#");
            self.log.dec(self.space.pull_tries as u64);
            self.log.put(b": asking fgtw.org");
            self.log.line();
        }
        fgtw::set_clock(eagle());
        let (pulled, ip) = {
            let s = self.seed();
            let r = fgtw::client::pull_space_seen(&s, &hp);
            (r, s.ip.get())
        };
        self.seed_ip = ip;
        // The stored document as served, named by the push below (`prev`): fgtw.org takes ours only over that one.
        let seen = match &pulled {
            Ok(Some((_, seen))) => Some(*seen),
            _ => None,
        };
        let pulled = pulled.map(|p| p.map(|(s, _)| s));
        if first {
            self.log.put(b"fgtw: space: the first pull, try A#");
            self.log.dec(self.space.pull_tries as u64);
            self.log.put(b": fgtw.org ");
            self.log.put(match &pulled {
                Ok(Some(_)) => b"sent a copy".as_slice(),
                Ok(None) => b"keeps none",
                Err(_) => b"failed (the reason below)",
            });
            self.log.put(b" in A#");
            self.log.dec((now_us() - asked) / 1000);
            self.log.put(b" ms");
            self.log.line();
        }
        match pulled {
            Ok(Some(sealed)) => {
                self.seed_heard_us = now_us();
                // What the seed holds, as it came: what ours is compared with before a put.
                // A copy that does not open (sealed under a key this device does not hold, or unreadable) neither settles the first pull nor is pushed over: this device's pushes wait until it holds that key or a copy that opens comes (docs/IDENTITY-SPACE.md, G2; 2026-11-17, b925: the Pro pushed its copy over fgtw.org's, sealed under the key before a rotation).
                self.space.misses = 0;
                // Sealed under another fleet key: the published fan-out read for it, and the copy opened again once a newer key wrapped to this device is adopted (a rotation made elsewhere: the Pro, 2026-11-22, held the key from before a shrink and tried this pull every 16 s).
                let mut digest = self.space_take(&sealed, b"fgtw.org");
                if digest.is_none() && self.space_rekey(&sealed.kfp) {
                    digest = self.space_take(&sealed, b"fgtw.org");
                }
                let Some(digest) = digest else {
                    self.space_hold(&sealed.kfp, b"fgtw.org");
                    return;
                };
                self.space_release(b"a copy from fgtw.org opens");
                self.space.seed_digest = digest;
                if !self.space.settled {
                    self.space.settled = true;
                    self.space.copy_rang = true;
                    self.log.put(b"fgtw: space: fgtw.org's copy in hand; joining this device's copy to it");
                    self.log.line();
                }
            }
            Ok(None) => {
                self.seed_heard_us = now_us();
                self.space.misses = 0;
                if !self.space.settled {
                    self.space.settled = true;
                    self.space.copy_rang = true;
                    self.log.put(b"fgtw: space: fgtw.org keeps none for this identity yet");
                    self.log.line();
                }
                self.space.seed_digest = [0; 32];
            }
            Err(e) if e.contains("unknown_op") => {
                self.seed_heard_us = now_us();
                self.space.misses = 0;
                if !self.space.said_slot {
                    self.space.said_slot = true;
                    self.log.put(b"fgtw: space: fgtw.org has no space slot yet (fgtw-bootstrap space_put/space_get not deployed): the space stays on this device and its fleet");
                    self.log.line();
                }
                self.space.settled = true;
                self.space.copy_rang = true;
                return;
            }
            Err(e) => {
                self.log.put(b"fgtw: space: fgtw.org: ");
                self.log.put(e.as_bytes());
                self.log.line();
                self.space_missed();
                return;
            }
        }
        if put && self.space.held.is_none() && self.space.seed_digest != self.space.space.digest() {
            let Some(sealed) = self.space_sealed() else { return };
            // Signed with everything this device holds (Falcon and SLH-DSA beside Ed25519), as every other write to fgtw.org is: a fleet whose members declared them refuses a bare Ed25519 egg (`below_floor`), and until 2026-11-10 every push from here was refused so, the departure request with it. On the X3, as the binding request signs: SLH-DSA-128s takes seconds on a worker.
            ferros_sys::pin(ferros_sys::CORES_BIG);
            ferros_sys::sleep_until(now() + ferros_sys::freq() / 1000);
            let signing = now();
            let r = {
                let s = self.seed();
                fgtw::client::push_space_prev(&s, &hp, &self.keys, &sealed, seen.as_ref())
            };
            // The signature's time for the pass's line (`Lap`, main.rs): from here to the transport taking the signed request (`SEED_POSTED`), or the whole of it when the request never reached the transport (it did not build).
            let posted = crate::SEED_POSTED.load(core::sync::atomic::Ordering::Acquire);
            let signed = if posted >= signing { posted - signing } else { now() - signing };
            crate::PUSH_SIGN_TICKS.fetch_add(signed, core::sync::atomic::Ordering::AcqRel);
            ferros_sys::pin(0);
            match r {
                Ok(()) => {
                    self.space.seed_digest = self.space.space.digest();
                    self.log.put(b"fgtw: space: fgtw.org holds ours (");
                    self.log.dec(self.space.space.entries().len() as u64);
                    self.log.put(b" fact(s))");
                    // The heap after each push (a pull, a seal, a signature, a put): a time series of what the service holds, on an event it already says.
                    self.heap_said();
                    self.log.line();
                }
                Err(e) => {
                    self.log.put(b"fgtw: space: fgtw.org did not take ours: ");
                    self.log.put(e.as_bytes());
                    self.log.line();
                }
            }
        }
    }

    /// A copy from `from` that does not open here, sealed under the key `kfp` names: this device's pushes to fgtw.org held (`held`) until it holds that key or a copy that opens comes. Said when the held key changes.
    fn space_hold(&mut self, kfp: &[u8; 32], from: &[u8]) {
        if self.space.held != Some(*kfp) {
            self.log.put(b"fgtw: space: a copy from ");
            self.log.put(from);
            self.log.put(b" is sealed under a key this device does not hold (fingerprint ");
            self.log.fp(kfp);
            self.log.put(b"): pushes held until this device holds it or a copy that opens comes; the first pull not settled by it");
            self.log.line();
        }
        self.space.held = Some(*kfp);
    }

    /// The hold lifted (`why`), when there was one. Said once.
    fn space_release(&mut self, why: &[u8]) {
        if self.space.held.take().is_some() {
            self.log.put(b"fgtw: space: pushes go on again: ");
            self.log.put(why);
            self.log.line();
        }
    }

    /// A copy that did not open, sealed under the key `kfp` names: when that is not the key held here, the published fan-out read for it (`fanout_check`), once for each pair of the copy's key and the key held. Whether a newer key was adopted, so the copy is opened again.
    /// Never a write: a copy that still does not open stays held (`space_hold`), and nothing of ours goes over it.
    fn space_rekey(&mut self, kfp: &[u8; 32]) -> bool {
        let Some((_, fk)) = self.space_ready() else { return false };
        let ours = fgtw::fanout::fleet_key_fingerprint(&fk);
        if *kfp == ours || self.space.checked.is_some_and(|(c, k)| c == *kfp && k == ours) {
            return false;
        }
        // The fleet devices first (the owner's rule, devices before fgtw.org): asked once for this copy's key, and fgtw.org only once their time is out with no newer fan-out taken (`space_ask_step`). With none heard, fgtw.org at once.
        if self.space.asking.as_ref().is_some_and(|a| a.slot == *kfp && a.ours == ours) {
            return false;
        }
        let sent = self.fanout_ask();
        if !sent.is_empty() {
            self.log.put(b"fgtw: space: A#");
            self.log.dec(sent.len() as u64);
            self.log.put(b" fleet device(s) asked for a newer fan-out; fgtw.org only if none answers");
            self.log.line();
            self.space.asking = Some(Asking { slot: *kfp, ours, sent, failed: 0, until_us: now_us() + ASK_US });
            return false;
        }
        self.space_fanout_org(kfp, ours)
    }

    /// fgtw.org's published fan-out read for a copy sealed under `kfp` (the key held here `ours`), the last rung (`fanout_check`). Whether a newer key was adopted.
    fn space_fanout_org(&mut self, kfp: &[u8; 32], ours: [u8; 32]) -> bool {
        match self.fanout_check(kfp) {
            FanCheck::Adopted => true,
            FanCheck::Unreachable => {
                self.space_missed();
                false
            }
            FanCheck::Nothing => {
                self.space.checked = Some((*kfp, ours));
                self.log.put(b"fgtw: space: no newer key for this device: the pull waits for the fleet (a fan-out from a sibling, a change of the chain, a fleet device heard, the network coming up), not a timer");
                self.log.line();
                false
            }
            FanCheck::NoWrap => {
                self.space.checked = Some((*kfp, ours));
                self.log.put(b"fgtw: space: this device is locked out of the fleet's key: the pull stops until the fleet's chain or key changes");
                self.log.line();
                false
            }
        }
    }

    /// The asked devices' time out, or every ask given up, with no newer fan-out taken from them: fgtw.org now. A key that moved meanwhile ended the ask (`space_key_moved`).
    fn space_ask_step(&mut self, t: u64) {
        let Some(a) = self.space.asking.as_ref() else { return };
        if t < a.until_us && a.failed < a.sent.len() {
            return;
        }
        let (slot, ours) = (a.slot, a.ours);
        self.space.asking = None;
        self.log.put(b"fgtw: space: no fleet device answered a newer fan-out: fgtw.org, the last rung");
        self.log.line();
        if self.space_fanout_org(&slot, ours) {
            self.space_key_moved();
        }
    }

    /// A frame's delivery (Photon Transport's `Sent`): a `fanout_req` given up on is counted, and once every one was, fgtw.org is asked at the next pass rather than at the deadline.
    pub(crate) fn space_ask_sent(&mut self, hash: &[u8; 32], ok: bool) {
        if ok {
            return;
        }
        if let Some(a) = self.space.asking.as_mut() {
            if a.sent.contains(hash) {
                a.failed += 1;
            }
        }
    }

    /// The fleet key moved (a sibling's fan-out, fgtw.org's, a mint): an ask under way ends, and a copy that did not open is asked for again at once (fgtw.org's pull and the fleet's copies), the back-off reset.
    pub(crate) fn space_key_moved(&mut self) {
        self.space.asking = None;
        self.space.checked = None;
        self.space.misses = 0;
        // A join under the new key once the space is settled: the person's networks this device has joined are sealed again under it from its own list (`space_wifi`), no device keeping the key before.
        self.space.copy_rang = true;
        if self.space.held.is_some() {
            self.space.last_seed_us = 0;
            self.log.put(b"fgtw: space: asking again: the fleet key moved");
            self.log.line();
        }
    }

    /// fgtw.org did not answer: the first pull's wait doubles (`retry_us`).
    fn space_missed(&mut self) {
        // WHY the bound: the wait is `LOCAL_US * 4 << misses`; past a shift of about 40 the product overflows u64, and a release build masks a shift of 64 or more to its low six bits, so an unbounded count would wrap the wait back to a short one. The bound holds it at its ceiling instead.
        if self.space.misses < MISS_SHIFT_MAX {
            self.space.misses += 1;
        }
    }

    /// The first pull's wait (µs): 16 s, doubled for each of fgtw.org's failures in a row. A timer only because fgtw.org has no way to tell this device it answers again; every other reason to ask again comes as an event (`space_wake`).
    fn retry_us(&self) -> u64 {
        (LOCAL_US * 4) << self.space.misses
    }

    /// The pull waits on an event: the copy fgtw.org holds is sealed under the key a fan-out read found nothing newer for (`checked`), and the key held here is still the one it was read with.
    fn space_parked(&self) -> bool {
        let Some((_, fk)) = self.space_ready() else { return false };
        self.space.checked.is_some_and(|(c, k)| self.space.held == Some(c) && k == fgtw::fanout::fleet_key_fingerprint(&fk))
    }

    /// An event that may change what fgtw.org's copy or the fan-out says for this device (`why`): the pull asked again at once, the fan-out read again for a copy that does not open, the back-off reset. Nothing when the pull was not waiting.
    pub(crate) fn space_wake(&mut self, why: &[u8]) {
        if self.space.checked.take().is_none() && self.space.misses == 0 {
            return;
        }
        self.space.misses = 0;
        self.space.last_seed_us = 0;
        self.log.put(b"fgtw: space: asking again: ");
        self.log.put(why);
        self.log.line();
    }

    /// Ours to every fleet device heard, when it moved since they last had it.
    /// After this device rotated the fleet key itself (a revoke, security.rs): the person key sealed again under the new key (`space_person`, fgtw::person::settle re-seals a shrink), then the space sealed under it and pushed to the fleet and to fgtw.org at once, over fgtw.org's stored copy (`prev`). No device keeps a key once it is replaced (fgtw::fanout: no chain of keys), so nothing may stay sealed under the one before. True when fgtw.org took it; false when the space is not in hand yet (its first pull is not done) or fgtw.org refused, and the next push seals it under the new key.
    pub(crate) fn space_reseal(&mut self) -> bool {
        if !self.space.settled {
            return false;
        }
        // Our own rotation: whatever copy was held back as sealed under another key is not ours to wait for.
        self.space.held = None;
        self.space_person();
        // The person's networks this device has joined, sealed again under the new key from its own list, before the space goes out.
        if let Some(kk) = self.kind_key() {
            self.space.space.rekey(&kk);
        }
        self.space_wifi();
        // The fleet's devices get it whatever they hold: the digest they were last sent is forgotten.
        self.space.fleet_digest = [0; 32];
        self.space_to_fleet();
        let Some((hp, _)) = self.space_ready() else { return false };
        let Some(sealed) = self.space_sealed() else { return false };
        fgtw::set_clock(eagle());
        let seen = {
            let s = self.seed();
            fgtw::client::pull_space_seen(&s, &hp).ok().flatten().map(|(_, d)| d)
        };
        ferros_sys::pin(ferros_sys::CORES_BIG);
        ferros_sys::sleep_until(now() + ferros_sys::freq() / 1000);
        let r = {
            let s = self.seed();
            fgtw::client::push_space_prev(&s, &hp, &self.keys, &sealed, seen.as_ref())
        };
        ferros_sys::pin(0);
        match r {
            Ok(()) => {
                self.space.seed_digest = self.space.space.digest();
                self.log.put(b"fgtw: space: sealed again under the new fleet key; fgtw.org holds it");
                self.log.line();
                true
            }
            Err(e) => {
                self.log.put(b"fgtw: space: fgtw.org did not take the copy sealed under the new key: ");
                self.log.put(e.as_bytes());
                self.log.line();
                false
            }
        }
    }

    pub(crate) fn space_to_fleet(&mut self) {
        let digest = self.space.space.digest();
        if digest == self.space.fleet_digest {
            return;
        }
        let Some((hp, _)) = self.space_ready() else { return };
        let Some(sealed) = self.space_sealed() else { return };
        let Ok(frame) = fgtw::protocol::space_push(&hp, &sealed, self.keys.keypair(), eagle()) else { return };
        self.space.fleet_digest = digest;
        self.push_to_fleet(frame, None);
    }

    /// Ask every fleet device heard for its copy.
    fn space_ask_fleet(&mut self) {
        let Some((hp, _)) = self.space_ready() else { return };
        let Ok(frame) = fgtw::protocol::space_want(&hp, &self.space.space.digest(), self.keys.keypair(), eagle()) else { return };
        if !self.space.settled {
            self.log.put(b"fgtw: space: the first pull: the fleet asked for its copy (A#");
            self.log.dec(self.members.len() as u64);
            self.log.put(b" members in the chain)");
            self.log.line();
        }
        self.push_to_fleet(frame, None);
    }

    /// A sibling's `space_push`: a member's copy merged in, and ours handed back when it holds what theirs lacked.
    pub fn on_space_push(&mut self, from: Addr, bytes: &[u8]) {
        let Ok((hp, sealed, sender)) = fgtw::protocol::parse_space_push(bytes) else { return };
        if Some(hp) != self.hp || !self.members.contains(&sender) || self.space_ready().is_none() {
            if !self.space.settled {
                self.log.put(b"fgtw: space: a fleet device's copy came before the first pull settled and was not taken (another identity's, not a member's, or the pull not ready)");
                self.log.line();
            }
            return;
        }
        self.space_load();
        let mut name = [0u8; 8];
        let h = b"0123456789abcdef";
        for (k, &c) in sender[..4].iter().enumerate() {
            name[2 * k] = h[(c >> 4) as usize];
            name[2 * k + 1] = h[(c & 15) as usize];
        }
        // A sibling's copy sealed under a key this device does not hold: a rotation this device missed, so the published fan-out is read for it.
        let mut theirs = self.space_take(&sealed, &name);
        if theirs.is_none() && self.space_rekey(&sealed.kfp) {
            theirs = self.space_take(&sealed, &name);
        }
        let Some(theirs) = theirs else {
            // A sibling's copy this device cannot open holds its pushes too (G2): that sibling holds a key this one does not.
            self.space_hold(&sealed.kfp, &name);
            return;
        };
        self.space_release(b"a fleet device's copy opens");
        if !self.space.settled {
            self.space.settled = true;
            self.space.copy_rang = true;
            self.log.put(b"fgtw: space: a fleet device's copy in hand; joining this device's copy to it");
            self.log.line();
        }
        // Theirs lacked something of ours: hand ours back to that device.
        if theirs != self.space.space.digest() {
            if let Some(mine) = self.space_sealed() {
                if let Ok(frame) = fgtw::protocol::space_push(&hp, &mine, self.keys.keypair(), eagle()) {
                    let out = self.pt.send(from, frame, now_us(), eagle());
                    self.send_all(out);
                }
            }
        }
    }

    /// A sibling's `space_want`: ours, unless it already holds the same.
    pub fn on_space_want(&mut self, from: Addr, bytes: &[u8]) {
        let Ok((hp, digest, sender)) = fgtw::protocol::parse_space_want(bytes) else { return };
        if Some(hp) != self.hp || !self.members.contains(&sender) || self.space_ready().is_none() || !self.space.settled {
            return;
        }
        self.space_load();
        if digest == self.space.space.digest() {
            return;
        }
        if let Some(mine) = self.space_sealed() {
            if let Ok(frame) = fgtw::protocol::space_push(&hp, &mine, self.keys.keypair(), eagle()) {
                let out = self.pt.send(from, frame, now_us(), eagle());
                self.send_all(out);
            }
        }
    }

    /// The device's copy joined to the space (ferros_space::sync), and a change handed on.
    fn space_join(&mut self) {
        if eagle() == 0 {
            if !self.space.said_clock {
                self.space.said_clock = true;
                self.log.put(b"fgtw: space: no wall clock yet; the deck syncs once there is one");
                self.log.line();
            }
            return;
        }
        let Some(kk) = self.kind_key() else { return };
        // Every kind under this fleet key's kind key before anything reads the space: a fact written under the key before a rotation is found under the current one.
        if self.space.space.rekey(&kk) {
            self.log.put(b"fgtw: space: its kinds hashed again under the current fleet key");
            self.log.line();
        }
        let mut copy = self.copy();
        let me = self.me;
        // The person's zone and language, which no copy on this device mirrors: to the kernel as they change (from a sibling, fgtw.org, or a choice made here).
        self.space_zone_to_kernel();
        self.space_lang_to_kernel();
        self.space_base_to_kernel();
        self.space_dnd_to_kernel();
        self.space_follow_to_kernel();
        // The facts as they stood, to say which kinds a change made here touched.
        let before: Vec<([u8; 32], Vec<vsf::VsfType>, i64, bool)> = self.space.space.entries().iter().map(|e| (e.kind, e.id.clone(), e.updated, e.gone)).collect();
        match ferros_space::sync(&mut self.space.space, &kk, &mut self.space.base, &mut copy, &me, eagle()) {
            Ok(o) => {
                self.space.said_join = false;
                // A place or the view that is not a document this build reads (an old form the converting build could not take, or another build's): left out of the sync, one line each when the set changes.
                let out: Vec<Vec<u8>> = o.kept_out.iter().map(|k| k.key.clone()).collect();
                if out != self.space.said_out {
                    for k in &o.kept_out {
                        self.log.put(b"fgtw: space: map.");
                        self.log.put(&k.key);
                        self.log.put(b" is left out of the sync (never read as removed): ");
                        self.log.put(k.why.as_bytes());
                        self.log.line();
                    }
                    self.space.said_out = out;
                }
                if o.wrote > 0 {
                    self.space.generation = self.space.generation.wrapping_add(1);
                    self.log.put(b"fgtw: space: ");
                    self.log.dec(o.wrote as u64);
                    self.log.put(b" write(s) to this device's kists and deck from the fleet's:");
                    for (k, what) in o.kinds.iter().enumerate() {
                        self.log.put(if k == 0 { b" ".as_slice() } else { b", " });
                        self.log.put(what.as_bytes());
                    }
                    self.log.line();
                }
                if o.wrote > 0 || o.space_changed {
                    self.space_keep();
                }
                if o.space_changed {
                    // Which kinds of fact moved, by their words, and how many facts (a fact new, or written again, or removed).
                    let (mut kinds, mut n): (Vec<&str>, u64) = (Vec::new(), 0);
                    for e in self.space.space.entries() {
                        if !before.iter().any(|b| b.0 == e.kind && b.1 == e.id && b.2 == e.updated && b.3 == e.gone) {
                            if !kinds.contains(&e.what.as_str()) {
                                kinds.push(e.what.as_str());
                            }
                            n += 1;
                        }
                    }
                    self.log.put(b"fgtw: space: a change made here, to the fleet: A#");
                    self.log.dec(n);
                    self.log.put(b" fact(s):");
                    for (k, what) in kinds.iter().enumerate() {
                        self.log.put(if k == 0 { b" ".as_slice() } else { b", " });
                        self.log.put(what.as_bytes());
                    }
                    self.log.line();
                    self.space_to_fleet();
                    self.space_seed(true);
                }
            }
            Err(why) => {
                if !self.space.said_join {
                    self.space.said_join = true;
                    self.log.put(b"fgtw: space: not joined: ");
                    self.log.put(why.as_bytes());
                    self.log.line();
                }
            }
        }
        if self.space_wifi() {
            self.space_to_fleet();
            self.space_seed(true);
        }
        self.space_tags();
    }

    /// The person's list of WiFi networks on this device (`wifi.cred`) joined to the space (docs/WIFI.md "Networks that travel with the identity"; ferros_space::wifi `sync`), at each join. Whether the space changed, for the caller to hand on.
    /// - The list is read thru the `wifi.` scope. A read the vault refuses (nobody present) or a value that is not a list joins nothing: neither is ever taken for an empty list, which would read as the person forgetting every network.
    /// - The device's own list (`wifi.net`) is read with it, and every network of it that has joined and that the person does not hold is copied into theirs (docs/WIFI.md "The device's networks at attest"; owner, 2026-12-11: "everyone that attests must have the same experience"). A device's list that cannot be read, or is not a list, is copied from as none and never written.
    /// - What the join writes into either list is written before the space and the baseline are taken: each is read again first, and when the driver wrote one meanwhile (a join's time, a network handed in) nothing is written and the join is made again at the next pass.
    /// - The driver reads its lists again by itself (four times a second while it serves no network, at each page's call while it does), so nothing rings it.
    /// - No name and no passphrase is ever said; the counts are.
    fn space_wifi(&mut self) -> bool {
        let Some((hp, fk)) = self.space_ready() else { return false };
        let Some(kk) = self.kind_key() else { return false };
        let c = cap(self.log.grants, S_WIFI);
        let say = |this: &mut Client, what: u8, line: &[u8]| {
            if this.space.said_wifi != what {
                this.space.said_wifi = what;
                this.log.put(line);
                this.log.line();
            }
        };
        let zero = |d: &mut Option<Vec<u8>>| {
            if let Some(d) = d.as_mut() {
                d.fill(0);
            }
        };
        let Ok(mut doc) = read_whole(c, WIFI_LIST) else {
            say(self, 1, b"fgtw: space: WiFi: the vault refused this device's list of the person's networks (no grant from an init before 2026-12-11, or nobody present); nothing joined");
            return false;
        };
        let mut local = match &doc {
            None => Vec::new(),
            Some(d) => match ferros_space::wifi::network::parse_list(d) {
                Some((nets, _)) => nets,
                None => {
                    say(self, 2, b"fgtw: space: WiFi: this device's list of the person's networks is not a list this build reads; left out of the sync (never read as forgotten)");
                    zero(&mut doc);
                    return false;
                }
            },
        };
        // The device's own list, as it stands now. One that cannot be read or is not a list (the one-network document of before 2026-11-18 is the driver's to write again) is none to copy from.
        let mut dev_doc = read_whole(c, WIFI_DEVICE).ok().flatten();
        let mut device = match dev_doc.as_ref().and_then(|d| ferros_space::wifi::network::parse_list(d)) {
            Some((nets, false)) => nets,
            Some((mut nets, true)) => {
                ferros_space::wifi::wipe(&mut nets);
                Vec::new()
            }
            None => Vec::new(),
        };
        let keys = ferros_space::wifi::Keys::new(&fk, &hp);
        let me = self.me;
        let mut plan = ferros_space::wifi::sync(&self.space.space, &kk, &keys, &self.space.base, &local, &device, &me, eagle());
        ferros_space::wifi::wipe(&mut local);
        ferros_space::wifi::wipe(&mut device);
        drop(keys);
        // Each list as it is now against the one the join was made from: the driver writes them whole too (a join's time, a network handed in), and a list written over would lose that.
        let mut moved = false;
        for (key, was, wanted) in [(WIFI_LIST, &doc, plan.nets.is_some()), (WIFI_DEVICE, &dev_doc, plan.device.is_some())] {
            if wanted {
                let mut again = read_whole(c, key);
                moved |= !again.as_ref().is_ok_and(|a| a == was);
                if let Ok(a) = again.as_mut() {
                    zero(a);
                }
            }
        }
        zero(&mut doc);
        zero(&mut dev_doc);
        // A list that keeps none is no entry, as the driver leaves it.
        let write = |nets: &mut Vec<ferros_space::wifi::Kept>, key: &[u8]| -> Option<bool> {
            let built = if nets.is_empty() { Some(Vec::new()) } else { ferros_space::wifi::network::build_list(nets, eagle()) };
            ferros_space::wifi::wipe(nets);
            let mut built = built?;
            let ok = if built.is_empty() { ferros_sys::store_delete(c, key).is_some() } else { write_whole(c, key, &built) };
            built.fill(0);
            Some(ok)
        };
        if moved {
            for nets in [plan.nets.as_mut(), plan.device.as_mut()].into_iter().flatten() {
                ferros_space::wifi::wipe(nets);
            }
            self.space.copy_rang = true;
            return false;
        }
        let mut wrote = false;
        if let Some(nets) = plan.nets.as_mut() {
            match write(nets, WIFI_LIST) {
                Some(true) => wrote = true,
                r => {
                    if let Some(nets) = plan.device.as_mut() {
                        ferros_space::wifi::wipe(nets);
                    }
                    if r.is_none() {
                        say(self, 4, b"fgtw: space: WiFi: the list of the person's networks could not be made; nothing written");
                    } else {
                        say(self, 3, b"fgtw: space: WiFi: the vault refused this device's list of the person's networks; nothing taken from the space");
                    }
                    return false;
                }
            }
        }
        // The device's own list after the person's: one the vault refuses leaves it as it was, where the next join finds it again (a network joined before the forget is let go then, a newer passphrase given then).
        let mut device_let_go = false;
        if let Some(nets) = plan.device.as_mut() {
            if write(nets, WIFI_DEVICE) == Some(true) {
                device_let_go = true;
            } else {
                self.log.put(b"fgtw: space: WiFi: the vault refused the device's own list of networks; it stays as it was until the next join");
                self.log.line();
            }
        }
        self.space.said_wifi = 0;
        self.space.space = plan.space;
        self.space.base = plan.base;
        // A network of the device's list joined later than the person's forget of it: the next join takes it.
        if plan.again {
            self.space.copy_rang = true;
        }
        // Stamps later than this device's clock, said when their count changes: they are taken as written (docs/WIFI.md "Clocks").
        if plan.future != self.space.said_wifi_future {
            self.space.said_wifi_future = plan.future;
            self.log.put(b"fgtw: space: WiFi: A#");
            self.log.dec(plan.future as u64);
            self.log.put(b" fact(s) of the person's networks stamped later than this device's clock (a sibling's clock ahead, or this one behind): taken as written; a join or a forget made before that time loses to them");
            self.log.line();
        }
        if wrote || device_let_go || plan.space_changed {
            self.space_keep();
            self.log.put(b"fgtw: space: WiFi: A#");
            self.log.dec(plan.took as u64);
            self.log.put(b" of the device's own network(s) copied into the person's list, A#");
            self.log.dec(plan.gave as u64);
            self.log.put(b" of them given the person's newer passphrase; A#");
            self.log.dec(plan.landed as u64);
            self.log.put(b" network(s) written to this device's list from the person's, A#");
            self.log.dec(plan.let_go as u64);
            self.log.put(b" let go");
            if device_let_go && plan.let_go > 0 {
                self.log.put(b" (from the device's own list too, when it had not joined since)");
            }
            self.log.put(b"; A#");
            self.log.dec(plan.sent as u64);
            self.log.put(b" joined or changed here sealed into the space, A#");
            self.log.dec(plan.forgotten as u64);
            self.log.put(b" forgotten here; A#");
            self.log.dec(plan.unread as u64);
            self.log.put(b" fact(s) this device cannot open left as they are");
            self.log.line();
        }
        plan.space_changed
    }

    /// Op 47 (the map, before it tells the driver): the person is about to forget the network joined now (`forget`), or to disconnect from it, and the change goes into the space and out to the fleet and fgtw.org first, over the link that is about to drop (docs/WIFI.md "A forget goes out before the link drops"; owner, 2026-12-11: "forget network needs to get broadcasted to the fleet bedfore disconnect").
    /// The call is held and answered when the change is held somewhere else, the first fleet device's acknowledgement or else fgtw.org's, or when everything was tried (`space_ahead_step`, `space_ahead_sent`): [0]. Answered [1] at once when there is nothing to send first: no space in hand yet, no clock, the list not readable, or the space holds no live fact of the network. The map tells the driver on either answer, so neither this service nor the driver ever waits on the other.
    /// The lists are not written here: the driver lets the network go or marks it when the map tells it, as before.
    pub(crate) fn space_wifi_ahead(&mut self, tok: [u8; 32], forget: bool, name: &[u8]) {
        // One held at a time: the requests' thread of the map makes one call at a time, so an older one still held has no caller left.
        self.space_ahead_end(1);
        let nothing = [1u8];
        let (Some((hp, fk)), Some(kk)) = (self.space_ready(), self.kind_key()) else { return self.reply(&tok, &nothing) };
        if !self.space.settled || eagle() == 0 {
            return self.reply(&tok, &nothing);
        }
        let c = cap(self.log.grants, S_WIFI);
        let Ok(Some(mut doc)) = read_whole(c, WIFI_LIST) else { return self.reply(&tok, &nothing) };
        let mut local = ferros_space::wifi::network::parse_list(&doc).map(|(nets, _)| nets).unwrap_or_default();
        doc.fill(0);
        self.space.space.rekey(&kk);
        let keys = ferros_space::wifi::Keys::new(&fk, &hp);
        let me = self.me;
        let next = ferros_space::wifi::ahead(&self.space.space, &kk, &keys, &local, name, forget, &me, eagle());
        ferros_space::wifi::wipe(&mut local);
        drop(keys);
        let Some(next) = next else { return self.reply(&tok, &nothing) };
        self.space.space = next;
        self.space_keep();
        self.log.put(if forget { b"fgtw: space: WiFi: a forget of the network joined, to the fleet and fgtw.org before the link drops".as_slice() } else { b"fgtw: space: WiFi: a disconnect from the network joined, to the fleet and fgtw.org before the link drops" });
        self.log.line();
        self.space.ahead = Some(Ahead { tok, frame: None, hold: ferros_space::wifi::Hold::default(), asked_us: now_us() });
    }

    /// The push of a change held for the map (`space_wifi_ahead`), from the pass after its call (docs/WIFI.md "A forget goes out before the link drops"; owner, 2026-12-11: "as long as my fleet has it or the bootstrap last case then that should work. Shouldn't take more than a few seconds").
    /// - First to every fleet device heard, each frame followed to its delivery (`space_ahead_sent`): the first acknowledgement answers the call, and the other frames go on by themselves.
    /// - fgtw.org (pulled, merged, put back, inside the pass) only when no fleet device holds it yet: none was heard, or the transport has sent every frame still out again, its first send unanswered (`Pt::resent`: a tenth of a second for a transfer, a second for a single datagram, the transport's own waits; no timer here). fgtw.org taking it answers the call.
    /// - With neither, the call is answered when every frame has ended and fgtw.org was asked: the transport's give-up is the longest wait.
    fn space_ahead_step(&mut self) {
        let Some(a) = self.space.ahead.as_ref() else { return };
        if a.hold.unpushed() {
            let mut frames = 0;
            let mut hash = None;
            if let (Some((hp, _)), Some(sealed)) = (self.space_ready(), self.space_sealed()) {
                if let Ok(frame) = fgtw::protocol::space_push(&hp, &sealed, self.keys.keypair(), eagle()) {
                    hash = Some(*blake3::hash(&frame).as_bytes());
                    self.space.fleet_digest = self.space.space.digest();
                    let t = now_us();
                    // The fleet devices heard, as `push_to_fleet` picks them.
                    let to: Vec<Addr> = self.sponsors.iter().filter(|s| t - s.heard_us < 120_000_000).map(|s| s.addr).collect();
                    for a in to {
                        let out = self.pt.send(a, frame.clone(), now_us(), eagle());
                        self.send_all(out);
                        frames += 1;
                    }
                }
            }
            if let Some(a) = self.space.ahead.as_mut() {
                a.frame = hash;
                a.hold.pushed(frames);
            }
        }
        let Some(a) = self.space.ahead.as_ref() else { return };
        let resent = a.frame.is_some_and(|h| self.pt.resent(&h));
        if a.hold.org_due(resent) {
            self.space_seed(true);
            let took = self.space.seed_digest == self.space.space.digest();
            if let Some(a) = self.space.ahead.as_mut() {
                a.hold.org(took);
            }
        } else if a.hold.org_took().is_none() && self.space.seed_digest == self.space.space.digest() {
            // fgtw.org took the space at a pass of its own meanwhile (a change owed, the pull every 64 s): it holds the change.
            if let Some(a) = self.space.ahead.as_mut() {
                a.hold.org(true);
            }
        }
        self.space_ahead_end(0);
    }

    /// A frame's delivery (Photon Transport's `Sent`, acknowledged or given up on): counted for the change held for the map, which is answered at the first acknowledgement.
    pub(crate) fn space_ahead_sent(&mut self, hash: &[u8; 32], ok: bool) {
        let Some(a) = self.space.ahead.as_mut() else { return };
        if a.frame != Some(*hash) {
            return;
        }
        a.hold.sent(ok);
        self.space_ahead_end(0);
    }

    /// The call held for the map answered with `r` and let go: when the change is held somewhere else or everything was tried (`Hold::over`, `r` 0), or whatever its state when `r` is 1 (another call takes its place, the identity is locked): the map then tells the driver.
    /// Fleet devices whose frame is still out or was given up on are handed the space again at a later pass (the digest they were last sent is forgotten), and fgtw.org's copy follows at its own pass, as any change does.
    pub(crate) fn space_ahead_end(&mut self, r: u8) {
        let Some(a) = self.space.ahead.as_ref() else { return };
        if r == 0 && !a.hold.over() {
            return;
        }
        let Some(a) = self.space.ahead.take() else { return };
        let (frames, ended, failed) = a.hold.frames();
        if a.hold.fleet_owed() {
            self.space.fleet_digest = [0; 32];
        }
        self.log.put(b"fgtw: space: WiFi: the change ahead of the link's drop ended in A#");
        self.log.dec((now_us() - a.asked_us) / 1000);
        self.log.put(b" ms: A#");
        self.log.dec(frames as u64);
        self.log.put(b" fleet device(s) sent to, A#");
        self.log.dec((ended - failed) as u64);
        self.log.put(b" acknowledged, A#");
        self.log.dec(failed as u64);
        self.log.put(b" given up on, A#");
        self.log.dec((frames - ended) as u64);
        self.log.put(b" still out; fgtw.org ");
        self.log.put(match a.hold.org_took() {
            None => b"not asked (a fleet device holds it)".as_slice(),
            Some(true) => b"holds it",
            Some(false) => b"did not take it (its own lines say why)",
        });
        if r != 0 {
            self.log.put(b"; let go before it was held anywhere");
        }
        self.log.line();
        self.reply(&a.tok, &[r]);
    }

    /// The person's kept tags followed on this device (docs/AUTH.md "A tag is the person's"), at each join: a tag kept here before the first pull written into the list, then this device's wrap made for every tag in the list it was not yet asked for this session and let go for every tag forgotten (`ferros_space::TagFollow`, the kernel's SYS_UNLOCK op 7 and op 8 by UID).
    /// One kernel call a tag a session; nothing written where the kernel holds a wrap that opens already.
    fn space_tags(&mut self) {
        let Some(kk) = self.kind_key() else { return };
        let unlock = cap(self.log.grants, crate::S_UNLOCK);
        let me = self.me;
        let owed = core::mem::take(&mut self.space.tags_owed);
        let mut listed = 0u64;
        for uid in &owed {
            listed += ferros_space::keep_tag(&mut self.space.space, &kk, &me, uid, eagle()) as u64;
        }
        if listed > 0 {
            self.log.put(b"fgtw: space: A#");
            self.log.dec(listed);
            self.log.put(b" tag(s) kept here before the first pull, into the person's list and to the fleet");
            self.log.line();
            self.space_keep();
            self.space_to_fleet();
            self.space_seed_soon();
        }
        let s = self.space.tags.step(&self.space.space, &kk, |uid| ferros_sys::keep_tag(unlock, uid), |uid| ferros_sys::forget_tag_uid(unlock, uid));
        if s.made > 0 || s.removed > 0 {
            self.log.put(b"fgtw: space: the person's kept tags on this device: A#");
            self.log.dec(s.made as u64);
            self.log.put(b" wrap(s) made, A#");
            self.log.dec(s.removed as u64);
            self.log.put(b" let go, A#");
            self.log.dec(s.had as u64);
            self.log.put(b" here already");
            self.log.line();
        }
        if s.refused > 0 && !self.space.said_tags {
            self.space.said_tags = true;
            self.log.put(b"fgtw: space: the kernel refused A#");
            self.log.dec(s.refused as u64);
            self.log.put(b" of the person's kept tags here; asked again at the next join");
            self.log.line();
        }
    }

    /// Whether the person's list of tags can be read and written here: the first pull done, under a fleet key held.
    fn tags_ready(&self) -> Option<KindKey> {
        if self.space_ready().is_none() || !self.space.settled {
            return None;
        }
        self.kind_key()
    }

    /// Op 42 [the tag's UID]: the NFC page kept a tag held to this device (the tap on the page is the consent, AUTH.md).
    /// This device's wrap made by the kernel (SYS_UNLOCK op 7), and the tag written into the person's list for every device of theirs.
    /// → [0 kept, 1 kept here, into the list once the first pull is done, 2 kept already here and in the list, 3 not kept: not a UID, or the kernel refused].
    pub fn space_tag_keep(&mut self, uid: &[u8]) -> u8 {
        // WHY: the UID is the map's (and before it the radio's); the kernel takes only an NFC-A UID's lengths, and the list holds nothing else.
        if !ferros_space::tag_uid_len(uid) {
            return 3;
        }
        let unlock = cap(self.log.grants, crate::S_UNLOCK);
        let Some(made) = ferros_sys::keep_tag(unlock, uid) else {
            self.log.put(b"fgtw: space: the kernel did not keep the tag held to the NFC page");
            self.log.line();
            return 3;
        };
        self.space.tags.did(uid, true);
        let Some(kk) = self.tags_ready() else {
            if !self.space.tags_owed.iter().any(|u| u == uid) {
                self.space.tags_owed.push(uid.to_vec());
            }
            self.log.put(b"fgtw: space: a tag kept here; into the person's list once the first pull is done");
            self.log.line();
            return 1;
        };
        let me = self.me;
        let listed = ferros_space::keep_tag(&mut self.space.space, &kk, &me, uid, eagle());
        if listed {
            self.log.put(b"fgtw: space: a tag kept here, into the person's list and to the fleet");
            self.log.line();
            self.space_keep();
            self.space_to_fleet();
            self.space_seed_soon();
        }
        if made || listed { 0 } else { 2 }
    }

    /// Op 43 [skip u32 LE]: the NFC page's rows → [the person's list read u8][rows in all u32 LE][from `skip`, at most `TAG_ROWS` rows: kind u8 (0 the person's, 1 a wrap of this device's that the list does not name: kept here before the list was the person's), its name 8 (the person's: `ferros_space::tag_name`; this device's: the start of its id here, as SYS_UNLOCK op 9 lists it), when it was kept i64 LE, opens this device u8].
    /// The page reads as many as it takes; the kernel is asked once a tag for each read (its look, op 7, writes nothing).
    pub fn space_tag_rows(&mut self, skip: usize) -> Vec<u8> {
        const TAG_ROWS: usize = 1 << 6;
        let unlock = cap(self.log.grants, crate::S_UNLOCK);
        let ready = self.tags_ready();
        let mut rows: Vec<[u8; 18]> = Vec::new();
        let mut named: Vec<[u8; ferros_sys::TAG_SHOWN]> = Vec::new();
        if let Some(kk) = ready {
            for (uid, added) in ferros_space::tags(&self.space.space, &kk) {
                let (opens, here) = ferros_sys::tag_here(unlock, &uid).unwrap_or((false, [0; ferros_sys::TAG_SHOWN]));
                named.push(here);
                rows.push(tag_row(0, &ferros_space::tag_name(&uid), added, opens));
            }
        }
        // WHY 2^4: `kept_tags` reads one page of the kernel's list; a device's own wraps from before the list are the few kept by hand on it.
        let mut local = [ferros_sys::KeptTag::default(); 1 << 4];
        if let Some((_, took)) = ferros_sys::kept_tags(unlock, &mut local) {
            for t in &local[..took] {
                if !named.contains(&t.id) {
                    rows.push(tag_row(1, &t.id, t.added, true));
                }
            }
        }
        let mut r = Vec::with_capacity(5 + TAG_ROWS * 18);
        r.push(ready.is_some() as u8);
        r.extend_from_slice(&(rows.len() as u32).to_le_bytes());
        for row in rows.iter().skip(skip).take(TAG_ROWS) {
            r.extend_from_slice(row);
        }
        r
    }

    /// Op 44 [kind u8][name 8]: a tag forgotten on the NFC page.
    /// The person's (kind 0): a tombstone in their list, so every device lets its wrap go, and this device's wrap let go at once (SYS_UNLOCK op 8 by UID).
    /// This device's own, from before the list (kind 1): its wrap here forgotten by the start of its id (op 8), as before.
    /// → [0 forgotten, 1 not yet: before the first pull, 2 no such tag, 3 the kernel refused].
    pub fn space_tag_forget(&mut self, kind: u8, name: &[u8; ferros_sys::TAG_SHOWN]) -> u8 {
        let unlock = cap(self.log.grants, crate::S_UNLOCK);
        if kind == 1 {
            return match ferros_sys::forget_tag(unlock, Some(name)) {
                Some(0) => 2,
                Some(_) => 0,
                None => 3,
            };
        }
        let Some(kk) = self.tags_ready() else { return 1 };
        let Some((uid, _)) = ferros_space::tags(&self.space.space, &kk).into_iter().find(|(u, _)| ferros_space::tag_name(u) == *name) else { return 2 };
        let me = self.me;
        if ferros_space::forget_tag(&mut self.space.space, &kk, &me, &uid, eagle()) {
            self.log.put(b"fgtw: space: a tag forgotten here, out of the person's list and to the fleet");
            self.log.line();
            self.space_keep();
            self.space_to_fleet();
            self.space_seed_soon();
        }
        match ferros_sys::forget_tag_uid(unlock, &uid) {
            Some(_) => {
                self.space.tags.did(&uid, false);
                0
            }
            // Its tombstone stands: the next join asks the kernel again.
            None => 3,
        }
    }

    /// This device's departure request into the space and out to the fleet and fgtw.org at once, so a member approves it wherever it is, on any network (owner, 2026-11-09: "broadcast to the devices like a regular message"); the hand-over on this network (depart.rs) stays the fast path.
    pub fn space_put_depart(&mut self, request: &[u8]) {
        if self.space_ready().is_none() {
            return;
        }
        let Some(kk) = self.kind_key() else { return };
        if ferros_space::put_depart(&mut self.space.space, &kk, &self.me, request, eagle()) {
            self.log.put(b"fgtw: space: our departure request, to the fleet");
            self.log.line();
            self.space_keep();
            self.space_to_fleet();
            self.space_seed(true);
        }
    }

    /// A departure denied here: the space's entry for it becomes the signed deny (ferros_space::deny_depart), so the fleet's devices away from here clear it and the leaving device learns of it.
    pub fn space_deny_depart(&mut self, leaver: &[u8; 32], deny: &[u8]) {
        if self.space_ready().is_none() {
            return;
        }
        let Some(kk) = self.kind_key() else { return };
        if ferros_space::deny_depart(&mut self.space.space, &kk, leaver, &self.me, deny, eagle()) {
            self.space_keep();
            self.space_to_fleet();
            self.space_seed(true);
        }
    }

    /// A departure published (or its device gone from the fleet): marked gone in the space, so no member asks for it again.
    pub fn space_drop_depart(&mut self, leaver: &[u8; 32]) {
        if self.space_ready().is_none() {
            return;
        }
        let Some(kk) = self.kind_key() else { return };
        if ferros_space::drop_depart(&mut self.space.space, &kk, leaver, &self.me, eagle()) {
            self.space_keep();
            self.space_to_fleet();
            self.space_seed(true);
        }
    }

    /// When `leaver`'s departure entry was marked gone (given up, published, or its device no longer a member), if it is.
    pub fn space_depart_gone(&self, leaver: &[u8; 32]) -> Option<i64> {
        ferros_space::depart_gone(&self.space.space, &self.kind_key()?, leaver)
    }

    /// The departures the space carries, to the departure machine as a frame from a LAN hand-over is (depart.rs; the machine checks the signer and keeps a request for the Fleet page); one whose device is no longer a member is marked gone.
    fn space_departures(&mut self) {
        let Some(kk) = self.kind_key() else { return };
        let live = ferros_space::departures(&self.space.space, &kk);
        for (leaver, bytes) in &live {
            // A deny, wherever it was made: this device's own request among them.
            if fgtw::protocol::parse_depart_deny(bytes).is_ok() {
                self.depart_frame(None, bytes);
                continue;
            }
            if *leaver == self.me {
                continue;
            }
            if self.bound && !self.members.is_empty() && !self.members.contains(leaver) {
                self.space_drop_depart(leaver);
                continue;
            }
            self.depart_frame(None, bytes);
        }
        // A request waiting here whose entry its device gave up (op 20 there): no longer asked, unless this device is countersigning it now.
        if let Some((leaver, _, _)) = self.depart_asked() {
            if self.dep.result != 1 && !live.iter().any(|(l, _)| *l == leaver) {
                self.depart_withdrawn(leaver);
            }
        }
    }

    /// When `space_step` next has something to do (`now_us` microseconds), None while the space is not ready (the roots or the fleet key not yet in hand: a change that brings them comes with a pass of its own).
    pub fn space_due(&self) -> Option<u64> {
        self.space_ready()?;
        if !self.space.loaded {
            return Some(0);
        }
        // The fleet devices' time to answer a `fanout_req` (at once when every ask was given up), beside the space's own.
        let ask = self.space.asking.as_ref().map(|a| if a.failed >= a.sent.len() { 0 } else { a.until_us });
        let own = if !self.space.settled {
            // Waiting on an event (or on the asked devices): no deadline of its own.
            if self.space_parked() || ask.is_some() {
                None
            } else {
                Some(self.space.last_seed_us + self.retry_us())
            }
        } else if self.space.copy_rang || self.space.seed_owed || self.space.ahead.as_ref().is_some_and(|a| a.hold.unpushed()) {
            // A join due (the copy rang, or a copy merged in), or a person's change owed to fgtw.org: at once; else fgtw.org's pull (`SEED_US`).
            Some(0)
        } else {
            Some(self.space.last_seed_us + SEED_US)
        };
        // WHY the min: the earlier of two deadlines, not a bound on a value.
        match (ask, own) {
            (Some(a), Some(o)) => Some(a.min(o)),
            (a, o) => a.or(o),
        }
    }

    /// The loop's step: the first pull, then the join when an event asks for it and fgtw.org every 64 s. The clock only moves forward, so `t` is never behind a time taken from it.
    pub fn space_step(&mut self, t: u64) {
        // The pull's three conditions, said when they change.
        let ready = self.hp.is_some() as u8 | (self.bound as u8) << 1 | (self.fleet_key.is_some() as u8) << 2;
        if ready != self.space.said_ready {
            self.space.said_ready = ready;
            let yn = |b: u8| if ready & b != 0 { b"yes".as_slice() } else { b"no" };
            self.log.put(b"fgtw: space: the pull's conditions: the handle proof ");
            self.log.put(yn(1));
            self.log.put(b", bound ");
            self.log.put(yn(2));
            self.log.put(b", the fleet key ");
            self.log.put(yn(4));
            self.log.line();
        }
        let Some((_, fk)) = self.space_ready() else {
            return;
        };
        // The key a held copy is sealed under now held here (a newer fan-out, or this device's own rotation): its copy opens at the next pull, and the hold goes.
        if self.space.held == Some(fgtw::fanout::fleet_key_fingerprint(&fk)) {
            self.space_release(b"this device holds the key the held copy is sealed under");
        }
        // The fleet devices asked for a newer fan-out: fgtw.org once their time is out (`space_ask_step`).
        self.space_ask_step(t);
        if !self.space.loaded {
            self.space_load();
            // The person key at once from this device's own copy of the space, before the first pull (owner, 2026-11-17: "all my person keys should be immediate as well"): opened only, never minted (a mint before the pull could go over the fleet's key); the pull's settle follows as before and hands another key only if the fleet's space says another won.
            self.space_person_local();
            self.space_ask_fleet();
            self.space_seed(false);
            self.space.last_seed_us = t;
        }
        if !self.space.settled {
            // The first pull again until fgtw.org answers with a copy that opens or a sibling's copy arrives: on the back-off while fgtw.org does not answer, not at all while the pull waits on an event (`space_parked`).
            if !self.space_parked() && self.space.asking.is_none() && t - self.space.last_seed_us >= self.retry_us() {
                self.space.last_seed_us = t;
                self.space_ask_fleet();
                self.space_seed(false);
            }
            return;
        }
        // A forget or a disconnect of the network joined now, held for the map: out to the fleet and fgtw.org before anything else of this pass.
        self.space_ahead_step();
        // The join on an event (the copy rang, a copy merged in, the first settle), never every 4 s: the device's copy changes only when the map or the stower writes it, and each rings (op 34).
        if self.space.copy_rang {
            self.space.copy_rang = false;
            self.space_join();
            self.space_departures();
            self.space_person();
        }
        // A person's change from a map op, owed since its call was answered (`space_seed_soon`): pushed now, its time said, so a device log shows how long the page would have waited.
        if self.space.seed_owed {
            self.space.seed_owed = false;
            self.space.last_seed_us = t;
            let t0 = now_us();
            self.space_seed(true);
            self.log.put(b"fgtw: space: a change made here, to fgtw.org after its page had the answer, in A#");
            self.log.dec((now_us() - t0) / 1000);
            self.log.put(b" ms");
            self.log.line();
        }
        if t - self.space.last_seed_us >= SEED_US {
            self.space.last_seed_us = t;
            self.space_seed(true);
            self.space_to_fleet();
        }
    }

    /// fgtw.org's push for a change the person made thru a map op, owed to the next pass (`space_step`) instead of made inside the call.
    /// WHY: `space_seed` is up to three HTTP exchanges with fgtw.org (the resolve, the pull and the push, 16 s each at most) and a signature with SLH-DSA beside Ed25519 (seconds), and the map waits on the call with its whole loop: the owner's production Pro, 2026-12-06, "switching my unit of choice freezes the UI" (op 35), the page dead until fgtw.org had answered twice.
    /// The space, the vault, the fleet and the kernel still take the change inside the call; only fgtw.org's copy follows a pass later.
    pub(crate) fn space_seed_soon(&mut self) {
        self.space.seed_owed = true;
    }

    /// The person key (docs/FACETS.md D0, D1), at each join once the first pull is done: opened from the space with the fleet key; sealed again under the current fleet key when this device holds it and the space has it under an earlier one (a shrink re-seals, never rotates); minted here when the identity has none yet (its first device to run this) and written into the space, so the person's other devices open the same one. Then handed to the kernel, which derives every kist's alias from it; this service derives no alias and holds none.
    /// The decision is fgtw's (`fgtw::person::settle`, the one Photon makes on the other platforms); this keeps what it settles on, says it once, and hands the space on when it changed.
    /// The person key opened from this device's kept copy of the space under the current fleet key and handed to the kernel, when it is there; nothing minted, nothing written. Said with the time since the bind's step began.
    fn space_person_local(&mut self) {
        let Some((hp, fk)) = self.space_ready() else { return };
        match fgtw::person::find(&self.space.space, &hp, &fk) {
            fgtw::person::Found::Key { mut key, id, minted } => {
                self.log.put(b"fgtw: person key opened from this device's kept copy of the space (id ");
                self.log.fp(&id);
                self.log.put(b"), before the first pull");
                self.log.line();
                self.person_hold(key, minted);
                // This frame's copy overwritten: the one kept is `space.person`'s.
                key.fill(0);
                core::hint::black_box(&key);
                self.space.person_said = P_HELD;
                self.person_to_kernel();
            }
            // Sealed under a fleet key this device does not hold (a rotation it took before the person key was sealed again): said apart from a space with no person fact at all, the id with it, because the first is waited out and only the second may ever be minted over (2026-12-13: the Pro on a rotated key, the line the same for both).
            fgtw::person::Found::Elsewhere { id, .. } => {
                self.log.put(b"fgtw: the person key (id ");
                self.log.fp(&id);
                self.log.put(b") is in this device's kept copy of the space, sealed under a fleet key this device does not hold: waiting for the first pull");
                self.log.line();
            }
            fgtw::person::Found::None => {
                self.log.put(b"fgtw: no person fact in this device's kept copy of the space: waiting for the first pull");
                self.log.line();
            }
        }
    }

    fn space_person(&mut self) {
        let Some((hp, fk)) = self.space_ready() else { return };
        let (me, grants) = (self.me, self.log.grants);
        let held = self.space.person.as_ref().map(|(k, m)| (k, *m));
        // A build made with FGTW_NO_MINT set never mints a person key: settle's egg source gives nothing, so a would-be mint ends as "not minted" and nothing is written (owner, 2026-11-17: a device carrying another person's identity, where a mint needs that person's go).
        let wanted = core::cell::Cell::new(false);
        let settled = fgtw::person::settle(
            &mut self.space.space,
            &hp,
            &fk,
            held,
            || {
                wanted.set(true);
                if NO_MINT { alloc::vec::Vec::new() } else { person_eggs(grants, &fk) }
            },
            eagle(),
            &me,
        );
        if NO_MINT && wanted.get() && self.space.person_said != P_MINT_HELD {
            self.space.person_said = P_MINT_HELD;
            self.log.put(b"fgtw: a person key mint for this identity is held (built with FGTW_NO_MINT): it needs the owner's go");
            self.log.line();
            return;
        }
        let s = match settled {
            Ok(s) => s,
            Err(e) => {
                self.log.put(b"fgtw: the person key not written: ");
                self.log.put(e.as_bytes());
                self.log.line();
                return;
            }
        };
        match s.what {
            fgtw::person::Settled::Opened { key, id, minted } => {
                if self.space.person.map(|(k, _)| k) != Some(key) {
                    self.log.put(b"fgtw: person key opened from the fleet's space (id ");
                    self.log.fp(&id);
                    self.log.put(b")");
                    self.log.line();
                    self.person_hold(key, minted);
                }
                self.space.person_said = P_HELD;
            }
            // Ours, from before the fleet key changed: sealed again under the current one, the same mint stamp.
            fgtw::person::Settled::Resealed { id, .. } => self.person_written(s.changed, &id, b"sealed again under the fleet's current key"),
            fgtw::person::Settled::WaitingElsewhere { id, .. } => {
                if self.space.person_said != P_ELSEWHERE {
                    self.space.person_said = P_ELSEWHERE;
                    self.log.put(b"fgtw: the person key (id ");
                    self.log.fp(&id);
                    self.log.put(b") is sealed under a fleet key this device does not hold: waiting for a device that holds it to seal it again; none is minted over it");
                    self.log.line();
                }
            }
            // The identity had none yet: this device minted it, from several eggs (the single egg rule).
            fgtw::person::Settled::Minted { key, id, minted } => {
                self.person_written(s.changed, &id, b"minted for this identity (its first device to run this)");
                self.person_hold(key, minted);
            }
            fgtw::person::Settled::NoEgg => {
                if self.space.person_said != P_NO_EGG {
                    self.space.person_said = P_NO_EGG;
                    self.log.put(b"fgtw: the person key not minted: an egg was missing (no kernel entropy)");
                    self.log.line();
                }
                return;
            }
        }
        self.person_to_kernel();
    }

    /// The person key held here (its old bytes overwritten first), and told to the kernel again.
    fn person_hold(&mut self, key: [u8; 32], minted: i64) {
        if let Some((k, _)) = self.space.person.as_mut() {
            k.fill(0);
        }
        self.space.person = Some((key, minted));
        self.space.person_told = None;
    }

    /// The person key's fact, written into the space under the current fleet key by `settle`, said, kept, and handed to the fleet and fgtw.org (the existing space slot, sealed: fgtw.org never sees the key). Nothing when the space did not change.
    fn person_written(&mut self, changed: bool, id: &[u8; 32], what: &[u8]) {
        if !changed {
            return;
        }
        self.log.put(b"fgtw: the person key (id ");
        self.log.fp(id);
        self.log.put(b") ");
        self.log.put(what);
        self.log.line();
        self.space_keep();
        self.space_to_fleet();
        self.space_seed(true);
    }

    /// The person key handed to the kernel this run and not superseded since (`person_to_kernel`): kists' aliases can be derived. Facets op 2's readiness.
    pub(crate) fn person_in_kernel(&self) -> bool {
        self.space.person_told.is_some()
    }

    /// The person key to the kernel (SYS_UNLOCK op 10) when it does not hold this one: at first, after another was settled on, and after the kernel locked and unlocked again (it wipes the key at lock).
    fn person_to_kernel(&mut self) {
        let Some((key, _)) = self.space.person else { return };
        let unlock = cap(self.log.grants, crate::S_UNLOCK);
        let id = fgtw::person::id(&key);
        if self.space.person_told == Some(id) && ferros_sys::person_key_held(unlock) == Some(true) {
            return;
        }
        if ferros_sys::give_person_key(unlock, &key) {
            self.space.person_told = Some(id);
            self.log.put(b"fgtw: the person key (id ");
            self.log.fp(&id);
            self.log.put(b") handed to the kernel: kists' aliases can be derived");
            self.log.line();
        } else if self.space.person_said != P_KERNEL {
            self.space.person_said = P_KERNEL;
            self.log.put(b"fgtw: the kernel did not take the person key (nobody present, or a kernel from before 2026-11-12)");
            self.log.line();
        }
    }

    /// Op 17 → [generation u32 LE][this device's deck sync u8][the first pull done u8][facts u16 LE].
    pub fn space_reply(&self) -> [u8; 8] {
        let mut r = [0u8; 8];
        r[..4].copy_from_slice(&self.space.generation.to_le_bytes());
        // On while no fleet key is held: the switch's default.
        r[4] = self.kind_key().map_or(true, |kk| ferros_space::deck_sync(&self.space.space, &kk, &self.me)) as u8;
        r[5] = self.space.settled as u8;
        // WHY the cap: two bytes on the wire; a space past 65535 facts is not one this page lists.
        r[6..8].copy_from_slice(&(self.space.space.entries().len().min(u16::MAX as usize) as u16).to_le_bytes());
        r
    }

    /// The person's zone written to the kernel when it differs from what was last written (settings flow identity to device only: the kernel never hands one back). The kernel keeps it in the device settings, and the device follows it unless its settings say otherwise (kernel zone.rs).
    fn space_zone_to_kernel(&mut self) {
        let Some(kk) = self.kind_key() else { return };
        let z = ferros_space::zone(&self.space.space, &kk);
        if self.space.zone_told.as_ref() == Some(&z) {
            return;
        }
        if ferros_sys::zone::set_identity(z.as_ref().map(|(auto, id)| (*auto, id.as_bytes()))) {
            self.log.put(b"fgtw: space: the person's zone to this device: ");
            match &z {
                None => self.log.put(b"none chosen"),
                Some((true, _)) => self.log.put(b"automatic"),
                Some((false, id)) if id.is_empty() => self.log.put(b"a fixed offset"),
                Some((false, id)) => self.log.put(id.as_bytes()),
            }
            self.log.line();
            self.space.zone_told = Some(z);
        } else if !self.space.said_zone {
            // Said once: an older kernel without the zone call, or the vault refused it; tried again at the next join.
            self.space.said_zone = true;
            self.log.put(b"fgtw: space: the kernel did not take the person's zone");
            self.log.line();
        }
    }

    /// Op 22 [automatic u8][the IANA id by hand]: the person chose their zone on this device (the clock page, following them): into the space, out to the fleet and fgtw.org, and to the kernel. → [0 done, 1 not yet: before the first pull, as op 18; 2 not an id].
    pub fn space_zone(&mut self, auto: bool, id: &[u8]) -> u8 {
        if self.space_ready().is_none() || !self.space.settled {
            return 1;
        }
        // WHY the bounds: the id is the map's, and goes into the space as ASCII; tzdata's longest is 30 bytes, the kernel holds 64.
        let Some(id) = core::str::from_utf8(id).ok().filter(|s| s.len() <= 1 << 6 && s.bytes().all(|c| c.is_ascii_graphic())) else { return 2 };
        let (me, Some(kk)) = (self.me, self.kind_key()) else { return 1 };
        if ferros_space::set_zone(&mut self.space.space, &kk, &me, auto, id, eagle()) {
            self.log.put(b"fgtw: space: the person's zone chosen here, to the fleet");
            self.log.line();
            self.space_keep();
            self.space_to_fleet();
            self.space_seed_soon();
        }
        self.space_zone_to_kernel();
        0
    }

    /// The person's language written to the kernel when it differs from what was last written (settings flow identity to device only: the kernel never hands one back). The kernel keeps it in the device settings, and the device follows it unless its settings say otherwise (kernel lang.rs).
    fn space_lang_to_kernel(&mut self) {
        let Some(kk) = self.kind_key() else { return };
        let l = ferros_space::language(&self.space.space, &kk);
        if self.space.lang_told == Some(l) {
            return;
        }
        if ferros_sys::lang::set_identity(l) {
            self.log.put(b"fgtw: space: the person's language to this device: ");
            self.log.put(l.as_ref().map_or(b"none chosen".as_slice(), |c| c.as_slice()));
            self.log.line();
            self.space.lang_told = Some(l);
        } else if !self.space.said_lang {
            // Said once: an older kernel without the language call, or the vault refused it; tried again at the next join.
            self.space.said_lang = true;
            self.log.put(b"fgtw: space: the kernel did not take the person's language");
            self.log.line();
        }
    }

    /// Op 23 [the ISO 639-3 code, three letters]: the person chose their language on this device (the language page, following them): into the space, out to the fleet and fgtw.org, and to the kernel. → [0 done, 1 not yet: before the first pull, as op 18; 2 not a code].
    pub fn space_lang(&mut self, code: &[u8]) -> u8 {
        if self.space_ready().is_none() || !self.space.settled {
            return 1;
        }
        // WHY: the code is the map's, and goes into the space as a vsf `wl`, which takes three lowercase letters and nothing else.
        let Ok(code) = <[u8; 3]>::try_from(code) else { return 2 };
        if !code.iter().all(u8::is_ascii_lowercase) {
            return 2;
        }
        let (me, Some(kk)) = (self.me, self.kind_key()) else { return 1 };
        if ferros_space::set_language(&mut self.space.space, &kk, &me, code, eagle()) {
            self.log.put(b"fgtw: space: the person's language chosen here, to the fleet");
            self.log.line();
            self.space_keep();
            self.space_to_fleet();
            self.space_seed_soon();
        }
        self.space_lang_to_kernel();
        0
    }

    /// The person's number base written to the kernel when it differs from what was last written (settings flow identity to device only: the kernel never hands one back). The kernel keeps it in the device settings, and the device follows it unless its settings say otherwise (kernel base.rs).
    fn space_base_to_kernel(&mut self) {
        let Some(kk) = self.kind_key() else { return };
        let b = ferros_space::base(&self.space.space, &kk);
        if self.space.base_told == Some(b) {
            return;
        }
        if ferros_sys::base::set_identity(b) {
            self.log.put(b"fgtw: space: the person's number base to this device: ");
            match b {
                None => self.log.put(b"none chosen"),
                Some(c) => {
                    self.log.put(b"tatau code A#");
                    self.log.dec(c as u64);
                }
            }
            self.log.line();
            self.space.base_told = Some(b);
        } else if !self.space.said_base {
            // Said once: an older kernel without SYS_BASE, or the vault refused it; tried again at the next join.
            self.space.said_base = true;
            self.log.put(b"fgtw: space: the kernel did not take the person's number base");
            self.log.line();
        }
    }

    /// Op 35 [tatau's code]: the person chose their number base on this device (the settings page, following them): into the space, out to the fleet and fgtw.org, and to the kernel. → [0 done, 1 not yet: before the first pull, as op 18; 2 not a base].
    pub fn space_base(&mut self, code: u8) -> u8 {
        if self.space_ready().is_none() || !self.space.settled {
            return 1;
        }
        let (me, Some(kk)) = (self.me, self.kind_key()) else { return 1 };
        if ferros_space::base(&self.space.space, &kk) != Some(code) {
            if !ferros_space::set_base(&mut self.space.space, &kk, &me, code, eagle()) {
                return 2;
            }
            self.log.put(b"fgtw: space: the person's number base chosen here, to the fleet");
            self.log.line();
            self.space_keep();
            self.space_to_fleet();
            self.space_seed_soon();
        }
        self.space_base_to_kernel();
        0
    }

    /// Do not disturb written to the kernel when it differs from what was last written (preference 40; settings flow identity to device only: the kernel never hands it back). Never switched is off.
    fn space_dnd_to_kernel(&mut self) {
        let Some(kk) = self.kind_key() else { return };
        let d = ferros_space::dnd(&self.space.space, &kk);
        if self.space.dnd_told == Some(d) {
            return;
        }
        if ferros_sys::dnd::set_identity(d == Some(true)) {
            self.log.put(if d == Some(true) { b"fgtw: space: the person's do not disturb to this device: on".as_slice() } else { b"fgtw: space: the person's do not disturb to this device: off" });
            self.log.line();
            self.space.dnd_told = Some(d);
        } else if !self.space.said_dnd {
            // Said once: an older kernel without preference 40, or the vault refused it; tried again at the next join.
            self.space.said_dnd = true;
            self.log.put(b"fgtw: space: the kernel did not take the person's do not disturb");
            self.log.line();
        }
    }

    /// Op 24 [on]: the person switched do not disturb on this device (the quick row): into the space, out to the fleet and fgtw.org, and to the kernel. → [0 done, 1 not yet: before the first pull, as op 18].
    pub fn space_dnd(&mut self, on: bool) -> u8 {
        if self.space_ready().is_none() || !self.space.settled {
            return 1;
        }
        let (me, Some(kk)) = (self.me, self.kind_key()) else { return 1 };
        if ferros_space::set_dnd(&mut self.space.space, &kk, &me, on, eagle()) {
            self.log.put(b"fgtw: space: the person's do not disturb switched here, to the fleet");
            self.log.line();
            self.space_keep();
            self.space_to_fleet();
            self.space_seed_soon();
        }
        self.space_dnd_to_kernel();
        0
    }

    /// The settings that follow the person (docs/SETTINGS.md "What follows the person"; ahau_core::follow) written to the kernel, each when it differs from what was last written this run (settings flow identity to device only: the kernel never hands one back). The kernel keeps each in the device settings and puts it into effect when it differs from the one it last kept and the device follows (kernel follow.rs), so a fresh device takes every one at its first join.
    /// A guard is written like the rest; the kernel only ever turns one on by it.
    fn space_follow_to_kernel(&mut self) {
        let Some(kk) = self.kind_key() else { return };
        for (i, a) in ahau_core::follow::ALL.iter().enumerate() {
            // The fact by the setting's name: ferros_space's table and ahau_core's share names, no order.
            let Some(fact) = ferros_space::settings::by_name(a.name) else { continue };
            let v = fact.get(&self.space.space, &kk);
            if self.space.follow_told[i] == Some(v) {
                continue;
            }
            if ferros_sys::follow::set_identity(i as u8, v) {
                self.log.put(b"fgtw: space: the person's ");
                self.log.put(a.name.as_bytes());
                self.log.put(b" to this device: ");
                match v {
                    None => self.log.put(b"none chosen"),
                    Some(v) => {
                        self.log.put(b"A#");
                        self.log.dec(v);
                    }
                }
                self.log.line();
                self.space.follow_told[i] = Some(v);
            } else if !self.space.said_follow {
                // Said once: an older kernel without SYS_FOLLOW, a value this kernel's range refuses, or the vault refused it; tried again at the next join.
                self.space.said_follow = true;
                self.log.put(b"fgtw: space: the kernel did not take the person's ");
                self.log.put(a.name.as_bytes());
                self.log.line();
            }
        }
        for (thing, down, muted) in ferros_space::settings::kist_sounds(&self.space.space, &kk) {
            if self.space.kist_sound_told.iter().any(|t| *t == (thing, down, muted)) {
                continue;
            }
            if ferros_sys::follow::set_kist_identity(&ferros_sys::Node { thing, down, muted }) {
                self.log.put(b"fgtw: space: the person's level for a kist's sound to this device: A#");
                self.log.dec(down as u64);
                self.log.put(if muted { b", muted".as_slice() } else { b", not muted" });
                self.log.line();
                self.space.kist_sound_told.retain(|t| t.0 != thing);
                self.space.kist_sound_told.push((thing, down, muted));
            } else if !self.space.said_follow {
                self.space.said_follow = true;
                self.log.put(b"fgtw: space: the kernel did not take the person's level for a kist's sound");
                self.log.line();
            }
        }
    }

    /// Op 45 [the setting's number][its value u64 LE]: the person chose a setting that follows them on this device (a settings page, the device following them): into the space, out to the fleet and fgtw.org, and to the kernel. → [0 done, 1 not yet: before the first pull, as op 18; 2 no such setting, or a value outside its range].
    /// The page has already set the value on this device, so a choice made before the first pull, or offline, stands here and is not the identity's.
    pub fn space_follow(&mut self, setting: u8, value: u64) -> u8 {
        // WHY the checks: the number and the value are the map's, and the value goes into the person's space for every device of theirs.
        let Some(a) = ahau_core::follow::ALL.get(setting as usize).filter(|_| ahau_core::follow::ok(setting, value)) else { return 2 };
        let Some(fact) = ferros_space::settings::by_name(a.name) else { return 2 };
        if self.space_ready().is_none() || !self.space.settled {
            return 1;
        }
        let (me, Some(kk)) = (self.me, self.kind_key()) else { return 1 };
        if fact.set(&mut self.space.space, &kk, &me, value, eagle()) {
            self.log.put(b"fgtw: space: the person's ");
            self.log.put(a.name.as_bytes());
            self.log.put(b" chosen here, to the fleet");
            self.log.line();
            self.space_keep();
            self.space_to_fleet();
            self.space_seed_soon();
        }
        self.space_follow_to_kernel();
        0
    }

    /// Op 46 [the kist's thing 32][level][muted]: the person set a kist's sound level or mute on this device (the Sound page, the device following them): into the space, out to the fleet and fgtw.org, and to the kernel. → [0 done, 1 not yet: before the first pull].
    pub fn space_kist_sound(&mut self, thing: &[u8; 32], down: u8, muted: bool) -> u8 {
        if self.space_ready().is_none() || !self.space.settled {
            return 1;
        }
        let (me, Some(kk)) = (self.me, self.kind_key()) else { return 1 };
        if ferros_space::settings::set_kist_sound(&mut self.space.space, &kk, &me, thing, down, muted, eagle()) {
            self.log.put(b"fgtw: space: the person's level for a kist's sound set here, to the fleet");
            self.log.line();
            self.space_keep();
            self.space_to_fleet();
            self.space_seed_soon();
        }
        self.space_follow_to_kernel();
        0
    }

    /// Op 18 [on]: this device's deck follows the fleet's (1) or keeps its own (0). Refused (1) before the first pull: the switch is a fact of the person's space, and a fresh device's copy of it is not yet theirs.
    pub fn space_switch(&mut self, on: bool) -> u8 {
        if self.space_ready().is_none() || !self.space.settled {
            return 1;
        }
        let (me, Some(kk)) = (self.me, self.kind_key()) else { return 1 };
        if ferros_space::set_deck_sync(&mut self.space.space, &kk, &me, on, eagle()) {
            self.log.put(if on { b"fgtw: space: this device's deck follows the fleet's".as_slice() } else { b"fgtw: space: this device keeps a deck of its own" });
            self.log.line();
            self.space_keep();
            self.space_join();
            self.space_to_fleet();
            self.space_seed_soon();
        }
        0
    }
}

/// The eggs a new person key is minted from (`fgtw::person::settle` asks only when the identity has none), each its own source: the kernel's entropy (KOHI's: the firmware TRNG, RNDR and the kernel's timing jitter under a health test), this process's own timing jitter, and the fleet key (minted by whichever device founded this epoch's key, often another device).
/// No eggs at all when the kernel gives no entropy, so settle mints nothing: never minted from fewer.
/// One row of op 43: kind, name, when it was kept, opens this device.
fn tag_row(kind: u8, name: &[u8; 8], added: i64, opens: bool) -> [u8; 18] {
    let mut r = [0u8; 18];
    r[0] = kind;
    r[1..9].copy_from_slice(name);
    r[9..17].copy_from_slice(&added.to_le_bytes());
    r[17] = opens as u8;
    r
}

fn person_eggs(grants: u64, fleet_key: &[u8; 32]) -> Vec<Vec<u8>> {
    let mut kernel = alloc::vec![0u8; 64];
    if ferros_sys::entropy(cap(grants, crate::S_ENTROPY), &mut kernel) != kernel.len() as u64 {
        kernel.fill(0);
        return Vec::new();
    }
    alloc::vec![kernel, jitter_egg(), fleet_key.to_vec()]
}

/// This process's own timing jitter, one egg of the person key's mint: the counter read around a little hashing whose input is the readings so far, so each run's timing feeds the next. Its low byte per sample, taken whole; the mint hashes it. Measured here, in EL0, apart from the kernel's own jitter source.
fn jitter_egg() -> Vec<u8> {
    let mut out = Vec::with_capacity(JITTER_SAMPLES);
    let mut h = blake3::Hasher::new();
    let mut last = now();
    for _ in 0..JITTER_SAMPLES {
        h.update(&last.to_le_bytes());
        let _ = h.finalize();
        let t = now();
        out.push((t - last) as u8);
        last = t;
    }
    out
}
