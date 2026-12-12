#!/usr/bin/env bash
# Measure the quality baseline of Discovery and the repo policy (issue #66).
#
# Usage: bash scripts/quality_baseline.sh [--split dev|test|all] [--keep] [--volume NAME]
#
# Exit codes: 0 the baseline ran, 2 usage or environment refusal, 3 the index never
# settled.
#
# What it does: builds the synthetic labelled corpus from
# `tests/fixtures/quality-corpus` into a kaseifu-bench workspace on an isolated
# indexed APFS volume, runs the bench's own manifest path (`validate`, `prepare`,
# `scatter`, `run --system kaseifu`) so the metric comes from the bench and not from
# a copy of it here, then runs the policy recall fixture through the product's
# policy engine. Nothing is copied from a user document, a TREC body or a real path:
# every word in the corpus is invented or a neutral domain word.
#
# Metrics and denominators:
#   hit@1    inputs whose first candidate is the labelled sibling / evaluated inputs
#   recall@5 inputs whose sibling is within the top 5 / evaluated inputs
#   policy   files whose matched rule is the labelled one / labelled files
#
# The bench reports recall at 1, 5, 10, 20, 50 and 100; there is no recall@3, so the
# plan's "recall@3" is measured as recall@5 (one labelled sibling per input).
#
# The gate is "does not get worse": compare these numbers before and after a change.
set -u

SPLIT="dev"
KEEP=0
VOLUME="KASEIFUQUALITY"

usage() { sed -n '2,20p' "$0" | sed 's/^# //; s/^#$//'; }

while [ $# -gt 0 ]; do
    case "$1" in
        --split) SPLIT="${2:-}"; shift 2 ;;
        --keep) KEEP=1; shift ;;
        --volume) VOLUME="${2:-}"; shift 2 ;;
        -h|--help) usage; exit 0 ;;
        *) printf 'unknown argument: %s\n' "$1" >&2; usage >&2; exit 2 ;;
    esac
done
case "$SPLIT" in
    dev|test|all) ;;
    *) printf 'refused: --split must be dev, test or all\n' >&2; exit 2 ;;
esac
if [ "$(uname -s)" != "Darwin" ]; then
    printf 'refused: this measures macOS Spotlight; host is %s\n' "$(uname -s)" >&2
    exit 2
fi
for tool in hdiutil mdutil mdimport mdfind cupsfilter textutil iconv; do
    command -v "$tool" >/dev/null 2>&1 || { printf 'refused: %s is not on PATH\n' "$tool" >&2; exit 2; }
done

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
FIXTURE="$ROOT/tests/fixtures/quality-corpus"
BENCH="$ROOT/target/debug/kaseifu-bench"
if [ ! -x "$BENCH" ]; then
    printf 'building the benchmark binary...\n'
    ( cd "$ROOT" && cargo build --bin kaseifu-bench >/dev/null 2>&1 ) \
        || { printf 'failed: cargo build --bin kaseifu-bench\n' >&2; exit 2; }
fi
MOUNT="/Volumes/$VOLUME"
if [ -e "$MOUNT" ]; then
    printf 'refused: %s is already mounted; pass --volume for another name\n' "$MOUNT" >&2
    exit 2
fi

WORK="${TMPDIR:-/tmp}/kaseifu-quality-$$"
IMG="$WORK/quality.sparseimage"
ATTACHED=0
cleanup() {
    if [ "$KEEP" = "1" ]; then
        printf 'kept: %s (mounted at %s; detach with hdiutil detach %s)\n' \
            "$IMG" "$MOUNT" "$MOUNT"
        return
    fi
    if [ "$ATTACHED" = "1" ]; then hdiutil detach "$MOUNT" >/dev/null 2>&1 || true; fi
    rm -rf "$WORK"
}
trap cleanup EXIT INT TERM

mkdir -p "$WORK"
hdiutil create -size 200m -fs APFS -volname "$VOLUME" -type SPARSE -quiet "$IMG" || exit 2
hdiutil attach "$IMG" -nobrowse -noautoopen >/dev/null || exit 2
ATTACHED=1
for _ in $(seq 1 30); do
    case "$(mdutil -s "$MOUNT" 2>&1)" in *Transitioning*) sleep 2 ;; *) break ;; esac
done
mdutil -i on "$MOUNT" >/dev/null 2>&1 || { printf 'failed: mdutil -i on\n' >&2; exit 2; }
for _ in $(seq 1 30); do
    mdutil -s "$MOUNT" 2>&1 | grep -q 'Indexing enabled' && break
    sleep 1
