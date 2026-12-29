import { Fragment, useCallback, useEffect, useState } from "react";
import { Link, useSearchParams } from "react-router-dom";
import HelpBubble from "../components/HelpBubble";
import CodeEditor from "../components/CodeEditor";
import { api, readErrorDetail } from "../api/client";

type DataItem = {
  id: string;
  dataset_id: string;
  text?: string | null;
  subject?: string | null;
  predicate?: string | null;
  object?: string | null;
  label: string;
  kind: string;
  source: string;
  status: string;
  split: string;
  assignee?: string | null;
  notes?: string | null;
  updated_at: string;
};

const STATUSES = ["raw", "curated", "approved", "rejected"];
const SPLITS = ["unassigned", "train", "dev", "eval"];

type SourceDoc = {
  id: string;
  name: string;
  kind: string;
  size: number;
  sha256: string;
  created_at: string;
};

type TrainingDataProps = {
  mode?: "sessions" | "runs";
};

export default function TrainingData({ mode = "runs" }: TrainingDataProps) {
  const [datasets, setDatasets] = useState<
    Array<{ id: string; name: string; tags?: string[] }>
  >([]);
  const [active, setActive] = useState<string>("");
  const [items, setItems] = useState<DataItem[]>([]);
  const [selected, setSelected] = useState<Set<string>>(new Set());
  const [sessionCounts, setSessionCounts] = useState<Record<string, { total: number; curated: number }>>({});
  const [searchParams] = useSearchParams();
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);

  // Pipeline state: sources, up/upload, chunk settings, annotation.
  const [sources, setSources] = useState<SourceDoc[]>([]);
  const [sourceName, setSourceName] = useState("");
  const [sourceContent, setSourceContent] = useState("");
  const [chunkStrategy, setChunkStrategy] = useState("paragraph");
  const [chunkMaxChars, setChunkMaxChars] = useState("600");
  const [chunkOverlap, setChunkOverlap] = useState("0");
  const [chunkLabel, setChunkLabel] = useState("imported-chunk");
  const [providers, setProviders] = useState<
    Array<{ id: string; name: string; kind: string }>
  >([]);
  const [providerId, setProviderId] = useState("");
  const [annotationLabels, setAnnotationLabels] = useState("");
  const [annotationInstruction, setAnnotationInstruction] = useState("");
  const [busy, setBusy] = useState(false);
  const [sessionsSearch, setSessionsSearch] = useState("");
  // Expanded "View" row: holds the loaded file content for the read-only editor.
  const [viewingSource, setViewingSource] = useState<{ id: string; content: string } | null>(null);

  const refresh = useCallback(async () => {
    const list = (await (await fetch("/api/datasets")).json()) as Array<{
      id: string;
      name: string;
      tags?: string[];
    }>;
    setDatasets(list);
    if (!active && list.length > 0) setActive(list[0].id);
    if (active) {
      const rows = (await (
        await fetch(`/api/datasets/${active}/items`)
      ).json()) as DataItem[];
      setItems(rows);
    }
  }, [active]);

  useEffect(() => {
    refresh().catch((err: Error) => setError(err.message));
  }, [refresh]);

  // Deep link: /training-data/runs?dataset=<id> preselects the view.
  useEffect(() => {
    const wanted = searchParams.get("dataset");
    if (wanted) setActive(wanted);
     
  }, [searchParams]);

  // Sources + providers for the pipeline panels (loaded once per render of
  // the datasets list; the endpoints are cheap lists).
  useEffect(() => {
    fetch("/api/sources")
      .then((r) => r.json() as Promise<SourceDoc[]>)
      .then(setSources)
      .catch(() => {});
    fetch("/api/settings/providers")
      .then((r) => r.json() as Promise<{ providers?: Array<{ id: string; name: string; kind: string }> }>)
      .then((d) => setProviders(d.providers ?? []))
      .catch(() => {});
  }, []);

  // Session overview counts: raw vs. curated per dataset.
  useEffect(() => {
    if (mode !== "sessions") return;
    let cancelled = false;
    (async () => {
      const counts: Record<string, { total: number; curated: number }> = {};
      for (const d of datasets) {
        try {
          const rows = (await (
            await fetch(`/api/datasets/${d.id}/items`)
          ).json()) as DataItem[];
          counts[d.id] = {
            total: rows.length,
            curated: rows.filter((r) => r.status === "curated" || r.status === "approved").length,
          };
        } catch {
          counts[d.id] = { total: 0, curated: 0 };
        }
      }
      if (!cancelled) setSessionCounts(counts);
    })();
    return () => {
      cancelled = true;
    };
  }, [datasets, mode]);

  const bulkApply = async (patch: { status?: string; split?: string }) => {
    if (selected.size === 0) return;
    try {
      for (const id of selected) {
        const item = items.find((i) => i.id === id);
        if (!item) continue;
        await fetch(`/api/datasets/${active}/items`, {
          method: "PUT",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify({
            dataset_id: active,
            text: item.text,
            label: item.label,
            kind: item.kind,
            status: patch.status ?? item.status,
            split: patch.split ?? item.split,
            notes: item.notes ?? "",
            source: item.source,
            id,
          }),
        });
      }
      setSelected(new Set());
      await refresh();
      setNotice("Bulk update applied.");
    } catch (err) {
      setError(`Bulk update failed: ${err instanceof Error ? err.message : String(err)}`);
    }
  };

  const uploadSource = async () => {
    if (!sourceContent.trim()) return;
    setBusy(true);
    try {
      const res = await fetch("/api/sources", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ name: sourceName || `source-${Date.now()}`, content: sourceContent }),
      });
      if (!res.ok) throw new Error(`upload failed: ${await readErrorDetail(res)}`);
      const doc = (await res.json()) as SourceDoc;
      setSources((prev) => [doc as never, ...prev]);
      setSourceName("");
      setSourceContent("");
      setNotice("Source saved — now configure the chunking.");
    } catch (err) {
      setError(`Upload failed: ${err instanceof Error ? err.message : String(err)}`);
    } finally {
      setBusy(false);
    }
  };

  // Toggle the inline preview: loads the full source doc on first open.
  const viewSource = async (docId: string) => {
    if (viewingSource?.id === docId) {
      setViewingSource(null);
      return;
    }
    try {
      const res = await fetch(`/api/sources/${encodeURIComponent(docId)}`);
      if (!res.ok) throw new Error(`load failed: ${await readErrorDetail(res)}`);
      const doc = (await res.json()) as SourceDoc & { content: string };
      setViewingSource({ id: docId, content: doc.content });
    } catch (err) {
      setError(`View failed: ${err instanceof Error ? err.message : String(err)}`);
    }
  };

  const chunkSource = async (docId: string) => {
    setBusy(true);
    try {
      const res = await fetch(`/api/sources/${encodeURIComponent(docId)}/chunks`, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({
          strategy: chunkStrategy,
          max_chars: Number(chunkMaxChars) || 600,
          overlap: Number(chunkOverlap) || 0,
          dataset_id: null,
          label: chunkLabel,
        }),
      });
      if (!res.ok) throw new Error(`chunking failed: ${await readErrorDetail(res)}`);
      const data = (await res.json()) as { created_items: number; dataset_id: string };
      setNotice(
        `${data.created_items} items created from the source (${chunkStrategy}). Partition: ${data.dataset_id.slice(0, 8)}…`,
      );
      await refresh();
    } catch (err) {
      setError(`Chunking failed: ${err instanceof Error ? err.message : String(err)}`);
    } finally {
      setBusy(false);
    }
  };

  const annotateSelection = async () => {
    if (selected.size === 0) return;
    setBusy(true);
    try {
      const payload = {
        provider_id: providers.find((p) => p.kind === "openai_compatible")?.id,
        item_ids: Array.from(selected),
        target_component: "textcat",
        instruction: annotationInstruction,
        labels: annotationLabels
          .split(",")
          .map((s) => s.trim())
          .filter(Boolean),
      };
      const res = await fetch("/api/annotations", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify(payload),
      });
      if (!res.ok) throw new Error(`annotation failed: ${await readErrorDetail(res)}`);
      const data = (await res.json()) as { annotated: number; failed: number; errors: string[] };
      setNotice(
        `AI annotation: ${data.annotated} annotated, ${data.failed} skipped.`,
      );
      await refresh();
    } catch (err) {
      setError(`Annotation failed: ${err instanceof Error ? err.message : String(err)}`);
    } finally {
      setBusy(false);
    }
  };

  // Sessions mode: dataset overview (cards), linking into the run view.
  if (mode === "sessions") {
    return (
      <div className="page-stack">
        <div className="page-header">
          <h1>Training Data Sessions</h1>
          <p>
            Curated dataset packages — every session bundles the items of one
            training corpus. Open a session to curate items or start
            conversions.
          </p>
        </div>
        <div className="field-row" style={{ flexWrap: "wrap", gap: 8 }}>
          <input
            className="text-input"
            placeholder="Filter sessions/groups…"
            value={sessionsSearch}
            onChange={(e) => setSessionsSearch(e.target.value)}
            style={{ width: 220 }}
          />
        </div>
        <div className="card-grid">
          {datasets
            .filter((d) =>
              sessionsSearch.trim()
                ? d.name.toLowerCase().includes(sessionsSearch.trim().toLowerCase())
                : true,
            )
            .map((d) => (
            <div key={d.id} className="card">
              <h3 className="card-title">{d.name}</h3>
              <div className="stat-label">
                {d.tags?.some((t) => t.startsWith("session:"))
                  ? `Group: ${d.tags.find((t) => t.startsWith("session:"))?.slice(8)}`
                  : null}
              </div>
              <div className="stat-label">
                {sessionCounts[d.id]
                  ? `${sessionCounts[d.id].total} items · ${sessionCounts[d.id].curated} curated`
                  : "loading…"}
              </div>
              <div className="field-row" style={{ gap: 6, marginTop: 8, flexWrap: "wrap" }}>
                <input
                  className="input"
                  placeholder="Set group (session:…)"
                  defaultValue={d.tags?.find((t) => t.startsWith("session:"))?.slice(8) ?? ""}
                  onKeyDown={(event) => {
                    if (event.key === "Enter") {
                      const value = `session:${(event.target as HTMLInputElement).value.trim()}`;
                      void api
                        .updateDatasetTags(d.id, [value])
                        .then(() => refresh());
                    }
                  }}
                  title="Press Enter to save"
                  style={{ width: 150 }}
                />
                <Link
                  className="button button-primary"
                  style={{ display: "inline-block" }}
                  to={`/training-data/runs?dataset=${d.id}`}
                >
                  Open session
                </Link>
              </div>
            </div>
          ))}
        </div>
        {datasets.length === 0 && (
          <div className="empty-state">
            No sessions yet. Create one via a source import — see Training
            Data Runs → Save source.
          </div>
        )}
      </div>
    );
  }

  // Run-mode empty state check first (needed for the page header).

  return (
    <div className="page-stack">
      <div className="page-header">
        <h1>Training Data</h1>
        <p>Curation workbench: review states, splits, audit trail, conversion pipeline.</p>
      </div>

      {error && <div className="form-error">{error}</div>}
      {notice && <div className="form-notice">{notice}</div>}

      <div className="card">
        <h3 className="card-title">
          Sources & pipeline start <HelpBubble helpId="train-data.sources" />
        </h3>
        <div className="field-row" style={{ flexWrap: "wrap", gap: 8 }}>
          <input
            className="input"
            placeholder="Source name, e.g. my-document.txt"
            value={sourceName}
            onChange={(e) => setSourceName(e.target.value)}
            style={{ width: 220 }}
          />
          <textarea
            className="input"
            placeholder="Paste a document here — or load a file below (text, markdown, JSON)"
            value={sourceContent}
            onChange={(e) => setSourceContent(e.target.value)}
            style={{ width: "100%", minHeight: 80 }}
          />
          <label className="button">
            Load file
            <input
              type="file"
              accept=".txt,.md,.json,.jsonl,text/*"
              style={{ display: "none" }}
              onChange={async (e) => {
                const file = e.target.files?.[0];
                if (!file) return;
                const text = await file.text();
                setSourceName((prev) => prev || file.name);
                setSourceContent(text);
              }}
            />
          </label>
          <button
            className="button button-primary"
            disabled={busy || !sourceContent.trim()}
            onClick={() => void uploadSource()}
          >
            Save source
          </button>
        </div>

        {sources.length > 0 && (
          <table className="table" style={{ marginTop: 8 }}>
            <thead>
              <tr>
                <th>Name</th>
                <th>Size</th>
                <th>sha256</th>
                <th>
                  Chunking <HelpBubble helpId="train-data.chunking" />
                </th>
                <th />
                <th />
              </tr>
            </thead>
            <tbody>
              {sources.map((doc) => (
                <Fragment key={doc.id}>
                <tr>
                  <td>{doc.name}</td>
                  <td className="num">{(doc.size / 1024).toFixed(1)} KB</td>
                  <td className="cell-mono" title={doc.sha256}>
                    {doc.sha256.slice(0, 12)}…
                  </td>
                  <td>
                    <div className="config-panel cell-controls">
                      <select
                        className="select"
                        value={chunkStrategy}
                        onChange={(e) => setChunkStrategy(e.target.value)}
                        aria-label="Chunking strategy"
                        title="Chunking strategy"
                      >
                        <option value="paragraph">Paragraph</option>
                        <option value="sentence">Sentence</option>
                        <option value="window">Window</option>
                      </select>
                      <input
                        className="input"
                        type="number"
                        min={40}
                        value={chunkMaxChars}
                        onChange={(e) => setChunkMaxChars(e.target.value)}
                        title="Max characters per chunk"
                        style={{ width: 70 }}
                      />
                      <input
                        className="input"
                        type="number"
                        min={0}
                        value={chunkOverlap}
                        onChange={(e) => setChunkOverlap(e.target.value)}
                        title="Overlap (window only)"
                        style={{ width: 60 }}
                      />
                      <input
                        className="input"
                        placeholder="label (kebab-case)"
                        value={chunkLabel}
                        onChange={(e) => setChunkLabel(e.target.value)}
                        style={{ width: 150 }}
                      />
                      <button
                        className="button"
                        disabled={busy}
                        onClick={() => void chunkSource(doc.id)}
                      >
                        Start chunking
                      </button>
                    </div>
                  </td>
                  <td>
                    <div className="config-panel cell-controls" style={{ gap: 6 }}>
                      <button
                        className="button button-ghost"
                        onClick={() => void viewSource(doc.id)}
                        title="Show file content in the editor below"
                      >
                        {viewingSource?.id === doc.id ? "Close view" : "View"}
                      </button>
                      <a
                        className="button button-ghost"
                        href={`/api/sources/${encodeURIComponent(doc.id)}/content?download=1`}
                        download
                        title="Download the source file"
                      >
                        Download
                      </a>
                    </div>
                  </td>
                  <td>
                    <button
                      className="button button-ghost"
                      onClick={async () => {
                        await fetch(`/api/sources/${doc.id}`, { method: "DELETE" }).catch(
                          () => {},
                        );
                        setSources((prev) => prev.filter((s) => s.id !== doc.id));
                      }}
                    >
                      Delete
                    </button>
                  </td>
                </tr>
                {viewingSource?.id === doc.id && (
                  <tr>
                    <td colSpan={6} style={{ background: "var(--color-bg, #f6f7f9)" }}>
                      <div style={{ padding: "4px 8px 8px" }}>
                        <div
                          style={{
                            display: "flex",
                            justifyContent: "space-between",
                            alignItems: "center",
                            marginBottom: 6,
                          }}
                        >
                          <strong className="cell-mono">{doc.name}</strong>
                          <span className="cell-mono">{(doc.size / 1024).toFixed(1)} KB</span>
                        </div>
                        <CodeEditor
                          value={viewingSource.content}
                          onChange={() => {}}
                          readOnly
                          rows={16}
                        />
                      </div>
                    </td>
                  </tr>
                )}
                </Fragment>
              ))}
            </tbody>
          </table>
        )}
      </div>

      {datasets.length === 0 ? (
        <div className="empty-state">
          <h3>No datasets yet</h3>
          <p>
            Create one via <code>POST /api/datasets</code> — the curation workbench lists items,
            review status, split assignment, audit trail and the conversion pipeline per dataset.
          </p>
        </div>
      ) : (
        <>

        
          {selected.size > 0 && (
            <div className="card">
              <h3 className="card-title">
                Selection: {selected.size} items <HelpBubble helpId="train-data.annotation" />
              </h3>
              <div className="field-row" style={{ flexWrap: "wrap", gap: 8 }}>
                <select
                  className="select"
                  value={providerId}
                  onChange={(e) => setProviderId(e.target.value)}
                  aria-label="Annotation provider"
                  title="Annotation provider"
                >
                  <option value="">
                    {providers.find((p) => p.kind === "openai_compatible")
                      ? " — choose a provider — "
                      : " — first create an OpenAI-compatible provider in Settings — "}
                  </option>
                  {providers
                    .filter((p) => p.kind === "openai_compatible")
                    .map((p) => (
                      <option key={p.id} value={p.id}>
                        {p.name}
                      </option>
                    ))}
                </select>
                <input
                  className="input"
                  placeholder="Allowed labels (comma-separated, empty = from dataset)"
                  value={annotationLabels}
                  onChange={(e) => setAnnotationLabels(e.target.value)}
                  style={{ width: 280 }}
                />
                <input
                  className="input"
                  placeholder="Instruction for the model (optional)"
                  value={annotationInstruction}
                  onChange={(e) => setAnnotationInstruction(e.target.value)}
                  style={{ width: 280 }}
                />
                <button
                  className="button button-primary"
                  disabled={busy || !providerId}
                  onClick={() => void annotateSelection()}
                >
                  Start AI annotation
                </button>
              </div>
              <div className="card-section-title">Set status</div>
              <div className="stat-chips">
                {STATUSES.map((st) => (
                  <button
                    key={st}
                    className="button button-ghost"
                    onClick={() => void bulkApply({ status: st })}
                  >
                    {st}
                  </button>
                ))}
              </div>
              <div className="card-section-title">Set split</div>
              <div className="stat-chips">
                {SPLITS.map((sp) => (
                  <button
                    key={sp}
                    className="button button-ghost"
                    onClick={() => void bulkApply({ split: sp })}
                  >
                    {sp}
                  </button>
                ))}
              </div>
            </div>
          )}

        </>
      )}
    </div>
  );
}
