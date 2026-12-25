use core::fmt;

/// ファミコンエミュレータコアの共通結果型です。
pub type FcResult<T> = Result<T, FcError>;

/// 64KB CPU アドレス空間上の番地を表す値オブジェクトです。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CpuAddr(u16);

impl CpuAddr {
    pub const WRAM_START: u16 = 0x0000;
    pub const WRAM_END: u16 = 0x1FFF;
    pub const WRAM_MIRROR_MASK: u16 = 0x07FF;
    pub const WRAM_BYTES: usize = 2_048;
    pub const STACK_BASE: u16 = 0x0100;
    pub const PPU_REG_START: u16 = 0x2000;
    pub const PPU_REG_END: u16 = 0x3FFF;
    pub const PPU_REG_MASK: u16 = 0x0007;
    pub const PPU_REG_COUNT: usize = 8;
    pub const APU_IO_START: u16 = 0x4000;
    pub const APU_IO_END: u16 = 0x4017;
    pub const OAM_DMA_REG: u16 = 0x4014;
    pub const APU_TEST_END: u16 = 0x401F;
    pub const APU_IO_BYTES: usize = 32;
    pub const CART_EXP_START: u16 = 0x4020;
    pub const PRG_RAM_START: u16 = 0x6000;
    pub const PRG_RAM_END: u16 = 0x7FFF;
    pub const PRG_ROM_START: u16 = 0x8000;
    pub const PRG_ROM_UPPER_START: u16 = 0xC000;
    pub const PRG_ROM_END: u16 = 0xFFFF;
    pub const NROM_128_MIRROR_MASK: u16 = 0x3FFF;
    pub const NMI_VECTOR: Self = Self(0xFFFA);
    pub const RESET_VECTOR: Self = Self(0xFFFC);
    pub const IRQ_VECTOR: Self = Self(0xFFFE);
    pub const PAGE_MASK: u16 = 0xFF00;
    pub const OFFSET_MASK: u16 = 0x00FF;
    pub const BYTE_SHIFT: u32 = 8;
    pub const HEX_DIGITS_MAX: usize = 4;
    pub const ZERO: Self = Self(0x0000);

    pub const fn new(raw: u16) -> Self {
        Self(raw)
    }

    pub const fn raw(self) -> u16 {
        self.0
    }

    pub const fn from_le_bytes(lo: u8, hi: u8) -> Self {
        Self((lo as u16) | ((hi as u16) << Self::BYTE_SHIFT))
    }

    pub const fn low_byte(self) -> u8 {
        (self.0 & Self::OFFSET_MASK) as u8
    }

    pub const fn high_byte(self) -> u8 {
        (self.0 >> Self::BYTE_SHIFT) as u8
    }

    pub const fn zero_page(offset: u8) -> Self {
        Self(offset as u16)
    }

    pub const fn stack(sp: u8) -> Self {
        Self(Self::STACK_BASE | (sp as u16))
    }

    pub const fn wrapping_add(self, delta: u16) -> Self {
        Self(self.0.wrapping_add(delta))
    }

    pub const fn wrapping_add_signed(self, delta: i16) -> Self {
        Self(self.0.wrapping_add_signed(delta))
    }

    pub const fn page_crossed(self, other: Self) -> bool {
        (self.0 & Self::PAGE_MASK) != (other.0 & Self::PAGE_MASK)
    }

    /// NMOS 6502 の間接 JMP における同一ページ内折り返し次番地を返します。
    pub const fn same_page_next(self) -> Self {
        Self((self.0 & Self::PAGE_MASK) | (self.0.wrapping_add(1) & Self::OFFSET_MASK))
    }

    pub const fn wram_offset(self) -> usize {
        (self.0 & Self::WRAM_MIRROR_MASK) as usize
    }

    pub const fn ppu_reg_index(self) -> u8 {
        (self.0.wrapping_sub(Self::PPU_REG_START) & Self::PPU_REG_MASK) as u8
    }

    pub const fn apu_io_offset(self) -> usize {
        self.0.wrapping_sub(Self::APU_IO_START) as usize
    }

    pub const fn prg_ram_offset(self) -> usize {
        self.0.wrapping_sub(Self::PRG_RAM_START) as usize
    }

