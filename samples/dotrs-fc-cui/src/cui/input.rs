use dotrs::System::{KeyCode, KeyEvent, KeyModifiers};
use dotrs_fc_cui::joypad::{JoypadButton, PadButtons};

/// 対話 CUI 入力から解釈される操作種別です。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyAction {
    PadPress(JoypadButton),
    QuickSave,
    QuickLoad,
    CycleScale,
    TogglePause,
    SoftReset,
    Quit,
}

/// コンソールキーイベントをファミコン操作／フロントエンド操作へ変換します。
pub fn map_key_event(ev: KeyEvent) -> Option<KeyAction> {
    if ev.modifiers.contains(KeyModifiers::CONTROL) && matches!(ev.code, KeyCode::Char('c' | 'C')) {
        return Some(KeyAction::Quit);
    }

    match ev.code {
        KeyCode::Up | KeyCode::Char('w' | 'W') => Some(KeyAction::PadPress(JoypadButton::Up)),
        KeyCode::Down | KeyCode::Char('s' | 'S') => Some(KeyAction::PadPress(JoypadButton::Down)),
        KeyCode::Left | KeyCode::Char('a' | 'A') => Some(KeyAction::PadPress(JoypadButton::Left)),
        KeyCode::Right | KeyCode::Char('d' | 'D') => Some(KeyAction::PadPress(JoypadButton::Right)),
        KeyCode::Char('z' | 'Z' | 'j' | 'J') => Some(KeyAction::PadPress(JoypadButton::B)),
        KeyCode::Char('x' | 'X' | 'k' | 'K') => Some(KeyAction::PadPress(JoypadButton::A)),
        KeyCode::Char('c' | 'C') | KeyCode::Tab | KeyCode::Backspace => {
            Some(KeyAction::PadPress(JoypadButton::Select))
        }
        KeyCode::Char('v' | 'V' | ' ') | KeyCode::Enter => {
            Some(KeyAction::PadPress(JoypadButton::Start))
        }
        KeyCode::Char('[') | KeyCode::F(5) => Some(KeyAction::QuickSave),
        KeyCode::Char(']') | KeyCode::F(8) => Some(KeyAction::QuickLoad),
        KeyCode::Char('f' | 'F') => Some(KeyAction::CycleScale),
        KeyCode::Char('p' | 'P') => Some(KeyAction::TogglePause),
        KeyCode::Char('r' | 'R') => Some(KeyAction::SoftReset),
        KeyCode::Char('q' | 'Q') | KeyCode::Escape => Some(KeyAction::Quit),
        _ => None,
    }
}

/// KeyUp のない端末入力を補う短フレーム保持ラッチ（逆方向即時キャンセル付き）です。
pub struct ButtonHoldLatch {
    hold_frames: u8,
    a: u8,
    b: u8,
    select: u8,
    start: u8,
    up: u8,
    down: u8,
    left: u8,
    right: u8,
}

impl ButtonHoldLatch {
    pub const DEFAULT_HOLD_FRAMES: u8 = 6;
    pub const MIN_HOLD_FRAMES: u8 = 1;
    pub const MAX_HOLD_FRAMES: u8 = 30;

    pub const fn new(hold_frames: u8) -> Self {
        Self {
            hold_frames,
            a: 0,
            b: 0,
            select: 0,
            start: 0,
            up: 0,
            down: 0,
            left: 0,
            right: 0,
        }
    }

    pub fn clear(&mut self) {
        self.a = 0;
        self.b = 0;
        self.select = 0;
        self.start = 0;
        self.up = 0;
        self.down = 0;
        self.left = 0;
        self.right = 0;
    }

    pub fn press(&mut self, button: JoypadButton) {
        let h = self.hold_frames;
        match button {
            JoypadButton::A => self.a = h,
            JoypadButton::B => self.b = h,
            JoypadButton::Select => self.select = h,
            JoypadButton::Start => self.start = h,
            JoypadButton::Up => {
                self.up = h;
                self.down = 0;
            }
            JoypadButton::Down => {
                self.down = h;
                self.up = 0;
            }
            JoypadButton::Left => {
                self.left = h;
                self.right = 0;
            }
            JoypadButton::Right => {
                self.right = h;
                self.left = 0;
            }
        }
    }

    pub fn sample_and_decay(&mut self) -> PadButtons {
        let mut state = PadButtons::NONE;
        if self.a > 0 {
            state = state.with_button(JoypadButton::A);
            self.a = self.a.saturating_sub(1);
        }
        if self.b > 0 {
            state = state.with_button(JoypadButton::B);
            self.b = self.b.saturating_sub(1);
        }
        if self.select > 0 {
            state = state.with_button(JoypadButton::Select);
            self.select = self.select.saturating_sub(1);
        }
        if self.start > 0 {
            state = state.with_button(JoypadButton::Start);
            self.start = self.start.saturating_sub(1);
        }
        if self.up > 0 {
            state = state.with_button(JoypadButton::Up);
            self.up = self.up.saturating_sub(1);
        }
        if self.down > 0 {
            state = state.with_button(JoypadButton::Down);
            self.down = self.down.saturating_sub(1);
        }
        if self.left > 0 {
            state = state.with_button(JoypadButton::Left);
            self.left = self.left.saturating_sub(1);
        }
        if self.right > 0 {
            state = state.with_button(JoypadButton::Right);
            self.right = self.right.saturating_sub(1);
        }
        state.sanitize_dpad()
    }
}
