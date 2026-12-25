use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use dotrs::System::Convert;
use dotrs::System::Security::Cryptography::{
    Ed25519Signature, Ed25519SigningKey, Ed25519VerifyingKey, MLDsa, MLDsaAlgorithm, Sha3_256,
    SlhDsa, SlhDsaAlgorithm, Zeroizing, fixed_time_eq,
};

use crate::codec::{BinaryReader, BinaryWriter};
use crate::domain::{
    ADDRESS_CHECKSUM_LEN, ADDRESS_RAW_LEN, AccountKey21, CoinError, CoinResult, DomainTag,
    HASH_BYTES_LEN, MerklePrefix, MerkleRoot, PUBKEY_HASH_LEN, PubkeyHash20, PublicKeyBytes,
    SecretKeyBytes, SignatureBytes, SignatureScheme, WireQuota,
};

const MERKLE_ARITY: usize = 2;
const ADDRESS_PREFIX: &str = "dc1";
const ADDRESS_STR_LEN: usize = 53;
const ED25519_PUBKEY_LEN: usize = Ed25519VerifyingKey::PUBLIC_KEY_SIZE;
const ED25519_SEED_LEN: usize = Ed25519SigningKey::SEED_SIZE;
const ED25519_SIG_LEN: usize = Ed25519Signature::SIGNATURE_SIZE;

/// 用途別ドメイン分離 `Sha3_256`（1 回計算）を実行します。
pub fn domain_sha3_256(tag: &[u8], payload: &[u8]) -> [u8; HASH_BYTES_LEN] {
    let mut hasher = Sha3_256::new();
    hasher.update(tag);
    hasher.update(payload);
    hasher.finalize()
}

/// 2 つのバイトスライスを結合してドメイン分離 `Sha3_256` を実行します。
pub fn domain_sha3_256_pair(tag: &[u8], first: &[u8], second: &[u8]) -> [u8; HASH_BYTES_LEN] {
    let mut hasher = Sha3_256::new();
    hasher.update(tag);
    hasher.update(first);
    hasher.update(second);
    hasher.finalize()
}

/// 公開鍵ハッシュ（`ADDR_PK(scheme_tag || pubkey)` の先頭 20 バイト）を算出します。
pub fn compute_pubkey_hash(scheme: SignatureScheme, pubkey: &PublicKeyBytes) -> PubkeyHash20 {
    let tag_byte = [scheme.tag()];
    let digest = domain_sha3_256_pair(DomainTag::ADDR_PK, &tag_byte, pubkey.as_slice());
    let mut out = [0u8; PUBKEY_HASH_LEN];
    if let Some(src) = digest.get(..PUBKEY_HASH_LEN) {
        out.copy_from_slice(src);
    }
    PubkeyHash20::from_bytes(out)
}

/// アドレス検査値（`ADDR_CSUM(scheme_tag || pubkey_hash_20)` の先頭 4 バイト）を算出します。
fn compute_address_checksum(
    scheme: SignatureScheme,
    pubkey_hash: PubkeyHash20,
) -> [u8; ADDRESS_CHECKSUM_LEN] {
    let tag_byte = [scheme.tag()];
    let digest = domain_sha3_256_pair(DomainTag::ADDR_CSUM, &tag_byte, pubkey_hash.as_bytes());
    let mut out = [0u8; ADDRESS_CHECKSUM_LEN];
    if let Some(src) = digest.get(..ADDRESS_CHECKSUM_LEN) {
        out.copy_from_slice(src);
    }
    out
}

/// 公開鍵隠蔽アドレス（`1B scheme || 20B pubkey_hash || 4B checksum`）です。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Address {
    scheme: SignatureScheme,
    pubkey_hash: PubkeyHash20,
    checksum: [u8; ADDRESS_CHECKSUM_LEN],
}

impl Address {
    /// 方式タグと公開鍵ハッシュから正規チェックサム付きアドレスを構築します。
    pub fn from_parts(scheme: SignatureScheme, pubkey_hash: PubkeyHash20) -> Self {
        let checksum = compute_address_checksum(scheme, pubkey_hash);
        Self {
            scheme,
            pubkey_hash,
            checksum,
        }
    }

    /// 公開鍵と署名方式からアドレスを導出します。
    pub fn derive_from_pubkey(scheme: SignatureScheme, pubkey: &PublicKeyBytes) -> Self {
        let hash = compute_pubkey_hash(scheme, pubkey);
        Self::from_parts(scheme, hash)
    }