    pub const fn prg_rom_offset(self, is_nrom_128: bool) -> usize {
        let rel = self.0.wrapping_sub(Self::PRG_ROM_START);
        if is_nrom_128 {
            (rel & Self::NROM_128_MIRROR_MASK) as usize
        } else {
            rel as usize
        }
    }

    pub const fn with_high_byte(self, hi: u8) -> Self {
        Self(((hi as u16) << Self::BYTE_SHIFT) | (self.0 & Self::OFFSET_MASK))
    }
}

/// 16KB PPU アドレス空間上の番地を表す値オブジェクトです。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PpuAddr(u16);

impl PpuAddr {
    pub const PATTERN_START: u16 = 0x0000;
    pub const PATTERN_END: u16 = 0x1FFF;
    pub const VRAM_MASK: u16 = 0x3FFF;
    pub const ZERO: Self = Self(0x0000);

    pub const fn new(raw: u16) -> Self {
        Self(raw)
    }

    pub const fn raw(self) -> u16 {
        self.0
    }

    pub const fn masked(self) -> u16 {
        self.0 & Self::VRAM_MASK
    }
}

/// 累積 CPU サイクル数を表す値オブジェクトです。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CpuCycle(u64);

impl CpuCycle {
    pub const ZERO: Self = Self(0);
    pub const RESET_CYCLES: u64 = 7;
    pub const INTERRUPT_CYCLES: u64 = 7;
    pub const JAM_CYCLES: u64 = 2;
    pub const BRANCH_TAKEN_PENALTY: u64 = 1;
    pub const PAGE_CROSS_PENALTY: u64 = 1;
    pub const OAM_DMA_BASE_CYCLES: u64 = 513;
    pub const OAM_DMA_ODD_PENALTY: u64 = 1;
    pub const OAM_DMA_BYTES: usize = 256;
    pub const DMA_CHUNK_MAX: u64 = 255;

    pub const fn new(raw: u64) -> Self {
        Self(raw)
    }

    pub const fn raw(self) -> u64 {
        self.0
    }

    pub const fn is_odd(self) -> bool {
        (self.0 & 1) != 0
    }

    pub const fn saturating_add(self, delta: u64) -> Self {
        Self(self.0.saturating_add(delta))
    }
}

/// 6502 スタックポインタ関連定数です。
pub struct StackPointer;

impl StackPointer {
    pub const POWER_ON: u8 = 0xFD;
    pub const SOFT_RESET_DECREMENT: u8 = 3;
}

/// 6502 / RP2A03 プロセッサステータスレジスタ（P）の値オブジェクトです。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct StatusFlags(u8);

impl StatusFlags {
    pub const CARRY: u8 = 0x01;
    pub const ZERO: u8 = 0x02;
    pub const INTERRUPT_DISABLE: u8 = 0x04;
    pub const DECIMAL: u8 = 0x08;
    pub const BREAK: u8 = 0x10;
    pub const UNUSED: u8 = 0x20;
    pub const OVERFLOW: u8 = 0x40;
    pub const NEGATIVE: u8 = 0x80;
    pub const BREAK_AND_UNUSED: u8 = Self::BREAK | Self::UNUSED;
    pub const POWER_ON_DEFAULT: Self = Self(Self::INTERRUPT_DISABLE | Self::UNUSED);

    pub const fn new(raw: u8) -> Self {
        Self(raw)
    }

    pub const fn raw(self) -> u8 {
        self.0
    }

    /// スタックから PLP / RTI で復元するときの正規化規則（U=1, B=0）を適用します。
    pub const fn from_pulled(pulled: u8) -> Self {
        Self((pulled & !Self::BREAK) | Self::UNUSED)
    }

    /// PHP / BRK によるスタックプッシュ表現（U=1, B=1）を返します。
    pub const fn pushed_with_break(self) -> u8 {
        self.0 | Self::BREAK_AND_UNUSED
    }

    /// NMI / IRQ によるスタックプッシュ表現（U=1, B=0）を返します。
    pub const fn pushed_without_break(self) -> u8 {
        (self.0 & !Self::BREAK) | Self::UNUSED
    }

    pub const fn carry(self) -> bool {
        (self.0 & Self::CARRY) != 0
    }

    pub const fn zero(self) -> bool {
        (self.0 & Self::ZERO) != 0
    }

    pub const fn interrupt_disable(self) -> bool {
        (self.0 & Self::INTERRUPT_DISABLE) != 0
    }

