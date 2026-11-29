//! An APK's AndroidManifest.xml, which aapt compiles to Android's binary XML (AOSP's ResourceTypes.h: chunks of a type, a header size and a size; a string pool; a resource map; start and end elements with their attributes), read for the launch path alone: the package, the application class, the content providers and the launcher activities (docs/APK.md "Keep").
//! Every offset, size, count and index is the file's claim, untrusted: each is checked against the bytes before it is read, and a malformed file is refused with the reason, never patched over.

const XML: u16 = 0x0003;
const STRING_POOL: u16 = 0x0001;
const RESOURCE_MAP: u16 = 0x0180;
const START_ELEMENT: u16 = 0x0102;
const END_ELEMENT: u16 = 0x0103;
/// The string pool's flag for UTF-8 strings (else UTF-16).
const UTF8: u32 = 1 << 8;
/// No string (an attribute's raw value, a namespace).
const NONE: u32 = u32::MAX;
/// A typed value that is a string: its data a string pool index.
const TYPE_STRING: u8 = 0x03;
/// The framework's attribute resource ids, by which aapt may name an attribute whose name string it left empty: android:name, android:targetActivity.
const ATTR_NAME: u32 = 0x0101_0003;
const ATTR_TARGET_ACTIVITY: u32 = 0x0101_0202;

/// What starts the app: its package, its application class (android:name on application, made full), and each launcher (an activity, or an activity-alias with its target, whose intent-filter has the MAIN action and the LAUNCHER category).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Launch {
    pub package: String,
    pub application: Option<String>,
    /// (the activity or alias, the alias's target activity).
    pub launchers: Vec<(String, Option<String>)>,
    /// The content providers' classes in the manifest's order, which the platform makes between the application's `attachBaseContext` and its `onCreate`.
    pub providers: Vec<String>,
}

/// A bounds-checked little-endian reader: every read past the end is a refusal naming where it stopped.
struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn slice(&self, at: usize, len: usize) -> Result<&'a [u8], String> {
        // WHY: `at` and `len` are the file's own offsets and sizes (untrusted); a range past the end is a malformed file.
        at.checked_add(len).and_then(|e| self.0.get(at..e)).ok_or_else(|| format!("the manifest's binary XML: {len} bytes at G#{at:X} run past its end (G#{:X})", self.0.len()))
    }
    fn u16(&self, at: usize) -> Result<u16, String> {
        let s = self.slice(at, 2)?;
        Ok(u16::from_le_bytes([s[0], s[1]]))
    }
    fn u32(&self, at: usize) -> Result<u32, String> {
        let s = self.slice(at, 4)?;
        Ok(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
    }
}

/// The string pool at `at`: every string, decoded.
fn strings(r: &Reader, at: usize) -> Result<Vec<String>, String> {
    let header = r.u16(at + 2)? as usize;
    let count = r.u32(at + 8)? as usize;
    let flags = r.u32(at + 16)?;
    let start = at + r.u32(at + 20)? as usize;
    // The offsets table is the file's claim: its whole extent is checked before the strings are read.
    r.slice(at + header, count.checked_mul(4).ok_or("the manifest's string pool: its count overflows")?)?;
    let mut out = Vec::with_capacity(count);
    for k in 0..count {
        let p = start.checked_add(r.u32(at + header + 4 * k)? as usize).ok_or("the manifest's string pool: an offset overflows")?;
        out.push(if flags & UTF8 != 0 { utf8(r, p)? } else { utf16(r, p)? });
    }
    Ok(out)
}

/// A UTF-8 string of the pool: its UTF-16 length and its byte length (each one byte, or two with the first's top bit set), then the bytes.
fn utf8(r: &Reader, mut p: usize) -> Result<String, String> {
    let len = |p: &mut usize| -> Result<usize, String> {
        let a = r.slice(*p, 1)?[0] as usize;
        *p += 1;
        if a & 0x80 == 0 {
            return Ok(a);
        }
        let b = r.slice(*p, 1)?[0] as usize;
        *p += 1;
        Ok(((a & 0x7F) << 8) | b)
    };
    len(&mut p)?;
    let n = len(&mut p)?;
    Ok(String::from_utf8_lossy(r.slice(p, n)?).into_owned())
}

/// A UTF-16 string of the pool: its length in units (one u16, or two with the first's top bit set), then the units.
fn utf16(r: &Reader, mut p: usize) -> Result<String, String> {
    let a = r.u16(p)? as usize;
    p += 2;
    let n = if a & 0x8000 != 0 {
        let b = r.u16(p)? as usize;
        p += 2;
        ((a & 0x7FFF) << 16) | b
    } else {
        a
    };
    let bytes = r.slice(p, n.checked_mul(2).ok_or("the manifest's string pool: a length overflows")?)?;
    let units: Vec<u16> = bytes.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    Ok(String::from_utf16_lossy(&units))
}

