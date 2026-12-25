use alloc::vec;
use alloc::vec::Vec;
use dotrs_fc_core::{
    CpuAddr, FixedRam, InesRomBuilder, Mapper, MapperId, Mirroring, NromMapper, PpuAddr, RomBank,
    RomQuota,
};

use crate::frame::patch_ines_chr_tile;
use crate::machine::Step1Machine;
use crate::ppu::Ppu;
use crate::ppu_domain::{
    NesSystemPalette, PpuCtrl, PpuMask, PpuMemoryMap, PpuRegIndex, PpuTiming, RgbColor, Step1Error,
    Step1Result,
};
use crate::vram::Vram;

const RESET_ENTRY: CpuAddr = CpuAddr::new(0xC000);
const NMI_ENTRY: CpuAddr = CpuAddr::new(0xC100);
const SOLID_TILE: [u8; PpuMemoryMap::CHR_TILE_BYTES] = [
    0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
];
const STRIPE_TILE: [u8; PpuMemoryMap::CHR_TILE_BYTES] = [
    0xF0, 0xF0, 0xF0, 0xF0, 0xF0, 0xF0, 0xF0, 0xF0, 0xF0, 0xF0, 0xF0, 0xF0, 0xF0, 0xF0, 0xF0, 0xF0,
];

/// PPU 総合セルフテストの実行結果です。
pub struct PpuSelftestReport {
    pub passed_suites: Vec<&'static str>,
}

fn check(cond: bool, suite: &'static str) -> Step1Result<()> {
    if cond {
        Ok(())
    } else {
        Err(Step1Error::SelftestFailed(suite))
    }
}

struct MirrorMapper {
    mirroring: Mirroring,
    chr: FixedRam,
}

impl MirrorMapper {
    fn new(mirroring: Mirroring) -> Self {
        Self {
            mirroring,
            chr: FixedRam::new(RomQuota::DEFAULT_CHR_RAM_BYTES),
        }
    }
}

impl Mapper for MirrorMapper {
    fn mapper_id(&self) -> MapperId {
        MapperId::NROM
    }

    fn mirroring(&self) -> Mirroring {
        self.mirroring
    }

    fn cpu_peek(&self, _addr: CpuAddr) -> Option<u8> {
        None
    }

    fn cpu_read(&mut self, _addr: CpuAddr) -> Option<u8> {
        None
    }

    fn cpu_write(&mut self, _addr: CpuAddr, _val: u8) -> bool {
        false
    }

    fn ppu_peek(&self, addr: PpuAddr) -> u8 {
        self.chr.read(addr.masked() as usize)
    }

    fn ppu_read(&mut self, addr: PpuAddr) -> u8 {
        self.ppu_peek(addr)
    }

    fn ppu_write(&mut self, addr: PpuAddr, val: u8) {
        let raw = addr.masked();
        if raw <= PpuMemoryMap::CHR_END {
            self.chr.write(raw as usize, val);
        }
    }

    fn sram_slice(&self) -> &[u8] {
        &[]
    }

    fn load_sram(&mut self, _data: &[u8]) {}
}

fn run_one_frame(ppu: &mut Ppu, mapper: &mut dyn Mapper) -> u64 {
    let mut dots: u64 = 0;
    loop {
        dots = dots.saturating_add(1);
        if ppu.tick_dot(mapper) {
            return dots;
        }
    }
}

fn write_ppu_bytes(ppu: &mut Ppu, mapper: &mut dyn Mapper, addr: u16, data: &[u8]) {
    ppu.write_reg(PpuRegIndex::ADDR, (addr >> 8) as u8, mapper);
    ppu.write_reg(PpuRegIndex::ADDR, addr as u8, mapper);
    for &b in data {
        ppu.write_reg(PpuRegIndex::DATA, b, mapper);
    }
}

