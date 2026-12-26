use alloc::vec::Vec;
use dotrs::System::IO::Hashing::Crc32;

use crate::apu::apu_domain::ApuTiming;
use crate::domain::FcResult;
use crate::memory::{StateReader, StateWriter};

const PULSE_TABLE_MAX: usize = 30;
const TND_TABLE_MAX: usize = 202;
const MIX_SCALE: u64 = 65_536;
const PULSE_NUM_SCALED: u64 = 9_552;
const PULSE_DEN_BASE: u64 = 812_800;
const TND_NUM_SCALED: u64 = 16_367;
const TND_DEN_BASE: u64 = 2_432_900;
const MIX_DEN_STEP: u64 = 10_000;
const DC_BLOCK_COEF_NUM: i64 = 255;
const DC_BLOCK_COEF_DEN: i64 = 256;

const fn pulse_dac_value(sum: usize) -> u32 {
    if sum == 0 {
        return 0;
    }
    let clamped = if sum > PULSE_TABLE_MAX {
        PULSE_TABLE_MAX
    } else {
        sum
    };
    let n = clamped as u64;
    ((PULSE_NUM_SCALED * MIX_SCALE * n) / (PULSE_DEN_BASE + MIX_DEN_STEP * n)) as u32
}

const fn tnd_dac_value(weighted_sum: usize) -> u32 {
    if weighted_sum == 0 {
        return 0;
    }
    let clamped = if weighted_sum > TND_TABLE_MAX {
        TND_TABLE_MAX
    } else {
        weighted_sum
    };
    let k = clamped as u64;
    ((TND_NUM_SCALED * MIX_SCALE * k) / (TND_DEN_BASE + MIX_DEN_STEP * k)) as u32
}

/// 浮動小数点非依存の非線形整数ミキサ（出力 `0..=65536`）です。
pub fn mix_channels_integer(pulse1: u8, pulse2: u8, tri: u8, noise: u8, dmc: u8) -> u32 {
    let p_sum = (pulse1 as usize).saturating_add(pulse2 as usize);
    let tnd_idx = (tri as usize)
        .saturating_mul(3)
        .saturating_add((noise as usize).saturating_mul(2))
        .saturating_add(dmc as usize);
    pulse_dac_value(p_sum).saturating_add(tnd_dac_value(tnd_idx))
}

/// ブレゼンハム位相累算区間平均ダウンサンプラ＋1 次整数 DC ブロッカです。
#[derive(Clone, Copy, Debug)]
pub struct IntegerDownsampler {
    phase: u64,
    acc_sum: u64,
    acc_count: u64,
    prev_x: i64,
    prev_y: i64,
}

impl IntegerDownsampler {
    pub const fn new() -> Self {
        Self {
            phase: 0,
            acc_sum: 0,
            acc_count: 0,
            prev_x: 0,
            prev_y: 0,
        }
    }

    pub fn reset(&mut self) {
        self.phase = 0;
        self.acc_sum = 0;
        self.acc_count = 0;
        self.prev_x = 0;
        self.prev_y = 0;
    }

    pub fn push_cpu_sample(&mut self, mixed_u32: u32) -> Option<i16> {
        self.acc_sum = self.acc_sum.saturating_add(mixed_u32 as u64);
        self.acc_count = self.acc_count.saturating_add(1);
        self.phase = self.phase.saturating_add(ApuTiming::SAMPLE_RATE_HZ as u64);
        if self.phase < ApuTiming::CPU_HZ {
            return None;
        }
        self.phase = self.phase.saturating_sub(ApuTiming::CPU_HZ);
        let x = self.acc_sum.checked_div(self.acc_count).unwrap_or(0) as i64;
        self.acc_sum = 0;
        self.acc_count = 0;

        let filtered = x
            .saturating_sub(self.prev_x)
            .saturating_add(self.prev_y.saturating_mul(DC_BLOCK_COEF_NUM) / DC_BLOCK_COEF_DEN);
        self.prev_x = x;
        self.prev_y = filtered;
        let clamped = filtered.clamp(i16::MIN as i64, i16::MAX as i64) as i16;
        Some(clamped)
    }

    pub fn save_state(&self, writer: &mut StateWriter) {
        writer.write_u64_le(self.phase);
        writer.write_u64_le(self.acc_sum);
        writer.write_u64_le(self.acc_count);
        writer.write_i64_le(self.prev_x);
        writer.write_i64_le(self.prev_y);
    }

    pub fn load_state(&mut self, reader: &mut StateReader<'_>) -> FcResult<()> {
        self.phase = reader.read_u64_le()?;
        self.acc_sum = reader.read_u64_le()?;
        self.acc_count = reader.read_u64_le()?;
        self.prev_x = reader.read_i64_le()?;
        self.prev_y = reader.read_i64_le()?;
        Ok(())
    }
}

/// 16-bit Signed Mono PCM サンプル列の決定論 CRC-32 を算出します。
pub fn pcm_crc32(samples: &[i16]) -> u32 {
    let mut hasher = Crc32::new();
    for &s in samples {
        hasher.update(&s.to_le_bytes());
    }
    hasher.finalize()
}

/// 非圧縮 RIFF WAVE（44.1kHz / 16-bit / Mono）バイト列を生成します。
pub fn encode_riff_wav(samples: &[i16]) -> Vec<u8> {
    let data_bytes = samples.len().saturating_mul(2) as u32;
    let riff_size = ApuTiming::WAV_HEADER_EXTRA_BYTES.saturating_add(data_bytes);
    let mut out =
        Vec::with_capacity(ApuTiming::WAV_HEADER_TOTAL_BYTES.saturating_add(data_bytes as usize));
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&riff_size.to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&ApuTiming::WAV_FMT_CHUNK_SIZE.to_le_bytes());
    out.extend_from_slice(&ApuTiming::PCM_FORMAT_TAG.to_le_bytes());
    out.extend_from_slice(&ApuTiming::CHANNELS_MONO.to_le_bytes());
    out.extend_from_slice(&ApuTiming::SAMPLE_RATE_HZ.to_le_bytes());
    out.extend_from_slice(&ApuTiming::BYTE_RATE_BYTES_PER_SEC.to_le_bytes());
    out.extend_from_slice(&ApuTiming::BLOCK_ALIGN_BYTES.to_le_bytes());
    out.extend_from_slice(&ApuTiming::BITS_PER_SAMPLE.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_bytes.to_le_bytes());
    for &s in samples {
        out.extend_from_slice(&s.to_le_bytes());
    }
    out
}
