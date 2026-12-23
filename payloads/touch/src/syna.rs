//! komodo's touch controller (docs/BOARDS.md): a Synaptics S3908 speaking TouchComm on husky's SPI port (spi_20, mode 0) with husky's interrupt line (gpn0-0, low while a message waits), so only the protocol is its own. Read from Google's driver (syna_tcm2.c, syna_tcm2_platform_spi.c and tcm/synaptics_touchcom_core_v1.c, func_base.c, func_touch.c; /mnt/Harbor/ferros-ref/touch-syna/syna_gtd).
//! Nothing in this file has run on the device yet: every line marked NOT MEASURED is the driver's or the device tree's word, not a reading.
//!
//! TouchComm version 1, the only one written here. The host writes a command as `code`, its payload's length (16 bits, little-endian), the payload, and a CRC-16 when the firmware uses them. The controller pulls its line low when it has a message, and the host reads it: G#A5, a code, the payload's length, then in further reads (each led by G#A5 and G#03, "continued") the payload, a G#5A end mark and the CRC bytes when used. A code under G#10 answers a command (G#01 done), G#10 and up is a report the controller sends on its own: G#10 its identity after every start, G#11 the contacts.
//!
//! A touch report is a packed bit string whose layout the firmware describes itself (command G#25): a list of entity codes, each with its width in bits, and a loop over the contacts on the glass. Google's driver reads that description and walks every report by it, sending no layout of its own (`USE_CUSTOM_TOUCH_REPORT_CONFIG` is off), and so does this one. A contact missing from a report has left.

use crate::{Contact, Port, Table};
use ferros_sys::{cap, console, delay_us, freq, now};

/// The first byte of everything the controller sends (`TCM_V1_MESSAGE_MARKER`).
const MARKER: u8 = 0xA5;
/// Commands (`enum tcm_command`).
const CMD_IDENTIFY: u8 = 0x02;
const CMD_RUN_APPLICATION: u8 = 0x14;
const CMD_GET_APP_INFO: u8 = 0x20;
const CMD_GET_REPORT_CONFIG: u8 = 0x25;
/// Status and report codes (`enum tcm_status_code`, `enum tcm_report_type`, syna_tcm2.h `enum custom_report_type`).
const STATUS_IDLE: u8 = 0x00;
const STATUS_OK: u8 = 0x01;
const STATUS_CONTINUED: u8 = 0x03;
const REPORT_IDENTIFY: u8 = 0x10;
const REPORT_TOUCH: u8 = 0x11;
/// Google's firmware's own: a touch report and the heat map in one message, sent only once the host asks for it (dynamic configuration G#FC), which this driver never does.
const REPORT_TOUCH_AND_HEATMAP: u8 = 0xC5;
/// The identity's mode byte when the application firmware runs (`MODE_APPLICATION_FIRMWARE`).
const MODE_APPLICATION: u8 = 0x01;

/// Touch report entities this driver reads (`enum touch_report_code`, syna_tcm2.h `enum custom_shape_data`); every other one is skipped by its width.
const E_END: u8 = 0x00;
const E_FOREACH_ACTIVE: u8 = 0x01;
const E_FOREACH_OBJECT: u8 = 0x02;
const E_FOREACH_END: u8 = 0x03;
const E_PAD: u8 = 0x04;
const E_INDEX: u8 = 0x06;
const E_CLASS: u8 = 0x07;
const E_X: u8 = 0x08;
const E_Y: u8 = 0x09;
const E_Z: u8 = 0x0A;
const E_X_WIDTH: u8 = 0x0B;
const E_Y_WIDTH: u8 = 0x0C;
const E_ACTIVE_COUNT: u8 = 0x18;
const E_MAJOR: u8 = 0xD2;
const E_MINOR: u8 = 0xD3;

/// A contact's classification (`enum object_classification`): Google's driver reports these three and ignores the rest (stylus, eraser, small object, edge, hover).
const FINGER: u32 = 1;
const GLOVED: u32 = 2;
const PALM: u32 = 6;

