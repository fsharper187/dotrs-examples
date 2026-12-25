use alloc::format;
use alloc::string::String;
use dotrs::System::IO::{File, PathBuf, TempDirectory};

use crate::common::{
    BgCoinProc, DEFAULT_PASSPHRASE, NodeProcGuard, SEND_LARGE_STR, ensure_eq_str, ensure_true,
    flip_last_byte, keygen_wallet, out_text, parse_kv, require_exit, require_failure,
};

const DEVNET_ARGS: &[&str] = &["--network", "devnet", "--difficulty", "4"];
const DCCB_MAGIC: [u8; 4] = *b"DCCB";
const ZERO_HASH_HEX: &str = "0000000000000000000000000000000000000000000000000000000000000000";
const MAINNET_GENESIS_HASH_HEX: &str =
    "0008b9294e0f770dfb2325e8c220fe46c22be57bcdb74fbf4875dfa58b01a7f5";

/// シナリオ 5: ネットワーク分断フォークと `BlockUndo` 自動 Reorg
pub fn test_fork_and_block_undo_reorg(bin: &PathBuf) -> Result<(), String> {
    let tmp = TempDirectory::create().map_err(|e| format!("一時ディレクトリ作成失敗: {e}"))?;
    let w_a = tmp.path().join("a.dkey");
    let w_b = tmp.path().join("b.dkey");
    let addr_a = keygen_wallet(bin, "mldsa44", &w_a, DEFAULT_PASSPHRASE)?;
    let addr_b = keygen_wallet(bin, "hybrid", &w_b, DEFAULT_PASSPHRASE)?;

    let node_a = NodeProcGuard::start(bin, DEVNET_ARGS)?;
    let node_b = NodeProcGuard::start(bin, DEVNET_ARGS)?;

    // Node A: 1 ブロック採掘 + 送金確定（計 2 ブロック）
    require_exit(
        bin,
        &["mine", "--rpc", node_a.addr(), "--miner", &addr_a],
        0,
        "A block 1",
    )?;
    require_exit(
        bin,
        &[
            "send",
            "--rpc",
            node_a.addr(),
            "--wallet",
            w_a.as_str(),
            "--passphrase",
            DEFAULT_PASSPHRASE,
            "--to",
            &addr_b,
            "--amount",
            SEND_LARGE_STR,
        ],
        0,
        "A 旧分岐送金",
    )?;
    require_exit(
        bin,
        &["mine", "--rpc", node_a.addr(), "--miner", &addr_a],
        0,
        "A block 2",
    )?;

    // Node B: 独立して 3 ブロック採掘（A=2 に対し B=3 で累積ワーク優勢）
    require_exit(
        bin,
        &[
            "mine",
            "--rpc",
            node_b.addr(),
            "--miner",
            &addr_b,
            "--blocks",
            "3",
        ],
        0,
        "B block 1..3",
    )?;

    require_exit(
        bin,
        &["add-peer", "--rpc", node_a.addr(), "--peer", node_b.addr()],
        0,
        "分断後の再接続 Reorg",
    )?;

    let sa = out_text(&require_exit(
        bin,
        &["status", "--rpc", node_a.addr(), "--address", &addr_b],
        0,
        "Reorg 後 A",
    )?);
    let sb = out_text(&require_exit(
        bin,
        &["status", "--rpc", node_b.addr(), "--address", &addr_b],
        0,
        "Reorg 後 B",
    )?);
    ensure_eq_str(&parse_kv(&sa, "height")?, "3", "Reorg 後 height=3")?;
    ensure_eq_str(
        &parse_kv(&sa, "tip")?,
        &parse_kv(&sb, "tip")?,
        "Reorg tip 一致",
    )?;
    ensure_eq_str(
        &parse_kv(&sa, "state_root")?,
        &parse_kv(&sb, "state_root")?,
        "Reorg state_root 一致",
    )?;
    ensure_eq_str(
        &parse_kv(&sa, "balance")?,
        &parse_kv(&sb, "balance")?,
        "Reorg 残高一致",
    )?;

    node_a.stop_gracefully(bin)?;
    node_b.stop_gracefully(bin)?;
    Ok(())
}

