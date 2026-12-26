# dotrs-text-sample 技術仕様書 01: アーキテクチャ・2 軸改行／文字コード保護・6 形式相互変換仕様

## 1. 位置づけと Cargo Features 境界

`dotrs-text-sample` は、`dotrs` v1.3 のみに依存する `#![no_std]` + `alloc`・`#![no_main]`・`#![forbid(unsafe_code)]` 構成の構造化データ・設定ファイル・テキスト実用 CLI ツールである。

- **依存定義（`Cargo.toml`）**：
  - `dotrs = { path = "../../../dotrs/crates/dotrs", default-features = false, features = ["standalone-runtime", "fs", "process", "encoding", "json", "regex", "toml", "yaml", "xml"] }`
  - crates.io 外部依存ゼロ。`dotrs` 常時有効領域の `System::Text::Csv` および `System::Text`（`KeyValueDocument` / `KeyValueText`）と合わせ、**全 6 構造化フォーマット（TOML / YAML / JSON［NDJSON 含む］/ XML / CSV / KeyValue）＋ 13 種文字コード変換 ＋ XPath クエリ ＋ 線形時間 PikeVM 正規表現** を単一バイナリで提供する。
  - `net` / `tls` / `ws` / `crypto` を一切有効化しないため、Windows MSVC / Debian glibc / Alpine musl の全 3 環境で禁止 6 ライブラリ（`ws2_32.dll`, `secur32.dll`, `crypt32.dll`, `ncrypt.dll`, `libssl`, `libcrypto`）のリンクは **0 件** となる。

---

## 2. 厳格設計原則

1. **「無指定時は変換なし（Preserve 既定）」の原則**
   - 構造改行（`--eol`）、値内部の改行（`--value-eol`）、出力文字コード（`--out-encoding`）はいずれも既定値を `Preserve`（無変換・入力維持）とする。ユーザーが明示的に指定した軸のみを変換し、指定していない軸のバイト表現・改行種別を暗黙に書き換えない。
2. **DDD 値オブジェクト設計とマジックリテラル排除**
   - 算術の単位元（`0` / `1`）を除く固定値（入力サイズ上限、ネスト深さ上限、正規表現一致件数上限、既定 XML ルート名、エスケープ記号、終了コード等）をロジック内へ直書きせず、ドメイン型の関連定数または `enum` に集約する。
   - ファイルパス・CLI 引数文字列・生バイト列は境界層（`cli.rs` / `text_io.rs`）でドメイン型へ即時変換し、内部処理層に未検証の生プリミティブを露出させない。
   - コンストラクタ命名は、失敗しない構築のみ `new*` とし、`Result` または `Option` を返す検証付き構築は `create*` / `parse*` / `load*` / `try_*` に統一する（`fn new* -> Result` は禁止）。
3. **完全 Panic-Free・直接添字ゼロ・範囲スライスゼロ**
   - 製品コードおよび `tests/` を含む全 `.rs` ファイルで `unwrap(` / `expect(` / `panic!` / `todo!` / `unimplemented!` / `unreachable!` / `assert!` / `assert_eq!` / `assert_ne!` を一切使用しない。
   - 直接添字 `buf[i]`、範囲スライス `&s[a..b]` / `&s[a..]` / `&s[..b]`、`split_at(` / `split_at_mut(` を一切使用せず、`.get(...)` / `.get_mut(...)`・イテレータ（`.chars()`, `.bytes()`, `.peekable()`, `.skip()`, `.take()`）・`dotrs::System::IO::SliceCursor`・`checked_*` / `saturating_*` で実装する。

---

## 3. モジュール分割（`cargo fmt` 適用後 全ファイル 800 行以下厳守）

各モジュールの公開宣言は `pub use` 群（ASCII 昇順）→ `pub mod` / `mod` 群（ASCII 昇順）に整列する。

