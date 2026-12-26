# dotrs-fc-step2

`dotrs` v1.3 および先行する `dotrs-fc-core`・`dotrs-fc-step1`（外部クレート依存ゼロ・`#![no_std]` + `alloc`・`#![forbid(unsafe_code)]`・Panic-Free）を基盤とした、段階式ファミリーコンピュータ（NES）エミュレータの第 3 段階（実機準拠 OAM スプライト評価［斜めバグ再現］・2 段マルチプレクサ背面マスク・ドット同期 Sprite 0 Hit・`$4014` OAM DMA・1P/2P コントローラ＆オープンバス・MMC1 / UxROM / CNROM マッパー拡張）です。

Windows（MSVC）および Linux（Debian `glibc` / Alpine `musl`）の 3 環境で動作し、通信・TLS 関連のネイティブライブラリ（`ws2_32.dll` / `secur32.dll` / `crypt32.dll` / `ncrypt.dll` / `libssl` / `libcrypto`）を一切リンクしません。

## 5 フェーズ開発ロードマップ

| フェーズ | サンプル／クレート | 責務と到達範囲 |
| :--- | :--- | :--- |
| 第 1 段階（済） | `samples/dotrs-fc-core` | `[lib]` `dotrs_fc_core` + `[[bin]]` `dotrs-fc-core`。Ricoh 2A03 全 256 オペコード、添字ゼロ安全メモリ、64KB バス、iNES v1 / NES 2.0 解析、Mapper 0（NROM）、CPU 診断 CLI |
| 第 2 段階（済） | `samples/dotrs-fc-step1` | `[lib]` `dotrs_fc_step1` + `[[bin]]` `dotrs-fc-step1`（`dotrs-fc-core` 参照）。RP2C02 PPU レジスタ、Loopy スクロール、VRAM（5 種ミラーリング）／パレット RAM、262×341 ドット同期＆VBlank NMI、BG 描画、PPM `P6` 画像＆CRC32 検証 CLI |
| **第 3 段階（本パッケージ）** | **`samples/dotrs-fc-step2`** | `[lib]` `dotrs_fc_step2` + `[[bin]]` `dotrs-fc-step2`（`dotrs-fc-core` + `dotrs-fc-step1` 参照）。実機準拠 OAM 評価（RP2C02 Sprite Overflow 斜めバグ・Y+1 遅延・ライン 0 非表示）、2 段マルチプレクサ背面マスク、`8×8`/`8×16` 上下左右反転、ドット同期 Sprite 0 Hit、`$4014` OAM DMA（513/514 ストール）、1P/2P コントローラ＆オープンバス＆入力スクリプト再生、`src/mappers/`（MMC1 / UxROM / CNROM） |
| 第 4 段階（CUI 完成版） | `samples/dotrs-fc-cui` | `fc-core`〜`step2` の全コードを 1 クレートへ統合した単一自己完結パッケージ。APU 音声合成（WAV 出力）・SRAM 保存・MMC3 スキャンライン IRQ 等を加えた端末動作型ファミコン |
| 将来正式版 | `samples/dotrs-fc` | `dotrs-gui` および `dotrs-audio` 完成後、`dotrs-fc-cui` の単一エミュレータコアへネイティブ GUI 描画とリアルタイム音声出力を接続した正式サンプル |

## 仕様書

- [仕様書 01: OAM スプライト実機評価・2 段優先度合成・OAM DMA・コントローラ仕様](./spec/01-sprites-dma-and-joypad.md)
- [仕様書 02: マッパー拡張（`src/mappers/`）・統合実行機・CLI・E2E 検証仕様](./spec/02-mappers-machine-and-cli.md)

## 主な実装内容

- **実機準拠 RP2C02 スプライト評価 ＆ 合成 (`src/sprite.rs`)**
  - Y+1 パイプライン遅延とスキャンライン `0` 非表示規則。
  - RP2C02 Sprite Overflow（`$2002` bit5）斜めアドレスずれバグ再現（スキャンライン `239` の評価発火含む）。
  - ドット `257..=320` の `OAMADDR` 自動ゼロクリア、`8×8` / `8×16` CHR パターン展開・上下左右反転、空きスロットを含む全 8 スロットのダミータイル `$FF` バス読み出し。
  - 2 段マルチプレクサ（若番優先の勝者 1 個決定 → BG との優先度合成）による背面スプライトマスク技法と、ドット同期 Sprite 0 Hit（`$2002` bit6：`x == 255`・左端 8px クリップ・背面属性対応）。
