# dotrs-text-sample 技術仕様書 02: CLI 全 7 サブコマンド・XPath・Regex・E2E 検証仕様

## 1. CLI 全体構成と共通オプション（`src/cli.rs`）

### 1-1. サブコマンド一覧と終了コード規約

- `dotrs-text-sample --help`（`-h` / `help`）：ツール概要・全 7 サブコマンド・共通改行／文字コードオプション（「無指定時は変換なし」の明記を含む）・実行例を標準出力へ表示し、終了コード `0` で終了する。
- 引数なし起動、未知サブコマンド、不正オプション、入力パース失敗、クォータ超過、対象キー不在（`get`）、検証失敗（`validate`）、および検索不一致（`xpath` / `regex` の抽出モードで一致 `0` 件かつ `--allow-empty` 未指定時）は、標準エラーへ明瞭な理由を出力して非 `0` 終了コード（引数・実行エラー：`1`、クエリ不一致 `0` 件：`2`）で安全に終了する。

| サブコマンド | 主な役割 |
| :--- | :--- |
| `convert` | 全 6 形式（TOML / YAML / JSON・NDJSON / XML / CSV / KeyValue）の相互変換（文字コード・構造改行・値改行の個別制御対応） |
| `normalize` | 形式を変えずに構造改行コード・値内部改行コード・文字コードのみを安全に統一（構造化 6 形式＋プレーンテキスト `text` 対応） |
| `get` | ドットパス（`server.port`, `items.0.name` 等）による設定値・部分木の抽出 |
| `set` | ドットパスによる設定値の更新／追加（TOML / YAML / KeyValue はコメント・空行保持の無損失編集、`--in-place` 対応） |
| `xpath` | `XDocument` ＋ XPath サブセットによる XML 要素・属性・件数抽出（日本語 XML 自動判別・XXE 防御） |
| `regex` | 線形時間 PikeVM `Regex` によるパターン抽出（`text` / `json` / `csv` / `yaml` 構造化出力）およびテンプレート置換 |
| `validate` | 構文妥当性・`*Quota` 準拠・文字コード・改行種別の検査と診断サマリ出力 |

### 1-2. 共通入出力・改行・文字コードオプション

- `--in <FILE>`：入力ファイルパス（省略または `-` の場合は標準入力から読み取る）。
- `--out <FILE>`：出力ファイルパス（省略または `-` の場合は標準出力へ書き出す）。
- `--in-place`（`normalize` および `set` で利用可）：`--in <FILE>` で指定された元ファイルを変換結果で安全に上書き保存する（`--out` との同時指定、および標準入力に対する `--in-place` 指定は `InvalidOptionCombination` エラーとする）。
- `--in-encoding <auto|ENC>`（既定：`auto`）
- `--out-encoding <preserve|ENC>`（既定：`preserve` ＝ 無指定時は入力エンコーディングを維持）
- `--eol <preserve|lf|crlf>`（既定：`preserve` ＝ 無指定時は構造改行を変換しない）
- `--value-eol <preserve|lf|crlf>`（既定：`preserve` ＝ 無指定時は value 内部の改行を変換しない）

---

## 2. 各サブコマンド詳細仕様

### 2-1. `convert`（6 形式相互変換）

```text
dotrs-text-sample convert [--in <FILE>] [--out <FILE>]
  [--from <auto|toml|yaml|json|ndjson|xml|csv|kv>]
  [--to <auto|toml|yaml|json|ndjson|xml|csv|kv>]
  [--in-encoding <auto|ENC>] [--out-encoding <preserve|ENC>]
  [--eol <preserve|lf|crlf>] [--value-eol <preserve|lf|crlf>]
  [--null-policy <skip|empty|error>] [--xml-root <NAME>] [--root-key <KEY>]
  [--compact] [--toml-v11] [--unflatten]
```

