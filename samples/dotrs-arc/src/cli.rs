use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use dotrs::System::Environment;
use dotrs::System::IO::IoError;
use dotrs_compression::System::IO::Compression::{
    CompressionError, FilenameEncoding, UnicodeNameNormalization, ZipCompressionMethod,
};

use crate::format::ArchiveFormat;

pub const APP_VERSION: &str = "dotrs-arc 0.1.0";

/// `dotrs-arc` の統一エラー型（終了コード `1` = 実行時、`2` = CLI 引数）
pub enum ArcError {
    Cli(String),
    Runtime(String),
}

impl ArcError {
    pub fn cli(msg: impl Into<String>) -> Self {
        Self::Cli(msg.into())
    }

    pub fn runtime(msg: impl Into<String>) -> Self {
        Self::Runtime(msg.into())
    }

    pub const fn exit_code(&self) -> i32 {
        match self {
            Self::Cli(_) => 2,
            Self::Runtime(_) => 1,
        }
    }

    pub fn message(&self) -> &str {
        match self {
            Self::Cli(s) | Self::Runtime(s) => s.as_str(),
        }
    }
}

impl From<CompressionError> for ArcError {
    fn from(err: CompressionError) -> Self {
        Self::Runtime(format!("{err}"))
    }
}

impl From<IoError> for ArcError {
    fn from(err: IoError) -> Self {
        Self::Runtime(format!("{err}"))
    }
}

/// ログ出力レベルフラグ
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Verbosity {
    Quiet,
    Normal,
    Verbose,
}

/// `pack` サブコマンド設定
pub struct PackOptions {
    pub archive: String,
    pub inputs: Vec<String>,
    pub format: Option<ArchiveFormat>,
    pub level: Option<i32>,
    pub method: Option<ZipCompressionMethod>,
    pub legacy_jp: bool,
    pub dict: Option<String>,
    pub force: bool,
    pub verbosity: Verbosity,
}

/// `unpack` サブコマンド設定
pub struct UnpackOptions {
    pub archive: String,
    pub out_dest: Option<String>,
    pub format: Option<ArchiveFormat>,
    pub nfd: UnicodeNameNormalization,
    pub encoding: FilenameEncoding,
    pub dict: Option<String>,
    pub max_size: Option<u64>,
    pub max_files: Option<usize>,
    pub max_ratio: Option<u32>,
    pub force: bool,
    pub verbosity: Verbosity,
}

/// `list` / `verify` サブコマンド設定
pub struct InspectOptions {
    pub archive: String,
    pub format: Option<ArchiveFormat>,
    pub nfd: UnicodeNameNormalization,
    pub encoding: FilenameEncoding,
    pub dict: Option<String>,
    pub verbosity: Verbosity,
}

/// `dict-train` サブコマンド設定
pub struct DictTrainOptions {
    pub out_dict: String,
    pub samples: Vec<String>,
    pub max_dict_size: usize,
    pub force: bool,
    pub verbosity: Verbosity,
}

/// 解析済みコマンド
pub enum Command {
    Help,
    Version,
    Pack(PackOptions),
    Unpack(UnpackOptions),
    List(InspectOptions),
    Verify(InspectOptions),
    DictTrain(DictTrainOptions),
}

pub const fn version_text() -> &'static str {
    APP_VERSION
}

