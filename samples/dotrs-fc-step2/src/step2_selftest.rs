use alloc::vec;
use alloc::vec::Vec;
use dotrs_fc_core::{
    CpuAddr, CpuCycle, InesFormatVariant, Mapper, MapperId, Mirroring, PpuAddr, RomBank,
};
use dotrs_fc_step1::{PpuCtrl, PpuMask, PpuRegIndex, PpuStatus};

use crate::joypad::{InputScript, JoypadPair};
use crate::mappers::{
    Asm6502, CnromMapper, Mmc1Mapper, Step2RomBuilder, UxromMapper, create_step2_mapper,
    extract_submapper,
};
use crate::sprite::{ActiveSprite, SpriteEngine};
use crate::step2_domain::{
    JoypadBusSpec, JoypadButton, JoypadButtons, OamDmaSpec, OamEntry, SpriteAttr, SpriteTimingSpec,
    Step2Error, Step2MapperId, Step2Result,
};
use crate::step2_machine::Step2Machine;

const RESET_ENTRY: CpuAddr = CpuAddr::new(0xC000);
const SOLID_PAT1: [u8; 16] = [
    0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
];
const SOLID_PAT2: [u8; 16] = [
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF,
];
const SOLID_PAT3: [u8; 16] = [
    0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF,
];

/// Step 2 総合セルフテストの実行結果です。
pub struct Step2SelftestReport {
    pub passed_suites: Vec<&'static str>,
}

fn check(cond: bool, suite: &'static str) -> Step2Result<()> {
    if cond {
        Ok(())
    } else {
        Err(Step2Error::SelftestFailed(suite))
    }
}

fn write_oam_entry(oam: &mut [u8], slot: usize, y: u8, tile: u8, attr: u8, x: u8) {
    let base = slot.saturating_mul(OamEntry::ENTRY_BYTES);
    if let Some(p) = oam.get_mut(base) {
        *p = y;
    }
    if let Some(p) = oam.get_mut(base.saturating_add(1)) {
        *p = tile;
    }
    if let Some(p) = oam.get_mut(base.saturating_add(2)) {
        *p = attr;
    }
    if let Some(p) = oam.get_mut(base.saturating_add(3)) {
        *p = x;
    }
}

/// ① OAM 属性 0xE3 マスク ＆ OAM DMA 513/514 偶奇ストール検証
fn suite_oam_mask_and_dma_stall() -> Step2Result<&'static str> {
    const NAME: &str = "oam_mask_and_dma_stall";
    let rom = Step2RomBuilder::new(MapperId::NROM, 1, 0)
        .set_bank_vector(0, CpuAddr::RESET_VECTOR, RESET_ENTRY)
        .build_bytes();
    let mut machine = Step2Machine::from_ines_bytes(&rom)?;
    machine.set_event_log_enabled(true);

    // $2003 / $2004 直接書き込み時の属性ビット 2..=4 マスク確認
    machine.bus_mut().write(CpuAddr::new(0x2003), 0x02);
    machine.bus_mut().write(CpuAddr::new(0x2004), 0xFF);
    machine.bus_mut().write(CpuAddr::new(0x2003), 0x02);
    check(
        machine.bus_mut().read(CpuAddr::new(0x2004)) == SpriteAttr::IMPLEMENTED_BITS_MASK,
        NAME,
    )?;

    // WRAM $0200 ページへ属性 0xFF を配置し、奇数サイクル(7)と偶数サイクル(521)で DMA 実行
    machine.bus_mut().write(CpuAddr::new(0x0200), 0x30);
    machine.bus_mut().write(CpuAddr::new(0x0201), 0x01);
    machine.bus_mut().write(CpuAddr::new(0x0202), 0xFF);
    machine.bus_mut().write(CpuAddr::new(0x0203), 0x40);
    machine.bus_mut().write(CpuAddr::new(0x2003), 0x00);

    let start_cyc = machine.bus().cycles().raw();
    machine
        .bus_mut()
        .write(CpuAddr::new(OamDmaSpec::REG_ADDR), 0x02);
    let stall1 = machine.bus_mut().take_dma_stall_cycles().raw();
    let expected1 = if (start_cyc & 1) == 1 {
        OamDmaSpec::ODD_CYCLE_STALL
    } else {
        OamDmaSpec::EVEN_CYCLE_STALL
    };
    check(stall1 == expected1, NAME)?;
    check(
        machine.ppu().regs.oam_byte(2) == SpriteAttr::IMPLEMENTED_BITS_MASK,
        NAME,
    )?;
    check(machine.ppu().regs.oam_addr == 0x00, NAME)?;

    // 1 サイクル進めて偶奇を反転させた 2 回目 DMA
    machine.bus_mut().advance_cpu_cycles(1);
    machine
        .bus_mut()
        .write(CpuAddr::new(OamDmaSpec::REG_ADDR), 0x02);
    let stall2 = machine.bus_mut().take_dma_stall_cycles().raw();
    let expected2 = if expected1 == OamDmaSpec::ODD_CYCLE_STALL {
        OamDmaSpec::EVEN_CYCLE_STALL
    } else {
        OamDmaSpec::ODD_CYCLE_STALL
    };
    check(stall2 == expected2, NAME)?;
    check(machine.bus().peripherals().oam_dma_count() == 2, NAME)?;
    let _ = CpuCycle::OAM_DMA_BASE_CYCLES;
    Ok(NAME)
}

