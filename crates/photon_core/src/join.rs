//! The device's half of joining a Photon fleet over the mesh (photon docs/pairing-v2.md "The ceremony over the mesh"; photon src/network/fgtw/protocol.rs build_bind_req_vsf / parse_fleet_resp_vsf / parse_fanout_resp_vsf; src/network/udp.rs build_lan_discovery): the device's keys across the three signature families, derived from an ira-rooted secret exactly as the app derives its from the machine fingerprint (fgtw src/pq.rs `SigningBundle::derive`, `eggs`); the frames themselves are fgtw's (`fgtw::protocol`, re-exported here); what is the device's own is what to do with the `fleet_resp` and `fanout_resp` a sponsor hands back (fold the chain against our own roots, open the fan-out with our own ira). The chain fold, the egg verification and the fan-out open are `fgtw`'s own code, so what the device accepts is what the app and the worker accept.
//!
//! Time is the caller's (eagle oscillations), as everywhere in this crate; byte compatibility with the app is pinned by tools/photon-interop.

use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicU8, Ordering};
use fgtw::fleet::{scheme, Egg, MembershipBlob};
use fgtw::keys::Keypair;
use fgtw::pq::{FleetSigner, KeyBundle, SigningBundle};

/// This device's keys across the families the fleet signs with: Ed25519 (the device key itself), its lattice key and SLH-DSA-SHA2-128s, all derived from one secret.
/// They are fgtw's own `SigningBundle`, the one derivation the app runs, held here and not copied (until 2026-12-23 this crate derived the same keys a second time, from when the bundle needed std).
/// Both lattice keys are held across the fleet's move from Falcon-512 to the Spirix scheme, as Photon's live signer holds them (photon fleet.rs `DeviceSigner::Live`): one Ed25519 key and one SLH-DSA key under both.
/// Which lattice key signs is the chain's word and never these keys' choice: a chain op is asked for by the mask the chain declares for the device, and the egg comes from the key that mask names; an envelope and the stated bundle follow `lattice_now`.
pub struct DeviceKeys {
    /// The keys on the Falcon lattice scheme.
    falcon: SigningBundle,
    /// The same keys with the lattice key of the Spirix scheme (fgtw's `SigningBundle::on_spirix`).
    spirix: SigningBundle,
    /// The device's anchor, where it has one: the public half of the key its kernel derives from the die's own secret (`stated_on`), stated beside its signature on the chain ops that record the hardware.
    anchor: Option<[u8; 32]>,
    /// The lattice scheme the device's own chain declares for it (`scheme::FALCON512` or `scheme::FN_DSA_512_SPIRIX`), `LATTICE_NO_WORD` until a chain says (`chain_says`).
    /// In memory only: the chain kept in the vault is the record, and it is read again at every start before anything is signed.
    lattice: AtomicU8,
}

/// No chain has said which lattice key it knows this device by: before the device's own chain is first held, and on a device that is in no chain.
const LATTICE_NO_WORD: u8 = u8::MAX;

impl DeviceKeys {
    /// Two lattice keygens, one a scheme.
    pub fn derive(fingerprint: &[u8]) -> Self {
        let falcon = SigningBundle::derive(fingerprint);
        let spirix = falcon.on_spirix().expect("a derived bundle holds the seed of its successor");
        DeviceKeys { falcon, spirix, anchor: None, lattice: AtomicU8::new(LATTICE_NO_WORD) }
    }

    /// These keys as a ferros device's own, on the hardware whose anchor is `anchor` (none from a kernel with no anchor, which then states nothing).
    pub fn stated_on(mut self, anchor: Option<[u8; 32]>) -> Self {
        self.anchor = anchor;
        self
    }

    /// The chain's word for this device's lattice key, taken from a chain this device is a current member of (the caller has folded it); a chain that names this device nowhere says nothing.
    /// One way only: a chain that declares the Spirix key never declares Falcon again (the fold refuses it), so an older copy arriving late does not turn the keys back.
    /// True when this call turned the keys from Falcon to the Spirix scheme: what was signed for readers that check against the chain's bundle for this device (an alias binding, a device list's vouch) no longer verifies and is signed again.
    pub fn chain_says(&self, blob: &MembershipBlob) -> bool {
        if self.lattice.load(Ordering::Acquire) == scheme::FN_DSA_512_SPIRIX {
            return false;
        }
        let me = self.device_pubkey();
        if !blob.is_member(&me) {
            return false;
        }
        let mask = blob.declared_mask(&me);
        let Some(word) = [scheme::FN_DSA_512_SPIRIX, scheme::FALCON512].into_iter().find(|s| mask & (1 << s) != 0) else { return false };
        let before = self.lattice.swap(word, Ordering::AcqRel);
        before == scheme::FALCON512 && word == scheme::FN_DSA_512_SPIRIX
    }

