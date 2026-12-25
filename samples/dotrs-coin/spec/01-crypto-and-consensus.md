# dotrs-coin 技術仕様書 01: 耐量子暗号・トークノミクス・現代版コンセンサス

## 1. 設計原則

`dotrs-coin` は `dotrs` v1.3（`default-features = false`, `features = ["standalone-runtime", "fs", "process", "crypto", "pqc", "net"]`）のみに依存する `#![no_std]` + `alloc` 構成の耐量子ネイティブ P2P ミニブロックチェーン実装である。以下のドメイン設計規約・暗号安全性規約・実装品質規約を全モジュールに適用する。

1. **DDD 値オブジェクト設計と生リテラル禁止**
   - 算術の単位元（`0` / `1`）を除くすべての固定値（通貨単位、発行上限、初期報酬、半減期、難易度範囲、MTP 窓幅、DAA 周期、ハッシュ長、ドメイン分離タグ、クォータ上限、マジックバイト等）を関数や分岐の中に直書きすることを禁止し、対応するドメイン型の関連定数または `enum` に集約する。
   - コマンドライン引数（`&str`）・ファイル・TCP ソケットとのプリミティブ入出力は境界層（`cli.rs` / `codec.rs` / `storage.rs` / `wire.rs` / `node.rs`）でドメイン型へ即時変換し、純粋コア層（`domain.rs` / `crypto.rs` / `tx.rs` / `ledger.rs` / `chain.rs`）の公開境界に生の未検証プリミティブを露出させない。
2. **dotrs コンストラクタ・非同期命名規約の厳守**
   - 失敗しない構築のみ `new*` を用い、不変条件の検証を伴い `Result`（または `Option`）を返す構築は `create*` / `parse*` / `load*` / `try_*` に統一する（`fn new* -> Result` は禁止）。
   - 非同期関数は `*_async`（キャンセルトークン対応時は `*_with_token_async`）に統一する。
3. **完全 Panic-Free・直接添字ゼロ・範囲スライスゼロ・小スタック保護**
   - 製品コードおよび `tests/` 配下を含む全 `.rs` ファイルで `unwrap(` / `expect(` / `panic!` / `todo!` / `unimplemented!` / `unreachable!` / `assert!` / `assert_eq!` / `assert_ne!` を一切使用しない。
   - 配列・スライス・文字列への直接添字 `buf[i]`、範囲スライス `&s[a..b]` / `&s[a..]` / `&s[..b]`、`split_at(` / `split_at_mut(` を一切使用せず、`.get(...)` / `.get_mut(...)`・イテレータ・`SliceCursor`・`checked_*` / `saturating_*` のみで境界安全に実装する。
   - Alpine Linux（musl）の小スタック環境でのスタックオーバーフローを防ぐため、PQC 公開鍵・秘密鍵・署名・ブロック・通信バッファ等の `256` バイトを超えるデータはスタック固定配列に置かず、ヒープ（`Vec<u8>` / `Box<T>`）上で管理する。

---

## 2. モジュール構成と責務境界

全 `.rs` ファイルが `cargo fmt --all` 適用後に 800 行以下（目安 220〜520 行）に収まるよう、以下の責務に分割する。各モジュールの公開宣言は `pub use` 群（ASCII 昇順）→ `pub mod` / `mod` 群（ASCII 昇順）に整列する。

