use alloc::boxed::Box;
use alloc::rc::Rc;
use alloc::vec::Vec;
use core::cell::RefCell;
use dotrs::System::IO::Hashing::Crc32;
use dotrs_fc_core::{
    Cartridge, Cpu, CpuAddr, FixedRam, InesHeader, Mapper, MapperId, Mirroring, ParsedInesImage,
    PeripheralBus, PpuAddr, RomBank, StepOutcome, SystemBus,
};
use dotrs_fc_step1::{Ppu, PpuRegIndex, PpuTiming};

use crate::joypad::{InputScript, JoypadPair};
use crate::mappers::{create_step2_mapper, extract_submapper};
use crate::sprite::SpriteEngine;
use crate::step2_domain::{
    JoypadBusSpec, OamDmaSpec, OamEntry, SpriteAttr, SpriteTimingSpec, Step2Error, Step2Event,
    Step2Quota, Step2Result,
};

struct MapperWriteRecord {
    addr: CpuAddr,
    val: u8,
}

struct SharedMapperInner {
    mapper: Box<dyn Mapper>,
    pending_writes: Vec<MapperWriteRecord>,
    log_writes: bool,
}

/// Panic-Free（`try_borrow` / `try_borrow_mut` のみ）で CPU/PPU 間にマッパーを共有するラッパです。
#[derive(Clone)]
pub struct SharedStep2Mapper {
    inner: Rc<RefCell<SharedMapperInner>>,
}

impl SharedStep2Mapper {
    pub fn new(mapper: Box<dyn Mapper>) -> Self {
        Self {
            inner: Rc::new(RefCell::new(SharedMapperInner {
                mapper,
                pending_writes: Vec::new(),
                log_writes: false,
            })),
        }
    }

    pub fn with_mut<R>(&self, f: impl FnOnce(&mut dyn Mapper) -> R) -> Option<R> {
        let mut guard = self.inner.try_borrow_mut().ok()?;
        Some(f(guard.mapper.as_mut()))
    }

    pub fn with_ref<R>(&self, f: impl FnOnce(&dyn Mapper) -> R) -> Option<R> {
        let guard = self.inner.try_borrow().ok()?;
        Some(f(guard.mapper.as_ref()))
    }

    fn set_log_writes(&self, enabled: bool) {
        if let Ok(mut guard) = self.inner.try_borrow_mut() {
            guard.log_writes = enabled;
            if !enabled {
                guard.pending_writes.clear();
            }
        }
    }

    fn drain_writes(&self) -> Vec<MapperWriteRecord> {
        if let Ok(mut guard) = self.inner.try_borrow_mut() {
            core::mem::take(&mut guard.pending_writes)
        } else {
            Vec::new()
        }
    }
}

impl Mapper for SharedStep2Mapper {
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
        let Ok(mut guard) = self.inner.try_borrow_mut() else {
            return false;
        };
        let changed = guard.mapper.cpu_write(addr, val);
        if changed && guard.log_writes && addr.raw() >= CpuAddr::PRG_ROM_START {
            guard.pending_writes.push(MapperWriteRecord { addr, val });
        }
        changed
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

/// Step 2 周辺機器バス実装（RP2C02 PPU + スプライト評価 + Joypad + イベントログ）です。
pub struct Step2Peripherals {
    pub ppu: Ppu,
    pub sprites: SpriteEngine,
    pub joypads: JoypadPair,
    script_p1: InputScript,
    script_p2: InputScript,
    shared_mapper: SharedStep2Mapper,
    apu_io_regs: FixedRam,
    last_cpu_data_bus: u8,
    irq_line: bool,
    cpu_cycle_cursor: u64,
    sprite_zero_hits: u64,
    sprite_overflows: u64,
    oam_dma_count: u64,
    event_log_enabled: bool,
    events: Vec<Step2Event>,
}

impl Step2Peripherals {
    pub fn new(shared_mapper: SharedStep2Mapper) -> Self {
        Self {
            ppu: Ppu::new(),
            sprites: SpriteEngine::new(),
            joypads: JoypadPair::new(),
            script_p1: InputScript::empty(),
            script_p2: InputScript::empty(),
            shared_mapper,
            apu_io_regs: FixedRam::new(CpuAddr::APU_IO_BYTES),
            last_cpu_data_bus: JoypadBusSpec::POWER_ON_DATA_BUS,
            irq_line: false,
            cpu_cycle_cursor: 0,
            sprite_zero_hits: 0,
            sprite_overflows: 0,
            oam_dma_count: 0,
            event_log_enabled: false,
            events: Vec::new(),
        }
    }

