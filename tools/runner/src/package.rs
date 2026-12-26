use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use dotrs::System::Console;
use dotrs::System::Diagnostics::{ProcessStartInfo, Stdio, Stopwatch};
use dotrs::System::Environment;
use dotrs::System::IO::{Directory, File, IoErrorKind, PathBuf, Read};

use crate::SampleSpec;
use crate::archive::{ArchiveItem, sha256_file_hex, write_tar_gz_package, write_zip_package};
use crate::audit::{audit_readelf_output, audit_windows_pe};
use crate::wsl::{
    WSL_TARGET_ROOT, format_secs, load_wsl_config, shell_single_quote, windows_path_to_wsl,
    wsl_run_sh,
};

const DEFAULT_RELEASE_TAG: &str = "v0.2.0";
const WIN_TRIPLE: &str = "x86_64-pc-windows-msvc";
const LINUX_GNU_TRIPLE: &str = "x86_64-unknown-linux-gnu";
const LINUX_MUSL_TRIPLE: &str = "x86_64-unknown-linux-musl";
const COIN_SAMPLE_NAME: &str = "dotrs-coin";
const BOOTSTRAP_FILENAME: &str = "mainnet-bootstrap.dccb";
const CHECKSUMS_FILENAME: &str = "SHA256SUMS.txt";
const ELF_MAGIC: [u8; 4] = [0x7F, b'E', b'L', b'F'];

/// リリースパッケージ生成オプションです。
pub struct PackageOptions {
    pub show_help: bool,
    pub tag: String,
    pub out_dir: Option<PathBuf>,
    pub sample_filters: Vec<String>,
}

fn validate_tag(tag: &str) -> Result<(), String> {
    if tag.is_empty() {
        return Err(String::from("--tag の値が空です"));
    }
    if tag.contains('/') || tag.contains('\\') || tag.contains("..") {
        return Err(format!(
            "--tag に許可されていないパス文字が含まれています: {tag}"
        ));
    }
    if tag.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err(format!(
            "--tag に制御文字または空白を含めることはできません: {tag}"
        ));
    }
    Ok(())
}

/// `--package-release` 以降の CLI 引数を解析します。
pub fn parse_package_args(args: &[String]) -> Result<PackageOptions, String> {
    let mut tag = String::from(DEFAULT_RELEASE_TAG);
    let mut out_dir: Option<PathBuf> = None;
    let mut sample_filters: Vec<String> = Vec::new();
    let mut show_help = false;

    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "-h" | "--help" => {
                show_help = true;
            }
            "--tag" => {
                let Some(val) = iter.next() else {
                    return Err(String::from("--tag にはタグ名の指定が必要です"));
                };
                validate_tag(val)?;
                tag = val.clone();
            }
            "--out-dir" => {
                let Some(val) = iter.next() else {
                    return Err(String::from(
                        "--out-dir には出力先ディレクトリの指定が必要です",
                    ));
                };
                if val.is_empty() {
                    return Err(String::from("--out-dir の値が空です"));
                }
                out_dir = Some(PathBuf::from(val.as_str()));
            }
            other if other.starts_with('-') => {
                return Err(format!(
                    "不明な --package-release オプションが指定されました: {other}"
                ));
            }
            sample_name => {
                sample_filters.push(String::from(sample_name));
            }
        }
    }

    Ok(PackageOptions {
        show_help,
        tag,
        out_dir,
        sample_filters,
    })
}

/// `--package-release` のヘルプ文字列を返します。
pub fn package_help_text() -> &'static str {
    "使用方法:\n  cargo package-release [--tag <TAG>] [--out-dir <DIR>] [<SAMPLE>...]\n\nオプション:\n  --tag <TAG>       リリースバージョンタグ（既定: v0.2.0）\n  --out-dir <DIR>   配布アセット出力先（既定: target/release-dist/<TAG>）\n  -h, --help        このヘルプを表示\n"
}

fn resolve_release_binary_path(sample_dir: &PathBuf, bin_name: &str, exe_ext: &str) -> PathBuf {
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
    base.join("release").join(format!("{bin_name}{exe_ext}"))
}

