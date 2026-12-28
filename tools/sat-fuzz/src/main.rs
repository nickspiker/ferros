//! The satellite puck's block decoder under damaged streams (docs/PUCKS.md "The decoder under damage").
//!
//! `sat-fuzz run --blocks DIR[:DIR] --out DIR [--mode admitted|raw] [--workers N] [--cases M] [--rounds R] [--seed S]`
//! Each round starts N worker processes of M cases each. A case is a real block's stream with one to four changes, handed to the puck's own `block::decode` (mode `admitted`: its look at the stream's shape first, as on a device) or to the decoder alone (`raw`).
//! A worker that dies (a signal: the decoder wrote or read where it may not, or the sanitizer said so) is run again a case at a time over its last stretch, and the stream that killed it is kept in `--out`; a panic is caught, counted and its first streams kept; a case over a second twice running is counted as slow and kept.
//! Every case is a function of the seed, the worker's number and the case's number, so any one is made again by `sat-fuzz case`.
//!
//! Under the address checker: `RUSTFLAGS=-Zsanitizer=address cargo +nightly build --release --target x86_64-unknown-linux-gnu`, run with `ASAN_OPTIONS=detect_leaks=0`.
//! A decoder other than the one std/sat names is tried with `--config 'patch.crates-io.rav1d.path="DIR"'` on the build's command line.

use ferros_sat::block;
use std::io::Write;
use std::path::PathBuf;

/// A stream of the corpus with the scans its block names.
struct Seed {
    stream: Vec<u8>,
    scans: usize,
}

