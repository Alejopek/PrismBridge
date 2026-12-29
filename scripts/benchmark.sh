#!/usr/bin/env bash
# Runs the release benchmark suite inside a private network namespace (tests/isolated.sh)
# and prints a summary table against the project's targets.
#
# Needs: unshare, ip, cargo, python3.
# Exits nonzero only if a measurement failed, not if a performance target is missed.
set -euo pipefail

for tool in unshare ip cargo python3; do
    if ! command -v "$tool" >/dev/null 2>&1; then
        echo "benchmark.sh: missing required tool '$tool' (needs unshare and ip for isolated network namespace)" >&2
        exit 1
    fi
done

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"
cd "$ROOT"

TMP_JSON="$(mktemp -t prismbridge-bench-XXXXXX.json)"
trap 'rm -f "$TMP_JSON"' EXIT
if [ -n "${KEEP_JSON:-}" ]; then
    TMP_JSON="$KEEP_JSON"
    trap - EXIT
fi

export BENCH_CLK_TCK="$(getconf CLK_TCK 2>/dev/null || echo 100)"
export BENCH_JSON="$TMP_JSON"
export BENCH_MODE="${BENCH_MODE:-full}"
export BENCH_IDLE_SECS="${BENCH_IDLE_SECS:-20}"
export BENCH_PLAY_SECS="${BENCH_PLAY_SECS:-15}"
export BENCH_SOAK_BATCHES="${BENCH_SOAK_BATCHES:-10}"

echo "Running PrismBridge release benchmark (mode=$BENCH_MODE, idle=${BENCH_IDLE_SECS}s, play=${BENCH_PLAY_SECS}s, soak_batches=$BENCH_SOAK_BATCHES)..."
tests/isolated.sh bench --bench bridge >/dev/null

python3 - "$TMP_JSON" <<'PY'
import json, sys

with open(sys.argv[1]) as f:
    d = json.load(f)

def mark(ok):
    return "MET" if ok else "MISSED"

def row(metric, value, target, status):
    print(f"| {metric:<32} | {value:<26} | {target:<18} | {status:<6} |")

print()
print("| Metric                           | Measured                   | Target             | Status |")
print("|----------------------------------|----------------------------|--------------------|--------|")

bin_mib = d["binary_bytes"] / (1024 * 1024)
row("Binary size", f"{bin_mib:.2f} MiB ({d['binary_bytes']} B)", "info", "INFO")

st = d["startup"]
row(
    "Startup to socket (n={})".format(st["runs"]),
    f"{st['median_ms']:.1f} ms ({st['min_ms']:.1f}-{st['max_ms']:.1f})",
    "info",
    "INFO",
)

mem = d["memory"]
row("PSS unpaired", f"{mem['unpaired']['pss_mib']:.2f} MiB (thr={mem['unpaired']['threads']}, pd={mem['unpaired']['private_dirty_kib']} KiB)", "< 10 MiB", mark(mem["unpaired"]["pss_mib"] < 10.0))
row("PSS both connected & idle", f"{mem['both_idle']['pss_mib']:.2f} MiB (thr={mem['both_idle']['threads']}, pd={mem['both_idle']['private_dirty_kib']} KiB)", "< 10 MiB", mark(mem["both_idle"]["pss_mib"] < 10.0))

