use alloc::format;
use alloc::string::{String, ToString};
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::net::SocketAddr;
use core::sync::atomic::{AtomicUsize, Ordering};
use dotrs::System::Collections::SortedSet;
use dotrs::System::Console;
use dotrs::System::Diagnostics::ShutdownSignal;
use dotrs::System::IO::{IoErrorKind, PathBuf};
use dotrs::System::Net::Sockets::{Shutdown, TcpListener};
use dotrs::System::Threading::{
    AsyncMutex, CancellationToken, CancellationTokenSource, Mutex, Task, sleep_ms,
};

use crate::chain::{BlockChain, ChainConfig};
use crate::crypto::hash_to_hex;
use crate::domain::{
    CoinError, CoinResult, DEFAULT_MAINNET_SEEDS, NetworkProfile, SocketTimeoutProfile,
    StorageMode, WireQuota,
};
use crate::storage::CoinStorage;
use crate::wire::{
    WireMessage, configure_stream_profile, recv_server_request_async, send_message_async,
};

mod p2p;
mod rpc;

const DRAIN_POLL_MS: u32 = 5;
const DRAIN_MAX_POLLS: usize = 200;

struct InflightGuard(Arc<AtomicUsize>);

impl Drop for InflightGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

pub(super) struct NodeInner {
    pub(super) chain: BlockChain,
    pub(super) storage: CoinStorage,
    pub(super) peers: SortedSet<SocketAddr>,
    pub(super) listen_addr: SocketAddr,
}

/// 共有 P2P / RPC ノードコンテキストです（ロックを保持したまま外部送信や PoW 探索を行いません）。
#[derive(Clone)]
pub struct NodeHandle {
    pub(super) inner: Arc<Mutex<NodeInner>>,
    pub(super) mine_mutex: Arc<AsyncMutex<()>>,
    shutdown_cts: Arc<CancellationTokenSource>,
    inflight: Arc<AtomicUsize>,
    listen_addr: SocketAddr,
}

impl NodeHandle {
    pub fn bind(
        bind_addr: SocketAddr,
        config: ChainConfig,
        storage_mode: StorageMode,
        data_dir: Option<PathBuf>,
        initial_peers: Vec<SocketAddr>,
    ) -> CoinResult<(Self, TcpListener, Vec<SocketAddr>)> {
        let (storage, chain) = CoinStorage::open_and_load(storage_mode, data_dir, config)?;
        let listener = TcpListener::bind(bind_addr)
            .map_err(|e| CoinError::NetworkError(format!("待受バインド失敗 ({bind_addr}): {e}")))?;
        let actual_addr = listener
            .local_addr()
            .map_err(|e| CoinError::NetworkError(format!("local_addr 取得失敗: {e}")))?;

        let mut seeds = initial_peers;
        if chain.config().network == NetworkProfile::Mainnet {
            for raw_seed in DEFAULT_MAINNET_SEEDS {
                if let Ok(addr) = raw_seed.parse::<SocketAddr>()
                    && addr != actual_addr
                    && !seeds.contains(&addr)
                {
                    seeds.push(addr);
                }
            }
        }

        let handle = Self {
            inner: Arc::new(Mutex::new(NodeInner {
                chain,
                storage,
                peers: SortedSet::new(),
                listen_addr: actual_addr,
            })),
            mine_mutex: Arc::new(AsyncMutex::new(())),
            shutdown_cts: Arc::new(CancellationTokenSource::new()),
            inflight: Arc::new(AtomicUsize::new(0)),
            listen_addr: actual_addr,
        };
        Ok((handle, listener, seeds))
    }

    pub const fn listen_addr(&self) -> SocketAddr {
        self.listen_addr
    }

    pub fn request_shutdown(&self) {
        self.shutdown_cts.cancel();
    }

    pub fn startup_banner(&self) -> String {
        let g = self.inner.lock();
        format!(
            "listening={}\nnetwork={}\nchain_id={}\nheight={}\ntip={}\n",
            g.listen_addr,
            g.chain.config().network.as_str(),
            g.chain.config().chain_id.as_u32(),
            g.chain.tip_height().as_u64(),
            hash_to_hex(g.chain.tip_hash().as_bytes())
        )
    }

