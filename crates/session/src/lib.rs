//! THE FLEET SESSION (docs/FLEET-SESSION.md): one device of a person's fleet working another, the origin's attest the consent for every request.
//! The owner, 2026-12-07: "USB, LAN, WAN, those are just connection priorities"; "First actual priority is the bridge work to make the identity handle the auth, rustdesk style".
//!
//! The session is fgtw's bridge (fgtw BRIDGE.md, `fgtw::bridge`): its hello and welcome, its 256-bit requests, its keys.
//! This crate is ferros's binding of it:
//! - [`verbs`]: the verbs a ferros device offers, the fleet's own (`fgtw::bridge::VERBS`) and ferros's list under its own domain.
//! - [`wire`]: the documents a carrier carries beside the bridge's four (a sealed blob in pieces, a refusal), and which document is which.
//! - [`host`]: the far device's end, the identity service's on a device.
//! - [`operator`]: the origin's end, the bridge on a computer today.
//! - [`facts`]: the document the `facts` verb answers.
//! - [`cable`]: the document the `cable` verb answers.
//!
//! Every end is a machine: documents in, documents out, no socket, no clock, no thread.
//! A carrier (USB, a LAN, a WAN path, a relay) delivers whole documents and is told nothing else.
#![no_std]

extern crate alloc;

pub mod cable;
pub mod facts;
pub mod host;
pub mod operator;
pub mod screen;
pub mod verbs;
pub mod wire;

#[cfg(test)]
mod tests;
