use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use dotrs::System::Console;
use dotrs::System::Diagnostics::{ProcessStartInfo, Stdio, Stopwatch};
use dotrs::System::Environment;
use dotrs::System::IO::{File, PathBuf};

use crate::SampleSpec;
use crate::audit::{audit_linux_elf_local, audit_readelf_output, audit_windows_pe};

const DEFAULT_DEBIAN_DISTRO: &str = "dotrs-debian";
const DEFAULT_ALPINE_DISTRO: &str = "dotrs-alpine";
pub(crate) const WSL_TARGET_ROOT: &str = "/home/dotrs/.cache/dotrs-examples-target";

/// 1 サンプル×1 環境の計測・検証結果です。
pub struct SampleRunMetrics {
    pub env_label: String,
    pub sample_name: &'static str,
    pub bin_build_ms: i64,
    pub tests_build_ms: i64,
    pub test_run_ms: i64,
    pub pass_count: usize,
    pub imported_libs: Vec<String>,
}

/// WSL 接続設定です。
pub struct WslEnvConfig {
    pub has_env_file: bool,
    pub primary_distro: String,
    pub musl_distro: String,
}

/// ミリ秒値を小数点以下 3 桁の秒文字列へ整形します。
pub fn format_secs(ms: i64) -> String {
    let safe_ms = if ms < 0 { 0 } else { ms };
    format!("{}.{:03}", safe_ms / 1000, safe_ms % 1000)
}

/// サンプルバイナリ名からテスト注入用環境変数名（例: `DOTRS_ARC_BIN`）を生成します。
pub fn bin_env_var_name(bin_name: &str) -> String {
    let mut out = String::with_capacity(bin_name.len().saturating_add(4));
    for ch in bin_name.chars() {
        if ch == '-' {
            out.push('_');
        } else {
            out.push(ch.to_ascii_uppercase());
        }
    }
    out.push_str("_BIN");
    out
}

/// Windows パスを WSL `/mnt/<drive>/...` 形式へ変換します。
pub fn windows_path_to_wsl(win_path: &str) -> String {
    let clean = win_path.strip_prefix(r"\\?\").unwrap_or(win_path);
    let mut chars = clean.chars();
    if let (Some(drive), Some(':')) = (chars.next(), chars.next())
        && drive.is_ascii_alphabetic()
    {
        let rest = chars
            .as_str()
            .trim_start_matches(['\\', '/'])
            .replace('\\', "/");
        let lower = drive.to_ascii_lowercase();
        if rest.is_empty() {
            return format!("/mnt/{lower}");
        }
        return format!("/mnt/{lower}/{rest}");
    }
    clean.replace('\\', "/")
}

pub(crate) fn shell_single_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\"'\"'"))
}

fn skip_ws(bytes: &[u8], mut idx: usize) -> usize {
    while let Some(&b) = bytes.get(idx) {
        if matches!(b, b' ' | b'\t' | b'\r' | b'\n') {
            idx = idx.saturating_add(1);
        } else {
            break;
        }
    }
    idx
}

fn parse_json_string(src: &str, start_quote: usize) -> Option<(String, usize)> {
    let rest = src.get(start_quote..)?;
    let mut chars = rest.char_indices();
    if chars.next()?.1 != '"' {
        return None;
    }
    let mut out = String::new();
    while let Some((off, ch)) = chars.next() {
        match ch {
            '"' => return Some((out, start_quote.saturating_add(off).saturating_add(1))),
            '\\' => {
                let (_, esc) = chars.next()?;
                match esc {
                    '"' => out.push('"'),
                    '\\' => out.push('\\'),
                    '/' => out.push('/'),
                    'n' => out.push('\n'),
                    'r' => out.push('\r'),
                    't' => out.push('\t'),
                    other => out.push(other),
                }
            }
            c => out.push(c),
        }
    }
    None
}

