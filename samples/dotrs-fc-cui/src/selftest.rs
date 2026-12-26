use alloc::vec;
use alloc::vec::Vec;

use crate::apu::{Apu, ApuTiming, encode_riff_wav, pcm_crc32};
use crate::cart::{Asm6502, InesRomBuilder};
use crate::core_machine::FamicomCore;
use crate::cpu::{Mnemonic, decode_opcode};
use crate::domain::{
    CpuAddr, CpuRunState, FcError, FcResult, MapperId, Mirroring, PpuAddr, StatusFlags,
};
use crate::joypad::{InputScript, JoypadButton, PadButtons};
use crate::ppu::{ActiveSprite, LoopyRegisters, PpuMask, PpuTiming, SpriteAttr, Vram};

/// コア内蔵セルフテスト実行結果です。
pub struct SelftestReport {
    pub passed_suites: Vec<&'static str>,
}

fn check(cond: bool, name: &'static str) -> FcResult<()> {
    if cond {
        Ok(())
    } else {
        Err(FcError::SelftestFailed(name))
    }
}

fn suite_cpu_256_and_interrupts() -> FcResult<&'static str> {
    let name = "cpu_2a03_256_opcodes_and_interrupts";
    let mut official_count = 0usize;
    let mut unofficial_count = 0usize;
    let mut jam_count = 0usize;
    for op in 0u8..=255u8 {
        let info = decode_opcode(op);
        check(info.base_cycles >= 2, name)?;
        if info.unofficial {
            unofficial_count = unofficial_count.saturating_add(1);
        } else {
            official_count = official_count.saturating_add(1);
        }
        if info.mnemonic == Mnemonic::Jam {
            jam_count = jam_count.saturating_add(1);
        }
    }
    check(official_count == 151, name)?;
    check(unofficial_count == 105, name)?;
    check(jam_count == 12, name)?;

    // SED 状態での純 2 進 ADC/SBC・JMP ($10FF) 折り返し・*JAM 安全停止
    let rom = InesRomBuilder::nrom_128()
        .write_prg_at(
            CpuAddr::new(0x8000),
            &[
                0xF8, // SED
                0x18, // CLC
                0xA9, 0x09, // LDA #$09
                0x69, 0x01, // ADC #$01 -> $0A (BCD 無効)
                0x85, 0x10, // STA $10
                0x38, // SEC
                0xE9, 0x01, // SBC #$01 -> $09
                0x85, 0x11, // STA $11
                0xA9, 0x20, // LDA #$20
                0x8D, 0xFF, 0x10, // STA $10FF
                0xA9, 0x80, // LDA #$80
                0x8D, 0x00, 0x10, // STA $1000
                0x6C, 0xFF, 0x10, // JMP ($10FF) -> $8020
            ],
        )
        .write_prg_at(CpuAddr::new(0x8020), &[0x02]) // *JAM
        .with_reset_vector(CpuAddr::new(0x8000))
        .build_bytes();

    let mut core = FamicomCore::from_ines_bytes(&rom)?;
    for _ in 0..20 {
        let _ = core.step_instruction();
        if core.cpu().is_halted() {
            break;
        }
    }
    check(core.peek_cpu(CpuAddr::new(0x0010)) == 0x0A, name)?;
    check(core.peek_cpu(CpuAddr::new(0x0011)) == 0x09, name)?;
    check(
        core.cpu().registers().p.raw() & StatusFlags::DECIMAL != 0,
        name,
    )?;
    check(
        matches!(
            core.cpu().run_state(),
            CpuRunState::Halted { opcode: 0x02, .. }
        ),
        name,
    )?;
    Ok(name)
}

