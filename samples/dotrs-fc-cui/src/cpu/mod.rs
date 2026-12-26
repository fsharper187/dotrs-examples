pub use opcode::{AddrMode, Mnemonic, OpcodeInfo, decode_opcode};

pub mod alu;
pub mod opcode;

use crate::domain::{
    CpuAddr, CpuCycle, CpuRunState, FcError, FcResult, Registers, StackPointer, StateFormatSpec,
    StatusFlags,
};
use crate::memory::{StateReader, StateWriter};

/// CPU コアが直接駆動する 64KB バスインターフェースです。
pub trait CpuBus {
    fn peek(&self, addr: CpuAddr) -> u8;
    fn read(&mut self, addr: CpuAddr) -> u8;
    fn write(&mut self, addr: CpuAddr, val: u8);
    fn advance_cpu_cycles(&mut self, cycles: u64);
    fn take_dma_stall_cycles(&mut self) -> CpuCycle;
    fn poll_nmi(&mut self) -> bool;
    fn irq_active(&self) -> bool;

    fn peek_u16(&self, addr: CpuAddr) -> u16 {
        let lo = self.peek(addr);
        let hi = self.peek(addr.wrapping_add(1));
        CpuAddr::from_le_bytes(lo, hi).raw()
    }

    fn read_u16(&mut self, addr: CpuAddr) -> u16 {
        let lo = self.read(addr);
        let hi = self.read(addr.wrapping_add(1));
        CpuAddr::from_le_bytes(lo, hi).raw()
    }

    fn peek_addr(&self, addr: CpuAddr) -> CpuAddr {
        CpuAddr::new(self.peek_u16(addr))
    }

    fn read_addr(&mut self, addr: CpuAddr) -> CpuAddr {
        CpuAddr::new(self.read_u16(addr))
    }
}

/// 1 ステップ実行時の種別情報です。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StepOutcome {
    Instruction { opcode: u8, cycles: u64 },
    Nmi { cycles: u64 },
    Irq { cycles: u64 },
    AlreadyHalted { opcode: u8, pc: CpuAddr },
}

#[derive(Clone, Copy)]
struct ResolvedOperand {
    base: CpuAddr,
    eff: CpuAddr,
    page_crossed: bool,
}

/// Ricoh 2A03（非 BCD 6502）CPU 実行エンジンです。
#[derive(Clone, Copy, Debug)]
pub struct Cpu {
    regs: Registers,
    cycles: CpuCycle,
    run_state: CpuRunState,
}

impl Cpu {
    pub const fn new() -> Self {
        Self {
            regs: Registers::power_on(CpuAddr::ZERO),
            cycles: CpuCycle::ZERO,
            run_state: CpuRunState::Running,
        }
    }

    pub const fn registers(&self) -> Registers {
        self.regs
    }

    pub const fn cycles(&self) -> CpuCycle {
        self.cycles
    }

    pub const fn run_state(&self) -> CpuRunState {
        self.run_state
    }

    pub const fn is_halted(&self) -> bool {
        matches!(self.run_state, CpuRunState::Halted { .. })
    }

    pub fn set_pc(&mut self, pc: CpuAddr) {
        self.regs.pc = pc;
    }

    pub fn save_state(&self, writer: &mut StateWriter) {
        writer.write_u8(self.regs.a);
        writer.write_u8(self.regs.x);
        writer.write_u8(self.regs.y);
        writer.write_u8(self.regs.sp);
        writer.write_u16_le(self.regs.pc.raw());
        writer.write_u8(self.regs.p.raw());
        writer.write_u64_le(self.cycles.raw());
        match self.run_state {
            CpuRunState::Running => writer.write_u8(StateFormatSpec::RUN_STATE_RUNNING),
            CpuRunState::Halted { opcode, pc } => {
                writer.write_u8(StateFormatSpec::RUN_STATE_HALTED);
                writer.write_u8(opcode);
                writer.write_u16_le(pc.raw());
            }
        }
    }

