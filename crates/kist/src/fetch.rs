//! Fetching a kist's capsule (payloads/kists, the stower; docs/KISTS.md "The stower"): the pure half, host-tested.
//!
//! - **The URL**: `http://host[:port]/path`, plain HTTP only (fgtw.org's kists.fgtw.org answers port 80 with no redirect; ferros speaks no TLS yet).
//! - **The response** decoded as it arrives (`Response`): the status line and the headers, then the body by its length, in chunks, or up to the close. Anything but 200 is the capsule missing there, and nothing of the body is read.
//! - **A download that broke** goes on from where it stopped (`resume_from`, `range_header`, `Response::asking_from`): the rest asked by byte range of the same URL when that host said it answers ranges, a 206 taken only when it starts at the byte asked, a 200 taken as the whole from its first byte again; the capsule is verified whole at its end either way, as one fetched in one piece is.
//! - **The capsule** taken in as it streams into the vault (`Intake`): its blake3 (the address the person's list names it by) and the file hash the signature covers (blake3 with the header's signature slot read as zeros, as vsf's `header_eggs` computes it) both kept as the bytes pass, and its header read from its first bytes, so a capsule of 106 MB is never held whole. Its eggs are checked against the developer's key bundle by the caller (fgtw's `pq::verify_eggs`, which this crate does not carry: the kernel builds it).

use alloc::vec::Vec;
use vsf::decoding::parse;
use vsf::eggs::Egg;
use vsf::VsfType;

/// The most header bytes a response may have before its body (WHY: a server whose headers run past this is not one this client speaks to; a few hundred bytes is usual).
pub const HEADERS_MAX: usize = 1 << 13;

/// A capsule's first bytes kept to read its header and declaration from: the header (with its eggs, 8.6 KB for a release key's three), the `kist` and `wants` sections, and the start of its code (the kernel's `kist_need` reads the same span; ferros_kist's own test holds the code's start under it).
pub const HEAD: usize = 1 << 16;

/// `http://host[:port]/path` split: (host, port, path). None for any other scheme, an empty host, a port that is not a number, or anything but printable ASCII.
pub fn split_url(url: &str) -> Option<(&str, u16, &str)> {
    if !url.bytes().all(|b| (0x21..0x7F).contains(&b)) {
        return None;
    }
    let rest = url.strip_prefix("http://")?;
    let slash = rest.find('/').unwrap_or(rest.len());
    let (authority, path) = rest.split_at(slash);
    let path = if path.is_empty() { "/" } else { path };
    let (host, port) = match authority.rfind(':') {
        Some(c) => (&authority[..c], authority[c + 1..].parse::<u16>().ok()?),
        None => (authority, 80),
    };
    if host.is_empty() || !host.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-') {
        return None;
    }
    Some((host, port, path))
}

/// How a response's body ends.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Body {
    /// `Content-Length`: this many bytes.
    Length(u64),
    /// `Transfer-Encoding: chunked`.
    Chunked,
    /// Neither: the body is everything until the server closes.
    Close,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Chunk {
    /// Reading a chunk's size line (hex digits, an extension after `;` ignored), its value so far, and whether the digits ended.
    Size(u64, bool),
    /// Inside a chunk's data, this many bytes left.
    Data(u64),
    /// The CRLF after a chunk's data: how many of its two bytes have come.
    DataEnd(u8),
    /// After the last chunk: the trailer's lines up to the empty one, the bytes of the current line.
    Trailer(u32),
}

/// A plain HTTP/1.1 response decoded as its bytes arrive.
pub struct Response {
    head: Vec<u8>,
    /// The status code, once the headers are in.
    pub status: u16,
    /// How the body ends, once the headers are in.
    pub body: Option<Body>,
    /// Body bytes passed on so far.
    pub got: u64,
    chunk: Chunk,
    /// The whole body has come.
    pub done: bool,
    /// The byte the request asked the body from (its `Range`), 0 for the whole.
    from: u64,
    /// `Content-Range`'s first byte, when the response had one that reads.
    range: Option<u64>,
    /// `Accept-Ranges: bytes`, or a 206: this host answers byte ranges, so a download of it that breaks can go on from where it stopped.
    pub ranges: bool,
}

impl Default for Response {
    fn default() -> Self {
        Self::new()
    }
}

impl Response {
    pub fn new() -> Response {
        Response { head: Vec::new(), status: 0, body: None, got: 0, chunk: Chunk::Size(0, false), done: false, from: 0, range: None, ranges: false }
    }

