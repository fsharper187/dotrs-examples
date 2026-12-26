use crate::cartridge::Cartridge;
use crate::domain::{CpuAddr, CpuCycle};
use crate::memory::FixedRam;

/// PPU / APU / コントローラ等、後続ステップで差し替え可能な周辺機器バス契約です。
pub trait PeripheralBus {
    fn ppu_peek(&self, reg_index: u8) -> u8;
    fn ppu_read(&mut self, reg_index: u8) -> u8;
    fn ppu_write(&mut self, reg_index: u8, val: u8);

    fn apu_io_peek(&self, addr: CpuAddr) -> u8;
    fn apu_io_read(&mut self, addr: CpuAddr) -> u8;
    fn apu_io_write(&mut self, addr: CpuAddr, val: u8);

    fn write_oam_dma_byte(&mut self, offset: u8, val: u8);
    fn on_cpu_bus_sample(&mut self, _val: u8) {}
    fn on_oam_dma(&mut self, _page: u8, _stall_cycles: u64) {}
    fn on_cpu_cycles(&mut self, cycles: u8);
    fn take_nmi(&mut self) -> bool;
    fn irq_level(&self) -> bool;
}

/// `dotrs-fc-core` 既定のスタブ周辺機器実装です。
pub struct StubPeripherals {
    ppu_regs: FixedRam,
    apu_io_regs: FixedRam,
    oam: FixedRam,
    pending_nmi: bool,
    irq_line: bool,
    elapsed_cycles: CpuCycle,
}

impl StubPeripherals {
    pub fn new() -> Self {
        Self {
            ppu_regs: FixedRam::new(CpuAddr::PPU_REG_COUNT),
            apu_io_regs: FixedRam::new(CpuAddr::APU_IO_BYTES),
            oam: FixedRam::new(CpuCycle::OAM_DMA_BYTES),
            pending_nmi: false,
            irq_line: false,
            elapsed_cycles: CpuCycle::ZERO,
        }
    }

    pub fn trigger_nmi(&mut self) {
        self.pending_nmi = true;
    }

    pub fn set_irq_line(&mut self, asserted: bool) {
        self.irq_line = asserted;
    }

    pub fn oam_byte(&self, offset: u8) -> u8 {
        self.oam.read(offset as usize)
    }

    pub fn oam_slice(&self) -> &[u8] {
        self.oam.as_slice()
    }

    pub fn elapsed_cycles(&self) -> CpuCycle {
        self.elapsed_cycles
    }
}

impl Default for StubPeripherals {
    fn default() -> Self {
        Self::new()
    }
}

impl PeripheralBus for StubPeripherals {
    fn ppu_peek(&self, reg_index: u8) -> u8 {
        self.ppu_regs
            .read((reg_index as u16 & CpuAddr::PPU_REG_MASK) as usize)
    }

    fn ppu_read(&mut self, reg_index: u8) -> u8 {
        self.ppu_peek(reg_index)
    }

    fn ppu_write(&mut self, reg_index: u8, val: u8) {
        self.ppu_regs
            .write((reg_index as u16 & CpuAddr::PPU_REG_MASK) as usize, val);
    }

    fn apu_io_peek(&self, addr: CpuAddr) -> u8 {
        self.apu_io_regs.read(addr.apu_io_offset())
    }

    fn apu_io_read(&mut self, addr: CpuAddr) -> u8 {
        self.apu_io_peek(addr)
    }

    fn apu_io_write(&mut self, addr: CpuAddr, val: u8) {
        self.apu_io_regs.write(addr.apu_io_offset(), val);
    }

    fn write_oam_dma_byte(&mut self, offset: u8, val: u8) {
        self.oam.write(offset as usize, val);
    }

    fn on_cpu_cycles(&mut self, cycles: u8) {
        self.elapsed_cycles = self.elapsed_cycles.saturating_add(cycles as u64);
    }

    fn take_nmi(&mut self) -> bool {
        let active = self.pending_nmi;
        self.pending_nmi = false;
        active
    }

    fn irq_level(&self) -> bool {
        self.irq_line
    }
}

/// 64KB CPU メモリ空間を統合するシステムバスです。
pub struct SystemBus<P: PeripheralBus = StubPeripherals> {
    wram: FixedRam,
    cartridge: Cartridge,
    peripherals: P,
    cycles: CpuCycle,
    pending_dma_stall: CpuCycle,
}

impl<P: PeripheralBus> SystemBus<P> {
    pub fn new(cartridge: Cartridge, peripherals: P) -> Self {
        Self {
            wram: FixedRam::new(CpuAddr::WRAM_BYTES),
            cartridge,
            peripherals,
            cycles: CpuCycle::ZERO,
            pending_dma_stall: CpuCycle::ZERO,
        }
    }

    pub fn cartridge(&self) -> &Cartridge {
        &self.cartridge
    }

    pub fn cartridge_mut(&mut self) -> &mut Cartridge {
        &mut self.cartridge
    }

    pub fn peripherals(&self) -> &P {
        &self.peripherals
    }

