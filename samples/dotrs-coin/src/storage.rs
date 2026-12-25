use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use dotrs::System::Collections::SortedDictionary;
use dotrs::System::IO::{Directory, File, Path, PathBuf, Write};
use dotrs::System::Security::Cryptography::fixed_time_eq;

use crate::chain::{Block, BlockChain, ChainConfig, ChainSnapshot};
use crate::codec::{BinaryReader, BinaryWriter};
use crate::crypto::domain_sha3_256;
use crate::domain::{
    BlockHash, BlockHeight, ChainId, CoinError, CoinResult, CumulativeWork, DomainTag,
    HASH_BYTES_LEN, ProtocolVersion, StorageMagic, StorageMode, WireQuota,
};
use crate::ledger::{BlockUndo, Ledger};

/// 一時ファイル経由のアトミック置換書き込みを実行します。
fn write_file_atomic_tmp(target: &Path<'_>, bytes: &[u8]) -> CoinResult<()> {
    if let Some(parent) = target.parent()
        && !parent.as_str().is_empty()
    {
        Directory::create_all(parent)
            .map_err(|e| CoinError::IoFailure(format!("ディレクトリ作成失敗: {e}")))?;
    }
    let tmp_path = PathBuf::from(format!("{}.tmp", target.as_str()));
    {
        let mut f = File::create(&tmp_path)
            .map_err(|e| CoinError::IoFailure(format!("一時ファイル作成失敗: {e}")))?;
        f.write_all(bytes)
            .map_err(|e| CoinError::IoFailure(format!("一時ファイル書込失敗: {e}")))?;
        f.sync_all()
            .map_err(|e| CoinError::IoFailure(format!("一時ファイル同期失敗: {e}")))?;
    }
    File::rename(&tmp_path, target)
        .map_err(|e| CoinError::IoFailure(format!("ファイル置換失敗: {e}")))?;
    Ok(())
}

/// 末尾 32 バイト `STORAGE` ダイジェストを付加したデータ列を生成します。
fn append_storage_digest(body: Vec<u8>) -> Vec<u8> {
    let digest = domain_sha3_256(DomainTag::STORAGE, &body);
    let mut out = body;
    out.extend_from_slice(&digest);
    out
}

/// 末尾 32 バイト `STORAGE` ダイジェストを定数時間比較で検証し、本体スライスを返します。
fn verify_storage_digest<'a>(bytes: &'a [u8], label: &str) -> CoinResult<&'a [u8]> {
    let body_len = bytes.len().checked_sub(HASH_BYTES_LEN).ok_or_else(|| {
        CoinError::StorageCorrupted(format!("{label}: ファイルがダイジェスト長未満です"))
    })?;
    let body = bytes
        .get(..body_len)
        .ok_or_else(|| CoinError::StorageCorrupted(format!("{label}: 本体領域取得失敗")))?;
    let stored = bytes
        .get(body_len..)
        .ok_or_else(|| CoinError::StorageCorrupted(format!("{label}: ダイジェスト領域取得失敗")))?;
    let expected = domain_sha3_256(DomainTag::STORAGE, body);
    if !fixed_time_eq(&expected, stored) {
        return Err(CoinError::StorageCorrupted(format!(
            "{label}: Sha3_256 完全性チェックサムが一致しません"
        )));
    }
    Ok(body)
}

/// 3 方式を切り替えるバイナリストレージ層です。
pub struct CoinStorage {
    mode: StorageMode,
    data_dir: Option<PathBuf>,
}

impl CoinStorage {
    pub fn open_and_load(
        mode: StorageMode,
        data_dir: Option<PathBuf>,
        config: ChainConfig,
    ) -> CoinResult<(Self, BlockChain)> {
        let storage = match mode {
            StorageMode::InMemory => Self {
                mode,
                data_dir: None,
            },
            StorageMode::HybridLog | StorageMode::MemorySnapshot => {
                let dir = data_dir.ok_or_else(|| {
                    CoinError::InvalidArgument(String::from(
                        "--storage hybrid / snapshot には --data-dir <DIR> が必須です",
                    ))
                })?;
                Directory::create_all(&dir)
                    .map_err(|e| CoinError::IoFailure(format!("data-dir 作成失敗: {e}")))?;
                Self {
                    mode,
                    data_dir: Some(dir),
                }
            }
        };

        let chain = match storage.mode {
            StorageMode::InMemory => BlockChain::create(config)?,
            StorageMode::HybridLog => storage.load_hybrid(config)?,
            StorageMode::MemorySnapshot => storage.load_world_snapshot(config)?,
        };
        Ok((storage, chain))
    }

