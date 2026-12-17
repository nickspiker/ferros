// The demo's second thread: the same WebAssembly as the page (ferros_web_deck_bg.wasm), started again in a worker.
// It draws the attest mark's fine pass, which takes longer than a keystroke may wait, and it holds the vault: two files in this site's private storage in your browser, which only a worker may write the way the vault writes.
// A message that comes before the WebAssembly is up waits for it. If it never comes up, the page is told that nothing can be kept (the answer to its first question, tools/web-deck/src/work.rs job 1) and goes on without.
import init, { work } from "./ferros_web_deck.js";
const up = init().catch((e) => { postMessage([1, 0, String(e)]); throw e; });
onmessage = async (e) => { await up; work(e.data); };