- `src/main.rs`：`#![no_std]` / `#![no_main]` / `#![forbid(unsafe_code)]` / `dotrs::entry!`、CLI 起動と終了コード制御
- `src/cli.rs`：全 7 サブコマンドとオプションの解析・ヘルプ文生成
- `src/codec_struct.rs`：TOML（v1.0 / v1.1）・YAML 1.2.2・JSON / NDJSON と `DataNode` の相互変換、および `TomlDocument` / `YamlDocument` によるコメント・空白保持の無損失 `set` / `normalize`
- `src/codec_tabular.rs`：XML 1.0（`XDocument`・文字参照 `&#xD;` 保護・`DtdPolicy::Prohibit`）・CSV（クォート境界認識改行制御）・KeyValue と `DataNode` の相互変換
- `src/domain.rs`：フォーマット種別・改行ポリシー 2 種・文字コード指定・ドットパス・型ヒント・クォータ・エラー型（`TextSampleError`）
- `src/model.rs`：順序保持中間木 `DataNode`、`DotPath` 探索・更新、フラット展開／ネスト復元、値内部改行ポリシーの再帰適用
- `src/query.rs`：`XDocument` XPath 抽出器、PikeVM `Regex` 抽出（`text` / `json` / `csv` / `yaml` 構造化出力）・置換器、`validate` 診断器
- `src/text_io.rs`：13 種 `Encoding` 自動判別・デコード／エンコード、構造改行検出・変換エンジン、安全な `--in-place` 書き戻し
- `tests/main.rs`（必要に応じて `tests/fixtures.rs` を分離）：`harness = false` のサブプロセス E2E テスト（全 8 シナリオ）

---

## 4. ドメイン値オブジェクトと「構造改行 × 値改行」2 軸分離モデル（`src/domain.rs` / `src/text_io.rs`）

### 4-1. フォーマット種別と拡張子自動判別

- `DataFormat`：`Toml` / `Yaml` / `Json` / `Ndjson` / `Xml` / `Csv` / `KeyValue`
  - 拡張子マッピング（ASCII 大小文字無視）：
    - `.toml` → `Toml`
    - `.yaml`, `.yml` → `Yaml`
    - `.json` → `Json`
    - `.ndjson`, `.jsonl` → `Ndjson`
    - `.xml`, `.csproj`, `.props`, `.targets`, `.config`, `.svg`, `.xhtml` → `Xml`
    - `.csv` → `Csv`
    - `.kv`, `.env`, `.ini`, `.properties` → `KeyValue`
- `NormalizeTargetFormat`：`Structured(DataFormat)` / `PlainText`（`.txt`, `.log`, `.md` 等、または `--format text` 明示時）。
- 標準入力（`--in` 省略または `-`）から読み取る際、`--from` / `--format` が `auto`（省略）の場合は `TextSampleError::FormatRequiredForStdin` を返して明示指定を促す。

### 4-2. 構造改行ポリシー（`DocEolPolicy`）と値改行ポリシー（`ValueEolPolicy`）

1. **`DocEolPolicy`（`--eol <preserve|lf|crlf>`、省略時の既定値：`Preserve`）**
   - ファイル構造（キー定義行、テーブル／タグ間、コメント行、NDJSON 行末、CSV のクォート外レコード終端、プレーンテキスト行末）の改行のみを制御する。
   - `Preserve`（無指定時）：
     - `normalize`・`set` では、既存の構造改行（各行の `\r\n` / `\n` / `\r`、混在含む）を一切変換せず元のまま保持する。
     - `convert`（別フォーマットへの新規シリアライズ）では、入力テキストから検出した主要構造改行（`DetectedEol`：先頭に出現した構造改行が `\r\n` なら `"\r\n"`、`\n` または改行なしなら `"\n"`、`\r` なら `"\r"`）を引き継いで出力し、無指定時に暗黙の改行変換を行わない。
   - `Lf`（`--eol lf` 明示時）：構造改行のみをすべて `"\n"` に統一する。
   - `Crlf`（`--eol crlf` 明示時）：構造改行のみをすべて `"\r\n"` に統一する。

2. **`ValueEolPolicy`（`--value-eol <preserve|lf|crlf>`、省略時の既定値：`Preserve`）**
   - 構造化データ内の**文字列スカラー value の中身**に含まれる改行コードのみを、`DocEolPolicy` とは完全に独立して制御する。
   - `Preserve`（無指定時）：パースされた文字列 value の中身にある `\n`・`\r\n`・`\r`（および混在）に一切触れず、元のバイト列のまま保護する。外側に `--eol lf` や `--eol crlf` が指定されても value 内部の改行は変化しない。
   - `Lf`（`--value-eol lf` 明示時）：すべての文字列 value 内部の `\r\n` および単独 `\r` を `\n` に統一する。
   - `Crlf`（`--value-eol crlf` 明示時）：すべての文字列 value 内部の改行（`\r\n` / `\r` / `\n`）を `\r\n` に統一する。
   - ※ `--format text`（構造を持たないプレーンテキスト）に対する `normalize` で `--value-eol` が `lf` / `crlf` 指定された場合は、`TextSampleError::InvalidOptionCombination` として明瞭に拒否する（プレーンテキストは `--eol` のみで制御する）。

