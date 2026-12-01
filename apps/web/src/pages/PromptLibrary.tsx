import { Fragment, useCallback, useEffect, useMemo, useState } from "react";
import { Link } from "react-router-dom";
import CodeEditor from "../components/CodeEditor";
import { shortDate } from "../format";

/** Persistent prompt library: user prompts (label analysis, chat seeds)
 * and system prompts. Table with type sorting, purpose cross-reference into
 * pipeline, length/kb/date; "Edit" opens a per-row editor block.
 * CRUD directly against /api/prompts. */
type SavedPrompt = {
  id: string;
  name: string;
  scope: "user" | "system";
  purpose: string;
  content: string;
  updated_at: string;
  /** True when this builtin is overridden by a saved entry with the same id. */
  overridden?: boolean;
  /** Only for saved user prompts: runs that use this prompt. */
  used_in_runs?: Array<{ id: string; name: string; status: string }>;
};

type SortKey = "type" | "purpose" | "name" | "recent" | "length" | "runs";

const SORT_OPTIONS: Array<{ value: SortKey; label: string }> = [
  { value: "type", label: "Type (User → System)" },
  { value: "purpose", label: "Purpose (pipeline)" },
  { value: "name", label: "Name" },
  { value: "recent", label: "Last updated" },
  { value: "length", label: "Length" },
  { value: "runs", label: "Runs" },
];

/** Default direction per column (sensible on first click). */
const DEFAULT_DIR: Record<SortKey, "asc" | "desc"> = {
  type: "asc",
  purpose: "asc",
  name: "asc",
  recent: "desc",
  length: "desc",
  runs: "desc",
};

/** Pipeline flow diagram: where the prompt takes effect (from purpose/scope). */
function flowDiagram(p: SavedPrompt): Array<{ text: string; active: boolean }> {
  const purpose = p.purpose.toLowerCase();
  if (p.scope === "system" || purpose.includes("schema")) {
    return [
      { text: "1 Data Input Selection → 2 Pre-Processing → 3 Data Output Settings", active: false },
      { text: "4 Data Processing — Get label suggestions (Prompt A, System prompt)", active: true },
      { text: "→ vocabulary check → [apply after suggestion] → Prompt B (annotation, stage 4)", active: false },
      { text: "→ 5 Curation → 6 Export", active: false },
    ];
  }
  if (purpose.includes("label") || purpose.includes("4 ")) {
    return [
      { text: "1 Data Input Selection → 2 Pre-Processing → 3 Data Output Settings", active: false },
      { text: "4 Data Processing — Label strategy (User prompt in the Get-Label call)", active: true },
      { text: "→ label_analysis_prompt → Prompt B (annotation, stage 4)", active: false },
      { text: "→ 5 Curation → 6 Export", active: false },
    ];
  }
  if (purpose.includes("chat") || purpose.includes("assistant")) {
    return [
      { text: "Sidebar Assistant — Chat (PromptJson-Protokoll, Profile)", active: true },
      { text: "→ Aktionen (propose_step_config etc.) → Step-Config 1–6", active: false },
    ];
  }
  return [
    { text: "No pipeline reference set (freely editable via the \"Purpose\" field).", active: false },
  ];
}