fn suite_loopy_register_transitions() -> Step1Result<&'static str> {
    const NAME: &str = "loopy_register_transitions";
    let mut ppu = Ppu::new();
    let mut mapper = MirrorMapper::new(Mirroring::Horizontal);

    // $2000: ベースネームテーブル = 2 (bit10..11 = 10b)
    ppu.write_reg(PpuRegIndex::CTRL, 0x02, &mut mapper);
    check(ppu.regs.loopy.t == 0x0800, NAME)?;

    // $2005 1 回目 (X=0x7D -> coarse_x=15, fine_x=5), 2 回目 (Y=0x5E -> coarse_y=11, fine_y=6)
    ppu.write_reg(PpuRegIndex::SCROLL, 0x7D, &mut mapper);
    check(ppu.regs.loopy.w, NAME)?;
    check(ppu.regs.loopy.x == 5, NAME)?;
    check((ppu.regs.loopy.t & 0x001F) == 15, NAME)?;

    ppu.write_reg(PpuRegIndex::SCROLL, 0x5E, &mut mapper);
    check(!ppu.regs.loopy.w, NAME)?;
    check(ppu.regs.loopy.t == 0x696F, NAME)?;

    // $2002 読み取りで書き込みトグルリセット
    ppu.write_reg(PpuRegIndex::SCROLL, 0x10, &mut mapper);
    check(ppu.regs.loopy.w, NAME)?;
    let _ = ppu.read_reg(PpuRegIndex::STATUS, &mut mapper);
    check(!ppu.regs.loopy.w, NAME)?;

    // $2006 2 回書き込みで bit14 クリアと t -> v コピー
    ppu.write_reg(PpuRegIndex::ADDR, 0x7F, &mut mapper);
    check(ppu.regs.loopy.w, NAME)?;
    ppu.write_reg(PpuRegIndex::ADDR, 0xAB, &mut mapper);
    check(!ppu.regs.loopy.w, NAME)?;
    check(
        ppu.regs.loopy.t == 0x3FAB && ppu.regs.loopy.v == 0x3FAB,
        NAME,
    )?;

    // inc_x の水平 NT 反転、inc_y の row 29 垂直 NT 反転
    ppu.regs.loopy.v = 0x001F;
    ppu.regs.loopy.inc_x();
    check(ppu.regs.loopy.v == 0x0400, NAME)?;

    ppu.regs.loopy.v = 0x73A0; // fine_y=7, coarse_y=29
    ppu.regs.loopy.inc_y();
    check(ppu.regs.loopy.v == 0x0800, NAME)?;

    ppu.regs.loopy.v = 0x73E0; // fine_y=7, coarse_y=31 (NT 反転なし)
    ppu.regs.loopy.inc_y();
    check(ppu.regs.loopy.v == 0x0000, NAME)?;
    Ok(NAME)
}

fn suite_ciram_five_mirroring_modes() -> Step1Result<&'static str> {
    const NAME: &str = "ciram_five_mirroring_modes";
    let mut vram = Vram::new();

    // Horizontal: NT0==NT1, NT2==NT3
    vram.clear();
    vram.write_ciram(Mirroring::Horizontal, 0x2005, 0x11);
    vram.write_ciram(Mirroring::Horizontal, 0x2805, 0x22);
    check(vram.read_ciram(Mirroring::Horizontal, 0x2405) == 0x11, NAME)?;
    check(vram.read_ciram(Mirroring::Horizontal, 0x2C05) == 0x22, NAME)?;
    check(vram.read_ciram(Mirroring::Horizontal, 0x3005) == 0x11, NAME)?;

    // Vertical: NT0==NT2, NT1==NT3
    vram.clear();
    vram.write_ciram(Mirroring::Vertical, 0x2006, 0x33);
    vram.write_ciram(Mirroring::Vertical, 0x2406, 0x44);
    check(vram.read_ciram(Mirroring::Vertical, 0x2806) == 0x33, NAME)?;
    check(vram.read_ciram(Mirroring::Vertical, 0x2C06) == 0x44, NAME)?;

    // SingleScreenLower: 全 NT が Page 0
    vram.clear();
    vram.write_ciram(Mirroring::SingleScreenLower, 0x2C07, 0x55);
    check(
        vram.read_ciram(Mirroring::SingleScreenLower, 0x2007) == 0x55,
        NAME,
    )?;

    // SingleScreenUpper: 全 NT が Page 1
    vram.clear();
    vram.write_ciram(Mirroring::SingleScreenUpper, 0x2008, 0x66);
    check(
        vram.read_ciram(Mirroring::SingleScreenUpper, 0x2C08) == 0x66,
        NAME,
    )?;
    check(vram.read_ciram(Mirroring::Horizontal, 0x2808) == 0x66, NAME)?;

    // FourScreen: 4 ページすべて独立
    vram.clear();
    vram.write_ciram(Mirroring::FourScreen, 0x2009, 0xA1);
    vram.write_ciram(Mirroring::FourScreen, 0x2409, 0xB2);
    vram.write_ciram(Mirroring::FourScreen, 0x2809, 0xC3);
    vram.write_ciram(Mirroring::FourScreen, 0x2C09, 0xD4);
    check(vram.read_ciram(Mirroring::FourScreen, 0x2009) == 0xA1, NAME)?;
    check(vram.read_ciram(Mirroring::FourScreen, 0x2409) == 0xB2, NAME)?;
    check(vram.read_ciram(Mirroring::FourScreen, 0x2809) == 0xC3, NAME)?;
    check(vram.read_ciram(Mirroring::FourScreen, 0x2C09) == 0xD4, NAME)?;
    Ok(NAME)
}

