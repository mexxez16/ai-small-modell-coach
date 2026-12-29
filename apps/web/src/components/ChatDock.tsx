import { useCallback, useEffect, useMemo, useRef, useState } from "react";

import { api, AssistantProfile, AssistantStreamEvent, ProviderModel } from "../api/client";
import { ChatMessage, latestSession, listSessions, newSessionId, titleFor, upsertSession } from "./chatStore";
import ChatMarkdown from "./ChatMarkdown";
import { THINKING_LEVELS } from "./chatShared";

type Activity = { kind: "line" | "handoff_card"; text: string; profile?: string; reason?: string; opening?: string };

/** Stable per-assistant hue (design tokens) so chats are visually attributable. */
const PROFILE_TOKENS: Record<string, string> = {
  coach: "var(--color-domain-coach)",
  data: "var(--color-domain-data)",
  finetuning: "var(--color-domain-finetuning)",
};
const PROFILE_FALLBACK = ["#7048e8", "#0c8599", "#d9480f"];
const NEUTRAL_COLOR = "#8a8f98";
/** Translucent wash of a domain hue, theme-aware via color-mix. */
const tint = (color: string, share = 14) => `color-mix(in srgb, ${color} ${share}%, transparent)`;

/**
 * Chat dock: right-side panel, collapsible. Assistant hub with three
 * profiles (Small Model Coach / Data / Finetuning); each profile owns its
 * own thread, prompt, tools and starter chips — all configured in the
 * Workbench. Turns stream NDJSON events from POST /api/assistant/turn.
 */
