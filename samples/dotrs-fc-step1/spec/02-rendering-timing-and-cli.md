# dotrs-fc-step1 技術仕様書 02: ドット／スキャンライン同期 BG 描画・統合マシン・CLI・E2E 検証仕様

## 1. 262×341 ドット／スキャンライン同期と BG 描画パイプライン（`src/ppu.rs`）

### 1-1. CPU–PPU サイクル同期とフレーム境界

- NTSC タイミング比率に従い、CPU が `1` サイクル進行するごとに PPU を `PpuTiming::DOTS_PER_CPU_CYCLE`（`3` ドット）進行させる。
- 各 PPU ステップでは現在の `(scanline, dot)`（初期値 `(0, 0)`、`frame_count = 0`）に応じた処理を実行した後、次ドットへ進める：
  - **奇数フレーム Pre-render 短縮（実機 RP2C02 仕様）**：`scanline == 261`（Pre-render）かつ `dot == 339` の処理完了時点で、`mask.rendering_enabled()` が `true` かつ `(frame_count & 1) == 1`（奇数フレーム）の場合は、`dot = 340` をスキップして直ちに `scanline = 0`, `dot = 0`, `frame_count += 1`, `frame_complete = true` へ遷移する（偶数フレームは `89,342` PPU ドット、レンダリング有効時の奇数フレームは `89,341` PPU ドット）。
  - 通常進行：`dot < 340` なら `dot += 1`、`dot == 340` なら `dot = 0` とし、`scanline < 261` なら `scanline += 1`、`scanline == 261` なら `scanline = 0`, `frame_count += 1`, `frame_complete = true` とする。

### 1-2. VBlank フラグと NMI エッジ生成

- **スキャンライン `241`, ドット `1`（VBlank 開始）**：
  - `status.set_vblank(true)` をセットする。
  - `ctrl.nmi_enabled()` が `true` であれば `nmi_pending = true` をセットする。
- **Pre-render スキャンライン `261`, ドット `1`（フレーム開始前クリア）**：
  - `status.set_vblank(false)`、`status.set_sprite_zero_hit(false)`、`status.set_sprite_overflow(false)` をクリアする。
- `take_nmi(&mut self) -> bool`：`nmi_pending` が `true` なら `false` に落として `true` を返し、CPU の NMI 割り込み（ベクタ `$FFFA`）を発火させる。

### 1-3. Loopy アドレス更新規則（ラスタ分割スクロール対応）

`mask.rendering_enabled()` が `true` の間に限り、可視スキャンライン（`0..=239`）および Pre-render スキャンライン（`261`）で以下の Loopy 更新を行う。

1. **水平タイル増分 `inc_x(&mut v)`**（ドット `8, 16, ..., 256` および次ライン先読みドット `328, 336` の末尾で実行）：
   - `(v & 0x001F) == 31` のとき：`v = (v & !0x001F) ^ 0x0400`（Coarse X を `0` に戻し、水平ネームテーブル bit 10 を反転）。
   - それ以外：`v = v.wrapping_add(1)`。
2. **垂直ライン増分 `inc_y(&mut v)`**（ドット `256` の末尾で実行）：
   - `(v & 0x7000) != 0x7000`（Fine Y `< 7`）のとき：`v = v.wrapping_add(0x1000)`。
   - Fine Y `== 7` のとき：
     - `v &= !0x7000`（Fine Y を `0` にクリア）。
     - `coarse_y = (v & 0x03E0) >> 5` を取り出す。
     - `coarse_y == 29` なら `coarse_y = 0` とし `v ^= 0x0800`（画面縦 30 行境界で垂直ネームテーブル bit 11 を反転）。
     - `coarse_y == 31` ならネームテーブル反転なしで `coarse_y = 0` とする。
     - それ以外は `coarse_y += 1`。
     - `v = (v & !0x03E0) | (coarse_y << 5)`。
3. **水平スクロール復帰 `copy_x(&mut v, t)`**（ドット `257` で実行）：
   - `v = (v & !0x041F) | (t & 0x041F)`。