    /// The response to a request that asked the body from byte `from` on (`range_header`): a 206 is taken when it starts there, a 200 is the whole from byte 0 (`starts_at`).
    pub fn asking_from(from: u64) -> Response {
        Response { from, ..Response::new() }
    }

    /// The body's first byte in the whole, once the headers are in: the byte asked for a 206, 0 for a 200 (a host that took no notice of the range sends the whole, and its caller starts over).
    pub fn starts_at(&self) -> u64 {
        if self.status == 206 { self.from } else { 0 }
    }

    /// The whole's length when the body is by length: the body's and what came before it.
    pub fn whole(&self) -> Option<u64> {
        match self.body {
            Some(Body::Length(n)) => Some(self.starts_at() + n),
            _ => None,
        }
    }

    /// Whether the status, once the headers are in, is one whose body is taken: 200, or 206 for a range asked that starts at the byte asked. Anything else is the capsule missing there, or a range that is not the one asked.
    pub fn accepted(&self) -> Result<(), &'static str> {
        match self.status {
            200 => Ok(()),
            206 if self.from != 0 && self.range == Some(self.from) => Ok(()),
            206 => Err("a range that is not the one asked"),
            _ => Err("the server does not have it"),
        }
    }

    /// The headers' part of `input` taken, up to the empty line that ends them: how many bytes of `input` that was (all of it while they have not ended; 0 once they are in). The body's bytes after them are `feed`'s, so a caller that must look at the headers before any byte of the body is passed on (the stower's `head`: a 200 answering a range starts the capsule over) calls this first.
    pub fn feed_head(&mut self, input: &[u8]) -> Result<usize, &'static str> {
        if self.body.is_some() {
            return Ok(0);
        }
        // The headers end at the first empty line: each byte kept until the last four are CR LF CR LF.
        for (k, &b) in input.iter().enumerate() {
            if self.head.len() >= HEADERS_MAX {
                return Err("the response's headers run on");
            }
            self.head.push(b);
            if self.head.ends_with(b"\r\n\r\n") {
                self.headers()?;
                return Ok(k + 1);
            }
        }
        Ok(input.len())
    }

    /// The bytes that came, the body's passed to `out` as they are found. Err for headers that do not parse or run past `HEADERS_MAX`, a status that is not taken (`accepted`; `status` says which; no byte of the body is passed on), chunks that do not frame, more bytes than the length said, or an error from `out`.
    pub fn feed(&mut self, mut input: &[u8], out: &mut impl FnMut(&[u8]) -> Result<(), &'static str>) -> Result<(), &'static str> {
        let at = self.feed_head(input)?;
        input = &input[at..];
        if self.body.is_none() {
            return Ok(());
        }
        self.accepted()?;
        while !input.is_empty() {
            if self.done {
                return Err("bytes after the response's end");
            }
            match (self.body.unwrap(), self.chunk) {
                (Body::Length(n), _) => {
                    // WHY: the length is the server's; more bytes than it said is a broken response, never part of the capsule.
                    if input.len() as u64 > n - self.got {
                        return Err("more bytes than the response's length");
                    }
                    self.got += input.len() as u64;
                    out(input)?;
                    self.done = self.got == n;
                    input = &[];
                }
                (Body::Close, _) => {
                    self.got += input.len() as u64;
                    out(input)?;
                    input = &[];
                }
                (Body::Chunked, Chunk::Size(v, ended)) => {
                    let b = input[0];
                    input = &input[1..];
                    self.chunk = match b {
                        b'\n' if v == 0 => Chunk::Trailer(0),
                        b'\n' => Chunk::Data(v),
                        b'\r' | b';' => Chunk::Size(v, true),
                        _ if ended => Chunk::Size(v, true),
                        _ => {
                            let d = (b as char).to_digit(16).ok_or("a chunk size that is not hex")? as u64;
                            // WHY: a size past 2^60 is no chunk a server sends; the shift would lose its top digits.
                            if v >> 60 != 0 {
                                return Err("a chunk size too large");
                            }
                            Chunk::Size(v << 4 | d, false)
                        }
                    };
                }
                (Body::Chunked, Chunk::Data(left)) => {
                    // WHY: the chunk's size is the server's; what is left of it may be less than what came.
                    let n = (left as usize).min(input.len());
                    self.got += n as u64;
                    out(&input[..n])?;
                    input = &input[n..];
                    self.chunk = if left - n as u64 == 0 { Chunk::DataEnd(0) } else { Chunk::Data(left - n as u64) };
                }
                (Body::Chunked, Chunk::DataEnd(k)) => {
                    let b = input[0];
                    input = &input[1..];
                    self.chunk = match (k, b) {
                        (0, b'\r') => Chunk::DataEnd(1),
                        (0, b'\n') | (1, b'\n') => Chunk::Size(0, false),
                        _ => return Err("a chunk not followed by its line end"),
                    };
                }
                (Body::Chunked, Chunk::Trailer(line)) => {
                    let b = input[0];
                    input = &input[1..];
                    self.chunk = match b {
                        b'\n' if line == 0 => {
                            self.done = true;
                            Chunk::Trailer(0)
                        }
                        b'\n' => Chunk::Trailer(0),
                        b'\r' => Chunk::Trailer(line),
                        _ => Chunk::Trailer(line + 1),
                    };
                }
            }
        }
        Ok(())
    }

    /// The server closed the connection: Ok when the body is whole (or ends at the close), else Err.
    pub fn closed(&mut self) -> Result<(), &'static str> {
        match self.body {
            Some(Body::Close) if self.status == 200 => {
                self.done = true;
                Ok(())
            }
            _ if self.done => Ok(()),
            None => Err("the connection closed before the response's headers"),
            _ => Err("the connection closed before the response's end"),
        }
    }

    /// The status line and the two headers the body's end depends on.
    fn headers(&mut self) -> Result<(), &'static str> {
        let text = core::str::from_utf8(&self.head).map_err(|_| "headers that are not text")?;
        let mut lines = text.split("\r\n");
        let status = lines.next().ok_or("no status line")?;
        let mut words = status.split(' ');
        if !words.next().is_some_and(|v| v.starts_with("HTTP/1.")) {
            return Err("not an HTTP/1 response");
        }
        self.status = words.next().and_then(|c| c.parse::<u16>().ok()).ok_or("a status that is not a number")?;
        let (mut length, mut chunked) = (None, false);
        for l in lines {
            let Some((name, value)) = l.split_once(':') else { continue };
            let value = value.trim();
            if name.eq_ignore_ascii_case("content-length") {
                length = Some(value.parse::<u64>().map_err(|_| "a length that is not a number")?);
            } else if name.eq_ignore_ascii_case("transfer-encoding") {
                chunked = value.split(',').any(|v| v.trim().eq_ignore_ascii_case("chunked"));
            } else if name.eq_ignore_ascii_case("accept-ranges") {
                self.ranges = value.eq_ignore_ascii_case("bytes");
            } else if name.eq_ignore_ascii_case("content-range") {
                // `bytes first-last/whole` (RFC 9110 14.4): the first byte is all that is read; one that does not read leaves a 206 refused.
                self.range = value.strip_prefix("bytes ").and_then(|v| v.split('-').next()).and_then(|v| v.parse::<u64>().ok());
            }
        }
        self.ranges |= self.status == 206;
        // Chunked wins over a length (RFC 9112 6.3).
        self.body = Some(if chunked {
            Body::Chunked
        } else {
            match length {
                Some(n) => Body::Length(n),
                None => Body::Close,
            }
        });
        if self.body == Some(Body::Length(0)) {
            self.done = true;
        }
        Ok(())
    }
}