    /// Genesis ブロック専用の決定論的バーンアドレスを返します。
    pub fn genesis_burn() -> Self {
        Self::from_parts(SignatureScheme::MlDsa44, PubkeyHash20::ZERO)
    }

    pub const fn scheme(self) -> SignatureScheme {
        self.scheme
    }

    /// 台帳格納用の 21 バイト識別キー（`scheme_tag || pubkey_hash_20`）を返します。
    pub fn account_key(self) -> AccountKey21 {
        let mut raw = [0u8; crate::domain::ACCOUNT_KEY_LEN];
        if let Some(slot) = raw.get_mut(0) {
            *slot = self.scheme.tag();
        }
        if let Some(dst) = raw.get_mut(1..crate::domain::ACCOUNT_KEY_LEN) {
            dst.copy_from_slice(self.pubkey_hash.as_bytes());
        }
        AccountKey21::from_bytes(raw)
    }

    /// 25 バイト生表現を返します。
    pub fn to_raw_bytes(self) -> [u8; ADDRESS_RAW_LEN] {
        let mut raw = [0u8; ADDRESS_RAW_LEN];
        if let Some(slot) = raw.get_mut(0) {
            *slot = self.scheme.tag();
        }
        if let Some(dst) = raw.get_mut(1..crate::domain::ACCOUNT_KEY_LEN) {
            dst.copy_from_slice(self.pubkey_hash.as_bytes());
        }
        if let Some(dst) = raw.get_mut(crate::domain::ACCOUNT_KEY_LEN..ADDRESS_RAW_LEN) {
            dst.copy_from_slice(&self.checksum);
        }
        raw
    }

    /// 25 バイト生表現から方式タグおよびチェックサム（定数時間比較）を検証して復元します。
    pub fn from_raw_bytes(raw: &[u8]) -> CoinResult<Self> {
        if raw.len() != ADDRESS_RAW_LEN {
            return Err(CoinError::InvalidAddress(format!(
                "生アドレス長が不正です: {}",
                raw.len()
            )));
        }
        let &tag = raw
            .get(0)
            .ok_or_else(|| CoinError::InvalidAddress(String::from("方式タグが欠落しています")))?;
        let scheme = SignatureScheme::from_tag(tag).ok_or_else(|| {
            CoinError::InvalidAddress(format!("未知の署名方式タグです: 0x{tag:02x}"))
        })?;
        let hash_slice = raw.get(1..crate::domain::ACCOUNT_KEY_LEN).ok_or_else(|| {
            CoinError::InvalidAddress(String::from("公開鍵ハッシュ領域が欠落しています"))
        })?;
        let hash_arr = <[u8; PUBKEY_HASH_LEN]>::try_from(hash_slice)
            .map_err(|_| CoinError::InvalidAddress(String::from("公開鍵ハッシュ長が不正です")))?;
        let csum_slice = raw
            .get(crate::domain::ACCOUNT_KEY_LEN..ADDRESS_RAW_LEN)
            .ok_or_else(|| {
                CoinError::InvalidAddress(String::from("チェックサム領域が欠落しています"))
            })?;
        let pubkey_hash = PubkeyHash20::from_bytes(hash_arr);
        let expected = compute_address_checksum(scheme, pubkey_hash);
        if !fixed_time_eq(&expected, csum_slice) {
            return Err(CoinError::InvalidAddress(String::from(
                "アドレスチェックサムが一致しません",
            )));
        }
        Ok(Self {
            scheme,
            pubkey_hash,
            checksum: expected,
        })
    }

    /// 固定 53 文字の `"dc1"` + 小文字 16 進文字列表現を返します。
    pub fn format_dc1(self) -> String {
        let hex = Convert::to_hex_string_lower(&self.to_raw_bytes());
        format!("{ADDRESS_PREFIX}{hex}")
    }

    /// `"dc1"` 形式（固定 53 文字・小文字 hex・正規方式タグ・定数時間チェックサム）を厳格解析します。
    pub fn parse(raw: &str) -> CoinResult<Self> {
        if raw.len() != ADDRESS_STR_LEN {
            return Err(CoinError::InvalidAddress(format!(
                "dc1 アドレス長は {ADDRESS_STR_LEN} 文字である必要があります: {}",
                raw.len()
            )));
        }
        let hex_part = raw.strip_prefix(ADDRESS_PREFIX).ok_or_else(|| {
            CoinError::InvalidAddress(String::from("アドレス接頭辞は dc1 である必要があります"))
        })?;
        if hex_part.bytes().any(|b| b.is_ascii_uppercase()) {
            return Err(CoinError::InvalidAddress(String::from(
                "dc1 アドレスは大文字を含めず小文字 16 進で指定してください",
            )));
        }
        let decoded = Convert::from_hex(hex_part)
            .map_err(|_| CoinError::InvalidAddress(String::from("16 進デコードに失敗しました")))?;
        Self::from_raw_bytes(&decoded)
    }
}