/// One read's bytes: the port's FIFO depth, so a continued read carries 62 bytes of payload after its two-byte lead. Google's reads up to 2048 at once by DMA (`RD_CHUNK_SIZE`); the protocol lets the host choose (`max_rd_size`).
const CHUNK: usize = 1 << 6;
/// The payload kept of one message. A touch report, the identity (24 or 32 bytes) and the application information (48) are far under it; a longer message (a heat map) is read to its end and only its head kept.
const BUF: usize = 1 << 9;
/// The longest report description kept. NOT MEASURED: the S3908's own length; `bring_up` says it and refuses a longer one.
const CFG: usize = 1 << 8;
/// Contacts the controller tracks at most (`MAX_NUM_OBJECTS`), under the endpoint's 16 slots as akita's 10 are.
const OBJECTS: usize = 10;
/// The turnaround before a continued read (`TAT_DELAY_US_MIN` 50 to `TAT_DELAY_US_MAX` 100).
const TURNAROUND_US: u64 = 1 << 6;
/// The wait before a read is tried again when its first byte is not the marker (`RD_RETRY_US_MIN` 5000 to `RD_RETRY_US_MAX` 10000), and how many times during bring-up (the driver tries 10 times).
const RETRY_US: u64 = 1 << 13;
const RETRIES: u32 = 1 << 3;
/// After reset rises, before the first word to the controller (the tree's `synaptics,reset-delay-ms = <50>`).
const RESET_DELAY_US: u64 = 50_000;
/// Messages read in one pass of the server's loop while the line stays low.
const PER_PASS: usize = 1 << 2;
/// komodo's panel, the space the endpoint serves (the tree's `goog,display-resolution = <1344 2992>`).
const PANEL_W: u64 = 1344;
const PANEL_H: u64 = 2992;
/// The tree's `synaptics,pixels-per-mm = <19>`: the firmware gives a contact's size in millimetres and Google's driver multiplies by this.
const PIXELS_PER_MM: u64 = 19;

/// One contact as a report gave it.
#[derive(Clone, Copy, Default)]
struct Object {
    class: u32,
    x: u32,
    y: u32,
    z: u32,
    x_width: u32,
    y_width: u32,
    major: u32,
    minor: u32,
}

/// What the event path did, each count since this process started.
#[derive(Default)]
struct Stats {
    /// Messages asked for (the line was low).
    fired: u32,
    /// Good touch reports.
    good: u32,
    /// Contacts that entered and left.
    contacts: u32,
    /// Reads whose SPI transfer failed.
    read_fail: u32,
    /// Reads whose first byte was not the marker: nothing answering, or a bus that is not ours.
    bad_marker: u32,
    /// Continued reads whose second byte was not "continued".
    bad_continue: u32,
    /// Messages with the idle code: the line was low with nothing to say.
    idle: u32,
    /// Identity reports outside bring-up: the controller started again on its own.
    restarts: u32,
    /// Touch reports that did not fit the buffer, or whose description could not be walked.
    bad_report: u32,
    /// Messages of any other code, and the last such code.
    other: u32,
    other_code: u8,
}

impl Stats {
    /// Everything that was not a good touch report.
    fn wrong(&self) -> u32 {
        self.read_fail + self.bad_marker + self.bad_continue + self.idle + self.restarts + self.bad_report + self.other
    }
}

/// The controller, once it answered.
pub struct Syna {
    /// The firmware ends its messages with a CRC-16, and wants one on commands (`has_crc`).
    crc: bool,
    /// And one more byte after it (`has_extra_rc`).
    rc: bool,
    /// The last message's payload, as much as fits.
    buf: [u8; BUF],
    /// The firmware's description of a touch report, and what `syna_tcm_preserve_touch_report_config` works out of it once: the bits before the loop, the bits after it, and where the loop ends.
    cfg: [u8; CFG],
    cfg_len: usize,
    heading: usize,
    tailing: usize,
    loop_end: usize,
    /// The description carries Google's own contact size entities (major and minor, in millimetres) rather than the two widths.
    shaped: bool,
    /// The firmware's largest coordinates and contact count (application information).
    max_x: u32,
    max_y: u32,
    objects: usize,
    /// The contacts on the glass at the last report, a bit per object.
    down: u16,
    stats: Stats,
}

