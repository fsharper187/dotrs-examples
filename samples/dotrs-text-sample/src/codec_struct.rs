use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use dotrs::System::IO::Cursor;
use dotrs::System::Text::Json::{JsonLinesReader, JsonNumber, JsonObject, JsonOptions, JsonValue};
use dotrs::System::Text::Toml::{
    self, LineEnding as TomlLineEnding, ParseOptions as TomlParseOptions,
    SerializeOptions as TomlSerializeOptions, TomlDateTime, TomlDocument, TomlQuota, TomlTable,
    TomlValue,
};
use dotrs::System::Text::Yaml::{
    self, LineEnding as YamlLineEnding, QuotePolicy, YamlDateTime, YamlDocument,
    YamlDocumentStream, YamlEmitOptions, YamlMapping, YamlParseOptions, YamlQuota, YamlValue,
};

use crate::domain::{
    DataFormat, DetectedEol, DocEolPolicy, DotPath, FormatDefaults, NullPolicy, SampleQuota,
    TextSampleError, ValueEolPolicy,
};
use crate::model::DataNode;
use crate::text_io;

/// TOML パーサオプションを構築します（クォータ厳格適用）。
pub fn toml_parse_options(v11: bool) -> TomlParseOptions {
    let base = if v11 {
        TomlParseOptions::v1_1()
    } else {
        TomlParseOptions::v1_0()
    };
    base.with_quota(
        TomlQuota::new()
            .with_max_bytes(SampleQuota::MAX_INPUT_BYTES)
            .with_max_depth(SampleQuota::MAX_NESTING_DEPTH),
    )
}

/// YAML パーサオプションを構築します（クォータ厳格適用）。
pub fn yaml_parse_options() -> YamlParseOptions {
    YamlParseOptions::new().with_quota(
        YamlQuota::new()
            .with_max_input_bytes(SampleQuota::MAX_INPUT_BYTES)
            .with_max_depth(SampleQuota::MAX_NESTING_DEPTH),
    )
}

/// JSON パーサオプションを構築します（クォータ厳格適用）。
pub fn json_parse_options() -> JsonOptions {
    JsonOptions::new().with_max_depth(SampleQuota::MAX_NESTING_DEPTH)
}

/// TOML テキストを `DataNode` へ変換します。
pub fn parse_toml_to_node(text: &str, v11: bool) -> Result<DataNode, TextSampleError> {
    let opts = toml_parse_options(v11);
    let table = Toml::parse_with(text, &opts)
        .map_err(|e| TextSampleError::ParseError(format!("TOML 解析エラー: {e}")))?;
    Ok(toml_table_to_node(&table))
}

fn toml_table_to_node(table: &TomlTable) -> DataNode {
    let mut entries: Vec<(String, DataNode)> = Vec::with_capacity(table.len());
    for (k, v) in table.iter() {
        entries.push((k.clone(), toml_value_to_node(v)));
    }
    DataNode::Map(entries)
}

fn toml_value_to_node(value: &TomlValue) -> DataNode {
    match value {
        TomlValue::String(s) => DataNode::String(s.clone()),
        TomlValue::Integer(n) => DataNode::Int(*n),
        TomlValue::Float(f) => DataNode::Float(*f),
        TomlValue::Boolean(b) => DataNode::Bool(*b),
        TomlValue::DateTime(dt) => DataNode::DateTime(dt.to_rfc3339()),
        TomlValue::Array(items) => DataNode::Array(items.iter().map(toml_value_to_node).collect()),
        TomlValue::Table(tbl) => toml_table_to_node(tbl),
    }
}

