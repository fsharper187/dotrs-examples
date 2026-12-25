use alloc::boxed::Box;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use core::net::SocketAddr;

use crate::chain::{AcceptOutcome, Block};
use crate::domain::{BlockHash, BlockHeight, CoinError, CoinResult, CumulativeWork, WireQuota};
use crate::tx::WitnessedTx;
use crate::wire::{WireMessage, exchange_async};

use super::NodeHandle;

impl NodeHandle {
    pub(super) fn handle_get_blocks(
        &self,
        start_height: BlockHeight,
        max_count: u32,
    ) -> WireMessage {
        let count = max_count.min(WireQuota::MAX_BLOCKS_PER_BATCH);
        let mut blocks = Vec::new();
        let g = self.inner.lock();
        let mut h_raw = start_height.as_u64();
        let tip_raw = g.chain.tip_height().as_u64();
        let mut added = 0u32;
        while added < count && h_raw <= tip_raw {
            if let Some(hash) = g.chain.active_hash_at(BlockHeight::from_raw(h_raw))
                && let Some(blk) = g.chain.block(&hash)
            {
                blocks.push(blk.clone());
            }
            h_raw = h_raw.saturating_add(1);
            added = added.saturating_add(1);
        }
        WireMessage::Blocks { blocks }
    }

    pub(super) async fn accept_and_gossip_tx_async(&self, wtx: WitnessedTx) -> CoinResult<bool> {
        let (is_new, peers) = {
            let mut g = self.inner.lock();
            let cid = g.chain.config().chain_id;
            let ledger = g.chain.ledger().clone();
            let added = g
                .chain
                .mempool_mut()
                .insert_checked(wtx.clone(), cid, &ledger)?;
            (added, g.peers.iter().copied().collect::<Vec<_>>())
        };
        if is_new {
            let gossip = WireMessage::PushTx { wtx };
            for peer in peers {
                let _ = exchange_async(peer, &gossip).await;
            }
        }
        Ok(is_new)
    }

    pub(super) async fn handle_push_block_async(
        &self,
        sender_listen: Option<SocketAddr>,
        block: Block,
    ) -> CoinResult<WireMessage> {
        let blk_hash = block.block_hash();
        let parent_known = {
            let mut g = self.inner.lock();
            if let Some(addr) = sender_listen
                && addr != g.listen_addr
                && g.peers.len() < WireQuota::MAX_PEERS
            {
                g.peers.insert(addr);
            }
            g.chain.block(&block.header.prev_hash).is_some()
        };
        if !parent_known {
            let Some(peer) = sender_listen else {
                return Err(CoinError::InvalidBlock(String::from(
                    "未知の親ブロックで送信元アドレスが不明です",
                )));
            };
            self.sync_from_peer_async(peer).await?;
            return Ok(WireMessage::P2pAck {
                accepted: true,
                detail: String::from("synced"),
            });
        }
        let (outcome, peers, my_listen) = {
            let mut g = self.inner.lock();
            let outcome = g.chain.submit_block(block.clone())?;
            if !matches!(outcome, AcceptOutcome::Duplicate) {
                g.storage.record_block(&g.chain, blk_hash)?;
            }
            (
                outcome,
                g.peers.iter().copied().collect::<Vec<_>>(),
                g.listen_addr,
            )
        };
        if matches!(
            outcome,
            AcceptOutcome::ExtendedTip { .. } | AcceptOutcome::Reorged { .. }
        ) {
            let gossip = WireMessage::PushBlock {
                sender_listen: Some(my_listen),
                block: Box::new(block),
            };
            for peer in peers {
                if Some(peer) != sender_listen {
                    let _ = exchange_async(peer, &gossip).await;
                }
            }
        }
        Ok(WireMessage::P2pAck {
            accepted: true,
            detail: String::from("ok"),
        })
    }

