use alloc::format;
use alloc::string::String;
use dotrs::System::IO::{File, PathBuf, TempDirectory};

use crate::common::{
    DC1_ADDRESS_LEN, DEFAULT_PASSPHRASE, MIN_NEW_ACCOUNT_STR, MIN_RELAY_FEE_STR, NodeProcGuard,
    OVER_BALANCE_STR, SEND_LARGE_STR, SEND_MID_STR, SEND_SMALL_STR, SUB_MIN_FEE_STR,
    SUB_MIN_NEW_ACC_STR, WRONG_PASSPHRASE, ensure_eq_str, ensure_true, keygen_wallet, out_text,
    parse_kv, require_exit, require_failure,
};

const DCWL_MAGIC: [u8; 4] = *b"DCWL";
const DEVNET_ARGS: &[&str] = &["--network", "devnet", "--difficulty", "4"];

/// シナリオ 1: CLI ヘルプと異常系防御
pub fn test_cli_help_and_errors(bin: &PathBuf) -> Result<(), String> {
    let help = require_exit(bin, &["--help"], 0, "help")?;
    ensure_true(
        out_text(&help).contains("dotrs-coin"),
        "--help にプログラム名が含まれていません",
    )?;
    require_failure(bin, &["unknown-cmd"], "未知サブコマンド拒否")?;
    require_failure(
        bin,
        &[
            "node",
            "--listen",
            "127.0.0.1:0",
            "--network",
            "mainnet",
            "--difficulty",
            "4",
        ],
        "mainnet --difficulty 拒否",
    )?;
    require_failure(
        bin,
        &[
            "status",
            "--rpc",
            "127.0.0.1:9",
            "--address",
            "dc100000000000000000000000000000000000000000000000000",
        ],
        "不正アドレスチェックサム拒否",
    )?;

    let tmp = TempDirectory::create().map_err(|e| format!("一時ディレクトリ作成失敗: {e}"))?;
    let w_path = tmp.path().join("bad_pass.dkey");
    let addr = keygen_wallet(bin, "mldsa44", &w_path, DEFAULT_PASSPHRASE)?;
    require_failure(
        bin,
        &[
            "send",
            "--rpc",
            "127.0.0.1:9",
            "--wallet",
            w_path.as_str(),
            "--passphrase",
            WRONG_PASSPHRASE,
            "--to",
            &addr,
            "--amount",
            MIN_NEW_ACCOUNT_STR,
        ],
        "誤パスフレーズ復号拒否",
    )?;
    Ok(())
}

/// シナリオ 2: 耐量子 3 方式の暗号化バイナリ鍵生成
pub fn test_pqc_wallets_keygen(bin: &PathBuf) -> Result<(), String> {
    let tmp = TempDirectory::create().map_err(|e| format!("一時ディレクトリ作成失敗: {e}"))?;
    let cases = [
        ("mldsa44", "w_ml.dkey"),
        ("slhdsa128f", "w_slh.dkey"),
        ("hybrid", "w_hy.dkey"),
    ];
    for (scheme, fname) in cases {
        let w_path = tmp.path().join(fname);
        let addr = keygen_wallet(bin, scheme, &w_path, DEFAULT_PASSPHRASE)?;
        ensure_true(
            addr.starts_with("dc1") && addr.len() == DC1_ADDRESS_LEN,
            &format!("{scheme}: dc1 固定 53 文字形式違反: {addr}"),
        )?;
        let raw = File::read_all_bytes(&w_path).map_err(|e| format!("dkey 読込失敗: {e}"))?;
        ensure_true(
            raw.get(..4) == Some(&DCWL_MAGIC),
            &format!("{scheme}: DCWL マジックバイト不一致"),
        )?;
        require_failure(
            bin,
            &[
                "send",
                "--rpc",
                "127.0.0.1:9",
                "--wallet",
                w_path.as_str(),
                "--passphrase",
                WRONG_PASSPHRASE,
                "--to",
                &addr,
                "--amount",
                MIN_NEW_ACCOUNT_STR,
            ],
            "誤パスフレーズでの送金拒否",
        )?;
    }
    Ok(())
}

