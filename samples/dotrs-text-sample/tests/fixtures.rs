use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use dotrs::System::Diagnostics::{ProcessOutput, ProcessStartInfo, Stdio};
use dotrs::System::Environment;
use dotrs::System::IO::{Directory, File, PathBuf, Write};
use dotrs::System::Text::Csv::{CsvOptions, CsvReader};
use dotrs::System::Text::Json::JsonValue;
use dotrs::System::Text::Toml;
use dotrs::System::Text::Yaml;
use dotrs::System::Xml::XDocument;

/// 3 段バイナリパス解決（環境変数 → CARGO_BIN_EXE → 実行ファイル相対探索）
pub fn resolve_sample_binary() -> Result<PathBuf, String> {
    if let Some(val) = Environment::get_var("DOTRS_TEXT_SAMPLE_BIN")
        && !val.is_empty()
    {
        return Ok(PathBuf::from(val));
    }
    if let Some(val) = option_env!("CARGO_BIN_EXE_dotrs-text-sample")
        && !val.is_empty()
    {
        return Ok(PathBuf::from(val));
    }
    let exe_name = if Environment::is_windows() {
        "dotrs-text-sample.exe"
    } else {
        "dotrs-text-sample"
    };
    if let Ok(exe) = Environment::current_exe()
        && let Some(dir) = exe.parent()
    {
        let same_dir = dir.join(exe_name);
        if same_dir.exists() {
            return Ok(same_dir);
        }
        if let Some(parent) = dir.parent() {
            let parent_dir = parent.join(exe_name);
            if parent_dir.exists() {
                return Ok(parent_dir);
            }
        }
    }
    Err(String::from(
        "dotrs-text-sample 実行バイナリのパスを解決できませんでした",
    ))
}

/// サブプロセスを起動して標準出力・標準エラー・終了コードを回収します。
pub fn run_cli(bin: &PathBuf, args: &[&str]) -> Result<ProcessOutput, String> {
    let mut psi = ProcessStartInfo::new(bin.as_str())
        .stdin(Stdio::Null)
        .stdout(Stdio::Piped)
        .stderr(Stdio::Piped)
        .create_no_window(true);
    for arg in args {
        psi = psi.arg(*arg);
    }
    psi.output()
        .map_err(|e| format!("dotrs-text-sample 起動失敗: {e}"))
}

/// 標準入力へバイト列を渡してサブプロセスを実行します。
pub fn run_cli_with_stdin(
    bin: &PathBuf,
    args: &[&str],
    stdin_bytes: &[u8],
) -> Result<ProcessOutput, String> {
    let mut psi = ProcessStartInfo::new(bin.as_str())
        .stdin(Stdio::Piped)
        .stdout(Stdio::Piped)
        .stderr(Stdio::Piped)
        .create_no_window(true);
    for arg in args {
        psi = psi.arg(*arg);
    }
    let mut child = psi
        .start()
        .map_err(|e| format!("dotrs-text-sample stdin 起動失敗: {e}"))?;
    if let Some(mut child_in) = child.stdin.take() {
        child_in
            .write_all(stdin_bytes)
            .map_err(|e| format!("標準入力送信失敗: {e}"))?;
        child_in
            .flush()
            .map_err(|e| format!("標準入力フラッシュ失敗: {e}"))?;
    }
    child
        .wait_with_output()
        .map_err(|e| format!("子プロセス待機失敗: {e}"))
}

/// 終了コードが一致することを検証して出力を返します。
pub fn require_exit(
    bin: &PathBuf,
    args: &[&str],
    expected: i32,
    ctx: &str,
) -> Result<ProcessOutput, String> {
    let out = run_cli(bin, args)?;
    if out.exit_code() != expected {
        let stdout = String::from_utf8_lossy(&out.stdout);
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(format!(
            "{ctx}: 終了コード不一致 (expected={expected}, actual={}) args={args:?}\nstdout={}\nstderr={}",
            out.exit_code(),
            stdout.trim(),
            stderr.trim()
        ));
    }
    Ok(out)
}

/// 条件が真であることを検証します。
pub fn ensure_true(cond: bool, msg: &str) -> Result<(), String> {
    if cond { Ok(()) } else { Err(String::from(msg)) }
}

/// ファイルへバイト列を書き出します。
pub fn write_bytes(path: &PathBuf, data: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent()
        && !parent.as_str().is_empty()
    {
        Directory::create_all(parent).map_err(|e| format!("ディレクトリ作成失敗: {e}"))?;
    }
    File::write_all_bytes(path, data)
        .map_err(|e| format!("ファイル書込失敗 ({}): {e}", path.as_str()))
}

