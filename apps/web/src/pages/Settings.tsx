import { useCallback, useEffect, useState } from "react";

import { api, Provider, RenderWorker } from "../api/client";
import { shortDate, statusBadge } from "../format";

const PROVIDER_PRESETS: Array<{ label: string; kind: Provider["kind"]; base_url: string; model: string }> = [
  { label: "Mistral API", kind: "openai_compatible", base_url: "https://api.mistral.ai/v1", model: "mistral-small-latest" },
  { label: "Ollama (local)", kind: "openai_compatible", base_url: "http://localhost:11434/v1", model: "llama3.1" },
  { label: "LM Studio (local)", kind: "openai_compatible", base_url: "http://localhost:1234/v1", model: "" },
  { label: "llama.cpp server (local)", kind: "openai_compatible", base_url: "http://localhost:8081/v1", model: "" },
  { label: "Mistral Vibe CLI", kind: "vibe", base_url: "", model: "" },
];

type FormState = {
  id?: string;
  name: string;
  kind: Provider["kind"];
  base_url: string;
  api_key: string;
  model: string;
};

const EMPTY_FORM: FormState = {
  name: "",
  kind: "openai_compatible",
  base_url: "https://api.mistral.ai/v1",
  api_key: "",
  model: "mistral-small-latest",
};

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
            <input
              className="text-input"
              style={{ flex: 1, fontFamily: "var(--font-mono)" }}
              placeholder="Model"
              value={form.model}
              onChange={(event) => set({ model: event.target.value })}
              aria-label="Model"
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
        </>
      )}
      {form.kind === "vibe" && (
        <p className="stat-label">
          Spawns the <code>vibe</code> CLI in a workspace-scoped PTY. The binary
          must be on PATH or set via <code>COACH_VIBE_BIN</code>.
        </p>
      )}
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
  const [editing, setEditing] = useState<FormState | null>(null);
  const [testResult, setTestResult] = useState<Record<string, string>>({});
  const [workers, setWorkers] = useState<RenderWorker[]>([]);
  const [modelPath, setModelPath] = useState("en_core_web_sm");
  const [error, setError] = useState<string | null>(null);
  const [vibeModel, setVibeModel] = useState("");
  const [vibePath, setVibePath] = useState<string | null>(null);
  const [vibeStatus, setVibeStatus] = useState<string | null>(null);

  const refresh = useCallback(async () => {
    try {
      setError(null);
      const [p, w] = await Promise.all([api.listProviders(), api.listWorkers()]);
      setProviders(p.providers);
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

  const saveProvider = async (form: FormState) => {
    try {
      await api.upsertProvider({
        id: form.id,
        name: form.name.trim(),
        kind: form.kind,
        base_url: form.base_url.trim() || undefined,
        api_key: form.api_key || undefined,
        model: form.model.trim() || undefined,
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
              onClick={() => setEditing({ ...EMPTY_FORM })}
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
          The Mistral Vibe CLI picks its model via the{" "}
          <code>active_model</code> entry in its own configuration file
          {vibePath ? <span> (<code>{vibePath}</code>)</span> : null}. Here you can
          read and overwrite that model — it then applies to chat and headless
          calls of the Vibe agent (e.g. <code>vibe -p …</code>). The CLI itself
          has no <code>--model</code> switch, so the Coach writes directly into
          the configuration.
        </p>
        <div className="field-row">
          <input
            className="text-input"
            style={{ flex: 1, fontFamily: "var(--font-mono)", minWidth: 300 }}
            placeholder="e.g. mistral-small-latest"
            value={vibeModel}
            onChange={(event) => {
              setVibeModel(event.target.value);
              setVibeStatus(null);
            }}
            aria-label="Mistral Vibe model"
          />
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
