use alloc::string::String;
use alloc::vec::Vec;
use dotrs::System::Collections::SortedDictionary;

use crate::crypto::Address;
use crate::domain::{
    Amount, BlockHash, BlockHeight, ChainId, Checkpoint, ClockDriftQuota, CoinError, CoinResult,
    CoinbaseTagQuota, CumulativeWork, DaaConfig, DifficultyBits, MAINNET_CHECKPOINTS, MerkleRoot,
    MtpWindow, NetworkProfile, PowNonce, ProtocolVersion, TimestampMs, TxId, WireQuota,
};
use crate::ledger::{BlockUndo, Ledger, Mempool, apply_block_txs};
pub use crate::tx::{Block, BlockHeader, meets_pow_difficulty, solve_pow, solve_pow_cancellable};
use crate::tx::{CoinbaseTx, Transaction, TxWitness, WitnessedTx, compute_block_roots};

const MEDIAN_DIVISOR: usize = 2;

fn invalid_block(msg: &str) -> CoinError {
    CoinError::InvalidBlock(String::from(msg))
}

fn corrupted(msg: &str) -> CoinError {
    CoinError::StorageCorrupted(String::from(msg))
}

fn ensure(cond: bool, msg: &str) -> CoinResult<()> {
    if cond {
        Ok(())
    } else {
        Err(invalid_block(msg))
    }
}

fn ensure_ok(cond: bool, msg: &str) -> CoinResult<()> {
    if cond { Ok(()) } else { Err(corrupted(msg)) }
}

fn collect_txids(blk: &Block, out: &mut Vec<TxId>) {
    for wtx in blk.txs.iter().skip(1) {
        if let Ok(txid) = wtx.txid() {
            out.push(txid);
        }
    }
}

/// ブロック実行・チェーン設定です。
#[derive(Clone, Debug)]
pub struct ChainConfig {
    pub network: NetworkProfile,
    pub chain_id: ChainId,
    pub devnet_difficulty: DifficultyBits,
    pub checkpoints: Vec<Checkpoint>,
}

impl ChainConfig {
    pub fn mainnet(extra_checkpoints: Vec<Checkpoint>) -> Self {
        let mut checkpoints = MAINNET_CHECKPOINTS.to_vec();
        checkpoints.extend(extra_checkpoints);
        Self {
            network: NetworkProfile::Mainnet,
            chain_id: ChainId::MAINNET,
            devnet_difficulty: DifficultyBits::MAINNET_INITIAL,
            checkpoints,
        }
    }

    pub fn devnet(
        chain_id: ChainId,
        difficulty: DifficultyBits,
        checkpoints: Vec<Checkpoint>,
    ) -> Self {
        Self {
            network: NetworkProfile::Devnet,
            chain_id,
            devnet_difficulty: difficulty,
            checkpoints,
        }
    }

    pub fn initial_difficulty(&self) -> DifficultyBits {
        match self.network {
            NetworkProfile::Mainnet => DifficultyBits::MAINNET_INITIAL,
            NetworkProfile::Devnet => self.devnet_difficulty,
        }
    }

    /// 決定論的 Genesis Block を生成します。
    pub fn build_genesis_block(&self) -> CoinResult<Block> {
        let (ts, tag) = match self.network {
            NetworkProfile::Mainnet => (
                TimestampMs::MAINNET_GENESIS,
                CoinbaseTagQuota::MAINNET_GENESIS_TAG,
            ),
            NetworkProfile::Devnet => (
                TimestampMs::DEVNET_GENESIS,
                CoinbaseTagQuota::DEVNET_GENESIS_TAG,
            ),
        };
        let txs = alloc::vec![WitnessedTx {
            tx: Transaction::Coinbase(CoinbaseTx {
                chain_id: self.chain_id,
                height: BlockHeight::GENESIS,
                miner: Address::genesis_burn(),
                reward: Amount::ZERO,
                extra_tag: tag.to_vec(),
            }),
            witness: TxWitness::CoinbaseEmpty,
        }];
        let (tx_root, witness_root) = compute_block_roots(&txs)?;
        let mut header = BlockHeader {
            version: ProtocolVersion::CURRENT,
            chain_id: self.chain_id,
            height: BlockHeight::GENESIS,
            prev_hash: BlockHash::ZERO,
            tx_root,
            witness_root,
            state_root: Ledger::new().compute_state_root(),
            timestamp_ms: ts,
            difficulty_bits: self.initial_difficulty(),
            pow_nonce: PowNonce::ZERO,
        };
        let _ = solve_pow(&mut header)?;
        Ok(Block { header, txs })
    }
}

