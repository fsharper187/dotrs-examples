# dotrs-fc-step1 技術仕様書 01: RP2C02 PPU アーキテクチャ・クレート境界・VRAM／パレット・レジスタ仕様

## 1. 位置づけと段階式エミュレータ全体ロードマップ

`dotrs-fc-step1` は、`dotrs` v1.3 および前段の `dotrs-fc-core` のみに依存する `#![no_std]` + `alloc`・`#![forbid(unsafe_code)]` 構成の段階式ファミリーコンピュータ（NES）エミュレータの第 2 段階（RP2C02 PPU 映像基礎・VRAM／パレット・スキャンライン／VBlank NMI 同期・BG 描画クレート＋検証 CLI）である。後続ステップでのクレート参照と、CUI 完成版での単一クレート統合を見据え、以下の 5 フェーズ構成を前提に公開境界とモジュール名を設計する。

| フェーズ | サンプル／クレート | 構成と責務範囲 |
| :--- | :--- | :--- |
| **第 1 段階（済）** | `samples/dotrs-fc-core` | `[lib]` `dotrs_fc_core` + `[[bin]]` `dotrs-fc-core`。ドメイン値オブジェクト、添字ゼロ安全メモリ、iNES v1 / NES 2.0 解析、`Mapper` トレイト＋Mapper 0（NROM）、`PeripheralBus`＋64KB `SystemBus`、Ricoh 2A03 全 256 オペコード＋割り込み、CPU 診断 CLI |
| **第 2 段階（本書）** | `samples/dotrs-fc-step1` | `[lib]` `dotrs_fc_step1` + `[[bin]]` `dotrs-fc-step1`（`dotrs_fc_core` 参照）。RP2C02 PPU レジスタ（`$2000..=$2007`）、Loopy スクロール内部レジスタ（`v`/`t`/`x`/`w`）、VRAM（5 種ミラーリング連動）＋32B パレット RAM、262×341 ドット同期・奇数フレーム短縮・VBlank NMI 統合、BG 描画パイプライン、PPM `P6` 画像＆CRC32 検証 CLI |
| **第 3 段階** | `samples/dotrs-fc-step2` | `[lib]` + `[[bin]]`（`fc-core` + `step1` 参照）。OAM 64 スプライト評価・合成、Sprite 0 Hit、`$4014` OAM DMA 統合、1P/2P 標準コントローラ入力（`$4016/$4017`）とスクリプト再生、主要マッパー拡張（MMC1 / UxROM / CNROM 等） |
| **第 4 段階（CUI 統合版）** | `samples/dotrs-fc-cui` | `fc-core`〜`step2` の全モジュールを 1 クレート内に統合した単一自己完結パッケージ。RP2A03 APU 音声合成（WAV 出力）・SRAM 保存・MMC3 スキャンライン IRQ 等を加えたコマンドプロンプト／端末動作型ファミコン |
| **将来正式版** | `samples/dotrs-fc` | `dotrs-gui` および `dotrs-audio` 完成後、`dotrs-fc-cui` の単一クレート・エミュレータコアを基盤にネイティブ GUI 画面描画とリアルタイム音声出力を接続した正式サンプル |

---

## 2. 厳格設計原則

1. **クリーンルーム実装と著作権保護**
   - 公開ハードウェア技術仕様（Ricoh RP2C02 PPU タイミング・レジスタ・スクロール仕様および iNES 仕様）のみに基づく独自実装とし、GPL / LGPL / AGPL / MPL 等のコピーレフト由来コードの参照・混入を一切禁止する。
   - 商用 ROM および外部テスト ROM バイナリはリポジトリに一切同梱せず、すべての単体／E2E 検証は 6502 機械語と 2bpp CHR タイルデータから動的合成したクリーンな `.nes` イメージで完結させる。
