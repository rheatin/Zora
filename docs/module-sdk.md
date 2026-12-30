# Zora Module SDK（模块开发指南）

本指南面向 Zora v4.4+ 的 **L1 / L2 模块作者**，说明独立 crate `zora-module` 的契约、安全模型、固定 broker 接口、安装/回滚、CSP UI 桥（`ZoraModuleUI`）与参考实现 `zora-module-example`。

> Scope 原则：**配置与规则继续是 JSON**；模块 SDK 只定义低权限扩展契约。宿主永远不向模块暴露代理密钥、WireGuard 私钥、root 凭据或任意 host RPC。

---

## 1. L1 vs L2 模块

| 类型 | 运行位置 | 适用场景 | 生命周期 |
|---|---|---|---|
| **L1** | 与 `zorad` 同进程（Rust `ZoraModule` trait） | 轻量计算、只读聚合、无隔离需求的可信内置扩展 | `start` → `tick` → `read` / `write` → `stop` |
| **L2** | 独立低权限进程，通过 Unix Domain Socket（UDS）通信 | 第三方模块、需要崩溃隔离/重启退避的扩展 | `hello` → `status` / `read` / `write` → `stop`；宿主 supervisor 管理重启 |

L1 实现 `zora_module::ZoraModule` trait（`id`、`manifest`、`start`、`tick`、`read`、`write`、`stop`），通过 `ModuleContext { data_dir, module_id }` 获取受限数据根目录。L2 使用相同的逻辑动作集合，但通过第 4 节的 UDS 协议传输。

---

## 2. 固定 Broker 契约（Fixed Broker）

模块作者**不能注册新的宿主 RPC**。宿主只提供以下固定入口：

### ubus（`zora.v4` / `zora.core`）

- `module_list` — 列出已安装模块与 manifest 摘要
- `module_status` — 查询模块状态、supervisor/breaker 状态
- `module_read` — **只读**动作代理，ACL 强制只允许 `read_actions`
- `module_write` — 管理员写动作代理，允许声明的 `read_actions` / `write_actions`
- `module_manage` — 安装、卸载、启用/禁用、签名策略、回滚（管理员）

### HTTP Bridge（`zora-api` `:9530`）

- `GET /api/v1/modules` — 对应 `module_list`
- `GET /api/v1/modules/{id}/status` — 对应 `module_status`
- `POST /api/v1/modules/{id}/read/{action}` 或 `POST /api/v1/modules/{id}/{action}`（固定路径模板 `/api/v1/modules/{id}/{action}`）— 由固定 broker 路由，按动作声明判定 read/write

`zora_module::broker::BROKER_UBUS_METHODS` 与 `http_module_action_path(id, action)` 暴露固定常量与路径校验；`authorize(manifest, BrokerAccess::ModuleRead, action)` 对任何 `write_actions` 或未声明动作返回 **typed `EACCES`**（`ModuleError { code: ErrorCode::Eacces }`），`module_write` 才允许声明的写动作。

---

## 3. Manifest 与严格校验

`ModuleManifest`（`manifest.json`）：

```json
{
  "id": "zora.example.probe",
  "version": "0.1.0",
  "kind": "l2",
  "read_actions": ["status", "probe"],
  "write_actions": ["ping", "echo"],
  "allowed_paths": ["data"],
  "ui_entry": "ui/index.html",
  "sha256": "64-lowercase-hex-package-digest",
  "signature": "optional-hex-ed25519-signature",
  "limits": {
    "mem_mb": 16,
    "rpc_timeout_ms": 2000,
    "job_timeout_ms": 5000
  }
}
```

`validate_manifest` 严格拒绝：

