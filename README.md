<div align="center">

<img src="luci-theme-zora/htdocs/luci-static/zora/logo.svg" width="68" height="68" alt="Zora Logo" />

<h1>Zora <sub>v4.2.0</sub></h1>

<p>
  <strong>解耦式 OpenWrt Liquid Glass 遥测控制台与纯 Rust + CO-RE eBPF 访问控制引擎</strong><br />
  <sub>Decoupled OpenWrt Liquid Glass Telemetry Console &amp; Pure-Rust + CO-RE eBPF Access Control Engine (<code>zora-core</code> / <code>zorad</code> + <code>luci-theme-zora</code>)</sub>
</p>

<p>
  <a href="https://zora-demo.smoong10.workers.dev/"><img src="https://img.shields.io/badge/Live%20Demo-Cloudflare-F38020?style=flat-square" alt="Live Demo" /></a>
  <a href="https://github.com/rheatin/Zora/releases/latest"><img src="https://img.shields.io/github/v/release/rheatin/Zora?style=flat-square&color=2563EB" alt="Latest Release" /></a>
  <a href="https://github.com/rheatin/Zora/actions/workflows/build.yml"><img src="https://img.shields.io/github/actions/workflow/status/rheatin/Zora/build.yml?style=flat-square&label=Build%20%26%20Release" alt="Build and Release CI" /></a>
  <a href="https://github.com/rheatin/Zora/actions/workflows/v4-build.yml"><img src="https://img.shields.io/github/actions/workflow/status/rheatin/Zora/v4-build.yml?style=flat-square&label=v4%20Rust%2FeBPF" alt="v4 Rust/eBPF CI" /></a>
  <img src="https://img.shields.io/badge/OpenWrt-24.10%2B%20%2F%2025.12%2B-0D9488?style=flat-square" alt="OpenWrt 24.10+ / 25.12+" />
  <img src="https://img.shields.io/badge/Stack-Rust%20%2B%20CO--RE%20eBPF%20%2B%20Zero--Build%20JS-475569?style=flat-square" alt="Rust + CO-RE eBPF + Zero-Build JS" />
  <a href="LICENSE"><img src="https://img.shields.io/badge/License-Apache--2.0-059669?style=flat-square" alt="Apache-2.0 License" /></a>
</p>

<p>
  <a href="#preview">界面预览 · Preview</a> ·
  <a href="#highlights">核心架构 · Highlights</a> ·
  <a href="#requirements">前置环境 · Requirements</a> ·
  <a href="#features">功能与依赖 · Features</a> ·
  <a href="#install">安装与回滚 · Install</a> ·
  <a href="#architecture">内核流水线 · Pipeline</a> ·
  <a href="#benchmark">实机基准 · Benchmarks</a> ·
  <a href="#cli">诊断与测试 · CLI &amp; Tests</a> ·
  <a href="docs/api.md">API (165 RPCs)</a> ·
  <a href="https://zora-demo.smoong10.workers.dev/">在线演示 · Live Demo</a>
</p>

<br />

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/dashboard-dark.webp" />
  <source media="(prefers-color-scheme: light)" srcset="docs/assets/dashboard-light.webp" />
  <img src="docs/assets/dashboard-dark.webp" alt="Zora v4.2.0 Dashboard Preview" width="100%" />
</picture>

<p><sub>Apple Ambient Mesh 画布 · 三层 Liquid Glass · 纯 Rust + CO-RE eBPF 遥测 · 截图数据已脱敏<br />Apple Ambient Mesh Canvas · Three-Layer Liquid Glass · Pure-Rust + CO-RE eBPF Telemetry · Sanitized Live Captures</sub></p>

</div>

---

**中文**：Zora `v4.2.0` 是一套面向 OpenWrt 24.10+ 与 25.12+ 的解耦式路由器控制台与内核守护引擎，由 **`zora-core`（单一静态 `musl` 二进制 `zorad` + 内嵌 CO-RE eBPF TCX，完整保留 v3 Lua 一键回滚）** 与 **`luci-theme-zora`（零构建 Liquid Glass LuCI 主题壳）** 组成。在一块 12 列高密度 Bento 画布上，持续回答家庭与实验室路由器的三个核心问题：**谁在网内、流量去往何处、谁被允许接入**。

**English**: Zora `v4.2.0` is a decoupled router console and kernel guardian for OpenWrt 24.10+ and 25.12+, pairing **`zora-core` (single static-pie `musl` daemon `zorad` with embedded CO-RE eBPF TCX + instant 1-command v3 Lua rollback)** with **`luci-theme-zora` (zero-build Liquid Glass LuCI theme shell)**. Across a dense 12-column Bento canvas, it continuously answers three core questions: **who is on the network, where traffic goes, and who is allowed in**.

---

<a id="preview"></a>
## ✨ 界面预览 / Visual Preview

### Dark / Light 双主题对比 · Dual-Theme Showcase

<table>
  <tr>
    <td width="50%" align="center">
      <img src="docs/assets/dashboard-dark.webp" alt="Zora Dark Liquid Glass" width="100%" />
      <br />
      <sub><strong>暗色 Liquid Glass · Dark Default</strong><br />Apple Ambient Mesh 画布 · 跟随系统 / 暗色 / 浅色无闪烁切换 · Flicker-free Auto/Dark/Light</sub>
    </td>
    <td width="50%" align="center">
      <img src="docs/assets/dashboard-light.webp" alt="Zora Light Frost" width="100%" />
      <br />
      <sub><strong>浅色毛玻璃 · Light Frost</strong><br />日间高对比 0.5px 极细边框 · 双向 LuCI 中英实时同步 · Live ZH/EN LuCI sync</sub>
    </td>
  </tr>
</table>

### 交互与核心功能场景 · Interactive Workflows

<table>
  <tr>
    <td width="50%" align="center">
      <img src="docs/assets/telemetry-dark.webp" alt="Telemetry Cards" width="100%" />
      <br />
      <sub><strong>遥测矩阵 · Telemetry Matrix</strong><br />终端动态 · 4 维历史趋势 · 延迟雷达 · 被动 AppID 排行 / Activity · History · Latency · Passive AppID</sub>
    </td>
    <td width="50%" align="center">
      <img src="docs/assets/topology-switcher-dark.webp" alt="Global Topology and Proxy Switcher" width="100%" />
      <br />
      <sub><strong>全球拓扑与代理切换 · Global Topology &amp; Proxy Switcher</strong><br />离线 SVG 世界地图 · 节点切换与按天账本 / Offline SVG Map · Node Switcher &amp; Daily Ledger</sub>
    </td>
  </tr>
  <tr>
    <td width="50%" align="center">
      <img src="docs/assets/cmdk-dark.webp" alt="Command Palette" width="100%" />
      <br />
      <sub><strong>瞬时命令面板 · Instant <code>⌘K</code> / <code>Ctrl+K</code> Palette</strong><br />0ms 模糊检索任意 LuCI 路由、编排模式与 8 栏设置 / Fuzzy jump to LuCI routes, Layout &amp; Settings</sub>
    </td>
    <td width="50%" align="center">
      <img src="docs/assets/login-dark.webp" alt="Liquid Glass Login" width="100%" />
      <br />
      <sub><strong>Liquid Glass 登录页 · Glassmorphic Login</strong><br />纯色 / Bing 每日壁纸 / 自定义上传壁纸 / Solid, Bing Daily, or Custom Upload Wallpaper</sub>
    </td>
  </tr>
</table>

### 移动端原生手势适配 · Mobile-First Experience (`390×844`)

<table>
  <tr>
    <td width="300" align="center" valign="middle">
      <img src="docs/assets/mobile-dark.webp" width="280" alt="Zora Mobile View" />
    </td>
    <td valign="middle">
      <ul>
        <li><strong><code>390×844</code> 零横向溢出 / Zero Horizontal Overflow</strong>：卡片、波形图与表格按视口密度重排，告别原生 LuCI 移动端缩放与横向滚动。<br /><sub>Every card, waveform, and table reflows cleanly to mobile viewports without pinch-zooming.</sub></li>
        <li><strong>单列 Bento 流 / Single-Column Bento Flow</strong>：桌面 12 列栅格自动折叠为紧凑单列，保留全部核心指标与单指触控区。<br /><sub>12-column desktop grid collapses into a thumb-friendly single-column stream.</sub></li>
        <li><strong>悬浮底部 Dock / Floating Bottom Dock</strong>：拇指区快捷切换总览、编排、全路由系统菜单与 8 栏设置中心。<br /><sub>One-thumb access to Overview, Layout Editor, Full LuCI Menu, and 8-Tab Settings.</sub></li>
        <li><strong>原生下拉手势抽屉 / Gesture-Driven Bottom Sheets</strong>：设备透视、时刻透视、拓扑切换与系统菜单均支持下拉阻尼关闭。<br /><sub>Inspectors, Time-Slice, and node switchers open as swipe-to-dismiss bottom sheets.</sub></li>
      </ul>
    </td>
  </tr>
