import { useRef } from "react";

/**
 * Minimal code editor: a transparent textarea over a syntax-highlighted
 * <pre> (no external dependency). Text stays editable; colors come from
 * the highlight layer. Theme palettes live in `app.css` (classes below).
 */

function esc(text: string): string {
  return text
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;");
}

/** Highlight JSON-ish source; tokens get theme classes (see app.css). */
export function highlight(source: string): string {
  let out = "";
  let i = 0;
  while (i < source.length) {
    const ch = source[i];
    if (ch === '"') {
      let j = i + 1;
      while (j < source.length) {
        if (source[j] === "\\") j += 2;
        else if (source[j] === '"') break;
        else j++;
      }
      const literal = source.slice(i, Math.min(j + 1, source.length));
      let rest = j + 1;
      while (rest < source.length && (source[rest] === " " || source[rest] === "\t")) rest++;
      const cls = source[rest] === ":" ? "tok-key" : "tok-string";
      out += `<span class="${cls}">${esc(literal)}</span>`;
      i = j + 1;
      continue;
    }
    const numMatch = /^-?[0-9]+(\.[0-9]+)?([eE][+-]?[0-9]+)?/.exec(source.slice(i));
    if (numMatch) {
      out += `<span class="tok-number">${numMatch[0]}</span>`;
      i += numMatch[0].length;
      continue;
    }
    const wordMatch = /^(true|false|null)\b/.exec(source.slice(i));
    if (wordMatch) {
      out += `<span class="tok-bool">${esc(wordMatch[0])}</span>`;
      i += wordMatch[0].length;
      continue;
    }
    out += esc(ch);
    i++;
  }
  return out;
}

export default function CodeEditor({
  value,
  onChange,
  rows,
  minHeight,
  readOnly,
  style,
}: {
  value: string;
  onChange: (v: string) => void;
  /** Visible text lines (drives the wrapper height). */
  rows?: number;
  minHeight?: number;
  /** Read-only view (like the textarea's disabled/readonly states). */
  readOnly?: boolean;
  style?: React.CSSProperties;
}) {
  const preRef = useRef<HTMLPreElement>(null);

  return (
    <div
      style={{
        position: "relative",
        borderRadius: "var(--radius-sm, 6px)",
        border: "1px solid var(--color-border, #333)",
        background: "var(--color-editor-bg, #ffffff)",
        overflow: "hidden",
        /* Vertical resize handle on the wrapper: textarea and highlight
           layer fill it (height 100%), so dragging grows the whole editor. */
        resize: "vertical",
        minHeight: minHeight ?? (rows ?? 4) * 19 + 16,
        ...style,
      }}
      className="code-editor"
    >
      <pre
        ref={preRef}
        aria-hidden
        style={{
          position: "absolute",
          inset: 0,
          margin: 0,
          padding: 8,
          overflow: "hidden",
          whiteSpace: "pre-wrap",
          wordBreak: "break-word",
          fontFamily: "var(--font-mono, monospace)",
          fontSize: 12.5,
          lineHeight: 1.45,
          pointerEvents: "none",
          color: "var(--color-text, inherit)",
        }}
        dangerouslySetInnerHTML={{ __html: highlight(value + "\n") }}
      />
      <textarea
        value={value}
        onChange={(e) => onChange(e.target.value)}
        onScroll={(e) => {
          if (preRef.current) preRef.current.scrollTop = e.currentTarget.scrollTop;
        }}
        rows={rows}
        readOnly={readOnly}
        spellCheck={false}
        style={{
          position: "relative",
          background: "transparent",
          color: "transparent",
          caretColor: "var(--color-text, #333)",
          width: "100%",
          height: "100%",
          resize: "none",
          border: "none",
          outline: "none",
          padding: 8,
          fontFamily: "var(--font-mono, monospace)",
          fontSize: 12.5,
          lineHeight: 1.45,
          whiteSpace: "pre-wrap",
          wordBreak: "break-word",
        }}
      />
    </div>
  );
}
