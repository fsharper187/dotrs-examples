use alloc::boxed::Box;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use dotrs::System::Threading::{CancellationToken, Task};

use crate::chain::{AcceptOutcome, Block, solve_pow_cancellable};
use crate::crypto::Address;
use crate::domain::{BlockHash, BlockHeight, CoinError, CoinResult, MerkleRoot, WireQuota};
use crate::wire::{BlockSummary, NodeStatusInfo, WireMessage, exchange_async};

use super::{NodeHandle, is_stop_requested};

fn shutdown_mine_error(mined: u32, requested: u32) -> CoinError {
    CoinError::NodeError(format!(
        "ノード停止要求により採掘を中断しました (mined={mined}/{requested})"
    ))
}

impl NodeHandle {
    pub(super) fn handle_status(&self, address: Option<Address>) -> WireMessage {
        let g = self.inner.lock();
        let diff = match g.chain.tip_block() {
            Ok(b) => b.header.difficulty_bits,
            Err(_) => g.chain.config().initial_difficulty(),
        };
        let account_query = address.map(|addr| {
            let st = g.chain.ledger().account_of(addr.account_key());
            (addr, st.balance, st.nonce)
        });
        WireMessage::RpcStatusResp(NodeStatusInfo {
            network: g.chain.config().network,
            chain_id: g.chain.config().chain_id,
            height: g.chain.tip_height(),
            tip_hash: g.chain.tip_hash(),
            state_root: g.chain.state_root(),
            difficulty: diff,
            cumulative_work: g.chain.cumulative_work(),
            mempool_len: g.chain.mempool().len() as u32,
            peer_count: g.peers.len() as u32,
            account_query,
        })
    }

    pub(super) fn handle_get_chain(&self) -> CoinResult<WireMessage> {
        let g = self.inner.lock();
        let summaries = g
            .chain
            .active_blocks()?
            .into_iter()
            .map(|blk| BlockSummary {
                height: blk.header.height,
                hash: blk.block_hash(),
                prev_hash: blk.header.prev_hash,
                tx_count: blk.txs.len() as u32,
                difficulty: blk.header.difficulty_bits,
                timestamp_ms: blk.header.timestamp_ms,
                state_root: blk.header.state_root,
            })
            .collect();
        Ok(WireMessage::RpcChainResp { summaries })
    }

    /// 1 ブロック採掘ごとに状態ロックを解放し、ストレージ保存・ピア配信・停止シグナル確認を行います。
    pub(super) async fn handle_mine_rpc_async(
        &self,
        miner: Address,
        blocks_to_mine: u32,
        stop_token: &CancellationToken,
        use_signal: bool,
    ) -> CoinResult<WireMessage> {
        if blocks_to_mine == 0 || blocks_to_mine > WireQuota::MAX_MINE_BLOCKS {
            return Err(CoinError::InvalidArgument(format!(
                "採掘ブロック数は 1..={} の範囲で指定してください: {blocks_to_mine}",
                WireQuota::MAX_MINE_BLOCKS
            )));
        }

        let _mine_guard = self
            .mine_mutex
            .lock_with_token_async(stop_token)
            .await
            .map_err(|_| shutdown_mine_error(0, blocks_to_mine))?;

        let mut mined_count = 0u32;
        while mined_count < blocks_to_mine {
            if is_stop_requested(stop_token, use_signal) {
                return Err(shutdown_mine_error(mined_count, blocks_to_mine));
            }

            let mut candidate = {
                let g = self.inner.lock();
                g.chain.prepare_next_block(miner)?
            };

            if let Err(err) = solve_pow_cancellable(&mut candidate.header, &mut || {
                is_stop_requested(stop_token, use_signal)
            }) {
                return Err(if is_stop_requested(stop_token, use_signal) {
                    shutdown_mine_error(mined_count, blocks_to_mine)
                } else {
                    err
                });
            }

            if is_stop_requested(stop_token, use_signal) {
                return Err(shutdown_mine_error(mined_count, blocks_to_mine));
            }

            let committed = {
                let mut g = self.inner.lock();
                if g.chain.tip_hash() != candidate.header.prev_hash {
                    None
                } else {
                    let blk_hash = candidate.block_hash();
                    let _ = g.chain.submit_block(candidate.clone())?;
                    g.storage.record_block(&g.chain, blk_hash)?;
                    Some((
                        candidate,
                        g.peers.iter().copied().collect::<Vec<_>>(),
                        g.listen_addr,
                    ))
                }
            };

            let Some((mined_blk, peers, my_listen)) = committed else {
                Task::yield_now().await;
                continue;
            };

            mined_count = mined_count.saturating_add(1);
            if !peers.is_empty() {
                let gossip = WireMessage::PushBlock {
                    sender_listen: Some(my_listen),
                    block: Box::new(mined_blk),
                };
                for peer in peers {
                    if is_stop_requested(stop_token, use_signal) {
                        return Err(shutdown_mine_error(mined_count, blocks_to_mine));
                    }
                    let _ = exchange_async(peer, &gossip).await;
                }
            }
            Task::yield_now().await;
        }

        let (height, tip_hash, state_root, miner_balance) = {
            let g = self.inner.lock();
            (
                g.chain.tip_height(),
                g.chain.tip_hash(),
                g.chain.state_root(),
                g.chain.ledger().account_of(miner.account_key()).balance,
            )
        };
        Ok(WireMessage::RpcMineResp {
            mined: mined_count,
            height,
            tip_hash,
            state_root,
            miner_balance,
        })
    }

    pub(super) fn handle_import_chain(
        &self,
        blocks: Vec<Block>,
    ) -> CoinResult<(BlockHeight, BlockHash, MerkleRoot)> {
        let (first, rest) = blocks
            .split_first()
            .ok_or_else(|| CoinError::InvalidBlock(String::from("インポート対象が空です")))?;
        let mut g = self.inner.lock();
        if first.block_hash() != g.chain.genesis_hash() {
            return Err(CoinError::InvalidBlock(String::from(
                "バンドルの Genesis ブロックがノード設定と一致しません",
            )));
        }
        let mut applied_any = false;
        for blk in rest {
            if !matches!(g.chain.submit_block(blk.clone())?, AcceptOutcome::Duplicate) {
                applied_any = true;
            }
        }
        if applied_any {
            g.storage.rebuild_after_import(&g.chain)?;
        }
        Ok((
            g.chain.tip_height(),
            g.chain.tip_hash(),
            g.chain.state_root(),
        ))
    }
}