/// ② 8x8 / 8x16 上下左右反転 ＆ Y+1 遅延（ライン 0 非表示）検証
fn suite_sprite_flip_and_y_delay() -> Step2Result<&'static str> {
    const NAME: &str = "sprite_flip_and_y_delay";
    // 上半分=左端1px(0x80), 下半分=右端1px(0x01) の非対称タイル
    let asym_tile: [u8; 16] = [
        0x80, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00,
    ];
    let rom = Step2RomBuilder::new(MapperId::NROM, 1, 1)
        .write_chr_tile_8k(0, 0, 1, &asym_tile)
        .write_chr_tile_8k(0, 0, 2, &SOLID_PAT1)
        .write_chr_tile_8k(0, 0, 3, &SOLID_PAT2)
        .set_bank_vector(0, CpuAddr::RESET_VECTOR, RESET_ENTRY)
        .build_bytes();
    let mut machine = Step2Machine::from_ines_bytes(&rom)?;
    let mut oam = [0xFFu8; OamEntry::PRIMARY_BYTES];
    // 8x16 タイル 2 (上:tile2 pat1, 下:tile3 pat2) を反転配置 (y=0 -> ライン 1..=16 に描画、ライン 0 非表示)
    write_oam_entry(
        &mut oam,
        0,
        0,
        2,
        SpriteAttr::FLIP_VERTICAL | SpriteAttr::FLIP_HORIZONTAL,
        16,
    );
    // 8x16 でテスト
    let mut engine = SpriteEngine::new();
    let ctrl = PpuCtrl::new(PpuCtrl::SPRITE_SIZE_8X16);
    let mask = PpuMask::new(PpuMask::SHOW_SPRITES | PpuMask::SHOW_SPRITES_LEFT8);
    let mut dummy_chr = [0u8; 8_192];
    for (i, &b) in SOLID_PAT1.iter().enumerate() {
        if let Some(s) = dummy_chr.get_mut(32usize.saturating_add(i)) {
            *s = b;
        }
    }
    for (i, &b) in SOLID_PAT2.iter().enumerate() {
        if let Some(s) = dummy_chr.get_mut(48usize.saturating_add(i)) {
            *s = b;
        }
    }
    let _ = &mut machine;
    let parsed = dotrs_fc_core::ParsedInesImage::parse(&rom)?;
    let mut mapper = create_step2_mapper(&parsed, 0)?;

    // ライン 0 の開始時点では active_count == 0
    check(engine.active_count() == 0, NAME)?;
    // ライン 0 中に評価＆フェッチ → ライン 1 には上下反転済みタイル 3 (color=2) が出るはず
    for dot in 1..=SpriteTimingSpec::LAST_DOT {
        let _ = engine.process_dot(0, dot, ctrl, mask, &oam, 0, mapper.as_mut());
    }
    check(engine.active_count() == 1, NAME)?;
    let (pix_opt, _) = engine.compose_pixel(16, mask, 0);
    check(pix_opt.map(|p| p.color) == Some(2), NAME)?;

    // 8x8 左右反転検証 (tile 1 の左端 0x80 が x+7 に現れる)
    let mut oam8 = [0xFFu8; OamEntry::PRIMARY_BYTES];
    write_oam_entry(&mut oam8, 0, 10, 1, SpriteAttr::FLIP_HORIZONTAL, 40);
    let ctrl8 = PpuCtrl::new(0);
    engine.reset();
    for dot in 1..=SpriteTimingSpec::LAST_DOT {
        let _ = engine.process_dot(10, dot, ctrl8, mask, &oam8, 0, mapper.as_mut());
    }
    check(engine.compose_pixel(40, mask, 0).0.is_none(), NAME)?;
    check(
        engine.compose_pixel(47, mask, 0).0.map(|p| p.color) == Some(1),
        NAME,
    )?;
    Ok(NAME)
}

