# PICKFACE DAMAGE 1291 — v2.0.1

Windows x64 portable, Rust native (eframe/egui). Cài song song với v1.4.33; không cần .NET Desktop Runtime. Không chuyển Cloud Run/Cloudflare. Dùng Internet thông thường, Firebase/Apps Script/Google Sheet/Drive hiện hữu.

## Cài đặt
1. Giải nén ZIP vào thư mục riêng, không chép đè EXE v1.4.33.
2. Đóng v1.4.33 trên máy sẽ dùng v2; nếu còn phiếu sửa/xóa, SKU hoặc nhật ký chưa đồng bộ, hoàn tất bằng v1.4.33 trước.
3. Chạy PickfaceDamage1291.exe và đăng nhập bằng tài khoản hiện có. Dữ liệu cũ không bị xóa; lịch sử Google được tải tăng dần. Phiếu tạo mới chưa gửi của chính tài khoản có thể sao chép từ v1 bằng chức năng tương ứng.
4. Khi cần quay lại v1, giữ nguyên cả hai thư mục; không xóa SQLite, ảnh hay hàng đợi v2 chưa gửi.

## Thay đổi v2.0.1
- Khôi phục bố cục nghiệp vụ theo v1.4.33: đăng nhập riêng, 8 tab theo quyền, nhập liệu trái/ảnh phải, bảng và bộ lọc, hộp sửa phiếu, Base Units riêng từng phiếu, Ctrl+V ảnh, xuất BBBG theo ca, cài đặt, logs và usage.
- Đồng bộ theo bộ đếm thay đổi, gom yêu cầu danh mục và phiếu, giảm quét Sheet khi không đổi. Dữ liệu cũ vẫn giữ nguyên; cập nhật Rust không thay thế bản v1.

## Nghiệp vụ
- Nhiều tài khoản có quyền nhập đồng thời; lưu bền vững local trước khi gửi Google.
- Danh mục SKU, nhập Excel, xử lý trùng và xung đột, đề xuất local và duyệt ADMIN.
- Lịch sử, sửa phiếu, ảnh, xuất Excel/BBBG Word, quản trị tài khoản, nhật ký và quyền.
- Phiên offline DPAPI tùy chọn tối đa 8 giờ; xác minh online trước khi gửi. Đồng bộ incremental, kiểm tra phiên, tự thử lại hàng đợi. Xung đột không tự ghi đè.
- Cập nhật từ GitHub, xác minh SHA-256 và sao lưu EXE.

## Phạm vi xác minh và triển khai
Bản phát hành chính thức cài đặt chủ động, không phải alpha/beta. CI kiểm thử mã nguồn Rust, Gateway, EXE đóng gói với dữ liệu giả lập và kiểm tra trực tiếp khả năng Gateway trên hạ tầng hiện tại. Không sử dụng tài khoản thật để ghi/xóa thử. Render UI giả lập được kiểm tra ở Windows CI; chưa xác nhận giống tuyệt đối từng pixel bản WinForms, mọi DPI hoặc bố cục trên thiết bị thực. Chưa có nghiệm thu thực tế hai máy Windows đăng nhập đồng thời; chưa xác minh trực quan toàn bộ mẫu Excel/Word và hiệu năng tại kho. HEIC giữ nguyên khi không giải mã được; có thể mở ảnh gốc riêng. Dữ liệu chỉnh sửa/xóa/SKU/audit tồn đọng v1 chưa được tự động di chuyển. Giữ v1.4.33 là latest cho updater v1 cho tới khi xác nhận chuyển đổi toàn bộ máy; v2.0.1 tải thủ công tại Releases. Không thay đổi quyền truy cập, không xóa tài nguyên.
