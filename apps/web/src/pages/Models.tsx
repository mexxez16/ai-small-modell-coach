import { useEffect, useMemo, useState } from "react";
import { api, ModelEntry } from "../api/client";
import HelpBubble from "../components/HelpBubble";
import FsBrowser from "../components/FsBrowser";

type CatalogRow = {
  id: string;
  name: string;
  path: string;
  kind: "shipped" | "local" | "finetuned";
  run_id?: string | null;
  created_at?: string;
};

/** Model catalog: every spaCy pipeline that can be trained/filtered —
 * registry entries (user-added, persisted), fake the workspace scan
 * (auto discovered on disk), and the finetuned outputs of runs. */
export default function ModelsPage() {
  const [entries, setEntries] = useState<ModelEntry[]>([]);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [search, setSearch] = useState("");
  const [kindFilter, setKindFilter] = useState("");

  const [newName, setNewName] = useState("");
  const [newPath, setNewPath] = useState("");
  const [newKind, setNewKind] = useState("local");
  const [browsing, setBrowsing] = useState(false);

  const refresh = async () => {
    try {
      setError(null);
      setEntries(await api.listModels());
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    }
  };
  useEffect(() => {
    void refresh();
  }, []);

  const addModel = async () => {
    try {
      setError(null);
      await api.createModel(newName.trim(), newPath.trim(), newKind);
      setNewName("");
      setNewPath("");
      setNotice(`Model "${newName.trim()}" registered.`);
      await refresh();
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    }
  };

  const removeModel = async (id: string) => {
    try {
      await api.deleteModel(id);
      setNotice("Model removed.");
      await refresh();
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    }
  };

  const visible = useMemo(() => {
    let list: CatalogRow[] = entries.map((e) => ({
      id: e.id,
      name: e.name,
      path: e.path,
      kind: e.kind,
      run_id: e.run_id,
      created_at: e.created_at,
    }));
    if (search.trim()) {
      const s = search.trim().toLowerCase();
      list = list.filter(
        (e) => e.name.toLowerCase().includes(s) || e.path.toLowerCase().includes(s),
      );
    }
    if (kindFilter) list = list.filter((e) => e.kind === kindFilter);
    return [...list].sort((a, b) => a.name.localeCompare(b.name));
  }, [entries, search, kindFilter]);

  return (
    <div className="page-stack">
      <div className="page-header">
        <h1>Models</h1>
        <p>
          spaCy pipelines ready for fine-tuning: registered models (path or
          hub name) plus finetuned results from runs.
        </p>
      </div>

      {error && <div className="form-error">{error}</div>}
      {notice && <div className="form-notice">{notice}</div>}

      <div className="card">
        <h3 className="card-title">
          Register a model <HelpBubble helpId="models.register" />
        </h3>
        <div className="field-row" style={{ flexWrap: "wrap", gap: 8 }}>
          <input
            className="text-input"
            placeholder="Display name, e.g. english-small"
            value={newName}
            onChange={(e) => setNewName(e.target.value)}
            style={{ width: 200 }}
          />
          <input
            className="text-input"
            placeholder="Path or model name (e.g. en_core_web_sm)"
            value={newPath}
            onChange={(e) => setNewPath(e.target.value)}
            style={{ width: 280, fontFamily: "var(--font-mono)" }}
          />
          <select
            className="select"
            value={newKind}
            onChange={(e) => setNewKind(e.target.value)}
            aria-label="Model type"
          >
            <option value="local">Local (path)</option>
            <option value="shipped">Installed (spaCy Hub)</option>
            <option value="finetuned">Finetuned</option>
          </select>
          <button className="button" onClick={() => setBrowsing(true)} title="Pick a path in the file system">
            Browse…
          </button>
          <button
            className="button button-primary"
            disabled={!newName.trim() || !newPath.trim()}
            onClick={() => void addModel()}
          >
            Add
          </button>
          <FsBrowser
            open={browsing}
            pick="dir"
            onPick={(p) => {
              setNewPath(p);
              if (!newName.trim()) setNewName(p.split("/").filter(Boolean).pop() ?? p);
            }}
            onClose={() => setBrowsing(false)}
          />
        </div>
        <p className="stat-label" style={{ marginTop: 8 }}>
          Open the model folder: the path is listed in the table below — copy
          it and open it in your file manager. Browsers cannot open folders
          directly (security model).
        </p>
      </div>

      <div className="field-row" style={{ flexWrap: "wrap", gap: 8 }}>
        <input
          className="text-input"
          placeholder="Filter by name or path…"
          value={search}
          onChange={(e) => setSearch(e.target.value)}
          style={{ width: 220 }}
        />
        <select
          className="select"
          value={kindFilter}
          onChange={(e) => setKindFilter(e.target.value)}
          aria-label="Type filter"
        >
          <option value="">Type: all</option>
          <option value="local">Local</option>
          <option value="shipped">Installed</option>
          <option value="finetuned">Finetuned</option>
        </select>
      </div>

      <div className="card">
        <table className="table">
          <thead>
            <tr>
              <th>Name</th>
              <th>Type</th>
              <th>Path</th>
              <th>Source (run)</th>
              <th></th>
            </tr>
          </thead>
          <tbody>
            {visible.map((model) => (
              <tr key={model.id}>
                <td style={{ fontWeight: 600 }}>{model.name}</td>
                <td>
                  <span className="badge badge-neutral">{model.kind}</span>
                </td>
                <td
                  className="cell-mono is-clickable"
                  title="Click to copy"
                  onClick={() => {
                    void navigator.clipboard?.writeText(model.path);
                    setNotice("Path copied.");
                  }}
                >
                  {model.path}
                </td>
                <td className="cell-mono">
                  {model.run_id ? `${model.run_id.slice(0, 8)}…` : "—"}
                </td>
                <td>
                  <button className="button button-ghost" onClick={() => void removeModel(model.id)}>
                    Remove
                  </button>
                </td>
              </tr>
            ))}
            {visible.length === 0 && (
              <tr>
                <td colSpan={5}>No models registered.</td>
              </tr>
            )}
          </tbody>
        </table>
      </div>
    </div>
  );
}