</table>

---

<a id="highlights"></a>
## 🌟 核心特性与架构 / Core Highlights

<table>
  <tr>
    <td width="50%" valign="top">
      <strong>🦀 纯 Rust + CO-RE eBPF 引擎（<code>zorad</code>）+ v3 一键回滚</strong><br />
      <strong>Pure-Rust + CO-RE eBPF Engine + Instant v3 Fallback</strong><br /><br />
      • 单一静态链接 <code>static-pie musl</code> 二进制（约 <code>6.2 MB</code>，支持 <code>x86_64</code> / <code>aarch64</code>），运行时<strong>零 <code>libbpf</code> / <code>libelf</code> / <code>clang</code> / Lua 依赖</strong>。<br />
      <sub>Single ~6.2 MB static-pie musl binary (<code>x86_64</code> &amp; <code>aarch64</code>) with zero runtime <code>libbpf</code>, <code>libelf</code>, <code>clang</code>, or Lua dependencies.</sub><br />
      • 双传输层同时暴露 <strong>165 个 RPC</strong>：原生 OpenWrt <code>ubus</code>（<code>zora.core</code>）+ <code>axum 0.8</code> 外部面板 HTTP/WS API（<code>127.0.0.1:9530</code>）。<br />
      <sub>165 RPCs over dual transport: native OpenWrt <code>ubus</code> + <code>axum 0.8</code> <code>:9530</code> HTTP/WS External Panel API.</sub><br />
      • 完整保留 v3 Lua 后端，执行 <code>/etc/init.d/zorad rollback</code> 即可秒级回滚。<br />
      <sub>Instant 1-command rollback to the v3 Lua stack via <code>/etc/init.d/zorad rollback</code>.</sub>
    </td>
    <td width="50%" valign="top">
      <strong>🧩 能力自适应双包架构</strong><br />
      <strong>Capability-Adaptive Dual-Package Architecture</strong><br /><br />
      • <strong><code>luci-theme-zora</code></strong>（<code>--theme-only</code>）完全解耦，零后端依赖，可独立作为零构建 Liquid Glass LuCI 主题运行，并保留 <code>luci-theme-bootstrap</code> 回退。<br />
      <sub><code>luci-theme-zora</code> runs standalone with zero backend dependencies while preserving <code>luci-theme-bootstrap</code> fallback.</sub><br />
      • <strong><code>zora-core</code></strong> 启动后自动通过 <code>capabilities</code> 探测宿主机组件（代理、QoSmate、WireGuard、eBPF、GeoIP 等），前端动态裁剪卡片并展示三态插件指示器。<br />
      <sub>Auto-probes installed services via <code>capabilities</code>, hiding unavailable cards and showing 3-state plugin indicators.</sub>
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <strong>🛡️ 零中断内核安全防线</strong><br />
      <strong>Zero-Disruption Kernel Safety</strong><br /><br />
      • 三张独立 <code>nftables</code> 表（<code>inet zora_block</code> / <code>inet zora_limit</code> / <code>inet zora_tag</code>），全链路<strong>零 <code>fw4 reload</code>、零 <code>dnsmasq restart</code></strong>（仅 <code>SIGHUP</code> 热加载）。<br />
      <sub>Three standalone <code>nftables</code> tables; never triggers <code>fw4 reload</code> or <code>dnsmasq restart</code> (<code>SIGHUP</code> only).</sub><br />
      • <strong><code>domains.json</code> 失效闭环保护（Fail-Closed）</strong>：遇到损坏 JSON 拒绝覆写，绝不误清空 113k+ 条域名规则；严格豁免 <code>trusted_proxies.json</code> 反代白名单。<br />
      <sub>Fail-closed <code>domains.json</code> never truncates 113k+ rules on corruption; strict <code>trusted_proxies.json</code> exemption prevents self-lockout.</sub>
    </td>
    <td width="50%" valign="top">
      <strong>⚡ v4.2.0 生产级资源调优</strong><br />
      <strong>Production-Tuned Efficiency (v4.2.0)</strong><br /><br />
      • <strong>自适应 RSS 水位线</strong>（<code>MemTotal</code> 的 <code>8%</code> 软水位 / <code>12%</code> 硬水位，实机空闲 <code>0</code> 次触发），告别低内存 OOM。<br />
      <sub>Adaptive RSS watermarks (<code>8% soft / 12% hard</code> of <code>MemTotal</code>, 0 idle hits).</sub><br />
      • <strong>约 95% 闪存写入削减</strong>：1 小时 <code>.jsonl.gz</code> 环状日志检查点 + tmpfs <code>/tmp/zora-login.log</code>。<br />
      <sub>~95% flash write reduction via 1-hour <code>.jsonl.gz</code> ringlog checkpoints and tmpfs <code>/tmp/zora-login.log</code>.</sub><br />
      • 无锁 <code>spawn_blocking</code> 时刻透视冷归档查询，高频热点 RPC 提速 <strong>5–16×</strong>。<br />
      <sub>Lock-free <code>spawn_blocking</code> Time-Slice archive queries and 5–16× faster hot RPCs.</sub>
    </td>
  </tr>
</table>

---

<a id="requirements"></a>
## 🧭 系统环境与核心前置条件 / System Requirements & Core Prerequisites

| 维度 · Dimension | 要求与说明 · Requirement & Details | 降级策略 · Graceful Degradation |
|---|---|---|
| **架构与安装包**<br />Arch & Packages | **`x86_64`** / **`aarch64`**（`zorad` 静态 `musl` 二进制）。<br />CI 发布 OpenWrt 25.12+ `.apk`（`x86_64`、`aarch64_cortex-a53`）与全版本通用 `.tar.gz`。<br /><sub>`x86_64` / `aarch64` static musl `zorad`; `.apk` for `x86_64` &amp; `aarch64_cortex-a53`, plus universal `.tar.gz` for OpenWrt `23.05 / 24.10 / 25.12+`.</sub> | 其他架构可通过通用 `.tar.gz` + `install.sh --v3` 自动落回 v3 Lua 后端，或 `--theme-only` 仅装主题。<br /><sub>Other architectures fall back to v3 Lua via `--v3`, or run `--theme-only`.</sub> |
| **OpenWrt 版本**<br />OpenWrt Release | **首选 `25.12+`**（`apk` 包管理器、`ubusd` 1 MiB 消息上限）；**兼容 `23.05 / 24.10`**（`opkg`，通过通用 `.tar.gz` + `install.sh` 部署）。<br /><sub>Primary: `25.12+` (`apk`, `1 MiB` `ubusd` payload limit). Supported: `23.05 / 24.10` (`opkg`) via `.tar.gz` + `install.sh`.</sub> | `get-zora.sh` 与 `install.sh` 自动识别 `apk` / `opkg`。<br /><sub>Installers auto-detect `apk` vs `opkg`.</sub> |
| **Linux 内核与 eBPF**<br />Kernel & CO-RE eBPF | **Linux `6.6+`** 启用内嵌 CO-RE eBPF TCX（`zora_tcx.bpf.o`，`LinkOrder::first()`，**0 条 CO-RE 重定位** -> 无需加载 `/sys/kernel/btf/vmlinux`，无加载期内存尖峰），与 `honk` 无缝共存。<br /><sub>Linux `6.6+` enables embedded CO-RE eBPF TCX (`zora_tcx.bpf.o`, `LinkOrder::first()`, 0 CO-RE relocations → no `/sys/kernel/btf/vmlinux` RAM spike), coexisting safely with `honk`.</sub> | **内核 `< 6.6`** 或 `--no-ebpf` 自动降级为 `ebpf.active: false` 而不崩溃，回退至 `nf_conntrack` + `dnsmasq logqueries` / `tcpdump`。<br /><sub>Kernels `< 6.6` or `--no-ebpf` degrade cleanly to `ebpf.active: false` (conntrack + `dnsmasq logqueries` / `tcpdump`).</sub> |
| **内存分档自适应**<br />Adaptive RAM Tiers | • **功能画像 Profile**：`< 512 MB` 默认 `Light`（`presence`、`wg`）；`>= 512 MB` 推荐 `Full`（全部 8 模块）。<br />• **域名规则上限 Domain Cap**：`<256 MB`→`15k` · `256–511 MB`→`30k` · `512–1023 MB`→`60k` · `>=1024 MB`→`150k`。<br />• **时刻透视 1m 内存环 Time-Slice Ring**：`<512 MB`→`6h / 20 flows`；`>=512 MB`→`24h / 50 flows`（最高可配 `48h / 500 flows`）。<br />• **自适应 RSS 水位线 Watermarks**：`soft = clamp(8% MemTotal, 96–160 MiB)`，`hard = clamp(12% MemTotal, 128–256 MiB)`（如 2 GB 路由→`158 / 238 MiB`；256–512 MB→`96 / 128 MiB`）。 | 所有上限均按 `/proc/meminfo` 自动缩放，可在 `设置 → 系统 → 数据与存储` 手动微调。<br /><sub>Auto-scaled from `/proc/meminfo`; tunable in `Settings → System → Storage &amp; Data`.</sub> |
| **核心基础组件**<br />Core Base Packages | `nftables`（`nft 1.1.6+`、`nf_tables`、`nf_conntrack`）、`dnsmasq`（`2.93+`，支持 `SIGHUP` 重载 `servers-file`）、`ubusd` / `rpcd`、`uhttpd` + LuCI（`uhttpd-mod-ubus`）；HTTPS 订阅/通知/热更新需 `curl` + `ca-bundle`。<br /><sub>`nftables` (`1.1.6+`, `nf_tables`, `nf_conntrack`), `dnsmasq` (`2.93+` for `SIGHUP` `servers-file`), `ubusd` / `rpcd`, `uhttpd` + LuCI (`uhttpd-mod-ubus`); `curl` + `ca-bundle` for HTTPS feeds/alerts/updates.</sub> | 仅安装 `luci-theme-zora` 时仅需 `+luci-base`，零其他依赖。<br /><sub>`--theme-only` requires only `+luci-base`.</sub> |

