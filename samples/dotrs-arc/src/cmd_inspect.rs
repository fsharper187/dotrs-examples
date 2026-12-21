use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use dotrs::System::Console;
use dotrs::System::IO::{BufReader, File, IoErrorKind, Read};
use dotrs_compression::System::Formats::Tar::{TarEntryType, TarReadOptions, TarReader};
use dotrs_compression::System::IO::Compression::{
    CompressionLevel, CompressionMode, GZipStream, ZipArchive, ZipArchiveEntryMeta, ZipOpenOptions,
    ZstandardStream,
};

use crate::cli::{ArcError, InspectOptions, Verbosity};
use crate::format::{
    ArchiveFormat, format_entry_display_name, load_zstd_dictionary, strip_single_stream_ext,
    validate_safe_entry_path,
};

const IO_BUF_SIZE: usize = 16 * 1024;

struct ListRow {
    kind: &'static str,
    size: u64,
    method: &'static str,
    raw_name: String,
    composed_name: String,
}

fn zip_method_label(method: u16) -> &'static str {
    match method {
        0 => "stored",
        8 => "deflate",
        93 => "zstd",
        _ => "unknown",
    }
}

fn is_symlink_zip_entry(meta: &ZipArchiveEntryMeta) -> bool {
    let unix_mode = meta.external_attributes() >> 16;
    (meta.host_os() == 3 || meta.host_os() == 19) && ((unix_mode & 0xF000) == 0xA000)
}

fn drain_reader(reader: &mut dyn Read) -> Result<u64, ArcError> {
    let mut buf = [0u8; IO_BUF_SIZE];
    let mut total = 0u64;
    loop {
        let n = loop {
            match reader.read(&mut buf) {
                Ok(n) => break n,
                Err(err) if err.kind() == IoErrorKind::Interrupted => continue,
                Err(err) => return Err(ArcError::from(err)),
            }
        };
        if n == 0 {
            return Ok(total);
        }
        total = total
            .checked_add(n as u64)
            .ok_or_else(|| ArcError::runtime("読み取りバイト数が 64 ビット上限を超過しました"))?;
    }
}

fn validate_dict_flag(opts: &InspectOptions, fmt: ArchiveFormat) -> Result<(), ArcError> {
    if opts.dict.is_some() && !fmt.supports_zstd_dict() {
        return Err(ArcError::cli(format!(
            "-D/--dict オプションは .zst または .tar.zst 形式でのみ指定できます（指定形式: {}）",
            fmt.display_name()
        )));
    }
    Ok(())
}

fn print_rows(rows: &[ListRow], opts: &InspectOptions, is_macos_origin: bool) {
    let mut total_bytes = 0u64;
    for row in rows {
        let name =
            format_entry_display_name(&row.raw_name, &row.composed_name, opts.nfd, is_macos_origin);
        if opts.verbosity != Verbosity::Quiet {
            Console::write_line(&format!(
                "{:<4} {:>12} {:<8} {}",
                row.kind, row.size, row.method, name
            ));
        }
        total_bytes = total_bytes.saturating_add(row.size);
    }
    if opts.verbosity != Verbosity::Quiet {
        Console::write_line(&format!("合計: {} 件, {} バイト", rows.len(), total_bytes));
    }
}

fn list_zip(opts: &InspectOptions) -> Result<(), ArcError> {
    let file = File::open(&opts.archive)?;
    let open_opts = ZipOpenOptions::new().with_filename_encoding(opts.encoding);
    let archive = ZipArchive::open_with_options(file, open_opts)?;
    let is_macos = archive.is_macos_origin();
    let mut rows: Vec<ListRow> = Vec::with_capacity(archive.entry_count());
    for meta in archive.entries() {
        rows.push(ListRow {
            kind: if meta.is_directory() { "dir" } else { "file" },
            size: meta.length(),
            method: zip_method_label(meta.compression_method()),
            raw_name: String::from(meta.name()),
            composed_name: meta.composed_name(),
        });
    }
    print_rows(&rows, opts, is_macos);
    Ok(())
}

fn collect_tar_rows(
    reader: &mut dyn Read,
    opts: &InspectOptions,
    method: &'static str,
) -> Result<(Vec<ListRow>, bool), ArcError> {
    let read_opts = TarReadOptions::new().with_filename_encoding(opts.encoding);
    let mut tar = TarReader::with_options(reader, read_opts);
    let mut rows: Vec<ListRow> = Vec::new();
    while let Some(entry) = tar.get_next_entry()? {
        let kind = match entry.entry_type() {
            TarEntryType::Directory => "dir",
            TarEntryType::SymbolicLink | TarEntryType::HardLink => "link",
            TarEntryType::RegularFile => "file",
            _ => "spec",
        };
        rows.push(ListRow {
            kind,
            size: entry.length(),
            method,
            raw_name: String::from(entry.name()),
            composed_name: entry.composed_name(),
        });
    }
    Ok((rows, tar.is_macos_origin()))
}

