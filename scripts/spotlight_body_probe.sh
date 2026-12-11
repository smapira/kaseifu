#!/usr/bin/env bash
# Measure what macOS Spotlight does with document bodies, before changing
# Discovery's body terms or its query shape (#62, #63).
#
# Usage: bash scripts/spotlight_body_probe.sh [--keep] [--volume NAME] [--size SIZE]
#
# Exit codes: 0 the probe ran to completion (it is a report, not a gate),
#             2 usage or environment refusal, 3 indexing never settled.
#
# What it builds: a 200 MB sparse APFS disk image (disk images are excluded
# from indexing by default, so no user volume is touched), a synthetic corpus
# of invented words, and a table of query -> hit count -> files. The corpus is
# created from scratch each run; nothing is copied from a user document and no
# TREC text is used.
#
# It answers four questions that a rule change depends on:
#   1. Is a document body readable back through `mdls`? (Measured: no.)
#   2. Which formats does the index carry text for, and does a text-free file
#      stay out?
#   3. Does a Han-only (Chinese) body term match anything, and does a two-
#      character bigram query chain do better?
#   4. Does a Thai body term match, and what does a prefix wildcard do?
# The numbers this prints for the 2026-12-12 corpus are recorded in
# documents/plans/dev/20261212a-issue63-body-formats.md and
# documents/plans/dev/20261212b-issue62-non-spacing-scripts.md.
#
# Do not run this as a background job of a non-interactive shell and expect the
# quality gate to pass afterwards: that is a separate PTY fact recorded in
# .github/skills/spotlight-body-query-measurement/SKILL.md section 8.
set -u

VOLUME="KASEIFUMEASURE"
SIZE="200m"
KEEP=0

usage() {
    sed -n '2,12p' "$0" | sed 's/^# //; s/^#$//'
}

while [ $# -gt 0 ]; do
    case "$1" in
        --keep) KEEP=1; shift ;;
        --volume) VOLUME="${2:-}"; shift 2 ;;
        --size) SIZE="${2:-}"; shift 2 ;;
        -h|--help) usage; exit 0 ;;
        *) printf 'unknown argument: %s\n' "$1" >&2; usage >&2; exit 2 ;;
    esac
done

if [ -z "$VOLUME" ]; then
    printf 'refused: --volume needs a name\n' >&2
    exit 2
fi

if [ "$(uname -s)" != "Darwin" ]; then
    printf 'refused: this measures macOS Spotlight, and this host is %s\n' \
        "$(uname -s)" >&2
    exit 2
fi

for tool in hdiutil mdutil mdimport mdfind mdls cupsfilter textutil python3; do
    if ! command -v "$tool" >/dev/null 2>&1; then
        printf 'refused: %s is not on PATH\n' "$tool" >&2
        exit 2
    fi
done

MOUNT="/Volumes/$VOLUME"
if [ -e "$MOUNT" ]; then
    printf 'refused: %s is already mounted; pass --volume to use another name\n' \
        "$MOUNT" >&2
    exit 2
fi

WORK="${TMPDIR:-/tmp}/kaseifu-probe-$$"
IMG="$WORK/probe.sparseimage"
ATTACHED=0

cleanup() {
    if [ "$ATTACHED" = "1" ]; then
        hdiutil detach "$MOUNT" >/dev/null 2>&1 || true
    fi
    if [ "$KEEP" = "1" ]; then
        printf 'kept: image %s\n' "$IMG"
        printf 'kept: detach with `hdiutil detach %s`\n' "$MOUNT"
        return
    fi
    rm -rf "$WORK"
}
trap cleanup EXIT INT TERM

printf 'KASEIFU / SPOTLIGHT BODY PROBE\n'
printf 'volume: %s  size: %s\n\n' "$MOUNT" "$SIZE"

mkdir -p "$WORK"
hdiutil create -size "$SIZE" -fs APFS -volname "$VOLUME" -type SPARSE -quiet "$IMG" || {
    printf 'failed: hdiutil create\n' >&2
    exit 2
}
hdiutil attach "$IMG" -nobrowse -noautoopen >/dev/null || {
    printf 'failed: hdiutil attach\n' >&2
    exit 2
}
ATTACHED=1

