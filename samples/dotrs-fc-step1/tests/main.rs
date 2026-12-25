#![no_std]
#![no_main]
#![forbid(unsafe_code)]
#![allow(non_snake_case)]
#![windows_subsystem = "console"]

extern crate alloc;

use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use dotrs::System::Diagnostics::{ProcessOutput, ProcessStartInfo, Stdio};
use dotrs::System::IO::Hashing::Crc32;
use dotrs::System::IO::{File, PathBuf, TempDirectory};
use dotrs::System::{Console, Environment};
use dotrs_fc_core::{CpuAddr, InesRomBuilder, MapperId, Mirroring, RomQuota, format_hex_u32};
use dotrs_fc_step1::{
    NesSystemPalette, PpuMemoryMap, RgbColor, ScreenGeometry, patch_ines_chr_tile,
};

const BIN_ENV_VAR: &str = "DOTRS_FC_STEP1_BIN";
const EXE_NAME_WIN: &str = "dotrs-fc-step1.exe";
const EXE_NAME_UNIX: &str = "dotrs-fc-step1";
const RESET_ENTRY: CpuAddr = CpuAddr::new(0xC000);
const NMI_ENTRY: CpuAddr = CpuAddr::new(0xC200);
const ASCII_ESC_BYTE: u8 = 0x1B;

const SOLID_PAT1_TILE: [u8; 16] = [
    0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
];
const SOLID_PAT2_TILE: [u8; 16] = [
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF,
];
const SOLID_PAT3_TILE: [u8; 16] = [
    0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF,
];
const STRIPE_TILE: [u8; 16] = [
    0xF0, 0xF0, 0xF0, 0xF0, 0xF0, 0xF0, 0xF0, 0xF0, 0xF0, 0xF0, 0xF0, 0xF0, 0xF0, 0xF0, 0xF0, 0xF0,
];

/// 相対分岐・ジャンプ計算ミスを防ぐ最小 6502 コードビルダです。
struct CodeBuilder {
    base: u16,
    bytes: Vec<u8>,
}

impl CodeBuilder {
    fn new(base: CpuAddr) -> Self {
        Self {
            base: base.raw(),
            bytes: Vec::new(),
        }
    }

    fn pc(&self) -> u16 {
        self.base.wrapping_add(self.bytes.len() as u16)
    }

    fn emit(&mut self, slice: &[u8]) {
        self.bytes.extend_from_slice(slice);
    }

    fn emit_ppu_addr(&mut self, addr: u16) {
        self.emit(&[
            0xA9,
            (addr >> 8) as u8,
            0x8D,
            0x06,
            0x20,
            0xA9,
            addr as u8,
            0x8D,
            0x06,
            0x20,
        ]);
    }

    fn emit_ppu_write(&mut self, val: u8) {
        self.emit(&[0xA9, val, 0x8D, 0x07, 0x20]);
    }

    fn emit_jmp_self(&mut self) {
        let here = self.pc();
        self.emit(&[0x4C, here as u8, (here >> 8) as u8]);
    }

    fn emit_branch_back(&mut self, opcode: u8, target: u16) {
        let rel = (target as i32).wrapping_sub(self.pc().wrapping_add(2) as i32) as i8;
        self.emit(&[opcode, rel as u8]);
    }

    fn emit_bne_forward(&mut self) -> usize {
        let pos = self.bytes.len();
        self.emit(&[0xD0, 0x00]);
        pos
    }

    fn patch_branch_here(&mut self, branch_pos: usize) {
        let rel =
            (self.bytes.len() as i32).wrapping_sub((branch_pos as i32).saturating_add(2)) as i8;
        if let Some(slot) = self.bytes.get_mut(branch_pos.saturating_add(1)) {
            *slot = rel as u8;
        }
    }

    fn finish(self) -> Vec<u8> {
        self.bytes
    }
}

