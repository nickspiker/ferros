# Kūaha's device page: a system monitor and the whole vault (design, scoped 2026-12-09)

Status: scoped with the owner 2026-12-09; nothing built.
Superseded in part the same evening (the owner, in the release session): "ideally we drop the warrants all together and keep the system shit in system. RAM and disk view, shit like that?" No warrant-gated calls, for Kūaha or anything else. The views that read system internals (the RAM owner map and content image, the vault and disk as the system sees them, other processes' memory, CPU and GPU) are a system page shipped in the release, the release session's to build; Kūaha keeps what a kist may be given by a right (the hold's `usage()` under `items`, its own usage). "Who may see it" below is withdrawn.
Built since as a settings page: docs/DEVICE-PAGE.md says what the RAM half shows, its calls, its proofs and what is not measured; the vault and disk half has its vault side since 2026-12-10 (the census by what the engine's bookkeeping tells apart, the extents, the plaintext scan, asked by the deck's program alone), and no page yet.

The owner, 2026-12-09:
- "I feel Kuaha is a bit lean. I'd like to see system usage and really a whole snapshot of the vault"
- "proper system monitor, vault, all the things. the only thing I thought of is literally tracing out the entire disk and same for ram into the GUI under a view button, you'd be surprised how much that helps."
- "if we view the whole disk, first byte of each 4kb block it'll likely be R from VSF or other, or random since encrypt. Our much better image comes from the bookeeping itself."
- "RAM, RRRGGGBB is generally what I assign for bits, then make an image and sample it down so you can literally see the RAM in colour. Should have a refresh button too."
- On who may see it: "it's the user and it's the system kist, which in my opinion is the only one that will eventually ship in final production builds always with a warrant so it has access and can show the user exactly what's going on with their device."

## What Kūaha's device view shows today

Kūaha (docs/KISTS.md "Kūaha", its own repository at /mnt/Harbor/Code/kuaha) has a Device view over the hold's `usage()` (docs/HOLD-API.md "Kūaha"):
- the hold's items by kind, counted and sized, and their total;
- the clips area: used, free, the largest free stretch, each clip;
- each stowed kist's own domain, sized as it comes (about 1.17 s for ten kists on the Pro, nearly all of it Photon's values).

Everything else on the device is invisible to it.

## What the page adds

### The vault, whole

- **The vault**: its capacity, free, its copies (2, or 1 degraded), the rings' health.
- **Every tenant, summing to the capacity**, so nothing on the disk is unaccounted: the hold's items (have), the clips area (have), each kist's domain (have), each stowed kist's capsule (its code, apart from its data), the system programs (each boot slot's set, about 14 MB a release, docs/VAULT.md "The system's programs by content address"), the kernel ring, the kept logs, settings, the identity spaces, and the vault's own bookkeeping (spine, HAMT, tracts).
- **The disk view** (a view button): the disk traced out as an image from the vault's bookkeeping, each extent coloured by its tenant, free as free. Read from the bookkeeping, not the disk: small, milliseconds.
- **The plaintext scan** (its own button, minutes): every 4 KiB block read, and any block that starts with VSF's magic outside the places meant to be plaintext (the seed, the boot images) named. Every block of the vault should be ciphertext, so this backs the claim with a scan rather than with the code. A raw picture of the disk would show only noise for the same reason, so the scan reports, it does not draw.

### The system

- **Memory**: RAM total and free (the frame pool); each process's arc, GPU blocks, puck squares and window surfaces; the kernel's own.
- **CPU**: each process's share over the last stretch, each core's load and clock.
- **GPU**: the service's 7 client slots (the GPU's 8 address spaces, the firmware's one) and who holds each; how busy the GPU is.
- **The device**: release, boot slot, boot count (since the device was last wiped: LEDGER.md), uptime, battery, temperatures.

### The RAM view (a view button)

- **The owner map**: each 2 MiB frame (about 6,000 on the Pro's 12 GB) coloured by who holds it: free, the kernel, the display, each process, a GPU block, a puck square, a window surface, a region not the pool's (the secure world, the modem's carve-outs). The kernel's frame table already holds this; microseconds to build.
- **The content image**: every byte a pixel, coloured RRRGGGBB (3 bits red, 3 green, 2 blue, the owner's assignment), sampled down to the view by averaging. At the Pro's 1344 × 2992 each pixel stands for about 3 KB.
- **The cost**: one X3 reads 16 to 19 GB/s (copybench, 2026-11-11), so about 0.7 s for 12 GB; spread over the cores, nearer LPDDR5X's ~50 GB/s, about 0.25 to 0.4 s (not measured). Memory moves while it is read: the image is a picture of about that second, not an instant.
- **Who reads**: the kernel does the reading and the reduction, into a buffer Kūaha holds, at the scale it asks; a region that is not normal memory (no pool frame, not the kernel's) is skipped and drawn as its owner, never touched (a read there faults). Kūaha may ask any scale down to a byte a pixel: it is the person looking at their own device thru the system kist (below).
- **Refresh**: the owner's refresh button. The page is a snapshot taken when it opens and when the person asks again, the time it was taken shown on it; no polling (memory never sits still, so a bell on change would ring all the time).

## What is new underneath

0. **The kernel's census call**: memory, processes, CPU, GPU slots and the device, answered as one typed VSF document. The kernel has these numbers today only as text to the development bridge (`diag arcs`, `diag frames`), which a production device does not have. The owner map rides with it. The cheap part.
1. **The RAM image**: a kernel call that reads RAM by the rule above, into a buffer Kūaha holds, at the side it asks.
2. **The vault's census**: capacity, free, copies and bytes per tenant; the extents by tenant for the disk view. Work in the vault process.
3. **The plaintext scan**: in the vault process, reported as blocks named.
4. **Kūaha**: a device source beside its hold source (`HoldSource`), with a fake so the page is tested on the host as the rest of Kūaha is (every frame rendered at the Pro's size). The page: storage as one ring, each tenant a sweep, a tap opening its rows; a memory bar; processes sorted by memory; the GPU's slots; the two view buttons and refresh.

Order: 0, then 4 with what 0 and today's `usage()` give, then 1, then 2 and 3.

## Who may see it (the owner, 2026-12-09)

Kūaha is a system kist: in the owner's view one of the few kists that ship in final production builds ("Settings too, if that's a kist ... a couple others but ideally identity and system related only"), always warranted by the ferros key, so it holds the access to show the person exactly what is going on with their device. The calls above are granted to that warrant (Kūaha's developer and option, the ferros project key's), not to a right any kist may ask for, and there is no floor on the RAM image's zoom: the person sees their own device's memory down to the byte.

## Open, for the owner

- **The layout of the RAM image.** Address order in rows (a 2 MiB frame a thin strip), or along a Hilbert curve (a frame a compact block, neighbours in memory neighbours on the screen). Proposed: Hilbert.
- **Kept snapshots.** A snapshot kept as a VSF document to compare with a later one, or another device's over a link (a desktop Kūaha later is another member over the same core). Later.
- **Actions.** Read only first; stopping a kist or clearing its data from this page later.
