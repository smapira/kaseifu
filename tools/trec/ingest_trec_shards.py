#!/usr/bin/env python3
"""Split TREC shard archives into one byte-preserving file per <DOC> block.

Usage:
  python3 tools/trec/ingest_trec_shards.py \\
      --archive PATH [--archive PATH ...] \\
      --output DIR \\
      [--manifest FILE] [--dry-run] [--json] \\
      [--acknowledge-licensed-data] \\
      [--expect-count COLLECTION=COUNT ...]

Safety:
  Archives are opened read-only with tarfile and are never extracted with
  extract()/extractall(). Symlinks, hardlinks, devices, FIFOs, absolute member
  names, member names containing '..' or '\\', and empty member names are
  rejected before anything is written. The output root must not resolve inside
  this repository, inside an archive directory, or above an archive directory.
  Existing output files, non-empty output directories and existing manifests
  are refused; document files are created with O_EXCL, so they are never
  overwritten. An existing empty output directory is replaced only after the
  staging directory is complete.

  The output root receives only <docno>.txt files. The manifest defaults to
  <output parent>/manifests/<output name>-ingest-manifest.json; an explicit
  --manifest that resolves inside the output root is rejected. Documents are
  written 0600 into a private 0700 staging directory next to the output, the
  manifest is written through a 0600 temporary file and os.replace, and only
  then is staging renamed into place. A failed run removes only what this
  invocation created: staging, and the manifest it had already written.

Licence gate:
  A real run needs --acknowledge-licensed-data. That flag records that the user
  has acknowledged the NIST TREC research-use licence condition. The tool does
  not verify that permission exists and never claims that it does.

Parsing:
  Each regular, non-auxiliary member must contain at least one real <DOC>
  block; a comments-only or declarations-only member fails with 'member contains
  no <DOC> block' and is not treated as auxiliary. A block starts at the real
  <DOC> or <DOC ...> tag and ends at the real </DOC>, byte for byte. Exactly one
  real <DOCNO>...</DOCNO> pair is required per block. Comments and supported
  SGML declarations are opaque member-wide spans: tag-like text inside them
  (including all four DOC/DOCNO tags) never opens, closes, nests or counts, and
  a span may contain text that looks like a <DOC>/</DOC> boundary. Comments are
  <!-- ... --> anywhere in the member. Supported declarations are
  <!DOCTYPE ...>, <!ENTITY ...>, <!ELEMENT ...> and <!ATTLIST ...>, terminated
  at '>' outside single/double quotes and an internal [...] subset; comments
  inside a declaration stay part of its span. An unclosed comment or declaration
  fails with member and byte offset; unsupported <!...> declarations are
  rejected. Mixed-case tags are recognized, and the DOCNO value and block bytes
  are sliced from the original member bytes, so source case is preserved. Outside
  blocks, only ASCII whitespace, closed comments and supported declarations are
  allowed; any other byte fails. Auxiliary members (DTDS directories, AUX source
  directories whose path has an exact case-insensitive AUX component, *.dtd,
  README/change-log basenames matching read(me|chg|frcg) with a bounded suffix
  such as README, README.1ST, READMEFR, READMEFT, READMELA.TXT, READMEFB.TXT,
  READCHG, READCHG.TXT and READFRCG, MD5SUM, dotfiles and '~' backups) are
  skipped and listed in the manifest. AUX is an unconditional path rule: its
  members are never parsed as documents, even if they contain sample DOC/DOCNO
  text. Basenames merely containing 'readme' or 'aux' in the middle are not
  skipped.

Collections:
  The collection is the first member path component matching FT, FR94, FBIS,
  LATIMES or CR, case-insensitively; the canonical label is recorded. This
  tolerates an archive-root directory such as TREC-Disk-4/FT/... . If no known
  component exists, a nested member uses its first component and a root-level
  member is UNKNOWN. Archive file names are never used.

Gap inventory:
  For every document member the manifest records content-free byte counts:
  member_bytes, document_bytes (sum of extracted blocks), preamble/inter-block/
  suffix bytes, gap_bytes_total, whitespace outside opaque spans, comment count
  and bytes (including delimiters), declaration count and bytes, and sorted
  reasons. One skipped_gaps entry is written per document member, including
  all-zero entries. Spans are non-overlapping; comments inside a declaration
  count as declaration bytes. archives[].gap_bytes/gap_comments/
  gap_declarations/document_bytes/member_bytes and the matching totals aggregate
  them. Before writing the manifest the tool validates
  document_bytes + gap_bytes_total == member_bytes, preamble + inter_block +
  suffix == gap_bytes_total, and whitespace + comment_bytes + declaration_bytes
  == gap_bytes_total. No gap text is stored, and documents[] keeps the exact
  block offsets/lengths/SHA values.

Two passes:
  Pass 1 parses every archive and validates docnos, duplicates, safe file names,
  malformed SGML and --expect-count. Pass 2 re-opens the same archives in the
  same order, verifies archive/member/block SHA-256 values and sizes, then
  writes each block into the staging directory. The manifest is written only
  after every document and before the staging directory is renamed to output.

Permissions:
  Staging and final output directories are 0700. Document and manifest files are
  0600. A manifest parent directory created by this tool is 0700; an existing
  manifest parent keeps its mode, but the manifest file is still 0600.

Official Robust04 counts for --expect-count (documentation and tests):
  FT=210158 FR94=55630 FBIS=130471 LATIMES=131896
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import re
import shutil
import sys
import tarfile
import tempfile
import zlib
from dataclasses import dataclass, field
from pathlib import Path
from typing import Dict, List, Optional, Sequence, Tuple

TOOL_NAME = "ingest_trec_shards"
FORMAT_VERSION = 1
MANIFEST_DIR_NAME = "manifests"
MANIFEST_SUFFIX = "-ingest-manifest.json"
REPO_ROOT = Path(__file__).resolve().parents[2]
WHITESPACE = b" \t\n\r\v\f"
COMMENT_OPEN = b"<!--"
COMMENT_CLOSE = b"-->"
DECLARATION_OPEN = b"<!"
DECLARATION_KEYWORDS = (b"doctype", b"entity", b"element", b"attlist")
MAX_DOCNO_BYTES = 251
KNOWN_COLLECTIONS = {
    "ft": "FT",
    "fr94": "FR94",
    "fbis": "FBIS",
    "latimes": "LATIMES",
    "cr": "CR",
}
# README companions plus READCHG/READFRCG change logs.
README_RE = re.compile(
    r"^read(?:me|chg|frcg)[a-z0-9]{0,8}(?:\.[a-z0-9]{1,8})?$"
)


def default_manifest_path(output: Path) -> Path:
    """Manifest path used when --manifest is omitted (outside the corpus)."""
    name = output.name or "corpus"
    return output.parent / MANIFEST_DIR_NAME / (name + MANIFEST_SUFFIX)


class IngestFailure(Exception):
    """A data or IO failure (exit code 1)."""

    exit_code = 1


class PolicyFailure(IngestFailure):
    """A usage, policy or unsafe-path failure (exit code 2)."""

    exit_code = 2


class UsageFailure(PolicyFailure):
    """Invalid command line input (exit code 2)."""


class _ArgumentParser(argparse.ArgumentParser):
    def error(self, message: str) -> None:
        raise UsageFailure(message)


@dataclass
class SkippedMember:
    archive: str
    member: str
    reason: str


@dataclass
class GapAnalysis:
    """Content-free counts for one gap outside a <DOC> block."""

    bytes_total: int = 0
    whitespace_bytes: int = 0
    comment_count: int = 0
    comment_bytes: int = 0
    declaration_count: int = 0
    declaration_bytes: int = 0
    bad_offset: Optional[int] = None
    unterminated: bool = False


@dataclass
class GapStats:
    """Aggregated gap inventory for one document member."""

    preamble_bytes: int = 0
    inter_block_bytes: int = 0
    suffix_bytes: int = 0
    whitespace_bytes: int = 0
    comment_count: int = 0
    comment_bytes: int = 0
    declaration_count: int = 0
    declaration_bytes: int = 0

    def add(self, category: str, analysis: GapAnalysis) -> None:
        if category == "preamble":
            self.preamble_bytes += analysis.bytes_total
        elif category == "inter_block":
            self.inter_block_bytes += analysis.bytes_total
        elif category == "suffix":
            self.suffix_bytes += analysis.bytes_total
        else:
            raise AssertionError("unknown gap category: %s" % category)
        self.whitespace_bytes += analysis.whitespace_bytes
        self.comment_count += analysis.comment_count
        self.comment_bytes += analysis.comment_bytes
        self.declaration_count += analysis.declaration_count
        self.declaration_bytes += analysis.declaration_bytes

    @property
    def gap_bytes_total(self) -> int:
        return self.preamble_bytes + self.inter_block_bytes + self.suffix_bytes

    @property
    def reasons(self) -> List[str]:
        reasons = []
        if self.comment_count:
            reasons.append("sgml-comment")
        if self.declaration_count:
            reasons.append("sgml-declaration")
        if self.whitespace_bytes:
            reasons.append("whitespace")
        return sorted(reasons)


@dataclass
class GapRecord:
    archive: str
    member: str
    documents: int
    member_bytes: int
    document_bytes: int
    stats: GapStats

    def validate(self) -> None:
        stats = self.stats
        context = "%s member %s" % (self.archive, _quote(self.member))
        if self.document_bytes + stats.gap_bytes_total != self.member_bytes:
            raise IngestFailure(
                "gap accounting invariant failed for %s: "
                "document_bytes %d + gap_bytes_total %d != member_bytes %d"
                % (
                    context,
                    self.document_bytes,
                    stats.gap_bytes_total,
                    self.member_bytes,
                )
            )
        if (
            stats.preamble_bytes
            + stats.inter_block_bytes
            + stats.suffix_bytes
            != stats.gap_bytes_total
        ):
            raise IngestFailure(
                "gap accounting invariant failed for %s: "
                "preamble + inter_block + suffix != gap_bytes_total"
                % context
            )
        if (
            stats.whitespace_bytes
            + stats.comment_bytes
            + stats.declaration_bytes
            != stats.gap_bytes_total
        ):
            raise IngestFailure(
                "gap accounting invariant failed for %s: "
                "whitespace + comment + declaration bytes != gap_bytes_total"
                % context
            )


@dataclass
class ArchiveRecord:
    path: Path
    file: str
    sha256: str
    size: int
    members: int = 0
    document_members: int = 0
    skipped: List[SkippedMember] = field(default_factory=list)
    gaps: List[GapRecord] = field(default_factory=list)


@dataclass
class DocumentRecord:
    docno: str
    path: str
    collection: str
    archive: str
    archive_index: int
    member: str
    member_index: int
    member_sha256: str
    offset: int
    length: int
    sha256: str
    size: int


def _sha256_bytes(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def _sha256_file(path: Path) -> str:
    digest = hashlib.sha256()
    with open(path, "rb") as handle:
        for chunk in iter(lambda: handle.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def _resolved(path: Path) -> str:
    """Absolute path with the existing prefix resolved, like Rust normalize_path."""
    return os.path.realpath(os.fspath(path))


def _fold_path(path: str) -> str:
    """Comparison form for containment: APFS is case-insensitive by default.

    `os.path.normcase` is the identity on POSIX, so it cannot answer the
    question here; `casefold` can. Folding both sides in one place is the point
    (issue #39): the repository guard used raw strings while the output guard
    folded, so a path spelled with different capitalisation could pass one and
    fail the other on the same volume.
    """
    return path.casefold()


def _is_within(root: str, candidate: str) -> bool:
    """True when `candidate` is `root` or sits below it, ignoring case."""
    root = _fold_path(root)
    candidate = _fold_path(candidate)
    if candidate == root:
        return True
    prefix = root if root.endswith(os.sep) else root + os.sep
    return candidate.startswith(prefix)


def _quote(text: str) -> str:
    """ASCII-only repr, so diagnostics never emit non-ASCII source text."""
    return repr(text).encode("ascii", "backslashreplace").decode("ascii")


def _display(data: bytes) -> str:
    return data.decode("ascii", "backslashreplace")


def _context(
    archive: Path, member: Optional[str] = None, offset: Optional[int] = None
) -> str:
    parts = [os.fspath(archive)]
    if member is not None:
        parts.append("member " + _quote(member))
    if offset is not None:
        parts.append("offset " + str(offset))
    return " ".join(parts)


def _previous_location(document: DocumentRecord) -> str:
    return (
        document.archive
        + " member "
        + _quote(document.member)
        + " offset "
        + str(document.offset)
    )


def _normalize_member(member: tarfile.TarInfo, archive: Path) -> str:
    """Validate a member name and strip leading './' components.

    An archive-root directory ('./' or '.') is returned as an empty string and
    recorded as a skipped directory by the caller. Regular members must have a
    non-empty name.
    """
    name = member.name
    while name.startswith("./"):
        name = name[2:]
    if member.isdir():
        name = name.rstrip("/")
        if name in ("", "."):
            return ""
    if name.startswith("/"):
        raise PolicyFailure(
            "%s: unsafe member %s: absolute path"
            % (archive, _quote(member.name))
        )
    if "\\" in name:
        raise PolicyFailure(
            "%s: unsafe member %s: backslash in name"
            % (archive, _quote(member.name))
        )
    if ".." in name.split("/"):
        raise PolicyFailure(
            "%s: unsafe member %s: parent component"
            % (archive, _quote(member.name))
        )
    if name in ("", "."):
        raise PolicyFailure(
            "%s: unsafe member %s: empty name"
            % (archive, _quote(member.name))
        )
    if any(ord(char) < 32 or ord(char) == 127 for char in name):
        raise PolicyFailure(
            "%s: unsafe member %s: control character"
            % (archive, _quote(member.name))
        )
    if not member.isdir() and member.name.endswith("/"):
        raise PolicyFailure(
            "%s: unsafe member %s: trailing separator on a file"
            % (archive, _quote(member.name))
        )
    return name


def _check_member_type(member: tarfile.TarInfo, archive: Path, name: str) -> None:
    if member.issym() or member.islnk():
        raise PolicyFailure(
            "%s: unsafe member %s: links are not allowed"
            % (archive, _quote(name))
        )
    if member.isdev() or member.isfifo():
        raise PolicyFailure(
            "%s: unsafe member %s: devices and FIFOs are not allowed"
            % (archive, _quote(name))
        )
    if not (member.isfile() or member.isdir()):
        raise PolicyFailure(
            "%s: unsafe member %s: unsupported member type"
            % (archive, _quote(name))
        )


def _skip_reason(name: str) -> Optional[str]:
    parts = [part for part in name.split("/") if part]
    if any(part.lower() == "aux" for part in parts):
        return "auxiliary source directory"
    if any(part.lower() == "dtds" for part in parts):
        return "dtds directory"
    if name.lower().endswith(".dtd"):
        return "dtd file"
    base = parts[-1].lower() if parts else ""
    if README_RE.match(base):
        return "readme file"
    if base == "md5sum":
        return "md5sum file"
    if base.startswith("md5sum."):
        suffix = base[len("md5sum.") :]
        if suffix and len(suffix) <= 8:
            return "md5sum file"
    if base.startswith("."):
        return "dotfile"
    if base.endswith("~"):
        return "backup file"
    return None


def _find_open_tag(lower: bytes, start: int) -> Tuple[Optional[int], Optional[int]]:
    """Next <DOC> or <DOC ...> tag as (start, end); end is -1 if unterminated.

    The byte after '<doc' must be '>' or whitespace. That is what keeps a
    <DOCNO> tag from being mistaken for a document open tag.
    """
    position = start
    while True:
        index = lower.find(b"<doc", position)
        if index < 0:
            return None, None
        after = index + 4
        if after >= len(lower):
            return index, -1
        byte = lower[after]
        if byte == 0x3E:
            return index, after + 1
        if byte in WHITESPACE:
            end = lower.find(b">", after)
            if end < 0:
                return index, -1
            return index, end + 1
        position = index + 1


def _declaration_end(
    data: bytes, start: int, archive: Path, member: str
) -> Optional[int]:
    """Return the end offset of a supported SGML declaration, or None.

    Supported names are DOCTYPE, ENTITY, ELEMENT and ATTLIST. The closing '>'
    must be outside single/double quotes and an internal [...] subset; comments
    inside the declaration stay part of its span. ``None`` means the '<!' bytes
    are not a supported declaration and must not be treated as opaque.
    """
    position = start + len(DECLARATION_OPEN)
    matched = None
    for keyword in DECLARATION_KEYWORDS:
        candidate = data[position : position + len(keyword)]
        if len(candidate) != len(keyword) or candidate.lower() != keyword:
            continue
        after = position + len(keyword)
        if after >= len(data) or data[after] in WHITESPACE or data[after] in b"[>":
            matched = keyword
            position = after
            break
    if matched is None:
        return None
    quote = 0
    bracket_depth = 0
    while position < len(data):
        byte = data[position]
        if quote:
            if byte == quote:
                quote = 0
            position += 1
            continue
        if data.startswith(COMMENT_OPEN, position):
            close = data.find(COMMENT_CLOSE, position + len(COMMENT_OPEN))
            if close < 0:
                raise IngestFailure(
                    "%s: unterminated <!-- inside declaration"
                    % _context(archive, member, position)
                )
            position = close + len(COMMENT_CLOSE)
            continue
        if data.startswith(DECLARATION_OPEN, position):
            if bracket_depth == 0:
                raise IngestFailure(
                    "%s: unsupported or malformed SGML declaration"
                    % _context(archive, member, position)
                )
            nested_end = _declaration_end(data, position, archive, member)
            if nested_end is None:
                raise IngestFailure(
                    "%s: unsupported or malformed SGML declaration"
                    % _context(archive, member, position)
                )
            position = nested_end
            continue
        if byte in (0x22, 0x27):
            quote = byte
            position += 1
            continue
        if byte == 0x5B:
            bracket_depth += 1
            position += 1
            continue
        if byte == 0x5D:
            if bracket_depth > 0:
                bracket_depth -= 1
            position += 1
            continue
        if byte == 0x3E and bracket_depth == 0:
            return position + 1
        position += 1
    raise IngestFailure(
        "%s: unterminated <!%s declaration"
        % (_context(archive, member, start), matched.decode("ascii").upper())
    )


def _mask_opaque_spans(data: bytes, archive: Path, member: str) -> bytes:
    """Blank comments and supported declarations in a same-length scan copy.

    Comments and declarations are scanned member-wide, including spans that
    contain tag-like text across a would-be <DOC>/</DOC> boundary. The copy is
    used only to ignore tag-like text; output slices always come from the
    original bytes.
    """
    masked = bytearray(data)
    position = 0
    total = len(data)
    while True:
        start = data.find(b"<", position)
        if start < 0:
            break
        if data.startswith(COMMENT_OPEN, start):
            close = data.find(COMMENT_CLOSE, start + len(COMMENT_OPEN))
            if close < 0:
                raise IngestFailure(
                    "%s: unterminated <!-- comment"
                    % _context(archive, member, start)
                )
            end = close + len(COMMENT_CLOSE)
            masked[start:end] = b" " * (end - start)
            position = end
            continue
        if data.startswith(DECLARATION_OPEN, start):
            end = _declaration_end(data, start, archive, member)
            if end is None:
                raise IngestFailure(
                    "%s: unsupported or malformed SGML declaration"
                    % _context(archive, member, start)
                )
            masked[start:end] = b" " * (end - start)
            position = end
            continue
        position = start + 1
    return bytes(masked)


def _analyze_gap(
    data: bytes, start: int, end: int, archive: Path, member: str
) -> GapAnalysis:
    """Count whitespace, comments and declarations in one outside-block gap."""
    analysis = GapAnalysis(bytes_total=end - start)
    position = start
    while position < end:
        byte = data[position]
        if byte in WHITESPACE:
            analysis.whitespace_bytes += 1
            position += 1
            continue
        if data.startswith(COMMENT_OPEN, position):
            close = data.find(COMMENT_CLOSE, position + len(COMMENT_OPEN))
            if close < 0:
                analysis.bad_offset = position
                analysis.unterminated = True
                return analysis
            span_end = close + len(COMMENT_CLOSE)
            if span_end > end:
                raise IngestFailure(
                    "%s: opaque span crosses a gap boundary"
                    % _context(archive, member, position)
                )
            analysis.comment_count += 1
            analysis.comment_bytes += span_end - position
            position = span_end
            continue
        if data.startswith(DECLARATION_OPEN, position):
            span_end = _declaration_end(data, position, archive, member)
            if span_end is not None:
                if span_end > end:
                    raise IngestFailure(
                        "%s: opaque span crosses a gap boundary"
                        % _context(archive, member, position)
                    )
                analysis.declaration_count += 1
                analysis.declaration_bytes += span_end - position
                position = span_end
                continue
        analysis.bad_offset = position
        return analysis
    return analysis


def _parse_member_blocks(
    data: bytes, archive: Path, member: str
) -> Tuple[List[Tuple[int, int]], GapStats, bytes]:
    """Return block (offset, length) rows, gap inventory, and masked bytes."""
    masked = _mask_opaque_spans(data, archive, member)
    lower = masked.lower()
    blocks: List[Tuple[int, int]] = []
    stats = GapStats()
    position = 0
    total = len(data)
    while True:
        open_start, open_end = _find_open_tag(lower, position)
        gap_end = open_start if open_start is not None else total
        analysis = _analyze_gap(data, position, gap_end, archive, member)
        if not blocks:
            where = "before the first <DOC>"
            category = "preamble"
        elif open_start is None:
            where = "after the last </DOC>"
            category = "suffix"
        else:
            where = "between </DOC> and <DOC>"
            category = "inter_block"
        if analysis.unterminated:
            raise IngestFailure(
                "%s: unterminated <!-- comment %s"
                % (
                    _context(
                        archive,
                        member,
                        analysis.bad_offset
                        if analysis.bad_offset is not None
                        else 0,
                    ),
                    where,
                )
            )
        if analysis.bad_offset is not None:
            raise IngestFailure(
                "%s: non-whitespace bytes %s"
                % (
                    _context(archive, member, analysis.bad_offset),
                    where,
                )
            )
        stats.add(category, analysis)
        if open_start is None:
            if not blocks:
                raise IngestFailure(
                    "%s: member contains no <DOC> block" % _context(archive, member, 0)
                )
            break
        if open_end is None or open_end < 0:
            raise IngestFailure(
                "%s: unterminated <DOC> tag" % _context(archive, member, open_start)
            )
        close_start = lower.find(b"</doc>", open_end)
        if close_start < 0:
            raise IngestFailure(
                "%s: missing </DOC> for this block"
                % _context(archive, member, open_start)
            )
        nested_start, _ = _find_open_tag(lower, open_end)
        if nested_start is not None and nested_start < close_start:
            raise IngestFailure(
                "%s: nested <DOC> before </DOC>"
                % _context(archive, member, nested_start)
            )
        end = close_start + len(b"</doc>")
        blocks.append((open_start, end - open_start))
        position = end
        if position >= total:
            break
    return blocks, stats, masked


def _parse_docno(
    masked_block: bytes,
    block: bytes,
    archive: Path,
    member: str,
    block_offset: int,
) -> bytes:
    """Return the stripped <DOCNO> value of one block, or fail.

    ``masked_block`` is the same-length copy with SGML comments and supported
    declarations blanked, so tag-like text inside them cannot count as a DOCNO
    pair. The value is sliced from the original block.
    """
    lower = masked_block.lower()
    opens: List[Tuple[int, int]] = []
    position = 0
    while True:
        index = lower.find(b"<docno", position)
        if index < 0:
            break
        after = index + 6
        if after < len(lower) and (lower[after] == 0x3E or lower[after] in WHITESPACE):
            end = lower.find(b">", after)
            if end < 0:
                raise IngestFailure(
                    "%s: unterminated <DOCNO> tag"
                    % _context(archive, member, block_offset + index)
                )
            opens.append((index, end + 1))
        position = index + 1
    closes: List[int] = []
    position = 0
    while True:
        index = lower.find(b"</docno>", position)
        if index < 0:
            break
        closes.append(index)
        position = index + len(b"</docno>")
    if len(opens) != 1 or len(closes) != 1:
        raise IngestFailure(
            "%s: expected exactly one <DOCNO> (found %d open, %d close)"
            % (
                _context(archive, member, block_offset),
                len(opens),
                len(closes),
            )
        )
    open_start, open_end = opens[0]
    close_start = closes[0]
    if close_start < open_end:
        raise IngestFailure(
            "%s: malformed <DOCNO> pair"
            % _context(archive, member, block_offset + open_start)
        )
    return block[open_end:close_start].strip()


def _validate_docno(
    value: bytes, archive: Path, member: str, block_offset: int
) -> str:
    context = _context(archive, member, block_offset)
    if not value:
        raise IngestFailure("%s: empty <DOCNO>" % context)
    if any(byte >= 0x80 for byte in value):
        raise IngestFailure(
            "%s: unsafe docno %s: non-ASCII" % (context, _quote(_display(value)))
        )
    if b"/" in value or b"\\" in value or b":" in value:
        raise IngestFailure(
            "%s: unsafe docno %s: path separator or colon"
            % (context, _quote(_display(value)))
        )
    if any(byte < 0x20 or byte == 0x7F for byte in value):
        raise IngestFailure(
            "%s: unsafe docno %s: control character"
            % (context, _quote(_display(value)))
        )
    if value.startswith(b"."):
        raise IngestFailure(
            "%s: unsafe docno %s: leading dot (. and .. included)"
            % (context, _quote(_display(value)))
        )
    # TREC <DOCNO> tags are commonly padded ("<DOCNO> FBIS3-1 </DOCNO>"); the
    # padding is stripped as formatting above. This check keeps the documented
    # invariant explicit for values that still carry whitespace at the edges.
    if value != value.strip():
        raise IngestFailure(
            "%s: unsafe docno %s: leading or trailing whitespace"
            % (context, _quote(_display(value)))
        )
    if len(value) > MAX_DOCNO_BYTES:
        raise IngestFailure(
            "%s: unsafe docno %s: %d bytes (at most %d fit in <docno>.txt)"
            % (
                context,
                _quote(_display(value)),
                len(value),
                MAX_DOCNO_BYTES,
            )
        )
    return value.decode("ascii")


def _collection_of(member: str) -> str:
    parts = [part for part in member.split("/") if part]
    for part in parts:
        canonical = KNOWN_COLLECTIONS.get(part.lower())
        if canonical is not None:
            return canonical
    if len(parts) > 1:
        return parts[0]
    return "UNKNOWN"


def _read_member(
    archive: tarfile.TarFile, member: tarfile.TarInfo, path: Path, name: str
) -> bytes:
    try:
        extracted = archive.extractfile(member)
    except (tarfile.TarError, OSError) as exc:
        raise IngestFailure(
            "%s: cannot read member: %s" % (_context(path, name), exc)
        ) from exc
    if extracted is None:
        raise IngestFailure("%s: member has no data" % _context(path, name))
    try:
        return extracted.read()
    except (EOFError, OSError) as exc:
        raise IngestFailure(
            "%s: cannot read member: %s" % (_context(path, name), exc)
        ) from exc


def _scan_member(
    archive: tarfile.TarFile,
    archive_path: Path,
    archive_index: int,
    record: ArchiveRecord,
    member_index: int,
    member: tarfile.TarInfo,
    documents: List[DocumentRecord],
    seen_exact: Dict[str, DocumentRecord],
    seen_folded: Dict[str, DocumentRecord],
) -> None:
    name = _normalize_member(member, archive_path)
    _check_member_type(member, archive_path, name)
    if member.isdir():
        reason = "directory"
        if _skip_reason(name) == "auxiliary source directory":
            reason = "auxiliary source directory"
        record.skipped.append(
            SkippedMember(record.file, name if name else ".", reason)
        )
        return
    reason = _skip_reason(name)
    if reason is not None:
        record.skipped.append(SkippedMember(record.file, name, reason))
        return
    data = _read_member(archive, member, archive_path, name)
    member_sha256 = _sha256_bytes(data)
    blocks, gap_stats, masked = _parse_member_blocks(data, archive_path, name)
    record.document_members += 1
    document_bytes = sum(length for _, length in blocks)
    gap_record = GapRecord(
        record.file,
        name,
        len(blocks),
        len(data),
        document_bytes,
        gap_stats,
    )
    gap_record.validate()
    record.gaps.append(gap_record)
    collection = _collection_of(name)
    for offset, length in blocks:
        block = data[offset : offset + length]
        masked_block = masked[offset : offset + length]
        docno_bytes = _parse_docno(
            masked_block, block, archive_path, name, offset
        )
        docno = _validate_docno(docno_bytes, archive_path, name, offset)
        previous = seen_exact.get(docno)
        if previous is not None:
            raise IngestFailure(
                "%s: duplicate docno %s (already at %s)"
                % (
                    _context(archive_path, name, offset),
                    _quote(docno),
                    _previous_location(previous),
                )
            )
        folded = docno.lower()
        previous = seen_folded.get(folded)
        if previous is not None:
            raise IngestFailure(
                "%s: case-insensitive docno collision %s and %s "
                "(already at %s; APFS is case-insensitive)"
                % (
                    _context(archive_path, name, offset),
                    _quote(previous.docno),
                    _quote(docno),
                    _previous_location(previous),
                )
            )
        document = DocumentRecord(
            docno=docno,
            path=docno + ".txt",
            collection=collection,
            archive=record.file,
            archive_index=archive_index,
            member=name,
            member_index=member_index,
            member_sha256=member_sha256,
            offset=offset,
            length=length,
            sha256=_sha256_bytes(block),
            size=length,
        )
        seen_exact[docno] = document
        seen_folded[folded] = document
        documents.append(document)


def _scan_archives(
    archives: Sequence[Path],
) -> Tuple[List[ArchiveRecord], List[DocumentRecord]]:
    records: List[ArchiveRecord] = []
    documents: List[DocumentRecord] = []
    seen_exact: Dict[str, DocumentRecord] = {}
    seen_folded: Dict[str, DocumentRecord] = {}
    for archive_index, archive_path in enumerate(archives):
        try:
            sha256 = _sha256_file(archive_path)
            size = archive_path.stat().st_size
        except OSError as exc:
            raise IngestFailure("%s: cannot read archive: %s" % (archive_path, exc)) from exc
        record = ArchiveRecord(
            path=archive_path, file=archive_path.name, sha256=sha256, size=size
        )
        try:
            with tarfile.open(archive_path, "r:gz") as archive:
                for member_index, member in enumerate(archive):
                    record.members += 1
                    _scan_member(
                        archive,
                        archive_path,
                        archive_index,
                        record,
                        member_index,
                        member,
                        documents,
                        seen_exact,
                        seen_folded,
                    )
        except (tarfile.TarError, OSError, EOFError, zlib.error) as exc:
            raise IngestFailure(
                "%s: cannot read archive: %s" % (archive_path, exc)
            ) from exc
        if record.document_members == 0:
            raise IngestFailure(
                "%s: no document members with <DOC> blocks" % archive_path
            )
        records.append(record)
    return records, documents


def _parse_expect_counts(values: Sequence[str]) -> Dict[str, int]:
    expected: Dict[str, int] = {}
    for value in values:
        if "=" not in value:
            raise UsageFailure(
                "invalid --expect-count %s: expected COLLECTION=COUNT" % _quote(value)
            )
        collection, count_text = value.split("=", 1)
        if not collection:
            raise UsageFailure(
                "invalid --expect-count %s: collection is empty" % _quote(value)
            )
        if collection in expected:
            raise UsageFailure(
                "invalid --expect-count %s: collection repeated" % _quote(collection)
            )
        try:
            count = int(count_text, 10)
        except ValueError as exc:
            raise UsageFailure(
                "invalid --expect-count %s: count is not an integer" % _quote(value)
            ) from exc
        if count < 0:
            raise UsageFailure(
                "invalid --expect-count %s: count is negative" % _quote(value)
            )
        expected[collection] = count
    return expected


def _check_expected_counts(
    expected: Dict[str, int], documents: Sequence[DocumentRecord]
) -> None:
    actual: Dict[str, int] = {}
    for document in documents:
        actual[document.collection] = actual.get(document.collection, 0) + 1
    mismatches: List[str] = []
    for collection in sorted(expected):
        want = expected[collection]
        got = actual.get(collection, 0)
        if want != got:
            mismatches.append("%s expected %d, actual %d" % (collection, want, got))
    if mismatches:
        raise IngestFailure(
            "expected document counts do not match: " + "; ".join(mismatches)
        )


def _build_manifest(
    records: Sequence[ArchiveRecord], documents: Sequence[DocumentRecord]
) -> dict:
    collections: Dict[str, int] = {}
    for document in documents:
        collections[document.collection] = collections.get(document.collection, 0) + 1
    archives = [
        {
            "file": record.file,
            "sha256": record.sha256,
            "bytes": record.size,
            "members": record.members,
            "document_members": record.document_members,
            "skipped_members": len(record.skipped),
            "gap_bytes": sum(
                gap.stats.gap_bytes_total for gap in record.gaps
            ),
            "gap_comments": sum(
                gap.stats.comment_count for gap in record.gaps
            ),
            "gap_declarations": sum(
                gap.stats.declaration_count for gap in record.gaps
            ),
            "document_bytes": sum(
                gap.document_bytes for gap in record.gaps
            ),
            "member_bytes": sum(gap.member_bytes for gap in record.gaps),
        }
        for record in sorted(records, key=lambda item: item.file)
    ]
    document_entries = [
        {
            "docno": document.docno,
            "path": document.path,
            "collection": document.collection,
            "archive": document.archive,
            "member": document.member,
            "member_sha256": document.member_sha256,
            "offset": document.offset,
            "length": document.length,
            "sha256": document.sha256,
            "bytes": document.size,
        }
        for document in sorted(documents, key=lambda item: item.docno)
    ]
    skipped_entries = [
        {"archive": item.archive, "member": item.member, "reason": item.reason}
        for item in sorted(
            (entry for record in records for entry in record.skipped),
            key=lambda item: (item.archive, item.member),
        )
    ]
    gap_entries = [
        {
            "archive": gap.archive,
            "member": gap.member,
            "documents": gap.documents,
            "member_bytes": gap.member_bytes,
            "document_bytes": gap.document_bytes,
            "preamble_bytes": gap.stats.preamble_bytes,
            "inter_block_bytes": gap.stats.inter_block_bytes,
            "suffix_bytes": gap.stats.suffix_bytes,
            "gap_bytes_total": gap.stats.gap_bytes_total,
            "whitespace_bytes": gap.stats.whitespace_bytes,
            "comment_count": gap.stats.comment_count,
            "comment_bytes": gap.stats.comment_bytes,
            "declaration_count": gap.stats.declaration_count,
            "declaration_bytes": gap.stats.declaration_bytes,
            "reasons": gap.stats.reasons,
        }
        for gap in sorted(
            (gap for record in records for gap in record.gaps),
            key=lambda item: (item.archive, item.member),
        )
    ]
    return {
        "tool": TOOL_NAME,
        "format_version": FORMAT_VERSION,
        "archives": archives,
        "collections": collections,
        "documents": document_entries,
        "skipped_members": skipped_entries,
        "skipped_gaps": gap_entries,
        "totals": {
            "documents": len(documents),
            "bytes": sum(document.size for document in documents),
            "archives": len(records),
            "collections": len(collections),
            "gap_bytes": sum(
                gap.stats.gap_bytes_total
                for record in records
                for gap in record.gaps
            ),
            "gap_comments": sum(
                gap.stats.comment_count
                for record in records
                for gap in record.gaps
            ),
            "gap_declarations": sum(
                gap.stats.declaration_count
                for record in records
                for gap in record.gaps
            ),
            "document_bytes": sum(
                gap.document_bytes
                for record in records
                for gap in record.gaps
            ),
            "member_bytes": sum(
                gap.member_bytes
                for record in records
                for gap in record.gaps
            ),
        },
    }


def _manifest_text(manifest: dict) -> str:
    return json.dumps(manifest, sort_keys=True, indent=2, ensure_ascii=True) + "\n"


def _reject_archive_path_conflict(
    label: str, path: Path, resolved: str, archives: Sequence[Path]
) -> None:
    """Reject a path inside, equal to, or above an archive directory."""
    for archive in archives:
        archive_resolved = _resolved(archive)
        archive_lexical = os.path.abspath(os.fspath(archive))
        if resolved == archive_resolved:
            raise PolicyFailure(
                "%s %s is an archive file (%s)"
                % (label, _quote(os.fspath(path)), os.fspath(archive))
            )
        parents = {
            os.path.dirname(archive_resolved),
            os.path.dirname(archive_lexical),
        }
        for archive_parent in sorted(parents):
            if _is_within(archive_parent, resolved):
                raise PolicyFailure(
                    "%s %s is inside the archive directory (%s)"
                    % (label, _quote(os.fspath(path)), archive_parent)
                )
            if _is_within(resolved, archive_parent):
                raise PolicyFailure(
                    "%s %s is an ancestor of the archive directory (%s)"
                    % (label, _quote(os.fspath(path)), archive_parent)
                )


def _check_archive_base_names(archives: Sequence[Path]) -> None:
    seen: Dict[str, Path] = {}
    for archive in archives:
        name = archive.name
        previous = seen.get(name)
        if previous is not None:
            raise PolicyFailure(
                "archives %s and %s share the base name %s; "
                "the manifest needs a distinct file name per archive"
                % (
                    _quote(os.fspath(previous)),
                    _quote(os.fspath(archive)),
                    _quote(name),
                )
            )
        seen[name] = archive


def _check_output_root(
    output: Path, archives: Sequence[Path], manifest_path: Path
) -> str:
    resolved = _resolved(output)
    repo_root = _resolved(REPO_ROOT)
    if _is_within(repo_root, resolved):
        raise PolicyFailure(
            "output %s resolves inside this repository (%s)"
            % (_quote(os.fspath(output)), repo_root)
        )
    _reject_archive_path_conflict("output", output, resolved, archives)
    if os.path.exists(resolved) and not os.path.isdir(resolved):
        raise PolicyFailure(
            "output %s is an existing file; refusing to replace it"
            % _quote(os.fspath(output))
        )
    if os.path.isdir(resolved) and os.listdir(resolved):
        raise PolicyFailure(
            "output %s is not empty; refusing to mix with existing files"
            % _quote(os.fspath(output))
        )
    manifest_resolved = _resolved(manifest_path)
    if _is_within(repo_root, manifest_resolved):
        raise PolicyFailure(
            "manifest %s resolves inside this repository (%s)"
            % (_quote(os.fspath(manifest_path)), repo_root)
        )
    if _is_within(resolved, manifest_resolved):
        raise PolicyFailure(
            "manifest %s resolves inside the output root (%s); "
            "the manifest must be outside the corpus"
            % (_quote(os.fspath(manifest_path)), resolved)
        )
    _reject_archive_path_conflict("manifest", manifest_path, manifest_resolved, archives)
    if os.path.exists(manifest_resolved):
        raise PolicyFailure(
            "manifest %s already exists; refusing to overwrite it"
            % _quote(os.fspath(manifest_path))
        )
    return resolved


def _ensure_private_dir(path: str) -> None:
    """Create missing directories with mode 0700, leaving existing ones alone."""
    if not path:
        return
    missing = []
    current = path
    while current and not os.path.isdir(current):
        missing.append(current)
        parent = os.path.dirname(current)
        if parent == current:
            break
        current = parent
    for directory in reversed(missing):
        try:
            os.mkdir(directory, 0o700)
        except FileExistsError:
            if not os.path.isdir(directory):
                raise
        os.chmod(directory, 0o700)


def _write_manifest_atomic(manifest_path: str, text: str) -> None:
    """Write the manifest through a 0600 temporary file and os.replace."""
    parent = os.path.dirname(manifest_path)
    _ensure_private_dir(parent)
    descriptor, temp_path = tempfile.mkstemp(
        prefix="." + os.path.basename(manifest_path) + ".", dir=parent
    )
    try:
        with os.fdopen(descriptor, "wb") as handle:
            os.fchmod(handle.fileno(), 0o600)
            handle.write(text.encode("ascii"))
            handle.flush()
            os.fsync(handle.fileno())
        os.replace(temp_path, manifest_path)
        temp_path = None
    finally:
        if temp_path is not None:
            try:
                os.unlink(temp_path)
            except FileNotFoundError:
                pass


def _finalize_output(staging: str, output: str, output_existed: bool) -> None:
    """Rename staging to output, replacing only a pre-existing empty directory."""
    if not output_existed:
        os.rename(staging, output)
        return
    os.rmdir(output)
    try:
        os.rename(staging, output)
    except OSError:
        try:
            os.makedirs(output, mode=0o700, exist_ok=True)
            os.chmod(output, 0o700)
        except OSError:
            pass
        raise


def _rollback(
    staging: Optional[str], manifest_written: bool, manifest_path: str
) -> List[str]:
    """Remove only the staging directory and manifest this invocation created."""
    errors = []
    if staging and os.path.isdir(staging):
        try:
            shutil.rmtree(staging)
        except OSError as exc:
            errors.append("cannot remove staging %s: %s" % (_quote(staging), exc))
    if manifest_written and os.path.exists(manifest_path):
        try:
            os.unlink(manifest_path)
        except OSError as exc:
            errors.append("cannot remove manifest %s: %s" % (_quote(manifest_path), exc))
    return errors


def _write_exclusive(path: str, data: bytes) -> None:
    flags = os.O_WRONLY | os.O_CREAT | os.O_EXCL
    try:
        descriptor = os.open(path, flags, 0o600)
    except FileExistsError as exc:
        raise PolicyFailure(
            "output file already exists: %s" % _quote(path)
        ) from exc
    except OSError as exc:
        raise IngestFailure("cannot create %s: %s" % (_quote(path), exc)) from exc
    try:
        with os.fdopen(descriptor, "wb") as handle:
            os.fchmod(handle.fileno(), 0o600)
            handle.write(data)
    except OSError as exc:
        raise IngestFailure("cannot write %s: %s" % (_quote(path), exc)) from exc


def _write_documents(
    records: Sequence[ArchiveRecord],
    documents: Sequence[DocumentRecord],
    output: str,
) -> None:
    grouped: Dict[int, Dict[int, List[DocumentRecord]]] = {}
    for document in documents:
        by_member = grouped.setdefault(document.archive_index, {})
        by_member.setdefault(document.member_index, []).append(document)
    written = 0
    for archive_index, record in enumerate(records):
        try:
            actual_sha256 = _sha256_file(record.path)
        except OSError as exc:
            raise IngestFailure(
                "%s: cannot read archive on the second pass: %s"
                % (record.path, exc)
            ) from exc
        if actual_sha256 != record.sha256:
            raise IngestFailure(
                "%s: archive sha256 changed between passes (expected %s, got %s)"
                % (record.path, record.sha256, actual_sha256)
            )
        members = grouped.get(archive_index, {})
        seen_members = set()
        try:
            with tarfile.open(record.path, "r:gz") as archive:
                for member_index, member in enumerate(archive):
                    group = members.get(member_index)
                    if not group:
                        continue
                    name = _normalize_member(member, record.path)
                    if name != group[0].member:
                        raise IngestFailure(
                            "%s: member %s changed between passes"
                            % (record.path, _quote(name))
                        )
                    if not member.isfile():
                        raise IngestFailure(
                            "%s: member is no longer a regular file"
                            % _context(record.path, name)
                        )
                    data = _read_member(archive, member, record.path, name)
                    if _sha256_bytes(data) != group[0].member_sha256:
                        raise IngestFailure(
                            "%s: member sha256 changed between passes"
                            % _context(record.path, name)
                        )
                    for document in group:
                        block = data[
                            document.offset : document.offset + document.length
                        ]
                        if (
                            len(block) != document.length
                            or _sha256_bytes(block) != document.sha256
                        ):
                            raise IngestFailure(
                                "%s: document %s changed between passes"
                                % (
                                    _context(
                                        record.path,
                                        document.member,
                                        document.offset,
                                    ),
                                    _quote(document.docno),
                                )
                            )
                        target = os.path.join(output, document.path)
                        _write_exclusive(target, block)
                        written += 1
                    seen_members.add(member_index)
        except (tarfile.TarError, OSError, EOFError, zlib.error) as exc:
            raise IngestFailure(
                "%s: cannot read archive on the second pass: %s"
                % (record.path, exc)
            ) from exc
        if len(seen_members) != len(members):
            raise IngestFailure(
                "%s: %d document member(s) disappeared between passes"
                % (record.path, len(members) - len(seen_members))
            )
    if written != len(documents):
        raise IngestFailure(
            "wrote %d of %d documents" % (written, len(documents))
        )


def _print_summary(
    records: Sequence[ArchiveRecord],
    documents: Sequence[DocumentRecord],
    manifest: dict,
    manifest_path: Path,
    dry_run: bool,
) -> None:
    print("trec ingest")
    print("archives: %d" % len(records))
    print("documents: %d" % len(documents))
    print("bytes: %d" % manifest["totals"]["bytes"])
    print("collections:")
    for collection in sorted(manifest["collections"]):
        print("  %s: %d" % (collection, manifest["collections"][collection]))
    print("skipped members: %d" % len(manifest["skipped_members"]))
    print("manifest: %s" % os.fspath(manifest_path))
    if dry_run:
        print("dry run: no files written")
    print(
        "licence: this tool does not verify NIST permission; "
        "confirm the TREC research-use licence before use"
    )


def _build_parser() -> argparse.ArgumentParser:
    parser = _ArgumentParser(
        prog="ingest_trec_shards.py",
        description="Split TREC shard archives into one file per <DOC> block.",
        epilog="Auxiliary members (DTDS directories, AUX source directories "
        "with an exact case-insensitive AUX path component, *.dtd, README/"
        "change-log basenames such as README, README.1ST, READMEFR, READCHG, "
        "READCHG.TXT and READFRCG, MD5SUM, dotfiles and '~' backups) are "
        "skipped and listed "
        "in the manifest. Outside <DOC> blocks only ASCII whitespace, closed SGML "
        "comments and supported SGML declarations are allowed. Comments and "
        "declarations are "
        "opaque member-wide; tag-like text inside them never affects boundaries "
        "or DOCNO. Supported declarations are DOCTYPE, ENTITY, ELEMENT and "
        "ATTLIST; unsupported <!...> is rejected. Every regular member needs a "
        "real <DOC> block, so comments/declarations alone fail. skipped_gaps "
        "records content-free gap/comment/declaration counts.",
    )
    parser.add_argument(
        "--archive",
        dest="archives",
        action="append",
        required=True,
        metavar="PATH",
        help="Archive to read (repeatable); archives are opened read-only.",
    )
    parser.add_argument(
        "--output",
        required=True,
        metavar="DIR",
        help="Directory that receives only <docno>.txt files; the manifest is "
        "written outside it.",
    )
    parser.add_argument(
        "--manifest",
        metavar="FILE",
        help="Manifest path (default: "
        "<output parent>/manifests/<output name>-ingest-manifest.json). "
        "It must be outside --output and is rejected if it resolves inside it. "
        "Rejected together with --dry-run.",
    )
    parser.add_argument(
        "--dry-run",
        action="store_true",
        help="Validate and report without creating a directory, file, manifest "
        "or staging directory.",
    )
    parser.add_argument(
        "--json",
        dest="json_output",
        action="store_true",
        help="Print the manifest to stdout in both modes.",
    )
    parser.add_argument(
        "--acknowledge-licensed-data",
        action="store_true",
        help="Acknowledge the NIST TREC research-use licence condition. "
        "The tool does not verify that permission exists.",
    )
    parser.add_argument(
        "--expect-count",
        dest="expect_counts",
        action="append",
        default=[],
        metavar="COLLECTION=COUNT",
        help="Require an exact document count per collection, for example "
        "FT=210158 (repeatable). Collections are inferred from member paths "
        "(FT, FR94, FBIS, LATIMES, CR).",
    )
    return parser


def _run(argv: Optional[Sequence[str]]) -> int:
    args = _build_parser().parse_args(argv)
    if args.manifest is not None and args.dry_run:
        raise UsageFailure("--manifest cannot be combined with --dry-run")
    if not args.dry_run and not args.acknowledge_licensed_data:
        raise PolicyFailure(
            "writing TREC data requires --acknowledge-licensed-data "
            "(NIST TREC research-use licence); the tool does not verify "
            "permission and nothing was written"
        )
    expected = _parse_expect_counts(args.expect_counts)
    archives = [Path(value) for value in args.archives]
    for archive in archives:
        if not os.path.isfile(archive):
            raise IngestFailure("%s: archive is not a readable file" % archive)
    _check_archive_base_names(archives)
    output = Path(args.output)
    manifest_path = (
        Path(args.manifest)
        if args.manifest is not None
        else default_manifest_path(output)
    )
    resolved_output = _check_output_root(output, archives, manifest_path)
    records, documents = _scan_archives(archives)
    _check_expected_counts(expected, documents)
    manifest = _build_manifest(records, documents)
    text = _manifest_text(manifest)
    if args.dry_run:
        if args.json_output:
            sys.stdout.write(text)
        else:
            _print_summary(records, documents, manifest, manifest_path, True)
        return 0
    manifest_resolved = _resolved(manifest_path)
    output_parent = os.path.dirname(resolved_output)
    output_name = os.path.basename(resolved_output) or "output"
    output_existed = os.path.isdir(resolved_output)
    staging = None
    manifest_written = False
    try:
        _ensure_private_dir(output_parent)
        staging = tempfile.mkdtemp(
            prefix=".%s.ingest-" % output_name, dir=output_parent
        )
        os.chmod(staging, 0o700)
        _write_documents(records, documents, staging)
        _write_manifest_atomic(manifest_resolved, text)
        manifest_written = True
        _finalize_output(staging, resolved_output, output_existed)
        staging = None
    except Exception as exc:
        errors = _rollback(staging, manifest_written, manifest_resolved)
        if errors:
            raise IngestFailure(
                "rollback failed after %s; staging %s: %s"
                % (exc, _quote(staging or ""), "; ".join(errors))
            ) from exc
        raise
    if args.json_output:
        sys.stdout.write(text)
    else:
        _print_summary(records, documents, manifest, manifest_path, False)
    return 0


def main(argv: Optional[Sequence[str]] = None) -> int:
    try:
        return _run(argv)
    except IngestFailure as exc:
        print("FAIL %s" % exc, file=sys.stderr)
        return exc.exit_code
    except OSError as exc:
        print("FAIL io: %s" % exc, file=sys.stderr)
        return 1
    except Exception as exc:  # noqa: BLE001 - diagnostics must start with FAIL
        print("FAIL internal error: %s" % exc, file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main())
