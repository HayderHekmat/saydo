#!/usr/bin/env python3
"""
5-Configuration Statistical Analysis Pipeline for UTP v0.2 Benchmarks.

Reads `bench_results.csv` produced by `utp-bench` (offline or live mode) and computes:
  1. Per-configuration summary with Bayesian 95% Beta-Binomial credible intervals
     (uniform Beta(1, 1) prior -> Beta(1 + k, 1 + n - k) posterior).
  2. Omnibus Cochran's Q test across all 5 matched configurations for binary outcomes
     (`pass_at_1`, `first_pass_valid_rate`, and optional `attribution_fp`).
  3. Exact two-sided pairwise McNemar tests for all C(5, 2) = 10 configuration pairs
     with Benjamini-Hochberg (BH) FDR-adjusted q-values.
  4. Paired Wilcoxon signed-rank tests on continuous metrics (`total_tokens`) with
     Benjamini-Hochberg (BH) FDR-adjusted q-values.

Uses Python 3 standard library only (zero external dependencies).
"""

from __future__ import annotations

import argparse
import csv
import itertools
import json
import math
import statistics
from pathlib import Path
from typing import Dict, List, Optional, Sequence, Tuple


DEFAULT_CONFIGS = [
    "B1_JSON_INLINE",
    "B2_JSON_MIN",
    "UTP_FULL",
    "UTP_NO_REF",
    "UTP_NO_PROC",
]


# ---------------------------------------------------------------------------
# Special functions (pure Python, high precision)
# ---------------------------------------------------------------------------

def _gammaincc(a: float, x: float) -> float:
    """Regularized upper incomplete gamma Q(a, x) = 1 - P(a, x)."""
    if x <= 0.0:
        return 1.0
    if x < a + 1.0:
        # Series representation for P(a, x)
        ap = a
        term = 1.0 / a
        total = term
        for _ in range(300):
            ap += 1.0
            term *= x / ap
            total += term
            if abs(term) < abs(total) * 1e-14:
                break
        p = total * math.exp(-x + a * math.log(x) - math.lgamma(a))
        return max(0.0, min(1.0, 1.0 - p))
    # Lentz continued fraction for Q(a, x)
    b = x + 1.0 - a
    c = 1.0 / 1e-30
    d = 1.0 / b
    h = d
    for i in range(1, 300):
        an = -i * (i - a)
        b += 2.0
        d = an * d + b
        if abs(d) < 1e-30:
            d = 1e-30
        c = b + an / c
        if abs(c) < 1e-30:
            c = 1e-30
        d = 1.0 / d
        delta = d * c
        h *= delta
        if abs(delta - 1.0) < 1e-14:
            break
    q = math.exp(-x + a * math.log(x) - math.lgamma(a)) * h
    return max(0.0, min(1.0, q))


def chi2_sf(stat: float, df: int) -> float:
    """Survival function P(Chi2_df >= stat)."""
    if stat <= 0.0 or df <= 0:
        return 1.0
    return _gammaincc(df / 2.0, stat / 2.0)


def _betacf(a: float, b: float, x: float) -> float:
    """Continued fraction for regularized incomplete beta I_x(a, b)."""
    qab = a + b
    qap = a + 1.0
    qam = a - 1.0
    c = 1.0
    d = 1.0 - qab * x / qap
    if abs(d) < 1e-30:
        d = 1e-30
    d = 1.0 / d
    h = d
    for m in range(1, 300):
        m2 = 2 * m
        aa = m * (b - m) * x / ((qam + m2) * (a + m2))
        d = 1.0 + aa * d
        if abs(d) < 1e-30:
            d = 1e-30
        c = 1.0 + aa / c
        if abs(c) < 1e-30:
            c = 1e-30
        d = 1.0 / d
        h *= d * c
        aa = -(a + m) * (qab + m) * x / ((a + m2) * (qap + m2))
        d = 1.0 + aa * d
        if abs(d) < 1e-30:
            d = 1e-30
        c = 1.0 + aa / c
        if abs(c) < 1e-30:
            c = 1e-30
        d = 1.0 / d
        delta = d * c
        h *= delta
        if abs(delta - 1.0) < 1e-14:
            break
    return h


def betainc(a: float, b: float, x: float) -> float:
    """Regularized incomplete beta function I_x(a, b)."""
    if x <= 0.0:
        return 0.0
    if x >= 1.0:
        return 1.0
    bt = math.exp(
        math.lgamma(a + b) - math.lgamma(a) - math.lgamma(b) + a * math.log(x) + b * math.log(1.0 - x)
    )
    if x < (a + 1.0) / (a + b + 2.0):
        return bt * _betacf(a, b, x) / a
    return 1.0 - bt * _betacf(b, a, 1.0 - x) / b


