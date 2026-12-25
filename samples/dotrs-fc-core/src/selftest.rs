use alloc::vec::Vec;

use crate::bus::{StubPeripherals, SystemBus};
use crate::cartridge::InesRomBuilder;
use crate::cpu::{Cpu, StepOutcome};
use crate::domain::{CpuAddr, CpuCycle, CpuRunState, FcError, FcResult, StatusFlags};
use crate::opcode::{Mnemonic, decode_opcode};

const EXPECTED_OFFICIAL_COUNT: usize = 151;
const EXPECTED_UNOFFICIAL_COUNT: usize = 105;
const EXPECTED_JAM_COUNT: usize = 12;
const EXPECTED_UNOFFICIAL_NOP_COUNT: usize = 27;
const RESET_ENTRY: CpuAddr = CpuAddr::new(0xC000);

/// 内蔵総合セルフテストの実行結果です。
pub struct SelftestReport {
    pub passed_suites: Vec<&'static str>,
}

fn check(cond: bool, suite: &'static str) -> FcResult<()> {
    if cond {
        Ok(())
    } else {
        Err(FcError::SelftestFailed(suite))
    }
}

fn build_bus_and_cpu(code: &[u8]) -> FcResult<(SystemBus<StubPeripherals>, Cpu)> {
    let cart = InesRomBuilder::nrom_128()
        .write_prg_at(RESET_ENTRY, code)
        .with_reset_vector(RESET_ENTRY)
        .build_cartridge()?;
    let mut bus = SystemBus::new(cart, StubPeripherals::new());
    let mut cpu = Cpu::new();
    cpu.power_on(&mut bus);
    Ok((bus, cpu))
}

fn suite_decode_all_256() -> FcResult<&'static str> {
    const NAME: &str = "opcode_256_decode";
    let mut official = 0usize;
    let mut unofficial = 0usize;
    let mut jam = 0usize;
    let mut unop = 0usize;
    for raw in 0u16..=255u16 {
        let info = decode_opcode(raw as u8);
        check(info.bytes >= 1 && info.bytes <= 3, NAME)?;
        check(info.base_cycles >= 2 && info.base_cycles <= 8, NAME)?;
        if info.unofficial {
            unofficial = unofficial.saturating_add(1);
            if info.mnemonic == Mnemonic::Jam {
                jam = jam.saturating_add(1);
            }
            if info.mnemonic == Mnemonic::Nop {
                unop = unop.saturating_add(1);
            }
        } else {
            official = official.saturating_add(1);
        }
    }
    check(official == EXPECTED_OFFICIAL_COUNT, NAME)?;
    check(unofficial == EXPECTED_UNOFFICIAL_COUNT, NAME)?;
    check(jam == EXPECTED_JAM_COUNT, NAME)?;
    check(unop == EXPECTED_UNOFFICIAL_NOP_COUNT, NAME)?;
    Ok(NAME)
}

fn suite_official_alu_and_no_bcd() -> FcResult<&'static str> {
    const NAME: &str = "official_alu_no_bcd";
    let code: [u8; 25] = [
        0xF8, // SED（D フラグを立てる）
        0x18, // CLC
        0xA9, 0x09, // LDA #$09
        0x69, 0x05, // ADC #$05 -> 非 BCD で 0x0E（BCD なら 0x14）
        0x85, 0x00, // STA $00
        0xA9, 0x50, // LDA #$50
        0x69, 0x50, // ADC #$50 -> 0xA0 (N=1, V=1, C=0)
        0x85, 0x01, // STA $01
        0x38, // SEC
        0xA9, 0x10, // LDA #$10
        0xE9, 0x01, // SBC #$01 -> 非 BCD で 0x0F（BCD なら 0x09）
        0x85, 0x02, // STA $02
        0x08, // PHP
        0x68, // PLA（D=1, U=1, B=1 を確認）
        0x85, 0x03, // STA $03
    ];
    let (mut bus, mut cpu) = build_bus_and_cpu(&code)?;
    for _ in 0..15 {
        let _ = cpu.step(&mut bus);
    }
    check(bus.peek(CpuAddr::new(0x0000)) == 0x0E, NAME)?;
    check(bus.peek(CpuAddr::new(0x0001)) == 0xA0, NAME)?;
    check(bus.peek(CpuAddr::new(0x0002)) == 0x0F, NAME)?;
    let pushed_p = bus.peek(CpuAddr::new(0x0003));
    check((pushed_p & StatusFlags::DECIMAL) != 0, NAME)?;
    check(
        (pushed_p & StatusFlags::BREAK_AND_UNUSED) == StatusFlags::BREAK_AND_UNUSED,
        NAME,
    )?;

    // V=1, N=1 の検証（ADC #$50 + #$50 直後を個別検査）
    let ov_code: [u8; 5] = [0x18, 0xA9, 0x50, 0x69, 0x50];
    let (mut ov_bus, mut ov_cpu) = build_bus_and_cpu(&ov_code)?;
    for _ in 0..3 {
        let _ = ov_cpu.step(&mut ov_bus);
    }
    let regs = ov_cpu.registers();
    check(regs.a == 0xA0, NAME)?;
    check(
        regs.p.overflow() && regs.p.negative() && !regs.p.carry(),
        NAME,
    )?;
    Ok(NAME)
}

