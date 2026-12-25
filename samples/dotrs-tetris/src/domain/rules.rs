use alloc::string::String;
use core::fmt;
use dotrs::System::Diagnostics::Stopwatch;
use dotrs::System::{Random, TimeSpan};

use super::config::{CliFlag, DomainError};
use super::space::{AnchorPos, DropDistance, VerticalProgress};
use crate::piece::TetrominoKind;

/// Sprint モードの目標ライン数（`MIN..=MAX`）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct TargetLines(u16);

impl TargetLines {
    pub const MIN: u16 = 1;
    pub const MAX: u16 = 999;

    pub const fn create(value: u16) -> Result<Self, DomainError> {
        if value < Self::MIN || value > Self::MAX {
            Err(DomainError::TargetLinesOutOfRange(value))
        } else {
            Ok(Self(value))
        }
    }

    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        let value = raw.parse::<u16>().map_err(|_| DomainError::InvalidNumber {
            option: CliFlag::SPRINT,
            raw: String::from(raw),
        })?;
        Self::create(value)
    }

    const fn get(self) -> u16 {
        self.0
    }
}

impl fmt::Display for TargetLines {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// ゲームモード。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GameMode {
    Marathon,
    Sprint(TargetLines),
}

impl GameMode {
    pub const MARATHON_TAG: &'static str = "Marathon";
    pub const SPRINT_TAG: &'static str = "Sprint";

    pub const fn as_tag(self) -> &'static str {
        match self {
            Self::Marathon => Self::MARATHON_TAG,
            Self::Sprint(_) => Self::SPRINT_TAG,
        }
    }
}

/// 基準ティックおよびポーリング待機周期。
pub struct FrameInterval;

impl FrameInterval {
    pub const BASE_MS: i64 = 50;
    pub const POLL_MS: i64 = 5;

    pub const fn poll_span() -> TimeSpan {
        TimeSpan::from_millis(Self::POLL_MS)
    }
}

/// 自然落下 1 段あたりのティック数。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GravityTicks(u16);

impl GravityTicks {
    pub const LV1: Self = Self(16);
    pub const LV2: Self = Self(14);
    pub const LV3: Self = Self(12);
    pub const LV4: Self = Self(10);
    pub const LV5: Self = Self(8);
    pub const LV6: Self = Self(7);
    pub const LV7: Self = Self(6);
    pub const LV8: Self = Self(5);
    pub const LV9: Self = Self(4);
    pub const LV10: Self = Self(3);
    pub const LV11_TO_13: Self = Self(2);
    pub const LV14_TO_15: Self = Self(1);

    const fn get(self) -> u16 {
        self.0
    }
}

/// スピードレベル（`MIN..=MAX`）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct SpeedLevel(u8);

impl SpeedLevel {
    pub const MIN: u8 = 1;
    pub const MAX: u8 = 15;
    pub const DEFAULT: Self = Self(Self::MIN);

    const THRESHOLD_LV2: u8 = 2;
    const THRESHOLD_LV3: u8 = 3;
    const THRESHOLD_LV4: u8 = 4;
    const THRESHOLD_LV5: u8 = 5;
    const THRESHOLD_LV6: u8 = 6;
    const THRESHOLD_LV7: u8 = 7;
    const THRESHOLD_LV8: u8 = 8;
    const THRESHOLD_LV9: u8 = 9;
    const THRESHOLD_LV10: u8 = 10;
    const THRESHOLD_LV13: u8 = 13;

