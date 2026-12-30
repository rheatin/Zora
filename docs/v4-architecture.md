# Zora v4.x Architecture — Pure Rust + CO-RE eBPF (`zorad`)

> **Branch**: `feat/v4-integration` / v4.x pure-Rust runtime (zero Lua backend).
> **Target platform**: OpenWrt 23.05 / 24.10 / 25.12+ (`apk` and `opkg`) · Linux `6.6+` for TCX eBPF, with pure-Rust fallbacks on older kernels (e.g. 5.15) · `x86_64` / `aarch64` static `musl` · 2 GB RAM budget.
> **Runtime status**: `zorad` v4.4.x exposes **166 RPCs** (`68` read-only + `88` admin writes + `10` internal-only) over `zora-ubus` (`zora.core` primary, `zora.v4` shadow) and the `:9530` External Panel API (`156` external = `68` `readonly` + `88` `admin`; `10` internal permanently `403`). Background schedulers run in-process on Tokio. The canonical HTTP/WS contract is [`docs/openapi-v4.yaml`](openapi-v4.yaml) (drift-checked by `test/check_openapi.mjs`).
> **Benchmarks**: T4B final PVE benchmark numbers are pending recalibration; do not treat earlier provisional figures as current verified measurements.

---

## 1. Vision & Design Principles

Zora v4 replaces the retired multi-process Lua/shell backend with **`zorad`**: a single static `musl` binary written in Rust with embedded Clang CO-RE eBPF TCX programs loaded via `aya 0.16`. Config and rules stay JSON under `/etc/zora/*.json`; long-term telemetry is SQLite WAL.

### Core invariants

1. **Zero Lua runtime dependency**: `zora-core` is an arch-specific OpenWrt package (`LUCI_PKGARCH:=$(ARCH_PACKAGES)`) bundling `/usr/sbin/zorad` and `/etc/init.d/zorad`; install/upgrade scripts remove legacy Lua files and never require any Lua runtime or jq package. `zorad` is statically linked against `musl` with no dependency on `libubus.so`, `libubox.so`, `libblobmsg_json.so`, `libbpf.so`, or `libelf.so`.
2. **Never interrupt the LAN**: scheduled paths never run `fw4 reload`, `dnsmasq restart`, or any service restart. `dnsmasq` changes use `chmod 644` + `SIGHUP`; nftables changes use validated atomic `nft -c -f -` / `nft -f -` batches.
3. **Never block a trusted proxy**: addresses in `/etc/zora/trusted_proxies.json` are permanently exempt from auto-ban, `realip-patch` accepts forwarding headers only from them, and the External API rate limiter honors `X-Forwarded-For` / `X-Real-IP` only from trusted peers.
4. **Reconcile from scratch**: derived artifacts (`zora_block`, `zora_limit`, `zora_tag`, DSCP maps, honk bypass include) are rebuilt declaratively; deleting a rule deletes its entries.
5. **Honest shadow mode**: `--read-only` rejects all writes and internal RPCs before handler entry and keeps schedulers 100% passive — no `history.db`/`logs.db` creation or mutation, no JSON import, no nftables/dnsmasq writes.
6. **Monotonic time for logic**: timers, rates, cooldowns, supervisor backoff and pre-NTP temporary-ban deadlines use `std::time::Instant` / monotonic deadlines; wall clock is limited to display timestamps and DB day/hour keys.
7. **Flash wear protection**: high-frequency samples live in memory and `/tmp/zora-*` (tmpfs); SQLite writes are batched on the 900s checkpoint and graceful shutdown, never on the 1s/2s hot path.

---

## 2. Unified Workspace (11 packages)

`zorad/Cargo.toml` is a single Cargo workspace containing the `zorad` binary plus ten crates (11 packages total). `zora-core` is split into `rpc/` and `scheduler/` modules; five newer crates are implemented and unit/integration-tested in this workspace, with host wiring tracked honestly below.

