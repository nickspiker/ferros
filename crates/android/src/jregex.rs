//! java.util.regex as Keep's launch path reaches it (docs/APK.md "Patterns"): `Pattern` and `Matcher` over fancy-regex, a backtracking engine that takes Java's syntax as Keep writes it (possessive quantifiers, look-behind of varying length, back-references, named groups).
//! A Java string is UTF-16 and the engine reads UTF-8: the input is converted once per `Matcher` and every index the app sees (`start`, `end`, `find(int)`) is the UTF-16 one, mapped thru a table of the input's char boundaries.
//! Where Java's and the engine's syntax part, the engine's stands and says so as a PatternSyntaxException: `\w`, `\d` and `\s` are Unicode's classes here where Java's are ASCII's unless asked, and `$` without MULTILINE matches only at the very end where Java's also matches before a final line break.

use crate::object::{self, set_word, word};
use crate::{Ret, abi, jstring};
use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec::Vec;
use fancy_regex::Regex;

/// Java's flag bits (`Pattern.CASE_INSENSITIVE` and the rest) and the inline flag each is.
const FLAGS: [(i64, char); 4] = [(2, 'i'), (4, 'x'), (8, 'm'), (32, 's')];

/// A compiled pattern: the engine's regex, and the anchored forms `matches` and `lookingAt` need, made at first use.
pub struct Compiled {
    source: String,
    re: Regex,
    whole: Option<Regex>,
    start: Option<Regex>,
}

/// `Pattern`'s area: word 0 its pattern (a string), word 1 its flags, word 2 its `Compiled` (a Rust box, freed with it).
const P_TEXT: usize = 0;
const P_FLAGS: usize = 1;
const P_COMPILED: usize = 2;
/// The words of a Pattern's area that hold references, for the collector.
pub const PATTERN_REFS: u8 = 1 << P_TEXT;

/// `Matcher`'s area: word 0 its pattern, word 1 its input (a CharSequence), word 2 its `State` (a Rust box, freed with it).
const M_PATTERN: usize = 0;
const M_INPUT: usize = 1;
const M_STATE: usize = 2;
/// The words of a Matcher's area that hold references, for the collector.
pub const MATCHER_REFS: u8 = (1 << M_PATTERN) | (1 << M_INPUT);

/// A matcher's state: the input as UTF-8 with its UTF-16 index at each char boundary (and at the end), the last match's groups as UTF-8 byte ranges, where the next `find` starts, and where `appendReplacement` last stopped.
pub struct State {
    text: String,
    u16_at: Vec<(usize, usize)>,
    groups: Option<Vec<Option<(usize, usize)>>>,
    next: usize,
    last_empty: bool,
}

impl State {
    fn new(units: &[u16]) -> State {
        let mut text = String::with_capacity(units.len());
        let mut u16_at = Vec::with_capacity(units.len() + 1);
        let mut k = 0;
        for c in char::decode_utf16(units.iter().copied()) {
            u16_at.push((text.len(), k));
            k += c.as_ref().map_or(1, |x| x.len_utf16());
            let ch = c.unwrap_or('\u{FFFD}');
            text.push(ch);
        }
        u16_at.push((text.len(), k));
        State { text, u16_at, groups: None, next: 0, last_empty: false }
    }
    /// The UTF-16 index of a UTF-8 offset (a char boundary the engine gave).
    /// The table's first entry is (0, 0) and every offset asked is at least 0, so a miss lands past an entry and `k - 1` is one.
    fn u16_of(&self, byte: usize) -> usize {
        match self.u16_at.binary_search_by_key(&byte, |p| p.0) {
            Ok(k) => self.u16_at[k].1,
            Err(k) => self.u16_at[k - 1].1,
        }
    }
    /// The UTF-8 offset of a UTF-16 index (the nearest boundary at or before it).
    fn byte_of(&self, u: usize) -> usize {
        match self.u16_at.binary_search_by_key(&u, |p| p.1) {
            Ok(k) => self.u16_at[k].0,
            Err(k) => self.u16_at[k - 1].0,
        }
    }
}

