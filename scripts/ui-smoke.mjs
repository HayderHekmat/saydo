// UI smoke test. Drives a running Saydo UI in headless Chrome over the DevTools protocol:
// clicks through the main flows, saves screenshots, and exits 1 on any page error or failed
// check. Needs Node 22+ (built-in WebSocket) and Chrome or Edge. No npm packages.
//
// Run it against a fresh folder in demo mode (no API key):
//   cargo run -p saydo-cli -- ui --port 8791 --dir ./tmp-smoke-cell --no-open
//   node scripts/ui-smoke.mjs "<path to chrome>" http://127.0.0.1:8791 ./tmp-smoke-out
import { spawn } from "node:child_process";
import { mkdirSync, rmSync, writeFileSync } from "node:fs";
import { setTimeout as sleep } from "node:timers/promises";

const [chrome, base, outDir, mode] = process.argv.slice(2);
// A fresh browser profile each run: a reply mode left in localStorage would change the results.
rmSync(`${outDir}/profile`, { recursive: true, force: true });
mkdirSync(outDir, { recursive: true });
const port = 9333;
const proc = spawn(chrome, [
  "--headless=new",
  "--disable-gpu",
  "--hide-scrollbars",
  `--remote-debugging-port=${port}`,
  `--user-data-dir=${outDir}/profile`,
  "--window-size=1280,900",
  "about:blank",
]);

let ws;
let nextId = 1;
const pending = new Map();
const errors = [];

async function connect() {
  for (let i = 0; i < 40; i++) {
    try {
      const tabs = await (await fetch(`http://127.0.0.1:${port}/json`)).json();
      const page = tabs.find((t) => t.type === "page");
      if (page) return page.webSocketDebuggerUrl;
    } catch {
      // Chrome is still starting.
    }
    await sleep(250);
  }
  throw new Error("Chrome did not start");
}

function send(method, params = {}) {
  const id = nextId++;
  ws.send(JSON.stringify({ id, method, params }));
  return new Promise((resolve, reject) => pending.set(id, { resolve, reject }));
}

async function evaluate(expression) {
  const res = await send("Runtime.evaluate", { expression, awaitPromise: true, returnByValue: true });
  if (res.exceptionDetails) {
    errors.push(`evaluate failed: ${expression.slice(0, 60)}: ${res.exceptionDetails.text}`);
  }
  return res.result ? res.result.value : undefined;
}

async function shot(name) {
  const res = await send("Page.captureScreenshot", { format: "png" });
  writeFileSync(`${outDir}/${name}.png`, Buffer.from(res.data, "base64"));
}

const click = (sel) => evaluate(`document.querySelector(${JSON.stringify(sel)}).click()`);
const check = (name, ok) => {
  console.log(`${ok ? "ok  " : "FAIL"} ${name}`);
  if (!ok) errors.push(`check failed: ${name}`);
};
const text = (sel) => evaluate(`document.querySelector(${JSON.stringify(sel)})?.textContent.trim()`);