fn le16(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([b[at], b[at + 1]])
}

/// `syna_tcm_crc16`: CRC-16 with polynomial G#1021, the high bit first, over a command's code, length and payload from G#FFFF.
fn crc16(bytes: &[u8]) -> u16 {
    let mut r = 0xFFFFu16;
    for &b in bytes {
        r ^= (b as u16) << 8;
        for _ in 0..8 {
            r = (r << 1) ^ if r & 0x8000 != 0 { 0x1021 } else { 0 };
        }
    }
    r
}

/// `syna_tcm_crc6` over a four-byte header: zero for a TouchComm version 2 header, which carries its own CRC in its last six bits (`syna_tcm_v2_detect`).
/// The table index is `r >> 4` with `r` under 256: each table entry's bits 8 to 11 are its own index, so they cancel the nibble `r << 4` moved up there.
fn crc6(h: &[u8; 4]) -> u8 {
    const T: [u16; 16] = [0, 268, 536, 788, 1072, 1340, 1576, 1828, 2144, 2412, 2680, 2932, 3152, 3420, 3656, 3908];
    let mut r: u16 = 0x3F << 2;
    for &b in &h[..3] {
        r ^= b as u16;
        r = (r << 4) ^ T[(r >> 4) as usize];
        r = (r << 4) ^ T[(r >> 4) as usize];
    }
    let mut x = h[3] as u16;
    for _ in 0..8 {
        if x & 0x80 != 0 {
            r ^= 0x80;
        }
        x <<= 1;
        r <<= 1;
        if r & 0x100 != 0 {
            r ^= 0x03 << 2;
        }
    }
    (r >> 2) as u8 & 0x3F
}

/// `syna_tcm_get_touch_data`: `bits` bits (1 to 32, the caller's check) of a report from bit `offset`, the low bit first.
fn field(report: &[u8], offset: usize, bits: usize) -> u32 {
    // WHY: the widths are the firmware's description and the report's length is the message's, both the controller's words; a field past the report's end reads as zero in the driver, and here would index past the slice.
    if offset + bits > report.len() * 8 {
        return 0;
    }
    let (mut out, mut got, mut bit, mut byte) = (0u32, 0, offset % 8, offset / 8);
    while got < bits {
        // The field's share of this byte: what the byte has left or what the field still needs, whichever is less (a split, not a limit on a value).
        let n = (8 - bit).min(bits - got);
        out |= ((report[byte] >> bit) as u32 & ((1 << n) - 1)) << got;
        got += n;
        bit = 0;
        byte += 1;
    }
    out
}

/// Write `bytes` (a command, at most the FIFO) under one select.
fn write(p: &Port, bytes: &[u8]) -> bool {
    p.transact(bytes, &mut [])
}

