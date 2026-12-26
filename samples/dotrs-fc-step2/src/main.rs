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
use dotrs_fc_step2::{InputScript, Step2Error, Step2Machine, Step2Result, run_all_step2_selftests};

use crate::cli::{Step2Command, help_text, parse_cli};

fn load_rom_bytes(path: &PathBuf) -> Step2Result<Vec<u8>> {
    let meta = File::metadata(path).map_err(|_| Step2Error::IoError)?;
    if meta.len() > RomQuota::MAX_TOTAL_FILE_BYTES as u64 {
        return Err(Step2Error::QuotaExceeded);
    }
    File::read_all_bytes(path).map_err(|_| Step2Error::IoError)
}

fn print_step2_summary(machine: &Step2Machine, frames_completed: u64) {
    let periph = machine.bus().peripherals();
    Console::write_line(&format!("frames={frames_completed}"));
    Console::write_line(&format!("cpu_cycles={}", machine.cpu().cycles().raw()));
    Console::write_line(&format!("mapper={}", machine.mapper_id().raw()));
    Console::write_line(&format!("mirroring={}", machine.mirroring().as_str()));
    Console::write_line(&format!(
        "ppu_status={}",
        format_hex_u8(machine.ppu().regs.status.raw())
    ));
    Console::write_line(&format!("sprite_zero_hits={}", periph.sprite_zero_hits()));
    Console::write_line(&format!("sprite_overflows={}", periph.sprite_overflows()));
    Console::write_line(&format!("oam_dma_count={}", periph.oam_dma_count()));
    Console::write_line(&format!(
        "frame_crc32={}",
        format_hex_u32(machine.frame_crc32())
    ));
}

fn run_render(
    rom_path: &PathBuf,
    frames: u32,
    input_p1: InputScript,
    input_p2: InputScript,
    out_path: Option<&PathBuf>,
    ascii: bool,
) -> Step2Result<()> {
    let bytes = load_rom_bytes(rom_path)?;
    let mut machine = Step2Machine::from_ines_bytes(&bytes)?;
    machine.set_input_scripts(input_p1, input_p2);
    let completed = machine.run_frames(frames)? as u64;
    print_step2_summary(&machine, completed);

    if let Some(ppm_path) = out_path {
        let ppm_bytes = machine.ppu().frame_buffer.encode_ppm_p6();
        File::write_all_bytes(ppm_path, &ppm_bytes).map_err(|_| Step2Error::IoError)?;
        Console::write_line(&format!("ppm_written={}", ppm_path.as_str()));
        Console::write_line(&format!("ppm_bytes={}", ppm_bytes.len()));
    }

    if ascii {
        Console::write_line("ascii_preview:");
        Console::write_line(&machine.ppu().frame_buffer.render_ascii_summary());
    }
    Ok(())
}

fn run_oam_dump(
    rom_path: &PathBuf,
    frames: u32,
    input_p1: InputScript,
    input_p2: InputScript,
    non_empty: bool,
) -> Step2Result<()> {
    let bytes = load_rom_bytes(rom_path)?;
    let mut machine = Step2Machine::from_ines_bytes(&bytes)?;
    machine.set_input_scripts(input_p1, input_p2);
    if frames > 0 {
        let _ = machine.run_frames(frames)?;
    }

    let entries = machine.oam_entries();
    let mut visible_candidates = 0usize;
    for (idx, entry) in entries.iter().enumerate() {
        let visible = entry.is_visible_candidate();
        if visible {
            visible_candidates = visible_candidates.saturating_add(1);
        }
        if !non_empty || visible {
            Console::write_line(&entry.format_dump_line(idx));
        }
    }
    Console::write_line(&format!("visible_candidates={visible_candidates}"));
    Console::write_line(&format!(
        "oam_crc32={}",
        format_hex_u32(machine.oam_crc32())
    ));
    Ok(())
}

fn run_trace_step2(
    rom_path: &PathBuf,
    frames: u32,
    max_steps: u64,
    input_p1: InputScript,
    input_p2: InputScript,
    events_only: bool,
) -> Step2Result<()> {
    let bytes = load_rom_bytes(rom_path)?;
    let mut machine = Step2Machine::from_ines_bytes(&bytes)?;
    machine.set_input_scripts(input_p1, input_p2);
    machine.set_event_log_enabled(true);

    let target_frame = machine.ppu().frame_count().saturating_add(frames as u64);
    let mut steps: u64 = 0;
    while steps < max_steps && machine.ppu().frame_count() < target_frame {
        if matches!(machine.cpu().run_state(), CpuRunState::Halted { .. }) {
            break;
        }
        if !events_only {
            let pc = machine.cpu().registers().pc;
            let dis = disassemble_at(machine.bus(), pc);
            let ppu = machine.ppu();
            Console::write_line(&format!(
                "STEP {steps} PC={} {} SL={} DOT={} CYC={}",
                format_hex_u16(pc.raw()),
                dis.assembly,
                ppu.scanline(),
                ppu.dot(),
                machine.cpu().cycles().raw()
            ));
        }
        let _ = machine.step_instruction();
        for ev in machine.drain_events() {
            Console::write_line(&ev.format_event_line());
        }
        steps = steps.saturating_add(1);
    }

    print_step2_summary(&machine, machine.ppu().frame_count());
    Ok(())
}

fn run_selftest() -> Step2Result<()> {
    let report = run_all_step2_selftests()?;
    for name in &report.passed_suites {
        Console::write_line(&format!("PASS: {name}"));
    }
    Console::write_line(&format!(
        "selftest=PASS total={}",
        report.passed_suites.len()
    ));
    Ok(())
}

fn dispatch() -> Step2Result<()> {
    let raw_args: Vec<String> = Environment::args().into_iter().skip(1).collect();
    if raw_args.is_empty() {
        Console::write_error(help_text());
        return Err(Step2Error::InvalidArgument);
    }
    let cmd = parse_cli(raw_args)?;
    match cmd {
        Step2Command::Help => {
            Console::write(help_text());
            Ok(())
        }
        Step2Command::Render {
            rom_path,
            frames,
            input_p1,
            input_p2,
            out_path,
            ascii,
        } => run_render(
            &rom_path,
            frames,
            input_p1,
            input_p2,
            out_path.as_ref(),
            ascii,
        ),
        Step2Command::OamDump {
            rom_path,
            frames,
            input_p1,
            input_p2,
            non_empty,
        } => run_oam_dump(&rom_path, frames, input_p1, input_p2, non_empty),
        Step2Command::TraceStep2 {
            rom_path,
            frames,
            max_steps,
            input_p1,
            input_p2,
            events_only,
        } => run_trace_step2(
            &rom_path,
            frames,
            max_steps,
            input_p1,
            input_p2,
            events_only,
        ),
        Step2Command::Selftest => run_selftest(),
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
