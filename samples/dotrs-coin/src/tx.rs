use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use crate::codec::{BinaryReader, BinaryWriter};
use crate::crypto::{
    Address, KeyPair, compute_merkle_root, domain_sha3_256, domain_sha3_256_pair, verify_digest,
};
use crate::domain::{
    ADDRESS_RAW_LEN, AccountNonce, Amount, BlockHash, BlockHeight, ChainId, CoinError, CoinResult,
    CoinbaseTagQuota, DifficultyBits, DomainTag, Fee, HASH_BYTES_LEN, MerkleRoot, PowNonce,
    PublicKeyBytes, SignatureBytes, SignatureScheme, TimestampMs, TxId, WireQuota, WitnessId,
};

const BITS_PER_BYTE: u32 = 8;
const POW_CANCEL_CHECK_MASK: u64 = 0x03FF;

const TX_TAG_COINBASE: u8 = 0x01;
const TX_TAG_TRANSFER: u8 = 0x02;
const WITNESS_TAG_COINBASE_EMPTY: u8 = 0x00;
const WITNESS_TAG_SIGNED: u8 = 0x01;

/// ブロック先頭の報酬発行トランザクションです。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CoinbaseTx {
    pub chain_id: ChainId,
    pub height: BlockHeight,
    pub miner: Address,
    pub reward: Amount,
    pub extra_tag: Vec<u8>,
}

/// 口座間送金トランザクション（署名除外本体）です。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TransferTx {
    pub chain_id: ChainId,
    pub from: Address,
    pub to: Address,
    pub amount: Amount,
    pub fee: Fee,
    pub nonce: AccountNonce,
}

/// SegWit 型トランザクション本体（Witness 非依存）です。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Transaction {
    Coinbase(CoinbaseTx),
    Transfer(TransferTx),
}

impl Transaction {
    /// 正規バイナリ形式（Witness 除外）へ直列化します。
    pub fn encode(&self, writer: &mut BinaryWriter) -> CoinResult<()> {
        match self {
            Self::Coinbase(cb) => {
                writer.write_u8(TX_TAG_COINBASE);
                writer.write_u32(cb.chain_id.as_u32());
                writer.write_u64(cb.height.as_u64());
                writer.write_raw(&cb.miner.to_raw_bytes());
                writer.write_u64(cb.reward.as_u64());
                writer.write_len_prefixed_bytes(&cb.extra_tag, CoinbaseTagQuota::MAX_BYTES)?;
            }
            Self::Transfer(tr) => {
                writer.write_u8(TX_TAG_TRANSFER);
                writer.write_u32(tr.chain_id.as_u32());
                writer.write_raw(&tr.from.to_raw_bytes());
                writer.write_raw(&tr.to.to_raw_bytes());
                writer.write_u64(tr.amount.as_u64());
                writer.write_u64(tr.fee.as_u64());
                writer.write_u64(tr.nonce.as_u64());
            }
        }
        Ok(())
    }

    pub fn to_bytes(&self) -> CoinResult<Vec<u8>> {
        let mut writer = BinaryWriter::new();
        self.encode(&mut writer)?;
        Ok(writer.into_vec())
    }

