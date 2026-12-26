# dotrs-fc-cui 技術仕様書 01: 統合アーキテクチャ・Ricoh 2A03 CPU・主要 5 マッパー・永続化仕様

## 1. 位置づけとファミコン開発ロードマップ

`dotrs-fc-cui` は、`dotrs` v1.3 のみに依存する `#![no_std]` + `alloc`・`#![forbid(unsafe_code)]` 構成の **単一自己完結型 CUI ファミリーコンピュータ（NES）エミュレータ** である。先行する段階学習サンプル（`dotrs-fc-core`・`dotrs-fc-step1`・`dotrs-fc-step2`）の検証済みアーキテクチャを 1 つの独立クレートへ統合したうえで、RP2A03 APU 5 チャンネル音声合成（WAV 出力）・Mapper 4（MMC3 スキャンライン IRQ）・バッテリーバックアップ SRAM（`.sav`）・クイックステート（`.state`）・コマンドプロンプト上での **256×240 フルドット等倍リアルタイムプレイ** を完結させる。

さらに将来 `dotrs-gui` および `dotrs-audio` が完成した際、正式版 `samples/dotrs-fc` のエミュレータコア手本としてそのまま接続できるよう、端末・ファイル I/O を一切含まない純粋 `#![no_std]` エミュレータコア層（`[lib]`：`FamicomCore`）とコマンドプロンプトフロントエンド層（`[[bin]]`）を厳格に二層分離する。

| フェーズ | サンプル名 | 構成と到達範囲 |
| :--- | :--- | :--- |
| 第 1 段階（済） | `samples/dotrs-fc-core` | Ricoh 2A03 全 256 オペコード、添字ゼロ安全メモリ、64KB バス、iNES / NES 2.0、Mapper 0（NROM） |
| 第 2 段階（済） | `samples/dotrs-fc-step1` | RP2C02 PPU レジスタ、Loopy ドット同期スクロール、VRAM／パレット、VBlank NMI、BG 描画、PPM P6 |
| 第 3 段階（済） | `samples/dotrs-fc-step2` | OAM 64 スプライト、Sprite 0 Hit、`$4014` OAM DMA、1P/2P パッド＆スクリプト、MMC1 / UxROM / CNROM |
| **第 4 段階（本作）** | **`samples/dotrs-fc-cui`** | **単一自己完結クレート**。上記全機能の統合＋RP2A03 APU 5ch＆RIFF WAV 出力＋Mapper 4（MMC3 IRQ）＋SRAM／State 保存＋256×240 フル解像度コマンドプロンプト CUI |
| 将来正式版 | `samples/dotrs-fc` | `dotrs-fc-cui` の純粋コア層（`FamicomCore`）に `dotrs-gui` ウィンドウ描画と `dotrs-audio` ストリーム再生を接続した GUI 完成版 |

---

## 2. 厳格設計原則

1. **クリーンルーム実装と著作権保護**
   - 公開ハードウェア仕様（MOS 6502 / Ricoh RP2A03・RP2C02、iNES / NES 2.0、RIFF WAVE 仕様）のみに基づく独自実装とし、GPL / LGPL / AGPL / MPL 等のコピーレフト由来コードの参照・混入を一切禁止する。
   - 商用 ROM および外部テスト ROM バイナリはリポジトリに一切同梱せず、すべての単体／E2E 検証は機械語と 2bpp CHR タイルから動的合成したクリーンな `.nes` イメージで完結させる。
2. **DDD 値オブジェクト設計とマジックリテラル排除**
   - 算術の単位元（`0` / `1`）を除くハードウェア・フォーマット固定値（メモリマップ境界、ミラーマスク、ベクタ番地、レジスタビット、サイクル定数、パレット表、APU 周期表、ヘッダ識別子、クォータ上限等）を実行ロジック内へ直書きせず、対応するドメイン型の関連定数または `enum` に集約する。
   - ファイルパス・バイト列・CLI 文字列（`&str`）は境界層（`cui/cli.rs` / `main.rs` / `cart/mod.rs`）でドメイン型へ即時変換し、コア層の公開 API に未検証の生プリミティブを露出させない。
   - 失敗しない構築のみ `new*` を用い、不変条件の検証を伴い `Result` または `Option` を返す構築は `create*` / `parse*` / `load*` / `try_*` に統一する（`fn new* -> Result` は禁止）。
