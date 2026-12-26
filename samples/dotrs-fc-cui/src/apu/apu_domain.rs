/// RP2A03 APU NTSC クロック・フレームカウンタ・サンプリング定数群です。
pub struct ApuTiming;

impl ApuTiming {
    pub const CPU_HZ: u64 = 1_789_773;
    pub const SAMPLE_RATE_HZ: u32 = 44_100;
    pub const BYTE_RATE_BYTES_PER_SEC: u32 = 88_200;
    pub const BLOCK_ALIGN_BYTES: u16 = 2;
    pub const BITS_PER_SAMPLE: u16 = 16;
    pub const CHANNELS_MONO: u16 = 1;
    pub const PCM_FORMAT_TAG: u16 = 1;
    pub const WAV_FMT_CHUNK_SIZE: u32 = 16;
    pub const WAV_HEADER_EXTRA_BYTES: u32 = 36;
    pub const WAV_HEADER_TOTAL_BYTES: usize = 44;

    pub const FRAME_STEP1_CPU: u64 = 7_457;
    pub const FRAME_STEP2_CPU: u64 = 14_913;
    pub const FRAME_STEP3_CPU: u64 = 22_371;
    pub const FRAME_STEP4_CPU: u64 = 29_829;
    pub const FRAME_STEP5_CPU: u64 = 37_281;

    pub const REG_PULSE1_START: u16 = 0x4000;
    pub const REG_PULSE1_END: u16 = 0x4003;
    pub const REG_PULSE2_START: u16 = 0x4004;
    pub const REG_PULSE2_END: u16 = 0x4007;
    pub const REG_TRIANGLE_START: u16 = 0x4008;
    pub const REG_TRIANGLE_END: u16 = 0x400B;
    pub const REG_NOISE_START: u16 = 0x400C;
    pub const REG_NOISE_END: u16 = 0x400F;
    pub const REG_DMC_START: u16 = 0x4010;
    pub const REG_DMC_END: u16 = 0x4013;
    pub const REG_STATUS: u16 = 0x4015;
    pub const REG_FRAME_COUNTER: u16 = 0x4017;

    pub const STATUS_PULSE1_BIT: u8 = 0x01;
    pub const STATUS_PULSE2_BIT: u8 = 0x02;
    pub const STATUS_TRIANGLE_BIT: u8 = 0x04;
    pub const STATUS_NOISE_BIT: u8 = 0x08;
    pub const STATUS_DMC_BIT: u8 = 0x10;
    pub const STATUS_FRAME_IRQ_BIT: u8 = 0x40;
    pub const STATUS_DMC_IRQ_BIT: u8 = 0x80;

    pub const FRAME_MODE_5STEP_BIT: u8 = 0x80;
    pub const FRAME_IRQ_INHIBIT_BIT: u8 = 0x40;