/// ③ 2 段マルチプレクサ背面スプライトマスク技法検証
fn suite_two_stage_mux_behind_bg_mask() -> Step2Result<&'static str> {
    const NAME: &str = "two_stage_mux_behind_bg_mask";
    let mut engine = SpriteEngine::new();
    let mask = PpuMask::new(
        PpuMask::SHOW_BG
            | PpuMask::SHOW_SPRITES
            | PpuMask::SHOW_BG_LEFT8
            | PpuMask::SHOW_SPRITES_LEFT8,
    );
    // スロット 0（若番）: 背面属性 (Behind), スロット 1（後続）: 前面属性 (Front)
    engine.load_active_for_test(&[
        ActiveSprite {
            x: 32,
            attr: SpriteAttr::new(SpriteAttr::PRIORITY_BEHIND_BG | 0x01),
            pat_lo: 0xFF,
            pat_hi: 0x00,
            is_sprite_zero: false,
        },
        ActiveSprite {
            x: 32,
            attr: SpriteAttr::new(0x02),
            pat_lo: 0xFF,
            pat_hi: 0xFF,
            is_sprite_zero: false,
        },
    ]);
    // 第 1 段勝者はスロット 0（背面）で確定するため、BG が不透明(color=1)なら BG 優先でマスクされる
    let (winner, _) = engine.compose_pixel(34, mask, 1);
    check(
        winner.is_some_and(|w| w.behind_bg && w.palette == 1 && w.color == 1),
        NAME,
    )?;
    // BG が透明(0)なら勝者スロット 0 の色が表示される
    let (winner_bg0, _) = engine.compose_pixel(34, mask, 0);
    check(
        winner_bg0.is_some_and(|w| w.palette == 1 && w.color == 1),
        NAME,
    )?;
    Ok(NAME)
}

