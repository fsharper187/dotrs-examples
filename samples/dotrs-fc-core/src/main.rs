#![no_std]
#![no_main]
#![forbid(unsafe_code)]
#![allow(non_snake_case)]
#![windows_subsystem = "console"]

extern crate alloc;

mod cli;

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use dotrs::System::IO::{File, PathBuf};
use dotrs::System::{Console, Environment};
use dotrs_fc_core::{
    Cartridge, Cpu, CpuAddr, CpuRunState, FcError, FcResult, MapperId, ParsedInesImage, RomBank,
    RomQuota, StopReason, StubPeripherals, SystemBus, disassemble_count, format_hex_bytes,
    format_hex_u8, format_hex_u16, format_hex_u32, format_trace_line, run_all_selftests,
};

use crate::cli::{CliCommand, PeekSpec, help_text, parse_cli};

fn load_rom_bytes(path: &PathBuf) -> FcResult<Vec<u8>> {
    let meta = File::metadata(path).map_err(|_| FcError::IoError)?;
    if meta.len() > RomQuota::MAX_TOTAL_FILE_BYTES as u64 {
        return Err(FcError::QuotaExceeded);
    }
    File::read_all_bytes(path).map_err(|_| FcError::IoError)
}

fn run_inspect(rom_path: &PathBuf) -> FcResult<()> {
    let bytes = load_rom_bytes(rom_path)?;
    let parsed = ParsedInesImage::parse(&bytes)?;
    let header = parsed.header;
    let supported = header.mapper_id.is_supported();
    let prg_crc32 = RomBank::from_slice(parsed.prg_rom).crc32();

    Console::write_line(&format!("format={}", header.format.as_str()));
    Console::write_line(&format!("mapper={}", header.mapper_id.raw()));
    Console::write_line(&format!("mapper_supported={supported}"));
    Console::write_line(&format!("mirroring={}", header.mirroring.as_str()));
    Console::write_line(&format!("battery={}", header.has_battery));
    Console::write_line(&format!("trainer={}", header.has_trainer));
    Console::write_line(&format!("prg_rom_bytes={}", header.prg_rom_bytes));
    Console::write_line(&format!("chr_rom_bytes={}", header.chr_rom_bytes));
    Console::write_line(&format!("chr_ram_bytes={}", header.chr_ram_bytes));
    Console::write_line(&format!("prg_crc32={}", format_hex_u32(prg_crc32)));

    if header.mapper_id == MapperId::NROM {
        let cart = Cartridge::from_ines_bytes(&bytes)?;
        let bus = SystemBus::new(cart, StubPeripherals::new());
        let nmi = bus.peek_addr(CpuAddr::NMI_VECTOR);
        let reset = bus.peek_addr(CpuAddr::RESET_VECTOR);
        let irq = bus.peek_addr(CpuAddr::IRQ_VECTOR);
        Console::write_line(&format!("vector_nmi={}", format_hex_u16(nmi.raw())));
        Console::write_line(&format!("vector_reset={}", format_hex_u16(reset.raw())));
        Console::write_line(&format!("vector_irq={}", format_hex_u16(irq.raw())));
    }
    Ok(())
}

fn run_disasm(rom_path: &PathBuf, addr: Option<CpuAddr>, count: usize) -> FcResult<()> {
    let bytes = load_rom_bytes(rom_path)?;
    let cart = Cartridge::from_ines_bytes(&bytes)?;
    let bus = SystemBus::new(cart, StubPeripherals::new());
    let start = match addr {
        Some(a) => a,
        None => bus.peek_addr(CpuAddr::RESET_VECTOR),
    };
    let lines = disassemble_count(&bus, start, count);
    for line in lines {
        Console::write_line(&line.format_disasm());
    }
    Ok(())
}

