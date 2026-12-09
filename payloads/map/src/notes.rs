//! Notes on the deck (docs/NOTIFY.md; owner, 2026-11-12: "I think we try it with the in view, it can notify me, out of view, silent. Screen's big enough, we'll see.").
//!
//! - **The list** is the kernel's (SYS_NOTIFY, ferros_sys::notify): read whenever its bell rings (`WORD`), or when the earliest note's deadline passes (the kernel drops it as the list is read), never on a timer of the map's own.
//! - **The glow:** a kist circle with notes waiting glows for you (400 nm), its reach by how many (`Map::waiting`, display op 57).
//! - **The resting view** (`Map::rest`) is where the person last settled the deck; a circle whose disc meets it is in view (`in_view`). A pan that does not settle changes nothing.
//! - **Personal**, in view: one tap of the motor as it arrives (`quick::buzz`), by the sound mode (preference 39: not in silent) and not under do not disturb; one a kist until the person has looked at it (`tapped`).
//! - **The Deck button** (display op 66; owner, 2026-11-12: "if anything on the deck has changed state, specifically 400nm notifications, we change the deck circle in the helm", "the deck circle shows the latest item icon preview and shows the violet ring"): while anything in view waits, the latest one's source's icon and the count in view.
//! - **Live** takes the screen (`take_over`): the app in front behind, the source's circle open on Answer and Decline, until the person answers or declines or the kist withdraws it (the caller ended).
//! - **Seen:** a kist brought to the front (its circle tapped, a flip, an answer) has its notes cleared (owner, 2026-11-12: "when tapping on Photon it clears it and resumes regular 500nm"); a tap that opened it at a note tells it which (display op 67, `EV_OPEN_AT`).
use super::*;
use core::sync::atomic::AtomicU64;

/// The notes' bell as the kernel writes it here (SYS_NOTIFY op 4).
pub static WORD: AtomicU64 = AtomicU64::new(0);

/// The motor's ROM waveform for a personal note's tap, and for a live note's arrival (the CS40L26's ROM; docs/NFC.md "The vibration motor": waveform 1 is the one played in its bring-up).
const TAP: u8 = 1;
const RING: u8 = 1;
/// The most notes the map reads at once: sixteen kists' worth of the kernel's per-kist count.
const MAX_NOTES: usize = 1 << 8;

/// A note as the kernel lists it (ferros_sys::notify::REC).
#[derive(Clone, Copy)]
pub struct Rec {
    pub source: [u8; 32],
    pub number: u8,
    pub kind: u8,
    pub count: u32,
    pub seq: u64,
    pub deadline: i64,
}

/// The list as the kernel has it now; None without the Settings capability (or a kernel without notes).
fn read(settings: u64) -> Option<Vec<Rec>> {
    let mut buf = alloc::vec![0u8; MAX_NOTES * ferros_sys::notify::REC];
    let n = ferros_sys::notify::list(settings, &mut buf)?;
    // WHY the `take`: the kernel writes whole records, as many as fit; a longer list is cut there, and only the first `n` that landed are read.
    Some(
        buf.chunks_exact(ferros_sys::notify::REC)
            .take(n)
            .map(|r| Rec {
                source: r[..32].try_into().unwrap(),
                number: r[32],
                kind: r[33],
                count: u32::from_le_bytes(r[36..40].try_into().unwrap()),
                seq: u64::from_le_bytes(r[40..48].try_into().unwrap()),
                deadline: i64::from_le_bytes(r[48..56].try_into().unwrap()),
            })
            .collect(),
    )
}

impl Map {
    /// Whether circle `i`'s disc meets the deck's resting view (`rest`): the screen's rectangle as the camera stood when the person last settled the deck.
    pub fn in_view(&self, i: usize) -> bool {
        let (sx, sy) = self.rest.screen(self.w, self.h, self.deck.circles[i].at.x, self.deck.circles[i].at.y);
        let sr = (self.deck.circles[i].r * self.rest.z) >> 16;
        ferros_kist::note::in_view(sx, sy, sr, self.w, self.h)
    }

