//! The collector (docs/APK.md "The collector"): stop the world, mark and sweep, nothing moved, over the Java heap of the app it is linked into.
//!
//! The heap is pages of `PAGE` bytes from the library's own heap (ArcHeap, growing the arc), each one size class (powers of two, `1 << MIN_LOG2` to `1 << MAX_LOG2` bytes), and a chunk of its own for each bigger object; the chunks are kept sorted, so whether a word is an object of the heap is a binary search, its slot's start and a nonzero header.
//! A free slot's word 0 is zero and its word 1 the next free slot of its class; an allocation pops one and zeroes it.
//! An allocation whose class has no free slot collects first when the heap holds `trigger` bytes, then takes a new page if the class still has none: the heap grows as the app needs, the trigger after each collection twice what stayed live.
//! The roots: the compiled code's shadow stack (each frame [the previous frame][its slot count][its slots], toka's dex/compile.rs), the statics of reference type, and the host's handles (`root`); objects are scanned by their class's reference map (toka's class table) and, for a library class, by the library's own layout of its area.

use crate::abi;
use alloc::vec::Vec;
use core::alloc::Layout;

/// A page's bytes: one size class's slots.
pub const PAGE: usize = 1 << 16;
/// The smallest slot (an object's header and one word, the free list's link), and the largest a page holds; a bigger object is a chunk of its own.
pub const MIN_LOG2: u32 = 4;
pub const MAX_LOG2: u32 = 13;
const CLASSES: usize = (MAX_LOG2 - MIN_LOG2 + 1) as usize;
/// The heap's bytes before the first collection (one page): a tuning knob, never a limit (docs/NO-CEILINGS.md), so an app that keeps little never collects.
pub const FIRST_TRIGGER: usize = PAGE;
/// Every chunk's alignment: an object's words, and the q-register copies of an array.
const ALIGN: usize = 16;

/// A class id's library class, by `abi::LIBRARY_CLASSES` index, or `NOT_LIBRARY`.
const NOT_LIBRARY: u8 = u8::MAX;

/// A run of the heap: a page of one size class (`log2` its slot's), or one big object (`log2` 0).
#[derive(Clone, Copy, Debug)]
struct Chunk {
    start: usize,
    end: usize,
    log2: u32,
}

/// What the collector reads of the app: the class table, each class id's library class, the shadow stack's top cell, the statics and which of them are references.
pub struct Types {
    pub table: usize,
    pub lib: Vec<u8>,
    pub shadow: usize,
    pub statics: usize,
    pub static_refs: Vec<u32>,
}

impl Types {
    /// From the app table toka emitted, at its address.
    ///
    /// # Safety
    /// `app` is the app table of the image this library is linked into.
    pub unsafe fn from_app(app: usize) -> Types {
        let u32_at = |off: usize| unsafe { ((app + off) as *const u32).read() };
        let addr = |off: usize| app.wrapping_add(u32_at(off) as i32 as isize as usize);
        let count = u32_at(abi::APP_CLASS_COUNT) as usize;
        // The library classes' ids, then the library's own classes' (abi.rs `OWN_CLASSES`), whose kinds follow `LIBRARY_CLASSES`' in the same numbering.
        let ids: Vec<u32> = (0..abi::LIBRARY_CLASSES.len()).map(|k| u32_at(abi::APP_LIBRARY_IDS + 4 * k)).chain((0..abi::OWN_CLASSES.len()).map(|k| u32_at(abi::APP_OWN_IDS + 4 * k))).collect();
        let list = app + u32_at(abi::APP_STATIC_REFS) as usize;
        let n = unsafe { (list as *const u32).read() } as usize;
        let static_refs = (0..n).map(|k| unsafe { ((list + 4 + 4 * k) as *const u32).read() }).collect();
        let table = addr(abi::APP_CLASSES);
        let lib = unsafe { library_kinds(table, count, &ids) };
        Types { table, lib, shadow: addr(abi::APP_SHADOW), statics: addr(abi::APP_STATICS), static_refs }
    }
}

/// The method class `class` runs for library dispatch index `d` (docs/APK.md "Library dispatch", toka's class table `CLASS_OVERRIDES`): its address, or None where the class has no override for it.
/// The list is sorted by index (toka emits it so), searched by halving.
///
/// # Safety
/// `table` is the class table toka emitted, `class` one of its class ids.
pub unsafe fn override_of(table: usize, class: usize, d: u32) -> Option<usize> {
    let e = table + class * abi::CLASS_ENTRY;
    let off = unsafe { ((e + abi::CLASS_OVERRIDES) as *const i32).read() };
    if off == 0 {
        return None;
    }
    let list = table.wrapping_add(off as isize as usize);
    let n = unsafe { (list as *const u32).read() } as usize;
    let pair = |k: usize| unsafe { ((list + 8 + 8 * k) as *const u32).read() };
    let (mut lo, mut hi) = (0, n);
    while lo < hi {
        let mid = (lo + hi) >> 1;
        let at = pair(mid);
        if at == d {
            let rel = unsafe { ((list + 12 + 8 * mid) as *const i32).read() };
            return Some(table.wrapping_add(rel as isize as usize));
        }
        if at < d { lo = mid + 1 } else { hi = mid }
    }
    None
}

