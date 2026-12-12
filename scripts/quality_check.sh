#!/usr/bin/env bash
# kaseifu quality gate - run locally and in CI with the same script.
#
# Usage: bash scripts/quality_check.sh
#
# Steps: rustfmt, Clippy (-D warnings), cargo test, complexity analysis
# (rust-code-analysis-cli + scripts/complexity_report.py), report self-test,
# TREC ingest tool tests, best-effort coverage. Every step keeps its exit code,
# failures are aggregated, remaining checks still run, and a final summary
# decides OVERALL PASS/FAIL. Exit 0 on pass, 1 on failure.
#
# Complexity tool setup (once):
#   cargo install rust-code-analysis-cli --version 0.0.25 --locked
# NOTE: --locked is required; without it the 2023-era dependency set drifts
# (tree-sitter type mismatch, E0308) on modern toolchains.
set -u

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

REPORT_DIR="reports/quality"
LOG_DIR="$REPORT_DIR/logs"
RAW_DIR="$REPORT_DIR/raw"
BASELINE="$REPORT_DIR/baseline.json"
COMPLEXITY_JSON="$REPORT_DIR/complexity.json"
SUMMARY_JSON="$REPORT_DIR/complexity-summary.json"
mkdir -p "$LOG_DIR" "$RAW_DIR"

PASS=0
FAIL=0
GATE_FAIL=0
declare -a ROWS=()

record() { # name status detail gating(y/n)
    ROWS+=("$1|$2|$3")
    if [ "$2" = "PASS" ] || [ "$2" = "SKIP" ]; then
        PASS=$((PASS + 1))
    else
        FAIL=$((FAIL + 1))
        if [ "${4:-y}" = "y" ]; then
            GATE_FAIL=1
        fi
    fi
    printf '%-22s %-6s %s\n' "$1" "$2" "$3"
}

run_step() { # logfile, then command...
    local log="$1"; shift
    "$@" >"$log" 2>&1
    return $?
}

echo "KASEIFU / QUALITY CHECK"
echo "root: $ROOT"
echo ""

# 1. rustfmt (CI fails on any violation)
if run_step "$LOG_DIR/fmt.log" cargo fmt --all -- --check; then
    record "rustfmt" "PASS" "violations 0" y
else
    record "rustfmt" "FAIL" "violations found (see $LOG_DIR/fmt.log)" y
fi

# 2. Clippy (CI fails on any warning; no broad allow in codebase)
if run_step "$LOG_DIR/clippy.log" cargo clippy --all-targets --all-features -- -D warnings; then
    record "clippy" "PASS" "warnings 0" y
else
    record "clippy" "FAIL" "warnings found (see $LOG_DIR/clippy.log)" y
fi

# 3. cargo test (real API keys never required: mock-based suite)
if run_step "$LOG_DIR/test.log" cargo test --all-targets --all-features; then
    PASSED=$(grep -h "test result:" "$LOG_DIR/test.log" | awk -F'[ ;]+' '{p+=$4} END {print p+0}')
    FAILED=$(grep -h "test result:" "$LOG_DIR/test.log" | awk -F'[ ;]+' '{f+=$6} END {print f+0}')
    record "cargo-test" "PASS" "passed $PASSED, failed $FAILED" y
else
    FAILED=$(grep -h "test result:" "$LOG_DIR/test.log" | awk -F'[ ;]+' '{f+=$6} END {print f+0}')
    record "cargo-test" "FAIL" "failures: ${FAILED:-?} (see $LOG_DIR/test.log)" y
fi

# 4. Complexity analysis
if ! command -v rust-code-analysis-cli >/dev/null 2>&1; then
    record "complexity" "FAIL" "tool missing; run: cargo install rust-code-analysis-cli --version 0.0.25 --locked" y
else
    INSTALLED_VERSION="$(rust-code-analysis-cli --version 2>/dev/null | awk '{print $NF}')"
    rm -rf "$RAW_DIR"
    mkdir -p "$RAW_DIR"
    if run_step "$LOG_DIR/complexity-analyze.log" rust-code-analysis-cli -m -p src -O json -o "$RAW_DIR"; then
        if run_step "$LOG_DIR/complexity-normalize.log" python3 scripts/complexity_report.py normalize --raw "$RAW_DIR" --out "$REPORT_DIR" --tool-version "$INSTALLED_VERSION"; then
            record "complexity" "PASS" "analyzer $INSTALLED_VERSION" y
            cat "$LOG_DIR/complexity-normalize.log"
        else
            record "complexity" "FAIL" "normalization failed; refusing to treat gaps as CC 0 (see $LOG_DIR/complexity-normalize.log)" y
        fi
    else
        record "complexity" "FAIL" "analyzer failed; not treated as CC 0 (see $LOG_DIR/complexity-analyze.log)" y
    fi
