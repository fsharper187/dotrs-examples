#![no_std]
#![no_main]
#![forbid(unsafe_code)]
#![allow(non_snake_case)]
#![windows_subsystem = "console"]

extern crate alloc;

use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::String;
use dotrs::System::Diagnostics::{ProcessOutput, ProcessStartInfo, Stdio};
use dotrs::System::IO::{File, PathBuf, TempDirectory};
use dotrs::System::{Console, Environment};
use dotrs_fc_core::{
    CpuAddr, InesFormatVariant, InesRomBuilder, MapperId, Mirroring, RomBank, RomQuota,
    format_hex_u32,
};

const BIN_ENV_VAR: &str = "DOTRS_FC_CORE_BIN";
const EXE_NAME_WIN: &str = "dotrs-fc-core.exe";
const EXE_NAME_UNIX: &str = "dotrs-fc-core";
const RESET_ENTRY: CpuAddr = CpuAddr::new(0xC000);

fn resolve_binary() -> Result<PathBuf, String> {
    if let Some(val) = Environment::get_var(BIN_ENV_VAR)
        && !val.is_empty()
    {
        return Ok(PathBuf::from(val));
    }
    if let Some(val) = option_env!("CARGO_BIN_EXE_dotrs-fc-core")
        && !val.is_empty()
    {
        let p = PathBuf::from(val);
        if p.exists() {
            return Ok(p);
        }
    }
    let exe_name = if Environment::is_windows() {
        EXE_NAME_WIN
    } else {
        EXE_NAME_UNIX
    };
    if let Ok(exe) = Environment::current_exe()
        && let Some(dir) = exe.parent()
    {
        let same_dir = dir.join(exe_name);
        if same_dir.exists() {
            return Ok(same_dir);
        }
        if let Some(parent) = dir.parent() {
            let parent_dir = parent.join(exe_name);
            if parent_dir.exists() {
                return Ok(parent_dir);
            }
        }
    }
    Err(String::from(
        "dotrs-fc-core 実行バイナリのパスを解決できませんでした",
    ))
}

fn run_cli(bin: &PathBuf, args: &[&str]) -> Result<ProcessOutput, String> {
    let mut psi = ProcessStartInfo::new(bin.as_str())
        .stdin(Stdio::Null)
        .stdout(Stdio::Piped)
        .stderr(Stdio::Piped)
        .create_no_window(true);
    for arg in args {
        psi = psi.arg(*arg);
    }
    psi.output()
        .map_err(|err| format!("dotrs-fc-core の起動に失敗しました: {err}"))
}

fn require_success(bin: &PathBuf, args: &[&str], ctx: &str) -> Result<String, String> {
    let out = run_cli(bin, args)?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    if out.exit_code() != 0 {
        return Err(format!(
            "{ctx}: 終了コードが非 0 です (actual={})\nstdout: {}\nstderr: {}",
            out.exit_code(),
            stdout.trim(),
            stderr.trim()
        ));
    }
    Ok(String::from(stdout.as_ref()))
}

fn require_failure(bin: &PathBuf, args: &[&str], ctx: &str) -> Result<(), String> {
    let out = run_cli(bin, args)?;
    let stderr = String::from_utf8_lossy(&out.stderr);
    if out.exit_code() == 0 {
        return Err(format!("{ctx}: 異常入力なのに終了コード 0 を返しました"));
    }
    ensure_true(
        !stderr.trim().is_empty(),
        &format!("{ctx}: 標準エラー出力が空です"),
    )
}

fn ensure_true(cond: bool, msg: &str) -> Result<(), String> {
    if cond { Ok(()) } else { Err(String::from(msg)) }
}

fn ensure_eq_str(actual: &str, expected: &str, label: &str) -> Result<(), String> {
    if actual == expected {
        Ok(())
    } else {
        Err(format!(
            "{label}: 不一致 (expected='{expected}', actual='{actual}')"
        ))
    }
}

fn parse_kv(stdout: &str) -> BTreeMap<&str, &str> {
    let mut map = BTreeMap::new();
    for raw in stdout.lines() {
        let line = raw.trim_end_matches('\r');
        if let Some((k, v)) = line.split_once('=') {
            map.insert(k, v);
        }
    }
    map
}