    /// 新規ブロック追加（または Reorg 後）の状態を永続化します。
    pub fn record_block(&self, chain: &BlockChain, block_hash: BlockHash) -> CoinResult<()> {
        match self.mode {
            StorageMode::InMemory => Ok(()),
            StorageMode::HybridLog => {
                let dir = self.require_dir()?;
                let log_path = dir.join(StorageMagic::BLOCKS_LOG_FILE);
                if let (Some(blk), Some(undo)) = (chain.block(&block_hash), chain.undo(&block_hash))
                {
                    append_block_undo_record(&log_path, chain.config().chain_id, blk, undo)?;
                }
                append_tip_record(&log_path, chain.config().chain_id, chain.tip_hash())?;
                self.write_state_snapshot(chain)
            }
            StorageMode::MemorySnapshot => self.write_world_snapshot(chain),
        }
    }

    /// 停止時・インポート完了時などに現在状態を確実にフラッシュ保存します。
    pub fn flush_full(&self, chain: &BlockChain) -> CoinResult<()> {
        match self.mode {
            StorageMode::InMemory => Ok(()),
            StorageMode::HybridLog => {
                let dir = self.require_dir()?;
                let log_path = dir.join(StorageMagic::BLOCKS_LOG_FILE);
                if !File::exists(&log_path) {
                    let header = encode_blocks_log_header(chain.config().chain_id);
                    write_file_atomic_tmp(&log_path.as_path(), &header)?;
                    let all = chain.active_blocks()?;
                    for blk in &all {
                        let h = blk.block_hash();
                        if let Some(undo) = chain.undo(&h) {
                            append_block_undo_record(
                                &log_path,
                                chain.config().chain_id,
                                blk,
                                undo,
                            )?;
                        }
                    }
                    append_tip_record(&log_path, chain.config().chain_id, chain.tip_hash())?;
                }
                self.write_state_snapshot(chain)
            }
            StorageMode::MemorySnapshot => self.write_world_snapshot(chain),
        }
    }

    /// インポート後に `blocks.log` を現在チェーン全体でアトミック再構成します。
    pub fn rebuild_after_import(&self, chain: &BlockChain) -> CoinResult<()> {
        match self.mode {
            StorageMode::InMemory => Ok(()),
            StorageMode::HybridLog => {
                let dir = self.require_dir()?;
                let log_path = dir.join(StorageMagic::BLOCKS_LOG_FILE);
                let mut bytes = encode_blocks_log_header(chain.config().chain_id);
                let all = chain.active_blocks()?;
                for blk in &all {
                    let h = blk.block_hash();
                    if let Some(undo) = chain.undo(&h) {
                        let payload = encode_block_undo_payload(blk, undo)?;
                        push_journal_record(
                            &mut bytes,
                            StorageMagic::LOG_TAG_BLOCK_UNDO,
                            &payload,
                        )?;
                    }
                }
                push_journal_record(
                    &mut bytes,
                    StorageMagic::LOG_TAG_ACTIVE_TIP,
                    chain.tip_hash().as_bytes(),
                )?;
                write_file_atomic_tmp(&log_path.as_path(), &bytes)?;
                self.write_state_snapshot(chain)
            }
            StorageMode::MemorySnapshot => self.write_world_snapshot(chain),
        }
    }

    fn require_dir(&self) -> CoinResult<&PathBuf> {
        self.data_dir
            .as_ref()
            .ok_or_else(|| CoinError::InvalidArgument(String::from("data-dir が未設定です")))
    }

