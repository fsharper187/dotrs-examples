#![no_std]
#![forbid(unsafe_code)]
#![allow(non_snake_case)]

extern crate alloc;

pub use apu::{
    Apu, ApuTiming, DmcChannel, EnvelopeUnit, IntegerDownsampler, NoiseChannel, PulseChannel,
    TriangleChannel, encode_riff_wav, mix_channels_integer, pcm_crc32,
};
pub use cart::{
    Asm6502, Cartridge, CnromMapper, InesHeader, InesRomBuilder, Mapper, Mmc1Mapper, Mmc3Mapper,
    Mmc3Spec, NromMapper, ParsedInesImage, UxromMapper, resolve_bank_offset,
};
pub use core_machine::FamicomCore;
pub use cpu::{AddrMode, Cpu, CpuBus, Mnemonic, OpcodeInfo, StepOutcome, decode_opcode};
pub use domain::{
    ByteConst, CpuAddr, CpuCycle, CpuRunState, CycleQuota, FcError, FcResult, FrameOutcome,
    InesFormatVariant, MapperId, Mirroring, PpuAddr, Registers, RomQuota, StackPointer,
    StateFormatSpec, StatusFlags, StopReason, TraceEvent, TraceEventKind, TraceQuota,
};
pub use joypad::{
    InputScript, InputSegment, JoypadBusSpec, JoypadButton, JoypadPair, JoypadPort, PadButtons,
};
pub use memory::{
    FixedRam, RomBank, StateReader, StateWriter, format_hex_bytes, format_hex_u8, format_hex_u16,
    format_hex_u32, parse_hex_u16_strict,
};
pub use ppu::{
    ActiveSprite, FrameBuffer, LoopyRegisters, NesSystemPalette, OamEntry, Ppu, PpuCtrl,
    PpuDotOutcome, PpuMask, PpuMemoryMap, PpuRegIndex, PpuRegs, PpuStatus, PpuTiming, RgbColor,
    ScreenGeometry, SpriteAttr, SpriteDotEvents, SpriteEngine, SpritePixel, SpriteSize,
    SpriteTimingSpec, Vram,
};
pub use selftest::{SelftestReport, run_core_selftests};
pub use trace::{DisasmLine, disassemble_at, format_trace_event, format_trace_line};

pub mod apu;
pub mod cart;
pub mod core_machine;
pub mod cpu;
pub mod domain;
pub mod joypad;
pub mod memory;
pub mod ppu;
pub mod selftest;
pub mod trace;
