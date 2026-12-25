use alloc::string::String;
use alloc::vec::Vec;
use dotrs::System::Diagnostics::Stopwatch;
use dotrs::System::{Random, TimeSpan};

use super::board::Direction;
use super::config::{CliFlag, DomainError};

/// 捕食した餌の累積数。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct ApplesEaten(u16);

impl ApplesEaten {
    pub const ZERO: Self = Self(0);
    pub const PER_SPEEDUP: u16 = 3;

    pub const fn increment(self) -> Self {
        Self(self.0.saturating_add(1))
    }

    pub const fn get(self) -> u16 {
        self.0
    }
}

/// スコア値オブジェクト。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Score(u32);

impl Score {
    pub const ZERO: Self = Self(0);
    pub const PER_APPLE: u32 = 10;

    pub const fn from_apples(apples: ApplesEaten) -> Self {
        Self((apples.get() as u32).saturating_mul(Self::PER_APPLE))
    }

    pub const fn get(self) -> u32 {
        self.0
    }
}

/// 速度段階値オブジェクト。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct SpeedLevel(u8);

impl SpeedLevel {
    pub const INITIAL: Self = Self(1);
    pub const MAX: Self = Self(10);

    pub const fn from_apples(apples: ApplesEaten) -> Self {
        let steps = match apples.get().checked_div(ApplesEaten::PER_SPEEDUP) {
            Some(v) => v,
            None => 0,
        };
        let steps_u8 = if steps > (Self::MAX.0 as u16) {
            Self::MAX.0
        } else {
            steps as u8
        };
        let raw = Self::INITIAL.0.saturating_add(steps_u8);
        if raw > Self::MAX.0 {
            Self::MAX
        } else {
            Self(raw)
        }
    }

    pub const fn get(self) -> u8 {
        self.0
    }
}

/// ティック間隔および入力ポーリング待機粒度（ミリ秒）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TickInterval(u16);

impl TickInterval {
    pub const INITIAL_MS: u16 = 140;
    pub const STEP_DECREMENT_MS: u16 = 10;
    pub const MIN_MS: u16 = 50;
    pub const POLL_SLEEP_MS: u16 = 5;
    pub const INITIAL: Self = Self(Self::INITIAL_MS);
    pub const POLL_SLEEP: Self = Self(Self::POLL_SLEEP_MS);

    pub const fn from_speed(level: SpeedLevel) -> Self {
        let steps = level.get().saturating_sub(SpeedLevel::INITIAL.get()) as u16;
        let dec = steps.saturating_mul(Self::STEP_DECREMENT_MS);
        let raw = Self::INITIAL_MS.saturating_sub(dec);
        if raw < Self::MIN_MS {
            Self(Self::MIN_MS)
        } else {
            Self(raw)
        }
    }

    pub const fn millis(self) -> u16 {
        self.0
    }

    pub const fn to_time_span(self) -> TimeSpan {
        TimeSpan::from_millis(self.0 as i64)
    }
}

/// 決定論的乱数シード。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RngSeed(u64);

impl RngSeed {
    pub const DEFAULT: Self = Self(0x5EED_5A4E_2026_0103);

    pub fn from_entropy() -> Self {
        let mut rng = Random::new();
        Self(rng.next_u64() ^ Stopwatch::get_timestamp())
    }

    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        let value = raw.parse::<u64>().map_err(|_| DomainError::InvalidNumber {
            option: CliFlag::SEED,
            raw: String::from(raw),
        })?;
        Ok(Self(value))
    }

    pub const fn get(self) -> u64 {
        self.0
    }
}

/// 経過ティック数。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct TickCount(u32);

impl TickCount {
    pub const ZERO: Self = Self(0);

    pub const fn increment(self) -> Self {
        Self(self.0.saturating_add(1))
    }

    pub const fn has_reached(self, limit: TickLimit) -> bool {
        self.0 >= limit.get()
    }

    pub const fn get(self) -> u32 {
        self.0
    }
}

/// ヘッドレス実行時の最大ティック数上限。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TickLimit(u32);

impl TickLimit {
    pub const MIN: u32 = 1;
    pub const MAX: u32 = 100_000;
    pub const DEFAULT: Self = Self(5_000);

    pub const fn create(value: u32) -> Result<Self, DomainError> {
        if value < Self::MIN || value > Self::MAX {
            Err(DomainError::TickLimitOutOfRange(value))
        } else {
            Ok(Self(value))
        }
    }

    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        let value = raw.parse::<u32>().map_err(|_| DomainError::InvalidNumber {
            option: CliFlag::MAX_TICKS,
            raw: String::from(raw),
        })?;
        Self::create(value)
    }

    pub const fn get(self) -> u32 {
        self.0
    }
}

/// ゲーム終了理由。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EndReason {
    Victory,
    WallCollision,
    SelfCollision,
    UserQuit,
    TickLimitReached,
    ScriptCompleted,
}

impl EndReason {
    pub const VICTORY_TAG: &'static str = "victory";
    pub const WALL_COLLISION_TAG: &'static str = "wall_collision";
    pub const SELF_COLLISION_TAG: &'static str = "self_collision";
    pub const USER_QUIT_TAG: &'static str = "user_quit";
    pub const TICK_LIMIT_REACHED_TAG: &'static str = "tick_limit_reached";
    pub const SCRIPT_COMPLETED_TAG: &'static str = "script_completed";

