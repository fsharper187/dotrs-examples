# dotrs-snake 仕様書 02: ゲーム状態機械・CLI・E2E 検証仕様

## 1. モジュール構成と責務境界

全 `.rs` ファイルは `#![forbid(unsafe_code)]`・完全 Panic-Free・直接添字および範囲スライスゼロとし、`cargo fmt --all` 適用後で 800 行以内（目安 200〜550 行）に収める。

| ファイル | 責務 |
| :--- | :--- |
| `src/main.rs` | `#![no_std]` / `#![no_main]` / `dotrs::entry!` エントリポイント、CLI 引数の解析とドメイン型 `AppConfig` への即時変換、ヘルプ出力、対話モード／ヘッドレスモードの起動振り分け、終了コード返却。 |
| `src/domain.rs` | `01-domain-model.md` で定義した全ドメイン型・関連定数・不変条件コンストラクタ・スクリプトパーサ。 |
| `src/game.rs` | `dotrs::System::Random` とドメイン型のみに依存する純粋状態機械 `GameSession`。端末 I/O や時刻待機を一切持たず、公開 API に生プリミティブを露出させない。 |
| `src/render.rs` | `GameSession` の読み取り専用スナップショットと `RenderStyle` から、1 フレーム分の描画文字列およびヘッドレス結果サマリ文字列を組み立てる純粋描画モジュール。 |
| `src/term.rs` | `dotrs::System::Console`・`Stopwatch`・`ShutdownSignal` を用いた対話ゲームループ、非ブロッキングキー入力の `PlayerCommand` 変換、`Drop` ガードによるカーソル表示・端末属性の確実な復元。 |
| `tests/main.rs` | `harness = false` の同梱サブプロセス E2E テスト。3 段バイナリパス解決（`DOTRS_SNAKE_BIN` → `CARGO_BIN_EXE_dotrs-snake` → `current_exe()` 相対探索）を用いて実バイナリの終了コードと標準出力／標準エラー出力を検証する。 |

### Cargo 依存方針
- `src/` 本体は `standalone-runtime` および常時有効な `dotrs::System` 名前空間のみを使用する。
- `tests/main.rs` がサブプロセス起動（`System::Diagnostics::Process`）とバイナリパス解決（`System::IO::PathBuf`）を行うため、`Cargo.toml` の `[dependencies]` は二重コンパイル防止規約に従い `dotrs = { path = "../../../dotrs/crates/dotrs", default-features = false, features = ["standalone-runtime", "process"] }` の単一定義に統一する（`net` / `tls` / `ws` / `encoding` / `crypto` / `compression` 等は一切有効化しない）。

---

## 2. ゲーム状態遷移ルール（`src/game.rs`）

### 2-1. 初期化
1. `BoardSize`（既定 `20x15`）の中央行 `height / 2`・中央列 `width / 2` を頭として、左方向へ長さ `3` の `SnakeBody` を配置し、`TurnIntent` を `Direction::Right` で初期化する。
2. `RngSeed` で初期化した `dotrs::System::Random` を用い、初期蛇 3 マスを除く未占有セルから一様に 1 マスを選んで `FoodState::Placed(pos)` とする。
3. `ApplesEaten::ZERO`, `Score::ZERO`, `SpeedLevel::INITIAL`, `TickInterval::INITIAL_MS`, `TickCount::ZERO`, `PlayPhase::Running` で開始する。

### 2-2. コマンド適用と 1 ティック進行
- `PlayerCommand::Quit`: 即座に `PlayPhase::Ended(EndReason::UserQuit)` へ遷移する。
- `PlayerCommand::Restart`: 同一設定・初期状態へセッションを再初期化する（対話モード用）。
- `PlayerCommand::TogglePause`: `Running` ⇄ `Paused` を切り替える（`Ended` 時は無視）。
- `PlayerCommand::Turn(dir)`: `PlayPhase::Running` のとき `TurnIntent::queue_turn(dir)` を適用する。`committed` と 180 度逆向きの入力は無視される。
- **ティック更新（`PlayPhase::Running` 時のみ）**:
  1. `TurnIntent` の予定方向を確定（`committed = queued`）し、現在頭座標から `CellPos::step(dir, board_size, wall_rule)` を計算する。
  2. `None` の場合: 蛇座標を動かさず `PlayPhase::Ended(EndReason::WallCollision)` へ遷移し、`TickCount` を 1 加算する。
  3. `Some(next_pos)` が現在の餌座標と一致する場合（`AdvanceKind::Grow`）:
     - `next_pos` を新しい頭として先頭に追加する（尻尾は残す）。
     - `ApplesEaten` を 1 加算し、`Score`・`SpeedLevel`・`TickInterval` を再計算する。
     - `TickCount` を 1 加算する。
     - 未占有セル数を計算し、`0` であれば `FoodState::BoardFull` かつ `PlayPhase::Ended(EndReason::Victory)` へ遷移する。未占有セルが残っていれば、行優先走査の未占有セル列から乱数で 1 箇所を選び `FoodState::Placed(new_pos)` とする。
  4. `Some(next_pos)` が餌座標と一致しない場合（`AdvanceKind::MoveOnly`）:
     - **尻尾退避ルール**: 現ティックで抜ける尻尾先端マスを除外した残りの胴体セグメントと `next_pos` の重複を検査する。
     - 重複があれば蛇座標を動かさず `PlayPhase::Ended(EndReason::SelfCollision)` へ遷移し、`TickCount` を 1 加算する。
     - 重複がなければ尻尾先端を 1 マス除去し、`next_pos` を新しい頭として先頭に追加して `TickCount` を 1 加算する。