fn kv_get<'a>(map: &'a BTreeMap<&'a str, &'a str>, key: &str) -> Result<&'a str, String> {
    map.get(key)
        .copied()
        .ok_or_else(|| format!("出力にキー '{key}' が含まれていません"))
}

fn write_temp_rom(dir: &TempDirectory, name: &str, bytes: &[u8]) -> Result<PathBuf, String> {
    let path = dir.path().join(name);
    File::write_all_bytes(&path, bytes)
        .map_err(|err| format!("一時 ROM 書き込み失敗 ({name}): {err}"))?;
    Ok(path)
}

fn test_help_and_error_guards(bin: &PathBuf) -> Result<(), String> {
    let help = require_success(bin, &["--help"], "--help")?;
    ensure_true(
        help.contains("inspect")
            && help.contains("disasm")
            && help.contains("trace")
            && help.contains("selftest"),
        "--help に必須サブコマンド一覧が含まれていません",
    )?;

    require_failure(bin, &[], "引数なし")?;
    require_failure(bin, &["--unknown"], "未知フラグ")?;

    let tmp = TempDirectory::create().map_err(|e| format!("一時ディレクトリ作成失敗: {e}"))?;
    let missing = tmp.path().join("missing.nes");
    require_failure(
        bin,
        &["inspect", "--rom", missing.as_str()],
        "存在しないファイル",
    )?;

    let bad_magic = write_temp_rom(&tmp, "bad_magic.nes", b"NOPE0123456789ABCDEF")?;
    require_failure(
        bin,
        &["inspect", "--rom", bad_magic.as_str()],
        "不正マジック",
    )?;

    let truncated = write_temp_rom(&tmp, "truncated.nes", b"NES\x1A\x01\x00\x00\x00")?;
    require_failure(
        bin,
        &["inspect", "--rom", truncated.as_str()],
        "切り詰め ROM",
    )?;

    let mapper99_bytes = InesRomBuilder::nrom_128()
        .with_mapper_id(MapperId::new(99))
        .with_reset_vector(RESET_ENTRY)
        .build_bytes();
    let mapper99 = write_temp_rom(&tmp, "mapper99.nes", &mapper99_bytes)?;
    require_failure(
        bin,
        &["trace", "--rom", mapper99.as_str()],
        "未対応マッパー trace",
    )?;

    let insp = require_success(
        bin,
        &["inspect", "--rom", mapper99.as_str()],
        "mapper99 inspect",
    )?;
    let kv = parse_kv(&insp);
    ensure_eq_str(kv_get(&kv, "mapper")?, "99", "mapper99 id")?;
    ensure_eq_str(
        kv_get(&kv, "mapper_supported")?,
        "false",
        "mapper99 supported",
    )?;
    Ok(())
}

fn test_selftest_command(bin: &PathBuf) -> Result<(), String> {
    let stdout = require_success(bin, &["selftest"], "selftest")?;
    ensure_true(
        stdout.contains("selftest=PASS total=7"),
        &format!("selftest 完了行が不正です: {stdout}"),
    )?;
    ensure_true(
        stdout.lines().filter(|l| l.starts_with("PASS:")).count() == 7,
        "selftest の PASS 行数が 7 件ではありません",
    )
}