def beta_quantile(p: float, a: float, b: float) -> float:
    """Exact quantile of Beta(a, b) via monotone bisection."""
    lo, hi = 0.0, 1.0
    for _ in range(80):
        mid = 0.5 * (lo + hi)
        if betainc(a, b, mid) < p:
            lo = mid
        else:
            hi = mid
    return 0.5 * (lo + hi)


def bayesian_beta_ci(successes: int, total: int, alpha_prior: float = 1.0, beta_prior: float = 1.0) -> Dict[str, float]:
    """Posterior mean and 95% equal-tailed credible interval under Beta(alpha, beta) prior."""
    a = alpha_prior + successes
    b = beta_prior + (total - successes)
    mean = a / (a + b)
    lo = beta_quantile(0.025, a, b)
    hi = beta_quantile(0.975, a, b)
    return {
        "successes": successes,
        "total": total,
        "empirical_rate": round(successes / total, 4) if total > 0 else 0.0,
        "posterior_mean": round(mean, 4),
        "ci95_low": round(lo, 4),
        "ci95_high": round(hi, 4),
    }


# ---------------------------------------------------------------------------
# Statistical tests
# ---------------------------------------------------------------------------

def cochrans_q(matrix: List[List[int]]) -> Dict[str, float]:
    """
    Omnibus Cochran's Q test for k matched binary treatments over n tasks.
    `matrix` has shape [n_tasks][k_configs] with entries in {0, 1}.
    """
    n = len(matrix)
    k = len(matrix[0]) if n > 0 else 0
    if n == 0 or k < 2:
        return {"q_stat": 0.0, "df": max(0, k - 1), "p_value": 1.0, "n_tasks": n, "k_configs": k}

    col_sums = [sum(row[j] for row in matrix) for j in range(k)]
    row_sums = [sum(row) for row in matrix]
    t_bar = sum(col_sums) / k

    num = k * (k - 1) * sum((tj - t_bar) ** 2 for tj in col_sums)
    den = k * sum(row_sums) - sum(r * r for r in row_sums)
    if den <= 0:
        # All configurations have identical outcomes on every task (zero discordance).
        return {"q_stat": 0.0, "df": k - 1, "p_value": 1.0, "n_tasks": n, "k_configs": k}

    q_stat = num / den
    p_val = chi2_sf(q_stat, k - 1)
    return {
        "q_stat": round(q_stat, 4),
        "df": k - 1,
        "p_value": round(p_val, 6),
        "n_tasks": n,
        "k_configs": k,
    }


def mcnemar_exact(a: Sequence[int], b: Sequence[int]) -> Dict[str, float]:
    """Exact two-sided McNemar test on paired binary outcomes (a_i, b_i)."""
    n01 = sum(1 for x, y in zip(a, b) if x == 0 and y == 1)
    n10 = sum(1 for x, y in zip(a, b) if x == 1 and y == 0)
    n_disc = n01 + n10
    if n_disc == 0:
        p_val = 1.0
    else:
        k = min(n01, n10)
        tail = sum(math.comb(n_disc, i) for i in range(k + 1)) / (2 ** n_disc)
        p_val = min(1.0, 2.0 * tail)
    return {
        "n10_a_only": n10,
        "n01_b_only": n01,
        "discordant": n_disc,
        "p_value": round(p_val, 6),
    }


