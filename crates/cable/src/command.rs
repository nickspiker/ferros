//! Cap-addressed command protocol.
//!
//! Every PT payload that represents a command follows this format:
//!
//!   `[cap: 32][op: 1][params...]`
//!
//! `cap` is a BLAKE3 credential — the same hash used by the vault capability system. It addresses the target object AND proves access.
//!
//! In dev mode, well-known "dev caps" are BLAKE3 hashes of fixed strings. The kernel recognizes them without validation. In prod mode, the host authenticates and receives delegated caps — same wire format.
//!
//! Responses use the same cap field (echo back the credential) so the caller can match responses to requests.

/// Minimum command size: 32-byte cap + 1-byte op.
pub const CMD_MIN_SIZE: usize = 33;

/// Operation codes — mirror CapabilityLevel semantics.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Op {
    /// Read the addressed object.
    Read = 0x01,
    /// Write to the addressed object.
    Write = 0x02,
    /// Execute/invoke the addressed object.
    Exec = 0x03,
}

impl Op {
    pub fn from_u8(v: u8) -> Option<Self> {
        match v {
            0x01 => Some(Self::Read),
            0x02 => Some(Self::Write),
            0x03 => Some(Self::Exec),
            _ => None,
        }
    }
}

/// A decoded command.
#[derive(Clone, Debug)]
pub struct Command<'a> {
    /// The 32-byte capability credential (BLAKE3 hash).
    pub cap: [u8; 32],
    /// The operation to perform.
    pub op: Op,
    /// Any remaining bytes after cap+op (operation-specific params).
    pub params: &'a [u8],
}

/// Parse a command from a PT payload.
pub fn parse(buf: &[u8]) -> Option<Command<'_>> {
    if buf.len() < CMD_MIN_SIZE {
        return None;
    }
    let mut cap = [0u8; 32];
    cap.copy_from_slice(&buf[..32]);
    let op = Op::from_u8(buf[32])?;
    let params = &buf[CMD_MIN_SIZE..];
    Some(Command { cap, op, params })
}

/// Encode a command into a buffer. Returns bytes written.
pub fn encode(buf: &mut [u8], cap: &[u8; 32], op: Op, params: &[u8]) -> usize {
    let total = CMD_MIN_SIZE + params.len();
    if buf.len() < total {
        return 0;
    }
    buf[..32].copy_from_slice(cap);
    buf[32] = op as u8;
    buf[CMD_MIN_SIZE..total].copy_from_slice(params);
    total
}

// ---------------------------------------------------------------------------
// Dev caps — well-known BLAKE3 hashes for development mode
// ---------------------------------------------------------------------------

/// Compute a dev cap hash at runtime. In dev mode these are not validated, but both sides must agree on the same hash for matching.
///
/// Uses BLAKE3 of the string directly.
pub fn dev_cap(name: &[u8]) -> [u8; 32] {
    *blake3::hash(name).as_bytes()
}

