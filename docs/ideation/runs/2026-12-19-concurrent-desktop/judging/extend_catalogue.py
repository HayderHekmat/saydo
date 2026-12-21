# Appends the 2026-12-19 atoms to docs/ideation/catalogue.json and catalogue.md. Run once:
# python -I extend_catalogue.py <docs/ideation dir>
import json, sys
from pathlib import Path

root = Path(sys.argv[1])
cat_path = root / "catalogue.json"
cat = json.loads(cat_path.read_text(encoding="utf-8"))
old_atoms = json.dumps(cat["atoms"][:55])
assert len(cat["atoms"]) == 55, "already extended"

cat["domain"] += (" Extended 2026-12-19 for concurrent multi-task desktop control and lower latency:"
	" one prompt split into parallel activities, several agents on one Windows 11 desktop, per-agent isolation,"
	" lower end-to-end latency. Extra hard constraints: one physical cursor and one keyboard focus per desktop,"
	" no unsafe Rust, no administrator rights, the user can always stop.")

cat["sources"] += [
	{"id": "S23", "ref": "crates/valence-tools/src/computer_tool.rs (input lease, desktop metadata cache, speculative screenshot, dry-run), read 2026-12-19", "type": "spec", "actor": "team"},
	{"id": "S24", "ref": "crates/valence-tools/src/fast_command.rs and crates/valence-gemini/src/decision.rs, read 2026-12-19", "type": "spec", "actor": "team"},
	{"id": "S25", "ref": "crates/valence-tools/src/cursor_overlay.rs (warm helper process over stdin), read 2026-12-19", "type": "spec", "actor": "team"},
	{"id": "S26", "ref": "github.com/walidboulanouar/freefall, MIT (task brief 2026-12-19, no web lookup)", "type": "product", "actor": "freefall"},
	{"id": "S27", "ref": "window managers and the X11 protocol (grabs, focus-stealing prevention, damage)", "type": "general practice", "actor": "wm"},
	{"id": "S28", "ref": "air-traffic control (sector handoff)", "type": "general practice", "actor": "atc"},
	{"id": "S29", "ref": "database concurrency control (2PL, MVCC, optimistic concurrency)", "type": "general practice", "actor": "dbms"},
	{"id": "S30", "ref": "video game netcode (client-side prediction, reconciliation)", "type": "general practice", "actor": "netcode"},
	{"id": "S31", "ref": "CPU microarchitecture (speculative execution)", "type": "general practice", "actor": "cpu"},
	{"id": "S32", "ref": "operating-system schedulers (time slicing, priority inheritance)", "type": "general practice", "actor": "ossched"},
	{"id": "S33", "ref": "compiler instruction scheduling (dependency DAG, list scheduling)", "type": "general practice", "actor": "compilers"},
	{"id": "S34", "ref": "robotics multi-arm workcells (zone interlocks; speed and separation monitoring, ISO/TS 15066)", "type": "general practice", "actor": "robotics"},
	{"id": "S35", "ref": "Windows platform documentation (UI Automation, window capture, job objects, desktop objects); not checked here, facts marked to be verified", "type": "general practice", "actor": "winplat"},
]