fn list_tar_family(opts: &InspectOptions, fmt: ArchiveFormat) -> Result<(), ArcError> {
    let dict = match &opts.dict {
        Some(path) => Some(load_zstd_dictionary(path)?),
        None => None,
    };
    let file = File::open(&opts.archive)?;
    let buffered = BufReader::new(file);

    let (rows, is_macos) = match fmt {
        ArchiveFormat::Tar => {
            let mut src = buffered;
            collect_tar_rows(&mut src, opts, "tar")?
        }
        ArchiveFormat::TarGz => {
            let mut gz = GZipStream::new(buffered, CompressionMode::Decompress);
            let res = collect_tar_rows(&mut gz, opts, "tar.gz")?;
            let _ = drain_reader(&mut gz)?;
            res
        }
        ArchiveFormat::TarZst => {
            let mut zst = match dict {
                Some(d) => ZstandardStream::with_dictionary(
                    buffered,
                    CompressionMode::Decompress,
                    CompressionLevel::Optimal,
                    d,
                ),
                None => ZstandardStream::new(buffered, CompressionMode::Decompress),
            };
            let res = collect_tar_rows(&mut zst, opts, "tar.zst")?;
            let _ = drain_reader(&mut zst)?;
            res
        }
        _ => return Err(ArcError::cli("内部形式判定エラー")),
    };
    print_rows(&rows, opts, is_macos);
    Ok(())
}

fn list_single_stream(opts: &InspectOptions, fmt: ArchiveFormat) -> Result<(), ArcError> {
    let dict = match &opts.dict {
        Some(path) => Some(load_zstd_dictionary(path)?),
        None => None,
    };
    let file = File::open(&opts.archive)?;
    let buffered = BufReader::new(file);

    let (size, method, display_name) = match fmt {
        ArchiveFormat::Gz => {
            let mut gz = GZipStream::new(buffered, CompressionMode::Decompress);
            let total = drain_reader(&mut gz)?;
            let name = gz
                .header()
                .and_then(|h| h.file_name.as_deref())
                .filter(|s| !s.is_empty())
                .map(String::from)
                .unwrap_or_else(|| strip_single_stream_ext(&opts.archive, fmt));
            (total, "gzip", name)
        }
        ArchiveFormat::Zst => {
            let mut zst = match dict {
                Some(d) => ZstandardStream::with_dictionary(
                    buffered,
                    CompressionMode::Decompress,
                    CompressionLevel::Optimal,
                    d,
                ),
                None => ZstandardStream::new(buffered, CompressionMode::Decompress),
            };
            let total = drain_reader(&mut zst)?;
            let name = strip_single_stream_ext(&opts.archive, fmt);
            (total, "zstd", name)
        }
        _ => return Err(ArcError::cli("内部形式判定エラー")),
    };

    let row = ListRow {
        kind: "file",
        size,
        method,
        composed_name: display_name.clone(),
        raw_name: display_name,
    };
    print_rows(&[row], opts, false);
    Ok(())
}

fn verify_zip(opts: &InspectOptions) -> Result<(usize, u64), ArcError> {
    let file = File::open(&opts.archive)?;
    let open_opts = ZipOpenOptions::new().with_filename_encoding(opts.encoding);
    let mut archive = ZipArchive::open_with_options(file, open_opts)?;
    let count = archive.entry_count();
    let mut total_bytes = 0u64;

    for idx in 0..count {
        let Some(meta) = archive.entries().get(idx).cloned() else {
            break;
        };
        if is_symlink_zip_entry(&meta) {
            return Err(ArcError::runtime(format!(
                "ZIP 内にシンボリックリンクエントリが検出されました: {}",
                meta.name()
            )));
        }
        let _ = validate_safe_entry_path(meta.name())?;
        let mut reader = archive.open_entry(idx)?;
        let decoded = drain_reader(&mut reader)?;
        total_bytes = total_bytes.saturating_add(decoded);
        if opts.verbosity == Verbosity::Verbose {
            Console::write_line(&format!("  OK {} ({decoded} バイト)", meta.name()));
        }
    }
    Ok((count, total_bytes))
}

