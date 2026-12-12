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
#   5. Does a Shift_JIS `.txt` get indexed at all, and what would decoding the
#      target's body buy (issue #65)?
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
# Issue #64: one topic per language where a sibling shares every content word and
# lacks only the function word. `other` shares part of the vocabulary and must stay
# out: it is the false-positive check for a rule that drops terms.
mkdir -p "$CORPUS/s64/ar" "$CORPUS/s64/ru" "$CORPUS/s64/vi"
printf '%s\n' 'في الرياض تقرير سنوي' > "$CORPUS/s64/ar/target.txt"
printf '%s\n' 'الرياض تقرير سنوي' > "$CORPUS/s64/ar/sib.txt"
printf '%s\n' 'تقرير الرياض' > "$CORPUS/s64/ar/other.txt"
printf '%s\n' 'о погоде москва прогноз' > "$CORPUS/s64/ru/target.txt"
printf '%s\n' 'погоде москва прогноз' > "$CORPUS/s64/ru/sib.txt"
printf '%s\n' 'москва прогноз' > "$CORPUS/s64/ru/other.txt"
printf '%s\n' 'cà phê sữa đá' > "$CORPUS/s64/vi/target.txt"
printf '%s\n' 'cà phê sữa' > "$CORPUS/s64/vi/sib.txt"
printf '%s\n' 'cà phê' > "$CORPUS/s64/vi/other.txt"
printf '%s\n' '今天公司开会通知' > "$CORPUS/s62/zh/note.txt"

# Issue #65: the same two documents in UTF-8 and in Shift_JIS, plus one mixed
# folder (Shift_JIS target, UTF-8 sibling). iconv is not required: without it the
# section reports that it was skipped.
mkdir -p "$CORPUS/s65/sjis/inbox" "$CORPUS/s65/sjis/topic-a" \
    "$CORPUS/s65/utf8/inbox" "$CORPUS/s65/utf8/topic-a" \
    "$CORPUS/s65/mixed/inbox" "$CORPUS/s65/mixed/topic-a"
printf '%s\n' '東京都に住んでいます。東京の会社に通っています。' > "$WORK/s65-1.txt"
printf '%s\n' '東京の会社に通っています。東京都の天気は晴れです。' > "$WORK/s65-2.txt"
cp "$WORK/s65-1.txt" "$CORPUS/s65/utf8/inbox/note.txt"
cp "$WORK/s65-2.txt" "$CORPUS/s65/utf8/topic-a/report.txt"
SJIS=0
if command -v iconv >/dev/null 2>&1; then
    iconv -f UTF-8 -t SHIFT_JIS "$WORK/s65-1.txt" > "$CORPUS/s65/sjis/inbox/note.txt" \
        && iconv -f UTF-8 -t SHIFT_JIS "$WORK/s65-2.txt" > "$CORPUS/s65/sjis/topic-a/report.txt" \
        && SJIS=1 || SJIS=0
fi
if [ "$SJIS" = "1" ]; then
    iconv -f UTF-8 -t SHIFT_JIS "$WORK/s65-1.txt" > "$CORPUS/s65/mixed/inbox/note.txt"
    cp "$WORK/s65-2.txt" "$CORPUS/s65/mixed/topic-a/report.txt"
fi

TOTAL=$(find "$CORPUS" -type f | wc -l | tr -d ' ')
printf 'corpus: %s files under %s\n\n' "$TOTAL" "$CORPUS"

mdimport -i "$CORPUS" >/dev/null 2>&1 || true

