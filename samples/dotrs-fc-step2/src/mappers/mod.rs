pub use cnrom::CnromMapper;
pub use mmc1::Mmc1Mapper;
pub use uxrom::UxromMapper;

mod cnrom;
mod mmc1;
mod uxrom;

use alloc::boxed::Box;
use alloc::vec;
use alloc::vec::Vec;
use dotrs_fc_core::{
    CpuAddr, InesFormatVariant, Mapper, MapperId, Mirroring, NromMapper, ParsedInesImage, RomBank,
    RomQuota,
};
use dotrs_fc_step1::PpuMemoryMap;

use crate::step2_domain::{Step2Error, Step2MapperId, Step2Result};

/// 添字ゼロ・ゼロ除算フリーのバンクオフセット解決ヘルパーです。
pub fn resolve_bank_offset(
    bank: usize,
    bank_count: usize,
    unit_bytes: usize,
    in_bank_offset: usize,
) -> usize {
    let wrapped = bank.checked_rem(bank_count).unwrap_or(0);
    wrapped
        .saturating_mul(unit_bytes)
        .saturating_add(in_bank_offset)
}

/// iNES バイト列から NES 2.0 Submapper 番号を抽出します（iNES v1 時は `0`）。
pub fn extract_submapper(bytes: &[u8]) -> u8 {
    let Some(&flag7) = bytes.get(Step2MapperId::NES2_FLAG7_INDEX) else {
        return 0;
    };
    if (flag7 & Step2MapperId::NES2_FLAG7_MASK) != Step2MapperId::NES2_FLAG7_SIGNATURE {
        return 0;
    }
    let Some(&byte8) = bytes.get(Step2MapperId::NES2_BYTE8_INDEX) else {
        return 0;
    };
    (byte8 >> Step2MapperId::NES2_SUBMAPPER_SHIFT) & Step2MapperId::NES2_SUBMAPPER_MASK
}

/// 解析済み iNES / NES 2.0 イメージから対応 4 マッパーのいずれかを生成します。
pub fn create_step2_mapper(
    parsed: &ParsedInesImage<'_>,
    submapper: u8,
) -> Step2Result<Box<dyn Mapper>> {
    let id = parsed.header.mapper_id;
    let prg_bank = RomBank::from_slice(parsed.prg_rom);
    match id.raw() {
        Step2MapperId::NROM => {
            let mapper = NromMapper::create(parsed.header.mirroring, prg_bank, parsed.chr_rom)?;
            Ok(Box::new(mapper))
        }
        Step2MapperId::MMC1 => Ok(Box::new(Mmc1Mapper::create(
            parsed.header.mirroring,
            prg_bank,
            parsed.chr_rom,
        ))),
        Step2MapperId::UXROM => Ok(Box::new(UxromMapper::create(
            parsed.header.mirroring,
            submapper,
            prg_bank,
            parsed.chr_rom,
        ))),
        Step2MapperId::CNROM => Ok(Box::new(CnromMapper::create(
            parsed.header.mirroring,
            submapper,
            prg_bank,
            parsed.chr_rom,
        ))),
        _ => Err(Step2Error::UnsupportedMapper(id)),
    }
}

/// セルフテストおよび E2E テスト用のマルチマッパー動的 `.nes` イメージビルダです。
pub struct Step2RomBuilder {
    format: InesFormatVariant,
    mapper_id: MapperId,
    submapper: u8,
    mirroring: Mirroring,
    prg_16k_banks: usize,
    chr_8k_banks: usize,
    prg: Vec<u8>,
    chr: Vec<u8>,
}

impl Step2RomBuilder {
    pub fn new(mapper_id: MapperId, prg_16k_banks: usize, chr_8k_banks: usize) -> Self {
        let p_banks = prg_16k_banks.max(1);
        let prg_len = p_banks.saturating_mul(Step2MapperId::PRG_BANK_16K_BYTES);
        let chr_len = chr_8k_banks.saturating_mul(Step2MapperId::CHR_BANK_8K_BYTES);
        Self {
            format: InesFormatVariant::InesV1,
            mapper_id,
            submapper: 0,
            mirroring: Mirroring::Horizontal,
            prg_16k_banks: p_banks,
            chr_8k_banks,
            prg: vec![0u8; prg_len],
            chr: vec![0u8; chr_len],
        }
    }

    pub fn with_format(mut self, format: InesFormatVariant) -> Self {
        self.format = format;
        self
    }

    pub fn with_submapper(mut self, submapper: u8) -> Self {
        self.format = InesFormatVariant::Nes20;
        self.submapper = submapper & Step2MapperId::NES2_SUBMAPPER_MASK;
        self
    }

    pub fn with_mirroring(mut self, mirroring: Mirroring) -> Self {
        self.mirroring = mirroring;
        self
    }

    pub fn write_prg_bank(mut self, bank_16k: usize, offset: u16, code: &[u8]) -> Self {
        let in_bank = (offset & Step2MapperId::PRG_16K_OFFSET_MASK) as usize;
        let base = bank_16k
            .saturating_mul(Step2MapperId::PRG_BANK_16K_BYTES)
            .saturating_add(in_bank);
        for (i, &b) in code.iter().enumerate() {
            if let Some(pos) = base.checked_add(i)
                && let Some(slot) = self.prg.get_mut(pos)
            {
                *slot = b;
            }
        }
        self
    }