/// What a capsule's header says of its signature: the key in its header (`ke`), its eggs (`gm`, or a single Ed25519 `ge`), and where the signature's value lies in the file (start, length), the span its file hash reads as zeros.
#[derive(Clone, Debug, PartialEq)]
pub struct Head {
    pub signer: [u8; 32],
    pub eggs: Vec<Egg>,
    pub slot: (usize, usize),
}

/// The signature of a capsule from its first bytes, walking the header as vsf's `header_eggs` does (magic, version, compatibility, header length, the optional file length and creation time, the provenance hash, then the key and the signature): Err when the bytes are not a signed VSF file or end before the signature does.
pub fn head(bytes: &[u8]) -> Result<Head, &'static str> {
    if bytes.len() < 4 || &bytes[0..3] != "RÅ".as_bytes() || bytes[3] != b'<' {
        return Err("not a VSF file");
    }
    let mut p = 4;
    let next = |p: &mut usize| parse(bytes, p).map_err(|_| "a header that does not parse");
    for _ in 0..3 {
        next(&mut p)?;
    }
    for optional in [b'l', b'e'] {
        if bytes.get(p) == Some(&optional) {
            next(&mut p)?;
        }
    }
    if !matches!(next(&mut p)?, VsfType::hp(_)) {
        return Err("a header without its provenance hash");
    }
    if bytes.get(p) != Some(&b'k') {
        return Err("not signed: no key in its header");
    }
    let signer: [u8; 32] = match next(&mut p)? {
        VsfType::ke(k) => k.as_slice().try_into().map_err(|_| "a key that is not Ed25519")?,
        _ => return Err("not signed: no Ed25519 key in its header"),
    };
    if bytes.get(p) != Some(&b'g') {
        return Err("not signed: no signature in its header");
    }
    let (eggs, len) = match next(&mut p)? {
        VsfType::gm(b) => (vsf::eggs::eggs_from_bytes(&b)?, b.len()),
        VsfType::ge(b) => (alloc::vec![Egg { scheme: vsf::eggs::SCHEME_ED25519, sig: b.clone() }], b.len()),
        _ => return Err("not signed: no signature in its header"),
    };
    if eggs.iter().all(|e| e.sig.iter().all(|&b| b == 0)) {
        return Err("not signed: its signature is all zeros");
    }
    Ok(Head { signer, eggs, slot: (p - len, len) })
}