    pub const fn decimal(self) -> bool {
        (self.0 & Self::DECIMAL) != 0
    }

    pub const fn overflow(self) -> bool {
        (self.0 & Self::OVERFLOW) != 0
    }

    pub const fn negative(self) -> bool {
        (self.0 & Self::NEGATIVE) != 0
    }

    pub fn set_flag(&mut self, mask: u8, enabled: bool) {
        if enabled {
            self.0 |= mask;
        } else {
            self.0 &= !mask;
        }
    }

    pub fn set_carry(&mut self, enabled: bool) {
        self.set_flag(Self::CARRY, enabled);
    }

    pub fn set_zero(&mut self, enabled: bool) {
        self.set_flag(Self::ZERO, enabled);
    }

    pub fn set_interrupt_disable(&mut self, enabled: bool) {
        self.set_flag(Self::INTERRUPT_DISABLE, enabled);
    }

    pub fn set_decimal(&mut self, enabled: bool) {
        self.set_flag(Self::DECIMAL, enabled);
    }

    pub fn set_overflow(&mut self, enabled: bool) {
        self.set_flag(Self::OVERFLOW, enabled);
    }

    pub fn set_negative(&mut self, enabled: bool) {
        self.set_flag(Self::NEGATIVE, enabled);
    }

    pub fn update_nz(&mut self, val: u8) {
        self.set_zero(val == 0);
        self.set_negative((val & Self::NEGATIVE) != 0);
    }
}

/// CPU レジスタ一式です。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Registers {
    pub a: u8,
    pub x: u8,
    pub y: u8,
    pub sp: u8,
    pub pc: CpuAddr,
    pub p: StatusFlags,
}

impl Registers {
    pub const fn power_on(reset_pc: CpuAddr) -> Self {
        Self {
            a: 0,
            x: 0,
            y: 0,
            sp: StackPointer::POWER_ON,
            pc: reset_pc,
            p: StatusFlags::POWER_ON_DEFAULT,
        }
    }
}

/// PPU ネームテーブルのミラーリング方式です。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mirroring {
    Horizontal,
    Vertical,
    FourScreen,
    SingleScreenLower,
    SingleScreenUpper,
}

impl Mirroring {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Horizontal => "Horizontal",
            Self::Vertical => "Vertical",
            Self::FourScreen => "FourScreen",
            Self::SingleScreenLower => "SingleScreenLower",
            Self::SingleScreenUpper => "SingleScreenUpper",
        }
    }
}

/// iNES カートリッジヘッダの形式種別です。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InesFormatVariant {
    InesV1,
    Nes20,
}

impl InesFormatVariant {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::InesV1 => "iNES1.0",
            Self::Nes20 => "NES2.0",
        }
    }
}

/// マッパー番号を表す値オブジェクトです。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MapperId(u16);

impl MapperId {
    pub const NROM: Self = Self(0);

    pub const fn new(raw: u16) -> Self {
        Self(raw)
    }

    pub const fn raw(self) -> u16 {
        self.0
    }

    pub const fn is_supported(self) -> bool {
        self.0 == Self::NROM.0
    }
}

/// ROM 読み込み時のサイズ上限・ヘッダフォーマット定数群です。
pub struct RomQuota;

impl RomQuota {
    pub const HEADER_BYTES: usize = 16;
    pub const MAGIC_BYTES: usize = 4;
    pub const INES_MAGIC: [u8; 4] = *b"NES\x1A";
    pub const TAIL_ZERO_OFFSET: usize = 12;
    pub const TAIL_ZERO_BYTES: usize = 4;
    pub const TRAINER_BYTES: usize = 512;
    pub const PRG_ROM_UNIT_BYTES: usize = 16_384;
    pub const NROM_256_PRG_BYTES: usize = 32_768;
    pub const CHR_ROM_UNIT_BYTES: usize = 8_192;
    pub const DEFAULT_PRG_RAM_BYTES: usize = 8_192;
    pub const DEFAULT_CHR_RAM_BYTES: usize = 8_192;
    pub const MAX_PRG_ROM_BYTES: usize = 2_097_152;
    pub const MAX_CHR_ROM_BYTES: usize = 1_048_576;
    pub const MAX_TOTAL_FILE_BYTES: usize = 4_194_304;

