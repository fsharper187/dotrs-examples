use alloc::string::String;
use core::fmt;

use super::config::{CliFlag, DomainError};
use crate::piece::TetrominoKind;

/// 盤面の列幅（`MIN..=MAX`）を表す値オブジェクト。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BoardWidth(u16);

impl BoardWidth {
    pub const MIN: u16 = 6;
    pub const MAX: u16 = 24;
    pub const DEFAULT: Self = Self(10);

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

    pub(crate) const fn get(self) -> u16 {
        self.0
    }
}

impl fmt::Display for BoardWidth {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// 盤面の可視行数（`MIN..=MAX`）を表す値オブジェクト。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BoardHeight(u16);

impl BoardHeight {
    pub const MIN: u16 = 8;
    pub const MAX: u16 = 40;
    pub const DEFAULT: Self = Self(20);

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

    pub(crate) const fn get(self) -> u16 {
        self.0
    }
}

impl fmt::Display for BoardHeight {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// 可視領域直上に確保するスポーン余白行数。
pub struct SpawnBufferRows;

impl SpawnBufferRows {
    pub const COUNT: u16 = 4;
}

/// 余白行を含む盤面総行数。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct TotalRows(u16);

impl TotalRows {
    pub(crate) const fn get(self) -> u16 {
        self.0
    }
}

/// 盤面寸法を表す値オブジェクト。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BoardSize {
    width: BoardWidth,
    height: BoardHeight,
}

impl BoardSize {
    pub const fn new(width: BoardWidth, height: BoardHeight) -> Self {
        Self { width, height }
    }

    pub const fn width(self) -> BoardWidth {
        self.width
    }

    pub const fn height(self) -> BoardHeight {
        self.height
    }

    pub const fn total_rows(self) -> TotalRows {
        match self.height.get().checked_add(SpawnBufferRows::COUNT) {
            Some(total) => TotalRows(total),
            None => TotalRows(u16::MAX),
        }
    }

    /// 可視領域の上段から床（`y = 0`）へ降りる行イテレータ。
    pub const fn visible_rows_top_down(self) -> VisibleRowsTopDown {
        VisibleRowsTopDown {
            remaining: self.height.get(),
        }
    }

    /// 左端から右端へ進む列イテレータ。
    pub const fn cols(self) -> ColIter {
        ColIter {
            width: self.width,
            next_col: 0,
        }
    }
}

/// 可視行の降順イテレータ。
pub struct VisibleRowsTopDown {
    remaining: u16,
}

impl Iterator for VisibleRowsTopDown {
    type Item = RowIndex;

    fn next(&mut self) -> Option<Self::Item> {
        let next_remaining = self.remaining.checked_sub(1)?;
        self.remaining = next_remaining;
        Some(RowIndex(next_remaining))
    }
}

/// 列番号の昇順イテレータ。
pub struct ColIter {
    width: BoardWidth,
    next_col: u16,
}

impl Iterator for ColIter {
    type Item = ColIndex;

    fn next(&mut self) -> Option<Self::Item> {
        if self.next_col < self.width.get() {
            let current = self.next_col;
            self.next_col = self.next_col.saturating_add(1);
            Some(ColIndex(current))
        } else {
            None
        }
    }
}

/// 盤面内の確定列番号（`0..width`）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ColIndex(u16);

impl ColIndex {
    pub(crate) const fn as_usize(self) -> usize {
        self.0 as usize
    }
}

/// 盤面内の確定行番号（`0..total_rows`、床が `0`）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RowIndex(u16);

impl RowIndex {
    pub const fn visibility_zone(self, height: BoardHeight) -> VisibilityZone {
        if self.0 < height.get() {
            VisibilityZone::Visible
        } else {
            VisibilityZone::BufferZone
        }
    }

    pub(crate) const fn as_usize(self) -> usize {
        self.0 as usize
    }
}

/// 行の可視領域区分。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VisibilityZone {
    Visible,
    BufferZone,
}

/// 確定セル座標（底面基準・上向き正）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CellPos {
    col: ColIndex,
    row: RowIndex,
}

impl CellPos {
    pub const fn new(col: ColIndex, row: RowIndex) -> Self {
        Self { col, row }
    }

    pub const fn col(self) -> ColIndex {
        self.col
    }

