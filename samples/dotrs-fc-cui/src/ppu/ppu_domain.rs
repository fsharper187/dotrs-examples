/// RP2C02 画面解像度・PPM・ASCII 要約出力の定数群です。
pub struct ScreenGeometry;

impl ScreenGeometry {
    pub const WIDTH: usize = 256;
    pub const HEIGHT: usize = 240;
    pub const PIXEL_COUNT: usize = 61_440;
    pub const RGB_CHANNELS: usize = 3;
    pub const RGB_BYTES: usize = 184_320;
    pub const LEFT_CLIP_PIXELS: usize = 8;
    pub const PPM_HEADER: &'static [u8] = b"P6\n256 240\n255\n";
    pub const PPM_HEADER_BYTES: usize = 15;
    pub const PPM_TOTAL_BYTES: usize = 184_335;
    pub const PLAIN_ASCII_COLS: usize = 64;
    pub const PLAIN_ASCII_ROWS: usize = 30;
    pub const PLAIN_ASCII_BLOCK_W: usize = 4;
    pub const PLAIN_ASCII_BLOCK_H: usize = 8;
    pub const PLAIN_ASCII_RAMP: [char; 10] = [' ', '.', ':', '-', '=', '+', '*', '#', '%', '@'];
    pub const LUMA_R_WEIGHT: u32 = 77;
    pub const LUMA_G_WEIGHT: u32 = 150;
    pub const LUMA_B_WEIGHT: u32 = 29;
    pub const LUMA_SHIFT_BITS: u32 = 8;
}

/// RP2C02 NTSC スキャンライン／ドット同期タイミング定数群です。
pub struct PpuTiming;

impl PpuTiming {
    pub const DOTS_PER_CPU_CYCLE: u8 = 3;
    pub const DOTS_PER_SCANLINE: u16 = 341;
    pub const LAST_DOT: u16 = 340;
    pub const SCANLINES_PER_FRAME: u16 = 262;
    pub const VISIBLE_SCANLINE_END: u16 = 239;
    pub const POST_RENDER_SCANLINE: u16 = 240;
    pub const VBLANK_SCANLINE_START: u16 = 241;
    pub const VBLANK_SCANLINE_END: u16 = 260;
    pub const PRE_RENDER_SCANLINE: u16 = 261;
    pub const EVENT_DOT: u16 = 1;
    pub const VISIBLE_FETCH_DOT_START: u16 = 1;
    pub const VISIBLE_FETCH_DOT_END: u16 = 256;
    pub const COPY_X_DOT: u16 = 257;
    pub const COPY_Y_DOT_START: u16 = 280;
    pub const COPY_Y_DOT_END: u16 = 304;
    pub const PREFETCH_DOT_START: u16 = 321;
    pub const PREFETCH_DOT_END: u16 = 336;
    pub const ODD_SKIP_CHECK_DOT: u16 = 339;
    pub const FETCH_CYCLE_MASK: u16 = 0x0007;
    pub const FETCH_STEP_NT: u16 = 2;
    pub const FETCH_STEP_AT: u16 = 4;
    pub const FETCH_STEP_BG_LSB: u16 = 6;
    pub const FETCH_STEP_BG_MSB: u16 = 0;
    pub const EVEN_FRAME_DOTS: u64 = 89_342;
    pub const ODD_FRAME_SKIP_DOTS: u64 = 89_341;
}

/// PPU 14-bit メモリ空間および内部 RAM・タイル属性の定数群です。
pub struct PpuMemoryMap;