- `src/main.rs`：`#![no_std]` / `#![no_main]` / `#![forbid(unsafe_code)]` / `dotrs::async_entry!`、サブコマンド実行振り分けと終了コード制御
- `src/chain.rs`：`BlockHeader`・`Block`、Genesis 生成、MTP（直近中央値時刻）、DAA（動的難易度調整）、PoW 採掘・検証、チェックポイント強制、累積ワーク比較と `BlockUndo` 自動 Reorg
- `src/cli.rs`：CLI 引数解析、各サブコマンド要求型（`CliCommand`）への検証付き変換、ヘルプ文生成
- `src/codec.rs`：直接添字・範囲スライスを使わないリトルエンディアン決定論的バイナリ直列化（`BinaryWriter` / `BinaryReader`）と事前確保上限検査
- `src/crypto.rs`：`Sha3_256` ドメイン分離ハッシュ、耐量子 3 署名方式（`MlDsa44` / `SlhDsaSha2_128f` / `HybridEd25519MlDsa44`）、公開鍵隠蔽 `Address`、RFC 6962 `MerkleRoot`
- `src/demo.rs`：`demo` サブコマンド（3 ノード起動・採掘・3 署名方式相互送金・分断フォーク・再接続 Reorg 収束の一括実演）
- `src/domain/{mod.rs, types.rs, policy.rs, error.rs}`：全ドメイン値オブジェクト・`enum`・トークノミクス定数・`NetworkProfile`・`MAINNET_CHECKPOINTS`・`DEFAULT_MAINNET_SEEDS`・`WireQuota`・`SocketTimeoutProfile`・`CoinError`
- `src/ledger.rs`：Account + Nonce 台帳（`Ledger`）、正規化 `StateRoot` 算出、巻き戻し用 `BlockUndo`、Nonce 順 `Mempool`
- `src/node/{mod.rs, p2p.rs, rpc.rs}`：`TcpListener` / `TcpStream` 非同期 P2P・RPC ノード、バッチ同期、ゴシップ伝播、1 ブロック単位ロック解放採掘、`ShutdownSignal` 連動の安全な停止
- `src/storage.rs`：`InMemory` / `HybridLog` / `MemorySnapshot` の 3 バイナリストレージ実装、アトミック置換、`export-chain` / `import-chain` バンドル入出力
- `src/tx.rs`：`CoinbaseTx` / `TransferTx` / `Transaction`、SegWit 型 `TxWitness` 分離、`TxId`・`WitnessId` 算出と署名検証
- `src/wallet.rs`：`Argon2id` + `Aes256Gcm` + `Zeroizing` による暗号化バイナリ鍵ファイル（`.dkey`）の生成・保存・復号
- `src/wire.rs`：TCP バイナリフレーム（`DCMG` ヘッダ＋クォータ検証）と P2P / RPC メッセージ直列化
- `tests/main.rs`：`harness = false` の複数ノード・3 ストレージ・Mainnet PoW 同梱サブプロセス E2E テスト（750 行に近づく場合は `tests/` 配下の補助モジュールへ分割可）

---

## 3. ネットワーク区分・トークノミクス・事前採掘保護（`src/domain.rs`）

### 3-1. `NetworkProfile`（`Mainnet` と `Devnet` の分離）

| 項目 | `NetworkProfile::Mainnet`（既定） | `NetworkProfile::Devnet`（`--network devnet`） |
| :--- | :--- | :--- |
| **`ChainId`** | `ChainId::MAINNET = 1`（固定・変更不可） | 既定 `ChainId::DEVNET_DEFAULT = 2`（`--chain-id 2..=65535` 指定可、`1` は拒否） |
| **Genesis Block** | 固定時刻 `TimestampMs::MAINNET_GENESIS = 1_766_620_800_000`、固定タグ `"dotrs-coin/mainnet/genesis/2026"`、報酬 `0`、初期難易度 `DifficultyBits::MAINNET_INITIAL = 12` | 固定時刻 `TimestampMs::DEVNET_GENESIS = 1_766_620_800_000`、タグ `"dotrs-coin/devnet/genesis/2026"`、報酬 `0`、指定難易度 |
| **難易度規則** | コンセンサス DAA 強制（CLI `--difficulty` 指定時は起動エラーで拒否） | 固定難易度（既定 `DifficultyBits::DEVNET_DEFAULT = 8`、`--difficulty 0..=32` 可） |
| **チェックポイント** | `MAINNET_CHECKPOINTS` 定数配列 ＋ 追加 `--checkpoint` を強制 | `--checkpoint` 指定時のみ強制 |
| **既定シード接続** | `DEFAULT_MAINNET_SEEDS` 定数配列 ＋ `--peer` へ接続 | `--peer` 指定先のみへ接続 |

