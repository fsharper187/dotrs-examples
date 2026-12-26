pub use mapper_mmc1::Mmc1Mapper;
pub use mapper_mmc3::{Mmc3Mapper, Mmc3Spec};
pub use mapper_nrom::NromMapper;
pub use mapper_simple::{CnromMapper, UxromMapper};

mod mapper_mmc1;
mod mapper_mmc3;
mod mapper_nrom;
mod mapper_simple;

use alloc::boxed::Box;
use alloc::vec;
use alloc::vec::Vec;
use dotrs::System::IO::Hashing::Crc32;
use dotrs::System::IO::SliceCursor;

use crate::domain::{
    CpuAddr, FcError, FcResult, InesFormatVariant, MapperId, Mirroring, PpuAddr, RomQuota,
};
use crate::memory::{RomBank, StateReader, StateWriter};
use crate::ppu::PpuMemoryMap;

/// 解析済み iNES v1 / NES 2.0 カートリッジヘッダです。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InesHeader {
    pub format: InesFormatVariant,
    pub mapper_id: MapperId,
    pub submapper: u8,
    pub mirroring: Mirroring,
    pub has_battery: bool,
    pub has_trainer: bool,
    pub prg_rom_bytes: usize,
    pub chr_rom_bytes: usize,
    pub chr_ram_bytes: usize,
}

impl InesHeader {
    pub fn parse(bytes: &[u8]) -> FcResult<Self> {
        let parsed = ParsedInesImage::parse(bytes)?;
        Ok(parsed.header)
    }
}

/// ヘッダとペイロード領域（Trainer / PRG-ROM / CHR-ROM）を分離した解析結果です。
pub struct ParsedInesImage<'a> {
    pub header: InesHeader,
    pub trainer: Option<&'a [u8]>,
    pub prg_rom: &'a [u8],
    pub chr_rom: &'a [u8],
}