    fn load_hybrid(&self, config: ChainConfig) -> CoinResult<BlockChain> {
        let dir = self.require_dir()?;
        let log_path = dir.join(StorageMagic::BLOCKS_LOG_FILE);
        let snap_path = dir.join(StorageMagic::STATE_SNAP_FILE);
        if !File::exists(&log_path) && !File::exists(&snap_path) {
            let chain = BlockChain::create(config)?;
            self.rebuild_after_import(&chain)?;
            return Ok(chain);
        }
        if !File::exists(&log_path) || !File::exists(&snap_path) {
            return Err(CoinError::StorageCorrupted(String::from(
                "blocks.log または state.snap のいずれかが欠損しています",
            )));
        }

        let log_bytes = File::read_all_bytes(&log_path)
            .map_err(|e| CoinError::IoFailure(format!("blocks.log 読込失敗: {e}")))?;
        let (blocks, undos, log_tip) = parse_blocks_log(&log_bytes, config.chain_id)?;

        let snap_bytes = File::read_all_bytes(&snap_path)
            .map_err(|e| CoinError::IoFailure(format!("state.snap 読込失敗: {e}")))?;
        let (snap_tip, snap_height, snap_work, ledger) =
            parse_state_snapshot(&snap_bytes, config.chain_id)?;

        if let Some(tip_in_log) = log_tip
            && tip_in_log != snap_tip
        {
            return Err(CoinError::StorageCorrupted(String::from(
                "blocks.log と state.snap の先端ハッシュが一致しません",
            )));
        }
        let active_hashes = trace_active_hashes(&blocks, snap_tip)?;
        let snapshot = ChainSnapshot {
            blocks,
            undos,
            active_hashes,
            tip_hash: snap_tip,
            tip_height: snap_height,
            cumulative_work: snap_work,
            ledger,
        };
        BlockChain::restore_from_snapshot(config, snapshot)
    }

    fn write_state_snapshot(&self, chain: &BlockChain) -> CoinResult<()> {
        let dir = self.require_dir()?;
        let snap_path = dir.join(StorageMagic::STATE_SNAP_FILE);
        let mut writer = BinaryWriter::new();
        writer.write_raw(&StorageMagic::STATE_SNAP);
        writer.write_u16(ProtocolVersion::CURRENT);
        writer.write_u32(chain.config().chain_id.as_u32());
        writer.write_raw(chain.tip_hash().as_bytes());
        writer.write_u64(chain.tip_height().as_u64());
        writer.write_u128(chain.cumulative_work().as_u128());
        chain.ledger().encode(&mut writer)?;
        let full = append_storage_digest(writer.into_vec());
        write_file_atomic_tmp(&snap_path.as_path(), &full)
    }

    fn load_world_snapshot(&self, config: ChainConfig) -> CoinResult<BlockChain> {
        let dir = self.require_dir()?;
        let world_path = dir.join(StorageMagic::WORLD_SNAP_FILE);
        if !File::exists(&world_path) {
            let chain = BlockChain::create(config)?;
            self.write_world_snapshot(&chain)?;
            return Ok(chain);
        }
        let bytes = File::read_all_bytes(&world_path)
            .map_err(|e| CoinError::IoFailure(format!("world.snap 読込失敗: {e}")))?;
        let snap = parse_world_snapshot(&bytes, config.chain_id)?;
        BlockChain::restore_from_snapshot(config, snap)
    }

    fn write_world_snapshot(&self, chain: &BlockChain) -> CoinResult<()> {
        let dir = self.require_dir()?;
        let world_path = dir.join(StorageMagic::WORLD_SNAP_FILE);
        let snap = chain.snapshot();
        let mut writer = BinaryWriter::new();
        writer.write_raw(&StorageMagic::WORLD_SNAP);
        writer.write_u16(ProtocolVersion::CURRENT);
        writer.write_u32(chain.config().chain_id.as_u32());
        writer.write_count(snap.blocks.len(), WireQuota::MAX_CHAIN_EXPORT_BLOCKS)?;
        for (h, blk) in &snap.blocks {
            writer.write_raw(h.as_bytes());
            blk.encode(&mut writer)?;
        }
        writer.write_count(snap.undos.len(), WireQuota::MAX_CHAIN_EXPORT_BLOCKS)?;
        for (h, undo) in &snap.undos {
            writer.write_raw(h.as_bytes());
            undo.encode(&mut writer)?;
        }
        writer.write_count(snap.active_hashes.len(), WireQuota::MAX_CHAIN_EXPORT_BLOCKS)?;
        for h in &snap.active_hashes {
            writer.write_raw(h.as_bytes());
        }
        writer.write_raw(snap.tip_hash.as_bytes());
        writer.write_u64(snap.tip_height.as_u64());
        writer.write_u128(snap.cumulative_work.as_u128());
        snap.ledger.encode(&mut writer)?;
        let full = append_storage_digest(writer.into_vec());
        write_file_atomic_tmp(&world_path.as_path(), &full)
    }
}

fn encode_blocks_log_header(chain_id: ChainId) -> Vec<u8> {
    let mut w = BinaryWriter::with_capacity(10);
    w.write_raw(&StorageMagic::BLOCKS_LOG);
    w.write_u16(ProtocolVersion::CURRENT);
    w.write_u32(chain_id.as_u32());
    w.into_vec()
}