| Package / crate | Status | Responsibility |
|---|---|---|
| `zorad` (`zorad/src/main.rs`) | Wired | CLI (`serve`, `token create|list|revoke`, `realip-patch`, `--version`, `--help`), config flags, dual transport startup, signal handling, final WAL/state flush |
| `zora-core` | Wired | Shared async dispatcher, state, schedulers, storage, kernel reconciliation (layout below) |
| `zora-ubus` | Wired | Pure-Rust `ubus` wire protocol + `blobmsg` codec server/client; no `libubus.so` |
| `zora-api` | Wired | `axum 0.8` HTTP/WS External Panel API on `127.0.0.1:9530` |
| `zora-ebpf` | Wired | `aya 0.16` CO-RE TCX L2/L3 observer, passive DNS ringbuf, PERCPU maps, fallback state |
| `zora-geoip` | Wired | Offline `ip2region` `.xdb` GeoIP manager |
| `zora-module` | SDK ready; host broker planned/in progress | L1/L2 module trait, strict manifest, Ed25519 verifier, UDS framing + `SO_PEERCRED`, `openat2` confinement, atomic installer, supervisor backoff, fixed broker ACL constants |
| `zora-module-example` | Example/test | Minimal low-privilege L2 reference module (`ui/index.html` + external `ui/index.js` postMessage bridge) |
| `zora-ctnetlink` | Crate ready; host integration in progress | Pure-Rust `nfnetlink`/`ctnetlink` parser, delta tracker, dump loop (`NLM_F_DUMP_INTR`), flow-offload detection |
| `zora-logs-db` | Crate ready; host wiring in progress | Dedicated `logs.db` WAL SQLite high-churn rings + gzip timeslice blob store |
| `zora-device-id` | Crate ready; host RPC/UI wiring in progress | Opaque `DeviceId`, `IdentityMode`, dual-stack resolver, reversible merge/undo, nftables match emitter |

### 2.1 `zora-core` layout

- **`rpc/` split**: `mod.rs` (`ZoraDispatcher`, `ZoraConfig`, shared state, history DB handle, storage tier cache, monotonic demand tracking), `dispatch.rs`, `devices.rs`, `system.rs`, `telemetry.rs`, `helpers.rs`, tests.
- **Domain RPC modules**: `rpc_appid.rs`, `rpc_policy.rs`, `rpc_security.rs`, `rpc_system.rs`, `rpc_telemetry.rs`, `rpc_write_{apps_feeds,config,firewall,notify,proxy_wg,qos_domains}.rs`, `write_util.rs`.
  - `68` read-only RPCs (`18` M1 + `50` M2), `88` admin write RPCs, `10` internal-only RPCs (blocked on `:9530`).
  - Read-only methods include `flowlog`, `snapshotslice`, `dnslog`, `autodirectstatus`, and PR #24 storage fields on `capabilities` / `storagestatus`: `sqlite_only`, `history_mode`, `storage_tier`, `history_db_path`, `active_history_db_path`, `configured_history_db_path`, `restart_required`.
- **`scheduler/` split**: `runner.rs` (in-process Tokio loop), `honk_poll.rs` (1s while a 1s live viewer is demanded / 2s idle honk + conntrack poll, 10s QoS refresh, 15s WAN pulse/presence, 55s tick, 6h wallpaper), `appstats.rs`, `presence.rs`, `maintenance.rs`, `parsers.rs`, tests. `--read-only` keeps all loops passive.
- **Storage/state**: `state.rs` (atomic JSON state, `StorageTier`, memory watermarks), `history_db.rs`, `app_ledger.rs`, `timeslice.rs`, `snapshot.rs` (1s `arc-swap` single-flight hub for 4 heavy telemetry RPCs), `ringlog.rs`, `wal.rs` (append-only delta WAL in `/tmp/zora-v4-wal`), `nft_batch.rs`, `netlink.rs`, `honk.rs`, `realip.rs`, `dns_fallback.rs`.

### 2.2 Dual transport & permanent `/ubus` RPCs

