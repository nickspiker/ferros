//! THE LIST a ferros device offers (fgtw BRIDGE.md law 4: every verb is a line of the fleet's list or of one list an app registers under its own domain).
//! Every line is the fleet's, taken from `fgtw::bridge::VERBS` by name: ferros answered console, screen, facts and sources first under a domain of its own, and fgtw's list has had them since 68644df (`sources` as the entropy measurement since 8a1e1b8).
//! A verb's identity is the hash of its line, so none of these can come to mean something else.

use alloc::vec::Vec;
use fgtw::bridge::Verb;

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
}

/// THE TABLE: every verb a ferros device offers a verified session, each with what it does.
/// One place: the far device answers from it, and `offers` says it.
pub fn table() -> Vec<(Verb, What)> {
    let fleet = |name: &str, what: What| fgtw::bridge::verb(name).map(|v| (*v, what));
    [fleet("offers", What::Offers), fleet("log", What::Log), fleet("restart", What::Restart), fleet("console", What::Console), fleet("screen", What::Screen), fleet("facts", What::Facts), fleet("sources", What::Sources), fleet("stow", What::Stow)].into_iter().flatten().collect()
}

/// A verb of the table by the name a person types, with what it does.
pub fn named(name: &str) -> Option<(Verb, What)> {
    table().into_iter().find(|(v, _)| v.name == name)
}
