//! The platform importer as a body-text source (issue #63).
//!
//! `mdimport -t -d3 <file>` runs the Spotlight importer for one file *without*
//! putting it in the index, and prints the attributes it would import, including
//! `kMDItemTextContent`. Measured 2026-12-12 on an isolated indexed volume:
//!
//! - the importer returns a PDF's, a DOCX's, an HTML file's and an RTF's own text
//!   for a file that is not in the index, in 0.03 s to 1.0 s per file (process
//!   start included);
//! - `mdls -name kMDItemTextContent` returns `(null)` for every format, even for
//!   an indexed file whose body a `kMDItemTextContent` query finds, so the index
//!   itself cannot be read back;
//! - an image with drawn text imports with `kMDItemTextContent = "<null>"`, which
//!   is why images stay out of scope.
//!
//! Nothing here parses a document. The importer is the same one the index uses, so
//! a term taken from this text is a term the index can also hold - which is what a
//! query needs and what a hand-written parser was measured not to give (it produced
//! no body text at all from a compressed PDF).
//!
//! Failures are refusals, never partial text: a missing importer, an output shape
//! this reader does not recognise, a timeout and "no text" are four different
//! answers and none of them is evidence.

use std::io::Read;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use super::TextRefusal;

/// The tool that runs a Spotlight importer on demand.
const IMPORTER: &str = "mdimport";

/// The attribute whose value is the file's own body text.
const TEXT_ATTRIBUTE: &str = "kMDItemTextContent";

/// The importer's value for "this file has no text".
const NO_TEXT_VALUE: &str = "<null>";

/// The most of the importer's output that is kept (8 MiB).
///
/// The attribute dump is several times the text, and a large PDF's text layer can
/// be near [`super::MATCH_TEXT_MAX_BYTES`]. Keeping a bounded prefix while still
/// draining the pipe means a huge answer cannot fill memory, and a huge answer is
/// refused by the size check that follows the parse.
const IMPORTED_OUTPUT_MAX_BYTES: usize = 8 << 20;

/// How often the child is polled while it runs.
const POLL_INTERVAL: Duration = Duration::from_millis(20);

/// Ask the importer for `file`'s text, bounded by `timeout` of wall clock.
///
/// The caller checks the format, the regular-file rule and the input cap before
/// this runs, so an oversized container costs no process. The child is always
/// killed and reaped on timeout: a hung importer must not hold the caller (a
/// `select` panel or a batch run).
pub(crate) fn read_text(file: &Path, timeout: Duration) -> Result<String, TextRefusal> {
    let output = run_importer(file, timeout)?;
    match parse_text(&output) {
        ParsedText::Text(text) if text.is_empty() => Err(TextRefusal::Empty),
        ParsedText::Text(text) => Ok(text),
        ParsedText::NoText => Err(TextRefusal::Empty),
        ParsedText::Unrecognised => Err(TextRefusal::ImporterUnavailable),
    }
}

/// Run the importer for one file and return what it printed.
fn run_importer(file: &Path, timeout: Duration) -> Result<String, TextRefusal> {
    let mut child = Command::new(IMPORTER)
        .args(["-t", "-d3"])
        .arg(file)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| TextRefusal::ImporterUnavailable)?;
    let Some(stdout) = child.stdout.take() else {
        let _ = child.kill();
        let _ = child.wait();
        return Err(TextRefusal::ImporterUnavailable);
    };
    // Drained on its own thread: waiting first and reading afterwards deadlocks as
    // soon as the output outgrows the pipe buffer.
    let reader = std::thread::spawn(move || read_bounded(stdout));
    if !wait_bounded(&mut child, timeout) {
        let _ = child.kill();
        let _ = child.wait();
        let _ = reader.join();
        return Err(TextRefusal::Timeout);
    }
    reader.join().map_err(|_| TextRefusal::ImporterUnavailable)
}

/// Whether the child exited on its own before `timeout`. Kills nothing; the caller
/// does, so the wait and the kill stay in one place.
fn wait_bounded(child: &mut Child, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => return true,
            Ok(None) if Instant::now() >= deadline => return false,
            Ok(None) => std::thread::sleep(POLL_INTERVAL),
            Err(_) => return false,
        }
    }
}

/// Read at most [`IMPORTED_OUTPUT_MAX_BYTES`] from the child, draining the rest so
/// the child never blocks on a full pipe.
fn read_bounded(mut reader: impl Read) -> String {
    let mut kept: Vec<u8> = Vec::new();
    let mut chunk = [0u8; 8192];
    loop {
        match reader.read(&mut chunk) {
            Ok(0) | Err(_) => break,
            Ok(count) => {
                if kept.len() < IMPORTED_OUTPUT_MAX_BYTES {
                    kept.extend_from_slice(&chunk[..count]);
                }
            }
        }
    }
    String::from_utf8_lossy(&kept).into_owned()
}

