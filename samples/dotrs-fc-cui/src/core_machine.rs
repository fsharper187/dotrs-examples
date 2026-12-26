use alloc::vec::Vec;

use crate::apu::{Apu, ApuTiming};
use crate::cart::Cartridge;
use crate::cpu::{Cpu, CpuBus, StepOutcome};
use crate::domain::{
    CpuAddr, CpuCycle, CpuRunState, CycleQuota, FcError, FcResult, FrameOutcome, MapperId,
    Mirroring, StateFormatSpec, TraceEvent, TraceEventKind,
};
use crate::joypad::{JoypadBusSpec, JoypadPair, PadButtons};
use crate::memory::{FixedRam, StateReader, StateWriter};
use crate::ppu::{FrameBuffer, Ppu};

struct FamicomBus {
    wram: FixedRam,
    ppu: Ppu,
    apu: Apu,
    joypads: JoypadPair,
    cartridge: Cartridge,
    bus_cycles: CpuCycle,
    pending_dma_stall: CpuCycle,
    last_cpu_data_bus: u8,
    in_dmc_dma: bool,
    prev_mmc3_irq: bool,
    frame_completed_flag: bool,
    event_log_enabled: bool,
    current_step_index: u64,
    events: Vec<TraceEvent>,
}

impl FamicomBus {
    fn new(cartridge: Cartridge) -> Self {
        Self {
            wram: FixedRam::new(CpuAddr::WRAM_BYTES),
            ppu: Ppu::new(),
            apu: Apu::new(),
            joypads: JoypadPair::new(),
            cartridge,
            bus_cycles: CpuCycle::ZERO,
            pending_dma_stall: CpuCycle::ZERO,
            last_cpu_data_bus: JoypadBusSpec::POWER_ON_DATA_BUS,
            in_dmc_dma: false,
            prev_mmc3_irq: false,
            frame_completed_flag: false,
            event_log_enabled: false,
            current_step_index: 0,
            events: Vec::new(),
        }
    }

    fn record_event(&mut self, kind: TraceEventKind) {
        if self.event_log_enabled {
            self.events.push(TraceEvent {
                step: self.current_step_index,
                cpu_cycle: self.bus_cycles.raw(),
                scanline: self.ppu.scanline(),
                dot: self.ppu.dot(),
                kind,
            });
        }
    }

    fn perform_oam_dma(&mut self, page: u8) {
        self.record_event(TraceEventKind::OamDma);
        let base = CpuAddr::from_le_bytes(0, page);
        for offset in 0..CpuCycle::OAM_DMA_BYTES {
            let src_addr = base.wrapping_add(offset as u16);
            let data = self.read(src_addr);
            self.ppu.regs.write_oam_dma_byte(offset as u8, data);
        }
        let penalty = if self.bus_cycles.is_odd() {
            CpuCycle::OAM_DMA_ODD_PENALTY
        } else {
            0
        };
        let stall = CpuCycle::OAM_DMA_BASE_CYCLES.saturating_add(penalty);
        self.pending_dma_stall = self.pending_dma_stall.saturating_add(stall);
        self.advance_cpu_cycles(stall);
    }

    fn tick_single_cpu_cycle(&mut self) {
        self.bus_cycles = self.bus_cycles.saturating_add(1);

        for _ in 0..CpuCycle::PPU_DOTS_PER_CPU_CYCLE {
            let ppu_out = self.ppu.tick_dot(&mut self.cartridge);
            if ppu_out.frame_completed {
                self.frame_completed_flag = true;
            }
            if ppu_out.vblank_nmi_triggered {
                self.record_event(TraceEventKind::VblankNmi);
            }
            if ppu_out.sprite_zero_hit_edge {
                self.record_event(TraceEventKind::Sprite0Hit);
            }
        }

        let apu_out = self.apu.tick_cpu_cycle();
        if apu_out.frame_irq_edge {
            self.record_event(TraceEventKind::ApuFrameIrq);
        }
        if apu_out.dmc_irq_edge {
            self.record_event(TraceEventKind::ApuDmcIrq);
        }

        self.cartridge.tick_cpu_cycle();
        let mmc3_now = self.cartridge.mapper_id() == MapperId::MMC3 && self.cartridge.irq_pending();
        if !self.prev_mmc3_irq && mmc3_now {
            self.record_event(TraceEventKind::Mmc3Irq);
        }
        self.prev_mmc3_irq = mmc3_now;

        if !self.in_dmc_dma
            && let Some(dmc_addr) = self.apu.needs_dmc_dma_addr()
        {
            self.in_dmc_dma = true;
            let sample_byte = self.cartridge.cpu_read(dmc_addr).unwrap_or(0);
            if self.apu.feed_dmc_dma_byte(sample_byte) {
                self.record_event(TraceEventKind::ApuDmcIrq);
            }
            self.pending_dma_stall = self
                .pending_dma_stall
                .saturating_add(CpuCycle::DMC_DMA_STALL_CYCLES);
            for _ in 0..CpuCycle::DMC_DMA_STALL_CYCLES {
                self.tick_single_cpu_cycle();
            }
            self.in_dmc_dma = false;
        }
    }
}

