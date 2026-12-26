pub use crate::eol_scan::{EolStats, detect_structural_eol, rewrite_structural_eol};

use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use dotrs::System::Console;
use dotrs::System::IO::{Directory, File, IoErrorKind, Path, Read, Write};
use dotrs::System::Text::Encoding;

use crate::domain::{
    DataFormat, DetectedEol, DocEolPolicy, FormatDefaults, InEncodingSpec, InputSource,
    OutEncodingSpec, OutputTarget, ResolvedEncoding, SampleQuota, TextSampleError, ValueEolPolicy,
    parse_encoding_label,
};
use crate::eol_scan::EolTracker;

/// 上限クォータを監視しながらファイルまたは標準入力からバイト列を読み込みます。
pub fn read_input_bytes(source: &InputSource) -> Result<Vec<u8>, TextSampleError> {
    match source {
        InputSource::Stdin => {
            let mut stdin = Console::stdin();
            read_reader_bounded(&mut stdin, SampleQuota::MAX_INPUT_BYTES)
        }
        InputSource::File(path) => {
            let mut file = File::open(path).map_err(|e| {
                TextSampleError::IoError(format!("ファイルを開けません ({path}): {e}"))
            })?;
            if let Ok(len) = file.len()
                && len > SampleQuota::MAX_INPUT_BYTES as u64
            {
                return Err(TextSampleError::QuotaExceeded(format!(
                    "入力ファイルサイズが上限 ({} バイト) を超えています: {len}",
                    SampleQuota::MAX_INPUT_BYTES
                )));
            }
            read_reader_bounded(&mut file, SampleQuota::MAX_INPUT_BYTES)
        }
    }
}

fn read_reader_bounded(
    reader: &mut dyn Read,
    max_bytes: usize,
) -> Result<Vec<u8>, TextSampleError> {
    let mut out: Vec<u8> = Vec::new();
    let mut chunk = vec![0u8; SampleQuota::READ_CHUNK_BYTES];
    loop {
        let n = match reader.read(&mut chunk) {
            Ok(n) => n,
            Err(err) if err.kind() == IoErrorKind::Interrupted => continue,
            Err(err) => {
                return Err(TextSampleError::IoError(format!(
                    "入力データの読み取りに失敗しました: {err}"
                )));
            }
        };
        if n == 0 {
            break;
        }
        let next_len = out.len().checked_add(n).ok_or_else(|| {
            TextSampleError::QuotaExceeded(String::from("入力バイト数が表現上限を超えました"))
        })?;
        if next_len > max_bytes {
            return Err(TextSampleError::QuotaExceeded(format!(
                "入力サイズが上限 ({max_bytes} バイト) を超えました"
            )));
        }
        let slice = chunk.get(..n).ok_or_else(|| {
            TextSampleError::IoError(String::from("読み取り長がバッファ長を超えました"))
        })?;
        out.extend_from_slice(slice);
    }
    Ok(out)
}

/// バイト列を文字コード判別・厳密デコードして `(テキスト, 解決済み文字コード)` を返します。
pub fn decode_bytes(
    raw: &[u8],
    spec: InEncodingSpec,
    is_xml: bool,
) -> Result<(String, ResolvedEncoding), TextSampleError> {
    match spec {
        InEncodingSpec::Explicit(resolved) => {
            let bom_detected = detect_leading_bom(raw).is_some_and(|b| {
                b.encoding == resolved.encoding
                    || (matches!(resolved.encoding, Encoding::Utf8Bom)
                        && matches!(b.encoding, Encoding::Utf8))
            });
            let effective = if matches!(resolved.encoding, Encoding::Utf8Bom) {
                ResolvedEncoding::new(Encoding::Utf8Bom, true)
            } else {
                ResolvedEncoding::new(resolved.encoding, resolved.has_bom || bom_detected)
            };
            let body = strip_matching_bom(raw, effective);
            let text = effective.encoding.decode(body).map_err(|e| {
                TextSampleError::EncodingError(format!(
                    "デコード失敗 ({}): {e}",
                    effective.display_name()
                ))
            })?;
            Ok((text, effective))
        }
        InEncodingSpec::Auto => {
            if let Some(bom_enc) = detect_leading_bom(raw) {
                let body = strip_matching_bom(raw, bom_enc);
                let text = bom_enc.encoding.decode(body).map_err(|e| {
                    TextSampleError::EncodingError(format!(
                        "BOM 判別後のデコード失敗 ({}): {e}",
                        bom_enc.display_name()
                    ))
                })?;
                return Ok((text, bom_enc));
            }
            if is_xml && let Some(sig_enc) = detect_xml_no_bom_encoding(raw) {
                let text = sig_enc.encoding.decode(raw).map_err(|e| {
                    TextSampleError::EncodingError(format!(
                        "XML 文字コード判別後のデコード失敗 ({}): {e}",
                        sig_enc.display_name()
                    ))
                })?;
                return Ok((text, sig_enc));
            }
            let enc = ResolvedEncoding::utf8();
            let text = enc
                .encoding
                .decode(raw)
                .map_err(|e| TextSampleError::EncodingError(format!("UTF-8 デコード失敗: {e}")))?;
            Ok((text, enc))
        }
    }
}