fn suite_shifts_and_branch_cycles() -> FcResult<&'static str> {
    const NAME: &str = "shifts_and_branch_cycles";
    // $C000: CLC (2), BCC not taken? -> C=1 で不成立 (2)
    // $C0FE: 同一ページ分岐 (+1) とページ跨ぎ分岐 (+2) のサイクル検査
    let cart = InesRomBuilder::nrom_128()
        .write_prg_at(
            CpuAddr::new(0xC000),
            &[
                0xA9, 0x81, // LDA #$81 (2)
                0x0A, // ASL A -> A=02, C=1 (2)
                0x2A, // ROL A -> A=05, C=0 (2)
                0x4A, // LSR A -> A=02, C=1 (2)
                0x6A, // ROR A -> A=81, C=0 (2)
                0x4C, 0xFA, 0xC0, // JMP $C0FA (3)
            ],
        )
        .write_prg_at(
            CpuAddr::new(0xC0FA),
            &[
                0xB0, 0x02, // BCS $C0FE (不成立: 2)
                0x90, 0x03, // BCC $C101 (next_pc=$C0FE -> ページ跨ぎ成立: 2 + 2 = 4)
            ],
        )
        .write_prg_at(
            CpuAddr::new(0xC101),
            &[
                0x90, 0x02, // BCC $C105 (next_pc=$C103 -> 同一ページ成立: 2 + 1 = 3)
            ],
        )
        .with_reset_vector(RESET_ENTRY)
        .build_cartridge()?;
    let mut bus = SystemBus::new(cart, StubPeripherals::new());
    let mut cpu = Cpu::new();
    cpu.power_on(&mut bus);

    for _ in 0..6 {
        let _ = cpu.step(&mut bus);
    }
    check(cpu.registers().a == 0x81, NAME)?;
    check(cpu.cycles().raw() == 7 + 13, NAME)?;

    let not_taken = cpu.step(&mut bus);
    check(
        matches!(not_taken, StepOutcome::Instruction { cycles: 2, .. }),
        NAME,
    )?;
    let cross = cpu.step(&mut bus);
    check(
        matches!(cross, StepOutcome::Instruction { cycles: 4, .. }),
        NAME,
    )?;
    let same = cpu.step(&mut bus);
    check(
        matches!(same, StepOutcome::Instruction { cycles: 3, .. }),
        NAME,
    )?;
    Ok(NAME)
}