fn syntax_error(source: &str, e: &fancy_regex::Error) -> i64 {
    object::throw_named("java.util.regex.PatternSyntaxException", jstring::from_str(&alloc::format!("{e} near index 0\n{source}")))
}

/// The engine's source for a Java pattern and its flags: the flags as an inline group in front.
fn with_flags(pattern: &str, flags: i64) -> String {
    let inline: String = FLAGS.iter().filter(|(b, _)| flags & b != 0).map(|(_, c)| *c).collect();
    if inline.is_empty() { String::from(pattern) } else { alloc::format!("(?{inline}){pattern}") }
}

unsafe fn compiled<'a>(p: i64) -> &'a mut Compiled {
    unsafe { &mut *(word(p, P_COMPILED) as *mut Compiled) }
}
/// A Pattern's compiled regex freed (the collector, when the Pattern dies).
pub unsafe fn free_pattern(p: i64) {
    let c = unsafe { word(p, P_COMPILED) } as *mut Compiled;
    if !c.is_null() {
        drop(unsafe { Box::from_raw(c) });
        unsafe { set_word(p, P_COMPILED, 0) };
    }
}
unsafe fn state<'a>(m: i64) -> &'a mut State {
    unsafe { &mut *(word(m, M_STATE) as *mut State) }
}
/// A Matcher's state freed (the collector, when the Matcher dies).
pub unsafe fn free_matcher(m: i64) {
    let s = unsafe { word(m, M_STATE) } as *mut State;
    if !s.is_null() {
        drop(unsafe { Box::from_raw(s) });
        unsafe { set_word(m, M_STATE, 0) };
    }
}

/// `Pattern.compile(Ljava/lang/String;)Ljava/util/regex/Pattern;`, `compile(Ljava/lang/String;I)…`: compiled now, a PatternSyntaxException for a pattern the engine refuses.
pub unsafe fn compile(pattern: i64) -> Ret {
    unsafe { compile_flags(pattern, 0) }
}
pub unsafe fn compile_flags(pattern: i64, flags: i64) -> Ret {
    if pattern == 0 {
        return Ret::throw(object::throw(abi::NULL_POINTER));
    }
    let text = unsafe { jstring::to_rust(pattern) };
    let source = with_flags(&text, flags);
    let re = match Regex::new(&source) {
        Ok(r) => r,
        Err(e) => return Ret::throw(syntax_error(&text, &e)),
    };
    let p = object::new(object::id_named("java.util.regex.Pattern"));
    unsafe {
        set_word(p, P_TEXT, pattern);
        set_word(p, P_FLAGS, flags);
        set_word(p, P_COMPILED, Box::into_raw(Box::new(Compiled { source, re, whole: None, start: None })) as i64);
    }
    Ret::of(p)
}
/// `Pattern.pattern()Ljava/lang/String;` (and `toString()`), `flags()I`.
pub unsafe fn pattern_text(this: i64) -> Ret {
    Ret::of(unsafe { word(this, P_TEXT) })
}
pub unsafe fn pattern_flags(this: i64) -> Ret {
    Ret::of(unsafe { word(this, P_FLAGS) })
}
/// `Pattern.quote(Ljava/lang/String;)Ljava/lang/String;`: a pattern that matches the text literally (every character the engine treats specially escaped; the engine has no `\Q…\E`).
pub unsafe fn quote(s: i64) -> Ret {
    if s == 0 {
        return Ret::throw(object::throw(abi::NULL_POINTER));
    }
    Ret::of(jstring::from_str(&fancy_regex::escape(&unsafe { jstring::to_rust(s) })))
}

/// `Pattern.matcher(Ljava/lang/CharSequence;)Ljava/util/regex/Matcher;`.
pub unsafe fn matcher(this: i64, input: i64) -> Ret {
    if input == 0 {
        return Ret::throw(object::throw(abi::NULL_POINTER));
    }
    let m = object::new(object::id_named("java.util.regex.Matcher"));
    let units = unsafe { jstring::sequence(input) };
    unsafe {
        set_word(m, M_PATTERN, this);
        set_word(m, M_INPUT, input);
        set_word(m, M_STATE, Box::into_raw(Box::new(State::new(&units))) as i64);
    }
    Ret::of(m)
}
/// `Pattern.matches(Ljava/lang/String;Ljava/lang/CharSequence;)Z`.
pub unsafe fn pattern_matches(regex: i64, input: i64) -> Ret {
    let p = unsafe { compile(regex) };
    if p.thrown != 0 {
        return p;
    }
    let m = unsafe { matcher(p.value, input) };
    if m.thrown != 0 {
        return m;
    }
    unsafe { matches(m.value) }
}

