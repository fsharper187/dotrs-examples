use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use dotrs::System::Text::Csv::{CsvOptions, CsvWriter};
use dotrs::System::Text::Json::{JsonObject, JsonValue};
use dotrs::System::Text::RegularExpressions::{Regex, RegexOptions};
use dotrs::System::Text::Yaml::{self, YamlMapping, YamlValue};
use dotrs::System::Xml::XDocument;

use crate::codec_struct;
use crate::codec_tabular;
use crate::domain::{
    DataFormat, DetectedEol, DocEolPolicy, ExitCode, InEncodingSpec, InputSource, OutEncodingSpec,
    OutputTarget, RegexOutFormat, ResolvedEncoding, SampleQuota, TextSampleError, XPathMode,
};
use crate::text_io;

/// `xpath` コマンドの実行引数
pub struct XPathCommand {
    pub input: InputSource,
    pub expr: String,
    pub mode: XPathMode,
    pub in_encoding: InEncodingSpec,
    pub allow_empty: bool,
}

/// `regex` コマンドの実行引数
pub struct RegexCommand {
    pub input: InputSource,
    pub output: OutputTarget,
    pub pattern: String,
    pub replace: Option<String>,
    pub out_format: RegexOutFormat,
    pub options: RegexOptions,
    pub in_encoding: InEncodingSpec,
    pub out_encoding: OutEncodingSpec,
    pub eol: DocEolPolicy,
    pub allow_empty: bool,
}

/// `validate` コマンドの実行引数
pub struct ValidateCommand {
    pub input: InputSource,
    pub format: Option<DataFormat>,
    pub in_encoding: InEncodingSpec,
    pub toml_v11: bool,
}

struct RegexHit {
    line: usize,
    matched: String,
    groups: Vec<String>,
}

/// `xpath` サブコマンドを実行し、終了コードを返します。
pub fn execute_xpath(cmd: &XPathCommand) -> Result<i32, TextSampleError> {
    let raw = text_io::read_input_bytes(&cmd.input)?;
    let settings = codec_tabular::xml_reader_settings();
    let doc = match cmd.in_encoding {
        InEncodingSpec::Auto => XDocument::load_bytes_with_settings(&raw, &settings)
            .map_err(|e| TextSampleError::ParseError(format!("XML 読込エラー: {e}")))?,
        InEncodingSpec::Explicit(_) => {
            let (text, _) = text_io::decode_bytes(&raw, cmd.in_encoding, true)?;
            XDocument::parse_with_settings(&text, &settings)
                .map_err(|e| TextSampleError::ParseError(format!("XML 解析エラー: {e}")))?
        }
    };

    match cmd.mode {
        XPathMode::Count => {
            let vals = doc
                .xpath_values(&cmd.expr)
                .map_err(|e| TextSampleError::XPathError(format!("{e}")))?;
            let out = format!("{}\n", vals.len());
            text_io::write_output_bytes(out.as_bytes(), &OutputTarget::Stdout)?;
            Ok(ExitCode::SUCCESS)
        }
        XPathMode::Values => {
            let vals = doc
                .xpath_values(&cmd.expr)
                .map_err(|e| TextSampleError::XPathError(format!("{e}")))?;
            if vals.is_empty() {
                if cmd.allow_empty {
                    return Ok(ExitCode::SUCCESS);
                }
                return Ok(ExitCode::NO_MATCH);
            }
            let mut out = String::new();
            for v in vals {
                out.push_str(&v);
                out.push('\n');
            }
            text_io::write_output_bytes(out.as_bytes(), &OutputTarget::Stdout)?;
            Ok(ExitCode::SUCCESS)
        }
        XPathMode::Xml => {
            let elems = doc
                .xpath_elements(&cmd.expr)
                .map_err(|e| TextSampleError::XPathError(format!("{e}")))?;
            if elems.is_empty() {
                if cmd.allow_empty {
                    return Ok(ExitCode::SUCCESS);
                }
                return Ok(ExitCode::NO_MATCH);
            }
            let mut out = String::new();
            for elem in elems {
                let frag = elem
                    .to_xml_string()
                    .map_err(|e| TextSampleError::XPathError(format!("XML 断片出力エラー: {e}")))?;
                out.push_str(&frag);
                if !frag.ends_with('\n') {
                    out.push('\n');
                }
            }
            text_io::write_output_bytes(out.as_bytes(), &OutputTarget::Stdout)?;
            Ok(ExitCode::SUCCESS)
        }
    }
}