fn suite_palette_ram_bg_mirror_and_greyscale() -> Step1Result<&'static str> {
    const NAME: &str = "palette_ram_bg_mirror_and_greyscale";
    let mut vram = Vram::new();

    vram.write_palette(0x3F00, 0x16);
    vram.write_palette(0x3F14, 0x29);
    vram.write_palette(0x3F11, 0x31);
    vram.write_palette(0x3F01, 0x12);
    vram.write_palette(0x3F10, 0xFF); // 6-bit マスクで 0x3F、$3F00 へ折り返し

    check(vram.read_palette(0x3F00) == 0x3F, NAME)?;
    check(vram.read_palette(0x3F10) == 0x3F, NAME)?;
    check(vram.read_palette(0x3F04) == 0x29, NAME)?;
    check(vram.read_palette(0x3F14) == 0x29, NAME)?;
    check(vram.read_palette(0x3F11) == 0x31, NAME)?;
    check(vram.read_palette(0x3F01) == 0x12, NAME)?;

    // グレースケールマスク ($2001 bit0) 確認
    let mut ppu = Ppu::new();
    let mut mapper = MirrorMapper::new(Mirroring::Horizontal);
    write_ppu_bytes(&mut ppu, &mut mapper, 0x3F00, &[0x16]);
    ppu.write_reg(PpuRegIndex::MASK, PpuMask::GREYSCALE, &mut mapper);
    ppu.write_reg(PpuRegIndex::ADDR, 0x3F, &mut mapper);
    ppu.write_reg(PpuRegIndex::ADDR, 0x00, &mut mapper);
    let val = ppu.read_reg(PpuRegIndex::DATA, &mut mapper);
    check((val & PpuMask::COLOR_MASK_FULL) == 0x10, NAME)?;
    Ok(NAME)
}