    pub fn reset(&mut self) {
        self.ppu.reset();
        self.sprites.reset();
        self.joypads.reset();
        self.apu_io_regs.clear();
        self.last_cpu_data_bus = JoypadBusSpec::POWER_ON_DATA_BUS;
        self.irq_line = false;
        self.cpu_cycle_cursor = 0;
        self.sprite_zero_hits = 0;
        self.sprite_overflows = 0;
        self.oam_dma_count = 0;
        self.events.clear();
    }

    pub const fn last_cpu_data_bus(&self) -> u8 {
        self.last_cpu_data_bus
    }

    pub const fn sprite_zero_hits(&self) -> u64 {
        self.sprite_zero_hits
    }

    pub const fn sprite_overflows(&self) -> u64 {
        self.sprite_overflows
    }

    pub const fn oam_dma_count(&self) -> u64 {
        self.oam_dma_count
    }

    pub fn set_scripts(&mut self, p1: InputScript, p2: InputScript) {
        self.script_p1 = p1;
        self.script_p2 = p2;
        self.apply_frame_inputs(self.ppu.frame_count());
    }

    pub fn set_event_log_enabled(&mut self, enabled: bool) {
        self.event_log_enabled = enabled;
        self.shared_mapper.set_log_writes(enabled);
        if !enabled {
            self.events.clear();
        }
    }

    pub fn drain_events(&mut self) -> Vec<Step2Event> {
        self.flush_mapper_writes();
        core::mem::take(&mut self.events)
    }

    fn apply_frame_inputs(&mut self, frame: u64) {
        self.joypads
            .p1
            .set_buttons(self.script_p1.buttons_for_frame(frame));
        self.joypads
            .p2
            .set_buttons(self.script_p2.buttons_for_frame(frame));
    }

    fn flush_mapper_writes(&mut self) {
        if !self.event_log_enabled {
            return;
        }
        let writes = self.shared_mapper.drain_writes();
        let frame = self.ppu.frame_count();
        let scanline = self.ppu.scanline();
        let dot = self.ppu.dot();
        let cpu_cycle = self.cpu_cycle_cursor;
        for rec in writes {
            self.events.push(Step2Event::MapperWrite {
                frame,
                scanline,
                dot,
                cpu_cycle,
                addr: rec.addr,
                val: rec.val,
            });
        }
    }

    fn is_oam_clear_window(&self) -> bool {
        let sl = self.ppu.scanline();
        let dot = self.ppu.dot();
        self.ppu.regs.mask.rendering_enabled()
            && (sl <= SpriteTimingSpec::VISIBLE_SCANLINE_END
                || sl == SpriteTimingSpec::PRE_RENDER_SCANLINE)
            && dot >= SpriteTimingSpec::OAM_CLEAR_START_DOT
            && dot <= SpriteTimingSpec::OAM_CLEAR_END_DOT
    }

    fn record_event(&mut self, event: Step2Event) {
        if self.event_log_enabled {
            self.events.push(event);
        }
    }

    fn mask_oam_value(oam_offset: u8, val: u8) -> u8 {
        if (oam_offset as usize & OamEntry::ATTR_OFFSET_MASK) == OamEntry::ATTR_BYTE_OFFSET {
            val & SpriteAttr::IMPLEMENTED_BITS_MASK
        } else {
            val
        }
    }