fn verify_elf_magic(path: &PathBuf) -> Result<(), String> {
    let mut file = File::open(path).map_err(|e| {
        format!(
            "ELF 検証のためファイルを開けません ({}): {e}",
            path.as_str()
        )
    })?;
    let mut magic = [0u8; 4];
    let mut filled = 0usize;
    while filled < magic.len() {
        let Some(dst) = magic.get_mut(filled..) else {
            break;
        };
        let n = match file.read(dst) {
            Ok(n) => n,
            Err(err) if err.kind() == IoErrorKind::Interrupted => continue,
            Err(err) => {
                return Err(format!(
                    "ELF マジック読込に失敗しました ({}): {err}",
                    path.as_str()
                ));
            }
        };
        if n == 0 {
            break;
        }
        filled = filled.saturating_add(n);
    }
    if filled < ELF_MAGIC.len() || magic != ELF_MAGIC {
        return Err(format!(
            "ELF マジックが不正です ({}): 先頭 4 バイトが ELF ではありません",
            path.as_str()
        ));
    }
    Ok(())
}

fn build_archive_items(
    root_dir: &str,
    bin_path: &PathBuf,
    bin_filename: &str,
    license_path: &PathBuf,
    readme_path: &PathBuf,
    coin_bootstrap: Option<&PathBuf>,
) -> Vec<ArchiveItem> {
    let mut items = vec![
        ArchiveItem {
            disk_path: bin_path.clone(),
            entry_name: format!("{root_dir}/{bin_filename}"),
            executable: true,
        },
        ArchiveItem {
            disk_path: license_path.clone(),
            entry_name: format!("{root_dir}/LICENSE"),
            executable: false,
        },
        ArchiveItem {
            disk_path: readme_path.clone(),
            entry_name: format!("{root_dir}/README.md"),
            executable: false,
        },
    ];
    if let Some(bs_path) = coin_bootstrap {
        items.push(ArchiveItem {
            disk_path: bs_path.clone(),
            entry_name: format!("{root_dir}/{BOOTSTRAP_FILENAME}"),
            executable: false,
        });
    }
    items
}

fn package_windows_sample(
    sample: &SampleSpec,
    sample_dir: &PathBuf,
    tag: &str,
    dist_dir: &PathBuf,
    license_path: &PathBuf,
    readme_path: &PathBuf,
    coin_bootstrap: Option<&PathBuf>,
) -> Result<String, String> {
    Console::write_line(&format!("--- [Release / Windows MSVC] {} ---", sample.name));
    let sw = Stopwatch::start_new();
    let out = ProcessStartInfo::new("cargo")
        .arg("build")
        .arg("--release")
        .arg("--bin")
        .arg(sample.bin_name)
        .working_dir(sample_dir)
        .stdin(Stdio::Null)
        .stdout(Stdio::Piped)
        .stderr(Stdio::Piped)
        .create_no_window(true)
        .output()
        .map_err(|e| format!("[Windows MSVC] release build 起動失敗: {e}"))?;
    let elapsed_ms = sw.elapsed_millis();
    if !out.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(format!(
            "[Windows MSVC] {} release build 失敗 (code={}):\n{}",
            sample.name,
            out.exit_code(),
            stderr.trim()
        ));
    }
    Console::write_line(&format!(
        "[Windows MSVC] {} release ビルド完了: {} 秒",
        sample.name,
        format_secs(elapsed_ms)
    ));

    let win_bin = resolve_release_binary_path(sample_dir, sample.bin_name, ".exe");
    if !File::exists(&win_bin) {
        return Err(format!(
            "[Windows MSVC] リリースバイナリが見つかりません: {}",
            win_bin.as_str()
        ));
    }
    let _ = audit_windows_pe(
        "Windows MSVC (release)",
        sample.bin_name,
        &win_bin,
        sample.link_policy,
    )?;

    let root_dir = format!("{}-{tag}-{WIN_TRIPLE}", sample.name);
    let archive_name = format!("{root_dir}.zip");
    let bin_filename = format!("{}.exe", sample.bin_name);
    let items = build_archive_items(
        &root_dir,
        &win_bin,
        &bin_filename,
        license_path,
        readme_path,
        coin_bootstrap,
    );
    let out_path = dist_dir.join(&archive_name);
    write_zip_package(&out_path, &root_dir, &items)?;
    Console::write_line(&format!("[生成] {archive_name}"));
    Ok(archive_name)
}

