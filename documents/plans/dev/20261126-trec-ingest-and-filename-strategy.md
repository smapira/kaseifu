# TREC shard ingest and scatter filename strategy (G1) implementation plan

- Created: 2026-11-26
- Source: `documents/plans/user/20261125.md` section 7 (Phase 1 and G1), read-only
  for the research record; this plan only covers the code needed before Phase 0
  clearance is complete.
- Scope: (1) a reproducible shard-to-document ingest tool under `tools/trec/`
  (Python standard library only), (2) `kaseifu-bench scatter --filename
  docno|opaque`, and (3) tests, CLI help and this document.
- Out of scope: G3 subset eligibility, G4 Candidate Recall@K, G5 BM25
  performance recording, G6 Jev / standalone Spotlight / TF-IDF, any real
  archive extraction, any real corpus run, any Spotlight indexing, any external
  upload, qrels changes, README/CHANGELOG.

## 1. Safety boundary

- The real archives stay unopened. Every test builds a synthetic `tar.gz` in a
  process-local temporary directory; no TREC text is committed or copied.
- The ingest tool is read-only with respect to its input archives and refuses
  output roots inside this repository, inside an archive directory, or that are
  an ancestor of an archive.
- Writing corpus bytes requires an explicit `--acknowledge-licensed-data`
  opt-in. The flag records acknowledgement only; it does not assert that NIST
  permission exists. The tool never claims permission was verified.
- Existing repository patterns used: `src/benchmark/scatter.rs` (manifest,
  `create_new` refusal, `ensure_inside`), `scripts/quality_check.sh` (gated
  steps), `scripts/complexity_report.py` (stdlib-only Python, ASCII output).
  Tooling used for review: direct LSP-style reading of `scatter.rs`,
  `cli.rs`, `mod.rs`, `run.rs`, `gate.rs`, `systems.rs`,
  `tests/v090_trec_benchmark_test.rs`, `Cargo.toml`, `scripts/quality_check.sh`,
  `.github/workflows/rust-quality.yml`; `serena` / `context7` /
  `codebase-memory-mcp` / `graphify` are not connected in this environment.

## 2. BDD scenarios

### Feature 1: shard ingest (`tools/trec/ingest_trec_shards.py`)

Contract: `--archive PATH` (repeatable), `--output DIR`, `--manifest FILE`
(optional, default `<output parent>/manifests/<output name>-ingest-manifest.json`,
outside the corpus), `--dry-run`, `--json`, `--acknowledge-licensed-data`,
`--expect-count COLLECTION=COUNT` (repeatable). Exit 0 success, 1 data/IO
failure, 2 usage/policy/unsafe path.

