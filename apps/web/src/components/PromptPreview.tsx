import { useEffect, useState, type ReactNode } from "react";
import CodeEditor from "./CodeEditor";

export type PromptPair = { system: string; user: string; userTemplate?: string };

/** Deterministic prompt/chunk analysis from the preview endpoint — computed
 * WITHOUT any LLM call, displayed live in the UI while settings change. */
export type PromptAnalysis = {
  mode: string;
  applicable: boolean;
  calls: number;
  chunks: Array<{ i: number; rows: number; chars: number; est_tokens: number }>;
  chunks_total: number;
  sampled: boolean;
  est_tokens_per_call_max: number;
  est_tokens_total: number;
  num_ctx?: number;
  system?: { chars?: number; est_tokens: number; est_tokens_total: number };
  user?: {
    chars?: number;
    global_est_tokens?: number;
    est_tokens_per_call_max: number;
    est_tokens_total: number;
  };
  warnings: string[];
} | null;

/**
 * Shared live prompt preview (used by 4.1 suggest-mapping-llm and 4.2
 * suggest-labels): renders the exact prompt a call will send via a preview
 * endpoint WITHOUT calling the model; user edits become overrides that the
 * real call sends instead of the rendered prompt.
 *
 * `deps` must list everything `buildBody` closes over, in a constant order
 * and length (React deps-array rules).
 */
export function usePromptPreview(options: {
  endpoint: string | null;
  buildBody: () => unknown;
  deps: readonly unknown[];
  /** Fetch even while the details dropdown is closed — powers the always-
   * visible deterministic analysis line (token/call estimates). */
  analyzeAlways?: boolean;
}) {
  const [open, setOpen] = useState(false);
  const [preview, setPreview] = useState<PromptPair | null>(null);
  const [override, setOverride] = useState<PromptPair | null>(null);
  const [loading, setLoading] = useState(false);
  const [analysis, setAnalysis] = useState<PromptAnalysis>(null);

  useEffect(() => {
    if ((!open && !options.analyzeAlways) || !options.endpoint) {
      setLoading(false);
      return;
    }
    const endpoint = options.endpoint;
    const buildBody = options.buildBody;
    const t = window.setTimeout(() => {
      setLoading(true);
      fetch(endpoint, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify(buildBody()),
      })
        .then((r) => (r.ok ? r.json() : null))
        .then(
          (
            d: {
              system?: string;
              user?: string;
              user_template?: string;
              analysis?: PromptAnalysis;
            } | null,
          ) => {
            if (d && typeof d.system === "string") {
              setPreview({
                system: d.system,
                user: typeof d.user === "string" ? d.user : "",
                userTemplate: typeof d.user_template === "string" ? d.user_template : undefined,
              });
            }
            setAnalysis(d?.analysis ?? null);
            setLoading(false);
          },
        )
        .catch(() => setLoading(false));
    }, 600);
    return () => window.clearTimeout(t);
    // buildBody closes over the caller-listed deps; re-render on each change.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [open, options.endpoint, ...options.deps]);

  const reset = () => {
    setOverride(null);
    setPreview(null);
  };

  return { open, setOpen, preview, override, setOverride, loading, analysis, reset };
}

/** Shared prompt-preview dropdown: summary, description, optional warning and
 * extra controls, loading hint, editable system/user prompts, and a reset
 * button with an "edited" hint while overrides are active. */
export function PromptPreviewDetails(props: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  description: string;
  warning?: string | null;
  loading: boolean;
  hasPreview: boolean;
  systemValue: string;
  userValue: string;
  onSystemChange: (v: string) => void;
  onUserChange: (v: string) => void;
  readOnly: boolean;
  onReset: () => void;
  resetLabel: string;
  overrideActive: boolean;
  analysis?: PromptAnalysis;
  children?: ReactNode;
}) {
  const a = props.analysis;
  return (
    <details className="prompt-subcard" onToggle={(e) => props.onOpenChange(e.currentTarget.open)}>
      <summary>
        <b className="panel-title prompt-subcard-title">Prompt Preview</b>
        {a && (
          <span className="stat-label prompt-subcard-summary-stats">
            {a.calls} call{a.calls === 1 ? "" : "s"}
            {a.chunks_total > 1 ? ` · ${a.chunks.length}/${a.chunks_total} chunks` : ""} · ≈
            {a.est_tokens_per_call_max} tokens/call · ≈{a.est_tokens_total} total
          </span>
        )}
      </summary>
      <div className="prompt-subcard-body">
        <PromptAnalysisTable analysis={a ?? null} />
        <p className="stat-label" style={{ marginTop: 6 }}>
          {props.description}
        </p>
      {props.warning && (
        <p className="stat-label" style={{ color: "var(--color-warning)" }}>
          {props.warning}
        </p>
      )}
      {props.children}
      {props.loading && !props.hasPreview && (
        <p className="stat-label" style={{ marginTop: 6 }}>
          Rendering preview…
        </p>
      )}
      <p className="panel-title" style={{ marginTop: 6 }}>
        System prompt
      </p>
      <CodeEditor
        value={props.systemValue}
        onChange={props.onSystemChange}
        rows={10}
        minHeight={160}
        readOnly={props.readOnly}
      />
      <p className="panel-title" style={{ marginTop: 6 }}>
        User prompt
      </p>
      <CodeEditor
        value={props.userValue}
        onChange={props.onUserChange}
        rows={10}
        minHeight={160}
        readOnly={props.readOnly}
      />
      <div className="field-row" style={{ gap: 8, marginTop: 6, alignItems: "center" }}>
        <button className="button button-ghost" onClick={props.onReset}>
          {props.resetLabel}
        </button>
        {props.overrideActive && (
          <span className="stat-label" style={{ color: "var(--color-warning)" }}>
            Edited — these overrides will be used for the next call.
          </span>
        )}
      </div>
      </div>
    </details>
  );
}

