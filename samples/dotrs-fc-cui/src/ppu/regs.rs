use crate::cart::Cartridge;
use crate::domain::{FcResult, PpuAddr};
use crate::memory::{FixedRam, StateReader, StateWriter};
use crate::ppu::ppu_domain::{
    LoopyRegisters, PpuCtrl, PpuMask, PpuMemoryMap, PpuRegIndex, PpuStatus,
};
use crate::ppu::sprite::{OamEntry, SpriteAttr};
use crate::ppu::vram::Vram;

/// RP2C02 レジスタ群（`$2000..=$2007`）・Loopy 内部レジスタ・OAM RAM・I/O ラッチです。
pub struct PpuRegs {
    pub ctrl: PpuCtrl,
    pub mask: PpuMask,
    pub status: PpuStatus,
    pub loopy: LoopyRegisters,
    pub oam_addr: u8,
    pub read_buffer: u8,
    pub io_latch: u8,
    pub nmi_pending: bool,
    oam: FixedRam,
}

impl PpuRegs {
    pub fn new() -> Self {
        Self {
            ctrl: PpuCtrl::ZERO,
            mask: PpuMask::ZERO,
            status: PpuStatus::ZERO,
            loopy: LoopyRegisters::new(),
            oam_addr: 0,
            read_buffer: 0,
            io_latch: 0,
            nmi_pending: false,
            oam: FixedRam::new(PpuMemoryMap::OAM_BYTES),
        }
    }

    pub fn reset(&mut self) {
        self.ctrl = PpuCtrl::ZERO;
        self.mask = PpuMask::ZERO;
        self.status = PpuStatus::ZERO;
        self.loopy = LoopyRegisters::new();
        self.oam_addr = 0;
        self.read_buffer = 0;
        self.io_latch = 0;
        self.nmi_pending = false;
        self.oam.clear();
    }

    pub fn oam_byte(&self, offset: u8) -> u8 {
        self.oam.read(offset as usize)
    }

    pub fn oam_slice(&self) -> &[u8] {
        self.oam.as_slice()
    }

    pub fn mask_oam_value(oam_offset: u8, val: u8) -> u8 {
        if (oam_offset as usize & OamEntry::ATTR_OFFSET_MASK) == OamEntry::ATTR_BYTE_OFFSET {
            val & SpriteAttr::IMPLEMENTED_BITS_MASK
        } else {
            val
        }
    }

    pub fn write_oam_dma_byte(&mut self, offset: u8, val: u8) {
        let dst = self.oam_addr.wrapping_add(offset);
        let masked = Self::mask_oam_value(dst, val);
        self.oam.write(dst as usize, masked);
    }

    pub fn take_nmi(&mut self) -> bool {
        let pending = self.nmi_pending;
        self.nmi_pending = false;
        pending
    }

    pub fn peek(&self, reg_index: u8, vram: &Vram) -> u8 {
        match reg_index & PpuRegIndex::MASK_3BIT {
            PpuRegIndex::STATUS => {
                (self.status.raw() & PpuStatus::FLAG_BITS_MASK)
                    | (self.io_latch & PpuStatus::OPEN_BUS_MASK)
            }
            PpuRegIndex::OAM_DATA => self.oam.read(self.oam_addr as usize),
            PpuRegIndex::DATA => {
                let addr = self.loopy.vram_addr();
                if addr >= PpuMemoryMap::PALETTE_START {
                    let pal_val = vram.read_palette(addr);
                    (pal_val & self.mask.color_mask())
                        | (self.io_latch & PpuMemoryMap::IO_LATCH_PALETTE_HIGH_MASK)
                } else {
                    self.read_buffer
                }
            }
            _ => self.io_latch,
        }
    }

    pub fn read(
        &mut self,
        reg_index: u8,
        vram: &Vram,
        cart: &mut Cartridge,
        total_dots: u64,
    ) -> u8 {
        match reg_index & PpuRegIndex::MASK_3BIT {
            PpuRegIndex::STATUS => {
                let ret = (self.status.raw() & PpuStatus::FLAG_BITS_MASK)
                    | (self.io_latch & PpuStatus::OPEN_BUS_MASK);
                self.status.set_vblank(false);
                self.loopy.reset_latch();
                self.io_latch = ret;
                ret
            }
            PpuRegIndex::OAM_DATA => {
                let ret = self.oam.read(self.oam_addr as usize);
                self.io_latch = ret;
                ret
            }
            PpuRegIndex::DATA => {
                let addr = self.loopy.vram_addr();
                cart.notify_ppu_address(PpuAddr::new(addr), total_dots);
                let ret = if addr <= PpuMemoryMap::NAMETABLE_MIRROR_END {
                    let delayed = self.read_buffer;
                    self.read_buffer = if addr <= PpuMemoryMap::CHR_END {
                        cart.ppu_read(PpuAddr::new(addr))
                    } else {
                        vram.read_ciram(cart.mirroring(), addr)
                    };
                    delayed
                } else {
                    let pal_val = vram.read_palette(addr);
                    let masked = (pal_val & self.mask.color_mask())
                        | (self.io_latch & PpuMemoryMap::IO_LATCH_PALETTE_HIGH_MASK);
                    let mirrored_vram_addr = addr & PpuMemoryMap::NAMETABLE_MIRROR_MASK;
                    self.read_buffer = vram.read_ciram(cart.mirroring(), mirrored_vram_addr);
                    masked
                };
                self.loopy.add_vram_step(self.ctrl.vram_step());
                cart.notify_ppu_address(PpuAddr::new(self.loopy.vram_addr()), total_dots);
                self.io_latch = ret;
                ret
            }
            _ => self.io_latch,
        }
    }

