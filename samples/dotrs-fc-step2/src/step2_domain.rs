use alloc::format;
use alloc::string::String;
use core::fmt;
use dotrs_fc_core::{CpuAddr, FcError, MapperId, format_hex_u8, format_hex_u16};

/// `dotrs-fc-step2` 共通結果型です。
pub type Step2Result<T> = Result<T, Step2Error>;

/// OAM エントリの属性バイト（byte 2）を表す値オブジェクトです。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SpriteAttr(u8);

impl SpriteAttr {
    pub const PALETTE_MASK: u8 = 0x03;
    pub const IMPLEMENTED_BITS_MASK: u8 = 0xE3;
    pub const PRIORITY_BEHIND_BG: u8 = 0x20;
    pub const FLIP_HORIZONTAL: u8 = 0x40;
    pub const FLIP_VERTICAL: u8 = 0x80;
    pub const DISPLAY_PALETTE_BASE: u8 = 4;
    pub const ZERO: Self = Self(0);

    pub const fn new(raw: u8) -> Self {
        Self(raw & Self::IMPLEMENTED_BITS_MASK)
    }

    pub const fn raw(self) -> u8 {
        self.0
    }

    pub const fn palette_index(self) -> u8 {
        self.0 & Self::PALETTE_MASK
    }

    pub const fn display_palette_index(self) -> u8 {
        self.palette_index()
            .wrapping_add(Self::DISPLAY_PALETTE_BASE)
    }

    pub const fn behind_bg(self) -> bool {
        (self.0 & Self::PRIORITY_BEHIND_BG) != 0
    }

    pub const fn flip_h(self) -> bool {
        (self.0 & Self::FLIP_HORIZONTAL) != 0
    }

    pub const fn flip_v(self) -> bool {
        (self.0 & Self::FLIP_VERTICAL) != 0
    }
}

/// Primary OAM 内の 1 スプライト（4 バイト）を表す値オブジェクトです。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OamEntry {
    pub y_byte: u8,
    pub tile_index: u8,
    pub attr: SpriteAttr,
    pub x_byte: u8,
}

impl OamEntry {
    pub const PRIMARY_COUNT: usize = 64;
    pub const SECONDARY_COUNT: usize = 8;
    pub const ENTRY_BYTES: usize = 4;
    pub const PRIMARY_BYTES: usize = 256;
    pub const ATTR_BYTE_OFFSET: usize = 2;
    pub const ATTR_OFFSET_MASK: usize = 0x03;
    pub const HIDDEN_Y_THRESHOLD: u8 = 0xEF;
    pub const DUMMY_TILE_INDEX: u8 = 0xFF;
    pub const EMPTY: Self = Self {
        y_byte: Self::DUMMY_TILE_INDEX,
        tile_index: Self::DUMMY_TILE_INDEX,
        attr: SpriteAttr::new(Self::DUMMY_TILE_INDEX),
        x_byte: Self::DUMMY_TILE_INDEX,
    };

    pub const fn from_bytes(y_byte: u8, tile_index: u8, attr_raw: u8, x_byte: u8) -> Self {
        Self {
            y_byte,
            tile_index,
            attr: SpriteAttr::new(attr_raw),
            x_byte,
        }
    }

    pub const fn is_visible_candidate(self) -> bool {
        self.y_byte < Self::HIDDEN_Y_THRESHOLD
    }

    /// `oam-dump` 出力行を整形します。
    pub fn format_dump_line(self, index: usize) -> String {
        let pri = if self.attr.behind_bg() {
            "Behind"
        } else {
            "Front"
        };
        let idx_str = if index < 10 {
            format!("0{index}")
        } else {
            format!("{index}")
        };
        format!(
            "oam[{idx_str}]: y={} tile={} attr={} (pal={} pri={pri} flip_h={} flip_v={}) x={}",
            format_hex_u8(self.y_byte),
            format_hex_u8(self.tile_index),
            format_hex_u8(self.attr.raw()),
            self.attr.display_palette_index(),
            self.attr.flip_h(),
            self.attr.flip_v(),
            format_hex_u8(self.x_byte)
        )
    }
}

/// スプライトサイズ種別（`PPUCTRL` bit5）です。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpriteSize {
    Size8x8,
    Size8x16,
}

