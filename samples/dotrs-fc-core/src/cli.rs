use alloc::string::String;
use alloc::vec::Vec;
use dotrs::System::IO::PathBuf;
use dotrs_fc_core::{CpuAddr, FcError, FcResult, TraceQuota, parse_hex_u16_strict};

const SUB_HELP: &str = "help";
const FLAG_HELP_SHORT: &str = "-h";
const FLAG_HELP_LONG: &str = "--help";
const SUB_INSPECT: &str = "inspect";
const SUB_DISASM: &str = "disasm";
const SUB_TRACE: &str = "trace";
const SUB_SELFTEST: &str = "selftest";

const FLAG_ROM: &str = "--rom";
const FLAG_ADDR: &str = "--addr";
const FLAG_COUNT: &str = "--count";
const FLAG_PC: &str = "--pc";
const FLAG_MAX_STEPS: &str = "--max-steps";
const FLAG_MAX_CYCLES: &str = "--max-cycles";
const FLAG_QUIET: &str = "--quiet";
const FLAG_PEEK: &str = "--peek";

/// `--peek <HEX4[:LEN]>` 指定の検証済み値オブジェクトです。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PeekSpec {
    pub addr: CpuAddr,
    pub len: usize,
}

impl PeekSpec {
    pub fn parse(raw: &str) -> FcResult<Self> {
        let (addr_str, len) = match raw.split_once(':') {
            Some((a, l)) => {
                let parsed_len = l
                    .trim()
                    .parse::<usize>()
                    .map_err(|_| FcError::InvalidArgument)?;
                if parsed_len < TraceQuota::MIN_PEEK_LEN || parsed_len > TraceQuota::MAX_PEEK_LEN {
                    return Err(FcError::InvalidArgument);
                }
                (a, parsed_len)
            }
            None => (raw, TraceQuota::MIN_PEEK_LEN),
        };
        let addr_raw = parse_hex_u16_strict(addr_str).ok_or(FcError::InvalidArgument)?;
        Ok(Self {
            addr: CpuAddr::new(addr_raw),
            len,
        })
    }
}

/// CLI 解析済みのサブコマンドです。
pub enum CliCommand {
    Help,
    Inspect {
        rom_path: PathBuf,
    },
    Disasm {
        rom_path: PathBuf,
        addr: Option<CpuAddr>,
        count: usize,
    },
    Trace {
        rom_path: PathBuf,
        pc_override: Option<CpuAddr>,
        max_steps: u64,
        max_cycles: Option<u64>,
        quiet: bool,
        peeks: Vec<PeekSpec>,
    },
    Selftest,
}

pub fn help_text() -> &'static str {
    "dotrs-fc-core - 段階式ファミリーコンピュータ エミュレータ コア基盤 & 診断 CLI\n\
\n\
使用方法:\n\
  dotrs-fc-core --help | -h | help\n\
  dotrs-fc-core inspect --rom <FILE>\n\
  dotrs-fc-core disasm --rom <FILE> [--addr <HEX4>] [--count <1..4096>]\n\
  dotrs-fc-core trace --rom <FILE> [--pc <HEX4>] [--max-steps <1..5000000>] [--max-cycles <u64>] [--quiet] [--peek <HEX4[:LEN]>...]\n\
  dotrs-fc-core selftest\n\
\n\
サブコマンド:\n\
  inspect    iNES v1 / NES 2.0 カートリッジヘッダとベクタ情報を診断表示します\n\
  disasm     非破壊 peek により指定番地から逆アセンブル結果を表示します\n\
  trace      Ricoh 2A03 CPU を決定論実行し、nestest 互換トレースと最終状態を出力します\n\
  selftest   外部 ROM 不要で内蔵 6502/2A03 総合セルフテストを実行します\n"
}

fn next_value(args: &mut impl Iterator<Item = String>) -> FcResult<String> {
    let val = args.next().ok_or(FcError::InvalidArgument)?;
    if val.is_empty() {
        return Err(FcError::InvalidArgument);
    }
    Ok(val)
}

fn parse_inspect(args: &mut impl Iterator<Item = String>) -> FcResult<CliCommand> {
    let mut rom_path: Option<PathBuf> = None;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            FLAG_ROM => rom_path = Some(PathBuf::from(next_value(args)?)),
            _ => return Err(FcError::InvalidArgument),
        }
    }
    Ok(CliCommand::Inspect {
        rom_path: rom_path.ok_or(FcError::InvalidArgument)?,
    })
}