fn suite_wrap_and_wram_mirror() -> FcResult<&'static str> {
    const NAME: &str = "wrap_and_wram_mirror";
    let code: [u8; 32] = [
        // WRAM 4 重ミラー検証: $0010 へ 0x5A を書き込み
        0xA9, 0x5A, 0x85, 0x10, // ゼロページ折り返し ($FF,X) -> X=1 で $0000
        0xA2, 0x01, 0xA9, 0x33, 0x95, 0xFF,
        // 間接 ($FF,X) -> X=0 なので $00FF(0x20) / $0000(0x60) -> $6020
        0xA9, 0x20, 0x85, 0xFF, 0xA9, 0x60, 0x85, 0x00, 0xA2, 0x00, 0xA9, 0x77, 0x81, 0xFF,
        // 間接 ($FF),Y -> Y=1 なので ($00FF/$0000)=$6020 + 1 = $6021
        0xA0, 0x01, 0xA9, 0x88, 0x91, 0xFF, 0x00, 0x00,
    ];
    let (mut bus, mut cpu) = build_bus_and_cpu(&code)?;
    for _ in 0..15 {
        let _ = cpu.step(&mut bus);
    }
    check(bus.peek(CpuAddr::new(0x0010)) == 0x5A, NAME)?;
    check(bus.peek(CpuAddr::new(0x0810)) == 0x5A, NAME)?;
    check(bus.peek(CpuAddr::new(0x1010)) == 0x5A, NAME)?;
    check(bus.peek(CpuAddr::new(0x1810)) == 0x5A, NAME)?;
    check(bus.peek(CpuAddr::new(0x6020)) == 0x77, NAME)?;
    check(bus.peek(CpuAddr::new(0x6021)) == 0x88, NAME)?;

    // 間接 JMP ($10FF) が $10FF と $1000（$1100 ではない）を参照することを検証
    let cart = InesRomBuilder::nrom_128()
        .write_prg_at(CpuAddr::new(0xC000), &[0x6C, 0xFF, 0x10])
        .with_reset_vector(RESET_ENTRY)
        .build_cartridge()?;
    let mut jbus = SystemBus::new(cart, StubPeripherals::new());
    jbus.write(CpuAddr::new(0x10FF), 0x34);
    jbus.write(CpuAddr::new(0x1000), 0xC1);
    jbus.write(CpuAddr::new(0x1100), 0xD2);
    let mut jcpu = Cpu::new();
    jcpu.power_on(&mut jbus);
    let _ = jcpu.step(&mut jbus);
    check(jcpu.registers().pc == CpuAddr::new(0xC134), NAME)?;
    Ok(NAME)
}

fn suite_interrupts_and_flags() -> FcResult<&'static str> {
    const NAME: &str = "interrupts_brk_nmi_irq_flags";
    let irq_handler = CpuAddr::new(0xC100);
    let nmi_handler = CpuAddr::new(0xC200);
    let cart = InesRomBuilder::nrom_128()
        .write_prg_at(
            CpuAddr::new(0xC000),
            &[
                0x58, // CLI
                0x00, 0xEA, // BRK + padding
                0xA9, 0x99, // 復帰先 ($C003): LDA #$99
                0x8D, 0x01, 0x60, // STA $6001
            ],
        )
        .write_prg_at(
            irq_handler,
            &[
                0xBA, // TSX
                0xBD, 0x01, 0x01, // LDA $0101,X（プッシュ済み P）
                0x8D, 0x00, 0x60, // STA $6000
                0x40, // RTI
            ],
        )
        .write_prg_at(
            nmi_handler,
            &[
                0xBA, // TSX
                0xBD, 0x01, 0x01, // LDA $0101,X（プッシュ済み P）
                0x8D, 0x02, 0x60, // STA $6002
                0x40, // RTI
            ],
        )
        .with_reset_vector(RESET_ENTRY)
        .with_irq_vector(irq_handler)
        .with_nmi_vector(nmi_handler)
        .build_cartridge()?;
    let mut bus = SystemBus::new(cart, StubPeripherals::new());
    let mut cpu = Cpu::new();
    cpu.power_on(&mut bus);

    // CLI, BRK, TSX, LDA, STA, RTI, LDA, STA
    for _ in 0..8 {
        let _ = cpu.step(&mut bus);
    }
    let brk_p = bus.peek(CpuAddr::new(0x6000));
    check(
        (brk_p & StatusFlags::BREAK_AND_UNUSED) == StatusFlags::BREAK_AND_UNUSED,
        NAME,
    )?;
    check(bus.peek(CpuAddr::new(0x6001)) == 0x99, NAME)?;

    // NMI 割り込みの B=0, U=1 検証
    bus.peripherals_mut().trigger_nmi();
    let nmi_out = cpu.step(&mut bus);
    check(matches!(nmi_out, StepOutcome::Nmi { cycles: 7 }), NAME)?;
    for _ in 0..4 {
        let _ = cpu.step(&mut bus);
    }
    let nmi_p = bus.peek(CpuAddr::new(0x6002));
    check(
        (nmi_p & StatusFlags::UNUSED) != 0 && (nmi_p & StatusFlags::BREAK) == 0,
        NAME,
    )?;

    // IRQ（I=0 のとき発火）検証
    bus.peripherals_mut().set_irq_line(true);
    let irq_out = cpu.step(&mut bus);
    check(matches!(irq_out, StepOutcome::Irq { cycles: 7 }), NAME)?;
    check(cpu.registers().p.interrupt_disable(), NAME)?;
    Ok(NAME)
}

