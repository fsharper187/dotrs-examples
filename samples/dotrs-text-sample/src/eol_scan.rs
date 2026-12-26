use alloc::string::String;

use crate::domain::{DataFormat, DetectedEol, StructuralEolKind};

/// 構造改行の検出結果（主要改行・全出現種別）
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EolStats {
    pub detected: DetectedEol,
    pub kind: StructuralEolKind,
}

/// 構造化フォーマットに応じたトークン境界認識で構造改行を検出します。
pub fn detect_structural_eol(text: &str, format: DataFormat) -> EolStats {
    let mut tracker = EolTracker::new();
    let _ = transform_structural_eol(text, format, None, &mut tracker);
    tracker.finish()
}

/// 構造化フォーマットに応じたトークン境界認識で構造改行のみを置換します（値内部改行は保護）。
pub fn rewrite_structural_eol(text: &str, format: DataFormat, target: &str) -> String {
    let mut tracker = EolTracker::new();
    transform_structural_eol(text, format, Some(target), &mut tracker)
}

pub(crate) struct EolTracker {
    first: Option<DetectedEol>,
    saw_lf: bool,
    saw_crlf: bool,
    saw_cr: bool,
}

impl EolTracker {
    pub(crate) const fn new() -> Self {
        Self {
            first: None,
            saw_lf: false,
            saw_crlf: false,
            saw_cr: false,
        }
    }

    pub(crate) fn record(&mut self, eol: DetectedEol) {
        if self.first.is_none() {
            self.first = Some(eol);
        }
        match eol {
            DetectedEol::Lf => self.saw_lf = true,
            DetectedEol::Crlf => self.saw_crlf = true,
            DetectedEol::Cr => self.saw_cr = true,
        }
    }

    pub(crate) const fn finish(self) -> EolStats {
        let count = (self.saw_lf as u8) + (self.saw_crlf as u8) + (self.saw_cr as u8);
        let kind = match count {
            0 => StructuralEolKind::None,
            1 => {
                if self.saw_crlf {
                    StructuralEolKind::Crlf
                } else if self.saw_lf {
                    StructuralEolKind::Lf
                } else {
                    StructuralEolKind::Cr
                }
            }
            _ => StructuralEolKind::Mixed,
        };
        let detected = match self.first {
            Some(d) => d,
            None => DetectedEol::Lf,
        };
        EolStats { detected, kind }
    }
}

fn transform_structural_eol(
    text: &str,
    format: DataFormat,
    replace_with: Option<&str>,
    tracker: &mut EolTracker,
) -> String {
    match format {
        DataFormat::Csv => scan_csv_eol(text, replace_with, tracker),
        DataFormat::Json | DataFormat::Ndjson => scan_json_eol(text, replace_with, tracker),
        DataFormat::Toml => scan_toml_eol(text, replace_with, tracker),
        DataFormat::Yaml => scan_yaml_eol(text, replace_with, tracker),
        DataFormat::Xml => scan_xml_eol(text, replace_with, tracker),
        DataFormat::KeyValue => scan_plain_with_tracker(text, replace_with, tracker),
    }
}

fn emit_eol(
    out: &mut String,
    eol: DetectedEol,
    replace_with: Option<&str>,
    tracker: &mut EolTracker,
) {
    tracker.record(eol);
    if let Some(target) = replace_with {
        out.push_str(target);
    } else {
        out.push_str(eol.as_str());
    }
}

fn scan_plain_with_tracker(
    text: &str,
    replace_with: Option<&str>,
    tracker: &mut EolTracker,
) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\r' {
            if chars.peek() == Some(&'\n') {
                let _ = chars.next();
                emit_eol(&mut out, DetectedEol::Crlf, replace_with, tracker);
            } else {
                emit_eol(&mut out, DetectedEol::Cr, replace_with, tracker);
            }
        } else if ch == '\n' {
            emit_eol(&mut out, DetectedEol::Lf, replace_with, tracker);
        } else {
            out.push(ch);
        }
    }
    out
}

fn scan_csv_eol(text: &str, replace_with: Option<&str>, tracker: &mut EolTracker) -> String {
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
        } else if !in_quotes && ch == '\r' {
            if chars.peek() == Some(&'\n') {
                let _ = chars.next();
                emit_eol(&mut out, DetectedEol::Crlf, replace_with, tracker);
            } else {
                emit_eol(&mut out, DetectedEol::Cr, replace_with, tracker);
            }
        } else if !in_quotes && ch == '\n' {
            emit_eol(&mut out, DetectedEol::Lf, replace_with, tracker);
        } else {
            out.push(ch);
        }
    }
    out
}

