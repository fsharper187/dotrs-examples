use alloc::format;
use alloc::string::String;
use dotrs::System::Text::RegularExpressions::RegexOptions;

use crate::domain::{
    DataFormat, DocEolPolicy, DotPath, FormatDefaults, GetOutFormat, InEncodingSpec, InputSource,
    NormalizeTargetFormat, NullPolicy, OutEncodingSpec, OutputTarget, RegexOutFormat,
    TextSampleError, ValueEolPolicy, ValueTypeHint, XPathMode,
};
use crate::query::{RegexCommand, ValidateCommand, XPathCommand};

/// 解析済みサブコマンド
pub enum Command {
    Help,
    Convert(ConvertCommand),
    Normalize(NormalizeCommand),
    Get(GetCommand),
    Set(SetCommand),
    XPath(XPathCommand),
    Regex(RegexCommand),
    Validate(ValidateCommand),
}

pub struct ConvertCommand {
    pub input: InputSource,
    pub output: OutputTarget,
    pub from: Option<DataFormat>,
    pub to: Option<DataFormat>,
    pub in_encoding: InEncodingSpec,
    pub out_encoding: OutEncodingSpec,
    pub eol: DocEolPolicy,
    pub value_eol: ValueEolPolicy,
    pub null_policy: NullPolicy,
    pub xml_root: String,
    pub root_key: String,
    pub compact: bool,
    pub toml_v11: bool,
    pub unflatten: bool,
}

pub struct NormalizeCommand {
    pub input: InputSource,
    pub output: OutputTarget,
    pub format: Option<NormalizeTargetFormat>,
    pub in_encoding: InEncodingSpec,
    pub out_encoding: OutEncodingSpec,
    pub eol: DocEolPolicy,
    pub value_eol: ValueEolPolicy,
    pub toml_v11: bool,
}

pub struct GetCommand {
    pub input: InputSource,
    pub key: DotPath,
    pub format: Option<DataFormat>,
    pub out_format: GetOutFormat,
    pub in_encoding: InEncodingSpec,
    pub toml_v11: bool,
}

pub struct SetCommand {
    pub input: InputSource,
    pub output: OutputTarget,
    pub key: DotPath,
    pub value: String,
    pub value_type: ValueTypeHint,
    pub format: Option<DataFormat>,
    pub in_encoding: InEncodingSpec,
    pub out_encoding: OutEncodingSpec,
    pub eol: DocEolPolicy,
    pub value_eol: ValueEolPolicy,
    pub toml_v11: bool,
}

/// ヘルプテキストを返します。
pub const fn help_text() -> &'static str {
    "\
dotrs-text-sample - 6 形式相互変換・無損失設定編集・2 軸改行/文字コード制御・XPath・Regex CLI

原則: 無指定時は変換なし (--eol preserve / --value-eol preserve / --out-encoding preserve)

使用方法:
  dotrs-text-sample <SUBCOMMAND> [OPTIONS]

サブコマンド:
  convert    全 6 形式 (TOML/YAML/JSON・NDJSON/XML/CSV/KeyValue) の相互変換
  normalize  同一形式のまま構造改行・値改行・文字コードを安全に統一 (text 形式対応)
  get        ドットパスによる設定値・部分木の抽出
  set        ドットパスによる設定値の更新/追加 (TOML/YAML/KV はコメント保持の無損失編集)
  xpath      XML に対する XPath サブセット抽出 (日本語自動判別・XXE 遮断)
  regex      線形時間 PikeVM 正規表現による構造化抽出およびテンプレート置換
  validate   構文妥当性・クォータ準拠・文字コード・改行種別の診断出力

共通オプション:
  --in <FILE>                     入力ファイル (省略または - で標準入力)
  --out <FILE>                    出力ファイル (省略または - で標準出力)
  --in-place                      元ファイルを安全に上書き保存 (normalize / set)
  --in-encoding <auto|ENC>        入力文字コード (既定: auto)
  --out-encoding <preserve|ENC>   出力文字コード (既定: preserve = 無指定時は維持)
  --eol <preserve|lf|crlf>        構造改行 (既定: preserve = 無指定時は変換なし)
  --value-eol <preserve|lf|crlf>  値内部改行 (既定: preserve = 無指定時は変換なし)
  -h, --help                      このヘルプを表示して終了コード 0 で終了