2. **DDD 値オブジェクト設計とマジックリテラル排除**
   - 算術の単位元（`0` / `1`）を除くハードウェア固定値（PPU アドレス境界、ネームテーブル／属性オフセット、パレットミラーマスク、スキャンライン／ドット境界、Loopy ビットマスク、64 色 RGB 値、PPM ヘッダ定数、クォータ上限等）を実行ロジック内へ直書きすることを禁止し、対応するドメイン型の関連定数または `enum` に集約する。
   - ファイルパス・バイト列・CLI 文字列（`&str`）は境界層（`cli.rs` / `main.rs`）でドメイン型へ即時変換し、コア層の公開 API に未検証の生プリミティブを露出させない。
   - コンストラクタ命名規約として、失敗しない構築のみ `new*` を用い、不変条件の検証を伴い `Result` または `Option` を返す構築は `create*` / `parse*` / `load*` / `try_*` に統一する（`fn new* -> Result` は禁止）。
3. **完全 Panic-Free・直接添字ゼロ・範囲スライスゼロ・ANSI エスケープ不使用**
   - 製品コードおよび `tests/` を含む全 `.rs` ファイルで `unwrap(` / `expect(` / `panic!` / `todo!` / `unimplemented!` / `unreachable!` / `assert!` / `assert_eq!` / `assert_ne!` を一切使用しない。
   - 直接添字 `buf[i]`、範囲スライス `&s[a..b]` / `&s[a..]` / `&s[..b]`、`split_at(` / `split_at_mut(` を一切使用せず、`.get(...)` / `.get_mut(...)`・`FixedRam`・イテレータ・`SliceCursor`・`checked_*` / `saturating_*` / `wrapping_*` のみで境界安全に実装する。
   - 標準出力・標準エラー出力に ANSI カラーエスケープシーケンス（`\x1b[...`）を一切出力しない。

---

## 3. クレート Feature 境界と非衝突モジュール構成

### 3-1. `[lib]` と `[[bin]]` の二層 Feature 分離（`Cargo.toml`）

- `[dependencies]`：
  - `dotrs = { path = "../../../dotrs/crates/dotrs", default-features = false }`
  - `dotrs_fc_core = { package = "dotrs-fc-core", path = "../dotrs-fc-core", default-features = false }`（パッケージ名は `samples/dotrs-fc-core/Cargo.toml` の `[package] name` に一致させる。crates.io 外部依存ゼロ）
- `[features]`：
  - `default = ["standalone"]`
  - `standalone = ["dotrs/standalone-runtime", "dotrs/fs", "dotrs/process"]`
- `[lib]`：`name = "dotrs_fc_step1"`, `path = "src/lib.rs"`, `test = false`, `doctest = false`, `bench = false`。`--no-default-features` 時も `dotrs` 常時有効 API（`SliceCursor`, `Crc32` 等）・`dotrs_fc_core`・`alloc` のみでコンパイルでき、後続の `dotrs-fc-step2` に `standalone-runtime` を強制しない純粋 `#![no_std]` ライブラリとする。
- `[[bin]]`：`name = "dotrs-fc-step1"`, `path = "src/main.rs"`, `required-features = ["standalone"]`, `test = false`, `doctest = false`, `bench = false`。
- `[[test]]`：`name = "main"`, `path = "tests/main.rs"`, `required-features = ["standalone"]`, `harness = false`。

### 3-2. `dotrs-fc-cui` 単一クレート統合を見据えた非衝突モジュール構成（全ファイル 800 行以下厳守）

後続の `dotrs-fc-cui` で `dotrs-fc-core` のモジュール群（`bus.rs`, `cartridge.rs`, `cpu.rs`, `cpu_alu.rs`, `domain.rs`, `memory.rs`, `opcode.rs`, `selftest.rs`, `trace.rs`）と単一 `src/` へそのまま合流できるよう、ファイル名の重複を排除した以下の分割とする。各モジュールの公開宣言は `pub use` 群（ASCII 昇順）→ `pub mod` / `mod` 群（ASCII 昇順）に整列する。