/// splitmix64: a case's numbers from its seed, the same on every run.
/// Its sums and products wrap by the algorithm's own definition (arithmetic modulo 2^64), here and where a case's seed is mixed.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ z >> 30).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ z >> 27).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ z >> 31
    }
    /// A number under `n` (`n` over 0).
    fn under(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

/// A stream's units as `block`'s look walks them: (head byte, where the body starts, its length); None for a stream that is not units end to end.
/// The stream is a changed one, so every read past the head is by `get`: a size may name bytes that are not there, and that is a None, not a fault of the tool.
fn units(s: &[u8]) -> Option<Vec<(u8, usize, usize)>> {
    let (mut at, mut out) = (0, Vec::new());
    while at < s.len() {
        let head = s[at];
        at += 1;
        let (mut size, mut shift) = (0usize, 0);
        loop {
            let b = *s.get(at)?;
            at += 1;
            size |= ((b & 0x7F) as usize) << shift;
            shift += 7;
            if b & 0x80 == 0 {
                break;
            }
            if shift == 28 {
                return None;
            }
        }
        s.get(at..at + size)?;
        out.push((head, at, size));
        at += size;
    }
    Some(out)
}

/// A unit written out: its head, its size, its body.
fn unit(out: &mut Vec<u8>, head: u8, body: &[u8]) {
    out.push(head);
    let mut n = body.len();
    loop {
        let b = (n & 0x7F) as u8;
        n >>= 7;
        out.push(if n != 0 { b | 0x80 } else { b });
        if n == 0 {
            break;
        }
    }
    out.extend_from_slice(body);
}

/// The pictures a stream shows by the look's own count: each frame unit with `show_frame` set and each frame header.
fn shown(s: &[u8]) -> Option<usize> {
    Some(units(s)?.iter().filter(|&&(head, at, size)| head == 0x1A || (head == 0x32 && size > 0 && s[at] & 0x10 != 0)).count())
}

/// One case: a seed's stream changed one to four times.
/// Most changes keep what the look reads (the units, the sequence header, each frame's first byte), so the decoder is reached: bits and bytes inside a frame's body, a stretch of it copied from elsewhere or zeroed, a frame's body taken from another block, two frames' bodies exchanged, a frame header's choice of which frame to show changed.
/// The rest do not, and try the look itself: a byte anywhere, the stream cut short, bytes put in.
fn case(corpus: &[Seed], seed: u64, worker: u64, index: u64) -> (Vec<u8>, usize) {
    let mut r = Rng(seed ^ worker.wrapping_mul(0xA24B_AED4_963E_E407) ^ index.wrapping_mul(0x9FB2_1C65_1E98_DF25));
    let of = &corpus[r.under(corpus.len())];
    let mut s = of.stream.clone();
    for _ in 0..1 + r.under(4) {
        let Some(us) = units(&s) else { break };
        let frames: Vec<(usize, usize)> = us.iter().filter(|u| u.0 == 0x32 && u.2 > 1).map(|u| (u.1, u.2)).collect();
        let kind = r.under(16);
        match (kind, frames.is_empty()) {
            (0..=4, false) => {
                let (at, size) = frames[r.under(frames.len())];
                let i = at + 1 + r.under(size - 1);
                s[i] ^= 1 << r.under(8);
            }
            (5..=6, false) => {
                let (at, size) = frames[r.under(frames.len())];
                let i = at + 1 + r.under(size - 1);
                s[i] = r.next() as u8;
            }
            (7, false) => {
                // A frame's first byte past the bits the look reads, or the bytes right after it: the rest of the frame's header.
                let (at, size) = frames[r.under(frames.len())];
                // `min`: a frame shorter than 24 bytes has only its own bytes to change.
                let i = at + r.under(size.min(24));
                let bit = if i == at { r.under(2) } else { r.under(8) };
                s[i] ^= 1 << bit;
            }
            (8, false) => {
                let (at, size) = frames[r.under(frames.len())];
                let (from, to, n) = (at + 1 + r.under(size - 1), at + 1 + r.under(size - 1), 1 + r.under(64));
                // Both ends stop at the frame's end: a random stretch of up to 64 bytes from a random start runs past it otherwise.
                for k in 0..n {
                    if from + k < at + size && to + k < at + size {
                        s[to + k] = s[from + k];
                    }
                }
            }
            (9, false) => {
                let (at, size) = frames[r.under(frames.len())];
                let (to, n, fill) = (at + 1 + r.under(size - 1), 1 + r.under(64), if r.under(2) == 0 { 0 } else { 0xFF });
                // The stretch stops at the frame's end (the check below), so the next unit's head and size stay as they were.
                for k in 0..n {
                    if to + k < at + size {
                        s[to + k] = fill;
                    }
                }
            }
            (10..=11, false) => {
                // A frame's body from another block, or two of this one's exchanged: whole frames against the wrong state.
                let other = &corpus[r.under(corpus.len())].stream;
                let theirs: Vec<(usize, usize)> = units(other).unwrap_or_default().iter().filter(|u| u.0 == 0x32 && u.2 > 1).map(|u| (u.1, u.2)).collect();
                let (a, b) = (r.under(frames.len()), r.under(frames.len()));
                let mut out = Vec::with_capacity(s.len());
                let mut n = 0;
                for &(head, at, size) in &us {
                    let body = &s[at..at + size];
                    if head == 0x32 && size > 1 {
                        let swapped: &[u8] = if kind == 10 && !theirs.is_empty() && n == a {
                            let (ta, ts) = theirs[r.under(theirs.len())];
                            &other[ta..ta + ts]
                        } else if kind == 11 && n == a {
                            &s[frames[b].0..frames[b].0 + frames[b].1]
                        } else if kind == 11 && n == b {
                            &s[frames[a].0..frames[a].0 + frames[a].1]
                        } else {
                            body
                        };
                        // The frame keeps its own first byte's four bits the look reads, so the stream is still admitted.
                        let mut body2 = swapped.to_vec();
                        body2[0] = body2[0] & 0x0F | body[0] & 0xF0;
                        unit(&mut out, head, &body2);
                        n += 1;
                    } else {
                        unit(&mut out, head, body);
                    }
                }
                s = out;
            }
            (12, _) => {
                // A frame header shows another frame slot.
                let heads: Vec<usize> = us.iter().filter(|u| u.0 == 0x1A && u.2 > 0).map(|u| u.1).collect();
                if !heads.is_empty() {
                    let i = heads[r.under(heads.len())];
                    s[i] = 0x80 | (r.under(8) as u8) << 4 | s[i] & 0x0F;
                }
            }
            (13, _) if !s.is_empty() => {
                let i = r.under(s.len());
                s[i] ^= 1 << r.under(8);
            }
            (14, _) if !s.is_empty() => s.truncate(r.under(s.len())),
            (15, _) => {
                let i = r.under(s.len() + 1);
                let n = 1 + r.under(8);
                let put: Vec<u8> = (0..n).map(|_| r.next() as u8).collect();
                s.splice(i..i, put);
            }
            _ => {}
        }
    }
    // The scans a block names are the signer's too: as many as the changed stream shows, so a count that no longer fits is not what refuses it.
    let scans = shown(&s).unwrap_or(of.scans);
    (s, scans)
}

/// The corpus: up to `most` blocks' streams from the folders, taken evenly across each folder's listing, single scans and whole spans alike.
fn corpus(dirs: &str, most: usize) -> Vec<Seed> {
    let mut paths: Vec<PathBuf> = dirs.split(':').flat_map(|d| std::fs::read_dir(d).unwrap_or_else(|e| panic!("{d}: {e}")).map(|e| e.unwrap().path())).collect();
    paths.sort();
    let step = paths.len().div_ceil(most).max(1);
    paths
        .iter()
        .step_by(step)
        .filter_map(|p| {
            let doc = std::fs::read(p).ok()?;
            let f = mahere_tiles::section_fields(&doc, "sat_block")?;
            let vsf::VsfType::v(b'a', stream) = f.get("stream")?.first()? else { return None };
            Some(Seed { stream: stream.clone(), scans: f.get("starts")?.len() })
        })
        .collect()
}

/// What became of a case.
#[derive(Default)]
struct Tally {
    refused: u64,
    decoded: u64,
    declined: u64,
    panics: u64,
    slow: u64,
}

fn arg(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1).cloned())
}