fn resolve_binary() -> Result<PathBuf, String> {
    if let Some(val) = Environment::get_var(BIN_ENV_VAR)
        && !val.is_empty()
    {
        return Ok(PathBuf::from(val));
    }
    if let Some(val) = option_env!("CARGO_BIN_EXE_dotrs-fc-step1")
        && !val.is_empty()
        && PathBuf::from(val).exists()
    {
        return Ok(PathBuf::from(val));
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
        if let Some(parent) = dir.parent()
            && parent.join(exe_name).exists()
        {
            return Ok(parent.join(exe_name));
        }
    }
    Err(String::from(
        "dotrs-fc-step1 実行バイナリのパスを解決できませんでした",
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
        .map_err(|err| format!("dotrs-fc-step1 起動失敗: {err}"))
}

fn require_success(bin: &PathBuf, args: &[&str], ctx: &str) -> Result<String, String> {
    let out = run_cli(bin, args)?;
    ensure_true(
        !out.stdout.contains(&ASCII_ESC_BYTE) && !out.stderr.contains(&ASCII_ESC_BYTE),
        &format!("{ctx}: ANSI エスケープ文字が混入しています"),
    )?;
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
    ensure_true(
        out.exit_code() != 0,
        &format!("{ctx}: 異常入力で終了コード 0"),
    )?;
    ensure_true(
        !stderr.trim().is_empty(),
        &format!("{ctx}: 標準エラーが空です"),
    )
}

fn ensure_true(cond: bool, msg: &str) -> Result<(), String> {
    if cond { Ok(()) } else { Err(String::from(msg)) }
}

fn ensure_eq_str(actual: &str, expected: &str, label: &str) -> Result<(), String> {
    ensure_true(
        actual == expected,
        &format!("{label}: 不一致 (expected='{expected}', actual='{actual}')"),
    )
}

fn ensure_eq_rgb(actual: RgbColor, expected: RgbColor, label: &str) -> Result<(), String> {
    ensure_true(
        actual == expected,
        &format!(
            "{label}: RGB 不一致 (expected=({},{},{}), actual=({},{},{}))",
            expected.r, expected.g, expected.b, actual.r, actual.g, actual.b
        ),
    )
}

fn parse_kv(stdout: &str) -> BTreeMap<&str, &str> {
    stdout
        .lines()
        .filter_map(|raw| raw.trim_end_matches('\r').split_once('='))
        .collect()
}

fn kv_get<'a>(map: &'a BTreeMap<&'a str, &'a str>, key: &str) -> Result<&'a str, String> {
    map.get(key)
        .copied()
        .ok_or_else(|| format!("出力にキー '{key}' がありません"))
}

fn make_temp_dir() -> Result<TempDirectory, String> {
    TempDirectory::create().map_err(|e| format!("一時ディレクトリ作成失敗: {e}"))
}

fn write_temp_rom(dir: &TempDirectory, name: &str, bytes: &[u8]) -> Result<PathBuf, String> {
    let path = dir.path().join(name);
    File::write_all_bytes(&path, bytes).map_err(|e| format!("ROM 書込失敗 ({name}): {e}"))?;
    Ok(path)
}

fn patch_tile0(rom: &mut [u8], tile: u8, data: &[u8; PpuMemoryMap::CHR_TILE_BYTES]) -> bool {
    patch_ines_chr_tile(rom, RomQuota::PRG_ROM_UNIT_BYTES, false, 0, tile, data)
}

fn render_to_ppm(
    bin: &PathBuf,
    rom: &PathBuf,
    ppm: &PathBuf,
    frames: &str,
    ascii: bool,
    ctx: &str,
) -> Result<(String, Vec<u8>), String> {
    let mut args = alloc::vec![
        "render",
        "--rom",
        rom.as_str(),
        "--frames",
        frames,
        "--out",
        ppm.as_str()
    ];
    if ascii {
        args.push("--ascii");
    }
    let out = require_success(bin, &args, ctx)?;
    let bytes = File::read_all_bytes(ppm).map_err(|e| format!("PPM 読込失敗: {e}"))?;
    ensure_true(
        bytes.len() == ScreenGeometry::PPM_TOTAL_BYTES,
        &format!("PPM サイズ不一致: {}", bytes.len()),
    )?;
    let header = bytes
        .get(0..ScreenGeometry::PPM_HEADER_BYTES)
        .ok_or_else(|| String::from("PPM ヘッダ取得失敗"))?;
    ensure_true(header == ScreenGeometry::PPM_HEADER, "PPM ヘッダ不正")?;
    Ok((out, bytes))
}

