# dotrs-fc-step2 技術仕様書 01: OAM スプライト実機評価・2 段優先度合成・OAM DMA・コントローラ仕様

## 1. 位置づけと 5 フェーズ開発ロードマップ

`dotrs-fc-step2` は、`dotrs` v1.3 のみに依存する `#![no_std]` + `alloc`・`#![forbid(unsafe_code)]` 構成の段階式ファミリーコンピュータ（NES）エミュレータの第 3 段階である。先行する `dotrs-fc-core`（CPU・メモリ・64KB バス・iNES/Mapper 0）および `dotrs-fc-step1`（RP2C02 PPU 基礎・VRAM/パレット・Loopy スクロール・262×341 ドット同期・BG 描画）を `default-features = false` でクレート参照し、実機の回路特性・未公開挙動まで踏み込んだスプライト・OAM DMA・1P/2P コントローラ・主要マッパー拡張を統合する。

次フェーズの `dotrs-fc-cui` で 1 つのクレート内に全ソースを合流させる際、ファイル名や公開シンボルの衝突が起きない非衝突モジュール構成を採る。

| フェーズ | サンプル／クレート名 | 構成と役割 |
| :--- | :--- | :--- |
| **第 1 段階（済）** | `samples/dotrs-fc-core` | `[lib]` + `[[bin]]`。Ricoh 2A03 全 256 オペコード、添字ゼロ安全メモリ、64KB バス、iNES / NES 2.0 解析、Mapper 0（NROM）、CPU 診断 CLI |
| **第 2 段階（済）** | `samples/dotrs-fc-step1` | `[lib]` + `[[bin]]`（`fc-core` 参照）。RP2C02 PPU レジスタ、Loopy スクロール、VRAM／パレット、262×341 ドット同期＆VBlank NMI、BG 描画、最簡素 PPM 画像＆CRC32 検証 CLI |
| **第 3 段階（本書）** | `samples/dotrs-fc-step2` | `[lib]` + `[[bin]]`（`fc-core` + `step1` 参照）。実機準拠 OAM 64 スプライト評価（斜めバグ再現）、2 段マルチプレクサ優先度合成、ドット同期 Sprite 0 Hit、`$4014` OAM DMA ストール、1P/2P コントローラ＆オープンバス＆スクリプト再生、`src/mappers/`（MMC1 / UxROM / CNROM） |
| **第 4 段階（CUI 完成版）** | `samples/dotrs-fc-cui` | **単一自己完結クレート**（`fc-core`〜`step2` の全コードを 1 クレートへ統合）。APU 音声／WAV 出力・SRAM 保存・MMC3 スキャンライン IRQ 等を加え、コマンドプロンプト／端末上で動作する CUI ファミコンとして完結 |
| **将来正式版** | `samples/dotrs-fc` | `dotrs-gui` と `dotrs-audio` 完成後、`dotrs-fc-cui` の単一エミュレータコアへネイティブ GUI 描画＋リアルタイム音声出力を接続した正式サンプル |

---

## 2. 厳格設計原則

1. **クリーンルーム実装と著作権保護**
   - 公開ハードウェア技術仕様（Ricoh RP2C02G PPU・RP2A03 I/O / DMA・標準コントローラ・MMC1 / UxROM / CNROM マッパー仕様）のみに基づく独自実装とし、GPL / LGPL / AGPL / MPL 等のコピーレフト由来コードの参照・混入を一切禁止する。
   - 商用 ROM および外部テスト ROM バイナリはリポジトリに一切同梱せず、すべての単体／E2E 検証は 6502 機械語バイト列と CHR 2bpp タイルデータから動的合成した `.nes` イメージで完結させる。
2. **DDD 値オブジェクト設計とマジックリテラル排除**
   - 算術の単位元（`0` / `1`）を除くハードウェア固定値（OAM エントリ数、属性ビットマスク、未結線ビットマスク、スプライトサイズ、DMA サイクル数、コントローラアドレス、オープンバスマスク、マッパーレジスタ境界、クォータ上限等）を実行ロジック内へ直書きすることを禁止し、対応するドメイン型の関連定数または `enum` に集約する。
   - CLI 引数文字列・スクリプト文字列・ファイルパス・生バイト列は境界層（`cli.rs` / `main.rs` / `mappers/mod.rs`）で検証済みドメイン型へ即時変換する。
   - コンストラクタ命名規約として、失敗しない構築のみ `new*` を用い、検証を伴い `Result` または `Option` を返す構築は `create*` / `parse*` / `load*` / `try_*` に統一する（`fn new* -> Result` は禁止）。