fn encode_block_undo_payload(blk: &Block, undo: &BlockUndo) -> CoinResult<Vec<u8>> {
    let mut w = BinaryWriter::new();
    blk.encode(&mut w)?;
    undo.encode(&mut w)?;
    Ok(w.into_vec())
}

fn push_journal_record(out: &mut Vec<u8>, tag: u8, payload: &[u8]) -> CoinResult<()> {
    let len_u32 = u32::try_from(payload.len())
        .map_err(|_| CoinError::QuotaExceeded("ログレコード長が u32 上限を超えています"))?;
    let mut rec = BinaryWriter::with_capacity(
        payload
            .len()
            .saturating_add(5)
            .saturating_add(HASH_BYTES_LEN),
    );
    rec.write_u8(tag);
    rec.write_u32(len_u32);
    rec.write_raw(payload);
    let digest = domain_sha3_256(DomainTag::STORAGE, rec.as_slice());
    rec.write_raw(&digest);
    out.extend_from_slice(rec.as_slice());
    Ok(())
}

fn append_block_undo_record(
    log_path: &PathBuf,
    chain_id: ChainId,
    blk: &Block,
    undo: &BlockUndo,
) -> CoinResult<()> {
    let mut rec_bytes = if File::exists(log_path) {
        Vec::new()
    } else {
        encode_blocks_log_header(chain_id)
    };
    let payload = encode_block_undo_payload(blk, undo)?;
    push_journal_record(&mut rec_bytes, StorageMagic::LOG_TAG_BLOCK_UNDO, &payload)?;
    File::append_all_bytes(log_path, &rec_bytes)
        .map_err(|e| CoinError::IoFailure(format!("blocks.log 追記失敗: {e}")))
}

fn append_tip_record(log_path: &PathBuf, chain_id: ChainId, tip: BlockHash) -> CoinResult<()> {
    let mut rec_bytes = if File::exists(log_path) {
        Vec::new()
    } else {
        encode_blocks_log_header(chain_id)
    };
    push_journal_record(
        &mut rec_bytes,
        StorageMagic::LOG_TAG_ACTIVE_TIP,
        tip.as_bytes(),
    )?;
    File::append_all_bytes(log_path, &rec_bytes)
        .map_err(|e| CoinError::IoFailure(format!("blocks.log 先端記録失敗: {e}")))
}

fn parse_blocks_log(
    bytes: &[u8],
    expected_chain_id: ChainId,
) -> CoinResult<(
    SortedDictionary<BlockHash, Block>,
    SortedDictionary<BlockHash, BlockUndo>,
    Option<BlockHash>,
)> {
    let mut reader = BinaryReader::new(bytes);
    let magic = reader.read_fixed::<{ StorageMagic::MAGIC_BYTES }>()?;
    if magic != StorageMagic::BLOCKS_LOG {
        return Err(CoinError::StorageCorrupted(String::from(
            "blocks.log のマジックバイトが不正です",
        )));
    }
    let version = reader.read_u16()?;
    let chain_id = ChainId::from_raw(reader.read_u32()?);
    if version != ProtocolVersion::CURRENT || chain_id != expected_chain_id {
        return Err(CoinError::StorageCorrupted(String::from(
            "blocks.log のバージョンまたは chain_id が一致しません",
        )));
    }

    let mut blocks = SortedDictionary::new();
    let mut undos = SortedDictionary::new();
    let mut tip = None;
    while reader.remaining() > 0 {
        let rec_start = reader.position();
        let tag = reader.read_u8()?;
        let payload = reader.read_len_prefixed_slice(WireQuota::MAX_FRAME_BYTES)?;
        let header_and_payload_len = reader.position().saturating_sub(rec_start);
        let check_slice = bytes
            .get(rec_start..rec_start.saturating_add(header_and_payload_len))
            .ok_or_else(|| {
                CoinError::StorageCorrupted(String::from("blocks.log レコード領域不正"))
            })?;
        let stored_digest = reader.read_fixed::<HASH_BYTES_LEN>()?;
        let expected_digest = domain_sha3_256(DomainTag::STORAGE, check_slice);
        if !fixed_time_eq(&expected_digest, &stored_digest) {
            return Err(CoinError::StorageCorrupted(String::from(
                "blocks.log レコードの Sha3_256 ダイジェストが一致しません",
            )));
        }
        let mut p_reader = BinaryReader::new(payload);
        match tag {
            StorageMagic::LOG_TAG_BLOCK_UNDO => {
                let blk = Block::decode(&mut p_reader)?;
                let undo = BlockUndo::decode(&mut p_reader)?;
                p_reader.ensure_finished()?;
                let h = blk.block_hash();
                blocks.insert(h, blk);
                undos.insert(h, undo);
            }
            StorageMagic::LOG_TAG_ACTIVE_TIP => {
                let h = BlockHash::from_bytes(p_reader.read_fixed::<HASH_BYTES_LEN>()?);
                p_reader.ensure_finished()?;
                tip = Some(h);
            }
            _ => {
                return Err(CoinError::StorageCorrupted(format!(
                    "blocks.log に未知のレコードタグがあります: 0x{tag:02x}"
                )));
            }
        }
    }
    Ok((blocks, undos, tip))
}

