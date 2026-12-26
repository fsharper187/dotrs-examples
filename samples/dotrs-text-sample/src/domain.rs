pub use crate::domain_path::{
    DotPath, GetOutFormat, InputSource, NullPolicy, OutputTarget, PathSegment, RegexOutFormat,
    TextSampleError, ValueTypeHint, XPathMode,
};

use alloc::format;
use alloc::string::String;
use dotrs::System::Text::{Encoding, KeyValueFormat};

/// プロセス終了コード定義
pub struct ExitCode;

impl ExitCode {
    pub const SUCCESS: i32 = 0;
    pub const ERROR: i32 = 1;
    pub const NO_MATCH: i32 = 2;
}

/// 入力サイズ・ネスト深さ・一致件数などの安全クォータ定数
pub struct SampleQuota;

impl SampleQuota {
    pub const MAX_INPUT_BYTES: usize = 16_777_216;
    pub const MAX_NESTING_DEPTH: usize = 64;
    pub const MAX_REGEX_MATCHES: usize = 100_000;
    pub const MAX_ARRAY_INDEX: usize = 65_536;
    pub const READ_CHUNK_BYTES: usize = 4_096;
}

/// フォーマット変換の既定定数
pub struct FormatDefaults;

impl FormatDefaults {
    pub const DEFAULT_XML_ROOT: &'static str = "root";
    pub const DEFAULT_ROOT_KEY: &'static str = "items";
    pub const XML_ATTR_PREFIX: char = '@';
    pub const XML_TEXT_KEY: &'static str = "#text";
    pub const JSON_INDENT_SPACES: usize = 2;
    pub const YAML_INDENT_SPACES: usize = 2;
    pub const DECIMAL_RADIX: u32 = 10;
    pub const MAX_ENCODE_LABEL_LEN: usize = 32;
    pub const BOM_UTF8: &'static [u8] = &[0xEF, 0xBB, 0xBF];
    pub const BOM_UTF16_LE: &'static [u8] = &[0xFF, 0xFE];
    pub const BOM_UTF16_BE: &'static [u8] = &[0xFE, 0xFF];
    pub const BOM_UTF32_LE: &'static [u8] = &[0xFF, 0xFE, 0x00, 0x00];
    pub const BOM_UTF32_BE: &'static [u8] = &[0x00, 0x00, 0xFE, 0xFF];
    pub const XML_UTF16_LE_SIG: &'static [u8] = &[0x3C, 0x00, 0x3F, 0x00];
    pub const XML_UTF16_BE_SIG: &'static [u8] = &[0x00, 0x3C, 0x00, 0x3F];
    pub const XML_DECL_PREFIX: &'static [u8] = b"<?xml";
    pub const XML_DECL_END: &'static str = "?>";
}

/// サポートする 6 系統（NDJSON 含む 7 種）の構造化フォーマット
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DataFormat {
    Toml,
    Yaml,
    Json,
    Ndjson,
    Xml,
    Csv,
    KeyValue,
}

impl DataFormat {
    /// `--from` / `--to` / `--format` のラベル文字列を解析します（`"auto"` は `Ok(None)`）。
    pub fn parse_label(label: &str) -> Result<Option<Self>, TextSampleError> {
        let lower = label.to_ascii_lowercase();
        match lower.as_str() {
            "auto" => Ok(None),
            "toml" => Ok(Some(Self::Toml)),
            "yaml" | "yml" => Ok(Some(Self::Yaml)),
            "json" => Ok(Some(Self::Json)),
            "ndjson" | "jsonl" => Ok(Some(Self::Ndjson)),
            "xml" => Ok(Some(Self::Xml)),
            "csv" => Ok(Some(Self::Csv)),
            "kv" | "keyvalue" | "ini" | "env" | "dotenv" | "properties" => Ok(Some(Self::KeyValue)),
            _ => Err(TextSampleError::UnsupportedFormat(format!(
                "未対応のフォーマットです: {label}"
            ))),
        }
    }

    /// ファイルパス拡張子（ASCII 大小文字無視）からフォーマットを判別します。
    pub fn from_path_extension(path: &str) -> Option<Self> {
        let ext = extract_extension_lower(path)?;
        match ext.as_str() {
            "toml" => Some(Self::Toml),
            "yaml" | "yml" => Some(Self::Yaml),
            "json" => Some(Self::Json),
            "ndjson" | "jsonl" => Some(Self::Ndjson),
            "xml" | "csproj" | "props" | "targets" | "config" | "svg" | "xhtml" => Some(Self::Xml),
            "csv" => Some(Self::Csv),
            "kv" | "env" | "ini" | "properties" => Some(Self::KeyValue),
            _ => None,
        }
    }

    /// 診断出力用の標準識別名を返します。
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Toml => "toml",
            Self::Yaml => "yaml",
            Self::Json => "json",
            Self::Ndjson => "ndjson",
            Self::Xml => "xml",
            Self::Csv => "csv",
            Self::KeyValue => "kv",
        }
    }
}