impl PpuMemoryMap {
    pub const ADDR_MASK: u16 = 0x3FFF;
    pub const CHR_START: u16 = 0x0000;
    pub const CHR_TABLE1_START: u16 = 0x1000;
    pub const CHR_END: u16 = 0x1FFF;
    pub const NAMETABLE_START: u16 = 0x2000;
    pub const NAMETABLE_END: u16 = 0x2FFF;
    pub const NAMETABLE_MIRROR_END: u16 = 0x3EFF;
    pub const NAMETABLE_MIRROR_MASK: u16 = 0x2FFF;
    pub const NAMETABLE_ADDR_MASK: u16 = 0x0FFF;
    pub const NAMETABLE_TABLE_SHIFT: u32 = 10;
    pub const NAMETABLE_TABLE_MASK: u16 = 0x0003;
    pub const NAMETABLE_OFFSET_MASK: u16 = 0x03FF;
    pub const NAMETABLE_PAGE_BYTES: usize = 1_024;
    pub const CIRAM_FOUR_SCREEN_BYTES: usize = 4_096;
    pub const PALETTE_START: u16 = 0x3F00;
    pub const PALETTE_END: u16 = 0x3FFF;
    pub const PALETTE_MASK: u16 = 0x001F;
    pub const PALETTE_RAM_BYTES: usize = 32;
    pub const PALETTE_BG_MIRROR_CHECK: usize = 0x13;
    pub const PALETTE_BG_MIRROR_VALUE: usize = 0x10;
    pub const PALETTE_BG_MIRROR_MASK: usize = 0x0F;
    pub const PALETTE_COLOR_VALUE_MASK: u8 = 0x3F;
    pub const PALETTE_INDEX_SHIFT: u32 = 2;
    pub const OAM_BYTES: usize = 256;
    pub const ATTR_BASE: u16 = 0x23C0;
    pub const ATTR_COARSE_Y_SHIFT: u32 = 4;
    pub const ATTR_COARSE_Y_MASK: u16 = 0x0038;
    pub const ATTR_COARSE_X_SHIFT: u32 = 2;
    pub const ATTR_COARSE_X_MASK: u16 = 0x0007;
    pub const ATTR_QUAD_Y_MASK: u16 = 0x0004;
    pub const ATTR_QUAD_X_MASK: u16 = 0x0002;
    pub const ATTR_PALETTE_MASK: u8 = 0x03;
    pub const ATTR_BIT1_MASK: u8 = 0x02;
    pub const ATTR_FULL_BYTE: u16 = 0x00FF;
    pub const SHIFT_HIGH_BYTE_MASK: u16 = 0xFF00;
    pub const SHIFT_TOP_BIT: u8 = 15;
    pub const CHR_TILE_BYTES: usize = 16;
    pub const CHR_TILE_SHIFT: u32 = 4;
    pub const CHR_PLANE_MSB_OFFSET: u16 = 8;
    pub const PIXEL_PAT_ZERO: u8 = 0;
    pub const IO_LATCH_PALETTE_HIGH_MASK: u8 = 0xC0;
}

/// CPU バスから見える PPU レジスタ番号（`$2000..=$2007`）定数です。
pub struct PpuRegIndex;

impl PpuRegIndex {
    pub const CPU_BASE: u16 = 0x2000;
    pub const MASK_3BIT: u8 = 0x07;
    pub const CTRL: u8 = 0;
    pub const MASK: u8 = 1;
    pub const STATUS: u8 = 2;
    pub const OAM_ADDR: u8 = 3;
    pub const OAM_DATA: u8 = 4;
    pub const SCROLL: u8 = 5;
    pub const ADDR: u8 = 6;
    pub const DATA: u8 = 7;
}

/// `$2000` `PPUCTRL` レジスタ値オブジェクトです。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PpuCtrl(u8);

impl PpuCtrl {
    pub const NAMETABLE_BITS: u8 = 0x03;
    pub const VRAM_INC_32: u8 = 0x04;
    pub const SPRITE_TABLE_UPPER: u8 = 0x08;
    pub const BG_TABLE_UPPER: u8 = 0x10;
    pub const SPRITE_SIZE_8X16: u8 = 0x20;
    pub const NMI_ENABLE: u8 = 0x80;
    pub const VRAM_STEP_SHORT: u16 = 1;
    pub const VRAM_STEP_LONG: u16 = 32;
    pub const ZERO: Self = Self(0);

    pub const fn new(raw: u8) -> Self {
        Self(raw)
    }

    pub const fn raw(self) -> u8 {
        self.0
    }

    pub const fn vram_step(self) -> u16 {
        if (self.0 & Self::VRAM_INC_32) != 0 {
            Self::VRAM_STEP_LONG
        } else {
            Self::VRAM_STEP_SHORT
        }
    }

    pub const fn bg_pattern_base(self) -> u16 {
        if (self.0 & Self::BG_TABLE_UPPER) != 0 {
            PpuMemoryMap::CHR_TABLE1_START
        } else {
            PpuMemoryMap::CHR_START
        }
    }

    pub const fn nmi_enabled(self) -> bool {
        (self.0 & Self::NMI_ENABLE) != 0
    }
}

/// `$2001` `PPUMASK` レジスタ値オブジェクトです。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PpuMask(u8);

