# dotrs-coin 技術仕様書 02: バイナリストレージ 3 方式・TCP P2P・CLI・E2E 検証仕様

## 1. 決定論的バイナリ直列化と防御クォータ（`src/codec.rs` / `src/domain.rs`）

PQC 鍵・署名の JSON テキスト化による容量肥大化を排除するため、ストレージ保存および TCP P2P / RPC 通信のすべてをコンパクトな独自生バイナリ形式に統一する。

- **エンディアンと可変長表現**：
  - すべての整数（`u16`, `u32`, `u64`, `u128`）はリトルエンディアン固定長バイト列で直列化する。
  - 可変長バイト列・UTF-8 文字列・配列要素数は `u32` 要素長プレフィックス＋本体バイト列とする。復号時は**メモリ確保（`Vec::with_capacity`）を行う前に必ず呼び出し側指定の上限クォータと比較**し、超過時は即座に `CoinError::QuotaExceeded` を返す。
- **`WireQuota` 定数**：
  - `MAX_PUBKEY_BYTES = 4_096`
  - `MAX_SIGNATURE_BYTES = 24_576`（`SLH-DSA-SHA2-128f` 署名およびハイブリッド署名を安全に収容）
  - `MAX_TX_WITNESS_BYTES = 32_768`（32 KiB）
  - `MAX_TXS_PER_BLOCK = 64`
  - `MAX_BLOCK_BYTES = 2_097_152`（2 MiB）
  - `MAX_BLOCKS_PER_BATCH = 4`
  - `MAX_FRAME_BYTES = 8_388_608`（8 MiB）
  - `MAX_MEMPOOL_TXS = 512`
  - `MAX_PEERS = 16`

---

## 2. バイナリストレージ 3 方式とチェーン配布バンドル（`src/storage.rs`）

`StorageMode` により以下の 3 方式を切り替え可能とする。ファイル更新を伴う方式では一時ファイル（`*.tmp`）へ全バイト書き出し・フラッシュ後にリネーム置換を行うことで、中断時の半端書き込みを防ぐ。

### 2-1. `StorageMode::InMemory`（`--storage memory`・既定）

- ディスク I/O を一切行わず、全ブロック・`BlockUndo`・`Ledger` をメモリ上のみで保持する（`--data-dir` 不要）。

### 2-2. `StorageMode::HybridLog`（`--storage hybrid --data-dir <DIR>`）

ビットコイン（`blk*.dat` + `rev*.dat` + `AssumeUTXO`）および現代 L1 クライアントの設計を統合した追記ログ＋最新状態スナップショット方式。

1. **`blocks.log`（追記専用バイナリジャーナル）**：
   - 先頭ヘッダ：`Magic b"DCBL"`（4B）‖ `version: 1u16`（2B）‖ `chain_id: u32`（4B）。
   - レコード構造：`record_tag: u8`（`0x01`: ブロック＋`BlockUndo` 追加、`0x02`: アクティブ先端ハッシュ変更）‖ `payload_len: u32` ‖ `payload_bytes` ‖ `record_digest: [u8; 32]`（ドメイン分離 `Sha3_256`）。
2. **`state.snap`（最新台帳インデックス・スナップショット）**：
   - `Magic b"DCST"`（4B）‖ `version: 1u16`（2B）‖ `chain_id: u32`（4B）‖ `tip_hash: [u8; 32]` ‖ `tip_height: u64` ‖ `cumulative_work: u128` ‖ 直列化済み全 `Ledger` 口座列 ‖ `snapshot_digest: [u8; 32]`（先頭からの `Sha3_256`）。
3. **起動時復元と破損検知**：
   - `blocks.log` の全レコードと `state.snap` の末尾ダイジェストを定数時間比較（`fixed_time_eq`）で検証し、さらに復元した `Ledger` の `StateRoot` が先端ブロックヘッダの `state_root` と一致することを確認する。1 バイトでも改ざん・破損があれば `CoinError::StorageCorrupted` で安全にエラー終了する。

