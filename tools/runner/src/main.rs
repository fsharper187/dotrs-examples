#![no_std]
#![no_main]
#![forbid(unsafe_code)]
#![deny(warnings)]
#![allow(non_snake_case)]
#![windows_subsystem = "console"]

extern crate alloc;

mod archive;
mod audit;
mod package;
mod wsl;

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use dotrs::System::Console;
use dotrs::System::Environment;
use dotrs::System::IO::{Directory, File, Path, PathBuf};

use crate::wsl::{
    SampleRunMetrics, format_secs, load_wsl_config, run_local_sample, run_wsl_sample,
};

/// 実行バイナリに対するネイティブライブラリ非リンク監査区分です。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkAuditPolicy {
    /// 非通信サンプル（Windows / Linux とも禁止 6 ライブラリすべて 0 件）。
    OfflineZeroNet,
    /// TCP 非 TLS サンプル（Linux は禁止 6 種すべて 0 件、Windows は `ws2_32.dll` のみ許容し残り 5 種 0 件）。
    TcpNoTls,
}

/// ランナーが巡回検証する 1 サンプルの定義です。
pub struct SampleSpec {
    pub name: &'static str,
    pub rel_dir: &'static str,
    pub bin_name: &'static str,
    pub link_policy: LinkAuditPolicy,
    /// `cargo package-release` でサンプル名省略時に既定の配布対象に含めるかどうか。
    pub release_default: bool,
}

const SAMPLES: [SampleSpec; 9] = [
    SampleSpec {
        name: "dotrs-arc",
        rel_dir: "samples/dotrs-arc",
        bin_name: "dotrs-arc",
        link_policy: LinkAuditPolicy::OfflineZeroNet,
        release_default: true,
    },
    SampleSpec {
        name: "dotrs-snake",
        rel_dir: "samples/dotrs-snake",
        bin_name: "dotrs-snake",
        link_policy: LinkAuditPolicy::OfflineZeroNet,
        release_default: true,
    },
    SampleSpec {
        name: "dotrs-tetris",
        rel_dir: "samples/dotrs-tetris",
        bin_name: "dotrs-tetris",
        link_policy: LinkAuditPolicy::OfflineZeroNet,
        release_default: true,
    },
    SampleSpec {
        name: "dotrs-coin",
        rel_dir: "samples/dotrs-coin",
        bin_name: "dotrs-coin",
        link_policy: LinkAuditPolicy::TcpNoTls,
        release_default: true,
    },
    SampleSpec {
        name: "dotrs-fc-core",
        rel_dir: "samples/dotrs-fc-core",
        bin_name: "dotrs-fc-core",
        link_policy: LinkAuditPolicy::OfflineZeroNet,
        release_default: false,
    },
    SampleSpec {
        name: "dotrs-fc-step1",
        rel_dir: "samples/dotrs-fc-step1",
        bin_name: "dotrs-fc-step1",
        link_policy: LinkAuditPolicy::OfflineZeroNet,
        release_default: false,
    },
    SampleSpec {
        name: "dotrs-fc-step2",
        rel_dir: "samples/dotrs-fc-step2",
        bin_name: "dotrs-fc-step2",
        link_policy: LinkAuditPolicy::OfflineZeroNet,
        release_default: false,
    },
    SampleSpec {
        name: "dotrs-fc-cui",
        rel_dir: "samples/dotrs-fc-cui",
        bin_name: "dotrs-fc-cui",
        link_policy: LinkAuditPolicy::OfflineZeroNet,
        release_default: true,
    },
    SampleSpec {
        name: "dotrs-text-sample",
        rel_dir: "samples/dotrs-text-sample",
        bin_name: "dotrs-text-sample",
        link_policy: LinkAuditPolicy::OfflineZeroNet,
        release_default: true,
    },
];

fn search_repo_root(start: Path<'_>) -> Option<PathBuf> {
    let mut cur: Option<Path<'_>> = Some(start);
    for _ in 0..8 {
        let p = cur?;
        let runner_manifest = p.join("tools").join("runner").join("Cargo.toml");
        let samples_dir = p.join("samples");
        if File::exists(&runner_manifest) && Directory::exists(&samples_dir) {
            return Some(p.to_path_buf());
        }
        cur = p.parent();
    }
    None
}

