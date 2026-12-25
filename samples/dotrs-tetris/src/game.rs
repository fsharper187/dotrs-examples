use crate::board::{Board, CellState, LockVisibility, PlacementCheck};
use crate::domain::{
    ActionNotice, AnchorPos, BackToBackState, BoardOccupancy, BoardSize, CellPos, ClearKind,
    ComboState, ContactState, DifficultClear, EndReason, GameMode, GroundState, HoldPermission,
    HoldSlot, HorizontalDir, InputScript, LastActionKind, LineClearCount, LinesCleared, PlayPhase,
    PlayerCommand, Score, ScriptCommand, SessionConfig, SpeedLevel, SprintProgress, TSpinFlag,
    TickCount, TickLimit, TickStepOutcome,
};
use crate::piece::{ActivePiece, NextQueue, RotationDir, RotationState, SevenBag, TetrominoKind};

/// 描画層へ渡す読み取り専用スナップショット（生プリミティブ露出ゼロ）。
#[derive(Clone, Copy)]
pub struct GameSnapshot<'a> {
    board: &'a Board,
    active: Option<ActivePiece>,
    ghost: Option<ActivePiece>,
    hold: HoldSlot,
    next: NextQueue,
    mode: GameMode,
    score: Score,
    lines: LinesCleared,
    level: SpeedLevel,
    b2b: BackToBackState,
    combo: ComboState,
    ticks: TickCount,
    phase: PlayPhase,
    notice: ActionNotice,
}

impl<'a> GameSnapshot<'a> {
    pub const fn board_size(&self) -> BoardSize {
        self.board.size()
    }

    pub const fn hold(&self) -> HoldSlot {
        self.hold
    }

    pub const fn next(&self) -> NextQueue {
        self.next
    }

    pub const fn mode(&self) -> GameMode {
        self.mode
    }

    pub const fn score(&self) -> Score {
        self.score
    }

    pub const fn lines(&self) -> LinesCleared {
        self.lines
    }

    pub const fn level(&self) -> SpeedLevel {
        self.level
    }

    pub const fn b2b(&self) -> BackToBackState {
        self.b2b
    }

    pub const fn combo(&self) -> ComboState {
        self.combo
    }

    pub const fn ticks(&self) -> TickCount {
        self.ticks
    }

    pub const fn phase(&self) -> PlayPhase {
        self.phase
    }

    pub const fn notice(&self) -> ActionNotice {
        self.notice
    }

    /// 描画優先順位（操作中ミノ > 固定ブロック > ゴースト > 空）でセル種別を返す。
    pub fn cell_view_at(&self, pos: CellPos) -> RenderCell {
        if let Some(piece) = self.active
            && piece_occupies(piece, self.board.size(), pos)
        {
            return RenderCell::Mino(piece.kind());
        }
        if let CellState::Occupied(kind) = self.board.cell_at(pos) {
            return RenderCell::Mino(kind);
        }
        if let Some(ghost) = self.ghost
            && piece_occupies(ghost, self.board.size(), pos)
        {
            return RenderCell::Ghost;
        }
        RenderCell::Empty
    }
}

/// 描画セルの表示種別。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RenderCell {
    Empty,
    Ghost,
    Mino(TetrominoKind),
}

/// 端末 I/O・待機処理を持たない純粋テトリス状態機械。
pub struct GameSession {
    config: SessionConfig,
    board: Board,
    bag: SevenBag,
    next: NextQueue,
    active: Option<ActivePiece>,
    ground: Option<GroundState>,
    hold: HoldSlot,
    hold_permission: HoldPermission,
    last_action: LastActionKind,
    b2b: BackToBackState,
    combo: ComboState,
    score: Score,
    lines: LinesCleared,
    level: SpeedLevel,
    ticks: TickCount,
    phase: PlayPhase,
    notice: ActionNotice,
}

