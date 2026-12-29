// tests for the patcher's pure parts: the scanner and the range finder.
// run with: node --test
import { test } from "node:test";
import assert from "node:assert/strict";
import { scanBlocks, blockRange } from "../web/patch.js";

test("only the changed blocks are in the range, the rest keeps its nodes", () => {
  const a = "<p>one</p>\n";
  const b = "<p>two</p>\n";
  const c = "<p>three</p>\n";
  const oldHtml = a + b + c;
  const bNew = "<p>TWO</p>\n";
  const newHtml = a + bNew + c;
  const ends = scanBlocks(oldHtml);
  assert.equal(ends.length, 3);
  // a block ends just past its ">", the new line after it is not part of it
  assert.deepEqual(ends, [a.length - 1, a.length + b.length - 1, oldHtml.length - 1]);
  const r = blockRange(oldHtml, ends, newHtml);
  assert.equal(r.os, a.length);
  assert.equal(r.oe, a.length + b.length - 1);
  assert.equal(r.k1, 1);
  assert.equal(r.k2, 2);
  // the prefix string is untouched: the node before the change stays
  assert.equal(oldHtml.slice(0, r.os), newHtml.slice(0, r.os));
  // the changed part is one block in the new html too
  assert.deepEqual(scanBlocks(newHtml, r.os, r.newStop), [r.os + bNew.length - 1]);
  // the block after the change keeps its node: its end shifts by the length difference
  const delta = newHtml.length - oldHtml.length;
  assert.equal(ends[2] + delta, scanBlocks(newHtml)[2]);

  // a pure insertion between two blocks: nothing of the old goes away
  const oldGap = "<p>a</p>\n\n<p>c</p>";
  const newGap = "<p>a</p>\n<p>b</p>\n<p>c</p>";
  const rGap = blockRange(oldGap, scanBlocks(oldGap), newGap);
  assert.equal(rGap.os, rGap.oe);
  assert.equal(rGap.k1, 1);
  assert.equal(rGap.k2, 1);
  assert.deepEqual(scanBlocks(newGap, rGap.os, rGap.newStop), [rGap.os + "<p>b</p>".length]);

  // a deletion: the block that goes is in the range, the first block stays
  const oldDel = "<p>a</p>\n<p>b</p>\n<p>c</p>\n";
  const newDel = "<p>a</p>\n<p>c</p>\n";
  const rDel = blockRange(oldDel, scanBlocks(oldDel), newDel);
  assert.equal(rDel.k1, 1);
  assert.ok(rDel.k2 > rDel.k1);
  assert.equal(oldDel.slice(0, rDel.os), newDel.slice(0, rDel.os));
  assert.deepEqual(scanBlocks(newDel, rDel.os, rDel.newStop), [rDel.os + "<p>c</p>".length]);
});

test("the scanner knows void elements, /> and a > inside a quoted attribute", () => {
  const html =
    '<p title="a>b">x</p>\n' +
    "<hr />\n" +
    "<br>\n" +
    '<img src="q.png">\n' +
    '<ol start="2"><li>a</li></ol>\n' +
    "<ul><li><ul><li>in</li></ul></li></ul>\n";
  const ends = scanBlocks(html);
  assert.equal(ends.length, 6);
  for (const e of ends) assert.equal(html[e - 1], ">");
  // the first block ends past the quoted ">" in its attribute, not at it
  assert.equal(ends[0], '<p title="a>b">x</p>'.length);
  // a nested same-name tag is counted: the ul block ends at its own </ul>
  assert.equal(ends[5], html.length - 1);
});

test("start and end do not overlap, and whole blocks take care of pairs and tags", () => {
  // aa to aaa: start and end meet, the range still covers the whole block
  const oldHtml = "<p>aa</p>";
  const newHtml = "<p>aaa</p>";
  const r = blockRange(oldHtml, scanBlocks(oldHtml), newHtml);
  assert.equal(r.os, 0);
  assert.equal(r.oe, oldHtml.length);
  assert.equal(r.k1, 0);
  assert.equal(r.k2, 1);

  // a surrogate pair split by the common start: the whole block still goes
  const oldSur = "<p>x\u{1F600}z</p>";
  const newSur = "<p>x\u{1F699}z</p>";
  const rSur = blockRange(oldSur, scanBlocks(oldSur), newSur);
  assert.equal(rSur.os, 0);
  assert.equal(rSur.oe, oldSur.length);
  assert.equal(rSur.k1, 0);
  assert.equal(rSur.k2, 1);

  // a change inside a block with tags around it: the whole block goes, a tag is
  // never cut in two
  const oldPre = '<pre><code class="a">x</code></pre>';
  const newPre = '<pre><code class="a">xy</code></pre>';
  const rPre = blockRange(oldPre, scanBlocks(oldPre), newPre);
  assert.equal(rPre.os, 0);
  assert.equal(rPre.oe, oldPre.length);
});

test("html that is not from a trusted fastmd makes the scanner give up", () => {
  // raw html with a "<" in a script: a browser parses it, the scanner is not sure,
  // so an update with trusted false does a full replace instead
  assert.equal(scanBlocks("<script>if (a < b) {}</script>\n<p>ok</p>\n"), null);
  // bare text at the top level: never from fastmd, but the contract says null
  assert.equal(scanBlocks("<p>a</p> stray <p>b</p>"), null);
});

test("a scanner that is not sure makes the update a full replace", () => {
  // a block tag that never closes: the parser and the scanner can not agree on
  // how many blocks there are (the count check itself needs a browser)
  assert.equal(scanBlocks("<p>a</p>\n<p>oops"), null);
  // a stray close tag at the top level
  assert.equal(scanBlocks("<p>a</p>\n</div>\n<p>b</p>"), null);
  // a comment that never ends
  assert.equal(scanBlocks("<!-- raw HTML omitted\n<p>a</p>"), null);
  // when the scanner is sure, the ends are right
  const html = "<p>a</p>\n<hr />\n<p>b</p>";
  const ends = scanBlocks(html);
  assert.equal(ends.length, 3);
  assert.equal(ends[0], "<p>a</p>".length);
  assert.equal(ends[2], html.length);
});