- **Transport A — `zora-ubus`** on `/var/run/ubus/ubus.sock`: dedicated server socket registers `zora.core` in primary mode (`zora.v4` + `--read-only` in shadow mode); independent client sockets invoke system objects. Method signatures include `ubus_rpc_session`; replies frame `UBUS_MSG_DATA` + `UBUS_MSG_STATUS`; `UBUS_MAX_MSGLEN = 1048576` is enforced.
- **Transport B — `zora-api`** on `127.0.0.1:9530` (`--http-bind` overridable, intended behind Lucky TLS `:1443`):
  - `GET /api/v1/health` (public), `GET /api/v1/schema`, `POST /api/v1/rpc/{method}`, `POST /api/v1/ws-ticket`, `GET /api/v1/ws`.
  - Bearer tokens (`zora_tok_<base64url>`) stored as SHA-256 digests in `/etc/zora/api_tokens.json` (`0600`), constant-time verification, `readonly` vs `admin` scopes.
  - Strict CORS/Origin allowlist (no `*`), auth-failure rate limit, 1 MiB request body cap, gzip for JSON bodies ≥ 1024 bytes, weak `ETag: W/"<16hex>"` + `304` on read-only schema/RPC responses only.
  - Planned module broker routes (`/api/v1/modules...`) are marked `x-status: planned` in `docs/openapi-v4.yaml` and are not live yet; see [`docs/module-sdk.md`](module-sdk.md).
- **Frontend transport rule**: `luci-theme-zora` keeps **all RPC reads and writes permanently on LuCI `/ubus`**. WebSocket is used only for the real `zora-api` telemetry stream, and only when explicitly opted in (`window.__ZORA_WS_URL` or standalone token/ticket). Stock LuCI pages never probe an implicit WS endpoint.

### 2.3 WebSocket contract (`/api/v1/ws`)

- **No permanent secrets in query strings**: `?token=` / `?access_token=` is rejected `400`. Use either a single-use **30-second** ticket from `POST /api/v1/ws-ticket` (`?ticket=...`) or first-frame auth within **3 seconds** (`{"type":"auth","token":"zora_tok_..."}`). Missing/invalid/expired auth closes with code **`4001`**.
- **Authentication acknowledgement**: after auth, server sends `{"type":"auth_ok","scope":"readonly"|"admin"}` before any telemetry. Clients must not mark WS active before `auth_ok`.
- **Telemetry frames**: 1 Hz full/delta stream, `30`-tick full checkpoint:
  - `{"type":"telemetry","mode":"full","seq":N,"data":{...}}`
  - `{"type":"telemetry","mode":"delta","seq":N,"base_seq":M,"patch":{...}}` (RFC 7396 JSON Merge Patch; deleted keys are `null`; arrays replaced wholesale).
- **Client controls**: `{"type":"resync"}` requests an immediate full frame; `{"type":"subscribe","delta":bool,"want_1s":bool,"interval":N,"poll_sec":N,"sample_sec":N}` controls delta mode and on-demand 1s sampling. Broadcast lag forces a full checkpoint.
- **Frontend fallback**: on 4001/auth/ticket failure or static-ticket burn, `zora/rpc.js` latches permanent `/ubus` fallback; after an authenticated drop it reconnects with capped backoff (max 30s). It merges full/delta snapshots locally and exposes `wsResync()` / `wsSubscribe()`.

---

## 3. Storage: SQLite-only history + dual-DB design

Config and rules remain JSON in `/etc/zora/*.json`. Only long-term telemetry history lives in SQLite.

### 3.1 `history.db` (wired in `zora-core`)

- SQLite WAL (`<state_dir>/history.db` or validated absolute external `history_db_path`) with `auto_vacuum=INCREMENTAL`, `synchronous=NORMAL`, `busy_timeout=5000`, `cache_size=-2000`.
- Tables cover 1m/1h/1d traffic, app hourly/daily, ledger devices and presence history. `meta.sqlite_only == "1"` gates SQLite-only history; legacy full-cycle JSON history writes are skipped, while config/rules JSON is untouched.
- Writes are batched in single transactions on the 900s checkpoint and graceful shutdown (`wal_checkpoint(TRUNCATE)` + incremental vacuum), never on the live hot path.
- Corrupt DBs are quarantined with sidecars; live read-only opens use `mode=ro` when `-wal` exists (including 0-byte), while `immutable=1` is only for explicit static snapshots with no WAL.
- Optional external path migration runs flush → `VACUUM INTO` temp → sidecar move → atomic rename → reopen → handle swap inside one blocking task; failures roll policy back and expose `active_history_db_path` / `configured_history_db_path` / `restart_required`.
- Adaptive `StorageTier` (`state.rs`): `tiny` (`<384 MB RAM` or `<32 MB free`), `balanced` (`<1 GB RAM` or `<256 MB free`), `archive` (`>=1 GB RAM` and `>=256 MB free`). `tiny` uses lower retention/ring caps and keeps high-churn logs on tmpfs.
- `--read-only` never creates or modifies `history.db`, never runs JSON import, and opens an existing DB read-only only.