/// Bring the controller up, `syna_dev_connect`'s order: the `touch` power switch (the port, the rails, reset low then high: the kernel's part), the 50 ms the firmware takes after reset, the start-up byte and the first header, the identity, the application firmware asked for when the boot loader answered instead, the application information, and the firmware's description of its touch report. Each step goes to the console.
/// NOT MEASURED: that the `touch` switch does komodo's sequence (AVDD on LDO4M at 3.3 V, then DVDD on LDO25M at 1.8 V, reset gpp1-1 low for 2 ms, then high), which is the kernel's to write; that this firmware speaks version 1; and that it boots its own flash into the application firmware with touch reports already on (the driver never sends an enable for them).
pub fn bring_up(p: &Port, grants: u64, power: u64) -> Option<Syna> {
    if !ferros_sys::power(power, true) {
        console(grants, b"touch: the power switch failed (port clock gated, or a rail)\n");
        return None;
    }
    // The line as an interrupt before the first word, so each answer below is waited for on it rather than asked for on a clock: low level, as the tree gives it (`IRQF_TRIGGER_LOW`) and as husky's FTM5 has it.
    p.irq_setup(false);
    delay_us(RESET_DELAY_US);
    let mut s = Syna { crc: true, rc: true, buf: [0; BUF], cfg: [0; CFG], cfg_len: 0, heading: 0, tailing: 0, loop_end: 0, shaped: false, max_x: 0, max_y: 0, objects: 0, down: 0, stats: Stats::default() };
    // `syna_tcm_detect_device`: one byte of G#02 written, then four bytes read: the header of whatever the controller has to say, which after a reset is its identity report.
    let mut h = [0u8; 4];
    let sent = write(p, &[CMD_IDENTIFY]);
    let got = sent && s.read(p, &mut h, RETRIES);
    say!(grants, "touch: Synaptics start-up header G#{:02X} G#{:02X} G#{:02X} G#{:02X}{}\n", h[0], h[1], h[2], h[3], if got { "" } else { " (no marker)" });
    // The driver tries version 2 first, by the header's own CRC, and version 1 by the marker after.
    // Checked against the driver's own function on the host: a version 1 identity header (G#A5 G#10, 24 or 32 bytes), an idle one, all ones and all zeroes each give a CRC that is not zero.
    if crc6(&h) == 0 {
        console(grants, b"touch: a TouchComm version 2 header, and only version 1 is written here\n");
        return None;
    }
    if !got {
        console(grants, b"touch: no TouchComm controller answered\n");
        return None;
    }
    // `syna_tcm_v1_detect`: the identity is read as if a CRC and one more byte followed it; a firmware that sends neither pads with its end mark G#5A, which is how the driver tells.
    let len = if h[1] == REPORT_IDENTIFY {
        let len = le16(&h, 2) as usize;
        if !s.rest(p, len, RETRIES) {
            console(grants, b"touch: the identity report's payload did not read\n");
            return None;
        }
        len
    } else {
        match s.command(p, CMD_IDENTIFY) {
            Some((STATUS_OK, len)) | Some((REPORT_IDENTIFY, len)) => len,
            r => {
                say!(grants, "touch: no identity (answer G#{:02X})\n", r.map_or(0xFF, |(code, _)| code));
                return None;
            }
        }
    };
    // WHY: the length is the controller's word, and the fields below end 24 bytes in, the CRC bytes 4 after the payload; a longer payload than the buffer was cut by `rest`.
    if len < 24 || len + 4 > BUF {
        say!(grants, "touch: an identity of A#{len} bytes (24 or 32 expected)\n");
        return None;
    }
    s.crc = le16(&s.buf, len + 1) != 0x5A5A;
    s.rc = s.buf[len + 3] != 0x5A;
    let mut mode = s.identity(grants);
    say!(grants, "touch: messages {} a CRC, {} the byte after it\n", if s.crc { "carry" } else { "without" }, if s.rc { "with" } else { "without" });
    if mode != MODE_APPLICATION {
        // `syna_tcm_run_application_fw`: the boot loader is asked to start the application firmware in the controller's own flash, and says how it went with a new identity report.
        console(grants, b"touch: not the application firmware; asking the boot loader to start it\n");
        match s.command(p, CMD_RUN_APPLICATION) {
            Some((REPORT_IDENTIFY, len)) if len >= 24 => mode = s.identity(grants),
            r => say!(grants, "touch: no identity after it (answer G#{:02X})\n", r.map_or(0xFF, |(code, _)| code)),
        }
        if mode != MODE_APPLICATION {
            console(grants, b"touch: the controller stays in its boot loader: no valid application firmware in its flash, and writing one is not written here\n");
            return None;
        }
    }
    // `syna_tcm_get_app_info` over `struct tcm_application_info`: sixteen 16-bit words and the 16-byte configuration id; status at 2, the largest coordinates at 32 and 34, the contact count at 36, the sense rows and columns at 40 and 42.
    match s.command(p, CMD_GET_APP_INFO) {
        // WHY: the length is the controller's word and the fields read below end 44 bytes in.
        Some((STATUS_OK, len)) if len >= 44 => {}
        r => {
            say!(grants, "touch: no application information (answer G#{:02X})\n", r.map_or(0xFF, |(code, _)| code));
            return None;
        }
    }
    let status = le16(&s.buf, 2);
    s.max_x = le16(&s.buf, 32) as u32;
    s.max_y = le16(&s.buf, 34) as u32;
    s.objects = le16(&s.buf, 36) as usize;
    say!(grants, "touch: application status A#{status}, largest x A#{} y A#{}, A#{} contacts, A#{} x A#{} sense lines\n", s.max_x, s.max_y, le16(&s.buf, 36), le16(&s.buf, 40), le16(&s.buf, 42));
    // `APP_STATUS_OK` is 0; booting (1), updating (2) and a bad configuration (G#FF) are refused by the driver the same way.
    if status != 0 {
        return None;
    }
    // `syna_tcm_preserve_touch_report_config`.
    let n = match s.command(p, CMD_GET_REPORT_CONFIG) {
        // WHY: the length is the controller's word and the description is copied into a fixed table.
        Some((STATUS_OK, len)) if len > 0 && len <= CFG => len,
        r => {
            say!(grants, "touch: no report description that fits (answer G#{:02X}, A#{} bytes)\n", r.map_or(0xFF, |(code, _)| code), r.map_or(0, |(_, len)| len));
            return None;
        }
    };
    s.cfg[..n].copy_from_slice(&s.buf[..n]);
    s.cfg_len = n;
    let known = s.measure();
    say!(grants, "touch: report description A#{n} bytes: A#{} bits before the loop, A#{} after, sizes as {}\n", s.heading, s.tailing, if s.shaped { "major and minor" } else { "widths" });
    // The description itself, 32 bytes a line, for the first run on the device to be read against func_touch.h.
    for line in s.cfg[..n].chunks(32) {
        let mut l = crate::Line { b: [0; 160], n: 0 };
        let _ = core::fmt::Write::write_str(&mut l, "touch:  G#");
        for b in line {
            let _ = core::fmt::Write::write_fmt(&mut l, format_args!("{b:02X}"));
        }
        let _ = core::fmt::Write::write_str(&mut l, "\n");
        console(grants, &l.b[..l.n]);
    }
    if !known {
        console(grants, b"touch: the description has no classification, x or y entity: nothing to read contacts from\n");
        return None;
    }
    Some(s)
}