---

## 3. CLI インターフェース仕様

### 3-1. コマンドライン引数
- `-h`, `--help`: 使用方法・キー操作・オプション一覧を標準出力へ表示し、終了コード `0` で終了する。
- `--width <6..60>`: 盤面の幅（既定: `20`）。
- `--height <6..60>`: 盤面の高さ（既定: `15`）。
- `--seed <u64>`: 乱数シード（10 進整数。省略時はヘッドレスで `RngSeed::DEFAULT`、対話モードで時刻由来シード）。
- `--wrap`: 外周ワープ（`WallRule::Wrap`）を有効化する（省略時は `WallRule::Solid`）。
- `--ascii`: ANSI カラーシーケンスを使用しないプレーン ASCII 描画（`RenderStyle::PlainAscii`）に切り替える。
- `--headless`: 端末カーソル制御やスリープ待機を行わず高速実行し、結果サマリと最終盤面を標準出力へ出力して終了する。
- `--script <SEQ>`: ヘッドレス実行時のコマンド列（例: `--script "3R,2D,L,U"`）。`--script` 指定時は `--headless` を暗黙に有効としてもよい。すべてのスクリプトステップを消化した時点でゲームが未終了の場合は `PlayPhase::Ended(EndReason::ScriptCompleted)` として終了する。`--headless` 単体（`--script` 省略）時は毎ティック `StayCourse`（直進）を繰り返し、終了条件または `--max-ticks` 到達（`TickLimitReached`）まで進行する。
- `--max-ticks <1..100000>`: ヘッドレス実行時の最大ティック数（既定: `5000`）。
- 不正なフラグ・値欠落・範囲外数値・不正スクリプト文字が渡された場合は、標準エラー出力へ理由を出力し、非 0 終了コード（`1`）で安全に終了する（パニック厳禁）。

### 3-2. 対話モード操作（`ExecutionMode::Interactive`）
- 移動: 矢印キー（`↑` `↓` `←` `→`）または `W` `A` `S` `D`（大文字・小文字両対応）
- 一時停止／再開: `P`
- リスタート: `R`
- 終了: `Q` または `Esc`、および `ShutdownSignal`（Ctrl+C 等）検知時
- 終了時および中断時は `Drop` ガードにより必ずカーソル表示状態と端末色をリセットしてから終了する。また、標準入出力が対話端末でない環境で `--headless` なしに起動された場合でもパニックせず、明瞭な案内メッセージを出して終了（または安全にフォールバック）すること。

### 3-3. ヘッドレス標準出力フォーマット
`--headless` 実行時は、機械検証しやすい以下の固定キー順サマリに続けて最終盤面（ASCII 枠付き）を標準出力へ出力し、終了コード `0` で終了する。

```text
phase=ended
reason=wall_collision
score=0
apples=0
length=3
speed_level=1
interval_ms=140
ticks=3
board=6x6
wall=solid
+------+
|      |
|      |
|      |
|   oo@|
|      |
|      |
+------+
```
（※盤面内の餌 `*` の位置はシードに依存。頭は `@`、胴体は `o`、外枠は `+` `-` `|` で表現する。）

---

## 4. E2E テスト仕様（`tests/main.rs`）

同梱 E2E テストでは以下の 6 ケース以上をサブプロセス実行で検証する。

1. **CLI ヘルプと引数バリデーション**: `--help` が終了コード `0` で使用方法を含むこと。範囲外サイズ（`--width 3`, `--height 99`）、不正スクリプト（`--script "9X"`）、未知フラグ（`--unknown`）がいずれもパニックせず非 0 終了コードでエラーメッセージを返すこと。
2. **決定論的な直進・壁衝突（Solid）**: `--headless --width 6 --height 6 --seed 42 --script "3R"` を 2 回実行して出力が完全一致し、`reason=wall_collision`, `ticks=3`, `length=3` となること。
3. **外周ワープ（Wrap）とスクリプト完了停止**: `--headless --width 6 --height 6 --seed 42 --wrap --script "3R"` により右端通過後に左端 `(0, 3)` へ頭 `@` がワープし、`reason=script_completed`, `ticks=3`, `wall=wrap` となること。
4. **180 度逆走入力の無視**: 初期右向き状態に対し `--headless --width 8 --height 6 --seed 42 --script "L"` を実行しても自己衝突せず、逆走入力が無視されて右へ 1 マス進み `reason=script_completed`, `ticks=1` となること。
5. **捕食・スコア加算・加速および自己衝突（SelfCollision）**: `6x6` 盤面のハミルトン閉路スクリプト（`2R,U,4L,U,4R,U,5L,5D,5R,U,4L,U,2R`）を数周回して長さ `5` 以上・捕食数 `3` 以上（`speed_level` 上昇・`interval_ms` 短縮）に成長させた後、`U,L,D` の小回り入力で自身の胴体へ突入させ、`reason=self_collision` かつ `score` / `apples` / `length` の整合が取れていること。
6. **最小盤面（`6x6`）全マス到達クリア（Victory）**: `--headless --width 6 --height 6 --seed 42 --max-ticks 2000` に対し、上記 36 ステップのハミルトン閉路を 35 周連結したスクリプトを渡して実行し、尻尾退避ルールにより一度も衝突せず全 33 個の餌を捕食して `phase=ended`, `reason=victory`, `apples=33`, `length=36`, `score=330` でクリアすること。