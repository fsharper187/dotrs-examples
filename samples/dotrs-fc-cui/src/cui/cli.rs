use alloc::string::String;
use alloc::vec::Vec;
use dotrs::System::IO::PathBuf;
use dotrs_fc_cui::domain::{CpuAddr, CycleQuota, FcError, FcResult, TraceQuota};
use dotrs_fc_cui::joypad::InputScript;
use dotrs_fc_cui::memory::parse_hex_u16_strict;

use crate::cui::input::ButtonHoldLatch;
use crate::cui::render::DisplayScale;

/// オートフレームスキップ方針です。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameSkipPolicy {
    Auto,
    Fixed(u8),
}

impl FrameSkipPolicy {
    pub const MAX_FIXED: u8 = 10;
}

/// `--peek <HEX4[:LEN]>` 指定値です。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PeekSpec {
    pub addr: CpuAddr,
    pub len: usize,
}

/// 解析済み CLI サブコマンドです。
pub enum CliCommand {
    Help,
    Play {
        rom_path: PathBuf,
        scale: DisplayScale,
        frameskip: FrameSkipPolicy,
        hold_frames: u8,
        sram_path: Option<PathBuf>,
        state_path: Option<PathBuf>,
        wav_path: Option<PathBuf>,
        max_frames: Option<u32>,
    },
    Run {
        rom_path: PathBuf,
        frames: u32,
        input_p1: InputScript,
        input_p2: InputScript,
        out_ppm: Option<PathBuf>,
        wav_path: Option<PathBuf>,
        sram_path: Option<PathBuf>,
        load_state_path: Option<PathBuf>,
        save_state_path: Option<PathBuf>,
        ascii: bool,
        peeks: Vec<PeekSpec>,
    },
    Inspect {
        rom_path: PathBuf,
    },
    Trace {
        rom_path: PathBuf,
        pc_override: Option<CpuAddr>,
        max_steps: u64,
        max_cycles: Option<u64>,
        quiet: bool,
        events_only: bool,
        peeks: Vec<PeekSpec>,
    },
    Selftest,
}

pub fn help_text() -> &'static str {
    concat!(
        "dotrs-fc-cui - 256x240 フル解像度コマンドプロンプト型ファミコンエミュレータ\n\n",
        "使い方:\n",
        "  dotrs-fc-cui <FILE.nes> [play オプション]       一発起動ショートカット\n",
        "  dotrs-fc-cui play --rom <FILE.nes> [オプション] 対話 CUI プレイ\n",
        "  dotrs-fc-cui run --rom <FILE.nes> [オプション]  ヘッドレス決定論実行・PPM/WAV 出力\n",
        "  dotrs-fc-cui inspect --rom <FILE.nes>           カートリッジヘッダ診断\n",
        "  dotrs-fc-cui trace --rom <FILE.nes> [オプション] 統合 CPU/PPU/APU/IRQ トレース\n",
        "  dotrs-fc-cui selftest                           内蔵総合セルフテスト（全 8 スイート）\n",
        "  dotrs-fc-cui --help                             このヘルプを表示\n\n",
        "256x240 フル解像度表示のコツ:\n",
        "  Windows Terminal / コマンドプロンプトで Ctrl + マウスホイール下（フォント縮小）\n",
        "  を使ってウィンドウを最大化すると、横 256 列 × 縦 120 行で全ドット等倍表示できます。\n\n",
        "主な play オプション:\n",
        "  --scale <full|half|quarter>  表示スケール（既定: full = 256x240）\n",
        "  --ascii                      ANSI 不使用 64x30 プレーン ASCII 表示\n",
        "  --frameskip <auto|0..10>     フレームスキップ設定（既定: auto）\n",
        "  --hold-frames <1..30>        ボタン短フレーム保持数（既定: 6）\n",
        "  --sram <FILE.sav>            バッテリー SRAM 保存／読込先\n",
        "  --state <FILE.state>         クイックステート連携先\n",
        "  --wav <FILE.wav>             終了時に 44.1kHz RIFF WAV 保存\n",
        "  --max-frames <1..360000>     指定フレーム到達で自動終了\n\n",
        "キーバインド:\n",
        "  移動: WASD / 矢印   B: Z / J   A: X / K   Select: C / Tab / Backspace   Start: V / Enter / Space\n",
        "  クイックセーブ: [ / F5   クイックロード: ] / F8   表示切替: F   一時停止: P   リセット: R   終了: Q / Esc / Ctrl+C\n"
    )
}

fn next_arg(args: &[String], idx: &mut usize) -> FcResult<String> {
    let val = args.get(*idx).cloned().ok_or(FcError::InvalidArgument)?;
    *idx = idx.saturating_add(1);
    Ok(val)
}