<details>
<summary><strong>📦 展开查看：一键安装基础与可选依赖命令 / One-Line Dependency Install (apk &amp; opkg)</strong></summary>

```sh
# OpenWrt 25.12+ (apk)
apk update
apk add luci-base rpcd ubus uci uhttpd-mod-ubus nftables firewall4 kmod-nf-conntrack \
  dnsmasq curl ca-bundle ip-tiny luci-theme-bootstrap
# Optional / 按需可选：jq (Auto-Direct), tcpdump (kernel <6.6 passive DNS), wireguard-tools (WG keygen)
apk add jq tcpdump wireguard-tools

# OpenWrt 23.05 / 24.10 (opkg)
opkg update
opkg install luci-base rpcd ubus uci uhttpd-mod-ubus nftables firewall4 kmod-nf-conntrack \
  dnsmasq curl ca-bundle ip-tiny luci-theme-bootstrap
# Optional / 按需可选
opkg install jq tcpdump wireguard-tools
```

</details>

---

<a id="features"></a>
## 🧩 功能全景与前置条件 / Complete Feature Guide & Prerequisites

> 每一项功能均明确标注 **精确前置条件（Prerequisites）** 与 **无依赖时的降级行为（Graceful Degradation）**，确保任何 OpenWrt 拓扑开箱即稳。
> Every feature lists its **exact prerequisites** and **graceful degradation behavior** so Zora stays clean and error-free on any OpenWrt setup.

### 4.1 14 张 Bento 仪表盘卡片 / 14 Bento Dashboard Cards

主视图采用 12 列可拖拽 Bento 栅格，默认展示 **13 张卡片**，`QoS` 卡片检测到 `qosmate` 后自动启用（亦可在编排模式 `#edit` 手动显隐）。
The 12-column draggable Bento grid shows **13 cards by default**; `QoS` is opt-in and auto-enables when `qosmate` is detected.

