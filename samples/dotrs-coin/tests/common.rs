use alloc::format;
use alloc::string::{String, ToString};
use dotrs::System::Diagnostics::{Process, ProcessOutput, ProcessStartInfo, Stdio};
use dotrs::System::Environment;
use dotrs::System::IO::{BufRead, BufReader, File, PathBuf};
use dotrs::System::TimeSpan;

pub const DEFAULT_PASSPHRASE: &str = "dotrs-coin-e2e-pass!";
pub const WRONG_PASSPHRASE: &str = "wrong-passphrase-xyz";
pub const MIN_RELAY_FEE_STR: &str = "1000";
pub const MIN_NEW_ACCOUNT_STR: &str = "100000";
pub const SUB_MIN_FEE_STR: &str = "999";
pub const SUB_MIN_NEW_ACC_STR: &str = "99999";
pub const SEND_LARGE_STR: &str = "10000000000";
pub const SEND_MID_STR: &str = "5000000000";
pub const SEND_SMALL_STR: &str = "2000000000";
pub const OVER_BALANCE_STR: &str = "9000000000000000";
pub const DC1_ADDRESS_LEN: usize = 53;
pub const STARTUP_BANNER_LINES: usize = 5;
pub const WAIT_STOP_TIMEOUT_SECS: i64 = 10;

pub fn resolve_coin_binary() -> Result<PathBuf, String> {
    if let Some(val) = Environment::get_var("DOTRS_COIN_BIN")
        && !val.is_empty()
    {
        return Ok(PathBuf::from(val));
    }
    if let Some(val) = option_env!("CARGO_BIN_EXE_dotrs-coin")
        && !val.is_empty()
    {
        return Ok(PathBuf::from(val));
    }
    let exe_name = if Environment::is_windows() {
        "dotrs-coin.exe"
    } else {
        "dotrs-coin"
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
        "dotrs-coin 実行バイナリのパスを解決できませんでした",
    ))
}

pub fn run_coin(bin: &PathBuf, args: &[&str]) -> Result<ProcessOutput, String> {
    let mut psi = ProcessStartInfo::new(bin.as_str())
        .stdin(Stdio::Null)
        .stdout(Stdio::Piped)
        .stderr(Stdio::Piped)
        .create_no_window(true);
    for arg in args {
        psi = psi.arg(*arg);
    }
    psi.output()
        .map_err(|e| format!("dotrs-coin の起動に失敗しました: {e}"))
}

pub fn require_exit(
    bin: &PathBuf,
    args: &[&str],
    expected: i32,
    ctx: &str,
) -> Result<ProcessOutput, String> {
    let out = run_coin(bin, args)?;
    if out.exit_code() != expected {
        let stdout = String::from_utf8_lossy(&out.stdout);
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(format!(
            "{ctx}: 終了コード不一致 (expected={expected}, actual={}) args={:?}\nstdout={}\nstderr={}",
            out.exit_code(),
            args,
            stdout.trim(),
            stderr.trim()
        ));
    }
    Ok(out)
}

pub fn require_failure(bin: &PathBuf, args: &[&str], ctx: &str) -> Result<ProcessOutput, String> {
    let out = run_coin(bin, args)?;
    if out.exit_code() == 0 {
        let stdout = String::from_utf8_lossy(&out.stdout);
        return Err(format!(
            "{ctx}: 失敗が期待されましたが終了コード 0 で成功しました args={:?}\nstdout={}",
            args,
            stdout.trim()
        ));
    }
    Ok(out)
}

pub fn ensure_true(cond: bool, msg: &str) -> Result<(), String> {
    if cond { Ok(()) } else { Err(String::from(msg)) }
}

pub fn ensure_eq_str(actual: &str, expected: &str, label: &str) -> Result<(), String> {
    if actual == expected {
        Ok(())
    } else {
        Err(format!(
            "{label}: 不一致 (expected='{expected}', actual='{actual}')"
        ))
    }
}

pub fn parse_kv(text: &str, key: &str) -> Result<String, String> {
    for line in text.lines() {
        let trimmed = line.trim();
        if let Some((k, v)) = trimmed.split_once('=')
            && k == key
        {
            return Ok(String::from(v));
        }
    }
    Err(format!("出力にキー '{key}' が見つかりません:\n{text}"))
}

pub fn out_text(out: &ProcessOutput) -> String {
    String::from_utf8_lossy(&out.stdout).to_string()
}

pub fn keygen_wallet(
    bin: &PathBuf,
    scheme: &str,
    wallet_path: &PathBuf,
    passphrase: &str,
) -> Result<String, String> {
    let out = require_exit(
        bin,
        &[
            "keygen",
            "--scheme",
            scheme,
            "--out",
            wallet_path.as_str(),
            "--passphrase",
            passphrase,
        ],
        0,
        "keygen 実行",
    )?;
    let text = out_text(&out);
    let addr = parse_kv(&text, "address")?;
    ensure_eq_str(&parse_kv(&text, "scheme")?, scheme, "keygen scheme")?;
    Ok(addr)
}

