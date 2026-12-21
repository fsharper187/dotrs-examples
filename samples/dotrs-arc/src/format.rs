use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use dotrs::System::Environment;
use dotrs::System::IO::{File, Path, PathBuf};
use dotrs_compression::System::IO::Compression::{UnicodeNameNormalization, ZstdDictionary};

use crate::cli::ArcError;

/// サポートするアーカイブ・圧縮形式
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArchiveFormat {
    Zip,
    Tar,
    TarGz,
    TarZst,
    Gz,
    Zst,
}

impl ArchiveFormat {
    /// `--format` 引数値を解析します（ASCII 大文字小文字非依存）。
    pub fn parse_option(raw: &str) -> Option<Self> {
        if raw.eq_ignore_ascii_case("zip") {
            Some(Self::Zip)
        } else if raw.eq_ignore_ascii_case("tar") {
            Some(Self::Tar)
        } else if raw.eq_ignore_ascii_case("tar.gz") || raw.eq_ignore_ascii_case("tgz") {
            Some(Self::TarGz)
        } else if raw.eq_ignore_ascii_case("tar.zst") || raw.eq_ignore_ascii_case("tzst") {
            Some(Self::TarZst)
        } else if raw.eq_ignore_ascii_case("gz") || raw.eq_ignore_ascii_case("gzip") {
            Some(Self::Gz)
        } else if raw.eq_ignore_ascii_case("zst") || raw.eq_ignore_ascii_case("zstd") {
            Some(Self::Zst)
        } else {
            None
        }
    }

    /// 複合拡張子を単一拡張子より優先してファイル名から形式を自動判別します。
    pub fn from_path(path: &str) -> Option<Self> {
        let name = Path::new(path).file_name().unwrap_or(path);
        // 複合拡張子を単一拡張子より必ず先に判定する
        if ends_with_ignore_ascii_case(name, ".tar.gz") || ends_with_ignore_ascii_case(name, ".tgz")
        {
            return Some(Self::TarGz);
        }
        if ends_with_ignore_ascii_case(name, ".tar.zst")
            || ends_with_ignore_ascii_case(name, ".tzst")
        {
            return Some(Self::TarZst);
        }
        if ends_with_ignore_ascii_case(name, ".zip") {
            return Some(Self::Zip);
        }
        if ends_with_ignore_ascii_case(name, ".tar") {
            return Some(Self::Tar);
        }
        if ends_with_ignore_ascii_case(name, ".gz") {
            return Some(Self::Gz);
        }
        if ends_with_ignore_ascii_case(name, ".zst") {
            return Some(Self::Zst);
        }
        None
    }

    /// 明示 `--format` を優先し、未指定時は拡張子から判別します。
    pub fn resolve(path: &str, explicit: Option<Self>) -> Result<Self, ArcError> {
        if let Some(fmt) = explicit {
            return Ok(fmt);
        }
        Self::from_path(path).ok_or_else(|| {
            ArcError::cli(format!(
                "ファイル名からアーカイブ形式を判別できません: {path}（--format で明示指定してください）"
            ))
        })
    }

    pub const fn display_name(self) -> &'static str {
        match self {
            Self::Zip => "zip",
            Self::Tar => "tar",
            Self::TarGz => "tar.gz",
            Self::TarZst => "tar.zst",
            Self::Gz => "gz",
            Self::Zst => "zst",
        }
    }

    pub const fn is_single_stream(self) -> bool {
        matches!(self, Self::Gz | Self::Zst)
    }

    pub const fn supports_zstd_dict(self) -> bool {
        matches!(self, Self::Zst | Self::TarZst)
    }
}

pub fn ends_with_ignore_ascii_case(haystack: &str, suffix: &str) -> bool {
    let h_len = haystack.len();
    let s_len = suffix.len();
    h_len >= s_len
        && haystack
            .get(h_len.saturating_sub(s_len)..)
            .is_some_and(|tail| tail.eq_ignore_ascii_case(suffix))
}

/// 単一圧縮ファイルの末尾拡張子（`.gz` / `.zst`）を除去した出力ベース名を返します。
pub fn strip_single_stream_ext(archive_path: &str, fmt: ArchiveFormat) -> String {
    let base = Path::new(archive_path).file_name().unwrap_or("output");
    let suffix = match fmt {
        ArchiveFormat::Gz => ".gz",
        ArchiveFormat::Zst => ".zst",
        _ => return String::from(base),
    };
    if ends_with_ignore_ascii_case(base, suffix) {
        let new_len = base.len().saturating_sub(suffix.len());
        if let Some(stem) = base.get(..new_len)
            && !stem.is_empty()
        {
            return String::from(stem);
        }
    }
    format!("{base}.out")
}

fn is_windows_reserved_device_name(segment: &str) -> bool {
    let trimmed = segment.trim_end_matches([' ', '.']);
    let base = match trimmed.find('.') {
        Some(idx) => trimmed.get(..idx).unwrap_or(trimmed),
        None => trimmed,
    };
    let base_trimmed = base.trim_end_matches(' ');
    if base_trimmed.eq_ignore_ascii_case("CON")
        || base_trimmed.eq_ignore_ascii_case("PRN")
        || base_trimmed.eq_ignore_ascii_case("AUX")
        || base_trimmed.eq_ignore_ascii_case("NUL")
    {
        return true;
    }
    if let [c0, c1, c2, digit] = *base_trimmed.as_bytes() {
        let prefix = [c0, c1, c2];
        let is_com_or_lpt =
            prefix.eq_ignore_ascii_case(b"COM") || prefix.eq_ignore_ascii_case(b"LPT");
        return is_com_or_lpt && (b'1'..=b'9').contains(&digit);
    }
    false
}

