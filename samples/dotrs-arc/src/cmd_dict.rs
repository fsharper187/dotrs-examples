use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use dotrs::System::Console;
use dotrs::System::IO::{Directory, File, Path, PathBuf};
use dotrs_compression::System::IO::Compression::ZstdDictionary;

use crate::cli::{ArcError, DictTrainOptions, Verbosity};
use crate::format::{
    ensure_output_file_writable, resolve_logical_target_path, same_resolved_path,
};

fn collect_sample_files(
    samples: &[String],
    out_abs: &PathBuf,
) -> Result<Vec<PathBuf>, ArcError> {
    let mut files: Vec<PathBuf> = Vec::new();
    for raw in samples {
        let meta = File::symlink_metadata(raw)
            .map_err(|err| ArcError::runtime(format!("サンプルパスを参照できません ({raw}): {err}")))?;
        if meta.is_symlink() {
            continue;
        }
        if meta.is_dir() {
            let walked = Directory::walk_dir(raw)?;
            for w in walked {
                if w.entry.is_symlink() {
                    continue;
                }
                let entry_meta = w.entry.symlink_metadata()?;
                if entry_meta.is_symlink() || !entry_meta.is_file() {
                    continue;
                }
                let entry_abs = resolve_logical_target_path(w.entry.path().as_str())?;
                if same_resolved_path(&entry_abs, out_abs) {
                    continue;
                }
                files.push(w.entry.path().to_path_buf());
            }
        } else if meta.is_file() {
            let entry_abs = resolve_logical_target_path(raw)?;
            if same_resolved_path(&entry_abs, out_abs) {
                continue;
            }
            files.push(PathBuf::from(raw.as_str()));
        } else {
            return Err(ArcError::runtime(format!(
                "通常ファイルまたはディレクトリ以外のサンプルは非対応です: {raw}"
            )));
        }
    }
    files.sort_by(|a, b| a.as_str().cmp(b.as_str()));
    Ok(files)
}

/// `dict-train` サブコマンドを実行します。
pub fn run(opts: DictTrainOptions) -> Result<(), ArcError> {
    ensure_output_file_writable(&opts.out_dict, opts.force)?;
    let out_abs = resolve_logical_target_path(&opts.out_dict)?;
    let sample_paths = collect_sample_files(&opts.samples, &out_abs)?;
    if sample_paths.is_empty() {
        return Err(ArcError::runtime(
            "辞書学習に使用できるサンプルファイルが 1 件もありません",
        ));
    }

    let mut blobs: Vec<Vec<u8>> = Vec::with_capacity(sample_paths.len());
    for path in &sample_paths {
        if opts.verbosity == Verbosity::Verbose {
            Console::write_line(&format!("  sample: {}", path.as_str()));
        }
        blobs.push(File::read_all_bytes(path)?);
    }
    let slices: Vec<&[u8]> = blobs.iter().map(Vec::as_slice).collect();

    let dict = ZstdDictionary::train(&slices, opts.max_dict_size)?;
    let raw_bytes = dict.to_bytes()?;
    let dict_id = dict.dictionary_id();

    if let Some(parent) = Path::new(&opts.out_dict).parent()
        && !parent.as_str().is_empty()
    {
        Directory::create_all(parent)?;
    }
    File::write_all_bytes(&opts.out_dict, &raw_bytes)?;

    if opts.verbosity != Verbosity::Quiet {
        Console::write_line(&format!(
            "辞書作成完了: {} (Dictionary ID: {} / 0x{:08X}, {} バイト, サンプル {} 件)",
            opts.out_dict,
            dict_id,
            dict_id,
            raw_bytes.len(),
            sample_paths.len()
        ));
    }
    Ok(())
}
