# AGENTS.md

Working notes for anyone changing this repository. Read this before editing code; most of it was learned from breaking a live router.

## What this is

`zora` (`zora-core` / `zorad` + `luci-theme-zora`) is a decoupled, zero-Lua OpenWrt console for access control, 4-way telemetry, passive AppID and QoS, WireGuard management, and SHA-256 verified hot updates. Repository: `https://github.com/rheatin/zora`.

The backend is the pure-Rust `zorad` daemon (v4.4.x) with a 11-package Rust workspace: the `zorad` binary plus ten crates. Config and rules remain JSON under `/etc/zora/*.json`; long-term telemetry uses SQLite WAL (`history.db`, with the dedicated `logs.db` crate designed for high-churn rings). There is no Lua runtime in `zora-core` or on the router.

## Branches

| Branch | Meaning |
|---|---|
| `main` | Stable release branch; v4 pure-Rust `zorad` + zero-build `luci-theme-zora` (arch-specific `zora-core` APK bundling `/usr/sbin/zorad`) |
| `feat/v4-integration` | Integration line for v4.x work: 11-package Rust workspace, SQLite history, module SDK, ctnetlink/logs-db/device-id crates, OpenAPI contract, WS/lazy-UI frontend |

## The router this runs on

```
OpenWrt 25.12.6 · kernel 6.12.112 · x86_64 · 2 GB RAM (keep at 2 GB)
package manager: apk (not opkg) · nftables 1.1.6 · iproute2 6.18 + libbpf
lucky (reverse proxy) on :1443 · honk (eBPF TPROXY) · wg-home (sing-box)
qosmate: hfsc + cake on pppoe-wan / ifb-pppoe-wan (do not modify upstream scripts)
```

Persistent config lives in `/etc/zora/*.json`; `/etc/zora/version` holds the current version string (`4.4.0`). Long-term telemetry lives in `<state_dir>/history.db` (SQLite WAL); high-frequency samples live in `/tmp/zora-*` and `/tmp/zora-v4-wal` on tmpfs to prevent flash wear. Direct router SSH runs on port `8622`; verify file permissions and LF line endings when deploying manually via `scp` or `ssh`. `zorad` is a compiled static musl binary; `luci-theme-zora` has no build step.

## Non-negotiable constraints

1. Never interrupt the LAN. Do not run `fw4 reload`, `dnsmasq restart`, or any service restart on a scheduled path. A scheduled feed refresh once reloaded the firewall and broke LAN connectivity. `dnsmasq` blocklist changes use `chmod 644` + `SIGHUP` only.
2. Never block a trusted proxy. Every reverse-proxied service sits behind the address in `trusted_proxies.json`; `realip-patch` and the external API rate limiter validate `X-Forwarded-For` / `X-Real-IP` only from trusted peers.
3. Reconcile derived artifacts instead of appending. Recompute QoS nft sets, the honk bypass include, and `zora_block` / `zora_limit` / `zora_tag` from scratch on every apply (`nft_batch.rs` dry-runs with `nft -c -f -`, then applies over stdin) so deleting a rule deletes its entries.
4. Keep every state and kernel mismatch fixable from the UI rather than requiring SSH.
5. `--read-only` must remain 100% passive: no `history.db`/`logs.db` creation or mutation, no JSON import, no nftables/dnsmasq writes, no background scheduler side effects.
6. Never regress the eBPF coexistence contract: TCX programs attach with `BPF_F_BEFORE` and return `TCX_NEXT (-1)` on every path; never return `TCX_PASS`/`TCX_DROP`, never attach to bridge slaves, `pppoe-*`, `ifb-*`, or PPPoE parent NICs.

## Environment traps that have already bitten