### 2-3. `StorageMode::MemorySnapshot`（`--storage snapshot --data-dir <DIR>`）

稼働中はインメモリで高速動作し、インメモリ世界状態をそのまま 1:1 対応の単一フラットバイナリイメージとして一括ダンプ・一括ロードする方式。

- 保存ファイル：`world.snap`
- 構造：`Magic b"DCWS"`（4B）‖ `version: 1u16`（2B）‖ `chain_id: u32`（4B）‖ インメモリ全ブロック辞書・`BlockUndo` 辞書・アクティブチェーンハッシュ列・先端統計・全 `Ledger` 口座列 ‖ `world_digest: [u8; 32]`（先頭からの `Sha3_256`）。
- ブロック確定（採掘・同期・Reorg）時および `stop` / `ShutdownSignal` 終了時に `world.snap.tmp` 経由でアトミック保存し、次回起動時に一括ロード＋`world_digest` および `state_root` 検証で即座に完全復元する。

### 2-4. 検証付きチェーン配布バンドル（`export-chain` / `import-chain`）

創設者が事前採掘したチェーンやバックアップを単一ファイルで配布・移行するための可搬バイナリ形式。

- 構造：`Magic b"DCCB"`（4B）‖ `version: 1u16`（2B）‖ `chain_id: u32`（4B）‖ `block_count: u64` ‖ `Height 0` から `Tip` までの昇順 `Block` 列 ‖ `bundle_digest: [u8; 32]`。
- `import-chain` 実行時はファイル末尾ダイジェストを検証した上で、Genesis 一致確認と全ブロックの完全コンセンサス検証（PoW・署名・MTP・DAA・`state_root`・チェックポイント）を通して取り込む（無検証の信頼インポートは行わない）。

---

## 3. TCP P2P ゴシップ＆ローカル RPC プロトコル（`src/wire.rs` / `src/node/`）

### 3-1. バイナリ TCP フレーム形式とタイムアウト分離

単一の待受ポート（`TcpListener`）上で P2P ピア通信とローカル CLI 管理 RPC を共通フレーミングで処理する。

- フレームヘッダ（固定 11 バイト）：
  `Magic b"DCMG"`（4B）‖ `version: 1u16`（2B）‖ `message_tag: u8`（1B）‖ `payload_len: u32`（4B、`<= WireQuota::MAX_FRAME_BYTES`）。
- 各接続は要求フレーム 1 件を受信して応答フレーム 1 件を返送するリクエスト／レスポンス方式とし、**状態ミューテックスを保持したまま外部ピアへの発信 TCP 通信および PoW 探索を行わない**（ピア一覧や送出ブロック・候補ブロックをクローンしてロック解放後に実行する）ことで、相互同時通信時のデッドロックおよび採掘中の `status` 照会ブロックを構造的に排除する。
- **用途別タイムアウト区分（`SocketTimeoutProfile`）**：
  - `P2p`（`Hello` / `HelloAck` / `GetBlocks` / `Blocks` / `PushTx` / `PushBlock` / `P2pAck` およびサーバー着信時の初期ヘッダ待機）：接続・読み取り・書き込みすべて `15` 秒の防御タイムアウトを維持。
  - `ShortRpc`（`RpcGetStatus` / `RpcGetAccountNonce` / `RpcSubmitTx` / `RpcShutdown` / `RpcError`）：読み取り・書き込み `60` 秒。
  - `LongRpc`（`RpcMine` / `RpcGetChain` / `RpcAddPeer` / `RpcExportChain` / `RpcImportChain`）：クライアント・サーバー双方とも読み取りタイムアウト無制限（`None`）・書き込みタイムアウト `3,600` 秒。サーバー側は 11 バイトヘッダの `message_tag` 検証直後にソケットタイムアウトを昇格させる。

### 3-2. メッセージ種別一覧