/// `DataNode` を TOML テキストへシリアライズします。
pub fn emit_node_to_toml(
    node: &DataNode,
    null_policy: NullPolicy,
    root_key: &str,
    eol_policy: DocEolPolicy,
    detected: DetectedEol,
) -> Result<String, TextSampleError> {
    let root_table = match node {
        DataNode::Map(entries) => map_entries_to_toml_table(entries, null_policy)?,
        DataNode::Array(_) => {
            let mut tbl = TomlTable::new();
            if let Some(val) = node_to_toml_value(node, null_policy)? {
                tbl.insert(String::from(root_key), val);
            }
            tbl
        }
        DataNode::Null => match null_policy {
            NullPolicy::Skip | NullPolicy::Empty => TomlTable::new(),
            NullPolicy::Error => {
                return Err(TextSampleError::NullNotAllowedInTarget(String::from(
                    "TOML は Null 値を表現できません",
                )));
            }
        },
        other => {
            let mut tbl = TomlTable::new();
            if let Some(val) = node_to_toml_value(other, null_policy)? {
                tbl.insert(String::from(root_key), val);
            }
            tbl
        }
    };
    let line_ending = match eol_policy {
        DocEolPolicy::Lf => TomlLineEnding::Lf,
        DocEolPolicy::Crlf => TomlLineEnding::Crlf,
        DocEolPolicy::Preserve => match detected {
            DetectedEol::Crlf => TomlLineEnding::Crlf,
            DetectedEol::Lf | DetectedEol::Cr => TomlLineEnding::Lf,
        },
    };
    let opts = TomlSerializeOptions::new()
        .with_line_ending(line_ending)
        .with_max_depth(SampleQuota::MAX_NESTING_DEPTH);
    let rendered = Toml::to_string_with(&root_table, &opts)
        .map_err(|e| TextSampleError::ParseError(format!("TOML 出力エラー: {e}")))?;
    if matches!(eol_policy, DocEolPolicy::Preserve) && matches!(detected, DetectedEol::Cr) {
        Ok(text_io::rewrite_structural_eol(
            &rendered,
            DataFormat::Toml,
            "\r",
        ))
    } else {
        Ok(rendered)
    }
}

fn map_entries_to_toml_table(
    entries: &[(String, DataNode)],
    null_policy: NullPolicy,
) -> Result<TomlTable, TextSampleError> {
    let mut tbl = TomlTable::new();
    for (k, v) in entries {
        if let Some(tv) = node_to_toml_value(v, null_policy)? {
            tbl.insert(k.clone(), tv);
        }
    }
    Ok(tbl)
}

fn node_to_toml_value(
    node: &DataNode,
    null_policy: NullPolicy,
) -> Result<Option<TomlValue>, TextSampleError> {
    match node {
        DataNode::Null => match null_policy {
            NullPolicy::Skip => Ok(None),
            NullPolicy::Empty => Ok(Some(TomlValue::String(String::new()))),
            NullPolicy::Error => Err(TextSampleError::NullNotAllowedInTarget(String::from(
                "TOML 変換中に Null 値が検出されました (--null-policy error)",
            ))),
        },
        DataNode::Bool(b) => Ok(Some(TomlValue::Boolean(*b))),
        DataNode::Int(n) => Ok(Some(TomlValue::Integer(*n))),
        DataNode::Float(f) => Ok(Some(TomlValue::Float(*f))),
        DataNode::DateTime(dt_str) => {
            if let Ok(dt) = TomlDateTime::parse_with(
                dt_str,
                Toml::TomlVersion::V1_0,
                Toml::LeapSecondPolicy::Allow,
            ) {
                Ok(Some(TomlValue::DateTime(dt)))
            } else {
                Ok(Some(TomlValue::String(dt_str.clone())))
            }
        }
        DataNode::String(s) => Ok(Some(TomlValue::String(s.clone()))),
        DataNode::Array(items) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                if let Some(v) = node_to_toml_value(item, null_policy)? {
                    out.push(v);
                }
            }
            Ok(Some(TomlValue::Array(out)))
        }
        DataNode::Map(entries) => {
            let tbl = map_entries_to_toml_table(entries, null_policy)?;
            Ok(Some(TomlValue::Table(tbl)))
        }
    }
}

