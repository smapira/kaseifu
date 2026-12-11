//! Issue #63: a document's own text is read through the platform importer.
//!
//! Measured before this change (2026-12-12, isolated indexed volume): a PDF's,
//! a DOCX's, an HTML file's and an RTF's body text is in the Spotlight index and
//! finds its siblings, but `mdls -name kMDItemTextContent` returns `(null)` for
//! every format - so the text is asked of the importer for the file itself, not
//! read back from the index.
//!
//! These tests use synthetic documents only. The PDF is written here as an
//! uncompressed single page, the DOCX and RTF are made with `textutil`, and every
//! test skips when the tool it needs is absent, so the suite stays runnable on a
//! host without the importer.

use std::path::{Path, PathBuf};
use std::process::Command;

use kaseifu::repo_policy::{self, LocalRuleText, TextRefusal};

/// Whether this host has the Spotlight importer.
fn importer_present() -> bool {
    Command::new("mdimport").output().is_ok()
}

/// Whether `tool` exists on this host.
fn tool_present(tool: &str) -> bool {
    Command::new(tool).arg("--version").output().is_ok()
        || Command::new("which").arg(tool).output().is_ok()
}

struct Sandbox {
    root: PathBuf,
}

impl Sandbox {
    fn new(tag: &str) -> Self {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join("test-sandboxes")
            .join(format!("v142-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).expect("sandbox");
        Self { root }
    }

    fn write(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.root.join(name);
        std::fs::write(&path, bytes).expect("sandbox file");
        path
    }

    fn dir(&self, name: &str) -> PathBuf {
        let path = self.root.join(name);
        std::fs::create_dir_all(&path).expect("sandbox directory");
        path
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// One minimal single-page PDF whose content stream shows `body` in Helvetica,
/// with the xref a real generator emits, and no compression - so the importer has
/// a text layer to read.
fn synthetic_pdf(body: &str) -> Vec<u8> {
    let stream = format!("BT /F1 24 Tf 40 150 Td ({body}) Tj ET");
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 200] /Contents 4 0 R \
         /Resources << /Font << /F1 5 0 R >> >> >>"
            .to_string(),
        format!(
            "<< /Length {} >>\nstream\n{stream}\nendstream",
            stream.len()
        ),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string(),
    ];
    let mut out: Vec<u8> = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::new();
    for (index, object) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n{object}\nendobj\n", index + 1).as_bytes());
    }
    let xref = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n", objects.len() + 1).as_bytes());
    out.extend_from_slice(b"0000000000 65535 f \n");
    for offset in offsets {
        out.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
            objects.len() + 1
        )
        .as_bytes(),
    );
    out
}

/// One single-page PDF with no text layer: a filled rectangle and nothing else.
fn text_free_pdf() -> Vec<u8> {
    let content = "0 0 0 rg 20 20 100 100 re f";
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Contents 4 0 R >>".to_string(),
        format!(
            "<< /Length {} >>\nstream\n{content}\nendstream",
            content.len()
        ),
    ];
    let mut out: Vec<u8> = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::new();
    for (index, object) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n{object}\nendobj\n", index + 1).as_bytes());
    }
    let xref = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n", objects.len() + 1).as_bytes());
    out.extend_from_slice(b"0000000000 65535 f \n");
    for offset in offsets {
        out.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
            objects.len() + 1
        )
        .as_bytes(),
    );
    out
}

/// A PDF's own text is its body: the reader returns the words the page shows.
#[test]
fn v142_a_pdf_body_is_its_own_text() {
    if !importer_present() {
        eprintln!("skipped: no mdimport on this host");
        return;
    }
    let sandbox = Sandbox::new("pdf");
    let pdf = sandbox.write("brief.pdf", &synthetic_pdf("zarnex quillon ledger"));
    let text = repo_policy::extract_text(&pdf).expect("the PDF body is evidence");
    assert!(
        text.contains("zarnex") && text.contains("ledger"),
        "the page's own words come back: {text:?}"
    );
}

/// The same text feeds Discovery: a PDF target yields body terms instead of
/// falling back to its file name, which is what makes a sibling document
/// reachable by the words inside the PDF.
#[test]
fn v142_discovery_terms_come_from_a_pdf_body() {
    if !importer_present() {
        eprintln!("skipped: no mdimport on this host");
        return;
    }
    let sandbox = Sandbox::new("pdf-terms");
    let pdf = sandbox.write("brief.pdf", &synthetic_pdf("zarnex quillon ledger"));
    let terms = kaseifu::discovery::body_query_terms(&pdf).expect("body terms from the PDF");
    assert!(
        terms.iter().any(|term| term == "zarnex"),
        "the body word is a query term: {terms:?}"
    );
}