4. **垂直スクロール復帰 `copy_y(&mut v, t)`**（Pre-render スキャンライン `261` のドット `280..=304` で毎ドット実行）：
   - `v = (v & !0x7BE0) | (t & 0x7BE0)`。

### 1-4. 8 ドット周期フェッチと 16-bit BG シフトレジスタ描画（1px ズレなし厳密順序）

PPU は以下の 4 本の 16-bit シフトレジスタと次タイル用一時ラッチ（`next_tile_id`, `next_attr_pal`, `next_pat_lo`, `next_pat_hi`）を持つ。
- `bg_shift_pat_lo: u16`, `bg_shift_pat_hi: u16`
- `bg_shift_attr_lo: u16`, `bg_shift_attr_hi: u16`

可視スキャンライン（`0..=239`）および Pre-render スキャンライン（`261`）における各ドット `dot` の動作順序は以下のとおりとする。

1. **可視ピクセル出力（`scanline <= 239` かつ `1 <= dot && dot <= 256` の先頭で実行）**：
   - 画面座標を `px = (dot - 1) as usize`, `py = scanline as usize` とする。
   - `mask.show_bg()` が `true`、かつ（`px >= 8` または `mask.show_bg_left8()` が `true`）の場合：
     - ビット選択位置 `bit = 15 - (loopy.x & 0x07)`。
     - `p0 = ((bg_shift_pat_lo >> bit) & 1) as u8`
     - `p1 = ((bg_shift_pat_hi >> bit) & 1) as u8`
     - `pixel_pat = (p1 << 1) | p0`（`0..=3`）
     - `a0 = ((bg_shift_attr_lo >> bit) & 1) as u8`
     - `a1 = ((bg_shift_attr_hi >> bit) & 1) as u8`
     - `palette_idx = (a1 << 1) | a0`（`0..=3`）
     - `palette_offset = if pixel_pat == 0 { 0x00 } else { (palette_idx << 2) | pixel_pat }`
     - パレット RAM の `palette_offset` から 6-bit カラーを読み出し、`mask.color_mask()` を適用した値を `frame_buffer` の `(px, py)` へ書き込む。
   - `mask.show_bg()` が `false` または左端 8px クリップ対象の場合：
     - `!mask.rendering_enabled()` かつ `(loopy.v & 0x3FFF) >= 0x3F00` のときは `loopy.v & 0x1F` のパレット色、それ以外はユニバーサル背景色（パレットオフセット `0x00` ＝ `$3F00`）に `mask.color_mask()` を適用して `(px, py)` へ書き込む。
2. **シフトレジスタ左シフトと 8 ドット周期フェッチ（`mask.rendering_enabled()` が `true` のときのみ実行）**：
   - `(1 <= dot && dot <= 256) || (321 <= dot && dot <= 336)` の場合：
     - ピクセル出力の**直後**（Pre-render や `321..=336` では先頭）に、4 本のシフトレジスタすべてを 1 ビット左シフト（`<<= 1`）する。
     - `dot & 0x07`（`1..=7, 0`）に応じて次タイルデータをフェッチする：
       - `dot % 8 == 2`（NT フェッチ）：`nt_addr = 0x2000 | (loopy.v & 0x0FFF)` から `next_tile_id` を読む。
       - `dot % 8 == 4`（AT フェッチ）：`at_addr = 0x23C0 | (loopy.v & 0x0C00) | ((loopy.v >> 4) & 0x38) | ((loopy.v >> 2) & 0x07)` から属性バイト `at_byte` を読み、`shift = (((loopy.v >> 4) & 0x04) | (loopy.v & 0x02)) as u8` により `next_attr_pal = (at_byte >> shift) & 0x03` を抽出する。
       - `dot % 8 == 6`（BG LSB フェッチ）：`pat_addr = ctrl.bg_pattern_base() | ((next_tile_id as u16) << 4) | ((loopy.v >> 12) & 0x07)` からカートリッジ CHR の `next_pat_lo` を読む。
       - `dot % 8 == 0`（BG MSB フェッチ＆シフトレジスタ下位 8-bit リロード＆`inc_x`）：`pat_addr + 8` からカートリッジ CHR の `next_pat_hi` を読み、今まさに 8 回左シフトされて空いた下位 8-bit（`0x00FF`）へ以下をロードする：
         - `bg_shift_pat_lo = (bg_shift_pat_lo & 0xFF00) | (next_pat_lo as u16)`
         - `bg_shift_pat_hi = (bg_shift_pat_hi & 0xFF00) | (next_pat_hi as u16)`
         - `attr_lo_byte = if (next_attr_pal & 0x01) != 0 { 0xFF } else { 0x00 }`
         - `attr_hi_byte = if (next_attr_pal & 0x02) != 0 { 0xFF } else { 0x00 }`
         - `bg_shift_attr_lo = (bg_shift_attr_lo & 0xFF00) | attr_lo_byte`
         - `bg_shift_attr_hi = (bg_shift_attr_hi & 0xFF00) | attr_hi_byte`
         - リロード後、`inc_x(&mut loopy.v)`（さらに `dot == 256` なら続けて `inc_y(&mut loopy.v)`）を実行する。
   - `dot == 257`：`copy_x(&mut loopy.v, loopy.t)` を実行する。
   - `scanline == 261` かつ `280 <= dot && dot <= 304`：`copy_y(&mut loopy.v, loopy.t)` を実行する。

