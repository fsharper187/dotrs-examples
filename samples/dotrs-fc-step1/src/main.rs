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
    CpuRunState, RomQuota, disassemble_at, format_hex_u8, format_hex_u16, format_hex_u32,
};
use dotrs_fc_step1::{
    Step1Error, Step1Machine, Step1Result, format_chr_tile_dump, run_all_ppu_selftests,
};

use crate::cli::{Step1Command, help_text, parse_cli};

fn load_rom_bytes(path: &PathBuf) -> Step1Result<Vec<u8>> {
    let meta = File::metadata(path).map_err(|_| Step1Error::IoError)?;
    if meta.len() > RomQuota::MAX_TOTAL_FILE_BYTES as u64 {
        return Err(Step1Error::QuotaExceeded);
    }
    File::read_all_bytes(path).map_err(|_| Step1Error::IoError)
}

fn print_ppu_summary(machine: &Step1Machine, frames_completed: u64) {
    let ppu = machine.ppu();
    let regs = &ppu.regs;
    let loopy = regs.loopy;
    let w_flag = if loopy.w { 1 } else { 0 };
    let crc32 = ppu.frame_buffer.rgb_crc32();

    Console::write_line(&format!("frames_completed={frames_completed}"));
    Console::write_line(&format!("cpu_cycles={}", machine.cpu().cycles().raw()));
    Console::write_line(&format!("scanline={}", ppu.scanline()));
    Console::write_line(&format!("dot={}", ppu.dot()));
    Console::write_line(&format!("v={}", format_hex_u16(loopy.v)));
    Console::write_line(&format!("t={}", format_hex_u16(loopy.t)));
    Console::write_line(&format!("fine_x={}", loopy.x));
    Console::write_line(&format!("w={w_flag}"));
    Console::write_line(&format!("ppuctrl={}", format_hex_u8(regs.ctrl.raw())));
    Console::write_line(&format!("ppumask={}", format_hex_u8(regs.mask.raw())));
    Console::write_line(&format!("ppustatus={}", format_hex_u8(regs.status.raw())));
    Console::write_line(&format!("rgb_crc32={}", format_hex_u32(crc32)));
}

fn run_render(
    rom_path: &PathBuf,
    frames: u32,
    out_path: Option<&PathBuf>,
    ascii: bool,
) -> Step1Result<()> {
    let bytes = load_rom_bytes(rom_path)?;
    let mut machine = Step1Machine::from_ines_bytes(&bytes)?;
    let completed = machine.run_frames(frames)? as u64;
    print_ppu_summary(&machine, completed);

    if let Some(ppm_path) = out_path {
        let ppm_bytes = machine.ppu().frame_buffer.encode_ppm_p6();
        File::write_all_bytes(ppm_path, &ppm_bytes).map_err(|_| Step1Error::IoError)?;
        Console::write_line(&format!("ppm_written={}", ppm_path.as_str()));
        Console::write_line(&format!("ppm_bytes={}", ppm_bytes.len()));
    }

    if ascii {
        Console::write_line("ascii_preview:");
        Console::write_line(&machine.ppu().frame_buffer.render_ascii_summary());
    }
    Ok(())
}

fn run_trace_ppu(rom_path: &PathBuf, max_steps: u64, events_only: bool) -> Step1Result<()> {
    let bytes = load_rom_bytes(rom_path)?;
    let mut machine = Step1Machine::from_ines_bytes(&bytes)?;
    machine.set_event_log_enabled(true);

    let mut steps: u64 = 0;
    while steps < max_steps {
        if matches!(machine.cpu().run_state(), CpuRunState::Halted { .. }) {
            break;
        }
        if !events_only {
            let pc = machine.cpu().registers().pc;
            let dis = disassemble_at(machine.bus(), pc);
            let ppu = machine.ppu();
            let loopy = ppu.regs.loopy;
            let w_flag = if loopy.w { 1 } else { 0 };
            Console::write_line(&format!(
                "STEP {} PC={} {} SL={} DOT={} v={} t={} x={} w={w_flag}",
                steps,
                format_hex_u16(pc.raw()),
                dis.assembly,
                ppu.scanline(),
                ppu.dot(),
                format_hex_u16(loopy.v),
                format_hex_u16(loopy.t),
                loopy.x
            ));
        }

        let _ = machine.step_instruction();
        for ev in machine.drain_events() {
            Console::write_line(&ev.format_event_line());
        }
        steps = steps.saturating_add(1);
    }

    let frames_completed = machine.ppu().frame_count();
    Console::write_line(&format!("steps={steps}"));
    print_ppu_summary(&machine, frames_completed);
    Ok(())
}

fn run_chr_dump(rom_path: &PathBuf, table: u8, tile: u8, frames: u32) -> Step1Result<()> {
    let bytes = load_rom_bytes(rom_path)?;
    let mut machine = Step1Machine::from_ines_bytes(&bytes)?;
    if frames > 0 {
        let _ = machine.run_frames(frames)?;
    }
    let tile_bytes = machine.peek_chr_tile(table, tile);
    Console::write_line(&format_chr_tile_dump(&tile_bytes, table, tile));
    Ok(())
}

fn run_selftest() -> Step1Result<()> {
    let report = run_all_ppu_selftests()?;
    for name in &report.passed_suites {
        Console::write_line(&format!("PASS: {name}"));
    }
    Console::write_line(&format!(
        "selftest=PASS total={}",
        report.passed_suites.len()
    ));
    Ok(())
}

fn dispatch() -> Step1Result<()> {
    let raw_args: Vec<String> = Environment::args().into_iter().skip(1).collect();
    if raw_args.is_empty() {
        Console::write_error(help_text());
        return Err(Step1Error::InvalidArgument);
    }
    let cmd = parse_cli(raw_args)?;
    match cmd {
        Step1Command::Help => {
            Console::write(help_text());
            Ok(())
        }
        Step1Command::Render {
            rom_path,
            frames,
            out_path,
            ascii,
        } => run_render(&rom_path, frames, out_path.as_ref(), ascii),
        Step1Command::TracePpu {
            rom_path,
            max_steps,
            events_only,
        } => run_trace_ppu(&rom_path, max_steps, events_only),
        Step1Command::ChrDump {
            rom_path,
            table,
            tile,
            frames,
        } => run_chr_dump(&rom_path, table, tile, frames),
        Step1Command::Selftest => run_selftest(),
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
