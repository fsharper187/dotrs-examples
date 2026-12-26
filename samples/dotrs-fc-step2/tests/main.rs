#![no_std]
#![no_main]
#![forbid(unsafe_code)]
#![allow(non_snake_case)]
#![windows_subsystem = "console"]

extern crate alloc;

mod helpers;

use alloc::format;
use alloc::string::String;
use dotrs::System::Console;
use dotrs::System::IO::PathBuf;
use dotrs_fc_core::{CpuAddr, MapperId, Mirroring};
use dotrs_fc_step1::NesSystemPalette;
use dotrs_fc_step2::{Asm6502, Step2MapperId, Step2RomBuilder};

use crate::helpers::{
    NMI_ENTRY, RESET_ENTRY, SOLID_PAT1, SOLID_PAT2, STRIPE_TILE, emit_oam_fill_ff, emit_write_oam,
    ensure_eq_rgb, ensure_eq_str, ensure_true, kv_get, make_temp_dir, parse_kv, ppm_payload_crc32,
    ppm_pixel_rgb, render_to_ppm, require_failure, require_success, resolve_binary, write_temp_rom,
};

/// シナリオ 1: CLI ヘルプと異常系・スクリプト防御
fn test_help_and_error_guards(bin: &PathBuf) -> Result<(), String> {
    let help = require_success(bin, &["--help"], "--help")?;
    ensure_true(
        help.contains("render")
            && help.contains("oam-dump")
            && help.contains("trace-step2")
            && help.contains("selftest"),
        "--help に必須サブコマンド一覧がありません",
    )?;
    require_failure(bin, &[], "引数なし")?;
    require_failure(bin, &["--unknown"], "未知フラグ")?;

    let tmp = make_temp_dir()?;
    let valid_path = write_temp_rom(
        &tmp,
        "valid.nes",
        &Step2RomBuilder::new(MapperId::NROM, 1, 0)
            .set_bank_vector(0, CpuAddr::RESET_VECTOR, RESET_ENTRY)
            .build_bytes(),
    )?;
    require_failure(
        bin,
        &["render", "--rom", valid_path.as_str(), "--input", "BadBtn"],
        "未知ボタン名",
    )?;
    require_failure(
        bin,
        &["render", "--rom", valid_path.as_str(), "--input", "0:A"],
        "フレーム数 0",
    )?;
    let bad = write_temp_rom(&tmp, "bad.nes", b"NOPE0123456789ABCDEF")?;
    require_failure(bin, &["render", "--rom", bad.as_str()], "破損 ROM")?;
    for id in [4u16, 99u16] {
        let p = write_temp_rom(
            &tmp,
            &format!("m{id}.nes"),
            &Step2RomBuilder::new(MapperId::new(id), 1, 0)
                .set_bank_vector(0, CpuAddr::RESET_VECTOR, RESET_ENTRY)
                .build_bytes(),
        )?;
        require_failure(bin, &["render", "--rom", p.as_str()], "未対応マッパー")?;
    }
    Ok(())
}

/// シナリオ 2: selftest サブコマンド完走
fn test_selftest_command(bin: &PathBuf) -> Result<(), String> {
    let stdout = require_success(bin, &["selftest"], "selftest")?;
    ensure_true(
        stdout.contains("selftest=PASS total=8"),
        &format!("selftest 完了行不正: {stdout}"),
    )?;
    ensure_true(
        stdout.lines().filter(|l| l.starts_with("PASS:")).count() == 8,
        "selftest PASS 件数が 8 件ではありません",
    )
}

