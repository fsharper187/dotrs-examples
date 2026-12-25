use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use dotrs::System::IO::{File, Path};
use dotrs::System::Security::Cryptography::{
    Aes256Gcm, Argon2Params, Argon2Quota, Argon2id, RandomNumberGenerator, Zeroizing,
};

use crate::codec::{BinaryReader, BinaryWriter};
use crate::crypto::{Address, KeyPair};
use crate::domain::{
    ADDRESS_RAW_LEN, CoinError, CoinResult, ProtocolVersion, PublicKeyBytes, SecretKeyBytes,
    SignatureScheme, StorageMagic, WalletKdfPolicy, WireQuota,
};

/// `Argon2id` + `Aes256Gcm` 暗号化バイナリ鍵ファイル（`.dkey`）の入出力を提供します。
pub struct WalletVault;

impl WalletVault {
    fn kdf_quota() -> Argon2Quota {
        Argon2Quota::new()
            .with_max_memory_kib(WalletKdfPolicy::MAX_MEM_KIB)
            .with_max_time_cost(WalletKdfPolicy::MAX_ITERS)
            .with_max_parallelism(WalletKdfPolicy::MAX_PARALLELISM)
            .with_max_output_len(WalletKdfPolicy::DERIVED_KEY_BYTES)
    }

    /// 鍵ペアを `Argon2id` + `Aes256Gcm` で暗号化したバイト列へ変換します。
    pub fn encrypt(keypair: &KeyPair, passphrase: &str) -> CoinResult<Vec<u8>> {
        if passphrase.is_empty() {
            return Err(CoinError::WalletError(String::from(
                "ウォレットパスフレーズに空文字は指定できません",
            )));
        }

        let salt = RandomNumberGenerator::get_array::<{ WalletKdfPolicy::SALT_BYTES }>()
            .map_err(|e| CoinError::CryptoFailure(format!("ソルト生成失敗: {e}")))?;
        let nonce = RandomNumberGenerator::get_array::<{ WalletKdfPolicy::NONCE_BYTES }>()
            .map_err(|e| CoinError::CryptoFailure(format!("AES ナンス生成失敗: {e}")))?;

        let params = Argon2Params::create(
            WalletKdfPolicy::DEFAULT_MEM_KIB,
            WalletKdfPolicy::DEFAULT_ITERS,
            WalletKdfPolicy::DEFAULT_PARALLELISM,
            WalletKdfPolicy::DERIVED_KEY_BYTES,
        )
        .map_err(|e| CoinError::CryptoFailure(format!("Argon2 パラメータ不正: {e}")))?;
        let derived = Argon2id::derive_key_with_quota(
            passphrase.as_bytes(),
            &salt,
            &params,
            &Self::kdf_quota(),
        )
        .map_err(|e| CoinError::CryptoFailure(format!("Argon2id 鍵導出失敗: {e}")))?;

        let mut header_writer = BinaryWriter::with_capacity(WalletKdfPolicy::HEADER_BYTES);
        header_writer.write_raw(&WalletKdfPolicy::MAGIC);
        header_writer.write_u16(ProtocolVersion::CURRENT);
        header_writer.write_u8(keypair.scheme().tag());
        header_writer.write_raw(&keypair.address().to_raw_bytes());
        header_writer.write_u32(WalletKdfPolicy::DEFAULT_MEM_KIB);
        header_writer.write_u32(WalletKdfPolicy::DEFAULT_ITERS);
        header_writer.write_u32(WalletKdfPolicy::DEFAULT_PARALLELISM);
        header_writer.write_raw(&salt);
        let aad_header = header_writer.into_vec();

        let mut plain_writer = BinaryWriter::new();
        plain_writer
            .write_len_prefixed_bytes(keypair.pubkey().as_slice(), WireQuota::MAX_PUBKEY_BYTES)?;
        plain_writer.write_len_prefixed_bytes(
            keypair.secret_key().as_slice(),
            WalletKdfPolicy::MAX_SECRET_KEY_BYTES,
        )?;
        let plaintext = Zeroizing::new(plain_writer.into_vec());

        let cipher = Aes256Gcm::from_key_slice(derived.as_slice())
            .map_err(|e| CoinError::CryptoFailure(format!("AES-256-GCM 初期化失敗: {e}")))?;
        let ciphertext = cipher
            .encrypt(&nonce, &aad_header, plaintext.as_slice())
            .map_err(|e| CoinError::CryptoFailure(format!("ウォレット暗号化失敗: {e}")))?;

        let mut out = BinaryWriter::with_capacity(
            aad_header
                .len()
                .saturating_add(WalletKdfPolicy::NONCE_BYTES)
                .saturating_add(4)
                .saturating_add(ciphertext.len()),
        );
        out.write_raw(&aad_header);
        out.write_raw(&nonce);
        out.write_len_prefixed_bytes(&ciphertext, WalletKdfPolicy::MAX_VAULT_FILE_BYTES)?;
        Ok(out.into_vec())
    }