/// TOML に対してコメント・空行・既存改行を保持した無損失 `set` を実行します。
pub fn set_toml_lossless(
    text: &str,
    path: &DotPath,
    value: &DataNode,
    v11: bool,
    eol_policy: DocEolPolicy,
    value_eol: ValueEolPolicy,
) -> Result<String, TextSampleError> {
    let opts = toml_parse_options(v11);
    let mut doc = TomlDocument::parse_with(text, &opts)
        .map_err(|e| TextSampleError::ParseError(format!("TOML 無損失解析エラー: {e}")))?;
    let detected = text_io::detect_structural_eol(text, DataFormat::Toml).detected;
    let toml_val = node_to_toml_value(value, NullPolicy::Error)?.ok_or_else(|| {
        TextSampleError::NullNotAllowedInTarget(String::from("TOML は Null 値を保持できません"))
    })?;
    let updated = if doc.set_path(&path.to_toml_path(), toml_val.clone()).is_ok() {
        let mut rendered = doc.to_toml_string();
        if !matches!(value_eol, ValueEolPolicy::Preserve) {
            let mut node = parse_toml_to_node(&rendered, v11)?;
            node.apply_value_eol_policy(value_eol);
            rendered = emit_node_to_toml(
                &node,
                NullPolicy::Skip,
                FormatDefaults::DEFAULT_ROOT_KEY,
                eol_policy,
                detected,
            )?;
        }
        rendered
    } else {
        let mut node = parse_toml_to_node(text, v11)?;
        node.set_by_path(path, value.clone())?;
        node.apply_value_eol_policy(value_eol);
        emit_node_to_toml(
            &node,
            NullPolicy::Skip,
            FormatDefaults::DEFAULT_ROOT_KEY,
            eol_policy,
            detected,
        )?
    };
    Ok(text_io::apply_doc_eol_to_structured(
        &updated,
        DataFormat::Toml,
        eol_policy,
    ))
}

/// TOML テキストを正規化します（`--value-eol preserve` 時はコメント・空行を完全保持）。
pub fn normalize_toml(
    text: &str,
    v11: bool,
    eol_policy: DocEolPolicy,
    value_eol: ValueEolPolicy,
) -> Result<String, TextSampleError> {
    let opts = toml_parse_options(v11);
    let _ = TomlDocument::parse_with(text, &opts)
        .map_err(|e| TextSampleError::ParseError(format!("TOML 解析エラー: {e}")))?;
    if matches!(value_eol, ValueEolPolicy::Preserve) {
        return Ok(text_io::apply_doc_eol_to_structured(
            text,
            DataFormat::Toml,
            eol_policy,
        ));
    }
    let detected = text_io::detect_structural_eol(text, DataFormat::Toml).detected;
    let mut node = parse_toml_to_node(text, v11)?;
    node.apply_value_eol_policy(value_eol);
    emit_node_to_toml(
        &node,
        NullPolicy::Skip,
        FormatDefaults::DEFAULT_ROOT_KEY,
        eol_policy,
        detected,
    )
}

/// YAML テキストを `DataNode` へ変換します（アンカー・エイリアス・マージ解決済み）。
pub fn parse_yaml_to_node(text: &str) -> Result<DataNode, TextSampleError> {
    let opts = yaml_parse_options();
    let stream = YamlDocumentStream::parse_with_options(text, &opts)
        .map_err(|e| TextSampleError::ParseError(format!("YAML 解析エラー: {e}")))?;
    let docs = stream
        .to_values_with_options(&opts)
        .map_err(|e| TextSampleError::ParseError(format!("YAML 展開エラー: {e}")))?;
    match docs.len() {
        0 => Ok(DataNode::empty_map()),
        1 => Ok(docs
            .first()
            .map(yaml_value_to_node)
            .unwrap_or_else(DataNode::empty_map)),
        _ => Ok(DataNode::Array(
            docs.iter().map(yaml_value_to_node).collect(),
        )),
    }
}