fn ppm_pixel_rgb(ppm_bytes: &[u8], x: usize, y: usize) -> Result<RgbColor, String> {
    let idx = y
        .saturating_mul(ScreenGeometry::WIDTH)
        .saturating_add(x)
        .saturating_mul(ScreenGeometry::RGB_CHANNELS);
    let base = ScreenGeometry::PPM_HEADER_BYTES.saturating_add(idx);
    let r = ppm_bytes
        .get(base)
        .copied()
        .ok_or_else(|| String::from("PPM R 範囲外"))?;
    let g = ppm_bytes
        .get(base.saturating_add(1))
        .copied()
        .ok_or_else(|| String::from("PPM G 範囲外"))?;
    let b = ppm_bytes
        .get(base.saturating_add(2))
        .copied()
        .ok_or_else(|| String::from("PPM B 範囲外"))?;
    Ok(RgbColor::new(r, g, b))
}

fn ppm_payload_crc32(ppm_bytes: &[u8]) -> Result<String, String> {
    let payload = ppm_bytes
        .get(ScreenGeometry::PPM_HEADER_BYTES..)
        .ok_or_else(|| String::from("PPM ペイロード取得失敗"))?;
    Ok(format_hex_u32(Crc32::hash_to_u32(payload)))
}

fn test_help_and_error_guards(bin: &PathBuf) -> Result<(), String> {
    let help = require_success(bin, &["--help"], "--help")?;
    ensure_true(
        help.contains("render")
            && help.contains("trace-ppu")
            && help.contains("chr-dump")
            && help.contains("selftest"),
        "--help に必須サブコマンド一覧がありません",
    )?;
    require_failure(bin, &[], "引数なし")?;
    require_failure(bin, &["--unknown"], "未知フラグ")?;

    let tmp = make_temp_dir()?;
    let valid_path = write_temp_rom(
        &tmp,
        "valid.nes",
        &InesRomBuilder::nrom_128()
            .with_reset_vector(RESET_ENTRY)
            .build_bytes(),
    )?;
    require_failure(
        bin,
        &["render", "--rom", valid_path.as_str(), "--frames", "0"],
        "frames=0",
    )?;
    require_failure(
        bin,
        &["render", "--rom", valid_path.as_str(), "--frames", "3601"],
        "frames=3601",
    )?;
    let bad_magic = write_temp_rom(&tmp, "bad.nes", b"BAD!0123456789ABCDEF")?;
    require_failure(
        bin,
        &["render", "--rom", bad_magic.as_str()],
        "不正マジック",
    )?;
    let m4 = InesRomBuilder::nrom_128()
        .with_mapper_id(MapperId::new(4))
        .with_reset_vector(RESET_ENTRY)
        .build_bytes();
    let m4_path = write_temp_rom(&tmp, "mapper4.nes", &m4)?;
    require_failure(
        bin,
        &["render", "--rom", m4_path.as_str()],
        "未対応マッパー",
    )
}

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