fn test_inspect_formats(bin: &PathBuf) -> Result<(), String> {
    let tmp = TempDirectory::create().map_err(|e| format!("一時ディレクトリ作成失敗: {e}"))?;

    // NROM-128 + CHR-RAM
    let rom128_bytes = InesRomBuilder::nrom_128()
        .with_mirroring(Mirroring::Vertical)
        .with_nmi_vector(CpuAddr::new(0xC100))
        .with_reset_vector(CpuAddr::new(0xC000))
        .with_irq_vector(CpuAddr::new(0xC200))
        .build_bytes();
    let rom128_path = write_temp_rom(&tmp, "nrom128.nes", &rom128_bytes)?;
    let prg128_slice = rom128_bytes
        .get(RomQuota::HEADER_BYTES..)
        .ok_or_else(|| String::from("NROM-128 PRG スライス取得失敗"))?;
    let expected_crc128 = format_hex_u32(RomBank::from_slice(prg128_slice).crc32());

    let out128 = require_success(
        bin,
        &["inspect", "--rom", rom128_path.as_str()],
        "inspect 128",
    )?;
    let kv128 = parse_kv(&out128);
    ensure_eq_str(kv_get(&kv128, "format")?, "iNES1.0", "128 format")?;
    ensure_eq_str(kv_get(&kv128, "mapper")?, "0", "128 mapper")?;
    ensure_eq_str(kv_get(&kv128, "mapper_supported")?, "true", "128 supported")?;
    ensure_eq_str(kv_get(&kv128, "mirroring")?, "Vertical", "128 mirroring")?;
    ensure_eq_str(kv_get(&kv128, "trainer")?, "false", "128 trainer")?;
    ensure_eq_str(kv_get(&kv128, "prg_rom_bytes")?, "16384", "128 prg")?;
    ensure_eq_str(kv_get(&kv128, "chr_rom_bytes")?, "0", "128 chr_rom")?;
    ensure_eq_str(kv_get(&kv128, "chr_ram_bytes")?, "8192", "128 chr_ram")?;
    ensure_eq_str(kv_get(&kv128, "prg_crc32")?, &expected_crc128, "128 crc32")?;
    ensure_eq_str(kv_get(&kv128, "vector_nmi")?, "C100", "128 nmi")?;
    ensure_eq_str(kv_get(&kv128, "vector_reset")?, "C000", "128 reset")?;
    ensure_eq_str(kv_get(&kv128, "vector_irq")?, "C200", "128 irq")?;

    // NROM-256 + 8KB CHR-ROM + 512B Trainer + NES 2.0
    let rom256_bytes = InesRomBuilder::nrom_256()
        .with_format(InesFormatVariant::Nes20)
        .with_mirroring(Mirroring::FourScreen)
        .with_battery(true)
        .with_trainer_fill(0xAA)
        .with_chr_rom_fill(0x55)
        .with_reset_vector(CpuAddr::new(0x8000))
        .build_bytes();
    let rom256_path = write_temp_rom(&tmp, "nrom256.nes", &rom256_bytes)?;
    let out256 = require_success(
        bin,
        &["inspect", "--rom", rom256_path.as_str()],
        "inspect 256",
    )?;
    let kv256 = parse_kv(&out256);
    ensure_eq_str(kv_get(&kv256, "format")?, "NES2.0", "256 format")?;
    ensure_eq_str(kv_get(&kv256, "mirroring")?, "FourScreen", "256 mirroring")?;
    ensure_eq_str(kv_get(&kv256, "battery")?, "true", "256 battery")?;
    ensure_eq_str(kv_get(&kv256, "trainer")?, "true", "256 trainer")?;
    ensure_eq_str(kv_get(&kv256, "prg_rom_bytes")?, "32768", "256 prg")?;
    ensure_eq_str(kv_get(&kv256, "chr_rom_bytes")?, "8192", "256 chr_rom")?;
    ensure_eq_str(kv_get(&kv256, "chr_ram_bytes")?, "0", "256 chr_ram")?;
    ensure_eq_str(kv_get(&kv256, "vector_reset")?, "8000", "256 reset")?;
    Ok(())
}

fn test_disasm_official_and_unofficial(bin: &PathBuf) -> Result<(), String> {
    let tmp = TempDirectory::create().map_err(|e| format!("一時ディレクトリ作成失敗: {e}"))?;
    let code: [u8; 10] = [
        0xA9, 0x42, // LDA #$42
        0xA7, 0x10, // *LAX $10
        0xE7, 0x20, // *ISB $20
        0x0C, 0x34, 0x12, // *NOP $1234
        0x02, // *JAM
    ];
    let rom = InesRomBuilder::nrom_128()
        .write_prg_at(RESET_ENTRY, &code)
        .with_reset_vector(RESET_ENTRY)
        .build_bytes();
    let path = write_temp_rom(&tmp, "disasm.nes", &rom)?;
    let out = require_success(
        bin,
        &[
            "disasm",
            "--rom",
            path.as_str(),
            "--addr",
            "C000",
            "--count",
            "5",
        ],
        "disasm",
    )?;
    ensure_true(
        out.contains("C000  A9 42     LDA #$42"),
        "LDA 逆アセンブル不一致",
    )?;
    ensure_true(
        out.contains("C002  A7 10    *LAX $10"),
        "*LAX 逆アセンブル不一致",
    )?;
    ensure_true(
        out.contains("C004  E7 20    *ISB $20"),
        "*ISB 逆アセンブル不一致",
    )?;
    ensure_true(
        out.contains("C006  0C 34 12 *NOP $1234"),
        "*NOP 逆アセンブル不一致",
    )?;
    ensure_true(
        out.contains("C009  02       *JAM"),
        "*JAM 逆アセンブル不一致",
    )
}

