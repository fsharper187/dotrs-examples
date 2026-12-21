use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use dotrs::System::Diagnostics::{ProcessOutput, ProcessStartInfo, Stdio};
use dotrs::System::Environment;
use dotrs::System::IO::{Directory, File, Path, PathBuf, Write};
use dotrs_compression::System::IO::Compression::{
    CompressionLevel, ZipArchive, ZipCompressionMethod, ZipEntryOptions,
};

pub fn resolve_arc_binary() -> Result<PathBuf, String> {
    if let Some(val) = Environment::get_var("DOTRS_ARC_BIN")
        && !val.is_empty()
    {
        return Ok(PathBuf::from(val));
    }
    if let Some(val) = option_env!("CARGO_BIN_EXE_dotrs-arc")
        && !val.is_empty()
    {
        return Ok(PathBuf::from(val));
    }
    let exe_name = if Environment::is_windows() {
        "dotrs-arc.exe"
    } else {
        "dotrs-arc"
    };
    if let Ok(exe) = Environment::current_exe()
        && let Some(dir) = exe.parent()
    {
        let same_dir = dir.join(exe_name);
        if same_dir.exists() {
            return Ok(same_dir);
        }
        if let Some(parent) = dir.parent() {
            let parent_dir = parent.join(exe_name);
            if parent_dir.exists() {
                return Ok(parent_dir);
            }
        }
    }
    Err(String::from(
        "dotrs-arc 実行バイナリのパスを解決できませんでした",
    ))
}

pub fn run_arc(bin: &PathBuf, args: &[&str]) -> Result<ProcessOutput, String> {
    let mut psi = ProcessStartInfo::new(bin.as_str())
        .stdin(Stdio::Null)
        .stdout(Stdio::Piped)
        .stderr(Stdio::Piped)
        .create_no_window(true);
    for arg in args {
        psi = psi.arg(*arg);
    }
    psi.output()
        .map_err(|err| format!("dotrs-arc の起動に失敗しました: {err}"))
}

pub fn require_exit(
    bin: &PathBuf,
    args: &[&str],
    expected: i32,
    ctx: &str,
) -> Result<ProcessOutput, String> {
    let out = run_arc(bin, args)?;
    if out.exit_code() != expected {
        let stdout = String::from_utf8_lossy(&out.stdout);
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(format!(
            "{ctx}: 終了コード不一致 (expected={expected}, actual={}) args={:?}\nstdout: {}\nstderr: {}",
            out.exit_code(),
            args,
            stdout.trim(),
            stderr.trim()
        ));
    }
    Ok(out)
}

pub fn ensure_true(cond: bool, msg: &str) -> Result<(), String> {
    if cond { Ok(()) } else { Err(String::from(msg)) }
}

pub fn write_file(path: &PathBuf, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent()
        && !parent.as_str().is_empty()
    {
        Directory::create_all(parent).map_err(|e| format!("ディレクトリ作成失敗: {e}"))?;
    }
    File::write_all_bytes(path, bytes)
        .map_err(|e| format!("ファイル作成失敗 ({}): {e}", path.as_str()))
}

pub fn read_file(path: &PathBuf) -> Result<Vec<u8>, String> {
    File::read_all_bytes(path).map_err(|e| format!("ファイル読込失敗 ({}): {e}", path.as_str()))
}

pub fn check_file_eq(
    expected_path: &PathBuf,
    actual_path: &PathBuf,
    label: &str,
) -> Result<(), String> {
    let expected = read_file(expected_path)?;
    let actual = read_file(actual_path)?;
    if expected != actual {
        return Err(format!(
            "{label}: ファイル内容が一致しません (expected={} バイト, actual={} バイト)",
            expected.len(),
            actual.len()
        ));
    }
    Ok(())
}

