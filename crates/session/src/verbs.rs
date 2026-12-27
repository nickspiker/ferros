//! THE LIST a ferros device offers (fgtw BRIDGE.md law 4: every verb is a line of the fleet's list or of one list an app registers under its own domain).
//! The fleet's lines are taken from `fgtw::bridge::VERBS` by name: offers, log, restart, and since fgtw 68644df console, screen and facts, which ferros answered first under its own domain.
//! ferros's own lines are under the domain `ferros`: `sources` alone, which measures entropy sources and so is not the line of that name in fgtw's list ("the sources the device's system was built from").
//! A verb's identity is the hash of its line, so none of these can come to mean something else.

use alloc::vec::Vec;
use fgtw::bridge::{Answers, Takes, Verb};

/// ferros's own list's domain.
pub const DOMAIN: &str = "ferros";

const fn ferros(name: &'static str, takes: Takes, answers: Answers) -> Verb {
    Verb { domain: DOMAIN, name, takes, answers, default_on: true }
}

/// What each entropy source the device reads is worth, as measured: a `device_sources` document (ferros_sources; docs/KOHI.md "The measurement verb"). Measurement only: nothing it reports feeds a key.
pub const SOURCES: Verb = ferros("sources", Takes::Nothing, Answers::Blob);

/// ferros's own lines.
pub const VERBS: [Verb; 1] = [SOURCES];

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
}

/// THE TABLE: every verb a ferros device offers a verified session, each with what it does.
/// One place: the far device answers from it, and `offers` says it.
pub fn table() -> Vec<(Verb, What)> {
    let fleet = |name: &str, what: What| fgtw::bridge::verb(name).map(|v| (*v, what));
    let mut t: Vec<(Verb, What)> = [fleet("offers", What::Offers), fleet("log", What::Log), fleet("restart", What::Restart), fleet("console", What::Console), fleet("screen", What::Screen), fleet("facts", What::Facts)].into_iter().flatten().collect();
    t.push((SOURCES, What::Sources));
    t
}

/// A verb of the table by the name a person types, with what it does.
pub fn named(name: &str) -> Option<(Verb, What)> {
    table().into_iter().find(|(v, _)| v.name == name)
}
