use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use dotrs::System::IO::Hashing::Crc32;
use dotrs_fc_core::{FixedRam, RomQuota, format_hex_u8};

use crate::ppu_domain::{NesSystemPalette, PpuMemoryMap, RgbColor, ScreenGeometry};

/// `256×240` の 6-bit NES パレットインデックスフレームバッファです。
pub struct FrameBuffer {
    indices: FixedRam,
}

impl FrameBuffer {
    pub fn new() -> Self {
        Self {
            indices: FixedRam::new(ScreenGeometry::PIXEL_COUNT),
        }
    }

    pub fn clear(&mut self) {
        self.indices.clear();
    }

    pub fn set_pixel(&mut self, x: usize, y: usize, nes_color: u8) {
        if x >= ScreenGeometry::WIDTH || y >= ScreenGeometry::HEIGHT {
            return;
        }
        let offset = y.saturating_mul(ScreenGeometry::WIDTH).saturating_add(x);
        self.indices
            .write(offset, nes_color & PpuMemoryMap::PALETTE_COLOR_VALUE_MASK);
    }

    pub fn pixel(&self, x: usize, y: usize) -> u8 {
        if x >= ScreenGeometry::WIDTH || y >= ScreenGeometry::HEIGHT {
            return 0;
        }
        let offset = y.saturating_mul(ScreenGeometry::WIDTH).saturating_add(x);
        self.indices.read(offset)
    }

    pub fn pixel_rgb(&self, x: usize, y: usize) -> RgbColor {
        NesSystemPalette::lookup(self.pixel(x, y))
    }

    /// `184,320` バイトの RGB24 ペイロードを生成します。
    pub fn to_rgb24(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(ScreenGeometry::RGB_BYTES);
        for &nes_color in self.indices.as_slice() {
            let rgb = NesSystemPalette::lookup(nes_color);
            out.push(rgb.r);
            out.push(rgb.g);
            out.push(rgb.b);
        }
        out
    }

    /// RGB24 ペイロードに対する CRC-32 をストリーミング計算します。
    pub fn rgb_crc32(&self) -> u32 {
        let mut hasher = Crc32::new();
        for &nes_color in self.indices.as_slice() {
            let rgb = NesSystemPalette::lookup(nes_color);
            let triple: [u8; ScreenGeometry::RGB_CHANNELS] = [rgb.r, rgb.g, rgb.b];
            hasher.update(&triple);
        }
        hasher.finalize()
    }

    /// 固定ヘッダ付き PPM `P6`（計 `184,335` バイト）を生成します。
    pub fn encode_ppm_p6(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(ScreenGeometry::PPM_TOTAL_BYTES);
        out.extend_from_slice(ScreenGeometry::PPM_HEADER);
        for &nes_color in self.indices.as_slice() {
            let rgb = NesSystemPalette::lookup(nes_color);
            out.push(rgb.r);
            out.push(rgb.g);
            out.push(rgb.b);
        }
        out
    }

    /// ANSI エスケープ不使用の `32×30` プレーン ASCII 画面要約を生成します。
    pub fn render_ascii_summary(&self) -> String {
        let mut out = String::with_capacity(
            ScreenGeometry::TILE_ROWS.saturating_mul(ScreenGeometry::TILE_COLS.saturating_add(4)),
        );
        out.push_str(ScreenGeometry::ASCII_BORDER_ROW);
        out.push('\n');

        for ty in 0..ScreenGeometry::TILE_ROWS {
            out.push('|');
            for tx in 0..ScreenGeometry::TILE_COLS {
                let ch = self.block_ascii_char(tx, ty);
                out.push(ch);
            }
            out.push('|');
            out.push('\n');
        }

        out.push_str(ScreenGeometry::ASCII_BORDER_ROW);
        out
    }

