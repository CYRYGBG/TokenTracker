# STATUS — 当前阶段与事实状态

> 每次任务结束时更新。区分"设计完成 / 代码完成 / 测试通过 / 平台构建通过 / 真实网盘与双机实测通过"。

**更新时间**：2026-12-13（personal-v1.5.19 已发布）
**当前阶段**：**personal-v1.5.19 已发布**（release 480055479，latest，tag/源码 `d1a1d414`）。出货线 = `codex/personal-release-20261027`。

## 本轮：personal-v1.5.19 — 对话同步列表显示 Antigravity IDE 会话名（2026-12-13，Mac 侧）

- **本轮授权**：2026-12-13 用户截图反馈：对话同步列表里 Codex 显示重命名后的对话名，Antigravity 显示 `<USER_REQUEST>` 原始模板文本或（无标题），无法辨认要迁移的会话；要求修复并检查其他 coding agent 的同类问题，修复后发布双系统新版本。沿用既定发布模式（不发布 npm、不写上游、不动 Actions、不覆盖安装本机应用）。
- **排查（对话同步三个 adapter 全查）**：Codex 标题来自 `~/.codex/session_index.jsonl` 的 `thread_name`（重命名名）✓；ZCode 来自原生 db `session.title`（本机核对有真实名称）✓；**Antigravity 损坏**——`deriveTitle` 只读 transcript 首条 `USER_INPUT` 原文（泄漏 `<USER_REQUEST>`/`<ADDITIONAL_METADATA>` 模板），从不读 IDE 存放侧边栏名的 `conversation_summaries.db`；定时/远程任务会话（无用户输入）落到（无标题）。真机核对：`conversation_summaries.conversation_id` 与 brain 目录名一致，重命名标题与 IDE 显示一致。
- **修复（`82eb1084`，仅 `src/lib/session-sync/adapters/antigravity.js` + 测试）**：
  1. `listConversations` 先按 brain root 读 `<install>/conversation_summaries.db`（`readSqliteJsonRowsAsync`，CLI 优先、node:sqlite 回退，失败静默降级到 transcript 推导），`conversation_id` → `title`（trim，200 字符）优先。
  2. transcript 回退解包：`<USER_REQUEST>` 内文优先（无包裹时截掉 `<ADDITIONAL_METADATA>`），空白折叠为单行（120 字符）。
  3. 无 `USER_INPUT` 的系统触发会话：首条 `SYSTEM_MESSAGE` 的 `content=` 载荷（截到 `</SYSTEM_MESSAGE>` 前）作为最后回退。
  4. 真机全量核对（38 会话）：0 个（无标题）、0 处标签泄漏；重命名会话（扩展实验 / 新版本实验设计 / 交底书撰写 / 数学角度研究等）与 IDE 一致。