3. **完全 Panic-Free・直接添字ゼロ・範囲スライスゼロ**
   - 製品コードおよび `tests/` を含む全 `.rs` ファイルで `unwrap(` / `expect(` / `panic!` / `todo!` / `unimplemented!` / `unreachable!` / `assert!` / `assert_eq!` / `assert_ne!` を一切使用しない。
   - 直接添字 `buf[i]`、範囲スライス `&s[a..b]` / `&s[a..]` / `&s[..b]`、`split_at(` / `split_at_mut(` を一切使用せず、`.get(...)` / `.get_mut(...)`・イテレータ・`dotrs::System::IO::SliceCursor`・`checked_*` / `saturating_*` / `wrapping_*` のみで境界安全に実装する。

---

## 3. ドメイン値オブジェクトとハードウェア定数（`src/step2_domain.rs`）

1. **OAM・スプライト属性型**
   - `SpriteAttr(u8)`：OAM エントリの byte 2。関連定数：
     - `PALETTE_MASK = 0x03`（スプライトパレット選択 `0..=3` → パレット RAM `$3F10 + (pal << 2) + color`）
     - `IMPLEMENTED_BITS_MASK = 0xE3`（**実機 RP2C02 OAM 未結線ビット規則**：bit 2..=4 は物理 DRAM セルが存在せず、`$2004` 書き込み・`$4014` OAM DMA 格納・`$2004` 読み出し時に常に `0` へマスクされる）
     - `PRIORITY_BEHIND_BG = 0x20`（`0`: BG の前面、`1`: BG 不透明ピクセルの背面）
     - `FLIP_HORIZONTAL = 0x40`
     - `FLIP_VERTICAL = 0x80`
   - `OamEntry`：`y_byte: u8`, `tile_index: u8`, `attr: SpriteAttr`, `x_byte: u8`。関連定数：
     - `PRIMARY_COUNT = 64`, `SECONDARY_COUNT = 8`, `ENTRY_BYTES = 4`, `PRIMARY_BYTES = 256`
     - `HIDDEN_Y_THRESHOLD = 0xEF`（Y+1 遅延描画により、`y_byte >= 0xEF`［239..=255］のスプライトは可視画面ライン `0..=239` に一切表示されない）
     - `DUMMY_TILE_INDEX = 0xFF`（空きスプライトスロットのダミー CHR フェッチ用タイル番号）
   - `SpriteSize`：
     - `Size8x8`（幅 `8`, 高さ `8`：`PPUCTRL` bit5 = `0`）
     - `Size8x16`（幅 `8`, 高さ `16`：`PPUCTRL` bit5 = `1`、タイル番号 bit0 がパターンテーブル `$0000` / `$1000` を選択、偶数タイル `tile & 0xFE` が上半分・奇数タイル `(tile & 0xFE) | 0x01` が下半分）
   - `SpriteTimingSpec`：
     - `EVAL_START_DOT = 65`, `EVAL_END_DOT = 256`
     - `FETCH_START_DOT = 257`, `FETCH_END_DOT = 320`, `FETCH_DOTS_PER_SLOT = 8`
     - `SPRITE_ZERO_NO_HIT_X = 255`, `LEFT_CLIP_WIDTH = 8`