/// 生成済み鍵ペア（ヒープ保持＋秘密鍵ゼロ消去）です。
pub struct KeyPair {
    scheme: SignatureScheme,
    address: Address,
    pubkey: PublicKeyBytes,
    secret_key: SecretKeyBytes,
}

impl KeyPair {
    pub fn generate(scheme: SignatureScheme) -> CoinResult<Self> {
        let (pubkey, secret_key) = match scheme {
            SignatureScheme::MlDsa44 => generate_mldsa44()?,
            SignatureScheme::SlhDsaSha2_128f => generate_slhdsa128f()?,
            SignatureScheme::HybridEd25519MlDsa44 => generate_hybrid()?,
        };
        let address = Address::derive_from_pubkey(scheme, &pubkey);
        Ok(Self {
            scheme,
            address,
            pubkey,
            secret_key,
        })
    }

    pub fn create_from_serialized(
        scheme: SignatureScheme,
        address: Address,
        pubkey: PublicKeyBytes,
        secret_key: SecretKeyBytes,
    ) -> CoinResult<Self> {
        let derived = Address::derive_from_pubkey(scheme, &pubkey);
        if derived != address {
            return Err(CoinError::WalletError(String::from(
                "復号した公開鍵から導出したアドレスがウォレットヘッダと一致しません",
            )));
        }
        Ok(Self {
            scheme,
            address,
            pubkey,
            secret_key,
        })
    }

    pub const fn scheme(&self) -> SignatureScheme {
        self.scheme
    }

    pub const fn address(&self) -> Address {
        self.address
    }

    pub const fn pubkey(&self) -> &PublicKeyBytes {
        &self.pubkey
    }

    pub const fn secret_key(&self) -> &SecretKeyBytes {
        &self.secret_key
    }

    pub fn sign_digest(&self, digest: &[u8; HASH_BYTES_LEN]) -> CoinResult<SignatureBytes> {
        sign_with_secret(self.scheme, self.secret_key.as_slice(), digest)
    }
}

fn generate_mldsa44() -> CoinResult<(PublicKeyBytes, SecretKeyBytes)> {
    let key = MLDsa::generate_key(MLDsaAlgorithm::MLDsa44)
        .map_err(|e| CoinError::CryptoFailure(format!("ML-DSA-44 鍵生成失敗: {e}")))?;
    let pk = PublicKeyBytes::create(key.export_public_key())?;
    let sk_raw = key
        .export_private_seed()
        .map_err(|e| CoinError::CryptoFailure(format!("ML-DSA-44 シード出力失敗: {e}")))?;
    let sk = SecretKeyBytes::create(sk_raw)?;
    Ok((pk, sk))
}

fn generate_slhdsa128f() -> CoinResult<(PublicKeyBytes, SecretKeyBytes)> {
    let key = SlhDsa::generate_key(SlhDsaAlgorithm::SlhDsaSha2_128f)
        .map_err(|e| CoinError::CryptoFailure(format!("SLH-DSA-SHA2-128f 鍵生成失敗: {e}")))?;
    let pk = PublicKeyBytes::create(key.export_public_key())?;
    let sk_raw = key
        .export_private_seed()
        .map_err(|e| CoinError::CryptoFailure(format!("SLH-DSA シード出力失敗: {e}")))?;
    let sk = SecretKeyBytes::create(sk_raw)?;
    Ok((pk, sk))
}

fn generate_hybrid() -> CoinResult<(PublicKeyBytes, SecretKeyBytes)> {
    let ed = Ed25519SigningKey::create_random()
        .map_err(|e| CoinError::CryptoFailure(format!("Ed25519 鍵生成失敗: {e}")))?;
    let ml = MLDsa::generate_key(MLDsaAlgorithm::MLDsa44)
        .map_err(|e| CoinError::CryptoFailure(format!("ハイブリッド ML-DSA-44 鍵生成失敗: {e}")))?;

    let mut pk_writer = BinaryWriter::new();
    pk_writer.write_len_prefixed_bytes(&ed.verifying_key().to_bytes(), ED25519_PUBKEY_LEN)?;
    pk_writer.write_len_prefixed_bytes(&ml.export_public_key(), WireQuota::MAX_PUBKEY_BYTES)?;
    let pk = PublicKeyBytes::create(pk_writer.into_vec())?;

    let ed_seed = ed.to_bytes();
    let ml_seed = ml.export_private_seed().map_err(|e| {
        CoinError::CryptoFailure(format!("ハイブリッド ML-DSA シード出力失敗: {e}"))
    })?;
    let mut sk_writer = BinaryWriter::new();
    sk_writer.write_len_prefixed_bytes(&*ed_seed, ED25519_SEED_LEN)?;
    sk_writer.write_len_prefixed_bytes(ml_seed.as_slice(), WireQuota::MAX_PUBKEY_BYTES)?;
    let sk = SecretKeyBytes::create(Zeroizing::new(sk_writer.into_vec()))?;
    Ok((pk, sk))
}