| Trap | Symptom | Rule |
|---|---|---|
| `zora-core` APK arch mismatch | APK installs on the wrong arch or fails because `/usr/sbin/zorad` is missing | Keep `LUCI_PKGARCH:=$(ARCH_PACKAGES)`; `zora-core` bundles the target-arch static `/usr/sbin/zorad` (build CI downloads/verifies `zorad-<arch>-musl` first) |
| `tar` deploy from the workspace | Static web assets return `403 Forbidden` and LuCI breaks | Run `chmod 644` on web assets and `755` on directories after every deploy because uhttpd runs as non-root |
| Python/Windows editor writes CRLF | `#!/bin/sh\r` init script or JS/ucode breaks; `zora-update` rejects CRLF | Normalize every edited file to LF; verify before deploying |
| `git reset --hard` moves the working tree | The next `scp` deploys stale code to the router | Check `git status` before deploying |
| `/etc/nftables.d/*.nft` is included inside the fw4 table | A `table` declaration causes a syntax error and fw4 drops every rule | Put only bare chains and sets in `/etc/nftables.d/*.nft`; standalone tables live elsewhere and are loaded via `nft -f` |
| dnsmasq drops the AD bit | `dnscheck.tools` marks every DNSSEC row as FAIL even when upstream validates | Append `proxy-dnssec` to `/etc/dnsmasq.conf` because UCI `proxy_dnssec` is ignored, then restart dnsmasq |
| dnsmasq ignores mode `600` include files | Blocklist silently not loaded | `zorad` writes dnsmasq-visible files `0644`; verify after any manual deploy |
| honk exits on NFQUEUE netlink errors | `NFQUEUE listener failed: unexpected netfilter netlink message`; procd stops respawning after 5 tries per hour and DNS/proxy stop | Keep `/etc/init.d/honk-watch` polling every 30s to restart honk instead of relying on procd alone |
| eBPF BTF stripped from `.bpf.o` | `aya` cannot load TCX programs or verifier rejects | Compile with `clang -O2 -g -target bpf -mcpu=v3` and never `llvm-strip -g` the BPF object |
| SQLite opened `immutable=1` while live WAL exists | Stale reads / missing latest commits | Live read-only opens use `mode=ro` whenever `-wal` exists; `immutable=1` only for explicit static snapshots with no WAL |
| Fresh SQLite DB without `auto_vacuum=INCREMENTAL` | DB cannot shrink after pruning | Set `PRAGMA auto_vacuum=INCREMENTAL` before WAL/table creation on fresh DBs |
| Monotonic vs wall clock mixed in timers | NTP step causes bans/rates/backoff to jump or expire incorrectly | Use `std::time::Instant` / monotonic deadlines for timers, rates, cooldowns and backoff; wall clock only for display/DB day keys |
| `PACKET_IGNORE_OUTGOING` unsupported | Linux 5.15 AF_PACKET fallback setsockopt fails | Ignore `ENOPROTOOPT` on the optional socket option; keep cBPF filter masks aligned with `extract_udp53_dns_payload` |

## Architecture and module layout

### Backend workspace (`zorad/`, 11 packages = `zorad` binary + 10 crates)

- `zorad/src/main.rs` — CLI (`serve`, `token create|list|revoke`, `realip-patch`, `--version`, `--help`), config flags, dual transport startup, signal handling and final WAL/state flush.
- `zora-core` — dispatcher and runtime state:
  - `rpc/` split: `mod.rs` (`ZoraDispatcher`, config, shared state), `dispatch.rs`, `devices.rs`, `system.rs`, `telemetry.rs`, `helpers.rs`, tests.
  - Domain RPC modules: `rpc_appid.rs`, `rpc_policy.rs`, `rpc_security.rs`, `rpc_system.rs`, `rpc_telemetry.rs`, `rpc_write_{apps_feeds,config,firewall,notify,proxy_wg,qos_domains}.rs`, `write_util.rs`. Total 166 RPCs: 68 read-only + 88 admin writes + 10 internal-only.
  - `scheduler/` split: `runner.rs` (in-process Tokio loops), `honk_poll.rs` (1s demanded / 2s idle honk+conntrack poll, 10s QoS refresh, 15s WAN pulse/presence, 55s tick, 6h wallpaper), `appstats.rs`, `presence.rs`, `maintenance.rs`, `parsers.rs`, tests.
  - Storage/state: `state.rs` (JSON atomic state, `StorageTier`, memory watermarks), `history_db.rs` (SQLite WAL long-term history), `app_ledger.rs`, `timeslice.rs`, `snapshot.rs` (1s `arc-swap` single-flight hub), `ringlog.rs`, `wal.rs` (crash-safe delta WAL), `nft_batch.rs` (validated atomic `nft -c -f -` / `nft -f -` batches), `netlink.rs` (rtnetlink + nfnetlink), `honk.rs` (HTTP/1.1 keep-alive client), `realip.rs` (`zorad realip-patch`), `dns_fallback.rs` (Linux 5.15 AF_PACKET cBPF passive DNS fallback + `logread` fallback).
