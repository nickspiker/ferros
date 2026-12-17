// The demo's second thread: the same WebAssembly as the page (ferros_web_deck_bg.wasm), started again in a worker.
// It draws the attest mark's fine pass, which takes longer than a keystroke may wait, and it holds the vault: two files in this site's private storage in your browser, which only a worker may write the way the vault writes.
// A message that comes before the WebAssembly is up waits for it. If it never comes up, the page is told that nothing can be kept (the answer to its first question, tools/web-deck/src/work.rs job 1) and goes on without.
// The JavaScript is asked for under the page's own mark (this file's address carries it), so a browser's kept copy from an older build is never the one run.
const up = import("./ferros_web_deck.js" + self.location.search).then(async (m) => { await m.default(); return m.work; }).catch((e) => { postMessage([1, 0, String(e)]); throw e; });
onmessage = async (e) => { (await up)(e.data); };
