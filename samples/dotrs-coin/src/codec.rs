use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use core::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use dotrs::System::IO::SliceCursor;

use crate::domain::{CoinError, CoinResult};

const TAG_NONE: u8 = 0x00;
const TAG_SOME: u8 = 0x01;
const TAG_IPV4: u8 = 0x04;
const TAG_IPV6: u8 = 0x06;
const IPV4_BYTES: usize = 4;
const IPV6_BYTES: usize = 16;

/// リトルエンディアン決定論的バイナリライターです。
pub struct BinaryWriter {
    buf: Vec<u8>,
}

impl BinaryWriter {
    pub fn new() -> Self {
        Self { buf: Vec::new() }
    }

    pub fn with_capacity(cap: usize) -> Self {
        Self {
            buf: Vec::with_capacity(cap),
        }
    }

    pub fn as_slice(&self) -> &[u8] {
        &self.buf
    }

    pub fn into_vec(self) -> Vec<u8> {
        self.buf
    }

    pub fn write_u8(&mut self, value: u8) {
        self.buf.push(value);
    }

    pub fn write_u16(&mut self, value: u16) {
        self.buf.extend_from_slice(&value.to_le_bytes());
    }

    pub fn write_u32(&mut self, value: u32) {
        self.buf.extend_from_slice(&value.to_le_bytes());
    }

    pub fn write_u64(&mut self, value: u64) {
        self.buf.extend_from_slice(&value.to_le_bytes());
    }

    pub fn write_u128(&mut self, value: u128) {
        self.buf.extend_from_slice(&value.to_le_bytes());
    }

    pub fn write_raw(&mut self, bytes: &[u8]) {
        self.buf.extend_from_slice(bytes);
    }

    pub fn write_len_prefixed_bytes(&mut self, bytes: &[u8], max_len: usize) -> CoinResult<()> {
        if bytes.len() > max_len {
            return Err(CoinError::QuotaExceeded(
                "可変長バイト列が上限サイズを超えています",
            ));
        }
        let len_u32 = u32::try_from(bytes.len())
            .map_err(|_| CoinError::QuotaExceeded("可変長バイト列長が u32 上限を超えています"))?;
        self.write_u32(len_u32);
        self.buf.extend_from_slice(bytes);
        Ok(())
    }

    pub fn write_str(&mut self, text: &str, max_len: usize) -> CoinResult<()> {
        self.write_len_prefixed_bytes(text.as_bytes(), max_len)
    }

    pub fn write_count(&mut self, count: usize, max_count: usize) -> CoinResult<()> {
        if count > max_count {
            return Err(CoinError::QuotaExceeded("配列要素数が上限を超えています"));
        }
        let count_u32 = u32::try_from(count)
            .map_err(|_| CoinError::QuotaExceeded("配列要素数が u32 上限を超えています"))?;
        self.write_u32(count_u32);
        Ok(())
    }

    pub fn write_socket_addr(&mut self, addr: &SocketAddr) {
        match addr.ip() {
            IpAddr::V4(v4) => {
                self.write_u8(TAG_IPV4);
                self.write_raw(&v4.octets());
            }
            IpAddr::V6(v6) => {
                self.write_u8(TAG_IPV6);
                self.write_raw(&v6.octets());
            }
        }
        self.write_u16(addr.port());
    }

    pub fn write_opt_socket_addr(&mut self, addr: Option<&SocketAddr>) {
        match addr {
            None => self.write_u8(TAG_NONE),
            Some(a) => {
                self.write_u8(TAG_SOME);
                self.write_socket_addr(a);
            }
        }
    }
}

/// 確保前クォータ検査・境界安全読み取りを行うバイナリリーダーです。
pub struct BinaryReader<'a> {
    cursor: SliceCursor<'a>,
}

impl<'a> BinaryReader<'a> {
    pub const fn new(bytes: &'a [u8]) -> Self {
        Self {
            cursor: SliceCursor::new(bytes),
        }
    }

    pub const fn position(&self) -> usize {
        self.cursor.position()
    }

    pub const fn remaining(&self) -> usize {
        self.cursor.remaining()
    }

    pub fn read_u8(&mut self) -> CoinResult<u8> {
        self.cursor
            .read_u8()
            .map_err(|_| CoinError::InvalidEncoding(String::from("u8 読み取りで終端到達")))
    }

    pub fn read_u16(&mut self) -> CoinResult<u16> {
        self.cursor
            .read_u16_le()
            .map_err(|_| CoinError::InvalidEncoding(String::from("u16 読み取りで終端到達")))
    }

