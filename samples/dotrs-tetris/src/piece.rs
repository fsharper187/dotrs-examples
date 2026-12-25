use dotrs::System::Random;

use crate::domain::{AnchorPos, CellOffset, GlyphPalette, KickOffset, RngSeed};

/// 7 種類のテトロミノ。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TetrominoKind {
    I,
    O,
    T,
    S,
    Z,
    J,
    L,
}

impl TetrominoKind {
    pub const BOUNDING_SPAN: i16 = 4;
    pub const CELL_COUNT: usize = 4;
    pub const KIND_COUNT: usize = 7;
    pub const ALL: [Self; Self::KIND_COUNT] = [
        Self::I,
        Self::O,
        Self::T,
        Self::S,
        Self::Z,
        Self::J,
        Self::L,
    ];

    const fn bit_flag(self) -> u8 {
        match self {
            Self::I => 0b0000_0001,
            Self::O => 0b0000_0010,
            Self::T => 0b0000_0100,
            Self::S => 0b0000_1000,
            Self::Z => 0b0001_0000,
            Self::J => 0b0010_0000,
            Self::L => 0b0100_0000,
        }
    }

    pub const fn as_tag(self) -> &'static str {
        match self {
            Self::I => "I",
            Self::O => "O",
            Self::T => "T",
            Self::S => "S",
            Self::Z => "Z",
            Self::J => "J",
            Self::L => "L",
        }
    }

    pub const fn ascii_cell(self) -> &'static str {
        match self {
            Self::I => "II",
            Self::O => "OO",
            Self::T => "TT",
            Self::S => "SS",
            Self::Z => "ZZ",
            Self::J => "JJ",
            Self::L => "LL",
        }
    }

    pub const fn ansi_color(self) -> &'static str {
        match self {
            Self::I => GlyphPalette::ANSI_I,
            Self::O => GlyphPalette::ANSI_O,
            Self::T => GlyphPalette::ANSI_T,
            Self::S => GlyphPalette::ANSI_S,
            Self::Z => GlyphPalette::ANSI_Z,
            Self::J => GlyphPalette::ANSI_J,
            Self::L => GlyphPalette::ANSI_L,
        }
    }

    /// 指定回転状態における 4 セルのローカル相対座標（左下原点・上向き正）。
    pub const fn cell_offsets(self, rotation: RotationState) -> [CellOffset; Self::CELL_COUNT] {
        use RotationState::{East, North, South, West};
        match (self, rotation) {
            (Self::I, North) => offs([(0, 2), (1, 2), (2, 2), (3, 2)]),
            (Self::I, East) => offs([(2, 3), (2, 2), (2, 1), (2, 0)]),
            (Self::I, South) => offs([(0, 1), (1, 1), (2, 1), (3, 1)]),
            (Self::I, West) => offs([(1, 3), (1, 2), (1, 1), (1, 0)]),

            (Self::O, _) => offs([(1, 1), (2, 1), (1, 2), (2, 2)]),

            (Self::T, North) => offs([(0, 1), (1, 1), (2, 1), (1, 2)]),
            (Self::T, East) => offs([(1, 2), (1, 1), (1, 0), (2, 1)]),
            (Self::T, South) => offs([(0, 1), (1, 1), (2, 1), (1, 0)]),
            (Self::T, West) => offs([(1, 2), (1, 1), (1, 0), (0, 1)]),

            (Self::S, North) => offs([(0, 1), (1, 1), (1, 2), (2, 2)]),
            (Self::S, East) => offs([(1, 2), (1, 1), (2, 1), (2, 0)]),
            (Self::S, South) => offs([(0, 0), (1, 0), (1, 1), (2, 1)]),
            (Self::S, West) => offs([(0, 2), (0, 1), (1, 1), (1, 0)]),

            (Self::Z, North) => offs([(0, 2), (1, 2), (1, 1), (2, 1)]),
            (Self::Z, East) => offs([(2, 2), (2, 1), (1, 1), (1, 0)]),
            (Self::Z, South) => offs([(0, 1), (1, 1), (1, 0), (2, 0)]),
            (Self::Z, West) => offs([(1, 2), (1, 1), (0, 1), (0, 0)]),

            (Self::J, North) => offs([(0, 2), (0, 1), (1, 1), (2, 1)]),
            (Self::J, East) => offs([(1, 2), (2, 2), (1, 1), (1, 0)]),
            (Self::J, South) => offs([(0, 1), (1, 1), (2, 1), (2, 0)]),
            (Self::J, West) => offs([(1, 2), (1, 1), (0, 0), (1, 0)]),

            (Self::L, North) => offs([(0, 1), (1, 1), (2, 1), (2, 2)]),
            (Self::L, East) => offs([(1, 2), (1, 1), (1, 0), (2, 0)]),
            (Self::L, South) => offs([(0, 0), (0, 1), (1, 1), (2, 1)]),
            (Self::L, West) => offs([(0, 2), (1, 2), (1, 1), (1, 0)]),
        }
    }

    /// SRS 壁蹴りオフセット候補列を返す（`O` ミノは原点のみ）。
    pub const fn kick_candidates(
        self,
        from: RotationState,
        to: RotationState,
    ) -> &'static [KickOffset] {
        match self {
            Self::O => &O_KICKS,
            Self::I => i_kick_table(from, to),
            Self::T | Self::S | Self::Z | Self::J | Self::L => jlstz_kick_table(from, to),
        }
    }
}

