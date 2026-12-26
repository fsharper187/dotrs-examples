pub mod cli;
pub mod input;
pub mod render;

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use dotrs::System::Diagnostics::{ShutdownSignal, Stopwatch};
use dotrs::System::IO::{File, PathBuf};
use dotrs::System::Threading::sleep;
use dotrs::System::{Console, TimeSpan};
use dotrs_fc_cui::apu::{encode_riff_wav, pcm_crc32};
use dotrs_fc_cui::cart::{Cartridge, ParsedInesImage};
use dotrs_fc_cui::core_machine::FamicomCore;
use dotrs_fc_cui::domain::{
    CpuAddr, CpuRunState, FcError, FcResult, FrameOutcome, RomQuota, StateFormatSpec, StopReason,
};
use dotrs_fc_cui::joypad::InputScript;
use dotrs_fc_cui::memory::{
    RomBank, format_hex_bytes, format_hex_u8, format_hex_u16, format_hex_u32,
};
use dotrs_fc_cui::selftest::run_core_selftests;
use dotrs_fc_cui::trace::{format_trace_event, format_trace_line};

use crate::cui::cli::{CliCommand, FrameSkipPolicy, PeekSpec, help_text, parse_cli};
use crate::cui::input::{ButtonHoldLatch, KeyAction, map_key_event};
use crate::cui::render::{CuiRenderer, DisplayScale, run_cui_renderer_selftest};

struct FramePacer;

impl FramePacer {
    const NTSC_FRAME_MICROS: i64 = 16_639;
    const MAX_AUTO_SKIP: u8 = 4;
    const MAX_CATCHUP_LAG_MICROS: i64 = 100_000;
}

struct TerminalGuard;

impl TerminalGuard {
    fn enter() -> Self {
        let _ = Console::enable_virtual_terminal();
        Console::set_cursor_visible(false);
        Console::clear_screen();
        let _ = Console::flush();
        Self
    }
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        Console::reset_color();
        Console::set_cursor_visible(true);
        Console::write_line("");
        let _ = Console::flush();
    }
}

fn load_rom_bytes(path: &PathBuf) -> FcResult<Vec<u8>> {
    let meta = File::metadata(path).map_err(|_| FcError::IoError)?;
    if meta.len() > RomQuota::MAX_TOTAL_FILE_BYTES as u64 {
        return Err(FcError::QuotaExceeded);
    }
    File::read_all_bytes(path).map_err(|_| FcError::IoError)
}

fn load_state_bytes(path: &PathBuf) -> FcResult<Vec<u8>> {
    let meta = File::metadata(path).map_err(|_| FcError::IoError)?;
    if meta.len() > StateFormatSpec::MAX_TOTAL_BYTES as u64 {
        return Err(FcError::InvalidStateData);
    }
    File::read_all_bytes(path).map_err(|_| FcError::IoError)
}

fn load_sram_if_exists(core: &mut FamicomCore, path: &PathBuf) -> FcResult<()> {
    if !File::exists(path) {
        return Ok(());
    }
    let meta = File::metadata(path).map_err(|_| FcError::IoError)?;
    if meta.len() > RomQuota::DEFAULT_PRG_RAM_BYTES as u64 {
        return Err(FcError::QuotaExceeded);
    }
    let data = File::read_all_bytes(path).map_err(|_| FcError::IoError)?;
    core.load_sram(&data);
    Ok(())
}

fn save_sram_if_needed(core: &FamicomCore, explicit: Option<&PathBuf>, default_path: &PathBuf) {
    if let Some(p) = explicit {
        let _ = File::write_atomic(p, core.sram_bytes());
    } else if core.has_battery() {
        let _ = File::write_atomic(default_path, core.sram_bytes());
    }
}

fn print_peeks(core: &FamicomCore, peeks: &[PeekSpec]) {
    for spec in peeks {
        let mut buf = Vec::with_capacity(spec.len);
        for i in 0..spec.len {
            buf.push(core.peek_cpu(spec.addr.wrapping_add(i as u16)));
        }
        Console::write_line(&format!(
            "peek[{}:{}]={}",
            format_hex_u16(spec.addr.raw()),
            spec.len,
            format_hex_bytes(&buf)
        ));
    }
}