/// シナリオ 3: $4014 OAM DMA ストールと oam-dump 属性マスク E2E
fn test_oam_dma_and_attr_mask(bin: &PathBuf) -> Result<(), String> {
    let tmp = make_temp_dir()?;
    let mut cb = Asm6502::new(RESET_ENTRY);
    cb.emit(&[0x78]);
    emit_oam_fill_ff(&mut cb);
    // 未結線ビット 0x1C を含む属性: 0x3C -> 0x20, 0x1C -> 0x00
    emit_write_oam(&mut cb, 0, 0x30, 0x01, 0x3C, 0x40);
    emit_write_oam(&mut cb, 1, 0x50, 0x02, 0x1C, 0x60);
    cb.emit(&[0xA9, 0x00, 0x8D, 0x03, 0x20]);
    cb.emit(&[0xA9, 0x02, 0x8D, 0x14, 0x40]); // 1 回目 DMA
    cb.emit(&[0xA9, 0x02, 0x8D, 0x14, 0x40]); // 2 回目 DMA (偶奇反転: STA abs = 4cyc, 513+4=奇数)
    cb.emit_jmp_self();

    let rom = Step2RomBuilder::new(MapperId::NROM, 1, 0)
        .write_prg_bank(0, 0x0000, &cb.finish())
        .set_bank_vector(0, CpuAddr::RESET_VECTOR, RESET_ENTRY)
        .build_bytes();
    let path = write_temp_rom(&tmp, "dma.nes", &rom)?;

    let dump = require_success(
        bin,
        &[
            "oam-dump",
            "--rom",
            path.as_str(),
            "--frames",
            "1",
            "--non-empty",
        ],
        "oam-dump",
    )?;
    ensure_true(
        dump.contains(
            "oam[00]: y=30 tile=01 attr=20 (pal=4 pri=Behind flip_h=false flip_v=false) x=40",
        ),
        &format!("oam[00] 属性マスク不一致:\n{dump}"),
    )?;
    ensure_true(
        dump.contains(
            "oam[01]: y=50 tile=02 attr=00 (pal=4 pri=Front flip_h=false flip_v=false) x=60",
        ),
        &format!("oam[01] 属性マスク不一致:\n{dump}"),
    )?;
    ensure_true(
        dump.contains("visible_candidates=2"),
        "visible_candidates 不一致",
    )?;

    let trace = require_success(
        bin,
        &[
            "trace-step2",
            "--rom",
            path.as_str(),
            "--frames",
            "1",
            "--events-only",
        ],
        "trace-step2 dma",
    )?;
    ensure_true(trace.contains("EVENT OAM_DMA"), "OAM_DMA イベント欠落")?;
    ensure_true(trace.contains("stall=513"), "stall=513 欠落")?;
    ensure_true(trace.contains("stall=514"), "stall=514 欠落")
}

