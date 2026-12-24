//! Wire frames: every Photon datagram is one VSF document (`RÅ<`). The header carries the eagle time (`e6`, oscillations), a provenance hash (`hp`), the sender's device Ed25519 key (`ke`) and its signature over the 32-byte provenance only (`ge`); the section name says what the frame is (photon/src/network/fgtw/protocol.rs to_vsf_bytes / from_vsf_bytes).
//!
//! - `ping`: a device-signed envelope (fgtw's `signed_frame`, since Photon's signed frames of 2026-12-22), one field `ask`, 32 bytes the pinger picks. Signed with the device's Ed25519 key alone: presence is the lowest tier, and Photon reads ping and pong on the anchor.
//! - `pong`: the same envelope by the responder, `ask` echoing the ping's; optional `obs` (the pinger's observed address: IP bytes + port BE) and `enc` (a sealed tail this side doesn't produce). The sender is the header's signer and the time the header's stamp.
//!   The single-signature form of before (the ask as the header's provenance, signed alone) is not read: such a frame parses as nothing.
//! - `msg` and `ack` (a photon and its acknowledgement) are the Photon app's and are neither built nor read here: they parse as [`Frame::Other`] by their section's name. Their single-signature builders and readers went with the ping's on 2026-12-23.
//! - `pt_ack`: unsigned; provenance = BLAKE3(the acked datagram), inline `pt_ack:u0,u0` — the small-packet delivery ack (pt/packets.rs).

use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use fgtw::keys::Keypair;
use vsf::file_format::VsfHeader;
use vsf::types::{EtType, VsfType};
use vsf::VsfBuilder;

/// Photon's UDP port.
pub const PORT: u16 = 4383;

/// A parsed frame. A ping or a pong is one only once its envelope verified under its own key (`parse`); the others' signatures are not yet checked: see [`Frame::verified`].
#[derive(Debug, Clone, PartialEq)]
pub enum Frame {
    Ping { time: i64, key: [u8; 32], ask: [u8; 32] },
    Pong { time: i64, key: [u8; 32], ask: [u8; 32], obs: Option<Vec<u8>> },
    PtAck { hp: [u8; 32] },
    /// A well-formed VSF frame of a kind this core doesn't handle (its section name).
    Other(String),
}

/// The 32 bytes a ping asks with and its pong echoes: no secret, only fresh per ping (BLAKE3(device key ‖ time LE)).
pub fn ping_ask(key: &[u8; 32], time: i64) -> [u8; 32] {
    let mut h = blake3::Hasher::new();
    h.update(key);
    h.update(&time.to_le_bytes());
    *h.finalize().as_bytes()
}

/// A presence ping from this device, asking with `ask`.
pub fn ping(signer: &Keypair, time: i64, ask: &[u8; 32]) -> Vec<u8> {
    let mut section = vsf::VsfSection::new("ping");
    section.add_field("ask", VsfType::hb(ask.to_vec()));
    fgtw::pq::signed_frame(section, signer, time).unwrap_or_default()
}

/// The answer to a ping that asked with `ask`, echoing the address it came from (`obs`: IP bytes + port big-endian).
pub fn pong(signer: &Keypair, time: i64, ask: &[u8; 32], obs: Option<&[u8]>) -> Vec<u8> {
    let mut section = vsf::VsfSection::new("pong");
    section.add_field("ask", VsfType::hb(ask.to_vec()));
    if let Some(a) = obs {
        section.add_field("obs", VsfType::hb(a.to_vec()));
    }
    fgtw::pq::signed_frame(section, signer, time).unwrap_or_default()
}

/// The small-packet delivery ack for a received datagram (unsigned: its provenance is the datagram's hash).
pub fn pt_ack(time: i64, datagram: &[u8]) -> Vec<u8> {
    VsfBuilder::new()
        .creation_time_oscillations(time)
        .provenance_hash(*blake3::hash(datagram).as_bytes())
        .provenance_only()
        .add_inline_field("pt_ack", vec![VsfType::u(0, false), VsfType::u(0, false)])
        .build()
        .unwrap_or_default()
}

fn arr<const N: usize>(v: &[u8]) -> Option<[u8; N]> {
    v.try_into().ok()
}

/// Parse a datagram. A ping or a pong is verified here (its whole-file signature under the header's own key); the others carry no check yet.
pub fn parse(bytes: &[u8]) -> Option<Frame> {
    if bytes.len() < 4 || &bytes[0..3] != "RÅ".as_bytes() || bytes[3] != b'<' {
        return None;
    }
    let (header, end) = VsfHeader::decode(bytes).ok()?;
    let hp = match &header.provenance_hash {
        VsfType::hp(b) => arr::<32>(b),
        _ => None,
    };
    if header.fields.iter().any(|f| f.name == "pt_ack") {
        return Some(Frame::PtAck { hp: hp? });
    }
    let time = match &header.creation_time {
        Some(VsfType::e(EtType::e6(v))) => Some(*v),
        _ => None,
    };
    let section = header.primary_section(bytes, end).ok()?;
    let one = |name: &str| section.get_field(name).and_then(|f| f.values.first().cloned());
    // Presence: an envelope, taken only when it verifies; its signer is the sender.
    if section.name == "ping" || section.name == "pong" {
        let (_, key) = fgtw::pq::open_frame(bytes).ok()?;
        let ask = match one("ask")? {
            VsfType::hb(b) => arr::<32>(&b)?,
            _ => return None,
        };
        let time = time?;
        if section.name == "ping" {
            return Some(Frame::Ping { time, key, ask });
        }
        let obs = match one("obs") {
            Some(VsfType::hb(b)) => Some(b),
            _ => None,
        };
        return Some(Frame::Pong { time, key, ask, obs });
    }
    Some(Frame::Other(section.name.clone()))
}

impl Frame {
    /// The signer's device key, for signed frames.
    pub fn key(&self) -> Option<[u8; 32]> {
        match self {
            Frame::Ping { key, .. } | Frame::Pong { key, .. } => Some(*key),
            _ => None,
        }
    }

    /// Whether the frame's signature verified: a ping or a pong, which are frames only once their envelopes verified (`parse`).
    pub fn verified(&self) -> bool {
        matches!(self, Frame::Ping { .. } | Frame::Pong { .. })
    }
}