/// `regex` サブコマンド（抽出・置換）を実行し、終了コードを返します。
pub fn execute_regex(cmd: &RegexCommand) -> Result<i32, TextSampleError> {
    let raw = text_io::read_input_bytes(&cmd.input)?;
    let (text, in_enc) = text_io::decode_bytes(&raw, cmd.in_encoding, false)?;
    let regex = Regex::create_with_options(&cmd.pattern, cmd.options)
        .map_err(|e| TextSampleError::RegexError(format!("{e}")))?;

    if let Some(template) = &cmd.replace {
        let replaced = regex.replace(&text, template);
        let final_text = text_io::rewrite_plain_eol(&replaced, cmd.eol);
        text_io::encode_and_write(&final_text, in_enc, cmd.out_encoding, &cmd.output)?;
        return Ok(ExitCode::SUCCESS);
    }

    let mut hits: Vec<RegexHit> = Vec::new();
    let mut max_groups = 0usize;
    let mut last_byte = 0usize;
    let mut cur_line = 1usize;

    for m in regex.matches(&text) {
        if hits.len() >= SampleQuota::MAX_REGEX_MATCHES {
            return Err(TextSampleError::QuotaExceeded(format!(
                "正規表現の一致件数が上限 ({}) を超えました",
                SampleQuota::MAX_REGEX_MATCHES
            )));
        }
        let match_start = m.index();
        if let Some(between) = text.get(last_byte..match_start) {
            cur_line = cur_line.saturating_add(count_line_breaks(between));
            last_byte = match_start;
        }
        let mut groups: Vec<String> = Vec::new();
        for g in m.groups().iter().skip(1) {
            groups.push(String::from(g.value()));
        }
        if groups.len() > max_groups {
            max_groups = groups.len();
        }
        hits.push(RegexHit {
            line: cur_line,
            matched: String::from(m.value()),
            groups,
        });
    }

    if hits.is_empty() && !cmd.allow_empty {
        return Ok(ExitCode::NO_MATCH);
    }

    let detected = text_io::detect_plain_eol(&text).detected;
    let out_text = format_regex_hits(&hits, max_groups, cmd.out_format, cmd.eol, detected)?;
    let out_enc = match cmd.out_encoding {
        OutEncodingSpec::Preserve => ResolvedEncoding::utf8(),
        OutEncodingSpec::Explicit(e) => e,
    };
    let bytes = text_io::encode_text(&out_text, out_enc)?;
    text_io::write_output_bytes(&bytes, &cmd.output)?;
    Ok(ExitCode::SUCCESS)
}

fn count_line_breaks(slice: &str) -> usize {
    let mut count = 0usize;
    let mut chars = slice.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\r' {
            if chars.peek() == Some(&'\n') {
                let _ = chars.next();
            }
            count = count.saturating_add(1);
        } else if ch == '\n' {
            count = count.saturating_add(1);
        }
    }
    count
}

fn format_regex_hits(
    hits: &[RegexHit],
    max_groups: usize,
    out_format: RegexOutFormat,
    eol_policy: DocEolPolicy,
    detected: DetectedEol,
) -> Result<String, TextSampleError> {
    let eol = match eol_policy {
        DocEolPolicy::Preserve => detected.as_str(),
        DocEolPolicy::Lf => "\n",
        DocEolPolicy::Crlf => "\r\n",
    };
    match out_format {
        RegexOutFormat::Text => {
            let mut out = String::new();
            for hit in hits {
                out.push_str(&format!("{}:{}", hit.line, hit.matched));
                for g in &hit.groups {
                    out.push('\t');
                    out.push_str(g);
                }
                out.push_str(eol);
            }
            Ok(out)
        }
        RegexOutFormat::Json => {
            let mut arr: Vec<JsonValue> = Vec::with_capacity(hits.len());
            for hit in hits {
                let mut obj = JsonObject::with_capacity(3);
                obj.insert("line", JsonValue::from(hit.line as u64));
                obj.insert("match", JsonValue::String(hit.matched.clone()));
                let gvals: Vec<JsonValue> = hit
                    .groups
                    .iter()
                    .map(|g| JsonValue::String(g.clone()))
                    .collect();
                obj.insert("groups", JsonValue::Array(gvals));
                arr.push(JsonValue::Object(obj));
            }
            let mut rendered = JsonValue::Array(arr).to_string_pretty();
            rendered.push('\n');
            Ok(text_io::rewrite_structural_eol(
                &rendered,
                DataFormat::Json,
                eol,
            ))
        }
        RegexOutFormat::Csv => {
            let mut headers: Vec<String> = Vec::with_capacity(max_groups.saturating_add(2));
            headers.push(String::from("line"));
            headers.push(String::from("match"));
            for idx in 1..=max_groups {
                headers.push(format!("group_{idx}"));
            }
            let header_refs: Vec<&str> = headers.iter().map(String::as_str).collect();
            let mut rows_owned: Vec<Vec<String>> = Vec::with_capacity(hits.len());
            for hit in hits {
                let mut row: Vec<String> = Vec::with_capacity(headers.len());
                row.push(format!("{}", hit.line));
                row.push(hit.matched.clone());
                for g in 0..max_groups {
                    row.push(hit.groups.get(g).cloned().unwrap_or_default());
                }
                rows_owned.push(row);
            }
            let row_vecs: Vec<Vec<&str>> = rows_owned
                .iter()
                .map(|r| r.iter().map(String::as_str).collect())
                .collect();
            let row_refs: Vec<&[&str]> = row_vecs.iter().map(Vec::as_slice).collect();
            let opts = CsvOptions::new().with_write_crlf(eol == "\r\n");
            let rendered =
                CsvWriter::<Vec<u8>>::write_to_string(opts, Some(&header_refs), &row_refs)
                    .map_err(|e| {
                        TextSampleError::ParseError(format!("正規表現 CSV 出力エラー: {e}"))
                    })?;
            Ok(rendered)
        }
        RegexOutFormat::Yaml => {
            let mut seq: Vec<YamlValue> = Vec::with_capacity(hits.len());
            for hit in hits {
                let mut map = YamlMapping::with_capacity(3);
                map.insert("line", YamlValue::from(hit.line as u64));
                map.insert("match", YamlValue::String(hit.matched.clone()));
                let gvals: Vec<YamlValue> = hit
                    .groups
                    .iter()
                    .map(|g| YamlValue::String(g.clone()))
                    .collect();
                map.insert("groups", YamlValue::Sequence(gvals));
                seq.push(YamlValue::Mapping(map));
            }
            let opts = Yaml::YamlEmitOptions::new()
                .with_line_ending(if eol == "\r\n" {
                    Yaml::LineEnding::Crlf
                } else {
                    Yaml::LineEnding::Lf
                })
                .with_literal_block_strings(false);
            Yaml::to_string_with_options(&YamlValue::Sequence(seq), &opts)
                .map_err(|e| TextSampleError::ParseError(format!("正規表現 YAML 出力エラー: {e}")))
        }
    }
}