### 3.2 `logs.db` (crate implemented; host wiring in progress)

- `zora-logs-db` defines a separate high-churn SQLite WAL database with bounded rings `dns_log`, `flow_log`, `evlog` and a gzip-compressed `timeslice_blobs` table (`BlobStore`).
- Tier-aware path: `tiny` → `/tmp/zora-logs.db`; `balanced` / `archive` → `logs.db` beside `history.db`.
- Isolation prevents short-retention log churn from bloating the long-term `history.db`. Open/backup/corruption handling uses typed `LogsError`, `quick_check` classification, `VACUUM INTO` staging, `OpenLock` (`O_NOFOLLOW|O_NONBLOCK`), and strict read-only behavior. Host RPC/scheduler wiring into `zorad` is not yet merged on this branch.

---

## 4. CO-RE eBPF, `honk` coexistence & fallbacks

### 4.1 TCX pipeline

- `zorad/ebpf/zora_tcx.bpf.c` compiles with `clang -O2 -g -target bpf -mcpu=v3` preserving BTF (never strip `-g`), embedded in `zorad` and loaded by `aya 0.16` with lazy system BTF (0 field relocations).
- L2 programs (`ARPHRD_ETHER`: `br-lan`, VLANs) peel up to 2 VLAN tags; L3 programs (`ARPHRD_NONE`: `wg0` / WireGuard) inspect the first nibble directly and never cast Ethernet headers.
- TCX attaches with `BPF_F_BEFORE` and returns **`TCX_NEXT (-1)`** on every path — never `TCX_PASS` (would skip `honk`) or `TCX_DROP` (drops belong in nftables). Bridge slaves, `pppoe-*`, `ifb-*`, `lo`, `dae*`, `sit*`, `teql*` and PPPoE parent NICs are skipped.
- PERCPU maps (`GLOBAL_STATS`, `IP_STATS` dual-stack `struct ip_key`) avoid cross-core contention; UDP/53 packets are copied to a bounded `DNS_EVENTS` ring buffer for passive learning. Unsupported kernels or `--no-ebpf` fall back cleanly (`ebpf.mode = "fallback"`).

### 4.2 Pure-Rust fallbacks (no `tcpdump` fork)

- **Passive DNS on older kernels / `--no-ebpf`**: Linux `AF_PACKET` `SOCK_DGRAM` + kernel cBPF (`SO_ATTACH_FILTER`) captures IPv4/IPv6 UDP source port 53 responses; `PACKET_IGNORE_OUTGOING` is best-effort (ignores `ENOPROTOOPT` on 5.15), receive buffer is capped, and packet masks align with `extract_udp53_dns_payload`. If `CAP_NET_RAW` is unavailable, dnsmasq `logread -f` query/reply lines feed the same bounded DNS cache.
- **Netlink**: `netlink.rs` speaks raw `AF_NETLINK` for rtnetlink neighbor/address dumps and read-only nfnetlink nftables queries (with `nft` subprocess fallback on unsupported/ambiguous sets).
- **Honk client**: pooled HTTP/1.1 keep-alive client to `127.0.0.1:9527` and optional Clash API, bounded body/timeouts, single reconnect on stale EOF.

### 4.3 4-way traffic and DSCP limits