- `--from` が `auto`（既定）のときは `--in` のファイル拡張子から自動判別する。
- `--to` が `auto`（既定）のときは `--out` のファイル拡張子から自動判別する（`--out` 省略時は `--to` の明示指定を必須とする）。
- 動作フロー：入力バイト列読込＆`SampleQuota` 検査 → `EncodingSpec` デコード＆入力構造改行検出 → 元形式パーサ（`TomlQuota` / `YamlQuota` / `XmlQuota` 適用）で `DataNode` 構築 → `--value-eol` が `lf` / `crlf` のときのみ文字列スカラー値を変換（省略時は無変換） → 出力形式へシリアライズし構造改行へ `--eol` を適用（省略時は入力の検出構造改行を維持） → `--out-encoding` でエンコード出力。

### 2-2. `normalize`（同一形式での改行・文字コード正規化）

```text
dotrs-text-sample normalize --in <FILE> [--out <FILE> | --in-place]
  [--format <auto|toml|yaml|json|ndjson|xml|csv|kv|text>]
  [--in-encoding <auto|ENC>] [--out-encoding <preserve|ENC>]
  [--eol <preserve|lf|crlf>] [--value-eol <preserve|lf|crlf>]
  [--toml-v11]
```

- `--eol`・`--value-eol`・`--out-encoding` がすべて無指定（`preserve`）の場合は、入力構文の検証のみを通した上で元のバイト表現をそのまま維持する。
- 構造化 6 形式で `--eol lf` または `--eol crlf` のみを指定し `--value-eol` を省略した場合、**value（CSV のクォート内セル、JSON/TOML/YAML/KV/XML の文字列値）内部の改行コードは一切書き換えず**、外側の構造改行（混在した `CRLF` / `LF` / `CR` を含む）だけを指定コードへ統一する。TOML / YAML / KeyValue の `#` コメントも維持する。
- `--format text`（または `.txt` / `.log` 拡張子自動判別）時は、プレーンテキスト全体の行末改行を `--eol` に従って統一する。

### 2-3. `get`（ドットパス値取得）

```text
dotrs-text-sample get [--in <FILE>] --key <DOT_PATH>
  [--format <auto|toml|yaml|json|ndjson|xml|csv|kv>]
  [--out-format <raw|json|toml|yaml>] [--in-encoding <auto|ENC>] [--toml-v11]
```

- 指定した `DotPath`（例：`server.port`, `items.1.title`, `root.item.@id`）に対応するノードを取得する。
- `--out-format raw`（既定）：対象がスカラー（`String`, `Int`, `Float`, `Bool`, `DateTime`, `Null`）の場合はクォートなしの生の値＋改行を標準出力へ出し、対象が `Map` または `Array` の場合は整形 JSON で出力する。`json` / `toml` / `yaml` 指定時は該当形式でシリアライズ出力する。
- 該当パスが存在しない場合は `KeyNotFound` として標準エラーへ出力し終了コード `1` を返す。

### 2-4. `set`（ドットパス値更新・コメント保持の無損失編集）

```text
dotrs-text-sample set --in <FILE> [--out <FILE> | --in-place]
  --key <DOT_PATH> --value <VAL>
  [--type <auto|string|int|float|bool|null>]
  [--format <auto|toml|yaml|json|xml|csv|kv>]
  [--in-encoding <auto|ENC>] [--out-encoding <preserve|ENC>]
  [--eol <preserve|lf|crlf>] [--value-eol <preserve|lf|crlf>] [--toml-v11]
```

- `--type`（既定 `auto`）：
  - `auto`：`true`/`false` → `Bool`、整数として解釈可能 → `Int`、浮動小数点として解釈可能 → `Float`、`null` → `Null`、それ以外 → `String`。
  - `string` / `int` / `float` / `bool` / `null` 明示時は指定型として厳密解釈する（例：`"080"` を文字列のまま保存したい場合は `--type string`）。
- TOML / YAML / KeyValue に対しては `TomlDocument` / `YamlDocument` / `KeyValueDocument` の無損失編集を用い、既存コメント・空行・指定外の改行コードを維持したまま対象キーを更新（未存在時は中間テーブル／マップを補完して追加）する。

### 2-5. `xpath`（XML XPath クエリ抽出、`src/query.rs`）

```text
dotrs-text-sample xpath [--in <FILE>] --expr <XPATH>
  [--mode <values|xml|count>] [--in-encoding <auto|ENC>] [--allow-empty]
```

