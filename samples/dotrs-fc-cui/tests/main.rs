#![no_std]
#![no_main]
#![forbid(unsafe_code)]
#![allow(non_snake_case)]
#![windows_subsystem = "console"]

extern crate alloc;

mod helpers;
mod rom_fixtures;

use alloc::format;
use alloc::string::String;
use dotrs::System::Console;
use dotrs::System::IO::{PathBuf, TempDirectory};
use dotrs_fc_cui::cart::InesRomBuilder;
use dotrs_fc_cui::domain::{CpuAddr, MapperId};

use crate::helpers::{
    ensure, find_kv, ppm_pixel_rgb, read_file_checked, read_u16_le_at, read_u32_le_at,
    resolve_binary_path, run_bin, stderr_text, stdout_text, write_file_checked,
};
use crate::rom_fixtures::{
    build_apu_5ch_rom, build_battery_sram_rom, build_cpu_precision_rom, build_joypad_echo_rom,
    build_mmc3_irq_rom, build_sprite0_split_rom,
};

fn test_01_help_errors_and_non_tty_play(bin: &PathBuf, dir: &TempDirectory) -> Result<(), String> {
    let help = run_bin(bin, &["--help"])?;
    ensure(help.success(), "--help が終了コード 0 ではありません")?;
    ensure(
        stdout_text(&help)?.contains("256x240"),
        "--help に 256x240 案内がありません",
    )?;

    // 引数なし
    let no_arg = run_bin(bin, &[])?;
    ensure(
        no_arg.exit_code() != 0 && no_arg.exit_code() != 101,
        "引数なし拒否失敗",
    )?;

    // 不正フラグ
    let bad_flag = run_bin(bin, &["run", "--unknown-flag"])?;
    ensure(
        bad_flag.exit_code() != 0 && bad_flag.exit_code() != 101,
        "不正フラグ拒否失敗",
    )?;

    // 破損マジック
    let bad_magic = dir.path().join("bad_magic.nes");
    write_file_checked(
        &bad_magic,
        b"BAD!\x01\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00",
    )?;
    let r_magic = run_bin(bin, &["inspect", "--rom", bad_magic.as_str()])?;
    ensure(
        r_magic.exit_code() != 0 && r_magic.exit_code() != 101,
        "破損マジック拒否失敗",
    )?;

    // サイズ不足 ROM
    let short_rom = dir.path().join("short.nes");
    write_file_checked(&short_rom, b"NES\x1A\x01\x00")?;
    let r_short = run_bin(bin, &["inspect", "--rom", short_rom.as_str()])?;
    ensure(
        r_short.exit_code() != 0 && r_short.exit_code() != 101,
        "サイズ不足拒否失敗",
    )?;

    // 未対応マッパー 99
    let unsupported = dir.path().join("m99.nes");
    let m99_bytes = InesRomBuilder::new(MapperId::new(99), 1, 0)
        .write_prg_at(CpuAddr::new(0x8000), &[0x02])
        .with_reset_vector(CpuAddr::new(0x8000))
        .build_bytes();
    write_file_checked(&unsupported, &m99_bytes)?;
    let r_m99 = run_bin(bin, &["run", "--rom", unsupported.as_str()])?;
    ensure(
        r_m99.exit_code() != 0 && r_m99.exit_code() != 101,
        "未対応マッパー拒否失敗",
    )?;

    // 破損 .state ファイル
    let good_rom = dir.path().join("good.nes");
    write_file_checked(&good_rom, &build_cpu_precision_rom())?;
    let bad_state = dir.path().join("bad.state");
    write_file_checked(&bad_state, b"DFCS\x01\x00\x00\x00corrupt_state_bytes")?;
    let r_state = run_bin(
        bin,
        &[
            "run",
            "--rom",
            good_rom.as_str(),
            "--load-state",
            bad_state.as_str(),
        ],
    )?;
    ensure(
        r_state.exit_code() != 0 && r_state.exit_code() != 101,
        "破損 state 拒否失敗",
    )?;

    // 非 TTY サブプロセスでの play 安全拒否
    let r_play = run_bin(bin, &[good_rom.as_str()])?;
    ensure(
        r_play.exit_code() != 0 && r_play.exit_code() != 101,
        "非 TTY play 拒否失敗",
    )?;
    ensure(
        !stderr_text(&r_play)?.trim().is_empty(),
        "非 TTY 案内 stderr が空です",
    )?;
    Ok(())
}

