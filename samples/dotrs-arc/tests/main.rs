#![no_std]
#![no_main]
#![forbid(unsafe_code)]
#![allow(non_snake_case)]
#![windows_subsystem = "console"]

extern crate alloc;

mod common;
mod japanese_dict_test;
mod roundtrip_test;
mod security_cli_test;

use alloc::format;
use alloc::string::String;
use dotrs::System::Console;
use dotrs::System::IO::PathBuf;

fn run_case(
    name: &str,
    bin: &PathBuf,
    f: fn(&PathBuf) -> Result<(), String>,
    passed: &mut usize,
    failed: &mut usize,
) {
    match f(bin) {
        Ok(()) => {
            *passed = passed.saturating_add(1);
            Console::write_line(&format!("PASS: {name}"));
        }
        Err(msg) => {
            *failed = failed.saturating_add(1);
            Console::write_line(&format!("FAIL: {name} -> {msg}"));
        }
    }
}

fn e2e_main() -> i32 {
    let bin = match common::resolve_arc_binary() {
        Ok(p) => p,
        Err(msg) => {
            Console::write_line(&format!("FAIL: バイナリ解決 -> {msg}"));
            return 1;
        }
    };

    let mut passed = 0usize;
    let mut failed = 0usize;

    run_case(
        "全形式アーカイブ往復一致 (ZIP 4種 / TAR / TAR.GZ / TGZ / TAR.ZST / TZST)",
        &bin,
        roundtrip_test::test_all_archive_formats_roundtrip,
        &mut passed,
        &mut failed,
    );
    run_case(
        "単一ストリーム往復・--format優先・自己再帰混入防止",
        &bin,
        roundtrip_test::test_single_stream_formats_roundtrip,
        &mut passed,
        &mut failed,
    );
    run_case(
        "日本語階層往復・--legacy-jp バイナリ構造検証",
        &bin,
        japanese_dict_test::test_japanese_paths_and_legacy_jp,
        &mut passed,
        &mut failed,
    );
    run_case(
        "NFD 結合濁点・半濁点 3モード正規化 (単独濁点非破壊)",
        &bin,
        japanese_dict_test::test_nfd_three_modes,
        &mut passed,
        &mut failed,
    );
    run_case(
        "FastCover 辞書学習 (0xEC30A437)・辞書付き往復・未指定拒否",
        &bin,
        japanese_dict_test::test_fastcover_dict_train_e2e,
        &mut passed,
        &mut failed,
    );
    run_case(
        "Zip Slip (../) パストラバーサル遮断",
        &bin,
        security_cli_test::test_zip_slip_blocked,
        &mut passed,
        &mut failed,
    );
    run_case(
        "クォータ超過遮断・書きかけ削除・破損チェックサム検出",
        &bin,
        security_cli_test::test_quota_and_corruption_blocked,
        &mut passed,
        &mut failed,
    );
    run_case(
        "--force 上書き制御・ヘルプ/バージョン・不正引数終了コード2",
        &bin,
        security_cli_test::test_force_overwrite_and_cli_errors,
        &mut passed,
        &mut failed,
    );

    Console::write_line(&format!(
        "E2E 集計: PASS={passed}, FAIL={failed}"
    ));
    if failed > 0 { 1 } else { 0 }
}

dotrs::entry!(e2e_main);
