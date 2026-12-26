use dotrs_fc_core::{Mapper, PpuAddr};
use dotrs_fc_step1::{PpuCtrl, PpuMask};

use crate::step2_domain::{OamEntry, SpriteAttr, SpriteSize, SpriteTimingSpec};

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

    pub const fn active_count(&self) -> usize {
        self.active_count
    }

    pub fn active_sprite(&self, slot: usize) -> Option<ActiveSprite> {
        if slot < self.active_count {
            self.active_sprites.get(slot).copied()
        } else {
            None
        }
    }

    /// 1 PPU ドット分の評価・CHR フェッチ・2 段マルチプレクサ合成・Sprite 0 Hit 判定を行います。
    pub fn process_dot(
        &mut self,
        scanline: u16,
        dot: u16,
        ctrl: PpuCtrl,
        mask: PpuMask,
        primary_oam: &[u8],
        bg_color: u8,
        mapper: &mut dyn Mapper,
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
            self.fetch_slot_subdot(scanline, dot, ctrl, is_prerender_line, mapper);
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

    /// RP2C02 実機ステートマシン（Overflow 斜めアドレスずれバグ再現）で次ライン候補を抽出します。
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
                // 実機 Overflow 検査フェーズ（ミス時に m が +1 される斜め走査バグ）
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
                    // 実機同様に m を 3 回進めて該当ラインの Overflow 評価を確定終了する
                    m = m.saturating_add(SpriteTimingSpec::OVERFLOW_BUG_ADVANCE_STEPS)
                        & SpriteTimingSpec::OVERFLOW_BUG_OFFSET_MASK;
                    let _ = m;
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
        mapper: &mut dyn Mapper,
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
            self.cur_fetch_lsb = mapper.ppu_read(PpuAddr::new(lsb_addr));
        } else {
            let msb_addr = lsb_addr.wrapping_add(SpriteSize::PLANE_MSB_OFFSET);
            let raw_msb = mapper.ppu_read(PpuAddr::new(msb_addr));
            if let Some(ev) = entry_opt
                && let Some(dst) = self.next_sprites.get_mut(slot_idx)
            {
                let (pat_lo, pat_hi) = if ev.entry.attr.flip_h() {
                    (
                        reverse_bits_u8(self.cur_fetch_lsb),
                        reverse_bits_u8(raw_msb),
                    )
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

    /// 2 段マルチプレクサ第 1 段（若番優先 1 個決定）およびドット同期 Sprite 0 Hit 判定を実行します。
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

    /// セルフテスト用：現在ラインへ直接アクティブスプライト配列を設定します。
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

const fn reverse_bits_u8(val: u8) -> u8 {
    val.reverse_bits()
}