- `zora-ubus` — pure-Rust ubus wire/blobmsg server/client (`zora.core` primary, `zora.v4` shadow); no `libubus.so`/`libubox.so`.
- `zora-api` — `axum 0.8` HTTP/WS External Panel API on `127.0.0.1:9530`: token digests/scopes, 30s single-use WS tickets, first-frame auth → `auth_ok`, RFC 7396 telemetry deltas with 30-tick full checkpoints, `resync`/`subscribe`, ETag/gzip/CORS/rate-limit. 156 external RPCs exposed; 10 internal RPCs permanently `403`.
- `zora-ebpf` — `aya 0.16` CO-RE TCX L2/L3 observer, passive DNS ringbuf, PERCPU maps, fallback mode.
- `zora-geoip` — offline `ip2region` `.xdb` GeoIP manager.
- `zora-module` + `zora-module-example` — standalone L1/L2 module SDK: strict manifest, Ed25519 verification, UDS framing with `SO_PEERCRED`, `openat2` confinement, atomic installer, supervisor backoff, fixed broker ACL constants (`module_list`, `module_status`, `module_read`, `module_write`, `module_manage`) and example L2 module. Host broker routes are planned/in-progress; see `docs/module-sdk.md`.
- `zora-ctnetlink` — standalone pure-Rust ctnetlink UAPI parser, delta tracker, dump loop (`NLM_F_DUMP_INTR`) and flow-offload detection; host integration in progress.
- `zora-logs-db` — standalone dedicated high-churn `logs.db` SQLite WAL + gzip timeslice blob store (`dns_log`, `flow_log`, `evlog`, `timeslice_blobs`); tier-aware path (tiny `/tmp/zora-logs.db`, balanced/archive beside `history.db`). Host wiring into `zorad` is in progress.
- `zora-device-id` — standalone opaque device identity (`dev_<32 hex>`), dual-stack resolver, reversible merge/undo and safe nftables emitter. Default `IdentityMode::Ip` for Docker `02:42:*` and detected shared MACs; private Wi-Fi LAA stays MAC unless shared/pinned. Host RPC/UI wiring is in progress.

### Storage design: dual SQLite WAL

- `history.db` (wired in `zora-core`): long-term traffic 1m/1h/1d, app hourly/daily, ledger and presence; `meta.sqlite_only == "1"` gates SQLite-only history (config/rules JSON untouched). Batched single-transaction writes on 900s checkpoint + graceful shutdown `wal_checkpoint(TRUNCATE)`; corrupt DBs are quarantined, not silently discarded. Adaptive `StorageTier`: `tiny` (<384 MB RAM or <32 MB free), `balanced` (<1 GB RAM or <256 MB free), `archive` (otherwise). Optional external `history_db_path` is validated, migrated live via `VACUUM INTO`, and exposed through `sqlite_only`, `history_mode`, `storage_tier`, `active_history_db_path`, `configured_history_db_path`, `restart_required`.
- `logs.db` (crate implemented; host wiring pending): isolated high-churn rings + compressed timeslice blobs so log churn never bloats the 1-year `history.db`. `--read-only` never creates/mutates either DB or runs JSON import.

### Frontend (`luci-theme-zora/`)

- Zero-build theme shell in `ucode/template/themes/zora/{header,footer,sysauth}.ut` and flat Light/Dark token CSS in `htdocs/luci-static/zora/{cascade.css,logo.svg}`.
- Vanilla JS LuCI `baseclass` modules under `htdocs/luci-static/resources/`: `menu-zora.js`, split `view/zora/overview.js` + `zora/overview/{bento,format,time_slice,trend_drawer,icon_picker,inspector,inspector_apps,inspector_endpoints,inspector_flows_history}.js`, and `zora/settings.js` + lazily loaded `zora/settings/{appearance,guard,feeds,qos,wg,notify,system,logs}.js` via `L.require('zora.settings.<tab>')`.
- All RPC reads/writes stay permanently on LuCI `/ubus` (`zora/rpc.js`). WebSocket is strictly the real `zora-api` telemetry stream, explicitly opted in (`window.__ZORA_WS_URL` or standalone token/ticket), requires `auth_ok`, handles full/delta RFC 7396 snapshots, and latches permanent `/ubus` fallback on 4001/auth failure. Stock LuCI pages never probe an implicit WS endpoint.
- Card titles use short 1-word English labels (`Clients`, `Gateway`, `Real-Time`, `Topology`, `Activity`, `History`, `Latency`, `Apps`, `Flows`, `Direct`, `Security`, `Domains`, `Curfew`, `QoS`) and concise Chinese labels switched live by `zora/i18n.js`, persisted in `localStorage` and `/etc/zora/ui_prefs.json`.
- `luci-theme-bootstrap` remains installed as the Theme Fallback. `docs/openapi-v4.yaml` is the canonical External Panel API contract (checked by `test/check_openapi.mjs`); module broker routes are marked `x-status: planned`.

### Kernel nftables tables

```
nft table inet zora_block (/usr/share/nftables.d/ruleset-post/90-zora-block.nft)
  user_pre_input / user_pre_forward / user_ip_input / user_ip_forward (O(1) set counters)

nft table inet zora_limit (/usr/share/nftables.d/ruleset-post/92-zora-limit.nft)
  limit_fwd / limit_in / limit_out (per-device rate limit + hysteresis soft conntrack cap)

nft table inet zora_tag   (postrouting -160, pure DSCP tagger before qosmate)
  oifname != "pppoe-wan" return; auto-washes untrusted client DSCP to cs0 before tagging

nft table inet dscptag    (qosmate, postrouting mangle = -150)
  meta priority set ip dscp map @priomap  -> hfsc class
```

