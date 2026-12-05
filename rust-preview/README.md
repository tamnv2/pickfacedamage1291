# PICKFACE DAMAGE 1291 — v2.0.2

Windows x64 portable, Rust native (eframe/egui). Cài song song với v1.4.33; không cần .NET Desktop Runtime. Không chuyển Cloud Run/Cloudflare. Dùng Internet thông thường, Firebase/Apps Script/Google Sheet/Drive hiện hữu.

## Cài đặt
1. Giải nén ZIP vào thư mục riêng, không chép đè EXE v1.4.33.
2. Đóng v1.4.33 trên máy sẽ dùng v2; nếu còn phiếu sửa/xóa, SKU hoặc nhật ký chưa đồng bộ, hoàn tất bằng v1.4.33 trước.
3. Chạy PickfaceDamage1291.exe và đăng nhập bằng tài khoản hiện có. Dữ liệu cũ không bị xóa; lịch sử Google được tải tăng dần. Phiếu tạo mới chưa gửi của chính tài khoản có thể sao chép từ v1 bằng chức năng tương ứng.
4. Khi cần quay lại v1, giữ nguyên cả hai thư mục; không xóa SQLite, ảnh hay hàng đợi v2 chưa gửi.

## Thay đổi v2.0.2
- Cài đặt > Google Drive / Google Sheet: tùy chọn ưu tiên Wi-Fi khi đồng thời có mạng dây, mặc định tắt. Không thay route, proxy, DNS hay adapter của Windows. Chỉ sử dụng Internet được IT cho phép; ứng dụng từ chối ưu tiên trực tiếp nếu chính sách proxy/PAC không rõ.
- Khi thay đổi tùy chọn lúc rảnh, giải phóng ngay các kết nối cũ; giữ nguyên phiên đăng nhập. Không khởi tạo HTTP client cho tác vụ thuần local.
- Nút Kiểm tra Gateway hiển thị kết quả HTTPS thực tế; chế độ Wi-Fi chỉ báo xác minh nếu có socket mới khớp interface và IPv4 nguồn.
- Kiểm tra không đăng nhập từ EXE: tùy chọn `--network-check <thư mục chưa tồn tại>` tạo `network-result.json` với kết quả Gateway/GitHub chỉ đọc, không chứa địa chỉ IP, tên card hay dữ liệu nghiệp vụ. Sử dụng đúng cấu hình đã lưu, không tự bật Wi-Fi. Không gửi log lên máy chủ.
- v2.0.2 phát hành chính thức theo yêu cầu OWNER, cài đặt chủ động; không xem CI là nghiệm thu thiết bị thực.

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
v2.0.2 là bản phát hành chính thức cài đặt chủ động, không ép nâng cấp bản v1.4.33. CI kiểm thử mã nguồn Rust, Gateway, EXE đóng gói với dữ liệu giả lập và kiểm tra trực tiếp khả năng Gateway trên hạ tầng hiện tại. Không sử dụng tài khoản thật để ghi/xóa thử. Render UI giả lập được kiểm tra ở Windows CI; chưa xác nhận giống tuyệt đối từng pixel bản WinForms, mọi DPI hoặc bố cục trên thiết bị thực. Chưa có nghiệm thu thực tế hai máy Windows đăng nhập đồng thời; chưa xác minh trực quan toàn bộ mẫu Excel/Word và hiệu năng tại kho. HEIC giữ nguyên khi không giải mã được; có thể mở ảnh gốc riêng. Dữ liệu chỉnh sửa/xóa/SKU/audit tồn đọng v1 chưa được tự động di chuyển. Giữ v1.4.33 là latest cho updater v1 cho tới khi xác nhận chuyển đổi toàn bộ máy; v2.0.2 tải thủ công tại Releases. Không thay đổi quyền truy cập, không xóa tài nguyên.

## Bằng chứng v2.0.2
- GitHub Actions 47508465900, source 712dbc68421c83cdcbf67dfecfc9bcc0d5618fe0: 37/37 Rust tests, 10 UI renders, Windows EXE self-test, read-only live Gateway and GitHub HTTPS all PASS. CI có 0 Wi-Fi; chưa xác minh hai card vật lý, giao diện v1.4.33 trên máy thực, tương đương toàn bộ nghiệp vụ/xuất file hoặc benchmark hiệu năng tại kho. Tùy chọn Wi-Fi mặc định tắt. Không tự thay proxy/PAC hay chính sách IT. Giữ bản cũ để quay lại.
