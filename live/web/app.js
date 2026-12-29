// fastmd live - render markdown while you type, with fastmd in wasm.
import { load } from "./fastmd.js";
import { createPatcher } from "./patch.js";

const OPTION_IDS = [
  "tables",
  "tasklists",
  "footnotes",
  "autolinks",
  "singleTilde",
  "frontMatter",
  "safe",
];
const TEXT_KEY = "fastmd-live:text";
const OPTIONS_KEY = "fastmd-live:options";

const source = document.getElementById("source");
const preview = document.getElementById("preview");
const timeEl = document.getElementById("time");
const sizeEl = document.getElementById("size");
const demoBtn = document.getElementById("demo");

const DEMO = `# fastmd live

type markdown on the left, the html appears on the right. everything renders as you type.

## a table

| option | what it does |
| ------ | ------------ |
| tables | gfm pipe tables |
| footnotes | notes at the bottom |

## a task list

- [x] build the parser
- [ ] break it again

## code

\`\`\`
fn main() {
    println!("hello");
}
\`\`\`

> block quotes work too.

there are footnotes[^1], and links like [commonmark](https://commonmark.org).

[^1]: small, at the bottom.
`;

let md = null;

function formatBytes(n) {
  if (n < 1024) return n + " B";
  if (n < 1024 * 1024) return (n / 1024).toFixed(1) + " KB";
  if (n < 1024 * 1024 * 1024) return (n / (1024 * 1024)).toFixed(1) + " MB";
  return (n / (1024 * 1024 * 1024)).toFixed(1) + " GB";
}

function currentOptions() {
  const options = {};
  for (const id of OPTION_IDS) options[id] = document.getElementById(id).checked;
  return options;
}

function save() {
  try {
    localStorage.setItem(TEXT_KEY, source.value);
    localStorage.setItem(OPTIONS_KEY, JSON.stringify(currentOptions()));
  } catch {
    // no access to localStorage: the page keeps working
  }
}

// saving waits until 300 ms after the last change, and happens at once on pagehide
let saveTimer = null;
function scheduleSave() {
  if (saveTimer !== null) clearTimeout(saveTimer);
  saveTimer = setTimeout(() => {
    saveTimer = null;
    save();
  }, 300);
}

window.addEventListener("pagehide", () => {
  if (saveTimer !== null) {
    clearTimeout(saveTimer);
    saveTimer = null;
  }
  save();
});

function restore() {
  let text = null;
  let stored = null;
  try {
    text = localStorage.getItem(TEXT_KEY);
    const raw = localStorage.getItem(OPTIONS_KEY);
    if (raw !== null) {
      const parsed = JSON.parse(raw);
      if (parsed !== null && typeof parsed === "object" && !Array.isArray(parsed)) {
        stored = parsed;
      }
    }
  } catch {
    // broken or missing values, or no access: keep the defaults
  }
  // an empty text comes back empty, not as the demo
  source.value = typeof text === "string" ? text : DEMO;
  if (stored !== null) {
    for (const id of OPTION_IDS) {
      if (typeof stored[id] === "boolean") document.getElementById(id).checked = stored[id];
    }
  }
}

// prepare: the patcher calls it for every new top-level element, before it is
// inserted. It wraps tables so they scroll inside their own box, and points the
// links that leave the page at a new tab.
function prepare(el) {
  const out = el.tagName === "TABLE" ? wrapTable(el) : el;
  // a table that is not the top-level element, in a list item or a quote, and a
  // nested table inside another table, get their own scroll box too. wrapTable
  // moves the table into the box, so the box goes back where the table was
  for (const table of out.querySelectorAll("table")) {
    if (table.parentElement && table.parentElement.classList.contains("table-wrap")) continue;
    const parent = table.parentElement;
    const next = table.nextSibling;
    const wrap = wrapTable(table);
    parent.insertBefore(wrap, next);
  }
  for (const a of out.querySelectorAll("a")) {
    const href = a.getAttribute("href") || "";
    if (!href.startsWith("#")) {
      a.target = "_blank";
      a.rel = "noopener noreferrer";
    }
  }
  return out;
}