impl SpriteSize {
    pub const WIDTH: u16 = 8;
    pub const HEIGHT_8X8: u16 = 8;
    pub const HEIGHT_8X16: u16 = 16;
    pub const SUB_TILE_MASK: u8 = 0xFE;
    pub const SUB_TILE_LOWER_BIT: u8 = 0x01;
    pub const TABLE_SELECT_BIT: u8 = 0x01;
    pub const TABLE_ADDR_SHIFT: u32 = 12;
    pub const TILE_ADDR_SHIFT: u32 = 4;
    pub const PLANE_MSB_OFFSET: u16 = 8;
    pub const DUMMY_8X16_LSB_ADDR: u16 = 0x1FF0;
    pub const DUMMY_8X16_MSB_ADDR: u16 = 0x1FF8;
    pub const DUMMY_8X8_TILE_OFFSET: u16 = 0x0FF0;
    pub const PATTERN_TABLE_1_BASE: u16 = 0x1000;
    pub const SPRITE_TABLE_CTRL_BIT: u8 = 0x08;
    pub const SIZE_8X16_CTRL_BIT: u8 = 0x20;
    pub const PIXEL_BIT_BASE: u8 = 7;

    pub const fn from_ppuctrl(ctrl_raw: u8) -> Self {
        if (ctrl_raw & Self::SIZE_8X16_CTRL_BIT) != 0 {
            Self::Size8x16
        } else {
            Self::Size8x8
        }
    }

    pub const fn height(self) -> u16 {
        match self {
            Self::Size8x8 => Self::HEIGHT_8X8,
            Self::Size8x16 => Self::HEIGHT_8X16,
        }
    }
}

/// RP2C02 スプライト評価・フェッチ・判定タイミング定数群です。
pub struct SpriteTimingSpec;

impl SpriteTimingSpec {
    pub const OAM_CLEAR_START_DOT: u16 = 1;
    pub const OAM_CLEAR_END_DOT: u16 = 64;
    pub const OAM_CLEAR_VALUE: u8 = 0xFF;
    pub const EVAL_START_DOT: u16 = 65;
    pub const EVAL_END_DOT: u16 = 256;
    pub const EVAL_DOTS_PER_ENTRY: u16 = 2;
    pub const FETCH_START_DOT: u16 = 257;
    pub const FETCH_END_DOT: u16 = 320;
    pub const FETCH_DOTS_PER_SLOT: u16 = 8;
    pub const FETCH_LSB_SUBDOT: u16 = 4;
    pub const FETCH_MSB_SUBDOT: u16 = 6;
    pub const SPRITE_ZERO_NO_HIT_X: u16 = 255;
    pub const LEFT_CLIP_WIDTH: u16 = 8;
    pub const OVERFLOW_BUG_OFFSET_MASK: usize = 0x03;
    pub const OVERFLOW_BUG_ADVANCE_STEPS: usize = 3;
    pub const PALETTE_SPRITE_BASE: u8 = 0x10;
    pub const PALETTE_INDEX_SHIFT: u32 = 2;
    pub const COLOR_VALUE_MASK: u8 = 0x3F;
    pub const VISIBLE_SCANLINE_END: u16 = 239;
    pub const PROMOTE_LAST_EVAL_SCANLINE: u16 = 238;
    pub const PRE_RENDER_SCANLINE: u16 = 261;
    pub const LAST_DOT: u16 = 340;
}

/// `$4014` OAM DMA 関連定数群です。
pub struct OamDmaSpec;

impl OamDmaSpec {
    pub const REG_ADDR: u16 = 0x4014;
    pub const TRANSFER_BYTES: usize = 256;
    pub const EVEN_CYCLE_STALL: u64 = 513;
    pub const ODD_CYCLE_STALL: u64 = 514;
    pub const PPU_DOTS_PER_CPU_CYCLE: u8 = 3;
}

/// 標準コントローラの個別ボタン定義（シリアル出力順ビット）です。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JoypadButton {
    A = 0x01,
    B = 0x02,
    Select = 0x04,
    Start = 0x08,
    Up = 0x10,
    Down = 0x20,
    Left = 0x40,
    Right = 0x80,
}

impl JoypadButton {
    pub const fn mask(self) -> u8 {
        self as u8
    }
}

/// 1P / 2P 標準コントローラの 8-bit 押下状態値オブジェクトです。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct JoypadButtons(u8);

impl JoypadButtons {
    pub const NONE: Self = Self(0x00);
    pub const UP_DOWN_MASK: u8 = (JoypadButton::Up as u8) | (JoypadButton::Down as u8);
    pub const LEFT_RIGHT_MASK: u8 = (JoypadButton::Left as u8) | (JoypadButton::Right as u8);