/// A class name as the manifest gives it, made full: `.Foo` and `Foo` under the package, `a.b.Foo` as it stands.
fn full(package: &str, name: &str) -> String {
    if let Some(rest) = name.strip_prefix('.') {
        format!("{package}.{rest}")
    } else if name.contains('.') {
        name.to_string()
    } else {
        format!("{package}.{name}")
    }
}

/// The launch path of an APK's AndroidManifest.xml.
pub fn launch(bytes: &[u8]) -> Result<Launch, String> {
    let r = Reader(bytes);
    if r.u16(0)? != XML {
        return Err("the manifest is not binary XML (its first chunk is not an XML chunk)".into());
    }
    // WHY the cut: the XML chunk's size is the file's claim; the walk stops at whichever ends first, its end or the file's (each read is checked anyway).
    let total = (r.u32(4)? as usize).min(bytes.len());
    let mut at = r.u16(2)? as usize;
    let mut pool: Vec<String> = vec![];
    let mut ids: Vec<u32> = vec![];
    let mut out = Launch::default();
    // The open elements' names, and per open activity its name, target and whether its intent-filter says MAIN and LAUNCHER.
    let mut open: Vec<String> = vec![];
    let mut activity: Option<(String, Option<String>)> = None;
    let (mut main, mut launcher) = (false, false);
    while at + 8 <= total {
        let kind = r.u16(at)?;
        let size = r.u32(at + 4)? as usize;
        // WHY: a chunk's size is the file's claim; one under a chunk header would never advance the walk.
        if size < 8 {
            return Err(format!("the manifest's binary XML: a chunk of {size} bytes at G#{at:X}"));
        }
        match kind {
            STRING_POOL => pool = strings(&r, at)?,
            RESOURCE_MAP => {
                let header = r.u16(at + 2)? as usize;
                // WHY the saturating subtract: a malformed map's header may claim more than its chunk; that map has no ids, never an underflow.
                ids = (0..(size.saturating_sub(header)) / 4).map(|k| r.u32(at + header + 4 * k)).collect::<Result<_, _>>()?;
            }
            START_ELEMENT => {
                let header = r.u16(at + 2)? as usize;
                let ext = at + header;
                let name = string(&pool, r.u32(ext + 4)?);
                let (start, step, count) = (r.u16(ext + 8)? as usize, r.u16(ext + 10)? as usize, r.u16(ext + 12)? as usize);
                // Each attribute: its namespace, its name (a string, and its resource id where the map has one), its raw value, its typed value.
                let mut attr = |want_name: &str, want_id: u32| -> Result<Option<String>, String> {
                    for k in 0..count {
                        let a = ext + start + k * step;
                        let n = r.u32(a + 4)?;
                        let hit = string(&pool, n) == want_name || ids.get(n as usize) == Some(&want_id);
                        if !hit {
                            continue;
                        }
                        let raw = r.u32(a + 8)?;
                        if raw != NONE {
                            return Ok(Some(string(&pool, raw)));
                        }
                        if r.slice(a + 15, 1)?[0] == TYPE_STRING {
                            return Ok(Some(string(&pool, r.u32(a + 16)?)));
                        }
                    }
                    Ok(None)
                };
                match name.as_str() {
                    "manifest" => out.package = attr("package", 0)?.unwrap_or_default(),
                    "application" => out.application = attr("name", ATTR_NAME)?.map(|n| full(&out.package, &n)),
                    "activity" | "activity-alias" => {
                        let n = attr("name", ATTR_NAME)?.map(|n| full(&out.package, &n)).unwrap_or_default();
                        let t = if name == "activity-alias" { attr("targetActivity", ATTR_TARGET_ACTIVITY)?.map(|t| full(&out.package, &t)) } else { None };
                        activity = Some((n, t));
                        (main, launcher) = (false, false);
                    }
                    "provider" => {
                        if let Some(n) = attr("name", ATTR_NAME)? {
                            out.providers.push(full(&out.package, &n));
                        }
                    }
                    "intent-filter" => (main, launcher) = (false, false),
                    "action" if attr("name", ATTR_NAME)?.as_deref() == Some("android.intent.action.MAIN") => main = true,
                    "category" if attr("name", ATTR_NAME)?.as_deref() == Some("android.intent.category.LAUNCHER") => launcher = true,
                    _ => {}
                }
                open.push(name);
            }
            END_ELEMENT => {
                if let Some(name) = open.pop() {
                    match name.as_str() {
                        "intent-filter" if main && launcher => {
                            if let Some(a) = &activity {
                                if !out.launchers.contains(a) {
                                    out.launchers.push(a.clone());
                                }
                            }
                        }
                        "activity" | "activity-alias" => activity = None,
                        _ => {}
                    }
                }
            }
            _ => {}
        }
        at += size;
    }
    Ok(out)
}

/// A pool string by index; an index past the pool (or none) is the empty string, which matches no name the walk looks for.
fn string(pool: &[String], k: u32) -> String {
    pool.get(k as usize).cloned().unwrap_or_default()
}