/// ブロック検証結果です。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AcceptOutcome {
    Duplicate,
    ExtendedTip {
        hash: BlockHash,
        height: BlockHeight,
    },
    Reorged {
        new_tip: BlockHash,
        new_height: BlockHeight,
        old_tip: BlockHash,
    },
    StoredSideBranch {
        hash: BlockHash,
        height: BlockHeight,
    },
}

/// インメモリ世界状態の最小スナップショット（`MemorySnapshot` 保存用）です。
#[derive(Clone, Debug)]
pub struct ChainSnapshot {
    pub blocks: SortedDictionary<BlockHash, Block>,
    pub undos: SortedDictionary<BlockHash, BlockUndo>,
    pub active_hashes: Vec<BlockHash>,
    pub tip_hash: BlockHash,
    pub tip_height: BlockHeight,
    pub cumulative_work: CumulativeWork,
    pub ledger: Ledger,
}

/// ブロックツリー・累積ワーク・MTP・DAA・Reorg を統括するコンセンサスエンジンです。
pub struct BlockChain {
    config: ChainConfig,
    genesis_hash: BlockHash,
    blocks: SortedDictionary<BlockHash, Block>,
    undos: SortedDictionary<BlockHash, BlockUndo>,
    works: SortedDictionary<BlockHash, CumulativeWork>,
    active_hashes: Vec<BlockHash>,
    tip_hash: BlockHash,
    tip_height: BlockHeight,
    cumulative_work: CumulativeWork,
    ledger: Ledger,
    mempool: Mempool,
}

impl BlockChain {
    pub fn create(config: ChainConfig) -> CoinResult<Self> {
        let genesis = config.build_genesis_block()?;
        let genesis_hash = genesis.block_hash();
        let genesis_work = genesis.header.difficulty_bits.block_work();
        check_checkpoint_hash(&config.checkpoints, BlockHeight::GENESIS, genesis_hash)?;
        let mut blocks = SortedDictionary::new();
        blocks.insert(genesis_hash, genesis);
        let mut undos = SortedDictionary::new();
        undos.insert(genesis_hash, BlockUndo::new());
        let mut works = SortedDictionary::new();
        works.insert(genesis_hash, genesis_work);
        Ok(Self {
            config,
            genesis_hash,
            blocks,
            undos,
            works,
            active_hashes: alloc::vec![genesis_hash],
            tip_hash: genesis_hash,
            tip_height: BlockHeight::GENESIS,
            cumulative_work: genesis_work,
            ledger: Ledger::new(),
            mempool: Mempool::new(),
        })
    }

    /// 永続化スナップショットからコンセンサス状態を検証付きで復元します。
    pub fn restore_from_snapshot(config: ChainConfig, snap: ChainSnapshot) -> CoinResult<Self> {
        let expected_genesis = config.build_genesis_block()?.block_hash();
        ensure_ok(
            snap.active_hashes.first().copied() == Some(expected_genesis),
            "復元データの Genesis ハッシュが一致しません",
        )?;
        let tip_blk = snap
            .blocks
            .get(&snap.tip_hash)
            .ok_or_else(|| corrupted("先端ブロックがブロック辞書内に不在です"))?;
        ensure_ok(
            snap.active_hashes.last().copied() == Some(snap.tip_hash),
            "アクティブチェーン末尾と tip_hash が不一致です",
        )?;
        ensure_ok(
            snap.ledger.compute_state_root() == tip_blk.header.state_root,
            "復元 Ledger の StateRoot が先端ブロックと不一致です",
        )?;
        let mut works = SortedDictionary::new();
        let mut acc_work = CumulativeWork::ZERO;
        for &h in &snap.active_hashes {
            let blk = snap
                .blocks
                .get(&h)
                .ok_or_else(|| corrupted("アクティブブロックが欠損しています"))?;
            check_checkpoint_hash(&config.checkpoints, blk.header.height, h)?;
            acc_work = acc_work.checked_add(blk.header.difficulty_bits.block_work())?;
            works.insert(h, acc_work);
        }
        ensure_ok(
            acc_work == snap.cumulative_work,
            "復元データの累積ワークが整合しません",
        )?;
        let all_keys: Vec<BlockHash> = snap.blocks.keys().copied().collect();
        for key in all_keys {
            if !works.contains_key(&key) {
                works.insert(key, compute_branch_work(&snap.blocks, key)?);
            }
        }
        Ok(Self {
            config,
            genesis_hash: expected_genesis,
            blocks: snap.blocks,
            undos: snap.undos,
            works,
            active_hashes: snap.active_hashes,
            tip_hash: snap.tip_hash,
            tip_height: snap.tip_height,
            cumulative_work: snap.cumulative_work,
            ledger: snap.ledger,
            mempool: Mempool::new(),
        })
    }