function wrapTable(el) {
  const wrap = document.createElement("div");
  wrap.className = "table-wrap";
  wrap.append(el);
  return wrap;
}

// one click handler for the `#` links: they scroll the preview, and the target is
// searched inside the preview only, so a `#` link in the text can never match an
// id outside it, like the numbers in the top bar
preview.addEventListener("click", (e) => {
  const a = e.target.closest("a");
  if (a === null) return;
  const href = a.getAttribute("href") || "";
  if (!href.startsWith("#")) return;
  e.preventDefault();
  let id;
  try {
    id = decodeURIComponent(href.slice(1));
  } catch {
    return;
  }
  let target = null;
  for (const el of preview.querySelectorAll("[id]")) {
    if (el.id === id) {
      target = el;
      break;
    }
  }
  if (target) target.scrollIntoView({ behavior: "smooth", block: "start" });
});

const patcher = createPatcher(preview, prepare);

function formatMs(ms) {
  return (ms < 1 ? ms.toFixed(3) : ms.toFixed(2)) + " ms";
}

// performance.now() moves in steps of 0.1 ms in browsers and one render of the
// demo is far below a step: render until 2 ms have passed and divide by the
// number of calls, so a fast render does not show as 0.000
function timedRender(text, options) {
  const t0 = performance.now();
  let html = md.render(text, options);
  let calls = 1;
  let dt = performance.now() - t0;
  while (dt < 2) {
    html = md.render(text, options);
    calls += 1;
    dt = performance.now() - t0;
  }
  return { html, ms: dt / calls };
}

function render() {
  const text = source.value;
  sizeEl.textContent = formatBytes(new TextEncoder().encode(text).length);
  // the editor works fully even when the wasm did not load: saving included
  scheduleSave();
  if (md === null) return;
  // the options are read before the timer starts: only the render call is timed
  const options = currentOptions();
  const { html, ms } = timedRender(text, options);
  patcher.update(html, options.safe);
  timeEl.textContent = formatMs(ms);
}

let escapeSeen = false;

source.addEventListener("input", () => render());

for (const id of OPTION_IDS) {
  document.getElementById(id).addEventListener("change", () => render());
}

demoBtn.addEventListener("click", () => {
  if (source.value !== DEMO && source.value !== "" && !confirm("replace the text with the demo?")) {
    return;
  }
  source.value = DEMO;
  render();
  source.focus();
});

source.addEventListener("keydown", (e) => {
  if (e.key === "Escape") {
    escapeSeen = true;
    return;
  }
  if (e.key !== "Tab") {
    escapeSeen = false;
    return;
  }
  if (escapeSeen) {
    // escape and then tab moves the focus on, so keyboard users are not stuck
    escapeSeen = false;
    return;
  }
  if (e.shiftKey) return; // shift+tab keeps the default: focus back
  e.preventDefault();
  // insertText keeps the native undo stack, so ctrl+z still works
  if (!document.execCommand("insertText", false, "  ")) {
    source.setRangeText("  ", source.selectionStart, source.selectionEnd, "end");
    source.dispatchEvent(new Event("input", { bubbles: true }));
  }
});

async function init() {
  restore();
  try {
    md = await load("fastmd.wasm");
  } catch (err) {
    const p = document.createElement("p");
    const why = err && err.message ? err.message : String(err);
    p.textContent =
      "the wasm module did not load (" + why + "). build it with ./build.sh and reload the page.";
    preview.replaceChildren(p);
  }
  render();
  // the first render runs on the cold wasm and reads slow: 300 ms later the
  // browser has compiled it with the fast compiler, so measure once more and
  // update only the number
  if (md !== null) {
    setTimeout(() => {
      const { ms } = timedRender(source.value, currentOptions());
      timeEl.textContent = formatMs(ms);
    }, 300);
  }
}

init();
