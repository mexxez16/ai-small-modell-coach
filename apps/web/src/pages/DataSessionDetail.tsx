import { useCallback, useEffect, useState } from "react";
import { Link, useParams } from "react-router-dom";
import { api, type DataSession, type DataRun } from "../api/client";
import HelpBubble from "../components/HelpBubble";
import { shortDate, statusBadge } from "../format";

const STAGE_HINTS: Record<string, string> = {
  structured_import: "Structured JSON import (entities/relations → items)",
  chunk: "Text chunking of a source",
  ai_annotate: "AI annotation (OpenAI-compatible provider)",
  export: "Per-head JSONL artifacts",
};

/** Detail page of one training-data session: its runs, plus creating new
 * pipeline runs bound to the session. */
export default function DataSessionDetail() {
  const { id } = useParams<{ id: string }>();
  const [session, setSession] = useState<DataSession | null>(null);
  const [runs, setRuns] = useState<DataRun[]>([]);
  const [runName, setRunName] = useState("");
  const [assignId, setAssignId] = useState("");
  const [orphans, setOrphans] = useState<DataRun[]>([]);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const refresh = useCallback(async () => {
    if (!id) return;
    try {
      const [s, r] = await Promise.all([
        api.listDataSessions().then((all) => all.find((x) => x.id === id) ?? null),
        api.listDataSessionRuns(id),
      ]);
      setSession(s);
      setRuns(r);
      setError(null);
      // Alle weiteren Runs (jede Session) können hier zugeordnet werden.
      const all = await api.listDataRuns();
      setOrphans(all.filter((x) => x.id && x.session_id !== id));
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    }
  }, [id]);

  useEffect(() => {
    void refresh();
  }, [refresh]);

  const createRun = async (preset: string) => {
    if (!id || !runName.trim()) return;
    setBusy(true);
    try {
      const stages = preset === "import" ? [{ kind: "structured_import" as const, config: {} }, { kind: "export" as const, config: {} }] : [];
      await api.createDataRun(runName.trim(), id, stages);
      setRunName("");
      await refresh();
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  const executeRun = async (runId: string) => {
    setBusy(true);
    try {
      await api.executeDataRun(runId);
      await refresh();
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  if (!session) {
    return <div className="empty-state">{error ?? "Loading…"}</div>;
  }

  return (
    <div className="page-stack">
      <div className="page-header">
        <h1>
          Session: {session.name} <HelpBubble helpId="data-runs.pipeline" />
        </h1>
        <p>{session.notes || "Curation session"}</p>
      </div>

      {error && <div className="form-error">{error}</div>}

      <div className="card">
        <h3 className="card-title">Create a run in this session</h3>
        <div className="field-row" style={{ flexWrap: "wrap", gap: 8 }}>
          <input
            className="input"
            placeholder="Run name, e.g. curation-v1"
            value={runName}
            onChange={(e) => setRunName(e.target.value)}
            style={{ width: 280 }}
          />
          <button
            className="button button-primary"
            disabled={busy || !runName.trim()}
            onClick={() => void createRun("import")}
            title="Stages: structured import + export — freely configurable in the run editor"
          >
            Create with import pipeline
          </button>
          <button
            className="button"
            disabled={busy || !runName.trim()}
            onClick={() => void createRun("empty")}
          >
            Create empty run
          </button>
        </div>
      </div>

      <div className="card">
        <h3 className="card-title">Assign an existing run</h3>
        <div className="field-row" style={{ flexWrap: "wrap", gap: 8 }}>
          <select
            className="select"
            value={assignId}
            onChange={(e) => setAssignId(e.target.value)}
            aria-label="Choose an existing run"
            style={{ width: 320 }}
          >
            <option value="">— choose a run —</option>
            {orphans.map((r) => (
              <option key={r.id} value={r.id}>
                {r.name}
              </option>
            ))}
          </select>
          <button
            className="button button-primary"
            disabled={!assignId || busy}
            onClick={async () => {
              if (!assignId) return;
              setBusy(true);
              try {
                await api.updateDataRun(assignId, { session_id: id });
                setAssignId("");
                await refresh();
              } finally {
                setBusy(false);
              }
            }}
          >
            Assign
          </button>
        </div>
      </div>

      <div className="card">
        <table className="table">
          <thead>
          <tr>
            <th>Run</th>
            <th>Status</th>
            <th>Stages</th>
            <th>Dataset</th>
            <th>Updated</th>
            <th />
          </tr>
        </thead>
        <tbody>
          {runs.length === 0 && (
            <tr>
              <td colSpan={6}>No runs in this session yet.</td>
            </tr>
          )}
          {runs.map((run) => (
            <tr key={run.id}>
              <td>{run.name}</td>
              <td>
                <span className={statusBadge(run.status)}>{run.status}</span>
              </td>
              <td className="cell-mono">
                {Array.isArray(run.stages)
                  ? run.stages.map((s) => s.kind).join(" → ")
                  : "—"}
              </td>
              <td>
                {run.dataset_id ? (
                  <Link to={`/training-data/runs/${run.id}`}>
                    {run.dataset_id.slice(0, 8)}…
                  </Link>
                ) : (
                  "—"
                )}
              </td>
              <td>{shortDate(run.updated_at)}</td>
              <td>
                <div className="field-row" style={{ gap: 6, marginBottom: 0 }}>
                  <Link className="button" to={`/training-data/runs/${run.id}`}>
                    Open pipeline
                  </Link>
                  <button
                    className="button button-primary"
                    disabled={busy}
                    onClick={() => void executeRun(run.id)}
                  >
                    Execute
                  </button>
                </div>
              </td>
            </tr>
          ))}
        </tbody>
        </table>
      </div>

      <p className="stat-label" style={{ marginTop: 8 }}>
        Stage-Arten: {Object.entries(STAGE_HINTS).map(([k, v]) => `${k} — ${v}`).join(" · ")}
      </p>
    </div>
  );
}