# (name, text, group, sources, origin)
NEW = [
	("Input grab", "A program can take exclusive ownership of the pointer or keyboard (a grab): until it releases the grab, every input event goes to it and other programs' attempts to grab fail or wait. The owner releases on completion or after a timeout, so one actor completes a multi-event gesture such as a drag without another actor's events landing in the middle.", "G16", ["S27"], "adjacent"),
	("Sector handoff", "Each aircraft is controlled by exactly one controller at a time; near a sector boundary the current controller offers it to the next, and control passes only when the receiver accepts, together with a brief on the aircraft's state. The handshake guarantees there is never a moment with two controllers or none.", "G16", ["S28"], "adjacent"),
	("Process-wide input lease", "All agents in one process share a single lock held around each desktop control command or multi-step command sequence, so two agents running at once cannot interleave mouse moves and keystrokes, and the time each command waited for the lock is recorded. Between two separate commands another agent may take the lock and move the focus, so the guarantee covers one command, not one task.", "G16", ["S23"], "domain"),
	("Focus-stealing prevention", "The window system gives keyboard focus to a window only when the request traces to the most recent user interaction, for example through a timestamp newer than the user's last input, so a program working in the background cannot pull the focus away while a person is typing elsewhere.", "G16", ["S27", "S35"], "adjacent"),
	("Snapshot reads over versions (MVCC)", "Every write creates a new timestamped version instead of overwriting, and each reader works against the versions that were valid when it started, so readers never block writers and every reader sees one consistent snapshot while others keep changing the data.", "G17", ["S29"], "adjacent"),
	("Optimistic concurrency with validation at commit", "A transaction runs without locks, records the version of everything it read, and at commit checks whether any of those items changed since; if one did, it aborts and retries. This is cheap when conflicts are rare and avoids holding locks through long stretches of work.", "G17", ["S29"], "adjacent"),
	("Element ids checked against the table the model saw", "The model is shown a numbered table of on-screen interface elements read from the accessibility tree and names its targets by number (for example click #7) instead of by coordinates. Before an action runs, the dispatcher checks that the number exists in the same table version the model saw and rejects actions that point at a stale table.", "G17", ["S26"], "domain"),
	("Change-gated frame capture", "A screen frame is passed to the model only when it differs enough from the last kept frame, measured as the mean absolute difference of a tiny grayscale thumbnail (96x60 pixels, threshold 1.5), or when a heartbeat interval (2 s) has passed; kept frames are downscaled, JPEG-compressed and timestamped. Near-duplicate images, which cost tokens and time without carrying new information, are dropped.", "G18", ["S26"], "domain"),
	("Damage regions", "A compositor tracks which rectangles of the screen changed since the last frame (the damage) and redraws or transmits only those, so the cost follows the amount of change rather than the screen size; remote-desktop protocols use the same idea to send only changed tiles.", "G18", ["S27"], "adjacent"),
	("Cached desktop metadata", "A short-lived cache holds the monitor layout and a list of the top visible windows with their titles, is cleared after every control action, and gives each model turn a cheap text summary of the desktop without taking a screenshot.", "G18", ["S23"], "domain"),
	("Speculative screenshot during classification", "When a request arrives, a screenshot is captured in parallel with the model call that decides whether the request needs vision; if the answer is yes the image is already there, and if no the capture is thrown away, trading a little wasted capture for removing one serial wait.", "G19", ["S23", "S24"], "domain"),
	("Client-side prediction with reconciliation", "A networked game client applies the player's input to its local copy of the world at once instead of waiting for the server; when the server's authoritative state arrives, the client resets to it and replays the inputs the server has not yet confirmed, so the player sees no lag and mistaken predictions are corrected quietly.", "G19", ["S30"], "adjacent"),
	("Speculative execution with commit or squash", "A processor guesses the outcome of a branch and executes the predicted path before the condition is known, keeping the results in a buffer that is committed only when the guess is confirmed and discarded otherwise, so no effect becomes visible outside the processor before the guess is proven right.", "G19", ["S31"], "adjacent"),
	("Dry-run control", "A desktop control tool can run in a mode where every command is parsed, validated and given a receipt exactly as in a real run, but no operating-system input is sent, so a plan can be checked for errors before it touches the screen.", "G19", ["S23"], "domain"),
	("Line-by-line streamed execution", "The model writes its plan as one short command per line in a fixed grammar (move, click, type, press, scroll, wait, focus, done), and each line is executed as soon as its newline arrives while the model is still generating the next lines, so acting overlaps with thinking instead of waiting for the whole response.", "G20", ["S26"], "domain"),
	("Six-clock latency breakdown", "Each agent step records six separate durations: observation (capture), transport (upload), inference, dispatch (sending the input), application response (until the screen reacts) and feedback (until the next observation), so latency work targets the largest component instead of a guess.", "G20", ["S26"], "domain"),
	("Priority inheritance", "When a low-priority task holds a lock that a high-priority task waits for, the holder temporarily runs at the waiter's priority until it releases the lock, so medium-priority work cannot delay the high-priority task without bound by delaying the holder (priority inversion).", "G21", ["S32"], "adjacent"),
	("Time slicing with a quantum", "One processor is shared among runnable tasks by giving each a fixed time quantum and switching at its end, so all tasks make progress and none monopolises the processor; short quanta favour responsiveness, long quanta reduce switching overhead.", "G21", ["S32"], "adjacent"),
	("List scheduling over a dependency graph", "Operations form a graph in which an edge means one needs another's result; at each step every operation whose inputs are ready is eligible, and the scheduler issues as many as the limited execution units allow, preferring those on the longest remaining chain (the critical path), because only shortening that chain shortens the total time.", "G21", ["S33"], "adjacent"),
	("Two-phase locking", "A transaction acquires every lock it needs before it releases any (a growing phase, then a shrinking phase), usually holding all of them until it commits, so concurrent transactions give the same result as some one-at-a-time order; the price is waiting and a risk of deadlock, handled by timeouts or a fixed lock order.", "G22", ["S29"], "adjacent"),
	("Workcell zone interlocks", "Robots sharing a workcell divide the space into zones; a robot must hold a zone's interlock before it enters and releases it on leaving, so arms in separate zones move at the same time while entry into a shared zone is serialised.", "G22", ["S34"], "adjacent"),
	("Typed fast judgments", "A small, fast decision model answers narrow typed questions (is this speech addressed to the agent, is the current step done, is this action risky, is the plan stale) with an enum or yes/no instead of free text. In one measured run, five such judgments took 736 ms against 2,619 ms to the first text of a generative model.", "G23", ["S26"], "domain"),
	("Zero-token shortcut matching", "Frequent desktop requests such as opening an app, changing the volume or switching windows are matched by local patterns and executed directly without any model call, spending no tokens and adding no network latency; only unmatched requests go to a model.", "G23", ["S24"], "domain"),
	("Intent and screenshot-need classifier", "One cheap structured model call puts an incoming desktop request into a fixed set of intents and also answers whether a fresh screenshot is needed, so simple intents are routed to direct actions and the image capture is skipped when the answer is no.", "G23", ["S24"], "domain"),
	("Accessibility control patterns on background windows", "The operating system's accessibility interface exposes each control in a window with typed operations (invoke a button, set a text value, toggle, expand, scroll) that a program can call on a window that is not in front, without moving the pointer or taking the keyboard focus. Support varies by application and must be checked per application (to be verified).", "G24", ["S35"], "domain"),
	("Capture of a covered window", "The window system can render the content of a single window into an image even when other windows cover it, so a program can observe a background window without bringing it forward; some applications, such as hardware-accelerated or protected ones, return blank images (to be verified).", "G24", ["S35"], "domain"),
	("Job objects", "A group of processes can be placed in a kernel job object that caps their total CPU rate, memory and process count and kills every member when the job is closed; an ordinary user can create one for the programs it starts (to be verified), so the whole tree of programs launched for one task is limited and cleaned up together.", "G25", ["S35"], "domain"),
	("Separate desktop objects", "One login session can hold several separate desktops, each with its own windows, focus and input queue; only one is shown and receives physical input, but programs can be started on a hidden desktop where their windows exist without ever appearing in front of the user. Whether injected input and capture work on a hidden desktop is to be verified.", "G25", ["S35"], "domain"),
	("Warm helper process for platform calls", "Operating-system features that would need unsafe foreign-function calls in the main program are reached through a long-running helper process, started once and driven over its standard input with simple text commands, so the main program stays memory-safe and the helper's start-up cost is paid only once.", "G25", ["S25"], "domain"),
	("Countdown confirmation of irreversible actions", "Each proposed action gets a risk score and passes allow and deny rules; actions classed as irreversible, such as send, delete or pay, are shown with a visible countdown during which the user can cancel them before they run.", "G26", ["S26"], "domain"),
	("User input preempts the agent", "Any physical keyboard or mouse input by the user pauses the agent at once, and pressing Escape twice stops it, so the person always outranks the agent on the shared input devices.", "G26", ["S26"], "domain"),
	("Speed and separation monitoring", "A collaborative robot measures its distance to a nearby person, slows down as the distance shrinks, stops at a protective separation distance and resumes on its own once the person moves away, so people and machines share one space without a fence.", "G26", ["S34"], "adjacent"),
]

