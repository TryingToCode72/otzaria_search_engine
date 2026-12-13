"""Compares two txt_bench runs: identical results, and the speed of each case.

python3 compare.py BASE_DIR CAND_DIR  (each holds timings.jsonl and results.json)
Exits 1 when any result differs.
"""
import json
import sys
from pathlib import Path


def load(folder):
    folder = Path(folder)
    timings = [json.loads(l) for l in (folder / "timings.jsonl").read_text().splitlines() if l]
    results = json.loads((folder / "results.json").read_text())
    return timings, results


def main(base_dir, cand_dir):
    base_t, base_r = load(base_dir)
    cand_t, cand_r = load(cand_dir)
    differing = [k for k in sorted(set(base_r) | set(cand_r)) if base_r.get(k) != cand_r.get(k)]
    print(f"result sets compared: {len(base_r)} vs {len(cand_r)}")
    print(f"identical: {len(base_r) - len(differing)}  differing: {len(differing)}")
    for key in differing[:20]:
        print("  DIFF", key)

    def by_kind(timings, kind):
        return [t for t in timings if t["kind"] == kind]

    print("\nindexing (ms):")
    for b, c in zip(by_kind(base_t, "index"), by_kind(cand_t, "index")):
        for field in ["add_ms", "commit_ms", "optimize_ms", "total_ms", "index_bytes", "peak_rss_kb", "docs"]:
            bv, cv = b.get(field), c.get(field)
            change = f"{(1 - cv / bv) * 100:+.1f}% less" if bv and cv is not None else ""
            print(f"  {field:12} base {bv:>14} cand {cv:>14} {change}")

    print("\nsearch, cold median per case (ms):")
    base_s = {t["key"]: t for t in by_kind(base_t, "search")}
    cand_s = {t["key"]: t for t in by_kind(cand_t, "search")}
    total_b = total_c = 0.0
    for key, b in base_s.items():
        c = cand_s.get(key)
        if not c:
            continue
        total_b += b["median_ms"]
        total_c += c["median_ms"]
        print(f"  {b['median_ms']:9.2f} {c['median_ms']:9.2f}  {(1 - c['median_ms'] / max(b['median_ms'], 1e-9)) * 100:+6.1f}%  {key}")
    if total_b:
        print(f"  sum: base {total_b:.1f} ms, cand {total_c:.1f} ms, {(1 - total_c / total_b) * 100:.1f}% less time")
    return 1 if differing else 0


if __name__ == "__main__":
    sys.exit(main(*sys.argv[1:3]))
