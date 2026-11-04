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
| 上次核对时间 | `2febc51c`（upstream/main） | 2026-12-01 | 距上次核对 36 天，新增 246 提交（v1.4.12→v1.5.35）；评估结论见 §6，**未合并** |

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

## 6. 2026-12-01 上游核对（b7ae2660 → 2febc51c，246 提交，未合并）

上游这个月的三大动作：**Cloudflare 云后端迁移**（替代 InsForge，约 10+ 提交）、**限额共享缓存管线重构**（`shared last-good cache pipeline`，issue #941，约 20 提交）、**一批采集器正确性修复 + 新工具**。其余为 leaderboard/SEO 运营、发布 chore。

**结论：值得分层跟进，不整体合并。** 关键有利条件：fork 对 `rollout.js`、`pricing/`、`session-analytics.js` **零改动**，上游统计修复几乎都落在这些文件，cherry-pick/局部 merge 冲突极小；冲突只会集中在 `sync.js`/`serve.js`/`local-api.js`（上游 +227/+17/+923 行 vs fork 大删，且多为云逻辑，本来就不要）。

### 批次 1（建议尽快——统计正确性影响已落盘数据，拖久错误累积；预计低冲突）

- **采集器修复**（rollout.js 为主）：`78ac3efa` Claude CLI SDK 去重（含 209 行新测试）、`8dbf8d8e` qoder cache 读双计、`5d0b3a2c`+`c3b8643c` codex legacy buckets 配对、`0258ac0b` codex session/小时账本对齐、`ae64e97c` codex daily distinct models、**`f1fdd150`+`cf29548d` DSH 去重/历史修复（DeepSeek Harness = 主要工具，此前存在重复计数）**、`d7228d0b`+`529227df` workbuddy JSONL 尾部/游标、`2f19cd46` qoder shape drift、`bf256b72` qoder auto 归属、**`559d7c7f` zcode providerId 字段重命名适配（主要工具）**、`775d525f`/`6f181912`/`e5e7edce` antigravity 发现修复、`dc0c5ff5` cursor CSV request-only、`cb02b713` Cursor Grok Bot 成本、`ba3d29d0` omp perf。
- **新采集器**：`5b0a5a2e` DeepAI Code、`a2483443` pi、`2ea40108` workbuddy CN/AI 分拆。
- **DSH sessions 明细**：`64bbaa5d`（+1242 行 `src/lib/dsh-session.js` + session-analytics 接入）+ `0397a2cd` 性能指标 + `47dd7775` 重试剔除——主要工具新增会话明细，直接对接 fork M3 计划。
- **价格表**（curated-overrides.json 纯数据 + index.js/matcher.js）：`b37fc286` GPT-6.2 Healthcare、`ce771c64` GPT-6.2 系列、`fea3574b` Gemini 4 Neon、`c2e0585e` qwen4-max+Claude Mythos、`31929b8f` Claude Fable 5.2、`c58cf512` Gemini 4/Cursor 变体、`6a0a1a76`+`42102e02` Antigravity 修正、`669e989f` grok-4.7、`03bfd5b2` LiteLLM-only 提升 curated；`432156a1` 的成本保留修复（注意其跨 dashboard/native 多文件，只摘 src 侧）。
- 合入后必测：`npm test` + **连续两次 sync 不重复** + 源日志删除后历史保留（AGENTS.md 规则 6）。

### 批次 2（择机整块合入）

- limits 共享 last-good 缓存管线（`d54f1650` 起约 20 提交，新 helper + 各 provider 迁移）——fork 保留厂商额度查询，建议整块不拆。
- sessions 性能：`196eaf36` payload 缩减、`5afb70b0` 响应缓存（对 fork M3 有用）。
- serve/startup：`a704de6b` 先服务后维护、`04ffbc6f` local-sync 扫描超时窗口、`6ec5473b` desktop 不开浏览器——serve.js 有 fork 改动，手术式摘取。
- macOS native：`d3212357` **bundled Node 的 Keychain CA**（fork EmbeddedServer 同场景）、`1f9486e5` SMAppService 静默、`ce8bc2da` macOS 12 guard、`17b8ac09` popover 全屏遮挡。
- Windows：`d4a6241a` 最大化窗口工作区、`eaad1644`+`26638f9e` 静默升级崩溃修复（fork 已默认禁用静默更新但代码保留，修复仍适用）。

### 批次 3（M2c dashboard 切除完成后再进）

- dashboard 侧：DSH session browser UI、状态页卡片（Devin/Factory/DeepSeek/OpenCode）、`0e4e20a5` storage quota 处理、`87e8d3bd` 等 UI 修正。

### 不合入（与 §2 策略一致）

- Cloudflare auth 迁移：`ec27e830`/`8482cc49`/`e9c9a89f`/`633d4654`/`1dcc4b9d`/`ba0114b4` 及后续。
- leaderboard：`79e5218c`/`2970caeb`/`e01a599e`/`7dedbeba`/`1a41bec9`；billing：`4c4f0a1f`/`45bba935`。
- 灵动岛：`1bd6bc72`/`c638d187`/`03b1bd89`/`9631b9d8`；Pro membership：`974825d0`/`ea663eb5`/`e2ff7493`；SEO badges 十余条；`633d4654` legacy CLI 升级引导。

另：上游新分支 `fix/1210-antigravity-gemini-quota-merge` 开发中，上游节奏快（月均 200+ 提交），建议保持每月至少核对一次。