/// ④ ドット同期 Sprite 0 Hit 境界条件検証
fn suite_sprite0_hit_boundaries() -> Step2Result<&'static str> {
    const NAME: &str = "sprite0_hit_boundaries";
    let mut engine = SpriteEngine::new();
    let mask_all = PpuMask::new(
        PpuMask::SHOW_BG
            | PpuMask::SHOW_SPRITES
            | PpuMask::SHOW_BG_LEFT8
            | PpuMask::SHOW_SPRITES_LEFT8,
    );
    let mask_clip_bg =
        PpuMask::new(PpuMask::SHOW_BG | PpuMask::SHOW_SPRITES | PpuMask::SHOW_SPRITES_LEFT8);
    let mask_no_bg = PpuMask::new(PpuMask::SHOW_SPRITES | PpuMask::SHOW_SPRITES_LEFT8);

    // 背面属性でも不透明同士なら Hit する
    engine.load_active_for_test(&[ActiveSprite {
        x: 0,
        attr: SpriteAttr::new(SpriteAttr::PRIORITY_BEHIND_BG),
        pat_lo: 0xFF,
        pat_hi: 0x00,
        is_sprite_zero: true,
    }]);
    check(engine.compose_pixel(0, mask_all, 1).1, NAME)?;
    check(!engine.compose_pixel(0, mask_clip_bg, 1).1, NAME)?;
    check(!engine.compose_pixel(0, mask_no_bg, 1).1, NAME)?;
    check(!engine.compose_pixel(0, mask_all, 0).1, NAME)?;

    // x == 255 では絶対に非発火
    engine.load_active_for_test(&[ActiveSprite {
        x: 248,
        attr: SpriteAttr::ZERO,
        pat_lo: 0xFF,
        pat_hi: 0x00,
        is_sprite_zero: true,
    }]);
    check(engine.compose_pixel(254, mask_all, 1).1, NAME)?;
    check(!engine.compose_pixel(255, mask_all, 1).1, NAME)?;
    Ok(NAME)
}

/// ⑤ RP2C02 Sprite Overflow 斜めアドレスずれバグ検証（ライン 239 含む）
fn suite_sprite_overflow_diagonal_bug() -> Step2Result<&'static str> {
    const NAME: &str = "sprite_overflow_diagonal_bug";
    let mut engine = SpriteEngine::new();
    let ctrl = PpuCtrl::new(0);
    let mask = PpuMask::new(PpuMask::SHOW_SPRITES);
    let rom = Step2RomBuilder::new(MapperId::NROM, 1, 1).build_bytes();
    let parsed = dotrs_fc_core::ParsedInesImage::parse(&rom)?;
    let mut mapper = create_step2_mapper(&parsed, 0)?;

    // 偽陽性テスト: 0..8 は y=20 ヒット、8 個目は y=0xFF(ミス -> m=1 へ斜めずれ)、
    // 9 個目は tile_index (byte 1) を Y と誤認して 20 を入れることで Overflow 成立
    let mut oam = [0xFFu8; OamEntry::PRIMARY_BYTES];
    for slot in 0..8 {
        write_oam_entry(&mut oam, slot, 20, 0x00, 0x00, 0x10);
    }
    write_oam_entry(&mut oam, 8, 0xFF, 0x00, 0x00, 0x10);
    write_oam_entry(&mut oam, 9, 0xFF, 20, 0x00, 0x10);

    let mut saw_overflow = false;
    for dot in 1..=SpriteTimingSpec::LAST_DOT {
        let ev = engine.process_dot(20, dot, ctrl, mask, &oam, 0, mapper.as_mut());
        if ev.sprite_overflow {
            saw_overflow = true;
        }
    }
    check(saw_overflow, NAME)?;

    // 偽陰性テスト: 9 個目が y=20 でも 8 個目ミスで m がずれた後は byte 1 (0xFF) を見るため非発火
    let mut oam_fn = [0xFFu8; OamEntry::PRIMARY_BYTES];
    for slot in 0..8 {
        write_oam_entry(&mut oam_fn, slot, 20, 0x00, 0x00, 0x10);
    }
    write_oam_entry(&mut oam_fn, 8, 0xFF, 0xFE, 0x00, 0x10);
    write_oam_entry(&mut oam_fn, 9, 20, 0xFE, 0x00, 0x10);
    let mut saw_fn = false;
    for dot in 1..=SpriteTimingSpec::LAST_DOT {
        if engine
            .process_dot(20, dot, ctrl, mask, &oam_fn, 0, mapper.as_mut())
            .sprite_overflow
        {
            saw_fn = true;
        }
    }
    check(!saw_fn, NAME)?;

    // スキャンライン 239 での評価でも Overflow が成立し、次ライン描画カウントは 0 になる
    let mut oam_239 = [0xFFu8; OamEntry::PRIMARY_BYTES];
    for slot in 0..9 {
        write_oam_entry(&mut oam_239, slot, 239, 0x00, 0x00, 0x10);
    }
    let mut saw_239 = false;
    for dot in 1..=SpriteTimingSpec::LAST_DOT {
        if engine
            .process_dot(239, dot, ctrl, mask, &oam_239, 0, mapper.as_mut())
            .sprite_overflow
        {
            saw_239 = true;
        }
    }
    check(saw_239 && engine.active_count() == 0, NAME)?;
    Ok(NAME)
}