/** Full deterministic prompt analysis table: calls, tokens per call, total
 * over all calls — split into system prompt and user prompt. Rendered from
 * the preview-endpoint analysis; no LLM call involved. */
export function PromptAnalysisTable({ analysis }: { analysis: PromptAnalysis }) {
  if (!analysis) return null;
  const sys = analysis.system;
  const usr = analysis.user;
  return (
    <table className="table prompt-analysis-table">
      <thead>
        <tr>
          <th>Prompt analysis (deterministic, ≈ tokens)</th>
          <th>per call</th>
          <th>total (all calls)</th>
        </tr>
      </thead>
      <tbody>
        <tr>
          <td>Calls</td>
          <td colSpan={2}>
            <b>{analysis.calls}</b>
            {analysis.chunks_total > 1
              ? ` — ${analysis.chunks.length} of ${analysis.chunks_total} chunks${analysis.sampled ? " (spread-capped)" : ""}`
              : ""}
          </td>
        </tr>
        <tr>
          <td>Tokens per call (max)</td>
          <td colSpan={2}>≈<b>{analysis.est_tokens_per_call_max}</b></td>
        </tr>
        {analysis.num_ctx !== undefined && (
          <tr>
            <td>Context window (per call)</td>
            <td colSpan={2}>
              <b>{analysis.num_ctx.toLocaleString()}</b> tokens · used ≈
              {Math.round((analysis.est_tokens_per_call_max / analysis.num_ctx) * 100)}% · available ≈
              <b>{Math.max(0, analysis.num_ctx - analysis.est_tokens_per_call_max).toLocaleString()}</b>
            </td>
          </tr>
        )}
        <tr>
          <td>Total all calls</td>
          <td colSpan={2}>≈<b>{analysis.est_tokens_total}</b></td>
        </tr>
        {sys && (
          <tr>
            <td>System prompt</td>
            <td>≈{sys.est_tokens}</td>
            <td>≈{sys.est_tokens_total}</td>
          </tr>
        )}
        {usr && (
          <tr>
            <td>
              User prompt
              {usr.global_est_tokens !== undefined ? ` (global context ≈${usr.global_est_tokens})` : ""}
            </td>
            <td>≈{usr.est_tokens_per_call_max}</td>
            <td>≈{usr.est_tokens_total}</td>
          </tr>
        )}
        {analysis.chunks.length > 1 && (
          <tr>
            <td>Chunks (rows / ≈tokens)</td>
            <td colSpan={2} style={{ fontSize: 11 }}>
              {analysis.chunks.map((c) => `${c.i}: ${c.rows}r/≈${c.est_tokens}t`).join(" · ")}
            </td>
          </tr>
        )}
      </tbody>
    </table>
  );
}

/** Compact live analysis line: planned calls, token estimates, warnings.
 * Rendered from the deterministic preview-endpoint analysis — no LLM call. */
export function PromptAnalysisLine({ analysis }: { analysis: PromptAnalysis }) {
  if (!analysis) return null;
  return (
    <div
      className="stat-label"
      style={{
        marginTop: 6,
        padding: "6px 8px",
        border: "1px solid var(--color-border)",
        borderRadius: 6,
      }}
    >
      <div>
        Plan ({analysis.mode}): <b>{analysis.calls}</b> call{analysis.calls === 1 ? "" : "s"}
        {analysis.chunks_total > 1
          ? ` over ${analysis.chunks.length} of ${analysis.chunks_total} chunks${analysis.sampled ? " (spread-capped)" : ""}`
          : ""}
        {" · "}≈<b>{analysis.est_tokens_per_call_max}</b> tokens/call · ≈
        <b>{analysis.est_tokens_total}</b> total
        {analysis.num_ctx !== undefined && (
          <> · window <b>{analysis.num_ctx.toLocaleString()}</b> ({Math.round((analysis.est_tokens_per_call_max / analysis.num_ctx) * 100)}% used)</>
        )}
      </div>
      {!analysis.applicable && (
        <div style={{ color: "var(--color-warning)" }}>
          Chunking not applicable — single call with content excerpt.
        </div>
      )}
      {analysis.warnings.map((w, i) => (
        <div key={i} style={{ color: "var(--color-warning)" }}>
          {w}
        </div>
      ))}
    </div>
  );
}
