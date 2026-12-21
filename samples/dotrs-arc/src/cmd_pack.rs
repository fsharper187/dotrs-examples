use alloc::collections::BTreeSet;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use dotrs::System::Console;
use dotrs::System::IO::{
    BufWriter, Directory, File, IoErrorKind, Path, PathBuf, PathComponent, Read, Write,
};
use dotrs::System::UtcDateTime;
use dotrs_compression::System::Formats::Tar::{TarEntry, TarEntryType, TarFormat, TarWriter};
use dotrs_compression::System::IO::Compression::{
    CompressionLevel, CompressionMode, GZipHeader, GZipStream, ZipArchive, ZipCompressionMethod,
    ZipEntryOptions, ZipOpenOptions, ZipTextEncoding, ZstandardStream,
};

use crate::cli::{ArcError, PackOptions, Verbosity};
use crate::format::{
    ArchiveFormat, ensure_output_file_writable, load_zstd_dictionary, resolve_logical_target_path,
    same_resolved_path,
};

const IO_BUF_SIZE: usize = 16 * 1024;

struct InputItem {
    disk_path: PathBuf,
    archive_path: String,
    is_dir: bool,
    is_readonly: bool,
    len: u64,
    modified: Option<UtcDateTime>,
}

fn validate_pack_options(
    opts: &PackOptions,
    fmt: ArchiveFormat,
) -> Result<CompressionLevel, ArcError> {
    if opts.method.is_some() && fmt != ArchiveFormat::Zip {
        return Err(ArcError::cli(format!(
            "-m/--method オプションは .zip 形式でのみ指定できます（指定形式: {}）",
            fmt.display_name()
        )));
    }
    if opts.legacy_jp && fmt != ArchiveFormat::Zip {
        return Err(ArcError::cli(format!(
            "--legacy-jp オプションは .zip 形式でのみ指定できます（指定形式: {}）",
            fmt.display_name()
        )));
    }
    if opts.dict.is_some() && !fmt.supports_zstd_dict() {
        return Err(ArcError::cli(format!(
            "-D/--dict オプションは .zst または .tar.zst 形式でのみ指定できます（指定形式: {}）",
            fmt.display_name()
        )));
    }

    let zip_method = opts.method.unwrap_or(ZipCompressionMethod::Deflate);
    let level = match (fmt, zip_method, opts.level) {
        (ArchiveFormat::Tar, _, Some(_)) => {
            return Err(ArcError::cli(
                "無圧縮 .tar 形式では -l/--level を指定できません",
            ));
        }
        (ArchiveFormat::Zip, ZipCompressionMethod::Stored, Some(0)) => {
            CompressionLevel::NoCompression
        }
        (ArchiveFormat::Zip, ZipCompressionMethod::Stored, Some(n)) => {
            return Err(ArcError::cli(format!(
                "-m stored 指定時の圧縮レベルは 0 のみ有効です: {n}"
            )));
        }
        (ArchiveFormat::Zip, ZipCompressionMethod::Stored, None) => CompressionLevel::NoCompression,
        (ArchiveFormat::Zip, ZipCompressionMethod::Deflate, Some(n))
        | (ArchiveFormat::TarGz, _, Some(n))
        | (ArchiveFormat::Gz, _, Some(n)) => {
            if !(0..=9).contains(&n) {
                return Err(ArcError::cli(format!(
                    "Deflate/GZip の圧縮レベルは 0..=9 の範囲で指定してください: {n}"
                )));
            }
            CompressionLevel::Level(n)
        }
        (ArchiveFormat::Zip, ZipCompressionMethod::Zstandard, Some(n))
        | (ArchiveFormat::TarZst, _, Some(n))
        | (ArchiveFormat::Zst, _, Some(n)) => {
            if !(1..=22).contains(&n) {
                return Err(ArcError::cli(format!(
                    "Zstandard の圧縮レベルは 1..=22 の範囲で指定してください: {n}"
                )));
            }
            CompressionLevel::Level(n)
        }
        (ArchiveFormat::Tar, _, None) => CompressionLevel::NoCompression,
        (_, _, None) => CompressionLevel::Optimal,
    };

    if fmt.is_single_stream() && opts.inputs.len() > 1 {
        return Err(ArcError::cli(format!(
            "単一ストリーム形式 (.{}) には複数の入力を指定できません。ディレクトリや複数ファイルには .tar.gz / .tar.zst を使用してください",
            fmt.display_name()
        )));
    }

    Ok(level)
}

