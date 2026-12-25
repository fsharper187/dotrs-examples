use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use core::net::{IpAddr, Ipv4Addr, SocketAddr};
use dotrs::System::Console;
use dotrs::System::Threading::{Task, block_on};

use crate::chain::ChainConfig;
use crate::crypto::{KeyPair, hash_to_hex};
use crate::domain::{
    AccountNonce, Amount, ChainId, CoinError, CoinResult, DifficultyBits, Fee, SignatureScheme,
    StorageMode,
};
use crate::node::NodeHandle;
use crate::tx::WitnessedTx;
use crate::wire::{NodeStatusInfo, WireMessage, exchange_async};

const DEMO_SEND_AMOUNT_1: u64 = 10_000_000_000;
const DEMO_SEND_AMOUNT_2: u64 = 5_000_000_000;
const DEMO_SEND_AMOUNT_3: u64 = 2_000_000_000;
const DEMO_FORK_BLOCKS: u32 = 3;

struct DemoNodeGuard {
    handle: NodeHandle,
}

impl Drop for DemoNodeGuard {
    fn drop(&mut self) {
        self.handle.request_shutdown();
    }
}

fn start_demo_node(config: ChainConfig) -> CoinResult<DemoNodeGuard> {
    let bind = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0);
    let (handle, listener, _) =
        NodeHandle::bind(bind, config, StorageMode::InMemory, None, Vec::new())?;
    let bg = handle.clone();
    let _ = Task::run(move || {
        let _ = block_on(bg.serve_async(listener, false));
    });
    Ok(DemoNodeGuard { handle })
}

async fn query_status(addr: SocketAddr) -> CoinResult<NodeStatusInfo> {
    match exchange_async(addr, &WireMessage::RpcGetStatus { address: None }).await? {
        WireMessage::RpcStatusResp(info) => Ok(info),
        WireMessage::RpcError { message } => Err(CoinError::NodeError(message)),
        _ => Err(CoinError::NetworkError(String::from("status 応答不正"))),
    }
}

async fn mine_on(addr: SocketAddr, miner: crate::crypto::Address, blocks: u32) -> CoinResult<()> {
    match exchange_async(addr, &WireMessage::RpcMine { miner, blocks }).await? {
        WireMessage::RpcMineResp { .. } => Ok(()),
        WireMessage::RpcError { message } => Err(CoinError::NodeError(message)),
        _ => Err(CoinError::NetworkError(String::from("mine 応答不正"))),
    }
}

async fn submit_tx_on(addr: SocketAddr, wtx: WitnessedTx) -> CoinResult<()> {
    match exchange_async(addr, &WireMessage::RpcSubmitTx { wtx }).await? {
        WireMessage::RpcSubmitTxResp { .. } => Ok(()),
        WireMessage::RpcError { message } => Err(CoinError::NodeError(message)),
        _ => Err(CoinError::NetworkError(String::from("submit 応答不正"))),
    }
}

async fn add_peer_on(addr: SocketAddr, peer_addr: SocketAddr) -> CoinResult<()> {
    match exchange_async(addr, &WireMessage::RpcAddPeer { peer_addr }).await? {
        WireMessage::RpcAddPeerResp { .. } => Ok(()),
        WireMessage::RpcError { message } => Err(CoinError::NodeError(message)),
        _ => Err(CoinError::NetworkError(String::from("add-peer 応答不正"))),
    }
}

