use dotrs_fc_core::{FixedRam, Mapper, PpuAddr};

use crate::ppu_domain::{LoopyRegisters, PpuCtrl, PpuMask, PpuMemoryMap, PpuRegIndex, PpuStatus};
use crate::vram::Vram;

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

    pub fn write_oam_dma_byte(&mut self, offset: u8, val: u8) {
        let dst = self.oam_addr.wrapping_add(offset) as usize;
        self.oam.write(dst, val);
    }

    pub fn take_nmi(&mut self) -> bool {
        let pending = self.nmi_pending;
        self.nmi_pending = false;
        pending
    }

    /// 副作用を一切起こさない非破壊レジスタ参照（診断・逆アセンブラ用）です。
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

    /// 実バス副作用（VBlank クリア・トグルリセット・1 バイト遅延読み取り・自動増分）付きの読み取りです。
    pub fn read(&mut self, reg_index: u8, vram: &Vram, mapper: &mut dyn Mapper) -> u8 {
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
                let ret = if addr <= PpuMemoryMap::NAMETABLE_MIRROR_END {
                    let delayed = self.read_buffer;
                    self.read_buffer = if addr <= PpuMemoryMap::CHR_END {
                        mapper.ppu_read(PpuAddr::new(addr))
                    } else {
                        vram.read_ciram(mapper.mirroring(), addr)
                    };
                    delayed
                } else {
                    let pal_val = vram.read_palette(addr);
                    let masked = (pal_val & self.mask.color_mask())
                        | (self.io_latch & PpuMemoryMap::IO_LATCH_PALETTE_HIGH_MASK);
                    let mirrored_vram_addr = addr & PpuMemoryMap::NAMETABLE_MIRROR_MASK;
                    self.read_buffer = vram.read_ciram(mapper.mirroring(), mirrored_vram_addr);
                    masked
                };
                self.loopy.add_vram_step(self.ctrl.vram_step());
                self.io_latch = ret;
                ret
            }
            _ => self.io_latch,
        }
    }

    /// 実バス書き込みです。`$2000` の VBlank 中 NMI 立ち上がり即時発火にも対応します。
    pub fn write(&mut self, reg_index: u8, val: u8, vram: &mut Vram, mapper: &mut dyn Mapper) {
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
                self.oam.write(self.oam_addr as usize, val);
                self.oam_addr = self.oam_addr.wrapping_add(1);
            }
            PpuRegIndex::SCROLL => {
                self.loopy.write_scroll(val);
            }
            PpuRegIndex::ADDR => {
                self.loopy.write_addr(val);
            }
            PpuRegIndex::DATA => {
                let addr = self.loopy.vram_addr();
                if addr <= PpuMemoryMap::CHR_END {
                    mapper.ppu_write(PpuAddr::new(addr), val);
                } else if addr <= PpuMemoryMap::NAMETABLE_MIRROR_END {
                    vram.write_ciram(mapper.mirroring(), addr, val);
                } else {
                    vram.write_palette(addr, val);
                }
                self.loopy.add_vram_step(self.ctrl.vram_step());
            }
            _ => {}
        }
    }
}

impl Default for PpuRegs {
    fn default() -> Self {
        Self::new()
    }
}
