use crate::cart::{Mapper, resolve_bank_offset};
use crate::domain::{CpuAddr, FcError, FcResult, MapperId, Mirroring, PpuAddr, RomQuota};
use crate::memory::{FixedRam, RomBank, StateReader, StateWriter};

/// Mapper 2（UxROM）実装です。
pub struct UxromMapper {
    mirroring: Mirroring,
    submapper: u8,
    prg_rom: RomBank,
    prg_16k_count: usize,
    prg_ram: FixedRam,
    chr_rom: Option<RomBank>,
    chr_ram: Option<FixedRam>,
    selected_bank: usize,
}

impl UxromMapper {
    pub fn create(mirroring: Mirroring, submapper: u8, prg_rom: RomBank, chr_rom: &[u8]) -> Self {
        let prg_16k_count = (prg_rom.len() / RomQuota::PRG_ROM_UNIT_BYTES).max(1);
        let (chr_rom_bank, chr_ram_bank) = if chr_rom.is_empty() {
            (None, Some(FixedRam::new(RomQuota::DEFAULT_CHR_RAM_BYTES)))
        } else {
            (Some(RomBank::from_slice(chr_rom)), None)
        };
        Self {
            mirroring,
            submapper,
            prg_rom,
            prg_16k_count,
            prg_ram: FixedRam::new(RomQuota::DEFAULT_PRG_RAM_BYTES),
            chr_rom: chr_rom_bank,
            chr_ram: chr_ram_bank,
            selected_bank: 0,
        }
    }

    pub const fn selected_bank(&self) -> usize {
        self.selected_bank
    }

    fn prg_offset(&self, addr: CpuAddr) -> usize {
        let raw = addr.raw();
        let in_bank = (raw & RomQuota::PRG_16K_OFFSET_MASK) as usize;
        let bank = if raw <= RomQuota::PRG_WINDOW_16K_END {
            self.selected_bank
        } else {
            self.prg_16k_count.saturating_sub(1)
        };
        resolve_bank_offset(
            bank,
            self.prg_16k_count,
            RomQuota::PRG_ROM_UNIT_BYTES,
            in_bank,
        )
    }
}

impl Mapper for UxromMapper {
    fn mapper_id(&self) -> MapperId {
        MapperId::UXROM
    }

    fn mirroring(&self) -> Mirroring {
        self.mirroring
    }

    fn cpu_peek(&self, addr: CpuAddr) -> Option<u8> {
        let raw = addr.raw();
        if (CpuAddr::PRG_RAM_START..=CpuAddr::PRG_RAM_END).contains(&raw) {
            Some(self.prg_ram.read(addr.prg_ram_offset()))
        } else if raw >= CpuAddr::PRG_ROM_START {
            Some(self.prg_rom.read(self.prg_offset(addr)))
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
            return false;
        }
        if raw >= CpuAddr::PRG_ROM_START {
            let effective = if self.submapper == RomQuota::SUBMAPPER_BUS_CONFLICT_AND {
                val & self.prg_rom.read(self.prg_offset(addr))
            } else {
                val
            };
            let prev = self.selected_bank;
            self.selected_bank = (effective as usize)
                .checked_rem(self.prg_16k_count)
                .unwrap_or(0);
            return self.selected_bank != prev;
        }
        false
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
        writer.write_u32_le(self.selected_bank as u32);
        writer.write_bytes(self.prg_ram.as_slice());
        if let Some(ref ram) = self.chr_ram {
            writer.write_bool(true);
            writer.write_bytes(ram.as_slice());
        } else {
            writer.write_bool(false);
        }
    }

    fn load_state(&mut self, reader: &mut StateReader<'_>) -> FcResult<()> {
        let selected_bank = reader.read_u32_le()? as usize;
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
        self.selected_bank = selected_bank.checked_rem(self.prg_16k_count).unwrap_or(0);
        self.prg_ram.copy_from_exact(prg_ram_bytes)?;
        if let (Some(ram), Some(src)) = (self.chr_ram.as_mut(), chr_slice) {
            ram.copy_from_exact(src)?;
        }
        Ok(())
    }
}

/// Mapper 3（CNROM）実装です。
pub struct CnromMapper {
    mirroring: Mirroring,
    submapper: u8,
    prg_rom: RomBank,
    is_prg_16k: bool,
    prg_ram: FixedRam,
    chr_rom: Option<RomBank>,
    chr_ram: Option<FixedRam>,
    chr_8k_count: usize,
    selected_chr_bank: usize,
}

