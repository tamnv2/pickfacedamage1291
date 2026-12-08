# OWNER decisions — PICKFACE DAMAGE 1291

Authority: explicit OWNER commands and evidence stored in this repository. This document is not a raw chat transcript. New approved changes must also appear in `ops/change-continuity/PFD-001.json`.

## 2026-10-14 — PFD-001 (approved)

1. **A — repository-first project continuity.** OWNER approved consulting `tamnv2/supra-inventory` **read-only for the persistence mechanism only**; implement durable sanitized working discussion, decisions, pending items, implementation, release and test states in `tamnv2/pickfacedamage1291`. Never use AI memory as the authoritative project record. A must be verified complete before B.
2. **B — migrate all Apps Script Gateway/UrlFetchApp flows.** Target project `pickface-damage-1291`, Cloud Run `asia-southeast1`, request-based, scale-to-zero; preserve Firebase Auth/RTDB, Sheets/Drive records, image links and conflicts, username identity and audit, RBAC, operator-lease correctness. No new Cloudflare resources; Office network can be unsupported. No cross-project resource reuse. Do not delete legacy Apps Script, Drive files or grant permissions without a separate explicit OWNER request.
3. **C — Cloud Run usage instead of Apps Script usage.** Replace old in-app table; show Cloud Run request, CPU and memory, cost/free-tier projection when verified provider data available, distinguish project-only metrics from billing-account-shared allowance. Warn before free-tier exhaustion, with no fake 0%/guaranteed-free claim.
4. **Consumption evidence before migration.** 25 days of client usage snapshots yielded ~35,978 Apps Script gateway requests, of which ~29,206 were RTDB proxy requests. Approximate ~4,000 Apps Script UrlFetchApp calls/day from code-path estimates, not Google actual quota.
5. **Owner authorization scope.** The previous approval to build and deploy B/C is acknowledged; a provider permission change, destructive migration or removal still requires distinct explicit approval. Mark CODE_READY, CI_PASS, DEPLOYED, FIELD_PASS separately.

## Historical release baseline

`docs/handovers/HANDOVER_CURRENT.md` documents Windows v1.4.33, GitHub-only update binary and previous Apps Script runtime. This is evidence of a prior release, **not** proof all deployed PCs run that version.

## Unresolved questions

- Which project-scoped Cloud Run deployment credentials / GitHub Actions identity are available?
- Cloud Run Google Drive/Sheets authority for current fixed root (My Drive vs Shared Drive); any OAuth/grant must be OWNER-approved and server-side only.
- How to preserve Apps Script `PropertiesService` username aliases and change sequence safely without moving files out of scope?
- How to measure CPU/RAM and shared Billing Account allowance without inspecting any other GCP project?

## 2026-10-14 — Chạy song song Gateway cũ và Cloud Run (OWNER chốt)

- Máy cài bản Windows cũ tiếp tục sử dụng Apps Script Gateway, tài khoản và dữ liệu hiện tại khi quota còn khả dụng; không tự thay URL Gateway hoặc phát hành bản stable bắt buộc nâng cấp.
- Bản mới sẽ kiểm thử qua Cloud Run song song. OWNER chấp nhận khả năng tạo phiếu trùng, nhưng không chấp nhận mất dữ liệu, ghi đè sai, phá hủy tài nguyên hay vô tình chặn máy cũ.
- Chỉ vô hiệu hóa nghiệp vụ của Gateway cũ sau khi Cloud Run đã kiểm thử đạt yêu cầu **và có lệnh mới, rõ ràng của OWNER**. Không xóa dữ liệu, dự án hay ứng dụng cũ trong đợt thử nghiệm.
- Trước khi thử ghi, cần thống nhất phương án tránh xung đột khi hai hệ thống dùng chung Google Sheets (Apps Script LockService không khóa Cloud Run), bộ đếm change_seq và Firebase active_operator. Đề xuất tách vùng ghi thử nghiệm và trạng thái lease cho bản mới; thiết kế chi tiết còn chờ duyệt.
- Trong giai đoạn chạy song song, dự án vẫn tiêu thụ UrlFetchApp từ máy cũ; không được báo đã về 0 trước khi ngừng thực tế.