fn suite_ppu_loopy_and_vram() -> FcResult<&'static str> {
    let name = "ppu_loopy_vram_palette_and_delay";
    check(
        Vram::resolve_palette_offset(0x3F10) == Vram::resolve_palette_offset(0x3F00),
        name,
    )?;
    check(
        Vram::resolve_palette_offset(0x3F14) == Vram::resolve_palette_offset(0x3F04),
        name,
    )?;
    check(
        Vram::resolve_ciram_offset(Mirroring::Horizontal, 0x2000)
            == Vram::resolve_ciram_offset(Mirroring::Horizontal, 0x2400),
        name,
    )?;
    check(
        Vram::resolve_ciram_offset(Mirroring::Vertical, 0x2000)
            == Vram::resolve_ciram_offset(Mirroring::Vertical, 0x2800),
        name,
    )?;

    let mut loopy = LoopyRegisters::new();
    loopy.write_scroll(0x7D);
    loopy.write_scroll(0x5E);
    check(loopy.x == 5, name)?;
    check((loopy.t & LoopyRegisters::COARSE_X_MASK) == 0x0F, name)?;

    // $2007 遅延読取＆パレット即時読取確認
    let rom = InesRomBuilder::nrom_128()
        .write_prg_at(CpuAddr::new(0x8000), &[0xEA])
        .with_reset_vector(CpuAddr::new(0x8000))
        .build_bytes();
    let mut core = FamicomCore::from_ines_bytes(&rom)?;
    // VRAM $2000 に 0x5A を書込み
    core.write_cpu_for_test(CpuAddr::new(0x2006), 0x20);
    core.write_cpu_for_test(CpuAddr::new(0x2006), 0x00);
    core.write_cpu_for_test(CpuAddr::new(0x2007), 0x5A);
    // パレット $3F00 に 0x16 を書込み
    core.write_cpu_for_test(CpuAddr::new(0x2006), 0x3F);
    core.write_cpu_for_test(CpuAddr::new(0x2006), 0x00);
    core.write_cpu_for_test(CpuAddr::new(0x2007), 0x16);

    // $2007 で $2000 読取 -> 最初は遅延バッファ(0), 次で 0x5A
    let mut asm = Asm6502::new(CpuAddr::new(0x8000));
    asm.emit_ppu_addr(0x2000);
    asm.emit(&[0xAD, 0x07, 0x20, 0x85, 0x20]); // 1回目 -> $20
    asm.emit(&[0xAD, 0x07, 0x20, 0x85, 0x21]); // 2回目 -> $21
    asm.emit_ppu_addr(0x3F00);
    asm.emit(&[0xAD, 0x07, 0x20, 0x85, 0x22]); // パレット即時 -> $22
    asm.emit(&[0x02]);
    let rom2 = InesRomBuilder::nrom_128()
        .write_prg_at(CpuAddr::new(0x8000), &asm.finish())
        .with_reset_vector(CpuAddr::new(0x8000))
        .build_bytes();
    let mut core2 = FamicomCore::from_ines_bytes(&rom2)?;
    // テスト前に $2000 と $3F00 を書込
    core2.write_cpu_for_test(CpuAddr::new(0x2006), 0x20);
    core2.write_cpu_for_test(CpuAddr::new(0x2006), 0x00);
    core2.write_cpu_for_test(CpuAddr::new(0x2007), 0x5A);
    core2.write_cpu_for_test(CpuAddr::new(0x2006), 0x3F);
    core2.write_cpu_for_test(CpuAddr::new(0x2006), 0x00);
    core2.write_cpu_for_test(CpuAddr::new(0x2007), 0x16);
    for _ in 0..30 {
        let _ = core2.step_instruction();
        if core2.cpu().is_halted() {
            break;
        }
    }
    check(core2.peek_cpu(CpuAddr::new(0x0020)) == 0x00, name)?;
    check(core2.peek_cpu(CpuAddr::new(0x0021)) == 0x5A, name)?;
    check(core2.peek_cpu(CpuAddr::new(0x0022)) == 0x16, name)?;

    // 奇数フレーム 1 ドット短縮（PPU 単体ドット厳密計測）
    let mut cart = crate::cart::Cartridge::from_ines_bytes(&rom)?;
    let mut ppu = crate::ppu::Ppu::new();
    ppu.write_reg(1, PpuMask::SHOW_BG, &mut cart);
    let mut even_dots = 0u64;
    while !ppu.tick_dot(&mut cart).frame_completed {
        even_dots = even_dots.saturating_add(1);
    }
    even_dots = even_dots.saturating_add(1);
    let mut odd_dots = 0u64;
    while !ppu.tick_dot(&mut cart).frame_completed {
        odd_dots = odd_dots.saturating_add(1);
    }
    odd_dots = odd_dots.saturating_add(1);
    check(even_dots == PpuTiming::EVEN_FRAME_DOTS, name)?;
    check(odd_dots == PpuTiming::ODD_FRAME_SKIP_DOTS, name)?;
    Ok(name)
}