    /// The notes' bell rang (or a deadline passed): the list read, the glows and the Deck button follow it, a personal note new in view taps once, a live one takes the screen.
    pub fn notes_rang(&mut self) {
        let settings = cap(self.grants, S_SETTINGS);
        let Some(list) = read(settings) else { return };
        let read_before = self.notes_read;
        self.notes = list;
        // The earliest deadline, so the main loop's rest ends there (an alarm, never a poll): Eagle oscillations to counter ticks from now.
        let eagle = ferros_detail::eagle_now();
        self.notes_due = self.notes.iter().filter(|n| n.deadline != 0).map(|n| n.deadline).min().map(|d| {
            let osc = ferros_kist::vsf::OSCILLATIONS_PER_SECOND as i128;
            // WHY the floor: a deadline already past is due now (the next pass reads again and the kernel drops it); a negative distance would wrap the counter's u64 to a time far ahead.
            let ahead = (d as i128 - eagle as i128).max(0);
            now() + (ahead * freq() as i128 / osc) as u64
        });
        // Each kist's waiting: the sum of its notes' counts. WHY the cap: a count is the kist's own word (up to 2^32), the display's field is 16 bits (op 57), and the glow's reach is already near its limit long before (ferros_glow `waiting_reach`, a log).
        self.waiting.clear();
        for n in &self.notes {
            match self.waiting.iter_mut().find(|w| w.0 == n.source) {
                Some(w) => w.1 = (w.1 as u64 + n.count as u64).min(u16::MAX as u64) as u16,
                None => self.waiting.push((n.source, n.count.min(u16::MAX as u32) as u16)),
            }
        }
        // New since the last ring: a personal one in view taps once a kist, a live one takes the screen.
        let mut buzz = false;
        let mut live = None;
        for n in self.notes.clone().iter().filter(|n| n.seq > read_before) {
            self.notes_read = self.notes_read.max(n.seq);
            let circle = self.circle_of(&n.source);
            let mut l = Line::new();
            let _ = write!(l, "map: notes: a {} note from G#{:02X}{:02X}{:02X}{:02X} (note {}, count {}), {}\n", kind_word(n.kind), n.source[0], n.source[1], n.source[2], n.source[3], n.number, n.count, match circle {
                None if n.source == ferros_kist::note::SYSTEM => "the system's question: the Deck button red",
                None if n.source == ferros_kist::note::RESTARTS => "a system process restarted: the Deck button and the about page",
                None => "no circle on the deck",
                Some(i) if self.in_view(i) => "in view",
                Some(_) => "out of view: silent",
            });
            console(self.grants, l.as_str().as_bytes());
            match n.kind {
                ferros_kist::note::LIVE => live = Some((n.source, n.number)),
                ferros_kist::note::PERSONAL if circle.is_some_and(|i| self.in_view(i)) && !self.tapped.contains(&n.source) => {
                    self.tapped.push(n.source);
                    buzz = true;
                }
                _ => {}
            }
        }
        if buzz && ferros_sys::pref(ferros_sys::PREF_SOUND) != ferros_sys::SILENT && !ferros_sys::dnd::on() {
            quick::buzz(TAP);
        }
        // A live note taken over the screen and gone (withdrawn: the caller ended; or past its deadline): its page closes.
        if let Some((src, num)) = self.live_note {
            if !self.notes.iter().any(|n| n.source == src && n.number == num) {
                self.live_note = None;
                self.close_live();
            }
        }
        if let Some((src, num)) = live {
            self.take_over(src, num);
        }
        self.notes_view();
        if self.send_states(false) && !self.app_front {
            self.draw();
        }
    }

