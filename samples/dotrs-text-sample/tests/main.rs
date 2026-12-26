#![no_std]
#![no_main]
#![forbid(unsafe_code)]
#![deny(warnings)]
#![allow(non_snake_case)]
#![windows_subsystem = "console"]

extern crate alloc;

mod fixtures;
mod scenarios_ext;

use alloc::format;
use alloc::string::String;
use dotrs::System::Console;
use dotrs::System::IO::{PathBuf, TempDirectory};
use dotrs::System::Text::Encoding;

use crate::fixtures::{
    ensure_true, has_only_crlf_line_endings, read_bytes, require_exit, resolve_sample_binary,
    run_cli_with_stdin, verify_csv_two_axis, verify_struct_two_axis, write_bytes,
};
use crate::scenarios_ext::{
    test_japanese_xpath_and_xxe, test_regex_extract_and_replace, test_validate_and_quota,
};

fn run_case(
    name: &str,
    bin: &PathBuf,
    f: fn(&PathBuf) -> Result<(), String>,
    passed: &mut usize,
    failed: &mut usize,
) {
    match f(bin) {
        Ok(()) => {
            *passed = passed.saturating_add(1);
            Console::write_line(&format!("PASS: {name}"));
        }
        Err(msg) => {
            *failed = failed.saturating_add(1);
            Console::write_line(&format!("FAIL: {name} -> {msg}"));
        }
    }
}

/// シナリオ 1: CLI ヘルプと異常系防御
fn test_cli_help_and_errors(bin: &PathBuf) -> Result<(), String> {
    let help = require_exit(bin, &["--help"], 0, "--help")?;
    let help_txt = String::from_utf8_lossy(&help.stdout);
    ensure_true(
        help_txt.contains("convert") && help_txt.contains("validate"),
        "ヘルプに主要サブコマンドが含まれていません",
    )?;

    let _ = require_exit(bin, &[], 1, "引数なし")?;
    let _ = require_exit(bin, &["unknown-cmd"], 1, "未知サブコマンド")?;
    let _ = require_exit(bin, &["convert", "--unknown-flag"], 1, "未知フラグ")?;

    let stdin_out = run_cli_with_stdin(bin, &["convert", "--to", "json"], b"{\"a\":1}")?;
    ensure_true(
        stdin_out.exit_code() == 1,
        "stdin で --from 省略時に終了コード 1 になりませんでした",
    )?;

    let tmp = TempDirectory::create().map_err(|e| format!("一時ディレクトリ作成失敗: {e}"))?;
    let cfg = tmp.path().join("cfg.toml");
    write_bytes(&cfg, b"name = \"app\"\n")?;

    let _ = require_exit(
        bin,
        &[
            "normalize",
            "--in",
            cfg.as_str(),
            "--in-place",
            "--out",
            tmp.path().join("other.toml").as_str(),
        ],
        1,
        "--in-place と --out 同時指定",
    )?;
    let _ = require_exit(
        bin,
        &["regex", "--in", cfg.as_str(), "--pattern", "(unclosed"],
        1,
        "不正正規表現",
    )?;
    let _ = require_exit(
        bin,
        &["get", "--in", cfg.as_str(), "--key", "missing.key"],
        1,
        "未存在キー get",
    )?;
    Ok(())
}

