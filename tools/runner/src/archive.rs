use alloc::format;
use alloc::string::String;
use alloc::vec;
use dotrs::System::Convert;
use dotrs::System::Formats::Tar::{TarEntry, TarEntryType, TarFormat, TarWriter};
use dotrs::System::IO::Compression::{
    CompressionLevel, GZipStream, ZipArchive, ZipCompressionMethod, ZipEntryOptions,
    ZipOpenOptions, ZipTextEncoding,
};
use dotrs::System::IO::{BufWriter, File, IoErrorKind, PathBuf, Read, Write};
use dotrs::System::Security::Cryptography::Sha256;

const IO_BUF_SIZE: usize = 16 * 1024;
const ZIP_DIR_ATTR: u32 = (0o040755u32 << 16) | 0x10;
const ZIP_FILE_EXEC_ATTR: u32 = (0o100755u32 << 16) | 0x20;
const ZIP_FILE_NORMAL_ATTR: u32 = (0o100644u32 << 16) | 0x20;
const TAR_DIR_MODE: u32 = 0o755;
const TAR_FILE_EXEC_MODE: u32 = 0o755;
const TAR_FILE_NORMAL_MODE: u32 = 0o644;

/// アーカイブへ格納する 1 ファイルの定義です。
pub struct ArchiveItem {
    pub disk_path: PathBuf,
    pub entry_name: String,
    pub executable: bool,
}

fn copy_file_to_writer(path: &PathBuf, writer: &mut dyn Write) -> Result<(), String> {
    let mut file =
        File::open(path).map_err(|e| format!("ファイルを開けません ({}): {e}", path.as_str()))?;
    let mut buf = vec![0u8; IO_BUF_SIZE];
    loop {
        let n = loop {
            match file.read(&mut buf) {
                Ok(n) => break n,
                Err(err) if err.kind() == IoErrorKind::Interrupted => continue,
                Err(err) => {
                    return Err(format!(
                        "ファイル読込に失敗しました ({}): {err}",
                        path.as_str()
                    ));
                }
            }
        };
        if n == 0 {
            break;
        }
        if let Some(chunk) = buf.get(..n) {
            writer
                .write_all(chunk)
                .map_err(|e| format!("アーカイブ書込に失敗しました ({}): {e}", path.as_str()))?;
        }
    }
    Ok(())
}

fn build_zip_package(
    out_path: &PathBuf,
    root_dir: &str,
    items: &[ArchiveItem],
) -> Result<(), String> {
    let out_file = File::create(out_path)
        .map_err(|e| format!("ZIP ファイルを作成できません ({}): {e}", out_path.as_str()))?;
    let buffered = BufWriter::new(out_file);
    let open_opts = ZipOpenOptions::new().with_text_encoding(ZipTextEncoding::ModernUtf8);
    let mut archive = ZipArchive::create_with_options(buffered, open_opts)
        .map_err(|e| format!("ZIP アーカイブ初期化に失敗しました: {e}"))?;

    let dir_name = format!("{root_dir}/");
    let dir_opts = ZipEntryOptions::new()
        .with_method(ZipCompressionMethod::Stored)
        .with_external_attributes(ZIP_DIR_ATTR);
    let dir_writer = archive
        .create_entry(&dir_name, dir_opts)
        .map_err(|e| format!("ZIP ディレクトリエントリ作成失敗 ({dir_name}): {e}"))?;
    dir_writer
        .finish()
        .map_err(|e| format!("ZIP ディレクトリエントリ確定失敗 ({dir_name}): {e}"))?;

    for item in items {
        let meta = File::metadata(&item.disk_path).map_err(|e| {
            format!(
                "格納元メタデータを取得できません ({}): {e}",
                item.disk_path.as_str()
            )
        })?;
        let ext_attr = if item.executable {
            ZIP_FILE_EXEC_ATTR
        } else {
            ZIP_FILE_NORMAL_ATTR
        };
        let entry_opts = ZipEntryOptions::new()
            .with_method(ZipCompressionMethod::Deflate)
            .with_level(CompressionLevel::Optimal)
            .with_modified_time(meta.modified())
            .with_external_attributes(ext_attr);
        let mut writer = archive
            .create_entry(&item.entry_name, entry_opts)
            .map_err(|e| format!("ZIP エントリ作成失敗 ({}): {e}", item.entry_name))?;
        copy_file_to_writer(&item.disk_path, &mut writer)?;
        writer
            .finish()
            .map_err(|e| format!("ZIP エントリ確定失敗 ({}): {e}", item.entry_name))?;
    }

    let buffered = archive
        .finish()
        .map_err(|e| format!("ZIP 確定処理に失敗しました: {e}"))?;
    let file = buffered
        .into_inner()
        .map_err(|e| format!("ZIP バッファフラッシュに失敗しました: {e}"))?;
    file.sync_all()
        .map_err(|e| format!("ZIP 同期書込に失敗しました: {e}"))?;
    Ok(())
}

