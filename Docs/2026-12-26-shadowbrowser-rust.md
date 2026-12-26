---
task: shadowbrowser-rust
date: 2026-12-26
status: passed
approval: approved
approval_ref: D-261226-PHAT-HANH
---

# Việc nhẹ · Viết lại ShadowExplorer bằng Rust

**Kết quả.** Bản Rust đã chạy được, có lọc, tìm kiếm và xuất ZIP. 10/10 tiêu chí đạt trên bản cuối, gồm cả bài thử với snapshot thật (14/14 bước). Người duyệt đã nhận và cho phát hành 1.0.0.

## Việc được giao

> Git init. Ignore ShadowExplorerPortable-0.9. Docs là nơi chứa dữ liệu phân tích, track git. RE chứa dữ liệu phân tích binaries, ignore. Dùng IDA MCP phân tích bộ ứng dụng ShadowExplorerPortable-0.9. Tôi muốn build lại nó thành phiên bản Rust tốt đẹp hơn. Phiên bản hiện tại lag đáng kể, thường hay crash khi sang ngày mới, không có khả năng filder, search, không export được dạng ZIP.

Tôi hiểu là: phân tích bản gốc, rồi viết ứng dụng Windows mới có đủ phần duyệt và xuất của bản gốc, cộng lọc, tìm kiếm, ZIP; hết lag và hết crash khi đổi ngày.

## Số đo làm nền

- Phân tích bản gốc: `Docs/phan-tich-shadowexplorer-0.9.md`.
- [M] Phiên làm việc không có quyền admin; WMI `Win32_ShadowCopy` trả 0x80041014, `vssadmin` từ chối.
- [M] Dò `HarddiskVolumeShadowCopy1..300` không thấy bản nào đọc được. Thử với snapshot thật cần quyền admin và tạo một snapshot.
- [M] Rust 1.100.0 msvc, eframe/egui 0.38.1, zip 9.10.1, wmi 0.18.4.

## Cách làm

- T1. Lõi (thư viện, không phụ thuộc giao diện): `vss` (liệt kê qua WMI), `fsread` (đọc thư mục), `filter`, `search` (quét nhiều luồng, huỷ được), `export` (thư mục và ZIP).
- T2. Giao diện egui: chọn ổ và ngày, cây thư mục, bảng ảo, lọc tại chỗ, tìm trong cả cây, xuất, tiến độ, báo cáo lỗi. Tiếng Việt và tiếng Anh, sáng và tối.
- T3. Chống crash: không gắn ổ, mọi thao tác đĩa trả `Result`, luồng nền chặn panic, snapshot mất thì báo và làm mới.
- T4. Chế độ dòng lệnh `--self-test` để kiểm với snapshot thật bằng quyền admin.
- T5. Bản phát hành: một exe, manifest `requireAdministrator`, nhận biết đường dẫn dài.

## Cách kiểm

