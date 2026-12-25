# dotrs-tetris 技術仕様書 02: ゲーム進行・CLI・描画・E2E 検証仕様

## 1. ゲーム状態遷移とモダン・スコアリング（`src/game.rs`）

### 1-1. スポーン・操作・ゴースト・ホールド・ロック

1. **スポーンと TopOut（窒息・枠外固定）判定**
   - `NextQueue` 先頭から新ミノを取り出し、`RotationState::North`・`AnchorPos::spawn_for(board_size)` に配置する。`HoldPermission` は新ミノの自然出現時に `Available` へ戻る。
   - **Block Out**：出現時点で 4 セルのいずれかが既存固定ブロックと重複している場合、盤面へ書き込まず直ちに `PlayPhase::Ended(EndReason::TopOut)` とする。
   - **Lock Out**：ミノが固定された時点で、固定された 4 セルすべてが可視領域外（全セル `y >= height`）にある場合、`PlayPhase::Ended(EndReason::TopOut)` とする。
2. **ゴーストピース**
   - 現在操作中のミノを `dy = -1` ずつ衝突直前まで下げた着地予測 `AnchorPos` を毎フレーム算出し、固定ブロックおよび操作中ミノの背面に描画する。
3. **ホールド（`S` スクリプト命令 / 対話 `C` キー）**
   - `HoldPermission::LockedUntilLock` の場合は入力を無視する。
   - `Available` の場合、現在ミノの `TetrominoKind` を `HoldSlot` と入れ替え（初回 `Empty` 時は `NextQueue` から次ミノを取得）、出現位置・`North` 向き・初期ロック猶予で再出現させ、`HoldPermission::LockedUntilLock` に遷移する。
4. **移動・回転・ドロップ・ロックディレイ**
   - 左右移動（`dx = -1` / `+1`）およびソフトドロップ（`dy = -1`）は衝突しない場合のみ適用する。ソフトドロップ成功時は 1 段あたり `Score::PER_SOFT_DROP_CELL`（`1` 点）を加算し、`LastActionKind::NonRotation` とする。
   - 回転成功時は `LastActionKind::Rotation` とする（左右移動や 1 段落下が起きた場合は `LastActionKind::NonRotation` に戻る）。
   - 接地中（`dy = -1` が衝突する状態）に移動または回転が成功した場合、`LockResetQuota` が残っていれば 1 消費して `LockDelayTicks` カウンタを `0` にリセットする。さらに低い行（`anchor.y < lowest_y`）へ到達した場合は `lowest_y` を更新し、カウンタ `0`・クォータ `LockResetQuota::MAX`（`15`）へ回復する。
   - ハードドロップは着地予測位置まで一気に降下させ、降下段数 × `Score::PER_HARD_DROP_CELL`（`2` 点）を加算して即座にロック処理を実行する（1 段以上降下した場合は `LastActionKind::NonRotation` となる）。

### 1-2. 3-Corner T-Spin とスコア計算式

ミノ固定時に以下の順序で判定・加点を行う（現在の `SpeedLevel` 値を `L` とする）。

1. **T-Spin 判定**
   - 固定されたミノが `TetrominoKind::T` かつ直前の成功操作が `LastActionKind::Rotation` であり、`T` の 3×3 枠四隅 `(anchor.x, anchor.y)`, `(anchor.x + 2, anchor.y)`, `(anchor.x, anchor.y + 2)`, `(anchor.x + 2, anchor.y + 2)` のうち **3 箇所目以上** が「盤面外（壁・床）または固定済みブロック」で埋まっている場合を T-Spin と判定する。
2. **基礎ライン消去点（`ClearKind`）**
   - T-Spin でない場合：
     - `0` 行：`0` 点（B2B 維持、REN リセット）
     - `Single`（1 行）：`100 * L`（B2B `Inactive` へリセット）
     - `Double`（2 行）：`300 * L`（B2B `Inactive` へリセット）
     - `Triple`（3 行）：`500 * L`（B2B `Inactive` へリセット）
     - `Quad`（4 行）：`800 * L`（高難度消去：B2B 対象）
   - T-Spin の場合：
     - `TSpinZero`（0 行）：`400 * L`（B2B 維持、REN リセット）
     - `TSpinSingle`（1 行）：`800 * L`（高難度消去：B2B 対象）
     - `TSpinDouble`（2 行）：`1200 * L`（高難度消去：B2B 対象）
     - `TSpinTriple`（3 行）：`1600 * L`（高難度消去：B2B 対象）
3. **Back-to-Back（B2B）ボーナス**
   - 高難度消去（`Quad` / `TSpinSingle` / `TSpinDouble` / `TSpinTriple`）が `BackToBackState::Active` 中に発生した場合、上記基礎点を `1.5` 倍（整数演算 `(base * 3) / 2`）し、`Active` を維持する。`Inactive` 中に発生した場合は等倍のまま次回以降を `Active` にする。