impl Syna {
    /// One read of `out.len()` bytes (at most CHUNK) under one select, G#FF going out as the driver's byte-by-byte path sends. True when its first byte is the marker; tried again `tries` more times when it is not (`syna_tcm_v1_read`).
    /// NOT MEASURED: that the controller answers a read clocked with G#FF out as it answers Linux's receive-only one (the driver's main path gives no bytes to send).
    fn read(&mut self, p: &Port, out: &mut [u8], tries: u32) -> bool {
        let tx = [0xFFu8; CHUNK];
        for i in 0..=tries {
            if p.spi.stream(&tx[..out.len()], out).is_err() {
                self.stats.read_fail += 1;
                return false;
            }
            if out[0] == MARKER {
                return true;
            }
            if i < tries {
                delay_us(RETRY_US);
            }
        }
        self.stats.bad_marker += 1;
        false
    }

    /// `syna_tcm_v1_continued_read`: the rest of a message whose header said `len` bytes of payload, into `buf` from its start: the payload, the end mark, then the CRC bytes, the one after and one more as far as the firmware sends them. What does not fit `buf` is read and dropped.
    fn rest(&mut self, p: &Port, len: usize, tries: u32) -> bool {
        let mut left = len + 1 + if self.crc { 2 } else { 0 } + if self.rc { 1 } else { 0 } + if self.crc || self.rc { 1 } else { 0 };
        let mut at = 0;
        // A last lone byte is not read, as in the driver (it is the padding).
        while left > 1 {
            // This read's share: a chunk's worth or what is left, whichever is less (a split, not a limit on a value).
            let n = left.min(CHUNK - 2);
            delay_us(TURNAROUND_US);
            let mut c = [0u8; CHUNK];
            if !self.read(p, &mut c[..n + 2], tries) {
                return false;
            }
            if c[1] != STATUS_CONTINUED {
                self.stats.bad_continue += 1;
                return false;
            }
            // WHY: the length is the controller's word (up to 65535) and `buf` is fixed; a heat map is longer than it, and only its head is wanted.
            if at < BUF {
                let k = n.min(BUF - at);
                self.buf[at..at + k].copy_from_slice(&c[2..2 + k]);
            }
            at += n;
            left -= n;
        }
        true
    }