impl PpuMask {
    pub const GREYSCALE: u8 = 0x01;
    pub const SHOW_BG_LEFT8: u8 = 0x02;
    pub const SHOW_SPRITES_LEFT8: u8 = 0x04;
    pub const SHOW_BG: u8 = 0x08;
    pub const SHOW_SPRITES: u8 = 0x10;
    pub const COLOR_MASK_FULL: u8 = 0x3F;
    pub const COLOR_MASK_GREY: u8 = 0x30;
    pub const ZERO: Self = Self(0);

    pub const fn new(raw: u8) -> Self {
        Self(raw)
    }

    pub const fn raw(self) -> u8 {
        self.0
    }

    pub const fn show_bg(self) -> bool {
        (self.0 & Self::SHOW_BG) != 0
    }

    pub const fn show_bg_left8(self) -> bool {
        (self.0 & Self::SHOW_BG_LEFT8) != 0
    }

    pub const fn show_sprites(self) -> bool {
        (self.0 & Self::SHOW_SPRITES) != 0
    }

    pub const fn show_sprites_left8(self) -> bool {
        (self.0 & Self::SHOW_SPRITES_LEFT8) != 0
    }

    pub const fn rendering_enabled(self) -> bool {
        (self.0 & (Self::SHOW_BG | Self::SHOW_SPRITES)) != 0
    }

    pub const fn color_mask(self) -> u8 {
        if (self.0 & Self::GREYSCALE) != 0 {
            Self::COLOR_MASK_GREY
        } else {
            Self::COLOR_MASK_FULL
        }
    }
}

/// `$2002` `PPUSTATUS` レジスタ値オブジェクトです。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PpuStatus(u8);

impl PpuStatus {
    pub const OPEN_BUS_MASK: u8 = 0x1F;
    pub const FLAG_BITS_MASK: u8 = 0xE0;
    pub const SPRITE_OVERFLOW: u8 = 0x20;
    pub const SPRITE_ZERO_HIT: u8 = 0x40;
    pub const VBLANK: u8 = 0x80;
    pub const ZERO: Self = Self(0);

    pub const fn new(raw: u8) -> Self {
        Self(raw)
    }

    pub const fn raw(self) -> u8 {
        self.0
    }

    pub const fn vblank(self) -> bool {
        (self.0 & Self::VBLANK) != 0
    }

    pub fn set_vblank(&mut self, active: bool) {
        if active {
            self.0 |= Self::VBLANK;
        } else {
            self.0 &= !Self::VBLANK;
        }
    }

    pub fn set_sprite_zero_hit(&mut self, active: bool) {
        if active {
            self.0 |= Self::SPRITE_ZERO_HIT;
        } else {
            self.0 &= !Self::SPRITE_ZERO_HIT;
        }
    }

    pub fn set_sprite_overflow(&mut self, active: bool) {
        if active {
            self.0 |= Self::SPRITE_OVERFLOW;
        } else {
            self.0 &= !Self::SPRITE_OVERFLOW;
        }
    }
}

/// Loopy 内部スクロール／アドレスレジスタ（`v`, `t`, `x`, `w`）です。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LoopyRegisters {
    pub v: u16,
    pub t: u16,
    pub x: u8,
    pub w: bool,
}

impl LoopyRegisters {
    pub const ADDR_15BIT_MASK: u16 = 0x7FFF;
    pub const COARSE_X_MASK: u16 = 0x001F;
    pub const COARSE_Y_MASK: u16 = 0x03E0;
    pub const COARSE_Y_SHIFT: u32 = 5;
    pub const NT_H_BIT: u16 = 0x0400;
    pub const NT_V_BIT: u16 = 0x0800;
    pub const NT_BOTH_MASK: u16 = 0x0C00;
    pub const FINE_Y_MASK: u16 = 0x7000;
    pub const FINE_Y_STEP: u16 = 0x1000;
    pub const FINE_Y_SHIFT: u32 = 12;
    pub const FINE_X_MASK: u8 = 0x07;
    pub const HORIZ_BITS: u16 = 0x041F;
    pub const VERT_BITS: u16 = 0x7BE0;
    pub const SCROLL_Y_CLEAR_MASK: u16 = 0x73E0;
    pub const SCROLL_COARSE_SHIFT: u32 = 3;
    pub const SCROLL_COARSE_Y_BYTE_MASK: u16 = 0x00F8;
    pub const SCROLL_COARSE_Y_SHIFT: u32 = 2;
    pub const PPUADDR_HIGH_KEEP_MASK: u16 = 0x00FF;
    pub const PPUADDR_HIGH_VALUE_MASK: u16 = 0x003F;
    pub const PPUADDR_HIGH_SHIFT: u32 = 8;
    pub const PPUADDR_LOW_KEEP_MASK: u16 = 0xFF00;
    pub const MAX_COARSE_TILE: u16 = 31;
    pub const LAST_VISIBLE_TILE_ROW: u16 = 29;
    pub const ZERO: Self = Self {
        v: 0,
        t: 0,
        x: 0,
        w: false,
    };