終了コード:
  0  正常完了
  1  引数エラー・構文エラー・クォータ超過・キー不在・I/O エラー
  2  xpath / regex 抽出で一致 0 件 (--allow-empty 未指定時)

実行例:
  dotrs-text-sample convert --in app.toml --out app.yaml
  dotrs-text-sample convert --in data.csv --in-encoding sjis --out data.json --out-encoding utf-8
  dotrs-text-sample normalize --in data.csv --eol lf --in-place
  dotrs-text-sample get --in app.toml --key server.port
  dotrs-text-sample set --in app.toml --in-place --key server.port --value 9090 --type int
  dotrs-text-sample xpath --in config.xml --expr \"//service[@enabled='true']/endpoint\"
  dotrs-text-sample regex --in access.log --pattern \"(INFO|ERROR)\\s+(.+)\" --out-format json
  dotrs-text-sample validate --in app.toml
"
}

/// CLI 引数スライス（プログラム名を除く）を解析します。
pub fn parse_args(args: &[String]) -> Result<Command, TextSampleError> {
    let Some((first, rest)) = args.split_first() else {
        return Err(TextSampleError::InvalidArgument(String::from(
            "サブコマンドを指定してください (--help で一覧を表示)",
        )));
    };
    match first.as_str() {
        "-h" | "--help" | "help" => Ok(Command::Help),
        "convert" => parse_convert(rest),
        "normalize" => parse_normalize(rest),
        "get" => parse_get(rest),
        "set" => parse_set(rest),
        "xpath" => parse_xpath(rest),
        "regex" => parse_regex(rest),
        "validate" => parse_validate(rest),
        other => Err(TextSampleError::InvalidArgument(format!(
            "未知のサブコマンドです: {other}"
        ))),
    }
}

fn next_value<'a>(
    iter: &mut core::slice::Iter<'a, String>,
    flag: &str,
) -> Result<&'a str, TextSampleError> {
    iter.next().map(String::as_str).ok_or_else(|| {
        TextSampleError::InvalidArgument(format!("{flag} には引数値の指定が必要です"))
    })
}

fn parse_input_source(val: &str) -> InputSource {
    if val == "-" {
        InputSource::Stdin
    } else {
        InputSource::File(String::from(val))
    }
}

fn resolve_output_target(
    input: &InputSource,
    out_opt: Option<String>,
    in_place: bool,
) -> Result<OutputTarget, TextSampleError> {
    if in_place && out_opt.is_some() {
        return Err(TextSampleError::InvalidOptionCombination(String::from(
            "--in-place と --out は同時に指定できません",
        )));
    }
    if in_place {
        return match input {
            InputSource::File(path) => Ok(OutputTarget::InPlace(path.clone())),
            InputSource::Stdin => Err(TextSampleError::InvalidOptionCombination(String::from(
                "標準入力に対して --in-place は使用できません",
            ))),
        };
    }
    match out_opt {
        Some(path) if path != "-" => Ok(OutputTarget::File(path)),
        _ => Ok(OutputTarget::Stdout),
    }
}

