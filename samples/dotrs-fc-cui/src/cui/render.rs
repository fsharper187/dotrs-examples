use alloc::format;
use alloc::string::String;
use dotrs_fc_cui::domain::{FcError, FcResult};
use dotrs_fc_cui::memory::FixedRam;
use dotrs_fc_cui::ppu::{FrameBuffer, NesSystemPalette, ScreenGeometry};

/// CUI 画面表示スケール種別です。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DisplayScale {
    /// 256 列 × 120 行（256×240 フルドット等倍 ANSI 24-bit カラー）。
    Full,
    /// 128 列 × 60 行（2×2 ドット代表色）。
    Half,
    /// 64 列 × 30 行（4×4 ドット代表色）。
    Quarter,
    /// 64 列 × 30 行（ANSI 不使用プレーン ASCII 10 階調）。
    PlainAscii,
}

impl DisplayScale {
    pub const fn cols(self) -> usize {
        match self {
            Self::Full => 256,
            Self::Half => 128,
            Self::Quarter | Self::PlainAscii => 64,
        }
    }

    pub const fn rows(self) -> usize {
        match self {
            Self::Full => 120,
            Self::Half => 60,
            Self::Quarter | Self::PlainAscii => 30,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Full => "256x240",
            Self::Half => "128x60",
            Self::Quarter => "64x30",
            Self::PlainAscii => "ASCII",
        }
    }

    pub const fn next(self) -> Self {
        match self {
            Self::Full => Self::Half,
            Self::Half => Self::Quarter,
            Self::Quarter => Self::PlainAscii,
            Self::PlainAscii => Self::Full,
        }
    }

    const fn cell_width_px(self) -> usize {
        match self {
            Self::Full => 1,
            Self::Half => 2,
            Self::Quarter | Self::PlainAscii => 4,
        }
    }

    const fn cell_half_height_px(self) -> usize {
        match self {
            Self::Full => 1,
            Self::Half => 2,
            Self::Quarter | Self::PlainAscii => 4,
        }
    }
}

const SGR_FG_TRUECOLOR: u8 = 38;
const SGR_BG_TRUECOLOR: u8 = 48;
const DEC_RADIX: usize = 10;
const MAX_DEC_DIGITS: usize = 20;

/// 4 段階最適化（同色スペース化・ランレングス SGR 省略・Dirty Span 結合・単一バッファ出力）レンダラです。
pub struct CuiRenderer {
    scale: DisplayScale,
    prev_frame: FixedRam,
    force_full_redraw: bool,
    buf: String,
}

impl CuiRenderer {
    const DIRTY_MERGE_GAP: usize = 3;
    const HALF_BLOCK_UPPER: char = '\u{2580}';
    const INITIAL_BUFFER_CAP: usize = 65_536;

    pub fn new(scale: DisplayScale) -> Self {
        Self {
            scale,
            prev_frame: FixedRam::new(ScreenGeometry::PIXEL_COUNT),
            force_full_redraw: true,
            buf: String::with_capacity(Self::INITIAL_BUFFER_CAP),
        }
    }

    pub const fn scale(&self) -> DisplayScale {
        self.scale
    }

    pub fn cycle_scale(&mut self) -> DisplayScale {
        self.scale = self.scale.next();
        self.force_full_redraw = true;
        self.scale
    }

    pub fn request_full_redraw(&mut self) {
        self.force_full_redraw = true;
    }

    /// 画素領域の差分のみを内部バッファへ描画して返します（静止フレームは 0 バイト）。
    pub fn render_pixels_only(&mut self, fb: &FrameBuffer) -> &str {
        self.buf.clear();
        if self.scale == DisplayScale::PlainAscii {
            self.render_plain_ascii_diff(fb);
        } else {
            self.render_ansi_diff(fb);
        }
        self.prev_frame.load_prefix(fb.as_slice());
        self.force_full_redraw = false;
        self.buf.as_str()
    }

