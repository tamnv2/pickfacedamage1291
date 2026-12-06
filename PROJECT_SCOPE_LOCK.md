# PROJECT SCOPE LOCK — PICKFACE DAMAGE 1291

Đây là dự án độc lập **PICKFACE DAMAGE 1291**.

Mọi hoạt động tự động hóa, đọc, kiểm tra, tạo, sửa, xoá, deploy, cấu hình, cấp quyền hoặc thao tác dữ liệu **CHỈ ĐƯỢC PHÉP** thực hiện trong đúng 3 phạm vi sau:

## 1. GitHub

Repository duy nhất:

`https://github.com/tamnv2/pickfacedamage1291`

## 2. Google Drive

Thư mục gốc duy nhất:

`https://drive.google.com/drive/folders/16jDCy5_Z1X5cKJyNPR1rn_ZqbExQSAeC`

Chỉ được thao tác thư mục này và các file/thư mục con thực sự nằm bên trong nó.

## 3. Google Cloud

Project duy nhất:

`pickface-damage-1291`

## NGHIÊM CẤM

- Đọc, tìm kiếm, sửa, xoá hoặc thao tác bất kỳ repository GitHub nào khác.
- Đọc, quét, tìm kiếm hoặc thao tác file/thư mục Google Drive nằm ngoài thư mục gốc nêu trên.
- Thao tác bất kỳ Google Cloud project nào khác.
- Tự ý sử dụng tài nguyên, dữ liệu, credential, token, API, database hoặc cấu hình của dự án khác.
- Tự ý mở rộng phạm vi chỉ vì tài khoản hiện tại có quyền truy cập.
- Tự ý dùng lại tài nguyên của các dự án cũ hoặc dự án khác.
- Đưa password, OAuth secret, refresh token, service-account key hoặc credential vào repository public.

## NGUYÊN TẮC FAIL-CLOSED

Nếu một tác vụ cần truy cập tài nguyên nằm ngoài 3 phạm vi trên, phải **DỪNG và báo OWNER**. Không được tự suy đoán rằng tài nguyên đó được phép sử dụng.

Trước mọi thao tác ghi/xoá/deploy/cấp quyền phải xác minh lại:

- repo = `tamnv2/pickfacedamage1291`
- Drive root = `16jDCy5_Z1X5cKJyNPR1rn_ZqbExQSAeC`
- Google Cloud project = `pickface-damage-1291`

Các thao tác phá huỷ dữ liệu, xoá tài nguyên hoặc thay đổi quyền truy cập phải có yêu cầu rõ ràng của OWNER trước khi thực hiện.

Repository là **PUBLIC**. Tuyệt đối không commit secret hoặc thông tin xác thực vào source code.


Ngoại lệ cho mục A: Cho phép AI truy cập repository tamnv2/supra-inventory với quyền chỉ đọc, duy nhất để tham khảo cơ chế lưu trữ lịch sử trao đổi, quyết định, backlog và trạng thái triển khai.
Nghiêm cấm ghi, sửa, xoá, deploy hoặc thao tác tài nguyên liên quan đến repository báo hàng.
Mọi thay đổi chỉ được thực hiện trong tamnv2/pickfacedamage1291 và các tài nguyên đã được cấp phép của PICKFACE DAMAGE 1291.

## Ngoại lệ SKU D173 — OWNER xác nhận 06/12/2026

Chỉ backend PICKFACE DAMAGE 1291 được dùng Script Property `PICKFACE_SKU_KEY` để gọi HTTPS GET `/info` và `/catalog` thuộc `https://inventory.supra.cc.cd/api/integrations/pickface1291/v1/sku-master`. Cho phép đồng bộ SKU, tên sản phẩm, Base Units và metadata nguồn về các tài nguyên Pickface đã duyệt. Không ghi ngược, không gọi API khác, không đọc repository D173 ngoài ngoại lệ quản trị lịch sử đã có, không nhúng khóa vào EXE/log/repo public. Các điều kiện fail-closed khác giữ nguyên.