fn test_chr_dump_2bpp(bin: &PathBuf) -> Result<(), String> {
    let tmp = make_temp_dir()?;
    let tile_data: [u8; 16] = [
        0xAA, 0x55, 0xF0, 0x0F, 0xFF, 0x00, 0x81, 0x00, 0xCC, 0x33, 0x0F, 0xF0, 0xFF, 0x00, 0x42,
        0x00,
    ];
    let mut rom = InesRomBuilder::nrom_128()
        .with_chr_rom_fill(0x00)
        .with_reset_vector(RESET_ENTRY)
        .build_bytes();
    ensure_true(
        patch_tile0(&mut rom, 1, &tile_data),
        "CHR タイル埋め込み失敗",
    )?;
    let path = write_temp_rom(&tmp, "chr.nes", &rom)?;
    let out = require_success(
        bin,
        &[
            "chr-dump",
            "--rom",
            path.as_str(),
            "--table",
            "0",
            "--tile",
            "1",
        ],
        "chr-dump",
    )?;
    let expected = [
        "tile=0x01 table=0",
        "321.321.",
        ".123.123",
        "11112222",
        "22221111",
        "33333333",
        "........",
        "12....21",
        "........",
    ]
    .join("\n");
    ensure_eq_str(out.trim(), &expected, "chr-dump 8x8 2bpp")
}

fn test_ppudata_delay_and_palette_mirror(bin: &PathBuf) -> Result<(), String> {
    let tmp = make_temp_dir()?;
    let mut cb = CodeBuilder::new(RESET_ENTRY);
    cb.emit(&[0x78]);
    cb.emit_ppu_addr(0x2000);
    cb.emit_ppu_write(0x5A);
    cb.emit_ppu_write(0xA5);
    cb.emit_ppu_addr(0x2F00);
    cb.emit_ppu_write(0x7E);
    cb.emit_ppu_addr(0x3F00);
    cb.emit_ppu_write(0x16);
    cb.emit_ppu_addr(0x3F10);
    cb.emit_ppu_write(0x29);
    cb.emit_ppu_addr(0x2000);
    cb.emit(&[
        0xAD, 0x07, 0x20, 0x85, 0x00, 0xAD, 0x07, 0x20, 0x85, 0x01, 0xAD, 0x07, 0x20, 0x85, 0x02,
    ]);
    cb.emit_ppu_addr(0x3F00);
    cb.emit(&[0xAD, 0x07, 0x20, 0x29, 0x3F, 0x85, 0x03]);
    cb.emit_ppu_addr(0x2000);
    cb.emit(&[0xAD, 0x07, 0x20, 0x85, 0x04]);
    let mut fails = Vec::new();
    for (zp, expected) in [
        (0x00u8, 0x00u8),
        (0x01, 0x5A),
        (0x02, 0xA5),
        (0x03, 0x29),
        (0x04, 0x7E),
    ] {
        cb.emit(&[0xA5, zp, 0xC9, expected]);
        fails.push(cb.emit_bne_forward());
    }
    cb.emit_ppu_addr(0x3F00);
    cb.emit_ppu_write(0x2A);
    cb.emit_ppu_addr(0x3F00);
    cb.emit_jmp_self();
    for pos in fails {
        cb.patch_branch_here(pos);
    }
    cb.emit_ppu_addr(0x3F00);
    cb.emit_ppu_write(0x16);
    cb.emit_ppu_addr(0x3F00);
    cb.emit_jmp_self();

    let rom = InesRomBuilder::nrom_128()
        .write_prg_at(RESET_ENTRY, &cb.finish())
        .with_reset_vector(RESET_ENTRY)
        .build_bytes();
    let rom_path = write_temp_rom(&tmp, "ppudata.nes", &rom)?;
    let (out, ppm) = render_to_ppm(
        bin,
        &rom_path,
        &tmp.path().join("ppudata.ppm"),
        "1",
        false,
        "ppudata render",
    )?;
    ensure_eq_rgb(
        ppm_pixel_rgb(&ppm, 10, 10)?,
        NesSystemPalette::lookup(0x2A),
        "ppudata PASS color",
    )?;
    ensure_eq_str(
        kv_get(&parse_kv(&out), "rgb_crc32")?,
        &ppm_payload_crc32(&ppm)?,
        "ppudata crc32",
    )
}