- `src/lib.rs`：`#![no_std]` / `#![forbid(unsafe_code)]`、後続 `step2` へ公開する PPU・フレーム・統合マシン型の再公開
- `src/cli.rs`（`standalone` 時のみ `main.rs` から使用）：CLI 引数解析、`Step1Command` ドメイン型変換、ヘルプ生成
- `src/frame.rs`：`256×240` `FrameBuffer`、RGB24 展開、フレーム RGB CRC32、最簡素 PPM（`P6`）エンコード、32×30 プレーン ASCII 画面要約、CHR 8×8 タイル ASCII ダンプ整形
- `src/machine.rs`：`dotrs_fc_core` の CPU・64KB バス・Cartridge（PRG＋CHR-ROM/RAM＋`Mirroring`）と `Ppu` を Panic-Free で結合し、命令／フレーム単位で同期駆動する統合実行機（`Step1Machine`）
- `src/main.rs`：`#![no_std]` / `#![no_main]` / `#![forbid(unsafe_code)]` / `dotrs::entry!`、ファイル入出力とサブコマンド実行制御
- `src/ppu.rs`：262×341 スキャンライン／ドット進行、奇数フレーム Pre-render 1 ドット短縮、VBlank ＆ NMI エッジ制御、8 ドット周期 BG フェッチ＆16-bit シフトレジスタ描画パイプライン
- `src/ppu_domain.rs`：画面・タイミング定数、`PpuCtrl` / `PpuMask` / `PpuStatus` ビットフラグ、`LoopyRegisters`（`v`/`t`/`x`/`w`）、`RgbColor` と RP2C02 標準 64 色パレット表、`PpuEvent`、`Step1Quota`、`Step1Error`
- `src/ppu_regs.rs`：`$2000..=$2007` の実バス読み書き（`read` / `write`）と非破壊参照（`peek`）、`$2007` 1 バイト遅延読み取りバッファ、256B OAM RAM 保持、PPU I/O オープンバスラッチ
- `src/ppu_selftest.rs`：外部 ROM 不要・動的 `.nes` 合成による内蔵 RP2C02 PPU 総合セルフテストスイート
- `src/vram.rs`：添字ゼロ `FixedRam` ベースの内蔵 CIRAM（5 種 `Mirroring` 名前解決）と 32B パレット RAM（背景透明色ミラー規則準拠）
- `tests/main.rs`：`harness = false` のサブプロセス E2E テスト（全 8 シナリオ）

---

## 4. PPU ドメイン値オブジェクトと標準 64 色パレット（`src/ppu_domain.rs`）

1. **画面・タイミング・アドレス定数型**
   - `ScreenGeometry`：
     - `WIDTH = 256`, `HEIGHT = 240`, `PIXEL_COUNT = 61_440`, `RGB_BYTES = 184_320`
     - `TILE_COLS = 32`, `TILE_ROWS = 30`, `TILE_PIXELS = 8`
   - `PpuTiming`：
     - `DOTS_PER_CPU_CYCLE = 3`
     - `DOTS_PER_SCANLINE = 341`（`0..=340`）
     - `SCANLINES_PER_FRAME = 262`（`0..=261`）
     - `VISIBLE_SCANLINE_END = 239`, `POST_RENDER_SCANLINE = 240`, `VBLANK_SCANLINE_START = 241`, `VBLANK_SCANLINE_END = 260`, `PRE_RENDER_SCANLINE = 261`
     - `EVENT_DOT = 1`（VBlank セット／クリアの基準ドット）
     - `VISIBLE_FETCH_DOT_START = 1`, `VISIBLE_FETCH_DOT_END = 256`, `COPY_X_DOT = 257`
     - `COPY_Y_DOT_START = 280`, `COPY_Y_DOT_END = 304`
     - `PREFETCH_DOT_START = 321`, `PREFETCH_DOT_END = 336`, `ODD_SKIP_CHECK_DOT = 339`
   - `PpuMemoryMap`（`dotrs_fc_core::PpuAddr` 補助定数）：
     - `ADDR_MASK = 0x3FFF`
     - `CHR_START = 0x0000`, `CHR_TABLE1_START = 0x1000`, `CHR_END = 0x1FFF`
     - `NAMETABLE_START = 0x2000`, `NAMETABLE_END = 0x2FFF`, `NAMETABLE_MIRROR_END = 0x3EFF`
     - `PALETTE_START = 0x3F00`, `PALETTE_END = 0x3FFF`, `PALETTE_MASK = 0x001F`
     - `NAMETABLE_PAGE_BYTES = 1_024`, `CIRAM_STD_BYTES = 2_048`, `CIRAM_FOUR_SCREEN_BYTES = 4_096`, `PALETTE_RAM_BYTES = 32`, `OAM_BYTES = 256`
     - `ATTR_OFFSET_IN_NT = 0x03C0`, `CHR_TILE_BYTES = 16`, `CHR_PLANE_BYTES = 8`, `TILES_PER_PATTERN_TABLE = 256`
