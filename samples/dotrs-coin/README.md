# dotrs-coin

`dotrs` v1.3（`standalone-runtime`, `fs`, `process`, `crypto`, `pqc`, `net` / **TLS・OS 暗号非リンク**）単一依存のみで構築された、**外部クレート依存ゼロ・`#![no_std]`・`#![forbid(unsafe_code)]`・完全 Panic-Free** の耐量子ネイティブ P2P ミニブロックチェーン実装です。

Windows（MSVC）および Linux（Debian `glibc` / Alpine `musl`）の 3 環境で動作し、Linux では禁止 6 ライブラリ（`ws2_32` / `secur32` / `crypt32` / `ncrypt` / `libssl` / `libcrypto`）すべて非リンク、Windows では TCP ソケット用の `ws2_32.dll` のみをリンクして TLS・OS 暗号ライブラリを一切リンクしません。

## 耐量子ネイティブ設計概要

| 項目 | 仕様 |
| :--- | :--- |
| **耐量子 3 署名方式** | NIST FIPS 204 `ML-DSA-44`（既定・日常送金）、NIST FIPS 205 `SLH-DSA-SHA2-128f`（長期保管／創設者コールド金庫）、`Ed25519 + ML-DSA-44` ハイブリッド署名（双方の検証成功が必須） |
| **用途別ドメイン分離ハッシュ** | `Sha3_256`（長さ伸長攻撃耐性）＋用途別 ASCII タグ前置の 1 回計算 |
| **公開鍵隠蔽アドレス (`dc1`)** | `1B scheme_tag \|\| 20B pubkey_hash \|\| 4B checksum`（固定 53 文字の `"dc1"` + 小文字 16 進、定数時間チェックサム検証） |
| **SegWit 型 Tx / Witness 分離** | `TxId` は Witness 非依存（展性排除）、`tx_root` と `witness_root` の双方をブロックヘッダにコミット |
| **RFC 6962 Merkle 木** | 葉 `[0x00]` / 枝 `[0x01]` / 空 `[0x02]` ドメイン分離、末尾単独ノードの複製禁止（CVE-2012-2459 解消） |
| **Account + Nonce + `StateRoot`** | 21B 口座キー昇順正規化台帳、単調増加 `AccountNonce`（削除なし）、`BlockUndo` による厳密巻き戻し Reorg |
| **トークノミクス** | 総発行上限 `21,000,000 COIN`（小数 8 桁整数 `u64`）、初期報酬 `500 COIN`、半減期 `21,000` ブロック（Genesis 報酬 `0`）、最低手数料 `1,000 atomic`、新規口座最低額 `100,000 atomic` |
| **現代版コンセンサス** | MTP（直近 11 ブロック中央値＋未来 2 分制限）、`Mainnet` 隙間ゼロ DAA（200 ブロック周期・目標 1 秒間隔・下限難易度 12 ビット）、累積ワーク比較、`MAINNET_CHECKPOINTS` 保護 |

## 公式 Mainnet パラメータ

| 項目 | 確定値 |
| :--- | :--- |
| **Network / `ChainId`** | `mainnet`（既定） / `1`（固定） |
| **Genesis Hash (`height=0`)** | `0008b9294e0f770dfb2325e8c220fe46c22be57bcdb74fbf4875dfa58b01a7f5` |
| **Founder Checkpoint (`height=2602`)** | `0000301d18d76e3ba5c3070f08f309ea3c06b1c5d49875fb9763c2eef181ce2a` |

## バイナリストレージ 3 方式と暗号化ウォレット

- **ストレージ 3 方式（`--storage`）**
  - `memory`（既定）: インメモリのみ（ディスク I/O なし）
  - `hybrid`: 追記バイナリジャーナル `blocks.log`（`DCBL` + レコード単位 `Sha3_256`）＋ アトミック最新スナップショット `state.snap`（`DCST` + `Sha3_256`）
  - `snapshot`: 単一フラットバイナリイメージ `world.snap`（`DCWS` + `Sha3_256`）
  - 起動時に全ダイジェストを定数時間比較で検証し、さらに復元 `Ledger` の `StateRoot` と先端ブロックの一致を検査します。
- **暗号化ウォレット（`.dkey` / `DCWL`）**
  - `Argon2id`（`Argon2Quota` 事前検証付き、`m=16384 KiB, t=2, p=1`）＋ `Aes256Gcm`（ヘッダ全体を AAD バインド）＋ `Zeroizing` 自動メモリゼロ化で秘密鍵を保護します。

## 仕様書

- [技術仕様書 01: 耐量子暗号・トークノミクス・現代版コンセンサス](./spec/01-crypto-and-consensus.md)
- [技術仕様書 02: バイナリストレージ 3 方式・TCP P2P・CLI・E2E 検証仕様](./spec/02-storage-p2p-and-cli.md)

## 操作コマンド例

### Mainnet クイックスタート（同梱 `mainnet-bootstrap.dccb` のインポート）

リポジトリおよび GitHub Releases 配布アーカイブに同梱されている `mainnet-bootstrap.dccb` をインポートすると、公式 `Mainnet` の創設チェックポイント（`height=2602`）まで全コンセンサス検証付きで即座に同期できます。

```sh
# 1. Mainnet ノードを起動（既定で network=mainnet, chain_id=1）
dotrs-coin node --listen 127.0.0.1:9735 --storage hybrid --data-dir ./mainnet-data

# 2. 創設チェックポイント (height=2602) までの検証付きチェーンバンドルを取り込み
dotrs-coin import-chain --rpc 127.0.0.1:9735 --in ./mainnet-bootstrap.dccb

# 3. 同期状態の確認（height=2602, tip=0000301d... になれば準備完了）
dotrs-coin status --rpc 127.0.0.1:9735
```