| # | Scenario | Expected behaviour |
|---|---|---|
| F1-1 | One synthetic member with several `<DOC>` blocks | One output file per block named `<DOCNO>.txt`; manifest records docno, archive, member, member SHA-256, byte offset/length inside the member, doc SHA-256 and size |
| F1-2 | Several members and several archives | Every block is written; member and archive identity recorded; collections use the first known member component (FT/FR94/FBIS/LATIMES/CR, case-insensitive), with the old first-component/UNKNOWN fallback |
| F1-3 | Byte preservation | Output bytes equal the exact source slice from the `<DOC` open tag through the `</DOC>` close tag, including the tags; two runs produce byte-identical manifests |
| F1-4 | Auxiliary members (`README`/change-log basenames such as `README`, `README.1ST`, `READMEFR`, `READMEFT`, `READMELA.TXT`, `READMEFB.TXT`, `READCHG`, `READCHG.TXT`, `READFRCG`, `MD5SUM`, `DTDS/*.dtd`, dotfiles, backups, and source trees under an exact `AUX` path component) | Skipped with a reason in `skipped_members` (`auxiliary source directory` for AUX; `readme file` for the read-auxiliary family); sample `<DOC>` text inside them is never parsed; no output file; no failure |
| F1-5 | Dry run | No directory, file, manifest or staging directory is created; counts and errors are still reported; `--manifest` together with `--dry-run` is rejected |
| F1-6 | Missing licence acknowledgement | Non-dry run without `--acknowledge-licensed-data` fails before any write and names the NIST research-use condition |
| F1-7 | Existing output | A non-empty output directory or an existing target file aborts before writing; an existing empty directory is replaced only after the staging directory is complete |
| F1-8 | Duplicate docno (same or different archive) | Fails naming both member/offset locations; nothing written |
| F1-9 | Case-insensitive collision (`ABC-1` / `abc-1`) | Fails as an APFS case-folding collision; nothing written |
| F1-10 | Unsafe docno (`../evil`, `A/B`, `A:B`, `A"B`, control char, empty, `.`, `..`, leading/trailing space, overlong) | Each is rejected with the offending value and location; nothing written |
| F1-11 | Malformed SGML (missing `</DOCNO>`, two real DOCNO, nested `<DOC>`, missing `</DOC>`, no block, arbitrary gap text, unclosed comment or declaration, unsupported `<!...>`) | Fails with member and byte offset; nothing written; a comments-only or declarations-only non-AUX member fails explicitly with `member contains no <DOC> block`; AUX path members are skipped before parsing; comments/declarations inside blocks are preserved and their tag-like text is ignored |
| F1-12 | Unsafe tar members (symlink, hardlink, device, absolute name, `..` component) | Fails before any write; never calls `extract`/`extractall` |
| F1-13 | Unsafe output (inside repo, inside archive directory, ancestor of archive, existing file) | Fails before any write |
| F1-14 | `--expect-count` | Matching counts pass and are recorded; mismatch fails with expected/actual per collection; absent collection counts as 0; collection labels use the F1-22 member-path rule |
| F1-15 | Empty or unreadable archive | Fails without creating the output root |
| F1-16 | `--json` | Prints the deterministic manifest (sorted keys, no absolute paths, no timestamps) to stdout; dry-run stays write-free |
| F1-17 | Default manifest location | The default manifest is outside the output root and the output contains only `<docno>.txt` files; an explicit `--manifest` inside the output root (including an APFS case variant) fails with exit 2 before any write |
| F1-18 | Atomic finalize and rollback | Documents are written 0600 into a private 0700 staging directory, the manifest is written through a 0600 temp file plus `os.replace`, and staging is renamed only after both are ready; an injected document, manifest or archive-reverification failure leaves no final corpus and no staging directory |
| F1-19 | Permissions | The final output and any created manifest parent are 0700; document and manifest files are 0600 even under a permissive umask |
| F1-20 | README/change-log companions versus shards | The known README and READCHG/READFRCG auxiliary basenames are skipped and cannot cause duplicate-docno failures; `MYREADME`, `readme_extra`, ordinary shard names such as `FT/FT911`, `FR94/FR940104`, `FBIS/FBIS3`, and `LATIMES/LA010189` are parsed; an exact case-insensitive `AUX` path component is skipped, but a basename merely containing `aux` in the middle is not |
| F1-21 | Member-wide comment/declaration spans | Closed `<!-- ... -->` comments and supported SGML declarations (`<!DOCTYPE>`, `<!ENTITY>`, `<!ELEMENT>`, `<!ATTLIST>`) are opaque member-wide, including spans across tag-like `<DOC>`/`</DOC>` text; all four DOC/DOCNO tags inside them are ignored; declarations end at `>` outside quotes and internal `[...]` subsets, and comments inside a declaration stay in its span; DOCNO is sliced from original bytes so mixed-case source is preserved; unclosed spans fail with member/offset; unsupported declarations are rejected; gap accounting invariants must hold |
| F1-22 | Collection inference across wrappers | The first member path component matching FT/FR94/FBIS/LATIMES/CR (case-insensitive) is recorded with its canonical label, so `TREC-Disk-4/FT/...` is FT; without a known component, a nested member uses its first component and a root member is UNKNOWN; archive file names are never used |
| F1-23 | Gap inventory in the manifest | One `skipped_gaps` entry per document member, including all-zero entries, with `documents`, `member_bytes`, `document_bytes`, preamble/inter/suffix/total bytes, whitespace outside opaque spans, comment and declaration counts/bytes, and sorted reasons; `archives[].gap_bytes`/`gap_comments`/`gap_declarations`/`document_bytes`/`member_bytes` and matching `totals` aggregate them; validates `document_bytes + gap_bytes_total == member_bytes`, `preamble + inter + suffix == gap_bytes_total`, and `whitespace + comment_bytes + declaration_bytes == gap_bytes_total`; no source text and no change to `documents[]` |