    pub fn load_state(&mut self, reader: &mut StateReader<'_>) -> FcResult<()> {
        let a = reader.read_u8()?;
        let x = reader.read_u8()?;
        let y = reader.read_u8()?;
        let sp = reader.read_u8()?;
        let pc = CpuAddr::new(reader.read_u16_le()?);
        let p = StatusFlags::new(reader.read_u8()?);
        let cycles = CpuCycle::new(reader.read_u64_le()?);
        let run_state = match reader.read_u8()? {
            StateFormatSpec::RUN_STATE_RUNNING => CpuRunState::Running,
            StateFormatSpec::RUN_STATE_HALTED => {
                let opcode = reader.read_u8()?;
                let halt_pc = CpuAddr::new(reader.read_u16_le()?);
                CpuRunState::Halted {
                    opcode,
                    pc: halt_pc,
                }
            }
            _ => return Err(FcError::InvalidStateData),
        };
        self.regs = Registers { a, x, y, sp, pc, p };
        self.cycles = cycles;
        self.run_state = run_state;
        Ok(())
    }

    /// 電源投入リセットを行い、`RESET` ベクタ読み込みと初期 7 サイクルをバスへ同期します。
    pub fn power_on<B: CpuBus>(&mut self, bus: &mut B) {
        let reset_pc = bus.read_addr(CpuAddr::RESET_VECTOR);
        self.regs = Registers::power_on(reset_pc);
        self.cycles = CpuCycle::new(CpuCycle::RESET_CYCLES);
        self.run_state = CpuRunState::Running;
        let _ = bus.take_dma_stall_cycles();
        bus.advance_cpu_cycles(CpuCycle::RESET_CYCLES);
    }

    /// ソフトリセットを行い、A/X/Y を保持したまま `SP -= 3`・`I = 1`・`RESET` ベクタへ遷移します。
    pub fn soft_reset<B: CpuBus>(&mut self, bus: &mut B) {
        let reset_pc = bus.read_addr(CpuAddr::RESET_VECTOR);
        self.regs.sp = self
            .regs
            .sp
            .wrapping_sub(StackPointer::SOFT_RESET_DECREMENT);
        self.regs.p.set_interrupt_disable(true);
        self.regs.pc = reset_pc;
        self.run_state = CpuRunState::Running;
        self.cycles = self.cycles.saturating_add(CpuCycle::RESET_CYCLES);
        bus.advance_cpu_cycles(CpuCycle::RESET_CYCLES);
    }

    fn push_byte<B: CpuBus>(&mut self, bus: &mut B, val: u8) {
        let addr = CpuAddr::stack(self.regs.sp);
        bus.write(addr, val);
        self.regs.sp = self.regs.sp.wrapping_sub(1);
    }

    fn pop_byte<B: CpuBus>(&mut self, bus: &mut B) -> u8 {
        self.regs.sp = self.regs.sp.wrapping_add(1);
        let addr = CpuAddr::stack(self.regs.sp);
        bus.read(addr)
    }

    fn push_u16<B: CpuBus>(&mut self, bus: &mut B, val: u16) {
        self.push_byte(bus, (val >> CpuAddr::BYTE_SHIFT) as u8);
        self.push_byte(bus, (val & CpuAddr::OFFSET_MASK) as u8);
    }

    fn pop_u16<B: CpuBus>(&mut self, bus: &mut B) -> u16 {
        let lo = self.pop_byte(bus);
        let hi = self.pop_byte(bus);
        CpuAddr::from_le_bytes(lo, hi).raw()
    }

    fn fetch_u8<B: CpuBus>(&mut self, bus: &mut B) -> u8 {
        let val = bus.read(self.regs.pc);
        self.regs.pc = self.regs.pc.wrapping_add(1);
        val
    }

    fn fetch_u16<B: CpuBus>(&mut self, bus: &mut B) -> u16 {
        let lo = self.fetch_u8(bus);
        let hi = self.fetch_u8(bus);
        CpuAddr::from_le_bytes(lo, hi).raw()
    }