const fn offs(
    raw: [(i16, i16); TetrominoKind::CELL_COUNT],
) -> [CellOffset; TetrominoKind::CELL_COUNT] {
    let [a, b, c, d] = raw;
    [
        CellOffset::new(a.0, a.1),
        CellOffset::new(b.0, b.1),
        CellOffset::new(c.0, c.1),
        CellOffset::new(d.0, d.1),
    ]
}

const fn kicks(raw: [(i16, i16); SRS_KICK_COUNT]) -> [KickOffset; SRS_KICK_COUNT] {
    let [a, b, c, d, e] = raw;
    [
        KickOffset::new(a.0, a.1),
        KickOffset::new(b.0, b.1),
        KickOffset::new(c.0, c.1),
        KickOffset::new(d.0, d.1),
        KickOffset::new(e.0, e.1),
    ]
}

const SRS_KICK_COUNT: usize = 5;
const O_KICKS: [KickOffset; 1] = [KickOffset::ZERO];

const JLSTZ_N_TO_E: [KickOffset; SRS_KICK_COUNT] =
    kicks([(0, 0), (-1, 0), (-1, 1), (0, -2), (-1, -2)]);
const JLSTZ_E_TO_N: [KickOffset; SRS_KICK_COUNT] = kicks([(0, 0), (1, 0), (1, -1), (0, 2), (1, 2)]);
const JLSTZ_E_TO_S: [KickOffset; SRS_KICK_COUNT] = kicks([(0, 0), (1, 0), (1, -1), (0, 2), (1, 2)]);
const JLSTZ_S_TO_E: [KickOffset; SRS_KICK_COUNT] =
    kicks([(0, 0), (-1, 0), (-1, 1), (0, -2), (-1, -2)]);
const JLSTZ_S_TO_W: [KickOffset; SRS_KICK_COUNT] =
    kicks([(0, 0), (1, 0), (1, 1), (0, -2), (1, -2)]);
const JLSTZ_W_TO_S: [KickOffset; SRS_KICK_COUNT] =
    kicks([(0, 0), (-1, 0), (-1, -1), (0, 2), (-1, 2)]);
const JLSTZ_W_TO_N: [KickOffset; SRS_KICK_COUNT] =
    kicks([(0, 0), (-1, 0), (-1, -1), (0, 2), (-1, 2)]);
const JLSTZ_N_TO_W: [KickOffset; SRS_KICK_COUNT] =
    kicks([(0, 0), (1, 0), (1, 1), (0, -2), (1, -2)]);

const I_N_TO_E: [KickOffset; SRS_KICK_COUNT] = kicks([(0, 0), (-2, 0), (1, 0), (-2, -1), (1, 2)]);
const I_E_TO_N: [KickOffset; SRS_KICK_COUNT] = kicks([(0, 0), (2, 0), (-1, 0), (2, 1), (-1, -2)]);
const I_E_TO_S: [KickOffset; SRS_KICK_COUNT] = kicks([(0, 0), (-1, 0), (2, 0), (-1, 2), (2, -1)]);
const I_S_TO_E: [KickOffset; SRS_KICK_COUNT] = kicks([(0, 0), (1, 0), (-2, 0), (1, -2), (-2, 1)]);
const I_S_TO_W: [KickOffset; SRS_KICK_COUNT] = kicks([(0, 0), (2, 0), (-1, 0), (2, 1), (-1, -2)]);
const I_W_TO_S: [KickOffset; SRS_KICK_COUNT] = kicks([(0, 0), (-2, 0), (1, 0), (-2, -1), (1, 2)]);
const I_W_TO_N: [KickOffset; SRS_KICK_COUNT] = kicks([(0, 0), (1, 0), (-2, 0), (1, -2), (-2, 1)]);
const I_N_TO_W: [KickOffset; SRS_KICK_COUNT] = kicks([(0, 0), (-1, 0), (2, 0), (-1, 2), (2, -1)]);

