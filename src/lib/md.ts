/** The little markdown the conversation view needs.
 *
 *  A session's answers are written in markdown, and a panel that prints them
 *  verbatim shows its reader `##` at the start of a heading and `>` down the
 *  side of a quote — the marks, instead of the shape they stand for. This
 *  turns the text into blocks and spans the view can draw.
 *
 *  It is deliberately small: headings, quotes, lists, rules, fenced code, and
 *  the four inline marks. Tables, footnotes, reference links and the rest of
 *  the grammar are a renderer's job, and a renderer is a thing to pull in
 *  rather than to write. Nothing here produces HTML — the view walks the
 *  spans — so there is no markup from a session to sanitise. */

export type Span = {
  text: string;
  code?: boolean;
  strong?: boolean;
  em?: boolean;
  del?: boolean;
  /** Where a link pointed. The label is the text; the target is kept so the
   *  reader can still see it on hover, since nothing here opens links. */
  href?: string;
};

export type Item = { marker: string; spans: Span[] };

export type Block =
  | { kind: "code"; lang: string; text: string }
  | { kind: "heading"; level: number; spans: Span[] }
  | { kind: "quote"; spans: Span[] }
  | { kind: "list"; ordered: boolean; items: Item[] }
  | { kind: "rule" }
  | { kind: "para"; spans: Span[] };

/** One pass over a line of prose.
 *
 *  Code first and on its own: a backtick run closes at the matching run and
 *  whatever is inside it is text, which is what keeps a `**` in a snippet
 *  from turning the rest of the line bold. The emphasis marks require a
 *  non-space on both of their inside edges, which is what separates a pair of
 *  marks from the asterisks in prose about asterisks. */
const INLINE =
  /(`+)([^`]|[\s\S]*?[^`])\1(?!`)|(\*\*|__)(?=\S)([\s\S]*?\S)\3|(\*|_)(?=\S)([\s\S]*?\S)\5|(~~)(?=\S)([\s\S]*?\S)\7|\[([^\]\n]+)\]\(([^()\s]+)\)/g;

function plain(text: string): Span {
  return { text };
}

/** Spans for one run of prose. Nesting is one level deep: the inside of a
 *  pair is scanned again, so `**bold `code`**` keeps both, and that is as far
 *  as it goes. */
function spansOf(text: string, mark: Omit<Span, "text"> = {}): Span[] {
  const out: Span[] = [];
  let at = 0;
  for (const m of text.matchAll(INLINE)) {
    const start = m.index ?? 0;
    if (start > at) out.push({ ...mark, text: text.slice(at, start) });
    if (m[1]) {
      // Code spans are literal: one space of padding on both sides is the
      // escape for a snippet that itself starts or ends with a backtick.
      const body = m[2];
      const bare = /^ .*[^ ] $/s.test(body) ? body.slice(1, -1) : body;
      out.push({ ...mark, code: true, text: bare });
    } else if (m[3]) {
      out.push(...spansOf(m[4], { ...mark, strong: true }));
    } else if (m[5]) {
      out.push(...spansOf(m[6], { ...mark, em: true }));
    } else if (m[7]) {
      out.push(...spansOf(m[8], { ...mark, del: true }));
    } else {
      out.push(...spansOf(m[9], { ...mark, href: m[10] }));
    }
    at = start + m[0].length;
  }
  if (at < text.length) out.push({ ...mark, text: text.slice(at) });
  return out.length ? out : [{ ...mark, text }];
}

const HEADING = /^ {0,3}(#{1,6})\s+(.*?)\s*#*\s*$/;
const QUOTE = /^ {0,3}>\s?(.*)$/;
const BULLET = /^(\s*)([-*+])\s+(.*)$/;
const NUMBER = /^(\s*)(\d{1,9})[.)]\s+(.*)$/;
const RULE = /^ {0,3}([-*_])(?:\s*\1){2,}\s*$/;
const SETEXT = /^ {0,3}(=+|-{2,})\s*$/;