impl<'a> ParsedInesImage<'a> {
    /// `SliceCursor` のみを用いて iNES v1 / NES 2.0 バイナリ全体を境界安全に検証・分解します。
    pub fn parse(bytes: &'a [u8]) -> FcResult<Self> {
        if bytes.len() > RomQuota::MAX_TOTAL_FILE_BYTES {
            return Err(FcError::QuotaExceeded);
        }
        if bytes.len() < RomQuota::HEADER_BYTES {
            return Err(FcError::TruncatedRom);
        }

        let mut cursor = SliceCursor::new(bytes);
        let magic = cursor
            .read_exact_slice(RomQuota::MAGIC_BYTES)
            .map_err(|_| FcError::TruncatedRom)?;
        if magic != RomQuota::INES_MAGIC.as_slice() {
            return Err(FcError::InvalidHeaderMagic);
        }

        let prg_lsb = cursor.read_u8().map_err(|_| FcError::TruncatedRom)?;
        let chr_lsb = cursor.read_u8().map_err(|_| FcError::TruncatedRom)?;
        let flag6 = cursor.read_u8().map_err(|_| FcError::TruncatedRom)?;
        let flag7 = cursor.read_u8().map_err(|_| FcError::TruncatedRom)?;
        let byte8 = cursor.read_u8().map_err(|_| FcError::TruncatedRom)?;
        let byte9 = cursor.read_u8().map_err(|_| FcError::TruncatedRom)?;
        let _byte10 = cursor.read_u8().map_err(|_| FcError::TruncatedRom)?;
        let _byte11 = cursor.read_u8().map_err(|_| FcError::TruncatedRom)?;
        let tail = cursor
            .read_exact_slice(RomQuota::TAIL_ZERO_BYTES)
            .map_err(|_| FcError::TruncatedRom)?;

        let format = if (flag7 & RomQuota::FLAG7_NES2_MASK) == RomQuota::FLAG7_NES2_SIGNATURE {
            InesFormatVariant::Nes20
        } else {
            InesFormatVariant::InesV1
        };

        let mirroring = if (flag6 & RomQuota::FLAG6_FOUR_SCREEN_MASK) != 0 {
            Mirroring::FourScreen
        } else if (flag6 & RomQuota::FLAG6_VERTICAL_MASK) != 0 {
            Mirroring::Vertical
        } else {
            Mirroring::Horizontal
        };

        let has_battery = (flag6 & RomQuota::FLAG6_BATTERY_MASK) != 0;
        let has_trainer = (flag6 & RomQuota::FLAG6_TRAINER_MASK) != 0;

        let (mapper_raw, submapper) = match format {
            InesFormatVariant::Nes20 => {
                let lo = (flag6 >> RomQuota::FLAG6_MAPPER_LOW_SHIFT) as u16;
                let hi = (flag7 & RomQuota::FLAG7_MAPPER_HIGH_MASK) as u16;
                let ext = ((byte8 & RomQuota::BYTE8_MAPPER_EXT_MASK) as u16)
                    << RomQuota::BYTE8_MAPPER_EXT_SHIFT;
                let sub = (byte8 >> RomQuota::NES2_SUBMAPPER_SHIFT) & RomQuota::NES2_SUBMAPPER_MASK;
                (lo | hi | ext, sub)
            }
            InesFormatVariant::InesV1 => {
                let lo = (flag6 >> RomQuota::FLAG6_MAPPER_LOW_SHIFT) as u16;
                let tail_all_zero = tail.iter().all(|&b| b == 0);
                let reserved_clear = (flag7 & RomQuota::FLAG7_NES2_MASK) == 0;
                let id = if reserved_clear && tail_all_zero {
                    lo | ((flag7 & RomQuota::FLAG7_MAPPER_HIGH_MASK) as u16)
                } else {
                    lo
                };
                (id, 0)
            }
        };

        let (prg_banks, chr_banks) = match format {
            InesFormatVariant::Nes20 => {
                let prg_msb = (byte9 as u16) & RomQuota::BYTE9_PRG_MSB_MASK;
                let chr_msb = ((byte9 as u16) >> RomQuota::BYTE9_CHR_MSB_SHIFT)
                    & RomQuota::BYTE9_CHR_MSB_MASK;
                let prg = (prg_lsb as u16) | (prg_msb << RomQuota::BANK_MSB_SHIFT);
                let chr = (chr_lsb as u16) | (chr_msb << RomQuota::BANK_MSB_SHIFT);
                (prg as usize, chr as usize)
            }
            InesFormatVariant::InesV1 => (prg_lsb as usize, chr_lsb as usize),
        };

        if prg_banks == 0 {
            return Err(FcError::InvalidArgument);
        }

        let prg_rom_bytes = prg_banks
            .checked_mul(RomQuota::PRG_ROM_UNIT_BYTES)
            .ok_or(FcError::QuotaExceeded)?;
        if prg_rom_bytes > RomQuota::MAX_PRG_ROM_BYTES {
            return Err(FcError::QuotaExceeded);
        }

        let chr_rom_bytes = chr_banks
            .checked_mul(RomQuota::CHR_ROM_UNIT_BYTES)
            .ok_or(FcError::QuotaExceeded)?;
        if chr_rom_bytes > RomQuota::MAX_CHR_ROM_BYTES {
            return Err(FcError::QuotaExceeded);
        }

        let chr_ram_bytes = if chr_rom_bytes == 0 {
            RomQuota::DEFAULT_CHR_RAM_BYTES
        } else {
            0
        };

        let trainer = if has_trainer {
            Some(
                cursor
                    .read_exact_slice(RomQuota::TRAINER_BYTES)
                    .map_err(|_| FcError::TruncatedRom)?,
            )
        } else {
            None
        };

        let prg_rom = cursor
            .read_exact_slice(prg_rom_bytes)
            .map_err(|_| FcError::TruncatedRom)?;
        let chr_rom = if chr_rom_bytes > 0 {
            cursor
                .read_exact_slice(chr_rom_bytes)
                .map_err(|_| FcError::TruncatedRom)?
        } else {
            &[]
        };

        let header = InesHeader {
            format,
            mapper_id: MapperId::new(mapper_raw),
            submapper,
            mirroring,
            has_battery,
            has_trainer,
            prg_rom_bytes,
            chr_rom_bytes,
            chr_ram_bytes,
        };

        Ok(Self {
            header,
            trainer,
            prg_rom,
            chr_rom,
        })
    }
}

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