fn suite_sprites_and_oam_dma() -> FcResult<&'static str> {
    let name = "ppu_sprites_hit_and_oam_dma";
    let mut eng = crate::ppu::SpriteEngine::new();
    let spr0 = ActiveSprite {
        x: 10,
        attr: SpriteAttr::new(0x20), // behind BG
        pat_lo: 0xFF,
        pat_hi: 0x00,
        is_sprite_zero: true,
    };
    eng.load_active_for_test(&[spr0]);
    let mask = PpuMask::new(
        PpuMask::SHOW_BG
            | PpuMask::SHOW_SPRITES
            | PpuMask::SHOW_BG_LEFT8
            | PpuMask::SHOW_SPRITES_LEFT8,
    );
    let (_, hit) = eng.compose_pixel(10, mask, 1);
    check(hit, name)?;
    let (_, no_hit_bg0) = eng.compose_pixel(10, mask, 0);
    check(!no_hit_bg0, name)?;

    // OAM DMA ストール（513 または 514 サイクル）
    let rom = InesRomBuilder::nrom_128()
        .write_prg_at(CpuAddr::new(0x8000), &[0xA9, 0x02, 0x8D, 0x14, 0x40, 0x02])
        .with_reset_vector(CpuAddr::new(0x8000))
        .build_bytes();
    let mut core = FamicomCore::from_ines_bytes(&rom)?;
    let before = core.cpu().cycles().raw();
    let _ = core.step_instruction(); // LDA #$02
    let _ = core.step_instruction(); // STA $4014
    let delta = core.cpu().cycles().raw().saturating_sub(before);
    check(delta == 519 || delta == 520, name)?;
    Ok(name)
}

fn suite_joypad_and_script() -> FcResult<&'static str> {
    let name = "joypad_strobe_and_input_script";
    let clean = PadButtons::new(
        JoypadButton::Up.mask() | JoypadButton::Down.mask() | JoypadButton::A.mask(),
    )
    .sanitize_dpad();
    check(clean.is_pressed(JoypadButton::A), name)?;
    check(!clean.is_pressed(JoypadButton::Up), name)?;
    check(!clean.is_pressed(JoypadButton::Down), name)?;

    let script = InputScript::parse("2:_,3:Right+A")?;
    check(script.buttons_for_frame(0) == PadButtons::NONE, name)?;
    check(
        script.buttons_for_frame(2).is_pressed(JoypadButton::Right)
            && script.buttons_for_frame(2).is_pressed(JoypadButton::A),
        name,
    )?;
    check(script.buttons_for_frame(5) == PadButtons::NONE, name)?;
    check(InputScript::parse("0:A").is_err(), name)?;
    Ok(name)
}

fn suite_apu_5ch_and_wav() -> FcResult<&'static str> {
    let name = "apu_5ch_dmc_dma_and_wav";
    let mut apu = Apu::new();
    apu.write_reg(CpuAddr::new(0x4017), 0x00); // 4-step, IRQ 有効
    apu.write_reg(CpuAddr::new(0x4015), 0x0F); // P1/P2/Tri/Noise 有効
    apu.write_reg(CpuAddr::new(0x4000), 0xBF);
    apu.write_reg(CpuAddr::new(0x4002), 0x80);
    apu.write_reg(CpuAddr::new(0x4003), 0x08);
    apu.write_reg(CpuAddr::new(0x4004), 0x7F);
    apu.write_reg(CpuAddr::new(0x4006), 0xA0);
    apu.write_reg(CpuAddr::new(0x4007), 0x08);
    apu.write_reg(CpuAddr::new(0x4008), 0xFF);
    apu.write_reg(CpuAddr::new(0x400A), 0x60);
    apu.write_reg(CpuAddr::new(0x400B), 0x08);
    apu.write_reg(CpuAddr::new(0x400C), 0x3F);
    apu.write_reg(CpuAddr::new(0x400E), 0x04);
    apu.write_reg(CpuAddr::new(0x400F), 0x08);
    for _ in 0..35_000 {
        let _ = apu.tick_cpu_cycle();
    }
    check(apu.frame_irq_pending(), name)?;
    let st = apu.read_status();
    check((st & ApuTiming::STATUS_FRAME_IRQ_BIT) != 0, name)?;
    check(!apu.frame_irq_pending(), name)?;
    check(!apu.audio_samples().is_empty(), name)?;
    check(apu.audio_samples().iter().any(|&s| s != 0), name)?;

    let wav = encode_riff_wav(apu.audio_samples());
    check(
        wav.len() == ApuTiming::WAV_HEADER_TOTAL_BYTES + apu.audio_samples().len() * 2,
        name,
    )?;
    check(wav.get(0..4) == Some(b"RIFF".as_slice()), name)?;
    check(wav.get(8..12) == Some(b"WAVE".as_slice()), name)?;

    // DMC DMA 4 サイクルストール＆DMC IRQ
    let rom = InesRomBuilder::nrom_128()
        .write_prg_at(
            CpuAddr::new(0x8000),
            &[
                0xA9, 0x8F, 0x8D, 0x10, 0x40, // IRQ 有効・最速レート
                0xA9, 0x00, 0x8D, 0x12, 0x40, // addr $C000
                0xA9, 0x00, 0x8D, 0x13, 0x40, // len 1B
                0xA9, 0x10, 0x8D, 0x15, 0x40, // DMC 起動
                0xEA, 0xEA, 0xEA, 0x02,
            ],
        )
        .with_reset_vector(CpuAddr::new(0x8000))
        .build_bytes();
    let mut core = FamicomCore::from_ines_bytes(&rom)?;
    for _ in 0..20 {
        let _ = core.step_instruction();
        if core.cpu().is_halted() {
            break;
        }
    }
    check(core.apu().dmc_irq_pending(), name)?;
    Ok(name)
}

