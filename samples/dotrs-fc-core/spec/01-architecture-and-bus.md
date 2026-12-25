# dotrs-fc-core 技術仕様書 01: アーキテクチャ・クレート境界・添字ゼロメモリ／バス・iNES 仕様

## 1. 位置づけと段階式エミュレータ全体ロードマップ

`dotrs-fc-core` は、`dotrs` v1.3 のみに依存する `#![no_std]` + `alloc`・`#![forbid(unsafe_code)]` 構成の段階式ファミリーコンピュータ（NES）エミュレータの第 1 段階（コア基盤クレート＋診断 CLI）である。後続ステップからクレート参照（`path = "../dotrs-fc-core"`, `default-features = false`）でそのまま拡張できるよう、以下の 4 段階責務境界を前提に公開トレイトとドメイン型を設計する。

| ステップ | クレート／バイナリ | 責務と到達範囲 |
| :--- | :--- | :--- |
| **`dotrs-fc-core`** | `[lib]` `dotrs_fc_core` + `[[bin]]` `dotrs-fc-core` | ドメイン値オブジェクト、添字ゼロ安全メモリ抽象、iNES v1 / NES 2.0 カートリッジ解析、`Mapper` トレイト＋Mapper 0（NROM）、`PeripheralBus` トレイト＋64KB `SystemBus`（OAM DMA フック完備）、Ricoh 2A03（非 BCD 6502）全 256 オペコード＋割り込み、診断／逆アセンブル／トレース／内蔵セルフテスト CLI |
| **`dotrs-fc-step1`** | `dotrs_fc_core` 参照 | RP2C02 PPU レジスタ（`$2000..=$2007`）、VRAM／ネームテーブル（ミラーリング連動）、パレット、CHR パターン展開、スキャンライン／ドット同期、VBlank NMI 統合、背景（BG）レンダリングとヘッドレス画面フレーム出力検証 |
| **`dotrs-fc-step2`** | コア＋PPU 拡張 | OAM 64 スプライト描画、Sprite 0 Hit、`$4014` OAM DMA 実転送、標準コントローラ入力（`$4016/$4017`）とスクリプト再生、主要マッパー拡張（MMC1 / UxROM / CNROM 等） |
| **`dotrs-fc`** | 完成統合版 | RP2A03 APU 5 チャンネル音声合成（PCM / WAV 出力）、バッテリーバックアップ PRG-RAM 保存、MMC3（スキャンライン IRQ）等の拡張、端末リアルタイム描画、将来の `dotrs-gui` / `dotrs-audio` 接続フロントエンド境界 |

---

## 2. 厳格設計原則

1. **クリーンルーム実装と著作権保護**
   - 公開ハードウェア技術仕様（MOS 6502 / Ricoh RP2A03 命令仕様および iNES / NES 2.0 フォーマット仕様）のみに基づく独自実装とし、GPL / LGPL / AGPL / MPL 等のコピーレフト由来コードの参照・混入を一切禁止する。
   - 商用 ROM および外部テスト ROM バイナリはリポジトリに一切同梱せず、すべての単体／E2E 検証は機械語バイト列から動的合成したクリーンな `.nes` イメージで完結させる。
2. **DDD 値オブジェクト設計とマジックリテラル排除**
   - 算術の単位元（`0` / `1`）を除くハードウェア固定値（メモリマップ境界、ミラーマスク、ベクタ番地、ステータスフラグビット、リセット初期値、DMA サイクル数、iNES ヘッダ定数、クォータ上限等）をロジック内へ直書きすることを禁止し、対応するドメイン型の関連定数または `enum` に集約する。
   - ファイルパス・バイト列・CLI 文字列（`&str`）は境界層（`cli.rs` / `main.rs` / `cartridge.rs`）でドメイン型へ即時変換し、コア層の公開 API に未検証の生プリミティブを露出させない。
   - コンストラクタ命名規約として、失敗しない構築のみ `new*` を用い、不変条件の検証を伴い `Result` または `Option` を返す構築は `create*` / `parse*` / `load*` / `try_*` に統一する（`fn new* -> Result` は禁止）。
