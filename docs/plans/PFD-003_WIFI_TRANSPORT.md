# PFD-003 — Rust v2.0.2, network preference and legacy parity

> SUPERSEDED 2026-12-09 by OWNER. Historical only; do not implement, test, or release this transport. See PFD-021_STANDARD_NETWORK_OPTIMIZATION.md.

Baseline: exact published v2.0.1 commit 0917f4aca6519f863f8f6cb74fde2c041a80d615; v1.4.33 remains the UI and business acceptance baseline. v2.0.1 release CI 47382409434 succeeded, and the public stable ZIP is 7,096,239 bytes, SHA-256 418e7da3477b299bcf9055123b8e76e3ec8c5fa1950b8321bdc08aae03781afd. No new release is claimed.
 
Owner requests Rust, original interface/business, resource efficiency, optional Wi-Fi preference only while Ethernet and Wi-Fi are simultaneously connected, normal Internet and an official release. Do not revive Office workarounds or cloud migration. Default preference is off and stored locally. Only use an approved direct Internet Wi-Fi connection; never override mandatory corporate access policy. With one operational interface use Windows routing; with two interfaces and ambiguous/unusable Wi-Fi fail closed. No retry across interfaces after a failed Wi-Fi attempt. New jobs re-evaluate route; existing writes finish without resending. All existing reqwest clients (Gateway, Firebase, updater and read-only probe) share the route policy. The existing reqwest stack has no public connected-socket callback, so use a narrow authenticated CONNECT-only loopback transport, fixed HTTPS destinations, OS resolver, bounded concurrency and exact Windows IP_UNICAST_IF/readback/source address checks; no system changes or external launcher. TLS stays end-to-end. Review whether a future native direct connector can remove this internal hop without changing semantics. Browser links remain system browser traffic.
 
## Release gates (NOT RUN at code submission)
- Exact Windows test/build, packaged self-test, original 10 rendered UI evidence, scope guard.
- Real approved Windows dual-interface comparison, readback/source-IP verification, single-interface and reconnect/DHCP, switching preference while idle, login/refresh, API reads/writes with safe synthetic records, updater, no retry of unknown writes, no changes to OS network.
- Side-by-side v1.4.33 and Rust UI/workflows/screenshots, exports and resource measurements. Keep v1.4.33 latest and rollback intact; no automatic migration; no production test writes without verified scope/authorization. No release until requirements are verified.

## Policy and lifecycle hardening
Default route uses reqwest system-proxy discovery plus Windows routing. Optional dual-interface direct Wi-Fi is refused when an environment proxy, Windows proxy/PAC/auto-discovery, or an unverifiable policy is present; do not change those settings to force the feature. This deliberately favors compliance over connectivity. Keep the managed client alive while updater response streams are consumed. Added a local synthetic reqwest CONNECT authentication contract test and Windows socket option/bind test. Neither is a real dual-interface field result.

## 2026-12-05 — CI result and remaining verification
- Exact prior source c246e73339190941b15202f723c5e2c8db154aaf: GitHub Actions 47506762748 SUCCESS, 36 Rust tests passed (3 library + 33 binary), actual Windows release EXE synthetic self-test passed. SHA-256 EXE 1221167e6eebbc8adfcf1ba630f4a3208c34c6e95b47265e54c75073bffa7801. Artifact 15927132323 is internal, not a public release.
- Added actual EXE read-only Gateway capability and pinned GitHub repository checks, a per-relay counter incremented only after socket interface/readback/source verification, and a fresh-directory evidence file. CI uses a fresh LOCALAPPDATA and the default route; does not assert dual-network field pass. New source must be rebuilt and verified.
- Release pools immediately on preference change at idle; skip network initialization for confirmed local-only jobs. No session mutation, OS route change, or data mutation.
- Remaining: real simultaneous approved Ethernet/Wi-Fi, legacy GUI and export parity, comparable warehouse resource benchmark. Existing release boundary remains. No stable publication, no forced updates.

- Follow-up review fixed a concrete v1.4.33 image-contract discrepancy: the original only downsized images above 2560 px; Rust could enlarge a heavy small-dimension image. Rust now caps dimensions without enlargement, with a regression test. Original bytes and existing upload safety limits remain unchanged.
- Probe uses an isolated relay counter; no unrelated business request can satisfy its Wi-Fi evidence. Diagnostic requires adapter enumeration and refuses a dual-interface success without verified Wi-Fi for both fixed destinations when preference is on. UI evidence files explicitly required before packaging. No field claim.