pub fn collect_rel_files(dir: &PathBuf) -> Result<Vec<(String, Vec<u8>)>, String> {
    let root = dir.as_path();
    let walked = Directory::walk_dir(root).map_err(|e| format!("walk_dir 失敗: {e}"))?;
    let mut out: Vec<(String, Vec<u8>)> = Vec::new();
    for w in walked {
        if w.entry.is_file() {
            let rel = w
                .entry
                .path()
                .strip_prefix(root)
                .ok_or_else(|| String::from("相対パス算出失敗"))?;
            let rel_norm = rel.as_str().replace('\\', "/");
            let data = File::read_all_bytes(w.entry.path())
                .map_err(|e| format!("ファイル読込失敗 ({rel_norm}): {e}"))?;
            out.push((rel_norm, data));
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(out)
}

pub fn check_dir_eq(
    expected_dir: &PathBuf,
    actual_dir: &PathBuf,
    label: &str,
) -> Result<(), String> {
    let exp = collect_rel_files(expected_dir)?;
    let act = collect_rel_files(actual_dir)?;
    if exp.len() != act.len() {
        return Err(format!(
            "{label}: ファイル数が一致しません (expected={}, actual={})",
            exp.len(),
            act.len()
        ));
    }
    for ((ep, eb), (ap, ab)) in exp.iter().zip(act.iter()) {
        if ep != ap {
            return Err(format!(
                "{label}: ファイル名が一致しません (expected={ep}, actual={ap})"
            ));
        }
        if eb != ab {
            return Err(format!(
                "{label}: '{ep}' のバイト内容が一致しません (expected={}, actual={})",
                eb.len(),
                ab.len()
            ));
        }
    }
    Ok(())
}

pub fn make_patterned_bytes(size: usize, seed: u8) -> Vec<u8> {
    let mut out = Vec::with_capacity(size);
    let phrase = b"dotrs-arc roundtrip sample payload line! ";
    let mut i = 0usize;
    while out.len() < size {
        let b = phrase
            .get(i % phrase.len())
            .copied()
            .unwrap_or(b'x')
            .wrapping_add(seed);
        out.push(b);
        i = i.saturating_add(1);
    }
    out
}

pub fn create_single_zip_with_names(
    out_zip: &PathBuf,
    entries: &[(&str, &[u8])],
) -> Result<(), String> {
    if let Some(parent) = out_zip.parent()
        && !parent.as_str().is_empty()
    {
        Directory::create_all(parent).map_err(|e| format!("ZIP 親ディレクトリ作成失敗: {e}"))?;
    }
    let file = File::create(out_zip).map_err(|e| format!("ZIP 作成失敗: {e}"))?;
    let mut archive = ZipArchive::create(file).map_err(|e| format!("ZipArchive 作成失敗: {e}"))?;
    let opts = ZipEntryOptions::new()
        .with_method(ZipCompressionMethod::Stored)
        .with_level(CompressionLevel::NoCompression);
    for (name, data) in entries {
        let mut writer = archive
            .create_entry(name, opts)
            .map_err(|e| format!("ZIP エントリ作成失敗 ({name}): {e}"))?;
        writer
            .write_all(data)
            .map_err(|e| format!("ZIP 書込失敗 ({name}): {e}"))?;
        writer
            .finish()
            .map_err(|e| format!("ZIP エントリ確定失敗 ({name}): {e}"))?;
    }
    let _ = archive.finish().map_err(|e| format!("ZIP 確定失敗: {e}"))?;
    Ok(())
}

pub fn replace_bytes_all(buf: &mut [u8], needle: &[u8], replacement: &[u8]) -> usize {
    if needle.is_empty() || needle.len() != replacement.len() || buf.len() < needle.len() {
        return 0;
    }
    let mut count = 0usize;
    let limit = buf.len().saturating_sub(needle.len());
    let mut pos = 0usize;
    while pos <= limit {
        let end = pos.saturating_add(needle.len());
        if buf.get(pos..end) == Some(needle) {
            if let Some(slot) = buf.get_mut(pos..end) {
                slot.copy_from_slice(replacement);
            }
            count = count.saturating_add(1);
            pos = end;
        } else {
            pos = pos.saturating_add(1);
        }
    }
    count
}

pub fn read_dir_names(dir: &Path) -> Result<Vec<String>, String> {
    let entries = Directory::read_dir(dir).map_err(|e| format!("read_dir 失敗: {e}"))?;
    let mut names: Vec<String> = entries
        .into_iter()
        .map(|e| String::from(e.file_name()))
        .collect();
    names.sort();
    Ok(names)
}
