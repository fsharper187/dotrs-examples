pub use apu_domain::ApuTiming;
pub use channels::{DmcChannel, EnvelopeUnit, NoiseChannel, PulseChannel, TriangleChannel};
pub use wav::{IntegerDownsampler, encode_riff_wav, mix_channels_integer, pcm_crc32};

pub mod apu_domain;
pub mod channels;
pub mod wav;

use alloc::vec::Vec;

use crate::domain::{CpuAddr, FcResult};
use crate::memory::{StateReader, StateWriter};

/// 1 CPU サイクルの APU 進行で発生した通知です。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ApuCycleOutcome {
    pub frame_irq_edge: bool,
    pub dmc_irq_edge: bool,
}

/// Ricoh RP2A03 APU 5 チャンネル＋フレームカウンタ＋44.1kHz 整数ダウンサンプラです。
pub struct Apu {
    pub pulse1: PulseChannel,
    pub pulse2: PulseChannel,
    pub triangle: TriangleChannel,
    pub noise: NoiseChannel,
    pub dmc: DmcChannel,
    frame_mode_5step: bool,
    irq_inhibit: bool,
    frame_irq_pending: bool,
    frame_cycle: u64,
    cpu_cycle_parity: bool,
    downsampler: IntegerDownsampler,
    samples: Vec<i16>,
    record_samples: bool,
}

impl Apu {
    pub fn new() -> Self {
        Self {
            pulse1: PulseChannel::new(true),
            pulse2: PulseChannel::new(false),
            triangle: TriangleChannel::new(),
            noise: NoiseChannel::new(),
            dmc: DmcChannel::new(),
            frame_mode_5step: false,
            irq_inhibit: false,
            frame_irq_pending: false,
            frame_cycle: 0,
            cpu_cycle_parity: false,
            downsampler: IntegerDownsampler::new(),
            samples: Vec::new(),
            record_samples: true,
        }
    }

    pub fn reset(&mut self) {
        self.pulse1 = PulseChannel::new(true);
        self.pulse2 = PulseChannel::new(false);
        self.triangle = TriangleChannel::new();
        self.noise = NoiseChannel::new();
        self.dmc = DmcChannel::new();
        self.frame_mode_5step = false;
        self.irq_inhibit = false;
        self.frame_irq_pending = false;
        self.frame_cycle = 0;
        self.cpu_cycle_parity = false;
        self.downsampler.reset();
        self.samples.clear();
    }

    pub fn set_record_samples(&mut self, enabled: bool) {
        self.record_samples = enabled;
    }

    pub fn audio_samples(&self) -> &[i16] {
        self.samples.as_slice()
    }

    pub fn take_audio_samples(&mut self, out: &mut Vec<i16>) {
        out.append(&mut self.samples);
    }

    pub fn clear_audio_samples(&mut self) {
        self.samples.clear();
    }

    pub const fn irq_pending(&self) -> bool {
        self.frame_irq_pending || self.dmc.irq_pending
    }

    pub const fn frame_irq_pending(&self) -> bool {
        self.frame_irq_pending
    }

    pub const fn dmc_irq_pending(&self) -> bool {
        self.dmc.irq_pending
    }

    pub const fn needs_dmc_dma_addr(&self) -> Option<CpuAddr> {
        self.dmc.needs_dma_addr()
    }

    pub fn feed_dmc_dma_byte(&mut self, byte: u8) -> bool {
        self.dmc.feed_dma_byte(byte)
    }

