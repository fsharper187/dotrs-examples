use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use dotrs::System::Diagnostics::{ProcessOutput, ProcessStartInfo, Stdio};
use dotrs::System::Environment;
use dotrs::System::IO::Hashing::Crc32;
use dotrs::System::IO::{File, PathBuf, TempDirectory};
use dotrs_fc_core::{CpuAddr, format_hex_u32};
use dotrs_fc_step1::{RgbColor, ScreenGeometry};
use dotrs_fc_step2::Asm6502;

pub const BIN_ENV_VAR: &str = "DOTRS_FC_STEP2_BIN";
pub const EXE_NAME_WIN: &str = "dotrs-fc-step2.exe";
pub const EXE_NAME_UNIX: &str = "dotrs-fc-step2";
pub const RESET_ENTRY: CpuAddr = CpuAddr::new(0xC000);
pub const NMI_ENTRY: CpuAddr = CpuAddr::new(0xC200);
pub const ASCII_ESC_BYTE: u8 = 0x1B;

pub const SOLID_PAT1: [u8; 16] = [
    0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
];
pub const SOLID_PAT2: [u8; 16] = [
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF,
];
pub const STRIPE_TILE: [u8; 16] = [
    0xF0, 0xF0, 0xF0, 0xF0, 0xF0, 0xF0, 0xF0, 0xF0, 0xF0, 0xF0, 0xF0, 0xF0, 0xF0, 0xF0, 0xF0, 0xF0,
];

pub fn resolve_binary() -> Result<PathBuf, String> {
    if let Some(val) = Environment::get_var(BIN_ENV_VAR)
        && !val.is_empty()
    {
        return Ok(PathBuf::from(val));
    }
    if let Some(val) = option_env!("CARGO_BIN_EXE_dotrs-fc-step2")
        && !val.is_empty()
        && PathBuf::from(val).exists()
    {
        return Ok(PathBuf::from(val));
    }
    let exe_name = if Environment::is_windows() {
        EXE_NAME_WIN
    } else {
        EXE_NAME_UNIX
    };
    if let Ok(exe) = Environment::current_exe()
        && let Some(dir) = exe.parent()
    {
        let same_dir = dir.join(exe_name);
        if same_dir.exists() {
            return Ok(same_dir);
        }
        if let Some(parent) = dir.parent()
            && parent.join(exe_name).exists()
        {
            return Ok(parent.join(exe_name));
        }
    }
    Err(String::from(
        "dotrs-fc-step2 実行バイナリのパスを解決できませんでした",
    ))
}

pub fn run_cli(bin: &PathBuf, args: &[&str]) -> Result<ProcessOutput, String> {
    let mut psi = ProcessStartInfo::new(bin.as_str())
        .stdin(Stdio::Null)
        .stdout(Stdio::Piped)
        .stderr(Stdio::Piped)
        .create_no_window(true);
    for arg in args {
        psi = psi.arg(*arg);
    }
    psi.output()
        .map_err(|err| format!("dotrs-fc-step2 起動失敗: {err}"))
}

pub fn require_success(bin: &PathBuf, args: &[&str], ctx: &str) -> Result<String, String> {
    let out = run_cli(bin, args)?;
    ensure_true(
        !out.stdout.contains(&ASCII_ESC_BYTE) && !out.stderr.contains(&ASCII_ESC_BYTE),
        &format!("{ctx}: ANSI エスケープ文字が混入しています"),
    )?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    if out.exit_code() != 0 {
        return Err(format!(
            "{ctx}: 終了コードが非 0 です (actual={})\nstdout: {}\nstderr: {}",
            out.exit_code(),
            stdout.trim(),
            stderr.trim()
        ));
    }
    Ok(String::from(stdout.as_ref()))
}

pub fn require_failure(bin: &PathBuf, args: &[&str], ctx: &str) -> Result<(), String> {
    let out = run_cli(bin, args)?;
    let stderr = String::from_utf8_lossy(&out.stderr);
    ensure_true(
        out.exit_code() != 0,
        &format!("{ctx}: 異常入力で終了コード 0"),
    )?;
    ensure_true(
        !stderr.trim().is_empty(),
        &format!("{ctx}: 標準エラーが空です"),
    )
}

pub fn ensure_true(cond: bool, msg: &str) -> Result<(), String> {
    if cond { Ok(()) } else { Err(String::from(msg)) }
}

pub fn ensure_eq_str(actual: &str, expected: &str, label: &str) -> Result<(), String> {
    ensure_true(
        actual == expected,
        &format!("{label}: 不一致 (expected='{expected}', actual='{actual}')"),
    )
}