/// Deflate 圧縮の ZIP パッケージを生成します。
pub fn write_zip_package(
    out_path: &PathBuf,
    root_dir: &str,
    items: &[ArchiveItem],
) -> Result<(), String> {
    let res = build_zip_package(out_path, root_dir, items);
    if res.is_err() {
        let _ = File::delete(out_path);
    }
    res
}

fn build_tar_gz_package(
    out_path: &PathBuf,
    root_dir: &str,
    items: &[ArchiveItem],
) -> Result<(), String> {
    let out_file = File::create(out_path).map_err(|e| {
        format!(
            "TAR.GZ ファイルを作成できません ({}): {e}",
            out_path.as_str()
        )
    })?;
    let buffered = BufWriter::new(out_file);
    let mut gz = GZipStream::with_level(buffered, CompressionLevel::Optimal);

    {
        let mut writer = TarWriter::with_format(&mut gz, TarFormat::Pax);
        let dir_name = format!("{root_dir}/");
        let mut dir_entry = TarEntry::new(TarEntryType::Directory, dir_name.as_str())
            .map_err(|e| format!("TAR ディレクトリエントリ作成失敗 ({dir_name}): {e}"))?;
        dir_entry.set_mode(TAR_DIR_MODE);
        writer
            .write_entry(&dir_entry)
            .map_err(|e| format!("TAR ディレクトリエントリ書込失敗 ({dir_name}): {e}"))?;

        for item in items {
            let meta = File::metadata(&item.disk_path).map_err(|e| {
                format!(
                    "格納元メタデータを取得できません ({}): {e}",
                    item.disk_path.as_str()
                )
            })?;
            let mode = if item.executable {
                TAR_FILE_EXEC_MODE
            } else {
                TAR_FILE_NORMAL_MODE
            };
            let mut entry = TarEntry::new(TarEntryType::RegularFile, item.entry_name.as_str())
                .map_err(|e| format!("TAR エントリ作成失敗 ({}): {e}", item.entry_name))?;
            entry.set_mode(mode);
            entry.set_modified_time(meta.modified());
            entry.set_length(meta.len());
            let mut src = File::open(&item.disk_path).map_err(|e| {
                format!(
                    "格納元ファイルを開けません ({}): {e}",
                    item.disk_path.as_str()
                )
            })?;
            writer
                .write_entry_from_reader(&entry, &mut src)
                .map_err(|e| format!("TAR エントリ書込失敗 ({}): {e}", item.entry_name))?;
        }

        let _ = writer
            .finish()
            .map_err(|e| format!("TAR 確定処理に失敗しました: {e}"))?;
    }

    let buffered = gz
        .finish()
        .map_err(|e| format!("GZip 確定処理に失敗しました: {e}"))?;
    let file = buffered
        .into_inner()
        .map_err(|e| format!("TAR.GZ バッファフラッシュに失敗しました: {e}"))?;
    file.sync_all()
        .map_err(|e| format!("TAR.GZ 同期書込に失敗しました: {e}"))?;
    Ok(())
}

/// PAX TAR + GZip パッケージを生成します。
pub fn write_tar_gz_package(
    out_path: &PathBuf,
    root_dir: &str,
    items: &[ArchiveItem],
) -> Result<(), String> {
    let res = build_tar_gz_package(out_path, root_dir, items);
    if res.is_err() {
        let _ = File::delete(out_path);
    }
    res
}

/// ファイルの SHA-256 小文字 16 進文字列とバイトサイズを返します。
pub fn sha256_file_hex(path: &PathBuf) -> Result<(String, u64), String> {
    let mut file = File::open(path)
        .map_err(|e| format!("SHA-256 計測対象を開けません ({}): {e}", path.as_str()))?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; IO_BUF_SIZE];
    let mut total_len: u64 = 0;

    loop {
        let n = loop {
            match file.read(&mut buf) {
                Ok(n) => break n,
                Err(err) if err.kind() == IoErrorKind::Interrupted => continue,
                Err(err) => {
                    return Err(format!(
                        "SHA-256 計測読込に失敗しました ({}): {err}",
                        path.as_str()
                    ));
                }
            }
        };
        if n == 0 {
            break;
        }
        let Some(chunk) = buf.get(..n) else {
            return Err(String::from("内部バッファ範囲計算エラー"));
        };
        hasher.update(chunk);
        total_len = total_len
            .checked_add(n as u64)
            .ok_or_else(|| format!("ファイルサイズが u64 上限を超えました: {}", path.as_str()))?;
    }

    let digest = hasher.finalize();
    Ok((Convert::to_hex_string_lower(&digest), total_len))
}
