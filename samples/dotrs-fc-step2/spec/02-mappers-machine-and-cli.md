# dotrs-fc-step2 技術仕様書 02: マッパー拡張（src/mappers/）・統合実行機・CLI・E2E 検証仕様

## 1. クレート境界と `src/mappers/` を軸にしたモジュール構成

### 1-1. `[lib]` と `[[bin]]` の二層 Feature 分離（`Cargo.toml`）

- `[dependencies]`（crates.io 外部依存ゼロ）：
  - `dotrs = { path = "../../../dotrs/crates/dotrs", default-features = false }`
  - `dotrs-fc-core = { path = "../dotrs-fc-core", default-features = false }`
  - `dotrs-fc-step1 = { path = "../dotrs-fc-step1", default-features = false }`
- `[features]`：
  - `default = ["standalone"]`
  - `standalone = ["dotrs/standalone-runtime", "dotrs/fs", "dotrs/process"]`
- `[lib]`：`name = "dotrs_fc_step2"`, `path = "src/lib.rs"`, `test = false`, `doctest = false`, `bench = false`。`--no-default-features` 時も純粋 `#![no_std]` + `alloc` ライブラリとしてコンパイル可能とする。
- `[[bin]]`：`name = "dotrs-fc-step2"`, `path = "src/main.rs"`, `required-features = ["standalone"]`, `test = false`, `doctest = false`, `bench = false`。
- `[[test]]`：`name = "main"`, `path = "tests/main.rs"`, `required-features = ["standalone"]`, `harness = false`。

### 1-2. 非衝突モジュール分割（`cargo fmt` 適用後 全ファイル 800 行以下厳守）

次段階の単一クレート統合版 `dotrs-fc-cui` へそのまま合流できるよう、先行 2 クレートのファイル名と衝突しない以下の構成とし、各モジュールの公開宣言は `pub use` 群（ASCII 昇順）→ `pub mod` / `mod` 群（ASCII 昇順）に整列する。

- `src/lib.rs`：`#![no_std]` / `#![forbid(unsafe_code)]`、公開型・統合マシン・マッパー群の再公開
- `src/cli.rs`（`standalone` 時）：CLI 引数解析、`Step2CliCommand` への変換、ヘルプテキスト
- `src/joypad.rs`：`JoypadPort`、`JoypadPair`（`$4016`/`$4017` ストローブ・シフト・オープンバス合成）、`InputScript` パーサ＆フレーム再生器
- `src/main.rs`：`#![no_std]` / `#![no_main]` / `#![forbid(unsafe_code)]` / `dotrs::entry!`、ファイル I/O とサブコマンド実行制御
- `src/mappers/mod.rs`：iNES / NES 2.0（Submapper 含む）からの Mapper 生成ディスパッチ（Mapper 0 / 1 / 2 / 3）、添字ゼロのバンク境界解決ヘルパー、動的テスト `.nes` ビルダ拡張
- `src/mappers/cnrom.rs`：Mapper 3（CNROM）実装
- `src/mappers/mmc1.rs`：Mapper 1（MMC1 / SxROM）実装
- `src/mappers/uxrom.rs`：Mapper 2（UxROM）実装
- `src/sprite.rs`：Primary / Secondary OAM、RP2C02 斜めバグ評価器、`8×8` / `8×16` フェッチ、2 段マルチプレクサ合成、ドット同期 Sprite 0 Hit
- `src/step2_domain.rs`：Step 2 全ドメイン値オブジェクト・ハードウェア定数・クォータ・イベント型・`Step2Error`
- `src/step2_machine.rs`：CPU＋PPU（BG/VRAM/Palette/Loopy）＋Sprite＋OAM DMA＋Joypad＋Mapper を `1 CPU サイクル = 3 PPU ドット` で駆動する統合実行機（`Step2Machine`）
- `src/step2_selftest.rs`：外部 ROM 不要・動的機械語＋CHR 合成による内蔵 Step 2 総合セルフテスト（全 8 スイート）
- `tests/main.rs`：`harness = false` の同梱サブプロセス E2E テスト（全 8 シナリオ）