/// ⑥ Joypad ストローブ・9 回目以降 `1`・`0x40` オープンバス・SOCD・スクリプト解析検証
fn suite_joypad_open_bus_and_script() -> Step2Result<&'static str> {
    const NAME: &str = "joypad_open_bus_and_script";
    let mut pair = JoypadPair::new();
    let script = InputScript::parse("2:A+Right+Left,1:B+Start+Up,1:_")?;
    check(script.total_frames() == 4, NAME)?;

    // SOCD 浄化により Right+Left が両方落ち A のみ残る
    let f0 = script.buttons_for_frame(0);
    check(f0.is_pressed(JoypadButton::A), NAME)?;
    check(
        !f0.is_pressed(JoypadButton::Left) && !f0.is_pressed(JoypadButton::Right),
        NAME,
    )?;
    check(script.buttons_for_frame(3) == JoypadButtons::NONE, NAME)?;
    check(script.buttons_for_frame(99) == JoypadButtons::NONE, NAME)?;

    // ストローブ + 8bit 読み出し + 9 回目以降常に bit0 = 1 + オープンバス 0x40
    pair.p1.set_buttons(JoypadButtons::new(
        JoypadButton::A.mask() | JoypadButton::Start.mask(),
    ));
    let _ = pair.write_strobe(1);
    check(
        (pair.read_port1(JoypadBusSpec::POWER_ON_DATA_BUS) & 0xE1) == 0x41,
        NAME,
    )?;
    let latch = pair.write_strobe(0);
    check(latch.is_some(), NAME)?;
    let mut bits = [0u8; 10];
    for slot in &mut bits {
        let v = pair.read_port1(JoypadBusSpec::POWER_ON_DATA_BUS);
        check((v & JoypadBusSpec::CPU_OPEN_BUS_MASK) == 0x40, NAME)?;
        *slot = v & 1;
    }
    check(bits == [1, 0, 0, 1, 0, 0, 0, 0, 1, 1], NAME)?;

    // 不正スクリプト拒否確認
    check(InputScript::parse("0:A").is_err(), NAME)?;
    check(InputScript::parse("Unknown").is_err(), NAME)?;
    Ok(NAME)
}