export default function ChatDock({
  open,
  onClose,
  width,
  onResizeStart,
  demand,
}: {
  open: boolean;
  onClose: () => void;
  width: number;
  onResizeStart: (e: React.PointerEvent) => void;
  /** Sidebar click: open this stored session (identity of the request is `n`). */
  demand?: { sessionId: string; n: number } | null;
}) {
  const [profiles, setProfiles] = useState<AssistantProfile[]>([]);
  const [compatibleProviders, setCompatibleProviders] = useState<
    Array<{ id: string; name: string; kind: string; model?: string | null; num_ctx?: number; model_contexts?: Record<string, number> }>
  >([]);
  const [providerModels, setProviderModels] = useState<Record<string, ProviderModel[]>>({});
  const [providerId, setProviderId] = useState<string>(() => localStorage.getItem("coach.assistantProvider") ?? "");
  const [threadsByProfile, setThreadsByProfile] = useState<Record<string, ChatMessage[]>>({});
  const [activityByProfile, setActivityByProfile] = useState<Record<string, Activity[]>>({});
  const [profileId, setProfileId] = useState<string>("");
  const [sessions, setSessions] = useState<Record<string, string>>({});
  const [input, setInput] = useState("");
  const [busy, setBusy] = useState(false);
  // Zed-artige Leiste: Denk-Tiefe + Genehmigungs-Stufe + Datei-Anhänge.
  const [thinking, setThinking] = useState<string>(() => localStorage.getItem("coach.assistantThinking") ?? "");
  const [approveMode, setApproveMode] = useState<string>(() => localStorage.getItem("coach.assistantApprove") ?? "ask");
  const [attachments, setAttachments] = useState<Array<{ name: string; content: string }>>([]);
  const [inputHeight, setInputHeight] = useState(52);
  const fileInputRef = useRef<HTMLInputElement | null>(null);
  const listRef = useRef<HTMLDivElement>(null);

  const activeProfile = profiles.find((p) => p.id === profileId);
  const messages = useMemo(() => threadsByProfile[profileId] ?? [], [threadsByProfile, profileId]);
  const activity = useMemo(() => activityByProfile[profileId] ?? [], [activityByProfile, profileId]);

  const profileColor = (id: string): string => {
    if (PROFILE_TOKENS[id]) return PROFILE_TOKENS[id];
    const index = profiles.findIndex((p) => p.id === id);
    return index >= 0 ? PROFILE_FALLBACK[index % PROFILE_FALLBACK.length] : NEUTRAL_COLOR;
  };
  const color = profileId ? profileColor(profileId) : NEUTRAL_COLOR;
  const targetColor = (id: string | undefined): string => (id ? profileColor(id) : NEUTRAL_COLOR);

  const setThread = (profile: string, thread: ChatMessage[] | ((prev: ChatMessage[]) => ChatMessage[])) =>
    setThreadsByProfile((all) => ({ ...all, [profile]: typeof thread === "function" ? thread(all[profile] ?? []) : thread }));

  const setActivityLines = (profile: string, lines: Activity[] | ((prev: Activity[]) => Activity[])) =>
    setActivityByProfile((all) => ({ ...all, [profile]: typeof lines === "function" ? lines(all[profile] ?? []) : lines }));

  const refresh = useCallback(async () => {
    try {
      const [res, provs] = await Promise.all([
        api.assistantProfiles(),
        api.listProviders(),
      ]);
      setProfiles(res.profiles);
      setCompatibleProviders(
        provs.providers.map((p) => ({
          id: p.id,
          name: p.name,
          kind: p.kind,
          model: p.model,
          num_ctx: p.num_ctx,
          model_contexts: p.model_contexts,
        })),
      );
      setProfileId((current) => {
        if (current && res.profiles.some((p) => p.id === current)) return current;
        // Fall back to the previous provider-style key, then to `coach`.
        const legacy = localStorage.getItem("coach.chatProvider") ?? "";
        const remembered = localStorage.getItem("coach.assistantProfile") ?? legacy;
        return res.profiles.some((p) => p.id === remembered) ? remembered : res.profiles[0]?.id ?? "";
      });
    } catch (err) {
      setActivityLines(profileId, [{ kind: "line", text: err instanceof Error ? err.message : String(err) }]);
    }
  }, [profileId]);

  // Dynamic model list for the selected provider (cached per provider id).
  useEffect(() => {
    if (!providerId || providerModels[providerId]) return;
    api.listProviderModels(providerId)
      .then((d) => setProviderModels((prev) => ({ ...prev, [providerId]: d.models ?? [] })))
      .catch(() => {});
  }, [providerId, providerModels]);

  /** Switch the selected provider's model (persisted via Settings upsert; patch-safe). */
  const switchProviderModel = async (modelId: string) => {
    const p = compatibleProviders.find((x) => x.id === providerId);
    if (!p || !modelId) return;
    const entry = (providerModels[providerId] ?? []).find((m) => m.id === modelId);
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
      setCompatibleProviders(
        (d.providers ?? []).map((x) => ({
          id: x.id,
          name: x.name,
          kind: x.kind,
          model: x.model,
          num_ctx: x.num_ctx,
          model_contexts: x.model_contexts,
        })),
      );
    } catch (err) {
      setActivityLines(profileId, [{ kind: "line", text: err instanceof Error ? err.message : String(err) }]);
    }
  };

  useEffect(() => {
    if (!open) return;
    void refresh();
    // Intentionally only on open; profile switches refresh explicitly below.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [open]);

  const switchProfile = (id: string, prefill?: string) => {
    setProfileId(id);
    localStorage.setItem("coach.assistantProfile", id);
    setActivityLines(id, []);
    if (prefill) {
      // Handoff: fresh context, the opening question leads.
      setSessions((all) => ({ ...all, [id]: newSessionId() }));
      setThreadsByProfile((all) => ({ ...all, [id]: [] }));
      setInput(prefill);
      return;
    }
    // Otherwise continue the most recent stored session for this profile.
    const recent = latestSession(id);
    setSessions((all) => ({ ...all, [id]: recent?.id ?? newSessionId() }));
    setThreadsByProfile((all) => ({ ...all, [id]: recent?.messages ?? [] }));
  };

  const newChat = () => {
    if (!profileId) return;
    setSessions((all) => ({ ...all, [profileId]: newSessionId() }));
    setThreadsByProfile((all) => ({ ...all, [profileId]: [] }));
    setActivityLines(profileId, []);
    setInput("");
  };

  /** Open a stored session picked in the sidebar CHATS section. */
  useEffect(() => {
    if (!demand) return;
    const session = listSessions().find((s) => s.id === demand.sessionId);
    if (!session) return;
    setProfileId(session.profileId);
    localStorage.setItem("coach.assistantProfile", session.profileId);
    setSessions((all) => ({ ...all, [session.profileId]: session.id }));
    setThreadsByProfile((all) => ({ ...all, [session.profileId]: session.messages }));
    setActivityLines(session.profileId, []);
  }, [demand]);

  const confirmHandoff = (card: NonNullable<Activity["kind"] extends never ? never : Activity> & { profile: string }) => {
    const target = card.profile;
    switchProfile(target, card.opening || "");
  };

  const send = async () => {
    const text = input.trim();
    if (!text || busy || !profileId) return;
    const profile = profileId;
    const history = threadsByProfile[profile] ?? [];
    const attachmentPrefix = attachments.length
      ? attachments.map((a) => "[Datei " + a.name + "]\n" + a.content).join("\n\n") + "\n\n"
      : "";
    const content = attachmentPrefix + text;
    const next = [...history, { role: "user" as const, text }];
    const sid = sessions[profile] ?? newSessionId();
    setSessions((all) => ({ ...all, [profile]: sid }));
    setThread(profile, next);
    setInput("");
    setBusy(true);
    setActivityLines(profile, []);
    let finalReply = "";
    try {
      await api.assistantTurn(
        profileId,
        next.map((m, i) => ({ role: m.role, content: i === next.length - 1 ? content : m.text })),
        (event: AssistantStreamEvent) => {
        switch (event.type) {
          case "tool":
            setActivityLines(profile, (lines) => [
              ...lines,
              { kind: "line", text: `Runde ${event.round}: ${event.tool}${"query" in event && event.query ? ` (${event.query})` : ""} — ${event.ok ? "erledigt" : "fehlgeschlagen"}` },
            ]);
            break;
          case "thinking":
            if (event.text.trim()) {
              setActivityLines(profile, (lines) => [...lines, { kind: "line", text: event.text.trim() }]);
            }
            break;
          case "handoff":
            setActivityLines(profile, (lines) => [
              ...lines,
              { kind: "handoff_card", text: event.opening || "The assistant proposes a handoff.", profile: event.profile, reason: event.reason, opening: event.opening },
            ]);
            break;
          case "final":
            finalReply = event.reply;
            break;
        }
        },
        providerId,
        thinking,
      );
      setThread(profile, (prev) => [...prev, { role: "assistant", text: finalReply || "(empty reply)" }]);
      // Trigger key kept backend-parity: coach-api replies with the German
      // phrase (assistant.rs); expect the English equivalent as well.
      if (finalReply.includes("Vorschläge hinterlegt") || finalReply.includes("proposals queued"))
        void refresh();
      // Approval mode: anything but "ask" applies fresh proposals directly.
      if (approveMode !== "ask") {
        try {
          const { proposals } = await api.assistantProposals();
          const targets = proposals.filter((pr) =>
            approveMode === "smart" ? pr.kind === "step_config" : true,
          );
          for (const pr of targets) await api.assistantAcceptProposal(pr.id);
          if (targets.length > 0) {
            setActivityLines(profile, (lines) => [
              ...lines,
              { kind: "line", text: `${targets.length} proposals auto-accepted (${approveMode}).` },
            ]);
          }
        } catch { /* acceptance fails silently — proposals stay pending */ }
      }
    } catch (err) {
      setActivityLines(profile, [{ kind: "line", text: err instanceof Error ? err.message : String(err) }]);
    } finally {
      // Persist the thread (with reply when the turn produced one).
      upsertSession({
        id: sid,
        profileId: profile,
        title: titleFor(next[0]?.text ?? ""),
        updatedAt: Date.now(),
        messages: finalReply
          ? [...next, { role: "assistant" as const, text: finalReply }]
          : next,
      });
      setBusy(false);
    }
  };

  useEffect(() => {
    listRef.current?.scrollTo({ top: listRef.current.scrollHeight });
  }, [messages, activity]);

  if (!open) return null;

  return (
    <aside className="dock-chat" aria-label="Assistant dock" style={{ width }}>
      <div
        className="resize-handle resize-handle-x"
        onPointerDown={onResizeStart}
        role="separator"
        aria-orientation="vertical"
        aria-label="Assistant dock resize"
      />
      <header className="dock-header">
        <h3>Assistant</h3>
        <span
          className="badge dock-header-badge"
          style={{ background: tint(color), color: "var(--color-text)" }}
        >
          {activeProfile?.name ?? "…"}
        </span>
        <button className="button button-ghost" onClick={newChat} title="New chat">
          New chat
        </button>
        <select
          className="select"
          aria-label="Model provider"
          title="Model provider for the assistant"
          value={providerId}
          disabled={busy}
          onChange={(event) => {
            setProviderId(event.target.value);
            localStorage.setItem("coach.assistantProvider", event.target.value);
          }}
        >
          <option value="">Default (Settings)</option>
          {compatibleProviders.map((p) => (
            <option key={p.id} value={p.id}>{p.name}</option>
          ))}
        </select>
        {providerId && (providerModels[providerId]?.length ?? 0) > 0 && (
          <select
            className="select"
            aria-label="Model"
            title="Switches the provider's model — persisted in Settings; ctx merges into the per-model context windows"
            value={compatibleProviders.find((p) => p.id === providerId)?.model ?? ""}
            disabled={busy}
            onChange={(e) => void switchProviderModel(e.target.value)}
          >
            {(() => {
              const current = compatibleProviders.find((p) => p.id === providerId)?.model ?? "";
              const list = providerModels[providerId] ?? [];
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
        <button className="button button-ghost" onClick={onClose} aria-label="Close assistant dock">
          Hide
        </button>
      </header>

      {compatibleProviders.length === 0 && (
        <p className="stat-label" style={{ padding: "8px 12px 0", color: "var(--color-warning)" }}>
          No chat provider yet — create one under Settings → General
          (openai_compatible or Mistral Vibe CLI) and set it as the default.
        </p>
      )}

      <div className="dock-profile-tabs">
        {profiles.map((profile) => {
          const tabColor = profileColor(profile.id);
          const active = profile.id === profileId;
          return (
            <button
              key={profile.id}
              className={`button dock-profile-tab ${active ? "is-active" : "button-ghost"}`}
              title={profile.description}
              onClick={() => switchProfile(profile.id)}
              style={
                active
                  ? { background: tint(tabColor), borderColor: tabColor }
                  : { borderLeft: `3px solid ${tabColor}` }
              }
            >
              <span className="dock-profile-dot" style={{ background: tabColor }} />
              {profile.name}
            </button>
          );
        })}
      </div>

      {!!activeProfile?.starter_prompts.length && (
        <div style={{ display: "flex", gap: 6, flexWrap: "wrap", padding: "8px 12px 0" }}>
          {activeProfile.starter_prompts.map((prompt, index) => (
            <button
              key={index}
              className="button button-ghost"
              style={{ fontSize: "var(--text-xs)" }}
              onClick={() => setInput(prompt)}
            >
              {prompt}
            </button>
          ))}
        </div>
      )}

      <div className="chat-messages" ref={listRef}>
        {messages.map((message, index) => (
          <div key={index} className="chat-turn">
            <span className="badge" style={{ background: message.role === "assistant" ? tint(color) : undefined, color: "var(--color-text)" }}>
              {message.role === "assistant" ? "assistant" : "user"}
            </span>
            {message.role === "assistant" ? (
              <div className="chat-reply"><ChatMarkdown text={message.text} /></div>
            ) : (
              <p className="chat-user-text">{message.text}</p>
            )}
          </div>
        ))}
        {!busy && activity.map((entry, index) =>
          entry.kind === "handoff_card" ? (
            <div key={`c${index}`} style={{ border: `1px solid ${targetColor(entry.profile)}`, borderRadius: 8, padding: 10, margin: 8 }}>
              <p style={{ margin: 0 }}>
                <b>Handoff to {entry.profile}</b>
              </p>
              {entry.reason && <p className="stat-label" style={{ margin: "4px 0" }}>{entry.reason}</p>}
              {entry.opening && <p className="stat-label" style={{ margin: "4px 0" }}>Opening question: <i>{entry.opening}</i></p>}
              <button className="button button-primary" onClick={() => confirmHandoff(entry as typeof entry & { profile: string })}>
                Hand off
              </button>
            </div>
          ) : (
            <p key={`a${index}`} className="stat-label" style={{ padding: "0 12px", margin: "2px 0" }}>
              {entry.text}
            </p>
          ),
        )}
        {busy && <p className="stat-label" style={{ padding: "0 12px" }}>Assistant is thinking…</p>}
        {messages.length === 0 && activity.length === 0 && (
          <p className="stat-label" style={{ padding: "12px" }}>
            {activeProfile
              ? `Ask the ${activeProfile.name} assistant — starting points above.`
              : "Assistant profiles are loading…"}
          </p>
        )}
      </div>

      <div className="dock-input-block">
        <div
          className="dock-input-resize"
          title="Drag to resize"
          onPointerDown={(e) => {
            e.preventDefault();
            const startY = e.clientY;
            const startH = inputHeight;
            const move = (ev: PointerEvent) => {
              setInputHeight(Math.min(400, Math.max(44, startH + (startY - ev.clientY))));
            };
            const up = () => {
              window.removeEventListener("pointermove", move);
              window.removeEventListener("pointerup", up);
            };
            window.addEventListener("pointermove", move);
            window.addEventListener("pointerup", up);
          }}
        />
        <textarea
          className="chat-input-area"
          style={{ height: inputHeight }}
          value={input}
          placeholder={profileId ? "Message… (Enter to send)" : "Profile is loading…"}
          disabled={!profileId || busy}
          rows={2}
          onChange={(e) => setInput(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter" && !e.shiftKey) {
              e.preventDefault();
              void send();
            }
          }}
        />
        <div className="dock-input-row">
          <div className="dock-controls">
        <select
          className="select"
          aria-label="Thinking depth"
          title="How deeply the assistant thinks"
          value={thinking}
          onChange={(e) => {
            setThinking(e.target.value);
            localStorage.setItem("coach.assistantThinking", e.target.value);
          }}
        >
          {THINKING_LEVELS.map((t) => (
            <option key={t.value} value={t.value}>{t.label}</option>
          ))}
        </select>
        <select
          className="select"
          aria-label="Approval level"
          title="How proposals are applied"
          value={approveMode}
          onChange={(e) => {
            setApproveMode(e.target.value);
            localStorage.setItem("coach.assistantApprove", e.target.value);
          }}
        >
          <option value="ask">Ask (confirm)</option>
          <option value="edits">Accept Edits</option>
          <option value="smart">Smart Approve</option>
          <option value="auto">Auto Approve</option>
        </select>
        <button
          className="button button-ghost dock-icon-button"
          onClick={() => fileInputRef.current?.click()}
          title="Attach a file as context"
          aria-label="Attach file"
        >
          <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round">
            <path d="M21.44 11.05l-9.19 9.19a6 6 0 0 1-8.49-8.49l9.19-9.19a4 4 0 0 1 5.66 5.66l-9.2 9.19a2 2 0 0 1-2.83-2.83l8.49-8.48" />
            </svg>
          </button>
          <input
            ref={fileInputRef}
            type="file"
            style={{ display: "none" }}
            onChange={(e) => {
              const file = e.target.files?.[0];
              if (!file) return;
              file.text().then((t) => setAttachments((prev) => [...prev, { name: file.name, content: t }]));
              e.target.value = "";
            }}
          />
        </div>
        <button className="button button-primary" onClick={() => void send()} disabled={!profileId || busy}>
          Send
        </button>
      </div>
      </div>
      {attachments.length > 0 && (
        <div className="dock-attachments">
          {attachments.map((a, i) => (
            <span
              key={i}
              className="badge badge-neutral"
              title="Click to remove the attachment"
              onClick={() => setAttachments((prev) => prev.filter((_, j) => j !== i))}
              style={{ cursor: "pointer" }}
            >
              {a.name} (x)
            </span>
          ))}
        </div>
      )}
    </aside>
  );
}
