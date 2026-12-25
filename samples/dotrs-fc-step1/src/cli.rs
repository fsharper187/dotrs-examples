use alloc::string::String;
use alloc::vec::Vec;
use dotrs::System::IO::PathBuf;
use dotrs_fc_step1::{PpuMemoryMap, Step1Error, Step1Quota, Step1Result};

const SUB_HELP: &str = "help";
const FLAG_HELP_SHORT: &str = "-h";
const FLAG_HELP_LONG: &str = "--help";
const SUB_RENDER: &str = "render";
const SUB_TRACE_PPU: &str = "trace-ppu";
const SUB_CHR_DUMP: &str = "chr-dump";
const SUB_SELFTEST: &str = "selftest";

const FLAG_ROM: &str = "--rom";
const FLAG_FRAMES: &str = "--frames";
const FLAG_OUT: &str = "--out";
const FLAG_ASCII: &str = "--ascii";
const FLAG_MAX_STEPS: &str = "--max-steps";
const FLAG_EVENTS_ONLY: &str = "--events-only";
const FLAG_TABLE: &str = "--table";
const FLAG_TILE: &str = "--tile";

/// CLI 解析済みのサブコマンドです。
pub enum Step1Command {
    Help,
    Render {
        rom_path: PathBuf,
        frames: u32,
        out_path: Option<PathBuf>,
        ascii: bool,
    },
    TracePpu {
        rom_path: PathBuf,
        max_steps: u64,
        events_only: bool,
    },
    ChrDump {
        rom_path: PathBuf,
        table: u8,
        tile: u8,
        frames: u32,
    },
    Selftest,
}

pub fn help_text() -> &'static str {
    "dotrs-fc-step1 - 段階式ファミリーコンピュータ エミュレータ RP2C02 PPU & BG 描画検証 CLI\n\
\n\
使用方法:\n\
  dotrs-fc-step1 --help | -h | help\n\
  dotrs-fc-step1 render --rom <FILE> [--frames <1..3600>] [--out <FILE.ppm>] [--ascii]\n\
  dotrs-fc-step1 trace-ppu --rom <FILE> [--max-steps <1..1000000>] [--events-only]\n\
  dotrs-fc-step1 chr-dump --rom <FILE> [--table <0|1>] [--tile <0..255>] [--frames <0..3600>]\n\
  dotrs-fc-step1 selftest\n\
\n\
サブコマンド:\n\
  render     指定フレーム数実行し、PPU 状態・RGB CRC32・PPM P6 画像・ASCII 要約を出力します\n\
  trace-ppu  CPU+PPU 同期トレースまたは PPU レジスタ／VBlank／NMI イベントを出力します\n\
  chr-dump   指定パターンテーブルの 8x8 2bpp CHR タイルを ASCII で展開表示します\n\
  selftest   外部 ROM 不要で内蔵 RP2C02 PPU 総合セルフテストを実行します\n"
}

fn next_value(args: &mut impl Iterator<Item = String>) -> Step1Result<String> {
    let val = args.next().ok_or(Step1Error::InvalidArgument)?;
    if val.is_empty() {
        return Err(Step1Error::InvalidArgument);
    }
    Ok(val)
}

fn parse_u32_range(raw: &str, min: u32, max: u32) -> Step1Result<u32> {
    let parsed = raw
        .trim()
        .parse::<u32>()
        .map_err(|_| Step1Error::InvalidArgument)?;
    if parsed < min || parsed > max {
        return Err(Step1Error::InvalidArgument);
    }
    Ok(parsed)
}

fn parse_u64_range(raw: &str, min: u64, max: u64) -> Step1Result<u64> {
    let parsed = raw
        .trim()
        .parse::<u64>()
        .map_err(|_| Step1Error::InvalidArgument)?;
    if parsed < min || parsed > max {
        return Err(Step1Error::InvalidArgument);
    }
    Ok(parsed)
}