    pub fn write(
        &mut self,
        reg_index: u8,
        val: u8,
        vram: &mut Vram,
        cart: &mut Cartridge,
        total_dots: u64,
    ) {
        self.io_latch = val;
        match reg_index & PpuRegIndex::MASK_3BIT {
            PpuRegIndex::CTRL => {
                let prev_nmi = self.ctrl.nmi_enabled();
                self.ctrl = PpuCtrl::new(val);
                self.loopy.write_ctrl(val);
                if self.status.vblank() && !prev_nmi && self.ctrl.nmi_enabled() {
                    self.nmi_pending = true;
                }
            }
            PpuRegIndex::MASK => {
                self.mask = PpuMask::new(val);
            }
            PpuRegIndex::OAM_ADDR => {
                self.oam_addr = val;
            }
            PpuRegIndex::OAM_DATA => {
                let masked = Self::mask_oam_value(self.oam_addr, val);
                self.oam.write(self.oam_addr as usize, masked);
                self.oam_addr = self.oam_addr.wrapping_add(1);
            }
            PpuRegIndex::SCROLL => {
                self.loopy.write_scroll(val);
            }
            PpuRegIndex::ADDR => {
                if self.loopy.write_addr(val) {
                    cart.notify_ppu_address(PpuAddr::new(self.loopy.vram_addr()), total_dots);
                }
            }
            PpuRegIndex::DATA => {
                let addr = self.loopy.vram_addr();
                cart.notify_ppu_address(PpuAddr::new(addr), total_dots);
                if addr <= PpuMemoryMap::CHR_END {
                    cart.ppu_write(PpuAddr::new(addr), val);
                } else if addr <= PpuMemoryMap::NAMETABLE_MIRROR_END {
                    vram.write_ciram(cart.mirroring(), addr, val);
                } else {
                    vram.write_palette(addr, val);
                }
                self.loopy.add_vram_step(self.ctrl.vram_step());
                cart.notify_ppu_address(PpuAddr::new(self.loopy.vram_addr()), total_dots);
            }
            _ => {}
        }
    }

    pub fn save_state(&self, writer: &mut StateWriter) {
        writer.write_u8(self.ctrl.raw());
        writer.write_u8(self.mask.raw());
        writer.write_u8(self.status.raw());
        writer.write_u16_le(self.loopy.v);
        writer.write_u16_le(self.loopy.t);
        writer.write_u8(self.loopy.x);
        writer.write_bool(self.loopy.w);
        writer.write_u8(self.oam_addr);
        writer.write_u8(self.read_buffer);
        writer.write_u8(self.io_latch);
        writer.write_bool(self.nmi_pending);
        writer.write_bytes(self.oam.as_slice());
    }

    pub fn load_state(&mut self, reader: &mut StateReader<'_>) -> FcResult<()> {
        let ctrl = PpuCtrl::new(reader.read_u8()?);
        let mask = PpuMask::new(reader.read_u8()?);
        let status = PpuStatus::new(reader.read_u8()?);
        let v = reader.read_u16_le()?;
        let t = reader.read_u16_le()?;
        let x = reader.read_u8()?;
        let w = reader.read_bool()?;
        let oam_addr = reader.read_u8()?;
        let read_buffer = reader.read_u8()?;
        let io_latch = reader.read_u8()?;
        let nmi_pending = reader.read_bool()?;
        let oam = reader.read_exact_slice(self.oam.len())?;
        self.oam.copy_from_exact(oam)?;
        self.ctrl = ctrl;
        self.mask = mask;
        self.status = status;
        self.loopy = LoopyRegisters { v, t, x, w };
        self.oam_addr = oam_addr;
        self.read_buffer = read_buffer;
        self.io_latch = io_latch;
        self.nmi_pending = nmi_pending;
        Ok(())
    }
}

impl Default for PpuRegs {
    fn default() -> Self {
        Self::new()
    }
}