3. **完全 Panic-Free・直接添字ゼロ・範囲スライスゼロ**
   - 製品コードおよび `tests/` を含む全 `.rs` ファイルで `unwrap(` / `expect(` / `panic!` / `todo!` / `unimplemented!` / `unreachable!` / `assert!` / `assert_eq!` / `assert_ne!` を一切使用しない。
   - 直接添字 `buf[i]`、範囲スライス `&s[a..b]` / `&s[a..]` / `&s[..b]`、`split_at(` / `split_at_mut(` を一切使用せず、`.get(...)` / `.get_mut(...)`・イテレータ・`dotrs::System::IO::SliceCursor`・`checked_*` / `saturating_*` / `wrapping_*` のみで境界安全に実装する。

---

## 3. クレート Feature 境界とモジュール構成

### 3-1. `[lib]` と `[[bin]]` の二層 Feature 分離（`Cargo.toml`）

- `[dependencies]`：`dotrs = { path = "../../../dotrs/crates/dotrs", default-features = false }`（外部クレート依存ゼロ）。
- `[features]`：
  - `default = ["standalone"]`
  - `standalone = ["dotrs/standalone-runtime", "dotrs/fs", "dotrs/process"]`
- `[lib]`：`name = "dotrs_fc_core"`, `path = "src/lib.rs"`, `test = false`, `doctest = false`, `bench = false`。`--no-default-features` 時も `dotrs` 常時有効 API（`System::IO::SliceCursor`、`System::IO::Hashing::Crc32` 等）と `alloc` のみでコンパイルでき、後続クレート側に `standalone-runtime` を強制しない純粋 `#![no_std]` ライブラリとする。
- `[[bin]]`：`name = "dotrs-fc-core"`, `path = "src/main.rs"`, `required-features = ["standalone"]`, `test = false`, `doctest = false`, `bench = false`。
- `[[test]]`：`name = "main"`, `path = "tests/main.rs"`, `required-features = ["standalone"]`, `harness = false`。

### 3-2. モジュール分割（`cargo fmt` 適用後 全ファイル 800 行以下厳守）

各モジュールの公開宣言は `pub use` 群（ASCII 昇順）→ `pub mod` / `mod` 群（ASCII 昇順）に整列する。

- `src/lib.rs`：`#![no_std]` / `#![forbid(unsafe_code)]`、後続ステップへ公開するコア型・トレイトの再公開
- `src/bus.rs`：`PeripheralBus` トレイト、`StubPeripherals`、64KB `SystemBus`（2KB WRAM 4 重ミラー・周辺 I/O・マッパー配線・`$4014` OAM DMA 転送）
- `src/cartridge.rs`：iNES v1 / NES 2.0 ヘッダ解析、`RomQuota` 防御、`Mapper` トレイト、`NromMapper`（Mapper 0）、動的テスト `.nes` ビルダ（`InesRomBuilder`）
- `src/cli.rs`（`standalone` 時のみ `main.rs` から使用）：CLI 引数解析、`CliCommand` ドメイン型変換、ヘルプ生成
- `src/cpu.rs`：実効アドレス解決（ページ跨ぎ・ゼロページ／スタック折り返し・間接 `JMP` ページ境界仕様）、割り込み（`RESET` / `NMI` / `IRQ` / `BRK`）、1 命令ステップ実行機
- `src/cpu_alu.rs`：公式／非公式 ALU 演算・シフト・比較・フラグ更新ロジック
- `src/domain.rs`：アドレス・レジスタ・ステータスフラグ・サイクル・ミラーリング・マッパー ID・クォータ・停止理由・`FcError` と全ハードウェア定数
- `src/main.rs`：`#![no_std]` / `#![no_main]` / `#![forbid(unsafe_code)]` / `dotrs::entry!`、ファイル入出力とサブコマンド実行制御
- `src/memory.rs`：直接添字・範囲スライスを使わない `FixedRam`・`RomBank` 安全メモリ抽象と 16 進フォーマット補助
- `src/opcode.rs`：`Mnemonic`・`AddrMode`・`0x00..=0xFF` 全 256 オペコードの網羅デコード定義
- `src/selftest.rs`：外部 ROM 不要・機械語動的生成による内蔵 6502/2A03 総合セルフテストスイート
- `src/trace.rs`：非破壊 `peek` ベースの逆アセンブラと `nestest` 互換 1 行トレース整形器
- `tests/main.rs`：`harness = false` のサブプロセス E2E テスト（全 8 シナリオ）

---