    pub fn config(&self) -> &ChainConfig {
        &self.config
    }
    pub const fn genesis_hash(&self) -> BlockHash {
        self.genesis_hash
    }
    pub const fn tip_hash(&self) -> BlockHash {
        self.tip_hash
    }
    pub const fn tip_height(&self) -> BlockHeight {
        self.tip_height
    }
    pub const fn cumulative_work(&self) -> CumulativeWork {
        self.cumulative_work
    }
    pub fn ledger(&self) -> &Ledger {
        &self.ledger
    }
    pub fn mempool(&self) -> &Mempool {
        &self.mempool
    }
    pub fn mempool_mut(&mut self) -> &mut Mempool {
        &mut self.mempool
    }
    pub fn tip_block(&self) -> CoinResult<&Block> {
        self.blocks
            .get(&self.tip_hash)
            .ok_or_else(|| corrupted("先端ブロックが不在です"))
    }
    pub fn block(&self, hash: &BlockHash) -> Option<&Block> {
        self.blocks.get(hash)
    }
    pub fn undo(&self, hash: &BlockHash) -> Option<&BlockUndo> {
        self.undos.get(hash)
    }
    pub fn active_hash_at(&self, height: BlockHeight) -> Option<BlockHash> {
        let idx = usize::try_from(height.as_u64()).ok()?;
        self.active_hashes.get(idx).copied()
    }
    pub fn state_root(&self) -> MerkleRoot {
        self.ledger.compute_state_root()
    }

    pub fn active_blocks(&self) -> CoinResult<Vec<Block>> {
        let mut out = Vec::with_capacity(self.active_hashes.len());
        for h in &self.active_hashes {
            let blk = self
                .blocks
                .get(h)
                .ok_or_else(|| corrupted("アクティブブロックが欠損しています"))?;
            out.push(blk.clone());
        }
        Ok(out)
    }

    pub fn snapshot(&self) -> ChainSnapshot {
        ChainSnapshot {
            blocks: self.blocks.clone(),
            undos: self.undos.clone(),
            active_hashes: self.active_hashes.clone(),
            tip_hash: self.tip_hash,
            tip_height: self.tip_height,
            cumulative_work: self.cumulative_work,
            ledger: self.ledger.clone(),
        }
    }

    fn highest_passed_checkpoint(&self) -> Option<BlockHeight> {
        let mut best: Option<BlockHeight> = None;
        for cp in &self.config.checkpoints {
            if cp.height <= self.tip_height && self.active_hash_at(cp.height) == Some(cp.block_hash)
            {
                best = match best {
                    Some(prev) if prev >= cp.height => Some(prev),
                    _ => Some(cp.height),
                };
            }
        }
        best
    }

    /// 親ブロックから直前最大 `MtpWindow::BLOCKS`（11）件の中央値時刻（MTP）を算出します。
    pub fn compute_mtp(&self, parent_hash: BlockHash) -> CoinResult<TimestampMs> {
        let mut timestamps: Vec<u64> = Vec::with_capacity(MtpWindow::BLOCKS);
        let mut cur = parent_hash;
        for _ in 0..MtpWindow::BLOCKS {
            let blk = self
                .blocks
                .get(&cur)
                .ok_or_else(|| invalid_block("MTP 算出中に親ブロック不在"))?;
            timestamps.push(blk.header.timestamp_ms.as_u64());
            if blk.header.height == BlockHeight::GENESIS {
                break;
            }
            cur = blk.header.prev_hash;
        }
        timestamps.sort();
        Ok(TimestampMs::from_raw(
            timestamps
                .get(timestamps.len() / MEDIAN_DIVISOR)
                .copied()
                .unwrap_or(0),
        ))
    }

