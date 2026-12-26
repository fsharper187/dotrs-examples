use crate::domain::{FcResult, Mirroring};
use crate::memory::{FixedRam, StateReader, StateWriter};
use crate::ppu::ppu_domain::PpuMemoryMap;

/// RP2C02 内蔵 VRAM（CIRAM ネームテーブル 4KB 相当）および 32B パレット RAM です。
pub struct Vram {
    ciram: FixedRam,
    palette: FixedRam,
}

impl Vram {
    pub fn new() -> Self {
        Self {
            ciram: FixedRam::new(PpuMemoryMap::CIRAM_FOUR_SCREEN_BYTES),
            palette: FixedRam::new(PpuMemoryMap::PALETTE_RAM_BYTES),
        }
    }

    pub fn clear(&mut self) {
        self.ciram.clear();
        self.palette.clear();
    }

    pub const fn resolve_ciram_offset(mirroring: Mirroring, raw_addr: u16) -> usize {
        let nt_addr = raw_addr & PpuMemoryMap::NAMETABLE_MIRROR_MASK;
        let rel = nt_addr.wrapping_sub(PpuMemoryMap::NAMETABLE_START);
        let table =
            (rel >> PpuMemoryMap::NAMETABLE_TABLE_SHIFT) & PpuMemoryMap::NAMETABLE_TABLE_MASK;
        let offset = (nt_addr & PpuMemoryMap::NAMETABLE_OFFSET_MASK) as usize;

        let page = match mirroring {
            Mirroring::Horizontal => {
                if table <= 1 {
                    0
                } else {
                    1
                }
            }
            Mirroring::Vertical => {
                if (table & 1) == 0 {
                    0
                } else {
                    1
                }
            }
            Mirroring::SingleScreenLower => 0,
            Mirroring::SingleScreenUpper => 1,
            Mirroring::FourScreen => table as usize,
        };
        page.saturating_mul(PpuMemoryMap::NAMETABLE_PAGE_BYTES)
            .saturating_add(offset)
    }

    pub const fn resolve_palette_offset(raw_addr: u16) -> usize {
        let raw_idx = (raw_addr.wrapping_sub(PpuMemoryMap::PALETTE_START)
            & PpuMemoryMap::PALETTE_MASK) as usize;
        if (raw_idx & PpuMemoryMap::PALETTE_BG_MIRROR_CHECK)
            == PpuMemoryMap::PALETTE_BG_MIRROR_VALUE
        {
            raw_idx & PpuMemoryMap::PALETTE_BG_MIRROR_MASK
        } else {
            raw_idx
        }
    }

    pub fn read_ciram(&self, mirroring: Mirroring, raw_addr: u16) -> u8 {
        self.ciram
            .read(Self::resolve_ciram_offset(mirroring, raw_addr))
    }

    pub fn write_ciram(&mut self, mirroring: Mirroring, raw_addr: u16, val: u8) {
        self.ciram
            .write(Self::resolve_ciram_offset(mirroring, raw_addr), val);
    }

    pub fn read_palette(&self, raw_addr: u16) -> u8 {
        self.palette.read(Self::resolve_palette_offset(raw_addr))
            & PpuMemoryMap::PALETTE_COLOR_VALUE_MASK
    }

    pub fn read_palette_offset(&self, offset: usize) -> u8 {
        let addr =
            PpuMemoryMap::PALETTE_START.wrapping_add((offset as u16) & PpuMemoryMap::PALETTE_MASK);
        self.read_palette(addr)
    }

    pub fn write_palette(&mut self, raw_addr: u16, val: u8) {
        self.palette.write(
            Self::resolve_palette_offset(raw_addr),
            val & PpuMemoryMap::PALETTE_COLOR_VALUE_MASK,
        );
    }

    pub fn save_state(&self, writer: &mut StateWriter) {
        writer.write_bytes(self.ciram.as_slice());
        writer.write_bytes(self.palette.as_slice());
    }

    pub fn load_state(&mut self, reader: &mut StateReader<'_>) -> FcResult<()> {
        let ciram = reader.read_exact_slice(self.ciram.len())?;
        let palette = reader.read_exact_slice(self.palette.len())?;
        self.ciram.copy_from_exact(ciram)?;
        self.palette.copy_from_exact(palette)?;
        Ok(())
    }
}

impl Default for Vram {
    fn default() -> Self {
        Self::new()
    }
}