| # | 卡片 · Card | 功能说明（中文 / English） | 前置条件 · Prerequisites | 无依赖降级 · Graceful Degradation |
|---|---|---|---|---|
| 1 | **`Clients` / 终端** | 全局 4 向分流条、`/` 搜索、多维排序、与 `History` 联动时间区间、筛选与实时暂停；点击打开 **终端透视抽屉**。<br /><sub>4-way split bar, `/` search, sort, range synced with `History`, filter, live pause; opens Client Inspector.</sub> | `zora-core` + `nf_conntrack`（4 向代理列需代理引擎）<br /><sub>`zora-core` + `nf_conntrack` (proxy columns require proxy engine)</sub> | 无代理引擎时仅展示直连上/下行，隐藏代理分流列。<br /><sub>Shows direct RX/TX only when no proxy engine is present.</sub> |
| 2 | **`Gateway` / 网关** | 健康态、更新气泡、CPU/内存/连接数/磁盘/运行时间、WAN/LAN GeoIP、STUN NAT1/Symmetric 徽章、DNSSEC/AdBlock 状态与 4 项快捷动作（IPv6 / 陌生隔离 / 规则对账 / 放行广告）。<br /><sub>Health state, update pill, CPU/Mem/Conn/Disk/Uptime, WAN/LAN GeoIP, STUN NAT1/Symmetric badge, DNSSEC/AdBlock, 4 quick actions (IPv6 / Lockdown / Sync Rules / Allow Ads).</sub> | 核心开箱即用；GeoIP 需 `.xdb`；STUN 需出站 UDP；IPv6 需 `uci`/`sysctl`/`odhcpd`<br /><sub>Core OOB; GeoIP needs `.xdb`; STUN needs outbound UDP; IPv6 uses `uci`/`sysctl`/`odhcpd`</sub> | 缺 `.xdb` 时跳过归属地；UDP 受限时提示 STUN 不可达；缺 `odhcpd` 跳过 RA 下发。<br /><sub>Omits GeoIP if `.xdb` absent; marks STUN unavailable if UDP blocked.</sub> |
| 3 | **`Real-Time` / 实时** | 镜像 SVG 波形（下行↑ / 上行↓）、全部/代理/直连切换、对称/独立 Y 轴、`3m–All` + 日历、框选缩放与游标回放；点击打开 **时刻透视**。<br /><sub>Mirrored SVG waveform (Download↑ / Upload↓), All/Proxy/Direct, symmetric/split Y, `3m–All` + calendar, brush-zoom, scrubber; opens Time-Slice.</sub> | 核心开箱即用（`honkpoll` 2s 内存环；代理曲线需代理引擎）<br /><sub>Core OOB (2s ring; proxy series requires proxy engine)</sub> | 无代理引擎时仅渲染直连上/下行波形。<br /><sub>Renders direct-only mirrored waveform without proxy engine.</sub> |
| 4 | **`Topology` / 拓扑** | 离线 SVG 世界地图，支持 `All / Egress / Ingress / Ledger` 四视图与 `Global / APAC` 缩放、动态代理/直连/反代/WireGuard/攻击弧线、按天账本配额与节点切换；点击打开 **拓扑详情抽屉**。<br /><sub>Offline SVG world map with All/Egress/Ingress/Ledger modes, Global/APAC views, animated proxy/direct/reverse-proxy/WG/attack arcs, Ledger quota &amp; node switcher; opens Topology Drawer.</sub> | 直连/WAN/攻击弧线开箱即用；代理节点与账本需 `honk`（`:9527` + 可选 Clash `:9090`）、`openclash` 或 `sing-box`；WG 弧线需 WireGuard；坐标针需 `.xdb`<br /><sub>Direct/WAN/Attack OOB; Proxy/Ledger need `honk` (`:9527` + opt. Clash `:9090`), `openclash`, or `sing-box`; WG needs WireGuard; pins need `.xdb`</sub> | 缺失对应组件时隐藏该类弧线与节点切换/账本面板，地图仍正常展示直连与攻击源。<br /><sub>Hides absent arc layers and switcher/ledger; keeps direct &amp; attack map active.</sub> |
| 5 | **`Activity` / 动态** | 24 小时仅跳变记录的终端在线/离线时光轴，支持 `Exact / 5m / 1h` 粒度与会话时长统计；点击打开 **终端透视抽屉**。<br /><sub>24h transition-only client online/offline timeline with Exact/5m/1h granularity and session duration; opens Client Inspector.</sub> | `features.presence = true` + ARP/DHCP/rtnetlink（开箱即用）<br /><sub>`features.presence = true` + ARP/DHCP/rtnetlink (OOB)</sub> | 关闭 `presence` 模块后卡片进入停用提示，零后台轮询。<br /><sub>Shows paused state with zero polling when `presence` is disabled.</sub> |
| 6 | **`History` / 历史** | 与 `Clients` 区间联动的 4 向堆叠柱状图，支持 `Split / Direct` 视图切换；点击任意柱桶打开 **时段终端明细抽屉**。<br /><sub>Stacked 4-way traffic bar chart synced with Clients range, Split/Direct toggle; opens Bucket Client Breakdown Drawer.</sub> | 核心开箱即用（代理堆叠柱需代理引擎）<br /><sub>Core OOB (proxy bars require proxy engine)</sub> | 无代理引擎时退化为直连双色柱状图。<br /><sub>Falls back to direct RX/TX stacked bars.</sub> |
| 7 | **`Latency` / 延迟** | 网络评分徽章、最多 16 个浏览器端 HTTP 探针卡片（冷+热 RTT）、3 路 `sqrt` 延迟曲线（Proxy / WAN / DNS + 丢包率）、缩放与游标；可打开 **分流 IP 自检** 与 **时刻透视**。<br /><sub>Grade badge, up to 16 browser HTTP probe tiles (cold+warm RTT), 3-series sqrt sparkline (Proxy/WAN/DNS + loss), zoom/scrubber; opens Split-Routing IP Check &amp; Time-Slice.</sub> | WAN/DNS TCP/UDP 探针为 Rust 内置开箱即用；Proxy RTT 需 `honk`；站点探针在浏览器 `fetch()` 运行<br /><sub>WAN/DNS probes built into Rust OOB; Proxy RTT needs `honk`; Site Probes run in browser `fetch()`</sub> | 无 `honk` 时隐藏 Proxy RTT 曲线；浏览器离线或目标受 CORS/防火墙阻断仅标记单项超时。<br /><sub>Hides Proxy RTT without `honk`; marks unreachable browser probe tiles individually.</sub> |
| 8 | **`Apps` / 应用** | 被动 AppID 排行，支持 `By App / By Device` 切换、`Today / 7d / Custom` 日历、4 向条形图与 `DSCP / BLOCK` 徽章；点击打开 **应用 / 终端透视抽屉**。<br /><sub>Passive AppID ranking, By App / By Device toggle, Today/7d/Custom calendar, 4-way bars, DSCP/BLOCK badges; opens App / Client Inspector.</sub> | `features.appid = true` + `apps.json` 预设 + DNS 学习（eBPF 或 `dnsmasq`/`tcpdump`）+ `honk`/`conntrack`（严格基于主机名/IP，绝不纯端口猜测）<br /><sub>`features.appid = true` + `apps.json` + DNS learning (eBPF or `dnsmasq`/`tcpdump`) + `honk`/`conntrack` (host/IP only, never port-only)</sub> | 无 DNS 学习时仅靠代理域名与预设 IP 段归因；关闭 `appid` 模块则停止归因。<br /><sub>Uses proxy domains + static prefixes without DNS learning; disables cleanly if `appid` is off.</sub> |
| 9 | **`Flows` / 连接** | 实时四元组连接流，`All / Proxy / Direct / Final` 筛选、快照冻结、GeoIP、行内 AppID 归类与一键封禁域名/IP；可打开 **流归类弹窗** 与 **流历史日志**。<br /><sub>Real-time 4-tuple flows, All/Proxy/Direct/Final filter, freeze, GeoIP, inline AppID classify, 1-click Block Host/IP; opens Classify Modal &amp; Flow Log.</sub> | 直连流经 `nf_conntrack` 开箱即用；代理流及域名/出站名需 `honk` / `openclash` / `sing-box`<br /><sub>Direct flows OOB via `nf_conntrack`; proxied flows &amp; domain/outbound names need `honk` / `openclash` / `sing-box`</sub> | 无代理引擎时仅展示直连 conntrack 流，`Proxy`/`Final` 标签自动为空。<br /><sub>Displays direct conntrack flows only when no proxy engine is detected.</sub> |
| 10 | **`Auto-Direct` / 自动直连** | `requiresCap: proxy` — Honk 可写 vs OpenClash/sing-box 只读；支持自动巡检开关、Preview 试运行、发现/待测队列（直连测试、加入直连、保持代理、分组路由）。<br /><sub>`requiresCap: proxy` — Honk writable vs OpenClash/sing-box read-only; Auto toggle, Preview dry-run, Found/Test Queue (Direct Test, Add Direct, Keep Proxy, Group routing).</sub> | 只读观测需任意代理引擎；自动巡检与规则写入需 **`honk` + `/usr/sbin/zora-autodirect` + `jq`**（巡检通知另需 `lua`）<br /><sub>Read-only needs any proxy engine; auto probing &amp; writes require **`honk` + `/usr/sbin/zora-autodirect` + `jq`** (+ `lua` for patrol alerts)</sub> | 无代理引擎时自动隐藏卡片；OpenClash / sing-box 降级为只读展示；缺 `jq` 禁用自动写入并提示。<br /><sub>Auto-hidden without proxy; read-only on OpenClash/sing-box; warns if `jq` missing.</sub> |
| 11 | **`Security` / 安全** | `Audit / Pending / Sources` 三标签页、内核同步偏差横幅、陌生设备一键信任/拦截、24 小时 WAN 攻击源 GeoIP、IP TTL 与一键解封。<br /><sub>Audit / Pending / Sources tabs, kernel sync banner, Trust/Block unknown devices, 24h WAN attack origins, IP TTL &amp; 1-click Unblock.</sub> | `nftables`（`inet zora_block`）+ `logread -f` 开箱即用；反代真实客户端 IP 需 `trusted_proxies.json` + `/usr/libexec/zora-realip`<br /><sub>`nftables` (`inet zora_block`) + `logread -f` OOB; real IP behind reverse proxy needs `trusted_proxies.json` + `/usr/libexec/zora-realip`</sub> | 未配置 `zora-realip` 时登录日志记录反代 IP（并由 `trusted_proxies.json` 豁免防止误封）。<br /><sub>Without `zora-realip`, proxy IP is exempted via `trusted_proxies.json` to prevent self-ban.</sub> |
| 12 | **`Domains` / 域名** | DNSSEC / 学习态徽章、DNS 样本 vs 拦截命中切换（`1h–All`）、`Top / Log` 双视图、小时趋势图与一键拦截/放行；直达 **DNS 查询日志**。<br /><sub>DNSSEC/Learn pill, DNS Samples vs Blocked Hits (`1h–All`), Top/Log views, hourly chart, 1-click Block/Allow; links to DNS Query Log.</sub> | 域名拦截需 `dnsmasq`（`servers-file`、`features.adblock`）；实时查询样本需 **Linux 6.6+ eBPF** 或 `dnsmasq logqueries=1` 或 `tcpdump + zora-dnslearn`；DNSSEC 需 `/etc/dnsmasq.conf` 开启 `proxy-dnssec`<br /><sub>Blocking needs `dnsmasq` (`servers-file`, `features.adblock`); live samples need **Linux 6.6+ eBPF** OR `dnsmasq logqueries=1` OR `tcpdump + zora-dnslearn`; DNSSEC needs `proxy-dnssec` in `/etc/dnsmasq.conf`</sub> | 无 eBPF/抓包/查询日志时仍保留域名拦截与规则管理，样本视图提示开启数据源。<br /><sub>Blocking still works without live DNS tap; sample view prompts available sources.</sub> |
| 13 | **`Curfew` / 宵禁** | 终端分组、`WAN Only / Infra Only / Full Isolate` 三档隔离范围、一键永久断网或绑定定时计划、倒计时与一键释放；可打开 **分组与端口规则抽屉**。<br /><sub>Device groups, WAN Only / Infra Only / Full Isolate scope, 1-click Block Forever or Schedule binding, countdown &amp; Release; opens Group &amp; Port Rules Drawer.</sub> | `nftables`（`inet zora_block`）+ 55s 内置调度器（开箱即用）<br /><sub>`nftables` (`inet zora_block`) + 55s scheduler (OOB)</sub> | 规则偏差时在 `Security` 卡片提示一键对账恢复。<br /><sub>Detects kernel drift and offers 1-click reconciliation.</sub> |
| 14 | **`QoS` / 队列** *(默认隐藏 · opt-in)* | `requiresCap: qosmate` — 5 级 HFSC/CAKE 彩色堆叠条（`1:11–1:15`）、实时 DSCP 标记流、直连规则与应用封禁摘要。<br /><sub>Hidden by default, `requiresCap: qosmate` — 5-tier HFSC/CAKE stacked bar (`1:11–1:15`), active DSCP flows, Direct Rules &amp; App Blocks.</sub> | **`qosmate`**（`inet dscptag` + HFSC/CAKE）+ `nftables`（`inet zora_tag` 挂于 `postrouting -160`）。注：每应用 DSCP 仅对直连/绕过 `honk` 的流量生效（`/etc/honk/inc/zora.dae`），不作用于代理 TCP<br /><sub>**`qosmate`** (`inet dscptag` + HFSC/CAKE) + `nftables` (`inet zora_tag` at `postrouting -160`); per-app DSCP applies to direct/bypassed traffic only, NOT proxied TCP</sub> | 未安装 `qosmate` 时自动隐藏 `QoS` 卡片，避免空洞 UI；`inet zora_tag` 仍可独立维护。<br /><sub>Auto-hidden when `qosmate` is not installed.</sub> |

