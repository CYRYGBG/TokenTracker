# UPSTREAM 跟踪与 Fork 改动地图

> 记录与上游 [xiufengsun/TokenTracker](https://github.com/xiufengsun/TokenTracker) 的关系：已检查/已合入 SHA、采纳决策、本 fork 各行为的改动位置。
> 每次 fetch upstream、合并、cherry-pick、或大改动落盘后更新本文件。

## 1. 基线记录

| 项目 | SHA | 日期 | 说明 |
|---|---|---|---|
| fork origin/main（克隆时） | `905a54e89b8bf42b0dd19bcd0bfb40d3fca92e3d` | 2026-10-25 | fix(pricing): Kimi K3.1 Pro rates (#875) |
| upstream/main 首次检查 | `b7ae26604241b5dcdbe86fd0c7901e3f4d0d3aeb` | 2026-10-26 | fix(windows): dedicated OAuth login window (#882) |
| 共同基线（merge-base） | `905a54e8` | — | fork 零独有提交 |
| **本 fork 工作基线** | `b7ae2660` | 2026-10-26 | 本地 main 已快进至 upstream HEAD（fork 改动开始前对齐，避免日后冲突） |
| 上次核对时间 | `2febc51c`（upstream/main） | 2026-12-01 | 36 天 246 提交（v1.4.12→v1.5.35）；**本日已完成整体跟进**，见 §6 |

快进时合入的 3 个上游提交（fork 无任何本地改动时直接 ff，无冲突）：
- `72d83158` fix(trae-cn): discover classic "Trae CN" data directory (#881) — 采集器目录发现修复，**采纳**。
- `328f0d41` feat: OpenSquilla usage tracking (#883) — 新采集器（rollout.js +277 行 + 测试），**采纳**（扩展工具支持符合需求）。
- `b7ae2660` fix(windows): dedicated OAuth login window (#882) — Windows OAuth 独立窗口；fork 将移除官方 OAuth，此改动整体退出运行路径，仅在摘取同文件其他修复时注意别带回登录行为。

## 2. 上游改动跟进决策

| 上游领域 | 策略 |
|---|---|
| 采集器（rollout.js 的 `parse*Incremental`）、增量游标、去重、模型识别、Token 归一化 | **优先尽快合入**（fork 核心价值所在） |
| 价格表（curated-overrides.json / seed-snapshot） | **尽快合入**；注意 fork 自有的用户自定义价格层不能被覆盖 |
| 数据修复（repair* / migrations） | 理解依赖与迁移顺序后挑选合入；合入后必测"连续两次采集不重复 + 源日志删除后历史保留" |
| macOS/Windows 兼容与安全修复 | 尽快合入；若触及 fork 已移除的登录/深链代码，只摘修复不带回功能 |
| 官方云/排行榜/支付/遥测相关 | **不合入**（与 fork 定位冲突）；若其中夹带统计修复，手术式摘取 |
| 宠物/皮肤/成就/灵动岛/Skills 修复 | 不合入（功能已删）；夹带通用修复时摘取 |

## 3. Fork 改动地图（随实施更新）

### 3.1 已完成

| 改动 | 位置 | 状态 |
|---|---|---|
| fork 规范文档 | `AGENTS.md`（重构为唯一权威）、`CLAUDE.md`（改为指针）、`docs/fork/*` | 已落盘（12a4a6dc） |
| CLI 数据外发斩断 | sync.js/serve.js/init.js/cli.js/bin/status/doctor/diagnostics | 代码完成+测试通过（16ac2e60/e6176de0/后续修正） |
| local-api 云端点切除 | local-api.js 3699→2356 行；runtime-config 恒空；local-sync 纯本地版 | 代码完成+测试通过 |
| WebDAV 同步核心 | src/lib/webdav/* + src/lib/sync-store/* + serve 接入 + /api/webdav/* | 代码完成；模拟双设备 5/5 通过（cfbdd832/e6176de0） |

### 3.2 计划中（按里程碑，详见 STATUS.md）

**M2 断开官方数据外发（最高优先）**——即使账号代码暂时残留，也不允许任何数据出站：
- `src/commands/sync.js`：删除/禁用 `drainQueueToCloud()`（:4435-4500 附近）、上传判定块（:3609-3800）、`INGEST_SLUG`、`finishCloudDeviceUsageReset`、telemetry 调用（:3823 附近）。
- `src/commands/serve.js`：删除心跳（:267-272）与 star-cta（:246）。
- `src/lib/telemetry.js`、`upload-queue.js`、`upload-throttle.js`、`cloud-usage-reset.js`、`function-url.js`、`cloud-account.js`、`cloud-device-token.js`、`bearer-token.js`、`src/commands/device-login.js`：退出运行路径（文件保留/删除按依赖清理）。
- `src/lib/local-api.js`：删 `/api/auth/*` 反代（:1672-2064）、`tokentracker-cloud-session`/`cloud-usage-reset`/`local-sync`（云上传入口）、`user-status`/`provider-key`（云）、avatar-proxy；**保留**本地 pets/subscription-manager/skills 的 API 中仍属保留功能的部分。
- `src/lib/browser-auth.js`：保留通用 `openInBrowser`/`isCommandAvailable`，删 OAuth 回调服务器。
- `src/lib/runtime-config.js`：剥离 InsForge 常量与 deviceToken 解析，保留本地配置解析。

**M2 dashboard 断开官方云**：
- 路由/页面删除：`LoginPage`、`ResetPasswordPage`、`NativeAuthCallbackPage`、`DevicePage`（改为 fork 设备页）、`LeaderboardPage`、`LeaderboardProfilePage`、`CloudPage`、`CloudCheckoutPage`、`SelfHostPage`；`App.jsx` 相应路由与云门控、`InsforgeAuthContext`（换恒本地 stub）、`LoginModalContext`、`AccountViewContext`（改本地多设备视图）、`use-cloud-usage-sync`。
- `dashboard/src/lib/insforge-config.ts`（SDK 唯一 import 点）与 `@insforge/sdk` 依赖一并移除。
- `lib/api.ts` 云函数块、`config.ts` 云 URL、`analytics.js`（PostHog）、sentry 默认关闭。
- 侧边栏/导航：去 leaderboard/cloud/账户区。

**M2 原生端**：
- macOS：`DashboardWindowController.swift` 的 `nativeOAuth`/auth 回调/`NativeBillingReturn`；`TokenTrackerBarApp.swift` 深链 `auth/*`、`billing/*`；灵动岛视图与开关、宠物入口（按需求删除）；WidgetKit target 从 project.yml 排除（首版）。
- Windows：`OAuthLoginWindow.cs`、`UrlProtocol.cs` 深链 `auth/billing`、托盘宠物/配额小组件菜单（按需求处理）、`CloudUsageExport` 云导出分支。

**M3+ 同步与存储**：见 `SYNC_DESIGN.md`（新模块 `src/lib/webdav/*`、`src/lib/sync-store/*`，对 `sync.js`/`local-api.js` 最小侵入接入）。

**M4 价格**：`src/lib/pricing/index.js` 增加 reload 入口（上游 `ensurePricingLoaded` 仅进程启动加载一次——常驻 serve 内存表不随磁盘缓存更新，这是上游已知缺口）；用户自定义价格层插入 `lookupPricing` 之前；`subscription-manager` 扩展金额字段或新建 `fork-expenses` 模块。

**M5 应用标识隔离（与官方版并存）**：
- macOS：project.yml `PRODUCT_BUNDLE_IDENTIFIER`（现 `com.tokentracker.bar`）、`PRODUCT_NAME`（现 `TokenTracker`）、URL scheme（现 `tokentracker`）、更新缓存目录。
- Windows：`installer/TokenTracker.iss` AppId（现 `{{8F2A6C71-...}}`）与 AppName、csproj AssemblyName/Product、`UrlProtocol.cs` scheme、`%LOCALAPPDATA%\TokenTracker` 目录。
- 更新器：macOS `UpdateChecker.swift`（repo=`xiufengsun/TokenTracker`，启动静默检查→下载官方 DMG 覆盖 `/Applications/TokenTracker.app`）与 Windows `UpdateReleaseClient.cs`（4 个 URL 全指官方 repo，6h 定时 + `/VERYSILENT` 覆盖安装）——**必须首先禁用**（首版策略：默认关闭 + 不指向官方 repo），dashboard `MenuBarSection.jsx` 的 GitHub releases 检查同步禁用。
- CLI 数据目录 `~/.tokentracker`：【默认】首版共用（fork 语义与官方数据兼容，官方版数据可无缝被 fork 读取；完全隔离反而丢失历史）。风险：官方版与 fork 同时运行会写同一文件——验收时注意。若用户要求隔离再改 `tracker-paths.js`。

## 4. 上游可复用资产清单（fork 直接借用，不重写）

| 资产 | 位置 | fork 用途 |
|---|---|---|
| 小时桶 append-only 账本 + "最后一条 per key 胜"读端 | `queue.jsonl` + `src/lib/async-queue-reader.js` | WebDAV 同步的桶级数据载体（整行 upsert、重放幂等——上游云 ingest 已验证的合并语义） |
| 项目×小时桶 | `project.queue.jsonl`（上游本地专用不上传） | fork 将其纳入同步（新导出器，不改上游写入路径） |
| 跨设备导入账本 | `src/lib/local-usage-transfer.js`（v1 schema、sequence 单调、双段确认导入、self_import/snapshot_conflict 检测、≤5MB/100k 行/32 设备） | 格式与状态机参照；fork 的 v2 扩展项目/会话明细，突破其"无明细"限制 |
| 设备身份 | `src/lib/machine-id.js`（config.json 持久 + ~/.config seed，硬件指纹兜底） | 直接复用为设备 ID |
| 账号级去重 | `src/lib/account-usage-dedup.js`（cursor 整行取 MAX；trae-cn 会话级 LWW，`snapshot_verified_at` 严格大于才替换，缺失≠删除） | 多设备同步合并时沿用同语义 |
| 项目识别 | `rollout.js` `resolveProjectMetaForPath`/`canonicalizeProjectRef`（git remote 归一化去凭证，`public_verified` 状态） | 同一仓库跨设备归并的依据 |
| 会话明细 sidecar | `src/lib/session-analytics.js`（`session.queue.jsonl`，v27） | fork 长期明细存储的**上游字段来源**；fork 新增导出层剥离本地敏感字段（title 保留、cwd/绝对路径不导出） |
| 归档扫描 | codex/acode `archived_sessions` 深扫 + 事件级去重（issue #187） | 直接复用 |
| 价格管线 | `src/lib/pricing/`（四级兜底 + curated 优先 + DeepSeek 分时 + 长上下文档 + 速度档） | 全保留，加 reload + 用户覆盖层 |
| 汇率 | `dashboard/src/lib/exchange-rate.ts` + `currency.ts`（open.er-api.com，24h TTL） | 保留 |

## 5. 上游已知问题（与 fork 改动引入的问题区分）

- **serve 内存价格表不自动刷新**：`ensurePricingLoaded` 仅加载一次（`state.loaded` 门控），磁盘缓存更新后常驻进程不感知。上游现状，fork M4 修复。
- **session sidecar 不保留已删除源文件的会话**：sidecar 按发现文件整体重建（5min TTL）。上游现状；fork 的长期明细持久化（M2/M3）解决。
- **queue.jsonl 桶行对"源删除"保留**（append-only 无例行删除，修复有 GUARD）——上游 0.26.3 曾因误清 Claude jsonl 丢 21.7 亿 token 后回滚（sync.js:255-268 注释）。fork 同样不得引入此类清理。
- **`project.queue.jsonl` 无 model 列**——项目视图按 source 聚合不含模型分解，上游现状，fork 同步格式如实沿用（不扩列，避免重写上游聚合）。
- 上游云的 `cloud-usage-reset`（清空设备用量整队列重放）语义与 fork"历史保留"原则冲突——fork 不移植该行为。
- **zcode 限额缓存的 unknown 身份分区**（#940 设计）：上游允许 `identity="unknown"` 的缓存分区（仅同身份可读），意在防跨登录泄漏；但 ZCode 4.x 的 `enc:v2:os:` 凭据元数据不可读时，切换前后的两个登录都折叠为 "unknown"，切换 + 网络失败时会用旧登录的额度条。fork 收紧：unknown 身份一律不写/不读窗口缓存（仅可证身份参与缓存）。
- **上游测试的日期炸弹**：`test/qoder-cn-cli-limits.test.js` 夹具 `expires_at=2026-12-01T00:00:00Z`，窗口一过 rollover 判定即失败；fork 本地改 2027-12-01，建议报上游。

## 6. 2026-12-01 上游核对与整体跟进（b7ae2660 → 2febc51c，246 提交，已完成合入）

上游这个月的三大动作：**Cloudflare 云后端迁移**（替代 InsForge，约 10+ 提交）、**限额共享缓存管线重构**（`shared last-good cache pipeline`，issue #941，约 20 提交）、**一批采集器正确性修复 + 新工具**。其余为 leaderboard/SEO 运营、发布 chore。

**执行方式（比最初分层 cherry-pick 更彻底）**：先按批次 1 cherry-pick 后发现统计层测试互相牵连（216 失败），遂改为**整体对齐**——fork 自有改动只占 16 个文件（cli.js、commands/{doctor,init,serve,status,sync}.js、lib/{diagnostics,doctor,local-api}.js、webdav/*、sync-store/*、已删 device-login.js + 本日新改 zcode-limits.js），其余 src/、dashboard/、test/、scripts/ 全部 checkout 到 upstream/main 最终版；根/dashboard 的 package.json 依赖随之对齐（版本号保留 fork 的）。

### 已合入（统计层 = 上游最终版）

- 采集器修复全部进入（含 DSH 去重/历史修复、zcode providerId 重命名、qoder cache 双计、codex legacy buckets、Claude dedup 基建、antigravity 发现、workbuddy/DeepAI/pi 等新采集器）。
- 价格表全部进入（GPT-6.2 全系/Gemini 4/qwen4-max/Claude Mythos+Fable/grok-4.7/Antigravity 修正/LiteLLM 提升、成本保留 provenance 基建）。
- limits 共享 last-good 缓存管线整块（含 zcode disk cache、other-region 快照、CN CLI 修复、antigravity 2.34 恢复、qoder/ark 迁移）。
- DSH sessions 浏览器 + 性能指标 + pi sessions + sessions 基建终态。
- cherry-pick 保留记录的提交：批次 1 约 40 个 + 原生簇 `b0aa1363`(静默启动)/`17b8ac09`/`d3212357`(Keychain CA)/`1f9486e5`/`ce8bc2da`/`d4a6241a`/`eaad1644`/`26638f9e`/`8b49cd2b`/`e20958ce`/`061a73a5`/`79980fae`/`d6542abf`(trae 诊断部分)/`2e89e6f6`/`a704de6b`(先服务后维护，serve.js 手工移植)/`6ec5473b`/`fc70e520`(dashboard final 已含，仅补 Swift store)。
- **zcode 账号切换修复（fork 自有，重放在上游最终版上）**：上游最终版不认 ZCode 4.x 的 `coding-plan:account:<family>-team-coding-plan` 命名、未处理 enc:v2 加密凭据。fork 加固 = ownership gate（per-account 布局中无人作保的 config.json 旧 key 不再供数）+ team 命名识别 + enc:vN 凭据不出站 + 业务层 401/403 转为可操作的重新登录提示 + **unknown 身份永不写/读窗口缓存**（enc:v2 时代所有登录都是 unknown，上游的身份分区缓存会跨账号泄漏旧登录的额度条——这是对上游 #940 设计的收紧，见 §5）。

### 未合入（与 §2 策略一致）

- Cloudflare auth 迁移、leaderboard、billing、Pro membership、SEO badges、legacy CLI 升级引导（`633d4654`）——提交在 upstream 历史里，但 fork 侧对应模块/端点已切除或从不引入；dashboard 暂取上游终态（含死 UI，fail-closed），待 M2c 切除。
- 灵动岛 UI 簇：`1bd6bc72`/`c638d187`（其中 usage-limits 的 gateway-credits 计算与 provider 词表已随整体对齐进入，仅岛 UI 与 customCredits 卡片 UI 未接）；`03b1bd89`/`9631b9d8`（已删功能的修复/revert 对）。
- `04ffbc6f`（local-sync 扫描超时窗口）：fork 的 local-sync 已重写为纯本地版，不适用；如后续需要再摘。

### 测试清理与已知失败（本日决策）

- 删除 20 个测试：云上传/成本 provenance wire/云 functions 端点（usage-evidence、account-summary-model-wire、local-api-cursor-connection、cloud-* 9 个）、发布/DMG 打包、Linux 客户端（非目标）、灵动岛簇（custom-credits），以及 **deferred 簇**（claude-backend notify provenance、codex-tier-breakdown、local-api-zero-token-visibility、session-response-cache、t3-quota-source——它们的 src 侧依赖 fork 未重切的 sync.js/local-api.js 端点）。
- 已知失败 3 个（全部 native，挂 M2d）：`macos-server-owned-cleanup`（b0aa1363 真实 spawn 集成）、`macos-usage-limits-timeout`（StatusBarController 持久化流，需 e88027c6/edf315b2 的 Swift 侧最终态）、`native-qa-server`（M2 起的环境相关既有失败）。
- fork 本地修的测试：qoder-cn-cli-limits 夹具日期炸弹（expires_at 已过期会被 rollover 判定丢弃——上游测试在 2026-12-01 后必挂，本地改 2027 并值得报上游）；serve-port-hint 补 `replace:true`（d3212357 原位重启语义）；scip-typescript 钉 0.6.1（0.6.2 挪走 scip 运行时，scripts/graph 挂——上游 lockfile 钉 0.6.1，纯 `^0.6.0` 安装会踩）。

### 遗留（下一里程碑）

1. **sync.js / local-api.js / init.js 按上游终态重切云逻辑**（原 M2a 在新基线上的重做）：消除 deferred 簇的端点缺口，之后可恢复被删的 5 个测试并接入成本 provenance/DSH 会话端点等。
2. M2c dashboard 切除（现 dashboard = 上游终态 + 云端点 404 fail-closed）。
3. M2d 原生端切除（岛 UI、宠物入口等仍在上游终态里）+ 收敛上面 3 个 native 失败。

另：上游新分支 `fix/1210-antigravity-gemini-quota-merge` 开发中，上游节奏快（月均 200+ 提交），建议保持每月至少核对一次。
