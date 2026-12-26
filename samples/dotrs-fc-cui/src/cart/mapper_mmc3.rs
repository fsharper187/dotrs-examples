use crate::cart::{Mapper, resolve_bank_offset};
use crate::domain::{CpuAddr, FcError, FcResult, MapperId, Mirroring, PpuAddr, RomQuota};
use crate::memory::{FixedRam, RomBank, StateReader, StateWriter};

/// Mapper 4（MMC3 / TxROM）タイミングおよびレジスタ定数群です。
pub struct Mmc3Spec;

impl Mmc3Spec {
    pub const REG_COUNT: usize = 8;
    pub const BANK_SELECT_REG_MASK: usize = 0x07;
    pub const PRG_MODE_BIT: u8 = 0x40;
    pub const CHR_A12_INVERT_BIT: u8 = 0x80;
    pub const CHR_2K_MASK: u8 = 0xFE;
    pub const PRG_BANK_MASK: u8 = 0x3F;
    pub const MIRROR_HORIZONTAL_BIT: u8 = 0x01;
    pub const PRG_RAM_ENABLE_BIT: u8 = 0x80;
    pub const PRG_RAM_WP_BIT: u8 = 0x40;
    pub const A12_LOW_FILTER_DOTS: u64 = 12;
    pub const PRG_SLOT_SHIFT: u32 = 13;
    pub const CHR_SLOT_SHIFT: u32 = 10;
    pub const ADDR_BANK_END: u16 = 0x9FFF;
    pub const ADDR_MIRROR_END: u16 = 0xBFFF;
    pub const ADDR_IRQ_LATCH_END: u16 = 0xDFFF;
    pub const EVEN_ODD_MASK: u16 = 0x0001;
    pub const REG_R0: usize = 0;
    pub const REG_R1: usize = 1;
    pub const REG_R2: usize = 2;
    pub const REG_R3: usize = 3;
    pub const REG_R4: usize = 4;
    pub const REG_R5: usize = 5;
    pub const REG_R6: usize = 6;
    pub const REG_R7: usize = 7;
    pub const CHR_RAM_1K_BANKS: usize = 8;
}

/// Mapper 4（MMC3 / TxROM：8KB PRG×2・2KB/1KB CHR・A12 スキャンライン IRQ）実装です。
pub struct Mmc3Mapper {
    four_screen_locked: bool,
    mirror_horizontal: bool,
    prg_rom: RomBank,
    prg_8k_count: usize,
    prg_ram: FixedRam,
    prg_ram_enabled: bool,
    prg_ram_write_protect: bool,
    chr_rom: Option<RomBank>,
    chr_ram: Option<FixedRam>,
    chr_1k_count: usize,
    bank_select: u8,
    regs: [u8; Mmc3Spec::REG_COUNT],
    irq_latch: u8,
    irq_counter: u8,
    irq_reload: bool,
    irq_enabled: bool,
    irq_pending: bool,
    a12_high_state: bool,
    last_a12_high_dot: Option<u64>,
}

impl Mmc3Mapper {
    pub fn create(mirroring: Mirroring, prg_rom: RomBank, chr_rom: &[u8]) -> Self {
        let prg_8k_count = (prg_rom.len() / RomQuota::PRG_BANK_8K_BYTES).max(1);
        let (four_screen_locked, mirror_horizontal) = match mirroring {
            Mirroring::FourScreen => (true, true),
            Mirroring::Vertical => (false, false),
            Mirroring::Horizontal | Mirroring::SingleScreenLower | Mirroring::SingleScreenUpper => {
                (false, true)
            }
        };
        let (chr_rom_bank, chr_ram_bank, chr_1k_count) = if chr_rom.is_empty() {
            (
                None,
                Some(FixedRam::new(RomQuota::DEFAULT_CHR_RAM_BYTES)),
                Mmc3Spec::CHR_RAM_1K_BANKS,
            )
        } else {
            let count = (chr_rom.len() / RomQuota::CHR_BANK_1K_BYTES).max(1);
            (Some(RomBank::from_slice(chr_rom)), None, count)
        };
        Self {
            four_screen_locked,
            mirror_horizontal,
            prg_rom,
            prg_8k_count,
            prg_ram: FixedRam::new(RomQuota::DEFAULT_PRG_RAM_BYTES),
            prg_ram_enabled: true,
            prg_ram_write_protect: false,
            chr_rom: chr_rom_bank,
            chr_ram: chr_ram_bank,
            chr_1k_count,
            bank_select: 0,
            regs: [0; Mmc3Spec::REG_COUNT],
            irq_latch: 0,
            irq_counter: 0,
            irq_reload: false,
            irq_enabled: false,
            irq_pending: false,
            a12_high_state: false,
            last_a12_high_dot: None,
        }
    }

    pub const fn irq_counter(&self) -> u8 {
        self.irq_counter
    }