    /// The Deck button as the deck's summary (display op 66): the latest note in view's source's icon (a bundled icon only; the ring alone otherwise) and how many wait in view, in for you's violet. Sent when it changed; called as the list or the resting view changes.
    /// A system question waiting wins it (docs/NOTIFY.md "System questions"), whatever the view: the settings circle's icon (the ferros mark, which the bundle has not: the ring alone) in the system's red, its count the questions waiting. WHY it wins over the kists' notes: a question blocks something until it is answered (a host waiting on Stow, a device on its departure); a kist's note waits as well later as now. Mine, 2026-11-12: the owner can turn it round.
    pub fn notes_view(&mut self) {
        // Nobody present, or a request waiting on the approve's screen over a person present (`Facts::glass_is_the_persons`; the audit of 2026-11-24: the deck runs on under the attest screen, and the helm is drawn over it; since 2026-12-08 an approve locks nothing): the Deck button shows nothing waiting, so the lock screen never says which kist has a note; the main loop calls this again as the person comes and goes.
        if !ferros_sys::facts().glass_is_the_persons() {
            self.helm_send((0, 0, ferros_glow::Glow::ForYou as u8));
            return;
        }
        let questions = self.notes.iter().filter(|n| n.source == ferros_kist::note::SYSTEM).count();
        if questions > 0 {
            // WHY the cap: the op's field is 16 bits; sixteen at most wait (a source's notes are numbered by a nibble).
            let s = (self.spec(0).icon, questions.min(u16::MAX as usize) as u16, ferros_glow::Glow::Question as u8);
            self.helm_send(s);
            return;
        }
        let mut count = 0u64;
        let mut latest: Option<(u64, usize)> = None;
        for n in &self.notes {
            // A restart note (docs/KERNEL.md "Restarts") is the system's, whatever the view: the settings circle's (circle 0), as a question is, but in for you's violet: nothing waits on the person's answer.
            let circle = if n.source == ferros_kist::note::RESTARTS { Some(0) } else { self.circle_of(&n.source).filter(|&i| self.in_view(i)) };
            let Some(i) = circle else { continue };
            count += n.count as u64;
            if latest.is_none_or(|l| n.seq > l.0) {
                latest = Some((n.seq, i));
            }
        }
        // A bundled icon (1-6, the display's ICN bundle); a widget's or none: 0, the ring alone.
        let icon = latest.map_or(0, |(_, i)| self.spec(i).icon);
        let icon = if icon >= 0x80 { 0 } else { icon };
        // WHY the cap: as the circles' counts (`notes_rang`), the op's field is 16 bits.
        let s = (icon, count.min(u16::MAX as u64) as u16, ferros_glow::Glow::ForYou as u8);
        self.helm_send(s);
    }

    /// The Deck button's note (display op 66: icon, count, glow) sent when it changed.
    fn helm_send(&mut self, s: (u8, u16, u8)) {
        if s != self.helm_sent {
            self.helm_sent = s;
            if !ferros_sys::window::helm_note(self.display, s.0, s.1, s.2) {
                console(self.grants, b"map: notes: the display did not take the Deck button's note\n");
            }
        }
    }

    /// The latest note waiting from `capsule` (by when it was posted), if any: where a tap on its circle opens it.
    pub fn latest_note(&self, capsule: &[u8; 32]) -> Option<u8> {
        self.notes.iter().filter(|n| n.source == *capsule).max_by_key(|n| n.seq).map(|n| n.number)
    }

    /// `capsule`'s kist came to the front (`launch`): the person has looked, so its notes are cleared (`opening`: the note the tap opened it at, kept for the kist to read where to land). Its window already in front (`raised`): told at once (display op 67); else when it shows (`open_pending`).
    pub fn notes_front(&mut self, capsule: [u8; 32], raised: bool) {
        let settings = cap(self.grants, S_SETTINGS);
        let opening = self.opening.take();
        if let Some(n) = opening {
            ferros_sys::notify::seen(settings, &capsule, n, true);
        }
        if self.notes.iter().any(|n| n.source == capsule) {
            ferros_sys::notify::seen(settings, &capsule, ferros_sys::notify::ALL, false);
        }
        self.tapped.retain(|t| *t != capsule);
        if let Some(n) = opening {
            if raised {
                self.open_at(capsule, n);
            } else {
                self.open_pending = Some((capsule, n));
            }
        }
    }

    /// The kist in front told which note the person opened (display op 67, `EV_OPEN_AT`), if it is still `capsule`'s.
    pub fn open_at(&mut self, capsule: [u8; 32], n: u8) {
        if self.front_kist != Some(capsule) {
            return;
        }
        let said = match ferros_sys::window::open_at(self.display, n) {
            Some(_) => "map: notes: the kist in front opened at its note\n",
            None => "map: notes: no window in front to open at its note\n",
        };
        console(self.grants, said.as_bytes());
    }