/// `validate` サブコマンドを実行して診断サマリ（固定 6 行 LF 区切り）を出力します。
pub fn execute_validate(cmd: &ValidateCommand) -> Result<i32, TextSampleError> {
    let format = resolve_input_format(&cmd.input, cmd.format)?;
    let raw = text_io::read_input_bytes(&cmd.input)?;
    let is_xml = matches!(format, DataFormat::Xml);
    let (text, resolved_enc) = text_io::decode_bytes(&raw, cmd.in_encoding, is_xml)?;
    let eol_stats = text_io::detect_structural_eol(&text, format);

    let (root_kind, top_entries) = match format {
        DataFormat::Xml => {
            let settings = codec_tabular::xml_reader_settings();
            let doc = XDocument::parse_with_settings(&text, &settings)
                .map_err(|e| TextSampleError::ParseError(format!("XML 検証エラー: {e}")))?;
            let count = doc.root().map(|r| r.elements().count()).unwrap_or(0);
            ("element", count)
        }
        DataFormat::Toml => {
            let node = codec_struct::parse_toml_to_node(&text, cmd.toml_v11)?;
            node.validate_depth(SampleQuota::MAX_NESTING_DEPTH)?;
            (node.root_kind_str(), node.top_entries())
        }
        DataFormat::Yaml => {
            let node = codec_struct::parse_yaml_to_node(&text)?;
            node.validate_depth(SampleQuota::MAX_NESTING_DEPTH)?;
            (node.root_kind_str(), node.top_entries())
        }
        DataFormat::Json => {
            let node = codec_struct::parse_json_to_node(&text)?;
            node.validate_depth(SampleQuota::MAX_NESTING_DEPTH)?;
            (node.root_kind_str(), node.top_entries())
        }
        DataFormat::Ndjson => {
            let node = codec_struct::parse_ndjson_to_node(&text)?;
            node.validate_depth(SampleQuota::MAX_NESTING_DEPTH)?;
            (node.root_kind_str(), node.top_entries())
        }
        DataFormat::Csv => {
            let node = codec_tabular::parse_csv_to_node(&text, false)?;
            (node.root_kind_str(), node.top_entries())
        }
        DataFormat::KeyValue => {
            let node = codec_tabular::parse_kv_to_node(&text, cmd.input.path_hint())?;
            node.validate_depth(SampleQuota::MAX_NESTING_DEPTH)?;
            (node.root_kind_str(), node.top_entries())
        }
    };

    let report = format!(
        "valid=true\nformat={}\nencoding={}\nstructural_eol={}\nroot_kind={}\ntop_entries={}\n",
        format.as_str(),
        resolved_enc.display_name(),
        eol_stats.kind.as_str(),
        root_kind,
        top_entries
    );
    text_io::write_output_bytes(report.as_bytes(), &OutputTarget::Stdout)?;
    Ok(ExitCode::SUCCESS)
}

/// 入力元と明示指定から `DataFormat` を解決します（標準入力で未指定時はエラー）。
pub fn resolve_input_format(
    source: &InputSource,
    explicit: Option<DataFormat>,
) -> Result<DataFormat, TextSampleError> {
    if let Some(fmt) = explicit {
        return Ok(fmt);
    }
    match source {
        InputSource::Stdin => Err(TextSampleError::FormatRequiredForStdin),
        InputSource::File(path) => DataFormat::from_path_extension(path).ok_or_else(|| {
            TextSampleError::UnsupportedFormat(format!(
                "拡張子から形式を判別できません (--from / --format を指定してください): {path}"
            ))
        }),
    }
}
