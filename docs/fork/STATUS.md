# STATUS — 当前阶段与事实状态

> 每次任务结束时更新。区分"设计完成 / 代码完成 / 测试通过 / 平台构建通过 / 真实网盘与双机实测通过"。

**更新时间**：2026-12-06（personal-v1.5.17 已发布）
**当前阶段**：**personal-v1.5.17 已发布**（release 470981583，latest，tag/源码 `2a0536d3`）。出货线 = `codex/personal-release-20261027`。

## 本轮：personal-v1.5.17 — 仪表盘与状态栏"今日用量"一致化（2026-12-06）

- **本轮授权**：2026-12-06 用户截图反馈应用内仪表盘"今日用量"与状态栏弹窗不一致，要求修复并据此发布双系统新版本；沿用既定发布模式（不发布 npm、不写上游、不动 Actions、不覆盖安装本机应用）。官方更新评估里的两项待决（Antigravity 额度读取路径、第一批是否集成）未带入本版。
- **现象（用户截图，约 11:10，日页、全部设备）**：仪表盘 TOKEN 总数 13.7M / ¥37.03（模型列表四行合计约 36.9M），状态栏弹窗"今日 31.8M / ¥78.63"。
- **根因（本机探针确诊，服务端没有算错）**：同一时刻的 usage-summary / daily / model-breakdown / `/api/fork/report` 在各种参数组合下结果一致（150 秒探针全部 HTTP 200、0.25–3.6 秒；4 分钟模拟突发写入的探针同样一致）。不一致来自三个界面各自持有独立快照：
  1. 仪表盘标题（`useUsageData`）与厂商卡片（`useUsageModelBreakdown`）各自读取、各自把响应缓存进 localStorage，读取失败时静默回退旧缓存且不报错。WKWebView 缓存时间戳显示两者落在不同刷新周期（卡片 11:09:18、标题 11:10:34，合计同为 36,916,766）。
  2. 焦点/可见性事件会重启标题读取，而卡片读取没有对应处理，在途的标题响应被丢弃。无头 Chrome 复现到页面的 30 秒周期，以及一段 25–65 秒的慢加载。
  3. 交互式刷新空闲 10 分钟后退避到 2 分钟、60 分钟后退避到 10 分钟。
  4. 用量以突发方式增长（每分钟 +5–13M），放大了以上时间差。
  macOS 弹窗本身已随 `queue.jsonl` 写入即时刷新（`QueueActivityMonitor` → `refreshAfterQueueChange`），本轮**没有改 Swift**。
- **修复（`2a0536d3`）**：
  1. 服务端"数据版本号"：`fork-view.js` 对桶读取路径消费的文件（`queue.jsonl`、`local-usage.json`、`fork-history/wire-buckets.json(.journal)`、`webdav/imports/<设备>/buckets.json(.jsonl/.journal)`）取 stat（大小 + mtimeNs）求 SHA-1，前 20 位即 `data_revision`。个人版每个用量读取（summary / daily / model-breakdown / report 聚合 / 离线快照视图）都带 `data_revision`，且在读取之前取值。新增 stat-only 端点 `/functions/tokentracker-usage-revision` → `{revision}`（非个人版且无远端导入时为 `null`，兼容路径不打版本号）。
  2. 仪表盘：窗口可见时每 4 秒轮询版本号，与已应用的版本号不同就整体重读（已知版本号最小间隔 5 秒、未知 15 秒；隐藏即暂停；旧服务端或 404 保持原定时节奏）。`useUsageData` 的刷新遇到同一标识的在途读取时加入它而不是重启；`useUsageModelBreakdown` 暴露 `dataRevision`；标题与卡片版本号不一致时按"未知"处理，下一次轮询两者一起重读。
  3. Windows 托盘：`UsagePoller` 在 60 秒等待内每 4 秒比对版本号，不同则提前重读（两次指纹触发的重读至少间隔 10 秒）。
  4. 顺带修复：`TokenTrackerWin.Tests` 自 1.5.13 合并后因缺 `SilentStart.cs` 无法编译——移除孤儿 Include 与孤儿测试 `SilentStartTests.cs`，测试工程恢复可跑（186/186）。