const fn jlstz_kick_table(from: RotationState, to: RotationState) -> &'static [KickOffset] {
    use RotationState::{East, North, South, West};
    match (from, to) {
        (North, East) => &JLSTZ_N_TO_E,
        (East, North) => &JLSTZ_E_TO_N,
        (East, South) => &JLSTZ_E_TO_S,
        (South, East) => &JLSTZ_S_TO_E,
        (South, West) => &JLSTZ_S_TO_W,
        (West, South) => &JLSTZ_W_TO_S,
        (West, North) => &JLSTZ_W_TO_N,
        (North, West) => &JLSTZ_N_TO_W,
        _ => &O_KICKS,
    }
}

const fn i_kick_table(from: RotationState, to: RotationState) -> &'static [KickOffset] {
    use RotationState::{East, North, South, West};
    match (from, to) {
        (North, East) => &I_N_TO_E,
        (East, North) => &I_E_TO_N,
        (East, South) => &I_E_TO_S,
        (South, East) => &I_S_TO_E,
        (South, West) => &I_S_TO_W,
        (West, South) => &I_W_TO_S,
        (West, North) => &I_W_TO_N,
        (North, West) => &I_N_TO_W,
        _ => &O_KICKS,
    }
}

/// テトロミノの回転状態。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RotationState {
    North,
    East,
    South,
    West,
}

impl RotationState {
    pub const fn rotate(self, dir: RotationDir) -> Self {
        match (self, dir) {
            (Self::North, RotationDir::Cw) => Self::East,
            (Self::East, RotationDir::Cw) => Self::South,
            (Self::South, RotationDir::Cw) => Self::West,
            (Self::West, RotationDir::Cw) => Self::North,
            (Self::North, RotationDir::Ccw) => Self::West,
            (Self::West, RotationDir::Ccw) => Self::South,
            (Self::South, RotationDir::Ccw) => Self::East,
            (Self::East, RotationDir::Ccw) => Self::North,
        }
    }
}

/// 回転方向。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RotationDir {
    Cw,
    Ccw,
}

/// 操作中またはゴースト表示対象のピース状態。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ActivePiece {
    kind: TetrominoKind,
    rotation: RotationState,
    anchor: AnchorPos,
}

impl ActivePiece {
    pub const fn new(kind: TetrominoKind, rotation: RotationState, anchor: AnchorPos) -> Self {
        Self {
            kind,
            rotation,
            anchor,
        }
    }

    pub const fn kind(self) -> TetrominoKind {
        self.kind
    }

    pub const fn rotation(self) -> RotationState {
        self.rotation
    }

    pub const fn anchor(self) -> AnchorPos {
        self.anchor
    }

    pub const fn cell_offsets(self) -> [CellOffset; TetrominoKind::CELL_COUNT] {
        self.kind.cell_offsets(self.rotation)
    }

    pub const fn with_anchor(self, anchor: AnchorPos) -> Self {
        Self { anchor, ..self }
    }

    pub const fn with_rotation_and_anchor(
        self,
        rotation: RotationState,
        anchor: AnchorPos,
    ) -> Self {
        Self {
            rotation,
            anchor,
            ..self
        }
    }
}

/// 添字ゼロのビットマスク走査式 7-Bag 抽選器。
#[derive(Clone, Debug)]
pub struct SevenBag {
    rng: Random,
    remaining_mask: u8,
}

impl SevenBag {
    pub const FULL_MASK: u8 = 0b0111_1111;

    pub fn new(seed: RngSeed) -> Self {
        Self {
            rng: Random::from_seed(seed.get()),
            remaining_mask: Self::FULL_MASK,
        }
    }

    pub fn draw(&mut self) -> TetrominoKind {
        if self.remaining_mask == 0 {
            self.remaining_mask = Self::FULL_MASK;
        }
        let available = self.remaining_mask.count_ones() as i32;
        let pick_idx = self.rng.next_i32(0, available) as usize;
        let chosen = TetrominoKind::ALL
            .iter()
            .copied()
            .filter(|kind| (self.remaining_mask & kind.bit_flag()) != 0)
            .nth(pick_idx);
        let kind = match chosen {
            Some(k) => k,
            None => TetrominoKind::I,
        };
        self.remaining_mask &= !kind.bit_flag();
        kind
    }
}

/// 先読み 3 個を保持するネクストキュー（添字ゼロ固定保持）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NextQueue {
    first: TetrominoKind,
    second: TetrominoKind,
    third: TetrominoKind,
}

impl NextQueue {
    pub const PREVIEW_LEN: usize = 3;

    pub fn new(bag: &mut SevenBag) -> Self {
        Self {
            first: bag.draw(),
            second: bag.draw(),
            third: bag.draw(),
        }
    }

    pub fn pop_and_refill(&mut self, bag: &mut SevenBag) -> TetrominoKind {
        let out = self.first;
        self.first = self.second;
        self.second = self.third;
        self.third = bag.draw();
        out
    }

    pub const fn preview(self) -> [TetrominoKind; Self::PREVIEW_LEN] {
        [self.first, self.second, self.third]
    }
}