2. **レジスタフラグ・Loopy アドレス型**
   - `PpuCtrl(u8)`（`$2000`）：
     - `NAMETABLE_BITS = 0x03`, `VRAM_INC_32 = 0x04`, `SPRITE_TABLE_UPPER = 0x08`, `BG_TABLE_UPPER = 0x10`, `SPRITE_SIZE_8X16 = 0x20`, `MASTER_SLAVE = 0x40`, `NMI_ENABLE = 0x80`
     - `vram_step(self) -> u16`：`VRAM_INC_32` が立っていれば `32`、そうでなければ `1`。
     - `bg_pattern_base(self) -> u16`：`BG_TABLE_UPPER` が立っていれば `0x1000`、そうでなければ `0x0000`。
   - `PpuMask(u8)`（`$2001`）：
     - `GREYSCALE = 0x01`, `SHOW_BG_LEFT8 = 0x02`, `SHOW_SPRITES_LEFT8 = 0x04`, `SHOW_BG = 0x08`, `SHOW_SPRITES = 0x10`, `EMPHASIS_BITS = 0xE0`
     - `rendering_enabled(self) -> bool`：`(self.0 & (Self::SHOW_BG | Self::SHOW_SPRITES)) != 0`
     - `color_mask(self) -> u8`：`GREYSCALE` 有効時は `0x30`、無効時は `0x3F`。
   - `PpuStatus(u8)`（`$2002`）：
     - `OPEN_BUS_MASK = 0x1F`, `SPRITE_OVERFLOW = 0x20`, `SPRITE_ZERO_HIT = 0x40`, `VBLANK = 0x80`
   - `LoopyRegisters`：
     - `v: u16`（15-bit 現在 VRAM アドレス、マスク `0x7FFF`）
     - `t: u16`（15-bit 一時 VRAM アドレス、マスク `0x7FFF`）
     - `x: u8`（3-bit 微細 X スクロール、マスク `0x07`）
     - `w: bool`（書き込みトグル：`false` = 1 回目、`true` = 2 回目）
     - 関連ビットマスク定数：`COARSE_X_MASK = 0x001F`, `COARSE_Y_MASK = 0x03E0`, `NT_H_BIT = 0x0400`, `NT_V_BIT = 0x0800`, `NT_BOTH_MASK = 0x0C00`, `FINE_Y_MASK = 0x7000`, `HORIZ_BITS = 0x041F`, `VERT_BITS = 0x7BE0`, `MAX_COARSE_TILE = 31`, `LAST_VISIBLE_TILE_ROW = 29`。