/// 3 ノード・耐量子 3 方式送金・分断フォーク・自動 Reorg 収束を一気通貫で実演します。
pub async fn run_demo_async(difficulty: DifficultyBits) -> CoinResult<()> {
    Console::write_line(&format!(
        "demo_start=true difficulty={} chain_id={}",
        difficulty.as_u8(),
        ChainId::DEVNET_DEFAULT.as_u32()
    ));

    // 1. 耐量子 3 方式ウォレット生成
    let kp_ml = KeyPair::generate(SignatureScheme::MlDsa44)?;
    let kp_hy = KeyPair::generate(SignatureScheme::HybridEd25519MlDsa44)?;
    let kp_slh = KeyPair::generate(SignatureScheme::SlhDsaSha2_128f)?;
    Console::write_line(&format!("wallet_mldsa44={}", kp_ml.address().format_dc1()));
    Console::write_line(&format!("wallet_hybrid={}", kp_hy.address().format_dc1()));
    Console::write_line(&format!(
        "wallet_slhdsa128f={}",
        kp_slh.address().format_dc1()
    ));

    // 2. 3 ノード起動（A と B を接続、C は意図的フォーク用に隔離）
    let cfg = ChainConfig::devnet(ChainId::DEVNET_DEFAULT, difficulty, Vec::new());
    let node_a = start_demo_node(cfg.clone())?;
    let node_b = start_demo_node(cfg.clone())?;
    let node_c = start_demo_node(cfg)?;
    let addr_a = node_a.handle.listen_addr();
    let addr_b = node_b.handle.listen_addr();
    let addr_c = node_c.handle.listen_addr();

    add_peer_on(addr_a, addr_b).await?;

    // 3. Node A で初期採掘（B へ即時伝播）
    mine_on(addr_a, kp_ml.address(), 1).await?;

    // 4. 3 方式相互送金（MlDsa44 -> Hybrid -> SlhDsa -> MlDsa44）
    let tx1 = WitnessedTx::sign_transfer(
        &kp_ml,
        ChainId::DEVNET_DEFAULT,
        kp_hy.address(),
        Amount::from_raw(DEMO_SEND_AMOUNT_1),
        Fee::MIN_RELAY_FEE,
        AccountNonce::INITIAL,
    )?;
    submit_tx_on(addr_a, tx1).await?;
    mine_on(addr_a, kp_ml.address(), 1).await?;

    let tx2 = WitnessedTx::sign_transfer(
        &kp_hy,
        ChainId::DEVNET_DEFAULT,
        kp_slh.address(),
        Amount::from_raw(DEMO_SEND_AMOUNT_2),
        Fee::MIN_RELAY_FEE,
        AccountNonce::INITIAL,
    )?;
    submit_tx_on(addr_b, tx2).await?;
    mine_on(addr_b, kp_hy.address(), 1).await?;

    let tx3 = WitnessedTx::sign_transfer(
        &kp_slh,
        ChainId::DEVNET_DEFAULT,
        kp_ml.address(),
        Amount::from_raw(DEMO_SEND_AMOUNT_3),
        Fee::MIN_RELAY_FEE,
        AccountNonce::INITIAL,
    )?;
    submit_tx_on(addr_a, tx3).await?;
    mine_on(addr_a, kp_slh.address(), 1).await?;

    // 5. 隔離された Node C で長鎖フォークを採掘（A/B=4 に対し C=5 へ）
    let fork_blocks = DEMO_FORK_BLOCKS.saturating_add(2);
    mine_on(addr_c, kp_slh.address(), fork_blocks).await?;

    // 6. Node A から Node C へ再接続して自動 Reorg 収束を実行
    add_peer_on(addr_a, addr_c).await?;

    let st_a = query_status(addr_a).await?;
    let st_b = query_status(addr_b).await?;
    let st_c = query_status(addr_c).await?;

    let converged = st_a.height == st_b.height
        && st_b.height == st_c.height
        && st_a.tip_hash == st_b.tip_hash
        && st_b.tip_hash == st_c.tip_hash
        && st_a.state_root == st_b.state_root
        && st_b.state_root == st_c.state_root;

    Console::write_line(&format!("node_a_height={}", st_a.height.as_u64()));
    Console::write_line(&format!("node_b_height={}", st_b.height.as_u64()));
    Console::write_line(&format!("node_c_height={}", st_c.height.as_u64()));
    Console::write_line(&format!("tip={}", hash_to_hex(st_a.tip_hash.as_bytes())));
    Console::write_line(&format!(
        "state_root={}",
        hash_to_hex(st_a.state_root.as_bytes())
    ));
    Console::write_line(&format!("converged={converged}"));

    if !converged {
        return Err(CoinError::NodeError(String::from(
            "demo の 3 ノード状態が収束しませんでした",
        )));
    }
    Ok(())
}
