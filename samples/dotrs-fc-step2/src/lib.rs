#![no_std]
#![forbid(unsafe_code)]
#![allow(non_snake_case)]

extern crate alloc;

pub use joypad::{InputScript, InputSegment, JoypadPair, JoypadPort};
pub use mappers::{
    Asm6502, CnromMapper, Mmc1Mapper, Step2RomBuilder, UxromMapper, create_step2_mapper,
    extract_submapper, resolve_bank_offset,
};
pub use sprite::{ActiveSprite, SpriteDotEvents, SpriteEngine, SpritePixel};
pub use step2_domain::{
    JoypadBusSpec, JoypadButton, JoypadButtons, OamDmaSpec, OamEntry, SpriteAttr, SpriteSize,
    SpriteTimingSpec, Step2Error, Step2Event, Step2MapperId, Step2Quota, Step2Result,
};
pub use step2_machine::{SharedStep2Mapper, Step2Machine, Step2Peripherals};
pub use step2_selftest::{Step2SelftestReport, run_all_step2_selftests};

pub mod joypad;
pub mod mappers;
pub mod sprite;
pub mod step2_domain;
pub mod step2_machine;
pub mod step2_selftest;