3. **RP2C02 標準 64 色 RGB24 パレット（`NesSystemPalette`）**
   - `RgbColor { r: u8, g: u8, b: u8 }` を定義し、`NesSystemPalette::lookup(nes_color: u8) -> RgbColor` は `nes_color & 0x3F`（`0x00..=0x3F`）に対する直接添字なしの網羅 `match`（または `.get(...)`）で以下の確定 2C02 NTSC RGB24 値を返す。
     - `0x00..=0x0F`: `(0x62,0x62,0x62)`, `(0x00,0x1F,0xB2)`, `(0x24,0x04,0xC8)`, `(0x52,0x00,0xB2)`, `(0x73,0x00,0x76)`, `(0x80,0x00,0x24)`, `(0x73,0x0B,0x00)`, `(0x52,0x28,0x00)`, `(0x24,0x44,0x00)`, `(0x00,0x57,0x00)`, `(0x00,0x5C,0x00)`, `(0x00,0x53,0x24)`, `(0x00,0x3C,0x76)`, `(0x00,0x00,0x00)`, `(0x00,0x00,0x00)`, `(0x00,0x00,0x00)`
     - `0x10..=0x1F`: `(0xAB,0xAB,0xAB)`, `(0x0D,0x57,0xFF)`, `(0x4B,0x30,0xFF)`, `(0x8A,0x13,0xFF)`, `(0xBC,0x08,0xD6)`, `(0xD2,0x12,0x69)`, `(0xC7,0x2E,0x00)`, `(0x9D,0x54,0x00)`, `(0x60,0x7B,0x00)`, `(0x20,0x98,0x00)`, `(0x00,0xA3,0x00)`, `(0x00,0x99,0x42)`, `(0x00,0x7D,0xB4)`, `(0x00,0x00,0x00)`, `(0x00,0x00,0x00)`, `(0x00,0x00,0x00)`
     - `0x20..=0x2F`: `(0xFF,0xFF,0xFF)`, `(0x53,0xAE,0xFF)`, `(0x90,0x85,0xFF)`, `(0xD3,0x65,0xFF)`, `(0xFF,0x57,0xFF)`, `(0xFF,0x5D,0xCF)`, `(0xFF,0x77,0x57)`, `(0xFA,0x9E,0x00)`, `(0xBD,0xC7,0x00)`, `(0x7A,0xE7,0x00)`, `(0x43,0xF6,0x11)`, `(0x26,0xEF,0x7E)`, `(0x2C,0xD5,0xF6)`, `(0x4E,0x4E,0x4E)`, `(0x00,0x00,0x00)`, `(0x00,0x00,0x00)`
     - `0x30..=0x3F`: `(0xFF,0xFF,0xFF)`, `(0xB6,0xE1,0xFF)`, `(0xCE,0xD1,0xFF)`, `(0xE9,0xC3,0xFF)`, `(0xFF,0xBC,0xFF)`, `(0xFF,0xBD,0xF4)`, `(0xFF,0xC6,0xC3)`, `(0xFF,0xD5,0x9A)`, `(0xE9,0xE6,0x81)`, `(0xCE,0xF4,0x81)`, `(0xB6,0xFB,0x9A)`, `(0xA9,0xFA,0xC3)`, `(0xA9,0xF0,0xF4)`, `(0xB8,0xB8,0xB8)`, `(0x00,0x00,0x00)`, `(0x00,0x00,0x00)`
4. **実行クォータとエラー型**
   - `Step1Quota`：
     - `DEFAULT_RENDER_FRAMES = 1`, `MAX_RENDER_FRAMES = 3_600`
     - `MAX_CPU_STEPS_PER_FRAME = 100_000`（JAM 異常等での無限ループ防止安全弁）
     - `DEFAULT_TRACE_STEPS = 2_000`, `MAX_TRACE_STEPS = 1_000_000`
   - `Step1Error`：`Core(FcError)`, `InvalidArgument`, `QuotaExceeded`, `IoError`, `SelftestFailed(&'static str)`。

---

## 5. 内蔵 VRAM（CIRAM ミラーリング）とパレット RAM 仕様（`src/vram.rs`）

`dotrs_fc_core::FixedRam` を用いて直接添字ゼロで実装する。