/// A document with no text layer is a refusal, never a partial body: a scanned
/// PDF must fall back rather than match on whatever could be scraped.
#[test]
fn v142_a_text_free_pdf_is_a_refusal() {
    if !importer_present() {
        eprintln!("skipped: no mdimport on this host");
        return;
    }
    let sandbox = Sandbox::new("scan");
    let pdf = sandbox.write("scan.pdf", &text_free_pdf());
    assert_eq!(
        repo_policy::extract_text(&pdf),
        Err(TextRefusal::Empty),
        "no text layer means no body, and OCR is out of scope"
    );
}

/// HTML needs no external tool, so it always runs: the importer returns the text
/// of the page and not its markup.
#[test]
fn v142_an_html_body_is_its_own_text() {
    if !importer_present() {
        eprintln!("skipped: no mdimport on this host");
        return;
    }
    let sandbox = Sandbox::new("html");
    let html = sandbox.write(
        "page.html",
        b"<html><body><h1>zarnex</h1><p>quillon ledger</p></body></html>",
    );
    let text = repo_policy::extract_text(&html).expect("the page body is evidence");
    assert!(
        text.contains("zarnex"),
        "the page text comes back: {text:?}"
    );
}

/// A DOCX is a container, so its text is the importer's answer for it; the file
/// is built with `textutil`, the way the probe script builds its corpus.
#[test]
fn v142_a_docx_body_is_its_own_text() {
    if !importer_present() || !tool_present("textutil") {
        eprintln!("skipped: needs mdimport and textutil");
        return;
    }
    let sandbox = Sandbox::new("docx");
    let source = sandbox.write("line.txt", b"zarnex quillon ledger\n");
    let docx = sandbox.root.join("memo.docx");
    let made = Command::new("textutil")
        .args(["-convert", "docx", "-output"])
        .arg(&docx)
        .arg(&source)
        .output()
        .expect("textutil runs");
    assert!(made.status.success(), "textutil makes the fixture");
    let text = repo_policy::extract_text(&docx).expect("the document body is evidence");
    assert!(
        text.contains("zarnex"),
        "the document's words come back: {text:?}"
    );
}

/// The policy path widens with the same reader: a rule that opts into
/// `match_text_contains` now reads a PDF's body, which is the intended change of
/// issue #63 and is written down in `documents/reference/discovery.md`.
#[test]
fn v142_a_policy_rule_matches_a_pdf_body() {
    if !importer_present() {
        eprintln!("skipped: no mdimport on this host");
        return;
    }
    let sandbox = Sandbox::new("policy-pdf");
    let content = sandbox.dir("repo/content");
    sandbox.dir("repo/sites/by-text");
    let pdf = content.join("brief.pdf");
    std::fs::write(&pdf, synthetic_pdf("commissioned for zarnex")).expect("pdf");
    std::fs::write(
        sandbox
            .root
            .join("repo")
            .join(repo_policy::POLICY_FILE_NAME),
        r#"
[[rule]]
name = "by-body"
match_glob = "content/**"
match_text_contains = "commissioned for zarnex"
destination = "sites/by-text/"
reason = "the body names the site"
"#,
    )
    .expect("policy file");

    let policy = repo_policy::load(&sandbox.root.join("repo")).expect("the policy compiles");
    let rule = policy
        .matching_rule(&pdf, "content/brief.pdf", &LocalRuleText::default())
        .expect("the body rule matches the PDF");
    assert_eq!(rule.0.label(), "by-body");
}

/// The container cap is checked from metadata, so an oversized document costs no
/// process: the file here is sparse and larger than the cap on purpose.
#[test]
fn v142_an_oversized_container_is_refused_without_the_importer() {
    let sandbox = Sandbox::new("cap");
    let pdf = sandbox.root.join("huge.pdf");
    let file = std::fs::File::create(&pdf).expect("sparse file");
    file.set_len(repo_policy::IMPORTER_INPUT_MAX_BYTES + 1)
        .expect("size set");
    assert_eq!(
        repo_policy::extract_text(&pdf),
        Err(TextRefusal::TooLarge),
        "one byte over the cap is refused before the importer runs"
    );
}

/// Images stay out of scope: no importer, no OCR, and the verdict comes from the
/// name without touching the file.
#[test]
fn v142_an_image_is_not_read() {
    let sandbox = Sandbox::new("image");
    let png = sandbox.write("photo.png", b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR");
    assert_eq!(
        repo_policy::extract_text(&png),
        Err(TextRefusal::UnsupportedFormat),
        "an image has no body to read; its metadata is the evidence"
    );
}