3. **完全 Panic-Free・直接添字ゼロ・範囲スライスゼロ**
   - 製品コードおよび `tests/` を含む全 `.rs` ファイルで `unwrap(` / `expect(` / `panic!` / `todo!` / `unimplemented!` / `unreachable!` / `assert!` / `assert_eq!` / `assert_ne!` を一切使用しない。
   - 直接添字 `buf[i]`、範囲スライス `&s[a..b]` / `&s[a..]` / `&s[..b]`、`split_at(` / `split_at_mut(` を一切使用せず、`.get(...)` / `.get_mut(...)`・イテレータ・`dotrs::System::IO::SliceCursor`・`checked_*` / `saturating_*` / `wrapping_*` のみで境界安全に実装する。

---

## 3. クレート Feature 境界と機能別モジュール構成

### 3-1. 単一自己完結 `Cargo.toml` と二層 Feature 分離

- `[dependencies]`：`dotrs = { path = "../../../dotrs/crates/dotrs", default-features = false }` のみ（他サンプルへの相対パス依存ゼロ・外部クレート依存ゼロ）。
- `[features]`：
  - `default = ["standalone"]`
  - `standalone = ["dotrs/standalone-runtime", "dotrs/fs", "dotrs/process"]`
- `[lib]`：`name = "dotrs_fc_cui"`, `path = "src/lib.rs"`, `test = false`, `doctest = false`, `bench = false`。`--no-default-features` 時も `dotrs` 常時有効 API（`SliceCursor`, `Crc32` 等）と `alloc` のみで警告ゼロコンパイル可能な純粋 `#![no_std]` ライブラリとする。
- `[[bin]]`：`name = "dotrs-fc-cui"`, `path = "src/main.rs"`, `required-features = ["standalone"]`, `test = false`, `doctest = false`, `bench = false`。
- `[[test]]`：`name = "main"`, `path = "tests/main.rs"`, `required-features = ["standalone"]`, `harness = false`。

### 3-2. モジュール分割（`cargo fmt --all` 適用後 全ファイル 800 行以下厳守）

各モジュールの公開宣言は `pub use` 群（ASCII 昇順）→ `pub mod` / `mod` 群（ASCII 昇順）に整列する。

- `src/lib.rs`：`#![no_std]` / `#![forbid(unsafe_code)]`、統合コア API（`FamicomCore` 等）の再公開
- `src/main.rs`：`#![no_std]` / `#![no_main]` / `#![forbid(unsafe_code)]` / `dotrs::entry!`、`cui` フロントエンド起動制御
- `src/domain.rs`：アドレス・サイクル・CPU レジスタ・フラグ・ミラーリング・マッパー ID・クォータ・停止理由・`FcError`
- `src/memory.rs`：添字ゼロ `FixedRam`・`RomBank`・決定論バイナリ直列化カーソル（`StateWriter` / `StateReader`）と 16 進整形補助
- `src/joypad.rs`：1P/2P 標準コントローラ（`$4016/$4017` ストローブ＆シフト・上下／左右同時押し抑止・フレーム継続スクリプト `InputScript`）
- `src/core_machine.rs`：`FamicomCore`（CPU・2KB WRAM・PPU・APU・Joypad・Cartridge・OAM DMA・DMC DMA ストール同期・フレーム進行・SRAM／State スナップショット公開境界）
- `src/trace.rs`：非破壊 `peek` ベースの逆アセンブラと CPU / PPU / APU / IRQ 統合トレース整形器
- `src/selftest.rs`：外部 ROM 不要・動的合成による全サブシステム総合セルフテストスイート
- `src/cpu/`：
  - `mod.rs`：実効アドレス解決・割り込み（`RESET` / `NMI` / `IRQ` / `BRK`）・1 命令ステップ実行機
  - `alu.rs`：公式／非公式 ALU 演算・シフト・2A03 純 2 進 `ADC`/`SBC`・フラグ更新
  - `opcode.rs`：`Mnemonic`・`AddrMode`・`0x00..=0xFF` 全 256 オペコード網羅デコード定義（短い `const fn` により 1 アーム 1 行）