fn scan_json_eol(text: &str, replace_with: Option<&str>, tracker: &mut EolTracker) -> String {
    let mut out = String::with_capacity(text.len());
    let mut in_str = false;
    let mut escaped = false;
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        if in_str {
            out.push(ch);
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_str = false;
            }
            continue;
        }
        if ch == '"' {
            in_str = true;
            out.push('"');
        } else if ch == '\r' {
            if chars.peek() == Some(&'\n') {
                let _ = chars.next();
                emit_eol(&mut out, DetectedEol::Crlf, replace_with, tracker);
            } else {
                emit_eol(&mut out, DetectedEol::Cr, replace_with, tracker);
            }
        } else if ch == '\n' {
            emit_eol(&mut out, DetectedEol::Lf, replace_with, tracker);
        } else {
            out.push(ch);
        }
    }
    out
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TomlScanState {
    Normal,
    Comment,
    BasicStr,
    LiteralStr,
    MultiBasicStr,
    MultiLiteralStr,
}

fn scan_toml_eol(text: &str, replace_with: Option<&str>, tracker: &mut EolTracker) -> String {
    let mut out = String::with_capacity(text.len());
    let mut state = TomlScanState::Normal;
    let mut escaped = false;
    let mut chars = text.chars().peekable();

    while let Some(ch) = chars.next() {
        match state {
            TomlScanState::Normal => {
                if ch == '#' {
                    state = TomlScanState::Comment;
                    out.push('#');
                } else if ch == '"' {
                    let mut look = chars.clone();
                    if look.next() == Some('"') && look.next() == Some('"') {
                        let _ = chars.next();
                        let _ = chars.next();
                        out.push_str("\"\"\"");
                        state = TomlScanState::MultiBasicStr;
                    } else {
                        out.push('"');
                        state = TomlScanState::BasicStr;
                    }
                } else if ch == '\'' {
                    let mut look = chars.clone();
                    if look.next() == Some('\'') && look.next() == Some('\'') {
                        let _ = chars.next();
                        let _ = chars.next();
                        out.push_str("'''");
                        state = TomlScanState::MultiLiteralStr;
                    } else {
                        out.push('\'');
                        state = TomlScanState::LiteralStr;
                    }
                } else if ch == '\r' {
                    if chars.peek() == Some(&'\n') {
                        let _ = chars.next();
                        emit_eol(&mut out, DetectedEol::Crlf, replace_with, tracker);
                    } else {
                        emit_eol(&mut out, DetectedEol::Cr, replace_with, tracker);
                    }
                } else if ch == '\n' {
                    emit_eol(&mut out, DetectedEol::Lf, replace_with, tracker);
                } else {
                    out.push(ch);
                }
            }
            TomlScanState::Comment => {
                if ch == '\r' {
                    if chars.peek() == Some(&'\n') {
                        let _ = chars.next();
                        emit_eol(&mut out, DetectedEol::Crlf, replace_with, tracker);
                    } else {
                        emit_eol(&mut out, DetectedEol::Cr, replace_with, tracker);
                    }
                    state = TomlScanState::Normal;
                } else if ch == '\n' {
                    emit_eol(&mut out, DetectedEol::Lf, replace_with, tracker);
                    state = TomlScanState::Normal;
                } else {
                    out.push(ch);
                }
            }
            TomlScanState::BasicStr => {
                out.push(ch);
                if escaped {
                    escaped = false;
                } else if ch == '\\' {
                    escaped = true;
                } else if ch == '"' {
                    state = TomlScanState::Normal;
                }
            }
            TomlScanState::LiteralStr => {
                out.push(ch);
                if ch == '\'' {
                    state = TomlScanState::Normal;
                }
            }
            TomlScanState::MultiBasicStr => {
                out.push(ch);
                if escaped {
                    escaped = false;
                } else if ch == '\\' {
                    escaped = true;
                } else if ch == '"' {
                    let mut look = chars.clone();
                    if look.next() == Some('"') && look.next() == Some('"') {
                        let _ = chars.next();
                        let _ = chars.next();
                        out.push_str("\"\"");
                        state = TomlScanState::Normal;
                    }
                }
            }
            TomlScanState::MultiLiteralStr => {
                out.push(ch);
                if ch == '\'' {
                    let mut look = chars.clone();
                    if look.next() == Some('\'') && look.next() == Some('\'') {
                        let _ = chars.next();
                        let _ = chars.next();
                        out.push_str("''");
                        state = TomlScanState::Normal;
                    }
                }
            }
        }
    }
    out
}

fn scan_yaml_eol(text: &str, replace_with: Option<&str>, tracker: &mut EolTracker) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    let mut in_double = false;
    let mut in_single = false;
    let mut escaped = false;
    let mut block_min_indent: Option<usize> = None;
    let mut line_buf = String::new();

    while let Some(ch) = chars.next() {
        if ch == '\r' || ch == '\n' {
            let eol = if ch == '\r' {
                if chars.peek() == Some(&'\n') {
                    let _ = chars.next();
                    DetectedEol::Crlf
                } else {
                    DetectedEol::Cr
                }
            } else {
                DetectedEol::Lf
            };
            let is_block_body = if let Some(min_indent) = block_min_indent {
                let indent = line_buf.chars().take_while(|&c| c == ' ').count();
                let is_blank = line_buf.trim().is_empty();
                is_blank || indent > min_indent
            } else {
                false
            };
            if !is_block_body {
                block_min_indent = detect_yaml_block_header_indent(&line_buf);
            }
            out.push_str(&line_buf);
            if in_double || in_single || is_block_body {
                out.push_str(eol.as_str());
            } else {
                emit_eol(&mut out, eol, replace_with, tracker);
            }
            line_buf.clear();
            continue;
        }
        if in_double {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_double = false;
            }
        } else if in_single {
            if ch == '\'' {
                if chars.peek() == Some(&'\'') {
                    line_buf.push(ch);
                    if let Some(next_q) = chars.next() {
                        line_buf.push(next_q);
                    }
                    continue;
                }
                in_single = false;
            }
        } else if block_min_indent.is_none() {
            if ch == '"' {
                in_double = true;
            } else if ch == '\'' {
                in_single = true;
            }
        }
        line_buf.push(ch);
    }
    out.push_str(&line_buf);
    out
}

