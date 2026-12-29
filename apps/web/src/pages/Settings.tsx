import { useCallback, useEffect, useState } from "react";

import { api, Provider, ProviderModel, RenderWorker } from "../api/client";
import { shortDate, statusBadge } from "../format";

const PROVIDER_PRESETS: Array<{ label: string; kind: Provider["kind"]; base_url: string; model: string }> = [
  { label: "Mistral API", kind: "openai_compatible", base_url: "https://api.mistral.ai/v1", model: "mistral-small-latest" },
  { label: "Ollama (local)", kind: "openai_compatible", base_url: "http://localhost:11434/v1", model: "llama3.1" },
  { label: "LM Studio (local)", kind: "openai_compatible", base_url: "http://localhost:1234/v1", model: "" },
  { label: "llama.cpp server (local)", kind: "openai_compatible", base_url: "http://localhost:8081/v1", model: "" },
  { label: "Mistral Vibe CLI", kind: "vibe", base_url: "", model: "" },
];

/** Parse "model-id = tokens" lines into a map (per-model context windows). */
function parseContexts(text: string): Record<string, number> {
  const out: Record<string, number> = {};
  for (const line of text.split("\n")) {
    const m = line.match(/^\s*([^=]+?)\s*=\s*(\d+)\s*$/);
    if (m) out[m[1].trim()] = Number(m[2]);
  }
  return out;
}

function formatContexts(map: Record<string, number>): string {
  return Object.entries(map)
    .map(([k, v]) => `${k} = ${v}`)
    .join("\n");
}

type FormState = {
  id?: string;
  name: string;
  kind: Provider["kind"];
  base_url: string;
  api_key: string;
  model: string;
  num_ctx: number;
  send_num_ctx: boolean;
  temperature: number;
  max_tokens: string;
  top_p: string;
  model_contexts_text: string;
  approval_policy: string;
  thinking: string;
};

const EMPTY_FORM: FormState = {
  name: "",
  kind: "openai_compatible",
  base_url: "https://api.mistral.ai/v1",
  api_key: "",
  model: "mistral-small-latest",
  num_ctx: 8192,
  send_num_ctx: false,
  temperature: 0.2,
  max_tokens: "",
  top_p: "",
  model_contexts_text: "",
  approval_policy: "",
  thinking: "",
};

/** Model picker: dropdown of dynamically loaded models (with context window
 * in the label) plus a custom-entry text input; shows the effective ctx. */
function ModelPicker({
  form,
  set,
  models,
  customMode,
  setCustomMode,
  onPick,
}: {
  form: FormState;
  set: (patch: Partial<FormState>) => void;
  models: ProviderModel[];
  customMode: boolean;
  setCustomMode: (v: boolean) => void;
  onPick: (id: string) => void;
}) {
  const inList = models.some((m) => m.id === form.model);
  const contexts = parseContexts(form.model_contexts_text);
  const entry = models.find((m) => m.id === form.model);
  const ctx = entry?.num_ctx ?? (form.model ? contexts[form.model] : undefined) ?? form.num_ctx;
  const showInput = customMode || models.length === 0 || !inList;
  return (
    <>
      {models.length > 0 && (
        <select
          className="select"
          style={{ flex: 1, minWidth: 220 }}
          value={customMode || !inList ? "__custom__" : form.model}
          onChange={(e) => {
            if (e.target.value === "__custom__") setCustomMode(true);
            else {
              setCustomMode(false);
              onPick(e.target.value);
            }
          }}
          aria-label="Model"
          title="Dynamically loaded models; ctx = context window in tokens"
        >
          {models.map((m) => (
            <option key={m.id} value={m.id}>
              {m.label}
              {m.num_ctx ? ` · ctx ${m.num_ctx.toLocaleString()}` : ""}
            </option>
          ))}
          <option value="__custom__">
            {form.model && !inList ? `${form.model} (custom)` : "Custom…"}
          </option>
        </select>
      )}
      {showInput && (
        <input
          className="text-input"
          style={{ flex: 1, fontFamily: "var(--font-mono)", minWidth: 180 }}
          placeholder={models.length > 0 ? "Custom model id" : "Model (Load models for a dropdown)"}
          value={form.model}
          onChange={(e) => {
            set({ model: e.target.value });
            if (models.some((m) => m.id === e.target.value)) setCustomMode(false);
          }}
          aria-label="Model"
        />
      )}
      <span className="stat-label" title="Effective context window for the selected model (per-model entry, else provider fallback)">
        ctx {ctx.toLocaleString()}
      </span>
    </>
  );
}