fn suite_oam_dma_even_odd_cycles() -> FcResult<&'static str> {
    const NAME: &str = "oam_dma_even_odd_cycles";
    let cart = InesRomBuilder::nrom_128()
        .with_reset_vector(RESET_ENTRY)
        .build_cartridge()?;
    let mut bus = SystemBus::new(cart, StubPeripherals::new());
    for i in 0..CpuCycle::OAM_DMA_BYTES {
        bus.write(CpuAddr::new(0x0200u16.wrapping_add(i as u16)), i as u8);
    }

    // 偶数サイクル (0) -> 513 サイクル
    bus.write(CpuAddr::new(CpuAddr::OAM_DMA_REG), 0x02);
    let even_stall = bus.take_dma_stall_cycles();
    check(even_stall.raw() == CpuCycle::OAM_DMA_BASE_CYCLES, NAME)?;
    check(bus.peripherals().oam_byte(0x00) == 0x00, NAME)?;
    check(bus.peripherals().oam_byte(0x7F) == 0x7F, NAME)?;
    check(bus.peripherals().oam_byte(0xFF) == 0xFF, NAME)?;

    // 奇数サイクル (513) -> 514 サイクル
    bus.write(CpuAddr::new(CpuAddr::OAM_DMA_REG), 0x02);
    let odd_stall = bus.take_dma_stall_cycles();
    check(
        odd_stall.raw()
            == CpuCycle::OAM_DMA_BASE_CYCLES.saturating_add(CpuCycle::OAM_DMA_ODD_PENALTY),
        NAME,
    )?;
    Ok(NAME)
}

fn suite_unofficial_and_jam_halt() -> FcResult<&'static str> {
    const NAME: &str = "unofficial_and_jam_halt";
    let code: [u8; 30] = [
        0xA7, 0x10, // *LAX $10 -> A=X=0x0A
        0x87, 0x11, // *SAX $11 -> $11 = A & X = 0x0A
        0xC7, 0x11, // *DCP $11 -> $11 = 0x09, CMP
        0xE7, 0x11, // *ISB $11 -> $11 = 0x0A, SBC
        0x07, 0x12, // *SLO $12 -> $12 = 0x04, A |= 0x04
        0x27, 0x13, // *RLA $13
        0x47, 0x14, // *SRE $14
        0x67, 0x15, // *RRA $15
        0xCB, 0x02, // *AXS #$02
        0x0C, 0x00, 0x02, // *NOP $0200（3B 多重 NOP）
        0x1A, // *NOP（1B 多重 NOP）
        0x02, // *JAM -> 安全停止
        0xEA, 0xEA, 0xEA, 0xEA, 0xEA, 0xEA, 0xEA,
    ];
    let (mut bus, mut cpu) = build_bus_and_cpu(&code)?;
    bus.write(CpuAddr::new(0x0010), 0x0A);
    bus.write(CpuAddr::new(0x0012), 0x02);
    bus.write(CpuAddr::new(0x0013), 0x03);
    bus.write(CpuAddr::new(0x0014), 0x06);
    bus.write(CpuAddr::new(0x0015), 0x08);

    for _ in 0..16 {
        let _ = cpu.step(&mut bus);
        if cpu.is_halted() {
            break;
        }
    }
    check(bus.peek(CpuAddr::new(0x0011)) == 0x0A, NAME)?;
    check(bus.peek(CpuAddr::new(0x0012)) == 0x04, NAME)?;
    check(
        matches!(cpu.run_state(), CpuRunState::Halted { opcode: 0x02, .. }),
        NAME,
    )?;
    let halted_cycles = cpu.cycles();
    let again = cpu.step(&mut bus);
    check(
        matches!(again, StepOutcome::AlreadyHalted { opcode: 0x02, .. }),
        NAME,
    )?;
    check(cpu.cycles() == halted_cycles, NAME)?;
    Ok(NAME)
}

/// 内蔵 6502/2A03 総合セルフテスト全 7 スイートを実行します。
pub fn run_all_selftests() -> FcResult<SelftestReport> {
    let passed_suites = alloc::vec![
        suite_decode_all_256()?,
        suite_official_alu_and_no_bcd()?,
        suite_shifts_and_branch_cycles()?,
        suite_wrap_and_wram_mirror()?,
        suite_interrupts_and_flags()?,
        suite_oam_dma_even_odd_cycles()?,
        suite_unofficial_and_jam_halt()?,
    ];
    Ok(SelftestReport { passed_suites })
}