- `src/cart/`：
  - `mod.rs`：iNES v1 / NES 2.0 ヘッダ解析、`RomQuota` 防御、`Cartridge` 統合ディスパッチ、テスト用 `InesRomBuilder`
  - `mapper_nrom.rs`：Mapper 0（NROM-128 / NROM-256）
  - `mapper_simple.rs`：Mapper 2（UxROM）および Mapper 3（CNROM）
  - `mapper_mmc1.rs`：Mapper 1（MMC1 / SxROM：5bit 直列シフト・動的 4 種ミラー・PRG/CHR バンク・8KB PRG-RAM）
  - `mapper_mmc3.rs`：Mapper 4（MMC3 / TxROM：8KB PRG×2・2KB/1KB CHR・動的 H/V ミラー・A12 スキャンライン IRQ・PRG-RAM 保護）
- `src/ppu/`：`mod.rs`, `ppu_domain.rs`, `regs.rs`, `vram.rs`, `sprite.rs`, `frame.rs`（仕様書 02 参照）
- `src/apu/`：`mod.rs`, `apu_domain.rs`, `channels.rs`, `wav.rs`（仕様書 02 参照）
- `src/cui/`（`[[bin]]` 専用）：`mod.rs`, `cli.rs`, `render.rs`, `input.rs`（仕様書 03 参照）
- `tests/main.rs`（および必要に応じた `tests/` 配下補助モジュール）：`harness = false` のサブプロセス E2E テスト（全 8 シナリオ）

---

## 4. 統合エミュレータコア境界（`FamicomCore`：`src/core_machine.rs`）

将来の `dotrs-fc`（GUI＋Audio 版）がそのまま駆動できるよう、`FamicomCore` は端末やファイルシステムに一切依存しない以下の公開操作を提供する。

- **構築とリセット**：`FamicomCore::from_ines_bytes(rom_bytes: &[u8]) -> Result<Self, FcError>`、`power_on(&mut self)`、`soft_reset(&mut self)`、`set_pc(&mut self, addr: CpuAddr)`
- **入力更新**：`set_pad1(&mut self, state: PadButtons)`、`set_pad2(&mut self, state: PadButtons)`
- **進行制御**：
  - `step_instruction(&mut self) -> StepOutcome`：1 CPU 命令（＋割り込み／DMA ストール分の PPU 3 倍ドット＆APU サイクル同期）を実行する。
  - `step_frame(&mut self) -> FrameOutcome`：PPU が次の新規フレーム完成（VBlank 突入または Pre-render 完了の固定フレーム境界）に到達するか、`CpuRunState::Halted` になるまで決定論的に進行する（上限安全ガード `CycleQuota::MAX_CYCLES_PER_FRAME` 付き）。
- **映像・音声出力取得**：
  - `frame_buffer(&self) -> &FrameBuffer`：完成した 256×240 画面（6bit パレットインデックス列および RGB24 変換・CRC32・PPM 出力）を参照する。
  - `audio_samples(&self) -> &[i16]` / `take_audio_samples(&mut self, out: &mut Vec<i16>)`：44.1kHz 16-bit Signed Mono PCM サンプルを取り出す。
- **永続化（バッテリー SRAM ＆ クイックステート）**：
  - `has_battery(&self) -> bool`、`sram_bytes(&self) -> &[u8]`、`load_sram(&mut self, data: &[u8])`
  - `save_state(&self) -> Vec<u8>`、`load_state(&mut self, snapshot: &[u8]) -> Result<(), FcError>`

### 4-1. 64KB CPU バス配線と 2 系統 DMA ストール同期

1. **メモリマップ**：
   - `$0000..=$1FFF`：内蔵 2KB WRAM（`addr & 0x07FF` による 4 重ミラー）
   - `$2000..=$3FFF`：PPU レジスタ `$2000..=$2007`（`(addr - 0x2000) & 0x0007` の 1,024 回ミラー）
   - `$4000..=$4013`, `$4015`：APU チャンネルおよびステータスレジスタ
   - `$4014`：書き込みで OAM DMA 起動
   - `$4016`：書き込みは 1P/2P Joypad ストローブ（bit0）、読み取りは 1P シリアルデータ（下位 bit0 ＋ 上位オープンバス）
   - `$4017`：書き込みは APU フレームカウンタ制御、読み取りは 2P シリアルデータ
   - `$4018..=$401F`：APU テスト領域（通常無効・`0x00` 返却）
   - `$4020..=$FFFF`：`Cartridge`（各 Mapper の PRG-RAM `$6000..=$7FFF` および PRG-ROM／レジスタ `$8000..=$FFFF`）