# The volume needs a moment to settle out of the transitional indexing state.
for _ in $(seq 1 30); do
    state=$(mdutil -s "$MOUNT" 2>&1)
    case "$state" in
        *Transitioning*) sleep 2 ;;
        *) break ;;
    esac
done
mdutil -i on "$MOUNT" >/dev/null 2>&1 || {
    printf 'failed: mdutil -i on %s\n' "$MOUNT" >&2
    exit 2
}
# Enabling indexing is itself asynchronous; importing before it takes effect
# leaves the corpus out of the index and every query below would answer 0.
for _ in $(seq 1 30); do
    mdutil -s "$MOUNT" 2>&1 | grep -q 'Indexing enabled' && break
    sleep 1
done

CORPUS="$MOUNT/corpus"
mkdir -p "$CORPUS/s63/inbox" "$CORPUS/s63/archive" \
    "$CORPUS/s62/en" "$CORPUS/s62/ru" "$CORPUS/s62/th" "$CORPUS/s62/zh"

# Each corpus line is one line of invented words, so a hit is unambiguous.
printf '%s\n' 'zarnex quillon brimfast ledger report audit' > "$WORK/line.txt"
cupsfilter -i text/plain -m application/pdf "$WORK/line.txt" \
    > "$CORPUS/s63/inbox/ledger-report.pdf" 2>/dev/null || true
printf '%s\n' 'zarnex ledger draft quillon' > "$WORK/line2.txt"
cupsfilter -i text/plain -m application/pdf "$WORK/line2.txt" \
    > "$CORPUS/s63/archive/ledger-draft.pdf" 2>/dev/null || true
printf '%s\n' 'zarnex quillon brimfast ledger report archive' > "$WORK/line3.txt"
textutil -convert docx -output "$CORPUS/s63/archive/old-report.docx" \
    "$WORK/line3.txt" >/dev/null 2>&1 || true
printf '%s\n' '<html><body><h1>zarnex</h1><p>quillon ledger policy brimfast</p></body></html>' \
    > "$CORPUS/s63/archive/policy.html"
printf '%s\n' 'zarnex quillon brimfast ledger report' \
    > "$CORPUS/s63/archive/plain.txt"

# A PDF with no text layer: one page, one filled rectangle, no strings.
python3 - "$CORPUS/s63/archive/blank.pdf" <<'PY'
import sys
content = b"0 0 0 rg 20 20 100 100 re f\n"
objects = [
    b"<< /Type /Catalog /Pages 2 0 R >>",
    b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
    b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Contents 4 0 R >>",
    b"<< /Length %d >>\nstream\n" % len(content) + content + b"endstream",
]
out = bytearray(b"%PDF-1.4\n")
offsets = []
for index, body in enumerate(objects, start=1):
    offsets.append(len(out))
    out += b"%d 0 obj\n" % index + body + b"\nendobj\n"
xref = len(out)
out += b"xref\n0 %d\n" % (len(objects) + 1)
out += b"0000000000 65535 f \n"
for offset in offsets:
    out += b"%010d 00000 n \n" % offset
out += b"trailer\n<< /Size %d /Root 1 0 R >>\nstartxref\n%d\n%%%%EOF\n" % (
    len(objects) + 1, xref)
open(sys.argv[1], "wb").write(bytes(out))
PY

printf '%s\n' 'zarnex quillon brimfast ledger report' > "$CORPUS/s62/en/target.txt"
printf '%s\n' 'zarnex ledger notes' > "$CORPUS/s62/en/note.txt"
printf '%s\n' 'московский прогноз о погоде сегодня' > "$CORPUS/s62/ru/target.txt"
printf '%s\n' 'погода москва прогноз отчёт' > "$CORPUS/s62/ru/report.txt"
printf '%s\n' 'รายงานประจำปีสำนักงานกรุงเทพ' > "$CORPUS/s62/th/target.txt"
printf '%s\n' 'รายงานประจำปีสำนักงาน' > "$CORPUS/s62/th/report.txt"
printf '%s\n' '我今天去公司开会' > "$CORPUS/s62/zh/target.txt"
printf '%s\n' '今天公司开会通知' > "$CORPUS/s62/zh/note.txt"

