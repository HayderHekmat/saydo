"use strict";

const state = {
  app: null,
  activeChannel: "crew",
  workspaceOpen: false,
  activePanel: "canvas",
  activeSettingsTab: "connection",
  replyMode: "auto",
  apiEndpoint: "interactions",
  viz: null,
  theme: "light",
  dirtyForms: new Set(),
  pendingConfirm: null,
  cmdkItems: [],
  cmdkIndex: 0,
};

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
  minimumFractionDigits: 1,
  maximumFractionDigits: 1,
});
const fmtTime = new Intl.DateTimeFormat(localeList, {
  hour: "2-digit",
  minute: "2-digit",
  second: "2-digit",
});

function formatUsd(val) {
  return fmtUsd.format(Number.isFinite(val) ? val : 0);
}

function getThemePalette() {
  const styles = getComputedStyle(document.documentElement);
  const pick = (name, fallback) => styles.getPropertyValue(name).trim() || fallback;
  return {
    ink: pick("--ink", "#11161f"),
    muted: pick("--muted", "#525e70"),
    border: pick("--border", "#e1e5ec"),
    surface: pick("--surface", "#ffffff"),
    bg: pick("--bg", "#f7f8fa"),
    accent: pick("--accent", "#1456d1"),
    ok: pick("--ok", "#0e7a4d"),
    warn: pick("--warn", "#b25e09"),
    danger: pick("--danger", "#b92b37"),
    neon: pick("--neon", "#4f3cc9"),
  };
}

function applyTheme(theme) {
  state.theme = theme === "dark" ? "dark" : "light";
  document.documentElement.dataset.theme = state.theme;
  localStorage.setItem("valence_theme", state.theme);
  const meta = document.getElementById("theme-color-meta");
  if (meta) {
    meta.setAttribute("content", state.theme === "dark" ? "#0d1117" : "#f7f8fa");
  }
  const btn = document.getElementById("theme-toggle-btn");
  if (btn) {
    btn.textContent = state.theme === "dark" ? "Light" : "Dark";
    btn.setAttribute(
      "aria-label",
      state.theme === "dark" ? "Switch to light mode" : "Switch to dark mode"
    );
  }
  if (state.viz && state.workspaceOpen && state.activePanel === "map") {
    renderTopologySvg(state.viz);
    renderCacheChartSvg(state.viz);
  }
}

function initTheme() {
  const saved = localStorage.getItem("valence_theme");
  applyTheme(saved === "dark" ? "dark" : "light");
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
    const rawMsg = data && data.error ? data.error : `HTTP ${res.status}`;
    if (rawMsg.includes("GEMINI_API_KEY")) {
      throw new Error("Connect a Gemini 4 API key in Settings, or switch Reply mode to Demo.");
    }
    throw new Error(rawMsg);
  }
  return data;
}

function showToast(msg, isError = false) {
  const el = document.getElementById("toast");
  el.textContent = msg;
  el.classList.toggle("is-error", isError);
}