### 1-3. 先行クレート（`dotrs-fc-core` / `dotrs-fc-step1`）との接続規則

- 原則として `samples/dotrs-fc-core` および `samples/dotrs-fc-step1` は無変更のまま参照する。
- ドット単位の BG ピクセル（2bit 色番号とパレット番号）とスプライト 2 段マルチプレクサの合成、Primary OAM / `OAMADDR` / `$2002`（bit5 Overflow・bit6 Sprite 0 Hit）の連携、または `Box<dyn Mapper>` の動的ミラーリング／CHR アクセス接続において、`dotrs-fc-step1`（または `dotrs-fc-core`）に後方互換な最小公開アクセサ／フックが不足している場合に限り、先行クレートの既存 API・既存テスト全件 PASS・800 行上限・全品質ゲートを壊さない最小限の後方互換メソッド追加を許容する。

---

## 2. `src/mappers/` ディレクトリ設計と対応 4 マッパー仕様

### 2-1. ファクトリディスパッチと添字ゼロのバンク計算（`src/mappers/mod.rs`）

1. **対応マッパー番号と Submapper 抽出**：
   - iNES v1 / NES 2.0 ヘッダと `RomQuota` を検証し、NES 2.0（`(flags7 & 0x0C) == 0x08`）の場合は byte 8 上位ニブル `(byte8 >> 4) & 0x0F` を `submapper`（iNES v1 時は `0`）として抽出する。
   - `MapperId(0)` → `NromMapper`（`dotrs_fc_core` 実装）、`MapperId(1)` → `Mmc1Mapper`、`MapperId(2)` → `UxromMapper`、`MapperId(3)` → `CnromMapper` を生成し、それ以外の ID は `Step2Error::UnsupportedMapper(id)` を返す。
2. **添字ゼロ・ゼロ除算フリーのバンクオフセット解決**：
   - `bank_count` に対する剰余は必ず `bank.checked_rem(bank_count).unwrap_or(0)` を用い、実バイトオフセット `bank_index.saturating_mul(bank_unit_bytes).saturating_add(in_bank_offset)` を `RomBank::read` / `FixedRam::read` / `FixedRam::write`（内部 `.get()` / `.get_mut()`）へ渡す。

### 2-2. Mapper 1：MMC1 / SxROM（`src/mappers/mmc1.rs`）

1. **内部状態と初期値**：
   - `shift_buf: u8 = 0`, `shift_count: u8 = 0`
   - `control: u8 = 0x0C | initial_mirror_bits`（PRG モード `3`：`$8000..=$BFFF` 可変・`$C000..=$FFFF` 最終 16KB バンク固定、CHR モード `0`：8KB 一括。`initial_mirror_bits` はヘッダが `Vertical` なら `2`、`Horizontal` なら `3`、`FourScreen` の場合は `four_screen_locked = true` として常時 `FourScreen` を維持）
   - `chr_bank0: u8 = 0`, `chr_bank1: u8 = 0`, `prg_bank: u8 = 0`, `prg_ram_disabled: bool = false`
   - `prg_ram: FixedRam`（8KB：`$6000..=$7FFF`）、`chr_ram: Option<FixedRam>`（`chr_rom_bytes == 0` のとき 8KB 確保）
   - `cpu_cycle: u64 = 0`, `last_write_cycle: Option<u64> = None`