- **验证与发布**：
  - 新增测试：`test/fork-usage-revision.test.js` 5 项（读取与版本端点描述同一次同步、指纹覆盖全部输入文件、端点只发布指纹、非个人版兼容路径不打版本号、离线快照视图同样打版本号）；dashboard `local-usage-auto-refresh.revision.test.ts` 7 项、`use-usage-data.revision.test.ts` 5 项；C# `UsagePollerRevisionTests` 4 项（真实 `UsagePoller` 对回环假服务端）。
  - 全量：`npm test` 4340 项，4320 过、2 失败（1.5.13 合并遗留的两条 Windows 源码契约，与本轮无关）、1 取消（`init-local-runtime-reinstall` 的 npm 安装用例在全量运行里 300 秒超时；该文件单独重跑前后均 3/3）。dashboard vitest 1414 项，1406 过、8 失败 = 7 条既有基线（`api.account-cache` 4、`SettingsPage`、`MenuBarSection`、`UsageLimitsPanel` 各 1，与 HEAD 基线逐条相同）+ 1 条超时抖动（`use-proxy-settings`，单独重跑 7/7）。`validate:copy/locale/ui-hardcode/guardrails/versions/bot-frames`、`agent-docs-alignment`、dashboard lint/typecheck/build 全绿；`dotnet test` 186/186；`dotnet build` 0 警告 0 错误。基线对照方法：`git archive HEAD dashboard` 到临时目录跑同一批失败文件。
  - 隔离端到端实测（隔离 HOME、`:17897`、无头 Chrome 日页）：空闲 12 秒只发出 3 次版本号轮询；两次追加写入后分别在 2.9 秒、2.0 秒自动重读，标题 3.1M → 13.1M → 23.1M，与同一时刻服务端合计一致，summary / daily / model-breakdown 的 `data_revision` 与版本端点相同。
  - **macOS arm64 DMG**（`65,175,730` bytes，`sha256: aad710db...`）：`hdiutil verify` VALID、`codesign --verify --deep --strict` OK（ad-hoc）、包内 `src` / `dashboard/dist` / `bin` / `package.json` 与工作区零差异、原生二进制与 1.5.16 逐字节相同（本轮无 Swift 改动）、隔离 HOME `:17897` 冒烟 `serverVersion=1.5.17` 且新端点可用。与已发布的 1.5.16 DMG 对照：各组件体积与文件数一致，DMG 变小 1.1 MB 属压缩差异。
  - **Windows x64 Setup**（`385,221,492` bytes，`sha256: 6e02bf21...`）：`verify-windows-package` 353 文件一致（`sourceSha=2a0536d3`，包内 6207 文件）、ISCC 6.7.3 编译成功（CrossOver `tt-inno10`）、Wine `tt-smoke64` 用打包内 win-x64 `node.exe`（22.22.2）跑版本号测试与 Windows 契约测试 13/13、打包内服务端隔离 HOME 冒烟 `serverVersion=1.5.17`。Windows 实机仍未验收。
  - **远端发布校验**：`personal-v1.5.17`（release 470981583）已公开并设为 `latest`；3 项资产 GitHub 服务端 digest 与本地 SHA-256 逐字节一致，匿名 HEAD 均 HTTP 302，匿名下载的 `SHA256SUMS.txt` 与本地相同，`releases/latest` 指向新 tag。证据见 `docs/fork/evidence/release-1.5.17.json`。
  - **代理操作记录**：本轮上传全程未切换节点（`🔰 选择节点` 保持 `🇯🇵 日本S10 | IEPL`）。
- **边界**：`usage-heatmap` / `usage-hourly` 不带版本号（图表数据，与标题同一周期读取）；仪表盘隐藏期间不轮询，重新可见时立即刷新；macOS 弹窗对不是 `queue.jsonl` 写入带来的数据变化（如 WebDAV 导入他机数据）仍按原有 300 秒定时刷新；Windows 实机上的托盘提前重读只有 C# 测试与 Wine 回归，没有实机观察。

## 上一轮：官方更新评估（2026-12-05，未集成、未改代码）