    pub const fn row(self) -> RowIndex {
        self.row
    }
}

/// ローカル相対セル座標。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CellOffset {
    dx: i16,
    dy: i16,
}

impl CellOffset {
    pub const fn new(dx: i16, dy: i16) -> Self {
        Self { dx, dy }
    }

    pub(crate) const fn dx(self) -> i16 {
        self.dx
    }

    pub(crate) const fn dy(self) -> i16 {
        self.dy
    }
}

/// SRS 壁蹴りオフセット。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KickOffset {
    dx: i16,
    dy: i16,
}

impl KickOffset {
    pub const ZERO: Self = Self { dx: 0, dy: 0 };

    pub const fn new(dx: i16, dy: i16) -> Self {
        Self { dx, dy }
    }
}

/// 初期スポーン位置計算用の定数群。
pub struct SpawnOffset;

impl SpawnOffset {
    pub const TOP_MARGIN: i16 = 3;
    pub const CENTER_DIVISOR: i16 = 2;
}

/// 水平移動方向。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HorizontalDir {
    Left,
    Right,
}

impl HorizontalDir {
    pub const DELTA_LEFT: i16 = -1;
    pub const DELTA_RIGHT: i16 = 1;

    const fn delta_x(self) -> i16 {
        match self {
            Self::Left => Self::DELTA_LEFT,
            Self::Right => Self::DELTA_RIGHT,
        }
    }
}

/// 垂直降下の進行比較結果。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VerticalProgress {
    ReachedNewLow,
    SameOrHigher,
}

/// ハードドロップ等の降下段数。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct DropDistance(u16);

impl DropDistance {
    pub const ZERO: Self = Self(0);

    pub const fn is_nonzero(self) -> bool {
        self.0 > 0
    }

    pub(crate) const fn get(self) -> u16 {
        self.0
    }
}

/// 操作中ミノのローカル枠左下原点（壁際回転のため負値を許容）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AnchorPos {
    x: i16,
    y: i16,
}

impl AnchorPos {
    pub const fn spawn_for(size: BoardSize) -> Self {
        let width = size.width().get() as i16;
        let height = size.height().get() as i16;
        let span_margin = width.saturating_sub(TetrominoKind::BOUNDING_SPAN);
        let x = match span_margin.checked_div(SpawnOffset::CENTER_DIVISOR) {
            Some(v) => v,
            None => 0,
        };
        let y = height.saturating_sub(SpawnOffset::TOP_MARGIN);
        Self { x, y }
    }

    pub const fn shifted(self, offset: KickOffset) -> Option<Self> {
        let Some(x) = self.x.checked_add(offset.dx) else {
            return None;
        };
        let Some(y) = self.y.checked_add(offset.dy) else {
            return None;
        };
        Some(Self { x, y })
    }

    pub const fn step_horizontal(self, dir: HorizontalDir) -> Option<Self> {
        let Some(x) = self.x.checked_add(dir.delta_x()) else {
            return None;
        };
        Some(Self { x, y: self.y })
    }

    pub const fn step_down(self) -> Option<Self> {
        let Some(y) = self.y.checked_sub(1) else {
            return None;
        };
        Some(Self { x: self.x, y })
    }

    pub const fn resolve_cell(self, offset: CellOffset, size: BoardSize) -> Option<CellPos> {
        let Some(cx) = self.x.checked_add(offset.dx()) else {
            return None;
        };
        let Some(cy) = self.y.checked_add(offset.dy()) else {
            return None;
        };
        if cx < 0 || cy < 0 {
            return None;
        }
        let col_raw = cx as u16;
        let row_raw = cy as u16;
        if col_raw < size.width().get() && row_raw < size.total_rows().get() {
            Some(CellPos::new(ColIndex(col_raw), RowIndex(row_raw)))
        } else {
            None
        }
    }

    pub const fn compare_depth(self, lowest: Self) -> VerticalProgress {
        if self.y < lowest.y {
            VerticalProgress::ReachedNewLow
        } else {
            VerticalProgress::SameOrHigher
        }
    }

    pub const fn vertical_distance_to(self, lower: Self) -> DropDistance {
        let diff = self.y.saturating_sub(lower.y);
        if diff <= 0 {
            DropDistance::ZERO
        } else {
            DropDistance(diff as u16)
        }
    }
}