impl CpuBus for FamicomBus {
    fn peek(&self, addr: CpuAddr) -> u8 {
        let raw = addr.raw();
        if raw <= CpuAddr::WRAM_END {
            self.wram.read(addr.wram_offset())
        } else if raw <= CpuAddr::PPU_REG_END {
            self.ppu.peek_reg(addr.ppu_reg_index())
        } else if raw == ApuTiming::REG_STATUS {
            self.apu.peek_status()
        } else if raw == CpuAddr::JOYPAD1_REG {
            self.joypads.peek_port1(self.last_cpu_data_bus)
        } else if raw == CpuAddr::JOYPAD2_FRAME_REG {
            self.joypads.peek_port2(self.last_cpu_data_bus)
        } else if raw <= CpuAddr::APU_TEST_END {
            0
        } else {
            self.cartridge.cpu_peek(addr).unwrap_or(0)
        }
    }

    fn read(&mut self, addr: CpuAddr) -> u8 {
        let raw = addr.raw();
        let val = if raw <= CpuAddr::WRAM_END {
            self.wram.read(addr.wram_offset())
        } else if raw <= CpuAddr::PPU_REG_END {
            self.ppu.read_reg(addr.ppu_reg_index(), &mut self.cartridge)
        } else if raw == ApuTiming::REG_STATUS {
            self.apu.read_status()
        } else if raw == CpuAddr::JOYPAD1_REG {
            self.joypads.read_port1(self.last_cpu_data_bus)
        } else if raw == CpuAddr::JOYPAD2_FRAME_REG {
            self.joypads.read_port2(self.last_cpu_data_bus)
        } else if raw <= CpuAddr::APU_TEST_END {
            0
        } else {
            self.cartridge.cpu_read(addr).unwrap_or(0)
        };
        self.last_cpu_data_bus = val;
        val
    }

    fn write(&mut self, addr: CpuAddr, val: u8) {
        self.last_cpu_data_bus = val;
        let raw = addr.raw();
        if raw <= CpuAddr::WRAM_END {
            self.wram.write(addr.wram_offset(), val);
        } else if raw <= CpuAddr::PPU_REG_END {
            self.ppu
                .write_reg(addr.ppu_reg_index(), val, &mut self.cartridge);
        } else if raw == CpuAddr::OAM_DMA_REG {
            self.perform_oam_dma(val);
        } else if raw == CpuAddr::JOYPAD1_REG {
            let _ = self.joypads.write_strobe(val);
        } else if raw == ApuTiming::REG_FRAME_COUNTER || raw <= CpuAddr::APU_STATUS_REG {
            self.apu.write_reg(addr, val);
        } else if raw <= CpuAddr::APU_TEST_END {
            // APU テスト領域は通常無効
        } else {
            let _ = self.cartridge.cpu_write(addr, val);
        }
    }

    fn advance_cpu_cycles(&mut self, cycles: u64) {
        for _ in 0..cycles {
            self.tick_single_cpu_cycle();
        }
    }

    fn take_dma_stall_cycles(&mut self) -> CpuCycle {
        let stall = self.pending_dma_stall;
        self.pending_dma_stall = CpuCycle::ZERO;
        stall
    }

    fn poll_nmi(&mut self) -> bool {
        self.ppu.take_nmi()
    }

    fn irq_active(&self) -> bool {
        self.apu.irq_pending() || self.cartridge.irq_pending()
    }
}

/// 端末・ファイル I/O 非依存の純粋 `#![no_std]` ファミリーコンピュータ統合コアです。
///
/// 将来の `dotrs-fc`（GUI＋Audio 版）からもそのまま駆動可能です。
pub struct FamicomCore {
    cpu: Cpu,
    bus: FamicomBus,
}

impl FamicomCore {
    /// iNES v1 / NES 2.0 バイト列からエミュレータを構築し、電源投入リセットを実行します。
    pub fn from_ines_bytes(rom_bytes: &[u8]) -> FcResult<Self> {
        let cartridge = Cartridge::from_ines_bytes(rom_bytes)?;
        let mut core = Self {
            cpu: Cpu::new(),
            bus: FamicomBus::new(cartridge),
        };
        core.cpu.power_on(&mut core.bus);
        Ok(core)
    }

