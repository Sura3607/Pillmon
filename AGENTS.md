# AGENTS.md — Quy tắc & Kiến trúc dự án `pillmon`

## 1. Mục tiêu & Ngữ cảnh

- **pillmon** là ứng dụng theo dõi hệ thống kiểu **Dynamic Island** siêu nhẹ cho Windows 11, viết bằng **Rust + Win32 API thuần**.
- **Vị trí mặc định:** thanh pill nổi ở giữa cạnh trên màn hình (tách riêng logic tính toán vị trí để dễ mở rộng vị trí khác sau này).
- **Trạng thái thu gọn (chạy nền):** hiển thị ngắn gọn `CPU % · RAM % · GPU %`.
- **Trạng thái mở rộng (hover dwell ~0.35s):** rê chuột vào giữ khoảng `0.35s` sẽ bung xuống hiển thị **Top app chiếm RAM nhiều nhất** (gộp theo tên app).
- **Khả năng mở rộng:** thiết kế theo dạng module/panel để sau này dễ gắn thêm widget (Top CPU, mạng, nhiệt độ...) mà không làm ảnh hưởng đến chế độ chạy nền.

## 2. Ưu tiên số 1 (Bắt buộc)

1. **Tối ưu RAM nền là trên hết:** mục tiêu **Private Working Set `< 5 MB`** (lý tưởng `2–4 MB`).
2. **CPU idle `< 0.3%`:** không chạy vòng lặp render/animation liên tục khi đứng yên; chỉ vẽ lại khi số liệu thay đổi hoặc đang có animation.
3. **On-demand tuyệt đối:** chỉ quét danh sách tiến trình (Top RAM) khi người dùng rê chuột mở rộng; ngay khi thu gọn phải dừng quét và giải phóng/thu hồi buffer (shrink/drop) lập tức.
4. **Thân thiện laptop 2 GPU (iGPU + dGPU):** đọc chỉ số GPU qua Windows native API (PDH / D3DKMT) để không đánh thức card rời (dGPU) khi máy chạy nhẹ.
5. **Tự ẩn khi fullscreen:** kiểm tra game/video toàn màn hình bằng `SHQueryUserNotificationState` và tự ẩn pill.

## 3. Tuyệt đối KHÔNG làm (Hard Rules)

- **KHÔNG** dùng Electron, Tauri, WebView2, Qt hay bất kỳ GUI framework nặng nào.
- **KHÔNG** kéo async runtime nặng (`tokio`, `async-std`) khi Win32 timer/thread thuần xử lý được.
- **KHÔNG** poll danh sách tiến trình (process list) khi đang ở trạng thái thu gọn.
- **KHÔNG** cấp phát bộ nhớ lặp đi lặp lại trong vòng lặp tick (tái sử dụng buffer cố định: `String`/`Vec` pre-allocated hoặc stack buffer).
- **KHÔNG** dùng DeskBand (đã bị loại bỏ trên Windows 11) và **KHÔNG** inject DLL vào `explorer.exe`.

## 4. Quy tắc viết code, Cấu trúc thư mục & Release

- **Dependency tối giản:** chỉ dùng `windows` crate chính chủ Microsoft + GDI / Direct2D (không kéo crate thừa).
- **Cấu trúc 3 lớp rõ ràng:**

```text
src/
├── main.rs        # Điểm vào, vòng lặp Win32 message loop & timer
├── metrics/       # Đọc CPU/RAM/GPU nền & collector on-demand (Top RAM gộp theo app)
├── ui/            # Cửa sổ Win32, vẽ (GDI/Direct2D), animation, hover dwell (~0.35s), ẩn fullscreen
└── modules/       # Trait chuẩn cho các panel mở rộng (on_expand, on_collapse, update, render)
```

- **RAII cho `unsafe` Win32:** mọi khối `unsafe` gọi Win32 API phải bọc trong wrapper RAII nhỏ gọn (`impl Drop`) để giải phóng sạch `HANDLE`, `HDC`, `HBITMAP`, `HBRUSH`, `HFONT`, PDH query... (tuyệt đối không leak GDI/Kernel handle).
- **Cấu hình release ưu tiên hiệu năng runtime** (RAM/CPU khi chạy & chơi game quan trọng hơn kích thước file `.exe`; dùng trong `Cargo.toml`):

```toml
[profile.release]
opt-level = 3
lto = true
codegen-units = 1
strip = true
panic = "abort"
```

- **Kiểm chứng hiệu năng:** mọi thay đổi lớn đều phải build bản `--release` và đo lại **Private Working Set** + **CPU idle** thực tế bằng các lệnh trong [docs/COMMANDS.md](./docs/COMMANDS.md) để đảm bảo không vượt ngưỡng (`< 5 MB` RAM, `< 0.3%` CPU idle).
- **Quy ước đặt version (`vX.Y.Z`):**
  - **`X` (số đầu — Major):** big update, thay đổi lớn về kiến trúc hoặc trải nghiệm.
  - **`Y` (số giữa — Minor):** thêm tính năng mới, ý tưởng mới của tác giả, hoặc bản release định kỳ.
  - **`Z` (số cuối — Patch):** hotfix, sửa bug, tối ưu hiệu năng (optimize), hoặc cập nhật tài liệu (doc).
- **Cập nhật tài liệu mỗi phiên bản:**
  - [README.md](./README.md) là **trang giới thiệu (landing page)** trên GitHub (badges, ảnh demo trong `assets/`, Quick Start).
  - [docs/GUIDE.md](./docs/GUIDE.md) là **1 file hướng dẫn chính thức duy nhất** (luôn cập nhật trực tiếp theo bản mới nhất).
  - Tạo file release note chi tiết mới `releases/vX.Y.Z.md`, và thêm 1 dòng tóm tắt kèm link vào danh mục [CHANGELOG.md](./CHANGELOG.md).