    /// Whether this device signs its envelopes and states its bundle under the Spirix lattice key: the chain's word when it has given one, else the move's switch (a device in no chain yet joins under the key the build declares).
    pub fn lattice_now(&self) -> bool {
        match self.lattice.load(Ordering::Acquire) {
            scheme::FN_DSA_512_SPIRIX => true,
            scheme::FALCON512 => false,
            _ => fgtw::pq::LATTICE_MOVE,
        }
    }

    /// The signer of this device's Declare (photon fleet.rs `declare_device`): once the move's switch is thrown (`fgtw::pq::LATTICE_MOVE`) the Spirix bundle, which signs its own declaration, and holding the chain that carries it turns these keys over (`chain_says`).
    /// With the switch off, these keys as the chain knows them.
    pub fn declares(&self) -> Declares<'_> {
        self.declares_on(fgtw::pq::LATTICE_MOVE)
    }

    /// `declares` with the switch said outright (as fgtw's `epoch_bundle_on`): what the tests hold both sides of the move with.
    /// With it off the bundle is the Falcon one unless the chain already knows the device by its Spirix key, which is never declared back.
    pub fn declares_on(&self, moved: bool) -> Declares<'_> {
        Declares { keys: self, moved: moved || self.lattice.load(Ordering::Acquire) == scheme::FN_DSA_512_SPIRIX }
    }

    pub fn device_pubkey(&self) -> [u8; 32] {
        self.falcon.keypair().public.to_bytes()
    }

    /// The Ed25519 half as a dalek signing key: what PT SPECs are signed with (pt).
    pub fn signing_key(&self) -> ed25519_dalek::SigningKey {
        ed25519_dalek::SigningKey::from_bytes(&self.falcon.keypair().secret.to_bytes())
    }

    /// The public bundle this device states now (`lattice_now`).
    pub fn public(&self) -> KeyBundle {
        if self.lattice_now() { self.spirix.public() } else { self.falcon.public() }
    }
}

impl FleetSigner for DeviceKeys {
    fn keypair(&self) -> &Keypair {
        self.falcon.keypair()
    }

    /// One egg per scheme in `schemes` that this device holds (fgtw's bundle lays them; seeded from the secret and the message, so a given key and message always yield the same egg).
    /// By the scheme asked for: the mask is the chain's word for this device on a chain op, and these keys' own stated bundle on an envelope.
    fn eggs(&self, msg: &[u8], schemes: scheme::Mask) -> Vec<Egg> {
        if schemes & (1 << scheme::FN_DSA_512_SPIRIX) != 0 { self.spirix.eggs(msg, schemes) } else { self.falcon.eggs(msg, schemes) }
    }

    fn bundle(&self) -> Option<KeyBundle> {
        Some(self.public())
    }

    /// The anchor and the ferros kind, as a remove, a lock, an unlock and a checkpoint record them beside this device's signature (fgtw's chain op of 2026-12-23: the plate at every modify); nothing where the keys were given no anchor (an epoch's signer, a test's).
    fn hardware(&self) -> (Option<[u8; 32]>, u8) {
        match self.anchor {
            Some(a) => (Some(a), fgtw::fleet::plate::FERROS),
            None => (None, fgtw::fleet::plate::UNSTATED),
        }
    }
}

/// A device's keys as its Declare is signed (`DeviceKeys::declares`): the Spirix bundle alone once the move's switch is thrown or the chain knows the device by it, else the Falcon bundle alone.
pub struct Declares<'a> {
    keys: &'a DeviceKeys,
    moved: bool,
}

impl FleetSigner for Declares<'_> {
    fn keypair(&self) -> &Keypair {
        self.keys.keypair()
    }

    fn eggs(&self, msg: &[u8], schemes: scheme::Mask) -> Vec<Egg> {
        if self.moved { self.keys.spirix.eggs(msg, schemes) } else { self.keys.falcon.eggs(msg, schemes) }
    }

    fn bundle(&self) -> Option<KeyBundle> {
        if self.moved { self.keys.spirix.bundle() } else { self.keys.falcon.bundle() }
    }

    fn hardware(&self) -> (Option<[u8; 32]>, u8) {
        self.keys.hardware()
    }
}

// The frames between fleet devices are fgtw's (`fgtw::protocol`, fgtw MIGRATION.md step 5, 2026-10-31): the beacon, the binding request and its `bind_req` envelope, the departure request, `fleet_req` / `fleet_resp` / `fanout_resp` — one codec with the app and every other fleet client, not a copy pinned against it. Builders take this device's keys (`DeviceKeys` is a `FleetSigner`) and the caller's eagle time.
pub use fgtw::protocol::{beacon, bind_req, bind_request, depart_consent, depart_deny, depart_req, parse_depart_deny, parse_beacon, DepartReq, BEACON_PORT, BEACON_V4, BEACON_V6, DEPART_DESK, DEPART_NEW_OWNER, PORT};