fn verify_storage_mode(bin: &PathBuf, mode: &str, snap_filename: &str) -> Result<(), String> {
    let tmp = TempDirectory::create().map_err(|e| format!("一時ディレクトリ作成失敗: {e}"))?;
    let data_dir = tmp.path().join(format!("data_{mode}"));
    let w_a = tmp.path().join("a.dkey");
    let w_b = tmp.path().join("b.dkey");
    let addr_a = keygen_wallet(bin, "mldsa44", &w_a, DEFAULT_PASSPHRASE)?;
    let addr_b = keygen_wallet(bin, "mldsa44", &w_b, DEFAULT_PASSPHRASE)?;

    let args = [
        "--network",
        "devnet",
        "--difficulty",
        "4",
        "--storage",
        mode,
        "--data-dir",
        data_dir.as_str(),
    ];
    let node1 = NodeProcGuard::start(bin, &args)?;
    require_exit(
        bin,
        &["mine", "--rpc", node1.addr(), "--miner", &addr_a],
        0,
        "永続化採掘 1",
    )?;
    require_exit(
        bin,
        &[
            "send",
            "--rpc",
            node1.addr(),
            "--wallet",
            w_a.as_str(),
            "--passphrase",
            DEFAULT_PASSPHRASE,
            "--to",
            &addr_b,
            "--amount",
            SEND_LARGE_STR,
        ],
        0,
        "永続化送金",
    )?;
    require_exit(
        bin,
        &["mine", "--rpc", node1.addr(), "--miner", &addr_a],
        0,
        "永続化採掘 2",
    )?;
    let s1 = out_text(&require_exit(
        bin,
        &["status", "--rpc", node1.addr(), "--address", &addr_a],
        0,
        "停止前状態",
    )?);
    node1.stop_gracefully(bin)?;

    // 同一 data-dir で再起動し完全復元を確認
    let node2 = NodeProcGuard::start(bin, &args)?;
    let s2 = out_text(&require_exit(
        bin,
        &["status", "--rpc", node2.addr(), "--address", &addr_a],
        0,
        "再起動後状態",
    )?);
    ensure_eq_str(
        &parse_kv(&s2, "height")?,
        &parse_kv(&s1, "height")?,
        &format!("{mode} 復元 height"),
    )?;
    ensure_eq_str(
        &parse_kv(&s2, "tip")?,
        &parse_kv(&s1, "tip")?,
        &format!("{mode} 復元 tip"),
    )?;
    ensure_eq_str(
        &parse_kv(&s2, "state_root")?,
        &parse_kv(&s1, "state_root")?,
        &format!("{mode} 復元 state_root"),
    )?;
    ensure_eq_str(
        &parse_kv(&s2, "balance")?,
        &parse_kv(&s1, "balance")?,
        &format!("{mode} 復元 balance"),
    )?;
    ensure_eq_str(
        &parse_kv(&s2, "nonce")?,
        &parse_kv(&s1, "nonce")?,
        &format!("{mode} 復元 nonce"),
    )?;
    node2.stop_gracefully(bin)?;

    // スナップショット末尾バイトを反転させて改ざん検知を確認
    let snap_path = data_dir.join(snap_filename);
    flip_last_byte(&snap_path)?;
    require_failure(
        bin,
        &[
            "node",
            "--listen",
            "127.0.0.1:0",
            "--network",
            "devnet",
            "--difficulty",
            "4",
            "--storage",
            mode,
            "--data-dir",
            data_dir.as_str(),
        ],
        &format!("{mode} 改ざん検知"),
    )?;
    Ok(())
}

/// シナリオ 6: `HybridLog` と `MemorySnapshot` の永続化復元および改ざん検知
pub fn test_storage_persistence_and_tamper_detection(bin: &PathBuf) -> Result<(), String> {
    verify_storage_mode(bin, "hybrid", "state.snap")?;
    verify_storage_mode(bin, "snapshot", "world.snap")?;
    Ok(())
}

