use alloc::vec::Vec;

use crate::step2_domain::{
    JoypadBusSpec, JoypadButton, JoypadButtons, Step2Error, Step2Quota, Step2Result,
};

/// 単一コントローラポート（1P または 2P）のシフトレジスタです。
#[derive(Clone, Copy, Debug)]
pub struct JoypadPort {
    current: JoypadButtons,
    shift: u8,
}

impl JoypadPort {
    pub const fn new() -> Self {
        Self {
            current: JoypadButtons::NONE,
            shift: JoypadBusSpec::POWER_ON_DATA_BUS,
        }
    }

    pub fn reset(&mut self) {
        self.current = JoypadButtons::NONE;
        self.shift = 0;
    }

    pub fn set_buttons(&mut self, buttons: JoypadButtons) {
        self.current = buttons.sanitize_dpad();
    }

    pub const fn current_buttons(&self) -> JoypadButtons {
        self.current
    }

    pub fn latch(&mut self) {
        self.shift = self.current.sanitize_dpad().raw();
    }

    pub const fn peek_bit0(&self, strobe: bool) -> u8 {
        if strobe {
            self.current.sanitize_dpad().raw() & JoypadBusSpec::SERIAL_BIT0_MASK
        } else {
            self.shift & JoypadBusSpec::SERIAL_BIT0_MASK
        }
    }

    pub fn read_bit0(&mut self, strobe: bool) -> u8 {
        if strobe {
            self.latch();
            return self.current.raw() & JoypadBusSpec::SERIAL_BIT0_MASK;
        }
        let bit = self.shift & JoypadBusSpec::SERIAL_BIT0_MASK;
        self.shift = (self.shift >> 1) | JoypadBusSpec::POST_8TH_READ_FILL_BIT;
        bit
    }
}

impl Default for JoypadPort {
    fn default() -> Self {
        Self::new()
    }
}

/// `$4016`（1P）／`$4017`（2P）のストローブ制御と CPU オープンバス合成を行います。
#[derive(Clone, Copy, Debug)]
pub struct JoypadPair {
    pub p1: JoypadPort,
    pub p2: JoypadPort,
    strobe: bool,
    exp_bit1_p1: u8,
    exp_bit1_p2: u8,
}

impl JoypadPair {
    pub const fn new() -> Self {
        Self {
            p1: JoypadPort::new(),
            p2: JoypadPort::new(),
            strobe: false,
            exp_bit1_p1: 0,
            exp_bit1_p2: 0,
        }
    }

    pub fn reset(&mut self) {
        self.p1.reset();
        self.p2.reset();
        self.strobe = false;
        self.exp_bit1_p1 = 0;
        self.exp_bit1_p2 = 0;
    }

    pub const fn strobe(&self) -> bool {
        self.strobe
    }

    /// `$4016` へ書き込みます。`1 -> 0` 立ち下がりラッチ時は `(p1, p2)` を返します。
    pub fn write_strobe(&mut self, val: u8) -> Option<(JoypadButtons, JoypadButtons)> {
        let next = (val & JoypadBusSpec::STROBE_BIT) != 0;
        let prev = self.strobe;
        self.strobe = next;
        if next {
            self.p1.latch();
            self.p2.latch();
            None
        } else if prev {
            self.p1.latch();
            self.p2.latch();
            Some((self.p1.current_buttons(), self.p2.current_buttons()))
        } else {
            None
        }
    }

    const fn compose_open_bus(last_cpu_data_bus: u8, exp_bit1: u8, pad_bit0: u8) -> u8 {
        (last_cpu_data_bus & JoypadBusSpec::CPU_OPEN_BUS_MASK)
            | ((exp_bit1 & JoypadBusSpec::SERIAL_BIT0_MASK) << 1)
            | (pad_bit0 & JoypadBusSpec::SERIAL_BIT0_MASK)
    }

    pub const fn peek_port1(&self, last_cpu_data_bus: u8) -> u8 {
        let bit0 = self.p1.peek_bit0(self.strobe);
        Self::compose_open_bus(last_cpu_data_bus, self.exp_bit1_p1, bit0)
    }

    pub const fn peek_port2(&self, last_cpu_data_bus: u8) -> u8 {
        let bit0 = self.p2.peek_bit0(self.strobe);
        Self::compose_open_bus(last_cpu_data_bus, self.exp_bit1_p2, bit0)
    }

    pub fn read_port1(&mut self, last_cpu_data_bus: u8) -> u8 {
        let bit0 = self.p1.read_bit0(self.strobe);
        Self::compose_open_bus(last_cpu_data_bus, self.exp_bit1_p1, bit0)
    }

    pub fn read_port2(&mut self, last_cpu_data_bus: u8) -> u8 {
        let bit0 = self.p2.read_bit0(self.strobe);
        Self::compose_open_bus(last_cpu_data_bus, self.exp_bit1_p2, bit0)
    }
}