2. **OAM DMA（`$4014` 書き込み）**：
   - 指定ページ `(page as u16) << 8` から 256 バイトを順次 CPU バス読み取りし、PPU の現在 `OAMADDR` を起点に `wrapping_add(1)` で Primary OAM へ書き込む。
   - CPU 累積サイクルの偶奇に応じて **`513`（偶数時）または `514`（奇数時）CPU サイクル** を消費し、その間 PPU（`× 3` ドット）・APU・Mapper サイクルを完全に同期進行させる。
3. **APU DMC サンプル DMA ストール**：
   - APU の DMC チャンネルがサンプルバッファ空に伴い `$8000..=$FFFF` から 1 バイトを自動フェッチする際、`Cartridge` から対象番地を読み出して DMC へ渡すと同時に、実機準拠の **`4` CPU サイクル** ストールを発生させ、PPU（12 ドット）と APU を同期進行させる。
4. **割り込み集約**：
   - **NMI（エッジ駆動・最優先）**：PPU VBlank NMI エッジ出力（`ppu.take_nmi()`）。
   - **IRQ（レベル駆動・`P.I == 0` 時受付）**：`apu.irq_pending() || cartridge.irq_pending()`（APU Frame IRQ、APU DMC IRQ、MMC3 スキャンライン IRQ の論理和）。

---

## 5. Ricoh 2A03 CPU 全 256 オペコード仕様（`src/cpu/`）

1. **リセット・スタック・フラグ・BCD 無効演算**
   - `power_on`：`A=0x00, X=0x00, Y=0x00, SP=0xFD, P=0x24 (I=1, U=1), cycles=7`, `PC = read_u16($FFFC)`。`soft_reset` は `A/X/Y` を維持し `SP -= 3, I = 1, cycles += 7, PC = read_u16($FFFC)`。
   - スタックは常に `$0100 | (SP as u16)` 内で折り返す。プッシュ時の `P` は `PHP`/`BRK` が `P | 0x30`、`NMI`/`IRQ` が `(P & !0x10) | 0x20`。`PLP`/`RTI` ポップ時は `(pulled & !0x10) | 0x20` に正規化する。
   - `BRK` は `PC + 2` と `P | 0x30` をプッシュし `I = 1` で `$FFFE` へ遷移（7 サイクル）。`JSR` は `PC + 2`（3 バイト目番地）をプッシュし、`RTS` はポップ値 `+ 1` へ復帰する。
   - **BCD 完全無効**：`SED`/`CLD` で `D` フラグビット自体は保持するが、`ADC` および `SBC`（`= ADC(val ^ 0xFF)`、非公式 `*RRA` / `*ISB` / `*SBC` 含む）は常に `D` フラグを無視した純 2 進加減算を行う。
2. **境界折り返しと全 256 オペコード**
   - `ZeroPageX` / `ZeroPageY` / `($zp,X)` / `($zp),Y` のポインタ加算は常にゼロページ `$0000..=$00FF` 内で折り返す（`$00FF` の上位バイトは `$0000`）。
   - 間接 `JMP ($xxFF)` は上位バイトを `$xx00` から読む NMOS 6502 ページ折り返しを再現する。
   - 条件分岐成立時は `+1` サイクル、`next_pc` と `target` の上位ページが異なる場合は `+2` サイクル。読み取り系の `AbsX` / `AbsY` / `IndY` ページ跨ぎは `+1` サイクル。
   - `0x00..=0xFF` の全 256 オペコード（公式 56 ニーモニック 151 種 ＋ 非公式 105 種：多重 `*NOP` 27 種、`*LAX`, `*SAX`, `*SBC`［`0xEB`］, `*DCP`, `*ISB`, `*SLO`, `*RLA`, `*SRE`, `*RRA`, `*ANC`, `*ALR`, `*ARR`, `*AXS`, `*XAA`, `*LAS`, `*SHA`, `*SHX`, `*SHY`, `*TAS`, および `CpuRunState::Halted { opcode, pc }` へ安全停止する `*JAM` 全 12 種）を添字ゼロ `match` で完全実装する。