    fn tick_single_dot(&mut self) {
        let sl = self.ppu.scanline();
        let dot = self.ppu.dot();
        let frame = self.ppu.frame_count();

        if sl == 0 && dot == 0 {
            self.apply_frame_inputs(frame);
        }

        let is_visible_px = sl <= SpriteTimingSpec::VISIBLE_SCANLINE_END
            && dot >= SpriteTimingSpec::OAM_CLEAR_START_DOT
            && dot <= SpriteTimingSpec::EVAL_END_DOT;
        let bg_color = if is_visible_px {
            let px = dot.saturating_sub(1) as usize;
            self.ppu.sample_bg_pixel(px).1
        } else {
            0
        };

        let ctrl = self.ppu.regs.ctrl;
        let mask = self.ppu.regs.mask;
        let prev_status = self.ppu.regs.status.raw();

        let ppu = &mut self.ppu;
        let sprites = &mut self.sprites;
        let spr_events = self
            .shared_mapper
            .with_mut(|mapper| {
                let _ = ppu.tick_dot(mapper);
                sprites.process_dot(sl, dot, ctrl, mask, ppu.regs.oam_slice(), bg_color, mapper)
            })
            .unwrap_or_default();

        if sl == PpuTiming::VBLANK_SCANLINE_START && dot == PpuTiming::EVENT_DOT {
            self.record_event(Step2Event::Vblank {
                frame,
                scanline: sl,
                dot,
                cpu_cycle: self.cpu_cycle_cursor,
            });
        }

        if spr_events.reset_oam_addr {
            self.ppu.regs.oam_addr = 0;
        }

        if spr_events.sprite_overflow {
            let was_set = (prev_status & dotrs_fc_step1::PpuStatus::SPRITE_OVERFLOW) != 0;
            self.ppu.regs.status.set_sprite_overflow(true);
            if !was_set {
                self.sprite_overflows = self.sprite_overflows.saturating_add(1);
                self.record_event(Step2Event::SpriteOverflow {
                    frame,
                    scanline: sl,
                    dot,
                    cpu_cycle: self.cpu_cycle_cursor,
                });
            }
        }

        if spr_events.sprite_zero_hit {
            let was_set = (prev_status & dotrs_fc_step1::PpuStatus::SPRITE_ZERO_HIT) != 0;
            self.ppu.regs.status.set_sprite_zero_hit(true);
            if !was_set {
                self.sprite_zero_hits = self.sprite_zero_hits.saturating_add(1);
                self.record_event(Step2Event::Sprite0Hit {
                    frame,
                    scanline: sl,
                    dot,
                    cpu_cycle: self.cpu_cycle_cursor,
                    x: dot.saturating_sub(1),
                });
            }
        }

        if let Some(pal_offset) = spr_events.sprite_palette_offset {
            let raw_color = self.ppu.vram.read_palette_offset(pal_offset);
            let px = dot.saturating_sub(1) as usize;
            let py = sl as usize;
            self.ppu
                .frame_buffer
                .set_pixel(px, py, raw_color & mask.color_mask());
        }
    }
}

impl PeripheralBus for Step2Peripherals {
    fn ppu_peek(&self, reg_index: u8) -> u8 {
        if (reg_index & PpuRegIndex::MASK_3BIT) == PpuRegIndex::OAM_DATA
            && self.is_oam_clear_window()
        {
            return SpriteTimingSpec::OAM_CLEAR_VALUE;
        }
        self.ppu.peek_reg(reg_index)
    }

    fn ppu_read(&mut self, reg_index: u8) -> u8 {
        let masked = reg_index & PpuRegIndex::MASK_3BIT;
        if masked == PpuRegIndex::OAM_DATA && self.is_oam_clear_window() {
            self.ppu.regs.io_latch = SpriteTimingSpec::OAM_CLEAR_VALUE;
            return SpriteTimingSpec::OAM_CLEAR_VALUE;
        }
        let ppu = &mut self.ppu;
        self.shared_mapper
            .with_mut(|mapper| ppu.read_reg(masked, mapper))
            .unwrap_or(0)
    }

    fn ppu_write(&mut self, reg_index: u8, val: u8) {
        let masked = reg_index & PpuRegIndex::MASK_3BIT;
        let eff_val = if masked == PpuRegIndex::OAM_DATA {
            Self::mask_oam_value(self.ppu.regs.oam_addr, val)
        } else {
            val
        };
        let ppu = &mut self.ppu;
        let _ = self
            .shared_mapper
            .with_mut(|mapper| ppu.write_reg(masked, eff_val, mapper));
    }

