use alloc::boxed::Box;
use alloc::rc::Rc;
use alloc::vec::Vec;
use core::cell::RefCell;
use dotrs_fc_core::{
    Cartridge, Cpu, CpuAddr, FcError, FixedRam, InesHeader, Mapper, MapperId, Mirroring,
    NromMapper, ParsedInesImage, PeripheralBus, PpuAddr, RomBank, StepOutcome, SystemBus,
};

use crate::ppu::Ppu;
use crate::ppu_domain::{PpuEvent, PpuMemoryMap, PpuTiming, Step1Error, Step1Quota, Step1Result};

/// Panic-Free（`try_borrow` / `try_borrow_mut` のみ）で CPU 側・PPU 側へ同一マッパーを共有するラッパです。
#[derive(Clone)]
pub struct SharedMapper {
    inner: Rc<RefCell<Box<dyn Mapper>>>,
}

impl SharedMapper {
    pub fn new(mapper: Box<dyn Mapper>) -> Self {
        Self {
            inner: Rc::new(RefCell::new(mapper)),
        }
    }

    pub fn with_mut<R>(&self, f: impl FnOnce(&mut dyn Mapper) -> R) -> Option<R> {
        let mut guard = self.inner.try_borrow_mut().ok()?;
        Some(f(guard.as_mut()))
    }

    pub fn with_ref<R>(&self, f: impl FnOnce(&dyn Mapper) -> R) -> Option<R> {
        let guard = self.inner.try_borrow().ok()?;
        Some(f(guard.as_ref()))
    }
}

impl Mapper for SharedMapper {
    fn mapper_id(&self) -> MapperId {
        self.with_ref(|m| m.mapper_id()).unwrap_or(MapperId::NROM)
    }

    fn mirroring(&self) -> Mirroring {
        self.with_ref(|m| m.mirroring())
            .unwrap_or(Mirroring::Horizontal)
    }

    fn cpu_peek(&self, addr: CpuAddr) -> Option<u8> {
        self.with_ref(|m| m.cpu_peek(addr)).flatten()
    }

    fn cpu_read(&mut self, addr: CpuAddr) -> Option<u8> {
        self.with_mut(|m| m.cpu_read(addr)).flatten()
    }

    fn cpu_write(&mut self, addr: CpuAddr, val: u8) -> bool {
        self.with_mut(|m| m.cpu_write(addr, val)).unwrap_or(false)
    }

    fn ppu_peek(&self, addr: PpuAddr) -> u8 {
        self.with_ref(|m| m.ppu_peek(addr)).unwrap_or(0)
    }

    fn ppu_read(&mut self, addr: PpuAddr) -> u8 {
        self.with_mut(|m| m.ppu_read(addr)).unwrap_or(0)
    }

    fn ppu_write(&mut self, addr: PpuAddr, val: u8) {
        let _ = self.with_mut(|m| m.ppu_write(addr, val));
    }

    fn tick_cpu_cycle(&mut self) {
        let _ = self.with_mut(|m| m.tick_cpu_cycle());
    }

    fn irq_pending(&self) -> bool {
        self.with_ref(|m| m.irq_pending()).unwrap_or(false)
    }

    fn sram_slice(&self) -> &[u8] {
        &[]
    }

    fn load_sram(&mut self, data: &[u8]) {
        let _ = self.with_mut(|m| m.load_sram(data));
    }
}

/// `dotrs_fc_core::SystemBus` に RP2C02 PPU を接続する周辺機器アダプタです。
pub struct Step1Peripherals {
    pub ppu: Ppu,
    shared_mapper: SharedMapper,
    apu_io_regs: FixedRam,
    irq_line: bool,
}

impl Step1Peripherals {
    pub fn new(shared_mapper: SharedMapper) -> Self {
        Self {
            ppu: Ppu::new(),
            shared_mapper,
            apu_io_regs: FixedRam::new(CpuAddr::APU_IO_BYTES),
            irq_line: false,
        }
    }

    pub fn reset(&mut self) {
        self.ppu.reset();
        self.apu_io_regs.clear();
        self.irq_line = false;
    }

    pub fn set_irq_line(&mut self, asserted: bool) {
        self.irq_line = asserted;
    }
}

impl PeripheralBus for Step1Peripherals {
    fn ppu_peek(&self, reg_index: u8) -> u8 {
        self.ppu.peek_reg(reg_index)
    }

    fn ppu_read(&mut self, reg_index: u8) -> u8 {
        let ppu = &mut self.ppu;
        self.shared_mapper
            .with_mut(|mapper| ppu.read_reg(reg_index, mapper))
            .unwrap_or(0)
    }

    fn ppu_write(&mut self, reg_index: u8, val: u8) {
        let ppu = &mut self.ppu;
        let _ = self
            .shared_mapper
            .with_mut(|mapper| ppu.write_reg(reg_index, val, mapper));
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
        self.ppu.regs.write_oam_dma_byte(offset, val);
    }

    fn on_cpu_cycles(&mut self, cycles: u8) {
        let dots = (cycles as usize).saturating_mul(PpuTiming::DOTS_PER_CPU_CYCLE as usize);
        let ppu = &mut self.ppu;
        let _ = self.shared_mapper.with_mut(|mapper| {
            for _ in 0..dots {
                let _ = ppu.tick_dot(mapper);
            }
        });
    }

    fn take_nmi(&mut self) -> bool {
        self.ppu.take_nmi()
    }

    fn irq_level(&self) -> bool {
        self.irq_line
    }
}

