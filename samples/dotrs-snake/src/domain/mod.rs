mod board;
mod config;
mod scoring;

pub use board::{
    AdvanceKind, BoardHeight, BoardSize, BoardWidth, CellCount, CellPos, Direction, FoodState,
    SnakeBody, SnakeLength, SnakeSegmentRole, TurnIntent, WallRule,
};
pub use config::{
    AppConfig, CliFlag, DomainError, ExecutionMode, ExitOutcome, GlyphPalette, RenderStyle,
    SessionConfig,
};
pub use scoring::{
    ApplesEaten, EndReason, InputScript, PlayPhase, PlayerCommand, RngSeed, Score, SpeedLevel,
    TickCount, TickInterval, TickLimit,
};
