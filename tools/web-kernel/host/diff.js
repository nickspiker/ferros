// One of the GPU service's comparers (gpu.js `Mirror`): a slice of the page's memory against the copy of what the GPU was last sent, the words that differ copied into that copy and their ranges answered.
// Several run at once over one job's slices: the compare is bound by how fast memory is read, and a core alone reads a client's block in a tenth of a second.
const CHUNK = 1 << 14;
onmessage = ({ data: { id, memory, sent, base, from, to } }) => {
    const now = new Uint32Array(memory.buffer, base, to), was = new Uint32Array(sent);
    const ranges = [];
    for (let c = from; c < to; c += CHUNK) {
        const end = Math.min(c + CHUNK, to);
        let first = c;
        while (first < end && now[first] === was[first]) first++;
        if (first === end) continue;
        let last = end - 1;
        while (now[last] === was[last]) last--;
        was.set(now.subarray(first, last + 1), first);
        ranges.push(first, last + 1 - first);
    }
    postMessage({ id, ranges });
};