impl Default for JoypadPair {
    fn default() -> Self {
        Self::new()
    }
}

/// 入力スクリプトの 1 区間です。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InputSegment {
    pub frames: u32,
    pub buttons: JoypadButtons,
}

/// フレーム継続指定型のコントローラ入力スクリプトです。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct InputScript {
    segments: Vec<InputSegment>,
    total_frames: u64,
}

impl InputScript {
    pub fn empty() -> Self {
        Self {
            segments: Vec::new(),
            total_frames: 0,
        }
    }

    pub fn segments(&self) -> &[InputSegment] {
        self.segments.as_slice()
    }

    pub const fn total_frames(&self) -> u64 {
        self.total_frames
    }

    /// 仕様文法 `<frames>:<buttons>`（`,` 区切り）を検証付きで解析します。
    pub fn parse(raw: &str) -> Step2Result<Self> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Ok(Self::empty());
        }
        let mut segments = Vec::new();
        let mut total_frames: u64 = 0;

        for part in trimmed.split(',') {
            if segments.len() >= Step2Quota::MAX_SCRIPT_SEGMENTS {
                return Err(Step2Error::QuotaExceeded);
            }
            let seg_raw = part.trim();
            if seg_raw.is_empty() {
                return Err(Step2Error::InvalidInputScript);
            }
            let (frames, buttons_raw) = match seg_raw.split_once(':') {
                Some((f_raw, b_raw)) => (parse_positive_frames(f_raw.trim())?, b_raw.trim()),
                None => (1u32, seg_raw),
            };
            total_frames = total_frames
                .checked_add(frames as u64)
                .ok_or(Step2Error::QuotaExceeded)?;
            if total_frames > Step2Quota::MAX_SCRIPT_TOTAL_FRAMES {
                return Err(Step2Error::QuotaExceeded);
            }
            let buttons = parse_buttons_expr(buttons_raw)?.sanitize_dpad();
            segments.push(InputSegment { frames, buttons });
        }

        Ok(Self {
            segments,
            total_frames,
        })
    }

    /// 0 始まりのフレーム番号に対するボタン状態を返します（区間外は無入力）。
    pub fn buttons_for_frame(&self, frame_idx: u64) -> JoypadButtons {
        let mut cursor = frame_idx;
        for seg in &self.segments {
            let span = seg.frames as u64;
            if cursor < span {
                return seg.buttons;
            }
            cursor = cursor.saturating_sub(span);
        }
        JoypadButtons::NONE
    }
}

fn parse_positive_frames(raw: &str) -> Step2Result<u32> {
    if raw.is_empty() || !raw.bytes().all(|b| b.is_ascii_digit()) {
        return Err(Step2Error::InvalidInputScript);
    }
    let frames = raw
        .parse::<u32>()
        .map_err(|_| Step2Error::InvalidInputScript)?;
    if frames == 0 {
        return Err(Step2Error::InvalidInputScript);
    }
    Ok(frames)
}

fn parse_buttons_expr(raw: &str) -> Step2Result<JoypadButtons> {
    if raw.is_empty() {
        return Err(Step2Error::InvalidInputScript);
    }
    if raw == "_" || raw == "." || raw.eq_ignore_ascii_case("none") {
        return Ok(JoypadButtons::NONE);
    }
    let mut buttons = JoypadButtons::NONE;
    for token in raw.split('+') {
        let name = token.trim();
        if name.is_empty() {
            return Err(Step2Error::InvalidInputScript);
        }
        let btn = match_button_token(name).ok_or(Step2Error::InvalidInputScript)?;
        buttons = buttons.with_button(btn);
    }
    Ok(buttons)
}

fn match_button_token(name: &str) -> Option<JoypadButton> {
    if name.eq_ignore_ascii_case("a") {
        Some(JoypadButton::A)
    } else if name.eq_ignore_ascii_case("b") {
        Some(JoypadButton::B)
    } else if name.eq_ignore_ascii_case("select") || name.eq_ignore_ascii_case("sel") {
        Some(JoypadButton::Select)
    } else if name.eq_ignore_ascii_case("start") || name.eq_ignore_ascii_case("st") {
        Some(JoypadButton::Start)
    } else if name.eq_ignore_ascii_case("up") || name.eq_ignore_ascii_case("u") {
        Some(JoypadButton::Up)
    } else if name.eq_ignore_ascii_case("down") || name.eq_ignore_ascii_case("d") {
        Some(JoypadButton::Down)
    } else if name.eq_ignore_ascii_case("left") || name.eq_ignore_ascii_case("l") {
        Some(JoypadButton::Left)
    } else if name.eq_ignore_ascii_case("right") || name.eq_ignore_ascii_case("r") {
        Some(JoypadButton::Right)
    } else {
        None
    }
}