### 3-2. トークノミクス定数と半減期スケジュール

- **最小単位と表示単位**：
  - `Amount::ATOMIC_PER_COIN = 100_000_000`（小数点以下 8 桁の整数 `u64` 管理。浮動小数点は一切使用しない）。
  - 総発行上限 `Amount::MAX_SUPPLY = 2_100_000_000_000_000`（`21,000,000 COIN`）。
- **ブロック採掘報酬（Subsidy）と半減期**：
  - `Height == 0`（Genesis Block）の報酬は `0` とする（無根拠な事前残高書き込みを行わず、創設者の事前採掘分を含む全流通コインを実 PoW で裏付ける）。
  - 初期報酬 `Amount::INITIAL_SUBSIDY = 50_000_000_000`（`500 COIN` / ブロック）。
  - 半減期 `BlockHeight::HALVING_INTERVAL = 21_000` ブロック。`height >= 1` における半減期世代 `era = (height - 1) / 21_000` に対し、`era >= 36` は報酬 `0`、`era < 36` は `INITIAL_SUBSIDY >> era` とする。
  - これにより **`Height = 2,000` までの実 PoW 採掘で累計 `1,000,000 COIN`** に到達し、全世代累計報酬は `Amount::MAX_SUPPLY`（`21,000,000 COIN`）を超えない。
  - Coinbase 受取額の上限は `block_subsidy(height).checked_add(total_transfer_fees)` とする。
- **ゴミ口座（State Bloat）抑止ルール**：
  - 送金トランザクションは最低中継手数料 `Fee::MIN_RELAY_FEE = 1_000`（`0.00001000 COIN`）以上を必須とする。
  - 台帳上に未登録の新規受取アドレスへ送金する場合、送金額は `Amount::MIN_NEW_ACCOUNT = 100_000`（`0.00100000 COIN`）以上を必須とする。口座の `AccountNonce` はリプレイ防止のため一度作成された後は削除・リセットせず単調増加を維持する。

### 3-3. 創設者事前採掘チェックポイントと既定シード定数

公開前に創設者がローカルで目標枚数（例：2,000 ブロック＝100 万 COIN）を実 PoW 採掘した後、公開リポジトリ側でそのチェーンを保護できるよう `src/domain.rs` に以下の定数を定義し、ノード起動・ブロック検証・Reorg 判定のライブ経路で常時参照する（空配列時も未使用警告が一切出ない構造にすること）。

- `pub struct Checkpoint { pub height: BlockHeight, pub block_hash: BlockHash }`
- `pub const MAINNET_CHECKPOINTS: &[Checkpoint] = &[];`（コメントで追記書式例を明記）
- `pub const DEFAULT_MAINNET_SEEDS: &[&str] = &[];`（コメントで `"host:port"` 追記書式例を明記）

**チェックポイント保護規則**：
1. 登録済みチェックポイントと同じ `BlockHeight` を持つブロックは、`block_hash` が一致しない限り `CoinError::CheckpointMismatch` として即座に拒否する。
2. フォーク発生時の Reorg において、現在のアクティブチェーンが通過済みの最大チェックポイント高より浅い共通祖先へ巻き戻す分岐チェーンは、累積ワークの大小にかかわらず拒否する。

---

## 4. 耐量子暗号・公開鍵隠蔽アドレス・RFC 6962 Merkle 木（`src/crypto.rs` / `src/wallet.rs`）

### 4-1. 用途別ドメイン分離 `Sha3_256`

ビットコインの二重 SHA-256（`SHA256d`）を廃止し、長さ伸長攻撃が構造的に成立しない `dotrs::System::Security::Cryptography::Sha3_256` の 1 回計算に用途別 ASCII ドメインタグ（末尾 `\0` 区切り）を前置して使用する。

