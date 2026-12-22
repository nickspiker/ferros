# Time and zones

Status: built 2026-11-10 (host-tested; on the device once the owner deploys the kernel, the modem, gps, fgtw and map capsules and stores the `zones` document).

Owner, 2026-11-10: "arabic needs to match wall clock with DST legal, dozenal stays thus making the date possibly differ between settings, your call on hex. Proper zone too, cellular, then GPS with regions ideally or whatever the standard practice is there. and it's per identity, you can uncheck and set per device tho."
Then: "no reason not to knock out the fleet preference, auto/manual zone, picker, all that."

## The clock

- **Where the time comes from:** the PMIC's real-time clock (s2mpg14), counting UTC, read once at boot to set the anchor (ferros_kernel `rtc.rs`); after that the counter alone carries the time, and the RTC is the device's own memory of the time: measured at each check, never a witness in one, and written from the witnesses' agreement ("The anchor", "Checks and steering" and "Witnesses, the set and the RTC's write" below).
- **Eagle time from the read** (owner, 2026-12-08: "Woa, so why's there unix time in here?" and "we should have a kernel function that does the ET conversion on the spot up front and nothing ever sees it. Then we can apply our offsets by applying their conversion to ET as well."): the kernel turns the RTC's civil date into Eagle seconds (since 1969-07-20 20:17:40 UTC) at the read, in one function (`rtc::eagle_of`, which is ferros_tz `eagle_from_civil`), and no other count of the time exists after it.
- **The anchor** the kernel keeps and hands out is three values, 20 bytes in every process's grants page, from which a read is a subtraction, a shift, one multiply's high half and an addition ("The anchor" below). SYS_FACTS slot 8, which held the old base, is retired and always reads unknown.
- Every process reads Eagle time from its own counter and that anchor, no syscall, no lock and no division: ferros_sys `eagle_known` and `eagle_now` (oscillations, what documents are stamped with), and `eagle_time` (seconds, ticks, rate), whose second and calendar come from the oscillations by a division by a constant.
- **A clock's face** reads the calendar from Eagle seconds plus the zone's offset: ferros_tz `civil_from_eagle` (year, month, day, hour, minute, second, weekday, seconds into the day), ferros_sys `civil_now`. The offsets, the manual one and the zone's standard and legal ones, are added to Eagle seconds, and the zone rule's next change is an Eagle second.
- **Leap seconds:** the RTC counts UTC's civil time and the conversion is by a fixed offset, a day always 86400 seconds, as vsf's own conversion is. There is no leap-second table: a leap second is not counted, and the Eagle second is what the RTC's civil reading gives.
- **Where 1970 is still named**, each only at the edge of an interface that defines it, never kept or stored: Java's `System.currentTimeMillis` (crates/android jlang.rs, the only conversion for the Android library), Rust std's `UNIX_EPOCH` (a constant in the std port's time, itself Eagle time; `SystemTime` is Eagle time inside), and tatau's `date_time`, which takes local seconds from 1970 for its calendar (ferros_sys `date_time` makes the count for that one call). GPS time (milliseconds from 1980-01-06, 18 leap seconds ahead of UTC) is made from Eagle seconds in the GPS drivers alone.
- **Stored together:** the base's meaning changed on 2026-12-08 and the anchor replaced it the same day, so the kernel, every capsule that reads the time and every std program (its copy of std reads the anchor) go on a device together. A program from before the anchor reads the anchor's base (the same eight bytes) as the old one and shows a wrong time; a program from after it on an older kernel finds no anchor and has no clock.
- The carrier's network time (NITZ) and the stamp on fgtw.org's answers are read and handed to the kernel; GPS time and a fleet device's time are not ("Witnesses, the set and the RTC's write" below).

## The anchor

Owner, 2026-12-08, on the 128-bit division every read of the time once made: "that / has to go"; on correcting the clock: "clock drift is real so I'm not opposed to doing a continuous tracking adjustment but not a hard cut. We can get into deails."; to the design: "Deal. Approved!".
The code and the full proof are ferros_tz `anchor` (crates/tz/src/anchor.rs), which the kernel and every reader share.

- **The read:** Eagle oscillations = `remainder + the high 64 bits of (((counter - base) << shift) × multiplier)`.
  - `base` is the counter's value at the Eagle epoch at the present rate, so the counter less the base is Eagle time in ticks.
  - `multiplier / 2^(64 - shift)` is the oscillations a counter tick, the true ratio (1420407826 over the counter's rate) floored; the shift is the smallest that leaves a part in 2^8 above the ratio for steering. On the Pro (24576000 ticks a second, 57.8 oscillations a tick) the shift is 6 and the multiplier is 1420407826 × 2^58 / 24576000, floored.
  - `remainder` is the oscillations a set or a rate change left below one tick, 12 bits at most.
- **Floor, never round** (owner, 2026-12-08: "I wouldn't round, I'd always floor. that way we are never in the future. It also simplifies a bunch of crap to not round."): the multiplier is floored and the product's low half dropped, so a read is never ahead of exact arithmetic on the same values, and less than two oscillations (1.4 picoseconds) behind it.
- **No cadence** (owner, 2026-12-08: "the anchor moving every 20s is a no-go"): the bound is Eagle time itself as a signed 64-bit count of oscillations (the range of VSF's `e6`, to the year 2175; 2174 for the slowest counter the format takes), not a time since the last move. The anchor moves only when the time is set or the rate changes, and a move makes the new values from the old exactly, with wide arithmetic and a division, in the kernel: the time at the move is what it was, nothing is cut and nothing accumulates.
- **Whole seconds and the calendar** come from the oscillations by a division by a constant (ferros_sys `eagle_time`, ferros_tz `civil_from_eagle`), which the compiler makes a multiply.
- **Where it lives:** a place of its own in each process's grants page, the same in every process and of a fixed size because there is one clock and it never grows: `AUX` (the remainder in bits 0 to 11, the shift in bits 12 to 16, the generation in bits 17 to 31) at G#FA4, the multiplier at G#FA8, the base at G#FD0 (kernel process.rs `TIME_AUX`, `TIME_MULTIPLIER`, `TIME_BASE`; ferros_sys the same names). The page is full to its last token (init's 109 end at G#FA4, and its arc cannot take token pages), so the anchor is the 12 bytes the page had left and the 8 the retired base held (preferences bytes 16-23); the zone's offsets stay at bytes 24-31, and the handles, ihi and both preferences blocks are where they were.
- **The generation** is a seqlock, as a mailbox's is (ferros_mailbox): odd while the kernel writes, and a reader that finds it odd or changed reads again. All of `AUX` is 0 until the clock has been read. The kernel writes its own copy with interrupts masked and each process's copy under its lock, opening the read-only page for the write.
- **A wasm kist** reads the same three places thru toka's `arc_load64` and its counter imports, by the same ferros_sys code: toka did not change.
- **The std port** (crates/rt `time::eagle`, which takes no crate but core) reads the same places with the same arithmetic.
- **Checked on a built payload:** the vault's read is four loads, the counter, a subtraction, a shift, `umulh` and an addition, with no call; no payload's read path calls a 128-bit divide (the calls left in clock, map, gps and camera are those programs' own interval arithmetic).
- **The old way wrote nothing to a running process:** the kernel's write of the base and the zone's offsets went thru a path the read-only grants page refuses, so a process kept the values it was spawned with. Both now go thru the page's open and close (process.rs `set_wall`, `set_anchor`).

## Checks and steering

Owner, 2026-12-08: "My view on the tracking is if we're ahead a second now and we check in an hour or two, random between those of course so we don't spike traffic, then figure out what our adjustment would be to land on that with the second offset linearly expanded to that point, then check and repeat. if we can't check, we adjust it back to what we think is linear."

- **When:** the next check is due an hour plus a uniform draw of up to an hour more, from the firmware's generator (kernel rtc.rs `period`). It is a real deadline the owner asked for, kept as a counter value the kernel's existing pass compares; nothing wakes for it.
- **The rate** is two parts (ferros_tz `anchor::Steer`, a pure function tested on the host):
  - the **estimate**, "what we think is linear": the rate that would have held the offset still, learned from two checks. A measured rate further than a part in 2^10 from nominal is no crystal's and is refused;
  - the **catch-up**: the known part of the offset spread linearly over the ticks to the next check, so the clock lands on the reference then. Ahead runs slower, behind faster; never a jump and never backward.
- **The floor on the rate:** an offset over a part in 2^10 of the time to the next check (3.5 s for an hour) is not slewed, so the rate is always within a part in 2^10 of the estimate and the estimate within a part in 2^10 of nominal. Such an offset is left as it is and said in the log: setting the time is a deliberate act, open below.
- **A missed check** drops the catch-up and the clock runs at the estimate alone.
- **Each rate change** is one exact move of the anchor.
- **Witnesses in families** (owner, 2026-12-08, to grouping sources as kohi groups entropy's: "Yup. that's what I had in mind."; "we have six eggs and I don't think any of them are nunc. Four from space, one from our carrier/SIM and one from a network time server, say an ET stamp from a random cloudflare packet we get."): a reading is a family, a source's name, the time it claims and its bound. The families are space (the GNSS constellations, each a source), carrier (the modem's network time), network (a server's stamp), local clock (the RTC) and fleet (another device of the person's). The clock is steered only when two or more families agree, every reading's interval overlapping every other's, toward the middle of what they share (`anchor::agree`). One family alone, however far off it says the clock is, is logged and moves nothing; families that disagree steer nothing and the log says so.
- **What is wired** is in "Witnesses, the set and the RTC's write" below: the RTC is measured and said, the carrier's time and a server's stamp are the two witnesses a device holds by itself, and every check writes one line to the flash log, each source's offset in microseconds with its bound, the verdict, the rate against nominal in parts in 2^40 and the seconds to the next check, all A# numbers.

## Witnesses, the set and the RTC's write (built 2026-12-13, the set run on komodo 2026-12-22)

Run on komodo, 2026-12-22: its RTC stood A#41977 s (11 h 39 min 37 s) behind, and with no modem, no GPS time and no fleet exchange the only witness was fgtw.org's stamp, so every check said "one family alone, nothing moved" and the device stayed behind. The cable's reading handed in as the second family (`diag "rtc witness"`, the dev box NTP-synchronised) and a check brought: "two families agreed", the clock set whole and the RTC written, the server's reading then A#0 µs from the clock and the cable's A#121322 µs. A device with one witness of its own never corrects itself; that is the rule as built, and it stays (owner, 2026-12-22, asked whether one family may set a clock that far off: "I like it the way it is. two or more.").

Owner, 2026-12-13: "Clock fixes and sync needs put in. the drift is getting very bad."; "time can be set as much as you want as long as the user has it set to sync. could be years off, but yes, trusted sources. So yes on the ferros writing to the hardware clock, that should be as close as we can get it." Measured that night on the Pro: the RTC 306 to 307 s behind the dev box's NTP time, the published clock within a second of the RTC over hours. The clock was not drifting fast; it was started from a wrong RTC at every boot and nothing ever corrected either.

- **A reading is handed in, never asked for.** The process that has a source hands the kernel its reading when the source speaks (ferros_sys `zone::reading`, SYS_ZONE op 8): Eagle oscillations, the source's own bound, and the counter when it was true. The family is the caller's, by name and never a kist: the modem's is the carrier's, the GPS driver's space's, the identity service's a server's. The kernel keeps the latest of each family (rtc.rs `witness_held`).
- **A held reading is carried to the check** by the counter (ferros_tz anchor `Held::at`), its bound widened by a part in 2^14 of the time since (61 parts in a million, the power of two above a handset crystal's worst 50): an old reading says less and is never dropped for its age.
- **The RTC is no witness** (`Family::witness`): it is whatever was last written to it, as "The costs, reasoned" below already said. It is read and said at every check and left out of the agreement, so a wrong RTC can no longer stop two witnesses that agree.
- **The carrier's time** (payloads/modem, at every NITZ): the indication's year, month, day, hour, minute and second, UTC (read from two dumps against the dev box's clock). The network stamps whole seconds and states no accuracy, so the reading is the second after the stamped one within 2 s either side; a check's line says how far it lay from the others.
- **A server's stamp** (payloads/fgtw `stamp_to_clock`, at every answer from fgtw.org; owner, 2026-12-08: "an ET stamp from a random cloudflare packet we get", and 2026-12-14: "We get time from cloudflare too, no?"): the answer's HTTP `Date` header, written by the Cloudflare edge that served it in whole seconds (ferros_tz `eagle_from_http_date`, the fixed form alone). The edge wrote second S between the request leaving and the answer's first bytes, so the reading is the middle of S to S + 1 s + the exchange's length, its bound half of that; a slow exchange widens only its own bound. It is unsigned and over plain HTTP, so anyone on the path can write it: one family's word, which with the carrier's makes the two a device holds by itself. Seen from the dev box 2026-12-14: fgtw.org's `Date` equal to the box's NTP second.
- **The set.** Where two or more families agree and the offset is more than the slew's part in 2^10 of the period, the anchor is set to the agreement whole, forward or back, at the estimate's rate (`Anchor::set`), the estimate's baseline starts again (`Steer::set`), and every process gets the new anchor and the zone's offsets. The log has the check's line under the old time and "clock set: moved forward/back by A#n µs" under the new. This answers "A fresh device whose RTC is far off" and "What a deliberate set does" for the agreement's set; a set by the person's hand is still not offered.
- **Sync** (the settings document's `clock_sync`, 1 or absent on; rtc.rs `SYNC`; `diag "rtc sync 0|1"`): off, a check measures and says, and neither the rate, the time nor the RTC moves. It is this device's setting and has no row in Settings yet; whether it follows the person is open below.
- **The RTC's write.** After a check whose agreement stood, an RTC more than a second from the published time (or unreadable as a date) is written: its seven registers for a second at least half a second on (`stage`: second, minute, hour with bit 6 from noon, a one-hot weekday with bit 0 Sunday, day, month, year since 2000, as rtc-s2mpg14.c `s2m_tm_to_data`), then the update register's write bit pulsed as that second begins (`strike`: WUDR, bit 1), the service loop spinning the last stretch to it, a quarter second at most. An RTC already within its second is not written: a write every check would be a write for nothing. Whether the chip starts its second at the pulse is not known from the driver; `diag "rtc edge"` measures where in the published second the RTC turns.
- **The record** (owner, 2026-12-14: "would be good to track and show the last time we had a trusted sync event and what sources those were, descrepencies, RTT, metadata and all that"; rtc.rs `Sync`): the last check whatever it came to (when; held, slewed, set, one family alone, disagreed, nothing read, or agreed with sync off; what the agreeing families shared; how far a set moved the time) with every source in it (space, the carrier, a server, the fleet, and the RTC as measured): the clock less its reading, its bound, the reading's age and how long its own exchange took (the round trip; 0 for a source that only speaks, handed in with the reading as SYS_ZONE op 8's x4). And the last agreement of two or more families: when, by which sources, and when the RTC was last written from one. The agreement's when and by whom are kept in the settings document (`clock_agreed`, an Eagle time; `clock_agreed_by`), one small write an agreement, so they are there after a restart; the rest is this boot's. Read by any process (SYS_ZONE op 9, ferros_sys `zone::sync`) and said by `diag rtc`. No page shows it yet.
- **A check comes at once** when a reading is handed in and no agreement has stood this boot; after that, at the hour or two as before. `diag "rtc check"` brings one.
- **The cable's reading** (`diag "rtc witness <Eagle oscillations> <bound>"`): the development computer's time as a fleet device's reading, for a bench with one radio witness. It is the development console's, not the fleet session's exchange with a nonce that "Peers as witnesses" specifies, and a production device has no such command.
- **Not built:** GPS time (the fix message's `lms` field is not yet shown to be the satellites' time and not this device's own aiding returned; it needs a fix to measure), a server's stamp asked with a nonce and signed (the stamp above is neither), the fleet's exchange, the weights and the two sums.
- **Tested on the host** (ferros_tz, 24 tests with the calendar's): the read against exact 128-bit arithmetic over eight counter rates from 1 MHz to 1 GHz, never ahead, and a 500 kHz counter refused; a set and a rate change exact at the move; a second ahead and a second behind landing at the next check; a missed check back to the estimate; the estimate converging under a constant 20 parts in a million; monotonic thruout; one family alone moving nothing however far off; two agreeing steering to their overlap; two disagreeing steering nothing.

## Peers as witnesses: the mesh (specified 2026-12-12, not built)

Owner, 2026-12-11 and 2026-12-12: "Once we build a couple timepieces and get a few more peers online, our relpies from all our peers, assuming each machine tries to sync from a trusted high accuracy source shoud converge on a number and anything ahead of that plus our latency on the nose should be dropped"; "It'll eventually become a self synchronous mesh"; "Ping everyone in the phonebook, then do some maths. After that, I'd say log for the initial stage, then test. if that's good? Then we do the dropsiez."

This adds two families to "Checks and steering" above and changes nothing in it: a reading is still a family, a source, the time it claims and its bound, and the clock is still steered only where families agree (`anchor::agree`).

### The exchange

- **Asked of:** the person's own devices (the family `fleet`) and the people in their phonebook (a new family, `peers`), over the exchanges those devices already have (Photon Transport between attested devices). It is asked at the check's own deadline, an hour plus up to an hour, and nowhere else; no new timer.
- **The question** carries a fresh nonce and the asker's send time on its own counter.
- **The answer**, signed by the answering device's key over the nonce and its fields: its Eagle time at the reply, its own bound on that time, the families its last agreement stood on, how long ago that agreement was, and how many hops from a reading that is not `fleet` or `peers` (0: it holds one itself).
- **The reading made of it:** the claimed time moved to the middle of the round trip, with a bound of half the round trip plus the answerer's own bound plus the answerer's drift since its last agreement (its measured rate's uncertainty times that age). Latency is in the bound; it is never an allowance added on top of a stamp.
- **An answer with no nonce match, a bad signature or a round trip that the counter says ran backward** is not a reading.

### The sum

- **One reading a person, not a device.** A person's devices are first brought to one interval (the overlap of those that overlap, the tightest where they do not); a person with many devices counts once.
- **The family's interval** is the one the most people's intervals share (Marzullo's intersection), and it is a reading of the `peers` family only where more than half of those who answered share it and at least three people answered. Fewer says so in the log and gives no reading.
- **No loops.** An answer whose hops count is not less than the asker's own, or whose last agreement stood only on `fleet` or `peers`, is logged and not counted toward a reading: a mesh with no outside reading anywhere agrees with itself and proves nothing.
- **`fleet` and `peers` are two families for the agreement rule only where their answers do not rest on one another** (the hops rule above decides). With the RTC's one-second bound as the third, a device with no GNSS, no carrier and no server still has two families to agree.
- **No family is privileged, and one standing apart is outvoted only by two that agree** (owner, 2026-12-12: "if nunc-time and 42 peers say it's tuesday and my GPS says it's not..."). GNSS time is an unauthenticated radio signal and can be spoofed, jammed or wrong after a cold start; a count of people alone can rest on one upstream. So: where two or more families that do not rest on one another agree (nunc and `peers`, say, the peers' answers not themselves resting on that nunc reading or on GNSS) and one family stands apart, the clock steers to the agreement, the family apart is logged with its offset and marked faulted until it agrees again, and the person is told in words where it is the device's own receiver (its positions are then suspect too, GPS.md). One family against one, or `peers` alone against any outside reading, steers nothing, as today. This settles "Whether a reading may be outvoted" below for this case.

### Weights (specified 2026-12-12, not built)

Owner, 2026-12-12: "So does it become a trust weight then?"; "I think it all comes down to human control. That's essentially what money is so if we can estimate in fiat how much it would 'cost' to realistically adjust a source"; and of the numbers: "this might be a hardcoded weight exemption. I don't think it's massively important as long as we get it close."

- **What a weight is:** an estimate of what it would cost, in money and in people who must agree, to make that source say a wrong time to this device. The clock's safety is then the cheapest set of sources holding more than half the weight.
- **Hardcoded, by his lean, as an exception to the rule against guessed constants:** one table in ferros_tz, each weight a power of two, each with its reason beside it, close and not exact. Real figures replace an entry when someone brings them. Proposed, for him to correct:
  - GNSS time, 2^0: a radio that costs a few hundred dollars, in range of the device; unauthenticated.
  - carrier time, 2^1: a false base station in range, or one insider.
  - one person in the phonebook, 2^1: one person's device or keys; a false person costs a pairing in the flesh each.
  - a server's stamp, 2^1: one operator.
  - nunc, 2^3: authenticated servers of separate operators, together.
  - the person's own fleet, 2^3: a device of theirs taken, after which the clock is the least of it.
  - the RTC, 2^0: it is whatever was last written.
- **One share a set of humans.** Sources that rest on one upstream, or that one person or one organisation controls, share one weight; this is the independence rule above, said as cost.
- **Devices buy accuracy, not votes.** A person's devices tighten that person's interval; the person's weight does not grow with their count, and no one person holds more than a quarter of the weight counted at a check.
- **Within a weight, precision.** Among readings of equal weight the tighter bound counts for more (the inverse square of the bound), which is where ten devices help.
- **The record is the check on the table.** From stage 0 the log keeps, a source a check, how far its reading lay from the agreed interval. A source that keeps standing apart loses its weight until it has agreed again for as long as it stood apart; the table's entry for its family is then looked at by a person.
- **Kept hard, whatever the weights:** an unauthenticated source never moves the clock alone; no one upstream holds more than half; the slew stays a part in 2^10, so a second of lie takes 2^10 seconds of holding it.
- **Steering with weights** replaces the count of families in `anchor::agree`: the clock steers to the interval that more than half the weight shares, where at least two independent shares are in it.

### Floors, ceilings, and why only the future is refused (specified 2026-12-12, not built)

Owner, 2026-12-12: "a couple outliers way in the past would never skew our clock since we'd only count pings from peers that are online"; "The future one I think is the actual problem".

- **A reading says which side of now it can prove.** An authenticated broadcast (Galileo's signed navigation message, whose keys are released only after the message; any signed stamp) can be replayed late and never made early, so it proves a floor: now is no earlier. A question with this device's nonce and a signed answer (nunc, the exchange above) proves both sides, to the round trip. An unauthenticated source (plain GNSS time, the RTC) proves neither.
- **The clock counts only live answers.** A reading comes from an exchange this device began, with its nonce, at its own check. Nothing stored, relayed or received unasked is a reading, so an old packet cannot move the clock however old its stamp.
- **A stamp in the past is never refused for its age.** A forget made offline, a message queued without a link and a fact relayed by a sibling all carry true old stamps. An old stamp gains nothing: it loses every later-wins merge, and a message is ordered by its receipt with the sender's time kept as their claim. A replay of a live exchange is refused by its nonce, not by a time.
- **A stamp in the future is the harm.** It wins every merge until real time passes it, and each device that then changes that fact stamps one past it, so one wrong clock carries the others' stamps forward with it. Stage 3's refusal is for this alone.
- **The refusal needs a ceiling.** It rests only on readings that prove a ceiling (the nonce exchanges). A floor-only reading is used to catch a clock that has fallen behind, which matters here because a replay that sets this device's clock back would make honest stamps look future: a device whose floor reading stands later than its own clock refuses nothing until it has agreed again.

### Two counts: a floor's weight and a ceiling's (specified 2026-12-12, not built)

Owner, 2026-12-12: "we need to check all the sources for signatures and have a two count. one for floor and one for ceil. Cost is not the same."

- **Every source is checked for a signature first.** A reading says whether it was signed and by what, and whether this device verified it. An unsigned reading, or a signed one this device could not verify, carries the least weight on both sides and never moves either bound alone.
- **Each source has two weights**, because making a source say a time later than the truth and making it say one earlier cost different things. The floor's weight is what it costs to make the source claim too late a time (so its "no earlier than" is wrong); the ceiling's weight is what it costs to make it claim too early a time or to hold its answer back (so its "no later than" is wrong). This table replaces the single column in "Weights" above; powers of two, close and not exact, for the owner to correct:

| Source | Signed | Floor's weight | Ceiling's weight | Why they differ |
|---|---|---|---|---|
| GNSS time, plain | no | 2^0 | 2^0 | a cheap radio says anything, either way |
| Galileo with its signed message | yes, delayed keys | 2^3 | 2^0 | cannot be made early without keys not yet released; a recording played late is cheap |
| carrier time | no | 2^1 | 2^1 | a false base station says anything |
| a signed stamp received unasked | yes | 2^1 | none | it proves its signer saw that time; held back as long as anyone likes |
| one person, asked with a nonce | yes | 2^1 | 2^1 | that person's keys either way; holding the answer back only widens its own bound |
| a server's stamp, asked with a nonce | yes | 2^1 | 2^1 | one operator |
| nunc | yes | 2^3 | 2^3 | separate operators together |
| the person's own fleet, asked with a nonce | yes | 2^3 | 2^3 | a device of theirs taken |
| the RTC | no | 2^0 | 2^0 | whatever was last written |

- **Two sums.** The floor is the latest time that more than half the floor's weight says now is no earlier than; the ceiling the earliest that more than half the ceiling's weight says now is no later than; each with at least two independent shares in it. Now is between them, and the bound is their distance. Where they cross (the floor later than the ceiling) the sources disagree: nothing steers and the log says which stood where.
- **What each sum is for.** The ceiling's sum is what stage 3's refusal of a future stamp rests on. The floor's sum is what catches a clock set back. Steering needs both.
- **The limits in "Weights" hold on each side by itself:** no one upstream more than half of a side, no one person more than a quarter of a side, and the record kept a source a side.

### The costs, reasoned (specified 2026-12-12, not built; supersedes the two tables above)

Owner, 2026-12-12: "you gotta get way closer and more organic and proper logical about the weights/dollar figures."

**A weight is a price in dollars, not a rank.** If weights are prices, the sum of the weights that agree is what an attacker must spend to make that agreement lie, and the device can say the price of its own clock. A rank (1, 2, 8) cannot: three cheap sources of rank 2 would outvote one dear source of rank 8 for a few hundred dollars. So each entry below is an estimate of dollars, written as a power of two because none is known to better than a factor of two, and the sums are sums of dollars.

**The price of a source is its cheapest route**, the least of:
0. an outsider buying or building the means (capital);
1. the one human who controls the source deciding to lie, or being paid to (a source one person or one company runs is never worth more than that person's price, whatever it costs an outsider);
2. where the means must be near the device, being near it for as long as the lie must be held. The slew is a part in 2^10, so a lie of s seconds needs 2^10 x s seconds of holding it: a second costs 17 minutes in radio range, a minute costs 17 hours.

A price is for making the source lie to this one device. A tool already owned is cheaper the second time, which the table does not credit: an attacker who has it is assumed to have it.

| Source | Signed | To make it say a LATER time (breaks its floor) | To make it say an EARLIER time or hold it back (breaks its ceiling) | Reasoning and where the figure is from |
|---|---|---|---|---|
| GNSS time, one plain constellation | no | 2^8 | 2^8 | A software radio and free software generate GPS L1 with any time: about $300 of hardware (Black Hat Europe 2015), $225 to $320 in later write-ups (rtl-sdr.com; GPSPatron 2021). In radio range, so the slew's holding time applies. |
| GNSS time, every plain constellation the receiver hears held to each other | no | 2^12 | 2^12 | All of them must be made to agree on the false time at once: wider radios or a commercial record-and-replay unit, about $5,000 to $6,000 (LabSat's listed starting prices); full simulators run past $100,000. This device's estimate; no published price for the attack itself was found. |
| Galileo with its signed message (OSNMA, operational since 2025-07-24) | yes, keys released after the message | 2^27 | 2^10 | Later: the message for a time whose key is not yet released cannot be made without Galileo's own signing keys; that is the ground segment of a state programme, priced here as out of reach of anyone but a state (a placeholder, not a quote). Earlier: record and play late, the replay unit above or two cheap radios, in range. Whether the Pro's receiver gives the bits to verify it is not yet known. |
| carrier time | no, as this device receives it | 2^10 | 2^10 | A false base station in range: $1,500 home-built in 2010 (DEF CON), less since. Whether the modem takes network time from an unauthenticated cell on today's networks is not checked here; if it does not, the route is one person inside the carrier, and the entry rises. |
| one server's stamp, asked with a nonce over TLS | yes | 2^15 | 2^15 | A false certificate for its name and a place on the path, or the operator's own word (route 1: one company). Holding the answer back only widens the round trip and so the reading's own bound; it cannot move the ceiling. This device's estimate. |
| nunc: n operators that share no owner, each asked with a nonce | yes | n x 2^15 | n x 2^15 | Each operator is its own price and they add, because all must lie alike. |
| one person in the phonebook, asked with a nonce | yes | 2^10 | 2^10 | Route 1 rules: the person can say any time for nothing, so one person is worth one person's price, put at $1,000 as what it takes to get one particular acquaintance to run something. Taking their device without them costs far more (below) and is not the cheapest route. A person who does not exist costs a pairing in the flesh. People add, each their own price, only where they share no household, employer or device vendor's fault. |
| the person's own fleet, another device asked with a nonce | yes | 2^16 | 2^16 | No route 1: it is the person's own. An outsider must take the device: brokers have offered up to $5 million to $9 million for a zero-click chain for a current handset (Crowdfense's public lists) and up to $20 million (Operation Zero, 2023) to own the means; per target, sold as a service, a commonly cited 2016 figure for NSO's product is about $65,000 a device plus a set-up fee (recalled, not re-read). 2^16 is the per-target figure. Devices of one person do not add: one fault takes them all. |
| the RTC | no | no price | no price | Whoever can write it already runs code on this device, and then the clock is not what they came for. It is not a witness against an attacker at all: it is the device's own memory of the time, with a bound that grows with drift, and it counts for its bound only. |

**The sums.** The floor is the latest time such that the sources saying now is no earlier are worth more, in dollars, than the sources saying otherwise; the ceiling likewise. Each needs at least two sources that share no upstream and no controlling human, and no one source counts for more than the rest of its side together (else the dear one is the single egg).

**What the device can then say:** "this clock would cost about 2^n dollars to move", the lesser of the two sums, written in the log at every check. A refusal (stage 3) and any use of mesh time for something sensitive can then be held to a price the owner names for that use, where a fixed rule cannot.

**What the figures are not:** quotes. The radio prices are published; the certificate, person and state figures are this document's reasoning and are marked so. They are to be corrected by anyone who knows better, a line at a time, and the record of each source against the agreement (stage 0) shows where one was wrong.

### Stages

0. **Log only.** Every check asks, makes the readings and writes them to the flash log beside the RTC's: each person's offset and bound in microseconds, the family's interval or the reason there is none, the hops. Nothing steers on them and nothing is refused. The exchanges between a person's own devices also log the disagreement of their two clocks at every exchange they already make.
1. **Test.** From the logs of at least three devices over days: whether the intervals overlap, how wide they are on a LAN, on WiFi to WAN and on cellular, how fast they widen out of touch, and whether any device stood apart and why. The owner looks at the numbers and says go.
2. **Steer.** `fleet` and `peers` count in `anchor::agree`.
3. **Refuse** ("the dropsiez"). A stamp later than the receiver's now plus the receiver's own bound is refused, and the answer says by how much, so the sender learns its clock is the one ahead and sends again once it has agreed with its own witnesses. Only a device whose last agreement stood on two families may refuse; one on the RTC alone refuses nothing. What is refused: a fact of the identity space, a message's claimed send time (kept as the sender's claim, ordered by receipt), a kist's signed stamp. The bound grows with the time since the last agreement, so a device long out of touch refuses less, never more.

### What must hold before stage 3

- The bound is the measured one of the last agreement plus drift, never a constant.
- A device that is refused by everyone it asks says so on the glass in words, with its offset, and offers the deliberate set ("Open, for the owner": what a set does).
- A refusal is never silent toward one of the person's own devices: the change stays queued at the sender.

### Open, for the owner

- **Who is asked.** Everyone in the phonebook tells every contact, each hour or two, that this device is up and from which address. The choices: everyone; a draw of 2^3 people a check; only people this device already exchanged with since the last check (no new traffic at all). This document assumes the last, with a draw to fill up to 2^3.
- **A fresh device whose RTC is far off** (more than the part in 2^10 that is slewed): whether the first agreement after attest may set the clock, once, without the person.
- **Whether mesh time is ever enough for a sensitive operation**, or those wait for nunc as decided.
- **The least number of people** for a `peers` reading: three here, the fewest that can outvote one.

## Open, for the owner

- **Which witnesses, in which order:** GPS time ("GPS is cool and all, and there are eggs there so it's a thing we can use."), a fleet device, fgtw.org, the modem's network time, a server's stamp. The direction given is several independent witnesses; the RTC stays the boot anchor and a coarse check only. None but the RTC is wired, and no network time client is built.
- **nunc for sensitive operations** (owner, 2026-12-08: "if we are doing sensitive operations, not sure about you but I'd nunc-time that bitch"): nunc needs std, sockets and TLS on ferros, and GPS.md ("Keeping it fresh") has TLS staged after RAW video, so nunc is not wired. Which operations count as sensitive is open.
- **Whether a reading may be outvoted:** every witness must still share the overlap, so one standing apart stops the steering; the RTC no longer counts (above).
- **The largest offset slewed, and how fast:** a part in 2^10 of the period is this cut's choice, made so the rate's floor can be proven.
- **What a deliberate set by the person does:** the anchor takes a set exactly (`Anchor::set`), but nothing offers one yet, and a set backward breaks every "never backward" promise for that once.
- **Whether sync follows the person** (a personal setting follows the identity unless a hardware or risk reason holds it to the device): it is the device's alone as built.
- **The RTC's one-second grain:** the boot anchor is within a second of the RTC and no better until a finer witness steers it; reading the RTC at its second's edge would bring that under a tick's worth, if wanted.
- **The generation's 15 bits:** safe at a rate change an hour (1.9 years of writes between two instructions of one stopped reader); a policy that writes more often must look again.
- **An unread clock's face** shows the Eagle epoch (1969-07-20 20:17:40), not midnight.

## Two offsets

A zone has a standard offset and a legal one (its standard offset, or its daylight one while daylight time is in effect).
The kernel hands both to every process in the one wall slot (preferences bytes 24-31: standard in the low 32 bits, legal in the high 32; `rtc::packed`, ferros_sys `zone_offsets`).

| Base | Offset | Why |
|---|---|---|
| Arabic | legal | it matches the wall clocks, daylight time and all |
| Dozenal (DMS) | standard, all year | the date rolls with the clock, not the law (owner: "dozenal stays") |
| Hex | standard, all year | a linear count never jumps (the owner left hex to Claude) |

So in daylight season an arabic date and a dozenal one can differ for an hour a day; that is intended.
The rule is tzdata's own, the POSIX TZ string at the end of each zone file, read by `ferros_tz` (no_std, integer, no heap), which also says when the legal offset next changes: the kernel hands the offsets out again at that instant, a known deadline, never a poll.

## The zones document

`tools/tzvsf` writes one VSF document, stored on each device as the vault key `zones` (`ferros-bridge store put zones @zones.vsf`):

- a section `zone` for each of the 312 zones of `zone1970.tab`: `id` (the IANA name), `rule` (the POSIX string; every one is parsed by ferros_tz before it is written), `country` (ISO 3166 alpha-2, one value each, the country of the zone's principal place first) and `at` (that place, latitude and longitude in arc-seconds);
- a section `country` for each country with a mobile network: `id` and its mobile country codes (`mcc`), from mobile-broadband-provider-info's `serviceproviders.xml` (public domain, CC-PDDC): 152 countries, 156 codes.

The kernel reads it once into a table (`zone.rs`), and again when the bridge stores a new one.
Without it a zone by id has no rule (the fixed offset stands) and nothing can be found.

## Which zone

Two choices, each **automatic** (the zone found on the device; its zone by hand stands in until one is found) or **by hand** (an IANA id, or none: a fixed offset, a quarter hour at a time):

- **The identity's**, the person's: a fact in their identity space (ferros_space kind `ZONE`), the same on all their devices.
- **This device's own.**

The device follows the identity's choice while "follow my identity" is on (the default) and the identity has made one; otherwise its own.
Turned off, the device keeps a zone of its own, as the deck's "this device's own" does (IDENTITY-SPACE.md).

Settings flow identity to device only: the identity service (payloads/fgtw) writes the person's choice to the kernel at every join where it changed (SYS_ZONE op 4); nothing on the device is ever read back into the person's space.
A choice made on the clock page while following goes to the identity service (fgtw op 22), into the space and on to the fleet and fgtw.org, then to this device's kernel; refused before the first pull, as the deck's switch is.
Releasing the identity from the device forgets its zone.

## Found on the device

As Android does: the network first, then a position.

- **The cellular network.** The modem decodes every NITZ (SIT `IND_NITZ_TIME_RECEIVED`, G#0905) as the vendor's `ProtocolNitzData` reads it: the parameters after the 8-byte indication header are 0 the daylight flag valid, 1-6 the time (UTC), 7 the zone in signed quarter hours (the whole legal offset, daylight time in it), 8 the daylight adjustment in hours, 9 the weekday, 10 MM info, 11-16 the network as ASCII (MCC then MNC). It hands the MCC, the offset and the daylight flag to the kernel (SYS_ZONE op 0). `IND_MCC` (G#072D) hands in the country alone, once per change.
- **GPS.** The driver hands each new position to the kernel (op 1) as it keeps `gps.last`; the kernel takes it as a new clue only once the device has moved 1 << 10 arc-seconds (some 30 km). The position never goes into a measure. GPS runs only after attest.

Both are narrow rights of their own, by the caller's name as `SYS_STATUS` is, never the settings right.
The service loop's next pass finds the zone (`ferros_tz::find`):

- the zones of the network's country whose rule gives the network's offset now, and its daylight flag too when it gave one (failing that the offset alone, failing that the country alone);
- with a position, the one whose principal place is nearest (integer great-circle ordering, `ferros_tz::nearest`);
- without one, the first whose country is listed first (zone1970.tab puts the most populous first), but only when the network gave an offset or the country keeps one rule: a country of several zones and no offset names none, and an offset alone names nothing.

Nothing named keeps the zone found before, unless the network now says a country it is not in.
The zone found and what found it are kept in the device settings, so a boot has its zone before any network.

**The position is a fallback until zone regions exist.**
The nearest principal place is not the zone a place is in: near a border, a place can be nearer another zone's principal place than its own.
Region boundaries (timezone-boundary-builder, from OpenStreetMap) are ODbL; whether ferros ships them is the owner's call.

## Kept

In the device settings document (SETTINGS.md): `tz` (the fixed offset), `zone` (this device's zone by hand), `zone_auto` (1, the default: automatic), `zone_follow` (1, the default), `zone_identity_auto` (present once the identity's choice was written) and `zone_identity`, `zone_found` and `zone_found_by` (1 the network, 2 a position).

## The clock page (payloads/map)

The zone in effect by name, its standard and legal offsets, where it came from; "follow my identity"; automatic / by hand; the zone by hand and "choose a zone"; the quarter-hour buttons only for a fixed offset.
The picker lists the regions (the IANA id's first part), then a region's places, alphabetical, from the kernel's list (SYS_ZONE op 6).
There is no typing: the map has no keyboard of its own (the attest screen hosts the one there is).

## SYS_ZONE (35)

- Op 0, the modem: x1 the MCC (0 none), x2 NITZ's legal offset in seconds east, x3 flags (bit 0 the offset given, bit 1 the daylight flag given, bit 2 daylight time on).
- Op 1, the GPS driver: x1 latitude, x2 longitude, in 2^-23 degrees.
- Op 2, Settings: this device's choice, x2 1 automatic, x3/x4 its id by hand (length 0: none).
- Op 3, Settings: x2 1 follow the identity's choice.
- Op 4, the identity service (fgtw): x1 0 by hand, 1 automatic, 2 forget; x2/x3 its id.
- Op 5: the state into x1/x2 (ferros_sys `zone::State`). No capability: the zone is what the clock shows whoever holds the device.
- Op 6: every zone's id into x1/x2, each its length then its bytes; returns the list's whole length.
- Op 7, the GPS driver (2026-11-11): the zone in effect's principal place (its `at`) into x1, 8 bytes, latitude and longitude as i32 arc-seconds; returns 8, or ERR with no zone in effect or no zones document. The driver's first aid when the person has no last fix (GPS.md "A rough start from the zone").

Ops 2-4 keep the settings document and put the choice back when the vault refuses.

## Bench

- `ferros-bridge diag zone`: the zone in effect, both choices, what was found and what was heard (the position only as known or not).
- `diag "zone net 311 -28800 0"`: the network's word as the modem hands it (MCC, offset in seconds east, daylight flag).
- `diag "zone at 122580 -425640"`: a position in arc-seconds (Los Angeles, 34° 3' N 118° 14' W), as the GPS driver hands it.
- `diag "pref zone America/Los_Angeles"`, `pref zone auto`, `pref zone none`, `pref zone_follow 0`.