- **本轮范围**：用户要求查看官方有哪些更新值得跟进。`git fetch upstream` 到 `5ffa474f`（官方 v1.5.42），相对出货线已带入的 `2febc51c` 新增 27 个提交（7 个发布提交）。只做评估与文档记录，逐项结论与证据见 `UPSTREAM.md` 同日条目。
- **需要用户决定——Antigravity 额度读取路径**：上游已把 OAuth 远端直连与本地私有 RPC 两条路径整体删除，改走官方 CLI `agy usage --json`（动机 issue #1181；Antigravity 附加条款第 6 条禁止在官方运行时之外的第三方软件里直接使用其凭证，违规可致 Antigravity 访问被暂停）。个人版 1.5.16 恰好以本地私有 RPC 为主、OAuth 远端为回退，按代码路径 IDE 未运行时会走被点名的那条。本机当前仍可用（116 ms 返回实时 4 窗口），但未安装官方 CLI，跟进上游需先安装 `agy` 并登录。
- **其余结论**：建议第一批纳入 `e84abc32`（Antigravity 用量找回，本机当前无丢失，纳入会重述历史约 −0.9%）、`37f982bf`（Claude SDK 去重）、`ca47ab44`（Grok 历史恢复期间继续入库）、`95a3a4df`（仪表盘提示位置）与 undici 8.14.0；Cursor 诊断与 pi 计价可选；Qoder、自定义网关额度、小组件、官方云迁移不纳入或不优先。
- **顺带发现**：本机 Claude 走自定义后端（设置了 `ANTHROPIC_BASE_URL`），而 fork 的 notify 处理器没有上游 #1033 的后端来源捕获，Claude 行不带 `backend_usage`；对费用与额度显示的实际影响未核实，需另立设计轮。

## 补充：personal-v1.5.16 — Antigravity 额度实时化（2026-12-03）

- **本轮授权**：2026-12-03 用户截图反馈 Antigravity 额度不实时（Cl 7d/Cl 5h 恒 100%）并授权修复后发布双平台新版本；不发布 npm、不写上游、不动 Actions、不覆盖安装本机应用。
- **根因（同一账号双路径实测对照确诊）**：Google 远端 `retrieveUserQuotaSummary` 对付费账号只返回 Claude/GPT 组（两桶 `remainingFraction=1` 且无 `resetTime`），**整个 Gemini Models 分组缺失**；而 `fetchAntigravityLimits` 远端优先且拿到 2 个窗口即早退，从不询问正在运行的本地 Antigravity 2.37.0 `language_server`（后者毫秒级返回完整 4 桶实时数据）。次因：macOS 菜单栏手动刷新按钮未带 `refresh=1`，命中后端 2 分钟内存缓存。
- **修复（`25e6dc79`）**：
  1. Antigravity 改为**本地运行中 IDE 优先**：一次共享的进程/端口扫描后先探测本地 `language_server`（`RetrieveUserQuotaSummary → GetUserStatus → GetCommandModelConfigs` 链复用提取为 `probeAntigravityQuota`，预算只花一次），远端 OAuth 读取降级为 `agy` CLI 且无 IDE 运行时的回退。
  2. 本地 quota summary 无套餐信息：新增 `finalizeLocalQuotaSummary` 按 `GetUserStatus`（同端口）→ 远端 tier → 上次好值缓存 的顺序补全 `account_plan`（直接读 `planStatus.planInfo`，规避 `normalizeAntigravityResponse` 在空 configs 时抛错）。
  3. macOS 菜单栏 Antigravity 行序改为每模型组内 **5h 在 7d 上**（对齐 Claude/Codex；dashboard 侧已是此序）。
  4. `APIClient.fetchUsageLimits` 新增 `forceRefresh`（`refresh=1`），菜单栏弹窗手动同步按钮透传，穿透服务器 2 分钟额度缓存；定时轮询保持缓存路径。