/// Which anchored form a search uses.
#[derive(Clone, Copy)]
enum Anchor {
    None,
    Whole,
    Start,
}
/// One search of the matcher's input from byte `from`: the groups found are kept (None for no match); a thrown word where the engine gave up (its backtracking limit).
unsafe fn search(m: i64, from: usize, anchor: Anchor) -> Result<bool, i64> {
    let c = unsafe { compiled(word(m, M_PATTERN)) };
    let re: &Regex = match anchor {
        Anchor::None => &c.re,
        Anchor::Whole => {
            if c.whole.is_none() {
                c.whole = Some(Regex::new(&alloc::format!("\\A(?:{})\\z", c.source)).map_err(|e| syntax_error(&c.source, &e))?);
            }
            c.whole.as_ref().unwrap()
        }
        Anchor::Start => {
            if c.start.is_none() {
                c.start = Some(Regex::new(&alloc::format!("\\A(?:{})", c.source)).map_err(|e| syntax_error(&c.source, &e))?);
            }
            c.start.as_ref().unwrap()
        }
    };
    let s = unsafe { state(m) };
    let found = re.captures_from_pos(&s.text, from).map_err(|e| object::throw_named("java.lang.IllegalStateException", jstring::from_str(&alloc::format!("{e}"))))?;
    match found {
        Some(caps) => {
            let groups: Vec<Option<(usize, usize)>> = (0..caps.len()).map(|k| caps.get(k).map(|g| (g.start(), g.end()))).collect();
            let (a, b) = groups[0].unwrap();
            s.next = b;
            s.last_empty = a == b;
            s.groups = Some(groups);
            Ok(true)
        }
        None => {
            s.groups = None;
            Ok(false)
        }
    }
}
fn ret(r: Result<bool, i64>) -> Ret {
    match r {
        Ok(b) => Ret::of(b as i64),
        Err(t) => Ret::throw(t),
    }
}
/// `Matcher.matches()Z`: the whole input.
pub unsafe fn matches(this: i64) -> Ret {
    ret(unsafe { search(this, 0, Anchor::Whole) })
}
/// `Matcher.lookingAt()Z`: from the start, not needing the whole.
pub unsafe fn looking_at(this: i64) -> Ret {
    ret(unsafe { search(this, 0, Anchor::Start) })
}
/// `Matcher.find()Z`: the next match after the last (one char on after an empty one, as Java's).
pub unsafe fn find(this: i64) -> Ret {
    let s = unsafe { state(this) };
    let mut from = s.next;
    if s.last_empty && s.groups.is_some() {
        if from >= s.text.len() {
            s.groups = None;
            return Ret::of(0);
        }
        from += s.text[from..].chars().next().map_or(1, |c| c.len_utf8());
    }
    ret(unsafe { search(this, from, Anchor::None) })
}
/// `Matcher.find(I)Z`: reset, then the first match at or after UTF-16 index `start`; IndexOutOfBoundsException outside the input.
/// WHY the test: the index is the app's; Java throws for one outside the input.
pub unsafe fn find_from(this: i64, start: i64) -> Ret {
    let s = unsafe { state(this) };
    let len = s.u16_at.last().map_or(0, |p| p.1) as i64;
    if start < 0 || start > len {
        return Ret::throw(object::throw(abi::INDEX_OUT_OF_BOUNDS));
    }
    let from = s.byte_of(start as usize);
    s.last_empty = false;
    ret(unsafe { search(this, from, Anchor::None) })
}
/// `Matcher.reset()Ljava/util/regex/Matcher;`, `reset(Ljava/lang/CharSequence;)…`.
pub unsafe fn reset(this: i64) -> Ret {
    let s = unsafe { state(this) };
    s.groups = None;
    s.next = 0;
    s.last_empty = false;
    Ret::of(this)
}
pub unsafe fn reset_input(this: i64, input: i64) -> Ret {
    if input == 0 {
        return Ret::throw(object::throw(abi::NULL_POINTER));
    }
    let units = unsafe { jstring::sequence(input) };
    unsafe {
        free_matcher(this);
        set_word(this, M_INPUT, input);
        set_word(this, M_STATE, Box::into_raw(Box::new(State::new(&units))) as i64);
    }
    Ret::of(this)
}
/// The last match's group `k` as a byte range: IllegalStateException with no match, IndexOutOfBoundsException for a group the pattern has not (Java's).
/// WHY the test: the group number is the app's.
unsafe fn group_range(this: i64, k: i64) -> Result<Option<(usize, usize)>, i64> {
    let s = unsafe { state(this) };
    let Some(g) = &s.groups else { return Err(object::throw_named("java.lang.IllegalStateException", jstring::from_str("No match found"))) };
    if k < 0 || k as usize >= g.len() {
        return Err(object::throw(abi::INDEX_OUT_OF_BOUNDS));
    }
    Ok(g[k as usize])
}
/// `Matcher.group()Ljava/lang/String;`, `group(I)…` (null for a group that took no part), `group(Ljava/lang/String;)…`.
pub unsafe fn group(this: i64) -> Ret {
    unsafe { group_at(this, 0) }
}
pub unsafe fn group_at(this: i64, k: i64) -> Ret {
    match unsafe { group_range(this, k) } {
        Ok(Some((a, b))) => Ret::of(jstring::from_str(&unsafe { state(this) }.text[a..b])),
        Ok(None) => Ret::of(0),
        Err(t) => Ret::throw(t),
    }
}
pub unsafe fn group_named(this: i64, name: i64) -> Ret {
    if name == 0 {
        return Ret::throw(object::throw(abi::NULL_POINTER));
    }
    let n = unsafe { jstring::to_rust(name) };
    let c = unsafe { compiled(word(this, M_PATTERN)) };
    match c.re.capture_names().position(|x| x == Some(n.as_str())) {
        Some(k) => unsafe { group_at(this, k as i64) },
        None => Ret::throw(object::throw(abi::ILLEGAL_ARGUMENT)),
    }
}
/// `Matcher.groupCount()I`.
pub unsafe fn group_count(this: i64) -> Ret {
    Ret::of(unsafe { compiled(word(this, M_PATTERN)) }.re.captures_len() as i64 - 1)
}
/// `Matcher.start()I`, `start(I)I`, `end()I`, `end(I)I`: UTF-16 indices; -1 for a group that took no part.
pub unsafe fn start(this: i64) -> Ret {
    unsafe { start_at(this, 0) }
}
pub unsafe fn start_at(this: i64, k: i64) -> Ret {
    match unsafe { group_range(this, k) } {
        Ok(Some((a, _))) => Ret::of(unsafe { state(this) }.u16_of(a) as i64),
        Ok(None) => Ret::of(-1),
        Err(t) => Ret::throw(t),
    }
}
pub unsafe fn end(this: i64) -> Ret {
    unsafe { end_at(this, 0) }
}
pub unsafe fn end_at(this: i64, k: i64) -> Ret {
    match unsafe { group_range(this, k) } {
        Ok(Some((_, b))) => Ret::of(unsafe { state(this) }.u16_of(b) as i64),
        Ok(None) => Ret::of(-1),
        Err(t) => Ret::throw(t),
    }
}