fn parse_u32_range(raw: &str, min: u32, max: u32) -> FcResult<u32> {
    if raw.is_empty() || !raw.bytes().all(|b| b.is_ascii_digit()) {
        return Err(FcError::InvalidArgument);
    }
    let val = raw.parse::<u32>().map_err(|_| FcError::InvalidArgument)?;
    if val < min || val > max {
        return Err(FcError::InvalidArgument);
    }
    Ok(val)
}

fn parse_u64_range(raw: &str, min: u64, max: u64) -> FcResult<u64> {
    if raw.is_empty() || !raw.bytes().all(|b| b.is_ascii_digit()) {
        return Err(FcError::InvalidArgument);
    }
    let val = raw.parse::<u64>().map_err(|_| FcError::InvalidArgument)?;
    if val < min || val > max {
        return Err(FcError::InvalidArgument);
    }
    Ok(val)
}

fn parse_scale(raw: &str) -> FcResult<DisplayScale> {
    if raw.eq_ignore_ascii_case("full") {
        Ok(DisplayScale::Full)
    } else if raw.eq_ignore_ascii_case("half") {
        Ok(DisplayScale::Half)
    } else if raw.eq_ignore_ascii_case("quarter") {
        Ok(DisplayScale::Quarter)
    } else {
        Err(FcError::InvalidArgument)
    }
}

fn parse_frameskip(raw: &str) -> FcResult<FrameSkipPolicy> {
    if raw.eq_ignore_ascii_case("auto") {
        Ok(FrameSkipPolicy::Auto)
    } else {
        let v = parse_u32_range(raw, 0, FrameSkipPolicy::MAX_FIXED as u32)?;
        Ok(FrameSkipPolicy::Fixed(v as u8))
    }
}

fn parse_peek_spec(raw: &str) -> FcResult<PeekSpec> {
    let (addr_raw, len) = match raw.split_once(':') {
        Some((a, l)) => {
            let parsed_len = parse_u32_range(
                l,
                TraceQuota::MIN_PEEK_LEN as u32,
                TraceQuota::MAX_PEEK_LEN as u32,
            )? as usize;
            (a, parsed_len)
        }
        None => (raw, 1usize),
    };
    let addr = parse_hex_u16_strict(addr_raw).ok_or(FcError::InvalidArgument)?;
    Ok(PeekSpec {
        addr: CpuAddr::new(addr),
        len,
    })
}

fn parse_play(initial_rom: Option<PathBuf>, rest: &[String]) -> FcResult<CliCommand> {
    let mut rom_path = initial_rom;
    let mut scale = DisplayScale::Full;
    let mut frameskip = FrameSkipPolicy::Auto;
    let mut hold_frames = ButtonHoldLatch::DEFAULT_HOLD_FRAMES;
    let mut sram_path = None;
    let mut state_path = None;
    let mut wav_path = None;
    let mut max_frames = None;
    let mut idx = 0usize;

    while let Some(flag) = rest.get(idx) {
        idx = idx.saturating_add(1);
        match flag.as_str() {
            "--rom" => rom_path = Some(PathBuf::from(next_arg(rest, &mut idx)?)),
            "--scale" => scale = parse_scale(&next_arg(rest, &mut idx)?)?,
            "--ascii" => scale = DisplayScale::PlainAscii,
            "--frameskip" => frameskip = parse_frameskip(&next_arg(rest, &mut idx)?)?,
            "--hold-frames" => {
                hold_frames = parse_u32_range(
                    &next_arg(rest, &mut idx)?,
                    ButtonHoldLatch::MIN_HOLD_FRAMES as u32,
                    ButtonHoldLatch::MAX_HOLD_FRAMES as u32,
                )? as u8;
            }
            "--sram" => sram_path = Some(PathBuf::from(next_arg(rest, &mut idx)?)),
            "--state" => state_path = Some(PathBuf::from(next_arg(rest, &mut idx)?)),
            "--wav" => wav_path = Some(PathBuf::from(next_arg(rest, &mut idx)?)),
            "--max-frames" => {
                max_frames = Some(parse_u32_range(
                    &next_arg(rest, &mut idx)?,
                    CycleQuota::MIN_PLAY_MAX_FRAMES,
                    CycleQuota::MAX_PLAY_MAX_FRAMES,
                )?);
            }
            _ => return Err(FcError::InvalidArgument),
        }
    }

    let rom_path = rom_path.ok_or(FcError::InvalidArgument)?;
    Ok(CliCommand::Play {
        rom_path,
        scale,
        frameskip,
        hold_frames,
        sram_path,
        state_path,
        wav_path,
        max_frames,
    })
}

