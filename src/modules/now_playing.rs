use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Gdi::{
    DT_CENTER, DT_END_ELLIPSIS, DT_LEFT, DT_NOPREFIX, DT_RIGHT, DT_SINGLELINE, DT_VCENTER,
};

use crate::metrics::media::{MediaAction, MediaBridge, MediaSnapshot};
use crate::metrics::SystemSnapshot;
use crate::ui::canvas::{Canvas, Fonts, RectPx, Rgba};
use crate::ui::layout::scale_px;

use super::{hit_test, PanelModule};

const SHORT_LBL: [u16; 4] = [b'P' as u16, b'L' as u16, b'A' as u16, b'Y' as u16];

pub struct NowPlayingModule {
    bridge: MediaBridge,
    snapshot: MediaSnapshot,
}

impl NowPlayingModule {
    pub fn new(bridge: MediaBridge) -> Self {
        Self {
            bridge,
            snapshot: MediaSnapshot::default(),
        }
    }

    fn transport_rects(bounds: RectPx, dpi: u32) -> [RectPx; 5] {
        // [Vol-, Prev, Play/Pause, Next, Vol+]
        let btn_h = scale_px(32, dpi);
        let y = bounds.y + bounds.h - scale_px(48, dpi);
        let vol_w = scale_px(38, dpi);
        let step_w = scale_px(44, dpi);
        let play_w = scale_px(56, dpi);
        let gap = scale_px(8, dpi);
        let total_w = vol_w * 2 + step_w * 2 + play_w + gap * 4;
        let x0 = bounds.x + (bounds.w - total_w) / 2;

        let r0 = RectPx::new(x0, y, vol_w, btn_h);
        let r1 = RectPx::new(r0.x + r0.w + gap, y, step_w, btn_h);
        let r2 = RectPx::new(r1.x + r1.w + gap, y, play_w, btn_h);
        let r3 = RectPx::new(r2.x + r2.w + gap, y, step_w, btn_h);
        let r4 = RectPx::new(r3.x + r3.w + gap, y, vol_w, btn_h);
        [r0, r1, r2, r3, r4]
    }
}

