use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use dotrs::System::Security::Cryptography::Zeroizing;
use dotrs::System::UtcDateTime;

use super::error::{CoinError, CoinResult};
use super::policy::{WalletKdfPolicy, WireQuota};

/// プロトコルおよびバイナリフォーマットのバージョン定数です。
pub struct ProtocolVersion;

impl ProtocolVersion {
    pub const CURRENT: u16 = 1;
}

/// ネットワーク区分（`Mainnet` と `Devnet`）です。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NetworkProfile {
    Mainnet,
    Devnet,
}

impl NetworkProfile {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Mainnet => "mainnet",
            Self::Devnet => "devnet",
        }
    }

    pub fn parse(raw: &str) -> CoinResult<Self> {
        match raw {
            "mainnet" => Ok(Self::Mainnet),
            "devnet" => Ok(Self::Devnet),
            _ => Err(CoinError::InvalidArgument(format!(
                "未知のネットワーク区分です: {raw}（mainnet または devnet を指定してください）"
            ))),
        }
    }
}

/// チェーン識別子です（リプレイ防止のため署名対象およびヘッダに含めます）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ChainId(u32);

impl ChainId {
    pub const MAINNET: Self = Self(1);
    pub const DEVNET_DEFAULT: Self = Self(2);
    pub const DEVNET_MIN: u32 = 2;
    pub const DEVNET_MAX: u32 = 65_535;

    pub const fn from_raw(raw: u32) -> Self {
        Self(raw)
    }

    pub fn parse_devnet(raw: &str) -> CoinResult<Self> {
        let value = raw.parse::<u32>().map_err(|_| {
            CoinError::InvalidArgument(format!("chain-id の数値解析に失敗しました: {raw}"))
        })?;
        if value < Self::DEVNET_MIN || value > Self::DEVNET_MAX {
            return Err(CoinError::InvalidArgument(format!(
                "devnet の chain-id は {}..={} の範囲で指定してください: {value}",
                Self::DEVNET_MIN,
                Self::DEVNET_MAX
            )));
        }
        Ok(Self(value))
    }

    pub const fn as_u32(self) -> u32 {
        self.0
    }
}

/// ブロック高です。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BlockHeight(u64);

impl BlockHeight {
    pub const GENESIS: Self = Self(0);
    pub const HALVING_INTERVAL: u64 = 21_000;
    pub const MAX_SUBSIDY_ERAS: u64 = 36;

    pub const fn from_raw(raw: u64) -> Self {
        Self(raw)
    }

    pub const fn as_u64(self) -> u64 {
        self.0
    }

    pub fn next(self) -> CoinResult<Self> {
        self.0
            .checked_add(1)
            .map(Self)
            .ok_or(CoinError::NumericOverflow("ブロック高が上限を超えました"))
    }

    /// 該当ブロック高での正規採掘報酬（Subsidy）を返します。
    pub fn block_subsidy(self) -> Amount {
        if self.0 == 0 {
            return Amount::ZERO;
        }
        let era = self.0.saturating_sub(1) / Self::HALVING_INTERVAL;
        if era >= Self::MAX_SUBSIDY_ERAS {
            return Amount::ZERO;
        }
        Amount::from_raw(Amount::INITIAL_SUBSIDY_RAW >> era)
    }
}

/// 通貨量（最小単位 atomic、浮動小数点不使用）です。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Amount(u64);

impl Amount {
    pub const ZERO: Self = Self(0);
    pub const ATOMIC_PER_COIN: u64 = 100_000_000;
    pub const INITIAL_SUBSIDY_RAW: u64 = 50_000_000_000;
    pub const MAX_SUPPLY_RAW: u64 = 2_100_000_000_000_000;
    pub const MIN_NEW_ACCOUNT_RAW: u64 = 100_000;
    pub const MIN_NEW_ACCOUNT: Self = Self(Self::MIN_NEW_ACCOUNT_RAW);
    pub const MAX_SUPPLY: Self = Self(Self::MAX_SUPPLY_RAW);

    pub const fn from_raw(raw: u64) -> Self {
        Self(raw)
    }

    pub fn parse_positive(raw: &str) -> CoinResult<Self> {
        let value = raw.parse::<u64>().map_err(|_| {
            CoinError::InvalidArgument(format!("金額の数値解析に失敗しました: {raw}"))
        })?;
        if value == 0 {
            return Err(CoinError::InvalidTransaction(String::from(
                "送金額は 1 以上である必要があります",
            )));
        }
        Ok(Self(value))
    }

    pub const fn as_u64(self) -> u64 {
        self.0
    }