    pub const fn peek_status(&self) -> u8 {
        let mut v = 0u8;
        if self.pulse1.length_active() {
            v |= ApuTiming::STATUS_PULSE1_BIT;
        }
        if self.pulse2.length_active() {
            v |= ApuTiming::STATUS_PULSE2_BIT;
        }
        if self.triangle.length_active() {
            v |= ApuTiming::STATUS_TRIANGLE_BIT;
        }
        if self.noise.length_active() {
            v |= ApuTiming::STATUS_NOISE_BIT;
        }
        if self.dmc.bytes_remaining() > 0 {
            v |= ApuTiming::STATUS_DMC_BIT;
        }
        if self.frame_irq_pending {
            v |= ApuTiming::STATUS_FRAME_IRQ_BIT;
        }
        if self.dmc.irq_pending {
            v |= ApuTiming::STATUS_DMC_IRQ_BIT;
        }
        v
    }

    /// `$4015` 読み取り：ステータスを返し、副作用として Frame IRQ のみクリアします。
    pub fn read_status(&mut self) -> u8 {
        let v = self.peek_status();
        self.frame_irq_pending = false;
        v
    }

    pub fn write_reg(&mut self, addr: CpuAddr, val: u8) {
        let raw = addr.raw();
        if (ApuTiming::REG_PULSE1_START..=ApuTiming::REG_PULSE1_END).contains(&raw) {
            self.pulse1
                .write_reg(raw.wrapping_sub(ApuTiming::REG_PULSE1_START), val);
        } else if (ApuTiming::REG_PULSE2_START..=ApuTiming::REG_PULSE2_END).contains(&raw) {
            self.pulse2
                .write_reg(raw.wrapping_sub(ApuTiming::REG_PULSE2_START), val);
        } else if (ApuTiming::REG_TRIANGLE_START..=ApuTiming::REG_TRIANGLE_END).contains(&raw) {
            self.triangle
                .write_reg(raw.wrapping_sub(ApuTiming::REG_TRIANGLE_START), val);
        } else if (ApuTiming::REG_NOISE_START..=ApuTiming::REG_NOISE_END).contains(&raw) {
            self.noise
                .write_reg(raw.wrapping_sub(ApuTiming::REG_NOISE_START), val);
        } else if (ApuTiming::REG_DMC_START..=ApuTiming::REG_DMC_END).contains(&raw) {
            self.dmc
                .write_reg(raw.wrapping_sub(ApuTiming::REG_DMC_START), val);
        } else if raw == ApuTiming::REG_STATUS {
            self.pulse1
                .set_enabled((val & ApuTiming::STATUS_PULSE1_BIT) != 0);
            self.pulse2
                .set_enabled((val & ApuTiming::STATUS_PULSE2_BIT) != 0);
            self.triangle
                .set_enabled((val & ApuTiming::STATUS_TRIANGLE_BIT) != 0);
            self.noise
                .set_enabled((val & ApuTiming::STATUS_NOISE_BIT) != 0);
            self.dmc.set_enabled((val & ApuTiming::STATUS_DMC_BIT) != 0);
        } else if raw == ApuTiming::REG_FRAME_COUNTER {
            self.frame_mode_5step = (val & ApuTiming::FRAME_MODE_5STEP_BIT) != 0;
            self.irq_inhibit = (val & ApuTiming::FRAME_IRQ_INHIBIT_BIT) != 0;
            if self.irq_inhibit {
                self.frame_irq_pending = false;
            }
            self.frame_cycle = 0;
            if self.frame_mode_5step {
                self.clock_quarter_frame();
                self.clock_half_frame();
            }
        }
    }

    fn clock_quarter_frame(&mut self) {
        self.pulse1.clock_quarter();
        self.pulse2.clock_quarter();
        self.triangle.clock_quarter();
        self.noise.clock_quarter();
    }

    fn clock_half_frame(&mut self) {
        self.pulse1.clock_half();
        self.pulse2.clock_half();
        self.triangle.clock_half();
        self.noise.clock_half();
    }