pub const fn help_text() -> &'static str {
    "dotrs-arc - dotrs 自己完結型コマンドライン統合圧縮・解凍ツール\n\n\
使い方:\n\
  dotrs-arc pack [オプション] <ARCHIVE> <INPUTS...>      (別名: c)\n\
  dotrs-arc unpack [オプション] <ARCHIVE> [-o <DEST>]    (別名: x)\n\
  dotrs-arc list [オプション] <ARCHIVE>                  (別名: l)\n\
  dotrs-arc verify [オプション] <ARCHIVE>                (別名: t)\n\
  dotrs-arc dict-train [オプション] -o <DICT> <SAMPLES...>\n\
  dotrs-arc help | -h | --help\n\
  dotrs-arc version | -V | --version\n\n\
対応形式:\n\
  zip, tar, tar.gz (tgz), tar.zst (tzst), gz, zst\n\n\
主なオプション:\n\
  --format <FMT>        アーカイブ形式を明示指定（拡張子より優先）\n\
  -l, --level <N>       圧縮レベル（Deflate/GZip: 0..=9, Zstd: 1..=22）\n\
  -m, --method <M>      ZIP 圧縮方式（deflate | stored | zstd）\n\
  --legacy-jp           ZIP 作成時に CP932 + 0x7075 UTF-8 併記を有効化\n\
  -D, --dict <FILE>     Zstandard 辞書ファイルを適用\n\
  -o, --out <DEST>      展開先（unpack）または出力辞書ファイル（dict-train）\n\
  --nfd <MODE>          結合濁点正規化（auto | compose | preserve、既定: auto）\n\
  --encoding <ENC>      ファイル名文字コード（auto | utf8 | cp932 | euc-jp | cp437）\n\
  --max-size <BYTES>    最大展開バイト数上限\n\
  --max-files <COUNT>   最大展開エントリ数上限\n\
  --max-ratio <RATIO>   最大圧縮率上限\n\
  --max-dict-size <N>   辞書最大バイト数（既定: 32768、最小: 256）\n\
  -f, --force           既存ファイルの上書きを許可\n\
  -v, --verbose         詳細情報を出力\n\
  -q, --quiet           通常出力を抑制\n\n\
使用例:\n\
  dotrs-arc pack backup.tar.zst -l 19 docs/ notes.txt\n\
  dotrs-arc pack archive.zip -m zstd -l 6 --legacy-jp data/\n\
  dotrs-arc list archive.zip --nfd compose\n\
  dotrs-arc verify backup.tar.zst\n\
  dotrs-arc unpack backup.tar.zst -o extracted/ --max-size 10485760\n\
  dotrs-arc dict-train -o sample.dict --max-dict-size 16384 corpus/\n\n\
終了コード:\n\
  0: 正常完了  1: 実行時エラー（I/O・破損・検証失敗・遮断）  2: 引数エラー\n"
}

fn take_opt_value<'a>(
    args: &'a [String],
    idx: &mut usize,
    inline: Option<&'a str>,
    flag_name: &str,
) -> Result<&'a str, ArcError> {
    if let Some(v) = inline {
        if v.is_empty() {
            return Err(ArcError::cli(format!(
                "{flag_name} に空文字列は指定できません"
            )));
        }
        return Ok(v);
    }
    *idx = idx.saturating_add(1);
    let val = args
        .get(*idx)
        .ok_or_else(|| ArcError::cli(format!("{flag_name} の後に値が必要です")))?;
    if val.is_empty() {
        return Err(ArcError::cli(format!(
            "{flag_name} に空文字列は指定できません"
        )));
    }
    Ok(val.as_str())
}

fn split_flag_value<'a>(
    arg: &'a str,
    long: &str,
    short: Option<&str>,
) -> Option<(&'static str, Option<&'a str>)> {
    if arg == long {
        return Some(("long", None));
    }
    if let Some(rest) = arg.strip_prefix(long)
        && let Some(val) = rest.strip_prefix('=')
    {
        return Some(("long", Some(val)));
    }
    if let Some(s) = short {
        if arg == s {
            return Some(("short", None));
        }
        if let Some(rest) = arg.strip_prefix(s)
            && let Some(val) = rest.strip_prefix('=')
        {
            return Some(("short", Some(val)));
        }
    }
    None
}

fn parse_format_val(raw: &str) -> Result<ArchiveFormat, ArcError> {
    ArchiveFormat::parse_option(raw).ok_or_else(|| {
        ArcError::cli(format!(
            "非対応の形式指定です: {raw}（zip|tar|tar.gz|tgz|tar.zst|tzst|gz|zst）"
        ))
    })
}

