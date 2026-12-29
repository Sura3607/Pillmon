<div align="center">

# pillmon

**Ultra-lightweight Dynamic Island system monitor for Windows 11**  
Built with **pure Rust + Win32 API** — no Electron, no WebView2, no heavy runtime.

<p>
  <img src="https://img.shields.io/badge/version-v0.1.0-3b82f6?style=flat-square" alt="Version v0.1.0" />
  <img src="https://img.shields.io/badge/Private%20RAM-0.33%20MB-10b981?style=flat-square" alt="Private RAM 0.33 MB" />
  <img src="https://img.shields.io/badge/CPU%20Idle-0.03%25-10b981?style=flat-square" alt="CPU Idle 0.03%" />
  <img src="https://img.shields.io/badge/Binary-361.5%20KB-6366f1?style=flat-square" alt="Binary 361.5 KB" />
  <img src="https://img.shields.io/badge/License-MIT-f59e0b?style=flat-square" alt="MIT License" />
</p>

<p>
  <img src="https://img.shields.io/badge/Rust-000000?style=flat-square&logo=rust&logoColor=white" alt="Rust" />
  <img src="https://img.shields.io/badge/Win32%20API-0078D6?style=flat-square&logo=windows&logoColor=white" alt="Win32 API" />
  <img src="https://img.shields.io/badge/GDI%20%2F%20DIBSection-1f2937?style=flat-square" alt="GDI / DIBSection" />
  <img src="https://img.shields.io/badge/Windows%2011-0078D4?style=flat-square&logo=windows11&logoColor=white" alt="Windows 11" />
  <img src="https://img.shields.io/badge/Zero%20WebView-10b981?style=flat-square" alt="Zero WebView" />
</p>

**[Hướng dẫn sử dụng (Guide)](./docs/GUIDE.md)** · **[Nhật ký phiên bản (Changelog)](./CHANGELOG.md)** · **[Release Notes v0.1.0](./releases/v0.1.0.md)** · **[Sổ tay lệnh](./docs/COMMANDS.md)**

</div>

---

<p align="center">
  <img src="./assets/demo-multimonitor.png" alt="pillmon multi-monitor drag and auto-snap preview" width="100%" />
</p>

## Điểm nổi bật

- **Siêu nhẹ đúng nghĩa:** `0.33 MB` Private Working Set, `0.03%` CPU idle, file thực thi duy nhất `361.5 KB`.
- **On-demand tuyệt đối:** Chỉ quét tiến trình / port / mạng khi bạn mở rộng; thu gọn là dừng quét và xả sạch buffer về `0`.
- **Thân thiện laptop 2 GPU:** Đọc GPU trực tiếp qua `D3DKMT` (`gdi32.dll`), không đánh thức card rời (dGPU) khi máy chạy nhẹ.
- **Đa màn hình & màn dọc:** Kéo thả mượt giữa 3+ màn hình (kể cả tọa độ âm và màn dọc `1080×1920`), tự hít vào 12 vị trí và tự thu gọn dọc ở cạnh trái/phải.
- **Không cướp focus & tự ẩn fullscreen:** Chỉ ẩn khi game/video toàn màn hình nằm trên cùng màn hình với pill.

| Chỉ số (`--release`) | `pillmon v0.1.0` | Ngưỡng mục tiêu |
| --- | :---: | :---: |
| Dung lượng `.exe` | **`361.5 KB`** | Nhỏ gọn |
| **Private Working Set** | **`0.33 MB`** | `< 5 MB` |
| **CPU idle (5s)** | **`0.03%`** | `< 0.3%` |
| `shcore.dll` loaded | `False` (`23` DLL) | Tối thiểu |
| Unit tests | **`13/13 passed`** | 100% |

---

## Tính năng chính (`v0.1.0`)

- **6 Module trong thanh Tab:** `Top RAM` · `Top CPU` · `Network Speed` (sparkline 24 cột) · `Dev Ports Radar` (IPv4/IPv6 + Open localhost + Safe Kill) · `Now Playing` (Windows SMTC + media keys) · `Focus Pomodoro & Caffeine` (giữ sáng màn hình).
- **6 Phím tắt toàn cục (`0%` CPU idle):** `Win+Alt+M` (nhảy màn hình có chuột), `Win+Alt+P` (ghim/đóng), `Win+Alt+H` (ẩn/hiện), `Win+Alt+Space` (Play/Pause), `Win+Alt+]` (đổi module), `Win+Alt+C` (Caffeine).
- **Tương tác tự nhiên:** Hover `0.35s` để *Peek*, click trái để *Ghim*, cuộn chuột để đổi module, kéo thả `> 4px` để tự căn 12 vị trí.

> Xem hướng dẫn sử dụng chi tiết, cấu hình `config.ini` và bảng phím tắt đầy đủ tại **[docs/GUIDE.md](./docs/GUIDE.md)**.

---

## Hình ảnh Demo (Showcase)

| 4 Module mở rộng (Concept) | Hệ thống tương tác & cử chỉ |
| :---: | :---: |
| <img src="./assets/demo-modules.jpg" alt="pillmon expanded modules showcase" width="100%" /> | <img src="./assets/demo-gestures.png" alt="pillmon interaction gestures" width="100%" /> |

<p align="center">
  <img src="./assets/demo-live-activities.png" alt="pillmon compact live activity states" width="90%" />
</p>

> *Ghi chú: Bộ ảnh hiện tại là ảnh demo/concept minh họa bố cục; có thể thay thế trực tiếp bằng ảnh chụp màn hình thật trong thư mục [`assets/`](./assets/).*

---

## Quick Start

```powershell
git clone https://github.com/Sura3607/Pillmon.git
cd Pillmon
cargo build --release
Start-Process .\target\release\pillmon.exe
```

---

## Tài liệu

| Tài liệu | Mục đích |
| --- | --- |
| [docs/GUIDE.md](./docs/GUIDE.md) | **Hướng dẫn chính thức duy nhất** (luôn cập nhật theo bản mới nhất) |
| [CHANGELOG.md](./CHANGELOG.md) | Danh mục tóm tắt các phiên bản & đường dẫn release notes |
| [releases/v0.1.0.md](./releases/v0.1.0.md) | Release notes chi tiết của `v0.1.0` |
| [docs/COMMANDS.md](./docs/COMMANDS.md) | Sổ tay lệnh PowerShell: check, test, build & benchmark RAM/CPU |
| [AGENTS.md](./AGENTS.md) | Quy tắc kiến trúc & tiêu chí tối ưu cho contributor / AI |

---

## License

Phát hành theo giấy phép [MIT](./LICENSE) © 2026 [Sura3607](https://github.com/Sura3607).