fi

# 5. Baseline comparison (existing high-CC code never fails the gate by itself;
# only new functions >= 16 or worsening to >= 16 fail)
if [ -f "$COMPLEXITY_JSON" ] && [ -f "$BASELINE" ]; then
    if run_step "$LOG_DIR/baseline-check.log" python3 scripts/complexity_report.py check --current "$COMPLEXITY_JSON" --baseline "$BASELINE"; then
        record "baseline-gate" "PASS" "no new/worsened CC>=16" y
    else
        record "baseline-gate" "FAIL" "new or worsened CC>=16 (see $LOG_DIR/baseline-check.log)" y
    fi
    cat "$LOG_DIR/baseline-check.log"
elif [ -f "$COMPLEXITY_JSON" ]; then
    record "baseline-gate" "SKIP" "no baseline yet; create: python3 scripts/complexity_report.py baseline --current $COMPLEXITY_JSON --out $BASELINE" y
else
    record "baseline-gate" "SKIP" "no complexity report to compare" y
fi

# 6. Report self-test (section 13 cases)
if run_step "$LOG_DIR/report-selftest.log" python3 scripts/test_complexity_report.py; then
    record "report-tests" "PASS" "complexity_report self-tests green" y
else
    record "report-tests" "FAIL" "self-test failure (see $LOG_DIR/report-selftest.log)" y
fi

# 7. TREC ingest tool tests (Python standard library only; synthetic archives).
if run_step "$LOG_DIR/trec-ingest-tests.log" python3 -m unittest discover -s tools/trec/tests -p 'test_*.py'; then
    record "trec-ingest-tests" "PASS" "ingest_trec_shards tests green" y
else
    record "trec-ingest-tests" "FAIL" "ingest_trec_shards failure (see $LOG_DIR/trec-ingest-tests.log)" y
fi

# 8. Coverage: report-only, never gates (cargo-llvm-cov staged rollout per plan).
#
# llvm-cov/llvm-profdata must share the compiler's LLVM major version: a raw
# profile written by rustc's LLVM cannot be read by an older one ("raw profile
# version mismatch"). So pick a matching pair instead of a fixed precedence
# (Xcode's copy is Apple LLVM 21 while rustc 1.99 is LLVM 23).
llvm_major() { # tool-path -> LLVM major version, empty when unknown
    [ -n "${1:-}" ] || return 0
    "$1" --version 2>/dev/null \
        | sed -n 's/.*LLVM version:* *\([0-9][0-9]*\)\..*/\1/p' \
        | head -n 1
}

compiler_llvm_major() { # rustc -vV -> LLVM major version ("LLVM version: 23.1.3")
    rustc -vV 2>/dev/null | sed -n 's/^LLVM version:* *\([0-9][0-9]*\)\..*/\1/p'
}