fn yaml_value_to_node(value: &YamlValue) -> DataNode {
    match value {
        YamlValue::Null => DataNode::Null,
        YamlValue::Boolean(b) => DataNode::Bool(*b),
        YamlValue::Integer(n) => DataNode::Int(*n),
        YamlValue::UnsignedInteger(u) => {
            if let Ok(n) = i64::try_from(*u) {
                DataNode::Int(n)
            } else {
                DataNode::Float(*u as f64)
            }
        }
        YamlValue::Float(f) => DataNode::Float(*f),
        YamlValue::String(s) => DataNode::String(s.clone()),
        YamlValue::DateTime(dt) => DataNode::DateTime(format!("{dt}")),
        YamlValue::Sequence(items) => {
            DataNode::Array(items.iter().map(yaml_value_to_node).collect())
        }
        YamlValue::Mapping(map) => {
            let mut entries: Vec<(String, DataNode)> = Vec::with_capacity(map.len());
            for (k, v) in map.iter() {
                let key = yaml_key_to_string(k);
                entries.push((key, yaml_value_to_node(v)));
            }
            DataNode::Map(entries)
        }
        YamlValue::Tagged(tagged) => yaml_value_to_node(&tagged.value),
    }
}

fn yaml_key_to_string(key: &YamlValue) -> String {
    match key {
        YamlValue::String(s) => s.clone(),
        YamlValue::Integer(n) => format!("{n}"),
        YamlValue::UnsignedInteger(u) => format!("{u}"),
        YamlValue::Boolean(b) => String::from(if *b { "true" } else { "false" }),
        YamlValue::Null => String::from("null"),
        YamlValue::Float(f) => crate::model::format_canonical_float(*f),
        YamlValue::DateTime(dt) => format!("{dt}"),
        other => Yaml::to_string(other).unwrap_or_default().trim().into(),
    }
}

/// `DataNode` を YAML テキストへシリアライズします（`\r\n` 保護のため二重引用符出力）。
pub fn emit_node_to_yaml(
    node: &DataNode,
    eol_policy: DocEolPolicy,
    detected: DetectedEol,
) -> Result<String, TextSampleError> {
    let yaml_val = node_to_yaml_value(node);
    let line_ending = match eol_policy {
        DocEolPolicy::Lf => YamlLineEnding::Lf,
        DocEolPolicy::Crlf => YamlLineEnding::Crlf,
        DocEolPolicy::Preserve => match detected {
            DetectedEol::Crlf => YamlLineEnding::Crlf,
            DetectedEol::Lf | DetectedEol::Cr => YamlLineEnding::Lf,
        },
    };
    let opts = YamlEmitOptions::new()
        .with_quote_policy(QuotePolicy::Yaml11CompatSafe)
        .with_indent(FormatDefaults::YAML_INDENT_SPACES)
        .with_line_ending(line_ending)
        .with_literal_block_strings(false)
        .with_max_depth(SampleQuota::MAX_NESTING_DEPTH);
    let rendered = Yaml::to_string_with_options(&yaml_val, &opts)
        .map_err(|e| TextSampleError::ParseError(format!("YAML 出力エラー: {e}")))?;
    if matches!(eol_policy, DocEolPolicy::Preserve) && matches!(detected, DetectedEol::Cr) {
        Ok(text_io::rewrite_structural_eol(
            &rendered,
            DataFormat::Yaml,
            "\r",
        ))
    } else {
        Ok(rendered)
    }
}

fn node_to_yaml_value(node: &DataNode) -> YamlValue {
    match node {
        DataNode::Null => YamlValue::Null,
        DataNode::Bool(b) => YamlValue::Boolean(*b),
        DataNode::Int(n) => YamlValue::Integer(*n),
        DataNode::Float(f) => YamlValue::Float(*f),
        DataNode::DateTime(dt_str) => {
            if let Ok(dt) = YamlDateTime::parse(dt_str) {
                YamlValue::DateTime(dt)
            } else {
                YamlValue::String(dt_str.clone())
            }
        }
        DataNode::String(s) => YamlValue::String(s.clone()),
        DataNode::Array(items) => {
            YamlValue::Sequence(items.iter().map(node_to_yaml_value).collect())
        }
        DataNode::Map(entries) => {
            let mut map = YamlMapping::with_capacity(entries.len());
            for (k, v) in entries {
                map.insert(k.clone(), node_to_yaml_value(v));
            }
            YamlValue::Mapping(map)
        }
    }
}

