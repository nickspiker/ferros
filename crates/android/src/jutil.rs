//! java.lang's and java.util's members every library on Keep's path leans on: `String.format` (Java's conversions and flags, the US locale's), `String.split` (a literal pattern and the common simple ones; any other regular expression refused, named), char arrays, `Arrays`' sorts, fills, equality, hashes and strings, sorting with a comparator, `BitSet`, `AtomicReferenceArray`, java.util.logging to the console, android.text's `TextUtils`, `SecureRandom` from the entropy grant, `AccessController`, `ClassLoader`, `LockSupport` and `Semaphore` on one thread.

use crate::object::{self, set_word, word};
use crate::{Ret, abi, jlang, jstring};
use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec::Vec;

/// The thrown word for null where Java throws NullPointerException.
fn npe() -> Ret {
    Ret::throw(object::throw(abi::NULL_POINTER))
}

/// A Rust string of a Java string's text (null as "null").
unsafe fn text(s: i64) -> String {
    if s == 0 { String::from("null") } else { unsafe { jstring::to_rust(s) } }
}

/// A box's class name and its value word, for `format`'s conversions.
unsafe fn boxed(obj: i64) -> (String, i64) {
    let name = unsafe { jstring::to_rust(object::class_name(object::class_of(obj))) };
    (name, unsafe { word(obj, 0) })
}

/// A box's number as an integer (Integer, Long, Short, Byte, Character), or None.
unsafe fn integer_of(obj: i64) -> Option<i64> {
    let (name, v) = unsafe { boxed(obj) };
    matches!(name.as_str(), "java.lang.Integer" | "java.lang.Long" | "java.lang.Short" | "java.lang.Byte" | "java.lang.Character").then_some(v)
}

/// A box's number as a double (Double, Float, or an integer box), or None.
unsafe fn double_of(obj: i64) -> Option<f64> {
    let (name, v) = unsafe { boxed(obj) };
    match name.as_str() {
        "java.lang.Double" => Some(f64::from_bits(v as u64)),
        "java.lang.Float" => Some(f64::from(f32::from_bits(v as u32))),
        _ => unsafe { integer_of(obj) }.map(|i| i as f64),
    }
}