fn parse_state_snapshot(
    bytes: &[u8],
    expected_chain_id: ChainId,
) -> CoinResult<(BlockHash, BlockHeight, CumulativeWork, Ledger)> {
    let body = verify_storage_digest(bytes, StorageMagic::STATE_SNAP_FILE)?;
    let mut reader = BinaryReader::new(body);
    let magic = reader.read_fixed::<{ StorageMagic::MAGIC_BYTES }>()?;
    if magic != StorageMagic::STATE_SNAP {
        return Err(CoinError::StorageCorrupted(String::from(
            "state.snap のマジックバイトが不正です",
        )));
    }
    let version = reader.read_u16()?;
    let chain_id = ChainId::from_raw(reader.read_u32()?);
    if version != ProtocolVersion::CURRENT || chain_id != expected_chain_id {
        return Err(CoinError::StorageCorrupted(String::from(
            "state.snap のバージョンまたは chain_id が一致しません",
        )));
    }
    let tip_hash = BlockHash::from_bytes(reader.read_fixed::<HASH_BYTES_LEN>()?);
    let tip_height = BlockHeight::from_raw(reader.read_u64()?);
    let work = CumulativeWork::from_raw(reader.read_u128()?);
    let ledger = Ledger::decode(&mut reader)?;
    reader.ensure_finished()?;
    Ok((tip_hash, tip_height, work, ledger))
}

fn parse_world_snapshot(bytes: &[u8], expected_chain_id: ChainId) -> CoinResult<ChainSnapshot> {
    let body = verify_storage_digest(bytes, StorageMagic::WORLD_SNAP_FILE)?;
    let mut reader = BinaryReader::new(body);
    let magic = reader.read_fixed::<{ StorageMagic::MAGIC_BYTES }>()?;
    if magic != StorageMagic::WORLD_SNAP {
        return Err(CoinError::StorageCorrupted(String::from(
            "world.snap のマジックバイトが不正です",
        )));
    }
    let version = reader.read_u16()?;
    let chain_id = ChainId::from_raw(reader.read_u32()?);
    if version != ProtocolVersion::CURRENT || chain_id != expected_chain_id {
        return Err(CoinError::StorageCorrupted(String::from(
            "world.snap のバージョンまたは chain_id が一致しません",
        )));
    }
    let block_count = reader.read_count(WireQuota::MAX_CHAIN_EXPORT_BLOCKS)?;
    let mut blocks = SortedDictionary::new();
    for _ in 0..block_count {
        let h = BlockHash::from_bytes(reader.read_fixed::<HASH_BYTES_LEN>()?);
        let blk = Block::decode(&mut reader)?;
        if blk.block_hash() != h {
            return Err(CoinError::StorageCorrupted(String::from(
                "world.snap 内ブロックのキーとハッシュが一致しません",
            )));
        }
        blocks.insert(h, blk);
    }
    let undo_count = reader.read_count(WireQuota::MAX_CHAIN_EXPORT_BLOCKS)?;
    let mut undos = SortedDictionary::new();
    for _ in 0..undo_count {
        let h = BlockHash::from_bytes(reader.read_fixed::<HASH_BYTES_LEN>()?);
        let undo = BlockUndo::decode(&mut reader)?;
        undos.insert(h, undo);
    }
    let active_count = reader.read_count(WireQuota::MAX_CHAIN_EXPORT_BLOCKS)?;
    let mut active_hashes = Vec::with_capacity(active_count);
    for _ in 0..active_count {
        active_hashes.push(BlockHash::from_bytes(
            reader.read_fixed::<HASH_BYTES_LEN>()?,
        ));
    }
    let tip_hash = BlockHash::from_bytes(reader.read_fixed::<HASH_BYTES_LEN>()?);
    let tip_height = BlockHeight::from_raw(reader.read_u64()?);
    let cumulative_work = CumulativeWork::from_raw(reader.read_u128()?);
    let ledger = Ledger::decode(&mut reader)?;
    reader.ensure_finished()?;
    Ok(ChainSnapshot {
        blocks,
        undos,
        active_hashes,
        tip_hash,
        tip_height,
        cumulative_work,
        ledger,
    })
}

