use crate::cart::Mapper;
use crate::domain::{CpuAddr, FcError, FcResult, MapperId, Mirroring, PpuAddr, RomQuota};
use crate::memory::{FixedRam, RomBank, StateReader, StateWriter};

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

    fn save_state(&self, writer: &mut StateWriter) {
        writer.write_bytes(self.prg_ram.as_slice());
        if let Some(ref ram) = self.chr_ram {
            writer.write_bool(true);
            writer.write_bytes(ram.as_slice());
        } else {
            writer.write_bool(false);
        }
    }

    fn load_state(&mut self, reader: &mut StateReader<'_>) -> FcResult<()> {
        let prg_ram_bytes = reader.read_exact_slice(self.prg_ram.len())?;
        let has_chr_ram = reader.read_bool()?;
        let chr_slice = if has_chr_ram {
            let expected = self
                .chr_ram
                .as_ref()
                .ok_or(FcError::InvalidStateData)?
                .len();
            Some(reader.read_exact_slice(expected)?)
        } else {
            if self.chr_ram.is_some() {
                return Err(FcError::InvalidStateData);
            }
            None
        };
        self.prg_ram.copy_from_exact(prg_ram_bytes)?;
        if let (Some(ram), Some(src)) = (self.chr_ram.as_mut(), chr_slice) {
            ram.copy_from_exact(src)?;
        }
        Ok(())
    }
}