    /// 1 CPU サイクル分 APU 全体とフレームカウンタ・ダウンサンプラを進行させます。
    pub fn tick_cpu_cycle(&mut self) -> ApuCycleOutcome {
        let mut outcome = ApuCycleOutcome::default();

        self.triangle.clock_timer();
        if self.cpu_cycle_parity {
            self.pulse1.clock_timer();
            self.pulse2.clock_timer();
            self.noise.clock_timer();
        }
        self.cpu_cycle_parity = !self.cpu_cycle_parity;
        self.dmc.clock_timer();

        self.frame_cycle = self.frame_cycle.wrapping_add(1);
        if !self.frame_mode_5step {
            match self.frame_cycle {
                ApuTiming::FRAME_STEP1_CPU | ApuTiming::FRAME_STEP3_CPU => {
                    self.clock_quarter_frame();
                }
                ApuTiming::FRAME_STEP2_CPU => {
                    self.clock_quarter_frame();
                    self.clock_half_frame();
                }
                ApuTiming::FRAME_STEP4_CPU => {
                    self.clock_quarter_frame();
                    self.clock_half_frame();
                    if !self.irq_inhibit {
                        if !self.frame_irq_pending {
                            outcome.frame_irq_edge = true;
                        }
                        self.frame_irq_pending = true;
                    }
                    self.frame_cycle = 0;
                }
                _ => {}
            }
        } else {
            match self.frame_cycle {
                ApuTiming::FRAME_STEP1_CPU | ApuTiming::FRAME_STEP3_CPU => {
                    self.clock_quarter_frame();
                }
                ApuTiming::FRAME_STEP2_CPU => {
                    self.clock_quarter_frame();
                    self.clock_half_frame();
                }
                ApuTiming::FRAME_STEP5_CPU => {
                    self.clock_quarter_frame();
                    self.clock_half_frame();
                    self.frame_cycle = 0;
                }
                _ => {}
            }
        }

        let mixed = mix_channels_integer(
            self.pulse1.output(),
            self.pulse2.output(),
            self.triangle.output(),
            self.noise.output(),
            self.dmc.output(),
        );
        if let Some(sample) = self.downsampler.push_cpu_sample(mixed)
            && self.record_samples
            && self.samples.len() < ApuTiming::MAX_BUFFERED_SAMPLES
        {
            self.samples.push(sample);
        }

        outcome
    }

    pub fn save_state(&self, writer: &mut StateWriter) {
        self.pulse1.save_state(writer);
        self.pulse2.save_state(writer);
        self.triangle.save_state(writer);
        self.noise.save_state(writer);
        self.dmc.save_state(writer);
        writer.write_bool(self.frame_mode_5step);
        writer.write_bool(self.irq_inhibit);
        writer.write_bool(self.frame_irq_pending);
        writer.write_u64_le(self.frame_cycle);
        writer.write_bool(self.cpu_cycle_parity);
        self.downsampler.save_state(writer);
        writer.write_u32_le(self.samples.len() as u32);
        for &s in &self.samples {
            writer.write_i16_le(s);
        }
    }

    pub fn load_state(&mut self, reader: &mut StateReader<'_>) -> FcResult<()> {
        self.pulse1.load_state(reader)?;
        self.pulse2.load_state(reader)?;
        self.triangle.load_state(reader)?;
        self.noise.load_state(reader)?;
        self.dmc.load_state(reader)?;
        self.frame_mode_5step = reader.read_bool()?;
        self.irq_inhibit = reader.read_bool()?;
        self.frame_irq_pending = reader.read_bool()?;
        self.frame_cycle = reader.read_u64_le()?;
        self.cpu_cycle_parity = reader.read_bool()?;
        self.downsampler.load_state(reader)?;
        let sample_count = reader.read_u32_le()? as usize;
        if sample_count > ApuTiming::MAX_BUFFERED_SAMPLES {
            return Err(crate::domain::FcError::InvalidStateData);
        }
        let mut loaded = Vec::with_capacity(sample_count);
        for _ in 0..sample_count {
            loaded.push(reader.read_i16_le()?);
        }
        self.samples = loaded;
        Ok(())
    }
}

impl Default for Apu {
    fn default() -> Self {
        Self::new()
    }
}