---

## 2. `dotrs_fc_core` との Panic-Free 統合マシン配線（`src/machine.rs`）

- `Step1Machine` は `dotrs_fc_core` の `Cpu`・64KB バス（2KB WRAM 4 重ミラー・`$2000..=$3FFF` PPU レジスタミラー・`$4014` OAM DMA・`$4020..=$FFFF` カートリッジ PRG）・`Mapper`（PRG-ROM/RAM, CHR-ROM/RAM, `Mirroring`）と `Ppu` を結合する。
- CPU 側の PRG アクセスと PPU 側の CHR／`Mirroring` アクセスは同時に競合しないため、`Rc<RefCell<...>>` を用いる場合もパニックし得る `.borrow()` / `.borrow_mut()` は一切使用せず、`.try_borrow()` / `.try_borrow_mut()` のみで安全にアクセスする Panic-Free 共有ラッパ（または `Step1Peripherals` アダプタ）を介して `dotrs_fc_core::SystemBus` および `dotrs_fc_core::Cpu` と接続する。
- 原則として `samples/dotrs-fc-core` は無変更のままライブラリ参照する（万一 `dotrs-fc-core` 側に `SystemBus` へのカスタム `Mapper` 注入コンストラクタ等の後方互換メソッド追加が必要な場合のみ、既存公開 API と既存テストを一切壊さない純粋追加のみを許容する）。
- リセット初期化（`RESET` ベクタ読み込み、初期 `7` CPU サイクル＝`21` PPU ドット同期進行）をサポートし、`step_instruction()`（1 CPU 命令＋対応 PPU ドット進行）および `run_frames(count)`（指定フレーム完了まで実行、ただし JAM 停止または `Step1Quota::MAX_CPU_STEPS_PER_FRAME` 到達時は安全停止）を提供する。

---

## 3. 最簡素フレーム出力（PPM `P6`・CRC32・プレーン ASCII）仕様（`src/frame.rs`）

1. **PPM `P6` バイナリ画像出力**
   - 固定 15 バイトヘッダ `b"P6\n256 240\n255\n"` に続けて、`y = 0..240`、`x = 0..256` の順で `NesSystemPalette::lookup(color_idx)` の `r, g, b` 3 バイトを連結した計 `184,335` バイト（ヘッダ `15`B ＋ RGB ペイロード `184,320`B）を生成する。
2. **フレーム RGB CRC32**
   - `184,320` バイトの RGB24 ペイロードに対して `dotrs::System::IO::Hashing::Crc32` を計算し、8 桁大文字 16 進文字列（例：`rgb_crc32=A1B2C3D4`）として出力する。