- `dotrs::System::Xml::XDocument`（既定 `DtdPolicy::Prohibit`・`XmlQuota` 適用・日本語 XML 宣言自動判別）でパースし、XPath サブセット式 `--expr` を評価する。
- `--mode`：
  - `values`（既定）：一致した要素の内部テキストまたは属性値、もしくはスカラー評価結果を 1 件 1 行で出力する。
  - `xml`：一致した要素ノード群の XML 断片を 1 件ずつ出力する。
  - `count`：一致件数（整数）のみを出力し、0 件でも終了コード `0` で終了する。
- `values` / `xml` モードで一致件数が `0` 件のとき、`--allow-empty` 未指定なら終了コード `2`、`--allow-empty` 指定なら空出力で終了コード `0` とする。

### 2-6. `regex`（線形時間 PikeVM 正規表現抽出・構造化出力・置換、`src/query.rs`）

```text
dotrs-text-sample regex [--in <FILE>] [--out <FILE>] --pattern <REGEX>
  [--replace <TEMPLATE>]
  [--out-format <text|json|csv|yaml>]
  [-i | --ignore-case] [-m | --multiline] [-s | --dotall]
  [--in-encoding <auto|ENC>] [--out-encoding <preserve|ENC>]
  [--eol <preserve|lf|crlf>] [--allow-empty]
```

- `dotrs::System::Text::RegularExpressions::Regex`（Thompson NFA + PikeVM、ReDoS 耐性・線形時間保証）を使用する。
- **抽出モード（`--replace` 未指定時）**：
  - 入力テキストから全一致（上限 `SampleQuota::MAX_REGEX_MATCHES`）を走査し、各一致の `line`（1 始まり行番号）、`match`（全体一致文字列）、`groups`（キャプチャグループ `1..N` の配列）を収集する。
  - `--out-format`：
    - `text`（既定）：キャプチャグループがない場合は `<line>:<match>`、キャプチャグループがある場合は `<line>:<match>\t<g1>\t<g2>...` を 1 行ずつ出力。
    - `json`：`[{ "line": 1, "match": "...", "groups": ["..."] }, ...]` の JSON 配列で出力。
    - `csv`：`line,match,group_1,group_2,...` ヘッダ付き CSV として出力。
    - `yaml`：同構造の YAML シーケンスとして出力。
  - 一致 `0` 件時は `--allow-empty` 未指定なら終了コード `2`、指定時は空結果（`json` なら `[]`、`csv` ならヘッダのみまたは空）で終了コード `0` とする。
- **置換モード（`--replace <TEMPLATE>` 指定時）**：
  - テンプレート内の `$0`（全体一致）、`$1`..`$9`（番号付きキャプチャグループ）、`$$`（リテラル `$`）を展開して全一致箇所を置換し、`--eol`（無指定時は無変換）および `--out-encoding`（無指定時は入力維持）に従って `--out`（または標準出力）へ書き出す。一致 `0` 件でも元テキストを出力して終了コード `0` とする。

### 2-7. `validate`（構文・クォータ・改行／文字コード診断、`src/query.rs`）

```text
dotrs-text-sample validate [--in <FILE>]
  [--format <auto|toml|yaml|json|ndjson|xml|csv|kv>]
  [--in-encoding <auto|ENC>] [--toml-v11]
```

- 指定形式のパーサと `*Quota` を通して厳格検証し、成功時は以下の固定順序キー（LF 区切り）を標準出力へ出して終了コード `0` で終了する：
  - `valid=true`
  - `format=<toml|yaml|json|ndjson|xml|csv|kv>`
  - `encoding=<resolved_encoding_name>`
  - `structural_eol=<lf|crlf|cr|mixed|none>`
  - `root_kind=<map|array|element>`
  - `top_entries=<N>`
- 構文エラー・XXE 検出・クォータ超過時は標準エラーへ詳細理由を出力し終了コード `1` で終了する。

---

## 3. 同梱サブプロセス E2E テスト仕様（`tests/main.rs`、全 8 シナリオ）

`harness = false`・`#![no_std]`・`#![no_main]`・`#![forbid(unsafe_code)]` で実装し、3 段バイナリパス解決（`DOTRS_TEXT_SAMPLE_BIN` → `CARGO_BIN_EXE_dotrs-text-sample` → `current_exe()` 相対探索）と `TempDirectory` を用いて、実バイナリのサブプロセス起動で以下の全 8 シナリオを検証する。

