# Phân tích ShadowExplorer Portable 0.9 (0.9.462.0)

Ngày phân tích: 2026-12-26. Công cụ: IDA Pro (IDA MCP, đọc IL) và ILSpy 11.3 (dịch ngược ra C#).
Địa chỉ trong tài liệu là địa chỉ hàm trong IDB của IDA. Dữ liệu thô (IDB, C#) nằm ở `RE/`, không đưa vào git.

Nhãn: `[M]` đọc thấy trực tiếp trong mã, `[I]` suy ra từ mã, chưa tái hiện trên bản đang chạy.

## 1. Thành phần

| Tệp | Loại | Vai trò |
|---|---|---|
| `ShadowExplorerPortable.exe` | .NET, WinForms, x86, `requireAdministrator` | Giao diện và toàn bộ logic |
| `sesvc.exe` | .NET, Windows Service `sesvc` (LocalSystem) | Chạy `vssadmin` hộ, trả chuỗi qua WCF named pipe `net.pipe://localhost/VssAdminService` |
| `Microsoft.WindowsAPICodePack.dll` | Thư viện của Microsoft | Chỉ dùng TaskDialog |

SHA-256 của `ShadowExplorerPortable.exe`: `81f24dc63259de8f25d45f6a1a099f2075506cf24fe2612f0ee0e53129e63e5c`.

Cả hai exe bị làm rối tên bằng Dotfuscator. Hex-Rays không dịch được CIL, nên phần đọc logic dựa vào IL trong IDA và C# của ILSpy.
Bản portable chạy với quyền admin thì gọi `vssadmin` trực tiếp (lớp `ag`), không cần `sesvc`. Không có quyền thì mới gọi dịch vụ (lớp `ah`).

## 2. Bảng tên lớp

| Tên bị rối | Vai trò | Tên bị rối | Vai trò |
|---|---|---|---|
| `l` | Hàm Main, gửi báo cáo lỗi | `m` | Cửa sổ chính |
| `s` | Liệt kê ổ đĩa (regex) | `j` | Liệt kê snapshot của một ổ (regex) |
| `p` / `t` | Một snapshot / giao diện của nó | `u` / `ae` | Gắn snapshot vào chữ cái ổ đĩa |
| `ab` | Nút cây thư mục | `ac`, `n` | Dòng thư mục, dòng tệp trong danh sách |
| `al` | So sánh khi sắp xếp cột | `aj` | Icon và tên loại tệp (`SHGetFileInfo`) |
| `k`, `am` | Chép tệp ra, hộp tiến độ | `a` | Hộp hỏi Yes / Yes to All / No / Cancel |
| `af`, `y` | Kiểm tra bản mới | `f` | Kiểm tra đang chạy quyền admin |

## 3. Luồng chính [M]

1. Chạy `vssadmin list volumes`, lấy chữ cái ổ và GUID bằng regex.
2. Chọn ổ: chạy `vssadmin list shadows /for=X:`, lấy GUID, số `HarddiskVolumeShadowCopyN` và ngày giờ bằng regex.
3. Chọn ngày: tìm chữ cái trống từ `z:` lùi về `a:`, gọi `DefineDosDevice` trỏ tới `\\?\GLOBALROOT\Device\HarddiskVolumeShadowCopyN`.
4. Duyệt cây và danh sách bằng `DirectoryInfo` trên chữ cái ổ đó.
5. Export: chép đệ quy ra thư mục, giữ ba mốc thời gian.

## 4. Vì sao crash khi sang ngày khác

"Sang ngày mới" có hai cách hiểu: chọn một ngày khác trong danh sách, hoặc để chương trình mở qua nửa đêm. Mã có lỗi cho cả hai.

### 4.1 Chọn ngày khác: lỗi "Not mounted" lặp lại mãi

- [M] `m::a_0` (0x2d00) gọi `t::g()` để gắn ổ. Kết quả bị bỏ ngay bằng lệnh `pop` ở 0x2d48, rồi vẫn dựng cây.
- [M] Gắn ổ hỏng thì `ab::.ctor` gọi `p::j` (0x5cc0), hàm này ném `Exception("Not mounted")`.
- [M] Lúc đó trường "snapshot hiện tại" đã trỏ vào snapshot hỏng (0x2d30). Lần đổi ngày sau, `m::d` (0x2f20) gọi `m::b` (0x30a0) để nhớ đường dẫn, và lệnh gọi này nằm ngoài khối `try`. Nó lại ném "Not mounted". Từ đây đổi ngày nào cũng lỗi, chỉ đổi ổ đĩa mới thoát được.
- [I] Lý do gắn ổ hỏng dễ gặp nhất: hết chữ cái trống. Chữ cái chỉ được trả lại khi đóng cửa sổ đúng cách. Mỗi lần chương trình chết đột ngột sẽ bỏ lại một chữ cái tới khi đăng xuất, nên crash càng nhiều thì càng dễ crash.
- [M] Tháo ổ hỏng thì `p::e` (0x5d40) ném `Exception("Unmount failed")`, cũng không ai bắt.

### 4.2 Mở qua ngày: snapshot cũ bị Windows xoá

- [M] Danh sách snapshot chỉ đọc một lần khi chọn ổ. Không có làm mới.
- [M] Bung một nút cây gọi `ab::b` (0x23f0). Hàm này gọi `GetDirectories()` không có `try`, và nơi gọi (`BeforeExpand`, nhấp đúp) cũng không có.
- [I] Khi lịch tạo snapshot ngày mới, Windows xoá bản cũ nhất nếu hết chỗ. Người dùng đang mở bản đó và bung thư mục thì gặp `DirectoryNotFoundException` không ai bắt.

### 4.3 Đọc ngày giờ

- [M] Ngày giờ lấy từ chữ in ra của `vssadmin`, phụ thuộc ngôn ngữ Windows và định dạng vùng. Đọc không được thì cắt dần ký tự rồi thử lại; hỏng hẳn thì giá trị thành 01/01/0001 mà không báo.

## 5. Vì sao lag

| # | Nguyên nhân | Bằng chứng |
|---|---|---|
| 1 | Mọi việc đọc đĩa chạy trên luồng giao diện | [M] `m::a_4` 0x3150, `ab::b` 0x23f0 |
| 2 | Bung một nút có N thư mục con thì đọc thêm N thư mục, chỉ để biết có vẽ dấu [+] không | [M] `ab::a` 0x23c0, gọi từ hàm dựng 0x2390 |
| 3 | Chọn một thư mục thì đọc nó hai lần (`GetDirectories` rồi `GetFiles`) | [M] 0x3180, 0x31b0 |
| 4 | Dùng `SuspendLayout` thay cho `BeginUpdate`, nên mỗi dòng thêm vào là một lần vẽ | [M] gọi ở 0x3156; [I] tác động |
| 5 | Đã sắp xếp cột thì mỗi dòng thêm vào làm danh sách sắp xếp lại | [I] `ListViewItemSorter` không bị gỡ khi nạp |
| 6 | Mỗi tệp gọi `SHGetFileInfo` một lần để lấy tên loại, không nhớ kết quả theo phần mở rộng | [M] `n::.ctor` 0x24b0 |
| 7 | `DefineDosDevice` gọi không có cờ `DDD_NO_BROADCAST_SYSTEM`, nên mỗi lần đổi ngày phát thông báo cho mọi cửa sổ và chờ | [M] cờ 0 và 6 trong lớp `u`; [I] mức chậm |
| 8 | Tách lại toàn bộ chữ của `vssadmin` cho từng snapshot | [M] `j`, vòng lặp `Split` |

## 6. Lỗi khác

- [I] **Có thể xuất nhầm dữ liệu hiện tại thay vì dữ liệu cũ.** Export đi xuyên junction (`k::a_0` 0x43b0 không kiểm tra reparse point). Junction trong snapshot vẫn trỏ tới `C:\...` thật, nên nội dung lấy ra là của ổ đang chạy. Junction vòng (`Application Data`) còn có thể làm chép lặp.
- [I] Đường dẫn dài hơn 260 ký tự không đọc được (.NET Framework cũ, mã không dùng tiền tố `\\?\`), và lỗi bị nuốt im lặng.
- [M] Lỗi quyền ở thư mục con khi export bị bỏ qua không ghi lại (`UnauthorizedAccessException` -> `continue`). Người dùng không biết thiếu gì.
- [M] Chỉ hiện ổ có chữ cái.
- [M] Kiểm tra bản mới và gửi báo cáo lỗi qua HTTP không mã hoá tới `shadowexplorer.com`.
- [M] Không có lọc, tìm kiếm, ZIP.

## 7. Bản Rust thay bằng gì

| Bản gốc | Bản Rust |
|---|---|
| `vssadmin` + regex | WMI `Win32_ShadowCopy`: ngày giờ có múi giờ, không phụ thuộc ngôn ngữ |
| Gắn chữ cái ổ đĩa | Đọc thẳng `\\?\GLOBALROOT\Device\HarddiskVolumeShadowCopyN\`, không gắn gì nên không có gì để hỏng |
| Đọc đĩa trên luồng giao diện | Luồng nền, có số thứ tự yêu cầu; kết quả cũ bị bỏ |
| `ListView` thêm từng dòng | Bảng ảo: chỉ vẽ dòng đang thấy |
| Danh sách snapshot đọc một lần | Tự làm mới định kỳ; snapshot mất thì báo và cho chọn bản khác |
| Đi xuyên junction | Không đi xuyên; liệt kê trong báo cáo |
| Hộp hỏi giữa chừng | Chọn cách xử lý trùng tên trước, lỗi gom vào báo cáo cuối |
| Dịch vụ `sesvc` | Bỏ, không cần |