fn detect_leading_bom(raw: &[u8]) -> Option<ResolvedEncoding> {
    if raw.starts_with(FormatDefaults::BOM_UTF32_LE) {
        Some(ResolvedEncoding::new(Encoding::Utf32Le, true))
    } else if raw.starts_with(FormatDefaults::BOM_UTF32_BE) {
        Some(ResolvedEncoding::new(Encoding::Utf32Be, true))
    } else if raw.starts_with(FormatDefaults::BOM_UTF8) {
        Some(ResolvedEncoding::new(Encoding::Utf8Bom, true))
    } else if raw.starts_with(FormatDefaults::BOM_UTF16_LE) {
        Some(ResolvedEncoding::new(Encoding::Utf16Le, true))
    } else if raw.starts_with(FormatDefaults::BOM_UTF16_BE) {
        Some(ResolvedEncoding::new(Encoding::Utf16Be, true))
    } else {
        None
    }
}

fn strip_matching_bom(raw: &[u8], resolved: ResolvedEncoding) -> &[u8] {
    let bom = match resolved.encoding {
        Encoding::Utf8Bom => FormatDefaults::BOM_UTF8,
        Encoding::Utf8 if resolved.has_bom => FormatDefaults::BOM_UTF8,
        Encoding::Utf16Le if resolved.has_bom => FormatDefaults::BOM_UTF16_LE,
        Encoding::Utf16Be if resolved.has_bom => FormatDefaults::BOM_UTF16_BE,
        Encoding::Utf32Le if resolved.has_bom => FormatDefaults::BOM_UTF32_LE,
        Encoding::Utf32Be if resolved.has_bom => FormatDefaults::BOM_UTF32_BE,
        _ => return raw,
    };
    raw.strip_prefix(bom).unwrap_or(raw)
}

fn detect_xml_no_bom_encoding(raw: &[u8]) -> Option<ResolvedEncoding> {
    if raw.starts_with(FormatDefaults::XML_UTF16_LE_SIG) {
        return Some(ResolvedEncoding::new(Encoding::Utf16Le, false));
    }
    if raw.starts_with(FormatDefaults::XML_UTF16_BE_SIG) {
        return Some(ResolvedEncoding::new(Encoding::Utf16Be, false));
    }
    if !raw.starts_with(FormatDefaults::XML_DECL_PREFIX) {
        return None;
    }
    let header_limit = raw.len().min(256);
    let head = raw.get(..header_limit)?;
    let ascii_head: String = head
        .iter()
        .take_while(|&&b| b < 0x80)
        .map(|&b| b as char)
        .collect();
    let decl_body = ascii_head.split(FormatDefaults::XML_DECL_END).next()?;
    let label = extract_xml_decl_encoding(decl_body)?;
    parse_encoding_label(&label)
}

fn extract_xml_decl_encoding(decl: &str) -> Option<String> {
    let key_pos = decl.find("encoding")?;
    let after_key = decl.get(key_pos.saturating_add("encoding".len())..)?;
    let after_ws = after_key.trim_start_matches([' ', '\t', '\r', '\n']);
    let after_eq = after_ws.strip_prefix('=')?;
    let after_eq_ws = after_eq.trim_start_matches([' ', '\t', '\r', '\n']);
    let mut chars = after_eq_ws.chars();
    let quote = chars.next()?;
    if !matches!(quote, '"' | '\'') {
        return None;
    }
    let rest: String = chars.collect();
    let (value, _) = rest.split_once(quote)?;
    if value.is_empty() {
        None
    } else {
        Some(String::from(value))
    }
}

/// テキストを文字コード変換して出力先（標準出力・ファイル・原子的上書き）へ書き込みます。
pub fn encode_and_write(
    text: &str,
    in_resolved: ResolvedEncoding,
    out_spec: OutEncodingSpec,
    target: &OutputTarget,
) -> Result<(), TextSampleError> {
    let effective = out_spec.resolve(in_resolved);
    let bytes = encode_text(text, effective)?;
    write_output_bytes(&bytes, target)
}

