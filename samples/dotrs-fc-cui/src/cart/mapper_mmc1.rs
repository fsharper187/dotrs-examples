use crate::cart::{Mapper, resolve_bank_offset};
use crate::domain::{CpuAddr, FcError, FcResult, MapperId, Mirroring, PpuAddr, RomQuota};
use crate::memory::{FixedRam, RomBank, StateReader, StateWriter};

const CTRL_RESET_MASK: u8 = 0x0C;
const CTRL_MIRROR_MASK: u8 = 0x03;
const CTRL_PRG_MODE_SHIFT: u32 = 2;
const CTRL_PRG_MODE_MASK: u8 = 0x03;
const CTRL_CHR_MODE_BIT: u8 = 0x10;
const SHIFT_RESET_BIT: u8 = 0x80;
const SHIFT_DATA_MASK: u8 = 0x1F;
const SHIFT_COMPLETE_COUNT: u8 = 5;
const PRG_BANK_MASK: u8 = 0x0F;
const PRG_RAM_DISABLE_BIT: u8 = 0x10;
const SUROM_THRESHOLD_16K: usize = 16;
const SUROM_OUTER_MASK: usize = 0x10;
const SUROM_INNER_LAST: usize = 0x0F;
const PRG_MODE_32K_MASK: usize = 0x0E;
const CHR_MODE_8K_MASK: usize = 0x1E;
const ADDR_CTRL_END: u16 = 0x9FFF;
const ADDR_CHR0_END: u16 = 0xBFFF;
const ADDR_CHR1_END: u16 = 0xDFFF;
const MIRROR_SINGLE_LOWER: u8 = 0;
const MIRROR_SINGLE_UPPER: u8 = 1;
const MIRROR_VERTICAL: u8 = 2;
const MIRROR_HORIZONTAL: u8 = 3;

/// Mapper 1（MMC1 / SxROM）実装です。
pub struct Mmc1Mapper {
    four_screen_locked: bool,
    prg_rom: RomBank,
    prg_16k_count: usize,
    prg_ram: FixedRam,
    chr_rom: Option<RomBank>,
    chr_ram: Option<FixedRam>,
    chr_4k_count: usize,
    shift_buf: u8,
    shift_count: u8,
    control: u8,
    chr_bank0: u8,
    chr_bank1: u8,
    prg_bank: u8,
    prg_ram_disabled: bool,
    cpu_cycle: u64,
    last_write_cycle: Option<u64>,
}

impl Mmc1Mapper {
    pub fn create(mirroring: Mirroring, prg_rom: RomBank, chr_rom: &[u8]) -> Self {
        let prg_16k_count = (prg_rom.len() / RomQuota::PRG_ROM_UNIT_BYTES).max(1);
        let (four_screen_locked, initial_mirror_bits) = match mirroring {
            Mirroring::FourScreen => (true, MIRROR_HORIZONTAL),
            Mirroring::Vertical => (false, MIRROR_VERTICAL),
            Mirroring::SingleScreenLower => (false, MIRROR_SINGLE_LOWER),
            Mirroring::SingleScreenUpper => (false, MIRROR_SINGLE_UPPER),
            Mirroring::Horizontal => (false, MIRROR_HORIZONTAL),
        };
        let (chr_rom_bank, chr_ram_bank, chr_4k_count) = if chr_rom.is_empty() {
            (
                None,
                Some(FixedRam::new(RomQuota::DEFAULT_CHR_RAM_BYTES)),
                2,
            )
        } else {
            let count = (chr_rom.len() / RomQuota::CHR_BANK_4K_BYTES).max(1);
            (Some(RomBank::from_slice(chr_rom)), None, count)
        };
        Self {
            four_screen_locked,
            prg_rom,
            prg_16k_count,
            prg_ram: FixedRam::new(RomQuota::DEFAULT_PRG_RAM_BYTES),
            chr_rom: chr_rom_bank,
            chr_ram: chr_ram_bank,
            chr_4k_count,
            shift_buf: 0,
            shift_count: 0,
            control: CTRL_RESET_MASK | initial_mirror_bits,
            chr_bank0: 0,
            chr_bank1: 0,
            prg_bank: 0,
            prg_ram_disabled: false,
            cpu_cycle: 0,
            last_write_cycle: None,
        }
    }

    pub const fn control(&self) -> u8 {
        self.control
    }

    pub const fn prg_ram_disabled(&self) -> bool {
        self.prg_ram_disabled
    }

    pub const fn prg_bank(&self) -> u8 {
        self.prg_bank
    }

    fn prg_offset(&self, addr: CpuAddr) -> usize {
        let raw = addr.raw();
        let in_bank = (raw & RomQuota::PRG_16K_OFFSET_MASK) as usize;
        let is_lower = raw <= RomQuota::PRG_WINDOW_16K_END;
        let outer_base = if self.prg_16k_count > SUROM_THRESHOLD_16K {
            (self.chr_bank0 as usize) & SUROM_OUTER_MASK
        } else {
            0
        };
        let mode = (self.control >> CTRL_PRG_MODE_SHIFT) & CTRL_PRG_MODE_MASK;
        let bank = match mode {
            0 | 1 => {
                let even = outer_base | ((self.prg_bank as usize) & PRG_MODE_32K_MASK);
                if is_lower { even } else { even | 1 }
            }
            2 => {
                if is_lower {
                    outer_base
                } else {
                    outer_base | (self.prg_bank as usize)
                }
            }
            _ => {
                if is_lower {
                    outer_base | (self.prg_bank as usize)
                } else if self.prg_16k_count > SUROM_THRESHOLD_16K {
                    outer_base | SUROM_INNER_LAST
                } else {
                    self.prg_16k_count.saturating_sub(1)
                }
            }
        };
        resolve_bank_offset(
            bank,
            self.prg_16k_count,
            RomQuota::PRG_ROM_UNIT_BYTES,
            in_bank,
        )
    }