### 1. 一発統合実演（`demo`）

```sh
dotrs-coin demo --difficulty 4
```

ローカル `127.0.0.1:0` 上で 3 ノードを起動し、耐量子 3 方式ウォレット生成・採掘伝播・3 方式相互送金・分断フォーク・`add-peer` 自動 Reorg 収束（`converged=true`）までを一気通貫で実演します。

### 2. 実ノード P2P 運用例（`Devnet`）

```sh
# 1. 耐量子 3 方式ウォレット生成
dotrs-coin keygen --scheme mldsa44 --out alice.dkey --passphrase "strong-pass"
dotrs-coin keygen --scheme hybrid --out bob.dkey --passphrase "strong-pass"
dotrs-coin keygen --scheme slhdsa128f --out cold.dkey --passphrase "strong-pass"

# 2. 2 ノード起動（表示された listening=IP:PORT を利用）
dotrs-coin node --listen 127.0.0.1:19735 --network devnet --difficulty 4 --storage hybrid --data-dir ./node-a
dotrs-coin node --listen 127.0.0.1:19736 --network devnet --difficulty 4 --storage snapshot --data-dir ./node-b

# 3. ピア接続・採掘・送金・状態照会・停止
dotrs-coin add-peer --rpc 127.0.0.1:19735 --peer 127.0.0.1:19736
dotrs-coin mine --rpc 127.0.0.1:19735 --miner <ALICE_DC1_ADDR> --blocks 2
dotrs-coin send --rpc 127.0.0.1:19735 --wallet alice.dkey --passphrase "strong-pass" --to <BOB_DC1_ADDR> --amount 10000000000
dotrs-coin mine --rpc 127.0.0.1:19735 --miner <ALICE_DC1_ADDR>
dotrs-coin status --rpc 127.0.0.1:19736 --address <BOB_DC1_ADDR>
dotrs-coin chain --rpc 127.0.0.1:19736
dotrs-coin stop --rpc 127.0.0.1:19735
dotrs-coin stop --rpc 127.0.0.1:19736
```

### 3. 創設者の公開前マイニング＆`MAINNET_CHECKPOINTS` 固定手順

1. オフライン環境で長期保管用ハッシュ署名ウォレットを作成：
   ```sh
   dotrs-coin keygen --scheme slhdsa128f --out founder.dkey --passphrase "<STRONG_PASS>"
   ```
   出力された `dc1...` アドレスのみを控え、`founder.dkey` はオフラインで厳重保管します。
2. リリースビルドで `Mainnet` ノードを起動：
   ```sh
   dotrs-coin node --listen 127.0.0.1:9735 --storage hybrid --data-dir ./mainnet-seed
   ```
3. 目標枚数まで実 PoW 採掘（例：`2,000` ブロック＝`1,000,000 COIN`）：
   ```sh
   dotrs-coin mine --rpc 127.0.0.1:9735 --miner <FOUNDER_DC1_ADDR> --blocks 2000
   ```
4. `status` で確認した `(height, tip)` を `src/domain/mod.rs` の `MAINNET_CHECKPOINTS`（および公開シードアドレスがあれば `DEFAULT_MAINNET_SEEDS`）へ追記し、必要に応じて `export-chain` で配布用 `DCCB` バンドルを出力した上で公開シードノードを稼働・公開します。

## このフォルダだけを別ディレクトリへコピーして単体ビルド・テストする手順

本フォルダはルートワークスペースに依存しない完全自己完結構成（`Cargo.toml` + `.cargo/config.toml` + `spec/` + `src/` + `tests/`）になっています。

1. `samples/dotrs-coin` フォルダを任意の別ディレクトリへ丸ごとコピーします（`target/` や `Cargo.lock` はコピー不要）。
2. コピー先の `Cargo.toml` の `[dependencies]` 内 1 行の `path` を、配置先の `dotrs` への相対パスまたは絶対パスへ書き換えます。

   ```toml
   [dependencies]
   dotrs = { path = "<dotrs の配置パス>/crates/dotrs", default-features = false, features = ["standalone-runtime", "fs", "process", "crypto", "pqc", "net"] }
   ```

3. コピー先ディレクトリで以下を実行すると、他ファイルを一切追加せずに単体ビルド・同梱 E2E テスト全 8 シナリオを実行できます。

   ```sh
   cargo build
   cargo test
   ```

## ライセンスと権利帰属方針

本サンプルのソースコードおよびドキュメントは [MIT License](../../LICENSE) の下で公開しています。

本プロジェクトは開発者自身の用途および `dotrs` エコシステムの実証のために構築しているサンプル集であり、サプライチェーン安全性の維持および著作権の単一性（オーナー単独での完全な権利保持、ならびに将来の商用ライセンス提供・権利帰属に関する契約柔軟性）を確保するため、**外部からの Pull Request（コードおよび文書の提供）は受け付けておりません**。

## 免責事項・商標について

- 本プロジェクトは個人の独立した研究開発プロジェクトであり、Microsoft Corporation とは一切関係ありません（提携、承認、後援、支援等を受けたものではありません）。記載されている `.NET`、`C#`、`Windows` 等の名称は、米国 Microsoft Corporation の米国およびその他の国における登録商標または商標です。
- 本プロジェクトは Google LLC とも提携・承認等の関係にはありません。記載されている `Gemini` および関連ツール名称は Google LLC の商標です。