fn test_02_selftest(bin: &PathBuf) -> Result<(), String> {
    let out = run_bin(bin, &["selftest"])?;
    ensure(out.success(), "selftest が失敗しました")?;
    let text = stdout_text(&out)?;
    ensure(
        text.contains("selftest=PASS total=8"),
        "selftest=PASS total=8 が見つかりません",
    )?;
    Ok(())
}

fn test_03_inspect_and_trace_cpu(bin: &PathBuf, dir: &TempDirectory) -> Result<(), String> {
    let rom = dir.path().join("cpu.nes");
    write_file_checked(&rom, &build_cpu_precision_rom())?;

    let ins = run_bin(bin, &["inspect", "--rom", rom.as_str()])?;
    ensure(ins.success(), "inspect 失敗")?;
    let ins_txt = stdout_text(&ins)?;
    ensure(
        find_kv(ins_txt, "mapper_name") == Some("NROM"),
        "mapper_name 不一致",
    )?;
    ensure(
        find_kv(ins_txt, "mapper_supported") == Some("true"),
        "mapper_supported 不一致",
    )?;
    ensure(
        find_kv(ins_txt, "vector_reset") == Some("8000"),
        "vector_reset 不一致",
    )?;

    let tr = run_bin(
        bin,
        &[
            "trace",
            "--rom",
            rom.as_str(),
            "--max-steps",
            "50",
            "--peek",
            "0010:4",
        ],
    )?;
    ensure(tr.success(), "trace 失敗")?;
    let tr_txt = stdout_text(&tr)?;
    ensure(
        find_kv(tr_txt, "stop_reason") == Some("Halted"),
        "stop_reason 不一致",
    )?;
    ensure(
        find_kv(tr_txt, "halted_opcode") == Some("02"),
        "halted_opcode 不一致",
    )?;
    ensure(
        find_kv(tr_txt, "peek[0010:4]") == Some("0A090A0A"),
        "CPU peek 結果不一致",
    )?;
    ensure(
        tr_txt.contains("SL:") && tr_txt.contains("DOT:"),
        "trace SL/DOT 列欠落",
    )?;
    Ok(())
}

fn test_04_ppu_sprite0_split_ppm(bin: &PathBuf, dir: &TempDirectory) -> Result<(), String> {
    let rom = dir.path().join("spr0.nes");
    let ppm_path = dir.path().join("frame.ppm");
    write_file_checked(&rom, &build_sprite0_split_rom())?;

    let out = run_bin(
        bin,
        &[
            "run",
            "--rom",
            rom.as_str(),
            "--frames",
            "3",
            "--out",
            ppm_path.as_str(),
        ],
    )?;
    ensure(out.success(), "Sprite 0 run 失敗")?;
    let txt = stdout_text(&out)?;
    ensure(find_kv(txt, "frames") == Some("3"), "frames != 3")?;
    let crc = find_kv(txt, "frame_rgb_crc32").ok_or("frame_rgb_crc32 欠落")?;
    ensure(crc.len() == 8, "frame_rgb_crc32 桁数不正")?;

    let ppm = read_file_checked(&ppm_path)?;
    ensure(
        ppm.len() == 184_335,
        "frame.ppm サイズが 184,335B ではありません",
    )?;
    ensure(
        ppm.get(0..15) == Some(b"P6\n256 240\n255\n".as_slice()),
        "PPM ヘッダ不正",
    )?;

    let top_px = ppm_pixel_rgb(&ppm, 40, 10).ok_or("上部画素欠落")?;
    let bot_px = ppm_pixel_rgb(&ppm, 40, 180).ok_or("下部画素欠落")?;
    ensure(
        top_px != bot_px,
        "ラスタ分割後の上部・下部画素に差がありません",
    )?;
    Ok(())
}

