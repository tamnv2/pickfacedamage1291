# PFD-002 — Rust desktop: v1.4.33 compatibility baseline

OWNER clarification after v2.0.0: keep the original application's interface, workflows, layout and all business functions; only rewrite in Rust and optimize standard Internet/connect/usage, retaining multi-user entry. Do not interpret rewrite as permission to redesign or simplify the operator UI.

## Source of truth
Tag v1.4.33, MainFormV3.cs plus Program.cs runtime patches (including SessionUiBinder, V130–V148, V1410, V1414, V1419, V1420, V1427, V1428, UiRuntimeFixesV2). Evaluate final effective layout, not initial constructor alone. Existing Google infrastructure unchanged.

## Acceptance matrix
- Login: separate familiar login form, username/password, Enter, offline and persistent session options, reset password; no global operator lock.
- Main header: original title, connection/account/version, developer credit; no duplicate nested navigation.
- Tabs: Nhập hư hỏng, Danh sách đã nhập, Danh mục SKU, Cài đặt, Quản lý nhân sự, Lịch sử, Tài khoản, Logs; permission visibility matches v1 except multi-user change.
- Entry: left 45% product/occurrence/submit, right 55% photo preview and list; SKU lookup, readonly name/base unit, actual base unit override (report only), date/time pickers, quantity, exclusive shifts, validation, add/paste/remove/preview up to 5 images, dedup and local-first submit. Keep existing position normalization and photo upload optimization.
- Reports: top toolbar, date-by-entry default/all-confirmation, all original columns and status/error, local pending included, selection/edit/multi-delete with existing admin confirmation, conflict resolution, images, Excel and separate per-shift BBBG Word using original templates.
- SKU: original columns, filter, import/preview/conflicts/history and existing roles.
- Settings/account/admin/logs: restore original sections, role checks, storage location, resources/usage, update and rollback, security, staff and audit logs, diagnostic logs; remove only obsolete Office routing/active operator controls. No fabricated usage metric.
- Visual: compare actual Windows UI screenshots of both versions for login, entry, report list, SKU, settings, admin, history, account, logs and edit dialog; check 980x680 and 1280x860, maximized, DPI 100/125/150%. No visual parity claim without actual renders.
- Performance: measure startup, RAM, lookup, long list scroll, save during sync and network usage on same device and data. Preserve local drafts and history.

## Current source change
First compatibility patch on work/pfd-002-rust-rewrite, commit 83ff4f177229ed20829e1fd4ccdfcbf05e05a0cc: restored main tab separation, v1 window dimensions/header, 45/55 entry form with asynchronous local image preview, product name/unit fields, date picker, original date-filter modes and table headers, release source version 2.0.1. This is NOT a completed parity release. CI 47375741102 pending at checkpoint. Remaining gaps include base-unit override in create/edit server contracts, clipboard images, complete local pending display and selection toolbar, exact per-shift exports, storage/usage/logs, complete login options and visual validation. Do not release merely because compilation passes.

## v2.0.1 implementation evidence (2026-12-04)
Source revision 4e5a105f11f6ae89e55cb07a9988cab313077dc2. Restored entry split and original navigation, date/list columns and local queue, per-report Base Units, add/paste/remove photos, edit dialog, separate per-shift BBBG, storage settings, login preferences, resource usage and diagnostics, and safe Rust update channel. Windows CI passed intermediate revisions; generated actual egui control renders using synthetic data at normal and minimum sizes, reviewed entry/report/login images from run 47380651179. Gateway deployment 47380097653 passed read-only verification (Apps Script version 25); combined sync, unchanged counters and base override added without changing project/root or existing v1 endpoint.

OWNER again explicitly requests an official release. Publication is opt-in only and gated on exact-source tests, ten rendered UI files, native packaged EXE self-test and asset readback. No forced rollout or OWNER/FIELD_PASS claim. Source-based legacy workflow comparison is not proof of pixel-identical WinForms appearance. Real dual-machine entry, every DPI, visual Office exports and measured performance at warehouse are not verified. Existing v1 pending edits/deletes/SKU/audit require completion in v1. Existing data/resources/permissions preserved.