TOTAL=$(find "$CORPUS" -type f | wc -l | tr -d ' ')
printf 'corpus: %s files under %s\n\n' "$TOTAL" "$CORPUS"

mdimport -i "$CORPUS" >/dev/null 2>&1 || true

# Indexing is asynchronous. A single early answer is a false negative waiting to
# be recorded, so wait for a non-zero count that is the same twice in a row; a
# count of 0 is never treated as settled, because it is what an index that is
# still filling in answers. Measured 2026-12-12: the same predicate returned 0
# three seconds after the import and 2 once the index had settled.
previous=0
settled=0
for attempt in $(seq 1 40); do
    count=$(mdfind -onlyin "$CORPUS" 'zarnex' 2>/dev/null | wc -l | tr -d ' ')
    if [ "$count" -gt 0 ] && [ "$count" = "$previous" ]; then settled=1; break; fi
    # One re-import part-way through: an import that raced the volume coming up
    # is the other way to sit at 0 forever.
    if [ "$attempt" = "6" ]; then
        mdimport -i "$CORPUS" >/dev/null 2>&1 || true
    fi
    previous=$count
    sleep 3
done
if [ "$settled" != "1" ]; then
    printf 'failed: the index never showed a stable non-zero count in 120 s\n' >&2
    printf 'hint: check `mdutil -s %s` and that mdimport can read the corpus\n' \
        "$MOUNT" >&2
    exit 3
fi

hits() { # label, predicate
    local found
    found=$(mdfind -onlyin "$CORPUS" "$2" 2>/dev/null \
        | sed "s#^$CORPUS/##" | sort | tr '\n' ' ')
    local count
    count=$(mdfind -onlyin "$CORPUS" "$2" 2>/dev/null | wc -l | tr -d ' ')
    printf '%-44s %2s/%s  %s\n' "$1" "$count" "$TOTAL" "$found"
}

printf '== is the body readable back through mdls?\n'
for file in inbox/ledger-report.pdf archive/old-report.docx \
    archive/policy.html archive/plain.txt; do
    printf '%-44s %s\n' "mdls $file" \
        "$(mdls -name kMDItemTextContent "$CORPUS/s63/$file" 2>/dev/null | sed 's/^kMDItemTextContent *= *//')"
done

printf '\n== which formats carry indexed body text?\n'
hits "TextContent == 'zarnex'" "kMDItemTextContent == 'zarnex'"
hits "TextContent == 'brimfast'" "kMDItemTextContent == 'brimfast'"

printf '\n== Han-only (Chinese) body terms\n'
hits "current: whole sentence" "kMDItemTextContent == '我今天去公司开会'"
hits "bigrams OR 3 (开会|今天|公司)" \
    "kMDItemTextContent == '开会' || kMDItemTextContent == '今天' || kMDItemTextContent == '公司'"
hits "single bigram: 今天" "kMDItemTextContent == '今天'"

printf '\n== Thai body terms\n'
hits "current: whole sentence" "kMDItemTextContent == 'รายงานประจำปีสำนักงานกรุงเทพ'"
hits "word: สำนักงาน" "kMDItemTextContent == 'สำนักงาน'"
hits "word: ประจำปี" "kMDItemTextContent == 'ประจำปี'"
hits "prefix wildcard: รายงาน*" "kMDItemTextContent == 'รายงาน*'"

printf '\n== Cyrillic one-character function word\n'
hits "AND with о" 'московский о погоде прогноз сегодня'
hits "AND without о" 'московский погоде прогноз сегодня'

printf '\nprobe complete. Corpus shape and the 2026-12-12 numbers are in the\n'
printf 'plan documents for issue #62 and #63.\n'