/// A Java replacement string applied to the last match: `$n` and `${name}` its groups, `\x` the character x itself, the rest as it is; an IllegalArgumentException for a reference to a group the pattern has not (Java's).
unsafe fn replacement(this: i64, repl: &str) -> Result<String, i64> {
    let s = unsafe { state(this) };
    let g = s.groups.as_ref().unwrap();
    let c = unsafe { compiled(word(this, M_PATTERN)) };
    let mut out = String::new();
    let mut it = repl.chars().peekable();
    while let Some(ch) = it.next() {
        match ch {
            '\\' => match it.next() {
                Some(x) => out.push(x),
                None => return Err(object::throw_named("java.lang.IllegalArgumentException", jstring::from_str("character to be escaped is missing"))),
            },
            '$' => {
                let k = if it.peek() == Some(&'{') {
                    it.next();
                    let mut name = String::new();
                    for x in it.by_ref() {
                        if x == '}' {
                            break;
                        }
                        name.push(x);
                    }
                    c.re.capture_names().position(|x| x == Some(name.as_str())).ok_or_else(|| object::throw_named("java.lang.IllegalArgumentException", jstring::from_str(&alloc::format!("No group with name {{{name}}}"))))?
                } else {
                    // Java takes the longest number that is still a group of the pattern.
                    let first = it.next().and_then(|x| x.to_digit(10)).ok_or_else(|| object::throw_named("java.lang.IllegalArgumentException", jstring::from_str("Illegal group reference")))? as usize;
                    if first >= g.len() {
                        return Err(object::throw(abi::INDEX_OUT_OF_BOUNDS));
                    }
                    let mut k = first;
                    while let Some(d) = it.peek().and_then(|x| x.to_digit(10)) {
                        let longer = k * 10 + d as usize;
                        if longer >= g.len() {
                            break;
                        }
                        k = longer;
                        it.next();
                    }
                    k
                };
                if let Some(Some((a, b))) = g.get(k) {
                    out.push_str(&s.text[*a..*b]);
                }
            }
            x => out.push(x),
        }
    }
    Ok(out)
}
/// `Matcher.replaceAll(Ljava/lang/String;)Ljava/lang/String;`, `replaceFirst(…)…`: the input with each (or the first) match replaced, the matcher reset first (Java's).
pub unsafe fn replace_all(this: i64, repl: i64) -> Ret {
    unsafe { replace(this, repl, true) }
}
pub unsafe fn replace_first(this: i64, repl: i64) -> Ret {
    unsafe { replace(this, repl, false) }
}
unsafe fn replace(this: i64, repl: i64, all: bool) -> Ret {
    if repl == 0 {
        return Ret::throw(object::throw(abi::NULL_POINTER));
    }
    let r = unsafe { jstring::to_rust(repl) };
    unsafe { reset(this) };
    let mut out = String::new();
    let mut copied = 0;
    loop {
        let f = unsafe { find(this) };
        if f.thrown != 0 {
            return f;
        }
        if f.value == 0 {
            break;
        }
        let (a, b) = unsafe { state(this) }.groups.as_ref().unwrap()[0].unwrap();
        out.push_str(&unsafe { state(this) }.text[copied..a]);
        match unsafe { replacement(this, &r) } {
            Ok(x) => out.push_str(&x),
            Err(t) => return Ret::throw(t),
        }
        copied = b;
        if !all {
            break;
        }
    }
    out.push_str(&unsafe { state(this) }.text[copied..]);
    unsafe { reset(this) };
    Ret::of(jstring::from_str(&out))
}