/// ファイルから全バイト列を読み込みます。
pub fn read_bytes(path: &PathBuf) -> Result<Vec<u8>, String> {
    File::read_all_bytes(path).map_err(|e| format!("ファイル読込失敗 ({}): {e}", path.as_str()))
}

/// 文字列に単独 LF（CRLF に含まれない `\n`）が存在しないことを検証します。
pub fn has_only_crlf_line_endings(text: &str) -> bool {
    let mut chars = text.chars().peekable();
    let mut saw_any = false;
    while let Some(ch) = chars.next() {
        if ch == '\r' {
            if chars.peek() != Some(&'\n') {
                return false;
            }
            let _ = chars.next();
            saw_any = true;
        } else if ch == '\n' {
            return false;
        }
    }
    saw_any
}

/// 文字列に `\r` が一切含まれないことを検証します。
pub fn has_no_cr(text: &str) -> bool {
    !text.contains('\r')
}

/// シナリオ 4-A: CSV 2 軸独立改行制御を検証します。
pub fn verify_csv_two_axis(bin: &PathBuf, root: &PathBuf) -> Result<(), String> {
    let mixed_csv = b"id,note\r\n1,\"L1\r\nL2\"\n2,\"A\nB\"\r\n";
    let src = root.join("mixed.csv");
    write_bytes(&src, mixed_csv)?;

    let out_keep = root.join("keep.csv");
    let _ = require_exit(
        bin,
        &[
            "normalize",
            "--in",
            src.as_str(),
            "--out",
            out_keep.as_str(),
        ],
        0,
        "CSV 無指定 normalize",
    )?;
    ensure_true(
        read_bytes(&out_keep)? == mixed_csv,
        "CSV 無指定 normalize でバイト列が変化しました",
    )?;

    let out_lf = root.join("struct_lf.csv");
    let _ = require_exit(
        bin,
        &[
            "normalize",
            "--in",
            src.as_str(),
            "--out",
            out_lf.as_str(),
            "--eol",
            "lf",
        ],
        0,
        "CSV --eol lf",
    )?;
    let lf_text = String::from_utf8(read_bytes(&out_lf)?)
        .map_err(|_| String::from("struct_lf.csv UTF-8 不正"))?;
    let expected_lf = "id,note\n1,\"L1\r\nL2\"\n2,\"A\nB\"\n";
    ensure_true(
        lf_text == expected_lf,
        &format!("CSV --eol lf の外側/値分離が不正です: {lf_text:?}"),
    )?;

    let out_crlf = root.join("struct_crlf.csv");
    let _ = require_exit(
        bin,
        &[
            "normalize",
            "--in",
            src.as_str(),
            "--out",
            out_crlf.as_str(),
            "--eol",
            "crlf",
        ],
        0,
        "CSV --eol crlf",
    )?;
    let crlf_text = String::from_utf8(read_bytes(&out_crlf)?)
        .map_err(|_| String::from("struct_crlf.csv UTF-8 不正"))?;
    let expected_crlf = "id,note\r\n1,\"L1\r\nL2\"\r\n2,\"A\nB\"\r\n";
    ensure_true(
        crlf_text == expected_crlf,
        &format!("CSV --eol crlf の外側/値分離が不正です: {crlf_text:?}"),
    )?;
    let mut reader = CsvReader::from_str_slice(&crlf_text, CsvOptions::new());
    let recs = reader
        .read_all()
        .map_err(|e| format!("CSV 再パース失敗: {e}"))?;
    let second_note = recs.get(1).and_then(|r| r.get(1)).unwrap_or("");
    ensure_true(
        second_note == "A\nB",
        &format!("CSV --eol crlf で値内 LF が汚染されました: {second_note:?}"),
    )?;

    let out_both = root.join("both_lf.csv");
    let _ = require_exit(
        bin,
        &[
            "normalize",
            "--in",
            src.as_str(),
            "--out",
            out_both.as_str(),
            "--eol",
            "lf",
            "--value-eol",
            "lf",
        ],
        0,
        "CSV --eol lf --value-eol lf",
    )?;
    let both_text = String::from_utf8(read_bytes(&out_both)?)
        .map_err(|_| String::from("both_lf.csv UTF-8 不正"))?;
    ensure_true(
        both_text == "id,note\n1,\"L1\nL2\"\n2,\"A\nB\"\n",
        &format!("CSV 両方 LF 変換が不正です: {both_text:?}"),
    )?;
    Ok(())
}