/// The library's own classes' kinds, after `LIBRARY_CLASSES`' (abi.rs `OWN_CLASSES`).
const OWN: usize = abi::LIBRARY_CLASSES.len();

/// Each class id's library class: up its chain in the class table to the first id the app table names for a library class (a library class's own superclass is 0 there, so the walk ends at it or at Object's 0).
///
/// # Safety
/// `table` is a class table of `count` entries (abi.rs `CLASS_ENTRY`), every superclass id in it below `count`, its chains without cycles (toka refuses one).
pub unsafe fn library_kinds(table: usize, count: usize, ids: &[u32]) -> Vec<u8> {
    let sup = |c: u32| unsafe { ((table + c as usize * abi::CLASS_ENTRY + abi::CLASS_SUPER) as *const u32).read() };
    (0..count as u32)
        .map(|c| {
            let mut x = c;
            while x != 0 {
                if let Some(k) = ids.iter().position(|&id| id == x) {
                    return k as u8;
                }
                x = sup(x);
            }
            NOT_LIBRARY
        })
        .collect()
}

/// One collection's numbers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    /// Collections so far, this one counted.
    pub collections: u64,
    pub live_bytes: usize,
    pub live_objects: usize,
    pub freed_bytes: usize,
    pub freed_objects: usize,
    /// The heap's bytes in chunks after the sweep.
    pub heap_bytes: usize,
    /// The collection's time in the clock's ticks (0 without a clock).
    pub ticks: u64,
}

pub struct Heap {
    chunks: Vec<Chunk>,
    free: [usize; CLASSES],
    bytes: usize,
    /// Bytes the heap's objects hold outside it (a bitmap's buffer), counted with `bytes` against the trigger, so dropped pictures are collected as their memory piles up.
    external: usize,
    trigger: usize,
    types: Option<Types>,
    roots: Vec<i64>,
    stack: Vec<usize>,
    pub stats: Stats,
    /// Told each collection's numbers (the host's console line).
    pub report: Option<fn(&Stats)>,
    /// The clock a collection is timed by.
    pub now: Option<fn() -> u64>,
}

/// The header's word.
///
/// # Safety
/// `p` is a slot of the heap.
unsafe fn word(p: usize, k: usize) -> u64 {
    unsafe { ((p + 8 * k) as *const u64).read() }
}

/// # Safety
/// As `word`.
unsafe fn set(p: usize, k: usize, v: u64) {
    unsafe { ((p + 8 * k) as *mut u64).write(v) }
}

impl Heap {
    pub const fn new() -> Heap {
        Heap { chunks: Vec::new(), free: [0; CLASSES], bytes: 0, external: 0, trigger: FIRST_TRIGGER, types: None, roots: Vec::new(), stack: Vec::new(), stats: Stats { collections: 0, live_bytes: 0, live_objects: 0, freed_bytes: 0, freed_objects: 0, heap_bytes: 0, ticks: 0 }, report: None, now: None }
    }

    /// What the collector reads of the app; until it is set, allocations never collect (the host sets it before the activity is made).
    pub fn set_types(&mut self, t: Types) {
        self.types = Some(t);
    }

    /// The heap's bytes in chunks.
    pub fn bytes(&self) -> usize {
        self.bytes
    }

    /// Bytes an object of the heap now holds outside it.
    pub fn external_add(&mut self, bytes: usize) {
        self.external += bytes;
    }

    /// Whether the heap, with what its objects hold outside it, has reached the trigger.
    fn due(&self) -> bool {
        self.bytes + self.external >= self.trigger
    }

    /// Keep `obj` alive until `unroot` (the host's handles, and an object a library member holds across a second allocation).
    pub fn root(&mut self, obj: i64) {
        self.roots.push(obj);
    }

    /// Let go of the last `root` of `obj`.
    pub fn unroot(&mut self, obj: i64) {
        if let Some(k) = self.roots.iter().rposition(|&r| r == obj) {
            self.roots.swap_remove(k);
        }
    }

    /// A new object of `bytes`, zeroed, 16-aligned: from its class's free list, after a collection where the list is empty and the heap holds its trigger (never with `quiet`), else from a new page.
    pub fn alloc(&mut self, bytes: usize, quiet: bool) -> usize {
        if bytes > 1 << MAX_LOG2 {
            return self.alloc_large(bytes, quiet);
        }
        // WHY the floor: a free slot holds its zero header and the free list's link, so no class is smaller than two words; an object of 8 bytes (java.lang.Object) or fewer takes the smallest.
        let log2 = bytes.max(1 << MIN_LOG2).next_power_of_two().trailing_zeros();
        let c = (log2 - MIN_LOG2) as usize;
        if self.free[c] == 0 {
            if !quiet && self.due() {
                self.collect();
            }
            if self.free[c] == 0 {
                self.add_page(log2);
            }
        }
        let p = self.free[c];
        unsafe {
            self.free[c] = word(p, 1) as usize;
            core::ptr::write_bytes(p as *mut u8, 0, 1 << log2);
        }
        p
    }