- **验证与发布**：
  - `usage-limits.test.js` 194/194 通过（新增 2 项：本地 IDE 优先于成功的远端读取、本地结果补全套餐名）；macOS 契约测试 3/3 更新后通过；全部校验器（copy/locale 2449 100%/ui-hardcode/guardrails/versions/bot-frames）、dashboard typecheck/lint/build 全绿；全量 `npm test` 4336 项 4317 过、2 失败（1.5.13 合并遗留 Windows 源码契约历史偏差，与本轮无关）。
  - 真机端到端实测（Mac，Antigravity 2.37.0 运行中）：antigravity 返回实时 4 窗口 + `plan_label`（来自运行中 IDE 的 GetUserStatus），菜单栏与 Limits 面板数据源一致。
  - **macOS arm64 DMG**（`66,274,533` bytes，`sha256: a6a473c8...`）：hdiutil verify VALID、codesign OK、包内 src/dashboard/dist 零差异、隔离 HOME `:17897` 冒烟 `serverVersion=1.5.16`。
  - **Windows x64 Setup**（`385,219,049` bytes，`sha256: f2df2154...`）：verify-windows-package 353 文件一致（sourceSha=`25e6dc79`）、ISCC 6.7.3 编译通过、Wine tt-smoke64 打包内 win-x64 node.exe 跑 usage-limits + 契约测试 194/197（1 项失败为仅真实 Windows 可测的 native 端口枚举探针，已知 Wine 局限）。Windows 实机仍未验收。
  - **远端发布校验**：`personal-v1.5.16`（release 467510792）已公开并设为 `latest`（2026-12-06 起由 1.5.17 取代）；3 项资产 GitHub 服务端 digest 与本地 SHA-256 逐字节一致，匿名 HEAD 均 HTTP 302。证据见 `docs/fork/evidence/release-1.5.16.json`。
  - **代理操作记录**：本轮发布期 `🔰 选择节点` 曾临时切 `🇯🇵 日本S05 | 下载专用 | x0.01` 与 `🇺🇲 美国S01`（原节点对 GitHub TLS 抖动），发布完成后已恢复原节点 `🇯🇵 日本S10 | IEPL` 并核实。

## 补充：personal-v1.5.15 — ZCode 4.x 额度修复与手动 API Key（2026-12-03 早）

- **本轮授权**：2026-12-03 用户明确授权按确认方案修复 ZCode 额度并发布双系统新版本；不发布 npm、不写上游、不改 Actions 开关、不覆盖安装本机应用。另授权本机代理限速时可临时切换节点并在完成后恢复原节点（本轮临时切 `🔰 选择节点` → `🇯🇵 日本S05 | 下载专用 | x0.01`，发布后已恢复为 `🇯🇵 日本S10 | IEPL` 并核实）。
- **根因（本机实测确诊）**：
  1. ZCode 4.1.2 启用了系统钥匙串加密（`~/.zcode/v2/credential-source = os`），`credentials.json` 全部 12 条目为 `enc:v2:os:` 密文，且个人版 Coding Plan 不再更新旧 `config.json`（停在 2026-09-17），此前“ZCode 重登即恢复”的预期在 ZCode 4.x 上不成立；上游截至 `v1.5.38`（`cdc1ebb2`）亦尚未适配。
  2. `zcode-limits.js` 的 `decryptZcodeCredentialValue()` 对非 `enc:v1:` 原样返回，且 `loadZcodeAccountProviderAuths()` 漏过滤 `enc:v2:os:`，导致一条 team key 密文被直接放进 `authorization` 请求头发给智谱接口，稳定报 `Not authenticated`。
  3. fork 早期裁剪云端点时误删了 `src/lib/local-api.js` 的 `/functions/tokentracker-provider-key` 路由，且 `usage-limits.js` 未向 `fetchZcodeLimits` / `zcodeCacheScope` 透传个人版 `trackerDir`。
- **修复（`b335066a`）**：
  1. `decryptZcodeCredentialValue` 拒收非 `enc:v1:` 的 `enc:vN:` 密文，绝不再发送密文到外部接口；无可用凭证时返回清晰的 ZCode 4.x OS 钥匙串加密提示（`auth_error: true`，不被外层缓存遮盖）。
  2. 复用 `provider-api-key-store.js` 新增 `zcode`（本机 `0600` 文件 `zcode-api-key.json` / 环境变量 `ZCODE_API_KEY`，绝不进入 WebDAV），恢复 `/functions/tokentracker-provider-key`（带本地鉴权与 ZCode 内外层缓存清理）。
  3. `zcode-limits.js` 支持手动 Coding Plan API Key 优先通道：按 `~/.zcode/v2/setting.json` 的 `providerFamilyDomain` 自动选择 `bigmodel.cn` 或 `api.z.ai`，以 `scrypt` 指纹隔离独立缓存文件（`zcode-provider-limits-cache.json`），跳过仅限登录态的重置卡/Start Plan 附加接口；支持未安装 `~/.zcode` 场景。
  4. Limits 面板新增官方风格 `ZcodeSetupHint`（未连接/报错态展示，可粘贴专用 Key 保存并立即刷新）与展开态防误触 `ZcodeStoredKeyEditor`（折叠态零占位，展开点击“更换 API Key”才显示输入框），补齐 `copy.csv` 与 6 语言 i18n。