/// KeyValue 形式のサブ方言をファイル拡張子または本文から決定します。
pub fn detect_kv_format(path_hint: Option<&str>, text: &str) -> KeyValueFormat {
    if let Some(path) = path_hint
        && let Some(ext) = extract_extension_lower(path)
    {
        match ext.as_str() {
            "ini" => return KeyValueFormat::Ini,
            "env" => return KeyValueFormat::DotEnv,
            "properties" | "kv" => {
                if looks_like_ini(text) {
                    return KeyValueFormat::Ini;
                }
                return KeyValueFormat::Properties;
            }
            _ => {}
        }
    }
    if looks_like_ini(text) {
        KeyValueFormat::Ini
    } else {
        KeyValueFormat::Properties
    }
}

fn looks_like_ini(text: &str) -> bool {
    let body = text.strip_prefix('\u{FEFF}').unwrap_or(text);
    for line in body.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with(';') {
            continue;
        }
        return trimmed.starts_with('[') && trimmed.contains(']');
    }
    false
}

/// `normalize` 対象のフォーマット（構造化 6 形式＋プレーンテキスト）
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NormalizeTargetFormat {
    Structured(DataFormat),
    PlainText,
}

impl NormalizeTargetFormat {
    /// `--format` ラベルを解析します（`"auto"` は `Ok(None)`）。
    pub fn parse_label(label: &str) -> Result<Option<Self>, TextSampleError> {
        let lower = label.to_ascii_lowercase();
        match lower.as_str() {
            "auto" => Ok(None),
            "text" | "plain" | "txt" => Ok(Some(Self::PlainText)),
            _ => DataFormat::parse_label(label).map(|opt| opt.map(Self::Structured)),
        }
    }

    /// 拡張子から `normalize` 対象フォーマットを判別します。
    pub fn from_path_extension(path: &str) -> Option<Self> {
        if let Some(fmt) = DataFormat::from_path_extension(path) {
            return Some(Self::Structured(fmt));
        }
        extract_extension_lower(path).map(|_| Self::PlainText)
    }
}

/// 構造改行ポリシー（`--eol`、既定値は `Preserve`）
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DocEolPolicy {
    #[default]
    Preserve,
    Lf,
    Crlf,
}

impl DocEolPolicy {
    pub fn parse_label(label: &str) -> Result<Self, TextSampleError> {
        match label.to_ascii_lowercase().as_str() {
            "preserve" => Ok(Self::Preserve),
            "lf" => Ok(Self::Lf),
            "crlf" => Ok(Self::Crlf),
            _ => Err(TextSampleError::InvalidArgument(format!(
                "不正な --eol 指定です (preserve|lf|crlf): {label}"
            ))),
        }
    }

    /// 出力時の構造改行文字列を解決します（`Preserve` 時は入力検出改行を継承）。
    pub const fn resolve_str(self, detected: DetectedEol) -> &'static str {
        match self {
            Self::Preserve => detected.as_str(),
            Self::Lf => "\n",
            Self::Crlf => "\r\n",
        }
    }
}

/// 文字列スカラー値内部の改行ポリシー（`--value-eol`、既定値は `Preserve`）
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ValueEolPolicy {
    #[default]
    Preserve,
    Lf,
    Crlf,
}

impl ValueEolPolicy {
    pub fn parse_label(label: &str) -> Result<Self, TextSampleError> {
        match label.to_ascii_lowercase().as_str() {
            "preserve" => Ok(Self::Preserve),
            "lf" => Ok(Self::Lf),
            "crlf" => Ok(Self::Crlf),
            _ => Err(TextSampleError::InvalidArgument(format!(
                "不正な --value-eol 指定です (preserve|lf|crlf): {label}"
            ))),
        }
    }

    /// 文字列値内部の改行をポリシーに従って変換します（`Preserve` 時は無変換）。
    pub fn apply_to_string(self, input: &str) -> String {
        match self {
            Self::Preserve => String::from(input),
            Self::Lf => normalize_value_eol(input, "\n"),
            Self::Crlf => normalize_value_eol(input, "\r\n"),
        }
    }
}

fn normalize_value_eol(input: &str, target: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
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

/// 入力から検出された主要な構造改行（先頭に出現したもの。未出現時は LF）
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DetectedEol {
    #[default]
    Lf,
    Crlf,
    Cr,
}

impl DetectedEol {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Lf => "\n",
            Self::Crlf => "\r\n",
            Self::Cr => "\r",
        }
    }
}

/// `validate` 診断出力用の構造改行種別
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StructuralEolKind {
    #[default]
    None,
    Lf,
    Crlf,
    Cr,
    Mixed,
}

impl StructuralEolKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Lf => "lf",
            Self::Crlf => "crlf",
            Self::Cr => "cr",
            Self::Mixed => "mixed",
        }
    }
}