/// `Pattern.split(Ljava/lang/CharSequence;)[Ljava/lang/String;`, `split(Ljava/lang/CharSequence;I)…`: Java's split: the pieces between matches, a zero-width match at the start giving no leading empty piece, and with a limit of 0 the trailing empty pieces dropped.
pub unsafe fn split(this: i64, input: i64) -> Ret {
    unsafe { split_limit(this, input, 0) }
}
pub unsafe fn split_limit(this: i64, input: i64, limit: i64) -> Ret {
    let m = unsafe { matcher(this, input) };
    if m.thrown != 0 {
        return m;
    }
    let m = m.value;
    let mut pieces: Vec<String> = Vec::new();
    let mut at = 0;
    loop {
        if limit > 0 && pieces.len() as i64 == limit - 1 {
            break;
        }
        let f = unsafe { find(m) };
        if f.thrown != 0 {
            return f;
        }
        if f.value == 0 {
            break;
        }
        let (a, b) = unsafe { state(m) }.groups.as_ref().unwrap()[0].unwrap();
        if a == 0 && b == 0 {
            continue;
        }
        pieces.push(String::from(&unsafe { state(m) }.text[at..a]));
        at = b;
    }
    let text_len = unsafe { state(m) }.text.len();
    pieces.push(String::from(&unsafe { state(m) }.text[at..text_len]));
    if limit == 0 {
        while pieces.len() > 1 && pieces.last().is_some_and(|p| p.is_empty()) {
            pieces.pop();
        }
    }
    let a = object::new_array(object::id_named("[Ljava.lang.String;"), pieces.len(), 8);
    for (k, p) in pieces.iter().enumerate() {
        unsafe { set_word(a, 1 + k, jstring::from_str(p)) };
    }
    Ret::of(a)
}