/// YAML に対してコメント・空行・既存改行を保持した無損失 `set` を実行します。
pub fn set_yaml_lossless(
    text: &str,
    path: &DotPath,
    value: &DataNode,
    eol_policy: DocEolPolicy,
    value_eol: ValueEolPolicy,
) -> Result<String, TextSampleError> {
    let opts = yaml_parse_options();
    let mut doc = YamlDocument::parse_with_options(text, &opts)
        .map_err(|e| TextSampleError::ParseError(format!("YAML 無損失解析エラー: {e}")))?;
    let detected = text_io::detect_structural_eol(text, DataFormat::Yaml).detected;
    let yaml_val = node_to_yaml_value(value);
    doc.set_path(&path.to_yaml_path(), yaml_val)
        .map_err(|e| TextSampleError::ParseError(format!("YAML 更新エラー: {e}")))?;
    let mut rendered = doc.to_yaml_string();
    if !matches!(value_eol, ValueEolPolicy::Preserve) {
        let mut node = parse_yaml_to_node(&rendered)?;
        node.apply_value_eol_policy(value_eol);
        rendered = emit_node_to_yaml(&node, eol_policy, detected)?;
    }
    Ok(text_io::apply_doc_eol_to_structured(
        &rendered,
        DataFormat::Yaml,
        eol_policy,
    ))
}

/// YAML テキストを正規化します（`--value-eol preserve` 時はコメント・空行を完全保持）。
pub fn normalize_yaml(
    text: &str,
    eol_policy: DocEolPolicy,
    value_eol: ValueEolPolicy,
) -> Result<String, TextSampleError> {
    let opts = yaml_parse_options();
    let _ = YamlDocumentStream::parse_with_options(text, &opts)
        .map_err(|e| TextSampleError::ParseError(format!("YAML 解析エラー: {e}")))?;
    if matches!(value_eol, ValueEolPolicy::Preserve) {
        return Ok(text_io::apply_doc_eol_to_structured(
            text,
            DataFormat::Yaml,
            eol_policy,
        ));
    }
    let detected = text_io::detect_structural_eol(text, DataFormat::Yaml).detected;
    let mut node = parse_yaml_to_node(text)?;
    node.apply_value_eol_policy(value_eol);
    emit_node_to_yaml(&node, eol_policy, detected)
}

/// JSON テキストを `DataNode` へ変換します。
pub fn parse_json_to_node(text: &str) -> Result<DataNode, TextSampleError> {
    let opts = json_parse_options();
    let val = JsonValue::parse_with_options(text, &opts)
        .map_err(|e| TextSampleError::ParseError(format!("JSON 解析エラー: {e}")))?;
    Ok(json_value_to_node(&val))
}

/// NDJSON テキストを `DataNode::Array` へ変換します。
pub fn parse_ndjson_to_node(text: &str) -> Result<DataNode, TextSampleError> {
    let cursor = Cursor::new(text.as_bytes());
    let mut reader = JsonLinesReader::with_options(cursor, json_parse_options());
    let mut items: Vec<DataNode> = Vec::new();
    while let Some(val) = reader
        .next_value()
        .map_err(|e| TextSampleError::ParseError(format!("NDJSON 解析エラー: {e}")))?
    {
        items.push(json_value_to_node(&val));
    }
    Ok(DataNode::Array(items))
}

