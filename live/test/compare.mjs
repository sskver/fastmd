// the wasm build against the native one: the corpus, the edges of the loader, and random
// documents. run by live/test.sh. to look for longer: compare.mjs NATIVE SECONDS SEED
import { spawnSync } from "node:child_process";
import { readFileSync, readdirSync } from "node:fs";
import { load } from "../web/fastmd.js";

const [native, seconds = "10", seed = "1"] = process.argv.slice(2);
const wasm = readFileSync(new URL("../web/fastmd.wasm", import.meta.url));
const corpus = new URL("../../corpus/", import.meta.url);
const read = (name) => readFileSync(new URL(name, corpus), "utf8");
const md = await load(wasm);

// in the order of the flag bits of `render` in live/wasm/src/lib.rs
const NAMES = ["tables", "tasklists", "footnotes", "autolinks", "singleTilde", "safe", "frontMatter"];
const options = (flags) => Object.fromEntries(NAMES.map((name, bit) => [name, ((flags >> bit) & 1) === 1]));

let checks = 0;
let failures = 0;
function check(ok, what) {
  checks++;
  if (!ok && ++failures <= 5) console.log("FAIL", what);
}

// every [markdown, flags] has to give the same html in both builds
function compare(cases) {
  const input = cases.flatMap(([text, flags]) => {
    const bytes = Buffer.from(new TextEncoder().encode(text));
    return [Buffer.from(`${flags} ${bytes.length}\n`), bytes];
  });
  const run = spawnSync(native, { input: Buffer.concat(input), maxBuffer: 2 ** 31 - 1 });
  if (run.status !== 0) throw new Error(`${native}: ${run.error ?? run.stderr}`);
  let at = 0;
  for (const [text, flags] of cases) {
    const eol = run.stdout.indexOf(10, at);
    const end = eol + 1 + Number(run.stdout.subarray(at, eol).toString());
    const want = run.stdout.subarray(eol + 1, end).toString();
    at = end;
    check(md.render(text, options(flags)) === want, `flags ${flags}: ${JSON.stringify(text).slice(0, 200)}`);
  }
}

const posts = readdirSync(new URL("posts/", corpus)).map((name) => read(`posts/${name}`));
const docs = [...posts, read("readme.md"), read("spec-0.31.2.txt")];
const edges = ["", "\0", "\ufeff# x", "a\ud800b", "\r\n# a\r\nb", "🎵 *é*", "---\nt: 1\n---\n# a", "é".repeat(3e6)];
compare([...docs, ...edges].flatMap((text) => [0, 1, 2, 4, 8, 16, 32, 64, 127].map((flags) => [text, flags])));

// what goes in through the raw exports, and that nothing leaks
const { alloc, render, html_len, memory } = (await WebAssembly.instantiate(wasm)).instance.exports;
function raw(bytes, flags) {
  const ptr = alloc(bytes.length);
  new Uint8Array(memory.buffer, ptr, bytes.length).set(bytes);
  const out = render(ptr, bytes.length, flags);
  return Buffer.from(new Uint8Array(memory.buffer, out, html_len())).toString();
}
check(raw(Buffer.from([0x61, 0xff, 0x62]), 0) === "<p>a\ufffdb</p>\n", "a bad byte becomes U+FFFD");
check(raw(Buffer.from("# x"), 0x7fffff80) === "<h1>x</h1>\n", "unknown flags are ignored");
const post = Buffer.from(posts[0]);
for (let i = 0; i < 2000; i++) raw(post, 127);
const size = memory.buffer.byteLength;
for (let i = 0; i < 4000; i++) raw(post, 127);
check(memory.buffer.byteLength === size, "the memory does not grow");

// random documents, mostly short: the simd code has its edges at 4, 8 and 16 bytes
let state = (BigInt(seed) * 2654435761n + 1n) & 0xffffffffffffffffn;
function below(n) {
  state ^= (state << 13n) & 0xffffffffffffffffn;
  state ^= state >> 7n;
  state ^= (state << 17n) & 0xffffffffffffffffn;
  return Number(state % BigInt(n));
}
const SYNTAX = [
  "*", "_", "**", "`", "``", "[", "]", "](/u)", "<", ">", "&", "&amp;", '"', "\\", "!", "![", " ", "  ", "\t",
  "\n", "  \n", "\n\n", "~", "~~", "www.a.hu", "www.", "://", "http://b.c", "@", "a@b.cd", "é", "🎵", "\0",
  "\r\n", "\r", "|", "\n- ", "\n> ", "\n# ", "\n```\n", "<!--", "-->", "<b>", "</b>", "[^1]", "\n[^1]: ", ":",
  "/", "w", "ww", "\x1f", "\x7f", "\u00a0",
];
const PLAIN = "abcdefgh xyz.";
function randomDocument() {
  if (below(5) === 0) {
    const doc = docs[below(docs.length)];
    const start = below(doc.length);
    return doc.slice(start, start + below(600));
  }
  const length = below(130);
  const density = [3, 9, 30, 90][below(4)];
  let text = "";
  while (text.length < length) {
    text += below(100) < density ? SYNTAX[below(SYNTAX.length)] : PLAIN[below(PLAIN.length)];
  }
  return text;
}
const end = Date.now() + Number(seconds) * 1000;
while (Date.now() < end && failures === 0) {
  compare(Array.from({ length: 10000 }, () => [randomDocument(), below(128)]));
}

console.log(`${checks} checks, ${failures} failed`);
process.exit(failures === 0 ? 0 : 1);
