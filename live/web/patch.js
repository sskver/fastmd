// patch.js - update only the top-level blocks that changed.
//
// fastmd writes the html as a row of top-level blocks. The patcher keeps the html
// string of the last update and the end offset of every top-level block in it. An
// update finds the common start and end of the old and the new string, widens the
// changed part to whole blocks, parses only that part and replaces only those nodes.
// Everything else keeps its DOM node. When the patcher is not sure, it does a full
// replace: a full replace always gives the right result.

// void elements: they never have a close tag
const VOID = new Set(["br", "hr", "img", "input"]);

const isWs = (c) => c === " " || c === "\t" || c === "\n" || c === "\r" || c === "\f";
const isNameChar = (c) => (c >= "a" && c <= "z") || (c >= "A" && c <= "Z") || (c >= "0" && c <= "9");

// parse the tag at s[i], s[i] must be "<". Returns
// { end, name, closing, comment, selfClose } or null when the tag is not well formed.
// A ">" inside a quoted attribute does not end the tag.
function parseTag(s, i) {
  const n = s.length;
  if (s.startsWith("<!--", i)) {
    const close = s.indexOf("-->", i + 4);
    if (close < 0) return null;
    return { end: close + 3, name: "", closing: false, comment: true, selfClose: false };
  }
  const closing = s[i + 1] === "/";
  let j = i + 1 + (closing ? 1 : 0);
  let nameEnd = j;
  while (nameEnd < n && isNameChar(s[nameEnd])) nameEnd++;
  if (nameEnd === j) return null;
  const name = s.slice(j, nameEnd).toLowerCase();
  // the attributes up to the ">": a quoted value may hold a ">" or a "<"
  let inQuote = null;
  while (nameEnd < n) {
    const c = s[nameEnd];
    if (inQuote) {
      if (c === inQuote) inQuote = null;
    } else if (c === '"' || c === "'") {
      inQuote = c;
    } else if (c === ">") {
      break;
    }
    nameEnd++;
  }
  if (nameEnd >= n) return null;
  return { end: nameEnd + 1, name, closing, comment: false, selfClose: s[nameEnd - 1] === "/" };
}

// The end offsets of the top-level blocks of html, the index just past each block.
// With from > 0 the scan starts there; with stopAt given it stops after the first
// block that ends at or past stopAt. The unchanged start and end are never scanned
// again. Returns null when anything is not what it should be: bare text at the top
// level, a stray close tag, a tag that never closes, a comment that never ends.
export function scanBlocks(html, from = 0, stopAt = Infinity) {
  const ends = [];
  const n = html.length;
  let i = from;
  for (;;) {
    while (i < n && isWs(html[i])) i++;
    if (i >= n) break;
    if (html[i] !== "<") return null;
    const tag = parseTag(html, i);
    if (tag === null) return null;
    if (tag.comment) {
      i = tag.end;
    } else if (tag.closing) {
      return null; // a close tag at the top level: not what fastmd writes
    } else if (tag.selfClose || VOID.has(tag.name)) {
      i = tag.end;
    } else {
      // find the matching </name>, counting the same name that is open inside
      let depth = 1;
      let k = tag.end;
      let blockEnd = -1;
      while (k < n) {
        if (html[k] === "<") {
          const t = parseTag(html, k);
          if (t === null) return null;
          if (!t.comment) {
            if (t.closing) {
              if (t.name === tag.name) {
                depth--;
                if (depth === 0) {
                  blockEnd = t.end;
                  break;
                }
              }
            } else if (t.name === tag.name && !t.selfClose && !VOID.has(t.name)) {
              depth++;
            }
          }
          k = t.end;
        } else {
          k++;
        }
      }
      if (blockEnd < 0) return null; // the block tag never closed: not sure
      i = blockEnd;
    }
    ends.push(i);
    if (i >= stopAt) break;
  }
  return ends;
}

// the start of block b: the first non whitespace char after the block before it
function blockStart(oldHtml, oldEnds, b) {
  let i = b === 0 ? 0 : oldEnds[b - 1];
  const n = oldHtml.length;
  while (i < n && isWs(oldHtml[i])) i++;
  return i;
}