2. **OAM DMA・コントローラ・スクリプト・クォータ・エラー型**
   - `OamDmaSpec`：
     - `REG_ADDR = 0x4014`, `TRANSFER_BYTES = 256`
     - `EVEN_CYCLE_STALL = 513`, `ODD_CYCLE_STALL = 514`, `PPU_DOTS_PER_CPU_CYCLE = 3`
   - `JoypadButton` / `JoypadButtons(u8)`：
     - シリアル出力順ビット定義：`A = 0x01`, `B = 0x02`, `SELECT = 0x04`, `START = 0x08`, `UP = 0x10`, `DOWN = 0x20`, `LEFT = 0x40`, `RIGHT = 0x80`
     - `sanitize_dpad(self) -> Self`：物理十字キーで構造上起こらない同時押し（`UP | DOWN`、または `LEFT | RIGHT`）が入力された場合、該当軸の対向 2 ビットを両方クリアして実機ソフトの暴走を防止する。
   - `JoypadBusSpec`：
     - `PORT1_ADDR = 0x4016`, `PORT2_ADDR = 0x4017`
     - `STROBE_BIT = 0x01`, `SERIAL_BIT0_MASK = 0x01`, `EXPANSION_BIT1_MASK = 0x02`
     - `CPU_OPEN_BUS_MASK = 0xE0`, `POWER_ON_DATA_BUS = 0x40`, `POST_8TH_READ_FILL_BIT = 0x80`
   - `InputSegment` / `InputScript`：フレーム継続数 `frames: u32` と `buttons: JoypadButtons` の列。
   - `Step2MapperId`：`NROM = 0`, `MMC1 = 1`, `UXROM = 2`, `CNROM = 3`（NES 2.0 Submapper 定数：`SUBMAPPER_BUS_CONFLICTS = 2`）。
   - `Step2Quota`：
     - `DEFAULT_FRAMES = 1`, `MAX_FRAMES = 3_600`
     - `DEFAULT_MAX_STEPS = 10_000`, `MAX_STEPS_LIMIT = 5_000_000`
     - `MAX_SCRIPT_SEGMENTS = 4_096`, `MAX_SCRIPT_TOTAL_FRAMES = 36_000`
   - `Step2Error`：`Core(FcError)`, `PpuError(&'static str)`, `InvalidInputScript`, `QuotaExceeded`, `UnsupportedMapper(MapperId)`, `InvalidArgument`, `IoError`, `SelftestFailed(&'static str)`。

---

## 4. 実機準拠 RP2C02 スプライト評価・バグ再現・優先度合成（`src/sprite.rs`）

### 4-1. Y+1 パイプライン遅延とスキャンライン 0 非表示規則

実機 RP2C02 は、可視スキャンライン `S`（`0..=239`）の走査中に「次のスキャンライン `S + 1`」で描画するスプライトを評価・フェッチする（Pre-render スキャンライン `261` ではスプライト評価を行わない）。これを忠実に再現するため、以下の 2 フェーズ・ダブルバッファで駆動する。

1. **スキャンライン `Y = 0`（画面最上段ライン）**：前ライン `261` で評価が行われないため、アクティブな描画スプライト数は常に `0` であり、**ライン `0` にはスプライトが一切描画されない**。
2. **可視スキャンライン `S`（`0..=239`）での次ライン評価**：
   - `PPUMASK` の bit3（BG 有効）または bit4（Sprite 有効）のいずれかが `1`（描画有効）のときのみ評価を実行する（両方 `0` の描画無効時は Secondary OAM 抽出も Overflow 判定も実行しない）。
   - 各候補バイト `y_byte` に対し、`S >= (y_byte as u16)` かつ `(S - (y_byte as u16)) < sprite_height` を満たすものをヒットと判定する。
   - `S = 0..=238` で抽出・フェッチされた最大 8 スプライトが、次の可視ライン `Y = S + 1`（`1..=239`）で画面に出力される（`y_byte = 0` のスプライトは `Y = 1` から描画される）。
   - `S = 239` で評価された結果は次ライン `240`（Post-render）のため画面には描画されないが、**`S = 239` 中の評価自体で 9 個目ヒット条件を満たした場合は実機どおり `$2002` bit5（Sprite Overflow）が成立する**（`y_byte = 239` のスプライト群による Overflow 成立を正確に再現）。

### 4-2. RP2C02 Sprite Overflow 斜めアドレスずれバグ（`$2002` bit5）

描画有効時の各可視スキャンライン `S`（`0..=239`）において、Primary OAM（256B：`n = 0..64`, エントリ内オフセット `m = 0..4`）を以下の実機ステートマシンで走査する。

1. **通常抽出フェーズ（Secondary OAM `count < 8` かつ `n < 64`）**：
   - オフセット `(n * 4) + 0`（`m = 0` 固定）の `y_byte` を読み、範囲内（`S >= y_byte` かつ `S - y_byte < height`）であれば Secondary OAM のスロット `count` へ該当エントリ 4B と `is_sprite_zero = (n == 0)` をコピーして `count += 1` とする。
   - ヒット有無にかかわらず `n += 1` へ進む。
