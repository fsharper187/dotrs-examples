use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use core::fmt;

use super::rules::{GameMode, RngSeed, SpeedLevel, TargetLines, TickLimit};
use super::space::{BoardHeight, BoardSize, BoardWidth};

/// 描画スタイル。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RenderStyle {
    AnsiColor,
    PlainAscii,
}

/// 描画文字・ANSI 配色・ヘッドレス出力キー名の定数群。
pub struct GlyphPalette;

impl GlyphPalette {
    pub const WALL_LEFT: &'static str = "<!";
    pub const WALL_RIGHT: &'static str = "!>";
    pub const FLOOR_CELL: &'static str = "==";
    pub const EMPTY_ASCII: &'static str = "..";
    pub const EMPTY_COLOR: &'static str = " .";
    pub const GHOST_CELL: &'static str = "::";
    pub const COLOR_CELL: &'static str = "[]";
    pub const BOARD_DIM_SEP: char = 'x';
    pub const NEWLINE: char = '\n';
    pub const NONE_TAG: &'static str = "None";

    pub const ANSI_HOME: &'static str = "\x1b[H";
    pub const ANSI_CLEAR_EOL: &'static str = "\x1b[K";
    pub const ANSI_RESET: &'static str = "\x1b[0m";
    pub const ANSI_WALL: &'static str = "\x1b[90m";
    pub const ANSI_GHOST: &'static str = "\x1b[2;37m";
    pub const ANSI_HUD: &'static str = "\x1b[1;36m";

    pub const ANSI_I: &'static str = "\x1b[96m";
    pub const ANSI_O: &'static str = "\x1b[93m";
    pub const ANSI_T: &'static str = "\x1b[95m";
    pub const ANSI_S: &'static str = "\x1b[92m";
    pub const ANSI_Z: &'static str = "\x1b[91m";
    pub const ANSI_J: &'static str = "\x1b[94m";
    pub const ANSI_L: &'static str = "\x1b[33m";

    pub const KEY_PHASE: &'static str = "phase";
    pub const KEY_REASON: &'static str = "reason";
    pub const KEY_MODE: &'static str = "mode";
    pub const KEY_SIZE: &'static str = "size";
    pub const KEY_SCORE: &'static str = "score";
    pub const KEY_LINES: &'static str = "lines";
    pub const KEY_LEVEL: &'static str = "level";
    pub const KEY_TICKS: &'static str = "ticks";
    pub const KEY_HOLD: &'static str = "hold";
    pub const KEY_NEXT: &'static str = "next";
    pub const KEY_B2B: &'static str = "b2b";
    pub const KEY_COMBO: &'static str = "combo";
    pub const KEY_BOARD_HEADER: &'static str = "board:";
    pub const KV_SEP: char = '=';
    pub const LIST_SEP: char = ',';

    pub const GUIDE_LINE_1: &'static str = "操作: ←→/AD 移動  ↑XW 右回転  Z 左回転";
    pub const GUIDE_LINE_2: &'static str = "      ↓/S 軟落下  Space 即落下  C ホールド";
    pub const GUIDE_LINE_3: &'static str = "      P 一時停止  R 再開始  Q/Esc 終了";
}

/// 対話・ヘッドレス共通の正規化コマンド。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlayerCommand {
    MoveLeft,
    MoveRight,
    RotateCw,
    RotateCcw,
    SoftDrop,
    HardDrop,
    Hold,
    WaitTick,
    TogglePause,
    Restart,
    Quit,
}

/// ヘッドレススクリプトの 1 命令。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScriptCommand {
    MoveLeft,
    MoveRight,
    RotateCw,
    RotateCcw,
    SoftDrop,
    HardDrop,
    Hold,
    WaitTick,
    TogglePause,
    Quit,
}

