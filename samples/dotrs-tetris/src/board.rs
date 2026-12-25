use alloc::vec;
use alloc::vec::Vec;

use crate::domain::{
    AnchorPos, BoardOccupancy, BoardSize, CellOffset, CellPos, ColIndex, LineClearCount, TSpinFlag,
    VisibilityZone,
};
use crate::piece::{ActivePiece, TetrominoKind};

/// 盤面の 1 セル状態。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CellState {
    Empty,
    Occupied(TetrominoKind),
}

/// 配置可能性の判定結果。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlacementCheck {
    Valid,
    Blocked,
}

/// 固定時における可視領域への露出状態（Lock Out 判定用）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LockVisibility {
    HasVisibleCell,
    EntirelyAboveSkyline,
}

/// 底面基準盤面の 1 行。
#[derive(Clone, Debug)]
struct BoardRow {
    cells: Vec<CellState>,
}

impl BoardRow {
    fn new_empty(size: BoardSize) -> Self {
        let width = size.width().as_usize_for_alloc();
        Self {
            cells: vec![CellState::Empty; width],
        }
    }

    fn is_full(&self) -> bool {
        self.cells
            .iter()
            .all(|cell| matches!(cell, CellState::Occupied(_)))
    }

    fn is_empty(&self) -> bool {
        self.cells
            .iter()
            .all(|cell| matches!(cell, CellState::Empty))
    }

    fn get(&self, col: ColIndex) -> CellState {
        match self.cells.get(col.as_usize()) {
            Some(&cell) => cell,
            None => CellState::Empty,
        }
    }

    fn set(&mut self, col: ColIndex, state: CellState) {
        if let Some(slot) = self.cells.get_mut(col.as_usize()) {
            *slot = state;
        }
    }
}

/// 底面基準（`y = 0` が床）で管理するテトリス盤面。
#[derive(Clone, Debug)]
pub struct Board {
    size: BoardSize,
    rows: Vec<BoardRow>,
}

impl Board {
    const T_CORNER_SPAN: i16 = 2;

    pub fn new(size: BoardSize) -> Self {
        let total = size.total_rows().as_usize_for_alloc();
        let mut rows = Vec::with_capacity(total);
        for _ in 0..total {
            rows.push(BoardRow::new_empty(size));
        }
        Self { size, rows }
    }

    pub const fn size(&self) -> BoardSize {
        self.size
    }

    pub fn cell_at(&self, pos: CellPos) -> CellState {
        match self.rows.get(pos.row().as_usize()) {
            Some(row) => row.get(pos.col()),
            None => CellState::Empty,
        }
    }

    pub fn check_piece(&self, piece: ActivePiece) -> PlacementCheck {
        for offset in piece.cell_offsets() {
            let Some(pos) = piece.anchor().resolve_cell(offset, self.size) else {
                return PlacementCheck::Blocked;
            };
            if !matches!(self.cell_at(pos), CellState::Empty) {
                return PlacementCheck::Blocked;
            }
        }
        PlacementCheck::Valid
    }

    /// ピースを固定し、全 4 セルが可視領域外（Lock Out）かどうかを返す。
    pub fn lock_piece(&mut self, piece: ActivePiece) -> LockVisibility {
        let mut has_visible = false;
        let kind = piece.kind();
        for offset in piece.cell_offsets() {
            if let Some(pos) = piece.anchor().resolve_cell(offset, self.size) {
                if matches!(
                    pos.row().visibility_zone(self.size.height()),
                    VisibilityZone::Visible
                ) {
                    has_visible = true;
                }
                if let Some(row) = self.rows.get_mut(pos.row().as_usize()) {
                    row.set(pos.col(), CellState::Occupied(kind));
                }
            }
        }
        if has_visible {
            LockVisibility::HasVisibleCell
        } else {
            LockVisibility::EntirelyAboveSkyline
        }
    }

    /// `retain` による添字ゼロ行消去を実行し、消去行数を返す。
    pub fn clear_full_rows(&mut self) -> LineClearCount {
        let before = self.rows.len();
        self.rows.retain(|row| !row.is_full());
        let removed = before.saturating_sub(self.rows.len());
        for _ in 0..removed {
            self.rows.push(BoardRow::new_empty(self.size));
        }
        LineClearCount::from_removed_rows(removed)
    }

    pub fn occupancy(&self) -> BoardOccupancy {
        if self.rows.iter().all(BoardRow::is_empty) {
            BoardOccupancy::Empty
        } else {
            BoardOccupancy::HasBlocks
        }
    }

    /// 3-Corner 条件（3×3 枠の四隅のうち 3 箇所以上が盤面外または固定ブロック）を判定する。
    pub fn check_t_corners(&self, anchor: AnchorPos) -> TSpinFlag {
        let corners = [
            CellOffset::new(0, 0),
            CellOffset::new(Self::T_CORNER_SPAN, 0),
            CellOffset::new(0, Self::T_CORNER_SPAN),
            CellOffset::new(Self::T_CORNER_SPAN, Self::T_CORNER_SPAN),
        ];
        let mut filled = 0usize;
        for corner in corners {
            let blocked = match anchor.resolve_cell(corner, self.size) {
                None => true,
                Some(pos) => !matches!(self.cell_at(pos), CellState::Empty),
            };
            if blocked {
                filled = filled.saturating_add(1);
            }
        }
        if filled >= TSpinFlag::MIN_FILLED_CORNERS {
            TSpinFlag::TSpin
        } else {
            TSpinFlag::NotTSpin
        }
    }
}

trait AllocLen {
    fn as_usize_for_alloc(self) -> usize;
}

impl AllocLen for crate::domain::BoardWidth {
    fn as_usize_for_alloc(self) -> usize {
        self.get() as usize
    }
}

impl AllocLen for crate::domain::TotalRows {
    fn as_usize_for_alloc(self) -> usize {
        self.get() as usize
    }
}
