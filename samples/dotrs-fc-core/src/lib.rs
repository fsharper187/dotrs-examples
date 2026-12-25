#![no_std]
#![forbid(unsafe_code)]
#![allow(non_snake_case)]

extern crate alloc;

pub use bus::{PeripheralBus, StubPeripherals, SystemBus};
pub use cartridge::{Cartridge, InesHeader, InesRomBuilder, Mapper, NromMapper, ParsedInesImage};
pub use cpu::{Cpu, StepOutcome};
pub use domain::{
    ByteConst, CpuAddr, CpuCycle, CpuRunState, FcError, FcResult, InesFormatVariant, MapperId,
    Mirroring, PpuAddr, Registers, RomQuota, StackPointer, StatusFlags, StopReason, TraceQuota,
};
pub use memory::{
    FixedRam, RomBank, format_hex_bytes, format_hex_u8, format_hex_u16, format_hex_u32,
    parse_hex_u16_strict,
};
pub use opcode::{AddrMode, Mnemonic, OpcodeInfo, decode_opcode};
pub use selftest::{SelftestReport, run_all_selftests};
pub use trace::{DisasmLine, disassemble_at, disassemble_count, format_trace_line};

pub mod bus;
pub mod cartridge;
pub mod cpu;
pub mod cpu_alu;
pub mod domain;
pub mod memory;
pub mod opcode;
pub mod selftest;
pub mod trace;