| # | Kiểm gì, bằng lệnh nào | Đạt khi | Kết quả | Số đo thật |
|---|---|---|---|---|
| C1 | `cargo test`, `cargo clippy --all-targets -- -D warnings`, `cargo build --release` | Tất cả đạt, 0 cảnh báo | Đạt | 65 test đạt (48 + 17), clippy 0 cảnh báo, build release xong |
| C2 | Lọc và tìm: test với cây tệp mẫu (tên có dấu, đuôi, cỡ, ngày) | Kết quả đúng bằng danh sách tính tay | Đạt | `filter::tests` (4), `search::tests` (3), và 3 test qua giao diện |
| C3 | ZIP: xuất, giải nén bằng công cụ khác (Python `zipfile`), so mã băm từng tệp | Giống 100%, có tên tiếng Việt, thư mục rỗng, đường dẫn dài hơn 260 ký tự | Đạt | Mã băm giống 100% khi đọc bằng Python; có tên tiếng Việt, Nhật, thư mục rỗng, đường dẫn > 300 ký tự. Tệp 4 GB + 12.345 byte: đạt (test riêng, `--ignored`) |
| C4 | Xuất thư mục: so nội dung và giờ sửa | Giống 100% | Đạt | Nội dung, giờ tạo, giờ sửa, cờ chỉ đọc và luồng phụ (ADS) đều giữ nguyên |
| C5 | Ca hỏng: thư mục nguồn biến mất giữa chừng, tệp bị khoá, huỷ | Không panic; lỗi nằm trong báo cáo; huỷ thì không để lại ZIP dở | Đạt | Tệp khoá lúc mở, tệp lỗi giữa lúc đọc, nguồn biến mất giữa chừng, huỷ: không panic, không để lại tệp dở, tệp cũ còn nguyên |
| C6 | Đổi ngày: đổi liên tục giữa các snapshot giả, có bản đã bị xoá | Không panic, giữ thư mục đang xem hoặc lùi về thư mục cha gần nhất còn tồn tại | Đạt | 400 thao tác đổi ngày / ổ / thư mục liên tục, xoá snapshot giữa chừng: không panic. Giữ thư mục, lùi về cha khi thiếu |
| C7 | Junction trong nguồn | Không đi xuyên, có trong báo cáo | Đạt | Junction trong mục chọn, ở thư mục cha, link nối link, link vòng: không bao giờ đọc ra ổ đang chạy |
| C8 | Tốc độ: thư mục 100.000 tệp | Khung hình giao diện dưới 16 ms khi cuộn; nạp không chặn giao diện | Đạt | 100.000 tệp: nạp 323 ms (khung hình chậm nhất 1,5 ms), cuộn 0,89 ms ở mức 99%, lọc 10 ms. Chưa gồm phần vẽ của GPU |
| C9 | Giao diện: chụp ảnh các màn hình chính, xem bằng mắt | Không vỡ, không ô vuông thay chữ | Đạt | Đã xem 11 màn hình bằng mắt, và cửa sổ thật với cả Direct3D lẫn OpenGL |
| C10 | Snapshot thật: `--self-test` quyền admin | Liệt kê được snapshot vừa tạo, đọc được nội dung cũ sau khi bản hiện tại đã đổi, ZIP đúng nội dung cũ | Đạt | 14/14 bước, chạy hai lần: trước khi rà và sau khi sửa theo kết quả rà. Sau lần hai chỉ đổi icon và độ rộng ô ngày |

Hoàn tác: không có bài thử riêng, vì chương trình chỉ đọc snapshot và mọi tệp mới nằm trong kho này.

## Phân việc

Phiên chính: phân tích, viết mã, tự kiểm. Rà độc lập: một agent con Claude đọc mã và bảng tiêu chí. Người duyệt: cho phép chạy C10 (cần UAC và tạo một snapshot tạm), dùng thử giao diện.

## Đã đổi gì

- Phân tích bản gốc: `Docs/phan-tich-shadowexplorer-0.9.md`.
- Ứng dụng mới: `src/`, `tests/`, `tools/test.sh`, `assets/`, `README.md`. Bản chạy: `target/release/shadowbrowser.exe` (một tệp, khoảng 18 MB).
- `.gitignore` bỏ qua `ShadowExplorerPortable-0.9/`, `RE/`, `target/`.

### Rà độc lập

Một agent con đọc toàn bộ mã và tự viết bài thử. Nó tìm ra 3 lỗi nặng, 8 trung bình, 7 nhẹ. Đã sửa hết trừ một mục nhẹ (xem Việc mở). Ba lỗi nặng:

1. Thư mục cha là junction thì chương trình hiện và xuất dữ liệu của ổ đang chạy như thể là dữ liệu cũ.
2. Hai lần xuất song song vào cùng một thư mục có thể ghi đè nhau dù chọn "Giữ cả hai".
3. Tệp trên 4 GB có cỡ cũ trong thư mục làm hỏng cả ZIP.

