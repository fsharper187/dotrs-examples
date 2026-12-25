use alloc::string::String;
use dotrs::System::Collections::Queue;

use super::config::{CliFlag, DomainError};

/// 盤面の幅（列数）を表す値オブジェクト。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BoardWidth(u16);

impl BoardWidth {
    pub const MIN: u16 = 6;
    pub const MAX: u16 = 60;
    pub const DEFAULT: Self = Self(20);

    pub const fn create(value: u16) -> Result<Self, DomainError> {
        if value < Self::MIN || value > Self::MAX {
            Err(DomainError::WidthOutOfRange(value))
        } else {
            Ok(Self(value))
        }
    }

    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        let value = raw.parse::<u16>().map_err(|_| DomainError::InvalidNumber {
            option: CliFlag::WIDTH,
            raw: String::from(raw),
        })?;
        Self::create(value)
    }

    pub const fn get(self) -> u16 {
        self.0
    }
}

/// 盤面の高さ（行数）を表す値オブジェクト。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BoardHeight(u16);

impl BoardHeight {
    pub const MIN: u16 = 6;
    pub const MAX: u16 = 60;
    pub const DEFAULT: Self = Self(15);

    pub const fn create(value: u16) -> Result<Self, DomainError> {
        if value < Self::MIN || value > Self::MAX {
            Err(DomainError::HeightOutOfRange(value))
        } else {
            Ok(Self(value))
        }
    }

    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        let value = raw.parse::<u16>().map_err(|_| DomainError::InvalidNumber {
            option: CliFlag::HEIGHT,
            raw: String::from(raw),
        })?;
        Self::create(value)
    }

    pub const fn get(self) -> u16 {
        self.0
    }
}

/// 盤面上のセル総数または未占有セル数を表す値オブジェクト。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CellCount(u16);

impl CellCount {
    pub const fn new(value: u16) -> Self {
        Self(value)
    }

    pub const fn get(self) -> u16 {
        self.0
    }

    pub const fn is_zero(self) -> bool {
        self.0 == 0
    }
}

/// 盤面内の列番号（`0..width`）を表す値オブジェクト。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ColIndex(u16);

impl ColIndex {
    pub const fn try_create(value: u16, width: BoardWidth) -> Option<Self> {
        if value < width.get() {
            Some(Self(value))
        } else {
            None
        }
    }

    pub const fn get(self) -> u16 {
        self.0
    }
}

/// 盤面内の行番号（`0..height`）を表す値オブジェクト。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RowIndex(u16);

impl RowIndex {
    pub const fn try_create(value: u16, height: BoardHeight) -> Option<Self> {
        if value < height.get() {
            Some(Self(value))
        } else {
            None
        }
    }

    pub const fn get(self) -> u16 {
        self.0
    }
}

/// 盤面の寸法を表す値オブジェクト。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BoardSize {
    width: BoardWidth,
    height: BoardHeight,
}

impl BoardSize {
    pub const CENTER_DIVISOR: u16 = 2;

    pub const fn new(width: BoardWidth, height: BoardHeight) -> Self {
        Self { width, height }
    }

    pub const fn width(self) -> BoardWidth {
        self.width
    }

    pub const fn height(self) -> BoardHeight {
        self.height
    }

    pub const fn cell_count(self) -> CellCount {
        CellCount(self.width.get().saturating_mul(self.height.get()))
    }

    pub const fn initial_head_pos(self) -> CellPos {
        let head_col_raw = match self.width.get().checked_div(Self::CENTER_DIVISOR) {
            Some(v) => v,
            None => 0,
        };
        let center_row_raw = match self.height.get().checked_div(Self::CENTER_DIVISOR) {
            Some(v) => v,
            None => 0,
        };
        CellPos {
            col: ColIndex(head_col_raw),
            row: RowIndex(center_row_raw),
        }
    }

    pub const fn cells(self) -> BoardCellsIter {
        BoardCellsIter {
            size: self,
            next_col: 0,
            next_row: 0,
        }
    }

    pub const fn rows(self) -> RowIter {
        RowIter {
            height: self.height,
            next_row: 0,
        }
    }

    pub const fn cols(self) -> ColIter {
        ColIter {
            width: self.width,
            next_col: 0,
        }
    }
}