/// シナリオ 2: 全 6 形式横断ラウンドトリップと YAML アンカー/マージ・CSV unflatten
fn test_six_format_roundtrip(bin: &PathBuf) -> Result<(), String> {
    let tmp = TempDirectory::create().map_err(|e| format!("一時ディレクトリ作成失敗: {e}"))?;
    let toml_in = tmp.path().join("origin.toml");
    let toml_body = "\
title = \"設定サンプル\"\n\
enabled = true\n\
[server]\n\
host = \"127.0.0.1\"\n\
port = 8080\n\
";
    write_bytes(&toml_in, toml_body.as_bytes())?;

    let yaml_p = tmp.path().join("step1.yaml");
    let json_p = tmp.path().join("step2.json");
    let xml_p = tmp.path().join("step3.xml");
    let kv_p = tmp.path().join("step4.properties");
    let toml_out = tmp.path().join("step5.toml");

    let _ = require_exit(
        bin,
        &[
            "convert",
            "--in",
            toml_in.as_str(),
            "--out",
            yaml_p.as_str(),
        ],
        0,
        "TOML -> YAML",
    )?;
    let _ = require_exit(
        bin,
        &["convert", "--in", yaml_p.as_str(), "--out", json_p.as_str()],
        0,
        "YAML -> JSON",
    )?;
    let _ = require_exit(
        bin,
        &["convert", "--in", json_p.as_str(), "--out", xml_p.as_str()],
        0,
        "JSON -> XML",
    )?;
    let _ = require_exit(
        bin,
        &["convert", "--in", xml_p.as_str(), "--out", kv_p.as_str()],
        0,
        "XML -> KeyValue",
    )?;
    let _ = require_exit(
        bin,
        &["convert", "--in", kv_p.as_str(), "--out", toml_out.as_str()],
        0,
        "KeyValue -> TOML",
    )?;

    let title_out = require_exit(
        bin,
        &["get", "--in", toml_out.as_str(), "--key", "root.title"],
        0,
        "往復後 title 取得",
    )?;
    ensure_true(
        String::from_utf8_lossy(&title_out.stdout).trim() == "設定サンプル",
        "往復後の日本語 title が一致しません",
    )?;
    let port_out = require_exit(
        bin,
        &[
            "get",
            "--in",
            toml_out.as_str(),
            "--key",
            "root.server.port",
        ],
        0,
        "往復後 port 取得",
    )?;
    ensure_true(
        String::from_utf8_lossy(&port_out.stdout).trim() == "8080",
        "往復後の server.port が一致しません",
    )?;

    // YAML アンカー・<< マージ解決
    let anchor_yaml = tmp.path().join("anchor.yaml");
    write_bytes(
        &anchor_yaml,
        "defaults: &def\n  timeout: 30\n  region: \"ap-northeast-1\"\nprod:\n  <<: *def\n  name: \"本番\"\n"
            .as_bytes(),
    )?;
    let anchor_json = tmp.path().join("anchor.json");
    let _ = require_exit(
        bin,
        &[
            "convert",
            "--in",
            anchor_yaml.as_str(),
            "--out",
            anchor_json.as_str(),
        ],
        0,
        "YAML アンカー -> JSON",
    )?;
    let merged_timeout = require_exit(
        bin,
        &["get", "--in", anchor_json.as_str(), "--key", "prod.timeout"],
        0,
        "マージ後 timeout 取得",
    )?;
    ensure_true(
        String::from_utf8_lossy(&merged_timeout.stdout).trim() == "30",
        "YAML アンカー/マージが解決されていません",
    )?;

    // CSV ⇔ JSON/YAML + --unflatten
    let csv_src = tmp.path().join("users.csv");
    write_bytes(
        &csv_src,
        "user.id,user.name\n1,山田太郎\n2,佐藤花子\n".as_bytes(),
    )?;
    let users_json = tmp.path().join("users.json");
    let _ = require_exit(
        bin,
        &[
            "convert",
            "--in",
            csv_src.as_str(),
            "--out",
            users_json.as_str(),
            "--unflatten",
        ],
        0,
        "CSV -> JSON --unflatten",
    )?;
    let u0_name = require_exit(
        bin,
        &["get", "--in", users_json.as_str(), "--key", "0.user.name"],
        0,
        "CSV unflatten name 取得",
    )?;
    ensure_true(
        String::from_utf8_lossy(&u0_name.stdout).trim() == "山田太郎",
        "CSV --unflatten の復元値が一致しません",
    )?;
    let users_yaml = tmp.path().join("users.yaml");
    let _ = require_exit(
        bin,
        &[
            "convert",
            "--in",
            users_json.as_str(),
            "--out",
            users_yaml.as_str(),
        ],
        0,
        "JSON -> YAML",
    )?;
    let users_csv_back = tmp.path().join("users_back.csv");
    let _ = require_exit(
        bin,
        &[
            "convert",
            "--in",
            users_yaml.as_str(),
            "--out",
            users_csv_back.as_str(),
        ],
        0,
        "YAML -> CSV",
    )?;
    let back_txt = String::from_utf8(read_bytes(&users_csv_back)?)
        .map_err(|_| String::from("users_back.csv UTF-8 不正"))?;
    ensure_true(
        back_txt.contains("user.id,user.name") && back_txt.contains("佐藤花子"),
        "YAML -> CSV フラット展開結果が一致しません",
    )?;
    Ok(())
}