#### Manifest additions (F1-23)

- `skipped_gaps[]`: `archive`, `member`, `documents`, `member_bytes`,
  `document_bytes`, `preamble_bytes`, `inter_block_bytes`, `suffix_bytes`,
  `gap_bytes_total`, `whitespace_bytes`, `comment_count`, `comment_bytes`,
  `declaration_count`, `declaration_bytes`, `reasons`.
- `archives[]`: `gap_bytes`, `gap_comments`, `gap_declarations`,
  `document_bytes`, `member_bytes`.
- `totals`: `gap_bytes`, `gap_comments`, `gap_declarations`, `document_bytes`,
  `member_bytes`.
- `documents[]` fields and document offset/length/SHA values are unchanged.

### Feature 2: scatter filename strategy (G1)

| # | Scenario | Expected behaviour |
|---|---|---|
| F2-1 | Default opaque | `scatter()` (old six-argument call) and `scatter` without `--filename` keep opaque names, directories and manifest value `deterministic-opaque` |
| F2-2 | `--filename docno` | File stem equals the document id, extension `.txt`, in both `flat` and `uniform`; manifest value `docno` |
| F2-3 | Extension equality across A/B/C/D | Every strategy writes `.txt`, so only the name changes between A/C and B/D |
| F2-4 | Determinism | Same source, seed, strategy and filename strategy give identical relative paths and `tree_sha256`; directory placement for A equals B and for C equals D |
| F2-5 | Collision and unsafe ids | Case-folding duplicates and ids with `/`, `\`, `:`, control characters, a leading dot or overlong names fail before any file is created |
| F2-6 | `verify-scatter` | A docno manifest verifies; changing a manifest to `docno` without renaming files reports `filename_mismatch` and fails; an unknown strategy is an error |
| F2-7 | CLI help and validation | `kaseifu-bench scatter --help` shows `--filename <docno\|opaque>` with default `opaque`; `--filename bogus` fails before scattering |
| F2-8 | Reports | `run` keeps recording `scattering.filename_strategy` unchanged for both strategies |

## 3. Implementation notes

- `scatter.rs`: add `FILENAME_OPAQUE = "opaque"` and `FILENAME_DOCNO =
  "docno"` CLI ids, keep `FILENAME_STRATEGY = "deterministic-opaque"` as the
  opaque manifest id, add `FILENAME_STRATEGY_DOCNO = "docno"`. Add
  `document_names(docs, filename, seed)`, `docno_names`, and
  `scatter_with_filename`; keep `scatter` as the opaque wrapper so old call
  sites keep their behaviour. Compute names before creating the output root so
  invalid ids leave no artifacts.
- `verify_scatter` gains `filename_mismatch`: every file must end in `.txt`;
  a `docno` manifest must have `file_stem == doc_id`; unknown strategies are an
  error. `ScatterVerification::ok` includes the new field.
- `cli.rs`: `Scatter` gains `--filename` (default `opaque`), validated before
  `workspace.ensure_layout`; help text states the extension is fixed.
- `tools/trec/ingest_trec_shards.py` uses `tarfile` streaming plus a two-pass
  parse/write so every docno, path and expected-count check happens before the
  first output byte. The manifest defaults outside the corpus and an explicit
  manifest inside the output root is rejected. Documents and the manifest are
  written into a private staging directory, the manifest through a fsync'd
  temp file and `os.replace`, and the staging directory is renamed to the final
  output only after both are ready; failure removes only the staging directory
  and any manifest this invocation wrote. Staging/output directories are 0700
  and files 0600 regardless of umask. Manifest keys are sorted; no clock, PID
  or absolute path enters it. README/change-log detection accepts README
  companions and READCHG/READFRCG basenames with a bounded suffix; names such as
  `MYREADME` or `readme_extra` are not auxiliary. An exact case-insensitive
  `AUX` path component is skipped as `auxiliary source directory`, while a
  basename merely containing `aux` in the middle is parsed normally. No other
  zero-DOC member is silently skipped. The manifest path receives the same
  repository/archive-directory protections as the output root, must be outside
  the output root, and two archives sharing a base name are rejected so archive
  identity stays unambiguous.
- `scatter.rs` also rejects non-ASCII document ids for the `docno` strategy, so
  NFC/NFD spellings that APFS folds to one name cannot pass as distinct.
- Member-wide comments and supported SGML declarations (`DOCTYPE`, `ENTITY`,
  `ELEMENT`, `ATTLIST`) are blanked in a same-length scan copy, so tag-like text
  in them (including all four DOC/DOCNO tags and spans across would-be block
  boundaries) never affects close-tag, nested-open or DOCNO scans. Declarations
  terminate at `>` outside quotes and internal `[...]` subsets; comments inside
  a declaration are part of its span; unclosed spans and unsupported `<!...>`
  declarations fail. Output slices and DOCNO values come from the original
  bytes, preserving source case. `_collection_of` scans the member path for the
  first known collection component and records the canonical label; it never
  infers a collection from the archive file name.
- Manifest additions: `skipped_gaps` has one content-free entry per document
  member (`documents`, `member_bytes`, `document_bytes`, preamble/inter-block/
  suffix/total bytes, whitespace outside spans, comment and declaration counts/
  bytes, sorted reasons), including all-zero entries; `archives[]` and `totals`
  carry matching aggregates. The tool asserts the three gap-accounting
  invariants before writing the manifest. `documents[]`, offsets, lengths and
  hashes are unchanged.
- `scripts/quality_check.sh`: add a gated `trec-ingest-tests` step running the
  Python unit tests, so CI (`.github/workflows/rust-quality.yml`) covers the
  ingest tool as well as the Rust suite.

## 4. Verification

- `python3 -m unittest discover -s tools/trec/tests -p 'test_*.py'`
- `cargo test --all-targets --all-features`
- `cargo test --test v016_trec_scatter_filename_test --test v090_trec_benchmark_test`
- `cargo fmt --all -- --check`, `cargo clippy --all-targets --all-features -- -D warnings`
- `bash scripts/quality_check.sh` expects `OVERALL: PASS`
- Ingest tests cover `test_default_manifest_is_outside_corpus_and_output_is_pure`,
  `test_manifest_inside_output_root_is_rejected`,
  `test_document_write_failure_leaves_no_final_corpus`,
  `test_manifest_replace_failure_leaves_no_final_corpus`,
  `test_archive_reverification_failure_leaves_no_final_corpus`,
  `test_default_run_forces_private_permissions`,
  `test_readme_companions_are_skipped_even_with_doc_samples`,
  `test_read_change_logs_are_skipped`,
  `test_readme_like_middle_names_are_parsed`,
  `test_aux_source_directory_is_skipped`,
  `test_aux_component_case_and_substring_rules`,
  `test_aux_directory_entry_uses_aux_reason`,
  `test_inter_block_comments_are_formatting_only`,
  `test_comment_text_that_looks_like_tags_is_not_parsed`,
  `test_comment_inside_block_does_not_change_boundaries`,
  `test_unclosed_comment_inside_block_fails_with_offset`,
  `test_unterminated_gap_comment_fails_with_offset`,
  `test_non_comment_text_in_gap_still_fails`,
  `test_comment_inside_doc_block_is_preserved`,
  `test_gap_inventory_counts_comments_and_whitespace`,
  `test_gap_inventory_includes_zero_entry_for_clean_member`,
  `test_doctype_entity_and_comment_prefix_are_accounted`,
  `test_declaration_internal_subset_comment_is_one_span`,
  `test_comment_only_and_doctype_only_members_fail`,
  `test_docno_must_be_real_and_unique`,
  `test_mixed_case_tags_preserve_docno_case`,
  `test_unclosed_declaration_fails_with_offset`,
  `test_malformed_declaration_fails`,
  `test_comment_span_crosses_fake_block_boundary`,
  `test_declaration_span_ignores_fake_tags_and_internal_comment`,
  `test_supported_declaration_keywords`,
  `test_supported_declaration_inside_block_is_preserved`,
  `test_collection_of_known_components_and_fallback`,
  `test_collection_inference_ignores_archive_root_wrapper`, and
  `test_collection_inference_fallback_and_case_insensitive_components`.
- No real archive read, no corpus generated under the repository, no push/tag.