## 2026-10-14 — PFD-001: Quyết định lưu trữ thời gian thử nghiệm (OWNER APPROVED)

- Phiên bản Cloud Run **được phép đọc lịch sử V1** từ Google Sheets/Drive hiện hữu, nhưng không được ghi sửa/xoá các bản ghi, ảnh hay log V1 trong thời gian chạy song song.
- Cloud Run V2 **ghi riêng** dữ liệu phiếu, danh mục thay đổi, ảnh, nhật ký và bộ đếm/lease của V2 trong những tài nguyên con thực sự thuộc Drive root đã chỉ định hoặc project GCP hợp lệ. Máy V1 không nhìn thấy dữ liệu V2.
- Giữ Firebase identity hiện có để kiểm tra đăng nhập nhưng không sửa, khóa, đổi email hay quyền tài khoản cũ trong thời gian thử nghiệm.
- OWNER yêu cầu rà soát toàn bộ thiết lập Google Cloud Run và điểm cần OWNER cấp quyền. Sau khi cấp quyền đầy đủ mới tiếp tục triển khai logic phần mềm mới; phải kiểm tra và trình OWNER chốt trước khi chạy triển khai mô hình mới.
- Các thao tác **cấp quyền IAM, cấp quyền Drive/OAuth, liên kết Billing, cho Cloud Run endpoint công khai** vẫn là hành động nhạy cảm cần OWNER xác nhận cụ thể, không được tự suy diễn thành đã duyệt.
- Không làm ảnh hưởng Apps Script Gateway, `runtime-config.json` và GitHub stable release cũ; chỉ có OWNER mới ra lệnh khai tử mô hình cũ sau kiểm thử.
- Drive metadata đã xác minh root là **My Drive, không phải Shared Drive**. V2 cần danh tính có thể tạo ảnh/tệp trong My Drive theo uỷ quyền người dùng hoặc một giải pháp lưu trữ khác được OWNER duyệt; việc chia sẻ service account editor đơn thuần không đủ bảo đảm tạo file.

Chi tiết checklist: `docs/plans/PFD-001_CLOUD_RUN_BOOTSTRAP.md`. Đây là đặc tả thủ tục chờ quyền, **không phải xác nhận Cloud Run đã được cấu hình**.

## 2026-12-04 — OWNER chốt lại v2

- Tạm dừng Cloud Run và Cloudflare; giữ Firebase, Apps Script, Google Sheets, Google Drive hiện tại. Không mở rộng scope hoặc di chuyển lịch sử.
- Chỉ tối ưu Internet thông thường, không còn yêu cầu hỗ trợ mạng Office nội bộ. Giảm usage bằng đường trực tiếp thích hợp, đồng bộ incremental, cache và batch an toàn.
- Viết lại desktop bằng Rust, thiết kế lại toàn bộ UI, giữ đầy đủ nghiệp vụ cũ. Tauri/Svelte/TypeScript là phương án đề xuất cần benchmark.
- Cho nhiều tài khoản có quyền nhập đồng thời; không khóa nhập toàn hệ thống bằng active_operator. Giữ RBAC, audit, chống ghi trùng, xử lý xung đột cùng phiếu và kiểm soát offline.
- Quyết định này tạm dừng kế hoạch B/C Cloud Run trước đây, không cho phép merge/deploy PR22 hoặc thay đổi quyền/xóa tài nguyên. Giữ bản stable hiện tại tới khi bản mới được kiểm thử và duyệt.

## 2026-12-04 — OWNER yêu cầu chỉ phát hành chính thức

- Hoàn thiện bản Rust đầy đủ nghiệp vụ v1.4.33, kết nối Internet thường, đa người nhập trên hạ tầng Google hiện tại.
- Không tiếp tục phát hành công khai các alpha/beta thiếu chức năng; chỉ phát hành Stable khi đạt điều kiện nghiệm thu. CI nội bộ vẫn cần để kiểm chứng.