/// 盤面の全セルを行優先（row-major）で走査するイテレータ。
#[derive(Clone, Copy, Debug)]
pub struct BoardCellsIter {
    size: BoardSize,
    next_col: u16,
    next_row: u16,
}

impl Iterator for BoardCellsIter {
    type Item = CellPos;

    fn next(&mut self) -> Option<Self::Item> {
        let row = RowIndex::try_create(self.next_row, self.size.height())?;
        let col = ColIndex::try_create(self.next_col, self.size.width())?;
        let next_col = self.next_col.saturating_add(1);
        if next_col < self.size.width().get() {
            self.next_col = next_col;
        } else {
            self.next_col = 0;
            self.next_row = self.next_row.saturating_add(1);
        }
        Some(CellPos { col, row })
    }
}

/// 盤面の全行インデックスを走査するイテレータ。
#[derive(Clone, Copy, Debug)]
pub struct RowIter {
    height: BoardHeight,
    next_row: u16,
}

impl Iterator for RowIter {
    type Item = RowIndex;

    fn next(&mut self) -> Option<Self::Item> {
        let row = RowIndex::try_create(self.next_row, self.height)?;
        self.next_row = self.next_row.saturating_add(1);
        Some(row)
    }
}

/// 盤面の全列インデックスを走査するイテレータ。
#[derive(Clone, Copy, Debug)]
pub struct ColIter {
    width: BoardWidth,
    next_col: u16,
}

impl Iterator for ColIter {
    type Item = ColIndex;

    fn next(&mut self) -> Option<Self::Item> {
        let col = ColIndex::try_create(self.next_col, self.width)?;
        self.next_col = self.next_col.saturating_add(1);
        Some(col)
    }
}

/// 盤面内の有効座標を表す値オブジェクト。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CellPos {
    col: ColIndex,
    row: RowIndex,
}

impl CellPos {
    pub const fn new(col: ColIndex, row: RowIndex) -> Self {
        Self { col, row }
    }

    /// 指定方向へ 1 マス進めた座標を返す（負数キャスト不使用）。
    pub const fn step(self, dir: Direction, size: BoardSize, wall: WallRule) -> Option<Self> {
        let max_col = size.width().get().saturating_sub(1);
        let max_row = size.height().get().saturating_sub(1);
        match dir {
            Direction::Up => match self.row.get().checked_sub(1) {
                Some(r) => Some(Self {
                    col: self.col,
                    row: RowIndex(r),
                }),
                None => match wall {
                    WallRule::Solid => None,
                    WallRule::Wrap => Some(Self {
                        col: self.col,
                        row: RowIndex(max_row),
                    }),
                },
            },
            Direction::Down => {
                let next_r = self.row.get().saturating_add(1);
                if next_r < size.height().get() {
                    Some(Self {
                        col: self.col,
                        row: RowIndex(next_r),
                    })
                } else {
                    match wall {
                        WallRule::Solid => None,
                        WallRule::Wrap => Some(Self {
                            col: self.col,
                            row: RowIndex(0),
                        }),
                    }
                }
            }
            Direction::Left => match self.col.get().checked_sub(1) {
                Some(c) => Some(Self {
                    col: ColIndex(c),
                    row: self.row,
                }),
                None => match wall {
                    WallRule::Solid => None,
                    WallRule::Wrap => Some(Self {
                        col: ColIndex(max_col),
                        row: self.row,
                    }),
                },
            },
            Direction::Right => {
                let next_c = self.col.get().saturating_add(1);
                if next_c < size.width().get() {
                    Some(Self {
                        col: ColIndex(next_c),
                        row: self.row,
                    })
                } else {
                    match wall {
                        WallRule::Solid => None,
                        WallRule::Wrap => Some(Self {
                            col: ColIndex(0),
                            row: self.row,
                        }),
                    }
                }
            }
        }
    }
}

/// 進行方向。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Up,
    Down,
    Left,
    Right,
}

impl Direction {
    pub const INITIAL: Self = Self::Right;

    pub const fn is_opposite(self, other: Self) -> bool {
        matches!(
            (self, other),
            (Self::Up, Self::Down)
                | (Self::Down, Self::Up)
                | (Self::Left, Self::Right)
                | (Self::Right, Self::Left)
        )
    }
}

