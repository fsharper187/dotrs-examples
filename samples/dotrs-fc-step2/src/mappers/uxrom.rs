use dotrs_fc_core::{CpuAddr, FixedRam, Mapper, MapperId, Mirroring, PpuAddr, RomBank, RomQuota};

use crate::step2_domain::Step2MapperId;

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
        let prg_16k_count = (prg_rom.len() / Step2MapperId::PRG_BANK_16K_BYTES).max(1);
        let (chr_rom_bank, chr_ram_bank) = if chr_rom.is_empty() {
            (None, Some(FixedRam::new(Step2MapperId::CHR_BANK_8K_BYTES)))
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
        let in_bank = (raw & Step2MapperId::PRG_16K_OFFSET_MASK) as usize;
        let bank = if raw <= Step2MapperId::PRG_WINDOW_16K_END {
            self.selected_bank
        } else {
            self.prg_16k_count.saturating_sub(1)
        };
        super::resolve_bank_offset(
            bank,
            self.prg_16k_count,
            Step2MapperId::PRG_BANK_16K_BYTES,
            in_bank,
        )
    }
}

impl Mapper for UxromMapper {
    fn mapper_id(&self) -> MapperId {
        MapperId::new(Step2MapperId::UXROM)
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
            let effective = if self.submapper == Step2MapperId::SUBMAPPER_BUS_CONFLICTS {
                let rom_val = self.prg_rom.read(self.prg_offset(addr));
                val & rom_val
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
}
