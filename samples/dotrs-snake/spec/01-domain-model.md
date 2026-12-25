# dotrs-snake 仕様書 01: ドメインモデル・型設計規約

## 1. 設計方針（値オブジェクトによる不変条件の型表現）

`dotrs-snake` は仕様駆動開発とドメイン駆動設計（DDD）の値オブジェクト（Value Object / Newtype）パターンを組み合わせ、ゲームルール上の制約と固定値をすべて `src/domain.rs` の型へ集約する。

### ルール D1: ロジック内のマジックリテラル禁止
- `domain`・`game`・`render`・`term`・`main` の処理ロジック内に、意味を持つ生の数値・文字・文字列・真偽値モードフラグ（例: `20`, `15`, `140`, `10`, `'@'`, `'#'` 等）を直書きすることを禁止する。
- 既定値・境界値・増分・描画記号・時間間隔・終了理由は、すべて対応するドメイン型の関連定数（`pub const`）または `enum` バリアントとして定義する。
- ゼロ初期化・イテレータ走査・単位増減（`checked_add(1)` / `checked_sub(1)` 等）における算術単位元 `0` および `1` のみ、式中の数値リテラルとして許容する。

### ルール D2: Parse, don't validate（コンストラクタ規約）
- ドメイン型の内部プリミティブフィールドは非公開とし、関連定数または検証付きコンストラクタ経由でのみインスタンスを生成する。
- `dotrs` 共通命名規約に従い、失敗しない構築のみ `new*` を使用し、`Result` または `Option` を返す失敗し得る構築には `create*` / `parse*` / `try_*` を使用する（`fn new* -> Result` は全面禁止）。

### ルール D3: コアロジック層のプリミティブ露出ゼロ
- 純粋状態機械である `src/game.rs` の公開構造体フィールドおよび公開関数の引数・戻り値には、生のプリミティブ型（`u8`, `u16`, `u32`, `u64`, `usize`, `i32`, `bool`, `char`, `&str`）を露出させない。
- プリミティブとの変換は外周の I/O 境界に限定する。
  - 入力境界: `src/main.rs`（CLI 引数 `&str` → ドメイン設定型）、`src/term.rs`（`Console` キー入力 → `PlayerCommand`）
  - 出力境界: `src/render.rs`（ドメイン状態 → フレーム文字列）、`src/term.rs`（`TickInterval` → `TimeSpan`・`Console` 出力）、`src/main.rs`（`ExitOutcome` → 終了コード）

---

## 2. ドメイン型カタログ（`src/domain.rs`）

### 2-1. 盤面空間・座標

| 型名 | 種別 | 関連定数・不変条件・主要操作 |
| :--- | :--- | :--- |
| `BoardWidth` | 値オブジェクト (`u16`) | `MIN = 6`, `MAX = 60`, `DEFAULT = 20`。`create(u16) -> Result<Self, DomainError>`, `parse(&str) -> Result<Self, DomainError>`。 |
| `BoardHeight` | 値オブジェクト (`u16`) | `MIN = 6`, `MAX = 60`, `DEFAULT = 15`。`create(u16) -> Result<Self, DomainError>`, `parse(&str) -> Result<Self, DomainError>`。 |
| `CellCount` | 値オブジェクト (`u16`) | 盤面の総セル数（最大 `60 * 60 = 3600`）。 |
| `BoardSize` | 値オブジェクト | `BoardWidth` と `BoardHeight` の組。`DEFAULT`（`20x15`）、`CENTER_DIVISOR = 2`。総セル数 `cell_count() -> CellCount`、初期蛇配置基準座標の算出、行優先（row-major）の全セル走査イテレータを提供する。 |
| `ColIndex` / `RowIndex` | 値オブジェクト (`u16`) | それぞれ `0..width` / `0..height` の範囲内であることのみを保証する座標成分。 |
| `CellPos` | 値オブジェクト | `(ColIndex, RowIndex)` の組。`BoardSize` 外の座標を表現不能にする。`step(self, dir: Direction, size: BoardSize, wall: WallRule) -> Option<Self>` により、負数キャストや直接添字を一切使わずに次セル（`WallRule::Solid` の外周超過時は `None`、`WallRule::Wrap` 時は反対端）を返す。 |

### 2-2. 移動・壁ルール・蛇・餌