1. **CLI ヘルプと異常系防御**：`--help` の終了コード `0`、引数なし・未知フラグ・stdin での `--from` 省略・`--in-place` と `--out` 同時指定・不正正規表現・未存在キー `get` がすべてパニックせず非 `0` で安全終了すること。
2. **全 6 形式（TOML → YAML → JSON → XML → KeyValue → TOML、および CSV ⇔ JSON/YAML）横断ラウンドトリップ**：日本語文字列・数値・真偽値・ネスト構造・YAML アンカー／マージを含む設定データが全形式間の連続 `convert` と `get` 検証で欠落なく一致すること。
3. **文字コード変換連携（Shift_JIS / EUC-JP / UTF-16LE ⇔ UTF-8）と無指定時の文字コード維持**：`dotrs::System::Text::Encoding` で生成した Shift_JIS 日本語 CSV を `--in-encoding sjis --out-encoding utf-8` で JSON へ変換して日本語値が完全一致すること、および `--out-encoding` 無指定で `normalize` / `set` した際に元の文字コードが勝手に変わらないこと。
4. **「無指定時は変換なし」＆ 構造改行（`--eol`）と値改行（`--value-eol`）の完全独立 E2E**：
   - 値の中に `"1行目\r\n2行目"`（CRLF）や `"A\nB"`（LF）を含み、外側の構造改行に `CRLF` と `LF` が混在する CSV / JSON / TOML / YAML / XML に対し：
     - ① `--eol`・`--value-eol` ともに無指定の `normalize` ではバイト列が無変換で維持されること。
     - ② `--eol lf` のみ指定（`--value-eol` 無指定）すると、ファイル外側の構造改行はすべて `LF` に統一される一方、パースし直した value 内部の `"\r\n"` は 1 バイトも失われず `"\r\n"` のまま保持されること。
     - ③ `--eol crlf` のみ指定（`--value-eol` 無指定）すると、ファイル外側の構造改行はすべて `CRLF` に統一される一方、value 内部の `"\n"` は `"\r\n"` に汚染されず `"\n"` のまま保持されること。
     - ④ `--eol lf --value-eol lf` を両方明示指定したときのみ、構造改行と value 内部の改行の双方が `LF` に変換されること。
5. **`TomlDocument` / `YamlDocument` コメント・空行・改行保持の無損失 `set --in-place`**：`#` コメントと空行、および既存の `CRLF` 構造改行を持つ `.toml` / `.yaml` に対して `--eol` 無指定で `set --in-place --key server.port --value 9090 --type int` を実行し、対象値だけが `9090` に更新され、全コメント・空行・`CRLF` 改行がそのまま残ること。
6. **日本語 XML `xpath` 抽出と `DtdPolicy::Prohibit` による XXE 遮断**：Shift_JIS XML 宣言を持つ日本語 XML ファイルから `--in-encoding auto` のまま `xpath --expr "//service[@enabled='true']/endpoint"` 等で値・件数が正確に抽出できること、および `<!DOCTYPE foo [ <!ENTITY xxe ...> ]>` を含む悪意ある XML が `xpath` / `validate` / `convert` で確実に拒否（非 `0` 終了）されること。
7. **PikeVM `regex` 構造化抽出（`json` / `csv` / `yaml`）とテンプレート置換**：複数行のアクセスログから名前／番号付きキャプチャグループで日時・レベル・メッセージを抽出し、`--out-format json` および `--out-format csv` で構造化データとして再パース検証できること、ならびに `--replace` でマスキング置換と不一致時の終了コード `2`（`--allow-empty` 時は `0`）が正しく動作すること。
8. **`validate` 診断サマリと `*Quota` 超過防御**：正常な 6 形式ファイルの `validate` 出力（`valid=true`, `structural_eol=mixed` 等の検出）を確認し、さらに深すぎるネスト構造の JSON / YAML / XML / TOML がスタックオーバーフローやパニックを起こさず非 `0` 終了コードで安全に遮断されること。