    /// A live note takes the screen (docs/NOTIFY.md "The live takeover"): the app in front behind, the source's circle opened on its page (`live_page`, Answer and Decline), one ring of the motor. Modal: a tap outside the circle does not close it; Deck does, and leaves the note waiting.
    fn take_over(&mut self, source: [u8; 32], number: u8) {
        let Some(i) = self.circle_of(&source) else {
            console(self.grants, b"map: notes: a live note from a kist with no circle on the deck\n");
            return;
        };
        self.live_note = Some((source, number));
        self.live_kist = self.kist(i).map(|k| (k.developer, k.option));
        self.live_words = self.note_words(&source, number);
        if self.app_front {
            self.send_behind(false);
        }
        if ferros_sys::pref(ferros_sys::PREF_SOUND) != ferros_sys::SILENT {
            quick::buzz(RING);
        }
        if self.view == View::Map {
            self.back = Some(self.cam);
        }
        let to = self.at(i);
        self.view = View::Open(i);
        self.leaving = false;
        self.fly(to);
        self.draw();
        console(self.grants, b"map: notes: a live note took the screen\n");
    }

    /// The live page closes (the note answered, declined or gone): back to the deck as it was.
    fn close_live(&mut self) {
        if matches!(self.view, View::Open(i) if i > 0) {
            let to = self.back.take().unwrap_or_else(|| self.deck_fit());
            self.leaving = true;
            self.fly(to);
            self.draw();
        }
    }

    /// The person's answer on the live page: Answer opens the kist at the note (its circle's tap, `launch`, the note the one opened), Decline lets the note go.
    pub fn live_answer(&mut self, answer: bool) {
        let Some((source, number)) = self.live_note.take() else { return };
        if answer {
            if let Some(i) = self.live_circle_of(self.live_kist) {
                // The deck as it was before the takeover, behind the kist.
                self.view = View::Map;
                if let Some(b) = self.back.take() {
                    self.cam = b;
                }
                self.opening = Some(number);
                self.launch(i);
                if !self.app_front {
                    self.draw();
                }
                return;
            }
        }
        ferros_sys::notify::seen(cap(self.grants, S_SETTINGS), &source, number, false);
        self.close_live();
    }

    /// A note's words (ASCII, at most ferros_kist::note::WORDS_MAX bytes), read from the kernel.
    fn note_words(&self, source: &[u8; 32], number: u8) -> Option<alloc::string::String> {
        let mut buf = alloc::vec![0u8; ferros_kist::note::MAX];
        let n = ferros_sys::notify::read(cap(self.grants, S_SETTINGS), source, number, &mut buf)?;
        // WHY the bound: the length is the kernel's answer; a document past the buffer was not written.
        if n > buf.len() {
            return None;
        }
        ferros_kist::note::parse(&buf[..n])?.words
    }

    /// The live page on its kist's open circle: its name, the note's words (or "for you, now"), Answer and Decline. Whether it drew (the circle is the live note's).
    pub fn live_page(&mut self, b: &mut Batch, i: usize, region: bool) -> bool {
        let Some(k) = self.kist(i).cloned() else { return false };
        if self.live_note.is_none() || self.live_circle_of(self.live_kist) != Some(i) {
            return false;
        }
        let (cx, cy, r, uq) = self.page_frame();
        let uu = |n: i64, d: i64| n * uq / (d << 8);
        let half = self.w / 2;
        let (title_y, top, bottom) = self.bands();
        b.text(cx, title_y, uu(2, 1) as u16, white(), 1, &k.name);
        let y = (top + bottom) / 2;
        let words = self.live_words.clone();
        b.text(cx, y - uu(3, 1), uu(5, 4) as u16, white(), 1, words.as_deref().unwrap_or(tr(Msg::ForYouNow)));
        let [bf, bh, tl, br] = ferros_sys::theme::current().button;
        let live = self.target.is_none();
        for (dy, c, m) in [(uu(1, 1), Choice::LiveAnswer, Msg::Answer), (uu(4, 1), Choice::LiveDecline, Msg::Decline)] {
            b.button(cx, y + dy - uu(1, 2), uu(16, 1), uu(2, 1), uu(3, 2), [if self.pressed == Some(c) { bh } else { bf }, tl, br, white()], tr(m));
            if live {
                self.push_row(cx - half, cx + half, y + dy - uu(2, 1), y + dy + uu(1, 1), c);
            }
        }
        if !region {
            b.disc(cx, cy, r, self.ground_now());
        }
        true
    }