### 4-3. 文字コード指定（`EncodingSpec`）の無指定時保護

- `--in-encoding <auto|ENC>`（既定：`auto`）：
  1. UTF-8 BOM（`EF BB BF`）・UTF-16LE BOM（`FF FE`）・UTF-16BE BOM（`FE FF`）があれば該当エンコーディングと BOM 有無を記録する。
  2. XML 入力時は BOM がなくても先頭 XML 宣言 `<?xml ... encoding="..."?>`（`Shift_JIS` / `EUC-JP` / `ISO-2022-JP` / `UTF-8` 等）を `dotrs::System::Xml` / `dotrs::System::Text::Encoding` に従って自動判別する。
  3. いずれも該当しない場合は UTF-8（BOM なし）としてデコードする。
  4. 明示指定（`utf-8`, `utf-8-bom`, `shift_jis`［別名 `sjis`, `cp932`］, `euc-jp`, `iso-2022-jp`, `utf-16le`, `utf-16be`, `windows-1252` 等、`dotrs::System::Text::Encoding` 対応の 13 種）時は指定エンコーディングでデコードする。
- `--out-encoding <preserve|ENC>`（省略時の既定値：`Preserve`）：
  - 無指定（`Preserve`）時は、入力側で解決されたエンコーディング（および BOM 有無）をそのまま出力に維持する。
  - 明示指定された場合のみ、指定されたエンコーディングへ変換して出力する（XML 出力時に `--out-encoding` を変更した場合は XML 宣言の `encoding="..."` 属性も出力エンコーディング名へ整合させる）。

### 4-4. ドットパス・クォータ・エラー型

- `DotPath`：`server.http.port` や `items.0.name` のようなドット区切りパス。`\.` によるリテラルドットエスケープに対応し、直接添字や範囲スライスを使わず `.chars().peekable()` で `Vec<PathSegment>`（`Key(String)` / `Index(usize)`）へ解析する。
- `SampleQuota`：
  - `MAX_INPUT_BYTES = 16_777_216`（16 MiB）
  - `MAX_NESTING_DEPTH = 64`
  - `MAX_REGEX_MATCHES = 100_000`
  - 各パーサには `TomlQuota` / `YamlQuota` / `XmlQuota`（既定または `--max-depth` 連動の安全上限）を適用し、悪意ある巨大入力・ビリオンラフズ・深いネストを安全に遮断する。
- `TextSampleError`：`InvalidArgument`, `FormatRequiredForStdin`, `InvalidOptionCombination`, `UnsupportedFormat`, `EncodingError`, `ParseError`, `QuotaExceeded`, `KeyNotFound`, `NullNotAllowedInTarget`, `TypeConversionError`, `XPathError`, `RegexError`, `IoError`。

---

## 5. 中間木 `DataNode` と全 6 形式の相互変換・value 改行隔離規則

### 5-1. `DataNode` 構造（`src/model.rs`）

挿入順序を 100% 保持するため、`Map` は `Vec<(String, DataNode)>`（または `dotrs::System::Collections::OrderedDictionary`）で表現する。

- `Null`
- `Bool(bool)`
- `Int(i64)`
- `Float(f64)`
- `DateTime(String)`（RFC 3339 / TOML・YAML 日時文字列表現を保持し、TOML / YAML 出力時は日時値または文字列として無損失往復、JSON / XML / CSV / KV 出力時は ISO 8601 文字列として出力）
- `String(String)`
- `Array(Vec<DataNode>)`
- `Map(Vec<(String, DataNode)>)`

### 5-2. 各フォーマット固有の相互変換および value 改行保護ルール