    fn resolve_operand<B: CpuBus>(&mut self, bus: &mut B, mode: AddrMode) -> ResolvedOperand {
        match mode {
            AddrMode::Imp | AddrMode::Acc => ResolvedOperand {
                base: CpuAddr::ZERO,
                eff: CpuAddr::ZERO,
                page_crossed: false,
            },
            AddrMode::Imm | AddrMode::Rel => {
                let eff = self.regs.pc;
                self.regs.pc = self.regs.pc.wrapping_add(1);
                ResolvedOperand {
                    base: eff,
                    eff,
                    page_crossed: false,
                }
            }
            AddrMode::Zp => {
                let eff = CpuAddr::zero_page(self.fetch_u8(bus));
                ResolvedOperand {
                    base: eff,
                    eff,
                    page_crossed: false,
                }
            }
            AddrMode::ZpX => {
                let zp = self.fetch_u8(bus);
                let eff = CpuAddr::zero_page(zp.wrapping_add(self.regs.x));
                ResolvedOperand {
                    base: eff,
                    eff,
                    page_crossed: false,
                }
            }
            AddrMode::ZpY => {
                let zp = self.fetch_u8(bus);
                let eff = CpuAddr::zero_page(zp.wrapping_add(self.regs.y));
                ResolvedOperand {
                    base: eff,
                    eff,
                    page_crossed: false,
                }
            }
            AddrMode::Abs => {
                let eff = CpuAddr::new(self.fetch_u16(bus));
                ResolvedOperand {
                    base: eff,
                    eff,
                    page_crossed: false,
                }
            }
            AddrMode::AbsX => {
                let base = CpuAddr::new(self.fetch_u16(bus));
                let eff = base.wrapping_add(self.regs.x as u16);
                ResolvedOperand {
                    base,
                    eff,
                    page_crossed: base.page_crossed(eff),
                }
            }
            AddrMode::AbsY => {
                let base = CpuAddr::new(self.fetch_u16(bus));
                let eff = base.wrapping_add(self.regs.y as u16);
                ResolvedOperand {
                    base,
                    eff,
                    page_crossed: base.page_crossed(eff),
                }
            }
            AddrMode::Ind => {
                let ptr = CpuAddr::new(self.fetch_u16(bus));
                let lo = bus.read(ptr);
                let hi = bus.read(ptr.same_page_next());
                let eff = CpuAddr::from_le_bytes(lo, hi);
                ResolvedOperand {
                    base: ptr,
                    eff,
                    page_crossed: false,
                }
            }
            AddrMode::IndX => {
                let ptr = self.fetch_u8(bus).wrapping_add(self.regs.x);
                let lo = bus.read(CpuAddr::zero_page(ptr));
                let hi = bus.read(CpuAddr::zero_page(ptr.wrapping_add(1)));
                let eff = CpuAddr::from_le_bytes(lo, hi);
                ResolvedOperand {
                    base: eff,
                    eff,
                    page_crossed: false,
                }
            }
            AddrMode::IndY => {
                let zp = self.fetch_u8(bus);
                let lo = bus.read(CpuAddr::zero_page(zp));
                let hi = bus.read(CpuAddr::zero_page(zp.wrapping_add(1)));
                let base = CpuAddr::from_le_bytes(lo, hi);
                let eff = base.wrapping_add(self.regs.y as u16);
                ResolvedOperand {
                    base,
                    eff,
                    page_crossed: base.page_crossed(eff),
                }
            }
        }
    }

    fn service_hardware_interrupt<B: CpuBus>(&mut self, bus: &mut B, vector: CpuAddr) -> u64 {
        let return_pc = self.regs.pc.raw();
        self.push_u16(bus, return_pc);
        self.push_byte(bus, self.regs.p.pushed_without_break());
        self.regs.p.set_interrupt_disable(true);
        self.regs.pc = bus.read_addr(vector);
        let stall = bus.take_dma_stall_cycles().raw();
        let inst_cycles = CpuCycle::INTERRUPT_CYCLES;
        bus.advance_cpu_cycles(inst_cycles);
        let total = inst_cycles.saturating_add(stall);
        self.cycles = self.cycles.saturating_add(total);
        total
    }

    fn exec_branch(&mut self, offset_raw: u8, cond: bool) -> u64 {
        if !cond {
            return 0;
        }
        let next_pc = self.regs.pc;
        let target = next_pc.wrapping_add_signed((offset_raw as i8) as i16);
        self.regs.pc = target;
        if next_pc.page_crossed(target) {
            CpuCycle::BRANCH_TAKEN_PENALTY.saturating_add(CpuCycle::PAGE_CROSS_PENALTY)
        } else {
            CpuCycle::BRANCH_TAKEN_PENALTY
        }
    }

