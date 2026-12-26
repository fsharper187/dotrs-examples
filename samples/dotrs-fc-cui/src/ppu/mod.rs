pub use frame::FrameBuffer;
pub use ppu_domain::{
    LoopyRegisters, NesSystemPalette, PpuCtrl, PpuMask, PpuMemoryMap, PpuRegIndex, PpuStatus,
    PpuTiming, RgbColor, ScreenGeometry,
};
pub use regs::PpuRegs;
pub use sprite::{
    ActiveSprite, OamEntry, SpriteAttr, SpriteDotEvents, SpriteEngine, SpritePixel, SpriteSize,
    SpriteTimingSpec,
};
pub use vram::Vram;

pub mod frame;
pub mod ppu_domain;
pub mod regs;
pub mod sprite;
pub mod vram;

use crate::cart::Cartridge;
use crate::domain::{FcResult, PpuAddr};
use crate::memory::{StateReader, StateWriter};

/// 1 PPU ドット進行時にコアへ通知する立ち上がりイベントフラグです。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PpuDotOutcome {
    pub frame_completed: bool,
    pub vblank_nmi_triggered: bool,
    pub sprite_zero_hit_edge: bool,
}

/// Ricoh RP2C02 PPU（262×341 ドット同期・BG/Sprite 合成・MMC3 A12 バス通知）本体です。
pub struct Ppu {
    pub regs: PpuRegs,
    pub vram: Vram,
    pub sprites: SpriteEngine,
    pub frame_buffer: FrameBuffer,
    scanline: u16,
    dot: u16,
    frame_count: u64,
    total_dots: u64,
    bg_shift_pat_lo: u16,
    bg_shift_pat_hi: u16,
    bg_shift_attr_lo: u16,
    bg_shift_attr_hi: u16,
    next_tile_id: u8,
    next_attr_pal: u8,
    next_pat_lo: u8,
    next_pat_hi: u8,
}

impl Ppu {
    pub fn new() -> Self {
        Self {
            regs: PpuRegs::new(),
            vram: Vram::new(),
            sprites: SpriteEngine::new(),
            frame_buffer: FrameBuffer::new(),
            scanline: 0,
            dot: 0,
            frame_count: 0,
            total_dots: 0,
            bg_shift_pat_lo: 0,
            bg_shift_pat_hi: 0,
            bg_shift_attr_lo: 0,
            bg_shift_attr_hi: 0,
            next_tile_id: 0,
            next_attr_pal: 0,
            next_pat_lo: 0,
            next_pat_hi: 0,
        }
    }

    pub fn reset(&mut self) {
        self.regs.reset();
        self.vram.clear();
        self.sprites.reset();
        self.frame_buffer.clear();
        self.scanline = 0;
        self.dot = 0;
        self.frame_count = 0;
        self.total_dots = 0;
        self.bg_shift_pat_lo = 0;
        self.bg_shift_pat_hi = 0;
        self.bg_shift_attr_lo = 0;
        self.bg_shift_attr_hi = 0;
        self.next_tile_id = 0;
        self.next_attr_pal = 0;
        self.next_pat_lo = 0;
        self.next_pat_hi = 0;
    }

    pub const fn scanline(&self) -> u16 {
        self.scanline
    }

    pub const fn dot(&self) -> u16 {
        self.dot
    }

    pub const fn frame_count(&self) -> u64 {
        self.frame_count
    }

    pub const fn total_dots(&self) -> u64 {
        self.total_dots
    }

    fn is_oam_clear_window(&self) -> bool {
        let sl = self.scanline;
        let dot = self.dot;
        self.regs.mask.rendering_enabled()
            && (sl <= SpriteTimingSpec::VISIBLE_SCANLINE_END
                || sl == SpriteTimingSpec::PRE_RENDER_SCANLINE)
            && dot >= SpriteTimingSpec::OAM_CLEAR_START_DOT
            && dot <= SpriteTimingSpec::OAM_CLEAR_END_DOT
    }

    pub fn peek_reg(&self, reg_index: u8) -> u8 {
        if (reg_index & PpuRegIndex::MASK_3BIT) == PpuRegIndex::OAM_DATA
            && self.is_oam_clear_window()
        {
            return SpriteTimingSpec::OAM_CLEAR_VALUE;
        }
        self.regs.peek(reg_index, &self.vram)
    }

