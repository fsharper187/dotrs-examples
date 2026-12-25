use alloc::string::String;
use core::fmt;

/// 全モジュール共通のエラー型です。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CoinError {
    InvalidArgument(String),
    InvalidAddress(String),
    InvalidDifficulty(u8),
    InvalidTransaction(String),
    InvalidBlock(String),
    InvalidEncoding(String),
    QuotaExceeded(&'static str),
    NumericOverflow(&'static str),
    InsufficientBalance,
    FeeTooLow { actual: u64, minimum: u64 },
    DustNewAccount { actual: u64, minimum: u64 },
    NonceMismatch { expected: u64, actual: u64 },
    CryptoFailure(String),
    WalletError(String),
    StorageCorrupted(String),
    CheckpointMismatch(u64),
    CheckpointReorgForbidden(u64),
    IoFailure(String),
    NetworkError(String),
    NodeError(String),
}

impl fmt::Display for CoinError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidArgument(msg) => write!(f, "引数エラー: {msg}"),
            Self::InvalidAddress(msg) => write!(f, "不正なアドレス: {msg}"),
            Self::InvalidDifficulty(bits) => write!(f, "不正な難易度ビット数: {bits}"),
            Self::InvalidTransaction(msg) => write!(f, "不正なトランザクション: {msg}"),
            Self::InvalidBlock(msg) => write!(f, "不正なブロック: {msg}"),
            Self::InvalidEncoding(msg) => write!(f, "バイナリ形式エラー: {msg}"),
            Self::QuotaExceeded(msg) => write!(f, "クォータ上限超過: {msg}"),
            Self::NumericOverflow(msg) => write!(f, "数値オーバーフロー: {msg}"),
            Self::InsufficientBalance => f.write_str("口座残高が不足しています"),
            Self::FeeTooLow { actual, minimum } => {
                write!(
                    f,
                    "手数料が最低中継手数料を下回っています (actual={actual}, min={minimum})"
                )
            }
            Self::DustNewAccount { actual, minimum } => {
                write!(
                    f,
                    "新規受取口座への送金額が最小額を下回っています (actual={actual}, min={minimum})"
                )
            }
            Self::NonceMismatch { expected, actual } => {
                write!(
                    f,
                    "口座 nonce が一致しません (expected={expected}, actual={actual})"
                )
            }
            Self::CryptoFailure(msg) => write!(f, "暗号処理エラー: {msg}"),
            Self::WalletError(msg) => write!(f, "ウォレットエラー: {msg}"),
            Self::StorageCorrupted(msg) => write!(f, "ストレージ破損検知: {msg}"),
            Self::CheckpointMismatch(h) => {
                write!(
                    f,
                    "チェックポイントのブロックハッシュが一致しません (height={h})"
                )
            }
            Self::CheckpointReorgForbidden(h) => {
                write!(
                    f,
                    "チェックポイント高 ({h}) より浅い分岐への Reorg は禁止されています"
                )
            }
            Self::IoFailure(msg) => write!(f, "I/O エラー: {msg}"),
            Self::NetworkError(msg) => write!(f, "通信エラー: {msg}"),
            Self::NodeError(msg) => write!(f, "ノードエラー: {msg}"),
        }
    }
}

pub type CoinResult<T> = Result<T, CoinError>;