    fn alloc_large(&mut self, bytes: usize, quiet: bool) -> usize {
        if !quiet && self.due() {
            self.collect();
        }
        let size = bytes.next_multiple_of(ALIGN);
        let p = Self::take(size);
        unsafe { core::ptr::write_bytes(p as *mut u8, 0, size) };
        self.insert(Chunk { start: p, end: p + size, log2: 0 });
        p
    }

    /// `size` bytes from the library's heap: running out is its refusal, the process ending with its line, never a guessed ceiling.
    fn take(size: usize) -> usize {
        let layout = Layout::from_size_align(size, ALIGN).unwrap();
        let p = unsafe { alloc::alloc::alloc(layout) };
        if p.is_null() {
            alloc::alloc::handle_alloc_error(layout);
        }
        p as usize
    }

    fn give_back(c: Chunk) {
        unsafe { alloc::alloc::dealloc(c.start as *mut u8, Layout::from_size_align(c.end - c.start, ALIGN).unwrap()) };
    }

    fn insert(&mut self, c: Chunk) {
        let at = self.chunks.partition_point(|x| x.start < c.start);
        self.chunks.insert(at, c);
        self.bytes += c.end - c.start;
    }

    /// A new page of slots of `1 << log2` bytes, every slot free, threaded onto its class's list in address order.
    fn add_page(&mut self, log2: u32) {
        let p = Self::take(PAGE);
        let slot = 1usize << log2;
        let c = (log2 - MIN_LOG2) as usize;
        let mut next = self.free[c];
        for k in (0..PAGE / slot).rev() {
            let s = p + k * slot;
            unsafe {
                set(s, 0, 0);
                set(s, 1, next as u64);
            }
            next = s;
        }
        self.free[c] = next;
        self.insert(Chunk { start: p, end: p + PAGE, log2 });
    }

    /// Whether `p` is an object of the heap now: in a chunk, at a slot's start, its header written.
    fn object(&self, p: usize) -> bool {
        let k = self.chunks.partition_point(|c| c.start <= p);
        if k == 0 {
            return false;
        }
        let c = self.chunks[k - 1];
        if p >= c.end {
            return false;
        }
        let at_start = if c.log2 == 0 { p == c.start } else { (p - c.start) & ((1 << c.log2) - 1) == 0 };
        at_start && unsafe { word(p, 0) } != 0
    }

    /// Mark `r` and queue it for scanning, if it is an unmarked object of the heap; any other word (null, a string constant, a class object, a library static) is passed over.
    fn mark(&mut self, r: i64) {
        let p = r as usize;
        if !self.object(p) {
            return;
        }
        let h = unsafe { word(p, 0) };
        if h & abi::MARK != 0 {
            return;
        }
        unsafe { set(p, 0, h | abi::MARK) };
        self.stack.push(p);
    }