## 4. ドメイン値オブジェクトとハードウェア定数（`src/domain.rs`）

1. **アドレス・サイクル・レジスタ型**
   - `CpuAddr(u16)`：64KB CPU アドレス空間。関連定数：
     - `WRAM_START = 0x0000`, `WRAM_END = 0x1FFF`, `WRAM_MIRROR_MASK = 0x07FF`（実体 `2_048` バイト）
     - `STACK_BASE = 0x0100`
     - `PPU_REG_START = 0x2000`, `PPU_REG_END = 0x3FFF`, `PPU_REG_MASK = 0x0007`（8 レジスタのミラー）
     - `APU_IO_START = 0x4000`, `APU_IO_END = 0x4017`, `OAM_DMA_REG = 0x4014`, `APU_TEST_END = 0x401F`
     - `CART_EXP_START = 0x4020`, `PRG_RAM_START = 0x6000`, `PRG_RAM_END = 0x7FFF`
     - `PRG_ROM_START = 0x8000`, `PRG_ROM_UPPER_START = 0xC000`, `PRG_ROM_END = 0xFFFF`
     - `NMI_VECTOR = 0xFFFA`, `RESET_VECTOR = 0xFFFC`, `IRQ_VECTOR = 0xFFFE`
     - `PAGE_MASK = 0xFF00`, `OFFSET_MASK = 0x00FF`
   - `PpuAddr(u16)`：16KB PPU アドレス空間（`PATTERN_END = 0x1FFF`, `VRAM_MASK = 0x3FFF`）。
   - `CpuCycle(u64)`：累積 CPU サイクル数。関連定数：`RESET_CYCLES = 7`, `INTERRUPT_CYCLES = 7`, `OAM_DMA_BASE_CYCLES = 513`, `OAM_DMA_ODD_PENALTY = 1`, `OAM_DMA_BYTES = 256`。
   - `StatusFlags(u8)`：
     - `CARRY = 0x01`, `ZERO = 0x02`, `INTERRUPT_DISABLE = 0x04`, `DECIMAL = 0x08`, `BREAK = 0x10`, `UNUSED = 0x20`, `OVERFLOW = 0x40`, `NEGATIVE = 0x80`
     - `POWER_ON_DEFAULT = 0x24`（`INTERRUPT_DISABLE | UNUSED`）
   - `Registers`：`a: u8`, `x: u8`, `y: u8`, `sp: u8`（初期値 ` StackPointer::POWER_ON = 0xFD`）, `pc: CpuAddr`, `p: StatusFlags`。
2. **カートリッジ・実行状態・クォータ・エラー型**
   - `Mirroring`：`Horizontal` / `Vertical` / `FourScreen` / `SingleScreenLower` / `SingleScreenUpper`。
   - `InesFormatVariant`：`InesV1` / `Nes20`。
   - `MapperId(u16)`：`NROM = 0`。
   - `RomQuota`：不正・巨大ファイルによるメモリ枯渇を防ぐ上限値オブジェクト。
     - `HEADER_BYTES = 16`, `TRAINER_BYTES = 512`, `PRG_ROM_UNIT_BYTES = 16_384`, `CHR_ROM_UNIT_BYTES = 8_192`, `DEFAULT_PRG_RAM_BYTES = 8_192`, `DEFAULT_CHR_RAM_BYTES = 8_192`
     - `MAX_PRG_ROM_BYTES = 2_097_152`（2 MiB）, `MAX_CHR_ROM_BYTES = 1_048_576`（1 MiB）, `MAX_TOTAL_FILE_BYTES = 4_194_304`（4 MiB）
   - `TraceQuota`：`DEFAULT_MAX_STEPS = 10_000`, `MAX_STEPS_LIMIT = 5_000_000`, `DEFAULT_DISASM_COUNT = 32`, `MAX_DISASM_COUNT = 4_096`, `MAX_PEEK_LEN = 256`。
   - `CpuRunState`：`Running` / `Halted { opcode: u8, pc: CpuAddr }`。
   - `StopReason`：`StepLimitReached` / `CycleLimitReached` / `Halted { opcode: u8, pc: CpuAddr }`。
   - `FcError`：`InvalidHeaderMagic`, `TruncatedRom`, `QuotaExceeded`, `UnsupportedMapper(MapperId)`, `InvalidArgument`, `IoError`, `SelftestFailed(&'static str)`。