    pub const fn create(value: u8) -> Result<Self, DomainError> {
        if value < Self::MIN || value > Self::MAX {
            Err(DomainError::LevelOutOfRange(value))
        } else {
            Ok(Self(value))
        }
    }

    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        let value = raw.parse::<u8>().map_err(|_| DomainError::InvalidNumber {
            option: CliFlag::LEVEL,
            raw: String::from(raw),
        })?;
        Self::create(value)
    }

    pub const fn recalculate(start: Self, lines: LinesCleared) -> Self {
        let steps = match lines.get().checked_div(LinesCleared::PER_LEVEL) {
            Some(v) => v,
            None => 0,
        };
        let steps_u8 = if steps > (Self::MAX as u32) {
            Self::MAX
        } else {
            steps as u8
        };
        let candidate = start.0.saturating_add(steps_u8);
        if candidate > Self::MAX {
            Self(Self::MAX)
        } else {
            Self(candidate)
        }
    }

    pub const fn gravity_ticks(self) -> GravityTicks {
        match self.0 {
            Self::MIN => GravityTicks::LV1,
            Self::THRESHOLD_LV2 => GravityTicks::LV2,
            Self::THRESHOLD_LV3 => GravityTicks::LV3,
            Self::THRESHOLD_LV4 => GravityTicks::LV4,
            Self::THRESHOLD_LV5 => GravityTicks::LV5,
            Self::THRESHOLD_LV6 => GravityTicks::LV6,
            Self::THRESHOLD_LV7 => GravityTicks::LV7,
            Self::THRESHOLD_LV8 => GravityTicks::LV8,
            Self::THRESHOLD_LV9 => GravityTicks::LV9,
            Self::THRESHOLD_LV10 => GravityTicks::LV10,
            v if v <= Self::THRESHOLD_LV13 => GravityTicks::LV11_TO_13,
            _ => GravityTicks::LV14_TO_15,
        }
    }

    const fn as_score_factor(self) -> u64 {
        self.0 as u64
    }
}

impl fmt::Display for SpeedLevel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// 接地猶予ティック数。
pub struct LockDelayTicks;

impl LockDelayTicks {
    pub const DEFAULT: u16 = 10;
}

/// 接地中の猶予リセット上限回数。
pub struct LockResetQuota;

impl LockResetQuota {
    pub const MAX: u16 = 15;
}

/// 接地状態の種別。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContactState {
    Airborne,
    Grounded,
}

/// 1 ティック経過に伴う自然落下・ロック判定結果。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TickStepOutcome {
    Idle,
    GravityFall,
    AutoLock,
}

/// 重力・ロックディレイ・クォータをカプセル化した状態値。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GroundState {
    gravity_elapsed: u16,
    lock_elapsed: u16,
    resets_remaining: u16,
    lowest_anchor: AnchorPos,
}

impl GroundState {
    pub const fn new(spawn_anchor: AnchorPos) -> Self {
        Self {
            gravity_elapsed: 0,
            lock_elapsed: 0,
            resets_remaining: LockResetQuota::MAX,
            lowest_anchor: spawn_anchor,
        }
    }

    pub fn on_moved_or_rotated(&mut self, new_anchor: AnchorPos, contact: ContactState) {
        if new_anchor.compare_depth(self.lowest_anchor) == VerticalProgress::ReachedNewLow {
            self.lowest_anchor = new_anchor;
            self.lock_elapsed = 0;
            self.resets_remaining = LockResetQuota::MAX;
            self.gravity_elapsed = 0;
            return;
        }
        if contact == ContactState::Grounded && self.resets_remaining > 0 {
            self.resets_remaining = self.resets_remaining.saturating_sub(1);
            self.lock_elapsed = 0;
        }
    }

    pub fn advance_one_tick(
        &mut self,
        contact: ContactState,
        level: SpeedLevel,
    ) -> TickStepOutcome {
        match contact {
            ContactState::Airborne => {
                self.lock_elapsed = 0;
                self.gravity_elapsed = self.gravity_elapsed.saturating_add(1);
                if self.gravity_elapsed >= level.gravity_ticks().get() {
                    self.gravity_elapsed = 0;
                    TickStepOutcome::GravityFall
                } else {
                    TickStepOutcome::Idle
                }
            }
            ContactState::Grounded => {
                self.gravity_elapsed = 0;
                self.lock_elapsed = self.lock_elapsed.saturating_add(1);
                if self.lock_elapsed >= LockDelayTicks::DEFAULT {
                    self.lock_elapsed = 0;
                    TickStepOutcome::AutoLock
                } else {
                    TickStepOutcome::Idle
                }
            }
        }
    }
}

