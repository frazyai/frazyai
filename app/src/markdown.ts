// SPDX-License-Identifier: AGPL-3.0-only
// The formatting models use in their replies, as a tree that Reply.svelte draws. It never becomes HTML text, so nothing
// a model writes can act as a part of the page; a picture or link in it loads nothing.

export type Inline =
  | { kind: "text" | "code"; text: string }
  | { kind: "bold" | "italic"; inside: Inline[] };

export type Block =
  | { kind: "text"; inside: Inline[] }
  | { kind: "heading"; level: number; inside: Inline[] }
  | { kind: "code"; text: string }
  | { kind: "list"; first: number | null; items: Block[][] }
  | { kind: "quote"; blocks: Block[] }
  | { kind: "rule" };

const FENCE = /^ {0,3}(`{3,}|~{3,})/;
const HEADING = /^ {0,3}(#{1,6})\s+(.*?)\s*#*$/;
const RULE = /^ {0,3}([-*_])(\s*\1){2,}\s*$/;
const ITEM = /^( {0,3})([-*+•]|\d{1,9}[.)])(\s+)(.*)$/;
const QUOTE = /^ {0,3}> ?/;
const TABLE = /^ {0,3}\|.*\|\s*$/;
const DEEPEST = 8;

const blank = (line: string) => !line.trim();
const indent = (line: string) => line.length - line.trimStart().length;
const starts = (line: string) => [FENCE, HEADING, RULE, ITEM, QUOTE, TABLE].some((r) => r.test(line));

export function parse(text: string): Block[] {
  return blocks(text.replace(/\r\n?/g, "\n").replace(/\t/g, "    ").split("\n"), 0);
}

/** The text of a reply so far, with its last bold words already bold: without this, their marks show until they end. */
export function soFar(text: string): string {
  const fences = text.match(/^ {0,3}```/gm)?.length ?? 0;
  const line = text.slice(text.lastIndexOf("\n") + 1);
  if (fences % 2 || line.split("**").length % 2) return text;
  const words = text.trimEnd().replace(/\*+$/, "");
  return words.length > text.lastIndexOf("**") ? `${words}**` : words;
}

function blocks(lines: string[], depth: number): Block[] {
  const found: Block[] = [];
  let i = 0;
  /** The lines from here on for as long as `ok`. */
  const take = (ok: (line: string) => boolean) => {
    const from = i;
    while (i < lines.length && ok(lines[i]!)) i++;
    return lines.slice(from, i);
  };
  while (i < lines.length) {
    const line = lines[i]!;
    const fence = FENCE.exec(line)?.[1];
    const heading = HEADING.exec(line);
    const item = ITEM.exec(line);
    if (blank(line)) {
      i++;
    } else if (fence) {
      i++;
      const margin = indent(line);
      const code = take((l) => !(l.trim().startsWith(fence) && !l.trim().slice(fence.length).replaceAll(fence[0]!, "")));
      i++; // the closing one; there is none yet while the reply is being written
      found.push({ kind: "code", text: code.map((l) => l.slice(Math.min(margin, indent(l)))).join("\n") });
    } else if (heading) {
      i++;
      found.push({ kind: "heading", level: heading[1]!.length, inside: inline(heading[2]!) });
    } else if (RULE.test(line)) {
      i++;
      found.push({ kind: "rule" });
    } else if (item && depth < DEEPEST) {
      found.push(list(/\d/.test(item[2]!)));
    } else if (QUOTE.test(line) && depth < DEEPEST) {
      const inside = take((l) => QUOTE.test(l)).map((l) => l.replace(QUOTE, ""));
      found.push({ kind: "quote", blocks: blocks(inside, depth + 1) });
    } else if (TABLE.test(line)) {
      // As it was written: its columns line up in even-width letters.
      found.push({ kind: "code", text: take((l) => TABLE.test(l)).join("\n") });
    } else {
      i++;
      const rest = take((l) => !blank(l) && !starts(l));
      found.push({ kind: "text", inside: inline([line, ...rest].map((l) => l.trim()).join("\n")) });
    }
  }
  return found;

  function list(numbered: boolean): Block {
    const items: Block[][] = [];
    let first: number | null = null;
    for (;;) {
      const item = i < lines.length && !RULE.test(lines[i]!) ? ITEM.exec(lines[i]!) : null;
      if (!item || /\d/.test(item[2]!) !== numbered) break;
      if (numbered) first ??= parseInt(item[2]!, 10);
      i++;
      const margin = item[1]!.length + 2;
      const inside = [item[4]!];
      // What belongs to it: lines further in, also after an empty one, and a sentence that goes on.
      while (i < lines.length) {
        const l = lines[i]!;
        if (blank(l)) {
          const next = lines.slice(i).find((n) => !blank(n));
          if (next === undefined || indent(next) < margin) break;
        } else if (indent(l) < margin && (starts(l) || blank(lines[i - 1]!))) {
          break;
        }
        inside.push(l);
        i++;
      }
      const deeper = inside.slice(1).filter((l) => !blank(l) && indent(l) >= margin);
      const cut = Math.min(...deeper.map(indent));
      items.push(blocks([inside[0]!, ...inside.slice(1).map((l) => l.slice(Math.min(cut, indent(l))))], depth + 1));
      // The next item may come after an empty line.
      let next = i;
      while (next < lines.length && blank(lines[next]!)) next++;
      if (next < lines.length && ITEM.test(lines[next]!)) i = next;
    }
    return { kind: "list", first, items };
  }
}