fn suite_ppudata_delayed_buffer_vs_palette_immediate() -> Step1Result<&'static str> {
    const NAME: &str = "ppudata_delayed_buffer_vs_palette_immediate";
    let mut ppu = Ppu::new();
    let mut mapper = MirrorMapper::new(Mirroring::Horizontal);

    // $2000 に 0x5A, 0xA5、$2F00（$3F00 の裏 CIRAM）に 0x7E、$3F00 に 0x16
    write_ppu_bytes(&mut ppu, &mut mapper, 0x2000, &[0x5A, 0xA5]);
    write_ppu_bytes(&mut ppu, &mut mapper, 0x2F00, &[0x7E]);
    write_ppu_bytes(&mut ppu, &mut mapper, 0x3F00, &[0x16]);

    // VRAM 読み取り 1 バイト遅延確認
    ppu.write_reg(PpuRegIndex::ADDR, 0x20, &mut mapper);
    ppu.write_reg(PpuRegIndex::ADDR, 0x00, &mut mapper);
    let first = ppu.read_reg(PpuRegIndex::DATA, &mut mapper);
    let second = ppu.read_reg(PpuRegIndex::DATA, &mut mapper);
    let third = ppu.read_reg(PpuRegIndex::DATA, &mut mapper);
    check(first == 0x00 && second == 0x5A && third == 0xA5, NAME)?;

    // パレット領域は即時返却、かつ裏の $2F00 値 0x7E が read_buffer へ格納される
    ppu.write_reg(PpuRegIndex::ADDR, 0x3F, &mut mapper);
    ppu.write_reg(PpuRegIndex::ADDR, 0x00, &mut mapper);
    let pal_now = ppu.read_reg(PpuRegIndex::DATA, &mut mapper);
    check((pal_now & PpuMask::COLOR_MASK_FULL) == 0x16, NAME)?;
    check(ppu.regs.read_buffer == 0x7E, NAME)?;

    // peek は副作用なし（v・read_buffer 不変）
    ppu.write_reg(PpuRegIndex::ADDR, 0x3F, &mut mapper);
    ppu.write_reg(PpuRegIndex::ADDR, 0x00, &mut mapper);
    let prev_v = ppu.regs.loopy.v;
    let peeked = ppu.peek_reg(PpuRegIndex::DATA);
    check((peeked & PpuMask::COLOR_MASK_FULL) == 0x16, NAME)?;
    check(ppu.regs.loopy.v == prev_v, NAME)?;
    Ok(NAME)
}

fn suite_vblank_nmi_and_mid_vblank_edge() -> Step1Result<&'static str> {
    const NAME: &str = "vblank_nmi_and_mid_vblank_edge";
    let mut ppu = Ppu::new();
    let mut mapper = MirrorMapper::new(Mirroring::Horizontal);

    // 241, 1 到達直前まで進行（NMI 無効）
    let target_dots = (PpuTiming::VBLANK_SCANLINE_START as u64)
        .saturating_mul(PpuTiming::DOTS_PER_SCANLINE as u64)
        .saturating_add(PpuTiming::EVENT_DOT as u64);
    for _ in 0..target_dots {
        let _ = ppu.tick_dot(&mut mapper);
    }
    check(!ppu.regs.status.vblank(), NAME)?;
    let _ = ppu.tick_dot(&mut mapper); // (241, 1) を処理
    check(ppu.regs.status.vblank(), NAME)?;
    check(!ppu.take_nmi(), NAME)?;

    // VBlank 中に $2000 bit7 を 0 -> 1 立ち上げで即時 NMI 発火
    ppu.write_reg(PpuRegIndex::CTRL, PpuCtrl::NMI_ENABLE, &mut mapper);
    check(ppu.take_nmi(), NAME)?;

    // $2002 読み取りで VBlank クリア
    let st = ppu.read_reg(PpuRegIndex::STATUS, &mut mapper);
    check((st & PpuStatusBit::VBLANK) != 0, NAME)?;
    check(!ppu.regs.status.vblank(), NAME)?;

    // NMI 有効状態で次フレームの (241, 1) 到達時に再び NMI 発火
    let _ = run_one_frame(&mut ppu, &mut mapper);
    let mut saw_nmi = false;
    while !ppu.tick_dot(&mut mapper) {
        if ppu.take_nmi() {
            saw_nmi = true;
            break;
        }
    }
    check(saw_nmi, NAME)?;
    Ok(NAME)
}

struct PpuStatusBit;
impl PpuStatusBit {
    const VBLANK: u8 = 0x80;
}

