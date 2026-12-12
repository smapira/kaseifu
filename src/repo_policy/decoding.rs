//! Decoding a text document's bytes (issue #65).
//!
//! A text file is not always UTF-8. A Japanese document saved by an older
//! editor, or exported from a legacy system, is Shift_JIS (CP932) or EUC-JP, and
//! tomorrow's file may be UTF-16 with a BOM. Refusing those bytes made a written
//! rule fail silently: `match_text_contains` never matched, and Discovery never
//! saw the body - the owner's measurement (2026-12-12, isolated indexed volume)
//! put the policy effect at "always misses" and the Discovery effect at a mixed
//! folder only, because a folder where *every* document is Shift_JIS has no body
//! text in the index at all (Spotlight indexes text it can decode; measured 0 of 2
//! documents matched a term that matched 2 of 2 in UTF-8).
//!
//! Order, and why:
//!
//! 1. A byte-order mark is the author's own statement of the encoding, so it wins
//!    over everything else. UTF-8, UTF-16LE and UTF-16BE are accepted; a UTF-32
//!    mark is refused rather than decoded as UTF-16, which would produce text made
//!    of NUL characters.
//! 2. Valid UTF-8 stays UTF-8. It is the product standard and needs no guess.
//! 3. A NUL byte means binary: after the BOM check, UTF-16 text is the only text
//!    that contains NULs, and it carries a mark. A PDF, an archive or an image must
//!    never become a body.
//! 4. Otherwise one legacy Japanese encoding is chosen by detection
//!    (`chardetng`), and only from an allowlist of Shift_JIS and EUC-JP. Anything
//!    else is refused: a Western single-byte guess would decode *any* bytes into
//!    text, which is exactly the false body this reader must not produce.
//! 5. The decoded result must still look like text: control characters other than
//!    tab, newline and carriage return are counted, and a body where they are more
//!    than [`MAX_CONTROL_RATIO`] of the characters is refused as binary.
//!
//! Dependencies: `encoding_rs` was already built for this binary (reqwest uses it
//! to decode HTTP charsets), so naming it costs no new crate; `chardetng` is 57 KB
//! of source, MIT OR Apache-2.0, with no dependencies of its own. Both are the
//! implementation Mozilla ships in Firefox for this exact job.

use encoding_rs::{EUC_JP, Encoding, SHIFT_JIS, UTF_8, UTF_16BE, UTF_16LE};

use super::TextRefusal;

/// The share of control characters above which decoded bytes are binary.
///
/// Text contains none outside tab, newline and carriage return, so a low bar is
/// enough; 10 percent leaves room for a file with many line breaks and still
/// rejects a decoded archive or image.
const MAX_CONTROL_RATIO: f32 = 0.1;

/// The encodings a byte-order mark can name, in the order the mark is checked.
///
/// `None` is a mark this reader refuses: a UTF-32 file is not decoded as UTF-16,
/// because that would produce a body made of NUL characters instead of a refusal.
const BOMS: [(&[u8], Option<&Encoding>); 5] = [
    (b"\xEF\xBB\xBF", Some(UTF_8)),
    (b"\xFF\xFE\x00\x00", None),
    (b"\x00\x00\xFE\xFF", None),
    (b"\xFF\xFE", Some(UTF_16LE)),
    (b"\xFE\xFF", Some(UTF_16BE)),
];

pub(crate) fn decode_text(bytes: &[u8]) -> Result<String, TextRefusal> {
    if let Some(text) = decode_by_bom(bytes)? {
        return Ok(text);
    }
    if let Ok(text) = std::str::from_utf8(bytes) {
        return Ok(text.to_string());
    }
    if bytes.contains(&0) {
        return Err(TextRefusal::Binary);
    }
    let encoding = detected_legacy_encoding(bytes)?;
    let text = decode_with(encoding, bytes)?;
    reject_binary(&text)?;
    Ok(text)
}

/// Decode when a byte-order mark says which encoding it is.
///
/// `Ok(None)` means "no mark", so the caller continues. A UTF-32 mark is refused
/// here instead of being decoded as UTF-16.
fn decode_by_bom(bytes: &[u8]) -> Result<Option<String>, TextRefusal> {
    for (bom, encoding) in BOMS {
        if !bytes.starts_with(bom) {
            continue;
        }
        let Some(encoding) = encoding else {
            return Err(TextRefusal::NotUtf8);
        };
        let text = decode_with(encoding, &bytes[bom.len()..])?;
        reject_binary(&text)?;
        return Ok(Some(text));
    }
    Ok(None)
}

