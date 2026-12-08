//! THE LIST a ferros device offers (fgtw BRIDGE.md law 4: every verb is a line of the fleet's list or of one list an app registers under its own domain).
//! ferros's own lines are under the domain `ferros`; the rest are the fleet's, taken from `fgtw::bridge::VERBS` by name.
//! A verb's identity is the hash of its line, so none of these can come to mean something else.

use alloc::vec::Vec;
use fgtw::bridge::{Answers, Takes, Verb};

/// ferros's own list's domain.
pub const DOMAIN: &str = "ferros";

const fn ferros(name: &'static str, takes: Takes, answers: Answers) -> Verb {
    Verb { domain: DOMAIN, name, takes, answers, default_on: true }
}

/// The console as the kernel keeps it: a `device_log` document with no ledger entries (ferros_ledger devlog.rs).
pub const CONSOLE: Verb = ferros("console", Takes::Nothing, Answers::Blob);
/// The screen: one VSF visual, the frame as the display composes it in working values, before the GPU's present stage (adaptation, the panel's table, the dither), so it is the scene and not the panel's light.
pub const SCREEN: Verb = ferros("screen", Takes::Nothing, Answers::Blob);
/// The device's facts: a `device_facts` document ([`crate::facts`]).
pub const FACTS: Verb = ferros("facts", Takes::Nothing, Answers::Blob);
/// What each entropy source the device reads is worth, as measured: a `device_sources` document (ferros_sources; docs/KOHI.md "The measurement verb"). Measurement only: nothing it reports feeds a key.
pub const SOURCES: Verb = ferros("sources", Takes::Nothing, Answers::Blob);

/// ferros's own lines.
pub const VERBS: [Verb; 4] = [CONSOLE, SCREEN, FACTS, SOURCES];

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
    let mut t: Vec<(Verb, What)> = [fleet("offers", What::Offers), fleet("log", What::Log), fleet("restart", What::Restart)].into_iter().flatten().collect();
    t.extend([(CONSOLE, What::Console), (SCREEN, What::Screen), (FACTS, What::Facts), (SOURCES, What::Sources)]);
    t
}

/// A verb of the table by the name a person types, with what it does.
pub fn named(name: &str) -> Option<(Verb, What)> {
    table().into_iter().find(|(v, _)| v.name == name)
}
