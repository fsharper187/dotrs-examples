use alloc::format;
use alloc::string::String;

use crate::core_machine::FamicomCore;
use crate::cpu::{AddrMode, decode_opcode};
use crate::domain::{CpuAddr, TraceEvent, TraceQuota};
use crate::memory::{format_hex_u8, push_hex_u8, push_hex_u16};

/// 非破壊 `peek` で生成された 1 命令分の逆アセンブル情報です。
pub struct DisasmLine {
    pub addr: CpuAddr,
    pub len: u8,
    pub bytes: [u8; TraceQuota::MAX_INSTRUCTION_BYTES],
    pub assembly: String,
    pub unofficial: bool,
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

fn format_operand(addr: CpuAddr, mode: AddrMode, b1: u8, b2: u8) -> String {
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
pub fn disassemble_at(core: &FamicomCore, addr: CpuAddr) -> DisasmLine {
    let opcode = core.peek_cpu(addr);
    let info = decode_opcode(opcode);
    let b1 = if info.bytes >= 2 {
        core.peek_cpu(addr.wrapping_add(1))
    } else {
        0
    };
    let b2 = if info.bytes >= 3 {
        core.peek_cpu(addr.wrapping_add(2))
    } else {
        0
    };
    let mut assembly = String::from(info.mnemonic.as_str());
    assembly.push_str(&format_operand(addr, info.mode, b1, b2));
    DisasmLine {
        addr,
        len: info.bytes,
        bytes: [opcode, b1, b2],
        assembly,
        unofficial: info.unofficial,
    }
}

/// `nestest` 互換 CPU トレース行に PPU `SL` / `DOT` を付記して整形します。
pub fn format_trace_line(core: &FamicomCore) -> String {
    let regs = core.cpu().registers();
    let dis = disassemble_at(core, regs.pc);
    let mut out = String::with_capacity(112);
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
        "A:{} X:{} Y:{} P:{} SP:{} SL:{} DOT:{} CYC:{}",
        format_hex_u8(regs.a),
        format_hex_u8(regs.x),
        format_hex_u8(regs.y),
        format_hex_u8(regs.p.raw()),
        format_hex_u8(regs.sp),
        core.ppu().scanline(),
        core.ppu().dot(),
        core.cpu().cycles().raw()
    ));
    out
}

/// `trace --events-only` 用のイベント行を整形します。
pub fn format_trace_event(ev: &TraceEvent) -> String {
    format!(
        "EVENT[step={},cyc={},sl={},dot={}]: {}",
        ev.step,
        ev.cpu_cycle,
        ev.scanline,
        ev.dot,
        ev.kind.as_str()
    )
}