    /// 隙間ゼロ DAA に従って次のブロックの要求難易度を算出します。
    pub fn expected_difficulty(
        &self,
        parent_hash: BlockHash,
        next_height: BlockHeight,
    ) -> CoinResult<DifficultyBits> {
        if self.config.network == NetworkProfile::Devnet {
            return Ok(self.config.devnet_difficulty);
        }
        if next_height.as_u64() <= DaaConfig::WINDOW_BLOCKS {
            return Ok(DifficultyBits::MAINNET_INITIAL);
        }
        let end_blk = self
            .blocks
            .get(&parent_hash)
            .ok_or_else(|| invalid_block("DAA 算出時に親ブロック不在"))?;
        if !end_blk
            .header
            .height
            .as_u64()
            .is_multiple_of(DaaConfig::WINDOW_BLOCKS)
        {
            return Ok(end_blk.header.difficulty_bits);
        }
        let mut cur = parent_hash;
        for _ in 0..DaaConfig::WINDOW_BLOCKS {
            cur = self
                .blocks
                .get(&cur)
                .ok_or_else(|| invalid_block("DAA 祖先ブロック不在"))?
                .header
                .prev_hash;
        }
        let start_blk = self
            .blocks
            .get(&cur)
            .ok_or_else(|| invalid_block("DAA 開始ブロック不在"))?;
        let elapsed = end_blk
            .header
            .timestamp_ms
            .as_u64()
            .saturating_sub(start_blk.header.timestamp_ms.as_u64());
        if elapsed < DaaConfig::FAST_THRESHOLD_MS {
            Ok(end_blk.header.difficulty_bits.incremented())
        } else if elapsed > DaaConfig::SLOW_THRESHOLD_MS {
            Ok(end_blk.header.difficulty_bits.decremented_mainnet())
        } else {
            Ok(end_blk.header.difficulty_bits)
        }
    }

    /// 現在の先端から未採掘の次候補ブロックを構築します（PoW 探索とコミットはロック外で実施可能）。
    pub fn prepare_next_block(&self, miner: Address) -> CoinResult<Block> {
        let parent_hash = self.tip_hash;
        let next_height = self.tip_height.next()?;
        let mtp = self.compute_mtp(parent_hash)?;
        let ts_ms = TimestampMs::now()
            .as_u64()
            .max(mtp.as_u64().saturating_add(1));
        let difficulty = self.expected_difficulty(parent_hash, next_height)?;
        let max_transfers = WireQuota::MAX_TXS_PER_BLOCK.saturating_sub(1);
        let (selected, fees) =
            self.mempool
                .select_for_block(self.config.chain_id, &self.ledger, max_transfers);
        let reward = next_height.block_subsidy().checked_add_fee(fees)?;
        let mut txs = Vec::with_capacity(selected.len().saturating_add(1));
        txs.push(WitnessedTx {
            tx: Transaction::Coinbase(CoinbaseTx {
                chain_id: self.config.chain_id,
                height: next_height,
                miner,
                reward,
                extra_tag: Vec::new(),
            }),
            witness: TxWitness::CoinbaseEmpty,
        });
        txs.extend(selected);
        let mut sim_ledger = self.ledger.clone();
        let _ = apply_block_txs(
            &txs,
            &mut sim_ledger,
            self.config.chain_id,
            next_height,
            false,
        )?;
        let (tx_root, witness_root) = compute_block_roots(&txs)?;
        let header = BlockHeader {
            version: ProtocolVersion::CURRENT,
            chain_id: self.config.chain_id,
            height: next_height,
            prev_hash: parent_hash,
            tx_root,
            witness_root,
            state_root: sim_ledger.compute_state_root(),
            timestamp_ms: TimestampMs::from_raw(ts_ms),
            difficulty_bits: difficulty,
            pow_nonce: PowNonce::ZERO,
        };
        Ok(Block { header, txs })
    }

