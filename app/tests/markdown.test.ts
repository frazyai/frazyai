// SPDX-License-Identifier: AGPL-3.0-only
import assert from "node:assert/strict";
import { test } from "node:test";
import { inline, parse, soFar, type Block, type Inline } from "../src/markdown.ts";

/** Short forms, to compare with: <b>, <i>, <c>. */
const show = (parts: Inline[]): string =>
  parts
    .map((p) => ("inside" in p ? `<${p.kind[0]}>${show(p.inside)}</>` : p.kind === "code" ? `<c>${p.text}</>` : p.text))
    .join("");
const text = (s: string) => show(inline(s));
const outline = (blocks: Block[]): unknown[] =>
  blocks.map((b) => {
    switch (b.kind) {
      case "text":
        return show(b.inside);
      case "heading":
        return { [`h${b.level}`]: show(b.inside) };
      case "code":
        return { code: b.text };
      case "list":
        return { [b.first === null ? "list" : `from ${b.first}`]: b.items.map(outline) };
      case "quote":
        return { quote: outline(b.blocks) };
      case "rule":
        return "---";
    }
  });
const page = (s: string) => outline(parse(s));

test("bold, italic and code", () => {
  assert.equal(text("a **b** *c* __d__ _e_ `f*g*`"), "a <b>b</> <i>c</> <b>d</> <i>e</> <c>f*g*</>");
  assert.equal(text("***both*** and **b *i* b**"), "<b><i>both</></> and <b>b <i>i</> b</>");
  assert.equal(text("*a **b** c*"), "<i>a <b>b</> c</>");
  assert.equal(text("``a ` b``"), "<c>a ` b</>");
});

test("what only looks like formatting stays as it is", () => {
  for (const s of ["2 * 3 * 4", "snake_case_name", "5*", "**not closed", "`open", "a ** b ** c", "* ", "[1]", "f(x)[0]"])
    assert.equal(text(s), s);
  assert.equal(text("\\*plain\\* C:\\dir"), "*plain* C:\\dir");
  assert.equal(text("<script>alert(1)</script> &amp;"), "<script>alert(1)</script> &amp;");
});

test("bold words are bold while they are being written", () => {
  const now = (s: string) => page(soFar(s));
  const item = (s: string) => [{ list: [[s]] }];
  assert.deepEqual(now("- **"), [{ list: [[]] }]);
  assert.deepEqual(now("- **Tom"), item("<b>Tom</>"));
  assert.deepEqual(now("- **Tomato red "), item("<b>Tomato red</>"));
  assert.deepEqual(now("- **Tomato*"), item("<b>Tomato</>"));
  assert.deepEqual(now("- **Tomato** is"), item("<b>Tomato</> is"));
  assert.equal(soFar("```\na ** b"), "```\na ** b");
});

test("links and pictures are text that shows where they lead", () => {
  assert.equal(text("[Herbs](https://example.org/a_b_(c))"), "Herbs (https://example.org/a_b_(c))");
  assert.equal(text("![x](https://example.org/x.png)"), "x (https://example.org/x.png)");
  assert.equal(text("[https://example.org](https://example.org)"), "https://example.org");
});

test("paragraphs keep their line breaks", () => {
  assert.deepEqual(page("Dear Sam,\nhello\n\n\nBye"), ["Dear Sam,\nhello", "Bye"]);
});

test("headings, rules and quotes", () => {
  assert.deepEqual(page("## Soup ##\ntext\n***\n> a\n> - b"), [{ h2: "Soup" }, "text", "---", { quote: ["a", { list: [["b"]] }] }]);
  assert.deepEqual(page("#hash"), ["#hash"]);
});

test("lists, in lists", () => {
  assert.deepEqual(page("Buy:\n- milk\n- **eggs**\n  - six\n  - white\n- tea\n\nDone"), [
    "Buy:",
    { list: [["milk"], ["<b>eggs</>", { list: [["six"], ["white"]] }], ["tea"]] },
    "Done",
  ]);
  assert.deepEqual(page("3. a\n\n4. b\n   more\n\n   and more\n5. c"), [{ "from 3": [["a"], ["b\nmore", "and more"], ["c"]] }]);
  assert.deepEqual(page("1. one\n   - x\n2. two"), [{ "from 1": [["one", { list: [["x"]] }], ["two"]] }]);
  assert.deepEqual(page("1. a\n- b"), [{ "from 1": [["a"]] }, { list: [["b"]] }]);
});

test("code keeps its spaces, also while it is being written", () => {
  assert.deepEqual(page("Run:\n```sh\n  a *b*\n\n- c\n```\nok"), ["Run:", { code: "  a *b*\n\n- c" }, "ok"]);
  assert.deepEqual(page("```\nhalf"), [{ code: "half" }]);
  assert.deepEqual(page("- a\n  ```\n  x\n    y\n  ```"), [{ list: [["a", { code: "x\n  y" }]] }]);
  assert.deepEqual(page("| a | b |\n|---|---|\n| 1 | 2 |\nend"), [{ code: "| a | b |\n|---|---|\n| 1 | 2 |" }, "end"]);
});

test("anything a model could send is read quickly and to its end", () => {
  const pieces = ["*", "**", "_", "`", "```", "\n", "\n\n", "- ", "1. ", "> ", "  ", "a", "b c", "[", "](", ")", "|", "#", "\\", "—", "🍅"];
  let seed = 7;
  const next = (n: number) => (seed = (seed * 48271) % 2147483647) % n;
  const t = performance.now();
  for (let round = 0; round < 3000; round++) {
    let s = "";
    for (let n = next(40); n > 0; n--) s += pieces[next(pieces.length)];
    parse(s);
  }
  parse("*a ".repeat(3000));
  parse("> ".repeat(3000));
  parse("- ".repeat(3000));
  assert.ok(performance.now() - t < 5000);
});