fn test_alu_no_bcd_and_branch_cycles(bin: &PathBuf) -> Result<(), String> {
    let tmp = TempDirectory::create().map_err(|e| format!("一時ディレクトリ作成失敗: {e}"))?;
    let rom = InesRomBuilder::nrom_128()
        .write_prg_at(
            CpuAddr::new(0xC000),
            &[
                0xF8, // SED (2)
                0x18, // CLC (2)
                0xA9, 0x09, // LDA #$09 (2)
                0x69, 0x05, // ADC #$05 -> 0E 非 BCD (2)
                0x8D, 0x00, 0x60, // STA $6000 (4)
                0x38, // SEC (2)
                0xA9, 0x10, // LDA #$10 (2)
                0xE9, 0x01, // SBC #$01 -> 0F 非 BCD (2)
                0x8D, 0x01, 0x60, // STA $6001 (4)
                0x4C, 0xFA, 0xC0, // JMP $C0FA (3)
            ],
        )
        .write_prg_at(
            CpuAddr::new(0xC0FA),
            &[
                0x90, 0x02, // BCC $C0FE (不成立: C=1, 2 サイクル)
                0xB0,
                0x03, // BCS $C101 (next_pc=$C0FE -> ページ跨ぎ成立: 2+2=4 サイクル)
            ],
        )
        .write_prg_at(
            CpuAddr::new(0xC101),
            &[
                0xB0,
                0x02, // BCS $C105 (next_pc=$C103 -> 同一ページ成立: 2+1=3 サイクル)
            ],
        )
        .write_prg_at(CpuAddr::new(0xC105), &[0x02]) // *JAM (2 サイクル)
        .with_reset_vector(RESET_ENTRY)
        .build_bytes();
    let path = write_temp_rom(&tmp, "alu_branch.nes", &rom)?;
    let out = require_success(
        bin,
        &[
            "trace",
            "--rom",
            path.as_str(),
            "--max-steps",
            "20",
            "--quiet",
            "--peek",
            "6000:2",
        ],
        "alu_branch trace",
    )?;
    let kv = parse_kv(&out);
    // 初期 7 + 25 + (2 + 4 + 3) + 2 = 43 サイクル
    ensure_eq_str(kv_get(&kv, "stop_reason")?, "Halted", "stop_reason")?;
    ensure_eq_str(kv_get(&kv, "halted_opcode")?, "02", "halted_opcode")?;
    ensure_eq_str(kv_get(&kv, "cycles")?, "43", "branch exact cycles")?;
    ensure_eq_str(kv_get(&kv, "peek[6000:2]")?, "0E0F", "non-BCD ADC/SBC")?;
    Ok(())
}

fn test_wrap_and_wram_mirror(bin: &PathBuf) -> Result<(), String> {
    let tmp = TempDirectory::create().map_err(|e| format!("一時ディレクトリ作成失敗: {e}"))?;
    let rom = InesRomBuilder::nrom_128()
        .write_prg_at(
            CpuAddr::new(0xC000),
            &[
                // WRAM $0010 = 0x5A（ミラー $0810, $1810 で確認）
                0xA9, 0x5A, 0x85, 0x10,
                // ($FF,X) / ($FF),Y 用ポインタ $00FF=$20, $0000=$60 -> $6020
                0xA9, 0x20, 0x85, 0xFF, 0xA9, 0x60, 0x85, 0x00, 0xA2, 0x00, 0xA9, 0x77, 0x81,
                0xFF, // $6020 = 0x77
                0xA0, 0x01, 0xA9, 0x88, 0x91, 0xFF, // $6021 = 0x88
                // 間接 JMP ($10FF): $10FF=0x00, $1000=0xC1 -> $C100（$1100=0xD2 は非参照）
                0xA9, 0x00, 0x8D, 0xFF, 0x10, 0xA9, 0xC1, 0x8D, 0x00, 0x10, 0xA9, 0xD2, 0x8D, 0x00,
                0x11, 0x6C, 0xFF, 0x10,
            ],
        )
        .write_prg_at(
            CpuAddr::new(0xC100),
            &[
                0xA9, 0xCC, 0x8D, 0x02, 0x60, // 到達証跡 $6002 = 0xCC
                0x02, // *JAM
            ],
        )
        .with_reset_vector(RESET_ENTRY)
        .build_bytes();
    let path = write_temp_rom(&tmp, "wrap.nes", &rom)?;
    let out = require_success(
        bin,
        &[
            "trace",
            "--rom",
            path.as_str(),
            "--max-steps",
            "50",
            "--quiet",
            "--peek",
            "0810",
            "--peek",
            "1810",
            "--peek",
            "6020:2",
            "--peek",
            "6002",
        ],
        "wrap trace",
    )?;
    let kv = parse_kv(&out);
    ensure_eq_str(kv_get(&kv, "stop_reason")?, "Halted", "wrap stop_reason")?;
    ensure_eq_str(kv_get(&kv, "peek[0810:1]")?, "5A", "mirror 0810")?;
    ensure_eq_str(kv_get(&kv, "peek[1810:1]")?, "5A", "mirror 1810")?;
    ensure_eq_str(kv_get(&kv, "peek[6020:2]")?, "7788", "zp indirect wrap")?;
    ensure_eq_str(kv_get(&kv, "peek[6002:1]")?, "CC", "indirect JMP wrap")?;
    Ok(())
}