fn sign_with_secret(
    scheme: SignatureScheme,
    sk_bytes: &[u8],
    digest: &[u8; HASH_BYTES_LEN],
) -> CoinResult<SignatureBytes> {
    match scheme {
        SignatureScheme::MlDsa44 => {
            let key = MLDsa::import_private_seed(MLDsaAlgorithm::MLDsa44, sk_bytes)
                .map_err(|e| CoinError::CryptoFailure(format!("ML-DSA-44 鍵復元失敗: {e}")))?;
            let sig = key
                .sign_data(digest)
                .map_err(|e| CoinError::CryptoFailure(format!("ML-DSA-44 署名失敗: {e}")))?;
            SignatureBytes::create(sig)
        }
        SignatureScheme::SlhDsaSha2_128f => {
            let key = SlhDsa::import_private_seed(SlhDsaAlgorithm::SlhDsaSha2_128f, sk_bytes)
                .map_err(|e| CoinError::CryptoFailure(format!("SLH-DSA 鍵復元失敗: {e}")))?;
            let sig = key
                .sign_data(digest)
                .map_err(|e| CoinError::CryptoFailure(format!("SLH-DSA 署名失敗: {e}")))?;
            SignatureBytes::create(sig)
        }
        SignatureScheme::HybridEd25519MlDsa44 => {
            let mut reader = BinaryReader::new(sk_bytes);
            let ed_seed = reader.read_len_prefixed_slice(ED25519_SEED_LEN)?;
            let ml_seed = reader.read_len_prefixed_slice(WireQuota::MAX_PUBKEY_BYTES)?;
            reader.ensure_finished()?;

            let ed = Ed25519SigningKey::from_slice(ed_seed)
                .map_err(|e| CoinError::CryptoFailure(format!("Ed25519 秘密鍵復元失敗: {e}")))?;
            let ml = MLDsa::import_private_seed(MLDsaAlgorithm::MLDsa44, ml_seed)
                .map_err(|e| CoinError::CryptoFailure(format!("ML-DSA-44 秘密鍵復元失敗: {e}")))?;

            let ed_sig = ed.sign(digest).to_bytes();
            let ml_sig = ml.sign_data(digest).map_err(|e| {
                CoinError::CryptoFailure(format!("ハイブリッド ML-DSA 署名失敗: {e}"))
            })?;

            let mut sig_writer = BinaryWriter::new();
            sig_writer.write_len_prefixed_bytes(&ed_sig, ED25519_SIG_LEN)?;
            sig_writer.write_len_prefixed_bytes(&ml_sig, WireQuota::MAX_SIGNATURE_BYTES)?;
            SignatureBytes::create(sig_writer.into_vec())
        }
    }
}

