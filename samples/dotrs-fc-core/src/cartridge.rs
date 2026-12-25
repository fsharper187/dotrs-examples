use alloc::boxed::Box;
use alloc::vec;
use alloc::vec::Vec;
use dotrs::System::IO::SliceCursor;

use crate::domain::{
    CpuAddr, FcError, FcResult, InesFormatVariant, MapperId, Mirroring, PpuAddr, RomQuota,
};
use crate::memory::{FixedRam, RomBank};

/// 解析済み iNES v1 / NES 2.0 カートリッジヘッダです。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InesHeader {
    pub format: InesFormatVariant,
    pub mapper_id: MapperId,
    pub mirroring: Mirroring,
    pub has_battery: bool,
    pub has_trainer: bool,
    pub prg_rom_bytes: usize,
    pub chr_rom_bytes: usize,
    pub chr_ram_bytes: usize,
}

impl InesHeader {
    /// バイト列先頭から iNES v1 / NES 2.0 ヘッダを検証・解析します。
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

        let mapper_raw = match format {
            InesFormatVariant::Nes20 => {
                let lo = (flag6 >> RomQuota::FLAG6_MAPPER_LOW_SHIFT) as u16;
                let hi = (flag7 & RomQuota::FLAG7_MAPPER_HIGH_MASK) as u16;
                let ext = ((byte8 & RomQuota::BYTE8_MAPPER_EXT_MASK) as u16)
                    << RomQuota::BYTE8_MAPPER_EXT_SHIFT;
                lo | hi | ext
            }
            InesFormatVariant::InesV1 => {
                let lo = (flag6 >> RomQuota::FLAG6_MAPPER_LOW_SHIFT) as u16;
                let tail_all_zero = tail.iter().all(|&b| b == 0);
                let reserved_clear = (flag7 & RomQuota::FLAG7_NES2_MASK) == 0;
                if reserved_clear && tail_all_zero {
                    lo | ((flag7 & RomQuota::FLAG7_MAPPER_HIGH_MASK) as u16)
                } else {
                    lo
                }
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

/// カートリッジ側マッパーの共通インターフェースです。
pub trait Mapper {
    fn mapper_id(&self) -> MapperId;
    fn mirroring(&self) -> Mirroring;
    fn cpu_peek(&self, addr: CpuAddr) -> Option<u8>;
    fn cpu_read(&mut self, addr: CpuAddr) -> Option<u8>;
    fn cpu_write(&mut self, addr: CpuAddr, val: u8) -> bool;
    fn ppu_peek(&self, addr: PpuAddr) -> u8;
    fn ppu_read(&mut self, addr: PpuAddr) -> u8;
    fn ppu_write(&mut self, addr: PpuAddr, val: u8);
    fn tick_cpu_cycle(&mut self) {}
    fn irq_pending(&self) -> bool {
        false
    }
    fn sram_slice(&self) -> &[u8];
    fn load_sram(&mut self, data: &[u8]);
}

/// Mapper 0（NROM-128 / NROM-256）の実装です。
pub struct NromMapper {
    mirroring: Mirroring,
    prg_rom: RomBank,
    is_nrom_128: bool,
    prg_ram: FixedRam,
    chr_rom: Option<RomBank>,
    chr_ram: Option<FixedRam>,
}

impl NromMapper {
    pub fn create(mirroring: Mirroring, prg_rom: RomBank, chr_rom: &[u8]) -> FcResult<Self> {
        let prg_len = prg_rom.len();
        if prg_len != RomQuota::PRG_ROM_UNIT_BYTES && prg_len != RomQuota::NROM_256_PRG_BYTES {
            return Err(FcError::InvalidArgument);
        }
        let is_nrom_128 = prg_len == RomQuota::PRG_ROM_UNIT_BYTES;
        let (chr_rom_bank, chr_ram_bank) = if chr_rom.is_empty() {
            (None, Some(FixedRam::new(RomQuota::DEFAULT_CHR_RAM_BYTES)))
        } else {
            (Some(RomBank::from_slice(chr_rom)), None)
        };
        Ok(Self {
            mirroring,
            prg_rom,
            is_nrom_128,
            prg_ram: FixedRam::new(RomQuota::DEFAULT_PRG_RAM_BYTES),
            chr_rom: chr_rom_bank,
            chr_ram: chr_ram_bank,
        })
    }

    pub fn prg_crc32(&self) -> u32 {
        self.prg_rom.crc32()
    }
}

impl Mapper for NromMapper {
    fn mapper_id(&self) -> MapperId {
        MapperId::NROM
    }

    fn mirroring(&self) -> Mirroring {
        self.mirroring
    }

    fn cpu_peek(&self, addr: CpuAddr) -> Option<u8> {
        let raw = addr.raw();
        if (CpuAddr::PRG_RAM_START..=CpuAddr::PRG_RAM_END).contains(&raw) {
            Some(self.prg_ram.read(addr.prg_ram_offset()))
        } else if raw >= CpuAddr::PRG_ROM_START {
            Some(self.prg_rom.read(addr.prg_rom_offset(self.is_nrom_128)))
        } else {
            None
        }
    }

    fn cpu_read(&mut self, addr: CpuAddr) -> Option<u8> {
        self.cpu_peek(addr)
    }

    fn cpu_write(&mut self, addr: CpuAddr, val: u8) -> bool {
        let raw = addr.raw();
        if (CpuAddr::PRG_RAM_START..=CpuAddr::PRG_RAM_END).contains(&raw) {
            self.prg_ram.write(addr.prg_ram_offset(), val);
            true
        } else {
            false
        }
    }

    fn ppu_peek(&self, addr: PpuAddr) -> u8 {
        let raw = addr.masked();
        if raw > PpuAddr::PATTERN_END {
            return 0;
        }
        let offset = raw as usize;
        if let Some(ref rom) = self.chr_rom {
            rom.read(offset)
        } else if let Some(ref ram) = self.chr_ram {
            ram.read(offset)
        } else {
            0
        }
    }

    fn ppu_read(&mut self, addr: PpuAddr) -> u8 {
        self.ppu_peek(addr)
    }

    fn ppu_write(&mut self, addr: PpuAddr, val: u8) {
        let raw = addr.masked();
        if raw > PpuAddr::PATTERN_END {
            return;
        }
        if let Some(ref mut ram) = self.chr_ram {
            ram.write(raw as usize, val);
        }
    }

    fn sram_slice(&self) -> &[u8] {
        self.prg_ram.as_slice()
    }

    fn load_sram(&mut self, data: &[u8]) {
        self.prg_ram.load_prefix(data);
    }
}

/// 読み込み済みカートリッジ本体です。
pub struct Cartridge {
    header: InesHeader,
    prg_crc32: u32,
    trainer: Option<Vec<u8>>,
    mapper: Box<dyn Mapper>,
}

impl Cartridge {
    /// iNES v1 / NES 2.0 バイト列からカートリッジを構築します。
    pub fn from_ines_bytes(bytes: &[u8]) -> FcResult<Self> {
        let parsed = ParsedInesImage::parse(bytes)?;
        if parsed.header.mapper_id != MapperId::NROM {
            return Err(FcError::UnsupportedMapper(parsed.header.mapper_id));
        }
        let prg_bank = RomBank::from_slice(parsed.prg_rom);
        let prg_crc32 = prg_bank.crc32();
        let mapper = NromMapper::create(parsed.header.mirroring, prg_bank, parsed.chr_rom)?;
        let trainer = parsed.trainer.map(|slice| slice.to_vec());
        Ok(Self {
            header: parsed.header,
            prg_crc32,
            trainer,
            mapper: Box::new(mapper),
        })
    }

    /// 任意のカスタム `Mapper` 実装からカートリッジを構築します。
    pub fn from_custom_mapper(
        header: InesHeader,
        prg_crc32: u32,
        trainer: Option<Vec<u8>>,
        mapper: Box<dyn Mapper>,
    ) -> Self {
        Self {
            header,
            prg_crc32,
            trainer,
            mapper,
        }
    }

    pub fn header(&self) -> &InesHeader {
        &self.header
    }

    pub fn prg_crc32(&self) -> u32 {
        self.prg_crc32
    }

    pub fn trainer(&self) -> Option<&[u8]> {
        self.trainer.as_deref()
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
}

/// セルフテスト・E2E 検証用の動的 `.nes` イメージビルダです。
pub struct InesRomBuilder {
    format: InesFormatVariant,
    mapper_id: MapperId,
    mirroring: Mirroring,
    has_battery: bool,
    trainer: Option<Vec<u8>>,
    prg: Vec<u8>,
    chr: Vec<u8>,
    is_nrom_128: bool,
}

impl InesRomBuilder {
    pub fn nrom_128() -> Self {
        Self {
            format: InesFormatVariant::InesV1,
            mapper_id: MapperId::NROM,
            mirroring: Mirroring::Horizontal,
            has_battery: false,
            trainer: None,
            prg: vec![0u8; RomQuota::PRG_ROM_UNIT_BYTES],
            chr: Vec::new(),
            is_nrom_128: true,
        }
    }

    pub fn nrom_256() -> Self {
        Self {
            format: InesFormatVariant::InesV1,
            mapper_id: MapperId::NROM,
            mirroring: Mirroring::Horizontal,
            has_battery: false,
            trainer: None,
            prg: vec![0u8; RomQuota::NROM_256_PRG_BYTES],
            chr: Vec::new(),
            is_nrom_128: false,
        }
    }

    pub fn with_format(mut self, format: InesFormatVariant) -> Self {
        self.format = format;
        self
    }

    pub fn with_mapper_id(mut self, mapper_id: MapperId) -> Self {
        self.mapper_id = mapper_id;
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
        self.chr = vec![fill; RomQuota::CHR_ROM_UNIT_BYTES];
        self
    }

    /// 指定 CPU アドレス（`$8000..=$FFFF`）へ機械語バイト列を書き込みます。
    pub fn write_prg_at(mut self, addr: CpuAddr, code: &[u8]) -> Self {
        let base = addr.prg_rom_offset(self.is_nrom_128);
        for (i, &b) in code.iter().enumerate() {
            if let Some(pos) = base.checked_add(i)
                && let Some(slot) = self.prg.get_mut(pos)
            {
                *slot = b;
            }
        }
        self
    }

    pub fn set_vector(mut self, vector: CpuAddr, target: CpuAddr) -> Self {
        let lo_off = vector.prg_rom_offset(self.is_nrom_128);
        let hi_off = vector.wrapping_add(1).prg_rom_offset(self.is_nrom_128);
        if let Some(slot) = self.prg.get_mut(lo_off) {
            *slot = target.low_byte();
        }
        if let Some(slot) = self.prg.get_mut(hi_off) {
            *slot = target.high_byte();
        }
        self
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

    pub fn build_bytes(&self) -> Vec<u8> {
        let prg_banks = self.prg.len() / RomQuota::PRG_ROM_UNIT_BYTES;
        let chr_banks = self.chr.len() / RomQuota::CHR_ROM_UNIT_BYTES;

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
            byte8 = ((mapper_raw >> RomQuota::BYTE8_MAPPER_EXT_SHIFT) as u8)
                & RomQuota::BYTE8_MAPPER_EXT_MASK;
            let prg_msb = ((prg_banks >> RomQuota::BANK_MSB_SHIFT) as u8)
                & (RomQuota::BYTE9_PRG_MSB_MASK as u8);
            let chr_msb = ((chr_banks >> RomQuota::BANK_MSB_SHIFT) as u8)
                & (RomQuota::BYTE9_CHR_MSB_MASK as u8);
            byte9 = prg_msb | (chr_msb << RomQuota::BYTE9_CHR_MSB_SHIFT);
        }

        let [m0, m1, m2, m3] = RomQuota::INES_MAGIC;
        let header: [u8; RomQuota::HEADER_BYTES] = [
            m0,
            m1,
            m2,
            m3,
            prg_banks as u8,
            chr_banks as u8,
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
        let total = header
            .len()
            .saturating_add(trainer_len)
            .saturating_add(self.prg.len())
            .saturating_add(self.chr.len());
        let mut out = Vec::with_capacity(total);
        out.extend_from_slice(&header);
        if let Some(ref tr) = self.trainer {
            out.extend_from_slice(tr.as_slice());
        }
        out.extend_from_slice(self.prg.as_slice());
        out.extend_from_slice(self.chr.as_slice());
        out
    }

    pub fn build_cartridge(&self) -> FcResult<Cartridge> {
        let bytes = self.build_bytes();
        Cartridge::from_ines_bytes(&bytes)
    }
}