    fn validate_header_and_roots(
        &self,
        block: &Block,
        hash: BlockHash,
    ) -> CoinResult<(BlockHash, BlockHeight)> {
        ensure(
            block.header.version == ProtocolVersion::CURRENT,
            "未対応のブロックバージョンです",
        )?;
        ensure(
            block.header.chain_id == self.config.chain_id,
            "chain_id が一致しません",
        )?;
        ensure(
            block.header.height != BlockHeight::GENESIS,
            "別 Genesis ブロックは拒否されます",
        )?;
        let parent_hash = block.header.prev_hash;
        let parent_blk = self
            .blocks
            .get(&parent_hash)
            .ok_or_else(|| invalid_block("未知の親ブロックハッシュです"))?;
        let expected_height = parent_blk.header.height.next()?;
        ensure(
            block.header.height == expected_height,
            "ブロック高が連続していません",
        )?;
        check_checkpoint_hash(&self.config.checkpoints, block.header.height, hash)?;
        let expected_diff = self.expected_difficulty(parent_hash, expected_height)?;
        ensure(
            block.header.difficulty_bits == expected_diff,
            "ブロック難易度が期待値と一致しません",
        )?;
        ensure(
            meets_pow_difficulty(&hash, block.header.difficulty_bits),
            "PoW 難易度条件を満たしていません",
        )?;
        let mtp = self.compute_mtp(parent_hash)?;
        let max_future = TimestampMs::now()
            .as_u64()
            .saturating_add(ClockDriftQuota::MAX_FUTURE_MS);
        let ts = block.header.timestamp_ms.as_u64();
        ensure(
            ts > mtp.as_u64() && ts <= max_future,
            "ブロック時刻が MTP/未来制限範囲外です",
        )?;
        ensure(
            !block.txs.is_empty() && block.txs.len() <= WireQuota::MAX_TXS_PER_BLOCK,
            "トランザクション数が規定範囲外です",
        )?;
        let (tx_root, witness_root) = compute_block_roots(&block.txs)?;
        ensure(
            tx_root == block.header.tx_root && witness_root == block.header.witness_root,
            "tx_root または witness_root 不一致",
        )?;
        Ok((parent_hash, expected_height))
    }

    fn insert_entry(
        &mut self,
        hash: BlockHash,
        block: Block,
        undo: BlockUndo,
        work: CumulativeWork,
    ) {
        self.blocks.insert(hash, block);
        self.undos.insert(hash, undo);
        self.works.insert(hash, work);
    }

    /// 受信ブロックを完全検証し、先端延長・サイド分岐保存・`BlockUndo` 自動 Reorg を行います。
    pub fn submit_block(&mut self, block: Block) -> CoinResult<AcceptOutcome> {
        let hash = block.block_hash();
        if self.blocks.contains_key(&hash) {
            return Ok(AcceptOutcome::Duplicate);
        }
        let (parent_hash, expected_height) = self.validate_header_and_roots(&block, hash)?;
        let is_tip_ext = parent_hash == self.tip_hash;
        let reorg_plan = if is_tip_ext {
            None
        } else {
            Some(self.compute_reorg_path(parent_hash)?)
        };

        // 親時点の台帳を BlockUndo 巻き戻し＋分岐前進で構築（Reorg 整合を毎回検証）
        let mut next_ledger = self.ledger.clone();
        if let Some((_, ref rewind, ref forward)) = reorg_plan {
            for rew_hash in rewind {
                let rew_undo = self
                    .undos
                    .get(rew_hash)
                    .ok_or_else(|| corrupted("巻き戻し用 BlockUndo が欠損しています"))?;
                next_ledger.apply_undo(rew_undo);
            }
            for fwd_hash in forward {
                let fwd_blk = self
                    .blocks
                    .get(fwd_hash)
                    .ok_or_else(|| corrupted("Reorg 対象ブロックが欠損しています"))?;
                let _ = apply_block_txs(
                    &fwd_blk.txs,
                    &mut next_ledger,
                    self.config.chain_id,
                    fwd_blk.header.height,
                    false,
                )?;
            }
        }

        let undo = apply_block_txs(
            &block.txs,
            &mut next_ledger,
            self.config.chain_id,
            expected_height,
            true,
        )?;
        if next_ledger.compute_state_root() != block.header.state_root {
            return Err(invalid_block("state_root が台帳遷移結果と一致しません"));
        }
        let parent_work = self
            .works
            .get(&parent_hash)
            .copied()
            .unwrap_or(CumulativeWork::ZERO);
        let new_work = parent_work.checked_add(block.header.difficulty_bits.block_work())?;

        if is_tip_ext {
            self.insert_entry(hash, block, undo, new_work);
            self.active_hashes.push(hash);
            self.tip_hash = hash;
            self.tip_height = expected_height;
            self.cumulative_work = new_work;
            self.ledger = next_ledger;
            self.remove_block_txs_from_mempool(hash);
            return Ok(AcceptOutcome::ExtendedTip {
                hash,
                height: expected_height,
            });
        }

        let is_heavier = new_work > self.cumulative_work
            || (new_work == self.cumulative_work && hash < self.tip_hash);
        if !is_heavier {
            self.insert_entry(hash, block, undo, new_work);
            return Ok(AcceptOutcome::StoredSideBranch {
                hash,
                height: expected_height,
            });
        }

        let Some((common_height, rewind_hashes, forward_hashes)) = reorg_plan else {
            return Err(invalid_block("Reorg 経路が空です"));
        };
        if let Some(cp_h) = self.highest_passed_checkpoint()
            && common_height < cp_h
        {
            return Err(CoinError::CheckpointReorgForbidden(cp_h.as_u64()));
        }

        let old_tip = self.tip_hash;
        let mut orphaned_txs: Vec<WitnessedTx> = Vec::new();
        for rew_hash in &rewind_hashes {
            if let Some(blk) = self.blocks.get(rew_hash) {
                orphaned_txs.extend(blk.txs.iter().skip(1).cloned());
            }
            let _ = self.active_hashes.pop();
        }
        self.active_hashes.extend(forward_hashes.iter().copied());
        self.active_hashes.push(hash);
        self.insert_entry(hash, block, undo, new_work);
        self.tip_hash = hash;
        self.tip_height = expected_height;
        self.cumulative_work = new_work;
        self.ledger = next_ledger;
        self.reconcile_mempool_after_reorg(&forward_hashes, hash, orphaned_txs);

        Ok(AcceptOutcome::Reorged {
            new_tip: hash,
            new_height: expected_height,
            old_tip,
        })
    }