| フォーマット | `DataNode` 相互変換ルール | `--value-eol preserve` 時に value 内の `\r\n` / `\n` を構造改行から隔離する規則 |
| :--- | :--- | :--- |
| **TOML** (`codec_struct.rs`) | ルートは `Map`（ルートが `Array` の場合は `--root-key <KEY>` 既定 `"items"` で単一キーテーブル `{ items = [...] }` に包む）。`Null` は `--null-policy <skip\|empty\|error>`（既定 `skip`）に従い処理する。`--toml-v11` 指定時は TOML v1.1 `ParseOptions` を有効化する。 | value 内に `\r` または `\n` を含む文字列は基本文字列エスケープ（`"\r\n"` / `"\n"`）でシリアライズし、TOML 複数行生改行の LF 自動正規化による `\r` 消失を防ぐ。無損失編集（`TomlDocument`）で `--eol` を適用する際も、文字列リテラルトークン外の構造改行のみを置換する。 |
| **YAML** (`codec_struct.rs`) | YAML 1.2.2 のアンカー・エイリアス・マージキー解決後の値を `DataNode` へ変換。`YamlDocumentStream` 複数ドキュメント入力時は単一ならそのルート、複数なら `Array` として取り込む。 | value 内に `\r` を含む文字列（または制御文字を含む文字列）はダブルクォートエスケープ形式（`"...\r\n..."`）で出力し、YAML パーサの行末折り返し正規化から `\r\n` を保護する。無損失編集（`YamlDocument`）時もダブルクォート／シングルクォート／ブロックスカラー内部の値改行と構造改行を区別して制御する。 |
| **JSON / NDJSON** (`codec_struct.rs`) | `Json` は整形出力（既定 2 スペースインデント）と `--compact`（1 行）に対応。`Ndjson` は `JsonLinesReader` で各行を要素とする `DataNode::Array` として読み込み、出力時は配列の各要素を 1 行 JSON × 構造改行で書き出す。 | JSON 文字列内の改行は常に `\r` / `\n` エスケープ（`"\r\n"` / `"\n"`）となるため、外側の `--eol`（オブジェクト整形改行・NDJSON 行末）を変更しても value 内部の改行は 1 ビットも変化しない。 |
| **XML** (`codec_tabular.rs`) | ルート要素名を `--xml-root <NAME>`（既定 `"root"`）で制御。要素属性は `"@attr"` キー、テキストと属性が同居する場合は `"#text"` キー、同名連続子要素は `Array` として双方向マッピングする。読み込み時は既定 `DtdPolicy::Prohibit` により `<!DOCTYPE>` / `<!ENTITY>`（XXE）を厳格拒否する。 | XML 1.0 §2.11 の改行正規化（生 `\r\n` → `\n`）で value 内の `\r` が消えないよう、シリアライズ時に文字列 value 内の `\r` を文字参照 `&#xD;` として出力し、タグ間の整形改行のみに構造改行（`DocEolPolicy`）を適用する。 |
| **CSV** (`codec_tabular.rs`) | 1 行目をヘッダ列名とする `Array>` と相互変換する。ネストした `Map` を CSV へ変換する際はドット区切り列名（`user.id`, `user.name`）へフラット展開し、CSV から `Map` 系へ戻す際は `--unflatten` 指定時にドット区切り列名をネスト `Map` へ復元する（既定はそのまま列名文字列として保持）。 | `CsvOptions` / クォート状態機械（`in_quotes` フラグ＋`""` エスケープ追跡）により、ダブルクォート `"..."` 内部の改行バイトは**値改行**として保護し、クォート外のレコード区切り改行のみを**構造改行**（`DocEolPolicy`）として扱う。 |
| **KeyValue** (`codec_tabular.rs`) | `KeyValueDocument` / `KeyValueText` を用い、`server.host=127.0.0.1` のようなドット区切りキーとネスト `DataNode::Map` を相互変換する（配列は `hosts.0=...` 形式）。 | value 内の改行は `\r` / `\n` エスケープ表現で保持され、各 `key=value` 行および `#` コメント行の行末のみが構造改行（`DocEolPolicy`）に従う。 |

### 5-3. コメント・空白を消さない無損失 `set` / `normalize`（`TomlDocument` / `YamlDocument` / `KeyValueDocument`）

- `set` サブコマンドで対象が **TOML**・**YAML**・**KeyValue** の場合は、`DataNode` への全変換による再生成ではなく、`dotrs` の無損失ドキュメント層（`TomlDocument` / `YamlDocument` / `KeyValueDocument`）を優先使用する。これによりファイル内の `#` コメント・空行・既存キー順序を保持したまま対象 `DotPath` の値だけを更新する。
- `normalize` サブコマンドで対象が **TOML**・**YAML**・**KeyValue** かつ `--value-eol preserve`（無指定）の場合も、コメントと空白構造を保持したままトークン外の構造改行のみに `DocEolPolicy` を適用する。