/// One legacy encoding for bytes that are not UTF-8, or [`TextRefusal::NotUtf8`]
/// when the detector names something outside the allowlist.
fn detected_legacy_encoding(bytes: &[u8]) -> Result<&'static Encoding, TextRefusal> {
    // ISO-2022-JP is not in the allowlist: it is a stateful escape-sequence
    // encoding whose guesses rely on counting escapes, and a wrong guess would
    // decode the whole file into mojibake. Only the two stateless Japanese legacy
    // encodings are accepted.
    let mut detector = chardetng::EncodingDetector::new(chardetng::Iso2022JpDetection::Deny);
    detector.feed(bytes, true);
    let guess = detector.guess(None, chardetng::Utf8Detection::Deny);
    match guess.name() {
        "Shift_JIS" => Ok(SHIFT_JIS),
        "EUC-JP" => Ok(EUC_JP),
        _ => Err(TextRefusal::NotUtf8),
    }
}

/// Decode with `encoding`, refusing anything the encoding could not represent.
fn decode_with(encoding: &'static Encoding, bytes: &[u8]) -> Result<String, TextRefusal> {
    let (text, _, had_errors) = encoding.decode(bytes);
    if had_errors {
        return Err(TextRefusal::NotUtf8);
    }
    Ok(text.into_owned())
}

/// Refuse a decoded body that is mostly control characters.
fn reject_binary(text: &str) -> Result<(), TextRefusal> {
    let total = text.chars().count();
    if total == 0 {
        return Ok(());
    }
    let control = text
        .chars()
        .filter(|c| c.is_control() && !matches!(c, '\t' | '\n' | '\r'))
        .count();
    if (control as f32) / (total as f32) > MAX_CONTROL_RATIO {
        return Err(TextRefusal::Binary);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `会社` in Shift_JIS, produced with `iconv -f UTF-8 -t SHIFT_JIS`.
    const KABUSIKI_SJIS: &[u8] = b"\x89\xEF\x8E\xD0";
    /// The same word in EUC-JP, produced with `iconv -f UTF-8 -t EUC-JP`.
    const KABUSIKI_EUC: &[u8] = b"\xB2\xF1\xBC\xD2";

    #[test]
    fn utf8_is_unchanged_and_a_bom_is_dropped() {
        assert_eq!(decode_text("会議\n".as_bytes()), Ok("会議\n".to_string()));
        assert_eq!(
            decode_text(b"\xEF\xBB\xBFnote"),
            Ok("note".to_string()),
            "the mark is not part of the body"
        );
    }

    #[test]
    fn shift_jis_and_euc_jp_are_decoded() {
        assert_eq!(decode_text(KABUSIKI_SJIS), Ok("会社".to_string()));
        assert_eq!(decode_text(KABUSIKI_EUC), Ok("会社".to_string()));
    }

    #[test]
    fn utf16_with_a_mark_is_decoded() {
        // 会 U+4F1A 社 U+793E, little endian after FF FE, big endian after FE FF.
        assert_eq!(
            decode_text(b"\xFF\xFE\x1A\x4F\x3E\x79"),
            Ok("会社".to_string())
        );
        assert_eq!(
            decode_text(b"\xFE\xFF\x4F\x1A\x79\x3E"),
            Ok("会社".to_string())
        );
    }

    #[test]
    fn a_utf32_mark_is_refused_rather_than_read_as_utf16() {
        assert_eq!(
            decode_text(b"\xFF\xFE\x00\x00\x1A\x4F\x00\x00"),
            Err(TextRefusal::NotUtf8)
        );
    }

    #[test]
    fn binary_bytes_never_become_a_body() {
        // A PNG signature and a PDF opening: both carry NUL or invalid bytes and
        // must not be guessed into text.
        assert_eq!(
            decode_text(b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR"),
            Err(TextRefusal::Binary)
        );
        let noise: Vec<u8> = (0u8..=255).cycle().take(512).collect();
        assert!(
            matches!(
                decode_text(&noise),
                Err(TextRefusal::NotUtf8) | Err(TextRefusal::Binary)
            ),
            "arbitrary bytes are refused, never decoded into a body"
        );
    }

    #[test]
    fn a_western_single_byte_guess_is_refused() {
        // Valid Latin-1 that is not UTF-8: the detector would pick windows-1252 and
        // decode any bytes at all, which is why only the Japanese pair is allowed.
        let latin1 = b"caf\xE9 cr\xE8me br\xFBl\xE9e et beaucoup de texte ordinaire";
        assert!(matches!(
            decode_text(latin1),
            Err(TextRefusal::NotUtf8) | Err(TextRefusal::Binary)
        ));
    }

    #[test]
    fn control_characters_make_a_body_binary() {
        let mut text = String::new();
        for _ in 0..20 {
            text.push('\u{1}');
        }
        text.push_str("note");
        assert_eq!(reject_binary(&text), Err(TextRefusal::Binary));
        assert_eq!(reject_binary("note\n\ttext\r\n"), Ok(()));
    }
}