ids = {}
for i, (name, text, g, src, origin) in enumerate(NEW, 56):
	aid = f"A{i:03d}"
	ids[name] = aid
	cat["atoms"].append({"id": aid, "name": name, "text": text, "group": g, "sources": src, "quality": "strong", "origin": origin})

SUPER = {
	"G16": "A single physical input channel is given to exactly one owner at a time through an explicit take-and-release or offer-and-accept step, so a multi-step gesture is never split by another actor and there is never a moment with two owners or none.",
	"G17": "An actor that decides on the basis of a view of shared state records which version of the state it saw and checks, just before its effect lands, that the state still matches, rejecting or redoing work built on a stale view instead of blocking others while it thinks.",
	"G18": "Observation cost is made to follow the amount of change instead of the size of what is observed, by measuring change cheaply first and sending, storing or describing only what is new.",
	"G19": "Work whose need or outcome is not yet known is started early on a guess and kept provisional, then committed when the guess is confirmed and discarded or corrected when it is not, so waiting is removed without letting a wrong guess cause a lasting effect.",
	"G20": "End-to-end latency is cut by overlapping the stages of a step and by timing each stage separately, so the slowest stage is both visible and no longer forced to wait for the others to finish.",
	"G21": "A shared execution resource is divided among competing tasks by explicit rules on order, duration and priority, so dependent work runs in the order its inputs allow and urgent work is never stuck behind less urgent work.",
	"G22": "Concurrent actors declare and hold exclusive claims on the specific parts of a shared space they will touch, so actors with disjoint claims proceed at the same time and only overlapping claims are serialised.",
	"G23": "Narrow, frequent decisions are answered by the cheapest mechanism that can answer them (a local pattern or a small typed classifier) instead of a general generative model, removing tokens and seconds from the common path.",
	"G24": "A program acts on or observes one window through the window system's own interfaces rather than through the shared pointer and screen, so the window need not be in front and the user's pointer and focus are left alone.",
	"G25": "Work started for one task is enclosed by an operating-system boundary (a process group, a separate desktop or a separate helper process) that limits what it can consume or touch and lets it be shut down as a unit.",
	"G26": "The human always outranks the machine on a shared space: risky machine actions wait in the open where the person can cancel them, and the person's presence or input slows or stops the machine at once.",
}
# Intruder check 1 (judging/intruder_check.md) failed for G16 and G19: G22 merged into G16, dry-run moved to G17,
# focus-stealing prevention moved to the human-priority group, new groups renumbered G16-G25.
SUPER = {
	"G16": "Each part of a shared space or channel (the pointer, the keyboard, a zone, a record, an aircraft) has at most one owner at a time, taken and released or handed over through an explicit step and, for multi-step work, held until the work is done, so actors with disjoint claims proceed at once and no multi-step operation is split by another actor.",
	"G17": "An actor whose effect depends on a view of shared state checks that view before the effect lands (the version it read, the element table it saw, or a full rehearsal without effect), rejecting or redoing work built on a stale or wrong view instead of blocking others while it thinks.",
	"G18": SUPER["G18"],
	"G19": "Work whose need or outcome is not yet known is started early on a guess and kept provisional, then committed when the guess is confirmed and discarded or corrected when it is not, so waiting is removed without letting a wrong guess cause a lasting effect.",
	"G20": SUPER["G20"],
	"G21": SUPER["G21"],
	"G22": SUPER["G23"],
	"G23": SUPER["G24"],
	"G24": SUPER["G25"],
	"G25": "The human always outranks the machine on a shared space: risky machine actions wait in the open where the person can cancel them, the person's presence or input slows or stops the machine at once, and background work cannot take the person's focus.",
}
# Intruder check 2 failed again (priority inheritance read as an ownership atom, dry-run read as an outsider to
# validation, speculation read as validation). Final grouping, by atom number (A056 = 56):
FINAL = {
	"G16": [56, 57, 58, 59, 72, 75, 76],
	"G17": [60, 61, 62, 66, 67, 68],
	"G18": [63, 64, 65],
	"G19": [70, 71],
	"G20": [73, 74],
	"G21": [77, 78, 79],
	"G22": [69, 80, 81, 82, 83, 84],
	"G23": [85, 86, 87],
}
# Intruder check 3 passed for G16 and G17; for the old G23 (containment) the judge missed the planted covered-window
# capture atom, so the background-window group was merged into the containment group.
SUPER = {
	"G16": "Each shared input channel or space (the pointer, the keyboard focus, a zone, a record, an aircraft) has at most one owner at a time, taken and released or handed over through an explicit step and, for multi-step work, held until the work is done, with rules that keep an urgent waiter or the person from being starved, so no multi-step operation is split by another actor and actors with disjoint claims proceed at once.",
	"G17": "Work that depends on a view of shared state, or on a guess not yet confirmed, is done provisionally and checked just before its effect lands (the version read, the element table seen, the guess made), then committed if the check holds and discarded or redone if not, so nobody blocks while thinking and nothing lasting is built on a stale view or a wrong guess.",
	"G18": SUPER["G18"],
	"G19": SUPER["G20"],
	"G20": "One execution resource is shared among competing tasks by explicit rules on order and duration, giving each task turns or issuing it as soon as its inputs are ready, so all tasks progress and the total time follows the longest dependency chain rather than the sum of all work.",
	"G21": SUPER["G23"],
	"G22": "An agent's work is kept apart from the person's session and from other tasks by operating-system means rather than by the shared pointer and screen: it acts on and observes windows through the window system's own interfaces, runs in a rehearsal mode with no effect, or is enclosed in a process group, a separate desktop or a helper process, so it can be limited, checked and shut down as a unit without taking the person's pointer or focus.",
	"G23": "The human always outranks the machine on a shared space: risky machine actions wait in the open where the person can cancel them, and the person's presence or input slows or stops the machine at once.",
}
for g, nums in FINAL.items():
	for n in nums:
		cat["atoms"][n - 1]["group"] = g