2. **実機連続 CPU サイクル書き込み無視フィルタ（RMW 命令対策）**：
   - `tick_cpu_cycle(&mut self)` で `self.cpu_cycle = self.cpu_cycle.wrapping_add(1)` を進める。
   - `$8000..=$FFFF` への `cpu_write` 時、`self.last_write_cycle == Some(self.cpu_cycle.wrapping_sub(1))`（直前 CPU サイクルに続く連続書き込み、例：`INC $8000` や `LSR $FFFF` のダミー書込直後の本書込）である場合、`self.last_write_cycle = Some(self.cpu_cycle)` を更新して**その書き込みを完全に無視**する（1 回目のダミー書き込み自体は通常どおり処理されるため、`INC` 等による bit7 リセット技法も実機どおり動作する）。
3. **5bit 直列シフトレジスタと 4 内部レジスタ更新**：
   - `val & 0x80 != 0`（bit7 リセット）：`shift_buf = 0`, `shift_count = 0`, `control |= 0x0C` とする。
   - `val & 0x80 == 0`：`shift_buf |= (val & 0x01) << shift_count`, `shift_count += 1`。
   - `shift_count == 5` に達した瞬間、5bit 値 `data = shift_buf & 0x1F` を **5 回目の書き込み先アドレス `addr`** に応じて反映し、`shift_buf = 0`, `shift_count = 0` に戻す：
     - `$8000..=$9FFF`（Control）：`control = data`。
       - `mirroring()`：`four_screen_locked` でなければ `control & 0x03` により `0 => SingleScreenLower`, `1 => SingleScreenUpper`, `2 => Vertical`, `3 => Horizontal` を動的に返す。
     - `$A000..=$BFFF`（CHR Bank 0）：`chr_bank0 = data`。
     - `$C000..=$DFFF`（CHR Bank 1）：`chr_bank1 = data`。
     - `$E000..=$FFFF`（PRG Bank）：`prg_bank = data & 0x0F`, `prg_ram_disabled = (data & 0x10) != 0`。
4. **PRG / CHR バンクマッピング**：
   - `$6000..=$7FFF`：`!prg_ram_disabled` のとき 8KB `prg_ram` を読み書き（無効時は書き込み無視・読み取り `None`）。
   - `$8000..=$FFFF`（16KB 単位バンク数 `prg_16k_count`；512KB PRG［SUROM: `prg_16k_count > 16`］時は `outer_base = ((chr_bank0 as usize) & 0x10)` を上位ビットに加算）：
     - PRG モード `0, 1`（`((control >> 2) & 0x03) <= 1`）：32KB 切替。先頭 16KB を `outer_base | ((prg_bank as usize) & 0x0E)`、後半 16KB をその `+ 1` にマップ。
     - PRG モード `2`：`$8000..=$BFFF` を `outer_base | 0` 固定、`$C000..=$FFFF` を `outer_base | (prg_bank as usize)` にマップ。
     - PRG モード `3`：`$8000..=$BFFF` を `outer_base | (prg_bank as usize)` にマップ、`$C000..=$FFFF` を同 256KB 区画内の最終 16KB バンク（通常 `prg_16k_count - 1`）に固定。
   - PPU `$0000..=$1FFF`（4KB = `4_096`B 単位で解決）：
     - CHR モード `0`（`(control & 0x10) == 0`）：8KB 一括切替。`$0000..=$0FFF` を `(chr_bank0 & 0x1E)`、`$1000..=$1FFF` を `((chr_bank0 & 0x1E) | 0x01)` にマップ。
     - CHR モード `1`（`(control & 0x10) != 0`）：4KB 独立切替。`$0000..=$0FFF` を `chr_bank0`、`$1000..=$1FFF` を `chr_bank1` にマップ。
     - `CHR-RAM` 搭載時は上記 4KB バンク解決後のオフセットに対して読み書き双方を行う。

### 2-3. Mapper 2：UxROM（`src/mappers/uxrom.rs`）