/// シナリオ 3: 複数 TCP ノード同期と耐量子 3 方式相互送金
pub fn test_multi_node_sync_and_three_pqc_transfers(bin: &PathBuf) -> Result<(), String> {
    let tmp = TempDirectory::create().map_err(|e| format!("一時ディレクトリ作成失敗: {e}"))?;
    let w_ml = tmp.path().join("ml.dkey");
    let w_hy = tmp.path().join("hy.dkey");
    let w_slh = tmp.path().join("slh.dkey");
    let addr_ml = keygen_wallet(bin, "mldsa44", &w_ml, DEFAULT_PASSPHRASE)?;
    let addr_hy = keygen_wallet(bin, "hybrid", &w_hy, DEFAULT_PASSPHRASE)?;
    let addr_slh = keygen_wallet(bin, "slhdsa128f", &w_slh, DEFAULT_PASSPHRASE)?;

    let node_a = NodeProcGuard::start(bin, DEVNET_ARGS)?;
    let node_b = NodeProcGuard::start(bin, DEVNET_ARGS)?;

    require_exit(
        bin,
        &["add-peer", "--rpc", node_a.addr(), "--peer", node_b.addr()],
        0,
        "A -> B ピア接続",
    )?;

    // A で 1 ブロック採掘して B へ伝播確認
    let m1 = require_exit(
        bin,
        &["mine", "--rpc", node_a.addr(), "--miner", &addr_ml],
        0,
        "初期採掘",
    )?;
    let m1_tip = parse_kv(&out_text(&m1), "tip")?;
    let b_st1 = require_exit(bin, &["status", "--rpc", node_b.addr()], 0, "B 同期確認")?;
    ensure_eq_str(&parse_kv(&out_text(&b_st1), "tip")?, &m1_tip, "B tip 同期")?;

    // 1. ML-DSA-44 -> Hybrid
    require_exit(
        bin,
        &[
            "send",
            "--rpc",
            node_a.addr(),
            "--wallet",
            w_ml.as_str(),
            "--passphrase",
            DEFAULT_PASSPHRASE,
            "--to",
            &addr_hy,
            "--amount",
            SEND_LARGE_STR,
        ],
        0,
        "ML-DSA -> Hybrid 送金",
    )?;
    require_exit(
        bin,
        &["mine", "--rpc", node_a.addr(), "--miner", &addr_ml],
        0,
        "tx1 確定採掘",
    )?;

    // 2. Hybrid -> SLH-DSA
    require_exit(
        bin,
        &[
            "send",
            "--rpc",
            node_b.addr(),
            "--wallet",
            w_hy.as_str(),
            "--passphrase",
            DEFAULT_PASSPHRASE,
            "--to",
            &addr_slh,
            "--amount",
            SEND_MID_STR,
        ],
        0,
        "Hybrid -> SLH-DSA 送金",
    )?;
    require_exit(
        bin,
        &["mine", "--rpc", node_b.addr(), "--miner", &addr_hy],
        0,
        "tx2 確定採掘",
    )?;

    // 3. SLH-DSA -> ML-DSA-44
    require_exit(
        bin,
        &[
            "send",
            "--rpc",
            node_a.addr(),
            "--wallet",
            w_slh.as_str(),
            "--passphrase",
            DEFAULT_PASSPHRASE,
            "--to",
            &addr_ml,
            "--amount",
            SEND_SMALL_STR,
        ],
        0,
        "SLH-DSA -> ML-DSA 送金",
    )?;
    require_exit(
        bin,
        &["mine", "--rpc", node_a.addr(), "--miner", &addr_slh],
        0,
        "tx3 確定採掘",
    )?;

    for addr in [&addr_ml, &addr_hy, &addr_slh] {
        let sa = out_text(&require_exit(
            bin,
            &["status", "--rpc", node_a.addr(), "--address", addr],
            0,
            "A 最終状態",
        )?);
        let sb = out_text(&require_exit(
            bin,
            &["status", "--rpc", node_b.addr(), "--address", addr],
            0,
            "B 最終状態",
        )?);
        ensure_eq_str(&parse_kv(&sa, "tip")?, &parse_kv(&sb, "tip")?, "最終 tip")?;
        ensure_eq_str(
            &parse_kv(&sa, "state_root")?,
            &parse_kv(&sb, "state_root")?,
            "最終 state_root",
        )?;
        ensure_eq_str(
            &parse_kv(&sa, "balance")?,
            &parse_kv(&sb, "balance")?,
            "最終 balance",
        )?;
        ensure_eq_str(
            &parse_kv(&sa, "nonce")?,
            &parse_kv(&sb, "nonce")?,
            "最終 nonce",
        )?;
        ensure_eq_str(&parse_kv(&sa, "nonce")?, "1", "各方式送金後の nonce=1")?;
    }

    node_a.stop_gracefully(bin)?;
    node_b.stop_gracefully(bin)?;
    Ok(())
}

