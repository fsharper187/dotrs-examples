# dotrs-fc-cui 技術仕様書 03: 256×240 フル解像度 CUI フロントエンド・統合 CLI・E2E 検証仕様

## 1. コマンドプロンプト 256×240 フル解像度リアルタイム描画（`src/cui/render.rs`）

### 1-1. 日本のファミコンと同じ「256×240 フルドット等倍」既定描画

- **既定スケール：`DisplayScale::Full`（`--scale full`：横 `256` 列 × 縦 `120` 行 ＝ `256×240` フル解像度）**
  - 半角文字の縦横比（約 `1:2`）を活かし、1 文字セル `(col, row)`（`col = 0..256`, `row = 0..120`）にエミュレータ画面の上下 2 ドット `top = (col, row * 2)` と `bottom = (col, row * 2 + 1)` を 1 ドットも間引かず 1:1 マッピングする。
  - Windows のコマンドプロンプト／Windows Terminal で `Ctrl + マウスホイール下`（フォントサイズ 6〜8pt 前後）にして最大化することで、当時のテレビ比率に近い 256×240 全 61,440 ドットをそのまま 1 画面でプレイできる。

### 1-2. 256×240 フル表示で高 FPS を維持する 4 段階レンダリング最適化

1. **上下同色スペース最適化（UTF-8 バイト数 1/3 ＋ SGR 半減）**
   - `top_palette == bottom_palette` のセルは、3 バイト UTF-8 の上半ブロック `'▀'`（`\u{2580}`）ではなく **1 バイト半角スペース `' '`** を出力し、背景色（`\x1b[48;2;R;G;Bm`）のみを合わせて前景色エスケープの送出を完全に省略する。
   - `top_palette != bottom_palette` のセルのみ、前景色＝`top`（`\x1b[38;2;R;G;Bm`）・背景色＝`bottom`（`\x1b[48;2;R;G;Bm`）で `'▀'` を出力する。
2. **横方向ランレングス ANSI カラーコード省略**
   - 連続出力中、直前に端末へ設定した現在前景色 `cur_fg: Option<u8>`・現在背景色 `cur_bg: Option<u8>`（6bit パレットインデックス単位）を追跡し、色が変わらないセルではエスケープコードを 1 バイトも出さず文字（`' '` または `'▀'`）のみを連結する。
3. **前フレーム差分（Dirty Span）部分更新**
   - レンダラ内部に「前回端末へ描画した 256×240 パレットインデックスバッファ（`61,440` バイト）」を保持する。
   - フル再描画フラグが立っていない通常フレームでは、各端末行 `row = 0..120` を走査し、`top` または `bottom` のパレットインデックスが前回から変化したセル区間（Dirty Span）だけを `\x1b[{row+1};{col+1}H` でカーソル移動して上書きする（少数の未変更セル 1〜3 文字を挟む 2 区間はカーソル移動コードよりも連続描画の方が短いため 1 区間に自動結合する）。変化のない行・背景静止領域への出力は **0 バイト** となる。
4. **単一事前確保バッファによるフレーム一括出力**
   - 1 フレーム分の全 Dirty Span 更新と下部ステータス HUD 行（`121` 行目）を事前確保した単一 `String` バッファへ書き込み、フレーム末尾で `Console` へ 1 回だけ一括出力する。

### 1-3. 補助表示スケール（ワンキー `F` または起動オプションで切替）

フォントを小さくできない端末ウィンドウでも即座に表示できるよう、以下のスケールを保持する。

- `DisplayScale::Full`（既定：`--scale full`）：256 列 × 120 行（`256×240` 等倍 ANSI 24-bit カラー）
- `DisplayScale::Half`（`--scale half`）：128 列 × 60 行（2×2 ドット代表色 × 上下 2 段 ANSI 24-bit カラー）
- `DisplayScale::Quarter`（`--scale quarter`）：64 列 × 30 行（4×4 ドット代表色 × 上下 2 段 ANSI 24-bit カラー）
- `DisplayScale::PlainAscii`（`--ascii`）：64 列 × 30 行（ANSI エスケープおよび Unicode 記号を一切含まない純粋半角 ASCII 10 階調輝度文字 `" .:-=+*#%@"`）

---

## 2. 60fps フレームペーシング・オートフレームスキップ・キー操作（`src/cui/`）

### 2-1. 内部 60fps 厳守のオートフレームスキップ（`FrameSkipPolicy`）

