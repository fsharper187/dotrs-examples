use alloc::format;
use alloc::string::String;
use dotrs::System::IO::{PathBuf, TempDirectory};
use dotrs::System::Text::Csv::{CsvOptions, CsvReader};
use dotrs::System::Text::Encoding;
use dotrs::System::Text::Json::JsonValue;
use dotrs::System::Text::Yaml;

use crate::fixtures::{ensure_true, require_exit, run_cli, write_bytes};

/// シナリオ 6: 日本語 XML（Shift_JIS 宣言自動判別）XPath 抽出と XXE 遮断
pub fn test_japanese_xpath_and_xxe(bin: &PathBuf) -> Result<(), String> {
    let tmp = TempDirectory::create().map_err(|e| format!("一時ディレクトリ作成失敗: {e}"))?;
    let xml_utf8 = "<?xml version=\"1.0\" encoding=\"Shift_JIS\"?>\n<services>\n  <service enabled=\"true\"><endpoint>https://api.example.jp/認証</endpoint></service>\n  <service enabled=\"false\"><endpoint>https://old.example.jp</endpoint></service>\n</services>\n";
    let sjis_xml = Encoding::ShiftJis
        .encode(xml_utf8)
        .map_err(|e| format!("Shift_JIS XML 生成失敗: {e}"))?;
    let xml_path = tmp.path().join("services.xml");
    write_bytes(&xml_path, &sjis_xml)?;

    let out_val = require_exit(
        bin,
        &[
            "xpath",
            "--in",
            xml_path.as_str(),
            "--expr",
            "//service[@enabled='true']/endpoint",
        ],
        0,
        "Shift_JIS XML XPath values",
    )?;
    ensure_true(
        String::from_utf8_lossy(&out_val.stdout).trim() == "https://api.example.jp/認証",
        "Shift_JIS XML XPath 値が一致しません",
    )?;

    let out_cnt = require_exit(
        bin,
        &[
            "xpath",
            "--in",
            xml_path.as_str(),
            "--expr",
            "//service",
            "--mode",
            "count",
        ],
        0,
        "XPath count",
    )?;
    ensure_true(
        String::from_utf8_lossy(&out_cnt.stdout).trim() == "2",
        "XPath count 結果が 2 ではありません",
    )?;

    let _ = require_exit(
        bin,
        &["xpath", "--in", xml_path.as_str(), "--expr", "//none"],
        2,
        "XPath 不一致終了コード 2",
    )?;
    let _ = require_exit(
        bin,
        &[
            "xpath",
            "--in",
            xml_path.as_str(),
            "--expr",
            "//none",
            "--allow-empty",
        ],
        0,
        "XPath --allow-empty",
    )?;

    let xxe_path = tmp.path().join("xxe.xml");
    write_bytes(
        &xxe_path,
        b"<?xml version=\"1.0\"?><!DOCTYPE foo [ <!ENTITY xxe SYSTEM \"file:///etc/passwd\"> ]><root>&xxe;</root>",
    )?;
    let _ = require_exit(
        bin,
        &["xpath", "--in", xxe_path.as_str(), "--expr", "/root"],
        1,
        "XXE xpath 遮断",
    )?;
    let _ = require_exit(
        bin,
        &["validate", "--in", xxe_path.as_str()],
        1,
        "XXE validate 遮断",
    )?;
    let _ = require_exit(
        bin,
        &["convert", "--in", xxe_path.as_str(), "--to", "json"],
        1,
        "XXE convert 遮断",
    )?;
    Ok(())
}