    pub const PULSE_MIN_PERIOD: u16 = 8;
    pub const TIMER_11BIT_MASK: u16 = 0x07FF;
    pub const TIMER_HIGH_KEEP_MASK: u16 = 0x0700;
    pub const TIMER_LOW_KEEP_MASK: u16 = 0x00FF;
    pub const TIMER_HIGH_3BIT_MASK: u16 = 0x0007;
    pub const TIMER_HIGH_SHIFT: u32 = 8;
    pub const TRIANGLE_CONTROL_BIT: u8 = 0x80;
    pub const TRIANGLE_LINEAR_MASK: u8 = 0x7F;
    pub const NOISE_DEFAULT_PERIOD: u16 = 4;
    pub const DMC_DEFAULT_RATE: u16 = 428;
    pub const TRIANGLE_ULTRASONIC_MIN_PERIOD: u16 = 2;
    pub const TRIANGLE_NEUTRAL_LEVEL: u8 = 7;
    pub const ENVELOPE_MAX_VOLUME: u8 = 15;
    pub const ENVELOPE_FLAG_LOOP: u8 = 0x20;
    pub const ENVELOPE_FLAG_CONST: u8 = 0x10;
    pub const ENVELOPE_PARAM_MASK: u8 = 0x0F;
    pub const LENGTH_TABLE_SHIFT: u32 = 3;
    pub const LENGTH_TABLE_MASK: u8 = 0x1F;
    pub const DUTY_SHIFT: u32 = 6;
    pub const DUTY_MASK: usize = 0x03;
    pub const PULSE_SEQ_LEN: usize = 8;
    pub const TRI_SEQ_LEN: usize = 32;
    pub const SWEEP_ENABLE_BIT: u8 = 0x80;
    pub const SWEEP_PERIOD_SHIFT: u32 = 4;
    pub const SWEEP_PERIOD_MASK: u8 = 0x07;
    pub const SWEEP_NEGATE_BIT: u8 = 0x08;
    pub const SWEEP_SHIFT_MASK: u8 = 0x07;
    pub const NOISE_MODE_BIT: u8 = 0x80;
    pub const NOISE_PERIOD_MASK: usize = 0x0F;
    pub const NOISE_LFSR_INIT: u16 = 1;
    pub const NOISE_TAP_SHORT_SHIFT: u32 = 6;
    pub const NOISE_TAP_LONG_SHIFT: u32 = 1;
    pub const NOISE_FEEDBACK_SHIFT: u32 = 14;
    pub const DMC_IRQ_ENABLE_BIT: u8 = 0x80;
    pub const DMC_LOOP_BIT: u8 = 0x40;
    pub const DMC_RATE_MASK: usize = 0x0F;
    pub const DMC_OUTPUT_MASK: u8 = 0x7F;
    pub const DMC_SAMPLE_BASE_ADDR: u16 = 0xC000;
    pub const DMC_ADDR_SHIFT: u32 = 6;
    pub const DMC_LEN_SHIFT: u32 = 4;
    pub const DMC_ADDR_WRAP_RESET: u16 = 0x8000;
    pub const DMC_BITS_PER_BYTE: u8 = 8;
    pub const DMC_STEP_DELTA: u8 = 2;
    pub const DMC_MAX_INC_LEVEL: u8 = 125;
    pub const DMC_MIN_DEC_LEVEL: u8 = 2;
    pub const MAX_BUFFERED_SAMPLES: usize = 44_100 * 600;
}

pub const LENGTH_TABLE: [u8; 32] = [
    10, 254, 20, 2, 40, 4, 80, 6, 160, 8, 60, 10, 14, 12, 26, 14, 12, 16, 24, 18, 48, 20, 96, 22,
    192, 24, 72, 26, 16, 28, 32, 30,
];

pub const PULSE_DUTY_TABLE: [[u8; 8]; 4] = [
    [0, 1, 0, 0, 0, 0, 0, 0],
    [0, 1, 1, 0, 0, 0, 0, 0],
    [0, 1, 1, 1, 1, 0, 0, 0],
    [1, 0, 0, 1, 1, 1, 1, 1],
];

pub const TRIANGLE_SEQ_TABLE: [u8; 32] = [
    15, 14, 13, 12, 11, 10, 9, 8, 7, 6, 5, 4, 3, 2, 1, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12,
    13, 14, 15,
];

pub const NOISE_PERIOD_TABLE: [u16; 16] = [
    4, 8, 16, 32, 64, 96, 128, 160, 202, 254, 380, 508, 762, 1016, 2034, 4068,
];

pub const DMC_RATE_TABLE: [u16; 16] = [
    428, 380, 340, 320, 286, 254, 226, 214, 190, 160, 142, 128, 106, 84, 72, 54,
];

pub fn lookup_length(reg_val: u8) -> u8 {
    let idx = ((reg_val >> ApuTiming::LENGTH_TABLE_SHIFT) & ApuTiming::LENGTH_TABLE_MASK) as usize;
    LENGTH_TABLE.get(idx).copied().unwrap_or(0)
}