- **P2P ピア間メッセージ**：
  - `Hello` / `HelloAck`：`chain_id`, 送信側待受 `Option<SocketAddr>`, `tip_height`, `tip_hash`, `cumulative_work` を交換し、`chain_id` 一致時のみ `PeerSet` へ登録。相手側の `cumulative_work` が大きければ（同値なら `tip_hash` 辞書順が小さければ）不足ブロックのバッチ同期を開始する。
  - `GetBlocks { start_height, max_count }` / `Blocks { blocks }`：指定高から最大 `MAX_BLOCKS_PER_BATCH`（`4`）件ずつブロック列を返送する。
  - `PushTx { tx, witness }` / `Ack`：検証通過した新規 `TransferTx` を `Mempool` へ追加し、初見の `TxId` のみ接続ピアへ転送する（既知 `TxId` は再転送せずループを防止）。
  - `PushBlock { sender_listen: Option<SocketAddr>, block }` / `Ack`：新規採掘ブロックを通知。親ハッシュが未知（分断後の飛び越しブロック等）の場合は送信元ピアに対して共通祖先探索付きの `GetBlocks` バッチ同期を実行し、累積ワーク比較と自動 Reorg を行う。
- **ローカル CLI 管理 RPC メッセージ**：
  - `RpcGetStatus { address: Option<Address> }` → ノード統計・`tip_hash`・`state_root`・対象口座の `balance` / `nonce`
  - `RpcGetAccountNonce { address: Address }` → `send` コマンドの自動 Nonce 取得用
  - `RpcSubmitTx { tx, witness }` → 検証・`Mempool` 登録・ピアへのゴシップ配信
  - `RpcMine { miner: Address, blocks: u32 }` → `AsyncMutex` で採掘要求同士を直列化した上で、1 ブロックごとに状態ロック解放下で候補ブロック構築・キャンセル監視付き PoW 探索・先端一致確認・ストレージ保存・ピアへの `PushBlock` 配信・`ShutdownSignal` 確認・タスク譲歩を反復実行し、採掘中も別クライアントからの `status` 等へ即応答する
  - `RpcGetChain` → `Height 0..=Tip` のブロック要約一覧
  - `RpcAddPeer { peer_addr: SocketAddr }` → 指定ピアへの `Hello` 接続・双方向ピア登録・チェーン同期の即時実行
  - `RpcExportChain` / `RpcImportChain { blocks }` → アクティブチェーンのエクスポート／検証付きインポート
  - `RpcShutdown` → ストレージを確実にフラッシュしてノード待受ループを正常終了

---

## 4. CLI サブコマンド仕様と創設者事前採掘フロー（`src/cli.rs` / `src/main.rs` / `src/demo.rs`）

### 4-1. サブコマンド一覧

1. **ヘルプ表示**
   - `dotrs-coin --help`（または `-h` / `help`）：全サブコマンドとオプション一覧を表示し終了コード `0` で終了。
2. **暗号化ウォレット生成（`keygen`）**
   - `dotrs-coin keygen --out <FILE> --passphrase <PASS> [--scheme <mldsa44|slhdsa128f|hybrid>]`
   - 出力：`scheme=<...>`, `address=dc1...`, `wallet=<FILE>`
3. **P2P ノード起動（`node`）**
   - `dotrs-coin node --listen <IP:PORT> [--network <mainnet|devnet>] [--chain-id <N>] [--difficulty <0..32>] [--storage <memory|hybrid|snapshot>] [--data-dir <DIR>] [--peer <IP:PORT>...] [--checkpoint <HEIGHT:HASH_HEX>...]`
   - ソケット待受完了直後に `listening=<IP:PORT>`, `network=<...>`, `chain_id=<...>`, `height=<...>`, `tip=<HEX>` を標準出力へ出力・フラッシュする（`127.0.0.1:0` 指定時は OS が割り当てた実ポート番号を出力）。`ShutdownSignal`（Ctrl+C 等）または `stop` RPC で安全にフラッシュ終了する。
4. **PoW 採掘（`mine`）**
   - `dotrs-coin mine --rpc <IP:PORT> --miner <ADDRESS> [--blocks <1..10000>]`（既定 `1`）
   - 出力：`mined=<N>`, `height=<H>`, `tip=<HEX>`, `state_root=<HEX>`, `miner_balance=<ATOMIC>`
