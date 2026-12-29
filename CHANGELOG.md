# Changelog

> **Convention:** `CHANGELOG.md` maintains a compact **version index & links**. Detailed release notes for every version live in individual files inside [`releases/`](./releases/).  
> **Versioning:** `MAJOR` = big updates · `MINOR` = new features / user ideas / periodic releases · `PATCH` = hotfixes, bug fixes, optimizations, and docs.  
> Overview: [README.md](./README.md) · Official User Guide: [docs/GUIDE.md](./docs/GUIDE.md)

## [Unreleased]

*(No unreleased changes yet.)*

## Releases

| Version | Date | Highlights | Idle RAM / CPU | Release Notes |
| --- | --- | --- | :---: | --- |
| **`v0.2.1`** | `2026-12-30` | Native Windows System Tray icon (`Shell_NotifyIconW`, lazy-loaded `shell32.dll`, Explorer restart recovery) + `Ẩn/Hiện pill` menu item | `0.33 MB` / `0.009%` | [releases/v0.2.1.md](./releases/v0.2.1.md) |
| **`v0.2.0`** | `2026-12-29` | Inno Setup per-user installer, `Start with Windows` toggle, on-demand WinHTTP + BCrypt SHA-256 updater, automated tag release CD | `0.32 MB` / `0.026%` | [releases/v0.2.0.md](./releases/v0.2.0.md) |
| **`v0.1.2`** | `2026-12-29` | Embedded multi-res app icon (`assets/pillmon.ico`), PE `VERSIONINFO`, and Win32 `WNDCLASSW.hIcon` via zero-dependency `build.rs` | `0.33 MB` / `0.04%` | [releases/v0.1.2.md](./releases/v0.1.2.md) |
| **`v0.1.1`** | `2026-12-29` | Optimization-only: `opt-level = 3`, `BelowNormal` + EcoQoS, `SetCoalescableTimer`, borderless fullscreen fast path, `NtQuerySystemInformation`, `PillCache`/SWAR, `20` DLLs, `2.5 MB` RAM watchdog | `0.35 MB` / `0.02%` | [releases/v0.1.1.md](./releases/v0.1.1.md) |
| **`v0.1.0`** | `2026-12-29` | 6 on-demand modules (`RAM`, `CPU`, `NET`, `PORT`, `PLAY`, `FOCUS`), multi-monitor + portrait-aware 12-zone snap, 6 global hotkeys, zero-alloc rendering | `0.33 MB` / `0.03%` | [releases/v0.1.0.md](./releases/v0.1.0.md) |