fn build_rel_name(
    entry_path: Path<'_>,
    root_path: Path<'_>,
    base_name: Option<&str>,
) -> Option<String> {
    let rel_buf;
    let rel = match entry_path.strip_prefix(root_path) {
        Some(r) => r,
        None => {
            rel_buf = entry_path.relative_to(root_path)?;
            rel_buf.as_path()
        }
    };
    let mut parts: Vec<&str> = Vec::new();
    if let Some(base) = base_name
        && !base.is_empty()
    {
        parts.push(base);
    }
    for comp in rel.components() {
        if let PathComponent::Normal(seg) = comp
            && !seg.is_empty()
        {
            parts.push(seg);
        }
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join("/"))
    }
}

fn collect_inputs(
    inputs: &[String],
    fmt: ArchiveFormat,
    archive_abs: &PathBuf,
) -> Result<Vec<InputItem>, ArcError> {
    let mut items: Vec<InputItem> = Vec::new();
    let mut seen_names: BTreeSet<String> = BTreeSet::new();

    for raw in inputs {
        let meta = File::symlink_metadata(raw)
            .map_err(|err| ArcError::runtime(format!("入力パスを参照できません ({raw}): {err}")))?;
        if meta.is_symlink() {
            continue;
        }
        let resolved = resolve_logical_target_path(raw)?;
        if meta.is_dir() {
            if fmt.is_single_stream() {
                return Err(ArcError::cli(format!(
                    "単一ストリーム形式 (.{}) にはディレクトリを指定できません: {raw}（.tar.gz / .tar.zst を使用してください）",
                    fmt.display_name()
                )));
            }
            let src_path = Path::new(raw);
            let base_name = if raw == "." || raw == "./" || raw == ".\\" {
                None
            } else {
                src_path.file_name().filter(|s| !s.is_empty() && *s != ".")
            };
            if let Some(base) = base_name
                && seen_names.insert(String::from(base))
            {
                items.push(InputItem {
                    disk_path: src_path.to_path_buf(),
                    archive_path: String::from(base),
                    is_dir: true,
                    is_readonly: meta.is_readonly(),
                    len: 0,
                    modified: meta.modified(),
                });
            }

            let walked = Directory::walk_dir(raw)?;
            for w in walked {
                if w.entry.is_symlink() {
                    continue;
                }
                let entry_meta = w.entry.symlink_metadata()?;
                if entry_meta.is_symlink() {
                    continue;
                }
                let entry_path = w.entry.path();
                if entry_meta.is_file() {
                    let entry_abs = resolve_logical_target_path(entry_path.as_str())?;
                    if same_resolved_path(&entry_abs, archive_abs) {
                        continue;
                    }
                }
                let Some(rel_name) = build_rel_name(entry_path, src_path, base_name) else {
                    continue;
                };
                if !seen_names.insert(rel_name.clone()) {
                    return Err(ArcError::runtime(format!(
                        "アーカイブ内パスが重複しています: {rel_name}"
                    )));
                }
                items.push(InputItem {
                    disk_path: entry_path.to_path_buf(),
                    archive_path: rel_name,
                    is_dir: entry_meta.is_dir(),
                    is_readonly: entry_meta.is_readonly(),
                    len: if entry_meta.is_file() {
                        entry_meta.len()
                    } else {
                        0
                    },
                    modified: entry_meta.modified(),
                });
            }
        } else if meta.is_file() {
            if same_resolved_path(&resolved, archive_abs) {
                return Err(ArcError::runtime(
                    "出力アーカイブ自身を入力ファイルとして指定することはできません",
                ));
            }
            let base = Path::new(raw).file_name().ok_or_else(|| {
                ArcError::runtime(format!("入力ファイル名を抽出できません: {raw}"))
            })?;
            let rel_name = String::from(base);
            if !seen_names.insert(rel_name.clone()) {
                return Err(ArcError::runtime(format!(
                    "アーカイブ内パスが重複しています: {rel_name}"
                )));
            }
            items.push(InputItem {
                disk_path: PathBuf::from(raw.as_str()),
                archive_path: rel_name,
                is_dir: false,
                is_readonly: meta.is_readonly(),
                len: meta.len(),
                modified: meta.modified(),
            });
        } else {
            return Err(ArcError::runtime(format!(
                "通常ファイルまたはディレクトリ以外の入力は非対応です: {raw}"
            )));
        }
    }

    items.sort_by(|a, b| a.archive_path.cmp(&b.archive_path));
    Ok(items)
}

