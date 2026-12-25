# dotrs-fc-step1

`dotrs` v1.3 および前段の `dotrs-fc-core`（外部クレート依存ゼロ・`#![no_std]` + `alloc`・`#![forbid(unsafe_code)]`・Panic-Free）を基盤とした、段階式ファミリーコンピュータ（NES）エミュレータの第 2 段階（RP2C02 PPU 映像基礎・VRAM／パレット・262×341 ドット同期・VBlank NMI・BG 描画＋PPM `P6` 検証 CLI）です。

Windows（MSVC）および Linux（Debian `glibc` / Alpine `musl`）の 3 環境で動作し、通信・TLS 関連のネイティブライブラリ（`ws2_32.dll` / `secur32.dll` / `crypt32.dll` / `ncrypt.dll` / `libssl` / `libcrypto`）を一切リンクしません。

## 段階式エミュレータ全体ロードマップ

| フェーズ | サンプル／クレート | 責務と到達範囲 |
| :--- | :--- | :--- |
| 第 1 段階（済） | `samples/dotrs-fc-core` | `[lib]` `dotrs_fc_core` + `[[bin]]` `dotrs-fc-core`。ドメイン値オブジェクト、添字ゼロ安全メモリ、iNES v1 / NES 2.0 解析、`Mapper`＋Mapper 0（NROM）、`PeripheralBus`＋64KB `SystemBus`、Ricoh 2A03 全 256 オペコード＋割り込み、CPU 診断 CLI |
| **第 2 段階（本パッケージ）** | **`samples/dotrs-fc-step1`** | `[lib]` `dotrs_fc_step1` + `[[bin]]` `dotrs-fc-step1`（`dotrs_fc_core` 参照）。RP2C02 PPU レジスタ（`$2000..=$2007`）、Loopy スクロール内部レジスタ（`v`/`t`/`x`/`w`）、VRAM（5 種ミラーリング連動）＋32B パレット RAM、262×341 ドット同期・奇数フレーム 1 ドット短縮・VBlank NMI 統合、ラスタ分割スクロール対応 BG 描画、PPM `P6` 画像＆CRC32 検証 CLI |
| 第 3 段階 | `samples/dotrs-fc-step2` | `[lib]` + `[[bin]]`（`fc-core` + `step1` 参照）。OAM 64 スプライト評価・合成、Sprite 0 Hit、`$4014` OAM DMA 統合、1P/2P 標準コントローラ入力、主要マッパー拡張（MMC1 / UxROM / CNROM 等） |
| 第 4 段階（CUI 統合版） | `samples/dotrs-fc-cui` | `fc-core`〜`step2` の全モジュールを 1 クレート内に統合。RP2A03 APU 音声合成（WAV 出力）・SRAM 保存・MMC3 スキャンライン IRQ 等を加えた端末動作型ファミコン |
| 将来正式版 | `samples/dotrs-fc` | `dotrs-gui` および `dotrs-audio` 完成後、`dotrs-fc-cui` の単一クレート・エミュレータコアへネイティブ GUI 描画とリアルタイム音声出力を接続した正式サンプル |

## 仕様書

- [仕様書 01: RP2C02 PPU アーキテクチャ・クレート境界・VRAM／パレット・レジスタ仕様](./spec/01-ppu-architecture-and-vram.md)
- [仕様書 02: ドット／スキャンライン同期 BG 描画・統合マシン・CLI・E2E 検証仕様](./spec/02-rendering-timing-and-cli.md)

## 主な実装内容と設計原則

- **クリーンルーム実装 ＆ 外部 ROM 同梱ゼロ：** 公開ハードウェア技術仕様（Ricoh RP2C02 PPU タイミング・レジスタ・スクロール仕様および iNES 仕様）のみに基づく独自実装であり、商用 ROM や外部 `.nes` バイナリは一切同梱しません。すべての検証は 6502 機械語と 2bpp CHR タイルから動的合成したイメージで完結します。
- **RP2C02 レジスタ（`$2000..=$2007`）＆ Loopy 内部レジスタ：** `$2000` 書き込みによる VBlank 中 NMI 即時立ち上がりエッジ発火、`$2002` 非破壊 `peek` と副作用付き `read` の厳密分離、`$2005`/`$2006` 書き込みトグル（`w`）、`$2007` の 1 バイト遅延読み取りとパレット領域即時返却（＋裏ミラー CIRAM 格納）を忠実に実装しています。
- **VRAM 5 種ミラーリング ＆ パレット RAM：** `dotrs_fc_core::FixedRam` ベースで添字ゼロ実装し、`Horizontal` / `Vertical` / `SingleScreenLower` / `SingleScreenUpper` / `FourScreen` の 5 種と、`$3F10/$3F14/$3F18/$3F1C -> $3F00/$3F04/$3F08/$3F0C` 背景透明色ミラーに対応しています。
- **262×341 ドット同期 ＆ BG 描画パイプライン：** CPU 1 サイクルあたり PPU 3 ドット同期進行、奇数フレーム Pre-render 短縮（偶数 89,342 / レンダリング有効時の奇数 89,341 ドット）、8 ドット周期フェッチ＆16-bit シフトレジスタによるラスタ分割スクロール対応 BG 描画、および `184,335` バイトの PPM `P6` 画像・`rgb_crc32`・ANSI エスケープ不使用の `32×30` プレーン ASCII 出力を備えます。
- **DDD 値オブジェクト・完全 Panic-Free：** 算術単位元（`0` / `1`）を除くハードウェア固定値を `src/ppu_domain.rs` に集約し、全 `.rs` ファイル（`tests/main.rs` 含む）で `unwrap` / `expect` / `panic!` / `assert!*` / `.borrow()` / 直接添字 / 範囲スライスゼロを遵守しています。

