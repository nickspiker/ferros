//! The GPU service's kernel and run requests (ferros_gpuq::request): what a client writes the service reads, a count past 16 bits whole, and every request of another shape refused.
use ferros_gpuq::request::*;

const BLOCK: u64 = 1 << 29;

#[test]
fn a_long_kernel_keeps_its_count() {
    // 65536 + 7 words: as a u16 this was 7.
    let c = Code { preload: 0x9000, at: 1 << 20, words: (1 << 16) + 7 };
    let mut out = [0u8; KERNEL_GROUP_BYTES];
    let n = kernel(&c, None, &mut out);
    assert_eq!(n, KERNEL_BYTES);
    assert_eq!(kernel_read(&out[..n]), Some((c, None)));
    let g = Group { wg_log2: 6, shared_log2: 9, shared_at: 3 << 12, room_log2: 20 };
    let n = kernel(&c, Some(&g), &mut out);
    assert_eq!(n, KERNEL_GROUP_BYTES);
    assert_eq!(kernel_read(&out[..n]), Some((c, Some(g))));
    let mut run = [0u8; RUN_HEAD + 16];
    let at = run_head(&c, (5, 9), 2, &mut run);
    run[at..at + 8].copy_from_slice(&0x1122_3344_5566_7788u64.to_le_bytes());
    run[at + 8..at + 16].copy_from_slice(&u64::MAX.to_le_bytes());
    assert_eq!(run_read(&run), Some((c, (5, 9), 2)));
    assert_eq!((run_uniform(&run, 0), run_uniform(&run, 1)), (0x1122_3344_5566_7788, u64::MAX));
    // The widest values come back whole too.
    let wide = Code { preload: u16::MAX, at: u64::MAX, words: u64::MAX };
    let n = kernel(&wide, None, &mut out);
    assert_eq!(kernel_read(&out[..n]), Some((wide, None)));
}

#[test]
fn other_shapes_are_refused() {
    let c = Code { preload: 0x1000, at: 0, words: 40 };
    let mut out = [0u8; KERNEL_GROUP_BYTES];
    kernel(&c, Some(&Group { wg_log2: 4, shared_log2: 0, shared_at: 0, room_log2: 0 }), &mut out);
    // Every length but the two, the old requests' 9 and 16 bytes among them.
    for len in 0..=KERNEL_GROUP_BYTES {
        assert_eq!(kernel_read(&out[..len]).is_some(), len == KERNEL_BYTES || len == KERNEL_GROUP_BYTES, "a kernel's request of {len} bytes");
    }
    // The retired ops and every other, at the new lengths.
    for op in (0..=255u8).filter(|&op| op != OP_KERNEL) {
        out[0] = op;
        assert_eq!(kernel_read(&out[..KERNEL_BYTES]), None);
        assert_eq!(kernel_read(&out), None);
    }
    let mut run = [0u8; RUN_HEAD + 8 * 3];
    run_head(&c, (1, 1), 3, &mut run);
    for len in 0..run.len() {
        assert_eq!(run_read(&run[..len]), None, "a run's request cut to {len} bytes");
    }
    assert!(run_read(&run).is_some());
    for op in (0..=255u8).filter(|&op| op != OP_RUN) {
        run[0] = op;
        assert_eq!(run_read(&run), None);
    }
    // An old client's run (op 1, 18 bytes and its uniforms) and its kernel (op 2, 9 or 16 bytes).
    let mut old = [0u8; 18 + 8];
    old[0] = OP_RUN_RETIRED;
    old[17] = 1;
    assert_eq!(run_read(&old), None);
    old[0] = OP_KERNEL_RETIRED;
    assert_eq!((kernel_read(&old[..9]), kernel_read(&old[..16])), (None, None));
}

#[test]
fn code_inside_its_block_only() {
    let ok = |at: u64, words: u64| Code { preload: 0, at, words }.within(BLOCK);
    assert!(ok(0, 1) && ok(0, BLOCK / 8) && ok(BLOCK - 8, 1) && ok(8, BLOCK / 8 - 1));
    assert!(!ok(0, 0), "no words");
    assert!(!ok(4, 1), "not 8-aligned");
    assert!(!ok(0, BLOCK / 8 + 1) && !ok(BLOCK, 1) && !ok(BLOCK + 8, 1) && !ok(8, BLOCK / 8));
    // Counts whose byte length wraps a u64: 8 * 2^61 is 0, and 8 * (2^61 + 1) is 8.
    assert!(!ok(0, 1 << 61) && !ok(0, (1 << 61) + 1) && !ok(8, u64::MAX) && !ok(u64::MAX - 7, 1));
    let room = |shared_at: u64, room_log2: u8| Group { wg_log2: 4, shared_log2: 7, shared_at, room_log2 }.room_within(BLOCK);
    assert!(room(0, 29) && room(BLOCK - 4096, 12) && room(0, 0));
    assert!(!room(0, 30) && !room(4096, 29) && !room(BLOCK, 12) && !room(u64::MAX - 4095, 12) && !room(0, 64) && !room(0, 255));
}

#[test]
fn a_handle_travels_as_a_u32() {
    // Past a u8, past 16 bits, the widest: each comes back whole, in the reply and in a free's request.
    for h in [0u32, 15, 16, 255, 256, 65_536, u32::MAX] {
        let r = kernel_reply(h, 3);
        assert_eq!(r.len(), KERNEL_REPLY);
        assert_eq!(kernel_reply_read(&r), Some((h, 3)));
        assert_eq!(kernel_free_read(&kernel_free(h)), Some(h));
    }
    // A refusal, the old three-byte reply (a u8 handle), and every other length: no handle.
    assert_eq!(kernel_reply_read(&[1]), None);
    assert_eq!(kernel_reply_read(&[0, 7, 0]), None);
    let r = kernel_reply(7, 0);
    for len in 0..KERNEL_REPLY {
        assert_eq!(kernel_reply_read(&r[..len]), None, "a reply of {len} bytes");
    }
    let mut refused = r;
    refused[0] = 1;
    assert_eq!(kernel_reply_read(&refused), None);
}

#[test]
fn a_hostile_free_is_refused() {
    let f = kernel_free(9);
    for len in 0..KERNEL_FREE_BYTES {
        assert_eq!(kernel_free_read(&f[..len]), None, "a free of {len} bytes");
    }
    let mut long = [0u8; KERNEL_FREE_BYTES + 1];
    long[..KERNEL_FREE_BYTES].copy_from_slice(&f);
    assert_eq!(kernel_free_read(&long), None);
    for op in (0..=255u8).filter(|&op| op != OP_KERNEL_FREE) {
        let mut m = f;
        m[0] = op;
        assert_eq!(kernel_free_read(&m), None, "op {op}");
    }
    // A free's request is no kernel's and no run's, and the other way round.
    assert_eq!(kernel_read(&f), None);
    assert_eq!(run_read(&f), None);
}