- **ID**：仅允许 `[a-z0-9][a-z0-9._-]{0,63}`，禁止大写、空白、`/`、`..`、尾部 `. - _`；用于路径/URL 前再次校验。
- **版本**：非空 `[A-Za-z0-9._+-]`，禁止 `..`/空白/路径字符。
- **动作**：`read_actions` 与 `write_actions` 各自唯一、合法 token，且两个集合**互不相交**（overlap 即 `EINVAL`）。
- **路径**：`allowed_paths`、`ui_entry` 必须是安全相对路径；拒绝绝对路径、`..`、`.` 段、空段、反斜杠、引号/控制字符。`ui_entry` 仅允许静态 UI 扩展名（`.html/.htm/.js/.mjs/.css/.svg/.png/.jpg/.jpeg/.webp`）。
- **摘要/签名**：`sha256` 必须 64 位十六进制；签名可选但必须是可验证格式，生产环境配置 `Verifier` 后才接受签名包。
- **限额**：`limits.mem_mb` `1..=4096`，`rpc_timeout_ms` `10..=60000`，`job_timeout_ms` `10..=600000`。

`allowed_paths` 只是声明；运行时所有文件访问还必须走 `ConfinedDir`。

---

## 4. L2 UDS 线协议与 Peer 凭据

帧格式：**4 字节大端长度 + UTF-8 JSON**，最大帧 `1 MiB`（`MAX_FRAME_BYTES`），超限直接拒绝。

- 请求 (`WireRequest`)：`hello`（`protocol`）、`status`、`read { action, params }`、`write { action, params }`、`stop`
- 响应 (`WireResponse`)：`hello`、`status`、`read { data }`、`write { data }`、`stop { ok }`、`error { code, message }`
- 协议版本：`L2_PROTOCOL_VERSION = 1`
- 同步 SDK 辅助：`write_frame` / `read_frame` / `exchange`（`std::os::unix::net::UnixStream`）
- **SO_PEERCRED**：Linux 上 `peer_credentials` 通过 `getsockopt(SOL_SOCKET, SO_PEERCRED)` 读取真实 `uid/gid/pid`，`verify_peer_credentials` 可限制 `uid/gid`；macOS 等非 Linux 平台返回明确的 `ENOSYS` 占位错误（**绝不伪造凭据**）。

参考实现 `zora-module-example` 监听 `--socket <path>`，实现 `hello/status/read(probe,status)/write(ping,echo)`，只返回合成探针信息（`secrets_exposed: false`、`privileged: false`），不读取任何宿主密钥；`--manifest` 可打印 manifest。

---

## 5. 安全模型（Security Model）

1. **最小权限**：L2 以低权限用户运行；manifest + broker ACL 是唯一授权来源。`module_read` 永远不能调用 `write_action`（`EACCES`）。
2. **路径限制**：所有相对路径通过 `ConfinedDir`：
   - 根目录 `open(base, O_RDONLY | O_DIRECTORY | O_NOFOLLOW | O_CLOEXEC)`；
   - Linux 5.6+ 使用 `openat2(RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS)`；
   - Linux 旧内核 / macOS 使用逐段 `openat` + `O_NOFOLLOW`/`O_DIRECTORY` 的 fd walk（等价 realpath + fd ancestor symlink 检查），任何 symlink 或 `..`/绝对路径都被拒绝为 `PermissionDenied`。
3. **摘要与签名**：包摘要 `package_sha256` 为对除根 `manifest.json` 外的全部 payload 文件按相对路径排序后的 `len(path)||path||len(bytes)||bytes` 做 SHA-256；必须与 `manifest.sha256` 一致。`Ed25519Verifier` 使用 `ed25519-dalek` 对 `manifest.signing_bytes()` 做真实 `verify_strict`，不提供“假通过”验证器；无 `Verifier` 时签名包直接失败（`ESIGNATURE`）。
4. **无宿主秘密**：模块只看到 `ModuleContext.data_dir` 与公开动作参数；host proxy secrets / WG keys / root-only paths 不下发。
5. **资源上限**：manifest `limits` 约束内存/RPC/job 超时；UI 只通过固定 CSP bridge 访问，不直接持有 token。

---

## 6. 原子安装与回滚

`PackageInstaller` 目录布局：