    pub const fn irq_latch(&self) -> u8 {
        self.irq_latch
    }

    fn reg_at(&self, index: usize) -> usize {
        self.regs.get(index).copied().unwrap_or(0) as usize
    }

    fn prg_offset(&self, addr: CpuAddr) -> usize {
        let raw = addr.raw();
        let in_bank = (raw & RomQuota::PRG_8K_OFFSET_MASK) as usize;
        let slot = (raw.wrapping_sub(CpuAddr::PRG_ROM_START) >> Mmc3Spec::PRG_SLOT_SHIFT) as usize;
        let second_last = self.prg_8k_count.saturating_sub(2);
        let last = self.prg_8k_count.saturating_sub(1);
        let prg_mode = (self.bank_select & Mmc3Spec::PRG_MODE_BIT) != 0;
        let r6 = self.reg_at(Mmc3Spec::REG_R6);
        let r7 = self.reg_at(Mmc3Spec::REG_R7);
        let bank = match (prg_mode, slot) {
            (false, 0) => r6,
            (false, 1) => r7,
            (false, 2) => second_last,
            (true, 0) => second_last,
            (true, 1) => r7,
            (true, 2) => r6,
            _ => last,
        };
        resolve_bank_offset(
            bank,
            self.prg_8k_count,
            RomQuota::PRG_BANK_8K_BYTES,
            in_bank,
        )
    }

    fn chr_offset(&self, addr: PpuAddr) -> usize {
        let masked = addr.masked();
        let in_bank = (masked & RomQuota::CHR_1K_OFFSET_MASK) as usize;
        let slot = (masked >> Mmc3Spec::CHR_SLOT_SHIFT) as usize;
        let r0 = self.reg_at(Mmc3Spec::REG_R0);
        let r1 = self.reg_at(Mmc3Spec::REG_R1);
        let r2 = self.reg_at(Mmc3Spec::REG_R2);
        let r3 = self.reg_at(Mmc3Spec::REG_R3);
        let r4 = self.reg_at(Mmc3Spec::REG_R4);
        let r5 = self.reg_at(Mmc3Spec::REG_R5);
        let invert = (self.bank_select & Mmc3Spec::CHR_A12_INVERT_BIT) != 0;
        let bank = match (invert, slot) {
            (false, 0) => r0,
            (false, 1) => r0.saturating_add(1),
            (false, 2) => r1,
            (false, 3) => r1.saturating_add(1),
            (false, 4) => r2,
            (false, 5) => r3,
            (false, 6) => r4,
            (false, _) => r5,
            (true, 0) => r2,
            (true, 1) => r3,
            (true, 2) => r4,
            (true, 3) => r5,
            (true, 4) => r0,
            (true, 5) => r0.saturating_add(1),
            (true, 6) => r1,
            (true, _) => r1.saturating_add(1),
        };
        resolve_bank_offset(
            bank,
            self.chr_1k_count,
            RomQuota::CHR_BANK_1K_BYTES,
            in_bank,
        )
    }

    fn clock_irq_counter(&mut self) {
        if self.irq_counter == 0 || self.irq_reload {
            self.irq_counter = self.irq_latch;
            self.irq_reload = false;
        } else {
            self.irq_counter = self.irq_counter.wrapping_sub(1);
        }
        if self.irq_counter == 0 && self.irq_enabled {
            self.irq_pending = true;
        }
    }
}

impl Mapper for Mmc3Mapper {
    fn mapper_id(&self) -> MapperId {
        MapperId::MMC3
    }

    fn mirroring(&self) -> Mirroring {
        if self.four_screen_locked {
            Mirroring::FourScreen
        } else if self.mirror_horizontal {
            Mirroring::Horizontal
        } else {
            Mirroring::Vertical
        }
    }