const PUNCTUATION = /[!-/:-@[-`{-~]/;
const LINK = /!?\[([^\]\n]*)\]\(([^()\s]+(?:\([^()\s]*\))?[^()\s]*)\)/y;
const space = (c: string | undefined) => c === undefined || /\s/.test(c);
const word = (c: string | undefined) => c !== undefined && /[\p{L}\p{N}]/u.test(c);

export function inline(s: string): Inline[] {
  const found: Inline[] = [];
  let plain = "";
  const add = (...parts: Inline[]) => {
    if (plain) found.push({ kind: "text", text: plain });
    plain = "";
    found.push(...parts);
  };
  let i = 0;
  while (i < s.length) {
    const c = s[i]!;
    if (c === "\\" && s[i + 1] && PUNCTUATION.test(s[i + 1]!)) {
      plain += s[i + 1];
      i += 2;
      continue;
    }
    if (c === "`") {
      const ticks = /^`+/.exec(s.slice(i))![0];
      const end = closing(s, ticks, i + ticks.length);
      if (end > 0) {
        add({ kind: "code", text: s.slice(i + ticks.length, end).trim() });
        i = end + ticks.length;
      } else {
        plain += ticks;
        i += ticks.length;
      }
      continue;
    }
    if (c === "*" || c === "_") {
      const mark = s[i + 1] === c ? c + c : c;
      const from = i + mark.length;
      const end = space(s[from]) || (c === "_" && word(s[i - 1])) ? -1 : closing(s, mark, from);
      if (end > 0) {
        add({ kind: mark.length === 2 ? "bold" : "italic", inside: inline(s.slice(from, end)) });
        i = end + mark.length;
      } else {
        plain += mark;
        i = from;
      }
      continue;
    }
    if (c === "[" || (c === "!" && s[i + 1] === "[")) {
      LINK.lastIndex = i;
      const link = LINK.exec(s);
      if (link) {
        const [all, label, address] = link as unknown as [string, string, string];
        // Shown in full: where it leads is the user's to see, and to copy.
        add(...(label && label !== address ? [...inline(label), { kind: "text" as const, text: ` (${address})` }] : [{ kind: "text" as const, text: address }]));
        i += all.length;
        continue;
      }
    }
    plain += c;
    i++;
  }
  add();
  return found;
}

/** Where `mark` ends what began before `from`, or -1. */
function closing(s: string, mark: string, from: number): number {
  const c = mark[0]!;
  for (let at = s.indexOf(c, from); at >= 0; at = s.indexOf(c, at)) {
    let end = at;
    while (s[end] === c) end++;
    const run = end - at;
    if (c === "`") {
      if (run === mark.length) return at;
    } else if (s[at - 1] !== "\\" && !space(s[at - 1]) && at > from && !(c === "_" && word(s[end]))) {
      // `***both***`: the inner mark comes first.
      if (run === mark.length || run === 3) return end - mark.length;
    }
    at = end;
  }
  return -1;
}
