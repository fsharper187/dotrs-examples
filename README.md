# dotrs-examples

[`dotrs`](https://github.com/fsharper187/dotrs) v1.3（外部クレート依存ゼロ・`#![no_std]` + `alloc` の Rust 独自標準ライブラリ）を用いた、実用サンプルアプリケーション集リポジトリです。

## 設計方針：「1 サンプル ＝ 1 自己完結フォルダ」

閲覧しやすさ・フォルダ単位での再利用性・および将来追加されるサンプル間での Cargo Feature 混線（Feature Unification）防止のため、ルートに単一の Cargo `[workspace]` を配置せず、**各 `samples/<name>/` を完全に独立した自己完結クレート**として管理しています。

- **外部クレート依存ゼロ ＆ `#![no_std]`：** `core` / `alloc` およびローカルの `dotrs` 単一依存のみで構築。
- **`#![forbid(unsafe_code)]`・OS 条件分岐ゼロ・完全 Panic-Free：** サンプル本体・同梱 E2E テスト・計測ランナーの全クレートで遵守。
- **OS リンク最小化監査：** 各サンプルの実行バイナリ本体に不要な通信・TLS ライブラリ（`ws2_32.dll`, `secur32.dll`, `crypt32.dll`, `ncrypt.dll`, `libssl`, `libcrypto`）がリンクされていないことを 3 環境すべてで機械検証。
- **フォルダ単体コピー可能：** 段階分割サンプル（`dotrs-fc-step1` / `dotrs-fc-step2`）を除く各完成サンプルは、`samples/<name>/` だけを別ディレクトリへコピーし、`Cargo.toml` のローカル `path` を調整するだけでそのまま単体ビルド・`cargo test` が通ります。

## 収録サンプル一覧

| サンプル | フォルダ | 概要 |
| :--- | :--- | :--- |
| **`dotrs-arc`** | [`samples/dotrs-arc`](./samples/dotrs-arc/README.md) | 自己完結型 CLI 統合圧縮・解凍ツール（`.zip` [Stored/Deflate/Zstd・`--legacy-jp`] / `.tar` / `.tar.gz` / `.tar.zst` / `.gz` / `.zst`・NFD 3 モード・FastCover 辞書学習・Zip Slip / クォータ防御・同梱 E2E テスト） |
| **`dotrs-snake`** | [`samples/dotrs-snake`](./samples/dotrs-snake/README.md) | 仕様駆動＋DDD 値オブジェクト設計のターミナル スネークゲーム（非通信最小構成・ANSI/ASCII 描画・決定論的ヘッドレス実行・同梱 E2E テスト） |
| **`dotrs-tetris`** | [`samples/dotrs-tetris`](./samples/dotrs-tetris/README.md) | 仕様駆動＋DDD 値オブジェクト設計のモダン・テトリス（非通信最小構成・7-Bag・SRS 壁蹴り・T-Spin・Marathon/Sprint・同梱 E2E テスト） |
| **`dotrs-coin`** | [`samples/dotrs-coin`](./samples/dotrs-coin/README.md) | 耐量子ネイティブ P2P ミニブロックチェーン（`ML-DSA-44` / `SLH-DSA-SHA2-128f` / ハイブリッド署名・3 バイナリストレージ・創設チェックポイント `mainnet-bootstrap.dccb` 同梱） |
| **`dotrs-fc-cui`** | [`samples/dotrs-fc-cui`](./samples/dotrs-fc-cui/README.md) | 単一自己完結型 256×240 フル解像度 CUI ファミリーコンピュータ（NES）エミュレータ（Ricoh RP2A03 全 256 命令・RP2C02 ドット同期 PPU・RP2A03 5ch APU＆RIFF WAV 録音・主要 5 マッパー［NROM / MMC1 / UxROM / CNROM / MMC3］・`.sav` / `.state` 永続化・同梱 E2E テスト） |
| **`dotrs-text-sample`** | [`samples/dotrs-text-sample`](./samples/dotrs-text-sample/README.md) | 自己完結型テキスト・構造化データ処理 CLI（TOML / YAML / JSON・NDJSON / XML / CSV / KeyValue の 6 形式相互変換・無損失編集・2 軸独立改行制御・13 種文字コード変換・XXE 遮断付き XPath・線形時間 PikeVM 正規表現・同梱 E2E テスト） |

> **補足（段階実装サンプルについて）：** リポジトリにはファミリーコンピュータ（NES）エミュレータの段階実装サンプル（[`samples/dotrs-fc-core`](./samples/dotrs-fc-core/README.md)・[`samples/dotrs-fc-step1`](./samples/dotrs-fc-step1/README.md)・[`samples/dotrs-fc-step2`](./samples/dotrs-fc-step2/README.md)）も収録しており、`cargo test-all` の検証対象に含まれています。GitHub Releases のバイナリ配布対象は、完成版の `dotrs-fc-cui` を含む上記 6 サンプルです。

## ビルド済み実行ファイルのダウンロード（GitHub Releases）

Rust 環境が手元になくても、[GitHub Releases](https://github.com/fsharper187/dotrs-examples/releases) からサンプル × OS 別の配布アーカイブをダウンロードしてそのまま実行できます。

- **Windows (`x86_64-pc-windows-msvc`):** `<sample>-<tag>-x86_64-pc-windows-msvc.zip`
- **Linux glibc (`x86_64-unknown-linux-gnu`):** `<sample>-<tag>-x86_64-unknown-linux-gnu.tar.gz`
- **Linux musl (`x86_64-unknown-linux-musl`):** `<sample>-<tag>-x86_64-unknown-linux-musl.tar.gz`
- **`dotrs-coin` ブートストラップデータ:** `mainnet-bootstrap.dccb`（`dotrs-coin` の各アーカイブ内に同梱されているほか、リポジトリ内の [`samples/dotrs-coin/mainnet-bootstrap.dccb`](./samples/dotrs-coin/mainnet-bootstrap.dccb) および Releases 単体アセットからも取得できます）
- **整合性検証:** `SHA256SUMS.txt` を用いて全配布ファイルの SHA-256 ハッシュを検証できます。

## ビルド・テスト・監査の実行方法

### ルートから全 3 環境を一括検証（推奨）

Windows (MSVC) および WSL2 上の 2 種類の Linux 環境（`dotrs-debian` [glibc] / `dotrs-alpine` [musl]）の計 3 環境で、サンプル本体ビルド秒数・同梱 E2E テストビルド秒数・テスト実行秒数・ネイティブリンク監査を一括実行します。

```sh
cargo test-all
```

### リリース配布用アーカイブ一括生成（GitHub Releases 用）

Windows ホスト上から配布対象の全 6 サンプル（NES は `dotrs-fc-cui` のみ）× 全 3 環境の `--release` ビルド・禁止ネイティブライブラリ非リンク監査・OS 別アーカイブ（`.zip` / `.tar.gz`）・`mainnet-bootstrap.dccb`・`SHA256SUMS.txt` を `target/release-dist/<TAG>/` へ一括生成します。

```sh
cargo package-release --tag v0.2.0
```

### 個別サンプルを単体でビルド・テスト

```sh
cd samples/dotrs-arc
cargo build
cargo test
```

### フォルダ単位コピーによる再利用手順

1. 利用したい `samples/<name>/` フォルダ（`target/` を除く）を別ディレクトリへ丸ごとコピーします。
2. コピー先 `Cargo.toml` の `[dependencies]` に記載されたローカル `path`（`dotrs`）を配置先に合わせて書き換えます。
3. コピー先で `cargo build` および `cargo test` を実行します。

詳細は各サンプルの `README.md` を参照してください。

## 関連リポジトリ

- 標準ライブラリ本体：[`dotrs`](https://github.com/fsharper187/dotrs)
- 日本語 API リファレンス：[`dotrs-doc`](https://github.com/fsharper187/dotrs-doc)
- `.NET 11` 適合テスト：[`dotrs-conformance`](https://github.com/fsharper187/dotrs-conformance)

## 開発体制（AI 駆動開発について）

本プロジェクトは、オーナー自身によるアーキテクチャ方針・機能取捨選択・厳格な設計規約および実機テストゲートの統制のもと、以下の AI ツールを用いて構築しています。

- **要件整理・仕様策定・詳細チャンク設計：** Gemini チャット (Carbon High)
- **ソースコード生成・テスト実装・検証：** Antigravity

## ライセンスと権利帰属方針

本リポジトリのソースコードおよびドキュメントは [MIT License](./LICENSE) の下で公開しています。

## コントリビューション・権利保持に関する方針

本プロジェクトは開発者自身の用途および `dotrs` エコシステムの実証のために構築しているサンプル集であり、サプライチェーン安全性の維持および著作権の単一性（オーナー単独での完全な権利保持、ならびに将来の商用ライセンス提供・権利帰属に関する契約柔軟性）を確保するため、**外部からの Pull Request（コードおよび文書の提供）は受け付けておりません**。

## 免責事項・商標について

- 本プロジェクトは個人の独立した研究開発プロジェクトであり、Microsoft Corporation とは一切関係ありません（提携、承認、後援、支援等を受けたものではありません）。記載されている `.NET`、`C#`、`Windows` 等の名称は、米国 Microsoft Corporation の米国およびその他の国における登録商標または商標です。
- 本プロジェクトは Google LLC とも提携・承認等の関係にはありません。記載されている `Gemini` および関連ツール名称は Google LLC の商標です。
- 本プロジェクトはファミリーコンピュータ（Family Computer）、Nintendo Entertainment System（NES）等の商標権者である任天堂株式会社（Nintendo Co., Ltd.）とは一切関係ありません（提携、承認、後援、支援等を受けたものではありません）。