fn copy_file_to_writer(path: &PathBuf, writer: &mut dyn Write) -> Result<(), ArcError> {
    let mut file = File::open(path)?;
    let mut buf = [0u8; IO_BUF_SIZE];
    loop {
        let n = loop {
            match file.read(&mut buf) {
                Ok(n) => break n,
                Err(err) if err.kind() == IoErrorKind::Interrupted => continue,
                Err(err) => return Err(ArcError::from(err)),
            }
        };
        if n == 0 {
            break;
        }
        if let Some(chunk) = buf.get(..n) {
            writer.write_all(chunk)?;
        }
    }
    Ok(())
}

fn pack_zip(
    opts: &PackOptions,
    items: &[InputItem],
    level: CompressionLevel,
) -> Result<(), ArcError> {
    let out_file = File::create(&opts.archive)?;
    let buffered = BufWriter::new(out_file);
    let text_encoding = if opts.legacy_jp {
        ZipTextEncoding::LegacyJapaneseDual
    } else {
        ZipTextEncoding::ModernUtf8
    };
    let open_opts = ZipOpenOptions::new().with_text_encoding(text_encoding);
    let mut archive = ZipArchive::create_with_options(buffered, open_opts)?;
    let method = opts.method.unwrap_or(ZipCompressionMethod::Deflate);

    for item in items {
        if opts.verbosity == Verbosity::Verbose {
            Console::write_line(&format!("  + {}", item.archive_path));
        }
        if item.is_dir {
            let dir_name = format!("{}/", item.archive_path);
            let dir_opts = ZipEntryOptions::new()
                .with_method(ZipCompressionMethod::Stored)
                .with_modified_time(item.modified)
                .with_external_attributes((0o040755u32 << 16) | 0x10);
            let writer = archive.create_entry(&dir_name, dir_opts)?;
            writer.finish()?;
        } else {
            let ext_attr = if item.is_readonly {
                (0o100444u32 << 16) | 0x01
            } else {
                (0o100644u32 << 16) | 0x20
            };
            let entry_opts = ZipEntryOptions::new()
                .with_method(method)
                .with_level(level)
                .with_modified_time(item.modified)
                .with_external_attributes(ext_attr);
            let mut writer = archive.create_entry(&item.archive_path, entry_opts)?;
            copy_file_to_writer(&item.disk_path, &mut writer)?;
            writer.finish()?;
        }
    }

    let buffered = archive.finish()?;
    let file = buffered.into_inner()?;
    file.sync_all()?;
    Ok(())
}

fn write_tar_items(
    sink: &mut dyn Write,
    items: &[InputItem],
    verbosity: Verbosity,
) -> Result<(), ArcError> {
    let mut writer = TarWriter::with_format(sink, TarFormat::Pax);
    for item in items {
        if verbosity == Verbosity::Verbose {
            Console::write_line(&format!("  + {}", item.archive_path));
        }
        if item.is_dir {
            let mut entry =
                TarEntry::new(TarEntryType::Directory, format!("{}/", item.archive_path))?;
            entry.set_mode(0o755);
            entry.set_modified_time(item.modified);
            writer.write_entry(&entry)?;
        } else {
            let mut entry = TarEntry::new(TarEntryType::RegularFile, item.archive_path.as_str())?;
            entry.set_mode(if item.is_readonly { 0o444 } else { 0o644 });
            entry.set_modified_time(item.modified);
            entry.set_length(item.len);
            let mut src = File::open(&item.disk_path)?;
            writer.write_entry_from_reader(&entry, &mut src)?;
        }
    }
    let _ = writer.finish()?;
    Ok(())
}