fn detect_yaml_block_header_indent(line: &str) -> Option<usize> {
    let trimmed_end = line.trim_end_matches([' ', '\t']);
    let indent = line.chars().take_while(|&c| c == ' ').count();
    let content = trimmed_end.trim_start_matches(' ');
    if content.starts_with('#') {
        return None;
    }
    let val_part = if let Some((_, rhs)) = content.split_once(':') {
        rhs.trim_start_matches([' ', '\t'])
    } else if let Some(rhs) = content.strip_prefix("- ") {
        rhs.trim_start_matches([' ', '\t'])
    } else {
        return None;
    };
    let mut chars = val_part.chars();
    let first = chars.next()?;
    if !matches!(first, '|' | '>') {
        return None;
    }
    if chars.all(|c| matches!(c, '-' | '+' | '0'..='9')) {
        Some(indent)
    } else {
        None
    }
}

fn scan_xml_eol(text: &str, replace_with: Option<&str>, tracker: &mut EolTracker) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while !rest.is_empty() {
        if let Some(lt_idx) = rest.find('<') {
            let text_chunk = rest.get(..lt_idx).unwrap_or("");
            if text_chunk
                .bytes()
                .all(|b| matches!(b, b' ' | b'\t' | b'\r' | b'\n'))
            {
                out.push_str(&scan_plain_with_tracker(text_chunk, replace_with, tracker));
            } else {
                out.push_str(text_chunk);
            }
            let after_lt = rest.get(lt_idx..).unwrap_or("");
            if after_lt.starts_with("<!--") {
                if let Some(end) = after_lt.find("-->") {
                    let take = end.saturating_add(3);
                    out.push_str(after_lt.get(..take).unwrap_or(""));
                    rest = after_lt.get(take..).unwrap_or("");
                } else {
                    out.push_str(after_lt);
                    break;
                }
            } else if after_lt.starts_with("<![CDATA[") {
                if let Some(end) = after_lt.find("]]>") {
                    let take = end.saturating_add(3);
                    out.push_str(after_lt.get(..take).unwrap_or(""));
                    rest = after_lt.get(take..).unwrap_or("");
                } else {
                    out.push_str(after_lt);
                    break;
                }
            } else {
                let (tag_str, next_rest) = take_xml_tag(after_lt);
                out.push_str(&scan_xml_tag_eol(tag_str, replace_with, tracker));
                rest = next_rest;
            }
        } else {
            if rest
                .bytes()
                .all(|b| matches!(b, b' ' | b'\t' | b'\r' | b'\n'))
            {
                out.push_str(&scan_plain_with_tracker(rest, replace_with, tracker));
            } else {
                out.push_str(rest);
            }
            break;
        }
    }
    out
}

fn take_xml_tag(src: &str) -> (&str, &str) {
    let mut quote: Option<char> = None;
    for (idx, ch) in src.char_indices() {
        if let Some(q) = quote {
            if ch == q {
                quote = None;
            }
        } else if matches!(ch, '"' | '\'') {
            quote = Some(ch);
        } else if ch == '>' {
            let end = idx.saturating_add(1);
            return (src.get(..end).unwrap_or(src), src.get(end..).unwrap_or(""));
        }
    }
    (src, "")
}

fn scan_xml_tag_eol(tag: &str, replace_with: Option<&str>, tracker: &mut EolTracker) -> String {
    let mut out = String::with_capacity(tag.len());
    let mut quote: Option<char> = None;
    let mut chars = tag.chars().peekable();
    while let Some(ch) = chars.next() {
        if let Some(q) = quote {
            out.push(ch);
            if ch == q {
                quote = None;
            }
        } else if matches!(ch, '"' | '\'') {
            quote = Some(ch);
            out.push(ch);
        } else if ch == '\r' {
            if chars.peek() == Some(&'\n') {
                let _ = chars.next();
                emit_eol(&mut out, DetectedEol::Crlf, replace_with, tracker);
            } else {
                emit_eol(&mut out, DetectedEol::Cr, replace_with, tracker);
            }
        } else if ch == '\n' {
            emit_eol(&mut out, DetectedEol::Lf, replace_with, tracker);
        } else {
            out.push(ch);
        }
    }
    out
}