fn build_mirror_test_rom(mirroring: Mirroring) -> Result<Vec<u8>, String> {
    let mut cb = CodeBuilder::new(RESET_ENTRY);
    cb.emit(&[0x78]);
    cb.emit_ppu_addr(0x3F00);
    for c in [0x0F, 0x16, 0x2A, 0x11] {
        cb.emit_ppu_write(c);
    }
    for (nt_addr, tile_id) in [(0x2000u16, 1u8), (0x2400, 2), (0x2800, 3)] {
        cb.emit_ppu_addr(nt_addr);
        cb.emit(&[0xA9, tile_id, 0xA2, 32]);
        let loop_pc = cb.pc();
        cb.emit(&[0x8D, 0x07, 0x20, 0xCA]);
        cb.emit_branch_back(0xD0, loop_pc);
    }
    cb.emit(&[
        0xA9, 0x00, 0x8D, 0x00, 0x20, 0x8D, 0x05, 0x20, 0x8D, 0x05, 0x20, 0xA9, 0x0A, 0x8D, 0x01,
        0x20,
    ]);
    cb.emit_jmp_self();

    let mut rom = InesRomBuilder::nrom_128()
        .with_mirroring(mirroring)
        .with_chr_rom_fill(0x00)
        .write_prg_at(RESET_ENTRY, &cb.finish())
        .with_reset_vector(RESET_ENTRY)
        .build_bytes();
    ensure_true(
        patch_tile0(&mut rom, 1, &SOLID_PAT1_TILE)
            && patch_tile0(&mut rom, 2, &SOLID_PAT2_TILE)
            && patch_tile0(&mut rom, 3, &SOLID_PAT3_TILE),
        "ミラー検証 CHR 埋め込み失敗",
    )?;
    Ok(rom)
}

fn test_horizontal_vs_vertical_mirroring(bin: &PathBuf) -> Result<(), String> {
    let tmp = make_temp_dir()?;
    let h_rom = write_temp_rom(
        &tmp,
        "mirror_h.nes",
        &build_mirror_test_rom(Mirroring::Horizontal)?,
    )?;
    let v_rom = write_temp_rom(
        &tmp,
        "mirror_v.nes",
        &build_mirror_test_rom(Mirroring::Vertical)?,
    )?;
    let (h_out, h_ppm) = render_to_ppm(
        bin,
        &h_rom,
        &tmp.path().join("h.ppm"),
        "2",
        false,
        "render H",
    )?;
    let (v_out, v_ppm) = render_to_ppm(
        bin,
        &v_rom,
        &tmp.path().join("v.ppm"),
        "2",
        false,
        "render V",
    )?;
    ensure_true(
        kv_get(&parse_kv(&h_out), "rgb_crc32")? != kv_get(&parse_kv(&v_out), "rgb_crc32")?,
        "Horizontal と Vertical の CRC32 が同一です",
    )?;
    ensure_eq_rgb(
        ppm_pixel_rgb(&h_ppm, 8, 4)?,
        NesSystemPalette::lookup(0x2A),
        "Horizontal green",
    )?;
    ensure_eq_rgb(
        ppm_pixel_rgb(&v_ppm, 8, 4)?,
        NesSystemPalette::lookup(0x11),
        "Vertical blue",
    )
}

