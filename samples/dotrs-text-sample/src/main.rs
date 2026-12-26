#![no_std]
#![no_main]
#![forbid(unsafe_code)]
#![deny(warnings)]
#![allow(non_snake_case)]
#![windows_subsystem = "console"]

extern crate alloc;

mod cli;
mod codec_struct;
mod codec_tabular;
mod domain;
mod domain_path;
mod eol_scan;
mod model;
mod query;
mod text_io;

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use dotrs::System::{Console, Environment};

use crate::cli::{Command, ConvertCommand, GetCommand, NormalizeCommand, SetCommand};
use crate::domain::{
    DataFormat, DetectedEol, DocEolPolicy, DotPath, ExitCode, FormatDefaults, GetOutFormat,
    InputSource, NormalizeTargetFormat, NullPolicy, OutEncodingSpec, OutputTarget, SampleQuota,
    TextSampleError, ValueEolPolicy,
};
use crate::model::{DataNode, parse_typed_value};

fn parse_to_node(
    text: &str,
    format: DataFormat,
    path_hint: Option<&str>,
    toml_v11: bool,
    unflatten: bool,
) -> Result<DataNode, TextSampleError> {
    let node = match format {
        DataFormat::Toml => codec_struct::parse_toml_to_node(text, toml_v11)?,
        DataFormat::Yaml => codec_struct::parse_yaml_to_node(text)?,
        DataFormat::Json => codec_struct::parse_json_to_node(text)?,
        DataFormat::Ndjson => codec_struct::parse_ndjson_to_node(text)?,
        DataFormat::Xml => codec_tabular::parse_xml_to_node(text)?,
        DataFormat::Csv => codec_tabular::parse_csv_to_node(text, unflatten)?,
        DataFormat::KeyValue => codec_tabular::parse_kv_to_node(text, path_hint)?,
    };
    node.validate_depth(SampleQuota::MAX_NESTING_DEPTH)?;
    Ok(node)
}

fn emit_from_node(
    node: &DataNode,
    format: DataFormat,
    null_policy: NullPolicy,
    xml_root: &str,
    root_key: &str,
    compact: bool,
    eol_policy: DocEolPolicy,
    detected: DetectedEol,
) -> Result<String, TextSampleError> {
    match format {
        DataFormat::Toml => {
            codec_struct::emit_node_to_toml(node, null_policy, root_key, eol_policy, detected)
        }
        DataFormat::Yaml => codec_struct::emit_node_to_yaml(node, eol_policy, detected),
        DataFormat::Json => codec_struct::emit_node_to_json(node, compact, eol_policy, detected),
        DataFormat::Ndjson => codec_struct::emit_node_to_ndjson(node, eol_policy, detected),
        DataFormat::Xml => codec_tabular::emit_node_to_xml(
            node,
            xml_root,
            compact,
            null_policy,
            eol_policy,
            detected,
        ),
        DataFormat::Csv => codec_tabular::emit_node_to_csv(node, eol_policy, detected),
        DataFormat::KeyValue => Ok(codec_tabular::emit_node_to_kv(node, eol_policy, detected)),
    }
}

fn resolve_output_format(
    output: &OutputTarget,
    explicit: Option<DataFormat>,
) -> Result<DataFormat, TextSampleError> {
    if let Some(fmt) = explicit {
        return Ok(fmt);
    }
    match output.path_hint() {
        Some(path) => DataFormat::from_path_extension(path).ok_or_else(|| {
            TextSampleError::UnsupportedFormat(format!(
                "出力拡張子から形式を判別できません (--to を指定してください): {path}"
            ))
        }),
        None => Err(TextSampleError::InvalidArgument(String::from(
            "標準出力へ変換する場合は --to の明示指定が必須です",
        ))),
    }
}

fn resolve_normalize_format(
    source: &InputSource,
    explicit: Option<NormalizeTargetFormat>,
) -> Result<NormalizeTargetFormat, TextSampleError> {
    if let Some(fmt) = explicit {
        return Ok(fmt);
    }
    match source {
        InputSource::Stdin => Err(TextSampleError::FormatRequiredForStdin),
        InputSource::File(path) => {
            NormalizeTargetFormat::from_path_extension(path).ok_or_else(|| {
                TextSampleError::UnsupportedFormat(format!(
                    "拡張子から形式を判別できません (--format を指定してください): {path}"
                ))
            })
        }
    }
}