---

### 4.2 7 个交互抽屉、透视器与全局体验 / 7 Right-Side Drawers, Inspectors & Global UX

| 交互组件 · Drawer / Modal | 核心能力（中文 / English） | 前置条件 & 降级 · Prerequisites & Degradation |
|---|---|---|
| **1. 终端 / 应用 / 终端-应用透视器**<br />Client / App / Dev-App Inspector | 栈式下钻（支持返回/`Esc`）、Iconify 200k+ 图标选择器、活跃连接列表、30 天流量时光轴、对数刻度限速/连接数滑块（最高 `10G` / `64k`）、每终端每应用 24h 条形图与行内定时封禁计划。<br /><sub>Stacked Back/`Esc` drill-down, Iconify 200k+ icon picker, Active Connections, 30d Traffic Timeline, log-scale rate/conntrack sliders up to 10G / 64k, per-device per-app 24h bar + inline block schedule.</sub> | 核心开箱即用；限速/CT 需 `nftables`（`inet zora_limit`）；在线 Iconify 搜索需 `curl` + 外网（**离线时内置品牌/设备 SVG 图标库照常可用**）。<br /><sub>Core OOB; Rate/CT limits need `inet zora_limit`; Iconify search needs `curl` + internet (local icons work offline).</sub> |
| **2. 时刻透视抽屉**<br />Time-Slice Drawer (`时刻透视`) | 四级平滑无缝回溯：`2s RAM 环` → `1m RAM 聚合环` → `gzip 磁盘冷归档` → `历史桶兜底`，单分钟最高 500 条流，全路径无锁 `spawn_blocking`，按设备 / 按应用 / 连接流 / DNS 四维切面。<br /><sub>4-tier fallback (`2s RAM ring` → `1m RAM rollup ring` → `gzip disk archive` → `history fallback`), up to 500 flows/min, zero-lock `spawn_blocking`, By Device / By App / Flows / DNS views.</sub> | `2s + 1m` 内存环开箱即用（零闪存写入）；冷归档在 `数据与存储` 按需开启（需 `>= 32 MiB` 可用闪存，不足时自动禁用冷归档并保持内存环可用）。<br /><sub>2s+1m rings OOB in RAM/tmpfs; cold disk archive opt-in (`>= 32 MiB` free flash required).</sub> |
| **3. 时段终端明细抽屉**<br />Bucket Client Breakdown | 点击 `History` 任意小时/天柱桶，下钻该时段全网终端的 4 向流量占比与排行。<br /><sub>Drill down any `History` hour/day bar into per-client 4-way traffic breakdown.</sub> | 核心开箱即用（无代理引擎时仅展示直连明细）。<br /><sub>Core OOB (direct-only breakdown without proxy).</sub> |
| **4. 拓扑节点详情抽屉**<br />Topology Node Details | 展示代理组延迟与一键节点切换、按天代理账本与月度配额、以及 WireGuard Peer 配置导出与二维码。<br /><sub>Proxy group latency &amp; 1-click node switcher, daily Proxy Ledger &amp; quota, plus WG Peer config/QR export.</sub> | 节点切换/账本需代理引擎；WG Peer 导出需检测到 WireGuard 实例；缺失对应组件仅隐藏该区块。<br /><sub>Requires proxy engine for switcher/ledger and WireGuard for peer QR; omits absent sections.</sub> |
| **5. 分流 IP 自检抽屉**<br />Split-Routing IP Check | 在浏览器侧并发探测国内外出口（UpYun / Speedtest.cn / IP.SB / GeoJS / Cloudflare Trace），直观核验国内外分流是否准确。<br /><sub>Browser-side parallel probes against UpYun / Speedtest.cn / IP.SB / GeoJS / CF Trace to verify split-routing accuracy.</sub> | 仅需浏览器具备外网访问能力，零路由器端额外依赖；单项不可达单独标红不影响其余项。<br /><sub>Client-side browser probes only; unreachable endpoints fail independently.</sub> |
| **6. 分组与端口规则抽屉**<br />Device Group &amp; Port Rules | 维护设备分组、一键套用常用端口管控模板（游戏 / 视频 / 代理 / 自定义端口段）并下发 `inet zora_block`。<br /><sub>Manage device groups and apply port restriction templates straight to `inet zora_block`.</sub> | `nftables`（`inet zora_block`），开箱即用。<br /><sub>`nftables` (`inet zora_block`), OOB.</sub> |
| **7. 弹窗与快捷抽屉集合**<br />Modals &amp; Quick Drawers | **流归类弹窗**（1,400+ 应用可搜索归类）、**组件库抽屉**（Widget Library 显隐管理）、**WireGuard 二维码弹窗**（零依赖离线 SVG QR）、**软件热更新弹窗**（Markdown 日志 + 实时进度条）。<br /><sub>**Classify Flow Modal** (1,400+ apps), **Widget Library Drawer**, **WireGuard QR Modal** (offline SVG QR), **Software Update Modal** (Markdown changelog + live progress).</sub> | 离线 SVG QR 与归类弹窗开箱即用；热更新弹窗需 `curl` + `sha256sum` + `tar` + 外网。<br /><sub>QR &amp; Classify OOB; Update Modal needs `curl`, `sha256sum`, `tar`, and internet.</sub> |
| **全局体验 · Global UX** | **命令面板**（`Ctrl/Cmd+K`、`/`）、**浅色/暗色/跟随系统**三态、**纯色 / Bing 每日 / 自定义上传壁纸**、**4 套语义色盘 + 自定义 4 通道 HSV/Hex 拾色器**、**中/英无刷新切换**、**拖拽 Bento 编排器（`#edit`）**、**移动端底部抽屉与悬浮 Dock**、**仅主题模式与 Bootstrap 一键回退**。<br /><sub>Command Palette (`Ctrl/Cmd+K`, `/`), Light/Dark/Auto, Solid/Bing Daily/Custom Upload Wallpapers, 4 Semantic Palettes + Custom 4-Channel HSV/Hex picker, live ZH/EN i18n, drag-and-drop Layout Editor (`#edit`), Mobile bottom-sheets &amp; floating dock, Theme-Only &amp; Bootstrap fallback.</sub> | Bing 壁纸拉取需 `curl` + `ca-bundle` + 外网（离线自动回退至纯色 Mesh 画布）；其余全局 UX 零额外依赖。<br /><sub>Bing wallpaper requires `curl` + `ca-bundle` + internet (falls back to Ambient Mesh offline); all other UX is OOB.</sub> |

---

### 4.3 8 栏设置中心 / 8-Tab Settings Hub

