use alloc::format;
use alloc::string::String;
use dotrs::System::Diagnostics::{ShutdownSignal, Stopwatch};
use dotrs::System::{Console, KeyCode, KeyEvent, KeyModifiers};

use crate::domain::{
    Direction, EndReason, PlayPhase, PlayerCommand, RenderStyle, SessionConfig, TickInterval,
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

/// 対話端末でゲームループを実行する。非対話環境ではパニックせずエラーメッセージを返す。
pub fn run_interactive(config: SessionConfig, style: RenderStyle) -> Result<(), String> {
    if !Console::is_terminal() {
        return Err(String::from(
            "対話端末（TTY）が検出できませんでした。非対話環境では --headless または --script を指定してください。",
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
        if let Some(ev) = Console::poll_key(TickInterval::POLL_SLEEP.to_time_span())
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

        if session.phase() == PlayPhase::Running {
            let interval_ms = session.interval().millis() as i64;
            if clock.elapsed_millis() >= interval_ms {
                clock.restart();
                session.advance_tick();
                draw_frame(&session, style);
            }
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
        KeyCode::Up | KeyCode::Char('w' | 'W') => Some(PlayerCommand::Turn(Direction::Up)),
        KeyCode::Down | KeyCode::Char('s' | 'S') => Some(PlayerCommand::Turn(Direction::Down)),
        KeyCode::Left | KeyCode::Char('a' | 'A') => Some(PlayerCommand::Turn(Direction::Left)),
        KeyCode::Right | KeyCode::Char('d' | 'D') => Some(PlayerCommand::Turn(Direction::Right)),
        KeyCode::Char('p' | 'P') => Some(PlayerCommand::TogglePause),
        KeyCode::Char('r' | 'R') => Some(PlayerCommand::Restart),
        KeyCode::Char('q' | 'Q') | KeyCode::Escape => Some(PlayerCommand::Quit),
        _ => None,
    }
}
