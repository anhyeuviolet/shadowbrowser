<div align="center">

<img src="assets/icon-large.png" width="168" alt="Biểu tượng ShadowBrowser: mũi tên quay ngược thời gian trên ổ đĩa">

# ShadowBrowser

**Lấy lại tệp của bạn, đúng như ngày hôm qua.**

Xem, tìm và khôi phục tệp từ snapshot của Windows (Volume Shadow Copy).<br>
Nhanh, khó crash, chỉ một tệp `.exe`.

[![Release](https://img.shields.io/github/v/release/anhyeuviolet/shadowbrowser?style=for-the-badge&color=FF7A00)](https://github.com/anhyeuviolet/shadowbrowser/releases/latest)
[![License: MIT](https://img.shields.io/badge/license-MIT-1A7F42?style=for-the-badge)](LICENSE)
![Windows](https://img.shields.io/badge/Windows-10%20%7C%2011%20x64-0F5FB8?style=for-the-badge)
![Rust](https://img.shields.io/badge/Rust-2024%20edition-FF7A00?style=for-the-badge&logo=rust&logoColor=white)
![Chỉ đọc](https://img.shields.io/badge/snapshot-ch%E1%BB%89%20%C4%91%E1%BB%8Dc-1A7F42?style=for-the-badge)
![Không dùng mạng](https://img.shields.io/badge/m%E1%BA%A1ng-kh%C3%B4ng%20d%C3%B9ng-5F6670?style=for-the-badge)

[English](README.md) · **Tiếng Việt** · [日本語](README.ja.md)

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="Docs/images/main-vi-dark.png">
  <img src="Docs/images/main-vi-light.png" width="900" alt="Cửa sổ chính: cây thư mục, danh sách tệp và một lần xuất ZIP đã xong">
</picture>

</div>

## ✨ Điểm nổi bật

| | |
|---|---|
| 🕰️ **Đi lại giữa các ngày** | Chuyển sang snapshot cũ hơn hoặc mới hơn mà vẫn ở đúng thư mục đang xem |
| 🔎 **Tìm ở mọi nơi** | Một thư mục, cả thư mục con, hoặc toàn bộ snapshot, chạy nhiều luồng |
| 🎯 **Lọc ngay khi gõ** | Từ khoá, `*.xlsx`, regex, đuôi tệp, cỡ, ngày sửa |
| 📦 **Xuất ra ZIP hoặc thư mục** | Giữ tên tệp mọi ngôn ngữ, đường dẫn dài, ngày giờ. Báo rõ tệp nào bị lỗi |
| 🛡️ **Không lẫn cũ với mới** | Không đi theo liên kết dẫn ra ngoài snapshot, nên tệp hiện tại không thể bị nhầm là tệp cũ |
| 🌗 **Sáng, tối, hai ngôn ngữ** | Giao diện tiếng Việt và tiếng Anh |

> [!TIP]
> Không cần gõ dấu. Gõ `bao cao` tìm ra **Báo cáo**; gõ `báo cáo` thì chỉ tìm đúng chữ có dấu đó.

## 🚀 Bắt đầu nhanh

1. Tải **[shadowbrowser.exe](https://github.com/anhyeuviolet/shadowbrowser/releases/latest)** về rồi mở. Windows hỏi quyền quản trị, vì chỉ quản trị viên mới được xem snapshot.
2. Chọn ổ đĩa và ngày giờ ở thanh phía trên.
3. Chọn các tệp cần lấy rồi bấm **Xuất ZIP** hoặc **Xuất ra thư mục**.

Chỉ cần đúng một tệp đó: không cài đặt, không cần .NET, không chạy dịch vụ ngầm, không chiếm chữ cái ổ đĩa.

> [!IMPORTANT]
> Chương trình chưa có chữ ký số, nên SmartScreen có thể hiện *Windows protected your PC*. Bấm **More info** → **Run anyway**. Bạn có thể đối chiếu tệp với `SHA256SUMS.txt` ở trang phát hành.

> [!NOTE]
> Danh sách ngày giờ trống? Ổ đó chưa có snapshot. Hãy bật *System Protection*, hoặc đặt lịch *Shadow Copies* trên Windows Server.

<div align="center">
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="Docs/images/search-vi-dark.png">
  <img src="Docs/images/search-vi-light.png" width="820" alt="Tìm trong toàn bộ snapshot, thanh bộ lọc đang mở">
</picture>
</div>

## ⚡ Tốc độ

Đo trên một thư mục có **100.000 tệp** (Core i9-14900KF, bản release, chưa tính thời gian vẽ của GPU):

| Thao tác | Thời gian |
|---|---|
| Mở thư mục | **0,32 giây**, cửa sổ vẫn phản hồi |
| Cuộn, mức 99% | **0,9 ms** mỗi khung hình |
| Lọc theo chữ | **10 ms** |

## 🔄 Vì sao cần chương trình mới?

ShadowBrowser thay cho ShadowExplorer 0.9, bản build cuối từ năm 2013.

| | ShadowExplorer 0.9 | ShadowBrowser |
|---|:---:|:---:|
| Đọc snapshot qua | một chữ cái ổ đĩa mượn tạm | đường dẫn thiết bị, không phải gắn gì |
| Snapshot bị xoá khi đang mở | lỗi không được xử lý | báo cho bạn, rồi chọn ngày khác |
| Đọc đĩa | trên luồng giao diện | chạy nền |
| Lọc và tìm kiếm | – | ✅ |
| Xuất ZIP | – | ✅ |
| Junction | đi theo ra ổ đang chạy | bỏ qua và ghi vào báo cáo |
| Kiểu xem icon, danh sách | ✅ | sẽ làm sau |

Bản phân tích đầy đủ nằm trong [Docs](Docs/phan-tich-shadowexplorer-0.9.md).

## ⌨️ Phím tắt

| Phím | Việc | Phím | Việc |
|---|---|---|---|
| <kbd>Ctrl</kbd>+<kbd>F</kbd> | Tới ô tìm | <kbd>Alt</kbd>+<kbd>←</kbd> / <kbd>→</kbd> | Lùi / tiến |
| <kbd>Ctrl</kbd>+<kbd>A</kbd> | Chọn hết | <kbd>Backspace</kbd> | Thư mục cha |
| <kbd>Enter</kbd> | Mở thư mục | <kbd>F5</kbd> | Đọc lại |
| <kbd>Esc</kbd> | Xoá bộ lọc | | |

## 🧩 Cách hoạt động

```mermaid
flowchart LR
    W[WMI<br>Win32_ShadowCopy] -->|ngày giờ, thiết bị| V(vss)
    D[(Snapshot<br>chỉ đọc)] --> F(fsread)
    V --> U{{Cửa sổ}}
    F --> S(search) --> U
    F --> U
    F --> E(export)
    U -->|mục đã chọn| E
    E --> Z[ZIP / thư mục]
```

Mọi thao tác đĩa chạy ở luồng nền. Kết quả tới muộn của thư mục hoặc ngày cũ bị bỏ đi.

<details>
<summary><b>🛠️ Build và kiểm thử</b></summary>

<br>

Cần Rust (bộ công cụ MSVC). Chạy test thì cần thêm Python trong `PATH`.

```sh
cargo build --release        # target\release\shadowbrowser.exe
bash tools/test.sh           # toàn bộ test thường
cargo test --release --lib c8_ -- --ignored --nocapture   # tốc độ, 100.000 tệp
cargo test --release --test export c3_big -- --ignored    # ZIP có tệp trên 4 GB
```

Kiểm với snapshot thật, chạy trong cửa sổ có quyền quản trị:

```sh
shadowbrowser.exe --self-test --out ketqua.txt
```

Lệnh này tạo một snapshot, thử duyệt, tìm và xuất trên đó, rồi xoá đúng snapshot vừa tạo. Nó từ chối chạy trên ổ đã có snapshot, vì tạo thêm có thể khiến Windows xoá bản cũ nhất. Khi đó dùng `--work <thư mục trên ổ khác>`, hoặc `--allow-existing` nếu bạn chấp nhận.

`python tools/release.py` (cần `pefile`) build và kiểm các tệp phát hành, đặt trong `dist/`.

Khi phát triển, đặt `SHADOWBROWSER_AS_INVOKER=1` lúc build để mở cửa sổ mà không bị hỏi quyền quản trị.

</details>

<details>
<summary><b>❓ Nên biết</b></summary>

<br>

- **Xuất vào chính ổ có snapshot** có thể chiếm hết chỗ của chúng, và Windows có thể xoá các bản cũ. Chương trình có cảnh báo.
- **Snapshot biến mất khi đang xuất ZIP:** phần đã lưu được giữ lại thành `tên (incomplete).zip`. Tệp ZIP cũ cùng tên không bị đụng tới.
- **Máy không có Direct3D 12?** Chương trình tự chuyển sang OpenGL, hoặc bạn mở với `--opengl`.
- **Chưa thử:** Windows Server, Remote Desktop, xuất ra ổ mạng.
- Cài đặt và nhật ký nằm ở `%LOCALAPPDATA%\ShadowBrowser\`.

</details>

## 📄 Giấy phép

[MIT](LICENSE) © 2026 Kenny Nguyen. Giấy phép của các thư viện nằm trong chương trình có ở tệp `THIRD-PARTY-LICENSES.txt` tại trang phát hành.