fn run_inspect(rom_path: &PathBuf) -> FcResult<()> {
    let bytes = load_rom_bytes(rom_path)?;
    let parsed = ParsedInesImage::parse(&bytes)?;
    let header = parsed.header;
    let supported = header.mapper_id.is_supported();
    let prg_crc32 = RomBank::from_slice(parsed.prg_rom).crc32();
    let chr_crc32 = dotrs::System::IO::Hashing::Crc32::hash_to_u32(parsed.chr_rom);

    Console::write_line(&format!("format={}", header.format.as_str()));
    Console::write_line(&format!("mapper={}", header.mapper_id.raw()));
    Console::write_line(&format!("mapper_name={}", header.mapper_id.mapper_name()));
    Console::write_line(&format!("mapper_supported={supported}"));
    Console::write_line(&format!("mirroring={}", header.mirroring.as_str()));
    Console::write_line(&format!("battery={}", header.has_battery));
    Console::write_line(&format!("trainer={}", header.has_trainer));
    Console::write_line(&format!("prg_rom_bytes={}", header.prg_rom_bytes));
    Console::write_line(&format!("chr_rom_bytes={}", header.chr_rom_bytes));
    Console::write_line(&format!("chr_ram_bytes={}", header.chr_ram_bytes));
    Console::write_line(&format!("prg_crc32={}", format_hex_u32(prg_crc32)));
    Console::write_line(&format!("chr_crc32={}", format_hex_u32(chr_crc32)));

    if supported {
        let mut cart = Cartridge::from_ines_bytes(&bytes)?;
        let nmi_lo = cart.cpu_read(CpuAddr::NMI_VECTOR).unwrap_or(0);
        let nmi_hi = cart
            .cpu_read(CpuAddr::NMI_VECTOR.wrapping_add(1))
            .unwrap_or(0);
        let rst_lo = cart.cpu_read(CpuAddr::RESET_VECTOR).unwrap_or(0);
        let rst_hi = cart
            .cpu_read(CpuAddr::RESET_VECTOR.wrapping_add(1))
            .unwrap_or(0);
        let irq_lo = cart.cpu_read(CpuAddr::IRQ_VECTOR).unwrap_or(0);
        let irq_hi = cart
            .cpu_read(CpuAddr::IRQ_VECTOR.wrapping_add(1))
            .unwrap_or(0);
        Console::write_line(&format!(
            "vector_nmi={}",
            format_hex_u16(CpuAddr::from_le_bytes(nmi_lo, nmi_hi).raw())
        ));
        Console::write_line(&format!(
            "vector_reset={}",
            format_hex_u16(CpuAddr::from_le_bytes(rst_lo, rst_hi).raw())
        ));
        Console::write_line(&format!(
            "vector_irq={}",
            format_hex_u16(CpuAddr::from_le_bytes(irq_lo, irq_hi).raw())
        ));
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn run_headless(
    rom_path: &PathBuf,
    frames: u32,
    input_p1: &InputScript,
    input_p2: &InputScript,
    out_ppm: Option<&PathBuf>,
    wav_path: Option<&PathBuf>,
    sram_path: Option<&PathBuf>,
    load_state_path: Option<&PathBuf>,
    save_state_path: Option<&PathBuf>,
    ascii: bool,
    peeks: &[PeekSpec],
) -> FcResult<()> {
    let bytes = load_rom_bytes(rom_path)?;
    let mut core = FamicomCore::from_ines_bytes(&bytes)?;
    core.set_record_audio(true);

    if let Some(sp) = sram_path {
        load_sram_if_exists(&mut core, sp)?;
    }
    if let Some(lp) = load_state_path {
        let snap = load_state_bytes(lp)?;
        core.load_state(&snap)?;
        core.set_record_audio(true);
    }

    let mut completed = 0u32;
    for _ in 0..frames {
        let frame_idx = core.ppu().frame_count();
        core.set_pad1(input_p1.buttons_for_frame(frame_idx));
        core.set_pad2(input_p2.buttons_for_frame(frame_idx));
        match core.step_frame() {
            FrameOutcome::FrameCompleted { .. } => {
                completed = completed.saturating_add(1);
            }
            FrameOutcome::CpuHalted { .. } => break,
            FrameOutcome::QuotaExceeded { .. } => return Err(FcError::QuotaExceeded),
        }
    }

    if let Some(save_p) = save_state_path {
        let snap = core.save_state();
        File::write_atomic(save_p, &snap).map_err(|_| FcError::IoError)?;
    }
    if let Some(sp) = sram_path {
        File::write_atomic(sp, core.sram_bytes()).map_err(|_| FcError::IoError)?;
    }
    if let Some(ppm_p) = out_ppm {
        let ppm = core.frame_buffer().encode_ppm_p6();
        File::write_atomic(ppm_p, &ppm).map_err(|_| FcError::IoError)?;
    }
    if let Some(wav_p) = wav_path {
        let wav = encode_riff_wav(core.audio_samples());
        File::write_atomic(wav_p, &wav).map_err(|_| FcError::IoError)?;
    }

    Console::write_line(&format!("mapper={}", core.mapper_id().raw()));
    Console::write_line(&format!("mirroring={}", core.mirroring().as_str()));
    Console::write_line(&format!("frames={completed}"));
    Console::write_line(&format!("cpu_cycles={}", core.cpu().cycles().raw()));
    Console::write_line(&format!("cpu_state={}", core.cpu().run_state().as_str()));
    Console::write_line(&format!("ppu_scanline={}", core.ppu().scanline()));
    Console::write_line(&format!("ppu_dot={}", core.ppu().dot()));
    Console::write_line(&format!(
        "frame_rgb_crc32={}",
        format_hex_u32(core.frame_buffer().rgb_crc32())
    ));
    Console::write_line(&format!("audio_samples={}", core.audio_samples().len()));
    Console::write_line(&format!(
        "audio_pcm_crc32={}",
        format_hex_u32(pcm_crc32(core.audio_samples()))
    ));
    Console::write_line(&format!("sram_crc32={}", format_hex_u32(core.sram_crc32())));
    print_peeks(&core, peeks);

    if ascii {
        Console::write_line("ascii_screen:");
        Console::write_line(&core.frame_buffer().render_plain_ascii());
    }
    Ok(())
}

fn run_trace(
    rom_path: &PathBuf,
    pc_override: Option<CpuAddr>,
    max_steps: u64,
    max_cycles: Option<u64>,
    quiet: bool,
    events_only: bool,
    peeks: &[PeekSpec],
) -> FcResult<()> {
    let bytes = load_rom_bytes(rom_path)?;
    let mut core = FamicomCore::from_ines_bytes(&bytes)?;
    core.set_record_audio(false);
    core.set_event_log_enabled(events_only);
    if let Some(pc) = pc_override {
        core.set_pc(pc);
    }

    let mut steps = 0u64;
    let stop_reason = loop {
        if let CpuRunState::Halted { opcode, pc } = core.cpu().run_state() {
            break StopReason::Halted { opcode, pc };
        }
        if steps >= max_steps {
            break StopReason::StepLimitReached;
        }
        if let Some(limit) = max_cycles
            && core.cpu().cycles().raw() >= limit
        {
            break StopReason::CycleLimitReached;
        }
        if !quiet && !events_only {
            Console::write_line(&format_trace_line(&core));
        }
        let _ = core.step_instruction();
        if events_only {
            for ev in core.drain_events() {
                Console::write_line(&format_trace_event(&ev));
            }
        }
        steps = steps.saturating_add(1);
    };

    let regs = core.cpu().registers();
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
    Console::write_line(&format!("cycles={}", core.cpu().cycles().raw()));
    Console::write_line(&format!("final_pc={}", format_hex_u16(regs.pc.raw())));
    Console::write_line(&format!("final_a={}", format_hex_u8(regs.a)));
    Console::write_line(&format!("final_x={}", format_hex_u8(regs.x)));
    Console::write_line(&format!("final_y={}", format_hex_u8(regs.y)));
    Console::write_line(&format!("final_p={}", format_hex_u8(regs.p.raw())));
    Console::write_line(&format!("final_sp={}", format_hex_u8(regs.sp)));
    print_peeks(&core, peeks);
    Ok(())
}

fn run_selftest() -> FcResult<()> {
    let mut report = run_core_selftests()?;
    report.passed_suites.push(run_cui_renderer_selftest()?);
    for name in &report.passed_suites {
        Console::write_line(&format!("PASS: {name}"));
    }
    Console::write_line(&format!(
        "selftest=PASS total={}",
        report.passed_suites.len()
    ));
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn run_play(
    rom_path: &PathBuf,
    initial_scale: DisplayScale,
    frameskip: FrameSkipPolicy,
    hold_frames: u8,
    sram_path: Option<&PathBuf>,
    state_path: Option<&PathBuf>,
    wav_path: Option<&PathBuf>,
    max_frames: Option<u32>,
) -> FcResult<()> {
    if !Console::is_terminal() {
        return Err(FcError::NonInteractiveTerminal);
    }

    let bytes = load_rom_bytes(rom_path)?;
    let mut core = FamicomCore::from_ines_bytes(&bytes)?;
    core.set_record_audio(wav_path.is_some());

    let default_sram_path = rom_path.with_extension("sav");
    if let Some(p) = sram_path {
        load_sram_if_exists(&mut core, p)?;
    } else if core.has_battery() {
        load_sram_if_exists(&mut core, &default_sram_path)?;
    }

    let _ = ShutdownSignal::install();
    let _raw_guard = Console::enable_raw_mode().map_err(|_| FcError::IoError)?;
    let _term_guard = TerminalGuard::enter();

    let mut renderer = CuiRenderer::new(initial_scale);
    let mut latch = ButtonHoldLatch::new(hold_frames);
    let mut quick_slot: Option<Vec<u8>> = None;
    let mut paused = false;
    let mut status_msg = String::from("READY");
    let mut rendered_frames = 0u64;
    let mut skipped_streak = 0u8;
    let sw = Stopwatch::start_new();
    let mut next_deadline_us = sw.elapsed_micros();

    while !ShutdownSignal::is_requested() {
        let mut quit = false;
        while let Ok(Some(ev)) = Console::try_read_key() {
            match map_key_event(ev) {
                Some(KeyAction::PadPress(btn)) => latch.press(btn),
                Some(KeyAction::QuickSave) => {
                    let snap = core.save_state();
                    if let Some(sp) = state_path {
                        if File::write_atomic(sp, &snap).is_ok() {
                            status_msg = String::from("STATE SAVED (FILE)");
                        } else {
                            status_msg = String::from("STATE SAVE ERR");
                        }
                    } else {
                        status_msg = String::from("STATE SAVED");
                    }
                    quick_slot = Some(snap);
                }
                Some(KeyAction::QuickLoad) => {
                    let loaded = if let Some(ref snap) = quick_slot {
                        core.load_state(snap).is_ok()
                    } else if let Some(sp) = state_path
                        && let Ok(snap) = load_state_bytes(sp)
                    {
                        core.load_state(&snap).is_ok()
                    } else {
                        false
                    };
                    if loaded {
                        core.set_record_audio(wav_path.is_some());
                        renderer.request_full_redraw();
                        status_msg = String::from("STATE LOADED");
                    } else {
                        status_msg = String::from("STATE LOAD ERR");
                    }
                }
                Some(KeyAction::CycleScale) => {
                    let next = renderer.cycle_scale();
                    status_msg = format!("SCALE {}", next.label());
                }
                Some(KeyAction::TogglePause) => {
                    paused = !paused;
                    status_msg = if paused {
                        String::from("PAUSED")
                    } else {
                        String::from("RUN")
                    };
                }
                Some(KeyAction::SoftReset) => {
                    core.soft_reset();
                    latch.clear();
                    status_msg = String::from("RESET");
                }
                Some(KeyAction::Quit) => {
                    quit = true;
                    break;
                }
                None => {}
            }
        }
        if quit {
            break;
        }

        if !paused {
            core.set_pad1(latch.sample_and_decay());
            match core.step_frame() {
                FrameOutcome::FrameCompleted { .. } => {
                    rendered_frames = rendered_frames.saturating_add(1);
                }
                FrameOutcome::CpuHalted { .. } => {
                    status_msg = String::from("CPU HALTED");
                    paused = true;
                }
                FrameOutcome::QuotaExceeded { .. } => {
                    status_msg = String::from("FRAME QUOTA");
                    paused = true;
                }
            }
        }

        let now_us = sw.elapsed_micros();
        let should_draw = match frameskip {
            FrameSkipPolicy::Auto => {
                if now_us > next_deadline_us && skipped_streak < FramePacer::MAX_AUTO_SKIP {
                    skipped_streak = skipped_streak.saturating_add(1);
                    false
                } else {
                    skipped_streak = 0;
                    true
                }
            }
            FrameSkipPolicy::Fixed(n) => {
                if skipped_streak < n {
                    skipped_streak = skipped_streak.saturating_add(1);
                    false
                } else {
                    skipped_streak = 0;
                    true
                }
            }
        };

        if should_draw {
            let hud = format!(
                " dotrs-fc-cui [{}] M{} F={} CYC={} {} | F:Scale [/]:State P:Pause R:Reset Q:Quit",
                renderer.scale().label(),
                core.mapper_id().raw(),
                rendered_frames,
                core.cpu().cycles().raw(),
                status_msg
            );
            let output = renderer.render_frame_with_hud(core.frame_buffer(), &hud);
            Console::write(output);
            let _ = Console::flush();
        }

        if let Some(limit) = max_frames
            && rendered_frames >= limit as u64
        {
            break;
        }

        next_deadline_us = next_deadline_us.saturating_add(FramePacer::NTSC_FRAME_MICROS);
        let after_us = sw.elapsed_micros();
        let remaining_us = next_deadline_us.saturating_sub(after_us);
        if remaining_us > 0 {
            sleep(TimeSpan::from_micros(remaining_us));
        } else if after_us.saturating_sub(next_deadline_us) > FramePacer::MAX_CATCHUP_LAG_MICROS {
            next_deadline_us = after_us;
        }
    }

    save_sram_if_needed(&core, sram_path, &default_sram_path);
    if let Some(wav_p) = wav_path {
        let wav = encode_riff_wav(core.audio_samples());
        let _ = File::write_atomic(wav_p, &wav);
    }
    Ok(())
}

pub fn dispatch(raw_args: &[String]) -> FcResult<()> {
    if raw_args.is_empty() {
        Console::write_error(help_text());
        return Err(FcError::InvalidArgument);
    }
    match parse_cli(raw_args)? {
        CliCommand::Help => {
            Console::write(help_text());
            Ok(())
        }
        CliCommand::Play {
            rom_path,
            scale,
            frameskip,
            hold_frames,
            sram_path,
            state_path,
            wav_path,
            max_frames,
        } => run_play(
            &rom_path,
            scale,
            frameskip,
            hold_frames,
            sram_path.as_ref(),
            state_path.as_ref(),
            wav_path.as_ref(),
            max_frames,
        ),
        CliCommand::Run {
            rom_path,
            frames,
            input_p1,
            input_p2,
            out_ppm,
            wav_path,
            sram_path,
            load_state_path,
            save_state_path,
            ascii,
            peeks,
        } => run_headless(
            &rom_path,
            frames,
            &input_p1,
            &input_p2,
            out_ppm.as_ref(),
            wav_path.as_ref(),
            sram_path.as_ref(),
            load_state_path.as_ref(),
            save_state_path.as_ref(),
            ascii,
            &peeks,
        ),
        CliCommand::Inspect { rom_path } => run_inspect(&rom_path),
        CliCommand::Trace {
            rom_path,
            pc_override,
            max_steps,
            max_cycles,
            quiet,
            events_only,
            peeks,
        } => run_trace(
            &rom_path,
            pc_override,
            max_steps,
            max_cycles,
            quiet,
            events_only,
            &peeks,
        ),
        CliCommand::Selftest => run_selftest(),
    }
}