4. **REN（連続ライン消去コンボ）ボーナス**
   - 1 行以上消去した場合、直前ロックもライン消去していればコンボ数 `c`（初回消去時は `0`、2 連続目で `1`、以降 `+1`）に対し `50 * c * L` 点を加算する。0 行固定時はコンボ状態を `ComboState::None` にリセットする。
5. **Perfect Clear（全消し）ボーナス**
   - 1 行以上消去した結果、盤面の全セルが空になった場合、`1800 * L` 点を加算する。
6. **ライン累計・レベル更新・Sprint クリア判定**
   - 累計 `LinesCleared` を更新し、`SpeedLevel` を再計算する。
   - `GameMode::Sprint(target)` で `lines_cleared >= target` に達した場合、次ミノを出現させず即座に `PlayPhase::Ended(EndReason::Victory)` とする。

---

## 2. CLI オプション仕様（`src/main.rs`）

| オプション | 引数・有効範囲 | 既定値 | 説明 |
| :--- | :--- | :--- | :--- |
| `-h`, `--help` | なし | - | 使用方法・オプション・キー操作一覧を標準出力へ表示し終了コード `0` で終了 |
| `--width <N>` | `6..=24` | `10` | 盤面の列幅を設定 |
| `--height <N>` | `8..=40` | `20` | 盤面の可視行高さを設定 |
| `--level <N>` | `1..=15` | `1` | 開始スピードレベルを設定 |
| `--sprint <N>` | `1..=999` | なし（Marathon） | 指定ライン消去で `Victory` クリアとなる Sprint モードを有効化 |
| `--seed <N>` | `u64`（10 進） | 時刻由来シード | 7-Bag 抽選の乱数シードを固定 |
| `--ascii` | なし | 無効（ANSI カラー） | ANSI エスケープシーケンスを含まないプレーン ASCII 描画モード |
| `--headless` | なし | 無効（対話モード） | 端末制御・待機スリープを行わず高速実行し、最終サマリと最終盤面を出力 |
| `--script <SEQ>` | カンマ区切り命令列 | 空 | ヘッドレス時の操作スクリプト（例：`--script "4L,C,H,10W"`） |
| `--max-ticks <N>` | `1..=1000000` | `10000` | ヘッドレス時の最大ティック上限 |

- **異常系・非 TTY 防御**：
  - 未知フラグ、値欠落、範囲外数値、不正スクリプト文字列が指定された場合は、標準エラーへ明瞭な理由を出力して非 `0` 終了コードで終了する。
  - `--headless` なし（対話モード）で標準入力または標準出力がリダイレクト（非 TTY）されている場合は、無限待機やエスケープ汚染を起こさず、`--headless` または対話端末での実行を案内するメッセージを標準エラーへ出力して非 `0` 終了コードで安全に終了する。

---

## 3. 対話モード描画・キー操作仕様（`src/render.rs` / `src/term.rs`）

### 3-1. 1 セル 2 文字幅のフレーム描画と HUD

- 視認性と縦横比を整えるため 1 セル＝半角 2 文字幅で描画する。
  - `AnsiColor` モード：ミノ種別ごとの標準 7 色（`I`: Cyan, `O`: Yellow, `T`: Magenta, `S`: Green, `Z`: Red, `J`: Blue, `L`: DarkYellow/White 等）＋ `[]`、ゴーストは減光 `::`、空セルは ` .` または空白 2 文字。
  - `PlainAscii`（`--ascii`）モード：エスケープシーケンスを一切出力せず、固定・操作中セルをミノ文字 2 連（`II`, `OO`, `TT`, `SS`, `ZZ`, `JJ`, `LL`）、ゴーストを `::`、空セルを `..`、外枠を `<! ... !>` と `==` で表現する。
- 盤面右横にサイド HUD パネル（`HOLD`、`NEXT` 3 個、`MODE`、`SCORE`、`LINES`、`LEVEL`、直近の `T-SPIN` / `B2B` / `COMBO` / `PERFECT CLEAR` 通知、および操作ガイド）を並べて 1 フレーム文字列として一括出力する。
- `ShutdownSignal`（Ctrl+C 等）と `Drop` ガードの双方でカーソル再表示・色リセットを確実に実行する。

### 3-2. 対話キーバインド