def wilcoxon_signed_rank(a: Sequence[float], b: Sequence[float]) -> Dict[str, float]:
    """
    Two-sided paired Wilcoxon signed-rank test on differences d_i = a_i - b_i
    (normal approximation with tie correction for n >= 10, exact sign-rank for n < 10).
    """
    diffs = [x - y for x, y in zip(a, b) if abs(x - y) > 1e-12]
    n = len(diffs)
    if n == 0:
        return {"n_nonzero": 0, "w_stat": 0.0, "p_value": 1.0, "median_diff": 0.0}

    abs_indexed = sorted(((abs(d), idx, d) for idx, d in enumerate(diffs)), key=lambda t: t[0])
    ranks = [0.0] * n
    tie_correction = 0.0
    i = 0
    while i < n:
        j = i
        while j + 1 < n and abs(abs_indexed[j + 1][0] - abs_indexed[i][0]) <= 1e-12:
            j += 1
        avg_rank = 0.5 * (i + 1 + j + 1)
        t = j - i + 1
        if t > 1:
            tie_correction += t * (t * t - 1)
        for m in range(i, j + 1):
            ranks[abs_indexed[m][1]] = avg_rank
        i = j + 1

    w_plus = sum(ranks[idx] for idx, d in enumerate(diffs) if d > 0)
    w_minus = sum(ranks[idx] for idx, d in enumerate(diffs) if d < 0)
    w_stat = min(w_plus, w_minus)

    if n < 10:
        # Exact enumeration over 2^n sign assignments (n <= 9 -> at most 512 cases)
        extreme = 0
        total_cases = 1 << n
        for mask in range(total_cases):
            s = sum(ranks[idx] for idx in range(n) if (mask >> idx) & 1)
            if min(s, n * (n + 1) / 2.0 - s) <= w_stat + 1e-12:
                extreme += 1
        p_val = min(1.0, extreme / total_cases)
    else:
        mean_w = n * (n + 1) / 4.0
        var_w = (n * (n + 1) * (2 * n + 1) - 0.5 * tie_correction) / 24.0
        if var_w <= 0.0:
            p_val = 1.0
        else:
            z = (abs(w_stat - mean_w) - 0.5) / math.sqrt(var_w)
            p_val = math.erfc(max(0.0, z) / math.sqrt(2.0))

    return {
        "n_nonzero": n,
        "w_stat": round(w_stat, 4),
        "p_value": round(p_val, 6),
        "median_diff": round(statistics.median(diffs), 2),
    }


def benjamini_hochberg(p_values: Sequence[float]) -> List[float]:
    """Computes Benjamini-Hochberg FDR-adjusted q-values."""
    m = len(p_values)
    if m == 0:
        return []
    indexed = sorted(enumerate(p_values), key=lambda pair: pair[1])
    q_vals = [0.0] * m
    running_min = 1.0
    for rank_rev in range(m - 1, -1, -1):
        orig_idx, p = indexed[rank_rev]
        rank = rank_rev + 1
        q = min(running_min, p * m / rank)
        running_min = q
        q_vals[orig_idx] = round(min(1.0, q), 6)
    return q_vals


# ---------------------------------------------------------------------------
# Pipeline runner
# ---------------------------------------------------------------------------

def load_rows(csv_path: Path) -> List[Dict[str, str]]:
    with csv_path.open("r", encoding="utf-8", newline="") as f:
        return list(csv.DictReader(f))


def analyze(csv_path: Path, alpha: float = 0.05) -> Dict[str, object]:
    rows = load_rows(csv_path)
    if not rows:
        raise ValueError(f"No rows found in {csv_path}")

    # Group rows by task_id and mode
    by_task: Dict[str, Dict[str, Dict[str, str]]] = {}
    modes_seen = []
    for row in rows:
        mode = row["mode"].strip()
        if mode not in modes_seen:
            modes_seen.append(mode)
        task_id = row.get("task_id") or f"N{row.get('n_steps', '')}_P{row.get('payload_bytes', '')}"
        by_task.setdefault(task_id, {})[mode] = row

    configs = [m for m in DEFAULT_CONFIGS if m in modes_seen]
    for m in modes_seen:
        if m not in configs:
            configs.append(m)

    matched_tasks = sorted(
        tid for tid, m_map in by_task.items() if all(cfg in m_map for cfg in configs)
    )
    if not matched_tasks:
        raise ValueError("No tasks contain all configurations for paired comparison.")

    binary_metrics = ["pass_at_1", "first_pass_valid_rate"]
    if all("attribution_fp" in by_task[tid][configs[0]] for tid in matched_tasks):
        binary_metrics.append("attribution_fp")

    report: Dict[str, object] = {
        "input_csv": str(csv_path),
        "alpha": alpha,
        "configs": configs,
        "matched_tasks": len(matched_tasks),
        "binary_analyses": {},
        "token_wilcoxon": [],
    }

    for metric in binary_metrics:
        matrix: List[List[int]] = []
        per_config_vec: Dict[str, List[int]] = {c: [] for c in configs}
        for tid in matched_tasks:
            row_vals = []
            for cfg in configs:
                raw = float(by_task[tid][cfg].get(metric, "0") or "0")
                val = 1 if raw >= 0.5 else 0
                row_vals.append(val)
                per_config_vec[cfg].append(val)
            matrix.append(row_vals)

        bayesian = {
            cfg: bayesian_beta_ci(sum(per_config_vec[cfg]), len(matched_tasks))
            for cfg in configs
        }
        omnibus = cochrans_q(matrix)

        pairs = list(itertools.combinations(configs, 2))
        raw_pair_results = []
        for c1, c2 in pairs:
            res = mcnemar_exact(per_config_vec[c1], per_config_vec[c2])
            raw_pair_results.append({"config_a": c1, "config_b": c2, **res})
        q_vals = benjamini_hochberg([r["p_value"] for r in raw_pair_results])
        for r, q in zip(raw_pair_results, q_vals):
            r["q_value_bh"] = q
            r["significant_bh"] = q < alpha

        report["binary_analyses"][metric] = {
            "bayesian_ci95": bayesian,
            "cochrans_q": omnibus,
            "mcnemar_posthoc_bh": raw_pair_results,
        }

    # Continuous paired Wilcoxon signed-rank on total_tokens
    tok_vecs: Dict[str, List[float]] = {
        cfg: [float(by_task[tid][cfg]["total_tokens"]) for tid in matched_tasks]
        for cfg in configs
    }
    tok_pairs = []
    for c1, c2 in itertools.combinations(configs, 2):
        res = wilcoxon_signed_rank(tok_vecs[c1], tok_vecs[c2])
        tok_pairs.append({"config_a": c1, "config_b": c2, **res})
    tok_qs = benjamini_hochberg([r["p_value"] for r in tok_pairs])
    for r, q in zip(tok_pairs, tok_qs):
        r["q_value_bh"] = q
        r["significant_bh"] = q < alpha
    report["token_wilcoxon"] = tok_pairs

    return report