    /// Every reference `p` holds, marked: an array's elements where they are references, an app object's fields by its class's reference map, and a library class's area as the library lays it out.
    fn scan(&mut self, p: usize) {
        let Some(t) = &self.types else { return };
        let class = unsafe { word(p, 0) } as u32 as usize;
        let (table, kind) = (t.table, t.lib[class] as usize);
        let e = table + class * abi::CLASS_ENTRY;
        let field = |off: usize| unsafe { ((e + off) as *const u32).read() };
        let (size, elem, refs, flags) = (field(abi::CLASS_SIZE) as usize, field(abi::CLASS_ELEMENT), field(abi::CLASS_REFS) as i32, field(abi::CLASS_FLAGS));
        if elem != 0 {
            if flags & abi::FLAG_REF_ARRAY != 0 {
                let n = unsafe { word(p, 1) } as usize;
                for k in 0..n {
                    self.mark(unsafe { word(p, 2 + k) } as i64);
                }
            }
            return;
        }
        if refs != 0 {
            let map = table.wrapping_add(refs as isize as usize);
            let words = (size - abi::HEADER as usize) / 8;
            for w in 0..words {
                let bits = unsafe { ((map + 8 * (w >> 6)) as *const u64).read() };
                if bits >> (w & 63) & 1 != 0 {
                    self.mark(unsafe { word(p, 1 + w) } as i64);
                }
            }
        }
        // The area's words that hold references, by the library class the object is one of.
        let mask: u8 = match kind {
            abi::ACTIVITY => crate::app::ACTIVITY_REFS,
            abi::CONTEXT_WRAPPER | abi::APPLICATION => crate::app::WRAPPER_REFS,
            abi::THROWABLE => (1 << crate::jlang::MESSAGE) | (1 << crate::jlang::CAUSE),
            abi::ENUM => crate::util::ENUM_REFS,
            abi::ATOMIC_REFERENCE | abi::THREAD_LOCAL | abi::REFERENCE => crate::util::VALUE_REFS,
            abi::LOCALE => crate::util::LOCALE_REFS,
            // A handler's looper and callback (words 0 and 1); a TypedArray's theme (word 1).
            abi::HANDLER => 0b11,
            abi::TYPED_ARRAY => 0b10,
            abi::DRAWABLE => crate::drawable::REFS,
            abi::WINDOW => crate::widget::WINDOW_REFS,
            abi::LAYOUT_INFLATER => crate::inflate::REFS,
            abi::PACKAGE_INFO => crate::services::PACKAGE_INFO_REFS,
            abi::INTENT => crate::intent::INTENT_REFS,
            abi::COMPONENT_NAME => crate::intent::COMPONENT_REFS,
            abi::PROVIDER_INFO | abi::SERVICE_INFO | abi::ACTIVITY_INFO => crate::providers::INFO_REFS,
            abi::CONTENT_PROVIDER => crate::providers::PROVIDER_REFS,
            abi::THREAD => crate::concurrent::THREAD_REFS,
            abi::THREAD_POOL_EXECUTOR | abi::SCHEDULED_POOL | abi::ABSTRACT_EXECUTOR => crate::concurrent::EXECUTOR_REFS,
            abi::FUTURE_TASK => crate::concurrent::TASK_REFS,
            abi::SIMPLE_DATE_FORMAT => crate::jtime::FORMAT_REFS,
            abi::PATTERN => crate::jregex::PATTERN_REFS,
            abi::FILE => crate::jfile::FILE_REFS,
            abi::MESSAGE => crate::messages::MESSAGE_REFS,
            abi::PRIORITY_QUEUE => crate::deque::PRIORITY_REFS,
            abi::URI => crate::juri::URI_REFS,
            abi::BYTE_BUFFER => crate::jnio::BUFFER_REFS,
            abi::DELIVERY => crate::receivers::DELIVERY_REFS,
            abi::ASYNC_TASK => crate::concurrent::ASYNC_REFS,
            abi::THREAD_GROUP => crate::concurrent::GROUP_REFS,
            // An ApplicationInfo's meta-data Bundle (word 3).
            abi::APPLICATION_INFO => 1 << 3,
            abi::SIMPLE_ENTRY | abi::SIMPLE_IMMUTABLE_ENTRY => crate::jabstract::ENTRY_REFS,
            abi::URI_BUILDER => crate::juri::BUILDER_REFS,
            abi::MESSENGER => crate::messages::MESSENGER_REFS,
            abi::MATCHER => crate::jregex::MATCHER_REFS,
            k if k == OWN + abi::OWN_TASK => crate::concurrent::TASK_REFS,
            k if k == OWN + abi::OWN_EXECUTOR => crate::concurrent::EXECUTOR_REFS,
            // A reverse order's inner comparator (word 0).
            k if k == OWN + abi::OWN_REVERSE => 1,
            // A logger's name (word 0); a log record's level, message, logger name and thrown (words 0 to 3).
            abi::LOGGER => 0b1,
            abi::LOG_RECORD => 0b1111,
            k if k == OWN + abi::OWN_ITER || k == OWN + abi::OWN_VIEW => 1,
            k if k == OWN + abi::OWN_ENTRY => 0b111,
            // An editor's preferences (word 0).
            k if k == OWN + abi::OWN_PREFS_EDITOR => 1,
            _ => 0,
        };
        for w in 0..abi::AREA_WORDS {
            if mask >> w & 1 != 0 {
                self.mark(unsafe { word(p, 1 + w) } as i64);
            }
        }
        match kind {
            k if crate::widget::is_view_kind(k) => {
                self.mark(unsafe { crate::view::context(p as i64) });
                if let Some(s) = unsafe { crate::widget::state_if(p as i64) } {
                    let mut refs = Vec::new();
                    s.refs(|r| refs.push(r));
                    for r in refs {
                        self.mark(r);
                    }
                }
            }
            abi::TYPED_ARRAY => {
                for &r in unsafe { crate::resources::typed_strings(p as i64) } {
                    self.mark(r);
                }
            }
            abi::SPARSE_ARRAY | abi::LONG_SPARSE_ARRAY => {
                for &(_, v) in unsafe { crate::sparse::values(p as i64) } {
                    self.mark(v);
                }
            }
            abi::ARRAY_LIST | abi::COW_LIST | abi::ARRAY_DEQUE | abi::LINKED_LIST | abi::PRIORITY_QUEUE => {
                for &r in unsafe { crate::lang::elements(p as i64) } {
                    self.mark(r);
                }
            }
            abi::CANVAS => self.mark(unsafe { crate::canvas::target(p as i64) }),
            abi::ATOMIC_REFERENCE_ARRAY => {
                for &r in unsafe { crate::jutil::cells(p as i64) }.iter() {
                    self.mark(r);
                }
            }
            abi::HASH_MAP | abi::HASH_SET | abi::ENUM_MAP | abi::ENUM_SET | abi::WEAK_HASH_MAP | abi::BUNDLE | abi::COW_SET | abi::ARRAY_MAP | abi::ARRAY_SET => {
                for &(_, k, v) in unsafe { crate::collections::table(p as i64) }.iter() {
                    self.mark(k);
                    self.mark(v);
                }
            }
            _ => {}
        }
    }