2. **Overflow 検査フェーズ（`count == 8` 到達後、`n < 64` の間）**：
   - オフセット `(n * 4) + m` の 1 バイトを **Y 座標とみなして** 範囲判定を行う。
   - **範囲内だった場合**：`$2002` bit5（`SPRITE_OVERFLOW`）をセット対象として記録する（該当ラインでの発火ドットは評価進行に合わせた `dot = 65 + ((n as u16) * 2)`［上限 `256`］で確定させる）。その後、実機と同様に `m` を 3 回進める（または該当ラインの Overflow 成立確定として走査完了とする）。
   - **範囲外だった場合（実機ハードウェア配線バグ）**：Primary OAM アドレスカウンタのキャリー制御バグにより、**`n += 1` と同時に `m = (m + 1) & 0x03` がインクリメント**される。
     - これにより 9 個目が範囲外だと、10 個目はタイル番号（`m = 1`）、11 個目は属性（`m = 2`）、12 個目は X 座標（`m = 3`）が Y 座標として比較される斜め走査が発生し、実機の偽陽性・偽陰性 Overflow 挙動（このバグのタイミングを前提とした実機ソフトのラスタ待ち受けを含む）が決定論的に再現される。

### 4-3. ドット `257..=320` の `OAMADDR` 自動リセットと 8 スロット CHR フェッチ

描画有効時のスキャンライン `0..=239` および Pre-render `261` のドット `257..=320` において、以下の実機動作を実行する。

1. **`OAMADDR` 強制ゼロクリア**：ドット `257..=320` の間、`$2003`（`OAMADDR`）を `$00` にリセットする。
2. **`8×8` / `8×16` CHR パターン展開と上下・左右反転**：
   - スプライト内行番号 `row = (S - y_byte) as u8`。上下反転（`FLIP_VERTICAL`）時は `eff_row = (height - 1) - row`。
   - **`Size8x8`**（`PPUCTRL` bit5 = `0`）：パターンテーブル基底は `PPUCTRL` bit3（`0` → `$0000`, `1` → `$1000`）。アドレス `base | ((tile as u16) << 4) | (eff_row as u16)`（plane 0）と `+ 8`（plane 1）を読む。
   - **`Size8x16`**（`PPUCTRL` bit5 = `1`）：`PPUCTRL` bit3 は無視し、`base = ((tile & 0x01) as u16) << 12`。`eff_row < 8` なら上位タイル `t = tile & 0xFE`・`sub_row = eff_row`、`eff_row >= 8` なら下位タイル `t = (tile & 0xFE) | 0x01`・`sub_row = eff_row - 8` から plane 0 / plane 1 を読む（上下反転済み `eff_row` を用いるため、上下反転時の上下タイル入れ替えが自動的に成立する）。
   - 左右反転（`FLIP_HORIZONTAL`）時は読み出した plane 0 / plane 1 の 8bit 並びを左右ビット反転する。
3. **空きスロットを含む全 8 スロットの CHR バスアクセス通知**：
   - 検出スプライト数が `count < 8` であっても、スロット `count..8` に対してダミータイル `$FF`（`Size8x8` 時はスプライトパターンテーブルの `$0FF0` / `$1FF0`、`Size8x16` 時は `$1FF0` / `$1FF8`）の `mapper.ppu_read(addr)` を必ず発行する（次フェーズ `dotrs-fc-cui` で MMC3 の PPU `A12` エッジ検出スキャンラインカウンタをそのまま正確に駆動させるための必須布石）。

### 4-4. 実機 2 段マルチプレクサ（背面スプライトマスク）とドット同期 Sprite 0 Hit

可視スキャンライン `Y`（`0..=239`）、可視ドット `dot`（`1..=256`、画面 X 座標 `x = dot - 1` ＝ `0..=255`）ごとに、以下の順序で 1 ピクセルずつ合成と衝突検出を行う。

1. **BG ピクセル出力の確定**：
   - `PPUMASK` bit3（BG 表示）が `0`、または（`x < 8` かつ `PPUMASK` bit1［BG 左端 8px 表示］が `0`）のときは `bg_color = 0`（透明）。それ以外は BG シフトレジスタから `bg_pal (0..=3)` と `bg_color (0..=3)` を取得する。
