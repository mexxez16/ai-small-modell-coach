/**
 * Lightweight markdown renderer for assistant chat replies — no dependency.
 * Supports: headings (#, ##), unordered/ordered lists, **bold**, `code`,
 * code fences (```), paragraphs. Text is escaped; output is React nodes.
 *
 * The assistant often answers inside the app's JSON protocol; strip that
 * wrapper before rendering so only the actual reply text shows.
 */

function esc(text: string): string {
  return text.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");
}

/** `{"text": …, "actions": […]}` (oder ```json-Block) → Nur der Text. */
export function stripProtocol(reply: string): string {
  const t = reply.trim();
  const candidates = [t, /^```(?:json)?\s*([\s\S]*?)\s*```$/.exec(t)?.[1] ?? ""].filter(Boolean);
  for (const candidate of candidates) {
    if (candidate.startsWith("{")) {
      try {
        const parsed = JSON.parse(candidate) as { text?: unknown };
        if (typeof parsed.text === "string" && parsed.text.trim()) {
          return parsed.text;
        }
      } catch {
        /* kein JSON-Protokoll */
      }
    }
  }
  return reply;
}

type Block =
  | { kind: "heading"; level: 1 | 2 | 3; text: string }
  | { kind: "list"; ordered: boolean; items: string[] }
  | { kind: "code"; text: string }
  | { kind: "para"; text: string };

/** Zeilenblöcke grob nach Markdown-Struktur segmentieren. */
function parseBlocks(source: string): Block[] {
  const lines = source.split("\n");
  const blocks: Block[] = [];
  let para: string[] = [];
  let list: { ordered: boolean; items: string[] } | null = null;

  const flush = () => {
    if (para.length) blocks.push({ kind: "para", text: para.join("\n") });
    para = [];
  };
  const flushList = () => {
    if (list) blocks.push({ kind: "list", ordered: list.ordered, items: list.items });
    list = null;
  };

  for (let i = 0; i < lines.length; i++) {
    const line = lines[i];
    const fence = /^```/.exec(line.trim());
    if (fence) {
      flush();
      flushList();
      const body: string[] = [];
      i++;
      while (i < lines.length && !lines[i].startsWith("```")) {
        body.push(lines[i]);
        i++;
      }
      blocks.push({ kind: "code", text: body.join("\n") });
      continue;
    }
    const heading = /^(#{1,3})\s+(.*)$/.exec(line);
    if (heading) {
      flush();
      flushList();
      blocks.push({ kind: "heading", level: heading[1].length as 1 | 2 | 3, text: heading[2] });
      continue;
    }
    const bullet = /^\s*[-*•]\s+(.*)$/.exec(line);
    const ordered = /^\s*(\d+)[.)]\s+(.*)$/.exec(line);
    if (bullet || ordered) {
      flush();
      const isOrdered = Boolean(ordered);
      const item = ordered ? ordered[2] : (bullet as RegExpExecArray)[1];
      if (!list || list.ordered !== isOrdered) {
        flushList();
        list = { ordered: isOrdered, items: [] };
      }
      list.items.push(item);
      continue;
    }
    if (!line.trim()) {
      flush();
      flushList();
      continue;
    }
    para.push(line);
  }
  flush();
  flushList();
  return blocks;
}

/** Inline-Markdown: **fett**, `code`.」（Escaping vorher.) */
function inlineHtml(text: string): string {
  return esc(text)
    .replace(/\*\*([^*]+)\*\*/g, "<b>$1</b>")
    .replace(/`([^`]+)`/g, '<code class="chat-inline-code">$1</code>');
}

export default function ChatMarkdown({ text }: { text: string }) {
  const blocks = parseBlocks(stripProtocol(text));
  return (
    <>
      {blocks.map((block, index) => {
        switch (block.kind) {
          case "heading": {
            const tag = (["h3", "h4", "h5"] as const)[block.level - 1];
            const Tag = tag;
            return <Tag key={index} dangerouslySetInnerHTML={{ __html: inlineHtml(block.text) }} />;
          }
          case "list":
            return block.ordered ? (
              <ol key={index}>
                {block.items.map((item, i) => (
                  <li key={i} dangerouslySetInnerHTML={{ __html: inlineHtml(item) }} />
                ))}
              </ol>
            ) : (
              <ul key={index}>
                {block.items.map((item, i) => (
                  <li key={i} dangerouslySetInnerHTML={{ __html: inlineHtml(item) }} />
                ))}
              </ul>
            );
          case "code":
            return (
              <pre key={index} className="chat-code-block" style={{ whiteSpace: "pre-wrap" }}>
                {block.text}
              </pre>
            );
          default:
            return <span key={index} dangerouslySetInnerHTML={{ __html: inlineHtml(block.text) }} />;
        }
      })}
    </>
  );
}