/// テキストを解決済み文字コード（BOM 付与含む）へ厳密エンコードします。
pub fn encode_text(text: &str, effective: ResolvedEncoding) -> Result<Vec<u8>, TextSampleError> {
    match effective.encoding {
        Encoding::Utf8Bom => effective
            .encoding
            .encode(text)
            .map_err(|e| TextSampleError::EncodingError(format!("UTF-8 BOM エンコード失敗: {e}"))),
        Encoding::Utf8 if effective.has_bom => Encoding::Utf8Bom
            .encode(text)
            .map_err(|e| TextSampleError::EncodingError(format!("UTF-8 BOM エンコード失敗: {e}"))),
        other => {
            let encoded = other.encode(text).map_err(|e| {
                TextSampleError::EncodingError(format!(
                    "エンコード失敗 ({}): {e}",
                    effective.display_name()
                ))
            })?;
            if effective.has_bom && !other.bom_bytes().is_empty() {
                let bom = other.bom_bytes();
                let mut combined = Vec::with_capacity(bom.len().saturating_add(encoded.len()));
                combined.extend_from_slice(bom);
                combined.extend_from_slice(&encoded);
                Ok(combined)
            } else {
                Ok(encoded)
            }
        }
    }
}

/// 生バイト列を出力先（標準出力・ファイル・原子的上書き）へ書き込みます。
pub fn write_output_bytes(bytes: &[u8], target: &OutputTarget) -> Result<(), TextSampleError> {
    match target {
        OutputTarget::Stdout => {
            let mut stdout = Console::stdout();
            stdout.write_all(bytes).map_err(|e| {
                TextSampleError::IoError(format!("標準出力への書き込みに失敗しました: {e}"))
            })?;
            stdout.flush().map_err(|e| {
                TextSampleError::IoError(format!("標準出力のフラッシュに失敗しました: {e}"))
            })?;
            Ok(())
        }
        OutputTarget::File(path) => {
            ensure_parent_dir(path)?;
            File::write_all_bytes(path, bytes).map_err(|e| {
                TextSampleError::IoError(format!("ファイル書き込み失敗 ({path}): {e}"))
            })
        }
        OutputTarget::InPlace(path) => File::write_atomic(path, bytes).map_err(|e| {
            TextSampleError::IoError(format!("ファイルの上書き保存失敗 ({path}): {e}"))
        }),
    }
}

fn ensure_parent_dir(path: &str) -> Result<(), TextSampleError> {
    if let Some(parent) = Path::new(path).parent()
        && !parent.as_str().is_empty()
    {
        Directory::create_all(parent).map_err(|e| {
            TextSampleError::IoError(format!(
                "出力ディレクトリ作成失敗 ({}): {e}",
                parent.as_str()
            ))
        })?;
    }
    Ok(())
}

/// XML 宣言の `encoding="..."` 属性値を出力文字コード名へ整合させます。
pub fn rewrite_xml_decl_encoding(xml: &str, encoding_name: &str) -> String {
    if !xml.starts_with("<?xml") {
        return String::from(xml);
    }
    let Some(end_idx) = xml.find("?>") else {
        return String::from(xml);
    };
    let Some(head) = xml.get(..end_idx) else {
        return String::from(xml);
    };
    let Some(tail) = xml.get(end_idx..) else {
        return String::from(xml);
    };
    let Some(enc_pos) = head.find("encoding") else {
        return String::from(xml);
    };
    let Some(after_enc) = head.get(enc_pos.saturating_add("encoding".len())..) else {
        return String::from(xml);
    };
    let after_ws = after_enc.trim_start_matches([' ', '\t', '\r', '\n']);
    let Some(after_eq) = after_ws.strip_prefix('=') else {
        return String::from(xml);
    };
    let after_eq_ws = after_eq.trim_start_matches([' ', '\t', '\r', '\n']);
    let Some(quote) = after_eq_ws.chars().next() else {
        return String::from(xml);
    };
    if !matches!(quote, '"' | '\'') {
        return String::from(xml);
    }
    let val_offset = head
        .len()
        .saturating_sub(after_eq_ws.len())
        .saturating_add(1);
    let Some(after_val_start) = head.get(val_offset..) else {
        return String::from(xml);
    };
    let Some(close_rel) = after_val_start.find(quote) else {
        return String::from(xml);
    };
    let prefix = head.get(..val_offset).unwrap_or("");
    let suffix = after_val_start.get(close_rel..).unwrap_or("");
    format!("{prefix}{encoding_name}{suffix}{tail}")
}