    pub const fn new() -> Self {
        Self::ZERO
    }

    pub fn reset_latch(&mut self) {
        self.w = false;
    }

    pub fn write_ctrl(&mut self, ctrl_val: u8) {
        let nt =
            ((ctrl_val & PpuCtrl::NAMETABLE_BITS) as u16) << PpuMemoryMap::NAMETABLE_TABLE_SHIFT;
        self.t = (self.t & !Self::NT_BOTH_MASK) | nt;
    }

    pub fn write_scroll(&mut self, val: u8) {
        if !self.w {
            let coarse_x = (val as u16) >> Self::SCROLL_COARSE_SHIFT;
            self.t = (self.t & !Self::COARSE_X_MASK) | coarse_x;
            self.x = val & Self::FINE_X_MASK;
            self.w = true;
        } else {
            let fine_y = ((val & Self::FINE_X_MASK) as u16) << Self::FINE_Y_SHIFT;
            let coarse_y =
                ((val as u16) & Self::SCROLL_COARSE_Y_BYTE_MASK) << Self::SCROLL_COARSE_Y_SHIFT;
            self.t = (self.t & !Self::SCROLL_Y_CLEAR_MASK) | fine_y | coarse_y;
            self.w = false;
        }
    }

    /// `$2006` へ書き込みます。2 回目書込完了（`v = t` 反映）時に `true` を返します。
    pub fn write_addr(&mut self, val: u8) -> bool {
        if !self.w {
            let high = ((val as u16) & Self::PPUADDR_HIGH_VALUE_MASK) << Self::PPUADDR_HIGH_SHIFT;
            self.t = (self.t & Self::PPUADDR_HIGH_KEEP_MASK) | high;
            self.w = true;
            false
        } else {
            self.t = (self.t & Self::PPUADDR_LOW_KEEP_MASK) | (val as u16);
            self.v = self.t;
            self.w = false;
            true
        }
    }

    pub fn add_vram_step(&mut self, step: u16) {
        self.v = self.v.wrapping_add(step) & Self::ADDR_15BIT_MASK;
    }

    pub const fn vram_addr(&self) -> u16 {
        self.v & PpuMemoryMap::ADDR_MASK
    }

    pub fn inc_x(&mut self) {
        if (self.v & Self::COARSE_X_MASK) == Self::MAX_COARSE_TILE {
            self.v = (self.v & !Self::COARSE_X_MASK) ^ Self::NT_H_BIT;
        } else {
            self.v = self.v.wrapping_add(1);
        }
    }

    pub fn inc_y(&mut self) {
        if (self.v & Self::FINE_Y_MASK) != Self::FINE_Y_MASK {
            self.v = self.v.wrapping_add(Self::FINE_Y_STEP);
            return;
        }
        self.v &= !Self::FINE_Y_MASK;
        let mut coarse_y = (self.v & Self::COARSE_Y_MASK) >> Self::COARSE_Y_SHIFT;
        if coarse_y == Self::LAST_VISIBLE_TILE_ROW {
            coarse_y = 0;
            self.v ^= Self::NT_V_BIT;
        } else if coarse_y == Self::MAX_COARSE_TILE {
            coarse_y = 0;
        } else {
            coarse_y = coarse_y.wrapping_add(1);
        }
        self.v = (self.v & !Self::COARSE_Y_MASK) | (coarse_y << Self::COARSE_Y_SHIFT);
    }

    pub fn copy_x(&mut self) {
        self.v = (self.v & !Self::HORIZ_BITS) | (self.t & Self::HORIZ_BITS);
    }

    pub fn copy_y(&mut self) {
        self.v = (self.v & !Self::VERT_BITS) | (self.t & Self::VERT_BITS);
    }
}

impl Default for LoopyRegisters {
    fn default() -> Self {
        Self::new()
    }
}

/// RGB24 ピクセルカラー値オブジェクトです。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RgbColor {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl RgbColor {
    pub const BLACK: Self = Self { r: 0, g: 0, b: 0 };

    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }
}