/// シナリオ 4: 8x8 反転描画と実機「背面スプライトマスク技法」PPM E2E
fn test_behind_sprite_mask_ppm(bin: &PathBuf) -> Result<(), String> {
    let tmp = make_temp_dir()?;
    let mut cb = Asm6502::new(RESET_ENTRY);
    cb.emit(&[0x78]);
    // パレット: 背景黒(0x0F), BG pal0 color1=赤(0x16), Sprite pal0 color1=緑(0x2A), Sprite pal1 color1=青(0x11)
    cb.emit_ppu_addr(0x3F00);
    for c in [0x0F, 0x16, 0x0F, 0x0F] {
        cb.emit_ppu_write(c);
    }
    cb.emit_ppu_addr(0x3F10);
    for c in [0x0F, 0x2A, 0x0F, 0x0F, 0x0F, 0x11, 0x0F, 0x0F] {
        cb.emit_ppu_write(c);
    }
    // NT0 行 5 (y=40..47) の列 4 (x=32..39) に不透明 BG タイル 1 を配置
    cb.emit_ppu_addr(0x20A4);
    cb.emit_ppu_write(0x01);
    emit_oam_fill_ff(&mut cb);
    // スロット 0 (若番): 背面属性 (0x20), スロット 1 (後続): 前面属性 (0x01) を x=32, y=39(=描画 y=40..47) に重ねる
    // スロット 2: 透明 BG 上 (x=80, y=39) に背面属性スプライト (緑) を表示確認用に配置
    emit_write_oam(&mut cb, 0, 39, 1, 0x20, 32);
    emit_write_oam(&mut cb, 1, 39, 1, 0x01, 32);
    emit_write_oam(&mut cb, 2, 39, 1, 0x20, 80);
    cb.emit(&[0xA9, 0x00, 0x8D, 0x03, 0x20, 0xA9, 0x02, 0x8D, 0x14, 0x40]);
    cb.emit(&[
        0xA9, 0x00, 0x8D, 0x00, 0x20, 0x8D, 0x05, 0x20, 0x8D, 0x05, 0x20, 0xA9, 0x1E, 0x8D, 0x01,
        0x20, // BG + Sprite + 左 8px 表示
    ]);
    cb.emit_jmp_self();

    let rom = Step2RomBuilder::new(MapperId::NROM, 1, 1)
        .write_prg_bank(0, 0x0000, &cb.finish())
        .write_chr_tile_8k(0, 0, 1, &SOLID_PAT1)
        .set_bank_vector(0, CpuAddr::RESET_VECTOR, RESET_ENTRY)
        .build_bytes();
    let rom_path = write_temp_rom(&tmp, "mask.nes", &rom)?;
    let (out, ppm) = render_to_ppm(
        bin,
        &rom_path,
        &tmp.path().join("mask.ppm"),
        "2",
        true,
        "behind mask",
    )?;
    ensure_eq_rgb(
        ppm_pixel_rgb(&ppm, 34, 42)?,
        NesSystemPalette::lookup(0x16),
        "重なり画素は BG 赤色でマスク",
    )?;
    ensure_eq_rgb(
        ppm_pixel_rgb(&ppm, 82, 42)?,
        NesSystemPalette::lookup(0x2A),
        "透明 BG 上の背面スプライトは緑色",
    )?;
    ensure_eq_str(
        kv_get(&parse_kv(&out), "frame_crc32")?,
        &ppm_payload_crc32(&ppm)?,
        "behind mask crc32",
    )?;
    ensure_true(out.contains("ascii_preview:"), "ascii_preview 欠落")
}