/// CPU（`dotrs_fc_core`）・64KB バス・カートリッジ・RP2C02 PPU を統合した実行機です。
pub struct Step1Machine {
    cpu: Cpu,
    bus: SystemBus<Step1Peripherals>,
    shared_mapper: SharedMapper,
}

impl Step1Machine {
    /// iNES v1 / NES 2.0 バイト列から統合マシンを構築し、電源投入リセットまで完了させます。
    pub fn from_ines_bytes(bytes: &[u8]) -> Step1Result<Self> {
        let parsed = ParsedInesImage::parse(bytes)?;
        if parsed.header.mapper_id != MapperId::NROM {
            return Err(Step1Error::Core(FcError::UnsupportedMapper(
                parsed.header.mapper_id,
            )));
        }
        let prg_bank = RomBank::from_slice(parsed.prg_rom);
        let prg_crc32 = prg_bank.crc32();
        let nrom = NromMapper::create(parsed.header.mirroring, prg_bank, parsed.chr_rom)?;
        let trainer = parsed.trainer.map(|slice| slice.to_vec());
        Ok(Self::from_custom_mapper(
            parsed.header,
            prg_crc32,
            trainer,
            Box::new(nrom),
        ))
    }

    /// 任意の `Mapper` 実装から統合マシンを構築し、電源投入リセットまで完了させます。
    pub fn from_custom_mapper(
        header: InesHeader,
        prg_crc32: u32,
        trainer: Option<Vec<u8>>,
        mapper: Box<dyn Mapper>,
    ) -> Self {
        let shared = SharedMapper::new(mapper);
        let cart =
            Cartridge::from_custom_mapper(header, prg_crc32, trainer, Box::new(shared.clone()));
        let peripherals = Step1Peripherals::new(shared.clone());
        let mut bus = SystemBus::new(cart, peripherals);
        let mut cpu = Cpu::new();
        cpu.power_on(&mut bus);
        Self {
            cpu,
            bus,
            shared_mapper: shared,
        }
    }

    pub fn cpu(&self) -> &Cpu {
        &self.cpu
    }

    pub fn bus(&self) -> &SystemBus<Step1Peripherals> {
        &self.bus
    }

    pub fn bus_mut(&mut self) -> &mut SystemBus<Step1Peripherals> {
        &mut self.bus
    }

    pub fn ppu(&self) -> &Ppu {
        &self.bus.peripherals().ppu
    }

    pub fn ppu_mut(&mut self) -> &mut Ppu {
        &mut self.bus.peripherals_mut().ppu
    }

    pub fn set_event_log_enabled(&mut self, enabled: bool) {
        self.ppu_mut().set_event_log_enabled(enabled);
    }

    pub fn drain_events(&mut self) -> Vec<PpuEvent> {
        self.ppu_mut().drain_events()
    }

    pub fn power_on(&mut self) {
        self.bus.peripherals_mut().reset();
        self.cpu.power_on(&mut self.bus);
    }

    pub fn soft_reset(&mut self) {
        self.cpu.soft_reset(&mut self.bus);
    }

    /// CPU 1 命令（または NMI / IRQ 割り込み）と対応する PPU ドット同期を実行します。
    pub fn step_instruction(&mut self) -> StepOutcome {
        let outcome = self.cpu.step(&mut self.bus);
        if matches!(outcome, StepOutcome::Nmi { .. }) {
            let pc = self.cpu.registers().pc;
            let ppu = self.ppu_mut();
            let frame = ppu.frame_count();
            let scanline = ppu.scanline();
            let dot = ppu.dot();
            ppu.record_event(PpuEvent::NmiTaken {
                pc,
                frame,
                scanline,
                dot,
            });
        }
        outcome
    }

    /// 指定フレーム数完了するまで（または CPU 停止まで）同期実行し、完了フレーム数を返します。
    pub fn run_frames(&mut self, frames: u32) -> Step1Result<u32> {
        let start_frame = self.ppu().frame_count();
        let target_frame = start_frame.saturating_add(frames as u64);
        let mut last_frame = start_frame;
        let mut steps_in_frame: u64 = 0;

        while self.ppu().frame_count() < target_frame {
            if self.cpu.is_halted() {
                break;
            }
            if steps_in_frame >= Step1Quota::MAX_CPU_STEPS_PER_FRAME {
                return Err(Step1Error::QuotaExceeded);
            }
            let _ = self.step_instruction();
            steps_in_frame = steps_in_frame.saturating_add(1);
            let now_frame = self.ppu().frame_count();
            if now_frame != last_frame {
                last_frame = now_frame;
                steps_in_frame = 0;
            }
        }

        let completed = self.ppu().frame_count().saturating_sub(start_frame);
        Ok(completed.min(u32::MAX as u64) as u32)
    }

    /// パターンテーブル `table`（`0` または `1`）の指定タイル 16 バイトを非破壊読み出しします。
    pub fn peek_chr_tile(&self, table: u8, tile: u8) -> [u8; PpuMemoryMap::CHR_TILE_BYTES] {
        let mut out = [0u8; PpuMemoryMap::CHR_TILE_BYTES];
        let table_base = if table == 0 {
            PpuMemoryMap::CHR_START
        } else {
            PpuMemoryMap::CHR_TABLE1_START
        };
        let tile_base = table_base.wrapping_add((tile as u16) << PpuMemoryMap::CHR_TILE_SHIFT);
        let _ = self.shared_mapper.with_ref(|mapper| {
            for (i, slot) in out.iter_mut().enumerate() {
                let addr = tile_base.wrapping_add(i as u16);
                *slot = mapper.ppu_peek(PpuAddr::new(addr));
            }
        });
        out
    }
}