| 分区 · Tab | 涵盖子功能（中文 / English） | 前置条件 & 降级 · Prerequisites & Degradation |
|---|---|---|
| **`Appearance` / 外观** | 主题模式（Auto / Light / Dark）、登录页壁纸（纯色 / Bing 每日 / 自定义上传）、4 套语义色盘 + 4 通道 HSV/Hex 自定义、实时中英同步（双向写入 `luci.main.lang`）、轮询周期、`luci-theme-bootstrap` 一键回退。<br /><sub>Theme mode, Solid/Bing/Custom login wallpaper, 4 semantic palettes + 4-channel HSV/Hex, live ZH/EN sync (`luci.main.lang`), poll interval, `luci-theme-bootstrap` fallback.</sub> | 开箱即用；Bing 壁纸需 `curl` + 外网（离线回退纯色）；上传壁纸需 `/www/cgi-bin/zora-upload`。<br /><sub>OOB; Bing wallpaper needs `curl` + internet (falls back to solid); upload needs `zora-upload` CGI.</sub> |
| **`Guard` / 防护** | 登录防爆破自动封禁（`logread -f`）、受信任反代白名单（`trusted_proxies.json`）、DNS 广告拦截与临时放行 Snooze（`dnsmasq`）、手工 IP/CIDR 黑名单、持久化域名放行白名单、定时封禁计划（`Weekly / Monthly / One-time`）。<br /><sub>Login auto-ban (`logread -f`), Trusted Proxies (`trusted_proxies.json`), DNS AdBlock &amp; Snooze (`dnsmasq`), IP Blocklist, persistent domain allowlist, Block Schedules (`Weekly / Monthly / One-time`).</sub> | `nftables`（`inet zora_block`）+ `dnsmasq`（`servers-file`）+ `logread`；缺 `dnsmasq` 时仅禁用域名拦截子区，IP/MAC 防护照常工作。<br /><sub>Needs `nftables`, `dnsmasq`, `logread`; disables only domain blocking if `dnsmasq` is absent.</sub> |
| **`Feeds` / 订阅** | AdBlock 一键预设、AppID 扩展规则包（`v2fly` / `GeoSite`）、**GeoIP 数据库管理器**（自动发现 Lucky / 系统 `ip2region` v4/v6 `.xdb` 或一键下载）、远程 URL / 本地上传订阅（`ip` / `domain` / `app` / `geosite` / `urlpack`，单文件 `32 MiB` 上限，增量对账零 `fw4 reload`）。<br /><sub>AdBlock presets, AppID extension packs (`v2fly`/`GeoSite`), **GeoIP DB Manager** (`ip2region` v4/v6 `.xdb` auto-discover Lucky/system or 1-click download), Remote/Upload feeds (`ip`, `domain`, `app`, `geosite`, `urlpack`, `32 MiB` cap, zero `fw4 reload`).</sub> | 远程拉取与一键下载 `.xdb` 需 `curl` + `ca-bundle`；无外网时仍可本地上传规则与离线使用已下载 `.xdb`。<br /><sub>Remote fetch &amp; `.xdb` download need `curl` + `ca-bundle`; local upload &amp; offline `.xdb` work without internet.</sub> |
| **`QoS` / 流控** | 应用特征库与预设种子（`appseed`）、**游戏 UDP 优先**（自定义匹配表达式 `&` / `|` / `!` / `tcp:` / `udp:` / `len<N` + `nft -c` 试运行校验）、每应用/每终端 DSCP 规则（`inet zora_tag`）。<br /><sub>App Signatures (`appseed`), **Game UDP Priority** (custom expression syntax `&`, `|`, `!`, `tcp:/udp:`, `len<N` + `nft -c` dry-run), DSCP rules (`qosmate` + `inet zora_tag`).</sub> | 语法校验与打标需 `nftables`（`inet zora_tag`）；实际队列整形需 **`qosmate`**（缺失时仍可维护标记表，不会报错）。<br /><sub>Tagging &amp; dry-run need `nftables`; active shaping needs **`qosmate`** (degrades gracefully without it).</sub> |
| **`Tunnel` / 隧道** | 自动探测宿主机隧道提供商（`WireGuard`、`Tailscale`、`ZeroTier`、`HTTPS Proxy`、`SOCKS5`）、`wg-home` / `wg-go` / UCI 服务端启停与开机自启控制、Peer 增删改查 + 离线配置/二维码导出。<br /><sub>Auto-detected providers (`WireGuard`, `Tailscale`, `ZeroTier`, `HTTPS Proxy`, `SOCKS5`), `wg-home`/`wg-go`/UCI server control (`start/stop/restart/enable/disable`), Peer CRUD + offline QR/config.</sub> | 密钥签发需 `wg` CLI（`wireguard-tools`）；实时握手与字节计数需 UAPI `wg0.sock`；未检测到隧道服务时仅展示空态提示。<br /><sub>Keygen needs `wg` CLI; live counters read UAPI `wg0.sock`; shows clean empty state if no tunnel is installed.</sub> |
| **`Alerts` / 通知** | Bark / Telegram / Webhook 多渠道通知（SSRF 固定解析 DNS 防护）、11 类全局告警事件开关、Auto-Direct 参数与可搜索排除域名列表、**每日日报**（8 大板块按需勾选 + 离线预览）、系统与 QoS 告警阈值。<br /><sub>Bark / Telegram / Webhook channels (SSRF-pinned DNS), 11 global alert events, Auto-Direct settings &amp; searchable Excluded Domains, **Daily Digest** (8 sections + offline preview), System/QoS thresholds.</sub> | 外发推送需 `curl` + `ca-bundle` + 外网；日报离线预览零外网依赖；未配置任何渠道时静默跳过推送。<br /><sub>Delivery needs `curl` + `ca-bundle` + internet; offline digest preview works locally.</sub> |
| **`System` / 系统** | SHA-256 异步热更新（`zora-update`）、**13 项健康自检 + 7 项一键修复**、即插即用 **8 模块开关 + Light/Full 画像**、JSON 配置备份与还原、**探针目标管理**（自定义 STUN/FullCone 服务器含 SSRF 防护 + 自定义站点探针 URL）、**数据与存储**（13 个存储目标、4 档保留预设、时刻透视归档配置、二次确认清空流量）。<br /><sub>SHA-256 async hot update (`zora-update`), **13-item Self-Check + 7 one-click Fixes**, Plug-and-Play **8 Module Toggles + Light/Full profile**, JSON Config Backup/Restore, **Probe Targets** (custom STUN/FullCone w/ SSRF guard + custom Site Probe URLs), **Storage &amp; Data** (13 targets, 4 retention presets, Time-Slice archive settings, confirmed Reset Traffic).</sub> | 热更新需 `curl` + `sha256sum` + `tar` + `setsid` 及 `/tmp >= 20 MiB`；其余自检、备份与存储治理均开箱即用。<br /><sub>Hot update needs `curl`, `sha256sum`, `tar`, `setsid`, and `>= 20 MiB` `/tmp`; all other tools are OOB.</sub> |
| **`Logs` / 日志** | **事件审计日志**（tmpfs 滚动 + Debug 开关 + 搜索/导出）、**DNS 查询日志**、**连接流历史日志**（分页 + 路由筛选）。<br /><sub>**Event Log** (`tmpfs` + debug + search/export), **DNS Query Log**, **Flow History Log** (paginated + route filter).</sub> | 事件与流日志开箱即用；DNS 查询日志需 **Linux 6.6+ eBPF** 或 `dnsmasq logqueries=1`（缺失时仅提示开启方式）。<br /><sub>Event &amp; Flow logs OOB; DNS Query Log needs Linux 6.6+ eBPF or `dnsmasq logqueries=1`.</sub> |

<details>
<summary><strong>📄 展开查看：订阅源（Feeds）支持类型与限制 / Supported Feed Types &amp; Caps</strong></summary>

| 类型 · Type | 来源与上限 · Source &amp; Cap | 常见格式 · Format &amp; Notes |
|---|---|---|
| **`ip`** | 远程 `http(s)://` 或本地上传（≤ `32 MiB`，禁止私网/本地 SSRF） | IPv4/IPv6 或 CIDR（跳过 `#`/`//` 注释），增量对账至 `inet zora_block`，绝不触发 `fw4 reload`。 |
| **`domain`** | 远程或本地上传（≤ `32 MiB`） | 纯域名或 Hosts 格式，受内存自适应域名上限约束（`15k–150k`），写入后向 `dnsmasq` 发送 `SIGHUP` 热加载，持久化放行白名单始终优先。 |
| **`app`** | 远程或本地上传（≤ `32 MiB`） | 域名特征列表（支持 `domain:`/`full:` 与 `@cn`），归类至订阅名对应应用。 |
| **`geosite`** | 远程或本地上传（≤ `32 MiB`） | 标准 V2Ray `GeoSiteList` 二进制 `.dat` 包，自动过滤污染类并保留内置预设与手工归类。 |
| **`urlpack`** | 远程或本地上传（≤ `32 MiB`） | 组合式规则清单包，统一按类型拆分解析与增量对账。 |

</details>

---

### 4.4 外部面板 API（`:9530`）、热更新与一键回滚 / External Panel API (`:9530`), Hot Update & 1-Command Rollback

- **外部面板 HTTP/WS API（`axum 0.8`，默认监听 `127.0.0.1:9530`）**：
  - 暴露 **155 个外部 RPC**（10 个内部调度 RPC 永不对外暴露），支持 `zorad token create / list / revoke` 与 `readonly` / `admin` 双权限隔离。
  - 安全与性能特性：严格 `allowed_origins` CORS 校验、`ETag / 304` 条件缓存、`gzip` 压缩、`1 Hz` WebSocket 推送 + **RFC 7396 JSON Merge Patch** 增量下发、支持 `?ticket=` 或 `3s` 首帧鉴权。
  - **前置条件与降级**：内置于 `zorad` 开箱即用（启动参数 `--no-http` 可彻底关闭）；除健康检查外所有端点均需有效 Bearer Token；如需从 LAN/WAN 远程访问，建议经由 `lucky` 等反向代理提供 TLS 终结。
  - <sub>Built-in `axum 0.8` server on `127.0.0.1:9530` exposing 155 external RPCs (`--no-http` disables). Manage scoped tokens (`readonly`/`admin`) via `zorad token create/list/revoke`. Supports `allowed_origins`, `ETag/304`, `gzip`, `1 Hz` WS with RFC 7396 JSON Merge Patch deltas, and `?ticket=` / 3s first-frame auth. Put behind a TLS reverse proxy (e.g. `lucky`) for remote access.</sub>
