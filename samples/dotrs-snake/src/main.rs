#![no_std]
#![no_main]
#![forbid(unsafe_code)]
#![allow(non_snake_case)]
#![windows_subsystem = "console"]

extern crate alloc;

mod domain;
mod game;
mod render;
mod term;

use alloc::format;
use dotrs::System::{Console, Environment};

use crate::domain::{
    AppConfig, BoardHeight, BoardSize, BoardWidth, CliFlag, DomainError, ExecutionMode,
    ExitOutcome, InputScript, RenderStyle, RngSeed, SessionConfig, TickLimit, WallRule,
};
use crate::game::GameSession;
use crate::render::render_headless_report;

enum CliAction {
    ShowHelp,
    Run(AppConfig),
}

fn print_help() {
    Console::write_line("dotrs-snake - 仕様駆動＋DDD 値オブジェクト設計スネークゲーム");
    Console::write_line("");
    Console::write_line("使い方: dotrs-snake [オプション]");
    Console::write_line("");
    Console::write_line("オプション:");
    Console::write_line("  -h, --help                 このヘルプを表示して終了します");
    Console::write_line("  --width <6..60>            盤面の幅（既定: 20）");
    Console::write_line("  --height <6..60>           盤面の高さ（既定: 15）");
    Console::write_line("  --seed <u64>               決定論的乱数シード（10 進整数）");
    Console::write_line("  --wrap                     外周通過時に反対端へワープします");
    Console::write_line("  --ascii                    ANSI カラーを使わないプレーン ASCII 描画");
    Console::write_line("  --headless                 端末制御なしで実行しサマリと最終盤面を出力");
    Console::write_line(
        "  --script <SEQ>             操作列を実行（例: 3R,2D,L,U。ヘッドレス暗黙有効）",
    );
    Console::write_line(
        "  --max-ticks <1..100000>    ヘッドレス実行時の最大ティック数（既定: 5000）",
    );
    Console::write_line("");
    Console::write_line("対話キー操作: 矢印 / WASD 移動, P 一時停止, R リスタート, Q / Esc 終了");
}

fn parse_cli() -> Result<CliAction, DomainError> {
    let mut width = BoardWidth::DEFAULT;
    let mut height = BoardHeight::DEFAULT;
    let mut explicit_seed: Option<RngSeed> = None;
    let mut wall_rule = WallRule::Solid;
    let mut render_style = RenderStyle::AnsiColor;
    let mut headless_requested = HeadlessFlag::Disabled;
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
            CliFlag::SEED => {
                let raw = args
                    .next()
                    .ok_or(DomainError::MissingOptionValue(CliFlag::SEED))?;
                explicit_seed = Some(RngSeed::parse(&raw)?);
            }
            CliFlag::WRAP => {
                wall_rule = WallRule::Wrap;
            }
            CliFlag::ASCII => {
                render_style = RenderStyle::PlainAscii;
            }
            CliFlag::HEADLESS => {
                headless_requested = HeadlessFlag::Enabled;
            }
            CliFlag::SCRIPT => {
                let raw = args
                    .next()
                    .ok_or(DomainError::MissingOptionValue(CliFlag::SCRIPT))?;
                script = Some(InputScript::parse(&raw)?);
                headless_requested = HeadlessFlag::Enabled;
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
        None => match headless_requested {
            HeadlessFlag::Enabled => RngSeed::DEFAULT,
            HeadlessFlag::Disabled => RngSeed::from_entropy(),
        },
    };
    let mode = match headless_requested {
        HeadlessFlag::Enabled => ExecutionMode::Headless { script, tick_limit },
        HeadlessFlag::Disabled => ExecutionMode::Interactive,
    };
    let session = SessionConfig::new(BoardSize::new(width, height), wall_rule, seed);
    Ok(CliAction::Run(AppConfig::new(session, render_style, mode)))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum HeadlessFlag {
    Disabled,
    Enabled,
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
