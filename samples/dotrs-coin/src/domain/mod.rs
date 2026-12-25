pub use self::error::{CoinError, CoinResult};
pub use self::policy::{
    ClockDriftQuota, CoinbaseTagQuota, DaaConfig, DomainTag, MerklePrefix, MtpWindow,
    SocketTimeoutProfile, StorageMagic, StorageMode, WalletKdfPolicy, WireQuota,
};
pub use self::types::{
    ACCOUNT_KEY_LEN, ADDRESS_CHECKSUM_LEN, ADDRESS_RAW_LEN, AccountKey21, AccountNonce, Amount,
    BlockHash, BlockHeight, ChainId, CumulativeWork, DifficultyBits, Fee, HASH_BYTES_LEN,
    MerkleRoot, NetworkProfile, PUBKEY_HASH_LEN, PowNonce, ProtocolVersion, PubkeyHash20,
    PublicKeyBytes, SecretKeyBytes, SignatureBytes, SignatureScheme, TimestampMs, TxId, WitnessId,
};

mod error;
mod policy;
mod types;

/// 既知チェックポイント（高さとブロックハッシュの組）です。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Checkpoint {
    pub height: BlockHeight,
    pub block_hash: BlockHash,
}

/// 創設者が公開前マイニング完了後に固定した Mainnet チェックポイント一覧です。
pub const MAINNET_CHECKPOINTS: &[Checkpoint] = &[Checkpoint {
    height: BlockHeight::from_raw(2_602),
    block_hash: BlockHash::from_bytes([
        0x00, 0x00, 0x30, 0x1d, 0x18, 0xd7, 0x6e, 0x3b, 0xa5, 0xc3, 0x07, 0x0f, 0x08, 0xf3, 0x09,
        0xea, 0x3c, 0x06, 0xb1, 0xc5, 0xd4, 0x98, 0x75, 0xfb, 0x97, 0x63, 0xc2, 0xee, 0xf1, 0x81,
        0xce, 0x2a,
    ]),
}];

/// 公開運用時の既定 Mainnet シードノード接続先一覧です。
///
/// 追記書式例:
/// ```ignore
/// "203.0.113.10:9735",
/// ```
pub const DEFAULT_MAINNET_SEEDS: &[&str] = &[];