5. **耐量子署名送金（`send`）**
   - `dotrs-coin send --rpc <IP:PORT> --wallet <FILE> --passphrase <PASS> --to <ADDRESS> --amount <ATOMIC> [--fee <ATOMIC>] [--nonce <N>]`（`--fee` 省略時は `Fee::MIN_RELAY_FEE`、`--nonce` 省略時はノードから現在 Nonce を照会）
   - クライアント側で `.dkey` を復号・署名して `RpcSubmitTx` を送信（秘密鍵は一切ネットワークへ送出しない）。
   - 出力：`txid=<HEX>`, `wtxid=<HEX>`, `from=<ADDR>`, `to=<ADDR>`, `amount=<ATOMIC>`, `fee=<ATOMIC>`, `nonce=<N>`
6. **状態・残高照会（`status`）**
   - `dotrs-coin status --rpc <IP:PORT> [--address <ADDRESS>]`
   - 出力：`network=<...>`, `chain_id=<N>`, `height=<H>`, `tip=<HEX>`, `state_root=<HEX>`, `difficulty=<BITS>`, `work=<U128>`, `mempool=<N>`, `peers=<N>`（`--address` 指定時は加えて `address=<ADDR>`, `balance=<ATOMIC>`, `balance_coin=<INT.FRAC8>`, `nonce=<N>`）
7. **チェーン一覧（`chain`）**
   - `dotrs-coin chain --rpc <IP:PORT>`
   - `Height 0` から `Tip` まで 1 行 1 ブロックで `block height=<H> hash=<HEX> prev=<HEX> txs=<N> diff=<B> ts=<MS> state_root=<HEX>` を出力。
8. **ピア動的追加・再接続（`add-peer`）**
   - `dotrs-coin add-peer --rpc <IP:PORT> --peer <IP:PORT>`
   - 出力：`peer_added=<IP:PORT>`, `height=<H>`, `tip=<HEX>`
9. **チェーン配布エクスポート／インポート（`export-chain` / `import-chain`）**
   - `dotrs-coin export-chain --rpc <IP:PORT> --out <FILE>` → `exported_blocks=<N>`, `tip=<HEX>`, `file=<FILE>`
   - `dotrs-coin import-chain --rpc <IP:PORT> --in <FILE>` → `imported_height=<H>`, `tip=<HEX>`, `state_root=<HEX>`
10. **ノード安全停止（`stop`）**
    - `dotrs-coin stop --rpc <IP:PORT>` → `stopped=true`
11. **一発統合実演（`demo`）**
    - `dotrs-coin demo [--difficulty <0..16>]`（既定 `6`）
    - ローカル空きポート（`127.0.0.1:0`）上に `Devnet` 3 ノードを起動し、① 3 方式（`MlDsa44` / `HybridEd25519MlDsa44` / `SlhDsaSha2_128f`）のウォレット生成、② 初期採掘とブロック伝播、③ 3 方式すべての署名送金と残高反映、④ 独立した第 3 ノードでの長鎖採掘（意図的フォーク）と `add-peer` 接続による自動 Reorg 収束までを一気通貫で実行し、全 3 ノードの最終 `height`・`tip`・`state_root` 一致（`converged=true`）を出力して全ノードをクリーン停止する。

### 4-2. 創設者の公開前マイニング＆チェックポイント固定運用手順（`README.md` にも記載）

1. オフライン環境で長期保管用ハッシュ署名ウォレットを作成：`dotrs-coin keygen --scheme slhdsa128f --out founder.dkey --passphrase "<STRONG_PASS>"`（出力された `dc1...` アドレスのみを控え、`founder.dkey` はオフライン厳重保管）。
2. リリースビルドで `Mainnet` ノードを起動：`dotrs-coin node --listen 127.0.0.1:9735 --storage hybrid --data-dir ./mainnet-seed`
3. 目標枚数まで実 PoW 採掘（例：2,000 ブロック＝1,000,000 COIN）：`dotrs-coin mine --rpc 127.0.0.1:9735 --miner <FOUNDER_DC1_ADDR> --blocks 2000`
4. `status` で確認した `(height, tip)` を `src/domain/mod.rs` の `MAINNET_CHECKPOINTS`（および公開シードアドレスがあれば `DEFAULT_MAINNET_SEEDS`）へ追記し、必要に応じて `export-chain` で配布用バンドルも出力した上で公開シードノードを稼働・公開する。

