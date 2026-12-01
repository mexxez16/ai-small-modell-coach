import { useEffect, useRef, useState } from "react";
import { api } from "../api/client";
import { THINKING_LEVELS, LABEL_CHAT_PROFILE_ID, LABEL_CHAT_THINKING_KEY } from "./chatShared";

export type LabelChatSeed = {
  /** bump to force a re-seed of the conversation */
  n: number;
  /** reconstructed first user turn: the label-analysis prompt + context */
  userText: string;
  /** first assistant turn: the raw model answer of the suggestions call */
  assistantText: string;
};

type ChatEntry = { role: "user" | "assistant"; text: string };

/**
 * Chat for the label-strategy panel: continues the conversation that
 * "Get label suggestions" started (seeded from the call's prompt and raw
 * answer). Provider and the card's "Model provider" select are the same
 * source of truth. Assistant replies stay editable and can be pushed back
 * into the artifacts (raw proposal + parsed suggestions) or the user prompt.
 */
export default function PromptChatBox({
  providers,
  providerId,
  onProviderChange,
  seed,
  onUseAsPrompt,
  onRefineRaw,
}: {
  /** same options as the card's Model provider select */
  providers: Array<{ id: string; name: string; kind: string }>;
  /** controlled — mirrors the card's Model provider select */
  providerId: string;
  onProviderChange: (id: string) => void;
  /** latest "Get label suggestions" call as chat seed (null = not run yet) */
  seed: LabelChatSeed | null;
  onUseAsPrompt: (text: string) => void;
  /** push an edited reply back into the panel's artifacts */
  onRefineRaw: (text: string) => void;
}) {
  const [thinking, setThinking] = useState(
    () => localStorage.getItem(LABEL_CHAT_THINKING_KEY) ?? "",
  );
  const [entries, setEntries] = useState<ChatEntry[]>([]);
  const [drafts, setDrafts] = useState<Record<number, string>>({});
  const [lines, setLines] = useState<string[]>([]);
  const [busy, setBusy] = useState(false);
  const [input, setInput] = useState("");
  const abortRef = useRef<AbortController | null>(null);
  const listRef = useRef<HTMLDivElement>(null);

  // The suggestions call (= chat turn 1/2) opened the conversation.
  useEffect(() => {
    if (!seed) return;
    setEntries([
      { role: "user", text: seed.userText },
      { role: "assistant", text: seed.assistantText },
    ]);
    setDrafts({});
    setLines((l) => [...l, `Konversation aus „Get label suggestions" übernommen (#${seed.n}).`]);
  }, [seed?.n]); // eslint-disable-line react-hooks/exhaustive-deps

  useEffect(() => {
    listRef.current?.scrollTo({ top: listRef.current.scrollHeight });
  }, [entries, lines]);

  const stop = () => abortRef.current?.abort();

  const send = async () => {
    const text = input.trim();
    if (!text || busy) return;
    if (!providerId) {
      setLines((l) => [...l, 'Kein Provider gewählt — zuerst "Model provider" oben setzen.']);
      return;
    }
    const abort = new AbortController();
    abortRef.current = abort;
    const history: ChatEntry[] = [...entries, { role: "user", text }];
    setEntries(history);
    setInput("");
    setBusy(true);
    setLines((l) => [...l, "— streamt —"]);
    let reply = "";
    try {
      await api.assistantTurn(
        LABEL_CHAT_PROFILE_ID,
        history.map((m) => ({ role: m.role, content: m.text })),
        (event) => {
          if (event.type === "thinking") {
            if (event.text.trim()) setLines((l) => [...l, event.text.trim()]);
          } else if (event.type === "final") {
            reply = event.reply;
          } else if (event.type === "error") {
            setLines((l) => [...l, `Fehler: ${event.message}`]);
          }
        },
        providerId,
        thinking,
        abort.signal,
      );
      if (abort.signal.aborted) {
        setLines((l) => (l.at(-1) === "— abgebrochen —" ? l : [...l, "— abgebrochen —"]));
      } else if (reply.trim()) {
        setEntries((prev) => [...prev, { role: "assistant", text: reply.trim() }]);
        setLines((l) => l.filter((x) => x !== "— streamt —"));
      } else {
        setLines((l) => [...l, "(leere Antwort)"]);
      }
    } catch (err) {
      if ((err as Error).name === "AbortError" || abort.signal.aborted) {
        setLines((l) => (l.at(-1) === "— abgebrochen —" ? l : [...l, "— abgebrochen —"]));
      } else {
        setLines((l) => [...l, err instanceof Error ? err.message : String(err)]);
      }
    } finally {
      setBusy(false);
      abortRef.current = null;
    }
  };

  return (
    <div className="label-chat" style={{ marginTop: 10 }}>
      <div className="field-row" style={{ flexWrap: "wrap", gap: 8 }}>
        <select
          className="select"
          aria-label="Model provider (shared with the card)"
          value={providerId}
          onChange={(e) => onProviderChange(e.target.value)}
          style={{ width: 220 }}
        >
          <option value="">— no LLM (import only) —</option>
          {providers.map((p) => (
            <option key={p.id} value={p.id}>
              {p.name} ({p.kind})
            </option>
          ))}
        </select>
        <select
          className="select"
          aria-label="Thinking depth"
          value={thinking}
          onChange={(e) => {
            setThinking(e.target.value);
            localStorage.setItem(LABEL_CHAT_THINKING_KEY, e.target.value);
          }}
          title="How deeply the model thinks"
        >
          {THINKING_LEVELS.map((t) => (
            <option key={t.value} value={t.value}>{t.label}</option>
          ))}
        </select>
      </div>
      <p className="stat-label" style={{ marginTop: 4 }}>
        Provider folgt dem „Model provider"-Select oben (Änderungen wirken in
        beide Richtungen).
      </p>

      <div
        ref={listRef}
        className="label-chat-log"
      >
        {entries.length === 0 && lines.length === 0 && (
          <p className="stat-label" style={{ marginTop: 0 }}>
            Noch kein Gespräch. Starte „Get label suggestions" — der Call erscheint
            hier als Konversation und kann anschließend fortgesetzt werden.
          </p>
        )}
        {entries.map((m, i) =>
          m.role === "user" ? (
            <p key={i} style={{ margin: "6px 0", fontWeight: 600, whiteSpace: "pre-wrap" }}>
              {m.text}
            </p>
          ) : (
            <div key={i} style={{ margin: "8px 0" }}>
              <textarea
                className="input"
                value={drafts[i] ?? m.text}
                onChange={(e) => setDrafts((prev) => ({ ...prev, [i]: e.target.value }))}
                rows={Math.min(14, Math.max(3, (drafts[i] ?? m.text).split("\n").length))}
                spellCheck={false}
                style={{
                  width: "100%",
                  fontFamily: "var(--font-mono, monospace)",
                  fontSize: 12,
                  resize: "vertical",
                }}
              />
              <div style={{ display: "flex", gap: 6, marginTop: 4, flexWrap: "wrap" }}>
                <button
                  className="button button-ghost"
                  onClick={() => onRefineRaw((drafts[i] ?? m.text).trim())}
                  title="Replace the raw proposal and re-parse the label suggestions"
                >
                  Als Roh-Proposal übernehmen
                </button>
                <button
                  className="button button-ghost"
                  onClick={() => onUseAsPrompt((drafts[i] ?? m.text).trim())}
                  title="Overwrite the user prompt with this text"
                >
                  Als User-Prompt übernehmen
                </button>
              </div>
            </div>
          ),
        )}
        {lines.length > 0 && (
          <div className="stat-label" style={{ whiteSpace: "pre-wrap" }}>
            {lines.map((l, i) => (
              <div key={i}>{l}</div>
            ))}
          </div>
        )}
      </div>

      <div className="field-row" style={{ gap: 8, marginTop: 8 }}>
        <textarea
          className="input"
          placeholder="Nachfrage / Verbesserung der Suggestions…"
          value={input}
          onChange={(e) => setInput(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter" && !e.shiftKey) {
              e.preventDefault();
              void send();
            }
          }}
          disabled={busy}
          rows={2}
          style={{ flex: 1, resize: "vertical", minHeight: 40 }}
        />
        {busy ? (
          <button className="button button-danger" onClick={stop} title="Stream abbrechen">
            Stop
          </button>
        ) : (
          <button
            className="button button-primary"
            onClick={() => void send()}
            disabled={!input.trim() || !providerId}
          >
            Send
          </button>
        )}
      </div>
    </div>
  );
}