fn run_trace(
    rom_path: &PathBuf,
    pc_override: Option<CpuAddr>,
    max_steps: u64,
    max_cycles: Option<u64>,
    quiet: bool,
    peeks: &[PeekSpec],
) -> FcResult<()> {
    let bytes = load_rom_bytes(rom_path)?;
    let cart = Cartridge::from_ines_bytes(&bytes)?;
    let mut bus = SystemBus::new(cart, StubPeripherals::new());
    let mut cpu = Cpu::new();
    cpu.power_on(&mut bus);
    if let Some(pc) = pc_override {
        cpu.set_pc(pc);
    }

    let mut steps: u64 = 0;
    let stop_reason = loop {
        if let CpuRunState::Halted { opcode, pc } = cpu.run_state() {
            break StopReason::Halted { opcode, pc };
        }
        if steps >= max_steps {
            break StopReason::StepLimitReached;
        }
        if let Some(limit) = max_cycles
            && cpu.cycles().raw() >= limit
        {
            break StopReason::CycleLimitReached;
        }

        if !quiet {
            let line = format_trace_line(&cpu, &bus);
            Console::write_line(&line);
        }

        let _ = cpu.step(&mut bus);
        steps = steps.saturating_add(1);
    };

    let regs = cpu.registers();
    Console::write_line(&format!("stop_reason={}", stop_reason.as_str()));
    match stop_reason {
        StopReason::Halted { opcode, .. } => {
            Console::write_line(&format!("halted_opcode={}", format_hex_u8(opcode)));
        }
        StopReason::StepLimitReached | StopReason::CycleLimitReached => {
            Console::write_line("halted_opcode=NONE");
        }
    }
    Console::write_line(&format!("steps={steps}"));
    Console::write_line(&format!("cycles={}", cpu.cycles().raw()));
    Console::write_line(&format!("final_pc={}", format_hex_u16(regs.pc.raw())));
    Console::write_line(&format!("final_a={}", format_hex_u8(regs.a)));
    Console::write_line(&format!("final_x={}", format_hex_u8(regs.x)));
    Console::write_line(&format!("final_y={}", format_hex_u8(regs.y)));
    Console::write_line(&format!("final_p={}", format_hex_u8(regs.p.raw())));
    Console::write_line(&format!("final_sp={}", format_hex_u8(regs.sp)));

    for spec in peeks {
        let mut buf = Vec::with_capacity(spec.len);
        for i in 0..spec.len {
            buf.push(bus.peek(spec.addr.wrapping_add(i as u16)));
        }
        Console::write_line(&format!(
            "peek[{}:{}]={}",
            format_hex_u16(spec.addr.raw()),
            spec.len,
            format_hex_bytes(&buf)
        ));
    }

    Ok(())
}

fn run_selftest() -> FcResult<()> {
    let report = run_all_selftests()?;
    for name in &report.passed_suites {
        Console::write_line(&format!("PASS: {name}"));
    }
    Console::write_line(&format!(
        "selftest=PASS total={}",
        report.passed_suites.len()
    ));
    Ok(())
}

fn dispatch() -> FcResult<()> {
    let raw_args: Vec<String> = Environment::args().into_iter().skip(1).collect();
    if raw_args.is_empty() {
        Console::write_error(help_text());
        return Err(FcError::InvalidArgument);
    }
    let cmd = parse_cli(raw_args)?;
    match cmd {
        CliCommand::Help => {
            Console::write(help_text());
            Ok(())
        }
        CliCommand::Inspect { rom_path } => run_inspect(&rom_path),
        CliCommand::Disasm {
            rom_path,
            addr,
            count,
        } => run_disasm(&rom_path, addr, count),
        CliCommand::Trace {
            rom_path,
            pc_override,
            max_steps,
            max_cycles,
            quiet,
            peeks,
        } => run_trace(&rom_path, pc_override, max_steps, max_cycles, quiet, &peeks),
        CliCommand::Selftest => run_selftest(),
    }
}

fn app_main() -> i32 {
    match dispatch() {
        Ok(()) => 0,
        Err(err) => {
            Console::write_error_line(&format!("エラー: {err}"));
            1
        }
    }
}

dotrs::entry!(app_main);
