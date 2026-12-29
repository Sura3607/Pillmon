# pillmon — Tài liệu Hướng dẫn Chính thức (Guide)

> **Phiên bản hiện tại:** `v0.1.0`  
> ← Trang giới thiệu: [README.md](../README.md) · Danh mục phiên bản: [CHANGELOG.md](../CHANGELOG.md) · Release note mới nhất: [v0.1.0](../releases/v0.1.0.md) · Sổ tay lệnh: [COMMANDS.md](./COMMANDS.md)

**pillmon** là ứng dụng theo dõi hệ thống kiểu **Dynamic Island** siêu nhẹ cho Windows 11, viết bằng **Rust + Win32 API thuần** — không Electron, không WebView2, không `tokio`, thân thiện với laptop 2 GPU (iGPU + dGPU).

> File `docs/GUIDE.md` là **tài liệu hướng dẫn chính thức duy nhất**, luôn được cập nhật trực tiếp theo phiên bản mới nhất.

---

## 1. Chỉ số hiệu năng hiện tại (`v0.1.0`)

| Chỉ số | Thực tế (`--release`) | Ngưỡng mục tiêu |
| --- | --- | --- |
| Dung lượng `.exe` | **`361.5 KB`** (`370,176 B`) | Nhỏ gọn |
| **Private Working Set** | **`0.33 MB`** | `< 5 MB` |
| Working Set / Private Mem | `1.20 MB` / `1.63 MB` | — |
| Handles / Threads | `100` / `4` | Không leak |
| **CPU idle (5s)** | **`0.03%`** | `< 0.3%` |
| `shcore.dll` loaded | `False` (`23` DLL) | Tối thiểu |
| Unit tests | **`13/13 passed`** (`0.31s`) | Pass 100% |

---

## 2. Cài đặt, Build & Chạy nhanh

Yêu cầu: Windows 10/11 + Rust toolchain (`x86_64-pc-windows-gnu` đã cấu hình sẵn `-C link-self-contained=yes` trong `.cargo/config.toml`).

```powershell
# Tắt bản cũ (nếu đang chạy) → Build release → Chạy nền
Stop-Process -Name pillmon -ErrorAction SilentlyContinue
cargo build --release
Start-Process .\target\release\pillmon.exe
```

Kiểm tra code & chạy toàn bộ unit test:

```powershell
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test -- --nocapture
```

Xem thêm các lệnh benchmark RAM/CPU chi tiết tại [COMMANDS.md](./COMMANDS.md).

> Chỉ một instance `pillmon.exe` được phép chạy tại một thời điểm (bảo vệ bằng `Local\PillmonSingleInstance` mutex).

---

## 3. Hướng dẫn 6 Module (trên thanh Tab)

Khi thu gọn, pill hiển thị gọn `CPU % · RAM % · GPU %` (tự đổi màu **vàng** khi `>= 70%`, **đỏ coral** khi `>= 85%`). Khi bung xuống, thanh tab phía trên cho phép chuyển nhanh giữa **6 module**:

| Tab | Module | Chức năng chính | Hành vi on-demand |
| --- | --- | --- | --- |
| `RAM` | **Top RAM** | Top 5 app ngốn RAM (gộp theo tên), hiện `X.X / Y.Y GB` và nút **`[×]` → `[Kill]`** xác nhận 2 bước (`2.5s`). | Chỉ quét khi bung; thu gọn xả buffer về capacity `0`. |
| `CPU` | **Top CPU** | Top 5 app ngốn CPU (đo delta `GetProcessTimes`, lần đầu `450ms`), nút **`[×]` → `[Kill]`** 2 bước. | Chỉ quét khi bung; thu gọn xả sạch `prev_times` về `0`. |
| `NET` | **Network Speed** | Tốc độ `↓ Download` / `↑ Upload` (`GetIfTable2`), biểu đồ **sparkline 24 cột**, tổng `Session` + nút **`[Reset]`**. | Chỉ đọc khi bung; reset baseline khi đóng để tránh gai số liệu. |
| `PORT` | **Dev Ports Radar** | Quét TCP listening **IPv4 + IPv6** (`GetExtendedTcpTable`), lọc bỏ noise Windows (`svchost`, `lsass`...), nút **`[Dev]` / `[All]`**, **`[↻]`** làm mới, **`[Open]`** mở `http://localhost:<port>`, và **`[×]` → `[Kill]`** tắt PID treo. | Quét on-demand; thu gọn xả buffer về `0`. |
| `PLAY` | **Now Playing (SMTC)** | Hiển thị bài hát/video đang phát từ Spotify, Chrome, Edge, VLC... (WinRT SMTC trên MTA thread không chặn UI, fallback `SendInput` media key), equalizer mini + cụm nút **`[-]` `[|◀]` `[▶/❚❚]` `[▶|]` `[+]`**. | Chỉ query khi mở hoặc nhận event cập nhật. |
| `FOCUS` | **Focus & Caffeine** | Đồng hồ Pomodoro (`25m` / `50m` / `5m`, `Start/Pause`, `Reset`, báo beep khi xong) + nút **Caffeine** (`SetThreadExecutionState` giữ sáng màn hình, tự trả trạng thái khi thoát). Khi đang chạy hoặc bật Caffeine, pill thu gọn hiện badge **`MM:SS`** / **`DONE`** / **`AWAKE`**. | 0 cấp phát heap; dùng chung timer 1s. |

---

## 4. Kéo thả đa màn hình & Tự căn (Auto-Snap 12 vị trí)

![Sơ đồ kéo thả đa màn hình & tự căn 12 vị trí](../assets/demo-multimonitor.png)