# Indexing is asynchronous and it fills in stages: the text attributes of every
# file land first, and the Han/Thai term tables later. A single query that has
# stopped moving is therefore not enough, and neither is "twice in a row" - two
# samples fit inside one stage. Wait until the *whole answer vector* is identical
# in three consecutive samples, and never treat an all-zero vector as settled
# (that is what an index that is still filling in answers).
#
# Stability across volumes, measured 2026-12-12 on two freshly created volumes
# with the same corpus, two samples each: the sibling counts below did not move
# (Han bigrams 2/2, Thai prefix wildcard 2/2, Han whole sentence 0/2, Thai whole
# sentence 0/2). What can move is whether a whole-sentence term matches *its own*
# document (1 or 0 depending on the volume). So quote sibling counts, and read a
# bare zero on a self-match as "no answer", not as a measurement.
answer_vector() {
    local zarnex zh th ru
    zarnex=$(mdfind -onlyin "$CORPUS" "kMDItemTextContent == 'zarnex'" 2>/dev/null | wc -l | tr -d ' ')
    zh=$(mdfind -onlyin "$CORPUS" "kMDItemTextContent == '开会' || kMDItemTextContent == '今天' || kMDItemTextContent == '公司'" 2>/dev/null | wc -l | tr -d ' ')
    th=$(mdfind -onlyin "$CORPUS" "kMDItemTextContent == 'รายงาน*'" 2>/dev/null | wc -l | tr -d ' ')
    ru=$(mdfind -onlyin "$CORPUS" 'московский о погоде прогноз сегодня' 2>/dev/null | wc -l | tr -d ' ')
    printf '%s:%s:%s:%s' "$zarnex" "$zh" "$th" "$ru"
}

previous=""
before_that=""
settled=0
for attempt in $(seq 1 40); do
    current=$(answer_vector)
    if [ "$current" = "$previous" ] && [ "$current" = "$before_that" ] \
        && [ "${current%%:*}" != "0" ]; then
        settled=1
        break
    fi
    # One re-import part-way through: an import that raced the volume coming up
    # is the other way to sit at zero forever.
    if [ "$attempt" = "8" ]; then
        mdimport -i "$CORPUS" >/dev/null 2>&1 || true
    fi
    before_that=$previous
    previous=$current
    sleep 3
done
if [ "$settled" != "1" ]; then
    printf 'failed: the index never produced a stable non-zero answer in 120 s\n' >&2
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

printf '\n== Shift_JIS body (issue #65)\n'
scoped() { # label, subdir, predicate
    local found count
    found=$(mdfind -onlyin "$CORPUS/$2" "$3" 2>/dev/null \
        | sed "s#^$CORPUS/$2/##" | sort | tr '\n' ' ')
    count=$(mdfind -onlyin "$CORPUS/$2" "$3" 2>/dev/null | wc -l | tr -d ' ')
    printf '%-44s %2s/2  %s\n' "$1" "$count" "$found"
}
if [ "$SJIS" = "1" ]; then
    # The main settle check watches a s63 document; the s65 tree is indexed in the
    # same pass but can land later, and a zero here would be a false negative.
    printf 's65 files: %s\n' "$(find "$CORPUS/s65" -type f | wc -l | tr -d ' ')"
    previous=-1
    for attempt in $(seq 1 40); do
        count=$(mdfind -onlyin "$CORPUS/s65/utf8" "会社" 2>/dev/null | wc -l | tr -d ' ')
        [ "$count" -gt 0 ] && [ "$count" = "$previous" ] && break
        if [ "$attempt" = "6" ] || [ "$attempt" = "15" ]; then
            mdimport -i "$CORPUS/s65" >/dev/null 2>&1 || true
        fi
        previous=$count
        sleep 3
    done
    printf 's65 settled at %s\n' "$count"
    scoped "UTF-8 control: 会社" s65/utf8 "会社"
    scoped "Shift_JIS: 会社" s65/sjis "会社"
    scoped "mixed: decoded OR terms" s65/mixed \
        "kMDItemTextContent == '会社' || kMDItemTextContent == '東京'"
else
    printf 'skipped: iconv is not on PATH\n'
fi