    /// Whether the live page is what the open circle shows (a tap outside it does not close it).
    pub fn live_showing(&self) -> bool {
        matches!(self.view, View::Open(i) if self.live_note.is_some() && self.live_circle_of(self.live_kist) == Some(i))
    }

    /// The kist circle of the kist with this identity (developer, option), the live note's (`live_kist`).
    /// By identity, not by the note's source: an update stows a new capsule for the kist while its live note stays the capsule that posted it, and until 2026-11-22 its open circle then matched no live note and fell thru to the first-start question with nothing to ask.
    fn live_circle_of(&self, who: Option<([u8; 32], [u8; 32])>) -> Option<usize> {
        let (d, o) = who?;
        (1..self.deck.n()).find(|&i| self.kist(i).is_some_and(|k| k.developer == d && k.option == o))
    }
}

/// A kind's word for the console.
fn kind_word(kind: u8) -> &'static str {
    match kind {
        ferros_kist::note::STATUS => "status",
        ferros_kist::note::PERSONAL => "personal",
        ferros_kist::note::LIVE => "live",
        _ => "?",
    }
}

/// A system question (docs/NOTIFY.md "System questions"; owner, 2026-11-12: "Yes. Good. So only difference is it would be 700nm red, rather than the regular 400nm notification glow"): something the system waits on the person to answer.
/// Each is a note from the system (source `ferros_kist::note::SYSTEM`, kind personal: it never takes the screen or rings), posted when it starts waiting and cleared when it is answered (any answer, Cancel too) or ends, never on a timer.
/// While one waits, the helm's Deck button is red (703 nm, ferros_glow `Question`) whatever the view, and a tap on Deck opens it.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Question {
    /// A kist offered over USB, checked and waiting on Stow or Cancel (the Deck page; docs/KISTS.md "Stowing").
    Offer([u8; 32]),
    /// The unstow sheet open on a kist's card: Unstow or Cancel (the Deck page; docs/KISTS.md "The unstow sheet").
    Unstow([u8; 32]),
    /// A kist's first start, its circle open on the rights it asks for: Start, or a tap outside (docs/KISTS.md, the first-launch question).
    FirstStart([u8; 32]),
    /// A device of the fleet asking to leave it: Approve or Deny (the Fleet page), by its intent.
    Departure(u8),
    /// A device being added to the fleet, selected and asking Yes or No (the Fleet page, the add flow's phase 3).
    Pairing,
    /// Android's recovery request (a factory reset, a rescue, an update), which the gate refused to boot and the kernel kept for the person: Allow once or No (the Android page; docs/BOOT.md "Recovery requests from Android"), by its class (ferros_sys `RECOVERY_*`).
    Recovery(u8),
}

impl Question {
    /// The note's `key`, its name while it waits: the kind of question in the first byte, what it is about after it.
    fn key(&self) -> [u8; 32] {
        let mut k = [0u8; 32];
        let (tag, about) = match self {
            Question::Offer(c) => (0, Some(c)),
            Question::Unstow(c) => (1, Some(c)),
            Question::FirstStart(c) => (2, Some(c)),
            Question::Departure(intent) => {
                k[1] = *intent;
                (3, None)
            }
            Question::Pairing => (4, None),
            Question::Recovery(class) => {
                k[1] = *class;
                (5, None)
            }
        };
        k[0] = tag;
        if let Some(c) = about {
            k[1..].copy_from_slice(&c[..31]);
        }
        k
    }

