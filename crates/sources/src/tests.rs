extern crate std;

use crate::standing::{self, Standing};
use crate::*;
use std::string::ToString;
use std::vec;

/// A generator for the tests alone: xorshift, the same numbers every run.
struct Shift(u64);
impl Shift {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
}

const HZ: u64 = 24_576_000;

fn synthetic() -> Sources {
    Sources {
        kernel: Some([7; 20]),
        up_microseconds: 86_400_000_000,
        window_log2: standing::WINDOW,
        derate_log2: standing::DERATE,
        lines: vec![
            Line { name: "gauge CURRENT".to_string(), family: "battery".to_string(), kind: Kind::Standing, state: State::Measured, readings: 43_200, windows: 42, measured_q16: 3 << 16, credited_bits: 31_488, over_microseconds: 86_398_000_000, bytes: None, healthy: None },
            Line { name: "gauge VCELL".to_string(), family: "battery".to_string(), kind: Kind::Standing, state: State::Stuck, readings: 43_200, windows: 42, measured_q16: 0, credited_bits: 0, over_microseconds: 86_398_000_000, bytes: None, healthy: None },
            Line { name: "zone BIG".to_string(), family: "SoC thermal".to_string(), kind: Kind::Standing, state: State::Filling, readings: 900, windows: 0, measured_q16: 0, credited_bits: 0, over_microseconds: 899_000_000, bytes: None, healthy: None },
            Line { name: "cycle counter around 4 loads".to_string(), family: "processor".to_string(), kind: Kind::Asked, state: State::Measured, readings: 1 << 13, windows: 8, measured_q16: 5 << 16, credited_bits: 8960, over_microseconds: 2_000, bytes: None, healthy: None },
            Line { name: "line nobody waits on".to_string(), family: "interrupt timing".to_string(), kind: Kind::Standing, state: State::Silent, readings: 0, windows: 0, measured_q16: 0, credited_bits: 0, over_microseconds: 0, bytes: None, healthy: None },
            Line { name: "firmware TRNG".to_string(), family: "firmware generator".to_string(), kind: Kind::Generator, state: State::Answered, readings: 0, windows: 0, measured_q16: 0, credited_bits: 0, over_microseconds: 1_100, bytes: Some(24), healthy: Some(true) },
        ],
    }
}

#[test]
fn the_document_reads_back_as_it_was_written() {
    let s = synthetic();
    let doc = document(&s, Some(1_234_567)).unwrap();
    assert_eq!(read(&doc).unwrap(), s);
    // With no clock read yet and no commit named, it still builds and reads.
    let bare = Sources { kernel: None, lines: vec![], ..synthetic() };
    assert_eq!(read(&document(&bare, None).unwrap()).unwrap(), bare);
}

#[test]
fn a_document_altered_or_of_another_kind_is_not_read() {
    let doc = document(&synthetic(), Some(1)).unwrap();
    let mut bent = doc.clone();
    let at = bent.len() - 3;
    bent[at] ^= 1;
    assert!(read(&bent).is_err());
    assert!(read(&doc[..doc.len() - 1]).is_err());
    let other = vsf::VsfBuilder::new().creation_time_oscillations(1).provenance_only().add_unboxed("device_facts", vsf::schema::SectionSchema::new("device_facts").build().encode().unwrap()).build().unwrap();
    assert!(read(&other).is_err());
}

#[test]
fn a_window_that_is_no_logarithm_of_a_count_is_not_read() {
    let doc = document(&Sources { window_log2: 64, ..synthetic() }, None).unwrap();
    assert!(read(&doc).is_err());
    let doc = document(&Sources { derate_log2: 1 << 40, ..synthetic() }, None).unwrap();
    assert!(read(&doc).is_err());
    assert!(read(&document(&Sources { window_log2: 63, ..synthetic() }, None).unwrap()).is_ok());
}

#[test]
fn a_name_that_is_not_ascii_builds_no_document() {
    let mut s = synthetic();
    s.lines[0].name = "gauge \u{2014} current".to_string();
    assert!(document(&s, None).is_err());
}

#[test]
fn the_tally_counts_a_family_once_with_its_sources_summed() {
    let s = synthetic();
    // The two battery sources are one family; the thermal and interrupt ones hold nothing; the generator is not credited here.
    assert_eq!(s.tally(KEY_EACH), Tally { bits: 31_488 + 8960, families: 2 });
    assert!(s.meets_key());
    // One family alone, however much it holds, is one egg.
    let mut one = synthetic();
    one.lines.retain(|l| l.family == "battery");
    assert_eq!(one.tally(KEY_EACH).families, 1);
    assert!(!one.meets_key());
    // Two sources of one family under the line each, over it together.
    let mut two = synthetic();
    two.lines.truncate(2);
    two.lines[0].credited_bits = 40;
    two.lines[1].credited_bits = 40;
    assert_eq!(two.tally(KEY_EACH), Tally { bits: 80, families: 1 });
}