run: try {
  ws = new WebSocket(await connect());
  await new Promise((resolve) => ws.addEventListener("open", resolve));
  ws.addEventListener("message", (ev) => {
    const msg = JSON.parse(ev.data);
    if (msg.id && pending.has(msg.id)) {
      const { resolve, reject } = pending.get(msg.id);
      pending.delete(msg.id);
      msg.error ? reject(new Error(msg.error.message)) : resolve(msg.result);
    } else if (msg.method === "Runtime.exceptionThrown") {
      errors.push(`page error: ${msg.params.exceptionDetails.exception?.description || msg.params.exceptionDetails.text}`);
    } else if (msg.method === "Runtime.consoleAPICalled" && msg.params.type === "error") {
      errors.push(`console.error: ${msg.params.args.map((a) => a.value || a.description).join(" ")}`);
    } else if (msg.method === "Network.responseReceived" && msg.params.response.status >= 400) {
      // A missing bundled asset (CSS, script, font, logo, avatar) is a bug; API errors are tested on purpose.
      const { pathname } = new URL(msg.params.response.url);
      if (pathname.startsWith("/assets/") || pathname === "/favicon.svg") {
        errors.push(`asset ${msg.params.response.status}: ${pathname}`);
      }
    }
  });
  await send("Runtime.enable");
  await send("Page.enable");
  await send("Network.enable");

  await send("Page.navigate", { url: `${base}/?channel=verifier` });
  // Wait until the app has loaded its state, not for a fixed time.
  for (let i = 0; i < 60; i++) {
    const ready = await send("Runtime.evaluate", {
      expression: `typeof state === "object" && Boolean(state.app) && state.activeChannel === "verifier"`,
      returnByValue: true,
    });
    if (ready.result && ready.result.value === true) break;
    await sleep(250);
  }
  console.log("title:", await text("#active-channel-title"));

  // Stop needs a turn that takes time: start the UI with SAYDO_DEMO_DELAY_MS=6000 and pass
  // "stop" as the fourth argument. Only these checks run then.
  if (mode === "stop") {
    await evaluate(`document.getElementById("chat-input").value = "Look around this folder"`);
    await evaluate(`document.getElementById("chat-form").requestSubmit()`);
    await sleep(3500);
    check(
      "working row counts the seconds and offers Stop",
      await evaluate(`/ \\d+ s$/.test(document.querySelector("[data-pending-text]").textContent)
        && document.querySelector("[data-stop-turn]").textContent === "Stop"`)
    );
    check("room activity shows the chat working", await evaluate(`document.getElementById("activity-summary").textContent.includes("1 working")`));
    check(
      "the event stream is open and the working row shows the step being taken",
      await evaluate(`state.liveSource.readyState === EventSource.OPEN && Boolean(document.querySelector("[data-live-trace] .step.is-run"))`)
    );
    check(
      "composer offers Stop while busy",
      await evaluate(`!document.getElementById("chat-stop-btn").hidden
        && document.getElementById("chat-stop-label").textContent === "Stop"
        && document.getElementById("chat-send-now-btn").hidden`)
    );
    check(
      "typing while busy shows Send now in the composer",
      await evaluate(`(() => {
        const input = document.getElementById("chat-input");
        input.value = "Draft while busy";
        input.dispatchEvent(new Event("input"));
        const shown = !document.getElementById("chat-send-now-btn").hidden
          && document.getElementById("chat-send-label").textContent === "Queue";
        input.value = "";
        input.dispatchEvent(new Event("input"));
        return shown && document.getElementById("chat-send-now-btn").hidden;
      })()`)
    );
    check(
      "a message sent while the chat works is queued with Send now, not dropped",
      await evaluate(`(sendMessage("and then the tests"), state.queuedCommands.get("verifier")?.text === "and then the tests"
        && !document.getElementById("queued-bar").hidden
        && !document.getElementById("queued-send-now-btn").disabled
        && document.getElementById("queued-send-now-btn").textContent === "Send now"
        && document.getElementById("chat-send-label").textContent === "Send now")`)
    );
    await evaluate(`(state.queuedCommands.delete("verifier"), syncQueuedBar())`);
    await shot("8_working");
    // A reload must not cut the turn off, and the reloaded page still shows it working.
    await send("Page.reload");
    await sleep(1500);
    check(
      "a reload keeps the turn and shows it working",
      await evaluate(`Boolean(document.querySelector("[data-stop-turn]")) && document.getElementById("chat-send-label").textContent === "Queue" && !document.getElementById("chat-stop-btn").hidden`)
    );
    check(
      "the reloaded page gets the steps taken so far",
      await evaluate(`state.liveProgress.get("verifier").length > 0 && Boolean(document.querySelector("[data-live-trace] .step"))`)
    );
    // Plain Stop with a queued message must stop the turn and restore the queued text to the input.
    await evaluate(`sendMessage("Hold this draft")`);
    await click("#chat-stop-btn");
    await sleep(300);
    check(
      "Stop is acknowledged at once and restores the queued draft",
      await evaluate(`(document.querySelector("[data-stop-turn]")?.textContent === "Stopping…" || !document.querySelector("[data-pending]"))
        && !state.queuedCommands.has("verifier")
        && document.getElementById("chat-input").value === "Hold this draft"`)
    );
    await sleep(3000);
    check(
      "the stopped turn leaves a note and frees the chat without auto-sending the restored draft",
      await evaluate(`!document.querySelector("[data-pending]")
        && [...document.querySelectorAll(".msg-row.is-stopped .badge")].some((b) => b.textContent === "Stopped")
        && document.getElementById("chat-send-label").textContent === "Send"
        && document.getElementById("chat-stop-btn").hidden
        && document.getElementById("chat-input").value === "Hold this draft"`)
    );
    await shot("8b_stopped");
    // Send now on the queued bar stops the running turn and dispatches the queued message right away.
    await evaluate(`(() => {
      const input = document.getElementById("chat-input");
      input.value = "First slow turn";
      input.dispatchEvent(new Event("input"));
      document.getElementById("chat-form").requestSubmit();
    })()`);
    await sleep(1200);
    await evaluate(`(() => {
      const input = document.getElementById("chat-input");
      input.value = "Urgent queued turn";
      input.dispatchEvent(new Event("input"));
      document.getElementById("chat-form").requestSubmit();
    })()`);
    await sleep(200);
    check(
      "queued bar offers Send now before interrupting",
      await evaluate(`!document.getElementById("queued-bar").hidden && state.queuedCommands.get("verifier")?.text === "Urgent queued turn"`)
    );
    await click("#queued-send-now-btn");
    await sleep(2500);
    check(
      "Send now stops the previous turn and dispatches the queued message immediately",
      await evaluate(`!state.queuedCommands.has("verifier")
        && [...document.querySelectorAll(".msg-row.is-user .msg-body")].some((el) => el.textContent.includes("Urgent queued turn"))`)
    );
    await sleep(500);
    await click("#chat-stop-btn");
    await sleep(1500);
    break run;
  }

  // Plan first, then approve from the button.
  await evaluate(`document.getElementById("opt-plan").checked = true`);
  await evaluate(`document.getElementById("chat-input").value = "Check the README for broken links"`);
  // The "working" row must be on screen in the same tick as the submit.
  check(
    "working row shows while waiting",
    await evaluate(`(document.getElementById("chat-form").requestSubmit(), Boolean(document.querySelector(".is-pending")))`)
  );
  await sleep(2500);
  check("plan reply is marked as a plan", Boolean(await text(".badge-plan")));
  check("plan box unticks after a plan", await evaluate(`!document.getElementById("opt-plan").checked`));
  check("the page follows the event stream", await evaluate(`state.liveSource.readyState === EventSource.OPEN && !state.offline`));
  await shot("1_plan");
  check(
    "plan card names revision and owner, and the room shows a plan waiting",
    await evaluate(`document.querySelector(".plan-head").textContent.includes("Revision 1")
      && document.querySelector(".plan-head").textContent.includes("Owner: Verifier")
      && document.getElementById("activity-summary").textContent.includes("1 plan needs you")
      && Boolean(document.querySelector("#channel-list .badge-plan"))`)
  );
  await click("[data-edit-plan]");
  check("Edit plan asks for a new revision", await evaluate(`document.getElementById("chat-input").value.startsWith("Change the plan") && document.getElementById("opt-plan").checked`));
  await evaluate(`document.getElementById("chat-input").value = ""; document.getElementById("opt-plan").checked = false`);
  await evaluate(`document.getElementById("opt-review").checked = true`);
  await evaluate(`document.querySelector(".is-plan details.receipt").open = true`);
  await click("[data-approve-plan]");
  await sleep(3000);
  check(
    "the plan's open receipt stays open when the plan folds",
    await evaluate(`document.querySelector(".is-plan details.receipt").open && !document.querySelector(".is-plan .plan-fold").open`)
  );
  check("approve with second opinion adds answer and review", await evaluate(`document.querySelectorAll(".msg-row").length === 5 && Boolean(document.querySelector(".is-review"))`));
  check("approve button gone after approval", await evaluate(`!document.querySelector("[data-approve-plan]")`));
  check(
    "approved plan is marked carried out and nothing waits",
    await evaluate(`document.querySelector(".is-plan .badge").textContent.includes("carried out")
      && document.getElementById("activity-summary").textContent === "All idle"
      && document.querySelector(".is-plan .receipt-detail").textContent.includes("Approved")`)
  );
  check(
    "receipt lists file hashes and exit codes",
    await evaluate(`(() => {
      const html = receiptHtml({ tool_events: ["fs.write a.txt ok"], receipts: [
        { kind: "file", path: "a.txt", before_sha256: null, after_sha256: "abc123", ledger_seq: 7, diff: "@@ -1,0 +1,2 @@\\n+first\\n+<b>second</b>" },
        { kind: "command", command: "cargo test", exit_code: 0, ledger_seq: 9 }] });
      return html.includes("Created a.txt") && html.includes("After SHA-256 abc123") && html.includes("exit 0") && html.includes("1 file changed")
        && html.includes("Exact diff · 2 changed lines") && html.includes('<span class="diff-add">+first') && html.includes("+&lt;b&gt;second");
    })()`)
  );
  // The receipt of a file change on screen (the demo agent itself writes no file).
  const sampleReceipt = `receiptHtml({ tier_trajectory: ["carbon"], cost_usd: 0.0021, tool_events: ["fs.write notes/todo.md ok", "shell.exec cargo test ok"], receipts: [
    { kind: "file", path: "notes/todo.md", before_sha256: "6e66e366f0aefb84ad8110afcd9b2245702c643c831edf8316ff048fec739d2e", after_sha256: "3da84e03a46649da87a592588cd70e204eee956ff4c1d1b75ddd108b3fe630e4", ledger_seq: 12, diff: "@@ -1,4 +1,4 @@\\n # Todo\\n-- [ ] fix the links\\n+- [x] fix the links\\n - [ ] ship" },
    { kind: "command", command: "cargo test", exit_code: 0, ledger_seq: 14 }] })`;
  const showSample = `(() => { const box = document.createElement("div"); box.id = "sample-receipt"; box.className = "msg-main"; box.innerHTML = ${sampleReceipt}; document.getElementById("chat-messages").append(box); box.querySelectorAll("details").forEach((d) => (d.open = true)); scrollChatToEnd(); })()`;
  await evaluate(showSample);
  await shot("1b_receipt");
  await evaluate(`document.getElementById("sample-receipt").remove()`);
  await click("[data-save-skill]");
  await sleep(500);
  check(
    "an answer opens the skill form filled in",
    await evaluate(`document.getElementById("settings-dialog").open
      && document.getElementById("stab-skills").classList.contains("is-active")
      && document.getElementById("skill-body").value.startsWith("When asked: Check the README for broken links")
      && document.getElementById("skill-name").value === "check-the-readme-for"`)
  );
  await evaluate(`document.getElementById("skill-draft-form").reset()`);
  await click("#settings-close-btn");

  // Chat text is untrusted: markup must show as text, Markdown bold must still render.
  await evaluate(`document.getElementById("opt-review").checked = false`);
  await evaluate(`document.getElementById("chat-input").value = '<img src=x onerror="window.__xss=1"> **bold**'`);
  await evaluate(`document.getElementById("chat-form").requestSubmit()`);
  await sleep(2500);
  check("markup in chat stays text", await evaluate(`window.__xss === undefined && !document.querySelector("#chat-messages .msg-body img")`));
  check(
    "an asterisk is emphasis only when it hugs a word, and never inside code",
    await evaluate(`formatInlineMarkdown("rm *.tmp *.log and 2 * 3 * 4") === "rm *.tmp *.log and 2 * 3 * 4"
      && formatInlineMarkdown("an *important* point") === "an <em>important</em> point"
      && formatInlineMarkdown("\\u0060a*b*c\\u0060 **x**") === "<code>a*b*c</code> <strong>x</strong>"`)
  );
  check("bold renders", await evaluate(`Boolean(document.querySelector("#chat-messages .is-user strong"))`));

  // Avatars: a co-worker with no specific match rotates to an alternate mascot; a security agent
  // gets the shield, whose small badge letter follows the ink; a broken image turns into the badge.
  check("the five default agents get five different mascots", await evaluate(`new Set(state.app.agents.map(resolveAvatarRole)).size === 5 && state.app.agents.length === 5`));
  check("hero faces sit side by side with no ring", await evaluate(`(() => {
    const host = document.createElement("div");
    host.className = "hero-faces";
    host.innerHTML = state.app.agents.map((a) => avatarHtml(a, "avatar-lg")).join("");
    document.body.append(host);
    const faces = [...host.children];
    const ok = faces.every((f, i) => getComputedStyle(f).boxShadow === "none" && (i === 0 || f.getBoundingClientRect().left >= faces[i - 1].getBoundingClientRect().right));
    host.remove();
    return ok;
  })()`));
  check("dated Claude ids show a short name", await evaluate(`shortModelName("claude-haiku-4-5-20251001") === "Haiku 4.5" && shortModelName("gpt-5") === "gpt-5"
    && answeredByLabel("anthropic:claude-haiku-4-5-20251001") === "Anthropic · Haiku 4.5" && answeredByLabel("claude-sonnet-4-5") === "Sonnet 4.5"`));
  check("the icon rail offers Quit Saydo", await evaluate(`Boolean(document.querySelector(".side-rail #quit-btn[title='Quit Saydo']"))`));
  check("the menu and side panel carry no decorative mascots or tagline", await evaluate(`!document.querySelector(".sidebar-top img[src*='/avatars/'], .workspace-drawer > img, .brand-tagline")
    && !document.querySelector("#channel-list .channel-role")`));
  check("a plain co-worker gets an alternate mascot", await evaluate(`COWORKER_ROLES.includes(resolveAvatarRole({ id: "nova", name: "Nova", role: "Checks things", kind: "coworker" }))`));
  check("a security agent gets the shield badge in the ink colour", await evaluate(`(() => {
    const host = document.createElement("div");
    host.innerHTML = avatarHtml({ id: "guard", name: "Guard", role: "security", kind: "advisor" }, "avatar-sm avatar-badge");
    document.body.append(host);
    const text = host.querySelector('.avatar[data-role="shield"] .avatar-s text');
    const ok = Boolean(text) && getComputedStyle(text).fill !== "rgb(30, 30, 36)";
    host.remove();
    return ok;
  })()`));
  await evaluate(`(() => {
    const host = document.createElement("div");
    host.id = "avatar-error-probe";
    host.innerHTML = avatarHtml({ id: "guard", name: "Guard", role: "security", kind: "advisor" });
    document.body.append(host);
    host.querySelector("img").src = "data:image/webp;base64,AAAA";
  })()`);
  await sleep(300);
  check("an avatar image that fails to load becomes the S badge", await evaluate(`(() => {
    const avatar = document.querySelector("#avatar-error-probe .avatar");
    const ok = !avatar.querySelector("img") && Boolean(avatar.querySelector(".avatar-s")) && !avatar.classList.contains("has-img");
    document.getElementById("avatar-error-probe").remove();
    return ok;
  })()`));

  // Edit the agent from the top bar.
  await click("#bot-pill-btn");
  await sleep(300);
  console.log("agent dialog:", await text("#agent-dialog-title"));
  await shot("2_agent_dialog");
  check("the avatar picker offers Auto and every embedded mascot", await evaluate(`document.querySelectorAll('input[name="agent_icon"]').length === state.app.avatars.length + 1`));
  await evaluate(`document.querySelector('input[name="agent_icon"][value="s-cushion"]').checked = true`);
  await evaluate(`(() => { const s = document.getElementById("agent-model-input"); s.value = AGENT_MODEL_OTHER; s.dispatchEvent(new Event("change", { bubbles: true })); document.getElementById("agent-model-custom").value = " gemini-4-neon "; })()`);
  await evaluate(`document.querySelector('input[name="agent_effort"][value="extra"]').checked = true`);
  await click("#agent-save-btn");
  await sleep(1200);
  check("model and effort saved, provider left automatic", await evaluate(`(() => {
    const a = state.app.agents.find((a) => a.id === "verifier");
    return a.model === "gemini-4-neon" && a.effort === "extra" && !a.provider;
  })()`));
  check("the chosen avatar is saved and shown", await evaluate(`(() => {
    const a = state.app.agents.find((a) => a.id === "verifier");
    return a.icon === "s-cushion" && resolveAvatarRole(a) === "cushion";
  })()`));
  await click("#bot-pill-btn");
  await sleep(300);
  check("the dialog shows the saved model and effort", await evaluate(`agentModelValue() === "gemini-4-neon" && document.getElementById("agent-form").elements.agent_effort.value === "extra" && document.getElementById("agent-provider-input").value === ""`));
  await evaluate(`(() => { const s = document.getElementById("agent-model-input"); s.value = AGENT_MODEL_OTHER; s.dispatchEvent(new Event("change", { bubbles: true })); document.getElementById("agent-model-custom").value = "--not-a-model"; })()`);
  await click("#agent-save-btn");
  await sleep(800);
  check("an unsafe model id is refused in the dialog", await evaluate(`!document.getElementById("agent-error").hidden && state.app.agents.find((a) => a.id === "verifier").model === "gemini-4-neon"`));
  await evaluate(`document.getElementById("agent-dialog").close()`);

	// A team that works in another folder; the dialog names a team already working in a folder.
	await click("#new-team-btn");
	await evaluate(`document.getElementById("team-folder-input").value = state.app.active_cell`);
	await evaluate(`checkTeamFolder()`);
	await sleep(600);
	check("team dialog names the team already in a folder", await evaluate(`!document.getElementById("team-folder-note").hidden && document.getElementById("team-folder-note").textContent.includes("Team Room")`));
	await evaluate(`document.getElementById("team-name-input").value = "Skills Crew"`);
	await evaluate(`document.getElementById("team-folder-input").value = state.app.active_cell + "/skills"`);
	await evaluate(`checkTeamFolder()`);
	await sleep(600);
	check("another folder is not shared", await evaluate(`document.getElementById("team-folder-note").hidden`));
	await click("#team-save-btn");
	await sleep(1200);
	check("team saved with its folder and its sidebar tooltip names it", await evaluate(`(() => { const el = document.querySelector('#channel-list [data-channel="skills-crew"]'); return Boolean(teamById("skills-crew")?.folder) && Boolean(el?.title.includes("Works in:")) && Boolean(el?.title.includes("skills")) && el?.querySelector(".channel-where")?.textContent === "skills"; })()`));

  // New agent as advisor, then remove it again.
  await click("#new-agent-btn");
  await evaluate(`document.getElementById("agent-name-input").value = "Risk Owl"`);
  await evaluate(`document.getElementById("agent-role-input").value = "Spots risks"`);
  await evaluate(`document.getElementById("agent-focus-input").value = "List risks first."`);
  await evaluate(`document.querySelector('input[name="agent_kind"][value="advisor"]').checked = true`);
  await evaluate(`document.getElementById("agent-provider-input").value = "claude-code"`);
  await click("#agent-save-btn");
  await sleep(1200);
  check("new advisor created", await evaluate(`state.app.agents.find((a) => a.name === "Risk Owl")?.kind === "advisor"`));
  await evaluate(`selectChannel(state.app.agents.find((a) => a.name === "Risk Owl").id)`);
  await sleep(600);
  // An agent with its own provider is not a demo chat, even with no key and no Cell CLI.
  check("own provider saved and its chat leaves demo mode", await evaluate(`state.app.agents.find((a) => a.name === "Risk Owl").provider === "claude-code" && resolvedBackend() !== "simulate"`));
  // In an agent's chat the model menu sets that agent only, effort included.
  await click("#composer-mode-btn");
  await sleep(1200);
  check("agent chat menu starts with the folder's main model", await evaluate(`document.querySelector(".model-row .row-title")?.textContent === "Folder's main model" && document.getElementById("model-menu-note").textContent.startsWith("For Risk Owl")`));
  await evaluate(`document.querySelector('#model-effort .effort-opt[data-effort="high"]')?.click()`);
  await sleep(800);
  check("effort picked in an agent's chat is saved to that agent only", await evaluate(`state.app.agents.find((a) => a.name === "Risk Owl").effort === "high" && !mainModel().effort`));
  await evaluate(`document.getElementById("model-search").dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }))`);
  await sleep(200);
  await click("#bot-pill-btn");
  await click("#agent-delete-btn");
  await sleep(200);
  await click("#confirm-ok-btn");
  await sleep(1200);
  check("agent removed, back in team room", await evaluate(`!state.app.agents.some((a) => a.name === "Risk Owl") && state.activeChannel === "crew"`));

  // Folder and Settings are two different dialogs.
  await click("#open-folder-settings-btn");
  await sleep(300);
  check("Folder opens the folder picker, not Settings", await evaluate(`document.getElementById("folder-dialog").open && !document.getElementById("settings-dialog").open && !!document.querySelector("#folder-dialog #cell-select")`));
  await shot("3a_folder");
  await click("#folder-close-btn");

  // The model chip opens the model menu, not Settings; Esc closes it.
  await click("#composer-mode-btn");
  await sleep(1200);
  check("model chip opens the model menu, not Settings", await evaluate(`!document.getElementById("model-menu").hidden && !document.getElementById("settings-dialog").open && document.getElementById("composer-mode-btn").getAttribute("aria-expanded") === "true"`));
  check("Demo is in the model menu", await evaluate(`[...document.querySelectorAll(".model-row")].some((r) => r.textContent.includes("Demo (offline)"))`));
  await shot("2c_model_menu");
  await evaluate(`document.getElementById("model-search").dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }))`);
  await sleep(200);
  check("Esc closes the model menu", await evaluate(`document.getElementById("model-menu").hidden`));
  // Optional: a fake OpenAI-compatible server (MODEL_FAKE_URL) checks picking a model with / and : in its id.
  const fakeUrl = process.env.MODEL_FAKE_URL;
  if (fakeUrl) {
    const connected = await evaluate(`fetch("/api/providers", { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ provider: "compatible", base_url: ${JSON.stringify(fakeUrl)} }) }).then((r) => r.ok)`);
    check("a compatible endpoint connects", connected);
    await click("#composer-mode-btn");
    await sleep(1200);
    await evaluate(`[...document.querySelectorAll(".model-row")].find((r) => r.textContent.includes("vendor/model:free"))?.click()`);
    await sleep(800);
    check("picking a model with / and : sets the chip", (await text("#composer-mode-label")).includes("vendor/model:free"));
    await click("#composer-mode-btn");
    await sleep(1200);
    await evaluate(`[...document.querySelectorAll(".model-row")].find((r) => r.textContent.includes("Demo (offline)"))?.click()`);
    await sleep(600);
    check("Demo can be picked again", (await text("#composer-mode-label")).startsWith("Demo"));
  }

  // Settings, from the gear at the foot of the rail: models tab and skills tab.
  check("the settings gear is visible in the rail", await evaluate(`document.querySelector('.side-rail [data-nav="settings"]').getBoundingClientRect().height > 0`));
  await click('.side-rail [data-nav="settings"]');
  await sleep(1200);
  check("Settings has no folder picker", await evaluate(`document.getElementById("settings-dialog").open && !document.querySelector("#settings-dialog #cell-select")`));
  check("Models tab lists the providers", await evaluate(`document.getElementById("stab-models").classList.contains("is-active") && document.querySelectorAll("#provider-list .provider-row").length >= 6`));
	check("OpenRouter offers Sign in", await evaluate(`Boolean(document.querySelector('[data-provider="openrouter"] [data-provider-sign-in]'))`));
  check("no BYOA wording in the UI", await evaluate(`!/BYOA/.test(document.body.innerText)`));
  await shot("3_settings");
  await click("#stabbtn-skills");
  await sleep(900);
  check("skill templates listed", await evaluate(`document.querySelectorAll(".template-item").length === 6`));
  await shot("4_skills");

  // Integrations: a fake MCP server on this machine that wants a bearer token.
  const { createServer } = await import("node:http");
  const authSeen = [];
  const mcp = createServer((req, res) => {
    let body = "";
    req.on("data", (c) => (body += c));
    req.on("end", () => {
      authSeen.push(req.headers.authorization || "");
      if (req.headers.authorization !== "Bearer smoke-token") return res.writeHead(401).end();
      const msg = JSON.parse(body || "{}");
      if (msg.id === undefined) return res.writeHead(202).end();
      const result =
        msg.method === "initialize"
          ? { protocolVersion: "2025-03-26", capabilities: { tools: {} }, serverInfo: { name: "fake", version: "1" } }
          : { tools: [
              { name: "lookup", description: "Looks things up. More.", annotations: { readOnlyHint: true }, inputSchema: { type: "object" } },
              { name: "write_note", description: "Writes a note.", inputSchema: { type: "object" } },
            ] };
      res.writeHead(200, { "content-type": "application/json", "mcp-session-id": "smoke" });
      res.end(JSON.stringify({ jsonrpc: "2.0", id: msg.id, result }));
    });
  });
  await new Promise((resolve) => mcp.listen(0, "127.0.0.1", resolve));
  const mcpUrl = `http://127.0.0.1:${mcp.address().port}/mcp`;
  const fakeServer = `state.app.config.mcp_servers.find((s) => s.name === "fake")`;
  await click("#stabbtn-integrations");
  await sleep(400);
  check("Integrations lists the apps and no servers yet", await evaluate(`document.querySelectorAll("#mcp-catalog .provider-row").length >= 9 && !document.getElementById("mcp-empty").hidden`));
  await evaluate(`(() => { const s = document.getElementById("mcp-search"); s.value = "hugging"; s.dispatchEvent(new Event("input")); })()`);
  check("app search filters the list", await evaluate(`document.querySelectorAll("#mcp-catalog .provider-row").length === 1`));
  await evaluate(`(() => { const s = document.getElementById("mcp-search"); s.value = ""; s.dispatchEvent(new Event("input")); })()`);
  await click("#mcp-add-btn");
  await evaluate(`(() => {
    const f = document.getElementById("mcp-form");
    f.mcp_name.value = "fake";
    f.mcp_url.value = ${JSON.stringify(mcpUrl)};
    f.mcp_auth.value = "bearer";
    f.dispatchEvent(new Event("change"));
    f.mcp_token.value = "smoke-token";
    f.requestSubmit();
  })()`);
  await sleep(2500);
  check(
    "custom server is added, tested and lists its tools",
    await evaluate(`document.querySelector("#mcp-server-list .status-pill")?.textContent === "Working"
      && document.querySelectorAll("#mcp-server-list .mcp-tools[open] input[type=checkbox]").length === 2`)
  );
  check(
    "the token stays in the vault: config names it, the page never shows it",
    await evaluate(`${fakeServer}.headers.Authorization === "Bearer {{SECRET:mcp_fake}}"
      && !JSON.stringify(state.app).includes("smoke-token") && !document.body.innerHTML.includes("smoke-token")`)
  );
  check("the server's read-only hint is shown but not ticked", await evaluate(`document.querySelector("#mcp-server-list .mcp-tools em") !== null && document.querySelectorAll("#mcp-server-list .mcp-tools input:checked").length === 0`));
  await evaluate(`document.querySelector('#mcp-server-list .mcp-tools input[value="lookup"]').checked = true`);
  await evaluate(`document.querySelector("#mcp-server-list [data-mcp-tools]").requestSubmit()`);
  await sleep(800);
  check("read-only tools are saved", await evaluate(`JSON.stringify(${fakeServer}.read_only_tools) === '["lookup"]'`));
  await shot("4b_integrations");
  await send("Emulation.setDeviceMetricsOverride", { width: 400, height: 800, deviceScaleFactor: 1, mobile: false });
  await sleep(300);
  await evaluate(`document.getElementById("mcp-server-list").scrollIntoView()`);
  check(
    "server row actions fit a narrow window",
    await evaluate(`[...document.querySelectorAll("#mcp-server-list .provider-actions button")].every((b) => {
      const r = b.getBoundingClientRect(), d = document.querySelector("#settings-dialog .settings-body").getBoundingClientRect();
      return r.right <= d.right + 1 && r.left >= d.left - 1;
    })`)
  );
  await shot("4c_integrations_narrow");
  await send("Emulation.clearDeviceMetricsOverride");
  await sleep(300);
  await click('[data-mcp-edit="fake"]');
  check("editing keeps the name and the current token", await evaluate(`document.getElementById("mcp-name").readOnly && document.getElementById("mcp-token").placeholder.startsWith("Leave blank")`));
  await evaluate(`document.getElementById("mcp-form").requestSubmit()`);
  await sleep(2000);
  check(
    "saving without a new token still signs in and keeps read-only tools",
    authSeen.at(-1) === "Bearer smoke-token" && (await evaluate(`document.querySelector("#mcp-server-list .status-pill")?.textContent === "Working" && ${fakeServer}.read_only_tools.length === 1`))
  );
  await click('[data-mcp-edit="fake"]');
  await evaluate(`(() => {
    const f = document.getElementById("mcp-form");
    f.mcp_url.value = ${JSON.stringify(mcpUrl.replace("127.0.0.1", "localhost"))};
    f.requestSubmit();
  })()`);
  await sleep(800);
  check("a kept token is not sent to a new host", await evaluate(`/another host/.test(document.getElementById("mcp-error").textContent) && ${fakeServer}.url === ${JSON.stringify(mcpUrl)}`));
  await click("#mcp-cancel-btn");
  // After a restart the vault is empty again.
  await evaluate(`api("/api/secrets/mcp_fake", { method: "DELETE" }).then(renderAppState)`);
  check(
    "a lost token shows Token needed",
    await evaluate(`document.querySelector("#mcp-server-list .status-pill").textContent === "Token needed"
      && document.querySelector('[data-mcp-edit="fake"]').textContent === "Add token"`)
  );
  await click('[data-mcp-edit="fake"]');
  await evaluate(`(() => { const f = document.getElementById("mcp-form"); f.mcp_token.value = "smoke-token"; f.requestSubmit(); })()`);
  await sleep(2000);
  check("entering the token again makes it work", await evaluate(`document.querySelector("#mcp-server-list .status-pill").textContent === "Working"`));
  await click('[data-mcp-remove="fake"]');
  await click("#confirm-ok-btn");
  await sleep(800);
  check("removing the server deletes its token", await evaluate(`!${fakeServer} && !state.app.secrets.some((s) => s.handle === "mcp_fake") && !document.getElementById("mcp-empty").hidden`));
  mcp.close();

  // Routines: create with the picker, edit, pause, run now, remove.
  await click("#stabbtn-routines");
  await sleep(500);
  check("Routines starts empty and names the time zone", await evaluate(`!document.getElementById("rt-empty").hidden && /local time \\(UTC/.test(document.getElementById("rt-zone").textContent)`));
  await click("#rt-add-btn");
  await evaluate(`(() => {
    const f = document.getElementById("rt-form");
    f.rt_name.value = "Morning check";
    f.rt_target.value = "verifier";
    f.rt_task.value = "Check that the activity log is intact.";
    f.rt_when.value = "custom";
    f.rt_cron.value = "0 25 * * *";
    f.dispatchEvent(new Event("change"));
  })()`);
  await sleep(700);
  check("a bad custom schedule is explained", await evaluate(`/out of bounds/.test(document.getElementById("rt-preview").textContent)`));
  await evaluate(`(() => {
    const f = document.getElementById("rt-form");
    f.rt_when.value = "weekly";
    f.rt_day.value = "1";
    f.rt_time.value = "08:30";
    f.dispatchEvent(new Event("change"));
  })()`);
  await sleep(700);
  check(
    "the picker previews in words with the next times",
    await evaluate(`/^Every Monday at 08:30 · next: .+, .+, .+/.test(document.getElementById("rt-preview").textContent)
      && document.getElementById("rt-cron").closest("[data-rt-when]").hidden`)
  );
  await evaluate(`document.getElementById("rt-form").requestSubmit()`);
  await sleep(800);
  check(
    "the routine is listed with its schedule, chat and next time",
    await evaluate(`(() => {
      const row = document.querySelector("#rt-list .provider-row");
      return row && row.textContent.includes("Every Monday at 08:30") && row.textContent.includes("Verifier")
        && row.textContent.includes("Next:") && row.querySelector(".status-pill").textContent === "On"
        && document.getElementById("rt-empty").hidden;
    })()`)
  );
  await click("[data-rt-edit]");
  check(
    "editing puts the schedule back into the picker",
    await evaluate(`(() => { const f = document.getElementById("rt-form");
      return f.rt_when.value === "weekly" && f.rt_day.value === "1" && f.rt_time.value === "08:30" && f.rt_name.value === "Morning check"; })()`)
  );
  await click("#rt-cancel-btn");
  await evaluate(`(() => { const t = document.querySelector("[data-rt-toggle]"); t.checked = false; t.dispatchEvent(new Event("change", { bubbles: true })); })()`);
  await sleep(600);
  check("switching a routine off pauses it", await evaluate(`document.querySelector("#rt-list .status-pill").textContent === "Paused" && state.app && routinesData.routines[0].enabled === false`));
  // No model and no CLI, so Run now fails fast and says why; the folder's CLI comes back after.
  const cliBefore = await evaluate(`JSON.stringify({ p: state.app.config.byoa_preset, b: state.app.config.byoa_binary || "" })`);
  await evaluate(`saveConfig({ byoa_preset: "custom", byoa_binary: "no-such-saydo-smoke-cli" })`);
  await sleep(500);
  await click("[data-rt-run]");
  await sleep(2500);
  check(
    "Run now sends the task to the chat and records the failed run",
    await evaluate(`(async () => {
      const chat = await api("/api/chats/verifier");
      const msgs = chat.messages || chat;
      const sent = msgs.some((m) => m.sender_name === "Routine · Morning check" && m.text.includes("activity log"));
      return sent && routinesData.routines[0].runs[0].status === "failed"
        && document.querySelector("#rt-list .rt-runs").textContent.includes("Run now");
    })()`)
  );
  await shot("4d_routines");
  const cli = JSON.parse(cliBefore);
  await evaluate(`saveConfig({ byoa_preset: ${JSON.stringify(cli.p)}, byoa_binary: ${JSON.stringify(cli.b)} })`);
  await sleep(400);
  await click("[data-rt-remove]");
  await click("#confirm-ok-btn");
  await sleep(600);
  check("removing the routine empties the list", await evaluate(`!document.getElementById("rt-empty").hidden && routinesData.routines.length === 0`));
  await click("#settings-close-btn");

  // Side panels, dark theme, team room.
  await click("#theme-toggle-btn");
  await evaluate(`selectChannel("crew")`);
  await evaluate(`setWorkspaceDrawer(true, "activity")`);
  await sleep(1200);
  check("activity log verifies", (await text("#ledger-status-line")).startsWith("Log intact"));
  await evaluate(`setWorkspaceDrawer(true, "map")`);
  await sleep(1200);
  check("the map draws calm data colours, short model names and no sideways scroll", await evaluate(`(() => {
    const red = ["#dc2626", "#df4939", "#ff2d38", "#ff5a63"];
    const strokes = [...document.querySelectorAll("#viz-topology-svg rect, #viz-topology-svg path")].map((el) => (el.getAttribute("stroke") || "").toLowerCase());
    const fills = [...document.querySelectorAll("#viz-cache-svg rect")].map((el) => (el.getAttribute("fill") || "").toLowerCase());
    const wrap = document.querySelector("#viz-tier-tbody").closest(".table-wrap");
    return strokes.length > 0 && !strokes.some((c) => red.includes(c)) && !fills.some((c) => red.includes(c) || c === "#c2410c")
      && wrap.scrollWidth <= wrap.clientWidth
      && [...document.querySelectorAll("#viz-tier-tbody td[title]")].every((td) => !td.textContent.includes("-2025"));
  })()`));
  await evaluate(`setWorkspaceDrawer(true, "canvas")`);
  await sleep(600);
  await click("#dream-btn");
  await sleep(1200);
  console.log("tidy output:", (await text("#dream-output") || "").split("\n")[0]);
  const notesBefore = await evaluate(`document.querySelectorAll("[data-forget-note]").length`);
  await click("[data-forget-note]");
  await sleep(900);
  check("Forget removes one note", notesBefore > 0 && (await evaluate(`document.querySelectorAll("[data-forget-note]").length`)) === notesBefore - 1);
  await shot("5_dark_team");

  // Clear chat.
  await evaluate(`selectChannel("verifier")`);
  await sleep(600);
  await click("#clear-chat-btn");
  await click("#confirm-ok-btn");
  await sleep(900);
  check("clear chat empties the chat", await evaluate(`Boolean(document.querySelector(".empty-stage"))`));
  check(
    "an empty chat asks what to work on and Plan a goal ticks Plan first",
    await evaluate(`(() => {
      const hero = document.querySelector(".hero-card");
      hero.querySelector("[data-plan-goal]").click();
      const ticked = document.getElementById("opt-plan").checked;
      document.getElementById("opt-plan").checked = false;
      return hero.textContent.includes("What should Verifier work on?") && ticked;
    })()`)
  );
  // Attach a file: it is copied into uploads, listed above the box and named in the message.
  await evaluate(`attachFiles([new File(["alpha\\nbeta\\n"], "my notes.txt")])`);
  await sleep(600);
  check("an attached file is listed above the message box", await evaluate(`document.getElementById("attach-strip").textContent.includes("uploads/my_notes.txt")`));
  await evaluate(`document.getElementById("chat-input").value = "Summarise the attached notes"`);
  await evaluate(`document.getElementById("chat-form").requestSubmit()`);
  await sleep(2500);
  check(
    "the message names the attached file and the list is cleared",
    await evaluate(`document.querySelector(".msg-row.is-user .msg-body").textContent.includes("Attached in the work folder: uploads/my_notes.txt")
      && document.getElementById("attach-strip").classList.contains("is-hidden")`)
  );
  check(
    "messages are dated and offer Copy, and Edit as new refills the box",
    await evaluate(`(() => {
      const dated = document.querySelector(".day-sep").textContent === "Today";
      const tools = document.querySelectorAll("[data-copy-msg]").length === document.querySelectorAll(".msg-row").length;
      document.querySelector("[data-edit-new]").click();
      const input = document.getElementById("chat-input");
      const refilled = input.value.startsWith("Summarise the attached notes");
      input.value = "";
      return dated && tools && refilled;
    })()`)
  );
  check(
    "the sidebar shows the last message and the filter narrows the list",
    await evaluate(`(() => {
      const filter = document.getElementById("channel-filter");
      const tip = document.querySelector('[data-channel="verifier"]').title;
      filter.value = "archit";
      filter.dispatchEvent(new Event("input"));
      const narrowed = document.querySelectorAll("#channel-list [data-channel]").length === 1;
      filter.value = "";
      filter.dispatchEvent(new Event("input"));
      return tip.startsWith("Checks the work and runs the tests\\n") && tip.includes("\\nLast: ") && narrowed && document.querySelectorAll("#channel-list [data-channel]").length > 1;
    })()`)
  );
  await shot("4b_attached");
  await click("#theme-toggle-btn");

  // A declined plan is closed and nothing waits for approval.
  await evaluate(`selectChannel("architect")`);
  await sleep(500);
  await evaluate(`document.getElementById("opt-plan").checked = true`);
  await evaluate(`document.getElementById("chat-input").value = "Rework the cache"`);
  await evaluate(`document.getElementById("chat-form").requestSubmit()`);
  await sleep(2500);
  await click("[data-decline-plan]");
  await sleep(1200);
  check(
    "a declined plan is closed",
    await evaluate(`Boolean(document.querySelector(".msg-system.is-note"))
      && !document.querySelector("[data-approve-plan]")
      && document.querySelector(".is-plan .badge").textContent === "Declined"
      && state.app.plans_waiting.length === 0
      && !document.querySelector(".is-plan .plan-fold").open`)
  );
  await evaluate(`document.getElementById("room-activity").open = true`);
  check("open room activity shows mascots; the collapsed strip keeps flat badges", await evaluate(`document.querySelectorAll("#activity-list .avatar img").length > 0
    && document.querySelectorAll("#member-stack .avatar img").length === 0 && document.querySelectorAll("#member-stack .avatar-s").length > 0`));
  await shot("5a_declined");
  await evaluate(`document.getElementById("room-activity").open = false`);

  // Team Room: plan with two agents, then approve with a second opinion.
  await evaluate(`selectChannel("crew")`);
  await sleep(500);
  await evaluate(`document.getElementById("opt-plan").checked = true`);
  await evaluate(`document.getElementById("chat-input").value = "@verifier @researcher check the build"`);
  await evaluate(`document.getElementById("chat-form").requestSubmit()`);
  await sleep(2500);
  check("team room plans are marked", await evaluate(`document.querySelectorAll("#chat-messages .badge-plan").length === 2`));
  await evaluate(`document.getElementById("opt-review").checked = true`);
  await click("[data-approve-plan]");
  await sleep(3000);
  check(
    "team room approval reaches both planners and gets one review",
    await evaluate(`document.querySelectorAll("#chat-messages .msg-row").length === 7
      && document.querySelectorAll("#chat-messages .is-review").length === 1
      && !document.querySelector("[data-approve-plan]")`)
  );
  await evaluate(`document.getElementById("opt-review").checked = false`);
  check(
    "with the side panel open the message box keeps its options, model and Send on one row",
    await evaluate(`(() => {
      // A long model name must shorten, not push the buttons onto a new row.
      const label = document.getElementById("composer-mode-label");
      const before = label.textContent;
      label.textContent = "Gemini 3.1 Pro Preview with a very long name";
      const mid = (sel) => { const r = document.querySelector(sel).getBoundingClientRect(); return r.top + r.height / 2; };
      const ok = state.workspaceOpen && Math.abs(mid("#attach-btn") - mid("#chat-send-btn")) < 6 && Math.abs(mid("#composer-mode-btn") - mid("#chat-send-btn")) < 6
        && label.scrollWidth > label.clientWidth;
      label.textContent = before;
      return ok;
    })()`)
  );
  await evaluate(`document.getElementById("main-content").scrollTop = 0`);
  await sleep(200);
  await shot("5c_jump_latest");
  check(
    "Jump to latest shows only while reading further up",
    await evaluate(`(async () => {
      const btn = document.getElementById("jump-latest-btn");
      const shown = !btn.hidden;
      btn.click();
      await new Promise((r) => setTimeout(r, 900));
      return shown && btn.hidden && chatAtEnd();
    })()`)
  );
  await shot("5b_team_plan");
  check(
    "Jump to latest sits at the right edge and the chat keeps room under its last line",
    await evaluate(`(() => {
      const btn = getComputedStyle(document.getElementById("jump-latest-btn"));
      return btn.left === "auto" && parseFloat(getComputedStyle(document.querySelector(".chat-scroll")).paddingBottom) >= 40;
    })()`)
  );
  check(
    "the obsidian menu has a dark scrollbar and dark status tints",
    await evaluate(`getComputedStyle(document.getElementById("channel-list")).scrollbarColor.startsWith("rgb(39, 39, 42)")
      && getComputedStyle(document.getElementById("stat-api-key")).backgroundColor === "rgba(22, 163, 74, 0.16)"`)
  );

  // A chat that waits for its reply does not block another chat.
  check(
    "another chat stays usable while one waits",
    await evaluate(`(selectChannel("verifier"), sendMessage("one"), selectChannel("researcher"),
      state.busy.has("verifier") && !document.getElementById("chat-send-btn").disabled && Boolean(document.querySelector(".busy-dot")))`)
  );
  await sleep(2000);
  check("the waiting chat finished", await evaluate(`state.busy.size === 0 && !document.querySelector(".busy-dot")`));

  // A receipt the person has open stays open when a reply lands, in another chat or in its own.
  const receiptOpen = `document.querySelector("#chat-messages .msg-row[data-msg] details.receipt").open`;
  await evaluate(`selectChannel("verifier")`);
  await sleep(500);
  await evaluate(`(${receiptOpen} = true, sendMessage("two", { channel: "researcher" }))`);
  await sleep(2500);
  check("a reply in another chat leaves an open receipt open", await evaluate(`${receiptOpen} && state.busy.size === 0`));
  await evaluate(`sendMessage("three")`);
  await sleep(2500);
  check("a reply in its own chat leaves an open receipt open", await evaluate(`${receiptOpen} && state.busy.size === 0`));

  // Voice reads a reply once: from the live answer step, not again when the reply returns.
  check(
    "voice reads the reply once, before the chat reloads",
    await evaluate(`(async () => {
      const real = state.voiceSpeakFn;
      const spoken = [];
      // Recorded with whether the turn was still running: the live answer comes before the end.
      state.voiceSpeakFn = (text, opts) => { if (!opts?.isThought) spoken.push([text, state.busy.has(state.activeChannel)]); };
      await sendMessage("four");
      state.voiceSpeakFn = real;
      return spoken.length === 1 && spoken[0][0].length > 0 && spoken[0][1];
    })()`)
  );

	// Talking over the agent: its own echo is ignored, "stop" interrupts, other words queue behind a
	// running turn or cut the speech.
	check(
		"voice barge-in ignores echo, stops, queues and cuts in",
		await evaluate(`(() => {
			const opts = (busy) => ({ busy, isEcho: (p) => p === "outlook is open", wakeCommand: (p) => p, isInterrupt: (p) => p === "stop" });
			return voiceBargeIn(["outlook is open"], opts(false)).action === "ignore"
				&& voiceBargeIn(["stop"], opts(true)).action === "interrupt"
				&& voiceBargeIn(["open teams"], opts(true)).heard === "open teams"
				&& voiceBargeIn(["open teams"], opts(true)).action === "queue"
				&& voiceBargeIn(["open teams"], opts(false)).action === "barge"
				&& voiceBargeIn([], opts(false)).action === "ignore";
		})()`)
	);

  // Narrow layout, with the side panel closed so the chat itself is measured.
  await evaluate(`setWorkspaceDrawer(false)`);
  await send("Emulation.setDeviceMetricsOverride", { width: 390, height: 800, deviceScaleFactor: 2, mobile: true });
  await send("Emulation.setTouchEmulationEnabled", { enabled: true });
  await sleep(500);
  // A chat with messages, so Clear chat is offered.
  await evaluate(`selectChannel("researcher")`);
  await sleep(400);
  await evaluate(`sendMessage("hello")`);
  await sleep(1500);
  check(
    "controls fit in 390 px",
    await evaluate(`["#mobile-menu-btn", "#bot-pill-btn", "#clear-chat-btn", "#workspace-toggle-btn", "#theme-toggle-btn", "#chat-input", "#chat-send-btn"]
      .map((sel) => document.querySelector(sel))
      .every((el) => { const r = el.getBoundingClientRect(); return el.offsetParent !== null && r.width > 0 && r.left >= 0 && r.right <= window.innerWidth; })`)
  );
  check(
    "on a touch screen the buttons are at least 44 px tall",
    await evaluate(`matchMedia("(pointer: coarse)").matches
      && ["#chat-send-btn", "#voice-btn", "#workspace-toggle-btn", "#theme-toggle-btn", "#mobile-menu-btn"]
        .every((sel) => document.querySelector(sel).getBoundingClientRect().height >= 44)`)
  );
  check("room activity fits in 390 px", await evaluate(`(() => { const el = document.getElementById("room-activity"); el.open = true; const ok = el.scrollWidth <= window.innerWidth && document.documentElement.scrollWidth <= window.innerWidth; el.open = false; return ok; })()`));
  check(
    "top bar controls do not overlap at 390 px",
    await evaluate(`(() => {
      // The menu button and panel controls sit in the top bar, the title and Clear chat in the
      // chat card below it: no two of them may cover each other.
      const rects = ["#mobile-menu-btn", "#active-channel-title", "#clear-chat-btn", "#workspace-toggle-btn", "#theme-toggle-btn"]
        .map((sel) => document.querySelector(sel).getBoundingClientRect());
      const apart = (a, b) => a.right <= b.left + 0.5 || b.right <= a.left + 0.5 || a.bottom <= b.top + 0.5 || b.bottom <= a.top + 0.5;
      return rects.every((a, i) => rects.every((b, j) => j <= i || apart(a, b)));
    })()`)
  );
  await shot("6_mobile");
  // The same receipt in the dark theme at 390 px.
  await click("#theme-toggle-btn");
  await evaluate(showSample);
  await sleep(300);
  check("a receipt with hashes fits in 390 px", await evaluate(`document.documentElement.scrollWidth <= window.innerWidth`));
  await shot("6b_mobile_receipt_dark");
  await evaluate(`document.getElementById("sample-receipt").remove()`);
  await click("#theme-toggle-btn");
  await click("#mobile-menu-btn");
  await sleep(300);
  check("the open menu makes the chat behind it inert", await evaluate(`document.querySelector(".center-stage").inert`));
  await shot("7_mobile_menu");
  await evaluate(`document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }))`);
  await sleep(200);
  check("Esc closes the menu, frees the chat and returns focus to the menu button", await evaluate(`!document.querySelector(".center-stage").inert && document.activeElement.id === "mobile-menu-btn"`));
} catch (err) {
  errors.push(`driver: ${err.message}`);
} finally {
  console.log(errors.length ? `ERRORS:\n${errors.join("\n")}` : "no page errors");
  ws?.close();
  proc.kill();
  process.exit(errors.length ? 1 : 0);
}