2. **第 1 段（スプライト間の最優先 1 個決定）**：
   - `PPUMASK` bit4（Sprite 表示）が `0`、または（`x < 8` かつ `PPUMASK` bit2［Sprite 左端 8px 表示］が `0`）のときはスプライト出力を透明（勝者なし）とする。
   - それ以外は、アクティブな Secondary OAM スロット `0..active_count` を **スロット番号の小さい順（OAM 番号の若い順）** に検査し、`x >= spr.x && (x - spr.x) < 8` の範囲内で **最初に不透明ピクセル（`color` = `1..=3`）を持つスプライト 1 個だけを「勝者スプライト」として確定**する（後続のスロットが不透明であっても第 1 段で敗退する）。
3. **ドット同期 Sprite 0 Hit 判定（`$2002` bit6 即時セット）**：
   - アクティブスロット内に `is_sprite_zero == true` のスプライトが存在し、現在 `x` で Sprite 0 のピクセルが不透明（`spr0_color != 0`）であり、**かつ** `bg_color != 0` であり、以下の実機非発火条件のいずれにも当たらない場合、**そのドットで即座に `$2002` bit6 を `1` にセット**する：
     - `PPUMASK` bit3（BG 表示）と bit4（Sprite 表示）の**両方**が `1` でない場合は非発火
     - `x == 255`（画面右端最終ピクセル）では**絶対に非発火**
     - `x < 8` において `PPUMASK` bit1 または bit2 のいずれかが `0` の場合は非発火
   - Sprite 0 の属性が `PRIORITY_BEHIND_BG`（背面）であっても、不透明ピクセル同士が重なれば実機どおり Sprite 0 Hit は成立する。
   - Pre-render スキャンライン `261` のドット `1` で、`$2002` の VBlank（bit7）・Sprite 0 Hit（bit6）・Sprite Overflow（bit5）の 3 フラグをすべて `0` に自動クリアする。
4. **第 2 段（BG と勝者スプライトの最終色選択）**：
   - `bg_color == 0` かつ 勝者スプライトなし → 共通背景色 `$3F00`
   - `bg_color == 0` かつ 勝者スプライトあり → スプライトパレット色 `$3F10 + (spr.pal << 2) + spr.color`
   - `bg_color != 0` かつ 勝者スプライトなし → BG パレット色 `$3F00 + (bg_pal << 2) + bg_color`
   - `bg_color != 0` かつ 勝者スプライトあり：
     - 勝者スプライトの `PRIORITY_BEHIND_BG == false`（前面） → スプライトパレット色
     - 勝者スプライトの `PRIORITY_BEHIND_BG == true`（背面） → **BG パレット色**
   - ※この 2 段構造により、「OAM の若い番号に背面属性スプライトを置き、その後に前面属性スプライトを重ねることで、前面スプライトを BG 障害物の裏側へ隠す」実機定番の**背面スプライトマスク技法**が忠実に機能する。

---

## 5. `$4014` OAM DMA ストール同期と `$2004` アクセス規則

1. **`$2003`（`OAMADDR`）および `$2004`（`OAMDATA`）**：
   - `$2003` 書き込み：`oam_addr = val`。
   - `$2004` 書き込み：`dest = oam_addr` に対し、`(dest & 0x03) == 2`（属性バイト）の場合は `val & SpriteAttr::IMPLEMENTED_BITS_MASK`（`0xE3`）、それ以外は `val` を Primary OAM へ書き込み、`oam_addr = oam_addr.wrapping_add(1)` とする。
   - `$2004` 読み取り（`read` および `peek`）：`oam_addr` は変化しない。描画有効中の可視／Pre-render スキャンラインにおける OAM クリア区間（ドット `1..=64`）では `$FF` を返し、通常時は Primary OAM の格納値（属性バイトは常に `0xE3` マスク済み）を返す。