export default function PromptLibrary() {
  const [prompts, setPrompts] = useState<SavedPrompt[]>([]);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [note, setNote] = useState<string | null>(null);
  const [sortKey, setSortKey] = useState<SortKey>("type");
  const [sortDir, setSortDir] = useState<"asc" | "desc">(DEFAULT_DIR.type);
  const [expandedId, setExpandedId] = useState<string | null>(null);
  const [viewId, setViewId] = useState<string | null>(null);
  // Builtin view: editable working copy (save = creates a new copy).
  const [viewDraft, setViewDraft] = useState<SavedPrompt | null>(null);
  const [draft, setDraft] = useState<SavedPrompt | null>(null);

  const load = useCallback(async () => {
    try {
      const res = await fetch("/api/prompts");
      if (!res.ok) throw new Error(`HTTP ${res.status}`);
      const data = await res.json();
      setPrompts(
        Array.isArray(data.prompts)
          ? (data.prompts as SavedPrompt[]).map((p) => ({
              ...p,
              scope: p.scope === "system" ? "system" : "user",
              purpose: p.purpose ?? "",
              used_in_runs: Array.isArray(p.used_in_runs) ? p.used_in_runs : undefined,
            }))
          : [],
      );
      setError(null);
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  const sorted = useMemo(() => {
    const c = [...prompts];
    c.sort((a, b) => {
      const cmp =
        sortKey === "type"
          ? a.scope === b.scope
            ? a.name.localeCompare(b.name)
            : a.scope === "user" ? -1 : 1
          : sortKey === "purpose"
            ? (a.purpose || "(none)").localeCompare(b.purpose || "(none)") ||
              a.name.localeCompare(b.name)
            : sortKey === "recent"
              ? b.updated_at.localeCompare(a.updated_at)
              : sortKey === "length"
                ? b.content.length - a.content.length
                : (a.used_in_runs?.length ?? 0) - (b.used_in_runs?.length ?? 0) ||
                  a.name.localeCompare(b.name);
      return sortDir === "asc" ? cmp : -cmp;
    });
    return c;
  }, [prompts, sortKey, sortDir]);

  const startEdit = (p: SavedPrompt) => {
    setExpandedId(p.id);
    setDraft({ ...p });
  };

  const saveDraft = async () => {
    if (!draft) return;
    setBusy(true);
    setError(null);
    setNote(null);
    try {
      const res = await fetch("/api/prompts", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify(draft),
      });
      if (!res.ok) {
        const detail = await res.json().catch(() => null);
        throw new Error(detail?.detail || detail?.error || `HTTP ${res.status}`);
      }
      setNote(`Saved: ${draft.name.trim()}`);
      setDraft(null);
      setExpandedId(null);
      await load();
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };

  const remove = async (p: SavedPrompt) => {
    setBusy(true);
    setError(null);
    try {
      const res = await fetch(`/api/prompts/${p.id}`, { method: "DELETE" });
      if (!res.ok) throw new Error(`HTTP ${res.status}`);
      if (draft?.id === p.id) {
        setDraft(null);
        setExpandedId(null);
      }
      await load();
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };

  const toggleSort = (key: SortKey) => {
    if (sortKey === key) {
      setSortDir((d) => (d === "asc" ? "desc" : "asc"));
    } else {
      setSortKey(key);
      setSortDir(DEFAULT_DIR[key]);
    }
  };

  const thSort = (key: SortKey, label: string) => (
    <th
      aria-sort={
        sortKey === key ? (sortDir === "asc" ? "ascending" : "descending") : undefined
      }
    >
      <button className="th-sort" onClick={() => toggleSort(key)} title={`Sort by ${label}`}>
        {label}
        {sortKey === key && (sortDir === "asc" ? " ↑" : " ↓")}
      </button>
    </th>
  );

  const newPrompt = () => {
    setExpandedId("neu");
    setDraft({ id: "", name: "", scope: "user", purpose: "", content: "", updated_at: "" });
  };

  /** Read-only preview (builtin): flow diagram + CodeEditor without edit. */
  const builtinViewRow = (p: SavedPrompt, rowKey: string) => {
    const isBuiltin = !p.updated_at;
    return (
    <tr key={rowKey}>
      <td colSpan={8} style={{ background: "var(--color-bg, #f6f7f9)" }}>
        <div style={{ padding: "4px 8px 8px" }}>
          <div
            style={{
              display: "flex",
              justifyContent: "space-between",
              alignItems: "center",
              marginBottom: 6,
            }}
          >
            <strong className="cell-mono">{p.name}</strong>
            <span className="cell-mono">{(p.content.length / 1024).toFixed(1)} KB</span>
          </div>
        <div className="config-panel" style={{ marginBottom: 8 }}>
          <b style={{ fontSize: 12 }}>Placement in the pipeline</b>
          <pre className="stat-label" style={{ margin: "4px 0 0", whiteSpace: "pre-wrap", lineHeight: 1.5 }}>
            {flowDiagram(p)
              .map((l) => (l.active ? `▶ ${l.text}` : `  ${l.text}`))
              .join("\n")}
          </pre>
        </div>
        <p className="stat-label" style={{ marginTop: 2 }}>Content ({p.content.length} chars, {(p.content.length / 1024).toFixed(1)} KB) — {isBuiltin ? (p.overridden ? "overridden — Save updates the override, Reset restores the original" : "Save overrides the built-in prompt") : "changes save in place"}</p>
          <CodeEditor
            value={viewDraft?.content ?? p.content}
            onChange={(content) =>
              setViewDraft((prev) => (prev ? { ...prev, content } : { ...p, content }))
            }
            rows={16}
          />
          <div className="field-row" style={{ gap: 8, marginTop: 8 }}>
            <button
              className="button button-primary"
              onClick={async () => {
                const copy = {
                  ...(viewDraft ?? p),
                  id: p.id,
                  name: (viewDraft?.name ?? p.name).trim() || p.name,
                  content: viewDraft?.content ?? p.content,
                  updated_at: "",
                  overridden: false,
                };
                setBusy(true);
                setError(null);
                setNote(null);
                try {
                  const res = await fetch("/api/prompts", {
                    method: "POST",
                    headers: { "Content-Type": "application/json" },
                    body: JSON.stringify(copy),
                  });
                  if (!res.ok) {
                    const detail = await res.json().catch(() => null);
                    throw new Error(detail?.detail || detail?.error || `HTTP ${res.status}`);
                  }
                  setNote(`Saved: ${copy.name}`);
                  setViewId(null);
                  setViewDraft(null);
                  await load();
                } catch (e) {
                  setError(e instanceof Error ? e.message : String(e));
                } finally {
                  setBusy(false);
                }
              }}
              disabled={busy || !viewDraft || viewDraft.content === p.content}
              title={
                isBuiltin
                  ? "Overrides the built-in prompt — the pipeline uses this version"
                  : "Saves your changes in place"
              }
            >
              Save
            </button>
            <button
              className="button button-ghost"
              onClick={async () => {
                const copyBody = {
                  id: "",
                  name: `${p.name} (copy)`,
                  scope: p.scope as "user" | "system",
                  purpose: p.purpose,
                  content: viewDraft?.content ?? p.content,
                  updated_at: "",
                };
                setBusy(true);
                setError(null);
                setNote(null);
                try {
                  const res = await fetch("/api/prompts", {
                    method: "POST",
                    headers: { "Content-Type": "application/json" },
                    body: JSON.stringify(copyBody),
                  });
                  if (!res.ok) {
                    const detail = await res.json().catch(() => null);
                    throw new Error(detail?.detail || detail?.error || `HTTP ${res.status}`);
                  }
                  setNote(`Saved copy: ${copyBody.name}`);
                  setViewId(null);
                  setViewDraft(null);
                  await load();
                } catch (e) {
                  setError(e instanceof Error ? e.message : String(e));
                } finally {
                  setBusy(false);
                }
              }}
              disabled={busy}
              title="Creates a new editable copy from the current content"
            >
              Copy
            </button>
            <button
              className="button button-ghost"
              onClick={() => setViewDraft({ ...p })}
              disabled={!viewDraft || viewDraft.content === p.content}
            >
              Undo
            </button>
            <button
              className="button button-ghost"
              onClick={() => {
                setViewId(null);
                setViewDraft(null);
              }}
            >
              Close
            </button>
          </div>
        </div>
      </td>
    </tr>
    );
  };

  const draftRow = (d: SavedPrompt, rowKey: string) => (
    <tr key={rowKey}>
      <td colSpan={8} style={{ background: "var(--color-bg, #f6f7f9)" }}>
        <div style={{ padding: "4px 8px 8px" }}>
          <div
            style={{
              display: "flex",
              justifyContent: "space-between",
              alignItems: "center",
              marginBottom: 6,
            }}
          >
            <strong className="cell-mono">{d.name || "(new prompt)"}</strong>
            <span className="cell-mono">{(d.content.length / 1024).toFixed(1)} KB</span>
          </div>
          {d.used_in_runs && d.used_in_runs.length > 0 && (
            <div className="config-panel" style={{ marginTop: 6 }}>
              <b>Runs</b>
              <div style={{ display: "flex", gap: 4, flexWrap: "wrap", marginTop: 4 }}>
                {d.used_in_runs.map((r) => (
                  <Link
                    key={r.id}
                    to={`/training-data/runs/${r.id}`}
                    className="button button-ghost"
                    style={{ padding: "2px 8px" }}
                    title={`Run „${r.name}" (${r.status})`}
                  >
                    {r.name.length > 18 ? `${r.name.slice(0, 17)}…` : r.name}
                  </Link>
                ))}
              </div>
            </div>
          )}
        {d.id === "" && (
          <b style={{ fontSize: 12 }}>New prompt — fill in name and content, then save.</b>
        )}
        <div className="field-row" style={{ gap: 8, marginTop: 4, flexWrap: "wrap" }}>
          <label>
            Name
            <input
              className="input"
              style={{ width: 220, marginLeft: 6 }}
              value={d.name}
              onChange={(e) => setDraft((prev) => (prev ? { ...prev, name: e.target.value } : prev))}
            />
          </label>
          <label>
            Type
            <select
              className="select"
              style={{ marginLeft: 6 }}
              value={d.scope}
              onChange={(e) =>
                setDraft((prev) => (prev ? { ...prev, scope: e.target.value as "user" | "system" } : prev))
              }
            >
              <option value="user">User prompt</option>
              <option value="system">System prompt</option>
            </select>
          </label>
          <label>
            Purpose (pipeline)
            <input
              className="input"
              style={{ width: 320, marginLeft: 6 }}
              placeholder='e.g. "4 Data Processing — Label Strategy"'
              value={d.purpose}
              onChange={(e) => setDraft((prev) => (prev ? { ...prev, purpose: e.target.value } : prev))}
            />
          </label>
        </div>
        <p className="stat-label" style={{ marginTop: 6 }}>Content</p>
        <CodeEditor
          value={d.content}
          onChange={(content) => setDraft((prev) => (prev ? { ...prev, content } : prev))}
          rows={10}
          minHeight={180}
        />
        <div className="field-row" style={{ gap: 8, marginTop: 8 }}>
          <button
            className="button button-primary"
            onClick={() => void saveDraft()}
            disabled={busy || !d.name.trim() || !d.content.trim()}
          >
            {busy ? "Saving…" : "Save"}
          </button>
          <button
            className="button button-ghost"
            onClick={() => {
              const orig = prompts.find((q) => q.id === d.id);
              setDraft(
                orig
                  ? { ...orig }
                  : { id: "", name: "", scope: "user", purpose: "", content: "", updated_at: "" },
              );
            }}
            disabled={busy || !d.id}
            title="Reset content to the last saved version"
          >
            Undo
          </button>
          <button
            className="button button-ghost"
            onClick={() => {
              setDraft(null);
              setExpandedId(null);
            }}
            disabled={busy}
          >
            Cancel
          </button>
        </div>
        <div className="config-panel" style={{ marginTop: 10 }}>
          <b style={{ fontSize: 12 }}>Placement in the pipeline</b>
          <pre className="stat-label" style={{ margin: "4px 0 0", whiteSpace: "pre-wrap", lineHeight: 1.5 }}>
            {flowDiagram(d)
              .map((l) => (l.active ? `▶ ${l.text}` : `  ${l.text}`))
              .join("\n")}
          </pre>
        </div>
        </div>
      </td>
    </tr>
  );

  return (
    <div className="page-stack prompt-library-page">
      <div className="page-header">
        <h1>Prompt Library</h1>
        <p>
          All saved prompts (user prompts and system prompts): purpose, type,
          length, last update. "Edit" opens the per-row editor; the pipeline
          reference shows the flow in which the prompt takes effect.
        </p>
      </div>
      {error && (
        <div className="config-panel" style={{ borderColor: "var(--color-warning, #d97706)" }}>{error}</div>
      )}
      {note && <div className="config-panel">{note}</div>}
      <div className="config-panel">
        <div className="field-row" style={{ alignItems: "center", gap: 10 }}>
          <label style={{ display: "flex", alignItems: "center", gap: 6 }}>
            Sort by
            <select
              className="select"
              value={sortKey}
              onChange={(e) => setSortKey(e.target.value as SortKey)}
            >
              {SORT_OPTIONS.map((o) => (
                <option key={o.value} value={o.value}>{o.label}</option>
              ))}
            </select>
          </label>
          <button className="button button-primary" style={{ marginLeft: "auto" }} onClick={newPrompt}>
            New
          </button>
        </div>
        <table className="table" style={{ marginTop: 8 }}>
          <thead>
            <tr>
              {thSort("purpose", "Purpose")}
              {thSort("name", "Name")}
              {thSort("type", "Type")}
              {thSort("length", "Length (chars)")}
              {thSort("length", "Size")}
              {thSort("recent", "Last updated")}
              {thSort("runs", "Runs")}
              <th />
            </tr>
          </thead>
          <tbody>
            {sorted.length === 0 && (
              <tr>
                <td colSpan={8} className="stat-label" style={{ padding: 8 }}>
                  No prompts saved yet — use "New" above.
                </td>
              </tr>
            )}
            {sorted.map((p) => (
              <Fragment key={p.id}>
                <tr>
                  <td>
                    {p.purpose || <span className="stat-label">(none)</span>}
                  </td>
                  <td className="cell-mono">{p.name}</td>
                  <td>{p.scope === "system" ? "System" : "User"}</td>
                  <td className="num">{p.content.length}</td>
                  <td className="num">{(p.content.length / 1024).toFixed(1)} KB</td>
                  <td>
                    {p.updated_at ? (
                      shortDate(p.updated_at)
                    ) : (
                      <span className="stat-label">{p.overridden ? "(overridden)" : "(built-in)"}</span>
                    )}
                  </td>
                  <td>
                    {p.used_in_runs && p.used_in_runs.length > 0 ? (
                      <span style={{ display: "inline-flex", gap: 4, flexWrap: "wrap" }}>
                        {p.used_in_runs.slice(0, 2).map((r) => (
                          <Link
                            key={r.id}
                            to={`/training-data/runs/${r.id}`}
                            className="button button-ghost"
                            style={{ padding: "2px 8px" }}
                            title={`Run "${r.name}" (${r.status})`}
                          >
                            {r.name.length > 18 ? `${r.name.slice(0, 17)}…` : r.name}
                          </Link>
                        ))}
                        {p.used_in_runs.length > 2 && (
                          <span className="stat-label">+{p.used_in_runs.length - 2}</span>
                        )}
                      </span>
                    ) : (
                      <span className="stat-label">—</span>
                    )}
                  </td>
                  <td>
                    <div className="config-panel cell-controls" style={{ gap: 6 }}>
                    {p.updated_at ? (
                      <>
                        <button
                          className="button button-ghost"
                          onClick={() => {
                            if (viewId === p.id) {
                              setViewId(null);
                              setViewDraft(null);
                            } else {
                              setViewId(p.id);
                              setViewDraft({ ...p });
                              setExpandedId(null);
                              setDraft(null);
                            }
                          }}
                          title="Show the prompt content in a code editor (saves in place)"
                        >
                          {viewId === p.id ? "Close view" : "View"}
                        </button>
                        <button
                          className="button button-ghost"
                          style={{ padding: "2px 8px" }}
                          onClick={() => {
                            setViewId(null);
                            if (expandedId === p.id) {
                              setExpandedId(null);
                              setDraft(null);
                            } else {
                              startEdit(p);
                            }
                          }}
                        >
                          {expandedId === p.id ? "Close" : "Edit"}
                        </button>
                        <button
                          className="button button-ghost"
                          onClick={() => {
                            setDraft({
                              id: "",
                              name: `${p.name} (copy)`,
                              scope: p.scope,
                              purpose: p.purpose,
                              content: p.content,
                              updated_at: "",
                            });
                            setViewId(null);
                            setViewDraft(null);
                            setExpandedId(`neu-clone-${p.id}`);
                          }}
                          title="Duplicates this prompt as a new editable copy"
                        >
                          Copy
                        </button>
                        <button
                          className="button button-ghost"
                          style={{ color: "var(--color-warning, #d97706)" }}
                          disabled={busy}
                          onClick={() => void remove(p)}
                          title="Delete prompt"
                        >
                          Delete
                        </button>
                      </>
                    ) : (
                      <>
                        <button
                          className="button button-ghost"
                          onClick={() => {
                            if (viewId === p.id) {
                              setViewId(null);
                              setViewDraft(null);
                            } else {
                              setViewId(p.id);
                              setViewDraft({ ...p });
                              setExpandedId(null);
                              setDraft(null);
                            }
                          }}
                          title="Show the prompt content in a read-only code editor"
                        >
                          {viewId === p.id ? "Close view" : "View"}
                        </button>
                        <button
                          className="button button-ghost"
                          onClick={() => {
                            setDraft({
                              id: "",
                              name: `${p.name} (copy)`,
                              scope: p.scope,
                              purpose: p.purpose,
                              content: p.content,
                              updated_at: "",
                            });
                            setViewId(null);
                            setExpandedId(`neu-clone-${p.id}`);
                          }}
                          title="Built-in prompt — duplicates it as an editable copy (the original stays unchanged)"
                        >
                          Copy
                        </button>
                        {p.overridden && (
                          <button
                            className="button button-ghost"
                            style={{ color: "var(--color-warning, #d97706)" }}
                            disabled={busy}
                            onClick={() => void remove(p)}
                            title="Deletes the override — the built-in original takes effect again"
                          >
                            Reset override
                          </button>
                        )}
                      </>
                    )}
                    </div>
                  </td>
                </tr>
                {expandedId === p.id && draft?.id === p.id && draftRow(draft, `edit-${p.id}`)}
                {viewId === p.id && builtinViewRow(p, `view-${p.id}`)}
                {expandedId === `neu-clone-${p.id}` && draft?.id === "" && draftRow(draft, `clone-${p.id}`)}
              </Fragment>
            ))}
            {expandedId === "neu" && draft?.id === "" && draftRow(draft, "neu-row")}
          </tbody>
        </table>
      </div>
    </div>
  );
}
