# pillmon — Official User Guide

> **Current version:** `v0.2.1`  
> ← Overview: [README.md](../README.md) · Version index: [CHANGELOG.md](../CHANGELOG.md) · Latest release notes: [v0.2.1](../releases/v0.2.1.md) · Developer commands: [COMMANDS.md](./COMMANDS.md)

This file (`docs/GUIDE.md`) is the **single official living guide** for `pillmon` and is always updated in place to match the latest version.

---

## 1. Verified Performance (`v0.2.1`)

| Metric | Measured (`--release`, idle) | Target |
| --- | --- | --- |
| Executable size | `687.5 KB` (`opt-level = 3`, icon + updater + tray) | `<= 800 KB` |
| **Private Working Set** | **`0.33 MB`** (`340 KB`, `0 KB` drift) | `< 5 MB` |
| Handles / Threads / GDI | **`136` / `4` / `17`** (`0` drift) | Zero leaks |
| **Idle CPU** | **`0.009%`** (`BelowNormal` + EcoQoS) | `< 0.3%` |
| Loaded DLLs (idle) | **`25`** (`winhttp`/`bcrypt`/`iphlpapi`/`psapi`: `False`) | `<= 32` |
| Unit tests | **`25/25 passed`** (`0.32s`) | 100% |

> **Gaming-safe & anti-RAM-creep safeguards:** `pillmon` runs at `BELOW_NORMAL_PRIORITY_CLASS` with Windows 11 EcoQoS (E-core preference) and `SetCoalescableTimer` background ticks. While idle and collapsed, a built-in watchdog checks self Private Working Set every `60s` against a `2.5 MB` soft ceiling and trims every `5 min`. Process scans use single-syscall `NtQuerySystemInformation` with an `8 MB` hint cap.

---

## 2. Install, Startup, Updates & Build

