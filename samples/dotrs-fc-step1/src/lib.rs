#![no_std]
#![forbid(unsafe_code)]
#![allow(non_snake_case)]

extern crate alloc;

pub use frame::{FrameBuffer, format_chr_tile_dump, patch_ines_chr_tile};
pub use machine::{SharedMapper, Step1Machine, Step1Peripherals};
pub use ppu::Ppu;
pub use ppu_domain::{
    LoopyRegisters, NesSystemPalette, PpuCtrl, PpuEvent, PpuMask, PpuMemoryMap, PpuRegIndex,
    PpuStatus, PpuTiming, RgbColor, ScreenGeometry, Step1Error, Step1Quota, Step1Result,
};
pub use ppu_regs::PpuRegs;
pub use ppu_selftest::{PpuSelftestReport, run_all_ppu_selftests};
pub use vram::Vram;

pub mod frame;
pub mod machine;
pub mod ppu;
pub mod ppu_domain;
pub mod ppu_regs;
pub mod ppu_selftest;
pub mod vram;