    pub const FLAG6_VERTICAL_MASK: u8 = 0x01;
    pub const FLAG6_BATTERY_MASK: u8 = 0x02;
    pub const FLAG6_TRAINER_MASK: u8 = 0x04;
    pub const FLAG6_FOUR_SCREEN_MASK: u8 = 0x08;
    pub const FLAG6_MAPPER_LOW_SHIFT: u32 = 4;

    pub const FLAG7_NES2_MASK: u8 = 0x0C;
    pub const FLAG7_NES2_SIGNATURE: u8 = 0x08;
    pub const FLAG7_MAPPER_HIGH_MASK: u8 = 0xF0;

    pub const BYTE8_MAPPER_EXT_MASK: u8 = 0x0F;
    pub const BYTE8_MAPPER_EXT_SHIFT: u32 = 8;

    pub const BYTE9_PRG_MSB_MASK: u16 = 0x0F;
    pub const BYTE9_CHR_MSB_SHIFT: u32 = 4;
    pub const BYTE9_CHR_MSB_MASK: u16 = 0x0F;
    pub const BANK_MSB_SHIFT: u32 = 8;
}

/// 逆アセンブル・トレース・メモリ覗き見のクォータ定数群です。
pub struct TraceQuota;

impl TraceQuota {
    pub const DEFAULT_MAX_STEPS: u64 = 10_000;
    pub const MAX_STEPS_LIMIT: u64 = 5_000_000;
    pub const DEFAULT_DISASM_COUNT: usize = 32;
    pub const MAX_DISASM_COUNT: usize = 4_096;
    pub const MIN_PEEK_LEN: usize = 1;
    pub const MAX_PEEK_LEN: usize = 256;
    pub const MAX_INSTRUCTION_BYTES: usize = 3;
    pub const BYTES_COL_WIDTH: usize = 8;
    pub const DISASM_COL_WIDTH: usize = 32;
}

/// バイト値・ビット操作に関するハードウェア共通定数です。
pub struct ByteConst;

impl ByteConst {
    pub const SIGN_BIT: u8 = 0x80;
    pub const BIT6_MASK: u8 = 0x40;
    pub const BIT5_MASK: u8 = 0x20;
    pub const HIGH_SHIFT: u32 = 7;
    pub const BIT6_SHIFT: u32 = 6;
    pub const BIT5_SHIFT: u32 = 5;
    pub const NIBBLE_SHIFT: u32 = 4;
    pub const NIBBLE_MASK: u8 = 0x0F;
    pub const HEX_RADIX: u32 = 16;
    pub const HEX_BASE_UPPER: u8 = 10;
    pub const MAX_U8: u16 = 0x00FF;
    pub const FULL_MASK: u8 = 0xFF;
}

/// CPU の実行継続／停止状態です。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CpuRunState {
    Running,
    Halted { opcode: u8, pc: CpuAddr },
}

/// トレース実行ループの終了理由です。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StopReason {
    StepLimitReached,
    CycleLimitReached,
    Halted { opcode: u8, pc: CpuAddr },
}

impl StopReason {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::StepLimitReached => "StepLimitReached",
            Self::CycleLimitReached => "CycleLimitReached",
            Self::Halted { .. } => "Halted",
        }
    }
}

/// コア層・CLI 境界で発生するドメインエラーです。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FcError {
    InvalidHeaderMagic,
    TruncatedRom,
    QuotaExceeded,
    UnsupportedMapper(MapperId),
    InvalidArgument,
    IoError,
    SelftestFailed(&'static str),
}

impl fmt::Display for FcError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidHeaderMagic => {
                write!(f, "不正な iNES ヘッダマジックです（NES\\x1A が必須）")
            }
            Self::TruncatedRom => write!(f, "ROM ファイルサイズが不足しています"),
            Self::QuotaExceeded => write!(f, "ROM ファイルまたは領域が上限クォータを超過しました"),
            Self::UnsupportedMapper(id) => {
                write!(f, "未対応のマッパー番号です: {}", id.raw())
            }
            Self::InvalidArgument => write!(f, "引数の形式または値が不正です"),
            Self::IoError => write!(f, "ファイル入出力エラーが発生しました"),
            Self::SelftestFailed(name) => write!(f, "セルフテスト失敗: {name}"),
        }
    }
}
