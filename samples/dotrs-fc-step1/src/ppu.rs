use alloc::vec::Vec;
use dotrs_fc_core::{Mapper, PpuAddr};

use crate::frame::FrameBuffer;
use crate::ppu_domain::{LoopyRegisters, PpuEvent, PpuMemoryMap, PpuTiming, ScreenGeometry};
use crate::ppu_regs::PpuRegs;
use crate::vram::Vram;

/// Ricoh RP2C02 PPU（262×341 ドット同期・VBlank NMI・BG シフトレジスタ描画）本体です。
pub struct Ppu {
    pub regs: PpuRegs,
    pub vram: Vram,
    pub frame_buffer: FrameBuffer,
    scanline: u16,
    dot: u16,
    frame_count: u64,
    bg_shift_pat_lo: u16,
    bg_shift_pat_hi: u16,
    bg_shift_attr_lo: u16,
    bg_shift_attr_hi: u16,
    next_tile_id: u8,
    next_attr_pal: u8,
    next_pat_lo: u8,
    next_pat_hi: u8,
    event_log_enabled: bool,
    events: Vec<PpuEvent>,
}

impl Ppu {
    pub fn new() -> Self {
        Self {
            regs: PpuRegs::new(),
            vram: Vram::new(),
            frame_buffer: FrameBuffer::new(),
            scanline: 0,
            dot: 0,
            frame_count: 0,
            bg_shift_pat_lo: 0,
            bg_shift_pat_hi: 0,
            bg_shift_attr_lo: 0,
            bg_shift_attr_hi: 0,
            next_tile_id: 0,
            next_attr_pal: 0,
            next_pat_lo: 0,
            next_pat_hi: 0,
            event_log_enabled: false,
            events: Vec::new(),
        }
    }