## 2026-12-04 — OWNER tiếp tục yêu cầu phát hành chính thức

- OWNER yêu cầu triển khai và phát hành thật, không chỉ báo cáo tiến độ hoặc public alpha/beta. Quyền phát hành được xác nhận qua yêu cầu này; không suy diễn thành FIELD_PASS hoặc OWNER_PASS.
- Phương án kỹ thuật do trợ lý chọn: phát hành v2.0.0 chính thức cài song song, giữ v1.4.33 là latest cho updater V1 để bảo toàn dữ liệu tồn đọng. Phải qua kiểm thử tự động, kiểm tra Gateway live chỉ đọc, kiểm tra EXE và xác minh asset. Không tự ép cập nhật hay xóa dữ liệu.

## 2026-12-04 — OWNER đính chính giao diện Rust

- Bản v2.0.0 không đạt yêu cầu giao diện. Lấy giao diện thực tế v1.4.33 sau mọi runtime patch làm chuẩn, giữ bố cục, tab, điều khiển, thao tác và toàn bộ nghiệp vụ; không tự ý đổi giao diện sang dashboard/form rút gọn.
- Chỉ chuyển Rust, tối ưu kết nối Internet thường và usage, giữ đa người nhập đã chốt. Không đổi Cloud, quyền, dữ liệu. Không công nhận v2.0.0 là bản đã nghiệm thu.
- Ma trận đối chiếu: `docs/plans/PFD-002_LEGACY_UI_PARITY.md`. Chưa phát hành bản sửa giao diện khi chưa xác minh.

## 2026-12-05 — OWNER yêu cầu Rust, giữ giao diện và ưu tiên Wi-Fi

- Giữ nguyên giao diện thực tế v1.4.33, toàn bộ nghiệp vụ và logic. Tối ưu CPU/RAM, tính ổn định; không tự thiết kế lại.
- Thêm tùy chọn ưu tiên Wi-Fi khi đồng thời có mạng dây và Wi-Fi; tắt thì dùng tuyến mặc định máy. Chỉ dùng đường Internet được IT cho phép. Không sửa định tuyến, DNS, proxy hoặc chính sách hệ thống; không khôi phục đường vòng Office.
- Giữ hạ tầng Google hiện tại và tất cả dữ liệu; không thay quyền, không triển khai Cloud Run. Chỉ phát hành chính thức sau kiểm thử, không gán FIELD_PASS/OWNER_PASS khi chưa có bằng chứng.

## 2026-12-05 — OWNER yêu cầu hoàn tất và phát hành v2.0.2

- OWNER tiếp tục yêu cầu phát hành thực tế sau khi đã báo các giới hạn kiểm thử thiết bị. Chọn phát hành chính thức cài chủ động bằng đúng EXE đã qua CI, không ép nâng cấp v1.4.33, nêu rõ chưa nghiệm thu Wi-Fi vật lý, tương đương GUI/exports và benchmark tại kho. Không suy diễn thành FIELD_PASS/OWNER_PASS.

## 2026-12-05 — OWNER yêu cầu giao diện cũ, chạy khay hệ thống và định danh máy

- Giao diện v2.0.2 không đạt. Giữ đúng giao diện thực tế v1.4.33, chỉ thay những phần tài khoản được yêu cầu bỏ và bổ sung điều khiển thiết bị/khay hệ thống.
- Icon đúng nghiệp vụ hư hỏng; nút X ẩn cửa sổ xuống khay, chỉ thoát hoàn toàn qua menu chuột phải của icon.
- Mở app không đăng nhập thủ công; dùng ID máy thay thông tin user. Nhiều ID cùng nhập, sửa phiếu của nhau; lưu lịch sử thao tác. Không suy diễn thành quyền xóa phiếu/lịch sử hoặc quản trị toàn hệ thống.
- Đề xuất kỹ thuật chưa chốt chi tiết: ID ổn định và xác thực thiết bị bằng credential riêng có thể thu hồi, lưu bảo mật; không dùng ID máy đơn thuần làm xác thực. Giữ dữ liệu, lịch sử, phiên bản phiếu, cơ chế chống ghi trùng và hạ tầng Google hiện hữu.
- Phiên này chỉ xác nhận yêu cầu; chưa sửa code, deploy hay thay đổi quyền.

