# dotrs-snake

`dotrs`（非通信最小構成：`standalone-runtime`, `process`）単一依存だけで構築された、**外部クレート依存ゼロ・`#![no_std]`・`#![forbid(unsafe_code)]`・Panic-Free・非通信最小リンク**の自己完結型ターミナル スネークゲームです。

仕様駆動開発とドメイン駆動設計（DDD）の値オブジェクトパターンを組み合わせ、ゲームルール・境界値・描画記号をすべて型と関連定数へ集約しています。Windows（MSVC）および Linux（Debian `glibc` / Alpine `musl`）の 3 環境で動作し、`ws2_32.dll` / `secur32.dll` / `crypt32.dll` / `ncrypt.dll` / `libssl` / `libcrypto` を一切リンクしません。

## 仕様書

- [仕様書 01: ドメインモデル・型設計規約](./spec/01-domain-model.md)
- [仕様書 02: ゲーム状態機械・CLI・E2E 検証仕様](./spec/02-game-and-cli.md)

## DDD 値オブジェクト設計概要

| ルール | 内容 |
| :--- | :--- |
| **D1: マジックリテラル禁止** | 算術単位元 `0` / `1` を除き、盤面サイズ・初期蛇長・得点・加速間隔・ティック上限・反復上限・描画記号・ANSI エスケープ文字列・出力キー名をすべて `src/domain.rs` の関連定数または `enum` に集約。 |
| **D2: Parse, don't validate** | ドメイン型の内部フィールドは非公開とし、失敗しない構築のみ `new*`、`Result` / `Option` を返す構築は `create*` / `parse*` / `try_*` に統一。 |
| **D3: コア層のプリミティブ露出ゼロ** | 純粋状態機械 `src/game.rs` の公開構造体フィールドおよび公開関数の引数・戻り値に生プリミティブ（`u8`〜`usize`, `i32`, `bool`, `char`, `&str`）を一切露出しない。 |

## CLI オプションと使用例

| オプション | 説明 |
| :--- | :--- |
| `-h`, `--help` | 使用方法・キー操作・オプション一覧を表示して終了コード `0` で終了 |
| `--width <6..60>` | 盤面の幅（既定: `20`） |
| `--height <6..60>` | 盤面の高さ（既定: `15`） |
| `--seed <u64>` | 乱数シード（省略時: ヘッドレスは既定固定値、対話モードはエントロピー由来） |
| `--wrap` | 外周ワープを有効化（省略時: 外周衝突で終了） |
| `--ascii` | ANSI カラーシーケンスを使用しないプレーン ASCII 描画 |
| `--headless` | 端末制御・待機を行わず高速実行し、結果サマリと最終盤面を標準出力へ出力 |
| `--script <SEQ>` | 操作列スクリプトを実行（指定時はヘッドレスを暗黙有効化。例: `"3R,2D,L,U"`） |
| `--max-ticks <1..100000>` | ヘッドレス実行時の最大ティック数（既定: `5000`） |

### 実行例

```sh
# 対話モードで起動（20x15、ANSI カラー、壁衝突あり）
dotrs-snake

# 外周ワープ＋プレーン ASCII で起動
dotrs-snake --wrap --ascii --width 24 --height 16

# ヘッドレスで決定論的にスクリプト実行（右壁衝突）
dotrs-snake --headless --width 6 --height 6 --seed 42 --script "3R"

# 6x6 ハミルトン閉路（36 ステップ）を 35 周して全マス到達クリア
dotrs-snake --headless --width 6 --height 6 --seed 42 --max-ticks 2000 \
  --script "2R,U,4L,U,4R,U,5L,5D,5R,U,4L,U,2R,..."
```

### 対話モード操作

- 移動: 矢印キー（`↑` `↓` `←` `→`）または `W` `A` `S` `D`（大小文字両対応）
- 一時停止／再開: `P`
- リスタート: `R`
- 終了: `Q` または `Esc`、`Ctrl+C`（`ShutdownSignal` 検知時）

終了時・中断時は `Drop` ガードにより代替スクリーン復帰・カーソル表示・色リセットを確実に行います。非対話端末で `--headless` / `--script` なしに起動された場合もパニックせず、案内メッセージを出力して終了コード `1` で終了します。

### ヘッドレス出力フォーマット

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

`reason` は `victory` / `wall_collision` / `self_collision` / `user_quit` / `tick_limit_reached` / `script_completed` のいずれかです。

## 終了コード

| コード | 意味 |
| :---: | :--- |
| `0` | 正常完了（`-h` / `--help` を含む） |
| `1` | CLI 引数エラーまたは非対話端末での対話起動エラー |

## このフォルダだけを別ディレクトリへコピーして単体ビルド・テストする手順

本フォルダはルートワークスペースに依存しない完全自己完結構成（`Cargo.toml` + `.cargo/config.toml` + `spec/` + `src/` + `tests/`）になっています。

1. `samples/dotrs-snake` フォルダを任意の別ディレクトリへ丸ごとコピーします（`target/` や `Cargo.lock` はコピー不要）。
2. コピー先の `Cargo.toml` にある `[dependencies]` 内 1 行の `path` を、配置先の `dotrs` への相対パスまたは絶対パスへ書き換えます。

   ```toml
   [dependencies]
   dotrs = { path = "<dotrs の配置パス>/crates/dotrs", default-features = false, features = ["standalone-runtime", "process"] }
   ```

3. コピー先ディレクトリで以下を実行すると、他ファイルを一切追加せずに単体ビルド・同梱 E2E テスト全件を実行できます。

   ```sh
   cargo build
   cargo test
   ```

## ライセンスと権利帰属方針

本サンプルのソースコードおよびドキュメントは [MIT License](../../LICENSE) の下で公開しています。

本プロジェクトは開発者自身の用途および `dotrs` エコシステムの実証のために構築しているサンプル集であり、サプライチェーン安全性の維持および著作権の単一性（オーナー単独での完全な権利保持、ならびに将来の商用ライセンス提供・権利帰属に関する契約柔軟性）を確保するため、**外部からの Pull Request（コードおよび文書の提供）は受け付けておりません**。

## 免責事項・商標について

- 本プロジェクトは個人の独立した研究開発プロジェクトであり、Microsoft Corporation とは一切関係ありません（提携、承認、後援、支援等を受けたものではありません）。記載されている `.NET`、`C#`、`Windows` 等の名称は、米国 Microsoft Corporation の米国およびその他の国における登録商標または商標です。
- 本プロジェクトは Google LLC とも提携・承認等の関係にはありません。記載されている `Gemini` および関連ツール名称は Google LLC の商標です。