/// A capsule taken in as it streams: its first `HEAD` bytes kept, its address and its file hash kept as the bytes pass.
pub struct Intake {
    first: Vec<u8>,
    head: Option<Head>,
    address: blake3::Hasher,
    file: blake3::Hasher,
    len: u64,
}

/// A capsule taken in whole: its address (blake3), the hash its signature covers, its length, its signature, and its first bytes (its declaration and identity read from them: `declaration`, `identity`).
pub struct Taken {
    pub address: [u8; 32],
    pub file_hash: [u8; 32],
    pub len: u64,
    pub head: Head,
    pub first: Vec<u8>,
}

impl Default for Intake {
    fn default() -> Self {
        Self::new()
    }
}

impl Intake {
    pub fn new() -> Intake {
        Intake { first: Vec::with_capacity(HEAD), head: None, address: blake3::Hasher::new(), file: blake3::Hasher::new(), len: 0 }
    }

    /// The capsule's next bytes. Err as soon as its first bytes show it is not a signed capsule (the caller stops the download).
    pub fn update(&mut self, bytes: &[u8]) -> Result<(), &'static str> {
        self.address.update(bytes);
        self.len += bytes.len() as u64;
        if self.head.is_some() {
            self.file.update(bytes);
            return Ok(());
        }
        // WHY: only the first HEAD bytes are kept; the rest of this piece goes to the hash once the head is read.
        let n = (HEAD - self.first.len()).min(bytes.len());
        self.first.extend_from_slice(&bytes[..n]);
        if self.first.len() == HEAD {
            self.read_head()?;
            self.file.update(&bytes[n..]);
        }
        Ok(())
    }

    /// The first bytes held so far.
    pub fn first(&self) -> &[u8] {
        &self.first
    }

    /// What its code is (`native::kind`, the header's section names, as the kernel's `locate_code` reads them), once its first `HEAD` bytes are in; None before.
    /// So a fetch can stop at its first bytes on code this device will refuse (native code where it is not taken: docs/KISTS.md "Restoring on a production build"), rather than download a whole capsule of 50 to 90 MB to drop it at the kernel's check.
    pub fn code_kind(&self) -> Option<crate::native::Kind> {
        (self.first.len() == HEAD).then(|| crate::native::kind(&self.first))
    }

    /// The bytes taken so far.
    pub fn len(&self) -> u64 {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// The header read from the first bytes, and they hashed with the signature's value read as zeros.
    fn read_head(&mut self) -> Result<(), &'static str> {
        let h = head(&self.first)?;
        let (start, len) = h.slot;
        const ZEROS: [u8; 64] = [0; 64];
        self.file.update(&self.first[..start]);
        let mut left = len;
        while left > 0 {
            // WHY: a run of up to 64 zeros at a time; the slot is longer than the run (three eggs are 8.6 KB).
            let n = left.min(ZEROS.len());
            self.file.update(&ZEROS[..n]);
            left -= n;
        }
        self.file.update(&self.first[start + len..]);
        self.head = Some(h);
        Ok(())
    }

    /// Every byte has come: the capsule's address, file hash and header.
    pub fn finish(mut self) -> Result<Taken, &'static str> {
        if self.head.is_none() {
            self.read_head()?;
        }
        Ok(Taken { address: *self.address.finalize().as_bytes(), file_hash: *self.file.finalize().as_bytes(), len: self.len, head: self.head.unwrap(), first: self.first })
    }
}