    fn block_ascii_char(&self, tx: usize, ty: usize) -> char {
        let base_x = tx.saturating_mul(ScreenGeometry::TILE_PIXELS);
        let base_y = ty.saturating_mul(ScreenGeometry::TILE_PIXELS);
        let mut r_sum: u32 = 0;
        let mut g_sum: u32 = 0;
        let mut b_sum: u32 = 0;
        let mut any_nonzero = false;

        for dy in 0..ScreenGeometry::TILE_PIXELS {
            for dx in 0..ScreenGeometry::TILE_PIXELS {
                let rgb = self.pixel_rgb(base_x.saturating_add(dx), base_y.saturating_add(dy));
                if rgb.r != 0 || rgb.g != 0 || rgb.b != 0 {
                    any_nonzero = true;
                }
                r_sum = r_sum.saturating_add(rgb.r as u32);
                g_sum = g_sum.saturating_add(rgb.g as u32);
                b_sum = b_sum.saturating_add(rgb.b as u32);
            }
        }

        if !any_nonzero {
            return ScreenGeometry::ASCII_DOT;
        }

        let weighted = r_sum
            .saturating_mul(ScreenGeometry::LUMA_R_WEIGHT)
            .saturating_add(g_sum.saturating_mul(ScreenGeometry::LUMA_G_WEIGHT))
            .saturating_add(b_sum.saturating_mul(ScreenGeometry::LUMA_B_WEIGHT));
        let luma = (weighted / ScreenGeometry::LUMA_BLOCK_DIVISOR).max(1);

        if luma <= ScreenGeometry::LUMA_TIER1_MAX {
            ScreenGeometry::ASCII_COLON
        } else if luma <= ScreenGeometry::LUMA_TIER2_MAX {
            ScreenGeometry::ASCII_PLUS
        } else if luma <= ScreenGeometry::LUMA_TIER3_MAX {
            ScreenGeometry::ASCII_HASH
        } else {
            ScreenGeometry::ASCII_AT
        }
    }
}

impl Default for FrameBuffer {
    fn default() -> Self {
        Self::new()
    }
}

/// 16 バイトの 2bpp CHR タイルを `tile=0xXX table=T` ヘッダ付き 8×8 ASCII ダンプへ整形します。
pub fn format_chr_tile_dump(
    tile_bytes: &[u8; PpuMemoryMap::CHR_TILE_BYTES],
    table: u8,
    tile: u8,
) -> String {
    let mut out = format!("tile=0x{} table={table}\n", format_hex_u8(tile));
    for row in 0..PpuMemoryMap::CHR_PLANE_BYTES {
        let lo = tile_bytes.get(row).copied().unwrap_or(0);
        let hi = tile_bytes
            .get(row.saturating_add(PpuMemoryMap::CHR_PLANE_BYTES))
            .copied()
            .unwrap_or(0);
        for col in 0..ScreenGeometry::TILE_PIXELS {
            let shift = PpuMemoryMap::CHR_PIXEL_BIT_BASE.saturating_sub(col as u8);
            let p0 = (lo >> shift) & 1;
            let p1 = (hi >> shift) & 1;
            let val = (p1 << 1) | p0;
            let ch = match val {
                PpuMemoryMap::PIXEL_PAT_ZERO => '.',
                PpuMemoryMap::PIXEL_PAT_ONE => '1',
                PpuMemoryMap::PIXEL_PAT_TWO => '2',
                _ => '3',
            };
            out.push(ch);
        }
        if row.saturating_add(1) < PpuMemoryMap::CHR_PLANE_BYTES {
            out.push('\n');
        }
    }
    out
}

/// 動的合成した iNES バイト列内の指定 CHR-ROM タイル（16B）を上書きします。
pub fn patch_ines_chr_tile(
    ines_bytes: &mut [u8],
    prg_bytes: usize,
    has_trainer: bool,
    table: u8,
    tile: u8,
    tile_data: &[u8; PpuMemoryMap::CHR_TILE_BYTES],
) -> bool {
    let trainer_len = if has_trainer {
        RomQuota::TRAINER_BYTES
    } else {
        0
    };
    let chr_base = RomQuota::HEADER_BYTES
        .saturating_add(trainer_len)
        .saturating_add(prg_bytes);
    let table_offset = if table == 0 {
        0usize
    } else {
        PpuMemoryMap::CHR_TABLE1_START as usize
    };
    let tile_offset = (tile as usize).saturating_mul(PpuMemoryMap::CHR_TILE_BYTES);
    let start = chr_base
        .saturating_add(table_offset)
        .saturating_add(tile_offset);
    let end = start.saturating_add(PpuMemoryMap::CHR_TILE_BYTES);
    let Some(dst) = ines_bytes.get_mut(start..end) else {
        return false;
    };
    for (slot, &val) in dst.iter_mut().zip(tile_data.iter()) {
        *slot = val;
    }
    true
}
