# dotrs-tetris 技術仕様書 01: ドメインモデル・SRS 回転系・不変条件

## 1. 設計原則

`dotrs-tetris` は `dotrs`（`default-features = false`, `features = ["standalone-runtime"]`）のみに依存する `#![no_std]` + `alloc` 構成の自己完結型モダン・テトリス実装である。以下のドメイン設計規約および安全性規約を全モジュールに適用する。

1. **DDD 値オブジェクト設計と生リテラル禁止**
   - 算術の単位元（`0` / `1`）を除くすべての固定値（盤面寸法の範囲・既定値、ミノ相対座標、SRS 壁蹴りオフセット、重力周期、ロック猶予、得点テーブル、描画文字・ANSI 配色など）を関数や条件分岐の中に直書きすることを禁止し、必ず対応するドメイン型の関連定数または `enum` に集約する。
   - コマンドライン引数（`&str`）および端末 I/O（`dotrs::System::Console`）とのプリミティブ変換は `main.rs` と `term.rs`（I/O 境界層）で即座に完結させ、`domain.rs` / `piece.rs` / `board.rs` / `game.rs`（純粋コア層）の公開関数引数・戻り値・公開フィールドに生の数値・文字・`bool` フラグを露出させない。
2. **dotrs コンストラクタ命名規約の厳守**
   - 失敗しない構築のみ `new*` を用い、不変条件の検証を伴い `Result`（または `Option`）を返す構築は `create*` / `parse*` / `try_*` に統一する（`fn new* -> Result` は禁止）。既定値は関連定数 `DEFAULT` として定義する。
3. **完全 Panic-Free ＆ 直接添字・範囲スライスゼロ**
   - 製品コードおよび `tests/main.rs` を含む全 `.rs` ファイルで `unwrap(` / `expect(` / `panic!` / `todo!` / `unimplemented!` / `unreachable!` / `assert!` / `assert_eq!` / `assert_ne!` を一切使用しない。
   - 配列・スライス・文字列への直接添字 `buf[i]`、範囲スライス `&s[a..b]` / `&s[a..]` / `&s[..b]`、`split_at(` / `split_at_mut(` を一切使用せず、`.get(...)` / `.get_mut(...)`・イテレータ・`checked_*` / `saturating_*` のみで境界安全に実装する。

---

## 2. モジュール構成と責務境界

テストを含む全 `.rs` ファイルが `cargo fmt --all` 適用後に 800 行以下（目安 200〜560 行）に収まるよう、以下の責務に分割する。各モジュールの公開宣言は `pub use` 群（ASCII 昇順）→ `pub mod` 群（ASCII 昇順）の順に整列する。

- `src/main.rs`：`#![no_std]` / `#![no_main]` / `#![forbid(unsafe_code)]` / `dotrs::entry!`、CLI 引数解析とドメイン型への即時変換、対話モード／ヘッドレスモードの起動振り分け
- `src/domain.rs`：空間寸法・座標・時間・速度・ロック猶予・得点・進行状態・描画設定・ヘッドレス入力スクリプトの全ドメイン型と関連定数
- `src/piece.rs`：7 種テトロミノ形状、4 回転状態、SRS 壁蹴りオフセット定数表、ビットマスク走査式 `SevenBag` 抽選器、`NextQueue`
- `src/board.rs`：底面基準（`y = 0` が床）の `Vec<BoardRow>` 盤面管理、`.get()` / `.get_mut()` による衝突・着地判定、`retain` による添字ゼロ行消去
- `src/game.rs`：純粋状態機械（スポーン、移動、SRS 回転、ゴースト算出、ソフト／ハードドロップ、ホールド、重力・ロックディレイ進行、3-Corner T-Spin・Back-to-Back・REN コンボ・Perfect Clear 計算、終了判定）
- `src/render.rs`：盤面（固定セル・ゴースト・操作ミノ）およびサイド HUD パネルの 1 フレーム文字列生成、ヘッドレス最終結果出力整形
- `src/term.rs`：`dotrs::System::Console` による非ブロッキング入力、基準ティック進行、`ShutdownSignal` および `Drop` ガードによる端末状態復元
- `tests/main.rs`：`harness = false` の同梱サブプロセス E2E テスト

---

## 3. 座標系とドメイン型一覧（`src/domain.rs` / `src/board.rs`）