---

## 5. 同梱 E2E テスト仕様（`tests/main.rs`）

`harness = false`・`#![no_std]`・`#![no_main]`・`#![forbid(unsafe_code)]` で実装し、3 段バイナリパス解決（`DOTRS_COIN_BIN` → `CARGO_BIN_EXE_dotrs-coin` → `current_exe()` 相対探索）と `TempDirectory` を用いて実サブプロセス間で以下の全 8 シナリオを検証する。テスト終了時は起動した全ノードプロセスを確実に停止（Drop ガード併用）すること。

1. **CLI ヘルプと異常系防御**：`--help` の正常終了（コード `0`）、未知引数・不正アドレスチェックサム・`Mainnet` での `--difficulty` 指定拒否・誤パスフレーズでの `.dkey` 復号拒否がすべて非 `0` で安全に終了すること。
2. **耐量子 3 方式の暗号化バイナリ鍵生成**：`mldsa44` / `slhdsa128f` / `hybrid` の 3 ウォレットを `keygen` で生成し、`dc1` 固定 53 文字アドレス形式、`DCWL` バイナリマジック確認、誤パスフレーズでの送金失敗を確認すること。
3. **複数 TCP ノード同期と耐量子 3 方式相互送金**：`127.0.0.1:0` で Node A / Node B を起動・接続し、Node A 採掘 → Node B への即時ブロック伝播 → `MlDsa44` から `Hybrid`、`Hybrid` から `SlhDsaSha2_128f`、`SlhDsaSha2_128f` から `MlDsa44` への 3 方式すべての署名送金と採掘確定を通し、両ノードの `tip`・`state_root`・各口座 `balance` / `nonce` が完全一致すること。
4. **二重支払い・残高不足・ダスト違反の拒否**：使用済み `--nonce` の再送（リプレイ）、残高超過送金、最低手数料未満または新規口座最低受取額未満の送金がいずれも拒否され、台帳が汚染されないこと。
5. **ネットワーク分断フォークと `BlockUndo` 自動 Reorg**：独立起動した Node A（1 ブロック採掘＋送金確定）と Node B（別受取人へ 3 ブロック採掘）を後から `add-peer` で接続し、Node A が `BlockUndo` で旧チェーンを巻き戻して Node B の最重チェーンへ自動 Reorg し、両ノードの `height`・`tip`・`state_root`・口座残高が完全一致すること。
6. **`HybridLog` と `MemorySnapshot` の永続化復元および改ざん検知**：
   - `--storage hybrid` と `--storage snapshot` のそれぞれで採掘・送金後に `stop` で停止し、同一 `--data-dir` で再起動した際に `height`・`tip`・`state_root`・口座残高／Nonce が完全復元されること。
   - 保存ファイル（`state.snap` または `world.snap`）の末尾バイトを反転させた状態で再起動すると、`Sha3_256` 完全性検査により非 `0` エラーで安全に拒否されること。
7. **`Mainnet` 実 PoW・チェックポイント保護・`export-chain` / `import-chain`**：既定 `Mainnet`（`DifficultyBits::MAINNET_INITIAL = 12`）で実 PoW 採掘（2〜3 ブロック）を行い、`export-chain` で出力した `DCCB` バンドルを新規 `Mainnet` ノードへ `import-chain` して完全同期できること、および不一致 `--checkpoint` を指定したノードが該当ブロックを拒否すること。
8. **`demo` サブコマンド一発完走**：`dotrs-coin demo --difficulty 4` が終了コード `0` で完走し、出力に `converged=true` が含まれること。