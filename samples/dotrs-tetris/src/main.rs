#![no_std]
#![no_main]
#![forbid(unsafe_code)]
#![allow(non_snake_case)]
#![windows_subsystem = "console"]

extern crate alloc;

mod board;
mod domain;
mod game;
mod piece;
mod render;
mod term;

use alloc::format;
use dotrs::System::{Console, Environment};

use crate::domain::{
    AppConfig, BoardHeight, BoardSize, BoardWidth, CliFlag, DomainError, ExecutionMode,
    ExitOutcome, GameMode, InputScript, RenderStyle, RngSeed, SessionConfig, SpeedLevel,
    TargetLines, TickLimit,
};
use crate::game::GameSession;
use crate::render::render_headless_report;

enum CliAction {
    ShowHelp,
    Run(AppConfig),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum HeadlessFlag {
    Disabled,
    Enabled,
}

fn print_help() {
    Console::write_line("dotrs-tetris - モダン・テトリス（7-Bag / SRS / ホールド / T-Spin）");
    Console::write_line("");
    Console::write_line("使い方: dotrs-tetris [オプション]");
    Console::write_line("");
    Console::write_line("オプション:");
    Console::write_line("  -h, --help                このヘルプを表示して終了します");
    Console::write_line("  --width <6..=24>          盤面の列幅（既定: 10）");
    Console::write_line("  --height <8..=40>         盤面の可視行数（既定: 20）");
    Console::write_line("  --level <1..=15>          開始スピードレベル（既定: 1）");
    Console::write_line("  --sprint <1..=999>        指定ライン消去でクリアとなる Sprint モード");
    Console::write_line("  --seed <u64>              7-Bag 抽選の決定論的乱数シード（10 進）");
    Console::write_line("  --ascii                   ANSI 色を使わないプレーン ASCII 描画");
    Console::write_line("  --headless                端末制御なしで高速実行しサマリと盤面を出力");
    Console::write_line("  --script <SEQ>            ヘッドレス操作スクリプト（例: 4L,C,H,10W）");
    Console::write_line(
        "  --max-ticks <1..=1000000> ヘッドレス時の最大ティック上限（既定: 10000）",
    );
    Console::write_line("");
    Console::write_line("対話キー操作:");
    Console::write_line("  Left/Right/A/D: 移動  Up/X/W: 右回転  Z: 左回転");
    Console::write_line("  Down/S: ソフトドロップ  Space: ハードドロップ  C: ホールド");
    Console::write_line("  P: 一時停止/再開  R: リスタート  Q/Esc/Ctrl+C: 終了");
}

fn parse_cli() -> Result<CliAction, DomainError> {
    let mut width = BoardWidth::DEFAULT;
    let mut height = BoardHeight::DEFAULT;
    let mut level = SpeedLevel::DEFAULT;
    let mut mode = GameMode::Marathon;
    let mut explicit_seed: Option<RngSeed> = None;
    let mut render_style = RenderStyle::AnsiColor;
    let mut headless = HeadlessFlag::Disabled;
    let mut script: Option<InputScript> = None;
    let mut tick_limit = TickLimit::DEFAULT;

    let mut args = Environment::args().into_iter().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            CliFlag::HELP_SHORT | CliFlag::HELP_LONG => return Ok(CliAction::ShowHelp),
            CliFlag::WIDTH => {
                let raw = args
                    .next()
                    .ok_or(DomainError::MissingOptionValue(CliFlag::WIDTH))?;
                width = BoardWidth::parse(&raw)?;
            }
            CliFlag::HEIGHT => {
                let raw = args
                    .next()
                    .ok_or(DomainError::MissingOptionValue(CliFlag::HEIGHT))?;
                height = BoardHeight::parse(&raw)?;
            }
            CliFlag::LEVEL => {
                let raw = args
                    .next()
                    .ok_or(DomainError::MissingOptionValue(CliFlag::LEVEL))?;
                level = SpeedLevel::parse(&raw)?;
            }
            CliFlag::SPRINT => {
                let raw = args
                    .next()
                    .ok_or(DomainError::MissingOptionValue(CliFlag::SPRINT))?;
                mode = GameMode::Sprint(TargetLines::parse(&raw)?);
            }
            CliFlag::SEED => {
                let raw = args
                    .next()
                    .ok_or(DomainError::MissingOptionValue(CliFlag::SEED))?;
                explicit_seed = Some(RngSeed::parse(&raw)?);
            }
            CliFlag::ASCII => {
                render_style = RenderStyle::PlainAscii;
            }
            CliFlag::HEADLESS => {
                headless = HeadlessFlag::Enabled;
            }
            CliFlag::SCRIPT => {
                let raw = args
                    .next()
                    .ok_or(DomainError::MissingOptionValue(CliFlag::SCRIPT))?;
                script = Some(InputScript::parse(&raw)?);
            }
            CliFlag::MAX_TICKS => {
                let raw = args
                    .next()
                    .ok_or(DomainError::MissingOptionValue(CliFlag::MAX_TICKS))?;
                tick_limit = TickLimit::parse(&raw)?;
            }
            _ => return Err(DomainError::UnknownFlag(arg)),
        }
    }

    let seed = match explicit_seed {
        Some(s) => s,
        None => match headless {
            HeadlessFlag::Enabled => RngSeed::DEFAULT,
            HeadlessFlag::Disabled => RngSeed::from_entropy(),
        },
    };
    let execution = match headless {
        HeadlessFlag::Enabled => ExecutionMode::Headless { script, tick_limit },
        HeadlessFlag::Disabled => ExecutionMode::Interactive,
    };
    let session = SessionConfig::new(BoardSize::new(width, height), mode, level, seed);
    Ok(CliAction::Run(AppConfig::new(
        session,
        render_style,
        execution,
    )))
}

fn run_app() -> ExitOutcome {
    let action = match parse_cli() {
        Ok(a) => a,
        Err(err) => {
            Console::write_error_line(&format!("エラー: {err}"));
            return ExitOutcome::Failure;
        }
    };

    match action {
        CliAction::ShowHelp => {
            print_help();
            ExitOutcome::Success
        }
        CliAction::Run(config) => match config.mode() {
            ExecutionMode::Headless { script, tick_limit } => {
                let mut session = GameSession::new(config.session());
                session.run_headless(script.as_ref(), *tick_limit);
                let report = render_headless_report(session.snapshot());
                Console::write(&report);
                ExitOutcome::Success
            }
            ExecutionMode::Interactive => {
                match term::run_interactive(config.session(), config.render_style()) {
                    Ok(()) => ExitOutcome::Success,
                    Err(msg) => {
                        Console::write_error_line(&format!("エラー: {msg}"));
                        ExitOutcome::Failure
                    }
                }
            }
        },
    }
}

fn app_main() -> i32 {
    run_app().code()
}

dotrs::entry!(app_main);