    pub const fn new(raw: u8) -> Self {
        Self(raw)
    }

    pub const fn raw(self) -> u8 {
        self.0
    }

    pub const fn with_button(self, button: JoypadButton) -> Self {
        Self(self.0 | button.mask())
    }

    pub const fn is_pressed(self, button: JoypadButton) -> bool {
        (self.0 & button.mask()) != 0
    }

    /// 十字キーの対向同時押し（上下／左右）を両方クリアして実機整合性を保ちます。
    pub const fn sanitize_dpad(self) -> Self {
        let mut bits = self.0;
        if (bits & Self::UP_DOWN_MASK) == Self::UP_DOWN_MASK {
            bits &= !Self::UP_DOWN_MASK;
        }
        if (bits & Self::LEFT_RIGHT_MASK) == Self::LEFT_RIGHT_MASK {
            bits &= !Self::LEFT_RIGHT_MASK;
        }
        Self(bits)
    }
}

/// `$4016` / `$4017` コントローラポートおよびオープンバス定数群です。
pub struct JoypadBusSpec;

impl JoypadBusSpec {
    pub const PORT1_ADDR: u16 = 0x4016;
    pub const PORT2_ADDR: u16 = 0x4017;
    pub const STROBE_BIT: u8 = 0x01;
    pub const SERIAL_BIT0_MASK: u8 = 0x01;
    pub const EXPANSION_BIT1_MASK: u8 = 0x02;
    pub const CPU_OPEN_BUS_MASK: u8 = 0xE0;
    pub const POWER_ON_DATA_BUS: u8 = 0x40;
    pub const POST_8TH_READ_FILL_BIT: u8 = 0x80;
}

/// Step 2 で対応するマッパー番号と NES 2.0 Submapper 定数です。
pub struct Step2MapperId;

impl Step2MapperId {
    pub const NROM: u16 = 0;
    pub const MMC1: u16 = 1;
    pub const UXROM: u16 = 2;
    pub const CNROM: u16 = 3;
    pub const SUBMAPPER_BUS_CONFLICTS: u8 = 2;
    pub const NES2_SUBMAPPER_SHIFT: u32 = 4;
    pub const NES2_SUBMAPPER_MASK: u8 = 0x0F;
    pub const NES2_BYTE8_INDEX: usize = 8;
    pub const NES2_FLAG7_INDEX: usize = 7;
    pub const NES2_FLAG7_MASK: u8 = 0x0C;
    pub const NES2_FLAG7_SIGNATURE: u8 = 0x08;
    pub const PRG_BANK_16K_BYTES: usize = 16_384;
    pub const CHR_BANK_4K_BYTES: usize = 4_096;
    pub const CHR_BANK_8K_BYTES: usize = 8_192;
    pub const PRG_RAM_BYTES: usize = 8_192;
    pub const PRG_WINDOW_16K_END: u16 = 0xBFFF;
    pub const CHR_WINDOW_4K_END: u16 = 0x0FFF;
    pub const CHR_WINDOW_MASK: u16 = 0x1FFF;
    pub const CHR_4K_OFFSET_MASK: u16 = 0x0FFF;
    pub const PRG_16K_OFFSET_MASK: u16 = 0x3FFF;
    pub const PRG_32K_OFFSET_MASK: u16 = 0x7FFF;
}

/// 実行クォータ上限・既定値定数群です。
pub struct Step2Quota;

impl Step2Quota {
    pub const DEFAULT_FRAMES: u32 = 1;
    pub const MIN_FRAMES: u32 = 1;
    pub const MAX_FRAMES: u32 = 3_600;
    pub const DEFAULT_OAM_DUMP_FRAMES: u32 = 1;
    pub const DEFAULT_MAX_STEPS: u64 = 10_000;
    pub const MIN_STEPS: u64 = 1;
    pub const MAX_STEPS_LIMIT: u64 = 5_000_000;
    pub const MAX_CPU_STEPS_PER_FRAME: u64 = 100_000;
    pub const MAX_SCRIPT_SEGMENTS: usize = 4_096;
    pub const MAX_SCRIPT_TOTAL_FRAMES: u64 = 36_000;
}