    pub fn decode(reader: &mut BinaryReader<'_>) -> CoinResult<Self> {
        let tag = reader.read_u8()?;
        match tag {
            TX_TAG_COINBASE => {
                let chain_id = ChainId::from_raw(reader.read_u32()?);
                let height = BlockHeight::from_raw(reader.read_u64()?);
                let miner_raw = reader.read_fixed::<ADDRESS_RAW_LEN>()?;
                let miner = Address::from_raw_bytes(&miner_raw)?;
                let reward = Amount::from_raw(reader.read_u64()?);
                let extra_tag = reader.read_len_prefixed_vec(CoinbaseTagQuota::MAX_BYTES)?;
                Ok(Self::Coinbase(CoinbaseTx {
                    chain_id,
                    height,
                    miner,
                    reward,
                    extra_tag,
                }))
            }
            TX_TAG_TRANSFER => {
                let chain_id = ChainId::from_raw(reader.read_u32()?);
                let from_raw = reader.read_fixed::<ADDRESS_RAW_LEN>()?;
                let to_raw = reader.read_fixed::<ADDRESS_RAW_LEN>()?;
                let from = Address::from_raw_bytes(&from_raw)?;
                let to = Address::from_raw_bytes(&to_raw)?;
                let amount = Amount::from_raw(reader.read_u64()?);
                let fee = Fee::from_raw(reader.read_u64()?);
                let nonce = AccountNonce::from_raw(reader.read_u64()?);
                Ok(Self::Transfer(TransferTx {
                    chain_id,
                    from,
                    to,
                    amount,
                    fee,
                    nonce,
                }))
            }
            _ => Err(CoinError::InvalidEncoding(format!(
                "未知のトランザクション種別タグです: 0x{tag:02x}"
            ))),
        }
    }

    /// 署名表現に依存しない `TxId` を算出します。
    pub fn txid(&self) -> CoinResult<TxId> {
        let bytes = self.to_bytes()?;
        Ok(TxId::from_bytes(domain_sha3_256(DomainTag::TXID, &bytes)))
    }

    /// 署名対象ダイジェスト（`TX_SIGN(canonical_tx_bytes)`）を算出します。
    pub fn sign_digest(&self) -> CoinResult<[u8; HASH_BYTES_LEN]> {
        let bytes = self.to_bytes()?;
        Ok(domain_sha3_256(DomainTag::TX_SIGN, &bytes))
    }
}

/// 分離された署名データ（Witness）です。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TxWitness {
    CoinbaseEmpty,
    Signed {
        scheme: SignatureScheme,
        pubkey: PublicKeyBytes,
        signature: SignatureBytes,
    },
}

impl TxWitness {
    pub fn encode(&self, writer: &mut BinaryWriter) -> CoinResult<()> {
        let mut inner = BinaryWriter::new();
        match self {
            Self::CoinbaseEmpty => {
                inner.write_u8(WITNESS_TAG_COINBASE_EMPTY);
            }
            Self::Signed {
                scheme,
                pubkey,
                signature,
            } => {
                inner.write_u8(WITNESS_TAG_SIGNED);
                inner.write_u8(scheme.tag());
                inner.write_len_prefixed_bytes(pubkey.as_slice(), WireQuota::MAX_PUBKEY_BYTES)?;
                inner.write_len_prefixed_bytes(
                    signature.as_slice(),
                    WireQuota::MAX_SIGNATURE_BYTES,
                )?;
            }
        }
        let encoded = inner.into_vec();
        if encoded.len() > WireQuota::MAX_TX_WITNESS_BYTES {
            return Err(CoinError::QuotaExceeded(
                "TxWitness バイト長が上限 (32 KiB) を超えています",
            ));
        }
        writer.write_raw(&encoded);
        Ok(())
    }

    pub fn to_bytes(&self) -> CoinResult<Vec<u8>> {
        let mut writer = BinaryWriter::new();
        self.encode(&mut writer)?;
        Ok(writer.into_vec())
    }

    pub fn decode(reader: &mut BinaryReader<'_>) -> CoinResult<Self> {
        let start = reader.position();
        let tag = reader.read_u8()?;
        let witness = match tag {
            WITNESS_TAG_COINBASE_EMPTY => Self::CoinbaseEmpty,
            WITNESS_TAG_SIGNED => {
                let scheme_tag = reader.read_u8()?;
                let scheme = SignatureScheme::from_tag(scheme_tag).ok_or_else(|| {
                    CoinError::InvalidEncoding(format!(
                        "未知の Witness 署名方式タグ: 0x{scheme_tag:02x}"
                    ))
                })?;
                let pk_vec = reader.read_len_prefixed_vec(WireQuota::MAX_PUBKEY_BYTES)?;
                let sig_vec = reader.read_len_prefixed_vec(WireQuota::MAX_SIGNATURE_BYTES)?;
                Self::Signed {
                    scheme,
                    pubkey: PublicKeyBytes::create(pk_vec)?,
                    signature: SignatureBytes::create(sig_vec)?,
                }
            }
            _ => {
                return Err(CoinError::InvalidEncoding(format!(
                    "未知の TxWitness タグです: 0x{tag:02x}"
                )));
            }
        };
        let consumed = reader.position().saturating_sub(start);
        if consumed > WireQuota::MAX_TX_WITNESS_BYTES {
            return Err(CoinError::QuotaExceeded(
                "復号した TxWitness が上限 (32 KiB) を超えています",
            ));
        }
        Ok(witness)
    }
}