fn test_brk_jsr_rts_rti(bin: &PathBuf) -> Result<(), String> {
    let tmp = TempDirectory::create().map_err(|e| format!("一時ディレクトリ作成失敗: {e}"))?;
    let sub_addr = CpuAddr::new(0xC080);
    let irq_addr = CpuAddr::new(0xC100);
    let rom = InesRomBuilder::nrom_128()
        .write_prg_at(
            CpuAddr::new(0xC000),
            &[
                0x20, 0x80, 0xC0, // JSR $C080
                0x00, 0xEA, // BRK + pad
                0xA9, 0x44, // 復帰先: LDA #$44
                0x8D, 0x03, 0x60, // STA $6003
                0x02, // *JAM
            ],
        )
        .write_prg_at(
            sub_addr,
            &[
                0xA9, 0x11, 0x8D, 0x00, 0x60, // $6000 = 0x11
                0x60, // RTS
            ],
        )
        .write_prg_at(
            irq_addr,
            &[
                0xBA, // TSX
                0xBD, 0x01,
                0x01, // LDA $0101,X (プッシュされた P: I=1, U=1, B=1 -> 0x34)
                0x8D, 0x01, 0x60, // $6001 = 0x34
                0xA9, 0x22, 0x8D, 0x02, 0x60, // $6002 = 0x22
                0x40, // RTI
            ],
        )
        .with_reset_vector(RESET_ENTRY)
        .with_irq_vector(irq_addr)
        .build_bytes();
    let path = write_temp_rom(&tmp, "interrupts.nes", &rom)?;
    let out = require_success(
        bin,
        &[
            "trace",
            "--rom",
            path.as_str(),
            "--max-steps",
            "50",
            "--quiet",
            "--peek",
            "6000:4",
        ],
        "interrupts trace",
    )?;
    let kv = parse_kv(&out);
    ensure_eq_str(kv_get(&kv, "stop_reason")?, "Halted", "irq stop_reason")?;
    ensure_eq_str(
        kv_get(&kv, "peek[6000:4]")?,
        "11342244",
        "JSR/BRK/RTI trace",
    )?;
    Ok(())
}

