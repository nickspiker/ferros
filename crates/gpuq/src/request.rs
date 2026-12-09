//! The GPU service's two requests that name a kernel's words in the client's block (payloads/gpu serve.rs): a kernel loaded for a queue, and a run by a call.
//! Both sides read and write them here, so a client and a service cannot differ in a field's place or width.
//!
//! The code's place and its word count travel as u64, the widest a block's offset can be (the owner, 2026-12-09, on fixed sizes: "proof or a fix").
//! Until then the count was a u16 the client cut its `usize` to, so a kernel of 65536 words or more was loaded or run short with no word said; the compiler has had no length of its own since that day.
//! The old requests were ops 1 (run) and 2 (kernel): those numbers are retired, never read again, so a client from before is refused by this service and this client by a service from before (which knows no op above 8), each at its first request.
//!
//! - `[OP_KERNEL][preload u16][code at an offset into the block u64][words u64]`, `KERNEL_BYTES`; with a workgroup, then `[2^n invocations u8][shared bytes, log 2 u8][shared storage at an offset into the block u64][its room, log 2 u8]`, `KERNEL_GROUP_BYTES`. No other length is a kernel's request.
//!   Its reply `[0][handle u32][workgroups a core, log 2 u8]`, `KERNEL_REPLY` bytes, or `[1]`: the handle is a u32 since 2026-12-09 (a u8 until then, with 16 kernels a client; a client's kernels are now as many as it loads, docs/GPU.md "The kernels' room").
//! - `[OP_KERNEL_FREE][handle u32]`, `KERNEL_FREE_BYTES`: a loaded kernel let go, its room the service's again, `[0]` or `[1]`.
//! - `[OP_RUN][preload u16][code at u64][words u64][groups x u32][groups y u32][uniforms n u8][n × u64]`, then the labels the service reads itself.

/// A kernel loaded for the client's queue.
pub const OP_KERNEL: u8 = 9;
/// A run: a job run and answered.
pub const OP_RUN: u8 = 10;
/// A loaded kernel let go (2026-12-09).
pub const OP_KERNEL_FREE: u8 = 11;
/// The requests these two replaced, which carried the word count as a u16: refused, and said.
pub const OP_RUN_RETIRED: u8 = 1;
pub const OP_KERNEL_RETIRED: u8 = 2;

pub const KERNEL_BYTES: usize = 19;
pub const KERNEL_GROUP_BYTES: usize = 30;
/// A kernel's reply when it was taken, and a kernel freed's request.
pub const KERNEL_REPLY: usize = 6;
pub const KERNEL_FREE_BYTES: usize = 5;
/// A run's bytes before its uniforms.
pub const RUN_HEAD: usize = 28;

/// A kernel's words where the client wrote them: `words` u64 from byte `at` of its block, and its preload word.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Code {
    pub preload: u16,
    pub at: u64,
    pub words: u64,
}

impl Code {
    /// Whether the words lie whole in a block of `block` bytes, 8-aligned, and are at least one.
    /// WHY the subtraction and the division, not `at + 8 * words <= block`: both fields are another process's, any u64, and that sum wraps for a large one (words = 2^61 makes it `at`), which would pass a kernel that lies far outside the block.
    pub fn within(&self, block: u64) -> bool {
        self.words > 0 && self.at % 8 == 0 && self.at <= block && self.words <= (block - self.at) / 8
    }
}

/// A kernel's workgroup (valhall::ssa `workgroup`): 2^`wg_log2` invocations along x, 2^`shared_log2` bytes of storage each (0 none), kept at byte `shared_at` of the block in the 2^`room_log2` bytes set aside there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Group {
    pub wg_log2: u8,
    pub shared_log2: u8,
    pub shared_at: u64,
    pub room_log2: u8,
}

impl Group {
    /// Whether the room set aside lies whole in a block of `block` bytes: `shared_at` and `room_log2` are the client's.
    /// WHY this form: `shared_at + (1 << room_log2)` wraps for a `shared_at` near 2^64, and a shift by 64 or more is no shift at all.
    pub fn room_within(&self, block: u64) -> bool {
        self.room_log2 < 64 && self.shared_at <= block && 1u64 << self.room_log2 <= block - self.shared_at
    }
}

fn u64_at(m: &[u8], i: usize) -> u64 {
    u64::from_le_bytes([m[i], m[i + 1], m[i + 2], m[i + 3], m[i + 4], m[i + 5], m[i + 6], m[i + 7]])
}