fn parse_convert(args: &[String]) -> Result<Command, TextSampleError> {
    let mut input = InputSource::Stdin;
    let mut out_opt: Option<String> = None;
    let mut from: Option<DataFormat> = None;
    let mut to: Option<DataFormat> = None;
    let mut in_encoding = InEncodingSpec::Auto;
    let mut out_encoding = OutEncodingSpec::Preserve;
    let mut eol = DocEolPolicy::Preserve;
    let mut value_eol = ValueEolPolicy::Preserve;
    let mut null_policy = NullPolicy::Skip;
    let mut xml_root = String::from(FormatDefaults::DEFAULT_XML_ROOT);
    let mut root_key = String::from(FormatDefaults::DEFAULT_ROOT_KEY);
    let mut compact = false;
    let mut toml_v11 = false;
    let mut unflatten = false;

    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "-h" | "--help" => return Ok(Command::Help),
            "--in" => input = parse_input_source(next_value(&mut iter, "--in")?),
            "--out" => out_opt = Some(String::from(next_value(&mut iter, "--out")?)),
            "--from" => from = DataFormat::parse_label(next_value(&mut iter, "--from")?)?,
            "--to" => to = DataFormat::parse_label(next_value(&mut iter, "--to")?)?,
            "--in-encoding" => {
                in_encoding = InEncodingSpec::parse_label(next_value(&mut iter, "--in-encoding")?)?;
            }
            "--out-encoding" => {
                out_encoding =
                    OutEncodingSpec::parse_label(next_value(&mut iter, "--out-encoding")?)?;
            }
            "--eol" => eol = DocEolPolicy::parse_label(next_value(&mut iter, "--eol")?)?,
            "--value-eol" => {
                value_eol = ValueEolPolicy::parse_label(next_value(&mut iter, "--value-eol")?)?;
            }
            "--null-policy" => {
                null_policy = NullPolicy::parse_label(next_value(&mut iter, "--null-policy")?)?;
            }
            "--xml-root" => xml_root = String::from(next_value(&mut iter, "--xml-root")?),
            "--root-key" => root_key = String::from(next_value(&mut iter, "--root-key")?),
            "--compact" => compact = true,
            "--toml-v11" => toml_v11 = true,
            "--unflatten" => unflatten = true,
            other => {
                return Err(TextSampleError::InvalidArgument(format!(
                    "convert の未知オプションです: {other}"
                )));
            }
        }
    }
    let output = resolve_output_target(&input, out_opt, false)?;
    Ok(Command::Convert(ConvertCommand {
        input,
        output,
        from,
        to,
        in_encoding,
        out_encoding,
        eol,
        value_eol,
        null_policy,
        xml_root,
        root_key,
        compact,
        toml_v11,
        unflatten,
    }))
}

fn parse_normalize(args: &[String]) -> Result<Command, TextSampleError> {
    let mut input = InputSource::Stdin;
    let mut out_opt: Option<String> = None;
    let mut in_place = false;
    let mut format: Option<NormalizeTargetFormat> = None;
    let mut in_encoding = InEncodingSpec::Auto;
    let mut out_encoding = OutEncodingSpec::Preserve;
    let mut eol = DocEolPolicy::Preserve;
    let mut value_eol = ValueEolPolicy::Preserve;
    let mut toml_v11 = false;

    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "-h" | "--help" => return Ok(Command::Help),
            "--in" => input = parse_input_source(next_value(&mut iter, "--in")?),
            "--out" => out_opt = Some(String::from(next_value(&mut iter, "--out")?)),
            "--in-place" => in_place = true,
            "--format" => {
                format = NormalizeTargetFormat::parse_label(next_value(&mut iter, "--format")?)?;
            }
            "--in-encoding" => {
                in_encoding = InEncodingSpec::parse_label(next_value(&mut iter, "--in-encoding")?)?;
            }
            "--out-encoding" => {
                out_encoding =
                    OutEncodingSpec::parse_label(next_value(&mut iter, "--out-encoding")?)?;
            }
            "--eol" => eol = DocEolPolicy::parse_label(next_value(&mut iter, "--eol")?)?,
            "--value-eol" => {
                value_eol = ValueEolPolicy::parse_label(next_value(&mut iter, "--value-eol")?)?;
            }
            "--toml-v11" => toml_v11 = true,
            other => {
                return Err(TextSampleError::InvalidArgument(format!(
                    "normalize の未知オプションです: {other}"
                )));
            }
        }
    }
    let output = resolve_output_target(&input, out_opt, in_place)?;
    Ok(Command::Normalize(NormalizeCommand {
        input,
        output,
        format,
        in_encoding,
        out_encoding,
        eol,
        value_eol,
        toml_v11,
    }))
}