def print_markdown(report: Dict[str, object]) -> None:
    print(f"\n=== UTP v0.2 5-Configuration Statistical Analysis (n = {report['matched_tasks']} matched tasks, alpha = {report['alpha']}) ===")

    for metric, data in report["binary_analyses"].items():
        print(f"\n### Binary Metric: `{metric}`")
        q = data["cochrans_q"]
        print(
            f"Omnibus Cochran's Q = {q['q_stat']:.4f} (df = {q['df']}, p = {q['p_value']:.6f})\n"
        )
        print("| Config | Successes | Empirical | Posterior Mean | 95% Bayesian CI |")
        print("|---|---:|---:|---:|---|")
        for cfg, ci in data["bayesian_ci95"].items():
            print(
                f"| {cfg:<15} | {ci['successes']}/{ci['total']} | {ci['empirical_rate']*100:6.2f}% | "
                f"{ci['posterior_mean']*100:6.2f}% | [{ci['ci95_low']*100:5.2f}%, {ci['ci95_high']*100:5.2f}%] |"
            )

        print("\n| Pair (McNemar Exact + BH) | A-only | B-only | p-value | q-value (BH) | Sig? |")
        print("|---|---:|---:|---:|---:|---|")
        for r in data["mcnemar_posthoc_bh"]:
            sig = "YES" if r["significant_bh"] else "no"
            print(
                f"| {r['config_a']} vs {r['config_b']} | {r['n10_a_only']} | {r['n01_b_only']} | "
                f"{r['p_value']:.6f} | {r['q_value_bh']:.6f} | {sig} |"
            )

    print("\n### Continuous Metric: `total_tokens` (Paired Wilcoxon Signed-Rank + BH)")
    print("| Pair | Non-zero | W-stat | Median Diff (A - B) | p-value | q-value (BH) | Sig? |")
    print("|---|---:|---:|---:|---:|---:|---|")
    for r in report["token_wilcoxon"]:
        sig = "YES" if r["significant_bh"] else "no"
        print(
            f"| {r['config_a']} vs {r['config_b']} | {r['n_nonzero']} | {r['w_stat']:.2f} | "
            f"{r['median_diff']:+.1f} | {r['p_value']:.6f} | {r['q_value_bh']:.6f} | {sig} |"
        )


def main() -> None:
    parser = argparse.ArgumentParser(
        description="5-configuration statistical analysis (Cochran's Q, McNemar + BH, Wilcoxon + BH, Bayesian 95% CI)."
    )
    parser.add_argument(
        "csv_path",
        nargs="?",
        default="bench_results.csv",
        help="Path to bench_results.csv (default: ./bench_results.csv)",
    )
    parser.add_argument(
        "--alpha",
        type=float,
        default=0.05,
        help="FDR significance level for Benjamini-Hochberg (default: 0.05)",
    )
    parser.add_argument(
        "--out-json",
        default=None,
        help="Optional output JSON path (defaults to <csv_dir>/bench_stats.json)",
    )
    args = parser.parse_args()

    csv_path = Path(args.csv_path)
    report = analyze(csv_path, alpha=args.alpha)
    print_markdown(report)

    out_path = Path(args.out_json) if args.out_json else csv_path.with_name("bench_stats.json")
    out_path.write_text(json.dumps(report, indent=2), encoding="utf-8")
    print(f"\nStatistical report written to: {out_path}")


if __name__ == "__main__":
    main()