/// `trace-step2` で記録するハードウェアイベントです。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step2Event {
    Vblank {
        frame: u64,
        scanline: u16,
        dot: u16,
        cpu_cycle: u64,
    },
    Nmi {
        frame: u64,
        scanline: u16,
        dot: u16,
        cpu_cycle: u64,
        pc: CpuAddr,
    },
    OamDma {
        frame: u64,
        scanline: u16,
        dot: u16,
        cpu_cycle: u64,
        page: u8,
        start_oam_addr: u8,
        stall_cycles: u64,
    },
    Sprite0Hit {
        frame: u64,
        scanline: u16,
        dot: u16,
        cpu_cycle: u64,
        x: u16,
    },
    SpriteOverflow {
        frame: u64,
        scanline: u16,
        dot: u16,
        cpu_cycle: u64,
    },
    JoypadLatch {
        frame: u64,
        scanline: u16,
        dot: u16,
        cpu_cycle: u64,
        p1: JoypadButtons,
        p2: JoypadButtons,
    },
    MapperWrite {
        frame: u64,
        scanline: u16,
        dot: u16,
        cpu_cycle: u64,
        addr: CpuAddr,
        val: u8,
    },
}

impl Step2Event {
    pub fn format_event_line(&self) -> String {
        match *self {
            Self::Vblank {
                frame,
                scanline,
                dot,
                cpu_cycle,
            } => format!("EVENT VBLANK frame={frame} sl={scanline} dot={dot} cyc={cpu_cycle}"),
            Self::Nmi {
                frame,
                scanline,
                dot,
                cpu_cycle,
                pc,
            } => format!(
                "EVENT NMI frame={frame} sl={scanline} dot={dot} cyc={cpu_cycle} pc={}",
                format_hex_u16(pc.raw())
            ),
            Self::OamDma {
                frame,
                scanline,
                dot,
                cpu_cycle,
                page,
                start_oam_addr,
                stall_cycles,
            } => format!(
                "EVENT OAM_DMA frame={frame} sl={scanline} dot={dot} cyc={cpu_cycle} page={} oam_addr={} stall={stall_cycles}",
                format_hex_u8(page),
                format_hex_u8(start_oam_addr)
            ),
            Self::Sprite0Hit {
                frame,
                scanline,
                dot,
                cpu_cycle,
                x,
            } => format!(
                "EVENT SPRITE0_HIT frame={frame} sl={scanline} dot={dot} cyc={cpu_cycle} x={x}"
            ),
            Self::SpriteOverflow {
                frame,
                scanline,
                dot,
                cpu_cycle,
            } => {
                format!(
                    "EVENT SPRITE_OVERFLOW frame={frame} sl={scanline} dot={dot} cyc={cpu_cycle}"
                )
            }
            Self::JoypadLatch {
                frame,
                scanline,
                dot,
                cpu_cycle,
                p1,
                p2,
            } => format!(
                "EVENT JOYPAD_LATCH frame={frame} sl={scanline} dot={dot} cyc={cpu_cycle} p1={} p2={}",
                format_hex_u8(p1.raw()),
                format_hex_u8(p2.raw())
            ),
            Self::MapperWrite {
                frame,
                scanline,
                dot,
                cpu_cycle,
                addr,
                val,
            } => format!(
                "EVENT MAPPER_WRITE frame={frame} sl={scanline} dot={dot} cyc={cpu_cycle} addr={} val={}",
                format_hex_u16(addr.raw()),
                format_hex_u8(val)
            ),
        }
    }
}

/// `dotrs-fc-step2` で発生するドメインエラーです。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step2Error {
    Core(FcError),
    PpuError(&'static str),
    InvalidInputScript,
    QuotaExceeded,
    UnsupportedMapper(MapperId),
    InvalidArgument,
    IoError,
    SelftestFailed(&'static str),
}

impl From<FcError> for Step2Error {
    fn from(err: FcError) -> Self {
        Self::Core(err)
    }
}

impl fmt::Display for Step2Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Core(err) => write!(f, "{err}"),
            Self::PpuError(msg) => write!(f, "PPU エラー: {msg}"),
            Self::InvalidInputScript => write!(f, "入力スクリプトの構文または値が不正です"),
            Self::QuotaExceeded => write!(f, "実行上限クォータを超過しました"),
            Self::UnsupportedMapper(id) => {
                write!(f, "未対応のマッパー番号です: {}", id.raw())
            }
            Self::InvalidArgument => write!(f, "引数の形式または値が不正です"),
            Self::IoError => write!(f, "ファイル入出力エラーが発生しました"),
            Self::SelftestFailed(name) => write!(f, "Step 2 セルフテスト失敗: {name}"),
        }
    }
}