    /// `syna_tcm_v1_read_message`: one message, its code and its payload's length, the payload in `buf`. None when a read failed (counted).
    fn message(&mut self, p: &Port, tries: u32) -> Option<(u8, usize)> {
        let mut h = [0u8; 4];
        if !self.read(p, &mut h, tries) {
            return None;
        }
        let len = le16(&h, 2) as usize;
        if len != 0 && !self.rest(p, len, tries) {
            return None;
        }
        Some((h[1], len))
    }

    /// `syna_tcm_v1_write_message` for a command with no payload: written (with its CRC when the firmware uses them), then the controller's line waited for until half a second from now (the driver allows 3 s; a deadline, the answer itself arrives on the interrupt) and each message read until one answers: a status code, or an identity report (which is how a change of firmware answers). Other reports that arrive meanwhile are read and dropped.
    /// NOT MEASURED: that the line falls for a command's answer on this board; with no interrupt the one read at the deadline still finds it, half a second late, and the console's timing of bring-up shows which happened.
    fn command(&mut self, p: &Port, cmd: u8) -> Option<(u8, usize)> {
        let c = crc16(&[cmd, 0, 0]).to_le_bytes();
        let b = [cmd, 0, 0, c[0], c[1]];
        if !write(p, &b[..if self.crc { 5 } else { 3 }]) {
            return None;
        }
        let irq = cap(p.grants, crate::S_IRQ);
        let end = now() + (freq() >> 1);
        loop {
            let fired = ferros_sys::irq_wait(irq, end) == 0;
            let m = self.message(p, RETRIES);
            p.irq_done();
            match m {
                Some((code, len)) if code == REPORT_IDENTIFY || (code != STATUS_IDLE && code < REPORT_IDENTIFY) => return Some((code, len)),
                _ => {}
            }
            if !fired || now() > end {
                return None;
            }
        }
    }

    /// The identity in `buf` (`struct tcm_identification_info`: version, mode, a 16-byte part number, the build id, the largest write) to the console; its mode.
    fn identity(&self, grants: u64) -> u8 {
        let b = &self.buf;
        let part = &b[2..18];
        let n = part.iter().position(|&c| c == 0).unwrap_or(16);
        let printable = part[..n].iter().all(|&c| (0x20..0x7F).contains(&c));
        say!(grants, "touch: Synaptics {} build A#{}, TouchComm version A#{}, mode G#{:02X}, writes of A#{} bytes at most\n", if printable { core::str::from_utf8(&part[..n]).unwrap_or("?") } else { "?" }, u32::from_le_bytes([b[18], b[19], b[20], b[21]]), b[0], b[1], le16(b, 22));
        b[1]
    }

    /// `syna_tcm_preserve_touch_report_config`'s sums over the description: the bits before the loop, in it and after it, and where the loop ends. True when it names a classification, an x and a y.
    fn measure(&mut self) -> bool {
        let (mut idx, mut in_loop, mut after) = (0, false, false);
        let (mut class, mut x, mut y) = (false, false, false);
        self.heading = 0;
        self.tailing = 0;
        self.loop_end = self.cfg_len;
        while idx < self.cfg_len {
            let e = self.cfg[idx];
            idx += 1;
            match e {
                E_END => {
                    in_loop = false;
                    after = false;
                }
                E_FOREACH_ACTIVE | E_FOREACH_OBJECT => in_loop = true,
                E_FOREACH_END => {
                    in_loop = false;
                    after = true;
                    self.loop_end = idx;
                }
                E_PAD => {
                    if after {
                        self.tailing = (self.tailing + 7) & !7;
                    }
                }
                _ => {
                    // WHY: the description is the controller's, and an entity code as its last byte has no width after it.
                    if idx == self.cfg_len {
                        return false;
                    }
                    let bits = self.cfg[idx] as usize;
                    idx += 1;
                    if after {
                        self.tailing += bits;
                    } else if !in_loop {
                        self.heading += bits;
                    }
                    class |= e == E_CLASS;
                    x |= e == E_X;
                    y |= e == E_Y;
                    self.shaped |= e == E_MAJOR;
                }
            }
        }
        class && x && y
    }