/// トランザクション本体と分離 Witness の組です。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WitnessedTx {
    pub tx: Transaction,
    pub witness: TxWitness,
}

impl WitnessedTx {
    pub fn encode(&self, writer: &mut BinaryWriter) -> CoinResult<()> {
        self.tx.encode(writer)?;
        self.witness.encode(writer)
    }

    pub fn decode(reader: &mut BinaryReader<'_>) -> CoinResult<Self> {
        let tx = Transaction::decode(reader)?;
        let witness = TxWitness::decode(reader)?;
        Ok(Self { tx, witness })
    }

    pub fn txid(&self) -> CoinResult<TxId> {
        self.tx.txid()
    }

    /// `WitnessId`（Coinbase は `WTXID_CB(txid)`、Transfer は `WTXID_TR(txid || witness_bytes)`）を算出します。
    pub fn witness_id(&self) -> CoinResult<WitnessId> {
        let txid = self.tx.txid()?;
        let digest = match self.tx {
            Transaction::Coinbase(_) => domain_sha3_256(DomainTag::WTXID_CB, txid.as_bytes()),
            Transaction::Transfer(_) => {
                let wbytes = self.witness.to_bytes()?;
                domain_sha3_256_pair(DomainTag::WTXID_TR, txid.as_bytes(), &wbytes)
            }
        };
        Ok(WitnessId::from_bytes(digest))
    }

    /// 秘密鍵ペアで送金トランザクションを構築・署名します。
    pub fn sign_transfer(
        keypair: &KeyPair,
        chain_id: ChainId,
        to: Address,
        amount: Amount,
        fee: Fee,
        nonce: AccountNonce,
    ) -> CoinResult<Self> {
        fee.validate_min_relay()?;
        if amount == Amount::ZERO {
            return Err(CoinError::InvalidTransaction(String::from(
                "送金額は 1 以上である必要があります",
            )));
        }
        let tx = Transaction::Transfer(TransferTx {
            chain_id,
            from: keypair.address(),
            to,
            amount,
            fee,
            nonce,
        });
        let digest = tx.sign_digest()?;
        let signature = keypair.sign_digest(&digest)?;
        let witness = TxWitness::Signed {
            scheme: keypair.scheme(),
            pubkey: keypair.pubkey().clone(),
            signature,
        };
        let _ = witness.to_bytes()?;
        Ok(Self { tx, witness })
    }