fn trace_active_hashes(
    blocks: &SortedDictionary<BlockHash, Block>,
    tip: BlockHash,
) -> CoinResult<Vec<BlockHash>> {
    let mut hashes = Vec::new();
    let mut cur = tip;
    loop {
        let Some(blk) = blocks.get(&cur) else {
            return Err(CoinError::StorageCorrupted(String::from(
                "blocks.log 上に先端から繋がるブロックが欠損しています",
            )));
        };
        hashes.push(cur);
        if blk.header.height == BlockHeight::GENESIS {
            break;
        }
        cur = blk.header.prev_hash;
    }
    hashes.reverse();
    Ok(hashes)
}

/// 検証付きチェーン配布バンドル（`DCCB`）へ直列化します。
pub fn encode_chain_bundle(chain_id: ChainId, blocks: &[Block]) -> CoinResult<Vec<u8>> {
    let mut writer = BinaryWriter::new();
    writer.write_raw(&StorageMagic::CHAIN_BUNDLE);
    writer.write_u16(ProtocolVersion::CURRENT);
    writer.write_u32(chain_id.as_u32());
    let count_u64 = u64::try_from(blocks.len())
        .map_err(|_| CoinError::QuotaExceeded("バンドルブロック数が上限を超えています"))?;
    writer.write_u64(count_u64);
    for blk in blocks {
        blk.encode(&mut writer)?;
    }
    Ok(append_storage_digest(writer.into_vec()))
}

/// 検証付きチェーン配布バンドル（`DCCB`）を完全性検査付きで復号します。
pub fn decode_chain_bundle(bytes: &[u8]) -> CoinResult<(ChainId, Vec<Block>)> {
    let body = verify_storage_digest(bytes, "DCCB バンドル")?;
    let mut reader = BinaryReader::new(body);
    let magic = reader.read_fixed::<{ StorageMagic::MAGIC_BYTES }>()?;
    if magic != StorageMagic::CHAIN_BUNDLE {
        return Err(CoinError::StorageCorrupted(String::from(
            "バンドルファイルのマジックバイトが DCCB ではありません",
        )));
    }
    let version = reader.read_u16()?;
    if version != ProtocolVersion::CURRENT {
        return Err(CoinError::StorageCorrupted(format!(
            "未対応のバンドルバージョンです: {version}"
        )));
    }
    let chain_id = ChainId::from_raw(reader.read_u32()?);
    let count_u64 = reader.read_u64()?;
    let count = usize::try_from(count_u64)
        .map_err(|_| CoinError::QuotaExceeded("バンドルブロック数が usize 上限を超えています"))?;
    if count > WireQuota::MAX_CHAIN_EXPORT_BLOCKS {
        return Err(CoinError::QuotaExceeded(
            "バンドルブロック数が上限を超えています",
        ));
    }
    let mut blocks = Vec::with_capacity(count);
    for _ in 0..count {
        blocks.push(Block::decode(&mut reader)?);
    }
    reader.ensure_finished()?;
    Ok((chain_id, blocks))
}

/// `DCCB` バンドルをファイルへアトミック保存します。
pub fn save_chain_bundle(path: &Path<'_>, chain_id: ChainId, blocks: &[Block]) -> CoinResult<()> {
    let bytes = encode_chain_bundle(chain_id, blocks)?;
    write_file_atomic_tmp(path, &bytes)
}

/// `DCCB` バンドルをファイルから読み込みます。
pub fn load_chain_bundle(path: &Path<'_>) -> CoinResult<(ChainId, Vec<Block>)> {
    let bytes = File::read_all_bytes(path)
        .map_err(|e| CoinError::IoFailure(format!("バンドル読込失敗 ({}): {e}", path.as_str())))?;
    decode_chain_bundle(&bytes)
}