    /// `syna_tcm_parse_touch_report`: walk `report` by the firmware's description into `seen`. False when the description asks for a field wider than 32 bits or none at all where a contact's value is read, as the driver refuses.
    fn parse(&self, report: &[u8], seen: &mut [Object; OBJECTS]) -> bool {
        let cfg = &self.cfg[..self.cfg_len];
        let size = report.len() * 8;
        let (mut idx, mut offset, mut obj, mut loop_start) = (0usize, 0usize, 0usize, 0usize);
        let (mut objects, mut active, mut counted, mut active_only) = (0u32, 0u32, false, false);
        // The report's bit offset at the loop's last turn: a turn that read no bits would turn forever.
        let mut turned = usize::MAX;
        while idx < cfg.len() {
            let e = cfg[idx];
            idx += 1;
            match e {
                E_END => break,
                E_FOREACH_ACTIVE | E_FOREACH_OBJECT => {
                    if self.heading + self.tailing >= size {
                        idx = self.loop_end;
                        continue;
                    }
                    obj = 0;
                    loop_start = idx;
                    active_only = e == E_FOREACH_ACTIVE;
                }
                E_FOREACH_END => {
                    if offset + self.tailing > size {
                        break;
                    }
                    // WHY the second test: the description is the controller's, and a loop whose entities have no bits never reaches the report's end (the driver would spin on it).
                    if offset + self.tailing == size || offset == turned {
                        idx = self.loop_end;
                        continue;
                    }
                    turned = offset;
                    obj += 1;
                    if active_only {
                        if counted {
                            objects += 1;
                            if objects < active {
                                idx = loop_start;
                            }
                        } else if offset < size {
                            idx = loop_start;
                        }
                    } else if obj < self.objects {
                        idx = loop_start;
                    }
                }
                E_PAD => offset = (offset + 7) & !7,
                _ => {
                    // `measure` refused a description that ends on an entity code, so the width is there.
                    let bits = cfg[idx] as usize;
                    idx += 1;
                    let wanted = matches!(e, E_INDEX | E_CLASS | E_X | E_Y | E_Z | E_X_WIDTH | E_Y_WIDTH | E_ACTIVE_COUNT | E_MAJOR | E_MINOR);
                    if wanted {
                        // WHY: the width is the controller's word and the value is built in 32 bits; the driver refuses the same (`bits == 0 || bits > 32`).
                        if bits == 0 || bits > 32 {
                            return false;
                        }
                        let v = field(report, offset, bits);
                        match e {
                            E_INDEX => obj = v as usize,
                            E_ACTIVE_COUNT => {
                                active = v;
                                counted = true;
                                if v == 0 {
                                    idx = self.loop_end;
                                }
                            }
                            // WHY: the object number is the report's word and indexes a table of OBJECTS; the driver writes past its own table there, and a contact past the tenth has no slot on the endpoint either.
                            _ if obj < OBJECTS => {
                                let o = &mut seen[obj];
                                match e {
                                    E_CLASS => o.class = v,
                                    E_X => o.x = v,
                                    E_Y => o.y = v,
                                    E_Z => o.z = v,
                                    E_X_WIDTH => o.x_width = v,
                                    E_Y_WIDTH => o.y_width = v,
                                    E_MAJOR => o.major = v,
                                    _ => o.minor = v,
                                }
                            }
                            _ => {}
                        }
                    }
                    offset += bits;
                }
            }
        }
        true
    }