## 2026-12-05 — OWNER chốt PFD-004 / v2.1.0

- Cho điều chỉnh nhẹ bố cục nhưng giữ giao diện v1.4.33. ID máy tự sinh/đăng ký; OWNER duyệt một lần cho quyền nghiệp vụ. Mọi máy duyệt cùng nhập, sửa, xuất, cập nhật SKU và xóa mềm/khôi phục có xác nhận và audit. Xử lý xung đột bằng lựa chọn người dùng, offline nhập/sửa local và tự đồng bộ.
- Quản lý máy chỉ OWNER; quyền OWNER kích hoạt từng phiên, không lưu vĩnh viễn. Đề xuất kỹ thuật: phiên 15 phút, xác minh tài khoản OWNER hiện có khi cần, tự hết hạn. Auto-start tùy chọn mặc định tắt, X xuống tray.
- Không bỏ xác thực máy chủ, không cấp quyền dữ liệu cho ID chưa duyệt, không xóa cứng/ảnh/audit. Giữ toàn bộ tài nguyên trong scope.

## 2026-12-05 — Sửa định danh tài khoản OWNER

- OWNER xác nhận tên tài khoản quản trị bản cũ là `admin`, không phải `tamnv2`. Dùng chính mật khẩu Firebase hiện tại, xác minh quyền admin và phiên 15 phút; không đổi mật khẩu, không cho mọi tài khoản quản trị tự động thành OWNER.
- Sửa server để bản v2.1.0 hiện có dùng được bằng cách nhập `admin` vào trường tên tài khoản. Không thay EXE, dữ liệu hoặc quyền máy đã duyệt.

## 2026-12-05 — PFD-005 giao diện và xác thực OWNER

- OWNER xác nhận kích hoạt `admin` đã hoạt động. Chốt giao diện theo ba ảnh đã duyệt, yêu cầu giống hình và giữ nghiệp vụ.
- OWNER yêu cầu mã số >=8 chữ số chứa HHmm trong ±10 phút theo giờ Việt Nam. Đây không phải bí mật, không đủ xác thực quyền quản trị; không triển khai quyền OWNER chỉ bằng mã giờ. Giữ xác thực thực sự và ghi rõ khác biệt nếu bổ sung kiểm tra mã giờ.

## 2026-12-05 — PFD-006 sửa khay hệ thống và nội dung giao diện

- OWNER báo mở/thoát/nhấp đúp icon khay hệ thống treo, nội dung các tab chưa giống ảnh đã duyệt. Phải đối chiếu trực tiếp 3 ảnh gốc và giữ nghiệp vụ.
- OWNER yêu cầu chỉ nhập mã giờ, không hiện hướng dẫn thuật toán. Không hiển thị thuật toán trên UI; không cấp OWNER chỉ bằng mã dễ đoán. Giữ bảo vệ admin thực sự, ghi rõ khác biệt.

## 2026-12-06 — PFD-007 duyệt giao diện thực thi

- OWNER duyệt bản HTML/CSS tương tác gồm 8 tab và popup. Dùng trực tiếp asset HTML đã duyệt trong WebView2; Rust giữ nghiệp vụ. Không tạo lại mockup bằng AI hoặc dựng GUI khác.
- Tên máy + ID, căn giữa theo chiều dọc, ngày/giờ đủ kích thước, Cài đặt dạng lưới, Danh sách đã nhập giữ chức năng v1.4.33. Đổi Logs thành Nhật ký hệ thống. Lịch sử và Nhật ký hệ thống chỉ hiển thị trên máy từng xác thực OWNER; không đồng nghĩa quyền quản lý vĩnh viễn.
- C# v1.4.33 tiếp tục hoạt động song song, dữ liệu chung, không yêu cầu update C# và không khai tử khi chưa được OWNER chốt. Không xóa cứng dữ liệu/ảnh.