/// シナリオ 4: 二重支払い・残高不足・ダスト違反の拒否
pub fn test_double_spend_insufficient_and_dust_rejected(bin: &PathBuf) -> Result<(), String> {
    let tmp = TempDirectory::create().map_err(|e| format!("一時ディレクトリ作成失敗: {e}"))?;
    let w_sender = tmp.path().join("sender.dkey");
    let w_recv = tmp.path().join("recv.dkey");
    let w_new = tmp.path().join("new_acc.dkey");
    let sender = keygen_wallet(bin, "mldsa44", &w_sender, DEFAULT_PASSPHRASE)?;
    let recv = keygen_wallet(bin, "mldsa44", &w_recv, DEFAULT_PASSPHRASE)?;
    let new_acc = keygen_wallet(bin, "mldsa44", &w_new, DEFAULT_PASSPHRASE)?;

    let node = NodeProcGuard::start(bin, DEVNET_ARGS)?;
    require_exit(
        bin,
        &["mine", "--rpc", node.addr(), "--miner", &sender],
        0,
        "資金採掘",
    )?;
    require_exit(
        bin,
        &[
            "send",
            "--rpc",
            node.addr(),
            "--wallet",
            w_sender.as_str(),
            "--passphrase",
            DEFAULT_PASSPHRASE,
            "--to",
            &recv,
            "--amount",
            MIN_NEW_ACCOUNT_STR,
            "--fee",
            MIN_RELAY_FEE_STR,
            "--nonce",
            "0",
        ],
        0,
        "初回正当送金",
    )?;
    require_exit(
        bin,
        &["mine", "--rpc", node.addr(), "--miner", &sender],
        0,
        "初回送金確定",
    )?;

    let st_before = out_text(&require_exit(
        bin,
        &["status", "--rpc", node.addr(), "--address", &sender],
        0,
        "拒否前状態",
    )?);
    let root_before = parse_kv(&st_before, "state_root")?;

    // リプレイ（使用済み nonce=0）
    require_failure(
        bin,
        &[
            "send",
            "--rpc",
            node.addr(),
            "--wallet",
            w_sender.as_str(),
            "--passphrase",
            DEFAULT_PASSPHRASE,
            "--to",
            &recv,
            "--amount",
            MIN_NEW_ACCOUNT_STR,
            "--nonce",
            "0",
        ],
        "使用済み nonce リプレイ拒否",
    )?;
    // 残高超過
    require_failure(
        bin,
        &[
            "send",
            "--rpc",
            node.addr(),
            "--wallet",
            w_sender.as_str(),
            "--passphrase",
            DEFAULT_PASSPHRASE,
            "--to",
            &recv,
            "--amount",
            OVER_BALANCE_STR,
        ],
        "残高超過拒否",
    )?;
    // 最低手数料未満
    require_failure(
        bin,
        &[
            "send",
            "--rpc",
            node.addr(),
            "--wallet",
            w_sender.as_str(),
            "--passphrase",
            DEFAULT_PASSPHRASE,
            "--to",
            &recv,
            "--amount",
            MIN_NEW_ACCOUNT_STR,
            "--fee",
            SUB_MIN_FEE_STR,
        ],
        "最低手数料未満拒否",
    )?;
    // 新規口座最低受取額未満（ダスト）
    require_failure(
        bin,
        &[
            "send",
            "--rpc",
            node.addr(),
            "--wallet",
            w_sender.as_str(),
            "--passphrase",
            DEFAULT_PASSPHRASE,
            "--to",
            &new_acc,
            "--amount",
            SUB_MIN_NEW_ACC_STR,
        ],
        "新規口座ダスト拒否",
    )?;

    let st_after = out_text(&require_exit(
        bin,
        &["status", "--rpc", node.addr(), "--address", &sender],
        0,
        "拒否後状態",
    )?);
    ensure_eq_str(
        &parse_kv(&st_after, "state_root")?,
        &root_before,
        "台帳非汚染 state_root",
    )?;
    ensure_eq_str(&parse_kv(&st_after, "mempool")?, "0", "mempool 非汚染")?;

    node.stop_gracefully(bin)?;
    Ok(())
}