**Recommended (Installer, no Admin required):**
1. Download `pillmon-setup-vX.Y.Z-x86_64-windows.exe` from [GitHub Releases](https://github.com/Sura3607/Pillmon/releases/latest).
2. Run it to install per-user to `%LOCALAPPDATA%\Programs\pillmon\`, with optional Start Menu / Desktop shortcut and **Khởi động cùng Windows** (`HKCU\Software\Microsoft\Windows\CurrentVersion\Run`).
3. To check for updates later, right-click the pill or System Tray icon → **`Kiểm tra cập nhật (vX.Y.Z)`**. Updates are strictly on-demand, downloaded over HTTPS via lazy-loaded `winhttp.dll`, verified against `SHA256SUMS.txt` via `bcrypt.dll`, and applied cleanly (silent Inno Setup upgrade or atomic portable replace).
4. **System Tray icon (`^` area):** Left-click to toggle pill visibility (`Hiện pill` / `Ẩn pill`), right-click to open the full menu. Automatically recovers if Explorer restarts.

**Build from source:**

**Requirements:** Windows 10/11 (x64) and Rust toolchain. The `x86_64-pc-windows-gnu` target uses `-C link-self-contained=yes` configured in `.cargo/config.toml` so `cargo test` runs cleanly.

```powershell
# Stop any running instance, build release binary, and launch
Stop-Process -Name pillmon -ErrorAction SilentlyContinue
cargo build --release
Start-Process .\target\release\pillmon.exe
```

Verify formatting, linting, and unit tests:

```powershell
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test -- --nocapture
```

See [COMMANDS.md](./COMMANDS.md) for RAM/CPU benchmark commands.

> Only a single instance of `pillmon.exe` runs at a time, enforced by the `Local\PillmonSingleInstance` named mutex.

---

## 3. Modules Reference (6 Tabs)

When collapsed, the pill displays `CPU % · RAM % · GPU %` with subtle color thresholds (**amber** at `>= 70%`, **coral red** at `>= 85%`). Expanding reveals a 6-tab bar:

| Tab | Module | Features | On-Demand Behavior |
| --- | --- | --- | --- |
| `RAM` | **Top RAM** | Top 5 apps grouped by executable name, `X.X / Y.Y GB` total, safe 2-step **`[×]` → `[Kill]`** (`2.5s` confirmation window). | Scans only when expanded; drops buffers to capacity `0` on collapse. |
| `CPU` | **Top CPU** | Top 5 CPU consumers via `GetProcessTimes` delta (fast `450ms` first sample), safe 2-step **`[×]` → `[Kill]`**. | Scans only when expanded; resets `prev_times` to capacity `0` on collapse. |
| `NET` | **Network Speed** | Live `↓ Download` / `↑ Upload` rates (`GetIfTable2`), 24-bar sparkline, session totals + **`[Reset]`** button. | Samples only when expanded; resets baseline on collapse to prevent spikes. |
| `PORT` | **Dev Ports Radar** | TCP listening ports across **IPv4 + IPv6** (`GetExtendedTcpTable`), filters Windows system noise (`svchost`, `lsass`, etc.), **`[Dev]` / `[All]`** toggle, **`[↻]`** refresh, **`[Open]`** (`http://localhost:<port>`), and safe 2-step **`[×]` → `[Kill]`**. | Scans only when expanded; drops buffers to capacity `0` on collapse. |
| `PLAY` | **Now Playing (SMTC)** | Reads active media sessions (Spotify, Chrome, Edge, VLC, etc.) via WinRT SMTC on a short-lived MTA thread with `SendInput` fallback. Includes mini equalizer and **`[-]` `[|◀]` `[▶/❚❚]` `[▶|]` `[+]`** controls. | Queries only on expand, periodic open refresh, or user action. |
| `FOCUS` | **Focus & Caffeine** | Pomodoro countdown (`25m` / `50m` / `5m`, `Start/Pause`, `Reset`, completion beep) + **Caffeine** (`SetThreadExecutionState` keep-awake, automatically restored on exit). Shows compact **`MM:SS`** / **`DONE`** / **`AWAKE`** badge on the collapsed pill when active. | Zero heap allocations; shares the existing 1-second timer. |

---

## 4. Multi-Monitor Drag & Portrait Auto-Snap

![Multi-monitor drag and portrait-aware auto-snap](../assets/multimonitor-snap.png)

- **Drag freely:** Hold left mouse button and drag `> 4px` across any number of monitors (including negative-X/Y coordinates and mixed DPIs). Never steals window focus (`MA_NOACTIVATE`).
- **12 taskbar-safe anchors (`rcWork`):**
  - Top edge: `TopLeft`, `TopCenter`, `TopRight`
  - Bottom edge: `BottomLeft`, `BottomCenter`, `BottomRight`
  - Side edges: `LeftTop/Center/Bottom`, `RightTop/Center/Bottom`
- **Portrait monitor optimization (`height > width`, e.g. 23.8" `1080×1920`):**
  - Landscape monitors place side anchors at **`25% / 50% / 75%`**.
  - Portrait monitors automatically place side anchors at **`20% / 50% / 80%`** to reduce top/bottom dead space.
  - Snap scoring uses aspect-ratio-normalized integer distance `(dx/W)² + (dy/H)²` so dragging near a narrow portrait bezel snaps accurately to side anchors.
- **Auto vertical side pill (`56×116` logical px):** Docking to a left or right edge automatically switches to a stacked vertical layout (toggleable in the right-click menu).
- **Magnetic glide & edge preview:** While dragging, a glowing blue edge bar previews the nearest anchor; releasing glides smoothly via `ease_out_cubic` (`160ms`).
- **Per-monitor fullscreen auto-hide:** Fast-paths DX12/Vulkan borderless fullscreen games and F11 video directly via `user32.dll` (`WS_CAPTION`/`WS_THICKFRAME` check), then lazy-loads `SHQueryUserNotificationState` when needed — hiding only on the monitor occupied by the fullscreen app and releasing hidden canvas buffers immediately.

---

## 5. Global Hotkeys & Mouse Controls

### Global Hotkeys (`RegisterHotKey` — `0%` idle CPU)

| Shortcut | Action |
| --- | --- |
| `Win + Alt + M` | Jump pill to the monitor currently containing the cursor |
| `Win + Alt + P` | Expand / Pin / Collapse panel |
| `Win + Alt + H` | Quick hide / show pill |
| `Win + Alt + Space` | Global Play / Pause media |
| `Win + Alt + ]` | Cycle to next module and expand |
| `Win + Alt + C` | Toggle **Caffeine** (keep display and PC awake) |

### Mouse Gestures

| Gesture | Behavior |
| --- | --- |
| **Hover dwell (`0.35s`)** | Peek open (leaving auto-collapses and frees RAM) |
| **Left-click top bar** | Expand & **Pin open** / Unpin & collapse |
| **Left-click tab or button** | Switch module or trigger action (`Open`, `Kill`, `Play`, `Reset`, `Caffeine`) |
| **Scroll wheel (`WM_MOUSEWHEEL`)** | Cycle through all 6 modules (even when collapsed) |
| **Middle-click (`WM_MBUTTONUP`)** | Global Play / Pause media |
| **Left-drag (`> 4px`)** | Move across monitors and snap into 1 of 12 anchors |
| **Right-click** | Context menu: `Module`, `Quick Position (12)`, `Vertical on Sides`, `Lock Position`, `Shortcuts`, `Exit` |

---

## 6. Configuration (`config.ini`)

Saved automatically at `%LOCALAPPDATA%\pillmon\config.ini`:

```ini
anchor=top_center          # top_left/center/right | left_top/center/bottom | right_top/center/bottom | bottom_left/center/right
monitor_x=960              # Center X of the anchored monitor
monitor_y=520              # Center Y of the anchored monitor
has_monitor=1              # 1 = restore monitor_x/y, 0 = primary monitor
vertical_on_sides=1        # 1 = auto vertical pill on left/right edges
locked=0                   # 1 = lock position to prevent accidental drags
active_module=0            # 0=RAM, 1=CPU, 2=NET, 3=PORT, 4=PLAY, 5=FOCUS
```

---

## 7. Architecture

```text
src/
├── main.rs                # Per-Monitor DPI v2, ImmDisableIME, single-instance mutex
├── metrics/
│   ├── cpu.rs             # GetSystemTimes delta
│   ├── ram.rs             # GlobalMemoryStatusEx
│   ├── gpu.rs             # D3DKMT (gdi32.dll) — avoids waking sleeping dGPUs
│   ├── processes.rs       # Top RAM, CpuProcessTracker, safe terminate helpers
│   ├── ports.rs           # IPv4/IPv6 TCP listeners (GetExtendedTcpTable)
│   ├── net.rs             # Network throughput (GetIfTable2)
│   └── media.rs           # Windows SMTC bridge (MTA worker + SendInput fallback)
├── modules/               # PanelModule trait + 6 modules (top_ram, top_cpu, network, dev_ports, now_playing, focus)
└── ui/
    ├── canvas.rs          # DIBSection + SDF rounded pill + bitshift blending
    ├── layout.rs          # 12 anchors, portrait awareness, normalized snap, config.ini
    ├── win32_raii.rs      # RAII wrappers for HANDLE/HDC/HBITMAP/HFONT/HMENU
    └── window.rs          # Win32 message loop, drag/snap, tabs, pin mode, 6 hotkeys
```

---

## 8. Troubleshooting

- **Safe Kill does nothing:** Elevated/system processes require running `pillmon` with matching privileges; PID `0`, PID `4`, and `pillmon` itself are always protected.
- **No media track shown:** Ensure the player supports Windows SMTC (Spotify, Chrome, Edge, Firefox, VLC). Hardware media key fallback still works via `Win+Alt+Space` or middle-click.
- **SmartScreen warning:** Compile locally from source with `cargo build --release` (see [COMMANDS.md](./COMMANDS.md)).
