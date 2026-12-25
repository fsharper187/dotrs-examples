use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use crate::bus::{PeripheralBus, SystemBus};
use crate::cpu::Cpu;
use crate::domain::{CpuAddr, TraceQuota};
use crate::memory::{push_hex_u8, push_hex_u16};
use crate::opcode::{AddrMode, decode_opcode};

/// 非破壊 `peek` で生成された 1 命令分の逆アセンブル情報です。
pub struct DisasmLine {
    pub addr: CpuAddr,
    pub len: u8,
    pub bytes: [u8; TraceQuota::MAX_INSTRUCTION_BYTES],
    pub assembly: String,
    pub unofficial: bool,
}

impl DisasmLine {
    /// `disasm` サブコマンド用の整形行を返します。
    pub fn format_disasm(&self) -> String {
        let mut out = String::with_capacity(48);
        push_hex_u16(&mut out, self.addr.raw());
        out.push_str("  ");
        let bytes_col = format_raw_bytes(&self.bytes, self.len);
        out.push_str(&bytes_col);
        out.push(' ');
        if self.unofficial {
            out.push('*');
        } else {
            out.push(' ');
        }
        out.push_str(&self.assembly);
        out
    }
}

fn format_raw_bytes(bytes: &[u8; TraceQuota::MAX_INSTRUCTION_BYTES], len: u8) -> String {
    let mut out = String::with_capacity(TraceQuota::BYTES_COL_WIDTH);
    let count = (len as usize).min(TraceQuota::MAX_INSTRUCTION_BYTES);
    for i in 0..count {
        if i > 0 {
            out.push(' ');
        }
        let b = bytes.get(i).copied().unwrap_or(0);
        push_hex_u8(&mut out, b);
    }
    while out.len() < TraceQuota::BYTES_COL_WIDTH {
        out.push(' ');
    }
    out
}

fn format_operand<P: PeripheralBus>(
    bus: &SystemBus<P>,
    addr: CpuAddr,
    mode: AddrMode,
    b1: u8,
    b2: u8,
) -> String {
    match mode {
        AddrMode::Imp => String::new(),
        AddrMode::Acc => String::from(" A"),
        AddrMode::Imm => {
            let mut s = String::from(" #$");
            push_hex_u8(&mut s, b1);
            s
        }
        AddrMode::Zp => {
            let mut s = String::from(" $");
            push_hex_u8(&mut s, b1);
            s
        }
        AddrMode::ZpX => {
            let mut s = String::from(" $");
            push_hex_u8(&mut s, b1);
            s.push_str(",X");
            s
        }
        AddrMode::ZpY => {
            let mut s = String::from(" $");
            push_hex_u8(&mut s, b1);
            s.push_str(",Y");
            s
        }
        AddrMode::Rel => {
            let target = addr
                .wrapping_add(AddrMode::Rel.instruction_bytes() as u16)
                .wrapping_add_signed((b1 as i8) as i16);
            let mut s = String::from(" $");
            push_hex_u16(&mut s, target.raw());
            s
        }
        AddrMode::Abs => {
            let target = CpuAddr::from_le_bytes(b1, b2);
            let mut s = String::from(" $");
            push_hex_u16(&mut s, target.raw());
            s
        }
        AddrMode::AbsX => {
            let target = CpuAddr::from_le_bytes(b1, b2);
            let mut s = String::from(" $");
            push_hex_u16(&mut s, target.raw());
            s.push_str(",X");
            s
        }
        AddrMode::AbsY => {
            let target = CpuAddr::from_le_bytes(b1, b2);
            let mut s = String::from(" $");
            push_hex_u16(&mut s, target.raw());
            s.push_str(",Y");
            s
        }
        AddrMode::Ind => {
            let ptr = CpuAddr::from_le_bytes(b1, b2);
            let _ = bus.peek(ptr);
            let mut s = String::from(" ($");
            push_hex_u16(&mut s, ptr.raw());
            s.push(')');
            s
        }
        AddrMode::IndX => {
            let mut s = String::from(" ($");
            push_hex_u8(&mut s, b1);
            s.push_str(",X)");
            s
        }
        AddrMode::IndY => {
            let mut s = String::from(" ($");
            push_hex_u8(&mut s, b1);
            s.push_str("),Y");
            s
        }
    }
}

/// 指定番地から非破壊 `peek` のみを用いて 1 命令を逆アセンブルします。
pub fn disassemble_at<P: PeripheralBus>(bus: &SystemBus<P>, addr: CpuAddr) -> DisasmLine {
    let opcode = bus.peek(addr);
    let info = decode_opcode(opcode);
    let b1 = if info.bytes >= 2 {
        bus.peek(addr.wrapping_add(1))
    } else {
        0
    };
    let b2 = if info.bytes >= 3 {
        bus.peek(addr.wrapping_add(2))
    } else {
        0
    };
    let mut assembly = String::from(info.mnemonic.as_str());
    assembly.push_str(&format_operand(bus, addr, info.mode, b1, b2));
    DisasmLine {
        addr,
        len: info.bytes,
        bytes: [opcode, b1, b2],
        assembly,
        unofficial: info.unofficial,
    }
}

/// 指定番地から命令境界に沿って `count` 命令分を非破壊逆アセンブルします。
pub fn disassemble_count<P: PeripheralBus>(
    bus: &SystemBus<P>,
    start: CpuAddr,
    count: usize,
) -> Vec<DisasmLine> {
    let capped = count.min(TraceQuota::MAX_DISASM_COUNT);
    let mut lines = Vec::with_capacity(capped);
    let mut cur = start;
    for _ in 0..capped {
        let line = disassemble_at(bus, cur);
        let step = line.len as u16;
        lines.push(line);
        cur = cur.wrapping_add(step);
    }
    lines
}

/// 実行直前の CPU 状態とバス内容から `nestest` 互換 1 行トレース文字列を生成します。
pub fn format_trace_line<P: PeripheralBus>(cpu: &Cpu, bus: &SystemBus<P>) -> String {
    let regs = cpu.registers();
    let dis = disassemble_at(bus, regs.pc);
    let mut out = String::with_capacity(96);
    push_hex_u16(&mut out, regs.pc.raw());
    out.push_str("  ");
    out.push_str(&format_raw_bytes(&dis.bytes, dis.len));
    out.push(' ');

    let mut asm_col = String::with_capacity(TraceQuota::DISASM_COL_WIDTH);
    if dis.unofficial {
        asm_col.push('*');
    } else {
        asm_col.push(' ');
    }
    asm_col.push_str(&dis.assembly);
    while asm_col.len() < TraceQuota::DISASM_COL_WIDTH {
        asm_col.push(' ');
    }
    out.push_str(&asm_col);

    out.push_str(&format!(
        "A:{} X:{} Y:{} P:{} SP:{} CYC:{}",
        crate::memory::format_hex_u8(regs.a),
        crate::memory::format_hex_u8(regs.x),
        crate::memory::format_hex_u8(regs.y),
        crate::memory::format_hex_u8(regs.p.raw()),
        crate::memory::format_hex_u8(regs.sp),
        cpu.cycles().raw()
    ));
    out
}