assert sorted(n for v in FINAL.values() for n in v) == list(range(56, 88))
for g, s in SUPER.items():
	cat["groups"].append({"id": g, "super_atom": s, "members": [a["id"] for a in cat["atoms"] if a["group"] == g]})

def rep(*names):
	return [ids[n] for n in names]

team = next(a for a in cat["actors"] if a["id"] == "team")
team["repertoire"] = sorted(set(team["repertoire"] + ["A009"] + rep("Process-wide input lease", "Cached desktop metadata",
	"Speculative screenshot during classification", "Dry-run control", "Zero-token shortcut matching",
	"Intent and screenshot-need classifier", "Warm helper process for platform calls")))
comp = next(a for a in cat["actors"] if a["id"] == "compilers")
comp["repertoire"] += rep("List scheduling over a dependency graph")
cat["actors"] += [
	{"id": "freefall", "label": "freefall (desktop agent, Python brain plus Swift macOS app)", "repertoire": rep(
		"Element ids checked against the table the model saw", "Change-gated frame capture", "Line-by-line streamed execution",
		"Six-clock latency breakdown", "Typed fast judgments", "Countdown confirmation of irreversible actions", "User input preempts the agent")},
	{"id": "wm", "label": "Window managers and X11", "repertoire": rep("Input grab", "Focus-stealing prevention", "Damage regions")},
	{"id": "atc", "label": "Air-traffic control", "repertoire": rep("Sector handoff")},
	{"id": "dbms", "label": "Database concurrency control", "repertoire": rep("Snapshot reads over versions (MVCC)",
		"Optimistic concurrency with validation at commit", "Two-phase locking")},
	{"id": "netcode", "label": "Video game netcode", "repertoire": rep("Client-side prediction with reconciliation")},
	{"id": "cpu", "label": "CPU microarchitecture", "repertoire": rep("Speculative execution with commit or squash")},
	{"id": "ossched", "label": "Operating-system schedulers", "repertoire": rep("Priority inheritance", "Time slicing with a quantum")},
	{"id": "robotics", "label": "Robotics workcells", "repertoire": rep("Workcell zone interlocks", "Speed and separation monitoring")},
	{"id": "winplat", "label": "Windows platform", "repertoire": rep("Focus-stealing prevention", "Accessibility control patterns on background windows",
		"Capture of a covered window", "Job objects", "Separate desktop objects")},
]