fn parse_get(args: &[String]) -> Result<Command, TextSampleError> {
    let mut input = InputSource::Stdin;
    let mut key_opt: Option<String> = None;
    let mut format: Option<DataFormat> = None;
    let mut out_format = GetOutFormat::Raw;
    let mut in_encoding = InEncodingSpec::Auto;
    let mut toml_v11 = false;

    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "-h" | "--help" => return Ok(Command::Help),
            "--in" => input = parse_input_source(next_value(&mut iter, "--in")?),
            "--key" => key_opt = Some(String::from(next_value(&mut iter, "--key")?)),
            "--format" => format = DataFormat::parse_label(next_value(&mut iter, "--format")?)?,
            "--out-format" => {
                out_format = GetOutFormat::parse_label(next_value(&mut iter, "--out-format")?)?;
            }
            "--in-encoding" => {
                in_encoding = InEncodingSpec::parse_label(next_value(&mut iter, "--in-encoding")?)?;
            }
            "--toml-v11" => toml_v11 = true,
            other => {
                return Err(TextSampleError::InvalidArgument(format!(
                    "get の未知オプションです: {other}"
                )));
            }
        }
    }
    let key_raw = key_opt.ok_or_else(|| {
        TextSampleError::InvalidArgument(String::from("get には --key の指定が必須です"))
    })?;
    let key = DotPath::parse(&key_raw)?;
    Ok(Command::Get(GetCommand {
        input,
        key,
        format,
        out_format,
        in_encoding,
        toml_v11,
    }))
}

fn parse_set(args: &[String]) -> Result<Command, TextSampleError> {
    let mut input = InputSource::Stdin;
    let mut out_opt: Option<String> = None;
    let mut in_place = false;
    let mut key_opt: Option<String> = None;
    let mut value_opt: Option<String> = None;
    let mut value_type = ValueTypeHint::Auto;
    let mut format: Option<DataFormat> = None;
    let mut in_encoding = InEncodingSpec::Auto;
    let mut out_encoding = OutEncodingSpec::Preserve;
    let mut eol = DocEolPolicy::Preserve;
    let mut value_eol = ValueEolPolicy::Preserve;
    let mut toml_v11 = false;

    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "-h" | "--help" => return Ok(Command::Help),
            "--in" => input = parse_input_source(next_value(&mut iter, "--in")?),
            "--out" => out_opt = Some(String::from(next_value(&mut iter, "--out")?)),
            "--in-place" => in_place = true,
            "--key" => key_opt = Some(String::from(next_value(&mut iter, "--key")?)),
            "--value" => value_opt = Some(String::from(next_value(&mut iter, "--value")?)),
            "--type" => {
                value_type = ValueTypeHint::parse_label(next_value(&mut iter, "--type")?)?;
            }
            "--format" => format = DataFormat::parse_label(next_value(&mut iter, "--format")?)?,
            "--in-encoding" => {
                in_encoding = InEncodingSpec::parse_label(next_value(&mut iter, "--in-encoding")?)?;
            }
            "--out-encoding" => {
                out_encoding =
                    OutEncodingSpec::parse_label(next_value(&mut iter, "--out-encoding")?)?;
            }
            "--eol" => eol = DocEolPolicy::parse_label(next_value(&mut iter, "--eol")?)?,
            "--value-eol" => {
                value_eol = ValueEolPolicy::parse_label(next_value(&mut iter, "--value-eol")?)?;
            }
            "--toml-v11" => toml_v11 = true,
            other => {
                return Err(TextSampleError::InvalidArgument(format!(
                    "set の未知オプションです: {other}"
                )));
            }
        }
    }
    let output = resolve_output_target(&input, out_opt, in_place)?;
    let key_raw = key_opt.ok_or_else(|| {
        TextSampleError::InvalidArgument(String::from("set には --key の指定が必須です"))
    })?;
    let value = value_opt.ok_or_else(|| {
        TextSampleError::InvalidArgument(String::from("set には --value の指定が必須です"))
    })?;
    let key = DotPath::parse(&key_raw)?;
    Ok(Command::Set(SetCommand {
        input,
        output,
        key,
        value,
        value_type,
        format,
        in_encoding,
        out_encoding,
        eol,
        value_eol,
        toml_v11,
    }))
}