---

## 5. 添字ゼロのメモリ抽象（`src/memory.rs`）

`buf[i]` および範囲スライス `&s[a..b]` を一切使用せず、以下の型で全バイトアクセスをカプセル化する。

- `FixedRam`：`Vec<u8>` を内包し、指定サイズ（2KB WRAM、8KB PRG-RAM、8KB CHR-RAM 等）でゼロ初期化確保する。
  - `read(&self, offset: usize) -> u8`：`self.bytes.get(offset).copied().unwrap_or(0)`
  - `write(&mut self, offset: usize, val: u8)`：`if let Some(slot) = self.bytes.get_mut(offset) { *slot = val; }`
  - `as_slice(&self) -> &[u8]` / `load_prefix(&mut self, src: &[u8])`（`iter_mut().zip(src.iter())` でコピー）
- `RomBank`：不変 `Vec<u8>` を内包し、`read(&self, offset: usize) -> u8`（`.get(offset)` ベース）と `crc32(&self) -> u32`（`dotrs::System::IO::Hashing::Crc32` 使用）を提供する。

---

## 6. iNES / NES 2.0 カートリッジ解析と `Mapper` トレイト（`src/cartridge.rs`）

### 6-1. ヘッダ解析規則（`SliceCursor` ベース）

1. 入力バイト列全体の長さが `RomQuota::HEADER_BYTES`（16B）未満なら `FcError::TruncatedRom`、`RomQuota::MAX_TOTAL_FILE_BYTES` 超過なら `FcError::QuotaExceeded` を返す。
2. 先頭 4 バイトが `b"NES\x1A"` と一致しない場合は `FcError::InvalidHeaderMagic` を返す。
3. フラグ 6（`f6`）・フラグ 7（`f7`）から以下を抽出する：
   - `(f7 & 0x0C) == 0x08` の場合は `InesFormatVariant::Nes20`、それ以外は `InesFormatVariant::InesV1`。
   - ミラーリング：`f6 & 0x08 != 0` なら `FourScreen`、そうでなければ `f6 & 0x01 != 0` で `Vertical`、`0` で `Horizontal`。
   - バッテリー有無：`has_battery = (f6 & 0x02) != 0`。
   - トレーナー有無：`has_trainer = (f6 & 0x04) != 0`（512 バイト）。
   - マッパー番号：`InesV1` では `((f7 & 0xF0) | (f6 >> 4)) as u16`（ただし `InesV1` でヘッダ末尾バイト 12..=15 にゴミ文字がある古い ROM 互換のため、`(f7 & 0x0C) == 0x00` かつバイト 12..=15 がすべて `0` のときのみ `f7` 上位ニブルを採用し、ゴミがある場合は `(f6 >> 4) as u16` のみとする標準 iNES 浄化規則を適用）。`Nes20` ではバイト 8 の下位 4 ビットを上位ビット `((b8 as u16 & 0x0F) << 8)` として合成する。
   - PRG-ROM / CHR-ROM サイズ：`prg_banks == 0` は不正ヘッダとして拒否し、`RomQuota` 上限検査を行った上で、`SliceCursor` から順番に Trainer（存在時 512B）→ PRG-ROM → CHR-ROM を読み出す。残りバイトが不足している場合は `FcError::TruncatedRom` を返す。
   - `chr_banks == 0` の場合は書き込み可能な 8KB `CHR-RAM` を割り当てる。

### 6-2. 後続ステップ拡張対応 `Mapper` トレイトと `NromMapper`（Mapper 0）

```rust
pub trait Mapper {
    fn mapper_id(&self) -> MapperId;
    fn mirroring(&self) -> Mirroring;
    fn cpu_peek(&self, addr: CpuAddr) -> Option<u8>;
    fn cpu_read(&mut self, addr: CpuAddr) -> Option<u8>;
    fn cpu_write(&mut self, addr: CpuAddr, val: u8) -> bool;
    fn ppu_peek(&self, addr: PpuAddr) -> u8;
    fn ppu_read(&mut self, addr: PpuAddr) -> u8;
    fn ppu_write(&mut self, addr: PpuAddr, val: u8);
    fn tick_cpu_cycle(&mut self) {}
    fn irq_pending(&self) -> bool { false }
    fn sram_slice(&self) -> &[u8];
    fn load_sram(&mut self, data: &[u8]);
}
```