    pub fn checked_add(self, rhs: Self) -> CoinResult<Self> {
        self.0
            .checked_add(rhs.0)
            .map(Self)
            .ok_or(CoinError::NumericOverflow(
                "金額加算がオーバーフローしました",
            ))
    }

    pub fn checked_sub(self, rhs: Self) -> CoinResult<Self> {
        self.0
            .checked_sub(rhs.0)
            .map(Self)
            .ok_or(CoinError::InsufficientBalance)
    }

    pub fn checked_add_fee(self, fee: Fee) -> CoinResult<Self> {
        self.0
            .checked_add(fee.as_u64())
            .map(Self)
            .ok_or(CoinError::NumericOverflow(
                "送金額と手数料の加算がオーバーフローしました",
            ))
    }

    /// 浮動小数点を使わずに小数点以下 8 桁固定の `COIN` 表示文字列を生成します。
    pub fn format_coin(self) -> String {
        let whole = self.0 / Self::ATOMIC_PER_COIN;
        let frac = self.0 % Self::ATOMIC_PER_COIN;
        format!("{whole}.{frac:08}")
    }
}

/// 送金手数料（最小単位 atomic）です。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Fee(u64);

impl Fee {
    pub const ZERO: Self = Self(0);
    pub const MIN_RELAY_FEE_RAW: u64 = 1_000;
    pub const MIN_RELAY_FEE: Self = Self(Self::MIN_RELAY_FEE_RAW);

    pub const fn from_raw(raw: u64) -> Self {
        Self(raw)
    }

    pub fn parse_checked(raw: &str) -> CoinResult<Self> {
        let value = raw.parse::<u64>().map_err(|_| {
            CoinError::InvalidArgument(format!("手数料の数値解析に失敗しました: {raw}"))
        })?;
        let fee = Self(value);
        fee.validate_min_relay()?;
        Ok(fee)
    }

    pub fn validate_min_relay(self) -> CoinResult<()> {
        if self.0 < Self::MIN_RELAY_FEE_RAW {
            return Err(CoinError::FeeTooLow {
                actual: self.0,
                minimum: Self::MIN_RELAY_FEE_RAW,
            });
        }
        Ok(())
    }

    pub const fn as_u64(self) -> u64 {
        self.0
    }

    pub fn checked_add(self, rhs: Self) -> CoinResult<Self> {
        self.0
            .checked_add(rhs.0)
            .map(Self)
            .ok_or(CoinError::NumericOverflow(
                "手数料加算がオーバーフローしました",
            ))
    }
}

/// 口座ごとの単調増加ノンス（リプレイ防止）です。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AccountNonce(u64);

impl AccountNonce {
    pub const INITIAL: Self = Self(0);

    pub const fn from_raw(raw: u64) -> Self {
        Self(raw)
    }

    pub fn parse(raw: &str) -> CoinResult<Self> {
        let value = raw.parse::<u64>().map_err(|_| {
            CoinError::InvalidArgument(format!("nonce の数値解析に失敗しました: {raw}"))
        })?;
        Ok(Self(value))
    }

    pub const fn as_u64(self) -> u64 {
        self.0
    }

    pub fn next(self) -> CoinResult<Self> {
        self.0
            .checked_add(1)
            .map(Self)
            .ok_or(CoinError::NumericOverflow("口座 nonce が上限を超えました"))
    }
}

/// UNIX エポックからのミリ秒時刻です。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TimestampMs(u64);

impl TimestampMs {
    pub const MAINNET_GENESIS: Self = Self(1_766_620_800_000);
    pub const DEVNET_GENESIS: Self = Self(1_766_620_800_000);

    pub const fn from_raw(raw: u64) -> Self {
        Self(raw)
    }

    pub fn now() -> Self {
        let millis = UtcDateTime::now().unix_millis();
        if millis < 0 {
            Self(0)
        } else {
            Self(millis as u64)
        }
    }

    pub const fn as_u64(self) -> u64 {
        self.0
    }
}

/// 先頭ゼロビット数による PoW 難易度です。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DifficultyBits(u8);

impl DifficultyBits {
    pub const MAINNET_INITIAL: Self = Self(12);
    pub const MAINNET_MIN: Self = Self(12);
    pub const DEVNET_DEFAULT: Self = Self(8);
    pub const DEMO_DEFAULT: Self = Self(6);
    pub const CLI_DEVNET_MAX: u8 = 32;
    pub const DEMO_MAX: u8 = 16;
    pub const MAX: u8 = 64;