| 用途 | 前置ドメインタグ | 入力データ |
| :--- | :--- | :--- |
| 公開鍵ハッシュ | `"dotrs-coin/addr-pk/v1\0"` | `[scheme_tag] \|\| canonical_pubkey_bytes`（先頭 20B を採用） |
| アドレス検査値 | `"dotrs-coin/addr-csum/v1\0"` | `[scheme_tag] \|\| pubkey_hash_20`（先頭 4B を採用） |
| 署名対象ダイジェスト | `"dotrs-coin/tx-sign/v1\0"` | `canonical_tx_bytes`（Witness 除外） |
| `TxId` | `"dotrs-coin/txid/v1\0"` | `canonical_tx_bytes`（Witness 除外） |
| `WitnessId`（Coinbase） | `"dotrs-coin/wtxid-cb/v1\0"` | `txid_32` |
| `WitnessId`（Transfer） | `"dotrs-coin/wtxid-tr/v1\0"` | `txid_32 \|\| canonical_witness_bytes` |
| Merkle 木ノード | `"dotrs-coin/merkle/v1\0"` | 空 `[0x02]` / 葉 `[0x00] \|\| item` / 枝 `[0x01] \|\| L_32 \|\| R_32` |
| `BlockHash`（PoW） | `"dotrs-coin/block-hdr/v1\0"` | `canonical_block_header_bytes` |
| ファイル完全性検査 | `"dotrs-coin/storage/v1\0"` | 対象レコードまたはスナップショット本体バイト列 |

### 4-2. 耐量子 3 署名方式（`SignatureScheme`）

2030〜2035 年の NIST 古典公開鍵暗号廃止スケジュールに対応し、古典単独署名を排した以下の 3 方式をサポートする（正確な API 呼び出しは `C:\dev\dotrs-doc` の `System::Security::Cryptography` 仕様に従うこと）。

1. **`SignatureScheme::MlDsa44`（タグ `0x01`・CLI `mldsa44`・既定）**
   - NIST FIPS 204 格子ベース耐量子署名（`ML-DSA-44`）。標準の日常送金用。
2. **`SignatureScheme::SlhDsaSha2_128f`（タグ `0x02`・CLI `slhdsa128f`）**
   - NIST FIPS 205 ハッシュベース・ステートレス耐量子署名（`SLH-DSA-SHA2-128f`）。ハッシュ関数の安全性のみに依拠する長期保管・創設者コールド金庫用。
3. **`SignatureScheme::HybridEd25519MlDsa44`（タグ `0x03`・CLI `hybrid`）**
   - 古典 `Ed25519` と耐量子 `ML-DSA-44` の結合方式。公開鍵・秘密鍵・署名は `(ed25519_part, mldsa44_part)` の長さ付き直列化組とし、**両方の署名検証が成功した場合のみ有効**と判定する。

### 4-3. 公開鍵隠蔽アドレス（`Address`）

- 未使用アドレスの公開鍵をオンチェーンに一切露出させないため、`Address` は `1B scheme_tag || 20B pubkey_hash`（21 バイト識別キー）に `4B checksum` を付与した計 25 バイトで構成する。
- 文字列表現は接頭辞 `"dc1"` ＋ 25 バイトの小文字 16 進文字列（50 文字）＝ 固定長 **53 文字**とする。`Address::parse` は接頭辞・長さ・方式タグ有効値・4B チェックサム一致（`fixed_time_eq`）をすべて検証する。
- 送金検証時は、`TxWitness` 内の提示公開鍵と方式タグから `Address` を再導出し、トランザクションの `from` アドレスと完全一致することを署名検証の前に必須チェックする。

### 4-4. 暗号化バイナリ鍵ファイル（`WalletVault` / `.dkey`）

秘密鍵の平文保存および JSON 肥大化を禁止し、以下のバイナリ構造で保存する。