- 1 フレームの基準周期を `FramePacer::NTSC_FRAME_MICROS = 16_639` マイクロ秒（約 60.0988 fps）とし、`dotrs::System::Diagnostics::Stopwatch` で経過時間を計測する。
- `--frameskip <auto|0..10>`（既定 `auto`）：
  - `FamicomCore::step_frame()` とキー入力更新は常に基準周期ごとに実行し、エミュレータ内部の進行速度（ゲームテンポ・入力応答・APU 録音波形）を常に実機 60fps に保つ。
  - `auto` 時は、直前のコンソール描画完了時点で既に次フレームの目標時刻を過ぎている場合、端末への文字列出力のみをスキップ（最大連続スキップ上限 `MAX_AUTO_SKIP = 4` フレーム；5 フレーム目では必ず描画）して遅延を吸収する。OS 一時停止等で遅延が `MAX_CATCHUP_LAG_MICROS = 100_000`（100ms）を超えた場合は目標時刻を現在時刻へ再同期する。
  - 余裕時間が残っている場合は短いスリープ／ポーリング待機で CPU 使用率を抑えつつ目標時刻に合わせる。

### 2-2. 対話キーバインドと短フレーム保持ラッチ（`src/cui/input.rs`）

1. **キー割り当て**
   - 十字キー 上：`W` / `w` / `UpArrow`
   - 十字キー 下：`S` / `s` / `DownArrow`
   - 十字キー 左：`A` / `a` / `LeftArrow`
   - 十字キー 右：`D` / `d` / `RightArrow`
   - `B` ボタン：`Z` / `z` / `J` / `j`
   - `A` ボタン：`X` / `x` / `K` / `k`
   - `Select`：`C` / `c` / `Tab` / `Backspace`
   - `Start`：`V` / `v` / `Enter` / `Spacebar`
   - クイックステートセーブ：`[` / `F5`（メモリ上のクイックスロットへ保存し、`--state <FILE>` 指定時はファイルへも書き出し）
   - クイックステートロード：`]` / `F8`（メモリ上または `--state <FILE>` から即時復帰）
   - 表示スケール切替：`F` / `f`（`Full 256x240` → `Half 128x60` → `Quarter 64x30` → `PlainAscii` を循環し画面全体を再描画）
   - 一時停止／再開：`P` / `p`
   - ソフトリセット：`R` / `r`
   - 安全終了：`Q` / `q` / `Escape`（および `ShutdownSignal` による `Ctrl+C`）
2. **短フレーム保持ラッチ（`--hold-frames <1..30>`、既定 `6`）**
   - 標準コンソール入力には KeyUp イベントがなく OS キーリピート開始まで数百 ms の空白が生じるため、ボタン押下イベントを受信したらそのボタンの残り保持カウンタを `hold_frames` にセットし、毎フレーム 1 ずつ減算して `> 0` の間を押下中とみなす。
   - **逆方向即時キャンセル**：`Left` 入力を受けた瞬間に `Right` の保持カウンタを `0` にクリア（逆も同様、`Up` と `Down` も同様）することで、アクションゲームでの素早い切り返し操作を遅延なく反映する。
3. **端末保護ガードと非 TTY 防御**
   - `play` モード開始前に標準入出力が対話端末（TTY）であることを確認し、リダイレクト／パイプ実行（非 TTY）の場合はエスケープ出力や無限ループを行わずヘッドレス `run` サブコマンドを案内して非 `0` で安全終了する。
   - 対話開始時にカーソル非表示（`\x1b[?25l`）・画面クリアを行い、`TerminalGuard` の `Drop` と終了処理の双方で必ず色リセット（`\x1b[0m`）・カーソル再表示（`\x1b[?25h`）・改行出力を実行し、バッテリー対応 ROM の `.sav`（および `--wav` 指定時の録音 WAV）を確実に保存して終了する。

---

## 3. 統合 CLI サブコマンド仕様（`src/cui/cli.rs`）

1. **ヘルプ表示**
   - `dotrs-fc-cui --help`（`-h` / `help`）：使用方法・一発起動ショートカット・全 5 サブコマンド・キーバインド・256×240 フル画面表示時のフォント縮小案内を標準出力へ表示し、終了コード `0` で終了。引数なし起動時は使用方法案内を標準エラーへ出力し非 `0` で終了。