Các test cho chúng đã được kiểm ngược: gỡ từng bản sửa (9 chỗ) thì đều có test hỏng.

### Thêm theo yêu cầu

- README tiếng Anh, Việt, Nhật; ảnh giao diện trong `Docs/images/` (chụp bằng test `readme_pictures`).
- Icon mới sinh bằng Codex (`codex-anh`), hai bản vẽ: `assets/icon-large.png` cho cỡ từ 40 px, `assets/icon-small.png` cho cỡ 16 tới 32 px. Đóng gói bằng `assets/make_icon.py`.

- Exe không còn cần `vcruntime140.dll` (`.cargo/config.toml`, kiểm bằng `tools/check_dlls.py`).
- Phát hành bằng `tools/release.py`: bỏ đường dẫn máy build khỏi exe, kiểm DLL, gom giấy phép thư viện.

## Chưa kiểm

- Máy Windows mới cài, chưa có Visual C++ Redistributable.

- Người dùng tự dùng thử trong cửa sổ thật.
- Hộp thoại chọn nơi lưu của Windows, bấm bằng tay trong cửa sổ thật.
- Windows Server, Remote Desktop, máy không có GPU.
- Đích là ổ mạng, FAT32 hoặc exFAT; tệp mã hoá EFS; tệp OneDrive chỉ có trên mạng; ổ bật Data Deduplication.
- Chưa tái hiện crash trên chính bản ShadowExplorer cũ. Nguyên nhân crash rút ra từ đọc mã.

## Khác kế hoạch

- C5: test cũ chấp nhận việc ZIP thiếu thay thế ZIP cũ. Đã đổi: snapshot mất giữa chừng thì phần cứu được lưu thành `tên (incomplete).zip`, ZIP cũ giữ nguyên.
- C10 chạy hai lần: lần đầu trước khi có kết quả rà, theo lời người duyệt; lần hai trên bản đã sửa.
- `--self-test` giờ từ chối chạy trên ổ đã có snapshot, vì tạo thêm có thể khiến Windows xoá bản cũ nhất.

## Việc mở

- `OI-C10-LAI`: xong, 14/14 bước đạt trên bản đã sửa.
- `OI-KIEU-XEM`: bản gốc có 4 kiểu xem (icon lớn, icon nhỏ, danh sách, chi tiết), bản mới chỉ có chi tiết. Người duyệt: làm sau (2026-12-26).
- `OI-CAY-LON`: thư mục có 100.000 thư mục con thì mỗi lần bung hoặc gập cây khựng khoảng 60 ms. Để nguyên vì hiếm gặp.
- Đã bỏ có chủ ý: kiểm tra bản mới và gửi báo cáo lỗi (bản gốc gửi qua HTTP không mã hoá), dịch vụ `sesvc`.

## Cách hoàn tác

Mọi tệp mới nằm trong `D:\AppDev\shadowbrowser`. Thư mục bản gốc không bị sửa.

## Cần người duyệt

1. Dùng thử `target/release/shadowbrowser.exe`, nhất là trên máy hay gặp crash, rồi trả lời "duyệt" hoặc "sửa: ...".

**Trả lời của người duyệt:**

- 2026-12-26: "chạy self-test" (lần đầu).
- 2026-12-26: "1 có. 2 có. 3 làm the6msau. 4 Viết README Anh Việt Nhật giúp tôi, Fancy vào. Sinh Icon cho app nhé, mũi tên quay về quá khứ trên ổ đĩa." Nghĩa là: cho chạy lại self-test, cho commit, các kiểu xem làm sau, thêm README ba thứ tiếng và icon mới. Chưa có lời duyệt cho cả việc.
- D-261226-PHAT-HANH, 2026-12-26: "Hiện tại ổn rồi. Commit. Push đến URL git. Phát hành bản 1.0.0 là xong. Cảm ơn nhiều! License là MIT nhé."