fn find_json_field_start(obj: &str, key: &str) -> Option<usize> {
    let bytes = obj.as_bytes();
    let mut idx = skip_ws(bytes, 0);
    if bytes.get(idx) != Some(&b'{') {
        return None;
    }
    idx = idx.saturating_add(1);
    let mut depth = 1usize;
    let mut expect_key = true;

    while let Some(&b) = bytes.get(idx) {
        if depth == 1 && expect_key {
            idx = skip_ws(bytes, idx);
            match bytes.get(idx) {
                Some(&b'}') => return None,
                Some(&b'"') => {
                    let (parsed_key, after_key) = parse_json_string(obj, idx)?;
                    let colon = skip_ws(bytes, after_key);
                    if bytes.get(colon) != Some(&b':') {
                        return None;
                    }
                    let val_start = skip_ws(bytes, colon.saturating_add(1));
                    if parsed_key == key {
                        return Some(val_start);
                    }
                    idx = val_start;
                    expect_key = false;
                    continue;
                }
                _ => return None,
            }
        }
        match b {
            b'"' => {
                let (_, after_str) = parse_json_string(obj, idx)?;
                idx = after_str;
            }
            b'{' | b'[' => {
                depth = depth.saturating_add(1);
                idx = idx.saturating_add(1);
            }
            b'}' | b']' => {
                depth = depth.saturating_sub(1);
                idx = idx.saturating_add(1);
                if depth == 0 {
                    return None;
                }
            }
            b',' if depth == 1 => {
                expect_key = true;
                idx = idx.saturating_add(1);
            }
            _ => {
                idx = idx.saturating_add(1);
            }
        }
    }
    None
}

fn extract_json_string_field(obj: &str, key: &str) -> Option<String> {
    let start = find_json_field_start(obj, key)?;
    parse_json_string(obj, start).map(|(val, _)| val)
}

/// `../dotrs/target/wsl-env.json` から WSL ディストロ設定を読み込みます。
pub fn load_wsl_config(repo_root: &PathBuf) -> WslEnvConfig {
    let mut cfg = WslEnvConfig {
        has_env_file: false,
        primary_distro: String::from(DEFAULT_DEBIAN_DISTRO),
        musl_distro: String::from(DEFAULT_ALPINE_DISTRO),
    };
    let wsl_env_path = repo_root.join("../dotrs/target/wsl-env.json");
    if let Ok(raw) = File::read_all_text(&wsl_env_path) {
        cfg.has_env_file = true;
        if let Some(p) = extract_json_string_field(&raw, "primary_distro")
            && !p.is_empty()
        {
            cfg.primary_distro = p;
        }
        if let Some(m) = extract_json_string_field(&raw, "musl_distro")
            && !m.is_empty()
        {
            cfg.musl_distro = m;
        }
    } else {
        Console::write_line(
            "INFO: ../dotrs/target/wsl-env.json が未存在のため既定ディストロ (dotrs-debian / dotrs-alpine) を使用します。",
        );
    }
    cfg
}

/// `cargo test --tests --no-run` 出力から E2E テストバイナリパスを抽出します。
pub fn extract_test_executable(stderr_text: &str, stdout_text: &str) -> Option<String> {
    for source in [stderr_text, stdout_text] {
        for raw_line in source.lines() {
            let trimmed = raw_line.trim();
            let Some(after) = trimmed.strip_prefix("Executable ") else {
                continue;
            };
            let Some(open_rel) = after.find(" (") else {
                continue;
            };
            let path_start = open_rel.saturating_add(2);
            let Some(rest) = after.get(path_start..) else {
                continue;
            };
            let Some(exe_path) = rest.strip_suffix(')') else {
                continue;
            };
            let cleaned = exe_path.trim();
            if !cleaned.is_empty() {
                return Some(String::from(cleaned));
            }
        }
    }
    None
}

fn verify_test_output(
    label: &str,
    sample_name: &str,
    stdout_text: &str,
    stderr_text: &str,
    exit_code: i32,
    elapsed_ms: i64,
) -> Result<usize, String> {
    Console::write(stdout_text);
    if exit_code != 0 {
        return Err(format!(
            "[{label}] {sample_name}: テストバイナリが異常終了しました (code={exit_code})\nstderr: {}",
            stderr_text.trim()
        ));
    }
    if stdout_text.lines().any(|line| line.starts_with("FAIL:")) {
        return Err(format!(
            "[{label}] {sample_name}: 失敗したテスト項目 (FAIL:) が検出されました"
        ));
    }
    let pass_count = stdout_text
        .lines()
        .filter(|line| line.starts_with("PASS:"))
        .count();
    if pass_count == 0 {
        return Err(format!(
            "[{label}] {sample_name}: PASS: 出力が 1 件も検出されませんでした"
        ));
    }
    Console::write_line(&format!(
        "[{label}] テスト実行完了 ({sample_name}): {pass_count} 件 PASS ({} 秒)",
        format_secs(elapsed_ms)
    ));
    Ok(pass_count)
}

