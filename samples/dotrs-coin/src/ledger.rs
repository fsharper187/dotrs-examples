use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use dotrs::System::Collections::SortedDictionary;

use crate::codec::{BinaryReader, BinaryWriter};
use crate::crypto::{Address, compute_merkle_root};
use crate::domain::{
    ACCOUNT_KEY_LEN, AccountKey21, AccountNonce, Amount, BlockHeight, ChainId, CoinError,
    CoinResult, Fee, MerkleRoot, TxId, WireQuota,
};
use crate::tx::{CoinbaseTx, Transaction, TransferTx, TxWitness, WitnessedTx};

const PREV_TAG_ABSENT: u8 = 0x00;
const PREV_TAG_EXISTED: u8 = 0x01;
const BALANCE_END: usize = ACCOUNT_KEY_LEN + core::mem::size_of::<u64>();
const STATE_LEAF_BYTES: usize = BALANCE_END + core::mem::size_of::<u64>();

/// 単一口座の状態（残高・単調増加ノンス）です。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AccountState {
    pub balance: Amount,
    pub nonce: AccountNonce,
}

impl AccountState {
    pub const EMPTY: Self = Self {
        balance: Amount::ZERO,
        nonce: AccountNonce::INITIAL,
    };
}

/// ブロック適用前の口座スナップショットです。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PreviousAccount {
    Absent,
    Existed(AccountState),
}

/// Reorg 時の厳密な巻き戻し記録です。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlockUndo {
    pub entries: SortedDictionary<AccountKey21, PreviousAccount>,
}

impl BlockUndo {
    pub fn new() -> Self {
        Self {
            entries: SortedDictionary::new(),
        }
    }

    pub fn record_before(&mut self, key: AccountKey21, ledger: &Ledger) {
        if self.entries.contains_key(&key) {
            return;
        }
        let prev = match ledger.accounts.get(&key) {
            Some(&state) => PreviousAccount::Existed(state),
            None => PreviousAccount::Absent,
        };
        self.entries.insert(key, prev);
    }

    pub fn encode(&self, writer: &mut BinaryWriter) -> CoinResult<()> {
        writer.write_count(self.entries.len(), WireQuota::MAX_UNDO_ENTRIES)?;
        for (key, prev) in &self.entries {
            writer.write_raw(key.as_bytes());
            match prev {
                PreviousAccount::Absent => writer.write_u8(PREV_TAG_ABSENT),
                PreviousAccount::Existed(state) => {
                    writer.write_u8(PREV_TAG_EXISTED);
                    writer.write_u64(state.balance.as_u64());
                    writer.write_u64(state.nonce.as_u64());
                }
            }
        }
        Ok(())
    }

    pub fn decode(reader: &mut BinaryReader<'_>) -> CoinResult<Self> {
        let count = reader.read_count(WireQuota::MAX_UNDO_ENTRIES)?;
        let mut entries = SortedDictionary::new();
        for _ in 0..count {
            let key = AccountKey21::from_bytes(reader.read_fixed::<ACCOUNT_KEY_LEN>()?);
            let prev = match reader.read_u8()? {
                PREV_TAG_ABSENT => PreviousAccount::Absent,
                PREV_TAG_EXISTED => {
                    let balance = Amount::from_raw(reader.read_u64()?);
                    let nonce = AccountNonce::from_raw(reader.read_u64()?);
                    PreviousAccount::Existed(AccountState { balance, nonce })
                }
                other => {
                    return Err(CoinError::InvalidEncoding(format!(
                        "未知の BlockUndo タグです: 0x{other:02x}"
                    )));
                }
            };
            entries.insert(key, prev);
        }
        Ok(Self { entries })
    }
}

/// Account + Nonce 台帳です（21 バイト口座キー昇順で常時正規化）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ledger {
    accounts: SortedDictionary<AccountKey21, AccountState>,
}

impl Ledger {
    pub fn new() -> Self {
        Self {
            accounts: SortedDictionary::new(),
        }
    }

    pub fn account_of(&self, key: AccountKey21) -> AccountState {
        self.accounts
            .get(&key)
            .copied()
            .unwrap_or(AccountState::EMPTY)
    }