#[test]
fn the_rule_said_here_is_kohis() {
    assert_eq!(KEY_BITS, kohi::Rule::KEY.bits as u64);
    assert_eq!(KEY_FAMILIES, kohi::Rule::KEY.families as u64);
    assert_eq!(KEY_EACH, kohi::Rule::KEY.each as u64);
}

#[test]
fn a_source_with_no_reading_is_silent_and_one_short_of_a_window_is_filling() {
    let mut s = Standing::new();
    assert_eq!(s.line("a", "f", Kind::Standing, HZ).state, State::Silent);
    let mut g = Shift(0x9E37_79B9_7F4A_7C15);
    for k in 0..(1u64 << standing::WINDOW) - 1 {
        s.feed(g.next(), k * HZ);
    }
    let l = s.line("a", "f", Kind::Standing, HZ);
    assert_eq!((l.state, l.windows, l.credited_bits, l.measured_q16), (State::Filling, 0, 0, 0));
    assert_eq!(l.readings, (1 << standing::WINDOW) - 1);
    // A reading a second: the span is the seconds between the first and the last.
    assert_eq!(l.over_microseconds, ((1 << standing::WINDOW) - 2) * 1_000_000);
}

#[test]
fn the_first_window_is_measured_and_never_credited_and_the_rest_are_credited_a_quarter() {
    let mut s = Standing::new();
    let mut g = Shift(0x1234_5678_9ABC_DEF1);
    for k in 0..1u64 << standing::WINDOW {
        s.feed(g.next(), k);
    }
    let l = s.line("noise", "test", Kind::Asked, HZ);
    assert_eq!((l.state, l.windows, l.credited_bits), (State::Measured, 1, 0));
    // Uniform bytes measure a few bits a reading under the cheap guesses' bound, never the whole eight.
    assert!(l.measured_q16 > 4 << 16 && l.measured_q16 < 8 << 16, "{}", l.measured_q16);
    let mut credit_q16 = 0u64;
    for w in 1..8u64 {
        for k in 0..1u64 << standing::WINDOW {
            s.feed(g.next(), (w << standing::WINDOW) + k);
        }
        // Each window's credit is its own measure derated, summed in Q16 and only then cut to whole bits.
        credit_q16 += (s.line("noise", "test", Kind::Asked, HZ).measured_q16 << standing::WINDOW) >> standing::DERATE;
    }
    let l = s.line("noise", "test", Kind::Asked, HZ);
    assert_eq!((l.windows, l.readings), (8, 8 << standing::WINDOW));
    assert_eq!(l.credited_bits, credit_q16 >> 16);
    // Seven windows of over a bit a reading credited: well over the rule's 2^6 for a family.
    assert!(l.credited_bits > 7 << standing::WINDOW);
}

#[test]
fn a_line_that_never_moves_is_stuck_and_earns_nothing() {
    let mut s = Standing::new();
    for k in 0..4u64 << standing::WINDOW {
        s.feed(41, k);
    }
    let l = s.line("dead", "test", Kind::Standing, HZ);
    assert_eq!((l.state, l.windows, l.measured_q16, l.credited_bits), (State::Stuck, 4, 0, 0));
}

#[test]
fn a_counter_that_only_counts_earns_nothing_and_a_whole_degree_that_flickers_earns_little() {
    // A clean clock: every difference the same.
    let mut clock = Standing::new();
    for k in 0..4u64 << standing::WINDOW {
        clock.feed(k * 1000, k);
    }
    assert_eq!(clock.line("clock", "test", Kind::Standing, HZ).credited_bits, 0);
    // A temperature in whole degrees that moves a degree now and then: one reading in 2^4 differs from the last.
    let mut zone = Standing::new();
    let mut g = Shift(0xDEAD_BEEF_0BAD_F00D);
    let mut c = 40u64;
    for k in 0..4u64 << standing::WINDOW {
        if g.next() & 15 == 0 {
            c ^= 1;
        }
        zone.feed(c, k);
    }
    let l = zone.line("zone", "test", Kind::Standing, HZ);
    assert_eq!(l.state, State::Measured);
    // Under a tenth of a bit a reading as measured.
    assert!(l.measured_q16 < (1 << 16) / 10, "{}", l.measured_q16);
}

#[test]
fn ticks_become_microseconds_without_leaving_a_u64() {
    assert_eq!(standing::microseconds(HZ, HZ), 1_000_000);
    assert_eq!(standing::microseconds(HZ / 2, HZ), 500_000);
    // A year of ticks: the product of ticks and a million would not fit.
    let year = 365 * 86_400 * HZ;
    assert!(year.checked_mul(1_000_000).is_none());
    assert_eq!(standing::microseconds(year, HZ), 365 * 86_400 * 1_000_000);
}
