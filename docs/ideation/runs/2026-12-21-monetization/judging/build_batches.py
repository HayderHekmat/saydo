# Writes the judge inputs: atoms.txt, actors.txt and the batch files (blind ids only).
# python -I build_batches.py <run dir>
import json, sys
from pathlib import Path
run = Path(sys.argv[1])
j = run / "judging"
cat = json.loads((run / "../../catalogue.json").read_text(encoding="utf-8"))
sets = sorted(json.loads((run / "candidates.json").read_text(encoding="utf-8")), key=lambda c: c["blind"])
with open(j / "atoms.txt", "w", encoding="utf-8", newline="\n") as f:
	for a in cat["atoms"]:
		f.write(f"{a['id']} {a['text']}\n")
with open(j / "actors.txt", "w", encoding="utf-8", newline="\n") as f:
	for act in cat["actors"]:
		f.write(f"{act['id']} ({act['label']}): {' '.join(act['repertoire'])}\n")
def write(name, items, order):
	with open(j / name, "w", encoding="utf-8", newline="\n") as f:
		for c in items:
			f.write(f"{c['blind']}: {' '.join(c[order])}\n")
for i in range(3):
	write(f"batch_cohA_{i + 1}.txt", sets[i * 50:(i + 1) * 50], "order_a")
	write(f"batch_cohB_{i + 1}.txt", sets[i::3], "order_b")
	write(f"batch_avail_{i + 1}.txt", sets[i * 50:(i + 1) * 50], "atoms")
print(len(sets))
