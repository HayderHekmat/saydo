// Drives one or more running Saydo UIs (for example, one per sandboxed folder) over HTTP:
// creates two teams in each, sends a demo-mode message to every team room at the same time,
// and switches the folder and back. No API key and no npm packages needed.
//
//   node sbx-kit/test.mjs <token> <switch-to-folder> http://127.0.0.1:18787 [http://127.0.0.1:18788 ...]
//
// <switch-to-folder> is a writable path inside the sandbox. On the first UI only, the check
// creates a team that works there (needs the team "Works in" folder, branch saydo-team-folders),
// then selects that folder and the original one again. Pass - to skip both checks.
const [token, switchTo, ...bases] = process.argv.slice(2);
if (!token || !switchTo || bases.length === 0) {
	console.error("usage: node sbx-kit/test.mjs <token> <switch-to-folder|-> <base-url>...");
	process.exit(2);
}

let failed = 0;
function check(label, ok, detail = "") {
	console.log(`${ok ? "PASS" : "FAIL"} ${label}${ok || !detail ? "" : `: ${detail}`}`);
	if (!ok) failed++;
}

async function api(base, path, body) {
	const res = await fetch(base + path, {
		method: body === undefined ? "GET" : "POST",
		headers: { authorization: `Bearer ${token}`, "content-type": "application/json" },
		body: body === undefined ? undefined : JSON.stringify(body),
	});
	const text = await res.text();
	if (!res.ok) throw new Error(`${path}: HTTP ${res.status} ${text.slice(0, 200)}`);
	return JSON.parse(text);
}

async function teamsIn(base) {
	const unauth = await fetch(base + "/api/state");
	check(`${base} refuses a request without the token`, unauth.status === 401 || unauth.status === 403, `HTTP ${unauth.status}`);

	const state = await api(base, "/api/state");
	const cell = state.cell ?? state.cell_path ?? state.active_cell;
	check(`${base} answers /api/state`, true);

	const agents = await api(base, "/api/agents");
	check(`${base} has at least two agents`, agents.length >= 2, `${agents.length}`);
	const ids = agents.map((a) => a.id);

	const suffix = Date.now().toString(36);
	const names = [`alpha-${suffix}`, `beta-${suffix}`];
	for (const [i, name] of names.entries()) {
		await api(base, "/api/teams", { name, member_ids: i === 0 ? ids.slice(0, 2) : ids.slice(-2) });
	}
	const teams = await api(base, "/api/teams");
	const made = teams.filter((t) => names.includes(t.id));
	check(`${base} created two teams`, made.length === 2, JSON.stringify(teams.map((t) => t.id)));

	const replies = await Promise.all(
		made.map((t) => api(base, `/api/chats/${t.id}/send`, { message: `Hello ${t.id}, list this folder`, simulate: true })),
	);
	for (const [i, reply] of replies.entries()) {
		const answers = reply.messages.filter((m) => m.role !== "user");
		check(`${base} team ${made[i].id} answered in its room`, answers.length >= 1, JSON.stringify(reply).slice(0, 200));
	}
	return cell;
}

const cells = [];
for (const base of bases) {
	try {
		cells.push(await teamsIn(base));
	} catch (err) {
		check(`${base} reachable and working`, false, err.message);
	}
}
if (cells.length === bases.length && bases.length > 1) {
	check("each UI works in its own folder", new Set(cells).size === cells.length, JSON.stringify(cells));
}

if (switchTo !== "-" && cells[0]) {
	try {
		// A team on the first UI that works in the other folder logs its run there.
		const id = `away-${Date.now().toString(36)}`;
		await api(bases[0], "/api/teams", { name: id, folder: switchTo });
		const reply = await api(bases[0], `/api/chats/${id}/send`, { message: "List this folder", simulate: true });
		check(`${bases[0]} team ${id} answered from ${switchTo}`, reply.messages.some((m) => m.role !== "user"));
		await api(bases[0], "/api/cell/select", { path: switchTo });
		const ledger = await api(bases[0], "/api/ledger");
		await api(bases[0], "/api/cell/select", { path: cells[0] });
		check(`team ${id} logged its run in ${switchTo}`, JSON.stringify(ledger).includes(`${id}-dispatch`), JSON.stringify(ledger).slice(0, 200));
	} catch (err) {
		check(`${bases[0]} team works in ${switchTo}`, false, err.message);
	}
	try {
		const moved = await api(bases[0], "/api/cell/select", { path: switchTo });
		const back = await api(bases[0], "/api/cell/select", { path: cells[0] });
		check(`${bases[0]} switches folder and back`, JSON.stringify(moved) !== JSON.stringify(back));
	} catch (err) {
		check(`${bases[0]} switches folder to ${switchTo}`, false, err.message);
	}
}

console.log(failed ? `${failed} check(s) failed` : "all checks passed");
process.exit(failed ? 1 : 0);