fn test_05_joypad_script_e2e(bin: &PathBuf, dir: &TempDirectory) -> Result<(), String> {
    let rom = dir.path().join("pad.nes");
    write_file_checked(&rom, &build_joypad_echo_rom())?;

    let r1 = run_bin(
        bin,
        &[
            "run",
            "--rom",
            rom.as_str(),
            "--frames",
            "4",
            "--input",
            "4:Right+A",
            "--input-p2",
            "4:Left+B",
            "--peek",
            "6000:4",
        ],
    )?;
    let r2 = run_bin(
        bin,
        &[
            "run",
            "--rom",
            rom.as_str(),
            "--frames",
            "4",
            "--input",
            "4:Start",
            "--input-p2",
            "4:Select",
            "--peek",
            "6000:4",
        ],
    )?;
    ensure(r1.success() && r2.success(), "joypad run 失敗")?;
    let t1 = stdout_text(&r1)?;
    let t2 = stdout_text(&r2)?;
    let p1 = find_kv(t1, "peek[6000:4]").ok_or("r1 peek 欠落")?;
    let p2 = find_kv(t2, "peek[6000:4]").ok_or("r2 peek 欠落")?;
    ensure(
        p1 != p2,
        "異なる入力スクリプトで peek[6000:4] が変化していません",
    )?;
    ensure(
        find_kv(t1, "frame_rgb_crc32") != find_kv(t2, "frame_rgb_crc32"),
        "異なる入力スクリプトで frame_rgb_crc32 が変化していません",
    )?;
    Ok(())
}

fn test_06_apu_wav_determinism(bin: &PathBuf, dir: &TempDirectory) -> Result<(), String> {
    let rom = dir.path().join("apu.nes");
    let wav1 = dir.path().join("s1.wav");
    let wav2 = dir.path().join("s2.wav");
    write_file_checked(&rom, &build_apu_5ch_rom())?;

    let r1 = run_bin(
        bin,
        &[
            "run",
            "--rom",
            rom.as_str(),
            "--frames",
            "12",
            "--wav",
            wav1.as_str(),
        ],
    )?;
    let r2 = run_bin(
        bin,
        &[
            "run",
            "--rom",
            rom.as_str(),
            "--frames",
            "12",
            "--wav",
            wav2.as_str(),
        ],
    )?;
    ensure(r1.success() && r2.success(), "APU run 失敗")?;
    let crc1 = find_kv(stdout_text(&r1)?, "audio_pcm_crc32").ok_or("crc1 欠落")?;
    let crc2 = find_kv(stdout_text(&r2)?, "audio_pcm_crc32").ok_or("crc2 欠落")?;
    ensure(crc1 == crc2, "APU audio_pcm_crc32 が 2 回で一致しません")?;

    let bytes = read_file_checked(&wav1)?;
    ensure(bytes.len() > 44, "WAV ファイルサイズが不足しています")?;
    ensure(
        bytes.get(0..4) == Some(b"RIFF".as_slice()),
        "RIFF マジック不正",
    )?;
    ensure(
        bytes.get(8..12) == Some(b"WAVE".as_slice()),
        "WAVE マジック不正",
    )?;
    ensure(
        read_u16_le_at(&bytes, 22) == Some(1),
        "Mono チャンネル数不正",
    )?;
    ensure(
        read_u32_le_at(&bytes, 24) == Some(44_100),
        "サンプルレート不正",
    )?;
    ensure(read_u16_le_at(&bytes, 34) == Some(16), "ビット深度不正")?;
    let pcm = bytes.get(44..).ok_or("PCM 欠落")?;
    ensure(pcm.iter().any(|&b| b != 0), "APU PCM 波形が無音です")?;
    Ok(())
}

fn test_07_mmc3_scanline_irq(bin: &PathBuf, dir: &TempDirectory) -> Result<(), String> {
    let rom = dir.path().join("mmc3.nes");
    write_file_checked(&rom, &build_mmc3_irq_rom())?;

    let r = run_bin(
        bin,
        &[
            "run",
            "--rom",
            rom.as_str(),
            "--frames",
            "2",
            "--peek",
            "6000:1",
        ],
    )?;
    ensure(r.success(), "MMC3 run 失敗")?;
    let rt = stdout_text(&r)?;
    ensure(find_kv(rt, "mapper") == Some("4"), "MMC3 mapper != 4")?;
    ensure(
        find_kv(rt, "mirroring") == Some("Horizontal"),
        "MMC3 動的ミラー切替未反映",
    )?;
    ensure(
        find_kv(rt, "peek[6000:1]") != Some("00"),
        "MMC3 IRQ ハンドラが実行されていません",
    )?;

    let tr = run_bin(
        bin,
        &[
            "trace",
            "--rom",
            rom.as_str(),
            "--max-steps",
            "5000",
            "--events-only",
        ],
    )?;
    ensure(tr.success(), "MMC3 trace 失敗")?;
    ensure(
        stdout_text(&tr)?.contains("MMC3_IRQ"),
        "trace --events-only に MMC3_IRQ が出力されていません",
    )?;
    Ok(())
}