---

## 6. iNES / NES 2.0 解析と主要 5 マッパー仕様（`src/cart/`）

### 6-1. ヘッダ解析とクォータ（`RomQuota`）

- `HEADER_BYTES = 16`, `TRAINER_BYTES = 512`, `PRG_BANK_16K = 16_384`, `PRG_BANK_8K = 8_192`, `CHR_BANK_8K = 8_192`, `MAX_TOTAL_FILE_BYTES = 4_194_304`（4 MiB）。
- 先頭 `b"NES\x1A"` 検証、iNES v1 末尾汚れヘッダ浄化規則（`(f7 & 0x0C) == 0` かつ byte 12..=15 に非ゼロがある場合は `f7` 上位ニブルを無視）、NES 2.0 拡張マッパー番号対応、`chr_banks == 0` 時の書き込み可能な 8KB（MMC3 でもそのままバンク切り出し可能な `FixedRam`）CHR-RAM 自動割当を行う。

### 6-2. 対応全 5 マッパー詳細仕様

1. **Mapper 0：`NROM`（`mapper_nrom.rs`）**
   - 8KB PRG-RAM（`$6000..=$7FFF`）、PRG-ROM 16KB（`$8000` と `$C000` ミラー）または 32KB 直結、CHR-ROM 8KB または CHR-RAM 8KB、ヘッダ固定ミラーリング。
2. **Mapper 1：`MMC1 / SxROM`（`mapper_mmc1.rs`）**
   - `$8000..=$FFFF` への書き込みで 5-bit 直列シフトレジスタを制御する。連続する CPU サイクルでの二重書き込み（RMW 命令のダミー書き込み）は実機仕様どおり 2 回目を無視する。
   - 書き込み値の `bit7 == 1` のとき：シフトレジスタを空にリセットし、`control |= 0x0C`（PRG モード 3：`$C000` 最終 16KB バンク固定）に設定する。
   - 5 回目の書き込み完了時、その 5 回目の書き込みアドレス `addr` の `bit14..13` に応じて内部レジスタを更新しシフトレジスタをクリアする：
     - `$8000..=$9FFF`（Control）：`bit1..0` ミラーリング（`0`: `SingleScreenLower`, `1`: `SingleScreenUpper`, `2`: `Vertical`, `3`: `Horizontal`）、`bit3..2` PRG モード（`0,1`: 32KB 切替［`prg_bank & !1`］、`2`: `$8000` 先頭 16KB 固定＋`$C000` 可変、`3`: `$8000` 可変＋`$C000` 最終 16KB 固定）、`bit4` CHR モード（`0`: 8KB 一括［`chr0 & !1`］、`1`: `$0000` 4KB=`chr0`・`$1000` 4KB=`chr1`）。
     - `$A000..=$BFFF`：`chr_bank0`（5bit）
     - `$C000..=$DFFF`：`chr_bank1`（5bit）
     - `$E000..=$FFFF`：`prg_bank`（`bit3..0` バンク番号、`bit4` PRG-RAM 無効化フラグ：`0` で有効、`1` で無効）。
3. **Mapper 2：`UxROM`（`mapper_simple.rs`）**
   - `$8000..=$FFFF` 書き込み値で `$8000..=$BFFF` の 16KB PRG バンクを切り替え、`$C000..=$FFFF` は常に最終 16KB PRG バンクに固定。8KB CHR-RAM（または CHR-ROM）＋ 8KB PRG-RAM。
4. **Mapper 3：`CNROM`（`mapper_simple.rs`）**
   - PRG-ROM は NROM と同一（16KB ミラーまたは 32KB 固定）。`$8000..=$FFFF` 書き込み値で PPU `$0000..=$1FFF` の 8KB CHR バンクを一括切り替え。
