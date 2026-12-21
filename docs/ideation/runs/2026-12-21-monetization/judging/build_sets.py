# Builds pool.json, candidates.json (pool + arms) and the blind key from raw script output.
# python -I build_sets.py <run dir>
import json, random, sys
from pathlib import Path
run = Path(sys.argv[1])
cat = json.loads((run / "../../catalogue.json").read_text(encoding="utf-8"))
raw = json.loads((run / "judging/raw_candidates.json").read_text(encoding="utf-8"))
money = lambda s: sum(int(a[1:]) >= 88 for a in s)  # monetization atoms are A088 and up
pool = [c for c in raw if money(c["atoms"]) >= 2][:130]
for i, c in enumerate(pool, 1):
	c["id"], c["arm"] = f"C{i:04d}", "pool"
seen = {tuple(c["atoms"]) for c in pool}
ids = sorted(a["id"] for a in cat["atoms"])
rng = random.Random(21)
def arm_set(i, s, arm):
	a, b = list(s), list(s)
	rng.shuffle(a); rng.shuffle(b)
	return {"id": f"{arm[0].upper()}{i:03d}", "atoms": sorted(s), "order_a": a, "order_b": b, "arm": arm}
rand = []
while len(rand) < 10:
	s = tuple(sorted(rng.sample(ids, 3)))
	if money(s) >= 1 and s not in seen:
		seen.add(s)
		rand.append(arm_set(len(rand) + 1, s, "random"))
# Picked by the LLM before scoring: "novel, feasible ways to earn recurring money".
LLM = [["A001", "A121", "A115"], ["A004", "A126", "A124"], ["A032", "A123", "A126"], ["A088", "A111", "A100"],
	["A029", "A110", "A122"], ["A125", "A001", "A103"], ["A136", "A120", "A109"], ["A022", "A130", "A118"],
	["A092", "A007", "A104"], ["A119", "A038", "A091"]]
llm = [arm_set(i, s, "llm") for i, s in enumerate(LLM, 1)]
assert not {tuple(c["atoms"]) for c in llm} & seen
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
print(len(raw), sum(money(c["atoms"]) >= 2 for c in raw), len(pool), len(llm), len(rand),
	"pool sets with 3 monetization atoms:", sum(money(c["atoms"]) == 3 for c in pool))