- `$6000..=$7FFF`：8KB `PRG-RAM` 読み書き。
- `$8000..=$BFFF`：選択中の 16KB PRG-ROM バンク `selected_bank % prg_16k_count`。
- `$C000..=$FFFF`：最終 16KB PRG-ROM バンク `prg_16k_count - 1` に常時固定。
- `$8000..=$FFFF` 書き込み：
  - `submapper == 2`（NES 2.0 バス競合指定）のときは書き込み先番地の現在 PRG-ROM 値 `rom_val` との論理積 `effective = val & rom_val`、それ以外は `effective = val` として `selected_bank = effective as usize` を更新する。
- PPU `$0000..=$1FFF`：8KB `CHR-RAM` 読み書き（CHR-ROM 付きイメージの場合は読み取り専用）。

### 2-4. Mapper 3：CNROM（`src/mappers/cnrom.rs`）

- `$6000..=$7FFF`：8KB `PRG-RAM` 読み書き。
- `$8000..=$FFFF` 読み取り：16KB PRG 時は `$8000..=$BFFF` と `$C000..=$FFFF` を同一 16KB へミラー、32KB PRG 時は全域直結。
- `$8000..=$FFFF` 書き込み：`submapper == 2` 時は `effective = val & rom_val`（AND バス競合）、それ以外は `effective = val` として 8KB CHR バンク `selected_chr_bank = effective as usize` を更新する。
- PPU `$0000..=$1FFF`：`(selected_chr_bank % chr_8k_count) * 8_192 + (addr & 0x1FFF)` から CHR-ROM（または CHR-RAM）へアクセスする。

---

## 3. 統合実行機 `Step2Machine` と同期・トレース仕様（`src/step2_machine.rs`）

1. **サイクル／ドット完全同期駆動**：
   - 各フレーム開始時（スキャンライン `0`, ドット `0`）に、1P / 2P の `InputScript` から該当フレームの `JoypadButtons` を `JoypadPair` へ反映する。
   - CPU の各メモリアクセス時に `last_cpu_data_bus` を更新し、1 CPU サイクル経過するごとに `mapper.tick_cpu_cycle()` を 1 回、PPU（BG パイプライン＋`SpriteEngine`）を `3` ドット進行させる。
   - ネームテーブル（`$2000..=$3EFF`）アクセス時は常に `mapper.mirroring()` の現在値を参照し、MMC1 によるフレーム途中のミラーリング切り替えを即時反映する。
   - PPU の VBlank NMI エッジ出力（スキャンライン 241 ドット 1、および VBlank フラグ成立中の `PPUCTRL` bit7 `0→1` 立ち上げ）と Mapper IRQ レベル出力を CPU 割り込みポーリングへ接続する。
2. **ハードウェアイベント記録（`Step2Event`）**：
   - `trace-step2` 実行時、以下のイベントを発生時のフレーム番号・スキャンライン・ドット・累積 CPU サイクルとともに記録・出力する：
     - `VBLANK`（ライン 241 ドット 1 到達）
     - `NMI`（CPU が NMI ベクタへ遷移）
     - `OAM_DMA`（`$4014` 転送ページ・開始 `OAMADDR`・ストールサイクル `513`/`514`）
     - `SPRITE0_HIT`（`$2002` bit6 が `0→1` に成立した瞬間の `scanline`, `dot`, `x`）
     - `SPRITE_OVERFLOW`（`$2002` bit5 が `0→1` に成立した瞬間の `scanline`, `dot`）
     - `JOYPAD_LATCH`（`$4016` ストローブ `1→0` ラッチ時の 1P/2P 8bit マスク値）
     - `MAPPER_WRITE`（マッパー内部状態またはバンク／ミラーリングが変化した書き込み）

---

## 4. CLI サブコマンドと出力仕様（`src/cli.rs` / `src/main.rs`）

画像ファイル出力は `step1` と同一の最簡素 **PPM `P6` 形式**（15 バイト固定ヘッダ `"P6\n256 240\n255\n"` ＋ `184,320` バイト生 RGB24 ＝ 合計 `184,335` バイト）のみとし、標準出力には **ANSI エスケープシーケンスを一切含めない**。