fn test_unofficial_and_jam_halt(bin: &PathBuf) -> Result<(), String> {
    let tmp = TempDirectory::create().map_err(|e| format!("一時ディレクトリ作成失敗: {e}"))?;
    let rom = InesRomBuilder::nrom_128()
        .write_prg_at(
            CpuAddr::new(0xC000),
            &[
                0xA9, 0x0A, 0x85, 0x10, // $10 = 0x0A
                0xA9, 0x02, 0x85, 0x12, // $12 = 0x02
                0xA9, 0x03, 0x85, 0x13, // $13 = 0x03
                0xA9, 0x06, 0x85, 0x14, // $14 = 0x06
                0xA9, 0x08, 0x85, 0x15, // $15 = 0x08
                0xA7, 0x10, // *LAX $10 -> A=0A, X=0A
                0x87, 0x11, // *SAX $11 -> $11=0A
                0xC7, 0x11, // *DCP $11 -> $11=09
                0xE7, 0x11, // *ISB $11 -> $11=0A
                0x07, 0x12, // *SLO $12 -> $12=04
                0x27, 0x13, // *RLA $13
                0x47, 0x14, // *SRE $14
                0x67, 0x15, // *RRA $15
                0xCB, 0x02, // *AXS #$02
                0x8E, 0x00, 0x60, // STX $6000
                0xA5, 0x11, 0x8D, 0x01, 0x60, // $6001 = $11 (0A)
                0xA5, 0x12, 0x8D, 0x02, 0x60, // $6002 = $12 (04)
                0xA5, 0x14, 0x8D, 0x03, 0x60, // $6003 = $14 (03)
                0x0C, 0x00, 0x02, // *NOP $0200
                0x1A, // *NOP
                0x02, // *JAM
            ],
        )
        .with_reset_vector(RESET_ENTRY)
        .build_bytes();
    let path = write_temp_rom(&tmp, "unofficial.nes", &rom)?;
    let out = require_success(
        bin,
        &[
            "trace",
            "--rom",
            path.as_str(),
            "--max-steps",
            "80",
            "--peek",
            "6000:4",
        ],
        "unofficial trace",
    )?;
    let kv = parse_kv(&out);
    ensure_true(out.contains("*LAX"), "トレースに *LAX が出力されていません")?;
    ensure_true(out.contains("*JAM"), "トレースに *JAM が出力されていません")?;
    ensure_eq_str(kv_get(&kv, "stop_reason")?, "Halted", "jam stop_reason")?;
    ensure_eq_str(kv_get(&kv, "halted_opcode")?, "02", "jam opcode")?;
    ensure_eq_str(
        kv_get(&kv, "peek[6000:4]")?,
        "080A0403",
        "unofficial memory results",
    )?;
    Ok(())
}

fn run_case(
    name: &str,
    bin: &PathBuf,
    f: fn(&PathBuf) -> Result<(), String>,
    passed: &mut usize,
    failed: &mut usize,
) {
    match f(bin) {
        Ok(()) => {
            *passed = passed.saturating_add(1);
            Console::write_line(&format!("PASS: {name}"));
        }
        Err(msg) => {
            *failed = failed.saturating_add(1);
            Console::write_line(&format!("FAIL: {name} -> {msg}"));
        }
    }
}

fn e2e_main() -> i32 {
    let bin = match resolve_binary() {
        Ok(p) => p,
        Err(msg) => {
            Console::write_line(&format!("FAIL: バイナリ解決 -> {msg}"));
            return 1;
        }
    };

    let mut passed = 0usize;
    let mut failed = 0usize;

    run_case(
        "CLI ヘルプと異常系・破損 ROM 防御",
        &bin,
        test_help_and_error_guards,
        &mut passed,
        &mut failed,
    );
    run_case(
        "selftest サブコマンド完走",
        &bin,
        test_selftest_command,
        &mut passed,
        &mut failed,
    );
    run_case(
        "inspect による NROM-128 / NROM-256 / NES 2.0 診断",
        &bin,
        test_inspect_formats,
        &mut passed,
        &mut failed,
    );
    run_case(
        "disasm による公式・非公式命令逆アセンブル",
        &bin,
        test_disasm_official_and_unofficial,
        &mut passed,
        &mut failed,
    );
    run_case(
        "公式 ALU・2A03 BCD 無効・分岐ページ跨ぎサイクル精度 E2E",
        &bin,
        test_alu_no_bcd_and_branch_cycles,
        &mut passed,
        &mut failed,
    );
    run_case(
        "ハードウェア折り返し仕様と WRAM ミラー E2E",
        &bin,
        test_wrap_and_wram_mirror,
        &mut passed,
        &mut failed,
    );
    run_case(
        "BRK / JSR / RTS / RTI スタック割り込み遷移 E2E",
        &bin,
        test_brk_jsr_rts_rti,
        &mut passed,
        &mut failed,
    );
    run_case(
        "非公式オペコード実行と *JAM 安全停止 E2E",
        &bin,
        test_unofficial_and_jam_halt,
        &mut passed,
        &mut failed,
    );

    Console::write_line(&format!("E2E 集計: PASS={passed}, FAIL={failed}"));
    if failed > 0 { 1 } else { 0 }
}

dotrs::entry!(e2e_main);
