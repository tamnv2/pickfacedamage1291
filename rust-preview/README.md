# v2.0.0-alpha.2 — Rust technical preview
Use v1.4.33 for production. No real report writes.
This native Rust egui preview adds username login via existing Gateway, direct Firebase profile permission check, incremental read of Google SKU and reports, and session-only caches. No polling, no active_operator requests. Local test entry remains isolated.
No persistent Firebase tokens, no automatic Google writes, no new cloud infrastructure.
Missing real report sync, images, Excel/Word parity, user admin, audit UI, conflict resolution, and stable updater. Windows CI tests are not live Google tests.
Run with existing account to verify read access; use fake data only in TEST entry.