if d.get("mode") == "full":
    row("PSS playing + live view", f"{mem['playing_live']['pss_mib']:.2f} MiB (thr={mem['playing_live']['threads']}, pd={mem['playing_live']['private_dirty_kib']} KiB)", "< 25 MiB", mark(mem["playing_live"]["pss_mib"] < 25.0))
    row("PSS after 10k queue", f"{mem['after_10k_queue']['pss_mib']:.2f} MiB (thr={mem['after_10k_queue']['threads']}, pd={mem['after_10k_queue']['private_dirty_kib']} KiB)", "< 25 MiB", mark(mem["after_10k_queue"]["pss_mib"] < 25.0))
    row("PSS after soak", f"{mem['soak_after']['pss_mib']:.2f} MiB (thr={mem['soak_after']['threads']}, fds={mem['soak_after']['fds']})", "< 25 MiB", mark(mem["soak_after"]["pss_mib"] < 25.0))

    row("PSS after another 10k queue", f"{mem['after_second_10k_queue']['pss_mib']:.2f} MiB", "< 25 MiB", mark(mem["after_second_10k_queue"]["pss_mib"] < 25.0))

    idle = d["idle"]
    row(f"Idle CPU ({idle['window_s']:.0f}s)", f"{idle['cpu_pct_core']:.3f}% ({idle['cpu_ticks']} ticks)", "< 0.1% core", mark(idle["cpu_pct_core"] < 0.1))
    row(f"Idle wakeups ({idle['window_s']:.0f}s)", f"{idle['vol_ctxt']} ({idle['vol_ctxt_per_s']:.2f}/s)", "info", "INFO")
    row(f"Idle net lo TX ({idle['window_s']:.0f}s)", f"{idle['lo_tx_bytes']} B / {idle['lo_tx_pkts']} pkts", "info", "INFO")
    row(f"Idle net lan0 TX ({idle['window_s']:.0f}s)", f"{idle['lan_tx_bytes']} B / {idle['lan_tx_pkts']} pkts", "info", "INFO")
    row(f"Idle disk write_bytes ({idle['window_s']:.0f}s)", f"{idle['write_bytes']} B (wchar={idle['wchar']})", "0 B", mark(idle["write_bytes"] == 0))

    play = d["playing"]
    row(f"Playing CPU ({play['window_s']:.0f}s)", f"{play['cpu_pct_core']:.3f}% ({play['cpu_ticks']} ticks)", "< 1.0% core", mark(play["cpu_pct_core"] < 1.0))
    row(f"Playing wakeups ({play['window_s']:.0f}s)", f"{play['vol_ctxt']} ({play['vol_ctxt_per_s']:.2f}/s)", "info", "INFO")
    row(f"Playing net lo TX ({play['window_s']:.0f}s)", f"{play['lo_tx_bytes']} B / {play['lo_tx_pkts']} pkts", "info", "INFO")

    lat = d["latency"]
    for label, key, target_ms, target_txt in [
        ("status IPC p95 (3x300)", "status", 10.0, "< 10 ms"),
        ("btn->desktop p95 (3x200)", "button_desktop", 150.0, "< 150 ms LAN"),
        ("btn->phone p95 (3x200)", "button_phone", 150.0, "< 150 ms LAN"),
        ("move->phone p95 (3x30)", "move_to_phone", 2000.0, "< 2000 ms"),
        ("move->desktop p95 (3x30)", "move_to_desktop", 2000.0, "< 2000 ms"),
    ]:
        x = lat[key]
        val = f"p95={x['p95_med_ms']:.2f} ({x['p95_min_ms']:.2f}-{x['p95_max_ms']:.2f}) ms"
        row(label, val, target_txt, mark(x["p95_max_ms"] < target_ms))

    ra = d["reconnect"]["aeri"]
    rp = d["reconnect"]["phone"]
    row("Reconnect Aeri (n=3)", f"{ra['median_ms']:.1f} ms ({ra['min_ms']:.1f}-{ra['max_ms']:.1f})", "< 5000 ms", mark(ra["max_ms"] < 5000.0))
    row("Reconnect Phone (n=3)", f"{rp['median_ms']:.1f} ms ({rp['min_ms']:.1f}-{rp['max_ms']:.1f})", "< 5000 ms", mark(rp["max_ms"] < 5000.0))

    sk = d["soak"]
    row(
        f"Soak leak ({sk['commands']}c/{sk['moves']}m)",
        f"dFD={sk['fd_delta']:+d}, dPSS={sk['pss_delta_kib']:+d} KiB",
        "no leaks",
        mark(sk["fd_delta"] <= 1 and sk["pss_delta_kib"] <= 8192),
    )

print()
print("Note: simulated peers on one machine (loopback). Real-device LAN numbers will be higher.")
PY