    /// 画素領域の差分更新と下部ステータス HUD 行を単一バッファへまとめて返します。
    pub fn render_frame_with_hud(&mut self, fb: &FrameBuffer, hud: &str) -> &str {
        self.buf.clear();
        if self.scale == DisplayScale::PlainAscii {
            let dirty = self.force_full_redraw || self.any_block_row_dirty(fb);
            if dirty {
                self.render_plain_ascii_full(fb);
                self.buf.push('\n');
                self.buf.push_str(hud);
            }
            self.prev_frame.load_prefix(fb.as_slice());
            self.force_full_redraw = false;
            return self.buf.as_str();
        }
        if self.force_full_redraw {
            self.buf.push_str("\x1b[2J\x1b[H");
        }
        self.render_ansi_diff(fb);
        self.prev_frame.load_prefix(fb.as_slice());
        self.force_full_redraw = false;

        let hud_row = self.scale.rows().saturating_add(1);
        self.buf
            .push_str(&format!("\x1b[{hud_row};1H\x1b[0m\x1b[2K"));
        self.buf.push_str(hud);
        self.buf.as_str()
    }

    fn render_plain_ascii_diff(&mut self, fb: &FrameBuffer) {
        if self.force_full_redraw || self.any_block_row_dirty(fb) {
            self.render_plain_ascii_full(fb);
        }
    }

    fn render_plain_ascii_full(&mut self, fb: &FrameBuffer) {
        let cols = self.scale.cols();
        let rows = self.scale.rows();
        for row in 0..rows {
            if row > 0 {
                self.buf.push('\n');
            }
            for col in 0..cols {
                self.buf.push(fb.sample_plain_ascii_cell(col, row));
            }
        }
    }

    fn any_block_row_dirty(&self, fb: &FrameBuffer) -> bool {
        let cols = self.scale.cols();
        let rows = self.scale.rows();
        for row in 0..rows {
            if self.block_row_dirty(fb, row, cols) {
                return true;
            }
        }
        false
    }

    fn block_row_dirty(&self, fb: &FrameBuffer, row: usize, cols: usize) -> bool {
        let w = self.scale.cell_width_px();
        let hh = self.scale.cell_half_height_px();
        let y0 = row.saturating_mul(hh.saturating_mul(2));
        let y_end = y0.saturating_add(hh.saturating_mul(2));
        let x_end = cols.saturating_mul(w);
        for y in y0..y_end {
            for x in 0..x_end {
                let offset = y.saturating_mul(ScreenGeometry::WIDTH).saturating_add(x);
                if fb.pixel(x, y) != self.prev_frame.read(offset) {
                    return true;
                }
            }
        }
        false
    }

    fn render_ansi_diff(&mut self, fb: &FrameBuffer) {
        let cols = self.scale.cols();
        let rows = self.scale.rows();
        let mut cur_fg: Option<u8> = None;
        let mut cur_bg: Option<u8> = None;

        for row in 0..rows {
            let mut col = 0usize;
            while col < cols {
                if !self.force_full_redraw && !self.cell_dirty(fb, col, row) {
                    col = col.saturating_add(1);
                    continue;
                }

                let span_start = col;
                let mut span_end = col.saturating_add(1);
                let mut clean_run = 0usize;
                let mut probe = span_end;
                while probe < cols {
                    if self.force_full_redraw || self.cell_dirty(fb, probe, row) {
                        span_end = probe.saturating_add(1);
                        clean_run = 0;
                    } else {
                        clean_run = clean_run.saturating_add(1);
                        if clean_run > Self::DIRTY_MERGE_GAP {
                            break;
                        }
                    }
                    probe = probe.saturating_add(1);
                }

                push_cursor_pos(
                    &mut self.buf,
                    row.saturating_add(1),
                    span_start.saturating_add(1),
                );
                for c in span_start..span_end {
                    let (top, bot) = self.sample_pair(fb, c, row);
                    if top == bot {
                        if cur_bg != Some(bot) {
                            push_sgr_rgb(&mut self.buf, SGR_BG_TRUECOLOR, bot);
                            cur_bg = Some(bot);
                        }
                        self.buf.push(' ');
                    } else {
                        if cur_fg != Some(top) {
                            push_sgr_rgb(&mut self.buf, SGR_FG_TRUECOLOR, top);
                            cur_fg = Some(top);
                        }
                        if cur_bg != Some(bot) {
                            push_sgr_rgb(&mut self.buf, SGR_BG_TRUECOLOR, bot);
                            cur_bg = Some(bot);
                        }
                        self.buf.push(Self::HALF_BLOCK_UPPER);
                    }
                }
                col = span_end;
            }
        }
        if cur_fg.is_some() || cur_bg.is_some() {
            self.buf.push_str("\x1b[0m");
        }
    }

