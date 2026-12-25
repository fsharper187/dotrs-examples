use alloc::format;
use alloc::string::String;
use dotrs::System::Diagnostics::{ShutdownSignal, Stopwatch};
use dotrs::System::{Console, KeyCode, KeyEvent, KeyModifiers};

use crate::domain::{
    EndReason, FrameInterval, PlayPhase, PlayerCommand, RenderStyle, SessionConfig,
};
use crate::game::GameSession;
use crate::render::render_interactive_frame;

struct TerminalSessionGuard;

impl TerminalSessionGuard {
    fn enter(style: RenderStyle) -> Self {
        if matches!(style, RenderStyle::AnsiColor) {
            let _ = Console::enable_virtual_terminal();
        }
        Console::enter_alternate_screen();
        Console::set_cursor_visible(false);
        Console::clear_screen();
        let _ = Console::flush();
        Self
    }
}

impl Drop for TerminalSessionGuard {
    fn drop(&mut self) {
        Console::reset_color();
        Console::set_cursor_visible(true);
        Console::leave_alternate_screen();
        let _ = Console::flush();
    }
}

/// 対話端末でゲームループを実行する。非対話環境ではパニックせずエラーを返す。
pub fn run_interactive(config: SessionConfig, style: RenderStyle) -> Result<(), String> {
    if !Console::is_terminal() {
        return Err(String::from(
            "対話端末（TTY）が検出できませんでした。非対話環境では --headless または対話端末で実行してください。",
        ));
    }

    if let Err(err) = ShutdownSignal::install() {
        return Err(format!("終了シグナルハンドラの登録に失敗しました: {err}"));
    }

    let _raw_guard = Console::enable_raw_mode()
        .map_err(|err| format!("Raw モードの有効化に失敗しました: {err}"))?;
    let _screen_guard = TerminalSessionGuard::enter(style);

    let mut session = GameSession::new(config);
    let mut clock = Stopwatch::start_new();

    draw_frame(&session, style);

    while !ShutdownSignal::is_requested() {
        if let Some(ev) = Console::poll_key(FrameInterval::poll_span())
            .map_err(|err| format!("キー入力の待機に失敗しました: {err}"))?
            && let Some(cmd) = map_key_event(ev)
        {
            let was_restart = cmd == PlayerCommand::Restart;
            session.apply_command(cmd);
            if was_restart {
                clock.restart();
            }
            if session.phase() == PlayPhase::Ended(EndReason::UserQuit) {
                break;
            }
            draw_frame(&session, style);
        }

        if session.phase() == PlayPhase::Running && clock.elapsed_millis() >= FrameInterval::BASE_MS
        {
            clock.restart();
            session.advance_tick();
            draw_frame(&session, style);
        }
    }

    Ok(())
}

fn draw_frame(session: &GameSession, style: RenderStyle) {
    let frame = render_interactive_frame(session.snapshot(), style);
    Console::write(&frame);
    let _ = Console::flush();
}

fn map_key_event(ev: KeyEvent) -> Option<PlayerCommand> {
    if ev.modifiers.contains(KeyModifiers::CONTROL) && matches!(ev.code, KeyCode::Char('c' | 'C')) {
        return Some(PlayerCommand::Quit);
    }
    match ev.code {
        KeyCode::Left | KeyCode::Char('a' | 'A') => Some(PlayerCommand::MoveLeft),
        KeyCode::Right | KeyCode::Char('d' | 'D') => Some(PlayerCommand::MoveRight),
        KeyCode::Down | KeyCode::Char('s' | 'S') => Some(PlayerCommand::SoftDrop),
        KeyCode::Char(' ') => Some(PlayerCommand::HardDrop),
        KeyCode::Up | KeyCode::Char('x' | 'X' | 'w' | 'W') => Some(PlayerCommand::RotateCw),
        KeyCode::Char('z' | 'Z') => Some(PlayerCommand::RotateCcw),
        KeyCode::Char('c' | 'C') => Some(PlayerCommand::Hold),
        KeyCode::Char('p' | 'P') => Some(PlayerCommand::TogglePause),
        KeyCode::Char('r' | 'R') => Some(PlayerCommand::Restart),
        KeyCode::Char('q' | 'Q') | KeyCode::Escape => Some(PlayerCommand::Quit),
        _ => None,
    }
}
