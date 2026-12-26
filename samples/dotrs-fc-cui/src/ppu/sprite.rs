use crate::cart::Cartridge;
use crate::domain::{FcResult, PpuAddr};
use crate::memory::{StateReader, StateWriter};
use crate::ppu::ppu_domain::{PpuCtrl, PpuMask};

/// OAM エントリの属性バイト（byte 2）を表す値オブジェクトです。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SpriteAttr(u8);

impl SpriteAttr {
    pub const PALETTE_MASK: u8 = 0x03;
    pub const IMPLEMENTED_BITS_MASK: u8 = 0xE3;
    pub const PRIORITY_BEHIND_BG: u8 = 0x20;
    pub const FLIP_HORIZONTAL: u8 = 0x40;
    pub const FLIP_VERTICAL: u8 = 0x80;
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
    pub const ATTR_BYTE_OFFSET: usize = 2;
    pub const ATTR_OFFSET_MASK: usize = 0x03;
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
    pub const VISIBLE_SCANLINE_END: u16 = 239;
    pub const PROMOTE_LAST_EVAL_SCANLINE: u16 = 238;
    pub const PRE_RENDER_SCANLINE: u16 = 261;
    pub const LAST_DOT: u16 = 340;
}

/// 現在スキャンラインで描画中の 1 スプライトスロットです。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ActiveSprite {
    pub x: u8,
    pub attr: SpriteAttr,
    pub pat_lo: u8,
    pub pat_hi: u8,
    pub is_sprite_zero: bool,
}

impl ActiveSprite {
    pub const EMPTY: Self = Self {
        x: 0xFF,
        attr: SpriteAttr::ZERO,
        pat_lo: 0,
        pat_hi: 0,
        is_sprite_zero: false,
    };

    fn save_state(&self, writer: &mut StateWriter) {
        writer.write_u8(self.x);
        writer.write_u8(self.attr.raw());
        writer.write_u8(self.pat_lo);
        writer.write_u8(self.pat_hi);
        writer.write_bool(self.is_sprite_zero);
    }

    fn load_state(reader: &mut StateReader<'_>) -> FcResult<Self> {
        Ok(Self {
            x: reader.read_u8()?,
            attr: SpriteAttr::new(reader.read_u8()?),
            pat_lo: reader.read_u8()?,
            pat_hi: reader.read_u8()?,
            is_sprite_zero: reader.read_bool()?,
        })
    }
}

/// 2 段マルチプレクサ第 1 段で選ばれた勝者スプライト画素です。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SpritePixel {
    pub color: u8,
    pub palette: u8,
    pub behind_bg: bool,
}

/// 1 PPU ドット分のスプライト処理で発生した状態通知です。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SpriteDotEvents {
    pub sprite_zero_hit: bool,
    pub sprite_overflow: bool,
    pub reset_oam_addr: bool,
    pub sprite_palette_offset: Option<usize>,
}

#[derive(Clone, Copy)]
struct EvaluatedSlot {
    entry: OamEntry,
    is_sprite_zero: bool,
    valid: bool,
}

impl EvaluatedSlot {
    const EMPTY: Self = Self {
        entry: OamEntry::EMPTY,
        is_sprite_zero: false,
        valid: false,
    };

    fn save_state(&self, writer: &mut StateWriter) {
        writer.write_u8(self.entry.y_byte);
        writer.write_u8(self.entry.tile_index);
        writer.write_u8(self.entry.attr.raw());
        writer.write_u8(self.entry.x_byte);
        writer.write_bool(self.is_sprite_zero);
        writer.write_bool(self.valid);
    }

    fn load_state(reader: &mut StateReader<'_>) -> FcResult<Self> {
        let y = reader.read_u8()?;
        let tile = reader.read_u8()?;
        let attr = reader.read_u8()?;
        let x = reader.read_u8()?;
        Ok(Self {
            entry: OamEntry::from_bytes(y, tile, attr, x),
            is_sprite_zero: reader.read_bool()?,
            valid: reader.read_bool()?,
        })
    }
}