/// シナリオ 5: ドット同期 Sprite 0 Hit ラスタ分割スクロール ＆ Sprite Overflow 斜めバグ E2E
fn test_sprite0_hit_and_overflow(bin: &PathBuf) -> Result<(), String> {
    let tmp = make_temp_dir()?;
    let mut main_cb = Asm6502::new(RESET_ENTRY);
    main_cb.emit(&[0x78]);
    main_cb.emit_ppu_addr(0x3F00);
    for c in [0x0F, 0x20, 0x20, 0x20] {
        main_cb.emit_ppu_write(c);
    }
    main_cb.emit_ppu_addr(0x3F10);
    for c in [0x0F, 0x16, 0x16, 0x16] {
        main_cb.emit_ppu_write(c);
    }
    // NT0 全行の列 4 (x=32..39) に左半分白・右半分黒のストライプタイルを縦に配置
    main_cb.emit(&[0xA9, 0x04, 0x8D, 0x00, 0x20]); // +32 モード
    main_cb.emit_ppu_addr(0x2004);
    main_cb.emit(&[0xA9, 0x01, 0xA2, 30]);
    let fill_loop = main_cb.pc();
    main_cb.emit(&[0x8D, 0x07, 0x20, 0xCA]);
    main_cb.emit_branch_back(0xD0, fill_loop);
    // Sprite 0: y=39 (画面 y=40), x=32 (BG ストライプ白に重なり Hit 発生)
    emit_oam_fill_ff(&mut main_cb);
    emit_write_oam(&mut main_cb, 0, 39, 1, 0x00, 32);
    // Overflow 斜めバグ発火用: slot 1..=8 に y=180, slot 9 はミス(y=0xFF), slot 10 は byte1(tile)=180
    for slot in 1u8..=8u8 {
        emit_write_oam(&mut main_cb, slot, 180, 0x00, 0x00, 0x10);
    }
    emit_write_oam(&mut main_cb, 9, 0xFF, 0x00, 0x00, 0x10);
    emit_write_oam(&mut main_cb, 10, 0xFF, 180, 0x00, 0x10);
    main_cb.emit(&[
        0xA9, 0x00, 0x8D, 0x03, 0x20, 0xA9, 0x02, 0x8D, 0x14, 0x40, 0xA9, 0x80, 0x8D, 0x00, 0x20,
        0xA9, 0x1E, 0x8D, 0x01, 0x20,
    ]);
    main_cb.emit_jmp_self();

    let mut nmi_cb = Asm6502::new(NMI_ENTRY);
    nmi_cb.emit(&[
        0x2C, 0x02, 0x20, 0xA9, 0x00, 0x8D, 0x05, 0x20, 0x8D, 0x05, 0x20,
    ]);
    let wait_clr = nmi_cb.pc();
    nmi_cb.emit(&[0x2C, 0x02, 0x20]); // V フラグクリア待ち
    nmi_cb.emit_branch_back(0x70, wait_clr);
    let wait_hit = nmi_cb.pc();
    nmi_cb.emit(&[0x2C, 0x02, 0x20]); // Sprite 0 Hit 待ち
    nmi_cb.emit_branch_back(0x50, wait_hit);
    // Hit 成立直後に横スクロールを 12px に切り替え
    nmi_cb.emit(&[0xA9, 0x0C, 0x8D, 0x05, 0x20, 0x40]);

    let rom = Step2RomBuilder::new(MapperId::NROM, 1, 1)
        .with_mirroring(Mirroring::Vertical)
        .write_prg_bank(0, 0x0000, &main_cb.finish())
        .write_prg_bank(0, 0x0200, &nmi_cb.finish())
        .write_chr_tile_8k(0, 0, 1, &STRIPE_TILE)
        .set_bank_vector(0, CpuAddr::RESET_VECTOR, RESET_ENTRY)
        .set_bank_vector(0, CpuAddr::NMI_VECTOR, NMI_ENTRY)
        .build_bytes();
    let rom_path = write_temp_rom(&tmp, "s0hit.nes", &rom)?;

    let trace = require_success(
        bin,
        &[
            "trace-step2",
            "--rom",
            rom_path.as_str(),
            "--frames",
            "3",
            "--max-steps",
            "100000",
            "--events-only",
        ],
        "trace s0hit",
    )?;
    ensure_true(
        trace.contains("EVENT SPRITE0_HIT"),
        "SPRITE0_HIT イベント欠落",
    )?;
    ensure_true(
        trace.contains("EVENT SPRITE_OVERFLOW"),
        "SPRITE_OVERFLOW イベント欠落",
    )?;

    let (_, ppm) = render_to_ppm(
        bin,
        &rom_path,
        &tmp.path().join("s0hit.ppm"),
        "3",
        false,
        "render s0hit",
    )?;
    let (white, black) = (
        NesSystemPalette::lookup(0x20),
        NesSystemPalette::lookup(0x0F),
    );
    ensure_eq_rgb(ppm_pixel_rgb(&ppm, 33, 16)?, white, "upper white x=33")?;
    ensure_eq_rgb(ppm_pixel_rgb(&ppm, 21, 16)?, black, "upper black x=21")?;
    ensure_eq_rgb(ppm_pixel_rgb(&ppm, 21, 120)?, white, "lower white x=21")?;
    ensure_eq_rgb(ppm_pixel_rgb(&ppm, 33, 120)?, black, "lower black x=33")
}