    /// A dead object's library resources let go (an ArrayList's `Vec`, a bitmap's pixels).
    fn finalize(&mut self, p: usize, header: u64) {
        let Some(t) = &self.types else { return };
        match t.lib[header as u32 as usize] as usize {
            abi::ARRAY_LIST | abi::COW_LIST | abi::ARRAY_DEQUE | abi::LINKED_LIST | abi::PRIORITY_QUEUE => unsafe { crate::lang::free_list(p as i64) },
            abi::STRING_BUILDER => unsafe { crate::jstring::free_builder(p as i64) },
            abi::HASH_MAP | abi::HASH_SET | abi::ENUM_MAP | abi::ENUM_SET | abi::WEAK_HASH_MAP | abi::BUNDLE | abi::COW_SET | abi::ARRAY_MAP | abi::ARRAY_SET => unsafe { crate::collections::free_table(p as i64) },
            abi::BIT_SET => unsafe { crate::jutil::free_bits(p as i64) },
            abi::PATTERN => unsafe { crate::jregex::free_pattern(p as i64) },
            abi::FILE_OUTPUT | abi::FILE_INPUT => unsafe { crate::jfile::free_stream(p as i64) },
            abi::URI_MATCHER => unsafe { crate::juri::free_matcher(p as i64) },
            abi::SPARSE_ARRAY | abi::SPARSE_INT_ARRAY | abi::SPARSE_BOOLEAN_ARRAY | abi::LONG_SPARSE_ARRAY => unsafe { crate::sparse::free(p as i64) },
            abi::BIG_INTEGER => unsafe { crate::jbig::free(p as i64) },
            abi::INTENT_FILTER => unsafe { crate::receivers::free_filter(p as i64) },
            abi::MATCHER => unsafe { crate::jregex::free_matcher(p as i64) },
            abi::ATOMIC_REFERENCE_ARRAY => unsafe { crate::jutil::free_cells(p as i64) },
            abi::THEME => unsafe { crate::resources::free_theme(p as i64) },
            abi::CANVAS => unsafe { crate::canvas::free_saves(p as i64) },
            k if crate::widget::is_view_kind(k) => unsafe { crate::widget::free_state(p as i64) },
            k if k == OWN + abi::OWN_ATTRS => unsafe { crate::inflate::free_attrs(p as i64) },
            k if k == OWN + abi::OWN_PREFS_EDITOR => unsafe { crate::prefs::free_editor(p as i64) },
            abi::TYPED_ARRAY => unsafe { crate::resources::free_typed_array(p as i64) },
            abi::BITMAP => {
                let n = unsafe { crate::bitmap::free(p as i64) };
                self.external -= n;
            }
            _ => {}
        }
    }

    /// One collection: every root marked, everything they reach marked, then the sweep.
    pub fn collect(&mut self) {
        let Some(t) = &self.types else { return };
        let (shadow, statics, static_refs) = (t.shadow, t.statics, t.static_refs.clone());
        let t0 = self.now.map_or(0, |f| f());
        // The shadow stack, innermost frame first: [the previous frame][its slot count][its slots].
        let mut frame = unsafe { (shadow as *const usize).read() };
        while frame != 0 {
            // The count's low 32 bits; the method's index above them (abi.rs `FRAME_METHOD_SHIFT`).
            let n = unsafe { word(frame, 1) } as u32 as usize;
            for k in 0..n {
                self.mark(unsafe { word(frame, 2 + k) } as i64);
            }
            frame = unsafe { word(frame, 0) } as usize;
        }
        for s in static_refs {
            self.mark(unsafe { word(statics, s as usize) } as i64);
        }
        for k in 0..self.roots.len() {
            self.mark(self.roots[k]);
        }
        while let Some(p) = self.stack.pop() {
            self.scan(p);
        }
        let (live_objects, live_bytes, freed_objects, freed_bytes) = self.sweep();
        // The next collection when the heap holds twice what stayed live (with what its objects hold outside it), and no sooner than the first trigger: a policy of how often, which bounds nothing the app may use.
        self.trigger = (2 * (live_bytes + self.external)).max(FIRST_TRIGGER);
        let ticks = self.now.map_or(0, |f| f()) - t0;
        self.stats = Stats { collections: self.stats.collections + 1, live_bytes, live_objects, freed_bytes, freed_objects, heap_bytes: self.bytes, ticks };
        if let Some(r) = self.report {
            r(&self.stats);
        }
    }