    fn chr_offset(&self, addr: PpuAddr) -> usize {
        let raw = addr.masked();
        let in_bank = (raw & RomQuota::CHR_4K_OFFSET_MASK) as usize;
        let is_lower = raw <= RomQuota::CHR_WINDOW_4K_END;
        let bank = if (self.control & CTRL_CHR_MODE_BIT) == 0 {
            let even = (self.chr_bank0 as usize) & CHR_MODE_8K_MASK;
            if is_lower { even } else { even | 1 }
        } else if is_lower {
            self.chr_bank0 as usize
        } else {
            self.chr_bank1 as usize
        };
        resolve_bank_offset(
            bank,
            self.chr_4k_count,
            RomQuota::CHR_BANK_4K_BYTES,
            in_bank,
        )
    }

    fn commit_register(&mut self, addr: u16, data: u8) {
        if addr <= ADDR_CTRL_END {
            self.control = data;
        } else if addr <= ADDR_CHR0_END {
            self.chr_bank0 = data;
        } else if addr <= ADDR_CHR1_END {
            self.chr_bank1 = data;
        } else {
            self.prg_bank = data & PRG_BANK_MASK;
            self.prg_ram_disabled = (data & PRG_RAM_DISABLE_BIT) != 0;
        }
    }
}

impl Mapper for Mmc1Mapper {
    fn mapper_id(&self) -> MapperId {
        MapperId::MMC1
    }

    fn mirroring(&self) -> Mirroring {
        if self.four_screen_locked {
            return Mirroring::FourScreen;
        }
        match self.control & CTRL_MIRROR_MASK {
            MIRROR_SINGLE_LOWER => Mirroring::SingleScreenLower,
            MIRROR_SINGLE_UPPER => Mirroring::SingleScreenUpper,
            MIRROR_VERTICAL => Mirroring::Vertical,
            _ => Mirroring::Horizontal,
        }
    }

    fn cpu_peek(&self, addr: CpuAddr) -> Option<u8> {
        let raw = addr.raw();
        if (CpuAddr::PRG_RAM_START..=CpuAddr::PRG_RAM_END).contains(&raw) {
            if self.prg_ram_disabled {
                None
            } else {
                Some(self.prg_ram.read(addr.prg_ram_offset()))
            }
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
            if !self.prg_ram_disabled {
                self.prg_ram.write(addr.prg_ram_offset(), val);
            }
            return false;
        }
        if raw < CpuAddr::PRG_ROM_START {
            return false;
        }

        let prev_cycle = self.cpu_cycle.wrapping_sub(1);
        let consecutive = self.last_write_cycle == Some(prev_cycle);
        self.last_write_cycle = Some(self.cpu_cycle);
        if consecutive {
            return false;
        }

        if (val & SHIFT_RESET_BIT) != 0 {
            self.shift_buf = 0;
            self.shift_count = 0;
            self.control |= CTRL_RESET_MASK;
            return true;
        }

        let bit = val & 1;
        self.shift_buf |= bit << self.shift_count;
        self.shift_count = self.shift_count.saturating_add(1);
        if self.shift_count == SHIFT_COMPLETE_COUNT {
            let data = self.shift_buf & SHIFT_DATA_MASK;
            self.commit_register(raw, data);
            self.shift_buf = 0;
            self.shift_count = 0;
            true
        } else {
            false
        }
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

    fn tick_cpu_cycle(&mut self) {
        self.cpu_cycle = self.cpu_cycle.wrapping_add(1);
    }

    fn sram_slice(&self) -> &[u8] {
        self.prg_ram.as_slice()
    }

    fn load_sram(&mut self, data: &[u8]) {
        self.prg_ram.load_prefix(data);
    }

    fn save_state(&self, writer: &mut StateWriter) {
        writer.write_u8(self.shift_buf);
        writer.write_u8(self.shift_count);
        writer.write_u8(self.control);
        writer.write_u8(self.chr_bank0);
        writer.write_u8(self.chr_bank1);
        writer.write_u8(self.prg_bank);
        writer.write_bool(self.prg_ram_disabled);
        writer.write_u64_le(self.cpu_cycle);
        writer.write_opt_u64(self.last_write_cycle);
        writer.write_bytes(self.prg_ram.as_slice());
        if let Some(ref ram) = self.chr_ram {
            writer.write_bool(true);
            writer.write_bytes(ram.as_slice());
        } else {
            writer.write_bool(false);
        }
    }

    fn load_state(&mut self, reader: &mut StateReader<'_>) -> FcResult<()> {
        let shift_buf = reader.read_u8()?;
        let shift_count = reader.read_u8()?;
        let control = reader.read_u8()?;
        let chr_bank0 = reader.read_u8()?;
        let chr_bank1 = reader.read_u8()?;
        let prg_bank = reader.read_u8()?;
        let prg_ram_disabled = reader.read_bool()?;
        let cpu_cycle = reader.read_u64_le()?;
        let last_write_cycle = reader.read_opt_u64()?;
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
        self.shift_buf = shift_buf;
        self.shift_count = shift_count;
        self.control = control;
        self.chr_bank0 = chr_bank0;
        self.chr_bank1 = chr_bank1;
        self.prg_bank = prg_bank;
        self.prg_ram_disabled = prg_ram_disabled;
        self.cpu_cycle = cpu_cycle;
        self.last_write_cycle = last_write_cycle;
        self.prg_ram.copy_from_exact(prg_ram_bytes)?;
        if let (Some(ram), Some(src)) = (self.chr_ram.as_mut(), chr_slice) {
            ram.copy_from_exact(src)?;
        }
        Ok(())
    }
}