/// ホールド枠の状態。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HoldSlot {
    Empty,
    Occupied(TetrominoKind),
}

/// ホールド使用許可状態。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HoldPermission {
    Available,
    LockedUntilLock,
}

/// 直前の成功操作種別（T-Spin 判定用）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LastActionKind {
    Rotation,
    NonRotation,
}

/// 1 回の固定で消去した行数区分。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineClearCount {
    Zero,
    One,
    Two,
    Three,
    Four,
}

impl LineClearCount {
    pub const COUNT_ZERO: u32 = 0;
    pub const COUNT_ONE: u32 = 1;
    pub const COUNT_TWO: u32 = 2;
    pub const COUNT_THREE: u32 = 3;
    pub const COUNT_FOUR: u32 = 4;

    pub const fn from_removed_rows(count: usize) -> Self {
        match count {
            0 => Self::Zero,
            1 => Self::One,
            2 => Self::Two,
            3 => Self::Three,
            _ => Self::Four,
        }
    }

    pub const fn as_lines_delta(self) -> u32 {
        match self {
            Self::Zero => Self::COUNT_ZERO,
            Self::One => Self::COUNT_ONE,
            Self::Two => Self::COUNT_TWO,
            Self::Three => Self::COUNT_THREE,
            Self::Four => Self::COUNT_FOUR,
        }
    }
}

/// 3-Corner T-Spin 判定結果。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TSpinFlag {
    NotTSpin,
    TSpin,
}

impl TSpinFlag {
    pub const MIN_FILLED_CORNERS: usize = 3;
}

/// 盤面の占有有無（全消し判定用）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BoardOccupancy {
    Empty,
    HasBlocks,
}

/// 消去種別（得点・B2B・HUD 通知用）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClearKind {
    Single,
    Double,
    Triple,
    Quad,
    TSpinZero,
    TSpinSingle,
    TSpinDouble,
    TSpinTriple,
}

impl ClearKind {
    pub const SCORE_SINGLE: u64 = 100;
    pub const SCORE_DOUBLE: u64 = 300;
    pub const SCORE_TRIPLE: u64 = 500;
    pub const SCORE_QUAD: u64 = 800;
    pub const SCORE_TSPIN_ZERO: u64 = 400;
    pub const SCORE_TSPIN_SINGLE: u64 = 800;
    pub const SCORE_TSPIN_DOUBLE: u64 = 1200;
    pub const SCORE_TSPIN_TRIPLE: u64 = 1600;
    pub const B2B_NUMERATOR: u64 = 3;
    pub const B2B_DENOMINATOR: u64 = 2;
    pub const COMBO_FACTOR: u64 = 50;
    pub const PERFECT_CLEAR_FACTOR: u64 = 1800;

    pub const fn classify(lines: LineClearCount, tspin: TSpinFlag) -> Option<Self> {
        match (tspin, lines) {
            (TSpinFlag::NotTSpin, LineClearCount::Zero) => None,
            (TSpinFlag::NotTSpin, LineClearCount::One) => Some(Self::Single),
            (TSpinFlag::NotTSpin, LineClearCount::Two) => Some(Self::Double),
            (TSpinFlag::NotTSpin, LineClearCount::Three) => Some(Self::Triple),
            (TSpinFlag::NotTSpin, LineClearCount::Four) => Some(Self::Quad),
            (TSpinFlag::TSpin, LineClearCount::Zero) => Some(Self::TSpinZero),
            (TSpinFlag::TSpin, LineClearCount::One) => Some(Self::TSpinSingle),
            (TSpinFlag::TSpin, LineClearCount::Two) => Some(Self::TSpinDouble),
            (TSpinFlag::TSpin, LineClearCount::Three | LineClearCount::Four) => {
                Some(Self::TSpinTriple)
            }
        }
    }