    /// Every chunk swept: a marked object's mark cleared, a dead one finalised and freed; the free lists rebuilt; an empty page and a dead big object given back. Returns (live objects, live bytes, freed objects, freed bytes).
    fn sweep(&mut self) -> (usize, usize, usize, usize) {
        let (mut lo, mut lb, mut fo, mut fb) = (0, 0, 0, 0);
        self.free = [0; CLASSES];
        let mut k = 0;
        while k < self.chunks.len() {
            let c = self.chunks[k];
            if c.log2 == 0 {
                let h = unsafe { word(c.start, 0) };
                if h & abi::MARK != 0 {
                    unsafe { set(c.start, 0, h & !abi::MARK) };
                    lo += 1;
                    lb += c.end - c.start;
                    k += 1;
                } else {
                    self.finalize(c.start, h);
                    fo += 1;
                    fb += c.end - c.start;
                    self.bytes -= c.end - c.start;
                    self.chunks.remove(k);
                    Self::give_back(c);
                }
                continue;
            }
            let slot = 1usize << c.log2;
            let (mut head, mut tail, mut live) = (0usize, 0usize, 0usize);
            for s in (0..PAGE / slot).rev() {
                let p = c.start + s * slot;
                let h = unsafe { word(p, 0) };
                if h & abi::MARK != 0 {
                    unsafe { set(p, 0, h & !abi::MARK) };
                    live += 1;
                    continue;
                }
                if h != 0 {
                    self.finalize(p, h);
                    fo += 1;
                    fb += slot;
                }
                unsafe {
                    set(p, 0, 0);
                    set(p, 1, head as u64);
                }
                if head == 0 {
                    tail = p;
                }
                head = p;
            }
            if live == 0 {
                self.bytes -= PAGE;
                self.chunks.remove(k);
                Self::give_back(c);
                continue;
            }
            lo += live;
            lb += live * slot;
            let class = (c.log2 - MIN_LOG2) as usize;
            if head != 0 {
                unsafe { set(tail, 1, self.free[class] as u64) };
                self.free[class] = head;
            }
            k += 1;
        }
        (lo, lb, fo, fb)
    }
}

impl Default for Heap {
    fn default() -> Heap {
        Heap::new()
    }
}