    pub fn set_bank_vector(self, bank_16k: usize, vector: CpuAddr, target: CpuAddr) -> Self {
        let offset = vector.raw() & Step2MapperId::PRG_16K_OFFSET_MASK;
        self.write_prg_bank(bank_16k, offset, &[target.low_byte(), target.high_byte()])
    }

    pub fn write_chr_tile_4k(
        mut self,
        bank_4k: usize,
        tile: u8,
        data: &[u8; PpuMemoryMap::CHR_TILE_BYTES],
    ) -> Self {
        let base = bank_4k
            .saturating_mul(Step2MapperId::CHR_BANK_4K_BYTES)
            .saturating_add((tile as usize).saturating_mul(PpuMemoryMap::CHR_TILE_BYTES));
        for (i, &b) in data.iter().enumerate() {
            if let Some(pos) = base.checked_add(i)
                && let Some(slot) = self.chr.get_mut(pos)
            {
                *slot = b;
            }
        }
        self
    }

    pub fn write_chr_tile_8k(
        self,
        bank_8k: usize,
        table: u8,
        tile: u8,
        data: &[u8; PpuMemoryMap::CHR_TILE_BYTES],
    ) -> Self {
        let bank_4k = bank_8k
            .saturating_mul(2)
            .saturating_add(if table == 0 { 0 } else { 1 });
        self.write_chr_tile_4k(bank_4k, tile, data)
    }

    pub fn build_bytes(&self) -> Vec<u8> {
        let mapper_raw = self.mapper_id.raw();
        let mut flag6 = ((mapper_raw & 0x0F) as u8) << RomQuota::FLAG6_MAPPER_LOW_SHIFT;
        match self.mirroring {
            Mirroring::Vertical => flag6 |= RomQuota::FLAG6_VERTICAL_MASK,
            Mirroring::FourScreen => flag6 |= RomQuota::FLAG6_FOUR_SCREEN_MASK,
            Mirroring::Horizontal | Mirroring::SingleScreenLower | Mirroring::SingleScreenUpper => {
            }
        }
        let mut flag7 = (mapper_raw as u8) & RomQuota::FLAG7_MAPPER_HIGH_MASK;
        let mut byte8 = 0u8;
        if self.format == InesFormatVariant::Nes20 {
            flag7 |= RomQuota::FLAG7_NES2_SIGNATURE;
            byte8 = (((mapper_raw >> RomQuota::BYTE8_MAPPER_EXT_SHIFT) as u8)
                & RomQuota::BYTE8_MAPPER_EXT_MASK)
                | (self.submapper << Step2MapperId::NES2_SUBMAPPER_SHIFT);
        }
        let [m0, m1, m2, m3] = RomQuota::INES_MAGIC;
        let header: [u8; RomQuota::HEADER_BYTES] = [
            m0,
            m1,
            m2,
            m3,
            self.prg_16k_banks as u8,
            self.chr_8k_banks as u8,
            flag6,
            flag7,
            byte8,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
        ];
        let mut out = Vec::with_capacity(
            header
                .len()
                .saturating_add(self.prg.len())
                .saturating_add(self.chr.len()),
        );
        out.extend_from_slice(&header);
        out.extend_from_slice(self.prg.as_slice());
        out.extend_from_slice(self.chr.as_slice());
        out
    }
}

/// 動的テスト ROM 用の最小 6502 機械語ビルダです。
pub struct Asm6502 {
    base: u16,
    bytes: Vec<u8>,
}

impl Asm6502 {
    pub fn new(base: CpuAddr) -> Self {
        Self {
            base: base.raw(),
            bytes: Vec::new(),
        }
    }

    pub fn pc(&self) -> u16 {
        self.base.wrapping_add(self.bytes.len() as u16)
    }

    pub fn emit(&mut self, data: &[u8]) {
        self.bytes.extend_from_slice(data);
    }

    pub fn emit_ppu_addr(&mut self, addr: u16) {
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

    pub fn emit_ppu_write(&mut self, val: u8) {
        self.emit(&[0xA9, val, 0x8D, 0x07, 0x20]);
    }

    pub fn emit_mmc1_write(&mut self, addr: u16, data: u8) {
        for shift in 0..5u8 {
            let bit = (data >> shift) & 1;
            self.emit(&[0xA9, bit, 0x8D, addr as u8, (addr >> 8) as u8]);
        }
    }

    pub fn emit_branch_back(&mut self, opcode: u8, target: u16) {
        let rel = (target as i32).wrapping_sub(self.pc().wrapping_add(2) as i32) as i8;
        self.emit(&[opcode, rel as u8]);
    }

    pub fn emit_branch_forward(&mut self, opcode: u8) -> usize {
        let pos = self.bytes.len();
        self.emit(&[opcode, 0x00]);
        pos
    }

    pub fn patch_branch_here(&mut self, branch_pos: usize) {
        let rel =
            (self.bytes.len() as i32).wrapping_sub((branch_pos as i32).saturating_add(2)) as i8;
        if let Some(slot) = self.bytes.get_mut(branch_pos.saturating_add(1)) {
            *slot = rel as u8;
        }
    }

    pub fn emit_jmp_self(&mut self) {
        let here = self.pc();
        self.emit(&[0x4C, here as u8, (here >> 8) as u8]);
    }

    pub fn emit_wait_vblank(&mut self) {
        let loop_pc = self.pc();
        self.emit(&[0x2C, 0x02, 0x20]);
        self.emit_branch_back(0x10, loop_pc);
    }

    pub fn finish(self) -> Vec<u8> {
        self.bytes
    }
}
