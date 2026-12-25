# dotrs-fc-core

`dotrs` v1.3（外部クレート依存ゼロ・`#![no_std]` + `alloc`・`#![forbid(unsafe_code)]`・Panic-Free）を基盤とした、段階式ファミリーコンピュータ（NES）エミュレータの第 1 段階（コア基盤ライブラリ＋診断 CLI）です。

Windows（MSVC）および Linux（Debian `glibc` / Alpine `musl`）の 3 環境で動作し、通信・TLS 関連のネイティブライブラリ（`ws2_32.dll` / `secur32.dll` / `crypt32.dll` / `ncrypt.dll` / `libssl` / `libcrypto`）を一切リンクしません。

## 段階式エミュレータ全体ロードマップ

| ステップ | クレート／バイナリ | 責務と到達範囲 |
| :--- | :--- | :--- |
| **`dotrs-fc-core`**（本パッケージ） | `[lib]` `dotrs_fc_core` + `[[bin]]` `dotrs-fc-core` | ドメイン値オブジェクト、添字ゼロ安全メモリ抽象、iNES v1 / NES 2.0 カートリッジ解析、`Mapper` トレイト＋Mapper 0（NROM）、`PeripheralBus` トレイト＋64KB `SystemBus`（OAM DMA フック完備）、Ricoh 2A03（非 BCD 6502）全 256 オペコード＋割り込み、診断／逆アセンブル／トレース／内蔵セルフテスト CLI |
| **`dotrs-fc-step1`** | `dotrs_fc_core` 参照 | RP2C02 PPU レジスタ、VRAM／ネームテーブル（ミラーリング連動）、パレット、CHR パターン展開、スキャンライン同期、VBlank NMI 統合、背景（BG）レンダリング |
| **`dotrs-fc-step2`** | コア＋PPU 拡張 | OAM 64 スプライト描画、Sprite 0 Hit、`$4014` OAM DMA 実転送、標準コントローラ入力、主要マッパー拡張（MMC1 / UxROM / CNROM 等） |
| **`dotrs-fc`** | 完成統合版 | RP2A03 APU 5 チャンネル音声合成、バッテリーバックアップ PRG-RAM 保存、MMC3 等、端末リアルタイム描画、フロントエンド接続境界 |

## 仕様書

- [仕様書 01: アーキテクチャ・クレート境界・添字ゼロメモリ／バス・iNES 仕様](./spec/01-architecture-and-bus.md)
- [仕様書 02: Ricoh 2A03 全 256 オペコード・トレース・CLI・E2E 検証仕様](./spec/02-cpu-256-and-cli.md)

## 主な実装内容と設計原則

- **クリーンルーム実装 ＆ 外部 ROM 同梱ゼロ：** 公開ハードウェア技術仕様（MOS 6502 / Ricoh RP2A03 命令仕様および iNES / NES 2.0 フォーマット仕様）に基づく独自実装であり、商用 ROM や外部 `.nes` バイナリは一切同梱しません。すべての検証は機械語バイト列から動的合成したクリーンなイメージで完結します。
- **Ricoh 2A03（非 BCD 6502）全 256 オペコード完全網羅：** 公式命令 151 種および非公式命令 105 種（多重 `*NOP` 27 種・`*JAM` 12 種・複合 RMW・上位アドレスマスクストア含む）を実装。`D` フラグを保持しつつ `ADC`/`SBC` では BCD 補正を行わない 2A03 仕様、ゼロページ／スタック折り返し、間接 `JMP ($xxFF)` 同一ページ折り返し、ページ跨ぎ／分岐サイクル精度、`BRK`/`IRQ`/`NMI` の `B`/`U` フラグ規則に準拠しています。
- **添字ゼロ安全メモリ ＆ 64KB バス抽象：** `FixedRam` / `RomBank` により直接添字・範囲スライスを使わずに境界安全アクセスをカプセル化し、`SliceCursor` と `Crc32` で iNES v1 / NES 2.0（Mapper 0: NROM-128 / NROM-256）を解析します。`SystemBus<P: PeripheralBus>` は 2KB WRAM の 4 重ミラー、PPU 8 レジスタの 1,024 回ミラー（非破壊 `peek` と実読み取り `read` の分離）、および `$4014` OAM DMA（偶数 513 / 奇数 514 サイクル）を備えます。
- **DDD 値オブジェクト設計：** 算術単位元（`0` / `1`）を除くハードウェア固定値・マスク・クォータ上限・サイクル数をすべて `src/domain.rs` の関連定数または `enum` に集約し、失敗し得る構築は `create*` / `parse*` / `from_ines_bytes` に統一しています。