1. **ネームテーブル CIRAM（`$2000..=$3EFF`）**
   - `ciram: FixedRam` を `CIRAM_FOUR_SCREEN_BYTES`（`4,096`B）で確保する。
   - `$3000..=$3EFF` は `nt_addr = (raw_addr & 0x2FFF)` により `$2000..=$2EFF` へ正規化する。
   - 論理ネームテーブル番号 `table = ((nt_addr - 0x2000) >> 10) & 0x03`（`0..=3`）とページ内オフセット `offset = (nt_addr & 0x03FF) as usize`（`0..=1023`）に対し、カートリッジの現在の `Mirroring` に従って物理 CIRAM オフセットを解決する：
     - `Mirroring::Horizontal`：`table` `0, 1` → Page `0`（`offset`）、`table` `2, 3` → Page `1`（`1024 + offset`）
     - `Mirroring::Vertical`：`table` `0, 2` → Page `0`（`offset`）、`table` `1, 3` → Page `1`（`1024 + offset`）
     - `Mirroring::SingleScreenLower`：全 `table` → Page `0`（`offset`）
     - `Mirroring::SingleScreenUpper`：全 `table` → Page `1`（`1024 + offset`）
     - `Mirroring::FourScreen`：`table` `0..=3` → Page `table`（`(table as usize) * 1024 + offset`）
2. **パレット RAM（`$3F00..=$3FFF`）**
   - `palette: FixedRam` を `PALETTE_RAM_BYTES`（`32`B）で確保する。
   - アドレス正規化：`raw_idx = ((raw_addr - 0x3F00) & 0x001F) as usize`。
   - **背景透明色折り返しミラー規則**：`(raw_idx & 0x13) == 0x10`（すなわち `0x10`, `0x14`, `0x18`, `0x1C` ＝ `$3F10`, `$3F14`, `$3F18`, `$3F1C`）のとき、物理インデックスを `raw_idx & 0x0F`（`0x00`, `0x04`, `0x08`, `0x0C` ＝ `$3F00`, `$3F04`, `$3F08`, `$3F0C`）へ折り返して読み書きする。それ以外のスプライト固有色（`0x11..=0x13`, `0x15..=0x17`, `0x19..=0x1B`, `0x1D..=0x1F`）は独立スロットとして保持する。
   - パレット書き込み時は `val & 0x3F` の 6-bit カラー値を格納する。

---

## 6. RP2C02 レジスタ（`$2000..=$2007`）と Loopy 遷移規則（`src/ppu_regs.rs`）

CPU バスからのレジスタ番号は `reg_index = ((cpu_addr - 0x2000) & 0x0007) as u8`（`0..=7`）に正規化される。実バスアクセス（`read` / `write`）と非破壊診断アクセス（`peek`）を厳密に分離する。

- **I/O オープンバスラッチ（`io_latch: u8`）**：
  - 任意の PPU レジスタ（`0..=7`）への `write` 時、まず `io_latch = val` に更新する。
  - 書き込み専用レジスタ（`0`, `1`, `3`, `5`, `6`）に対する `read` / `peek` は現在の `io_latch` を返す。
- **`0`（`$2000` `PPUCTRL`, Write-only）**：
  - 変更前の `prev_nmi = self.ctrl.nmi_enabled()` を記録し、`self.ctrl = PpuCtrl(val)` に更新する。
  - `loopy.t = (loopy.t & !0x0C00) | (((val as u16) & 0x03) << 10)`（ベースネームテーブル 2-bit 更新）。
  - **VBlank 中 NMI 即時エッジ発火**：`self.status.vblank()` が `true` の期間中に `!prev_nmi && self.ctrl.nmi_enabled()`（`0` → `1` 立ち上がり）が発生した場合、`nmi_pending = true` をセットする。