1. **ヘルプ表示**
   - `dotrs-fc-step2 --help`（または `-h` / `help`）：使用方法と全サブコマンド一覧を標準出力へ表示し終了コード `0` で終了。引数なし起動時は簡潔な案内を標準エラーへ出力し非 `0` で終了。
2. **フレーム実行・画像／CRC32 出力（`render`）**
   - `dotrs-fc-step2 render --rom <FILE> [--frames <1..3600>] [--input <SEQ>] [--input-p2 <SEQ>] [--out <FILE.ppm>] [--ascii]`（`--frames` 既定 `1`）
   - 標準出力へ以下の決定論的サマリ行を出力する：
     - `frames=<N>`
     - `cpu_cycles=<N>`
     - `mapper=<ID>`
     - `mirroring=<Horizontal|Vertical|FourScreen|SingleScreenLower|SingleScreenUpper>`
     - `ppu_status=<HEX2>`
     - `sprite_zero_hits=<COUNT>`
     - `sprite_overflows=<COUNT>`
     - `oam_dma_count=<COUNT>`
     - `frame_crc32=<HEX8>`
   - `--out <FILE.ppm>` 指定時は最終完了フレームの PPM `P6` 画像を書き出す。
   - `--ascii` 指定時は純粋な半角 ASCII 文字のみによる画面輝度／タイル要約グリッドを出力する。
3. **OAM 診断ダンプ（`oam-dump`）**
   - `dotrs-fc-step2 oam-dump --rom <FILE> [--frames <0..3600>] [--input <SEQ>] [--input-p2 <SEQ>] [--non-empty]`（`--frames` 既定 `1`）
   - 指定フレーム数実行後（`0` の場合はリセット直後）の Primary OAM 64 エントリ（`--non-empty` 指定時は `y < 0xEF` のエントリのみ）を以下の形式で出力：
     - `oam[00]: y=30 tile=01 attr=20 (pal=4 pri=Behind flip_h=false flip_v=false) x=40`
   - 末尾に `visible_candidates=<N>` と `oam_crc32=<HEX8>` を出力。
4. **イベント／ステップトレース（`trace-step2`）**
   - `dotrs-fc-step2 trace-step2 --rom <FILE> [--frames <1..3600>] [--max-steps <1..5000000>] [--input <SEQ>] [--input-p2 <SEQ>] [--events-only]`
   - `--events-only` 指定時は `Step2Event` 行のみ、未指定時は CPU 命令トレース（PPU `SL` / `DOT` 付き）＋ `Step2Event` 行を出力し、末尾に `render` と共通の状態・カウンタサマリを出力する。
5. **内蔵総合セルフテスト（`selftest`）**
   - `dotrs-fc-step2 selftest`
   - `src/step2_selftest.rs` 内の全 8 スイート（① OAM 属性 `0xE3` マスク＆OAM DMA 513/514 偶奇ストール、② `8×8`/`8×16` 上下左右反転＆ライン 0 非表示 Y+1 遅延、③ 2 段マルチプレクサ背面スプライトマスク技法、④ ドット同期 Sprite 0 Hit 境界条件、⑤ RP2C02 Sprite Overflow 斜めアドレスずれバグ、⑥ Joypad ストローブ・9 回目 `1` 出力・`0x40` オープンバス・SOCD 浄化・スクリプト解析、⑦ Mapper 1 MMC1 直列シフト・RMW 連続サイクル無視フィルタ・動的ミラー・バンク切替、⑧ Mapper 2 UxROM・Mapper 3 CNROM・NES 2.0 AND バス競合）を実行し、各 `PASS: <suite>` と末尾 `selftest=PASS total=8` を出力して終了コード `0` で終了する。

---

## 5. 同梱 E2E テスト仕様（`tests/main.rs`）