- Direct flows come from conntrack/TCX; proxied flows come from honk native + Clash-compatible `/connections`. The two honk APIs do not share connection IDs, so joins use the four-tuple `srcIP:srcPort|dstIP:dstPort` (plus L4 protocol), never `id`.
- A 5-tuple claimed by honk is accounted exclusively to `proxy_in`/`proxy_out` to avoid double counting. Remote `wg0` peers are first-class clients with WAN-exit directions; private LAN/ULA traffic is excluded.
- `honk` terminates intercepted TCP and opens a fresh outbound socket, so per-app DSCP applies only to direct/bypassed traffic (e.g. game UDP), never proxied TCP. This is a kernel behavior shared by OpenClash/honk and is not promised as proxied per-app shaping.
- `qosmate` remains upstream: `zora_tag` (postrouting -160) washes untrusted client DSCP and tags before `qosmate`'s `dscptag` (-150); DSCP→HFSC mapping stays `ef/cs5→1:11`, `cs4/af41→1:12`, `cs0→1:13`, `af11/cs2→1:14`, `cs1→1:15`.

---

## 5. Kernel reconciliation, real-IP patch & monotonic runtime

- **`nft_batch.rs`**: validates every identifier/interface/MAC/CIDR/port/comment/rate bound, rejects injection, pipes `nft -c -f -` dry-run then `nft -f -` apply over stdin (no temp files), and reconciles derived tables/sets from scratch. Standalone tables remain `inet zora_block`, `inet zora_limit`, `inet zora_tag`; `/etc/nftables.d/*.nft` only contains bare chains/sets.
- **`realip.rs` / `zorad realip-patch`**: pure-Rust idempotent patcher for `/usr/share/ucode/luci/dispatcher.uc` supporting OpenWrt 23.05/24.10/25.12 `readfile` import layouts. It validates forwarded headers against `trusted_proxies.json` and `/proc/net/nf_conntrack`, rejects symlinks/non-regular inputs, writes atomically with `O_NOFOLLOW`, sets `0644`, fsyncs file + parent, and preserves `.zora-orig`. Package post-install and `zora-update` invoke it after binary placement.
- **Monotonic timers/rates**: scheduler cadence, cache TTLs, flow rates, cooldowns, pre-NTP ban deadlines, retry backoff and supervisor state use monotonic `Instant`/deadlines. Wall clock (`SystemTime`/`now_unix_secs`) is used only for persisted timestamps and day/hour keys.
- **Schedulers**: writable mode runs boot-time `sync` + `schedeval`, supervised `logread -f`, 1s base ticker (honkpoll every 1s while a live 1s viewer is active, else 2s), 10s QoS refresh, 15s WAN pulse + presence, 55s maintenance tick, and startup + 6h wallpaper refresh. Shutdown flushes WAL/dirty state and exits cleanly; `--read-only` is passive.

---

## 6. Device identity, ctnetlink & module SDK (workspace crates)

### 6.1 `zora-device-id`

- Opaque `DeviceId` (`dev_<32 lowercase hex>`) avoids raw MAC/IP foreign keys. `IdentityMode` is `mac` or `ip`; Docker `02:42:*` and detected shared MACs (AP/repeater) default to `Ip`, while normal private Wi-Fi locally-administered MACs remain `Mac` unless shared or explicitly pinned.
- Shared-MAC detection uses monotonic grace/TTL, per-IP split on shared MACs, IPv6 privacy correlation per non-shared MAC, and sticky `known_shared` protection against cap eviction.
- Merges preserve immutable base records with exact reversible undo in any order; `emit_nft_match` returns one match expression per L3 family (`ip saddr` / `ip6 saddr` in IP mode; sorted `ether saddr { ... }` for alias MACs) and fails closed on unsafe/empty sets.
- Host RPC/UI hooks (`devicepinmode`, `devicemerge`, `devicemergeundo`, identity badges) are in progress/planned; crate is tested standalone.

### 6.2 `zora-ctnetlink`

- Typed UAPI parser (no JSON DOM), `Option` byte counters so missing counters never look like resets, `NLM_F_DUMP_INTR` surfaced through `DumpResult`, bounded dump loops and `detect_flow_offload` for software/hardware offload awareness.
- Offloaded flows may bypass TC/TCX after the first packet, so host integration must prefer conntrack counters + interface statistics reconciliation rather than trusting TCX alone. Crate is implemented/tested; host wiring is in progress.