## 2026-12-06 — PFD-008 / v2.1.4

- OWNER approves 11 requested changes on Rust v2.1.3 baseline. Match C# exports; cancel OWNER verification; trash with restore and permanent deletion; footer credit; clean instructional text; clipboard preview; normalize location on blur; rename shift; direct photo viewer; automatic and manual SKU update; optimize near-real-time GSheet.
- Trash defaults to 30 days, selectable 7/14/21/30; retain the original expiry of previously deleted items. Latest successful SKU update wins; keep manual import and display source/time. OWNER approves read-only SKU integration in principle; no cross-project credentials or source access outside verified scope.
- No release or production data deletion until implementation and checks are complete.

## 06/12/2026 — D173 SKU exception
OWNER confirms the Project instructions now explicitly permit backend-only GET `/info` and `/catalog` at the D173 Pickface namespace; key configured on Pickface backend and source production verified in supplied E309. Proceed with v2.1.4 development/deployment/release within scope. No other D173 routes, data, credentials or writes authorized.

- 06/12/2026: OWNER reports choosing 60-minute independent Apps Script trigger. Preserve this schedule; existing deployed approved-device due check is 30 minutes (separate mechanism). First source commit still unverified.

- PFD-008 E083: honor hourly SKU shared due interval and independent trigger. Keep eight-digit report entry validation, preserve opaque source IDs in catalog and count incompatible rows; no change to existing manual import validation.

- PFD-009: OWNER approves removing all C# queue gates from Rust-to-Rust upgrades, precise actual draft and Rust queue messages, preserve local data and old EXE. v2.1.5 client only.

- PFD-010: OWNER requests fresh report data loaded upon Excel/BBBG click, then actual-day/shift selection like C#; keep list filters separate, exact selected dates, no source/backend change.

- PFD-011: OWNER approves v2.1.7: prevent duplicate busy clicks, skip zero-record shift exports, cache-first incremental data and reduced background usage, mandatory fields and at least one image, operation-specific status, persistent device verification until explicit cancellation or revocation; retain 15-minute OWNER elevation, C# stable and scope.

## 2026-12-07 — PFD-013 (approved)

OWNER approves v2.1.9 source-backed light/dark/automatic UI (06:00–18:00 default Vietnam time, editable) and requests a direct icon selector on the same header row as Google Online. Settings are local per machine; preserve v2.1.8 business and sync. Candidate must pass Windows verification before publication.

## 2026-12-07 — PFD-014 (approved)

OWNER requests v2.2.0 end-user ZIP with only EXE, local storage total and per-group sizes, and individual/all relocation. Keep technical evidence outside ZIP. Migration must preserve data and identity, verify copy and SQLite before switching, optionally clean verified source only on explicit local confirmation. Device identity remains fixed for access security. No backend, scope or permission change.

## 2026-12-07 — PFD-015 (approved)

OWNER approves v2.2.1 internal WebView2 data path, inventory/move/cache cleanup and a public-facing Thông tin phần mềm tab: free, noncommercial, purpose and data transparency, support via author tamnv2. No backend change. Existing adjacent WebView2 profile is only removed on explicit local confirmation.


## 2026-12-08 — PFD-017 (approved)

OWNER requests the 12 v2.2.2 follow-up items: icon-only edit/photo, newest-first and sortable data headers, automatic local-first all by default with all/90/60/30-day options, disk usage and resource units/sync timestamps, detailed bottom operation/transfer status, separate automatic and manual SKU receipts, Delete key for image removal, match the legacy C# Gateway naming convention, move full-width local data below paired theme/update cards. No unnecessary explanatory UI text; preserve access controls, existing records and retry safety. No hard deletion, legacy image mass renaming, scope expansion or release without verification authorized.