    pub fn power_on(&mut self) {
        self.bus.wram.clear();
        self.bus.ppu.reset();
        self.bus.apu.reset();
        self.bus.joypads.reset();
        self.bus.bus_cycles = CpuCycle::ZERO;
        self.bus.pending_dma_stall = CpuCycle::ZERO;
        self.bus.last_cpu_data_bus = JoypadBusSpec::POWER_ON_DATA_BUS;
        self.bus.in_dmc_dma = false;
        self.bus.prev_mmc3_irq = false;
        self.bus.frame_completed_flag = false;
        self.bus.current_step_index = 0;
        self.bus.events.clear();
        self.cpu.power_on(&mut self.bus);
    }

    pub fn soft_reset(&mut self) {
        self.cpu.soft_reset(&mut self.bus);
    }

    pub fn set_pc(&mut self, addr: CpuAddr) {
        self.cpu.set_pc(addr);
    }

    pub fn set_pad1(&mut self, state: PadButtons) {
        self.bus.joypads.p1.set_buttons(state);
    }

    pub fn set_pad2(&mut self, state: PadButtons) {
        self.bus.joypads.p2.set_buttons(state);
    }

    pub fn set_record_audio(&mut self, enabled: bool) {
        self.bus.apu.set_record_samples(enabled);
    }

    pub fn set_event_log_enabled(&mut self, enabled: bool) {
        self.bus.event_log_enabled = enabled;
        if !enabled {
            self.bus.events.clear();
        }
    }

    pub fn drain_events(&mut self) -> Vec<TraceEvent> {
        core::mem::take(&mut self.bus.events)
    }

    pub fn peek_cpu(&self, addr: CpuAddr) -> u8 {
        self.bus.peek(addr)
    }

    pub fn write_cpu_for_test(&mut self, addr: CpuAddr, val: u8) {
        self.bus.write(addr, val);
    }

    pub const fn cpu(&self) -> &Cpu {
        &self.cpu
    }

    pub const fn ppu(&self) -> &Ppu {
        &self.bus.ppu
    }

    pub const fn apu(&self) -> &Apu {
        &self.bus.apu
    }

    pub fn mapper_id(&self) -> MapperId {
        self.bus.cartridge.mapper_id()
    }

    pub fn mirroring(&self) -> Mirroring {
        self.bus.cartridge.mirroring()
    }

    pub fn has_battery(&self) -> bool {
        self.bus.cartridge.header().has_battery
    }

    pub fn sram_bytes(&self) -> &[u8] {
        self.bus.cartridge.sram_slice()
    }

    pub fn load_sram(&mut self, data: &[u8]) {
        self.bus.cartridge.load_sram(data);
    }

    pub fn sram_crc32(&self) -> u32 {
        dotrs::System::IO::Hashing::Crc32::hash_to_u32(self.sram_bytes())
    }

    pub fn frame_buffer(&self) -> &FrameBuffer {
        &self.bus.ppu.frame_buffer
    }

    pub fn audio_samples(&self) -> &[i16] {
        self.bus.apu.audio_samples()
    }

    pub fn take_audio_samples(&mut self, out: &mut Vec<i16>) {
        self.bus.apu.take_audio_samples(out);
    }

    pub fn clear_audio_samples(&mut self) {
        self.bus.apu.clear_audio_samples();
    }

    /// 1 CPU 命令（＋割り込み／OAM DMA／DMC DMA 分の PPU 3 倍ドット＆APU サイクル同期）を実行します。
    pub fn step_instruction(&mut self) -> StepOutcome {
        let outcome = self.cpu.step(&mut self.bus);
        self.bus.current_step_index = self.bus.current_step_index.saturating_add(1);
        outcome
    }

    /// PPU が次の新規フレーム完成に到達するか、停止／上限到達するまで進行します。
    pub fn step_frame(&mut self) -> FrameOutcome {
        self.bus.frame_completed_flag = false;
        let start_cycles = self.cpu.cycles().raw();
        let mut elapsed_in_frame: u64 = 0;

        loop {
            if let CpuRunState::Halted { opcode, pc } = self.cpu.run_state() {
                return FrameOutcome::CpuHalted {
                    opcode,
                    pc,
                    cycles: elapsed_in_frame,
                };
            }
            if self.bus.frame_completed_flag {
                return FrameOutcome::FrameCompleted {
                    cycles: elapsed_in_frame,
                };
            }
            if elapsed_in_frame >= CycleQuota::MAX_CYCLES_PER_FRAME {
                return FrameOutcome::QuotaExceeded {
                    cycles: elapsed_in_frame,
                };
            }
            let _ = self.step_instruction();
            elapsed_in_frame = self.cpu.cycles().raw().saturating_sub(start_cycles);
        }
    }

