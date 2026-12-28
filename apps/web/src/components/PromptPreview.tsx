import { useEffect, useState, type ReactNode } from "react";
import CodeEditor from "./CodeEditor";

export type PromptPair = { system: string; user: string };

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
}) {
  const [open, setOpen] = useState(false);
  const [preview, setPreview] = useState<PromptPair | null>(null);
  const [override, setOverride] = useState<PromptPair | null>(null);
  const [loading, setLoading] = useState(false);

  useEffect(() => {
    if (!open || !options.endpoint) {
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
        .then((d: { system?: string; user?: string } | null) => {
          if (d && typeof d.system === "string") {
            setPreview({ system: d.system, user: typeof d.user === "string" ? d.user : "" });
          }
          setLoading(false);
        })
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

  return { open, setOpen, preview, override, setOverride, loading, reset };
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
  children?: ReactNode;
}) {
  return (
    <details style={{ marginTop: 8 }} onToggle={(e) => props.onOpenChange(e.currentTarget.open)}>
      <summary style={{ cursor: "pointer", fontSize: 12 }}>
        <b>Prompt preview</b> — live rendered, editable before the call
      </summary>
      <p className="stat-label" style={{ marginTop: 2 }}>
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
    </details>
  );
}