    pub fn flush_storage(&self) -> CoinResult<()> {
        let g = self.inner.lock();
        g.storage.flush_full(&g.chain)
    }

    pub async fn connect_initial_peers_async(&self, peers: Vec<SocketAddr>) {
        for peer in peers {
            if peer != self.listen_addr {
                let _ = self.add_peer_and_sync_async(peer).await;
            }
        }
    }

    /// 単一ノードの待受ループを実行し、応答完了待機後にストレージを確実にフラッシュします。
    pub async fn serve_async(&self, listener: TcpListener, use_signal: bool) -> CoinResult<()> {
        let local_token = self.shutdown_cts.token();
        let linked_cts = if use_signal {
            let _ = ShutdownSignal::install();
            match ShutdownSignal::cancellation_token() {
                Ok(sig_token) => Some(CancellationTokenSource::create_linked2(
                    &local_token,
                    &sig_token,
                )),
                Err(_) => None,
            }
        } else {
            None
        };
        let stop_token: CancellationToken = match &linked_cts {
            Some(cts) => cts.token(),
            None => local_token,
        };

        loop {
            match listener.accept_with_token_async(&stop_token).await {
                Ok((mut stream, _remote)) => {
                    if configure_stream_profile(&stream, SocketTimeoutProfile::P2p).is_err() {
                        continue;
                    }
                    let handle = self.clone();
                    let worker_stop = stop_token.clone();
                    self.inflight.fetch_add(1, Ordering::AcqRel);
                    let guard_counter = Arc::clone(&self.inflight);
                    let _ = Task::run(move || {
                        let _inflight_guard = InflightGuard(guard_counter);
                        let _ = dotrs::System::Threading::block_on(async move {
                            let Ok(req) = recv_server_request_async(&mut stream).await else {
                                return;
                            };
                            if configure_stream_profile(&stream, req.timeout_profile()).is_err() {
                                return;
                            }
                            let (resp, trigger_stop) =
                                handle.dispatch_async(req, &worker_stop, use_signal).await;
                            let _ = send_message_async(&mut stream, &resp).await;
                            let _ = stream.shutdown(Shutdown::Write);
                            drop(stream);
                            if trigger_stop {
                                handle.request_shutdown();
                            }
                        });
                    });
                }
                Err(e) if e.kind() == IoErrorKind::OperationCanceled => break,
                Err(_) => {
                    if is_stop_requested(&stop_token, use_signal) {
                        break;
                    }
                }
            }
        }

        // stop 応答送信および採掘中断ワーカーの完了を短時間待機してから最終フラッシュする
        for _ in 0..DRAIN_MAX_POLLS {
            if self.inflight.load(Ordering::Acquire) == 0 {
                break;
            }
            sleep_ms(DRAIN_POLL_MS);
        }
        self.flush_storage()
    }

