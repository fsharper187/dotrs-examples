# dotrs-arc

`dotrs` と `dotrs-compression` だけで構築された、**外部クレート依存ゼロ・`#![no_std]`・`#![forbid(unsafe_code)]`・Panic-Free・非通信最小リンク**の自己完結型コマンドライン統合圧縮・解凍プログラムです。

Windows（MSVC）および Linux（Debian `glibc` / Alpine `musl`）の 3 環境で動作し、`ws2_32.dll` / `secur32.dll` / `crypt32.dll` / `ncrypt.dll` / `libssl` / `libcrypto` などの通信・TLS ライブラリを一切リンクしません。

## 対応フォーマット

| 形式 | 拡張子 / `--format` 指定 | 圧縮レベル `-l` | 主な機能 |
| :--- | :--- | :---: | :--- |
| ZIP | `.zip` / `zip` | Deflate `0..=9` / Zstd `1..=22` / Stored `0` | `-m deflate\|stored\|zstd`、`--legacy-jp`（CP932 + `0x7075` UTF-8 併記） |
| TAR | `.tar` / `tar` | 指定不可 | POSIX.1-2001 PAX（日本語長パス自動昇格） |
| TAR + GZip | `.tar.gz`, `.tgz` / `tar.gz`, `tgz` | `0..=9` | 複合拡張子自動判別・トレーラ CRC32/ISIZE 検証 |
| TAR + Zstd | `.tar.zst`, `.tzst` / `tar.zst`, `tzst` | `1..=22` | 複合拡張子自動判別・`-D` 辞書対応・XxHash64 検証 |
| 単一 GZip | `.gz` / `gz` | `0..=9` | 単一ファイル圧縮・展開・クォータ監視＋失敗時削除 |
| 単一 Zstd | `.zst` / `zst` | `1..=22` | 単一ファイル圧縮・展開・`-D` 辞書対応・クォータ監視＋失敗時削除 |

## サブコマンドと使用例

### 1. 圧縮・アーカイブ作成（`pack` / 別名 `c`）

```sh
# Deflate ZIP 作成
dotrs-arc pack archive.zip -m deflate -l 6 docs/ notes.txt

# Zstandard Method 93 ZIP 作成（旧国内アーカイバ互換の CP932 + 0x7075 UTF-8 併記）
dotrs-arc pack legacy.zip -m zstd -l 6 --legacy-jp 日本語資料/

# TAR + Zstandard 高圧縮アーカイブ作成
dotrs-arc pack backup.tar.zst -l 19 src/ README.md

# TAR + GZip アーカイブ作成
dotrs-arc pack release.tgz -l 6 dist/

# 単一ファイル圧縮（既存上書きは -f / --force が必要）
dotrs-arc pack -f report.csv.zst -l 9 report.csv
```

> **補足:** 単一ストリーム形式（`.gz`, `.zst`）にディレクトリや複数入力を渡した場合は、`.tar.gz` / `.tar.zst` の利用を案内して終了コード `2` で停止します。

### 2. 一覧表示（`list` / 別名 `l`）

ディスクへ展開せずにエントリ種別・非圧縮サイズ・圧縮方式・ファイル名と合計を表示します。

```sh
dotrs-arc list archive.zip
dotrs-arc list macos_archive.zip --nfd preserve
dotrs-arc list macos_archive.zip --nfd compose
dotrs-arc list backup.tar.zst -D sample.dict
```

### 3. 整合性検証（`verify` / 別名 `t`）

ディスクへ展開せずに全エントリの解凍ストリーム完走・チェックサム（CRC32 / Adler32 / XxHash64）・パス安全性（Zip Slip 等）・シンボリックリンク非混入を検証します。

```sh
dotrs-arc verify archive.zip
dotrs-arc verify backup.tar.zst
dotrs-arc verify with_dict.tar.zst -D sample.dict
```

### 4. 展開（`unpack` / 別名 `x`）

```sh
# 指定ディレクトリへ展開
dotrs-arc unpack backup.tar.zst -o extracted/

# 結合濁点・半濁点（NFD）正規化と文字コード明示指定
dotrs-arc unpack macos_archive.zip -o out/ --nfd auto --encoding auto

# 展開爆弾（ボム）対策クォータ上限付き展開
dotrs-arc unpack untrusted.tar.gz -o out/ --max-size 10485760 --max-files 1000 --max-ratio 100

# 単一 .gz / .zst 展開（既存ディレクトリ指定時は拡張子除去名、それ以外はファイルパス）
dotrs-arc unpack report.csv.zst -o restored_dir/
dotrs-arc unpack report.csv.zst -o restored.csv -f
```

### 5. FastCover 辞書学習（`dict-train`）

複数サンプルから RFC 8878 準拠の Zstandard フォーマット済み辞書（マジック `0xEC30A437`）を学習・生成し、`-D` オプションで `.zst` / `.tar.zst` に適用できます。

```sh
dotrs-arc dict-train -o sample.dict --max-dict-size 16384 corpus/
dotrs-arc pack item.json.zst -D sample.dict item.json
dotrs-arc verify item.json.zst -D sample.dict
dotrs-arc unpack item.json.zst -D sample.dict -o item.restored.json
```

## 終了コード

| コード | 意味 |
| :---: | :--- |
| `0` | 正常完了（`-h`/`--help`/`help`、`-V`/`--version`/`version` を含む） |
| `1` | 実行時エラー（I/O、既存上書き拒否、破損データ、チェックサム不一致、辞書不一致/未指定、Zip Slip/シンボリックリンク遮断、クォータ超過） |
| `2` | CLI 引数エラー（不明サブコマンド/オプション、引数不足、レベル範囲外、非対応オプション組み合わせ等） |

## このフォルダだけを別ディレクトリへコピーして単体ビルド・テストする手順

本フォルダはルートワークスペースに依存しない完全自己完結構成（`Cargo.toml` + `.cargo/config.toml` + `src/` + `tests/`）になっています。

1. `samples/dotrs-arc` フォルダを任意の別ディレクトリへ丸ごとコピーします（`target/` や `Cargo.lock` はコピー不要）。
2. コピー先にある `Cargo.toml` の `[dependencies]` 内にある以下 2 行の `path` を、配置先の `dotrs` / `dotrs-compression` への相対パスまたは絶対パスへ書き換えます。

   ```toml
   [dependencies]
   dotrs = { path = "<dotrs の配置パス>/crates/dotrs", default-features = false, features = ["standalone-runtime", "fs", "encoding", "process"] }
   dotrs-compression = { path = "<dotrs-compression の配置パス>/crates/dotrs-compression" }
   ```

3. コピー先ディレクトリで以下を実行すると、他ファイルを一切追加せずに単体ビルド・同梱 E2E テスト全件を実行できます。

   ```sh
   cargo build
   cargo test
   ```

> **補足:** `Cargo.toml` には `autotests = false`、`[[bin]] test = false`、`[[test]] harness = false`、`[profile.test] debug = false` を設定し、`.cargo/config.toml` に `"-D", "warnings", "-C", "panic=abort"` を同梱しているため、Stable Rust のまま `#![no_std]` 環境で警告ゼロの `cargo test` が動作します。
