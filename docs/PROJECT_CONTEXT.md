# PROJECT CONTEXT — PICKFACE DAMAGE 1291

Repository: `tamnv2/pickfacedamage1291` (public). Drive root: `16jDCy5_Z1X5cKJyNPR1rn_ZqbExQSAeC`. GCP project: `pickface-damage-1291`. `PROJECT_SCOPE_LOCK.md` governs permitted access. The separate `tamnv2/supra-inventory` repository is **read-only reference for durable memory design**, never a business/credentials/provider source.

## Current direction — 2026-12-09

## 2026-12-09 — OWNER: definitive standard-network direction (PFD-021)

Effective immediately; supersedes all conflicting Cloud Run B/C, PFD-003 Wi-Fi and PFD-020 network research decisions, including any permission previously given to inspect Network Switch. Retain history, not authority.

- Stop Cloud Run migration, probes, new resources and deployment; Google Apps Script Gateway remains authoritative. Inventory experimental resources only within project pickface-damage-1291; OWNER decides any deletion or permission changes. No new infrastructure. Cloud inventory and billing not verified.
- Never use Network Switch, shared/private/localhost proxy, adapter selection, socket/interface binding, forced Wi-Fi or equivalent network bypass. Use ordinary OS-provided network respecting existing policy. No changes to DNS, routes, registry, firewall, PAC or system proxy. If blocked or unavailable, go offline; reconnect only through permitted normal networking. No further access to Network Switch repository.
- Review main and unpublished branches; remove obsolete network code, UI, dependencies, workers and redundant probes while retaining TLS, authentication, authorization and data protection. Do not rewrite unnecessarily; preserve approved UI, all business operations, local data and backwards compatibility.
- Optimize standard HTTPS clients/pools, bounded timeouts/retry, deduplication, batching, payload sizes, polling, recovery and error categories. Do not blindly retry uncertain writes; retain operation identity and reconciliation. Assess existing Apps Script performance, quotas and concurrency; keep Firebase, Sheets, Drive, GitHub-only binary updates and approved D173 read-only SKU source.
- Rust remains primary. Priority Usage → stability → speed. Measure baseline and after on equivalent workload: idle CPU/RAM, workers, disk I/O, startup, response, image handling, EXE/storage size and multi-device sync. Preserve local-first/offline-first, delta sync, validated image reuse, durable offline queue, conflict/integrity controls, permission recheck before replay, no offline privilege expansion. Preserve device/OWNER policy and existing business behavior including Excel/BBBG.
- Block old v2.2.6 draft and PFD-020/Cloud Run candidates from merge/publication. Retain old branch/PR/artifact history, do not delete resources. Future version requires exact CI, regression, security and performance evidence plus disclosed field/OWNER status. No release authorized by this governance-only checkpoint.
- Scope unchanged: Pickface repo, fixed Drive subtree and exact GCP project; D173 and governance-only reference exceptions unchanged. Public repository must not contain secrets.

Implementation and acceptance plan: docs/plans/PFD-021_STANDARD_NETWORK_OPTIMIZATION.md.

The following October observations are historical, not current authority. Published Rust v2.2.5 and Gateway @38 are recorded in project-state; the main Rust code still includes optional Wi-Fi mechanisms requiring removal. No field/performance acceptance or current Cloud Run inventory verified.

## Existing verified source and data model (2026-10-14)

- .NET 8 Windows portable desktop client; `src/PickfaceDamage1291/PickfaceDamage1291.csproj` indicates v1.4.33.
- Windows authenticates through username/password and Firebase, Google Apps Script gateway delegates user profile/RTDB/Sheets/Drive and audit, with Office relay for blocked Firebase routes.
- `src/PickfaceDamage1291/RuntimeConfigService.cs` currently pins `script.google.com`; switching to Cloud Run requires Windows source changes and a new release.
- Existing Sheets tabs: damage reports, `SKU_Catalog`, `AuditHistory`; last observed 295 reports, 2,563 SKUs, 1,735 audit records (not a guaranteed current count).
- Existing image and log folders are genuine direct descendants of the authorized Drive root.
- Verified client usage data: 876 usage snapshots from 3 devices over 25 days (16 Sep–13 Oct 2026). ~35,978 Gateway requests, 29,206 RTDB relay actions, rough UrlFetchApp ~100,000 for period. Counts are client-collected/estimated, not quota-billing ground truth.
- Google Apps Script uses `PropertiesService` for username aliases and report/product change counters and `LockService` for report synchronization. Cloud Run needs durable equivalents and idempotent transactions.
- Cloud Run region requested: Singapore `asia-southeast1`. OWNER accepts that Office network might not work; normal-network usage must still be tested.
- No Cloud Run deployment, production cutover, GCP Billing proof or field acceptance has been verified in this workstream.

## Hard constraints

- Read repository and journal, current implementation and CI *before* substantive work; never substitute conversational memory.
- No cross-project reads, writes, reused cloud products or credentials. Strict root-folder descendants on Google Drive.
- Keep existing Drive files/photos/history; deletion and permission changes separately OWNER-gated.
- Source is public: no service-account keys, passwords, refresh tokens, ID tokens or sensitive customer/worker details in commits/logs.
- Do not infer Free Tier remainder from project request count if Billing Account is shared.