    pub const fn base_points(self) -> u64 {
        match self {
            Self::Single => Self::SCORE_SINGLE,
            Self::Double => Self::SCORE_DOUBLE,
            Self::Triple => Self::SCORE_TRIPLE,
            Self::Quad => Self::SCORE_QUAD,
            Self::TSpinZero => Self::SCORE_TSPIN_ZERO,
            Self::TSpinSingle => Self::SCORE_TSPIN_SINGLE,
            Self::TSpinDouble => Self::SCORE_TSPIN_DOUBLE,
            Self::TSpinTriple => Self::SCORE_TSPIN_TRIPLE,
        }
    }

    pub const fn is_difficult(self) -> DifficultClear {
        match self {
            Self::Quad | Self::TSpinSingle | Self::TSpinDouble | Self::TSpinTriple => {
                DifficultClear::Yes
            }
            Self::Single | Self::Double | Self::Triple | Self::TSpinZero => DifficultClear::No,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Single => "SINGLE",
            Self::Double => "DOUBLE",
            Self::Triple => "TRIPLE",
            Self::Quad => "QUAD",
            Self::TSpinZero => "T-SPIN",
            Self::TSpinSingle => "T-SPIN SINGLE",
            Self::TSpinDouble => "T-SPIN DOUBLE",
            Self::TSpinTriple => "T-SPIN TRIPLE",
        }
    }
}

/// 高難度消去区分。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DifficultClear {
    Yes,
    No,
}

/// Back-to-Back 状態。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BackToBackState {
    Inactive,
    Active,
}

impl BackToBackState {
    pub const INACTIVE_TAG: &'static str = "Inactive";
    pub const ACTIVE_TAG: &'static str = "Active";

    pub const fn as_tag(self) -> &'static str {
        match self {
            Self::Inactive => Self::INACTIVE_TAG,
            Self::Active => Self::ACTIVE_TAG,
        }
    }
}

/// 連続ライン消去（REN）状態。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ComboState {
    None,
    Chain(u16),
}

impl ComboState {
    pub const fn next_on_clear(self) -> Self {
        match self {
            Self::None => Self::Chain(0),
            Self::Chain(c) => Self::Chain(c.saturating_add(1)),
        }
    }

    pub const fn value(self) -> u16 {
        match self {
            Self::None => 0,
            Self::Chain(c) => c,
        }
    }
}

impl fmt::Display for ComboState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.value())
    }
}

/// 直近の固定イベント通知（HUD 表示用）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActionNotice {
    None,
    Clear {
        kind: ClearKind,
        b2b_applied: BackToBackState,
        perfect_clear: BoardOccupancy,
    },
}

/// 累計スコア。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Score(u64);

impl Score {
    pub const ZERO: Self = Self(0);
    pub const PER_SOFT_DROP_CELL: u64 = 1;
    pub const PER_HARD_DROP_CELL: u64 = 2;

    pub const fn add_soft_drop(self) -> Self {
        Self(self.0.saturating_add(Self::PER_SOFT_DROP_CELL))
    }

    pub const fn add_hard_drop(self, distance: DropDistance) -> Self {
        let delta = (distance.get() as u64).saturating_mul(Self::PER_HARD_DROP_CELL);
        Self(self.0.saturating_add(delta))
    }