    pub async fn add_peer_and_sync_async(
        &self,
        peer_addr: SocketAddr,
    ) -> CoinResult<(BlockHeight, BlockHash)> {
        let (my_cid, my_listen, my_h, my_tip, my_work, tip_blk) = {
            let g = self.inner.lock();
            (
                g.chain.config().chain_id,
                g.listen_addr,
                g.chain.tip_height(),
                g.chain.tip_hash(),
                g.chain.cumulative_work(),
                g.chain.tip_block()?.clone(),
            )
        };
        if peer_addr == my_listen {
            return Err(CoinError::NodeError(String::from(
                "自ノード自身をピアに追加することはできません",
            )));
        }
        let hello = WireMessage::Hello {
            chain_id: my_cid,
            listen_addr: Some(my_listen),
            tip_height: my_h,
            tip_hash: my_tip,
            cumulative_work: my_work,
        };
        let WireMessage::HelloAck {
            chain_id: peer_cid,
            accepted,
            tip_hash: peer_tip,
            cumulative_work: peer_work,
            ..
        } = exchange_async(peer_addr, &hello).await?
        else {
            return Err(CoinError::NetworkError(String::from(
                "ピアから有効な HelloAck が返されませんでした",
            )));
        };
        if !accepted || peer_cid != my_cid {
            return Err(CoinError::NodeError(format!(
                "ピアとの chain_id 不一致 (local={}, peer={})",
                my_cid.as_u32(),
                peer_cid.as_u32()
            )));
        }
        {
            let mut g = self.inner.lock();
            if g.peers.len() < WireQuota::MAX_PEERS {
                g.peers.insert(peer_addr);
            }
        }
        if is_branch_heavier(peer_work, peer_tip, my_work, my_tip) {
            self.sync_from_peer_async(peer_addr).await?;
        } else if is_branch_heavier(my_work, my_tip, peer_work, peer_tip) {
            let push = WireMessage::PushBlock {
                sender_listen: Some(my_listen),
                block: Box::new(tip_blk),
            };
            let _ = exchange_async(peer_addr, &push).await;
        }
        let g = self.inner.lock();
        Ok((g.chain.tip_height(), g.chain.tip_hash()))
    }

    async fn sync_from_peer_async(&self, peer_addr: SocketAddr) -> CoinResult<()> {
        let mut probe_h = { self.inner.lock().chain.tip_height().as_u64() };
        let common_start = loop {
            let req = WireMessage::GetBlocks {
                start_height: BlockHeight::from_raw(probe_h),
                max_count: 1,
            };
            let WireMessage::Blocks { blocks } = exchange_async(peer_addr, &req).await? else {
                return Err(CoinError::NetworkError(String::from(
                    "GetBlocks 応答が不正です",
                )));
            };
            if let Some(remote_blk) = blocks.first() {
                let remote_hash = remote_blk.block_hash();
                let matches = self
                    .inner
                    .lock()
                    .chain
                    .active_hash_at(BlockHeight::from_raw(probe_h))
                    == Some(remote_hash);
                if matches {
                    break probe_h.saturating_add(1);
                }
            }
            if probe_h == 0 {
                return Err(CoinError::InvalidBlock(String::from(
                    "ピアと Genesis ブロックが一致しません",
                )));
            }
            probe_h = probe_h.saturating_sub(1);
        };

        let mut next_h = common_start;
        let mut last_tip_blk: Option<Block> = None;
        loop {
            let req = WireMessage::GetBlocks {
                start_height: BlockHeight::from_raw(next_h),
                max_count: WireQuota::MAX_BLOCKS_PER_BATCH,
            };
            let WireMessage::Blocks { blocks } = exchange_async(peer_addr, &req).await? else {
                return Err(CoinError::NetworkError(String::from(
                    "GetBlocks バッチ応答が不正です",
                )));
            };
            if blocks.is_empty() {
                break;
            }
            let fetched = blocks.len() as u64;
            {
                let mut g = self.inner.lock();
                for blk in blocks {
                    let h = blk.block_hash();
                    let outcome = g.chain.submit_block(blk.clone())?;
                    if !matches!(outcome, AcceptOutcome::Duplicate) {
                        g.storage.record_block(&g.chain, h)?;
                    }
                    if matches!(
                        outcome,
                        AcceptOutcome::ExtendedTip { .. } | AcceptOutcome::Reorged { .. }
                    ) {
                        last_tip_blk = Some(blk);
                    }
                }
            }
            next_h = next_h.saturating_add(fetched);
            if fetched < WireQuota::MAX_BLOCKS_PER_BATCH as u64 {
                break;
            }
        }
        if let Some(tip_blk) = last_tip_blk {
            let (peers, my_listen) = {
                let g = self.inner.lock();
                (g.peers.iter().copied().collect::<Vec<_>>(), g.listen_addr)
            };
            let gossip = WireMessage::PushBlock {
                sender_listen: Some(my_listen),
                block: Box::new(tip_blk),
            };
            for peer in peers {
                if peer != peer_addr {
                    let _ = exchange_async(peer, &gossip).await;
                }
            }
        }
        Ok(())
    }
}

fn is_branch_heavier(
    cand_work: CumulativeWork,
    cand_tip: BlockHash,
    cur_work: CumulativeWork,
    cur_tip: BlockHash,
) -> bool {
    cand_work > cur_work || (cand_work == cur_work && cand_tip < cur_tip)
}