```
<root>/.staging/<id>   # 暂存目录（校验 manifest / 摘要 / 可选签名）
<root>/<id>            # 当前激活包
<root>/.prev/<id>      # 上一版本备份（用于自动回滚/手动 rollback）
```

流程：

1. 递归读取源目录：拒绝符号链接与特殊文件，校验全部相对路径。
2. 读取并 `validate_manifest`；计算 `package_sha256` 与 `manifest.sha256` 比对；配置了 `Verifier` 时验签（签名包缺失 verifier 直接失败）。
3. 写入 `.staging/<id>` 并生成规范化 `manifest.json`（文件权限 `0644`，可执行文件保留 `0755` 语义）。
4. 将现有 `<root>/<id>` 备份到 `.prev/<id>`，再原子 `rename(.staging/<id> -> <id>)`。
5. 对新激活目录执行 `hello_check`；失败时自动把 `.prev/<id>` 恢复回 `<id>`（首次安装失败则移除新目录），保证旧版本不丢。
6. 成功保留 `.prev/<id>`；`rollback(id)` 把当前包移入 `.staging/<id>.failed` 并恢复 `.prev/<id>`。

---

## 7. Supervisor 重启退避与熔断

`Supervisor` 是确定性状态机，宿主调度器直接驱动：

- `SupervisorPolicy` 默认：`initial_backoff_secs=1`、`max_backoff_secs=60`、`circuit_breaker_crashes=5`、`circuit_breaker_window_secs=120`。
- `record_crash(now)` 返回：
  - `SupervisorDecision::RestartAfter { delay_secs, crashes_in_window }`，退避序列 `1s -> 2s -> 4s -> 8s -> 16s -> 32s -> 60s`（封顶 60s）；
  - 当 120 秒滑动窗口内崩溃达到 5 次：`SupervisorDecision::CircuitOpen { crashes_in_window, window_secs }` 并 `is_tripped() == true`，停止自动拉起。
- `record_healthy()` 把指数退避恢复为初始值（保留窗口内崩溃历史）；`reset()` 供管理员手动清零熔断状态。
- 窗口判定使用闭区间 `now - ts <= window_secs`，窗口外旧崩溃自动淘汰。

---

## 8. CSP UI Bridge — `ZoraModuleUI`

模块 UI 由宿主在隔离的 CSP iframe/sandbox 中托管（`manifest.ui_entry` 只能是包内安全相对路径）。页面**不得**直接 `fetch` 宿主内部接口或读取 token；只能调用宿主注入的固定桥：

```js
// 宿主页内注入的只读引用（sandbox iframe 通过 postMessage 转发到固定 broker）
window.parent.ZoraModuleUI.request(moduleId, action, params)
  .then(data => { /* 仅显示模块数据 */ });
```

- 桥接层强制将 `action` 路由到固定 `module_read` / `module_write`（UI 默认只映射只读动作；写操作需管理员授权且由宿主确认）。
- 宿主 CSP 禁止内联外部脚本与任意网络域；`ui/index.html` 示例只包含静态 HTML + 同源脚本，通过 `ZoraModuleUI.request('zora.example.probe', 'probe', {})` 获取探针结果。
- 模块 UI 永不接收 `host proxy secrets`、WireGuard 私钥或无限制的 `module_manage` 能力。

---

## 9. 构建与测试

```sh
# SDK 单元/集成测试（真实 tempdir Unix socket、真实 Ed25519、真实文件系统限制）
cargo test --manifest-path zorad/crates/zora-module/Cargo.toml
cargo clippy --manifest-path zorad/crates/zora-module/Cargo.toml --all-targets -- -D warnings

# 参考 L2 模块（含端到端 UDS hello/status/read/write 测试）
cargo test --manifest-path zorad/crates/zora-module-example/Cargo.toml
```

两个新 crate 均带独立 `[workspace]`，不修改 `zorad/Cargo.toml`，可与其它 v4 开发分支并行开发而不产生冲突。
