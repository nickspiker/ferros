//! Host-side replay of the exact bridge→kernel wire sequence for a DIAG command.
//! Every packet is padded to 512 bytes before the receiving side sees it, exactly as the USB transport delivers it.
//! This bisects the Pixel 8 DATA→COMPLETE hang: if this passes, the protocol logic is sound and the bug lives in the DWC3 layer.

use ferros_cable::packet::{self, Ack, Complete, Spec};
use ferros_cable::transfer::{InboundTransfer, OutboundTransfer};
use ferros_cable::StreamId;

// Pad a packet to 512 bytes of wire data, as UsbLink::send does.
fn pad512(pkt: &[u8]) -> [u8; 512] {
    let mut wire = [0u8; 512];
    wire[..pkt.len()].copy_from_slice(pkt);
    wire
}

fn build_diag_cmd() -> Vec<u8> {
    let cap = ferros_cable::command::dev_cap(ferros_cable::command::caps::DIAG);
    let mut buf = vec![0u8; 33];
    let n = ferros_cable::command::encode(&mut buf, &cap, ferros_cable::Op::Read, &[]);
    assert_eq!(n, 33);
    buf
}

#[test]
fn diag_send_replay() {
    // ---- Bridge side: build SPEC exactly as pt_send does ----
    let data = build_diag_cmd();
    let sid = StreamId::FIRST;
    let mut spec_buf = [0u8; 512];
    let mut bitmap_buf = vec![0u64; ferros_cable::transfer::outbound_bitmap_words(data.len())];
    let (mut xfer_out, spec_len) = OutboundTransfer::start(sid, &data, &mut bitmap_buf, &mut spec_buf)
        .expect("SPEC build failed");
    eprintln!("SPEC: count={} psize={} total={} spec_len={}", xfer_out.count, xfer_out.psize, xfer_out.total, spec_len);

    // ---- Wire: SPEC padded to 512 ----
    let wire_spec = pad512(&spec_buf[..spec_len]);

    // ---- Kernel side: exactly what kernel_main does on ep2 TransferComplete ----
    let n = 512usize;
    assert!(ferros_cable::is_control_packet(wire_spec[0]), "SPEC first byte not control: {:02x}", wire_spec[0]);
    let spec = Spec::decode(&wire_spec[..n]).expect("kernel Spec::decode failed on padded SPEC");
    let pt_seq_width = ferros_ledger::ewe::seq_width(spec.count);
    eprintln!("kernel: decoded SPEC count={} psize={} total={} seq_width={}", spec.count, spec.psize, spec.total, pt_seq_width);

    let bmw = ferros_cable::transfer::bitmap_words(spec.count);
    let mut pt_data_buf = vec![0u8; spec.total as usize];
    let mut pt_bitmap_buf = vec![0u64; bmw];
    let mut xfer_in = InboundTransfer::new(&spec, &mut pt_data_buf, &mut pt_bitmap_buf)
        .expect("kernel InboundTransfer::new returned None");

    // Kernel sends SPEC ACK; bridge decodes it (padded on the way back too — device sends exact len, but be strict and test both).
    let ack = Ack { sid: spec.sid, seq: u64::MAX };
    let mut ack_buf = [0u8; 64];
    let ack_len = ack.encode(&mut ack_buf);
    assert!(ack_len > 0, "ACK encode returned 0");
    let ack_rx = Ack::decode(&ack_buf[..ack_len]).expect("bridge Ack::decode failed");
    assert_eq!(ack_rx.seq, u64::MAX, "bridge would reject: SPEC ACK seq != MAX");

    // ---- Bridge blasts DATA packets; kernel handles each from padded wire bytes ----
    let mut pkt_buf = [0u8; 512];
    let mut sent = 0u64;
    while !xfer_out.all_sent() {
        let pkt_len = xfer_out.next_data_packet(&data, &mut pkt_buf);
        assert!(pkt_len > 0, "next_data_packet returned 0 before all_sent");
        let wire = pad512(&pkt_buf[..pkt_len]);
        sent += 1;

        // Kernel side, verbatim from kernel_main.
        assert!(ferros_cable::is_data_packet(wire[0]), "DATA first byte not data: {:02x}", wire[0]);
        let (_sid, seq, hash, payload) = packet::decode_data(&wire[..512], pt_seq_width)
            .expect("kernel decode_data failed on padded DATA");
        eprintln!("kernel: DATA seq={} payload_len={} (padded)", seq, payload.len());
        let accepted = xfer_in.handle_data(seq, &hash, payload);
        assert!(accepted, "kernel handle_data rejected chunk seq={} (hash mismatch on padded payload?)", seq);
    }
    eprintln!("blasted {} DATA packets", sent);

    // ---- Kernel: all_received → finish → COMPLETE ----
    assert!(xfer_in.all_received(), "kernel all_received() false after all chunks (chunks_received={} expected={})", xfer_in.chunks_received, xfer_in.expected_count);
    let mut complete_buf = [0u8; 512];
    let clen = xfer_in.finish(&mut complete_buf);
    assert!(clen > 0, "kernel finish() returned 0 — no COMPLETE encoded");

    // ---- Bridge: decode COMPLETE (device sends exact clen bytes) ----
    let complete = Complete::decode(&complete_buf[..clen]).expect("bridge Complete::decode failed");
    assert!(complete.success, "COMPLETE says root hash mismatch");

    // ---- Kernel dispatch: payload must parse as the DIAG command ----
    let payload = xfer_in.payload();
    assert_eq!(payload, &data[..], "reassembled payload differs from sent command");
    let cmd = ferros_cable::command::parse(payload).expect("kernel command::parse failed");
    assert_eq!(cmd.cap, ferros_cable::command::dev_cap(ferros_cable::command::caps::DIAG));
    assert_eq!(cmd.op, ferros_cable::Op::Read);
}