3. **プレーン ASCII 画面要約（`--ascii` 指定時、ANSI エスケープ完全不使用）**
   - `256×240` 画面を `8×8` ピクセル単位（`32` 列 × `30` 行）に集約し、各 `8×8` ブロックの平均輝度 `luma = ((77 * r_sum + 150 * g_sum + 29 * b_sum) / (64 * 256))`（`0..=255`）を算出する。
   - ブロック内全 64 ピクセルの輝度が `0`（黒背景）の場合は `.`、それ以外は平均輝度段階に応じた純粋半角 ASCII 文字（`1..=63` → `:`, `64..=127` → `+`, `128..=191` → `#`, `192..=255` → `@`）へ変換し、`+--------------------------------+` の外枠付き 32×30 グリッドとして整形する。
4. **CHR 8×8 タイル ASCII ダンプ（`chr-dump` 用）**
   - 指定パターンテーブル（`0`: `$0000`, `1`: `$1000`）の指定タイル番号（`0..=255`）の 16 バイト（低位プレーン 8B ＋ 高位プレーン 8B）から `8×8` の 2-bit 値を展開し、`0` → `.`, `1` → `1`, `2` → `2`, `3` → `3` の 8 文字×8 行で出力する。

---

## 4. CLI サブコマンド仕様（`src/cli.rs` / `src/main.rs`）

1. **`dotrs-fc-step1 --help`**（`-h` / `help`）
   - サブコマンド・オプション一覧を標準出力へ表示し、終了コード `0` で終了する。
2. **`dotrs-fc-step1 render --rom <FILE> [--frames <1..3600>] [--out <FILE.ppm>] [--ascii]`**
   - 指定 `.nes` をロードしてリセットし、`--frames`（既定 `1`）フレーム完了（または CPU `Halted`）まで実行する。
   - 標準出力へ以下の決定論的キー付きサマリを出力する：
     ```text
     frames_completed=1
     cpu_cycles=29781
     scanline=0
     dot=0
     v=2000
     t=2000
     fine_x=0
     w=0
     ppuctrl=90
     ppumask=0E
     ppustatus=00
     rgb_crc32=XXXXXXXX
     ```
   - `--out <FILE.ppm>` 指定時は最終フレームを PPM `P6` 形式（`184,335` バイト）で書き出し、`ppm_written=<FILE.ppm>` と `ppm_bytes=184335` を出力する。
   - `--ascii` 指定時は `ascii_preview:` に続けて 32×30 プレーン ASCII グリッドを出力する。
3. **`dotrs-fc-step1 trace-ppu --rom <FILE> [--max-steps <1..1000000>] [--events-only]`**
   - `--max-steps`（既定 `2000`）命令まで CPU＋PPU を実行する。
   - 通常時は各ステップの PC・命令・PPU `(scanline, dot)`・Loopy `(v, t, x, w)` を出力し、`--events-only` 指定時は PPU レジスタアクセス（`$2000..=$2007`）、VBlank 開始／終了、NMI 発火、奇数フレーム 1 ドットスキップ発生時のみイベント行（例：`EVENT VBLANK_SET frame=0 scanline=241 dot=1 nmi=true`、`EVENT NMI_TAKEN pc=...`、`EVENT ODD_FRAME_SKIP frame=1`）を出力し、最後に最終状態サマリを出力する。
4. **`dotrs-fc-step1 chr-dump --rom <FILE> [--table <0|1>] [--tile <0..255>] [--frames <0..3600>]`**
   - `--frames`（既定 `0`、CHR-RAM 動的書き込み後のダンプ時は `1` 以上を指定可能）実行後、指定パターンテーブル（既定 `0`）・タイル番号（既定 `0`）の 8×8 2bpp パターンを `tile=0xXX table=T` ヘッダと 8 行の `.123` 文字列で出力する。
5. **`dotrs-fc-step1 selftest`**
   - 内蔵 PPU 総合セルフテストスイート（`src/ppu_selftest.rs`：Loopy `$2000/$2005/$2006/$2002` ビット遷移、5 種ミラーリング、パレット背景透明色ミラー、`$2007` 1 バイト遅延 vs パレット即時読み取り、VBlank NMI 発火＆VBlank 中 `$2000` bit7 立ち上げ即時 NMI、奇数フレーム 1 ドット短縮、BG タイル＋属性クアドラント描画、ラスタ分割スクロール）を実行し、全項目 PASS 時に `selftest=PASS` と件数を出力して終了コード `0` で終了する。