    pub const fn as_tag(self) -> &'static str {
        match self {
            Self::Victory => Self::VICTORY_TAG,
            Self::WallCollision => Self::WALL_COLLISION_TAG,
            Self::SelfCollision => Self::SELF_COLLISION_TAG,
            Self::UserQuit => Self::USER_QUIT_TAG,
            Self::TickLimitReached => Self::TICK_LIMIT_REACHED_TAG,
            Self::ScriptCompleted => Self::SCRIPT_COMPLETED_TAG,
        }
    }
}

/// ゲームの進行フェーズ。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlayPhase {
    Running,
    Paused,
    Ended(EndReason),
}

impl PlayPhase {
    pub const RUNNING_TAG: &'static str = "running";
    pub const PAUSED_TAG: &'static str = "paused";
    pub const ENDED_TAG: &'static str = "ended";

    pub const fn as_tag(self) -> &'static str {
        match self {
            Self::Running => Self::RUNNING_TAG,
            Self::Paused => Self::PAUSED_TAG,
            Self::Ended(_) => Self::ENDED_TAG,
        }
    }
}

/// 正規化されたプレイヤー操作コマンド。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlayerCommand {
    Turn(Direction),
    StayCourse,
    TogglePause,
    Restart,
    Quit,
}

/// スクリプトの 1 ステップ反復回数。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScriptRepeat(u16);

impl ScriptRepeat {
    pub const MIN: u16 = 1;
    pub const MAX: u16 = 1_000;
    pub const ONCE: Self = Self(1);

    pub const fn create(value: u16) -> Result<Self, DomainError> {
        if value < Self::MIN || value > Self::MAX {
            Err(DomainError::ScriptRepeatOutOfRange(value))
        } else {
            Ok(Self(value))
        }
    }

    pub const fn get(self) -> u16 {
        self.0
    }
}

/// スクリプトの 1 ステップ（反復回数＋コマンド）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScriptStep {
    repeat: ScriptRepeat,
    command: PlayerCommand,
}

impl ScriptStep {
    pub const fn repeat(self) -> ScriptRepeat {
        self.repeat
    }

    pub const fn command(self) -> PlayerCommand {
        self.command
    }
}

/// ヘッドレス検証用の操作列スクリプト。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InputScript {
    steps: Vec<ScriptStep>,
}

impl InputScript {
    pub const SEPARATOR: char = ',';
    pub const CMD_UP: char = 'U';
    pub const CMD_DOWN: char = 'D';
    pub const CMD_LEFT: char = 'L';
    pub const CMD_RIGHT: char = 'R';
    pub const CMD_WAIT: char = 'W';
    pub const CMD_PAUSE: char = 'P';
    pub const CMD_QUIT: char = 'Q';

    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Err(DomainError::EmptyScript);
        }
        let mut steps = Vec::new();
        for token_raw in trimmed.split(Self::SEPARATOR) {
            let token = token_raw.trim();
            if token.is_empty() {
                return Err(DomainError::InvalidScriptToken(String::from(token_raw)));
            }
            let step = parse_script_step(token)?;
            steps.push(step);
        }
        Ok(Self { steps })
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
    let mut count_str = String::new();
    while let Some(&ch) = chars.peek() {
        if ch.is_ascii_digit() {
            count_str.push(ch);
            let _ = chars.next();
        } else {
            break;
        }
    }
    let repeat = if count_str.is_empty() {
        ScriptRepeat::ONCE
    } else {
        let parsed = count_str
            .parse::<u16>()
            .map_err(|_| DomainError::InvalidScriptToken(String::from(token)))?;
        ScriptRepeat::create(parsed)?
    };
    let Some(cmd_char) = chars.next() else {
        return Err(DomainError::InvalidScriptToken(String::from(token)));
    };
    if chars.next().is_some() {
        return Err(DomainError::InvalidScriptToken(String::from(token)));
    }
    let command = match cmd_char {
        InputScript::CMD_UP => PlayerCommand::Turn(Direction::Up),
        InputScript::CMD_DOWN => PlayerCommand::Turn(Direction::Down),
        InputScript::CMD_LEFT => PlayerCommand::Turn(Direction::Left),
        InputScript::CMD_RIGHT => PlayerCommand::Turn(Direction::Right),
        InputScript::CMD_WAIT => PlayerCommand::StayCourse,
        InputScript::CMD_PAUSE => PlayerCommand::TogglePause,
        InputScript::CMD_QUIT => PlayerCommand::Quit,
        _ => return Err(DomainError::InvalidScriptToken(String::from(token))),
    };
    Ok(ScriptStep { repeat, command })
}

/// `InputScript` を 1 コマンドずつ展開するイテレータ。
pub struct ScriptCommandsIter<'a> {
    iter: core::slice::Iter<'a, ScriptStep>,
    current: Option<PlayerCommand>,
    remaining: u16,
}

impl Iterator for ScriptCommandsIter<'_> {
    type Item = PlayerCommand;

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            if self.remaining > 0 {
                self.remaining = self.remaining.saturating_sub(1);
                return self.current;
            }
            let step = self.iter.next()?;
            self.current = Some(step.command());
            self.remaining = step.repeat().get();
        }
    }
}