fn run_case(raw: bool, s: &[u8], scans: usize) -> std::thread::Result<Option<usize>> {
    std::panic::catch_unwind(|| if raw { block::decode_unadmitted(s, scans) } else { block::decode(s, scans) }.map(|p| p.len()))
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let need = |n: &str| arg(&args, n).unwrap_or_else(|| panic!("{n} is needed"));
    let num = |n: &str, d: u64| arg(&args, n).map_or(d, |v| v.parse().unwrap_or_else(|_| panic!("{n}: a number")));
    let raw = arg(&args, "--mode").as_deref() == Some("raw");
    let (seed, cases) = (num("--seed", 1), num("--cases", 1 << 16));
    let out = PathBuf::from(need("--out"));
    std::fs::create_dir_all(&out).unwrap();
    match args.get(1).map(String::as_str) {
        Some("worker") => {
            // Panics are counted here, not printed a line each.
            std::panic::set_hook(Box::new(|_| {}));
            let corpus = corpus(&need("--blocks"), num("--corpus", 1 << 10) as usize);
            let (id, from, step) = (num("--id", 0), num("--from", 0), args.iter().any(|a| a == "--step"));
            let at = out.join(format!("worker-{id}.at"));
            let mut t = Tally::default();
            for i in from..from + cases {
                // Where it is, for the run that follows its death: every 256 cases, or every case when stepping.
                if step || i % 256 == 0 {
                    std::fs::write(&at, i.to_string()).unwrap();
                }
                let (s, scans) = case(&corpus, seed, id, i);
                if !raw && !block::admits(&s, scans) {
                    t.refused += 1;
                    continue;
                }
                let began = std::time::Instant::now();
                match run_case(raw, &s, scans) {
                    Ok(Some(_)) => t.decoded += 1,
                    Ok(None) => t.declined += 1,
                    Err(_) => {
                        t.panics += 1;
                        if t.panics <= 4 {
                            std::fs::write(out.join(format!("panic-{seed}-{id}-{i}.av1")), &s).unwrap();
                        }
                    }
                }
                // Over a second, and over a second again when run once more (the first may be the host's own stall): slow, and kept.
                if began.elapsed().as_millis() > 1000 {
                    let again = std::time::Instant::now();
                    let _ = run_case(raw, &s, scans);
                    if again.elapsed().as_millis() > 1000 {
                        t.slow += 1;
                        std::fs::write(out.join(format!("slow-{seed}-{id}-{i}.av1")), &s).unwrap();
                    }
                }
            }
            std::fs::write(&at, "done").unwrap();
            println!("{} {} {} {} {}", t.refused, t.decoded, t.declined, t.panics, t.slow);
        }
        Some("case") => {
            // One case made again and kept, then run: for a death found by `run`.
            let corpus = corpus(&need("--blocks"), num("--corpus", 1 << 10) as usize);
            let (id, i) = (num("--id", 0), num("--index", 0));
            let (s, scans) = case(&corpus, seed, id, i);
            let path = out.join(format!("case-{seed}-{id}-{i}.av1"));
            std::fs::write(&path, &s).unwrap();
            println!("{}: {} bytes, {scans} scans, admitted: {}", path.display(), s.len(), block::admits(&s, scans));
            println!("{:?}", run_case(raw, &s, scans).map_err(|_| "panicked"));
        }
        Some("run") => {
            let blocks = need("--blocks");
            let (workers, rounds) = (num("--workers", 8), num("--rounds", 1));
            // Every stream of the corpus is admitted and decodes as it stands: the look refuses nothing the baker made.
            let seeds = corpus(&blocks, num("--corpus", 1 << 10) as usize);
            let whole = seeds.iter().filter(|s| block::decode(&s.stream, s.scans).is_some()).count();
            println!("the corpus: {} streams, {whole} admitted and decoded as they stand", seeds.len());
            assert_eq!(whole, seeds.len(), "a baked stream was refused");
            let exe = std::env::current_exe().unwrap();
            let worker = |id: u64, from: u64, n: u64, step: bool| {
                let mut c = std::process::Command::new(&exe);
                c.args(["worker", "--blocks", &blocks, "--out"]).arg(&out).args(["--seed", &seed.to_string(), "--id", &id.to_string(), "--from", &from.to_string(), "--cases", &n.to_string(), "--corpus", &num("--corpus", 1 << 10).to_string(), "--mode", if raw { "raw" } else { "admitted" }]);
                if step {
                    c.arg("--step");
                }
                c.stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped());
                c
            };
            let (mut total, mut deaths, mut ran) = (Tally::default(), 0u64, 0u64);
            let began = std::time::Instant::now();
            for round in 0..rounds {
                let kids: Vec<_> = (0..workers).map(|w| (round * workers + w, worker(round * workers + w, 0, cases, false).spawn().unwrap())).collect();
                for (id, kid) in kids {
                    let o = kid.wait_with_output().unwrap();
                    if o.status.success() {
                        let v: Vec<u64> = String::from_utf8_lossy(&o.stdout).split_whitespace().filter_map(|x| x.parse().ok()).collect();
                        if let [a, b, c, d, e] = v[..] {
                            total.refused += a;
                            total.decoded += b;
                            total.declined += c;
                            total.panics += d;
                            total.slow += e;
                            ran += cases;
                        }
                        continue;
                    }
                    // It died: its last stretch again a case at a time, and the case it dies on is kept with what the sanitizer said.
                    deaths += 1;
                    let at: u64 = std::fs::read_to_string(out.join(format!("worker-{id}.at"))).ok().and_then(|s| s.parse().ok()).unwrap_or(0);
                    let again = worker(id, at, 256, true).output().unwrap();
                    let died: u64 = std::fs::read_to_string(out.join(format!("worker-{id}.at"))).ok().and_then(|s| s.parse().ok()).unwrap_or(at);
                    let (s, scans) = case(&seeds, seed, id, died);
                    std::fs::write(out.join(format!("death-{seed}-{id}-{died}.av1")), &s).unwrap();
                    let mut log = std::fs::File::create(out.join(format!("death-{seed}-{id}-{died}.txt"))).unwrap();
                    let _ = writeln!(log, "status {:?}, again {:?}, {scans} scans, {} bytes\n{}\n{}", o.status, again.status, s.len(), String::from_utf8_lossy(&o.stderr), String::from_utf8_lossy(&again.stderr));
                    println!("worker {id} died ({:?}) at case {died}: kept", o.status);
                }
                println!("round {round}: {ran} cases in {} s: {} refused by the look, {} decoded, {} declined by the decoder, {} panics, {} slow, {deaths} deaths", began.elapsed().as_secs(), total.refused, total.decoded, total.declined, total.panics, total.slow);
            }
        }
        _ => panic!("usage: sat-fuzz run|worker|case --blocks DIR[:DIR] --out DIR [--mode admitted|raw] [--workers N] [--cases M] [--rounds R] [--seed S] [--corpus N]"),
    }
}