/// シナリオ 7: `Mainnet` 実 PoW・チェックポイント保護・`export-chain` / `import-chain`
pub fn test_mainnet_pow_checkpoint_and_bundle(bin: &PathBuf) -> Result<(), String> {
    let tmp = TempDirectory::create().map_err(|e| format!("一時ディレクトリ作成失敗: {e}"))?;
    let w_miner = tmp.path().join("founder.dkey");
    let bundle = tmp.path().join("mainnet.dccb");
    let miner = keygen_wallet(bin, "mldsa44", &w_miner, DEFAULT_PASSPHRASE)?;

    let m1 = NodeProcGuard::start(bin, &[])?;
    let m1_st0 = out_text(&require_exit(
        bin,
        &["status", "--rpc", m1.addr()],
        0,
        "Mainnet 初期状態",
    )?);
    ensure_eq_str(&parse_kv(&m1_st0, "network")?, "mainnet", "Mainnet 既定")?;
    ensure_eq_str(&parse_kv(&m1_st0, "chain_id")?, "1", "Mainnet chain_id=1")?;
    ensure_eq_str(
        &parse_kv(&m1_st0, "difficulty")?,
        "12",
        "Mainnet 初期難易度 12",
    )?;
    ensure_eq_str(m1.initial_height(), "0", "Genesis height=0")?;
    ensure_true(!m1.initial_tip().is_empty(), "Genesis tip 空チェック")?;
    ensure_eq_str(
        m1.initial_tip(),
        MAINNET_GENESIS_HASH_HEX,
        "Mainnet 公式 Genesis Hash 一致",
    )?;

    let mine_bg = BgCoinProc::start(
        bin,
        &[
            "mine",
            "--rpc",
            m1.addr(),
            "--miner",
            &miner,
            "--blocks",
            "4",
        ],
    )?;
    let concurrent_st = out_text(&require_exit(
        bin,
        &["status", "--rpc", m1.addr()],
        0,
        "採掘中の並行 status 即応答",
    )?);
    ensure_eq_str(
        &parse_kv(&concurrent_st, "network")?,
        "mainnet",
        "採掘中 status network",
    )?;
    let mine_out = out_text(&mine_bg.wait_exit_zero("Mainnet 実 PoW 4 ブロック連続採掘")?);
    ensure_eq_str(&parse_kv(&mine_out, "mined")?, "4", "mine mined=4")?;
    ensure_eq_str(&parse_kv(&mine_out, "height")?, "4", "mine height=4")?;

    let m1_st = out_text(&require_exit(
        bin,
        &["status", "--rpc", m1.addr()],
        0,
        "Mainnet 採掘後状態",
    )?);
    let m1_tip = parse_kv(&m1_st, "tip")?;
    let m1_root = parse_kv(&m1_st, "state_root")?;

    require_exit(
        bin,
        &["export-chain", "--rpc", m1.addr(), "--out", bundle.as_str()],
        0,
        "Mainnet export-chain",
    )?;
    let raw_bundle = File::read_all_bytes(&bundle).map_err(|e| format!("DCCB 読込失敗: {e}"))?;
    ensure_true(
        raw_bundle.get(..4) == Some(&DCCB_MAGIC),
        "DCCB マジックバイト不一致",
    )?;
    m1.stop_gracefully(bin)?;

    // 新規 Mainnet ノードへ検証付きインポート
    let m2 = NodeProcGuard::start(bin, &[])?;
    require_exit(
        bin,
        &["import-chain", "--rpc", m2.addr(), "--in", bundle.as_str()],
        0,
        "Mainnet import-chain",
    )?;
    let m2_st = out_text(&require_exit(
        bin,
        &["status", "--rpc", m2.addr()],
        0,
        "Mainnet import 後状態",
    )?);
    ensure_eq_str(&parse_kv(&m2_st, "height")?, "4", "import height=4")?;
    ensure_eq_str(&parse_kv(&m2_st, "tip")?, &m1_tip, "import tip 一致")?;
    ensure_eq_str(
        &parse_kv(&m2_st, "state_root")?,
        &m1_root,
        "import state_root 一致",
    )?;
    m2.stop_gracefully(bin)?;

    // 不一致チェックポイント付きノードでは該当ブロックを含むインポートを拒否
    let bad_cp = format!("1:{ZERO_HASH_HEX}");
    let m3 = NodeProcGuard::start(bin, &["--checkpoint", &bad_cp])?;
    require_failure(
        bin,
        &["import-chain", "--rpc", m3.addr(), "--in", bundle.as_str()],
        "不一致チェックポイント拒否",
    )?;
    m3.stop_gracefully(bin)?;
    Ok(())
}

/// シナリオ 8: `demo` サブコマンド一発完走
pub fn test_demo_subcommand(bin: &PathBuf) -> Result<(), String> {
    let out = require_exit(bin, &["demo", "--difficulty", "4"], 0, "demo 完走")?;
    let text = out_text(&out);
    ensure_eq_str(&parse_kv(&text, "converged")?, "true", "demo converged")?;
    Ok(())
}
