# The Device page: the device as its kernel counts it

Status: the RAM half is built (kernel, ferros_census, the map, the display's picture ops, the strings) and has NOT RUN ON A DEVICE. The vault and disk half has its vault side (the vault process's census and extents, the plaintext scan, the kernel's gate, the reader) and its page (the vault's rows, the disk's picture, the scan's button and rows; "The page" below), both of 2026-12-10, host-tested where pure and built, NOT RUN ON A DEVICE. The page's long work (the contents pass, the vault's documents, the picture's making and hand-over) is on a thread of its own since the same day ("Off the main loop").

The owner, 2026-12-09:
- "proper system monitor, vault, all the things. the only thing I thought of is literally tracing out the entire disk and same for ram into the GUI under a view button, you'd be surprised how much that helps."
- "RAM, RRRGGGBB is generally what I assign for bits, then make an image and sample it down so you can literally see the RAM in colour. Should have a refresh button too."
- "Hilbert is fine and build it how you want."
- The same evening: "ideally we drop the warrants all together and keep the system shit in system. RAM and disk view, shit like that?"

So the page is a settings page of the deck's program (payloads/map), shipped in the release, and no kist. docs/KUAHA-DEVICE.md holds the measurements and the plan this grew from.

## What the page shows

The page's key is `device`, after About in the settings ring (payloads/map/src/device.rs).

0. **Refresh**, and **View RAM** until the contents have been read once; while the pass runs, "reading RAM" in the button's place.
1. How long the census took (the call and its parse, by the timer). After a contents pass: the bytes of RAM read and how long the pass took.
2. **Which picture**, once there is more than one to show: who holds it, what is in it (after View RAM), disk (once the vault has answered). The display holds one picture, so the page shows one, at one place.
3. **The picture.** Of the RAM: one cell a 2 MiB frame of DRAM, every frame of both banks (about 6,000 on husky's 12 GB), laid on a Hilbert curve over the frame's index: squares of the curve stacked downward. It is drawn one picture pixel a panel pixel, never scaled ("The picture op" below): as many pixels across as the widest cut of the curve the page's width holds (1024 on husky's 1344, a cell 16 pixels square), centred on the page's ground between two cards.
   - Who holds it: each cell in its holder's colour. A process's arc is that process's own hue (a wavelength from 448 to 640 nm, stepped by the golden ratio so neighbours stand apart). The classes a process holds beside its arc, and the classes no process holds, are fixed softer hues. Free is the page's ground, the kernel and the firmware's memory the theme's greys.
   - What is in it (after View RAM): each pixel the mean colour of the bytes under it (8 KiB a pixel on husky), a byte read as RRRGGGBB. A pixel the kernel does not read is drawn in its cell's holder's colour.
   - The two forms are on the same curve at orders that nest, so a frame is the same square in both.
   - Disk: the vault's blocks on the same kind of curve, each in its tenant's colour ("The page" below).
   - While a picture is being made and handed over its place is the page's ground at its size, so nothing below it moves when it comes.