- **版本撞车处理**：本轮最初基于 1.5.17 顶点构建并尝试推送 `personal-v1.5.18` 时发现远端已有同名分支推进与标签——**另一并行会话已于 2026-12-10 发布了 personal-v1.5.18**（ZCode API Key 卡片入口，`09cf2c97`+`e2ecc656`+`bbf96878`，release 476578154，资产齐全）。处理：删除本地撞名标签；变基到 `bbf96878`（对方只改 dashboard/版本文件/docs，与 adapter 修复零冲突；变基后 fix 提交 `82eb1084` 只含 adapter+测试）；版本升 **1.5.19**（`d1a1d414`）；合并树全量重新验证后重建双平台。教训已录：并行会话共用 checkout 时推送前先 fetch 核对远端（既有关联记忆）。
- **验证与发布（合并树 `d1a1d414`）**：
  - 全量 `npm test` 4341 项：4322 过、2 失败（1.5.13 合并遗留的两条 Windows 源码契约，与历轮基线逐条相同）、0 取消；dashboard lint/typecheck/build 全绿、定向 vitest（UsageLimitsPanel 69 + SessionSyncPanel 7）76/76（对方 1.5.18 的面板用例全过）；全部校验器（copy 2451 / locale 2451 100% / ui-hardcode / guardrails / versions v1.5.19 / bot-frames）、`agent-docs-alignment` 8/8；`dotnet test` 186/186。
  - **macOS arm64 DMG**（`65,197,391` bytes，`sha256: e1cd6110…`）：hdiutil verify VALID、codesign OK（ad-hoc）、Info.plist 与 embedded package.json 均 1.5.19、包内 src/dashboard/dist/bin/package.json 与工作区零差异、包内 adapter 哈希一致；挂载 DMG 后隔离 HOME `:17897` 冒烟 `serverVersion=1.5.19`、鉴权 session-sync/local 正常、dashboard 200。与 1.5.18 的 DMG 相比本轮含其全部 dashboard 改动。
  - **Windows x64 Setup**（`385,224,864` bytes，`sha256: 8d014ed3…`）：`verify-windows-package` 353 文件一致（`sourceSha=d1a1d414`，包内 6207 文件）、ISCC 6.7.3 编译成功（CrossOver `tt-inno10`，`/DMyAppVersion=1.5.19`）、打包内 win-x64 `node.exe` 跑 session-sync 测试 17/17、打包内服务端（tt-smoke64、隔离 HOME、`:17898`）冒烟 `serverVersion=1.5.19` + dashboard 200 + 鉴权端点正常；冒烟后整树进程清理干净（含 winedevice/svchost/explorer，Dock 无残留）。Windows 实机仍未验收。
  - **远端发布**：分支 + 标签 `personal-v1.5.19`（指向 `d1a1d414`）已推送；release 480055479 已公开（gh api POST 建 release，SHA256SUMS 与 DMG 经 uploads.github.com 上传，DMG 服务端 digest `sha256:e1cd6110…` 与本地逐字节一致；Setup 首传落地 starter 态后同名重传顶替——历史配方再次有效）。证据见 `docs/fork/evidence/release-1.5.19.json`。
- **边界**：对话同步功能面不变（仍只有 codex/zcode/antigravity 三个 adapter）；远端列表标题沿用上传时快照（registry），本机改名后需重新上传才会刷新远端条目名；`conversation_summaries.db` 由运行中的 IDE 持有 WAL，读取失败时静默回退 transcript 推导（老格式下会显示解包后的首条提问而非重命名）；Wine 侧无 Antigravity 数据，标题链路未在 Wine 实测。

## 本轮：personal-v1.5.18 — ZCode 手动 API Key 入口在"已连接"卡片上可达（2026-12-10，Windows 侧）