- **SHA-256 校验异步热更新（`/usr/sbin/zora-update`）**：
  - 使用脱离会话的 `setsid` 后台执行，强制校验 `sha256sum`，完整保留 `/etc/zora/*.json` 持久化配置，零 `fw4 reload` 与 `dnsmasq restart`。
  - **前置条件**：`curl` + `sha256sum` + `tar` + 更新前备份需 `/tmp >= 20 MiB` 可用空间。
  - <sub>Detached `setsid` updater with mandatory `sha256sum` verification, preserving `/etc/zora/*.json`. Requires `curl`, `sha256sum`, `tar`, and `>= 20 MiB` free `/tmp` for pre-update backup.</sub>
- **一键回滚至 v3 Lua 后端（1-Command Rollback）**：
  - 执行 `/etc/init.d/zorad rollback` 即可立刻停用 `zorad`、恢复 v3 `rpcd` + `zora-watch` 运行时，配置 100% 兼容。
  - <sub>Run `/etc/init.d/zorad rollback` at any time to switch cleanly back to the v3 Lua/ucode stack with full config compatibility.</sub>

---

<a id="install"></a>
## 🚀 安装、升级、回滚与卸载 / Installation & Operations

### 方式 1：一行远程引导安装（`get-zora.sh`，推荐）· One-Line Installer (Recommended)

自动识别 OpenWrt `apk` / `opkg`、校验 SHA-256 并按需补齐依赖 / Auto-detects `apk` vs `opkg`, verifies SHA-256, and guides setup:

```sh
# 交互式安装 / Interactive install (curl or wget)
sh -c "$(curl -fsSL https://raw.githubusercontent.com/rheatin/Zora/main/get-zora.sh)"
# 或 wget / Or wget:
sh -c "$(wget -qO- https://raw.githubusercontent.com/rheatin/Zora/main/get-zora.sh)"

# 仅安装独立主题（零后端依赖）/ Theme-only (zero backend deps)
sh -c "$(curl -fsSL https://raw.githubusercontent.com/rheatin/Zora/main/get-zora.sh)" -- --theme-only -y

# 安装完整版并使用镜像加速 / Full console with GitHub mirror
sh -c "$(curl -fsSL https://raw.githubusercontent.com/rheatin/Zora/main/get-zora.sh)" -- --full --mirror https://ghfast.top/ -y

# 卸载并恢复 Bootstrap 主题 / Uninstall & restore Bootstrap theme
sh -c "$(curl -fsSL https://raw.githubusercontent.com/rheatin/Zora/main/get-zora.sh)" -- --uninstall -y
```

### 方式 2：OpenWrt 25.12+ `.apk` 安装 · Native `.apk` (OpenWrt 25.12+)