    /// 割り込み優先順位（NMI → IRQ）と 1 命令を実行して消費サイクルを返します。
    pub fn step<B: CpuBus>(&mut self, bus: &mut B) -> StepOutcome {
        if let CpuRunState::Halted { opcode, pc } = self.run_state {
            return StepOutcome::AlreadyHalted { opcode, pc };
        }

        if bus.poll_nmi() {
            let cycles = self.service_hardware_interrupt(bus, CpuAddr::NMI_VECTOR);
            return StepOutcome::Nmi { cycles };
        }

        if bus.irq_active() && !self.regs.p.interrupt_disable() {
            let cycles = self.service_hardware_interrupt(bus, CpuAddr::IRQ_VECTOR);
            return StepOutcome::Irq { cycles };
        }

        let op_pc = self.regs.pc;
        let opcode = self.fetch_u8(bus);
        let info = decode_opcode(opcode);

        if info.mnemonic == Mnemonic::Jam {
            self.regs.pc = op_pc;
            self.run_state = CpuRunState::Halted { opcode, pc: op_pc };
            let inst_cycles = CpuCycle::JAM_CYCLES;
            bus.advance_cpu_cycles(inst_cycles);
            self.cycles = self.cycles.saturating_add(inst_cycles);
            return StepOutcome::Instruction {
                opcode,
                cycles: inst_cycles,
            };
        }

        let opnd = self.resolve_operand(bus, info.mode);
        let mut extra_cycles = if info.page_cross_cycle && opnd.page_crossed {
            CpuCycle::PAGE_CROSS_PENALTY
        } else {
            0
        };

        let mut pre_advanced: u64 = 0;
        self.execute_mnemonic(
            bus,
            info.mnemonic,
            info.mode,
            opnd,
            &mut extra_cycles,
            &mut pre_advanced,
        );

        let stall = bus.take_dma_stall_cycles().raw();
        let inst_cycles = (info.base_cycles as u64).saturating_add(extra_cycles);
        let remaining = inst_cycles.saturating_sub(pre_advanced);
        bus.advance_cpu_cycles(remaining);
        let total = inst_cycles.saturating_add(stall);
        self.cycles = self.cycles.saturating_add(total);

        StepOutcome::Instruction {
            opcode,
            cycles: total,
        }
    }

    fn rmw_write<B: CpuBus>(
        bus: &mut B,
        eff: CpuAddr,
        old_val: u8,
        new_val: u8,
        pre_advanced: &mut u64,
    ) {
        bus.write(eff, old_val);
        bus.advance_cpu_cycles(1);
        *pre_advanced = pre_advanced.saturating_add(1);
        bus.write(eff, new_val);
    }