    pub fn peripherals_mut(&mut self) -> &mut P {
        &mut self.peripherals
    }

    pub fn cycles(&self) -> CpuCycle {
        self.cycles
    }

    /// 副作用を起こさない非破壊読み取り（逆アセンブラ／トレーサ／`--peek` 用）です。
    pub fn peek(&self, addr: CpuAddr) -> u8 {
        let raw = addr.raw();
        if raw <= CpuAddr::WRAM_END {
            self.wram.read(addr.wram_offset())
        } else if raw <= CpuAddr::PPU_REG_END {
            self.peripherals.ppu_peek(addr.ppu_reg_index())
        } else if raw <= CpuAddr::APU_TEST_END {
            self.peripherals.apu_io_peek(addr)
        } else {
            self.cartridge.cpu_peek(addr).unwrap_or(0)
        }
    }

    /// 周辺機器副作用を含む実バス読み取りです。
    pub fn read(&mut self, addr: CpuAddr) -> u8 {
        let raw = addr.raw();
        let val = if raw <= CpuAddr::WRAM_END {
            self.wram.read(addr.wram_offset())
        } else if raw <= CpuAddr::PPU_REG_END {
            self.peripherals.ppu_read(addr.ppu_reg_index())
        } else if raw <= CpuAddr::APU_TEST_END {
            self.peripherals.apu_io_read(addr)
        } else {
            self.cartridge.cpu_read(addr).unwrap_or(0)
        };
        self.peripherals.on_cpu_bus_sample(val);
        val
    }

    /// 64KB バスへの書き込みを行います（`$4014` は OAM DMA 転送とストール記録を起動）。
    pub fn write(&mut self, addr: CpuAddr, val: u8) {
        self.peripherals.on_cpu_bus_sample(val);
        let raw = addr.raw();
        if raw <= CpuAddr::WRAM_END {
            self.wram.write(addr.wram_offset(), val);
        } else if raw <= CpuAddr::PPU_REG_END {
            self.peripherals.ppu_write(addr.ppu_reg_index(), val);
        } else if raw == CpuAddr::OAM_DMA_REG {
            self.perform_oam_dma(val);
        } else if raw <= CpuAddr::APU_TEST_END {
            self.peripherals.apu_io_write(addr, val);
        } else {
            let _ = self.cartridge.cpu_write(addr, val);
        }
    }

    fn perform_oam_dma(&mut self, page: u8) {
        let base = CpuAddr::from_le_bytes(0, page);
        for offset in 0..CpuCycle::OAM_DMA_BYTES {
            let src_addr = base.wrapping_add(offset as u16);
            let data = self.read(src_addr);
            self.peripherals.write_oam_dma_byte(offset as u8, data);
        }
        let penalty = if self.cycles.is_odd() {
            CpuCycle::OAM_DMA_ODD_PENALTY
        } else {
            0
        };
        let stall = CpuCycle::OAM_DMA_BASE_CYCLES.saturating_add(penalty);
        self.peripherals.on_oam_dma(page, stall);
        self.pending_dma_stall = self.pending_dma_stall.saturating_add(stall);
        self.advance_cpu_cycles(stall);
    }

    /// `$4014` 書き込みで発生した DMA ストールサイクルを取り出してゼロクリアします。
    pub fn take_dma_stall_cycles(&mut self) -> CpuCycle {
        let stall = self.pending_dma_stall;
        self.pending_dma_stall = CpuCycle::ZERO;
        stall
    }

    /// 周辺機器とカートリッジマッパーへ CPU 経過サイクルを通知します。
    pub fn advance_cpu_cycles(&mut self, cycles: u64) {
        self.cycles = self.cycles.saturating_add(cycles);
        let mut remaining = cycles;
        while remaining > 0 {
            let chunk = remaining.min(CpuCycle::DMA_CHUNK_MAX);
            self.peripherals.on_cpu_cycles(chunk as u8);
            remaining = remaining.saturating_sub(chunk);
        }
        for _ in 0..cycles {
            self.cartridge.tick_cpu_cycle();
        }
    }

    pub fn peek_u16(&self, addr: CpuAddr) -> u16 {
        let lo = self.peek(addr);
        let hi = self.peek(addr.wrapping_add(1));
        CpuAddr::from_le_bytes(lo, hi).raw()
    }

    pub fn read_u16(&mut self, addr: CpuAddr) -> u16 {
        let lo = self.read(addr);
        let hi = self.read(addr.wrapping_add(1));
        CpuAddr::from_le_bytes(lo, hi).raw()
    }

    pub fn peek_addr(&self, addr: CpuAddr) -> CpuAddr {
        CpuAddr::new(self.peek_u16(addr))
    }

    pub fn read_addr(&mut self, addr: CpuAddr) -> CpuAddr {
        CpuAddr::new(self.read_u16(addr))
    }

    pub fn poll_nmi(&mut self) -> bool {
        self.peripherals.take_nmi()
    }

    pub fn irq_active(&self) -> bool {
        self.peripherals.irq_level() || self.cartridge.irq_pending()
    }
}
