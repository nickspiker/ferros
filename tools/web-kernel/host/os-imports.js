// What the kernel's demo build asks of the page it runs in (kernel/src/machine/page.rs, kernel/src/page/*.rs, crates/hal/src/ufs_page.rs): its imports, the same for every worker.
// The kernel is the device's own (kernel/src, built for wasm32); this file is the hardware under it and nothing else: a clock, a console, a generator, a flash, a glass, and the starting and ending of workers.

// A worker's block (kernel/src/page/cores.rs `BLOCK`): its kernel stack, the kernel's note of what the worker is at its base.
export const BLOCK = 1 << 18;
// The kernel's own part of the memory (tools/web-demo.sh links it at 16 MiB): its cores' blocks from 48 MiB, its heap's first region from 64 to 128 MiB.
export const CORE_BLOCKS = 48 << 20;
export const HEAP = [64 << 20, 64 << 20];
// The whole memory in pages of 64 KiB: to where the programs' windows end (kernel/src/page/cachemap.rs `ARC_VA`).
export const PAGES = 0xF000_0000 / 65536;

// The flash: 4 KiB blocks by unit and number, kept only where something was written, in one buffer every worker shares.
// Words: 0 the lock, 1 the blocks held; then the table, three words a place (the block's number plus one, its unit, which held block it is); then the held blocks.
const PLACES = 1 << 17;
const TABLE = 16;
const DATA = Math.ceil((TABLE + 3 * PLACES) * 4 / 4096) * 4096;
// The most blocks held: 256 MiB of them.
const MOST = 1 << 16;

// The ferros partition where a development kernel takes it (kernel/src/ufs_device.rs `FERROS_BASE_LBA`, `FERROS_LAST_LBA`): unit 0's partition table says so, in the two blocks the kernel reads of it (kernel/src/partfs.rs `walk`).
const FERROS = [28_881_920, 62_436_346];

function disk(buffer) {
    const words = new Int32Array(buffer);
    const bytes = new Uint8Array(buffer);
    const lock = () => {
        while (Atomics.compareExchange(words, 0, 0, 1) !== 0) Atomics.wait(words, 0, 1, 1);
    };
    const unlock = () => {
        Atomics.store(words, 0, 0);
        Atomics.notify(words, 0, 1);
    };
    // The place of block `lba` of unit `lun` in the table, and whether it is held.
    const find = (lun, lba) => {
        let i = Math.imul(lba ^ (lun << 28), 0x9E3779B1) >>> 15;
        for (;;) {
            const at = TABLE + 3 * i;
            if (words[at] === 0) return [at, false];
            if ((words[at] >>> 0) === lba + 1 && words[at + 1] === lun) return [at, true];
            i = (i + 1) % PLACES;
        }
    };
    return {
        read(memory, lun, lba, n, dst) {
            const out = new Uint8Array(memory.buffer, dst, n * 4096);
            lock();
            for (let b = 0; b < n; b++) {
                const [at, held] = find(lun, lba + b);
                if (held) out.set(bytes.subarray(DATA + words[at + 2] * 4096, DATA + words[at + 2] * 4096 + 4096), b * 4096);
                else out.fill(0, b * 4096, b * 4096 + 4096);
            }
            unlock();
            return 1;
        },
        write(memory, lun, lba, n, src) {
            const from = new Uint8Array(memory.buffer, src, n * 4096);
            lock();
            for (let b = 0; b < n; b++) {
                const block = from.subarray(b * 4096, b * 4096 + 4096);
                const [at, held] = find(lun, lba + b);
                let s;
                if (held) s = words[at + 2];
                else {
                    // A block of zeros nobody wrote before is a block not held: it reads as zeros either way.
                    if (block.every((v) => v === 0)) continue;
                    s = words[1];
                    if (s >= MOST) {
                        unlock();
                        return 0;
                    }
                    words[1] = s + 1;
                    words[at] = lba + b + 1;
                    words[at + 1] = lun;
                    words[at + 2] = s;
                }
                bytes.set(block, DATA + s * 4096);
            }
            unlock();
            return 1;
        },
    };
}