fn parse_method_val(raw: &str) -> Result<ZipCompressionMethod, ArcError> {
    if raw.eq_ignore_ascii_case("deflate") {
        Ok(ZipCompressionMethod::Deflate)
    } else if raw.eq_ignore_ascii_case("stored") || raw.eq_ignore_ascii_case("store") {
        Ok(ZipCompressionMethod::Stored)
    } else if raw.eq_ignore_ascii_case("zstd") || raw.eq_ignore_ascii_case("zstandard") {
        Ok(ZipCompressionMethod::Zstandard)
    } else {
        Err(ArcError::cli(format!(
            "非対応の ZIP 圧縮方式です: {raw}（deflate|stored|zstd）"
        )))
    }
}

fn parse_nfd_val(raw: &str) -> Result<UnicodeNameNormalization, ArcError> {
    if raw.eq_ignore_ascii_case("auto") {
        Ok(UnicodeNameNormalization::Auto)
    } else if raw.eq_ignore_ascii_case("compose") {
        Ok(UnicodeNameNormalization::ComposeVoicedMarks)
    } else if raw.eq_ignore_ascii_case("preserve") {
        Ok(UnicodeNameNormalization::Preserve)
    } else {
        Err(ArcError::cli(format!(
            "不正な --nfd 指定です: {raw}（auto|compose|preserve）"
        )))
    }
}

fn parse_encoding_val(raw: &str) -> Result<FilenameEncoding, ArcError> {
    if raw.eq_ignore_ascii_case("auto") {
        Ok(FilenameEncoding::Auto)
    } else if raw.eq_ignore_ascii_case("utf8") || raw.eq_ignore_ascii_case("utf-8") {
        Ok(FilenameEncoding::Utf8)
    } else if raw.eq_ignore_ascii_case("cp932")
        || raw.eq_ignore_ascii_case("shift_jis")
        || raw.eq_ignore_ascii_case("shift-jis")
        || raw.eq_ignore_ascii_case("sjis")
    {
        Ok(FilenameEncoding::ShiftJis)
    } else if raw.eq_ignore_ascii_case("euc-jp") || raw.eq_ignore_ascii_case("eucjp") {
        Ok(FilenameEncoding::EucJp)
    } else if raw.eq_ignore_ascii_case("cp437") {
        Ok(FilenameEncoding::Cp437)
    } else {
        Err(ArcError::cli(format!(
            "不正な --encoding 指定です: {raw}（auto|utf8|cp932|euc-jp|cp437）"
        )))
    }
}

fn parse_i32_val(raw: &str, name: &str) -> Result<i32, ArcError> {
    raw.parse::<i32>()
        .map_err(|_| ArcError::cli(format!("{name} には整数を指定してください: {raw}")))
}

fn parse_u64_val(raw: &str, name: &str) -> Result<u64, ArcError> {
    raw.parse::<u64>()
        .map_err(|_| ArcError::cli(format!("{name} には 0 以上の整数を指定してください: {raw}")))
}

fn parse_usize_val(raw: &str, name: &str) -> Result<usize, ArcError> {
    raw.parse::<usize>()
        .map_err(|_| ArcError::cli(format!("{name} には 0 以上の整数を指定してください: {raw}")))
}

fn parse_u32_val(raw: &str, name: &str) -> Result<u32, ArcError> {
    raw.parse::<u32>()
        .map_err(|_| ArcError::cli(format!("{name} には 0 以上の整数を指定してください: {raw}")))
}

