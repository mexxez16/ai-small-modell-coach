import { useCallback, useEffect, useState } from "react";

import { api, AssistantProfile, AssistantProposal } from "../api/client";
import { shortDate } from "../format";

type DatasetProfile = {
  dataset_id: string;
  name: string;
  items: number;
  by_kind: Record<string, number>;
  by_label: Record<string, number>;
  items_without_text: number;
  duplicate_texts: number;
};

type SpacyInfo = {
  python: string;
  installed: boolean;
  spacy_version?: string | null;
  installed_models?: string[];
  error?: string | null;
};

const KNOWN_TOOLS = [
  { id: "docs_search", label: "Docs search (docs_search)" },
  { id: "get_data_profile", label: "Data profile (get_data_profile)" },
  { id: "get_app_status", label: "App-Status (get_app_status)" },
  { id: "get_run_status", label: "Run-Status (get_run_status)" },
  { id: "propose_step_config", label: "Suggest step config" },
  { id: "propose_goal", label: "Suggest training goal" },
  { id: "handoff", label: "Hand off (handoff)" },
];

export default function Assistant() {
  const [error, setError] = useState<string | null>(null);
  const [profiles, setProfiles] = useState<AssistantProfile[]>([]);
  const [drafts, setDrafts] = useState<Record<string, AssistantProfile>>({});
  const [savedNote, setSavedNote] = useState<string | null>(null);
  const [defaultProvider, setDefaultProvider] = useState<string | null>(null);
  const [defaultOptions, setDefaultOptions] = useState<Array<{ id: string; name: string; model: string | null }>>([]);
  const [proposals, setProposals] = useState<AssistantProposal[]>([]);
  const [profile, setProfile] = useState<DatasetProfile[] | null>(null);
  const [spacy, setSpacy] = useState<SpacyInfo | null>(null);
  const [mirrorVersions, setMirrorVersions] = useState<string[]>([]);
  const [sandboxInfo, setSandboxInfo] = useState<{ setting: string; mode: string; reason: string } | null>(null);
  const [docsVersion, setDocsVersion] = useState("v3.8.3");
  const [docQuery, setDocQuery] = useState("");
  const [docHits, setDocHits] = useState<Array<{ file: string; snippet: string }>>([]);

  const refresh = useCallback(async () => {
    try {
      setError(null);
      const [p, pr, prof, def] = await Promise.all([
        api.assistantProfiles(),
        api.assistantProposals(),
        api.assistantDataProfile(),
        api.getAssistantDefault(),
      ]);
      setProfiles(p.profiles);
      setDrafts(Object.fromEntries(p.profiles.map((x) => [x.id, { ...x, allowed_tools: [...x.allowed_tools], starter_prompts: [...x.starter_prompts] }])));
      setProposals(pr.proposals);
      setProfile(prof.datasets);
      setDefaultProvider(def.default_assistant);
      setDefaultOptions(def.providers);
      const st = await api.assistantStatus();
      setMirrorVersions(st.docs_mirror_versions);
      setSandboxInfo(st.sandbox ?? null);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    }
  }, []);

  useEffect(() => {
    void refresh();
  }, [refresh]);

  const draftFor = (id: string) => drafts[id] ?? profiles.find((p) => p.id === id);

  const patchDraft = (id: string, patch: Partial<AssistantProfile>) =>
    setDrafts((all) => ({ ...all, [id]: { ...(all[id] ?? profiles.find((p) => p.id === id)!), ...patch } }));

  const saveProfile = async (id: string) => {
    const draft = drafts[id];
    if (!draft) return;
    try {
      setError(null);
      setSavedNote(null);
      await api.putAssistantProfile(id, {
        ...draft,
        starter_prompts: draft.starter_prompts.filter((line) => line.trim()),
      });
      setSavedNote(`Profile "${draft.name}" saved.`);
      await refresh();
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    }
  };

  const saveDefault = async (id: string | null) => {
    try {
      setError(null);
      await api.setAssistantDefault(id);
      await refresh();
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    }
  };

  const probeSpacy = async () => {
    try {
      setSpacy(await api.assistantSpacyStatus());
    } catch (err) {
      setSpacy({ python: "python3", installed: false, error: err instanceof Error ? err.message : String(err) });
    }
  };

  const pullDocs = async () => {
    setError(null);
    try {
      await api.assistantDocsPull(docsVersion.trim());
      const st = await api.assistantStatus();
      setMirrorVersions(st.docs_mirror_versions);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    }
  };

  const searchDocs = async () => {
    setError(null);
    try {
      const res = await api.assistantDocsSearch(docQuery);
      setDocHits(res.matches);
    } catch (err) {
      setDocHits([]);
      setError(err instanceof Error ? err.message : String(err));
    }
  };

  const decide = async (id: string, accept: boolean) => {
    try {
      if (accept) await api.assistantAcceptProposal(id);
      else await api.assistantRejectProposal(id);
      await refresh();
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    }
  };

  return (
    <div className="page-stack">
      <div className="page-header">
        <h1>Assistants</h1>
        <p>
          Configuration of the three assistant profiles handled in the chat
          dock: “Small Model Coach” (organizer with routing), “Data” (training
          data) and “Finetuning” (sessions/runs/models). An assistant never
          changes anything itself — proposals land in the queue below.
        </p>
      </div>

      {error && <div className="form-error">{error}</div>}

      <div className="card">
        <h3 className="card-title">Model for the assistants</h3>
        {defaultOptions.length === 0 ? (
          <p className="stat-label" style={{ margin: 0 }}>
            No OpenAI-compatible provider yet — create one in Settings → Chat
            providers first.
          </p>
        ) : (
          <div className="field-row">
            <select
              className="select"
              value={defaultProvider ?? ""}
              onChange={(event) => void saveDefault(event.target.value || null)}
              aria-label="Default provider for assistants"
            >
              <option value="">— automatic (first provider) —</option>
              {defaultOptions.map((provider) => (
                <option key={provider.id} value={provider.id}>
                  {provider.name}
                  {provider.model ? ` · ${provider.model}` : ""}
                </option>
              ))}
            </select>
          </div>
        )}
      </div>

      {profiles.map((profile) => {
        const draft = draftFor(profile.id)!;
        return (
          <div key={profile.id} className="card">
            <h3 className="card-title">{profile.name}</h3>
            <p className="stat-label">{profile.description}</p>
            <div className="field-row">
              <label className="stat-label" style={{ minWidth: 120 }}>System prompt</label>
              <textarea
                className="text-input"
                style={{ flex: 1, minHeight: 90, fontFamily: "var(--font-mono)" }}
                value={draft.system_prompt}
                onChange={(event) => patchDraft(profile.id, { system_prompt: event.target.value })}
                aria-label={`System prompt ${profile.name}`}
              />
            </div>
            <div className="field-row">
              <label className="stat-label" style={{ minWidth: 120 }}>Tools</label>
              <div style={{ display: "flex", gap: 10, flexWrap: "wrap" }}>
                {KNOWN_TOOLS.map((tool) => (
                  <label key={tool.id} style={{ display: "flex", gap: 4, alignItems: "center" }}>
                    <input
                      type="checkbox"
                      checked={draft.allowed_tools.includes(tool.id)}
                      onChange={(event) =>
                        patchDraft(profile.id, {
                          allowed_tools: event.target.checked
                            ? [...draft.allowed_tools, tool.id]
                            : draft.allowed_tools.filter((t) => t !== tool.id),
                        })
                      }
                    />
                    <span>{tool.label}</span>
                  </label>
                ))}
              </div>
            </div>
            <div className="field-row">
              <label className="stat-label" style={{ minWidth: 120 }}>Start prompts</label>
              <textarea
                className="text-input"
                style={{ flex: 1, minHeight: 70, fontFamily: "var(--font-mono)" }}
                value={draft.starter_prompts.join("\n")}
                onChange={(event) => patchDraft(profile.id, { starter_prompts: event.target.value.split("\n") })}
                aria-label={`Start prompts ${profile.name}`}
                placeholder="One line per chip"
              />
            </div>
            <div className="field-row">
              <button className="button button-primary" onClick={() => void saveProfile(profile.id)}>
                Save
              </button>
              <button className="button button-ghost" onClick={() => patchDraft(profile.id, { ...profile })}>
                Reset
              </button>
            </div>
          </div>
        );
      })}
      {savedNote && <p className="form-notice">{savedNote}</p>}

      <div className="card">
        <h3 className="card-title">Proposals ({proposals.length})</h3>
        {proposals.length === 0 && (
          <p className="stat-label" style={{ margin: 0 }}>No open proposals.</p>
        )}
        {proposals.map((proposal) => (
          <div key={proposal.id} style={{ border: "1px solid var(--border)", borderRadius: 8, padding: 12, marginBottom: 10 }}>
            <div className="field-row">
              <b>{proposal.summary}</b>
              <span className="stat-label">{shortDate(proposal.created_at)}</span>
              <span className="badge badge-neutral">{proposal.kind}</span>
            </div>
            <pre style={{ fontSize: "var(--text-xs)", background: "var(--surface-alt, rgba(127,127,127,0.1))", padding: 8, borderRadius: 6, overflowX: "auto", maxHeight: 220 }}>
              {JSON.stringify(proposal.payload, null, 2)}
            </pre>
            <div className="field-row">
              <button className="button button-primary" onClick={() => void decide(proposal.id, true)}>Accept</button>
              <button className="button" onClick={() => void decide(proposal.id, false)}>Reject</button>
            </div>
          </div>
        ))}
      </div>

      <div className="card" style={{ marginBottom: 16 }}>
        <h3 className="card-title">Data profile</h3>
        {profile === null && <p className="stat-label">Loading…</p>}
        {profile?.length === 0 && <p className="stat-label" style={{ margin: 0 }}>No datasets yet.</p>}
        {profile?.map((dataset) => (
          <div key={dataset.dataset_id} style={{ marginBottom: 12 }}>
            <b>{dataset.name}</b>{" "}
            <span className="stat-label">
              {dataset.items} Items · no text: {dataset.items_without_text} · duplicates: {dataset.duplicate_texts}
            </span>
            <div style={{ display: "flex", gap: 6, flexWrap: "wrap", marginTop: 4 }}>
              {Object.entries(dataset.by_kind).map(([kind, count]) => (
                <span key={kind} className="badge badge-neutral">{kind}: {count}</span>
              ))}
            </div>
          </div>
        ))}
      </div>

      <div className="card">
        <h3 className="card-title">spaCy environment &amp; docs mirror</h3>
        <div className="field-row">
          <button className="button button-ghost" onClick={() => void probeSpacy()}>Check spaCy</button>
        </div>
        {spacy && (
          <p className="stat-label" style={{ marginBottom: 12 }}>
            spaCy environment ({spacy.python}):{" "}
            {spacy.installed
              ? `installed, version ${spacy.spacy_version ?? "?"}, models: ${spacy.installed_models?.join(", ") || "none"}`
              : `not installed${spacy.error ? ` (${spacy.error})` : ""} — advice without a spaCy basis remains possible`}
          </p>
        )}
        <p className="stat-label">
          Pull a docs version as a local mirror so the assistants can look up
          details — even without installed spaCy. Versions: {mirrorVersions.length ? mirrorVersions.join(", ") : "none"}
        </p>
        <div className="field-row">
          <input
            className="text-input"
            style={{ fontFamily: "var(--font-mono)", minWidth: 160 }}
            value={docsVersion}
            onChange={(event) => setDocsVersion(event.target.value)}
            aria-label="spaCy docs version"
          />
          <button className="button button-primary" onClick={() => void pullDocs()}>Mirror docs</button>
        </div>
        <div className="field-row" style={{ marginTop: 8 }}>
          <input
            className="text-input"
            style={{ flex: 1 }}
            placeholder="Search the docs (e.g. textcat_multilabel)"
            value={docQuery}
            onChange={(event) => setDocQuery(event.target.value)}
            aria-label="Docs search"
          />
          <button className="button button-ghost" disabled={!mirrorVersions.length || !docQuery.trim()} onClick={() => void searchDocs()}>
            Search
          </button>
        </div>
        {docHits.map((hit, index) => (
          <p key={index} className="stat-label" style={{ margin: "4px 0" }}>
            <code>{hit.file}</code>: {hit.snippet}
          </p>
        ))}
      </div>

      <div className="card">
        <h3 className="card-title">Security — assistant sandbox</h3>
        {sandboxInfo ? (
          <p className="stat-label" style={{ margin: 0 }}>
            {sandboxInfo.mode === "on" ? (
              <span className="badge badge-success">Sandbox active</span>
            ) : (
              <span className="badge badge-warning">Sandbox off</span>
            )}{" "}
            Local agent CLIs used by the in-app assistant (Vibe etc.) run inside
            strands-agents/box under a default-deny policy: app code read-only, only the
            data dir writable, network limited to the configured LLM providers, credentials
            injected outside the agent process.{" "}
            <span title={sandboxInfo.reason}>({sandboxInfo.reason})</span>
          </p>
        ) : (
          <p className="stat-label">Loading…</p>
        )}
      </div>
    </div>
  );
}