impl ScriptCommand {
    pub const fn to_player_command(self) -> PlayerCommand {
        match self {
            Self::MoveLeft => PlayerCommand::MoveLeft,
            Self::MoveRight => PlayerCommand::MoveRight,
            Self::RotateCw => PlayerCommand::RotateCw,
            Self::RotateCcw => PlayerCommand::RotateCcw,
            Self::SoftDrop => PlayerCommand::SoftDrop,
            Self::HardDrop => PlayerCommand::HardDrop,
            Self::Hold => PlayerCommand::Hold,
            Self::WaitTick => PlayerCommand::WaitTick,
            Self::TogglePause => PlayerCommand::TogglePause,
            Self::Quit => PlayerCommand::Quit,
        }
    }
}

/// スクリプト命令の反復回数（`MIN..=MAX`）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScriptRepeat(u16);

impl ScriptRepeat {
    pub const MIN: u16 = 1;
    pub const MAX: u16 = 10_000;
    pub const ONCE: Self = Self(1);

    pub const fn create(value: u16) -> Result<Self, DomainError> {
        if value < Self::MIN || value > Self::MAX {
            Err(DomainError::ScriptRepeatOutOfRange(value))
        } else {
            Ok(Self(value))
        }
    }

    const fn get(self) -> u16 {
        self.0
    }
}

/// スクリプトの 1 ステップ。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScriptStep {
    repeat: ScriptRepeat,
    command: ScriptCommand,
}

/// ヘッドレス検証用の操作スクリプト。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InputScript {
    steps: Vec<ScriptStep>,
}

impl InputScript {
    pub const SEPARATOR: char = ',';
    pub const CMD_LEFT: char = 'L';
    pub const CMD_RIGHT: char = 'R';
    pub const CMD_ROTATE_CW: char = 'C';
    pub const CMD_ROTATE_CCW: char = 'Z';
    pub const CMD_SOFT_DROP: char = 'D';
    pub const CMD_HARD_DROP: char = 'H';
    pub const CMD_HOLD: char = 'S';
    pub const CMD_WAIT: char = 'W';
    pub const CMD_PAUSE: char = 'P';
    pub const CMD_QUIT: char = 'Q';

    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Ok(Self { steps: Vec::new() });
        }
        let mut steps = Vec::new();
        for token_raw in trimmed.split(Self::SEPARATOR) {
            let token = token_raw.trim();
            if token.is_empty() {
                return Err(DomainError::InvalidScriptToken(String::from(token_raw)));
            }
            steps.push(parse_script_step(token)?);
        }
        Ok(Self { steps })
    }

    pub fn is_empty(&self) -> bool {
        self.steps.is_empty()
    }

    pub fn commands(&self) -> ScriptCommandsIter<'_> {
        ScriptCommandsIter {
            iter: self.steps.iter(),
            current: None,
            remaining: 0,
        }
    }
}

fn parse_script_step(token: &str) -> Result<ScriptStep, DomainError> {
    let mut chars = token.chars().peekable();
    let mut digits = String::new();
    while let Some(&ch) = chars.peek() {
        if ch.is_ascii_digit() {
            digits.push(ch);
            let _ = chars.next();
        } else {
            break;
        }
    }
    let repeat = if digits.is_empty() {
        ScriptRepeat::ONCE
    } else {
        let value = digits
            .parse::<u16>()
            .map_err(|_| DomainError::InvalidScriptToken(String::from(token)))?;
        ScriptRepeat::create(value)?
    };
    let Some(cmd_char) = chars.next() else {
        return Err(DomainError::InvalidScriptToken(String::from(token)));
    };
    if chars.next().is_some() {
        return Err(DomainError::InvalidScriptToken(String::from(token)));
    }
    let command = match cmd_char {
        InputScript::CMD_LEFT => ScriptCommand::MoveLeft,
        InputScript::CMD_RIGHT => ScriptCommand::MoveRight,
        InputScript::CMD_ROTATE_CW => ScriptCommand::RotateCw,
        InputScript::CMD_ROTATE_CCW => ScriptCommand::RotateCcw,
        InputScript::CMD_SOFT_DROP => ScriptCommand::SoftDrop,
        InputScript::CMD_HARD_DROP => ScriptCommand::HardDrop,
        InputScript::CMD_HOLD => ScriptCommand::Hold,
        InputScript::CMD_WAIT => ScriptCommand::WaitTick,
        InputScript::CMD_PAUSE => ScriptCommand::TogglePause,
        InputScript::CMD_QUIT => ScriptCommand::Quit,
        _ => return Err(DomainError::InvalidScriptToken(String::from(token))),
    };
    Ok(ScriptStep { repeat, command })
}