/// Well-known dev cap names.
pub mod caps {
    /// Boot diagnostics — read boot log, probe hardware.
    pub const DIAG: &[u8] = b"ferros.dev.diag";
    /// Memory — read/write MMIO regions.
    pub const MEM: &[u8] = b"ferros.dev.mem";
    /// Blocks: a logical unit's 4 KiB blocks read as they are, in binary (development builds).
    pub const BLOCKS: &[u8] = b"ferros.dev.blocks";
    /// Vault — get/put objects.
    pub const STORE: &[u8] = b"ferros.dev.store";
    /// USB — device info, endpoint status.
    pub const USB: &[u8] = b"ferros.dev.usb";
    /// Reboot — exec triggers reboot, params select mode.
    pub const REBOOT: &[u8] = b"ferros.dev.reboot";
    /// Reload — write sends new kernel binary, exec jumps to it.
    pub const RELOAD: &[u8] = b"ferros.dev.reload";
    /// Run — write stages an arbitrary payload blob, exec CALLS it (and returns, unlike RELOAD's one-way jump). Payload ABI: `extern "C" fn(in_ptr: *const u8, in_len: usize, out_ptr: *mut u8, out_cap: usize) -> u64`, entry at blob offset 0, PC-relative code only. Exec params become the payload's input; the response is [ret: 8 LE][out bytes].
    pub const RUN: &[u8] = b"ferros.dev.run";
    /// Spawn — exec runs the payload staged through RUN as a process: EL0, in its own arc, holding only a console capability (ferros_kernel process.rs). Exec params become the process's input; the response is [exit: 8 LE][what it sent its console].
    pub const SPAWN: &[u8] = b"ferros.dev.spawn";
    /// Seal (install) a masked capsule: exec runs the capsule staged through RUN through the gate and the sandbox checker once, and its seal (a keyed hash under the OS-only key) joins the vault's `sealed` list; spawn then requires that seal and does not re-check (SANDBOX.md). Response [0][seal: 32] or ERR:….
    pub const SEAL: &[u8] = b"ferros.dev.seal";
    /// Beam — read ring entries by generation offset. Params: [ring_id:1][mode:1][offset:4 BE][count:4 BE] ring_id: 0=kernel, 1=vault_root, 2=ledger, 3=state mode: 0=latest (~N offset), 1=absolute generation, 2=all
    pub const BEAM: &[u8] = b"ferros.dev.beam";
    /// Display — write renders the params (text, '\n'-separated) on the panel through the adopted DECON pipeline; the response is a register report.
    pub const DISPLAY: &[u8] = b"ferros.dev.display";
    /// A kernel update as a vault write (docs/ONE-VAULT.md decision 9, "A kernel update is a vault write, as built"; ferros_onevault `install`). The flat image is staged first by `RELOAD`'s Write, which holds it to its hash. Every answer [status][words]: 0 done, 2 refused, 3 a request not as below.
    /// - Exec [signature 64][signer 32]: the staged image installed into the one vault as its active kernel, unproven, where the signature is the signer's over the labelled message for the image's BLAKE3 and the signer is the signer of a proven kernel the vault places. Refused whole, nothing written, otherwise.
    /// - Read: the kernels the vault places and where the running kernel stands among them. On a development build the first answer is also the host's proof the running kernel waits for before it is marked proven.
    pub const KERNEL: &[u8] = b"ferros.dev.kernel";
    /// Offer a kist to stow (docs/KISTS.md "Stowing", docs/USB.md "Offering a kist"; owner, 2026-11-11: "Just seems to me that we should just make a proper checked path and start using it"). Not a development door: a production build answers it too, and only while a person is present (attested, so the vault's identity half is open). Its hash is `dev_cap`'s (blake3 of the name; the name says it is no `ferros.dev.*`). The device's stower checks it exactly as a kist from the directory, then the person says Stow or Cancel on the glass; nothing is in their list before Stow. Ops (ferros_kist::offer for the states and reasons):
    /// - Write [capsule 32][offset u64 LE][more u8][bytes]: a part of the capsule (at most `ferros_kist::offer::PART`), in order from offset 0, kept in the device's `capsules.` under its blake3 → [0] kept, or [a nonzero status][words].
    /// - Exec [capsule 32][length u64 LE]: offer it, every part in → [0] offered, or [a nonzero status][words] (nobody present, another offer waiting on the person, not carried in whole, no stower).
    /// - Exec [capsule 32][length u64 LE][a `host_offer` document]: the same, signed by a computer the person admitted (`HOST`, ferros_kist::host): the document names this capsule, this length and the challenge read from `HOST`. → [0] offered, to be stowed with no tap or refused, never put to the person; [5][words] when the signed document is refused (no computer admitted, a key not admitted, the signature, the challenge, another capsule or length), and then nothing is offered.
    /// - Read [capsule 32][the state last seen u8]: its state, held until it is not the one last seen or for `ferros_kist::offer::HOLD_SECONDS` → [state][why][flags].
    pub const OFFER: &[u8] = b"ferros.kist.offer";
    /// The end of a command the device answered `held::STILL` (docs/USB.md "Long commands"): Read, no parameters → that command's own answer once its work ends, or `STILL` again at the end of a lease, or `NOTHING` when no command is held. Answered by a production build too: it tells only the end of the host's own last command.
    pub const HELD: &[u8] = b"ferros.pt.held";
    /// The install door (docs/FLASHER.md "The install door", ferros_kernel install.rs): what an installer needs from a device that is not yet installed (no `ferros` partition, or a vault with no `init`), answered by a production build too and refused once the device is installed. Every answer [status][...]: 0 done, 1 the door is shut, 2 refused (words), 3 a request not as below, 4 the flash refused.
    /// - Read [0] → [0 open, 1 shut][bits: 0 a ferros partition, 1 the vault opened, 2 `init` stored, 3 the development override, 4-5 the board (1 husky, 2 akita)][words], whatever the door's state.
    /// - Read [1][name] → [0][LU u8][first LBA u64 LE][last LBA u64 LE]: a partition by its GPT name, on any LU.
    /// - Read [2][first block u64 LE][blocks u32 LE][name] → [0][bytes]: a partition's blocks from its own block `first`, 1 to 256 a read.
    /// - Read [3] → [0][head blocks u32 LE][tail's first LBA u64 LE][head][tail]: LU 0's GPT, LBA 0 to the first usable and past the last usable to the backup header.
    /// - Write [4][mode u8: 0 check, 1 write][head blocks u32 LE][head][tail] → [0][words] or [2][why]: a carved LU 0 table (the same blocks as Read [3]) checked by the kernel against the flash's; with 1 written, read back, and the new partition's fresh regions zeroed.
    /// - Exec [5][capsule] → [0][seal 32]: a masked capsule installed (the gate and the sandbox checker once, its seal into the vault's `sealed` list).
    /// - Read [6] → [0][per process: state u8 (0 alive, not petting its watchdog; 1 running, petting it; 2 ending; 3 held), flags u8 (bit 0 a kist), name length u8, name]: the processes, typed.
    /// - Read [7] → [0][words]: the processes and their threads in words.
    /// While it is open, `STORE`'s put, get, list and remove are answered too.
    pub const DOOR: &[u8] = b"ferros.install.door";
    /// The fleet session's carrier (docs/FLEET-SESSION.md "The first slice", ferros_kernel session.rs): the cable as one more carrier of the session's documents (fgtw BRIDGE.md, ferros_session), each a complete VSF file, to and from the device's identity service. Not a development door: a production build answers it too. The kernel reads none of the documents; the identity service answers only a current member of the person's fleet that proves the fleet's current key. Every answer [status][...]: 0 done, 1 no identity service runs (nobody has attested on the device), 2 the last document is not taken yet, 3 not an op of this capability, 6 `held::STILL`.
    /// - Write [a document] → [0]: handed to the identity service.
    /// - Read → [0][a document]: the identity service's next document for the cable, held until it has one or for `held::LEASE_SECONDS`, then [6]: read again.
    pub const SESSION: &[u8] = b"ferros.fleet.session";
    /// A computer the person admitted (docs/KISTS.md "A signed offer", ferros_kist::host; owner, 2026-12-09: "get that tap to stow thing gone so you can do it without me. Ideally proper thru photon transport"): its signed offers of a kist are stowed with no tap. Not a development door: a production build answers it too. Every answer [status][...]: 0 done, 1 nobody present on a bound device, 2 refused (words), 3 a request not as below.
    /// - Exec [a `host_admit` document] → [0][0][words]: the document is a complete VSF file carrying the computer's name, signed by the computer's own Ed25519 key; the device checks the signature and asks the person to approve that key on the attest screen, which shows its first bytes. Nothing is admitted before the approve. [0][1][words] when that key is admitted already, and then nothing is asked.
    /// - Read [the computer's key 32] → [0][challenge 32]: A#32 of the device's own random bytes, held in RAM as the one challenge until a signed offer takes it (`OFFER`'s Exec with a `host_offer` document after its length) or another read replaces it; [2][words] when that key is not admitted.
    pub const HOST: &[u8] = b"ferros.host";
}