// Finds the range of blocks to replace. oldEnds are the block ends of oldHtml, from
// an earlier scanBlocks. Returns null when the strings are the same or the patcher
// is not sure, and otherwise { os, oe, k1, k2, newStop }:
//   oldHtml[os..oe) and the children [k1..k2) of the root are replaced by the blocks
//   of newHtml[os..newStop); for a pure insertion os === oe. The ends of the blocks
//   after the changed part are the old ends shifted by the length difference, so
//   newStop is the offset in newHtml where the unchanged end begins.
export function blockRange(oldHtml, oldEnds, newHtml) {
  const oldLen = oldHtml.length;
  const newLen = newHtml.length;
  if (oldHtml === newHtml) return null;
  const minLen = Math.min(oldLen, newLen);
  // the common start
  let p = 0;
  while (p < minLen && oldHtml[p] === newHtml[p]) p++;
  // the common end, clamped so that start and end cannot overlap (aa to aaa)
  let s = 0;
  while (s < minLen - p && oldHtml[oldLen - 1 - s] === newHtml[newLen - 1 - s]) s++;
  const oldStop = oldLen - s;
  const newStop = newLen - s;
  const regionEmpty = p === oldStop;
  // the first block that ends after p, or -1 when p is past the last block
  let k1 = -1;
  for (let b = 0; b < oldEnds.length; b++) {
    if (oldEnds[b] > p) {
      k1 = b;
      break;
    }
  }
  let os;
  let oe;
  let k2;
  if (k1 === -1 || (regionEmpty && blockStart(oldHtml, oldEnds, k1) >= p)) {
    // a pure insertion: between two blocks, or after the last one
    os = p;
    oe = p;
    k2 = k1 === -1 ? oldEnds.length : k1;
    k1 = k2;
  } else if (regionEmpty) {
    // the changed part is empty but sits inside one block: that whole block goes
    os = blockStart(oldHtml, oldEnds, k1);
    oe = oldEnds[k1];
    k2 = k1 + 1;
  } else {
    // the changed part overlaps blocks: widen it to whole blocks. os stays at or
    // before p, so the same offset in newHtml is aligned: the start of a block can
    // be past p when the change is in the white space gap before it
    os = Math.min(blockStart(oldHtml, oldEnds, k1), p);
    let last = k1;
    while (last + 1 < oldEnds.length && blockStart(oldHtml, oldEnds, last + 1) < oldStop) last++;
    oe = oldEnds[last];
    k2 = last + 1;
  }
  return { os, oe, k1, k2, newStop };
}

// createPatcher(root, prepare) returns { update(html, trusted) }. After every update
// the children of root are the top-level blocks of html, in the same order, with
// prepare(element) called once for every new top-level element before it is inserted;
// prepare returns the element to insert (the table wrapper, for example).
export function createPatcher(root, prepare) {
  let lastHtml = null;
  let lastEnds = null;

  // the top-level nodes of html: elements through prepare, and comments as they are.
  // White space between blocks needs no nodes.
  function nodesOf(html) {
    const tpl = document.createElement("template");
    tpl.innerHTML = html;
    const nodes = [];
    for (const node of tpl.content.childNodes) {
      if (node.nodeType === 1) {
        const out = prepare(node);
        nodes.push(out === undefined || out === null ? node : out);
      } else if (node.nodeType === 8) {
        nodes.push(node);
      }
    }
    return nodes;
  }

  function fullReplace(html, trusted) {
    // a fragment: the node count of a big document is too large to spread into
    // replaceChildren
    const frag = document.createDocumentFragment();
    for (const node of nodesOf(html)) frag.append(node);
    root.replaceChildren(frag);
    lastHtml = html;
    // when trusted is false the text can hold any raw html, so the block ends
    // stay unknown and the first update after that does a full replace as well
    lastEnds = trusted ? scanBlocks(html) : null;
  }

  function update(html, trusted) {
    if (html === lastHtml) return; // the same html does nothing
    if (!trusted || lastEnds === null) {
      fullReplace(html, trusted);
      return;
    }
    const r = blockRange(lastHtml, lastEnds, html);
    // the children of the root are the blocks of the last html: if that is no
    // longer true the patcher is not sure, and a full replace always is
    if (r === null || r.k2 > root.childNodes.length) {
      fullReplace(html, trusted);
      return;
    }
    // scan the changed part of the new html only, and stop after the block that
    // reaches the unchanged end
    const scanned = scanBlocks(html, r.os, r.newStop);
    if (scanned === null) {
      fullReplace(html, trusted);
      return;
    }
    const ne = scanned.length > 0 ? scanned[scanned.length - 1] : r.os;
    const nodes = nodesOf(html.slice(r.os, ne));
    // the parser and the scanner must agree on how many blocks there are, or the
    // patcher is not sure and does a full replace
    if (nodes.length !== scanned.length) {
      fullReplace(html, trusted);
      return;
    }
    if (r.k1 === r.k2) {
      // a pure insertion
      const at = root.childNodes[r.k1] ?? null;
      for (const node of nodes) {
        if (at !== null) root.insertBefore(node, at);
        else root.append(node);
      }
    } else {
      for (let i = r.k2 - 1; i >= r.k1; i--) root.removeChild(root.childNodes[i]);
      const at = root.childNodes[r.k1] ?? null;
      for (const node of nodes) {
        if (at !== null) root.insertBefore(node, at);
        else root.append(node);
      }
    }
    // the new block ends: the prefix keeps its ends, the changed part comes from
    // the scan, the end shifts by the length difference
    const delta = html.length - lastHtml.length;
    const ends = [];
    for (const e of lastEnds) {
      if (e <= r.os) ends.push(e);
      else if (e > r.oe) ends.push(e + delta);
    }
    for (const e of scanned) ends.push(e);
    ends.sort((a, b) => a - b);
    const dedup = [];
    for (const e of ends) {
      if (dedup.length === 0 || dedup[dedup.length - 1] !== e) dedup.push(e);
    }
    lastHtml = html;
    lastEnds = dedup;
  }

  return { update };
}