llvm_bin_dirs() { # candidate dirs, best first: toolchain, installed LLVM, PATH
    local sysroot dir path
    local -a dirs=()
    sysroot="$(rustc --print sysroot 2>/dev/null || true)"
    for dir in "$sysroot"/lib/rustlib/*/bin /opt/homebrew/opt/llvm/bin /usr/local/opt/llvm/bin; do
        [ -d "$dir" ] && dirs+=("$dir")
    done
    while IFS= read -r path; do
        [ -n "$path" ] && dirs+=("$(dirname "$path")")
    done < <(type -ap llvm-profdata 2>/dev/null || true)
    [ "${#dirs[@]}" -gt 0 ] && printf '%s\n' "${dirs[@]}"
    return 0
}

cov_pick_matching() { # export the first pair whose LLVM major matches rustc
    local want dir cov prof
    want="$(compiler_llvm_major)"
    [ -n "$want" ] || return 1
    while IFS= read -r dir; do
        cov="$dir/llvm-cov"
        prof="$dir/llvm-profdata"
        [ -x "$cov" ] && [ -x "$prof" ] || continue
        [ "$(llvm_major "$cov")" = "$want" ] || continue
        [ "$(llvm_major "$prof")" = "$want" ] || continue
        export LLVM_COV="$cov" LLVM_PROFDATA="$prof"
        COV_REASON="LLVM major $want matches the compiler"
        return 0
    done < <(llvm_bin_dirs)
    return 1
}

cov_pick_xcode() { # last resort: Apple's copy, which may mismatch the compiler
    local cov prof
    cov="$(xcrun -f llvm-cov 2>/dev/null || true)"
    prof="$(xcrun -f llvm-profdata 2>/dev/null || true)"
    [ -x "$cov" ] && [ -x "$prof" ] || return 1
    export LLVM_COV="$cov" LLVM_PROFDATA="$prof"
    return 0
}

coverage_tools_note() { # export the tools and say in the log where they came from
    local want
    want="$(compiler_llvm_major)"
    COV_REASON=""
    if [ -n "${LLVM_COV:-}" ]; then
        echo "coverage tools: caller set LLVM_COV=${LLVM_COV}${LLVM_PROFDATA:+ LLVM_PROFDATA=${LLVM_PROFDATA}} (left as given)"
        echo "coverage tools: compiler LLVM major ${want:-unknown}, llvm-cov major $(llvm_major "${LLVM_COV:-}")"
        return 0
    fi
    if cov_pick_matching; then
        echo "coverage tools: llvm-cov ${LLVM_COV} (LLVM $(llvm_major "$LLVM_COV"))"
        echo "coverage tools: llvm-profdata ${LLVM_PROFDATA} (LLVM $(llvm_major "$LLVM_PROFDATA"))"
        echo "coverage tools: reason: ${COV_REASON}"
        return 0
    fi
    if cov_pick_xcode; then
        echo "coverage tools: llvm-cov ${LLVM_COV} (LLVM $(llvm_major "$LLVM_COV"))"
        echo "coverage tools: llvm-profdata ${LLVM_PROFDATA} (LLVM $(llvm_major "$LLVM_PROFDATA"))"
        echo "coverage tools: reason: no toolchain/installed LLVM matched compiler LLVM major ${want:-unknown}; fell back to Xcode's copy, which may reject rustc's raw profiles"
        return 0
    fi
    echo "coverage tools: no matching llvm-cov/llvm-profdata and no Xcode copy; leaving LLVM_COV/LLVM_PROFDATA unset"
}

if command -v cargo-llvm-cov >/dev/null 2>&1; then
    { coverage_tools_note; echo "coverage command: cargo llvm-cov --all-features --summary-only"; echo; } >"$LOG_DIR/coverage.log"
    if cargo llvm-cov --all-features --summary-only >>"$LOG_DIR/coverage.log" 2>&1; then
        COV=$(grep -a "^TOTAL" "$LOG_DIR/coverage.log" | grep -oE "[0-9]+\.[0-9]+%" | sed -n '3p')
        record "coverage" "PASS" "report-only (line ${COV:-see log})" n
    else
        record "coverage" "FAIL" "report-only, tool failed (see $LOG_DIR/coverage.log)" n
    fi
else
    record "coverage" "SKIP" "report-only (cargo-llvm-cov not installed)" n
fi

echo ""
echo "KASEIFU / QUALITY REPORT"
echo ""
if [ -f "$SUMMARY_JSON" ]; then
    python3 - "$SUMMARY_JSON" <<'EOF'
import json, sys
s = json.load(open(sys.argv[1]))
total = s["functions_analyzed"]
ratio = s["cc_10_or_below_ratio"] * 100
print("Cyclomatic Complexity")
print(f"  Functions analyzed     {total}")
print(f"  CC <= 10               {s['cc_1_10']}          {ratio:.1f}%")
print(f"  CC 11-15               {s['cc_11_15']}")
print(f"  CC >= 16               {s['cc_16_plus']}")
print(f"  Maximum CC             {s['max_cc']}")
print(f"  Average CC             {s['avg_cc']:.2f}")
print(f"  Target <= 10           95%         {'PASS' if ratio >= 95 else 'WATCH'}")
print(f"  Cognitive >= 21        {s['cognitive_21_plus']} (warn-only)")
print(f"  Lines >= 101           {s['sloc_101_plus']} (warn-only)")
print(f"  Unmeasurable           {s['unmeasurable_functions']} (excluded, never CC 0)")
EOF
fi
echo ""
for row in "${ROWS[@]}"; do
    echo "  $row"
done
echo ""
if [ "$GATE_FAIL" -eq 0 ]; then
    echo "OVERALL: PASS"
    exit 0
else
    echo "OVERALL: FAIL"
    exit 1
fi