fn parse_xpath(args: &[String]) -> Result<Command, TextSampleError> {
    let mut input = InputSource::Stdin;
    let mut expr_opt: Option<String> = None;
    let mut mode = XPathMode::Values;
    let mut in_encoding = InEncodingSpec::Auto;
    let mut allow_empty = false;

    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "-h" | "--help" => return Ok(Command::Help),
            "--in" => input = parse_input_source(next_value(&mut iter, "--in")?),
            "--expr" => expr_opt = Some(String::from(next_value(&mut iter, "--expr")?)),
            "--mode" => mode = XPathMode::parse_label(next_value(&mut iter, "--mode")?)?,
            "--in-encoding" => {
                in_encoding = InEncodingSpec::parse_label(next_value(&mut iter, "--in-encoding")?)?;
            }
            "--allow-empty" => allow_empty = true,
            other => {
                return Err(TextSampleError::InvalidArgument(format!(
                    "xpath の未知オプションです: {other}"
                )));
            }
        }
    }
    let expr = expr_opt.ok_or_else(|| {
        TextSampleError::InvalidArgument(String::from("xpath には --expr の指定が必須です"))
    })?;
    Ok(Command::XPath(XPathCommand {
        input,
        expr,
        mode,
        in_encoding,
        allow_empty,
    }))
}

fn parse_regex(args: &[String]) -> Result<Command, TextSampleError> {
    let mut input = InputSource::Stdin;
    let mut out_opt: Option<String> = None;
    let mut pattern_opt: Option<String> = None;
    let mut replace: Option<String> = None;
    let mut out_format = RegexOutFormat::Text;
    let mut options = RegexOptions::NONE;
    let mut in_encoding = InEncodingSpec::Auto;
    let mut out_encoding = OutEncodingSpec::Preserve;
    let mut eol = DocEolPolicy::Preserve;
    let mut allow_empty = false;

    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "-h" | "--help" => return Ok(Command::Help),
            "--in" => input = parse_input_source(next_value(&mut iter, "--in")?),
            "--out" => out_opt = Some(String::from(next_value(&mut iter, "--out")?)),
            "--pattern" => pattern_opt = Some(String::from(next_value(&mut iter, "--pattern")?)),
            "--replace" => replace = Some(String::from(next_value(&mut iter, "--replace")?)),
            "--out-format" => {
                out_format = RegexOutFormat::parse_label(next_value(&mut iter, "--out-format")?)?;
            }
            "-i" | "--ignore-case" => options |= RegexOptions::IGNORE_CASE,
            "-m" | "--multiline" => options |= RegexOptions::MULTILINE,
            "-s" | "--dotall" => options |= RegexOptions::SINGLELINE,
            "--in-encoding" => {
                in_encoding = InEncodingSpec::parse_label(next_value(&mut iter, "--in-encoding")?)?;
            }
            "--out-encoding" => {
                out_encoding =
                    OutEncodingSpec::parse_label(next_value(&mut iter, "--out-encoding")?)?;
            }
            "--eol" => eol = DocEolPolicy::parse_label(next_value(&mut iter, "--eol")?)?,
            "--allow-empty" => allow_empty = true,
            other => {
                return Err(TextSampleError::InvalidArgument(format!(
                    "regex の未知オプションです: {other}"
                )));
            }
        }
    }
    let output = resolve_output_target(&input, out_opt, false)?;
    let pattern = pattern_opt.ok_or_else(|| {
        TextSampleError::InvalidArgument(String::from("regex には --pattern の指定が必須です"))
    })?;
    Ok(Command::Regex(RegexCommand {
        input,
        output,
        pattern,
        replace,
        out_format,
        options,
        in_encoding,
        out_encoding,
        eol,
        allow_empty,
    }))
}

fn parse_validate(args: &[String]) -> Result<Command, TextSampleError> {
    let mut input = InputSource::Stdin;
    let mut format: Option<DataFormat> = None;
    let mut in_encoding = InEncodingSpec::Auto;
    let mut toml_v11 = false;

    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "-h" | "--help" => return Ok(Command::Help),
            "--in" => input = parse_input_source(next_value(&mut iter, "--in")?),
            "--format" => format = DataFormat::parse_label(next_value(&mut iter, "--format")?)?,
            "--in-encoding" => {
                in_encoding = InEncodingSpec::parse_label(next_value(&mut iter, "--in-encoding")?)?;
            }
            "--toml-v11" => toml_v11 = true,
            other => {
                return Err(TextSampleError::InvalidArgument(format!(
                    "validate の未知オプションです: {other}"
                )));
            }
        }
    }
    Ok(Command::Validate(ValidateCommand {
        input,
        format,
        in_encoding,
        toml_v11,
    }))
}
