#!/usr/bin/env python3
"""Tests for tools/trec/ingest_trec_shards.py.

Every fixture is a synthetic tar.gz built in a temporary directory. No real
TREC archive is opened and no corpus is written into the repository.
"""

import contextlib
import hashlib
import io
import json
import os
import stat
import sys
import tarfile
import tempfile
import unittest
from pathlib import Path
from unittest import mock

TOOLS_DIR = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(TOOLS_DIR))

import ingest_trec_shards as ingest  # noqa: E402


def doc_block(docno, body=b"body"):
    return (
        b"<DOC>\n<DOCNO>"
        + docno
        + b"</DOCNO>\n<TEXT>\n"
        + body
        + b"\n</TEXT>\n</DOC>"
    )


def write_tar(path, members):
    path.parent.mkdir(parents=True, exist_ok=True)
    with tarfile.open(path, "w:gz") as tar:
        for entry in members:
            if isinstance(entry, tarfile.TarInfo):
                tar.addfile(entry)
                continue
            name, data = entry
            info = tarfile.TarInfo(name)
            info.size = len(data)
            info.mode = 0o644
            tar.addfile(info, io.BytesIO(data))
    return path


def directory_info(name):
    info = tarfile.TarInfo(name)
    info.type = tarfile.DIRTYPE
    info.mode = 0o755
    return info


def special_info(name, kind):
    info = tarfile.TarInfo(name)
    info.type = kind
    if kind in (tarfile.SYMTYPE, tarfile.LNKTYPE):
        info.linkname = "target"
    else:
        info.devmajor = 1
        info.devminor = 3
    return info


def sha256(data):
    return hashlib.sha256(data).hexdigest()