    /// 決定論クイックステートスナップショット（`DFCS` マジック＋末尾 CRC-32）を生成します。
    pub fn save_state(&self) -> Vec<u8> {
        let mut writer = StateWriter::with_capacity(80_000);
        writer.write_bytes(&StateFormatSpec::MAGIC);
        writer.write_u32_le(StateFormatSpec::VERSION);
        writer.write_u16_le(self.bus.cartridge.mapper_id().raw());
        writer.write_u32_le(self.bus.cartridge.prg_crc32());
        writer.write_u32_le(self.bus.cartridge.chr_len());

        self.cpu.save_state(&mut writer);
        writer.write_bytes(self.bus.wram.as_slice());
        writer.write_u64_le(self.bus.bus_cycles.raw());
        writer.write_u64_le(self.bus.pending_dma_stall.raw());
        writer.write_u8(self.bus.last_cpu_data_bus);
        writer.write_bool(self.bus.in_dmc_dma);
        writer.write_bool(self.bus.prev_mmc3_irq);
        writer.write_bool(self.bus.frame_completed_flag);
        writer.write_u64_le(self.bus.current_step_index);

        self.bus.ppu.save_state(&mut writer);
        self.bus.apu.save_state(&mut writer);
        self.bus.joypads.save_state(&mut writer);
        self.bus.cartridge.save_state(&mut writer);
        writer.finish_with_crc32()
    }

    /// マジック・版数・末尾 CRC-32・ROM 一致を検証した上で非破壊復元します。
    pub fn load_state(&mut self, snapshot: &[u8]) -> FcResult<()> {
        let mut reader = StateReader::open_verified(snapshot)?;
        let magic = reader.read_exact_slice(StateFormatSpec::MAGIC_BYTES)?;
        if magic != StateFormatSpec::MAGIC.as_slice() {
            return Err(FcError::InvalidStateData);
        }
        let version = reader.read_u32_le()?;
        if version != StateFormatSpec::VERSION {
            return Err(FcError::InvalidStateData);
        }
        let mapper_raw = reader.read_u16_le()?;
        let prg_crc = reader.read_u32_le()?;
        let chr_len = reader.read_u32_le()?;
        if mapper_raw != self.bus.cartridge.mapper_id().raw()
            || prg_crc != self.bus.cartridge.prg_crc32()
            || chr_len != self.bus.cartridge.chr_len()
        {
            return Err(FcError::InvalidStateData);
        }

        let mut next_cpu = Cpu::new();
        next_cpu.load_state(&mut reader)?;

        let wram_bytes = reader.read_exact_slice(self.bus.wram.len())?;
        let mut next_wram = FixedRam::new(self.bus.wram.len());
        next_wram.copy_from_exact(wram_bytes)?;

        let bus_cycles = CpuCycle::new(reader.read_u64_le()?);
        let pending_dma_stall = CpuCycle::new(reader.read_u64_le()?);
        let last_cpu_data_bus = reader.read_u8()?;
        let in_dmc_dma = reader.read_bool()?;
        let prev_mmc3_irq = reader.read_bool()?;
        let frame_completed_flag = reader.read_bool()?;
        let current_step_index = reader.read_u64_le()?;

        let mut next_ppu = Ppu::new();
        next_ppu.load_state(&mut reader)?;

        let mut next_apu = Apu::new();
        next_apu.load_state(&mut reader)?;

        let mut next_joypads = JoypadPair::new();
        next_joypads.load_state(&mut reader)?;

        let mut cart_reader = reader;
        self.bus.cartridge.load_state(&mut cart_reader)?;
        cart_reader.ensure_eof()?;

        self.cpu = next_cpu;
        self.bus.wram = next_wram;
        self.bus.bus_cycles = bus_cycles;
        self.bus.pending_dma_stall = pending_dma_stall;
        self.bus.last_cpu_data_bus = last_cpu_data_bus;
        self.bus.in_dmc_dma = in_dmc_dma;
        self.bus.prev_mmc3_irq = prev_mmc3_irq;
        self.bus.frame_completed_flag = frame_completed_flag;
        self.bus.current_step_index = current_step_index;
        self.bus.ppu = next_ppu;
        self.bus.apu = next_apu;
        self.bus.joypads = next_joypads;
        self.bus.events.clear();
        Ok(())
    }
}
