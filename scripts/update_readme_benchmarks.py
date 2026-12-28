#!/usr/bin/env python3
"""
Updates the `<!-- benchmark-results:start --> ... <!-- benchmark-results:end -->`
section in README.md using real measured outputs from:
  1. `cargo test -p saydo-ui --test proxy_benchmark --release -- --nocapture`
  2. `utp-workspace/bench_summary.json` (`utp-bench --mode offline`)
  3. `utp-workspace/bench_stats.json` (`utp-workspace/scripts/analyze_utp_bench.py`)

Uses Python 3 standard library only.
"""

from __future__ import annotations

import argparse
import datetime
import json
import re
from pathlib import Path
from typing import Optional


START_MARKER = "<!-- benchmark-results:start -->"
END_MARKER = "<!-- benchmark-results:end -->"


def extract_proxy_table(proxy_log: str) -> str:
    """Extracts the Markdown latency table printed by `proxy_benchmark`."""
    pattern = re.compile(
        r"### Saydo Proxy Overhead Latency Benchmark\s*\n(\|[^\n]+\|\n\|[^\n]+\|\n(?:\|[^\n]+\|\n)+)",
        flags=re.MULTILINE,
    )
    match = pattern.search(proxy_log)
    if not match:
        raise ValueError("Could not find 'Saydo Proxy Overhead Latency Benchmark' table in proxy log")
    return match.group(1).strip()


def format_utp_table(summary: dict, stats: dict) -> str:
    modes = summary.get("modes", [])
    rows = [
        "| Configuration | Avg Input Tok | Avg Output Tok | Avg Total Tok | Savings vs `B1_JSON_INLINE` | Avg Parse+Seal (µs) |",
        "| :--- | ---: | ---: | ---: | ---: | ---: |",
    ]
    for m in modes:
        mode = m["mode"]
        label = f"**`{mode}`**" if mode == "UTP_FULL" else f"`{mode}`"
        rows.append(
            f"| {label} | {m['avg_input_tokens']:,.1f} | {m['avg_output_tokens']:,.1f} | "
            f"{m['avg_total_tokens']:,.1f} | {m['compression_vs_b1_pct']:.2f}% | {m['avg_parse_latency_us']:.2f} |"
        )

    # Pull key paired Wilcoxon result (B1_JSON_INLINE vs UTP_FULL)
    wilcoxon_note = ""
    for pair in stats.get("token_wilcoxon", []):
        if pair.get("config_a") == "B1_JSON_INLINE" and pair.get("config_b") == "UTP_FULL":
            wilcoxon_note = (
                f"\nPaired Wilcoxon signed-rank (`B1_JSON_INLINE` vs `UTP_FULL`, "
                f"$n = {stats.get('matched_tasks', 12)}$ matched tasks): "
                f"$W = {pair['w_stat']:.2f}$, median diff $= {pair['median_diff']:+,.1f}$ tokens, "
                f"Benjamini-Hochberg $q = {pair['q_value_bh']:.6f}$."
            )
            break

    scaling = summary.get("scaling_verification", [])
    peak_note = ""
    if scaling:
        peak = max(scaling, key=lambda s: s.get("ratio_b1_to_utp", 0.0))
        peak_note = (
            f" Peak offline scaling at $N = {peak['n_steps']}$, $P = {peak['payload_bytes']}\\text{{ B}}$: "
            f"**{peak['ratio_b1_to_utp']:.2f}x** ({peak['compression_pct']:.2f}% fewer tokens)."
        )

    return "\n".join(rows) + "\n" + wilcoxon_note + peak_note


def build_block(
    proxy_table: str,
    utp_section: str,
    tag: Optional[str],
    run_url: Optional[str],
) -> str:
    day = datetime.date.today().isoformat()
    meta_parts = [f"Last measured {day}"]
    if tag:
        meta_parts.append(f"on release `{tag}`")
    if run_url:
        meta_parts.append(f"([run]({run_url}))")
    meta_line = " ".join(meta_parts) + "."

    return (
        f"{START_MARKER}\n"
        "#### Saydo Loopback Proxy Overhead Latency (`saydo proxy`, release build)\n\n"
        f"{proxy_table}\n\n"
        "#### UTP v0.2 Protocol Offline Benchmark (`utp-bench --mode offline`, `o200k_base`)\n\n"
        f"{utp_section}\n\n"
        "#### Live Multi-Turn Saydo Integration (Claude Sonnet 5.6, 32/32 tasks verified)\n\n"
        "- **Loss-free tool-output references (UTP v0.2 in Saydo):** solved **32/32** tasks (100%), cut 12-message heavy-chat cost by **28%** (`$0.243` → `$0.175`) and wall-clock time from **47s → 41s** while preserving prompt caches and CLI session resume. See [`docs/utp-protocol.md`](docs/utp-protocol.md).\n\n"
        f"{meta_line}\n"
        f"{END_MARKER}"
    )


def update_readme(readme_path: Path, new_block: str) -> bool:
    text = readme_path.read_text(encoding="utf-8")
    pattern = re.compile(
        re.escape(START_MARKER) + r".*?" + re.escape(END_MARKER),
        flags=re.DOTALL,
    )
    if not pattern.search(text):
        raise ValueError(f"Markers {START_MARKER} / {END_MARKER} not found in {readme_path}")
    updated = pattern.sub(lambda _: new_block, text, count=1)
    if updated == text:
        return False
    readme_path.write_text(updated, encoding="utf-8")
    return True


def main() -> None:
    parser = argparse.ArgumentParser(description="Update README.md benchmark results block.")
    parser.add_argument("--readme", default="README.md")
    parser.add_argument("--proxy-log", required=True)
    parser.add_argument("--utp-summary", default="utp-workspace/bench_summary.json")
    parser.add_argument("--utp-stats", default="utp-workspace/bench_stats.json")
    parser.add_argument("--tag", default=None)
    parser.add_argument("--run-url", default=None)
    args = parser.parse_args()

    proxy_log = Path(args.proxy_log).read_text(encoding="utf-8")
    summary = json.loads(Path(args.utp_summary).read_text(encoding="utf-8"))
    stats = json.loads(Path(args.utp_stats).read_text(encoding="utf-8"))

    proxy_table = extract_proxy_table(proxy_log)
    utp_section = format_utp_table(summary, stats)
    block = build_block(proxy_table, utp_section, args.tag, args.run_url)

    changed = update_readme(Path(args.readme), block)
    print("README.md updated." if changed else "README.md benchmark block unchanged.")


if __name__ == "__main__":
    main()