    pub fn reset(&mut self) {
        self.regs.reset();
        self.vram.clear();
        self.frame_buffer.clear();
        self.scanline = 0;
        self.dot = 0;
        self.frame_count = 0;
        self.bg_shift_pat_lo = 0;
        self.bg_shift_pat_hi = 0;
        self.bg_shift_attr_lo = 0;
        self.bg_shift_attr_hi = 0;
        self.next_tile_id = 0;
        self.next_attr_pal = 0;
        self.next_pat_lo = 0;
        self.next_pat_hi = 0;
        self.events.clear();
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

    pub fn set_event_log_enabled(&mut self, enabled: bool) {
        self.event_log_enabled = enabled;
        if !enabled {
            self.events.clear();
        }
    }

    pub const fn event_log_enabled(&self) -> bool {
        self.event_log_enabled
    }

    pub fn record_event(&mut self, event: PpuEvent) {
        if self.event_log_enabled {
            self.events.push(event);
        }
    }

    pub fn drain_events(&mut self) -> Vec<PpuEvent> {
        core::mem::take(&mut self.events)
    }

    pub fn peek_reg(&self, reg_index: u8) -> u8 {
        self.regs.peek(reg_index, &self.vram)
    }

    pub fn read_reg(&mut self, reg_index: u8, mapper: &mut dyn Mapper) -> u8 {
        let val = self.regs.read(reg_index, &self.vram, mapper);
        if self.event_log_enabled {
            self.events.push(PpuEvent::RegRead {
                reg: reg_index,
                val,
                frame: self.frame_count,
                scanline: self.scanline,
                dot: self.dot,
            });
        }
        val
    }

    pub fn write_reg(&mut self, reg_index: u8, val: u8, mapper: &mut dyn Mapper) {
        self.regs.write(reg_index, val, &mut self.vram, mapper);
        if self.event_log_enabled {
            self.events.push(PpuEvent::RegWrite {
                reg: reg_index,
                val,
                frame: self.frame_count,
                scanline: self.scanline,
                dot: self.dot,
            });
        }
    }

    pub fn take_nmi(&mut self) -> bool {
        self.regs.take_nmi()
    }

    /// 1 PPU ドット分の処理と次ドット遷移を実行し、フレーム完了境界で `true` を返します。
    pub fn tick_dot(&mut self, mapper: &mut dyn Mapper) -> bool {
        let scanline = self.scanline;
        let dot = self.dot;

        if scanline == PpuTiming::VBLANK_SCANLINE_START && dot == PpuTiming::EVENT_DOT {
            self.regs.status.set_vblank(true);
            let nmi = self.regs.ctrl.nmi_enabled();
            if nmi {
                self.regs.nmi_pending = true;
            }
            if self.event_log_enabled {
                self.events.push(PpuEvent::VblankSet {
                    frame: self.frame_count,
                    scanline,
                    dot,
                    nmi,
                });
            }
        } else if scanline == PpuTiming::PRE_RENDER_SCANLINE && dot == PpuTiming::EVENT_DOT {
            self.regs.status.set_vblank(false);
            self.regs.status.set_sprite_zero_hit(false);
            self.regs.status.set_sprite_overflow(false);
            if self.event_log_enabled {
                self.events.push(PpuEvent::VblankClear {
                    frame: self.frame_count,
                    scanline,
                    dot,
                });
            }
        }

        if scanline <= PpuTiming::VISIBLE_SCANLINE_END
            && dot >= PpuTiming::VISIBLE_FETCH_DOT_START
            && dot <= PpuTiming::VISIBLE_FETCH_DOT_END
        {
            self.emit_visible_pixel(dot.saturating_sub(1) as usize, scanline as usize);
        }

        if (scanline <= PpuTiming::VISIBLE_SCANLINE_END
            || scanline == PpuTiming::PRE_RENDER_SCANLINE)
            && self.regs.mask.rendering_enabled()
        {
            self.step_bg_pipeline(scanline, dot, mapper);
        }

        self.advance_counters(scanline, dot)
    }

    /// 現在のシフト前 BG ピクセル `(palette_idx, color)` を取得します。
    /// BG 非表示・左端 8px クリップ・透明色の場合は `(0, 0)` を返します。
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

    fn step_bg_pipeline(&mut self, scanline: u16, dot: u16, mapper: &mut dyn Mapper) {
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
                    self.next_tile_id = self.vram.read_ciram(mapper.mirroring(), nt_addr);
                }
                PpuTiming::FETCH_STEP_AT => {
                    let v = self.regs.loopy.v;
                    let at_addr = PpuMemoryMap::ATTR_BASE
                        | (v & LoopyRegisters::NT_BOTH_MASK)
                        | ((v >> PpuMemoryMap::ATTR_COARSE_Y_SHIFT)
                            & PpuMemoryMap::ATTR_COARSE_Y_MASK)
                        | ((v >> PpuMemoryMap::ATTR_COARSE_X_SHIFT)
                            & PpuMemoryMap::ATTR_COARSE_X_MASK);
                    let at_byte = self.vram.read_ciram(mapper.mirroring(), at_addr);
                    let shift = (((v >> PpuMemoryMap::ATTR_COARSE_Y_SHIFT)
                        & PpuMemoryMap::ATTR_QUAD_Y_MASK)
                        | (v & PpuMemoryMap::ATTR_QUAD_X_MASK))
                        as u8;
                    self.next_attr_pal = (at_byte >> shift) & PpuMemoryMap::ATTR_PALETTE_MASK;
                }
                PpuTiming::FETCH_STEP_BG_LSB => {
                    let pat_addr = self.current_bg_pat_addr();
                    self.next_pat_lo = mapper.ppu_read(PpuAddr::new(pat_addr));
                }
                PpuTiming::FETCH_STEP_BG_MSB => {
                    let pat_addr = self
                        .current_bg_pat_addr()
                        .wrapping_add(PpuMemoryMap::CHR_PLANE_MSB_OFFSET);
                    self.next_pat_hi = mapper.ppu_read(PpuAddr::new(pat_addr));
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
            if self.event_log_enabled {
                self.events.push(PpuEvent::OddFrameSkip {
                    frame: self.frame_count,
                });
            }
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
}

impl Default for Ppu {
    fn default() -> Self {
        Self::new()
    }
}
