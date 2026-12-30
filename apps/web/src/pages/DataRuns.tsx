import { Fragment, useCallback, useEffect, useMemo, useRef, useState } from "react";
import { Link, useNavigate, useParams } from "react-router-dom";
import { api, readErrorDetail, type DataRun, type DataRunStage, type DataSession, type SourceDoc, type ProviderModel } from "../api/client";
import CodeEditor from "../components/CodeEditor";
import HelpBubble from "../components/HelpBubble";
import { PromptPreviewDetails, usePromptPreview } from "../components/PromptPreview";
import PromptChatBox from "../components/PromptChatBox";
import ReviewDeck from "../components/ReviewDeck";
import { itemStatusBadge, shortDate, statusBadge } from "../format";

/**
 * Training-data runs: each run is a freely configurable curation pipeline.
 * The editor presents it as six sections (input → preprocessing → output
 * settings → processing → curation → results); on save these map back onto
 * the run's stage list (structured_import, chunk, ai_annotate, export).
 */

/*** Curation block of a data-run: becomes visible once the pipeline produced
 * items; supports the ReviewDeck (per-item) and, grouped by example type,
 * bulk decisions. ***/
function ReviewCurationBlock({
  runItems,
  hasDataset,
  pendingNote,
  onDecide,
  onEditLabel,
}: {
  runItems: Array<{
    id: string; text?: string | null; subject?: string | null;
    predicate?: string | null; object?: string | null;
    label: string; status: string; source: string; labels?: string[];
  }>;
  hasDataset: boolean;
  /** Guidance when generated examples exist but are not imported yet. */
  pendingNote?: string | null;
  onDecide: (itemId: string, action: "approved" | "rejected") => Promise<void>;
  onEditLabel: (itemId: string, label: string) => Promise<void>;
}) {
  const [page, setPage] = useState(0);
  const [pageSize, setPageSize] = useState(25);
  const [reviewMode, setReviewMode] = useState<"deck" | "both" | "table">("both");
  const [statusView, setStatusView] = useState("raw");

  if (!hasDataset) {
    return (
      <div className="empty-state">
        {pendingNote ?? "Curation appears here once the pipeline has run."}
      </div>
    );
  }

  const raw = runItems.filter((i) => i.status === "raw");
  const shown = statusView === "raw" ? raw : runItems.filter((i) => i.status === statusView);
  const pageCount = Math.max(1, Math.ceil(shown.length / pageSize));
  const safePage = Math.min(page, pageCount - 1);
  const rows = shown.slice(safePage * pageSize, (safePage + 1) * pageSize);
  const labels = [...new Set(raw.map((i) => i.label))];

  return (
    <div>
      {raw.length === 0 && pendingNote && (
        <p className="stat-label" style={{ marginBottom: 6 }}>{pendingNote}</p>
      )}
      <div className="curation-toolbar">
        <span className="stat-label">
          To review: {raw.length} of {runItems.length} items (raw)
        </span>
        <span className="stat-label" title={`Reviewed ${runItems.length - raw.length} of ${runItems.length} items`}>
          Reviewed {runItems.length - raw.length}/{runItems.length}
        </span>
        <div
          style={{
            width: 120,
            height: 8,
            background: "var(--color-bg, #14161a)",
            border: "1px solid var(--color-border-strong)",
            borderRadius: 4,
            overflow: "hidden",
          }}
          role="progressbar"
          aria-valuenow={runItems.length - raw.length}
          aria-valuemin={0}
          aria-valuemax={runItems.length}
          aria-label="review progress"
        >
          <div
            style={{
              width: `${runItems.length ? ((runItems.length - raw.length) / runItems.length) * 100 : 0}%`,
              height: "100%",
              background: "var(--color-success, #3fb950)",
            }}
          />
        </div>
        <div className="field-row" style={{ gap: 6, flexWrap: "wrap" }} role="group" aria-label="Status view">
          {(["raw", "approved", "curated", "rejected"] as const).map((st) => {
            const n = runItems.filter((i) => i.status === st).length;
            return (
              <button
                key={st}
                className={`button button-ghost ${statusView === st ? "is-active" : ""}`}
                disabled={n === 0 && statusView !== st}
                onClick={() => {
                  setStatusView(st);
                  setPage(0);
                  if (st !== "raw") setReviewMode("table");
                }}
                title={`Show items with status "${st}"`}
              >
                {n} {st}
              </button>
            );
          })}
        </div>
        <div className="review-switch" role="group" aria-label="Review mode">
          {(["deck", "both", "table"] as const).map((mode) => (
            <button
              key={mode}
              className={`button ${reviewMode === mode ? "is-active" : ""}`}
              disabled={raw.length === 0}
              onClick={() => setReviewMode(mode)}
            >
              {mode === "deck" ? "Card review" : mode === "both" ? "Card + table" : "Table review"}
            </button>
          ))}
        </div>
        <label className="stat-label" style={{ display: "flex", alignItems: "center", gap: 4 }}>
          Batch size
          <input
            className="input"
            type="number"
            min={1}
            max={500}
            value={pageSize}
            onChange={(e) => {
              const v = Math.max(1, Math.min(500, Number(e.target.value) || 1));
              setPageSize(v);
              setPage(0);
            }}
            style={{ width: 70 }}
            aria-label="batch size (items per page)"
          />
        </label>
        <span className="stat-label">
          Page {safePage + 1}/{pageCount}
        </span>
        <button
          className="button button-ghost button-icon"
          disabled={safePage === 0}
          onClick={() => setPage(safePage - 1)}
          aria-label="Previous page"
        >
          ←
        </button>
        <button
          className="button button-ghost button-icon"
          disabled={safePage >= pageCount - 1}
          onClick={() => setPage(safePage + 1)}
          aria-label="Next page"
        >
          →
        </button>
        {statusView === "raw" && rows.length > 0 && (
          <span style={{ display: "flex", gap: 6 }} role="group" aria-label="batch actions">
            <button
              className="button button-success"
              title={`Approve all ${rows.length} items on this page`}
              onClick={() => void Promise.all(rows.map((i) => onDecide(i.id, "approved")))}
            >
              Approve batch ({rows.length})
            </button>
            <button
              className="button button-danger"
              title={`Reject all ${rows.length} items on this page`}
              onClick={() => void Promise.all(rows.map((i) => onDecide(i.id, "rejected")))}
            >
              Reject batch ({rows.length})
            </button>
          </span>
        )}
      </div>

      {(reviewMode === "deck" || reviewMode === "both") && statusView === "raw" && (
        <ReviewDeck
          items={raw as never}
          onClose={() => setReviewMode("table")}
          onDecide={onDecide}
          onEditLabel={onEditLabel}
        />
      )}

      {(reviewMode === "both" || reviewMode === "table") && (
        <>
        <h4 className="panel-title">Review table</h4>
      <div className="config-panel">
      <div className="table-scroll">
      <table className="table" style={{ marginTop: 0, marginBottom: 0 }}>
        <thead>
          <tr>
            <th>Content</th>
            <th>Label</th>
            <th style={{ width: 210 }}>Actions</th>
          </tr>
        </thead>
        <tbody>
          {rows.map((item) => (
            <tr key={item.id}>
              <td style={{ maxWidth: 380, overflow: "hidden", textOverflow: "ellipsis" }}>
                {item.text ?? `${item.subject ?? "?"} — ${item.predicate ?? "?"} → ${item.object ?? "?"}`}
              </td>
              <td>
                <span className="badge badge-neutral">{item.label}</span>
                {item.labels && item.labels.length > 1 && (
                  <div className="stat-label" style={{ marginTop: 2, fontSize: 11 }} title="Full multi-label path (input_fields.labels)">
                    {item.labels.join(" · ")}
                  </div>
                )}
              </td>
              <td style={{ minWidth: 240 }}>
                {statusView === "raw" ? (
                  <div style={{ display: "grid", gridTemplateColumns: "1fr 1fr", gap: 6 }}>
                    <button className="button button-success" onClick={() => void onDecide(item.id, "approved")}>
                      Approve
                    </button>
                    <button className="button button-danger" onClick={() => void onDecide(item.id, "rejected")}>
                      Reject
                    </button>
                  </div>
                ) : (
                  <span className={`badge ${itemStatusBadge(statusView)}`}>{statusView}</span>
                )}
              </td>
            </tr>
          ))}
          {rows.length === 0 && (
            <tr>
              <td colSpan={3}>No items with status &quot;{statusView}&quot;.</td>
            </tr>
          )}
        </tbody>
      </table>
      </div>
      </div>
      </>
      )}
      {statusView === "raw" && (
      <div className="config-panel" style={{ marginTop: 14 }}>        <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", gap: 8 }}>
          <h4 className="panel-title" style={{ margin: 0 }}>Bulk actions per label</h4>
          <button
            className="button button-primary"
            disabled={raw.length === 0}
            onClick={() => void Promise.all(labels.flatMap((label) => raw.filter((i) => i.label === label).map((i) => onDecide(i.id, "approved"))))}
          >
            Approve all
          </button>
        </div>
        <div style={{ display: "grid", gridTemplateColumns: "minmax(0, 1fr) auto auto", gap: 6, alignItems: "center", marginTop: 6 }}>
          {labels.map((label) => (
            <Fragment key={label}>
              <span className="badge badge-neutral" style={{ justifyContent: "flex-start" }}>{label}</span>
              <span className="stat-label" style={{ textAlign: "right" }}>
                {raw.filter((i) => i.label === label).length} open
              </span>
              <span style={{ display: "flex", gap: 6 }}>
                <button className="button button-success" onClick={() => void Promise.all(raw.filter((i) => i.label === label).map((i) => onDecide(i.id, "approved")))}>
                  Approve
                </button>
                <button className="button button-danger" onClick={() => void Promise.all(raw.filter((i) => i.label === label).map((i) => onDecide(i.id, "rejected")))}>
                  Reject
                </button>
              </span>
            </Fragment>
          ))}
        </div>
      </div>
      )}
    </div>
  );
}

const STATUS_OPTIONS = ["draft", "running", "completed", "failed"];

/*** Config management for one pipeline step: the step's config file is
 * shown and hand-editable ("Config anzeigen"); picking applies its values to
 * the section inputs; saving writes the current UI state into the file. ***/