    fn reconcile_mempool_after_reorg(
        &mut self,
        forward_hashes: &[BlockHash],
        new_tip: BlockHash,
        orphaned_txs: Vec<WitnessedTx>,
    ) {
        let mut new_ids: Vec<TxId> = Vec::new();
        for h in forward_hashes.iter().chain(core::iter::once(&new_tip)) {
            if let Some(blk) = self.blocks.get(h) {
                collect_txids(blk, &mut new_ids);
            }
        }
        for wtx in orphaned_txs {
            if let Ok(txid) = wtx.txid()
                && !new_ids.contains(&txid)
            {
                let _ = self
                    .mempool
                    .insert_checked(wtx, self.config.chain_id, &self.ledger);
            }
        }
        for txid in &new_ids {
            self.mempool.remove_txid(txid);
        }
        self.mempool
            .reconcile_with_ledger(self.config.chain_id, &self.ledger);
    }

    fn remove_block_txs_from_mempool(&mut self, block_hash: BlockHash) {
        let mut ids = Vec::new();
        if let Some(blk) = self.blocks.get(&block_hash) {
            collect_txids(blk, &mut ids);
        }
        for txid in ids {
            self.mempool.remove_txid(&txid);
        }
    }

    fn compute_reorg_path(
        &self,
        new_parent: BlockHash,
    ) -> CoinResult<(BlockHeight, Vec<BlockHash>, Vec<BlockHash>)> {
        let mut forward = Vec::new();
        let mut cur = new_parent;
        loop {
            let blk = self
                .blocks
                .get(&cur)
                .ok_or_else(|| invalid_block("共通祖先探索中にブロック不在"))?;
            if self.active_hash_at(blk.header.height) == Some(cur) {
                let common_h = blk.header.height;
                let mut rewind = Vec::new();
                let mut r_idx = self.active_hashes.len();
                while r_idx > (common_h.as_u64() as usize).saturating_add(1) {
                    r_idx = r_idx.saturating_sub(1);
                    if let Some(&old_h) = self.active_hashes.get(r_idx) {
                        rewind.push(old_h);
                    }
                }
                forward.reverse();
                return Ok((common_h, rewind, forward));
            }
            if blk.header.height == BlockHeight::GENESIS {
                return Err(invalid_block("Genesis が異なる分岐は接続できません"));
            }
            forward.push(cur);
            cur = blk.header.prev_hash;
        }
    }
}

fn check_checkpoint_hash(
    checkpoints: &[Checkpoint],
    height: BlockHeight,
    actual: BlockHash,
) -> CoinResult<()> {
    for cp in checkpoints {
        if cp.height == height && cp.block_hash != actual {
            return Err(CoinError::CheckpointMismatch(height.as_u64()));
        }
    }
    Ok(())
}

fn compute_branch_work(
    blocks: &SortedDictionary<BlockHash, Block>,
    start: BlockHash,
) -> CoinResult<CumulativeWork> {
    let mut cur = start;
    let mut total = CumulativeWork::ZERO;
    loop {
        let blk = blocks
            .get(&cur)
            .ok_or_else(|| corrupted("分岐ブロックの親が欠損しています"))?;
        total = total.checked_add(blk.header.difficulty_bits.block_work())?;
        if blk.header.height == BlockHeight::GENESIS {
            return Ok(total);
        }
        cur = blk.header.prev_hash;
    }
}