    /// Its words, for `diag notify` and a note's reader: ASCII, the kernel's first cut (NOTIFY.md "Words in one script"), the question alone and never what it names.
    fn words(&self) -> &'static str {
        match self {
            Question::Offer(_) => "a kist offered over USB: Stow or Cancel",
            Question::Unstow(_) => "unstow: what to keep",
            Question::FirstStart(_) => "a first start: its permissions",
            Question::Departure(_) => "a device asks to leave the fleet: Approve or Deny",
            Question::Pairing => "a device asks to join the fleet: Yes or No",
            Question::Recovery(_) => "Android asks for its recovery: Allow once or No",
        }
    }

    /// Whether it comes unasked (from a host, from another device), so it taps the motor once as it arrives, as a personal note does; the rest the person opened themselves, looking at it.
    fn unasked(&self) -> bool {
        matches!(self, Question::Offer(_) | Question::Departure(_) | Question::Recovery(_))
    }

    /// The settings page it is answered on, if it is on one.
    fn page(&self) -> Option<&'static str> {
        match self {
            Question::Offer(_) | Question::Unstow(_) => Some("deck"),
            Question::Departure(_) | Question::Pairing => Some("fleet"),
            Question::Recovery(_) => Some("Android"),
            Question::FirstStart(_) => None,
        }
    }
}

impl Map {
    /// The questions waiting on the person now, read from what the map holds: the stower's offer, the unstow sheet, an open first-start question, the fleet's departure asking and its add flow's Yes; and from the kernel, Android's recovery request.
    fn questions_now(&self) -> Vec<Question> {
        let mut q = Vec::new();
        if let Some(o) = self.stower.offer.as_ref() {
            q.push(Question::Offer(o.capsule));
        }
        if let Some(s) = self.sheet {
            q.push(Question::Unstow(s.capsule));
        }
        if let View::Open(i) = self.view {
            if !self.leaving && !self.live_showing() {
                if let Some(k) = self.kist(i).filter(|k| k.unanswered() && !self.fault.is_some_and(|f| f.0 == k.capsule && f.2)) {
                    q.push(Question::FirstStart(k.capsule));
                }
            }
        }
        if let Some((intent, 0)) = self.fleet.depart {
            q.push(Question::Departure(intent));
        }
        if self.fleet.add == 3 {
            q.push(Question::Pairing);
        }
        // Asked of the kernel, which holds it from the boot's read of misc until the person answers (a trap, no vault; 0 while nobody is present).
        let class = ferros_sys::android(cap(self.grants, S_SETTINGS), ferros_sys::Android::RecoveryAsk).unwrap_or(ferros_sys::RECOVERY_NONE);
        if class != ferros_sys::RECOVERY_NONE {
            q.push(Question::Recovery(class as u8));
        }
        q
    }

    /// The system's questions as notes (docs/NOTIFY.md "System questions"): each new one posted (one tap of the motor for one that came unasked), each answered or ended cleared, so the kernel's list (and with it the Deck button, `notes_view`) follows what waits. Called on every pass of the main loop; it calls the kernel only when the set changed.
    pub fn questions_sync(&mut self) {
        let now = self.questions_now();
        if now.len() == self.questions.len() && now.iter().all(|q| self.questions.iter().any(|p| p.0 == *q)) {
            return;
        }
        let settings = cap(self.grants, S_SETTINGS);
        let mut i = 0;
        while i < self.questions.len() {
            if now.contains(&self.questions[i].0) {
                i += 1;
                continue;
            }
            let (q, number) = self.questions.remove(i);
            if let Some(n) = number {
                ferros_sys::notify::seen(settings, &ferros_kist::note::SYSTEM, n, false);
            }
            let mut l = Line::new();
            let _ = write!(l, "map: question answered or ended: {}\n", q.words());
            console(self.grants, l.as_str().as_bytes());
        }
        for q in now {
            if self.questions.iter().any(|p| p.0 == q) {
                continue;
            }
            let note = ferros_kist::note::Note { kind: ferros_kist::note::PERSONAL, words: Some(alloc::string::String::from(q.words())), count: 1, key: Some(q.key()), ..Default::default() };
            let posted = ferros_kist::note::build(&note, ferros_detail::eagle_now()).and_then(|doc| ferros_sys::notify::post_for(settings, &ferros_kist::note::SYSTEM, &doc).ok());
            let mut l = Line::new();
            let _ = match posted {
                Some((n, kind)) => write!(l, "map: question waiting on the person: {} (note {n}, {})\n", q.words(), kind_word(kind)),
                // Not taken (a kernel without notes, or nobody present): the Deck button stays as it is, and a tap on Deck still opens the question.
                None => write!(l, "map: question waiting on the person: {} (the kernel did not take its note)\n", q.words()),
            };
            console(self.grants, l.as_str().as_bytes());
            if q.unasked() && posted.is_some_and(|p| p.1 == ferros_kist::note::PERSONAL) && ferros_sys::pref(ferros_sys::PREF_SOUND) != ferros_sys::SILENT && !ferros_sys::dnd::on() {
                quick::buzz(TAP);
            }
            self.questions.push((q, posted.map(|p| p.0)));
        }
    }