/// A device-signed frame from a peer, by its section.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Inbound {
    /// A membership chain for handle `hp` (`MembershipBlob::to_vsf_bytes` inside).
    FleetResp { hp: [u8; 32], chain: Vec<u8> },
    /// A fan-out blob for handle `hp` (`fanout_to_bytes` inside).
    FanoutResp { hp: [u8; 32], blob: Vec<u8> },
    /// A member picked this joining device (`fgtw::protocol::bind_select`): the fleet's handle proof and the selected device's key. Binds nothing; the sender is the selecting member.
    BindSelect { hp: [u8; 32], joiner: [u8; 32] },
    /// Some other envelope frame, by section name (a sibling's control traffic the device does not handle yet).
    Other(String),
}

/// Verify a device-signed envelope frame (fgtw's `open_frame`: the file signature under its own `ke`) and sort it by section. Returns the frame and the signing device. Pings, pongs and photons are not envelopes (their signature covers the provenance alone) — `wire::parse` reads those.
pub fn parse_frame(bytes: &[u8]) -> Result<(Inbound, [u8; 32]), String> {
    use fgtw::protocol::{field_ge, field_handle_proof, open_frame};
    let (section, signer) = open_frame(bytes)?;
    let frame = match section.name.as_str() {
        "fleet_resp" => Inbound::FleetResp { hp: field_handle_proof(&section, "hp").ok_or("fleet_resp missing hp")?, chain: field_ge(&section, "ch").ok_or("fleet_resp missing ch")? },
        "fanout_resp" => Inbound::FanoutResp { hp: field_handle_proof(&section, "hp").ok_or("fanout_resp missing hp")?, blob: field_ge(&section, "bl").ok_or("fanout_resp missing bl")? },
        "bind_select" => Inbound::BindSelect {
            hp: field_handle_proof(&section, "hp").ok_or("bind_select missing hp")?,
            joiner: match section.get_field("dev").and_then(|f| f.values.first()) {
                Some(vsf::VsfType::ke(b)) if b.len() == 32 => b.as_slice().try_into().map_err(|_| "bind_select dev")?,
                _ => return Err("bind_select missing dev".into()),
            },
        },
        other => Inbound::Other(other.to_string()),
    };
    Ok((frame, signer))
}

/// A chain handed to this device: it must claim slot `handle_proof`, its genesis must be this identity's (the canonical key from `identity_seed`), and it must fold. Returns the chain and whether `me` is a current member — green when true.
pub fn adopt_chain(handle_proof: &[u8; 32], identity_seed: &[u8; 32], me: &[u8; 32], chain: &[u8]) -> Result<(MembershipBlob, bool), String> {
    let blob = MembershipBlob::from_vsf_bytes(chain)?;
    if blob.genesis_handle_proof() != Some(*handle_proof) {
        return Err("chain claims a different handle".into());
    }
    if !blob.genesis_identity_matches(identity_seed) {
        return Err("chain is not this identity's fleet".into());
    }
    let members = blob.fold().map_err(|e| alloc::format!("chain does not fold: {e:?}"))?;
    let bound = members.contains(me);
    Ok((blob, bound))
}

/// A fan-out blob handed to this device: `Some((revision, fleet key))` when it holds a wrap for our ira and its header's epoch bundle is the one the key derives (a header we cannot reproduce is refused — the app's `open_checked`); None when no wrap is ours.
pub fn open_fanout(handle_proof: &[u8; 32], blob: &[u8], keys: &DeviceKeys, identity_seed: &[u8; 32]) -> Result<Option<(u64, [u8; 32])>, String> {
    let f = fgtw::fanout::fanout_from_bytes_full(blob)?;
    let Some(k) = fgtw::fanout::fanout_open(handle_proof, &f.kfp, &f.wraps, keys.keypair(), identity_seed) else { return Ok(None) };
    // The epoch signing bundle derives from the fleet key under its own domain, on either side of the lattice move (fgtw pq.rs `epoch_bundle_named`): a header written before it names the Falcon bundle until the fan-out is next written.
    if fgtw::pq::epoch_bundle_named(&k, &f.epoch_pub).is_none() {
        return Err("fanout: header epoch bundle does not match the fleet key — tampered header".into());
    }
    Ok(Some((f.revision, k)))
}

/// The 23 words this device shows for the sponsor to type: its device key masked to the fleet (fgtw pair.rs).
pub fn pair_words(device_pubkey: &[u8; 32], identity_seed: &[u8; 32]) -> String {
    fgtw::pair::masked_device_words(device_pubkey, identity_seed)
}

/// Eagle oscillations from a UTC wall clock (seconds since 1970 and the fraction as counter ticks over its rate): the legacy epoch label 1969-07-20T20:17:40 UTC the app's stamps count from (vsf eagle_time.rs `EAGLE_EPOCH_UNIX_SECS`).
pub fn eagle_from_utc(secs: i64, ticks: u64, hz: u64) -> i64 {
    const EPOCH: i64 = -14_182_940;
    let ops = vsf::OSCILLATIONS_PER_SECOND as i128;
    let whole = (secs as i128 - EPOCH as i128) * ops;
    let frac = if hz == 0 { 0 } else { (ticks as i128 * ops) / hz as i128 };
    (whole + frac) as i64
}