- **Kéo thả tự do:** Nhấn giữ chuột trái trên thân pill và kéo `> 4px` sang bất kỳ màn hình nào (hỗ trợ màn tọa độ âm bên trái/trên và DPI khác nhau). Thao tác không cướp focus (`MA_NOACTIVATE`).
- **12 điểm neo nam châm (tránh Taskbar qua `rcWork`):**
  - Cạnh trên: `TopLeft`, `TopCenter`, `TopRight`
  - Cạnh dưới: `BottomLeft`, `BottomCenter`, `BottomRight`
  - Cạnh trái/phải: `LeftTop/Center/Bottom`, `RightTop/Center/Bottom`
- **Tối ưu cho màn dọc (Portrait, ví dụ 23.8" `1080×1920`):**
  - Màn **ngang** đặt 3 neo cạnh bên ở mốc **`25% / 50% / 75%`**.
  - Màn **dọc** (`height > width`) tự động đổi sang mốc **`20% / 50% / 80%`** để bám sát mép trên/dưới hơn.
  - Khoảng cách hít chuẩn hóa theo tỷ lệ màn hình `(dx/W)² + (dy/H)²` giúp kéo dọc cạnh màn hẹp không bị hút nhầm lên góc trên/dưới.
- **Tự thu gọn dọc (`56×116` logical px):** Khi hít vào cạnh trái/phải, pill tự chuyển sang dạng dọc xếp chồng `CPU / RAM / GPU`. Có thể bật/tắt trong menu chuột phải.
- **Đèn dẫn hướng khi kéo:** Cạnh gần nhất của pill sáng xanh dương báo trước vị trí sẽ hít vào; thả chuột ra pill trượt mượt về neo (`ease_out_cubic`, `160ms`).
- **Fullscreen thông minh theo màn hình:** Chỉ tự ẩn pill khi ứng dụng toàn màn hình (`SHQueryUserNotificationState`) nằm trên **cùng màn hình** với pill.

---

## 5. Phím tắt toàn cục & Thao tác chuột

### Phím tắt toàn cục (`RegisterHotKey` — `0%` CPU idle)

| Phím tắt | Chức năng |
| --- | --- |
| `Win + Alt + M` | Nhảy pill ngay sang màn hình đang có con trỏ chuột |
| `Win + Alt + P` | Bung / Ghim / Thu gọn pill |
| `Win + Alt + H` | Ẩn / Hiện nhanh pill |
| `Win + Alt + Space` | Play / Pause media toàn cục |
| `Win + Alt + ]` | Chuyển sang module kế tiếp và mở |
| `Win + Alt + C` | Bật / tắt **Caffeine** (giữ sáng màn hình) |

### Thao tác chuột

| Thao tác | Hành vi |
| --- | --- |
| **Hover giữ `0.35s`** | Bung nhanh để **Peek** (rời chuột tự thu gọn & xả RAM) |
| **Click trái thanh trên** | Bung & **Ghim (Pin)** / Bỏ ghim & đóng |
| **Click trái thanh tab / nút** | Chuyển module hoặc kích hoạt nút (`Open`, `Kill`, `Play`, `Reset`, `Caffeine`...) |
| **Cuộn chuột (`WM_MOUSEWHEEL`)** | Chuyển nhanh qua lại giữa 6 module (ngay cả khi đang thu gọn) |
| **Click giữa (`WM_MBUTTONUP`)** | Play / Pause media toàn cục |
| **Kéo giữ `> 4px`** | Di chuyển giữa các màn hình & tự hít vào 1 trong 12 vị trí |
| **Click phải** | Menu nhanh: `Module`, `Vị trí nhanh (12)`, `Thu gọn dọc ở cạnh bên`, `Khóa vị trí`, `Phím tắt`, `Thoát` |

---

## 6. Tệp cấu hình (`config.ini`)

Tự động lưu tại `%LOCALAPPDATA%\pillmon\config.ini`:

```ini
anchor=top_center          # top_left/center/right | left_top/center/bottom | right_top/center/bottom | bottom_left/center/right
monitor_x=960              # Tọa độ tâm màn hình đang neo
monitor_y=520
has_monitor=1              # 1 = dùng monitor_x/y đã lưu, 0 = màn chính
vertical_on_sides=1        # 1 = thu gọn dọc ở cạnh trái/phải
locked=0                   # 1 = khóa không cho kéo nhầm
active_module=0            # 0=RAM, 1=CPU, 2=NET, 3=PORT, 4=PLAY, 5=FOCUS
```

---

## 7. Cấu trúc mã nguồn

```text
src/
├── main.rs                # DPI Per-Monitor v2, ImmDisableIME, Single-Instance mutex
├── metrics/
│   ├── cpu.rs             # GetSystemTimes delta
│   ├── ram.rs             # GlobalMemoryStatusEx
│   ├── gpu.rs             # D3DKMT (gdi32.dll) không đánh thức dGPU
│   ├── processes.rs       # Top RAM, CpuProcessTracker, terminate_pid/app
│   ├── ports.rs           # Dev Ports TCP IPv4/IPv6 (GetExtendedTcpTable)
│   ├── net.rs             # Network throughput (GetIfTable2)
│   └── media.rs           # Windows SMTC bridge (MTA worker + SendInput fallback)
├── modules/               # Trait PanelModule + 6 module (top_ram, top_cpu, network, dev_ports, now_playing, focus)
└── ui/
    ├── canvas.rs          # DIBSection + SDF rounded pill + bitshift blending
    ├── layout.rs          # 12 anchor, portrait awareness, normalized snap, config.ini
    ├── win32_raii.rs      # RAII wrappers cho HANDLE/HDC/HBITMAP/HFONT/HMENU
    └── window.rs          # Message loop, drag/snap, tab bar, pin mode, 6 hotkeys
```
