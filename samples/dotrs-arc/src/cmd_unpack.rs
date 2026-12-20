use alloc::format;
use alloc::string::String;
use dotrs::System::Console;
use dotrs::System::Environment;
use dotrs::System::IO::{Directory, File, IoErrorKind, Path, PathBuf, Read, TempDirectory, Write};
use dotrs_compression::System::Formats::Tar::TarFile;
use dotrs_compression::System::IO::Compression::{
    ArchiveQuota, CompressionLevel, CompressionMode, ExtractOptions, GZipStream, SymlinkPolicy,
    UnicodeNameNormalization, ZipFile, ZstandardStream,
};

use crate::cli::{ArcError, UnpackOptions, Verbosity};
use crate::format::{
    ArchiveFormat, ensure_output_file_writable, format_entry_display_name, load_zstd_dictionary,
    resolve_logical_target_path, same_resolved_path, strip_single_stream_ext,
};

const IO_BUF_SIZE: usize = 16 * 1024;
const DEFAULT_RATIO_MIN_BYTES: u64 = 64 * 1024;

fn build_extract_options(opts: &UnpackOptions) -> ExtractOptions {
    let mut quota = ArchiveQuota::new();
    if let Some(max_size) = opts.max_size {
        quota = quota
            .with_max_entry_size(Some(max_size))
            .with_max_total_size(Some(max_size));
    }
    if let Some(max_files) = opts.max_files {
        quota = quota.with_max_entries(Some(max_files));
    }
    if let Some(max_ratio) = opts.max_ratio {
        quota = quota.with_max_compression_ratio(Some(max_ratio));
    }

    ExtractOptions::new()
        .with_overwrite(opts.force)
        .with_unicode_normalization(opts.nfd)
        .with_filename_encoding(opts.encoding)
        .with_symlink_policy(SymlinkPolicy::Reject)
        .with_quota(quota)
}

fn resolve_single_output_path(
    opts: &UnpackOptions,
    fmt: ArchiveFormat,
) -> Result<PathBuf, ArcError> {
    let base_name = strip_single_stream_ext(&opts.archive, fmt);
    let final_name = if opts.nfd == UnicodeNameNormalization::ComposeVoicedMarks
        || (opts.nfd == UnicodeNameNormalization::Auto && Environment::is_windows())
    {
        format_entry_display_name(&base_name, &base_name, opts.nfd, false)
    } else {
        base_name
    };

    let Some(ref dest) = opts.out_dest else {
        return Ok(PathBuf::from(final_name));
    };

    let treat_as_dir = dest.ends_with('/') || dest.ends_with('\\') || Directory::exists(dest);
    if treat_as_dir {
        Directory::create_all(dest)?;
        Ok(Path::new(dest).join(&final_name))
    } else {
        if let Some(parent) = Path::new(dest).parent()
            && !parent.as_str().is_empty()
        {
            Directory::create_all(parent)?;
        }
        Ok(PathBuf::from(dest.as_str()))
    }
}

fn check_single_stream_quota(
    written: u64,
    compressed_len: u64,
    max_size: Option<u64>,
    explicit_max_ratio: Option<u32>,
    default_max_ratio: Option<u32>,
) -> Result<(), ArcError> {
    if let Some(limit) = max_size
        && written > limit
    {
        return Err(ArcError::runtime(format!(
            "展開サイズが上限 ({limit} バイト) を超過しました"
        )));
    }
    if let Some(ratio) = explicit_max_ratio {
        if compressed_len > 0 && written > compressed_len.saturating_mul(u64::from(ratio)) {
            return Err(ArcError::runtime(format!(
                "展開圧縮率が上限 ({ratio} 倍) を超過しました"
            )));
        }
    } else if let Some(ratio) = default_max_ratio
        && written > DEFAULT_RATIO_MIN_BYTES
        && compressed_len > 0
        && written > compressed_len.saturating_mul(u64::from(ratio))
    {
        return Err(ArcError::runtime(format!(
            "展開圧縮率が安全上限 ({ratio} 倍) を超過しました"
        )));
    }
    Ok(())
}

fn copy_decoded_with_quota(
    reader: &mut dyn Read,
    out_path: &PathBuf,
    compressed_len: u64,
    max_size: Option<u64>,
    explicit_max_ratio: Option<u32>,
    default_max_ratio: Option<u32>,
) -> Result<u64, ArcError> {
    let mut out_file = File::create(out_path)?;
    let mut buf = [0u8; IO_BUF_SIZE];
    let mut written = 0u64;

    let res = (|| -> Result<u64, ArcError> {
        loop {
            let n = loop {
                match reader.read(&mut buf) {
                    Ok(n) => break n,
                    Err(err) if err.kind() == IoErrorKind::Interrupted => continue,
                    Err(err) => return Err(ArcError::from(err)),
                }
            };
            if n == 0 {
                break;
            }
            written = written
                .checked_add(n as u64)
                .ok_or_else(|| ArcError::runtime("展開サイズが 64 ビット上限を超過しました"))?;
            check_single_stream_quota(
                written,
                compressed_len,
                max_size,
                explicit_max_ratio,
                default_max_ratio,
            )?;
            if let Some(chunk) = buf.get(..n) {
                out_file.write_all(chunk)?;
            }
        }
        out_file.sync_all()?;
        Ok(written)
    })();

    drop(out_file);
    if res.is_err() {
        let _ = File::delete(out_path);
    }
    res
}