fn test_chr_ram_bg_ppm_and_ascii(bin: &PathBuf) -> Result<(), String> {
    let tmp = make_temp_dir()?;
    let mut cb = CodeBuilder::new(RESET_ENTRY);
    cb.emit(&[0x78]);
    cb.emit_ppu_addr(0x0010);
    for b in SOLID_PAT1_TILE {
        cb.emit_ppu_write(b);
    }
    cb.emit_ppu_addr(0x3F00);
    for c in [0x0F, 0x20, 0x0F, 0x0F, 0x0F, 0x11, 0x0F, 0x0F] {
        cb.emit_ppu_write(c);
    }
    cb.emit_ppu_addr(0x2000);
    for t in [0x01, 0x00, 0x01] {
        cb.emit_ppu_write(t);
    }
    cb.emit_ppu_addr(0x23C0);
    cb.emit_ppu_write(0x04);
    cb.emit(&[
        0xA9, 0x00, 0x8D, 0x00, 0x20, 0x8D, 0x05, 0x20, 0x8D, 0x05, 0x20, 0xA9, 0x0A, 0x8D, 0x01,
        0x20,
    ]);
    cb.emit_jmp_self();

    let rom = InesRomBuilder::nrom_128()
        .write_prg_at(RESET_ENTRY, &cb.finish())
        .with_reset_vector(RESET_ENTRY)
        .build_bytes();
    let rom_path = write_temp_rom(&tmp, "chrram.nes", &rom)?;
    let (out, ppm) = render_to_ppm(
        bin,
        &rom_path,
        &tmp.path().join("chrram.ppm"),
        "2",
        true,
        "render chr-ram",
    )?;
    let kv = parse_kv(&out);
    ensure_eq_str(kv_get(&kv, "ppm_bytes")?, "184335", "ppm_bytes")?;
    ensure_eq_str(
        kv_get(&kv, "rgb_crc32")?,
        &ppm_payload_crc32(&ppm)?,
        "chr-ram crc32",
    )?;
    ensure_eq_rgb(
        ppm_pixel_rgb(&ppm, 2, 2)?,
        NesSystemPalette::lookup(0x20),
        "tile (0,0) white",
    )?;
    ensure_eq_rgb(
        ppm_pixel_rgb(&ppm, 10, 2)?,
        NesSystemPalette::lookup(0x0F),
        "tile (1,0) black",
    )?;
    ensure_eq_rgb(
        ppm_pixel_rgb(&ppm, 18, 2)?,
        NesSystemPalette::lookup(0x11),
        "tile (2,0) blue",
    )?;
    ensure_true(
        out.contains("ascii_preview:")
            && out.contains("+--------------------------------+")
            && out.contains("|@.+"),
        "ascii_preview グリッド出力が不正です",
    )
}

fn test_vblank_nmi_and_odd_frame_skip(bin: &PathBuf) -> Result<(), String> {
    let tmp = make_temp_dir()?;
    let mut main_cb = CodeBuilder::new(RESET_ENTRY);
    main_cb.emit(&[
        0x78, 0xA9, 0x80, 0x8D, 0x00, 0x20, 0xA9, 0x08, 0x8D, 0x01, 0x20,
    ]);
    main_cb.emit_jmp_self();
    let rom = InesRomBuilder::nrom_128()
        .write_prg_at(RESET_ENTRY, &main_cb.finish())
        .write_prg_at(NMI_ENTRY, &[0xE6, 0x00, 0x40])
        .with_reset_vector(RESET_ENTRY)
        .with_nmi_vector(NMI_ENTRY)
        .build_bytes();
    let rom_path = write_temp_rom(&tmp, "nmi.nes", &rom)?;
    let trace = require_success(
        bin,
        &[
            "trace-ppu",
            "--rom",
            rom_path.as_str(),
            "--max-steps",
            "30000",
            "--events-only",
        ],
        "trace-ppu events-only",
    )?;
    ensure_true(
        trace.contains("EVENT VBLANK_SET frame=0 scanline=241 dot=1 nmi=true"),
        "VBLANK_SET 欠落",
    )?;
    ensure_true(trace.contains("EVENT NMI_TAKEN pc="), "NMI_TAKEN 欠落")?;
    ensure_true(
        trace.contains("EVENT ODD_FRAME_SKIP frame=1"),
        "ODD_FRAME_SKIP 欠落",
    )?;
    let render_out = require_success(
        bin,
        &["render", "--rom", rom_path.as_str(), "--frames", "3"],
        "render 3",
    )?;
    ensure_eq_str(
        kv_get(&parse_kv(&render_out), "frames_completed")?,
        "3",
        "frames_completed",
    )
}