DSCP values map to HFSC classes as follows:

- `ef` and `cs5` map to `1:11`
- `cs4` and `af41` map to `1:12`
- `cs0` maps to `1:13`
- `af11` and `cs2` map to `1:14`
- `cs1` maps to `1:15`

## Proxied traffic shaping limit

honk terminates every intercepted TCP connection and opens its own outbound socket. Any DSCP value marked on a client packet never reaches the WAN because honk generates a fresh outbound skb.

Per-app DSCP therefore applies only to traffic that bypasses honk, such as game UDP and flows resolved to a real address. Testing under OpenClash measured 930 marked packets on the LAN leg and zero `tos 0x80` packets on `pppoe-wan`; honk shares this kernel behavior.

Do not promise per-app shaping for proxied apps. The only viable choices are assigning a separate honk outbound per app or accepting the limit.

## Application identification and live telemetry

honk replaces OpenClash on this router and changes the telemetry source:

- The native API (`/api/v1/connections`, `127.0.0.1:9527`) reports the real client address, domain, outbound group, and byte counters. Because `dial_mode: domain++` preserves real destination addresses, no fake-IP reversal or conntrack join is needed.
- Proxied flows bypass conntrack. honk intercepts with eBPF TPROXY, so `/proc/net/nf_conntrack` records direct traffic only. Accounting built solely on conntrack silently drops every proxied byte.
- Short connections live roughly ten seconds. A 55-second poll misses most of them, so the in-process scheduler runs `honkpoll` every 1s while a live 1s viewer is active and every 2s idle, `qosrefresh` every 10s, `wanpulsesample` + presence every 15s, and `tick` every 55s.
- The two honk APIs do not share connection IDs. Node names appear only in the Clash-compatible `/connections` endpoint (`chains[1]` is the leaf and `chains[#]` is the group), while the native API leaves `chain` empty. Join both feeds on the four-tuple `srcIP:srcPort|dstIP:dstPort` rather than `id`.
- Match applications by hostname or address only. Port-only guesses create false positives; `tcp/6000-9000` carries Home Assistant, access points, and torrent clients, which once misattributed 8 MB of Home Assistant traffic to King of Glory.
- Passive DNS uses eBPF TCX ringbuf capture on Linux 6.6+; on Linux 5.15 or `--no-ebpf`, `dns_fallback.rs` uses pure-Rust Linux `AF_PACKET` + cBPF UDP/53 capture (no `tcpdump` fork), falling back to dnsmasq `logread` lines when `CAP_NET_RAW` is unavailable.

## Verification recipes

```sh
# daemon health, version, service status, external API liveness
/usr/sbin/zorad --version
/etc/init.d/zorad status_detail
curl -fsS http://127.0.0.1:9530/api/v1/health

# health and QoSmate 5-tier read-only summary
ubus call zora.core selfcheck
ubus call zora.core syshealth

# capability discovery, storage tier/DB paths, and dashboard snapshot
ubus call zora.core capabilities
ubus call zora.core storagestatus
ubus call zora.core modules_snapshot '{"wants":"live_chart,proxy_map,device_timeline"}'
ubus call zora.core proxymap
ubus call zora.core devicetimeline
ubus call zora.core ebpfstats

# state vs kernel (standalone table)
ubus call zora.core iplist '{"limit":"0"}'
nft list set inet zora_block blocked_ip4

# verify the pure DSCP tagger fired
nft list table inet zora_tag | grep 'ip dscp'

# dual-source 4-way traffic (direct/proxy x in/out)
ubus call zora.core trafficlive '{"range":"today"}'

# feed refresh must not rebuild the ruleset
nft -a list set inet zora_block blocked_ip4 | grep -o 'handle [0-9]*'   # before/after

# verify scheduler / tmpfs telemetry and history DB
ubus call zora.core honkpoll
ls -lh /etc/zora/history.db* /tmp/zora-* /tmp/zora-v4-wal

# version and hot update check
cat /etc/zora/version
ubus call zora.core updatecheck

# workspace tests + OpenAPI drift + frontend invariants
cd zorad && cargo test --workspace && cargo clippy --workspace --all-targets -- -D warnings
node test/check_openapi.mjs
node test/pbt_js.mjs
```

## Style

Write terse code with comments that explain why. Do not add new dependencies without asking. Delete dead code instead of keeping it behind a flag.
