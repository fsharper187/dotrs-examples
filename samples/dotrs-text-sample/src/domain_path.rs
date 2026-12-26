use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use core::fmt;

/// ドットパスを構成する単一セグメント
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PathSegment {
    Key(String),
    Index(usize),
}

impl PathSegment {
    /// 文字列表現を返します（数値インデックスは 10 進文字列）。
    pub fn as_key_string(&self) -> String {
        match self {
            Self::Key(k) => k.clone(),
            Self::Index(i) => format!("{i}"),
        }
    }
}

/// ドット区切りパス（`\.` および `\\` エスケープ対応）
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DotPath {
    segments: Vec<PathSegment>,
}

impl DotPath {
    /// ドット区切り文字列を解析して `DotPath` を生成します。
    pub fn parse(raw: &str) -> Result<Self, TextSampleError> {
        if raw.is_empty() {
            return Err(TextSampleError::InvalidArgument(String::from(
                "ドットパスが空です",
            )));
        }
        let mut segments: Vec<PathSegment> = Vec::new();
        let mut buf = String::new();
        let mut had_escape = false;
        let mut chars = raw.chars().peekable();

        while let Some(ch) = chars.next() {
            match ch {
                '\\' => {
                    let Some(next) = chars.next() else {
                        return Err(TextSampleError::InvalidArgument(format!(
                            "ドットパス末尾に単独のバックスラッシュがあります: {raw}"
                        )));
                    };
                    if matches!(next, '.' | '\\') {
                        buf.push(next);
                        had_escape = true;
                    } else {
                        buf.push('\\');
                        buf.push(next);
                        had_escape = true;
                    }
                }
                '.' => {
                    if buf.is_empty() && !had_escape {
                        return Err(TextSampleError::InvalidArgument(format!(
                            "ドットパスに空のセグメントが含まれています: {raw}"
                        )));
                    }
                    segments.push(classify_segment(&buf, had_escape));
                    buf.clear();
                    had_escape = false;
                }
                other => buf.push(other),
            }
        }
        if buf.is_empty() && !had_escape {
            return Err(TextSampleError::InvalidArgument(format!(
                "ドットパスが '.' で終了しています: {raw}"
            )));
        }
        segments.push(classify_segment(&buf, had_escape));
        Ok(Self { segments })
    }

    pub fn segments(&self) -> &[PathSegment] {
        &self.segments
    }

    /// 先頭セグメントを除いた部分パスを返します。
    pub fn tail(&self) -> Option<Self> {
        let (_, rest) = self.segments.split_first()?;
        if rest.is_empty() {
            return None;
        }
        Some(Self {
            segments: rest.to_vec(),
        })
    }

    /// TOML `TomlDocument` / `TomlTable` 用ドットパス文字列へ変換します。
    pub fn to_toml_path(&self) -> String {
        let mut out = String::new();
        for (idx, seg) in self.segments.iter().enumerate() {
            if idx > 0 {
                out.push('.');
            }
            let key = seg.as_key_string();
            if is_toml_bare_key(&key) {
                out.push_str(&key);
            } else {
                out.push('"');
                for ch in key.chars() {
                    match ch {
                        '\\' => out.push_str("\\\\"),
                        '"' => out.push_str("\\\""),
                        '\n' => out.push_str("\\n"),
                        '\r' => out.push_str("\\r"),
                        '\t' => out.push_str("\\t"),
                        other => out.push(other),
                    }
                }
                out.push('"');
            }
        }
        out
    }

    /// YAML `YamlDocument` 用ドットパス文字列へ変換します。
    pub fn to_yaml_path(&self) -> String {
        let mut out = String::new();
        for (idx, seg) in self.segments.iter().enumerate() {
            if idx > 0 {
                out.push('.');
            }
            let key = seg.as_key_string();
            if key.is_empty() || key.contains(['.', '\\', '"', '\'']) {
                out.push('"');
                for ch in key.chars() {
                    match ch {
                        '\\' => out.push_str("\\\\"),
                        '"' => out.push_str("\\\""),
                        other => out.push(other),
                    }
                }
                out.push('"');
            } else {
                out.push_str(&key);
            }
        }
        out
    }

    /// KeyValue 用のドット連結キー文字列を返します。
    pub fn to_kv_key(&self) -> String {
        let mut out = String::new();
        for (idx, seg) in self.segments.iter().enumerate() {
            if idx > 0 {
                out.push('.');
            }
            let key = seg.as_key_string();
            for ch in key.chars() {
                if matches!(ch, '.' | '\\') {
                    out.push('\\');
                }
                out.push(ch);
            }
        }
        out
    }
}

fn classify_segment(raw: &str, had_escape: bool) -> PathSegment {
    if !had_escape
        && is_canonical_index(raw)
        && let Ok(idx) = raw.parse::<usize>()
    {
        return PathSegment::Index(idx);
    }
    PathSegment::Key(String::from(raw))
}

fn is_canonical_index(s: &str) -> bool {
    if s == "0" {
        return true;
    }
    let mut chars = s.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    matches!(first, '1'..='9') && chars.all(|c| c.is_ascii_digit())
}