/** Prose — everything outside a fence — as blocks.
 *
 *  Line-based, because every mark this understands is one a line starts with.
 *  A run of plain lines is one paragraph: a session writes a wrapped sentence
 *  as several lines, and breaking each into its own paragraph would put a
 *  blank line inside the sentence. */
function prose(text: string): Block[] {
  const out: Block[] = [];
  const lines = text.split("\n");
  let para: string[] = [];
  let quote: string[] = [];
  let list: { ordered: boolean; items: Item[] } | null = null;

  const flushPara = () => {
    if (!para.length) return;
    out.push({ kind: "para", spans: spansOf(para.join("\n")) });
    para = [];
  };
  const flushQuote = () => {
    if (!quote.length) return;
    out.push({ kind: "quote", spans: spansOf(quote.join("\n")) });
    quote = [];
  };
  const flushList = () => {
    if (!list) return;
    out.push({ kind: "list", ordered: list.ordered, items: list.items });
    list = null;
  };
  const flush = () => {
    flushPara();
    flushQuote();
    flushList();
  };

  for (const line of lines) {
    if (!line.trim()) {
      flush();
      continue;
    }

    const quoted = QUOTE.exec(line);
    if (quoted) {
      flushPara();
      flushList();
      quote.push(quoted[1]);
      continue;
    }
    flushQuote();

    // A rule is checked before a bullet, because `---` and `***` match both
    // and the one with no text after it is the rule.
    if (RULE.test(line)) {
      flush();
      out.push({ kind: "rule" });
      continue;
    }

    const heading = HEADING.exec(line);
    if (heading) {
      flush();
      out.push({
        kind: "heading",
        level: heading[1].length,
        spans: spansOf(heading[2]),
      });
      continue;
    }

    // `Title` over `=====`: the underline turns the paragraph it closes into
    // a heading, which is the other way markdown writes one.
    const under = SETEXT.exec(line);
    if (under && para.length && !list) {
      out.push({
        kind: "heading",
        level: under[1][0] === "=" ? 1 : 2,
        spans: spansOf(para.join("\n")),
      });
      para = [];
      continue;
    }

    const bullet = BULLET.exec(line);
    const numbered = bullet ? null : NUMBER.exec(line);
    if (bullet || numbered) {
      const hit = (bullet ?? numbered) as RegExpExecArray;
      const ordered = !bullet;
      flushPara();
      if (list && list.ordered !== ordered) flushList();
      list ??= { ordered, items: [] };
      list.items.push({
        marker: ordered ? `${hit[2]}.` : "•",
        spans: spansOf(hit[3]),
      });
      continue;
    }

    // A line under a list item that is not itself an item belongs to it: that
    // is how a wrapped item arrives.
    if (list && /^\s+\S/.test(line)) {
      const last = list.items[list.items.length - 1];
      last.spans = [...last.spans, plain("\n"), ...spansOf(line.trim())];
      continue;
    }
    flushList();

    para.push(line);
  }
  flush();
  return out;
}

/** The whole answer. Fences are taken out first so nothing inside one is read
 *  as a mark, and an unclosed fence — a block still being streamed — runs to
 *  the end rather than losing its text. */
export function blocksOf(text: string): Block[] {
  const out: Block[] = [];
  // No `m` flag: the `$` that ends an unclosed fence has to mean the end of
  // the text, not the end of a line — with it, the opening fence's own line
  // would close the block and leave the real closing fence to open another.
  const fence =
    /(?:^|\n)[ \t]{0,3}(`{3,}|~{3,})([^\n]*)\n?([\s\S]*?)(?:\n[ \t]{0,3}\1`*[ \t]*(?=\n|$)|$)/g;
  let at = 0;
  for (const m of text.matchAll(fence)) {
    const start = m.index ?? 0;
    if (start > at) out.push(...prose(text.slice(at, start)));
    out.push({
      kind: "code",
      lang: m[2].trim().split(/\s+/)[0] ?? "",
      text: (m[3] ?? "").replace(/\n$/, ""),
    });
    at = start + m[0].length;
  }
  if (at < text.length) out.push(...prose(text.slice(at)));
  return out;
}