    /// 送金トランザクション 1 件を検証して台帳へ適用し、変更前スナップショットを記録します。
    pub fn apply_transfer(&mut self, tr: &TransferTx, undo: &mut BlockUndo) -> CoinResult<()> {
        let from_key = tr.from.account_key();
        let to_key = tr.to.account_key();
        let sender = self
            .accounts
            .get(&from_key)
            .copied()
            .ok_or(CoinError::InsufficientBalance)?;

        if sender.nonce != tr.nonce {
            return Err(CoinError::NonceMismatch {
                expected: sender.nonce.as_u64(),
                actual: tr.nonce.as_u64(),
            });
        }
        let total_debit = tr.amount.checked_add_fee(tr.fee)?;
        let next_sender_balance = sender.balance.checked_sub(total_debit)?;
        let next_sender_nonce = sender.nonce.next()?;

        let receiver_existing = self.accounts.get(&to_key).copied();
        if receiver_existing.is_none() && from_key != to_key && tr.amount < Amount::MIN_NEW_ACCOUNT
        {
            return Err(CoinError::DustNewAccount {
                actual: tr.amount.as_u64(),
                minimum: Amount::MIN_NEW_ACCOUNT_RAW,
            });
        }

        undo.record_before(from_key, self);
        if from_key != to_key {
            undo.record_before(to_key, self);
        }

        if from_key == to_key {
            let self_balance = next_sender_balance.checked_add(tr.amount)?;
            self.accounts.insert(
                from_key,
                AccountState {
                    balance: self_balance,
                    nonce: next_sender_nonce,
                },
            );
        } else {
            self.accounts.insert(
                from_key,
                AccountState {
                    balance: next_sender_balance,
                    nonce: next_sender_nonce,
                },
            );
            let recv = receiver_existing.unwrap_or(AccountState::EMPTY);
            let next_recv_balance = recv.balance.checked_add(tr.amount)?;
            self.accounts.insert(
                to_key,
                AccountState {
                    balance: next_recv_balance,
                    nonce: recv.nonce,
                },
            );
        }
        Ok(())
    }

    /// Coinbase トランザクションを適用します（報酬 0 の Genesis では口座を生成しません）。
    pub fn apply_coinbase(&mut self, cb: &CoinbaseTx, undo: &mut BlockUndo) -> CoinResult<()> {
        if cb.reward == Amount::ZERO {
            return Ok(());
        }
        let miner_key = cb.miner.account_key();
        undo.record_before(miner_key, self);
        let current = self.account_of(miner_key);
        let next_balance = current.balance.checked_add(cb.reward)?;
        if next_balance > Amount::MAX_SUPPLY {
            return Err(CoinError::NumericOverflow(
                "口座残高が総発行上限 (21,000,000 COIN) を超えました",
            ));
        }
        self.accounts.insert(
            miner_key,
            AccountState {
                balance: next_balance,
                nonce: current.nonce,
            },
        );
        Ok(())
    }

    /// `BlockUndo` を用いてブロック適用前の台帳状態へ正確に巻き戻します。
    pub fn apply_undo(&mut self, undo: &BlockUndo) {
        for (key, prev) in &undo.entries {
            match prev {
                PreviousAccount::Absent => {
                    self.accounts.remove(key);
                }
                PreviousAccount::Existed(state) => {
                    self.accounts.insert(*key, *state);
                }
            }
        }
    }

    /// 全口座を 21B キー昇順に直列化した RFC 6962 `StateRoot` を算出します。
    pub fn compute_state_root(&self) -> MerkleRoot {
        let mut leaves: Vec<[u8; STATE_LEAF_BYTES]> = Vec::with_capacity(self.accounts.len());
        for (key, state) in &self.accounts {
            let mut leaf = [0u8; STATE_LEAF_BYTES];
            if let Some(dst) = leaf.get_mut(0..ACCOUNT_KEY_LEN) {
                dst.copy_from_slice(key.as_bytes());
            }
            if let Some(dst) = leaf.get_mut(ACCOUNT_KEY_LEN..BALANCE_END) {
                dst.copy_from_slice(&state.balance.as_u64().to_le_bytes());
            }
            if let Some(dst) = leaf.get_mut(BALANCE_END..STATE_LEAF_BYTES) {
                dst.copy_from_slice(&state.nonce.as_u64().to_le_bytes());
            }
            leaves.push(leaf);
        }
        let refs: Vec<&[u8]> = leaves.iter().map(|b| b.as_slice()).collect();
        compute_merkle_root(&refs)
    }