### 3-1. 盤面座標系（底面基準・上向き正）

SRS 壁蹴り表の標準座標系および添字ゼロの行消去と整合させるため、盤面座標は以下の定義に統一する。

- 列座標 `x`：左端を `0`、右端を `width - 1` とする（右向きが `+x`）。
- 行座標 `y`：**最下段の床を `0`**、可視最上段を `height - 1` とする（**上向きが `+y`**）。
- スポーン余白行：可視領域の直上に `SpawnBufferRows::COUNT`（`4` 行：`height .. height + 4`）を保持する。総保持行数は `height + 4` 行とする。
- 行消去アルゴリズム：`Vec<BoardRow>` に対して `rows.retain(|r| !r.is_full())` で満杯行を除去し、減った行数分だけ `BoardRow::empty(width)` を末尾（上部）へ `push` することで、添字演算を一切使わずに段下げを完結させる。

### 3-2. 主要ドメイン型と不変条件

| 区分 | ドメイン型 | 関連定数・保証する不変条件 |
| :--- | :--- | :--- |
| **盤面寸法** | `BoardWidth` | `MIN = 6`, `MAX = 24`, `DEFAULT = 10`。`create(u16)` / `parse(&str)` で検証（最小幅 6 でも長さ 4 の `I` ミノが中央出現・移動可能）。 |
| **盤面寸法** | `BoardHeight` | `MIN = 8`, `MAX = 40`, `DEFAULT = 20`（可視行数）。`create(u16)` / `parse(&str)` で検証。 |
| **盤面寸法** | `SpawnBufferRows`, `BoardSize` | `SpawnBufferRows::COUNT = 4`。`BoardSize` は `BoardWidth` と `BoardHeight` を保持し、総行数 `total_rows()` を `checked_add` で算出。 |
| **座標** | `ColIndex`, `RowIndex`, `CellPos` | 盤面内（`0..width`, `0..total_rows`）に収まる確定セル座標。 |
| **基準座標** | `AnchorPos`, `CellOffset`, `SpawnOffset` | `AnchorPos { x: i16, y: i16 }` は操作中ミノのローカル枠左下原点（壁際回転のため負値を許容）。初期出現位置は `x = (width - TetrominoKind::BOUNDING_SPAN) / 2`、`y = height - SpawnOffset::TOP_MARGIN`（`TOP_MARGIN = 3`：全 7 種の初期 4 セルが可視上部に即座に表示され、上向き回転・壁蹴りは上部余白 4 行で吸収）。 |
| **モード・目標** | `GameMode`, `TargetLines` | `Marathon`（既定・エンドレス）または `Sprint(TargetLines)`（`TargetLines`: `MIN = 1`, `MAX = 999`、到達時点で `Victory`）。 |
| **時間・重力** | `FrameInterval`, `SpeedLevel`, `GravityTicks` | 基準ティック周期 `FrameInterval::BASE_MS = 50`（50ms）。`SpeedLevel` は `MIN = 1` 〜 `MAX = 15`（`DEFAULT = 1`、`LinesCleared::PER_LEVEL = 10` ライン消去ごとに 1 上昇し `MAX` で飽和）。レベル別の自然落下周期 `GravityTicks` は §3-3 に従う。 |
| **接地猶予** | `LockDelayTicks`, `LockResetQuota`, `GroundState` | 接地猶予 `LockDelayTicks::DEFAULT = 10`（基準 50ms × 10 ＝ 500ms）。接地中の移動・回転成功による猶予リセット上限 `LockResetQuota::MAX = 15`。過去最低到達行 `lowest_y` を下回る段へ降りた時点で猶予タイマを `0`、クォータを `MAX` に回復する。 |
| **ホールド・履歴** | `HoldSlot`, `HoldPermission`, `LastActionKind` | `HoldSlot`（`Empty \| Occupied(TetrominoKind)`）。`HoldPermission`（`Available \| LockedUntilLock`）で 1 固定につき 1 回のみホールドを許可。`LastActionKind`（`Rotation \| NonRotation`）で T-Spin 条件を追跡。 |
| **消去・得点** | `ClearKind`, `BackToBackState`, `ComboState`, `Score`, `LinesCleared` | 消去種別・B2B 状態（`Inactive \| Active`）・連続消去 REN（`None \| Chain(u16)`）・累計得点・累計消去ライン数。すべての加算・乗算を `saturating_*` / `checked_*` で処理する。 |
| **進行・終了** | `PlayPhase`, `EndReason`, `RngSeed`, `TickCount`, `TickLimit` | `PlayPhase` は `Running \| Paused \| Ended(EndReason)`。`EndReason` は `Victory \| TopOut \| UserQuit \| TickLimitReached \| ScriptCompleted`。`TickLimit::DEFAULT = 10_000`（`MIN = 1`, `MAX = 1_000_000`）。 |
| **描画・入力** | `RenderStyle`, `GlyphPalette`, `ScriptCommand`, `InputScript` | `RenderStyle` は `AnsiColor`（既定）/ `PlainAscii`（`--ascii`）。7 種ミノ色・枠線・ゴースト表現を `GlyphPalette` に集約。`InputScript::parse` でヘッドレス操作列を事前検証。 |