fn code_into(op: u8, c: &Code, out: &mut [u8]) {
    out[0] = op;
    out[1..3].copy_from_slice(&c.preload.to_le_bytes());
    out[3..11].copy_from_slice(&c.at.to_le_bytes());
    out[11..19].copy_from_slice(&c.words.to_le_bytes());
}

fn code_from(m: &[u8]) -> Code {
    Code { preload: u16::from_le_bytes([m[1], m[2]]), at: u64_at(m, 3), words: u64_at(m, 11) }
}

/// A kernel's request into `out`: its length.
pub fn kernel(c: &Code, group: Option<&Group>, out: &mut [u8; KERNEL_GROUP_BYTES]) -> usize {
    code_into(OP_KERNEL, c, out);
    match group {
        None => KERNEL_BYTES,
        Some(g) => {
            out[19] = g.wg_log2;
            out[20] = g.shared_log2;
            out[21..29].copy_from_slice(&g.shared_at.to_le_bytes());
            out[29] = g.room_log2;
            KERNEL_GROUP_BYTES
        }
    }
}

/// A kernel's request read: None for any other op or any length but the two.
/// WHY the lengths: the request is another process's bytes; the fields are read only from a request that holds them all.
pub fn kernel_read(m: &[u8]) -> Option<(Code, Option<Group>)> {
    if m.first() != Some(&OP_KERNEL) || (m.len() != KERNEL_BYTES && m.len() != KERNEL_GROUP_BYTES) {
        return None;
    }
    let group = (m.len() == KERNEL_GROUP_BYTES).then(|| Group { wg_log2: m[19], shared_log2: m[20], shared_at: u64_at(m, 21), room_log2: m[29] });
    Some((code_from(m), group))
}

/// A kernel's reply when it was taken: its handle and the workgroups a core may hold, log 2.
pub fn kernel_reply(handle: u32, per_core_log2: u8) -> [u8; KERNEL_REPLY] {
    let h = handle.to_le_bytes();
    [0, h[0], h[1], h[2], h[3], per_core_log2]
}

/// A kernel's reply read by its client: the handle and the workgroups a core, None for a refusal or any other length (a service from before answers three bytes, its handle a u8: not this reply).
/// WHY the length: `m` is what the call brought back, cut to what came.
pub fn kernel_reply_read(m: &[u8]) -> Option<(u32, u8)> {
    (m.len() == KERNEL_REPLY && m[0] == 0).then(|| (u32::from_le_bytes([m[1], m[2], m[3], m[4]]), m[5]))
}

/// A kernel freed's request.
pub fn kernel_free(handle: u32) -> [u8; KERNEL_FREE_BYTES] {
    let h = handle.to_le_bytes();
    [OP_KERNEL_FREE, h[0], h[1], h[2], h[3]]
}

/// A kernel freed's request read: the handle, None for any other op or length.
/// WHY the length: as `kernel_read`.
pub fn kernel_free_read(m: &[u8]) -> Option<u32> {
    (m.first() == Some(&OP_KERNEL_FREE) && m.len() == KERNEL_FREE_BYTES).then(|| u32::from_le_bytes([m[1], m[2], m[3], m[4]]))
}

/// A run's head into `out` (at least `RUN_HEAD` bytes, the caller's own buffer): the uniforms go from `RUN_HEAD`, 8 bytes each.
pub fn run_head(c: &Code, groups: (u32, u32), uniforms: u8, out: &mut [u8]) -> usize {
    code_into(OP_RUN, c, out);
    out[19..23].copy_from_slice(&groups.0.to_le_bytes());
    out[23..27].copy_from_slice(&groups.1.to_le_bytes());
    out[27] = uniforms;
    RUN_HEAD
}

/// A run's request read: its code, its grid and its uniform count, with the uniforms whole in `m` from `RUN_HEAD`; None for any other op or a request shorter than what it says it carries.
/// WHY the lengths: as `kernel_read`.
pub fn run_read(m: &[u8]) -> Option<(Code, (u32, u32), usize)> {
    if m.first() != Some(&OP_RUN) || m.len() < RUN_HEAD {
        return None;
    }
    let u32_at = |i: usize| u32::from_le_bytes([m[i], m[i + 1], m[i + 2], m[i + 3]]);
    let n = m[27] as usize;
    if m.len() < RUN_HEAD + 8 * n {
        return None;
    }
    Some((code_from(m), (u32_at(19), u32_at(23)), n))
}

/// Uniform `j` of a run's request that `run_read` took (`j` under its count).
pub fn run_uniform(m: &[u8], j: usize) -> u64 {
    u64_at(m, RUN_HEAD + 8 * j)
}