    fn cpu_peek(&self, addr: CpuAddr) -> Option<u8> {
        let raw = addr.raw();
        if (CpuAddr::PRG_RAM_START..=CpuAddr::PRG_RAM_END).contains(&raw) {
            if self.prg_ram_enabled {
                Some(self.prg_ram.read(addr.prg_ram_offset()))
            } else {
                None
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
            if self.prg_ram_enabled && !self.prg_ram_write_protect {
                self.prg_ram.write(addr.prg_ram_offset(), val);
            }
            return false;
        }
        if raw < CpuAddr::PRG_ROM_START {
            return false;
        }

        let is_odd = (raw & Mmc3Spec::EVEN_ODD_MASK) != 0;
        if raw <= Mmc3Spec::ADDR_BANK_END {
            if !is_odd {
                self.bank_select = val;
            } else {
                let target = (self.bank_select as usize) & Mmc3Spec::BANK_SELECT_REG_MASK;
                let normalized = match target {
                    Mmc3Spec::REG_R0 | Mmc3Spec::REG_R1 => val & Mmc3Spec::CHR_2K_MASK,
                    Mmc3Spec::REG_R6 | Mmc3Spec::REG_R7 => val & Mmc3Spec::PRG_BANK_MASK,
                    _ => val,
                };
                if let Some(slot) = self.regs.get_mut(target) {
                    *slot = normalized;
                }
            }
            true
        } else if raw <= Mmc3Spec::ADDR_MIRROR_END {
            if !is_odd {
                if !self.four_screen_locked {
                    self.mirror_horizontal = (val & Mmc3Spec::MIRROR_HORIZONTAL_BIT) != 0;
                }
            } else {
                self.prg_ram_enabled = (val & Mmc3Spec::PRG_RAM_ENABLE_BIT) != 0;
                self.prg_ram_write_protect = (val & Mmc3Spec::PRG_RAM_WP_BIT) != 0;
            }
            true
        } else if raw <= Mmc3Spec::ADDR_IRQ_LATCH_END {
            if !is_odd {
                self.irq_latch = val;
            } else {
                self.irq_counter = 0;
                self.irq_reload = true;
            }
            true
        } else if !is_odd {
            self.irq_enabled = false;
            self.irq_pending = false;
            true
        } else {
            self.irq_enabled = true;
            true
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

    fn notify_ppu_address(&mut self, addr: PpuAddr, ppu_dot: u64) {
        if addr.a12_high() {
            if !self.a12_high_state {
                let elapsed_ok = match self.last_a12_high_dot {
                    None => true,
                    Some(prev) => ppu_dot.saturating_sub(prev) >= Mmc3Spec::A12_LOW_FILTER_DOTS,
                };
                if elapsed_ok {
                    self.clock_irq_counter();
                }
            }
            self.a12_high_state = true;
            self.last_a12_high_dot = Some(ppu_dot);
        } else {
            self.a12_high_state = false;
        }
    }

    fn irq_pending(&self) -> bool {
        self.irq_pending
    }

    fn sram_slice(&self) -> &[u8] {
        self.prg_ram.as_slice()
    }

    fn load_sram(&mut self, data: &[u8]) {
        self.prg_ram.load_prefix(data);
    }

    fn save_state(&self, writer: &mut StateWriter) {
        writer.write_bool(self.mirror_horizontal);
        writer.write_bool(self.prg_ram_enabled);
        writer.write_bool(self.prg_ram_write_protect);
        writer.write_u8(self.bank_select);
        writer.write_bytes(&self.regs);
        writer.write_u8(self.irq_latch);
        writer.write_u8(self.irq_counter);
        writer.write_bool(self.irq_reload);
        writer.write_bool(self.irq_enabled);
        writer.write_bool(self.irq_pending);
        writer.write_bool(self.a12_high_state);
        writer.write_opt_u64(self.last_a12_high_dot);
        writer.write_bytes(self.prg_ram.as_slice());
        if let Some(ref ram) = self.chr_ram {
            writer.write_bool(true);
            writer.write_bytes(ram.as_slice());
        } else {
            writer.write_bool(false);
        }
    }

    fn load_state(&mut self, reader: &mut StateReader<'_>) -> FcResult<()> {
        let mirror_horizontal = reader.read_bool()?;
        let prg_ram_enabled = reader.read_bool()?;
        let prg_ram_write_protect = reader.read_bool()?;
        let bank_select = reader.read_u8()?;
        let regs_slice = reader.read_exact_slice(Mmc3Spec::REG_COUNT)?;
        let irq_latch = reader.read_u8()?;
        let irq_counter = reader.read_u8()?;
        let irq_reload = reader.read_bool()?;
        let irq_enabled = reader.read_bool()?;
        let irq_pending = reader.read_bool()?;
        let a12_high_state = reader.read_bool()?;
        let last_a12_high_dot = reader.read_opt_u64()?;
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
        let mut regs = [0u8; Mmc3Spec::REG_COUNT];
        for (dst, &src) in regs.iter_mut().zip(regs_slice.iter()) {
            *dst = src;
        }
        self.mirror_horizontal = mirror_horizontal;
        self.prg_ram_enabled = prg_ram_enabled;
        self.prg_ram_write_protect = prg_ram_write_protect;
        self.bank_select = bank_select;
        self.regs = regs;
        self.irq_latch = irq_latch;
        self.irq_counter = irq_counter;
        self.irq_reload = irq_reload;
        self.irq_enabled = irq_enabled;
        self.irq_pending = irq_pending;
        self.a12_high_state = a12_high_state;
        self.last_a12_high_dot = last_a12_high_dot;
        self.prg_ram.copy_from_exact(prg_ram_bytes)?;
        if let (Some(ram), Some(src)) = (self.chr_ram.as_mut(), chr_slice) {
            ram.copy_from_exact(src)?;
        }
        Ok(())
    }
}