pub fn ensure_eq_rgb(actual: RgbColor, expected: RgbColor, label: &str) -> Result<(), String> {
    ensure_true(
        actual == expected,
        &format!(
            "{label}: RGB 不一致 (expected=({},{},{}), actual=({},{},{}))",
            expected.r, expected.g, expected.b, actual.r, actual.g, actual.b
        ),
    )
}

pub fn parse_kv(stdout: &str) -> BTreeMap<&str, &str> {
    stdout
        .lines()
        .filter_map(|raw| raw.trim_end_matches('\r').split_once('='))
        .collect()
}

pub fn kv_get<'a>(map: &'a BTreeMap<&'a str, &'a str>, key: &str) -> Result<&'a str, String> {
    map.get(key)
        .copied()
        .ok_or_else(|| format!("出力にキー '{key}' がありません"))
}

pub fn make_temp_dir() -> Result<TempDirectory, String> {
    TempDirectory::create().map_err(|e| format!("一時ディレクトリ作成失敗: {e}"))
}

pub fn write_temp_rom(dir: &TempDirectory, name: &str, bytes: &[u8]) -> Result<PathBuf, String> {
    let path = dir.path().join(name);
    File::write_all_bytes(&path, bytes).map_err(|e| format!("ROM 書込失敗 ({name}): {e}"))?;
    Ok(path)
}

pub fn render_to_ppm(
    bin: &PathBuf,
    rom: &PathBuf,
    ppm: &PathBuf,
    frames: &str,
    ascii: bool,
    ctx: &str,
) -> Result<(String, Vec<u8>), String> {
    let mut args = alloc::vec![
        "render",
        "--rom",
        rom.as_str(),
        "--frames",
        frames,
        "--out",
        ppm.as_str()
    ];
    if ascii {
        args.push("--ascii");
    }
    let out = require_success(bin, &args, ctx)?;
    let bytes = File::read_all_bytes(ppm).map_err(|e| format!("PPM 読込失敗: {e}"))?;
    ensure_true(
        bytes.len() == ScreenGeometry::PPM_TOTAL_BYTES,
        &format!("PPM サイズ不一致: {}", bytes.len()),
    )?;
    let header = bytes
        .get(0..ScreenGeometry::PPM_HEADER_BYTES)
        .ok_or_else(|| String::from("PPM ヘッダ取得失敗"))?;
    ensure_true(header == ScreenGeometry::PPM_HEADER, "PPM ヘッダ不正")?;
    Ok((out, bytes))
}

pub fn ppm_pixel_rgb(ppm_bytes: &[u8], x: usize, y: usize) -> Result<RgbColor, String> {
    let idx = y
        .saturating_mul(ScreenGeometry::WIDTH)
        .saturating_add(x)
        .saturating_mul(ScreenGeometry::RGB_CHANNELS);
    let base = ScreenGeometry::PPM_HEADER_BYTES.saturating_add(idx);
    let r = ppm_bytes
        .get(base)
        .copied()
        .ok_or_else(|| String::from("PPM R 範囲外"))?;
    let g = ppm_bytes
        .get(base.saturating_add(1))
        .copied()
        .ok_or_else(|| String::from("PPM G 範囲外"))?;
    let b = ppm_bytes
        .get(base.saturating_add(2))
        .copied()
        .ok_or_else(|| String::from("PPM B 範囲外"))?;
    Ok(RgbColor::new(r, g, b))
}

pub fn ppm_payload_crc32(ppm_bytes: &[u8]) -> Result<String, String> {
    let payload = ppm_bytes
        .get(ScreenGeometry::PPM_HEADER_BYTES..)
        .ok_or_else(|| String::from("PPM ペイロード取得失敗"))?;
    Ok(format_hex_u32(Crc32::hash_to_u32(payload)))
}

pub fn emit_oam_fill_ff(cb: &mut Asm6502) {
    cb.emit(&[0xA9, 0xFF, 0xA2, 0x00]);
    let loop_pc = cb.pc();
    cb.emit(&[0x9D, 0x00, 0x02, 0xE8]);
    cb.emit_branch_back(0xD0, loop_pc);
}

pub fn emit_write_oam(cb: &mut Asm6502, slot: u8, y: u8, tile: u8, attr: u8, x: u8) {
    let base = slot.saturating_mul(4);
    for (off, val) in [(0u8, y), (1, tile), (2, attr), (3, x)] {
        let addr = 0x0200u16.wrapping_add(base.wrapping_add(off) as u16);
        cb.emit(&[0xA9, val, 0x8D, addr as u8, (addr >> 8) as u8]);
    }
}