    fn cell_dirty(&self, fb: &FrameBuffer, col: usize, row: usize) -> bool {
        let w = self.scale.cell_width_px();
        let hh = self.scale.cell_half_height_px();
        let x0 = col.saturating_mul(w);
        let y0 = row.saturating_mul(hh.saturating_mul(2));
        for dy in 0..hh.saturating_mul(2) {
            let y = y0.saturating_add(dy);
            let row_base = y.saturating_mul(ScreenGeometry::WIDTH);
            for dx in 0..w {
                let x = x0.saturating_add(dx);
                let off = row_base.saturating_add(x);
                if fb.pixel(x, y) != self.prev_frame.read(off) {
                    return true;
                }
            }
        }
        false
    }

    fn sample_pair(&self, fb: &FrameBuffer, col: usize, row: usize) -> (u8, u8) {
        let w = self.scale.cell_width_px();
        let hh = self.scale.cell_half_height_px();
        let x = col.saturating_mul(w);
        let y_top = row.saturating_mul(hh.saturating_mul(2));
        let y_bot = y_top.saturating_add(hh);
        (fb.pixel(x, y_top), fb.pixel(x, y_bot))
    }
}

fn push_cursor_pos(out: &mut String, row_1based: usize, col_1based: usize) {
    out.push_str("\x1b[");
    push_usize_dec(out, row_1based);
    out.push(';');
    push_usize_dec(out, col_1based);
    out.push('H');
}

fn push_sgr_rgb(out: &mut String, code: u8, nes_color: u8) {
    let rgb = NesSystemPalette::lookup(nes_color);
    out.push_str("\x1b[");
    push_usize_dec(out, code as usize);
    out.push_str(";2;");
    push_usize_dec(out, rgb.r as usize);
    out.push(';');
    push_usize_dec(out, rgb.g as usize);
    out.push(';');
    push_usize_dec(out, rgb.b as usize);
    out.push('m');
}

fn push_usize_dec(out: &mut String, mut val: usize) {
    if val == 0 {
        out.push('0');
        return;
    }
    let mut digits = [0u8; MAX_DEC_DIGITS];
    let mut count = 0usize;
    while val > 0 {
        if let Some(slot) = digits.get_mut(count) {
            *slot = b'0'.wrapping_add((val % DEC_RADIX) as u8);
            count = count.saturating_add(1);
        }
        val /= DEC_RADIX;
    }
    while count > 0 {
        count = count.saturating_sub(1);
        if let Some(&b) = digits.get(count) {
            out.push(b as char);
        }
    }
}

/// セルフテストスイート⑧: 256×240 フル解像度 CUI 差分レンダラ最適化検証です。
pub fn run_cui_renderer_selftest() -> FcResult<&'static str> {
    let name = "cui_256x240_diff_renderer";
    let mut fb = FrameBuffer::new();
    let mut renderer = CuiRenderer::new(DisplayScale::Full);

    // 1. 上下同色フレームは '▀' および前景色 38;2; を一切出さずスペース ' ' 化されること
    let first = renderer.render_pixels_only(&fb);
    if first.is_empty() || first.contains('\u{2580}') || first.contains("\x1b[38;2;") {
        return Err(FcError::SelftestFailed(name));
    }

    // 2. 静止 2 フレーム目は画素差分 0 バイトであること
    let second = renderer.render_pixels_only(&fb);
    if !second.is_empty() {
        return Err(FcError::SelftestFailed(name));
    }

    // 3. 1 ドットのみ変更すると該当セル (col=10, row=5 -> 端末 row=6,col=11) のみ出力されること
    fb.set_pixel(10, 10, 0x16);
    let diff = renderer.render_pixels_only(&fb);
    if !diff.contains("\x1b[6;11H") || !diff.contains('\u{2580}') {
        return Err(FcError::SelftestFailed(name));
    }

    // 4. 全 4 スケール循環および PlainAscii の ANSI ゼロ確認
    if renderer.cycle_scale() != DisplayScale::Half
        || renderer.cycle_scale() != DisplayScale::Quarter
        || renderer.cycle_scale() != DisplayScale::PlainAscii
    {
        return Err(FcError::SelftestFailed(name));
    }
    let ascii_out = renderer.render_pixels_only(&fb);
    if ascii_out.contains('\x1b') || ascii_out.is_empty() {
        return Err(FcError::SelftestFailed(name));
    }
    if renderer.cycle_scale() != DisplayScale::Full {
        return Err(FcError::SelftestFailed(name));
    }
    Ok(name)
}