/// 実機 RP2C02 準拠の OAM 評価（斜めバグ再現）・フェッチ・2 段優先度合成エンジンです。
pub struct SpriteEngine {
    active_sprites: [ActiveSprite; OamEntry::SECONDARY_COUNT],
    active_count: usize,
    eval_slots: [EvaluatedSlot; OamEntry::SECONDARY_COUNT],
    eval_count: usize,
    next_sprites: [ActiveSprite; OamEntry::SECONDARY_COUNT],
    pending_overflow_dot: Option<u16>,
    cur_fetch_lsb: u8,
}

impl SpriteEngine {
    pub const fn new() -> Self {
        Self {
            active_sprites: [ActiveSprite::EMPTY; OamEntry::SECONDARY_COUNT],
            active_count: 0,
            eval_slots: [EvaluatedSlot::EMPTY; OamEntry::SECONDARY_COUNT],
            eval_count: 0,
            next_sprites: [ActiveSprite::EMPTY; OamEntry::SECONDARY_COUNT],
            pending_overflow_dot: None,
            cur_fetch_lsb: 0,
        }
    }

    pub fn reset(&mut self) {
        self.active_sprites = [ActiveSprite::EMPTY; OamEntry::SECONDARY_COUNT];
        self.active_count = 0;
        self.eval_slots = [EvaluatedSlot::EMPTY; OamEntry::SECONDARY_COUNT];
        self.eval_count = 0;
        self.next_sprites = [ActiveSprite::EMPTY; OamEntry::SECONDARY_COUNT];
        self.pending_overflow_dot = None;
        self.cur_fetch_lsb = 0;
    }

    pub fn save_state(&self, writer: &mut StateWriter) {
        for s in &self.active_sprites {
            s.save_state(writer);
        }
        writer.write_u8(self.active_count as u8);
        for s in &self.eval_slots {
            s.save_state(writer);
        }
        writer.write_u8(self.eval_count as u8);
        for s in &self.next_sprites {
            s.save_state(writer);
        }
        writer.write_opt_u16(self.pending_overflow_dot);
        writer.write_u8(self.cur_fetch_lsb);
    }