    pub fn read_reg(&mut self, reg_index: u8, cart: &mut Cartridge) -> u8 {
        let masked = reg_index & PpuRegIndex::MASK_3BIT;
        if masked == PpuRegIndex::OAM_DATA && self.is_oam_clear_window() {
            self.regs.io_latch = SpriteTimingSpec::OAM_CLEAR_VALUE;
            return SpriteTimingSpec::OAM_CLEAR_VALUE;
        }
        self.regs.read(masked, &self.vram, cart, self.total_dots)
    }

    pub fn write_reg(&mut self, reg_index: u8, val: u8, cart: &mut Cartridge) {
        self.regs
            .write(reg_index, val, &mut self.vram, cart, self.total_dots);
    }

    pub fn take_nmi(&mut self) -> bool {
        self.regs.take_nmi()
    }

    /// 1 PPU ドット分の BG・Sprite 評価・優先度合成・カウンタ進行を実行します。
    pub fn tick_dot(&mut self, cart: &mut Cartridge) -> PpuDotOutcome {
        let mut outcome = PpuDotOutcome::default();
        let scanline = self.scanline;
        let dot = self.dot;
        let ctrl = self.regs.ctrl;
        let mask = self.regs.mask;
        let prev_status = self.regs.status.raw();

        let is_visible_px = scanline <= PpuTiming::VISIBLE_SCANLINE_END
            && dot >= PpuTiming::VISIBLE_FETCH_DOT_START
            && dot <= PpuTiming::VISIBLE_FETCH_DOT_END;
        let bg_color = if is_visible_px {
            self.sample_bg_pixel(dot.saturating_sub(1) as usize).1
        } else {
            0
        };

        if scanline == PpuTiming::VBLANK_SCANLINE_START && dot == PpuTiming::EVENT_DOT {
            self.regs.status.set_vblank(true);
            if self.regs.ctrl.nmi_enabled() {
                self.regs.nmi_pending = true;
                outcome.vblank_nmi_triggered = true;
            }
        } else if scanline == PpuTiming::PRE_RENDER_SCANLINE && dot == PpuTiming::EVENT_DOT {
            self.regs.status.set_vblank(false);
            self.regs.status.set_sprite_zero_hit(false);
            self.regs.status.set_sprite_overflow(false);
        }

        if is_visible_px {
            self.emit_visible_pixel(dot.saturating_sub(1) as usize, scanline as usize);
        }

        if (scanline <= PpuTiming::VISIBLE_SCANLINE_END
            || scanline == PpuTiming::PRE_RENDER_SCANLINE)
            && self.regs.mask.rendering_enabled()
        {
            self.step_bg_pipeline(scanline, dot, cart);
        }

        let frame_done = self.advance_counters(scanline, dot);
        outcome.frame_completed = frame_done;

        let spr_events = self.sprites.process_dot(
            scanline,
            dot,
            ctrl,
            mask,
            self.regs.oam_slice(),
            bg_color,
            cart,
            self.total_dots,
        );

        if spr_events.reset_oam_addr {
            self.regs.oam_addr = 0;
        }
        if spr_events.sprite_overflow {
            self.regs.status.set_sprite_overflow(true);
        }
        if spr_events.sprite_zero_hit {
            let was_set = (prev_status & PpuStatus::SPRITE_ZERO_HIT) != 0;
            self.regs.status.set_sprite_zero_hit(true);
            if !was_set {
                outcome.sprite_zero_hit_edge = true;
            }
        }
        if let Some(pal_offset) = spr_events.sprite_palette_offset {
            let raw_color = self.vram.read_palette_offset(pal_offset);
            self.frame_buffer.set_pixel(
                dot.saturating_sub(1) as usize,
                scanline as usize,
                raw_color & mask.color_mask(),
            );
        }

        self.total_dots = self.total_dots.wrapping_add(1);
        outcome
    }

    pub const fn sample_bg_pixel(&self, px: usize) -> (u8, u8) {
        let mask = self.regs.mask;
        let show_bg_here =
            mask.show_bg() && (px >= ScreenGeometry::LEFT_CLIP_PIXELS || mask.show_bg_left8());
        if !show_bg_here {
            return (0, 0);
        }
        let bit = PpuMemoryMap::SHIFT_TOP_BIT
            .saturating_sub(self.regs.loopy.x & LoopyRegisters::FINE_X_MASK);
        let p0 = ((self.bg_shift_pat_lo >> bit) & 1) as u8;
        let p1 = ((self.bg_shift_pat_hi >> bit) & 1) as u8;
        let pixel_pat = (p1 << 1) | p0;
        if pixel_pat == PpuMemoryMap::PIXEL_PAT_ZERO {
            return (0, 0);
        }
        let a0 = ((self.bg_shift_attr_lo >> bit) & 1) as u8;
        let a1 = ((self.bg_shift_attr_hi >> bit) & 1) as u8;
        ((a1 << 1) | a0, pixel_pat)
    }