## 後続クレートからのライブラリ参照例

`default-features = false` を指定すると、`standalone-runtime` / `fs` / `process` を強制せずに純粋 `#![no_std]` ライブラリ（`dotrs_fc_step1`）としてそのまま再利用できます。

```toml
[dependencies]
dotrs-fc-step1 = { path = "../dotrs-fc-step1", default-features = false }
```

```rust
use dotrs_fc_step1::{Ppu, Step1Machine, run_all_ppu_selftests};
```

## CLI サブコマンドと使用例

### 1. フレーム描画・PPM `P6`・ASCII 要約出力（`render`）

`--frames`（既定 `1`、範囲 `1..=3600`）フレーム完了まで実行し、PPU 状態・Loopy レジスタ・`rgb_crc32` を出力します。

```sh
dotrs-fc-step1 render --rom sample.nes --frames 2 --out frame.ppm --ascii
```

### 2. CPU＋PPU 同期トレース・イベントログ（`trace-ppu`）

`--max-steps`（既定 `2000`、範囲 `1..=1000000`）命令まで実行します。`--events-only` 指定時はレジスタアクセス・VBlank 開始／終了・NMI 発火・奇数フレーム短縮イベントと最終状態サマリのみ出力します。

```sh
dotrs-fc-step1 trace-ppu --rom sample.nes --max-steps 30000 --events-only
```

### 3. CHR 8×8 2bpp タイル ASCII ダンプ（`chr-dump`）

`--frames`（既定 `0`、範囲 `0..=3600`）実行後に、指定パターンテーブル（`0` / `1`）・タイル番号（`0..=255`）を `.123` 形式で表示します。

```sh
dotrs-fc-step1 chr-dump --rom sample.nes --table 0 --tile 1
dotrs-fc-step1 chr-dump --rom chrram.nes --table 0 --tile 1 --frames 1
```

### 4. 内蔵 PPU 総合セルフテスト（`selftest`）

外部 ROM 不要で全 8 スイート（Loopy 遷移・5 種ミラーリング・パレット＆グレースケール・`$2007` 遅延 vs 即時・VBlank NMI と途中立ち上がりエッジ・奇数フレーム短縮・BG＋属性描画・ラスタ分割スクロール）を実行します。

```sh
dotrs-fc-step1 selftest
```

### 5. ヘルプ表示（`--help` / `-h` / `help`）

```sh
dotrs-fc-step1 --help
```

## 終了コード

| コード | 意味 |
| :---: | :--- |
| `0` | 正常完了（`--help` / `-h` / `help`、`selftest` 全 PASS を含む） |
| `1` | エラー（引数なし・未知オプション・範囲外値・ファイル I/O エラー・不正 iNES ヘッダ・クォータ超過・未対応マッパー・セルフテスト失敗） |

## 一時フォルダへコピーして単体ビルド・テストする手順

本パッケージは兄弟フォルダ `dotrs-fc-core` を相対パス参照する独立構成です。

1. 任意の作業親フォルダを作成し、その配下に `samples/dotrs-fc-core` と `samples/dotrs-fc-step1` を兄弟フォルダとしてコピーします（`target/` や `Cargo.lock` はコピー不要）。
2. コピーした両方の `Cargo.toml` の `[dependencies]` 内にある `dotrs` の `path` を、配置先の `dotrs/crates/dotrs` への相対パスまたは絶対パスへ書き換えます。

   ```toml
   [dependencies]
   dotrs = { path = "<dotrs の配置パス>/crates/dotrs", default-features = false }
   ```

3. コピー先の `dotrs-fc-step1` フォルダで以下を実行すると、同梱 E2E テスト全 8 シナリオを実行できます。

   ```sh
   cargo build
   cargo test
   ```

> **補足:** 純粋ライブラリとしてのコンパイル確認は `cargo check --lib --no-default-features` で実行できます。

## ライセンスと権利帰属方針

本サンプルのソースコードおよびドキュメントは [MIT License](../../LICENSE) の下で公開しています。

本プロジェクトは開発者自身の用途および `dotrs` エコシステムの実証のために構築しているサンプル集であり、サプライチェーン安全性の維持および著作権の単一性（オーナー単独での完全な権利保持、ならびに将来の商用ライセンス提供・権利帰属に関する契約柔軟性）を確保するため、**外部からの Pull Request（コードおよび文書の提供）は受け付けておりません**。

## 免責事項・商標について

- 本プロジェクトは個人の独立した研究開発プロジェクトであり、Microsoft Corporation とは一切関係ありません（提携、承認、後援、支援等を受けたものではありません）。記載されている `.NET`、`C#`、`Windows` 等の名称は、米国 Microsoft Corporation の米国およびその他の国における登録商標または商標です。
- 本プロジェクトは Google LLC とも提携・承認等の関係にはありません。記載されている `Gemini` および関連ツール名称は Google LLC の商標です。
- 本プロジェクトはファミリーコンピュータ（Family Computer）、Nintendo Entertainment System（NES）等の商標権者である任天堂株式会社（Nintendo Co., Ltd.）とは一切関係ありません（提携、承認、後援、支援等を受けたものではありません）。