impl CnromMapper {
    pub fn create(mirroring: Mirroring, submapper: u8, prg_rom: RomBank, chr_rom: &[u8]) -> Self {
        let is_prg_16k = prg_rom.len() <= RomQuota::PRG_ROM_UNIT_BYTES;
        let (chr_rom_bank, chr_ram_bank, chr_8k_count) = if chr_rom.is_empty() {
            (
                None,
                Some(FixedRam::new(RomQuota::DEFAULT_CHR_RAM_BYTES)),
                1,
            )
        } else {
            let count = (chr_rom.len() / RomQuota::CHR_ROM_UNIT_BYTES).max(1);
            (Some(RomBank::from_slice(chr_rom)), None, count)
        };
        Self {
            mirroring,
            submapper,
            prg_rom,
            is_prg_16k,
            prg_ram: FixedRam::new(RomQuota::DEFAULT_PRG_RAM_BYTES),
            chr_rom: chr_rom_bank,
            chr_ram: chr_ram_bank,
            chr_8k_count,
            selected_chr_bank: 0,
        }
    }

    pub const fn selected_chr_bank(&self) -> usize {
        self.selected_chr_bank
    }

    fn prg_offset(&self, addr: CpuAddr) -> usize {
        addr.prg_rom_offset(self.is_prg_16k)
    }

    fn chr_offset(&self, addr: PpuAddr) -> usize {
        let in_bank = (addr.masked() & RomQuota::CHR_8K_OFFSET_MASK) as usize;
        resolve_bank_offset(
            self.selected_chr_bank,
            self.chr_8k_count,
            RomQuota::CHR_ROM_UNIT_BYTES,
            in_bank,
        )
    }
}

impl Mapper for CnromMapper {
    fn mapper_id(&self) -> MapperId {
        MapperId::CNROM
    }

    fn mirroring(&self) -> Mirroring {
        self.mirroring
    }

    fn cpu_peek(&self, addr: CpuAddr) -> Option<u8> {
        let raw = addr.raw();
        if (CpuAddr::PRG_RAM_START..=CpuAddr::PRG_RAM_END).contains(&raw) {
            Some(self.prg_ram.read(addr.prg_ram_offset()))
        } else if raw >= CpuAddr::PRG_ROM_START {
            Some(self.prg_rom.read(self.prg_offset(addr)))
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
            return false;
        }
        if raw >= CpuAddr::PRG_ROM_START {
            let effective = if self.submapper == RomQuota::SUBMAPPER_BUS_CONFLICT_AND {
                val & self.prg_rom.read(self.prg_offset(addr))
            } else {
                val
            };
            let prev = self.selected_chr_bank;
            self.selected_chr_bank = (effective as usize)
                .checked_rem(self.chr_8k_count)
                .unwrap_or(0);
            return self.selected_chr_bank != prev;
        }
        false
    }

    fn ppu_peek(&self, addr: PpuAddr) -> u8 {
        if addr.masked() > PpuAddr::PATTERN_END {
            return 0;
        }
        let offset = self.chr_offset(addr);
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
        if addr.masked() > PpuAddr::PATTERN_END {
            return;
        }
        let offset = self.chr_offset(addr);
        if let Some(ref mut ram) = self.chr_ram {
            ram.write(offset, val);
        }
    }

    fn sram_slice(&self) -> &[u8] {
        self.prg_ram.as_slice()
    }

    fn load_sram(&mut self, data: &[u8]) {
        self.prg_ram.load_prefix(data);
    }

    fn save_state(&self, writer: &mut StateWriter) {
        writer.write_u32_le(self.selected_chr_bank as u32);
        writer.write_bytes(self.prg_ram.as_slice());
        if let Some(ref ram) = self.chr_ram {
            writer.write_bool(true);
            writer.write_bytes(ram.as_slice());
        } else {
            writer.write_bool(false);
        }
    }

    fn load_state(&mut self, reader: &mut StateReader<'_>) -> FcResult<()> {
        let selected_chr_bank = reader.read_u32_le()? as usize;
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
        self.selected_chr_bank = selected_chr_bank
            .checked_rem(self.chr_8k_count)
            .unwrap_or(0);
        self.prg_ram.copy_from_exact(prg_ram_bytes)?;
        if let (Some(ram), Some(src)) = (self.chr_ram.as_mut(), chr_slice) {
            ram.copy_from_exact(src)?;
        }
        Ok(())
    }
}