- **`$4014` OAM DMA ＆ `$2004` 未結線ビット規則**
  - Primary OAM 属性バイト（`(addr & 3) == 2`）に対する `0xE3` マスク（bit 2..=4 常に `0`）。
  - 描画有効時のクリア区間（ドット `1..=64`）`$2004` 読み出し `$FF` 返却。
  - `$4014` DMA 転送時の偶奇サイクルストール（`513` / `514` CPU サイクル＝`1,539` / `1,542` PPU ドット同期進行）。
- **1P/2P 標準コントローラ ＆ 入力スクリプト (`src/joypad.rs`)**
  - `$4016` / `$4017` ストローブ・シフトレジスタ（9 回目以降常に `1` 出力）・CPU データバス上位オープンバス保持（`bit 7..=5`：初期値 `0x40`）。
  - 十字キー同時押し無効化（`sanitize_dpad`）およびフレーム継続指定型入力スクリプト（例：`2:A+Right,5:_,3:B+Up`）。
- **対応 4 マッパー (`src/mappers/`)**
  - Mapper 0（NROM）、Mapper 1（MMC1 / SxROM：5bit 直列シフト・RMW 連続サイクル書込無視フィルタ・動的ミラーリング切替・PRG/CHR モード・SUROM 拡張・`$6000` PRG-RAM 有効／無効制御）、Mapper 2（UxROM）、Mapper 3（CNROM）、NES 2.0 Submapper 2（AND バス競合）。

## CLI サブコマンドと使用例

### 1. フレーム実行・PPM `P6`・ASCII 要約出力（`render`）

```sh
dotrs-fc-step2 render --rom sample.nes --frames 2 --input "2:Right+A" --input-p2 "2:Left" --out frame.ppm --ascii
```

出力される決定論的サマリ：`frames`, `cpu_cycles`, `mapper`, `mirroring`, `ppu_status`, `sprite_zero_hits`, `sprite_overflows`, `oam_dma_count`, `frame_crc32`。

### 2. OAM 診断ダンプ（`oam-dump`）

```sh
dotrs-fc-step2 oam-dump --rom sample.nes --frames 1 --non-empty
```

出力形式：`oam[00]: y=30 tile=01 attr=20 (pal=4 pri=Behind flip_h=false flip_v=false) x=40`、末尾に `visible_candidates` と `oam_crc32`。

### 3. イベント／ステップトレース（`trace-step2`）

```sh
dotrs-fc-step2 trace-step2 --rom sample.nes --frames 1 --max-steps 10000 --events-only
```

`VBLANK` / `NMI` / `OAM_DMA` / `SPRITE0_HIT` / `SPRITE_OVERFLOW` / `JOYPAD_LATCH` / `MAPPER_WRITE` イベントをフレーム・スキャンライン・ドット・累積 CPU サイクル付きで記録します。

### 4. 内蔵総合セルフテスト（`selftest`）

```sh
dotrs-fc-step2 selftest
```

外部 ROM 不要・動的機械語＋CHR 合成による全 8 スイートを実行し、`selftest=PASS total=8` を確認できます。

### 5. ヘルプ表示（`--help` / `-h` / `help`）

```sh
dotrs-fc-step2 --help
```

## 後続クレートからのライブラリ参照例

```toml
[dependencies]
dotrs-fc-step2 = { path = "../dotrs-fc-step2", default-features = false }
```

純粋 `#![no_std]` ライブラリとしてのコンパイル確認：

```sh
cargo check --lib --no-default-features
```

## 単体コピー検証手順

1. `samples/dotrs-fc-step2` フォルダ（`target/` を除く）を一時ディレクトリへ丸ごとコピーします。
2. コピー先 `Cargo.toml` の `[dependencies]` 内にある `dotrs`・`dotrs-fc-core`・`dotrs-fc-step1` の `path` を配置先に合わせて書き換えます。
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