/// スクリプト命令列イテレータ。
pub struct ScriptCommandsIter<'a> {
    iter: core::slice::Iter<'a, ScriptStep>,
    current: Option<ScriptCommand>,
    remaining: u16,
}

impl Iterator for ScriptCommandsIter<'_> {
    type Item = ScriptCommand;

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            if self.remaining > 0 {
                self.remaining = self.remaining.saturating_sub(1);
                return self.current;
            }
            let step = self.iter.next()?;
            self.current = Some(step.command);
            self.remaining = step.repeat.get();
        }
    }
}

/// CLI フラグ定数群。
pub struct CliFlag;

impl CliFlag {
    pub const HELP_SHORT: &'static str = "-h";
    pub const HELP_LONG: &'static str = "--help";
    pub const WIDTH: &'static str = "--width";
    pub const HEIGHT: &'static str = "--height";
    pub const LEVEL: &'static str = "--level";
    pub const SPRINT: &'static str = "--sprint";
    pub const SEED: &'static str = "--seed";
    pub const ASCII: &'static str = "--ascii";
    pub const HEADLESS: &'static str = "--headless";
    pub const SCRIPT: &'static str = "--script";
    pub const MAX_TICKS: &'static str = "--max-ticks";
}

/// セッション設定。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SessionConfig {
    board_size: BoardSize,
    mode: GameMode,
    start_level: SpeedLevel,
    seed: RngSeed,
}

impl SessionConfig {
    pub const fn new(
        board_size: BoardSize,
        mode: GameMode,
        start_level: SpeedLevel,
        seed: RngSeed,
    ) -> Self {
        Self {
            board_size,
            mode,
            start_level,
            seed,
        }
    }

    pub const fn board_size(self) -> BoardSize {
        self.board_size
    }

    pub const fn mode(self) -> GameMode {
        self.mode
    }

    pub const fn start_level(self) -> SpeedLevel {
        self.start_level
    }

    pub const fn seed(self) -> RngSeed {
        self.seed
    }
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
    LevelOutOfRange(u8),
    TargetLinesOutOfRange(u16),
    TickLimitOutOfRange(u32),
    ScriptRepeatOutOfRange(u16),
    InvalidNumber { option: &'static str, raw: String },
    MissingOptionValue(&'static str),
    UnknownFlag(String),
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
            Self::LevelOutOfRange(v) => format!(
                "開始レベルが範囲外です: {v}（許可範囲: {}..={}）",
                SpeedLevel::MIN,
                SpeedLevel::MAX
            ),
            Self::TargetLinesOutOfRange(v) => format!(
                "Sprint 目標ライン数が範囲外です: {v}（許可範囲: {}..={}）",
                TargetLines::MIN,
                TargetLines::MAX
            ),
            Self::TickLimitOutOfRange(v) => format!(
                "最大ティック数が範囲外です: {v}（許可範囲: {}..={}）",
                TickLimit::MIN,
                TickLimit::MAX
            ),
            Self::ScriptRepeatOutOfRange(v) => format!(
                "スクリプト反復回数が範囲外です: {v}（許可範囲: {}..={}）",
                ScriptRepeat::MIN,
                ScriptRepeat::MAX
            ),
            Self::InvalidNumber { option, raw } => {
                format!("{option} の数値が不正です: '{raw}'")
            }
            Self::MissingOptionValue(option) => format!("{option} の値が指定されていません"),
            Self::UnknownFlag(flag) => format!("不明なオプションです: '{flag}'"),
            Self::InvalidScriptToken(tok) => {
                format!("不正なスクリプト命令です: '{tok}'")
            }
        };
        f.write_str(&msg)
    }
}