fn parse_pack(args: &[String]) -> Result<Command, ArcError> {
    let mut format = None;
    let mut level = None;
    let mut method = None;
    let mut legacy_jp = false;
    let mut dict = None;
    let mut force = false;
    let mut verbosity = Verbosity::Normal;
    let mut positionals: Vec<String> = Vec::new();
    let mut end_of_opts = false;
    let mut idx = 0usize;

    while let Some(arg) = args.get(idx) {
        if end_of_opts {
            positionals.push(arg.clone());
        } else if arg == "--" {
            end_of_opts = true;
        } else if arg == "-h" || arg == "--help" {
            return Ok(Command::Help);
        } else if arg == "-f" || arg == "--force" {
            force = true;
        } else if arg == "-v" || arg == "--verbose" {
            verbosity = Verbosity::Verbose;
        } else if arg == "-q" || arg == "--quiet" {
            verbosity = Verbosity::Quiet;
        } else if arg == "--legacy-jp" {
            legacy_jp = true;
        } else if let Some((_, inline)) = split_flag_value(arg, "--format", None) {
            format = Some(parse_format_val(take_opt_value(
                args, &mut idx, inline, "--format",
            )?)?);
        } else if let Some((_, inline)) = split_flag_value(arg, "--level", Some("-l")) {
            level = Some(parse_i32_val(
                take_opt_value(args, &mut idx, inline, "--level")?,
                "--level",
            )?);
        } else if let Some((_, inline)) = split_flag_value(arg, "--method", Some("-m")) {
            method = Some(parse_method_val(take_opt_value(
                args, &mut idx, inline, "--method",
            )?)?);
        } else if let Some((_, inline)) = split_flag_value(arg, "--dict", Some("-D")) {
            dict = Some(take_opt_value(args, &mut idx, inline, "--dict")?.to_string());
        } else if arg.starts_with('-') && arg != "-" {
            return Err(ArcError::cli(format!("pack の不明なオプションです: {arg}")));
        } else {
            positionals.push(arg.clone());
        }
        idx = idx.saturating_add(1);
    }

    let mut iter = positionals.into_iter();
    let archive = iter
        .next()
        .ok_or_else(|| ArcError::cli("pack には出力アーカイブパス <ARCHIVE> が必要です"))?;
    let inputs: Vec<String> = iter.collect();
    if inputs.is_empty() {
        return Err(ArcError::cli(
            "pack には 1 つ以上の入力パス <INPUTS...> が必要です",
        ));
    }

    Ok(Command::Pack(PackOptions {
        archive,
        inputs,
        format,
        level,
        method,
        legacy_jp,
        dict,
        force,
        verbosity,
    }))
}