function StepConfigControls({
  step,
  payload,
  onApply,
}: {
  step: string;
  /** current section values (snake_case) — keeps the shown JSON live */
  payload?: Record<string, unknown>;
  onApply: (values: Record<string, unknown>) => void;
}) {
  const [show, setShow] = useState(false);
  const [configs, setConfigs] = useState<string[]>([]);
  const [text, setText] = useState("");
  const [msg, setMsg] = useState("");
  const [variantName, setVariantName] = useState("");
  /** true while the user is hand-editing — live overwrite paused then */
  const [dirty, setDirty] = useState(false);

  // Live sync: whenever the section values change (any checkbox/input) and
  // the config view is open and not hand-edited, re-read the file write the
  // view mirrors the actual config state.
  useEffect(() => {
    if (!show || dirty) return;
    // small delay: the section's PUT debounces at 400 ms — refetch after it
    const timer = window.setTimeout(() => {
      fetch(`/api/config/${encodeURIComponent(step)}`)
        .then((r) => r.json() as Promise<Record<string, unknown>>)
        .then((data) => setText(JSON.stringify(data, null, 2)))
        .catch(() => {});
    }, 650);
    return () => window.clearTimeout(timer);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [step, show, dirty, JSON.stringify(payload ?? {})]);

  // Immediate sync when a section save (PUT) succeeded — no timing guess.
  useEffect(() => {
    const onSaved = (e: Event) => {
      const detail = (e as CustomEvent<{ step?: string }>).detail;
      if (!detail || detail.step !== step || dirty || !show) return;
      fetch(`/api/config/${encodeURIComponent(step)}`)
        .then((r) => r.json() as Promise<Record<string, unknown>>)
        .then((data) => setText(JSON.stringify(data, null, 2)))
        .catch(() => {});
    };
    window.addEventListener("coach:step-config-saved", onSaved);
    return () => window.removeEventListener("coach:step-config-saved", onSaved);
  }, [step, dirty, show]);


  const reloadList = async () => {
    try {
      const res = await fetch(`/api/config/${encodeURIComponent(step)}/list`);
      const data = (await res.json()) as { configs?: string[] };
      setConfigs(data.configs ?? []);
    } catch {
      setConfigs([]);
    }
  };

  const parseText = (): Record<string, unknown> | null => {
    try {
      const parsed = JSON.parse(text || "{}") as Record<string, unknown>;
      return parsed;
    } catch (err) {
      setMsg(`Invalid JSON: ${err instanceof Error ? err.message : err}`);
      return null;
    }
  };

  const saveActive = async () => {
    const parsed = parseText();
    if (parsed === null) return;
    const res = await fetch(`/api/config/${encodeURIComponent(step)}`, {
      method: "PUT",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify(parsed),
    });
    if (res.ok) {
      onApply(parsed);
      setDirty(false);
      setMsg("Config saved — section updated.");
    } else {
      setMsg(`Saving failed: ${await readErrorDetail(res)}`);
    }
  };

  return (
    <div className="config-panel" style={{ marginTop: 14, marginBottom: 10 }}>
      <div className="field-row" style={{ flexWrap: "wrap", gap: 8, alignItems: "center", marginBottom: 0 }}>
        <select
          className="select"
          defaultValue=""
          onChange={async (e) => {
            const name = e.target.value;
            if (!name) return;
            const res = await fetch(
              `/api/config/${encodeURIComponent(step)}/${encodeURIComponent(name)}`,
            );
            const data = (await res.json()) as Record<string, unknown>;
            // Show the chosen file for hand-editing; applying happens via Save.
            setText(JSON.stringify(data, null, 2));
            setDirty(false);
            setShow(true);
            setMsg(`Config "${name}" loaded — saving applies it.`);
          }}
          aria-label="Choose config variant"
        >
          <option value="">— load config variant —</option>
          {configs.map((c) => (
            <option key={c} value={c}>
              {c}
            </option>
          ))}
        </select>
        <button
          className="button"
          onClick={() => setShow((v) => !v)}
          title="Show and hand-edit this step's config file"
        >
          {show ? "▲ Hide config" : "Show config"}
        </button>
      </div>
      {show && (
        <div className="config-view">
          <CodeEditor
            value={text}
            onChange={(v) => {
              setDirty(true);
              setText(v);
            }}
            rows={Math.min(24, Math.max(5, text.split("\n").length))}
          />
          <div className="field-row" style={{ flexWrap: "wrap", gap: 8, marginTop: 6, alignItems: "center" }}>
            <button className="button button-primary" onClick={() => void saveActive()}>
              Save + apply
            </button>
            <input
              className="input"
              placeholder="Save as variant…"
              value={variantName}
              onChange={(e) => setVariantName(e.target.value)}
              style={{ width: 200 }}
            />
            <button
              className="button"
              disabled={!variantName.trim()}
              onClick={() =>
                void (async () => {
                  const parsed = parseText();
                  if (parsed === null) return;
                  const res = await fetch(
                    `/api/config/${encodeURIComponent(step)}/${encodeURIComponent(variantName.trim())}`,
                    {
                      method: "PUT",
                      headers: { "Content-Type": "application/json" },
                      body: JSON.stringify(parsed),
                    },
                  );
                  if (res.ok) {
                    setMsg(`Variant "${variantName.trim()}" saved.`);
                    setVariantName("");
                    await reloadList();
                  }
                })()
              }
            >
              Save variant
            </button>
            <button
              className="button button-ghost"
              onClick={() => {
                const parsed = parseText();
                if (parsed !== null) {
                  onApply(parsed);
                  setMsg("Values applied to the section.");
                }
              }}
            >
              Apply without saving
            </button>
          </div>
        </div>
      )}
      {msg && (
        <div className="stat-label" style={{ marginTop: 4 }}>
          {msg}
        </div>
      )}
    </div>
  );
}
// Fixed per-component architecture lists (spaCy docs); the UI probe against
// the installed environment is a separate, optional step.
const ARCHITECTURES: Record<string, string[]> = {
  textcat: [
    "spacy.TextCatEnsemble.v2",
    "spacy.TextCatReduce.v1",
    "spacy.TextCatBOW.v3",
    "spacy.TextCatParametricAttention.v1",
    "spacy.TextCatCNN.v2",
  ],
  spancat: ["spacy.SpanCategorizer.v2"],
  ner: ["spacy.TransitionBasedParser.v2"],
  tagger: ["spacy.Tagger.v2"],
  morphologizer: ["spacy.TransitionBasedParser.v2"],
  senter: ["spacy.SentenceRecognizer.v1"],
  edit_tree_lemmatizer: ["spacy.EditTreeLemmatizer.v2"],
  dependency_parser: ["spacy.TransitionBasedParser.v2"],
  entity_linker: ["spacy.EntityLinker.v2"],
  tok2vec_pretrain: ["spacy.PretrainCharacters.v1", "spacy.PretrainVectors.v1"],
  transformer_finetune: ["spacy-transformers.TransformerModel.v3"],
};

const EXAMPLE_TYPES = [
  { key: "example", label: "Normal examples (examples)" },
  { key: "negative", label: "Negative examples (non-entity)" },
  { key: "contrastive", label: "Contrastive examples" },
  { key: "pair", label: "Triplets / pairs (subj—pred—obj)" },
];

/** Count the examples in a generated-examples document (0 when unparseable). */
function countGenExExamples(doc: string): number {
  try {
    const d = JSON.parse(doc) as { examples?: unknown };
    return Array.isArray(d.examples) ? d.examples.length : 0;
  } catch {
    return 0;
  }
}

/** Document after a generate-examples call: a single-type regeneration
 * replaces that type's examples in the existing document (dedupe by text),
 * a full call replaces the whole document. One implementation — the editor,
 * the auto-save and Save & execute all read cfg.generatedExamples. */
function mergeGenExDocument(
  prevDoc: string,
  data: { raw?: unknown; examples?: unknown },
  types: string[],
): string {
  if (types.length === 1 && prevDoc.trim()) {
    try {
      const doc = JSON.parse(prevDoc) as { examples?: unknown[] };
      const arr = Array.isArray(doc.examples) ? doc.examples : [];
      const kept = arr.filter((e) => (e as { type?: string }).type !== types[0]);
      const seen = new Set(kept.map((e) => (e as { text?: string }).text ?? ""));
      const fresh = Array.isArray(data.examples) ? (data.examples as unknown[]) : [];
      for (const e of fresh) {
        const key = (e as { text?: string }).text ?? "";
        if (!seen.has(key)) {
          kept.push(e);
          seen.add(key);
        }
      }
      return JSON.stringify({ examples: kept }, null, 2);
    } catch {
      /* fall through to full replace */
    }
  }
  return typeof data.raw === "string" ? data.raw : "";
}

/**
 * Heuristic scores per spaCy textcat architecture (0-10), from the spaCy
 * architecture docs and community benchmarks — not measured here. Used by
 * the architecture hover cards in the "Data Output Settings" section.
 */
const ARCH_META: Record<string, {
  principle: string;
  tok2vec: string;
  train: number;
  infer: number;
  quality: number;
  multilabel: string;
}> = {
  "spacy.TextCatBOW.v3": {
    principle: "N-gram hashing (up to n=5) + linear layer; no tok2vec needed",
    tok2vec: "not needed (own BoW encoder)",
    train: 10,
    infer: 10,
    quality: 4,
    multilabel: "ok, besonders bei sehr vielen Klassen"


  },
  "spacy.TextCatReduce.v1": {
    principle: "Tok2Vec → Pooling (first/max/mean, kombinierbar) → Softmax; Verallgemeinerung von TextCatCNN",
    tok2vec: "Komponente 'tok2vec' in der Pipeline",
    train: 7,
    infer: 8,
    quality: 7,
    multilabel: "good",
  },
  "spacy.TextCatEnsemble.v2": {
    principle: "Linear (TextCatBOW.v3) + neuronales Netz (Tok2Vec → Attention) — zwei Submodelle, kombiniert",
    tok2vec: "Komponente 'tok2vec' in der Pipeline",
    train: 4,
    infer: 7,
    quality: 9,
    multilabel: "sehr gut",
  },
  "spacy.TextCatParametricAttention.v1": {
    principle: "Tok2Vec → parametrische Attention (gewichtet relevante Tokens) → MLP → Softmax",
    tok2vec: "Komponente 'tok2vec' in der Pipeline",
    train: 5,
    infer: 7,
    quality: 8,
    multilabel: "gut (best mit Transformer)",
  },
  "spacy.TextCatCNN.v2": {
    principle: "Tok2Vec → CNN-Fenster → Softmax; deprecated zugunsten TextCatReduce",
    tok2vec: "Komponente 'tok2vec' in der Pipeline",
    train: 6,
    infer: 8,
    quality: 6,
    multilabel: "moderate",
  },
};

type SortKey = "name" | "status" | "session" | "updated_at";

type RunConfig = {
  sourceId: string;
  useChunk: boolean;
  chunkStrategy: string;
  chunkMaxChars: number;
  chunkOverlap: number;
  chunkLabel: string;
  ppWhitespace: boolean;
  ppUnicode: boolean;
  ppStripMarkup: boolean;
  ppLowercase: boolean;
  ppRedactPii: boolean;
  ppDedup: boolean;
  ppMinLen: number;
  ppMaxLen: number;
  exampleTypes: string[];
  providerId: string;
  instruction: string;
  aiLabels: string;
  labelPrompt: string;
  strictLabels: boolean;
  aiLimit: number;
  aiBatchSize: number;
  modelOverride: string;
  reviewRequired: boolean;
  reviewPerType: boolean;
  targetComponent: string;
  targetMode: string;
  targetArchitecture: string;
  generatedExamples: string;
  fileAnalysis: string;
  useFileAnalysis: boolean;
  examplesPerLabel: number;
  useFieldMappingInLabels: boolean;
  useFieldMapping: boolean;
  labelChunkMode: string;
  labelChunkTokens: number;
  labelChunkMaxCalls: number;
  labelSampleChars: number;
};

const DEFAULT_CONFIG: RunConfig = {
  sourceId: "",
  useChunk: false,
  chunkStrategy: "paragraph",
  chunkMaxChars: 600,
  chunkOverlap: 0,
  chunkLabel: "imported-chunk",
  ppWhitespace: false,
  ppUnicode: false,
  ppStripMarkup: false,
  ppLowercase: false,
  ppRedactPii: false,
  ppDedup: false,
  ppMinLen: 0,
  ppMaxLen: 0,
  exampleTypes: ["example", "pair"],
  providerId: "",
  instruction: "",
  aiLabels: "",
  generatedExamples: "",
  fileAnalysis: "",
  useFileAnalysis: false,
  // Keep in sync with examples.default_per_label in data/config/pipeline.json
  // (backend fallback for API-direct calls; the UI always sends this value).
  examplesPerLabel: 8,
  useFieldMappingInLabels: true,
  useFieldMapping: true,
  labelChunkMode: "off",
  labelChunkTokens: 8000,
  labelChunkMaxCalls: 6,
  labelSampleChars: 60000,
  labelPrompt: "",
  strictLabels: true,
  aiLimit: 0,
  aiBatchSize: 8,
  modelOverride: "",
  reviewRequired: true,
  reviewPerType: false,
  targetComponent: "",
  targetMode: "single_label",
  targetArchitecture: "",
};

/** Multi-label is a textcat property (exclusive_classes=false) — a
 * single source of truth for gate, badges and the LLM context. */
const isMultiLabel = (c: { targetComponent: string; targetMode: string }) =>
  c.targetComponent === "textcat" && c.targetMode === "multi_label";

/** Response of the /check-vocabulary endpoint (deterministic, no LLM). */
type VocabCheckResult = {
  field: string;
  vocabulary: string[];
  matched: string[];
  missing_from_suggestions: string[];
  unknown_in_suggestions: string[];
};


type StageHealth = { level: "ok" | "warn" | "error" | "neutral"; reason: string };


type MappingState = { text: string; label: string; spans: string; passthrough: string; referenceFields: string };

/** Mapping state -> the JSON shape the backend expects (stage config + API). */
function mappingToShape(m: MappingState) {
  return {
    text: m.text.trim(),
    label: m.label.trim() || null,
    spans: m.spans.trim() || null,
    passthrough: m.passthrough.split(",").map((s) => s.trim()).filter(Boolean),
    reference_fields: m.referenceFields.split(",").map((s) => s.trim()).filter(Boolean),
  };
}

/** Backend mapping JSON -> local mapping state. */
function shapeToMapping(s: { text?: string; label?: string | null; spans?: string | null; passthrough?: string[]; reference_fields?: string[] } | null | undefined): MappingState {
  return {
    text: s?.text ?? "",
    label: s?.label ?? "",
    spans: s?.spans ?? "",
    passthrough: (s?.passthrough ?? []).join(", "),
    referenceFields: (s?.reference_fields ?? []).join(", "),
  };
}

/** The mapping snapshot stored in a run's structured_import stage, if any. */
function mappingFromStages(stages: DataRunStage[] | undefined): MappingState | null {
  for (const s of stages ?? []) {
    if ((s.kind === "structured_import" || s.kind === "ssot_import") && s.config && typeof s.config === "object" && (s.config as Record<string, unknown>).mapping) {
      return shapeToMapping((s.config as Record<string, unknown>).mapping as never);
    }
  }
  return null;
}

function stagesFromConfig(c: RunConfig, mapping?: MappingState): DataRunStage[] {
  const stages: DataRunStage[] = [];
  if (c.sourceId) {
    stages.push({
      kind: "structured_import",
      config: {
        source_id: c.sourceId,
        label_overrides: {},
        // 4.1 activation checkbox: the backend honors this flag for both the
        // import and the annotation stage (default true when absent).
        use_field_mapping: c.useFieldMapping,
        // The run owns its field mapping (4.1): snapshot it into the stage
        // config so re-runs import with exactly this mapping. Only when the
        // mapping is active — a deactivated 4.1 must not leak the snapshot.
        ...(c.useFieldMapping && mapping && mapping.text.trim() ? { mapping: mappingToShape(mapping) } : {}),
      },
    });
  }
  // The preprocessing/checking stage runs for every run with a source:
  // `chunk: false` imports the whole (transformed) document as ONE item
  // when no earlier stage produced items (plain text without mapping);
  // the backend skips when a previous stage already imported (no doubles).
  if (c.sourceId) {
    stages.push({
      kind: "chunk",
      config: {
        source_id: c.sourceId,
        chunk: c.useChunk,
        strategy: c.chunkStrategy,
        max_chars: c.chunkMaxChars,
        overlap: c.chunkOverlap,
        label: c.chunkLabel,
        normalize_whitespace: c.ppWhitespace,
        normalize_unicode: c.ppUnicode,
        strip_markup: c.ppStripMarkup,
        lowercase: c.ppLowercase,
        redact_pii: c.ppRedactPii,
        dedup: c.ppDedup,
        min_len: c.ppMinLen,
        max_len: c.ppMaxLen,
      },
    });
  }
  if (c.providerId) {
    stages.push({
      kind: "ai_annotate",
      config: {
        provider_id: c.providerId,
        // The annotate stage reads the mapping itself: prompt placeholders
        // ({text_field}, {label_field}) render from it before the call.
        // The run snapshot (4.1) travels with the stage so import and
        // annotation never disagree; the backend skips it when 4.1 is off.
        use_field_mapping: c.useFieldMapping,
        ...(c.useFieldMapping && mapping && mapping.text.trim() ? { mapping: mappingToShape(mapping) } : {}),
        source_id: c.sourceId || undefined,
        // The annotate stage reads target_component from its own config for the
        // prompt frontmatter (dataruns.rs) — without this key it is always null.
        target_component: c.targetComponent || undefined,
        // Multi-label: the annotator assigns every applicable label
        // ({"labels": [...]}) instead of exactly one.
        multi_label: isMultiLabel(c),
        instruction: c.instruction,
        labels: c.aiLabels
          .split(",")
          .map((s) => s.trim())
          .filter(Boolean),
        // Prompt + examples from the label strategy (card 4) — flows into
        // the annotate instruction so concrete examples actually reach stage 4.
        label_analysis_prompt: c.labelPrompt || undefined,
        use_file_analysis: c.useFileAnalysis,
        file_analysis: c.fileAnalysis || undefined,
        // Leave the deterministic vocabulary check optional (default: on).
        strict_labels: c.strictLabels,
        kinds: c.exampleTypes,
        limit: c.aiLimit,
        batch_size: c.aiBatchSize,
        model: c.modelOverride || undefined,
        review: { required: c.reviewRequired, per_type: c.reviewPerType },
      },
    });
  }
  // Curation stage: imports the section-5.1 examples into the dataset on
  // execute (one item per label, status raw) — only when examples exist.
  if (c.generatedExamples.trim()) {
    stages.push({
      kind: "curation",
      config: {
        generated_examples: c.generatedExamples,
        review_required: c.reviewRequired,
        review_per_type: c.reviewPerType,
        // Target-schema-dependent import: multi_label runs get one item per
        // example with the full label path in input_fields.labels.
        multi_label: isMultiLabel(c),
      },
    });
  }
  // Export runs always last; heads follow the chosen example types.
  // Heads merge by name: negative + contrastive share the "relevance" head,
  // so the same head is never emitted twice.
  const headByName = new Map<string, string[]>();
  for (const t of EXAMPLE_TYPES.filter((t) => c.exampleTypes.includes(t.key))) {
    const name = t.key === "pair" ? "relation" : t.key === "negative" || t.key === "contrastive" ? "relevance" : "type";
    headByName.set(name, [...(headByName.get(name) ?? []), t.key]);
  }
  const heads = [...headByName.entries()].map(([name, kinds]) => ({ name, kinds }));
  // Export runs always last; heads follow the chosen example types.
  // With a target schema the export stage derives its artifacts from the
  // schema instead (Variante A: one schema per run).
  const exportConfig = c.targetComponent
    ? {
        target_schema: {
          component: c.targetComponent,
          architecture: c.targetArchitecture || undefined,
          options: { mode: c.targetMode },
        },
      }
    : { heads };
  stages.push({ kind: "export", config: exportConfig });
  return stages;
}

function configFromStages(stages: DataRunStage[]): RunConfig {
  const c: RunConfig = { ...DEFAULT_CONFIG };
  for (const stage of stages) {
    const cfg = stage.config ?? {};
    if (stage.kind === "structured_import" || stage.kind === "ssot_import") {
      c.sourceId = String(cfg.source_id ?? "");
      if (cfg.use_field_mapping !== undefined) c.useFieldMapping = Boolean(cfg.use_field_mapping);
    } else if (stage.kind === "chunk") {
      c.useChunk = cfg.chunk === undefined ? true : Boolean(cfg.chunk);
      c.chunkStrategy = String(cfg.strategy ?? "paragraph");
      c.chunkMaxChars = Number(cfg.max_chars ?? 600);
      c.chunkOverlap = Number(cfg.overlap ?? 0);
      c.chunkLabel = String(cfg.label ?? "imported-chunk");
      if (cfg.normalize_whitespace !== undefined) c.ppWhitespace = Boolean(cfg.normalize_whitespace);
      if (cfg.normalize_unicode !== undefined) c.ppUnicode = Boolean(cfg.normalize_unicode);
      if (cfg.strip_markup !== undefined) c.ppStripMarkup = Boolean(cfg.strip_markup);
      if (cfg.lowercase !== undefined) c.ppLowercase = Boolean(cfg.lowercase);
      if (cfg.redact_pii !== undefined) c.ppRedactPii = Boolean(cfg.redact_pii);
      if (cfg.dedup !== undefined) c.ppDedup = Boolean(cfg.dedup);
      if (cfg.min_len !== undefined) c.ppMinLen = Number(cfg.min_len);
      if (cfg.max_len !== undefined) c.ppMaxLen = Number(cfg.max_len);
    } else if (stage.kind === "ai_annotate") {
      c.providerId = String(cfg.provider_id ?? "");
      c.instruction = String(cfg.instruction ?? "");
      c.aiLabels = Array.isArray(cfg.labels) ? cfg.labels.join(", ") : "";
      c.labelPrompt = String(cfg.label_analysis_prompt ?? "");
      c.useFileAnalysis = cfg.use_file_analysis === undefined ? Boolean(cfg.file_analysis) : Boolean(cfg.use_file_analysis);
      if (cfg.file_analysis) c.fileAnalysis = String(cfg.file_analysis);
      c.strictLabels = cfg.strict_labels === undefined ? true : Boolean(cfg.strict_labels);
      c.exampleTypes = Array.isArray(cfg.kinds) && cfg.kinds.length ? (cfg.kinds as string[]) : c.exampleTypes;
      c.aiLimit = Number(cfg.limit ?? 0);
      c.aiBatchSize = Number(cfg.batch_size ?? 8);
      const review = cfg.review as { required?: boolean; per_type?: boolean } | undefined;
      c.reviewRequired = review?.required ?? true;
      c.reviewPerType = review?.per_type ?? false;
    } else if (stage.kind === "curation") {
      c.generatedExamples = String(cfg.generated_examples ?? "");
    } else if (stage.kind === "export") {
      const t = cfg.target_schema as
        | { component?: string; architecture?: string; options?: { mode?: string } }
        | undefined;
      if (t?.component) {
        c.targetComponent = String(t.component);
        c.targetArchitecture = String(t.architecture ?? "");
        c.targetMode = String(t.options?.mode ?? "single_label");
      }
    }
  }
  return c;
}


const DEFAULT_PROMPT =
  "Classify the text ({text_field}) into exactly one of the allowed labels ({labels}).\nIf none of the labels fits, choose the closest match and say so in the reasoning.\n\nText: {text}";

/** Architecture dropdown with per-architecture hover cards (scores, principle,
 * tok2vec requirement). Custom select — the native <select> cannot render
 * HTML cards on hover. Outside click / Escape closes; hover (and focus)
 * opens the card via CSS. */
function ArchDropdown({ value, options, onChange }: {
  value: string;
  options: string[];
  meta: typeof ARCH_META;
  onChange: (value: string) => void;
}) {
  const wrapRef = useRef<HTMLDivElement>(null);
  const [open, setOpen] = useState(false);
  // Tilt the hover card sideways when there is not enough viewport space on the right.
  const [cardLeft, setCardLeft] = useState(false);

  useEffect(() => {
    if (!open) return;
    const onDown = (event: PointerEvent) => {
      if (wrapRef.current && !wrapRef.current.contains(event.target as Node)) {
        setOpen(false);
      }
    };
    document.addEventListener("pointerdown", onDown);
    return () => document.removeEventListener("pointerdown", onDown);
  }, [open]);

  const current = value || "— choose architecture (hard-coded) —";
  return (
    <div className="arch-wrap" ref={wrapRef}>
      <button
        className="select arch-trigger"
        aria-haspopup="listbox"
        aria-expanded={open}
        title="spaCy-Architektur — Hover zeigt Details (Scores sind Heuristik)"
        onClick={() => setOpen((o) => !o)}
        onKeyDown={(e) => {
          if (e.key === "Escape") setOpen(false);
        }}
        style={{ width: 380, textAlign: "left" }}
      >
        {current}
      </button>
      {open && (
        <div className="arch-menu" role="listbox">
          <button
            className={value === "" ? "arch-item is-selected" : "arch-item"}
            role="option"
            aria-selected={value === ""}
            onClick={() => {
              onChange("");
              setOpen(false);
            }}
          >
            <span>— choose architecture (hard-coded) —</span>
          </button>
          {options.map((a) => {
            const m = ARCH_META[a];
            return (
              <div key={a} className={`arch-item-wrap${cardLeft ? " arch-flip-left" : ""}`} onMouseEnter={(e) => {
                  const r = e.currentTarget.getBoundingClientRect();
                  setCardLeft(window.innerWidth - r.right < 340);
                }}>
                <button
                  className={value === a ? "arch-item is-selected" : "arch-item"}
                  role="option"
                  aria-selected={value === a}
                  onClick={() => {
                    onChange(a);
                    setOpen(false);
                  }}
                >
                  <span className="arch-item-name">{a}</span>
                  {m && (
                    <span className="arch-item-scores">
                      <span title="Training speed (heuristic)">T: {m.train}</span>
                      <span title="Inference speed (heuristic)">I: {m.infer}</span>
                      <span title="Quality (heuristic)">Q: {m.quality}</span>
                    </span>
                  )}
                </button>
                {m && (
                  <div className="arch-card" role="tooltip">
                    <b>{a}</b>
                    <dl>
                      <dt>Principle</dt>
                      <dd>{m.principle}</dd>
                      <dt>Training speed</dt>
                      <dd><ScoreBar score={m.train} /></dd>
                      <dt>Inference speed</dt>
                      <dd><ScoreBar score={m.infer} /></dd>
                      <dt>Quality</dt>
                      <dd><ScoreBar score={m.quality} /></dd>
                      <dt>Multi-label fit</dt>
                      <dd>{m.multilabel}</dd>
                      <dt>Needs</dt>
                      <dd>{m.tok2vec}</dd>
                    </dl>
                  </div>
                )}
              </div>
            );
          })}
        </div>
      )}
    </div>
  );
}

/** Horizontal 0-10 score bar for the architecture hover cards. */
function ScoreBar({ score }: { score: number }) {
  return (
    <span className="score-bar" aria-label={`${score} von 10`}>
      <span className="score-bar-fill" style={{ width: `${score * 10}%` }} />
      <span className="score-bar-text">{score}/10</span>
    </span>
  );
}

export default function DataRuns() {
  // Section 2: convert non-JSON uploads (xlsx/xls/csv/txt) into a canonical
  // JSON source and select it as the run source.
  const [convertBusy, setConvertBusy] = useState(false);
  const convertFile = async (file: File) => {
    setConvertBusy(true);
    try {
      const buf = await file.arrayBuffer();
      let binary = "";
      const bytes = new Uint8Array(buf);
      const chunk = 0x8000;
      for (let i = 0; i < bytes.length; i += chunk) {
        binary += String.fromCharCode(...bytes.subarray(i, i + chunk));
      }
      const res = await fetch("/api/sources/convert", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ name: file.name, content_base64: btoa(binary) }),
      });
      if (!res.ok) throw new Error(await readErrorDetail(res));
      const doc = await res.json();
      setSources((prev) => [...prev, doc]);
      updateAndPersist("sourceId", doc.id);
      setActionNote(`Konvertiert: ${doc.name}`);
    } catch (e) {
      setError(`Konvertierung fehlgeschlagen: ${e instanceof Error ? e.message : String(e)}`);
    } finally {
      setConvertBusy(false);
    }
  };

  const { runId } = useParams<{ runId?: string }>();
  const navigate = useNavigate();
  const [runs, setRuns] = useState<DataRun[]>([]);
  const [sessions, setSessions] = useState<DataSession[]>([]);
  const [sources, setSources] = useState<SourceDoc[]>([]);
  const [providers, setProviders] = useState<
    Array<{ id: string; name: string; kind: string; model?: string | null; num_ctx?: number; model_contexts?: Record<string, number> }>
  >([]);
  const [providerDefaults, setProviderDefaults] = useState({ num_ctx: 8192 });
  const [providerModels, setProviderModels] = useState<Record<string, ProviderModel[]>>({});
  const [search, setSearch] = useState("");
  const [statusFilter, setStatusFilter] = useState("");
  const [sessionFilter, setSessionFilter] = useState("");
  const [sortKey, setSortKey] = useState<SortKey>("updated_at");
  const [sortAsc, setSortAsc] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [result, setResult] = useState<string | null>(null);
  const [newRunName, setNewRunName] = useState("");
  const [newRunSession, setNewRunSession] = useState("");
  const [cfg, setCfg] = useState<RunConfig>(DEFAULT_CONFIG);
  /** Always-fresh mirror of cfg — persist snapshots must never read a stale
   * render closure (rapid checkbox toggles would silently revert each other). */
  const cfgRef = useRef<RunConfig>(cfg);
  useEffect(() => {
    cfgRef.current = cfg;
  }, [cfg]);
  const set = <K extends keyof RunConfig>(key: K, value: RunConfig[K]) => {
    cfgRef.current = { ...cfgRef.current, [key]: value };
    setCfg(cfgRef.current);
  };

  const detail = useMemo(() => runs.find((r) => r.id === runId) ?? null, [runs, runId]);
  const [actionNote, setActionNote] = useState("");

  // Import field mapping (step 1): which source field acts as text/label.
  const [mapping, setMapping] = useState<{ text: string; label: string; spans: string; passthrough: string; referenceFields: string }>({
    text: "",
    label: "",
    spans: "",
    passthrough: "",
    referenceFields: "",
  });
  const [mappingNote, setMappingNote] = useState("");

  const loadMapping = useCallback((sourceId: string) => {
    if (!sourceId) return;
    fetch(`/api/imports/${sourceId}/mapping`)
      .then((r) => r.json())
      .then((m) => {
        setMapping({
          text: m?.text ?? "",
          label: m?.label ?? "",
          spans: m?.spans ?? m?.roles?.spans ?? "",
          passthrough: (m?.passthrough ?? []).join(", "),
          referenceFields: (m?.reference_fields ?? []).join(", "),
        });
      })
      .catch(() => {});
  }, []);
  useEffect(() => {
    // The run owns its field mapping (4.1): a snapshot in the run stages wins
    // over the per-source default.
    const snap = mappingFromStages(detail?.stages);
    if (snap) setMapping(snap);
    else loadMapping(cfg.sourceId);
    setLabelProposals([]);
    setVocabCheck(null);
    setRawProposal("");
    setLabelFieldGuessed(false);
    setMapEvidence(null);
    // Snapshot restore is keyed on source/run id, not on detail?.stages
    // identity: runs polling would otherwise reset the proposals every poll.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [cfg.sourceId, loadMapping, detail?.id]);

  // Prompt library (Data → Prompt Library, scope=user): select list in the
  // label analysis. Light polling so changes on the library page arrive
  // here without a second event mechanism.
  useEffect(() => {
    let active = true;
    const load = () =>
      fetch("/api/prompts?scope=user")
        .then((r) => (r.ok ? r.json() : { prompts: [] }))
        .then((d: { prompts: Array<{ id: string; name: string; content: string }> }) => {
          if (active && Array.isArray(d.prompts)) setUserPrompts(d.prompts);
        })
        .catch(() => {});
    load();
    const timer = window.setInterval(load, 15000);
    return () => {
      active = false;
      window.clearInterval(timer);
    };
  }, []);

  // Suggest mapping: fields the heuristic filled in (marked with .is-suggested
  // until edited) plus a backup for Revert.
  const [mappingBackup, setMappingBackup] = useState<{ text: string; label: string; spans: string; passthrough: string; referenceFields: string } | null>(null);
  const [mapEvidence, setMapEvidence] = useState<Record<string, unknown> | null>(null);
  const [labelFieldGuessed, setLabelFieldGuessed] = useState(false);
  const [mapLlmBusy, setMapLlmBusy] = useState(false);
  const [mapInstruction, setMapInstruction] = useState("");
  // 4.1 prompt preview: shared hook (same pattern as 4.2) — rendered live via
  // the preview endpoint, edits become overrides sent with the LLM call.
  const mapPreview = usePromptPreview({
    endpoint: cfg.sourceId ? `/api/imports/${cfg.sourceId}/suggest-mapping-llm/preview` : null,
    buildBody: () => ({ instruction: mapInstruction, provider_id: cfg.providerId }),
    deps: [mapInstruction, cfg.providerId],
  });
  const [suggestedFields, setSuggestedFields] = useState<Set<string>>(new Set());
  const [suggestBusy, setSuggestBusy] = useState(false);

  const suggestMapping = async () => {
    if (!cfg.sourceId || suggestBusy) return;
    setSuggestBusy(true);
    try {
      const res = await fetch(`/api/imports/${cfg.sourceId}/suggest`);
      const s = await res.json();
      setMappingBackup({ ...mapping });
      const filled = new Set<string>();
      setMapping((m) => {
        const next = { ...m };
        if (s?.text != null && s.text !== m.text) { next.text = String(s.text); filled.add("text"); }
        if (s?.label != null && s.label !== m.label) { next.label = String(s.label); filled.add("label"); }
        return next;
      });
      setSuggestedFields(filled);
      setMappingNote(
        filled.size > 0
          ? "Suggested mapping applied — review before saving."
          : "No suggestion — the source sample gave no field hints.",
      );
    } catch {
      setMappingNote("Suggestion failed.");
    } finally {
      setSuggestBusy(false);
    }
  };

  // M1: LLM-based mapping suggestion — analyzes the whole file (chunked when
  // too large) and proposes text/label/spans/passthrough/reference_fields.
  const suggestMappingLlm = async () => {
    if (!cfg.sourceId || !cfg.providerId || mapLlmBusy) return;
    setMapLlmBusy(true);
    try {
      const res = await fetch(`/api/imports/${cfg.sourceId}/suggest-mapping-llm`, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({
          provider_id: cfg.providerId,
          instruction: mapInstruction,
          ...(mapPreview.override ? { system: mapPreview.override.system, user: mapPreview.override.user } : {}),
        }),
      });
      if (!res.ok) throw new Error(await readErrorDetail(res));
      const d = await res.json();
      if (d.parse_ok === false) {
        throw new Error("the model output was not valid JSON — no mapping was applied");
      }
      const m = d.mapping ?? {};
      setMappingBackup({ ...mapping });
      setMapping((prev) => ({
        ...prev,
        text: m.text ?? prev.text,
        label: m.label ?? prev.label,
        spans: m.spans ?? prev.spans,
        passthrough: Array.isArray(m.passthrough) ? m.passthrough.join(", ") : prev.passthrough,
        referenceFields: Array.isArray(m.reference_fields) ? m.reference_fields.join(", ") : prev.referenceFields,
      }));
      setMapEvidence((d.evidence as Record<string, unknown> | null) ?? null);
      setMappingNote(
        d.notes
          ? `LLM mapping suggestion applied (${d.rows ?? "?"} rows analyzed) — review before saving. ${typeof d.notes === "string" ? d.notes : ""}`
          : "LLM mapping suggestion applied — review before saving.",
      );
    } catch (e) {
      setMappingNote(`LLM mapping suggestion failed: ${e instanceof Error ? e.message : String(e)}`);
    } finally {
      setMapLlmBusy(false);
    }
  };

  // M6: optional whole-file LLM analysis for the Pre-Processing card.
  const [fileAnalysis, setFileAnalysis] = useState<{ summary: string; chunks: number } | null>(null);
  const [fileStats, setFileStats] = useState<{
    file: string; bytes: number; chars: number; rows: number;
    label_field: string | null; label_field_guessed: boolean;
    label_stats: null | { field: string; distinct: number; top: Array<{ value: string; count: number }> };
    context_fit: { fits: boolean; recommend_chunking: boolean; est_tokens: number; budget_chars: number; num_ctx: number };
    sample_char_budget: number;
  } | null>(null);
  /** Effective context window of a provider entry (per-model wins, then fallback). */
  const effectiveCtx = (p: { model?: string | null; num_ctx?: number; model_contexts?: Record<string, number> }) =>
    (p.model && p.model_contexts?.[p.model]) || p.num_ctx || providerDefaults.num_ctx;

  /** Switch the selected provider's model (persisted via Settings upsert; patch-safe). */
  const switchProviderModel = async (modelId: string) => {
    const p = providers.find((x) => x.id === cfg.providerId);
    if (!p || !modelId) return;
    const entry = (providerModels[cfg.providerId] ?? []).find((m) => m.id === modelId);
    const model_contexts = { ...(p.model_contexts ?? {}) };
    if (entry?.num_ctx) model_contexts[modelId] = entry.num_ctx;
    try {
      await api.upsertProvider({
        id: p.id,
        name: p.name,
        kind: p.kind as "openai_compatible" | "vibe",
        model: modelId,
        model_contexts,
      });
      const d = await api.listProviders();
      setProviders((d.providers ?? []) as never);
      if (d.defaults) setProviderDefaults({ num_ctx: d.defaults.num_ctx });
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    }
  };

  // Dynamic model list for the selected provider (cached per provider id).
  useEffect(() => {
    if (!cfg.providerId || providerModels[cfg.providerId]) return;
    api.listProviderModels(cfg.providerId)
      .then((d) => setProviderModels((prev) => ({ ...prev, [cfg.providerId]: d.models ?? [] })))
      .catch(() => {});
  }, [cfg.providerId, providerModels]);

  useEffect(() => {
    if (!cfg.sourceId) { setFileStats(null); return; }
    const prov = providers.find((p) => p.id === cfg.providerId) as
      | { num_ctx?: number; model?: string | null; model_contexts?: Record<string, number> }
      | undefined;
    const numCtx = (prov?.model && prov.model_contexts?.[prov.model]) || prov?.num_ctx || providerDefaults.num_ctx;
    fetch(`/api/imports/${cfg.sourceId}/file-stats?num_ctx=${numCtx}`)
      .then((r) => (r.ok ? r.json() : null))
      .then((d) => setFileStats(d))
      .catch(() => setFileStats(null));
  }, [cfg.sourceId, cfg.providerId, providers, providerDefaults]);
  const [fileAnalysisBusy, setFileAnalysisBusy] = useState(false);
  const analyzeFile = async () => {
    if (!cfg.sourceId || !cfg.providerId || fileAnalysisBusy) return;
    setFileAnalysisBusy(true);
    try {
      const res = await fetch(`/api/imports/${cfg.sourceId}/analyze-file`, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ provider_id: cfg.providerId }),
      });
      if (!res.ok) throw new Error(await readErrorDetail(res));
      const d = await res.json();
      const summary = String(d.summary ?? "");
      setFileAnalysis({ summary, chunks: Number(d.chunks ?? 0) });
      updateAndPersist("fileAnalysis", summary);
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setFileAnalysisBusy(false);
    }
  };

  const revertMapping = () => {
    if (!mappingBackup) return;
    setMapping(mappingBackup);
    setMappingBackup(null);
    setSuggestedFields(new Set());
    setMappingNote("Previous mapping restored.");
  };

  const saveMapping = async () => {
    if (!cfg.sourceId || !mapping.text.trim()) return;
    const payload = mappingToShape(mapping);
    const res = await fetch(`/api/imports/${cfg.sourceId}/mapping`, {
      method: "PUT",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify(payload),
    });
    if (res.ok) {
      setMappingNote("Mapping saved — applies to all runs of this source.");
    } else {
      setMappingNote(`Saving failed: ${await readErrorDetail(res)}`);
    }
    if (res.ok) {
      setLabelProposals([]);
      setVocabCheck(null);
      setRawProposal("");
      setLabelFieldGuessed(false);
    }
  };

  // How the label vocabulary is chosen: deterministic (inferred from the
  // imported dataset — aiLabels stays empty), manual (user types labels) or
  // LLM-assisted (proposals from the source sample, user accepts/eits).
  const [labelMode, setLabelMode] = useState<"deterministisch" | "manuell" | "llm">("deterministisch");
  // User prompts from the library (Data → Prompt Library, scope=user).
  const [userPrompts, setUserPrompts] = useState<Array<{ id: string; name: string; content: string }>>([]);
  const [labelProposals, setLabelProposals] = useState<Array<{ label: string; description?: string }>>([]);
  const [rawProposal, setRawProposal] = useState("");
  const [renderedSystem, setRenderedSystem] = useState("");
  const [selfConsistency, setSelfConsistency] = useState(false);
  // Ephemeral metadata of the last generate-examples call. The example
  // DOCUMENT itself lives in cfg.generatedExamples (single source of truth:
  // persisted, run-scoped, survives reloads) — genEx only carries what the
  // call returned beyond the document (system prompts, raw outputs, stats).
  const [genEx, setGenEx] = useState<{ count: number; system?: string; truncated?: boolean; perType?: Record<string, number>; rawCalls?: string } | null>(null);
  // Call metadata is per-run — drop it when switching runs (the document
  // itself follows cfg, which reloads per run).
  useEffect(() => {
    setGenEx(null);
  }, [runId]);
  const [genExMode, setGenExMode] = useState<"extract" | "generate">("extract");
  const [genExBusy, setGenExBusy] = useState(false);
  // One caller for the full run AND for regenerating a single example type:
  // single-type calls merge into the existing raw document (replace that
  // type's examples, dedupe by text) instead of overwriting everything.
  // P6: a JSON label vocabulary travels as a STRUCTURED field into the
  // system prompt (own section) instead of being stuffed into the user
  // prompt as "Additional instruction" (which contradicted the system
  // prompt's labels line). Free-text instructions still go as instruction.
  // Tolerant parsing: the stored prompt may hold the vocabulary more than
  // once (appended across runs) — only the first complete JSON value counts.
  const genExInstructionFields = (): { instruction: string; label_vocabulary?: unknown } => {
    const raw = cfg.labelPrompt.trim();
    if (!raw) return { instruction: "" };
    const firstJsonValue = (text: string): unknown => {
      const start = text.search(/[{[]/);
      if (start < 0) return undefined;
      let depth = 0;
      let inStr = false;
      let esc = false;
      for (let i = start; i < text.length; i++) {
        const c = text[i];
        if (inStr) {
          if (esc) esc = false;
          else if (c === "\\") esc = true;
          else if (c === '"') inStr = false;
          continue;
        }
        if (c === '"') inStr = true;
        else if (c === "{" || c === "[") depth++;
        else if (c === "}" || c === "]") {
          depth--;
          if (depth === 0) {
            try {
              return JSON.parse(text.slice(start, i + 1));
            } catch {
              return undefined;
            }
          }
        }
      }
      return undefined;
    };
    const parsed = firstJsonValue(raw) as { labels?: unknown } | unknown[] | undefined;
    const vocab = Array.isArray(parsed)
      ? parsed
      : parsed && typeof parsed === "object" && Array.isArray((parsed as { labels?: unknown }).labels)
        ? (parsed as { labels: unknown[] }).labels
        : undefined;
    if (vocab && vocab.length > 0) return { instruction: "", label_vocabulary: vocab };
    return { instruction: raw };
  };
  const callGenEx = async (types: string[]) => {
    if (!cfg.sourceId || !cfg.providerId || genExBusy) return;
    setGenExBusy(true);
    setError(null);
    try {
      const res = await fetch(`/api/imports/${cfg.sourceId}/generate-examples`, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({
          provider_id: cfg.providerId,
          target_component: cfg.targetComponent,
          multi_label: isMultiLabel(cfg),
          labels: cfg.aiLabels.split(",").map((s) => s.trim()).filter(Boolean),
          example_types: types,
          mode: genExMode,
          ...genExInstructionFields(),
          examples_per_label: cfg.examplesPerLabel || undefined,
          file_analysis: cfg.useFileAnalysis && cfg.fileAnalysis ? cfg.fileAnalysis : undefined,
        }),
      });
      if (!res.ok) throw new Error(await readErrorDetail(res));
      const data = await res.json();
      const pt: Record<string, number> =
        data.per_type && typeof data.per_type === "object"
          ? Object.fromEntries(Object.entries(data.per_type).map(([k, v]) => [k, Number(v)]))
          : {};
      if (data.truncated) setError("Some LLM output was truncated — complete examples were salvaged from it; please check the raw data below.");
      // The document has ONE home — cfg.generatedExamples (persisted via
      // updateAndPersist, run-scoped, survives reloads). Auto-save here so
      // Save & execute always imports the current document (F1/F2).
      const nextDoc = mergeGenExDocument(cfg.generatedExamples, data, types);
      updateAndPersist("generatedExamples", nextDoc);
      setGenEx({
        count: countGenExExamples(nextDoc),
        perType: types.length === 1 && genEx ? { ...genEx.perType, ...pt } : pt,
        system: typeof data.system === "string" ? data.system : "",
        truncated: Boolean(data.truncated) || Boolean(genEx?.truncated),
        rawCalls: typeof data.raw_calls === "string" ? data.raw_calls : "",
      });
      const ptStr = Object.entries(pt).map(([k, v]) => `${k}:${v}`).join(" ");
      const total = Object.values(pt).reduce((a, b) => a + b, 0);
      setActionNote(`Examples ${genExMode === "extract" ? "extracted" : "generated"}${types.length === 1 ? ` (type ${types[0]} only)` : ""}: ${total}${ptStr ? ` (${ptStr})` : ""}${Number(data.chunks) > 1 ? ` · ${data.chunks}${data.chunk_sampled ? ` of ${data.chunks_total}` : ""} chunks` : ""} — saved automatically; run Save & execute to import them as reviewable items.`);
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setGenExBusy(false);
    }
  };
  // Deterministic live preview of the EXACT prompts the generate-examples
  // calls will send (one system per type x chunk, one user per chunk) —
  // same server-side plan as the real call, no LLM involved (like 4.1/4.2).
  const genExPreview = usePromptPreview({
    endpoint: cfg.sourceId && cfg.providerId ? `/api/imports/${cfg.sourceId}/generate-examples/preview` : null,
    buildBody: () => ({
      provider_id: cfg.providerId,
      target_component: cfg.targetComponent,
      multi_label: isMultiLabel(cfg),
      labels: cfg.aiLabels.split(",").map((s) => s.trim()).filter(Boolean),
      example_types: cfg.exampleTypes,
      mode: genExMode,
      ...genExInstructionFields(),
      examples_per_label: cfg.examplesPerLabel || undefined,
      file_analysis: cfg.useFileAnalysis && cfg.fileAnalysis ? cfg.fileAnalysis : undefined,
    }),
    analyzeAlways: true,
    deps: [cfg.sourceId, cfg.providerId, cfg.targetComponent, cfg.targetMode, cfg.aiLabels, cfg.exampleTypes, genExMode, cfg.labelPrompt, cfg.examplesPerLabel, cfg.useFileAnalysis, cfg.fileAnalysis],
  });

  const [labelBusy, setLabelBusy] = useState(false);
  // Deterministischer Vokabular-Check: Ergebnis + Auswahl-Checkboxen.
  const [vocabCheck, setVocabCheck] = useState<VocabCheckResult | null>(null);
  const [vocabBusy, setVocabBusy] = useState(false);
  const [vocabApply, setVocabApply] = useState<{
    addMissing: Record<string, boolean>;
    dropUnknown: Record<string, boolean>;
    /** proposed label -> target file label, or null = drop */
    mapping: Record<string, string | null>;
  } | null>(null);
  const [vocabMapBusy, setVocabMapBusy] = useState(false);
  // The suggestions call is chat turn 1/2 of the label chat: seed = prompt +
  // raw answer, so the chat keeps the same conversation going afterwards.
  const [labelChatSeed, setLabelChatSeed] = useState<{
    n: number; userText: string; assistantText: string;
  } | null>(null);

  // --- Run-bound artifacts: 4.1 field maps + 4.2 label suggestion sets -------
  type FieldMapEntry = { name: string; data: ReturnType<typeof mappingToShape>; updated_at: string };
  type SuggestionSetEntry = { name: string; data: { labels: Array<{ label: string; description?: string }> }; updated_at: string };
  const [fieldMaps, setFieldMaps] = useState<FieldMapEntry[]>([]);
  const [suggestionSets, setSuggestionSets] = useState<SuggestionSetEntry[]>([]);
  const [selectedFieldMap, setSelectedFieldMap] = useState("");
  const [selectedSuggestionSet, setSelectedSuggestionSet] = useState("");
  const [fieldMapName, setFieldMapName] = useState("");
  const [suggestionSetName, setSuggestionSetName] = useState("");
  const [editingSet, setEditingSet] = useState<{ name: string; labels: Array<{ label: string; description?: string }> } | null>(null);

  const loadRunArtifacts = useCallback(() => {
    if (!runId) {
      setFieldMaps([]);
      setSuggestionSets([]);
      return;
    }
    fetch(`/api/data-runs/${runId}/field-maps`)
      .then((r) => (r.ok ? r.json() : { items: [] }))
      .then((d: { items?: FieldMapEntry[] }) => setFieldMaps(Array.isArray(d.items) ? d.items : []))
      .catch(() => {});
    fetch(`/api/data-runs/${runId}/label-suggestions`)
      .then((r) => (r.ok ? r.json() : { items: [] }))
      .then((d: { items?: SuggestionSetEntry[] }) => setSuggestionSets(Array.isArray(d.items) ? d.items : []))
      .catch(() => {});
  }, [runId]);
  useEffect(() => {
    loadRunArtifacts();
  }, [loadRunArtifacts]);

  const saveFieldMap = async (name: string) => {
    if (!runId || !name.trim() || !mapping.text.trim()) return;
    const res = await fetch(`/api/data-runs/${runId}/field-maps/${encodeURIComponent(name.trim())}`, {
      method: "PUT",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify(mappingToShape(mapping)),
    });
    if (res.ok) {
      setMappingNote(`Field map "${name.trim()}" saved to this run.`);
    } else {
      setMappingNote(`Saving failed: ${await readErrorDetail(res)}`);
    }
    if (res.ok) {
      setSelectedFieldMap(name.trim());
      loadRunArtifacts();
    }
  };
  const loadFieldMap = (name: string) => {
    if (name === "__source_default__") {
      // The per-source default mapping (data/mappings/<source-id>.json) — the
      // same mapping that auto-loads when a source is selected.
      loadMapping(cfg.sourceId);
      setSelectedFieldMap(name);
      setMappingNote("Source default mapping loaded (data/mappings/<source-id>.json).");
      return;
    }
    const entry = fieldMaps.find((m) => m.name === name);
    if (!entry) return;
    setMapping(shapeToMapping(entry.data));
    setSelectedFieldMap(name);
    setMappingNote(`Field map "${name}" loaded — 4.2 Label Strategy and the run import use it.`);
  };
  const deleteFieldMap = async (name: string) => {
    if (!runId || !name) return;
    const res = await fetch(`/api/data-runs/${runId}/field-maps/${encodeURIComponent(name)}`, { method: "DELETE" }).catch(() => null);
    if (!res || !res.ok) {
      setError(`Deleting field map "${name}" failed: ${res ? await readErrorDetail(res) : "network error"}`);
      return;
    }
    if (selectedFieldMap === name) setSelectedFieldMap("");
    loadRunArtifacts();
  };
  const saveSuggestionSet = async (name: string, labels = labelProposals) => {
    if (!runId || !name.trim() || labels.length === 0) return;
    const res = await fetch(`/api/data-runs/${runId}/label-suggestions/${encodeURIComponent(name.trim())}`, {
      method: "PUT",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ labels }),
    });
    if (res.ok) {
      setActionNote(`Suggestion set "${name.trim()}" saved to this run.`);
    } else {
      setActionNote(`Saving failed: ${await readErrorDetail(res)}`);
    }
    if (res.ok) {
      setSelectedSuggestionSet(name.trim());
      loadRunArtifacts();
    }
  };
  const loadSuggestionSet = (name: string) => {
    const entry = suggestionSets.find((s) => s.name === name);
    if (!entry) return;
    const labels = Array.isArray(entry.data?.labels) ? entry.data.labels : [];
    setLabelProposals(labels);
    setSelectedSuggestionSet(name);
    setEditingSet({ name, labels: labels.map((l) => ({ ...l })) });
    updateAndPersist("aiLabels", labels.map((l) => l.label).join(", "));
  };
  const deleteSuggestionSet = async (name: string) => {
    if (!runId || !name) return;
    const res = await fetch(`/api/data-runs/${runId}/label-suggestions/${encodeURIComponent(name)}`, { method: "DELETE" }).catch(() => null);
    if (!res || !res.ok) {
      setError(`Deleting suggestion set "${name}" failed: ${res ? await readErrorDetail(res) : "network error"}`);
      return;
    }
    if (selectedSuggestionSet === name) {
      setSelectedSuggestionSet("");
      setEditingSet(null);
    }
    loadRunArtifacts();
  };

  // One body builder for the real call AND the live preview — they can never
  // drift apart. useFieldMappingInLabels (4.2 checkbox) gates the 4.1 roles.
  const suggestBody = () => ({
    user_prompt: cfg.labelPrompt,
    provider_id: cfg.providerId,
    self_consistency: selfConsistency,
    use_mapping: cfg.useFieldMapping && cfg.useFieldMappingInLabels,
    chunk_mode: cfg.labelChunkMode,
    chunk_tokens: cfg.labelChunkTokens,
    chunk_max_calls: cfg.labelChunkMaxCalls,
    sample_char_budget: cfg.labelSampleChars,
    file_analysis: cfg.useFileAnalysis && cfg.fileAnalysis ? cfg.fileAnalysis : undefined,
    context: {
      run_id: runId ?? "",
      target_component: cfg.targetComponent,
      label_field: cfg.useFieldMapping && cfg.useFieldMappingInLabels ? mapping.label || "" : "",
      text_field: cfg.useFieldMapping && cfg.useFieldMappingInLabels ? mapping.text || "" : "",
      reference_fields: cfg.useFieldMapping && cfg.useFieldMappingInLabels
        ? mapping.referenceFields.split(",").map((s) => s.trim()).filter(Boolean)
        : [],
      // Effective mode: single_label when the target is not textcat — only
      // this way the LLM understands the same state as the annotator.
      target_mode: isMultiLabel(cfg) ? "multi_label" : "single_label",
      example_types: cfg.exampleTypes,
    },
  });

  // Live prompt preview (4.2): shared hook — renders the exact suggest-labels
  // prompt via the preview endpoint WITHOUT calling the model; edits become
  // overrides sent with the real call.
  const labelPreview = usePromptPreview({
    endpoint: cfg.sourceId && labelMode === "llm" ? `/api/imports/${cfg.sourceId}/suggest-labels/preview` : null,
    buildBody: suggestBody,
    analyzeAlways: true,
    deps: [cfg.sourceId, cfg.providerId, cfg.labelPrompt, cfg.targetComponent, cfg.targetMode, cfg.exampleTypes, cfg.useFieldMappingInLabels, cfg.useFieldMapping, cfg.useFileAnalysis, cfg.fileAnalysis, mapping.text, mapping.label, mapping.referenceFields, labelMode, runId, cfg.labelChunkMode, cfg.labelChunkTokens, cfg.labelChunkMaxCalls, cfg.labelSampleChars, selfConsistency],
  });

  const fetchLabelProposals = async () => {
    if (!cfg.sourceId || !cfg.providerId) return;
    setLabelBusy(true);
    setError(null);
    try {
      const res = await fetch(`/api/imports/${cfg.sourceId}/suggest-labels`, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({
          ...suggestBody(),
          ...(labelPreview.override
            ? { system_override: labelPreview.override.system, user_override: labelPreview.override.user }
            : {}),
        }),
      });
      if (!res.ok) {
        throw new Error(await readErrorDetail(res));
      }
      const data = await res.json();
      setLabelFieldGuessed(Boolean(data.label_field_guessed));
      setLabelProposals(Array.isArray(data.labels) ? data.labels : []);
      setRawProposal(typeof data.raw === "string" ? data.raw : "");
      setRenderedSystem(typeof data.system === "string" ? data.system : "");
      // Seed the label chat with this call as turns 1/2 so further messages
      // continue the same conversation.
      setLabelChatSeed((prev) => ({
        n: (prev?.n ?? 0) + 1,
        userText: [
          "[Label-Analyse-Call]",
          `Ziel: ${cfg.targetComponent || "(offen)"} (${cfg.targetMode || "?"}) · Example types: ${cfg.exampleTypes.join(", ")}`,
          `Multi-Label: ${isMultiLabel(cfg) ? "active (textcat)" : "inactive (textcat only)"}`,
          `Label vocabulary: ${cfg.aiLabels.trim() || "(empty)"}`,
          `User prompt: ${cfg.labelPrompt.trim() || "(no additional prompt — sample + context only)"}`,
        ].join("\n"),
        assistantText: typeof data.raw === "string" ? data.raw : JSON.stringify(data.labels ?? []),
      }));
      const chunkInfo = Number(data.chunks_total) > 1
        ? ` · ${data.calls_made ?? data.calls} calls over ${data.chunks_total} chunks${data.chunks_sampled ? " (spread-capped)" : ""}${Number(data.chunks_failed) > 0 ? ` · ${data.chunks_failed} failed` : ""}`
        : "";
      const usageInfo = data.usage && typeof data.usage === "object"
        ? ` · usage: ${Number(data.usage.prompt_tokens ?? 0).toLocaleString()} prompt + ${Number(data.usage.completion_tokens ?? 0).toLocaleString()} completion tokens over ${data.usage.calls ?? 0} call(s)`
        : "";
      setActionNote(`Label suggestions loaded (${data.labels?.length ?? 0} proposal(s), ${data.sampled_rows ?? 0} sample rows)${chunkInfo}${usageInfo}`);
      // Auto-check: validate suggestions against the source vocabulary immediately.
      void runVocabCheck((Array.isArray(data.labels) ? data.labels : []).map((p: { label: string }) => p.label));
    } catch (e) {
      setError(`Label suggestions failed: ${e instanceof Error ? e.message : String(e)}`);
    } finally {
      setLabelBusy(false);
    }
  };

  const acceptLabelProposals = () => {
    const accepted = labelProposals.map((p) => p.label).filter(Boolean);
    if (accepted.length) updateAndPersist("aiLabels", accepted.join(", "));
  };

  /** Deterministic check: suggestions against the source vocabulary. */
  const runVocabCheck = async (labels: string[]) => {
    if (!cfg.sourceId || vocabBusy) return;
    setVocabBusy(true);
    try {
      const res = await fetch(`/api/sources/${cfg.sourceId}/check-vocabulary`, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ labels }),
      });
      if (!res.ok) throw new Error(await readErrorDetail(res));
      const data: VocabCheckResult = await res.json();
      setVocabCheck(data);
      // Checkboxes: missing preselected (accept); unknown default: drop.
      setVocabApply({
        addMissing: Object.fromEntries(data.missing_from_suggestions.map((l) => [l, true])),
        dropUnknown: Object.fromEntries(data.unknown_in_suggestions.map((l) => [l, true])),
        mapping: Object.fromEntries(data.unknown_in_suggestions.map((l) => [l, null])),
      });
    } catch {
      setVocabCheck(null);
      setVocabApply(null);
    } finally {
      setVocabBusy(false);
    }
  };

  /** Applies the checked diff actions to the label field AND to the visible proposal list. */
  const applyVocabActions = async () => {
    if (!vocabApply || !vocabCheck) return;
    const current = cfg.aiLabels.split(",").map((s) => s.trim()).filter(Boolean);
    const add: string[] = [];
    for (const [label, on] of Object.entries(vocabApply.addMissing)) {
      if (on && !current.includes(label)) add.push(label);
    }
    let next = [...current, ...add];
    // LLM/manual mapping: proposed -> file label (or null = drop)
    for (const [proposed, target] of Object.entries(vocabApply.mapping)) {
      if (target && !target.startsWith("new:")) next = next.map((l) => (l === proposed ? target : l));
    }
    next = next.filter(
      (l) => !vocabApply.dropUnknown[l] && vocabApply.mapping[l] !== null,
    );
    updateAndPersist("aiLabels", [...new Set(next)].join(", "));
    // visible proposals: drop unknowns, apply mapping, append missing
    let proposals = labelProposals.filter(
      (p) => !vocabApply.dropUnknown[p.label] && vocabApply.mapping[p.label] !== null,
    );
    proposals = proposals.map((p) => {
      const t = vocabApply.mapping[p.label];
      return t && !t.startsWith("new:") ? { ...p, label: t } : p;
    });
    const existing = new Set(proposals.map((p) => p.label));
    for (const [label, on] of Object.entries(vocabApply.addMissing)) {
      if (on && !existing.has(label)) proposals.push({ label, description: "" });
    }
    setLabelProposals(proposals);
    // Refresh the diff badge against the applied label set.
    try {
      await runVocabCheck([...new Set([...next, ...proposals.map((p) => p.label)])]);
    } catch { /* badge refresh is best-effort */ }
    const nAdd = Object.values(vocabApply.addMissing).filter(Boolean).length;
    const nMap = Object.values(vocabApply.mapping).filter((t) => !!t).length;
    const nDrop = Object.values(vocabApply.mapping).filter((t) => t === null).length;
    setActionNote(
      `Vocabulary applied: ${nAdd} added, ${nMap} mapped, ${nDrop} dropped`,
    );
  };

  /** LLM mapping: the model maps proposals onto the file vocabulary. */
  const llmMapVocab = async () => {
    if (!vocabCheck || vocabMapBusy) return;
    setVocabMapBusy(true);
    try {
      const res = await fetch(`/api/imports/${cfg.sourceId}/map-labels`, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({
          provider_id: cfg.providerId,
          suggestions: labelProposals.map((p) => p.label),
          vocabulary: vocabCheck.vocabulary,
        }),
      });
      if (!res.ok) throw new Error(await readErrorDetail(res));
      const data = await res.json();
      const mapping: Record<string, string | null> = {};
      for (const m of Array.isArray(data.mapping) ? data.mapping : []) {
        if (m && typeof m.proposed === "string") {
          mapping[m.proposed] = m.action === "map" && typeof m.target === "string" ? m.target : null;
        }
      }
      setVocabApply((prev) =>
        prev
          ? {
              ...prev,
              mapping: { ...prev.mapping, ...mapping },
              dropUnknown: Object.fromEntries(
                Object.keys(mapping).map((k) => [k, mapping[k] === null]),
              ),
            }
          : prev,
      );
      setActionNote("LLM mapping loaded — review the assignments, then apply.");
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setVocabMapBusy(false);
    }
  };

  /** Update raw data: the LLM rewrites the raw proposal based on your selection. */
  const updateProposals = async () => {
    if (!vocabApply || !vocabCheck || vocabMapBusy) return;
    setVocabMapBusy(true);
    try {
      const addMissing = Object.entries(vocabApply.addMissing)
        .filter(([, on]) => on)
        .map(([l]) => l);
      const res = await fetch(`/api/imports/${cfg.sourceId}/update-proposals`, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({
          provider_id: cfg.providerId,
          raw: rawProposal,
          mapping: vocabApply.mapping,
          add_missing: addMissing,
          vocabulary: vocabCheck.vocabulary,
        }),
      });
      if (!res.ok) throw new Error(await readErrorDetail(res));
      const data = await res.json();
      if (typeof data.raw === "string") setRawProposal(data.raw);
      const labels = (Array.isArray(data.labels) ? data.labels : []).map((p: { label: string }) => p.label);
      setLabelProposals(Array.isArray(data.labels) ? data.labels : []);
      await runVocabCheck(labels);
      // Feed the updated raw proposal into the label chat log as a new turn.
      setLabelChatSeed((prev) => ({
        n: (prev?.n ?? 0) + 1,
        userText: [
          "[Update-Proposals-Call]",
          `Mapping applied: ${JSON.stringify(vocabApply.mapping)}`,
          `Missing added: ${addMissing.join(", ") || "—"}`,
        ].join("\n"),
        assistantText: typeof data.raw === "string" ? data.raw : "",
      }));
      setActionNote(`Raw data updated (${labels.length} labels after selection)`);
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setVocabMapBusy(false);
    }
  };

  /** Push an (edited) chat reply back into the panel's fixed artifacts. */
  const refineFromChat = (text: string) => {
    setRawProposal(text);
    try {
      const start = text.indexOf("{");
      const end = text.lastIndexOf("}");
      if (start >= 0 && end > start) {
        const parsed = JSON.parse(text.slice(start, end + 1)) as {
          labels?: Array<{ label?: unknown; description?: unknown }>;
        };
        if (Array.isArray(parsed.labels)) {
          setLabelProposals(
            parsed.labels
              .filter((l) => l && typeof l.label === "string" && l.label.trim())
              .map((l) => ({
                label: String(l.label).trim(),
                ...(typeof l.description === "string" && l.description.trim()
                  ? { description: l.description.trim() }
                  : {}),
              })),
          );
        }
      }
    } catch {
      /* no JSON in reply — keep raw only, suggestions unchanged */
    }
    setActionNote("Raw proposal adopted from the label chat.");
  };


  /** Plain-text rendering of the stored run results (same as the log window). */
  const logText = (): string => {
    const lines: string[] = [`Run ${detail?.name ?? runId} — Status: ${detail?.status ?? "?"}`];
    if (detail?.results && typeof detail.results === "object") {
      for (const [key, value] of Object.entries(detail.results)) {
        lines.push(`${key} ${JSON.stringify(value)}`);
      }
    }
    return lines.join("\n");
  };

  /** Copy the rendered log text. */
  const copyLog = async () => {
    await navigator.clipboard.writeText(logText());
    setActionNote("Log copied to clipboard.");
  };

  /** Split + export bundle: assign the stratified train/dev split over the
   *  approved items, then write the export folder (training files, inputs,
   *  config, logs, README) and show its path. */
  const [bundlePath, setBundlePath] = useState("");
  const [splitBusy, setSplitBusy] = useState(false);
  /** Run dashboard collapsed/expanded (default: expanded). */
  const [dashOpen, setDashOpen] = useState(true);
  const bundleResult = (detail?.results?.export_bundle ?? null) as
    | { folder_path?: string; train?: number; dev?: number }
    | null;

  /** Open the export bundle folder in the OS file manager. */
  const revealBundle = async () => {
    if (!bundleResult?.folder_path) return;
    try {
      await fetch("/api/system/reveal", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ path: bundleResult.folder_path }),
      });
      setActionNote(`Bundle folder: ${bundleResult.folder_path}`);
    } catch {
      setActionNote("Bundle folder could not be opened.");
    }
  };
  const runSplitBundle = async (devRatio: number) => {
    if (!detail?.id) return;
    setSplitBusy(true);
    try {
      const res = await fetch(`/api/data-runs/${detail.id}/export-bundle`, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ dev_ratio: devRatio, version: detail.version ?? 1 }),
      });
      if (!res.ok) throw new Error(`export bundle failed: ${await readErrorDetail(res)}`);
      const out = (await res.json()) as {
        folder_path?: string;
        train?: number;
        dev?: number;
        docbin?: string;
      };
      setBundlePath(out.folder_path ?? "");
      setActionNote(
        `Export bundle created: ${out.train ?? 0} train / ${out.dev ?? 0} dev — ${out.docbin ?? ""}`,
      );
      await refresh();
    } catch (err) {
      setActionNote(`Export bundle failed: ${err instanceof Error ? err.message : err}`);
    } finally {
      setSplitBusy(false);
    }
  };

  /** Persist a new run version (PUT; minimum 1). */
  const saveRunVersion = async (value: number) => {
    if (!detail) return;
    const v = Math.max(1, Math.round(value));
    try {
      await api.updateDataRun(detail.id, { version: v });
      await refresh();
    } catch (err) {
      setActionNote(`Version could not be saved: ${err instanceof Error ? err.message : err}`);
    }
  };

  /** Save the log server-side and open its folder in the file manager. */
  const revealLogFile = async () => {
    if (!detail) return;
    try {
      const res = await fetch(`/api/data-runs/${detail.id}/log-file`);
      const data = (await res.json()) as { path: string };
      await fetch("/api/system/reveal", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ path: data.path }),
      });
      setActionNote(`Log file: ${data.path}`);
    } catch {
      setActionNote("Log file could not be created/opened.");
    }
  };

  /** Copy the server-side log file's path. */
  const copyLogPath = async () => {
    if (!detail) return;
    try {
      const res = await fetch(`/api/data-runs/${detail.id}/log-file`);
      const data = (await res.json()) as { path: string };
      await navigator.clipboard.writeText(data.path);
      setActionNote(`Path copied: ${data.path}`);
    } catch {
      setActionNote("Pfad konnte nicht ermittelt werden.");
    }
  };

  // Items of the run's dataset (curation view + status counts).
  const [runItems, setRunItems] = useState<Array<{
    id: string; text?: string | null; subject?: string | null;
    predicate?: string | null; object?: string | null;
    label: string; status: string; source: string; labels?: string[];
  }>>([]);
  useEffect(() => {
    if (!detail?.dataset_id) return;
    fetch(`/api/datasets/${detail.dataset_id}/items`)
      .then((r) => r.json())
      .then((rows: Array<{ id: string; text?: string; subject?: string; predicate?: string; object?: string; label: string; status: string; source: string; labels?: string[] }>) => setRunItems(rows))
      .catch((e) => setError(`Loading the dataset items failed: ${e instanceof Error ? e.message : String(e)}`));
  }, [detail?.dataset_id, detail?.updated_at, detail?.status]);

  // Installed spaCy (via /api/assistant/spacy-status) plus the min-version
  // table from the schema catalog — basis for the probe warning in step 3.
  const [spacyVersion, setSpacyVersion] = useState<string | null>(null);
  const [minVersions, setMinVersions] = useState<Record<string, string>>({});

  useEffect(() => {
    fetch("/api/spacy-schemas")
      .then((r) => r.json())
      .then((d) => {
        const map: Record<string, string> = {};
        for (const m of d?.min_versions ?? []) map[m.architecture] = m.min_spacy;
        setMinVersions(map);
      })
      .catch(() => {});
    fetch("/api/assistant/spacy-status")
      .then((r) => r.json())
      .then((d) => setSpacyVersion(d?.spacy_version ?? null))
      .catch(() => setSpacyVersion(null));
  }, []);

  /** Compare two dotted version strings; negative when a < b. */
  const versionCmp = (a: string, b: string): number => {
    const pa = a.split(".").map(Number);
    const pb = b.split(".").map(Number);
    for (let i = 0; i < Math.max(pa.length, pb.length); i++) {
      const va = pa[i] ?? 0;
      const vb = pb[i] ?? 0;
      if (va !== vb) return va < vb ? -1 : 1;
    }
    return 0;
  };

  /** Probe warning for the selected architecture, "" when none applies. */
  const archWarning = ((): string => {
    if (!cfg.targetArchitecture || !cfg.targetComponent) return "";
    const min = minVersions[cfg.targetArchitecture];
    if (!min) return "";
    if (spacyVersion === null) {
      return `spaCy environment not reachable — architecture ${cfg.targetArchitecture} requires spaCy >= ${min}.`;
    }
    return versionCmp(spacyVersion, min) < 0
      ? `The installed spaCy version ${spacyVersion} is older than ${min} — ${cfg.targetArchitecture} is probably unavailable in this environment.`
      : "";
  })();
  const copyArtifactPath = async (datasetId: string, head: string) => {
    // Resolve an artifact path server-side, then copy it to the clipboard.
    try {
      const res = await fetch(`/api/datasets/${datasetId}/export/${head}/path`);
      const data = (await res.json()) as { path: string };
      await navigator.clipboard.writeText(data.path);
      setActionNote(`Path copied: ${data.path}`);
    } catch {
      setActionNote("Pfad konnte nicht ermittelt werden.");
    }
  };

  /** Ask the server to show the artifact folder in the OS file manager. */
  const revealArtifact = async (datasetId: string, head: string) => {
    try {
      const res = await fetch(`/api/datasets/${datasetId}/export/${head}/path`);
      const data = (await res.json()) as { path: string };
      await fetch("/api/system/reveal", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ path: data.path }),
      });
    } catch {
      setActionNote("Could not open the folder.");
    }
  };

  const refresh = useCallback(async () => {
    try {
      const [r, s] = await Promise.all([api.listDataRuns(), api.listDataSessions()]);
      setRuns(r);
      setSessions(s);
      setError(null);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    }
  }, []);

  useEffect(() => {
    void refresh();
    api.listSources().then(setSources).catch(() => {});
    api.listProviders().then((d) => {
      setProviders((d.providers ?? []) as never);
      if (d.defaults) setProviderDefaults({ num_ctx: d.defaults.num_ctx });
    }).catch(() => {});
  }, [refresh]);

  // Step configs boot from the run's stages; when a run is selected AND the
  // config files know nothing yet, the run becomes the initial template. Any
  // section change (inputs below) then auto-saves into <config>/<step>.json
  // and back into the run stages — two-way, no manual re-entry.
  const stepLoadTimer = useRef<number | null>(null);

  useEffect(() => {
    let cancelled = false;
    (async () => {
      try {
        const [input, prep, outs, proc, cur] = await Promise.all([
          api.getStepConfig("input"), api.getStepConfig("preprocessing"),
          api.getStepConfig("output_settings"), api.getStepConfig("processing"),
          api.getStepConfig("curation"),
        ]);
        if (cancelled) return;
        const merged: RunConfig = { ...DEFAULT_CONFIG };
        const fileDefaults = {
          ...(input ?? {}),
          ...(outs ?? {}),
          ...(proc ?? {}),
          ...(cur ?? {}),
          ...((prep as Record<string, unknown>) ?? {}),
        } as Record<string, unknown>;
        if (fileDefaults.source_id) merged.sourceId = String(fileDefaults.source_id);
        if (fileDefaults.useChunk !== undefined) merged.useChunk = Boolean(fileDefaults.useChunk);
        if (fileDefaults.strategy) merged.chunkStrategy = String(fileDefaults.strategy);
        if (fileDefaults.max_chars !== undefined) merged.chunkMaxChars = Number(fileDefaults.max_chars);
        if (fileDefaults.overlap !== undefined) merged.chunkOverlap = Number(fileDefaults.overlap);
        if (fileDefaults.label) merged.chunkLabel = String(fileDefaults.label);
        if (fileDefaults.normalize_whitespace !== undefined) merged.ppWhitespace = Boolean(fileDefaults.normalize_whitespace);
        if (fileDefaults.normalize_unicode !== undefined) merged.ppUnicode = Boolean(fileDefaults.normalize_unicode);
        if (fileDefaults.strip_markup !== undefined) merged.ppStripMarkup = Boolean(fileDefaults.strip_markup);
        if (fileDefaults.lowercase !== undefined) merged.ppLowercase = Boolean(fileDefaults.lowercase);
        if (fileDefaults.redact_pii !== undefined) merged.ppRedactPii = Boolean(fileDefaults.redact_pii);
        if (fileDefaults.dedup !== undefined) merged.ppDedup = Boolean(fileDefaults.dedup);
        if (fileDefaults.min_len !== undefined) merged.ppMinLen = Number(fileDefaults.min_len);
        if (fileDefaults.max_len !== undefined) merged.ppMaxLen = Number(fileDefaults.max_len);
        if (Array.isArray(fileDefaults.example_types) && (fileDefaults.example_types as string[]).length) {
          merged.exampleTypes = fileDefaults.example_types as string[];
        }
        if (fileDefaults.provider_id) merged.providerId = String(fileDefaults.provider_id);
        if (fileDefaults.instruction) merged.instruction = String(fileDefaults.instruction);
        if (fileDefaults.labels) merged.aiLabels = Array.isArray(fileDefaults.labels) ? (fileDefaults.labels as string[]).join(", ") : String(fileDefaults.labels);
        if (fileDefaults.limit !== undefined) merged.aiLimit = Number(fileDefaults.limit);
        if (fileDefaults.batch_size !== undefined) merged.aiBatchSize = Number(fileDefaults.batch_size);
        if (fileDefaults.model) merged.modelOverride = String(fileDefaults.model);
        if (fileDefaults.modelOverride) merged.modelOverride = String(fileDefaults.modelOverride);
        if (fileDefaults.review_required !== undefined) merged.reviewRequired = Boolean(fileDefaults.review_required);
        if (fileDefaults.review_per_type !== undefined) merged.reviewPerType = Boolean(fileDefaults.review_per_type);
        if (fileDefaults.use_file_analysis !== undefined) merged.useFileAnalysis = Boolean(fileDefaults.use_file_analysis);
        if (fileDefaults.use_field_mapping_in_labels !== undefined) merged.useFieldMappingInLabels = Boolean(fileDefaults.use_field_mapping_in_labels);
        if (fileDefaults.use_field_mapping !== undefined) merged.useFieldMapping = Boolean(fileDefaults.use_field_mapping);
        if (fileDefaults.chunk_mode !== undefined) merged.labelChunkMode = String(fileDefaults.chunk_mode);
        if (fileDefaults.chunk_tokens !== undefined) merged.labelChunkTokens = Number(fileDefaults.chunk_tokens);
        if (fileDefaults.chunk_max_calls !== undefined) merged.labelChunkMaxCalls = Number(fileDefaults.chunk_max_calls);
        if (fileDefaults.sample_char_budget !== undefined) merged.labelSampleChars = Number(fileDefaults.sample_char_budget);
        if (fileDefaults.examples_per_label !== undefined) merged.examplesPerLabel = Number(fileDefaults.examples_per_label);
        if (fileDefaults.generated_examples) merged.generatedExamples = String(fileDefaults.generated_examples);
        if (fileDefaults.file_analysis) merged.fileAnalysis = String(fileDefaults.file_analysis);
        if (!detail || !Array.isArray(detail.stages)) {
          setCfg(merged);
        } else {
          setCfg({ ...merged, ...configFromStages(detail.stages) });
        }
      } catch {
        if (!detail || !Array.isArray(detail.stages)) setCfg(DEFAULT_CONFIG);
        else setCfg(configFromStages(detail.stages));
      }
    })();
    return () => {
      cancelled = true;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [detail?.id]);

  // Auto-save: whenever the user edits a section, the belonging step config
  // file is PUT with the snake_case version of those fields (the UI never
  // blocks on this — it just writes through).
  const persistStep = useCallback((step: string, payload: Record<string, unknown>) => {
    if (stepLoadTimer.current) window.clearTimeout(stepLoadTimer.current);
    stepLoadTimer.current = window.setTimeout(async () => {
      try {
        // Merge instead of replace: keys this section does not model (hand
        // edits, schema-suggested extras) survive a section save (plan DoD 6).
        const stored = await fetch(`/api/config/${encodeURIComponent(step)}`)
          .then((r) => r.json())
          .catch(() => ({} as Record<string, unknown>));
        await api.putStepConfig(step, { ...(stored ?? {}), ...payload });
        // Notify open live-config views to refetch now (instead of guessing
        // a delay — the PUT must land before the view re-reads the file).
        window.dispatchEvent(new CustomEvent("coach:step-config-saved", { detail: { step } }));
      } catch {
        /* keep — the section inputs stay authoritative for their keys */
      }
    }, 400);
  }, []);

  const updateAndPersist = <K extends keyof RunConfig>(key: K, value: RunConfig[K]) => {
    set(key, value);
    const mapping: Partial<Record<keyof RunConfig, string>> = {
      sourceId: "input",
      useChunk: "preprocessing",
      chunkStrategy: "preprocessing",
      chunkMaxChars: "preprocessing",
      chunkOverlap: "preprocessing",
      chunkLabel: "preprocessing",
      ppWhitespace: "preprocessing",
      ppUnicode: "preprocessing",
      ppStripMarkup: "preprocessing",
      ppLowercase: "preprocessing",
      ppRedactPii: "preprocessing",
      ppDedup: "preprocessing",
      ppMinLen: "preprocessing",
      ppMaxLen: "preprocessing",
      exampleTypes: "output_settings",
      providerId: "processing",
      instruction: "processing",
      aiLabels: "processing",
      labelPrompt: "processing",
      strictLabels: "processing",
      aiLimit: "processing",
      aiBatchSize: "processing",
      modelOverride: "processing",
      reviewRequired: "curation",
      reviewPerType: "curation",
      generatedExamples: "curation",
      fileAnalysis: "processing",
      useFileAnalysis: "processing",
      examplesPerLabel: "output_settings",
      useFieldMappingInLabels: "processing",
      useFieldMapping: "processing",
      labelChunkMode: "processing",
      labelChunkTokens: "processing",
      labelChunkMaxCalls: "processing",
      labelSampleChars: "processing",
      targetComponent: "output_settings",
      targetMode: "output_settings",
      targetArchitecture: "output_settings",
    };
    const step = mapping[key];
    if (!step) return;
    const snake: Record<string, unknown> = {};
    if (key === "sourceId") snake.source_id = value;
    if (key === "useChunk") snake.useChunk = value;
    if (key === "chunkStrategy") snake.strategy = value;
    if (key === "chunkMaxChars") snake.max_chars = value;
    if (key === "chunkOverlap") snake.overlap = value;
    if (key === "chunkLabel") snake.label = value;
    if (key === "exampleTypes") snake.example_types = value;
    if (key === "providerId") snake.provider_id = value;
    if (key === "instruction") snake.instruction = value;
    if (key === "aiLabels") snake.labels = value;
    if (key === "labelPrompt") snake.label_analysis_prompt = value;
    if (key === "strictLabels") snake.strict_labels = value;
    if (key === "aiLimit") snake.limit = value;
    if (key === "aiBatchSize") snake.batch_size = value;
    if (key === "modelOverride") snake.model = value;
    if (key === "reviewRequired") snake.review_required = value;
    if (key === "reviewPerType") snake.review_per_type = value;
    if (key === "generatedExamples") snake.generated_examples = value;
    if (key === "fileAnalysis") snake.file_analysis = value;
    if (key === "useFileAnalysis") snake.use_file_analysis = value;
    if (key === "useFieldMappingInLabels") snake.use_field_mapping_in_labels = value;
    if (key === "useFieldMapping") snake.use_field_mapping = value;
    if (key === "labelChunkMode") snake.chunk_mode = value;
    if (key === "labelChunkTokens") snake.chunk_tokens = value;
    if (key === "labelChunkMaxCalls") snake.chunk_max_calls = value;
    if (key === "labelSampleChars") snake.sample_char_budget = value;
    if (key === "examplesPerLabel") snake.examples_per_label = value;
    if (key === "targetComponent" || key === "targetMode" || key === "targetArchitecture") {
      snake.target_schema = {
        component: key === "targetComponent" ? value : cfgRef.current.targetComponent,
        options: { mode: key === "targetMode" ? value : cfgRef.current.targetMode },
        architecture:
          key === "targetArchitecture" ? value : cfgRef.current.targetArchitecture || undefined,
      };
    }
    if (
      key === "useChunk" || key === "chunkStrategy" ||
      key === "ppWhitespace" || key === "ppUnicode" || key === "ppStripMarkup" ||
      key === "ppLowercase" || key === "ppRedactPii" || key === "ppDedup" ||
      key === "ppMinLen" || key === "ppMaxLen"
    ) {
      const c = cfgRef.current;
      persistStep("preprocessing", {
        useChunk: c.useChunk,
        strategy: c.chunkStrategy,
        normalize_whitespace: c.ppWhitespace,
        normalize_unicode: c.ppUnicode,
        strip_markup: c.ppStripMarkup,
        lowercase: c.ppLowercase,
        redact_pii: c.ppRedactPii,
        dedup: c.ppDedup,
        min_len: c.ppMinLen,
        max_len: c.ppMaxLen,
      });
    } else if (step) {
      persistStep(step, snake);
    }
  };

  const runArtifacts = (run: DataRun): Array<{ head: string; rows: number }> => {
    const out: Array<{ head: string; rows: number }> = [];
    for (const [key, value] of Object.entries(run.results ?? {})) {
      if (!key.includes("export")) continue;
      const v = value as { heads?: Array<{ head: string; rows: number }> };
      for (const h of v.heads ?? []) out.push({ head: h.head, rows: h.rows });
    }
    return out;
  };

  const createRun = async () => {
    if (!newRunName.trim()) return;
    setBusy(true);
    try {
      const run = await api.createDataRun(newRunName.trim(), newRunSession || undefined, []);
      setNewRunName("");
      await refresh();
      navigate(`/training-data/runs/${run.id}`);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  /** Duplicate a run (same stages, new name); the copy picks its own target
   * schema in step 3 — that is the "Variante A" reuse path. */
  const duplicateRun = async (id: string) => {
    try {
      const source = await api.getDataRun(id);
      const copy = await api.createDataRun(
        `${source.name} (Kopie)`,
        source.session_id ?? undefined,
        Array.isArray(source.stages) ? JSON.parse(JSON.stringify(source.stages)) : [],
      );
      navigate(`/training-data/runs/${copy.id}`);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    }
  };

  const executeRun = async (id: string) => {
    setBusy(true);
    setResult(null);
    try {
      const run = await api.executeDataRun(id);
      const entries = Object.entries(run.results ?? {}).filter(([k]) => k !== "errors");
      const errors = (run.results?.["errors"] as string[] | undefined) ?? [];
      if (run.status === "failed" || errors.length > 0) {
        setError(
          `Run failed (${errors.length} stage errors) — details in the run log below: ` +
            errors.slice(0, 3).join(" | "),
        );
      } else {
        const summary = entries
          .map(([k, v]) => {
            const obj = v as Record<string, unknown>;
            return `${k}: added=${obj.added ?? "—"} heads=${Array.isArray(obj.heads) ? obj.heads.length : "—"}`;
          })
          .join(" · ");
        setResult(`Run abgeschlossen: ${summary || run.status}`);
      }
      await refresh();
    } catch (err) {
      setError(`Run-Execution fehlgeschlagen: ${err instanceof Error ? err.message : String(err)}`);
    } finally {
      setBusy(false);
    }
  };

  const saveConfig = async () => {
    if (!detail) return;
    setBusy(true);
    try {
      await api.updateDataRun(detail.id, { stages: stagesFromConfig(cfg, mapping) });
      await refresh();
      setResult("Pipeline-Konfiguration gespeichert.");
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  const saveAndExecute = async () => {
    if (!detail) return;
    setBusy(true);
    try {
      if (cfg.generatedExamples.trim()) {
        setActionNote(`${countGenExExamples(cfg.generatedExamples)} generated examples will be imported as reviewable items (one per label, status raw) by the curation stage.`);
      }
      await api.updateDataRun(detail.id, { stages: stagesFromConfig(cfg, mapping) });
      await executeRun(detail.id);
    } finally {
      setBusy(false);
    }
  };

  const deleteRun = async (id: string) => {
    try {
      await api.deleteDataRun(id);
      if (runId === id) navigate("/training-data/runs");
      await refresh();
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    }
  };

  const visible = runs
    .filter((r) => (statusFilter ? r.status === statusFilter : true))
    .filter((r) => (sessionFilter ? r.session_id === sessionFilter : true))
    .filter((r) => (search.trim() ? r.name.toLowerCase().includes(search.trim().toLowerCase()) : true))
    .sort((a, b) => {
      const dir = sortAsc ? 1 : -1;
      const va = sortKey === "session" ? sessions.find((s) => s.id === a.session_id)?.name ?? "" : sortKey === "updated_at" ? a.updated_at : a[sortKey];
      const vb = sortKey === "session" ? sessions.find((s) => s.id === b.session_id)?.name ?? "" : sortKey === "updated_at" ? b.updated_at : b[sortKey];
      return va < vb ? -dir : va > vb ? dir : 0;
    });

  const sortHeader = (key: SortKey, label: string) => {
    const sorted = sortKey === key;
    return (
      <th
        className={`th-sort${sorted ? " is-sorted" : ""}`}
        aria-sort={sorted ? (sortAsc ? "ascending" : "descending") : undefined}
        onClick={() => {
          if (sorted) setSortAsc((v) => !v);
          else {
            setSortKey(key);
            setSortAsc(true);
          }
        }}
      >
        {label} {sorted ? (sortAsc ? "▲" : "▼") : ""}
      </th>
    );
  };

  /** Health of a top-level card (1-6) — drives the status dot + badges. */
  const cardHealth = (nr: string): { mandatory: boolean; health: StageHealth } => {
    switch (nr) {
      case "1":
        return {
          mandatory: true,
          health: cfg.sourceId
            ? { level: "ok", reason: "Source selected." }
            : { level: "error", reason: "No source selected — the pipeline breaks here." },
        };
      case "2":
        return {
          mandatory: false,
          health:
            cfg.useChunk && mapping.text.trim()
              ? { level: "warn", reason: "Chunking runs on the raw source text in addition to the mapped import (4.1) — disable chunking or clear the text field to avoid double items." }
              : { level: "ok", reason: "Pre-processing is optional; config valid." },
        };
      case "3":
        return {
          mandatory: true,
          health: cfg.targetComponent
            ? { level: "ok", reason: "Target schema selected." }
            : { level: "warn", reason: "No target schema — export heads follow the example types." },
        };
      case "4":
        if (!mapping.text.trim())
          return { mandatory: true, health: { level: "error", reason: "4.1 Field Mapping: no text field — the import breaks here." } };
        if (!cfg.providerId)
          return { mandatory: true, health: { level: "warn", reason: "4.2 Label Strategy: no LLM provider — suggestions and annotation need one." } };
        return { mandatory: true, health: { level: "ok", reason: "Field mapping and label strategy configured." } };
      case "5":
        return {
          mandatory: false,
          health: cfg.generatedExamples.trim()
            ? { level: "ok", reason: "Curated examples saved." }
            : { level: "warn", reason: "Optional: no curated examples saved yet." },
        };
      case "6":
        return {
          mandatory: true,
          health:
            cfg.targetComponent || cfg.exampleTypes.length > 0
              ? { level: "ok", reason: "Export config present." }
              : { level: "warn", reason: "No target schema and no example types — export would be empty." },
        };
      default:
        return { mandatory: true, health: { level: "neutral", reason: "" } };
    }
  };

  /** Health of the 4.x sub-stages (4.1 Field Mapping, 4.2 Label Strategy). */
  const subHealth = (nr: string): StageHealth => {
    if (nr === "4.1") {
      if (!cfg.useFieldMapping) {
        return { level: "neutral", reason: "Field mapping deactivated — the import runs without field roles (structured path)." };
      }
      return mapping.text.trim()
        ? { level: "ok", reason: `Text field "${mapping.text}" mapped.` }
        : { level: "error", reason: "No text field mapped — the import breaks here." };
    }
    if (!cfg.providerId)
      return { level: "warn", reason: "No LLM provider — LLM suggestions unavailable; manual labels still possible." };
    const labels = cfg.aiLabels.split(",").map((s) => s.trim()).filter(Boolean);
    if (labels.length === 0 && labelProposals.length === 0)
      return { level: "warn", reason: "No labels yet — generate suggestions or enter labels manually." };
    return { level: "ok", reason: `${labels.length > 0 ? labels.length : labelProposals.length} labels configured.` };
  };

  // Unified stage list for the dashboard: every UI stage exactly once, with
  // config-health dot, Mandatory/Optional badge (main rows), sub-rows, and an
  // "executed" marker mapped from the backend stage results.
  const executedKinds = new Set(
    Object.keys((detail?.results as Record<string, unknown> | undefined) ?? {}).map((k) =>
      k.replace(/^stage_\d+_/, ""),
    ),
  );
  const okH = (reason: string): StageHealth => ({ level: "ok", reason });
  const warnH = (reason: string): StageHealth => ({ level: "warn", reason });
  const neutralH = (reason: string): StageHealth => ({ level: "neutral", reason });
  const [hideOptional, setHideOptional] = useState(false);
  // Collapse/Expand per card in the Stages list: set of collapsed card numbers.
  const [collapsedCards, setCollapsedCards] = useState<Set<string>>(new Set());
  const toggleCard = (nr: string) =>
    setCollapsedCards((prev) => {
      const next = new Set(prev);
      if (next.has(nr)) next.delete(nr);
      else next.add(nr);
      return next;
    });
  const stageRows: Array<{
    nr: string;
    title: string;
    sub?: boolean;
    mandatory: boolean;
    health: StageHealth;
    executed?: boolean;
  }> = [
    { nr: "1", title: "Data Input Selection", mandatory: true, health: cardHealth("1").health, executed: executedKinds.has("structured_import") || executedKinds.has("ssot_import") },
    { nr: "2", title: "Pre-Processing", mandatory: false, health: cardHealth("2").health },
    { nr: "2.1", title: "File length analysis", sub: true, mandatory: false, health: cfg.sourceId ? okH("Deterministic stats available.") : neutralH("Needs a source.") },
    { nr: "2.2", title: "LLM file analysis", sub: true, mandatory: false, health: cfg.fileAnalysis.trim() ? okH("Analysis present.") : neutralH("Optional — not run yet.") },
    { nr: "2.3", title: "Pre-processing options", sub: true, mandatory: false, health: okH("Optional transforms configured.") },
    {
      nr: "2.4", title: "Chunking", sub: true, mandatory: false, executed: executedKinds.has("chunk"),
      health: !cfg.useChunk
        ? neutralH("Chunking disabled.")
        : cfg.chunkOverlap > 0 && cfg.chunkOverlap >= cfg.chunkMaxChars
          ? warnH(`overlap (${cfg.chunkOverlap}) >= max_chars (${cfg.chunkMaxChars}).`)
          : okH("Chunking config valid."),
    },
    { nr: "3", title: "Data Output Settings", mandatory: true, health: cardHealth("3").health },
    { nr: "3.1", title: "Target schema", sub: true, mandatory: false, health: cfg.targetComponent ? okH("Target schema selected.") : warnH("No target schema — export heads follow example types.") },
    { nr: "3.2", title: "Example types", sub: true, mandatory: true, health: cfg.exampleTypes.length > 0 ? okH(`${cfg.exampleTypes.length} types selected.`) : warnH("No example types selected.") },
    { nr: "4", title: "Data Processing", mandatory: true, health: cardHealth("4").health },
    { nr: "4.1", title: "Field Mapping", sub: true, mandatory: false, health: subHealth("4.1") },
    { nr: "4.2", title: "Label Strategy", sub: true, mandatory: true, health: subHealth("4.2"), executed: executedKinds.has("ai_annotate") },
    { nr: "4.3", title: "Edit prompt template", sub: true, mandatory: false, health: cfg.instruction.trim() || cfg.labelPrompt.trim() ? okH("Prompt template present.") : neutralH("Optional — default template used.") },
    { nr: "5", title: "Examples Curation (Human Check)", mandatory: false, health: cardHealth("5").health, executed: executedKinds.has("curation") },
    { nr: "5.1", title: "Generate/extract examples", sub: true, mandatory: false, health: cfg.generatedExamples.trim() ? okH("Curated examples saved.") : neutralH("Optional — none saved yet.") },
    { nr: "6", title: "Data Output", mandatory: true, health: cardHealth("6").health },
    { nr: "6.1", title: "Create split", sub: true, mandatory: true, health: detail?.dataset_id ? okH("Dataset present.") : neutralH("Needs an executed import.") },
    { nr: "6.2", title: "SpaCy training files", sub: true, mandatory: true, health: neutralH("Generated on request.") },
    { nr: "6.3", title: "Export artifacts", sub: true, mandatory: false, executed: executedKinds.has("export"), health: executedKinds.has("export") ? okH("Export executed.") : neutralH("Not exported yet.") },
  ];

  /** Badges (Mandatory/Optional + health dot) for a panel heading, looked up
   *  from the unified stage list so cards and dashboard never disagree. */
  const panelBadges = (nr: string) => {
    const row = stageRows.find((r) => r.nr === nr);
    if (!row) return null;
    return (
      <span className="panel-badges">
        <span className={row.mandatory ? "badge-req" : "badge-opt"}>
          {row.mandatory ? "Mandatory" : "Optional"}
        </span>
        {healthDot(row.health)}
      </span>
    );
  };

  /** Click a stage row: scroll to the matching card or config panel. */
  const scrollToStage = (nr: string, sub?: boolean) => {
    const id = sub ? `panel-${nr.replace(".", "-")}` : `card-${nr}`;
    document.getElementById(id)?.scrollIntoView({ behavior: "smooth", block: "start" });
  };

  const healthDot = (h: StageHealth) => (
    <span
      className={`dash-stage-dot${h.level === "ok" ? " is-ok" : h.level === "warn" ? " is-warn" : h.level === "error" ? " is-error" : ""}`}
      title={h.reason}
    />
  );

  const sectionCard = (nr: string, title: string, helpId: string, children: React.ReactNode) => {
    const meta = cardHealth(nr);
    return (
    <div className="card" id={`card-${nr}`}>
      <h3 className="card-title">
        <span style={{ color: "var(--color-accent)" }}>{nr}</span> {title}
        <HelpBubble helpId={helpId} />
        <span className="panel-badges">
          <span className={meta.mandatory ? "badge-req" : "badge-opt"}>{meta.mandatory ? "Mandatory" : "Optional"}</span>
          {healthDot(meta.health)}
        </span>
      </h3>
      {children}
    </div>
    );
  };

  /** Current section values in the config-file (snake_case) shape. */
  const stepPayload = (step: string): Record<string, unknown> => {
    switch (step) {
      case "input":
        return { source_id: cfg.sourceId };
      case "preprocessing":
        return {
          useChunk: cfg.useChunk,
          strategy: cfg.chunkStrategy,
          max_chars: cfg.chunkMaxChars,
          overlap: cfg.chunkOverlap,
          label: cfg.chunkLabel,
          normalize_whitespace: cfg.ppWhitespace,
          normalize_unicode: cfg.ppUnicode,
          strip_markup: cfg.ppStripMarkup,
          lowercase: cfg.ppLowercase,
          redact_pii: cfg.ppRedactPii,
          dedup: cfg.ppDedup,
          min_len: cfg.ppMinLen,
          max_len: cfg.ppMaxLen,
        };
      case "output_settings": {
        const base: Record<string, unknown> = { example_types: cfg.exampleTypes, examples_per_label: cfg.examplesPerLabel };
        if (cfg.targetComponent) {
          base.target_schema = {
            component: cfg.targetComponent,
            options: { mode: cfg.targetMode },
            architecture: cfg.targetArchitecture || undefined,
          };
        }
        return base;
      }
      case "processing":
        return {
          provider_id: cfg.providerId,
          instruction: cfg.instruction,
          labels: cfg.aiLabels.split(",").map((s) => s.trim()).filter(Boolean),
          label_analysis_prompt: cfg.labelPrompt,
          use_file_analysis: cfg.useFileAnalysis,
          file_analysis: cfg.fileAnalysis || undefined,
          use_field_mapping_in_labels: cfg.useFieldMappingInLabels,
          use_field_mapping: cfg.useFieldMapping,
          chunk_mode: cfg.labelChunkMode,
          chunk_tokens: cfg.labelChunkTokens,
          chunk_max_calls: cfg.labelChunkMaxCalls,
          sample_char_budget: cfg.labelSampleChars,
          strict_labels: cfg.strictLabels,
          limit: cfg.aiLimit,
          batch_size: cfg.aiBatchSize,
          model: cfg.modelOverride,
        };
      case "curation":
        return {
          review_required: cfg.reviewRequired,
          review_per_type: cfg.reviewPerType,
          generated_examples: cfg.generatedExamples || undefined,
        };
      default:
        return {};
    }
  };

  /** Decision from the curation deck: write the new status back. */
  const setItemStatus = async (itemId: string, status: string) => {
    const item = runItems.find((i) => i.id === itemId);
    if (!item || !detail?.dataset_id) return;
    setRunItems((prev) => prev.map((i) => (i.id === itemId ? { ...i, status } : i)));
    const res = await fetch(`/api/datasets/${detail.dataset_id}/items`, {
      method: "PUT",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ ...item, status }),
    }).catch(() => null);
    if (!res || !res.ok) {
      // Roll back the optimistic update and surface the failure.
      setRunItems((prev) => prev.map((i) => (i.id === itemId ? item : i)));
      setError(`Updating the item status failed: ${res ? await readErrorDetail(res) : "network error"} — the change was rolled back.`);
    }
  };

  /** Apply a loaded config file to the section inputs (two-way sync). */  const applyStepValues = (values: Record<string, unknown>) => {
    const next = { ...cfg };
    if (values.source_id !== undefined) next.sourceId = String(values.source_id);
    if (values.strategy !== undefined) next.chunkStrategy = String(values.strategy);
    if (values.max_chars !== undefined) next.chunkMaxChars = Number(values.max_chars);
    if (values.overlap !== undefined) next.chunkOverlap = Number(values.overlap);
    if (values.label !== undefined) next.chunkLabel = String(values.label);
    if (values.useChunk !== undefined) next.useChunk = Boolean(values.useChunk);
    if (values.normalize_whitespace !== undefined) next.ppWhitespace = Boolean(values.normalize_whitespace);
    if (values.normalize_unicode !== undefined) next.ppUnicode = Boolean(values.normalize_unicode);
    if (values.strip_markup !== undefined) next.ppStripMarkup = Boolean(values.strip_markup);
    if (values.lowercase !== undefined) next.ppLowercase = Boolean(values.lowercase);
    if (values.redact_pii !== undefined) next.ppRedactPii = Boolean(values.redact_pii);
    if (values.dedup !== undefined) next.ppDedup = Boolean(values.dedup);
    if (values.min_len !== undefined) next.ppMinLen = Number(values.min_len);
    if (values.max_len !== undefined) next.ppMaxLen = Number(values.max_len);
    if (values.example_types !== undefined) {
      next.exampleTypes = Array.isArray(values.example_types)
        ? (values.example_types as string[])
        : String(values.example_types)
            .split(",")
            .map((s) => s.trim())
            .filter(Boolean);
    }
    if (values.provider_id !== undefined) next.providerId = String(values.provider_id);
    if (values.instruction !== undefined) next.instruction = String(values.instruction);
    if (values.labels !== undefined) {
      next.aiLabels = Array.isArray(values.labels)
        ? (values.labels as string[]).join(", ")
        : String(values.labels);
    }
    if (values.limit !== undefined) next.aiLimit = Number(values.limit);
    if (values.batch_size !== undefined) next.aiBatchSize = Number(values.batch_size);
    if (values.label_analysis_prompt !== undefined) next.labelPrompt = String(values.label_analysis_prompt);
    if (values.strict_labels !== undefined) next.strictLabels = Boolean(values.strict_labels);
    if (values.model !== undefined) next.modelOverride = String(values.model ?? "");
    if (values.review_required !== undefined) next.reviewRequired = Boolean(values.review_required);
    if (values.review_per_type !== undefined) next.reviewPerType = Boolean(values.review_per_type);
    if (values.use_file_analysis !== undefined) next.useFileAnalysis = Boolean(values.use_file_analysis);
    if (values.use_field_mapping_in_labels !== undefined) next.useFieldMappingInLabels = Boolean(values.use_field_mapping_in_labels);
    if (values.use_field_mapping !== undefined) next.useFieldMapping = Boolean(values.use_field_mapping);
    if (values.chunk_mode !== undefined) next.labelChunkMode = String(values.chunk_mode);
    if (values.chunk_tokens !== undefined) next.labelChunkTokens = Number(values.chunk_tokens);
    if (values.chunk_max_calls !== undefined) next.labelChunkMaxCalls = Number(values.chunk_max_calls);
    if (values.sample_char_budget !== undefined) next.labelSampleChars = Number(values.sample_char_budget);
    if (values.examples_per_label !== undefined) next.examplesPerLabel = Number(values.examples_per_label);
    if (values.target_schema !== undefined) {
      const t = values.target_schema as
        | { component?: string; architecture?: string; options?: { mode?: string } }
        | null;
      if (t?.component) {
        next.targetComponent = String(t.component);
        next.targetMode = String(t.options?.mode ?? "single_label");
        next.targetArchitecture = String(t.architecture ?? "");
      } else {
        next.targetComponent = "";
        next.targetMode = "single_label";
        next.targetArchitecture = "";
      }
    }
    setCfg(next);
  };

  return (
    <div className="page-stack runs-page">
      <div className="page-header">
        <h1>
          Training Data Runs <HelpBubble helpId="data-runs.pipeline" />
        </h1>
        <p>
          Each run is a freely configurable curation pipeline in six sections —
          from the data source to exportable training data.
        </p>
      </div>

      {error && <div className="form-error">{error}</div>}
      {result && <div className="form-notice">{result}</div>}

      {!runId && (
        <>
          <div className="card">
            <h3 className="card-title">Create a new run</h3>
            <div className="field-row" style={{ flexWrap: "wrap", gap: 8 }}>
              <input
                className="input"
                placeholder="Run name"
                value={newRunName}
                onChange={(e) => setNewRunName(e.target.value)}
                onKeyDown={(e) => e.key === "Enter" && void createRun()}
                style={{ width: 260 }}
              />
              <select
                className="select"
                value={newRunSession}
                onChange={(e) => setNewRunSession(e.target.value)}
                aria-label="Session"
              >
                <option value="">— assign a session —</option>
                {sessions.map((s) => (
                  <option key={s.id} value={s.id}>
                    {s.name}
                  </option>
                ))}
              </select>
              <button className="button button-primary" disabled={busy || !newRunName.trim()} onClick={() => void createRun()}>
                Create run
              </button>
            </div>
          </div>

          <div
            className="card"
            style={{ padding: "var(--space-3) var(--space-4) var(--space-4)" }}
          >
          <div className="field-row" style={{ marginBottom: 8, flexWrap: "wrap", gap: 8 }}>
            <input
              className="input"
              placeholder="Filter runs…"
              value={search}
              onChange={(e) => setSearch(e.target.value)}
              style={{ width: 200 }}
            />
            <select className="select" value={statusFilter} onChange={(e) => setStatusFilter(e.target.value)} aria-label="Status filter">
              <option value="">— status —</option>
              {STATUS_OPTIONS.map((s) => (
                <option key={s} value={s}>
                  {s}
                </option>
              ))}
            </select>
            <select className="select" value={sessionFilter} onChange={(e) => setSessionFilter(e.target.value)} aria-label="Session filter">
              <option value="">— all sessions —</option>
              {sessions.map((s) => (
                <option key={s.id} value={s.id}>
                  {s.name}
                </option>
              ))}
            </select>
          </div>

          <table className="table">
            <thead>
              <tr>
                {sortHeader("name", "Run")}
                {sortHeader("session", "Session")}
                {sortHeader("status", "Status")}
                <th>Stages</th>
                <th>Dataset</th>
                <th>Files</th>
                {sortHeader("updated_at", "Updated")}
                <th />
              </tr>
            </thead>
            <tbody>
              {visible.length === 0 && (
                <tr>
                  <td colSpan={7}>No runs found.</td>
                </tr>
              )}
              {visible.map((run) => (
                <tr key={run.id}>
                  <td>{run.name}</td>
                  <td>{sessions.find((s) => s.id === run.session_id)?.name ?? "—"}</td>
                  <td>
                    <span className={statusBadge(run.status)}>{run.status}</span>
                  </td>
                  <td className="cell-mono">
                    {Array.isArray(run.stages) ? run.stages.map((s) => s.kind).join(" → ") : "—"}
                  </td>
                  <td className="cell-mono">{run.dataset_id ? `${run.dataset_id.slice(0, 8)}…` : "—"}</td>
                  <td>
                    <div style={{ display: "flex", flexWrap: "wrap", gap: 4 }}>
                      {runArtifacts(run).map((a) => (
                        <a
                          key={a.head}
                          className="badge badge-neutral"
                          href={`/api/datasets/${run.dataset_id}/export/${a.head}`}
                          target="_blank"
                          rel="noreferrer"
                          title={`${a.head}.jsonl (${a.rows} rows) — open`}
                          style={{ textDecoration: "none" }}
                        >
                          {a.head}.jsonl ({a.rows})
                        </a>
                      ))}
                      {runArtifacts(run).length === 0 && "—"}
                    </div>
                  </td>
                  <td>{shortDate(run.updated_at)}</td>
                  <td>
                    <div className="field-row" style={{ gap: 6, marginBottom: 0 }}>
                    <Link className="button button-ghost" to={`/training-data/runs/${run.id}`}>
                      Pipeline
                    </Link>
                    <button className="button button-primary" disabled={busy} onClick={() => void executeRun(run.id)}>
                      Execute
                    </button>
                    <button
                      className="button"
                      title="Duplicate the run with the same stages — choose a different target schema in step 3 of the copy (variant A)"
                      onClick={() => void duplicateRun(run.id)}
                    >
                      Duplicate
                    </button>
                    <button className="button button-danger" onClick={() => void deleteRun(run.id)}>
                      Delete
                    </button>
                    </div>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
          </div>
        </>
      )}

      {detail && (
        <div className="page-stack runs-page">
          <div className="field-row" style={{ justifyContent: "space-between" }}>
            <h2 className="card-title" style={{ margin: 0, marginBottom: 0 }}>
              {detail.name}{" "}
              <span className={statusBadge(detail.status)}>{detail.status}</span>
            </h2>
            <div className="field-row" style={{ gap: 6 }}>
              <button className="button" onClick={() => navigate("/training-data/runs")}>
                ← Back to all runs
              </button>
              <button className="button" disabled={busy || !cfg.sourceId} onClick={() => void saveConfig()}>
                Save only
              </button>
              <button className="button button-primary" disabled={busy || !cfg.sourceId} onClick={() => void saveAndExecute()}>
                Save &amp; execute
              </button>
            </div>
          </div>

          {/* Run dashboard — scan-level facts above the editable sections. */}
          <div className="card" aria-label="Run dashboard">
            <h3
              className="card-title"
              style={{ fontSize: "var(--text-lg)", display: "flex", alignItems: "center", justifyContent: "space-between", gap: 8 }}
            >
              <span>
                Pipeline{" "}
                <span className="stat-label">overview — details in the steps below</span>
              </span>
              <button
                className="button button-ghost"
                aria-expanded={dashOpen}
                onClick={() => setDashOpen((v) => !v)}
              >
                {dashOpen ? "Collapse" : "Expand"}
              </button>
            </h3>
            {dashOpen && (
              <div className="dash-grid">
                <div className="dash-cell">
                  <div className="dash-cell-title">Stages</div>
                  <label style={{ display: "flex", gap: 6, alignItems: "center", marginBottom: 4 }} title="Hide all rows marked Optional">
                    <input type="checkbox" checked={hideOptional} onChange={(e) => setHideOptional(e.target.checked)} />
                    <span className="stat-label" style={{ margin: 0 }}>Hide optional steps</span>
                  </label>
                  {stageRows
                    .filter((row) => !hideOptional || row.mandatory)
                    .filter((row) => !row.sub || !collapsedCards.has(row.nr.split(".")[0]))
                    .map((row) => (
                      <div
                        key={row.nr}
                        className={`pipeline-overview-row${row.sub ? " is-sub" : ""}`}
                        role="button"
                        tabIndex={0}
                        title={`Scroll to ${row.nr} ${row.title}`}
                        onClick={() => scrollToStage(row.nr, row.sub)}
                        onKeyDown={(e) => {
                          if (e.key === "Enter" || e.key === " ") scrollToStage(row.nr, row.sub);
                        }}
                      >
                        {row.sub ? (
                          <span className="stage-chevron-spacer" aria-hidden="true" />
                        ) : (
                          <button
                            type="button"
                            className={`stage-chevron${collapsedCards.has(row.nr) ? "" : " open"}`}
                            aria-expanded={!collapsedCards.has(row.nr)}
                            aria-label={`${collapsedCards.has(row.nr) ? "Expand" : "Collapse"} steps of ${row.nr} ${row.title}`}
                            title={collapsedCards.has(row.nr) ? "Expand steps" : "Collapse steps"}
                            onClick={(e) => {
                              e.stopPropagation();
                              toggleCard(row.nr);
                            }}
                          />
                        )}
                        {healthDot(row.health)}
                        <span className="po-title">
                          <b>{row.nr}</b> {row.title}
                        </span>
                        {row.executed && (
                          <span className="badge badge-neutral" title="Backend stage executed successfully">
                            executed
                          </span>
                        )}
                        <span className={row.mandatory ? "badge-req" : "badge-opt"}>
                          {row.mandatory ? "Mandatory" : "Optional"}
                        </span>
                      </div>
                    ))}
                  <div className="dash-stage-row" style={{ color: "var(--color-text-faint)", fontSize: 12, marginTop: 4 }}>
                    <span className="dash-stage-dot is-ok" /> correct
                    <span className="dash-stage-dot is-warn" style={{ marginLeft: 10 }} /> suboptimal
                    <span className="dash-stage-dot is-error" style={{ marginLeft: 10 }} /> breaks here
                  </div>
                </div>
                <div className="dash-cell">
                  <div className="dash-cell-title">Items</div>
                  <div className="dash-chips">
                    <span className="badge badge-neutral">{runItems.length} total</span>
                    {(["approved", "rejected", "raw", "curated"] as const).map((st) => {
                      const n = runItems.filter((i) => i.status === st).length;
                      return n > 0 ? (
                        <span key={st} className={`badge ${itemStatusBadge(st)}`}>{n} {st}</span>
                      ) : null;
                    })}
                  </div>
                </div>
                <div className="dash-cell">
                  <div className="dash-cell-title">Version &amp; export</div>
                  <dl>
                    <dt>Version</dt><dd>v{detail.version ?? 1}</dd>
                    <dt>Bundle</dt>
                    <dd className="cell-mono">
                      {(detail.results?.export_bundle as { folder_path?: string } | undefined)?.folder_path ?? "— not exported yet —"}
                    </dd>
                    <dt>Created</dt><dd>{shortDate(detail.created_at)}</dd>
                    <dt>Updated</dt><dd>{shortDate(detail.updated_at)}</dd>
                  </dl>
                </div>
                <div className="dash-cell">
                  <div className="dash-cell-title">Files</div>
                  <dl>
                    <dt>Input file</dt>
                    <dd>
                      {cfg.sourceId ? (
                        <div className="dash-file-row">
                          <span
                            className="cell-mono"
                            title={sources.find((s) => s.id === cfg.sourceId)?.name ?? ""}
                            style={{ flex: "1 1 160px", minWidth: 0, overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" }}
                          >
                            {sources.find((s) => s.id === cfg.sourceId)?.name ?? cfg.sourceId}
                          </span>
                          <a
                            className="button button-ghost"
                            href={`/api/sources/${cfg.sourceId}/content`}
                            target="_blank"
                            rel="noreferrer"
                          >
                            View
                          </a>
                          <a
                            className="button button-ghost"
                            href={`/api/sources/${cfg.sourceId}/content?download=1`}
                          >
                            Download
                          </a>
                        </div>
                      ) : (
                        "—"
                      )}
                    </dd>
                    <dt>Output (bundle)</dt>
                    <dd>
                      {bundleResult?.folder_path ? (
                        <div className="dash-file-row">
                          <span
                            className="cell-mono"
                            title={bundleResult.folder_path}
                            style={{ flex: "1 1 220px", minWidth: 0, overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" }}
                          >
                            {bundleResult.folder_path}
                          </span>
                          <span className="stat-label">
                            {bundleResult.train ?? 0} train / {bundleResult.dev ?? 0} dev
                          </span>
                          <button
                            className="button button-ghost"
                            onClick={() => void revealBundle()}
                          >
                            Open folder
                          </button>
                        </div>
                      ) : (
                        "— not exported yet (Create split & export in step 6) —"
                      )}
                    </dd>
                  </dl>
                </div>
                <div className="dash-cell">
                  <div className="dash-cell-title">Actions</div>
                  <div className="field-row" style={{ gap: 6, marginBottom: 0 }}>
                    <button className="button button-ghost" onClick={() => void copyLog()}>
                      Copy log
                    </button>
                    <button className="button button-ghost" onClick={() => void revealLogFile()}>
                      Log file path
                    </button>
                  </div>
                </div>
              </div>
            )}
            </div>

          {sectionCard("1", "Data Input Selection", "pipeline.input", (
            <>
            <>
              <p className="stat-label">
                Pipeline source: a structured JSON file or a text document. New
                sources are uploaded in the workbench area under /training-data.
              </p>
              <div className="field-row" style={{ flexWrap: "wrap", gap: 8 }}>
                <select
                  className="select"
                  value={cfg.sourceId}
                  onChange={(e) => updateAndPersist("sourceId", e.target.value)}
                  aria-label="Data source"
                  style={{ width: 320 }}
                >
                  <option value="">— choose a source —</option>
                  {sources.map((s) => (
                    <option key={s.id} value={s.id}>
                      {s.name} ({(s.size / 1024).toFixed(1)} KB)
                    </option>
                  ))}
                </select>
                <Link className="button" to="/training-data/sources">
                  Manage sources…
                </Link>
              </div>
              {!cfg.sourceId && (
                <p className="stat-label" style={{ marginTop: 6 }}>
                  Without a source the pipeline cannot run.
                </p>
              )}
              <div className="config-panel" id="panel-1-1" style={{ marginTop: 6 }}>
                <b className="panel-title"><span className="panel-subnr">1.1</span>Source format (xlsx/csv → JSON)</b>
                {panelBadges("1.1")}
                <p className="stat-label" style={{ marginTop: 2 }}>
                  Excel/text tables are converted once into a JSON source and set as
                  the source — the pipeline then works exclusively with JSON.
                </p>
                <div className="field-row" style={{ gap: 8, marginTop: 6 }}>
                  <input
                    type="file"
                    accept=".xlsx,.xls,.csv,.tsv"
                    style={{ fontSize: 12 }}
                    onChange={(e) => {
                      const file = e.target.files?.[0];
                      if (file) {
                        void convertFile(file);
                        e.target.value = "";
                      }
                    }}
                    disabled={convertBusy}
                  />
                  {convertBusy && <span className="stat-label">Konvertiere…</span>}
                </div>
              </div>
            <StepConfigControls step="input" payload={stepPayload("input")} onApply={applyStepValues} />
            </>
            </>
          ))}

          {sectionCard("2", "Pre-Processing", "pipeline.preprocessing", (
            <>
            <>
              <div className="config-panel" id="panel-2-1" style={{ marginTop: 6 }}>
                <b className="panel-title"><span className="panel-subnr">2.1</span>File length analysis (deterministic)</b>
                {panelBadges("2.1")}
                {fileStats ? (
                  <p className="stat-label" style={{ marginTop: 2 }}>
                    {fileStats.file}: {fileStats.chars.toLocaleString()} chars ({fileStats.bytes.toLocaleString()} B) · {fileStats.rows} rows ·
                    est. {fileStats.context_fit.est_tokens.toLocaleString()} tokens vs num_ctx {fileStats.context_fit.num_ctx} →{" "}
                    {fileStats.context_fit.fits ? "fits into context" : "does NOT fit — chunking recommended"} ·
                    label field: {fileStats.label_field ?? "none"}
                    {fileStats.label_field_guessed ? " (guessed — set mapping in section 4!)" : ""} ·{" "}
                    {fileStats.label_stats?.distinct ?? 0} distinct label values
                    {fileStats.label_stats ? ` (top: ${fileStats.label_stats.top.slice(0, 5).map((t) => `${t.value}×${t.count}`).join(", ")})` : ""}
                  </p>
                ) : (
                  <p className="stat-label" style={{ marginTop: 2 }}>Select a source to see deterministic file stats.</p>
                )}
              </div>
              <div className="config-panel" id="panel-2-2" style={{ marginTop: 6 }}>
                <b className="panel-title"><span className="panel-subnr">2.2</span>LLM file analysis</b>
                {panelBadges("2.2")}
                <p className="stat-label" style={{ marginTop: 2 }}>
                  Optional: the LLM reads the whole source file (chunked when it exceeds the
                  context window, then map-reduce) and summarizes schema, label candidates and
                  a recommended mapping. Purely informational — the mapping in section 1 stays
                  the authority.
                </p>
                <div className="field-row" style={{ gap: 8, marginTop: 6 }}>
                  <button
                    className="button"
                    disabled={fileAnalysisBusy || !cfg.sourceId || !cfg.providerId}
                    onClick={() => void analyzeFile()}
                  >
                    {fileAnalysisBusy ? "LLM analyzing…" : "Analyze file (LLM)"}
                  </button>
                  <label style={{ display: "flex", gap: 6, alignItems: "center" }} title="When on, the file analysis text is appended to the label-strategy, example-curation and annotate prompts">
                    <input
                      type="checkbox"
                      checked={cfg.useFileAnalysis}
                      onChange={(e) => updateAndPersist("useFileAnalysis", e.target.checked)}
                      disabled={!cfg.fileAnalysis}
                    />
                    Use file analysis in pipeline prompts
                  </label>
                </div>
                {(fileAnalysis ?? (cfg.fileAnalysis ? { summary: cfg.fileAnalysis, chunks: 0 } : null)) && (
                  <details style={{ marginTop: 6 }} open>
                    <summary style={{ cursor: "pointer", fontSize: 12 }}>
                      <b>File analysis ({fileAnalysis?.chunks ?? 0} chunks{fileAnalysis ? "" : ", restored"})</b>
                    </summary>
                    <CodeEditor value={(fileAnalysis ?? { summary: cfg.fileAnalysis, chunks: 0 }).summary} onChange={() => {}} rows={12} minHeight={180} />
                  </details>
                )}
              </div>
              <div className="config-panel" id="panel-2-3" style={{ marginTop: 6 }}>
                <b className="panel-title"><span className="panel-subnr">2.3</span>Pre-processing options</b>
                {panelBadges("2.3")}
                <p className="stat-label" style={{ marginTop: 2 }}>
                  Deterministic transformations before chunking. Only runs when the run has a current source file (step 1).
                </p>
                <div
                  style={{
                    display: "flex",
                    flexWrap: "wrap",
                    gap: "6px 18px",
                    marginTop: 6,
                  }}
                >
                  <label>
                    <input
                      type="checkbox"
                      checked={cfg.ppWhitespace}
                      onChange={(e) => updateAndPersist("ppWhitespace", e.target.checked)}
                    />{" "}
                    Normalize whitespace
                  </label>
                  <label>
                    <input
                      type="checkbox"
                      checked={cfg.ppUnicode}
                      onChange={(e) => updateAndPersist("ppUnicode", e.target.checked)}
                    />{" "}
                    Normalize Unicode
                  </label>
                  <label>
                    <input
                      type="checkbox"
                      checked={cfg.ppStripMarkup}
                      onChange={(e) => updateAndPersist("ppStripMarkup", e.target.checked)}
                    />{" "}
                    Remove HTML/Markdown
                  </label>
                  <label>
                    <input
                      type="checkbox"
                      checked={cfg.ppLowercase}
                      onChange={(e) => updateAndPersist("ppLowercase", e.target.checked)}
                    />{" "}
                    Lowercase (case folding)
                  </label>
                  <label>
                    <input
                      type="checkbox"
                      checked={cfg.ppRedactPii}
                      onChange={(e) => updateAndPersist("ppRedactPii", e.target.checked)}
                    />{" "}
                    Redact PII (email, URL, phone)
                  </label>
                  <label>
                    <input
                      type="checkbox"
                      checked={cfg.ppDedup}
                      onChange={(e) => updateAndPersist("ppDedup", e.target.checked)}
                    />{" "}
                    Skip duplicates
                  </label>
                </div>
                <div className="field-row" style={{ gap: 12, marginTop: 8, flexWrap: "wrap" }}>
                  <label>
                    Min. chars
                    <input
                      className="input"
                      type="number"
                      min={0}
                      value={cfg.ppMinLen}
                      onChange={(e) => updateAndPersist("ppMinLen", Number(e.target.value))}
                      title="Applies per item (or per chunk) AFTER pre-processing, in characters. 0 = off; shorter items are skipped."
                      style={{ width: 70, marginLeft: 6 }}
                    />
                  </label>
                  <label>
                    Max. chars
                    <input
                      className="input"
                      type="number"
                      min={0}
                      value={cfg.ppMaxLen}
                      onChange={(e) => updateAndPersist("ppMaxLen", Number(e.target.value))}
                      title="Applies per item (or per chunk) AFTER pre-processing, in characters. 0 = off; longer items are skipped."
                      style={{ width: 70, marginLeft: 6 }}
                    />
                  </label>
                </div>
              </div>
              <div className="config-panel" id="panel-2-4" style={{ marginTop: 6 }}>
                <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
                  <b className="panel-title"><span className="panel-subnr">2.4</span>Chunking</b>
                  {panelBadges("2.4")}
                  <label style={{ display: "flex", alignItems: "center", gap: 5, fontWeight: 400 }}>
                    <input
                      type="checkbox"
                      checked={cfg.useChunk}
                      onChange={(e) => updateAndPersist("useChunk", e.target.checked)}
                      title="Enable chunking"
                    />
                    Enable chunking
                  </label>
                </div>
                <p className="stat-label" style={{ marginTop: 2 }}>
                  For small sources, chunking can stay disabled — the document then enters the pipeline as a single item.
                </p>
                <div className="field-row" style={{ marginTop: 6 }}>
                <select className="select" value={cfg.chunkStrategy} onChange={(e) => updateAndPersist("chunkStrategy", e.target.value)} disabled={!cfg.useChunk} aria-label="Strategie">
                  <option value="paragraph">Paragraph (sentence-boundary blocks)</option>
                  <option value="sentence">Single sentences</option>
                  <option value="window">Gleitendes Fenster</option>
                </select>
                <label>
                  max. chars
                  <input
                    className="input"
                    type="number"
                    min={40}
                    value={cfg.chunkMaxChars}
                    onChange={(e) => updateAndPersist("chunkMaxChars", Number(e.target.value))}
                    disabled={!cfg.useChunk}
                    style={{ width: 80, marginLeft: 6 }}
                  />
                </label>
                <label>
                  Overlap
                  <input
                    className="input"
                    type="number"
                    min={0}
                    value={cfg.chunkOverlap}
                    onChange={(e) => updateAndPersist("chunkOverlap", Number(e.target.value))}
                    disabled={!cfg.useChunk || cfg.chunkStrategy !== "window"}
                    style={{ width: 70, marginLeft: 6 }}
                  />
                </label>
                <label>
                  Label
                  <input
                    className="input"
                    placeholder="kebab-case"
                    value={cfg.chunkLabel}
                    onChange={(e) => updateAndPersist("chunkLabel", e.target.value)}
                    disabled={!cfg.useChunk}
                    style={{ width: 160, marginLeft: 6, fontFamily: "var(--font-mono)" }}
                  />
                </label>
              </div>
              <p className="stat-label" style={{ marginTop: 6 }}>
                The deterministic chunker (paragraph/sentence/window) is preconfigured —
                reproducible and without LLM cost. LLM-based decomposition follows as an option.
              </p>
              </div>
            <StepConfigControls step="preprocessing" payload={stepPayload("preprocessing")} onApply={applyStepValues} />
            </>
            </>
          ))}

          {sectionCard("3", "Data Output Settings", "pipeline.output_settings", (
            <>
            <>
              <div className="config-panel" id="panel-3-1">
                <b className="panel-title"><span className="panel-subnr">3.1</span>Target schema (variant A: one schema per run)</b>
                {panelBadges("3.1")}
                <p className="stat-label" style={{ marginTop: 2 }}>
                  The target schema determines the export format (cats/spans/ents) and
                  the spaCy pipeline in the config.cfg. Without a schema, the
                  free export over the example types below applies.
                </p>
                <p className="stat-label" style={{ marginTop: 4 }}>
                  Token-level components (tagger, morphologizer, dependency parser,
                  senter, lemmatizer, entity linker) read their annotations via
                  fixed field names from passthrough fields: tags, morphs,
                  sent_starts, lemmas, deps (+ heads), links, tokens.
                </p>
                <div className="field-row" style={{ flexWrap: "wrap", gap: 8, marginTop: 6 }}>
                  <select
                    className="select"
                    value={cfg.targetComponent}
                    onChange={(e) => updateAndPersist("targetComponent", e.target.value)}
                    aria-label="spaCy-Zielkomponente"
                    style={{ width: 300 }}
                  >
                    <option value="">— no target schema (free export) —</option>
                    <optgroup label="Classification / structure">
                      <option value="textcat">Text Classification (textcat)</option>
                      <option value="spancat">Span Classification (spancat)</option>
                      <option value="ner">Named Entity Recognition (ner)</option>
                    </optgroup>
                    <optgroup label="Token-level (needs label annotations)">
                      <option value="tagger">Part-of-Speech Tagger (tagger)</option>
                      <option value="morphologizer">Morphologizer</option>
                      <option value="senter">SentenceRecognizer (senter)</option>
                      <option value="dependency_parser">Dependency Parser</option>
                      <option value="edit_tree_lemmatizer">EditTreeLemmatizer</option>
                    </optgroup>
                    <optgroup label="Vector / LM">
                      <option value="tok2vec_pretrain">Tok2Vec Pretraining</option>
                      <option value="transformer_finetune">Transformer fine-tuning (requires spacy-transformers)</option>
                      <option value="entity_linker" disabled>
                        Entity Linker — pending: KB-Design (Plan)
                      </option>
                    </optgroup>
                  </select>
                  {cfg.targetComponent === "textcat" && (
                    <select
                      className="select"
                      value={cfg.targetMode}
                      onChange={(e) => updateAndPersist("targetMode", e.target.value)}
                      aria-label="Textcat mode"
                    >
                      <option value="single_label">Single-label (exclusive classes)</option>
                      <option value="multi_label">Multi-label (several at once)</option>
                    </select>
                  )}
                  {cfg.targetMode === "multi_label" && cfg.targetComponent !== "textcat" && (
                    <span className="stat-label">
                      Multi-label is inactive — in spaCy only possible via textcat (exclusive_classes=false).
                    </span>
                  )}
                </div>
                {cfg.targetComponent && (
                  <div className="field-row" style={{ flexWrap: "wrap", gap: 8, marginTop: 6 }}>
                    <ArchDropdown
                      value={cfg.targetArchitecture}
                      options={ARCHITECTURES[cfg.targetComponent] ?? []}
                      meta={ARCH_META}
                      onChange={(value) => updateAndPersist("targetArchitecture", value)}
                    />
                    {spacyVersion && (
                      <span className="stat-label" title="Probe of the local spaCy environment (/api/assistant/spacy-status)">
                        local spaCy: {spacyVersion}
                      </span>
                    )}
                  </div>
                )}
                {archWarning && (
                  <p style={{ color: "var(--color-warning, #d97706)", marginTop: 6, fontSize: 13 }}>
                    {archWarning}
                  </p>
                )}
              </div>
              <div className="config-panel" id="panel-3-2" style={{ marginTop: 6 }}>
                <b className="panel-title"><span className="panel-subnr">3.2</span>Example types (export heads) <HelpBubble helpId="pipeline.example_types" /></b>
                {panelBadges("3.2")}
                <p className="stat-label" style={{ marginTop: 2 }}>
                  Selected types determine the export heads: type (examples),
                  relevance (negative/contrastive), relation (triplet pairs with
                  {" <SEP> "} separator).
                </p>
                <div className="example-types-grid">
                  {EXAMPLE_TYPES.map((t) => (
                    <label key={t.key}>
                      <input
                        type="checkbox"
                        checked={cfg.exampleTypes.includes(t.key)}
                        onChange={(e) =>
                          updateAndPersist(
                            "exampleTypes",
                            e.target.checked
                              ? [...cfg.exampleTypes, t.key]
                              : cfg.exampleTypes.filter((x) => x !== t.key),
                          )
                        }
                      />
                      <span>{t.label}</span>
                      {genEx?.perType?.[t.key] !== undefined && (
                        <span
                          className="stat-label"
                          style={{ margin: 0, padding: "1px 6px", border: "1px solid var(--color-border, #ccc)", borderRadius: 4 }}
                          title="Examples produced for this type in the last LLM call"
                        >
                          {genEx.perType[t.key]}
                        </span>
                      )}
                      {(genEx || cfg.generatedExamples.trim()) && cfg.sourceId && cfg.providerId && (
                        <button
                          className="button button-ghost"
                          style={{ padding: "0 6px", fontSize: 12 }}
                          title={`Regenerate only this example type (${t.key}) and merge into the raw response`}
                          onClick={() => void callGenEx([t.key])}
                        >
                          regen
                        </button>
                      )}
                      <HelpBubble helpId={`pipeline.example_types.${t.key}`} />
                    </label>
                  ))}
                </div>
              </div>
            <StepConfigControls step="output_settings" payload={stepPayload("output_settings")} onApply={applyStepValues} />
            </>
            </>
          ))}

          {sectionCard("4", "Data Processing", "pipeline.processing", (
            <>
            <>
              <div className="field-row" style={{ flexWrap: "wrap", gap: 8 }}>
                <select className="select" value={cfg.providerId} onChange={(e) => updateAndPersist("providerId", e.target.value)} aria-label="Model provider" style={{ width: 300 }}>
                  <option value="">— no LLM (import only) —</option>
                  {providers.map((p) => (
                    <option key={p.id} value={p.id}>
                      {p.name} · {p.model ?? "no model"} · ctx {effectiveCtx(p).toLocaleString()}
                    </option>
                  ))}
                </select>
                {cfg.providerId && (providerModels[cfg.providerId]?.length ?? 0) > 0 && (
                  <select
                    className="select"
                    style={{ width: 300 }}
                    value={providers.find((p) => p.id === cfg.providerId)?.model ?? ""}
                    onChange={(e) => void switchProviderModel(e.target.value)}
                    aria-label="Model"
                    title="Switches the provider's model — persisted in Settings; ctx merges into the per-model context windows"
                  >
                    {(() => {
                      const current = providers.find((p) => p.id === cfg.providerId)?.model ?? "";
                      const list = providerModels[cfg.providerId] ?? [];
                      return (
                        <>
                          {current && !list.some((m) => m.id === current) && (
                            <option value={current}>{current} (custom)</option>
                          )}
                          {list.map((m) => (
                            <option key={m.id} value={m.id}>
                              {m.label}
                              {m.num_ctx ? ` · ctx ${m.num_ctx.toLocaleString()}` : ""}
                            </option>
                          ))}
                        </>
                      );
                    })()}
                  </select>
                )}
                <span className="stat-label" style={{ fontWeight: 600 }}>
                  Multi-Label: {isMultiLabel(cfg) ? "active" : "inactive (textcat only)"}
                </span>
                <label>
                  Limit <HelpBubble helpId="processing.limit" />
                  <input
                    className="input"
                    type="number"
                    min={0}
                    value={cfg.aiLimit}
                    onChange={(e) => updateAndPersist("aiLimit", Number(e.target.value))}
                    disabled={!cfg.providerId}
                    style={{ width: 90, marginLeft: 6 }}
                  />
                </label>
                <label>
                  Batch size
                  <input
                    className="input"
                    type="number"
                    min={1}
                    value={cfg.aiBatchSize}
                    onChange={(e) => updateAndPersist("aiBatchSize", Number(e.target.value))}
                    disabled={!cfg.providerId}
                    style={{ width: 90, marginLeft: 6 }}
                  />
                </label>
              </div>
              <div className="config-panel" id="panel-4-1" style={{ marginTop: 8 }}>
                <h4 className="panel-title" style={{ margin: 0, display: "inline" }}><span className="panel-subnr">4.1</span>Field Mapping</h4>
                {panelBadges("4.1")}
                <p className="stat-label" style={{ marginTop: 2 }}>
                  Provides the field roles for 4.2 Label Strategy and for the run import:
                  which source field carries the text, the label and the spans. Saved
                  field maps belong to this run; the current mapping is snapshotted into
                  the run config on save.
                </p>
                <p className="stat-label" style={{ marginTop: 2 }}>
                  Storage: run maps in <code>data/runs/&lt;run-id&gt;/field_maps/</code> ·
                  source default in <code>data/mappings/&lt;source-id&gt;.json</code> (auto-loaded
                  when a source is selected; also selectable in the dropdown above).
                </p>
                <div className="field-row" style={{ marginTop: 6, gap: 8, alignItems: "center", flexWrap: "wrap" }}>
                  <label
                    style={{ display: "flex", alignItems: "center", gap: 5 }}
                    title="When off, the run import and the annotation ignore all field roles (run snapshot and source default) and use the structured path; 4.2 cannot use the mapping either"
                  >
                    <input
                      type="checkbox"
                      checked={cfg.useFieldMapping}
                      onChange={(e) => updateAndPersist("useFieldMapping", e.target.checked)}
                    />
                    Field mapping active for this run
                  </label>
                  <span className="stat-label">
                    {cfg.useFieldMapping
                      ? "On: import and 4.2 use the field roles below."
                      : "Off: import uses the structured path without field roles; 4.2 ignores the mapping."}
                  </span>
                </div>
                <fieldset disabled={!cfg.useFieldMapping} style={{ border: "none", padding: 0, margin: 0, minWidth: 0 }}>
                <div className="field-row" style={{ marginTop: 6, flexWrap: "wrap", gap: 8, alignItems: "center" }}>
                  <label style={{ display: "flex", gap: 6, alignItems: "center" }}>
                    <span className="stat-label" style={{ margin: 0 }}>Saved maps</span>
                    <select
                      className="select"
                      value={selectedFieldMap}
                      onChange={(e) => setSelectedFieldMap(e.target.value)}
                      disabled={fieldMaps.length === 0}
                      style={{ width: 180 }}
                    >
                      <option value="">— none —</option>
                      <option value="__source_default__">Source default (auto-loaded)</option>
                      {fieldMaps.map((m) => (
                        <option key={m.name} value={m.name}>{m.name}</option>
                      ))}
                    </select>
                  </label>
                  <button className="button" onClick={() => loadFieldMap(selectedFieldMap)} disabled={!selectedFieldMap}>Load</button>
                  <button className="button button-danger" onClick={() => void deleteFieldMap(selectedFieldMap)} disabled={!selectedFieldMap}>Delete</button>
                  <input
                    className="input"
                    style={{ width: 160 }}
                    placeholder="New map name"
                    title="Letters, digits, spaces, dot, underscore, dash (max 64 chars)"
                    value={fieldMapName}
                    onChange={(e) => setFieldMapName(e.target.value)}
                  />
                  <button
                    className="button button-primary"
                    onClick={() => void saveFieldMap(fieldMapName)}
                    disabled={!fieldMapName.trim() || !mapping.text.trim() || !runId}
                    title="Saves the current mapping as a named field map of this run"
                  >
                    Save as map
                  </button>
                </div>
                <details style={{ marginTop: 6 }} open>
                  <summary style={{ cursor: "pointer", fontSize: 12 }}>
                    <b>Mapping table</b> — view and edit the field roles
                  </summary>
                  <table className="table" style={{ marginTop: 6 }}>
                    <thead>
                      <tr><th>Role</th><th>Source field</th><th>Hint</th></tr>
                    </thead>
                    <tbody>
                      <tr>
                        <td><b>Text</b> (required when mapping is active)</td>
                        <td>
                          <input
                            className={`input${suggestedFields.has("text") ? " is-suggested" : ""}`}
                            style={{ width: 220 }}
                            placeholder="Text field (e.g. sentence)"
                            value={mapping.text}
                            onChange={(e) => { setSuggestedFields((prev) => { const n = new Set(prev); n.delete("text"); return n; }); setMapping({ ...mapping, text: e.target.value }); }}
                          />
                        </td>
                        <td className="stat-label">Item text for the import and annotation</td>
                      </tr>
                      <tr>
                        <td><b>Label</b> (optional)</td>
                        <td>
                          <input
                            className={`input${suggestedFields.has("label") ? " is-suggested" : ""}`}
                            style={{ width: 220 }}
                            placeholder="Label field (optional)"
                            value={mapping.label}
                            onChange={(e) => { setSuggestedFields((prev) => { const n = new Set(prev); n.delete("label"); return n; }); setMapping({ ...mapping, label: e.target.value }); }}
                          />
                        </td>
                        <td className="stat-label">Class label — central for textcat, feeds 4.2</td>
                      </tr>
                      {(cfg.targetComponent === "ner" || cfg.targetComponent === "spancat" || !cfg.targetComponent) && (
                        <tr>
                          <td><b>Spans</b> (optional)</td>
                          <td>
                            <input
                              className="input"
                              style={{ width: 220 }}
                              placeholder="Spans field (optional, [start,end,label])"
                              value={mapping.spans}
                              onChange={(e) => setMapping({ ...mapping, spans: e.target.value })}
                            />
                          </td>
                          <td className="stat-label">Span annotations for NER/SpanCat</td>
                        </tr>
                      )}
                      <tr>
                        <td><b>Passthrough</b></td>
                        <td>
                          <input
                            className="input"
                            style={{ width: 240 }}
                            placeholder="Passthrough fields (comma-separated)"
                            value={mapping.passthrough}
                            onChange={(e) => setMapping({ ...mapping, passthrough: e.target.value })}
                          />
                        </td>
                        <td className="stat-label">Fields carried through unchanged</td>
                      </tr>
                      <tr>
                        <td><b>Reference</b></td>
                        <td>
                          <input
                            className="input"
                            style={{ width: 240 }}
                            placeholder="Reference fields (comma-separated, e.g. parent, category)"
                            value={mapping.referenceFields}
                            onChange={(e) => setMapping({ ...mapping, referenceFields: e.target.value })}
                          />
                        </td>
                        <td className="stat-label">Hierarchy/context — never item text</td>
                      </tr>
                    </tbody>
                  </table>
                </details>
                {cfg.useFieldMapping && !mapping.text.trim() && (
                  <p className="stat-label" style={{ marginTop: 6, color: "var(--color-danger)" }}>
                    Text field is required — without it the import breaks here (red dot in Stages).
                  </p>
                )}
                <div className="field-row" style={{ marginTop: 6, flexWrap: "wrap", gap: 8 }}>
                  <button
                    className="button"
                    onClick={() => void suggestMapping()}
                    disabled={suggestBusy || !cfg.sourceId}
                    title="Runs a heuristic over the source sample and fills text/label fields"
                  >
                    {suggestBusy ? "Suggesting…" : "Suggest mapping"}
                  </button>
                  <button
                    className="button"
                    onClick={() => void suggestMappingLlm()}
                    disabled={mapLlmBusy || !cfg.sourceId || !cfg.providerId}
                    title="LLM analyzes the whole source file (chunked when too large) and proposes the field mapping with evidence"
                  >
                    {mapLlmBusy ? "LLM analyzing…" : "Suggest mapping (LLM)"}
                  </button>
                  {mappingBackup && (
                    <button className="button button-ghost" onClick={revertMapping} title="Restore the mapping from before the suggestion">
                      Revert
                    </button>
                  )}
                  <button
                    className="button button-primary"
                    onClick={() => void saveMapping()}
                    disabled={!cfg.sourceId || !mapping.text.trim()}
                    title="Stores the mapping as the default for all runs of this source"
                  >
                    Save as source default
                  </button>
                </div>
                <PromptPreviewDetails
                  open={mapPreview.open}
                  onOpenChange={mapPreview.setOpen}
                  analysis={mapPreview.analysis}
                  description="Rendered from the current source (schema evidence + content excerpt) via the preview endpoint — no model call. Edits are sent as overrides with &quot;Suggest mapping (LLM)&quot;."
                  warning={!cfg.sourceId ? "Select a source in card 1 to render the preview." : null}
                  loading={mapPreview.loading}
                  hasPreview={mapPreview.preview !== null}
                  systemValue={mapPreview.override?.system ?? mapPreview.preview?.system ?? ""}
                  userValue={mapPreview.override?.user ?? mapPreview.preview?.user ?? ""}
                  onSystemChange={(v) =>
                    mapPreview.setOverride((prev) => ({
                      system: v,
                      user: prev?.user ?? mapPreview.preview?.user ?? "",
                    }))
                  }
                  onUserChange={(v) =>
                    mapPreview.setOverride((prev) => ({
                      system: prev?.system ?? mapPreview.preview?.system ?? "",
                      user: v,
                    }))
                  }
                  readOnly={!cfg.sourceId}
                  onReset={mapPreview.reset}
                  resetLabel="Reset to rendered prompt"
                  overrideActive={mapPreview.override !== null}
                >
                  <label style={{ display: "flex", gap: 6, alignItems: "center", marginTop: 6 }}>
                    <span className="stat-label" style={{ margin: 0 }}>Additional instruction</span>
                    <input
                      className="input"
                      style={{ flex: 1, minWidth: 160 }}
                      placeholder="Optional — appended to the user prompt"
                      value={mapInstruction}
                      onChange={(e) => setMapInstruction(e.target.value)}
                    />
                  </label>
                </PromptPreviewDetails>
                {mappingNote && <p className="stat-label" style={{ marginTop: 4 }}>{mappingNote}</p>}
                {mapEvidence && (
                  <details style={{ marginTop: 4 }}>
                    <summary style={{ cursor: "pointer", fontSize: 12 }}><b>LLM schema evidence (object keys, distinct counts, samples)</b></summary>
                    <CodeEditor
                      value={JSON.stringify(mapEvidence, null, 2)}
                      onChange={() => {}}
                      rows={10}
                      minHeight={140}
                    />
                  </details>
                )}
                </fieldset>
              </div>
              <div className="config-panel" id="panel-4-2" style={{ marginTop: 8 }}>
                <h4 className="panel-title" style={{ margin: 0, display: "inline" }}><span className="panel-subnr">4.2</span>Label Strategy</h4>
                <HelpBubble helpId="pipeline.labels" />
                {panelBadges("4.2")}
                <span className="stat-label" style={{ marginLeft: 8, fontWeight: 600 }}>
                  Multi-Label: {isMultiLabel(cfg) ? "active" : "inactive (textcat only)"}
                </span>
                <p className="stat-label" style={{ marginTop: 2 }}>
                  {cfg.useFieldMapping ? "Uses" : "Does not use (4.1 deactivated)"} the field map from 4.1 Field Mapping — current roles: text &quot;{mapping.text || "—"}&quot;,
                  label &quot;{mapping.label || "—"}&quot;, reference &quot;{mapping.referenceFields || "—"}&quot;.
                  Load a saved map in 4.1 to switch.
                </p>
                <p className="stat-label" style={{ marginTop: 2 }}>
                  How the label vocabulary is determined — derived deterministically from the imported dataset, entered manually, or proposed by the LLM from the source sample.
                </p>
                {labelFieldGuessed && (
                  <p className="stat-label" style={{ marginTop: 2, color: "var(--color-warning)" }}>
                    Label field was guessed heuristically — set the field mapping above to be certain.
                  </p>
                )}
                <div className="field-row" style={{ flexWrap: "wrap", gap: 8, marginTop: 6 }}>
                  <select
                    className="select"
                    aria-label="Label strategy"
                    value={labelMode}
                    onChange={(e) => {
                      const mode = e.target.value as typeof labelMode;
                      setLabelMode(mode);
                      if (mode === "deterministisch") updateAndPersist("aiLabels", "");
                    }}
                    style={{ width: 260, maxWidth: "100%" }}
                  >
                    <option value="deterministisch">Deterministic: derive labels from the dataset</option>
                    <option value="manuell">Manual: set labels explicitly</option>
                    <option value="llm">LLM: generate suggestions from the source</option>
                  </select>
                  {(labelMode === "manuell" || labelMode === "llm") && (
                    <input
                      className="input"
                      style={{ width: 320, minWidth: 160, flex: "1 1 220px", maxWidth: "100%" }}
                      placeholder={labelMode === "manuell" ? "Allowed labels (comma-separated)" : "Suggestion labels (comma-separated, empty = auto-accepted)"}
                      value={cfg.aiLabels}
                      onChange={(e) => updateAndPersist("aiLabels", e.target.value)}
                      disabled={labelMode === "llm" && labelBusy}
                    />
                  )}
                  {labelMode === "llm" && (
                    <div className="field-row" style={{ gap: 10, alignItems: "center", flexWrap: "wrap", flexBasis: "100%", marginTop: 6 }}>
                      <button
                        className="button button-primary"
                        onClick={() => void fetchLabelProposals()}
                        disabled={!cfg.providerId || labelBusy}
                      >
                        {labelBusy ? "Analyzing source…" : "Get label suggestions"}
                      </button>
                      <label style={{ display: "flex", gap: 6, alignItems: "center" }} title="3 calls per prompt/chunk, merged by majority vote within each chunk for stable vocabularies">
                        <input
                          type="checkbox"
                          checked={selfConsistency}
                          onChange={(e) => setSelfConsistency(e.target.checked)}
                        />
                        Self-consistency (3 calls)
                      </label>
                    </div>
                  )}
                  {labelMode === "llm" && (
                    <>
                      <div className="field-row" style={{ gap: 10, marginTop: 6, flexWrap: "wrap", alignItems: "center" }}>
                        <label style={{ display: "flex", gap: 6, alignItems: "center" }} title="off: legacy single call with spread sample + discovery batches. auto: single call when all rows fit the chunk budget, else chunk calls. on: always chunk at the chunk size (smaller contexts per call).">
                          <span className="stat-label" style={{ margin: 0 }}>Prompt chunking</span>
                          <select
                            className="select"
                            value={cfg.labelChunkMode}
                            onChange={(e) => updateAndPersist("labelChunkMode", e.target.value)}
                            style={{ width: 300, maxWidth: "100%" }}
                          >
                            <option value="off">off — legacy (sample + discovery batches)</option>
                            <option value="auto">auto — single call when rows fit, else chunks</option>
                            <option value="on">on — always chunk at chunk size</option>
                          </select>
                        </label>
                        <label style={{ display: "flex", gap: 6, alignItems: "center" }} title="Chunk size in tokens (≈4 chars/token). Large values allowed — the ceiling is the provider context window, checked in the analysis below.">
                          <span className="stat-label" style={{ margin: 0 }}>Chunk size (tokens)</span>
                          <input
                            className="input"
                            type="number"
                            min={500}
                            step={500}
                            value={cfg.labelChunkTokens}
                            disabled={cfg.labelChunkMode === "off"}
                            onChange={(e) => updateAndPersist("labelChunkTokens", Math.max(500, Number(e.target.value) || 500))}
                            style={{ width: 110 }}
                          />
                        </label>
                        <label style={{ display: "flex", gap: 6, alignItems: "center" }} title="Max chunk calls per run; more chunks are even-spread capped (first/last included). Self-consistency multiplies calls per chunk.">
                          <span className="stat-label" style={{ margin: 0 }}>Max calls</span>
                          <input
                            className="input"
                            type="number"
                            min={1}
                            max={50}
                            value={cfg.labelChunkMaxCalls}
                            disabled={cfg.labelChunkMode === "off"}
                            onChange={(e) => updateAndPersist("labelChunkMaxCalls", Math.min(50, Math.max(1, Number(e.target.value) || 1)))}
                            style={{ width: 80 }}
                          />
                        </label>
                        <label style={{ display: "flex", gap: 6, alignItems: "center" }} title="Character budget for the row sample sent to the model — raise it to show more of the source file (default 60000, aligned with the 4.1 excerpt budget). The analysis below warns when the prompt exceeds the provider context window.">
                          <span className="stat-label" style={{ margin: 0 }}>Sample budget (chars)</span>
                          <input
                            className="input"
                            type="number"
                            min={2000}
                            step={5000}
                            value={cfg.labelSampleChars}
                            onChange={(e) => updateAndPersist("labelSampleChars", Math.max(2000, Number(e.target.value) || 2000))}
                            style={{ width: 110 }}
                          />
                        </label>
                        <span className="stat-label">Merge: union (deterministic)</span>
                      </div>
                    </>
                  )}
                  {labelMode === "llm" && (
                    <PromptPreviewDetails
                      open={labelPreview.open}
                      onOpenChange={labelPreview.setOpen}
                      analysis={labelPreview.analysis}
                      description={cfg.labelChunkMode === "off"
                        ? "Rendered from the current settings (source, mapping checkbox, user prompt) via the preview endpoint — no model call. Edits are sent as overrides with \"Get label suggestions\"."
                        : "Chunk mode: template with {rows} — the placeholder is replaced with the rows of each chunk call (without the placeholder the rows section is appended). Edits are sent as overrides with \"Get label suggestions\"."}
                      warning={!cfg.sourceId ? "Select a source in card 1 to render the preview." : null}
                      loading={labelPreview.loading}
                      hasPreview={labelPreview.preview !== null}
                      systemValue={labelPreview.override?.system ?? labelPreview.preview?.system ?? ""}
                      userValue={cfg.labelChunkMode === "off"
                        ? (labelPreview.override?.user ?? labelPreview.preview?.user ?? "")
                        : (labelPreview.override?.user ?? labelPreview.preview?.userTemplate ?? "")}
                      onSystemChange={(v) =>
                        labelPreview.setOverride((prev) => ({
                          system: v,
                          user: prev?.user ?? labelPreview.preview?.user ?? "",
                        }))
                      }
                      onUserChange={(v) =>
                        labelPreview.setOverride((prev) => ({
                          system: prev?.system ?? labelPreview.preview?.system ?? "",
                          user: v,
                        }))
                      }
                      readOnly={!cfg.sourceId}
                      onReset={labelPreview.reset}
                      resetLabel="Reset to generated"
                      overrideActive={labelPreview.override !== null}
                    />
                  )}
                  {labelMode === "deterministisch" && (
                    <span className="stat-label">
                      Empty label field in the run: the annotator derives labels from the
                      imported dataset (current fallback logic).
                    </span>
                  )}
                </div>
                <div className="field-row" style={{ gap: 8, marginTop: 6, flexWrap: "wrap", alignItems: "center" }}>
                  <label
                    style={{ display: "flex", alignItems: "center", gap: 5 }}
                    title="When on, the field roles from 4.1 (text/label/reference fields) are rendered into the label prompt; when off, the prompt works from the raw schema only"
                  >
                    <input
                      type="checkbox"
                      checked={cfg.useFieldMappingInLabels}
                      disabled={!cfg.useFieldMapping}
                      onChange={(e) => updateAndPersist("useFieldMappingInLabels", e.target.checked)}
                    />
                    Use field mapping from 4.1 in the label prompt
                  </label>
                  {!cfg.useFieldMapping && (
                    <span className="stat-label" style={{ color: "var(--color-warning)" }}>
                      Field mapping is deactivated in 4.1 — this checkbox has no effect.
                    </span>
                  )}
                  <span className="stat-label">
                    Current roles: text &quot;{mapping.text || "—"}&quot;, label &quot;{mapping.label || "—"}&quot;
                    {cfg.useFieldMappingInLabels ? " (rendered into the prompt)" : " (NOT rendered — checkbox off)"}
                  </span>
                </div>
                <div className="field-row" style={{ gap: 8, marginTop: 6 }}>
                  <label style={{ display: "flex", alignItems: "center", gap: 5 }}>
                    <input
                      type="checkbox"
                      checked={cfg.strictLabels}
                      onChange={(e) => updateAndPersist("strictLabels", e.target.checked)}
                    />
                    Enforce label vocabulary
                  </label>
                  <span className="stat-label">
                    On: unknown LLM labels discard the item. Off: the item stays, unknown labels are marked in curation.
                  </span>
                </div>
                {labelMode === "llm" && (
                  <div style={{ marginTop: 8 }}>
                    <h4 className="panel-title" style={{ margin: 0 }}>
                      User prompt for the label analysis <HelpBubble helpId="pipeline.labels" />
                    </h4>
                    <div className="field-row" style={{ gap: 8, marginTop: 4 }}>
                      <label style={{ display: "flex", alignItems: "center", gap: 6 }}>
                        Load prompt
                        <select
                          className="select"
                          value=""
                          onChange={(e) => {
                            const p = userPrompts.find((x) => x.id === e.target.value);
                            if (p) updateAndPersist("labelPrompt", p.content);
                          }}
                          disabled={userPrompts.length === 0}
                          title="Use a saved user prompt from the prompt library"
                        >
                          <option value="">— from library —</option>
                          {userPrompts.map((p) => (
                            <option key={p.id} value={p.id}>
                              {p.name}
                            </option>
                          ))}
                        </select>
                      </label>
                      <span className="stat-label">
                        {userPrompts.length} in library — manage via Data → Prompt Library
                      </span>
                    </div>
                    <p className="stat-label" style={{ marginTop: 2 }}>
                      The LLM sees a source sample, the target schema from section 3, the
                      example types and the field mapping. Here you can steer
                      the analysis further.
                    </p>
                    <CodeEditor
                      value={cfg.labelPrompt}
                      onChange={(text) => updateAndPersist("labelPrompt", text)}
                      rows={3}
                      minHeight={70}
                      readOnly={!cfg.providerId || labelBusy}
                      style={{ marginTop: 4 }}
                    />
                  </div>
                )}
                {labelMode === "llm" && labelProposals.length > 0 && (
                  <div style={{ marginTop: 8 }}>
                    <h4 className="panel-title" style={{ margin: 0 }}>LLM suggestions</h4>
                    <div className="field-row" style={{ gap: 8, marginTop: 4, flexWrap: "wrap", alignItems: "center" }}>
                      <label style={{ display: "flex", gap: 6, alignItems: "center" }}>
                        <span className="stat-label" style={{ margin: 0 }}>Saved sets</span>
                        <select
                          className="select"
                          value={selectedSuggestionSet}
                          onChange={(e) => setSelectedSuggestionSet(e.target.value)}
                          disabled={suggestionSets.length === 0}
                          style={{ width: 180 }}
                        >
                          <option value="">— none —</option>
                          {suggestionSets.map((s) => (
                            <option key={s.name} value={s.name}>{s.name}</option>
                          ))}
                        </select>
                      </label>
                      <button className="button" onClick={() => loadSuggestionSet(selectedSuggestionSet)} disabled={!selectedSuggestionSet}>Load</button>
                      <button className="button button-danger" onClick={() => void deleteSuggestionSet(selectedSuggestionSet)} disabled={!selectedSuggestionSet}>Delete</button>
                      <input
                        className="input"
                        style={{ width: 160 }}
                        placeholder="New set name"
                        title="Letters, digits, spaces, dot, underscore, dash (max 64 chars)"
                        value={suggestionSetName}
                        onChange={(e) => setSuggestionSetName(e.target.value)}
                      />
                      <button
                        className="button button-primary"
                        onClick={() => void saveSuggestionSet(suggestionSetName)}
                        disabled={!suggestionSetName.trim() || labelProposals.length === 0 || !runId}
                        title="Saves the current suggestions as a named set of this run"
                      >
                        Save set
                      </button>
                    </div>
                    {editingSet && (
                      <details style={{ marginTop: 6 }} open>
                        <summary style={{ cursor: "pointer", fontSize: 12 }}>
                          <b>Suggestion set &quot;{editingSet.name}&quot;</b> — view and edit
                        </summary>
                        <table className="table" style={{ marginTop: 6 }}>
                          <thead>
                            <tr><th>#</th><th>Label</th><th>Description</th></tr>
                          </thead>
                          <tbody>
                            {editingSet.labels.map((l, i) => (
                              <tr key={`${l.label}-${i}`}>
                                <td>{i + 1}</td>
                                <td>
                                  <input
                                    className="input"
                                    value={l.label}
                                    onChange={(e) =>
                                      setEditingSet((prev) =>
                                        prev
                                          ? { ...prev, labels: prev.labels.map((x, j) => (j === i ? { ...x, label: e.target.value } : x)) }
                                          : prev,
                                      )
                                    }
                                  />
                                </td>
                                <td>
                                  <input
                                    className="input"
                                    value={l.description ?? ""}
                                    onChange={(e) =>
                                      setEditingSet((prev) =>
                                        prev
                                          ? { ...prev, labels: prev.labels.map((x, j) => (j === i ? { ...x, description: e.target.value } : x)) }
                                          : prev,
                                      )
                                    }
                                  />
                                </td>
                              </tr>
                            ))}
                          </tbody>
                        </table>
                        <div className="field-row" style={{ gap: 8, marginTop: 6 }}>
                          <button
                            className="button button-primary"
                            onClick={() => {
                              if (!editingSet) return;
                              setLabelProposals(editingSet.labels);
                              updateAndPersist("aiLabels", editingSet.labels.map((l) => l.label).join(", "));
                              void saveSuggestionSet(editingSet.name, editingSet.labels);
                            }}
                          >
                            Save changes
                          </button>
                          <button className="button button-ghost" onClick={() => setEditingSet(null)}>Close</button>
                        </div>
                      </details>
                    )}
                    <div className="example-types-grid" style={{ marginTop: 4 }}>
                      {labelProposals.map((p, i) => (
                        <label key={`${p.label}-${i}`} style={{ display: "flex", gap: 6, alignItems: "center" }}>
                          <input
                            type="checkbox"
                            checked={cfg.aiLabels.split(",").map((s) => s.trim()).includes(p.label)}
                            onChange={(e) =>
                              e.target.checked
                                ? updateAndPersist("aiLabels", cfg.aiLabels.trim() ? `${cfg.aiLabels.trim()}, ${p.label}` : p.label)
                                : updateAndPersist(
                                    "aiLabels",
                                    cfg.aiLabels.split(",").map((s) => s.trim()).filter((x) => x !== p.label).join(", "),
                                  )
                            }
                          />
                          <span>
                            <b style={{ fontFamily: "var(--font-mono)", fontSize: 12 }}>{i + 1}. {p.label}</b>
                            {p.description && <span className="stat-label"> — {p.description}</span>}
                          </span>
                        </label>
                      ))}
                    </div>
                    <div className="field-row" style={{ alignItems: "center", gap: 8, marginTop: 6 }}>
                      <button className="button button-ghost" onClick={acceptLabelProposals}>
                        Accept all suggestions
                      </button>
                      <button
                        className="button button-ghost"
                        onClick={() => void runVocabCheck(labelProposals.map((p) => p.label))}
                        disabled={!cfg.sourceId || vocabBusy || labelProposals.length === 0}
                        title="Deterministic match: suggestions against the label vocabulary of the source file (no LLM)"
                      >
                        {vocabBusy ? "Checking…" : "Match vocabulary"}
                      </button>
                      {vocabCheck && (
                        <span
                          className="stat-label"
                          style={{
                            fontWeight: 600,
                            color:
                              vocabCheck.missing_from_suggestions.length ||
                              vocabCheck.unknown_in_suggestions.length
                                ? "var(--color-warning, #d97706)"
                                : undefined,
                          }}
                        >
                          {vocabCheck.missing_from_suggestions.length ||
                          vocabCheck.unknown_in_suggestions.length
                            ? `Diff: ${vocabCheck.missing_from_suggestions.length} fehlend / ${vocabCheck.unknown_in_suggestions.length} unbekannt`
                            : "Voll abgedeckt"}
                        </span>
                      )}
                    </div>
                    {vocabCheck && vocabApply && (
                      <div className="config-panel" style={{ marginTop: 8 }}>
                        <b className="panel-title">
                          Match against file vocabulary (field: {vocabCheck.field})
                        </b>
                        <p className="stat-label" style={{ marginTop: 2 }}>
                          Add missing labels, drop unknown ones, correct renames — then apply.
                        </p>
                        {vocabCheck.missing_from_suggestions.length > 0 && (
                          <div style={{ marginTop: 6 }}>
                            <b style={{ fontSize: 12 }}>
                              Missing (in file, not proposed)
                            </b>
                            <div className="example-types-grid" style={{ marginTop: 2 }}>
                              {vocabCheck.missing_from_suggestions.map((l) => (
                                <label key={`add-${l}`} style={{ display: "flex", gap: 6, alignItems: "center" }}>
                                  <input
                                    type="checkbox"
                                    checked={Boolean(vocabApply.addMissing[l])}
                                    onChange={(e) =>
                                      setVocabApply((prev) =>
                                        prev
                                          ? { ...prev, addMissing: { ...prev.addMissing, [l]: e.target.checked } }
                                          : prev,
                                      )
                                    }
                                  />
                                  <b style={{ fontFamily: "var(--font-mono)", fontSize: 12 }}>{l}</b>
                                </label>
                              ))}
                            </div>
                          </div>
                        )}
                        {vocabCheck.unknown_in_suggestions.length > 0 && (
                          <div style={{ marginTop: 6 }}>
                            <b style={{ fontSize: 12 }}>Mapping of unknown suggestions</b>
                            <p className="stat-label" style={{ marginTop: 2 }}>
                              "LLM mapping" lets the model map suggestions onto file labels — every assignment stays editable via dropdown.
                            </p>
                            <button
                              className="button button-ghost"
                              style={{ marginTop: 4 }}
                              disabled={vocabMapBusy || vocabBusy}
                              onClick={() => void llmMapVocab()}
                            >
                              {vocabMapBusy ? "LLM mapping…" : "LLM mapping"}
                            </button>
                            <button
                              className="button button-ghost"
                              style={{ marginTop: 4, marginLeft: 8 }}
                              disabled={vocabMapBusy || vocabBusy || !rawProposal}
                              onClick={() => void updateProposals()}
                              title="The LLM rewrites the raw data based on your selection (mapping + missing labels)"
                            >
                              Update raw data (LLM)
                            </button>
                            <div className="vocab-map-list" style={{ marginTop: 6 }}>
                              {vocabCheck.unknown_in_suggestions.map((l) => (
                                <label key={`map-${l}`} style={{ display: "flex", gap: 6, alignItems: "center" }}>
                                  <span style={{ fontFamily: "var(--font-mono)", fontSize: 12 }}>{l}</span>
                                  <select
                                    className="select"
                                    value={vocabApply.mapping[l] ?? ""}
                                    onChange={(e) =>
                                      setVocabApply((prev) =>
                                        prev
                                          ? {
                                              ...prev,
                                              mapping: { ...prev.mapping, [l]: e.target.value || null },
                                              dropUnknown: { ...prev.dropUnknown, [l]: !e.target.value },
                                            }
                                          : prev,
                                      )
                                    }
                                  >
                                    <option value="">drop</option>
                                    <option value={`new:${l}`}>new: {l} (keep as new label)</option>
                                    {vocabCheck.vocabulary.map((v) => (
                                      <option key={v} value={v}>{v}</option>
                                    ))}
                                  </select>
                                </label>
                              ))}
                            </div>
                          </div>
                        )}

                        <button className="button button-primary" onClick={() => void applyVocabActions()} style={{ marginTop: 8 }}>
                          Apply
                        </button>
                      </div>
                    )}
                    {renderedSystem && (
                      <details style={{ marginTop: 10 }} open>
                        <summary style={{ cursor: "pointer", fontSize: 13 }}>
                          <b>Rendered prompt (system, as sent to the LLM)</b>
                        </summary>
                        <CodeEditor value={renderedSystem} onChange={() => {}} rows={16} minHeight={220} />
                      </details>
                    )}
                    {rawProposal && (
                      <div style={{ marginTop: 10 }}>
                        <b style={{ fontSize: 13 }}>Raw response data (editable)</b>
                        <CodeEditor
                          value={rawProposal}
                          onChange={setRawProposal}
                          rows={8}
                          minHeight={120}
                          style={{ marginTop: 4 }}
                        />
                        <div className="field-row" style={{ gap: 8, marginTop: 6 }}>
                          <button
                            className="button button-ghost"
                            title="Copies the (edited) JSON response into the user prompt — steers the next analysis round"
                            onClick={() =>
                              updateAndPersist(
                                "labelPrompt",
                                cfg.labelPrompt.trim()
                                  ? `${cfg.labelPrompt.trim()}\n\n${rawProposal}`
                                  : rawProposal,
                              )
                            }
                          >
                            Copy into user prompt
                          </button>
                          <button
                            className="button button-ghost"
                            onClick={() => setRawProposal("")}
                            title="Clear the box"
                          >
                            Clear
                          </button>
                        </div>
                      </div>
                    )}

                    <b style={{ fontSize: 13, display: "block", marginTop: 12 }}>
                      Label-Chat
                    </b>
                    <p className="stat-label" style={{ marginTop: 2 }}>
                      Continues the chat started by "Get label suggestions":
                      streaming output + thinking, cancellable. The artifacts
                      above (suggestions, raw data) are fixed anchors — refined
                      raw proposals can be fetched directly from every reply.
                    </p>
                    <PromptChatBox
                      providers={providers}
                      providerId={cfg.providerId}
                      onProviderChange={(id) => updateAndPersist("providerId", id)}
                      seed={labelChatSeed}
                      onUseAsPrompt={(text) => updateAndPersist(
                        "labelPrompt",
                        cfg.labelPrompt.trim() ? `${cfg.labelPrompt.trim()}\n\n${text}` : text,
                      )}
                      onRefineRaw={refineFromChat}
                    />
                  </div>
                )}
              </div>
              <div className="config-panel" id="panel-4-3" style={{ marginTop: 8 }}>
                <h4 className="panel-title" style={{ margin: 0, display: "inline" }}>
                  <span className="panel-subnr">4.3</span>Edit prompt template <HelpBubble helpId="pipeline.prompt" />
                </h4>
                {panelBadges("4.3")}
                <p className="stat-label" style={{ marginTop: 2 }}>
                  Placeholders: {"{labels}"} and {"{text}"} are replaced during
                  annotation (label vocabulary, example text); {"{text_field}"} and
                  {"{label_field}"} render the mapped field names. If the template
                  omits {"{labels}"}/{"{text}"}, the standard block is appended
                  automatically.
                </p>
                <CodeEditor
                  value={cfg.instruction || DEFAULT_PROMPT}
                  onChange={(v) => updateAndPersist("instruction", v)}
                  rows={5}
                  style={{ marginTop: 4 }}
                />
                <div className="field-row" style={{ flexWrap: "wrap", gap: 8, marginTop: 6 }}>
                  <input
                    className="input"
                    placeholder="Allowed labels (comma-separated, empty = from dataset)"
                    value={cfg.aiLabels}
                    onChange={(e) => updateAndPersist("aiLabels", e.target.value)}
                    disabled={!cfg.providerId}
                    style={{ width: 320 }}
                  />
                  <button
                    className="button button-ghost"
                    onClick={() => updateAndPersist("instruction", "")}
                    title="Reset prompt template to default"
                  >
                    Reset template
                  </button>
                </div>
              </div>
            <StepConfigControls step="processing" payload={stepPayload("processing")} onApply={applyStepValues} />
            </>
            </>
          ))}

          {sectionCard("5", "Examples Curation (Human Check)", "pipeline.curation", (
            <>
            <>
              <div className="field-row" style={{ flexWrap: "wrap", gap: 12 }}>
                <label style={{ display: "flex", gap: 6, alignItems: "center" }}>
                  <input
                    type="checkbox"
                    checked={cfg.reviewRequired}
                    onChange={(e) => updateAndPersist("reviewRequired", e.target.checked)}
                  />
                  Human review required
                </label>
                <label style={{ display: "flex", gap: 6, alignItems: "center" }}>
                  <input
                    type="checkbox"
                    checked={cfg.reviewPerType}
                    onChange={(e) => updateAndPersist("reviewPerType", e.target.checked)}
                    disabled={!cfg.reviewRequired}
                  />
                  Review individually by type (not as a bulk pile)
                </label>
              </div>
    <div className="config-panel" id="panel-5-1" style={{ marginBottom: 10 }}>
      <b className="panel-title"><span className="panel-subnr">5.1</span>Generate/extract training examples via LLM</b>
      {panelBadges("5.1")}
      <div className="field-row" style={{ flexWrap: "wrap", gap: 12, marginTop: 6, alignItems: "center" }}>
        <label style={{ display: "flex", gap: 6, alignItems: "center" }}>
          <input type="radio" checked={genExMode === "extract"} onChange={() => setGenExMode("extract")} />
          Extract from input (examples already exist, e.g. BFO)
        </label>
        <label style={{ display: "flex", gap: 6, alignItems: "center" }}>
          <input type="radio" checked={genExMode === "generate"} onChange={() => setGenExMode("generate")} />
          Generate new from the text
        </label>
        <label style={{ display: "flex", gap: 6, alignItems: "center" }} title="Rendered into the LLM prompt as the target count per label/type">
          <span className="stat-label" style={{ margin: 0 }}>examples per label:</span>
          <input
            type="number"
            min={1}
            max={200}
            style={{ width: 64 }}
            value={cfg.examplesPerLabel}
            onChange={(e) => updateAndPersist("examplesPerLabel", Math.max(1, Number(e.target.value) || 1))}
          />
        </label>
        <button
          className="button button-primary"
          disabled={genExBusy || !cfg.sourceId || !cfg.providerId}
          onClick={() => void callGenEx(cfg.exampleTypes)}
        >
          {genExBusy ? "LLM running…" : "Generate examples (LLM)"}
        </button>
      </div>
      <div style={{ marginTop: 8 }}>
        <PromptPreviewDetails
          open={genExPreview.open}
          onOpenChange={genExPreview.setOpen}
          analysis={genExPreview.analysis}
          description="Deterministic render of the exact system/user prompts the next &quot;Generate examples&quot; call will send (one system per example type × chunk, one user per chunk) — via the preview endpoint, no model call. Read-only: the real call renders from the same settings."
          warning={!cfg.sourceId ? "Select a source in card 1 to render the preview." : !cfg.providerId ? "Select a provider in card 4 to render the preview." : null}
          loading={genExPreview.loading}
          hasPreview={genExPreview.preview !== null}
          systemValue={genExPreview.preview?.system ?? ""}
          userValue={genExPreview.preview?.user ?? ""}
          onSystemChange={() => {}}
          onUserChange={() => {}}
          readOnly={true}
          onReset={genExPreview.reset}
          resetLabel="Reset preview"
          overrideActive={false}
        />
      </div>
      {(genEx || cfg.generatedExamples.trim()) && (
        <div className="prompt-subcard" style={{ marginTop: 8 }}>
          <p className="panel-title prompt-subcard-title" style={{ margin: 0 }}>
            Generated examples ({countGenExExamples(cfg.generatedExamples)} examples, editable)
            {genEx?.truncated && (
              <span className="stat-label" style={{ color: "var(--color-warning)" }}> — WARNING: output truncated</span>
            )}
          </p>
          <p className="stat-label" style={{ marginTop: 4, marginBottom: 6 }}>
            The merged, deduplicated example document produced by the LLM calls. Edit it here — changes
            save automatically and are imported as reviewable items (one per label, status raw) on the
            next Save &amp; execute. This is the document the curation stage imports.
          </p>
          <CodeEditor
            value={cfg.generatedExamples}
            onChange={(v) => {
              updateAndPersist("generatedExamples", v);
              setGenEx((p) => (p ? { ...p, count: countGenExExamples(v) } : { count: countGenExExamples(v), perType: {} }));
            }}
            rows={10}
            minHeight={160}
          />
          {genEx?.system && (
            <details style={{ marginTop: 10 }}>
              <summary style={{ cursor: "pointer", fontSize: 12 }}>
                <b>Rendered prompt (system, as sent)</b>
              </summary>
              <p className="stat-label" style={{ marginTop: 4, marginBottom: 4 }}>
                The exact system prompts the last generation sent (one per example type × chunk, incl.
                retries) — for transparency and debugging. The Prompt Preview above shows what the NEXT
                call will send.
              </p>
              <CodeEditor value={genEx.system} onChange={() => {}} rows={14} minHeight={200} readOnly={true} />
            </details>
          )}
          {genEx?.rawCalls && (
            <details style={{ marginTop: 8 }}>
              <summary style={{ cursor: "pointer", fontSize: 12 }}>
                <b>Raw LLM outputs (per call, unedited)</b>
              </summary>
              <p className="stat-label" style={{ marginTop: 4, marginBottom: 4 }}>
                The unedited model outputs behind the merged document above — useful when a call
                returned malformed JSON or was truncated.
              </p>
              <CodeEditor value={genEx.rawCalls} onChange={() => {}} rows={10} minHeight={160} readOnly={true} />
            </details>
          )}
        </div>
      )}
    </div>
    {cfg.generatedExamples.trim() && (
      <div className="field-row" style={{ gap: 8, marginBottom: 8, alignItems: "center", flexWrap: "wrap" }}>
        <button
          className="button button-primary"
          disabled={busy || !cfg.sourceId}
          onClick={() => void saveAndExecute()}
        >
          Save &amp; execute
        </button>
        <span className="stat-label">
          Imports the {countGenExExamples(cfg.generatedExamples)} saved examples as reviewable items
          (one per label, status raw) — this is the step that makes them curatable below.
        </span>
      </div>
    )}
    <ReviewCurationBlock
      runItems={runItems}
      hasDataset={Boolean(detail?.dataset_id)}
      pendingNote={cfg.generatedExamples.trim() ? `${countGenExExamples(cfg.generatedExamples)} generated examples are saved — run Save & execute to import them as reviewable items (one per label, status raw).` : null}
      onDecide={(id, action) => setItemStatus(id, action)}
      onEditLabel={async (id, label) => {
        const item = runItems.find((i) => i.id === id);
        if (!item || !detail?.dataset_id) return;
        setRunItems((prev) => prev.map((i) => (i.id === id ? { ...i, label } : i)));
        const res = await fetch(`/api/datasets/${detail.dataset_id}/items`, {
          method: "PUT",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify({ ...item, label }),
        }).catch(() => null);
        if (!res || !res.ok) {
          // Roll back the optimistic update and surface the failure.
          setRunItems((prev) => prev.map((i) => (i.id === id ? item : i)));
          setError(`Updating the item label failed: ${res ? await readErrorDetail(res) : "network error"} — the change was rolled back.`);
        }
      }}
    />
            <StepConfigControls step="curation" payload={stepPayload("curation")} onApply={applyStepValues} />
            </>
            </>
          ))}

          {sectionCard("6", "Data Output", "pipeline.output", (
            <>
              <p className="stat-label">
                Dataset: {detail.dataset_id ? (
                  <>
                    <a href={`/api/datasets/${detail.dataset_id}/export`} download>
                      Download JSONL
                    </a>{" "}
                    ·{" "}
                    <Link to={`/training-data/sources?dataset=${detail.dataset_id}`}>
                      Curate items (workbench)
                    </Link>
                  </>
                ) : (
                  "created on first execution"
                )}
              </p>
              {detail.dataset_id && (
                <div className="config-panel" id="panel-6-1" style={{ marginTop: 0 }}>
                  <div style={{ display: "flex", alignItems: "center", gap: 8, flexWrap: "wrap" }}>
                    <b className="panel-title">
                      <span className="panel-subnr">6.1</span>Create split <HelpBubble helpId="train-data.create-split" />
                    </b>
                    {panelBadges("6.1")}
                    <span className="stat-label">stratified train/dev assignment over approved items</span>
                    <label style={{ display: "flex", gap: 6, alignItems: "center" }}>
                      dev ratio
                      <HelpBubble helpId="train-data.dev-ratio" />
                      <input
                        type="number"
                        className="input"
                        min={0}
                        max={0.9}
                        step={0.05}
                        defaultValue={0.2}
                        style={{ width: 90 }}
                        id="split-dev-ratio"
                      />
                    </label>
                    <label style={{ display: "flex", gap: 6, alignItems: "center" }}>
                      Version
                      <HelpBubble helpId="train-data.version" />
                      <input
                        type="number"
                        className="input"
                        min={1}
                        step={1}
                        defaultValue={detail.version ?? 1}
                        style={{ width: 70 }}
                        id="split-run-version"
                        onBlur={(e) => void saveRunVersion(Number(e.target.value))}
                      />
                    </label>
                    <button
                      className="button button-primary"
                      disabled={splitBusy}
                      onClick={() => {
                        const ratio = Number((document.getElementById("split-dev-ratio") as HTMLInputElement)?.value ?? 0.2);
                        void runSplitBundle(ratio);
                      }}
                    >
                      {splitBusy ? "Exporting…" : "Create split & export"}
                    </button>
                  </div>
                  {bundlePath && (
                    <div className="code-block" style={{ marginTop: 8 }}>{bundlePath}</div>
                  )}
                </div>
              )}
              {detail.dataset_id && (
                <>
                <h4 className="panel-title" style={{ display: "inline" }}><span className="panel-subnr">6.2</span>SpaCy training files (generated on request)</h4>
                {panelBadges("6.2")}
                <div className="config-panel" id="panel-6-2">
                <table className="table" style={{ marginBottom: 0 }}>
                  <thead>
                    <tr>
                      <th>SpaCy training files</th>
                      <th style={{ width: 240 }}>Actions</th>
                    </tr>
                  </thead>
                  <tbody>
                    <tr>
                      <td>config.cfg <span className="stat-label">(draft: textcat, labels from dataset, lang=de)</span></td>
                      <td>
                        <div className="field-row" style={{ gap: 6, marginBottom: 0 }}>
                          <a className="button" href={`/api/datasets/${detail.dataset_id}/config-cfg`} target="_blank" rel="noreferrer">Open</a>
                          <a className="button" href={`/api/datasets/${detail.dataset_id}/config-cfg`} download="config.cfg">Download</a>
                        </div>
                      </td>
                    </tr>
                    <tr>
                      <td>train.spacy <span className="stat-label">(train split only — DocBin, requires render worker)</span></td>
                      <td>
                        <div className="field-row" style={{ gap: 6, marginBottom: 0 }}>
                          <a className="button" href={`/api/datasets/${detail.dataset_id}/export/docbin?split=train`} download="train.spacy">Download</a>
                        </div>
                      </td>
                    </tr>
                    <tr>
                      <td>dev.spacy <span className="stat-label">(dev split only — DocBin, requires render worker)</span></td>
                      <td>
                        <div className="field-row" style={{ gap: 6, marginBottom: 0 }}>
                          <a className="button" href={`/api/datasets/${detail.dataset_id}/export/docbin?split=dev`} download="dev.spacy">Download</a>
                        </div>
                      </td>
                    </tr>
                  </tbody>
                </table>
                </div>
                </>
              )}
              {(() => {
                // Collect per-head artifacts from every export stage result.
                const heads: Array<{ head: string; rows: number; file: string }> = [];
                for (const [key, value] of Object.entries(detail.results ?? {})) {
                  if (!key.includes("export")) continue;
                  const v = value as { heads?: Array<{ head: string; rows: number }> };
                  for (const h of v.heads ?? []) {
                    heads.push({ head: h.head, rows: h.rows, file: `${detail.dataset_id}/${h.head}` });
                  }
                }
                if (heads.length === 0) return null;
                return (
                  <>
                  <h4 className="panel-title" style={{ display: "inline" }}><span className="panel-subnr">6.3</span>Export artifacts (JSONL)</h4>
                  {panelBadges("6.3")}
                  <div className="config-panel" id="panel-6-3">
                  <table className="table" style={{ marginBottom: 0 }}>
                    <thead>
                      <tr>
                        <th>File</th>
                        <th>Rows</th>
                        <th style={{ width: 200 }}>Actions</th>
                      </tr>
                    </thead>
                    <tbody>
                      {heads.map((h, i) => (
                        <tr key={`${h.file}-${i}`}>
                          <td style={{ fontFamily: "var(--font-mono)", fontSize: 13 }}>{h.head}.jsonl</td>
                          <td>{h.rows}</td>
                          <td>
                            <div className="field-row" style={{ gap: 6, marginBottom: 0, flexWrap: "wrap" }}>
                              <a
                                className="button"
                                href={`/api/datasets/${h.file}`}
                                target="_blank"
                                rel="noreferrer"
                              >
                                Open
                              </a>
                              <a
                                className="button button-primary"
                                href={`/api/datasets/${h.file}`}
                                download={`${h.head}.jsonl`}
                              >
                                Download
                              </a>
                              <button
                                className="button button-ghost"
                                title="Show the file in the file manager"
                                onClick={() => void revealArtifact(detail.dataset_id!, h.head)}
                              >
                                Show
                              </button>
                              <button
                                className="button button-ghost"
                                title="Copy the file path to the clipboard"
                                onClick={() => void copyArtifactPath(detail.dataset_id!, h.head)}
                              >
                                Path
                              </button>
                            </div>
                          </td>
                        </tr>
                      ))}
                    </tbody>
                  </table>
                  </div>
                  </>
                );
              })()}

              {detail.results && Object.keys(detail.results).length > 0 ? (
                <>
                <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", gap: 8, marginTop: 14, marginBottom: 4 }}>
                  <h4 className="panel-title" style={{ margin: 0 }}>Execution log</h4>
                  <div style={{ display: "flex", gap: 6 }}>
                    <button className="button button-ghost" onClick={() => void copyLog()}>Copy</button>
                    <button className="button button-ghost" onClick={() => void revealLogFile()}>Open as file</button>
                    <button className="button button-ghost" onClick={() => void copyLogPath()}>Path</button>
                  </div>
                </div>
                <div
                  style={{
                    marginTop: 8,
                    fontFamily: "var(--font-mono)",
                    fontSize: 13,
                    background: "var(--color-bg, #14161a)",
                    border: "1px solid var(--color-border-strong)",
                    borderRadius: "var(--radius-sm)",
                    padding: 12,
                    maxHeight: 320,
                    overflow: "auto",
                  }}
                >
                  {(detail.results["errors"] as string[] | undefined)?.map((e, i) => (
                    <div key={`err-${i}`} style={{ color: "var(--color-danger)", fontWeight: 600 }}>
                      [FEHLER] {e}
                    </div>
                  ))}
                  {Object.entries(detail.results)
                    .filter(([k]) => k !== "errors")
                    .map(([key, value]) => (
                      <details key={key} style={{ margin: "4px 0" }}>
                        <summary>
                          {key}{" "}
                          <span style={{ color: "var(--color-text-faint)" }}>
                            {JSON.stringify(
                              (value as Record<string, unknown>)
                                ? Object.fromEntries(
                                    Object.entries(value as Record<string, unknown>)
                                      .filter(([k]) => k !== "stats" && k !== "skipped" && k !== "skip_reasons")
                                      .slice(0, 4),
                                  )
                                : value,
                            )}
                          </span>
                          {(() => {
                            // Curation skip reasons (e.g. why 302 of 499
                            // generated examples were not imported) stay
                            // visible without expanding the stage result.
                            const sr = (value as Record<string, unknown>)?.skip_reasons as
                              | Record<string, number>
                              | undefined;
                            if (!sr || Object.keys(sr).length === 0) return null;
                            return (
                              <span style={{ color: "var(--color-warning, #d9a036)" }}>
                                {" · skips: "}
                                {Object.entries(sr)
                                  .map(([r, n]) => `${r}: ${n}`)
                                  .join(", ")}
                              </span>
                            );
                          })()}
                        </summary>
                        <pre style={{ margin: "4px 0 0 16px", whiteSpace: "pre-wrap", fontSize: 12 }}>
                          {JSON.stringify(value, null, 2)}
                        </pre>
                      </details>
                    ))}
                  {!detail.results["errors"] && (
                    <div style={{ color: "var(--color-success)" }}>[OK] all stages completed</div>
                  )}
                </div>
                </>
              ) : (
                <div className="empty-state">Not executed yet — use “Save + execute” above.</div>
              )}
              {actionNote && (
                <p className="stat-label" style={{ marginTop: 8 }}>{actionNote}</p>
              )}
            </>
          ))}
        </div>
      )}
    </div>
  );
}