/// A command whose work outlives one answer (docs/USB.md "Long commands"; 2026-11-13, the 8a: the last part of Photon's 92 MB capsule committed the whole value on a busy vault and ran past the USB driver's 16 s, which gives up on a command the kernel never answers).
/// The device answers it `STILL` at the end of a lease and carries the work on; the host then reads its end with `caps::HELD`, a read the device holds until the work ends (its answer then the command's own) or another lease ends (`STILL` again).
/// No timer on the host and no polling: each wait is a held call answered at a change, and the lease is the USB driver's own deadline.
pub mod held {
    /// The status byte of a command still at work: ask `caps::HELD` for its end.
    pub const STILL: u8 = 6;
    /// The status byte of a held read with no command held.
    pub const NOTHING: u8 = 7;
    /// How long the device keeps a command's answer before it says `STILL`, in seconds: inside the USB driver's 16 s (payloads/usb), which ends a command the kernel never answers.
    pub const LEASE_SECONDS: u64 = 1 << 3;
}

/// Ring identifiers for the beam command.
pub mod ring_id {
    pub const KERNEL: u8 = 0;
    pub const VAULT_ROOT: u8 = 1;
    pub const LEDGER: u8 = 2;
    pub const STATE: u8 = 3;
}

/// Beam mode: how to interpret the offset parameter.
pub mod beam_mode {
    /// Latest minus offset (~N). offset=0 = newest entry.
    pub const LATEST: u8 = 0;
    /// Absolute generation number.
    pub const ABSOLUTE: u8 = 1;
    /// Dump all entries (dev mode only).
    pub const ALL: u8 = 2;
}