/// シナリオ 7: PikeVM regex 構造化抽出（json/csv/yaml）とテンプレート置換
pub fn test_regex_extract_and_replace(bin: &PathBuf) -> Result<(), String> {
    let tmp = TempDirectory::create().map_err(|e| format!("一時ディレクトリ作成失敗: {e}"))?;
    let log_path = tmp.path().join("access.log");
    write_bytes(
        &log_path,
        "2026-01-01 INFO token=SECRET123 started\n2026-01-02 ERROR token=TOKEN456 failed\n"
            .as_bytes(),
    )?;
    let pat = r"(\d{4}-\d{2}-\d{2})\s+(INFO|ERROR)\s+token=([A-Z0-9]+)";

    let json_out = require_exit(
        bin,
        &[
            "regex",
            "--in",
            log_path.as_str(),
            "--pattern",
            pat,
            "--out-format",
            "json",
        ],
        0,
        "regex json 抽出",
    )?;
    let parsed_json = JsonValue::parse(&String::from_utf8_lossy(&json_out.stdout))
        .map_err(|e| format!("regex json 再パース失敗: {e}"))?;
    let first_line = parsed_json
        .get_index(0)
        .and_then(|v| v.get("line"))
        .and_then(JsonValue::as_i64);
    let second_level = parsed_json
        .get_index(1)
        .and_then(|v| v.get("groups"))
        .and_then(|v| v.get_index(1))
        .and_then(JsonValue::as_str);
    ensure_true(
        first_line == Some(1) && second_level == Some("ERROR"),
        "regex json 抽出結果が期待値と一致しません",
    )?;

    let csv_out = require_exit(
        bin,
        &[
            "regex",
            "--in",
            log_path.as_str(),
            "--pattern",
            pat,
            "--out-format",
            "csv",
        ],
        0,
        "regex csv 抽出",
    )?;
    let csv_txt = String::from_utf8_lossy(&csv_out.stdout);
    let mut reader = CsvReader::from_str_slice(&csv_txt, CsvOptions::new());
    let recs = reader
        .read_all()
        .map_err(|e| format!("regex csv 再パース失敗: {e}"))?;
    ensure_true(recs.len() == 2, "regex csv 抽出件数が 2 件ではありません")?;

    let yaml_out = require_exit(
        bin,
        &[
            "regex",
            "--in",
            log_path.as_str(),
            "--pattern",
            pat,
            "--out-format",
            "yaml",
        ],
        0,
        "regex yaml 抽出",
    )?;
    let yv = Yaml::parse(&String::from_utf8_lossy(&yaml_out.stdout))
        .map_err(|e| format!("regex yaml 再パース失敗: {e}"))?;
    ensure_true(
        yv.as_sequence().is_some_and(|s| s.len() == 2),
        "regex yaml 抽出件数が 2 件ではありません",
    )?;

    let rep_out = require_exit(
        bin,
        &[
            "regex",
            "--in",
            log_path.as_str(),
            "--pattern",
            r"token=([A-Z0-9]+)",
            "--replace",
            "token=MASKED",
        ],
        0,
        "regex 置換",
    )?;
    let rep_txt = String::from_utf8_lossy(&rep_out.stdout);
    ensure_true(
        rep_txt.contains("token=MASKED") && !rep_txt.contains("SECRET123"),
        "regex 置換結果が期待通りではありません",
    )?;

    let _ = require_exit(
        bin,
        &[
            "regex",
            "--in",
            log_path.as_str(),
            "--pattern",
            "NO_SUCH_ITEM",
        ],
        2,
        "regex 不一致終了コード 2",
    )?;
    let empty_ok = require_exit(
        bin,
        &[
            "regex",
            "--in",
            log_path.as_str(),
            "--pattern",
            "NO_SUCH_ITEM",
            "--out-format",
            "json",
            "--allow-empty",
        ],
        0,
        "regex --allow-empty",
    )?;
    ensure_true(
        String::from_utf8_lossy(&empty_ok.stdout).trim() == "[]",
        "regex --allow-empty json 出力が [] ではありません",
    )?;
    Ok(())
}

/// シナリオ 8: validate 診断サマリと深すぎるネストの *Quota 安全遮断
pub fn test_validate_and_quota(bin: &PathBuf) -> Result<(), String> {
    let tmp = TempDirectory::create().map_err(|e| format!("一時ディレクトリ作成失敗: {e}"))?;
    let mixed_toml = tmp.path().join("diag.toml");
    write_bytes(&mixed_toml, b"a = 1\r\nb = 2\nc = 3\r\n")?;
    let val_out = require_exit(
        bin,
        &["validate", "--in", mixed_toml.as_str()],
        0,
        "validate mixed TOML",
    )?;
    let diag = String::from_utf8_lossy(&val_out.stdout);
    ensure_true(
        diag.contains("valid=true\n")
            && diag.contains("format=toml\n")
            && diag.contains("encoding=utf-8\n")
            && diag.contains("structural_eol=mixed\n")
            && diag.contains("root_kind=map\n")
            && diag.contains("top_entries=3\n"),
        &format!("validate 診断出力が不正です:\n{diag}"),
    )?;

    let mut deep_json = String::new();
    for _ in 0..80 {
        deep_json.push('[');
    }
    deep_json.push('1');
    for _ in 0..80 {
        deep_json.push(']');
    }
    let dj_path = tmp.path().join("deep.json");
    write_bytes(&dj_path, deep_json.as_bytes())?;
    let _ = require_exit(
        bin,
        &["validate", "--in", dj_path.as_str()],
        1,
        "深ネスト JSON 遮断",
    )?;

    let mut deep_yaml = String::new();
    for _ in 0..80 {
        deep_yaml.push('[');
    }
    deep_yaml.push('1');
    for _ in 0..80 {
        deep_yaml.push(']');
    }
    let dy_path = tmp.path().join("deep.yaml");
    write_bytes(&dy_path, deep_yaml.as_bytes())?;
    let _ = require_exit(
        bin,
        &["validate", "--in", dy_path.as_str()],
        1,
        "深ネスト YAML 遮断",
    )?;

    let mut deep_xml = String::new();
    for _ in 0..80 {
        deep_xml.push_str("<a>");
    }
    deep_xml.push('x');
    for _ in 0..80 {
        deep_xml.push_str("</a>");
    }
    let dx_path = tmp.path().join("deep.xml");
    write_bytes(&dx_path, deep_xml.as_bytes())?;
    let _ = require_exit(
        bin,
        &["validate", "--in", dx_path.as_str()],
        1,
        "深ネスト XML 遮断",
    )?;

    let mut deep_toml = String::from("k = ");
    for _ in 0..80 {
        deep_toml.push('[');
    }
    deep_toml.push('1');
    for _ in 0..80 {
        deep_toml.push(']');
    }
    let dt_path = tmp.path().join("deep.toml");
    write_bytes(&dt_path, deep_toml.as_bytes())?;
    let _ = require_exit(
        bin,
        &["validate", "--in", dt_path.as_str()],
        1,
        "深ネスト TOML 遮断",
    )?;

    let _ = run_cli(bin, &["--help"])?;
    Ok(())
}