class IngestTest(unittest.TestCase):
    def setUp(self):
        self._temp = tempfile.TemporaryDirectory(prefix="kaseifu-trec-ingest-")
        self.addCleanup(self._temp.cleanup)
        self.root = Path(self._temp.name)
        self.archives = self.root / "archives"
        self.archives.mkdir()

    def run_cli(self, *args):
        stdout = io.StringIO()
        stderr = io.StringIO()
        with contextlib.redirect_stdout(stdout), contextlib.redirect_stderr(stderr):
            code = ingest.main(list(args))
        return code, stdout.getvalue(), stderr.getvalue()

    def archive(self, name, members):
        return write_tar(self.archives / name, members)

    def real_args(self, archive, output):
        return (
            "--archive",
            str(archive),
            "--output",
            str(output),
            "--acknowledge-licensed-data",
        )

    def default_manifest(self, output):
        return ingest.default_manifest_path(Path(output))

    def read_manifest(self, output):
        return json.loads(
            self.default_manifest(output).read_text(encoding="ascii")
        )

    def assert_failed_without_output(self, code, stderr, output, expected_code):
        self.assertEqual(code, expected_code, stderr)
        self.assertTrue(stderr.startswith("FAIL "), stderr)
        self.assertFalse(Path(output).exists(), "a failure must not create output")

    # ------------------------------------------------------------------
    # One member, several <DOC> blocks
    # ------------------------------------------------------------------

    def test_one_member_with_several_blocks_writes_exact_bytes_and_offsets(self):
        block_a = doc_block(b"FT-1", b"alpha")
        block_b = doc_block(b"FT-2", b"beta")
        member = b"\n" + block_a + b"\n\n" + block_b + b"\n"
        archive = self.archive("disk4.tar.gz", [("FT/ft_file", member)])
        output = self.root / "out"

        code, stdout, stderr = self.run_cli(*self.real_args(archive, output))
        self.assertEqual(code, 0, stderr)
        self.assertEqual((output / "FT-1.txt").read_bytes(), block_a)
        self.assertEqual((output / "FT-2.txt").read_bytes(), block_b)
        self.assertEqual(
            sorted(path.name for path in output.iterdir()),
            ["FT-1.txt", "FT-2.txt"],
        )
        self.assertFalse((output / "ingest-manifest.json").exists())

        manifest = self.read_manifest(output)
        by_docno = {item["docno"]: item for item in manifest["documents"]}
        self.assertEqual(sorted(by_docno), ["FT-1", "FT-2"])
        first = by_docno["FT-1"]
        second = by_docno["FT-2"]
        self.assertEqual(first["member"], "FT/ft_file")
        self.assertEqual(first["offset"], member.index(block_a))
        self.assertEqual(first["length"], len(block_a))
        self.assertEqual(first["bytes"], len(block_a))
        self.assertEqual(first["sha256"], sha256(block_a))
        self.assertEqual(first["member_sha256"], sha256(member))
        self.assertEqual(first["archive"], "disk4.tar.gz")
        self.assertEqual(first["path"], "FT-1.txt")
        self.assertEqual(first["collection"], "FT")
        self.assertEqual(second["offset"], member.index(block_b))
        self.assertEqual(manifest["totals"], {
            "documents": 2,
            "bytes": len(block_a) + len(block_b),
            "archives": 1,
            "collections": 1,
            "gap_bytes": 4,
            "gap_comments": 0,
            "gap_declarations": 0,
            "document_bytes": len(block_a) + len(block_b),
            "member_bytes": len(member),
        })
        self.assertEqual(
            manifest["skipped_gaps"],
            [
                {
                    "archive": "disk4.tar.gz",
                    "member": "FT/ft_file",
                    "documents": 2,
                    "member_bytes": len(member),
                    "document_bytes": len(block_a) + len(block_b),
                    "preamble_bytes": 1,
                    "inter_block_bytes": 2,
                    "suffix_bytes": 1,
                    "gap_bytes_total": 4,
                    "whitespace_bytes": 4,
                    "comment_count": 0,
                    "comment_bytes": 0,
                    "declaration_count": 0,
                    "declaration_bytes": 0,
                    "reasons": ["whitespace"],
                }
            ],
        )
        entry = manifest["archives"][0]
        self.assertEqual(entry["file"], "disk4.tar.gz")
        self.assertEqual(entry["sha256"], sha256(archive.read_bytes()))
        self.assertEqual(entry["bytes"], archive.stat().st_size)
        self.assertEqual(entry["members"], 1)
        self.assertEqual(entry["document_members"], 1)
        self.assertEqual(entry["skipped_members"], 0)
        self.assertEqual(entry["gap_bytes"], 4)
        self.assertEqual(entry["gap_comments"], 0)
        self.assertEqual(entry["gap_declarations"], 0)
        self.assertEqual(entry["document_bytes"], len(block_a) + len(block_b))
        self.assertEqual(entry["member_bytes"], len(member))
        self.assertEqual(manifest["skipped_members"], [])
        self.assertIn("archives: 1", stdout)
        self.assertNotIn("dry run", stdout)

    def test_open_tag_attributes_and_padded_docno_are_accepted(self):
        block = b'<DOC ID="1">\n<DOCNO>  FT-9  </DOCNO>\n<TEXT>x</TEXT>\n</DOC>'
        archive = self.archive("attr.tar.gz", [("FT/attr", block)])
        output = self.root / "out"

        code, _, stderr = self.run_cli(*self.real_args(archive, output))
        self.assertEqual(code, 0, stderr)
        self.assertEqual((output / "FT-9.txt").read_bytes(), block)
        self.assertEqual(self.read_manifest(output)["documents"][0]["docno"], "FT-9")

    # ------------------------------------------------------------------
    # SGML comments outside <DOC> blocks
    # ------------------------------------------------------------------

    def test_inter_block_comments_are_formatting_only(self):
        block_a = doc_block(b"FT-1", b"alpha")
        block_b = doc_block(b"FT-2", b"beta")
        member = (
            b"\n<!-- leading one -->\n \t<!-- leading two -->\n"
            + block_a
            + b"\n\t<!-- between one --> <!-- between two -->\n"
            + block_b
            + b"\n<!-- trailing --> \n"
        )
        archive = self.archive(
            "comments.tar.gz", [("TREC-Disk-4/FT/file", member)]
        )
        output = self.root / "out"
        code, _, stderr = self.run_cli(*self.real_args(archive, output))
        self.assertEqual(code, 0, stderr)
        self.assertEqual((output / "FT-1.txt").read_bytes(), block_a)
        self.assertEqual((output / "FT-2.txt").read_bytes(), block_b)
        self.assertEqual(
            sorted(path.name for path in output.iterdir()),
            ["FT-1.txt", "FT-2.txt"],
        )
        manifest = self.read_manifest(output)
        by_docno = {item["docno"]: item for item in manifest["documents"]}
        for docno, block in (("FT-1", block_a), ("FT-2", block_b)):
            document = by_docno[docno]
            self.assertEqual(document["offset"], member.index(block))
            self.assertEqual(document["length"], len(block))
            self.assertEqual(document["bytes"], len(block))
            self.assertEqual(document["sha256"], sha256(block))
        self.assertNotIn(b"<!--", (output / "FT-1.txt").read_bytes())

    def test_comment_text_that_looks_like_tags_is_not_parsed(self):
        block = doc_block(b"FT-1")
        member = (
            b"\n<!-- example <DOC> <DOCNO>X</DOCNO> </DOC> -->\n" + block
        )
        archive = self.archive("tag-like-comment.tar.gz", [("FT/file", member)])
        output = self.root / "out"
        code, _, stderr = self.run_cli(*self.real_args(archive, output))
        self.assertEqual(code, 0, stderr)
        self.assertEqual((output / "FT-1.txt").read_bytes(), block)
        self.assertFalse((output / "X.txt").exists())
        self.assertEqual(
            [item["docno"] for item in self.read_manifest(output)["documents"]],
            ["FT-1"],
        )

    def test_unterminated_gap_comment_fails_with_offset(self):
        block = doc_block(b"FT-1")
        cases = [
            ("leading", b"\n  <!-- unterminated\n" + block),
            (
                "between",
                block + b"\n<!-- unterminated\n" + doc_block(b"FT-2"),
            ),
            ("trailing", block + b"\n<!-- unterminated\n"),
        ]
        for label, member in cases:
            with self.subTest(label=label):
                archive = self.archive(
                    "unterminated-%s.tar.gz" % label, [("FT/file", member)]
                )
                output = self.root / ("unterminated-" + label)
                code, _, stderr = self.run_cli(*self.real_args(archive, output))
                self.assertEqual(code, 1, stderr)
                self.assertTrue(stderr.startswith("FAIL "), stderr)
                self.assertIn("unterminated <!--", stderr)
                self.assertIn("offset %d" % member.index(b"<!--"), stderr)
                self.assertFalse(output.exists())

    def test_non_comment_text_in_gap_still_fails(self):
        block = doc_block(b"FT-1")
        cases = [
            (
                "leading",
                b"\n<!-- ok -->\nstray leading\n" + block,
                "before the first <DOC>",
            ),
            (
                "between",
                block + b"\n<!-- ok -->\nstray between\n" + doc_block(b"FT-2"),
                "between </DOC> and <DOC>",
            ),
            (
                "trailing",
                block + b"\n<!-- ok -->\nstray trailing\n",
                "after the last </DOC>",
            ),
        ]
        for label, member, where in cases:
            with self.subTest(label=label):
                archive = self.archive(
                    "gap-text-%s.tar.gz" % label, [("FT/file", member)]
                )
                output = self.root / ("gap-text-" + label)
                code, _, stderr = self.run_cli(*self.real_args(archive, output))
                self.assertEqual(code, 1, stderr)
                self.assertTrue(stderr.startswith("FAIL "), stderr)
                self.assertIn("non-whitespace bytes %s" % where, stderr)
                self.assertIn("offset %d" % member.index(b"stray"), stderr)
                self.assertFalse(output.exists())

    def test_comment_inside_doc_block_is_preserved(self):
        block = (
            b"<DOC>\n<DOCNO>FT-1</DOCNO>\n"
            b"<!-- inside -->\n<TEXT>body</TEXT>\n</DOC>"
        )
        archive = self.archive("inside-comment.tar.gz", [("FT/file", block)])
        output = self.root / "out"
        code, _, stderr = self.run_cli(*self.real_args(archive, output))
        self.assertEqual(code, 0, stderr)
        written = (output / "FT-1.txt").read_bytes()
        self.assertEqual(written, block)
        self.assertIn(b"<!-- inside -->", written)
        document = self.read_manifest(output)["documents"][0]
        self.assertEqual(document["length"], len(block))
        self.assertEqual(document["bytes"], len(block))
        self.assertEqual(document["sha256"], sha256(block))

    def test_comment_inside_block_does_not_change_boundaries(self):
        block = (
            b"<DOC>\n<DOCNO>FT-1</DOCNO>\n"
            b"<!-- fake </DOC> <DOC> <DOCNO>SAMPLE</DOCNO> </DOCNO> -->\n"
            b"<TEXT>body</TEXT>\n</DOC>"
        )
        archive = self.archive(
            "boundaries.tar.gz", [("TREC-Disk-4/FT/file", block)]
        )
        output = self.root / "out"
        code, _, stderr = self.run_cli(*self.real_args(archive, output))
        self.assertEqual(code, 0, stderr)
        written = (output / "FT-1.txt").read_bytes()
        self.assertEqual(written, block)
        self.assertIn(b"<!-- fake </DOC>", written)
        self.assertFalse((output / "SAMPLE.txt").exists())
        manifest = self.read_manifest(output)
        self.assertEqual(len(manifest["documents"]), 1)
        document = manifest["documents"][0]
        self.assertEqual(document["docno"], "FT-1")
        self.assertEqual(document["length"], len(block))
        self.assertEqual(document["bytes"], len(block))
        self.assertEqual(document["sha256"], sha256(block))
        self.assertEqual(manifest["skipped_gaps"][0]["gap_bytes_total"], 0)
        self.assertEqual(manifest["skipped_gaps"][0]["comment_count"], 0)

    def test_unclosed_comment_inside_block_fails_with_offset(self):
        block = (
            b"<DOC>\n<DOCNO>FT-1</DOCNO>\n"
            b"<!-- unclosed\n<TEXT>x</TEXT>\n</DOC>"
        )
        archive = self.archive("unclosed-block.tar.gz", [("FT/file", block)])
        output = self.root / "out"
        code, _, stderr = self.run_cli(*self.real_args(archive, output))
        self.assertEqual(code, 1, stderr)
        self.assertTrue(stderr.startswith("FAIL "), stderr)
        self.assertIn("unterminated <!--", stderr)
        self.assertIn("offset %d" % block.index(b"<!--"), stderr)
        self.assertFalse(output.exists())

    def test_gap_inventory_counts_comments_and_whitespace(self):
        prefix = b"\n<!-- prefix -->\n"
        inter = b"\n<!-- between -->\n"
        suffix = b"\n<!-- suffix -->\n"
        block_a = doc_block(b"FT-1", b"alpha")
        block_b = doc_block(b"FT-2", b"beta")
        member = prefix + block_a + inter + block_b + suffix
        archive = self.archive(
            "comments.tar.gz", [("TREC-Disk-4/FT/file", member)]
        )
        output = self.root / "out"
        code, _, stderr = self.run_cli(*self.real_args(archive, output))
        self.assertEqual(code, 0, stderr)
        self.assertEqual((output / "FT-1.txt").read_bytes(), block_a)
        self.assertEqual((output / "FT-2.txt").read_bytes(), block_b)
        manifest = self.read_manifest(output)
        by_docno = {item["docno"]: item for item in manifest["documents"]}
        self.assertEqual(by_docno["FT-1"]["offset"], len(prefix))
        self.assertEqual(by_docno["FT-1"]["length"], len(block_a))
        self.assertEqual(by_docno["FT-1"]["sha256"], sha256(block_a))
        self.assertEqual(
            by_docno["FT-2"]["offset"],
            len(prefix) + len(block_a) + len(inter),
        )
        self.assertEqual(by_docno["FT-2"]["length"], len(block_b))
        self.assertEqual(by_docno["FT-2"]["sha256"], sha256(block_b))
        self.assertEqual(
            manifest["skipped_gaps"],
            [
                {
                    "archive": "comments.tar.gz",
                    "member": "TREC-Disk-4/FT/file",
                    "documents": 2,
                    "member_bytes": len(member),
                    "document_bytes": len(block_a) + len(block_b),
                    "preamble_bytes": len(prefix),
                    "inter_block_bytes": len(inter),
                    "suffix_bytes": len(suffix),
                    "gap_bytes_total": len(prefix)
                    + len(inter)
                    + len(suffix),
                    "whitespace_bytes": 6,
                    "comment_count": 3,
                    "comment_bytes": 46,
                    "declaration_count": 0,
                    "declaration_bytes": 0,
                    "reasons": ["sgml-comment", "whitespace"],
                }
            ],
        )
        self.assertEqual(manifest["archives"][0]["gap_bytes"], 52)
        self.assertEqual(manifest["archives"][0]["gap_comments"], 3)
        self.assertEqual(manifest["archives"][0]["gap_declarations"], 0)
        self.assertEqual(
            manifest["archives"][0]["document_bytes"],
            len(block_a) + len(block_b),
        )
        self.assertEqual(manifest["archives"][0]["member_bytes"], len(member))
        self.assertEqual(manifest["totals"]["gap_bytes"], 52)
        self.assertEqual(manifest["totals"]["gap_comments"], 3)
        self.assertEqual(manifest["totals"]["gap_declarations"], 0)
        self.assertEqual(
            manifest["totals"]["document_bytes"],
            len(block_a) + len(block_b),
        )
        self.assertEqual(manifest["totals"]["member_bytes"], len(member))

    def test_gap_inventory_includes_zero_entry_for_clean_member(self):
        block = doc_block(b"FT-1")
        archive = self.archive("clean.tar.gz", [("FT/file", block)])
        output = self.root / "out"
        code, _, stderr = self.run_cli(*self.real_args(archive, output))
        self.assertEqual(code, 0, stderr)
        manifest = self.read_manifest(output)
        self.assertEqual(
            manifest["skipped_gaps"],
            [
                {
                    "archive": "clean.tar.gz",
                    "member": "FT/file",
                    "documents": 1,
                    "member_bytes": len(block),
                    "document_bytes": len(block),
                    "preamble_bytes": 0,
                    "inter_block_bytes": 0,
                    "suffix_bytes": 0,
                    "gap_bytes_total": 0,
                    "whitespace_bytes": 0,
                    "comment_count": 0,
                    "comment_bytes": 0,
                    "declaration_count": 0,
                    "declaration_bytes": 0,
                    "reasons": [],
                }
            ],
        )
        self.assertEqual(manifest["archives"][0]["gap_bytes"], 0)
        self.assertEqual(manifest["archives"][0]["gap_comments"], 0)
        self.assertEqual(manifest["archives"][0]["gap_declarations"], 0)
        self.assertEqual(manifest["archives"][0]["document_bytes"], len(block))
        self.assertEqual(manifest["archives"][0]["member_bytes"], len(block))
        self.assertEqual(manifest["totals"]["gap_bytes"], 0)
        self.assertEqual(manifest["totals"]["gap_comments"], 0)
        self.assertEqual(manifest["totals"]["gap_declarations"], 0)
        self.assertEqual(manifest["totals"]["document_bytes"], len(block))
        self.assertEqual(manifest["totals"]["member_bytes"], len(block))

    # ------------------------------------------------------------------
    # SGML declarations, mixed-case tags and DOCNO validity
    # ------------------------------------------------------------------

    def test_doctype_entity_and_comment_prefix_are_accounted(self):
        declaration = b"<!DOCTYPE TREC [<!ELEMENT DOC ANY>]>"
        entity = b'<!ENTITY sample "value">'
        comment = b"<!-- prefix -->"
        prefix = declaration + b"\n" + entity + b"\n" + comment + b"\n"
        block = doc_block(b"FT-1")
        member = prefix + block
        archive = self.archive(
            "doctype.tar.gz", [("TREC-Disk-4/FT/file", member)]
        )
        output = self.root / "out"
        code, _, stderr = self.run_cli(*self.real_args(archive, output))
        self.assertEqual(code, 0, stderr)
        self.assertEqual((output / "FT-1.txt").read_bytes(), block)
        manifest = self.read_manifest(output)
        self.assertEqual(len(manifest["documents"]), 1)
        document = manifest["documents"][0]
        self.assertEqual(document["docno"], "FT-1")
        self.assertEqual(document["offset"], len(prefix))
        self.assertEqual(document["length"], len(block))
        self.assertEqual(document["sha256"], sha256(block))
        self.assertEqual(document["member_sha256"], sha256(member))
        self.assertEqual(
            manifest["skipped_gaps"],
            [
                {
                    "archive": "doctype.tar.gz",
                    "member": "TREC-Disk-4/FT/file",
                    "documents": 1,
                    "member_bytes": len(member),
                    "document_bytes": len(block),
                    "preamble_bytes": len(prefix),
                    "inter_block_bytes": 0,
                    "suffix_bytes": 0,
                    "gap_bytes_total": len(prefix),
                    "whitespace_bytes": 3,
                    "comment_count": 1,
                    "comment_bytes": len(comment),
                    "declaration_count": 2,
                    "declaration_bytes": len(declaration) + len(entity),
                    "reasons": [
                        "sgml-comment",
                        "sgml-declaration",
                        "whitespace",
                    ],
                }
            ],
        )
        self.assertEqual(manifest["archives"][0]["gap_bytes"], len(prefix))
        self.assertEqual(manifest["archives"][0]["gap_comments"], 1)
        self.assertEqual(manifest["archives"][0]["gap_declarations"], 2)
        self.assertEqual(manifest["archives"][0]["document_bytes"], len(block))
        self.assertEqual(manifest["archives"][0]["member_bytes"], len(member))
        self.assertEqual(manifest["totals"]["gap_bytes"], len(prefix))
        self.assertEqual(manifest["totals"]["gap_comments"], 1)
        self.assertEqual(manifest["totals"]["gap_declarations"], 2)
        self.assertEqual(manifest["totals"]["document_bytes"], len(block))
        self.assertEqual(manifest["totals"]["member_bytes"], len(member))
        self.assertEqual(
            3 + len(comment) + len(declaration) + len(entity), len(prefix)
        )
        self.assertEqual(len(block) + len(prefix), len(member))

    def test_declaration_internal_subset_comment_is_one_span(self):
        declaration = b'<!DOCTYPE TREC [<!-- > --><!ENTITY x "a>b">]>'
        prefix = declaration + b"\n"
        block = doc_block(b"FT-1")
        member = prefix + block
        archive = self.archive(
            "subset.tar.gz", [("TREC-Disk-4/FT/file", member)]
        )
        output = self.root / "out"
        code, _, stderr = self.run_cli(*self.real_args(archive, output))
        self.assertEqual(code, 0, stderr)
        self.assertEqual((output / "FT-1.txt").read_bytes(), block)
        gap = self.read_manifest(output)["skipped_gaps"][0]
        self.assertEqual(gap["documents"], 1)
        self.assertEqual(gap["member_bytes"], len(member))
        self.assertEqual(gap["document_bytes"], len(block))
        self.assertEqual(gap["declaration_count"], 1)
        self.assertEqual(gap["declaration_bytes"], len(declaration))
        self.assertEqual(gap["comment_count"], 0)
        self.assertEqual(gap["comment_bytes"], 0)
        self.assertEqual(gap["whitespace_bytes"], 1)
        self.assertEqual(gap["gap_bytes_total"], len(prefix))
        self.assertEqual(
            gap["reasons"], ["sgml-declaration", "whitespace"]
        )

    def test_comment_only_and_doctype_only_members_fail(self):
        cases = {
            "comment-only": b"<!-- only a comment -->\n",
            "doctype-only": b"<!DOCTYPE TREC>\n",
        }
        for label, member in cases.items():
            with self.subTest(label):
                archive = self.archive(
                    label + ".tar.gz", [("TREC-Disk-4/FT/file", member)]
                )
                output = self.root / ("out-" + label)
                code, _, stderr = self.run_cli(
                    *self.real_args(archive, output)
                )
                self.assertEqual(code, 1, stderr)
                self.assertIn("member contains no <DOC> block", stderr)
                self.assertFalse(output.exists())
                self.assertFalse(self.default_manifest(output).exists())

    def test_docno_must_be_real_and_unique(self):
        cases = {
            "comment-only": (
                b"<DOC>\n<!-- <DOCNO>FT-1</DOCNO> -->\n"
                b"<TEXT>x</TEXT>\n</DOC>",
                "expected exactly one <DOCNO> (found 0 open, 0 close)",
            ),
            "empty": (
                b"<DOC>\n<DOCNO>   </DOCNO>\n<TEXT>x</TEXT>\n</DOC>",
                "empty <DOCNO>",
            ),
            "two-real": (
                b"<DOC>\n<DOCNO>FT-1</DOCNO>\n"
                b"<DOCNO>FT-2</DOCNO>\n</DOC>",
                "expected exactly one <DOCNO> (found 2 open, 2 close)",
            ),
        }
        for label, (block, message) in cases.items():
            with self.subTest(label):
                archive = self.archive(label + ".tar.gz", [("FT/file", block)])
                output = self.root / ("out-" + label)
                code, _, stderr = self.run_cli(
                    *self.real_args(archive, output)
                )
                self.assertEqual(code, 1, stderr)
                self.assertIn(message, stderr)
                self.assertFalse(output.exists())
                self.assertFalse(self.default_manifest(output).exists())

    def test_mixed_case_tags_preserve_docno_case(self):
        block = (
            b"<Doc>\n<DocNo>FT-MiXeD</DocNo>\n"
            b"<TeXt>body</TeXt>\n</Doc>"
        )
        archive = self.archive(
            "mixed.tar.gz", [("TREC-Disk-4/FT/file", block)]
        )
        output = self.root / "out"
        code, _, stderr = self.run_cli(*self.real_args(archive, output))
        self.assertEqual(code, 0, stderr)
        self.assertEqual((output / "FT-MiXeD.txt").read_bytes(), block)
        manifest = self.read_manifest(output)
        document = manifest["documents"][0]
        self.assertEqual(document["docno"], "FT-MiXeD")
        self.assertEqual(document["path"], "FT-MiXeD.txt")
        self.assertEqual(document["offset"], 0)
        self.assertEqual(document["length"], len(block))
        self.assertEqual(document["sha256"], sha256(block))
        self.assertEqual(document["member_sha256"], sha256(block))
        gap = manifest["skipped_gaps"][0]
        self.assertEqual(gap["documents"], 1)
        self.assertEqual(gap["member_bytes"], len(block))
        self.assertEqual(gap["document_bytes"], len(block))
        self.assertEqual(gap["gap_bytes_total"], 0)
        self.assertEqual(gap["reasons"], [])

    def test_unclosed_declaration_fails_with_offset(self):
        block = doc_block(b"FT-1")
        cases = {
            "prefix": b"<!DOCTYPE TREC [<!ELEMENT DOC ANY>\n" + block,
            "inside-block": (
                b"<DOC>\n<DOCNO>FT-1</DOCNO>\n"
                b'<!ENTITY sample "value\n</DOC>'
            ),
        }
        for label, member in cases.items():
            with self.subTest(label):
                archive = self.archive(label + ".tar.gz", [("FT/file", member)])
                output = self.root / ("out-" + label)
                code, _, stderr = self.run_cli(
                    *self.real_args(archive, output)
                )
                self.assertEqual(code, 1, stderr)
                self.assertIn("unterminated <!", stderr)
                self.assertIn("offset %d" % member.index(b"<!"), stderr)
                self.assertFalse(output.exists())

    def test_malformed_declaration_fails(self):
        block = doc_block(b"FT-1")
        cases = {
            "prefix": b"<!foo>\n" + block,
            "nested": b"<!DOCTYPE X [<!foo>]>\n" + block,
        }
        for label, member in cases.items():
            with self.subTest(label):
                archive = self.archive(
                    label + "-malformed-decl.tar.gz", [("FT/file", member)]
                )
                output = self.root / ("out-" + label)
                code, _, stderr = self.run_cli(
                    *self.real_args(archive, output)
                )
                self.assertEqual(code, 1, stderr)
                self.assertIn(
                    "unsupported or malformed SGML declaration", stderr
                )
                self.assertIn("offset %d" % member.index(b"<!foo>"), stderr)
                self.assertFalse(output.exists())

    def test_comment_span_crosses_fake_block_boundary(self):
        comment = (
            b"<!-- fake <!DOCTYPE FAKE> <DOC> "
            b"<DOCNO>NOPE</DOCNO> </DOC> -->"
        )
        prefix = comment + b"\n"
        block = doc_block(b"FT-1")
        member = prefix + block
        archive = self.archive(
            "cross-comment.tar.gz", [("TREC-Disk-4/FT/file", member)]
        )
        output = self.root / "out"
        code, _, stderr = self.run_cli(*self.real_args(archive, output))
        self.assertEqual(code, 0, stderr)
        self.assertEqual((output / "FT-1.txt").read_bytes(), block)
        self.assertFalse((output / "NOPE.txt").exists())
        manifest = self.read_manifest(output)
        self.assertEqual(
            [item["docno"] for item in manifest["documents"]], ["FT-1"]
        )
        gap = manifest["skipped_gaps"][0]
        self.assertEqual(gap["documents"], 1)
        self.assertEqual(gap["preamble_bytes"], len(prefix))
        self.assertEqual(gap["gap_bytes_total"], len(prefix))
        self.assertEqual(gap["whitespace_bytes"], 1)
        self.assertEqual(gap["comment_count"], 1)
        self.assertEqual(gap["comment_bytes"], len(comment))
        self.assertEqual(gap["declaration_count"], 0)
        self.assertEqual(gap["reasons"], ["sgml-comment", "whitespace"])
        self.assertEqual(gap["document_bytes"], len(block))
        self.assertEqual(gap["member_bytes"], len(member))

    def test_declaration_span_ignores_fake_tags_and_internal_comment(self):
        declaration = (
            b"<!DOCTYPE TREC ["
            b"<!-- fake <DOC> <DOCNO>NOPE</DOCNO> </DOC> -->"
            b"]>"
        )
        prefix = declaration + b"\n"
        block = doc_block(b"FT-1")
        member = prefix + block
        archive = self.archive(
            "cross-declaration.tar.gz", [("TREC-Disk-4/FT/file", member)]
        )
        output = self.root / "out"
        code, _, stderr = self.run_cli(*self.real_args(archive, output))
        self.assertEqual(code, 0, stderr)
        self.assertEqual((output / "FT-1.txt").read_bytes(), block)
        self.assertFalse((output / "NOPE.txt").exists())
        gap = self.read_manifest(output)["skipped_gaps"][0]
        self.assertEqual(gap["documents"], 1)
        self.assertEqual(gap["preamble_bytes"], len(prefix))
        self.assertEqual(gap["gap_bytes_total"], len(prefix))
        self.assertEqual(gap["whitespace_bytes"], 1)
        self.assertEqual(gap["comment_count"], 0)
        self.assertEqual(gap["comment_bytes"], 0)
        self.assertEqual(gap["declaration_count"], 1)
        self.assertEqual(gap["declaration_bytes"], len(declaration))
        self.assertEqual(
            gap["reasons"], ["sgml-declaration", "whitespace"]
        )

    def test_supported_declaration_keywords(self):
        declarations = {
            "doctype": b"<!DoCtYpE TREC>",
            "entity": b'<!ENTITY sample "value">',
            "element": b"<!ELEMENT DOC ANY>",
            "attlist": b"<!ATTLIST DOC ID CDATA #IMPLIED>",
        }
        for label, declaration in declarations.items():
            with self.subTest(label):
                block = doc_block(b"FT-1")
                member = declaration + b"\n" + block
                archive = self.archive(
                    label + "-decl.tar.gz", [("FT/file", member)]
                )
                output = self.root / ("out-" + label)
                code, _, stderr = self.run_cli(
                    *self.real_args(archive, output)
                )
                self.assertEqual(code, 0, stderr)
                self.assertEqual((output / "FT-1.txt").read_bytes(), block)
                gap = self.read_manifest(output)["skipped_gaps"][0]
                self.assertEqual(gap["declaration_count"], 1)
                self.assertEqual(gap["declaration_bytes"], len(declaration))
                self.assertEqual(gap["comment_count"], 0)
                self.assertEqual(gap["whitespace_bytes"], 1)
                self.assertEqual(
                    gap["reasons"], ["sgml-declaration", "whitespace"]
                )

    def test_supported_declaration_inside_block_is_preserved(self):
        block = (
            b"<DOC>\n<DOCNO>FT-1</DOCNO>\n"
            b"<!DOCTYPE X ["
            b"<!-- fake <DOC> <DOCNO>NOPE</DOCNO> </DOC> -->"
            b"]>\n<TEXT>body</TEXT>\n</DOC>"
        )
        archive = self.archive(
            "inside-declaration.tar.gz", [("TREC-Disk-4/FT/file", block)]
        )
        output = self.root / "out"
        code, _, stderr = self.run_cli(*self.real_args(archive, output))
        self.assertEqual(code, 0, stderr)
        self.assertEqual((output / "FT-1.txt").read_bytes(), block)
        self.assertFalse((output / "NOPE.txt").exists())
        manifest = self.read_manifest(output)
        self.assertEqual(
            [item["docno"] for item in manifest["documents"]], ["FT-1"]
        )
        self.assertEqual(manifest["documents"][0]["sha256"], sha256(block))
        gap = manifest["skipped_gaps"][0]
        self.assertEqual(gap["documents"], 1)
        self.assertEqual(gap["member_bytes"], len(block))
        self.assertEqual(gap["document_bytes"], len(block))
        self.assertEqual(gap["gap_bytes_total"], 0)
        self.assertEqual(gap["comment_count"], 0)
        self.assertEqual(gap["declaration_count"], 0)
        self.assertEqual(gap["reasons"], [])

    # ------------------------------------------------------------------
    # Several members and archives, auxiliary members
    # ------------------------------------------------------------------

    def test_several_members_and_archives_skip_auxiliary_members(self):
        archive_one = self.archive(
            "disk4.tar.gz",
            [
                ("FT/ft_one", doc_block(b"FT-1", b"one") + b"\n" + doc_block(b"FT-2", b"two")),
                ("./FR94/fr_one", doc_block(b"FR94-1", b"three")),
                ("DTDS/ft.dtd", b"<!ELEMENT DOC ANY>\n"),
                ("./README", b"readme\n"),
                ("MD5SUM.txt", b"checksum\n"),
                (".hidden", b"hidden\n"),
                ("backup~", b"backup\n"),
                directory_info("FT/"),
            ],
        )
        archive_two = self.archive(
            "disk5.tar.gz",
            [
                ("FBIS/fbis_one", doc_block(b"FBIS3-1", b"four")),
                ("LATIMES/la_one", doc_block(b"LA-1", b"five")),
            ],
        )
        output = self.root / "out"

        code, _, stderr = self.run_cli(
            "--archive",
            str(archive_one),
            "--archive",
            str(archive_two),
            "--output",
            str(output),
            "--acknowledge-licensed-data",
        )
        self.assertEqual(code, 0, stderr)
        self.assertEqual(sorted(path.name for path in output.iterdir()), [
            "FBIS3-1.txt",
            "FR94-1.txt",
            "FT-1.txt",
            "FT-2.txt",
            "LA-1.txt",
        ])
        self.assertTrue(self.default_manifest(output).is_file())
        manifest = self.read_manifest(output)
        document_bytes = sum(
            len(path.read_bytes()) for path in output.glob("*.txt")
        )
        self.assertEqual(manifest["collections"], {
            "FBIS": 1,
            "FR94": 1,
            "FT": 2,
            "LATIMES": 1,
        })
        self.assertEqual(manifest["totals"], {
            "documents": 5,
            "bytes": document_bytes,
            "archives": 2,
            "collections": 4,
            "gap_bytes": 1,
            "gap_comments": 0,
            "gap_declarations": 0,
            "document_bytes": document_bytes,
            "member_bytes": document_bytes + 1,
        })
        self.assertEqual(len(manifest["skipped_gaps"]), 4)
        self.assertEqual(
            [item["member"] for item in manifest["skipped_gaps"]],
            [
                "FR94/fr_one",
                "FT/ft_one",
                "FBIS/fbis_one",
                "LATIMES/la_one",
            ],
        )
        gaps = {item["member"]: item for item in manifest["skipped_gaps"]}
        self.assertEqual(gaps["FT/ft_one"]["preamble_bytes"], 0)
        self.assertEqual(gaps["FT/ft_one"]["inter_block_bytes"], 1)
        self.assertEqual(gaps["FT/ft_one"]["suffix_bytes"], 0)
        self.assertEqual(gaps["FT/ft_one"]["gap_bytes_total"], 1)
        self.assertEqual(gaps["FT/ft_one"]["whitespace_bytes"], 1)
        self.assertEqual(gaps["FT/ft_one"]["comment_count"], 0)
        self.assertEqual(gaps["FT/ft_one"]["declaration_count"], 0)
        self.assertEqual(gaps["FT/ft_one"]["documents"], 2)
        self.assertEqual(gaps["FT/ft_one"]["reasons"], ["whitespace"])
        for member in ("FR94/fr_one", "FBIS/fbis_one", "LATIMES/la_one"):
            self.assertEqual(gaps[member]["gap_bytes_total"], 0, member)
            self.assertEqual(gaps[member]["reasons"], [], member)
        skipped = {
            (item["archive"], item["member"], item["reason"])
            for item in manifest["skipped_members"]
        }
        self.assertIn(("disk4.tar.gz", "DTDS/ft.dtd", "dtds directory"), skipped)
        self.assertIn(("disk4.tar.gz", "README", "readme file"), skipped)
        self.assertIn(("disk4.tar.gz", "MD5SUM.txt", "md5sum file"), skipped)
        self.assertIn(("disk4.tar.gz", ".hidden", "dotfile"), skipped)
        self.assertIn(("disk4.tar.gz", "backup~", "backup file"), skipped)
        self.assertIn(("disk4.tar.gz", "FT", "directory"), skipped)
        self.assertEqual(len(manifest["skipped_members"]), 6)
        by_file = {entry["file"]: entry for entry in manifest["archives"]}
        disk4_document_bytes = sum(
            item["bytes"]
            for item in manifest["documents"]
            if item["archive"] == "disk4.tar.gz"
        )
        disk5_document_bytes = sum(
            item["bytes"]
            for item in manifest["documents"]
            if item["archive"] == "disk5.tar.gz"
        )
        self.assertEqual(by_file["disk4.tar.gz"]["document_members"], 2)
        self.assertEqual(by_file["disk4.tar.gz"]["skipped_members"], 6)
        self.assertEqual(by_file["disk4.tar.gz"]["gap_bytes"], 1)
        self.assertEqual(by_file["disk4.tar.gz"]["gap_comments"], 0)
        self.assertEqual(by_file["disk4.tar.gz"]["gap_declarations"], 0)
        self.assertEqual(
            by_file["disk4.tar.gz"]["document_bytes"], disk4_document_bytes
        )
        self.assertEqual(
            by_file["disk4.tar.gz"]["member_bytes"], disk4_document_bytes + 1
        )
        self.assertEqual(by_file["disk5.tar.gz"]["document_members"], 2)
        self.assertEqual(by_file["disk5.tar.gz"]["skipped_members"], 0)
        self.assertEqual(by_file["disk5.tar.gz"]["gap_bytes"], 0)
        self.assertEqual(by_file["disk5.tar.gz"]["gap_comments"], 0)
        self.assertEqual(by_file["disk5.tar.gz"]["gap_declarations"], 0)
        self.assertEqual(
            by_file["disk5.tar.gz"]["document_bytes"], disk5_document_bytes
        )
        self.assertEqual(
            by_file["disk5.tar.gz"]["member_bytes"], disk5_document_bytes
        )

    # ------------------------------------------------------------------
    # Collection inference across archive-root wrappers
    # ------------------------------------------------------------------

    def test_collection_of_known_components_and_fallback(self):
        cases = [
            ("TREC-Disk-4/FT/ft_shard", "FT"),
            ("TREC-Disk-4/FR94/03/fr_shard", "FR94"),
            ("TREC-Disk-5/fbis/fbis_shard", "FBIS"),
            ("TREC-Disk-5/LATIMES/la_shard", "LATIMES"),
            ("TREC-Disk-5/cr/cr_shard", "CR"),
            ("FBIS/fbis_shard", "FBIS"),
            ("rootfile", "UNKNOWN"),
            ("TREC-Disk-9/XTRA/unknown_shard", "TREC-Disk-9"),
            ("unknown/unknown_shard", "unknown"),
            ("TREC-Disk-4/FT/FR94/file", "FT"),
        ]
        for member, expected in cases:
            self.assertEqual(ingest._collection_of(member), expected, member)

    def test_collection_inference_ignores_archive_root_wrapper(self):
        archive = self.archive(
            "disk4.tar.gz",
            [
                ("TREC-Disk-4/FT/ft_shard", doc_block(b"FT-1")),
                ("TREC-Disk-4/FR94/fr_shard", doc_block(b"FR94-1")),
                ("TREC-Disk-4/DTDS/x.dtd", b"<!ELEMENT DOC ANY>\n"),
                ("TREC-Disk-4/READMEFR", doc_block(b"README-SAMPLE")),
            ],
        )
        output = self.root / "out"
        code, _, stderr = self.run_cli(
            "--archive",
            str(archive),
            "--output",
            str(output),
            "--acknowledge-licensed-data",
            "--expect-count",
            "FT=1",
            "--expect-count",
            "FR94=1",
        )
        self.assertEqual(code, 0, stderr)
        manifest = self.read_manifest(output)
        self.assertEqual(manifest["collections"], {"FT": 1, "FR94": 1})
        self.assertEqual(
            sorted(item["docno"] for item in manifest["documents"]),
            ["FR94-1", "FT-1"],
        )
        skipped = {
            (item["member"], item["reason"])
            for item in manifest["skipped_members"]
        }
        self.assertIn(("TREC-Disk-4/DTDS/x.dtd", "dtds directory"), skipped)
        self.assertIn(("TREC-Disk-4/READMEFR", "readme file"), skipped)
        self.assertFalse((output / "README-SAMPLE.txt").exists())
        self.assertEqual(manifest["archives"][0]["document_members"], 2)
        self.assertEqual(manifest["archives"][0]["skipped_members"], 2)

    def test_collection_inference_fallback_and_case_insensitive_components(self):
        archive = self.archive(
            "mixed.tar.gz",
            [
                ("FBIS/fbis_shard", doc_block(b"FBIS-1")),
                ("TREC-Disk-5/latimes/la_shard", doc_block(b"LA-1")),
                ("TREC-Disk-5/cr/cr_shard", doc_block(b"CR-1")),
                ("TREC-Disk-9/XTRA/unknown_shard", doc_block(b"UNK-1")),
                ("rootfile", doc_block(b"ROOT-1")),
            ],
        )
        output = self.root / "out"
        code, _, stderr = self.run_cli(*self.real_args(archive, output))
        self.assertEqual(code, 0, stderr)
        manifest = self.read_manifest(output)
        self.assertEqual(
            manifest["collections"],
            {
                "FBIS": 1,
                "LATIMES": 1,
                "CR": 1,
                "TREC-Disk-9": 1,
                "UNKNOWN": 1,
            },
        )
        self.assertEqual(
            sorted(item["docno"] for item in manifest["documents"]),
            ["CR-1", "FBIS-1", "LA-1", "ROOT-1", "UNK-1"],
        )

    def test_readme_detection_covers_companions_without_skipping_shards(self):
        for name in (
            "README",
            "READMEFR",
            "READMEFT",
            "READMELA.TXT",
            "READMEFB.TXT",
            "README.1ST",
            "README.TXT",
            "READCHG",
            "READCHG.TXT",
            "READFRCG",
            "READCHG12345678",
        ):
            self.assertEqual(ingest._skip_reason(name), "readme file", name)
        for name in (
            "FT/FT911",
            "FR94/FR940104",
            "FBIS/FBIS3",
            "LATIMES/LA010189",
            "FT/myreadme",
            "FT/readme_extra",
            "MYREADME",
            "readme_extra",
            "READCHG123456789",
        ):
            self.assertIsNone(ingest._skip_reason(name), name)

    def test_readme_companions_are_skipped_even_with_doc_samples(self):
        sample = doc_block(b"SAMPLE-DUP")
        archive = self.archive(
            "disk4.tar.gz",
            [
                ("FT/ft_shard", doc_block(b"FT-1")),
                ("FR94/fr_shard", doc_block(b"FR94-1")),
                ("FBIS/fbis_shard", doc_block(b"FBIS3-1")),
                ("LATIMES/la_shard", doc_block(b"LA-1")),
                ("READMEFR", sample),
                ("READMEFT", sample),
                ("READMELA.TXT", sample),
                ("READMEFB.TXT", sample),
                ("README.1ST", sample),
                ("FT/myreadme", doc_block(b"FT-README-MIDDLE")),
            ],
        )
        output = self.root / "out"
        code, _, stderr = self.run_cli(*self.real_args(archive, output))
        self.assertEqual(code, 0, stderr)

        manifest = self.read_manifest(output)
        self.assertEqual(
            sorted(item["docno"] for item in manifest["documents"]),
            ["FBIS3-1", "FR94-1", "FT-1", "FT-README-MIDDLE", "LA-1"],
        )
        self.assertFalse((output / "SAMPLE-DUP.txt").exists())
        self.assertEqual(
            sorted(path.name for path in output.iterdir()),
            [
                "FBIS3-1.txt",
                "FR94-1.txt",
                "FT-1.txt",
                "FT-README-MIDDLE.txt",
                "LA-1.txt",
            ],
        )
        skipped = {
            item["member"]: item["reason"] for item in manifest["skipped_members"]
        }
        for name in (
            "READMEFR",
            "READMEFT",
            "READMELA.TXT",
            "READMEFB.TXT",
            "README.1ST",
        ):
            self.assertEqual(skipped[name], "readme file", name)
        self.assertEqual(manifest["archives"][0]["members"], 10)
        self.assertEqual(manifest["archives"][0]["document_members"], 5)
        self.assertEqual(manifest["archives"][0]["skipped_members"], 5)
        self.assertEqual(
            manifest["collections"],
            {"FBIS": 1, "FR94": 1, "FT": 2, "LATIMES": 1},
        )

    def test_read_change_logs_are_skipped(self):
        sample = doc_block(b"FAKE-DUP")
        archive = self.archive(
            "read-change.tar.gz",
            [
                ("FR94/READCHG", sample),
                ("FT/READFRCG", sample),
                ("LATIMES/READCHG.TXT", sample),
                ("FBIS/READCHG.TXT", sample),
                ("FR94/FR940104", doc_block(b"FR94-1")),
                ("FT/FT911", doc_block(b"FT-1")),
                ("LATIMES/LA010189", doc_block(b"LA-1")),
                ("FBIS/FBIS3", doc_block(b"FBIS3-1")),
            ],
        )
        output = self.root / "out"
        code, _, stderr = self.run_cli(*self.real_args(archive, output))
        self.assertEqual(code, 0, stderr)
        self.assertEqual(
            sorted(path.name for path in output.iterdir()),
            ["FBIS3-1.txt", "FR94-1.txt", "FT-1.txt", "LA-1.txt"],
        )
        self.assertFalse((output / "FAKE-DUP.txt").exists())
        manifest = self.read_manifest(output)
        self.assertEqual(
            sorted(item["docno"] for item in manifest["documents"]),
            ["FBIS3-1", "FR94-1", "FT-1", "LA-1"],
        )
        self.assertEqual(
            manifest["collections"],
            {"FBIS": 1, "FR94": 1, "FT": 1, "LATIMES": 1},
        )
        self.assertEqual(manifest["totals"]["documents"], 4)
        self.assertEqual(manifest["archives"][0]["members"], 8)
        self.assertEqual(manifest["archives"][0]["document_members"], 4)
        self.assertEqual(manifest["archives"][0]["skipped_members"], 4)
        skipped = {
            item["member"]: item["reason"]
            for item in manifest["skipped_members"]
        }
        self.assertEqual(
            skipped,
            {
                "FR94/READCHG": "readme file",
                "FT/READFRCG": "readme file",
                "LATIMES/READCHG.TXT": "readme file",
                "FBIS/READCHG.TXT": "readme file",
            },
        )
        self.assertEqual(
            {item["member"] for item in manifest["skipped_gaps"]},
            {
                "FR94/FR940104",
                "FT/FT911",
                "LATIMES/LA010189",
                "FBIS/FBIS3",
            },
        )

    def test_readme_like_middle_names_are_parsed(self):
        archive = self.archive(
            "middle-readme.tar.gz",
            [
                ("MYREADME", doc_block(b"MYREADME-1")),
                ("readme_extra", doc_block(b"README-EXTRA-1")),
            ],
        )
        output = self.root / "out"
        code, _, stderr = self.run_cli(*self.real_args(archive, output))
        self.assertEqual(code, 0, stderr)
        self.assertEqual(
            sorted(path.name for path in output.iterdir()),
            ["MYREADME-1.txt", "README-EXTRA-1.txt"],
        )
        manifest = self.read_manifest(output)
        self.assertEqual(
            sorted(item["docno"] for item in manifest["documents"]),
            ["MYREADME-1", "README-EXTRA-1"],
        )
        self.assertEqual(manifest["collections"], {"UNKNOWN": 2})
        self.assertEqual(manifest["archives"][0]["document_members"], 2)
        self.assertEqual(manifest["archives"][0]["skipped_members"], 0)
        self.assertEqual(manifest["skipped_members"], [])

    def test_aux_source_directory_is_skipped(self):
        fake = (
            b"/* sample <DOC> <DOCNO>FAKE-1</DOCNO> </DOC> */\n"
            b"int main(void) { return 0; }\n"
        )
        block = doc_block(b"FR94-1")
        archive = self.archive(
            "disk4.tar.gz",
            [
                ("TREC-Disk-4/FR94/AUX/FRIO.H", fake),
                ("TREC-Disk-4/FR94/AUX/FRPARSE.C", fake),
                ("TREC-Disk-4/FR94/AUX/MAKEFILE", fake),
                ("TREC-Disk-4/FR94/FR940104", block),
                ("FR94/READMEFR", fake),
            ],
        )
        output = self.root / "out"
        code, _, stderr = self.run_cli(*self.real_args(archive, output))
        self.assertEqual(code, 0, stderr)
        self.assertEqual(
            sorted(path.name for path in output.iterdir()), ["FR94-1.txt"]
        )
        self.assertEqual((output / "FR94-1.txt").read_bytes(), block)
        manifest = self.read_manifest(output)
        self.assertEqual(
            [item["docno"] for item in manifest["documents"]], ["FR94-1"]
        )
        self.assertEqual(manifest["documents"][0]["collection"], "FR94")
        self.assertEqual(manifest["collections"], {"FR94": 1})
        self.assertEqual(manifest["totals"]["documents"], 1)
        self.assertEqual(manifest["archives"][0]["document_members"], 1)
        self.assertEqual(manifest["archives"][0]["skipped_members"], 4)
        self.assertEqual(len(manifest["skipped_gaps"]), 1)
        self.assertEqual(
            manifest["skipped_gaps"][0]["member"],
            "TREC-Disk-4/FR94/FR940104",
        )
        skipped = {
            item["member"]: item["reason"]
            for item in manifest["skipped_members"]
        }
        self.assertEqual(
            skipped,
            {
                "TREC-Disk-4/FR94/AUX/FRIO.H": "auxiliary source directory",
                "TREC-Disk-4/FR94/AUX/FRPARSE.C": "auxiliary source directory",
                "TREC-Disk-4/FR94/AUX/MAKEFILE": "auxiliary source directory",
                "FR94/READMEFR": "readme file",
            },
        )

    def test_aux_component_case_and_substring_rules(self):
        block = doc_block(b"FR94-2")
        archive = self.archive(
            "aux-case.tar.gz",
            [
                ("fr94/aux/FRIO.H", b"/* fake <DOC> */"),
                ("FR94/MYAUXSHARD", block),
            ],
        )
        output = self.root / "out"
        code, _, stderr = self.run_cli(*self.real_args(archive, output))
        self.assertEqual(code, 0, stderr)
        self.assertEqual((output / "FR94-2.txt").read_bytes(), block)
        manifest = self.read_manifest(output)
        self.assertEqual(
            [item["docno"] for item in manifest["documents"]], ["FR94-2"]
        )
        self.assertEqual(
            manifest["documents"][0]["collection"], "FR94"
        )
        self.assertEqual(manifest["collections"], {"FR94": 1})
        self.assertEqual(manifest["archives"][0]["document_members"], 1)
        self.assertEqual(manifest["archives"][0]["skipped_members"], 1)
        skipped = {
            item["member"]: item["reason"]
            for item in manifest["skipped_members"]
        }
        self.assertEqual(
            skipped, {"fr94/aux/FRIO.H": "auxiliary source directory"}
        )
        self.assertNotIn("FR94/MYAUXSHARD", skipped)

    def test_aux_directory_entry_uses_aux_reason(self):
        block = doc_block(b"FR94-3")
        archive = self.archive(
            "aux-dir.tar.gz",
            [
                directory_info("TREC-Disk-4/FR94/AUX/"),
                ("TREC-Disk-4/FR94/FR940105", block),
            ],
        )
        output = self.root / "out"
        code, _, stderr = self.run_cli(*self.real_args(archive, output))
        self.assertEqual(code, 0, stderr)
        self.assertEqual((output / "FR94-3.txt").read_bytes(), block)
        manifest = self.read_manifest(output)
        skipped = {
            item["member"]: item["reason"]
            for item in manifest["skipped_members"]
        }
        self.assertEqual(
            skipped,
            {
                "TREC-Disk-4/FR94/AUX": "auxiliary source directory",
            },
        )
        self.assertEqual(manifest["archives"][0]["document_members"], 1)
        self.assertEqual(manifest["archives"][0]["skipped_members"], 1)
        self.assertEqual(
            [item["docno"] for item in manifest["documents"]], ["FR94-3"]
        )

    # ------------------------------------------------------------------
    # Determinism, dry run and JSON
    # ------------------------------------------------------------------

    def test_existing_empty_output_directory_is_used(self):
        archive = self.archive("disk4.tar.gz", [("FT/file", doc_block(b"FT-1"))])
        output = self.root / "empty"
        output.mkdir()
        code, _, stderr = self.run_cli(*self.real_args(archive, output))
        self.assertEqual(code, 0, stderr)
        self.assertEqual((output / "FT-1.txt").read_bytes(), doc_block(b"FT-1"))
        self.assertEqual(
            sorted(path.name for path in output.iterdir()), ["FT-1.txt"]
        )
        manifest_path = self.default_manifest(output)
        self.assertTrue(manifest_path.is_file())
        self.assertFalse((output / "ingest-manifest.json").exists())

    def test_root_member_uses_unknown_collection_and_dtd_suffix_is_skipped(self):
        archive = self.archive(
            "disk4.tar.gz",
            [
                ("rootfile", doc_block(b"ROOT-1")),
                ("FR94/schema.DTD", b"<!ELEMENT DOC ANY>\n"),
            ],
        )
        output = self.root / "out"
        code, _, stderr = self.run_cli(*self.real_args(archive, output))
        self.assertEqual(code, 0, stderr)
        manifest = self.read_manifest(output)
        self.assertEqual(manifest["documents"][0]["collection"], "UNKNOWN")
        self.assertEqual(manifest["collections"], {"UNKNOWN": 1})
        self.assertEqual(manifest["skipped_members"][0]["reason"], "dtd file")

    def test_manifests_are_byte_identical_across_output_roots(self):
        block = doc_block(b"FT-1") + b"\n" + doc_block(b"FT-2")
        archive = self.archive("disk4.tar.gz", [("FT/file", block)])
        before = (archive.stat().st_size, sha256(archive.read_bytes()))
        first = self.root / "first"
        second = self.root / "second" / "nested"

        code, _, stderr = self.run_cli(*self.real_args(archive, first))
        self.assertEqual(code, 0, stderr)
        code, _, stderr = self.run_cli(*self.real_args(archive, second))
        self.assertEqual(code, 0, stderr)
        self.assertEqual(
            self.default_manifest(first).read_bytes(),
            self.default_manifest(second).read_bytes(),
        )
        first_manifest = json.loads(
            self.default_manifest(first).read_text(encoding="ascii")
        )
        second_manifest = json.loads(
            self.default_manifest(second).read_text(encoding="ascii")
        )
        self.assertEqual(
            first_manifest["skipped_gaps"], second_manifest["skipped_gaps"]
        )
        self.assertEqual(
            first_manifest["totals"]["gap_bytes"],
            second_manifest["totals"]["gap_bytes"],
        )
        self.assertEqual(
            first_manifest["totals"]["gap_comments"],
            second_manifest["totals"]["gap_comments"],
        )
        for key in ("gap_declarations", "document_bytes", "member_bytes"):
            self.assertEqual(
                first_manifest["totals"][key],
                second_manifest["totals"][key],
                key,
            )
        self.assertEqual(first_manifest["skipped_gaps"][0]["gap_bytes_total"], 1)
        self.assertEqual((first / "FT-1.txt").read_bytes(), (second / "FT-1.txt").read_bytes())
        self.assertEqual((archive.stat().st_size, sha256(archive.read_bytes())), before)

    def test_dry_run_and_json_create_nothing(self):
        block = doc_block(b"FT-1")
        archive = self.archive("disk4.tar.gz", [("FT/file", block)])
        real_output = self.root / "real"
        code, _, stderr = self.run_cli(*self.real_args(archive, real_output))
        self.assertEqual(code, 0, stderr)
        expected = self.default_manifest(real_output).read_text(encoding="ascii")

        dry_parent = self.root / "dry-parent"
        dry_output = dry_parent / "out"
        code, stdout, stderr = self.run_cli(
            "--archive", str(archive), "--output", str(dry_output), "--dry-run"
        )
        self.assertEqual(code, 0, stderr)
        self.assertFalse(dry_parent.exists())
        self.assertFalse(self.default_manifest(dry_output).exists())
        self.assertIn("dry run: no files written", stdout)
        self.assertIn("does not verify NIST permission", stdout)
        self.assertIn("licence", stdout)

        code, stdout, stderr = self.run_cli(
            "--archive",
            str(archive),
            "--output",
            str(dry_output),
            "--dry-run",
            "--json",
        )
        self.assertEqual(code, 0, stderr)
        self.assertEqual(stdout, expected)
        self.assertEqual(json.loads(stdout)["totals"]["documents"], 1)
        self.assertFalse(dry_parent.exists())

        code, _, stderr = self.run_cli(
            "--archive",
            str(archive),
            "--output",
            str(dry_output),
            "--dry-run",
            "--manifest",
            str(self.root / "manifest.json"),
        )
        self.assertEqual(code, 2, stderr)
        self.assertTrue(stderr.startswith("FAIL "), stderr)
        self.assertFalse(dry_parent.exists())
        self.assertFalse((self.root / "manifest.json").exists())

    def test_json_prints_the_manifest_for_a_real_run(self):
        archive = self.archive("disk4.tar.gz", [("FT/file", doc_block(b"FT-1"))])
        output = self.root / "out"
        code, stdout, stderr = self.run_cli(
            "--archive",
            str(archive),
            "--output",
            str(output),
            "--acknowledge-licensed-data",
            "--json",
        )
        self.assertEqual(code, 0, stderr)
        self.assertEqual(
            stdout, self.default_manifest(output).read_text(encoding="ascii")
        )

    def test_custom_manifest_path_is_used(self):
        archive = self.archive("disk4.tar.gz", [("FT/file", doc_block(b"FT-1"))])
        output = self.root / "out"
        manifest_path = self.root / "meta" / "manifest.json"
        code, _, stderr = self.run_cli(
            "--archive",
            str(archive),
            "--output",
            str(output),
            "--manifest",
            str(manifest_path),
            "--acknowledge-licensed-data",
        )
        self.assertEqual(code, 0, stderr)
        self.assertTrue(manifest_path.is_file())
        self.assertFalse(self.default_manifest(output).exists())
        manifest = json.loads(manifest_path.read_text(encoding="ascii"))
        self.assertEqual(manifest["totals"]["documents"], 1)

    def test_default_manifest_is_outside_corpus_and_output_is_pure(self):
        archive = self.archive("disk4.tar.gz", [("FT/file", doc_block(b"FT-1"))])
        output = self.root / "corpus"
        code, _, stderr = self.run_cli(*self.real_args(archive, output))
        self.assertEqual(code, 0, stderr)
        manifest_path = self.default_manifest(output)
        self.assertEqual(
            manifest_path,
            self.root / "manifests" / "corpus-ingest-manifest.json",
        )
        self.assertTrue(manifest_path.is_file())
        self.assertEqual(sorted(path.name for path in output.iterdir()), ["FT-1.txt"])
        self.assertFalse((output / "ingest-manifest.json").exists())
        self.assertEqual(self.read_manifest(output)["totals"]["documents"], 1)

    # ------------------------------------------------------------------
    # Private permissions
    # ------------------------------------------------------------------

    def test_default_run_forces_private_permissions(self):
        archive = self.archive("disk4.tar.gz", [("FT/file", doc_block(b"FT-1"))])
        output = self.root / "private"
        old_umask = os.umask(0o022)
        try:
            code, _, stderr = self.run_cli(*self.real_args(archive, output))
        finally:
            os.umask(old_umask)
        self.assertEqual(code, 0, stderr)
        manifest_path = self.default_manifest(output)
        self.assertEqual(stat.S_IMODE(output.stat().st_mode), 0o700)
        self.assertEqual(stat.S_IMODE(manifest_path.parent.stat().st_mode), 0o700)
        self.assertEqual(stat.S_IMODE(manifest_path.stat().st_mode), 0o600)
        for path in output.iterdir():
            self.assertEqual(stat.S_IMODE(path.stat().st_mode), 0o600, path.name)

    def test_existing_empty_output_permissive_mode_is_replaced(self):
        archive = self.archive("disk4.tar.gz", [("FT/file", doc_block(b"FT-1"))])
        output = self.root / "existing"
        output.mkdir()
        os.chmod(output, 0o755)
        code, _, stderr = self.run_cli(*self.real_args(archive, output))
        self.assertEqual(code, 0, stderr)
        self.assertEqual(stat.S_IMODE(output.stat().st_mode), 0o700)
        self.assertEqual(stat.S_IMODE((output / "FT-1.txt").stat().st_mode), 0o600)

    def test_existing_manifest_parent_keeps_its_mode(self):
        archive = self.archive("disk4.tar.gz", [("FT/file", doc_block(b"FT-1"))])
        manifest_parent = self.root / "manifests"
        manifest_parent.mkdir()
        os.chmod(manifest_parent, 0o755)
        output = self.root / "out"
        code, _, stderr = self.run_cli(*self.real_args(archive, output))
        self.assertEqual(code, 0, stderr)
        self.assertEqual(stat.S_IMODE(manifest_parent.stat().st_mode), 0o755)
        self.assertEqual(
            stat.S_IMODE(self.default_manifest(output).stat().st_mode), 0o600
        )

    # ------------------------------------------------------------------
    # Atomic finalize and rollback
    # ------------------------------------------------------------------

    def assert_no_partial_output(self, output):
        manifest_path = self.default_manifest(output)
        self.assertFalse(output.exists())
        self.assertFalse(manifest_path.exists())
        self.assertEqual(
            list(output.parent.glob(".%s.ingest-*" % output.name)), []
        )
        if manifest_path.parent.exists():
            self.assertEqual(
                [
                    path.name
                    for path in manifest_path.parent.iterdir()
                    if path.name.startswith(".")
                ],
                [],
            )

    def test_document_write_failure_leaves_no_final_corpus(self):
        archive = self.archive(
            "disk4.tar.gz",
            [
                (
                    "FT/file",
                    doc_block(b"FT-1") + b"\n" + doc_block(b"FT-2"),
                )
            ],
        )
        output = self.root / "atomic-write"
        original = ingest._write_exclusive
        calls = {"n": 0}

        def flaky(path, data):
            calls["n"] += 1
            if calls["n"] == 2:
                raise ingest.IngestFailure("injected document write failure")
            return original(path, data)

        with mock.patch.object(ingest, "_write_exclusive", side_effect=flaky):
            code, _, stderr = self.run_cli(*self.real_args(archive, output))
        self.assertEqual(code, 1, stderr)
        self.assertTrue(stderr.startswith("FAIL "), stderr)
        self.assertIn("injected document write failure", stderr)
        self.assert_no_partial_output(output)

    def test_document_write_failure_keeps_preexisting_empty_output_empty(self):
        archive = self.archive(
            "disk4.tar.gz",
            [
                (
                    "FT/file",
                    doc_block(b"FT-1") + b"\n" + doc_block(b"FT-2"),
                )
            ],
        )
        output = self.root / "atomic-existing"
        output.mkdir()
        original = ingest._write_exclusive
        calls = {"n": 0}

        def flaky(path, data):
            calls["n"] += 1
            if calls["n"] == 2:
                raise ingest.IngestFailure("injected document write failure")
            return original(path, data)

        with mock.patch.object(ingest, "_write_exclusive", side_effect=flaky):
            code, _, stderr = self.run_cli(*self.real_args(archive, output))
        self.assertEqual(code, 1, stderr)
        self.assertTrue(output.is_dir())
        self.assertEqual(list(output.iterdir()), [])
        self.assertFalse(self.default_manifest(output).exists())
        self.assertEqual(
            list(output.parent.glob(".%s.ingest-*" % output.name)), []
        )

    def test_manifest_replace_failure_leaves_no_final_corpus(self):
        archive = self.archive("disk4.tar.gz", [("FT/file", doc_block(b"FT-1"))])
        output = self.root / "atomic-manifest"
        manifest_path = self.default_manifest(output)
        real_replace = os.replace

        def flaky_replace(src, dst):
            if os.path.realpath(os.fspath(dst)) == os.path.realpath(
                os.fspath(manifest_path)
            ):
                raise OSError("injected manifest replace failure")
            return real_replace(src, dst)

        with mock.patch.object(ingest.os, "replace", side_effect=flaky_replace):
            code, _, stderr = self.run_cli(*self.real_args(archive, output))
        self.assertEqual(code, 1, stderr)
        self.assertIn("injected manifest replace failure", stderr)
        self.assert_no_partial_output(output)

    def test_archive_reverification_failure_leaves_no_final_corpus(self):
        archive = self.archive("disk4.tar.gz", [("FT/file", doc_block(b"FT-1"))])
        output = self.root / "atomic-reverify"
        real_sha = ingest._sha256_file
        calls = {"n": 0}

        def flaky_sha(path):
            calls["n"] += 1
            if calls["n"] == 2:
                return "0" * 64
            return real_sha(path)

        with mock.patch.object(ingest, "_sha256_file", side_effect=flaky_sha):
            code, _, stderr = self.run_cli(*self.real_args(archive, output))
        self.assertEqual(code, 1, stderr)
        self.assertIn("archive sha256 changed", stderr)
        self.assert_no_partial_output(output)

    def test_output_finalize_failure_leaves_no_final_corpus(self):
        archive = self.archive("disk4.tar.gz", [("FT/file", doc_block(b"FT-1"))])
        output = self.root / "atomic-finalize"
        real_rename = os.rename

        def flaky_rename(src, dst):
            if os.path.realpath(os.fspath(dst)) == os.path.realpath(
                os.fspath(output)
            ):
                raise OSError("injected output finalize failure")
            return real_rename(src, dst)

        with mock.patch.object(ingest.os, "rename", side_effect=flaky_rename):
            code, _, stderr = self.run_cli(*self.real_args(archive, output))
        self.assertEqual(code, 1, stderr)
        self.assertIn("injected output finalize failure", stderr)
        self.assert_no_partial_output(output)

    def test_rollback_failure_reports_staging_path(self):
        archive = self.archive("disk4.tar.gz", [("FT/file", doc_block(b"FT-1"))])
        output = self.root / "atomic-rollback"

        def broken_write(path, data):
            raise ingest.IngestFailure("injected document write failure")

        def broken_rmtree(path):
            raise OSError("injected rollback failure")

        with mock.patch.object(
            ingest, "_write_exclusive", side_effect=broken_write
        ), mock.patch.object(
            ingest.shutil, "rmtree", side_effect=broken_rmtree
        ):
            code, _, stderr = self.run_cli(*self.real_args(archive, output))
        self.assertEqual(code, 1, stderr)
        self.assertIn("rollback failed", stderr)
        self.assertIn(".atomic-rollback.ingest-", stderr)
        self.assertFalse(output.exists())
        self.assertFalse(self.default_manifest(output).exists())

    # ------------------------------------------------------------------
    # Policy and output preconditions
    # ------------------------------------------------------------------

    def test_manifest_inside_archive_directory_is_rejected(self):
        archive = self.archive("disk4.tar.gz", [("FT/file", doc_block(b"FT-1"))])
        output = self.root / "out"
        manifest_path = self.archives / "m.json"
        before = (archive.stat().st_size, sha256(archive.read_bytes()))

        code, _, stderr = self.run_cli(
            "--archive",
            str(archive),
            "--output",
            str(output),
            "--manifest",
            str(manifest_path),
            "--acknowledge-licensed-data",
        )
        self.assertEqual(code, 2, stderr)
        self.assertTrue(stderr.startswith("FAIL "), stderr)
        self.assertIn("manifest", stderr)
        self.assertIn("archive directory", stderr)
        self.assertFalse(output.exists())
        self.assertFalse(manifest_path.exists())
        self.assertEqual((archive.stat().st_size, sha256(archive.read_bytes())), before)

    def test_manifest_archive_path_edges_are_rejected(self):
        archive = self.archive("disk4.tar.gz", [("FT/file", doc_block(b"FT-1"))])
        output = self.root / "out"
        cases = [
            ("archive file", archive, "archive file"),
            ("archive ancestor", self.root, "ancestor of the archive directory"),
        ]
        for label, manifest_path, needle in cases:
            with self.subTest(label=label):
                code, _, stderr = self.run_cli(
                    "--archive",
                    str(archive),
                    "--output",
                    str(output),
                    "--manifest",
                    str(manifest_path),
                    "--acknowledge-licensed-data",
                )
                self.assertEqual(code, 2, stderr)
                self.assertTrue(stderr.startswith("FAIL "), stderr)
                self.assertIn("manifest", stderr)
                self.assertIn(needle, stderr)
                self.assertFalse(output.exists())

    def test_manifest_inside_output_root_is_rejected(self):
        archive = self.archive("disk4.tar.gz", [("FT/file", doc_block(b"FT-1"))])
        before = (archive.stat().st_size, sha256(archive.read_bytes()))

        for name in ("FT-1.txt", "ft-1.txt", "meta/manifest.json"):
            with self.subTest(name=name):
                output = self.root / ("inside-" + name.replace("/", "-"))
                manifest_path = output / name
                code, _, stderr = self.run_cli(
                    "--archive",
                    str(archive),
                    "--output",
                    str(output),
                    "--manifest",
                    str(manifest_path),
                    "--acknowledge-licensed-data",
                )
                self.assertEqual(code, 2, stderr)
                self.assertTrue(stderr.startswith("FAIL "), stderr)
                self.assertIn("manifest", stderr)
                self.assertIn("outside the corpus", stderr)
                self.assertFalse(output.exists())
                self.assertFalse(manifest_path.exists())

        output = self.root / "CaseOut"
        manifest_path = self.root / "caseout" / "manifest.json"
        code, _, stderr = self.run_cli(
            "--archive",
            str(archive),
            "--output",
            str(output),
            "--manifest",
            str(manifest_path),
            "--acknowledge-licensed-data",
        )
        self.assertEqual(code, 2, stderr)
        self.assertIn("outside the corpus", stderr)
        self.assertFalse(output.exists())
        self.assertFalse(manifest_path.exists())
        self.assertEqual((archive.stat().st_size, sha256(archive.read_bytes())), before)

    def test_duplicate_archive_base_names_are_rejected(self):
        first = self.archive("one/disk4.tar.gz", [("FT/a", doc_block(b"FT-1"))])
        second = self.archive("two/disk4.tar.gz", [("FBIS/b", doc_block(b"FBIS-1"))])
        output = self.root / "out"

        code, _, stderr = self.run_cli(
            "--archive",
            str(first),
            "--archive",
            str(second),
            "--output",
            str(output),
            "--acknowledge-licensed-data",
        )
        self.assertEqual(code, 2, stderr)
        self.assertTrue(stderr.startswith("FAIL "), stderr)
        self.assertIn(str(first), stderr)
        self.assertIn(str(second), stderr)
        self.assertIn("disk4.tar.gz", stderr)
        self.assertFalse(output.exists())

    def test_missing_licence_acknowledgement_fails_before_writing(self):
        archive = self.archive("disk4.tar.gz", [("FT/file", doc_block(b"FT-1"))])
        output = self.root / "out"
        code, _, stderr = self.run_cli(
            "--archive", str(archive), "--output", str(output)
        )
        self.assert_failed_without_output(code, stderr, output, 2)
        self.assertIn("NIST", stderr)
        self.assertIn("licence", stderr)
        self.assertIn("does not verify", stderr)

    def test_existing_non_empty_output_is_refused(self):
        archive = self.archive("disk4.tar.gz", [("FT/file", doc_block(b"FT-1"))])
        output = self.root / "out"
        output.mkdir()
        (output / "keep.txt").write_bytes(b"keep")
        code, _, stderr = self.run_cli(*self.real_args(archive, output))
        self.assertEqual(code, 2, stderr)
        self.assertIn("not empty", stderr)
        self.assertEqual(sorted(path.name for path in output.iterdir()), ["keep.txt"])

    def test_existing_output_file_is_refused(self):
        archive = self.archive("disk4.tar.gz", [("FT/file", doc_block(b"FT-1"))])
        output = self.root / "out.txt"
        output.write_bytes(b"keep")
        code, _, stderr = self.run_cli(
            "--archive", str(archive), "--output", str(output), "--dry-run"
        )
        self.assertEqual(code, 2, stderr)
        self.assertIn("existing file", stderr)
        self.assertEqual(output.read_bytes(), b"keep")

    # ------------------------------------------------------------------
    # Duplicates and unsafe docnos
    # ------------------------------------------------------------------

    def test_duplicate_docno_names_both_locations(self):
        archive = self.archive(
            "disk4.tar.gz",
            [
                ("FT/a", doc_block(b"FT-1")),
                ("FT/b", doc_block(b"FT-1")),
            ],
        )
        output = self.root / "out"
        code, _, stderr = self.run_cli(*self.real_args(archive, output))
        self.assert_failed_without_output(code, stderr, output, 1)
        self.assertIn("duplicate docno", stderr)
        self.assertIn("FT/a", stderr)
        self.assertIn("FT/b", stderr)
        self.assertIn("offset", stderr)

    def test_case_insensitive_docno_collision_fails(self):
        archive = self.archive(
            "disk4.tar.gz",
            [
                ("FT/a", doc_block(b"ABC-1")),
                ("FT/b", doc_block(b"abc-1")),
            ],
        )
        output = self.root / "out"
        code, _, stderr = self.run_cli(*self.real_args(archive, output))
        self.assert_failed_without_output(code, stderr, output, 1)
        self.assertIn("case-insensitive", stderr)
        self.assertIn("ABC-1", stderr)
        self.assertIn("abc-1", stderr)

    def test_docno_length_boundary_is_251_bytes(self):
        longest = b"A" * 251
        archive = self.archive("longest.tar.gz", [("FT/file", doc_block(longest))])
        output = self.root / "longest"
        code, _, stderr = self.run_cli(*self.real_args(archive, output))
        self.assertEqual(code, 0, stderr)
        self.assertTrue((output / (longest.decode("ascii") + ".txt")).is_file())
        self.assertEqual(len(self.read_manifest(output)["documents"][0]["docno"]), 251)

    def test_unsafe_docnos_are_rejected(self):
        cases = [
            (b"../evil", "parent"),
            (b"A/B", "slash"),
            (b"A\\B", "backslash"),
            (b"A:B", "colon"),
            (b"bad\x01value", "control"),
            (b".", "dot"),
            (b"..", "dotdot"),
            (b".hidden", "hidden"),
            (b"A" * 252, "long"),
            (b"   ", "whitespace only"),
            (b"\xff", "non ascii"),
        ]
        for index, (value, label) in enumerate(cases):
            with self.subTest(label=label):
                archive = self.archive(
                    "bad-%d.tar.gz" % index,
                    [("FT/bad", doc_block(value))],
                )
                output = self.root / ("bad-out-%d" % index)
                code, _, stderr = self.run_cli(*self.real_args(archive, output))
                self.assert_failed_without_output(code, stderr, output, 1)
                self.assertIn("offset", stderr)
                self.assertIn("docno", stderr.lower())

    # ------------------------------------------------------------------
    # Malformed SGML
    # ------------------------------------------------------------------

    def test_malformed_sgml_fails_with_member_and_offset(self):
        cases = [
            (b"<DOC>\n<DOCNO>A\n</DOC>", "missing close docno"),
            (b"<DOC>\n<DOCNO>A</DOCNO>\n<DOCNO>B</DOCNO>\n</DOC>", "two docno"),
            (
                b"<DOC>\n<DOCNO>A</DOCNO>\n<DOC>\n<DOCNO>B</DOCNO>\n</DOC>\n</DOC>",
                "nested doc",
            ),
            (b"<DOC>\n<DOCNO>A</DOCNO>\n</DO", "truncated close"),
            (b"<DOC>\n<DOCNO>A</DOCNO>\n", "missing close doc"),
            (b"not sgml at all\n", "no block"),
            (
                doc_block(b"A") + b"\nnot whitespace\n" + doc_block(b"B"),
                "between blocks",
            ),
            (doc_block(b"A") + b"\ntrailing text\n", "after final close"),
        ]
        for index, (member_bytes, label) in enumerate(cases):
            with self.subTest(label=label):
                archive = self.archive(
                    "malformed-%d.tar.gz" % index,
                    [("FT/bad", member_bytes)],
                )
                output = self.root / ("malformed-out-%d" % index)
                code, _, stderr = self.run_cli(*self.real_args(archive, output))
                self.assert_failed_without_output(code, stderr, output, 1)
                self.assertIn("FT/bad", stderr)
                self.assertIn("offset", stderr)

    def test_archive_root_directory_and_leading_dot_slash_are_normalized(self):
        archive = self.archive(
            "disk4.tar.gz",
            [
                directory_info("./"),
                ("./FT/file", doc_block(b"FT-1")),
                ("./README.txt", b"readme"),
            ],
        )
        output = self.root / "out"
        code, _, stderr = self.run_cli(*self.real_args(archive, output))
        self.assertEqual(code, 0, stderr)
        manifest = self.read_manifest(output)
        self.assertEqual(manifest["documents"][0]["member"], "FT/file")
        skipped = {(item["member"], item["reason"]) for item in manifest["skipped_members"]}
        self.assertIn((".", "directory"), skipped)
        self.assertIn(("README.txt", "readme file"), skipped)

    # ------------------------------------------------------------------
    # Unsafe archive members
    # ------------------------------------------------------------------

    def test_unsafe_tar_members_are_rejected(self):
        cases = [
            ("symlink", special_info("link", tarfile.SYMTYPE)),
            ("hardlink", special_info("link", tarfile.LNKTYPE)),
            ("char device", special_info("dev", tarfile.CHRTYPE)),
            ("block device", special_info("dev", tarfile.BLKTYPE)),
            ("fifo", special_info("pipe", tarfile.FIFOTYPE)),
            ("absolute", tarfile.TarInfo("/absolute")),
            ("parent", tarfile.TarInfo("../parent")),
            ("backslash", tarfile.TarInfo("FT\\backslash")),
            ("empty", tarfile.TarInfo("")),
        ]
        for index, (label, info) in enumerate(cases):
            with self.subTest(label=label):
                if info.isfile():
                    info.size = 0
                archive = self.archive("unsafe-%d.tar.gz" % index, [info])
                output = self.root / ("unsafe-out-%d" % index)
                code, _, stderr = self.run_cli(*self.real_args(archive, output))
                self.assert_failed_without_output(code, stderr, output, 2)
                self.assertIn("unsafe member", stderr)

    # ------------------------------------------------------------------
    # Output-root safety
    # ------------------------------------------------------------------

    def test_output_inside_repository_is_rejected(self):
        archive = self.archive("disk4.tar.gz", [("FT/file", doc_block(b"FT-1"))])
        output = ingest.REPO_ROOT / "tools" / "trec" / "__ingest_test_output__"
        code, _, stderr = self.run_cli(
            "--archive", str(archive), "--output", str(output), "--dry-run"
        )
        self.assertEqual(code, 2, stderr)
        self.assertIn("inside this repository", stderr)
        self.assertFalse(output.exists())

    def test_a_repository_path_spelled_with_other_case_is_rejected(self):
        """Issue #39: the repository guard folds case like its neighbour.

        The volume does not have to be case-insensitive for this to hold: the
        comparison itself is case-folded, so a path that differs only in
        capitalisation from the repository root is refused.
        """
        archive = self.archive("disk4.tar.gz", [("FT/file", doc_block(b"FT-1"))])
        inside = ingest.REPO_ROOT / "tools" / "trec" / "__ingest_test_output__"
        spelled = Path(str(inside).swapcase())
        self.assertNotEqual(str(spelled), str(inside))
        self.assertTrue(ingest._is_within(str(ingest.REPO_ROOT), str(spelled)))
        code, _, stderr = self.run_cli(
            "--archive", str(archive), "--output", str(spelled), "--dry-run"
        )
        self.assertEqual(code, 2, stderr)
        self.assertIn("inside this repository", stderr)
        self.assertFalse(inside.exists())

    def test_containment_ignores_case_for_both_guards(self):
        """The two containment checks share one rule (issue #39)."""
        root = os.sep + "Users" + os.sep + "Someone" + os.sep + "Repo"
        self.assertTrue(ingest._is_within(root, root), "a path is within itself")
        self.assertTrue(
            ingest._is_within(root, root + os.sep + "Sub" + os.sep + "file.txt")
        )
        self.assertTrue(
            ingest._is_within(root, root.upper() + os.sep + "Sub" + os.sep + "file.txt"),
            "a differently spelled child is still inside",
        )
        self.assertTrue(ingest._is_within(root, root.lower()))
        self.assertFalse(ingest._is_within(root, root + "2"), "a prefix is not a child")
        self.assertFalse(
            ingest._is_within(root, os.sep + "Users" + os.sep + "Someone" + os.sep + "Other")
        )

    def test_output_inside_archive_directory_is_rejected(self):
        archive = self.archive("disk4.tar.gz", [("FT/file", doc_block(b"FT-1"))])
        output = self.archives / "out"
        code, _, stderr = self.run_cli(*self.real_args(archive, output))
        self.assertEqual(code, 2, stderr)
        self.assertIn("inside the archive directory", stderr)
        self.assertFalse(output.exists())

    def test_output_ancestor_of_archive_directory_is_rejected(self):
        archive = self.archive("disk4.tar.gz", [("FT/file", doc_block(b"FT-1"))])
        output = self.root
        code, _, stderr = self.run_cli(*self.real_args(archive, output))
        self.assertEqual(code, 2, stderr)
        self.assertIn("ancestor of the archive directory", stderr)
        self.assertEqual(sorted(path.name for path in self.root.iterdir()), ["archives"])

    def test_output_equal_to_archive_file_is_rejected(self):
        archive = self.archive("disk4.tar.gz", [("FT/file", doc_block(b"FT-1"))])
        code, _, stderr = self.run_cli(*self.real_args(archive, archive))
        self.assertEqual(code, 2, stderr)
        self.assertIn("archive file", stderr)

    def test_invalid_and_empty_archives_fail(self):
        missing = self.archives / "missing.tar.gz"
        output = self.root / "missing-out"
        code, _, stderr = self.run_cli(*self.real_args(missing, output))
        self.assert_failed_without_output(code, stderr, output, 1)
        self.assertIn("not a readable file", stderr)

        bad = self.archives / "bad.tar.gz"
        bad.write_bytes(b"not a tar archive\n")
        output = self.root / "bad-out"
        code, _, stderr = self.run_cli(*self.real_args(bad, output))
        self.assert_failed_without_output(code, stderr, output, 1)
        self.assertIn("bad.tar.gz", stderr)

        empty = self.archives / "empty.tar.gz"
        write_tar(empty, [])
        output = self.root / "empty-out"
        code, _, stderr = self.run_cli(*self.real_args(empty, output))
        self.assert_failed_without_output(code, stderr, output, 1)
        self.assertIn("no document members", stderr)

    def test_archive_with_only_auxiliary_members_fails(self):
        archive = self.archive("aux.tar.gz", [("README", b"readme")])
        output = self.root / "out"
        code, _, stderr = self.run_cli(*self.real_args(archive, output))
        self.assert_failed_without_output(code, stderr, output, 1)
        self.assertIn("no document members", stderr)

    # ------------------------------------------------------------------
    # Expected counts
    # ------------------------------------------------------------------

    def test_expected_counts_match_and_mismatch(self):
        archive = self.archive(
            "disk4.tar.gz",
            [
                ("FT/one", doc_block(b"FT-1") + b"\n" + doc_block(b"FT-2")),
                ("FR94/two", doc_block(b"FR94-1")),
            ],
        )
        output = self.root / "match"
        code, _, stderr = self.run_cli(
            "--archive",
            str(archive),
            "--output",
            str(output),
            "--acknowledge-licensed-data",
            "--expect-count",
            "FT=2",
            "--expect-count",
            "FR94=1",
            "--expect-count",
            "FBIS=0",
        )
        self.assertEqual(code, 0, stderr)

        mismatch = self.root / "mismatch"
        code, _, stderr = self.run_cli(
            "--archive",
            str(archive),
            "--output",
            str(mismatch),
            "--acknowledge-licensed-data",
            "--expect-count",
            "FT=3",
            "--expect-count",
            "FBIS=0",
        )
        self.assert_failed_without_output(code, stderr, mismatch, 1)
        self.assertIn("FT expected 3, actual 2", stderr)

        missing = self.root / "missing"
        code, _, stderr = self.run_cli(
            "--archive",
            str(archive),
            "--output",
            str(missing),
            "--acknowledge-licensed-data",
            "--expect-count",
            "FR94=5",
        )
        self.assert_failed_without_output(code, stderr, missing, 1)
        self.assertIn("FR94 expected 5, actual 1", stderr)

        usage = self.root / "usage"
        code, _, stderr = self.run_cli(
            "--archive",
            str(archive),
            "--output",
            str(usage),
            "--acknowledge-licensed-data",
            "--expect-count",
            "FT",
        )
        self.assertEqual(code, 2, stderr)
        self.assertTrue(stderr.startswith("FAIL "), stderr)
        self.assertFalse(usage.exists())

    def test_case_insensitive_collision_across_archives_fails(self):
        first = self.archive("disk4.tar.gz", [("FT/a", doc_block(b"X-1"))])
        second = self.archive("disk5.tar.gz", [("FBIS/b", doc_block(b"x-1"))])
        output = self.root / "out"
        code, _, stderr = self.run_cli(
            "--archive",
            str(first),
            "--archive",
            str(second),
            "--output",
            str(output),
            "--acknowledge-licensed-data",
        )
        self.assert_failed_without_output(code, stderr, output, 1)
        self.assertIn("X-1", stderr)
        self.assertIn("x-1", stderr)


if __name__ == "__main__":
    unittest.main()
