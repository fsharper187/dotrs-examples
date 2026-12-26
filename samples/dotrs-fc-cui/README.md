# dotrs-fc-cui

`dotrs` v1.3 のみに依存する（外部クレート依存ゼロ・`#![no_std]` + `alloc`・`#![forbid(unsafe_code)]`・Panic-Free・直接添字ゼロ）、**単一自己完結型のコマンドプロンプト／端末動作ファミリーコンピュータ（NES）エミュレータ完成版**です。

Windows（MSVC）および Linux（Debian `glibc` / Alpine `musl`）の 3 環境で動作し、通信・TLS 関連のネイティブライブラリ（`ws2_32.dll` / `secur32.dll` / `crypt32.dll` / `ncrypt.dll` / `libssl` / `libcrypto`）を一切リンクしません。

## 5 フェーズ開発ロードマップと二層設計意図

将来の `dotrs-gui` および `dotrs-audio` 完成時に、正式版 `samples/dotrs-fc` のエミュレータコアとしてそのまま再利用できるよう、端末・ファイル I/O を一切含まない純粋 `#![no_std]` コア層（`[lib]`：`dotrs_fc_cui` / `FamicomCore`）と、CUI フロントエンド層（`[[bin]]`：`dotrs-fc-cui`）を厳格に二層分離しています。

| フェーズ | サンプル名 | 構成と到達範囲 |
| :--- | :--- | :--- |
| 第 1 段階（済） | `samples/dotrs-fc-core` | Ricoh 2A03 全 256 オペコード、添字ゼロ安全メモリ、64KB バス、iNES / NES 2.0、Mapper 0（NROM） |
| 第 2 段階（済） | `samples/dotrs-fc-step1` | RP2C02 PPU レジスタ、Loopy ドット同期スクロール、VRAM／パレット、VBlank NMI、BG 描画、PPM `P6` |
| 第 3 段階（済） | `samples/dotrs-fc-step2` | OAM 64 スプライト、Sprite 0 Hit、`$4014` OAM DMA、1P/2P パッド＆スクリプト、MMC1 / UxROM / CNROM |
| **第 4 段階（本パッケージ）** | **`samples/dotrs-fc-cui`** | **単一自己完結クレート**。上記全機能の統合＋RP2A03 APU 5ch＆RIFF WAV 出力＋Mapper 4（MMC3 スキャンライン IRQ）＋バッテリー `.sav`／クイックステート `.state`＋**256×240 フル解像度リアルタイム CUI 描画** |
| 将来正式版 | `samples/dotrs-fc` | `dotrs-fc-cui` の純粋コア層（`FamicomCore`）に `dotrs-gui` ウィンドウ描画と `dotrs-audio` ストリーム再生を接続した GUI 完成版 |

## 仕様書

- [仕様書 01: 統合アーキテクチャ・Ricoh 2A03 CPU・主要 5 マッパー・永続化仕様](./spec/01-architecture-cpu-and-mappers.md)
- [仕様書 02: RP2C02 PPU（256×240 ドット同期）＆ RP2A03 APU・WAV 録音仕様](./spec/02-ppu-and-apu.md)
- [仕様書 03: 256×240 フル解像度 CUI フロントエンド・統合 CLI・E2E 検証仕様](./spec/03-cui-frontend-and-cli.md)

## ハードウェア再現範囲

- **CPU（Ricoh RP2A03）**：公式 151 種＋非公式 105 種の全 256 オペコード、BCD 完全無効の純 2 進 `ADC` / `SBC`、ゼロページ折り返し、間接 `JMP ($xxFF)` ページ折り返し、`*JAM` 安全停止（`CpuRunState::Halted`）、NMI / IRQ / BRK / RESET。
- **PPU（Ricoh RP2C02）**：NTSC 256×240 ドット同期（262 ライン × 341 ドット・奇数フレーム 1 ドット短縮）、Loopy 内部レジスタによるラスタ分割スクロール、`$2007` 1 バイト遅延読取＆パレット即時読取、透明パレット双方向ミラー、OAM 64 スプライト（8×8 / 8×16・反転・斜め Overflow バグ再現・2 段マルチプレクサ）、ドット同期 Sprite 0 Hit、`$4014` OAM DMA（513 / 514 サイクルストール）。
- **APU（Ricoh RP2A03 5ch）**：Pulse 1（1 の補数スイープ）・Pulse 2（2 の補数スイープ）・Triangle（停止時値保持）・Noise（15-bit LFSR）・DMC（`$8000` 折り返し DMA 4 サイクルストール＆IRQ）、4-step / 5-step フレームカウンタ、**浮動小数点演算ゼロの整数非線形ミキサ＆ブレゼンハム区間平均 44.1kHz ダウンサンプラ**、非圧縮 RIFF WAVE 録音出力。
- **対応主要 5 マッパー**：Mapper 0（NROM）、Mapper 1（MMC1 / SxROM：5bit 直列シフト・動的ミラー切替）、Mapper 2（UxROM）、Mapper 3（CNROM）、Mapper 4（MMC3 / TxROM：8KB PRG×2・2KB/1KB CHR・動的 H/V ミラー・PRG-RAM 保護・Rev B A12 スキャンライン IRQ）。
- **永続化**：バッテリーバックアップ SRAM（`.sav`、8,192B 自動読込／原子的保存）、決定論クイックステートスナップショット（`.state`、`DFCS` マジック＋版数＋ROM 照合＋末尾 CRC-32 による非破壊復元）。

