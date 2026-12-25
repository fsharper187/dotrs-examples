#![no_std]
#![no_main]
#![forbid(unsafe_code)]
#![allow(non_snake_case)]
#![windows_subsystem = "console"]

extern crate alloc;

mod common;
mod scenarios_advanced;
mod scenarios_basic;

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
    let bin = match common::resolve_coin_binary() {
        Ok(p) => p,
        Err(msg) => {
            Console::write_line(&format!("FAIL: バイナリ解決 -> {msg}"));
            return 1;
        }
    };

    let mut passed = 0usize;
    let mut failed = 0usize;

    run_case(
        "CLI ヘルプと異常系防御",
        &bin,
        scenarios_basic::test_cli_help_and_errors,
        &mut passed,
        &mut failed,
    );
    run_case(
        "耐量子 3 方式の暗号化バイナリ鍵生成 (DCWL)",
        &bin,
        scenarios_basic::test_pqc_wallets_keygen,
        &mut passed,
        &mut failed,
    );
    run_case(
        "複数 TCP ノード同期と耐量子 3 方式相互送金",
        &bin,
        scenarios_basic::test_multi_node_sync_and_three_pqc_transfers,
        &mut passed,
        &mut failed,
    );
    run_case(
        "二重支払い・残高不足・ダスト違反の拒否",
        &bin,
        scenarios_basic::test_double_spend_insufficient_and_dust_rejected,
        &mut passed,
        &mut failed,
    );
    run_case(
        "ネットワーク分断フォークと BlockUndo 自動 Reorg",
        &bin,
        scenarios_advanced::test_fork_and_block_undo_reorg,
        &mut passed,
        &mut failed,
    );
    run_case(
        "HybridLog / MemorySnapshot 永続化復元と改ざん検知",
        &bin,
        scenarios_advanced::test_storage_persistence_and_tamper_detection,
        &mut passed,
        &mut failed,
    );
    run_case(
        "Mainnet 実 PoW・チェックポイント保護・export/import バンドル",
        &bin,
        scenarios_advanced::test_mainnet_pow_checkpoint_and_bundle,
        &mut passed,
        &mut failed,
    );
    run_case(
        "demo サブコマンド一発完走 (converged=true)",
        &bin,
        scenarios_advanced::test_demo_subcommand,
        &mut passed,
        &mut failed,
    );

    Console::write_line(&format!("E2E 集計: PASS={passed}, FAIL={failed}"));
    if failed > 0 { 1 } else { 0 }
}

dotrs::entry!(e2e_main);