#[allow(clippy::too_many_arguments)]
fn package_wsl_sample(
    distro: &str,
    label: &str,
    triple: &str,
    sample: &SampleSpec,
    sample_dir: &PathBuf,
    tag: &str,
    dist_dir: &PathBuf,
    stage_dir: &PathBuf,
    license_path: &PathBuf,
    readme_path: &PathBuf,
    coin_bootstrap: Option<&PathBuf>,
) -> Result<String, String> {
    Console::write_line(&format!("--- [Release / {label}] {} ---", sample.name));
    let sample_dir_wsl = windows_path_to_wsl(sample_dir.as_str());
    let target_dir_wsl = format!("{WSL_TARGET_ROOT}/{}", sample.name);
    let release_bin_wsl = format!("{target_dir_wsl}/release/{}", sample.bin_name);

    let q_dir = shell_single_quote(&sample_dir_wsl);
    let q_target = shell_single_quote(&target_dir_wsl);
    let q_bin = shell_single_quote(sample.bin_name);
    let q_release_bin = shell_single_quote(&release_bin_wsl);

    let build_script = format!(
        "export PATH=\"$HOME/.cargo/bin:/usr/local/bin:$PATH\" && cd {q_dir} && CARGO_TARGET_DIR={q_target} cargo build --release --bin {q_bin}"
    );
    let sw = Stopwatch::start_new();
    let build_out = wsl_run_sh(distro, &build_script)?;
    let elapsed_ms = sw.elapsed_millis();
    if !build_out.success() {
        let stderr = String::from_utf8_lossy(&build_out.stderr);
        return Err(format!(
            "[{label}] {} release build 失敗 (code={}):\n{}",
            sample.name,
            build_out.exit_code(),
            stderr.trim()
        ));
    }
    Console::write_line(&format!(
        "[{label}] {} release ビルド完了: {} 秒",
        sample.name,
        format_secs(elapsed_ms)
    ));

    let audit_script = format!("LC_ALL=C readelf -d {q_release_bin}");
    let audit_out = wsl_run_sh(distro, &audit_script)?;
    if !audit_out.success() {
        let stderr = String::from_utf8_lossy(&audit_out.stderr);
        return Err(format!(
            "[{label}] readelf -d 実行失敗 (code={}): {}",
            audit_out.exit_code(),
            stderr.trim()
        ));
    }
    let audit_stdout = String::from_utf8_lossy(&audit_out.stdout);
    let _ = audit_readelf_output(
        &format!("{label} (release)"),
        sample.bin_name,
        &audit_stdout,
        sample.link_policy,
    )?;

    let triple_stage_dir = stage_dir.join(triple);
    Directory::create_all(&triple_stage_dir).map_err(|e| {
        format!(
            "ステージングディレクトリ作成失敗 ({}): {e}",
            triple_stage_dir.as_str()
        )
    })?;
    let stage_bin = triple_stage_dir.join(sample.bin_name);
    let stage_bin_wsl = windows_path_to_wsl(stage_bin.as_str());
    let q_stage_bin = shell_single_quote(&stage_bin_wsl);

    let copy_script = format!("cp -f {q_release_bin} {q_stage_bin}");
    let copy_out = wsl_run_sh(distro, &copy_script)?;
    if !copy_out.success() {
        let stderr = String::from_utf8_lossy(&copy_out.stderr);
        return Err(format!(
            "[{label}] リリースバイナリのステージングコピー失敗 (code={}): {}",
            copy_out.exit_code(),
            stderr.trim()
        ));
    }
    verify_elf_magic(&stage_bin)?;

    let root_dir = format!("{}-{tag}-{triple}", sample.name);
    let archive_name = format!("{root_dir}.tar.gz");
    let items = build_archive_items(
        &root_dir,
        &stage_bin,
        sample.bin_name,
        license_path,
        readme_path,
        coin_bootstrap,
    );
    let out_path = dist_dir.join(&archive_name);
    write_tar_gz_package(&out_path, &root_dir, &items)?;
    Console::write_line(&format!("[生成] {archive_name}"));
    Ok(archive_name)
}