/// シナリオ 6: 1P/2P コントローラ入力スクリプト再生と $4016 オープンバス E2E
fn test_joypad_script_and_open_bus(bin: &PathBuf) -> Result<(), String> {
    let tmp = make_temp_dir()?;
    let mut main_cb = Asm6502::new(RESET_ENTRY);
    main_cb.emit(&[0x78]);
    main_cb.emit_ppu_addr(0x3F00);
    main_cb.emit_ppu_write(0x0F);
    main_cb.emit_ppu_addr(0x3F11);
    main_cb.emit_ppu_write(0x20);
    emit_oam_fill_ff(&mut main_cb);
    emit_write_oam(&mut main_cb, 0, 60, 0x01, 0x00, 100);
    emit_write_oam(&mut main_cb, 1, 80, 0x01, 0x00, 100);
    main_cb.emit(&[0xA9, 0x00, 0x8D, 0x03, 0x20, 0xA9, 0x02, 0x8D, 0x14, 0x40]);
    main_cb.emit(&[
        0xA9, 0x00, 0x8D, 0x05, 0x20, 0x8D, 0x05, 0x20, 0xA9, 0x80, 0x8D, 0x00, 0x20, 0xA9, 0x1E,
        0x8D, 0x01, 0x20,
    ]);
    main_cb.emit_jmp_self();

    // NMI: $4016 ストローブ → 8bit 読み出し → 上位オープンバス 0x40 検証 → Right/Left で座標更新
    let mut nmi_cb = Asm6502::new(NMI_ENTRY);
    nmi_cb.emit(&[0xA9, 0x01, 0x8D, 0x16, 0x40, 0xA9, 0x00, 0x8D, 0x16, 0x40]);
    // 1P 読み取り ($00 に 8bit 組み立て)
    nmi_cb.emit(&[0xA9, 0x00, 0x85, 0x00, 0xA2, 0x08]);
    let p1_loop = nmi_cb.pc();
    nmi_cb.emit(&[0xAD, 0x16, 0x40, 0x48, 0x29, 0xE0, 0xC9, 0x40]);
    let bad_bus1 = nmi_cb.emit_branch_forward(0xD0);
    nmi_cb.emit(&[0x68, 0x4A, 0x66, 0x00, 0xCA]);
    nmi_cb.emit_branch_back(0xD0, p1_loop);
    // 2P 読み取り ($01 に 8bit 組み立て)
    nmi_cb.emit(&[0xA9, 0x00, 0x85, 0x01, 0xA2, 0x08]);
    let p2_loop = nmi_cb.pc();
    nmi_cb.emit(&[0xAD, 0x17, 0x40, 0x4A, 0x66, 0x01, 0xCA]);
    nmi_cb.emit_branch_back(0xD0, p2_loop);
    // 1P Right (0x80) なら $0203 += 8
    nmi_cb.emit(&[0xA5, 0x00, 0x29, 0x80]);
    let skip_p1 = nmi_cb.emit_branch_forward(0xF0);
    nmi_cb.emit(&[0xAD, 0x03, 0x02, 0x18, 0x69, 0x08, 0x8D, 0x03, 0x02]);
    nmi_cb.patch_branch_here(skip_p1);
    // 2P Left (0x40) なら $0207 -= 8
    nmi_cb.emit(&[0xA5, 0x01, 0x29, 0x40]);
    let skip_p2 = nmi_cb.emit_branch_forward(0xF0);
    nmi_cb.emit(&[0xAD, 0x07, 0x02, 0x38, 0xE9, 0x08, 0x8D, 0x07, 0x02]);
    nmi_cb.patch_branch_here(skip_p2);
    nmi_cb.emit(&[
        0xA9, 0x00, 0x8D, 0x03, 0x20, 0xA9, 0x02, 0x8D, 0x14, 0x40, 0x40,
    ]);
    nmi_cb.patch_branch_here(bad_bus1);
    nmi_cb.emit(&[0x68, 0xA9, 0xFF, 0x8D, 0x00, 0x02, 0x40]);

    let rom = Step2RomBuilder::new(MapperId::NROM, 1, 1)
        .write_prg_bank(0, 0x0000, &main_cb.finish())
        .write_prg_bank(0, 0x0200, &nmi_cb.finish())
        .write_chr_tile_8k(0, 0, 1, &SOLID_PAT1)
        .set_bank_vector(0, CpuAddr::RESET_VECTOR, RESET_ENTRY)
        .set_bank_vector(0, CpuAddr::NMI_VECTOR, NMI_ENTRY)
        .build_bytes();
    let rom_path = write_temp_rom(&tmp, "joy.nes", &rom)?;

    let out_none = require_success(
        bin,
        &[
            "oam-dump",
            "--rom",
            rom_path.as_str(),
            "--frames",
            "2",
            "--non-empty",
        ],
        "joy none",
    )?;
    let out_in = require_success(
        bin,
        &[
            "oam-dump",
            "--rom",
            rom_path.as_str(),
            "--frames",
            "2",
            "--input",
            "2:Right",
            "--input-p2",
            "2:Left",
            "--non-empty",
        ],
        "joy script",
    )?;
    // 初期 X=100 (0x64) -> 1P は 2 回移動で 116 (0x74) or 1 回 108 (0x6C)、2P は 92 (0x5C) or 84 (0x54)
    ensure_true(out_none.contains("x=64"), "無入力時の X=64 不一致")?;
    ensure_true(
        out_in.contains("x=6C") || out_in.contains("x=74"),
        &format!("1P Right 移動不一致:\n{out_in}"),
    )?;
    ensure_true(
        out_in.contains("x=5C") || out_in.contains("x=54"),
        &format!("2P Left 移動不一致:\n{out_in}"),
    )?;

    let r_none = require_success(
        bin,
        &["render", "--rom", rom_path.as_str(), "--frames", "2"],
        "joy render none",
    )?;
    let r_in = require_success(
        bin,
        &[
            "render",
            "--rom",
            rom_path.as_str(),
            "--frames",
            "2",
            "--input",
            "2:Right",
            "--input-p2",
            "2:Left",
        ],
        "joy render script",
    )?;
    ensure_true(
        kv_get(&parse_kv(&r_none), "frame_crc32")? != kv_get(&parse_kv(&r_in), "frame_crc32")?,
        "入力スクリプト有無で frame_crc32 が変化していません",
    )
}