- **本轮授权**：2026-12-10 用户反馈 MacBook 上已有"输入 GLM（智谱）套餐 API Key 查询额度"的功能，而这台 Windows 电脑的 ZCode 额度里找不到同样的入口；要求调查原因，功能未更新就更新，只有 macOS 有就补到 Windows，并发布新版本、更新本机版本。本轮在 Windows 开发机上完成：推送源码与 tag、发布双平台安装包到个人 fork、用应用自身的更新器升级本机。不发布 npm、不写上游、不改 Actions 开关（个人 macOS 工作流是既有的唯一 active 工作流，其余保持禁用）。
- **调查结论（只读核实，未改用户数据）**：
  1. 用户说的功能是 1.5.15（`b335066a`）的 ZCode 手动 Coding Plan API Key 通道。后端（`zcode-limits.js`、`provider-api-key-store.js`、`/functions/tokentracker-provider-key`）与仪表盘（`UsageLimitsPanel.jsx`）都是两平台共享的代码，并非 macOS 独有。
  2. 本机仓库停在 1.5.12（`91b4e4ae`），远端出货线已到 1.5.17（`fe34c9c9`），中间五个版本的提交没有同步到本机。本机仓库已快进。
  3. 本机安装的个人版已是 **1.5.17**（`D:\01.软件\TokenTracker Personal\`），其生效的前端 bundle 含 "Connect ZCode Coding Plan" / "Replace API key"，后端含手动 Key 通道：功能早已随 1.5.17 装在本机。
  4. 看不到入口的原因是显示条件：Key 输入框只在 ZCode 卡片"未连接"（`configured:false`）或"报错"（`data.error`）时随 `ZcodeSetupHint` 出现，或已有本机保存的 Key（`credential_source === "stored"`）时显示"更换 API Key"。本机 ZCode 在 `~/.zcode/v2/config.json`（2026-09-18 之后未再更新）里留有明文 `builtin:bigmodel-coding-plan` Key，`credentials.json` 的 10 条都是 `enc:v2:os` 密文；候选排序后 `provider:config` 的明文 Key 被采用，额度实时读取成功，卡片处于"已连接"且不带 `credential_source`，于是没有任何 Key 入口。用运行中 1.5.17 的本地 API 只读核实：`zcode` = configured、套餐 Lite、5h / Weekly 实时（`stale:false`）；诊断脚本确认唯一候选 `auth_source=provider:config`，没有 `zcode-api-key.json`，也没有 `ZCODE_API_KEY`。
  5. 两台电脑的差别不在平台，而在 ZCode 本地凭证的布局：Mac 的 ZCode 4.x 把凭证放进了系统钥匙串（卡片报错 → 显示输入框），本机是 3.x 遗留的明文 config（卡片已连接 → 输入框被隐藏）。
- **修复（`09cf2c97`，仅仪表盘）**：`ZcodeStoredKeyEditor` 改为 `ZcodeKeyEditor({ stored })`。ZCode 卡片展开时始终渲染折叠入口（不占位，点击才出现输入框）：已保存 Key → "更换 API Key"；否则 → "使用 API Key"，并带一行说明"当前额度使用 ZCode 保存在本机的密钥读取。在此粘贴 API Key 后将改为使用该密钥。"；来自环境变量的 Key（`credential_source === "env"`）保持只显示 `EnvCredentialNotice`，因为环境变量优先于面板保存的 Key，入口不应承诺做不到的切换。新增 `limits.zcode.apiKey.use` / `limits.zcode.apiKey.switchNote` 及 zh / zh-TW / ja / ko / de 文案。后端未改。
  - 行为提醒：手动 Key 是独占通道，保存后只用手动 Key 读额度，本机"读 ZCode 遗留明文 Key"的自动通道不再使用。重置卡 / Start Plan 这类登录态附加项在本机两种通道下都不可用（`credentials.json` 为 `enc:v2:os` 密文），切换不会少显示内容。本机自动读取目前可用，是否填写专用 Key 由用户决定。
- **顺带**：`UsageLimitsPanel.test.jsx` 的 Qoder 用例改为上游同名用例的原文（"drops an empty Plan Credits row and keeps Ultimate Free Calls"）。1.5.13 合并带入了上游"全零 Plan Credits 行不显示"的行为，fork 的旧断言没跟着改，自 12-01 起一直失败。
- **验证**：
  - 新增仪表盘测试 2 项：读 ZCode 自存 Key 的已连接卡片上，折叠时无入口 → 展开出现"使用 API Key" → 点开显示说明 → 保存后调用 `saveProviderApiKey("zcode", …)`；环境变量 Key 时只显示环境提示、不出现两个 Key 入口。`UsageLimitsPanel` 69/69。
  - 后端定向（`zcode-limits` / `usage-limits` / `local-api-provider-key` / `provider-api-key-store`）320 项：318 过、2 既有平台跳过、0 失败。最终提交上 Node 全量 4342：4291 过、2 失败（1.5.13 合并遗留的两条 Windows 源码契约）、0 取消、49 跳过。
  - dashboard vitest 1416：1410 过、6 失败，全部是既有基线（`api.account-cache` 4、`SettingsPage`、`MenuBarSection` 各 1）；原第 7 条 `UsageLimitsPanel` 已随本轮修复消失。`validate:copy`（2451 条）、`locale`（2451/2451）、`ui-hardcode`、`guardrails`、`versions`、`bot-frames`、architecture-guardrails、dashboard typecheck / lint / build 全绿；`dotnet test` 185 过 / 1 跳过。
  - 真实接口（隔离目录，源码与打包内运行时各一次）：把本机 ZCode 遗留 Key 写入**隔离的** tracker 目录后走手动通道请求智谱真实接口，返回 Lite 套餐 5h / Weekly 实时窗口与 `credential_source: stored`；错误 Key 返回可操作的 `auth_error`。没有写入真实数据目录。
  - 隔离服务 + 应用内浏览器（隔离 HOME、`:17899`，只读指向本机 ZCode 配置以复现"已连接"状态）：展开 "ZCode Lite" 出现"使用 API Key"；点开显示说明与密码输入框；填入测试 Key 保存后，Key 落盘到隔离目录，`provider-key` 报 `source: stored`，卡片自动刷新为手动 Key 状态。
- **构建**：
  - **Windows x64（本机）**：dashboard build → `bundle-node.ps1`（Node 22.22.2，官方 SHASUMS 校验）→ 全新 self-contained publish → 新鲜重拷 `EmbeddedServer` → `verify-windows-package`（353 个内嵌输入逐字节一致、包内 2608 个文件、`sourceSha=e2ecc656`、单一 main bundle）→ Inno Setup 6.7.3 编译。`TokenTrackerPersonal-Windows-x64-Setup.exe`，299,823,705 字节，sha256 `a7d41b20…6c83`。包内冒烟：打包内 `node.exe` 跑后端定向 324 项（322 过 / 2 跳过）；打包内服务端在隔离 HOME 握手 `serverVersion=1.5.18`，首页与额度接口 200；打包内运行时走手动 Key 通道请求真实接口通过。
  - **macOS arm64**：个人 macOS 工作流（仅 dispatch）首轮 run 48533791158 排队约 15 分钟后被 GitHub 取消（`cancelled`、无 runner、steps=0，注解 "not acquired by Runner of type hosted … capacity constraints"，同 1.5.3 / 1.5.6 的签名）；重派 run 48536657758 一次通过（12 步全过，`headSha=e2ecc656`）。DMG 73,029,747 字节，sha256 `4f440e0e…6d0e`，与 `macos-build.json` 的 `dmgSha256` 一致；清单里 87 个原生源文件的哈希与本机 tag 提交逐个吻合。未在 macOS 实机上挂载或运行这个 DMG。
- **发布**：2026-12-10 19:45:38（Asia/Shanghai）[personal-v1.5.18](https://github.com/CYRYGBG/TokenTracker/releases/tag/personal-v1.5.18) 已公开并设为 latest（release 476578154，draft=false / prerelease=false）。先建草稿上传三资产（草稿对更新器不可见），核对大小与服务端 digest 后再发布。标签与双平台构建源码固定 `e2ecc656`。匿名核验：`releases/latest` 解析为 personal-v1.5.18（发布后一分钟内曾命中 GitHub API 的 60 秒公共缓存、仍显示 1.5.17；缓存过期后直连、代理、带鉴权三条路径一致）；三资产的大小与 digest 与本地 SHA-256 一致；`SHA256SUMS.txt` 匿名下载与本地逐字节相同；DMG 全量匿名下载哈希一致；两个安装包首 / 中 / 尾各 1 MiB 匿名取样与本地相同。资产上传与下载走 127.0.0.1:7897。证据 `docs/fork/evidence/release-1.5.18.json`。
- **本机更新（Windows 实机，应用自身的更新器）**：本机已开启自动更新。结束正在运行的 1.5.17 实例后以 `--startup` 重新启动，其余全部由应用完成：19:49:57 `update available current=1.5.17 latest=1.5.18` → 19:51:18 下载完成（299,823,705 字节）→ 19:51:19 `sha256 verified a7d41b20…` → 启动静默安装 → 19:51:31 自动重启 → `up to date current=1.5.18`。更新后核对：主程序 `1.5.18+e2ecc656`、注册表 DisplayVersion 1.5.18、握手 `serverVersion=1.5.18`；安装目录里生效的前端 bundle 与本轮构建产物逐字节相同，`src` 与构建树一致；数据目录、WebDAV 配置与原生设置（含自动更新开关）未变，没有产生手动 Key 文件。在已安装应用上打开限额页（只读）：ZCode Lite 卡片折叠时无入口，展开后出现"使用 API Key"，输入框保持折叠（截图 `evidence/windows-personal-1.5.18-zcode-key-entry.png`）。这是 Windows 实机应用内升级的首次完整留证。升级后第一次 WebDAV 同步正常：20:07:09 发起 → 20:07:22 成功，无失败记录、非部分成功、无退避。
- **边界与观察**：
  - 本机安装目录留有历次原地升级不会清理的死文件：嵌套的 `EmbeddedServer\EmbeddedServer`（2312 个文件、131.5 MB，来自此前的交叉构建）与 21 个历史 `main-*.js`。它们不被引用，本轮构建产物本身只有 2608 个文件和单一 main bundle。未手动清理。
  - 仓库里还留着早期草稿 release `personal-v1.4.17`（id 426496369，含旧附件），本轮未动。
  - macOS 侧本轮没有 Swift 改动；DMG 未做实机挂载 / 运行验证，依据是工作流内的版本、签名与载荷断言。MacBook 需在应用内"检查更新"才会拿到 1.5.18。
  - 两条 Node 既有失败（`windows-launch-activation`、`windows-server-manager-lifecycle`）与 6 条 dashboard 既有失败未在本轮处理。

## 上一轮：personal-v1.5.17 — 仪表盘与状态栏"今日用量"一致化（2026-12-06）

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
| 2026-12-13 | `1.5.19` Antigravity 会话名：合并树全量 `npm test` + 定向 vitest + 全部校验 + 双平台重建冒烟 | Node 4341：4322 过 / 2 既有遗留 / 0 取消；UsageLimitsPanel 69 + SessionSyncPanel 7 = 76/76；校验器与 lint/typecheck/build 全绿；`dotnet test` 186/186；真机 38 个 Antigravity 会话标题全可辨认（0 无标题 / 0 泄漏）；macOS DMG 挂载冒烟 `1.5.19` + Wine win-x64 `node.exe` 17/17 + 打包内服务端隔离冒烟 `1.5.19` |
| 2026-12-10 | `1.5.18` ZCode 手动 Key 入口：全量 `npm test` + dashboard 全量 vitest + 全部校验 + 双端冒烟 + Windows 实机应用内升级 | Node 4342：4291 过 / 2 既有遗留 / 0 取消 / 49 跳过；dashboard 1416：1410 过 / 6 既有基线；校验器与 lint/typecheck/build 全绿；`dotnet test` 185 过 / 1 跳过；打包内 win-x64 `node.exe` 后端定向 324（322 过 / 2 跳过）+ 服务端隔离冒烟 `1.5.18`；macOS run 48536657758 成功；Windows 实机：更新器下载 → SHA256 校验 → 静默安装 → 自动重启到 1.5.18 |
| 2026-12-06 | `1.5.17` 今日用量一致化：全量 `npm test` + dashboard 全量 vitest + 全部校验 + 隔离端到端 + 双端冒烟 | Node 4340：4320 过 / 2 既有遗留 / 1 超时取消（单独重跑 3/3）；dashboard 1414：1406 过 / 7 既有基线 + 1 超时抖动（单独重跑 7/7）；校验器与 lint/typecheck/build 全绿；`dotnet test` 186/186；隔离端到端写入后 2–3 秒自动重读；macOS `:17897` 冒烟 `1.5.17` + Wine win-x64 `node.exe` 13/13 |
| 2026-12-03 | `1.5.16` Antigravity 本地优先回归 + 全部校验 + 双端冒烟 | usage-limits 194/194（新增本地优先 + 套餐名补全 2 项）+ macOS 契约 3/3；copy/locale/ui-hardcode/guardrails/versions/bot-frames/typecheck/lint/build 全绿；真机端到端返回实时 4 窗口；macOS `:17897` 冒烟 `1.5.16` + Wine win-x64 `node.exe` 194/197（1 项为仅真实 Windows 可测探针） |
| 2026-12-03 | `1.5.15` 定向回归 + 全部校验 + dashboard typecheck/lint/build + 双端冒烟 | 后端定向 135/135 + usage-limits 手动 Key + UI ZCode 3/3 全绿；copy/locale(2449/2449)/ui-hardcode/guardrails/versions/bot-frames/typecheck/lint/build 全绿；macOS `:17896` 冒烟 `1.5.15` + Wine win-x64 `node.exe` 126/126 通过 |
| 2026-12-01 | 出货线合并后 `npm run ci:local` | **4326 tests / 4309 pass / 0 fail** + 全部校验 + eslint + vite build 全绿 |
| 2026-12-01 | 真实数据双次 sync（合并树） | 剔除当前半小时窗口后历史桶 keys 3657→3657 全等 ✓ 零漂移 |
| 2026-12-01 | 双平台冒烟 | macOS 17891 / Windows(wine) 17892 均 serverVersion=1.5.13 HTTP 200 |

## 下一步（按优先级）

0. **等用户决定 Antigravity 额度读取路径**（跟进上游改走官方 CLI，或保留现状）；决定后才能确定下一轮集成范围。未获授权前不集成、不构建、不发布。
1. **两台机器应用内更新到 `1.5.19`**：Mac 与 Windows 都在应用内点击"检查更新"——本版累积 1.5.18 的 ZCode Key 入口与本轮的对话同步 Antigravity 会话名修复（列表里能看到重命名后的对话名，跨机迁移可直接辨认）。Windows 本机 1.5.18 已由更新器升级（2026-12-10），再次检查更新即得 1.5.19。
2. **Windows 实机 GUI 验收**：应用内升级（1.5.17 → 1.5.18）与限额页 ZCode 卡片已于 2026-12-10 留证；托盘菜单、升级时的通知气泡等其余界面交互仍未系统验收。
3. dashboard/原生端按 M2c/M2d 清单切除残留云 UI（本轮 dashboard 暂取上游终态，云端点 fail-closed）。
4. M3/M4 剩余（device 过滤、pricing reload 入口已在出货线以 reloadPricing 形式存在，需对齐检查）。
5. 可选清理（需用户确认后再删）：Windows 本机安装目录里的死文件（嵌套 `EmbeddedServer\EmbeddedServer` 2312 个文件 / 131.5 MB、历史 `main-*.js`），以及仓库里的旧草稿 release `personal-v1.4.17`。两者都不被引用。
6. 既有测试失败单独处理：Node 两条（`windows-launch-activation`、`windows-server-manager-lifecycle`）与 dashboard 六条，均为 1.5.13 合并遗留。
7. 下游集成评估候选（2026-12-13 UPSTREAM 条目）：Orca/Antigravity 采集改进（`7a2b2ad4` 等）、UTC 以东 Codex 恢复会话（`e2d9310c`）、macOS 睡眠暂停刷新（`9dfa3c0c`）。

## 阻塞与依赖用户事项

- 用户决定：Antigravity 额度读取路径是否跟进上游（官方 CLI）。
- 用户操作：Mac / Windows 应用内更新到 `1.5.19`。Windows 本机已是 1.5.18：ZCode 卡片展开后有"使用 API Key"；本机自动读取 ZCode 遗留 Key 目前可用，是否改填专用 Key 由用户决定。
- 坚果云：Windows 本机的同步正常（升级后首次同步 2026-12-10 20:07 成功）；Mac 端 WebDAV 是否已配置本轮未核实（原记录为待填应用密码）。
- 未授权项不变：npm、上游写入、Actions 开关、手动覆盖安装本机应用。