// A new flash: empty but for unit 0's partition table.
export function newDisk() {
    const buffer = new SharedArrayBuffer(DATA + MOST * 4096);
    const header = new Uint8Array(4096), entry = new Uint8Array(4096);
    const h = new DataView(header.buffer), e = new DataView(entry.buffer);
    header.set(new TextEncoder().encode("EFI PART"));
    h.setBigUint64(0x48, 2n, true);
    h.setUint32(0x50, 1, true);
    h.setUint32(0x54, 128, true);
    // Any type that is not all zeros: the kernel reads the name.
    entry.set([0x25, 0x12, 0xB5, 0xA0, 0xC5, 0x61, 0x5A, 0x0F, 0xFF, 0xE7, 0x1B, 0x64, 0x4F, 0x9C, 0xA9, 0x54]);
    e.setBigUint64(32, BigInt(FERROS[0]), true);
    e.setBigUint64(40, BigInt(FERROS[1]), true);
    [..."ferros"].forEach((c, i) => e.setUint16(56 + 2 * i, c.charCodeAt(0), true));
    const scratch = { buffer: new ArrayBuffer(8192) };
    new Uint8Array(scratch.buffer).set(header, 0);
    new Uint8Array(scratch.buffer).set(entry, 4096);
    disk(buffer).write(scratch, 0, 1, 2, 0);
    return buffer;
}

// A worker's end, thrown out of the kernel when its thread is no more (`machine.end`).
export class Ended extends Error {
    constructor(block) {
        super("ended");
        this.block = block;
    }
}

// The imports for one instance of the kernel. `tell`: a message to the page (a worker posts it; the page handles its own).
// `programs`: the capsules the page carries, by name (os.js fetches them); only the worker that boots the kernel is given any.
export function imports(memory, diskBuffer, glass, tell, programs = {}) {
    const flash = disk(diskBuffer);
    const text = (at, len) => new TextDecoder().decode(new Uint8Array(memory.buffer, at, len).slice());
    return {
        env: { memory },
        machine: {
            // The counter: 2^20 ticks a second (kernel/src/page/platform.rs `cntfrq`).
            ticks: () => BigInt(Math.floor((performance.timeOrigin + performance.now()) * 1048.576)),
            thread: (block) => tell({ thread: block >>> 0 }),
            end: (block) => { throw new Ended(block >>> 0); },
        },
        platform: {
            log: (at, len) => tell({ log: text(at, len) }),
            // The browser's generator fills only memory that is not shared, so thru a buffer of its own.
            random: (at, len) => {
                const out = new Uint8Array(memory.buffer, at, len);
                for (let done = 0; done < len; done += 65536) {
                    const part = new Uint8Array(Math.min(65536, len - done));
                    crypto.getRandomValues(part);
                    out.set(part, done);
                }
            },
            restart: () => { tell({ restart: true }); throw new Ended(0); },
            // A program the page carries, by name: its capsule's length, and its bytes to `to` when `room` holds them; 0 when the page has none by that name.
            component: (name, nameLen, to, room) => {
                const c = programs[text(name, nameLen)];
                if (!c) return 0;
                if (room >= c.length) new Uint8Array(memory.buffer, to, c.length).set(c);
                return c.length;
            },
            civil: (field) => {
                const d = new Date();
                return [d.getUTCSeconds(), d.getUTCMinutes(), d.getUTCHours(), d.getUTCDay(), d.getUTCDate(), d.getUTCMonth() + 1, d.getUTCFullYear() - 2000][field];
            },
        },
        disk: {
            read: (lun, lba, n, dst) => flash.read(memory, lun, lba >>> 0, n, dst >>> 0),
            write: (lun, lba, n, src) => flash.write(memory, lun, lba >>> 0, n, src >>> 0),
            // Nothing outlives the page yet: the flash is the page's memory.
            sync: () => 1,
        },
        glass: {
            size: (which) => glass[which],
            present: (fb, width, rows, stride) => tell({ present: [fb >>> 0, width, rows, stride] }),
        },
    };
}