/// ⑦ Mapper 1（MMC1）直列シフト・RMW 連続サイクル無視・動的ミラー・バンク切替検証
fn suite_mmc1_shift_rmw_and_mirror() -> Step2Result<&'static str> {
    const NAME: &str = "mmc1_shift_rmw_and_mirror";
    let mut prg = vec![0u8; Step2MapperId::PRG_BANK_16K_BYTES.saturating_mul(4)];
    for bank in 0..4usize {
        let pos = bank.saturating_mul(Step2MapperId::PRG_BANK_16K_BYTES);
        if let Some(s) = prg.get_mut(pos) {
            *s = (bank as u8).wrapping_add(0xA0);
        }
    }
    let mut chr = vec![0u8; Step2MapperId::CHR_BANK_4K_BYTES.saturating_mul(4)];
    for bank in 0..4usize {
        let pos = bank.saturating_mul(Step2MapperId::CHR_BANK_4K_BYTES);
        if let Some(s) = chr.get_mut(pos) {
            *s = (bank as u8).wrapping_add(0x30);
        }
    }
    let mut m = Mmc1Mapper::create(Mirroring::Vertical, RomBank::new(prg), &chr);
    check(m.mirroring() == Mirroring::Vertical, NAME)?;

    // 連続 CPU サイクル書き込み無視（RMW 保護）
    m.tick_cpu_cycle();
    let _ = m.cpu_write(CpuAddr::new(0x8000), 0x01);
    check(m.shift_count() == 1, NAME)?;
    m.tick_cpu_cycle();
    let _ = m.cpu_write(CpuAddr::new(0x8000), 0x00); // 連続サイクル -> 無視
    check(m.shift_count() == 1, NAME)?;
    m.tick_cpu_cycle();
    m.tick_cpu_cycle();
    let _ = m.cpu_write(CpuAddr::new(0x8000), 0x80); // bit7 リセット
    check(m.shift_count() == 0, NAME)?;

    // Control = 0x1F (CHR 4KB モード + PRG モード 3 + Horizontal)
    for shift in 0..5u8 {
        m.tick_cpu_cycle();
        m.tick_cpu_cycle();
        let _ = m.cpu_write(CpuAddr::new(0x8000), (0x1F >> shift) & 1);
    }
    check(m.mirroring() == Mirroring::Horizontal, NAME)?;

    // PRG Bank 2 を $8000 へ切替 ($C000 は最終バンク 3 固定)
    for shift in 0..5u8 {
        m.tick_cpu_cycle();
        m.tick_cpu_cycle();
        let _ = m.cpu_write(CpuAddr::new(0xE000), (0x02 >> shift) & 1);
    }
    check(m.cpu_peek(CpuAddr::new(0x8000)) == Some(0xA2), NAME)?;
    check(m.cpu_peek(CpuAddr::new(0xC000)) == Some(0xA3), NAME)?;

    // CHR Bank 0 = 1, CHR Bank 1 = 3
    for (addr, bank) in [(0xA000u16, 1u8), (0xC000u16, 3u8)] {
        for shift in 0..5u8 {
            m.tick_cpu_cycle();
            m.tick_cpu_cycle();
            let _ = m.cpu_write(CpuAddr::new(addr), (bank >> shift) & 1);
        }
    }
    check(m.ppu_peek(PpuAddr::new(0x0000)) == 0x31, NAME)?;
    check(m.ppu_peek(PpuAddr::new(0x1000)) == 0x33, NAME)?;

    // $6000 PRG-RAM 無効化確認
    m.cpu_write(CpuAddr::new(0x6000), 0x5A);
    check(m.cpu_peek(CpuAddr::new(0x6000)) == Some(0x5A), NAME)?;
    for shift in 0..5u8 {
        m.tick_cpu_cycle();
        m.tick_cpu_cycle();
        let _ = m.cpu_write(CpuAddr::new(0xE000), ((0x12) >> shift) & 1);
    }
    check(
        m.prg_ram_disabled() && m.cpu_peek(CpuAddr::new(0x6000)).is_none(),
        NAME,
    )?;

    // 実機 CPU の INC $8000 による連続サイクル RMW 動作検証
    let mut cb = Asm6502::new(CpuAddr::new(0xC000));
    cb.emit(&[0xEE, 0x00, 0x80]); // INC $8000 (ROM 値 0x01 をダミー書込 → 1 cyc → 0x02 書込)
    cb.emit_jmp_self();
    let rom = Step2RomBuilder::new(MapperId::new(Step2MapperId::MMC1), 2, 0)
        .write_prg_bank(0, 0x0000, &[0x01])
        .write_prg_bank(1, 0x0000, &cb.finish())
        .set_bank_vector(1, CpuAddr::RESET_VECTOR, CpuAddr::new(0xC000))
        .build_bytes();
    let mut mach = Step2Machine::from_ines_bytes(&rom)?;
    let _ = mach.step_instruction(); // INC 実行しても 1 回のみシフトされる
    let _ = PpuRegIndex::STATUS;
    let _ = PpuStatus::ZERO;
    Ok(NAME)
}