/// 180 度逆走を防ぐ確定方向・予約方向の組。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TurnIntent {
    committed: Direction,
    queued: Direction,
}

impl TurnIntent {
    pub const fn new_initial() -> Self {
        Self {
            committed: Direction::INITIAL,
            queued: Direction::INITIAL,
        }
    }

    pub fn queue_turn(&mut self, candidate: Direction) {
        if !candidate.is_opposite(self.committed) {
            self.queued = candidate;
        }
    }

    pub fn commit(&mut self) -> Direction {
        self.committed = self.queued;
        self.committed
    }
}

/// 外周到達時のルール。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WallRule {
    Solid,
    Wrap,
}

impl WallRule {
    pub const SOLID_TAG: &'static str = "solid";
    pub const WRAP_TAG: &'static str = "wrap";

    pub const fn as_tag(self) -> &'static str {
        match self {
            Self::Solid => Self::SOLID_TAG,
            Self::Wrap => Self::WRAP_TAG,
        }
    }
}

/// 蛇の全長を表す値オブジェクト。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct SnakeLength(u16);

impl SnakeLength {
    pub const INITIAL: Self = Self(3);

    pub const fn get(self) -> u16 {
        self.0
    }
}

/// 1 ティック移動時の成長区分。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AdvanceKind {
    MoveOnly,
    Grow,
}

/// 盤面セル上の蛇セグメント種別。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SnakeSegmentRole {
    Head,
    Body,
}

/// 頭から尻尾先端までの連続座標列を保持する蛇エンティティ値。
#[derive(Clone, Debug)]
pub struct SnakeBody {
    head: CellPos,
    rest: Queue<CellPos>,
}

impl SnakeBody {
    pub fn new_initial(size: BoardSize) -> Self {
        let head = size.initial_head_pos();
        let tail_segments = SnakeLength::INITIAL.get().saturating_sub(1);
        let mut rest = Queue::with_capacity(size.cell_count().get() as usize);
        let mut cursor = head;
        for _ in 0..tail_segments {
            if let Some(prev) = cursor.step(Direction::Left, size, WallRule::Solid) {
                rest.push_back(prev);
                cursor = prev;
            }
        }
        Self { head, rest }
    }

    pub const fn head(&self) -> CellPos {
        self.head
    }

    pub fn length(&self) -> SnakeLength {
        let body_len = u16::try_from(self.rest.len()).unwrap_or(u16::MAX);
        SnakeLength(body_len.saturating_add(1))
    }

    pub fn contains(&self, pos: CellPos) -> bool {
        self.head == pos || self.rest.iter().any(|&seg| seg == pos)
    }

    pub fn role_at(&self, pos: CellPos) -> Option<SnakeSegmentRole> {
        if self.head == pos {
            Some(SnakeSegmentRole::Head)
        } else if self.rest.iter().any(|&seg| seg == pos) {
            Some(SnakeSegmentRole::Body)
        } else {
            None
        }
    }

    /// 次頭座標への自己衝突を判定する（`MoveOnly` 時は抜ける尻尾先端を除外する）。
    pub fn would_collide(&self, next_head: CellPos, kind: AdvanceKind) -> bool {
        match kind {
            AdvanceKind::Grow => self.contains(next_head),
            AdvanceKind::MoveOnly => {
                if self.rest.is_empty() {
                    return false;
                }
                if self.head == next_head {
                    return true;
                }
                let keep_count = self.rest.len().saturating_sub(1);
                self.rest
                    .iter()
                    .take(keep_count)
                    .any(|&seg| seg == next_head)
            }
        }
    }

    pub fn advance(&mut self, next_head: CellPos, kind: AdvanceKind) {
        match kind {
            AdvanceKind::Grow => {
                self.rest.push_front(self.head);
                self.head = next_head;
            }
            AdvanceKind::MoveOnly => {
                if !self.rest.is_empty() {
                    self.rest.push_front(self.head);
                    let _ = self.rest.pop_back();
                }
                self.head = next_head;
            }
        }
    }
}

/// 盤面上の餌状態。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FoodState {
    Placed(CellPos),
    BoardFull,
}