### 6.3 `zora-module` / `zora-module-example`

- L1 modules implement `ZoraModule` in-process; L2 modules run as low-privilege processes over UDS (`hello` → `status`/`read`/`write` → `stop`) with `SO_PEERCRED`, `openat2` confinement, strict manifest validation (`deny_unknown_fields`, safe paths, no `.svg` UI), Ed25519 verification, atomic staging/rollback and supervisor crash backoff/circuit breaker.
- Fixed broker methods are `module_list`, `module_status`, `module_read`, `module_write`, `module_manage`; HTTP planned routes are `/api/v1/modules...` (`x-status: planned`). Host routing and `Settings -> Modules` UI are tracked separately; see [`docs/module-sdk.md`](module-sdk.md).

---

## 7. External Panel API & OpenAPI contract

- [`docs/openapi-v4.yaml`](openapi-v4.yaml) is the canonical OpenAPI 3.1 contract for the live routes (`/api/v1/health`, `/api/v1/schema`, `/api/v1/rpc/{method}`, `/api/v1/ws-ticket`, `/api/v1/ws`) and CORS `OPTIONS 204`. `test/check_openapi.mjs` validates structure, unique operationIds, `$ref` resolution and cross-checks live routes against `zora-api/src/router.rs`; drift fails CI.
- Planned module broker routes are marked `x-status: planned` and never presented as live. Any future host wiring must preserve the fixed broker contract and update the OpenAPI document in the same change.
- Quickstart: `zorad token create --name panel --scope readonly|admin`, call `GET /api/v1/schema`, `POST /api/v1/rpc/{method}`, or mint a 30s ticket via `POST /api/v1/ws-ticket` then connect `/api/v1/ws?ticket=...`; never put permanent tokens in WS query strings. See [`docs/api.md`](api.md) for the full 166-RPC table.

---

## 8. Packaging, service lifecycle & zero-Lua deployment

- **Arch-specific APK**: `Makefile` sets `LUCI_PKGARCH:=$(ARCH_PACKAGES)` and `zora-core` requires `/usr/sbin/zorad` at build/install time. CI builds target-matching `zorad-<arch>-musl` artifacts (x86_64/aarch64) before APK compilation; release archives include the matching static binary.
- **Service**: `/etc/init.d/zorad` uses procd (`START=11`, `STOP=85`, respawn, `term_timeout 10`, `nofile=4096`), reads `/etc/zora/zorad.conf` (`ZORAD_MODE=primary|shadow`, `ZORAD_HTTP`, `ZORAD_HTTP_BIND`, `ZORAD_EXTRA_ARGS`), and exposes `status_detail`. Primary mode registers `zora.core`; shadow mode registers `zora.v4` with `--read-only`. There is no rollback to a Lua runtime; recovery is via package reinstall/previous binary backup and `luci-theme-bootstrap`.
- **Hot update**: `zora-update` verifies SHA-256, pre-flights the target-arch `zorad --version`, installs `/usr/sbin/zorad` atomically, preserves `/etc/zora/*.json`, runs `zorad realip-patch`, and never restarts `fw4`/`dnsmasq`.
- **Legacy cleanup**: package post-install/pre-remove and installers idempotently remove old Lua files and legacy init scripts while preserving `/etc/zora` state on normal upgrades.

---

## 9. Build, test & benchmark status

```sh
# From repository root
cd zorad
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cd ..
node test/check_openapi.mjs
node test/pbt_js.mjs
```

- Never commit compiled binaries (`zorad`, `*.bpf.o`); `.gitignore` excludes `zorad/target/`, `zorad/out/`, and BPF objects.
- Build CI compiles target-matching `zora_tcx.bpf.o` with `-mcpu=v3`, builds static `musl` `zorad-<arch>-musl`, asserts static linkage, and feeds the APK/release packaging jobs.
- Live benchmarks: **T4B final PVE benchmark recalibration is pending**. Earlier provisional numbers in READMEs are historical context only; do not fabricate or present unmeasured figures as final.
