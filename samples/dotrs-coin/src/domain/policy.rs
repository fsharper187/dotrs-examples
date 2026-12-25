use alloc::format;
use core::time::Duration;

use super::error::{CoinError, CoinResult};

pub struct MtpWindow;
impl MtpWindow {
    pub const BLOCKS: usize = 11;
}

pub struct ClockDriftQuota;
impl ClockDriftQuota {
    pub const MAX_FUTURE_MS: u64 = 120_000;
}

pub struct DaaConfig;
impl DaaConfig {
    pub const WINDOW_BLOCKS: u64 = 200;
    pub const TARGET_BLOCK_MS: u64 = 1_000;
    pub const TARGET_WINDOW_MS: u64 = Self::WINDOW_BLOCKS * Self::TARGET_BLOCK_MS;
    pub const FAST_THRESHOLD_MS: u64 = Self::TARGET_WINDOW_MS / 2;
    pub const SLOW_THRESHOLD_MS: u64 = Self::TARGET_WINDOW_MS * 2;
}

pub struct CoinbaseTagQuota;
impl CoinbaseTagQuota {
    pub const MAX_BYTES: usize = 64;
    pub const MAINNET_GENESIS_TAG: &'static [u8] = b"dotrs-coin/mainnet/genesis/2026";
    pub const DEVNET_GENESIS_TAG: &'static [u8] = b"dotrs-coin/devnet/genesis/2026";
}

pub struct WireQuota;
impl WireQuota {
    pub const MAX_PUBKEY_BYTES: usize = 4_096;
    pub const MAX_SIGNATURE_BYTES: usize = 24_576;
    pub const MAX_TX_WITNESS_BYTES: usize = 32_768;
    pub const MAX_TXS_PER_BLOCK: usize = 64;
    pub const MAX_UNDO_ENTRIES: usize = Self::MAX_TXS_PER_BLOCK * 2 + 1;
    pub const MAX_BLOCK_BYTES: usize = 2_097_152;
    pub const MAX_BLOCKS_PER_BATCH: u32 = 4;
    pub const MAX_FRAME_BYTES: usize = 8_388_608;
    pub const MAX_MEMPOOL_TXS: usize = 512;
    pub const MAX_PEERS: usize = 16;
    pub const MAX_MINE_BLOCKS: u32 = 10_000;
    pub const MAX_STRING_BYTES: usize = 4_096;
    pub const MAX_ACCOUNTS_SNAPSHOT: usize = 1_000_000;
    pub const MAX_CHAIN_EXPORT_BLOCKS: usize = 100_000;
    pub const MAX_HEADER_BYTES: usize = 256;
    pub const FRAME_HEADER_BYTES: usize = 11;
    /// P2P ピア間通信および TCP 接続確立・初期フレームヘッダ待機の防御タイムアウト（秒）。
    pub const P2P_SOCKET_TIMEOUT_SECS: u64 = 15;
    /// 即時応答系ローカル管理 RPC の送受信タイムアウト（秒）。
    pub const RPC_SOCKET_TIMEOUT_SECS: u64 = 60;
    /// 長時間・大容量ローカル管理 RPC の書き込みタイムアウト（秒：1 時間）。
    pub const LONG_RPC_WRITE_TIMEOUT_SECS: u64 = 3_600;
}

/// TCP ストリームの用途別タイムアウト区分です。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SocketTimeoutProfile {
    /// P2P ピア間通信（接続・読み取り・書き込みすべて短い防御タイムアウトを維持）。
    P2p,
    /// 短時間で完了するローカル管理 RPC（`status` / `nonce` / `send` / `stop`）。
    ShortRpc,
    /// 長時間かかり得るローカル管理 RPC（`mine` / `import-chain` / `export-chain` / `add-peer` / `chain`）。
    /// クライアント・サーバー双方の読み取りタイムアウトを無制限（`None`）とします。
    LongRpc,
}

impl SocketTimeoutProfile {
    /// TCP 接続確立時のタイムアウトを返します。
    pub const fn connect_timeout(self) -> Duration {
        Duration::from_secs(WireQuota::P2P_SOCKET_TIMEOUT_SECS)
    }

    /// ソケット読み取りタイムアウトを返します（`LongRpc` は無制限）。
    pub const fn read_timeout(self) -> Option<Duration> {
        match self {
            Self::P2p => Some(Duration::from_secs(WireQuota::P2P_SOCKET_TIMEOUT_SECS)),
            Self::ShortRpc => Some(Duration::from_secs(WireQuota::RPC_SOCKET_TIMEOUT_SECS)),
            Self::LongRpc => None,
        }
    }