- **`1`（`$2001` `PPUMASK`, Write-only）**：`self.mask = PpuMask(val)`。
- **`2`（`$2002` `PPUSTATUS`, Read-only）**：
  - 返却値 `ret = (self.status.raw() & 0xE0) | (self.io_latch & 0x1F)`。
  - `peek(2)` は副作用なしで `ret` を返す。
  - `read(2)` は `self.status.set_vblank(false)`（VBlank ビットクリア）、`self.loopy.w = false`（書き込みトグルリセット）、`self.io_latch = ret` を実行して `ret` を返す。
- **`3`（`$2003` `OAMADDR`, Write-only）**：`self.oam_addr = val`。
- **`4`（`$2004` `OAMDATA`, Read/Write）**：
  - `peek(4)`：`oam.read(usize::from(self.oam_addr))` を返す。
  - `read(4)`：同値を読み出して `self.io_latch` を更新し返却する。
  - `write(4, val)`：`oam.write(usize::from(self.oam_addr), val)` し、`self.oam_addr = self.oam_addr.wrapping_add(1)`。
  - `$4014` OAM DMA からの転送時は `(self.oam_addr.wrapping_add(offset))` 番地（通常 `oam_addr == 0` のため `offset` そのまま）へ 256 バイト書き込むフックを提供する。
- **`5`（`$2005` `PPUSCROLL`, Write-only × 2）**：
  - `loopy.w == false`（1 回目）：
    - `loopy.t = (loopy.t & !0x001F) | ((val as u16) >> 3)`
    - `loopy.x = val & 0x07`
    - `loopy.w = true`
  - `loopy.w == true`（2 回目）：
    - `loopy.t = (loopy.t & !0x73E0) | (((val as u16) & 0x07) << 12) | (((val as u16) & 0xF8) << 2)`
    - `loopy.w = false`
- **`6`（`$2006` `PPUADDR`, Write-only × 2）**：
  - `loopy.w == false`（1 回目）：
    - `loopy.t = (loopy.t & 0x00FF) | (((val as u16) & 0x3F) << 8)`（bit 14 は `0` クリア）
    - `loopy.w = true`
  - `loopy.w == true`（2 回目）：
    - `loopy.t = (loopy.t & 0xFF00) | (val as u16)`
    - `loopy.v = loopy.t`
    - `loopy.w = false`
- **`7`（`$2007` `PPUDATA`, Read/Write）**：
  - アクセス番地 `addr = loopy.v & 0x3FFF`。
  - **`read(7)`**：
    - `addr <= 0x3EFF`（CHR またはネームテーブル領域）：現在の `read_buffer` を返却値 `ret` とし、PPU バス（`$0000..=$1FFF` はカートリッジ `Mapper::ppu_read`、`$2000..=$3EFF` は CIRAM）から新しく読み出したバイトで `read_buffer` を更新する。
    - `addr >= 0x3F00`（パレット領域）：パレット RAM から読み出した 6-bit 値に `mask.color_mask()`（通常 `0x3F`、グレースケール時 `0x30`）を適用し、`(pal_val & mask.color_mask()) | (self.io_latch & 0xC0)` を即時返却値 `ret` とする。同時に `read_buffer` には裏のミラー VRAM 番地 `addr & 0x2FFF`（CIRAM）の値を格納する。
    - 読み取り後、`loopy.v = loopy.v.wrapping_add(ctrl.vram_step()) & 0x7FFF`、`self.io_latch = ret` として `ret` を返す。
  - **`peek(7)`**：`loopy.v`・`read_buffer`・`io_latch` を一切変更せず、`addr >= 0x3F00` なら `(pal_val & mask.color_mask()) | (self.io_latch & 0xC0)`、それ以外なら現在の `read_buffer` を返す。
  - **`write(7, val)`**：`addr <= 0x1FFF` ならカートリッジ `Mapper::ppu_write`、`0x2000..=0x3EFF` なら CIRAM、`0x3F00..=0x3FFF` ならパレット RAM へ `val` を書き込み、`loopy.v = loopy.v.wrapping_add(ctrl.vram_step()) & 0x7FFF`。