use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use dotrs::System::IO::Hashing::Crc32;
use dotrs::System::IO::SliceCursor;

use crate::domain::{ByteConst, FcError, FcResult, StateFormatSpec};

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

    pub fn copy_from_exact(&mut self, src: &[u8]) -> FcResult<()> {
        if src.len() != self.bytes.len() {
            return Err(FcError::InvalidStateData);
        }
        for (dst, &val) in self.bytes.iter_mut().zip(src.iter()) {
            *dst = val;
        }
        Ok(())
    }

    pub fn crc32(&self) -> u32 {
        Crc32::hash_to_u32(self.bytes.as_slice())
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

/// クイックステート直列化用の決定論バイナリライターです。
pub struct StateWriter {
    bytes: Vec<u8>,
}

impl StateWriter {
    pub fn with_capacity(cap: usize) -> Self {
        Self {
            bytes: Vec::with_capacity(cap),
        }
    }

    pub fn write_u8(&mut self, val: u8) {
        self.bytes.push(val);
    }

    pub fn write_bool(&mut self, val: bool) {
        self.bytes.push(if val { 1 } else { 0 });
    }

    pub fn write_u16_le(&mut self, val: u16) {
        self.bytes.extend_from_slice(&val.to_le_bytes());
    }

    pub fn write_u32_le(&mut self, val: u32) {
        self.bytes.extend_from_slice(&val.to_le_bytes());
    }

    pub fn write_u64_le(&mut self, val: u64) {
        self.bytes.extend_from_slice(&val.to_le_bytes());
    }

    pub fn write_i16_le(&mut self, val: i16) {
        self.bytes.extend_from_slice(&val.to_le_bytes());
    }

    pub fn write_i64_le(&mut self, val: i64) {
        self.bytes.extend_from_slice(&val.to_le_bytes());
    }

    pub fn write_opt_u64(&mut self, val: Option<u64>) {
        match val {
            Some(v) => {
                self.write_bool(true);
                self.write_u64_le(v);
            }
            None => self.write_bool(false),
        }
    }

    pub fn write_opt_u16(&mut self, val: Option<u16>) {
        match val {
            Some(v) => {
                self.write_bool(true);
                self.write_u16_le(v);
            }
            None => self.write_bool(false),
        }
    }

    pub fn write_bytes(&mut self, data: &[u8]) {
        self.bytes.extend_from_slice(data);
    }

    /// 末尾に全体 CRC-32（4B LE）を付与して完了します。
    pub fn finish_with_crc32(mut self) -> Vec<u8> {
        let crc = Crc32::hash_le_bytes(self.bytes.as_slice());
        self.bytes.extend_from_slice(&crc);
        self.bytes
    }
}

/// 末尾 CRC-32 検証済みの決定論バイナリリーダー（`SliceCursor` ベース）です。
pub struct StateReader<'a> {
    cursor: SliceCursor<'a>,
}

impl<'a> StateReader<'a> {
    /// スナップショット全体のサイズと末尾 CRC-32 を検証してからリーダーを開きます。
    pub fn open_verified(snapshot: &'a [u8]) -> FcResult<Self> {
        if snapshot.len() < StateFormatSpec::MIN_TOTAL_BYTES
            || snapshot.len() > StateFormatSpec::MAX_TOTAL_BYTES
        {
            return Err(FcError::InvalidStateData);
        }
        let body_len = snapshot
            .len()
            .checked_sub(StateFormatSpec::CRC_TAIL_BYTES)
            .ok_or(FcError::InvalidStateData)?;
        let body = snapshot.get(..body_len).ok_or(FcError::InvalidStateData)?;
        let tail = snapshot.get(body_len..).ok_or(FcError::InvalidStateData)?;
        let mut tail_cur = SliceCursor::new(tail);
        let expected_crc = tail_cur
            .read_u32_le()
            .map_err(|_| FcError::InvalidStateData)?;
        let actual_crc = Crc32::hash_to_u32(body);
        if actual_crc != expected_crc {
            return Err(FcError::InvalidStateData);
        }
        Ok(Self {
            cursor: SliceCursor::new(body),
        })
    }

    pub fn read_u8(&mut self) -> FcResult<u8> {
        self.cursor.read_u8().map_err(|_| FcError::InvalidStateData)
    }

    pub fn read_bool(&mut self) -> FcResult<bool> {
        match self.read_u8()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(FcError::InvalidStateData),
        }
    }

    pub fn read_u16_le(&mut self) -> FcResult<u16> {
        self.cursor
            .read_u16_le()
            .map_err(|_| FcError::InvalidStateData)
    }

    pub fn read_u32_le(&mut self) -> FcResult<u32> {
        self.cursor
            .read_u32_le()
            .map_err(|_| FcError::InvalidStateData)
    }

    pub fn read_u64_le(&mut self) -> FcResult<u64> {
        self.cursor
            .read_u64_le()
            .map_err(|_| FcError::InvalidStateData)
    }

    pub fn read_i16_le(&mut self) -> FcResult<i16> {
        self.cursor
            .read_i16_le()
            .map_err(|_| FcError::InvalidStateData)
    }

    pub fn read_i64_le(&mut self) -> FcResult<i64> {
        self.cursor
            .read_i64_le()
            .map_err(|_| FcError::InvalidStateData)
    }

    pub fn read_opt_u64(&mut self) -> FcResult<Option<u64>> {
        if self.read_bool()? {
            Ok(Some(self.read_u64_le()?))
        } else {
            Ok(None)
        }
    }

    pub fn read_opt_u16(&mut self) -> FcResult<Option<u16>> {
        if self.read_bool()? {
            Ok(Some(self.read_u16_le()?))
        } else {
            Ok(None)
        }
    }

    pub fn read_exact_slice(&mut self, len: usize) -> FcResult<&'a [u8]> {
        self.cursor
            .read_exact_slice(len)
            .map_err(|_| FcError::InvalidStateData)
    }

    pub fn ensure_eof(&self) -> FcResult<()> {
        if self.cursor.remaining() == 0 {
            Ok(())
        } else {
            Err(FcError::InvalidStateData)
        }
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