fn parse_unpack(args: &[String]) -> Result<Command, ArcError> {
    let mut out_dest = None;
    let mut format = None;
    let mut nfd = UnicodeNameNormalization::Auto;
    let mut encoding = FilenameEncoding::Auto;
    let mut dict = None;
    let mut max_size = None;
    let mut max_files = None;
    let mut max_ratio = None;
    let mut force = false;
    let mut verbosity = Verbosity::Normal;
    let mut positionals: Vec<String> = Vec::new();
    let mut end_of_opts = false;
    let mut idx = 0usize;

    while let Some(arg) = args.get(idx) {
        if end_of_opts {
            positionals.push(arg.clone());
        } else if arg == "--" {
            end_of_opts = true;
        } else if arg == "-h" || arg == "--help" {
            return Ok(Command::Help);
        } else if arg == "-f" || arg == "--force" {
            force = true;
        } else if arg == "-v" || arg == "--verbose" {
            verbosity = Verbosity::Verbose;
        } else if arg == "-q" || arg == "--quiet" {
            verbosity = Verbosity::Quiet;
        } else if let Some((_, inline)) = split_flag_value(arg, "--out", Some("-o")) {
            out_dest = Some(take_opt_value(args, &mut idx, inline, "--out")?.to_string());
        } else if let Some((_, inline)) = split_flag_value(arg, "--format", None) {
            format = Some(parse_format_val(take_opt_value(
                args, &mut idx, inline, "--format",
            )?)?);
        } else if let Some((_, inline)) = split_flag_value(arg, "--nfd", None) {
            nfd = parse_nfd_val(take_opt_value(args, &mut idx, inline, "--nfd")?)?;
        } else if let Some((_, inline)) = split_flag_value(arg, "--encoding", None) {
            encoding = parse_encoding_val(take_opt_value(args, &mut idx, inline, "--encoding")?)?;
        } else if let Some((_, inline)) = split_flag_value(arg, "--dict", Some("-D")) {
            dict = Some(take_opt_value(args, &mut idx, inline, "--dict")?.to_string());
        } else if let Some((_, inline)) = split_flag_value(arg, "--max-size", None) {
            max_size = Some(parse_u64_val(
                take_opt_value(args, &mut idx, inline, "--max-size")?,
                "--max-size",
            )?);
        } else if let Some((_, inline)) = split_flag_value(arg, "--max-files", None) {
            max_files = Some(parse_usize_val(
                take_opt_value(args, &mut idx, inline, "--max-files")?,
                "--max-files",
            )?);
        } else if let Some((_, inline)) = split_flag_value(arg, "--max-ratio", None) {
            let ratio = parse_u32_val(
                take_opt_value(args, &mut idx, inline, "--max-ratio")?,
                "--max-ratio",
            )?;
            if ratio == 0 {
                return Err(ArcError::cli(
                    "--max-ratio には 1 以上の整数を指定してください",
                ));
            }
            max_ratio = Some(ratio);
        } else if arg.starts_with('-') && arg != "-" {
            return Err(ArcError::cli(format!(
                "unpack の不明なオプションです: {arg}"
            )));
        } else {
            positionals.push(arg.clone());
        }
        idx = idx.saturating_add(1);
    }

    if positionals.len() != 1 {
        return Err(ArcError::cli(
            "unpack には展開元アーカイブパス <ARCHIVE> を 1 つ指定してください",
        ));
    }
    let archive = positionals
        .into_iter()
        .next()
        .ok_or_else(|| ArcError::cli("unpack には展開元アーカイブパス <ARCHIVE> が必要です"))?;

    Ok(Command::Unpack(UnpackOptions {
        archive,
        out_dest,
        format,
        nfd,
        encoding,
        dict,
        max_size,
        max_files,
        max_ratio,
        force,
        verbosity,
    }))
}

fn parse_inspect(args: &[String], is_verify: bool) -> Result<Command, ArcError> {
    let cmd_name = if is_verify { "verify" } else { "list" };
    let mut format = None;
    let mut nfd = UnicodeNameNormalization::Auto;
    let mut encoding = FilenameEncoding::Auto;
    let mut dict = None;
    let mut verbosity = Verbosity::Normal;
    let mut positionals: Vec<String> = Vec::new();
    let mut end_of_opts = false;
    let mut idx = 0usize;

    while let Some(arg) = args.get(idx) {
        if end_of_opts {
            positionals.push(arg.clone());
        } else if arg == "--" {
            end_of_opts = true;
        } else if arg == "-h" || arg == "--help" {
            return Ok(Command::Help);
        } else if arg == "-v" || arg == "--verbose" {
            verbosity = Verbosity::Verbose;
        } else if arg == "-q" || arg == "--quiet" {
            verbosity = Verbosity::Quiet;
        } else if let Some((_, inline)) = split_flag_value(arg, "--format", None) {
            format = Some(parse_format_val(take_opt_value(
                args, &mut idx, inline, "--format",
            )?)?);
        } else if !is_verify && let Some((_, inline)) = split_flag_value(arg, "--nfd", None) {
            nfd = parse_nfd_val(take_opt_value(args, &mut idx, inline, "--nfd")?)?;
        } else if let Some((_, inline)) = split_flag_value(arg, "--encoding", None) {
            encoding = parse_encoding_val(take_opt_value(args, &mut idx, inline, "--encoding")?)?;
        } else if let Some((_, inline)) = split_flag_value(arg, "--dict", Some("-D")) {
            dict = Some(take_opt_value(args, &mut idx, inline, "--dict")?.to_string());
        } else if arg.starts_with('-') && arg != "-" {
            return Err(ArcError::cli(format!(
                "{cmd_name} の不明なオプションです: {arg}"
            )));
        } else {
            positionals.push(arg.clone());
        }
        idx = idx.saturating_add(1);
    }

    if positionals.len() != 1 {
        return Err(ArcError::cli(format!(
            "{cmd_name} には対象アーカイブパス <ARCHIVE> を 1 つ指定してください"
        )));
    }
    let archive = positionals
        .into_iter()
        .next()
        .ok_or_else(|| ArcError::cli(format!("{cmd_name} には <ARCHIVE> が必要です")))?;

    let opts = InspectOptions {
        archive,
        format,
        nfd,
        encoding,
        dict,
        verbosity,
    };
    if is_verify {
        Ok(Command::Verify(opts))
    } else {
        Ok(Command::List(opts))
    }
}