4. **One pixel**: how much of the RAM or the disk a pixel stands for (8 KiB of RAM, 32 KiB of disk on husky).
5. **A tap on the picture** names what is under the finger: of the RAM the frame's address (G#), its number, its holder and class; of the disk the run's tenant (and a clip's owner), its area and block numbers, its size. A white dot marks it.
6. **Memory** by class: free, kernel, code and data (the arcs), windows, pucks, GPU, camera, shared, system programs, being wiped, held back, firmware, and the total.
7. **Processes**, the one holding most first: all it holds, and under it each class when it holds more than one. A kist is named from the person's own list by its thing; a system program by the kernel's name for it.
8. **The vault**: capacity, free, copies (2, or "1, degraded"); every tenant with its swatch and size, the clips' owners under the clips; the plaintext scan's button and rows ("The page" below).
9. **The device**: the commit the kernel was built from, the boot slot, this boot's number in the flash log, the time since power on.

Every figure in 6 and 7 is a sum over the census's runs, the same runs the picture is drawn from, so the list and the picture cannot disagree.

A snapshot is taken when the page becomes the page on show and at each Refresh: the kernel's census at once, the vault's two documents by the worker. It is dropped when another page, or the plane, is on show. Nothing polls and no timer runs. At a Refresh what was read before (the vault's rows, the contents) stays on the page until its like comes, so the page does not fold up and open again.

## The calls

One syscall, `SYS_CENSUS` (54; kernel/src/census.rs, ferros_sys `census`), two ops (ferros_census `op`), both read only.

- **Op 0, the document.** The census as one complete VSF document (ferros_census `doc`): the frame's size, the commit (`hs`), slot, boot, uptime, and nested `bank` (a run of DRAM), `process` (its ASCII name as `a`; a kist's thing as `ht`), `run` (so many cells in a row held alike: class, and the holder's place among the processes). Answered its length; written only when it fits whole.
- **Op 1, the RAM image.** `pixels` pixels into the caller's buffer, pixel j the mean colour of the 2^log bytes of DRAM from byte `first + j * 2^log`. Four bytes a pixel: red, green, blue, and how much of the pixel was read (255 all, 0 none). Answered the bytes read. One line in the flash log a pass: bytes read, bytes not read, pixels, holds, microseconds.

### The gate

`allowed` in kernel/src/census.rs: the caller is not a kist, its name is `map`, and it holds the Settings capability. It is the pattern of SYS_SESSION (not a kist, named `fgtw`) and SYS_CONSOLE (not a kist, holds Settings) together. Everyone else is answered ERR.

The image call goes down to a byte a pixel, and at that scale a pixel is the byte: all eight of its bits are in the three channels. The owner's word on that is in docs/KUAHA-DEVICE.md ("the person sees their own device's memory down to the byte"). What keeps it from a kist is this gate, not the averaging. The page as built asks for a pixel a panel pixel: a frame cut four times each way on husky, 8 KiB a pixel.

## The picture op

The owner, 2026-12-10, on the picture drawn as rectangles (128 by 192 on husky): "I just expected way more resolution. It's super chunky." Then: "just always use the screen width for the image in pixels and literally draw it 1:1."

So the picture is texels, one a panel pixel, held by the display and named by one short page op. The rectangles are gone; both forms go this one way.

- **How fine** (ferros_census `Layout::sub_fit`): the most cuts of a cell whose picture is no wider in pixels than the page (the curve's width is a power of two, so on husky 64 cells cut four times, 1024 of the page's 1344), and none past the kernel's own rule that a pixel holds a byte. Whatever the page has left is margin either side. A page narrower than the cells themselves shows the middle of the picture; nothing is ever scaled, so a texel never straddles two pixels and never repeats.
- **The texels** (ferros_census `page::texels` and `page::contents`, tested on the host; until 2026-12-10 payloads/map/src/device.rs `texels`): 3 bytes each (red, green, blue, the codes a page op's colour carries), row by row. Each cell's square in its holder's colour; in the contents form each pixel the kernel read any of in its bytes' mean colour over that; where no cell lies (past the last frame) the page's ground. Made once for a snapshot, form, theme and cut, and named by the BLAKE3 of the bytes.
- **The hand-over** (the display's ops, payloads/display/src/main.rs; the pure halves in ferros_kept `picture`, tested on the host), as an icon's (ops 78 and 79):
  - 95 `picture have [name 32]` → [1] held whole, [0] not.
  - 96 `picture put [name 32][length u64][offset u64][texels…]`: a piece, in order from 0, 64 KiB at a time from the map → [0] more due, [1] whole, [2] no room, [3] refused (out of order, past the length, a length of nought, or whole with bytes that are not its name's), [4] not the system's.
  - 97 `picture drop`: the picture held let go.
- **The page op**: 98 `picture [x i16][y i16][columns u32][rows u32][name 32]`, 45 bytes: the picture `name` with its top left at (x, y). No size to draw at: a texel is a pixel. Each texel lands as the pixel an op 3 rectangle of its colour makes (`draw::opaque` of the code, under what is in front), so the holders look as they did. Nothing is drawn when that picture is not held whole at that size.
- **A scroll draws only the rows coming into view.** The op's bytes are the same frame after frame (its y is the page's own, as every op in a scroll band), so the ring's diff matches it (docs/GPU-COMPOSE.md 6.14); `op_moved` moves it by its y as it does text, and the draw walks only the rows and columns its clip lets thru (ferros_kept `picture::draw`).
- **The display's memory.** One picture at a time. Its room is asked of the arc at the length the put names, with no size or cap of the display's own; the arc's refusal is status 2, which the map says on the console and does not ask again for the same texels.
- **When it is let go.** The display wipes the picture's bytes when the map says so (op 97: sent when the Device page is no longer the page on show, and at a map's own start, for a map that ended on the page) and when another picture's first piece comes. The room itself stays the display's, as each of its rooms does (an arc gives back only from its top; a hole given back in its middle is address space lost for good, docs/ARCS.md), and the next picture is taken into it.
- **The gate.** All four are the system's alone, as ops 78 and 79 are: in the display's `names_surface`, so the caller's holdings are asked of the kernel, and each refuses a caller that is not the Settings holder or is a kist (`system`): 95 answers 0, 96 and 98 answer 4 (`NOT_YOURS`) and do nothing, 97 does nothing. Inside a batch too.
- **The tap and the dot** follow the same geometry: a panel pixel from the picture's corner is that pixel of the picture (`Layout::pixel`), and a cell is the square of 2^cuts pixels at its own place.

Not kept in the display beyond that: the pieces pass thru its request ring's rooms, where a piece's bytes lie until the next long message is taken into the same room.

## What is read, and the proofs

Written beside the code (kernel/src/census.rs `image`); in short:

0. **Only blocks the kernel's own map holds at their own address as a valid block of Normal write-back memory** (cachemap `own_normal`), looked at under the kernel lock and read under that same hold. Such an entry exists only for DRAM ferros owns: the pool's frames, the kernel's window, the Normal blocks given to the display, the USB driver and the GPU driver at boot. A read thru it is an ordinary cached load: no fault, no effect on a device.
1. **The entry cannot change under the read.** After boot only `frame_service` writes a block's own entry, under the kernel lock, which the pass holds from the look to the hold's last load.
2. **Not read, drawn by class**: Device memory (the modem's and AoC's shared memory, the secure world's, firmware's, carve-outs), non-cacheable memory (DMA buffers, the GPU's own memory, a frame the GPU service holds), and blocks cut into pages.
3. **The loads leave only clean lines** in the caches and the kernel writes nothing, so a frame a device or the GPU writes is not changed; the picture of such a frame may be stale. This rests on docs/GPU.md "GPU-cached buffers" and cachemap `cam_view_map`. It is argued, not tested: a second reader of the kernel's cache rules should check it.
4. **The caller's words** (window, scale) are checked: a shift of 64 or more, a window past DRAM, a first byte off a step and no pixels are refused.
5. The pass holds the lock 128 KiB at a time (`HOLD`) and lets it go between holds.

The page's side: the picture's tap is laid out by the same draw that keeps the picture's place, so its differences are never negative and its width never nought; `doc::parse` refuses a run whose holder is past the processes, a frame of 0 and a bank that ends before it starts.

## Measured, and not

Measured on the host: ferros_kept `picture`'s 8 tests (a texel a pixel, cut by the clip and the screen, rows drawn apart equal to the whole, under what is there, the pieces in order, each refusal and its wipe, bytes that are not the name's) and ferros_census's 17 tests (the document's round trip, the curve's round trip, neighbours, orientation and nesting, the layout's stacking and its inverse, the colour sums against a byte at a time).

Not measured, anywhere:
- The census's time. Expected well under a millisecond for the tables and some milliseconds for the document's encoding.
- The image pass's time, one core. From copybench's 16 to 19 GB/s for one X3 (2026-11-11), about 0.7 s for 12 GB if memory is the bound; the reduction may be the bound instead. The flash-log line gives it.
- The longest hold of the kernel lock: about 8 us at that rate; `diag lock` gives it on a development build.
- No split over the cores is built or guessed: one core first.
- The picture's making and hand-over: on husky 1024 by 1536 texels, 4.5 MiB, some 72 calls each waited on, at the page's opening, at each Refresh, at View RAM and at a change of form or theme. The map says the time on the console each time ("map: device: picture ...").
- The page's frame cost. A scroll draws the rows coming into view, a pixel each; a page sliding sideways draws the whole picture each frame (its x changes). Whether the display keeps pace is not known.
- How any of it looks. No frame of this page has been seen.

## Known limits

- **The census itself is still the main loop's**: op 0 and its parse, some milliseconds, at the page's opening and at Refresh. The contents pass, the vault's documents and the picture are the worker's ("Off the main loop").
- **The draw holds the snapshot's lock**, and the worker spins for it when it has an answer to put in: a draw's length at most, on a core of its own.
- **A picture taller or wider than a page op's fields reach** (16-bit coordinates, as every page op's; a scroll band's rows mod 2^14) is not drawn right: husky's is 1536 rows. A device with many times the RAM needs the page ops' own coordinates widened first.
- **The census and the contents are two moments.** The holders are as of the census, the contents as of the pass after it.
- **A frame the kernel took and no table names is counted as the kernel's.**

## Not built

- The zoom to a byte. Neither built nor forbidden: op 1 takes the window and the scale.
- More than one core for the pass.
- CPU shares, the GPU's slots, battery and temperatures (docs/KUAHA-DEVICE.md "The system").

## Off the main loop (2026-12-10)

Measured on the Pro that day: the contents pass (op 1) took 3.1 to 3.3 s for 10.3 GB, and the deck took no touch for all of it, because the page made the call inside the tap on the map's one main thread; the 4.5 MiB of texels were made and handed over inside the first draw that needed them.

The map already had the way: a thread of its own asleep on a word, woken by the main loop, its answer taken by the main loop at its next pass by a count (the stower's sizer, the quick row's worker, the Sound page's). The Device page has one such thread (device.rs `worker`, a 64 KiB stack in main.rs):

- The page asks by marking the snapshot (the scan's start, the vault's documents, the contents pass, a picture wanted) and waking the worker; the worker does each in that order, the picture last since each of the others changes it.
- The worker puts its answer in the snapshot it was asked for and moves a count; an answer for a snapshot that is gone (the page left, or refreshed) is dropped. The main loop sees the count at its next pass and draws the page again while it shows.
- A picture's colours are found on the main loop's thread, a run at a time, when the picture is asked for; the worker's part is whole numbers (the texels, their BLAKE3, the hand-over).
- The hand-over stops between pieces when the page is left; whatever of the picture the display then has, the worker tells it to let go (op 97), so the person's memory is in the display only while the page shows it. A display that started again in the middle is handed the picture anew at the next draw.
- The display's picture ops are now called from the worker while the main loop makes its own calls to the display. Argued, not run: every call is answered to its own caller, as the map's several threads already call the identity service at once.

No timer and no poll were added: the main loop's rest is the one it had.

## The vault and disk half (the vault's side and the page built 2026-12-10)

The owner, 2026-12-10: no warrant and no permission a person grants; this lives only on the system's page, and the check is structural and unseen.

Built: the vault process answers three questions, the kernel lets the deck's program alone ask them, ferros_census holds the two documents and their reader, and the page shows them ("The page" below). Not built: the tenants the vault's bookkeeping cannot tell apart ("What is not attributed" below).

### The calls

Three more ops of `SYS_CENSUS` (ferros_census `op`), behind the same gate as the RAM half's (`allowed` in kernel/src/census.rs: not a kist, named `map`, holding Settings):

- **Op 2, the vault's census.** x1 the buffer, x2 its room, x3 an offset into the document. Answered the document's whole length; its bytes from the offset written, one transfer at most (2^18 bytes).
- **Op 3, start the plaintext scan.** Answered 0 started, 1 one is running already.
- **Op 4, the scan's document**, asked as op 2 is: where the scan stands and, once it has ended, what it found.

The vault makes a document when offset 0 is asked and hands that same one out from every later offset, so a document read in pieces is one document. `ferros_census::vault::fetch` reads one whole from a closure over `ferros_sys::census`; `vault::parse` and `vault::parse_scan` read them. The map's worker calls them (device.rs `disk`, `fetch`).

### Who may ask, and why nothing else can

The vault process takes requests on one endpoint, and the kernel gives the right to call it to no process: a grant of `use vault` is refused at spawn (process.rs, "the vault endpoint is the kernel's to call"). Every request it serves is a message the kernel made: a process's `SYS_STORE` call stamped with its own scope's keys, the kernel's own calls, and now `VOP_CENSUS` (9).

`VOP_CENSUS` is made in one place, census.rs `vault_forward`, reached only from `SYS_CENSUS` past `allowed`. No `SYS_STORE` path makes it: those make ops 0 to 8 by their own rules and take no op from the caller. So a kist, and every program but the deck's, is answered ERR by the kernel and the vault never hears of it. The request carries no domain, so no key: the vault answers from its own bookkeeping and its own reads.

This is the mechanism the vault already tells its callers apart by (the kernel's stamp), and the gate the RAM half already has; nothing new was added to either.

### The census document

One complete VSF document, section `vault_census` (ferros_census `vault::VaultCensus`), taken from what the engine holds in memory and the clips' table (`engine::take`). No block is read for it.

- `block` (a block's bytes), `generation` (commits lived), `copies` (2, or 1 while a ring is lost), `settled` (whether the count of live blocks is whole yet after an open).
- `tract` (a tract's blocks), `live` (of them live, as the engine counts), `plow` and `reap` (blocks ever appended and ever reaped).
- `retried`, `relocated`, `averted`, `reaps`: the engine's events since the vault process started (a write whose read-back differed, a block written again further on, an append refused over a live block, a reap window done).
- nested `area`, in disk order: `kind` (0 ring A, 1 ring B, 2 the clips area), `blocks`.
- nested `owner`: `domain` (`hb`), the BLAKE3 of a domain's address key, which is how the clips' table names who holds a clip.
- nested `run`: `blocks`, `tenant`, and for a clip `owner` (its place among the owners, from 0).

The runs cover every block of every area once, in disk order, and none crosses from one area into the next; `parse` refuses a document where they do not. The blocks per tenant are sums over the runs (`tenants`), so they come to the capacity exactly and the list and the picture cannot disagree. The extents ride in the same document as the census because they are the census: a second op would be a second moment, and the two could disagree.

The tenants, as told apart today:

| tenant | what |
|---|---|
| 0 free | a tract's clean space |
| 1 spine | the vault's own roots and spine ring at each ring's start |
| 2 held | a tract's blocks between its reap and its plow |
| 3 ungrown | the rest of a ring's half, which the tract grows into |
| 4 clip | a clip's extent, its owner named |
| 5 clip free | the clips area's free blocks |
| 6 unread | the clips area when its table did not read |

The capacity is what the vault process owns: its two rings (8 GiB each) and the clips area (48 GiB), 64 GiB. The document holds no offsets into the partition: the vault process knows its windows by block and not where the kernel put them.

### What is not attributed, and what it would take

Held (tenant 2) is everything the vault keeps for anyone: every domain's sealed values (the hold's items, each kist's domain, each capsule, settings, the identity spaces), their index, and blocks dead until the reap passes them. It is one honest tenant because the vault's bookkeeping cannot say more without guessing:

0. **Live from dead, a block at a time.** The engine holds it (manifestus `LiveSet`: which positions are live, and which are the index's own) and `Vault` does not hand it out. Needs an accessor on `manifestus::Vault` for its live set (the set's own iterators are public already). With it the held run splits into live and dead exactly, with no block read.
1. **Whose a live block is.** A block carries its engine key, a hash made under its domain's address key; the vault holds a domain's keys only for the length of that domain's own request. Needs the kernel to stamp a census request with every domain it can derive (each scope in both classes, the items domain, each stowed kist's domain and capsule; the person's only while they are present), and the vault to list each domain's values and locate their blocks (`Store::names`, each head for its pieces, `Vault::locate_many`). That walks the whole index, seconds to tens of seconds on a full vault, so it would be a pass of its own as the scan is, not part of the document asked at each refresh.
2. **Which ring is lost** when `copies` is 1: `Vault` says degraded and not which (`Mirror::has_a` and `has_b` are not reachable thru it).
3. **What lies outside the vault process's windows**: the kernel ring, the flash log, the kernel's own vault (the system programs, the board values), the seed, the boot images. They are the kernel's, and a kernel-side document of the partition's layout would name them. (As built. Decided 2026-12-10, not built: the one vault takes the whole partition, so only the seed in the boot slots and the root ring at the start of each half lie outside the tract; RING.md "Partition Layout".)

### The plaintext scan

Run by the vault process on a thread of its own (`scanner`, a little core, as the clip recoverer), so the vault serves while it runs. Every 4 KiB block of both rings' halves and the clips area is read, 4,194,304 + 12,582,912 blocks (64 GiB), and each is one of (ferros_census `engine::classify`):

- all zeros;
- not starting with VSF's magic: ciphertext, or anything else;
- the engine's own sealed block (the magic, the hash of its body, its fields) whose value does not start with the magic;
- **named**: the engine's sealed block whose value does start with the magic (kind 1, a value kept in the clear, its engine key given; kind 2 when that key is the engine's own table of the clips' extents);
- **named**: any other block starting with the magic (kind 0).

What is meant to be in the clear inside the vault process's windows is one thing: the engine's envelope. Every block manifestus writes starts with VSF's magic and its body's hash, then the key it is kept under (a hash), its place, and its value; everything the vault process stores as a value is ciphertext sealed by ferros_store. So "starts with the magic" alone would name every block the vault holds; the scan looks inside the envelope instead. The seed and the boot images, the other places meant to be in the clear, lie outside the vault process's windows: it cannot read them and the scan says nothing of them.

Two things it will name on a device as built, both true and neither a fault of the scan:
- the engine's table of the clips' extents (manifestus `extent`), which the engine keeps in the clear: where each clip lies, its length, its hash, and the hashes that name it and its owner. Once in each ring for every version of it not yet reaped.
- a clip itself, where it starts with VSF's magic: clips are written once in the clear to the clips area (docs/RAW-VIDEO.md).

The document, section `vault_scan` (`vault::Scan`): `state` (0 never run, 1 running, 2 done, 3 a read failed, 4 no memory for the finds), `began` and `ended` (Eagle time), `total` and `read` (blocks), and once it has ended `zero`, `opaque`, `sealed` and nested `found` (`area`, `first`, `blocks`, `kind`, `key`), neighbours found alike joined into one. `parse_scan` refuses a finished document whose counts do not come to the blocks read.

It writes nothing: its only block calls are reads. Its result is kept in the vault process's memory, so it outlives the page and not the vault process: a restart of the vault process or of the device forgets it. Kept in the vault it would be a write for every scan, by the ordinary write path; not done, for the owner to say. Nothing rings when it ends: the page asks again when the person refreshes.

### Tested, built, argued

Tested on the host (`cargo test -p ferros_census`, and `--features engine` for the harness):
- the documents' round trips, the tenants summing to the capacity, the runs covering every block once (walked a block at a time), a ring in every shape of its two cursors, the clips in every shape, every refusal of `parse` and `parse_scan`, a document fetched in pieces;
- tests/vault_host.rs: a real manifestus vault on two files laid out as the vault process's windows, values sealed into it by ferros_store, a clips file and its table; the census taken by the code the vault process runs, and the scan fed every block of the three files. It names the value put in the clear, the engine's table and the clip's first block, in both rings alike, and nothing the store sealed.

Built only (production profile, payload check): the vault process's `census`, `scanner` and `scan_run`, and the kernel's `vault_forward`. The path from the syscall to the vault's reply has never run.

Argued, not tested: that no `SYS_STORE` call can make op 9 (read from process.rs: each forward picks its op itself); that the scanner's reads beside the serving thread's are safe (the recoverer and the read-ahead's reader already read beside it); that the two sequences keep the scanner and the serving thread off the kept result at once.

Not measured: the scan's time (64 GiB read on a little core: minutes), its heat, what it costs a recording or a large read running beside it, and the census's time (expected well under a millisecond past the table's first read).

Known limits:
- A scan that finds very many separate blocks builds a large document in the vault process's heap; the list of finds stops at a refused allocation (state 4), the document's own building does not.
- A scan cannot be stopped once started.
- The rings are assumed laid out alike (the engine writes every block to both), so ring B's runs are ring A's.

### The page (payloads/map/src/device.rs; the pure halves in ferros_census `page`)

**The vault's rows**, under Processes:
- capacity (the areas' blocks), free (every block nothing is kept in: a tract's clean space, a ring's part not grown into, the clips area's free blocks), copies: 2, or "1, degraded".
- one row a tenant, in the table's order, with its colour on the picture and its size; a tenant of no block is left out, free aside. They are `page::rows`, a regrouping of the runs, and come to the capacity exactly (tested).
- under the clips, each owner with its hue and its blocks, the one holding most first. An owner is shown as the first four bytes of its hash (G#), as a kist's card shortens a key: the vault names an owner by the BLAKE3 of its domain's address key, which the map cannot turn into a kist ("What is not attributed" 1).

**The disk's picture**, the third choice over the picture:
- The runs on the same curve as the RAM (`hilbert::Layout`), 2^cut blocks a cell, the cut the least whose layout is no wider than the page (`page::cut`), then cut finer to pixels only while a pixel still holds a byte (`Layout::sub_fit`, the RAM's rule). Never scaled.
- On husky: 16,777,216 blocks, 8 blocks a cell, 1024 across and 2048 down (two squares, one under the other), a pixel 32 KiB; the page says so in its "one pixel" row. 6 MiB of texels.
- A cell wholly one run's is that tenant's colour exactly; a cell several runs share (8 blocks hold a run's end) is the mean light of its blocks' colours (`page::texels`, tested against a block at a time).
- The colours: free and the clips area's free blocks the page's ground, the vault's own records and what did not read the theme's greys, a ring's part not grown into a faint grey, what is kept one soft hue, a clip its owner's hue (the golden-ratio steps the processes have).
- A tap names the run holding most of the cell's blocks, the earliest among equals (`page::under`, tested a block at a time): its tenant and a clip's owner, its area with the numbers of its first and last block counted from the area's first, its size.

**One picture at a time.** The display holds one picture, so the page has one place for it and a choice over it (who holds it, what is in it, disk), each choice shown once there is something to draw it from. A change of choice makes that picture's texels and hands them over, which lets go of the one before; the display was not changed.

**The scan**, in a card under the tenants:
- its button (not shown while a scan runs, or while the start is on its way: it cannot be stopped, and none is offered);
- running: how much it has read of the whole, and "refresh to update";
- ended: how much was scanned, then "nothing in the clear", or each find: what it is (a document, a value, the clips' table) and its area, and under it its block numbers and, for a value, the first four bytes of the engine's key; a read that failed and a list cut short for want of memory are said.
- Nothing rings when the scan ends and nothing polls: the scan's document is read when the page opens, at Refresh and right after a start.

**The strings**: 25 messages in ferros_lang, all sixteen languages, written by the session that built the page and read by no speaker.

Not on the page: the engine's events (retried, relocated, averted, reaps), generation, live and settled, which the document carries; how long a scan took (its two Eagle times are in the document); the finds are listed whole, however many.

Tested on the host (`cargo test -p ferros_census`, `page`): the cut (the finest no wider than the page, every block in a cell), the texels against a block at a time at several cuts and subs, the contents laid over only what was read, the rows coming to the capacity and the owners to the clips, the run under a finger against the census's own walks. Built only: device.rs and the worker. NOT RUN ON A DEVICE: no frame of it has been seen, and the vault's answers have never reached the page.

## For a release

Programs changed: the kernel (SYS_CENSUS, frames, cachemap, share), ferros_sys, the new crate ferros_census, the map, the display (ops 95 to 98; a map with the picture op needs a display with it, else the picture is not drawn and the map says the refusal), ferros_kept (`picture`), and ferros_lang (24 messages, which every program built with the catalogue carries: the map, ahau, the display, the hive). The translations of the 24 were written by the session that built the page and read by no speaker.

The vault and disk half adds: the vault process and the kernel (ops 2 to 4), ferros_census (`vault`, `engine`, `page`), the map again, and 25 more messages in ferros_lang (so ahau, the display and the hive again), their translations unread by a speaker too.
