use alloc::string::String;
use alloc::vec::Vec;
use dotrs::System::IO::PathBuf;
use dotrs_fc_step2::{InputScript, Step2Error, Step2Quota, Step2Result};

const SUB_HELP: &str = "help";
const FLAG_HELP_SHORT: &str = "-h";
const FLAG_HELP_LONG: &str = "--help";
const SUB_RENDER: &str = "render";
const SUB_OAM_DUMP: &str = "oam-dump";
const SUB_TRACE_STEP2: &str = "trace-step2";
const SUB_SELFTEST: &str = "selftest";

const FLAG_ROM: &str = "--rom";
const FLAG_FRAMES: &str = "--frames";
const FLAG_INPUT: &str = "--input";
const FLAG_INPUT_P2: &str = "--input-p2";
const FLAG_OUT: &str = "--out";
const FLAG_ASCII: &str = "--ascii";
const FLAG_NON_EMPTY: &str = "--non-empty";
const FLAG_MAX_STEPS: &str = "--max-steps";
const FLAG_EVENTS_ONLY: &str = "--events-only";

/// CLI 解析済みのサブコマンドです。
pub enum Step2Command {
    Help,
    Render {
        rom_path: PathBuf,
        frames: u32,
        input_p1: InputScript,
        input_p2: InputScript,
        out_path: Option<PathBuf>,
        ascii: bool,
    },
    OamDump {
        rom_path: PathBuf,
        frames: u32,
        input_p1: InputScript,
        input_p2: InputScript,
        non_empty: bool,
    },
    TraceStep2 {
        rom_path: PathBuf,
        frames: u32,
        max_steps: u64,
        input_p1: InputScript,
        input_p2: InputScript,
        events_only: bool,
    },
    Selftest,
}

pub fn help_text() -> &'static str {
    "dotrs-fc-step2 - 段階式ファミリーコンピュータ エミュレータ スプライト・DMA・コントローラ・マッパー検証 CLI\n\
\n\
使用方法:\n\
  dotrs-fc-step2 --help | -h | help\n\
  dotrs-fc-step2 render --rom <FILE> [--frames <1..3600>] [--input <SEQ>] [--input-p2 <SEQ>] [--out <FILE.ppm>] [--ascii]\n\
  dotrs-fc-step2 oam-dump --rom <FILE> [--frames <0..3600>] [--input <SEQ>] [--input-p2 <SEQ>] [--non-empty]\n\
  dotrs-fc-step2 trace-step2 --rom <FILE> [--frames <1..3600>] [--max-steps <1..5000000>] [--input <SEQ>] [--input-p2 <SEQ>] [--events-only]\n\
  dotrs-fc-step2 selftest\n\
\n\
サブコマンド:\n\
  render       指定フレーム数実行し、状態サマリ・frame_crc32・PPM P6 画像・ASCII 要約を出力します\n\
  oam-dump     Primary OAM 64 エントリと可視候補数・oam_crc32 を出力します\n\
  trace-step2  CPU 命令トレースおよびハードウェアイベントログを出力します\n\
  selftest     外部 ROM 不要で内蔵 Step 2 総合セルフテスト（全 8 スイート）を実行します\n"
}

fn next_value(args: &mut impl Iterator<Item = String>) -> Step2Result<String> {
    let val = args.next().ok_or(Step2Error::InvalidArgument)?;
    if val.is_empty() {
        return Err(Step2Error::InvalidArgument);
    }
    Ok(val)
}

fn parse_u32_range(raw: &str, min: u32, max: u32) -> Step2Result<u32> {
    let parsed = raw
        .trim()
        .parse::<u32>()
        .map_err(|_| Step2Error::InvalidArgument)?;
    if parsed < min || parsed > max {
        return Err(Step2Error::InvalidArgument);
    }
    Ok(parsed)
}

fn parse_u64_range(raw: &str, min: u64, max: u64) -> Step2Result<u64> {
    let parsed = raw
        .trim()
        .parse::<u64>()
        .map_err(|_| Step2Error::InvalidArgument)?;
    if parsed < min || parsed > max {
        return Err(Step2Error::InvalidArgument);
    }
    Ok(parsed)
}