fn suite_odd_frame_prerender_skip() -> Step1Result<&'static str> {
    const NAME: &str = "odd_frame_prerender_skip";
    let mut ppu = Ppu::new();
    let mut mapper = MirrorMapper::new(Mirroring::Horizontal);
    ppu.set_event_log_enabled(true);

    // 描画有効時: 偶数フレーム 89,342 ドット、奇数フレーム 89,341 ドット
    ppu.write_reg(PpuRegIndex::MASK, PpuMask::SHOW_BG, &mut mapper);
    let even_dots = run_one_frame(&mut ppu, &mut mapper);
    let odd_dots = run_one_frame(&mut ppu, &mut mapper);
    check(even_dots == PpuTiming::EVEN_FRAME_DOTS, NAME)?;
    check(odd_dots == PpuTiming::ODD_FRAME_SKIP_DOTS, NAME)?;

    // 描画無効時: 偶数・奇数とも 89,342 ドット
    let mut ppu_off = Ppu::new();
    let even_off = run_one_frame(&mut ppu_off, &mut mapper);
    let odd_off = run_one_frame(&mut ppu_off, &mut mapper);
    check(even_off == PpuTiming::EVEN_FRAME_DOTS, NAME)?;
    check(odd_off == PpuTiming::EVEN_FRAME_DOTS, NAME)?;
    Ok(NAME)
}

fn suite_bg_tile_and_attribute_quadrant_render() -> Step1Result<&'static str> {
    const NAME: &str = "bg_tile_and_attribute_quadrant_render";
    let mut ppu = Ppu::new();
    let mut mapper = MirrorMapper::new(Mirroring::Horizontal);

    // パレット設定: 背景=黒(0x0F), pal0[1]=白(0x20), pal1[1]=青(0x11)
    write_ppu_bytes(&mut ppu, &mut mapper, 0x3F00, &[0x0F, 0x20, 0x0F, 0x0F]);
    write_ppu_bytes(&mut ppu, &mut mapper, 0x3F04, &[0x0F, 0x11, 0x0F, 0x0F]);
    // タイル 1 を全面 pattern=1 で配置
    write_ppu_bytes(&mut ppu, &mut mapper, 0x0010, &SOLID_TILE);
    // NT0 (0,0) と (2,0) へタイル 1
    write_ppu_bytes(&mut ppu, &mut mapper, 0x2000, &[0x01, 0x00, 0x01]);
    // 属性 (0,0) の左下/右下/右上/左上: 左上=pal0, 右上=pal1 -> 0b00_00_01_00 = 0x04
    write_ppu_bytes(&mut ppu, &mut mapper, 0x23C0, &[0x04]);

    ppu.write_reg(PpuRegIndex::SCROLL, 0x00, &mut mapper);
    ppu.write_reg(PpuRegIndex::SCROLL, 0x00, &mut mapper);
    ppu.write_reg(
        PpuRegIndex::MASK,
        PpuMask::SHOW_BG | PpuMask::SHOW_BG_LEFT8,
        &mut mapper,
    );

    let _ = run_one_frame(&mut ppu, &mut mapper);
    let _ = run_one_frame(&mut ppu, &mut mapper);

    let p0 = ppu.frame_buffer.pixel_rgb(2, 2);
    let p_bg = ppu.frame_buffer.pixel_rgb(10, 2);
    let p1 = ppu.frame_buffer.pixel_rgb(18, 2);
    let white: RgbColor = NesSystemPalette::lookup(0x20);
    let black: RgbColor = NesSystemPalette::lookup(0x0F);
    let blue: RgbColor = NesSystemPalette::lookup(0x11);
    check(p0 == white, NAME)?;
    check(p_bg == black, NAME)?;
    check(p1 == blue, NAME)?;
    Ok(NAME)
}