`harness = false`・`#![no_std]`・`#![no_main]`・`#![forbid(unsafe_code)]` で構成し、3 段バイナリパス解決（`DOTRS_FC_STEP2_BIN` → `CARGO_BIN_EXE_dotrs-fc-step2` → `current_exe()` 相対探索）と `TempDirectory` を用いて、動的生成した一時 `.nes` ファイルに対する実サブプロセス実行で以下の全 8 シナリオを検証する。

1. **CLI ヘルプと異常系・スクリプト防御**：`--help` の終了コード `0` 確認、引数なし・未知フラグ・不正 `--input` スクリプト（未知ボタン名・フレーム数 `0`）・破損 `.nes`・未対応マッパー番号（例：Mapper 4 や Mapper 99）がすべてパニックせず非 `0` 終了コードで安全に拒否されること。
2. **`selftest` サブコマンド完走**：`dotrs-fc-step2 selftest` が終了コード `0` で完走し、`selftest=PASS total=8` が出力されること。
3. **`$4014` OAM DMA ストールと `oam-dump` 属性マスク E2E**：WRAM `$0200..=$02FF` に未結線ビット（`0x1C`）を含むスプライトデータを構築して `$4014` DMA 転送を行う動的 `.nes` に対し `oam-dump --non-empty` と `trace-step2 --events-only` を実行し、属性バイトが `0xE3` マスクされていること、および `OAM_DMA` の `513` / `514` ストールサイクルが記録されること。
4. **`8×8` / `8×16` 反転描画と実機「背面スプライトマスク技法」PPM E2E**：不透明 BG 帯の上に若い OAM 番号の背面属性スプライトと後続の前面属性スプライトを重ねた動的 `.nes` を `render --out <FILE.ppm> --ascii` で実行し、生成された `.ppm` が `184,335` バイト（`"P6\n256 240\n255\n"` ＋ `184,320`B RGB）で重なり画素が BG 色にマスクされていること、および `--ascii` 出力に ANSI エスケープ（`\x1b`）が一切含まれないこと。
5. **ドット同期 Sprite 0 Hit ラスタ分割スクロール ＆ Sprite Overflow 斜めバグ E2E**：画面上部に固定ステータスバーと Sprite 0 を配置し、CPU が `BIT $2002` ループで Sprite 0 Hit 成立ドットを検知した直後に `$2005` 横スクロールを切り替える動的 `.nes`（下段に斜めバグ発火用のスプライト列も配置）を実行し、`SPRITE0_HIT`・`SPRITE_OVERFLOW` イベント発火と上下別スクロールの PPM ピクセル結果を検証すること。
6. **1P/2P コントローラ入力スクリプト再生と `$4016` オープンバス E2E**：毎フレーム `$4016` / `$4017` をストローブ読み取りして 1P / 2P スプライト座標を更新しつつ上位オープンバスビット `0x40` を検証する動的 `.nes` に対し、`--input` / `--input-p2` 指定の有無で `oam-dump` 座標と `frame_crc32` が理論値どおり変化すること。
7. **Mapper 1（MMC1）直列シフト・RMW 連続書込フィルタ・動的ミラーリング切替 E2E**：複数 16KB PRG バンクと複数 4KB CHR バンクを持つ動的 MMC1 `.nes` で、RMW 命令と 5 回直列書き込みによる PRG / CHR バンク切替・ミラーリング動的変更（Vertical → Horizontal）・`$6000` PRG-RAM アクセスを実行し、出力 `mirroring=Horizontal` と描画 `frame_crc32` が期待値と一致すること。
8. **Mapper 2（UxROM）および Mapper 3（CNROM）バンク切替描画 E2E**：UxROM（`$C000` 固定バンクから `$8000` 可変バンクを切り替えて CHR-RAM 転送＆BG/スプライト描画）と CNROM（`$8000` 書き込みで 8KB CHR-ROM バンクを切り替えて描画）の 2 つの動的 `.nes` を実行し、双方の `mapper=` 出力と `frame_crc32` が期待値と一致すること。