fn parse_dict_train(args: &[String]) -> Result<Command, ArcError> {
    let mut out_dict = None;
    let mut max_dict_size = 32_768usize;
    let mut force = false;
    let mut verbosity = Verbosity::Normal;
    let mut samples: Vec<String> = Vec::new();
    let mut end_of_opts = false;
    let mut idx = 0usize;

    while let Some(arg) = args.get(idx) {
        if end_of_opts {
            samples.push(arg.clone());
        } else if arg == "--" {
            end_of_opts = true;
        } else if arg == "-h" || arg == "--help" {
            return Ok(Command::Help);
        } else if arg == "-f" || arg == "--force" {
            force = true;
        } else if arg == "-v" || arg == "--verbose" {
            verbosity = Verbosity::Verbose;
        } else if arg == "-q" || arg == "--quiet" {
            verbosity = Verbosity::Quiet;
        } else if let Some((_, inline)) = split_flag_value(arg, "--out", Some("-o")) {
            out_dict = Some(take_opt_value(args, &mut idx, inline, "--out")?.to_string());
        } else if let Some((_, inline)) = split_flag_value(arg, "--max-dict-size", None) {
            max_dict_size = parse_usize_val(
                take_opt_value(args, &mut idx, inline, "--max-dict-size")?,
                "--max-dict-size",
            )?;
        } else if arg.starts_with('-') && arg != "-" {
            return Err(ArcError::cli(format!(
                "dict-train の不明なオプションです: {arg}"
            )));
        } else {
            samples.push(arg.clone());
        }
        idx = idx.saturating_add(1);
    }

    let out_dict = out_dict
        .ok_or_else(|| ArcError::cli("dict-train には出力辞書パス -o <OUT_DICT> が必要です"))?;
    if max_dict_size < 256 {
        return Err(ArcError::cli(
            "--max-dict-size は 256 バイト以上で指定してください",
        ));
    }
    if samples.is_empty() {
        return Err(ArcError::cli(
            "dict-train には 1 つ以上のサンプルパス <SAMPLES...> が必要です",
        ));
    }

    Ok(Command::DictTrain(DictTrainOptions {
        out_dict,
        samples,
        max_dict_size,
        force,
        verbosity,
    }))
}

/// プロセス引数を解析します。
pub fn parse_cli() -> Result<Command, ArcError> {
    let args = Environment::args();
    let Some(sub) = args.get(1) else {
        return Err(ArcError::cli(
            "サブコマンドが指定されていません（--help で使い方を確認できます）",
        ));
    };
    let rest = args.get(2..).unwrap_or(&[]);
    match sub.as_str() {
        "-h" | "--help" | "help" => Ok(Command::Help),
        "-V" | "--version" | "version" => Ok(Command::Version),
        "pack" | "c" => parse_pack(rest),
        "unpack" | "x" => parse_unpack(rest),
        "list" | "l" => parse_inspect(rest, false),
        "verify" | "t" => parse_inspect(rest, true),
        "dict-train" => parse_dict_train(rest),
        other => Err(ArcError::cli(format!(
            "不明なサブコマンドです: {other}（--help で使い方を確認できます）"
        ))),
    }
}