    /// 状態非依存の `TransferTx` 検証（`chain_id`・下限・公開鍵アドレス一致・耐量子署名検証）を実行します。
    pub fn verify_transfer_stateless(&self, expected_chain_id: ChainId) -> CoinResult<&TransferTx> {
        let Transaction::Transfer(ref tr) = self.tx else {
            return Err(CoinError::InvalidTransaction(String::from(
                "Coinbase トランザクションは送金として検証できません",
            )));
        };
        if tr.chain_id != expected_chain_id {
            return Err(CoinError::InvalidTransaction(format!(
                "chain_id 不一致 (expected={}, actual={})",
                expected_chain_id.as_u32(),
                tr.chain_id.as_u32()
            )));
        }
        if tr.amount == Amount::ZERO {
            return Err(CoinError::InvalidTransaction(String::from(
                "送金額は 1 以上である必要があります",
            )));
        }
        tr.fee.validate_min_relay()?;
        let _ = tr.amount.checked_add_fee(tr.fee)?;

        let TxWitness::Signed {
            scheme,
            pubkey,
            signature,
        } = &self.witness
        else {
            return Err(CoinError::InvalidTransaction(String::from(
                "送金トランザクションに Signed Witness がありません",
            )));
        };
        let _ = self.witness.to_bytes()?;

        // 署名検証前に提示公開鍵からアドレスを再導出して from との一致を必須確認
        let derived = Address::derive_from_pubkey(*scheme, pubkey);
        if derived != tr.from {
            return Err(CoinError::InvalidTransaction(String::from(
                "提示公開鍵から導出したアドレスが送信元 from と一致しません",
            )));
        }

        let digest = self.tx.sign_digest()?;
        let sig_ok = verify_digest(*scheme, pubkey, &digest, signature)?;
        if !sig_ok {
            return Err(CoinError::InvalidTransaction(String::from(
                "耐量子電子署名の検証に失敗しました",
            )));
        }
        Ok(tr)
    }
}

/// ブロック内全トランザクションの `tx_root` および `witness_root`（RFC 6962）を算出します。
pub fn compute_block_roots(txs: &[WitnessedTx]) -> CoinResult<(MerkleRoot, MerkleRoot)> {
    let mut txids: Vec<[u8; HASH_BYTES_LEN]> = Vec::with_capacity(txs.len());
    let mut wtxids: Vec<[u8; HASH_BYTES_LEN]> = Vec::with_capacity(txs.len());
    for wtx in txs {
        txids.push(*wtx.txid()?.as_bytes());
        wtxids.push(*wtx.witness_id()?.as_bytes());
    }
    let tx_refs: Vec<&[u8]> = txids.iter().map(|b| b.as_slice()).collect();
    let wtx_refs: Vec<&[u8]> = wtxids.iter().map(|b| b.as_slice()).collect();
    Ok((
        compute_merkle_root(&tx_refs),
        compute_merkle_root(&wtx_refs),
    ))
}

/// ブロックヘッダ（正規直列化固定長）です。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlockHeader {
    pub version: u16,
    pub chain_id: ChainId,
    pub height: BlockHeight,
    pub prev_hash: BlockHash,
    pub tx_root: MerkleRoot,
    pub witness_root: MerkleRoot,
    pub state_root: MerkleRoot,
    pub timestamp_ms: TimestampMs,
    pub difficulty_bits: DifficultyBits,
    pub pow_nonce: PowNonce,
}

impl BlockHeader {
    pub fn encode(&self, w: &mut BinaryWriter) {
        w.write_u16(self.version);
        w.write_u32(self.chain_id.as_u32());
        w.write_u64(self.height.as_u64());
        w.write_raw(self.prev_hash.as_bytes());
        w.write_raw(self.tx_root.as_bytes());
        w.write_raw(self.witness_root.as_bytes());
        w.write_raw(self.state_root.as_bytes());
        w.write_u64(self.timestamp_ms.as_u64());
        w.write_u8(self.difficulty_bits.as_u8());
        w.write_u64(self.pow_nonce.as_u64());
    }

    pub fn decode(r: &mut BinaryReader<'_>) -> CoinResult<Self> {
        Ok(Self {
            version: r.read_u16()?,
            chain_id: ChainId::from_raw(r.read_u32()?),
            height: BlockHeight::from_raw(r.read_u64()?),
            prev_hash: BlockHash::from_bytes(r.read_fixed::<HASH_BYTES_LEN>()?),
            tx_root: MerkleRoot::from_bytes(r.read_fixed::<HASH_BYTES_LEN>()?),
            witness_root: MerkleRoot::from_bytes(r.read_fixed::<HASH_BYTES_LEN>()?),
            state_root: MerkleRoot::from_bytes(r.read_fixed::<HASH_BYTES_LEN>()?),
            timestamp_ms: TimestampMs::from_raw(r.read_u64()?),
            difficulty_bits: DifficultyBits::create_consensus(r.read_u8()?)?,
            pow_nonce: PowNonce::from_raw(r.read_u64()?),
        })
    }

