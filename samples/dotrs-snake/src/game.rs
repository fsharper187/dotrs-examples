use dotrs::System::Random;

use crate::domain::{
    AdvanceKind, ApplesEaten, BoardSize, CellCount, CellPos, EndReason, FoodState, InputScript,
    PlayPhase, PlayerCommand, Score, SessionConfig, SnakeBody, SnakeLength, SnakeSegmentRole,
    SpeedLevel, TickCount, TickInterval, TickLimit, TurnIntent, WallRule,
};

/// 描画層・テストへ公開する読み取り専用ゲームスナップショット（生プリミティブ露出ゼロ）。
#[derive(Clone, Copy)]
pub struct GameSnapshot<'a> {
    board_size: BoardSize,
    wall_rule: WallRule,
    snake: &'a SnakeBody,
    food: FoodState,
    phase: PlayPhase,
    apples: ApplesEaten,
    score: Score,
    speed: SpeedLevel,
    interval: TickInterval,
    ticks: TickCount,
}

impl<'a> GameSnapshot<'a> {
    pub const fn board_size(&self) -> BoardSize {
        self.board_size
    }

    pub const fn wall_rule(&self) -> WallRule {
        self.wall_rule
    }

    pub const fn food(&self) -> FoodState {
        self.food
    }

    pub const fn phase(&self) -> PlayPhase {
        self.phase
    }

    pub const fn apples(&self) -> ApplesEaten {
        self.apples
    }

    pub const fn score(&self) -> Score {
        self.score
    }

    pub const fn speed(&self) -> SpeedLevel {
        self.speed
    }

    pub const fn interval(&self) -> TickInterval {
        self.interval
    }

    pub const fn ticks(&self) -> TickCount {
        self.ticks
    }

    pub fn length(&self) -> SnakeLength {
        self.snake.length()
    }

    pub fn snake_role_at(&self, pos: CellPos) -> Option<SnakeSegmentRole> {
        self.snake.role_at(pos)
    }
}

/// 端末 I/O・時刻待機を持たない純粋スネークゲーム状態機械。
pub struct GameSession {
    config: SessionConfig,
    rng: Random,
    snake: SnakeBody,
    turn: TurnIntent,
    food: FoodState,
    phase: PlayPhase,
    apples: ApplesEaten,
    score: Score,
    speed: SpeedLevel,
    interval: TickInterval,
    ticks: TickCount,
}

impl GameSession {
    pub fn new(config: SessionConfig) -> Self {
        let mut rng = Random::from_seed(config.seed().get());
        let snake = SnakeBody::new_initial(config.board_size());
        let food = select_next_food(config.board_size(), &snake, &mut rng);
        let phase = match food {
            FoodState::Placed(_) => PlayPhase::Running,
            FoodState::BoardFull => PlayPhase::Ended(EndReason::Victory),
        };
        Self {
            config,
            rng,
            snake,
            turn: TurnIntent::new_initial(),
            food,
            phase,
            apples: ApplesEaten::ZERO,
            score: Score::ZERO,
            speed: SpeedLevel::INITIAL,
            interval: TickInterval::INITIAL,
            ticks: TickCount::ZERO,
        }
    }