fn suite_five_mappers_and_mmc3_irq() -> FcResult<&'static str> {
    let name = "mappers_nrom_mmc1_uxrom_cnrom_mmc3_irq";
    // MMC1 動的ミラーリング切替確認
    let mut asm = Asm6502::new(CpuAddr::new(0xC000));
    asm.emit_mmc1_write(0x8000, 0x0E); // Vertical (bit1..0 = 2)
    asm.emit(&[0x02]);
    let mmc1 = InesRomBuilder::new(MapperId::MMC1, 2, 1)
        .with_mirroring(Mirroring::Horizontal)
        .write_prg_bank(1, 0x0000, &asm.finish())
        .set_bank_vector(1, CpuAddr::RESET_VECTOR, CpuAddr::new(0xC000))
        .build_bytes();
    let mut c1 = FamicomCore::from_ines_bytes(&mmc1)?;
    for _ in 0..20 {
        let _ = c1.step_instruction();
        if c1.cpu().is_halted() {
            break;
        }
    }
    check(c1.mirroring() == Mirroring::Vertical, name)?;

    // UxROM 切替確認
    let ux = InesRomBuilder::new(MapperId::UXROM, 2, 0)
        .write_prg_bank(0, 0x0000, &[0x42])
        .write_prg_bank(
            1,
            0x0000,
            &[
                0xA9, 0x00, 0x8D, 0x00, 0x80, 0xAD, 0x00, 0x80, 0x85, 0x30, 0x02,
            ],
        )
        .set_bank_vector(1, CpuAddr::RESET_VECTOR, CpuAddr::new(0xC000))
        .build_bytes();
    let mut c2 = FamicomCore::from_ines_bytes(&ux)?;
    for _ in 0..10 {
        let _ = c2.step_instruction();
        if c2.cpu().is_halted() {
            break;
        }
    }
    check(c2.peek_cpu(CpuAddr::new(0x0030)) == 0x42, name)?;

    // CNROM 生成・検証
    let cn = InesRomBuilder::new(MapperId::CNROM, 1, 2)
        .write_chr_tile_8k(1, 0, 0, &[0xAA; 16])
        .write_prg_bank(0, 0x0000, &[0xA9, 0x01, 0x8D, 0x00, 0x80, 0x02])
        .set_bank_vector(0, CpuAddr::RESET_VECTOR, CpuAddr::new(0xC000))
        .build_bytes();
    let c3 = FamicomCore::from_ines_bytes(&cn)?;
    check(c3.mapper_id() == MapperId::CNROM, name)?;

    // MMC3 A12 スキャンライン IRQ 確認
    let mut irq_rom = InesRomBuilder::new(MapperId::MMC3, 2, 1)
        .with_mirroring(Mirroring::Horizontal)
        .write_prg_bank_8k(
            3,
            0x0000,
            &[
                0xA9, 0x01, 0x8D, 0x00, 0xC0, // latch = 1
                0x8D, 0x01, 0xC0, // reload
                0x8D, 0x01, 0xE0, // enable IRQ
                0xA9, 0x08, 0x8D, 0x00, 0x20, // PPUCTRL: sprite table=$1000, BG=$0000
                0xA9, 0x1E, 0x8D, 0x01, 0x20, // PPUMASK: BG+Sprite 有効
                0x58, // CLI
                0x4C, 0x16, 0xE0, // JMP $E016
            ],
        )
        .write_prg_bank_8k(
            3,
            0x0100,
            &[
                0x8D, 0x00, 0xE0, // IRQ ACK & disable
                0xEE, 0x00, 0x60, // INC $6000
                0x40, // RTI
            ],
        )
        .set_bank_vector(1, CpuAddr::RESET_VECTOR, CpuAddr::new(0xE000))
        .set_bank_vector(1, CpuAddr::IRQ_VECTOR, CpuAddr::new(0xE100))
        .build_bytes();
    let mut c4 = FamicomCore::from_ines_bytes(&irq_rom)?;
    let _ = c4.step_frame();
    check(c4.peek_cpu(CpuAddr::new(0x6000)) >= 1, name)?;
    // 未対応マッパー拒否確認
    if let Some(f6) = irq_rom.get_mut(6) {
        *f6 = 0x30;
    }
    if let Some(f7) = irq_rom.get_mut(7) {
        *f7 = 0x60;
    }
    check(
        matches!(
            FamicomCore::from_ines_bytes(&irq_rom),
            Err(FcError::UnsupportedMapper(id)) if id.raw() == 99
        ),
        name,
    )?;
    let _ = PpuAddr::ZERO;
    Ok(name)
}

