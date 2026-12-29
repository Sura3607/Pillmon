pub mod dev_ports;
pub mod focus;
pub mod network;
pub mod now_playing;
pub mod top_cpu;
pub mod top_ram;

use windows::Win32::Foundation::HWND;

use crate::metrics::SystemSnapshot;
use crate::ui::canvas::{Canvas, Fonts, RectPx, Rgba};

pub const EXPANDED_W: i32 = 340;
pub const EXPANDED_H: i32 = 244;

#[inline]
pub fn hit_test(x: i32, y: i32, r: RectPx) -> bool {
    x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h
}

pub trait PanelModule {
    fn short_label(&self) -> &'static [u16];
    fn expanded_size(&self) -> (i32, i32) {
        (EXPANDED_W, EXPANDED_H)
    }
    fn on_expand(&mut self, hwnd: HWND);
    fn on_collapse(&mut self);
    fn update(&mut self, hwnd: HWND, snapshot: &SystemSnapshot) -> bool;
    fn tick_collapsed(&mut self) -> bool {
        false
    }
    fn compact_badge(&self, _out: &mut [u16; 16]) -> (usize, Rgba) {
        (0, Rgba::new(0, 0, 0, 0))
    }
    fn on_click(&mut self, _hwnd: HWND, _x: i32, _y: i32, _bounds: RectPx, _dpi: u32) -> bool {
        false
    }
    fn on_async_ready(&mut self) -> bool {
        false
    }
    fn on_hotkey_toggle(&mut self) -> bool {
        false
    }
    fn render(
        &self,
        canvas: &mut Canvas,
        fonts: &Fonts,
        bounds: RectPx,
        dpi: u32,
        snapshot: &SystemSnapshot,
        opacity: f32,
    );
}