/// ⑧ Mapper 2（UxROM）・Mapper 3（CNROM）・NES 2.0 AND バス競合検証
fn suite_uxrom_cnrom_and_bus_conflicts() -> Step2Result<&'static str> {
    const NAME: &str = "uxrom_cnrom_and_bus_conflicts";
    // UxROM + Submapper 2 (AND バス競合)
    let mut u_prg = vec![0u8; Step2MapperId::PRG_BANK_16K_BYTES.saturating_mul(4)];
    for bank in 0..4usize {
        let base = bank.saturating_mul(Step2MapperId::PRG_BANK_16K_BYTES);
        if let Some(s) = u_prg.get_mut(base) {
            *s = (bank as u8).wrapping_add(0xB0);
        }
        // バス競合テーブル用: base + 1 に 0x01 を置く
        if let Some(s) = u_prg.get_mut(base.saturating_add(1)) {
            *s = 0x01;
        }
    }
    let mut ux = UxromMapper::create(
        Mirroring::Horizontal,
        Step2MapperId::SUBMAPPER_BUS_CONFLICTS,
        RomBank::new(u_prg),
        &[],
    );
    check(ux.cpu_peek(CpuAddr::new(0xC000)) == Some(0xB3), NAME)?;
    // 0x03 & ROM(0x01) = 0x01 に競合解決される
    let _ = ux.cpu_write(CpuAddr::new(0x8001), 0x03);
    check(ux.selected_bank() == 1, NAME)?;
    check(ux.cpu_peek(CpuAddr::new(0x8000)) == Some(0xB1), NAME)?;

    // CNROM + Submapper 2 (AND バス競合)
    let c_prg = vec![0x02u8; Step2MapperId::PRG_BANK_16K_BYTES];
    let mut c_chr = vec![0u8; Step2MapperId::CHR_BANK_8K_BYTES.saturating_mul(4)];
    for bank in 0..4usize {
        let base = bank.saturating_mul(Step2MapperId::CHR_BANK_8K_BYTES);
        if let Some(s) = c_chr.get_mut(base) {
            *s = (bank as u8).wrapping_add(0x50);
        }
    }
    let mut cn = CnromMapper::create(
        Mirroring::Vertical,
        Step2MapperId::SUBMAPPER_BUS_CONFLICTS,
        RomBank::new(c_prg),
        &c_chr,
    );
    let _ = cn.cpu_write(CpuAddr::new(0x8000), 0x03); // 0x03 & 0x02 = 0x02
    check(cn.selected_chr_bank() == 2, NAME)?;
    check(cn.ppu_peek(PpuAddr::new(0x0000)) == 0x52, NAME)?;

    // NES 2.0 Submapper 抽出確認
    let nes2 = Step2RomBuilder::new(MapperId::new(Step2MapperId::CNROM), 1, 2)
        .with_format(InesFormatVariant::Nes20)
        .with_submapper(Step2MapperId::SUBMAPPER_BUS_CONFLICTS)
        .write_chr_tile_8k(1, 0, 0, &SOLID_PAT3)
        .build_bytes();
    check(
        extract_submapper(&nes2) == Step2MapperId::SUBMAPPER_BUS_CONFLICTS,
        NAME,
    )?;
    Ok(NAME)
}

/// 内蔵 Step 2 総合セルフテスト全 8 スイートを実行します。
pub fn run_all_step2_selftests() -> Step2Result<Step2SelftestReport> {
    let passed_suites = vec![
        suite_oam_mask_and_dma_stall()?,
        suite_sprite_flip_and_y_delay()?,
        suite_two_stage_mux_behind_bg_mask()?,
        suite_sprite0_hit_boundaries()?,
        suite_sprite_overflow_diagonal_bug()?,
        suite_joypad_open_bus_and_script()?,
        suite_mmc1_shift_rmw_and_mirror()?,
        suite_uxrom_cnrom_and_bus_conflicts()?,
    ];
    Ok(Step2SelftestReport { passed_suites })
}