/// 全 5 マッパー共通のカートリッジインターフェースです。
pub trait Mapper {
    fn mapper_id(&self) -> MapperId;
    fn mirroring(&self) -> Mirroring;
    fn cpu_peek(&self, addr: CpuAddr) -> Option<u8>;
    fn cpu_read(&mut self, addr: CpuAddr) -> Option<u8>;
    fn cpu_write(&mut self, addr: CpuAddr, val: u8) -> bool;
    fn ppu_peek(&self, addr: PpuAddr) -> u8;
    fn ppu_read(&mut self, addr: PpuAddr) -> u8;
    fn ppu_write(&mut self, addr: PpuAddr, val: u8);
    fn notify_ppu_address(&mut self, _addr: PpuAddr, _ppu_dot: u64) {}
    fn tick_cpu_cycle(&mut self) {}
    fn irq_pending(&self) -> bool {
        false
    }
    fn sram_slice(&self) -> &[u8];
    fn load_sram(&mut self, data: &[u8]);
    fn save_state(&self, writer: &mut StateWriter);
    fn load_state(&mut self, reader: &mut StateReader<'_>) -> FcResult<()>;
}

/// 読み込み済みカートリッジ本体です。
pub struct Cartridge {
    header: InesHeader,
    prg_crc32: u32,
    chr_crc32: u32,
    chr_len: u32,
    trainer: Option<Vec<u8>>,
    mapper: Box<dyn Mapper>,
}

impl Cartridge {
    /// iNES v1 / NES 2.0 バイト列から対応 5 マッパー（0..=4）のいずれかを構築します。
    pub fn from_ines_bytes(bytes: &[u8]) -> FcResult<Self> {
        let parsed = ParsedInesImage::parse(bytes)?;
        let header = parsed.header;
        let prg_bank = RomBank::from_slice(parsed.prg_rom);
        let prg_crc32 = prg_bank.crc32();
        let chr_crc32 = Crc32::hash_to_u32(parsed.chr_rom);
        let chr_len = parsed.chr_rom.len() as u32;
        let mapper: Box<dyn Mapper> = match header.mapper_id {
            MapperId::NROM => Box::new(NromMapper::create(
                header.mirroring,
                prg_bank,
                parsed.chr_rom,
            )?),
            MapperId::MMC1 => Box::new(Mmc1Mapper::create(
                header.mirroring,
                prg_bank,
                parsed.chr_rom,
            )),
            MapperId::UXROM => Box::new(UxromMapper::create(
                header.mirroring,
                header.submapper,
                prg_bank,
                parsed.chr_rom,
            )),
            MapperId::CNROM => Box::new(CnromMapper::create(
                header.mirroring,
                header.submapper,
                prg_bank,
                parsed.chr_rom,
            )),
            MapperId::MMC3 => Box::new(Mmc3Mapper::create(
                header.mirroring,
                prg_bank,
                parsed.chr_rom,
            )),
            other => return Err(FcError::UnsupportedMapper(other)),
        };
        let trainer = parsed.trainer.map(|slice| slice.to_vec());
        Ok(Self {
            header,
            prg_crc32,
            chr_crc32,
            chr_len,
            trainer,
            mapper,
        })
    }

    pub fn header(&self) -> &InesHeader {
        &self.header
    }

    pub const fn prg_crc32(&self) -> u32 {
        self.prg_crc32
    }

    pub const fn chr_crc32(&self) -> u32 {
        self.chr_crc32
    }

    pub const fn chr_len(&self) -> u32 {
        self.chr_len
    }

    pub fn trainer(&self) -> Option<&[u8]> {
        self.trainer.as_deref()
    }

    pub fn mapper_id(&self) -> MapperId {
        self.mapper.mapper_id()
    }

    pub fn mirroring(&self) -> Mirroring {
        self.mapper.mirroring()
    }

    pub fn cpu_peek(&self, addr: CpuAddr) -> Option<u8> {
        self.mapper.cpu_peek(addr)
    }

    pub fn cpu_read(&mut self, addr: CpuAddr) -> Option<u8> {
        self.mapper.cpu_read(addr)
    }

    pub fn cpu_write(&mut self, addr: CpuAddr, val: u8) -> bool {
        self.mapper.cpu_write(addr, val)
    }