/// Digits grouped by threes with commas (the US locale's grouping).
fn group(digits: &str) -> String {
    let mut out = String::new();
    for (k, c) in digits.chars().enumerate() {
        if k > 0 && (digits.len() - k) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// Java's `Formatter` over `fmt` and the arguments (the US locale): the text, or the exception's class name and message.
pub unsafe fn format(fmt: &str, args: &[i64]) -> Result<String, (&'static str, String)> {
    let mut out = String::new();
    let mut chars = fmt.chars().peekable();
    let mut next = 0usize;
    while let Some(c) = chars.next() {
        if c != '%' {
            out.push(c);
            continue;
        }
        // %[index$][flags][width][.precision]conversion
        let mut spec = String::new();
        let conv = loop {
            match chars.next() {
                Some(x) if x.is_ascii_alphabetic() || x == '%' => break x,
                Some(x) => spec.push(x),
                None => return Err(("java.util.UnknownFormatConversionException", String::from("%"))),
            }
        };
        let (index, rest) = match spec.find('$') {
            Some(k) => (spec[..k].parse::<usize>().ok().map(|i| i.saturating_sub(1)), &spec[k + 1..]),
            None => (None, spec.as_str()),
        };
        let flags: String = rest.chars().take_while(|c| "-#+ 0,(".contains(*c)).collect();
        let rest = &rest[flags.len()..];
        let (width, precision) = match rest.split_once('.') {
            Some((w, p)) => (w.parse::<usize>().ok(), p.parse::<usize>().ok()),
            None => (rest.parse::<usize>().ok(), None),
        };
        let mut arg = || -> Option<i64> {
            let k = index.unwrap_or_else(|| {
                let k = next;
                next += 1;
                k
            });
            args.get(k).copied()
        };
        let body = match conv {
            '%' => String::from("%"),
            'n' => String::from("\n"),
            's' | 'S' => {
                let a = arg().ok_or(("java.util.MissingFormatArgumentException", alloc::format!("%{conv}")))?;
                let r = unsafe { jstring::value_of_object(a) };
                let mut t = if r.thrown != 0 { String::from("?") } else { unsafe { jstring::to_rust(r.value) } };
                if let Some(p) = precision {
                    t = t.chars().take(p).collect();
                }
                if conv == 'S' { t.to_uppercase() } else { t }
            }
            'b' | 'B' => {
                // Null is false, a Boolean its value, anything else true (Java's %b).
                let a = arg().unwrap_or(0);
                let v = a != 0 && {
                    let (name, val) = unsafe { boxed(a) };
                    name != "java.lang.Boolean" || val != 0
                };
                let t = String::from(if v { "true" } else { "false" });
                if conv == 'B' { t.to_uppercase() } else { t }
            }
            'c' | 'C' => {
                let a = arg().ok_or(("java.util.MissingFormatArgumentException", String::from("%c")))?;
                let v = if a == 0 { None } else { unsafe { integer_of(a) } };
                match v.and_then(|v| char::from_u32(v as u32)) {
                    Some(ch) => String::from(ch),
                    None => String::from("null"),
                }
            }
            'd' | 'x' | 'X' | 'o' => {
                let a = arg().ok_or(("java.util.MissingFormatArgumentException", alloc::format!("%{conv}")))?;
                if a == 0 {
                    String::from("null")
                } else {
                    let (name, _) = unsafe { boxed(a) };
                    let v = unsafe { integer_of(a) }.ok_or(("java.util.IllegalFormatConversionException", alloc::format!("{conv} != {name}")))?;
                    // An int's hex and octal are of its 32 bits, a long's of its 64.
                    let bits32 = name != "java.lang.Long";
                    let s = match conv {
                        'd' => {
                            let digits = alloc::format!("{}", v.unsigned_abs());
                            let digits = if flags.contains(',') { group(&digits) } else { digits };
                            let sign = if v < 0 { "-" } else if flags.contains('+') { "+" } else if flags.contains(' ') { " " } else { "" };
                            alloc::format!("{sign}{digits}")
                        }
                        'x' | 'X' => {
                            let h = if bits32 { alloc::format!("{:x}", v as u32) } else { alloc::format!("{:x}", v as u64) };
                            let h = if flags.contains('#') { alloc::format!("0x{h}") } else { h };
                            if conv == 'X' { h.to_uppercase() } else { h }
                        }
                        _ => {
                            if bits32 { alloc::format!("{:o}", v as u32) } else { alloc::format!("{:o}", v as u64) }
                        }
                    };
                    s
                }
            }
            'f' | 'e' | 'E' | 'g' | 'G' => {
                let a = arg().ok_or(("java.util.MissingFormatArgumentException", alloc::format!("%{conv}")))?;
                if a == 0 {
                    String::from("null")
                } else {
                    let v = unsafe { double_of(a) }.ok_or(("java.util.IllegalFormatConversionException", alloc::format!("{conv} != {}", unsafe { boxed(a) }.0)))?;
                    let p = precision.unwrap_or(6);
                    let s = match conv {
                        'f' => {
                            let s = alloc::format!("{:.*}", p, v.abs());
                            let s = if flags.contains(',') {
                                let (i, f) = s.split_once('.').map_or((s.as_str(), None), |(i, f)| (i, Some(f)));
                                match f {
                                    Some(f) => alloc::format!("{}.{f}", group(i)),
                                    None => group(i),
                                }
                            } else {
                                s
                            };
                            let sign = if v.is_sign_negative() && v != 0. { "-" } else if flags.contains('+') { "+" } else { "" };
                            alloc::format!("{sign}{s}")
                        }
                        'e' | 'E' => {
                            let s = alloc::format!("{:.*e}", p, v);
                            // Java writes the exponent signed and with at least two digits: 1.5e3 is 1.500000e+03.
                            let (m, e) = s.split_once('e').unwrap_or((&s, "0"));
                            let n: i32 = e.parse().unwrap_or(0);
                            let s = alloc::format!("{m}e{}{:02}", if n < 0 { '-' } else { '+' }, n.unsigned_abs());
                            if conv == 'E' { s.to_uppercase() } else { s }
                        }
                        _ => jstring::java_double(v, false),
                    };
                    s
                }
            }
            'h' | 'H' => {
                let a = arg().unwrap_or(0);
                if a == 0 {
                    String::from("null")
                } else {
                    let h = unsafe { jlang::object_hash_dispatch(a) }.value as u32;
                    let s = alloc::format!("{h:x}");
                    if conv == 'H' { s.to_uppercase() } else { s }
                }
            }
            other => return Err(("java.util.UnknownFormatConversionException", alloc::format!("Conversion = '{other}'"))),
        };
        // The width: padded on the left (on the right with '-'), with zeros after the sign with '0'.
        let n = body.chars().count();
        match width {
            Some(w) if w > n => {
                let pad = w - n;
                if flags.contains('-') {
                    out.push_str(&body);
                    out.extend(core::iter::repeat_n(' ', pad));
                } else if flags.contains('0') && "dxXofeE".contains(conv) {
                    let (sign, digits) = if body.starts_with(['-', '+', ' ']) { body.split_at(1) } else { ("", body.as_str()) };
                    out.push_str(sign);
                    out.extend(core::iter::repeat_n('0', pad));
                    out.push_str(digits);
                } else {
                    out.extend(core::iter::repeat_n(' ', pad));
                    out.push_str(&body);
                }
            }
            _ => out.push_str(&body),
        }
    }
    Ok(out)
}

/// An Object[]'s elements.
unsafe fn object_array(a: i64) -> Vec<i64> {
    if a == 0 {
        return Vec::new();
    }
    let n = unsafe { word(a, 0) } as usize;
    (0..n).map(|k| unsafe { word(a, 1 + k) }).collect()
}

/// `String.format(Ljava/lang/String;[Ljava/lang/Object;)…` and `format(Ljava/util/Locale;Ljava/lang/String;[Ljava/lang/Object;)…` (every locale formats as the US one: said).
pub unsafe fn string_format(fmt: i64, args: i64) -> Ret {
    if fmt == 0 {
        return npe();
    }
    match unsafe { format(&jstring::to_rust(fmt), &object_array(args)) } {
        Ok(s) => Ret::of(jstring::from_str(&s)),
        Err((class, m)) => Ret::throw(object::throw_named(class, jstring::from_str(&m))),
    }
}
pub unsafe fn string_format_locale(_locale: i64, fmt: i64, args: i64) -> Ret {
    unsafe { string_format(fmt, args) }
}

/// What `split` matches: a literal text, or runs of white space.
enum Splitter {
    Literal(Vec<u16>),
    Space { at_least_one: bool },
}

/// A regular expression `split` takes: a literal (no metacharacter), one escaped metacharacter, `\s`, `\s+`; None for any other.
fn splitter(re: &str) -> Option<Splitter> {
    const META: &str = ".$|()[]{}^?*+\\";
    if !re.chars().any(|c| META.contains(c)) {
        return Some(Splitter::Literal(re.encode_utf16().collect()));
    }
    let b: Vec<char> = re.chars().collect();
    if b.len() == 2 && b[0] == '\\' && META.contains(b[1]) {
        return Some(Splitter::Literal(alloc::vec![b[1] as u16]));
    }
    match re {
        "\\s" => Some(Splitter::Space { at_least_one: false }),
        "\\s+" => Some(Splitter::Space { at_least_one: true }),
        _ => None,
    }
}

/// `String.split(Ljava/lang/String;)[Ljava/lang/String;`: Java's split with a limit of 0 (the trailing empty strings removed); a pattern `splitter` does not take refused with UnsupportedOperationException naming it.
pub unsafe fn string_split(this: i64, re: i64) -> Ret {
    if re == 0 {
        return npe();
    }
    let pattern = unsafe { jstring::to_rust(re) };
    let Some(sp) = splitter(&pattern) else {
        return Ret::throw(object::throw_named("java.lang.UnsupportedOperationException", jstring::from_str(&alloc::format!("split by the regular expression {pattern:?} (ferros's library takes a literal and \\\\s)"))));
    };
    let u = unsafe { jstring::units(this) };
    let mut parts: Vec<&[u16]> = Vec::new();
    let mut start = 0;
    let mut k = 0;
    while k < u.len() {
        let m = match &sp {
            Splitter::Literal(l) if !l.is_empty() && u[k..].starts_with(l) => l.len(),
            // `\s` is one white space character a match, `\s+` the whole run.
            Splitter::Space { at_least_one } => {
                let n = u[k..].iter().take_while(|&&c| c == 32 || (9..=13).contains(&c)).count();
                if *at_least_one { n } else { n.min(1) }
            }
            _ => 0,
        };
        if m > 0 {
            parts.push(&u[start..k]);
            k += m;
            start = k;
        } else {
            k += 1;
        }
    }
    parts.push(&u[start..]);
    // Java's limit 0: the trailing empty strings go, and an empty string splits to itself.
    if u.is_empty() {
        parts = alloc::vec![&u[0..0]];
    } else {
        while parts.len() > 1 && parts.last().is_some_and(|p| p.is_empty()) {
            parts.pop();
        }
    }
    let a = object::new_array(object::id_named("[Ljava.lang.String;"), parts.len(), 8);
    for (k, p) in parts.into_iter().enumerate() {
        unsafe { set_word(a, 1 + k, jstring::new(p)) };
    }
    Ret::of(a)
}

/// `String.toCharArray()[C`, `getChars(II[CI)V`, `String.valueOf([C)…`, `Character.toString(C)…`.
pub unsafe fn to_char_array(this: i64) -> Ret {
    let u = unsafe { jstring::units(this) };
    let a = object::new_array(object::id_named("[C"), u.len(), 2);
    unsafe { core::ptr::copy_nonoverlapping(u.as_ptr(), (a as *mut u8).add(16) as *mut u16, u.len()) };
    Ret::of(a)
}
/// WHY the range test: the four ints are the app's; Java throws for a range outside either the string or the array.
pub unsafe fn get_chars(this: i64, begin: i64, end: i64, dst: i64, at: i64) -> i64 {
    if dst == 0 {
        return object::throw(abi::NULL_POINTER);
    }
    let u = unsafe { jstring::units(this) };
    let n = unsafe { word(dst, 0) };
    if begin < 0 || end < begin || end as usize > u.len() || at < 0 || at + (end - begin) > n {
        return object::throw_named("java.lang.StringIndexOutOfBoundsException", 0);
    }
    unsafe { core::ptr::copy_nonoverlapping(u.as_ptr().add(begin as usize), (dst as *mut u8).add(16 + 2 * at as usize) as *mut u16, (end - begin) as usize) };
    0
}
pub unsafe fn value_of_chars(chars: i64) -> Ret {
    unsafe { jstring::new_from_chars(chars) }
}
pub fn char_to_string(c: i64) -> Ret {
    jstring::value_of_char(c)
}

/// A primitive array's elements of `size` bytes as i64 (sign-extended as their kind holds them: chars as u16).
unsafe fn prim(a: i64, size: usize) -> Vec<i64> {
    let n = unsafe { word(a, 0) } as usize;
    let p = unsafe { (a as *const u8).add(16) };
    (0..n)
        .map(|k| unsafe {
            match size {
                1 => i64::from(*(p.add(k) as *const i8)),
                2 => i64::from(*(p.add(2 * k) as *const u16)),
                4 => i64::from(*(p.add(4 * k) as *const i32)),
                _ => *(p.add(8 * k) as *const i64),
            }
        })
        .collect()
}
unsafe fn put_prim(a: i64, size: usize, vals: &[i64]) {
    let p = unsafe { (a as *mut u8).add(16) };
    for (k, &v) in vals.iter().enumerate() {
        unsafe {
            match size {
                1 => *(p.add(k) as *mut i8) = v as i8,
                2 => *(p.add(2 * k) as *mut u16) = v as u16,
                4 => *(p.add(4 * k) as *mut i32) = v as i32,
                _ => *(p.add(8 * k) as *mut i64) = v,
            }
        }
    }
}
/// `Arrays.sort([I)V`, `sort([C)V`, `sort([J)V`, `sort([B)V`: ascending (chars unsigned, as Java's).
pub unsafe fn sort_ints(a: i64) -> i64 {
    unsafe { sort_prim(a, 4) }
}
pub unsafe fn sort_chars(a: i64) -> i64 {
    unsafe { sort_prim(a, 2) }
}
pub unsafe fn sort_longs(a: i64) -> i64 {
    unsafe { sort_prim(a, 8) }
}
pub unsafe fn sort_bytes(a: i64) -> i64 {
    unsafe { sort_prim(a, 1) }
}
unsafe fn sort_prim(a: i64, size: usize) -> i64 {
    if a == 0 {
        return object::throw(abi::NULL_POINTER);
    }
    let mut v = unsafe { prim(a, size) };
    v.sort_unstable();
    unsafe { put_prim(a, size, &v) };
    0
}
/// `Arrays.binarySearch([CC)I`, `binarySearch([II)I`: Java's answer (the index, or -(insertion point) - 1).
pub unsafe fn binary_search_chars(a: i64, key: i64) -> Ret {
    unsafe { binary_search(a, 2, key) }
}
pub unsafe fn binary_search_ints(a: i64, key: i64) -> Ret {
    unsafe { binary_search(a, 4, key) }
}
unsafe fn binary_search(a: i64, size: usize, key: i64) -> Ret {
    if a == 0 {
        return npe();
    }
    let v = unsafe { prim(a, size) };
    Ret::of(match v.binary_search(&key) {
        Ok(k) => k as i64,
        Err(k) => -(k as i64) - 1,
    })
}
/// `Arrays.fill([II)V`, `fill([BB)V`, `fill([SS)V`, `fill([JJ)V`, `fill([CC)V`, `fill([ZZ)V`, `fill([Ljava/lang/Object;Ljava/lang/Object;)V`.
pub unsafe fn fill(a: i64, v: i64) -> i64 {
    if a == 0 {
        return object::throw(abi::NULL_POINTER);
    }
    let size = object::element_size(unsafe { object::class_of(a) }) as usize;
    let n = unsafe { word(a, 0) } as usize;
    unsafe { put_prim(a, size, &alloc::vec![v; n]) };
    0
}
/// `Arrays.equals([Ljava/lang/Object;[Ljava/lang/Object;)Z` (each pair by `equals`), `equals([B[B)Z`, `equals([I[I)Z`.
pub unsafe fn arrays_equals(a: i64, b: i64) -> Ret {
    if a == b {
        return Ret::of(1);
    }
    if a == 0 || b == 0 {
        return Ret::of(0);
    }
    let class = unsafe { object::class_of(a) };
    if class != unsafe { object::class_of(b) } || unsafe { word(a, 0) != word(b, 0) } {
        return Ret::of(0);
    }
    let size = object::element_size(class) as usize;
    if object::is_ref_array(class) {
        for (x, y) in unsafe { object_array(a) }.into_iter().zip(unsafe { object_array(b) }) {
            if x == y {
                continue;
            }
            if x == 0 || y == 0 {
                return Ret::of(0);
            }
            let r = unsafe { jlang::object_equals_dispatch(x, y) };
            if r.thrown != 0 || r.value == 0 {
                return r;
            }
        }
        return Ret::of(1);
    }
    Ret::of((unsafe { prim(a, size) } == unsafe { prim(b, size) }) as i64)
}
/// `Arrays.hashCode([Ljava/lang/Object;)I`: 31·h + each element's hash, from 1 (0 for null), Java's.
pub unsafe fn arrays_hash_code(a: i64) -> Ret {
    if a == 0 {
        return Ret::of(0);
    }
    let mut h: i32 = 1;
    let class = unsafe { object::class_of(a) };
    if object::is_ref_array(class) {
        for x in unsafe { object_array(a) } {
            let e = if x == 0 { 0 } else { unsafe { jlang::object_hash_dispatch(x) }.value as i32 };
            h = h.wrapping_mul(31).wrapping_add(e);
        }
    } else {
        let size = object::element_size(class) as usize;
        for v in unsafe { prim(a, size) } {
            let e = if size == 8 { (v ^ (v >> 32)) as i32 } else { v as i32 };
            h = h.wrapping_mul(31).wrapping_add(e);
        }
    }
    Ret::of(i64::from(h))
}
/// `Arrays.toString([Ljava/lang/Object;)…`, `deepToString(…)`: "[a, b]" ("null" for null).
pub unsafe fn arrays_to_string(a: i64) -> Ret {
    if a == 0 {
        return Ret::of(jstring::from_str("null"));
    }
    let mut out = String::from("[");
    let class = unsafe { object::class_of(a) };
    if object::is_ref_array(class) {
        for (k, x) in unsafe { object_array(a) }.into_iter().enumerate() {
            if k > 0 {
                out.push_str(", ");
            }
            let inner = if x != 0 && object::is_ref_array(unsafe { object::class_of(x) }) { unsafe { arrays_to_string(x) } } else { unsafe { jstring::value_of_object(x) } };
            if inner.thrown != 0 {
                return inner;
            }
            out.push_str(&unsafe { jstring::to_rust(inner.value) });
        }
    } else {
        let size = object::element_size(class) as usize;
        for (k, v) in unsafe { prim(a, size) }.into_iter().enumerate() {
            if k > 0 {
                out.push_str(", ");
            }
            out.push_str(&alloc::format!("{v}"));
        }
    }
    out.push(']');
    Ret::of(jstring::from_str(&out))
}

/// Two objects' order by a comparator or their natural order, as a sign (deque.rs's PriorityQueue): Err the thrown word.
pub unsafe fn compare_with(cmp: i64, a: i64, b: i64) -> Result<i32, i64> {
    let mut thrown = 0;
    let o = unsafe { order(cmp, a, b, &mut thrown) };
    if thrown != 0 { Err(thrown) } else { Ok(o as i32) }
}
/// Two objects' order by a comparator (its class's `compare`) or by their own `compareTo` (a string's, a box's, an app class's): the first exception kept and every later answer equal, so the sort ends and the exception is thrown.
unsafe fn order(cmp: i64, a: i64, b: i64, thrown: &mut i64) -> core::cmp::Ordering {
    if *thrown != 0 {
        return core::cmp::Ordering::Equal;
    }
    let r = if cmp != 0 && unsafe { object::class_of(cmp) } == object::own_id(abi::OWN_REVERSE) {
        // The library's reverse order: the inner order (natural for none) with its operands swapped.
        let inner = unsafe { word(cmp, 0) };
        return unsafe { order(inner, b, a, thrown) };
    } else if cmp != 0 {
        unsafe { object::call(abi::COMPARE, cmp, [a, b, 0, 0]) }.unwrap_or(Ret::throw(object::throw_named("java.lang.UnsupportedOperationException", 0)))
    } else if a != 0 && unsafe { object::class_of(a) } == abi::STRING {
        unsafe { jstring::compare_to(a, b) }
    } else if let Some(r) = unsafe { object::call(abi::COMPARE_TO, a, [b, 0, 0, 0]) } {
        r
    } else if a != 0 && b != 0 {
        unsafe { jlang::box_compare_to(a, b) }
    } else {
        npe()
    };
    if r.thrown != 0 {
        *thrown = r.thrown;
        return core::cmp::Ordering::Equal;
    }
    (r.value as i32).cmp(&0)
}
/// `Arrays.sort([Ljava/lang/Object;)V`, `sort([Ljava/lang/Object;Ljava/util/Comparator;)V`, `Collections.sort(Ljava/util/List;)V`, `sort(Ljava/util/List;Ljava/util/Comparator;)V`: stable, as Java's (a merge sort).
pub unsafe fn sort_objects(a: i64, cmp: i64) -> i64 {
    if a == 0 {
        return object::throw(abi::NULL_POINTER);
    }
    let mut v = unsafe { object_array(a) };
    let mut thrown = 0;
    v.sort_by(|&x, &y| unsafe { order(cmp, x, y, &mut thrown) });
    if thrown != 0 {
        return thrown;
    }
    for (k, x) in v.into_iter().enumerate() {
        unsafe { set_word(a, 1 + k, x) };
    }
    0
}
pub unsafe fn sort_objects_natural(a: i64) -> i64 {
    unsafe { sort_objects(a, 0) }
}
pub unsafe fn sort_list(list: i64, cmp: i64) -> i64 {
    if list == 0 {
        return object::throw(abi::NULL_POINTER);
    }
    if !crate::lang::is_list_class(unsafe { object::class_of(list) }) {
        return object::throw_named("java.lang.UnsupportedOperationException", jstring::from_str("sorting a list that is not the platform's"));
    }
    let v = unsafe { crate::lang::list(list) };
    let mut items = core::mem::take(v);
    let mut thrown = 0;
    items.sort_by(|&x, &y| unsafe { order(cmp, x, y, &mut thrown) });
    *unsafe { crate::lang::list(list) } = items;
    thrown
}
pub unsafe fn sort_list_natural(list: i64) -> i64 {
    unsafe { sort_list(list, 0) }
}

/// `BitSet`'s area: word 0 its Rust `Vec<u64>` of bits (freed with it).
unsafe fn bits<'a>(b: i64) -> &'a mut Vec<u64> {
    let p = unsafe { word(b, 0) } as *mut Vec<u64>;
    if p.is_null() {
        let v = Box::into_raw(Box::new(Vec::<u64>::new()));
        unsafe { set_word(b, 0, v as i64) };
        return unsafe { &mut *v };
    }
    unsafe { &mut *p }
}
/// A dead BitSet's bits freed.
///
/// # Safety
/// `b` is a dead BitSet.
pub unsafe fn free_bits(b: i64) {
    let p = unsafe { word(b, 0) } as *mut Vec<u64>;
    if !p.is_null() {
        drop(unsafe { Box::from_raw(p) });
        unsafe { set_word(b, 0, 0) };
    }
}
/// `BitSet.<init>()V`, `<init>(I)V` (its size a hint).
pub unsafe fn bitset_init(this: i64) -> i64 {
    unsafe { bits(this) };
    0
}
pub unsafe fn bitset_init_size(this: i64, n: i64) -> i64 {
    if n < 0 {
        return object::throw_named("java.lang.NegativeArraySizeException", 0);
    }
    unsafe { bitset_init(this) }
}
/// The bit index check: Java throws IndexOutOfBoundsException for a negative one.
fn bad_index(k: i64) -> bool {
    k < 0
}
/// `BitSet.set(I)V`, `set(II)V`, `clear(I)V`, `get(I)Z`, `flip(II)V`, `cardinality()I`, `length()I`, `size()I`, `nextSetBit(I)I`, `or(Ljava/util/BitSet;)V`, `isEmpty()Z`.
pub unsafe fn bitset_set(this: i64, k: i64) -> i64 {
    unsafe { bitset_put(this, k, true) }
}
pub unsafe fn bitset_clear(this: i64, k: i64) -> i64 {
    unsafe { bitset_put(this, k, false) }
}
unsafe fn bitset_put(this: i64, k: i64, on: bool) -> i64 {
    if bad_index(k) {
        return object::throw(abi::INDEX_OUT_OF_BOUNDS);
    }
    let v = unsafe { bits(this) };
    let (w, b) = ((k >> 6) as usize, k & 63);
    if v.len() <= w {
        if !on {
            return 0;
        }
        v.resize(w + 1, 0);
    }
    if on { v[w] |= 1 << b } else { v[w] &= !(1 << b) }
    0
}
pub unsafe fn bitset_set_range(this: i64, from: i64, to: i64) -> i64 {
    if bad_index(from) || to < from {
        return object::throw(abi::INDEX_OUT_OF_BOUNDS);
    }
    for k in from..to {
        unsafe { bitset_put(this, k, true) };
    }
    0
}
pub unsafe fn bitset_flip_range(this: i64, from: i64, to: i64) -> i64 {
    if bad_index(from) || to < from {
        return object::throw(abi::INDEX_OUT_OF_BOUNDS);
    }
    for k in from..to {
        let on = unsafe { bitset_get(this, k) }.value == 0;
        unsafe { bitset_put(this, k, on) };
    }
    0
}
pub unsafe fn bitset_get(this: i64, k: i64) -> Ret {
    if bad_index(k) {
        return Ret::throw(object::throw(abi::INDEX_OUT_OF_BOUNDS));
    }
    let v = unsafe { bits(this) };
    Ret::of(v.get((k >> 6) as usize).is_some_and(|w| w >> (k & 63) & 1 != 0) as i64)
}
pub unsafe fn bitset_cardinality(this: i64) -> Ret {
    Ret::of(unsafe { bits(this) }.iter().map(|w| i64::from(w.count_ones())).sum())
}
pub unsafe fn bitset_length(this: i64) -> Ret {
    let v = unsafe { bits(this) };
    Ret::of(v.iter().rposition(|&w| w != 0).map_or(0, |k| (k as i64) * 64 + 64 - i64::from(v[k].leading_zeros())))
}
pub unsafe fn bitset_size(this: i64) -> Ret {
    Ret::of((unsafe { bits(this) }.len() as i64 * 64).max(64))
}
pub unsafe fn bitset_next_set_bit(this: i64, from: i64) -> Ret {
    if bad_index(from) {
        return Ret::throw(object::throw(abi::INDEX_OUT_OF_BOUNDS));
    }
    let v = unsafe { bits(this) };
    let mut k = from;
    while ((k >> 6) as usize) < v.len() {
        if v[(k >> 6) as usize] >> (k & 63) & 1 != 0 {
            return Ret::of(k);
        }
        k += 1;
    }
    Ret::of(-1)
}
pub unsafe fn bitset_or(this: i64, other: i64) -> i64 {
    if other == 0 {
        return object::throw(abi::NULL_POINTER);
    }
    let o = unsafe { bits(other) }.clone();
    let v = unsafe { bits(this) };
    if v.len() < o.len() {
        v.resize(o.len(), 0);
    }
    for (a, b) in v.iter_mut().zip(o) {
        *a |= b;
    }
    0
}
pub unsafe fn bitset_is_empty(this: i64) -> Ret {
    Ret::of(unsafe { bits(this) }.iter().all(|&w| w == 0) as i64)
}

/// `AtomicReferenceArray`'s area: word 0 its Rust `Vec<i64>` of cells (traced and freed by the collector).
pub unsafe fn cells<'a>(a: i64) -> &'a mut Vec<i64> {
    let p = unsafe { word(a, 0) } as *mut Vec<i64>;
    if p.is_null() {
        let v = Box::into_raw(Box::new(Vec::<i64>::new()));
        unsafe { set_word(a, 0, v as i64) };
        return unsafe { &mut *v };
    }
    unsafe { &mut *p }
}
/// A dead AtomicReferenceArray's cells freed.
///
/// # Safety
/// `a` is a dead AtomicReferenceArray.
pub unsafe fn free_cells(a: i64) {
    let p = unsafe { word(a, 0) } as *mut Vec<i64>;
    if !p.is_null() {
        drop(unsafe { Box::from_raw(p) });
        unsafe { set_word(a, 0, 0) };
    }
}
/// `AtomicReferenceArray.<init>(I)V`, `get(I)`, `set(ILjava/lang/Object;)V`, `lazySet`, `compareAndSet(ILjava/lang/Object;Ljava/lang/Object;)Z`, `getAndSet`, `length()I`.
/// WHY the bounds tests: the index is the app's, and Java throws for one outside the array.
pub unsafe fn ara_init(this: i64, n: i64) -> i64 {
    if n < 0 {
        return object::throw_named("java.lang.NegativeArraySizeException", 0);
    }
    *unsafe { cells(this) } = alloc::vec![0; n as usize];
    0
}
pub unsafe fn ara_get(this: i64, k: i64) -> Ret {
    match unsafe { cells(this) }.get(k as usize) {
        Some(&v) => Ret::of(v),
        None => Ret::throw(object::throw(abi::INDEX_OUT_OF_BOUNDS)),
    }
}
pub unsafe fn ara_set(this: i64, k: i64, v: i64) -> i64 {
    match unsafe { cells(this) }.get_mut(k as usize) {
        Some(c) => {
            *c = v;
            0
        }
        None => object::throw(abi::INDEX_OUT_OF_BOUNDS),
    }
}
pub unsafe fn ara_get_and_set(this: i64, k: i64, v: i64) -> Ret {
    match unsafe { cells(this) }.get_mut(k as usize) {
        Some(c) => Ret::of(core::mem::replace(c, v)),
        None => Ret::throw(object::throw(abi::INDEX_OUT_OF_BOUNDS)),
    }
}
pub unsafe fn ara_compare_and_set(this: i64, k: i64, expect: i64, v: i64) -> Ret {
    match unsafe { cells(this) }.get_mut(k as usize) {
        Some(c) if *c == expect => {
            *c = v;
            Ret::of(1)
        }
        Some(_) => Ret::of(0),
        None => Ret::throw(object::throw(abi::INDEX_OUT_OF_BOUNDS)),
    }
}
pub unsafe fn ara_length(this: i64) -> Ret {
    Ret::of(unsafe { cells(this) }.len() as i64)
}

/// java.util.logging's levels (Java's values), made at first use and kept: (name, value).
const LEVELS: [(&str, i64); 9] = [("SEVERE", 1000), ("WARNING", 900), ("INFO", 800), ("CONFIG", 700), ("FINE", 500), ("FINER", 400), ("FINEST", 300), ("OFF", i32::MAX as i64), ("ALL", i32::MIN as i64)];
static mut LEVEL_OBJECTS: [i64; 9] = [0; 9];
fn level(k: usize) -> Ret {
    let slots = unsafe { &mut *core::ptr::addr_of_mut!(LEVEL_OBJECTS) };
    if slots[k] == 0 {
        let l = object::new(object::id_named("java.util.logging.Level"));
        unsafe {
            set_word(l, 0, jstring::from_str(LEVELS[k].0));
            set_word(l, 1, LEVELS[k].1);
        }
        object::keep(l);
        slots[k] = l;
    }
    Ret::of(slots[k])
}
pub fn level_severe() -> Ret {
    level(0)
}
pub fn level_warning() -> Ret {
    level(1)
}
pub fn level_info() -> Ret {
    level(2)
}
pub fn level_config() -> Ret {
    level(3)
}
pub fn level_fine() -> Ret {
    level(4)
}
pub fn level_finer() -> Ret {
    level(5)
}
pub fn level_finest() -> Ret {
    level(6)
}
/// A level object's value (Java's numbers; 800, INFO, for null).
unsafe fn level_value(l: i64) -> i64 {
    if l == 0 { 800 } else { unsafe { word(l, 1) } }
}
/// `Logger.getLogger(Ljava/lang/String;)…`: a logger of that name (a new one each time: Java keeps one per name, which only its handlers and levels would show, and this keeps none).
pub fn logger_get(name: i64) -> Ret {
    let l = object::new(object::id(abi::LOGGER));
    unsafe { set_word(l, 0, name) };
    Ret::of(l)
}
/// `Logger.getName()`, `isLoggable(Level)Z` (INFO and above, Java's default).
pub unsafe fn logger_get_name(this: i64) -> Ret {
    Ret::of(unsafe { word(this, 0) })
}
pub unsafe fn logger_is_loggable(_this: i64, l: i64) -> Ret {
    Ret::of((unsafe { level_value(l) } >= 800) as i64)
}
/// One logging line on the console where its level is loggable.
unsafe fn log_say(level: i64, logger: i64, msg: i64, thrown: i64) {
    if unsafe { level_value(level) } < 800 {
        return;
    }
    let lname = if level == 0 { String::from("INFO") } else { unsafe { text(word(level, 0)) } };
    let mut line = alloc::format!("android: log {lname} {}: {}", unsafe { text(logger) }, unsafe { text(msg) });
    if thrown != 0 {
        let t = unsafe { jlang::throwable_to_string(thrown) };
        line.push_str(&alloc::format!(" ({})", unsafe { jstring::to_rust(t.value) }));
    }
    crate::say_line(&line);
}
/// `Logger.log(Level, String)V`, `log(Level, String, Throwable)V`, `logp(Level, String, String, String)V`, `logp(Level, String, String, String, Throwable)V`, `log(LogRecord)V`.
pub unsafe fn logger_log(this: i64, l: i64, msg: i64) -> i64 {
    unsafe { log_say(l, word(this, 0), msg, 0) };
    0
}
pub unsafe fn logger_log_thrown(this: i64, l: i64, msg: i64, thrown: i64) -> i64 {
    unsafe { log_say(l, word(this, 0), msg, thrown) };
    0
}
pub unsafe fn logger_logp(this: i64, l: i64, _class: i64, _method: i64, msg: i64) -> i64 {
    unsafe { log_say(l, word(this, 0), msg, 0) };
    0
}
pub unsafe fn logger_logp_thrown(this: i64, l: i64, _class: i64, _method: i64, msg: i64, thrown: i64) -> i64 {
    unsafe { log_say(l, word(this, 0), msg, thrown) };
    0
}
/// `LogRecord`'s area: word 0 its level, 1 its message, 2 its logger's name, 3 its thrown.
pub unsafe fn record_init(this: i64, l: i64, msg: i64) -> i64 {
    unsafe {
        set_word(this, 0, l);
        set_word(this, 1, msg);
    }
    0
}
pub unsafe fn record_set_logger_name(this: i64, name: i64) -> i64 {
    unsafe { set_word(this, 2, name) };
    0
}
pub unsafe fn record_set_thrown(this: i64, t: i64) -> i64 {
    unsafe { set_word(this, 3, t) };
    0
}
pub unsafe fn logger_log_record(_this: i64, r: i64) -> i64 {
    if r != 0 {
        unsafe { log_say(word(r, 0), word(r, 2), word(r, 1), word(r, 3)) };
    }
    0
}

/// `TextUtils.isEmpty(Ljava/lang/CharSequence;)Z`, `equals(…;…)Z`, `join(Ljava/lang/CharSequence;Ljava/lang/Iterable;)…`.
pub unsafe fn text_is_empty(s: i64) -> Ret {
    if s == 0 {
        return Ret::of(1);
    }
    let len = if unsafe { object::class_of(s) } == abi::STRING { unsafe { jstring::units(s) }.len() } else { unsafe { jstring::builder(s) }.len() };
    Ret::of((len == 0) as i64)
}
pub unsafe fn text_equals(a: i64, b: i64) -> Ret {
    if a == b {
        return Ret::of(1);
    }
    if a == 0 || b == 0 {
        return Ret::of(0);
    }
    let (x, y) = unsafe { (jstring::value_of_object(a), jstring::value_of_object(b)) };
    Ret::of(unsafe { jstring::units(x.value) == jstring::units(y.value) } as i64)
}
pub unsafe fn text_join(sep: i64, items: i64) -> Ret {
    let Some(xs) = (if items == 0 { None } else { unsafe { crate::collections::elements_of(items) } }) else {
        return Ret::throw(object::throw_named("java.lang.UnsupportedOperationException", jstring::from_str("joining an iterable that is not the platform's")));
    };
    let s = unsafe { text(sep) };
    let mut out = String::new();
    for (k, x) in xs.into_iter().enumerate() {
        if k > 0 {
            out.push_str(&s);
        }
        let r = unsafe { jstring::value_of_object(x) };
        if r.thrown != 0 {
            return r;
        }
        out.push_str(&unsafe { jstring::to_rust(r.value) });
    }
    Ret::of(jstring::from_str(&out))
}

/// Randomness from the entropy grant (the implicit slot 6: the session's wairua), up to 4096 bytes a call.
#[cfg(target_os = "none")]
pub fn entropy(buf: &mut [u8]) -> bool {
    let cap = ferros_sys::cap(crate::host::grants(), 6);
    buf.chunks_mut(1 << 12).all(|c| ferros_sys::entropy(cap, c) == c.len() as u64)
}
#[cfg(not(target_os = "none"))]
pub fn entropy(buf: &mut [u8]) -> bool {
    buf.fill(0x5A);
    true
}
/// `SecureRandom.<init>()V`; `nextBytes([B)V`, `nextInt()I`, `nextLong()J`, `getSeed(I)[B` (static), `generateSeed(I)[B`: from the entropy grant; with no randomness behind it, an IllegalStateException (never a weaker source in its place).
pub fn secure_random_init(_this: i64) -> i64 {
    0
}
fn random_or_throw(buf: &mut [u8]) -> Result<(), i64> {
    if entropy(buf) { Ok(()) } else { Err(object::throw_named("java.lang.IllegalStateException", jstring::from_str("no randomness: the entropy grant is empty"))) }
}
pub unsafe fn secure_next_bytes(_this: i64, a: i64) -> i64 {
    if a == 0 {
        return object::throw(abi::NULL_POINTER);
    }
    let n = unsafe { word(a, 0) } as usize;
    let b = unsafe { core::slice::from_raw_parts_mut((a as *mut u8).add(16), n) };
    random_or_throw(b).err().unwrap_or(0)
}
pub fn secure_next_int(_this: i64) -> Ret {
    let mut b = [0u8; 4];
    match random_or_throw(&mut b) {
        Ok(()) => Ret::of(i64::from(i32::from_le_bytes(b))),
        Err(t) => Ret::throw(t),
    }
}
pub fn secure_next_long(_this: i64) -> Ret {
    let mut b = [0u8; 8];
    match random_or_throw(&mut b) {
        Ok(()) => Ret::of(i64::from_le_bytes(b)),
        Err(t) => Ret::throw(t),
    }
}
pub fn secure_get_seed(n: i64) -> Ret {
    if n < 0 {
        return Ret::throw(object::throw_named("java.lang.NegativeArraySizeException", 0));
    }
    let a = object::new_array(object::id_named("[B"), n as usize, 1);
    let b = unsafe { core::slice::from_raw_parts_mut((a as *mut u8).add(16), n as usize) };
    match random_or_throw(b) {
        Ok(()) => Ret::of(a),
        Err(t) => Ret::throw(t),
    }
}
pub fn secure_generate_seed(_this: i64, n: i64) -> Ret {
    secure_get_seed(n)
}

/// `AccessController.doPrivileged(Ljava/security/PrivilegedAction;)…` (and the exception action's): the action's `run()` (no security manager: every action runs as the caller).
pub unsafe fn do_privileged(action: i64) -> Ret {
    if action == 0 {
        return npe();
    }
    unsafe { object::call(abi::RUN_VALUE, action, [0; 4]) }.unwrap_or(Ret::throw(object::throw_named("java.lang.AbstractMethodError", 0)))
}

/// The one ClassLoader (`ClassLoader.getSystemClassLoader()`, `Class.getClassLoader()`, `Thread.getContextClassLoader()`), made at first use and kept: every class of the image is its.
static mut LOADER: i64 = 0;
pub fn class_loader() -> Ret {
    let l = unsafe { &mut *core::ptr::addr_of_mut!(LOADER) };
    if *l == 0 {
        *l = object::new(object::id_named("java.lang.ClassLoader"));
        object::keep(*l);
    }
    Ret::of(*l)
}
pub fn class_get_class_loader(_this: i64) -> Ret {
    class_loader()
}
/// `ClassLoader.loadClass(Ljava/lang/String;)…`: the class, not initialised.
pub unsafe fn loader_load_class(_this: i64, name: i64) -> Ret {
    unsafe { crate::reflect::class_for_name_loader(name, 0, 0) }
}

/// `LockSupport.park(Ljava/lang/Object;)V`, `park()V`, `parkNanos(J)V`, `parkNanos(Ljava/lang/Object;J)V`, `unpark(Ljava/lang/Thread;)V`: one thread, so nothing could unpark it; `park` returns at once, which its contract allows ("may return for no reason"), and its caller checks its condition again.
pub fn park(_blocker: i64) -> i64 {
    0
}
pub fn park_none() -> i64 {
    0
}
pub fn park_nanos(_n: i64) -> i64 {
    0
}
pub fn park_nanos_blocker(_blocker: i64, _n: i64) -> i64 {
    0
}
pub fn unpark(_thread: i64) -> i64 {
    0
}

/// `Semaphore`'s area: word 0 its permits.
pub unsafe fn semaphore_init(this: i64, permits: i64) -> i64 {
    unsafe { set_word(this, 0, permits) };
    0
}
/// `Semaphore.release()V`, `tryAcquire()Z`, `acquire()V`: one thread, so an `acquire` with no permit could never be given one: an IllegalStateException says so where Java's would wait forever.
pub unsafe fn semaphore_release(this: i64) -> i64 {
    unsafe { set_word(this, 0, word(this, 0) + 1) };
    0
}
pub unsafe fn semaphore_try_acquire(this: i64) -> Ret {
    let p = unsafe { word(this, 0) };
    if p <= 0 {
        return Ret::of(0);
    }
    unsafe { set_word(this, 0, p - 1) };
    Ret::of(1)
}
pub unsafe fn semaphore_acquire(this: i64) -> i64 {
    if unsafe { semaphore_try_acquire(this) }.value == 0 {
        return object::throw_named("java.lang.IllegalStateException", jstring::from_str("acquire with no permit on the one thread: it would wait forever"));
    }
    0
}

/// `Float.floatToRawIntBits(F)I`, `Integer.highestOneBit(I)I`, `Integer.bitCount(I)I`, `Long.numberOfTrailingZeros(J)I`.
pub fn float_to_raw_int_bits(v: f64) -> Ret {
    Ret::of(i64::from((v as f32).to_bits() as i32))
}
pub fn integer_highest_one_bit(v: i64) -> Ret {
    let x = v as u32;
    Ret::of(i64::from(if x == 0 { 0 } else { (1u32 << (31 - x.leading_zeros())) as i32 }))
}
pub fn integer_bit_count(v: i64) -> Ret {
    Ret::of(i64::from((v as u32).count_ones()))
}
pub fn long_trailing_zeros(v: i64) -> Ret {
    Ret::of(i64::from(v.trailing_zeros()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(t: &str) -> i64 {
        jstring::from_str(t)
    }

    /// Java's formatting of strings, padding, a missing argument, grouping (the number boxes need the app's class table, a device test).
    #[test]
    fn formats_as_java_does() {
        unsafe {
            assert_eq!(format("%s and %s", &[s("a"), s("b")]).unwrap(), "a and b");
            assert_eq!(format("%%|%n", &[]).unwrap(), "%|\n");
            assert_eq!(format("%5s|%-5s|%.1s", &[s("ab"), s("cd"), s("xyz")]).unwrap(), "   ab|cd   |x");
            assert_eq!(format("%2$s%1$s", &[s("a"), s("b")]).unwrap(), "ba");
            assert!(format("%d", &[]).is_err());
            assert_eq!(format("%b", &[0]).unwrap(), "false");
        }
        assert_eq!(group("1234567"), "1,234,567");
        assert_eq!(group("123"), "123");
    }

    /// A range of an array sorted in place by the natural order, the rest kept; a binary search finds a key or says where it would go; a range past the array throws.
    #[test]
    fn ranges_sort_and_search() {
        unsafe {
            let words = ["d", "c", "b", "a", "z"];
            let a = object::new_array(7, words.len(), 8);
            for (k, w) in words.iter().enumerate() {
                set_word(a, 1 + k, s(w));
            }
            assert_eq!(sort_objects_range_natural(a, 1, 4), 0);
            let got: Vec<String> = object_array(a).into_iter().map(|x| jstring::to_rust(x)).collect();
            assert_eq!(got, ["d", "a", "b", "c", "z"]);
            assert!(sort_objects_range_natural(a, 2, 9) != 0);
            assert!(sort_objects_range_natural(a, 3, 2) != 0);
            let sorted = object::new_array(7, 3, 8);
            for (k, w) in ["b", "d", "f"].iter().enumerate() {
                set_word(sorted, 1 + k, s(w));
            }
            assert_eq!(binary_search_objects_natural(sorted, s("d")).value, 1);
            assert_eq!(binary_search_objects_natural(sorted, s("e")).value, -3);
            assert_eq!(binary_search_objects_natural(sorted, s("a")).value, -1);
        }
    }

    /// split takes a literal and white space, Java's trailing empties removed.
    #[test]
    fn splits_as_java_does() {
        let parts = |t: &str, re: &str| unsafe {
            let a = string_split(s(t), s(re));
            assert_eq!(a.thrown, 0);
            object_array(a.value).into_iter().map(|x| jstring::to_rust(x)).collect::<Vec<_>>()
        };
        assert_eq!(parts("a,b,,c,,", ","), ["a", "b", "", "c"]);
        assert_eq!(parts("a.b", "\\."), ["a", "b"]);
        assert_eq!(parts("a  b c", "\\s+"), ["a", "b", "c"]);
        assert_eq!(parts("", ","), [""]);
        assert!(unsafe { string_split(s("x"), s("[a-z]")) }.thrown != 0);
    }
}

/// `AbstractCollection.isEmpty()Z`: Java's, its class's `size()` (the app's override) at 0; a class without one never defined the abstract method, Java's AbstractMethodError.
pub unsafe fn abstract_collection_is_empty(this: i64) -> Ret {
    match unsafe { object::call(abi::SIZE, this, [0; 4]) } {
        Some(r) if r.thrown != 0 => r,
        Some(r) => Ret::of((r.value == 0) as i64),
        None => Ret::throw(object::throw_named("java.lang.AbstractMethodError", jstring::from_str("size()"))),
    }
}
/// `ObjectStreamField.<init>(Ljava/lang/String;Ljava/lang/Class;)V`: a serialisation descriptor, which the library never reads (it does not serialise objects).
pub fn object_stream_field_init(_this: i64, _name: i64, _type: i64) -> i64 {
    0
}

/// `Arrays.sort([Ljava/lang/Object;II)V`, `sort([Ljava/lang/Object;IILjava/util/Comparator;)V`: elements `from` to `to` sorted stably, as Java's.
/// WHY the tests: both ends are the app's; Java throws IllegalArgumentException for `from` past `to` and ArrayIndexOutOfBoundsException for an end outside the array, and the slice would panic there.
pub unsafe fn sort_objects_range(a: i64, from: i64, to: i64, cmp: i64) -> i64 {
    if a == 0 {
        return object::throw(abi::NULL_POINTER);
    }
    if from > to {
        return object::throw(abi::ILLEGAL_ARGUMENT);
    }
    let v = unsafe { object_array(a) };
    if from < 0 || to > v.len() as i64 {
        return object::throw_named("java.lang.ArrayIndexOutOfBoundsException", 0);
    }
    let mut part: Vec<i64> = v[from as usize..to as usize].to_vec();
    let mut thrown = 0;
    part.sort_by(|&x, &y| unsafe { order(cmp, x, y, &mut thrown) });
    if thrown != 0 {
        return thrown;
    }
    for (k, x) in part.into_iter().enumerate() {
        unsafe { set_word(a, 1 + from as usize + k, x) };
    }
    0
}
pub unsafe fn sort_objects_range_natural(a: i64, from: i64, to: i64) -> i64 {
    unsafe { sort_objects_range(a, from, to, 0) }
}
/// `Arrays.binarySearch([Ljava/lang/Object;Ljava/lang/Object;)I`, `binarySearch([Ljava/lang/Object;Ljava/lang/Object;Ljava/util/Comparator;)I`: Java's answer, the index found or -(insertion point) - 1, by the natural order or the comparator.
pub unsafe fn binary_search_objects(a: i64, key: i64, cmp: i64) -> Ret {
    if a == 0 {
        return npe();
    }
    let v = unsafe { object_array(a) };
    let (mut lo, mut hi) = (0usize, v.len());
    let mut thrown = 0;
    while lo < hi {
        let mid = (lo + hi) >> 1;
        let o = unsafe { order(cmp, v[mid], key, &mut thrown) };
        if thrown != 0 {
            return Ret::throw(thrown);
        }
        match o {
            core::cmp::Ordering::Less => lo = mid + 1,
            core::cmp::Ordering::Greater => hi = mid,
            core::cmp::Ordering::Equal => return Ret::of(mid as i64),
        }
    }
    Ret::of(-(lo as i64) - 1)
}
pub unsafe fn binary_search_objects_natural(a: i64, key: i64) -> Ret {
    unsafe { binary_search_objects(a, key, 0) }
}
/// One element added to any Collection: the library's ArrayList and HashSet directly, an app's thru its `add` (jabstract.rs).
pub unsafe fn collection_add_any(c: i64, x: i64) -> Ret {
    let class = unsafe { object::class_of(c) };
    if object::extends(class, object::id(abi::PRIORITY_QUEUE)) {
        return unsafe { crate::deque::pq_offer(c, x) };
    }
    if crate::lang::is_list_class(class) {
        unsafe { crate::lang::array_list_add(c, x) };
        return Ret::of(1);
    }
    if crate::collections::is_set_class(class) {
        return unsafe { crate::collections::set_add(c, x) };
    }
    if let Some(r) = unsafe { object::call(abi::ADD, c, [x, 0, 0, 0]) } {
        return r;
    }
    unsafe { crate::jabstract::list_add(c, x) }
}
/// `Collections.addAll(Ljava/util/Collection;[Ljava/lang/Object;)Z`: each element added, true where any changed it.
pub unsafe fn collections_add_all(c: i64, a: i64) -> Ret {
    if c == 0 || a == 0 {
        return npe();
    }
    let mut changed = 0;
    for x in unsafe { object_array(a) } {
        let r = unsafe { collection_add_any(c, x) };
        if r.thrown != 0 {
            return r;
        }
        changed |= r.value;
    }
    Ret::of(changed)
}
/// `Collections.newSetFromMap(Ljava/util/Map;)Ljava/util/Set;`: Java requires the map empty and backs the set with it; the library's set is its own table, a new HashSet (the map's own kind, weak or concurrent, has no meaning on one thread with the library's tables, and nothing else holds the map in Java's use).
pub fn collections_new_set_from_map(m: i64) -> Ret {
    if m == 0 {
        return npe();
    }
    let s = object::new(object::id(abi::HASH_SET));
    unsafe { crate::collections::table_init(s) };
    Ret::of(s)
}
/// `File.separatorChar:C`, `File.separator:Ljava/lang/String;`, `File.pathSeparatorChar:C`: ferros's paths, Android's, `/` and `:`.
pub fn file_separator_char() -> Ret {
    Ret::of('/' as i64)
}
pub fn file_separator() -> Ret {
    Ret::of(jstring::from_str("/"))
}
pub fn file_path_separator_char() -> Ret {
    Ret::of(':' as i64)
}
/// `Character.<init>(C)V`, `Byte.<init>(B)V`, `Short.<init>(S)V`: a box's value set (the deprecated constructors).
pub unsafe fn box_init(this: i64, v: i64) -> i64 {
    unsafe { set_word(this, jlang::VALUE, v) };
    0
}
/// `ArrayIndexOutOfBoundsException.<init>(I)V`: Java's message, "Array index out of range: " and the index.
pub unsafe fn aioobe_init_index(this: i64, k: i64) -> i64 {
    unsafe { set_word(this, jlang::MESSAGE, jstring::from_str(&alloc::format!("Array index out of range: {k}"))) };
    0
}
/// `Context.isDeviceProtectedStorage()Z`, `createDeviceProtectedStorageContext()Landroid/content/Context;`: a kist has one storage, its vault domain, sealed with the device and readable once it boots, so a device-protected context is the context itself, and it is one.
pub fn context_is_device_protected(_this: i64) -> Ret {
    Ret::of(1)
}
pub fn context_device_protected(this: i64) -> Ret {
    Ret::of(this)
}
/// `Context.getAttributionTag()Ljava/lang/String;`: no attribution tag (the default context has none).
pub fn context_attribution_tag(_this: i64) -> Ret {
    Ret::of(0)
}

/// A primitive array's element letter (`I`, `J`, `F`, `D`, `Z`, `C`, `S`, `B`), from its class's name.
unsafe fn letter(a: i64) -> u8 {
    // Every caller's descriptor names a primitive array, whose class's name is `[` and its letter.
    let name = unsafe { jstring::units(object::class_name(object::class_of(a))) };
    name[1] as u8
}
/// A primitive array's elements as Java reads them: each its bits, sign-extended for the signed kinds (a char unsigned).
unsafe fn typed(a: i64) -> Vec<i64> {
    let l = unsafe { letter(a) };
    let size = object::element_size(unsafe { object::class_of(a) }) as usize;
    let raw = unsafe { prim(a, size) };
    match l {
        b'S' => raw.into_iter().map(|v| i64::from(v as u16 as i16)).collect(),
        b'Z' => raw.into_iter().map(|v| (v as u8 != 0) as i64).collect(),
        _ => raw,
    }
}
/// `Arrays.hashCode` of every primitive kind, as Java defines each: a float by `floatToIntBits`, a double and a long by their 64 bits folded, a boolean as 1231 or 1237.
pub unsafe fn arrays_hash_code_typed(a: i64) -> Ret {
    if a == 0 {
        return Ret::of(0);
    }
    let l = unsafe { letter(a) };
    let mut h: i32 = 1;
    for v in unsafe { typed(a) } {
        let e = match l {
            b'F' => jlang::float_to_int_bits(f64::from(f32::from_bits(v as u32))).value as i32,
            b'D' => {
                let b = jlang::double_to_long_bits(f64::from_bits(v as u64)).value;
                (b ^ ((b as u64) >> 32) as i64) as i32
            }
            b'J' => (v ^ ((v as u64) >> 32) as i64) as i32,
            b'Z' => if v != 0 { 1231 } else { 1237 },
            _ => v as i32,
        };
        // Java's int arithmetic wraps: the hash is defined modulo 2^32.
        h = h.wrapping_mul(31).wrapping_add(e);
    }
    Ret::of(i64::from(h))
}
/// `Arrays.toString` of every primitive kind: "[a, b]" with each written as Java writes it (a char itself, a boolean `true`/`false`, a float or double in Java's notation).
pub unsafe fn arrays_to_string_typed(a: i64) -> Ret {
    if a == 0 {
        return Ret::of(jstring::from_str("null"));
    }
    let l = unsafe { letter(a) };
    let mut out = String::from("[");
    for (k, v) in unsafe { typed(a) }.into_iter().enumerate() {
        if k > 0 {
            out.push_str(", ");
        }
        match l {
            b'C' => out.push(char::from_u32(v as u32).unwrap_or('\u{FFFD}')),
            b'Z' => out.push_str(if v != 0 { "true" } else { "false" }),
            b'F' => out.push_str(&jstring::java_double(f64::from(f32::from_bits(v as u32)), true)),
            b'D' => out.push_str(&jstring::java_double(f64::from_bits(v as u64), false)),
            _ => out.push_str(&alloc::format!("{v}")),
        }
    }
    out.push(']');
    Ret::of(jstring::from_str(&out))
}
/// The range check of a range member: Java's IllegalArgumentException for `from` past `to`, ArrayIndexOutOfBoundsException for an end outside the array.
/// WHY: both ends are the app's.
unsafe fn range_check(a: i64, from: i64, to: i64) -> i64 {
    if a == 0 {
        return object::throw(abi::NULL_POINTER);
    }
    if from > to {
        return object::throw(abi::ILLEGAL_ARGUMENT);
    }
    if from < 0 || to > unsafe { word(a, 0) } {
        return object::throw_named("java.lang.ArrayIndexOutOfBoundsException", 0);
    }
    0
}
/// `Arrays.fill([IIII)V`, `fill([JIIJ)V`, `fill([BIIB)V`, `fill([ZIIZ)V` (and short, char): elements `from` to `to` set.
pub unsafe fn fill_range(a: i64, from: i64, to: i64, v: i64) -> i64 {
    let t = unsafe { range_check(a, from, to) };
    if t != 0 {
        return t;
    }
    let size = object::element_size(unsafe { object::class_of(a) }) as usize;
    let p = unsafe { (a as *mut u8).add(16 + from as usize * size) };
    let vals = alloc::vec![v; (to - from) as usize];
    unsafe { put_prim(p as i64 - 16, size, &vals) };
    0
}
/// `Arrays.fill([FF)V`, `fill([FIIF)V`, `fill([DD)V`, `fill([DIID)V`: a float's or a double's bits.
pub unsafe fn fill_floats(a: i64, v: f64) -> i64 {
    if a == 0 {
        return object::throw(abi::NULL_POINTER);
    }
    unsafe { fill_range(a, 0, word(a, 0), i64::from((v as f32).to_bits())) }
}
pub unsafe fn fill_floats_range(a: i64, from: i64, to: i64, v: f64) -> i64 {
    unsafe { fill_range(a, from, to, i64::from((v as f32).to_bits())) }
}
pub unsafe fn fill_doubles(a: i64, v: f64) -> i64 {
    if a == 0 {
        return object::throw(abi::NULL_POINTER);
    }
    unsafe { fill_range(a, 0, word(a, 0), v.to_bits() as i64) }
}
/// `Arrays.sort([III)V`: elements `from` to `to` ascending; `sort([F)V`: Java's float order (-0 below +0, NaN last).
pub unsafe fn sort_ints_range(a: i64, from: i64, to: i64) -> i64 {
    let t = unsafe { range_check(a, from, to) };
    if t != 0 {
        return t;
    }
    let mut v = unsafe { prim(a, 4) };
    v[from as usize..to as usize].sort_unstable_by_key(|&x| x as i32);
    unsafe { put_prim(a, 4, &v) };
    0
}
pub unsafe fn sort_floats(a: i64) -> i64 {
    if a == 0 {
        return object::throw(abi::NULL_POINTER);
    }
    let mut v = unsafe { prim(a, 4) };
    v.sort_by(|&x, &y| (jlang::double_compare(f64::from(f32::from_bits(x as u32)), f64::from(f32::from_bits(y as u32))).value).cmp(&0));
    unsafe { put_prim(a, 4, &v) };
    0
}
/// `Arrays.binarySearch([JJ)I`, `binarySearch([FF)I`, `binarySearch([FIIF)I`: Java's answer (the index, or -(insertion point) - 1).
pub unsafe fn binary_search_longs(a: i64, key: i64) -> Ret {
    if a == 0 {
        return Ret::throw(object::throw(abi::NULL_POINTER));
    }
    let v = unsafe { prim(a, 8) };
    Ret::of(match v.binary_search(&key) {
        Ok(k) => k as i64,
        Err(k) => -(k as i64) - 1,
    })
}
pub unsafe fn binary_search_floats(a: i64, key: f64) -> Ret {
    if a == 0 {
        return Ret::throw(object::throw(abi::NULL_POINTER));
    }
    unsafe { binary_search_floats_range(a, 0, word(a, 0), key) }
}
pub unsafe fn binary_search_floats_range(a: i64, from: i64, to: i64, key: f64) -> Ret {
    let t = unsafe { range_check(a, from, to) };
    if t != 0 {
        return Ret::throw(t);
    }
    let v = unsafe { prim(a, 4) };
    let (mut lo, mut hi) = (from as usize, to as usize);
    while lo < hi {
        let mid = (lo + hi) >> 1;
        match jlang::double_compare(f64::from(f32::from_bits(v[mid] as u32)), f64::from(key as f32)).value {
            c if c < 0 => lo = mid + 1,
            c if c > 0 => hi = mid,
            _ => return Ret::of(mid as i64),
        }
    }
    Ret::of(-(lo as i64) - 1)
}
/// `Arrays.deepEquals([Ljava/lang/Object;[Ljava/lang/Object;)Z`, `deepHashCode(…)I`: arrays within compared and hashed by their elements, the rest by `equals` and `hashCode`.
pub unsafe fn deep_equals(a: i64, b: i64) -> Ret {
    if a == b {
        return Ret::of(1);
    }
    if a == 0 || b == 0 {
        return Ret::of(0);
    }
    let (x, y) = unsafe { (object_array(a), object_array(b)) };
    if x.len() != y.len() {
        return Ret::of(0);
    }
    for (&p, &q) in x.iter().zip(y.iter()) {
        let r = if p != 0 && q != 0 && object::element_size(unsafe { object::class_of(p) }) != 0 {
            if object::is_ref_array(unsafe { object::class_of(p) }) { unsafe { deep_equals(p, q) } } else { unsafe { arrays_equals(p, q) } }
        } else if p == 0 {
            Ret::of((q == 0) as i64)
        } else {
            unsafe { jlang::object_equals_dispatch(p, q) }
        };
        if r.thrown != 0 || r.value == 0 {
            return r;
        }
    }
    Ret::of(1)
}
pub unsafe fn deep_hash_code(a: i64) -> Ret {
    if a == 0 {
        return Ret::of(0);
    }
    let mut h: i32 = 1;
    for x in unsafe { object_array(a) } {
        let e = if x == 0 {
            Ret::of(0)
        } else if object::is_ref_array(unsafe { object::class_of(x) }) {
            unsafe { deep_hash_code(x) }
        } else if object::element_size(unsafe { object::class_of(x) }) != 0 {
            unsafe { arrays_hash_code_typed(x) }
        } else {
            unsafe { jlang::object_hash_dispatch(x) }
        };
        if e.thrown != 0 {
            return e;
        }
        // Java's int arithmetic wraps: the hash is defined modulo 2^32.
        h = h.wrapping_mul(31).wrapping_add(e.value as i32);
    }
    Ret::of(i64::from(h))
}

/// `Level.OFF`, `Level.ALL` (Java's values: above and below every level), `intValue()I`.
pub fn level_off() -> Ret {
    level(7)
}
pub fn level_all() -> Ret {
    level(8)
}
pub unsafe fn level_int_value(this: i64) -> Ret {
    Ret::of(unsafe { word(this, 1) })
}
/// `Logger.logp(…Ljava/lang/Object;)V`, `logp(…[Ljava/lang/Object;)V`: the message said as it stands (its `{0}` parameters not filled in: the console line is for a person reading what happened).
pub unsafe fn logger_logp_param(this: i64, l: i64, class: i64, method: i64, msg: i64, _param: i64) -> i64 {
    unsafe { logger_logp(this, l, class, method, msg) }
}
/// `LogRecord.setParameters([Ljava/lang/Object;)V`, `setSourceClassName(…)V`, `setSourceMethodName(…)V`: not kept (the record is said once, by its message).
pub fn record_set_ignored(_this: i64, _v: i64) -> i64 {
    0
}

// ---- Collections' members ----

/// A new list of the library's holding `v`.
fn list_of(v: &[i64]) -> i64 {
    let l = crate::collections::empty_list().value;
    unsafe { *crate::lang::list(l) = v.to_vec() };
    l
}
/// `Collections.singleton(…)…`, `singletonList(…)…`, `singletonMap(…)…`, `nCopies(I…)…` (an IllegalArgumentException below 0), `emptyIterator()…`: the library's own collections holding them (Java's are immutable; these are not: said here).
pub unsafe fn singleton(x: i64) -> Ret {
    let s = crate::collections::empty_set().value;
    let r = unsafe { crate::collections::set_add(s, x) };
    if r.thrown != 0 { r } else { Ret::of(s) }
}
pub fn singleton_list(x: i64) -> Ret {
    Ret::of(list_of(&[x]))
}
pub unsafe fn singleton_map(k: i64, v: i64) -> Ret {
    let m = crate::collections::empty_map().value;
    let r = unsafe { crate::collections::map_put(m, k, v) };
    if r.thrown != 0 { r } else { Ret::of(m) }
}
pub fn n_copies(n: i64, x: i64) -> Ret {
    if n < 0 {
        return Ret::throw(object::throw(abi::ILLEGAL_ARGUMENT));
    }
    Ret::of(list_of(&alloc::vec![x; n as usize]))
}
pub fn empty_iterator() -> Ret {
    crate::collections::list_iterator(crate::collections::empty_list().value)
}
/// `Collections.reverseOrder()…`, `reverseOrder(Ljava/util/Comparator;)…`: the library's own Comparator (its `compare` the inner order swapped; `order` above reads it).
pub fn reverse_order() -> Ret {
    reverse_order_of(0)
}
pub fn reverse_order_of(inner: i64) -> Ret {
    let r = object::new(object::own_id(abi::OWN_REVERSE));
    unsafe { set_word(r, 0, inner) };
    Ret::of(r)
}
/// `ferros.android.Reverse.compare(…)I`.
pub unsafe fn reverse_compare(this: i64, a: i64, b: i64) -> Ret {
    match unsafe { compare_with(this, a, b) } {
        Ok(c) => Ret::of(i64::from(c)),
        Err(t) => Ret::throw(t),
    }
}
/// A collection's elements (the library's own, or an app's thru its iterator), for the members below.
unsafe fn elements(c: i64) -> Result<Vec<i64>, i64> {
    if c == 0 {
        return Err(object::throw(abi::NULL_POINTER));
    }
    let v = unsafe { crate::jabstract::gather(c) }?;
    crate::jabstract::release(&v);
    Ok(v)
}
/// `Collections.max(…)…`, `max(…Comparator)…`, `min(…Comparator)…`: NoSuchElementException for an empty collection (Java's).
unsafe fn extreme(c: i64, cmp: i64, want_max: bool) -> Ret {
    let v = match unsafe { elements(c) } {
        Ok(v) => v,
        Err(t) => return Ret::throw(t),
    };
    let Some(&first) = v.first() else { return Ret::throw(object::throw_named("java.util.NoSuchElementException", 0)) };
    let mut best = first;
    for &x in &v[1..] {
        match unsafe { compare_with(cmp, x, best) } {
            Ok(o) if (want_max && o > 0) || (!want_max && o < 0) => best = x,
            Ok(_) => {}
            Err(t) => return Ret::throw(t),
        }
    }
    Ret::of(best)
}
pub unsafe fn max(c: i64) -> Ret {
    unsafe { extreme(c, 0, true) }
}
pub unsafe fn max_by(c: i64, cmp: i64) -> Ret {
    unsafe { extreme(c, cmp, true) }
}
pub unsafe fn min_by(c: i64, cmp: i64) -> Ret {
    unsafe { extreme(c, cmp, false) }
}
/// `Collections.reverse(…)V`, `swap(…II)V` (IndexOutOfBoundsException outside the list), `shuffle(…Ljava/util/Random;)V` (Java's: from the end, each swapped with one below it chosen by `nextInt(i + 1)`): on the library's own lists.
pub unsafe fn reverse(l: i64) -> i64 {
    if l == 0 || !crate::lang::is_list_class(unsafe { object::class_of(l) }) {
        return object::throw_named("java.lang.UnsupportedOperationException", jstring::from_str("reversing a list that is not the platform's"));
    }
    unsafe { crate::lang::list(l) }.reverse();
    0
}
pub unsafe fn swap(l: i64, i: i64, j: i64) -> i64 {
    if l == 0 || !crate::lang::is_list_class(unsafe { object::class_of(l) }) {
        return object::throw_named("java.lang.UnsupportedOperationException", jstring::from_str("swapping in a list that is not the platform's"));
    }
    let v = unsafe { crate::lang::list(l) };
    // WHY: the indices are the app's; Java throws for one outside the list.
    if i < 0 || j < 0 || i as usize >= v.len() || j as usize >= v.len() {
        return object::throw(abi::INDEX_OUT_OF_BOUNDS);
    }
    v.swap(i as usize, j as usize);
    0
}
pub unsafe fn shuffle(l: i64, rnd: i64) -> i64 {
    if l == 0 || rnd == 0 || !crate::lang::is_list_class(unsafe { object::class_of(l) }) {
        return object::throw(abi::NULL_POINTER);
    }
    let n = unsafe { crate::lang::list(l) }.len();
    for i in (1..n).rev() {
        let j = unsafe { crate::lang::random_bounded(rnd, i as i64 + 1) };
        unsafe { crate::lang::list(l) }.swap(i, j as usize);
    }
    0
}
/// `Collections.binarySearch(…Object)I`, `binarySearch(…Object Comparator)I`: Java's answer over a sorted list.
pub unsafe fn list_binary_search(l: i64, key: i64, cmp: i64) -> Ret {
    let v = match unsafe { elements(l) } {
        Ok(v) => v,
        Err(t) => return Ret::throw(t),
    };
    let (mut lo, mut hi) = (0usize, v.len());
    while lo < hi {
        let mid = (lo + hi) >> 1;
        match unsafe { compare_with(cmp, v[mid], key) } {
            Ok(o) if o < 0 => lo = mid + 1,
            Ok(o) if o > 0 => hi = mid,
            Ok(_) => return Ret::of(mid as i64),
            Err(t) => return Ret::throw(t),
        }
    }
    Ret::of(-(lo as i64) - 1)
}
pub unsafe fn list_binary_search_natural(l: i64, key: i64) -> Ret {
    unsafe { list_binary_search(l, key, 0) }
}
/// `Collections.disjoint(…)Z`: no element of one equals one of the other.
pub unsafe fn disjoint(a: i64, b: i64) -> Ret {
    let (x, y) = match unsafe { (elements(a), elements(b)) } {
        (Ok(x), Ok(y)) => (x, y),
        (Err(t), _) | (_, Err(t)) => return Ret::throw(t),
    };
    for &p in &x {
        for &q in &y {
            let same = if p == 0 { q == 0 } else {
                let r = unsafe { jlang::object_equals_dispatch(p, q) };
                if r.thrown != 0 {
                    return r;
                }
                r.value != 0
            };
            if same {
                return Ret::of(0);
            }
        }
    }
    Ret::of(1)
}