    pub fn load_state(&mut self, reader: &mut StateReader<'_>) -> FcResult<()> {
        let mut active = [ActiveSprite::EMPTY; OamEntry::SECONDARY_COUNT];
        for slot in &mut active {
            *slot = ActiveSprite::load_state(reader)?;
        }
        let active_count = (reader.read_u8()? as usize).min(OamEntry::SECONDARY_COUNT);
        let mut eval = [EvaluatedSlot::EMPTY; OamEntry::SECONDARY_COUNT];
        for slot in &mut eval {
            *slot = EvaluatedSlot::load_state(reader)?;
        }
        let eval_count = (reader.read_u8()? as usize).min(OamEntry::SECONDARY_COUNT);
        let mut next = [ActiveSprite::EMPTY; OamEntry::SECONDARY_COUNT];
        for slot in &mut next {
            *slot = ActiveSprite::load_state(reader)?;
        }
        let pending_overflow_dot = reader.read_opt_u16()?;
        let cur_fetch_lsb = reader.read_u8()?;
        self.active_sprites = active;
        self.active_count = active_count;
        self.eval_slots = eval;
        self.eval_count = eval_count;
        self.next_sprites = next;
        self.pending_overflow_dot = pending_overflow_dot;
        self.cur_fetch_lsb = cur_fetch_lsb;
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub fn process_dot(
        &mut self,
        scanline: u16,
        dot: u16,
        ctrl: PpuCtrl,
        mask: PpuMask,
        primary_oam: &[u8],
        bg_color: u8,
        cart: &mut Cartridge,
        total_dots: u64,
    ) -> SpriteDotEvents {
        let mut events = SpriteDotEvents::default();
        let rendering = mask.rendering_enabled();
        let is_visible_line = scanline <= SpriteTimingSpec::VISIBLE_SCANLINE_END;
        let is_prerender_line = scanline == SpriteTimingSpec::PRE_RENDER_SCANLINE;

        if is_visible_line
            && dot >= SpriteTimingSpec::EVAL_START_DOT
            && dot <= SpriteTimingSpec::EVAL_END_DOT
            && rendering
        {
            if dot == SpriteTimingSpec::EVAL_START_DOT {
                self.evaluate_scanline(scanline, ctrl, primary_oam);
            }
            if self.pending_overflow_dot == Some(dot) {
                events.sprite_overflow = true;
                self.pending_overflow_dot = None;
            }
        }

        if (is_visible_line || is_prerender_line)
            && dot >= SpriteTimingSpec::FETCH_START_DOT
            && dot <= SpriteTimingSpec::FETCH_END_DOT
            && rendering
        {
            events.reset_oam_addr = true;
            self.fetch_slot_subdot(scanline, dot, ctrl, is_prerender_line, cart, total_dots);
        }

        if is_visible_line
            && dot >= SpriteTimingSpec::OAM_CLEAR_START_DOT
            && dot <= SpriteTimingSpec::EVAL_END_DOT
        {
            let x = dot.saturating_sub(1);
            let (winner, hit) = self.compose_pixel(x, mask, bg_color);
            events.sprite_zero_hit = hit;
            if let Some(spr) = winner
                && (bg_color == 0 || !spr.behind_bg)
            {
                let offset = SpriteTimingSpec::PALETTE_SPRITE_BASE
                    .wrapping_add(spr.palette << SpriteTimingSpec::PALETTE_INDEX_SHIFT)
                    .wrapping_add(spr.color);
                events.sprite_palette_offset = Some(offset as usize);
            }
        }

        if dot == SpriteTimingSpec::LAST_DOT {
            if rendering && scanline <= SpriteTimingSpec::PROMOTE_LAST_EVAL_SCANLINE {
                self.active_sprites = self.next_sprites;
                self.active_count = self.eval_count;
            } else {
                self.active_count = 0;
            }
            self.pending_overflow_dot = None;
        }

        events
    }

    pub fn evaluate_scanline(&mut self, scanline: u16, ctrl: PpuCtrl, primary_oam: &[u8]) {
        self.eval_slots = [EvaluatedSlot::EMPTY; OamEntry::SECONDARY_COUNT];
        self.eval_count = 0;
        self.next_sprites = [ActiveSprite::EMPTY; OamEntry::SECONDARY_COUNT];
        self.pending_overflow_dot = None;

        let height = SpriteSize::from_ppuctrl(ctrl.raw()).height();
        let mut n: usize = 0;
        let mut m: usize = 0;

        while n < OamEntry::PRIMARY_COUNT {
            let base = n.saturating_mul(OamEntry::ENTRY_BYTES);
            if self.eval_count < OamEntry::SECONDARY_COUNT {
                let y = primary_oam
                    .get(base)
                    .copied()
                    .unwrap_or(SpriteTimingSpec::OAM_CLEAR_VALUE);
                if in_y_range(scanline, y, height) {
                    let tile = primary_oam
                        .get(base.saturating_add(1))
                        .copied()
                        .unwrap_or(0);
                    let attr_raw = primary_oam
                        .get(base.saturating_add(OamEntry::ATTR_BYTE_OFFSET))
                        .copied()
                        .unwrap_or(0);
                    let x = primary_oam
                        .get(base.saturating_add(3))
                        .copied()
                        .unwrap_or(0);
                    if let Some(slot) = self.eval_slots.get_mut(self.eval_count) {
                        *slot = EvaluatedSlot {
                            entry: OamEntry::from_bytes(y, tile, attr_raw, x),
                            is_sprite_zero: n == 0,
                            valid: true,
                        };
                    }
                    self.eval_count = self.eval_count.saturating_add(1);
                }
                n = n.saturating_add(1);
            } else {
                let y_bug = primary_oam
                    .get(base.saturating_add(m))
                    .copied()
                    .unwrap_or(SpriteTimingSpec::OAM_CLEAR_VALUE);
                if in_y_range(scanline, y_bug, height) {
                    let fire_dot = SpriteTimingSpec::EVAL_START_DOT
                        .saturating_add(
                            (n as u16).saturating_mul(SpriteTimingSpec::EVAL_DOTS_PER_ENTRY),
                        )
                        .min(SpriteTimingSpec::EVAL_END_DOT);
                    self.pending_overflow_dot = Some(fire_dot);
                    let _ = m.saturating_add(SpriteTimingSpec::OVERFLOW_BUG_ADVANCE_STEPS)
                        & SpriteTimingSpec::OVERFLOW_BUG_OFFSET_MASK;
                    break;
                }
                n = n.saturating_add(1);
                m = m.saturating_add(1) & SpriteTimingSpec::OVERFLOW_BUG_OFFSET_MASK;
            }
        }
    }

    fn fetch_slot_subdot(
        &mut self,
        scanline: u16,
        dot: u16,
        ctrl: PpuCtrl,
        is_prerender_line: bool,
        cart: &mut Cartridge,
        total_dots: u64,
    ) {
        let rel = dot.saturating_sub(SpriteTimingSpec::FETCH_START_DOT);
        let slot_idx = (rel / SpriteTimingSpec::FETCH_DOTS_PER_SLOT) as usize;
        let sub = rel % SpriteTimingSpec::FETCH_DOTS_PER_SLOT;
        if sub != SpriteTimingSpec::FETCH_LSB_SUBDOT && sub != SpriteTimingSpec::FETCH_MSB_SUBDOT {
            return;
        }

        let size = SpriteSize::from_ppuctrl(ctrl.raw());
        let slot_opt = if is_prerender_line {
            None
        } else {
            self.eval_slots.get(slot_idx).copied().filter(|s| s.valid)
        };

        let (lsb_addr, entry_opt) = match slot_opt {
            Some(ev) => {
                let row = scanline.saturating_sub(ev.entry.y_byte as u16) as u8;
                let max_row = size.height().saturating_sub(1) as u8;
                let eff_row = if ev.entry.attr.flip_v() {
                    max_row.saturating_sub(row)
                } else {
                    row
                };
                let addr = resolve_sprite_lsb_addr(ctrl, size, ev.entry.tile_index, eff_row);
                (addr, Some(ev))
            }
            None => (dummy_sprite_lsb_addr(ctrl, size), None),
        };

        if sub == SpriteTimingSpec::FETCH_LSB_SUBDOT {
            let paddr = PpuAddr::new(lsb_addr);
            cart.notify_ppu_address(paddr, total_dots);
            self.cur_fetch_lsb = cart.ppu_read(paddr);
        } else {
            let paddr = PpuAddr::new(lsb_addr.wrapping_add(SpriteSize::PLANE_MSB_OFFSET));
            cart.notify_ppu_address(paddr, total_dots);
            let raw_msb = cart.ppu_read(paddr);
            if let Some(ev) = entry_opt
                && let Some(dst) = self.next_sprites.get_mut(slot_idx)
            {
                let (pat_lo, pat_hi) = if ev.entry.attr.flip_h() {
                    (self.cur_fetch_lsb.reverse_bits(), raw_msb.reverse_bits())
                } else {
                    (self.cur_fetch_lsb, raw_msb)
                };
                *dst = ActiveSprite {
                    x: ev.entry.x_byte,
                    attr: ev.entry.attr,
                    pat_lo,
                    pat_hi,
                    is_sprite_zero: ev.is_sprite_zero,
                };
            }
        }
    }

    pub fn compose_pixel(
        &self,
        x: u16,
        mask: PpuMask,
        bg_color: u8,
    ) -> (Option<SpritePixel>, bool) {
        let show_sprites_here = mask.show_sprites()
            && (x >= SpriteTimingSpec::LEFT_CLIP_WIDTH || mask.show_sprites_left8());
        if !show_sprites_here {
            return (None, false);
        }

        let mut winner: Option<SpritePixel> = None;
        let mut hit = false;
        let can_hit_here = mask.show_bg()
            && mask.show_sprites()
            && bg_color != 0
            && x != SpriteTimingSpec::SPRITE_ZERO_NO_HIT_X
            && (x >= SpriteTimingSpec::LEFT_CLIP_WIDTH
                || (mask.show_bg_left8() && mask.show_sprites_left8()));

        for slot in 0..self.active_count {
            let Some(spr) = self.active_sprites.get(slot) else {
                break;
            };
            let spr_x = spr.x as u16;
            if x < spr_x {
                continue;
            }
            let dx = x.saturating_sub(spr_x);
            if dx >= SpriteSize::WIDTH {
                continue;
            }
            let shift = SpriteSize::PIXEL_BIT_BASE.saturating_sub(dx as u8);
            let p0 = (spr.pat_lo >> shift) & 1;
            let p1 = (spr.pat_hi >> shift) & 1;
            let color = (p1 << 1) | p0;
            if color == 0 {
                continue;
            }
            if winner.is_none() {
                winner = Some(SpritePixel {
                    color,
                    palette: spr.attr.palette_index(),
                    behind_bg: spr.attr.behind_bg(),
                });
            }
            if spr.is_sprite_zero && can_hit_here {
                hit = true;
            }
            if winner.is_some() && (!can_hit_here || hit) {
                break;
            }
        }

        (winner, hit)
    }

    pub fn load_active_for_test(&mut self, sprites: &[ActiveSprite]) {
        self.active_sprites = [ActiveSprite::EMPTY; OamEntry::SECONDARY_COUNT];
        let mut count = 0usize;
        for (dst, &src) in self.active_sprites.iter_mut().zip(sprites.iter()) {
            *dst = src;
            count = count.saturating_add(1);
        }
        self.active_count = count;
    }
}

impl Default for SpriteEngine {
    fn default() -> Self {
        Self::new()
    }
}

const fn in_y_range(scanline: u16, y_byte: u8, height: u16) -> bool {
    let y = y_byte as u16;
    scanline >= y && scanline.saturating_sub(y) < height
}

const fn resolve_sprite_lsb_addr(ctrl: PpuCtrl, size: SpriteSize, tile: u8, eff_row: u8) -> u16 {
    match size {
        SpriteSize::Size8x8 => {
            let base = if (ctrl.raw() & SpriteSize::SPRITE_TABLE_CTRL_BIT) != 0 {
                SpriteSize::PATTERN_TABLE_1_BASE
            } else {
                0
            };
            base | ((tile as u16) << SpriteSize::TILE_ADDR_SHIFT) | (eff_row as u16)
        }
        SpriteSize::Size8x16 => {
            let base =
                ((tile & SpriteSize::TABLE_SELECT_BIT) as u16) << SpriteSize::TABLE_ADDR_SHIFT;
            let row_u16 = eff_row as u16;
            let (eff_tile, sub_row) = if row_u16 < SpriteSize::HEIGHT_8X8 {
                (tile & SpriteSize::SUB_TILE_MASK, row_u16)
            } else {
                (
                    (tile & SpriteSize::SUB_TILE_MASK) | SpriteSize::SUB_TILE_LOWER_BIT,
                    row_u16.saturating_sub(SpriteSize::HEIGHT_8X8),
                )
            };
            base | ((eff_tile as u16) << SpriteSize::TILE_ADDR_SHIFT) | sub_row
        }
    }
}

const fn dummy_sprite_lsb_addr(ctrl: PpuCtrl, size: SpriteSize) -> u16 {
    match size {
        SpriteSize::Size8x8 => {
            let base = if (ctrl.raw() & SpriteSize::SPRITE_TABLE_CTRL_BIT) != 0 {
                SpriteSize::PATTERN_TABLE_1_BASE
            } else {
                0
            };
            base | SpriteSize::DUMMY_8X8_TILE_OFFSET
        }
        SpriteSize::Size8x16 => SpriteSize::DUMMY_8X16_LSB_ADDR,
    }
}