fn test_raster_split_scroll(bin: &PathBuf) -> Result<(), String> {
    let tmp = make_temp_dir()?;
    let mut main_cb = CodeBuilder::new(RESET_ENTRY);
    main_cb.emit(&[0x78]);
    main_cb.emit_ppu_addr(0x3F00);
    for c in [0x0F, 0x20, 0x20, 0x20] {
        main_cb.emit_ppu_write(c);
    }
    main_cb.emit(&[0xA9, 0x04, 0x8D, 0x00, 0x20]);
    main_cb.emit_ppu_addr(0x2004);
    main_cb.emit(&[0xA9, 0x01, 0xA2, 30]);
    let fill_loop = main_cb.pc();
    main_cb.emit(&[0x8D, 0x07, 0x20, 0xCA]);
    main_cb.emit_branch_back(0xD0, fill_loop);
    main_cb.emit(&[0xA9, 0x80, 0x8D, 0x00, 0x20, 0xA9, 0x0A, 0x8D, 0x01, 0x20]);
    main_cb.emit_jmp_self();

    let mut nmi_cb = CodeBuilder::new(NMI_ENTRY);
    nmi_cb.emit(&[
        0x2C, 0x02, 0x20, 0xA9, 0x00, 0x8D, 0x05, 0x20, 0x8D, 0x05, 0x20, 0xA0, 0x20,
    ]);
    let outer_pc = nmi_cb.pc();
    nmi_cb.emit(&[0xA2, 0x50]);
    let inner_pc = nmi_cb.pc();
    nmi_cb.emit(&[0xCA]);
    nmi_cb.emit_branch_back(0xD0, inner_pc);
    nmi_cb.emit(&[0x88]);
    nmi_cb.emit_branch_back(0xD0, outer_pc);
    nmi_cb.emit(&[0x2C, 0x02, 0x20, 0xA9, 0x0C, 0x8D, 0x05, 0x20, 0x40]);

    let mut rom = InesRomBuilder::nrom_128()
        .with_mirroring(Mirroring::Vertical)
        .with_chr_rom_fill(0x00)
        .write_prg_at(RESET_ENTRY, &main_cb.finish())
        .write_prg_at(NMI_ENTRY, &nmi_cb.finish())
        .with_reset_vector(RESET_ENTRY)
        .with_nmi_vector(NMI_ENTRY)
        .build_bytes();
    ensure_true(
        patch_tile0(&mut rom, 1, &STRIPE_TILE),
        "ラスタ分割 CHR 埋め込み失敗",
    )?;
    let rom_path = write_temp_rom(&tmp, "split.nes", &rom)?;
    let (_, ppm) = render_to_ppm(
        bin,
        &rom_path,
        &tmp.path().join("split.ppm"),
        "3",
        false,
        "raster split",
    )?;
    let (white, black) = (
        NesSystemPalette::lookup(0x20),
        NesSystemPalette::lookup(0x0F),
    );
    ensure_eq_rgb(ppm_pixel_rgb(&ppm, 33, 20)?, white, "upper white x=33")?;
    ensure_eq_rgb(ppm_pixel_rgb(&ppm, 21, 20)?, black, "upper black x=21")?;
    ensure_eq_rgb(ppm_pixel_rgb(&ppm, 21, 180)?, white, "lower white x=21")?;
    ensure_eq_rgb(ppm_pixel_rgb(&ppm, 33, 180)?, black, "lower black x=33")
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
            "CLI ヘルプと異常系・破損 ROM 防御",
            test_help_and_error_guards,
        ),
        ("selftest サブコマンド完走", test_selftest_command),
        ("chr-dump による 2bpp タイル展開", test_chr_dump_2bpp),
        (
            "$2007 遅延読み取り・パレット即時・背景透明色ミラー E2E",
            test_ppudata_delay_and_palette_mirror,
        ),
        (
            "Horizontal / Vertical ミラーリング差異 E2E",
            test_horizontal_vs_vertical_mirroring,
        ),
        (
            "CHR-RAM 動的転送・BG 描画・PPM P6・ASCII 要約 E2E",
            test_chr_ram_bg_ppm_and_ascii,
        ),
        (
            "VBlank NMI 発火と奇数フレーム 1 ドット短縮 E2E",
            test_vblank_nmi_and_odd_frame_skip,
        ),
        ("実機忠実ラスタ分割スクロール E2E", test_raster_split_scroll),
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