/// 解決済みの文字エンコーディングと BOM 有無
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ResolvedEncoding {
    pub encoding: Encoding,
    pub has_bom: bool,
}

impl ResolvedEncoding {
    pub const fn utf8() -> Self {
        Self {
            encoding: Encoding::Utf8,
            has_bom: false,
        }
    }

    pub const fn new(encoding: Encoding, has_bom: bool) -> Self {
        Self { encoding, has_bom }
    }

    /// 診断・ヘルプ表示用のエンコーディング名を返します。
    pub const fn display_name(self) -> &'static str {
        if matches!(self.encoding, Encoding::Utf8) && self.has_bom {
            "utf-8-bom"
        } else {
            self.encoding.name()
        }
    }

    /// XML 宣言の `encoding="..."` 属性に出力する標準名を返します。
    pub const fn xml_header_name(self) -> &'static str {
        match self.encoding {
            Encoding::Utf8 | Encoding::Utf8Bom => "UTF-8",
            Encoding::Utf16Le | Encoding::Utf16Be => "UTF-16",
            Encoding::Utf32Le | Encoding::Utf32Be => "UTF-32",
            Encoding::Ascii => "US-ASCII",
            Encoding::Latin1 => "ISO-8859-1",
            Encoding::ShiftJis => "Shift_JIS",
            Encoding::EucJp => "EUC-JP",
            Encoding::Iso2022Jp => "ISO-2022-JP",
            Encoding::Cp930 => "IBM930",
            Encoding::Cp939 => "IBM939",
        }
    }
}

/// エンコーディングラベル文字列を解決します（13 種＋主要別名）。
pub fn parse_encoding_label(label: &str) -> Option<ResolvedEncoding> {
    let trimmed = label.trim_matches(|c: char| c.is_ascii_whitespace());
    if trimmed.is_empty() || trimmed.len() > FormatDefaults::MAX_ENCODE_LABEL_LEN {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    match lower.as_str() {
        "windows-1252" | "cp1252" => return Some(ResolvedEncoding::new(Encoding::Latin1, false)),
        "utf-16le-bom" | "utf16le-bom" => {
            return Some(ResolvedEncoding::new(Encoding::Utf16Le, true));
        }
        "utf-16be-bom" | "utf16be-bom" => {
            return Some(ResolvedEncoding::new(Encoding::Utf16Be, true));
        }
        "utf-32le-bom" | "utf32le-bom" => {
            return Some(ResolvedEncoding::new(Encoding::Utf32Le, true));
        }
        "utf-32be-bom" | "utf32be-bom" => {
            return Some(ResolvedEncoding::new(Encoding::Utf32Be, true));
        }
        _ => {}
    }
    let enc = Encoding::from_name(trimmed)?;
    let has_bom = matches!(enc, Encoding::Utf8Bom);
    Some(ResolvedEncoding::new(enc, has_bom))
}

/// 入力エンコーディング指定（`--in-encoding`、既定値 `Auto`）
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum InEncodingSpec {
    #[default]
    Auto,
    Explicit(ResolvedEncoding),
}

impl InEncodingSpec {
    pub fn parse_label(label: &str) -> Result<Self, TextSampleError> {
        if label.eq_ignore_ascii_case("auto") {
            return Ok(Self::Auto);
        }
        parse_encoding_label(label)
            .map(Self::Explicit)
            .ok_or_else(|| {
                TextSampleError::EncodingError(format!("未対応の入力文字コードです: {label}"))
            })
    }
}

/// 出力エンコーディング指定（`--out-encoding`、既定値 `Preserve`）
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OutEncodingSpec {
    #[default]
    Preserve,
    Explicit(ResolvedEncoding),
}

impl OutEncodingSpec {
    pub fn parse_label(label: &str) -> Result<Self, TextSampleError> {
        if label.eq_ignore_ascii_case("preserve") {
            return Ok(Self::Preserve);
        }
        parse_encoding_label(label)
            .map(Self::Explicit)
            .ok_or_else(|| {
                TextSampleError::EncodingError(format!("未対応の出力文字コードです: {label}"))
            })
    }

    pub const fn resolve(self, input_enc: ResolvedEncoding) -> ResolvedEncoding {
        match self {
            Self::Preserve => input_enc,
            Self::Explicit(explicit) => explicit,
        }
    }
}

/// ファイルパスから ASCII 小文字の拡張子（ドットなし）を抽出します。
pub fn extract_extension_lower(path: &str) -> Option<String> {
    let file_part = path.rsplit(['/', '\\']).next().unwrap_or(path);
    let (stem, ext) = file_part.rsplit_once('.')?;
    if ext.is_empty() {
        return None;
    }
    if stem.is_empty() && ext.eq_ignore_ascii_case("env") {
        return Some(String::from("env"));
    }
    Some(ext.to_ascii_lowercase())
}