/// シナリオ 4-B: JSON / TOML / YAML / XML の 2 軸独立改行制御を検証します。
pub fn verify_struct_two_axis(bin: &PathBuf, root: &PathBuf) -> Result<(), String> {
    // JSON
    let mixed_json = "{\r\n  \"crlf\": \"L1\\r\\nL2\",\n  \"lf\": \"A\\nB\"\r\n}\n";
    let j_src = root.join("mixed.json");
    write_bytes(&j_src, mixed_json.as_bytes())?;
    let j_keep = root.join("keep.json");
    let _ = require_exit(
        bin,
        &[
            "normalize",
            "--in",
            j_src.as_str(),
            "--out",
            j_keep.as_str(),
        ],
        0,
        "JSON 無指定",
    )?;
    ensure_true(
        read_bytes(&j_keep)? == mixed_json.as_bytes(),
        "JSON 無指定でバイト列が変化しました",
    )?;
    let j_lf = root.join("lf.json");
    let _ = require_exit(
        bin,
        &[
            "normalize",
            "--in",
            j_src.as_str(),
            "--out",
            j_lf.as_str(),
            "--eol",
            "lf",
        ],
        0,
        "JSON --eol lf",
    )?;
    let j_lf_txt =
        String::from_utf8(read_bytes(&j_lf)?).map_err(|_| String::from("JSON UTF-8 不正"))?;
    ensure_true(has_no_cr(&j_lf_txt), "JSON --eol lf に CR が残っています")?;
    let jv = JsonValue::parse(&j_lf_txt).map_err(|e| format!("JSON 再解析失敗: {e}"))?;
    ensure_true(
        jv.get("crlf").and_then(JsonValue::as_str) == Some("L1\r\nL2"),
        "JSON --eol lf で値内 CRLF が消失しました",
    )?;
    let j_crlf = root.join("crlf.json");
    let _ = require_exit(
        bin,
        &[
            "normalize",
            "--in",
            j_src.as_str(),
            "--out",
            j_crlf.as_str(),
            "--eol",
            "crlf",
        ],
        0,
        "JSON --eol crlf",
    )?;
    let j_crlf_txt =
        String::from_utf8(read_bytes(&j_crlf)?).map_err(|_| String::from("JSON UTF-8 不正"))?;
    ensure_true(
        has_only_crlf_line_endings(&j_crlf_txt),
        "JSON --eol crlf の構造改行が不統一です",
    )?;
    let jv2 = JsonValue::parse(&j_crlf_txt).map_err(|e| format!("JSON 再解析失敗: {e}"))?;
    ensure_true(
        jv2.get("lf").and_then(JsonValue::as_str) == Some("A\nB"),
        "JSON --eol crlf で値内 LF が汚染されました",
    )?;
    let j_both = root.join("both.json");
    let _ = require_exit(
        bin,
        &[
            "normalize",
            "--in",
            j_src.as_str(),
            "--out",
            j_both.as_str(),
            "--eol",
            "lf",
            "--value-eol",
            "lf",
        ],
        0,
        "JSON 両方 lf",
    )?;
    let j_both_txt =
        String::from_utf8(read_bytes(&j_both)?).map_err(|_| String::from("JSON UTF-8 不正"))?;
    let jv3 = JsonValue::parse(&j_both_txt).map_err(|e| format!("JSON 再解析失敗: {e}"))?;
    ensure_true(
        jv3.get("crlf").and_then(JsonValue::as_str) == Some("L1\nL2"),
        "JSON --value-eol lf が反映されませんでした",
    )?;

    // TOML
    let mixed_toml = "# コメント\r\ncrlf = \"L1\\r\\nL2\"\nlf = \"A\\nB\"\r\n";
    let t_src = root.join("mixed.toml");
    write_bytes(&t_src, mixed_toml.as_bytes())?;
    let t_keep = root.join("keep.toml");
    let _ = require_exit(
        bin,
        &[
            "normalize",
            "--in",
            t_src.as_str(),
            "--out",
            t_keep.as_str(),
        ],
        0,
        "TOML 無指定",
    )?;
    ensure_true(
        read_bytes(&t_keep)? == mixed_toml.as_bytes(),
        "TOML 無指定でバイト列が変化しました",
    )?;
    let t_lf = root.join("lf.toml");
    let _ = require_exit(
        bin,
        &[
            "normalize",
            "--in",
            t_src.as_str(),
            "--out",
            t_lf.as_str(),
            "--eol",
            "lf",
        ],
        0,
        "TOML --eol lf",
    )?;
    let t_lf_txt =
        String::from_utf8(read_bytes(&t_lf)?).map_err(|_| String::from("TOML UTF-8 不正"))?;
    ensure_true(
        has_no_cr(&t_lf_txt) && t_lf_txt.contains("# コメント"),
        "TOML --eol lf の構造改行統一またはコメント保持に失敗しました",
    )?;
    let tbl = Toml::parse(&t_lf_txt).map_err(|e| format!("TOML 再解析失敗: {e}"))?;
    ensure_true(
        tbl.get("crlf").and_then(|v| v.as_str()) == Some("L1\r\nL2"),
        "TOML --eol lf で値内 CRLF が消失しました",
    )?;
    let t_crlf = root.join("crlf.toml");
    let _ = require_exit(
        bin,
        &[
            "normalize",
            "--in",
            t_src.as_str(),
            "--out",
            t_crlf.as_str(),
            "--eol",
            "crlf",
        ],
        0,
        "TOML --eol crlf",
    )?;
    let t_crlf_txt =
        String::from_utf8(read_bytes(&t_crlf)?).map_err(|_| String::from("TOML UTF-8 不正"))?;
    ensure_true(
        has_only_crlf_line_endings(&t_crlf_txt),
        "TOML --eol crlf の構造改行が不統一です",
    )?;
    let tbl2 = Toml::parse(&t_crlf_txt).map_err(|e| format!("TOML 再解析失敗: {e}"))?;
    ensure_true(
        tbl2.get("lf").and_then(|v| v.as_str()) == Some("A\nB"),
        "TOML --eol crlf で値内 LF が汚染されました",
    )?;
    let t_both = root.join("both.toml");
    let _ = require_exit(
        bin,
        &[
            "normalize",
            "--in",
            t_src.as_str(),
            "--out",
            t_both.as_str(),
            "--eol",
            "lf",
            "--value-eol",
            "lf",
        ],
        0,
        "TOML 両方 lf",
    )?;
    let t_both_txt =
        String::from_utf8(read_bytes(&t_both)?).map_err(|_| String::from("TOML UTF-8 不正"))?;
    let tbl3 = Toml::parse(&t_both_txt).map_err(|e| format!("TOML 再解析失敗: {e}"))?;
    ensure_true(
        tbl3.get("crlf").and_then(|v| v.as_str()) == Some("L1\nL2"),
        "TOML --value-eol lf が反映されませんでした",
    )?;

    // YAML
    let mixed_yaml = "# YAMLコメント\r\ncrlf: \"L1\\r\\nL2\"\nlf: \"A\\nB\"\r\n";
    let y_src = root.join("mixed.yaml");
    write_bytes(&y_src, mixed_yaml.as_bytes())?;
    let y_keep = root.join("keep.yaml");
    let _ = require_exit(
        bin,
        &[
            "normalize",
            "--in",
            y_src.as_str(),
            "--out",
            y_keep.as_str(),
        ],
        0,
        "YAML 無指定",
    )?;
    ensure_true(
        read_bytes(&y_keep)? == mixed_yaml.as_bytes(),
        "YAML 無指定でバイト列が変化しました",
    )?;
    let y_lf = root.join("lf.yaml");
    let _ = require_exit(
        bin,
        &[
            "normalize",
            "--in",
            y_src.as_str(),
            "--out",
            y_lf.as_str(),
            "--eol",
            "lf",
        ],
        0,
        "YAML --eol lf",
    )?;
    let y_lf_txt =
        String::from_utf8(read_bytes(&y_lf)?).map_err(|_| String::from("YAML UTF-8 不正"))?;
    ensure_true(
        has_no_cr(&y_lf_txt) && y_lf_txt.contains("# YAMLコメント"),
        "YAML --eol lf の構造改行統一またはコメント保持に失敗しました",
    )?;
    let yv = Yaml::parse(&y_lf_txt).map_err(|e| format!("YAML 再解析失敗: {e}"))?;
    ensure_true(
        yv.get_path_str("crlf") == Some("L1\r\nL2"),
        "YAML --eol lf で値内 CRLF が消失しました",
    )?;
    let y_crlf = root.join("crlf.yaml");
    let _ = require_exit(
        bin,
        &[
            "normalize",
            "--in",
            y_src.as_str(),
            "--out",
            y_crlf.as_str(),
            "--eol",
            "crlf",
        ],
        0,
        "YAML --eol crlf",
    )?;
    let y_crlf_txt =
        String::from_utf8(read_bytes(&y_crlf)?).map_err(|_| String::from("YAML UTF-8 不正"))?;
    ensure_true(
        has_only_crlf_line_endings(&y_crlf_txt),
        "YAML --eol crlf の構造改行が不統一です",
    )?;
    let yv2 = Yaml::parse(&y_crlf_txt).map_err(|e| format!("YAML 再解析失敗: {e}"))?;
    ensure_true(
        yv2.get_path_str("lf") == Some("A\nB"),
        "YAML --eol crlf で値内 LF が汚染されました",
    )?;
    let y_both = root.join("both.yaml");
    let _ = require_exit(
        bin,
        &[
            "normalize",
            "--in",
            y_src.as_str(),
            "--out",
            y_both.as_str(),
            "--eol",
            "lf",
            "--value-eol",
            "lf",
        ],
        0,
        "YAML 両方 lf",
    )?;
    let y_both_txt =
        String::from_utf8(read_bytes(&y_both)?).map_err(|_| String::from("YAML UTF-8 不正"))?;
    let yv3 = Yaml::parse(&y_both_txt).map_err(|e| format!("YAML 再解析失敗: {e}"))?;
    ensure_true(
        yv3.get_path_str("crlf") == Some("L1\nL2"),
        "YAML --value-eol lf が反映されませんでした",
    )?;

    // XML
    let mixed_xml = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\r\n<root>\n  <crlf>L1&#xD;\nL2</crlf>\r\n  <lf>A\nB</lf>\n</root>\r\n";
    let x_src = root.join("mixed.xml");
    write_bytes(&x_src, mixed_xml.as_bytes())?;
    let x_keep = root.join("keep.xml");
    let _ = require_exit(
        bin,
        &[
            "normalize",
            "--in",
            x_src.as_str(),
            "--out",
            x_keep.as_str(),
        ],
        0,
        "XML 無指定",
    )?;
    ensure_true(
        read_bytes(&x_keep)? == mixed_xml.as_bytes(),
        "XML 無指定でバイト列が変化しました",
    )?;
    let x_lf = root.join("lf.xml");
    let _ = require_exit(
        bin,
        &[
            "normalize",
            "--in",
            x_src.as_str(),
            "--out",
            x_lf.as_str(),
            "--eol",
            "lf",
        ],
        0,
        "XML --eol lf",
    )?;
    let x_lf_txt =
        String::from_utf8(read_bytes(&x_lf)?).map_err(|_| String::from("XML UTF-8 不正"))?;
    ensure_true(has_no_cr(&x_lf_txt), "XML --eol lf に CR が残っています")?;
    let xd = XDocument::parse(&x_lf_txt).map_err(|e| format!("XML 再解析失敗: {e}"))?;
    ensure_true(
        xd.xpath_value("//crlf")
            .map_err(|e| format!("XPath 失敗: {e}"))?
            .as_deref()
            == Some("L1\r\nL2"),
        "XML --eol lf で値内 CRLF (&#xD;\\n) が消失しました",
    )?;
    let x_crlf = root.join("crlf.xml");
    let _ = require_exit(
        bin,
        &[
            "normalize",
            "--in",
            x_src.as_str(),
            "--out",
            x_crlf.as_str(),
            "--eol",
            "crlf",
        ],
        0,
        "XML --eol crlf",
    )?;
    let x_crlf_txt =
        String::from_utf8(read_bytes(&x_crlf)?).map_err(|_| String::from("XML UTF-8 不正"))?;
    let xd2 = XDocument::parse(&x_crlf_txt).map_err(|e| format!("XML 再解析失敗: {e}"))?;
    ensure_true(
        xd2.xpath_value("//lf")
            .map_err(|e| format!("XPath 失敗: {e}"))?
            .as_deref()
            == Some("A\nB"),
        "XML --eol crlf で値内 LF が汚染されました",
    )?;
    let x_both = root.join("both.xml");
    let _ = require_exit(
        bin,
        &[
            "normalize",
            "--in",
            x_src.as_str(),
            "--out",
            x_both.as_str(),
            "--eol",
            "lf",
            "--value-eol",
            "lf",
        ],
        0,
        "XML 両方 lf",
    )?;
    let x_both_txt =
        String::from_utf8(read_bytes(&x_both)?).map_err(|_| String::from("XML UTF-8 不正"))?;
    let xd3 = XDocument::parse(&x_both_txt).map_err(|e| format!("XML 再解析失敗: {e}"))?;
    ensure_true(
        xd3.xpath_value("//crlf")
            .map_err(|e| format!("XPath 失敗: {e}"))?
            .as_deref()
            == Some("L1\nL2"),
        "XML --value-eol lf が反映されませんでした",
    )?;
    Ok(())
}
