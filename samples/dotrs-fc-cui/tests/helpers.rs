use alloc::format;
use alloc::string::String;
use dotrs::System::Diagnostics::{ProcessOutput, ProcessStartInfo, Stdio};
use dotrs::System::Environment;
use dotrs::System::IO::{File, PathBuf};
use dotrs_fc_cui::domain::FcResult;

pub fn resolve_binary_path() -> Result<PathBuf, String> {
    if let Some(raw) = Environment::get_var("DOTRS_FC_CUI_BIN") {
        let p = PathBuf::from(raw.as_str());
        if File::exists(&p) {
            return Ok(p);
        }
    }
    if let Some(raw) = option_env!("CARGO_BIN_EXE_dotrs-fc-cui") {
        let p = PathBuf::from(raw);
        if File::exists(&p) {
            return Ok(p);
        }
    }
    let bin_name = if Environment::is_windows() {
        "dotrs-fc-cui.exe"
    } else {
        "dotrs-fc-cui"
    };
    if let Ok(exe) = Environment::current_exe()
        && let Some(dir) = exe.as_path().parent()
    {
        let direct = dir.join(bin_name);
        if File::exists(&direct) {
            return Ok(direct);
        }
        if let Some(parent) = dir.parent() {
            let sibling = parent.join(bin_name);
            if File::exists(&sibling) {
                return Ok(sibling);
            }
        }
    }
    Err(String::from(
        "dotrs-fc-cui バイナリパスを解決できませんでした",
    ))
}

pub fn run_bin(bin: &PathBuf, args: &[&str]) -> Result<ProcessOutput, String> {
    let mut psi = ProcessStartInfo::new(bin.as_str())
        .stdin(Stdio::Null)
        .stdout(Stdio::Piped)
        .stderr(Stdio::Piped)
        .create_no_window(true);
    for arg in args {
        psi = psi.arg(*arg);
    }
    psi.output()
        .map_err(|e| format!("サブプロセス起動に失敗しました: {e}"))
}

pub fn stdout_text(out: &ProcessOutput) -> Result<&str, String> {
    out.stdout_str()
        .map_err(|e| format!("stdout UTF-8 デコードに失敗しました: {e}"))
}

pub fn stderr_text(out: &ProcessOutput) -> Result<&str, String> {
    out.stderr_str()
        .map_err(|e| format!("stderr UTF-8 デコードに失敗しました: {e}"))
}

pub fn find_kv<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    for line in text.lines() {
        if let Some((k, v)) = line.split_once('=')
            && k.trim() == key
        {
            return Some(v.trim());
        }
    }
    None
}

pub fn ensure(cond: bool, msg: &str) -> Result<(), String> {
    if cond { Ok(()) } else { Err(String::from(msg)) }
}

pub fn write_file_checked(path: &PathBuf, data: &[u8]) -> Result<(), String> {
    File::write_all_bytes(path, data).map_err(|e| format!("ファイル書込失敗: {e}"))
}

pub fn read_file_checked(path: &PathBuf) -> Result<alloc::vec::Vec<u8>, String> {
    File::read_all_bytes(path).map_err(|e| format!("ファイル読込失敗: {e}"))
}

pub fn read_u32_le_at(bytes: &[u8], offset: usize) -> Option<u32> {
    let b0 = *bytes.get(offset)? as u32;
    let b1 = *bytes.get(offset.saturating_add(1))? as u32;
    let b2 = *bytes.get(offset.saturating_add(2))? as u32;
    let b3 = *bytes.get(offset.saturating_add(3))? as u32;
    Some(b0 | (b1 << 8) | (b2 << 16) | (b3 << 24))
}

pub fn read_u16_le_at(bytes: &[u8], offset: usize) -> Option<u16> {
    let b0 = *bytes.get(offset)? as u16;
    let b1 = *bytes.get(offset.saturating_add(1))? as u16;
    Some(b0 | (b1 << 8))
}

pub fn ppm_pixel_rgb(ppm: &[u8], x: usize, y: usize) -> Option<(u8, u8, u8)> {
    let header_len = 15usize;
    let idx = header_len.saturating_add(y.saturating_mul(256).saturating_add(x).saturating_mul(3));
    let r = *ppm.get(idx)?;
    let g = *ppm.get(idx.saturating_add(1))?;
    let b = *ppm.get(idx.saturating_add(2))?;
    Some((r, g, b))
}

#[allow(dead_code)]
pub fn _fc_result_unused(_: FcResult<()>) {}