#[test]
fn response_recv_replay() {
    // Device→host direction: kernel pre-encodes SPEC + DATA packets each padded to exactly 512 (so the idle pump's 512-byte chunks align with packet boundaries), bridge pt_recv decodes with no ACKs. Mirrors the pixel8 kernel_main DIAG response path and bridge pt_recv verbatim.
    let resp: Vec<u8> = b"ferros on Pixel 8 Pro (Tensor G3)\nUSB: eUSB2 PHY up, enumerated\nSNPSID=12345678\nEND\n".to_vec();

    // ---- Kernel side: build the padded packet queue ----
    let mut queue: Vec<u8> = Vec::new();
    let mut ob_bitmap = vec![0u64; ferros_cable::transfer::outbound_bitmap_words(resp.len())];
    let mut spec_buf = [0u8; 512];
    let (mut ob, spec_len) = OutboundTransfer::start(StreamId::FIRST, &resp, &mut ob_bitmap, &mut spec_buf)
        .expect("outbound SPEC build failed");
    queue.extend_from_slice(&spec_buf[..spec_len]);
    queue.resize(512, 0);
    let mut pkt = [0u8; 512];
    while !ob.all_sent() {
        let plen = ob.next_data_packet(&resp, &mut pkt);
        assert!(plen > 0, "next_data_packet returned 0 before all_sent");
        let start = queue.len();
        queue.extend_from_slice(&pkt[..plen]);
        queue.resize(start + 512, 0);
    }
    assert_eq!(queue.len() % 512, 0, "queue not packet-aligned");

    // ---- Bridge side: pt_recv logic over 512-byte reads ----
    let mut reads = queue.chunks(512);
    let first = reads.next().expect("no SPEC packet");
    let spec = Spec::decode(first).expect("bridge Spec::decode failed on padded SPEC");
    let mut data_buf = vec![0u8; spec.total as usize];
    let mut bitmap_buf = vec![0u64; ferros_cable::transfer::bitmap_words(spec.count)];
    let mut xfer = InboundTransfer::new(&spec, &mut data_buf, &mut bitmap_buf)
        .expect("bridge InboundTransfer::new failed");
    for wire in reads {
        assert!(ferros_cable::is_data_packet(wire[0]), "expected DATA, got {:02x}", wire[0]);
        let (_sid, seq, hash, payload) = packet::decode_data(wire, xfer.seq_width)
            .expect("bridge decode_data failed");
        assert!(xfer.handle_data(seq, &hash, payload), "bridge rejected chunk seq={}", seq);
    }
    assert!(xfer.all_received(), "bridge missing chunks after queue drained");
    let mut fbuf = [0u8; 128];
    xfer.finish(&mut fbuf);
    assert_eq!(xfer.state, ferros_cable::TransferState::Done, "root hash mismatch");
    assert_eq!(xfer.payload(), &resp[..], "response payload corrupted in transit");
}