fn resolve_repo_root() -> Result<PathBuf, String> {
    if let Ok(cwd) = Environment::current_dir()
        && let Some(found) = search_repo_root(cwd.as_path())
    {
        return Ok(found);
    }
    if let Ok(exe) = Environment::current_exe()
        && let Some(found) = search_repo_root(exe.as_path())
    {
        return Ok(found);
    }
    Err(String::from(
        "dotrs-examples リポジトリルートを解決できませんでした",
    ))
}

fn print_summary(results: &[SampleRunMetrics]) {
    Console::write_line("");
    Console::write_line("=== 全環境ビルド・E2E テスト・非リンク監査サマリー ===");
    for r in results {
        Console::write_line(&format!(
            "  [PASS] {} | {} ({:>2} 件) : bin {} 秒 | tests {} 秒 | run {} 秒 | libs {} 件",
            r.sample_name,
            r.env_label,
            r.pass_count,
            format_secs(r.bin_build_ms),
            format_secs(r.tests_build_ms),
            format_secs(r.test_run_ms),
            r.imported_libs.len()
        ));
    }
    Console::write_line("");
    Console::write_line("すべてのサンプル検証・非リンク監査が正常に完了しました！");
}

fn select_samples(
    filters: &[String],
    only_release_default: bool,
) -> Result<Vec<&'static SampleSpec>, String> {
    if filters.is_empty() {
        return Ok(SAMPLES
            .iter()
            .filter(|s| !only_release_default || s.release_default)
            .collect());
    }
    let mut selected: Vec<&'static SampleSpec> = Vec::new();
    for name in filters {
        let Some(spec) = SAMPLES.iter().find(|s| s.name == name.as_str()) else {
            return Err(format!("未知のサンプル名が指定されました: {name}"));
        };
        if !selected.iter().any(|s| s.name == spec.name) {
            selected.push(spec);
        }
    }
    Ok(selected)
}

fn run_all() -> Result<(), String> {
    let raw_args: Vec<String> = Environment::args().into_iter().skip(1).collect();
    if let Some(first) = raw_args.first()
        && first == "--package-release"
    {
        let rest: &[String] = match raw_args.get(1..) {
            Some(slice) => slice,
            None => &[],
        };
        let opts = package::parse_package_args(rest)?;
        if opts.show_help {
            Console::write(package::package_help_text());
            return Ok(());
        }
        let repo_root = resolve_repo_root()?;
        let selected = select_samples(&opts.sample_filters, true)?;
        return package::run_package_release(&repo_root, &selected, &opts);
    }

    let repo_root = resolve_repo_root()?;
    let selected = select_samples(&raw_args, false)?;
    let mut results: Vec<SampleRunMetrics> = Vec::new();

    if Environment::is_windows() {
        let cfg = load_wsl_config(&repo_root);
        let deb_label = format!("WSL Debian glibc ({})", cfg.primary_distro);
        let alp_label = format!("WSL Alpine musl ({})", cfg.musl_distro);

        for sample in selected {
            Console::write_line(&format!(
                "\n=== [Stage 1/3] Windows MSVC / {} ===",
                sample.name
            ));
            results.push(run_local_sample("Windows MSVC", &repo_root, sample, true)?);

            Console::write_line(&format!(
                "\n=== [Stage 2/3] {} / {} ===",
                deb_label, sample.name
            ));
            results.push(run_wsl_sample(
                &cfg.primary_distro,
                &deb_label,
                cfg.has_env_file,
                &repo_root,
                sample,
            )?);

            Console::write_line(&format!(
                "\n=== [Stage 3/3] {} / {} ===",
                alp_label, sample.name
            ));
            results.push(run_wsl_sample(
                &cfg.musl_distro,
                &alp_label,
                cfg.has_env_file,
                &repo_root,
                sample,
            )?);
        }
    } else {
        for sample in selected {
            Console::write_line(&format!("\n=== [Linux Native] {} ===", sample.name));
            results.push(run_local_sample("Linux Native", &repo_root, sample, false)?);
        }
    }

    print_summary(&results);
    Ok(())
}

fn runner_main() -> i32 {
    match run_all() {
        Ok(()) => 0,
        Err(msg) => {
            Console::write_error_line(&format!("FAIL: {msg}"));
            1
        }
    }
}

dotrs::entry!(runner_main);