/// 提示された公開鍵・署名・方式で署名対象ダイジェストを厳格検証します。
pub fn verify_digest(
    scheme: SignatureScheme,
    pubkey: &PublicKeyBytes,
    digest: &[u8; HASH_BYTES_LEN],
    signature: &SignatureBytes,
) -> CoinResult<bool> {
    match scheme {
        SignatureScheme::MlDsa44 => {
            let verifier = MLDsa::import_public_key(MLDsaAlgorithm::MLDsa44, pubkey.as_slice())
                .map_err(|e| CoinError::CryptoFailure(format!("ML-DSA-44 公開鍵不正: {e}")))?;
            verifier
                .verify_data(digest, signature.as_slice())
                .map_err(|e| CoinError::CryptoFailure(format!("ML-DSA-44 検証エラー: {e}")))
        }
        SignatureScheme::SlhDsaSha2_128f => {
            let verifier =
                SlhDsa::import_public_key(SlhDsaAlgorithm::SlhDsaSha2_128f, pubkey.as_slice())
                    .map_err(|e| CoinError::CryptoFailure(format!("SLH-DSA 公開鍵不正: {e}")))?;
            verifier
                .verify_data(digest, signature.as_slice())
                .map_err(|e| CoinError::CryptoFailure(format!("SLH-DSA 検証エラー: {e}")))
        }
        SignatureScheme::HybridEd25519MlDsa44 => {
            let mut pk_reader = BinaryReader::new(pubkey.as_slice());
            let ed_pk_bytes = pk_reader.read_len_prefixed_slice(ED25519_PUBKEY_LEN)?;
            let ml_pk_bytes = pk_reader.read_len_prefixed_slice(WireQuota::MAX_PUBKEY_BYTES)?;
            pk_reader.ensure_finished()?;

            let mut sig_reader = BinaryReader::new(signature.as_slice());
            let ed_sig_bytes = sig_reader.read_len_prefixed_slice(ED25519_SIG_LEN)?;
            let ml_sig_bytes =
                sig_reader.read_len_prefixed_slice(WireQuota::MAX_SIGNATURE_BYTES)?;
            sig_reader.ensure_finished()?;

            let ed_pk = Ed25519VerifyingKey::from_slice(ed_pk_bytes)
                .map_err(|e| CoinError::CryptoFailure(format!("Ed25519 公開鍵不正: {e}")))?;
            let ed_sig = Ed25519Signature::from_slice(ed_sig_bytes)
                .map_err(|e| CoinError::CryptoFailure(format!("Ed25519 署名不正: {e}")))?;
            let ed_ok = ed_pk.verify(digest, &ed_sig).is_ok();

            let ml_pk = MLDsa::import_public_key(MLDsaAlgorithm::MLDsa44, ml_pk_bytes)
                .map_err(|e| CoinError::CryptoFailure(format!("ML-DSA-44 公開鍵不正: {e}")))?;
            let ml_ok = ml_pk
                .verify_data(digest, ml_sig_bytes)
                .map_err(|e| CoinError::CryptoFailure(format!("ML-DSA-44 検証エラー: {e}")))?;

            Ok(ed_ok && ml_ok)
        }
    }
}

/// RFC 6962 ドメイン分離 Merkle 木（末尾 1 個余りは複製せず昇格）のルートを算出します。
pub fn compute_merkle_root(items: &[&[u8]]) -> MerkleRoot {
    if items.is_empty() {
        return MerkleRoot::from_bytes(domain_sha3_256(DomainTag::MERKLE, &[MerklePrefix::EMPTY]));
    }
    let mut layer: Vec<[u8; HASH_BYTES_LEN]> = Vec::with_capacity(items.len());
    for item in items {
        let leaf = domain_sha3_256_pair(DomainTag::MERKLE, &[MerklePrefix::LEAF], item);
        layer.push(leaf);
    }
    while layer.len() > 1 {
        let next_cap = layer.len().div_ceil(MERKLE_ARITY);
        let mut next: Vec<[u8; HASH_BYTES_LEN]> = Vec::with_capacity(next_cap);
        for chunk in layer.chunks(MERKLE_ARITY) {
            match chunk {
                [left, right] => {
                    let mut hasher = Sha3_256::new();
                    hasher.update(DomainTag::MERKLE);
                    hasher.update(&[MerklePrefix::BRANCH]);
                    hasher.update(left);
                    hasher.update(right);
                    next.push(hasher.finalize());
                }
                [single] => {
                    // CVE-2012-2459 防止のため末尾単独ノードは複製せずそのまま昇格させる
                    next.push(*single);
                }
                _ => {}
            }
        }
        layer = next;
    }
    let root = layer.first().copied().unwrap_or([0u8; HASH_BYTES_LEN]);
    MerkleRoot::from_bytes(root)
}

/// 32 バイト配列を小文字 16 進文字列へ整形します。
pub fn hash_to_hex(bytes: &[u8; HASH_BYTES_LEN]) -> String {
    Convert::to_hex_string_lower(bytes)
}

/// 32 バイトハッシュの 16 進文字列を厳格解析します。
pub fn parse_hash32_hex(raw: &str) -> CoinResult<[u8; HASH_BYTES_LEN]> {
    let decoded = Convert::from_hex(raw).map_err(|_| {
        CoinError::InvalidArgument(format!("ハッシュ 16 進文字列が不正です: {raw}"))
    })?;
    <[u8; HASH_BYTES_LEN]>::try_from(decoded.as_slice()).map_err(|_| {
        CoinError::InvalidArgument(format!(
            "ハッシュ長は {HASH_BYTES_LEN} バイト (64 桁 hex) である必要があります: {}",
            raw.len()
        ))
    })
}