- **验证与发布**：
  - 定向后端测试 135/135 通过（含新增 `local-api-provider-key.test.js`、`zcode-limits` `enc:v2:os:` + 手动 Key 回归）、`usage-limits` ZCode 手动 Key 端到端回归通过、`UsageLimitsPanel` ZCode 3/3 通过；`validate:copy/locale(2449/2449 100%)/ui-hardcode/guardrails/versions/bot-frames`、`architecture-guardrails`、`agent-docs-alignment`、`dashboard typecheck/lint/build` 全绿。（全量基线中既有 2 条 Node 与 7 条 Dashboard 测试为 1.5.13 合并遗留偏差，与本次改动无关。）
  - **macOS arm64 DMG**（`64,885,864` bytes，`sha256: ba0b7ab3...`）：`hdiutil verify` VALID、`codesign --verify --deep --strict` OK、包内 `src` 与 `dashboard/dist` diff=0、隔离 HOME `:17896` 冒烟实测 `serverVersion=1.5.15` 及新接口全通。
  - **Windows x64 Setup**（`385,223,499` bytes，`sha256: da979635...`）：`verify-windows-package` 353 文件字节一致（`sourceSha=b335066a`）、CrossOver wine ISCC 6.7.3 编译通过、Wine `tt-smoke64` 打包内 win-x64 `node.exe` 跑通 ZCode 与 provider-key 测试 126/126。Windows 实机安装/GUI 仍未验收。
  - **远端发布校验**：`personal-v1.5.15`（release 467189263）已公开并设为 `latest`；3 项资产 GitHub 服务端 digest 与本地 SHA-256 逐字节一致，匿名 HEAD 均返回 HTTP 302。证据见 `docs/fork/evidence/release-1.5.15.json`。

## 补充：personal-v1.5.14 hotfix（2026-12-01 晚）

用户报告 1.5.13 仪表盘卡 "Loading Dashboard…"。**根因**（确诊）：占位层移除依赖双 requestAnimationFrame 绘制信号，窗口被其他 Space 全屏应用遮挡时 macOS 暂停 rAF，回调永不执行；webview 实际已渲染完整 dashboard（AX 树可见主导航、菜单栏数据正常）。诊断中排除项：serve/API/HTML 全正常、浏览器直开正常、WebKit XPC 由 launchd 重父化（"无子进程"是误判）。**修复**（d237607e）：绘制信号 race 1.5s 超时 + didChangeOcclusionState 窗口重新可见时强制 dismiss（随窗口 teardown 清理观察者）。双平台 1.5.14 重建（verify 353 文件一致，双端冒烟 serverVersion=1.5.14），发布 release 464875044。1.5.13 已被 latest 取代。

## 本轮：上游合并 + 双修复 + 1.5.13 发布（2026-12-01）

1. **antigravity 额度显示 100%（用户报告，已修复）**：出货线代码停在 Antigravity 2.34 删除 GetUnleashData 之前，读不到真实数据渲染假满格；main 线已带上游 `79980fae` 多端点探测修复。真实机验证：返回真实窗口值（此前 100%/100%）。
2. **出货线整体合并 main（`036e75e6`）**：114 个冲突文件按层级解决——统计层取上游终态、fork-* 个人功能（session-sync/WebDAV delta/journal/costs/prefs）保真、workbuddy 合并单行语义与 Swift provider id 表保留、灵动岛 custom-credit UI 推迟。合并后收尾修复：local-api 同步超时语义、session-analytics 的 zcode_usage_version meta、usage-limits 外层 zcode 缓存与 zcodeObj 装配、serve parseServeScriptPath 最长前缀、六语言 i18n 键对账（+519 键 +190 行）、cli_upgrade/custom-credit 孤儿 UI 移除。
3. **构建期自动合并残留修复**：macOS `42fc7bdb`（WeeklyLimitResetDetector/NativeBridge 恢复 release 版——自动合并混入了引用 release 侧不存在符号的 main 代码）、Windows `5866fe5d`（Program/Constants/TrayStrings 恢复 release 版，删 SilentStart.cs）。
4. **版本 1.5.13 双平台构建与冒烟**：DMG（hdiutil verify VALID，Info.plist 1.5.13，embedded 1.5.13）+ Setup（verify-windows-package 353 文件字节一致；ISCC 6.7.3 via CrossOver wine）。双端 embedded server 冒烟（隔离 HOME+端口）：serverVersion 1.5.13，dashboard HTTP 200。
5. **发布与验证**：分支+tag `personal-v1.5.13`（指向 5866fe5d）已推送；release 464587328 三资产 uploaded；GitHub 服务端 digest 与本地 shasum 逐字节匹配；匿名下载 302；releases/latest 指向新 tag。证据 `docs/fork/evidence/release-1.5.13.json`。