/// シナリオ 3: 文字コード変換連携（Shift_JIS / EUC-JP / UTF-16LE BOM ⇔ UTF-8）と無指定維持
fn test_encoding_conversion_and_preserve(bin: &PathBuf) -> Result<(), String> {
    let tmp = TempDirectory::create().map_err(|e| format!("一時ディレクトリ作成失敗: {e}"))?;
    let csv_utf8 = "id,label\r\n1,日本語テスト\r\n2,東京本社\r\n";
    let sjis_bytes = Encoding::ShiftJis
        .encode(csv_utf8)
        .map_err(|e| format!("Shift_JIS 生成失敗: {e}"))?;
    let sjis_csv = tmp.path().join("jp_sjis.csv");
    write_bytes(&sjis_csv, &sjis_bytes)?;

    let out_json = tmp.path().join("jp.json");
    let _ = require_exit(
        bin,
        &[
            "convert",
            "--in",
            sjis_csv.as_str(),
            "--in-encoding",
            "sjis",
            "--out",
            out_json.as_str(),
            "--out-encoding",
            "utf-8",
        ],
        0,
        "Shift_JIS CSV -> UTF-8 JSON",
    )?;
    let json_txt = String::from_utf8(read_bytes(&out_json)?)
        .map_err(|_| String::from("jp.json UTF-8 不正"))?;
    ensure_true(
        json_txt.contains("日本語テスト") && json_txt.contains("東京本社"),
        "Shift_JIS CSV -> UTF-8 JSON の日本語が一致しません",
    )?;

    // --out-encoding 無指定 normalize で元の Shift_JIS が維持されること
    let norm_sjis = tmp.path().join("jp_norm.csv");
    let _ = require_exit(
        bin,
        &[
            "normalize",
            "--in",
            sjis_csv.as_str(),
            "--in-encoding",
            "sjis",
            "--out",
            norm_sjis.as_str(),
            "--eol",
            "lf",
        ],
        0,
        "Shift_JIS normalize 無指定維持",
    )?;
    let norm_bytes = read_bytes(&norm_sjis)?;
    let decoded_back = Encoding::ShiftJis
        .decode(&norm_bytes)
        .map_err(|e| format!("維持された Shift_JIS デコード失敗: {e}"))?;
    ensure_true(
        decoded_back == "id,label\n1,日本語テスト\n2,東京本社\n",
        "Shift_JIS 維持 normalize の内容が一致しません",
    )?;

    // EUC-JP と UTF-16LE BOM
    let euc_bytes = Encoding::EucJp
        .encode("msg = \"大阪支店\"\n")
        .map_err(|e| format!("EUC-JP 生成失敗: {e}"))?;
    let euc_toml = tmp.path().join("euc.toml");
    write_bytes(&euc_toml, &euc_bytes)?;
    let u16_toml = tmp.path().join("u16.toml");
    let _ = require_exit(
        bin,
        &[
            "convert",
            "--in",
            euc_toml.as_str(),
            "--in-encoding",
            "euc-jp",
            "--out",
            u16_toml.as_str(),
            "--out-encoding",
            "utf-16le-bom",
        ],
        0,
        "EUC-JP -> UTF-16LE BOM",
    )?;
    let u16_bytes = read_bytes(&u16_toml)?;
    ensure_true(
        u16_bytes.starts_with(&[0xFF, 0xFE]),
        "UTF-16LE BOM が出力されていません",
    )?;
    let u16_get = require_exit(
        bin,
        &["get", "--in", u16_toml.as_str(), "--key", "msg"],
        0,
        "UTF-16LE BOM 自動判別 get",
    )?;
    ensure_true(
        String::from_utf8_lossy(&u16_get.stdout).trim() == "大阪支店",
        "UTF-16LE BOM 自動判別値が一致しません",
    )?;
    Ok(())
}

/// シナリオ 4: 2 軸独立改行制御（CSV / JSON / TOML / YAML / XML）
fn test_two_axis_eol_independence(bin: &PathBuf) -> Result<(), String> {
    let tmp = TempDirectory::create().map_err(|e| format!("一時ディレクトリ作成失敗: {e}"))?;
    verify_csv_two_axis(bin, &tmp.path().to_path_buf())?;
    verify_struct_two_axis(bin, &tmp.path().to_path_buf())?;
    Ok(())
}

