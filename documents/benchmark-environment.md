# Benchmark test environment and test method

How to build, verify, and drive the TREC Robust04 related-document benchmark
(`kaseifu-bench`). This is the operator guide for the guest VM that holds the
corpus and the Spotlight index.

- The official comparison runs **only inside the Tart guest**. The host is not
  a measurement environment: host numbers are historical diagnostics and must
  never fill a results cell.
- Only aggregate figures leave the private workspace. Document ids, corpus text,
  qrels rows, candidate lists, payloads and credentials stay off Git and out of
  issues and reports.

## 1. Environment

| Item | Value |
|---|---|
| Guest VM | `spotlight-test`, Tart 2.42.0 |
| Guest OS | macOS 26.6.2 (25G83), arm64 |
| Guest resources | 4 vCPU, 8 GiB RAM |
| Virtual disk | 78 GB |
| APFS container | `disk0s2`, 77.5 GB |
| Corpus | 528,155 files, 1,996,177,038 B |
| Qrels | Robust04, 249 topics, 17,412 positive judgments |
| Workspace inputs | frozen 100-input D2D manifest, seed 42, candidate depth `K = 100` |

Two capacity rules matter more than the rest:

1. **Block usage, not file bytes, decides whether a scatter fits.** The scattered
   corpus is 2.00 GB of content but occupies about 2.95 GiB of blocks, because
   528k files average 3.8 KB and round up to ~6 KB each once metadata is counted.
   Plan with `du`, not with the corpus size.
2. **Free space on the guest Data volume is not free space for a nested volume.**
   The benchmark workspace can live on a separate APFS volume backed by a sparse
   image; that volume's own free space is what limits it, and growing the image
   consumes host space only as blocks are written.

## 2. Building the guest

```bash
tart create --from-ipsw=latest spotlight-test   # first time only
tart set spotlight-test --cpu 4 --memory 8192 --disk-size 78
tart run spotlight-test
```

Set the disk size **before** the first boot. Growing it later works, but the
partition map then needs the Recovery step in section 3.

Enable Spotlight indexing on the volume that will hold the scattered corpus and
let the index finish before measuring. Do not run `mdutil -E` to force it; that
throws away an index the benchmark needs.

## 3. Growing the virtual disk

Growing the virtual disk does not grow the APFS container. Expect the guest to
show 20 GB of `(free space)` after the resize until the container is expanded.

```bash
tart stop spotlight-test
tart set spotlight-test --disk-size 78
tart run --no-graphics spotlight-test
```

Running `diskutil apfs resizeContainer disk0s2 0` from the normal boot **prints
"Finished APFS operation" and changes nothing**, because the boot container is
in use. Use Recovery instead:

```bash
tart stop spotlight-test
tart run --recovery --vnc-experimental spotlight-test
```

Connect the VNC address Tart prints with Screen Sharing (`vnc://127.0.0.1:<port>`),
open **Utilities → Terminal**, then:

```text
diskutil list                       # disk0 78.0 GB, disk0s2 57.5 GB, 20.0 GB free
yes | diskutil repairDisk disk0     # the partition map must learn about the new tail
diskutil apfs resizeContainer disk0s2 0
diskutil list disk0                 # disk0s2 77.5 GB, no free-space line
reboot
```

`repairDisk` is what makes the difference: without it the container resize fails
with `-69519` (a gap is required beyond the end of the partition map) or reports
success without moving. The GUI is required here because the partition map is
protected in the normal boot; reject any other workaround, including disabling
SIP.

Growing a volume **inside** a disk image (the benchmark workspace volume) does
not touch the partition map, so it needs no GUI: unmount it if the tool refuses
while mounted, resize the image and its container from SSH, then mount it again.

## 4. Verifying that the index is real

A sampled gate proves the index answers, not that it covers the corpus. Run both
checks and record both numbers.

```bash
$B --workspace $W check-index --samples 100 --timeout-ms 30000 --format json
mdfind -onlyin "$W/scattered" 'kMDItemFSName == "*.txt"'     | wc -l
mdfind -onlyin "$W/scattered" 'kMDItemTextContent == "*"'    | wc -l
```

Healthy values for this corpus:

| Check | Expected |
|---|---|
| `check-index --samples 100` | `ready: true`, 100/100 name, 100/100 content |
| Scoped name coverage | 528,155 / 528,155 |
| Scoped body coverage | 528,008 / 528,155 (147 documents have no extractable text) |