/// 3 環境リリースビルド・非リンク監査・配布アーカイブおよび `SHA256SUMS.txt` を生成します。
pub fn run_package_release(
    repo_root: &PathBuf,
    samples: &[&'static SampleSpec],
    opts: &PackageOptions,
) -> Result<(), String> {
    if !Environment::is_windows() {
        return Err(String::from(
            "--package-release は Windows ホスト環境（WSL2 Debian / Alpine 連携）で実行してください",
        ));
    }

    let cfg = load_wsl_config(repo_root);
    let license_path = repo_root.join("LICENSE");
    if !File::exists(&license_path) {
        return Err(format!(
            "LICENSE ファイルが見つかりません: {}",
            license_path.as_str()
        ));
    }
    let coin_bootstrap_path = repo_root
        .join("samples")
        .join(COIN_SAMPLE_NAME)
        .join(BOOTSTRAP_FILENAME);
    if !File::exists(&coin_bootstrap_path) {
        return Err(format!(
            "ブートストラップファイルが見つかりません: {}",
            coin_bootstrap_path.as_str()
        ));
    }

    let dist_dir = match &opts.out_dir {
        Some(dir) => dir.clone(),
        None => repo_root
            .join("target")
            .join("release-dist")
            .join(&opts.tag),
    };
    let stage_dir = repo_root
        .join("target")
        .join("release-staging")
        .join(&opts.tag);
    Directory::create_all(&dist_dir).map_err(|e| {
        format!(
            "出力先ディレクトリを作成できません ({}): {e}",
            dist_dir.as_str()
        )
    })?;
    Directory::create_all(&stage_dir).map_err(|e| {
        format!(
            "ステージングディレクトリを作成できません ({}): {e}",
            stage_dir.as_str()
        )
    })?;

    let deb_label = format!("WSL Debian glibc ({})", cfg.primary_distro);
    let alp_label = format!("WSL Alpine musl ({})", cfg.musl_distro);
    let mut asset_names: Vec<String> = Vec::new();

    for sample in samples {
        let sample_dir = repo_root.join(sample.rel_dir);
        let readme_path = sample_dir.join("README.md");
        if !File::exists(&readme_path) {
            return Err(format!(
                "サンプル README.md が見つかりません: {}",
                readme_path.as_str()
            ));
        }
        let bootstrap_opt = if sample.name == COIN_SAMPLE_NAME {
            Some(&coin_bootstrap_path)
        } else {
            None
        };

        asset_names.push(package_windows_sample(
            sample,
            &sample_dir,
            &opts.tag,
            &dist_dir,
            &license_path,
            &readme_path,
            bootstrap_opt,
        )?);
        asset_names.push(package_wsl_sample(
            &cfg.primary_distro,
            &deb_label,
            LINUX_GNU_TRIPLE,
            sample,
            &sample_dir,
            &opts.tag,
            &dist_dir,
            &stage_dir,
            &license_path,
            &readme_path,
            bootstrap_opt,
        )?);
        asset_names.push(package_wsl_sample(
            &cfg.musl_distro,
            &alp_label,
            LINUX_MUSL_TRIPLE,
            sample,
            &sample_dir,
            &opts.tag,
            &dist_dir,
            &stage_dir,
            &license_path,
            &readme_path,
            bootstrap_opt,
        )?);
    }

    if samples.iter().any(|s| s.name == COIN_SAMPLE_NAME) {
        let dist_bootstrap = dist_dir.join(BOOTSTRAP_FILENAME);
        File::copy(&coin_bootstrap_path, &dist_bootstrap, true)
            .map_err(|e| format!("{BOOTSTRAP_FILENAME} のコピーに失敗しました: {e}"))?;
        asset_names.push(String::from(BOOTSTRAP_FILENAME));
        Console::write_line(&format!("[コピー] {BOOTSTRAP_FILENAME}"));
    }

    asset_names.sort();
    let mut sums_lines: Vec<String> = Vec::new();
    let mut summary_rows: Vec<(String, u64, String)> = Vec::new();
    for name in &asset_names {
        let asset_path = dist_dir.join(name);
        let (hex, size) = sha256_file_hex(&asset_path)?;
        sums_lines.push(format!("{hex}  {name}"));
        summary_rows.push((name.clone(), size, hex));
    }

    let mut sums_content = sums_lines.join("\n");
    sums_content.push('\n');
    let sums_path = dist_dir.join(CHECKSUMS_FILENAME);
    File::write_all_text(&sums_path, &sums_content)
        .map_err(|e| format!("{CHECKSUMS_FILENAME} の書込に失敗しました: {e}"))?;

    let (sums_hex, sums_size) = sha256_file_hex(&sums_path)?;
    Console::write_line("");
    Console::write_line(&format!(
        "=== リリース配布アセット生成完了 (tag={}, 出力先: {}) ===",
        opts.tag,
        dist_dir.as_str()
    ));
    for (name, size, hex) in &summary_rows {
        Console::write_line(&format!("  {hex}  {size:>10} B  {name}"));
    }
    Console::write_line(&format!(
        "  {sums_hex}  {sums_size:>10} B  {CHECKSUMS_FILENAME}"
    ));
    Console::write_line(&format!(
        "合計アセット数: {} 件（{CHECKSUMS_FILENAME} 含む）",
        summary_rows.len().saturating_add(1)
    ));
    Ok(())
}
