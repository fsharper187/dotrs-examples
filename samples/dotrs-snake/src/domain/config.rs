use alloc::format;
use alloc::string::String;
use core::fmt;

use super::board::{BoardHeight, BoardSize, BoardWidth, WallRule};
use super::scoring::{InputScript, RngSeed, ScriptRepeat, TickLimit};

/// 描画スタイル。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RenderStyle {
    AnsiColor,
    PlainAscii,
}

/// 描画記号・ANSI エスケープ・ヘッドレス出力キー名の定数群。
pub struct GlyphPalette;

impl GlyphPalette {
    pub const CORNER: char = '+';
    pub const HORIZONTAL_WALL: char = '-';
    pub const VERTICAL_WALL: char = '|';
    pub const HEAD: char = '@';
    pub const BODY: char = 'o';
    pub const FOOD: char = '*';
    pub const EMPTY: char = ' ';
    pub const NEWLINE: char = '\n';

    pub const ANSI_HOME: &'static str = "\x1b[H";
    pub const ANSI_CLEAR_EOL: &'static str = "\x1b[K";
    pub const ANSI_RESET: &'static str = "\x1b[0m";
    pub const ANSI_HEAD: &'static str = "\x1b[1;32m";
    pub const ANSI_BODY: &'static str = "\x1b[32m";
    pub const ANSI_FOOD: &'static str = "\x1b[1;31m";
    pub const ANSI_WALL: &'static str = "\x1b[90m";
    pub const ANSI_HUD: &'static str = "\x1b[1;36m";

    pub const KEY_PHASE: &'static str = "phase";
    pub const KEY_REASON: &'static str = "reason";
    pub const KEY_SCORE: &'static str = "score";
    pub const KEY_APPLES: &'static str = "apples";
    pub const KEY_LENGTH: &'static str = "length";
    pub const KEY_SPEED_LEVEL: &'static str = "speed_level";
    pub const KEY_INTERVAL_MS: &'static str = "interval_ms";
    pub const KEY_TICKS: &'static str = "ticks";
    pub const KEY_BOARD: &'static str = "board";
    pub const KEY_WALL: &'static str = "wall";
    pub const BOARD_DIM_SEP: char = 'x';
    pub const KV_SEP: char = '=';

    pub const GUIDE_TEXT: &'static str =
        "操作: 矢印 / WASD 移動 | P 一時停止 | R リスタート | Q / Esc 終了";
    pub const LABEL_STATUS_RUNNING: &'static str = "進行中";
    pub const LABEL_STATUS_PAUSED: &'static str = "一時停止";
    pub const LABEL_STATUS_ENDED: &'static str = "終了";
}

/// CLI フラグ定数群。
pub struct CliFlag;

impl CliFlag {
    pub const HELP_SHORT: &'static str = "-h";
    pub const HELP_LONG: &'static str = "--help";
    pub const WIDTH: &'static str = "--width";
    pub const HEIGHT: &'static str = "--height";
    pub const SEED: &'static str = "--seed";
    pub const WRAP: &'static str = "--wrap";
    pub const ASCII: &'static str = "--ascii";
    pub const HEADLESS: &'static str = "--headless";
    pub const SCRIPT: &'static str = "--script";
    pub const MAX_TICKS: &'static str = "--max-ticks";
}

/// 実行モード。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ExecutionMode {
    Interactive,
    Headless {
        script: Option<InputScript>,
        tick_limit: TickLimit,
    },
}

/// セッション設定。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SessionConfig {
    board_size: BoardSize,
    wall_rule: WallRule,
    seed: RngSeed,
}

impl SessionConfig {
    pub const fn new(board_size: BoardSize, wall_rule: WallRule, seed: RngSeed) -> Self {
        Self {
            board_size,
            wall_rule,
            seed,
        }
    }

    pub const fn board_size(self) -> BoardSize {
        self.board_size
    }

    pub const fn wall_rule(self) -> WallRule {
        self.wall_rule
    }

    pub const fn seed(self) -> RngSeed {
        self.seed
    }
}

/// アプリケーション起動設定。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppConfig {
    session: SessionConfig,
    render_style: RenderStyle,
    mode: ExecutionMode,
}

impl AppConfig {
    pub const fn new(
        session: SessionConfig,
        render_style: RenderStyle,
        mode: ExecutionMode,
    ) -> Self {
        Self {
            session,
            render_style,
            mode,
        }
    }

    pub const fn session(&self) -> SessionConfig {
        self.session
    }

    pub const fn render_style(&self) -> RenderStyle {
        self.render_style
    }

    pub const fn mode(&self) -> &ExecutionMode {
        &self.mode
    }
}

/// プロセス終了結果。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExitOutcome {
    Success,
    Failure,
}

impl ExitOutcome {
    pub const CODE_SUCCESS: i32 = 0;
    pub const CODE_FAILURE: i32 = 1;

    pub const fn code(self) -> i32 {
        match self {
            Self::Success => Self::CODE_SUCCESS,
            Self::Failure => Self::CODE_FAILURE,
        }
    }
}

/// ドメインおよび CLI 検証エラー。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DomainError {
    WidthOutOfRange(u16),
    HeightOutOfRange(u16),
    TickLimitOutOfRange(u32),
    ScriptRepeatOutOfRange(u16),
    InvalidNumber { option: &'static str, raw: String },
    MissingOptionValue(&'static str),
    UnknownFlag(String),
    EmptyScript,
    InvalidScriptToken(String),
}

impl fmt::Display for DomainError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let msg = match self {
            Self::WidthOutOfRange(v) => format!(
                "盤面の幅が範囲外です: {v}（許可範囲: {}..={}）",
                BoardWidth::MIN,
                BoardWidth::MAX
            ),
            Self::HeightOutOfRange(v) => format!(
                "盤面の高さが範囲外です: {v}（許可範囲: {}..={}）",
                BoardHeight::MIN,
                BoardHeight::MAX
            ),
            Self::TickLimitOutOfRange(v) => format!(
                "最大ティック数が範囲外です: {v}（許可範囲: {}..={}）",
                TickLimit::MIN,
                TickLimit::MAX
            ),
            Self::ScriptRepeatOutOfRange(v) => format!(
                "スクリプトの反復回数が範囲外です: {v}（許可範囲: {}..={}）",
                ScriptRepeat::MIN,
                ScriptRepeat::MAX
            ),
            Self::InvalidNumber { option, raw } => {
                format!("{option} の数値が不正です: '{raw}'")
            }
            Self::MissingOptionValue(option) => format!("{option} の値が指定されていません"),
            Self::UnknownFlag(flag) => format!("不明なオプションです: '{flag}'"),
            Self::EmptyScript => String::from("--script に空文字列は指定できません"),
            Self::InvalidScriptToken(tok) => {
                format!("不正なスクリプトステップです: '{tok}'")
            }
        };
        f.write_str(&msg)
    }
}