function setFieldError(id, msg, focusTargetId = null) {
  const el = document.getElementById(id);
  if (!el) return;
  if (msg) {
    el.textContent = msg;
    el.hidden = false;
    if (focusTargetId) {
      document.getElementById(focusTargetId)?.focus();
    }
  } else {
    el.textContent = "";
    el.hidden = true;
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

function shouldSimulate() {
  if (state.replyMode === "simulate") return true;
  if (state.replyMode === "live") return false;
  return !(state.app && state.app.api_key_configured);
}

function updateModeIndicators() {
  const sim = shouldSimulate();
  const label = sim ? "Demo mode (offline)" : `Gemini 4 Live (${state.apiEndpoint})`;
  document.getElementById("composer-mode-label").textContent = label;
  document.getElementById("stat-api-key").textContent =
    state.app && state.app.api_key_configured ? "Connected" : "Demo mode";
  const banner = document.getElementById("setup-banner");
  const showBanner = !(state.app && state.app.api_key_configured);
  banner.classList.toggle("is-hidden", !showBanner);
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

function setMobileSidebar(open) {
  const sidebar = document.getElementById("sidebar");
  const backdrop = document.getElementById("drawer-backdrop");
  const menuBtn = document.getElementById("mobile-menu-btn");
  sidebar.classList.toggle("is-open", open);
  backdrop.classList.toggle("is-open", open);
  menuBtn.setAttribute("aria-expanded", String(open));
  if (open) {
    document.getElementById("sidebar-close-btn").focus();
  }
}

function setWorkspaceDrawer(open, panel = state.activePanel, { pushHistory = true } = {}) {
  state.workspaceOpen = open;
  if (panel) state.activePanel = panel;

  const shell = document.getElementById("app-shell");
  const drawer = document.getElementById("workspace-drawer");
  const toggleBtn = document.getElementById("workspace-toggle-btn");
  shell.classList.toggle("has-workspace", open);
  drawer.hidden = !open;
  toggleBtn.setAttribute("aria-expanded", String(open));

  document.querySelectorAll("[data-panel]").forEach((btn) => {
    const active = btn.dataset.panel === state.activePanel;
    btn.classList.toggle("is-active", active);
    btn.setAttribute("aria-selected", String(active));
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
  if (state.activePanel === "canvas") {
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
  const data = await api("/api/state");
  state.app = data;
  renderAppState(data);
}

function renderAppState(data) {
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
  }
  if (!state.dirtyForms.has("allowlist")) {
    document.getElementById("cfg-allowlist").value = (data.config.exec_allowlist || []).join("\n");
  }

  renderSecretsTable(data.secrets || []);
  renderChannels(data.agents || []);
}

function capsuleClassForTier(tier, isCrew = false) {
  if (isCrew) return "is-crew";
  if (tier === "carbon") return "is-carbon";
  if (tier === "neon") return "is-neon";
  return "is-hydrogen";
}

function renderChannels(agents) {
  const list = document.getElementById("channel-list");
  const items = [
    {
      id: "crew",
      name: "# Crew",
      role: "Team room (@mention bots)",
      capsule: "is-crew",
    },
    ...agents.map((a) => ({
      id: a.id,
      name: a.name,
      role: a.role,
      capsule: capsuleClassForTier(a.default_tier, false),
    })),
  ];

  list.innerHTML = items
    .map(
      (item) => `
      <button type="button" class="channel-btn ${item.id === state.activeChannel ? "is-active" : ""}" data-channel="${escapeHtml(item.id)}">
        <span class="agent-capsule ${item.capsule}" aria-hidden="true"></span>
        <span class="channel-copy">
          <span class="channel-name" translate="no">${escapeHtml(item.name)}</span>
          <span class="channel-role">${escapeHtml(item.role)}</span>
        </span>
      </button>`
    )
    .join("");

  list.querySelectorAll(".channel-btn").forEach((btn) => {
    btn.addEventListener("click", () => {
      selectChannel(btn.dataset.channel);
      setMobileSidebar(false);
    });
  });

  updateChannelHeader(agents);
}

function selectChannel(channelId, pushHistory = true) {
  state.activeChannel = channelId;
  const agents = (state.app && state.app.agents) || [];
  renderChannels(agents);
  updateChannelHeader(agents);
  syncUrl(pushHistory);
  loadChat(channelId).catch((e) => showToast(e.message, true));
}

function updateChannelHeader(agents) {
  const titleEl = document.getElementById("active-channel-title");
  const subEl = document.getElementById("active-channel-subtitle");
  const capEl = document.getElementById("bot-pill-capsule");
  const mentionBar = document.getElementById("crew-mentions");
  const input = document.getElementById("chat-input");

  if (state.activeChannel === "crew") {
    titleEl.textContent = "# Crew";
    subEl.textContent = "Shared room · @mention bots to collaborate";
    capEl.className = "agent-capsule is-crew";
    mentionBar.classList.remove("is-hidden");
    input.placeholder = "Message #crew or mention @Researcher…";
    return;
  }

  mentionBar.classList.add("is-hidden");
  const agent = agents.find((a) => a.id === state.activeChannel);
  if (agent) {
    titleEl.textContent = agent.name;
    subEl.textContent = agent.role;
    capEl.className = `agent-capsule ${capsuleClassForTier(agent.default_tier, false)}`;
    input.placeholder = `Message ${agent.name}…`;
  }
}

async function loadChat(channelId) {
  const messages = await api(`/api/chats/${encodeURIComponent(channelId)}`);
  const container = document.getElementById("chat-messages");
  if (!messages.length) {
    const starters =
      channelId === "crew"
        ? [
            "@Researcher @Verifier inspect workspace",
            "@Architect @Verifier review project safety",
          ]
        : [
            "Inspect workspace files and summarize setup",
            "Recall what you remember from episodic memory",
          ];
    container.innerHTML = `
      <div class="empty-stage">
        <h2>${channelId === "crew" ? "Collaborate with your Valence crew" : "Start a conversation"}</h2>
        <p class="muted-line">${
          channelId === "crew"
            ? "Mention bots with @Researcher, @Verifier, or @Architect to run parallel workers sharing one Gemini 4 prefix cache."
            : "Send a task below or pick a starter prompt."
        }</p>
        <div class="starter-grid">
          ${starters
            .map(
              (s) =>
                `<button type="button" class="starter-btn" data-starter="${escapeHtml(s)}">${escapeHtml(s)}</button>`
            )
            .join("")}
        </div>
      </div>`;
    container.querySelectorAll(".starter-btn").forEach((btn) => {
      btn.addEventListener("click", () => {
        const input = document.getElementById("chat-input");
        input.value = btn.dataset.starter;
        document.getElementById("chat-form").requestSubmit();
      });
    });
    return;
  }

  container.innerHTML = messages
    .map((m) => {
      const cls = m.sender_kind === "user" ? "is-user" : "is-agent";
      const summaryParts = [];
      if (m.tier_trajectory && m.tier_trajectory.length) {
        summaryParts.push(m.tier_trajectory.join(" -> "));
      }
      if (typeof m.cache_hit_ratio === "number") {
        summaryParts.push(`${fmtPct.format(m.cache_hit_ratio)} cached`);
      }
      if (typeof m.cost_usd === "number") {
        summaryParts.push(formatUsd(m.cost_usd));
      }

      const detailParts = [];
      if (m.prefix_fingerprint) {
        detailParts.push(`Prefix: ${m.prefix_fingerprint.slice(0, 14)}`);
      }
      if (m.tool_events && m.tool_events.length) {
        detailParts.push(m.tool_events.join(" · "));
      }

      const receiptHtml =
        summaryParts.length > 0
          ? `<details class="receipt">
               <summary translate="no">${escapeHtml(summaryParts.join(" · "))}</summary>
               <div class="receipt-detail" translate="no">${escapeHtml(detailParts.join(" · ") || "Completed")}</div>
             </details>`
          : "";

      return `
        <div class="msg-row ${cls}">
          <div class="msg-head">
            <span class="msg-sender" translate="no">${escapeHtml(m.sender_name)}</span>
            <span>${escapeHtml(fmtTime.format(new Date(m.timestamp)))}</span>
          </div>
          <div class="msg-body">${escapeHtml(m.text)}</div>
          ${receiptHtml}
        </div>`;
    })
    .join("");
  const scrollEl = document.getElementById("chat-scroll");
  if (scrollEl) {
    scrollEl.scrollTop = scrollEl.scrollHeight;
  }
}

async function loadCanvas() {
  const mem = await api("/api/memory");
  if (!state.dirtyForms.has("memory")) {
    document.getElementById("mem-md").value = mem.memory_md || "";
    document.getElementById("user-md").value = mem.user_md || "";
  }
  const epEl = document.getElementById("episodes-list");
  const episodes = mem.episodes || [];
  epEl.innerHTML = episodes.length
    ? episodes
        .slice(-10)
        .reverse()
        .map(
          (e) =>
            `<div class="episode-item"><strong translate="no">${escapeHtml(e.topic)}:</strong> ${escapeHtml(e.fact)}</div>`
        )
        .join("")
    : `<p class="muted-line">No episodic notes recorded yet.</p>`;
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

  container.innerHTML = `<svg viewBox="0 0 ${width} ${height}" role="img" aria-label="Orchestration topology graph">${edgesSvg}${nodesSvg}</svg>`;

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
    container.innerHTML = `<p class="muted-line">Send a message to inspect Gemini 4 prefix cache token series.</p>`;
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
    <svg viewBox="0 0 ${width} ${height}" role="img" aria-label="Gemini 4 cache token stacked chart">
      <line x1="${padLeft}" y1="16" x2="${padLeft}" y2="${height - padBottom}" stroke="${pal.border}" />
      <line x1="${padLeft}" y1="${height - padBottom}" x2="${width - 10}" y2="${height - padBottom}" stroke="${pal.border}" />
      <text x="4" y="24" font-size="10.5" fill="${pal.muted}">${fmtInt.format(maxTokens)}</text>
      <text x="4" y="${height - padBottom}" font-size="10.5" fill="${pal.muted}">0</text>
      ${bars}
      <rect x="${padLeft}" y="4" width="10" height="10" fill="${pal.ok}" />
      <text x="${padLeft + 14}" y="13" font-size="11" fill="${pal.ink}">Cached (95% off)</text>
      <rect x="${padLeft + 124}" y="4" width="10" height="10" fill="${pal.accent}" />
      <text x="${padLeft + 138}" y="13" font-size="11" fill="${pal.ink}">Uncached</text>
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
  document.getElementById("ledger-status-line").textContent = ledger.message;

  const container = document.getElementById("viz-swimlanes");
  const lanes = viz.swimlanes || [];
  container.innerHTML = lanes.length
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
    : `<p class="muted-line">No ledger events recorded yet.</p>`;

  const lgBody = document.getElementById("ledger-tbody");
  lgBody.innerHTML = (ledger.entries || [])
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
    .join("");
}

async function loadSkillsTable() {
  const skills = await api("/api/skills");
  const skBody = document.getElementById("skills-tbody");
  skBody.innerHTML = (skills || [])
    .map(
      (s) => `
      <tr>
        <td><code translate="no">${escapeHtml(s.name)}</code></td>
        <td class="${s.quarantined ? "warn-text" : "ok-text"}">${s.quarantined ? "Quarantined" : "Active"}</td>
        <td>${escapeHtml(s.description)}</td>
        <td>${
          s.quarantined
            ? `<button type="button" class="btn btn-secondary" data-promote="${escapeHtml(s.name)}">Promote</button>`
            : "Active"
        }</td>
      </tr>`
    )
    .join("");

  skBody.querySelectorAll("[data-promote]").forEach((btn) => {
    btn.addEventListener("click", async () => {
      try {
        await withBusyButton(btn, "Promoting…", async () => {
          await api("/api/skills/promote", {
            method: "POST",
            body: JSON.stringify({ name: btn.dataset.promote }),
          });
          await refreshState();
          await loadSkillsTable();
          showToast("Skill promoted");
        });
      } catch (e) {
        showToast(e.message, true);
      }
    });
  });
}

function openConfirmDialog(title, message, okLabel, onConfirm) {
  const dlg = document.getElementById("confirm-dialog");
  document.getElementById("confirm-title").textContent = title;
  document.getElementById("confirm-message").textContent = message;
  document.getElementById("confirm-ok-btn").textContent = okLabel;
  state.pendingConfirm = onConfirm;
  dlg.showModal();
  document.getElementById("confirm-cancel-btn").focus();
}

function renderSecretsTable(secrets) {
  const tbody = document.getElementById("secrets-tbody");
  if (!secrets.length) {
    tbody.innerHTML = `<tr><td colspan="4" class="muted-line">No surrogate secrets registered.</td></tr>`;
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
        "Remove Surrogate Secret",
        `Remove {{SECRET:${handle}}} from host memory? Running tasks referencing this handle will fail until re-registered.`,
        "Remove Secret",
        async () => {
          const data = await api(`/api/secrets/${encodeURIComponent(handle)}`, {
            method: "DELETE",
          });
          state.app = data;
          renderAppState(data);
          showToast(`Removed secret ${handle}`);
        }
      );
    });
  });
}

function buildCommandItems() {
  const items = [
    {
      label: "Switch to # Crew room",
      hint: "Room",
      run: () => selectChannel("crew"),
    },
    {
      label: "Open Shared Canvas (MEMORY.md)",
      hint: "Workspace",
      run: () => setWorkspaceDrawer(true, "canvas"),
    },
    {
      label: "Open Live Map (Topology & Cache Savings)",
      hint: "Workspace",
      run: () => setWorkspaceDrawer(true, "map"),
    },
    {
      label: "Open Activity Log",
      hint: "Workspace",
      run: () => setWorkspaceDrawer(true, "activity"),
    },
    {
      label: "Open Settings: Connection & API Key",
      hint: "Settings",
      run: () => openSettings("connection"),
    },
    {
      label: "Open Settings: Safety & Secrets",
      hint: "Settings",
      run: () => openSettings("safety"),
    },
    {
      label: "Open Settings: Skills",
      hint: "Settings",
      run: () => openSettings("skills"),
    },
    {
      label: "Open Settings: Routines & Heartbeat",
      hint: "Settings",
      run: () => openSettings("routines"),
    },
    {
      label: state.theme === "dark" ? "Switch to Light Mode" : "Switch to Dark Mode",
      hint: "Theme",
      run: () => applyTheme(state.theme === "dark" ? "light" : "dark"),
    },
  ];

  const agents = (state.app && state.app.agents) || [];
  for (const agent of agents) {
    items.push({
      label: `Chat with ${agent.name}`,
      hint: agent.default_tier || "auto",
      run: () => selectChannel(agent.id),
    });
  }
  return items;
}

function openCommandPalette() {
  const dlg = document.getElementById("cmdk-dialog");
  const input = document.getElementById("cmdk-input");
  input.value = "";
  state.cmdkIndex = 0;
  renderCommandPalette("");
  dlg.showModal();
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
    list.innerHTML = `<p class="muted-line">No matching commands.</p>`;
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

function wireEvents() {
  window.addEventListener("popstate", applyRouteFromUrl);
  window.addEventListener("beforeunload", (ev) => {
    if (state.dirtyForms.size > 0) {
      ev.preventDefault();
      ev.returnValue = "";
    }
  });

  document.getElementById("theme-toggle-btn").addEventListener("click", () => {
    applyTheme(state.theme === "dark" ? "light" : "dark");
  });

  document.getElementById("cmdk-open-btn").addEventListener("click", openCommandPalette);
  document.getElementById("cmdk-close-btn").addEventListener("click", () => {
    document.getElementById("cmdk-dialog").close();
  });

  const cmdkInput = document.getElementById("cmdk-input");
  cmdkInput.addEventListener("input", () => {
    state.cmdkIndex = 0;
    renderCommandPalette(cmdkInput.value);
  });
  cmdkInput.addEventListener("keydown", (ev) => {
    if (ev.key === "ArrowDown") {
      ev.preventDefault();
      if (state.cmdkItems.length) {
        state.cmdkIndex = (state.cmdkIndex + 1) % state.cmdkItems.length;
        renderCommandPalette(cmdkInput.value);
      }
    } else if (ev.key === "ArrowUp") {
      ev.preventDefault();
      if (state.cmdkItems.length) {
        state.cmdkIndex = (state.cmdkIndex - 1 + state.cmdkItems.length) % state.cmdkItems.length;
        renderCommandPalette(cmdkInput.value);
      }
    } else if (ev.key === "Enter") {
      ev.preventDefault();
      const target = state.cmdkItems[state.cmdkIndex];
      document.getElementById("cmdk-dialog").close();
      if (target) target.run();
    }
  });

  document.addEventListener("keydown", (ev) => {
    if ((ev.ctrlKey || ev.metaKey) && ev.key.toLowerCase() === "k") {
      ev.preventDefault();
      openCommandPalette();
    } else if (ev.key === "Escape") {
      setMobileSidebar(false);
    }
  });

  document.getElementById("mobile-menu-btn").addEventListener("click", () => setMobileSidebar(true));
  document.getElementById("sidebar-close-btn").addEventListener("click", () => setMobileSidebar(false));
  document.getElementById("drawer-backdrop").addEventListener("click", () => setMobileSidebar(false));

  document.getElementById("workspace-toggle-btn").addEventListener("click", () => {
    setWorkspaceDrawer(!state.workspaceOpen, state.activePanel);
  });
  document.getElementById("workspace-close-btn").addEventListener("click", () => {
    setWorkspaceDrawer(false);
  });
  document.getElementById("open-map-btn").addEventListener("click", () => {
    setMobileSidebar(false);
    setWorkspaceDrawer(true, "map");
  });

  document.getElementById("open-folder-settings-btn").addEventListener("click", () => {
    setMobileSidebar(false);
    openSettings("connection");
  });
  document.getElementById("open-settings-btn").addEventListener("click", () => {
    setMobileSidebar(false);
    openSettings("connection");
  });
  document.getElementById("setup-connect-btn").addEventListener("click", () => openSettings("connection"));
  document.getElementById("composer-mode-btn").addEventListener("click", () => openSettings("connection"));
  document.getElementById("bot-pill-btn").addEventListener("click", () => openSettings("connection"));
  document.getElementById("settings-close-btn").addEventListener("click", () => {
    document.getElementById("settings-dialog").close();
  });

  document.querySelectorAll('[role="tablist"]').forEach(wireTablistKeyboard);
  document.querySelectorAll("[data-panel]").forEach((btn) => {
    btn.addEventListener("click", () => setWorkspaceDrawer(true, btn.dataset.panel));
  });
  document.querySelectorAll("[data-stab]").forEach((btn) => {
    btn.addEventListener("click", () => openSettings(btn.dataset.stab));
  });

  document.getElementById("confirm-cancel-btn").addEventListener("click", () => {
    state.pendingConfirm = null;
    document.getElementById("confirm-dialog").close();
  });
  document.getElementById("confirm-ok-btn").addEventListener("click", async () => {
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

  const newAgentForm = document.getElementById("new-agent-form");
  const toggleAgentBtn = document.getElementById("toggle-new-agent-btn");
  toggleAgentBtn.addEventListener("click", () => {
    const hidden = newAgentForm.classList.toggle("is-hidden");
    toggleAgentBtn.setAttribute("aria-expanded", String(!hidden));
    if (!hidden) document.getElementById("agent-name-input").focus();
  });

  newAgentForm.addEventListener("submit", async (e) => {
    e.preventDefault();
    const nameEl = document.getElementById("agent-name-input");
    const roleEl = document.getElementById("agent-role-input");
    const focusEl = document.getElementById("agent-focus-input");
    if (!nameEl.value.trim()) {
      setFieldError("agent-error", "Enter a bot name.", "agent-name-input");
      return;
    }
    if (!roleEl.value.trim()) {
      setFieldError("agent-error", "Enter a short role.", "agent-role-input");
      return;
    }
    if (!focusEl.value.trim()) {
      setFieldError("agent-error", "Enter instructions.", "agent-focus-input");
      return;
    }
    setFieldError("agent-error", "");
    const btn = document.getElementById("create-agent-btn");
    try {
      await withBusyButton(btn, "Creating…", async () => {
        const tierVal = document.getElementById("agent-tier-input").value;
        await api("/api/agents", {
          method: "POST",
          body: JSON.stringify({
            name: nameEl.value,
            role: roleEl.value,
            default_tier: tierVal || null,
            system_focus: focusEl.value,
          }),
        });
        e.target.reset();
        e.target.classList.add("is-hidden");
        toggleAgentBtn.setAttribute("aria-expanded", "false");
        await refreshState();
        showToast("Bot added to team");
      });
    } catch (err) {
      setFieldError("agent-error", err.message, "agent-name-input");
    }
  });

  document.querySelectorAll(".mention-chip").forEach((btn) => {
    btn.addEventListener("click", () => {
      const input = document.getElementById("chat-input");
      const token = btn.dataset.mention;
      if (!input.value.includes(token)) {
        const cur = input.value;
        const spacer = cur.length > 0 && !/\s$/.test(cur) ? " " : "";
        input.value = `${cur}${spacer}${token} `;
      }
      input.focus();
    });
  });

  const chatInput = document.getElementById("chat-input");
  chatInput.addEventListener("input", () => {
    chatInput.style.height = "auto";
    chatInput.style.height = `${Math.min(chatInput.scrollHeight, 160)}px`;
  });
  chatInput.addEventListener("keydown", (ev) => {
    if (ev.key === "Enter" && !ev.shiftKey) {
      ev.preventDefault();
      document.getElementById("chat-form").requestSubmit();
    }
  });

  document.getElementById("chat-form").addEventListener("submit", async (e) => {
    e.preventDefault();
    const msg = chatInput.value.trim();
    if (!msg) {
      setFieldError("chat-error", "Type a message first.", "chat-input");
      return;
    }
    setFieldError("chat-error", "");
    const btn = document.getElementById("chat-send-btn");
    const budget = (state.app && state.app.config && state.app.config.default_budget_usd) || 1.0;
    try {
      await withBusyButton(btn, "Sending…", async () => {
        await api(`/api/chats/${encodeURIComponent(state.activeChannel)}/send`, {
          method: "POST",
          body: JSON.stringify({
            message: msg,
            simulate: shouldSimulate(),
            api_mode: state.apiEndpoint,
            budget_usd: budget,
          }),
        });
        chatInput.value = "";
        chatInput.style.height = "auto";
        await loadChat(state.activeChannel);
        await refreshState();
        await refreshActiveWorkspacePanel();
      });
    } catch (err) {
      setFieldError("chat-error", err.message, "chat-input");
      showToast(err.message, true);
    }
  });

  document.getElementById("viz-refresh-btn").addEventListener("click", () => {
    const btn = document.getElementById("viz-refresh-btn");
    withBusyButton(btn, "Refreshing…", loadViz).catch((err) => showToast(err.message, true));
  });

  document.getElementById("ledger-refresh-btn").addEventListener("click", () => {
    const btn = document.getElementById("ledger-refresh-btn");
    withBusyButton(btn, "Verifying…", loadActivity).catch((err) => showToast(err.message, true));
  });

  ["mem-md", "user-md"].forEach((id) => {
    document.getElementById(id).addEventListener("input", () => state.dirtyForms.add("memory"));
  });

  document.getElementById("memory-form").addEventListener("submit", async (e) => {
    e.preventDefault();
    const btn = document.getElementById("memory-save-btn");
    try {
      await withBusyButton(btn, "Saving…", async () => {
        await api("/api/memory", {
          method: "POST",
          body: JSON.stringify({
            memory_md: document.getElementById("mem-md").value,
            user_md: document.getElementById("user-md").value,
          }),
        });
        state.dirtyForms.delete("memory");
        showToast("Canvas saved");
      });
    } catch (err) {
      showToast(err.message, true);
    }
  });

  document.getElementById("dream-btn").addEventListener("click", async () => {
    const btn = document.getElementById("dream-btn");
    try {
      await withBusyButton(btn, "Consolidating…", async () => {
        const report = await api("/api/dream", { method: "POST" });
        const out = document.getElementById("dream-output");
        out.textContent = JSON.stringify(report, null, 2);
        out.classList.remove("is-hidden");
        await refreshState();
        await loadCanvas();
        showToast("Consolidated episodic memory");
      });
    } catch (err) {
      showToast(err.message, true);
    }
  });

  document.getElementById("cell-select").addEventListener("change", async (e) => {
    setFieldError("cell-error", "");
    try {
      const data = await api("/api/cell/select", {
        method: "POST",
        body: JSON.stringify({ path: e.target.value }),
      });
      renderAppState(data);
      await loadChat(state.activeChannel);
      await refreshActiveWorkspacePanel();
      showToast("Switched workspace folder");
    } catch (err) {
      setFieldError("cell-error", err.message, "cell-select");
    }
  });

  document.getElementById("cell-open-btn").addEventListener("click", async () => {
    const input = document.getElementById("cell-path-input");
    const val = input.value.trim();
    if (!val) {
      setFieldError("cell-error", "Enter a folder path to open or create.", "cell-path-input");
      return;
    }
    setFieldError("cell-error", "");
    const btn = document.getElementById("cell-open-btn");
    try {
      await withBusyButton(btn, "Opening…", async () => {
        const data = await api("/api/cell/select", {
          method: "POST",
          body: JSON.stringify({ path: val }),
        });
        input.value = "";
        renderAppState(data);
        await loadChat(state.activeChannel);
        await refreshActiveWorkspacePanel();
        showToast("Opened workspace folder");
      });
    } catch (err) {
      setFieldError("cell-error", err.message, "cell-path-input");
    }
  });

  document.getElementById("cfg-mode").addEventListener("change", (e) => {
    state.replyMode = e.target.value;
    updateModeIndicators();
  });
  document.getElementById("cfg-api-endpoint").addEventListener("change", (e) => {
    state.apiEndpoint = e.target.value;
    updateModeIndicators();
  });

  ["cfg-budget", "cfg-api-key"].forEach((id) => {
    document.getElementById(id).addEventListener("input", () => state.dirtyForms.add("config"));
  });
  document.getElementById("cfg-allowlist").addEventListener("input", () => {
    state.dirtyForms.add("allowlist");
  });

  document.getElementById("config-form").addEventListener("submit", async (e) => {
    e.preventDefault();
    const budgetVal = parseFloat(document.getElementById("cfg-budget").value);
    if (!Number.isFinite(budgetVal) || budgetVal <= 0) {
      setFieldError("config-error", "Budget must be greater than $0.00.", "cfg-budget");
      return;
    }
    setFieldError("config-error", "");
    const rawKey = document.getElementById("cfg-api-key").value;
    const allowlist = document
      .getElementById("cfg-allowlist")
      .value.split(/\r?\n/)
      .map((s) => s.trim())
      .filter(Boolean);
    const btn = document.getElementById("config-save-btn");
    try {
      await withBusyButton(btn, "Saving…", async () => {
        const data = await api("/api/config", {
          method: "POST",
          body: JSON.stringify({
            default_budget_usd: budgetVal,
            exec_allowlist: allowlist,
            api_key: rawKey ? rawKey : null,
          }),
        });
        document.getElementById("cfg-api-key").value = "";
        state.dirtyForms.delete("config");
        renderAppState(data);
        showToast("Connection settings saved");
      });
    } catch (err) {
      setFieldError("config-error", err.message, "cfg-budget");
    }
  });

  document.getElementById("allowlist-form").addEventListener("submit", async (e) => {
    e.preventDefault();
    const allowlist = document
      .getElementById("cfg-allowlist")
      .value.split(/\r?\n/)
      .map((s) => s.trim())
      .filter(Boolean);
    const budgetVal = parseFloat(document.getElementById("cfg-budget").value) || 1.0;
    const btn = document.getElementById("allowlist-save-btn");
    try {
      await withBusyButton(btn, "Saving…", async () => {
        const data = await api("/api/config", {
          method: "POST",
          body: JSON.stringify({
            default_budget_usd: budgetVal,
            exec_allowlist: allowlist,
            api_key: null,
          }),
        });
        state.dirtyForms.delete("allowlist");
        renderAppState(data);
        showToast("Allowlist saved");
      });
    } catch (err) {
      showToast(err.message, true);
    }
  });

  document.getElementById("secret-form").addEventListener("submit", async (e) => {
    e.preventDefault();
    const handleEl = document.getElementById("sec-handle");
    const valueEl = document.getElementById("sec-value");
    const targetsEl = document.getElementById("sec-targets");
    if (!handleEl.value.trim()) {
      setFieldError("secret-error", "Enter a surrogate handle.", "sec-handle");
      return;
    }
    if (!valueEl.value) {
      setFieldError("secret-error", "Enter the secret value.", "sec-value");
      return;
    }
    if (!targetsEl.value.trim()) {
      setFieldError("secret-error", "Specify at least one allowed target.", "sec-targets");
      return;
    }
    setFieldError("secret-error", "");
    const btn = document.getElementById("secret-save-btn");
    try {
      await withBusyButton(btn, "Registering…", async () => {
        const data = await api("/api/secrets", {
          method: "POST",
          body: JSON.stringify({
            handle: handleEl.value,
            value: valueEl.value,
            allowed_tools: document
              .getElementById("sec-tools")
              .value.split(",")
              .map((s) => s.trim())
              .filter(Boolean),
            allowed_targets: targetsEl.value
              .split(",")
              .map((s) => s.trim())
              .filter(Boolean),
          }),
        });
        e.target.reset();
        document.getElementById("sec-tools").value = "shell";
        renderAppState(data);
        showToast("Surrogate secret registered");
      });
    } catch (err) {
      setFieldError("secret-error", err.message, "sec-handle");
    }
  });

  document.getElementById("skill-draft-form").addEventListener("submit", async (e) => {
    e.preventDefault();
    const nameEl = document.getElementById("skill-name");
    const descEl = document.getElementById("skill-desc");
    const bodyEl = document.getElementById("skill-body");
    if (!nameEl.value.trim()) {
      setFieldError("skill-error", "Enter a slug name.", "skill-name");
      return;
    }
    if (!bodyEl.value.trim()) {
      setFieldError("skill-error", "Enter Markdown instructions.", "skill-body");
      return;
    }
    setFieldError("skill-error", "");
    const btn = document.getElementById("skill-save-btn");
    try {
      await withBusyButton(btn, "Saving…", async () => {
        await api("/api/skills/draft", {
          method: "POST",
          body: JSON.stringify({
            name: nameEl.value,
            description: descEl.value,
            instructions: bodyEl.value,
          }),
        });
        e.target.reset();
        await refreshState();
        await loadSkillsTable();
        showToast("Draft skill saved");
      });
    } catch (err) {
      setFieldError("skill-error", err.message, "skill-name");
    }
  });

  document.getElementById("sidecar-form").addEventListener("submit", async (e) => {
    e.preventDefault();
    const cronEl = document.getElementById("sc-cron");
    if (!cronEl.value.trim()) {
      setFieldError("sidecar-error", "Enter a 5-field cron schedule.", "sc-cron");
      return;
    }
    setFieldError("sidecar-error", "");
    const btn = document.getElementById("sidecar-gen-btn");
    try {
      await withBusyButton(btn, "Exporting…", async () => {
        const bp = await api("/api/heartbeat/sidecar", {
          method: "POST",
          body: JSON.stringify({
            display_name: document.getElementById("sc-name").value,
            timezone: document.getElementById("sc-tz").value,
            cron: cronEl.value,
            prompt: document.getElementById("sc-prompt").value,
          }),
        });
        document.getElementById("sidecar-output").textContent = JSON.stringify(bp, null, 2);
        showToast("Generated sidecar blueprint");
      });
    } catch (err) {
      setFieldError("sidecar-error", err.message, "sc-cron");
    }
  });

  document.getElementById("heartbeat-tick-btn").addEventListener("click", async () => {
    const btn = document.getElementById("heartbeat-tick-btn");
    setFieldError("sidecar-error", "");
    try {
      await withBusyButton(btn, "Evaluating…", async () => {
        const rep = await api("/api/heartbeat/tick", {
          method: "POST",
          body: JSON.stringify({
            cron: document.getElementById("sc-cron").value,
            prompt: document.getElementById("sc-prompt").value,
            simulate: true,
          }),
        });
        document.getElementById("sidecar-output").textContent = JSON.stringify(rep, null, 2);
        await refreshState();
        showToast("Evaluated heartbeat tick");
      });
    } catch (err) {
      setFieldError("sidecar-error", err.message, "sc-cron");
    }
  });
}

function applyRouteFromUrl() {
  const params = new URLSearchParams(window.location.search);
  const channel = params.get("channel") || "crew";
  const panel = params.get("panel");
  selectChannel(channel, false);
  if (panel && ["canvas", "map", "activity"].includes(panel)) {
    setWorkspaceDrawer(true, panel, { pushHistory: false });
  } else {
    setWorkspaceDrawer(false, state.activePanel, { pushHistory: false });
  }
}

(async function init() {
  initTheme();
  wireEvents();
  try {
    await refreshState();
    applyRouteFromUrl();
  } catch (err) {
    showToast(err.message, true);
  }
})();