fn is_toml_bare_key(s: &str) -> bool {
    !s.is_empty()
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// `Null` 値非対応形式へ変換する際の方針（`--null-policy`、既定 `Skip`）
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NullPolicy {
    #[default]
    Skip,
    Empty,
    Error,
}

impl NullPolicy {
    pub fn parse_label(label: &str) -> Result<Self, TextSampleError> {
        match label.to_ascii_lowercase().as_str() {
            "skip" => Ok(Self::Skip),
            "empty" => Ok(Self::Empty),
            "error" => Ok(Self::Error),
            _ => Err(TextSampleError::InvalidArgument(format!(
                "不正な --null-policy 指定です (skip|empty|error): {label}"
            ))),
        }
    }
}

/// `set --value` の型解釈ヒント（`--type`、既定 `Auto`）
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ValueTypeHint {
    #[default]
    Auto,
    String,
    Int,
    Float,
    Bool,
    Null,
}

impl ValueTypeHint {
    pub fn parse_label(label: &str) -> Result<Self, TextSampleError> {
        match label.to_ascii_lowercase().as_str() {
            "auto" => Ok(Self::Auto),
            "string" | "str" => Ok(Self::String),
            "int" | "integer" => Ok(Self::Int),
            "float" | "double" => Ok(Self::Float),
            "bool" | "boolean" => Ok(Self::Bool),
            "null" => Ok(Self::Null),
            _ => Err(TextSampleError::InvalidArgument(format!(
                "不正な --type 指定です (auto|string|int|float|bool|null): {label}"
            ))),
        }
    }
}

/// `get` の出力形式（`--out-format`、既定 `Raw`）
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GetOutFormat {
    #[default]
    Raw,
    Json,
    Toml,
    Yaml,
}

impl GetOutFormat {
    pub fn parse_label(label: &str) -> Result<Self, TextSampleError> {
        match label.to_ascii_lowercase().as_str() {
            "raw" => Ok(Self::Raw),
            "json" => Ok(Self::Json),
            "toml" => Ok(Self::Toml),
            "yaml" | "yml" => Ok(Self::Yaml),
            _ => Err(TextSampleError::InvalidArgument(format!(
                "不正な --out-format 指定です (raw|json|toml|yaml): {label}"
            ))),
        }
    }
}

/// `xpath` の出力モード（`--mode`、既定 `Values`）
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum XPathMode {
    #[default]
    Values,
    Xml,
    Count,
}

impl XPathMode {
    pub fn parse_label(label: &str) -> Result<Self, TextSampleError> {
        match label.to_ascii_lowercase().as_str() {
            "values" => Ok(Self::Values),
            "xml" => Ok(Self::Xml),
            "count" => Ok(Self::Count),
            _ => Err(TextSampleError::InvalidArgument(format!(
                "不正な --mode 指定です (values|xml|count): {label}"
            ))),
        }
    }
}

/// `regex` 抽出モードの出力形式（`--out-format`、既定 `Text`）
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RegexOutFormat {
    #[default]
    Text,
    Json,
    Csv,
    Yaml,
}

impl RegexOutFormat {
    pub fn parse_label(label: &str) -> Result<Self, TextSampleError> {
        match label.to_ascii_lowercase().as_str() {
            "text" => Ok(Self::Text),
            "json" => Ok(Self::Json),
            "csv" => Ok(Self::Csv),
            "yaml" | "yml" => Ok(Self::Yaml),
            _ => Err(TextSampleError::InvalidArgument(format!(
                "不正な --out-format 指定です (text|json|csv|yaml): {label}"
            ))),
        }
    }
}

/// 入力元指定
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InputSource {
    Stdin,
    File(String),
}

impl InputSource {
    pub fn path_hint(&self) -> Option<&str> {
        match self {
            Self::Stdin => None,
            Self::File(path) => Some(path.as_str()),
        }
    }
}

/// 出力先指定
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OutputTarget {
    Stdout,
    File(String),
    InPlace(String),
}

impl OutputTarget {
    pub fn path_hint(&self) -> Option<&str> {
        match self {
            Self::Stdout => None,
            Self::File(path) | Self::InPlace(path) => Some(path.as_str()),
        }
    }
}

/// `dotrs-text-sample` の統一エラー型
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TextSampleError {
    InvalidArgument(String),
    FormatRequiredForStdin,
    InvalidOptionCombination(String),
    UnsupportedFormat(String),
    EncodingError(String),
    ParseError(String),
    QuotaExceeded(String),
    KeyNotFound(String),
    NullNotAllowedInTarget(String),
    TypeConversionError(String),
    XPathError(String),
    RegexError(String),
    IoError(String),
}

impl fmt::Display for TextSampleError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidArgument(m) => write!(f, "引数エラー: {m}"),
            Self::FormatRequiredForStdin => {
                f.write_str("標準入力から読み取る場合は --from / --format の明示指定が必要です")
            }
            Self::InvalidOptionCombination(m) => write!(f, "オプション組み合わせエラー: {m}"),
            Self::UnsupportedFormat(m) => write!(f, "フォーマットエラー: {m}"),
            Self::EncodingError(m) => write!(f, "文字コードエラー: {m}"),
            Self::ParseError(m) => write!(f, "構文解析エラー: {m}"),
            Self::QuotaExceeded(m) => write!(f, "クォータ超過エラー: {m}"),
            Self::KeyNotFound(m) => write!(f, "キー不在エラー: {m}"),
            Self::NullNotAllowedInTarget(m) => write!(f, "Null 変換エラー: {m}"),
            Self::TypeConversionError(m) => write!(f, "型変換エラー: {m}"),
            Self::XPathError(m) => write!(f, "XPath エラー: {m}"),
            Self::RegexError(m) => write!(f, "正規表現エラー: {m}"),
            Self::IoError(m) => write!(f, "I/O エラー: {m}"),
        }
    }
}