    fn emit_visible_pixel(&mut self, px: usize, py: usize) {
        let mask = self.regs.mask;
        let (palette_idx, pixel_pat) = self.sample_bg_pixel(px);
        let palette_offset = if pixel_pat != PpuMemoryMap::PIXEL_PAT_ZERO {
            ((palette_idx << PpuMemoryMap::PALETTE_INDEX_SHIFT) | pixel_pat) as usize
        } else if !mask.rendering_enabled()
            && self.regs.loopy.vram_addr() >= PpuMemoryMap::PALETTE_START
        {
            (self.regs.loopy.v & PpuMemoryMap::PALETTE_MASK) as usize
        } else {
            0usize
        };
        let raw_color = self.vram.read_palette_offset(palette_offset);
        self.frame_buffer
            .set_pixel(px, py, raw_color & mask.color_mask());
    }

    fn step_bg_pipeline(&mut self, scanline: u16, dot: u16, cart: &mut Cartridge) {
        let in_visible_fetch =
            dot >= PpuTiming::VISIBLE_FETCH_DOT_START && dot <= PpuTiming::VISIBLE_FETCH_DOT_END;
        let in_prefetch =
            dot >= PpuTiming::PREFETCH_DOT_START && dot <= PpuTiming::PREFETCH_DOT_END;

        if in_visible_fetch || in_prefetch {
            self.bg_shift_pat_lo <<= 1;
            self.bg_shift_pat_hi <<= 1;
            self.bg_shift_attr_lo <<= 1;
            self.bg_shift_attr_hi <<= 1;

            match dot & PpuTiming::FETCH_CYCLE_MASK {
                PpuTiming::FETCH_STEP_NT => {
                    let nt_addr = PpuMemoryMap::NAMETABLE_START
                        | (self.regs.loopy.v & PpuMemoryMap::NAMETABLE_ADDR_MASK);
                    cart.notify_ppu_address(PpuAddr::new(nt_addr), self.total_dots);
                    self.next_tile_id = self.vram.read_ciram(cart.mirroring(), nt_addr);
                }
                PpuTiming::FETCH_STEP_AT => {
                    let v = self.regs.loopy.v;
                    let at_addr = PpuMemoryMap::ATTR_BASE
                        | (v & LoopyRegisters::NT_BOTH_MASK)
                        | ((v >> PpuMemoryMap::ATTR_COARSE_Y_SHIFT)
                            & PpuMemoryMap::ATTR_COARSE_Y_MASK)
                        | ((v >> PpuMemoryMap::ATTR_COARSE_X_SHIFT)
                            & PpuMemoryMap::ATTR_COARSE_X_MASK);
                    cart.notify_ppu_address(PpuAddr::new(at_addr), self.total_dots);
                    let at_byte = self.vram.read_ciram(cart.mirroring(), at_addr);
                    let shift = (((v >> PpuMemoryMap::ATTR_COARSE_Y_SHIFT)
                        & PpuMemoryMap::ATTR_QUAD_Y_MASK)
                        | (v & PpuMemoryMap::ATTR_QUAD_X_MASK))
                        as u8;
                    self.next_attr_pal = (at_byte >> shift) & PpuMemoryMap::ATTR_PALETTE_MASK;
                }
                PpuTiming::FETCH_STEP_BG_LSB => {
                    let paddr = PpuAddr::new(self.current_bg_pat_addr());
                    cart.notify_ppu_address(paddr, self.total_dots);
                    self.next_pat_lo = cart.ppu_read(paddr);
                }
                PpuTiming::FETCH_STEP_BG_MSB => {
                    let paddr = PpuAddr::new(
                        self.current_bg_pat_addr()
                            .wrapping_add(PpuMemoryMap::CHR_PLANE_MSB_OFFSET),
                    );
                    cart.notify_ppu_address(paddr, self.total_dots);
                    self.next_pat_hi = cart.ppu_read(paddr);
                    self.reload_bg_shifters();
                    self.regs.loopy.inc_x();
                    if dot == PpuTiming::VISIBLE_FETCH_DOT_END {
                        self.regs.loopy.inc_y();
                    }
                }
                _ => {}
            }
        }

        if dot == PpuTiming::COPY_X_DOT {
            self.regs.loopy.copy_x();
        }
        if scanline == PpuTiming::PRE_RENDER_SCANLINE
            && dot >= PpuTiming::COPY_Y_DOT_START
            && dot <= PpuTiming::COPY_Y_DOT_END
        {
            self.regs.loopy.copy_y();
        }
    }