/// How a connection that brought no whole response is told (payloads/kists net.rs `transfer`): None when it never opened, which is the network (no packet reached a server, or none came back) and no download at all; else `reason`, a transfer that broke.
/// The Pro, 2026-12-07: its cellular modem had stopped carrying packets, every connection waited out its 32 s without opening, and each restore ended "the download broke off" where "no network" was the truth.
pub fn ended(opened: bool, reason: &'static str) -> Option<&'static str> {
    if opened { Some(reason) } else { None }
}

/// The reasons a transfer broke that are the connection's (payloads/kists net.rs `transfer`, `Response::closed`), never the bytes' or the vault's: what came before is sound as far as it goes, so it is kept and the rest asked by range (`resume_from`).
pub fn broke_in_transit(reason: &str) -> bool {
    matches!(reason, "the connection was lost" | "the connection failed" | "the connection is gone" | "the server stopped sending" | "the connection closed before the response's end")
}

/// Where a fetch of `url` starts: the byte after the last one kept of a download of the same capsule that broke (`parked`: the URL it came from, the bytes kept, and whether that host said it answers ranges), else 0, the whole.
/// The same URL only: another source is asked for the whole, as its bytes are another file until the hash at the end says otherwise.
/// The owner's Pro, 2026-12-07: Kuaha's A#14175427 bytes were asked from byte 0 on every boot, its link good for a second or two each time, and never came.
pub fn resume_from(parked: Option<(&str, u64, bool)>, url: &str) -> u64 {
    match parked {
        Some((u, kept, true)) if u == url => kept,
        _ => 0,
    }
}

/// The request's `Range` line for the body from byte `from` on, into `out`: how many bytes it is. HTTP's own text (RFC 9110 14.1.2: `bytes=` and the first byte in decimal digits).
pub fn range_header(from: u64, out: &mut [u8; 40]) -> usize {
    const PRE: &[u8] = b"Range: bytes=";
    out[..PRE.len()].copy_from_slice(PRE);
    let mut k = PRE.len();
    // A u64 is 20 decimal digits at most: with the line's 13 bytes before and 3 after, 36 of the 40.
    let mut digits = [0u8; 20];
    let (mut v, mut n) = (from, 0);
    loop {
        digits[n] = b'0' + (v % 10) as u8;
        n += 1;
        v /= 10;
        if v == 0 {
            break;
        }
    }
    for d in digits[..n].iter().rev() {
        out[k] = *d;
        k += 1;
    }
    out[k..k + 3].copy_from_slice(b"-\r\n");
    k + 3
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use alloc::string::String;
    use alloc::vec;
    use fgtw::pq::FleetSigner;

    /// A connection that never opened is the network's failure, not a broken download; one that opened and then fell silent or failed keeps its reason.
    #[test]
    fn a_connection_never_opened_is_the_network() {
        assert_eq!(ended(false, "the server stopped sending"), None);
        assert_eq!(ended(false, "the connection failed"), None);
        assert_eq!(ended(true, "the server stopped sending"), Some("the server stopped sending"));
        assert_eq!(ended(true, "the connection failed"), Some("the connection failed"));
    }

    /// A download that broke goes on by range from the same URL when its host answers ranges, and from byte 0 anywhere else.
    #[test]
    fn a_broken_download_goes_on_from_the_same_url_only() {
        let url = "http://kists.fgtw.org/capsules/aa.vsf";
        assert_eq!(resume_from(None, url), 0);
        assert_eq!(resume_from(Some((url, 4096, true)), url), 4096);
        // A host that did not say it answers ranges: the whole again.
        assert_eq!(resume_from(Some((url, 4096, false)), url), 0);
        // Another source: the whole.
        assert_eq!(resume_from(Some(("http://holdmyoscilloscope.com/aa.vsf", 4096, true)), url), 0);
        // Only the connection's failures keep what came; the bytes' and the vault's do not.
        for r in ["the connection was lost", "the connection failed", "the connection is gone", "the server stopped sending", "the connection closed before the response's end"] {
            assert!(broke_in_transit(r));
        }
        for r in ["not a signed capsule", "native code", "the vault did not take a piece", "longer than the directory's size", "more bytes than the response's length", "a range that is not the one asked"] {
            assert!(!broke_in_transit(r));
        }
        let mut b = [0u8; 40];
        let n = range_header(14175427, &mut b);
        assert_eq!(&b[..n], b"Range: bytes=14175427-\r\n");
        let n = range_header(u64::MAX, &mut b);
        assert_eq!(&b[..n], b"Range: bytes=18446744073709551615-\r\n");
    }

    /// A capsule whose download broke part way and went on by range is the same capsule: the 206's body fed after the first part gives the address, the file hash and the eggs of the whole; a 200 answering the range is taken as the whole from its first byte; a 206 that starts anywhere but the byte asked is refused; and a byte changed in the part kept shows in the address at the end.
    #[test]
    fn a_range_resumes_to_the_same_capsule() {
        let key = fgtw::pq::SigningBundle::release(&[7u8; 32]);
        let cap = signed(200 << 10, &key);
        let address = *blake3::hash(&cap).as_bytes();
        let (_, _, file_hash) = vsf::verification::header_eggs(&cap).unwrap();
        let http = |status: &str, extra: &str, body: &[u8]| {
            let mut r = alloc::format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\n{extra}\r\n", body.len()).into_bytes();
            r.extend_from_slice(body);
            r
        };
        // Broken before and after the first HEAD bytes, and a byte short of the end.
        for cut in [1usize << 10, HEAD - 1, HEAD, HEAD + 5, 100 << 10, cap.len() - 1] {
            // The first connection: the whole asked, the host says it answers ranges, and the connection closes at `cut`.
            let first = http("200 OK", "Accept-Ranges: bytes\r\n", &cap);
            let mut intake = Intake::new();
            let mut resp = Response::new();
            let sent = first.len() - (cap.len() - cut);
            resp.feed(&first[..sent], &mut |b| intake.update(b)).unwrap();
            assert!(resp.ranges);
            assert_eq!((resp.starts_at(), resp.whole()), (0, Some(cap.len() as u64)));
            assert_eq!(resp.closed(), Err("the connection closed before the response's end"));
            assert_eq!(intake.len(), cut as u64);
            // The second: the rest by range, in pieces.
            let from = resume_from(Some(("u", intake.len(), resp.ranges)), "u");
            assert_eq!(from, cut as u64);
            let second = http("206 Partial Content", &alloc::format!("Content-Range: bytes {cut}-{}/{}\r\n", cap.len() - 1, cap.len()), &cap[cut..]);
            let mut resp = Response::asking_from(from);
            for piece in second.chunks(4093) {
                let at = resp.feed_head(piece).unwrap();
                resp.feed(&piece[at..], &mut |b| intake.update(b)).unwrap();
            }
            assert!(resp.done);
            assert_eq!((resp.starts_at(), resp.whole()), (cut as u64, Some(cap.len() as u64)));
            let t = intake.finish().unwrap();
            assert_eq!((t.address, t.file_hash, t.len), (address, file_hash, cap.len() as u64));
            assert!(fgtw::pq::verify_eggs(&t.head.eggs, &key.public(), &t.file_hash, fgtw::release::RELEASE_MASK));
        }
        // A host that takes no notice of the range answers 200 with the whole: it starts at byte 0, and the caller starts the capsule over.
        let whole = http("200 OK", "", &cap);
        let mut resp = Response::asking_from(4096);
        let at = resp.feed_head(&whole).unwrap();
        assert_eq!(resp.accepted(), Ok(()));
        assert_eq!(resp.starts_at(), 0);
        let mut intake = Intake::new();
        resp.feed(&whole[at..], &mut |b| intake.update(b)).unwrap();
        assert_eq!(intake.finish().unwrap().address, address);
        // A 206 from another byte than the one asked, one with no Content-Range, and one nobody asked for: refused, no byte of the body passed on.
        for (asked, extra) in [(4096u64, "Content-Range: bytes 4097-9/10\r\n"), (4096, ""), (0, "Content-Range: bytes 0-9/10\r\n")] {
            let mut resp = Response::asking_from(asked);
            let mut passed = 0;
            let r = resp.feed(&http("206 Partial Content", extra, b"0123456789"), &mut |b| {
                passed += b.len();
                Ok(())
            });
            assert_eq!(r, Err("a range that is not the one asked"));
            assert_eq!(passed, 0);
        }
        // The range past the file's end (416): missing, as any status but 200.
        let mut resp = Response::asking_from(1 << 30);
        assert_eq!(resp.feed(&http("416 Range Not Satisfiable", "", b""), &mut |_| Ok(())), Err("the server does not have it"));
        assert_eq!(resp.status, 416);
        // A byte of the part kept is not the file's (the file changed between the two connections): the whole's address at the end says so.
        let cut = 100 << 10;
        let mut intake = Intake::new();
        let mut bad = cap[..cut].to_vec();
        bad[cut - 7] ^= 1;
        intake.update(&bad).unwrap();
        intake.update(&cap[cut..]).unwrap();
        assert_ne!(intake.finish().unwrap().address, address);
    }

    #[test]
    fn urls_split() {
        assert_eq!(split_url("http://kists.fgtw.org/kists.vsf"), Some(("kists.fgtw.org", 80, "/kists.vsf")));
        assert_eq!(split_url("http://a.b:8080"), Some(("a.b", 8080, "/")));
        assert_eq!(split_url("https://kists.fgtw.org/x"), None);
        assert_eq!(split_url("http:///x"), None);
        assert_eq!(split_url("http://a b/x"), None);
        assert_eq!(split_url("http://a:x/"), None);
    }

    /// `bytes` fed in pieces of the sizes given in turn, the body gathered.
    fn run(resp: &[u8], sizes: &[usize]) -> (Result<(), &'static str>, Response, Vec<u8>) {
        let mut r = Response::new();
        let mut body = Vec::new();
        let mut at = 0;
        let mut k = 0;
        while at < resp.len() {
            let n = sizes[k % sizes.len()].min(resp.len() - at);
            k += 1;
            if let Err(e) = r.feed(&resp[at..at + n], &mut |b| {
                body.extend_from_slice(b);
                Ok(())
            }) {
                return (Err(e), r, body);
            }
            at += n;
        }
        let end = if r.done { Ok(()) } else { r.closed() };
        (end, r, body)
    }

    #[test]
    fn a_length_body_in_any_pieces() {
        let resp = b"HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\ncontent-length: 11\r\nConnection: close\r\n\r\nhello world";
        for sizes in [&[1usize][..], &[3, 7], &[200]] {
            let (end, r, body) = run(resp, sizes);
            assert_eq!(end, Ok(()));
            assert_eq!(r.body, Some(Body::Length(11)));
            assert_eq!(body, b"hello world");
        }
        // Past the length is refused.
        let (end, _, _) = run(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nabc", &[64]);
        assert!(end.is_err());
        // Short of it, the close is an error.
        let (end, _, _) = run(b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nabc", &[64]);
        assert!(end.is_err());
    }

    #[test]
    fn a_chunked_body_and_a_closed_one() {
        let resp = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5;x=y\r\nhello\r\n6\r\n world\r\n0\r\nX-Trailer: 1\r\n\r\n";
        for sizes in [&[1usize][..], &[2, 5, 11], &[512]] {
            let (end, r, body) = run(resp, sizes);
            assert_eq!(end, Ok(()));
            assert!(r.done);
            assert_eq!(body, b"hello world");
        }
        let (end, _, body) = run(b"HTTP/1.0 200 OK\r\n\r\nall of it", &[4]);
        assert_eq!(end, Ok(()));
        assert_eq!(body, b"all of it");
    }

    #[test]
    fn anything_but_200_is_missing_and_its_body_is_not_read() {
        let (end, r, body) = run(b"HTTP/1.1 404 Not Found\r\nContent-Length: 9\r\n\r\nnot found", &[7]);
        assert!(end.is_err());
        assert_eq!(r.status, 404);
        assert!(body.is_empty());
        let (end, _, _) = run(b"SSH-2.0\r\n\r\n", &[64]);
        assert!(end.is_err());
    }

    /// A capsule signed with every egg of a release-style bundle (a test key), its code `code` bytes long.
    fn signed(code: usize, key: &fgtw::pq::SigningBundle) -> Vec<u8> {
        signed_as("aarch64", code, key)
    }

    /// `signed`, its code in section `section` (`aarch64` native, `masked` masked).
    fn signed_as(section: &str, code: usize, key: &fgtw::pq::SigningBundle) -> Vec<u8> {
        let d = crate::Decl { name: String::from("Test"), wants: vec![(0, String::from("to draw"))], marks: alloc::vec::Vec::new() };
        let (k, w) = crate::declaration_sections(&d, Some([5; 32]));
        let mut c = vsf::file_format::VsfSection::new(section);
        c.add_field("code", VsfType::v(b'b', (0..code).map(|i| (i * 7 + i / 251) as u8).collect()));
        let ed = key.keypair().public.to_bytes();
        let unsigned = vsf::VsfBuilder::new()
            .creation_time_oscillations(1)
            .add_section_direct(k)
            .add_section_direct(w.unwrap())
            .add_section_direct(c)
            .signed_only_eggs(VsfType::ke(ed.to_vec()), &fgtw::pq::reserve_eggs(key.public().mask()))
            .build()
            .unwrap();
        fgtw::release::sign_release(unsigned, key).unwrap()
    }

    #[test]
    fn a_capsule_streams_to_the_hashes_vsf_and_fgtw_check() {
        let key = fgtw::pq::SigningBundle::release(&[7u8; 32]);
        let ed = key.keypair().public.to_bytes();
        let cap = signed(200 << 10, &key);
        assert!(fgtw::release::verify_signed_by(&cap, &ed, &key.public()).is_ok());
        let (signer, eggs, file_hash) = vsf::verification::header_eggs(&cap).unwrap();
        for piece in [1usize << 12, 1 << 16, (1 << 16) + 3, 1 << 20] {
            let mut i = Intake::new();
            for c in cap.chunks(piece) {
                i.update(c).unwrap();
            }
            let t = i.finish().unwrap();
            assert_eq!(t.address, *blake3::hash(&cap).as_bytes());
            assert_eq!(t.file_hash, file_hash);
            assert_eq!(t.len, cap.len() as u64);
            assert_eq!(t.head.signer, signer);
            assert_eq!(t.head.eggs, eggs);
            assert!(fgtw::pq::verify_eggs(&t.head.eggs, &key.public(), &t.file_hash, fgtw::release::RELEASE_MASK));
            // The declaration and identity read from the first bytes alone.
            assert_eq!(crate::declaration(&t.first).unwrap().name, "Test");
            assert_eq!(crate::identity(&t.first).unwrap(), (ed, [5; 32]));
        }
        // A byte of its code changed: the address and the file hash move, and the eggs no longer verify.
        let mut bad = cap.clone();
        let at = bad.len() - 100;
        bad[at] ^= 1;
        let mut i = Intake::new();
        i.update(&bad).unwrap();
        let t = i.finish().unwrap();
        assert_ne!(t.address, *blake3::hash(&cap).as_bytes());
        assert!(!fgtw::pq::verify_eggs(&t.head.eggs, &key.public(), &t.file_hash, fgtw::release::RELEASE_MASK));
        // A capsule shorter than HEAD is read whole at the end.
        let small = signed(1 << 10, &key);
        let mut i = Intake::new();
        i.update(&small).unwrap();
        let t = i.finish().unwrap();
        assert_eq!(t.file_hash, vsf::verification::header_eggs(&small).unwrap().2);
        // Bytes that are not a signed capsule are refused once their head is in.
        let mut i = Intake::new();
        assert!(i.update(&vec![0u8; HEAD]).is_err());
    }

    /// What a capsule's code is, read once its first `HEAD` bytes are in and not before (the stower stops a fetch there on code it will refuse: docs/KISTS.md "Restoring on a production build"), whatever pieces the bytes come in; the same as the whole capsule's kind.
    #[test]
    fn the_code_kind_reads_from_the_first_bytes() {
        let key = fgtw::pq::SigningBundle::release(&[7u8; 32]);
        for (section, want) in [("aarch64", crate::native::Kind::Native), ("masked", crate::native::Kind::Masked)] {
            let cap = signed_as(section, 200 << 10, &key);
            assert_eq!(crate::native::kind(&cap), want);
            for piece in [1usize << 12, (1 << 16) - 1, 1 << 16, (1 << 16) + 3, 1 << 20] {
                let mut i = Intake::new();
                let mut seen = None;
                for c in cap.chunks(piece) {
                    i.update(c).unwrap();
                    if seen.is_none() {
                        seen = i.code_kind().map(|k| (k, i.len()));
                    }
                }
                let (k, at) = seen.unwrap();
                assert_eq!(k, want);
                // Known at the first piece that brings the HEAD-th byte, never before it.
                assert!(at >= HEAD as u64 && at < (HEAD + piece) as u64);
            }
        }
        // Short of HEAD bytes: not known yet.
        let mut i = Intake::new();
        i.update(&signed(1 << 10, &key)).unwrap();
        assert_eq!(i.code_kind(), None);
    }
}
