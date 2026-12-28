// Regenerates the README screenshots and the demo GIF from a running Saydo UI in demo mode.
// Needs Node 22+, Chrome or Edge, and Python with Pillow (for the GIF only).
//
//   cargo run -p saydo-cli -- ui --port 8792 --dir ./demo-project --no-open
//   node scripts/readme-media.mjs "<path to chrome>" http://127.0.0.1:8792 docs/img
//
// Writes team-room.png, plan.png, receipt.png and demo.gif into the output folder.
import { spawn, spawnSync } from "node:child_process";
import { mkdirSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";

const [chrome, base, outArg] = process.argv.slice(2);
const out = resolve(outArg);
const work = join(tmpdir(), `saydo-readme-media-${process.pid}`);
const frameDir = join(work, "frames");
mkdirSync(frameDir, { recursive: true });
const port = 9335;
const proc = spawn(chrome, [
	"--headless=new",
	"--disable-gpu",
	"--hide-scrollbars",
	`--remote-debugging-port=${port}`,
	`--user-data-dir=${join(work, "profile")}`,
	"--window-size=1280,800",
	"about:blank",
]);

let url;
for (let i = 0; i < 60 && !url; i++) {
	try {
		url = (await (await fetch(`http://127.0.0.1:${port}/json`)).json()).find((t) => t.type === "page")?.webSocketDebuggerUrl;
	} catch {
		// The browser is still starting.
	}
	if (!url) await sleep(250);
}
if (!url) throw new Error("browser did not start");
const ws = new WebSocket(url);
await new Promise((r) => ws.addEventListener("open", r));
let nextId = 1;
const pending = new Map();
ws.addEventListener("message", (ev) => {
	const msg = JSON.parse(ev.data);
	pending.get(msg.id)?.(msg);
	pending.delete(msg.id);
});
const send = (method, params = {}) =>
	new Promise((r) => {
		const id = nextId++;
		pending.set(id, r);
		ws.send(JSON.stringify({ id, method, params }));
	});
const evaluate = async (expression) => (await send("Runtime.evaluate", { expression, returnByValue: true })).result?.result?.value;
const png = async () => Buffer.from((await send("Page.captureScreenshot", { format: "png" })).result.data, "base64");
const still = async (name) => writeFileSync(join(out, name), await png());

const frames = [];
const frame = async (ms) => {
	const file = join(frameDir, `${String(frames.length).padStart(3, "0")}.png`);
	writeFileSync(file, await png());
	frames.push({ file, ms });
};
const typeInto = async (text) => {
	// A few frames of typing, not one per character: keeps the GIF small.
	const steps = 6;
	for (let i = 1; i <= steps; i++) {
		await evaluate(`(() => { const el = document.getElementById("chat-input"); el.value = ${JSON.stringify(text)}.slice(0, ${Math.ceil((text.length * i) / steps)}); el.dispatchEvent(new Event("input", { bubbles: true })); })()`);
		await frame(i === steps ? 700 : 120);
	}
};
const openChannel = async (id) => {
	await evaluate(`document.querySelector('[data-channel="${id}"]').click()`);
	await sleep(600);
};

try {
	await send("Emulation.setDeviceMetricsOverride", { width: 1280, height: 800, deviceScaleFactor: 1, mobile: false });
	await send("Page.navigate", { url: base });
	for (let i = 0; i < 60; i++) {
		if (await evaluate(`typeof state === "object" && Boolean(state.app)`)) break;
		await sleep(250);
	}
	await sleep(800);
	// Capture the README media in the matte dark theme with Demo (offline) active so plans/replies complete deterministically.
	await evaluate(`(() => {
		document.documentElement.dataset.theme = "dark";
		localStorage.setItem("saydo_theme", "dark");
		document.getElementById("composer-mode-btn")?.click();
	})()`);
	await sleep(300);
	await evaluate(`(() => {
		const demoOpt = Array.from(document.querySelectorAll("#model-list [role='option'], #model-list button")).find((el) => /demo/i.test(el.textContent || ""));
		if (demoOpt) demoOpt.click();
		else document.getElementById("composer-mode-btn")?.click();
	})()`);
	await sleep(600);

	// Team Room, opening screen.
	await still("team-room.png");
	await frame(1800);

	// The menu switcher.
	for (const tab of ["tools", "cell", "chats"]) {
		await evaluate(`document.getElementById("sbtab-${tab}").click()`);
		await sleep(250);
		await frame(1100);
	}

	// Several agents answer one request side by side.
	await typeInto("@researcher @verifier check this folder together");
	await evaluate(`document.getElementById("chat-form").requestSubmit()`);
	await sleep(400);
	await frame(900);
	await sleep(2600);
	await frame(2400);

	// Plan first with one agent, then approve.
	await openChannel("verifier");
	await evaluate(`document.getElementById("opt-plan").checked = true`);
	await frame(700);
	await typeInto("Check the README for broken links");
	await evaluate(`document.getElementById("chat-form").requestSubmit()`);
	await sleep(400);
	await frame(900);
	for (let i = 0; i < 40; i++) {
		if (await evaluate(`Boolean(document.querySelector("[data-approve-plan]"))`)) break;
		await sleep(250);
	}
	await still("plan.png");
	await frame(2600);
	await evaluate(`document.querySelector("[data-approve-plan]").click()`);
	await sleep(400);
	await frame(900);
	await sleep(2800);
	await frame(2400);

	// A receipt with a file change, shown with sample data (the demo agent writes no file).
	await evaluate(`(() => {
		const box = document.createElement("div");
		box.id = "sample-receipt";
		box.className = "msg-main";
		box.innerHTML = receiptHtml({ tier_trajectory: ["carbon"], cost_usd: 0.0021, tool_events: ["fs.write notes/todo.md ok", "shell.exec cargo test ok"], receipts: [
			{ kind: "file", path: "notes/todo.md", before_sha256: "6e66e366f0aefb84ad8110afcd9b2245702c643c831edf8316ff048fec739d2e", after_sha256: "3da84e03a46649da87a592588cd70e204eee956ff4c1d1b75ddd108b3fe630e4", ledger_seq: 12, diff: "@@ -1,4 +1,4 @@\\n # Todo\\n-- [ ] fix the links\\n+- [x] fix the links\\n - [ ] ship" },
			{ kind: "command", command: "cargo test", exit_code: 0, ledger_seq: 14 }] });
		document.getElementById("chat-messages").append(box);
		box.querySelectorAll("details").forEach((d) => (d.open = true));
		scrollChatToEnd();
	})()`);
	await sleep(400);
	await still("receipt.png");
	await frame(3200);

	writeFileSync(join(work, "frames.json"), JSON.stringify(frames));
	const py = spawnSync(
		"python",
		[
			"-I",
			"-c",
			`import json, sys
from PIL import Image
frames = json.load(open(sys.argv[1]))
imgs = [Image.open(f["file"]).convert("RGB").resize((960, 600), Image.LANCZOS) for f in frames]
pal = [im.quantize(colors=128, method=Image.Quantize.MEDIANCUT, dither=Image.Dither.NONE) for im in imgs]
pal[0].save(sys.argv[2], save_all=True, append_images=pal[1:], duration=[f["ms"] for f in frames], loop=0, optimize=True)`,
			join(work, "frames.json"),
			join(out, "demo.gif"),
		],
		{ stdio: "inherit" }
	);
	if (py.status !== 0) throw new Error("GIF build failed (is Pillow installed?)");
	console.log(`wrote ${frames.length} frames to ${join(out, "demo.gif")}`);
} finally {
	ws.close();
	const exited = new Promise((r) => proc.once("exit", r));
	proc.kill();
	await exited;
	// The browser's helper processes can hold the profile a moment longer.
	rmSync(work, { recursive: true, force: true, maxRetries: 10, retryDelay: 300 });
}