- 左移動：`LeftArrow` / `A` / `a`
- 右移動：`RightArrow` / `D` / `d`
- ソフトドロップ（1 段降下）：`DownArrow` / `S` / `s`
- ハードドロップ（即着地・固定）：`Spacebar`
- 右回転（CW）：`UpArrow` / `X` / `x` / `W` / `w`
- 左回転（CCW）：`Z` / `z`
- ホールド：`C` / `c`
- 一時停止／再開：`P` / `p`
- リスタート：`R` / `r`
- 終了：`Q` / `q` / `Escape`

---

## 4. ヘッドレス実行スクリプトと出力フォーマット

### 4-1. `--script <SEQ>` 命令体系

カンマ `,` 区切りで `<回数><命令文字>`（回数省略時は `1`、回数は `1..=10000`）を受け付ける（空文字列は命令なしとして受理）。

- `L`：左 1 マス移動
- `R`：右 1 マス移動
- `C`：右回転（CW、SRS 壁蹴り適用）
- `Z`：左回転（CCW、SRS 壁蹴り適用）
- `D`：ソフトドロップ 1 段
- `H`：ハードドロップ（即着地・固定・消去判定・次ミノ出現）
- `S`：ホールド
- `W`：1 ティック（エンジン時間 1 ステップ）進行
- `P`：一時停止／再開トグル（`Paused` 中の移動・回転・ドロップ・`W` 重力進行は無視し、`P` と `Q` のみ受理）
- `Q`：ユーザー終了（`Ended(UserQuit)`）

**終了規則**：
- `--script` が指定されている場合：命令列を先頭から実行し、途中で `Victory` / `TopOut` / `UserQuit` / `TickLimitReached` に到達すればその理由で終了する。全命令を消化した時点でまだ終了していなければ `PlayPhase::Ended(EndReason::ScriptCompleted)` として確定させ、その時点の盤面・統計を出力する。
- `--script` が未指定（または空）で `--headless` が指定された場合：終了状態または `--max-ticks`（`TickLimitReached`）に達するまで自動的に `W`（1 ティック進行）を繰り返す。

### 4-2. ヘッドレス標準出力フォーマット（E2E 検証用固定キー）

`--headless` 実行時は以下のキー付きサマリ行と ASCII 盤面（`--ascii` 相当の `II` / `TT` / `..` 形式の可視領域）を標準出力へ決定論的に出力し、終了コード `0` で終了する。

```text
phase=Ended
reason=ScriptCompleted
mode=Marathon
size=10x20
score=800
lines=4
level=1
ticks=0
hold=I
next=T,S,Z
b2b=Active
combo=0
board:
<!....................!>
...
<!====================!>
```

---

## 5. 同梱 E2E テスト仕様（`tests/main.rs`）

`harness = false`・`#![no_std]`・`#![no_main]`・`#![forbid(unsafe_code)]` で実装し、3 段バイナリパス解決（`DOTRS_TETRIS_BIN` → `CARGO_BIN_EXE_dotrs-tetris` → `current_exe()` 相対探索）で実バイナリをサブプロセス実行して以下の全シナリオを検証する。

1. **CLI 正常ヘルプと異常系防御**：`--help` の終了コード `0`・主要オプション記載確認、および範囲外サイズ（`--width 5`, `--height 99`）・不正スクリプト（`--script "99X"`）・非 TTY 引数なし起動での安全な非 `0` 終了確認。
2. **7-Bag 一巡性とシード決定論**：固定 `--seed` で初期出現ミノ＋`next` 3 個、および `H`＋`S` を進めた最初の 7 個が `I, O, T, S, Z, J, L` の全 7 種重複なしになること、同一シード・同一スクリプトで出力が完全一致すること。
3. **サイズ変更盤面での積層・ライン消去・スコア加算**：最小幅 `--width 6 --height 10` 等で固定シードのスクリプトにより横 1 列を埋めてハードドロップ消去し、`lines` 増加・`score` 加算・盤面段下げが成立すること。
4. **SRS 壁蹴り回転**：縦向き（`East` または `West`）のミノを壁に密着（例：`10L` または `10R`）させた状態から回転命令（`C` / `Z`）を実行し、SRS オフセット補正によって壁に阻まれず横向き回転が成立して固定できること。
5. **ホールドと連続ホールド制限**：`S` で現在ミノが `hold=` に格納され次ミノに切り替わること、および固定前に続けて `S` を送っても無視され、`H` で 1 回固定した後は再び `S` で入れ替え可能になること。
6. **重力落下とロックディレイ**：`W` ティック進行で自然落下・接地し、接地猶予ティック未満ではまだ固定されず移動でき、猶予ティック経過後に自動ロックされること。
7. **Sprint クリア（`Victory`）と窒息ゲームオーバー（`TopOut`）**：`--sprint 1` で 1 列消去した瞬間に `reason=Victory` で終了すること、および中央連続ハードドロップ（例：`25H`）で `reason=TopOut` になること。