    pub fn create_consensus(raw: u8) -> CoinResult<Self> {
        if raw > Self::MAX {
            return Err(CoinError::InvalidDifficulty(raw));
        }
        Ok(Self(raw))
    }

    pub fn parse_devnet(raw: &str) -> CoinResult<Self> {
        let value = raw.parse::<u8>().map_err(|_| {
            CoinError::InvalidArgument(format!("difficulty の数値解析に失敗しました: {raw}"))
        })?;
        if value > Self::CLI_DEVNET_MAX {
            return Err(CoinError::InvalidArgument(format!(
                "devnet の difficulty は 0..={} の範囲で指定してください: {value}",
                Self::CLI_DEVNET_MAX
            )));
        }
        Ok(Self(value))
    }

    pub fn parse_demo(raw: &str) -> CoinResult<Self> {
        let value = raw.parse::<u8>().map_err(|_| {
            CoinError::InvalidArgument(format!("demo difficulty の数値解析に失敗しました: {raw}"))
        })?;
        if value > Self::DEMO_MAX {
            return Err(CoinError::InvalidArgument(format!(
                "demo の difficulty は 0..={} の範囲で指定してください: {value}",
                Self::DEMO_MAX
            )));
        }
        Ok(Self(value))
    }

    pub const fn as_u8(self) -> u8 {
        self.0
    }

    pub const fn block_work(self) -> CumulativeWork {
        if self.0 > Self::MAX {
            return CumulativeWork(0);
        }
        CumulativeWork(1u128 << (self.0 as u32))
    }

    pub const fn incremented(self) -> Self {
        if self.0 < Self::MAX {
            Self(self.0.saturating_add(1))
        } else {
            self
        }
    }

    pub const fn decremented_mainnet(self) -> Self {
        if self.0 > Self::MAINNET_MIN.0 {
            Self(self.0.saturating_sub(1))
        } else {
            Self::MAINNET_MIN
        }
    }
}

/// PoW 探索ノンス値です。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PowNonce(u64);

impl PowNonce {
    pub const ZERO: Self = Self(0);

    pub const fn from_raw(raw: u64) -> Self {
        Self(raw)
    }

    pub const fn as_u64(self) -> u64 {
        self.0
    }
}

/// Genesis からの累積仕事量（`sum(1u128 << difficulty_bits)`）です。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CumulativeWork(u128);

impl CumulativeWork {
    pub const ZERO: Self = Self(0);

    pub const fn from_raw(raw: u128) -> Self {
        Self(raw)
    }

    pub const fn as_u128(self) -> u128 {
        self.0
    }

    pub fn checked_add(self, rhs: Self) -> CoinResult<Self> {
        self.0
            .checked_add(rhs.0)
            .map(Self)
            .ok_or(CoinError::NumericOverflow(
                "累積仕事量がオーバーフローしました",
            ))
    }
}

/// 固定長 32 バイトのハッシュ系値オブジェクト長です。
pub const HASH_BYTES_LEN: usize = 32;
/// 公開鍵ハッシュのバイト長です。
pub const PUBKEY_HASH_LEN: usize = 20;
/// 口座識別キー（`scheme_tag || pubkey_hash_20`）のバイト長です。
pub const ACCOUNT_KEY_LEN: usize = 21;
/// チェックサム込み生アドレスバイト長です。
pub const ADDRESS_RAW_LEN: usize = 25;
/// チェックサムのバイト長です。
pub const ADDRESS_CHECKSUM_LEN: usize = 4;

macro_rules! define_hash32 {
    ($doc:literal, $name:ident) => {
        #[doc = $doc]
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name([u8; HASH_BYTES_LEN]);

        impl $name {
            pub const fn from_bytes(bytes: [u8; HASH_BYTES_LEN]) -> Self {
                Self(bytes)
            }

            pub const fn as_bytes(&self) -> &[u8; HASH_BYTES_LEN] {
                &self.0
            }
        }
    };
}

define_hash32!("ブロックヘッダハッシュ（32 バイト）です。", BlockHash);
impl BlockHash {
    pub const ZERO: Self = Self([0u8; HASH_BYTES_LEN]);
}
define_hash32!("RFC 6962 Merkle ルート（32 バイト）です。", MerkleRoot);
define_hash32!(
    "トランザクション本体 ID（Witness 除外・32 バイト）です。",
    TxId
);
define_hash32!(
    "Witness 込みトランザクション ID（32 バイト）です。",
    WitnessId
);

/// 公開鍵ハッシュ（先頭 20 バイト）です。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PubkeyHash20([u8; PUBKEY_HASH_LEN]);