2. **`$4014`（`OAMDMA`）書き込みと 513 / 514 サイクルストール**：
   - CPU が `$4014` に `page` を書き込んだ際、転送開始時点の `base_oam = oam_addr` を基準として、`i = 0..=255` について CPU アドレス `((page as u16) << 8) | (i as u16)` から 1 バイトずつ読み出し、Primary OAM の `base_oam.wrapping_add(i as u8)` へ書き込む（属性バイト位置 `(dest & 0x03) == 2` では `0xE3` マスクを適用する。転送完了後の `oam_addr` は `base_oam` のまま変化しない）。
   - DMA 起動時点の CPU 累積サイクルが偶数のときは **513 CPU サイクル**、奇数のときは **514 CPU サイクル** を消費し、その全サイクル分の PPU ドット（`1,539` ドットまたは `1,542` ドット）および Mapper の `tick_cpu_cycle` を同期進行させる。

---

## 6. 1P/2P 標準コントローラ・オープンバス・入力スクリプト（`src/joypad.rs`）

### 6-1. `$4016` / `$4017` ストローブ・シフトレジスタ・オープンバス上位ビット保持

1. **ストローブ制御（`$4016` 書き込み）**：
   - `strobe = (val & 0x01) != 0`。`strobe == true` の間、および `true` から `false` へ立ち下がった瞬間に、1P / 2P 双方の現在押下状態（`sanitize_dpad` 適用済み 8bit）をそれぞれのシフトレジスタへラッチする。
2. **シリアル読み出し（`$4016` = 1P、`$4017` = 2P）**：
   - `strobe == true` のとき：シフトを進めず、現在の `A` ボタン状態（`0` または `1`）を bit0 とする。
   - `strobe == false` のとき：シフトレジスタの最下位ビット `shift & 0x01` を bit0 として取り出し、`read`（実バス読み取り）では **`shift = (shift >> 1) | 0x80`**（MSB へ `1` をシフトイン）へ更新する。これにより `A, B, Select, Start, Up, Down, Left, Right` の 8 回読み出しが完了した後の 9 回目以降は、純正コントローラ実機仕様どおり常に bit0 = `1` が返る。
   - `peek`（非破壊参照）ではシフトレジスタを更新せず、次回の `read` で返る値のみを計算する。
3. **CPU データバス・オープンバス合成（`bit 7..=5`）**：
   - 実機の `$4016` / `$4017` は `D4..D0` のみを駆動し、`D7..D5`（`0xE0`）には直前の CPU バスサイクルのデータバス値がそのまま残る（`LDA $4016`［`AD 16 40`］実行時は最終オペランドフェッチの上位アドレスバイト `0x40` が残り、未押下で `0x40`、押下で `0x41` となる）。
   - CPU バス層で直前のデータバス値 `last_cpu_data_bus: u8`（初期値 `0x40`）を追跡し、`$4016` / `$4017` の返却値を `(last_cpu_data_bus & 0xE0) | ((exp_bit1 & 0x01) << 1) | pad_bit0` として合成する。

### 6-2. フレーム継続指定型入力スクリプト文法（`InputScript::parse`）

- 空文字列 `""`（または空白のみ）は空スクリプト（全フレーム無入力）として受理する。
- カンマ `,` 区切りでセグメントを分割する（セグメント数が `Step2Quota::MAX_SCRIPT_SEGMENTS` を超える場合は `Step2Error::QuotaExceeded`）。
- 各セグメントは `<frames>:<buttons>` または `<buttons>`（`:` 省略時は `frames = 1`）：
  - `<frames>`：`1` 以上の 10 進整数（`0` または数値以外は `Step2Error::InvalidInputScript`、累積フレーム数が `Step2Quota::MAX_SCRIPT_TOTAL_FRAMES` 超過時は `Step2Error::QuotaExceeded`）。
  - `<buttons>`：`_`・`.`・`None`（大小文字無視）は無入力（`0x00`）。それ以外は `+` 区切りのボタン名（大小文字無視）：
    - `A`, `B`, `Select`（短縮 `Sel`）, `Start`（短縮 `St`）, `Up`（短縮 `U`）, `Down`（短縮 `D`）, `Left`（短縮 `L`）, `Right`（短縮 `R`）。
    - 空トークンや未知のボタン名は `Step2Error::InvalidInputScript` を返し、構築時に各セグメントへ `sanitize_dpad()` を適用する。
- フレーム番号 `frame_idx`（0 始まり）に対するボタン解決：スクリプト区間内は該当セグメントの `JoypadButtons` を返し、スクリプト総フレーム数を通過した後は無入力（`0x00`）を返す。