### 3-3. レベル別重力周期テーブル（`SpeedLevel -> GravityTicks`）

基準 1 ティック ＝ 50ms とし、各 `SpeedLevel` で 1 段自然落下するまでに要するティック数を以下のように定義する。

| SpeedLevel | 1 | 2 | 3 | 4 | 5 | 6 | 7 | 8 | 9 | 10 | 11..=13 | 14..=15 |
| :--- | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: |
| **GravityTicks** | 16 | 14 | 12 | 10 | 8 | 7 | 6 | 5 | 4 | 3 | 2 | 1 |
| **実時間相当** | 800ms | 700ms | 600ms | 500ms | 400ms | 350ms | 300ms | 250ms | 200ms | 150ms | 100ms | 50ms |

---

## 4. 7 種テトロミノ形状・SRS 壁蹴り・7-Bag 抽選（`src/piece.rs`）

### 4-1. ミノ形状のローカル相対座標（左下原点 `(0, 0)`・右 `+x`・上 `+y`）

`TetrominoKind` は `I, O, T, S, Z, J, L` の 7 種、`RotationState` は `North`（出現向き）, `East`（右 90 度）, `South`（180 度）, `West`（左 90 度）の 4 状態とする。スポーン中央寄せ計算用の基準枠幅は `TetrominoKind::BOUNDING_SPAN = 4` とする。各状態の 4 セル相対座標 `(dx, dy)` は以下の定数テーブルで定義する。

- **`I`（4×4 枠 `0..=3`）**
  - `North`: `[(0, 2), (1, 2), (2, 2), (3, 2)]`
  - `East`:  `[(2, 3), (2, 2), (2, 1), (2, 0)]`
  - `South`: `[(0, 1), (1, 1), (2, 1), (3, 1)]`
  - `West`:  `[(1, 3), (1, 2), (1, 1), (1, 0)]`
- **`O`（全回転状態で同一の 2×2）**
  - 全状態: `[(1, 1), (2, 1), (1, 2), (2, 2)]`
- **`T`（3×3 枠 `0..=2`、中心 `(1, 1)`）**
  - `North`: `[(0, 1), (1, 1), (2, 1), (1, 2)]`
  - `East`:  `[(1, 2), (1, 1), (1, 0), (2, 1)]`
  - `South`: `[(0, 1), (1, 1), (2, 1), (1, 0)]`
  - `West`:  `[(1, 2), (1, 1), (1, 0), (0, 1)]`
- **`S`（3×3 枠 `0..=2`）**
  - `North`: `[(0, 1), (1, 1), (1, 2), (2, 2)]`
  - `East`:  `[(1, 2), (1, 1), (2, 1), (2, 0)]`
  - `South`: `[(0, 0), (1, 0), (1, 1), (2, 1)]`
  - `West`:  `[(0, 2), (0, 1), (1, 1), (1, 0)]`
- **`Z`（3×3 枠 `0..=2`）**
  - `North`: `[(0, 2), (1, 2), (1, 1), (2, 1)]`
  - `East`:  `[(2, 2), (2, 1), (1, 1), (1, 0)]`
  - `South`: `[(0, 1), (1, 1), (1, 0), (2, 0)]`
  - `West`:  `[(1, 2), (1, 1), (0, 1), (0, 0)]`