- ヘッダ（AAD 認証対象）：`Magic b"DCWL"`（4B）‖ `version: 1u16`（2B）‖ `scheme_tag: u8`（1B）‖ `raw_address: [u8; 25]`（25B）‖ `argon2_mem_kib: u32`（`16_384`）‖ `argon2_iters: u32`（`2`）‖ `argon2_parallelism: u32`（`1`）‖ `salt: [u8; 16]`（CSPRNG 乱数）
- 暗号部：`aes_nonce: [u8; 12]`（CSPRNG 乱数）‖ `ciphertext_len: u32` ‖ `Aes256Gcm` 暗号文（タグ込み、平文は直列化した `PublicKeyBytes` ＋ `SecretKeyBytes`、上記ヘッダ全体を AAD としてバインド）
- `Argon2id`（`Argon2Quota` 検証付き）でパスフレーズと `salt` から 32 バイト鍵を導出し、導出鍵および復号した秘密鍵バイト列は `Zeroizing` で保護する。

### 4-5. 欠陥解消版 RFC 6962 Merkle 木（`MerkleRoot` / `StateRoot`）

ビットコイン Merkle 木の末尾複製脆弱性（CVE-2012-2459）および葉／内部ノード偽装脆弱性を排除するため、以下の規則で算出する。

- 要素 0 件：`H_merkle([0x02])`。
- 要素 1 件以上：各要素 `x` を葉ハッシュ `H_merkle([0x00] || x)` に変換して第 0 層ベクタを作る。
- 層の要素数が 2 以上である間、`chunks(2)` イテレータで先頭から 2 個組を走査し、2 個組 `(L, R)` は `H_merkle([0x01] || L || R)` に縮約し、**末尾の 1 個余りノードは複製せずそのまま次階層ベクタの末尾へ昇格**させる。残り 1 個になったハッシュを `MerkleRoot` とする。
- **`StateRoot`**：台帳内の全口座を 21 バイト識別キー（`scheme_tag || pubkey_hash_20`）の辞書順昇順に整列し、各口座を `21B key || u64 balance_le || u64 nonce_le`（固定 37 バイト）に直列化した列に対する上記 RFC 6962 `MerkleRoot` とする。

---

## 5. トランザクション分離・台帳遷移・PoW コンセンサス（`src/tx.rs` / `src/ledger.rs` / `src/chain.rs`）

### 5-1. SegWit 型 `Transaction` / `TxWitness` 分離

1. **`CoinbaseTx`**（各ブロックの先頭 1 件のみ必須）：
   - フィールド：`chain_id: ChainId`, `height: BlockHeight`（BIP-34 相当の重複防止必須項目）, `miner: Address`, `reward: Amount`, `extra_tag: Vec<u8>`（最大 `CoinbaseTagQuota::MAX_BYTES = 64`）。
   - 対応する `TxWitness` は `TxWitness::CoinbaseEmpty` とする。
2. **`TransferTx`**（各ブロックの 2 件目以降、最大 `WireQuota::MAX_TXS_PER_BLOCK - 1` 件）：
   - フィールド：`chain_id: ChainId`, `from: Address`, `to: Address`, `amount: Amount`（`>= 1`）, `fee: Fee`（`>= Fee::MIN_RELAY_FEE`）, `nonce: AccountNonce`（送信口座の現在 `nonce` と厳密一致が必須）。
   - 対応する `TxWitness` は `TxWitness::Signed { scheme: SignatureScheme, pubkey: PublicKeyBytes, signature: SignatureBytes }`。
3. **`TxId` と `WitnessId`**：
   - `TxId` は `Transaction` 本体のみから算出し、署名表現に一切依存しない（TxID 展性の完全排除）。
   - ブロックは `tx_root`（全 `TxId` の `MerkleRoot`）と `witness_root`（全 `WitnessId` の `MerkleRoot`）の両方を `BlockHeader` にコミットする。

### 5-2. Account + Nonce 台帳と `BlockUndo`

