use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use dotrs::System::Console;
use dotrs::System::Diagnostics::{ProcessStartInfo, Stdio};
use dotrs::System::IO::{File, PathBuf};

const FORBIDDEN_LINK_TOKENS: [&str; 6] = [
    "ws2_32",
    "secur32",
    "crypt32",
    "ncrypt",
    "libssl",
    "libcrypto",
];

fn contains_ignore_ascii_case(haystack: &str, needle: &str) -> bool {
    let h = haystack.as_bytes();
    let n = needle.as_bytes();
    if n.is_empty() {
        return true;
    }
    if n.len() > h.len() {
        return false;
    }
    let limit = h.len().saturating_sub(n.len());
    let mut start = 0usize;
    while start <= limit {
        let end = start.saturating_add(n.len());
        if let Some(sub) = h.get(start..end)
            && sub.eq_ignore_ascii_case(n)
        {
            return true;
        }
        start = start.saturating_add(1);
    }
    false
}

fn check_forbidden_libs(label: &str, bin_name: &str, libs: &[String]) -> Result<(), String> {
    if libs.is_empty() {
        return Err(format!(
            "[{label}] {bin_name}: インポート／NEEDED ライブラリが 1 件も検出されませんでした"
        ));
    }

    let mut violations: Vec<String> = Vec::new();
    for lib in libs {
        for token in FORBIDDEN_LINK_TOKENS {
            if contains_ignore_ascii_case(lib, token) {
                violations.push(format!("{lib} (一致トークン: {token})"));
                break;
            }
        }
    }

    Console::write_line(&format!(
        "[{label}] {bin_name} インポート一覧 ({} 件): {}",
        libs.len(),
        libs.join(", ")
    ));

    if !violations.is_empty() {
        return Err(format!(
            "[{label}] {bin_name}: 禁止ネイティブライブラリのリンクが検出されました: {}",
            violations.join(", ")
        ));
    }

    Console::write_line(&format!(
        "[{label}] [PASS] Native Link Audit: 禁止ライブラリ 0 件"
    ));
    Ok(())
}

fn resolve_llvm_readobj() -> String {
    if let Ok(out) = ProcessStartInfo::new("rustc")
        .arg("--print")
        .arg("sysroot")
        .stdin(Stdio::Null)
        .stdout(Stdio::Piped)
        .stderr(Stdio::Piped)
        .create_no_window(true)
        .output()
        && out.success()
    {
        let sysroot = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if !sysroot.is_empty() {
            let candidate = PathBuf::from(sysroot)
                .join("lib")
                .join("rustlib")
                .join("x86_64-pc-windows-msvc")
                .join("bin")
                .join("llvm-readobj.exe");
            if File::exists(&candidate) {
                return candidate.into_string();
            }
        }
    }
    String::from("llvm-readobj.exe")
}

/// `llvm-readobj --coff-imports` の出力テキストから DLL 名一覧を抽出します。
pub fn parse_coff_imports(output: &str) -> Vec<String> {
    let mut libs: Vec<String> = Vec::new();
    let mut in_import_block = false;
    for raw_line in output.lines() {
        let line = raw_line.trim();
        if line == "Import {" || line == "DelayImport {" {
            in_import_block = true;
            continue;
        }
        if in_import_block && line == "}" {
            in_import_block = false;
            continue;
        }
        if in_import_block
            && let Some(rest) = line.strip_prefix("Name:")
        {
            let name = rest.trim();
            if !name.is_empty() && !libs.iter().any(|existing| existing == name) {
                libs.push(String::from(name));
            }
        }
    }
    libs
}

/// `readelf -d` の出力テキストから `(NEEDED)` 共有ライブラリ名一覧を抽出します。
pub fn parse_readelf_needed(output: &str) -> Vec<String> {
    let mut libs: Vec<String> = Vec::new();
    for raw_line in output.lines() {
        if !raw_line.contains("(NEEDED)") {
            continue;
        }
        let Some(open_idx) = raw_line.rfind('[') else {
            continue;
        };
        let Some(close_idx) = raw_line.rfind(']') else {
            continue;
        };
        let start = open_idx.saturating_add(1);
        if start < close_idx
            && let Some(name) = raw_line.get(start..close_idx)
        {
            let trimmed = name.trim();
            if !trimmed.is_empty() && !libs.iter().any(|existing| existing == trimmed) {
                libs.push(String::from(trimmed));
            }
        }
    }
    libs
}

/// Windows PE 実行ファイルのインポート DLL を監査します。
pub fn audit_windows_pe(
    label: &str,
    bin_name: &str,
    bin_path: &PathBuf,
) -> Result<Vec<String>, String> {
    let tool = resolve_llvm_readobj();
    let out = ProcessStartInfo::new(&tool)
        .arg("--coff-imports")
        .arg(bin_path.as_str())
        .stdin(Stdio::Null)
        .stdout(Stdio::Piped)
        .stderr(Stdio::Piped)
        .create_no_window(true)
        .output()
        .map_err(|e| format!("[{label}] {tool} の起動に失敗しました: {e}"))?;

    if !out.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(format!(
            "[{label}] {tool} --coff-imports が失敗しました (code={}): {}",
            out.exit_code(),
            stderr.trim()
        ));
    }

    let stdout = String::from_utf8_lossy(&out.stdout);
    let libs = parse_coff_imports(&stdout);
    check_forbidden_libs(label, bin_name, &libs)?;
    Ok(libs)
}

/// `readelf -d` 出力を解析して Linux ELF バイナリの禁止リンクを監査します。
pub fn audit_readelf_output(
    label: &str,
    bin_name: &str,
    stdout: &str,
) -> Result<Vec<String>, String> {
    let libs = parse_readelf_needed(stdout);
    check_forbidden_libs(label, bin_name, &libs)?;
    Ok(libs)
}

/// ホスト Linux 環境で直接 `readelf -d` を実行して ELF バイナリを監査します。
pub fn audit_linux_elf_local(
    label: &str,
    bin_name: &str,
    bin_path: &PathBuf,
) -> Result<Vec<String>, String> {
    let out = ProcessStartInfo::new("readelf")
        .arg("-d")
        .arg(bin_path.as_str())
        .env("LC_ALL", "C")
        .stdin(Stdio::Null)
        .stdout(Stdio::Piped)
        .stderr(Stdio::Piped)
        .output()
        .map_err(|e| format!("[{label}] readelf の起動に失敗しました: {e}"))?;

    if !out.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(format!(
            "[{label}] readelf -d が失敗しました (code={}): {}",
            out.exit_code(),
            stderr.trim()
        ));
    }

    let stdout = String::from_utf8_lossy(&out.stdout);
    audit_readelf_output(label, bin_name, &stdout)
}
