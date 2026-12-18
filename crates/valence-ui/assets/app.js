"use strict";

const TEAM = "crew";
const APPROVE_TEXT = "Approved. Carry out the plan.";
const DECLINED_PREFIX = "Plan declined";

const VALID_REPLY_MODES = new Set(["auto", "byoa", "gemini_api", "simulate"]);

function loadReplyMode() {
  const saved = localStorage.getItem("valence_reply_mode");
  if (saved === "live") {
    localStorage.setItem("valence_reply_mode", "auto");
    return "auto";
  }
  return saved && VALID_REPLY_MODES.has(saved) ? saved : "auto";
}

const state = {
  app: null,
  activeChannel: TEAM,
  workspaceOpen: false,
  activePanel: "canvas",
  activeSettingsTab: "connection",
  replyMode: loadReplyMode(),
  apiEndpoint: localStorage.getItem("valence_api_endpoint") || "interactions",
  viz: null,
  theme: "light",
  dirtyForms: new Set(),
  pendingConfirm: null,
  cmdkItems: [],
  cmdkIndex: 0,
  // Chats waiting for a reply: channel id -> text of the "working" row.
  busy: new Map(),
  // When each busy chat started, which are being stopped, and which were started in another
  // tab or before a reload.
  busySince: new Map(),
  liveProgress: new Map(),
  voiceSpeakFn: null,
  voiceStopFn: null,
  voiceSyncFn: null,
  voiceInterruptFn: null,
  voiceClearDraftFn: null,
  voiceManualEditFn: null,
  voiceLangFn: null,
  voiceSpeaking: false,
  queuedCommands: new Map(),
  stopping: new Set(),
  remote: new Set(),
  remoteTimer: 0,
  // The messages on screen, for the Copy and "Edit as new" buttons.
  shown: [],
  // Files attached to the message being written, per chat.
  attachments: new Map(),
  editingAgentId: null,
  editingTeamId: null,
  toastTimer: null,
};

// Cohesive geometric Valence icon family (24x24, paired with the V-prism & nucleus mark).
const ICONS = {
  compass:
    '<polygon points="12,3 20,12 12,21 4,12"/><path d="M9.5 9.5l5 5"/><circle class="nucleus" cx="12" cy="12" r="2"/>',
  search:
    '<circle cx="10.5" cy="10.5" r="6"/><path d="M15 15l5.5 5.5"/><circle class="nucleus" cx="10.5" cy="10.5" r="1.8"/>',
  shield:
    '<path d="M12 3l7.5 3v5.5c0 4.6-3.1 7.9-7.5 9.5-4.4-1.6-7.5-4.9-7.5-9.5V6z"/><circle class="nucleus" cx="12" cy="11.5" r="2.2"/>',
  layers:
    '<polygon points="12,3.5 20.5,8.5 12,13.5 3.5,8.5"/><path d="M3.5 13l8.5 5 8.5-5"/><circle class="nucleus" cx="12" cy="8.5" r="1.8"/>',
  lightbulb:
    '<path d="M9 17.5h6M10 20.5h4"/><path d="M12 3.5a5.8 5.8 0 0 0-3.8 10.2c.6.6.9 1.3.9 2.3h5.8c0-1 .3-1.7.9-2.3A5.8 5.8 0 0 0 12 3.5z"/><circle class="nucleus" cx="12" cy="9.5" r="2"/>',
  eye: '<path d="M2.5 12s3.6-6.5 9.5-6.5 9.5 6.5 9.5 6.5-3.6 6.5-9.5 6.5S2.5 12 2.5 12z"/><circle cx="12" cy="12" r="3.5"/><circle class="nucleus" cx="12" cy="12" r="1.6"/>',
  bot: '<path d="M6.5 7.5L12 19l5.5-11.5"/><path d="M4.5 7.5h4M15.5 7.5h4"/><circle class="nucleus" cx="12" cy="8" r="2.3"/>',
  code: '<path d="M8.5 7l-5 5 5 5M15.5 7l5 5-5 5"/><circle class="nucleus" cx="12" cy="12" r="2"/>',
  pen: '<path d="M4.5 19.5l1.5-4.5L16.5 4.5l3 3L9 18z"/><path d="M14 7l3 3"/><circle class="nucleus" cx="17.5" cy="6.5" r="1.5"/>',
  flask:
    '<path d="M9 3.5h6M10 3.5v5.8L4.8 18a2 2 0 0 0 1.7 3h11a2 2 0 0 0 1.7-3L14 9.3V3.5"/><circle class="nucleus" cx="12" cy="16" r="2"/>',
  wrench:
    '<path d="M14.5 4.5a5 5 0 0 0-4.4 6.6L4.5 16.7V19.5h2.8l5.6-5.6a5 5 0 0 0 6.6-4.4l-2.8 2.8-3-3z"/><circle class="nucleus" cx="16.5" cy="7.5" r="1.6"/>',
  book: '<path d="M5 4.5h11a2.5 2.5 0 0 1 2.5 2.5v12.5H7.5A2.5 2.5 0 0 1 5 17z"/><path d="M5 17a2.5 2.5 0 0 1 2.5-2.5h11"/><circle class="nucleus" cx="12" cy="9.5" r="1.8"/>',
  users:
    '<circle cx="8.5" cy="8" r="2.7"/><path d="M3 19.5c0-3 2.5-5.3 5.5-5.3s5.5 2.3 5.5 5.3"/><circle class="nucleus" cx="17" cy="8.5" r="2.2"/><path d="M15.5 14c2.8.3 5.5 2.5 5.5 5.5"/>',
};
// Icons a person can pick for an agent ("users" is reserved for the team room).
const AGENT_ICONS = Object.keys(ICONS).filter((k) => k !== "users");
const TONES = 6;

function hashOf(text) {
  let h = 0;
  for (const ch of String(text)) h = (h * 31 + ch.codePointAt(0)) >>> 0;
  return h;
}

function iconSvg(key) {
  return `<svg class="icon" viewBox="0 0 24 24" aria-hidden="true">${ICONS[key] || ICONS.bot}</svg>`;
}

function agentIconKey(agent) {
  if (agent.icon && ICONS[agent.icon]) return agent.icon;
  return AGENT_ICONS[hashOf(agent.id) % AGENT_ICONS.length];
}

function avatarHtml(agent, extraClass = "") {
  if (!agent) {
    return `<span class="avatar tone-team ${extraClass}">${iconSvg("users")}</span>`;
  }
  const kind = agent.kind === "advisor" ? "is-advisor" : "";
  return `<span class="avatar tone-${hashOf(agent.id) % TONES} ${kind} ${extraClass}">${iconSvg(agentIconKey(agent))}</span>`;
}

function agents() {
  return (state.app && state.app.agents) || [];
}

function agentById(id) {
  return agents().find((a) => a.id === id) || null;
}

function agentByName(name) {
  return agents().find((a) => a.name === name) || null;
}

function teams() {
  const list = state.app && state.app.teams;
  return list && list.length ? list : [{ id: TEAM, name: "Team room", description: "Ask several agents at once", member_ids: [] }];
}

function teamById(id) {
  return teams().find((t) => t.id === id) || null;
}

function defaultTeamId() {
  return teams()[0]?.id || TEAM;
}

function teamMembers(team) {
  const all = agents();
  if (!team || !team.member_ids || !team.member_ids.length) return all;
  const set = new Set(team.member_ids);
  const selected = all.filter((a) => set.has(a.id));
  return selected.length ? selected : all;
}

const localeList = navigator.languages && navigator.languages.length ? navigator.languages : ["en-US"];
const fmtUsd = new Intl.NumberFormat(localeList, {
  style: "currency",
  currency: "USD",
  minimumFractionDigits: 4,
  maximumFractionDigits: 6,
});
const fmtInt = new Intl.NumberFormat(localeList);
const fmtPct = new Intl.NumberFormat(localeList, {
  style: "percent",
  minimumFractionDigits: 0,
  maximumFractionDigits: 1,
});
const fmtTime = new Intl.DateTimeFormat(localeList, { hour: "2-digit", minute: "2-digit" });
const fmtDay = new Intl.DateTimeFormat(localeList, { weekday: "long", month: "long", day: "numeric" });

function dayLabel(timestamp) {
  const midnight = (d) => new Date(d).setHours(0, 0, 0, 0);
  const days = Math.round((midnight(Date.now()) - midnight(timestamp)) / 86400000);
  return days === 0 ? "Today" : days === 1 ? "Yesterday" : fmtDay.format(new Date(timestamp));
}

function formatUsd(val) {
  return fmtUsd.format(Number.isFinite(val) ? val : 0);
}

function getThemePalette() {
  const styles = getComputedStyle(document.documentElement);
  const pick = (name, fallback) => styles.getPropertyValue(name).trim() || fallback;
  return {
    ink: pick("--ink", "#141a26"),
    muted: pick("--muted", "#556070"),
    border: pick("--border", "#dfe3ec"),
    surface: pick("--surface", "#ffffff"),
    bg: pick("--bg", "#f6f7fb"),
    accent: pick("--accent", "#2f5bd8"),
    ok: pick("--ok", "#0e7a4d"),
    warn: pick("--warn", "#a85a08"),
    danger: pick("--danger", "#b92b37"),
    neon: pick("--neon", "#6a45d6"),
  };
}

function applyTheme(theme) {
  state.theme = theme === "dark" ? "dark" : "light";
  document.documentElement.dataset.theme = state.theme;
  localStorage.setItem("valence_theme", state.theme);
  document
    .getElementById("theme-color-meta")
    .setAttribute("content", state.theme === "dark" ? "#0f131b" : "#f6f7fb");
  const btn = document.getElementById("theme-toggle-btn");
  btn.textContent = state.theme === "dark" ? "Light" : "Dark";
  btn.setAttribute("aria-label", state.theme === "dark" ? "Switch to light mode" : "Switch to dark mode");
  if (state.viz && state.workspaceOpen && state.activePanel === "map") {
    renderTopologySvg(state.viz);
    renderCacheChartSvg(state.viz);
  }
}

function initTheme() {
  const saved = localStorage.getItem("valence_theme");
  const prefersDark = window.matchMedia && window.matchMedia("(prefers-color-scheme: dark)").matches;
  applyTheme(saved || (prefersDark ? "dark" : "light"));
}

async function api(url, opts = {}) {
  const res = await fetch(url, {
    headers: { "Content-Type": "application/json", ...(opts.headers || {}) },
    ...opts,
  });
  const text = await res.text();
  let data = null;
  try {
    data = text ? JSON.parse(text) : null;
  } catch {
    data = text;
  }
  if (!res.ok) {
    const rawMsg = data && data.error ? String(data.error) : `HTTP ${res.status}`;
    if (rawMsg.includes("GEMINI_API_KEY")) {
      throw new Error("No API key yet. Add one in Settings, or set Replies to demo.");
    }
    throw new Error(rawMsg);
  }
  return data;
}

function post(url, body) {
  return api(url, { method: "POST", body: JSON.stringify(body) });
}

function showToast(msg, isError = false) {
  const el = document.getElementById("toast");
  el.textContent = msg;
  el.classList.toggle("is-error", isError);
  el.classList.add("is-visible");
  clearTimeout(state.toastTimer);
  state.toastTimer = setTimeout(() => el.classList.remove("is-visible"), isError ? 8000 : 4000);
}

function setFieldError(id, msg, focusTargetId = null) {
  const el = document.getElementById(id);
  if (!el) return;
  el.textContent = msg || "";
  el.hidden = !msg;
  if (msg && focusTargetId) {
    document.getElementById(focusTargetId)?.focus();
  }
}

async function withBusyButton(btn, busyLabel, fn) {
  const prevLabel = btn.textContent;
  btn.disabled = true;
  btn.setAttribute("aria-busy", "true");
  btn.textContent = busyLabel;
  try {
    return await fn();
  } finally {
    btn.disabled = false;
    btn.removeAttribute("aria-busy");
    btn.textContent = prevLabel;
  }
}

function escapeHtml(str) {
  return String(str)
    .replaceAll("&", "&amp;")
    .replaceAll("<", "&lt;")
    .replaceAll(">", "&gt;")
    .replaceAll('"', "&quot;");
}