impl GameSession {
    pub fn new(config: SessionConfig) -> Self {
        let mut bag = SevenBag::new(config.seed());
        let next = NextQueue::new(&mut bag);
        let mut session = Self {
            config,
            board: Board::new(config.board_size()),
            bag,
            next,
            active: None,
            ground: None,
            hold: HoldSlot::Empty,
            hold_permission: HoldPermission::Available,
            last_action: LastActionKind::NonRotation,
            b2b: BackToBackState::Inactive,
            combo: ComboState::None,
            score: Score::ZERO,
            lines: LinesCleared::ZERO,
            level: config.start_level(),
            ticks: TickCount::ZERO,
            phase: PlayPhase::Running,
            notice: ActionNotice::None,
        };
        session.spawn_next();
        session
    }

    pub const fn phase(&self) -> PlayPhase {
        self.phase
    }

    pub fn snapshot(&self) -> GameSnapshot<'_> {
        let ghost = match self.active {
            Some(piece) => Some(self.compute_ghost(piece)),
            None => None,
        };
        GameSnapshot {
            board: &self.board,
            active: self.active,
            ghost,
            hold: self.hold,
            next: self.next,
            mode: self.config.mode(),
            score: self.score,
            lines: self.lines,
            level: self.level,
            b2b: self.b2b,
            combo: self.combo,
            ticks: self.ticks,
            phase: self.phase,
            notice: self.notice,
        }
    }

    pub fn apply_command(&mut self, command: PlayerCommand) {
        match command {
            PlayerCommand::Quit => {
                self.phase = PlayPhase::Ended(EndReason::UserQuit);
            }
            PlayerCommand::Restart => {
                *self = Self::new(self.config);
            }
            PlayerCommand::TogglePause => match self.phase {
                PlayPhase::Running => self.phase = PlayPhase::Paused,
                PlayPhase::Paused => self.phase = PlayPhase::Running,
                PlayPhase::Ended(_) => {}
            },
            PlayerCommand::MoveLeft => {
                if self.phase == PlayPhase::Running {
                    self.try_move_horizontal(HorizontalDir::Left);
                }
            }
            PlayerCommand::MoveRight => {
                if self.phase == PlayPhase::Running {
                    self.try_move_horizontal(HorizontalDir::Right);
                }
            }
            PlayerCommand::RotateCw => {
                if self.phase == PlayPhase::Running {
                    self.try_rotate(RotationDir::Cw);
                }
            }
            PlayerCommand::RotateCcw => {
                if self.phase == PlayPhase::Running {
                    self.try_rotate(RotationDir::Ccw);
                }
            }
            PlayerCommand::SoftDrop => {
                if self.phase == PlayPhase::Running {
                    self.try_soft_drop();
                }
            }
            PlayerCommand::HardDrop => {
                if self.phase == PlayPhase::Running {
                    self.hard_drop();
                }
            }
            PlayerCommand::Hold => {
                if self.phase == PlayPhase::Running {
                    self.try_hold();
                }
            }
            PlayerCommand::WaitTick => {
                if self.phase == PlayPhase::Running {
                    self.advance_tick();
                }
            }
        }
    }

    pub fn advance_tick(&mut self) {
        if self.phase != PlayPhase::Running {
            return;
        }
        self.ticks = self.ticks.increment();
        let Some(piece) = self.active else {
            return;
        };
        let contact = self.contact_state(piece);
        let Some(mut ground) = self.ground else {
            return;
        };
        let outcome = ground.advance_one_tick(contact, self.level);
        self.ground = Some(ground);

        match outcome {
            TickStepOutcome::Idle => {}
            TickStepOutcome::GravityFall => {
                self.try_gravity_fall();
            }
            TickStepOutcome::AutoLock => {
                self.lock_active();
            }
        }
    }

    pub fn run_headless(&mut self, script: Option<&InputScript>, tick_limit: TickLimit) {
        match script {
            Some(seq) if !seq.is_empty() => self.run_scripted(seq, tick_limit),
            _ => self.run_ticks_until_end(tick_limit),
        }
    }

    fn run_scripted(&mut self, script: &InputScript, tick_limit: TickLimit) {
        for cmd in script.commands() {
            if matches!(self.phase, PlayPhase::Ended(_)) {
                return;
            }
            if matches!(cmd, ScriptCommand::WaitTick) {
                if self.phase != PlayPhase::Running {
                    continue;
                }
                if self.ticks.has_reached(tick_limit) {
                    self.phase = PlayPhase::Ended(EndReason::TickLimitReached);
                    return;
                }
            }
            self.apply_command(cmd.to_player_command());
        }
        if !matches!(self.phase, PlayPhase::Ended(_)) {
            self.phase = PlayPhase::Ended(EndReason::ScriptCompleted);
        }
    }

    fn run_ticks_until_end(&mut self, tick_limit: TickLimit) {
        while !matches!(self.phase, PlayPhase::Ended(_)) {
            if self.ticks.has_reached(tick_limit) {
                self.phase = PlayPhase::Ended(EndReason::TickLimitReached);
                return;
            }
            self.advance_tick();
        }
    }

    fn spawn_next(&mut self) {
        let kind = self.next.pop_and_refill(&mut self.bag);
        self.hold_permission = HoldPermission::Available;
        self.spawn_kind(kind);
    }

    fn spawn_kind(&mut self, kind: TetrominoKind) {
        let anchor = AnchorPos::spawn_for(self.board.size());
        let piece = ActivePiece::new(kind, RotationState::North, anchor);
        self.last_action = LastActionKind::NonRotation;
        if self.board.check_piece(piece) == PlacementCheck::Blocked {
            self.active = None;
            self.ground = None;
            self.phase = PlayPhase::Ended(EndReason::TopOut);
            return;
        }
        self.active = Some(piece);
        self.ground = Some(GroundState::new(anchor));
    }

    fn try_hold(&mut self) {
        if self.hold_permission == HoldPermission::LockedUntilLock {
            return;
        }
        let Some(current) = self.active else {
            return;
        };
        let current_kind = current.kind();
        self.hold_permission = HoldPermission::LockedUntilLock;
        match self.hold {
            HoldSlot::Empty => {
                self.hold = HoldSlot::Occupied(current_kind);
                let next_kind = self.next.pop_and_refill(&mut self.bag);
                self.spawn_kind(next_kind);
            }
            HoldSlot::Occupied(held_kind) => {
                self.hold = HoldSlot::Occupied(current_kind);
                self.spawn_kind(held_kind);
            }
        }
    }

    fn try_move_horizontal(&mut self, dir: HorizontalDir) {
        let Some(piece) = self.active else {
            return;
        };
        let Some(next_anchor) = piece.anchor().step_horizontal(dir) else {
            return;
        };
        let candidate = piece.with_anchor(next_anchor);
        if self.board.check_piece(candidate) == PlacementCheck::Valid {
            self.active = Some(candidate);
            self.last_action = LastActionKind::NonRotation;
            self.notify_ground_reset(candidate);
        }
    }

    fn try_rotate(&mut self, dir: RotationDir) {
        let Some(piece) = self.active else {
            return;
        };
        let from = piece.rotation();
        let to = from.rotate(dir);
        for kick in piece.kind().kick_candidates(from, to) {
            let Some(next_anchor) = piece.anchor().shifted(*kick) else {
                continue;
            };
            let candidate = piece.with_rotation_and_anchor(to, next_anchor);
            if self.board.check_piece(candidate) == PlacementCheck::Valid {
                self.active = Some(candidate);
                self.last_action = LastActionKind::Rotation;
                self.notify_ground_reset(candidate);
                return;
            }
        }
    }

    fn try_soft_drop(&mut self) {
        if self.step_piece_down() {
            self.score = self.score.add_soft_drop();
        }
    }

    fn try_gravity_fall(&mut self) {
        let _ = self.step_piece_down();
    }

    fn step_piece_down(&mut self) -> bool {
        let Some(piece) = self.active else {
            return false;
        };
        let Some(next_anchor) = piece.anchor().step_down() else {
            return false;
        };
        let candidate = piece.with_anchor(next_anchor);
        if self.board.check_piece(candidate) == PlacementCheck::Valid {
            self.active = Some(candidate);
            self.last_action = LastActionKind::NonRotation;
            self.notify_ground_reset(candidate);
            true
        } else {
            false
        }
    }

    fn hard_drop(&mut self) {
        let Some(piece) = self.active else {
            return;
        };
        let landed = self.compute_ghost(piece);
        let distance = piece.anchor().vertical_distance_to(landed.anchor());
        if distance.is_nonzero() {
            self.last_action = LastActionKind::NonRotation;
            self.score = self.score.add_hard_drop(distance);
        }
        self.active = Some(landed);
        self.lock_active();
    }

    fn lock_active(&mut self) {
        let Some(piece) = self.active.take() else {
            return;
        };
        self.ground = None;

        let tspin =
            if piece.kind() == TetrominoKind::T && self.last_action == LastActionKind::Rotation {
                self.board.check_t_corners(piece.anchor())
            } else {
                TSpinFlag::NotTSpin
            };

        let visibility = self.board.lock_piece(piece);
        if visibility == LockVisibility::EntirelyAboveSkyline {
            self.phase = PlayPhase::Ended(EndReason::TopOut);
            return;
        }

        let cleared_rows = self.board.clear_full_rows();
        let clear_kind = ClearKind::classify(cleared_rows, tspin);
        let has_cleared = !matches!(cleared_rows, LineClearCount::Zero);

        let occupancy = if has_cleared {
            self.board.occupancy()
        } else {
            BoardOccupancy::HasBlocks
        };

        let next_combo = if has_cleared {
            self.combo.next_on_clear()
        } else {
            ComboState::None
        };

        let b2b_applied = match clear_kind {
            Some(kind)
                if matches!(kind.is_difficult(), DifficultClear::Yes)
                    && self.b2b == BackToBackState::Active =>
            {
                BackToBackState::Active
            }
            _ => BackToBackState::Inactive,
        };

        self.score = self
            .score
            .add_clear_points(clear_kind, self.level, self.b2b, next_combo, occupancy);

        self.combo = next_combo;
        self.b2b = update_b2b(self.b2b, clear_kind);
        self.notice = match clear_kind {
            Some(kind) => ActionNotice::Clear {
                kind,
                b2b_applied,
                perfect_clear: occupancy,
            },
            None => ActionNotice::None,
        };

        if has_cleared {
            self.lines = self.lines.add_clear(cleared_rows);
            self.level = SpeedLevel::recalculate(self.config.start_level(), self.lines);
            if self.lines.check_sprint(self.config.mode()) == SprintProgress::ReachedTarget {
                self.phase = PlayPhase::Ended(EndReason::Victory);
                return;
            }
        }

        self.spawn_next();
    }

    fn compute_ghost(&self, mut piece: ActivePiece) -> ActivePiece {
        while let Some(next_anchor) = piece.anchor().step_down() {
            let candidate = piece.with_anchor(next_anchor);
            if self.board.check_piece(candidate) == PlacementCheck::Valid {
                piece = candidate;
            } else {
                break;
            }
        }
        piece
    }

    fn contact_state(&self, piece: ActivePiece) -> ContactState {
        let Some(below) = piece.anchor().step_down() else {
            return ContactState::Grounded;
        };
        if self.board.check_piece(piece.with_anchor(below)) == PlacementCheck::Valid {
            ContactState::Airborne
        } else {
            ContactState::Grounded
        }
    }

    fn notify_ground_reset(&mut self, piece: ActivePiece) {
        let contact = self.contact_state(piece);
        if let Some(mut ground) = self.ground {
            ground.on_moved_or_rotated(piece.anchor(), contact);
            self.ground = Some(ground);
        }
    }
}

fn update_b2b(current: BackToBackState, clear: Option<ClearKind>) -> BackToBackState {
    match clear {
        None | Some(ClearKind::TSpinZero) => current,
        Some(kind) => match kind.is_difficult() {
            DifficultClear::Yes => BackToBackState::Active,
            DifficultClear::No => BackToBackState::Inactive,
        },
    }
}

fn piece_occupies(piece: ActivePiece, size: BoardSize, target: CellPos) -> bool {
    for offset in piece.cell_offsets() {
        if let Some(pos) = piece.anchor().resolve_cell(offset, size)
            && pos == target
        {
            return true;
        }
    }
    false
}