2. **対話 CUI プレイ（`play` および `.nes` 第 1 引数ショートカット）**
   - 明示形：`dotrs-fc-cui play --rom <FILE.nes> [options]`
   - ショートカット形：`dotrs-fc-cui <FILE.nes> [options]`（第 1 引数が予約サブコマンド名でもフラグでもなくファイルパスの場合、`play --rom <FILE.nes>` として解釈する）
   - オプション：
     - `--scale <full|half|quarter>`（既定：`full` ＝ 256×240 フルドット等倍）
     - `--ascii`（ANSI 不使用プレーン ASCII 表示）
     - `--frameskip <auto|0..10>`（既定：`auto`）
     - `--hold-frames <1..30>`（既定：`6`）
     - `--sram <FILE.sav>`（省略時かつ `has_battery` 時は `<rom拡張子除き>.sav`）
     - `--state <FILE.state>`（クイックセーブ／ロードのファイル連携先）
     - `--wav <FILE.wav>`（プレイ中の APU 44.1kHz 音声を終了時に RIFF WAV 保存）
     - `--max-frames <1..360000>`（指定フレーム到達で自動終了するオプション）
3. **ヘッドレス決定論実行・出力・スクリプト再生（`run`）**
   - `dotrs-fc-cui run --rom <FILE.nes> [--frames <1..36000>] [--input <SCRIPT>] [--input-p2 <SCRIPT>] [--out <FILE.ppm>] [--wav <FILE.wav>] [--sram <FILE.sav>] [--load-state <FILE.state>] [--save-state <FILE.state>] [--ascii] [--peek <HEX4[:LEN]>...]`
   - `--frames` 既定値は `1`。
   - `--input` / `--input-p2` 記法：カンマ `,` 区切りの `<継続フレーム数>:<ボタン+結合>`（例：`"5:_,2:Start,20:Right+A"`。空入力は `_` または `.`、ボタン名は `A, B, Select, Start, Up, Down, Left, Right`［大文字小文字不問］）。
   - 標準出力キー（固定順序）：
     - `mapper=<ID>`
     - `mirroring=<Horizontal|Vertical|FourScreen|SingleLower|SingleUpper>`
     - `frames=<N>`
     - `cpu_cycles=<N>`
     - `cpu_state=<Running|Halted>`
     - `ppu_scanline=<N>`
     - `ppu_dot=<N>`
     - `frame_rgb_crc32=<HEX8>`
     - `audio_samples=<N>`
     - `audio_pcm_crc32=<HEX8>`
     - `sram_crc32=<HEX8>`
     - 各 `--peek <HEX4[:LEN]>` に対する `peek[<HEX4>:<LEN>]=<UPPER_HEX>`
     - `--ascii` 指定時は末尾に `ascii_screen:` と 64×30 プレーン ASCII 画面を出力。
4. **カートリッジ診断（`inspect`）**
   - `dotrs-fc-cui inspect --rom <FILE.nes>`
   - 出力キー：`format=<iNES1.0|NES2.0>`, `mapper=<ID>`, `mapper_name=<NROM|MMC1|UxROM|CNROM|MMC3|UNSUPPORTED>`, `mapper_supported=<true|false>`, `mirroring=<...>`, `battery=<true|false>`, `trainer=<true|false>`, `prg_rom_bytes=<N>`, `chr_rom_bytes=<N>`, `chr_ram_bytes=<N>`, `prg_crc32=<HEX8>`, `chr_crc32=<HEX8>`, `vector_nmi=<HEX4>`, `vector_reset=<HEX4>`, `vector_irq=<HEX4>`（対応マッパー時）。
5. **統合トレース（`trace`）**
   - `dotrs-fc-cui trace --rom <FILE.nes> [--pc <HEX4>] [--max-steps <1..5000000>] [--max-cycles <u64>] [--quiet] [--events-only] [--peek <HEX4[:LEN]>...]`
   - `--quiet` / `--events-only` 未指定時は `nestest` 互換 CPU トレース行（＋PPU `SL`/`DOT`）を出力し、`--events-only` 時は `EVENT[step=...,cyc=...,sl=...,dot=...]: <VBLANK_NMI|SPRITE0_HIT|OAM_DMA|MMC3_IRQ|APU_FRAME_IRQ|APU_DMC_IRQ>` のみを出力。末尾に `stop_reason`, `halted_opcode`, `steps`, `cycles`, `final_pc/a/x/y/p/sp`, `peek[...]` を出力する。
6. **内蔵総合セルフテスト（`selftest`）**
   - `dotrs-fc-cui selftest`
   - 外部ファイル不要で ① CPU 全 256 オペコード＆BCD 無効＆割り込み、② PPU Loopy・`$2007` 遅延読取・パレットミラー・奇数フレーム短縮、③ 64 スプライト・8×16・Sprite 0 Hit・`$4014` OAM DMA、④ 1P/2P Joypad ストローブ＆スクリプト、⑤ APU 全 5ch（Pulse/Tri/Noise/DMC DMA＆IRQ・4/5-step フレームカウンタ）＆RIFF WAV、⑥ 全 5 マッパー（NROM / MMC1 / UxROM / CNROM / MMC3 A12 スキャンライン IRQ）、⑦ SRAM ＆ State Save/Load 決定論一致、⑧ 256×240 フル解像度 CUI 差分レンダラ（同色スペース化・静止フレーム Dirty Span 0B 検証）を実行し、`PASS: <suite>` と `selftest=PASS total=8` を出力して終了コード `0` で終了する。

