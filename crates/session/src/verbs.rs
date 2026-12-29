//! THE LIST a ferros device offers (fgtw BRIDGE.md law 4: every verb is a line of the fleet's list or of one list an app registers under its own domain).
//! Every line but one is the fleet's, taken from `fgtw::bridge::VERBS` by name: ferros answered console, screen, facts and sources first under a domain of its own, and fgtw's list has had them since 68644df (`sources` as the entropy measurement since 8a1e1b8).
//! The one of ferros's own is [`CABLE`], under the domain [`DOMAIN`].
//! A verb's identity is the hash of its line, so none of these can come to mean something else.

use alloc::vec::Vec;
use fgtw::bridge::{Answers, Takes, Verb};

/// ferros's own list's domain.
pub const DOMAIN: &str = "ferros";

/// ONE COMMAND OF THE CABLE, CARRIED (docs/FLEET-SESSION.md "The cable's commands over a session"; the owner, 2026-12-07: "USB, LAN, WAN, those are just connection priorities"): the request's blob is a command as the cable carries one ([cap 32][op][params], ferros_cable `command`), and the answer's blob is a [`crate::cable`] document holding the device's reply to it.
/// The session only carries: the device's kernel runs the command through the cable's own dispatch and the cable's own checks, so a build answers over a session exactly what it answers over USB and nothing more.
pub const CABLE: Verb = Verb { domain: DOMAIN, name: "cable", takes: Takes::Blob, answers: Answers::Blob, default_on: true };

/// What a request for a row of the table asks the device to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    /// The table's identities: answered by the session itself.
    Offers,
    /// The device's log: a `device_log` document, the console and the ledger's system entries.
    Log,
    Console,
    Screen,
    Facts,
    Sources,
    Restart,
    /// A kist's capsule, the request's blob: offered to this device's stower, which checks it as any capsule and stows it with no tap (the session is the person's consent).
    Stow,
    /// A command of the cable, the request's blob ([`CABLE`]): run by the kernel as the cable's is, its reply the answer.
    Cable,
}

/// THE TABLE: every verb a ferros device offers a verified session, each with what it does.
/// One place: the far device answers from it, and `offers` says it.
pub fn table() -> Vec<(Verb, What)> {
    let fleet = |name: &str, what: What| fgtw::bridge::verb(name).map(|v| (*v, what));
    [fleet("offers", What::Offers), fleet("log", What::Log), fleet("restart", What::Restart), fleet("console", What::Console), fleet("screen", What::Screen), fleet("facts", What::Facts), fleet("sources", What::Sources), fleet("stow", What::Stow), Some((CABLE, What::Cable))].into_iter().flatten().collect()
}

/// A verb of the table by the name a person types, with what it does.
pub fn named(name: &str) -> Option<(Verb, What)> {
    table().into_iter().find(|(v, _)| v.name == name)
}