## 测试记录

| 日期 | 范围 | 结果 |
|---|---|---|
| 2026-12-06 | `1.5.17` 今日用量一致化：全量 `npm test` + dashboard 全量 vitest + 全部校验 + 隔离端到端 + 双端冒烟 | Node 4340：4320 过 / 2 既有遗留 / 1 超时取消（单独重跑 3/3）；dashboard 1414：1406 过 / 7 既有基线 + 1 超时抖动（单独重跑 7/7）；校验器与 lint/typecheck/build 全绿；`dotnet test` 186/186；隔离端到端写入后 2–3 秒自动重读；macOS `:17897` 冒烟 `1.5.17` + Wine win-x64 `node.exe` 13/13 |
| 2026-12-03 | `1.5.16` Antigravity 本地优先回归 + 全部校验 + 双端冒烟 | usage-limits 194/194（新增本地优先 + 套餐名补全 2 项）+ macOS 契约 3/3；copy/locale/ui-hardcode/guardrails/versions/bot-frames/typecheck/lint/build 全绿；真机端到端返回实时 4 窗口；macOS `:17897` 冒烟 `1.5.16` + Wine win-x64 `node.exe` 194/197（1 项为仅真实 Windows 可测探针） |
| 2026-12-03 | `1.5.15` 定向回归 + 全部校验 + dashboard typecheck/lint/build + 双端冒烟 | 后端定向 135/135 + usage-limits 手动 Key + UI ZCode 3/3 全绿；copy/locale(2449/2449)/ui-hardcode/guardrails/versions/bot-frames/typecheck/lint/build 全绿；macOS `:17896` 冒烟 `1.5.15` + Wine win-x64 `node.exe` 126/126 通过 |
| 2026-12-01 | 出货线合并后 `npm run ci:local` | **4326 tests / 4309 pass / 0 fail** + 全部校验 + eslint + vite build 全绿 |
| 2026-12-01 | 真实数据双次 sync（合并树） | 剔除当前半小时窗口后历史桶 keys 3657→3657 全等 ✓ 零漂移 |
| 2026-12-01 | 双平台冒烟 | macOS 17891 / Windows(wine) 17892 均 serverVersion=1.5.13 HTTP 200 |

## 下一步（按优先级）

0. **等用户决定 Antigravity 额度读取路径**（跟进上游改走官方 CLI，或保留现状）；决定后才能确定下一轮集成范围。未获授权前不集成、不构建、不发布。
1. **两台机器应用内更新到 `1.5.17`**：在 Mac 与 Windows 应用内点击“检查更新”——本次更新带上仪表盘/托盘与状态栏“今日用量”一致化，并累积 1.5.15 的 ZCode 手动 API Key 与 1.5.16 的 Antigravity 实时额度。ZCode 仍需在 Limits 页面粘贴智谱 Coding Plan API Key；Antigravity 无需任何配置，IDE 运行时菜单栏即显示实时 Cl/Gm 四窗口。
2. **Windows 实机安装/GUI 验收**（历史未验证项，本轮仅交叉构建 + Wine 打包内 `node.exe` 回归）。
3. dashboard/原生端按 M2c/M2d 清单切除残留云 UI（本轮 dashboard 暂取上游终态，云端点 fail-closed）。
4. M3/M4 剩余（device 过滤、pricing reload 入口已在出货线以 reloadPricing 形式存在，需对齐检查）。

## 阻塞与依赖用户事项

- 用户决定：Antigravity 额度读取路径是否跟进上游（官方 CLI）。
- 用户操作：Mac / Windows 应用内更新到 `1.5.17`，并在 Limits 的 ZCode 卡片粘贴智谱 Coding Plan API Key。
- 坚果云实测仍待用户在应用设置填应用密码。
- 未授权项不变：npm、上游写入、Actions 开关、覆盖安装本机应用。