const PALETTE_64: [RgbColor; 64] = [
    RgbColor::new(0x62, 0x62, 0x62),
    RgbColor::new(0x00, 0x1F, 0xB2),
    RgbColor::new(0x24, 0x04, 0xC8),
    RgbColor::new(0x52, 0x00, 0xB2),
    RgbColor::new(0x73, 0x00, 0x76),
    RgbColor::new(0x80, 0x00, 0x24),
    RgbColor::new(0x73, 0x0B, 0x00),
    RgbColor::new(0x52, 0x28, 0x00),
    RgbColor::new(0x24, 0x44, 0x00),
    RgbColor::new(0x00, 0x57, 0x00),
    RgbColor::new(0x00, 0x5C, 0x00),
    RgbColor::new(0x00, 0x53, 0x24),
    RgbColor::new(0x00, 0x3C, 0x76),
    RgbColor::new(0x00, 0x00, 0x00),
    RgbColor::new(0x00, 0x00, 0x00),
    RgbColor::new(0x00, 0x00, 0x00),
    RgbColor::new(0xAB, 0xAB, 0xAB),
    RgbColor::new(0x0D, 0x57, 0xFF),
    RgbColor::new(0x4B, 0x30, 0xFF),
    RgbColor::new(0x8A, 0x13, 0xFF),
    RgbColor::new(0xBC, 0x08, 0xD6),
    RgbColor::new(0xD2, 0x12, 0x69),
    RgbColor::new(0xC7, 0x2E, 0x00),
    RgbColor::new(0x9D, 0x54, 0x00),
    RgbColor::new(0x60, 0x7B, 0x00),
    RgbColor::new(0x20, 0x98, 0x00),
    RgbColor::new(0x00, 0xA3, 0x00),
    RgbColor::new(0x00, 0x99, 0x42),
    RgbColor::new(0x00, 0x7D, 0xB4),
    RgbColor::new(0x00, 0x00, 0x00),
    RgbColor::new(0x00, 0x00, 0x00),
    RgbColor::new(0x00, 0x00, 0x00),
    RgbColor::new(0xFF, 0xFF, 0xFF),
    RgbColor::new(0x53, 0xAE, 0xFF),
    RgbColor::new(0x90, 0x85, 0xFF),
    RgbColor::new(0xD3, 0x65, 0xFF),
    RgbColor::new(0xFF, 0x57, 0xFF),
    RgbColor::new(0xFF, 0x5D, 0xCF),
    RgbColor::new(0xFF, 0x77, 0x57),
    RgbColor::new(0xFA, 0x9E, 0x00),
    RgbColor::new(0xBD, 0xC7, 0x00),
    RgbColor::new(0x7A, 0xE7, 0x00),
    RgbColor::new(0x43, 0xF6, 0x11),
    RgbColor::new(0x26, 0xEF, 0x7E),
    RgbColor::new(0x2C, 0xD5, 0xF6),
    RgbColor::new(0x4E, 0x4E, 0x4E),
    RgbColor::new(0x00, 0x00, 0x00),
    RgbColor::new(0x00, 0x00, 0x00),
    RgbColor::new(0xFF, 0xFF, 0xFF),
    RgbColor::new(0xB6, 0xE1, 0xFF),
    RgbColor::new(0xCE, 0xD1, 0xFF),
    RgbColor::new(0xE9, 0xC3, 0xFF),
    RgbColor::new(0xFF, 0xBC, 0xFF),
    RgbColor::new(0xFF, 0xBD, 0xF4),
    RgbColor::new(0xFF, 0xC6, 0xC3),
    RgbColor::new(0xFF, 0xD5, 0x9A),
    RgbColor::new(0xE9, 0xE6, 0x81),
    RgbColor::new(0xCE, 0xF4, 0x81),
    RgbColor::new(0xB6, 0xFB, 0x9A),
    RgbColor::new(0xA9, 0xFA, 0xC3),
    RgbColor::new(0xA9, 0xF0, 0xF4),
    RgbColor::new(0xB8, 0xB8, 0xB8),
    RgbColor::new(0x00, 0x00, 0x00),
    RgbColor::new(0x00, 0x00, 0x00),
];

/// RP2C02 標準 64 色 NTSC システムパレットです。
pub struct NesSystemPalette;

impl NesSystemPalette {
    pub const ENTRY_COUNT: usize = 64;

    pub fn lookup(nes_color: u8) -> RgbColor {
        let idx = (nes_color & PpuMemoryMap::PALETTE_COLOR_VALUE_MASK) as usize;
        PALETTE_64.get(idx).copied().unwrap_or(RgbColor::BLACK)
    }
}