    /// 暗号化バイト列を検証・復号して `KeyPair` を復元します。
    pub fn decrypt(bytes: &[u8], passphrase: &str) -> CoinResult<KeyPair> {
        if bytes.len() > WalletKdfPolicy::MAX_VAULT_FILE_BYTES {
            return Err(CoinError::QuotaExceeded(
                "ウォレットファイルサイズが上限を超えています",
            ));
        }
        if bytes.len() < WalletKdfPolicy::HEADER_BYTES {
            return Err(CoinError::WalletError(String::from(
                "ウォレットファイルが短すぎます",
            )));
        }
        let aad_header = bytes
            .get(..WalletKdfPolicy::HEADER_BYTES)
            .ok_or_else(|| CoinError::WalletError(String::from("ヘッダ領域の読み取り失敗")))?;

        let mut reader = BinaryReader::new(bytes);
        let magic = reader.read_fixed::<{ StorageMagic::MAGIC_BYTES }>()?;
        if magic != WalletKdfPolicy::MAGIC {
            return Err(CoinError::WalletError(String::from(
                "ウォレットファイルのマジックバイトが DCWL ではありません",
            )));
        }
        let version = reader.read_u16()?;
        if version != ProtocolVersion::CURRENT {
            return Err(CoinError::WalletError(format!(
                "未対応のウォレットバージョンです: {version}"
            )));
        }
        let scheme_tag = reader.read_u8()?;
        let scheme = SignatureScheme::from_tag(scheme_tag).ok_or_else(|| {
            CoinError::WalletError(format!("未知のウォレット署名方式タグ: 0x{scheme_tag:02x}"))
        })?;
        let raw_addr = reader.read_fixed::<ADDRESS_RAW_LEN>()?;
        let address = Address::from_raw_bytes(&raw_addr)?;
        if address.scheme() != scheme {
            return Err(CoinError::WalletError(String::from(
                "ヘッダの署名方式とアドレスの署名方式が一致しません",
            )));
        }

        let mem_kib = reader.read_u32()?;
        let iters = reader.read_u32()?;
        let parallelism = reader.read_u32()?;
        let salt = reader.read_fixed::<{ WalletKdfPolicy::SALT_BYTES }>()?;
        let nonce = reader.read_fixed::<{ WalletKdfPolicy::NONCE_BYTES }>()?;
        let ciphertext = reader.read_len_prefixed_slice(WalletKdfPolicy::MAX_VAULT_FILE_BYTES)?;
        reader.ensure_finished()?;

        let params = Argon2Params::create(
            mem_kib,
            iters,
            parallelism,
            WalletKdfPolicy::DERIVED_KEY_BYTES,
        )
        .map_err(|e| CoinError::WalletError(format!("KDF パラメータ不正: {e}")))?;
        let quota = Self::kdf_quota();
        quota
            .check(&params, WalletKdfPolicy::DERIVED_KEY_BYTES)
            .map_err(|e| CoinError::WalletError(format!("KDF クォータ超過: {e}")))?;

        let derived =
            Argon2id::derive_key_with_quota(passphrase.as_bytes(), &salt, &params, &quota)
                .map_err(|e| CoinError::WalletError(format!("Argon2id 鍵導出失敗: {e}")))?;

        let cipher = Aes256Gcm::from_key_slice(derived.as_slice())
            .map_err(|e| CoinError::CryptoFailure(format!("AES-256-GCM 初期化失敗: {e}")))?;
        let plaintext_raw = cipher
            .decrypt(&nonce, aad_header, ciphertext)
            .map_err(|_| {
                CoinError::WalletError(String::from(
                    "パスフレーズが誤っているか、ウォレットファイルが改ざんされています",
                ))
            })?;
        let plaintext = Zeroizing::new(plaintext_raw);

        let mut plain_reader = BinaryReader::new(plaintext.as_slice());
        let pubkey_vec = plain_reader.read_len_prefixed_vec(WireQuota::MAX_PUBKEY_BYTES)?;
        let secret_vec = Zeroizing::new(
            plain_reader.read_len_prefixed_vec(WalletKdfPolicy::MAX_SECRET_KEY_BYTES)?,
        );
        plain_reader.ensure_finished()?;

        let pubkey = PublicKeyBytes::create(pubkey_vec)?;
        let secret_key = SecretKeyBytes::create(secret_vec)?;
        KeyPair::create_from_serialized(scheme, address, pubkey, secret_key)
    }

    /// 鍵ペアをアトミック書き込みで `.dkey` ファイルへ保存します。
    pub fn save_to_file(path: &Path<'_>, keypair: &KeyPair, passphrase: &str) -> CoinResult<()> {
        let encoded = Self::encrypt(keypair, passphrase)?;
        File::write_atomic(path, &encoded).map_err(|e| {
            CoinError::IoFailure(format!("ウォレット保存失敗 ({}): {e}", path.as_str()))
        })
    }

    /// `.dkey` ファイルを読み込んで復号し、`KeyPair` を返します。
    pub fn load_from_file(path: &Path<'_>, passphrase: &str) -> CoinResult<KeyPair> {
        let bytes = File::read_all_bytes(path).map_err(|e| {
            CoinError::IoFailure(format!("ウォレット読込失敗 ({}): {e}", path.as_str()))
        })?;
        Self::decrypt(&bytes, passphrase)
    }
}