    async fn dispatch_async(
        &self,
        req: WireMessage,
        stop_token: &CancellationToken,
        use_signal: bool,
    ) -> (WireMessage, bool) {
        match req {
            WireMessage::Hello {
                chain_id,
                listen_addr,
                ..
            } => {
                let mut g = self.inner.lock();
                let accepted = chain_id == g.chain.config().chain_id;
                if accepted
                    && let Some(addr) = listen_addr
                    && addr != g.listen_addr
                    && g.peers.len() < WireQuota::MAX_PEERS
                {
                    g.peers.insert(addr);
                }
                (
                    WireMessage::HelloAck {
                        chain_id: g.chain.config().chain_id,
                        accepted,
                        tip_height: g.chain.tip_height(),
                        tip_hash: g.chain.tip_hash(),
                        cumulative_work: g.chain.cumulative_work(),
                    },
                    false,
                )
            }
            WireMessage::GetBlocks {
                start_height,
                max_count,
            } => (self.handle_get_blocks(start_height, max_count), false),
            WireMessage::PushTx { wtx } => {
                let resp = match self.accept_and_gossip_tx_async(wtx).await {
                    Ok(is_new) => WireMessage::P2pAck {
                        accepted: true,
                        detail: String::from(if is_new { "accepted" } else { "duplicate" }),
                    },
                    Err(e) => WireMessage::P2pAck {
                        accepted: false,
                        detail: e.to_string(),
                    },
                };
                (resp, false)
            }
            WireMessage::PushBlock {
                sender_listen,
                block,
            } => {
                let resp = match self.handle_push_block_async(sender_listen, *block).await {
                    Ok(msg) => msg,
                    Err(e) => WireMessage::P2pAck {
                        accepted: false,
                        detail: e.to_string(),
                    },
                };
                (resp, false)
            }
            WireMessage::RpcGetStatus { address } => (self.handle_status(address), false),
            WireMessage::RpcGetAccountNonce { address } => {
                let g = self.inner.lock();
                let st = g.chain.ledger().account_of(address.account_key());
                let next_nonce = g.chain.mempool().next_nonce_for(address, st.nonce);
                (
                    WireMessage::RpcAccountNonceResp {
                        chain_id: g.chain.config().chain_id,
                        nonce: next_nonce,
                    },
                    false,
                )
            }
            WireMessage::RpcSubmitTx { wtx } => {
                let res = async {
                    let txid = wtx.txid()?;
                    let wtxid = wtx.witness_id()?;
                    let _ = self.accept_and_gossip_tx_async(wtx).await?;
                    Ok(WireMessage::RpcSubmitTxResp { txid, wtxid })
                }
                .await;
                rpc_reply(res)
            }
            WireMessage::RpcMine { miner, blocks } => rpc_reply(
                self.handle_mine_rpc_async(miner, blocks, stop_token, use_signal)
                    .await,
            ),
            WireMessage::RpcGetChain => rpc_reply(self.handle_get_chain()),
            WireMessage::RpcAddPeer { peer_addr } => {
                let res =
                    self.add_peer_and_sync_async(peer_addr)
                        .await
                        .map(|(height, tip_hash)| WireMessage::RpcAddPeerResp {
                            peer_addr,
                            height,
                            tip_hash,
                        });
                rpc_reply(res)
            }
            WireMessage::RpcExportChain => {
                let g = self.inner.lock();
                let cid = g.chain.config().chain_id;
                rpc_reply(
                    g.chain
                        .active_blocks()
                        .map(|blocks| WireMessage::RpcExportChainResp {
                            chain_id: cid,
                            blocks,
                        }),
                )
            }
            WireMessage::RpcImportChain { blocks } => {
                let res = self
                    .handle_import_chain(blocks)
                    .map(
                        |(height, tip_hash, state_root)| WireMessage::RpcImportChainResp {
                            height,
                            tip_hash,
                            state_root,
                        },
                    );
                rpc_reply(res)
            }
            WireMessage::RpcShutdown => {
                let _ = self.flush_storage();
                (WireMessage::RpcShutdownResp, true)
            }
            _ => rpc_reply(Err(CoinError::NetworkError(String::from(
                "予期しない要求メッセージ種別です",
            )))),
        }
    }
}

pub(super) fn is_stop_requested(stop_token: &CancellationToken, use_signal: bool) -> bool {
    stop_token.is_cancellation_requested() || (use_signal && ShutdownSignal::is_requested())
}

pub(super) fn rpc_reply(res: CoinResult<WireMessage>) -> (WireMessage, bool) {
    match res {
        Ok(msg) => (msg, false),
        Err(e) => (
            WireMessage::RpcError {
                message: e.to_string(),
            },
            false,
        ),
    }
}

/// ノードを起動して出力・初期接続・待受ループまで完走します。
pub async fn run_node_server_async(
    bind_addr: SocketAddr,
    config: ChainConfig,
    storage_mode: StorageMode,
    data_dir: Option<PathBuf>,
    initial_peers: Vec<SocketAddr>,
) -> CoinResult<()> {
    let (handle, listener, seeds) =
        NodeHandle::bind(bind_addr, config, storage_mode, data_dir, initial_peers)?;
    Console::write(&handle.startup_banner());
    let _ = Console::flush();
    if !seeds.is_empty() {
        let h_clone = handle.clone();
        let _ = Task::run(move || {
            let _ = dotrs::System::Threading::block_on(h_clone.connect_initial_peers_async(seeds));
        });
    }
    handle.serve_async(listener, true).await
}