## コマンドプロンプト／Windows Terminal での 256×240 フル解像度プレイ手順

### 1. 一発起動

```sh
dotrs-fc-cui game.nes
```

明示サブコマンド形でも同じように起動できます（オプションで `--sram`・`--state`・`--wav`・`--frameskip`・`--hold-frames`・`--max-frames` を指定可能）：

```sh
dotrs-fc-cui play --rom game.nes --scale full --wav play.wav --state game.state
```

### 2. 256×240 フルドット等倍表示のコツ

既定の表示スケール `full` は、半角文字の縦横比（約 `1:2`）を活かして **横 256 列 × 縦 120 行** に全 `256×240` ドットを 1 ドットも間引かず描画します。

Windows のコマンドプロンプト／Windows Terminal 上で **`Ctrl + マウスホイール下`**（フォントサイズ 6〜8pt 前後）を使ってウィンドウを最大化すると、全 61,440 ドットをそのまま 1 画面で快適にプレイできます。

レンダリング負荷を抑えるため、上下同色セルの 1 バイト半角スペース化（前景色 SGR 省略）・横方向ランレングス色コード省略・前フレーム差分（Dirty Span）部分更新＆近接ギャップ結合・単一バッファ一括出力の 4 段階最適化を搭載しています。

### 3. キーバインド一覧

| 操作 | キー |
| :--- | :--- |
| 十字キー 上 / 下 / 左 / 右 | `W` / `S` / `A` / `D` または 矢印キー |
| `B` ボタン | `Z` / `J` |
| `A` ボタン | `X` / `K` |
| `Select` | `C` / `Tab` / `Backspace` |
| `Start` | `V` / `Enter` / `Space` |
| クイックステートセーブ | `[` / `F5` |
| クイックステートロード | `]` / `F8` |
| 表示スケール切替（`256x240` → `128x60` → `64x30` → `ASCII`） | `F` |
| 一時停止 / 再開 | `P` |
| ソフトリセット | `R` |
| 安全終了（`.sav` / `.wav` 保存） | `Q` / `Esc` / `Ctrl+C` |

## ヘッドレス CLI サブコマンド実行例

### カートリッジ診断（`inspect`）

```sh
dotrs-fc-cui inspect --rom game.nes
```

### ヘッドレス決定論実行・PPM `P6`・RIFF WAV・ステート保存／再開（`run`）

```sh
dotrs-fc-cui run --rom game.nes --frames 12 --input "2:_,4:Right+A" --out frame.ppm --wav sound.wav --sram game.sav --save-state mid.state --peek 6000:4 --ascii
```

### 統合トレース（`trace`）

```sh
dotrs-fc-cui trace --rom game.nes --max-steps 50000 --events-only
```

### 内蔵総合セルフテスト（`selftest`）

```sh
dotrs-fc-cui selftest
```

外部 ROM ファイル不要で、動的合成による全 8 スイートを実行し `selftest=PASS total=8` を出力します。

### 純粋 `#![no_std]` コア層の単体コンパイル確認

```sh
cargo check --lib --no-default-features
```

## 単体コピー検証手順

本パッケージは他サンプルへの相対パス依存を一切持たない完全自己完結構成です。

1. `samples/dotrs-fc-cui` フォルダ（`target/` を除く）を一時ディレクトリへ丸ごとコピーします。
2. コピー先 `Cargo.toml` の `[dependencies]` 内にある `dotrs` の `path` のみを配置先に合わせて調整します。
3. コピー先で以下を実行すると、同梱 E2E テスト全 8 シナリオを実行できます。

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
- 本プロジェクトはファミリーコンピュータ（Family Computer）、Nintendo Entertainment System（NES）等の商標権者である任天堂株式会社（Nintendo Co., Ltd.）とは一切関係ありません（提携、承認、後援、支援等を受けたものではありません）。