fn json_value_to_node(value: &JsonValue) -> DataNode {
    match value {
        JsonValue::Null => DataNode::Null,
        JsonValue::Bool(b) => DataNode::Bool(*b),
        JsonValue::Number(num) => {
            if let Some(i) = num.as_i64() {
                DataNode::Int(i)
            } else if let Some(u) = num.as_u64() {
                DataNode::Float(u as f64)
            } else {
                DataNode::Float(num.as_f64())
            }
        }
        JsonValue::String(s) => DataNode::String(s.clone()),
        JsonValue::Array(items) => DataNode::Array(items.iter().map(json_value_to_node).collect()),
        JsonValue::Object(obj) => {
            let mut entries = Vec::with_capacity(obj.len());
            for (k, v) in obj.iter() {
                entries.push((k.clone(), json_value_to_node(v)));
            }
            DataNode::Map(entries)
        }
    }
}

/// `DataNode` を `JsonValue` へ変換します（非有限浮動小数点はエラー）。
pub fn node_to_json_value(node: &DataNode) -> Result<JsonValue, TextSampleError> {
    match node {
        DataNode::Null => Ok(JsonValue::Null),
        DataNode::Bool(b) => Ok(JsonValue::Bool(*b)),
        DataNode::Int(n) => Ok(JsonValue::Number(JsonNumber::from_i64(*n))),
        DataNode::Float(f) => {
            let num = JsonNumber::from_f64(*f).ok_or_else(|| {
                TextSampleError::TypeConversionError(String::from(
                    "NaN / Infinity は JSON 数値として表現できません",
                ))
            })?;
            Ok(JsonValue::Number(num))
        }
        DataNode::DateTime(dt) => Ok(JsonValue::String(dt.clone())),
        DataNode::String(s) => Ok(JsonValue::String(s.clone())),
        DataNode::Array(items) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                out.push(node_to_json_value(item)?);
            }
            Ok(JsonValue::Array(out))
        }
        DataNode::Map(entries) => {
            let mut obj = JsonObject::with_capacity(entries.len());
            for (k, v) in entries {
                obj.insert(k.clone(), node_to_json_value(v)?);
            }
            Ok(JsonValue::Object(obj))
        }
    }
}

/// `DataNode` を JSON テキストへシリアライズします。
pub fn emit_node_to_json(
    node: &DataNode,
    compact: bool,
    eol_policy: DocEolPolicy,
    detected: DetectedEol,
) -> Result<String, TextSampleError> {
    let val = node_to_json_value(node)?;
    let eol = eol_policy.resolve_str(detected);
    let mut rendered = if compact {
        val.to_json_string()
    } else {
        val.to_string_pretty()
    };
    rendered.push('\n');
    Ok(text_io::rewrite_structural_eol(
        &rendered,
        DataFormat::Json,
        eol,
    ))
}

/// `DataNode` を NDJSON テキストへシリアライズします。
pub fn emit_node_to_ndjson(
    node: &DataNode,
    eol_policy: DocEolPolicy,
    detected: DetectedEol,
) -> Result<String, TextSampleError> {
    let eol = eol_policy.resolve_str(detected);
    let mut out = String::new();
    match node {
        DataNode::Array(items) => {
            for item in items {
                let val = node_to_json_value(item)?;
                out.push_str(&val.to_json_string());
                out.push_str(eol);
            }
        }
        other => {
            let val = node_to_json_value(other)?;
            out.push_str(&val.to_json_string());
            out.push_str(eol);
        }
    }
    Ok(out)
}

/// JSON / NDJSON テキストを 2 軸独立で正規化します。
pub fn normalize_json_family(
    text: &str,
    format: DataFormat,
    eol_policy: DocEolPolicy,
    value_eol: ValueEolPolicy,
) -> Result<String, TextSampleError> {
    let _ = match format {
        DataFormat::Ndjson => parse_ndjson_to_node(text)?,
        _ => parse_json_to_node(text)?,
    };
    let val_updated = text_io::rewrite_json_value_escapes(text, value_eol);
    Ok(text_io::apply_doc_eol_to_structured(
        &val_updated,
        format,
        eol_policy,
    ))
}

/// 空白数定数の参照（将来のカスタム整形連携用）
#[allow(dead_code)]
pub const fn json_indent_spaces() -> usize {
    FormatDefaults::JSON_INDENT_SPACES
}