# Checks: old atoms untouched, every new atom grouped, every actor non-empty and traced to its own source.
assert json.dumps(cat["atoms"][:55]) == old_atoms
src_actor = {s["id"]: s["actor"] for s in cat["sources"]}
for act in cat["actors"]:
	assert act["repertoire"], act["id"]
for a in cat["atoms"][55:]:
	assert any(a["id"] in g["members"] for g in cat["groups"])
	users = [act["id"] for act in cat["actors"] if a["id"] in act["repertoire"]]
	assert users and all(any(src_actor[s] == u for s in a["sources"]) for u in users), (a["id"], users)

def dump(obj):
	out = ["{", f'\t"domain": {json.dumps(obj["domain"], ensure_ascii=False)},']
	keys = ["sources", "atoms", "groups", "actors"]
	for k in keys:
		out.append(f'\t"{k}": [')
		out.append(",\n".join("\t\t" + json.dumps(x, ensure_ascii=False) for x in obj[k]))
		out.append("\t]," if k != keys[-1] else "\t]")
	out.append("}")
	return "\n".join(out) + "\n"

cat_path.write_text(dump(cat), encoding="utf-8", newline="\n")

# catalogue.md: rewrite header counts, append table rows and groups.
users_of = lambda aid: ", ".join(act["id"] for act in cat["actors"] if aid in act["repertoire"]) or "-"
md_path = root / "catalogue.md"
md = md_path.read_text(encoding="utf-8")
adj = sum(a["origin"] == "adjacent" for a in cat["atoms"])
n = len(cat["atoms"])
md = md.replace(md.split("\n")[2], cat["domain"], 1)
md = md.replace("55 atoms, 15 adjacent-field (27%), 15 groups, 18 actors.",
	f"{n} atoms, {adj} adjacent-field ({round(100 * adj / n)}%), {len(cat['groups'])} groups, {len(cat['actors'])} actors. A056-A087, G16-G23 and the last 9 actors were added on 2026-12-19; A009 joined the team repertoire then.")
head, groups = md.split("## Groups (super-atoms)")
table_start = head.index("| Id | Group")
rows = "".join(f"| {a['id']} | {a['group']} | {a['origin']} | {a['name']} | {users_of(a['id'])} |\n" for a in cat["atoms"])
grows = "".join(f"- **{g['id']}** ({', '.join(g['members'])}): {g['super_atom']}\n" for g in cat["groups"][15:])
md = head[:table_start] + "| Id | Group | Origin | Name | Used by |\n| :- | :- | :- | :- | :- |\n" + rows + "\n## Groups (super-atoms)" + groups.rstrip("\n") + "\n" + grows
md_path.write_text(md, encoding="utf-8")
print(n, adj, len(cat["groups"]), len(cat["actors"]))