fn local_sample_binary_path(sample_dir: &PathBuf, bin_name: &str, exe_ext: &str) -> PathBuf {
    let base = match Environment::get_var("CARGO_TARGET_DIR") {
        Some(dir) if !dir.is_empty() => {
            let p = PathBuf::from(dir);
            if p.is_absolute() {
                p
            } else {
                sample_dir.join(&p)
            }
        }
        _ => sample_dir.join("target"),
    };
    base.join("debug").join(format!("{bin_name}{exe_ext}"))
}

fn resolve_local_test_bin_path(sample_dir: &PathBuf, raw_path: &str) -> PathBuf {
    let p = PathBuf::from(raw_path);
    if p.is_absolute() {
        p
    } else {
        sample_dir.join(&p)
    }
}

/// ローカル環境（Windows ネイティブまたは Linux ネイティブ）で 1 サンプルを検証します。
pub fn run_local_sample(
    label: &str,
    repo_root: &PathBuf,
    sample: &SampleSpec,
    is_windows: bool,
) -> Result<SampleRunMetrics, String> {
    let sample_dir = repo_root.join(sample.rel_dir);
    let exe_ext = if is_windows { ".exe" } else { "" };
    let env_key = bin_env_var_name(sample.bin_name);

    Console::write_line(&format!(
        "--- [{label}] [{0}] Phase 1/2: サンプル本体ビルド ({1}) ---",
        sample.name, sample.bin_name
    ));
    let sw_bin = Stopwatch::start_new();
    let bin_out = ProcessStartInfo::new("cargo")
        .arg("build")
        .arg("--bin")
        .arg(sample.bin_name)
        .working_dir(&sample_dir)
        .stdin(Stdio::Null)
        .stdout(Stdio::Piped)
        .stderr(Stdio::Piped)
        .create_no_window(true)
        .output()
        .map_err(|e| format!("[{label}] cargo build の起動に失敗しました: {e}"))?;
    let bin_build_ms = sw_bin.elapsed_millis();
    if !bin_out.success() {
        let stderr = String::from_utf8_lossy(&bin_out.stderr);
        return Err(format!(
            "[{label}] Phase 1 ビルドに失敗しました (code={}):\n{}",
            bin_out.exit_code(),
            stderr.trim()
        ));
    }
    Console::write_line(&format!(
        "[Phase 1: bin] ビルド完了: {} 秒",
        format_secs(bin_build_ms)
    ));

    Console::write_line(&format!(
        "--- [{label}] [{0}] Phase 2/2: 同梱 E2E テストビルド ---",
        sample.name
    ));
    let sw_tests = Stopwatch::start_new();
    let test_build_out = ProcessStartInfo::new("cargo")
        .arg("test")
        .arg("--tests")
        .arg("--no-run")
        .working_dir(&sample_dir)
        .stdin(Stdio::Null)
        .stdout(Stdio::Piped)
        .stderr(Stdio::Piped)
        .create_no_window(true)
        .output()
        .map_err(|e| format!("[{label}] cargo test --no-run の起動に失敗しました: {e}"))?;
    let tests_build_ms = sw_tests.elapsed_millis();
    let tb_stdout = String::from_utf8_lossy(&test_build_out.stdout);
    let tb_stderr = String::from_utf8_lossy(&test_build_out.stderr);
    if !test_build_out.success() {
        return Err(format!(
            "[{label}] Phase 2 テストビルドに失敗しました (code={}):\n{}",
            test_build_out.exit_code(),
            tb_stderr.trim()
        ));
    }
    Console::write_line(&format!(
        "[Phase 2: tests] ビルド完了: {} 秒",
        format_secs(tests_build_ms)
    ));

    let sample_bin = local_sample_binary_path(&sample_dir, sample.bin_name, exe_ext);
    if !File::exists(&sample_bin) {
        return Err(format!(
            "[{label}] ビルド済みサンプルバイナリが見つかりません: {}",
            sample_bin.as_str()
        ));
    }

    let sw_run = Stopwatch::start_new();
    let run_out = match extract_test_executable(&tb_stderr, &tb_stdout) {
        Some(raw_exe) => {
            let test_bin = resolve_local_test_bin_path(&sample_dir, &raw_exe);
            ProcessStartInfo::new(test_bin.as_str())
                .working_dir(&sample_dir)
                .env(&env_key, sample_bin.as_str())
                .stdin(Stdio::Null)
                .stdout(Stdio::Piped)
                .stderr(Stdio::Piped)
                .create_no_window(true)
                .output()
                .map_err(|e| format!("[{label}] テストバイナリの起動に失敗しました: {e}"))?
        }
        None => ProcessStartInfo::new("cargo")
            .arg("test")
            .arg("--tests")
            .working_dir(&sample_dir)
            .env(&env_key, sample_bin.as_str())
            .stdin(Stdio::Null)
            .stdout(Stdio::Piped)
            .stderr(Stdio::Piped)
            .create_no_window(true)
            .output()
            .map_err(|e| format!("[{label}] cargo test フォールバック起動に失敗しました: {e}"))?,
    };
    let test_run_ms = sw_run.elapsed_millis();
    let run_stdout = String::from_utf8_lossy(&run_out.stdout);
    let run_stderr = String::from_utf8_lossy(&run_out.stderr);
    let pass_count = verify_test_output(
        label,
        sample.name,
        &run_stdout,
        &run_stderr,
        run_out.exit_code(),
        test_run_ms,
    )?;

    let imported_libs = if is_windows {
        audit_windows_pe(label, sample.bin_name, &sample_bin, sample.link_policy)?
    } else {
        audit_linux_elf_local(label, sample.bin_name, &sample_bin, sample.link_policy)?
    };

    Ok(SampleRunMetrics {
        env_label: String::from(label),
        sample_name: sample.name,
        bin_build_ms,
        tests_build_ms,
        test_run_ms,
        pass_count,
        imported_libs,
    })
}

