use alloc::string::String;
use alloc::vec::Vec;
use dotrs::System::IO::Hashing::Crc32;

use crate::domain::FcResult;
use crate::memory::{FixedRam, StateReader, StateWriter};
use crate::ppu::ppu_domain::{NesSystemPalette, PpuMemoryMap, RgbColor, ScreenGeometry};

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

    pub fn as_slice(&self) -> &[u8] {
        self.indices.as_slice()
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

    /// ANSI エスケープ・Unicode 記号を一切含まない `64×30` 10 階調プレーン ASCII 画面を生成します。
    pub fn render_plain_ascii(&self) -> String {
        let cols = ScreenGeometry::PLAIN_ASCII_COLS;
        let rows = ScreenGeometry::PLAIN_ASCII_ROWS;
        let mut out = String::with_capacity(rows.saturating_mul(cols.saturating_add(1)));
        for row in 0..rows {
            if row > 0 {
                out.push('\n');
            }
            for col in 0..cols {
                let ch = self.sample_plain_ascii_cell(col, row);
                out.push(ch);
            }
        }
        out
    }

    pub fn sample_plain_ascii_cell(&self, col: usize, row: usize) -> char {
        let base_x = col.saturating_mul(ScreenGeometry::PLAIN_ASCII_BLOCK_W);
        let base_y = row.saturating_mul(ScreenGeometry::PLAIN_ASCII_BLOCK_H);
        let mut luma_sum: u32 = 0;
        let mut count: u32 = 0;
        for dy in 0..ScreenGeometry::PLAIN_ASCII_BLOCK_H {
            for dx in 0..ScreenGeometry::PLAIN_ASCII_BLOCK_W {
                let rgb = self.pixel_rgb(base_x.saturating_add(dx), base_y.saturating_add(dy));
                let luma = (rgb.r as u32)
                    .saturating_mul(ScreenGeometry::LUMA_R_WEIGHT)
                    .saturating_add((rgb.g as u32).saturating_mul(ScreenGeometry::LUMA_G_WEIGHT))
                    .saturating_add((rgb.b as u32).saturating_mul(ScreenGeometry::LUMA_B_WEIGHT))
                    >> ScreenGeometry::LUMA_SHIFT_BITS;
                luma_sum = luma_sum.saturating_add(luma);
                count = count.saturating_add(1);
            }
        }
        let avg = luma_sum.checked_div(count).unwrap_or(0);
        let ramp_len = ScreenGeometry::PLAIN_ASCII_RAMP.len() as u32;
        let idx = avg
            .saturating_mul(ramp_len)
            .checked_div(256)
            .unwrap_or(0)
            .min(ramp_len.saturating_sub(1)) as usize;
        ScreenGeometry::PLAIN_ASCII_RAMP
            .get(idx)
            .copied()
            .unwrap_or(' ')
    }

    pub fn save_state(&self, writer: &mut StateWriter) {
        writer.write_bytes(self.indices.as_slice());
    }

    pub fn load_state(&mut self, reader: &mut StateReader<'_>) -> FcResult<()> {
        let bytes = reader.read_exact_slice(self.indices.len())?;
        self.indices.copy_from_exact(bytes)
    }
}

impl Default for FrameBuffer {
    fn default() -> Self {
        Self::new()
    }
}