/// アーカイブ内エントリパスを検証し、安全な `/` 区切り相対パスを返します。
pub fn validate_safe_entry_path(raw: &str) -> Result<String, ArcError> {
    if raw.is_empty() {
        return Err(ArcError::runtime("空のエントリパスを検出しました"));
    }
    if raw.chars().any(|ch| ch == '\0' || ch.is_control()) {
        return Err(ArcError::runtime(format!(
            "制御文字または NUL を含む危険なエントリパスです: {raw}"
        )));
    }
    let bytes = raw.as_bytes();
    if matches!(bytes.first().copied(), Some(b'/' | b'\\')) {
        return Err(ArcError::runtime(format!(
            "絶対パスまたは UNC 形式の危険なエントリパスです: {raw}"
        )));
    }
    if matches!(bytes, [drive, b':', ..] if drive.is_ascii_alphabetic()) {
        return Err(ArcError::runtime(format!(
            "ドライブレター付きの危険なエントリパスです: {raw}"
        )));
    }

    let mut segments: Vec<&str> = Vec::new();
    for seg in raw.split(['/', '\\']) {
        if seg.is_empty() || seg == "." {
            continue;
        }
        if seg == ".." {
            return Err(ArcError::runtime(format!(
                "親ディレクトリ参照 (..) を含む危険なエントリパスです: {raw}"
            )));
        }
        if is_windows_reserved_device_name(seg) {
            return Err(ArcError::runtime(format!(
                "Windows 予約デバイス名を含む危険なエントリパスです: {raw}"
            )));
        }
        segments.push(seg);
    }

    if segments.is_empty() {
        return Err(ArcError::runtime(format!(
            "有効な要素を含まないエントリパスです: {raw}"
        )));
    }
    Ok(segments.join("/"))
}

/// 未作成ファイルも含めて可能な限り `canonicalize` した論理絶対パスを返します。
pub fn resolve_logical_target_path(raw: &str) -> Result<PathBuf, ArcError> {
    let p = Path::new(raw);
    if p.as_str().is_empty() {
        return Err(ArcError::cli("パスが空です"));
    }
    let abs = if p.is_absolute() {
        p.to_path_buf()
    } else {
        Environment::current_dir()?.join(p)
    };
    let normalized = abs.normalize();
    let mut cur = normalized.as_path();
    let mut tail: Vec<String> = Vec::new();

    loop {
        if let Ok(canon) = cur.canonicalize() {
            let mut out = canon;
            for seg in tail.iter().rev() {
                out.push(seg.as_str());
            }
            return Ok(out);
        }
        let Some(name) = cur.file_name() else {
            break;
        };
        tail.push(String::from(name));
        let Some(parent) = cur.parent() else {
            break;
        };
        if parent.as_str().is_empty() || parent == cur {
            break;
        }
        cur = parent;
    }
    Ok(normalized)
}

/// 2 つのパスが同一ファイルを指しているか判定します（Windows の大小文字差も吸収）。
pub fn same_resolved_path(a: &PathBuf, b: &PathBuf) -> bool {
    if Environment::is_windows() {
        a.as_str().eq_ignore_ascii_case(b.as_str())
    } else {
        a.as_str() == b.as_str()
    }
}

/// Zstandard 辞書ファイルを読み込んで解析します。
pub fn load_zstd_dictionary(path: &str) -> Result<ZstdDictionary, ArcError> {
    let bytes = File::read_all_bytes(path).map_err(|err| {
        ArcError::runtime(format!(
            "辞書ファイルの読み込みに失敗しました ({path}): {err}"
        ))
    })?;
    ZstdDictionary::parse(&bytes).map_err(|err| {
        ArcError::runtime(format!("辞書ファイルの解析に失敗しました ({path}): {err}"))
    })
}

/// `--nfd` モードと macOS シグネチャ有無に応じて表示名を返します。
pub fn format_entry_display_name(
    raw: &str,
    composed: &str,
    mode: UnicodeNameNormalization,
    is_macos_origin: bool,
) -> String {
    match mode {
        UnicodeNameNormalization::Preserve => String::from(raw),
        UnicodeNameNormalization::ComposeVoicedMarks => String::from(composed),
        UnicodeNameNormalization::Auto => {
            if Environment::is_windows() || is_macos_origin {
                String::from(composed)
            } else {
                String::from(raw)
            }
        }
    }
}

/// 既存の出力ファイルへの上書きを保護検査します。
pub fn ensure_output_file_writable(path: &str, force: bool) -> Result<(), ArcError> {
    match File::symlink_metadata(path) {
        Ok(meta) => {
            if meta.is_symlink() || meta.is_dir() {
                return Err(ArcError::runtime(format!(
                    "出力先パスがディレクトリまたはシンボリックリンクです: {path}"
                )));
            }
            if !force {
                return Err(ArcError::runtime(format!(
                    "出力ファイルが既に存在します: {path}（上書きするには --force を指定してください）"
                )));
            }
            Ok(())
        }
        Err(_) => Ok(()),
    }
}