5. **Mapper 4：`MMC3 / TxROM`（`mapper_mmc3.rs`）**
   - **バンク・ミラー・RAM 保護レジスタ**：
     - `$8000..=$9FFE`（偶数）：`bank_select`（`bit2..0` = 更新対象 `R0..R7`、`bit6` = PRG モード、`bit7` = CHR A12 反転）。
     - `$8001..=$9FFF`（奇数）：選択された `R[reg]` に書き込み（`R0, R1` は 2KB 単位のため `val & 0xFE`、`R6, R7` は `val & 0x3F`）。
       - PRG 8KB×4 配置（総 8KB バンク数を `N` とする）：`bit6 == 0` のとき `[$8000: R6 % N, $A000: R7 % N, $C000: (N - 2), $E000: (N - 1)]`、`bit6 == 1` のとき `[$8000: (N - 2), $A000: R7 % N, $C000: R6 % N, $E000: (N - 1)]`。
       - CHR 1KB×8 配置：`bit7 == 0` のとき `[R0, R0+1, R1, R1+1, R2, R3, R4, R5]`、`bit7 == 1` のとき `[R2, R3, R4, R5, R0, R0+1, R1, R1+1]`（総 1KB CHR バンク数でモジュロ正規化し、CHR-RAM 8KB 時も 1KB バンク単位でそのままアドレス変換する）。
     - `$A000..=$BFFE`（偶数）：ヘッダが `FourScreen` でない場合、`bit0 == 0` で `Vertical`、`1` で `Horizontal` に動的切替。
     - `$A001..=$BFFF`（奇数）：PRG-RAM 保護（初期状態は互換性のため読み書き許可とし、明示書き込み後は `bit7 == 1` で有効、`bit6 == 1` で書き込み保護）。
   - **A12 スキャンライン IRQ カウンタ（MMC3 Rev B 標準仕様）**：
     - `$C000..=$DFFE`（偶数）：`irq_latch = val`
     - `$C001..=$DFFF`（奇数）：`irq_counter = 0; irq_reload = true`
     - `$E000..=$FFFE`（偶数）：`irq_enabled = false; irq_pending = false`（保留 IRQ 応答クリア）
     - `$E001..=$FFFF`（奇数）：`irq_enabled = true`
     - **A12 立ち上がりエッジ検出とデバウンス**：PPU バスアクセスごとに現在ドット経過とアドレス `addr` を監視し、`A12`（`(addr & 0x1000) != 0`）が **連続して `Mmc3Timing::A12_LOW_FILTER_DOTS`（例：`8`〜`12` PPU ドット）以上 `0` を維持した後の `0 → 1` 立ち上がり** で IRQ カウンタを 1 回クロックする。
     - クロック時の遷移：`if irq_counter == 0 || irq_reload { irq_counter = irq_latch; irq_reload = false; } else { irq_counter -= 1; }` を実行し、**遷移後の `irq_counter == 0 && irq_enabled` のとき `irq_pending = true`** をセットする。

---

## 7. バッテリー SRAM（`.sav`）と決定論ステートスナップショット（`.state`）

1. **バッテリー SRAM（`.sav`）**
   - iNES ヘッダの `has_battery == true` の場合、8KB PRG-RAM（`$6000..=$7FFF`）の内容を永続化対象とする。
   - `--sram <FILE>` 指定時（未指定で `play` 実行時は `<romパス拡張子置換>.sav`）に既存ファイルが存在すれば起動時に最大 8,192 バイトを読み込み、正常終了時および `ShutdownSignal` 捕捉時に一時ファイル経由または一括書き出しで保存する。
2. **クイックステートスナップショット（`.state`）**
   - フォーマット：先頭マジック `b"DFCS"`（4B）＋ フォーマット版数 `u32 = 1`（4B LE）＋ `mapper_id: u16` ＋ `prg_crc32: u32` ＋ `chr_len: u32` ＋ CPU 全レジスタ／サイクル／RunState ＋ 2KB WRAM ＋ PPU 全状態（CIRAM・Palette・OAM・Loopy・シフトレジスタ・スキャンライン／ドット・フレーム偶奇・遅延読取バッファ・Sprite0/Overflow フラグ）＋ APU 全状態（全 5ch カウンタ・フレームカウンタ・IRQ フラグ・ダウンサンプラ位相残余）＋ Joypad ラッチ状態 ＋ Mapper 固有レジスタ／PRG-RAM／CHR-RAM ＋ 末尾全体 `Crc32`（4B LE）。
   - `load_state` 時はマジック・版数・末尾 CRC32・現在ロード中 ROM の `mapper_id` / `prg_crc32` 一致をすべて検証し、1 箇所でも不一致または長さ過不足があればエミュレータ現在状態を一切破壊せず `FcError::InvalidStateData` を返す。