    pub fn encode(&self, writer: &mut BinaryWriter) -> CoinResult<()> {
        writer.write_count(self.accounts.len(), WireQuota::MAX_ACCOUNTS_SNAPSHOT)?;
        for (key, state) in &self.accounts {
            writer.write_raw(key.as_bytes());
            writer.write_u64(state.balance.as_u64());
            writer.write_u64(state.nonce.as_u64());
        }
        Ok(())
    }

    pub fn decode(reader: &mut BinaryReader<'_>) -> CoinResult<Self> {
        let count = reader.read_count(WireQuota::MAX_ACCOUNTS_SNAPSHOT)?;
        let mut accounts = SortedDictionary::new();
        for _ in 0..count {
            let key = AccountKey21::from_bytes(reader.read_fixed::<ACCOUNT_KEY_LEN>()?);
            let balance = Amount::from_raw(reader.read_u64()?);
            let nonce = AccountNonce::from_raw(reader.read_u64()?);
            accounts.insert(key, AccountState { balance, nonce });
        }
        Ok(Self { accounts })
    }
}

/// 検証済み未承認トランザクションを管理する `Mempool` です。
#[derive(Clone, Debug)]
pub struct Mempool {
    entries: SortedDictionary<TxId, WitnessedTx>,
}

impl Mempool {
    pub fn new() -> Self {
        Self {
            entries: SortedDictionary::new(),
        }
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// 同一送信者の未承認連続トランザクションを考慮した次の空き `AccountNonce` を返します。
    pub fn next_nonce_for(&self, sender: Address, ledger_nonce: AccountNonce) -> AccountNonce {
        let mut nonces: Vec<u64> = Vec::new();
        for wtx in self.entries.values() {
            if let Transaction::Transfer(ref tr) = wtx.tx
                && tr.from == sender
            {
                nonces.push(tr.nonce.as_u64());
            }
        }
        nonces.sort();
        let mut next = ledger_nonce.as_u64();
        for n in nonces {
            if n == next {
                next = next.saturating_add(1);
            } else if n > next {
                break;
            }
        }
        AccountNonce::from_raw(next)
    }

    /// 新規 `TransferTx` を検証して追加します。新規追加なら `Ok(true)`、既知重複なら `Ok(false)`。
    pub fn insert_checked(
        &mut self,
        wtx: WitnessedTx,
        expected_chain_id: ChainId,
        ledger: &Ledger,
    ) -> CoinResult<bool> {
        let tr = wtx.verify_transfer_stateless(expected_chain_id)?;
        let txid = wtx.txid()?;
        if self.entries.contains_key(&txid) {
            return Ok(false);
        }
        if self.entries.len() >= WireQuota::MAX_MEMPOOL_TXS {
            return Err(CoinError::QuotaExceeded("Mempool が満杯です"));
        }

        // 台帳の現在残高・Nonce に対する即時検証（送信者既存未承認 Tx を含めてシミュレーション）
        let mut sim_ledger = ledger.clone();
        let mut undo = BlockUndo::new();
        let mut same_sender: Vec<&TransferTx> = Vec::new();
        for existing in self.entries.values() {
            if let Transaction::Transfer(ref ex_tr) = existing.tx
                && ex_tr.from == tr.from
            {
                same_sender.push(ex_tr);
            }
        }
        same_sender.sort_by_key(|t| t.nonce.as_u64());
        for ex_tr in same_sender {
            let _ = sim_ledger.apply_transfer(ex_tr, &mut undo);
        }
        sim_ledger.apply_transfer(tr, &mut undo)?;

        self.entries.insert(txid, wtx);
        Ok(true)
    }

    /// 確定ブロックに含まれたトランザクションを除外します。
    pub fn remove_txid(&mut self, txid: &TxId) {
        self.entries.remove(txid);
    }

    /// 現在の台帳状態で有効なトランザクションを手数料降順・Nonce 昇順で収集します。
    pub fn select_for_block(
        &self,
        expected_chain_id: ChainId,
        ledger: &Ledger,
        max_transfers: usize,
    ) -> (Vec<WitnessedTx>, Fee) {
        let mut candidates: Vec<(Fee, AccountNonce, TxId, WitnessedTx)> = Vec::new();
        for (txid, wtx) in &self.entries {
            if let Transaction::Transfer(ref tr) = wtx.tx
                && tr.chain_id == expected_chain_id
            {
                candidates.push((tr.fee, tr.nonce, *txid, wtx.clone()));
            }
        }
        candidates.sort_by(|a, b| {
            b.0.cmp(&a.0)
                .then_with(|| a.1.cmp(&b.1))
                .then_with(|| a.2.cmp(&b.2))
        });

        let mut sim_ledger = ledger.clone();
        let mut selected: Vec<WitnessedTx> = Vec::new();
        let mut total_fee = Fee::ZERO;
        let mut pending = candidates;

        while selected.len() < max_transfers {
            let mut progressed = false;
            let mut next_pending: Vec<(Fee, AccountNonce, TxId, WitnessedTx)> = Vec::new();
            for item in pending {
                if selected.len() >= max_transfers {
                    next_pending.push(item);
                    continue;
                }
                if let Transaction::Transfer(ref tr) = item.3.tx {
                    let mut undo = BlockUndo::new();
                    if sim_ledger.apply_transfer(tr, &mut undo).is_ok()
                        && let Ok(next_fee) = total_fee.checked_add(tr.fee)
                    {
                        total_fee = next_fee;
                        selected.push(item.3);
                        progressed = true;
                        continue;
                    }
                }
                next_pending.push(item);
            }
            pending = next_pending;
            if !progressed {
                break;
            }
        }
        (selected, total_fee)
    }

    /// Reorg で旧分岐から外れた Tx のうち現在台帳で有効なものを戻し、無効な Tx を掃除します。
    pub fn reconcile_with_ledger(&mut self, expected_chain_id: ChainId, ledger: &Ledger) {
        let mut all: Vec<WitnessedTx> = self.entries.values().cloned().collect();
        all.sort_by_key(|w| match &w.tx {
            Transaction::Transfer(tr) => tr.nonce.as_u64(),
            Transaction::Coinbase(_) => u64::MAX,
        });
        let mut kept: SortedDictionary<TxId, WitnessedTx> = SortedDictionary::new();
        let mut sim = ledger.clone();
        for wtx in all {
            if let Ok(tr) = wtx.verify_transfer_stateless(expected_chain_id)
                && let Ok(txid) = wtx.txid()
            {
                let mut undo = BlockUndo::new();
                if sim.apply_transfer(tr, &mut undo).is_ok() {
                    kept.insert(txid, wtx);
                }
            }
        }
        self.entries = kept;
    }
}

/// ブロック内 Tx 群を台帳へ適用し（署名検証選択可）、`BlockUndo` を返します。
pub fn apply_block_txs(
    txs: &[WitnessedTx],
    ledger: &mut Ledger,
    chain_id: ChainId,
    height: BlockHeight,
    verify: bool,
) -> CoinResult<BlockUndo> {
    let (first, rest) = txs
        .split_first()
        .ok_or_else(|| CoinError::InvalidBlock(String::from("Coinbase が存在しません")))?;
    let Transaction::Coinbase(ref cb) = first.tx else {
        return Err(CoinError::InvalidBlock(String::from(
            "ブロック先頭が Coinbase ではありません",
        )));
    };
    if verify
        && (!matches!(first.witness, TxWitness::CoinbaseEmpty)
            || cb.chain_id != chain_id
            || cb.height != height)
    {
        return Err(CoinError::InvalidBlock(String::from(
            "Coinbase の Witness / chain_id / height が不正です",
        )));
    }
    let mut undo = BlockUndo::new();
    let mut total_fees = Fee::ZERO;
    for wtx in rest {
        if verify {
            let tr = wtx.verify_transfer_stateless(chain_id)?;
            ledger.apply_transfer(tr, &mut undo)?;
            total_fees = total_fees.checked_add(tr.fee)?;
        } else if let Transaction::Transfer(ref tr) = wtx.tx {
            ledger.apply_transfer(tr, &mut undo)?;
        }
    }
    if verify {
        let max_reward = height.block_subsidy().checked_add_fee(total_fees)?;
        if cb.reward > max_reward {
            return Err(CoinError::InvalidBlock(format!(
                "Coinbase 報酬超過 (actual={}, max={})",
                cb.reward.as_u64(),
                max_reward.as_u64()
            )));
        }
    }
    ledger.apply_coinbase(cb, &mut undo)?;
    Ok(undo)
}