fn verify_tar_stream(
    reader: &mut dyn Read,
    opts: &InspectOptions,
) -> Result<(usize, u64), ArcError> {
    let read_opts = TarReadOptions::new().with_filename_encoding(opts.encoding);
    let mut tar = TarReader::with_options(reader, read_opts);
    let mut count = 0usize;
    let mut total_bytes = 0u64;

    while let Some(entry) = tar.get_next_entry()? {
        match entry.entry_type() {
            TarEntryType::SymbolicLink | TarEntryType::HardLink => {
                return Err(ArcError::runtime(format!(
                    "TAR 内にリンクエントリが検出されました: {}",
                    entry.name()
                )));
            }
            TarEntryType::RegularFile | TarEntryType::Directory => {}
            _ => {
                return Err(ArcError::runtime(format!(
                    "TAR 内に特殊エントリが検出されました: {}",
                    entry.name()
                )));
            }
        }
        let _ = validate_safe_entry_path(entry.name())?;
        count = count.saturating_add(1);
        total_bytes = total_bytes.saturating_add(entry.length());
        if opts.verbosity == Verbosity::Verbose {
            Console::write_line(&format!(
                "  OK {} ({} バイト)",
                entry.name(),
                entry.length()
            ));
        }
    }
    Ok((count, total_bytes))
}

fn verify_tar_family(opts: &InspectOptions, fmt: ArchiveFormat) -> Result<(usize, u64), ArcError> {
    let dict = match &opts.dict {
        Some(path) => Some(load_zstd_dictionary(path)?),
        None => None,
    };
    let file = File::open(&opts.archive)?;
    let buffered = BufReader::new(file);

    match fmt {
        ArchiveFormat::Tar => {
            let mut src = buffered;
            verify_tar_stream(&mut src, opts)
        }
        ArchiveFormat::TarGz => {
            let mut gz = GZipStream::new(buffered, CompressionMode::Decompress);
            let stats = verify_tar_stream(&mut gz, opts)?;
            // 外側 GZip ストリームを EOF まで読み切り CRC32 / ISIZE トレーラを必ず検証する
            let _ = drain_reader(&mut gz)?;
            Ok(stats)
        }
        ArchiveFormat::TarZst => {
            let mut zst = match dict {
                Some(d) => ZstandardStream::with_dictionary(
                    buffered,
                    CompressionMode::Decompress,
                    CompressionLevel::Optimal,
                    d,
                ),
                None => ZstandardStream::new(buffered, CompressionMode::Decompress),
            };
            let stats = verify_tar_stream(&mut zst, opts)?;
            // 外側 Zstd ストリームを EOF まで読み切り XxHash64 フレームチェックサムを必ず検証する
            let _ = drain_reader(&mut zst)?;
            Ok(stats)
        }
        _ => Err(ArcError::cli("内部形式判定エラー")),
    }
}

fn verify_single_stream(
    opts: &InspectOptions,
    fmt: ArchiveFormat,
) -> Result<(usize, u64), ArcError> {
    let dict = match &opts.dict {
        Some(path) => Some(load_zstd_dictionary(path)?),
        None => None,
    };
    let file = File::open(&opts.archive)?;
    let buffered = BufReader::new(file);

    let total = match fmt {
        ArchiveFormat::Gz => {
            let mut gz = GZipStream::new(buffered, CompressionMode::Decompress);
            drain_reader(&mut gz)?
        }
        ArchiveFormat::Zst => {
            let mut zst = match dict {
                Some(d) => ZstandardStream::with_dictionary(
                    buffered,
                    CompressionMode::Decompress,
                    CompressionLevel::Optimal,
                    d,
                ),
                None => ZstandardStream::new(buffered, CompressionMode::Decompress),
            };
            drain_reader(&mut zst)?
        }
        _ => return Err(ArcError::cli("内部形式判定エラー")),
    };
    Ok((1, total))
}

/// `list` サブコマンドを実行します。
pub fn run_list(opts: InspectOptions) -> Result<(), ArcError> {
    let fmt = ArchiveFormat::resolve(&opts.archive, opts.format)?;
    validate_dict_flag(&opts, fmt)?;
    match fmt {
        ArchiveFormat::Zip => list_zip(&opts),
        ArchiveFormat::Tar | ArchiveFormat::TarGz | ArchiveFormat::TarZst => {
            list_tar_family(&opts, fmt)
        }
        ArchiveFormat::Gz | ArchiveFormat::Zst => list_single_stream(&opts, fmt),
    }
}

/// `verify` サブコマンドを実行します。
pub fn run_verify(opts: InspectOptions) -> Result<(), ArcError> {
    let fmt = ArchiveFormat::resolve(&opts.archive, opts.format)?;
    validate_dict_flag(&opts, fmt)?;
    let (count, total_bytes) = match fmt {
        ArchiveFormat::Zip => verify_zip(&opts)?,
        ArchiveFormat::Tar | ArchiveFormat::TarGz | ArchiveFormat::TarZst => {
            verify_tar_family(&opts, fmt)?
        }
        ArchiveFormat::Gz | ArchiveFormat::Zst => verify_single_stream(&opts, fmt)?,
    };
    if opts.verbosity != Verbosity::Quiet {
        Console::write_line(&format!(
            "検証完了: {} ({}, {} 件, {} バイト)",
            opts.archive,
            fmt.display_name(),
            count,
            total_bytes
        ));
    }
    Ok(())
}