#[test]
fn kernel_sized_send_replay() {
    // Regression: a 45KB payload (real kernel size) needs 95 chunks — more than 64, so the receive bitmap needs 2 words. Sizing it with outbound_bitmap_words(count-as-bytes) gives 1 word and InboundTransfer::new returns None, silently dropping the SPEC (the exact hot-reload hang of 2026-08-15). bitmap_words(count) is the correct sizing.
    let data: Vec<u8> = (0..45064u32 / 4).flat_map(|i| i.to_le_bytes()).collect();
    let sid = StreamId::FIRST;
    let mut spec_buf = [0u8; 512];
    let mut bitmap_buf = vec![0u64; ferros_cable::transfer::outbound_bitmap_words(data.len())];
    let (mut xfer_out, spec_len) = OutboundTransfer::start(sid, &data, &mut bitmap_buf, &mut spec_buf)
        .expect("SPEC build failed");
    assert!(xfer_out.count > 64, "test must exercise a multi-word bitmap (count={})", xfer_out.count);

    let wire_spec = pad512(&spec_buf[..spec_len]);
    let spec = Spec::decode(&wire_spec[..512]).expect("Spec::decode failed on padded SPEC");
    let pt_seq_width = ferros_ledger::ewe::seq_width(spec.count);

    let bmw = ferros_cable::transfer::bitmap_words(spec.count);
    let mut pt_data_buf = vec![0u8; spec.total as usize];
    let mut pt_bitmap_buf = vec![0u64; bmw];
    let mut xfer_in = InboundTransfer::new(&spec, &mut pt_data_buf, &mut pt_bitmap_buf)
        .expect("InboundTransfer::new returned None — bitmap sized too small for count > 64");

    let mut pkt_buf = [0u8; 512];
    while !xfer_out.all_sent() {
        let pkt_len = xfer_out.next_data_packet(&data, &mut pkt_buf);
        assert!(pkt_len > 0);
        let wire = pad512(&pkt_buf[..pkt_len]);
        let (_sid, seq, hash, payload) = packet::decode_data(&wire[..512], pt_seq_width)
            .expect("decode_data failed on padded DATA");
        assert!(xfer_in.handle_data(seq, &hash, payload), "handle_data rejected seq={}", seq);
    }

    assert!(xfer_in.all_received());
    let mut complete_buf = [0u8; 512];
    let clen = xfer_in.finish(&mut complete_buf);
    assert!(clen > 0, "finish() returned 0");
    assert!(Complete::decode(&complete_buf[..clen]).expect("Complete::decode failed").success);
    assert_eq!(xfer_in.payload(), &data[..], "45KB payload corrupted in transit");
}

#[test]
fn multi_chunk_send_replay() {
    // Same replay with a payload big enough to need multiple chunks — covers the RELOAD path shape.
    let data: Vec<u8> = (0..4096u32).flat_map(|i| i.to_le_bytes()).collect();
    let sid = StreamId::FIRST;
    let mut spec_buf = [0u8; 512];
    let mut bitmap_buf = vec![0u64; ferros_cable::transfer::outbound_bitmap_words(data.len())];
    let (mut xfer_out, spec_len) = OutboundTransfer::start(sid, &data, &mut bitmap_buf, &mut spec_buf)
        .expect("SPEC build failed");
    eprintln!("SPEC: count={} psize={} total={}", xfer_out.count, xfer_out.psize, xfer_out.total);

    let wire_spec = pad512(&spec_buf[..spec_len]);
    let spec = Spec::decode(&wire_spec[..512]).expect("Spec::decode failed on padded SPEC");
    let pt_seq_width = ferros_ledger::ewe::seq_width(spec.count);

    let bmw = ferros_cable::transfer::bitmap_words(spec.count);
    let mut pt_data_buf = vec![0u8; spec.total as usize];
    let mut pt_bitmap_buf = vec![0u64; bmw];
    let mut xfer_in = InboundTransfer::new(&spec, &mut pt_data_buf, &mut pt_bitmap_buf)
        .expect("InboundTransfer::new returned None");

    let mut pkt_buf = [0u8; 512];
    while !xfer_out.all_sent() {
        let pkt_len = xfer_out.next_data_packet(&data, &mut pkt_buf);
        assert!(pkt_len > 0);
        let wire = pad512(&pkt_buf[..pkt_len]);
        let (_sid, seq, hash, payload) = packet::decode_data(&wire[..512], pt_seq_width)
            .expect("decode_data failed on padded DATA");
        assert!(xfer_in.handle_data(seq, &hash, payload), "handle_data rejected seq={}", seq);
    }

    assert!(xfer_in.all_received());
    let mut complete_buf = [0u8; 512];
    let clen = xfer_in.finish(&mut complete_buf);
    assert!(clen > 0, "finish() returned 0");
    let complete = Complete::decode(&complete_buf[..clen]).expect("Complete::decode failed");
    assert!(complete.success);
    assert_eq!(xfer_in.payload(), &data[..]);
}