// Safe, rich Markdown renderer: all text is HTML-escaped first, then fenced code blocks,
// headings, lists, blockquotes, horizontal rules, inline code, bold, and italic are formatted.
function formatInlineMarkdown(raw) {
  return escapeHtml(raw)
    .replace(/`([^`\n]+)`/g, "<code>$1</code>")
    .replace(/\*\*([^*\n]+)\*\*/g, "<strong>$1</strong>")
    .replace(/(^|[^\w*])\*([^*\n]+)\*(?!\*)/g, "$1<em>$2</em>");
}

function renderMarkdownBlocks(raw) {
  const lines = String(raw).split("\n");
  const out = [];
  let para = [];
  let listType = null;
  let listItems = [];

  const flushPara = () => {
    if (!para.length) return;
    out.push(`<p class="md-p">${para.map(formatInlineMarkdown).join("<br>")}</p>`);
    para = [];
  };
  const flushList = () => {
    if (!listType || !listItems.length) {
      listType = null;
      listItems = [];
      return;
    }
    const tag = listType;
    out.push(`<${tag} class="md-list">${listItems.map((i) => `<li>${formatInlineMarkdown(i)}</li>`).join("")}</${tag}>`);
    listType = null;
    listItems = [];
  };

  for (const line of lines) {
    const trimmed = line.trim();
    if (!trimmed) {
      flushPara();
      flushList();
      continue;
    }
    if (/^(-{3,}|\*{3,})$/.test(trimmed)) {
      flushPara();
      flushList();
      out.push('<hr class="md-hr" />');
      continue;
    }
    const h = /^(#{1,3})\s+(.+)$/.exec(trimmed);
    if (h) {
      flushPara();
      flushList();
      const lvl = Math.min(3, h[1].length) + 1;
      out.push(`<h${lvl} class="md-h">${formatInlineMarkdown(h[2])}</h${lvl}>`);
      continue;
    }
    if (trimmed.startsWith("> ")) {
      flushPara();
      flushList();
      out.push(`<blockquote class="md-quote">${formatInlineMarkdown(trimmed.slice(2))}</blockquote>`);
      continue;
    }
    const ul = /^[-*]\s+(.+)$/.exec(trimmed);
    if (ul) {
      flushPara();
      if (listType && listType !== "ul") flushList();
      listType = "ul";
      listItems.push(ul[1]);
      continue;
    }
    const ol = /^\d+[.)]\s+(.+)$/.exec(trimmed);
    if (ol) {
      flushPara();
      if (listType && listType !== "ol") flushList();
      listType = "ol";
      listItems.push(ol[1]);
      continue;
    }
    flushList();
    para.push(line);
  }
  flushPara();
  flushList();
  return out.join("");
}

function renderText(text) {
  const parts = [];
  const src = String(text);
  const fence = /```([a-zA-Z0-9_-]*)\n?([\s\S]*?)```/g;
  let lastIdx = 0;
  let match;
  while ((match = fence.exec(src)) !== null) {
    if (match.index > lastIdx) {
      parts.push(renderMarkdownBlocks(src.slice(lastIdx, match.index)));
    }
    const lang = match[1] ? escapeHtml(match[1]) : "code";
    const body = match[2].replace(/\n$/, "");
    parts.push(
      `<div class="code-block-wrap">
        <div class="code-block-head"><span translate="no">${lang}</span><button type="button" class="link-btn code-copy-btn" data-copy-code>Copy</button></div>
        <pre class="code-block"><code>${escapeHtml(body)}</code></pre>
      </div>`
    );
    lastIdx = fence.lastIndex;
  }
  if (lastIdx < src.length) {
    parts.push(renderMarkdownBlocks(src.slice(lastIdx)));
  }
  return parts.join("") || `<p class="md-p"></p>`;
}

function activeByoaLabel() {
  return (state.app && state.app.config && state.app.config.byoa_preset) || "agy";
}

function hasByoaReady() {
  return Boolean(state.app && state.app.byoa_available);
}

function resolvedBackend() {
  const hasKey = Boolean(state.app && state.app.api_key_configured);
  const hasByoa = hasByoaReady();
  if (state.replyMode === "simulate") return "simulate";
  if (state.replyMode === "byoa") return "byoa";
  if (state.replyMode === "gemini_api") return "gemini_api";
  if (hasKey) return "gemini_api";
  if (hasByoa) return "byoa";
  if (channelBringsOwnProvider()) return "auto";
  return "simulate";
}

// True when every agent the open chat talks to has its own provider, so neither a key nor the
// Cell's CLI is needed.
function channelBringsOwnProvider() {
  const team = teamById(state.activeChannel);
  const members = team && team.member_ids ? team.member_ids : [];
  const targets = agents().filter((a) =>
    team ? members.length === 0 || members.includes(a.id) : a.id === state.activeChannel
  );
  return targets.length > 0 && targets.every((a) => a.provider);
}

function shouldSimulate() {
  return resolvedBackend() === "simulate";
}

function tierModelLabel(tier) {
  if (tier === "hydrogen") return "Gemini 4 Hydrogen";
  if (tier === "carbon") return "Gemini 4 Carbon";
  if (tier === "neon") return "Gemini 4 Neon";
  return "Gemini 4 Auto";
}

function cliFallbackLabel(provider) {
  if (provider === "gemini-cli") return "Gemini CLI";
  if (provider === "claude-code") return "Claude Code";
  if (provider === "codex-cli") return "Codex CLI";
  if (provider === "custom") return "Custom CLI";
  return "Gemini 4 Auto";
}

function activeModelIndicator() {
  const hasKey = Boolean(state.app && state.app.api_key_configured);
  const backend = resolvedBackend();
  if (backend === "simulate") {
    return {
      label: "Demo (offline)",
      title: "Offline demo mode · Click to configure model in Settings",
      state: "idle",
    };
  }
  if (backend === "gemini_api" && !hasKey) {
    return {
      label: "API key needed",
      title: "Add a Gemini API key or switch connection in Settings",
      state: "warn",
    };
  }

  const agent = agentById(state.activeChannel);
  const team = agent ? null : teamById(state.activeChannel);
  const via = agent?.provider || (backend === "gemini_api" ? "gemini-api" : activeByoaLabel());
  const geminiBacked = via === "agy" || via === "gemini-api" || via === "custom";
  const viaLabel = via === "gemini-api" ? "Gemini API" : via;

  let label = "Gemini 4 Auto";
  if (agent) {
    if (agent.model) {
      label = agent.model;
    } else if (geminiBacked) {
      label = tierModelLabel(agent.default_tier);
    } else {
      label = cliFallbackLabel(via);
    }
  } else {
    const members = team ? teamMembers(team) : agents();
    const firstModel = members[0]?.model;
    if (members.length && firstModel && members.every((m) => m.model === firstModel)) {
      label = firstModel;
    } else if (geminiBacked) {
      const firstTier = members[0]?.default_tier;
      label =
        members.length && firstTier && members.every((m) => m.default_tier === firstTier)
          ? tierModelLabel(firstTier)
          : "Gemini 4 Auto";
    } else {
      label = cliFallbackLabel(via);
    }
  }

  const detail =
    label === "Gemini 4 Auto"
      ? `${label} (Hydrogen → Carbon → Neon via ${viaLabel})`
      : `${label} via ${viaLabel}`;
  return {
    label,
    title: `${detail} · Click to change in Settings`,
    state: "live",
  };
}

function updateModeIndicators() {
  const hasKey = Boolean(state.app && state.app.api_key_configured);
  const hasByoa = hasByoaReady();
  const info = activeModelIndicator();
  const dot = document.getElementById("composer-mode-dot");
  dot.className = "mode-dot";
  if (info.state === "live") {
    dot.classList.add("is-live");
  } else if (info.state === "warn") {
    dot.classList.add("is-warn");
  }
  const modeBtn = document.getElementById("composer-mode-btn");
  if (modeBtn) modeBtn.title = info.title;
  const computerBtn = document.getElementById("computer-status-btn");
  const compMode = (state.app && state.app.config && state.app.config.computer_use) || "off";
  computerBtn.hidden = compMode === "off";
  computerBtn.classList.toggle("is-control", compMode === "control");
  if (compMode === "observe") {
    computerBtn.textContent = "Screen: Observe";
  } else if (compMode === "dry_run") {
    computerBtn.textContent = "Screen: Dry run";
  } else if (compMode === "control") {
    computerBtn.textContent = "Screen: Control · Disarm";
  }
  document.getElementById("composer-mode-label").textContent = info.label;
  const byoaPreset = activeByoaLabel();
  document.getElementById("stat-api-key").textContent = hasKey
    ? "Gemini API"
    : hasByoa
      ? byoaPreset === "agy" || byoaPreset === "custom"
        ? `Gemini 4 (${byoaPreset})`
        : cliFallbackLabel(byoaPreset)
      : "Demo mode";
  document.getElementById("setup-banner").classList.toggle("is-hidden", hasKey || hasByoa);
}

function syncUrl(push = false) {
  const params = new URLSearchParams();
  params.set("channel", state.activeChannel);
  if (state.workspaceOpen) {
    params.set("panel", state.activePanel);
  }
  const target = `?${params.toString()}`;
  const historyPayload = {
    activeChannel: state.activeChannel,
    workspaceOpen: state.workspaceOpen,
    activePanel: state.activePanel,
  };
  if (window.location.search !== target) {
    if (push) {
      history.pushState(historyPayload, "", target);
    } else {
      history.replaceState(historyPayload, "", target);
    }
  }
}

function isCompactViewport() {
  return window.matchMedia && window.matchMedia("(max-width: 960px)").matches;
}

function setDesktopSidebarCollapsed(collapsed) {
  document.getElementById("app-shell").classList.toggle("is-sidebar-collapsed", collapsed);
  localStorage.setItem("valence_sidebar_collapsed", collapsed ? "1" : "0");
  if (!isCompactViewport()) {
    document.getElementById("mobile-menu-btn").setAttribute("aria-expanded", String(!collapsed));
  }
}

function setMobileSidebar(open) {
  document.getElementById("sidebar").classList.toggle("is-open", open);
  document.getElementById("drawer-backdrop").classList.toggle("is-open", open);
  document.getElementById("mobile-menu-btn").setAttribute("aria-expanded", String(open));
  if (open) {
    document.getElementById("sidebar-close-btn").focus();
  }
}

function setWorkspaceDrawer(open, panel = state.activePanel, { pushHistory = true } = {}) {
  state.workspaceOpen = open;
  if (panel) state.activePanel = panel;

  document.getElementById("app-shell").classList.toggle("has-workspace", open);
  document.getElementById("workspace-drawer").hidden = !open;
  document.getElementById("workspace-toggle-btn").setAttribute("aria-expanded", String(open));

  document.querySelectorAll("[data-panel]").forEach((btn) => {
    const active = btn.dataset.panel === state.activePanel;
    btn.classList.toggle("is-active", active);
    btn.setAttribute("aria-selected", String(active));
    btn.tabIndex = active ? 0 : -1;
  });
  document.querySelectorAll(".drawer-panel").forEach((sec) => {
    sec.classList.toggle("is-active", sec.id === `panel-${state.activePanel}`);
  });

  syncUrl(pushHistory);
  if (open) {
    refreshActiveWorkspacePanel().catch((e) => showToast(e.message, true));
  }
}

async function refreshActiveWorkspacePanel() {
  if (!state.workspaceOpen) return;
  if (state.activePanel === "agents") {
    renderAgentsHierarchy();
  } else if (state.activePanel === "canvas") {
    await loadCanvas();
  } else if (state.activePanel === "map") {
    await loadViz();
  } else if (state.activePanel === "activity") {
    await loadActivity();
  }
}

function openSettings(tab = "connection") {
  state.activeSettingsTab = tab;
  document.querySelectorAll("[data-stab]").forEach((btn) => {
    const active = btn.dataset.stab === tab;
    btn.classList.toggle("is-active", active);
    btn.setAttribute("aria-selected", String(active));
    btn.tabIndex = active ? 0 : -1;
  });
  document.querySelectorAll(".stab").forEach((sec) => {
    sec.classList.toggle("is-active", sec.id === `stab-${tab}`);
  });

  if (tab === "skills") {
    loadSkillsTable().catch((e) => showToast(e.message, true));
  }
  const dlg = document.getElementById("settings-dialog");
  if (!dlg.open) {
    dlg.showModal();
  }
}

function openFolderDialog() {
  setFieldError("cell-error", "");
  const dlg = document.getElementById("folder-dialog");
  if (!dlg.open) {
    dlg.showModal();
  }
}

function shortenFolderName(fullPath) {
  const parts = String(fullPath).split(/[\\/]+/).filter(Boolean);
  return parts.length ? parts[parts.length - 1] : fullPath;
}

function shortenCellPath(fullPath) {
  const parts = String(fullPath).split(/[\\/]+/).filter(Boolean);
  if (parts.length <= 2) return fullPath;
  return `${parts[parts.length - 1]} (${parts.slice(-2).join("/")})`;
}

async function refreshState() {
  renderAppState(await api("/api/state"));
}

// Single entry point for a fresh `/api/state` payload: every caller goes through here, so
// `state.app` can never lag behind what is on screen.
let initialAgyWarmed = false;
function renderAppState(data) {
  state.app = data;
  syncRemoteWork();
  if (!initialAgyWarmed && data.byoa_available) {
    initialAgyWarmed = true;
    post("/api/voice/warm", {}).catch(() => {});
  }

  const cellSel = document.getElementById("cell-select");
  cellSel.title = data.active_cell;
  cellSel.innerHTML = data.known_cells
    .map(
      (c) =>
        `<option value="${escapeHtml(c)}" title="${escapeHtml(c)}" ${c === data.active_cell ? "selected" : ""}>${escapeHtml(shortenCellPath(c))}</option>`
    )
    .join("");

  document.getElementById("stat-folder").textContent = shortenFolderName(data.active_cell);
  document.getElementById("stat-ledger").textContent = `${fmtInt.format(data.ledger_entries)} events`;
  updateModeIndicators();

  if (!state.dirtyForms.has("config")) {
    document.getElementById("cfg-budget").value = data.config.default_budget_usd;
    document.getElementById("cfg-advisor").value = data.config.advisor || "auto";
    document.getElementById("cfg-byoa-preset").value = data.config.byoa_preset || "agy";
    document.getElementById("cfg-byoa-bin").value = data.config.byoa_binary || "";
    document.getElementById("cfg-codegraph").checked = Boolean(data.code_graph_enabled);
    document.getElementById("cfg-computer-use").value = data.config.computer_use || "off";
    document.getElementById("cfg-fast-decision").checked = data.config.fast_decision !== false;
  }
  document.getElementById("cfg-clear-api-key").hidden = !data.api_key_configured;
  const detected = (data.detected_clis || []).filter((c) => c.available);
  document.getElementById("byoa-detect-status").textContent = detected.length
    ? `Detected local CLIs: ${detected.map((c) => `${c.binary} (${c.resolved_path || "PATH"})`).join(", ")}`
    : "No local agent CLI found on PATH. Install agy, gemini, claude, or codex, or set a custom binary path.";
  const graphBox = document.getElementById("cfg-codegraph");
  graphBox.disabled = !data.code_graph_available;
  document.getElementById("cfg-codegraph-hint").textContent = !data.code_graph_available
    ? "Install codebase-memory-mcp on this computer to switch this on."
    : data.code_graph_status ||
      "Uses codebase-memory-mcp installed on this computer. The folder is indexed when you switch this on.";
  document.getElementById("cfg-codegraph-index").hidden = !data.code_graph_enabled;
  // Indexing runs in the background: look again until it has finished.
  clearTimeout(state.indexPoll);
  if ((data.code_graph_status || "").startsWith("Indexing this")) {
    state.indexPoll = setTimeout(() => refreshState().catch(() => {}), 3000);
  }
  if (!state.dirtyForms.has("allowlist")) {
    document.getElementById("cfg-allowlist").value = (data.config.exec_allowlist || []).join("\n");
  }

  const savedChars = data.saved_prompt_chars || 0;
  // About four characters per token: a rough guide, not a bill.
  document.getElementById("viz-saved-chars").textContent =
    `about ${fmtInt.format(Math.round(savedChars / 4))} tokens`;
  document.getElementById("viz-advisor").textContent = fmtInt.format(data.advisor_consults || 0);

  renderSecretsTable(data.secrets || []);
  const allAgents = agents();
  const subCount = allAgents.filter((a) => Boolean(a.parent_id)).length;
  const topCount = allAgents.length - subCount;
  const teamCount = teams().length;
  document.getElementById("stat-agents").textContent = `${teamCount}t · ${topCount}a${subCount ? ` · ${subCount}s` : ""}`;
  if (!teamById(state.activeChannel) && !agentById(state.activeChannel)) {
    state.activeChannel = defaultTeamId();
  }
  renderChannels();
  updateChannelHeader();
  if (state.workspaceOpen && state.activePanel === "agents") {
    renderAgentsHierarchy();
  }
}

// Turns started in another tab, or before a reload, show as working here too. While one
// runs the state is asked again every two seconds.
function syncQueuedBar() {
  const bar = document.getElementById("queued-bar");
  const textEl = document.getElementById("queued-bar-text");
  if (!bar || !textEl) return;
  const queued = state.queuedCommands.get(state.activeChannel);
  bar.hidden = !queued;
  textEl.textContent = queued ? queued.text.replace(/\s+/g, " ").trim() : "";
}

function syncSendButton() {
  const btn = document.getElementById("chat-send-btn");
  if (!btn) return;
  const label = document.getElementById("chat-send-label");
  const busy = state.busy.has(state.activeChannel);
  btn.disabled = false;
  if (label) {
    label.textContent = busy ? "Queue" : "Send";
  } else {
    btn.textContent = busy ? "Queue" : "Send";
  }
  btn.title = busy ? "Queue this message to run next as soon as the current turn finishes" : "";
}

function enqueueChannelCommand(
  channel,
  { text, plan = false, review = false, voiceLang = null, preempt = false } = {}
) {
  const cleanText = String(text || "").trim();
  if (!cleanText) return;
  const prev = state.queuedCommands.get(channel);
  const mergedText = prev && prev.text !== cleanText ? `${prev.text}\n${cleanText}` : cleanText;
  state.queuedCommands.set(channel, {
    text: mergedText,
    plan,
    review,
    voiceLang: voiceLang ?? prev?.voiceLang ?? null,
  });
  syncQueuedBar();
  if (preempt && state.busy.has(channel) && !state.stopping.has(channel)) {
    stopTurn(channel);
  }
}

function syncRemoteWork() {
  const working = new Set(state.app.working || []);
  const reload = (id) => id === state.activeChannel && loadChat(id).catch(() => {});
  for (const id of [...state.remote]) {
    if (working.has(id)) continue;
    state.remote.delete(id);
    state.busy.delete(id);
    state.busySince.delete(id);
    state.stopping.delete(id);
    reload(id);
    const queued = state.queuedCommands.get(id);
    if (queued) {
      state.queuedCommands.delete(id);
      sendMessage(queued.text, {
        plan: queued.plan,
        review: queued.review,
        channel: id,
        voiceLang: queued.voiceLang,
      });
    }
  }
  for (const id of working) {
    if (state.busy.has(id)) continue;
    state.remote.add(id);
    state.busy.set(id, "Working");
    state.busySince.set(id, Date.now());
    reload(id);
  }
  syncSendButton();
  syncQueuedBar();
  clearTimeout(state.remoteTimer);
  if (state.remote.size) state.remoteTimer = setTimeout(() => refreshState().catch(() => {}), 2000);
}

function kindLabel(agent) {
  return agent.kind === "advisor" ? "Advisor" : "Co-worker";
}

function renderChannels() {
  const list = document.getElementById("channel-list");
  const busyDot = `<span class="busy-dot" role="img" aria-label="Working"></span>`;
  const waiting = new Set(state.app?.plans_waiting || []);
  const status = (id) =>
    state.busy.has(id) ? busyDot : waiting.has(id) ? `<span class="badge badge-plan">Needs you</span>` : "";
  // A chat with messages shows its last one; the role stays in the tooltip and the top bar.
  const previews = state.app?.previews || {};
  const filter = document.getElementById("channel-filter").value.trim().toLowerCase();
  const row = (id, avatar, name, sub, badge, isSub = false) =>
    filter && !`${name} ${sub} ${previews[id] || ""}`.toLowerCase().includes(filter)
      ? ""
      : `
    <button type="button" class="channel-btn ${isSub ? "is-subagent" : ""} ${state.activeChannel === id ? "is-active" : ""}" data-channel="${escapeHtml(id)}" title="${escapeHtml(sub)}" ${state.activeChannel === id ? 'aria-current="page"' : ""}>
      ${avatar}
      <span class="channel-copy">
        <span class="channel-name" translate="no">${escapeHtml(name)}</span>
        <span class="channel-role">${escapeHtml(previews[id] || sub)}</span>
      </span>
      ${badge}
    </button>`;

  const allAgents = agents();
  const topAgents = allAgents.filter((a) => !a.parent_id);
  const topIds = new Set(topAgents.map((a) => a.id));
  const childrenByParent = new Map();
  const orphanSubs = [];
  for (const a of allAgents) {
    if (!a.parent_id) continue;
    if (topIds.has(a.parent_id)) {
      const bucket = childrenByParent.get(a.parent_id) || [];
      bucket.push(a);
      childrenByParent.set(a.parent_id, bucket);
    } else {
      orphanSubs.push(a);
    }
  }

  const agentRowHtml = (a, isSub) => {
    const roleBadges = [];
    if (status(a.id)) {
      roleBadges.push(status(a.id));
    } else {
      if (isSub) roleBadges.push(`<span class="badge badge-sub">Sub</span>`);
      else if (a.kind === "advisor") roleBadges.push(`<span class="badge badge-advisor">Advisor</span>`);
    }
    return row(a.id, avatarHtml(a, isSub ? "avatar-sm" : ""), a.name, a.role, roleBadges.join(""), isSub);
  };

  let html = `<div class="roster-section-label">Teams</div>`;
  for (const t of teams()) {
    const members = teamMembers(t);
    const countText = !t.member_ids || !t.member_ids.length ? "All" : String(members.length);
    const teamBadge = status(t.id) || `<span class="badge">${escapeHtml(countText)}</span>`;
    const desc = t.description || `${members.length} ${members.length === 1 ? "agent" : "agents"}`;
    html += row(t.id, avatarHtml(null), t.name, desc, teamBadge, false);
  }
  html += `<div class="roster-section-label">Agents</div>`;
  for (const parent of topAgents) {
    html += agentRowHtml(parent, false);
    for (const child of childrenByParent.get(parent.id) || []) {
      html += agentRowHtml(child, true);
    }
  }
  if (orphanSubs.length) {
    html += orphanSubs.map((child) => agentRowHtml(child, true)).join("");
  }
  list.innerHTML = html || `<p class="muted-line roster-empty">No chat matches.</p>`;

  list.querySelectorAll("[data-channel]").forEach((btn) => {
    btn.addEventListener("click", () => {
      setMobileSidebar(false);
      selectChannel(btn.dataset.channel);
    });
  });
  renderActivity();
}

function tierBadgeLabel(tier) {
  if (tier === "hydrogen") return "Hydrogen";
  if (tier === "carbon") return "Carbon";
  if (tier === "neon") return "Neon";
  return "Auto tier";
}

function renderAgentsHierarchy() {
  const all = agents();
  const teamList = teams();
  const subs = all.filter((a) => Boolean(a.parent_id));
  const tops = all.filter((a) => !a.parent_id);
  const advisors = all.filter((a) => a.kind === "advisor");

  document.getElementById("agents-kpi-team").textContent = fmtInt.format(tops.length);
  document.getElementById("agents-kpi-subs").textContent = fmtInt.format(subs.length);
  document.getElementById("agents-kpi-advisors").textContent = fmtInt.format(advisors.length);

  const teamsHost = document.getElementById("teams-list");
  teamsHost.innerHTML = teamList
    .map((t) => {
      const roster = teamMembers(t);
      const rosterNote = !t.member_ids || !t.member_ids.length ? "All agents" : roster.map((m) => m.name).join(", ");
      const meta = [t.id, `${roster.length} ${roster.length === 1 ? "member" : "members"}`];
      if (t.created_by && t.created_by !== "operator") meta.push(`by ${t.created_by}`);
      return `
        <div class="team-card">
          <div class="agent-card-head">
            ${avatarHtml(null, "avatar-sm")}
            <div class="agent-card-title">
              <div class="agent-card-name-row">
                <strong translate="no">${escapeHtml(t.name)}</strong>
                ${state.busy.has(t.id) ? `<span class="busy-dot" title="Working"></span>` : ""}
              </div>
              <p class="agent-card-role">${escapeHtml(t.description || "Shared multi-agent room")}</p>
            </div>
          </div>
          <p class="agent-card-focus">Members: ${escapeHtml(rosterNote)}</p>
          <div class="agent-card-foot">
            <span class="agent-card-meta">${escapeHtml(meta.join(" · "))}</span>
            <div class="agent-card-actions">
              <button type="button" class="link-btn" data-open-team="${escapeHtml(t.id)}">Open</button>
              <button type="button" class="link-btn" data-edit-team="${escapeHtml(t.id)}">Edit</button>
            </div>
          </div>
        </div>`;
    })
    .join("");
  teamsHost.querySelectorAll("[data-open-team]").forEach((btn) => {
    btn.addEventListener("click", () => selectChannel(btn.dataset.openTeam));
  });
  teamsHost.querySelectorAll("[data-edit-team]").forEach((btn) => {
    btn.addEventListener("click", () => {
      const t = teamById(btn.dataset.editTeam);
      if (t) openTeamDialog(t);
    });
  });

  document.getElementById("agents-hint").textContent = subs.length
    ? "Click + Sub-agent on any Team agent, or ask Coordinator in chat to create or manage agents."
    : "No sub-agents yet. Click + Sub-agent on a card below, or ask Coordinator in chat to add one.";

  const host = document.getElementById("agents-hierarchy");
  if (!all.length) {
    host.innerHTML = `<p class="muted-line">No agents in this folder yet.</p>`;
    return;
  }

  const topIds = new Set(tops.map((a) => a.id));
  const childrenMap = new Map();
  const orphanSubs = [];
  for (const sub of subs) {
    if (topIds.has(sub.parent_id)) {
      const bucket = childrenMap.get(sub.parent_id) || [];
      bucket.push(sub);
      childrenMap.set(sub.parent_id, bucket);
    } else {
      orphanSubs.push(sub);
    }
  }

  const renderCard = (agent, isSub) => {
    const busy = state.busy.has(agent.id);
    const kindPill =
      agent.kind === "advisor"
        ? `<span class="badge badge-advisor">Advisor · read-only</span>`
        : `<span class="badge badge-tier">${escapeHtml(kindLabel(agent))}</span>`;
    const meta = [tierBadgeLabel(agent.default_tier), formatUsd(agent.budget_usd)];
    meta.push(...[agent.provider, agent.model, agent.effort && `${agent.effort} effort`].filter(Boolean));
    if (agent.created_by && agent.created_by !== "operator") {
      meta.push(`by ${agent.created_by}`);
    }
    return `
      <div class="${isSub ? "subagent-card" : "agent-card"}">
        <div class="agent-card-head">
          ${avatarHtml(agent, isSub ? "avatar-sm" : "")}
          <div class="agent-card-title">
            <div class="agent-card-name-row">
              <strong translate="no">${escapeHtml(agent.name)}</strong>
              ${busy ? `<span class="busy-dot" title="Working"></span>` : ""}
              ${isSub ? `<span class="badge badge-sub">Sub-agent</span>` : ""}
              ${kindPill}
            </div>
            <p class="agent-card-role">${escapeHtml(agent.role)}</p>
          </div>
        </div>
        <p class="agent-card-focus">${escapeHtml(agent.system_focus)}</p>
        <div class="agent-card-foot">
          <span class="agent-card-meta">${escapeHtml(meta.join(" · "))}</span>
          <div class="agent-card-actions">
            <button type="button" class="link-btn" data-agent-chat="${escapeHtml(agent.id)}">Chat</button>
            ${isSub ? "" : `<button type="button" class="link-btn" data-add-subagent="${escapeHtml(agent.id)}">+ Sub-agent</button>`}
            <button type="button" class="link-btn" data-edit-agent="${escapeHtml(agent.id)}">Edit</button>
          </div>
        </div>
      </div>`;
  };

  let out = tops
    .map((parent) => {
      const children = childrenMap.get(parent.id) || [];
      const branch = children.length
        ? `<div class="subagent-branch">${children.map((c) => renderCard(c, true)).join("")}</div>`
        : "";
      return `<div class="agent-group">${renderCard(parent, false)}${branch}</div>`;
    })
    .join("");

  if (orphanSubs.length) {
    out += `<div class="agent-group"><h3>Unlinked sub-agents</h3><div class="subagent-branch">${orphanSubs
      .map((c) => renderCard(c, true))
      .join("")}</div></div>`;
  }
  host.innerHTML = out;

  host.querySelectorAll("[data-agent-chat]").forEach((btn) => {
    btn.addEventListener("click", () => selectChannel(btn.dataset.agentChat));
  });
  host.querySelectorAll("[data-add-subagent]").forEach((btn) => {
    btn.addEventListener("click", () => openAgentDialog(null, btn.dataset.addSubagent));
  });
  host.querySelectorAll("[data-edit-agent]").forEach((btn) => {
    btn.addEventListener("click", () => {
      const target = agentById(btn.dataset.editAgent);
      if (target) openAgentDialog(target);
    });
  });
}

// Room activity: who is working, which plans wait for the person, who is idle.
function renderActivity() {
  const waiting = new Set(state.app?.plans_waiting || []);
  const teamRows = teams().map((t) => ({ id: t.id, name: t.name, agent: null }));
  const rows = [...teamRows, ...agents().map((a) => ({ id: a.id, name: a.name, agent: a }))].map(
    (row) => ({
      ...row,
      text: state.busy.has(row.id) ? `${state.busy.get(row.id)}…` : waiting.has(row.id) ? "A plan waits for your approval" : "Idle",
      kind: state.busy.has(row.id) ? "busy" : waiting.has(row.id) ? "waiting" : "idle",
    })
  );
  const count = (kind) => rows.filter((r) => r.kind === kind).length;
  const parts = [];
  if (count("busy")) parts.push(`${count("busy")} working`);
  if (count("waiting")) parts.push(`${count("waiting")} ${count("waiting") === 1 ? "plan needs" : "plans need"} you`);
  document.getElementById("activity-summary").textContent = parts.join(" · ") || "Idle";
  document.getElementById("room-activity").classList.toggle("needs-you", count("waiting") > 0);
  const activeTeam = teamById(state.activeChannel);
  const stackAgents = activeTeam ? teamMembers(activeTeam) : agents();
  const anyTeamBusy = teams().some((t) => state.busy.has(t.id));
  document.getElementById("member-stack").innerHTML = stackAgents
    .slice(0, 6)
    .map((a) => avatarHtml(a, state.busy.has(a.id) || anyTeamBusy ? "avatar-sm is-working" : "avatar-sm"))
    .join("");
  const list = document.getElementById("activity-list");
  list.innerHTML = rows
    .map(
      (r) => `
      <li>
        <button type="button" class="activity-row is-${r.kind}" data-activity-channel="${escapeHtml(r.id)}">
          ${avatarHtml(r.agent, "avatar-sm")}
          <span class="activity-name" translate="no">${escapeHtml(r.name)}</span>
          <span class="activity-state">${escapeHtml(r.text)}</span>
        </button>
      </li>`
    )
    .join("");
  list.querySelectorAll("[data-activity-channel]").forEach((btn) => {
    btn.addEventListener("click", () => {
      document.getElementById("room-activity").open = false;
      selectChannel(btn.dataset.activityChannel);
    });
  });
}

// What became of each plan in a chat: its revision number and whether it still waits, was
// approved, carried out, declined, or replaced by a later request.
function planStates(messages) {
  const states = new Map();
  const revisions = new Map();
  const isPlan = (m) => m && m.sender_kind === "agent" && m.mode === "plan";
  messages.forEach((m, i) => {
    if (m.sender_kind === "system" && m.text.startsWith(DECLINED_PREFIX)) revisions.clear();
    if (m.sender_kind !== "agent" || m.mode === "review") return;
    if (m.mode !== "plan") {
      revisions.delete(m.sender_name);
      return;
    }
    const revision = (revisions.get(m.sender_name) || 0) + 1;
    revisions.set(m.sender_name, revision);
    let j = i + 1;
    while (isPlan(messages[j])) j++;
    const next = messages[j];
    const st = { revision, status: "waiting", events: [["Proposed", m.timestamp]] };
    if (next && next.sender_kind === "system" && next.text.startsWith(DECLINED_PREFIX)) {
      st.status = "declined";
      st.events.push(["Declined", next.timestamp]);
    } else if (next && next.sender_kind === "user" && next.text.trim() === APPROVE_TEXT) {
      st.status = "approved";
      st.events.push(["Approved", next.timestamp]);
      for (const later of messages.slice(j + 1)) {
        if (later.sender_kind === "user") break;
        if (later.sender_kind === "agent" && later.sender_name === m.sender_name && later.mode === "stopped") {
          st.status = "stopped";
          st.events.push(["Stopped by you", later.timestamp]);
          break;
        }
        if (later.sender_kind === "agent" && later.sender_name === m.sender_name && !later.mode) {
          st.status = "done";
          st.events.push(["Completed", later.timestamp]);
          break;
        }
      }
    } else if (next) {
      st.status = "replaced";
      st.events.push(["Followed by another message", next.timestamp]);
    }
    states.set(m.id, st);
  });
  return states;
}

const PLAN_STATUS = {
  waiting: ["badge-plan", "Waiting for you · nothing changed yet"],
  approved: ["badge-ok", "Approved"],
  running: ["badge-ok", "Approved · in progress"],
  stopped: ["badge-warn", "Approved, then stopped by you"],
  done: ["badge-ok", "Approved and carried out"],
  declined: ["badge-warn", "Declined"],
  replaced: ["", "Followed by your reply"],
};

function selectChannel(channelId, pushHistory = true) {
  state.activeChannel = teamById(channelId) || agentById(channelId) ? channelId : defaultTeamId();
  renderChannels();
  updateChannelHeader();
  updateModeIndicators();
  syncUrl(pushHistory);
  setFieldError("chat-error", "");
  syncSendButton();
  syncQueuedBar();
  renderAttachments();
  loadChat(state.activeChannel).catch((e) => showToast(e.message, true));
}

function updateChannelHeader() {
  const agent = agentById(state.activeChannel);
  const team = agent ? null : teamById(state.activeChannel) || teams()[0];
  const pill = document.getElementById("bot-pill-btn");
  document.getElementById("bot-pill-avatar").innerHTML = avatarHtml(agent);
  document.getElementById("active-channel-title").textContent = agent ? agent.name : team?.name || "Team room";
  document.getElementById("active-channel-subtitle").textContent = agent
    ? `${kindLabel(agent)} · ${agent.role}`
    : team?.description || "Ask several agents at once";
  pill.disabled = !agent && !team;
  pill.setAttribute("aria-label", agent ? `Edit ${agent.name}` : `Edit ${team?.name || "Team"}`);

  document.getElementById("chat-input").placeholder = agent
    ? `Message ${agent.name}…`
    : `Message ${team?.name || "the team"}. Use @name to pick who answers…`;

  const strip = document.getElementById("crew-mentions");
  strip.classList.toggle("is-hidden", Boolean(agent));
  if (!agent) {
    const roster = teamMembers(team);
    strip.innerHTML =
      `<button type="button" class="mention-chip" data-mention="@all">@all</button>` +
      roster
        .map(
          (a) =>
            `<button type="button" class="mention-chip" data-mention="@${escapeHtml(a.id)}" translate="no">@${escapeHtml(a.name)}</button>`
        )
        .join("");
  }
}

function emptyStateHtml(agent, team = null) {
  const roster = team ? teamMembers(team) : agents();
  const sampleTwo = roster
    .slice(0, 2)
    .map((a) => `@${a.id}`)
    .join(" ");
  const starters = agent
    ? agent.kind === "advisor"
      ? ["Review my plan before I start: ", "What are the risks of this approach: "]
      : ["Look around this folder and summarise what is here.", "What do you remember about this project?"]
    : [
        "@all introduce yourselves in one line each.",
        sampleTwo ? `${sampleTwo} check this folder together.` : "Summarise what is in this folder.",
      ];
  const title = agent ? `What should ${agent.name} work on?` : `What should ${team?.name || "the team"} work on?`;
  const faces = agent
    ? avatarHtml(agent, "avatar-lg")
    : roster
        .slice(0, 5)
        .map((a) => avatarHtml(a, "avatar-lg"))
        .join("");
  const blurb = agent
    ? agent.kind === "advisor"
      ? `${agent.name} is an advisor: it reads and gives a second opinion, and never changes files.`
      : `${agent.name} is a co-worker: it reads, writes and runs the commands you allow. Tick "Plan first" to approve its plan before anything changes.`
    : `${team?.description || "Shared room"}. Mention agents with @name (or @all for ${roster.map((a) => a.name).join(", ")}).`;
  return `
    <div class="empty-stage">
      <div class="hero-card">
        <div class="hero-copy">
          <h2>${escapeHtml(title)}</h2>
          <p class="muted-line">${escapeHtml(blurb)}</p>
          ${
            agent && agent.kind === "advisor"
              ? ""
              : `<button type="button" class="btn btn-primary" data-plan-goal title="You describe the outcome and get a plan to approve. Nothing changes before that.">Plan a goal</button>`
          }
        </div>
        <div class="hero-faces" aria-hidden="true">${faces}</div>
      </div>
      <div class="starter-grid">
        ${starters
          .map(
            (s) =>
              `<button type="button" class="starter-btn" data-starter="${escapeHtml(s)}">${escapeHtml(s)}<span aria-hidden="true"> →</span></button>`
          )
          .join("")}
      </div>
    </div>`;
}

// The exact change of one file write: removed lines red, added lines green, as text that
// can be selected and copied.
function diffHtml(diff, sameBytes) {
  if (diff == null) return `<span>No diff: the file was not text before.</span>`;
  if (!diff) {
    return `<span>${sameBytes ? "Written again with the same content." : "Only line endings or the final newline changed."}</span>`;
  }
  const lines = diff.split("\n");
  const changed = lines.filter((l) => l[0] === "+" || l[0] === "-").length;
  const body = lines
    .map((l) => {
      const kind = l[0] === "+" ? "diff-add" : l[0] === "-" ? "diff-remove" : l[0] === "@" || l[0] === "…" ? "diff-head" : "";
      return `<span class="${kind}">${escapeHtml(l)}\n</span>`;
    })
    .join("");
  return `<details class="receipt-diff"><summary>Exact diff · ${fmtInt.format(changed)} changed ${changed === 1 ? "line" : "lines"}</summary><pre>${body}</pre></details>`;
}

function receiptHtml(m, plan) {
  const summary = [];
  const routeTag = (m.receipts || []).find((r) => r.route)?.route;
  if (routeTag) {
    summary.push(routeTag);
  } else if (m.tier_trajectory && m.tier_trajectory.length) {
    summary.push([...new Set(m.tier_trajectory)].join(" → "));
  }
  if (typeof m.cost_usd === "number") {
    summary.push(formatUsd(m.cost_usd));
  }
  if (m.tool_events && m.tool_events.length) {
    summary.push(`${m.tool_events.length} ${m.tool_events.length === 1 ? "step" : "steps"}`);
  }
  const files = (m.receipts || []).filter((r) => r.kind === "file");
  if (files.length) {
    summary.push(`${files.length} ${files.length === 1 ? "file changed" : "files changed"}`);
  }
  const shots = (m.receipts || []).filter((r) => r.kind === "screenshot");
  if (shots.length) {
    summary.push(`${shots.length} ${shots.length === 1 ? "screenshot" : "screenshots"}`);
  }
  if (m.advisor_calls) {
    summary.push("asked the advisor");
  }
  if (!summary.length) return "";

  const details = (m.tool_events || []).map((ev) => `<li>${escapeHtml(ev)}</li>`);
  // What changed, with enough to check it later: hashes of the file and the ledger entry.
  const changes = (m.receipts || []).map((r) => {
    const entry = r.ledger_seq == null ? "" : ` · activity log entry ${fmtInt.format(r.ledger_seq)}`;
    if (r.kind === "file") {
      return `<li class="receipt-change">
        <strong>${r.before_sha256 ? "Changed" : "Created"} ${escapeHtml(r.path)}</strong>${escapeHtml(entry)}
        <span>Before SHA-256 ${escapeHtml(r.before_sha256 || "(new file)")}</span>
        <span>After SHA-256 ${escapeHtml(r.after_sha256)}</span>
        ${diffHtml(r.diff, r.before_sha256 === r.after_sha256)}
      </li>`;
    }
    if (r.kind === "command") {
      return `<li class="receipt-change"><strong>Ran ${escapeHtml(r.command)}</strong> · exit ${escapeHtml(String(r.exit_code))}${escapeHtml(entry)}</li>`;
    }
    if (r.kind === "agent") {
      const verb = r.action === "create" ? "Created" : r.action === "update" ? "Updated" : "Removed";
      const scope = r.parent_id ? `sub-agent under ${r.parent_id}` : "Team agent";
      return `<li class="receipt-change"><strong>${verb} ${escapeHtml(r.name || r.id)}</strong> (${escapeHtml(r.agent_kind || "agent")} · ${escapeHtml(scope)})${escapeHtml(entry)}</li>`;
    }
    if (r.kind === "team") {
      const verb = r.action === "create" ? "Created" : r.action === "update" ? "Updated" : "Removed";
      return `<li class="receipt-change"><strong>${verb} team ${escapeHtml(r.name || r.id)}</strong> (${escapeHtml(String(r.member_count || 0))} members)${escapeHtml(entry)}</li>`;
    }
    if (r.kind === "screenshot") {
      const src = `/api/screenshots/${encodeURIComponent(r.file || "")}`;
      const dims = r.width && r.height ? `${r.width}×${r.height}` : "";
      return `<li class="receipt-change"><strong>Captured ${escapeHtml(r.label || "screen")}</strong>${dims ? ` (${escapeHtml(dims)})` : ""}${escapeHtml(entry)}<div class="receipt-shot-wrap"><img class="receipt-shot" src="${src}" alt="Desktop capture" loading="lazy" /></div></li>`;
    }
    if (r.kind === "computer") {
      const dry = r.dry_run ? '<span class="badge badge-plan">DRY-RUN</span> ' : "";
      return `<li class="receipt-change">${dry}<strong>${escapeHtml(r.summary || r.action || "Desktop action")}</strong>${escapeHtml(entry)}</li>`;
    }
    return "";
  });
  if (typeof m.cache_hit_ratio === "number") {
    details.push(`<li>${fmtPct.format(m.cache_hit_ratio)} of the prompt came from cache</li>`);
  }
  if (m.saved_prompt_chars) {
    details.push(`<li>${fmtInt.format(m.saved_prompt_chars)} characters kept out of the prompt</li>`);
  }
  if (m.advisor_calls) {
    details.push(`<li>Advisor consulted ${fmtInt.format(m.advisor_calls)} time(s)</li>`);
  }
  const timeline = plan
    ? plan.events.map(([what, when]) => `<li>${escapeHtml(what)} ${escapeHtml(fmtTime.format(new Date(when)))}</li>`)
    : [];
  return `
    <details class="receipt">
      <summary translate="no">Receipt · ${escapeHtml(summary.join(" · "))}</summary>
      <ul class="receipt-detail" translate="no">${details.join("") || "<li>No tools used</li>"}${changes.join("")}${timeline.join("")}</ul>
    </details>`;
}

function messageHtml(m, isLastAgentMessage, plan, canSave) {
  const time = escapeHtml(fmtTime.format(new Date(m.timestamp)));
  if (m.sender_kind === "system") {
    const note = m.text.startsWith(DECLINED_PREFIX) ? "msg-system is-note" : "msg-system";
    return `<div class="${note}" role="note">${escapeHtml(m.text)}</div>`;
  }
  const copy = `<button type="button" class="link-btn" data-copy-msg="${escapeHtml(m.id)}">Copy</button>`;
  if (m.sender_kind === "user") {
    return `
      <div class="msg-row is-user">
        <div class="msg-bubble">
          <div class="msg-body">${renderText(m.text)}</div>
        </div>
        <div class="msg-head"><span>You</span><span>${time}</span>
          <span class="msg-tools">${copy}<button type="button" class="link-btn" data-edit-new="${escapeHtml(m.id)}" title="Put this message back in the box to change and send again">Edit as new</button></span>
        </div>
      </div>`;
  }

  let badge = "";
  let actions = "";
  let planHead = "";
  if (m.mode === "plan" && plan) {
    const [tone, label] = PLAN_STATUS[plan.status];
    badge = `<span class="badge ${tone}">${escapeHtml(label)}</span>`;
    planHead = `<div class="plan-head"><strong>Plan · Revision ${fmtInt.format(plan.revision)}</strong><span translate="no">Owner: ${escapeHtml(m.sender_name)}</span></div>`;
    if (isLastAgentMessage) {
      actions = `
        <div class="msg-actions">
          <button type="button" class="btn btn-primary" data-approve-plan>Approve and run</button>
          <button type="button" class="btn btn-secondary" data-edit-plan>Edit plan</button>
          <button type="button" class="btn btn-secondary" data-decline-plan>Decline</button>
        </div>`;
    }
  } else if (m.mode === "review") {
    const approved = /^\s*APPROVE/i.test(m.text);
    badge = `<span class="badge ${approved ? "badge-ok" : "badge-warn"}">Second opinion · ${approved ? "approved" : "changes asked"}</span>`;
  } else if (m.mode === "stopped") {
    badge = `<span class="badge badge-warn">Stopped</span>`;
  } else if (canSave) {
    actions = `
      <div class="msg-actions">
        <button type="button" class="link-btn" data-save-skill="${escapeHtml(m.id)}" title="Keep the way this was done as a skill the agents can reuse">Save as skill</button>
      </div>`;
  }

  const senderProfile = agentByName(m.sender_name);
  const roleBadges = [];
  if (senderProfile?.parent_id) {
    roleBadges.push(`<span class="badge badge-sub">Sub-agent</span>`);
  }
  if (senderProfile?.kind === "advisor") {
    roleBadges.push(`<span class="badge badge-advisor">Advisor</span>`);
  }
  if (badge) roleBadges.push(badge);

  return `
    <div class="msg-row is-agent ${m.mode ? `is-${escapeHtml(m.mode)}` : ""}">
      ${avatarHtml(senderProfile)}
      <div class="msg-main">
        <div class="msg-head">
          <span class="msg-sender" translate="no">${escapeHtml(m.sender_name)}</span>
          <span>${time}</span>
          ${roleBadges.join("")}
          <span class="msg-tools">${copy}</span>
        </div>
        <div class="msg-bubble">
          ${planHead}
          <div class="msg-body">${renderText(m.text)}</div>
        </div>
        ${receiptHtml(m, plan)}
        ${actions}
      </div>
    </div>`;
}

function scrollChatToEnd() {
  const scrollEl = document.getElementById("main-content");
  scrollEl.scrollTop = scrollEl.scrollHeight;
}

async function loadChat(channelId) {
  const messages = await api(`/api/chats/${encodeURIComponent(channelId)}`);
  if (channelId !== state.activeChannel) return;
  const container = document.getElementById("chat-messages");
  document.getElementById("clear-chat-btn").hidden = !messages.length;

  if (!messages.length && !state.busy.has(channelId)) {
    const ag = agentById(channelId);
    const tm = ag ? null : teamById(channelId);
    container.innerHTML = emptyStateHtml(ag, tm);
    container.querySelectorAll(".starter-btn").forEach((btn) => {
      btn.addEventListener("click", () => {
        const input = document.getElementById("chat-input");
        input.value = btn.dataset.starter;
        input.dispatchEvent(new Event("input"));
        input.focus();
      });
    });
    container.querySelector("[data-plan-goal]")?.addEventListener("click", () => {
      const input = document.getElementById("chat-input");
      document.getElementById("opt-plan").checked = true;
      input.placeholder = "Describe the outcome. You get a plan to approve before anything changes…";
      input.focus();
    });
    return;
  }

  const last = messages[messages.length - 1];
  const plans = planStates(messages);
  state.shown = messages;
  // An approved plan whose run has not answered yet is in progress.
  if (state.busy.has(channelId)) {
    for (const plan of plans.values()) if (plan.status === "approved") plan.status = "running";
  }
  let day = "";
  const daySeparator = (m) => {
    const label = dayLabel(m.timestamp);
    if (label === day) return "";
    day = label;
    return `<div class="day-sep" role="separator">${escapeHtml(label)}</div>`;
  };
  // The answer to the latest request (a review may follow it) can be kept as a skill.
  const answer = messages
    .slice(messages.map((m) => m.sender_kind).lastIndexOf("user") + 1)
    .filter((m) => m.sender_kind === "agent" && !m.mode)
    .pop();
  container.innerHTML = messages
    .map(
      (m) => daySeparator(m) + messageHtml(m, m === last && m.sender_kind === "agent", plans.get(m.id), m === answer)
    )
    .join("");
  container.querySelector("[data-approve-plan]")?.addEventListener("click", () => {
    sendMessage(APPROVE_TEXT, { review: document.getElementById("opt-review").checked });
  });
  // Edit: the person says what to change and gets a new revision, still as a plan.
  container.querySelector("[data-edit-plan]")?.addEventListener("click", () => {
    const input = document.getElementById("chat-input");
    document.getElementById("opt-plan").checked = true;
    input.value = "Change the plan: ";
    input.dispatchEvent(new Event("input"));
    input.focus();
  });
  container.querySelector("[data-decline-plan]")?.addEventListener("click", async (e) => {
    try {
      await withBusyButton(e.currentTarget, "Declining…", () =>
        post(`/api/chats/${encodeURIComponent(channelId)}/decline`, {})
      );
      await refreshState();
      await loadChat(channelId);
    } catch (err) {
      setFieldError("chat-error", err.message);
    }
  });
  container.querySelector("[data-save-skill]")?.addEventListener("click", () => {
    // The request, not the approval of its plan.
    const asked = messages
      .slice(0, messages.indexOf(answer))
      .reverse()
      .find((m) => m.sender_kind === "user" && m.text.trim() !== APPROVE_TEXT);
    saveAsSkill(asked ? asked.text : "", answer.text);
  });
  // Back in a chat that is still waiting for its reply: show the "working" row again.
  if (state.busy.has(channelId)) {
    container.querySelector(".msg-actions")?.remove();
    container.insertAdjacentHTML("beforeend", pendingRowHtml(channelId));
  }
  scrollChatToEnd();
}

// Opens the skill form filled in from a finished run. It is saved as a draft: an agent only
// uses it after the person presses "Start using".
function saveAsSkill(request, answer) {
  openSettings("skills");
  const words = request.toLowerCase().match(/[a-z0-9]+/g) || [];
  document.getElementById("skill-name").value = words.slice(0, 4).join("-");
  document.getElementById("skill-desc").value = request.replace(/\s+/g, " ").trim().slice(0, 120);
  document.getElementById("skill-body").value = `When asked: ${request.trim()}\n\nDo it the way that worked:\n${answer.trim()}`;
  setFieldError("skill-error", "");
  const form = document.getElementById("skill-draft-form");
  form.scrollIntoView({ block: "nearest" });
  document.getElementById("skill-name").focus();
}

const MAX_ATTACH_FILES = 8;
const MAX_ATTACH_BYTES = 5 * 1024 * 1024;

function attached() {
  if (!state.attachments.has(state.activeChannel)) state.attachments.set(state.activeChannel, []);
  return state.attachments.get(state.activeChannel);
}

function renderAttachments() {
  const strip = document.getElementById("attach-strip");
  const files = attached();
  strip.classList.toggle("is-hidden", !files.length);
  strip.innerHTML = files
    .map(
      (f, i) =>
        `<span class="attach-chip" translate="no">${escapeHtml(f.path)} · ${fmtInt.format(Math.ceil(f.bytes / 1024))} KB<button type="button" class="link-btn" data-detach="${i}" aria-label="Leave ${escapeHtml(f.path)} out of this message" title="Leaves it out of this message. The file stays in the folder.">×</button></span>`
    )
    .join("");
}

// Copies files into the work folder, where the agents can read them, and lists them above
// the message box. The message then names their paths.
async function attachFiles(fileList) {
  const files = attached();
  for (const file of fileList) {
    if (files.length >= MAX_ATTACH_FILES) {
      showToast(`A message takes up to ${MAX_ATTACH_FILES} files.`, true);
      break;
    }
    if (!file.size || file.size > MAX_ATTACH_BYTES) {
      showToast(`${file.name}: a file must not be empty or over 5 MB.`, true);
      continue;
    }
    try {
      files.push(
        await api(`/api/files?name=${encodeURIComponent(file.name)}`, {
          method: "POST",
          headers: { "Content-Type": "application/octet-stream" },
          body: file,
        })
      );
    } catch (err) {
      showToast(`${file.name}: ${err.message}`, true);
    }
  }
  renderAttachments();
}

function renderLiveTraceHtml(events) {
  if (!events || !events.length) return "";
  return events
    .slice(-8)
    .map((ev) => {
      let cls = "is-thinking";
      let prefix = "…";
      if (ev.kind === "thought") {
        cls = "is-thought";
        prefix = "Thinking:";
      } else if (ev.kind === "action") {
        cls = "is-action";
        prefix = "→";
      } else if (ev.kind === "action_done") {
        cls = ev.ok === false ? "is-fail" : "is-done";
        prefix = ev.ok === false ? "✗" : "✓";
      }
      return `<li class="${cls}"><span>${prefix}</span><span>${escapeHtml(ev.summary)}</span></li>`;
    })
    .join("");
}

function pendingRowHtml(channelId) {
  const stopping = state.stopping.has(channelId);
  const traceItems = renderLiveTraceHtml(state.liveProgress.get(channelId));
  return `<div class="msg-row is-agent is-pending" data-pending="${escapeHtml(channelId)}">
       ${avatarHtml(agentById(channelId))}
       <div class="msg-main">
         <div class="msg-bubble"><span class="typing" aria-hidden="true"><i></i><i></i><i></i></span>
         <span class="muted-line" data-pending-text>${escapeHtml(pendingText(channelId))}</span>
         <button type="button" class="link-btn" data-stop-turn ${stopping ? "disabled" : ""}>${stopping ? "Stopping…" : "Stop"}</button></div>
         <ul class="live-trace" data-live-trace ${traceItems ? "" : "hidden"}>${traceItems}</ul>
       </div>
     </div>`;
}

// What the working row says: the task first, later how long it has been taking.
function pendingText(channelId) {
  const seconds = Math.round((Date.now() - (state.busySince.get(channelId) || Date.now())) / 1000);
  const what = state.stopping.has(channelId)
    ? "Stopping after the current step"
    : seconds < 15
      ? state.busy.get(channelId) || "Working"
      : seconds < 45
        ? "Still working"
        : "Taking a while. Other chats stay usable";
  return seconds < 3 ? `${what}…` : `${what} · ${fmtInt.format(seconds)} s`;
}

// Asks the server to stop the turn of a chat. The waiting send request then answers with
// what was done before the stop.
async function stopTurn(channel, btn = null) {
  const stopBtn =
    btn || document.querySelector(`[data-pending="${CSS.escape(channel)}"] [data-stop-turn]`);
  state.stopping.add(channel);
  if (stopBtn) {
    stopBtn.disabled = true;
    stopBtn.textContent = "Stopping…";
  }
  try {
    await post(`/api/chats/${encodeURIComponent(channel)}/stop`, {});
  } catch (err) {
    state.stopping.delete(channel);
    if (stopBtn) {
      stopBtn.disabled = false;
      stopBtn.textContent = "Stop";
    }
    showToast(err.message, true);
  }
}

// Shows the person's message and a "working" row at once, then swaps in the stored chat.
// Each chat waits for its own reply; other chats stay usable meanwhile.
async function sendMessage(
  text,
  {
    plan = false,
    review = false,
    channel = state.activeChannel,
    voiceLang = state.voiceLangFn?.() ?? null,
  } = {}
) {
  if (state.busy.has(channel)) return;
  const agent = agentById(channel);
  const container = document.getElementById("chat-messages");
  const who = agent ? agent.name : "The team";

  state.busy.set(channel, `${who} is ${plan ? "planning" : "working"}`);
  state.busySince.set(channel, Date.now());
  state.liveProgress.set(channel, []);
  syncSendButton();
  syncQueuedBar();
  state.voiceSyncFn?.();
  renderChannels();
  if (channel === state.activeChannel) {
    setFieldError("chat-error", "");
    container.querySelector(".empty-stage")?.remove();
    container.querySelector(".msg-actions")?.remove();
    if (text === APPROVE_TEXT) {
      container.querySelectorAll(".msg-head .badge-plan").forEach((badge) => {
        badge.className = `badge ${PLAN_STATUS.running[0]}`;
        badge.textContent = PLAN_STATUS.running[1];
      });
    }
    container.insertAdjacentHTML(
      "beforeend",
      `<div class="msg-row is-user"><div class="msg-bubble"><div class="msg-body">${renderText(text)}</div></div></div>
     ${pendingRowHtml(channel)}`
    );
    scrollChatToEnd();
    document.getElementById("chat-live").textContent = `${who} is working`;
  }

  let spokenThoughts = 0;
  let lastTraceCount = 0;
  const pollProgress = async () => {
    if (!state.busy.has(channel)) return;
    try {
      const data = await api(`/api/chats/${encodeURIComponent(channel)}/progress`);
      if (!state.busy.has(channel)) return;
      const events = Array.isArray(data?.events) ? data.events : [];
      state.liveProgress.set(channel, events);
      const thoughts = events.filter((e) => e.kind === "thought");
      if (thoughts.length > spokenThoughts) {
        spokenThoughts = thoughts.length;
        if (channel === state.activeChannel) {
          state.voiceSpeakFn?.(thoughts[thoughts.length - 1].summary, { isThought: true });
        }
      }
      if (channel === state.activeChannel) {
        const trace = document.querySelector(`[data-pending="${CSS.escape(channel)}"] [data-live-trace]`);
        if (trace) {
          trace.innerHTML = renderLiveTraceHtml(events);
          trace.hidden = events.length === 0;
          if (events.length > lastTraceCount) {
            lastTraceCount = events.length;
            scrollChatToEnd();
          }
        }
      }
    } catch {
      // Transient polling errors do not interrupt an active turn.
    }
  };
  const progressTimer = setInterval(pollProgress, 450);

  let replyTextToSpeak = "";
  try {
    const backend = resolvedBackend();
    const body = {
      message: text,
      simulate: backend === "simulate",
      backend,
      api_mode: state.apiEndpoint,
      mode: plan ? "plan" : "",
      review,
    };
    if (voiceLang && voiceLang !== "auto") {
      body.voice_lang = voiceLang;
    }
    const sent = await post(`/api/chats/${encodeURIComponent(channel)}/send`, body);
    const lastMsg = sent.messages[sent.messages.length - 1];
    const stopped = lastMsg?.mode === "stopped";
    if (!stopped && lastMsg?.sender_kind === "agent" && lastMsg.text) {
      replyTextToSpeak = lastMsg.text;
    }
    if (channel === state.activeChannel) {
      document.getElementById("chat-live").textContent = stopped ? `${who} stopped` : `${who} replied`;
    }
    if (plan && channel === state.activeChannel) document.getElementById("opt-plan").checked = false;
  } catch (err) {
    if (channel === state.activeChannel) setFieldError("chat-error", err.message);
    else showToast(`${who}: ${err.message}`, true);
    if (channel === state.activeChannel) {
      document.getElementById("chat-live").textContent = `No reply: ${err.message}`;
    }
  } finally {
    clearInterval(progressTimer);
    state.busy.delete(channel);
    state.busySince.delete(channel);
    state.liveProgress.delete(channel);
    state.stopping.delete(channel);
    syncSendButton();
    renderChannels();
    // The server stores the outcome either way (a failed turn leaves a "No reply" note).
    await loadChat(channel).catch((e) => showToast(e.message, true));
    syncQueuedBar();
    state.voiceSyncFn?.();
    const queued = state.queuedCommands.get(channel);
    if (queued) {
      state.queuedCommands.delete(channel);
      syncQueuedBar();
      sendMessage(queued.text, {
        plan: queued.plan,
        review: queued.review,
        channel,
        voiceLang: queued.voiceLang,
      });
    } else if (replyTextToSpeak && channel === state.activeChannel) {
      state.voiceSpeakFn?.(replyTextToSpeak, { isThought: false });
    }
    refreshState()
      .then(refreshActiveWorkspacePanel)
      .catch((e) => showToast(e.message, true));
  }
}

async function loadCanvas() {
  const mem = await api("/api/memory");
  if (!state.dirtyForms.has("memory")) {
    document.getElementById("soul-md").value = mem.soul_md || "";
    document.getElementById("mem-md").value = mem.memory_md || "";
    document.getElementById("user-md").value = mem.user_md || "";
  }
  const episodes = mem.episodes || [];
  document.getElementById("episodes-list").innerHTML = episodes.length
    ? episodes
        .slice(-10)
        .reverse()
        .map(
          (e, i) =>
            `<div class="episode-item"><span><strong translate="no">${escapeHtml(e.topic)}:</strong> ${escapeHtml(e.fact)}</span>
             <button type="button" class="link-btn" data-forget-note="${i}" aria-label="Forget this note">Forget</button></div>`
        )
        .join("")
    : `<p class="muted-line">Nothing yet. Agents add notes here as they work.</p>`;
  const shown = episodes.slice(-10).reverse();
  document.querySelectorAll("[data-forget-note]").forEach((btn) => {
    btn.addEventListener("click", async () => {
      const note = shown[Number(btn.dataset.forgetNote)];
      try {
        await withBusyButton(btn, "Forgetting…", () =>
          post("/api/memory", { forget_topic: note.topic, forget_fact: note.fact })
        );
        await loadCanvas();
      } catch (err) {
        showToast(err.message, true);
      }
    });
  });
}

async function loadViz() {
  const viz = await api("/api/viz");
  state.viz = viz;

  document.getElementById("viz-total-cost").textContent = formatUsd(viz.total_cost_usd);
  document.getElementById("viz-total-saved").textContent = formatUsd(viz.total_saved_usd);
  document.getElementById("viz-avg-cache").textContent = fmtPct.format(viz.avg_cache_hit_ratio);

  renderTopologySvg(viz);
  renderCacheChartSvg(viz);
  renderTierTable(viz.tier_summary || []);
}

function renderTopologySvg(viz) {
  const container = document.getElementById("viz-topology-svg");
  const pal = getThemePalette();
  const actors = viz.nodes.filter((n) => n.category === "orchestrator" || n.category === "actor");
  const tiers = viz.nodes.filter((n) => n.category === "tier");
  const sentinel = viz.nodes.filter((n) => n.category === "sentinel");
  const tools = viz.nodes.filter((n) => n.category === "tool");

  const colNodes = [
    { x: 10, list: actors },
    { x: 150, list: tiers },
    { x: 290, list: sentinel },
    { x: 424, list: tools },
  ];

  const maxRows = Math.max(actors.length, tiers.length, tools.length, 1);
  const height = Math.max(240, maxRows * 60 + 24);
  const width = 556;
  const positions = new Map();

  colNodes.forEach(({ x, list }) => {
    const gap = height / (list.length + 1);
    list.forEach((node, idx) => {
      positions.set(node.id, { x, y: Math.round(gap * (idx + 1) - 21), w: 122, h: 42, node });
    });
  });

  const edgesSvg = (viz.edges || [])
    .map((e) => {
      const a = positions.get(e.from);
      const b = positions.get(e.to);
      if (!a || !b) return "";
      const x1 = a.x + a.w;
      const y1 = a.y + a.h / 2;
      const x2 = b.x;
      const y2 = b.y + b.h / 2;
      const mx = Math.round((x1 + x2) / 2);
      const stroke = e.kind === "guard" ? pal.warn : e.kind === "tool" ? pal.ok : pal.accent;
      return `
        <path d="M ${x1} ${y1} C ${mx} ${y1}, ${mx} ${y2}, ${x2} ${y2}" fill="none" stroke="${stroke}" stroke-width="2" opacity="0.78" />
        <text x="${mx}" y="${Math.round((y1 + y2) / 2) - 4}" text-anchor="middle" font-size="11" fill="${pal.muted}">${fmtInt.format(e.count)}</text>`;
    })
    .join("");

  const nodesSvg = Array.from(positions.values())
    .map(({ x, y, w, h, node }) => {
      const stroke =
        node.errors > 0
          ? pal.danger
          : node.id === "tier:neon"
            ? pal.neon
            : node.category === "sentinel"
              ? pal.warn
              : pal.accent;
      const fill = node.hits > 0 ? pal.surface : pal.bg;
      return `
        <g class="topo-node" tabindex="0" role="button" aria-label="${escapeHtml(`${node.label}: ${node.detail}`)}" data-node-id="${escapeHtml(node.id)}">
          <rect x="${x}" y="${y}" width="${w}" height="${h}" rx="7" fill="${fill}" stroke="${stroke}" stroke-width="1.5" />
          <text x="${x + 8}" y="${y + 18}" font-size="13" font-weight="600" fill="${pal.ink}">${escapeHtml(node.label.slice(0, 15))}</text>
          <text x="${x + 8}" y="${y + 34}" font-size="11" fill="${pal.muted}">${fmtInt.format(node.hits)} · ${formatUsd(node.cost_usd)}</text>
        </g>`;
    })
    .join("");

  container.innerHTML = `<svg viewBox="0 0 ${width} ${height}" role="group" aria-label="Who called what">${edgesSvg}${nodesSvg}</svg>`;

  const inspectNode = (nodeId) => {
    const found = viz.nodes.find((n) => n.id === nodeId);
    if (found) {
      document.getElementById("viz-node-inspector").textContent = `${found.label}: ${found.detail}`;
    }
  };

  container.querySelectorAll(".topo-node").forEach((el) => {
    el.addEventListener("click", () => inspectNode(el.dataset.nodeId));
    el.addEventListener("keydown", (ev) => {
      if (ev.key === "Enter" || ev.key === " ") {
        ev.preventDefault();
        inspectNode(el.dataset.nodeId);
      }
    });
  });
}

function renderCacheChartSvg(viz) {
  const container = document.getElementById("viz-cache-svg");
  const pal = getThemePalette();
  const series = (viz.cache_series || []).slice(-12);
  if (!series.length) {
    container.innerHTML = `<p class="muted-line">Send a message to see token use here.</p>`;
    return;
  }

  const width = 560;
  const height = 210;
  const padLeft = 52;
  const padBottom = 28;
  const chartW = width - padLeft - 14;
  const chartH = height - padBottom - 20;
  const maxTokens = Math.max(...series.map((p) => p.input_tokens + p.output_tokens), 1000);
  const barW = Math.max(14, Math.min(32, Math.floor(chartW / series.length) - 6));

  const bars = series
    .map((pt, idx) => {
      const x = padLeft + idx * (barW + 6);
      const uncached = Math.max(0, pt.input_tokens - pt.cached_tokens);
      const hCached = Math.round((pt.cached_tokens / maxTokens) * chartH);
      const hUncached = Math.round((uncached / maxTokens) * chartH);
      const hOut = Math.round((pt.output_tokens / maxTokens) * chartH);
      const base = height - padBottom;
      const yCached = base - hCached;
      const yUncached = yCached - hUncached;
      const yOut = yUncached - hOut;

      return `
        <g>
          <rect x="${x}" y="${yCached}" width="${barW}" height="${hCached}" fill="${pal.ok}" />
          <rect x="${x}" y="${yUncached}" width="${barW}" height="${hUncached}" fill="${pal.accent}" />
          <rect x="${x}" y="${yOut}" width="${barW}" height="${hOut}" fill="${pal.warn}" />
          <text x="${x + barW / 2}" y="${height - 10}" text-anchor="middle" font-size="10.5" fill="${pal.muted}">#${pt.seq}</text>
        </g>`;
    })
    .join("");

  container.innerHTML = `
    <svg viewBox="0 0 ${width} ${height}" role="img" aria-label="Tokens per model call: cached, not cached, output">
      <line x1="${padLeft}" y1="16" x2="${padLeft}" y2="${height - padBottom}" stroke="${pal.border}" />
      <line x1="${padLeft}" y1="${height - padBottom}" x2="${width - 10}" y2="${height - padBottom}" stroke="${pal.border}" />
      <text x="4" y="24" font-size="10.5" fill="${pal.muted}">${fmtInt.format(maxTokens)}</text>
      <text x="4" y="${height - padBottom}" font-size="10.5" fill="${pal.muted}">0</text>
      ${bars}
      <rect x="${padLeft}" y="4" width="10" height="10" fill="${pal.ok}" />
      <text x="${padLeft + 14}" y="13" font-size="11" fill="${pal.ink}">Cached</text>
      <rect x="${padLeft + 124}" y="4" width="10" height="10" fill="${pal.accent}" />
      <text x="${padLeft + 138}" y="13" font-size="11" fill="${pal.ink}">Not cached</text>
      <rect x="${padLeft + 214}" y="4" width="10" height="10" fill="${pal.warn}" />
      <text x="${padLeft + 228}" y="13" font-size="11" fill="${pal.ink}">Output</text>
    </svg>`;
}

function renderTierTable(rows) {
  const tbody = document.getElementById("viz-tier-tbody");
  tbody.innerHTML = rows
    .map(
      (r) => `
      <tr>
        <td><code translate="no">${escapeHtml(r.model_id)}</code></td>
        <td>${fmtInt.format(r.calls)}</td>
        <td>${formatUsd(r.cost_usd)}</td>
        <td class="ok-text">${formatUsd(r.saved_usd)}</td>
      </tr>`
    )
    .join("");
}

async function loadActivity() {
  const [viz, ledger] = await Promise.all([api("/api/viz"), api("/api/ledger")]);
  state.viz = viz;
  const shown = (ledger.entries || []).length;
  const statusEl = document.getElementById("ledger-status-line");
  statusEl.textContent = ledger.verified
    ? `Log intact: ${fmtInt.format(ledger.total)} events, none altered.`
    : `Log check failed: ${ledger.message}`;
  statusEl.classList.toggle("danger-text", !ledger.verified);

  const lanes = viz.swimlanes || [];
  document.getElementById("viz-swimlanes").innerHTML = lanes.length
    ? lanes
        .map(
          (lane) => `
          <div class="swimlane-row">
            <div class="swimlane-actor" translate="no">${escapeHtml(lane.actor)}</div>
            <div class="swimlane-events">
              ${lane.events
                .map(
                  (ev) =>
                    `<span class="lane-step ${ev.status === "warn" ? "is-warn" : ev.status === "denied" ? "is-denied" : ""}" title="${escapeHtml(ev.summary)}" translate="no">#${ev.seq} ${escapeHtml(ev.kind)}</span>`
                )
                .join("")}
            </div>
          </div>`
        )
        .join("")
    : `<p class="muted-line">Nothing has happened yet. Send a message to see it here.</p>`;

  document.getElementById("ledger-tbody").innerHTML =
    (ledger.entries || [])
      .slice()
      .reverse()
      .map(
        (e) => `
      <tr>
        <td>#${e.seq}</td>
        <td><code translate="no">${escapeHtml(e.actor)}</code></td>
        <td><code translate="no">${escapeHtml(e.kind)}</code></td>
        <td><code translate="no">${escapeHtml(e.hash.slice(0, 10))}</code></td>
      </tr>`
      )
      .join("") +
    (shown < ledger.total
      ? `<tr><td colspan="4" class="muted-line">Showing the newest ${fmtInt.format(shown)} of ${fmtInt.format(ledger.total)}.</td></tr>`
      : "");
}

async function loadSkillsTable() {
  const [skills, templates] = await Promise.all([api("/api/skills"), api("/api/skills/templates")]);
  const skBody = document.getElementById("skills-tbody");
  skBody.innerHTML = (skills || []).length
    ? skills
        .map(
          (s) => `
      <tr>
        <td><code translate="no">${escapeHtml(s.name)}</code></td>
        <td class="${s.quarantined ? "warn-text" : "ok-text"}">${s.quarantined ? "Draft" : "In use"}</td>
        <td>${escapeHtml(s.description)}</td>
        <td>${
          s.quarantined
            ? `<button type="button" class="btn btn-secondary" data-promote="${escapeHtml(s.name)}">Start using</button>`
            : ""
        }</td>
      </tr>`
        )
        .join("")
    : `<tr><td colspan="4" class="muted-line">No skills yet. Add a ready-made one below.</td></tr>`;

  skBody.querySelectorAll("[data-promote]").forEach((btn) => {
    btn.addEventListener("click", async () => {
      try {
        await withBusyButton(btn, "Adding…", async () => {
          await post("/api/skills/promote", { name: btn.dataset.promote });
          await refreshState();
          await loadSkillsTable();
          showToast("Skill is now in use");
        });
      } catch (e) {
        showToast(e.message, true);
      }
    });
  });

  const list = document.getElementById("templates-list");
  list.innerHTML = (templates || [])
    .map(
      (t) => `
      <div class="template-item">
        <div>
          <strong translate="no">${escapeHtml(t.slug)}</strong>
          <p class="muted-line">${escapeHtml(t.description)}</p>
        </div>
        ${
          t.installed
            ? `<span class="ok-text">Added</span>`
            : `<button type="button" class="btn btn-secondary" data-template="${escapeHtml(t.slug)}">Add</button>`
        }
      </div>`
    )
    .join("");
  list.querySelectorAll("[data-template]").forEach((btn) => {
    btn.addEventListener("click", async () => {
      try {
        await withBusyButton(btn, "Adding…", async () => {
          await post("/api/skills/templates", { slug: btn.dataset.template });
          await refreshState();
          await loadSkillsTable();
          showToast(`Added skill ${btn.dataset.template}`);
        });
      } catch (e) {
        showToast(e.message, true);
      }
    });
  });
}

function openConfirmDialog(title, message, okLabel, onConfirm) {
  document.getElementById("confirm-title").textContent = title;
  document.getElementById("confirm-message").textContent = message;
  document.getElementById("confirm-ok-btn").textContent = okLabel;
  state.pendingConfirm = onConfirm;
  document.getElementById("confirm-dialog").showModal();
  document.getElementById("confirm-cancel-btn").focus();
}

function renderSecretsTable(secrets) {
  const tbody = document.getElementById("secrets-tbody");
  if (!secrets.length) {
    tbody.innerHTML = `<tr><td colspan="4" class="muted-line">No secrets yet.</td></tr>`;
    return;
  }
  tbody.innerHTML = secrets
    .map(
      (s) => `
      <tr>
        <td><code translate="no">{{SECRET:${escapeHtml(s.handle)}}}</code></td>
        <td>${escapeHtml((s.allowed_tools || []).join(", "))}</td>
        <td>${escapeHtml((s.allowed_targets || []).join(", "))}</td>
        <td><button type="button" class="btn btn-danger" data-del-secret="${escapeHtml(s.handle)}">Remove</button></td>
      </tr>`
    )
    .join("");

  tbody.querySelectorAll("[data-del-secret]").forEach((btn) => {
    btn.addEventListener("click", () => {
      const handle = btn.dataset.delSecret;
      openConfirmDialog(
        "Remove this secret?",
        `Agents that use {{SECRET:${handle}}} will fail until you add it again.`,
        "Remove secret",
        async () => {
          renderAppState(await api(`/api/secrets/${encodeURIComponent(handle)}`, { method: "DELETE" }));
          showToast(`Removed secret ${handle}`);
        }
      );
    });
  });
}

// One dialog creates and edits agents. `agent` is null for a new one.
function openAgentDialog(agent = null, defaultParentId = null) {
  state.editingAgentId = agent ? agent.id : null;
  const form = document.getElementById("agent-form");
  form.reset();
  setFieldError("agent-error", "");
  document.getElementById("agent-dialog-title").textContent = agent
    ? `Edit ${agent.name}`
    : defaultParentId
      ? "New sub-agent"
      : "New agent";
  document.getElementById("agent-delete-btn").hidden = !agent;

  const parentSel = document.getElementById("agent-parent-input");
  const candidates = agents().filter((a) => !agent || a.id !== agent.id);
  parentSel.innerHTML =
    `<option value="">None (top-level Team agent)</option>` +
    candidates
      .map(
        (a) =>
          `<option value="${escapeHtml(a.id)}">${escapeHtml(a.name)} (${escapeHtml(kindLabel(a))})</option>`
      )
      .join("");
  parentSel.value = agent ? agent.parent_id || "" : defaultParentId || "";

  const chosenIcon = agent ? agentIconKey(agent) : "bot";
  document.getElementById("agent-icon-picker").innerHTML = AGENT_ICONS.map(
    (key) => `
      <label class="icon-choice" title="${key}">
        <input type="radio" name="agent_icon" value="${key}" ${key === chosenIcon ? "checked" : ""} />
        <span class="avatar tone-pick">${iconSvg(key)}</span>
        <span class="sr-only">${key}</span>
      </label>`
  ).join("");

  if (agent) {
    document.getElementById("agent-name-input").value = agent.name;
    document.getElementById("agent-role-input").value = agent.role;
    document.getElementById("agent-focus-input").value = agent.system_focus;
    document.getElementById("agent-tier-input").value = agent.default_tier || "";
    document.getElementById("agent-provider-input").value = agent.provider || "";
    document.getElementById("agent-model-input").value = agent.model || "";
    document.getElementById("agent-effort-input").value = agent.effort || "";
    document.getElementById("agent-budget-input").value = agent.budget_usd;
    form.elements.agent_kind.value = agent.kind || "coworker";
  }
  document.getElementById("agent-dialog").showModal();
  document.getElementById("agent-name-input").focus();
}

async function saveAgent() {
  const form = document.getElementById("agent-form");
  const required = [
    ["agent-name-input", "Give the agent a name."],
    ["agent-role-input", "Say in a few words what it does."],
    ["agent-focus-input", "Add a line of instructions."],
  ];
  for (const [id, msg] of required) {
    if (!document.getElementById(id).value.trim()) {
      setFieldError("agent-error", msg, id);
      return;
    }
  }
  const budget = parseFloat(document.getElementById("agent-budget-input").value);
  if (!Number.isFinite(budget) || budget <= 0) {
    setFieldError("agent-error", "The spending limit must be above $0.", "agent-budget-input");
    return;
  }
  setFieldError("agent-error", "");
  try {
    await withBusyButton(document.getElementById("agent-save-btn"), "Saving…", async () => {
      await post("/api/agents", {
        id: state.editingAgentId,
        name: document.getElementById("agent-name-input").value.trim(),
        role: document.getElementById("agent-role-input").value.trim(),
        system_focus: document.getElementById("agent-focus-input").value.trim(),
        default_tier: document.getElementById("agent-tier-input").value || null,
        provider: document.getElementById("agent-provider-input").value || null,
        model: document.getElementById("agent-model-input").value.trim() || null,
        effort: document.getElementById("agent-effort-input").value || null,
        budget_usd: budget,
        kind: form.elements.agent_kind.value,
        icon: form.elements.agent_icon.value,
        parent_id: document.getElementById("agent-parent-input").value || null,
      });
      document.getElementById("agent-dialog").close();
      await refreshState();
      showToast(state.editingAgentId ? "Agent saved" : "Agent added to the team");
    });
  } catch (err) {
    setFieldError("agent-error", err.message, "agent-name-input");
  }
}

function openTeamDialog(team = null) {
  state.editingTeamId = team ? team.id : null;
  const form = document.getElementById("team-form");
  form.reset();
  setFieldError("team-error", "");
  document.getElementById("team-dialog-title").textContent = team ? `Edit ${team.name}` : "New team";
  document.getElementById("team-delete-btn").hidden = !team || teams().length <= 1;

  const selected = new Set((team && team.member_ids) || []);
  document.getElementById("team-members-list").innerHTML = agents()
    .map(
      (a) => `
      <label class="choice">
        <input type="checkbox" name="team_member" value="${escapeHtml(a.id)}" ${selected.has(a.id) ? "checked" : ""} />
        <span><strong translate="no">${escapeHtml(a.name)}</strong> <span class="muted-line">${escapeHtml(kindLabel(a))}</span></span>
      </label>`
    )
    .join("");

  if (team) {
    document.getElementById("team-name-input").value = team.name;
    document.getElementById("team-desc-input").value = team.description || "";
  }
  document.getElementById("team-dialog").showModal();
  document.getElementById("team-name-input").focus();
}

async function saveTeam() {
  const name = document.getElementById("team-name-input").value.trim();
  if (!name) {
    setFieldError("team-error", "Give the team a name.", "team-name-input");
    return;
  }
  setFieldError("team-error", "");
  const memberIds = Array.from(document.querySelectorAll('input[name="team_member"]:checked')).map((el) => el.value);
  try {
    await withBusyButton(document.getElementById("team-save-btn"), "Saving…", async () => {
      const updated = await post("/api/teams", {
        id: state.editingTeamId,
        name,
        description: document.getElementById("team-desc-input").value.trim(),
        member_ids: memberIds,
      });
      document.getElementById("team-dialog").close();
      await refreshState();
      if (!state.editingTeamId && updated.length) {
        selectChannel(updated[updated.length - 1].id);
      }
      showToast(state.editingTeamId ? "Team saved" : "Team created");
    });
  } catch (err) {
    setFieldError("team-error", err.message, "team-name-input");
  }
}

function buildCommandItems() {
  const items = [
    ...teams().map((t) => ({
      label: `Team: ${t.name}`,
      hint: "Team chat",
      run: () => selectChannel(t.id),
    })),
    ...agents().map((a) => ({
      label: `Chat with ${a.name}`,
      hint: kindLabel(a),
      run: () => selectChannel(a.id),
    })),
    { label: "New team", hint: "Team", run: () => openTeamDialog() },
    { label: "New agent", hint: "Team", run: () => openAgentDialog() },
    { label: "Agents and sub-agents", hint: "Side panel", run: () => setWorkspaceDrawer(true, "agents") },
    { label: "Shared notes", hint: "Side panel", run: () => setWorkspaceDrawer(true, "canvas") },
    { label: "Activity map and costs", hint: "Side panel", run: () => setWorkspaceDrawer(true, "map") },
    { label: "Activity log", hint: "Side panel", run: () => setWorkspaceDrawer(true, "activity") },
    { label: "Folder: switch or create", hint: "Folder", run: () => openFolderDialog() },
    { label: "Settings: API key, budget, advisor", hint: "Settings", run: () => openSettings("connection") },
    { label: "Settings: allowed commands and secrets", hint: "Settings", run: () => openSettings("safety") },
    { label: "Settings: skills", hint: "Settings", run: () => openSettings("skills") },
    { label: "Settings: schedules", hint: "Settings", run: () => openSettings("routines") },
    {
      label: state.theme === "dark" ? "Switch to light mode" : "Switch to dark mode",
      hint: "Theme",
      run: () => applyTheme(state.theme === "dark" ? "light" : "dark"),
    },
  ];
  return items;
}

function openCommandPalette() {
  const input = document.getElementById("cmdk-input");
  input.value = "";
  state.cmdkIndex = 0;
  renderCommandPalette("");
  document.getElementById("cmdk-dialog").showModal();
  input.focus();
}

function renderCommandPalette(query) {
  const q = query.trim().toLowerCase();
  const all = buildCommandItems();
  state.cmdkItems = q ? all.filter((i) => i.label.toLowerCase().includes(q)) : all;
  if (state.cmdkIndex >= state.cmdkItems.length) {
    state.cmdkIndex = 0;
  }
  const list = document.getElementById("cmdk-list");
  if (!state.cmdkItems.length) {
    list.innerHTML = `<p class="muted-line">Nothing matches.</p>`;
    return;
  }
  list.innerHTML = state.cmdkItems
    .map(
      (item, idx) => `
      <button type="button" role="option" aria-selected="${idx === state.cmdkIndex}" class="cmdk-item ${idx === state.cmdkIndex ? "is-selected" : ""}" data-cmdk-idx="${idx}">
        <span>${escapeHtml(item.label)}</span>
        <span class="cmdk-hint">${escapeHtml(item.hint)}</span>
      </button>`
    )
    .join("");

  list.querySelectorAll(".cmdk-item").forEach((btn) => {
    btn.addEventListener("click", () => {
      const target = state.cmdkItems[Number(btn.dataset.cmdkIdx)];
      document.getElementById("cmdk-dialog").close();
      if (target) target.run();
    });
  });
  list.querySelector(".is-selected")?.scrollIntoView({ block: "nearest" });
}

function wireTablistKeyboard(tablist) {
  const tabs = Array.from(tablist.querySelectorAll('[role="tab"]'));
  tabs.forEach((tab, idx) => {
    tab.addEventListener("keydown", (ev) => {
      if (ev.key === "ArrowRight" || ev.key === "ArrowLeft") {
        ev.preventDefault();
        const dir = ev.key === "ArrowRight" ? 1 : -1;
        const next = tabs[(idx + dir + tabs.length) % tabs.length];
        next.focus();
        next.click();
      }
    });
  });
}

function readAllowlist() {
  return document
    .getElementById("cfg-allowlist")
    .value.split(/\r?\n/)
    .map((s) => s.trim())
    .filter(Boolean);
}

async function switchCell(path) {
  const data = await post("/api/cell/select", { path });
  // Another folder has its own settings and notes: unsaved edits belong to the old one.
  state.dirtyForms.clear();
  renderAppState(data);
  await loadChat(state.activeChannel);
  await refreshActiveWorkspacePanel();
  setFieldError("cell-error", "");
  document.getElementById("folder-dialog").close();
  showToast(`Now working in ${shortenFolderName(data.active_cell)}`);
}

function wireEvents() {
  const on = (id, event, handler) => document.getElementById(id).addEventListener(event, handler);

  window.addEventListener("popstate", applyRouteFromUrl);
  window.addEventListener("beforeunload", (ev) => {
    if (state.dirtyForms.size > 0) {
      ev.preventDefault();
      ev.returnValue = "";
    }
  });

  on("theme-toggle-btn", "click", () => applyTheme(state.theme === "dark" ? "light" : "dark"));
  on("cmdk-open-btn", "click", openCommandPalette);
  on("cmdk-close-btn", "click", () => document.getElementById("cmdk-dialog").close());

  const cmdkInput = document.getElementById("cmdk-input");
  cmdkInput.addEventListener("input", () => {
    state.cmdkIndex = 0;
    renderCommandPalette(cmdkInput.value);
  });
  cmdkInput.addEventListener("keydown", (ev) => {
    const count = state.cmdkItems.length;
    if ((ev.key === "ArrowDown" || ev.key === "ArrowUp") && count) {
      ev.preventDefault();
      state.cmdkIndex = (state.cmdkIndex + (ev.key === "ArrowDown" ? 1 : count - 1)) % count;
      renderCommandPalette(cmdkInput.value);
    } else if (ev.key === "Enter") {
      ev.preventDefault();
      const target = state.cmdkItems[state.cmdkIndex];
      document.getElementById("cmdk-dialog").close();
      if (target) target.run();
    }
  });

  let lastEscAt = 0;
  document.addEventListener("keydown", (ev) => {
    if ((ev.ctrlKey || ev.metaKey) && ev.key.toLowerCase() === "k") {
      ev.preventDefault();
      openCommandPalette();
    } else if (ev.key === "Escape") {
      setMobileSidebar(false);
      if (!document.querySelector("dialog[open]")) {
        if (state.voiceSpeaking) {
          state.voiceInterruptFn?.({ stopTts: true, stopAgent: false });
        }
        const now = Date.now();
        if (now - lastEscAt <= 600) {
          lastEscAt = 0;
          triggerComputerKill();
        } else {
          lastEscAt = now;
        }
      }
    }
  });

  on("mobile-menu-btn", "click", () => {
    if (isCompactViewport()) setMobileSidebar(true);
    else setDesktopSidebarCollapsed(false);
  });
  on("sidebar-close-btn", "click", () => {
    if (isCompactViewport()) setMobileSidebar(false);
    else setDesktopSidebarCollapsed(true);
  });
  on("drawer-backdrop", "click", () => setMobileSidebar(false));

  on("workspace-toggle-btn", "click", () => setWorkspaceDrawer(!state.workspaceOpen, state.activePanel));
  on("workspace-close-btn", "click", () => setWorkspaceDrawer(false));
  on("open-agents-btn", "click", () => {
    setMobileSidebar(false);
    setWorkspaceDrawer(true, "agents");
  });
  on("panel-new-team-btn", "click", () => openTeamDialog());
  on("panel-new-agent-btn", "click", () => openAgentDialog());
  on("open-map-btn", "click", () => {
    setMobileSidebar(false);
    setWorkspaceDrawer(true, "map");
  });
  on("open-folder-settings-btn", "click", () => {
    setMobileSidebar(false);
    openFolderDialog();
  });
  on("folder-close-btn", "click", () => document.getElementById("folder-dialog").close());
  on("open-settings-btn", "click", () => {
    setMobileSidebar(false);
    openSettings("connection");
  });
  on("setup-connect-btn", "click", () => {
    openSettings("connection");
    document.getElementById("cfg-api-key").focus();
  });
  on("composer-mode-btn", "click", () => openSettings("connection"));
  on("settings-close-btn", "click", () => document.getElementById("settings-dialog").close());

  document.querySelectorAll('[role="tablist"]').forEach(wireTablistKeyboard);
  document.querySelectorAll("[data-panel]").forEach((btn) => {
    btn.addEventListener("click", () => setWorkspaceDrawer(true, btn.dataset.panel));
  });
  document.querySelectorAll("[data-stab]").forEach((btn) => {
    btn.addEventListener("click", () => openSettings(btn.dataset.stab));
  });

  on("confirm-cancel-btn", "click", () => {
    state.pendingConfirm = null;
    document.getElementById("confirm-dialog").close();
  });
  on("confirm-ok-btn", "click", async () => {
    const fn = state.pendingConfirm;
    state.pendingConfirm = null;
    document.getElementById("confirm-dialog").close();
    if (fn) {
      try {
        await fn();
      } catch (err) {
        showToast(err.message, true);
      }
    }
  });

  // Teams & agents: create, edit, remove.
  on("new-team-btn", "click", () => {
    setMobileSidebar(false);
    openTeamDialog();
  });
  on("team-cancel-btn", "click", () => document.getElementById("team-dialog").close());
  on("team-form", "submit", (e) => {
    e.preventDefault();
    saveTeam();
  });
  on("team-delete-btn", "click", () => {
    const team = teamById(state.editingTeamId);
    if (!team) return;
    document.getElementById("team-dialog").close();
    openConfirmDialog(
      `Remove ${team.name}?`,
      "The team leaves the sidebar. Its chat history stays on disk.",
      "Remove team",
      async () => {
        await api(`/api/teams/${encodeURIComponent(team.id)}`, { method: "DELETE" });
        await refreshState();
        selectChannel(state.activeChannel, false);
        showToast(`Removed ${team.name}`);
      }
    );
  });
  on("new-agent-btn", "click", () => {
    setMobileSidebar(false);
    openAgentDialog();
  });
  on("bot-pill-btn", "click", () => {
    const agent = agentById(state.activeChannel);
    if (agent) return openAgentDialog(agent);
    const team = teamById(state.activeChannel);
    if (team) openTeamDialog(team);
  });
  on("agent-cancel-btn", "click", () => document.getElementById("agent-dialog").close());
  on("agent-form", "submit", (e) => {
    e.preventDefault();
    saveAgent();
  });
  on("agent-delete-btn", "click", () => {
    const agent = agentById(state.editingAgentId);
    if (!agent) return;
    document.getElementById("agent-dialog").close();
    openConfirmDialog(
      `Remove ${agent.name}?`,
      "The agent leaves the team. Its chat history stays on disk.",
      "Remove agent",
      async () => {
        await api(`/api/agents/${encodeURIComponent(agent.id)}`, { method: "DELETE" });
        await refreshState();
        selectChannel(state.activeChannel, false);
        showToast(`Removed ${agent.name}`);
      }
    );
  });

  on("clear-chat-btn", "click", () => {
    openConfirmDialog(
      "Clear this chat?",
      "The messages are deleted and the agent forgets this conversation. The activity log keeps its record.",
      "Clear chat",
      async () => {
        await api(`/api/chats/${encodeURIComponent(state.activeChannel)}`, { method: "DELETE" });
        await loadChat(state.activeChannel);
      }
    );
  });

  // Mention chips are re-rendered with the team, so listen on the strip.
  on("crew-mentions", "click", (ev) => {
    const chip = ev.target.closest("[data-mention]");
    if (!chip) return;
    const input = document.getElementById("chat-input");
    const token = chip.dataset.mention;
    if (!input.value.split(/\s+/).includes(token)) {
      const spacer = input.value.length > 0 && !/\s$/.test(input.value) ? " " : "";
      input.value = `${input.value}${spacer}${token} `;
    }
    input.focus();
  });

  const chatInput = document.getElementById("chat-input");
  chatInput.addEventListener("input", (ev) => {
    chatInput.style.height = "auto";
    chatInput.style.height = `${Math.min(chatInput.scrollHeight, 160)}px`;
    if (ev.isTrusted) {
      state.voiceManualEditFn?.(chatInput.value);
    }
  });
  chatInput.addEventListener("keydown", (ev) => {
    if (ev.key === "Enter" && !ev.shiftKey && !ev.isComposing) {
      ev.preventDefault();
      document.getElementById("chat-form").requestSubmit();
    }
  });

  on("channel-filter", "input", renderChannels);

  const attachInput = document.getElementById("attach-input");
  on("attach-btn", "click", () => attachInput.click());

  on("computer-status-btn", "click", () => {
    const mode = state.app?.config?.computer_use || "off";
    if (mode === "control") {
      triggerComputerKill();
    } else {
      openSettings("connection");
    }
  });

  const SpeechRec = window.SpeechRecognition || window.webkitSpeechRecognition;
  const voiceBtn = document.getElementById("voice-btn");
  const voiceLabel = document.getElementById("voice-btn-label");
  const voiceBar = document.getElementById("voice-bar");
  const voiceLiveText = document.getElementById("voice-live-text");
  const voiceLangSelect = document.getElementById("voice-lang-select");
  const voiceSelect = document.getElementById("voice-select");
  const voiceInterruptBtn = document.getElementById("voice-interrupt-btn");
  const voiceStopBtn = document.getElementById("voice-stop-btn");
  const optVoiceAuto = document.getElementById("opt-voice-auto");
  const optVoiceSpeak = document.getElementById("opt-voice-speak");
  const optCursorOrb = document.getElementById("opt-cursor-orb");
  const optWakeWord = document.getElementById("opt-wake-word");
  const voiceWakeInput = document.getElementById("voice-wake-word");

  const WAKE_WINDOW_MS = 12_000;

  const VOICE_LANGUAGES = [
    ["auto", "Auto (Browser)"],
    ["en-US", "English (US)"],
    ["en-GB", "English (UK)"],
    ["ar-SA", "العربية"],
    ["ar-IQ", "العربية (العراق)"],
    ["ar-EG", "العربية (مصر)"],
    ["de-DE", "Deutsch"],
    ["fr-FR", "Français"],
    ["es-ES", "Español"],
    ["tr-TR", "Türkçe"],
    ["it-IT", "Italiano"],
    ["pt-BR", "Português"],
    ["nl-NL", "Nederlands"],
    ["ru-RU", "Русский"],
    ["zh-CN", "中文"],
    ["ja-JP", "日本語"],
    ["ko-KR", "한국어"],
    ["hi-IN", "हिन्दी"],
  ];

  const INTERRUPT_WORDS = new Set([
    "stop",
    "cancel",
    "wait",
    "hold on",
    "never mind",
    "nevermind",
    "quiet",
    "be quiet",
    "pause",
    "shut up",
    "توقف",
    "قف",
    "انتظر",
    "الغاء",
    "إلغاء",
    "اسكت",
    "بس",
    "stopp",
    "halt",
    "warte",
    "abbrechen",
    "ruhe",
    "arrête",
    "arrete",
    "attends",
    "annule",
    "silence",
    "para",
    "detente",
    "espera",
    "cancela",
    "silencio",
    "dur",
    "bekle",
    "iptal",
    "sus",
  ]);

  let voiceActive = false;
  let voiceSpeaking = false;
  let recognition = null;
  let baseText = "";
  let spokenBuffer = "";
  let interimBuffer = "";
  let silenceTimer = 0;
  let restartTimer = 0;
  let lastSpokenText = "";
  let lastSpokenNorm = "";
  let lastSpokenAt = 0;
  let lastDispatchedNorm = "";
  let lastDispatchedAt = 0;
  let voiceCooldownUntil = 0;
  let overlayTimer = 0;
  let lastOverlayMode = "idle";
  let lastOverlayListening = false;
  let lastOverlayActive = false;
  let wakeAwakeUntil = 0;
  let wakeSleepTimer = 0;

  if (optCursorOrb) {
    const savedOrb = localStorage.getItem("valence_cursor_orb");
    optCursorOrb.checked = savedOrb !== "0";
  }

  if (optWakeWord && voiceWakeInput) {
    optWakeWord.checked = localStorage.getItem("valence_wake_enabled") === "1";
    const savedWord = localStorage.getItem("valence_wake_word");
    if (savedWord) voiceWakeInput.value = savedWord;
    voiceWakeInput.hidden = !optWakeWord.checked;
  }

  const wakeEnabled = () => Boolean(optWakeWord?.checked);
  const wakeWordText = () => (voiceWakeInput?.value || "valence").trim() || "valence";
  const isAwakeNow = () => !wakeEnabled() || Date.now() < wakeAwakeUntil;
  const idleStatusLine = () =>
    isAwakeNow() ? "Listening continuously… speak anytime" : `Say "${wakeWordText()}" to wake…`;

  const armWakeWindow = () => {
    wakeAwakeUntil = Date.now() + WAKE_WINDOW_MS;
    clearTimeout(wakeSleepTimer);
    if (wakeEnabled()) {
      wakeSleepTimer = setTimeout(() => {
        if (voiceActive && wakeEnabled() && !state.busy.has(state.activeChannel) && !voiceSpeaking && Date.now() >= wakeAwakeUntil) {
          syncVoiceBarState(idleStatusLine());
        }
      }, WAKE_WINDOW_MS + 60);
    }
  };

  const extractWakeCommand = (rawText) => {
    const trimmed = String(rawText || "").trim();
    if (!trimmed) return { awake: isAwakeNow(), command: "" };
    if (!wakeEnabled() || Date.now() < wakeAwakeUntil) {
      return { awake: true, command: trimmed };
    }
    const baseWord = normalizeTokens(wakeWordText()) || "valence";
    const candidates = [
      `hey ${baseWord}`,
      `ok ${baseWord}`,
      `hi ${baseWord}`,
      `hallo ${baseWord}`,
      `يا ${baseWord}`,
      baseWord,
      "hey valence",
      "ok valence",
      "valence",
      "يا فالنس",
      "فالنس",
    ];
    const norm = normalizeTokens(trimmed);
    const wordsRaw = trimmed.split(/\s+/);
    const wordsNorm = norm.split(" ").filter(Boolean);
    for (const trig of candidates) {
      const trigWords = trig.split(" ").filter(Boolean);
      if (!trigWords.length) continue;
      for (let i = 0; i + trigWords.length <= wordsNorm.length; i++) {
        let matched = true;
        for (let j = 0; j < trigWords.length; j++) {
          if (wordsNorm[i + j] !== trigWords[j]) {
            matched = false;
            break;
          }
        }
        if (matched) {
          armWakeWindow();
          const cutIdx = Math.min(wordsRaw.length, i + trigWords.length);
          const remainder = wordsRaw
            .slice(cutIdx)
            .join(" ")
            .replace(/^[,.:;!?،؛\s-]+/, "")
            .trim();
          return { awake: true, command: remainder };
        }
      }
    }
    return { awake: false, command: "" };
  };

  const cursorOrbEnabled = () => (optCursorOrb ? optCursorOrb.checked : true);

  const sendOverlayPayload = (payload) => {
    post("/api/cursor/state", payload).catch(() => {});
  };

  const pushCursorOverlay = ({
    active = false,
    mode = "idle",
    listening = false,
    immediate = false,
  } = {}) => {
    clearTimeout(overlayTimer);
    if (!cursorOrbEnabled() && active) {
      if (lastOverlayActive) {
        lastOverlayActive = false;
        lastOverlayMode = "idle";
        lastOverlayListening = false;
        sendOverlayPayload({ active: false, mode: "idle", listening: false });
      }
      return;
    }
    const cleanMode = active ? mode || (listening ? "listening" : "working") : "idle";
    const stateChanged =
      active !== lastOverlayActive || cleanMode !== lastOverlayMode || listening !== lastOverlayListening;
    lastOverlayActive = active;
    lastOverlayMode = cleanMode;
    lastOverlayListening = Boolean(listening);
    const payload = {
      active: Boolean(active),
      mode: cleanMode,
      listening: Boolean(listening),
    };
    if (immediate || !active || stateChanged) {
      sendOverlayPayload(payload);
    } else {
      overlayTimer = setTimeout(() => sendOverlayPayload(payload), 120);
    }
  };

  if (optCursorOrb) {
    optCursorOrb.addEventListener("change", () => {
      localStorage.setItem("valence_cursor_orb", optCursorOrb.checked ? "1" : "0");
      if (!optCursorOrb.checked) {
        pushCursorOverlay({ active: false, mode: "idle", listening: false, immediate: true });
      } else if (voiceActive || state.busy.has(state.activeChannel)) {
        const working = state.busy.has(state.activeChannel);
        const awake = isAwakeNow();
        pushCursorOverlay({
          active: true,
          mode: voiceSpeaking ? "speaking" : working ? "working" : awake ? "listening" : "armed",
          listening: voiceActive && awake && !voiceSpeaking && !working,
          immediate: true,
        });
      }
    });
  }

  if (optWakeWord && voiceWakeInput) {
    optWakeWord.addEventListener("change", () => {
      localStorage.setItem("valence_wake_enabled", optWakeWord.checked ? "1" : "0");
      voiceWakeInput.hidden = !optWakeWord.checked;
      wakeAwakeUntil = 0;
      clearTimeout(wakeSleepTimer);
      if (voiceActive) {
        syncVoiceBarState(idleStatusLine());
      }
    });
    voiceWakeInput.addEventListener("input", () => {
      const clean = voiceWakeInput.value.trim().toLowerCase() || "valence";
      localStorage.setItem("valence_wake_word", clean);
      if (voiceActive && !isAwakeNow()) {
        syncVoiceBarState(idleStatusLine());
      }
    });
  }

  window.addEventListener("beforeunload", () => {
    if (lastOverlayActive && navigator.sendBeacon) {
      navigator.sendBeacon(
        "/api/cursor/state",
        new Blob([JSON.stringify({ active: false, mode: "idle", listening: false })], {
          type: "application/json",
        })
      );
    }
  });

  const normalizeTokens = (txt) =>
    String(txt || "")
      .toLowerCase()
      .replace(/[^\p{L}\p{N}\s]+/gu, " ")
      .replace(/\s+/g, " ")
      .trim();

  const selectedVoiceLang = () => voiceLangSelect?.value || localStorage.getItem("valence_voice_lang") || "auto";

  const getRecognitionLang = () => {
    const picked = selectedVoiceLang();
    return picked === "auto" ? navigator.language || "en-US" : picked;
  };

  const activeVoiceLangForRequest = () => {
    const picked = selectedVoiceLang();
    return picked !== "auto" ? picked : null;
  };

  const voiceLangDisplayLabel = (code) => {
    const match = VOICE_LANGUAGES.find(([tag]) => tag === code);
    return match ? match[1] : code;
  };

  const detectScriptBaseLang = (text) => {
    if (/[\u0600-\u06FF]/.test(text)) return "ar";
    if (/[\u0400-\u04FF]/.test(text)) return "ru";
    if (/[\u3040-\u30FF]/.test(text)) return "ja";
    if (/[\uAC00-\uD7AF]/.test(text)) return "ko";
    if (/[\u4E00-\u9FFF]/.test(text)) return "zh";
    if (/[\u0900-\u097F]/.test(text)) return "hi";
    return null;
  };

  const populateLangList = () => {
    if (!voiceLangSelect) return;
    const saved = localStorage.getItem("valence_voice_lang") || "auto";
    voiceLangSelect.innerHTML = VOICE_LANGUAGES.map(
      ([code, label]) => `<option value="${escapeHtml(code)}">${escapeHtml(label)}</option>`
    ).join("");
    voiceLangSelect.value = VOICE_LANGUAGES.some(([code]) => code === saved) ? saved : "auto";
  };

  const isEchoOfAgent = (candidate) => {
    if (!lastSpokenNorm || Date.now() - lastSpokenAt > 15_000) return false;
    const cand = normalizeTokens(candidate);
    if (!cand || cand.length < 3) return false;
    if (lastSpokenNorm.includes(cand) || cand.includes(lastSpokenNorm)) return true;
    const a = new Set(cand.split(" ").filter((w) => w.length >= 2));
    const b = new Set(lastSpokenNorm.split(" ").filter((w) => w.length >= 2));
    if (!a.size || !b.size) return false;
    let shared = 0;
    for (const w of a) if (b.has(w)) shared += 1;
    return shared / Math.min(a.size, b.size) >= 0.55;
  };

  const isInterruptPhrase = (candidate) => {
    const clean = normalizeTokens(candidate);
    return Boolean(clean && INTERRUPT_WORDS.has(clean));
  };

  const stripLeadingInterrupt = (candidate) => {
    const trimmed = String(candidate || "").trim();
    if (!trimmed) return { preempt: false, remainder: "" };
    const norm = normalizeTokens(trimmed);
    for (const trigger of INTERRUPT_WORDS) {
      if (norm === trigger) return { preempt: true, remainder: "" };
      if (norm.startsWith(`${trigger} `)) {
        const triggerWords = trigger.split(" ").length;
        const rawWords = trimmed.split(/\s+/);
        if (rawWords.length > triggerWords) {
          const remainder = rawWords.slice(triggerWords).join(" ").replace(/^[,.:;!?،؛\s-]+/, "").trim();
          if (remainder) return { preempt: true, remainder };
        }
      }
    }
    return { preempt: false, remainder: trimmed };
  };

  const rankVoice = (v, targetLocale = getRecognitionLang()) => {
    const name = `${v.name || ""} ${v.voiceURI || ""}`;
    let score = 0;
    if (/Online \(Natural\)/i.test(name)) score += 120;
    else if (/\b(Neural|Natural|Enhanced)\b/i.test(name)) score += 80;
    else if (/Google\s+/i.test(name)) score += 65;
    else if (/\b(Samantha|Ava|Andrew|Aria|Emma|Jenny|Brian|Guy|Steffan|Sonia|Hamed|Zariyah|Salma|Shakir|Katja|Conrad|Amala|Denise|Henri|Elvira|Emel|Ahmet)\b/i.test(name)) {
      score += 55;
    }
    if (/^(Microsoft )?(David|Zira|Mark|Hazel)\b/i.test(v.name || "") || /eSpeak/i.test(name)) score -= 50;
    const normTarget = String(targetLocale || "en-US").toLowerCase();
    const targetBase = normTarget.split("-")[0];
    const vLang = (v.lang || "").toLowerCase();
    const vBase = vLang.split("-")[0];
    if (vLang === normTarget) score += 100;
    else if (vBase === targetBase) score += 70;
    else if (vBase === "en") score += 5;
    return score;
  };

  const shortVoiceLabel = (v) =>
    (v.name || v.voiceURI || "Voice")
      .replace(/^Microsoft\s+/i, "")
      .replace(/\s+Online\s+\(Natural\)\s+-\s+.*/i, " (Natural)")
      .replace(/\s+-\s+(English|Arabic|German|French|Spanish|Turkish).*$/i, "")
      .trim()
      .slice(0, 26);

  const populateVoiceList = () => {
    if (!voiceSelect || !window.speechSynthesis) return;
    const targetLocale = getRecognitionLang();
    const targetBase = targetLocale.split("-")[0].toLowerCase();
    const allVoices = window.speechSynthesis.getVoices().slice();
    if (!allVoices.length) {
      voiceSelect.innerHTML = `<option value="">Auto voice</option>`;
      return;
    }
    const langMatches = allVoices.filter((v) =>
      (v.lang || "").toLowerCase().startsWith(`${targetBase}-`) || (v.lang || "").toLowerCase() === targetBase
    );
    const pool = (langMatches.length ? langMatches : allVoices).sort(
      (a, b) => rankVoice(b, targetLocale) - rankVoice(a, targetLocale)
    );
    const storageKey = `valence_tts_voice_${targetBase}`;
    const saved = localStorage.getItem(storageKey) || localStorage.getItem("valence_tts_voice");
    const preferred = pool.find((v) => v.voiceURI === saved || v.name === saved) || pool[0];
    voiceSelect.innerHTML = pool
      .slice(0, 20)
      .map((v) => {
        const val = v.voiceURI || v.name;
        const langBadge = v.lang ? ` [${v.lang}]` : "";
        return `<option value="${escapeHtml(val)}">${escapeHtml(`${shortVoiceLabel(v)}${langMatches.length ? "" : langBadge}`)}</option>`;
      })
      .join("");
    if (preferred) {
      voiceSelect.value = preferred.voiceURI || preferred.name;
    }
  };

  populateLangList();
  if (window.speechSynthesis) {
    populateVoiceList();
    window.speechSynthesis.addEventListener?.("voiceschanged", populateVoiceList);
  }
  if (voiceLangSelect) {
    voiceLangSelect.addEventListener("change", () => {
      const code = voiceLangSelect.value || "auto";
      localStorage.setItem("valence_voice_lang", code);
      populateVoiceList();
      if (voiceActive) {
        const rec = recognition;
        recognition = null;
        if (rec) {
          try {
            rec.abort?.();
          } catch {
            try {
              rec.stop();
            } catch {
              // Ignore stop errors.
            }
          }
        }
        syncVoiceBarState(`Listening in ${voiceLangDisplayLabel(code)}…`);
        scheduleVoiceRestart(80);
      }
    });
  }
  if (voiceSelect) {
    voiceSelect.addEventListener("change", () => {
      const base = getRecognitionLang().split("-")[0].toLowerCase();
      localStorage.setItem(`valence_tts_voice_${base}`, voiceSelect.value);
      localStorage.setItem("valence_tts_voice", voiceSelect.value);
    });
  }

  const clearVoiceDraftBuffers = () => {
    clearTimeout(silenceTimer);
    silenceTimer = 0;
    spokenBuffer = "";
    interimBuffer = "";
    baseText = "";
  };

  const syncVoiceBarState = (statusLine) => {
    const working = state.busy.has(state.activeChannel);
    const awake = isAwakeNow();
    state.voiceSpeaking = voiceSpeaking;
    voiceBtn.classList.toggle("is-armed", voiceActive && !awake);
    voiceBtn.classList.toggle("is-listening", voiceActive && awake);
    voiceLabel.textContent = voiceActive ? (awake ? "Listening" : "Armed") : "Voice";
    voiceBar.classList.toggle("is-hidden", !voiceActive);
    voiceBar.classList.toggle("is-listening", voiceActive && awake && !working && !voiceSpeaking);
    voiceBar.classList.toggle("is-working", voiceActive && working && !voiceSpeaking);
    voiceBar.classList.toggle("is-speaking", voiceActive && voiceSpeaking);
    if (voiceInterruptBtn) {
      voiceInterruptBtn.hidden = !(voiceActive && (voiceSpeaking || working));
    }
    if (statusLine !== undefined) {
      voiceLiveText.textContent = statusLine;
    }
    if (!voiceActive && !working) {
      pushCursorOverlay({ active: false, mode: "idle", listening: false, immediate: true });
    } else if (!voiceSpeaking) {
      const mode = working ? "working" : awake ? "listening" : "armed";
      pushCursorOverlay({
        active: true,
        mode,
        listening: !working && voiceActive && awake,
        immediate: true,
      });
    }
  };

  const scheduleVoiceRestart = (delayMs = 150) => {
    clearTimeout(restartTimer);
    if (!voiceActive || voiceSpeaking) return;
    restartTimer = setTimeout(() => {
      if (voiceActive && !voiceSpeaking && !recognition) {
        startRecognitionSession();
      }
    }, delayMs);
  };

  const interruptActiveWork = ({ stopTts = true, stopAgent = true } = {}) => {
    clearVoiceDraftBuffers();
    chatInput.value = "";
    chatInput.dispatchEvent(new Event("input"));
    state.queuedCommands.delete(state.activeChannel);
    syncQueuedBar();
    const rec = recognition;
    recognition = null;
    if (rec) {
      try {
        rec.abort?.();
      } catch {
        try {
          rec.stop();
        } catch {
          // Ignore stop race.
        }
      }
    }
    if (stopTts && window.speechSynthesis) {
      try {
        window.speechSynthesis.cancel();
      } catch {
        // Ignore cancel errors.
      }
      voiceSpeaking = false;
      voiceCooldownUntil = 0;
    }
    if (stopAgent && state.busy.has(state.activeChannel)) {
      stopTurn(state.activeChannel);
    }
    if (voiceActive) {
      syncVoiceBarState("Interrupted — listening…");
      scheduleVoiceRestart(120);
    } else {
      syncVoiceBarState();
    }
  };

  const stopVoiceSession = () => {
    voiceActive = false;
    voiceSpeaking = false;
    voiceCooldownUntil = 0;
    wakeAwakeUntil = 0;
    clearTimeout(wakeSleepTimer);
    wakeSleepTimer = 0;
    clearTimeout(restartTimer);
    restartTimer = 0;
    clearVoiceDraftBuffers();
    const rec = recognition;
    recognition = null;
    if (rec) {
      try {
        rec.stop();
      } catch {
        // Already stopped.
      }
    }
    if (window.speechSynthesis) {
      try {
        window.speechSynthesis.cancel();
      } catch {
        // Ignore synthesis cancel errors.
      }
    }
    syncVoiceBarState("Listening continuously… speak anytime");
  };

  const cleanForSpeech = (rawText) =>
    String(rawText)
      .replace(/```[\s\S]*?```/g, " ")
      .replace(/`([^`]*)`/g, "$1")
      .replace(/\[([^\]]+)\]\([^)]+\)/g, "$1")
      .replace(/https?:\/\/\S+/g, "link")
      .replace(/\\\\\.\\DISPLAY\d+/gi, "screen")
      .replace(/\b\d{3,4}x\d{3,4}\b/g, "")
      .replace(/\(\s*-?\d+\s*,\s*-?\d+\s*\)/g, "")
      .replace(/[*#_>~]+/g, " ")
      .replace(/\s+/g, " ")
      .trim()
      .slice(0, 260);

  const speakText = (rawText, { isThought = false } = {}) => {
    if (!voiceActive || !rawText) return;
    const cleaned = cleanForSpeech(rawText);
    if (!cleaned) return;
    if (isThought) {
      if (!spokenBuffer.trim() && !interimBuffer.trim()) {
        voiceLiveText.textContent = cleaned;
      }
      pushCursorOverlay({
        active: true,
        mode: "working",
        listening: voiceActive,
      });
      return;
    }
    if (!optVoiceSpeak.checked || !window.speechSynthesis) return;
    const now = Date.now();
    if (cleaned === lastSpokenText && now - lastSpokenAt < 5000) return;
    lastSpokenText = cleaned;
    lastSpokenNorm = normalizeTokens(cleaned);
    lastSpokenAt = now;
    try {
      window.speechSynthesis.cancel();
      clearTimeout(silenceTimer);
      silenceTimer = 0;
      const utter = new SpeechSynthesisUtterance(cleaned);
      const voices = window.speechSynthesis.getVoices();
      const targetLocale = getRecognitionLang();
      const scriptBase = detectScriptBaseLang(cleaned);
      const pickedId = voiceSelect?.value || localStorage.getItem(`valence_tts_voice_${targetLocale.split("-")[0].toLowerCase()}`);
      let chosen =
        voices.find((v) => v.voiceURI === pickedId || v.name === pickedId) ||
        voices.slice().sort((a, b) => rankVoice(b, targetLocale) - rankVoice(a, targetLocale))[0];
      if (scriptBase && chosen && !(chosen.lang || "").toLowerCase().startsWith(scriptBase)) {
        const scriptVoice = voices
          .filter((v) => (v.lang || "").toLowerCase().startsWith(scriptBase))
          .sort((a, b) => rankVoice(b, scriptBase) - rankVoice(a, scriptBase))[0];
        if (scriptVoice) chosen = scriptVoice;
      }
      if (chosen) utter.voice = chosen;
      utter.lang = chosen?.lang || targetLocale;
      utter.rate = 1.0;
      utter.pitch = 1.0;
      voiceSpeaking = true;
      pushCursorOverlay({
        active: true,
        mode: "speaking",
        listening: false,
        immediate: true,
      });
      syncVoiceBarState();
      if (recognition) {
        try {
          recognition.abort?.();
        } catch {
          try {
            recognition.stop();
          } catch {
            // Ignore stop race.
          }
        }
      }
      const finishSpeak = () => {
        voiceSpeaking = false;
        spokenBuffer = "";
        interimBuffer = "";
        voiceCooldownUntil = Date.now() + 700;
        if (voiceActive && wakeEnabled()) armWakeWindow();
        syncVoiceBarState(voiceActive ? idleStatusLine() : undefined);
        if (voiceActive) scheduleVoiceRestart(250);
      };
      utter.onend = finishSpeak;
      utter.onerror = finishSpeak;
      window.speechSynthesis.speak(utter);
    } catch {
      voiceSpeaking = false;
      syncVoiceBarState();
    }
  };

  state.voiceSpeakFn = speakText;
  state.voiceStopFn = stopVoiceSession;
  state.voiceSyncFn = syncVoiceBarState;
  state.voiceInterruptFn = interruptActiveWork;
  state.voiceClearDraftFn = clearVoiceDraftBuffers;
  state.voiceManualEditFn = (val) => {
    if (!voiceActive) return;
    baseText = String(val || "");
    spokenBuffer = "";
    interimBuffer = "";
  };
  state.voiceLangFn = activeVoiceLangForRequest;

  const dispatchSpokenUtterance = (utterance) => {
    const raw = String(utterance || "").trim();
    if (!raw || isEchoOfAgent(raw)) return;
    const { preempt, remainder } = stripLeadingInterrupt(raw);
    if (preempt && !remainder) {
      interruptActiveWork({ stopTts: true, stopAgent: true });
      return;
    }
    const cleanCmd = remainder || raw;
    if (isEchoOfAgent(cleanCmd)) return;
    const norm = normalizeTokens(cleanCmd);
    const now = Date.now();
    if (norm && norm === lastDispatchedNorm && now - lastDispatchedAt < 2200) {
      return;
    }
    lastDispatchedNorm = norm;
    lastDispatchedAt = now;

    const channel = state.activeChannel;
    if (state.busy.has(channel)) {
      return;
    }
    if (wakeEnabled()) armWakeWindow();
    const plan = document.getElementById("opt-plan").checked;
    const review = document.getElementById("opt-review").checked;
    const voiceLang = activeVoiceLangForRequest();
    syncVoiceBarState("Working on it…");
    sendMessage(cleanCmd, { plan, review, channel, voiceLang });
  };

  let consumedResultIndex = 0;
  let maxResultIndex = 0;

  const isQuickVoiceCommand = (raw) => {
    const clean = normalizeTokens(raw);
    if (!clean) return false;
    const words = clean.split(" ");
    if (words.length > 4) return false;
    return /^(scroll (up|down)( more)?|move (mouse |cursor )?(left|right|up|down|center)|click( here)?|left click|double click|right click|pause( video)?|play( video)?|resume( video)?|mute|unmute|maxim(ize)?( window| video)?|minimi[sz]e( window)?|fullscreen|full screen|(open )?(a )?new (tab|window)|close (the |this )?tab|switch window|next window|go back|back|go forward|refresh|reload|copy|paste|cut|undo|redo|select all|save|escape|esc|enter|press enter|press escape|press tab|page up|page down)$/.test(
      clean
    );
  };

  const endsWithContinuationWord = (raw) => {
    const clean = normalizeTokens(raw);
    if (!clean) return false;
    const last = clean.split(" ").pop();
    return new Set([
      "and",
      "then",
      "or",
      "but",
      "to",
      "for",
      "of",
      "with",
      "about",
      "that",
      "which",
      "in",
      "on",
      "at",
      "from",
      "into",
      "the",
      "a",
      "an",
      "my",
      "this",
      "please",
      "و",
      "ثم",
      "أن",
      "في",
      "على",
      "من",
      "إلى",
      "und",
      "dann",
      "oder",
      "aber",
      "mit",
      "für",
      "über",
      "dass",
    ]).has(last);
  };

  const computeSilenceDelayMs = (preview, hasInterim) => {
    if (!hasInterim && isQuickVoiceCommand(preview)) return 360;
    if (endsWithContinuationWord(preview)) return 1850;
    const wordCount = normalizeTokens(preview).split(" ").filter(Boolean).length;
    if (wordCount >= 6 || hasInterim) return 1450;
    return 800;
  };

  const flushVoiceDraft = (fromEnd = false) => {
    const hadInterim = Boolean(interimBuffer.trim());
    const rawSpoken = [spokenBuffer, interimBuffer].filter(Boolean).join(" ").trim();
    if (!rawSpoken) return false;
    const utterance = [baseText, rawSpoken].filter(Boolean).join(" ").trim();
    clearVoiceDraftBuffers();
    chatInput.value = "";
    chatInput.dispatchEvent(new Event("input"));
    if (hadInterim && !fromEnd && recognition) {
      const rec = recognition;
      recognition = null;
      try {
        rec.abort?.();
      } catch {
        try {
          rec.stop();
        } catch {
          // Ignore stop race.
        }
      }
      if (voiceActive && !voiceSpeaking) scheduleVoiceRestart(60);
    } else if (!fromEnd && recognition) {
      consumedResultIndex = Math.max(consumedResultIndex, maxResultIndex);
    }
    dispatchSpokenUtterance(utterance);
    return true;
  };

  const startRecognitionSession = () => {
    if (!SpeechRec || !voiceActive || recognition) return;
    const rec = new SpeechRec();
    rec.continuous = true;
    rec.interimResults = true;
    rec.lang = getRecognitionLang();
    consumedResultIndex = 0;
    maxResultIndex = 0;
    recognition = rec;

    rec.onresult = (event) => {
      // Never interrupt or process voice speech while the agent is actively working or speaking.
      if (
        recognition !== rec ||
        voiceSpeaking ||
        Date.now() < voiceCooldownUntil ||
        state.busy.has(state.activeChannel)
      ) {
        return;
      }
      let interim = "";
      const startIdx = Math.max(event.resultIndex, consumedResultIndex);
      maxResultIndex = Math.max(maxResultIndex, event.results.length);
      for (let i = startIdx; i < event.results.length; i++) {
        const transcript = event.results[i][0]?.transcript || "";
        if (event.results[i].isFinal) {
          const piece = transcript.trim();
          if (piece && !isEchoOfAgent(piece)) {
            const wakeCheck = extractWakeCommand(piece);
            if (!wakeCheck.awake) continue;
            if (!wakeCheck.command) {
              syncVoiceBarState("Listening — go ahead…");
              continue;
            }
            if (isInterruptPhrase(wakeCheck.command)) {
              interruptActiveWork({ stopTts: true, stopAgent: true });
              return;
            }
            spokenBuffer = [spokenBuffer, wakeCheck.command].filter(Boolean).join(" ");
          }
        } else {
          interim += transcript;
        }
      }
      const trimmedInterim = interim.trim();
      const wakeInterim = extractWakeCommand(trimmedInterim);
      if (!spokenBuffer && !wakeInterim.awake) {
        interimBuffer = "";
        voiceLiveText.textContent = idleStatusLine();
        pushCursorOverlay({ active: true, mode: "armed", listening: false });
        return;
      }
      interimBuffer = wakeInterim.awake ? wakeInterim.command : trimmedInterim;
      if (!spokenBuffer && interimBuffer && isInterruptPhrase(interimBuffer)) {
        interruptActiveWork({ stopTts: true, stopAgent: true });
        return;
      }
      const livePreview = [spokenBuffer, interimBuffer].filter(Boolean).join(" ");
      voiceLiveText.textContent = livePreview || idleStatusLine();
      chatInput.value = [baseText, livePreview].filter(Boolean).join(" ");
      chatInput.dispatchEvent(new Event("input"));
      pushCursorOverlay({
        active: true,
        mode: "listening",
        listening: true,
      });

      const delayMs = computeSilenceDelayMs(livePreview, Boolean(interimBuffer));
      clearTimeout(silenceTimer);
      silenceTimer = setTimeout(() => {
        silenceTimer = 0;
        if (
          voiceActive &&
          optVoiceAuto.checked &&
          !state.busy.has(state.activeChannel) &&
          (spokenBuffer.trim() || interimBuffer.trim())
        ) {
          flushVoiceDraft(false);
        }
      }, delayMs);
    };

    rec.onerror = (ev) => {
      if (recognition !== rec) return;
      const code = ev?.error;
      if (!code || code === "no-speech" || code === "aborted") return;
      if (code === "not-allowed" || code === "service-not-allowed" || code === "audio-capture") {
        stopVoiceSession();
        showToast(`Voice input blocked: ${code}`, true);
      }
    };

    rec.onend = () => {
      if (recognition !== rec) return;
      recognition = null;
      if (voiceActive && !voiceSpeaking) {
        const pendingText = [spokenBuffer, interimBuffer].filter(Boolean).join(" ").trim();
        if (silenceTimer && pendingText) {
          // Browser chunk boundary hit mid-sentence: stitch interim audio and keep listening.
          spokenBuffer = pendingText;
          interimBuffer = "";
          clearTimeout(silenceTimer);
          const delayMs = computeSilenceDelayMs(spokenBuffer, false);
          silenceTimer = setTimeout(() => {
            silenceTimer = 0;
            if (
              voiceActive &&
              optVoiceAuto.checked &&
              !state.busy.has(state.activeChannel) &&
              (spokenBuffer.trim() || interimBuffer.trim())
            ) {
              flushVoiceDraft(true);
            }
          }, delayMs);
          scheduleVoiceRestart(40);
          return;
        }
        if (optVoiceAuto.checked && pendingText) {
          flushVoiceDraft(true);
          scheduleVoiceRestart(80);
          return;
        }
        scheduleVoiceRestart(120);
      }
    };

    try {
      rec.start();
    } catch {
      recognition = null;
      if (voiceActive) scheduleVoiceRestart(300);
    }
  };

  if (voiceInterruptBtn) {
    voiceInterruptBtn.addEventListener("click", () => interruptActiveWork());
  }
  on("queued-cancel-btn", "click", () => {
    state.queuedCommands.delete(state.activeChannel);
    syncQueuedBar();
  });

  if (!SpeechRec) {
    voiceBtn.title = "Speech recognition is unavailable in this webview";
    voiceBtn.addEventListener("click", () => {
      if (!voiceBar.classList.contains("is-hidden")) {
        voiceBar.classList.add("is-hidden");
        voiceBtn.classList.remove("is-listening");
        voiceLabel.textContent = "Voice";
      } else {
        voiceLiveText.textContent = "Continuous microphone requires a browser with SpeechRecognition (e.g. Microsoft Edge or Chrome).";
        voiceBar.classList.remove("is-hidden");
        voiceBar.classList.add("is-listening");
        voiceBtn.classList.add("is-listening");
        voiceLabel.textContent = "No Mic";
      }
    });
    voiceStopBtn.addEventListener("click", () => {
      voiceBar.classList.add("is-hidden");
      voiceBtn.classList.remove("is-listening");
      voiceLabel.textContent = "Voice";
    });
  } else {
    voiceBtn.addEventListener("click", () => {
      if (voiceActive) {
        stopVoiceSession();
        return;
      }
      baseText = chatInput.value.trimEnd();
      spokenBuffer = "";
      interimBuffer = "";
      wakeAwakeUntil = 0;
      voiceActive = true;
      syncVoiceBarState(idleStatusLine());
      post("/api/voice/warm", {}).catch(() => {});
      startRecognitionSession();
    });
    voiceStopBtn.addEventListener("click", stopVoiceSession);
  }
  on("attach-input", "change", async () => {
    await attachFiles(attachInput.files);
    attachInput.value = "";
  });
  on("attach-strip", "click", (ev) => {
    const btn = ev.target.closest("[data-detach]");
    if (!btn) return;
    attached().splice(Number(btn.dataset.detach), 1);
    renderAttachments();
  });
  // Files dropped on or pasted into the message box are attached too.
  const takeFiles = (ev, list) => {
    if (!list || !list.length) return;
    ev.preventDefault();
    attachFiles(list);
  };
  on("chat-form", "dragover", (ev) => ev.dataTransfer.types.includes("Files") && ev.preventDefault());
  on("chat-form", "drop", (ev) => takeFiles(ev, ev.dataTransfer.files));
  on("chat-input", "paste", (ev) => takeFiles(ev, ev.clipboardData.files));

  // The working row counts up once a second.
  setInterval(() => {
    const row = document.querySelector("[data-pending]");
    if (row) row.querySelector("[data-pending-text]").textContent = pendingText(row.dataset.pending);
  }, 1000);

  on("chat-messages", "click", async (ev) => {
    const codeCopy = ev.target.closest("[data-copy-code]");
    if (codeCopy) {
      const code = codeCopy.closest(".code-block-wrap")?.querySelector("code")?.textContent || "";
      try {
        await navigator.clipboard.writeText(code);
        codeCopy.textContent = "Copied";
        setTimeout(() => (codeCopy.textContent = "Copy"), 1500);
      } catch {
        showToast("Copying needs a secure page: localhost or HTTPS.", true);
      }
      return;
    }
    const stopBtn = ev.target.closest("[data-stop-turn]");
    if (stopBtn) return stopTurn(stopBtn.closest("[data-pending]").dataset.pending, stopBtn);
    const copyBtn = ev.target.closest("[data-copy-msg]");
    const editBtn = ev.target.closest("[data-edit-new]");
    const id = copyBtn?.dataset.copyMsg || editBtn?.dataset.editNew;
    const message = state.shown.find((m) => m.id === id);
    if (!message) return;
    if (editBtn) {
      chatInput.value = message.text;
      chatInput.dispatchEvent(new Event("input"));
      chatInput.focus();
      return;
    }
    try {
      await navigator.clipboard.writeText(message.text);
      copyBtn.textContent = "Copied";
      setTimeout(() => (copyBtn.textContent = "Copy"), 1500);
    } catch {
      showToast("Copying needs a secure page: localhost or HTTPS.", true);
    }
  });

  on("chat-form", "submit", (e) => {
    e.preventDefault();
    let msg = chatInput.value.trim();
    if (!msg) {
      setFieldError("chat-error", "Type a message first.", "chat-input");
      return;
    }
    const files = attached();
    if (files.length) {
      msg += `\n\nAttached in the work folder: ${files.map((f) => f.path).join(", ")}`;
      files.length = 0;
      renderAttachments();
    }
    state.voiceClearDraftFn?.();
    chatInput.value = "";
    chatInput.style.height = "auto";
    // "Plan a goal" changes the placeholder; put the usual one back.
    updateChannelHeader();
    const channel = state.activeChannel;
    const plan = document.getElementById("opt-plan").checked;
    const review = document.getElementById("opt-review").checked;
    const voiceLang = state.voiceLangFn?.() ?? null;
    if (state.busy.has(channel)) {
      enqueueChannelCommand(channel, {
        text: msg,
        plan,
        review,
        voiceLang,
        preempt: false,
      });
      return;
    }
    sendMessage(msg, { plan, review, channel, voiceLang });
  });

  on("viz-refresh-btn", "click", (e) => {
    withBusyButton(e.currentTarget, "Refreshing…", loadViz).catch((err) => showToast(err.message, true));
  });
  on("ledger-refresh-btn", "click", (e) => {
    withBusyButton(e.currentTarget, "Checking…", loadActivity).catch((err) => showToast(err.message, true));
  });

  ["soul-md", "mem-md", "user-md"].forEach((id) => on(id, "input", () => state.dirtyForms.add("memory")));

  on("memory-form", "submit", async (e) => {
    e.preventDefault();
    try {
      await withBusyButton(document.getElementById("memory-save-btn"), "Saving…", async () => {
        await post("/api/memory", {
          soul_md: document.getElementById("soul-md").value,
          memory_md: document.getElementById("mem-md").value,
          user_md: document.getElementById("user-md").value,
        });
        state.dirtyForms.delete("memory");
        showToast("Notes saved");
      });
    } catch (err) {
      showToast(err.message, true);
    }
  });

  on("dream-btn", "click", async (e) => {
    try {
      await withBusyButton(e.currentTarget, "Tidying…", async () => {
        const report = await api("/api/dream", { method: "POST" });
        const drafts = (report.drafted_skill_paths || []).length;
        const out = document.getElementById("dream-output");
        out.textContent = [
          `Read ${report.scanned_episodes} notes, kept ${report.unique_episodes} after removing repeats.`,
          `Moved ${(report.promoted_facts || []).length} facts into the team's memory.`,
          drafts ? `Drafted ${drafts} skill(s). Review them in Settings, Skills.` : "No new skill drafts.",
        ].join("\n");
        out.classList.remove("is-hidden");
        await refreshState();
        await loadCanvas();
        showToast("Notes tidied");
      });
    } catch (err) {
      showToast(err.message, true);
    }
  });

  on("cell-select", "change", (e) => {
    switchCell(e.target.value).catch((err) => setFieldError("cell-error", err.message, "cell-select"));
  });
  on("cell-open-btn", "click", async (e) => {
    const input = document.getElementById("cell-path-input");
    const val = input.value.trim();
    if (!val) {
      setFieldError("cell-error", "Type the path of a folder to open or create.", "cell-path-input");
      return;
    }
    try {
      await withBusyButton(e.currentTarget, "Opening…", async () => {
        await switchCell(val);
        input.value = "";
      });
    } catch (err) {
      setFieldError("cell-error", err.message, "cell-path-input");
    }
  });

  const modeSel = document.getElementById("cfg-mode");
  const endpointSel = document.getElementById("cfg-api-endpoint");
  modeSel.value = state.replyMode;
  endpointSel.value = state.apiEndpoint;
  modeSel.addEventListener("change", () => {
    state.replyMode = modeSel.value;
    localStorage.setItem("valence_reply_mode", state.replyMode);
    updateModeIndicators();
  });
  endpointSel.addEventListener("change", () => {
    state.apiEndpoint = endpointSel.value;
    localStorage.setItem("valence_api_endpoint", state.apiEndpoint);
  });

  ["cfg-budget", "cfg-api-key", "cfg-byoa-bin"].forEach((id) =>
    on(id, "input", () => state.dirtyForms.add("config"))
  );
  ["cfg-advisor", "cfg-byoa-preset", "cfg-codegraph", "cfg-computer-use", "cfg-fast-decision"].forEach((id) =>
    on(id, "change", () => state.dirtyForms.add("config"))
  );
  on("cfg-clear-api-key", "click", async (e) => {
    try {
      await withBusyButton(e.currentTarget, "Clearing…", async () => {
        const data = await post("/api/config", {
          default_budget_usd: state.app.config.default_budget_usd,
          exec_allowlist: state.app.config.exec_allowlist || [],
          api_key: "",
        });
        document.getElementById("cfg-api-key").value = "";
        renderAppState(data);
        showToast("API key cleared");
      });
    } catch (err) {
      showToast(err.message, true);
    }
  });
  on("cfg-codegraph-index", "click", async () => {
    try {
      renderAppState(await post("/api/codegraph/index", {}));
    } catch (err) {
      showToast(err.message, true);
    }
  });
  on("cfg-allowlist", "input", () => state.dirtyForms.add("allowlist"));

  on("config-form", "submit", async (e) => {
    e.preventDefault();
    const budgetVal = parseFloat(document.getElementById("cfg-budget").value);
    if (!Number.isFinite(budgetVal) || budgetVal <= 0) {
      setFieldError("config-error", "The spending limit must be above $0.", "cfg-budget");
      return;
    }
    setFieldError("config-error", "");
    const rawKey = document.getElementById("cfg-api-key").value;
    const graphBox = document.getElementById("cfg-codegraph");
    try {
      await withBusyButton(document.getElementById("config-save-btn"), "Saving…", async () => {
        const data = await post("/api/config", {
          default_budget_usd: budgetVal,
          // The command list has its own form (Safety): send the saved one, not a draft.
          exec_allowlist: state.app.config.exec_allowlist || [],
          api_key: rawKey ? rawKey : null,
          advisor: document.getElementById("cfg-advisor").value,
          byoa_preset: document.getElementById("cfg-byoa-preset").value,
          byoa_binary: document.getElementById("cfg-byoa-bin").value.trim(),
          code_graph: graphBox.disabled ? null : graphBox.checked,
          computer_use: document.getElementById("cfg-computer-use").value,
          fast_decision: document.getElementById("cfg-fast-decision").checked,
        });
        document.getElementById("cfg-api-key").value = "";
        state.dirtyForms.delete("config");
        renderAppState(data);
        showToast("Settings saved");
      });
    } catch (err) {
      setFieldError("config-error", err.message, "cfg-budget");
    }
  });

  on("allowlist-form", "submit", async (e) => {
    e.preventDefault();
    try {
      await withBusyButton(document.getElementById("allowlist-save-btn"), "Saving…", async () => {
        const data = await post("/api/config", {
          default_budget_usd: state.app.config.default_budget_usd,
          exec_allowlist: readAllowlist(),
          api_key: null,
        });
        state.dirtyForms.delete("allowlist");
        renderAppState(data);
        showToast("Allowed commands saved");
      });
    } catch (err) {
      showToast(err.message, true);
    }
  });

  on("secret-form", "submit", async (e) => {
    e.preventDefault();
    const handleEl = document.getElementById("sec-handle");
    const valueEl = document.getElementById("sec-value");
    const targetsEl = document.getElementById("sec-targets");
    const splitList = (text) =>
      text
        .split(",")
        .map((s) => s.trim())
        .filter(Boolean);
    if (!handleEl.value.trim()) {
      setFieldError("secret-error", "Give the secret a name.", "sec-handle");
      return;
    }
    if (!valueEl.value) {
      setFieldError("secret-error", "Enter the secret value.", "sec-value");
      return;
    }
    if (!targetsEl.value.trim()) {
      setFieldError("secret-error", "Name at least one command that may receive it.", "sec-targets");
      return;
    }
    setFieldError("secret-error", "");
    try {
      await withBusyButton(document.getElementById("secret-save-btn"), "Adding…", async () => {
        const data = await post("/api/secrets", {
          handle: handleEl.value,
          value: valueEl.value,
          allowed_tools: splitList(document.getElementById("sec-tools").value),
          allowed_targets: splitList(targetsEl.value),
        });
        e.target.reset();
        document.getElementById("sec-tools").value = "shell";
        renderAppState(data);
        showToast("Secret added");
      });
    } catch (err) {
      setFieldError("secret-error", err.message, "sec-handle");
    }
  });

  on("skill-draft-form", "submit", async (e) => {
    e.preventDefault();
    const nameEl = document.getElementById("skill-name");
    const descEl = document.getElementById("skill-desc");
    const bodyEl = document.getElementById("skill-body");
    if (!nameEl.value.trim()) {
      setFieldError("skill-error", "Give the skill a short name.", "skill-name");
      return;
    }
    if (!bodyEl.value.trim()) {
      setFieldError("skill-error", "Write the steps.", "skill-body");
      return;
    }
    setFieldError("skill-error", "");
    try {
      await withBusyButton(document.getElementById("skill-save-btn"), "Saving…", async () => {
        await post("/api/skills/draft", {
          name: nameEl.value,
          description: descEl.value,
          instructions: bodyEl.value,
        });
        e.target.reset();
        await refreshState();
        await loadSkillsTable();
        showToast("Draft saved. Press Start using when it is ready.");
      });
    } catch (err) {
      setFieldError("skill-error", err.message, "skill-name");
    }
  });

  on("sidecar-form", "submit", async (e) => {
    e.preventDefault();
    const cronEl = document.getElementById("sc-cron");
    if (!cronEl.value.trim()) {
      setFieldError("sidecar-error", "Enter a schedule with five fields.", "sc-cron");
      return;
    }
    setFieldError("sidecar-error", "");
    try {
      await withBusyButton(document.getElementById("sidecar-gen-btn"), "Exporting…", async () => {
        const bp = await post("/api/heartbeat/sidecar", {
          display_name: document.getElementById("sc-name").value,
          timezone: document.getElementById("sc-tz").value,
          cron: cronEl.value,
          prompt: document.getElementById("sc-prompt").value,
        });
        document.getElementById("sidecar-output").textContent = JSON.stringify(bp, null, 2);
        showToast("Schedule file ready below");
      });
    } catch (err) {
      setFieldError("sidecar-error", err.message, "sc-cron");
    }
  });

  on("heartbeat-tick-btn", "click", async (e) => {
    setFieldError("sidecar-error", "");
    try {
      await withBusyButton(e.currentTarget, "Running…", async () => {
        const rep = await post("/api/heartbeat/tick", {
          cron: document.getElementById("sc-cron").value,
          prompt: document.getElementById("sc-prompt").value,
          simulate: true,
        });
        document.getElementById("sidecar-output").textContent = JSON.stringify(rep, null, 2);
        await refreshState();
        showToast("Ran the task once in demo mode");
      });
    } catch (err) {
      setFieldError("sidecar-error", err.message, "sc-cron");
    }
  });
}

async function triggerComputerKill() {
  state.voiceStopFn?.();
  try {
    const data = await post("/api/computer/kill", {});
    renderAppState(data);
    showToast("Stopped running tasks and disarmed live desktop control");
  } catch (err) {
    showToast(err.message, true);
  }
}

function applyRouteFromUrl() {
  const params = new URLSearchParams(window.location.search);
  const panel = params.get("panel");
  selectChannel(params.get("channel") || defaultTeamId(), false);
  if (panel && ["agents", "canvas", "map", "activity"].includes(panel)) {
    setWorkspaceDrawer(true, panel, { pushHistory: false });
  } else {
    setWorkspaceDrawer(false, state.activePanel, { pushHistory: false });
  }
}

(async function init() {
  initTheme();
  setDesktopSidebarCollapsed(localStorage.getItem("valence_sidebar_collapsed") === "1");
  wireEvents();
  try {
    await refreshState();
    applyRouteFromUrl();
  } catch (err) {
    showToast(err.message, true);
  }
})();