fn execute_convert(cmd: &ConvertCommand) -> Result<i32, TextSampleError> {
    let from = query::resolve_input_format(&cmd.input, cmd.from)?;
    let to = resolve_output_format(&cmd.output, cmd.to)?;
    let raw = text_io::read_input_bytes(&cmd.input)?;
    let (text, in_enc) =
        text_io::decode_bytes(&raw, cmd.in_encoding, matches!(from, DataFormat::Xml))?;
    let detected = text_io::detect_structural_eol(&text, from).detected;

    let mut node = parse_to_node(
        &text,
        from,
        cmd.input.path_hint(),
        cmd.toml_v11,
        cmd.unflatten,
    )?;
    node.apply_value_eol_policy(cmd.value_eol);
    let mut rendered = emit_from_node(
        &node,
        to,
        cmd.null_policy,
        &cmd.xml_root,
        &cmd.root_key,
        cmd.compact,
        cmd.eol,
        detected,
    )?;
    let effective_enc = cmd.out_encoding.resolve(in_enc);
    if matches!(to, DataFormat::Xml) {
        rendered = text_io::rewrite_xml_decl_encoding(&rendered, effective_enc.xml_header_name());
    }
    text_io::encode_and_write(&rendered, in_enc, cmd.out_encoding, &cmd.output)?;
    Ok(ExitCode::SUCCESS)
}

fn execute_normalize(cmd: &NormalizeCommand) -> Result<i32, TextSampleError> {
    let target_fmt = resolve_normalize_format(&cmd.input, cmd.format)?;
    if matches!(target_fmt, NormalizeTargetFormat::PlainText)
        && !matches!(cmd.value_eol, ValueEolPolicy::Preserve)
    {
        return Err(TextSampleError::InvalidOptionCombination(String::from(
            "--format text では --value-eol を指定できません (--eol のみ使用してください)",
        )));
    }
    let raw = text_io::read_input_bytes(&cmd.input)?;
    let is_xml = matches!(
        target_fmt,
        NormalizeTargetFormat::Structured(DataFormat::Xml)
    );
    let (text, in_enc) = text_io::decode_bytes(&raw, cmd.in_encoding, is_xml)?;

    // 全軸無指定時は入力バイト列を完全無変換で維持
    if matches!(cmd.eol, DocEolPolicy::Preserve)
        && matches!(cmd.value_eol, ValueEolPolicy::Preserve)
        && matches!(cmd.out_encoding, OutEncodingSpec::Preserve)
    {
        match target_fmt {
            NormalizeTargetFormat::PlainText => {}
            NormalizeTargetFormat::Structured(fmt) => {
                let _ = normalize_structured(&text, fmt, cmd)?;
            }
        }
        text_io::write_output_bytes(&raw, &cmd.output)?;
        return Ok(ExitCode::SUCCESS);
    }

    let mut normalized = match target_fmt {
        NormalizeTargetFormat::PlainText => text_io::rewrite_plain_eol(&text, cmd.eol),
        NormalizeTargetFormat::Structured(fmt) => normalize_structured(&text, fmt, cmd)?,
    };
    if is_xml && !matches!(cmd.out_encoding, OutEncodingSpec::Preserve) {
        let effective = cmd.out_encoding.resolve(in_enc);
        normalized = text_io::rewrite_xml_decl_encoding(&normalized, effective.xml_header_name());
    }
    text_io::encode_and_write(&normalized, in_enc, cmd.out_encoding, &cmd.output)?;
    Ok(ExitCode::SUCCESS)
}

fn normalize_structured(
    text: &str,
    format: DataFormat,
    cmd: &NormalizeCommand,
) -> Result<String, TextSampleError> {
    match format {
        DataFormat::Toml => {
            codec_struct::normalize_toml(text, cmd.toml_v11, cmd.eol, cmd.value_eol)
        }
        DataFormat::Yaml => codec_struct::normalize_yaml(text, cmd.eol, cmd.value_eol),
        DataFormat::Json | DataFormat::Ndjson => {
            codec_struct::normalize_json_family(text, format, cmd.eol, cmd.value_eol)
        }
        DataFormat::Xml => codec_tabular::normalize_xml(text, cmd.eol, cmd.value_eol),
        DataFormat::Csv => codec_tabular::normalize_csv(text, cmd.eol, cmd.value_eol),
        DataFormat::KeyValue => {
            codec_tabular::normalize_kv(text, cmd.input.path_hint(), cmd.eol, cmd.value_eol)
        }
    }
}

fn execute_get(cmd: &GetCommand) -> Result<i32, TextSampleError> {
    let format = query::resolve_input_format(&cmd.input, cmd.format)?;
    let raw = text_io::read_input_bytes(&cmd.input)?;
    let (text, _) =
        text_io::decode_bytes(&raw, cmd.in_encoding, matches!(format, DataFormat::Xml))?;
    let node = parse_to_node(&text, format, cmd.input.path_hint(), cmd.toml_v11, false)?;

    let found = node.get_by_path(&cmd.key).or_else(|| {
        if matches!(format, DataFormat::Xml) {
            let tail = cmd.key.tail()?;
            if let DataNode::Map(entries) = &node
                && entries.len() == 1
                && let Some((_, inner)) = entries.first()
            {
                return inner.get_by_path(&tail);
            }
        }
        None
    });

    let Some(target) = found else {
        return Err(TextSampleError::KeyNotFound(format!(
            "指定されたパスが存在しません: {}",
            cmd.key.to_kv_key()
        )));
    };

    let output = match cmd.out_format {
        GetOutFormat::Raw => match target.to_raw_scalar_string() {
            Some(s) => format!("{s}\n"),
            None => {
                codec_struct::emit_node_to_json(target, false, DocEolPolicy::Lf, DetectedEol::Lf)?
            }
        },
        GetOutFormat::Json => {
            codec_struct::emit_node_to_json(target, false, DocEolPolicy::Lf, DetectedEol::Lf)?
        }
        GetOutFormat::Toml => codec_struct::emit_node_to_toml(
            target,
            NullPolicy::Skip,
            FormatDefaults::DEFAULT_ROOT_KEY,
            DocEolPolicy::Lf,
            DetectedEol::Lf,
        )?,
        GetOutFormat::Yaml => {
            codec_struct::emit_node_to_yaml(target, DocEolPolicy::Lf, DetectedEol::Lf)?
        }
    };
    text_io::write_output_bytes(output.as_bytes(), &OutputTarget::Stdout)?;
    Ok(ExitCode::SUCCESS)
}

