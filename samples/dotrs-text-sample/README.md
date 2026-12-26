# dotrs-text-sample

`dotrs` v1.3 のみ（外部クレート依存ゼロ）で構築された、`#![no_std]` + `alloc`・`#![no_main]`・`#![forbid(unsafe_code)]`・Panic-Free・非通信最小リンクの自己完結型 CLI ツールです。

Windows（MSVC）および Linux（Debian `glibc` / Alpine `musl`）の 3 環境で動作し、`ws2_32.dll` / `secur32.dll` / `crypt32.dll` / `ncrypt.dll` / `libssl` / `libcrypto` の 6 ライブラリを一切リンクしません。

## 主な機能

- **全 6 構造化フォーマット相互変換**：TOML（v1.0 / v1.1）・YAML 1.2.2（アンカー・エイリアス・`<<` マージ解決）・JSON / NDJSON・XML 1.0（XXE 遮断・文字参照 `&#xD;` 保護）・CSV（フラット展開 / `--unflatten`）・KeyValue（INI / `.env` / `.properties`）
- **コメント保持の無損失編集**：`set` および `normalize` では `TomlDocument` / `YamlDocument` / `KeyValueDocument` を用い、コメント・空行・既存改行を保持したまま安全に更新（`--in-place` 原子的置換保存）
- **2 軸独立の改行制御（「無指定時は変換なし」原則）**：構造改行（`--eol <preserve|lf|crlf>`）と値内部改行（`--value-eol <preserve|lf|crlf>`）を完全に独立制御。省略時はどちらも `preserve`（無変換）
- **13 種文字コード変換**：`--in-encoding <auto|ENC>` と `--out-encoding <preserve|ENC>` による UTF-8 / UTF-8 BOM / UTF-16 / UTF-32 / ASCII / Latin-1 / Shift_JIS (CP932) / EUC-JP / ISO-2022-JP / CP930 / CP939 対応。無指定時は入力エンコーディングを維持
- **日本語 XML XPath ＆ XXE 防御**：BOM・XML 宣言（`Shift_JIS` / `EUC-JP` 等）の自動判別、`DtdPolicy::Prohibit` による `<!DOCTYPE>` / XXE 遮断
- **線形時間 PikeVM 正規表現**：ReDoS 耐性を持つ `System::Text::RegularExpressions::Regex` による構造化抽出（`text` / `json` / `csv` / `yaml`）およびテンプレート置換

## 全 7 サブコマンド実行例

### 1. `convert`（6 形式相互変換）

```sh
dotrs-text-sample convert --in app.toml --out app.yaml
dotrs-text-sample convert --in config.yaml --out config.json --compact
dotrs-text-sample convert --in users.csv --in-encoding sjis --out users.json --out-encoding utf-8 --unflatten
dotrs-text-sample convert --in app.toml --out app.xml --xml-root settings --eol lf
```

### 2. `normalize`（同一形式での改行・文字コード統一）

```sh
# 無指定時は完全無変換（構文検証のみ）
dotrs-text-sample normalize --in data.csv --out out.csv

# 構造改行のみ LF に統一（クォート内セルや文字列値の CRLF は完全保護）
dotrs-text-sample normalize --in data.csv --eol lf --in-place

# 構造改行・値内部改行の双方を明示的に LF へ統一
dotrs-text-sample normalize --in data.csv --eol lf --value-eol lf --in-place

# プレーンテキストの行末改行を統一
dotrs-text-sample normalize --in notes.txt --format text --eol crlf --out notes_crlf.txt
```

### 3. `get`（ドットパス抽出）

```sh
dotrs-text-sample get --in app.toml --key server.port
dotrs-text-sample get --in config.json --key items.0.name --out-format raw
dotrs-text-sample get --in config.xml --key root.service.@enabled --out-format json
```

### 4. `set`（ドットパス更新・無損失編集）

```sh
# コメント・空行・既存 CRLF を保持して更新
dotrs-text-sample set --in app.toml --in-place --key server.port --value 9090 --type int
dotrs-text-sample set --in app.yaml --in-place --key service.code --value 080 --type string
```

### 5. `xpath`（XML XPath サブセット抽出）

```sh
dotrs-text-sample xpath --in config.xml --expr "//service[@enabled='true']/endpoint"
dotrs-text-sample xpath --in config.xml --expr "//service" --mode xml
dotrs-text-sample xpath --in config.xml --expr "//service" --mode count
```

### 6. `regex`（線形時間 PikeVM 抽出・置換）

```sh
dotrs-text-sample regex --in access.log --pattern "(\d{4}-\d{2}-\d{2})\s+(INFO|ERROR)\s+(.+)" --out-format json
dotrs-text-sample regex --in access.log --pattern "token=([A-Za-z0-9]+)" --replace "token=REDACTED" --out masked.log
```

### 7. `validate`（構文・クォータ・改行／文字コード診断）

```sh
dotrs-text-sample validate --in app.toml
# valid=true
# format=toml
# encoding=utf-8
# structural_eol=lf
# root_kind=map
# top_entries=3
```

## 終了コード

| コード | 意味 |
| :---: | :--- |
| `0` | 正常完了（`--help`・`--allow-empty` 時の 0 件含む） |
| `1` | 引数エラー・構文エラー・XXE 検出・クォータ超過・キー不在・I/O エラー |
| `2` | `xpath`（`values` / `xml`）または `regex` 抽出モードで一致 0 件（`--allow-empty` 未指定時） |

## 単体フォルダコピーでのビルド・テスト手順

本フォルダはルートワークスペース非依存の自己完結構成です。

1. `samples/dotrs-text-sample` フォルダを任意の一時ディレクトリ等へ丸ごとコピーします（`target/` や `Cargo.lock` は不要）。
2. コピー先 `Cargo.toml` の `[dependencies]` 内にある `dotrs` の `path` を配置先に合わせて書き換えます。

   ```toml
   [dependencies]
   dotrs = { path = "<dotrs の配置パス>/crates/dotrs", default-features = false, features = ["standalone-runtime", "fs", "process", "encoding", "json", "regex", "toml", "yaml", "xml"] }
   ```

3. コピー先ディレクトリで以下を実行します。

   ```sh
   cargo build
   cargo test
   ```

## ライセンス・コントリビューション方針・免責事項

- **ライセンス**：[MIT License](../../LICENSE) の下で公開しています。
- **外部 Pull Request 非受付方針**：サプライチェーン安全性および著作権の単一性（単独著作権保持・将来の商用ライセンス提供や契約柔軟性）を維持するため、外部からの Pull Request（コード・文書）は受け付けておりません。
- **商標免責**：本プロジェクトは個人の独立した研究開発プロジェクトであり、Microsoft Corporation（`.NET`、`C#`、`Windows` 等）および Google LLC（`Gemini` 等）とは一切関係ありません（提携・承認・後援・支援等を受けたものではありません）。