fn test_08_sram_and_state_determinism(bin: &PathBuf, dir: &TempDirectory) -> Result<(), String> {
    let rom = dir.path().join("sram.nes");
    let sav = dir.path().join("game.sav");
    let state = dir.path().join("mid.state");
    write_file_checked(&rom, &build_battery_sram_rom())?;

    // バッテリー SRAM 引き継ぎ検証
    let s1 = run_bin(
        bin,
        &[
            "run",
            "--rom",
            rom.as_str(),
            "--frames",
            "2",
            "--sram",
            sav.as_str(),
            "--peek",
            "6000:1",
        ],
    )?;
    ensure(s1.success(), "SRAM 1回目失敗")?;
    ensure(
        read_file_checked(&sav)?.len() == 8_192,
        "game.sav サイズ不正",
    )?;
    let s2 = run_bin(
        bin,
        &[
            "run",
            "--rom",
            rom.as_str(),
            "--frames",
            "2",
            "--sram",
            sav.as_str(),
            "--peek",
            "6000:1",
        ],
    )?;
    ensure(s2.success(), "SRAM 2回目失敗")?;
    ensure(
        find_kv(stdout_text(&s1)?, "peek[6000:1]") == Some("05"),
        "SRAM 1回目値不正",
    )?;
    ensure(
        find_kv(stdout_text(&s2)?, "peek[6000:1]") == Some("0A"),
        "SRAM 2回目引き継ぎ不正",
    )?;

    // 連続 10 フレーム実行 vs 5 フレーム保存 -> 5 フレーム再開の完全一致
    let full = run_bin(bin, &["run", "--rom", rom.as_str(), "--frames", "10"])?;
    let part1 = run_bin(
        bin,
        &[
            "run",
            "--rom",
            rom.as_str(),
            "--frames",
            "5",
            "--save-state",
            state.as_str(),
        ],
    )?;
    let part2 = run_bin(
        bin,
        &[
            "run",
            "--rom",
            rom.as_str(),
            "--frames",
            "5",
            "--load-state",
            state.as_str(),
        ],
    )?;
    ensure(
        full.success() && part1.success() && part2.success(),
        "State 実行失敗",
    )?;
    let ft = stdout_text(&full)?;
    let p2t = stdout_text(&part2)?;
    ensure(
        find_kv(ft, "frame_rgb_crc32") == find_kv(p2t, "frame_rgb_crc32"),
        "State 再開後の frame_rgb_crc32 不一致",
    )?;
    ensure(
        find_kv(ft, "audio_pcm_crc32") == find_kv(p2t, "audio_pcm_crc32"),
        "State 再開後の audio_pcm_crc32 不一致",
    )?;
    ensure(
        find_kv(ft, "cpu_cycles") == find_kv(p2t, "cpu_cycles"),
        "State 再開後の cpu_cycles 不一致",
    )?;
    Ok(())
}

fn run_suite() -> Result<(), String> {
    let bin = resolve_binary_path()?;
    let temp = TempDirectory::create().map_err(|e| format!("一時ディレクトリ作成失敗: {e}"))?;

    let scenarios: [(&str, fn(&PathBuf, &TempDirectory) -> Result<(), String>); 8] = [
        (
            "01_help_errors_and_non_tty_play",
            test_01_help_errors_and_non_tty_play,
        ),
        ("02_selftest_8_suites", |b, _| test_02_selftest(b)),
        ("03_inspect_and_trace_cpu", test_03_inspect_and_trace_cpu),
        ("04_ppu_sprite0_split_ppm", test_04_ppu_sprite0_split_ppm),
        ("05_joypad_script_e2e", test_05_joypad_script_e2e),
        ("06_apu_wav_determinism", test_06_apu_wav_determinism),
        ("07_mmc3_scanline_irq", test_07_mmc3_scanline_irq),
        (
            "08_sram_and_state_determinism",
            test_08_sram_and_state_determinism,
        ),
    ];

    for (name, func) in scenarios {
        match func(&bin, &temp) {
            Ok(()) => Console::write_line(&format!("PASS: {name}")),
            Err(err) => {
                Console::write_line(&format!("FAIL: {name} -> {err}"));
                return Err(format!("{name}: {err}"));
            }
        }
    }
    Ok(())
}

fn test_main() -> i32 {
    match run_suite() {
        Ok(()) => 0,
        Err(err) => {
            Console::write_error_line(&format!("E2E 失敗: {err}"));
            1
        }
    }
}

dotrs::entry!(test_main);
