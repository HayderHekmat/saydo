// UI smoke test. Drives a running Valence UI in headless Chrome over the DevTools protocol:
// clicks through the main flows, saves screenshots, and exits 1 on any page error or failed
// check. Needs Node 22+ (built-in WebSocket) and Chrome or Edge. No npm packages.
//
// Run it against a fresh folder in demo mode (no API key):
//   cargo run -p valence-cli -- ui --port 8791 --dir ./tmp-smoke-cell --no-open
//   node scripts/ui-smoke.mjs "<path to chrome>" http://127.0.0.1:8791 ./tmp-smoke-out
import { spawn } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { setTimeout as sleep } from "node:timers/promises";

const [chrome, base, outDir] = process.argv.slice(2);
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

try {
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
    }
  });
  await send("Runtime.enable");
  await send("Page.enable");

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
  await shot("1_plan");
  await evaluate(`document.getElementById("opt-review").checked = true`);
  await click("[data-approve-plan]");
  await sleep(3000);
  check("approve with second opinion adds answer and review", await evaluate(`document.querySelectorAll(".msg-row").length === 5 && Boolean(document.querySelector(".is-review"))`));
  check("approve button gone after approval", await evaluate(`!document.querySelector("[data-approve-plan]")`));

  // Chat text is untrusted: markup must show as text, Markdown bold must still render.
  await evaluate(`document.getElementById("opt-review").checked = false`);
  await evaluate(`document.getElementById("chat-input").value = '<img src=x onerror="window.__xss=1"> **bold**'`);
  await evaluate(`document.getElementById("chat-form").requestSubmit()`);
  await sleep(2500);
  check("markup in chat stays text", await evaluate(`window.__xss === undefined && !document.querySelector("#chat-messages img")`));
  check("bold renders", await evaluate(`Boolean(document.querySelector("#chat-messages .is-user strong"))`));

  // Edit the agent from the top bar.
  await click("#bot-pill-btn");
  await sleep(300);
  console.log("agent dialog:", await text("#agent-dialog-title"), "| icons:", await evaluate(`document.querySelectorAll(".icon-choice").length`));
  await shot("2_agent_dialog");
  await evaluate(`document.querySelector('input[name="agent_icon"][value="flask"]').checked = true`);
  await click("#agent-save-btn");
  await sleep(1200);
  check("icon change saved", await evaluate(`state.app.agents.find((a) => a.id === "verifier").icon === "flask"`));

  // New agent as advisor, then remove it again.
  await click("#new-agent-btn");
  await evaluate(`document.getElementById("agent-name-input").value = "Risk Owl"`);
  await evaluate(`document.getElementById("agent-role-input").value = "Spots risks"`);
  await evaluate(`document.getElementById("agent-focus-input").value = "List risks first."`);
  await evaluate(`document.querySelector('input[name="agent_kind"][value="advisor"]').checked = true`);
  await click("#agent-save-btn");
  await sleep(1200);
  check("new advisor created", await evaluate(`state.app.agents.find((a) => a.name === "Risk Owl")?.kind === "advisor"`));
  await evaluate(`selectChannel(state.app.agents.find((a) => a.name === "Risk Owl").id)`);
  await sleep(600);
  await click("#bot-pill-btn");
  await click("#agent-delete-btn");
  await sleep(200);
  await click("#confirm-ok-btn");
  await sleep(1200);
  check("agent removed, back in team room", await evaluate(`!state.app.agents.some((a) => a.name === "Risk Owl") && state.activeChannel === "crew"`));

  // Settings: general tab and skills tab.
  await click("#open-settings-btn");
  await sleep(400);
  await shot("3_settings");
  await click("#stabbtn-skills");
  await sleep(900);
  check("skill templates listed", await evaluate(`document.querySelectorAll(".template-item").length === 6`));
  await shot("4_skills");
  await click("#settings-close-btn");

  // Side panels, dark theme, team room.
  await click("#theme-toggle-btn");
  await evaluate(`selectChannel("crew")`);
  await evaluate(`setWorkspaceDrawer(true, "activity")`);
  await sleep(1200);
  check("activity log verifies", (await text("#ledger-status-line")).startsWith("Log intact"));
  await evaluate(`setWorkspaceDrawer(true, "canvas")`);
  await sleep(600);
  await click("#dream-btn");
  await sleep(1200);
  console.log("tidy output:", (await text("#dream-output") || "").split("\n")[0]);
  await shot("5_dark_team");

  // Clear chat.
  await evaluate(`selectChannel("verifier")`);
  await sleep(600);
  await click("#clear-chat-btn");
  await click("#confirm-ok-btn");
  await sleep(900);
  check("clear chat empties the chat", await evaluate(`Boolean(document.querySelector(".empty-stage"))`));
  await click("#theme-toggle-btn");

  // Team room: plan with two agents, then approve with a second opinion.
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
  await shot("5b_team_plan");

  // A chat that waits for its reply does not block another chat.
  check(
    "another chat stays usable while one waits",
    await evaluate(`(selectChannel("verifier"), sendMessage("one"), selectChannel("researcher"),
      state.busy.has("verifier") && !document.getElementById("chat-send-btn").disabled && Boolean(document.querySelector(".busy-dot")))`)
  );
  await sleep(2000);
  check("the waiting chat finished", await evaluate(`state.busy.size === 0 && !document.querySelector(".busy-dot")`));

  // Narrow layout, with the side panel closed so the chat itself is measured.
  await evaluate(`setWorkspaceDrawer(false)`);
  await send("Emulation.setDeviceMetricsOverride", { width: 390, height: 800, deviceScaleFactor: 2, mobile: true });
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
    "top bar controls do not overlap at 390 px",
    await evaluate(`(() => {
      const rects = ["#mobile-menu-btn", "#active-channel-title", "#clear-chat-btn", "#workspace-toggle-btn", "#theme-toggle-btn"]
        .map((sel) => document.querySelector(sel).getBoundingClientRect());
      return rects.every((r, i) => i === 0 || rects[i - 1].right <= r.left + 0.5);
    })()`)
  );
  await shot("6_mobile");
  await click("#mobile-menu-btn");
  await sleep(300);
  await shot("7_mobile_menu");
} catch (err) {
  errors.push(`driver: ${err.message}`);
} finally {
  console.log(errors.length ? `ERRORS:\n${errors.join("\n")}` : "no page errors");
  ws?.close();
  proc.kill();
  process.exit(errors.length ? 1 : 0);
}