    pub fn ppu_peek(&self, addr: PpuAddr) -> u8 {
        self.mapper.ppu_peek(addr)
    }

    pub fn ppu_read(&mut self, addr: PpuAddr) -> u8 {
        self.mapper.ppu_read(addr)
    }

    pub fn ppu_write(&mut self, addr: PpuAddr, val: u8) {
        self.mapper.ppu_write(addr, val);
    }

    pub fn notify_ppu_address(&mut self, addr: PpuAddr, ppu_dot: u64) {
        self.mapper.notify_ppu_address(addr, ppu_dot);
    }

    pub fn tick_cpu_cycle(&mut self) {
        self.mapper.tick_cpu_cycle();
    }

    pub fn irq_pending(&self) -> bool {
        self.mapper.irq_pending()
    }

    pub fn sram_slice(&self) -> &[u8] {
        self.mapper.sram_slice()
    }

    pub fn load_sram(&mut self, data: &[u8]) {
        self.mapper.load_sram(data);
    }

    pub fn save_state(&self, writer: &mut StateWriter) {
        self.mapper.save_state(writer);
    }

    pub fn load_state(&mut self, reader: &mut StateReader<'_>) -> FcResult<()> {
        self.mapper.load_state(reader)
    }
}

/// セルフテスト・E2E 検証用の動的 `.nes` イメージビルダです。
pub struct InesRomBuilder {
    format: InesFormatVariant,
    mapper_id: MapperId,
    submapper: u8,
    mirroring: Mirroring,
    has_battery: bool,
    trainer: Option<Vec<u8>>,
    prg_16k_banks: usize,
    chr_8k_banks: usize,
    prg: Vec<u8>,
    chr: Vec<u8>,
}

impl InesRomBuilder {
    pub fn new(mapper_id: MapperId, prg_16k_banks: usize, chr_8k_banks: usize) -> Self {
        let p_banks = prg_16k_banks.max(1);
        let prg_len = p_banks.saturating_mul(RomQuota::PRG_ROM_UNIT_BYTES);
        let chr_len = chr_8k_banks.saturating_mul(RomQuota::CHR_ROM_UNIT_BYTES);
        Self {
            format: InesFormatVariant::InesV1,
            mapper_id,
            submapper: 0,
            mirroring: Mirroring::Horizontal,
            has_battery: false,
            trainer: None,
            prg_16k_banks: p_banks,
            chr_8k_banks,
            prg: vec![0u8; prg_len],
            chr: vec![0u8; chr_len],
        }
    }

    pub fn nrom_128() -> Self {
        Self::new(MapperId::NROM, 1, 0)
    }

    pub fn nrom_256() -> Self {
        Self::new(MapperId::NROM, 2, 0)
    }

    pub fn with_format(mut self, format: InesFormatVariant) -> Self {
        self.format = format;
        self
    }

    pub fn with_submapper(mut self, submapper: u8) -> Self {
        self.format = InesFormatVariant::Nes20;
        self.submapper = submapper & RomQuota::NES2_SUBMAPPER_MASK;
        self
    }

    pub fn with_mirroring(mut self, mirroring: Mirroring) -> Self {
        self.mirroring = mirroring;
        self
    }

    pub fn with_battery(mut self, has_battery: bool) -> Self {
        self.has_battery = has_battery;
        self
    }

    pub fn with_trainer_fill(mut self, fill: u8) -> Self {
        self.trainer = Some(vec![fill; RomQuota::TRAINER_BYTES]);
        self
    }

    pub fn with_chr_rom_fill(mut self, fill: u8) -> Self {
        self.chr_8k_banks = 1;
        self.chr = vec![fill; RomQuota::CHR_ROM_UNIT_BYTES];
        self
    }

    pub fn write_prg_at(mut self, addr: CpuAddr, code: &[u8]) -> Self {
        let is_128 = self.prg_16k_banks == 1;
        let base = addr.prg_rom_offset(is_128);
        for (i, &b) in code.iter().enumerate() {
            if let Some(pos) = base.checked_add(i)
                && let Some(slot) = self.prg.get_mut(pos)
            {
                *slot = b;
            }
        }
        self
    }