    /// The line is low: read what the controller has (a few messages while it stays low), and turn each touch report into enter / move / leave against the last one.
    /// The counts go to the console when the last finger lifts, and when the messages that went wrong reach a power of two (1, 2, 4, …: bounded however many there are, and none of it on a timer).
    pub fn event(&mut self, p: &Port, t: &mut Table) {
        let before = self.stats.wrong();
        for _ in 0..PER_PASS {
            self.take(p, t);
            if !p.irq() {
                break;
            }
        }
        let after = self.stats.wrong();
        // A power of two lies in (before, after] exactly when the two differ in their highest set bit (several messages may go wrong in one pass, so the count can step over one).
        if before.leading_zeros() != after.leading_zeros() {
            self.report(p.grants);
        }
    }

    fn take(&mut self, p: &Port, t: &mut Table) {
        self.stats.fired += 1;
        // No second try here: the line stays low while a message waits, so the next pass is the retry.
        let Some((code, len)) = self.message(p, 0) else {
            return;
        };
        // The touch report inside the payload: all of it, or Google's combined message's first part (its length in 16 bits, then the report; the heat map after it is dropped).
        let (from, to) = match code {
            REPORT_TOUCH => (0, len),
            // WHY: the inner length is the controller's word; one that does not fit lands in the bad reports below.
            REPORT_TOUCH_AND_HEATMAP if len >= 2 => (2, 2 + le16(&self.buf, 0) as usize),
            STATUS_IDLE => {
                self.stats.idle += 1;
                return;
            }
            REPORT_IDENTIFY => {
                self.stats.restarts += 1;
                return;
            }
            _ => {
                self.stats.other += 1;
                self.stats.other_code = code;
                return;
            }
        };
        let mut seen = [Object::default(); OBJECTS];
        // WHY: both lengths are the controller's words, and only BUF bytes of a message are kept.
        if to > BUF || to > len || !self.parse(&self.buf[from..to], &mut seen) {
            self.stats.bad_report += 1;
            return;
        }
        self.stats.good += 1;
        let mut now_down = 0u16;
        for (id, o) in seen.iter().enumerate() {
            let was = self.down >> id & 1 == 1;
            // The endpoint's kinds are the FTM5's (main.rs: 1 finger, 2 glove, 4 palm); every other classification is no contact, as in the driver.
            let kind = match o.class {
                FINGER => 1,
                GLOVED => 2,
                PALM => 4,
                _ => 0,
            };
            if kind != 0 {
                let (wide, narrow) = if self.shaped { (o.major, o.minor) } else if o.x_width > o.y_width { (o.x_width, o.y_width) } else { (o.y_width, o.x_width) };
                t.push(Contact {
                    id: id as u8,
                    phase: if was { 1 } else { 0 },
                    kind,
                    // NOT MEASURED: the firmware's z is taken to be 8 bits wide (the description on the console says); a wider one keeps its low byte here.
                    pressure: o.z as u8,
                    // The firmware's coordinates onto the panel's pixels: the same numbers when its largest are the panel's (A#1343 and A#2991, NOT MEASURED), and never a divide by zero (the divisor is a 16-bit word plus one).
                    x: (o.x as u64 * PANEL_W / (self.max_x as u64 + 1)) as u16,
                    y: (o.y as u64 * PANEL_H / (self.max_y as u64 + 1)) as u16,
                    major: (wide as u64 * PIXELS_PER_MM) as u16,
                    minor: (narrow as u64 * PIXELS_PER_MM) as u16,
                    at: 0,
                });
                now_down |= 1 << id;
            } else if was {
                t.leave(id);
                self.stats.contacts += 1;
            }
        }
        let lifted = self.down != 0 && now_down == 0;
        self.down = now_down;
        if lifted {
            self.report(p.grants);
        }
    }

    /// The counts since this process started as one console line (see `event` for when): a hand test reads off the console.
    fn report(&self, grants: u64) {
        let s = &self.stats;
        say!(grants, "touch: A#{} lifts, A#{} fired, A#{} good, A#{} spi fail, A#{} no marker, A#{} not continued, A#{} idle, A#{} restarts, A#{} bad reports, A#{} other (last G#{:02X})\n", s.contacts, s.fired, s.good, s.read_fail, s.bad_marker, s.bad_continue, s.idle, s.restarts, s.bad_report, s.other, s.other_code);
    }
}
