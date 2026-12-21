# Builds pool.json, candidates.json (pool + arms) and the blind key from raw script output.
import json, random, sys
from pathlib import Path
run = Path(sys.argv[1])
cat = json.loads((run / "../../catalogue.json").read_text(encoding="utf-8"))
raw = json.loads((run / "judging/raw_candidates.json").read_text(encoding="utf-8"))
old = json.loads((run / "../2026-12-15-harness-features/candidates.json").read_text(encoding="utf-8"))
old_sets = {tuple(sorted(c["atoms"])) for c in (old if isinstance(old, list) else old["candidates"])}
new = lambda s: any(int(a[1:]) >= 56 for a in s)
pool = [c for c in raw if new(c["atoms"]) and tuple(c["atoms"]) not in old_sets][:130]
for i, c in enumerate(pool, 1):
	c["id"], c["arm"] = f"C{i:04d}", "pool"
seen = {tuple(c["atoms"]) for c in pool}
ids = sorted(a["id"] for a in cat["atoms"])
rng = random.Random(7)
rand = []
while len(rand) < 10:
	s = tuple(sorted(rng.sample(ids, 3)))
	if new(s) and s not in seen:
		seen.add(s)
		a, b = list(s), list(s)
		rng.shuffle(a); rng.shuffle(b)
		rand.append({"id": f"R{len(rand) + 1:03d}", "atoms": list(s), "order_a": a, "order_b": b, "arm": "random"})
LLM = [["A061", "A062", "A070"], ["A012", "A074", "A076"], ["A063", "A067", "A071"], ["A081", "A082", "A083"],
	["A058", "A073", "A086"], ["A068", "A077", "A085"], ["A057", "A065", "A080"], ["A012", "A060", "A064"],
	["A070", "A074", "A079"], ["A056", "A063", "A087"]]
llm = []
for i, s in enumerate(LLM, 1):
	a, b = list(s), list(s)
	rng.shuffle(a); rng.shuffle(b)
	llm.append({"id": f"L{i:03d}", "atoms": sorted(s), "order_a": a, "order_b": b, "arm": "llm"})
allsets = pool + llm + rand
order = list(range(len(allsets)))
rng.shuffle(order)
key = {}
for n, i in enumerate(order, 1):
	allsets[i]["blind"] = f"X{n:03d}"
	key[f"X{n:03d}"] = allsets[i]["id"]
(run / "pool.json").write_text(json.dumps(pool, indent=1), encoding="utf-8")
(run / "candidates.json").write_text(json.dumps(allsets, indent=1), encoding="utf-8")
(run / "judging/key.json").write_text(json.dumps(key, indent=1), encoding="utf-8")
print(len(raw), len(pool), len(llm), len(rand), sum(1 for c in pool for a in c["atoms"] if int(a[1:]) >= 56))