    pub fn write_prg_bank(mut self, bank_16k: usize, offset: u16, code: &[u8]) -> Self {
        let in_bank = (offset & RomQuota::PRG_16K_OFFSET_MASK) as usize;
        let base = bank_16k
            .saturating_mul(RomQuota::PRG_ROM_UNIT_BYTES)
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

    pub fn write_prg_bank_8k(mut self, bank_8k: usize, offset: u16, code: &[u8]) -> Self {
        let in_bank = (offset & RomQuota::PRG_8K_OFFSET_MASK) as usize;
        let base = bank_8k
            .saturating_mul(RomQuota::PRG_BANK_8K_BYTES)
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

    pub fn set_vector(self, vector: CpuAddr, target: CpuAddr) -> Self {
        let last_bank = self.prg_16k_banks.saturating_sub(1);
        self.set_bank_vector(last_bank, vector, target)
    }

    pub fn set_bank_vector(self, bank_16k: usize, vector: CpuAddr, target: CpuAddr) -> Self {
        let offset = vector.raw() & RomQuota::PRG_16K_OFFSET_MASK;
        self.write_prg_bank(bank_16k, offset, &[target.low_byte(), target.high_byte()])
    }

    pub fn with_reset_vector(self, target: CpuAddr) -> Self {
        self.set_vector(CpuAddr::RESET_VECTOR, target)
    }

    pub fn with_nmi_vector(self, target: CpuAddr) -> Self {
        self.set_vector(CpuAddr::NMI_VECTOR, target)
    }

    pub fn with_irq_vector(self, target: CpuAddr) -> Self {
        self.set_vector(CpuAddr::IRQ_VECTOR, target)
    }

    pub fn write_chr_tile_1k(
        mut self,
        bank_1k: usize,
        tile: u8,
        data: &[u8; PpuMemoryMap::CHR_TILE_BYTES],
    ) -> Self {
        let base = bank_1k
            .saturating_mul(RomQuota::CHR_BANK_1K_BYTES)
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

    pub fn write_chr_tile_4k(
        mut self,
        bank_4k: usize,
        tile: u8,
        data: &[u8; PpuMemoryMap::CHR_TILE_BYTES],
    ) -> Self {
        let base = bank_4k
            .saturating_mul(RomQuota::CHR_BANK_4K_BYTES)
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
        if self.has_battery {
            flag6 |= RomQuota::FLAG6_BATTERY_MASK;
        }
        if self.trainer.is_some() {
            flag6 |= RomQuota::FLAG6_TRAINER_MASK;
        }

        let mut flag7 = (mapper_raw as u8) & RomQuota::FLAG7_MAPPER_HIGH_MASK;
        let mut byte8 = 0u8;
        let mut byte9 = 0u8;
        if self.format == InesFormatVariant::Nes20 {
            flag7 |= RomQuota::FLAG7_NES2_SIGNATURE;
            byte8 = (((mapper_raw >> RomQuota::BYTE8_MAPPER_EXT_SHIFT) as u8)
                & RomQuota::BYTE8_MAPPER_EXT_MASK)
                | (self.submapper << RomQuota::NES2_SUBMAPPER_SHIFT);
            let prg_msb = ((self.prg_16k_banks >> RomQuota::BANK_MSB_SHIFT) as u8)
                & (RomQuota::BYTE9_PRG_MSB_MASK as u8);
            let chr_msb = ((self.chr_8k_banks >> RomQuota::BANK_MSB_SHIFT) as u8)
                & (RomQuota::BYTE9_CHR_MSB_MASK as u8);
            byte9 = prg_msb | (chr_msb << RomQuota::BYTE9_CHR_MSB_SHIFT);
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
            byte9,
            0,
            0,
            0,
            0,
            0,
            0,
        ];

        let trainer_len = self.trainer.as_ref().map_or(0, Vec::len);
        let mut out = Vec::with_capacity(
            header
                .len()
                .saturating_add(trainer_len)
                .saturating_add(self.prg.len())
                .saturating_add(self.chr.len()),
        );
        out.extend_from_slice(&header);
        if let Some(ref tr) = self.trainer {
            out.extend_from_slice(tr.as_slice());
        }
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