fn unpack_single_stream(opts: &UnpackOptions, fmt: ArchiveFormat) -> Result<String, ArcError> {
    if opts.max_files == Some(0) {
        return Err(ArcError::runtime(
            "最大エントリ数上限 (0) を超過するため展開できません",
        ));
    }
    let dict = match &opts.dict {
        Some(path) => Some(load_zstd_dictionary(path)?),
        None => None,
    };

    let out_path = resolve_single_output_path(opts, fmt)?;
    let src_abs = resolve_logical_target_path(&opts.archive)?;
    let out_abs = resolve_logical_target_path(out_path.as_str())?;
    if same_resolved_path(&src_abs, &out_abs) {
        return Err(ArcError::runtime(
            "入力アーカイブと出力ファイルパスが同一です",
        ));
    }
    ensure_output_file_writable(out_path.as_str(), opts.force)?;

    let src_file = File::open(&opts.archive)?;
    let compressed_len = src_file.len()?;
    let default_quota = ArchiveQuota::new();
    let max_size = opts.max_size.or(default_quota.max_total_size);
    let default_ratio = if opts.max_ratio.is_some() {
        None
    } else {
        default_quota.max_compression_ratio
    };

    match fmt {
        ArchiveFormat::Gz => {
            let mut gz = GZipStream::new(src_file, CompressionMode::Decompress);
            let _ = copy_decoded_with_quota(
                &mut gz,
                &out_path,
                compressed_len,
                max_size,
                opts.max_ratio,
                default_ratio,
            )?;
        }
        ArchiveFormat::Zst => {
            let mut zst = match dict {
                Some(d) => ZstandardStream::with_dictionary(
                    src_file,
                    CompressionMode::Decompress,
                    CompressionLevel::Optimal,
                    d,
                ),
                None => ZstandardStream::new(src_file, CompressionMode::Decompress),
            };
            let _ = copy_decoded_with_quota(
                &mut zst,
                &out_path,
                compressed_len,
                max_size,
                opts.max_ratio,
                default_ratio,
            )?;
        }
        _ => return Err(ArcError::cli("内部形式判定エラー")),
    }
    Ok(String::from(out_path.as_str()))
}

fn unpack_tar_zst_with_dict(
    opts: &UnpackOptions,
    dest_dir: &str,
    extract_opts: ExtractOptions,
) -> Result<(), ArcError> {
    let Some(ref dict_path) = opts.dict else {
        return Err(ArcError::cli("辞書パスが指定されていません"));
    };
    let dict = load_zstd_dictionary(dict_path)?;
    let src_file = File::open(&opts.archive)?;
    let compressed_len = src_file.len()?;
    let temp_dir = TempDirectory::create()?;
    let temp_tar = temp_dir.path().join("inner.tar");

    let mut zst = ZstandardStream::with_dictionary(
        src_file,
        CompressionMode::Decompress,
        CompressionLevel::Optimal,
        dict,
    );
    // TAR ヘッダ・パディング分の余裕を確保した上で、最終的なペイロード上限は TarFile 側で厳密検査する
    let tar_max_size = opts
        .max_size
        .map(|limit| limit.saturating_mul(4).saturating_add(4 * 1024 * 1024));
    let default_ratio = if opts.max_ratio.is_some() {
        None
    } else {
        ArchiveQuota::new().max_compression_ratio
    };
    let _ = copy_decoded_with_quota(
        &mut zst,
        &temp_tar,
        compressed_len,
        tar_max_size,
        opts.max_ratio,
        default_ratio,
    )?;

    TarFile::extract_to_directory_with_options(&temp_tar, dest_dir, extract_opts)?;
    Ok(())
}

/// `unpack` サブコマンドを実行します。
pub fn run(opts: UnpackOptions) -> Result<(), ArcError> {
    let fmt = ArchiveFormat::resolve(&opts.archive, opts.format)?;
    if opts.dict.is_some() && !fmt.supports_zstd_dict() {
        return Err(ArcError::cli(format!(
            "-D/--dict オプションは .zst または .tar.zst 形式でのみ指定できます（指定形式: {}）",
            fmt.display_name()
        )));
    }

    if fmt.is_single_stream() {
        let out_str = unpack_single_stream(&opts, fmt)?;
        if opts.verbosity != Verbosity::Quiet {
            Console::write_line(&format!("展開完了: {} -> {out_str}", opts.archive));
        }
        return Ok(());
    }

    let dest_dir = opts.out_dest.as_deref().unwrap_or(".");
    let extract_opts = build_extract_options(&opts);

    match fmt {
        ArchiveFormat::Zip => {
            ZipFile::extract_to_directory_with_options(&opts.archive, dest_dir, extract_opts)?;
        }
        ArchiveFormat::Tar | ArchiveFormat::TarGz => {
            TarFile::extract_to_directory_with_options(&opts.archive, dest_dir, extract_opts)?;
        }
        ArchiveFormat::TarZst => {
            if opts.dict.is_some() {
                unpack_tar_zst_with_dict(&opts, dest_dir, extract_opts)?;
            } else {
                TarFile::extract_to_directory_with_options(&opts.archive, dest_dir, extract_opts)?;
            }
        }
        _ => return Err(ArcError::cli("内部形式判定エラー")),
    }

    if opts.verbosity != Verbosity::Quiet {
        Console::write_line(&format!("展開完了: {} -> {dest_dir}", opts.archive));
    }
    Ok(())
}