pub fn flip_last_byte(path: &PathBuf) -> Result<(), String> {
    let mut data = File::read_all_bytes(path).map_err(|e| format!("改ざん用読込失敗: {e}"))?;
    let last = data
        .last_mut()
        .ok_or_else(|| String::from("対象ファイルが空です"))?;
    *last ^= 0xFF;
    File::write_all_bytes(path, &data).map_err(|e| format!("改ざん用書込失敗: {e}"))
}

/// バックグラウンド起動した `dotrs-coin node` 子プロセスを確実に回収する RAII ガードです。
pub struct NodeProcGuard {
    child: Option<Process>,
    listen_addr: String,
    initial_height: String,
    initial_tip: String,
}

impl NodeProcGuard {
    pub fn start(bin: &PathBuf, extra_args: &[&str]) -> Result<Self, String> {
        let mut psi = ProcessStartInfo::new(bin.as_str())
            .arg("node")
            .arg("--listen")
            .arg("127.0.0.1:0")
            .stdin(Stdio::Null)
            .stdout(Stdio::Piped)
            .stderr(Stdio::Piped)
            .create_no_window(true)
            .kill_on_parent_exit(true);
        for arg in extra_args {
            psi = psi.arg(*arg);
        }
        let mut child = psi
            .start()
            .map_err(|e| format!("node プロセス起動失敗: {e}"))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| String::from("node stdout パイプ取得失敗"))?;
        let mut reader = BufReader::new(stdout);
        let mut banner = String::new();
        for _ in 0..STARTUP_BANNER_LINES {
            let mut line = String::new();
            let n = reader
                .read_line(&mut line)
                .map_err(|e| format!("node 起動バナー読取失敗: {e}"))?;
            if n == 0 {
                break;
            }
            banner.push_str(&line);
        }
        if !banner.contains("listening=") {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!(
                "node 起動バナーに listening= が含まれていません:\n{banner}"
            ));
        }
        let listen_addr = parse_kv(&banner, "listening")?;
        let initial_height = parse_kv(&banner, "height")?;
        let initial_tip = parse_kv(&banner, "tip")?;
        Ok(Self {
            child: Some(child),
            listen_addr,
            initial_height,
            initial_tip,
        })
    }

    pub fn addr(&self) -> &str {
        &self.listen_addr
    }

    pub fn initial_height(&self) -> &str {
        &self.initial_height
    }

    pub fn initial_tip(&self) -> &str {
        &self.initial_tip
    }

    pub fn stop_gracefully(mut self, bin: &PathBuf) -> Result<(), String> {
        let out = require_exit(bin, &["stop", "--rpc", &self.listen_addr], 0, "node stop")?;
        ensure_eq_str(&parse_kv(&out_text(&out), "stopped")?, "true", "stopped")?;
        if let Some(mut child) = self.child.take() {
            let status = child
                .wait_timeout(TimeSpan::from_secs(WAIT_STOP_TIMEOUT_SECS))
                .map_err(|e| format!("node 終了待機失敗: {e}"))?;
            match status {
                Some(st) => {
                    ensure_true(st.success(), &format!("node が異常終了しました: {st:?}"))?;
                }
                None => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(String::from("node がタイムアウトまでに停止しませんでした"));
                }
            }
        }
        Ok(())
    }
}

impl Drop for NodeProcGuard {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

/// バックグラウンド実行した CLI 子プロセスを確実に回収する RAII ガードです。
pub struct BgCoinProc {
    child: Option<Process>,
}

impl BgCoinProc {
    pub fn start(bin: &PathBuf, args: &[&str]) -> Result<Self, String> {
        let mut psi = ProcessStartInfo::new(bin.as_str())
            .stdin(Stdio::Null)
            .stdout(Stdio::Piped)
            .stderr(Stdio::Piped)
            .create_no_window(true)
            .kill_on_parent_exit(true);
        for arg in args {
            psi = psi.arg(*arg);
        }
        let child = psi
            .start()
            .map_err(|e| format!("バックグラウンド dotrs-coin の起動に失敗しました: {e}"))?;
        Ok(Self { child: Some(child) })
    }

    pub fn wait_exit_zero(mut self, ctx: &str) -> Result<ProcessOutput, String> {
        let child = self
            .child
            .take()
            .ok_or_else(|| format!("{ctx}: 子プロセスは既に回収済みです"))?;
        let out = child
            .wait_with_output()
            .map_err(|e| format!("{ctx}: 出力回収に失敗しました: {e}"))?;
        if out.exit_code() != 0 {
            let stdout = String::from_utf8_lossy(&out.stdout);
            let stderr = String::from_utf8_lossy(&out.stderr);
            return Err(format!(
                "{ctx}: 終了コード不一致 (expected=0, actual={})\nstdout={}\nstderr={}",
                out.exit_code(),
                stdout.trim(),
                stderr.trim()
            ));
        }
        Ok(out)
    }
}

impl Drop for BgCoinProc {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}
