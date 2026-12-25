use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use dotrs::System::IO::Hashing::Crc32;

use crate::domain::ByteConst;

const HEX_DIGITS: [char; 16] = [
    '0', '1', '2', '3', '4', '5', '6', '7', '8', '9', 'A', 'B', 'C', 'D', 'E', 'F',
];

/// 直接添字と範囲スライスを使わずに境界安全アクセスを提供する可変メモリ領域です。
#[derive(Clone, Debug)]
pub struct FixedRam {
    bytes: Vec<u8>,
}

impl FixedRam {
    pub fn new(size: usize) -> Self {
        Self {
            bytes: vec![0u8; size],
        }
    }

    pub fn len(&self) -> usize {
        self.bytes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }

    pub fn read(&self, offset: usize) -> u8 {
        self.bytes.get(offset).copied().unwrap_or(0)
    }

    pub fn write(&mut self, offset: usize, val: u8) {
        if let Some(slot) = self.bytes.get_mut(offset) {
            *slot = val;
        }
    }

    pub fn as_slice(&self) -> &[u8] {
        self.bytes.as_slice()
    }

    pub fn clear(&mut self) {
        for slot in &mut self.bytes {
            *slot = 0;
        }
    }

    pub fn load_prefix(&mut self, src: &[u8]) {
        for (dst, &val) in self.bytes.iter_mut().zip(src.iter()) {
            *dst = val;
        }
    }
}

/// 直接添字を使わずに境界安全アクセスと CRC-32 計算を提供する読み取り専用 ROM 領域です。
#[derive(Clone, Debug)]
pub struct RomBank {
    bytes: Vec<u8>,
}

impl RomBank {
    pub fn new(bytes: Vec<u8>) -> Self {
        Self { bytes }
    }

    pub fn from_slice(src: &[u8]) -> Self {
        Self {
            bytes: src.to_vec(),
        }
    }

    pub fn len(&self) -> usize {
        self.bytes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }

    pub fn as_slice(&self) -> &[u8] {
        self.bytes.as_slice()
    }

    pub fn read(&self, offset: usize) -> u8 {
        self.bytes.get(offset).copied().unwrap_or(0)
    }

    pub fn crc32(&self) -> u32 {
        Crc32::hash_to_u32(self.bytes.as_slice())
    }
}

pub fn nibble_to_hex_char(nibble: u8) -> char {
    let idx = (nibble & ByteConst::NIBBLE_MASK) as usize;
    HEX_DIGITS.get(idx).copied().unwrap_or('0')
}

pub fn push_hex_u8(out: &mut String, val: u8) {
    out.push(nibble_to_hex_char(val >> ByteConst::NIBBLE_SHIFT));
    out.push(nibble_to_hex_char(val));
}

pub fn push_hex_u16(out: &mut String, val: u16) {
    push_hex_u8(out, (val >> 8) as u8);
    push_hex_u8(out, val as u8);
}

pub fn push_hex_u32(out: &mut String, val: u32) {
    push_hex_u16(out, (val >> 16) as u16);
    push_hex_u16(out, val as u16);
}

pub fn format_hex_u8(val: u8) -> String {
    let mut out = String::with_capacity(2);
    push_hex_u8(&mut out, val);
    out
}

pub fn format_hex_u16(val: u16) -> String {
    let mut out = String::with_capacity(4);
    push_hex_u16(&mut out, val);
    out
}

pub fn format_hex_u32(val: u32) -> String {
    let mut out = String::with_capacity(8);
    push_hex_u32(&mut out, val);
    out
}

pub fn format_hex_bytes(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().saturating_mul(2));
    for &b in bytes {
        push_hex_u8(&mut out, b);
    }
    out
}

pub fn hex_char_value(ch: u8) -> Option<u8> {
    match ch {
        b'0'..=b'9' => Some(ch.wrapping_sub(b'0')),
        b'a'..=b'f' => Some(
            ch.wrapping_sub(b'a')
                .wrapping_add(ByteConst::HEX_BASE_UPPER),
        ),
        b'A'..=b'F' => Some(
            ch.wrapping_sub(b'A')
                .wrapping_add(ByteConst::HEX_BASE_UPPER),
        ),
        _ => None,
    }
}

/// 1〜4 桁の 16 進文字列（先頭 `0x` / `$` なし）を厳密に `u16` へ変換します。
pub fn parse_hex_u16_strict(raw: &str) -> Option<u16> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 4 {
        return None;
    }
    let mut acc: u16 = 0;
    for &b in trimmed.as_bytes() {
        let digit = hex_char_value(b)?;
        acc = acc
            .checked_mul(ByteConst::HEX_RADIX as u16)?
            .checked_add(digit as u16)?;
    }
    Some(acc)
}