/// シナリオ 7: Mapper 1 (MMC1) 直列シフト・RMW 連続書込フィルタ・動的ミラーリング切替 E2E
fn test_mmc1_mapper_e2e(bin: &PathBuf) -> Result<(), String> {
    let tmp = make_temp_dir()?;
    let mut cb = Asm6502::new(RESET_ENTRY);
    cb.emit(&[0x78]);
    // RMW 連続書込命令 (INC $8000): 1 回目ダミー書込のみ通り 2 回目無視される
    cb.emit(&[0xEE, 0x00, 0x80]);
    // bit7 リセットでシフトカウンタをクリア
    cb.emit(&[0xA9, 0x80, 0x8D, 0x00, 0x80]);
    // Control = 0x1F (CHR 4KB, PRG モード 3, Horizontal)
    cb.emit_mmc1_write(0x8000, 0x1F);
    // CHR Bank 0 = 1, PRG Bank = 1
    cb.emit_mmc1_write(0xA000, 0x01);
    cb.emit_mmc1_write(0xE000, 0x01);
    // $6000 PRG-RAM 書込・読戻し
    cb.emit(&[0xA9, 0x5A, 0x8D, 0x00, 0x60, 0xAD, 0x00, 0x60, 0xC9, 0x5A]);
    let fail_ram = cb.emit_branch_forward(0xD0);
    // バンク 1 先頭 ($8000) が 0x2A (緑) であることを読み取り背景色に設定
    cb.emit_ppu_addr(0x3F00);
    cb.emit(&[0xAD, 0x00, 0x80, 0x8D, 0x07, 0x20]);
    cb.emit_ppu_addr(0x2000);
    cb.emit_ppu_write(0x01);
    cb.emit_ppu_addr(0x3F01);
    cb.emit_ppu_write(0x20);
    cb.emit(&[
        0xA9, 0x00, 0x8D, 0x00, 0x20, 0x8D, 0x05, 0x20, 0x8D, 0x05, 0x20, 0xA9, 0x0A, 0x8D, 0x01,
        0x20,
    ]);
    cb.emit_jmp_self();
    cb.patch_branch_here(fail_ram);
    cb.emit_jmp_self();

    let rom = Step2RomBuilder::new(MapperId::new(Step2MapperId::MMC1), 4, 2)
        .with_mirroring(Mirroring::Vertical)
        .write_prg_bank(0, 0x0000, &[0x01])
        .write_prg_bank(1, 0x0000, &[0x2A])
        .write_prg_bank(3, 0x0000, &cb.finish())
        .write_chr_tile_4k(1, 1, &SOLID_PAT1)
        .set_bank_vector(3, CpuAddr::RESET_VECTOR, RESET_ENTRY)
        .build_bytes();
    let rom_path = write_temp_rom(&tmp, "mmc1.nes", &rom)?;

    let (out, ppm) = render_to_ppm(
        bin,
        &rom_path,
        &tmp.path().join("mmc1.ppm"),
        "2",
        false,
        "mmc1 render",
    )?;
    let kv = parse_kv(&out);
    ensure_eq_str(kv_get(&kv, "mapper")?, "1", "mmc1 mapper id")?;
    ensure_eq_str(kv_get(&kv, "mirroring")?, "Horizontal", "mmc1 mirroring")?;
    ensure_eq_rgb(
        ppm_pixel_rgb(&ppm, 40, 40)?,
        NesSystemPalette::lookup(0x2A),
        "mmc1 bg color from bank 1",
    )?;
    ensure_eq_rgb(
        ppm_pixel_rgb(&ppm, 2, 2)?,
        NesSystemPalette::lookup(0x20),
        "mmc1 chr bank 1 tile",
    )?;
    ensure_eq_str(
        kv_get(&kv, "frame_crc32")?,
        &ppm_payload_crc32(&ppm)?,
        "mmc1 crc32",
    )
}