printf '\n== issue #64: language-specific function words\n'
# The s64 tree is indexed in the same pass as the rest, but it can land later; a
# zero here would be a false negative. Wait for a non-zero count that repeats.
previous=0
for attempt in $(seq 1 40); do
    count=$(mdfind -onlyin "$CORPUS/s64" "الرياض" 2>/dev/null | wc -l | tr -d ' ')
    [ "$count" -gt 0 ] && [ "$count" = "$previous" ] && break
    if [ "$attempt" = "6" ] || [ "$attempt" = "15" ]; then
        mdimport -i "$CORPUS/s64" >/dev/null 2>&1 || true
    fi
    previous=$count
    sleep 3
done
printf 's64 settled at %s\n' "$count"
# Each language has a target, a `sib` that shares every content word and lacks only
# the function word, and an `other` that shares part of the vocabulary. `current` is
# the shape the rule sends today (a space-separated AND); the other two rows are the
# candidate rules: drop a listed function word, or drop short tokens in that script.
scoped_hits() { # label, subdir, predicate
    local found count
    found=$(mdfind -onlyin "$CORPUS/$2" "$3" 2>/dev/null \
        | sed "s#^$CORPUS/$2/##" | sort | tr '\n' ' ')
    count=$(mdfind -onlyin "$CORPUS/$2" "$3" 2>/dev/null | wc -l | tr -d ' ')
    printf '%-40s %2s/3  %s\n' "$1" "$count" "$found"
}
scoped_hits "ar current (في kept)" s64/ar 'في الرياض تقرير سنوي'
scoped_hits "ar drop في (lexicon)" s64/ar 'الرياض تقرير سنوي'
scoped_hits "ar drop <=2 chars (script)" s64/ar 'الرياض تقرير سنوي'
scoped_hits "ru current (о kept)" s64/ru 'о погоде москва прогноз'
scoped_hits "ru drop о (lexicon)" s64/ru 'погоде москва прогноз'
scoped_hits "ru drop <=1 char (script)" s64/ru 'погоде москва прогноз'
scoped_hits "vi current (đá kept)" s64/vi 'cà phê sữa đá'
scoped_hits "vi drop đá (lexicon)" s64/vi 'cà phê sữa'
scoped_hits "vi drop <=2 chars (script)" s64/vi 'cà phê sữa'


printf '\n== Shift_JIS body (issue #65)\n'
scoped() { # label, subdir, predicate
    local found count
    found=$(mdfind -onlyin "$CORPUS/$2" "$3" 2>/dev/null \
        | sed "s#^$CORPUS/$2/##" | sort | tr '\n' ' ')
    count=$(mdfind -onlyin "$CORPUS/$2" "$3" 2>/dev/null | wc -l | tr -d ' ')
    printf '%-44s %2s/2  %s\n' "$1" "$count" "$found"
}
if [ "$SJIS" = "1" ]; then
    # The main settle check watches a s63 document; the s65 tree is indexed in the
    # same pass but can land later, and a zero here would be a false negative.
    printf 's65 files: %s\n' "$(find "$CORPUS/s65" -type f | wc -l | tr -d ' ')"
    previous=-1
    for attempt in $(seq 1 40); do
        count=$(mdfind -onlyin "$CORPUS/s65/utf8" "会社" 2>/dev/null | wc -l | tr -d ' ')
        [ "$count" -gt 0 ] && [ "$count" = "$previous" ] && break
        if [ "$attempt" = "6" ] || [ "$attempt" = "15" ]; then
            mdimport -i "$CORPUS/s65" >/dev/null 2>&1 || true
        fi
        previous=$count
        sleep 3
    done
    printf 's65 settled at %s\n' "$count"
    scoped "UTF-8 control: 会社" s65/utf8 "会社"
    scoped "Shift_JIS: 会社" s65/sjis "会社"
    scoped "mixed: decoded OR terms" s65/mixed \
        "kMDItemTextContent == '会社' || kMDItemTextContent == '東京'"
else
    printf 'skipped: iconv is not on PATH\n'
fi

printf '\nprobe complete. Corpus shape and the 2026-12-12 numbers are in the\n'
printf 'plan documents for issue #62 and #63.\n'