    pub fn read_u32(&mut self) -> CoinResult<u32> {
        self.cursor
            .read_u32_le()
            .map_err(|_| CoinError::InvalidEncoding(String::from("u32 読み取りで終端到達")))
    }

    pub fn read_u64(&mut self) -> CoinResult<u64> {
        self.cursor
            .read_u64_le()
            .map_err(|_| CoinError::InvalidEncoding(String::from("u64 読み取りで終端到達")))
    }

    pub fn read_u128(&mut self) -> CoinResult<u128> {
        self.cursor
            .read_u128_le()
            .map_err(|_| CoinError::InvalidEncoding(String::from("u128 読み取りで終端到達")))
    }

    pub fn read_exact_slice(&mut self, len: usize) -> CoinResult<&'a [u8]> {
        self.cursor.read_exact_slice(len).map_err(|_| {
            CoinError::InvalidEncoding(format!("固定長 {len} バイト読み取りで終端到達"))
        })
    }

    pub fn read_fixed<const N: usize>(&mut self) -> CoinResult<[u8; N]> {
        let slice = self.read_exact_slice(N)?;
        <[u8; N]>::try_from(slice).map_err(|_| {
            CoinError::InvalidEncoding(format!("固定長配列 [{N}] への変換に失敗しました"))
        })
    }

    pub fn read_len_prefixed_slice(&mut self, max_len: usize) -> CoinResult<&'a [u8]> {
        let raw_len = self.read_u32()?;
        let len = usize::try_from(raw_len)
            .map_err(|_| CoinError::QuotaExceeded("長さフィールドが usize 上限を超えています"))?;
        if len > max_len {
            return Err(CoinError::QuotaExceeded(
                "復号対象バイト列がクォータ上限を超えています",
            ));
        }
        if len > self.remaining() {
            return Err(CoinError::InvalidEncoding(format!(
                "宣言長 {len} が残りバイト数 {} を超えています",
                self.remaining()
            )));
        }
        self.read_exact_slice(len)
    }

    pub fn read_len_prefixed_vec(&mut self, max_len: usize) -> CoinResult<Vec<u8>> {
        let slice = self.read_len_prefixed_slice(max_len)?;
        let mut out = Vec::with_capacity(slice.len());
        out.extend_from_slice(slice);
        Ok(out)
    }

    pub fn read_str(&mut self, max_len: usize) -> CoinResult<String> {
        let bytes = self.read_len_prefixed_slice(max_len)?;
        let text = core::str::from_utf8(bytes)
            .map_err(|_| CoinError::InvalidEncoding(String::from("不正な UTF-8 文字列です")))?;
        Ok(String::from(text))
    }

    pub fn read_count(&mut self, max_count: usize) -> CoinResult<usize> {
        let raw = self.read_u32()?;
        let count = usize::try_from(raw)
            .map_err(|_| CoinError::QuotaExceeded("配列要素数が usize 上限を超えています"))?;
        if count > max_count {
            return Err(CoinError::QuotaExceeded(
                "復号対象配列の要素数がクォータ上限を超えています",
            ));
        }
        Ok(count)
    }

    pub fn read_socket_addr(&mut self) -> CoinResult<SocketAddr> {
        let tag = self.read_u8()?;
        let ip = match tag {
            TAG_IPV4 => {
                let octets = self.read_fixed::<IPV4_BYTES>()?;
                IpAddr::V4(Ipv4Addr::from(octets))
            }
            TAG_IPV6 => {
                let octets = self.read_fixed::<IPV6_BYTES>()?;
                IpAddr::V6(Ipv6Addr::from(octets))
            }
            _ => {
                return Err(CoinError::InvalidEncoding(format!(
                    "未知の IP アドレス種別タグです: {tag}"
                )));
            }
        };
        let port = self.read_u16()?;
        Ok(SocketAddr::new(ip, port))
    }

    pub fn read_opt_socket_addr(&mut self) -> CoinResult<Option<SocketAddr>> {
        match self.read_u8()? {
            TAG_NONE => Ok(None),
            TAG_SOME => Ok(Some(self.read_socket_addr()?)),
            other => Err(CoinError::InvalidEncoding(format!(
                "不正な Option<SocketAddr> タグです: {other}"
            ))),
        }
    }

    pub fn ensure_finished(&self) -> CoinResult<()> {
        if self.cursor.is_empty() {
            Ok(())
        } else {
            Err(CoinError::InvalidEncoding(format!(
                "復号後に {} バイトの余剰データが残っています",
                self.remaining()
            )))
        }
    }
}