fn execute_set(cmd: &SetCommand) -> Result<i32, TextSampleError> {
    let format = query::resolve_input_format(&cmd.input, cmd.format)?;
    let raw = text_io::read_input_bytes(&cmd.input)?;
    let is_xml = matches!(format, DataFormat::Xml);
    let (text, in_enc) = text_io::decode_bytes(&raw, cmd.in_encoding, is_xml)?;
    let detected = text_io::detect_structural_eol(&text, format).detected;

    let mut typed_val = parse_typed_value(&cmd.value, cmd.value_type)?;
    typed_val.apply_value_eol_policy(cmd.value_eol);

    let mut rendered = match format {
        DataFormat::Toml => codec_struct::set_toml_lossless(
            &text,
            &cmd.key,
            &typed_val,
            cmd.toml_v11,
            cmd.eol,
            cmd.value_eol,
        )?,
        DataFormat::Yaml => {
            codec_struct::set_yaml_lossless(&text, &cmd.key, &typed_val, cmd.eol, cmd.value_eol)?
        }
        DataFormat::KeyValue => codec_tabular::set_kv_lossless(
            &text,
            cmd.input.path_hint(),
            &cmd.key,
            &typed_val,
            cmd.eol,
            cmd.value_eol,
        )?,
        other => {
            let mut node = parse_to_node(&text, other, cmd.input.path_hint(), cmd.toml_v11, false)?;
            set_node_for_format(&mut node, other, &cmd.key, typed_val)?;
            node.apply_value_eol_policy(cmd.value_eol);
            emit_from_node(
                &node,
                other,
                NullPolicy::Skip,
                FormatDefaults::DEFAULT_XML_ROOT,
                FormatDefaults::DEFAULT_ROOT_KEY,
                false,
                cmd.eol,
                detected,
            )?
        }
    };
    if is_xml && !matches!(cmd.out_encoding, OutEncodingSpec::Preserve) {
        let effective = cmd.out_encoding.resolve(in_enc);
        rendered = text_io::rewrite_xml_decl_encoding(&rendered, effective.xml_header_name());
    }
    text_io::encode_and_write(&rendered, in_enc, cmd.out_encoding, &cmd.output)?;
    Ok(ExitCode::SUCCESS)
}

fn set_node_for_format(
    node: &mut DataNode,
    format: DataFormat,
    key: &DotPath,
    value: DataNode,
) -> Result<(), TextSampleError> {
    if matches!(format, DataFormat::Xml) {
        if let DataNode::Map(entries) = node
            && entries.len() == 1
            && let Some((root_k, _)) = entries.first()
            && let Some(first_seg) = key.segments().first()
            && root_k != &first_seg.as_key_string()
            && let Some((_, inner)) = entries.first_mut()
        {
            return inner.set_by_path(key, value);
        }
    }
    node.set_by_path(key, value)
}

fn dispatch() -> Result<i32, TextSampleError> {
    let args: Vec<String> = Environment::args().into_iter().skip(1).collect();
    match cli::parse_args(&args)? {
        Command::Help => {
            Console::write(cli::help_text());
            Ok(ExitCode::SUCCESS)
        }
        Command::Convert(cmd) => execute_convert(&cmd),
        Command::Normalize(cmd) => execute_normalize(&cmd),
        Command::Get(cmd) => execute_get(&cmd),
        Command::Set(cmd) => execute_set(&cmd),
        Command::XPath(cmd) => query::execute_xpath(&cmd),
        Command::Regex(cmd) => query::execute_regex(&cmd),
        Command::Validate(cmd) => query::execute_validate(&cmd),
    }
}

fn app_main() -> i32 {
    match dispatch() {
        Ok(ExitCode::NO_MATCH) => {
            Console::write_error_line("一致する要素またはパターンが見つかりませんでした");
            ExitCode::NO_MATCH
        }
        Ok(code) => code,
        Err(err) => {
            Console::write_error_line(&format!("ERROR: {err}"));
            ExitCode::ERROR
        }
    }
}

dotrs::entry!(app_main);