    pub const fn add_clear_points(
        self,
        clear: Option<ClearKind>,
        level: SpeedLevel,
        b2b: BackToBackState,
        combo: ComboState,
        occupancy: BoardOccupancy,
    ) -> Self {
        let factor = level.as_score_factor();
        let mut gained = 0u64;
        if let Some(kind) = clear {
            let mut base = kind.base_points().saturating_mul(factor);
            if matches!(kind.is_difficult(), DifficultClear::Yes)
                && matches!(b2b, BackToBackState::Active)
            {
                let scaled = base.saturating_mul(ClearKind::B2B_NUMERATOR);
                base = match scaled.checked_div(ClearKind::B2B_DENOMINATOR) {
                    Some(v) => v,
                    None => base,
                };
            }
            gained = gained.saturating_add(base);
        }
        let combo_val = combo.value() as u64;
        if combo_val > 0 {
            let bonus = combo_val
                .saturating_mul(ClearKind::COMBO_FACTOR)
                .saturating_mul(factor);
            gained = gained.saturating_add(bonus);
        }
        if matches!(occupancy, BoardOccupancy::Empty) {
            let pc = ClearKind::PERFECT_CLEAR_FACTOR.saturating_mul(factor);
            gained = gained.saturating_add(pc);
        }
        Self(self.0.saturating_add(gained))
    }
}

impl fmt::Display for Score {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// Sprint 目標達成判定結果。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SprintProgress {
    InProgress,
    ReachedTarget,
}

/// 累計消去ライン数。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct LinesCleared(u32);

impl LinesCleared {
    pub const ZERO: Self = Self(0);
    pub const PER_LEVEL: u32 = 10;

    pub const fn add_clear(self, cleared: LineClearCount) -> Self {
        Self(self.0.saturating_add(cleared.as_lines_delta()))
    }

    pub const fn check_sprint(self, mode: GameMode) -> SprintProgress {
        match mode {
            GameMode::Marathon => SprintProgress::InProgress,
            GameMode::Sprint(target) => {
                if self.0 >= (target.get() as u32) {
                    SprintProgress::ReachedTarget
                } else {
                    SprintProgress::InProgress
                }
            }
        }
    }

    const fn get(self) -> u32 {
        self.0
    }
}

impl fmt::Display for LinesCleared {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// ゲーム終了理由。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EndReason {
    Victory,
    TopOut,
    UserQuit,
    TickLimitReached,
    ScriptCompleted,
}

impl EndReason {
    pub const VICTORY_TAG: &'static str = "Victory";
    pub const TOP_OUT_TAG: &'static str = "TopOut";
    pub const USER_QUIT_TAG: &'static str = "UserQuit";
    pub const TICK_LIMIT_REACHED_TAG: &'static str = "TickLimitReached";
    pub const SCRIPT_COMPLETED_TAG: &'static str = "ScriptCompleted";

    pub const fn as_tag(self) -> &'static str {
        match self {
            Self::Victory => Self::VICTORY_TAG,
            Self::TopOut => Self::TOP_OUT_TAG,
            Self::UserQuit => Self::USER_QUIT_TAG,
            Self::TickLimitReached => Self::TICK_LIMIT_REACHED_TAG,
            Self::ScriptCompleted => Self::SCRIPT_COMPLETED_TAG,
        }
    }
}

/// ゲーム進行状態。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlayPhase {
    Running,
    Paused,
    Ended(EndReason),
}

impl PlayPhase {
    pub const RUNNING_TAG: &'static str = "Running";
    pub const PAUSED_TAG: &'static str = "Paused";
    pub const ENDED_TAG: &'static str = "Ended";

    pub const fn as_tag(self) -> &'static str {
        match self {
            Self::Running => Self::RUNNING_TAG,
            Self::Paused => Self::PAUSED_TAG,
            Self::Ended(_) => Self::ENDED_TAG,
        }
    }
}

/// 乱数シード。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RngSeed(u64);

impl RngSeed {
    pub const DEFAULT: Self = Self(0x7E72_155E_2026_1225);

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

    pub(crate) const fn get(self) -> u64 {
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
}

impl fmt::Display for TickCount {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// ヘッドレス実行時の最大ティック上限。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TickLimit(u32);

impl TickLimit {
    pub const MIN: u32 = 1;
    pub const MAX: u32 = 1_000_000;
    pub const DEFAULT: Self = Self(10_000);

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

    const fn get(self) -> u32 {
        self.0
    }
}
