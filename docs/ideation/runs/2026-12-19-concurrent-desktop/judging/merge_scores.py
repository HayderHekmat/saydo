# Merges judge outputs into scores.json (real ids), checks completeness, scores the arms against the pool.
# python -I merge_scores.py <run dir>
import json, statistics, sys
from pathlib import Path

run = Path(sys.argv[1])
j = run / "judging"
load = lambda p: json.loads(p.read_text(encoding="utf-8"))
key = load(j / "key.json")
sets = {c["id"]: c for c in load(run / "candidates.json")}
actors = [line.split(" ", 1)[0] for line in (j / "actors.txt").read_text(encoding="utf-8").splitlines()]

coh = {b: {} for b in key}
for p in sorted(j.glob("out_batch_coh*.json")):
	for b, v in load(p).items():
		coh[b].setdefault(p.stem[10:14], v["score"])  # cohA or cohB
avail = {}
for p in sorted(j.glob("out_batch_avail*.json")):
	avail.update(load(p))

missing = [b for b in key if len(coh[b]) != 2 or b not in avail or set(avail[b]) != set(actors)]
if missing:
	sys.exit(f"incomplete: {len(missing)} sets, e.g. {missing[:5]}; "
		f"actor mismatch e.g. {[sorted(set(actors) ^ set(avail.get(b, {}))) for b in missing[:2]]}")

scores = {key[b]: {"coh": [coh[b]["cohA"], coh[b]["cohB"]], "avail": avail[b]} for b in key}
(run / "scores.json").write_text(json.dumps(scores, indent=1), encoding="utf-8")

def ca(i):
	s = scores[i]
	return statistics.fmean(s["coh"]), statistics.fmean(sorted(s["avail"].values(), reverse=True)[:2])
pool = [i for i in sets if sets[i]["arm"] == "pool"]
pc, pa = zip(*(ca(i) for i in pool))
mc, sc, ma, sa = statistics.fmean(pc), statistics.pstdev(pc), statistics.fmean(pa), statistics.pstdev(pa)
arms = {}
for i in sets:
	if sets[i]["arm"] != "pool":
		c, a = ca(i)
		zc, zu = (c - mc) / sc, (ma - a) / sa
		arms[i] = {"atoms": sets[i]["atoms"], "arm": sets[i]["arm"], "C": c, "A": a, "zC": round(zc, 3), "zU": round(zu, 3),
			"F07": round(0.3 * zc + 0.7 * zu, 3), "F04": round(0.6 * zc + 0.4 * zu, 3)}
(run / "arm_scores.json").write_text(json.dumps(arms, indent=1), encoding="utf-8")
(run / "pool_scores.json").write_text(json.dumps({i: scores[i] for i in pool}, indent=1), encoding="utf-8")
m = lambda arm, k: round(statistics.fmean(v[k] for v in arms.values() if v["arm"] == arm), 2)
print(f"pool C {mc:.2f} sd {sc:.2f} A {ma:.2f} sd {sa:.2f}; llm C {m('llm','C')} A {m('llm','A')}; random C {m('random','C')} A {m('random','A')}")
gap = [abs(a - b) for a, b in (scores[i]["coh"] for i in scores)]
print("coherence pass gap >= 2:", sum(g >= 2 for g in gap), "of", len(gap))