fn parse_disasm(args: &mut impl Iterator<Item = String>) -> FcResult<CliCommand> {
    let mut rom_path: Option<PathBuf> = None;
    let mut addr: Option<CpuAddr> = None;
    let mut count = TraceQuota::DEFAULT_DISASM_COUNT;

    while let Some(arg) = args.next() {
        match arg.as_str() {
            FLAG_ROM => rom_path = Some(PathBuf::from(next_value(args)?)),
            FLAG_ADDR => {
                let raw = next_value(args)?;
                let parsed = parse_hex_u16_strict(&raw).ok_or(FcError::InvalidArgument)?;
                addr = Some(CpuAddr::new(parsed));
            }
            FLAG_COUNT => {
                let raw = next_value(args)?;
                let parsed = raw
                    .trim()
                    .parse::<usize>()
                    .map_err(|_| FcError::InvalidArgument)?;
                if parsed == 0 || parsed > TraceQuota::MAX_DISASM_COUNT {
                    return Err(FcError::InvalidArgument);
                }
                count = parsed;
            }
            _ => return Err(FcError::InvalidArgument),
        }
    }

    Ok(CliCommand::Disasm {
        rom_path: rom_path.ok_or(FcError::InvalidArgument)?,
        addr,
        count,
    })
}

fn parse_trace(args: &mut impl Iterator<Item = String>) -> FcResult<CliCommand> {
    let mut rom_path: Option<PathBuf> = None;
    let mut pc_override: Option<CpuAddr> = None;
    let mut max_steps = TraceQuota::DEFAULT_MAX_STEPS;
    let mut max_cycles: Option<u64> = None;
    let mut quiet = false;
    let mut peeks: Vec<PeekSpec> = Vec::new();

    while let Some(arg) = args.next() {
        match arg.as_str() {
            FLAG_ROM => rom_path = Some(PathBuf::from(next_value(args)?)),
            FLAG_PC => {
                let raw = next_value(args)?;
                let parsed = parse_hex_u16_strict(&raw).ok_or(FcError::InvalidArgument)?;
                pc_override = Some(CpuAddr::new(parsed));
            }
            FLAG_MAX_STEPS => {
                let raw = next_value(args)?;
                let parsed = raw
                    .trim()
                    .parse::<u64>()
                    .map_err(|_| FcError::InvalidArgument)?;
                if parsed == 0 || parsed > TraceQuota::MAX_STEPS_LIMIT {
                    return Err(FcError::InvalidArgument);
                }
                max_steps = parsed;
            }
            FLAG_MAX_CYCLES => {
                let raw = next_value(args)?;
                let parsed = raw
                    .trim()
                    .parse::<u64>()
                    .map_err(|_| FcError::InvalidArgument)?;
                if parsed == 0 {
                    return Err(FcError::InvalidArgument);
                }
                max_cycles = Some(parsed);
            }
            FLAG_QUIET => quiet = true,
            FLAG_PEEK => {
                let raw = next_value(args)?;
                peeks.push(PeekSpec::parse(&raw)?);
            }
            _ => return Err(FcError::InvalidArgument),
        }
    }

    Ok(CliCommand::Trace {
        rom_path: rom_path.ok_or(FcError::InvalidArgument)?,
        pc_override,
        max_steps,
        max_cycles,
        quiet,
        peeks,
    })
}

/// コマンドライン引数（`argv[1..]`）を解析して `CliCommand` へ変換します。
pub fn parse_cli(raw_args: Vec<String>) -> FcResult<CliCommand> {
    let mut iter = raw_args.into_iter();
    let Some(sub) = iter.next() else {
        return Err(FcError::InvalidArgument);
    };
    match sub.as_str() {
        FLAG_HELP_SHORT | FLAG_HELP_LONG | SUB_HELP => Ok(CliCommand::Help),
        SUB_INSPECT => parse_inspect(&mut iter),
        SUB_DISASM => parse_disasm(&mut iter),
        SUB_TRACE => parse_trace(&mut iter),
        SUB_SELFTEST => {
            if iter.next().is_some() {
                return Err(FcError::InvalidArgument);
            }
            Ok(CliCommand::Selftest)
        }
        _ => Err(FcError::InvalidArgument),
    }
}