    const fn current_bg_pat_addr(&self) -> u16 {
        let fine_y = (self.regs.loopy.v >> LoopyRegisters::FINE_Y_SHIFT)
            & (LoopyRegisters::FINE_X_MASK as u16);
        self.regs.ctrl.bg_pattern_base()
            | ((self.next_tile_id as u16) << PpuMemoryMap::CHR_TILE_SHIFT)
            | fine_y
    }

    fn reload_bg_shifters(&mut self) {
        let attr_lo_byte = if (self.next_attr_pal & 1) != 0 {
            PpuMemoryMap::ATTR_FULL_BYTE
        } else {
            0
        };
        let attr_hi_byte = if (self.next_attr_pal & PpuMemoryMap::ATTR_BIT1_MASK) != 0 {
            PpuMemoryMap::ATTR_FULL_BYTE
        } else {
            0
        };
        self.bg_shift_pat_lo =
            (self.bg_shift_pat_lo & PpuMemoryMap::SHIFT_HIGH_BYTE_MASK) | (self.next_pat_lo as u16);
        self.bg_shift_pat_hi =
            (self.bg_shift_pat_hi & PpuMemoryMap::SHIFT_HIGH_BYTE_MASK) | (self.next_pat_hi as u16);
        self.bg_shift_attr_lo =
            (self.bg_shift_attr_lo & PpuMemoryMap::SHIFT_HIGH_BYTE_MASK) | attr_lo_byte;
        self.bg_shift_attr_hi =
            (self.bg_shift_attr_hi & PpuMemoryMap::SHIFT_HIGH_BYTE_MASK) | attr_hi_byte;
    }

    fn advance_counters(&mut self, scanline: u16, dot: u16) -> bool {
        let is_odd_frame = (self.frame_count & 1) == 1;
        if scanline == PpuTiming::PRE_RENDER_SCANLINE
            && dot == PpuTiming::ODD_SKIP_CHECK_DOT
            && self.regs.mask.rendering_enabled()
            && is_odd_frame
        {
            self.scanline = 0;
            self.dot = 0;
            self.frame_count = self.frame_count.saturating_add(1);
            return true;
        }
        if dot < PpuTiming::LAST_DOT {
            self.dot = dot.saturating_add(1);
            return false;
        }
        self.dot = 0;
        if scanline < PpuTiming::PRE_RENDER_SCANLINE {
            self.scanline = scanline.saturating_add(1);
            false
        } else {
            self.scanline = 0;
            self.frame_count = self.frame_count.saturating_add(1);
            true
        }
    }

    pub fn save_state(&self, writer: &mut StateWriter) {
        self.regs.save_state(writer);
        self.vram.save_state(writer);
        self.sprites.save_state(writer);
        self.frame_buffer.save_state(writer);
        writer.write_u16_le(self.scanline);
        writer.write_u16_le(self.dot);
        writer.write_u64_le(self.frame_count);
        writer.write_u64_le(self.total_dots);
        writer.write_u16_le(self.bg_shift_pat_lo);
        writer.write_u16_le(self.bg_shift_pat_hi);
        writer.write_u16_le(self.bg_shift_attr_lo);
        writer.write_u16_le(self.bg_shift_attr_hi);
        writer.write_u8(self.next_tile_id);
        writer.write_u8(self.next_attr_pal);
        writer.write_u8(self.next_pat_lo);
        writer.write_u8(self.next_pat_hi);
    }

    pub fn load_state(&mut self, reader: &mut StateReader<'_>) -> FcResult<()> {
        self.regs.load_state(reader)?;
        self.vram.load_state(reader)?;
        self.sprites.load_state(reader)?;
        self.frame_buffer.load_state(reader)?;
        self.scanline = reader.read_u16_le()?;
        self.dot = reader.read_u16_le()?;
        self.frame_count = reader.read_u64_le()?;
        self.total_dots = reader.read_u64_le()?;
        self.bg_shift_pat_lo = reader.read_u16_le()?;
        self.bg_shift_pat_hi = reader.read_u16_le()?;
        self.bg_shift_attr_lo = reader.read_u16_le()?;
        self.bg_shift_attr_hi = reader.read_u16_le()?;
        self.next_tile_id = reader.read_u8()?;
        self.next_attr_pal = reader.read_u8()?;
        self.next_pat_lo = reader.read_u8()?;
        self.next_pat_hi = reader.read_u8()?;
        Ok(())
    }
}

impl Default for Ppu {
    fn default() -> Self {
        Self::new()
    }
}