    /// ソケット書き込みタイムアウトを返します。
    pub const fn write_timeout(self) -> Option<Duration> {
        match self {
            Self::P2p => Some(Duration::from_secs(WireQuota::P2P_SOCKET_TIMEOUT_SECS)),
            Self::ShortRpc => Some(Duration::from_secs(WireQuota::RPC_SOCKET_TIMEOUT_SECS)),
            Self::LongRpc => Some(Duration::from_secs(WireQuota::LONG_RPC_WRITE_TIMEOUT_SECS)),
        }
    }
}

pub struct WalletKdfPolicy;
impl WalletKdfPolicy {
    pub const MAGIC: [u8; 4] = *b"DCWL";
    pub const HEADER_BYTES: usize = 60;
    pub const SALT_BYTES: usize = 16;
    pub const NONCE_BYTES: usize = 12;
    pub const DERIVED_KEY_BYTES: usize = 32;
    pub const DEFAULT_MEM_KIB: u32 = 16_384;
    pub const DEFAULT_ITERS: u32 = 2;
    pub const DEFAULT_PARALLELISM: u32 = 1;
    pub const MAX_MEM_KIB: u32 = 65_536;
    pub const MAX_ITERS: u32 = 16;
    pub const MAX_PARALLELISM: u32 = 4;
    pub const MAX_SECRET_KEY_BYTES: usize = 16_384;
    pub const MAX_VAULT_FILE_BYTES: usize = 65_536;
}

pub struct StorageMagic;
impl StorageMagic {
    pub const MAGIC_BYTES: usize = 4;
    pub const BLOCKS_LOG: [u8; Self::MAGIC_BYTES] = *b"DCBL";
    pub const STATE_SNAP: [u8; 4] = *b"DCST";
    pub const WORLD_SNAP: [u8; 4] = *b"DCWS";
    pub const CHAIN_BUNDLE: [u8; 4] = *b"DCCB";
    pub const WIRE_FRAME: [u8; 4] = *b"DCMG";
    pub const LOG_TAG_BLOCK_UNDO: u8 = 0x01;
    pub const LOG_TAG_ACTIVE_TIP: u8 = 0x02;
    pub const BLOCKS_LOG_FILE: &'static str = "blocks.log";
    pub const STATE_SNAP_FILE: &'static str = "state.snap";
    pub const WORLD_SNAP_FILE: &'static str = "world.snap";
}

pub struct DomainTag;
impl DomainTag {
    pub const ADDR_PK: &'static [u8] = b"dotrs-coin/addr-pk/v1\0";
    pub const ADDR_CSUM: &'static [u8] = b"dotrs-coin/addr-csum/v1\0";
    pub const TX_SIGN: &'static [u8] = b"dotrs-coin/tx-sign/v1\0";
    pub const TXID: &'static [u8] = b"dotrs-coin/txid/v1\0";
    pub const WTXID_CB: &'static [u8] = b"dotrs-coin/wtxid-cb/v1\0";
    pub const WTXID_TR: &'static [u8] = b"dotrs-coin/wtxid-tr/v1\0";
    pub const MERKLE: &'static [u8] = b"dotrs-coin/merkle/v1\0";
    pub const BLOCK_HDR: &'static [u8] = b"dotrs-coin/block-hdr/v1\0";
    pub const STORAGE: &'static [u8] = b"dotrs-coin/storage/v1\0";
}

pub struct MerklePrefix;
impl MerklePrefix {
    pub const LEAF: u8 = 0x00;
    pub const BRANCH: u8 = 0x01;
    pub const EMPTY: u8 = 0x02;
}

/// バイナリストレージ方式です。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StorageMode {
    InMemory,
    HybridLog,
    MemorySnapshot,
}

impl StorageMode {
    pub fn parse(raw: &str) -> CoinResult<Self> {
        match raw {
            "memory" => Ok(Self::InMemory),
            "hybrid" => Ok(Self::HybridLog),
            "snapshot" => Ok(Self::MemorySnapshot),
            _ => Err(CoinError::InvalidArgument(format!(
                "未知のストレージ方式です: {raw}（memory / hybrid / snapshot）"
            ))),
        }
    }
}
