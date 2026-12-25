use alloc::string::String;
use core::fmt::Write as _;

use crate::domain::{CellPos, FoodState, GlyphPalette, PlayPhase, RenderStyle, SnakeSegmentRole};
use crate::game::GameSnapshot;

/// ヘッドレス実行結果の固定順サマリと最終盤面文字列を組み立てる。
pub fn render_headless_report(snapshot: GameSnapshot<'_>) -> String {
    let mut out = String::new();
    let phase = snapshot.phase();
    let size = snapshot.board_size();

    let _ = writeln!(
        out,
        "{}{}{}",
        GlyphPalette::KEY_PHASE,
        GlyphPalette::KV_SEP,
        phase.as_tag()
    );
    if let PlayPhase::Ended(reason) = phase {
        let _ = writeln!(
            out,
            "{}{}{}",
            GlyphPalette::KEY_REASON,
            GlyphPalette::KV_SEP,
            reason.as_tag()
        );
    }
    let _ = writeln!(
        out,
        "{}{}{}",
        GlyphPalette::KEY_SCORE,
        GlyphPalette::KV_SEP,
        snapshot.score().get()
    );
    let _ = writeln!(
        out,
        "{}{}{}",
        GlyphPalette::KEY_APPLES,
        GlyphPalette::KV_SEP,
        snapshot.apples().get()
    );
    let _ = writeln!(
        out,
        "{}{}{}",
        GlyphPalette::KEY_LENGTH,
        GlyphPalette::KV_SEP,
        snapshot.length().get()
    );
    let _ = writeln!(
        out,
        "{}{}{}",
        GlyphPalette::KEY_SPEED_LEVEL,
        GlyphPalette::KV_SEP,
        snapshot.speed().get()
    );
    let _ = writeln!(
        out,
        "{}{}{}",
        GlyphPalette::KEY_INTERVAL_MS,
        GlyphPalette::KV_SEP,
        snapshot.interval().millis()
    );
    let _ = writeln!(
        out,
        "{}{}{}",
        GlyphPalette::KEY_TICKS,
        GlyphPalette::KV_SEP,
        snapshot.ticks().get()
    );
    let _ = writeln!(
        out,
        "{}{}{}{}{}",
        GlyphPalette::KEY_BOARD,
        GlyphPalette::KV_SEP,
        size.width().get(),
        GlyphPalette::BOARD_DIM_SEP,
        size.height().get()
    );
    let _ = writeln!(
        out,
        "{}{}{}",
        GlyphPalette::KEY_WALL,
        GlyphPalette::KV_SEP,
        snapshot.wall_rule().as_tag()
    );

    write_board(&mut out, snapshot, RenderStyle::PlainAscii);
    out
}

/// 対話モード向けの 1 フレーム文字列を一括組み立てする。
pub fn render_interactive_frame(snapshot: GameSnapshot<'_>, style: RenderStyle) -> String {
    let mut out = String::new();
    let use_ansi = matches!(style, RenderStyle::AnsiColor);
    if use_ansi {
        out.push_str(GlyphPalette::ANSI_HOME);
        out.push_str(GlyphPalette::ANSI_HUD);
    }

    let phase_label = match snapshot.phase() {
        PlayPhase::Running => GlyphPalette::LABEL_STATUS_RUNNING,
        PlayPhase::Paused => GlyphPalette::LABEL_STATUS_PAUSED,
        PlayPhase::Ended(_) => GlyphPalette::LABEL_STATUS_ENDED,
    };
    let _ = write!(
        out,
        "dotrs-snake | 状態: {phase_label} | {}={} {}={} {}={} {}={} {}={}",
        GlyphPalette::KEY_SCORE,
        snapshot.score().get(),
        GlyphPalette::KEY_APPLES,
        snapshot.apples().get(),
        GlyphPalette::KEY_LENGTH,
        snapshot.length().get(),
        GlyphPalette::KEY_SPEED_LEVEL,
        snapshot.speed().get(),
        GlyphPalette::KEY_WALL,
        snapshot.wall_rule().as_tag()
    );
    if let PlayPhase::Ended(reason) = snapshot.phase() {
        let _ = write!(out, " ({})", reason.as_tag());
    }
    if use_ansi {
        out.push_str(GlyphPalette::ANSI_RESET);
        out.push_str(GlyphPalette::ANSI_CLEAR_EOL);
    }
    out.push(GlyphPalette::NEWLINE);

    write_board(&mut out, snapshot, style);

    out.push_str(GlyphPalette::GUIDE_TEXT);
    if use_ansi {
        out.push_str(GlyphPalette::ANSI_CLEAR_EOL);
    }
    out.push(GlyphPalette::NEWLINE);
    out
}

fn write_board(out: &mut String, snapshot: GameSnapshot<'_>, style: RenderStyle) {
    let size = snapshot.board_size();
    let use_ansi = matches!(style, RenderStyle::AnsiColor);
    write_horizontal_border(out, size.width().get(), use_ansi);

    for row in size.rows() {
        push_wall_char(out, GlyphPalette::VERTICAL_WALL, use_ansi);
        for col in size.cols() {
            let pos = CellPos::new(col, row);
            write_cell(out, snapshot, pos, use_ansi);
        }
        push_wall_char(out, GlyphPalette::VERTICAL_WALL, use_ansi);
        if use_ansi {
            out.push_str(GlyphPalette::ANSI_CLEAR_EOL);
        }
        out.push(GlyphPalette::NEWLINE);
    }

    write_horizontal_border(out, size.width().get(), use_ansi);
}

fn write_horizontal_border(out: &mut String, width: u16, use_ansi: bool) {
    if use_ansi {
        out.push_str(GlyphPalette::ANSI_WALL);
    }
    out.push(GlyphPalette::CORNER);
    for _ in 0..width {
        out.push(GlyphPalette::HORIZONTAL_WALL);
    }
    out.push(GlyphPalette::CORNER);
    if use_ansi {
        out.push_str(GlyphPalette::ANSI_RESET);
        out.push_str(GlyphPalette::ANSI_CLEAR_EOL);
    }
    out.push(GlyphPalette::NEWLINE);
}

fn push_wall_char(out: &mut String, ch: char, use_ansi: bool) {
    if use_ansi {
        out.push_str(GlyphPalette::ANSI_WALL);
        out.push(ch);
        out.push_str(GlyphPalette::ANSI_RESET);
    } else {
        out.push(ch);
    }
}

fn write_cell(out: &mut String, snapshot: GameSnapshot<'_>, pos: CellPos, use_ansi: bool) {
    if let Some(role) = snapshot.snake_role_at(pos) {
        let (ansi, glyph) = match role {
            SnakeSegmentRole::Head => (GlyphPalette::ANSI_HEAD, GlyphPalette::HEAD),
            SnakeSegmentRole::Body => (GlyphPalette::ANSI_BODY, GlyphPalette::BODY),
        };
        if use_ansi {
            out.push_str(ansi);
            out.push(glyph);
            out.push_str(GlyphPalette::ANSI_RESET);
        } else {
            out.push(glyph);
        }
        return;
    }

    if matches!(snapshot.food(), FoodState::Placed(food_pos) if food_pos == pos) {
        if use_ansi {
            out.push_str(GlyphPalette::ANSI_FOOD);
            out.push(GlyphPalette::FOOD);
            out.push_str(GlyphPalette::ANSI_RESET);
        } else {
            out.push(GlyphPalette::FOOD);
        }
        return;
    }

    out.push(GlyphPalette::EMPTY);
}