/// シナリオ 8: Mapper 2 (UxROM) および Mapper 3 (CNROM) バンク切替描画 E2E
fn test_uxrom_and_cnrom_e2e(bin: &PathBuf) -> Result<(), String> {
    let tmp = make_temp_dir()?;
    // UxROM: 固定バンク 1 から可変バンク 0 の色(0x2A)を読み出し、CHR-RAM 転送＆描画
    let mut u_cb = Asm6502::new(RESET_ENTRY);
    u_cb.emit(&[0x78, 0xA9, 0x00, 0x8D, 0x00, 0x80]); // bank 0 選択
    u_cb.emit_ppu_addr(0x3F00);
    u_cb.emit(&[0xAD, 0x00, 0x80, 0x8D, 0x07, 0x20]);
    u_cb.emit_ppu_addr(0x0010);
    for b in SOLID_PAT1 {
        u_cb.emit_ppu_write(b);
    }
    u_cb.emit_ppu_addr(0x3F01);
    u_cb.emit_ppu_write(0x11);
    u_cb.emit_ppu_addr(0x2000);
    u_cb.emit_ppu_write(0x01);
    u_cb.emit(&[0xA9, 0x0A, 0x8D, 0x01, 0x20]);
    u_cb.emit_jmp_self();

    let u_rom = Step2RomBuilder::new(MapperId::new(Step2MapperId::UXROM), 2, 0)
        .write_prg_bank(0, 0x0000, &[0x2A])
        .write_prg_bank(1, 0x0000, &u_cb.finish())
        .set_bank_vector(1, CpuAddr::RESET_VECTOR, RESET_ENTRY)
        .build_bytes();
    let u_path = write_temp_rom(&tmp, "uxrom.nes", &u_rom)?;
    let (u_out, u_ppm) = render_to_ppm(
        bin,
        &u_path,
        &tmp.path().join("uxrom.ppm"),
        "2",
        false,
        "uxrom render",
    )?;
    let u_kv = parse_kv(&u_out);
    ensure_eq_str(kv_get(&u_kv, "mapper")?, "2", "uxrom mapper id")?;
    ensure_eq_rgb(
        ppm_pixel_rgb(&u_ppm, 2, 2)?,
        NesSystemPalette::lookup(0x11),
        "uxrom tile color",
    )?;
    ensure_eq_rgb(
        ppm_pixel_rgb(&u_ppm, 40, 40)?,
        NesSystemPalette::lookup(0x2A),
        "uxrom bg color",
    )?;

    // CNROM: $8000 書き込みで CHR バンク 1 を選択して描画
    let mut c_cb = Asm6502::new(RESET_ENTRY);
    c_cb.emit(&[0x78, 0xA9, 0x01, 0x8D, 0x00, 0x80]); // CHR bank 1 選択
    c_cb.emit_ppu_addr(0x3F00);
    for c in [0x0F, 0x16, 0x2A, 0x20] {
        c_cb.emit_ppu_write(c);
    }
    c_cb.emit_ppu_addr(0x2000);
    c_cb.emit_ppu_write(0x01);
    c_cb.emit(&[0xA9, 0x0A, 0x8D, 0x01, 0x20]);
    c_cb.emit_jmp_self();

    let c_rom = Step2RomBuilder::new(MapperId::new(Step2MapperId::CNROM), 1, 2)
        .write_prg_bank(0, 0x0000, &c_cb.finish())
        .write_chr_tile_8k(0, 0, 1, &SOLID_PAT1)
        .write_chr_tile_8k(1, 0, 1, &SOLID_PAT2)
        .set_bank_vector(0, CpuAddr::RESET_VECTOR, RESET_ENTRY)
        .build_bytes();
    let c_path = write_temp_rom(&tmp, "cnrom.nes", &c_rom)?;
    let (c_out, c_ppm) = render_to_ppm(
        bin,
        &c_path,
        &tmp.path().join("cnrom.ppm"),
        "2",
        false,
        "cnrom render",
    )?;
    let c_kv = parse_kv(&c_out);
    ensure_eq_str(kv_get(&c_kv, "mapper")?, "3", "cnrom mapper id")?;
    ensure_eq_rgb(
        ppm_pixel_rgb(&c_ppm, 2, 2)?,
        NesSystemPalette::lookup(0x2A),
        "cnrom bank1 color",
    )?;
    ensure_eq_str(
        kv_get(&u_kv, "frame_crc32")?,
        &ppm_payload_crc32(&u_ppm)?,
        "uxrom crc32",
    )?;
    ensure_eq_str(
        kv_get(&c_kv, "frame_crc32")?,
        &ppm_payload_crc32(&c_ppm)?,
        "cnrom crc32",
    )
}