    fn apu_io_peek(&self, addr: CpuAddr) -> u8 {
        match addr.raw() {
            JoypadBusSpec::PORT1_ADDR => self.joypads.peek_port1(self.last_cpu_data_bus),
            JoypadBusSpec::PORT2_ADDR => self.joypads.peek_port2(self.last_cpu_data_bus),
            _ => self.apu_io_regs.read(addr.apu_io_offset()),
        }
    }

    fn apu_io_read(&mut self, addr: CpuAddr) -> u8 {
        match addr.raw() {
            JoypadBusSpec::PORT1_ADDR => self.joypads.read_port1(self.last_cpu_data_bus),
            JoypadBusSpec::PORT2_ADDR => self.joypads.read_port2(self.last_cpu_data_bus),
            _ => self.apu_io_regs.read(addr.apu_io_offset()),
        }
    }

    fn apu_io_write(&mut self, addr: CpuAddr, val: u8) {
        if addr.raw() == JoypadBusSpec::PORT1_ADDR {
            if let Some((p1, p2)) = self.joypads.write_strobe(val) {
                self.record_event(Step2Event::JoypadLatch {
                    frame: self.ppu.frame_count(),
                    scanline: self.ppu.scanline(),
                    dot: self.ppu.dot(),
                    cpu_cycle: self.cpu_cycle_cursor,
                    p1,
                    p2,
                });
            }
        } else {
            self.apu_io_regs.write(addr.apu_io_offset(), val);
        }
    }

    fn write_oam_dma_byte(&mut self, offset: u8, val: u8) {
        let dst = self.ppu.regs.oam_addr.wrapping_add(offset);
        let masked = Self::mask_oam_value(dst, val);
        self.ppu.regs.write_oam_dma_byte(offset, masked);
    }

    fn on_cpu_bus_sample(&mut self, val: u8) {
        self.last_cpu_data_bus = val;
    }

    fn on_oam_dma(&mut self, page: u8, stall_cycles: u64) {
        self.oam_dma_count = self.oam_dma_count.saturating_add(1);
        let frame = self.ppu.frame_count();
        let scanline = self.ppu.scanline();
        let dot = self.ppu.dot();
        let start_oam_addr = self.ppu.regs.oam_addr;
        self.record_event(Step2Event::OamDma {
            frame,
            scanline,
            dot,
            cpu_cycle: self.cpu_cycle_cursor,
            page,
            start_oam_addr,
            stall_cycles,
        });
    }

    fn on_cpu_cycles(&mut self, cycles: u8) {
        self.flush_mapper_writes();
        for _ in 0..cycles {
            self.cpu_cycle_cursor = self.cpu_cycle_cursor.saturating_add(1);
            for _ in 0..OamDmaSpec::PPU_DOTS_PER_CPU_CYCLE {
                self.tick_single_dot();
            }
        }
    }

    fn take_nmi(&mut self) -> bool {
        self.ppu.take_nmi()
    }

    fn irq_level(&self) -> bool {
        self.irq_line
    }
}

/// CPU・64KB バス・RP2C02 PPU・SpriteEngine・JoypadPair・マルチマッパーを統合する実行機です。
pub struct Step2Machine {
    cpu: Cpu,
    bus: SystemBus<Step2Peripherals>,
    shared_mapper: SharedStep2Mapper,
}

impl Step2Machine {
    /// iNES v1 / NES 2.0 バイト列から統合マシンを構築し、電源投入リセットを実行します。
    pub fn from_ines_bytes(bytes: &[u8]) -> Step2Result<Self> {
        let parsed = ParsedInesImage::parse(bytes)?;
        let submapper = extract_submapper(bytes);
        let mapper = create_step2_mapper(&parsed, submapper)?;
        let prg_crc32 = RomBank::from_slice(parsed.prg_rom).crc32();
        let trainer = parsed.trainer.map(|slice| slice.to_vec());
        Ok(Self::from_custom_mapper(
            parsed.header,
            prg_crc32,
            trainer,
            mapper,
        ))
    }