fn parse_run(rest: &[String]) -> FcResult<CliCommand> {
    let mut rom_path = None;
    let mut frames = CycleQuota::DEFAULT_RUN_FRAMES;
    let mut input_p1 = InputScript::empty();
    let mut input_p2 = InputScript::empty();
    let mut out_ppm = None;
    let mut wav_path = None;
    let mut sram_path = None;
    let mut load_state_path = None;
    let mut save_state_path = None;
    let mut ascii = false;
    let mut peeks = Vec::new();
    let mut idx = 0usize;

    while let Some(flag) = rest.get(idx) {
        idx = idx.saturating_add(1);
        match flag.as_str() {
            "--rom" => rom_path = Some(PathBuf::from(next_arg(rest, &mut idx)?)),
            "--frames" => {
                frames = parse_u32_range(
                    &next_arg(rest, &mut idx)?,
                    CycleQuota::MIN_RUN_FRAMES,
                    CycleQuota::MAX_RUN_FRAMES,
                )?;
            }
            "--input" => input_p1 = InputScript::parse(&next_arg(rest, &mut idx)?)?,
            "--input-p2" => input_p2 = InputScript::parse(&next_arg(rest, &mut idx)?)?,
            "--out" => out_ppm = Some(PathBuf::from(next_arg(rest, &mut idx)?)),
            "--wav" => wav_path = Some(PathBuf::from(next_arg(rest, &mut idx)?)),
            "--sram" => sram_path = Some(PathBuf::from(next_arg(rest, &mut idx)?)),
            "--load-state" => load_state_path = Some(PathBuf::from(next_arg(rest, &mut idx)?)),
            "--save-state" => save_state_path = Some(PathBuf::from(next_arg(rest, &mut idx)?)),
            "--ascii" => ascii = true,
            "--peek" => peeks.push(parse_peek_spec(&next_arg(rest, &mut idx)?)?),
            _ => return Err(FcError::InvalidArgument),
        }
    }

    Ok(CliCommand::Run {
        rom_path: rom_path.ok_or(FcError::InvalidArgument)?,
        frames,
        input_p1,
        input_p2,
        out_ppm,
        wav_path,
        sram_path,
        load_state_path,
        save_state_path,
        ascii,
        peeks,
    })
}

fn parse_inspect(rest: &[String]) -> FcResult<CliCommand> {
    let mut rom_path = None;
    let mut idx = 0usize;
    while let Some(flag) = rest.get(idx) {
        idx = idx.saturating_add(1);
        match flag.as_str() {
            "--rom" => rom_path = Some(PathBuf::from(next_arg(rest, &mut idx)?)),
            _ => return Err(FcError::InvalidArgument),
        }
    }
    Ok(CliCommand::Inspect {
        rom_path: rom_path.ok_or(FcError::InvalidArgument)?,
    })
}

fn parse_trace(rest: &[String]) -> FcResult<CliCommand> {
    let mut rom_path = None;
    let mut pc_override = None;
    let mut max_steps = TraceQuota::DEFAULT_MAX_STEPS;
    let mut max_cycles = None;
    let mut quiet = false;
    let mut events_only = false;
    let mut peeks = Vec::new();
    let mut idx = 0usize;

    while let Some(flag) = rest.get(idx) {
        idx = idx.saturating_add(1);
        match flag.as_str() {
            "--rom" => rom_path = Some(PathBuf::from(next_arg(rest, &mut idx)?)),
            "--pc" => {
                let raw = next_arg(rest, &mut idx)?;
                let addr = parse_hex_u16_strict(&raw).ok_or(FcError::InvalidArgument)?;
                pc_override = Some(CpuAddr::new(addr));
            }
            "--max-steps" => {
                max_steps = parse_u64_range(
                    &next_arg(rest, &mut idx)?,
                    TraceQuota::MIN_STEPS_LIMIT,
                    TraceQuota::MAX_STEPS_LIMIT,
                )?;
            }
            "--max-cycles" => {
                max_cycles = Some(parse_u64_range(&next_arg(rest, &mut idx)?, 0, u64::MAX)?);
            }
            "--quiet" => quiet = true,
            "--events-only" => events_only = true,
            "--peek" => peeks.push(parse_peek_spec(&next_arg(rest, &mut idx)?)?),
            _ => return Err(FcError::InvalidArgument),
        }
    }

    Ok(CliCommand::Trace {
        rom_path: rom_path.ok_or(FcError::InvalidArgument)?,
        pc_override,
        max_steps,
        max_cycles,
        quiet,
        events_only,
        peeks,
    })
}

/// コマンドライン引数を解析します（第 1 引数がファイルパスの場合は `play` として解釈）。
pub fn parse_cli(args: &[String]) -> FcResult<CliCommand> {
    let first = args.first().ok_or(FcError::InvalidArgument)?;
    let rest = args.get(1..).unwrap_or(&[]);
    match first.as_str() {
        "--help" | "-h" | "help" => Ok(CliCommand::Help),
        "play" => parse_play(None, rest),
        "run" => parse_run(rest),
        "inspect" => parse_inspect(rest),
        "trace" => parse_trace(rest),
        "selftest" => {
            if rest.is_empty() {
                Ok(CliCommand::Selftest)
            } else {
                Err(FcError::InvalidArgument)
            }
        }
        other if other.starts_with('-') => Err(FcError::InvalidArgument),
        other => parse_play(Some(PathBuf::from(other)), rest),
    }
}
