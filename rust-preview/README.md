# PICKFACE DAMAGE 1291 2.0.0-alpha.1 — bản thử nghiệm kỹ thuật

Không thay thế v1.4.33. Chỉ nhập dữ liệu giả; không nhập dữ liệu sản xuất.
Native Rust + egui được thử nghiệm như phương án benchmark thay cho WebView2/Tauri, chưa chốt framework.
CSDL SQLite riêng dưới LocalAppData/PickfaceDamage1291-RustPreview; không đọc/ghi CSDL cũ.
Có nhập phiếu TEST, danh sách, tìm kiếm, theme, kiểm tra Gateway direct HTTPS một lần theo nút bấm.
Không có đăng nhập thật, tra SKU thật, ảnh, export, đồng bộ Google, phân quyền hay cập nhật tự động.
Kiểm thử 10 thread ghi SQLite và retry không đồng nghĩa với 10 máy ghi Google Sheets.
Build: cargo test --all-targets; cargo build --release.
Không deploy Apps Script, Firebase Rules, Cloud Run, Cloudflare; không phát hành stable.
