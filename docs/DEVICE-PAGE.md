# The Device page: the device as its kernel counts it

Status: the RAM half is built (kernel, ferros_census, the map, the display's picture ops, the strings) and has NOT RUN ON A DEVICE. The vault and disk half is not started ("The vault and disk half" below says what it needs).

The owner, 2026-12-09:
- "proper system monitor, vault, all the things. the only thing I thought of is literally tracing out the entire disk and same for ram into the GUI under a view button, you'd be surprised how much that helps."
- "RAM, RRRGGGBB is generally what I assign for bits, then make an image and sample it down so you can literally see the RAM in colour. Should have a refresh button too."
- "Hilbert is fine and build it how you want."
- The same evening: "ideally we drop the warrants all together and keep the system shit in system. RAM and disk view, shit like that?"

So the page is a settings page of the deck's program (payloads/map), shipped in the release, and no kist. docs/KUAHA-DEVICE.md holds the measurements and the plan this grew from.

## What the page shows

The page's key is `device`, after About in the settings ring (payloads/map/src/device.rs).

0. **Refresh**, and **View RAM** until the contents have been read once.
1. How long the census took (the call and its parse, by the timer). After a contents pass: the bytes of RAM read and how long the pass took.
2. **The picture.** One cell a 2 MiB frame of DRAM, every frame of both banks (about 6,000 on husky's 12 GB), laid on a Hilbert curve over the frame's index: squares of the curve stacked downward. It is drawn one picture pixel a panel pixel, never scaled ("The picture op" below): as many pixels across as the widest cut of the curve the page's width holds (1024 on husky's 1344, a cell 16 pixels square), centred on the page's ground between two cards.
   - Who holds it: each cell in its holder's colour. A process's arc is that process's own hue (a wavelength from 448 to 640 nm, stepped by the golden ratio so neighbours stand apart). The classes a process holds beside its arc, and the classes no process holds, are fixed softer hues. Free is the page's ground, the kernel and the firmware's memory the theme's greys.
   - What is in it (after View RAM): each pixel the mean colour of the bytes under it (8 KiB a pixel on husky), a byte read as RRRGGGBB. A pixel the kernel does not read is drawn in its cell's holder's colour.
   - The two forms are on the same curve at orders that nest, so a frame is the same square in both.
3. **A tap on the picture** names what is under the finger: the frame's address (G#), its number, its holder and class. A white dot marks it.
4. **Memory** by class: free, kernel, code and data (the arcs), windows, pucks, GPU, camera, shared, system programs, being wiped, held back, firmware, and the total.
5. **Processes**, the one holding most first: all it holds, and under it each class when it holds more than one. A kist is named from the person's own list by its thing; a system program by the kernel's name for it.
6. **The device**: the commit the kernel was built from, the boot slot, this boot's number in the flash log, the time since power on.

Every figure in 4 and 5 is a sum over the census's runs, the same runs the picture is drawn from, so the list and the picture cannot disagree.

A snapshot is taken when the page becomes the page on show and at each Refresh. It is dropped when another page, or the plane, is on show. Nothing polls and no timer runs.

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
- **The texels** (payloads/map/src/device.rs `texels`): 3 bytes each (red, green, blue, the codes a page op's colour carries), row by row. Each cell's square in its holder's colour; in the contents form each pixel the kernel read any of in its bytes' mean colour over that; where no cell lies (past the last frame) the page's ground. Made once for a snapshot, form, theme and cut, and named by the BLAKE3 of the bytes.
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

- **The deck's program waits in the contents pass.** It is one call; for its second or so the deck takes no touch. The call takes any window, so the pass can be cut into pieces with a frame between; that needs a way to ask for the next frame without a timer, which is a design for the map's owner.
- **The picture's opening cost is the map's.** The texels are made and handed over inside the draw that first needs them; the deck takes no touch for that long.
- **A picture taller or wider than a page op's fields reach** (16-bit coordinates, as every page op's; a scroll band's rows mod 2^14) is not drawn right: husky's is 1536 rows. A device with many times the RAM needs the page ops' own coordinates widened first.
- **The census and the contents are two moments.** The holders are as of the census, the contents as of the pass after it.
- **A frame the kernel took and no table names is counted as the kernel's.**

## Not built

- The zoom to a byte. Neither built nor forbidden: op 1 takes the window and the scale.
- More than one core for the pass.
- CPU shares, the GPU's slots, battery and temperatures (docs/KUAHA-DEVICE.md "The system").
- The vault and disk half.

## The vault and disk half (not started)

The RAM half has not run on a device, so this half was not begun. What it needs, none of which exists:

0. **A vault census call**, in the vault process (payloads/vault and crates/vault), answered as a typed VSF document as op 0 is: capacity, free, copies (2, or 1 degraded), each ring's health, and bytes per tenant summing to the capacity (the hold's items, the clips area, each kist's domain, each capsule, the system programs, the kernel ring, the logs, the kernel's own store).
1. **The extents by tenant**, from the bookkeeping and not the disk: runs of (blocks, tenant) in disk order, as the census's runs are for frames, so the disk draws on the same curve with the same code (ferros_census `hilbert` and `Layout` take any count of cells).
2. **Who may ask.** The vault serves processes by capability; the deck's program needs a way to ask it that a kist cannot use, the equal of `allowed`. That is a gate design for the owner.
3. **The plaintext scan** (minutes): every 4 KiB block read by the vault process and any block starting with VSF's magic outside the places meant to be plaintext named. It needs a way to run without holding the page, and a result that outlives the page.
4. **The page**: a second picture and list under the RAM's, from 0 and 1.

## For a release

Programs changed: the kernel (SYS_CENSUS, frames, cachemap, share), ferros_sys, the new crate ferros_census, the map, the display (ops 95 to 98; a map with the picture op needs a display with it, else the picture is not drawn and the map says the refusal), ferros_kept (`picture`), and ferros_lang (24 messages, which every program built with the catalogue carries: the map, ahau, the display, the hive). The translations of the 24 were written by the session that built the page and read by no speaker.