type CaseFn = fn(&PathBuf) -> Result<(), String>;

fn e2e_main() -> i32 {
    let bin = match resolve_binary() {
        Ok(p) => p,
        Err(msg) => {
            Console::write_line(&format!("FAIL: バイナリ解決 -> {msg}"));
            return 1;
        }
    };
    let cases: [(&str, CaseFn); 8] = [
        (
            "CLI ヘルプと異常系・スクリプト防御",
            test_help_and_error_guards,
        ),
        ("selftest サブコマンド完走", test_selftest_command),
        (
            "$4014 OAM DMA ストールと oam-dump 属性マスク E2E",
            test_oam_dma_and_attr_mask,
        ),
        (
            "8x8 反転描画と背面スプライトマスク技法 PPM E2E",
            test_behind_sprite_mask_ppm,
        ),
        (
            "ドット同期 Sprite 0 Hit ラスタ分割と Overflow 斜めバグ E2E",
            test_sprite0_hit_and_overflow,
        ),
        (
            "1P/2P コントローラ入力スクリプトと $4016 オープンバス E2E",
            test_joypad_script_and_open_bus,
        ),
        (
            "Mapper 1 (MMC1) 直列シフト・RMW フィルタ・動的ミラー E2E",
            test_mmc1_mapper_e2e,
        ),
        (
            "Mapper 2 (UxROM) / Mapper 3 (CNROM) バンク切替描画 E2E",
            test_uxrom_and_cnrom_e2e,
        ),
    ];
    let (mut passed, mut failed) = (0usize, 0usize);
    for (name, f) in cases {
        match f(&bin) {
            Ok(()) => {
                passed = passed.saturating_add(1);
                Console::write_line(&format!("PASS: {name}"));
            }
            Err(msg) => {
                failed = failed.saturating_add(1);
                Console::write_line(&format!("FAIL: {name} -> {msg}"));
            }
        }
    }
    Console::write_line(&format!("E2E 集計: PASS={passed}, FAIL={failed}"));
    if failed > 0 { 1 } else { 0 }
}

dotrs::entry!(e2e_main);