fn parse_render(args: &mut impl Iterator<Item = String>) -> Step2Result<Step2Command> {
    let mut rom_path: Option<PathBuf> = None;
    let mut frames = Step2Quota::DEFAULT_FRAMES;
    let mut input_p1 = InputScript::empty();
    let mut input_p2 = InputScript::empty();
    let mut out_path: Option<PathBuf> = None;
    let mut ascii = false;

    while let Some(arg) = args.next() {
        match arg.as_str() {
            FLAG_ROM => rom_path = Some(PathBuf::from(next_value(args)?)),
            FLAG_FRAMES => {
                let raw = next_value(args)?;
                frames = parse_u32_range(&raw, Step2Quota::MIN_FRAMES, Step2Quota::MAX_FRAMES)?;
            }
            FLAG_INPUT => input_p1 = InputScript::parse(&next_value(args)?)?,
            FLAG_INPUT_P2 => input_p2 = InputScript::parse(&next_value(args)?)?,
            FLAG_OUT => out_path = Some(PathBuf::from(next_value(args)?)),
            FLAG_ASCII => ascii = true,
            _ => return Err(Step2Error::InvalidArgument),
        }
    }

    Ok(Step2Command::Render {
        rom_path: rom_path.ok_or(Step2Error::InvalidArgument)?,
        frames,
        input_p1,
        input_p2,
        out_path,
        ascii,
    })
}

fn parse_oam_dump(args: &mut impl Iterator<Item = String>) -> Step2Result<Step2Command> {
    let mut rom_path: Option<PathBuf> = None;
    let mut frames = Step2Quota::DEFAULT_OAM_DUMP_FRAMES;
    let mut input_p1 = InputScript::empty();
    let mut input_p2 = InputScript::empty();
    let mut non_empty = false;

    while let Some(arg) = args.next() {
        match arg.as_str() {
            FLAG_ROM => rom_path = Some(PathBuf::from(next_value(args)?)),
            FLAG_FRAMES => {
                let raw = next_value(args)?;
                frames = parse_u32_range(&raw, 0, Step2Quota::MAX_FRAMES)?;
            }
            FLAG_INPUT => input_p1 = InputScript::parse(&next_value(args)?)?,
            FLAG_INPUT_P2 => input_p2 = InputScript::parse(&next_value(args)?)?,
            FLAG_NON_EMPTY => non_empty = true,
            _ => return Err(Step2Error::InvalidArgument),
        }
    }

    Ok(Step2Command::OamDump {
        rom_path: rom_path.ok_or(Step2Error::InvalidArgument)?,
        frames,
        input_p1,
        input_p2,
        non_empty,
    })
}

fn parse_trace_step2(args: &mut impl Iterator<Item = String>) -> Step2Result<Step2Command> {
    let mut rom_path: Option<PathBuf> = None;
    let mut frames = Step2Quota::DEFAULT_FRAMES;
    let mut max_steps = Step2Quota::DEFAULT_MAX_STEPS;
    let mut input_p1 = InputScript::empty();
    let mut input_p2 = InputScript::empty();
    let mut events_only = false;

    while let Some(arg) = args.next() {
        match arg.as_str() {
            FLAG_ROM => rom_path = Some(PathBuf::from(next_value(args)?)),
            FLAG_FRAMES => {
                let raw = next_value(args)?;
                frames = parse_u32_range(&raw, Step2Quota::MIN_FRAMES, Step2Quota::MAX_FRAMES)?;
            }
            FLAG_MAX_STEPS => {
                let raw = next_value(args)?;
                max_steps =
                    parse_u64_range(&raw, Step2Quota::MIN_STEPS, Step2Quota::MAX_STEPS_LIMIT)?;
            }
            FLAG_INPUT => input_p1 = InputScript::parse(&next_value(args)?)?,
            FLAG_INPUT_P2 => input_p2 = InputScript::parse(&next_value(args)?)?,
            FLAG_EVENTS_ONLY => events_only = true,
            _ => return Err(Step2Error::InvalidArgument),
        }
    }

    Ok(Step2Command::TraceStep2 {
        rom_path: rom_path.ok_or(Step2Error::InvalidArgument)?,
        frames,
        max_steps,
        input_p1,
        input_p2,
        events_only,
    })
}

/// コマンドライン引数（`argv[1..]`）を解析して `Step2Command` へ変換します。
pub fn parse_cli(raw_args: Vec<String>) -> Step2Result<Step2Command> {
    let mut iter = raw_args.into_iter();
    let Some(sub) = iter.next() else {
        return Err(Step2Error::InvalidArgument);
    };
    match sub.as_str() {
        FLAG_HELP_SHORT | FLAG_HELP_LONG | SUB_HELP => Ok(Step2Command::Help),
        SUB_RENDER => parse_render(&mut iter),
        SUB_OAM_DUMP => parse_oam_dump(&mut iter),
        SUB_TRACE_STEP2 => parse_trace_step2(&mut iter),
        SUB_SELFTEST => {
            if iter.next().is_some() {
                return Err(Step2Error::InvalidArgument);
            }
            Ok(Step2Command::Selftest)
        }
        _ => Err(Step2Error::InvalidArgument),
    }
}