/// `String.matches(Ljava/lang/String;)Z`, `replaceAll(Ljava/lang/String;Ljava/lang/String;)…`, `replaceFirst(…)…`: Java's, thru a pattern compiled for the call.
pub unsafe fn string_matches(this: i64, regex: i64) -> Ret {
    unsafe { pattern_matches(regex, this) }
}
pub unsafe fn string_replace_all(this: i64, regex: i64, repl: i64) -> Ret {
    unsafe { string_replace(this, regex, repl, true) }
}
pub unsafe fn string_replace_first(this: i64, regex: i64, repl: i64) -> Ret {
    unsafe { string_replace(this, regex, repl, false) }
}
unsafe fn string_replace(this: i64, regex: i64, repl: i64, all: bool) -> Ret {
    let p = unsafe { compile(regex) };
    if p.thrown != 0 {
        return p;
    }
    let m = unsafe { matcher(p.value, this) };
    if m.thrown != 0 {
        return m;
    }
    unsafe { replace(m.value, repl, all) }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The patterns Keep compiles first, and Java's answers for them: groups and their UTF-16 places, find after an empty match, replacement references, split.
    #[test]
    fn patterns_answer_as_java_does() {
        let s = |t: &str| jstring::from_str(t);
        let text = |r: Ret| unsafe { jstring::to_rust(r.value) };
        unsafe {
            // Possessive quantifiers and a look-behind of varying length (Keep's own patterns) compile.
            assert_eq!(compile(s("\\|ID\\|([^|]+)\\|:?+(.*)")).thrown, 0);
            assert_eq!(compile(s("(.*)(?<!https?:\\/)(?:\\/[\\w]+$)")).thrown, 0);
            assert!(compile(s("(unclosed")).thrown != 0);
            // Groups, and UTF-16 places past a character outside the BMP.
            let p = compile(s("([a-z]+)=(\\d+)")).value;
            let m = matcher(p, s("\u{1F600}ab=12;cd=3")).value;
            assert_eq!(find(m).value, 1);
            assert_eq!(text(group_at(m, 1)), "ab");
            assert_eq!((start(m).value, end(m).value), (2, 7));
            assert_eq!(group_count(m).value, 2);
            assert_eq!(find(m).value, 1);
            assert_eq!(text(group_at(m, 2)), "3");
            assert_eq!(find(m).value, 0);
            assert!(group(m).thrown != 0);
            // matches is the whole input, lookingAt its start.
            let m2 = matcher(p, s("ab=12;")).value;
            assert_eq!(matches(m2).value, 0);
            assert_eq!(looking_at(m2).value, 1);
            // Replacement references and escapes.
            let m3 = matcher(p, s("ab=12;cd=3")).value;
            assert_eq!(text(replace_all(m3, s("$2:$1\\$"))), "12:ab$;3:cd$");
            // An empty match moves one on.
            let e = compile(s("x*")).value;
            assert_eq!(text(replace_all(matcher(e, s("abc")).value, s("-"))), "-a-b-c-");
            // Split, Java's trailing empties dropped.
            let comma = compile(s(",")).value;
            let parts = split(comma, s("a,b,,c,,")).value;
            let got: Vec<String> = (0..crate::object::word(parts, 0) as usize).map(|k| jstring::to_rust(crate::object::word(parts, 1 + k))).collect();
            assert_eq!(got, ["a", "b", "", "c"]);
        }
    }
}