- **`J`（3×3 枠 `0..=2`）**
  - `North`: `[(0, 2), (0, 1), (1, 1), (2, 1)]`
  - `East`:  `[(1, 2), (2, 2), (1, 1), (1, 0)]`
  - `South`: `[(0, 1), (1, 1), (2, 1), (2, 0)]`
  - `West`:  `[(1, 2), (1, 1), (0, 0), (1, 0)]`
- **`L`（3×3 枠 `0..=2`）**
  - `North`: `[(0, 1), (1, 1), (2, 1), (2, 2)]`
  - `East`:  `[(1, 2), (1, 1), (1, 0), (2, 0)]`
  - `South`: `[(0, 0), (0, 1), (1, 1), (2, 1)]`
  - `West`:  `[(0, 2), (1, 2), (1, 1), (1, 0)]`

### 4-2. SRS 壁蹴り（Wall Kick）5 段階オフセット表（右 `+x`・上 `+y`）

回転要求（`RotationDir::Cw` または `RotationDir::Ccw`）を受けた際、遷移先の `RotationState` に対して以下の 5 候補オフセット `(kx, ky)` を先頭からイテレータで順に試行し、4 セルすべてが盤面境界内かつ未占有である最初の候補を採用する。全 5 候補が衝突する場合は回転不成立（状態不変）とする。

- **`J, L, S, T, Z` 共通テーブル**
  - `North -> East`:  `[(0, 0), (-1, 0), (-1,  1), (0, -2), (-1, -2)]`
  - `East -> North`:  `[(0, 0), ( 1, 0), ( 1, -1), (0,  2), ( 1,  2)]`
  - `East -> South`:  `[(0, 0), ( 1, 0), ( 1, -1), (0,  2), ( 1,  2)]`
  - `South -> East`:  `[(0, 0), (-1, 0), (-1,  1), (0, -2), (-1, -2)]`
  - `South -> West`:  `[(0, 0), ( 1, 0), ( 1,  1), (0, -2), ( 1, -2)]`
  - `West -> South`:  `[(0, 0), (-1, 0), (-1, -1), (0,  2), (-1,  2)]`
  - `West -> North`:  `[(0, 0), (-1, 0), (-1, -1), (0,  2), (-1,  2)]`
  - `North -> West`:  `[(0, 0), ( 1, 0), ( 1,  1), (0, -2), ( 1, -2)]`
- **`I` 専用テーブル**
  - `North -> East`:  `[(0, 0), (-2, 0), ( 1, 0), (-2, -1), ( 1,  2)]`
  - `East -> North`:  `[(0, 0), ( 2, 0), (-1, 0), ( 2,  1), (-1, -2)]`
  - `East -> South`:  `[(0, 0), (-1, 0), ( 2, 0), (-1,  2), ( 2, -1)]`
  - `South -> East`:  `[(0, 0), ( 1, 0), (-2, 0), ( 1, -2), (-2,  1)]`
  - `South -> West`:  `[(0, 0), ( 2, 0), (-1, 0), ( 2,  1), (-1, -2)]`
  - `West -> South`:  `[(0, 0), (-2, 0), ( 1, 0), (-2, -1), ( 1,  2)]`
  - `West -> North`:  `[(0, 0), ( 1, 0), (-2, 0), ( 1, -2), (-2,  1)]`
  - `North -> West`:  `[(0, 0), (-1, 0), ( 2, 0), (-1,  2), ( 2, -1)]`
- **`O` ミノ**：回転しても占有セルが変わらないため `(0, 0)` のみで回転状態を更新する。

### 4-3. 添字ゼロ `SevenBag` 抽選器と `NextQueue`

- `SevenBag` は残り候補を表す 7 ビットマスク（初期値 `SevenBag::FULL_MASK = 0b0111_1111`）を保持する。
- 1 個取り出す際は、マスクが `0` であれば `FULL_MASK` に再充填した上で、`count_ones()` 個の有効ビットから `dotrs::System::Random` で `0..count` の乱数順位を 1 つ選び、定数配列 `TetrominoKind::ALL` のイテレータ走査（`.filter(...).nth(...)`）で該当ミノを取得して対応ビットをクリアする。これにより配列添字・要素スワップを一切使わずに完全一様な 7 種 1 巡抽選を保証する。
- `NextQueue` は常に先読み `NextQueue::PREVIEW_LEN`（`3` 個）を保持し、1 個消費するたびに `SevenBag` から 1 個補充する。