---

## 4. 同梱 E2E テスト仕様（`tests/main.rs`、全 8 シナリオ）

`harness = false`・`#![no_std]`・`#![no_main]`・`#![forbid(unsafe_code)]` で実装し、3 段バイナリパス解決（`DOTRS_FC_CUI_BIN` → `CARGO_BIN_EXE_dotrs-fc-cui` → `current_exe()` 相対探索）と `TempDirectory` を用いて、動的合成 `.nes` ファイルに対するサブプロセス実行で以下の全 8 シナリオを検証する。

1. **CLI ヘルプ・異常系防御・非 TTY `play` 安全拒否**：`--help` の終了コード `0`、不正フラグ・破損マジック・サイズ不足 ROM・未対応マッパー（例：Mapper 99 での `run`）・破損 `.state` ファイル読込・非 TTY サブプロセスでの `dotrs-fc-cui dummy.nes`（`play`）起動がすべてパニックせず非 `0` で安全に拒否されること。
2. **`selftest` サブコマンド全 8 スイート完走**：`dotrs-fc-cui selftest` が終了コード `0` で `selftest=PASS total=8` を出力すること。
3. **`inspect` および `trace` による CPU 2A03 精度検証**：公式／非公式命令混在・`SED` 下の純 2 進 `ADC`/`SBC`・間接 `JMP ($10FF)` 折り返し・`*JAM` 安全停止の動的 `.nes` が期待どおり診断・トレース・`--peek` 検証を通ること。
4. **PPU 256×240 BG＋スプライト合成・ドット同期 Sprite 0 Hit ラスタ分割・PPM `P6` 検証**：OAM DMA で Sprite 0 と複数スプライトを配置し、CPU が `BIT $2002` で Sprite 0 Hit を待ち受けて画面途中で `$2005` 横スクロールを切り替える動的 `.nes` を `run --frames 3 --out frame.ppm` で実行し、`frame.ppm` が厳密に `184,335` バイトかつ上部固定領域と下部スクロール領域の RGB ピクセルおよび `frame_rgb_crc32` が期待通りであること。
5. **1P/2P コントローラ入力スクリプト（`--input` / `--input-p2`）連動 E2E**：`$4016`/`$4017` を毎フレーム読み取ってスプライト座標と `$6000..` の集計値を更新する動的 `.nes` に対し、異なる入力スクリプトを与えると `--peek 6000:4` と `frame_rgb_crc32` がスクリプトどおり決定論的に変化すること。
6. **APU 5 チャンネル発音・DMC DMA・RIFF WAV 録音出力 E2E**：Pulse 1/2・Triangle・Noise・DMC を有効化して発音させる動的 `.nes` を `run --frames 12 --wav sound.wav` で 2 回実行し、`sound.wav` が正しい 44B RIFF WAVE ヘッダ（44,100Hz / 16-bit / Mono）と非ゼロ振幅波形を持ち、2 回の `audio_pcm_crc32` が完全一致すること。
7. **拡張マッパー群（MMC1 / UxROM / CNROM / MMC3 スキャンライン IRQ）E2E**：特に Mapper 4（MMC3）の動的 `.nes` において、スキャンライン IRQ カウンタを設定して描画を実行し、指定ラインで発火した IRQ ハンドラが `$6000` カウンタ更新とバンク／スクロール切替を完遂することを `run` および `trace --events-only`（`MMC3_IRQ` 出力確認）で検証すること。
8. **バッテリー SRAM（`.sav`）自動永続化 ＆ クイックステート（`.state`）途中再開の完全決定論 E2E**：
   - `has_battery = true` の動的 `.nes` で 1 回目の `run --sram game.sav` が書き込んだ PRG-RAM データが `game.sav`（8,192B）に保存され、2 回目の `run --sram game.sav` で引き継がれて加算されること。
   - 同一 ROM を「最初から連続 10 フレーム実行した結果」と、「5 フレーム目で `--save-state mid.state` 保存 → 別プロセスで `--load-state mid.state --frames 5` 再開した結果」の `frame_rgb_crc32`・`audio_pcm_crc32`・`cpu_cycles` が 100% 一致すること。