## 2026-12-08 — PFD-017 release order

OWNER requires exact JavaScript, Gateway and Windows CI PASS, cross-check all 12 requirements and four local retention/export/naming/HTTP principles, then merge PR #28, verify scoped live Gateway deployment and publish official Rust v2.2.3. Preserve C# channel and previous releases for safe rollback; no destructive bulk renaming or unauthorized scope expansion.


## 2026-12-08 — PFD-018 (approved)

OWNER requests v2.2.4: Delete in entry and edit (not input fields), persistent default-enabled auto-sync toggle with manual-only when off, incremental cursor sync and cooldown/batch/quota backoff, redesigned bottom status, explicit machine name/ID, single/range input-date mode, exact Base Units wording. Keep C# and data safety; no new infrastructure or permission changes. Exact CI PASS before merge/deploy/release. Existing production Gateway is Apps Script; no absolute quota guarantees without account-wide metering.


## 2026-12-08 — PFD-019 (approved)

OWNER approves v2.2.5: approved ordinary machines may launch and enter/edit local business data indefinitely without Internet. Existing DPAPI/hardware identity required, no new approval offline, no automatic expiry of ordinary approval. Verify server permission before replay, deny revoked machines, retain local queue and photos. OWNER online verification, 15-minute elevation, owner-only offline access controls and legacy Firebase session rules unchanged. No backend migration or scope expansion.

## 2026-12-08 — PFD-020 (approved)

OWNER approves v2.2.6 app-scoped Wi-Fi routing and detailed local network logs. Preserve IT proxy/PAC, TLS, offline queue and existing backend; explicit proxy selection only, explicit fallback only on absent Wi-Fi. No automatic log upload or credentials in public repository. Candidate CI and actual dual-interface field evidence required before official release.

- PFD-020 follow-up: OWNER requests candidate-only 100% CI, diff/security audit, EXE artifact SHA-256 and a single DC field script; no merge or publication before field evidence. Do not bypass IT proxy/PAC or claim physical Wi-Fi from an external proxy.

## 2026-12-08 — PFD-020 Rust-only desktop support

OWNER directs end of C# desktop support and Rust-only future development; remove C#/Rust compatibility settings. Historical records, legacy releases and existing server compatibility are preserved (no backend or destructive change). Candidate remains draft until DC field acceptance. The separate request to bypass IT PAC/proxy is not implemented; permitted routing and TLS controls remain intact.

- E126: OWNER requests no OS configuration changes, TLS intact, one automatic network switch, richer local diagnostics, keep Rust-only settings and candidate-only field gate. Organizational proxy/PAC must remain respected; full PAC-aware default transport and physical DC route are not verified.

- E129 OWNER approves per-URL PAC-aware HTTPS routing, separate GitHub update checking, unchanged system/IT/TLS, scoped endpoints and local-first. No release until field evidence.

- E131 OWNER authorizes final candidate/official release under existing gates; permits draft if physical evidence is required. Preserve no blind retry, no production test writes or infrastructure/permission changes. Physical field acceptance still required before official publication.

- E135 OWNER requests continued release; previous explicit draft option applied pending actual field evidence. No release or merge before verified field acceptance.

- E144 (2026-12-08): OWNER requests automatic Wi-Fi enabled by default; no Ethernet fallback when both interfaces are connected. Preserve IT PAC/proxy, TLS, local-first and existing release gate. Explicit system mode only when user disables preference; unverified native proxy on dual networks must fail closed until a Wi-Fi-bound policy-compliant proxy path is proven. No OS network changes or bypass.


- PFD-001-E148: OWNER authorizes exact Switch v1.1.4 source read and a Pickface candidate with consolidated, sanitized, read-only diagnostics. Keep TLS, network policy, local-first, business and UI. No automatic direct fallback, no production mutation, no runtime proxy trust without proof, no official publication until acceptance. Switch CI is not Gateway evidence.