- **異常系防御**：未知サブコマンド、引数欠落、範囲外数値、存在しないファイル、不正 iNES ヘッダ、クォータ超過、未対応マッパー番号では標準エラーへ明瞭な理由を出力して非 `0` 終了コードで安全に終了する。

---

## 5. 同梱サブプロセス E2E テスト仕様（`tests/main.rs`）

`harness = false`・`#![no_std]`・`#![no_main]`・`#![forbid(unsafe_code)]` で実装し、3 段バイナリパス解決（`DOTRS_FC_STEP1_BIN` → `CARGO_BIN_EXE_dotrs-fc-step1` → `current_exe()` 相対探索）と `TempDirectory` 上での動的 `.nes` 合成（外部 ROM 同梱ゼロ）により以下の全 8 シナリオを検証する。

1. **CLI ヘルプと異常系防御**：`--help` の終了コード `0` 確認、および未知フラグ・範囲外 `--frames`・不正 iNES マジック・未対応マッパー ROM に対する安全な非 `0` 終了確認。
2. **`selftest` 完走検証**：`dotrs-fc-step1 selftest` が `selftest=PASS` を出力して終了コード `0` で完走すること。
3. **`chr-dump` による 2bpp タイル展開検証**：既知ビットパターンの 8×8 タイルを持つ CHR-ROM `.nes` を動的生成し、`chr-dump --table 0 --tile 1` の 8 行出力が期待どおり `.`, `1`, `2`, `3` に展開されること。
4. **`$2007` 1 バイト遅延読み取り・パレット即時読み取り・背景透明色ミラー検証**：6502 プログラムから `$2006/$2007` でネームテーブルとパレット（`$3F00`, `$3F10` 等）を読み書きし、結果を `$6000..` 等または描画色に反映する動的 ROM を実行して、VRAM 読み取りの 1 バイト遅延・`$3F00+` 即時返却・`$3F10 -> $3F00` 折り返しが実機仕様どおり機能すること。
5. **`Horizontal` / `Vertical` ミラーリング差異検証**：`$2000`（NT0）と `$2400`（NT1）と `$2800`（NT2）へ異なるタイルを配置する同一 PRG/CHR プログラムに対し、iNES ヘッダを `Horizontal` にした ROM と `Vertical` にした ROM で `render` を実行し、ミラー折り返しと `rgb_crc32` が仕様どおり異なる期待値になること。
6. **CHR-RAM 動的タイル転送＋BG 描画＋PPM `P6` ファイル生成検証**：`chr_banks == 0`（8KB CHR-RAM）の `.nes` 上で CPU が `$2006/$2007` 経由でタイルパターン・ネームテーブル・属性テーブル・パレットを書き込み BG 表示を有効化する ROM を `render --frames 2 --out out.ppm --ascii` で実行し、`out.ppm` が厳密に `184,335` バイト（先頭 `"P6\n256 240\n255\n"`）で生成され、指定ピクセル座標の RGB 値・`rgb_crc32`・`--ascii` 出力（ANSI エスケープ非混入）が期待値と一致すること。
7. **VBlank NMI 発火と奇数フレーム 1 ドット短縮検証**：NMI ベクタ（`$FFFA`）ハンドラでカウンタを増やす動的 ROM を `trace-ppu --events-only` および `render --frames 3` で実行し、スキャンライン `241` ドット `1` での `VBLANK_SET` / `NMI_TAKEN` 発火と、BG 有効時の奇数フレームでの `ODD_FRAME_SKIP` イベント発生を確認すること。
8. **実機忠実ラスタ分割スクロール検証**：画面上部の可視スキャンライン通過中は水平スクロール `0` を維持し、一定サイクル待機後の画面中盤スキャンラインで CPU が `$2005`（または `$2006/$2005`）を書き換えて水平スクロールを変更する動的 ROM を `render` で実行し、生成されたフレームの上部スキャンラインはスクロール `0` のタイル位置、下部スキャンラインは変更後スクロールオフセットのタイル位置で同一フレーム内に描画されていることを PPM ピクセル検査で確認すること。