pub(crate) fn wsl_run_sh(
    distro: &str,
    script: &str,
) -> Result<dotrs::System::Diagnostics::ProcessOutput, String> {
    ProcessStartInfo::new("wsl.exe")
        .env("WSL_UTF8", "1")
        .arg("-d")
        .arg(distro)
        .arg("--")
        .arg("sh")
        .arg("-lc")
        .arg(script)
        .stdin(Stdio::Null)
        .stdout(Stdio::Piped)
        .stderr(Stdio::Piped)
        .create_no_window(true)
        .output()
        .map_err(|e| format!("wsl.exe による '{distro}' 実行に失敗しました: {e}"))
}

/// WSL 上の指定ディストリビューションで 1 サンプルを検証します。
pub fn run_wsl_sample(
    distro: &str,
    label: &str,
    has_env_file: bool,
    repo_root: &PathBuf,
    sample: &SampleSpec,
) -> Result<SampleRunMetrics, String> {
    let warmup = ProcessStartInfo::new("wsl.exe")
        .env("WSL_UTF8", "1")
        .arg("-d")
        .arg(distro)
        .arg("--")
        .arg("true")
        .stdin(Stdio::Null)
        .stdout(Stdio::Piped)
        .stderr(Stdio::Piped)
        .create_no_window(true)
        .output()
        .map_err(|e| format!("wsl.exe による '{distro}' 起動に失敗しました: {e}"))?;
    if !warmup.success() {
        let stderr = String::from_utf8_lossy(&warmup.stderr);
        if !has_env_file {
            return Err(format!(
                "../dotrs/target/wsl-env.json が未生成であり、WSL 環境 '{distro}' を起動できませんでした。\n{}",
                stderr.trim()
            ));
        }
        return Err(format!(
            "WSL 環境 '{distro}' の起動に失敗しました。\n{}",
            stderr.trim()
        ));
    }

    let sample_dir_win = repo_root.join(sample.rel_dir);
    let sample_dir_wsl = windows_path_to_wsl(sample_dir_win.as_str());
    let target_dir_wsl = format!("{WSL_TARGET_ROOT}/{}", sample.name);
    let sample_bin_wsl = format!("{target_dir_wsl}/debug/{}", sample.bin_name);
    let env_key = bin_env_var_name(sample.bin_name);

    let q_dir = shell_single_quote(&sample_dir_wsl);
    let q_target = shell_single_quote(&target_dir_wsl);
    let q_bin = shell_single_quote(sample.bin_name);

    Console::write_line(&format!(
        "--- [{label}] [{0}] Phase 1/2: サンプル本体ビルド ({1}) ---",
        sample.name, sample.bin_name
    ));
    let bin_script = format!(
        "export PATH=\"$HOME/.cargo/bin:/usr/local/bin:$PATH\" && cd {q_dir} && CARGO_TARGET_DIR={q_target} cargo build --bin {q_bin}"
    );
    let sw_bin = Stopwatch::start_new();
    let bin_out = wsl_run_sh(distro, &bin_script)?;
    let bin_build_ms = sw_bin.elapsed_millis();
    if !bin_out.success() {
        let stderr = String::from_utf8_lossy(&bin_out.stderr);
        return Err(format!(
            "[{label}] Phase 1 ビルドに失敗しました (code={}):\n{}",
            bin_out.exit_code(),
            stderr.trim()
        ));
    }
    Console::write_line(&format!(
        "[Phase 1: bin] ビルド完了: {} 秒",
        format_secs(bin_build_ms)
    ));

    Console::write_line(&format!(
        "--- [{label}] [{0}] Phase 2/2: 同梱 E2E テストビルド ---",
        sample.name
    ));
    let test_build_script = format!(
        "export PATH=\"$HOME/.cargo/bin:/usr/local/bin:$PATH\" && cd {q_dir} && CARGO_TARGET_DIR={q_target} cargo test --tests --no-run"
    );
    let sw_tests = Stopwatch::start_new();
    let test_build_out = wsl_run_sh(distro, &test_build_script)?;
    let tests_build_ms = sw_tests.elapsed_millis();
    let tb_stdout = String::from_utf8_lossy(&test_build_out.stdout);
    let tb_stderr = String::from_utf8_lossy(&test_build_out.stderr);
    if !test_build_out.success() {
        return Err(format!(
            "[{label}] Phase 2 テストビルドに失敗しました (code={}):\n{}",
            test_build_out.exit_code(),
            tb_stderr.trim()
        ));
    }
    Console::write_line(&format!(
        "[Phase 2: tests] ビルド完了: {} 秒",
        format_secs(tests_build_ms)
    ));

    let q_sample_bin = shell_single_quote(&sample_bin_wsl);
    let run_script = match extract_test_executable(&tb_stderr, &tb_stdout) {
        Some(raw_exe) => {
            let test_bin_wsl = if raw_exe.starts_with('/') {
                raw_exe
            } else {
                format!("{sample_dir_wsl}/{raw_exe}")
            };
            let q_test_bin = shell_single_quote(&test_bin_wsl);
            format!("cd {q_dir} && {env_key}={q_sample_bin} exec {q_test_bin}")
        }
        None => format!(
            "export PATH=\"$HOME/.cargo/bin:/usr/local/bin:$PATH\" && cd {q_dir} && CARGO_TARGET_DIR={q_target} {env_key}={q_sample_bin} cargo test --tests"
        ),
    };
    let sw_run = Stopwatch::start_new();
    let run_out = wsl_run_sh(distro, &run_script)?;
    let test_run_ms = sw_run.elapsed_millis();
    let run_stdout = String::from_utf8_lossy(&run_out.stdout);
    let run_stderr = String::from_utf8_lossy(&run_out.stderr);
    let pass_count = verify_test_output(
        label,
        sample.name,
        &run_stdout,
        &run_stderr,
        run_out.exit_code(),
        test_run_ms,
    )?;

    let audit_script = format!("LC_ALL=C readelf -d {q_sample_bin}");
    let audit_out = wsl_run_sh(distro, &audit_script)?;
    if !audit_out.success() {
        let stderr = String::from_utf8_lossy(&audit_out.stderr);
        return Err(format!(
            "[{label}] readelf -d の実行に失敗しました (code={}): {}",
            audit_out.exit_code(),
            stderr.trim()
        ));
    }
    let audit_stdout = String::from_utf8_lossy(&audit_out.stdout);
    let imported_libs =
        audit_readelf_output(label, sample.bin_name, &audit_stdout, sample.link_policy)?;

    Ok(SampleRunMetrics {
        env_label: String::from(label),
        sample_name: sample.name,
        bin_build_ms,
        tests_build_ms,
        test_run_ms,
        pass_count,
        imported_libs,
    })
}