fn pack_tar_family(
    opts: &PackOptions,
    fmt: ArchiveFormat,
    items: &[InputItem],
    level: CompressionLevel,
) -> Result<(), ArcError> {
    let dict = match &opts.dict {
        Some(path) => Some(load_zstd_dictionary(path)?),
        None => None,
    };
    let out_file = File::create(&opts.archive)?;
    let mut buffered = BufWriter::new(out_file);

    match fmt {
        ArchiveFormat::Tar => {
            write_tar_items(&mut buffered, items, opts.verbosity)?;
            let file = buffered.into_inner()?;
            file.sync_all()?;
        }
        ArchiveFormat::TarGz => {
            let mut gz = GZipStream::with_level(buffered, level);
            write_tar_items(&mut gz, items, opts.verbosity)?;
            let buffered = gz.finish()?;
            let file = buffered.into_inner()?;
            file.sync_all()?;
        }
        ArchiveFormat::TarZst => {
            let mut zst = match dict {
                Some(d) => {
                    ZstandardStream::with_dictionary(buffered, CompressionMode::Compress, level, d)
                }
                None => ZstandardStream::with_level(buffered, level),
            };
            write_tar_items(&mut zst, items, opts.verbosity)?;
            let buffered = zst.finish()?;
            let file = buffered.into_inner()?;
            file.sync_all()?;
        }
        _ => return Err(ArcError::cli("内部形式判定エラー")),
    }
    Ok(())
}

fn pack_single_stream(
    opts: &PackOptions,
    fmt: ArchiveFormat,
    item: &InputItem,
    level: CompressionLevel,
) -> Result<(), ArcError> {
    let dict = match &opts.dict {
        Some(path) => Some(load_zstd_dictionary(path)?),
        None => None,
    };
    if opts.verbosity == Verbosity::Verbose {
        Console::write_line(&format!("  + {}", item.archive_path));
    }
    let out_file = File::create(&opts.archive)?;
    let buffered = BufWriter::new(out_file);

    match fmt {
        ArchiveFormat::Gz => {
            let mut header = GZipHeader::new().with_modified_time(item.modified);
            if !item.archive_path.contains('\0') && item.archive_path.len() <= 65_536 {
                header = header.with_file_name(item.archive_path.as_str());
            }
            let mut gz = GZipStream::with_header(buffered, level, header);
            copy_file_to_writer(&item.disk_path, &mut gz)?;
            let buffered = gz.finish()?;
            let file = buffered.into_inner()?;
            file.sync_all()?;
        }
        ArchiveFormat::Zst => {
            let mut zst = match dict {
                Some(d) => {
                    ZstandardStream::with_dictionary(buffered, CompressionMode::Compress, level, d)
                }
                None => ZstandardStream::with_level(buffered, level),
            };
            copy_file_to_writer(&item.disk_path, &mut zst)?;
            let buffered = zst.finish()?;
            let file = buffered.into_inner()?;
            file.sync_all()?;
        }
        _ => return Err(ArcError::cli("内部形式判定エラー")),
    }
    Ok(())
}

fn ensure_parent_dir(archive_path: &str) -> Result<(), ArcError> {
    if let Some(parent) = Path::new(archive_path).parent()
        && !parent.as_str().is_empty()
    {
        Directory::create_all(parent)?;
    }
    Ok(())
}

/// `pack` サブコマンドを実行します。
pub fn run(opts: PackOptions) -> Result<(), ArcError> {
    let fmt = ArchiveFormat::resolve(&opts.archive, opts.format)?;
    let level = validate_pack_options(&opts, fmt)?;
    ensure_output_file_writable(&opts.archive, opts.force)?;

    let archive_abs = resolve_logical_target_path(&opts.archive)?;
    let items = collect_inputs(&opts.inputs, fmt, &archive_abs)?;
    if fmt.is_single_stream() && items.len() != 1 {
        return Err(ArcError::cli(format!(
            "単一ストリーム形式 (.{}) には通常ファイルを 1 つ指定してください",
            fmt.display_name()
        )));
    }

    ensure_parent_dir(&opts.archive)?;

    let res = match fmt {
        ArchiveFormat::Zip => pack_zip(&opts, &items, level),
        ArchiveFormat::Tar | ArchiveFormat::TarGz | ArchiveFormat::TarZst => {
            pack_tar_family(&opts, fmt, &items, level)
        }
        ArchiveFormat::Gz | ArchiveFormat::Zst => {
            let Some(item) = items.first() else {
                return Err(ArcError::runtime("圧縮対象ファイルが見つかりません"));
            };
            pack_single_stream(&opts, fmt, item, level)
        }
    };

    if res.is_err() {
        let _ = File::delete(&opts.archive);
    }
    res?;

    if opts.verbosity != Verbosity::Quiet {
        Console::write_line(&format!(
            "作成完了: {} ({}, {} 件)",
            opts.archive,
            fmt.display_name(),
            items.len()
        ));
    }
    Ok(())
}