- 各口座は `AccountState { balance: Amount, nonce: AccountNonce }` を持つ。
- `TransferTx` 適用時：`tx.nonce == sender.nonce` を検証し、`total_debit = tx.amount.checked_add(tx.fee)` が `sender.balance` 以下であることを確認して減算、`sender.nonce` を `+1` 加算し、`to` 口座（未存在時は `tx.amount >= Amount::MIN_NEW_ACCOUNT` 必須）へ加算する。
- ブロック適用時は、変更を受けた各口座の**適用前スナップショット**（変更前に未存在だった口座は `PreviousAccount::Absent`、存在していた口座は `PreviousAccount::Existed(AccountState)`）を `BlockUndo` として記録する。Reorg 巻き戻し時は `BlockUndo` を適用して変更前の台帳状態と `StateRoot` を誤差ゼロで復元する。

### 5-3. ブロックヘッダ・MTP・隙間ゼロ DAA・最重チェーン選択

- **`BlockHeader` フィールド**：
  `version: u16` (`1`), `chain_id: ChainId`, `height: BlockHeight`, `prev_hash: BlockHash`, `tx_root: MerkleRoot`, `witness_root: MerkleRoot`, `state_root: MerkleRoot`, `timestamp_ms: TimestampMs`, `difficulty_bits: DifficultyBits`, `pow_nonce: PowNonce`。
- **PoW 条件**：
  `BlockHash`（32 バイト）の先頭から連続するゼロビット数が `header.difficulty_bits`（`0..=64`）以上であること（添字を使わずバイトイテレータ＋ビットシフトで判定）。1 ブロックの仕事量は `1u128 << difficulty_bits` とし、Genesis からの総和を `CumulativeWork(u128)` とする。
- **MTP（Median-Time-Past）と未来時刻制限**：
  - `height >= 1` のブロック時刻 `timestamp_ms` は、直前最大 `MtpWindow::BLOCKS = 11` ブロックの時刻中央値 `mtp` に対して**厳密に大きい（`timestamp_ms > mtp`）**こと、かつ受信ノード現在時刻 `+ ClockDriftQuota::MAX_FUTURE_MS`（`120_000` ms ＝ 2 分）以内であることを必須とする。
  - 採掘時はスリープ待機を行わず `max(now_ms, mtp + 1)` をヘッダ時刻に採用することで、高速連続採掘でも常に MTP 単調増加条件を満たす。
- **`Mainnet` 隙間ゼロ DAA（Dynamic Difficulty Adjustment）**：
  - 調整周期 `DaaConfig::WINDOW_BLOCKS = 200`、目標ブロック間隔 `DaaConfig::TARGET_BLOCK_MS = 1_000`（1 秒／ブロック、200 ブロック目標区間 `200_000` ms）、下限 `DifficultyBits::MAINNET_MIN = 12`、上限 `DifficultyBits::MAX = 64`。
  - `height` が `1..=200` の間は `MAINNET_INITIAL`（`12`）。
  - `height > 200` で `(height - 1)` が `200` の倍数のブロックから新難易度に切り替える。計測区間は直前ブロック `end = height - 1` と、その `200` ブロック前の**親ブロック** `start = end - 200` の時刻差 `elapsed = end.timestamp_ms - start.timestamp_ms` とする（ビットコインの 1 ブロック境界漏れを解消した正確な 200 区間幅）。
  - `elapsed < TARGET_WINDOW_MS / 2`（`< 100_000` ms）なら直前難易度 `+ 1` ビット、`elapsed > TARGET_WINDOW_MS * 2`（`> 400_000` ms）なら直前難易度 `- 1` ビット（ただし `MAINNET_MIN` 以上）、それ以外は直前難易度を維持する。
- **フォーク選択と自動 Reorg**：
  - チェックポイント規則を満たす有効チェーンのうち、**① `CumulativeWork` が最大**、同値の場合は **② 先端 `BlockHash` の 32 バイト辞書順が小さい方** を唯一の正統チェーンとして選択する。
  - 別分岐が正統チェーンを上回った場合、共通祖先まで `BlockUndo` で台帳を巻き戻し、新分岐のブロックを順次検証・適用して切り替える。旧分岐にあって新分岐に含まれず、現在も有効な `TransferTx` は `Mempool` へ戻す。