    /// Whether `q` is on the glass now (no app in front, and the map showing its page or its circle): Deck then does what it always does.
    fn question_showing(&self, q: Question) -> bool {
        if self.app_front {
            return false;
        }
        match q.page() {
            None => true,
            Some(p) => self.view == View::Open(0) && !self.leaving && !self.picker && PAGES[self.page] == p && !matches!(q, Question::Unstow(c) if self.card != Some(c)),
        }
    }

    /// Deck tapped with a question waiting (owner, 2026-11-12: one tap goes straight to it): the newest one's page (or its circle, still open behind the app), the app in front sent behind first. False when none waits or it is already on the glass, for Deck's own tap.
    pub fn question_open(&mut self) -> bool {
        let Some(q) = self.questions.last().map(|q| q.0) else { return false };
        if self.question_showing(q) {
            return false;
        }
        if self.app_front {
            self.send_behind(false);
        }
        if let Question::Unstow(c) = q {
            self.card = Some(c);
        }
        match q.page() {
            Some(p) => self.show_page(p),
            None => self.draw(),
        }
        // A departure answered on the Fleet page opens no add flow (`fleet_hold`; the security review of 2026-11-22): Deck went to the question, not to adding a device.
        if matches!(q, Question::Departure(_)) {
            self.fleet_hold = true;
        }
        true
    }

    /// Whether a restart note waits (docs/KERNEL.md "Restarts": the kernel started a system process again at its death, or stopped starting it).
    fn notices_waiting(&self) -> bool {
        self.notes.iter().any(|n| n.source == ferros_kist::note::RESTARTS)
    }

    /// Deck tapped with a restart note waiting and no question: the about page, where the notes are listed (`notices_take`), the app in front sent behind first. False when none waits or the about page is on the glass already, for Deck's own tap.
    pub fn notice_open(&mut self) -> bool {
        if !self.notices_waiting() {
            return false;
        }
        if !self.app_front && self.view == View::Open(0) && !self.leaving && !self.picker && PAGES[self.page] == "about" {
            return false;
        }
        if self.app_front {
            self.send_behind(false);
        }
        self.show_page("about");
        true
    }

    /// The about page is showing: the restart notes waiting read (their words, as the kernel kept them) into the page's list, which replaces the last one, and marked seen, so the Deck button goes back to what else waits (owner, 2026-11-12: a note clears when it is seen, never on a timer). Gone from `notes` here too, so the next draw before the kernel's bell does not read them again.
    pub fn notices_take(&mut self) {
        if !self.notices_waiting() {
            return;
        }
        let mut shown = Vec::new();
        for n in self.notes.iter().filter(|n| n.source == ferros_kist::note::RESTARTS) {
            if let Some(w) = self.note_words(&n.source, n.number) {
                shown.push(w);
            }
        }
        self.notes.retain(|n| n.source != ferros_kist::note::RESTARTS);
        ferros_sys::notify::seen(cap(self.grants, S_SETTINGS), &ferros_kist::note::RESTARTS, ferros_sys::notify::ALL, false);
        self.notices_shown = shown;
        self.notes_view();
    }
}