/// シナリオ 5: コメント・空行・CRLF 保持の無損失 set --in-place
fn test_lossless_set_in_place(bin: &PathBuf) -> Result<(), String> {
    let tmp = TempDirectory::create().map_err(|e| format!("一時ディレクトリ作成失敗: {e}"))?;
    let toml_file = tmp.path().join("app.toml");
    let toml_orig = "# サーバー設定\r\n\r\n[server]\r\nhost = \"localhost\" # 待機アドレス\r\nport = 8080\r\ncode = \"010\"\r\n";
    write_bytes(&toml_file, toml_orig.as_bytes())?;

    let _ = require_exit(
        bin,
        &[
            "set",
            "--in",
            toml_file.as_str(),
            "--in-place",
            "--key",
            "server.port",
            "--value",
            "9090",
            "--type",
            "int",
        ],
        0,
        "TOML 無損失 set",
    )?;
    let _ = require_exit(
        bin,
        &[
            "set",
            "--in",
            toml_file.as_str(),
            "--in-place",
            "--key",
            "server.code",
            "--value",
            "080",
            "--type",
            "string",
        ],
        0,
        "TOML set --type string",
    )?;
    let toml_after =
        String::from_utf8(read_bytes(&toml_file)?).map_err(|_| String::from("TOML UTF-8 不正"))?;
    ensure_true(
        toml_after.contains("# サーバー設定\r\n\r\n")
            && toml_after.contains("# 待機アドレス")
            && toml_after.contains("port = 9090")
            && toml_after.contains("code = \"080\"")
            && has_only_crlf_line_endings(&toml_after),
        &format!("TOML 無損失 set でコメント・空行・CRLF が保持されませんでした: {toml_after:?}"),
    )?;

    let yaml_file = tmp.path().join("app.yaml");
    let yaml_orig =
        "# アプリ設定\r\n\r\nserver:\r\n  port: 8080 # ポート番号\r\n  name: \"web\"\r\n";
    write_bytes(&yaml_file, yaml_orig.as_bytes())?;
    let _ = require_exit(
        bin,
        &[
            "set",
            "--in",
            yaml_file.as_str(),
            "--in-place",
            "--key",
            "server.port",
            "--value",
            "9090",
            "--type",
            "int",
        ],
        0,
        "YAML 無損失 set",
    )?;
    let yaml_after =
        String::from_utf8(read_bytes(&yaml_file)?).map_err(|_| String::from("YAML UTF-8 不正"))?;
    ensure_true(
        yaml_after.contains("# アプリ設定\r\n\r\n")
            && yaml_after.contains("# ポート番号")
            && yaml_after.contains("port: 9090")
            && has_only_crlf_line_endings(&yaml_after),
        &format!("YAML 無損失 set でコメント・空行・CRLF が保持されませんでした: {yaml_after:?}"),
    )?;
    Ok(())
}

fn e2e_main() -> i32 {
    let bin = match resolve_sample_binary() {
        Ok(p) => p,
        Err(msg) => {
            Console::write_line(&format!("FAIL: バイナリ解決 -> {msg}"));
            return 1;
        }
    };

    let mut passed = 0usize;
    let mut failed = 0usize;

    run_case(
        "CLI ヘルプと異常系防御",
        &bin,
        test_cli_help_and_errors,
        &mut passed,
        &mut failed,
    );
    run_case(
        "全 6 形式横断ラウンドトリップ・YAML アンカー/マージ・CSV unflatten",
        &bin,
        test_six_format_roundtrip,
        &mut passed,
        &mut failed,
    );
    run_case(
        "文字コード変換連携 (Shift_JIS/EUC-JP/UTF-16LE BOM) と無指定維持",
        &bin,
        test_encoding_conversion_and_preserve,
        &mut passed,
        &mut failed,
    );
    run_case(
        "2 軸独立改行制御 (CSV/JSON/TOML/YAML/XML)",
        &bin,
        test_two_axis_eol_independence,
        &mut passed,
        &mut failed,
    );
    run_case(
        "TomlDocument/YamlDocument コメント・空行・CRLF 保持無損失 set --in-place",
        &bin,
        test_lossless_set_in_place,
        &mut passed,
        &mut failed,
    );
    run_case(
        "日本語 XML XPath 抽出と DtdPolicy::Prohibit XXE 遮断",
        &bin,
        test_japanese_xpath_and_xxe,
        &mut passed,
        &mut failed,
    );
    run_case(
        "PikeVM regex 構造化抽出 (json/csv/yaml) とテンプレート置換",
        &bin,
        test_regex_extract_and_replace,
        &mut passed,
        &mut failed,
    );
    run_case(
        "validate 診断サマリと深ネスト *Quota 安全遮断",
        &bin,
        test_validate_and_quota,
        &mut passed,
        &mut failed,
    );

    Console::write_line(&format!("E2E 集計: PASS={passed}, FAIL={failed}"));
    if failed > 0 { 1 } else { 0 }
}

dotrs::entry!(e2e_main);