## 後続クレートからのライブラリ参照例

`default-features = false` を指定すると、`standalone-runtime` / `fs` / `process` を強制せずに純粋 `#![no_std]` コアライブラリ（`dotrs_fc_core`）としてそのまま再利用できます。

```toml
[dependencies]
dotrs-fc-core = { path = "../dotrs-fc-core", default-features = false }
```

```rust
use dotrs_fc_core::{Cartridge, Cpu, PeripheralBus, SystemBus};
```

## CLI サブコマンドと使用例

### 1. カートリッジ診断（`inspect`）

未対応マッパー番号の ROM でもヘッダ診断情報を表示できます（Mapper 0 の場合は 3 ベクタ実番地も出力）。

```sh
dotrs-fc-core inspect --rom sample.nes
```

### 2. 非破壊逆アセンブル（`disasm`）

`--addr` 省略時は `RESET` ベクタ先、`--count` 省略時は `32` 命令（指定範囲 `1..=4096`）を出力します。

```sh
dotrs-fc-core disasm --rom sample.nes --addr C000 --count 16
```

### 3. 決定論トレース実行（`trace`）

`nestest` 互換 1 行トレースを出力し、終了時に状態サマリと `--peek <HEX4[:LEN]>`（`LEN` 省略時は `1`、上限 `256`）のメモリダンプを出力します。

```sh
dotrs-fc-core trace --rom sample.nes --pc C000 --max-steps 1000 --peek 0002:2 --peek 6000:4
dotrs-fc-core trace --rom sample.nes --max-cycles 5000 --quiet --peek 0810
```

### 4. 内蔵総合セルフテスト（`selftest`）

外部 ROM 不要で全 7 スイート（256 オペコード網羅・公式 ALU と BCD 無効・シフト／分岐サイクル・各種折り返しと WRAM ミラー・割り込みフラグ・OAM DMA 偶奇サイクル・非公式命令と `*JAM` 停止）を実行します。

```sh
dotrs-fc-core selftest
```

### 5. ヘルプ表示（`--help` / `-h` / `help`）

```sh
dotrs-fc-core --help
```

## 終了コード

| コード | 意味 |
| :---: | :--- |
| `0` | 正常完了（`--help` / `-h` / `help`、`selftest` 全 PASS、`*JAM` 安全停止を含む） |
| `1` | エラー（引数なし・未知オプション・値不正・ファイル I/O エラー・破損／切り詰め／クォータ超過 ROM・未対応マッパーでの `disasm`/`trace`・セルフテスト失敗） |

## このフォルダだけを別ディレクトリへコピーして単体ビルド・テストする手順

本フォルダはルートワークスペースに依存しない完全自己完結構成（`Cargo.toml` + `.cargo/config.toml` + `spec/` + `src/` + `tests/`）になっています。

1. `samples/dotrs-fc-core` フォルダを任意の別ディレクトリへ丸ごとコピーします（`target/` や `Cargo.lock` はコピー不要）。
2. コピー先にある `Cargo.toml` の `[dependencies]` 内にある以下 1 行の `path` を、配置先の `dotrs` への相対パスまたは絶対パスへ書き換えます。

   ```toml
   [dependencies]
   dotrs = { path = "<dotrs の配置パス>/crates/dotrs", default-features = false }
   ```

3. コピー先ディレクトリで以下を実行すると、他ファイルを一切追加せずに単体ビルド・同梱 E2E テスト全 8 シナリオを実行できます。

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