fn parse_render(args: &mut impl Iterator<Item = String>) -> Step1Result<Step1Command> {
    let mut rom_path: Option<PathBuf> = None;
    let mut frames = Step1Quota::DEFAULT_RENDER_FRAMES;
    let mut out_path: Option<PathBuf> = None;
    let mut ascii = false;

    while let Some(arg) = args.next() {
        match arg.as_str() {
            FLAG_ROM => rom_path = Some(PathBuf::from(next_value(args)?)),
            FLAG_FRAMES => {
                let raw = next_value(args)?;
                frames = parse_u32_range(
                    &raw,
                    Step1Quota::MIN_RENDER_FRAMES,
                    Step1Quota::MAX_RENDER_FRAMES,
                )?;
            }
            FLAG_OUT => out_path = Some(PathBuf::from(next_value(args)?)),
            FLAG_ASCII => ascii = true,
            _ => return Err(Step1Error::InvalidArgument),
        }
    }

    Ok(Step1Command::Render {
        rom_path: rom_path.ok_or(Step1Error::InvalidArgument)?,
        frames,
        out_path,
        ascii,
    })
}

fn parse_trace_ppu(args: &mut impl Iterator<Item = String>) -> Step1Result<Step1Command> {
    let mut rom_path: Option<PathBuf> = None;
    let mut max_steps = Step1Quota::DEFAULT_TRACE_STEPS;
    let mut events_only = false;

    while let Some(arg) = args.next() {
        match arg.as_str() {
            FLAG_ROM => rom_path = Some(PathBuf::from(next_value(args)?)),
            FLAG_MAX_STEPS => {
                let raw = next_value(args)?;
                max_steps = parse_u64_range(
                    &raw,
                    Step1Quota::MIN_TRACE_STEPS,
                    Step1Quota::MAX_TRACE_STEPS,
                )?;
            }
            FLAG_EVENTS_ONLY => events_only = true,
            _ => return Err(Step1Error::InvalidArgument),
        }
    }

    Ok(Step1Command::TracePpu {
        rom_path: rom_path.ok_or(Step1Error::InvalidArgument)?,
        max_steps,
        events_only,
    })
}

fn parse_chr_dump(args: &mut impl Iterator<Item = String>) -> Step1Result<Step1Command> {
    let mut rom_path: Option<PathBuf> = None;
    let mut table: u8 = 0;
    let mut tile: u8 = 0;
    let mut frames = Step1Quota::DEFAULT_CHR_DUMP_FRAMES;

    while let Some(arg) = args.next() {
        match arg.as_str() {
            FLAG_ROM => rom_path = Some(PathBuf::from(next_value(args)?)),
            FLAG_TABLE => {
                let raw = next_value(args)?;
                table = parse_u32_range(&raw, 0, PpuMemoryMap::MAX_PATTERN_TABLE as u32)? as u8;
            }
            FLAG_TILE => {
                let raw = next_value(args)?;
                tile = parse_u32_range(&raw, 0, PpuMemoryMap::MAX_TILE_INDEX as u32)? as u8;
            }
            FLAG_FRAMES => {
                let raw = next_value(args)?;
                frames = parse_u32_range(&raw, 0, Step1Quota::MAX_RENDER_FRAMES)?;
            }
            _ => return Err(Step1Error::InvalidArgument),
        }
    }

    Ok(Step1Command::ChrDump {
        rom_path: rom_path.ok_or(Step1Error::InvalidArgument)?,
        table,
        tile,
        frames,
    })
}

/// コマンドライン引数（`argv[1..]`）を解析して `Step1Command` へ変換します。
pub fn parse_cli(raw_args: Vec<String>) -> Step1Result<Step1Command> {
    let mut iter = raw_args.into_iter();
    let Some(sub) = iter.next() else {
        return Err(Step1Error::InvalidArgument);
    };
    match sub.as_str() {
        FLAG_HELP_SHORT | FLAG_HELP_LONG | SUB_HELP => Ok(Step1Command::Help),
        SUB_RENDER => parse_render(&mut iter),
        SUB_TRACE_PPU => parse_trace_ppu(&mut iter),
        SUB_CHR_DUMP => parse_chr_dump(&mut iter),
        SUB_SELFTEST => {
            if iter.next().is_some() {
                return Err(Step1Error::InvalidArgument);
            }
            Ok(Step1Command::Selftest)
        }
        _ => Err(Step1Error::InvalidArgument),
    }
}