    pub fn block_hash(&self) -> BlockHash {
        let mut w = BinaryWriter::with_capacity(WireQuota::MAX_HEADER_BYTES);
        self.encode(&mut w);
        BlockHash::from_bytes(domain_sha3_256(DomainTag::BLOCK_HDR, w.as_slice()))
    }
}

/// 完全なブロック（ヘッダ + SegWit トランザクション列）です。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block {
    pub header: BlockHeader,
    pub txs: Vec<WitnessedTx>,
}

impl Block {
    pub fn encode(&self, w: &mut BinaryWriter) -> CoinResult<()> {
        let mut body = BinaryWriter::new();
        self.header.encode(&mut body);
        body.write_count(self.txs.len(), WireQuota::MAX_TXS_PER_BLOCK)?;
        for wtx in &self.txs {
            wtx.encode(&mut body)?;
        }
        let encoded = body.into_vec();
        if encoded.len() > WireQuota::MAX_BLOCK_BYTES {
            return Err(CoinError::QuotaExceeded("ブロックサイズが 2 MiB を超過"));
        }
        w.write_raw(&encoded);
        Ok(())
    }

    pub fn decode(r: &mut BinaryReader<'_>) -> CoinResult<Self> {
        let start = r.position();
        let header = BlockHeader::decode(r)?;
        let tx_count = r.read_count(WireQuota::MAX_TXS_PER_BLOCK)?;
        let mut txs = Vec::with_capacity(tx_count);
        for _ in 0..tx_count {
            txs.push(WitnessedTx::decode(r)?);
        }
        if r.position().saturating_sub(start) > WireQuota::MAX_BLOCK_BYTES {
            return Err(CoinError::QuotaExceeded(
                "復号ブロックサイズが 2 MiB を超過",
            ));
        }
        Ok(Self { header, txs })
    }

    pub fn block_hash(&self) -> BlockHash {
        self.header.block_hash()
    }
}

/// ブロックハッシュの先頭連続ゼロビット数が難易度以上かを添字ゼロで判定します。
pub fn meets_pow_difficulty(hash: &BlockHash, bits: DifficultyBits) -> bool {
    let required = bits.as_u8() as u32;
    let mut zeros = 0u32;
    for &byte in hash.as_bytes() {
        if byte == 0 {
            zeros = zeros.saturating_add(BITS_PER_BYTE);
            if zeros >= required {
                return true;
            }
        } else {
            return zeros.saturating_add(byte.leading_zeros()) >= required;
        }
    }
    zeros >= required
}

/// PoW を満たす `pow_nonce` を探索してヘッダへ設定します（定期キャンセル監視付き）。
pub fn solve_pow_cancellable(
    header: &mut BlockHeader,
    should_cancel: &mut dyn FnMut() -> bool,
) -> CoinResult<BlockHash> {
    let mut nonce = 0u64;
    loop {
        if (nonce & POW_CANCEL_CHECK_MASK) == 0 && should_cancel() {
            return Err(CoinError::NodeError(String::from(
                "ノード停止要求により PoW 採掘を中断しました",
            )));
        }
        header.pow_nonce = PowNonce::from_raw(nonce);
        let hash = header.block_hash();
        if meets_pow_difficulty(&hash, header.difficulty_bits) {
            return Ok(hash);
        }
        nonce = nonce
            .checked_add(1)
            .ok_or(CoinError::NumericOverflow("pow_nonce 上限到達"))?;
    }
}

/// PoW を満たす `pow_nonce` を探索してヘッダへ設定します。
pub fn solve_pow(header: &mut BlockHeader) -> CoinResult<BlockHash> {
    solve_pow_cancellable(header, &mut || false)
}