A 5-sample gate has already passed while the next 100 queries returned zero
candidates, so treat the sampled gate as a latency probe and the scoped counts
as the completeness evidence. If the scoped counts fall to zero, stop: do not
re-scatter, do not rebuild the index, and do not start a measurement run.

## 5. Workspace layout

```text
$W/
├── corpus/            source documents
├── datasets/          qrels, hash-pinned
├── manifests/         frozen 100-input D2D manifest (an input, never regenerate)
├── cond-A/            flat layout, DOCNO file names
├── cond-B/            100 seeded directories, DOCNO file names
├── cond-C/            flat layout, opaque deterministic names
├── cond-D/            100 seeded directories, opaque names
└── runs/              private per-run artefacts
```

All four conditions scatter the same documents, with the same extension and a
pinned modification time; only names and placement change. Every scatter keeps
its own manifest, so `verify-scatter` can prove identity before a run.

Artefacts name documents, so they are private: directories `0700`, files `0600`.
`runs/` holds the candidate sidecars, per-input CSV and run JSON; payload
manifests and payloads stay there too.

## 6. Running the benchmark

```bash
cargo build --release --bin kaseifu-bench
$B --help && $B run --help            # confirm the real flags before running

$B validate --workspace $W --format json
$B --workspace $W/cond-A verify-scatter --format json
$B --workspace $W/cond-A check-index --samples 100 --format json

for S in random bm25 tfidf spotlight kaseifu; do
  $B --workspace $W/cond-A run --system $S --seed 42 --candidate-k 100
done
```

Only index-dependent systems (`spotlight`, `kaseifu`, `jev`) need the gate; the
body-only systems read the corpus directly. Both groups must still use the same
manifest and seed, and the manifest hash must match across systems.

### Reading the numbers

| Metric | Meaning |
|---|---|
| `Hit@1` | share of inputs whose first result is a known positive |
| `Candidate Hit@K` | share of inputs with at least one known positive in the top K |
| Coverage | share of inputs that produced any candidate |
| Zero candidates | a successful query that returned nothing - not an error or timeout |

`Candidate Hit@K` is **not** conventional `Recall@K`; that would divide retrieved
known positives by all known positives in the corpus. Record errors, timeouts and
empty results separately, and never count an unjudged document as negative.

Reports also separate two questions: whole-pipeline comparison (each system uses
its native information source) and same-candidate ranking (Spotlight, BM25 and
TF-IDF over one identical top-20 list, with Jev reranking the same list).

## 7. The Jev leg

```bash
KASEIFU_KEY_SOURCE=env $B --workspace $W/cond-A run --system jev \
  --seed 42 --candidate-k 100 \
  --jev-candidates $W/runs/candidates-spotlight-<tag>.json \
  --jev-dry-run --jev-include-body
```

The dry run writes the payloads and their manifest without any network call.
After the payloads are reviewed, the live run repeats the same command with
`--jev-preflight <manifest>` and `--jev-live`; it refuses to run unless the
model, payload mode, manifest hash, candidate sidecar and every payload hash
match. Credentials come from the environment only - never Keychain, never a
file in the repository.

Send only the target document's `<TEXT>` body and the approved target metadata
plus candidate names. Never send candidate bodies, qrels, topics, ground truth
or credentials. Keep the serial, one-attempt, no-retry behaviour and record
payload bytes, token usage and cost as aggregates.

## 8. Failure modes seen in practice

| Symptom | Cause | Action |
|---|---|---|
| `resizeContainer` prints success, layout unchanged | growing the boot container in the running system | Recovery route in section 3 |
| `-69519` after a disk growth | partition map still ends at the old size | `yes \| diskutil repairDisk disk0`, then resize |
| gate ready, then 0 candidates everywhere | index erased underneath the run | stop, treat the run as invalid, re-index from scratch, re-run the gate |
| `check-index` passes but content probes are weak | a bare body token matches thousands of documents | probe with the file name and the token in one query |
| run refuses a candidate sidecar | Jev expects a real Spotlight sidecar | rerun Spotlight to produce one; do not hand-edit a sidecar |
| run artefacts are world-readable | default umask | they are written `0600` in a `0700` directory |

## 9. Privacy checklist before publishing

- Aggregate values only: counts, scores, timings, byte sizes, dataset hashes.
- No document ids, file names from the corpus, body text, qrels rows, candidate
  lists, payloads, credentials or host-specific absolute paths.
- State that qrels-derived document relatedness is a proxy, not TREC's official
  document-to-document judgment, and that unjudged documents are not negatives.
- Keep the pilot size visible (100 inputs, seed 42) and do not present it as
  full-population performance.
