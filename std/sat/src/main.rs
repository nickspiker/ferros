//! The satellite puck (owner, 2026-12-19: GOES's daylight view where a bird sees the place, a message elsewhere): the ground around the person's kept place from straight above, north up, in the puck's circle on the deck (puck.rs, docs/PUCKS.md).
//! Its grant slots, as ferros lays out a kist (ferros_sys `kist`): 1 display, 2 touch, 3 its square, 4 ira, 5 its vault domain (the kept place), 6 entropy, then its wants in the order its capsule declares them: `puck` (7), `gps` (8, asked: its place), `udp` (9: the fetch).
//! Built for ferros alone (tools/sat-build.sh); on another target the binary only says so, and the code it runs is this crate's library, which tools/sat-bake runs on the host.

#[cfg(target_os = "ferros")]
mod kept;
#[cfg(target_os = "ferros")]
mod net;
#[cfg(target_os = "ferros")]
mod puck;

#[cfg(target_os = "ferros")]
fn main() {
    puck::main()
}

#[cfg(not(target_os = "ferros"))]
fn main() {
    eprintln!("sat: the puck runs on ferros (tools/sat-build.sh); tools/sat-bake `view --served` draws its square on the host");
}