function ProviderForm({
  initial,
  onSave,
  onCancel,
}: {
  initial: FormState;
  onSave: (form: FormState) => Promise<void>;
  onCancel: () => void;
}) {
  const [form, setForm] = useState(initial);
  const set = (patch: Partial<FormState>) => setForm((f) => ({ ...f, ...patch }));
  const [models, setModels] = useState<ProviderModel[]>([]);
  const [modelsSource, setModelsSource] = useState("");
  const [modelsError, setModelsError] = useState<string | null>(null);
  const [modelsBusy, setModelsBusy] = useState(false);
  const [customMode, setCustomMode] = useState(false);
  const [thinkingLevels, setThinkingLevels] = useState<string[]>([]);

  const loadModels = async () => {
    if (!form.id) {
      setModelsError("Save the provider first, then load its models.");
      return;
    }
    setModelsBusy(true);
    setModelsError(null);
    try {
      const r = await api.listProviderModels(form.id);
      setModels(r.models);
      setModelsSource(r.source);
      setThinkingLevels(r.thinking_levels ?? []);
      // Merge discovered context windows into the per-model editor.
      const map = parseContexts(form.model_contexts_text);
      let changed = false;
      for (const m of r.models) {
        if (m.num_ctx && map[m.id] !== m.num_ctx) {
          map[m.id] = m.num_ctx;
          changed = true;
        }
      }
      if (changed) set({ model_contexts_text: formatContexts(map) });
    } catch (e) {
      setModelsError(e instanceof Error ? e.message : String(e));
    } finally {
      setModelsBusy(false);
    }
  };

  const pickModel = (id: string) => {
    if (!id) return;
    setCustomMode(false);
    const m = models.find((x) => x.id === id);
    const patch: Partial<FormState> = { model: id };
    if (m?.num_ctx) {
      const map = parseContexts(form.model_contexts_text);
      map[id] = m.num_ctx;
      patch.model_contexts_text = formatContexts(map);
    }
    set(patch);
  };


  // Auto-load the dynamic model list when the form opens for a saved provider.
  useEffect(() => {
    if (form.id) void loadModels();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [form.id]);

  const modelEntry = models.find((m) => m.id === form.model);
  const levelSource = modelEntry?.thinking_levels?.length ? modelEntry.thinking_levels : thinkingLevels;
  const thinkingList =
    form.thinking && !levelSource.includes(form.thinking)
      ? [form.thinking, ...levelSource]
      : levelSource;

  const applyPreset = (label: string) => {
    const preset = PROVIDER_PRESETS.find((p) => p.label === label);
    if (preset) {
      set({
        name: preset.label,
        kind: preset.kind,
        base_url: preset.base_url,
        model: preset.model,
        api_key: "",
      });
    }
  };

  return (
    <div className="card">
      <h3 className="card-title">{form.id ? "Edit provider" : "Add provider"}</h3>
      <div className="field-row">
        <select
          className="select"
          onChange={(event) => applyPreset(event.target.value)}
          aria-label="Provider preset"
          defaultValue=""
        >
          <option value="" disabled>
            Preset…
          </option>
          {PROVIDER_PRESETS.map((p) => (
            <option key={p.label} value={p.label}>
              {p.label}
            </option>
          ))}
        </select>
      </div>
      <div className="field-row">
        <input
          className="text-input"
          placeholder="Name"
          value={form.name}
          onChange={(event) => set({ name: event.target.value })}
          aria-label="Provider name"
        />
        <select
          className="select"
          value={form.kind}
          onChange={(event) => set({ kind: event.target.value as Provider["kind"] })}
          aria-label="Provider kind"
        >
          <option value="openai_compatible">OpenAI-compatible API</option>
          <option value="vibe">Mistral Vibe CLI</option>
        </select>
      </div>
      {form.kind === "openai_compatible" && (
        <>
          <div className="field-row">
            <input
              className="text-input"
              style={{ flex: 1, fontFamily: "var(--font-mono)" }}
              placeholder="Base URL (…/v1)"
              value={form.base_url}
              onChange={(event) => set({ base_url: event.target.value })}
              aria-label="Base URL"
            />
            <ModelPicker
              form={form}
              set={set}
              models={models}
              customMode={customMode}
              setCustomMode={setCustomMode}
              onPick={pickModel}
            />
          </div>
          <div className="field-row">
            <input
              className="text-input"
              type="password"
              style={{ minWidth: 300 }}
              placeholder="API key (empty for local servers)"
              value={form.api_key}
              onChange={(event) => set({ api_key: event.target.value })}
              aria-label="API key"
            />
          </div>
          <div className="field-row" style={{ flexWrap: "wrap", gap: 10, alignItems: "center" }}>
            <label style={{ display: "flex", gap: 6, alignItems: "center" }} title="Fallback context window in tokens; per-model entries below win. Drives all prompt budgets and the per-call context display.">
              <span className="stat-label" style={{ margin: 0 }}>Context window (tokens)</span>
              <input className="input" type="number" min={1024} step={1024} style={{ width: 110 }}
                value={form.num_ctx}
                onChange={(e) => set({ num_ctx: Math.max(1024, Number(e.target.value) || 1024) })} />
            </label>
            <label style={{ display: "flex", gap: 6, alignItems: "center" }} title="Send the effective num_ctx as options.num_ctx in the chat request (Ollama/llama.cpp). Leave off for servers that reject unknown fields.">
              <input type="checkbox" checked={form.send_num_ctx} onChange={(e) => set({ send_num_ctx: e.target.checked })} />
              <span className="stat-label" style={{ margin: 0 }}>Send num_ctx in request</span>
            </label>
            <label style={{ display: "flex", gap: 6, alignItems: "center" }}>
              <span className="stat-label" style={{ margin: 0 }}>Temperature</span>
              <input className="input" type="number" min={0} max={2} step={0.1} style={{ width: 80 }}
                value={form.temperature}
                onChange={(e) => set({ temperature: Number(e.target.value) || 0 })} />
            </label>
            <label style={{ display: "flex", gap: 6, alignItems: "center" }}>
              <span className="stat-label" style={{ margin: 0 }}>Max tokens</span>
              <input className="input" type="number" min={1} step={256} style={{ width: 100 }}
                value={form.max_tokens} placeholder="unset"
                onChange={(e) => set({ max_tokens: e.target.value })} />
            </label>
            <label style={{ display: "flex", gap: 6, alignItems: "center" }}>
              <span className="stat-label" style={{ margin: 0 }}>Top_p</span>
              <input className="input" type="number" min={0} max={1} step={0.05} style={{ width: 80 }}
                value={form.top_p} placeholder="unset"
                onChange={(e) => set({ top_p: e.target.value })} />
            </label>
          </div>
          <div className="field-row">
            <label style={{ display: "flex", gap: 6, alignItems: "flex-start", flex: 1 }} title="One 'model-id = tokens' per line. Wins over the fallback context window for that model. Filled automatically by 'Load models' when the endpoint reports windows.">
              <span className="stat-label" style={{ margin: 0, paddingTop: 6 }}>Per-model context windows</span>
              <textarea className="input" rows={3} style={{ flex: 1, fontFamily: "var(--font-mono)", fontSize: 12 }}
                placeholder={"mistral-large-latest = 128000\nllama3.1 = 131072"}
                value={form.model_contexts_text}
                onChange={(e) => set({ model_contexts_text: e.target.value })} />
            </label>
          </div>
        </>
      )}
      {form.kind === "vibe" && (
        <>
          <p className="stat-label">
            Spawns the <code>vibe</code> CLI in a workspace-scoped PTY. The binary
            must be on PATH or set via <code>COACH_VIBE_BIN</code>. Model, approval
            policy and thinking are passed as <code>--model</code> / <code>--approval-policy</code> / <code>--thinking</code>;
            system prompts go via <code>--system-prompt-file</code>.
          </p>
          <div className="field-row" style={{ flexWrap: "wrap", gap: 10, alignItems: "center" }}>
            <ModelPicker
              form={form}
              set={set}
              models={models}
              customMode={customMode}
              setCustomMode={setCustomMode}
              onPick={pickModel}
            />
            <select className="select" value={form.approval_policy}
              onChange={(e) => set({ approval_policy: e.target.value })} aria-label="Approval policy">
              <option value="">Approval: CLI default</option>
              <option value="ask">ask</option>
              <option value="accept-edits">accept-edits</option>
              <option value="smart-approve">smart-approve</option>
              <option value="auto-approve">auto-approve</option>
            </select>
            {(thinkingList.length > 0 || form.thinking) && (
              <select className="select" value={form.thinking}
                onChange={(e) => set({ thinking: e.target.value })} aria-label="Thinking level"
                title={modelEntry?.thinking_levels?.length
                  ? `Thinking levels listed by ${modelEntry.id} (catalog parameters.reasoning)`
                  : "Global vibe thinking levels (vibe config schema)"}>
                <option value="">Thinking: CLI default</option>
                {thinkingList.map((l) => (
                  <option key={l} value={l}>{l}</option>
                ))}
              </select>
            )}
          </div>
        </>
      )}
      <div className="field-row" style={{ flexWrap: "wrap", gap: 10, alignItems: "center" }}>
        <button className="button button-ghost" onClick={() => void loadModels()} disabled={modelsBusy}>
          {modelsBusy ? "Loading…" : "Load models"}
        </button>
        {models.length > 0 && (
          <span className="stat-label">
            {models.length} models · {modelsSource}
            {thinkingLevels.length > 0 ? ` · thinking: ${thinkingLevels.join(", ")}` : ""}
          </span>
        )}
        {modelsError && (
          <span className="stat-label" style={{ color: "var(--color-danger)" }}>{modelsError}</span>
        )}
      </div>
      <div className="field-row">
        <button className="button button-primary" onClick={() => void onSave(form)}>
          Save
        </button>
        <button className="button button-ghost" onClick={onCancel}>
          Cancel
        </button>
      </div>
    </div>
  );
}

export default function Settings() {
  const [providers, setProviders] = useState<Provider[]>([]);
  const [defaults, setDefaults] = useState({ num_ctx: 8192, temperature: 0.2 });
  const [editing, setEditing] = useState<FormState | null>(null);
  const [testResult, setTestResult] = useState<Record<string, string>>({});
  const [workers, setWorkers] = useState<RenderWorker[]>([]);
  const [modelPath, setModelPath] = useState("en_core_web_sm");
  const [error, setError] = useState<string | null>(null);
  const [vibeModel, setVibeModel] = useState("");
  const [vibeModels, setVibeModels] = useState<ProviderModel[]>([]);
  const [vibeCustom, setVibeCustom] = useState(false);
  const [vibePath, setVibePath] = useState<string | null>(null);
  const [vibeStatus, setVibeStatus] = useState<string | null>(null);

  const refresh = useCallback(async () => {
    try {
      setError(null);
      const [p, w] = await Promise.all([api.listProviders(), api.listWorkers()]);
      setProviders(p.providers);
      if (p.defaults) setDefaults(p.defaults);
      setWorkers(w);
      const vibe = await api.getVibeSettings();
      setVibeModel(vibe.active_model ?? "");
      setVibePath(vibe.config_path);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    }
  }, []);

  useEffect(() => {
    void refresh();
  }, [refresh]);

  // Dynamic model list for the vibe default-model card (via the first vibe provider).
  useEffect(() => {
    const vibeProvider = providers.find((p) => p.kind === "vibe");
    if (!vibeProvider) return;
    api.listProviderModels(vibeProvider.id)
      .then((d) => setVibeModels(d.models ?? []))
      .catch(() => {});
  }, [providers]);

  const saveProvider = async (form: FormState) => {
    try {
      await api.upsertProvider({
        id: form.id,
        name: form.name.trim(),
        kind: form.kind,
        base_url: form.base_url.trim() || undefined,
        api_key: form.api_key || undefined,
        model: form.model.trim() || undefined,
        num_ctx: form.num_ctx,
        model_contexts: parseContexts(form.model_contexts_text),
        send_num_ctx: form.send_num_ctx,
        temperature: form.temperature,
        max_tokens: form.max_tokens.trim() ? Number(form.max_tokens) : null,
        top_p: form.top_p.trim() ? Number(form.top_p) : null,
        approval_policy: form.approval_policy || null,
        thinking: form.thinking || null,
      });
      setEditing(null);
      await refresh();
      // Let the chat dock (and other listeners) pick up the new list.
      window.dispatchEvent(new Event("coach.providers-changed"));
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    }
  };

  const testProvider = async (id: string) => {
    setTestResult((r) => ({ ...r, [id]: "testing…" }));
    try {
      const result = await api.testProvider(id);
      setTestResult((r) => ({ ...r, [id]: `${result.ok ? "OK" : "FAILED"} — ${result.detail}` }));
    } catch (err) {
      setTestResult((r) => ({ ...r, [id]: err instanceof Error ? err.message : String(err) }));
    }
  };

  const spawnWorker = async () => {
    try {
      setError(null);
      await api.spawnWorker(modelPath);
      await refresh();
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    }
  };

  const saveVibeModel = async () => {
    try {
      setError(null);
      const vibe = await api.setVibeModel(vibeModel.trim());
      setVibeModel(vibe.active_model);
      setVibeStatus(`Gespeichert in ${vibe.config_path}`);
    } catch (err) {
      setVibeStatus(null);
      setError(err instanceof Error ? err.message : String(err));
    }
  };

  return (
    <div className="page-stack">
      <div className="page-header">
        <h1>Settings</h1>
        <p>
          Chat providers (persisted in <code>data/providers.json</code>), render
          workers, workspace scope and appearance.
        </p>
      </div>

      {error && <div className="form-error">{error}</div>}

      <div className="card">
        <h3 className="card-title">Chat providers</h3>
        <p className="stat-label">
          Any OpenAI-compatible endpoint works: Mistral API, Ollama, LM Studio,
          llama.cpp server, vLLM. Keys are stored server-side and only ever sent
          masked back to the UI.
        </p>
        {editing ? (
          <ProviderForm initial={editing} onSave={saveProvider} onCancel={() => setEditing(null)} />
        ) : (
          <div className="field-row">
            <button
              className="button button-primary"
              onClick={() =>
                setEditing({ ...EMPTY_FORM, num_ctx: defaults.num_ctx, temperature: defaults.temperature })
              }
            >
              Add provider
            </button>
          </div>
        )}

        <table className="table">
          <thead>
            <tr>
              <th>Name</th>
              <th>Kind</th>
              <th>Endpoint / Model</th>
              <th>Test</th>
              <th></th>
            </tr>
          </thead>
          <tbody>
            {providers.map((provider) => (
              <tr key={provider.id}>
                <td>{provider.name}</td>
                <td>
                  <span className="badge badge-neutral">{provider.kind}</span>
                </td>
                <td className="cell-mono">
                  {provider.kind === "vibe"
                    ? "vibe CLI (workspace PTY)"
                    : `${provider.base_url ?? ""} · ${provider.model ?? "?"}`}
                  {provider.api_key ? ` · key ${provider.api_key}` : ""}
                </td>
                <td>
                  {testResult[provider.id] ?? "—"}
                  <button
                    className="button button-ghost"
                    style={{ marginLeft: 8 }}
                    onClick={() => void testProvider(provider.id)}
                  >
                    Test
                  </button>
                </td>
                <td>
                  <button
                    className="button button-ghost"
                    onClick={() =>
                      setEditing({
                        id: provider.id,
                        name: provider.name,
                        kind: provider.kind,
                        base_url: provider.base_url ?? "",
                        api_key: "",
                        model: provider.model ?? "",
                        num_ctx: provider.num_ctx ?? defaults.num_ctx,
                        send_num_ctx: provider.send_num_ctx ?? false,
                        temperature: provider.temperature ?? defaults.temperature,
                        max_tokens: provider.max_tokens?.toString() ?? "",
                        top_p: provider.top_p?.toString() ?? "",
                        model_contexts_text: formatContexts(provider.model_contexts ?? {}),
                        approval_policy: provider.approval_policy ?? "",
                        thinking: provider.thinking ?? "",
                      })
                    }
                  >
                    Edit
                  </button>
                  <button
                    className="button button-ghost"
                    style={{ color: "var(--color-danger)" }}
                    onClick={async () => {
                      await api.deleteProvider(provider.id);
                      await refresh();
                      window.dispatchEvent(new Event("coach.providers-changed"));
                    }}
                  >
                    Delete
                  </button>
                </td>
              </tr>
            ))}
            {providers.length === 0 && (
              <tr>
                <td colSpan={5}>No providers yet — add one above.</td>
              </tr>
            )}
          </tbody>
        </table>
      </div>

      <div className="card">
        <h3 className="card-title">Mistral Vibe: default model</h3>
        <p className="stat-label">
          The Mistral Vibe CLI picks its default model via the{" "}
          <code>active_model</code> entry in its own configuration file
          {vibePath ? <span> (<code>{vibePath}</code>)</span> : null}. Coach calls pass{" "}
          <code>--model</code> from the provider profile when one is set — that overrides{" "}
          <code>active_model</code> for the call without saving it. This entry remains the
          fallback for providers without a model and the default for interactive{" "}
          <code>vibe</code> sessions outside the Coach. Here you can read and overwrite it.
        </p>
        <div className="field-row">
          {vibeModels.length > 0 && (
            <select
              className="select"
              style={{ flex: 1, minWidth: 300 }}
              value={vibeCustom || !vibeModels.some((m) => m.id === vibeModel) ? "__custom__" : vibeModel}
              onChange={(e) => {
                if (e.target.value === "__custom__") {
                  setVibeCustom(true);
                } else {
                  setVibeCustom(false);
                  setVibeModel(e.target.value);
                  setVibeStatus(null);
                }
              }}
              aria-label="Mistral Vibe model"
              title="Dynamically loaded from the Vibe model catalog; ctx = context window"
            >
              {vibeModels.map((m) => (
                <option key={m.id} value={m.id}>
                  {m.label}
                  {m.num_ctx ? ` · ctx ${m.num_ctx.toLocaleString()}` : ""}
                </option>
              ))}
              <option value="__custom__">
                {vibeModel && !vibeModels.some((m) => m.id === vibeModel)
                  ? `${vibeModel} (custom)`
                  : "Custom…"}
              </option>
            </select>
          )}
          {(vibeCustom || vibeModels.length === 0 || !vibeModels.some((m) => m.id === vibeModel)) && (
            <input
              className="text-input"
              style={{ flex: 1, fontFamily: "var(--font-mono)", minWidth: 300 }}
              placeholder="e.g. mistral-small-latest"
              value={vibeModel}
              onChange={(event) => {
                setVibeModel(event.target.value);
                setVibeStatus(null);
                if (vibeModels.some((m) => m.id === event.target.value)) setVibeCustom(false);
              }}
              aria-label="Mistral Vibe model"
            />
          )}
          <button
            className="button button-primary"
            disabled={!vibeModel.trim()}
            onClick={() => void saveVibeModel()}
          >
            Apply
          </button>
          <button className="button button-ghost" onClick={() => void refresh()}>
            Reload
          </button>
        </div>
        {vibeStatus && <p className="stat-label">{vibeStatus}</p>}
      </div>

      <div className="card">
        <h3 className="card-title">Visualization: spaCy render services</h3>
        <p className="stat-label">
          A render service is a local Python process that loads a spaCy model
          and draws documents as displaCy graphics (entities, dependency
          trees, spans). It is used by the “Visualize” page and the “.spacy”
          export. Start it with a model path (installed spaCy pipeline, e.g. a
          package or a trained pipeline folder) — one click on “Start
          service”. Several models can run in parallel; when the server
          stops, the services end too.
        </p>
        <div className="field-row">
          <input
            className="text-input"
            style={{ minWidth: 280, fontFamily: "var(--font-mono)" }}
            value={modelPath}
            onChange={(event) => setModelPath(event.target.value)}
            placeholder="en_core_web_sm or /path/to/pipeline-folder"
            aria-label="spaCy model path"
          />
          <button className="button button-primary" onClick={() => void spawnWorker()}>
            Start service
          </button>
        </div>
        <div className="field-row">
          {[
            "en_core_web_sm",
            "en_core_web_md",
            "en_core_web_lg",
            "de_core_news_md",
            "de_core_news_lg",
          ].map((preset) => (
            <button
              key={preset}
              className="button button-ghost"
              onClick={() => setModelPath(preset)}
            >
              {preset}
            </button>
          ))}
        </div>
        <table className="table">
          <thead>
            <tr>
              <th>Model</th>
              <th>Status</th>
              <th>PID</th>
              <th>Started</th>
            </tr>
          </thead>
          <tbody>
            {workers.map((worker) => (
              <tr key={worker.id}>
                <td className="cell-mono">{worker.model_path}</td>
                <td>
                  <span className={statusBadge(worker.status)}>{worker.status}</span>
                </td>
                <td className="num">{worker.pid ?? "—"}</td>
                <td>{shortDate(worker.started_at)}</td>
              </tr>
            ))}
            {workers.length === 0 && (
              <tr>
                <td colSpan={4}>No workers running.</td>
              </tr>
            )}
          </tbody>
        </table>
      </div>

      <div className="card">
        <h3 className="card-title">Workspace &amp; appearance</h3>
        <p className="stat-label">
          The embedded Vibe agent and terminal are always scoped to the
          workspace directory coach-api was started with (override with
          COACH_WORKSPACE); no host-wide access. Theme: use the toggle in the
          top bar; docks, theme and provider choice persist locally.
        </p>
      </div>
    </div>
  );
}