    pub fn snapshot(&self) -> GameSnapshot<'_> {
        GameSnapshot {
            board_size: self.config.board_size(),
            wall_rule: self.config.wall_rule(),
            snake: &self.snake,
            food: self.food,
            phase: self.phase,
            apples: self.apples,
            score: self.score,
            speed: self.speed,
            interval: self.interval,
            ticks: self.ticks,
        }
    }

    pub const fn phase(&self) -> PlayPhase {
        self.phase
    }

    pub const fn interval(&self) -> TickInterval {
        self.interval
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
            PlayerCommand::Turn(dir) => {
                if self.phase == PlayPhase::Running {
                    self.turn.queue_turn(dir);
                }
            }
            PlayerCommand::StayCourse => {}
        }
    }

    pub fn advance_tick(&mut self) {
        if self.phase != PlayPhase::Running {
            return;
        }
        let dir = self.turn.commit();
        let Some(next_pos) =
            self.snake
                .head()
                .step(dir, self.config.board_size(), self.config.wall_rule())
        else {
            self.ticks = self.ticks.increment();
            self.phase = PlayPhase::Ended(EndReason::WallCollision);
            return;
        };

        let is_food = matches!(self.food, FoodState::Placed(pos) if pos == next_pos);
        if is_food {
            self.snake.advance(next_pos, AdvanceKind::Grow);
            self.apples = self.apples.increment();
            self.score = Score::from_apples(self.apples);
            self.speed = SpeedLevel::from_apples(self.apples);
            self.interval = TickInterval::from_speed(self.speed);
            self.ticks = self.ticks.increment();
            let next_food = select_next_food(self.config.board_size(), &self.snake, &mut self.rng);
            self.food = next_food;
            if next_food == FoodState::BoardFull {
                self.phase = PlayPhase::Ended(EndReason::Victory);
            }
            return;
        }

        if self.snake.would_collide(next_pos, AdvanceKind::MoveOnly) {
            self.ticks = self.ticks.increment();
            self.phase = PlayPhase::Ended(EndReason::SelfCollision);
            return;
        }

        self.snake.advance(next_pos, AdvanceKind::MoveOnly);
        self.ticks = self.ticks.increment();
    }

    pub fn run_headless(&mut self, script: Option<&InputScript>, tick_limit: TickLimit) {
        match script {
            Some(seq) => self.run_scripted(seq, tick_limit),
            None => self.run_straight(tick_limit),
        }
    }

    fn run_scripted(&mut self, script: &InputScript, tick_limit: TickLimit) {
        for command in script.commands() {
            if matches!(self.phase, PlayPhase::Ended(_)) {
                return;
            }
            match command {
                PlayerCommand::Quit | PlayerCommand::TogglePause | PlayerCommand::Restart => {
                    self.apply_command(command);
                    if matches!(self.phase, PlayPhase::Ended(_)) {
                        return;
                    }
                }
                PlayerCommand::Turn(_) | PlayerCommand::StayCourse => {
                    if self.phase != PlayPhase::Running {
                        continue;
                    }
                    if self.ticks.has_reached(tick_limit) {
                        self.phase = PlayPhase::Ended(EndReason::TickLimitReached);
                        return;
                    }
                    self.apply_command(command);
                    self.advance_tick();
                    if matches!(self.phase, PlayPhase::Ended(_)) {
                        return;
                    }
                }
            }
        }
        if !matches!(self.phase, PlayPhase::Ended(_)) {
            self.phase = PlayPhase::Ended(EndReason::ScriptCompleted);
        }
    }

    fn run_straight(&mut self, tick_limit: TickLimit) {
        while !matches!(self.phase, PlayPhase::Ended(_)) {
            if self.ticks.has_reached(tick_limit) {
                self.phase = PlayPhase::Ended(EndReason::TickLimitReached);
                return;
            }
            self.advance_tick();
        }
    }
}

fn select_next_food(size: BoardSize, snake: &SnakeBody, rng: &mut Random) -> FoodState {
    let free_count = count_free_cells(size, snake);
    if free_count.is_zero() {
        return FoodState::BoardFull;
    }
    let Some(target_idx) = rng.try_next_i64(0, free_count.get() as i64) else {
        return FoodState::BoardFull;
    };
    let mut seen = 0i64;
    for pos in size.cells() {
        if !snake.contains(pos) {
            if seen == target_idx {
                return FoodState::Placed(pos);
            }
            seen = seen.saturating_add(1);
        }
    }
    FoodState::BoardFull
}

fn count_free_cells(size: BoardSize, snake: &SnakeBody) -> CellCount {
    let total = size.cell_count().get();
    let occupied = snake.length().get();
    CellCount::new(total.saturating_sub(occupied))
}