impl PubkeyHash20 {
    pub const ZERO: Self = Self([0u8; PUBKEY_HASH_LEN]);

    pub const fn from_bytes(bytes: [u8; PUBKEY_HASH_LEN]) -> Self {
        Self(bytes)
    }

    pub const fn as_bytes(&self) -> &[u8; PUBKEY_HASH_LEN] {
        &self.0
    }
}

/// 口座識別キー（`1B scheme_tag || 20B pubkey_hash`）です。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AccountKey21([u8; ACCOUNT_KEY_LEN]);

impl AccountKey21 {
    pub const fn from_bytes(bytes: [u8; ACCOUNT_KEY_LEN]) -> Self {
        Self(bytes)
    }

    pub const fn as_bytes(&self) -> &[u8; ACCOUNT_KEY_LEN] {
        &self.0
    }
}

/// 耐量子 3 署名方式です。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SignatureScheme {
    MlDsa44,
    SlhDsaSha2_128f,
    HybridEd25519MlDsa44,
}

impl SignatureScheme {
    pub const TAG_ML_DSA_44: u8 = 0x01;
    pub const TAG_SLH_DSA_SHA2_128F: u8 = 0x02;
    pub const TAG_HYBRID_ED25519_ML_DSA_44: u8 = 0x03;

    pub const fn tag(self) -> u8 {
        match self {
            Self::MlDsa44 => Self::TAG_ML_DSA_44,
            Self::SlhDsaSha2_128f => Self::TAG_SLH_DSA_SHA2_128F,
            Self::HybridEd25519MlDsa44 => Self::TAG_HYBRID_ED25519_ML_DSA_44,
        }
    }

    pub const fn from_tag(tag: u8) -> Option<Self> {
        match tag {
            Self::TAG_ML_DSA_44 => Some(Self::MlDsa44),
            Self::TAG_SLH_DSA_SHA2_128F => Some(Self::SlhDsaSha2_128f),
            Self::TAG_HYBRID_ED25519_ML_DSA_44 => Some(Self::HybridEd25519MlDsa44),
            _ => None,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::MlDsa44 => "mldsa44",
            Self::SlhDsaSha2_128f => "slhdsa128f",
            Self::HybridEd25519MlDsa44 => "hybrid",
        }
    }

    pub fn parse(raw: &str) -> CoinResult<Self> {
        match raw {
            "mldsa44" => Ok(Self::MlDsa44),
            "slhdsa128f" => Ok(Self::SlhDsaSha2_128f),
            "hybrid" => Ok(Self::HybridEd25519MlDsa44),
            _ => Err(CoinError::InvalidArgument(format!(
                "未知の署名方式です: {raw}（mldsa44 / slhdsa128f / hybrid）"
            ))),
        }
    }
}

/// ヒープ管理の公開鍵バイト列です。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PublicKeyBytes(Vec<u8>);

impl PublicKeyBytes {
    pub fn create(bytes: Vec<u8>) -> CoinResult<Self> {
        if bytes.is_empty() || bytes.len() > WireQuota::MAX_PUBKEY_BYTES {
            return Err(CoinError::QuotaExceeded("公開鍵バイト長が上限範囲外です"));
        }
        Ok(Self(bytes))
    }

    pub fn as_slice(&self) -> &[u8] {
        &self.0
    }
}

/// ヒープ管理＋ドロップ時自動ゼロ消去の秘密鍵バイト列です。
pub struct SecretKeyBytes(Zeroizing<Vec<u8>>);

impl SecretKeyBytes {
    pub fn create(bytes: Zeroizing<Vec<u8>>) -> CoinResult<Self> {
        if bytes.is_empty() || bytes.len() > WalletKdfPolicy::MAX_SECRET_KEY_BYTES {
            return Err(CoinError::QuotaExceeded("秘密鍵バイト長が上限範囲外です"));
        }
        Ok(Self(bytes))
    }

    pub fn as_slice(&self) -> &[u8] {
        self.0.as_slice()
    }
}

/// ヒープ管理の署名バイト列です。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignatureBytes(Vec<u8>);

impl SignatureBytes {
    pub fn create(bytes: Vec<u8>) -> CoinResult<Self> {
        if bytes.is_empty() || bytes.len() > WireQuota::MAX_SIGNATURE_BYTES {
            return Err(CoinError::QuotaExceeded("署名バイト長が上限範囲外です"));
        }
        Ok(Self(bytes))
    }

    pub fn as_slice(&self) -> &[u8] {
        &self.0
    }
}