前往 [GitHub Releases](https://github.com/rheatin/Zora/releases/latest) 下载对应架构（`x86_64` 或 `aarch64_cortex-a53`）的 `.apk` 包上传至 `/tmp`：
Download the matching `.apk` (`x86_64` or `aarch64_cortex-a53`) from Releases to `/tmp`:

```sh
# 完整安装（或仅安装 luci-theme-zora_*.apk）/ Full install (or theme-only)
apk add --allow-untrusted /tmp/zora-core_*.apk /tmp/luci-theme-zora_*.apk

uci set luci.main.mediaurlbase='/luci-static/zora'
uci commit luci
/etc/init.d/rpcd restart
```

### 方式 3：全版本通用安装包（`.tar.gz` + `install.sh`）· Universal Tarball (`23.05 / 24.10 / 25.12+`)

```sh
sha256sum -c zora-*.tar.gz.sha256
tar -xzf zora-*.tar.gz && cd zora-*

# 自动选择最佳运行时（或显式指定 --theme-only / --v4 / --v3）
# Auto-select runtime (or force --theme-only / --v4 / --v3)
sh install.sh
# sh install.sh --theme-only
# sh install.sh --v4
# sh install.sh --v3

uci set luci.main.mediaurlbase='/luci-static/zora' && uci commit luci
```

### 热更新、回滚、主题回退与卸载 · Hot Upgrade, Rollback, Fallback & Uninstall

```sh
# 1. 在线 SHA-256 热更新 / SHA-256 Hot Upgrade (or via Settings → System)
ubus call zora.core updatecheck '{"force":true}'
ubus call zora.core updateapply
ubus call zora.core updatestatus

# 2. 秒级回滚至 v3 Lua 后端 / Instant 1-Command Rollback to v3 Lua
/etc/init.d/zorad rollback

# 3. 主题一键回退至原版 Bootstrap / Theme Fallback to luci-theme-bootstrap
uci set luci.main.mediaurlbase='/luci-static/bootstrap' && uci commit luci

# 4. 完整卸载 / Full Uninstall
apk del luci-theme-zora zora-core   # .apk 安装方式 / for .apk installs
# 或在 tarball 解压目录执行 / or from tarball directory: sh uninstall.sh
```

---

<a id="architecture"></a>
## 🏗️ 系统架构与内核流水线 / System Architecture & Kernel Pipeline

```mermaid
flowchart TB
    subgraph FE["前端主题壳 · luci-theme-zora (Zero-Build)"]
        UI["14 张 Bento 卡片 · 7 个抽屉 · 8 栏设置 · ⌘K<br/>ucode + Vanilla JS AMD + Liquid Glass CSS"]
    end

    subgraph CORE["纯 Rust 守护引擎 · zorad (v4.2.0 Static-PIE musl · 165 RPCs)"]
        UBUS["原生 ubus 传输层 · zora-ubus<br/>/var/run/ubus/ubus.sock (zora.core)"]
        HTTP["外部面板 API · axum 0.8<br/>127.0.0.1:9530 (155 RPCs · Token · 1Hz WS Delta)"]
        SCHED["Tokio 后台调度与无锁聚合<br/>2s honkpoll · 10s qosrefresh · 15s wanpulse/presence<br/>55s tick · spawn_blocking Time-Slice Archive"]
        STORE["分级持久化与低写盘存储<br/>/etc/zora/*.json (fail-closed) · 1h .jsonl.gz ringlog<br/>tmpfs /tmp/zora-* &amp; /tmp/zora-login.log"]
    end

    subgraph EXT["可选协同服务 · Optional Ecosystem"]
        PROXY["代理引擎 · honk (:9527 / :9090)<br/>OpenClash · sing-box · Direct"]
        DNS["dnsmasq (2.93+)<br/>servers-file · SIGHUP 热加载 (零重启)"]
    end

    subgraph KERNEL["内核层 · CO-RE eBPF &amp; 独立 nftables 流水线 (绝不重载 fw4)"]
        direction LR
        EBPF["CO-RE eBPF TCX · zora_tcx.bpf.o<br/>Linux 6.6+ · LinkOrder::first() · 0 relocs<br/>被动流量/DNS 观测 (与 honk 共存)"]
        BLK["inet zora_block<br/>O(1) MAC/IP/CIDR/订阅阻断"]
        LIM["inet zora_limit<br/>终端限速 + 滞回软 CT 上限"]
        TAG["inet zora_tag<br/>postrouting -160<br/>清洗 DSCP → 应用/游戏打标"]
        QOS["qosmate · inet dscptag<br/>postrouting -150<br/>DSCP → HFSC + CAKE 5 级队列"]
        EBPF -.-> BLK --> LIM --> TAG --> QOS
    end

    UI <-->|"/ubus JSON-RPC"| UBUS
    HTTP <-->|"External Panel / Lucky TLS"| SCHED
    UBUS <--> SCHED
    SCHED <--> STORE
    SCHED <--> PROXY
    SCHED -->|"SIGHUP only"| DNS
    SCHED -->|"nft 增量对账 (无 fw4 reload)"| KERNEL
    EBPF -->|"RingBuf / Maps"| SCHED
```

### DSCP → QoSmate HFSC 5 级映射表 / DSCP-to-HFSC 5-Tier Mapping

`inet zora_tag` 挂于 `postrouting -160`（紧邻 QoSmate `inet dscptag` `-150` 之前），先将流出 `pppoe-wan` 的不可信客户端 DSCP 清洗为 `cs0`，再按应用/游戏规则重新打标：
`inet zora_tag` hooks `postrouting -160` (right before QoSmate `inet dscptag` at `-150`), washing untrusted client DSCP to `cs0` on `pppoe-wan` before applying per-app/game tags:

| DSCP 标记 · Tag | HFSC 队列 · Class | 典型业务场景 · Typical Traffic |
|---|---|---|
| `ef` / `cs5` | `1:11`（实时最高 · Realtime） | 竞技游戏 UDP、VoIP / 实时音视频通话 / Competitive Game UDP, VoIP |
| `cs4` / `af41` | `1:12`（高优先 · High） | 视频会议、SSH / 远程桌面、关键 DNS / Conferencing, SSH, RDP, Critical DNS |
| `cs0` | `1:13`（默认均衡 · Default） | 常规网页与日常应用（含清洗后的默认流）/ General web &amp; washed default flows |
| `af11` / `cs2` | `1:14`（较低优先 · Low） | 流媒体缓冲、常规云盘同步 / Streaming buffers, cloud sync |
| `cs1` | `1:15`（背景低优 · Bulk） | BT/PT 下载、后台备份与镜像同步 / Torrents, background backups |

> **⚠️ 代理流量整形内核边界 / Proxied Traffic Shaping Kernel Limit**
>
> **中文**：`honk`（及同类 eBPF TPROXY 代理）会终结客户端 TCP 连接，并由路由器内核重新发起全新的出站 Socket（fresh `skb`），导致在 LAN 侧标记的 DSCP 无法穿透到 WAN 口。因此，**每应用 DSCP 精细打标仅对直连 / 绕过代理的流量（如游戏 UDP 与经 `/etc/honk/inc/zora.dae` 绕过的直连应用）生效**；代理通道内的应用如需隔离，只能分配独立代理出站组或接受此内核层物理限制。
>
> **English**: `honk` (and similar eBPF TPROXY engines) terminates every intercepted client TCP connection and opens a fresh outbound socket (`skb`) from the router, stripping LAN-side DSCP marks before `pppoe-wan`. Consequently, **per-app DSCP tagging applies only to direct or bypassed flows** (such as game UDP and `/etc/honk/inc/zora.dae` bypasses). For proxied apps, assign separate proxy outbounds or accept this kernel boundary.

---

<a id="benchmark"></a>
## 📊 实机资源占用与性能基准 / Live Benchmarks on v4.2.0

以下数据实测于生产路由器 **`OpenWrt 25.12.7 · Linux 6.12.122 · x86_64 · 2 GB RAM`**，满载 **`113,086` 条封禁域名** 与 **`2,361` 条封禁 IP/CIDR**：
Measured live on **`OpenWrt 25.12.7 · kernel 6.12.122 · x86_64 · 2 GB RAM`** loaded with **`113,086` blocked domains** and **`2,361` blocked IPs**:

| 指标 · Metric | v4.2.0 实测值 · Measured Result | 说明 · Notes |
|---|---|---|
| **`zorad 4.2.0` 二进制体积**<br />Binary Footprint | **`6.2 MB`**（`static-pie musl`）<br />内嵌 `zora_tcx.bpf.o` 仅 **`80 KB`** | 零运行时 `libbpf` / `libelf` / `clang` / Lua 依赖<br /><sub>Zero runtime `libbpf`/`libelf`/`clang`/Lua deps</sub> |
| **常驻内存 & 水位线**<br />Memory &amp; Watermark | **`VmRSS ~55.3 MiB`** · **`VmHWM ~70.7 MiB`**<br />自适应水位线 **`158 / 238 MiB`** · `wm_evlog_hits = 0/day` | 满载 113k 域名规则仍保持空闲 `0` 次水位线告警<br /><sub>Zero idle watermark hits even with 113k+ domain rules</sub> |
| **`modules_snapshot`（9 模块）**<br />Dashboard Batch Snapshot | **`7 ms`**（10 次实测均值 / 10-run avg） | 单次聚合返回仪表盘 9 大高频模块数据<br /><sub>Batched 9-module dashboard snapshot</sub> |
| **`appstats`（应用排行）**<br />Passive AppID Ranking | **`11 ms`**（10 次实测均值 / 10-run avg） | 响应体 `87 KB` pretty / `63 KB` compact<br /><sub>Payload `87 KB` pretty / `63 KB` compact</sub> |
| **`dnsradar`（域名雷达）**<br />DNS Radar &amp; Hits | **`10 ms`**（10 次实测均值 / 10-run avg） | 融合 113k+ 拦截列表与实时采样统计<br /><sub>Combines 113k+ blocklist with live query samples</sub> |
| **`snapshotslice`（时刻透视）**<br />Time-Slice Query | **`2 ms`**（10 次实测均值 / 10-run avg） | 无锁 `spawn_blocking` 查询，不阻塞主调度循环<br /><sub>Lock-free `spawn_blocking` query</sub> |
| **闪存写入保护**<br />Flash Wear Reduction | **~95% 闪存写入削减**（Flash write reduction） | 1 小时 `.jsonl.gz` 环状日志检查点 + tmpfs `/tmp/zora-login.log`<br /><sub>1h `.jsonl.gz` ringlog checkpoints + tmpfs `/tmp/zora-login.log`</sub> |

---

<a id="cli"></a>
## ⌨️ 诊断命令、测试与本地演示 / CLI, Tests & Demo

### 常用实机诊断命令 · Router Diagnostics

```sh
# 1. zorad 进程、eBPF 与水位线详报 / Daemon, eBPF & watermark detail
zorad status_detail

# 2. 健康自检、系统负载与宿主机能力探测 / Self-check, health & capability probe
ubus call zora.core selfcheck
ubus call zora.core syshealth
ubus call zora.core capabilities

# 3. 仪表盘聚合快照、应用排行、域名雷达与时刻透视 / Hot telemetry RPCs
ubus call zora.core modules_snapshot '{"wants":"live_chart,proxy_map,device_timeline,wan_pulse"}'
ubus call zora.core appstats '{"range":"today"}'
ubus call zora.core dnsradar
ubus call zora.core snapshotslice '{"span":"1h"}'

# 4. 核验独立内核 nftables 防线与 DSCP 标色表 / Inspect standalone nftables tables
nft list table inet zora_block
nft list table inet zora_tag
```

### 自动化测试套件 · Automated Test Suites

```sh
# Rust 工作区单元测试（311 项）/ Rust workspace unit tests (311 tests)
cargo test --workspace

# 前端 Vanilla JS 属性测试（48 项）/ Frontend JS property-based tests (48 tests)
node test/pbt_js.mjs

# v3 Lua 5.1 单元测试与属性测试 / v3 Lua 5.1 unit & property-based tests
lua5.1 test/run_tests.lua
PBT_RUNS=80 lua5.1 test/pbt_lua.lua
```

### 在线与本地交互式演示 · Live &amp; Local Interactive Demo

- **在线演示 / Live Demo**：[**zora-demo.smoong10.workers.dev**](https://zora-demo.smoong10.workers.dev/)（部署于 Cloudflare Workers Static Assets，随 `main` 分支自动构建更新，数据 100% 脱敏且仅在浏览器内存生效）

零路由器亦可在本地体验完整 Liquid Glass UI（详见 [`demo/README.md`](demo/README.md)）：
Preview the full Liquid Glass UI locally without a router (see [`demo/README.md`](demo/README.md)):

```sh
sh demo/build.sh
python3 -m http.server 8787 --directory demo/dist
# 访问 / Open: http://127.0.0.1:8787
```

---

<a id="docs"></a>
## 📚 相关文档与协议 / Docs & License

- [`docs/api.md`](docs/api.md) — **165 个 `zora.core` RPC 完整接口文档** / Full 165-RPC API reference (`ubus` + `:9530` External Panel API)
- [`docs/v4-architecture.md`](docs/v4-architecture.md) — **Zora v4（Pure Rust + CO-RE eBPF）双传输架构与安全模型** / v4 Dual-transport architecture &amp; security model
- [`demo/README.md`](demo/README.md) — **Cloudflare 在线演示（[zora-demo.smoong10.workers.dev](https://zora-demo.smoong10.workers.dev/)）与本地构建说明** / Cloudflare live demo &amp; local build guide
- [`GLOSSARY.md`](GLOSSARY.md) — **领域术语表** / Domain glossary &amp; terminology conventions
- [`ADR-0001: Zero-React Hybrid LuCI Theme Shell`](docs/adr/0001-zero-react-hybrid-luci-theme-shell.md) — 零构建混合 LuCI 主题壳架构决策
- [`ADR-0002: Two-Package Capability-Adaptive Architecture`](docs/adr/0002-two-package-capability-adaptive-architecture.md) — 双包能力自适应架构决策
- [`AGENTS.md`](AGENTS.md) — 实机运行约束、踩坑清单与验证手册 / Live router constraints &amp; verification recipes
- [`LICENSE`](LICENSE) — 本项目基于 **Apache-2.0 License** 开源发布 / Licensed under the **Apache-2.0 License**.