- **`NromMapper`（`MapperId::NROM = 0`）**：
  - `$6000..=$7FFF`：8KB `PRG-RAM` の読み書き（テスト ROM のステータス出力 `$6000..` やファミリーベーシック互換 RAM 領域として機能）。
  - `$8000..=$FFFF`：
    - **NROM-128（PRG-ROM 16KB）**：`((addr.raw() - 0x8000) & 0x3FFF) as usize` で `$8000..=$BFFF` と `$C000..=$FFFF` を同一 16KB バンクへミラーする。
    - **NROM-256（PRG-ROM 32KB）**：`(addr.raw() - 0x8000) as usize` で 32KB 全域へ直結する。
  - PPU `$0000..=$1FFF`：`CHR-ROM` 時は読み取り専用（書き込み無視）、`CHR-RAM` 時は読み書き両方に対応する。
  - 未対応の `MapperId`（`!= 0`）は `FcError::UnsupportedMapper(id)` を返す（`inspect` サブコマンドのみヘッダ情報の診断表示自体は未対応マッパーでも可能とするため、`InesHeader::parse` と `Cartridge::from_ines_bytes` を分離する）。

---

## 7. `PeripheralBus` トレイトと 64KB `SystemBus`（`src/bus.rs`）

### 7-1. `PeripheralBus` トレイト（Step 1 PPU・Step 2 Joypad・統合版 APU 接続境界）

ハードウェアレジスタの「副作用を伴う実バス読み取り（`read`）」と「逆アセンブラ／トレーサからの非破壊参照（`peek`）」を厳密に分離する。

```rust
pub trait PeripheralBus {
    fn ppu_peek(&self, reg_index: u8) -> u8;
    fn ppu_read(&mut self, reg_index: u8) -> u8;
    fn ppu_write(&mut self, reg_index: u8, val: u8);

    fn apu_io_peek(&self, addr: CpuAddr) -> u8;
    fn apu_io_read(&mut self, addr: CpuAddr) -> u8;
    fn apu_io_write(&mut self, addr: CpuAddr, val: u8);

    fn write_oam_dma_byte(&mut self, offset: u8, val: u8);
    fn on_cpu_cycles(&mut self, cycles: u8);
    fn take_nmi(&mut self) -> bool;
    fn irq_level(&self) -> bool;
}
```

- `StubPeripherals`（`dotrs-fc-core` 既定実装）：
  - PPU 8 レジスタのラッチ配列・APU/IO レジスタ配列・256B OAM バッファを `FixedRam` で保持し、テストから手動で NMI エッジ発火（`trigger_nmi`）および外部 IRQ ライン制御（`set_irq_line`）を行える検証フックを備える。

### 7-2. `SystemBus<P: PeripheralBus>` の 64KB メモリ配線と OAM DMA

- `$0000..=$1FFF`：内蔵 2KB WRAM（`addr & 0x07FF` による 4 重ミラーリング：`$0000`, `$0800`, `$1000`, `$1800` が同一物理 RAM を指す）。
- `$2000..=$3FFF`：`reg_index = ((addr - 0x2000) & 0x0007) as u8` に正規化して `peripherals.ppu_read` / `ppu_peek` / `ppu_write` へ委譲（1,024 回ミラーリング）。
- `$4014` 書き込み（OAM DMA 起動）：書き込まれたページ番号 `page` に対し、`((page as u16) << 8) | offset`（`offset = 0..=255`）から 256 バイトを順次読み出して `peripherals.write_oam_dma_byte` へ転送し、CPU 累積サイクルが奇数のときは `514` サイクル、偶数のときは `513` サイクルの DMA ストールサイクルを記録して `peripherals.on_cpu_cycles` と `mapper.tick_cpu_cycle` を同期進行させる。
- `$4000..=$401F`（`$4014` 書き込み以外）：`peripherals.apu_io_read` / `apu_io_peek` / `apu_io_write` へ委譲。
- `$4020..=$FFFF`：`Cartridge`（`Mapper`）へ委譲し、未マップ領域の読み取りは `0x00`（または直前オープンバス値）を返す。
- 割り込み集約：`SystemBus` は `peripherals.take_nmi()` による NMI 要求と、`peripherals.irq_level() || cartridge.irq_pending()` による IRQ レベル要求を CPU へ供給する。