fn suite_mid_frame_raster_split_scroll() -> Step1Result<&'static str> {
    const NAME: &str = "mid_frame_raster_split_scroll";
    // NMI 起点で画面中盤スキャンラインにて水平スクロールを 12px 変更する 6502 ROM
    let nmi_code: [u8; 30] = [
        0x2C, 0x02, 0x20, // BIT $2002 (トグルリセット)
        0xA9, 0x00, 0x8D, 0x05, 0x20, // PPUSCROLL X = 0
        0x8D, 0x05, 0x20, // PPUSCROLL Y = 0
        // 約 13,000 CPU サイクル待機（≒ 114 スキャンライン付近）
        0xA0, 0x20, // LDY #$20
        0xA2, 0x50, // LDX #$50
        0xCA, // DEX
        0xD0, 0xFD, // BNE -3
        0x88, // DEY
        0xD0, 0xF8, // BNE -8
        // 中盤で水平スクロール = 12 に分割変更
        0x2C, 0x02, 0x20, // BIT $2002
        0xA9, 0x0C, 0x8D, 0x05, 0x20, // PPUSCROLL X = 12
        0x40, // RTI
    ];
    let init_code: [u8; 44] = [
        0x78, // SEI
        // パレット: 背景黒(0x0F), color3=白(0x20)
        0xA9, 0x3F, 0x8D, 0x06, 0x20, 0xA9, 0x00, 0x8D, 0x06, 0x20, 0xA9, 0x0F, 0x8D, 0x07, 0x20,
        0xA9, 0x20, 0x8D, 0x07, 0x20, 0xA9, 0x20, 0x8D, 0x07, 0x20, 0xA9, 0x20, 0x8D, 0x07, 0x20,
        // BG 有効 + NMI 有効
        0xA9, 0x80, 0x8D, 0x00, 0x20, 0xA9, 0x0A, 0x8D, 0x01, 0x20, 0x4C, 0x29,
        0xC0, // JMP $C029 (無限ループ)
    ];

    let mut rom = InesRomBuilder::nrom_128()
        .with_mirroring(Mirroring::Vertical)
        .with_chr_rom_fill(0x00)
        .write_prg_at(RESET_ENTRY, &init_code)
        .write_prg_at(NMI_ENTRY, &nmi_code)
        .with_reset_vector(RESET_ENTRY)
        .with_nmi_vector(NMI_ENTRY)
        .build_bytes();
    check(
        patch_ines_chr_tile(
            &mut rom,
            RomQuota::PRG_ROM_UNIT_BYTES,
            false,
            0,
            1,
            &STRIPE_TILE,
        ),
        NAME,
    )?;

    let mut machine = Step1Machine::from_ines_bytes(&rom)?;
    // NT0 の全行の列 4 (x=32..39) に左半分白(3)・右半分黒(0) のタイル 1 を配置
    {
        let ppu = machine.ppu_mut();
        for row in 0..30u16 {
            let addr = PpuMemoryMap::NAMETABLE_START
                .wrapping_add(row.saturating_mul(32))
                .wrapping_add(4);
            ppu.vram.write_ciram(Mirroring::Vertical, addr, 1);
        }
    }
    let _ = machine.run_frames(3)?;

    let white = NesSystemPalette::lookup(0x20);
    let black = NesSystemPalette::lookup(0x0F);
    let fb = &machine.ppu().frame_buffer;
    // 上部 (y=20): scroll X=0 -> タイル左半分は x=32..=35 (x=33 が白, x=21 が黒)
    check(fb.pixel_rgb(33, 20) == white, NAME)?;
    check(fb.pixel_rgb(21, 20) == black, NAME)?;
    // 下部 (y=180): scroll X=12 -> タイル左半分は x=20..=23 (x=21 が白, x=33 が黒)
    check(fb.pixel_rgb(21, 180) == white, NAME)?;
    check(fb.pixel_rgb(33, 180) == black, NAME)?;

    // 参考: NromMapper 直接参照による型整合チェック
    let _ = NromMapper::create(
        Mirroring::Horizontal,
        RomBank::new(vec![0u8; RomQuota::PRG_ROM_UNIT_BYTES]),
        &[],
    )?;
    Ok(NAME)
}

/// 内蔵 RP2C02 PPU 総合セルフテスト全 8 スイートを実行します。
pub fn run_all_ppu_selftests() -> Step1Result<PpuSelftestReport> {
    let passed_suites = vec![
        suite_loopy_register_transitions()?,
        suite_ciram_five_mirroring_modes()?,
        suite_palette_ram_bg_mirror_and_greyscale()?,
        suite_ppudata_delayed_buffer_vs_palette_immediate()?,
        suite_vblank_nmi_and_mid_vblank_edge()?,
        suite_odd_frame_prerender_skip()?,
        suite_bg_tile_and_attribute_quadrant_render()?,
        suite_mid_frame_raster_split_scroll()?,
    ];
    Ok(PpuSelftestReport { passed_suites })
}
