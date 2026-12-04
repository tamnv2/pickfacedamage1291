# Rust v2 official release gate
Current source is internal only. Do not publish a latest/stable release based solely on compilation.
| Area | Current state |
|---|---|
| Rust Windows UI and create queue | Implemented; prior CI pass; field verification outstanding |
| Persistent scoped cache | CI PASS exact 306fecc2 |
| Excel/Word export | CI PASS exact 02ed1ce7; visual and real image parity pending |
| SKU import | Source staged; optimistic server checks; limit 1000 changes; not deployed |
| Report edit | Metadata-only source staged; preserves existing images; audit retry and full image edits pending |
| Admin/account | Read users/audit and reset password source; full account management pending |
| Upgrade preflight | Read-only inspection source; no data migration yet |
| Offline/updates | Full parity pending |
| Real multiple devices/authenticated writes | Not verified |
| Official release | BLOCKED; v1.4.33 remains latest |