| 型名 | 種別 | 関連定数・不変条件・主要操作 |
| :--- | :--- | :--- |
| `Direction` | `enum` | `Up`, `Down`, `Left`, `Right`。`INITIAL = Direction::Right`。`is_opposite(self, other: Self) -> bool` で 180 度逆走を判定する。 |
| `TurnIntent` | 値オブジェクト | `committed: Direction`（直前ティックで実際に移動した向き）と `queued: Direction`（次ティック予定の向き）を保持。`queue_turn(&mut self, candidate: Direction)` は `!candidate.is_opposite(self.committed)` のときのみ `queued` を更新し、同一ティック内の連続入力による 180 度自己衝突を防止する。 |
| `WallRule` | `enum` | `Solid`（既定: 外周衝突で終了）、`Wrap`（外周通過時に反対端へワープ）。 |
| `SnakeLength` | 値オブジェクト (`u16`) | `INITIAL = 3`。常に `1` 以上かつ `CellCount` 以下。 |
| `SnakeBody` | エンティティ値 | 頭から尻尾先端までの連続 `CellPos` 列を保持。直接添字・範囲スライスを一切使わずイテレータと先頭追加・末尾除去のみで操作する。初期配置は `center_row = height / 2`, `head_col = width / 2` とし、頭 `(head_col, center_row)`・胴 `(head_col - 1, center_row)`・尾 `(head_col - 2, center_row)` の 3 マス（右向き）とする。 |
| `AdvanceKind` | `enum` | `MoveOnly`（尾が 1 マス抜ける）、`Grow`（餌を捕食し尾が残る）。`SnakeBody` の自己衝突判定は、`MoveOnly` 時は「現ティックで抜ける尻尾先端を除く全セグメント」、`Grow` 時は「全セグメント」を対象とする。 |
| `FoodState` | `enum` | `Placed(CellPos)`（盤面上の未占有セル 1 箇所）、`BoardFull`（未占有セル 0 ＝ 全マス到達）。 |

### 2-3. スコア・速度・乱数・ティック進行

| 型名 | 種別 | 関連定数・不変条件・主要操作 |
| :--- | :--- | :--- |
| `ApplesEaten` | 値オブジェクト (`u16`) | `ZERO = 0`, `PER_SPEEDUP = 3`。`increment(self) -> Self`（飽和加算）。 |
| `Score` | 値オブジェクト (`u32`) | `ZERO = 0`, `PER_APPLE = 10`。`from_apples(ApplesEaten) -> Self`（飽和乗算）。 |
| `SpeedLevel` | 値オブジェクト (`u8`) | `INITIAL = 1`, `MAX = 10`。`from_apples(ApplesEaten) -> Self` は `min(INITIAL + apples / PER_SPEEDUP, MAX)` を返す。 |
| `TickInterval` | 値オブジェクト (`u16`) | ミリ秒単位のティック間隔。`INITIAL_MS = 140`, `STEP_DECREMENT_MS = 10`, `MIN_MS = 50`, `POLL_SLEEP_MS = 5`（対話入力ポーリング待機粒度）。`from_speed(SpeedLevel) -> Self` で `140 - (level - 1) * 10`（下限 `50`）を算出し、`to_time_span(self) -> dotrs::System::TimeSpan` を提供する。 |
| `RngSeed` | 値オブジェクト (`u64`) | `DEFAULT = 0x5EED_5A4E_2026_0103`（シード省略時のヘッドレス既定値、対話時は時刻由来シード生成可）。`parse(&str) -> Result<Self, DomainError>`。 |
| `TickCount` | 値オブジェクト (`u32`) | `ZERO = 0`。経過ティック数（飽和または上限監視加算）。 |
| `TickLimit` | 値オブジェクト (`u32`) | ヘッドレス実行時の最大ティック数。`MIN = 1`, `MAX = 100_000`, `DEFAULT = 5_000`。`create` / `parse` で範囲検証。 |

### 2-4. 進行フェーズ・入力・描画・エラー

| 型名 | 種別 | 関連定数・不変条件・主要操作 |
| :--- | :--- | :--- |
| `EndReason` | `enum` | `Victory`, `WallCollision`, `SelfCollision`, `UserQuit`, `TickLimitReached`, `ScriptCompleted`。ヘッドレス出力用の識別子変換 `as_tag(self) -> &'static str`（`victory`, `wall_collision`, `self_collision`, `user_quit`, `tick_limit_reached`, `script_completed`）を持つ。 |
| `PlayPhase` | `enum` | `Running`, `Paused`, `Ended(EndReason)`。複数の `bool` フラグ組み合わせを排除する。 |
| `PlayerCommand` | `enum` | `Turn(Direction)`, `StayCourse`, `TogglePause`, `Restart`, `Quit`。対話キー入力とヘッドレススクリプトの双方をこの型に正規化する。 |
| `ScriptRepeat` / `ScriptStep` / `InputScript` | 値オブジェクト | ヘッドレス用操作列。コマンド文字 `U`, `D`, `L`, `R`, `W`（向き維持で 1 ティック進行）, `P`（一時停止切替）, `Q`（即座に `UserQuit`）および繰り返し回数接頭辞 `<N><CMD>`（`ScriptRepeat::MIN = 1` 〜 `ScriptRepeat::MAX = 1000`、カンマ区切り、例: `"3R,2D,L,U"`）を `InputScript::parse(&str)` で事前検証する。 |
| `RenderStyle` / `GlyphPalette` | `enum` / 値オブジェクト | `AnsiColor`（既定）と `PlainAscii`（`--ascii` 指定時）。外枠・頭（`@`）・胴体（`o`）・尻尾または空セル（`.` または空白）・餌（`*`）・ANSI エスケープ文字列をすべて `GlyphPalette` の関連定数に閉じ込める。 |
| `ExecutionMode` | `enum` | `Interactive`, `Headless { script: Option<InputScript>, tick_limit: TickLimit }`。 |
| `DomainError` | `enum` | 盤面サイズ範囲外・数値解析失敗・スクリプト構文エラー・未知の CLI フラグ等を型安全に表現し、利用者向けの明瞭なメッセージを返す。 |