/// What the importer's output held.
#[derive(Debug, PartialEq, Eq)]
enum ParsedText {
    /// The text attribute, decoded.
    Text(String),
    /// The attribute is there and its value says the file has no text.
    NoText,
    /// No line this reader recognises, or a value it cannot decode: the output
    /// shape changed, so the body is not evidence.
    Unrecognised,
}

/// Pick the text attribute out of the importer's output.
///
/// Only the line `kMDItemTextContent = "..."` matters; every other attribute is
/// ignored, and a value that is not a complete quoted string is refused rather than
/// half-read. A future macOS that prints something else therefore falls back to the
/// file name instead of failing the run.
fn parse_text(output: &str) -> ParsedText {
    for line in output.lines() {
        let Some(rest) = line.trim_start().strip_prefix(TEXT_ATTRIBUTE) else {
            continue;
        };
        let Some(value) = rest.trim_start().strip_prefix('=') else {
            continue;
        };
        let value = value.trim_start();
        let Some(quoted) = value.strip_prefix('"') else {
            return ParsedText::Unrecognised;
        };
        let Some(decoded) = decode_quoted(quoted) else {
            return ParsedText::Unrecognised;
        };
        if decoded == NO_TEXT_VALUE || decoded.is_empty() {
            return ParsedText::NoText;
        }
        return ParsedText::Text(decoded);
    }
    ParsedText::Unrecognised
}

/// Decode the body of a quoted attribute value: `\Uxxxx` for a character outside
/// ASCII, `\n` `\t` `\r` for whitespace, `\"` and `\\` for themselves.
///
/// `None` when the closing quote never comes, so a truncated line is refused.
fn decode_quoted(quoted: &str) -> Option<String> {
    let mut out = String::with_capacity(quoted.len());
    let mut chars = quoted.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => return Some(out),
            '\\' => match chars.next()? {
                'U' => {
                    let hex: String = chars.by_ref().take(4).collect();
                    let code = u32::from_str_radix(&hex, 16).ok()?;
                    out.push(char::from_u32(code)?);
                }
                'n' => out.push('\n'),
                't' => out.push('\t'),
                'r' => out.push('\r'),
                other => out.push(other),
            },
            other => out.push(other),
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_text_attribute_is_taken_from_the_dump() {
        let output = "Imported '/tmp/a.pdf' of type 'com.adobe.pdf' with plugIn PDF.mdimporter.\n32 attributes returned\n    kMDItemFSName = \"a.pdf\";\n    kMDItemTextContent = \"zarnex quillon ledger\";\n";
        assert_eq!(
            parse_text(output),
            ParsedText::Text("zarnex quillon ledger".to_string())
        );
    }

    #[test]
    fn non_ascii_and_whitespace_escapes_are_decoded() {
        let output =
            "    kMDItemTextContent = \"\\U0e23\\U0e32\\U0e22 and\\nnext\\\"quoted\\\"\";\n";
        assert_eq!(
            parse_text(output),
            ParsedText::Text("ราย and\nnext\"quoted\"".to_string())
        );
    }

    #[test]
    fn a_file_without_text_is_not_an_error_and_not_evidence() {
        let output = "Imported '/tmp/sign.png' of type 'public.png' with plugIn Image.mdimporter.\n    kMDItemTextContent = \"<null>\";\n";
        assert_eq!(parse_text(output), ParsedText::NoText);
        assert_eq!(
            parse_text("    kMDItemTextContent = \"\";\n"),
            ParsedText::NoText
        );
    }

    #[test]
    fn an_unexpected_output_shape_is_refused() {
        for output in [
            "" as &str,
            "Imported '/tmp/a.pdf' with no attributes\n",
            "    kMDItemTextContent = 42;\n",
            "    kMDItemTextContent = \"unterminated\n",
            "    kMDItemTextContent = \"\\U12zz\";\n",
            "    kMDItemTextContents = \"other attribute\";\n",
        ] {
            assert_eq!(parse_text(output), ParsedText::Unrecognised, "{output:?}");
        }
    }

    #[test]
    fn a_hung_importer_is_killed_and_named() {
        // `/bin/sh` stands in for a hung importer: the same spawn/kill/wait path,
        // without depending on the real tool's speed.
        let started = Instant::now();
        let mut child = Command::new("/bin/sh")
            .args(["-c", "sleep 30"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("a child to hang");
        assert!(
            !wait_bounded(&mut child, Duration::from_millis(50)),
            "a running child must not report as finished"
        );
        let _ = child.kill();
        let _ = child.wait();
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "the caller must not wait for the child's own lifetime"
        );
    }
}