    fn execute_mnemonic<B: CpuBus>(
        &mut self,
        bus: &mut B,
        mnemonic: Mnemonic,
        mode: AddrMode,
        opnd: ResolvedOperand,
        extra_cycles: &mut u64,
        pre_advanced: &mut u64,
    ) {
        use Mnemonic::*;
        let eff = opnd.eff;
        match mnemonic {
            Adc => {
                let v = bus.read(eff);
                alu::adc(&mut self.regs, v);
            }
            And => {
                let v = bus.read(eff);
                alu::and(&mut self.regs, v);
            }
            Asl => {
                if mode == AddrMode::Acc {
                    let a = self.regs.a;
                    self.regs.a = alu::asl_val(&mut self.regs, a);
                } else {
                    let v = bus.read(eff);
                    let r = alu::asl_val(&mut self.regs, v);
                    Self::rmw_write(bus, eff, v, r, pre_advanced);
                }
            }
            Bcc => *extra_cycles = self.exec_branch(bus.read(eff), !self.regs.p.carry()),
            Bcs => *extra_cycles = self.exec_branch(bus.read(eff), self.regs.p.carry()),
            Beq => *extra_cycles = self.exec_branch(bus.read(eff), self.regs.p.zero()),
            Bit => {
                let v = bus.read(eff);
                alu::bit(&mut self.regs, v);
            }
            Bmi => *extra_cycles = self.exec_branch(bus.read(eff), self.regs.p.negative()),
            Bne => *extra_cycles = self.exec_branch(bus.read(eff), !self.regs.p.zero()),
            Bpl => *extra_cycles = self.exec_branch(bus.read(eff), !self.regs.p.negative()),
            Brk => {
                let return_pc = self.regs.pc.wrapping_add(1).raw();
                self.push_u16(bus, return_pc);
                self.push_byte(bus, self.regs.p.pushed_with_break());
                self.regs.p.set_interrupt_disable(true);
                self.regs.pc = bus.read_addr(CpuAddr::IRQ_VECTOR);
            }
            Bvc => *extra_cycles = self.exec_branch(bus.read(eff), !self.regs.p.overflow()),
            Bvs => *extra_cycles = self.exec_branch(bus.read(eff), self.regs.p.overflow()),
            Clc => self.regs.p.set_carry(false),
            Cld => self.regs.p.set_decimal(false),
            Cli => self.regs.p.set_interrupt_disable(false),
            Clv => self.regs.p.set_overflow(false),
            Cmp => {
                let v = bus.read(eff);
                let a = self.regs.a;
                alu::compare(&mut self.regs, a, v);
            }
            Cpx => {
                let v = bus.read(eff);
                let x = self.regs.x;
                alu::compare(&mut self.regs, x, v);
            }
            Cpy => {
                let v = bus.read(eff);
                let y = self.regs.y;
                alu::compare(&mut self.regs, y, v);
            }
            Dec => {
                let v = bus.read(eff);
                let r = alu::dec_val(&mut self.regs, v);
                Self::rmw_write(bus, eff, v, r, pre_advanced);
            }
            Dex => {
                self.regs.x = self.regs.x.wrapping_sub(1);
                self.regs.p.update_nz(self.regs.x);
            }
            Dey => {
                self.regs.y = self.regs.y.wrapping_sub(1);
                self.regs.p.update_nz(self.regs.y);
            }
            Eor => {
                let v = bus.read(eff);
                alu::eor(&mut self.regs, v);
            }
            Inc => {
                let v = bus.read(eff);
                let r = alu::inc_val(&mut self.regs, v);
                Self::rmw_write(bus, eff, v, r, pre_advanced);
            }
            Inx => {
                self.regs.x = self.regs.x.wrapping_add(1);
                self.regs.p.update_nz(self.regs.x);
            }
            Iny => {
                self.regs.y = self.regs.y.wrapping_add(1);
                self.regs.p.update_nz(self.regs.y);
            }
            Jmp => self.regs.pc = eff,
            Jsr => {
                let push_pc = self.regs.pc.wrapping_add(u16::MAX).raw();
                self.push_u16(bus, push_pc);
                self.regs.pc = eff;
            }
            Lda => {
                let v = bus.read(eff);
                self.regs.a = v;
                self.regs.p.update_nz(v);
            }
            Ldx => {
                let v = bus.read(eff);
                self.regs.x = v;
                self.regs.p.update_nz(v);
            }
            Ldy => {
                let v = bus.read(eff);
                self.regs.y = v;
                self.regs.p.update_nz(v);
            }
            Lsr => {
                if mode == AddrMode::Acc {
                    let a = self.regs.a;
                    self.regs.a = alu::lsr_val(&mut self.regs, a);
                } else {
                    let v = bus.read(eff);
                    let r = alu::lsr_val(&mut self.regs, v);
                    Self::rmw_write(bus, eff, v, r, pre_advanced);
                }
            }
            Nop => {
                if mode != AddrMode::Imp {
                    let _ = bus.read(eff);
                }
            }
            Ora => {
                let v = bus.read(eff);
                alu::ora(&mut self.regs, v);
            }
            Pha => self.push_byte(bus, self.regs.a),
            Php => self.push_byte(bus, self.regs.p.pushed_with_break()),
            Pla => {
                let v = self.pop_byte(bus);
                self.regs.a = v;
                self.regs.p.update_nz(v);
            }
            Plp => {
                let pulled = self.pop_byte(bus);
                self.regs.p = StatusFlags::from_pulled(pulled);
            }
            Rol => {
                if mode == AddrMode::Acc {
                    let a = self.regs.a;
                    self.regs.a = alu::rol_val(&mut self.regs, a);
                } else {
                    let v = bus.read(eff);
                    let r = alu::rol_val(&mut self.regs, v);
                    Self::rmw_write(bus, eff, v, r, pre_advanced);
                }
            }
            Ror => {
                if mode == AddrMode::Acc {
                    let a = self.regs.a;
                    self.regs.a = alu::ror_val(&mut self.regs, a);
                } else {
                    let v = bus.read(eff);
                    let r = alu::ror_val(&mut self.regs, v);
                    Self::rmw_write(bus, eff, v, r, pre_advanced);
                }
            }
            Rti => {
                let pulled = self.pop_byte(bus);
                self.regs.p = StatusFlags::from_pulled(pulled);
                self.regs.pc = CpuAddr::new(self.pop_u16(bus));
            }
            Rts => {
                let ret = self.pop_u16(bus);
                self.regs.pc = CpuAddr::new(ret.wrapping_add(1));
            }
            Sbc => {
                let v = bus.read(eff);
                alu::sbc(&mut self.regs, v);
            }
            Sec => self.regs.p.set_carry(true),
            Sed => self.regs.p.set_decimal(true),
            Sei => self.regs.p.set_interrupt_disable(true),
            Sta => bus.write(eff, self.regs.a),
            Stx => bus.write(eff, self.regs.x),
            Sty => bus.write(eff, self.regs.y),
            Tax => {
                self.regs.x = self.regs.a;
                self.regs.p.update_nz(self.regs.x);
            }
            Tay => {
                self.regs.y = self.regs.a;
                self.regs.p.update_nz(self.regs.y);
            }
            Tsx => {
                self.regs.x = self.regs.sp;
                self.regs.p.update_nz(self.regs.x);
            }
            Txa => {
                self.regs.a = self.regs.x;
                self.regs.p.update_nz(self.regs.a);
            }
            Txs => self.regs.sp = self.regs.x,
            Tya => {
                self.regs.a = self.regs.y;
                self.regs.p.update_nz(self.regs.a);
            }
            Alr => {
                let v = bus.read(eff);
                alu::alr(&mut self.regs, v);
            }
            Anc => {
                let v = bus.read(eff);
                alu::anc(&mut self.regs, v);
            }
            Arr => {
                let v = bus.read(eff);
                alu::arr(&mut self.regs, v);
            }
            Axs => {
                let v = bus.read(eff);
                alu::axs(&mut self.regs, v);
            }
            Dcp => {
                let v = bus.read(eff);
                let r = alu::dcp(&mut self.regs, v);
                Self::rmw_write(bus, eff, v, r, pre_advanced);
            }
            Isb => {
                let v = bus.read(eff);
                let r = alu::isb(&mut self.regs, v);
                Self::rmw_write(bus, eff, v, r, pre_advanced);
            }
            Jam => {}
            Las => {
                let v = bus.read(eff);
                alu::las(&mut self.regs, v);
            }
            Lax => {
                let v = bus.read(eff);
                alu::lax(&mut self.regs, v);
            }
            Rla => {
                let v = bus.read(eff);
                let r = alu::rla(&mut self.regs, v);
                Self::rmw_write(bus, eff, v, r, pre_advanced);
            }
            Rra => {
                let v = bus.read(eff);
                let r = alu::rra(&mut self.regs, v);
                Self::rmw_write(bus, eff, v, r, pre_advanced);
            }
            Sax => bus.write(eff, self.regs.a & self.regs.x),
            Sha => {
                let (dst, val) =
                    alu::compute_masked_store(opnd.base, eff, self.regs.a & self.regs.x);
                bus.write(dst, val);
            }
            Shx => {
                let (dst, val) = alu::compute_masked_store(opnd.base, eff, self.regs.x);
                bus.write(dst, val);
            }
            Shy => {
                let (dst, val) = alu::compute_masked_store(opnd.base, eff, self.regs.y);
                bus.write(dst, val);
            }
            Slo => {
                let v = bus.read(eff);
                let r = alu::slo(&mut self.regs, v);
                Self::rmw_write(bus, eff, v, r, pre_advanced);
            }
            Sre => {
                let v = bus.read(eff);
                let r = alu::sre(&mut self.regs, v);
                Self::rmw_write(bus, eff, v, r, pre_advanced);
            }
            Tas => {
                self.regs.sp = self.regs.a & self.regs.x;
                let (dst, val) = alu::compute_masked_store(opnd.base, eff, self.regs.sp);
                bus.write(dst, val);
            }
            Xaa => {
                let v = bus.read(eff);
                alu::xaa(&mut self.regs, v);
            }
        }
    }
}

impl Default for Cpu {
    fn default() -> Self {
        Self::new()
    }
}