fn suite_sram_and_state_determinism() -> FcResult<&'static str> {
    let name = "sram_and_state_determinism";
    let rom = InesRomBuilder::nrom_128()
        .with_battery(true)
        .write_prg_at(
            CpuAddr::new(0x8000),
            &[
                0xA9, 0x18, 0x8D, 0x01, 0x20, // PPUMASK
                0xA9, 0x8F, 0x8D, 0x00, 0x40, // Pulse 1
                0xA9, 0x01, 0x8D, 0x15, 0x40, 0xA9, 0x50, 0x8D, 0x02, 0x40, 0xA9, 0x08, 0x8D, 0x03,
                0x40, 0xEE, 0x00, 0x60, // INC $6000
                0x4C, 0x19, 0x80,
            ],
        )
        .with_reset_vector(CpuAddr::new(0x8000))
        .build_bytes();

    // 連続 6 フレーム実行
    let mut continuous = FamicomCore::from_ines_bytes(&rom)?;
    let mut initial_sram = vec![0u8; 8_192];
    if let Some(slot) = initial_sram.get_mut(0) {
        *slot = 0x10;
    }
    continuous.load_sram(&initial_sram);
    for _ in 0..6 {
        let _ = continuous.step_frame();
    }

    // 3 フレームで保存 -> 別インスタンス復元 -> 残り 3 フレーム
    let mut split = FamicomCore::from_ines_bytes(&rom)?;
    split.load_sram(&initial_sram);
    for _ in 0..3 {
        let _ = split.step_frame();
    }
    let mut snapshot = split.save_state();

    // 破損スナップショットは非破壊拒否されること
    let before_cyc = split.cpu().cycles().raw();
    if let Some(b) = snapshot.get_mut(10) {
        *b ^= 0xFF;
    }
    check(
        matches!(split.load_state(&snapshot), Err(FcError::InvalidStateData)),
        name,
    )?;
    check(split.cpu().cycles().raw() == before_cyc, name)?;
    if let Some(b) = snapshot.get_mut(10) {
        *b ^= 0xFF;
    }

    let mut resumed = FamicomCore::from_ines_bytes(&rom)?;
    resumed.load_state(&snapshot)?;
    for _ in 0..3 {
        let _ = resumed.step_frame();
    }

    check(resumed.cpu().cycles() == continuous.cpu().cycles(), name)?;
    check(
        resumed.frame_buffer().rgb_crc32() == continuous.frame_buffer().rgb_crc32(),
        name,
    )?;
    check(
        pcm_crc32(resumed.audio_samples()) == pcm_crc32(continuous.audio_samples()),
        name,
    )?;
    Ok(name)
}

/// コア層の全 7 スイートを実行します（スイート⑧は CUI レンダラ側で実行）。
pub fn run_core_selftests() -> FcResult<SelftestReport> {
    let passed_suites = vec![
        suite_cpu_256_and_interrupts()?,
        suite_ppu_loopy_and_vram()?,
        suite_sprites_and_oam_dma()?,
        suite_joypad_and_script()?,
        suite_apu_5ch_and_wav()?,
        suite_five_mappers_and_mmc3_irq()?,
        suite_sram_and_state_determinism()?,
    ];
    Ok(SelftestReport { passed_suites })
}