done

WS="$MOUNT/bench"
CORPUS="$WS/corpus"
mkdir -p "$WS/datasets" "$CORPUS"
case "$SPLIT" in
    dev) cp "$FIXTURE/qrels-dev.txt" "$WS/datasets/qrels.txt" ;;
    test) cp "$FIXTURE/qrels-test.txt" "$WS/datasets/qrels.txt" ;;
    all) cp "$FIXTURE/qrels.txt" "$WS/datasets/qrels.txt" ;;
esac
QRELS="$WS/datasets/qrels.txt"

# The corpus is written from the fixture text, one format per topic, so the repo
# holds text only. Doc ids are the file stems; the bench reads them back from the
# scatter manifest.
# The bench scatters every document as `.txt` (`scatter --filename` says "the
# extension is fixed to .txt"), so its manifest path carries text only. The four
# format topics (PDF, DOCX, HTML, Shift_JIS) are therefore measured separately
# below, through the product's own `discover`, on a corpus that keeps its formats.
for source in "$FIXTURE"/docs/*.txt; do
    cp "$source" "$CORPUS/$(basename "$source")"
done
printf 'corpus: %s documents (%s split)\n' \
    "$(find "$CORPUS" -type f | wc -l | tr -d ' ')" "$SPLIT"

$BENCH --workspace "$WS" validate --qrels "$QRELS" >/dev/null 2>&1 || true
$BENCH --workspace "$WS" prepare --qrels "$QRELS" >/dev/null 2>&1 \
    || { printf 'failed: prepare\n' >&2; exit 2; }
$BENCH --workspace "$WS" scatter >/dev/null 2>&1 \
    || { printf 'failed: scatter\n' >&2; exit 2; }
mdimport -i "$WS/workspace/scattered" >/dev/null 2>&1 || true

# `check-index` samples a few documents rather than every one, so it can pass while
# the rest of the corpus is still being indexed: two evaluations of the same
# scattered corpus were seen to disagree by two inputs (2/6 and 4/6 on the test
# split). Evaluate twice and keep the number only when both runs agree, retrying
# while the index catches up. Never record a number the index has not settled for.
ready=0
for attempt in $(seq 1 40); do
    if $BENCH --workspace "$WS" check-index >/dev/null 2>&1; then ready=1; break; fi
    if [ "$attempt" = "6" ] || [ "$attempt" = "15" ] || [ "$attempt" = "25" ]; then
        mdimport -i "$WS/workspace/scattered" >/dev/null 2>&1 || true
    fi
    sleep 3
done
if [ "$ready" != "1" ]; then
    printf 'failed: the scattered corpus never became searchable\n' >&2
    $BENCH --workspace "$WS" check-index 2>&1 | tail -4 >&2
    exit 3
fi

measure() { # $1 = the json file the run writes; retries because a run can fail
    local out="$1" tries=0
    while [ "$tries" -lt 3 ]; do
        if $BENCH --workspace "$WS" run --system kaseifu --qrels "$QRELS" --format json \
            > "$out" 2>"$out.err"; then
            return 0
        fi
        tries=$((tries + 1))
        sleep 3
    done
    printf 'failed: run --system kaseifu (last error follows)\n' >&2
    tail -3 "$out.err" >&2 2>/dev/null || true
    return 1
}

RUN_JSON="$WORK/run.json"
STABLE=0
for attempt in $(seq 1 3); do
    measure "$WORK/run-a.json" || { printf 'failed: run --system kaseifu\n' >&2; exit 2; }
    sleep 2
    measure "$WORK/run-b.json" || { printf 'failed: run --system kaseifu\n' >&2; exit 2; }
    PICK=$(python3 - "$WORK/run-a.json" "$WORK/run-b.json" <<'PY'
import json, sys

def shape(path):
    run = json.load(open(path)).get("results") or {}
    recall = run.get("recall_at_k") or {}
    return (run.get("hits"), run.get("evaluated"), recall.get("5"))

a, b = shape(sys.argv[1]), shape(sys.argv[2])
print("stable" if a == b else "two runs disagreed: %s vs %s" % (a, b))
PY
)
    if [ "$PICK" = "stable" ]; then
        cp "$WORK/run-b.json" "$RUN_JSON"
        STABLE=1
        break
    fi
    printf 'index still settling (%s); retrying\n' "$PICK" >&2
    sleep 5
done
if [ "$STABLE" != "1" ]; then
    printf 'failed: two evaluations of the same corpus disagreed; the index never settled\n' >&2
    exit 3
fi
printf 'stability: two consecutive evaluations agreed\n'
python3 - "$RUN_JSON" "$SPLIT" <<'PY'
import json, sys
report = json.load(open(sys.argv[1]))
run = report.get("results", report)
recall = run.get("recall_at_k") or {}
r5 = recall.get("5") or recall.get("5.0") or 0.0
evaluated = run.get("evaluated", 0)
print("== Discovery (kaseifu system, %s split)" % sys.argv[2])
print("evaluated inputs: %d" % evaluated)
print("hit@1:    %.3f  (%d / %d)" % (run.get("hit_at_1", 0.0), run.get("hits", 0), evaluated))
print("recall@5: %.3f  (%d / %d)" % (r5, round(r5 * evaluated), evaluated))
print("recall thresholds the bench reports: %s" % ",".join(sorted(recall, key=float)))
print("coverage: %.3f" % run.get("coverage", 0.0))
diag = report.get("diagnostics") or {}
if diag:
    print("inputs with zero candidates: %s / %s" % (
        diag.get("inputs_with_zero_candidates"), diag.get("inputs")))
PY

printf '\n== Policy (3 rules x 10 files)\n'
( cd "$ROOT" && cargo test --quiet --test v144_quality_policy_recall_test -- --nocapture 2>/dev/null \
    | grep -E '^policy recall:' ) || printf 'policy recall: test did not report (see cargo test v144)\n'

# ---------------------------------------------------------------------------
# Format topics through the product path.
#
# The bench cannot carry these: `scatter` fixes every document's extension to
# .txt, so a PDF or a Shift_JIS file would be read as plain text bytes. Here the
# corpus keeps its formats and the question is the product's own: does `discover`
# on the target name the directory that holds the sibling?
# ---------------------------------------------------------------------------
printf '\n== Format topics (product path, 4 topics)\n'
FMT="$MOUNT/fmt"
found=0
for topic in t1:pdf t4:docx t7:html t3:sjis; do
    name="${topic%%:*}"; kind="${topic##*:}"
    target="$FIXTURE/docs/$name-target.txt"
    sibling="$FIXTURE/docs/$name-sibling.txt"
    inbox="$FMT/$name/inbox"; sib="$FMT/$name/topic"
    mkdir -p "$inbox" "$sib"
    cp "$FIXTURE/docs/$name-unrelated.txt" "$FMT/$name/other.txt"
    case "$kind" in
        pdf)
            cupsfilter -i text/plain -m application/pdf "$target" > "$inbox/target.pdf" 2>/dev/null
            cupsfilter -i text/plain -m application/pdf "$sibling" > "$sib/sibling.pdf" 2>/dev/null
            ;;
        docx)
            textutil -convert docx -output "$inbox/target.docx" "$target" >/dev/null 2>&1
            textutil -convert docx -output "$sib/sibling.docx" "$sibling" >/dev/null 2>&1
            ;;
        html)
            { printf '<html><body><p>'; tr -d '\n' < "$target"; printf '</p></body></html>\n'; } > "$inbox/target.html"
            { printf '<html><body><p>'; tr -d '\n' < "$sibling"; printf '</p></body></html>\n'; } > "$sib/sibling.html"
            ;;
        sjis)
            iconv -f UTF-8 -t SHIFT_JIS "$target" > "$inbox/target.txt"
            cp "$sibling" "$sib/sibling.txt"
            ;;
    esac
done
mdimport -i "$FMT" >/dev/null 2>&1 || true
sleep 20
for topic in t1:pdf t4:docx t7:html t3:sjis; do
    name="${topic%%:*}"; kind="${topic##*:}"
    target=$(find "$FMT/$name/inbox" -type f | head -1)
    out=$(HOME="$WORK/home" KASEIFU_KEY_SOURCE=env KASEIFU_NO_COMPLETION_UPDATE=1 \
        "$ROOT/target/debug/kaseifu" discover "$target" --roots "$FMT/$name" \
        --format json 2>/dev/null)
    hit=$(printf '%s' "$out" | python3 -c 'import json,sys;
d=json.load(sys.stdin)
print(1 if any("/topic" in c.get("path","") for c in d) else 0)' 2>/dev/null || echo 0)
    found=$((found + hit))
    printf '%-10s sibling directory named: %s\n' "$name ($kind)" "$hit"
done
printf 'format topics: %d / 4 (sibling directory named by discover)\n' "$found"

printf '\nbaseline complete. Record the numbers in\n'
printf 'documents/plans/dev/20261212e-issue66-quality-measurement.md.\n'