    pub fn from_custom_mapper(
        header: InesHeader,
        prg_crc32: u32,
        trainer: Option<Vec<u8>>,
        mapper: Box<dyn Mapper>,
    ) -> Self {
        let shared = SharedStep2Mapper::new(mapper);
        let cart =
            Cartridge::from_custom_mapper(header, prg_crc32, trainer, Box::new(shared.clone()));
        let peripherals = Step2Peripherals::new(shared.clone());
        let mut bus = SystemBus::new(cart, peripherals);
        let mut cpu = Cpu::new();
        cpu.power_on(&mut bus);
        Self {
            cpu,
            bus,
            shared_mapper: shared,
        }
    }

    pub fn set_input_scripts(&mut self, p1: InputScript, p2: InputScript) {
        self.bus.peripherals_mut().set_scripts(p1, p2);
    }

    pub fn set_event_log_enabled(&mut self, enabled: bool) {
        self.bus.peripherals_mut().set_event_log_enabled(enabled);
    }

    pub fn drain_events(&mut self) -> Vec<Step2Event> {
        self.bus.peripherals_mut().drain_events()
    }

    pub fn cpu(&self) -> &Cpu {
        &self.cpu
    }

    pub fn bus(&self) -> &SystemBus<Step2Peripherals> {
        &self.bus
    }

    pub fn bus_mut(&mut self) -> &mut SystemBus<Step2Peripherals> {
        &mut self.bus
    }

    pub fn ppu(&self) -> &Ppu {
        &self.bus.peripherals().ppu
    }

    pub fn ppu_mut(&mut self) -> &mut Ppu {
        &mut self.bus.peripherals_mut().ppu
    }

    pub fn mapper_id(&self) -> MapperId {
        self.shared_mapper
            .with_ref(|m| m.mapper_id())
            .unwrap_or(MapperId::NROM)
    }

    pub fn mirroring(&self) -> Mirroring {
        self.shared_mapper
            .with_ref(|m| m.mirroring())
            .unwrap_or(Mirroring::Horizontal)
    }

    pub fn step_instruction(&mut self) -> StepOutcome {
        let outcome = self.cpu.step(&mut self.bus);
        if matches!(outcome, StepOutcome::Nmi { .. }) {
            let pc = self.cpu.registers().pc;
            let periph = self.bus.peripherals_mut();
            let ev = Step2Event::Nmi {
                frame: periph.ppu.frame_count(),
                scanline: periph.ppu.scanline(),
                dot: periph.ppu.dot(),
                cpu_cycle: periph.cpu_cycle_cursor,
                pc,
            };
            periph.record_event(ev);
        }
        outcome
    }

    /// 指定フレーム数完了するまで（または CPU 停止まで）同期実行します。
    pub fn run_frames(&mut self, frames: u32) -> Step2Result<u32> {
        let start_frame = self.ppu().frame_count();
        let target_frame = start_frame.saturating_add(frames as u64);
        let mut last_frame = start_frame;
        let mut steps_in_frame: u64 = 0;

        while self.ppu().frame_count() < target_frame {
            if self.cpu.is_halted() {
                break;
            }
            if steps_in_frame >= Step2Quota::MAX_CPU_STEPS_PER_FRAME {
                return Err(Step2Error::QuotaExceeded);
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

    pub fn frame_crc32(&self) -> u32 {
        self.ppu().frame_buffer.rgb_crc32()
    }

    pub fn oam_crc32(&self) -> u32 {
        Crc32::hash_to_u32(self.ppu().regs.oam_slice())
    }

    /// Primary OAM 全 64 エントリをドメイン値オブジェクトとして返します。
    pub fn oam_entries(&self) -> [OamEntry; OamEntry::PRIMARY_COUNT] {
        let mut entries = [OamEntry::EMPTY; OamEntry::PRIMARY_COUNT];
        let oam = self.ppu().regs.oam_slice();
        for (i, slot) in entries.iter_mut().enumerate() {
            let base = i.saturating_mul(OamEntry::ENTRY_BYTES);
            let y = oam.get(base).copied().unwrap_or(0);
            let tile = oam.get(base.saturating_add(1)).copied().unwrap_or(0);
            let attr = oam
                .get(base.saturating_add(OamEntry::ATTR_BYTE_OFFSET))
                .copied()
                .unwrap_or(0);
            let x = oam.get(base.saturating_add(3)).copied().unwrap_or(0);
            *slot = OamEntry::from_bytes(y, tile, attr, x);
        }
        entries
    }
}