impl PanelModule for NowPlayingModule {
    fn short_label(&self) -> &'static [u16] {
        &SHORT_LBL
    }

    fn on_expand(&mut self, hwnd: HWND) {
        self.snapshot = self.bridge.snapshot();
        self.bridge.request_refresh(hwnd);
    }

    fn on_collapse(&mut self) {
        self.snapshot = MediaSnapshot::default();
        self.bridge.clear_cached();
    }

    fn update(&mut self, hwnd: HWND, _snapshot: &SystemSnapshot) -> bool {
        self.bridge.request_refresh(hwnd);
        false
    }

    fn on_async_ready(&mut self) -> bool {
        let next = self.bridge.snapshot();
        if next != self.snapshot {
            self.snapshot = next;
            true
        } else {
            false
        }
    }

    fn on_click(&mut self, hwnd: HWND, x: i32, y: i32, bounds: RectPx, dpi: u32) -> bool {
        let rects = Self::transport_rects(bounds, dpi);
        let actions = [
            MediaAction::VolDown,
            MediaAction::Prev,
            MediaAction::TogglePlayPause,
            MediaAction::Next,
            MediaAction::VolUp,
        ];
        for (i, rect) in rects.iter().enumerate() {
            if hit_test(x, y, *rect) {
                self.bridge.trigger_action(hwnd, actions[i]);
                return true;
            }
        }
        false
    }

    fn render(
        &self,
        canvas: &mut Canvas,
        fonts: &Fonts,
        bounds: RectPx,
        dpi: u32,
        _snapshot: &SystemSnapshot,
        opacity: f32,
    ) {
        if opacity <= 0.02 || bounds.h <= scale_px(16, dpi) {
            return;
        }

        let pad_x = scale_px(14, dpi);
        let content_x = bounds.x + pad_x;
        let content_w = (bounds.w - pad_x * 2).max(1);
        let header_h = scale_px(22, dpi);

        let title_color = Rgba::new(168, 176, 194, 255).with_alpha(opacity);
        let value_color = Rgba::new(242, 244, 248, 255).with_alpha(opacity);
        let muted_color = Rgba::new(132, 140, 158, 255).with_alpha(opacity);
        let green = Rgba::new(52, 211, 153, 245).with_alpha(opacity);
        let pill_bg = Rgba::new(255, 255, 255, 20).with_alpha(opacity);
        let play_bg = if self.snapshot.is_playing {
            Rgba::new(52, 211, 153, 60).with_alpha(opacity)
        } else {
            Rgba::new(96, 165, 250, 56).with_alpha(opacity)
        };

        const HEADER: [u16; 11] = [
            b'N' as u16,
            b'O' as u16,
            b'W' as u16,
            b' ' as u16,
            b'P' as u16,
            b'L' as u16,
            b'A' as u16,
            b'Y' as u16,
            b'I' as u16,
            b'N' as u16,
            b'G' as u16,
        ];
        canvas.draw_text(
            &HEADER,
            RectPx::new(
                content_x,
                bounds.y + scale_px(2, dpi),
                content_w / 2,
                header_h,
            ),
            fonts.title_hfont(),
            title_color,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
        );

        if self.snapshot.app_len > 0 {
            canvas.draw_text(
                self.snapshot.app_slice(),
                RectPx::new(
                    content_x + content_w / 2,
                    bounds.y + scale_px(2, dpi),
                    content_w - content_w / 2,
                    header_h,
                ),
                fonts.title_hfont(),
                if self.snapshot.is_playing {
                    green
                } else {
                    muted_color
                },
                DT_RIGHT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
            );
        }

        // Main track card
        let card_y = bounds.y + header_h + scale_px(10, dpi);
        let card_h = scale_px(64, dpi);
        canvas.fill_rounded_rect(
            RectPx::new(content_x, card_y, content_w, card_h),
            scale_px(10, dpi) as f32,
            Rgba::new(255, 255, 255, 14).with_alpha(opacity),
        );

        if self.snapshot.has_session && self.snapshot.title_len > 0 {
            // Equalizer mini bars
            let eq_x = content_x + scale_px(14, dpi);
            let eq_base = card_y + scale_px(42, dpi);
            let eq_col = if self.snapshot.is_playing {
                green
            } else {
                muted_color
            };
            let heights = if self.snapshot.is_playing {
                [scale_px(10, dpi), scale_px(20, dpi), scale_px(14, dpi)]
            } else {
                [scale_px(5, dpi), scale_px(5, dpi), scale_px(5, dpi)]
            };
            let bw = scale_px(3, dpi).max(2);
            for (i, bh) in heights.iter().enumerate() {
                canvas.fill_rounded_rect(
                    RectPx::new(
                        eq_x + i as i32 * (bw + scale_px(3, dpi)),
                        eq_base - *bh,
                        bw,
                        *bh,
                    ),
                    1.5,
                    eq_col,
                );
            }

            let text_x = eq_x + scale_px(28, dpi);
            let text_w = (content_x + content_w - scale_px(12, dpi) - text_x).max(1);
            canvas.draw_text(
                self.snapshot.title_slice(),
                RectPx::new(
                    text_x,
                    card_y + scale_px(12, dpi),
                    text_w,
                    scale_px(22, dpi),
                ),
                fonts.value.0,
                value_color,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
            );
            if self.snapshot.artist_len > 0 {
                canvas.draw_text(
                    self.snapshot.artist_slice(),
                    RectPx::new(
                        text_x,
                        card_y + scale_px(34, dpi),
                        text_w,
                        scale_px(18, dpi),
                    ),
                    fonts.row_hfont(),
                    muted_color,
                    DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
                );
            }
        } else {
            let mut buf = [0u16; 64];
            let l1 = "Không có media đang phát";
            let mut n1 = 0usize;
            for ch in l1.encode_utf16() {
                if n1 >= buf.len() {
                    break;
                }
                buf[n1] = ch;
                n1 += 1;
            }
            canvas.draw_text(
                &buf[..n1],
                RectPx::new(
                    content_x,
                    card_y + scale_px(12, dpi),
                    content_w,
                    scale_px(22, dpi),
                ),
                fonts.row_bold_hfont(),
                value_color,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );

            let l2 = "Win+Alt+Space hoặc click giữa để phát";
            let mut n2 = 0usize;
            for ch in l2.encode_utf16() {
                if n2 >= buf.len() {
                    break;
                }
                buf[n2] = ch;
                n2 += 1;
            }
            canvas.draw_text(
                &buf[..n2],
                RectPx::new(
                    content_x,
                    card_y + scale_px(34, dpi),
                    content_w,
                    scale_px(18, dpi),
                ),
                fonts.row_hfont(),
                muted_color,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );
        }

        // Transport bar
        let rects = Self::transport_rects(bounds, dpi);
        const VOL_DN: [u16; 1] = [b'-' as u16];
        const PREV: [u16; 2] = [0x23EE, b' ' as u16]; // ⏮
        const PLAY_ICON: [u16; 1] = [0x25B6]; // ▶
        const PAUSE_ICON: [u16; 2] = [0x275A, 0x275A]; // ❚❚
        const NEXT: [u16; 2] = [0x23ED, b' ' as u16]; // ⏭
        const VOL_UP: [u16; 1] = [b'+' as u16];

        let labels: [&[u16]; 5] = [
            &VOL_DN,
            &PREV[..1],
            if self.snapshot.is_playing {
                &PAUSE_ICON
            } else {
                &PLAY_ICON
            },
            &NEXT[..1],
            &VOL_UP,
        ];

        for (i, rect) in rects.iter().enumerate() {
            let bg = if i == 2 { play_bg } else { pill_bg };
            let fg = if i == 2 {
                if self.snapshot.is_playing {
                    green
                } else {
                    Rgba::new(96, 165, 250, 255).with_alpha(opacity)
                }
            } else {
                value_color
            };
            canvas.fill_rounded_rect(*rect, scale_px(8, dpi) as f32, bg);
            canvas.draw_text(
                labels[i],
                *rect,
                fonts.value.0,
                fg,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );
        }
    }
}