/// The app's one heap (one thread per image today: the host loop and the app's code take turns, never at once).
#[cfg(not(test))]
pub fn global() -> &'static mut Heap {
    struct One(core::cell::UnsafeCell<Heap>);
    // SAFETY: one thread per image (TOKA.md), so the cell is never reached from two at once.
    unsafe impl Sync for One {}
    static HEAP: One = One(core::cell::UnsafeCell::new(Heap::new()));
    unsafe { &mut *HEAP.0.get() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    /// A class table of hand-made classes in toka's format: (superclass, size, element size, flags, reference map).
    struct Table {
        bytes: Vec<u64>,
    }

    impl Table {
        fn new(classes: &[(u32, u32, u32, u32, &[u64])]) -> Table {
            let mut b = vec![0u8; classes.len() * abi::CLASS_ENTRY];
            for (id, &(sup, size, elem, flags, map)) in classes.iter().enumerate() {
                let e = id * abi::CLASS_ENTRY;
                let put = |b: &mut Vec<u8>, at: usize, v: u32| b[e + at..e + at + 4].copy_from_slice(&v.to_le_bytes());
                put(&mut b, abi::CLASS_SUPER, sup);
                put(&mut b, abi::CLASS_SIZE, size);
                put(&mut b, abi::CLASS_ELEMENT, elem);
                put(&mut b, abi::CLASS_FLAGS, flags);
                if !map.is_empty() {
                    b.resize(b.len().next_multiple_of(8), 0);
                    let at = b.len() as u32;
                    put(&mut b, abi::CLASS_REFS, at);
                    for w in map {
                        b.extend_from_slice(&w.to_le_bytes());
                    }
                }
            }
            b.resize(b.len().next_multiple_of(8), 0);
            Table { bytes: b.chunks(8).map(|c| u64::from_le_bytes(c.try_into().unwrap())).collect() }
        }
        fn at(&self) -> usize {
            self.bytes.as_ptr() as usize
        }
    }

    // Class ids of the test's table.
    const OBJECT: u32 = 1;
    /// A node: header, `next` (a reference), `value` (a number), `other` (a reference): words 0 and 2 past the header are references.
    const NODE: u32 = 2;
    const REF_ARRAY: u32 = 3;
    const INT_ARRAY: u32 = 4;
    const LIST: u32 = 5;
    const VIEW: u32 = 6;
    /// An app class under the library's View, with one reference field of its own past View's area.
    const MY_VIEW: u32 = 7;

    fn table() -> Table {
        let area = abi::HEADER + 8 * abi::AREA_WORDS as u32;
        Table::new(&[
            (0, 0, 0, 0, &[]),
            (0, 8, 0, 0, &[]),
            (OBJECT, 32, 0, 0, &[0b101]),
            (OBJECT, 0, 8, abi::FLAG_REF_ARRAY, &[]),
            (OBJECT, 0, 4, 0, &[]),
            (0, area, 0, abi::FLAG_LIBRARY, &[]),
            (0, area, 0, abi::FLAG_LIBRARY, &[]),
            (VIEW, area + 8, 0, 0, &[1 << abi::AREA_WORDS]),
        ])
    }

    /// A heap over the test's table, a shadow stack's top cell and two statics (slot 1 a reference).
    struct World {
        heap: Heap,
        _table: Table,
        top: Box<u64>,
        statics: Box<[u64; 2]>,
    }

    fn world() -> World {
        let t = table();
        let top = Box::new(0u64);
        let statics = Box::new([0u64; 2]);
        let mut ids = [0u32; abi::LIBRARY_CLASSES.len()];
        ids[abi::VIEW] = VIEW;
        ids[abi::ARRAY_LIST] = LIST;
        let lib = unsafe { library_kinds(t.at(), 8, &ids) };
        let mut heap = Heap::new();
        heap.set_types(Types { table: t.at(), lib, shadow: &*top as *const u64 as usize, statics: statics.as_ptr() as usize, static_refs: vec![1] });
        World { heap, _table: t, top, statics }
    }

    fn new(h: &mut Heap, class: u32, bytes: usize) -> usize {
        let p = h.alloc(bytes, false);
        unsafe { set(p, 0, u64::from(class)) };
        p
    }

    fn array(h: &mut Heap, class: u32, n: usize, elem: usize) -> usize {
        let p = new(h, class, 16 + n * elem);
        unsafe { set(p, 1, n as u64) };
        p
    }

    fn alive(h: &Heap, p: usize) -> bool {
        h.object(p)
    }

    #[test]
    fn the_library_kinds_follow_the_chain() {
        let w = world();
        let t = w.heap.types.as_ref().unwrap();
        assert_eq!(t.lib[VIEW as usize] as usize, abi::VIEW);
        assert_eq!(t.lib[MY_VIEW as usize] as usize, abi::VIEW);
        assert_eq!(t.lib[LIST as usize] as usize, abi::ARRAY_LIST);
        assert_eq!(t.lib[NODE as usize], NOT_LIBRARY);
    }

    #[test]
    fn slots_come_by_size_class_and_zeroed() {
        let mut w = world();
        let h = &mut w.heap;
        // Rooted as they are made: the heap is at its first trigger once it holds a page, so the next allocation that needs a page collects.
        let a = new(h, NODE, 32);
        h.root(a as i64);
        let b = new(h, NODE, 32);
        h.root(b as i64);
        let c = new(h, OBJECT, 8);
        h.root(c as i64);
        assert_eq!(b - a, 32);
        assert_eq!(a % 16, 0);
        assert_eq!(h.bytes(), 2 * PAGE);
        assert!(alive(h, a) && alive(h, c));
        // Not an object: inside a slot, outside the heap, null.
        assert!(!alive(h, a + 8) && !alive(h, 0) && !alive(h, &w.statics as *const _ as usize));
        // A big object is a chunk of its own.
        let big = array(h, INT_ARRAY, 1 << 12, 4);
        assert!(alive(h, big));
        assert_eq!(h.bytes(), 2 * PAGE + 16 + (1 << 14));
    }

    #[test]
    fn what_no_root_reaches_is_freed_and_reused() {
        let mut w = world();
        let keep = new(&mut w.heap, NODE, 32);
        let lose = new(&mut w.heap, NODE, 32);
        w.heap.root(keep as i64);
        w.heap.collect();
        assert!(alive(&w.heap, keep));
        assert!(!alive(&w.heap, lose));
        assert_eq!((w.heap.stats.live_objects, w.heap.stats.freed_objects), (1, 1));
        // The freed slot is the next one handed out, zeroed.
        unsafe { set(lose, 2, 99) };
        let again = w.heap.alloc(32, false);
        assert_eq!(again, lose);
        assert_eq!(unsafe { (word(again, 0), word(again, 2)) }, (0, 0));
        // The mark is cleared by the sweep: the header is the class id again.
        assert_eq!(unsafe { word(keep, 0) }, u64::from(NODE));
    }

    #[test]
    fn references_are_followed_exactly() {
        let mut w = world();
        let h = &mut w.heap;
        let root = new(h, NODE, 32);
        let a = new(h, NODE, 32);
        let b = new(h, NODE, 32);
        let arr = array(h, REF_ARRAY, 2, 8);
        let ints = array(h, INT_ARRAY, 4, 4);
        let pointed = new(h, NODE, 32);
        unsafe {
            // root.next = a; root.value = b (a number field: not followed); root.other = arr.
            set(root, 1, a as u64);
            set(root, 2, b as u64);
            set(root, 3, arr as u64);
            // arr = [pointed, null]; ints hold pointed's address as numbers: not followed.
            set(arr, 2, pointed as u64);
            set(ints, 2, pointed as u64);
        }
        h.root(root as i64);
        h.collect();
        for (p, live) in [(root, true), (a, true), (b, false), (arr, true), (pointed, true), (ints, false)] {
            assert_eq!(alive(h, p), live, "{p:X}");
        }
    }

    #[test]
    fn the_shadow_stack_and_the_statics_are_roots() {
        let mut w = world();
        let in_frame = new(&mut w.heap, NODE, 32);
        let in_outer = new(&mut w.heap, NODE, 32);
        let in_static = new(&mut w.heap, NODE, 32);
        let in_number_static = new(&mut w.heap, NODE, 32);
        let none = new(&mut w.heap, NODE, 32);
        // Two frames, as toka's code links them: [previous][count][slots].
        let outer: Vec<u64> = vec![0, 2, 0, in_outer as u64];
        let inner: Vec<u64> = vec![outer.as_ptr() as u64, 1, in_frame as u64];
        *w.top = inner.as_ptr() as u64;
        w.statics[0] = in_number_static as u64;
        w.statics[1] = in_static as u64;
        w.heap.collect();
        for (p, live) in [(in_frame, true), (in_outer, true), (in_static, true), (in_number_static, false), (none, false)] {
            assert_eq!(alive(&w.heap, p), live, "{p:X}");
        }
        // The frames unlinked: only the statics remain.
        *w.top = 0;
        w.heap.collect();
        assert!(!alive(&w.heap, in_frame) && alive(&w.heap, in_static));
    }

    #[test]
    fn library_areas_are_traced_and_lists_finalised() {
        let mut w = world();
        let h = &mut w.heap;
        let area = abi::HEADER as usize + 8 * abi::AREA_WORDS;
        // Each object rooted as it is made, as a compiled frame holds it in a register at its next safepoint: the next allocation may collect.
        let list = new(h, LIST, area);
        h.root(list as i64);
        unsafe { crate::lang::array_list_init(list as i64) };
        let element = new(h, NODE, 32);
        unsafe { crate::lang::array_list_add(list as i64, element as i64) };
        let view = new(h, MY_VIEW, area + 8);
        h.root(view as i64);
        let context = new(h, NODE, 32);
        let own = new(h, NODE, 32);
        unsafe {
            crate::view::view_init(view as i64, context as i64);
            // MyView's own reference field, past View's area.
            set(view, 1 + abi::AREA_WORDS, own as u64);
        }
        h.collect();
        for p in [list, element, view, context, own] {
            assert!(alive(h, p), "{p:X}");
        }
        // The list let go: its Vec is freed with it (a leak would show in a heap checker; here the element goes too).
        h.unroot(list as i64);
        h.collect();
        assert!(!alive(h, list) && !alive(h, element) && alive(h, view));
    }

    #[test]
    fn a_cycle_is_collected_and_empty_pages_go_back() {
        let mut w = world();
        let h = &mut w.heap;
        let a = new(h, NODE, 32);
        let b = new(h, NODE, 32);
        unsafe {
            set(a, 1, b as u64);
            set(b, 1, a as u64);
        }
        assert_eq!(h.bytes(), PAGE);
        h.collect();
        assert!(!alive(h, a) && !alive(h, b));
        assert_eq!(h.bytes(), 0);
        assert_eq!(h.stats.freed_objects, 2);
    }

    /// A loop that allocates and keeps one in four: the heap collects as it goes, stays near twice what is live, and nothing kept is lost.
    #[test]
    fn a_long_run_collects_and_keeps_what_is_kept() {
        let mut w = world();
        let h = &mut w.heap;
        let mut kept: Vec<usize> = vec![];
        let head = new(h, NODE, 32);
        h.root(head as i64);
        let mut last = head;
        for k in 0..(1 << 16) {
            let n = new(h, NODE, 32);
            unsafe { set(n, 2, k as u64) };
            if k & 3 == 0 {
                // Chained from the root thru `next`.
                unsafe { set(last, 1, n as u64) };
                last = n;
                kept.push(n);
            }
        }
        assert!(h.stats.collections > 0);
        // Live: the head and a quarter of 2^16 nodes of 32 bytes, 2^19 bytes; the heap never more than its trigger and a page past it.
        assert!(h.bytes() <= 2 * (kept.len() + 1) * 32 + 2 * PAGE, "{} bytes", h.bytes());
        for (k, &n) in kept.iter().enumerate() {
            assert!(alive(h, n));
            assert_eq!(unsafe { word(n, 2) }, 4 * k as u64);
        }
    }

    /// A class's override list as toka lays it ([count][0] then sorted (index, method from the table) pairs): each index found by halving, a missing one none, a class with no list none.
    #[test]
    fn overrides_are_found_by_index() {
        let entry = abi::CLASS_ENTRY;
        let mut t = vec![0u8; 2 * entry];
        let list = t.len();
        t.extend_from_slice(&3u32.to_le_bytes());
        t.extend_from_slice(&0u32.to_le_bytes());
        for (d, rel) in [(1u32, 100i32), (4, 200), (9, -300)] {
            t.extend_from_slice(&d.to_le_bytes());
            t.extend_from_slice(&rel.to_le_bytes());
        }
        t[entry + abi::CLASS_OVERRIDES..][..4].copy_from_slice(&(list as u32).to_le_bytes());
        let base = t.as_ptr() as usize;
        unsafe {
            assert_eq!(override_of(base, 1, 4), Some(base + 200));
            assert_eq!(override_of(base, 1, 1), Some(base + 100));
            assert_eq!(override_of(base, 1, 9), Some(base.wrapping_sub(300)));
            assert_eq!(override_of(base, 1, 5), None);
            assert_eq!(override_of(base, 0, 4), None);
        }
    }
}