/// プレーンテキスト全体の改行コードを検出します。
pub fn detect_plain_eol(text: &str) -> EolStats {
    let mut tracker = EolTracker::new();
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\r' {
            if chars.peek() == Some(&'\n') {
                let _ = chars.next();
                tracker.record(DetectedEol::Crlf);
            } else {
                tracker.record(DetectedEol::Cr);
            }
        } else if ch == '\n' {
            tracker.record(DetectedEol::Lf);
        }
    }
    tracker.finish()
}

/// プレーンテキスト全体の改行コードを指定ポリシーで変換します。
pub fn rewrite_plain_eol(text: &str, policy: DocEolPolicy) -> String {
    let target = match policy {
        DocEolPolicy::Preserve => return String::from(text),
        DocEolPolicy::Lf => "\n",
        DocEolPolicy::Crlf => "\r\n",
    };
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\r' {
            if chars.peek() == Some(&'\n') {
                let _ = chars.next();
            }
            out.push_str(target);
        } else if ch == '\n' {
            out.push_str(target);
        } else {
            out.push(ch);
        }
    }
    out
}

/// `DocEolPolicy` が `Lf`/`Crlf` のときのみ構造改行を置換します。
pub fn apply_doc_eol_to_structured(text: &str, format: DataFormat, policy: DocEolPolicy) -> String {
    match policy {
        DocEolPolicy::Preserve => String::from(text),
        DocEolPolicy::Lf => rewrite_structural_eol(text, format, "\n"),
        DocEolPolicy::Crlf => rewrite_structural_eol(text, format, "\r\n"),
    }
}

/// CSV テキストに対し、クォート外の構造改行とクォート内の値改行を独立に変換します。
pub fn normalize_csv_two_axes(
    text: &str,
    doc_policy: DocEolPolicy,
    value_policy: ValueEolPolicy,
) -> String {
    let doc_target = match doc_policy {
        DocEolPolicy::Preserve => None,
        DocEolPolicy::Lf => Some("\n"),
        DocEolPolicy::Crlf => Some("\r\n"),
    };
    let val_target = match value_policy {
        ValueEolPolicy::Preserve => None,
        ValueEolPolicy::Lf => Some("\n"),
        ValueEolPolicy::Crlf => Some("\r\n"),
    };
    let mut out = String::with_capacity(text.len());
    let mut in_quotes = false;
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '"' {
            out.push('"');
            if in_quotes && chars.peek() == Some(&'"') {
                out.push('"');
                let _ = chars.next();
            } else {
                in_quotes = !in_quotes;
            }
        } else if ch == '\r' {
            let is_crlf = if chars.peek() == Some(&'\n') {
                let _ = chars.next();
                true
            } else {
                false
            };
            let target = if in_quotes { val_target } else { doc_target };
            match target {
                Some(t) => out.push_str(t),
                None => out.push_str(if is_crlf { "\r\n" } else { "\r" }),
            }
        } else if ch == '\n' {
            let target = if in_quotes { val_target } else { doc_target };
            out.push_str(target.unwrap_or("\n"));
        } else {
            out.push(ch);
        }
    }
    out
}

/// JSON / NDJSON の文字列リテラル内エスケープ改行（`\r\n` / `\n` / `\r`）のみを変換します。
pub fn rewrite_json_value_escapes(text: &str, value_policy: ValueEolPolicy) -> String {
    let target = match value_policy {
        ValueEolPolicy::Preserve => return String::from(text),
        ValueEolPolicy::Lf => "\\n",
        ValueEolPolicy::Crlf => "\\r\\n",
    };
    let mut out = String::with_capacity(text.len());
    let mut in_str = false;
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        if !in_str {
            if ch == '"' {
                in_str = true;
            }
            out.push(ch);
            continue;
        }
        if ch == '"' {
            in_str = false;
            out.push('"');
            continue;
        }
        if ch != '\\' {
            out.push(ch);
            continue;
        }
        let Some(esc) = chars.next() else {
            out.push('\\');
            break;
        };
        if esc == 'r' {
            let mut look = chars.clone();
            if look.next() == Some('\\') && look.next() == Some('n') {
                let _ = chars.next();
                let _ = chars.next();
            }
            out.push_str(target);
        } else if esc == 'n' {
            out.push_str(target);
        } else {
            out.push('\\');
            out.push(esc);
        }
    }
    out
}
