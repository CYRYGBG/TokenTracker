# STATUS — 当前阶段与事实状态

> 每次任务结束时更新。区分"设计完成 / 代码完成 / 测试通过 / 平台构建通过 / 真实网盘与双机实测通过"。

**更新时间**：2027-01-02（`rust` 分支完成全量 Rust 后端重写 + 上游关键更新集成并发布 `personal-v1.6.0`）
**当前阶段**：**`personal-v1.6.0` 已发布**（latest，分支 `rust`，源码提交 `391f4f49` / tag `personal-v1.6.0`）。全量 Rust 后端 `tokentracker-server` 已替换 Node.js 运行时并集成 `#1417`、`#1434`、`#1400/#1402/#1418/#1419/#1420`、`#1384`、`#1393`；macOS arm64 DMG 与 Windows x64 Setup 安装包均已上传公开并完成匿名校验下载。原个人版应用可直接通过应用内更新升级；未覆盖安装本机 `/Applications/TokenTrackerPersonal.app`，未改动真实 `~/.tokentracker-personal`。

## 本轮：personal-v1.6.0 — 全量 Rust 后端重写 + 上游关键更新（2027-01-02，Mac 侧，无人值守发布）

- **本轮授权**：用户要求在独立 `rust` 分支全量用 Rust 重写后端（解决 Node.js/V8 堆内存溢出问题），同时跟进值得跟进的官方更新并无人值守完成双系统新版本发布，且支持从原个人版应用端直接选择下载更新（不发布 npm、不写上游、不动 Actions、不覆盖安装本机应用）。
- **核心架构与同步集成**：
  - 新增 `rust-core/`（`tokentracker-server` v1.6.0），用 Rust + Axum + Reqwest（rustls）+ Bundled SQLite + Streaming Zstd 实现 CLI、本地 API、全部采集器与增量游标、会话索引、定价引擎、历史账本/明细持久化、WebDAV 同步、Session 同步、额度查询与代理跟随（零 Node.js 运行时依赖）。
  - 集成并落地值得跟进的上游更新：`#1417`（Codex `.jsonl.zst` 流式解压上限 8 GiB，攻克本机 266.87 MiB 大归档）、`#1434`（Dashboard `useDayKey` 午夜自动翻日 + `focus`/`visibilitychange` + 热力图刷新）、`#1400/#1402/#1418/#1419/#1420`（新版模型与分段定时定价）、`#1384`（Pi 压缩/分支/`usage` 统计）、`#1393`（菜单栏显示与 Kimi 月额度 `usages` 适配）。
  - macOS（`ServerManager.swift`）与 Windows（`EmbeddedServerLocator.cs` + `ServerManager.cs`）原生外壳改为优先启动零 Node 依赖的 `tokentracker-server(.exe)`；`build-personal-macos.py` 与 `verify-windows-package.cjs` 同步更新并在安装包内移除 Node 运行时。
- **验证记录**（`rust` 分支，`391f4f49`）：
  - `cargo test --manifest-path rust-core/Cargo.toml`：12/12 通过；`aarch64-apple-darwin` 与 `x86_64-pc-windows-gnu` Release 双目标交叉编译通过。
  - 真实个人账本隔离副本一致性 + 双跑回归：Rust 与原 JS 在 Summary / Daily / Breakdown / Heatmap / Top-10 Projects / Devices / Report 全量零误差一致（`30,942,157,304` tokens，`\$7,349.931932`，`delta = 0.000000`）；首次同步处理 `18,677` 文件（含 266.87 MiB `.zst`）、写入 `2,011` 桶与 `1,541` 项目桶（`skipped_files = 0`），第二次连续同步写入 `0` 条（无重复计数）。
  - `.NET` 测试：`194/194` 通过（含 `ServerManagerRustTests`）；`dashboard`：`lint` / `typecheck` / `validate:copy` (2641) / `validate:locale` (zh/zh-TW 100%) / `build` 全绿，vitest `184/187` 文件（`1578/1587`，其余 3 组为已移除官方账号功能的遗留套件）；`agent-docs-alignment`、`fork-official-root-guard`、`fork-native-paths`（12/12）通过。
  - 最终安装包冒烟与校验：
    - macOS arm64 DMG（`14,259,057` bytes，sha256 `8ccc6978c87f6fae483124986b08f52f46a624fcc4288dbba90697f480ea6d7a`）：只读挂载、验证 `EmbeddedServer` 仅含 `tokentracker-server` + `dashboard/dist`、隔离 HOME `:17897` 启动返回 `serverVersion: "1.6.0"`、未建 `~/.tokentracker`、子进程 `SIGTERM` 0.2s 干净退出。
    - Windows x64 Setup（`357,137,875` bytes，sha256 `9356e1ed8b3440989bcbe992e1bdb3567fcf3e0a2ff2b0f2adebb7aa4e862e32`）：`verify-windows-package` 455 文件、零 Node 产物；Inno Setup 6.7.3（CrossOver `tt-inno10`）56.425s 编译完成；Wine `tt-smoke64` 隔离冒烟 `:17898` 返回 `serverVersion: "1.6.0"` 及 HTTP 200。**Windows 实机安装升级待用户实机升级验证。**
  - 发布验证：GitHub Release `507397221`（tag `personal-v1.6.0`，`latest`）三资产大小一致，匿名 `releases/latest` + 匿名下载 `shasum -a 256 -c SHA256SUMS.txt` 逐字节校验通过，证据见 `docs/fork/evidence/release-1.6.0.json`。
- **下一步**：用户可在现有 macOS / Windows 个人版中通过“检查更新”直接升级至 `personal-v1.6.0`（Rust 核心版），并可选择合并 `rust` 分支回 `main`。
- **阻塞**：无（Windows 实机界面/托盘交互及真实坚果云与双机实时增量仍需在真机端体验验证）。

## 本轮：personal-v1.5.25 — Codex 五小时额度修复 + 三路上游批次（2026-12-29 至 12-30，Mac 侧）

- **本轮授权**：用户发来截图说面板里 Codex 的五小时额度不显示，要求修复；同时调查官方仓库近期更新并跟进值得跟进的更新；最后发布双系统新版本并更新本机电脑版本，"后续无人值守，请你依此完成任务"。沿既定发布模式：不发布 npm、不写上游、不动 Actions。截图未随消息到达本会话，改为在本机复现。
- **根因（本机实测证据链）**：面板显示的是 12-28 15:32 的磁盘缓存（stale:true、5h 窗口因 reset 过期被丢、只剩 7d 一行）。实时读取自 12-28 15:40 起一直失败：serve 进程 12-28 12:47 启动时，Clash Verge 随系统重启自启但内核 12:57 才起来（其日志为证），`bin/tracker.js` 启动时没探测到系统代理 → 进程一直**直连**；用户 17:10 把 Clash 从 TUN 切到系统代理模式后其它程序都恢复了，唯独这个常驻进程不改（lsof 显示它直连 Cloudflare/阿里云 IP，无 7897 连接）。chatgpt.com 在该网络直连被 RST（探针 64ms ECONNRESET，走代理 200）。
- **修复 1：常驻进程跟随系统代理**（`46a04ab9`）——`syncProxyDispatcher`：每轮额度读取（未命中缓存时）与每个 WebDAV 周期、本地同步端点调用前重新解析系统代理，变了就换全局 dispatcher（出现/关闭/换端口三个方向都覆盖）；只在启动时已 apply 过代理的进程里生效，manual/off/env 三种模式绝不覆盖。真回环代理测试重演全程：直连启动 → 系统出现代理后全局 fetch 改走代理 → 代理关闭恢复直连（`fork-proxy-follow` 10 项）。
- **修复 1b：单飞原子性回归**——初版把代理同步 `await` 在额度轮里，破坏了"join 判定 → 注册 in-flight"的同步序列，两个并发调用各起一轮抓取（被上游 #1200 既有用例抓到，`2≠1`）。改为严格同步调用（`a05d425b`），并补并发钉子（一次代理同步、一轮抓取）。
- **修复 2：过期窗口不再无声消失**（同 `46a04ab9`）——`limits-cache` 新增 opt-in `expired_windows`（Codex 启用）：读缓存时被 reset 门丢掉的窗口按键名上报；macOS 面板与网页仪表盘对这类窗口保留行、画空轨道 + "—"（菜单栏"无读数"的既有约定），过期百分比仍然绝不展示。离屏渲染双外观证据 `codex-expired-window-panel-1.5.25-{light,dark}.png`。
- **上游批次**（三路并行移植，对照表与取舍见 `UPSTREAM.md` 2026-12-30 检查点）：采集层 8 提交（半写记录、Antigravity 继承计费链、Codex 归档 stat 缓存扫描、FreePi 采集器）、macOS 原生 4 提交（熄屏同步、加载遮罩、评审竞态）、定价与热路径 5 提交（#1326/#1330/#1354/#1325/#1338 收窄版）+ 语言名 `b8b391be`；SEO 内容块移除 `33b55939`（种子块 + JSON-LD + vite 路由 SEO 机器 + vercel/sitemap/robots）。分身报告要点：Antigravity 核心解析函数与上游逐行一致；`codexArchiveBackfill_2026_10_fork` 键保留；#1325 记忆化通过变异验证且"手动刷新换表、冻结估值不动"有专钉用例；本机在用 11 个模型价格一个都没变（`fork-price-fixes.js` 无需新增）。
- **验证记录**（最终源码 `16677d06`）：
  - Node 全量 5659：5618 过 / **0 失败** / 41 跳过（`ci:local`，钥匙串守卫全程零触发，`env -u ANTHROPIC_*`）。dashboard vitest 1580：1571 过 / 9 既有基线（api.account-cache 7、SettingsPage 1、MenuBarSection 1）；lint/typecheck/build 全绿。校验器（copy/locale/guardrails/versions）与 `agent-docs-alignment` 全绿。`dotnet test` 193/193。Swift `swiftc -typecheck` 0 错误。
  - 真实数据回归（隔离 HOME + 链接真实源目录；不带链接时所有采集器静默跳过、回归无效——已写进 README 坑单）：第一轮 +1 个 Codex 桶 +14,991（归档尾巴，旧解析器读不到、真机升级后同样会补上）+2 个当前半小时窗口桶（本会话自身用量）；第二、三轮零变化（幂等）；钥匙串零调用。**新发现搬迁陷阱**：游标按源日志绝对路径做键，特定搬迁形态会让 Antigravity 桶首读翻倍（新旧解析器一致，非本轮引入）——已写进 README。
  - **macOS**：DMG 75,137,202 B sha256 `1cb9c4ad…`，`hdiutil verify` VALID、codesign OK、`fork-artifacts` 通过（包内 src/bin/dashboard 与工作区逐字节一致 + 打包内 CLI 冒烟：隔离 HOME、断网、官方目录哨兵未动、额度缓存写进个人根、正常退出）。隔离真机启动（只读挂载 DMG、隔离 HOME、:17897、链接真实 `~/.codex`、钥匙串守卫）：仅回环监听、官方目录哨兵 ABSENT、**Codex 额度实时读取（provider-api、5h 61% / 7d 9%）**、正常退出端口释放。本机的 `xcodebuild` 不可用（仅 CLT），编译验证走 `build-personal-macos.py` + `swiftc -typecheck`。
  - **Windows**：Setup 381,935,031 B sha256 `586044cc…`；`verify-windows-package` 391 输入一致 / 2970 文件 / sourceSha=发布提交；ISCC 6.7.3（CrossOver `tt-inno10`）80.9s。Wine `tt-smoke64`：打包内 `node.exe` 跑 11 个 fork 用例文件 92 项 = 88 过 / 0 失败 / 4 跳过（守卫日志为空 = 零钥匙串调用）；打包内服务隔离 HOME :17898 端点 200。**注意**：第一遍冒烟把这个会话的 `ANTHROPIC_BASE_URL`（bigmodel）带了进去（claude 行在隔离 HOME 里读出真实自定义后端——正是 1.5.22 那条教训），`env -u` 重启后干净。**Windows 实机仍未验收**。
  - 发布：分支与标签 `personal-v1.5.25` → `16677d06` 已推送；main 顺带并入了远端十月遗留的 5 个 CI 提交（工作流 add/add 冲突保留本地较新版本）。release 503332286 公开并设为 latest；三资产服务端 digest 与本地、`SHA256SUMS.txt` 逐项一致；匿名 HEAD 302、匿名完整下载（SUMS/DMG/Setup）逐字节一致。证据 `docs/fork/evidence/release-1.5.25.json`。
  - **本机覆盖安装（任务内授权）**：AppleScript 正常退出 → 先删旧包再从核验过的 DMG 干净替换（codesign OK）→ `env -i … open --startup` 干净环境启动；服务进程无会话变量（可疑环境变量 0）；启动后额度实时（stale=false、provider-api、5h 100% / 7d 16%——5h 窗口今天被本轮工作用满，诚实记录）；queue 立即恢复推进。
- **未验证 / 已知残留**：Windows 实机（安装、托盘、应用内更新到 1.5.25）；Wine 的"同步子进程失败可见"整链重演本轮未重复（模块未动，单元 13/13）；`dashboard/index.html` 头部的 OG/twitter 占位 meta 与 `dashboard/public/` 的官网静态残留（privacy/terms/pricing/iphone/feed/llms/indexnow 等）仍在，运行时无网络请求，下轮清理；`scripts/fork-ui-smoke.cjs` 过时（等 `/devices` 标题，应用早已重定向 `/settings?section=sync`），本轮以逐路由像素对照替代；代理跟随的 scutil 探测是同步 `spawnSync`（≤2s 上限），每轮额度读取/同步周期至多一次。

## 上一轮：personal-v1.5.24 — Antigravity 额度只显示 Gemini + 修复本地读取失效（2026-12-28，Mac 侧）

- **本轮授权**：用户发来 macOS 面板截图（Antigravity 显示 "Cl 5h 100% / Cl 7d 100%"）说：这里展示的 antigravity 额度并不是 Gemini 模型的额度而是 Claude 模型的额度（套餐附带、并不常用），不需要展示这个，需要展示 Gemini 模型的额度；"一并修复"。沿用 1.5.23 的授权模式发布双平台新版本（不发布 npm、不写上游、不动 Actions、不覆盖安装本机应用）。
- **排查（本机实测，全部只读、隔离或注入拒绝 runner）**：装着的 1.5.22 每次刷新都落在**远端** Cloud Code 摘要上——它只返回 "Claude and GPT models" 组（3p-weekly / 3p-5h，无 reset），Gemini 组只在 IDE 的本地语言服务里有。远端优先本不该发生：fork 是本地优先。逐层探针（进程扫描 ✓、lsof 端口 ✓、`hub_53313.json` ✓ → 本地 RPC 全挂）抓到直接原因：`requestLocalJson` 的真实路径引用 `http` / `https`，而 **`346714f1`（12-18 上游对齐）把 `node:http` / `node:https` 的 require 从模块头删掉了**，上游同期的重构把这两个导入也一并删走，fork 保留的本地路径还在用。每次本地 RPC 都抛 `ReferenceError: https is not defined` → "no working API port found" → 远端回退。既有用例全部注入 `requestFn`，所以测试一直全绿。上游 `c2340f51` 上同样没有这两个 require——上游已不依赖本地 RPC，构不成上游 bug；见 `UPSTREAM.md` 2026-12-28 条目。
- **修复 1：恢复导入 + 回归用例**（`dda7143e`）
  - `usage-limits.js` 重新 `require("node:http")` / `node:https`（带注释说明为什么必须保留）。
  - 新增回归：对着**真实回环 HTTP 服务**（Node `http.createServer` 扮演 IDE 的 hub 端口）跑 `probeAntigravityPortResult` / `fetchAntigravityLimits` / `getUsageLimits`，**不注入 `requestFn`**；另有一条用例拦截 `https.request` 验证 TLS 探针真的走 `node:https`。这类缺陷（导入被成块删走而调用还在）从此有守卫。
- **修复 2：Antigravity 只发布 Gemini 额度**（同一提交，REQUIREMENTS.md §15 记录确认范围）
  - 引擎内部与磁盘缓存**保持上游槽位布局**（3p-* 在 primary/secondary，gemini-* 在 tertiary/quaternary），上游代码与测试不动；在 `getUsageLimits` 汇总处经新模块 `src/lib/fork-antigravity-quota.js` 转换一次：Gemini 周/5 小时窗口进 `primary_window` / `secondary_window`，行上打 `quota_scope: "gemini"`，纯函数可安全重入。
  - 只有 Claude/GPT 的结果（IDE 关闭时的远端摘要、1.5.20–1.5.23 留下的 Claude-only 缓存）**不当作额度**：网页端显示可操作提示（"启动 IDE 后刷新"），macOS 原生面板与其它报错厂商一致地不显示该段；`presentAntigravityQuota` 对非 configured 哨兵（hidden / disabled）原样返回。
  - `antigravityFamily` 认得元素代号命名的新一代 Gemini（"Gemini Neon / Carbon / Helium / Hydrogen"、"Orchestrator (…)"）；Gemini 槽位不再在没有 Gemini 模型时借用其它家族的模型。
  - 客户端**按标记读窗口**：dashboard provider specs / desktop quota / menu-bar、pet quips、macOS `AntigravityLimits.geminiWeeklyWindow` / `.geminiFiveHourWindow`——没有标记的行按上游布局读后两槽，哪一代服务端的应答都不会把 Claude 的百分比贴到 Gemini 标签上。
  - 菜单栏指标 `antigravityClaudeWeekly` / `antigravityClaude5h` 退役（macOS enum 删除 case + dashboard 列表移除），旧保存值自动迁移到同时段的 Gemini 指标（两侧 `normalize` / `RETIRED_MENU_BAR_ITEM_IDS`）；周报重置检测改用新窗口键 `antigravity.geminiWeekly` / `.geminiFiveHour`，为退役 Claude 窗口保存的旧读数永远不会被拿去和 Gemini 百分比比较、误判成重置庆祝。
- **发布**：分支与标签 `personal-v1.5.24` → `a11f377c`（fix `dda7143e` + 版本号）。推送与发布当晚遇到代理的 GitHub TLS 断流（`SSL_ERROR_SYSCALL`，curl 经代理与直连都通、git/gh 经代理必挂），git push 与 gh 全部改**直连**完成——与 AGENTS.md §7 的"必须代理"不同，本轮如实记录；资产上传走直连，约 200 KB/s。DMG 一次上传成功并按服务端 digest 核对；Setup 上传约 32 分钟。
- **验证记录**（最终产物，源码 `a11f377c`）：
  - Node 全量 5566：5531 过 / 0 失败 / 35 跳过（`env -u ANTHROPIC_BASE_URL -u ANTHROPIC_AUTH_TOKEN` + 钥匙串阻断预载；新增 20 项 fork 用例全过）。dashboard vitest：1568 过，失败 10 = 9 条既有基线（api.account-cache 7、SettingsPage 1、MenuBarSection 1）+ 1 条满载抖动（BotAnimated，单跑 15/15）；typecheck 0、lint 0、build 通过。校验器（copy 2640、locale、guardrails、ui-hardcode、bot-frames、versions）与 `agent-docs-alignment` 全绿；`menubar.metric.antigravity_claude_*` 与 `limits.label.antigravity_claude_*` 成为未引用键（保留，见"残留"）。
  - **Swift 测试**（本机只有 CLT、无 Xcode/XCTest，新增 CLT 兼容验证法）：写 XCTest 站桩（覆盖三个文件用到的全部断言 API，负向自检 8/8）+ 生成 runner，把 app 源码（除入口文件）+ 三个改动测试文件编译成可执行跑：60/60 过（WidgetSnapshot 15、MenuBarDisplayPreferences 21、WeeklyLimitResetDetector 24），其中 Antigravity 新用例 12 项。AppKit 面板离屏渲染：真实载荷（隔离 HOME + hub 记录副本、钥匙串拒绝、远端拒绝）下 dark/light 两态都是 **Antigravity · Gm 5h / Gm 7d 两行**，没有 Claude 行；上游布局载荷渲染结果逐字节相同（`evidence/antigravity-gemini-panel-1.5.24-{light,dark}.png`）。
  - **网页仪表盘（真实 Chrome + 1.5.24 打包内服务，隔离 HOME + hub 记录副本、钥匙串空失败守卫）**：限额页 Antigravity 卡显示 "实时 · Gm 5h 17% / Gm 7d 27%"，没有 Claude 行（`evidence/antigravity-gemini-dashboard-1.5.24.png`）。排查中确认 fork 既有行为：一次钥匙串读被拒绝后 `keychain-refused.json` 让后续轮次整体跳过相关 provider（卡片全变"未连接"）——这就是截图前两次只拍到"未连接"的原因，不是本轮缺陷。
  - **macOS 打包内服务（DMG，隔离 HOME、:17897，双守卫）**：事故重演全套通过（健康 → 守卫消失 → `worker_failed` 标记 → 下一次应答 `local_sync_failed` → 恢复清除），无 "not recorded" 警告、无钥匙串调用。
  - **Windows 打包（Wine，打包内 `node.exe`）**：fork 用例 8 文件全过，新增 `fork-antigravity-quota` 20/20；打包内服务（隔离 HOME/USERPROFILE、:17898，serverVersion 1.5.24）同步失败重演通过。`verify-windows-package` 393 输入一致、2970 文件、sourceSha = 发布提交。**Windows 实机仍未验收。**
  - DMG `hdiutil verify` VALID、`codesign --verify --deep --strict` 0、包内 `src` 188 个 `.js`（新增 fork-antigravity-quota.js）与工作区逐字节一致、`fork-artifacts.cjs` version 1.5.24 mac/win 双 true。
- **构建环境**：`npm ci`（Windows EmbeddedServer）与 nuget restore 的代理路径先后失稳；nuget 对 api.nuget.org **直连可用**，publish 在去掉代理变量后一次通过。其余沿用 1.5.23 的交叉构建步骤（官方 SDK `~/dotnet-official-8/dotnet`、ISCC via CrossOver `tt-inno10`、烟测瓶 `tt-smoke64`）。
- **本机覆盖安装（2026-12-28 用户明确授权）**：正常退出 1.5.22（AppleScript quit，两进程退出、端口释放）→ 从逐字节核验过的 DMG 安装。第一遍用 `ditto` 直接覆盖 **坏了签名封条**（旧版残留的 dashboard 资源文件留在包里，codesign 报 "file added / sealed resource is missing or invalid"）——改为先删旧包再干净替换，签名验证通过。以干净环境（`open`，launchd 环境）启动：serverVersion 1.5.24、服务进程无 NODE_OPTIONS（12-27 停摆的成因在结构上排除）。采集立即恢复：queue.jsonl 12:44 → 12:47 → 12:52 → 12:58 按应用自己的 5 分钟节奏推进；WebDAV 无失败记录（最后一次导出 12:42，本地）。Antigravity 卡片在更新后显示"未报告 Gemini 额度"提示而非 Claude 条——这是正确行为：IDE 当天重启过（新 pid 43447、新端口 51428），且本机此刻对所有 Google 端点（oauth2 / cloudcode-pa）都连不通（代理与直连皆 000），IDE 自己报 HTTP 500 "failed to get load code assist response"。网络恢复后应用下一轮轮询即显示 Gemini 条。钥匙串拒绝标记只含 "Doubao Safe Storage"，与本轮无关。
- **未验证 / 已知残留**：Windows 实机（安装、托盘、应用内更新、桌面额度小组件里旧 Claude 选位的迁移到真机第一次轮询）；菜单栏/灵动岛的像素外观（离屏渲染覆盖面板本体；状态栏文字渲染代码路径未变）；退役的 `antigravity_claude_*` copy 键与 `Cl 5h/Cl 7d` 的 WidgetStrings 本地化词条仍留在 copy.csv / WidgetStrings.swift 里（未引用；删除会牵动 6 个 locale 文件与 `3a7e8fd3` 的上游历史，收益为零，保留）。
## 本轮：personal-v1.5.23 — 同步子进程整轮失败可见 + 双平台发布（2026-12-27，Mac 侧）

- **本轮授权**：用户看完上一条的排查报告后说"把同步失败不可见的问题也修掉，发个双系统新版本"。沿用既定发布模式：不发布 npm、不写上游、不动 Actions、不覆盖安装本机应用。本轮不集成上游（同日检查点见 `UPSTREAM.md`）。
- **修复 1：本机同步子进程没跑起来时可见**（`4095276a`）
  - 服务端：`/functions/tokentracker-local-sync` 仍然立即应答，但现在记下它拉起的每个同步子进程的结局（新模块 `src/lib/fork-sync-health.js`）。子进程启动失败、启动后崩溃或被信号终止 → 写 `sync.skip.json`（`reason: worker_failed`，带退出码和一行原因；原子写，在有权限位的系统上仅所有者可读）；正常跑完 → 清掉；因锁跳过 → 保留子进程自己写的标记。`status` / `diagnostics` 本来就读这个文件，所以原因在那里可查。
  - 界面只拿稳定提示码：`local_sync_failed`（整轮没跑成）、`local_sync_skipped`（残留的同步锁挡住每一轮扫描）。子进程的报错原文可能带本机路径，只留在本机标记里（沿用 `dashboard-refresh.ts` 的既有约定）。健康的应答形状不变，有提示时才多出 `sync_warnings` / `warnings`。
  - 出现与消失的时机：失败的那一轮自己的应答里还没有提示（应答先于子进程的结局）；**下一次同步触发**（macOS 应用 5 分钟一次）带出提示；恢复后的第一轮同步在同一次应答里撤下提示（最多等 2.5 秒，等子进程接管）。
  - 四处同步接入：网页仪表盘（`dashboard-refresh.ts` 过滤、`DashboardPage.jsx` 顶部提示、`copy.csv` 与六种语言文案）、macOS 原生面板（`DashboardView.swift`，与既有两条同步提示同一个位置）、macOS 后台同步请求失败写日志（`DashboardViewModel.swift`）、Windows（界面就是同一份网页仪表盘；`LocalSyncPublisher.cs` 不解析同步应答，不需要改）。
  - REQUIREMENTS.md §12 那条"失败显示可理解原因"原先不覆盖"进程根本没跑起来"，本轮补上。
- **修复 2：这份记录自己不能丢**（`af2b7d71`，发布提交；Wine 冒烟时发现）
  - 两个子进程几乎同时失败时会写同一个临时文件，后一个 `rename` 报 ENOENT、那一轮的记录丢失。此前三次全量测试的日志里各有一条 "local sync outcome was not recorded: ENOENT"，测试全绿所以没被追查；这次在 Wine 下又多了一条 EPERM，用探针逐个请求追踪才定位到临时文件名只带 pid。临时文件名改带 UUID，写失败时清掉。
  - Windows 上别的程序此刻打开着这个文件时，替换和删除都会被拒（EPERM / EACCES / EBUSY）。Wine 下的测试里，读标记的轮询就足以撞上。现在遇到这三种错误重试至多 5 次（间隔 50 ms），其余错误照旧立刻报出；数据目录已经不存在时不会把它建回来。
  - 测试：`test/fork-sync-health.test.js` 13 项（新增"同时失败""短暂被占用""一直被占用"三项）。替身子进程的行为改为在拉起时确定（原来会捡到下一个请求的行为）；Windows 上不再断言 POSIX 权限位。
- **发布**：分支与标签 `personal-v1.5.23` → `af2b7d71` 已推送（`origin/main` 未动）；release 499545463 于 2026-12-27 20:55:34（+08:00）公开并设为 latest。三个资产的服务端 SHA-256 与本地文件、`SHA256SUMS.txt` 逐项一致后才公开；匿名 HEAD 均 302，匿名下载的校验和文件与本地逐字节相同，匿名 `releases/latest` 指向 1.5.23；**两份安装包的匿名完整下载（更新器的做法）也与本地逐字节相同**。证据见 `docs/fork/evidence/release-1.5.23.json`。未发布 npm、未写上游、未动 Actions、未覆盖安装本机应用。
  - 上传：三份资产都一次成功（校验和文件 2 秒、DMG 63 秒、Setup 293 秒，约 1.3 MB/s），今晚的代理线路稳定；每份上传后先按服务端 digest 核对，三份都对上才把草稿公开。
- **发布产物**（源码 `af2b7d71`，tag `personal-v1.5.23`）：
  - macOS arm64 DMG `76,021,604` bytes，`sha256: 19e4990232c27efb80e67ed93930a2cf20b53c1d19149088df41ab2ab489dd22`，`hdiutil verify` VALID，ad-hoc 签名完整（`codesign --verify --deep --strict` 退出 0），`fork-artifacts.cjs` 通过；包内 `src` 189 个文件、`bin` 2 个、`dashboard/dist` 200 个与工作区逐字节一致，Node 22.22.2，版本 1.5.23。
  - Windows x64 Setup `381,925,383` bytes，`sha256: f1d584711912d4c75c695cdbec5aeccd34221e82840690ec9cbc218abfd0273d`；`verify-windows-package` 392 项一致、包内 2966 个文件，`sourceSha = af2b7d71`，证据 `windows-package-1.5.23.json`；Inno Setup 6.7.3（CrossOver `tt-inno10`）编译成功。**Windows 实机仍未验收。**
  - `SHA256SUMS.txt`（212 bytes）与两资产的服务端 digest 逐项一致后才设 latest。
- **验证记录**（最终产物，源码 `af2b7d71`）：
  - Node 全量 5546：**5511 过 / 0 失败 / 0 取消 / 35 跳过**，连续三次，零真实钥匙串请求（阻断预载 + 注入 runner；运行时去掉会话里的 `ANTHROPIC_BASE_URL` / `ANTHROPIC_AUTH_TOKEN`，见下面"更正"）。另在 10 核机器上压 20 个忙循环（负载约 41）跑了一次：5510 过 / **1 失败**，是上游 `qoder-cn-cli-limits` 的计时用例，单独重跑 3/3、与本轮改动无关。
  - dashboard（源码自 19:51 的验证后未改）：vitest 1571：1562 过 / 9 既有基线（`api.account-cache` 7、`SettingsPage` 1、`MenuBarSection` 1），typecheck 0、lint 0、build 通过。校验器（copy 2640、locale、ui-hardcode、guardrails、bot-frames、versions）与 `agent-docs-alignment` 8/8 全绿。`dotnet test` 193/193（C# 本轮只改了版本号）。
  - **事故重演（macOS 最终包的打包内服务，隔离 HOME、:17897）**：健康 `{ok,local_only}` → 删掉 `NODE_OPTIONS` 指向的占位文件 → 标记 `worker_failed`（`Cannot find module …`）→ 下一次请求带 `local_sync_failed` → 打包内 CLI `status` 输出 "Last sync skipped: … (worker_failed, …)" → 恢复后同一次应答撤下提示；全程没有 "not recorded" 警告、没有残留临时文件。真实浏览器（Chrome）里仪表盘顶部出现中文提示，截图 `evidence/sync-notice-1.5.23.png`。
  - **隔离真机启动**（在 `ff977a99` 的构建上做，钥匙串全阻断，已安装应用全程未动）：从只读挂载的 DMG、隔离 HOME、:17897 启动，服务仅回环监听，个人 tracker 目录就位、官方目录哨兵 ABSENT，两进程对真实数据目录零打开文件。应用自己的 5 分钟节奏完整重演了事故：20:06 健康一轮 → 20:06 删掉守卫 → 20:11:10 子进程在预加载阶段崩溃、标记写入（与事故当晚同一类报错：`NODE_OPTIONS` 指向的文件不存在）→ 20:16:11 下一轮同步再次失败、标记被重写（按上面的重演，这一轮的应答带出提示）→ 20:17 恢复守卫 → 20:21:11 标记清除；随后按 PID 正常退出，端口释放。**最终包与这次启动的构建只差三处**：`src/lib/fork-sync-health.js`（修复 2）、原生二进制（去掉 ad-hoc 签名后逐字节相同，7,008,176 bytes）、`CodeResources`。
  - **Windows（Wine，最终包的打包内 `node.exe`）**：`fork-sync-health` 13/13（另有 12 次重复，0 失败 0 警告）、`fork-official-root-guard` 2/2、`fork-native-paths` 2/2、`fork-personal-paths` 4/4、`fork-edition-hooks` 16 过/4 跳/0 败、`fork-notify-editions` 13/13、`fork-profile` 1/1。打包内服务（隔离 `HOME`/`USERPROFILE`、:17898，`serverVersion` 1.5.23）同样重演一遍：健康 → 占位文件删除 → 标记 `worker_failed`（`Cannot find module 'C:\Temp\…'`）→ 下一次应答 `local_sync_failed` → CLI `status` 输出原因 → 恢复后清除。
- **构建环境上的一个发现**：Mac 侧交叉构建 Windows 包时，PATH 上的 Homebrew `dotnet@8`（源码构建）没有 `Sdks/Microsoft.NET.Sdk.WindowsDesktop`，10-27 留下的链接指向 `/tmp`，目标已被系统清掉，publish 报 `MSB4019`。本轮的包是用一直以来的官方 SDK `~/dotnet-official-8/dotnet`（8.0.132）出的；另加了 `scripts/ensure-windowsdesktop-sdk.sh`，让 Homebrew 那份也能用（从同版本官方包取这一个目录、校验 SHA-512、放在 `~/.cache/tokentracker-build/` 再链接），步骤写进了 `README.md`。
- **一处操作失误（已还原）**：想隔离着跑 `dotnet test`，把 `HOME` 指到了临时目录，但 .NET 取的是真实用户目录，测试仍向真实的 `~/Library/Application Support/TokenTrackerPersonal/windows-host.log` 追加了 200 行（16,287 bytes，全是 20:40 的 `[update]` 测试诊断）。核对新增内容正好从原文件末尾开始后，把文件截回原来的 253,173 bytes（截断前的副本留到收尾时删除）。"测试卫生"第 6 条仍未修。
- **更正 1.5.22 条目里的一个说法**：那里把 46 条失败（usage-limits 44 + provider-status 2）归因于"机器持续高负载、上游测试被饿死"。本轮查明直接原因：跑测试的 agent 会话带着 `ANTHROPIC_BASE_URL` / `ANTHROPIC_AUTH_TOKEN`，fork 的 Claude 自定义后端判定因此返回 not_applicable。同一台机器、同一份代码上对照过这两个文件：`usage-limits` 195 项，带着变量 150 过 / 44 败 / 1 跳，`env -u` 去掉后 194 过 / 0 败 / 1 跳；`provider-status` 9 项，7 过 / 2 败 → 9 过。负载的影响另有其事，但只是上面那 1 条。以后全量一律 `env -u ANTHROPIC_BASE_URL -u ANTHROPIC_AUTH_TOKEN`；zsh 不会对未加引号的变量做分词，`env $CLEAN` 这种写法会静默失效（1.5.22 条目里"对半/三等分拆分、HEAD 树全量均 0 失败"的那几次很可能就是这样才通过的）。
- **未验证 / 已知残留**：Windows 实机（安装、托盘、应用内更新）；macOS 原生面板里这条提示的像素外观（本会话没有屏幕录制与辅助功能授权，只到"代码路径 + 契约测试 + 编译通过"）；提示要到下一次同步触发才出现（最晚约 5 分钟后）；dashboard 9 条既有基线不变。

## 同日早些时候：2026-12-27 本机统计停摆 — 排查与修复（Mac 侧，未改源码）

- **授权与范围**：用户报告"本电脑的该软件今天突然无法统计 token 耗量，你调查一下怎么回事并进行修复"。本轮改了三样东西：本机的运行状态（把已安装的 1.5.22 正常退出，再以干净环境重启一次）、三份文档（本文件、`UPSTREAM.md`、`README.md`）。仓库源码未改，未提交、未构建、未发布。数据副本与探针都放在 `/tmp` 下并在结束时删除；真实数据目录只在重启之后由应用自己写入。
- **现象**：`queue.jsonl` 最后一行停在 12-26 23:49。应用与服务进程存活，接口照常响应，额度缓存一直刷新到当天下午；12-27 00:07 之后 Claude Code 与 Antigravity 的用量一行未采。个人版在本机没有装任何工具钩子（`~/.claude/settings.json` 的 hooks 为空，`~/.codex/config.toml` 的 `notify` 是 Computer Use 客户端），采集完全靠 macOS 应用每 5 分钟调用一次本地同步接口。
- **根因（已复现）**：
  - 应用进程是 12-24 21:05 由应用内更新的自动重启拉起的，带着 1.5.22 发布时的临时止血环境变量 `NODE_OPTIONS=--require /tmp/tt-release-1522/tools/deny-doubao-keychain.cjs`（见上一轮"本机即时止血"）。更新器用 `open -n … --args --startup` 重启（`UpdateChecker.swift` 的 `relaunch`），新实例是旧实例的子进程，继承了它的全部环境；`ServerManager.swift` 再把应用环境原样交给内嵌 Node。
  - 12-27 00:07:25–27，`/tmp` 下一批 `tt-*` 目录被一次清理（执行者没有在 Claude / Codex 的会话记录里找到），这个守卫文件随之消失。
  - 服务每 5 分钟拉起的同步子进程继承该变量，在 Node 预加载阶段就崩溃：`Error: Cannot find module '/tmp/tt-release-1522/tools/deny-doubao-keychain.cjs'`（`MODULE_NOT_FOUND`，退出码 1），从未开始扫描。在副本上用应用的原命令复现，对数据零影响。
  - 失败完全不可见：`/functions/tokentracker-local-sync` 立即返回 `{ok:true, local_only:true}`，子进程失败只 `console.warn` 到被丢弃的 stderr；Swift 侧把自动同步失败当作"非致命"吞掉，也不记日志。
  - WebDAV 同一晚起也没有成功过（最后一次成功 12-26 23:30，`state.json` 记 `last_failure.code = MODULE_NOT_FOUND`，退避到第 4 档 60 分钟）。调度器在服务进程内运行、不拉子进程；在干净进程里把周期的全部非网络步骤（会话扫描、导出、费用捕获、隐私清洗）离线跑一遍无错误，所以判断为同一原因（旧进程里的守卫在钥匙串调用上抛错），不是周期自身的缺陷。
- **修复**：19:09:55 用 AppleScript 正常退出应用（1 秒内退出，子服务随之结束，端口释放，无残留锁），再以最小环境拉起（`env -i HOME USER LOGNAME SHELL PATH=/usr/bin:/bin:/usr/sbin:/sbin TMPDIR` 加 `open -a … --args --startup`，与登录项启动等价）。新服务进程的环境里没有 `NODE_OPTIONS`，PATH 是系统默认。这个变量只存在于旧进程：`launchctl getenv`、LaunchAgents、shell 配置里都没有，本机不会再因它复发。
- **验证**：
  - 重启前在数据副本上预演应用的同款命令（`cmdSync(['--auto','--background','--all-local-sources'], {home, trackerDataDir})`）：第一次 12 秒，追加 17 行（Claude 5、Antigravity 12）；第二次 1 秒，零新增。副本按下面第 1 个坑做成与真实目录等价。
  - 重启后 19:10:01 首轮同步落盘，停摆共 1142 分钟。与重启前（10415 行）逐桶比较：Antigravity 新增 8 个桶、+14,727,479 token；Claude 新增 5 个桶（排查会话当天的用量）；Codex / ZCode / DSH / WorkBuddy 没有任何桶变化；**没有任何既有桶被改大或改小，没有桶消失**。12-26 的 2 个桶（377,568 token）正是停摆那一刻漏掉的。
  - 游标存储：新一代 `core-v3.json`，Codex 文件游标 474、去重事件 50127 与停摆前一致，没有触发旧快照重导入；之后按 5 分钟节奏正常提交。
  - ZCode 与源库核对：`~/.zcode/cli/db/db.sqlite` 最后一条带用量的已完结请求在 12-19 12:20Z；当天 50 条请求的输出 79,808、缓存读 16,074,304 与账本逐项相等，输入差值恰为缓存读（16,785,856 − 16,074,304 = 711,552），符合 §5 口径。12-19 之后没有 ZCode 用量，账本没有 ZCode 行是对的。
  - 额度与价格缓存恢复刷新；`keychain-refused.json` 未变（Doubao 仍在拒绝名单里，重启后没有再借助临时守卫）；重启后 `~/.tokentracker` 零写入。
  - WebDAV：重启后沿用落盘的退避，19:22:53 的周期成功（19:23:01 完成），`last_failure` 清空、退避归零；用量桶序号 706 → 707、会话序号 192 → 193 已上传。真实网盘上的恢复由此确认。
- **验证方法上的两个坑**（已写进 `README.md` 的隔离运行一节）：
  1. 直接 `cp -R` 复制数据目录，会让旧版 `cursors.json` 换 inode。`openCursorStore` 只比较 dev / ino / size / mtimeNs，于是把它当成"旧版游标变了"，把 11-06 的旧快照重新导入成新一代（`core.json`，Codex 游标 269 / 事件 40300），同步在回退后的游标上跑。本次在副本上的表现是重写 188 个 Codex 历史桶、27 个变小、合计 −180,404,654 token；真实目录里 inode 没变，不会触发（重启后的逐桶比较证实了这一点）。要把副本做成等价：复制后把 `cursor-store-v2/manifest.json` 的 `legacyFingerprint` 改成副本里 `cursors.json` 的真实指纹。
  2. 给探针写 `NODE_OPTIONS --require` 预载守卫时包了 `child_process.execFile`，会丢掉 Node 挂在上面的 `util.promisify.custom`：`promisify(execFile)` 只返回 stdout 字符串，`readSqliteJsonRowsAsync` 解构出 `undefined` 当成空结果。59 个 Antigravity 会话库因此全部报 "Unsupported Antigravity conversation schema"，是假象；用 `sqlite3` 直接查、以及不带守卫再跑，都是 59/59 正常。
- **当时没有解决的事项**（第 1 项当天即按用户指示在 personal-v1.5.23 解决，见上一节；其余仍等用户决定）：
  1. **同步子进程失败不可见。（已解决：personal-v1.5.23）** REQUIREMENTS.md 里已确认的一条要求"超时、认证/权限、限流、网络及部分文件失败显示可理解原因"，没有覆盖"同步进程根本没跑起来"这种整轮失败。当时的建议是最小改法：服务端在子进程非零退出或无法启动时，把原因写进已有的 `sync.skip.json`（`status` / `diagnostics` 已经读这个标记，下一次真正跑起来的同步会清掉它），并让原生应用与仪表盘显示。实际做法与这条建议一致。
  2. **`~/.tokentracker`（官方目录）在 12-21 清理后又出现一套数据**，52 MB：`tracker/` 下有 `claude-backends`（433 项，12-23 10:55）、`session.queue.jsonl`（14 MB，12-25 10:50）、`fork-history`、空的 `webdav/`，没有 `queue.jsonl`。这是开发或测试期间以兼容模式（未设 `TOKENTRACKER_PERSONAL=1`）对真实源日志跑过会话扫描留下的，不是已安装应用写的：12-25 10:50:55 之后零写入，两个额度缓存文件的时间（12-24 21:01）是更新前 1.5.21 的已知泄漏。里面只有用量元数据。要不要删除请用户定。
  3. **旧版 `cursors.json`（23.7 MB，11-06）是一个长期的回退开关。** 任何让它换 inode 的操作（从备份恢复、整目录拷到新机器、同步或备份工具改写）都会让游标回退到 11-06 并重算之后的账本，后果就是上面第 1 个坑里的数字。12-21 清理时因为 `preserveLegacyClaudePrefix` 靠它保住升级前已计入的前缀而保留，这里只记录风险，没有动。
  4. 上游 51 个提交没有集成，清单见 `UPSTREAM.md` 同日检查点。

## 上一轮：personal-v1.5.22 — 数据目录隔离修复、钥匙串弹窗治理与双平台发布（2026-12-22 至 12-23，Mac 侧）

- **本轮授权**：2026-12-21 晚的清理报告确认"个人版仍会往 `~/.tokentracker` 写缓存"后，用户 2026-12-22 说"那就修掉，发个 1.5.22 吧"。随后用户三次反馈 macOS 钥匙串密码弹窗持续打扰（"你在干什么，怎么一直弹出来这个""还是在一直弹窗啊，你处理一下解决掉这个问题，影响到我工作了""继续解决……解决完这个问题再继续完成你原来的任务"），弹窗治理并入本轮。沿用既定发布模式：不发布 npm、不写上游、不动 Actions、不覆盖安装本机应用。
- **根因与修复 1：数据目录隔离**（约 25 处 CLI 字面量 + 原生端）
  - `trackerRootDirName()` / `trackerRootDir()`（`src/lib/tracker-paths.js`）成为唯一的根目录名来源：limits-cache、usage-limits（6 处）、zcode/deepseek/qoder/doubao-limits、provider-api-key-store、cursor-login、outcomes/git-outcomes、pet-packages、skill-usage/skills-manager、claude-backend、claude-categorizer 全部改为按 `TOKENTRACKER_PERSONAL` 解析；兼容模式逐字节等价（独立审阅逐 site 核对）。
  - init 写进其他工具的钩子现在携带版本（`src/lib/fork-edition.js`：`editionEnv()`；个人版 `fallbackPackageName()` 返回空，npx 回退分支随之关闭）；OpenClaw hook/session plugin、notify.cjs、omp 扩展、MLX hook 同步；`uninstall --purge` 删的是本版本根目录并在报告里点名（身份种子按版本分目录后正确保留）。
  - 原生端：macOS AgentActivity / 宠物目录、Windows 宠物设置 / 额度小组件设置 / WebView 环境改读 `~/.tokentracker-personal`、`%LOCALAPPDATA%\TokenTrackerPersonal`。**Windows 更新一次后宠物显隐/位置与小组件选择/位置会重置一次。**
- **根因与修复 2：双版本互链**（独立审阅 important，已复现：一次 hook 触发 42 次 notify/2 秒）
  - 个人版 init 把官方版 notify 命令当成"用户的原 notifier"存进 `codex_notify_original.json`，官方版反向亦然；两个生成 notify 又都只认自己版本的根目录为自己 → 互相拉起、无节流、直至重启。修复：`codex-config.js` 的 `isManagedNotifyCmd` 增加 `anyEdition`（setup 用它把另一版本的钩子视为"自己的"，不记为用户原值、可替换；status/uninstall 保持默认语义），生成的 `isSelfNotifyPath` 认两个根目录。测试 `test/fork-notify-editions.test.js` 用记录器钉住五个安装顺序 + 卸载语义："先装的版本保留用户原 notifier、后装的接管条目、互不链"。
- **根因与修复 3：钥匙串弹窗**（用户三轮反馈的直接来源）
  - 1.5.20 起额度读取会经 `/usr/bin/security` 读别的应用的钥匙串项（Doubao Safe Storage 等），macOS 每次都弹登录密码框。新模块 `src/lib/fork-keychain-refusal.js`：一次"未取到"之后自动刷新不再询问；按 home+版本记忆并持久化到 `<root>/tracker/keychain-refused.json`（0600）；显式刷新（refresh=1/同步按钮）每项只放行一次；成功读取清除。超时被杀的运行**不算拒绝**（下轮自动重试）；强制刷新撞上进行中的 fetch 时也开窗（否则刷新按钮在轮询进行中会静默无效）；Limits 页订阅驱动的重读改为非强制（此前每次进页都会自行 force 一次）。
  - **本机即时止血**（不影响发布的独立动作）：已安装的 1.5.21 两次重启——先把 Doubao 藏进原生额度偏好（用户可在设置里恢复），再用 `NODE_OPTIONS` 预载一个只拒 Doubao 项的守卫启动（`/tmp/tt-release-1522/tools/deny-doubao-keychain.cjs`，该文件在应用下次正常重启前不能删）；并在 1.5.22 的拒绝文件里预写了 `["Doubao Safe Storage"]`。守卫日志此后只有一条被拒记录，弹窗停止。应用内更新到 1.5.22 后这套临时措施不再需要。（**2026-12-27 补记：应用内更新的自动重启把这个环境变量原样继承给了新实例，守卫文件在 12-27 00:07 被清理后同步子进程全部启动失败，采集停摆 1142 分钟；见上一节。这类临时注入事后必须以干净环境显式重启应用才能撤掉。**）
- **发布**：分支与标签 `personal-v1.5.22` → `6716044d` 已推送；release 494081591 已于 2026-12-24 12:59（+08:00）公开并设为 latest。三个资产的服务端 SHA-256 与本地文件、`SHA256SUMS.txt` 逐项一致；匿名 HEAD 均 302，匿名下载的校验和文件与本地逐字节相同；匿名 `releases/latest` 指向 1.5.22。证据见 `docs/fork/evidence/release-1.5.22.json`。未发布 npm、未写上游、未动 Actions、未覆盖安装本机应用。
  - 上传波折的记录：2026-12-23 起代理线路对大文件上传持续中断（每次约 60-90 秒被重置），Setup 经后台脚本 22 轮自动重试、跨到 12-24 12:52 才挂上；期间曾考虑代切 Clash 节点，被权限拦截后未动，改为等待线路恢复。
- **发布产物**（源码 `6716044d`，tag `personal-v1.5.22`）：
  - macOS arm64 DMG `77,066,769` bytes，`sha256: 89c0031551cd749196a86fcd29f58566620472c00d2824256349bc2b76a02bd5`，`hdiutil verify` VALID，ad-hoc 签名完整，`fork-artifacts.cjs` 通过（包内 src/bin/dashboard 与工作区一致 + 包内 CLI 额度缓存写进 `.tokentracker-personal` 冒烟）。
  - Windows x64 Setup `381,886,665` bytes，`sha256: 3e94bc342c9b422b5d870f7f4831db522357d3811689b335d3dea9d448af63`（ISCC 6.7.3 under CrossOver 编译成功）；`verify-windows-package` 391 项一致、包内 2965 文件，证据 `windows-package-1.5.22.json`（sourceSha = 发布提交）。**Windows 实机仍未验收**（应用内更新由用户执行，更新后注意第 2 条的一次性设置重置）。
  - `SHA256SUMS.txt` 与两资产服务端 digest 逐项一致后才设 latest。
- **验证记录**：
  - Node 全量 5533：**5498 过 / 0 失败 / 35 跳过**，连续三次（含最终产物代码）；全程零真实钥匙串请求（阻断预载 + 注入 runner）。**环境敏感记录**：同一代码此前的三次全量在机器持续高负载时出现 46 条失败（usage-limits 44 + provider-status 2，全部是上游测试 1–2 秒 provider 预算被饿死），逐文件单独运行、对半/三等分拆分、HEAD 树全量均 0 失败——非代码回归；以后全量应在空载机器上跑。（**2026-12-27 更正**：这 46 条的直接原因是跑测试的会话带着 `ANTHROPIC_BASE_URL` / `ANTHROPIC_AUTH_TOKEN`，不是负载；对照数据见 1.5.23 条目的"更正"。）
  - Wine（打包内 node.exe，`tt-smoke64`）：fork-official-root-guard 2/2、fork-native-paths 2/2、fork-personal-paths 4/4、fork-keychain-refusal 6 过/3 跳（macOS-only 用例）/0 失败、fork-edition-hooks 16 过/4 跳（npx 占位是 shebang 脚本）/0 失败、fork-notify-editions 13/13、fork-profile 1/1。
  - `dotnet test` 193/193；校验器（copy/locale/ui-hardcode/guardrails/bot-frames/versions）与 `agent-docs-alignment` 8/8 全绿；dashboard vitest 1569：1560 过 / 9 既有基线（见"下一步"第 7 条），typecheck / lint / build 通过。
  - **隔离真机启动**（最终 DMG 只读挂载、隔离 HOME、:17897、钥匙串全阻断，已安装应用全程未动）：服务仅回环监听；个人 tracker 目录就位、官方目录哨兵 ABSENT；两进程对真实数据目录零打开文件；额度接口正常、Doubao 行 `configured:false`（阻断被拒、无弹窗）；App 正常退出。
  - 发布前 `git fetch upstream`（`139bde7e`，19 个新提交，见 `UPSTREAM.md` 2026-12-22 检查点）：本轮不集成，`10c02c72`（#1326 定价）记入下轮。
- **未验证 / 已知残留**：Windows 实机；双版本互链只在测试与代码推演层验证（本机只有 Codex 一条 SkyComputerUseClient 原值、未装官方版）；Node 全量对机器负载的敏感是上游测试的固有属性；dashboard 9 条既有基线不变；测试卫生第 6 条（dotnet 日志进真实目录）未动。

## 上一轮：personal-v1.5.21 — 会话明细冻结修复、上游批次、定价纠正与双平台发布（2026-12-21，Mac 侧）

- **本轮授权**：2026-12-21 用户在只读评估之后说"按你推荐的来吧，然后发布双系统新版本，有什么问题就请你顺手处理好就行，我只是要最终的双平台新版本而已"。即：实施评估里建议的修复与上游批次，发布 macOS arm64 / Windows x64 个人版，过程中的问题自行处理。沿用既定发布模式：不发布 npm、不写上游、不动 Actions、不覆盖安装本机应用。
- **版本与基线**：出货线 `2433e50b`（1.5.20 草稿）之上出 **1.5.21**，发布源码 `451d2c8c`（标签 `personal-v1.5.21`），之后只有文档与证据提交。1.5.20 的草稿 release（487355217）与标签没有动。
- **修复 1：会话明细长期存储被冻结**（`bf2b1b16`、`451d2c8c`、`7e964c2f`）
  - 守卫收窄：扫描不完整时只拦"用量变少"和"用量相同但结束更早"两种读数，其余照常落盘；一个永久读不了的文件不再冻结所有会话。
  - journal：超长事务改成和普通事务同一条路径——先记 journal，再重写 base、清空 journal。原来"先重写 base 再清 journal"的两步之间若进程被杀，旧 journal 会把它最后写过的行改回旧值；现在在任一处被杀，留下的都是完整的旧状态或完整的新状态（测试在两处分别模拟被杀）。
  - 真实数据副本（隔离 HOME，不含任何凭证）：欠旧的 339 个会话全部追上用量；剩 3 个用量相同、只是结束时间差几毫秒到几分钟，保留原记录。31 个"长期记录大于当前扫描值"的会话保持原值。第二次构建 0.6 秒、无变化。macOS 发布包自己的服务进程在真机启动时得到同样结果。
  - 一次走弯的记录：发布前的独立审阅指出"用量相同但结束更早的残缺读数会通过守卫，并按当前价格重冻费用"。第一版修法是"任何一项用量都不许少、结束时间不许更早"，在真实数据副本上把 17 个会话卡在了 0 token——它们的长期记录是在还没有用量时写入的，结束时间反而晚于真实结束。于是定成现在这样：结束时间只在用量相同时才作数，用量更多的读数总是落盘。守卫的每一版都应在真实数据副本上量过再定。
- **修复 2：定向重估**（`6d3dd83e`，新模块 `src/lib/fork-price-fixes.js`）：账本和会话费用都是首次观测即冻结，所以只合入官方价格不会修正历史。对两类记录各重估一次：首次估算时模型没有价格、现在有了（Gemini Helium、hydrogen-tiered）；落在纠正清单里的模型（GLM-5.4、GLM-5.3-FlashX 此前套的是 GLM-5 / GLM-5.3-Flash 的价）。真实账本副本：226 条改估，合计 +$138.04，没有记录丢失，第二遍无变化。其余冻结估值不动。
- **上游批次**（逐个按内容套用，保留原作者；对照表见 `UPSTREAM.md` 同日集成检查点）：#1302、#1315、#1318、#1319、#1320、#1323、#1324，以及 `cf76a3ca` 里 #1128 / #1242 的后端部分。#1305（菜单栏图标）没带。发布前再 fetch，上游到 `c43500fe`（v1.5.64），新增提交都属官方云与发布，本 fork 无需跟进。
- **为真机验证加的开关**（`eda4220e`）：macOS 应用接受显式的 `TOKENTRACKER_PERSONAL_PORT`，不设时行为不变。做法写进了 `README.md`"在已安装应用旁边隔离运行一份构建"。
- **验证（最终产物，源码 `451d2c8c`）**：
  - Node 全量 5483：5448 过 / 0 失败 / 0 取消 / 35 跳过（17 项官方云比对 + 平台限定）。dashboard 全量是在 `7794256b` 上做的：vitest 1569（1560 过 / 9 既有基线：`api.account-cache` 7、`SettingsPage` 1、`MenuBarSection` 1），typecheck、lint、build 通过；之后 dashboard 源码没有改动，产物沿用。`dotnet test` 193/193，之后 C# 没有改动。
  - **macOS arm64 DMG**：`75,302,050` bytes，`sha256: 40d10c4df8e550c21e043e1b77e6800ad63daecda666ee69532c4678f5e3f6b0`。`hdiutil verify` VALID，ad-hoc 签名完整，`fork-artifacts.cjs` 通过（包内 `src` 186 个文件、`bin`、`dashboard/dist` 与工作区一致，原生源码哈希一致，包内 CLI 隔离冒烟）。
  - **macOS 原生应用真机启动**（1.5.13–1.5.20 都只做过包内服务冒烟）：从只读挂载的 DMG、隔离 HOME、端口 17897 启动，已安装的 1.5.19 全程运行。应用与自己的服务起来，服务只监听回环；仪表盘窗口在屏上（1201×923）；WebView 从自己的服务取了 `main-ChV7xkAL.js`、样式、仪表盘分块和厂商图标；两个进程对真实数据目录零引用；正常退出，子服务随之结束、端口释放；更新检查按路径保护跳过（共享偏好里自动更新是开着的）；登录项没变（共享偏好里已有自动启用标记，副本不会去注册）；无崩溃报告。这个办法的边界：`HOME` 只隔离数据目录，偏好经 `cfprefsd` 与已安装应用共用，副本最多刷新过"额度最近一次成功结果"这个缓存键。**未验证**：像素级外观（本会话没有屏幕录制与辅助功能授权）。
  - **Windows x64 Setup**：`381,881,659` bytes，`sha256: 9838eff4c4ba134257de7e1bc93d95c31c20c9cb60e3918f366fa10b45baf2e7`。本机交叉构建：`dotnet publish` → 载荷与 macOS 包相同的生产依赖 → `verify-windows-package` 389 个输入一致、包内 2963 个文件 → CrossOver `tt-inno10` 的 ISCC 6.7.3 编译成功。Wine `tt-smoke64`：打包内服务在隔离 profile 下启动（首页 200、主程序包同名、鉴权端点 401）；打包内 `node.exe` 跑 session-sync 17 项与本次改动相关的 27 项，共 44 项——整组首跑 43/44（见"下一步"第 5 条），其后单独 3 次、整组 2 次、加负载 4 次、冷启动 3 次都是 44/44。Windows 实机仍未验收。
  - 交叉构建的一个细节：npm 在 Mac 上为依赖包入口建的是符号链接（`node_modules/.bin` 下 4 个，应用运行时不用），Windows 载荷里去掉了 `.bin`。
- **发布**：分支与标签 `personal-v1.5.21` → `451d2c8c` 已推送；release 490923867 已于 2026-12-21 16:58（+08:00）公开并设为 latest。三个资产的服务端 SHA-256 与本地文件、`SHA256SUMS.txt` 逐项一致；匿名 HEAD 均 302，匿名下载的校验和文件与本地逐字节相同；匿名 `releases/latest` 指向 1.5.21（两端应用内更新器用的就是这个接口）。证据见 `docs/fork/evidence/release-1.5.21.json`。未发布 npm、未写上游、未动 Actions、未覆盖安装本机应用。

### 补充：本机清理（2026-12-21 晚，Mac 侧）

- **授权**：发布报告列出两项待清理内容后，用户回复"那你直接清理掉吧"。范围以报告里列出的为准：本机残留的官方 TokenTracker（三个工具的 hook、`~/.tokentracker`、官方小组件进程、旧登录项），以及磁盘上的废弃文件（10 月的旧版备份、1.5.20 草稿产物、本轮被取代的 1.5.21 产物、测试残留的 plist、数据目录里的临时文件）。本轮没有改仓库源码。
- **已清理**
  - 三个工具的配置：`~/.claude/settings.json` 去掉 `hooks.Stop` 与 `hooks.SessionEnd`（各自只有官方 notify 一条）；`~/.gemini/settings.json` 去掉 `hooks.SessionEnd`；`~/.codex/config.toml` 的 `notify` 恢复为 `[SkyComputerUseClient, "turn-ended"]`，正是 TokenTracker 当初自己记录的安装前原值（`codex_notify_original.json`）。逐文件与备份比对，只有这两个键不同；JSON / TOML 均可解析；Computer Use 客户端的 `--previous-notify` 经其帮助输出确认是可选项。
  - `~/.tokentracker`（104 MB）。删除前发现其中的用量记录从 2026-03-12 开始，而个人版的数据从 2026-06-26 开始，所以先把 `queue.jsonl`、`project.queue.jsonl`、`session.queue.jsonl(.meta.json)`、`fork-history/` 压缩留档（3.9 MB，不含任何凭证文件），连同三份配置的原件放进 `~/Library/Application Support/TokenTrackerPersonal-cleanup-backup-20261221.noindex/`（附 README）。确认各工具正常后整个文件夹可以删除。
  - 官方小组件进程（PID 37076，自 10 月 12 日运行，应用本体早已删除）：SIGTERM 后 1 秒退出，没有被重新拉起。它的脚本目录与快照目录（`~/Library/Application Scripts/com.tokentracker.bar.widget`、`~/Library/Application Support/TokenTrackerBar`）一并删除。
  - 登录项：官方的 `TokenTracker`（`com.tokentracker.bar`，指向已删除的应用）已移除；同类的测试遗留 `Acceptance`（指向早已不存在的 `dist/personal-build.noindex/Acceptance.app`）也移除了。个人版的 `TokenTrackerPersonal` 登录项保持启用。
  - 旧备份：`TokenTrackerPersonal/Backups`（623 MB，2026-10-28 的 1.4.12 / 1.4.13 / 1.4.17 安装备份）与 `TokenTrackerPersonal-install-backup-1.4.20.noindex`（142 MB）。
  - 仓库 `dist/` 下的 `reviewed-1.5.20-draft.noindex`（447 MB）与 `reviewed-1.5.21-superseded.noindex`（436 MB）。
  - `~/Library/Preferences` 里 170 个 `tokentracker.test.*.plist`（都是空字典），以及个人数据目录里中断写入留下的 `session.queue.jsonl.69899.….tmp`。
  - 合计释放约 1.7 GB。
- **没有删，以及原因**
  - `~/.tokentracker-personal/tracker/cursors.json`（23.7 MB）：评估条目第 5 条把它列为"遗留"，**不对**。`claude-backend.js` 的 `preserveLegacyClaudePrefix` 靠它保住升级前已计入的前缀，`cursor-store.js` 会在内容变化时重新导入，`status` / `sync` / `diagnostics` 也读它；删掉可能影响 Claude 用量的计数。
  - `~/Library/Preferences/group.com.tokentracker.bar.plist`：名字是官方的，但个人版的界面语言就存在这里（`NativeLocalization.swift`）。
  - 个人数据目录里的 `windows-host.log`、那台失联的导入设备的条目：不在本次范围内。
- **清理时才发现的问题：个人版仍会往 `~/.tokentracker` 写缓存。** 删除后一分钟，`~/.tokentracker/tracker/` 下又出现了 `usage-limits-cache.json` 和 `codex-usage-limits-cache.json`，是已安装的个人版刷新额度时写的。原因是一批模块把根目录写死成 `~/.tokentracker`，没有像 `tracker-paths.js`、`machine-id.js`、`pricing/index.js` 那样按 `TOKENTRACKER_PERSONAL` 区分：`limits-cache.js:41`（各厂商额度缓存的回退目录）、`usage-limits.js:947 / 1022 / 2864 / 4026 / 5392`、`zcode-limits.js:1235`、`qoder-limits.js:444 / 5261`、`doubao-limits.js:244`、`deepseek-limits.js:119`、`claude-categorizer.js:574`（`~/.tokentracker/cache/claude-categorizer`）、`claude-backend.js:312`、`cursor-login.js:9`、`provider-api-key-store.js:47`。这是 fork 早期就有的隔离缺口，ACCEPTANCE 里"个人身份/数据隔离：验证通过"没有覆盖到它。后果只是会在官方路径下重建几个 KB 级的缓存，不影响统计。本轮把重建的文件又删了一次，**在代码修好并发布之前它还会回来**。修法很小：加一个按环境变量返回根目录名的辅助函数，替换这些字面量，再补一个在 `TOKENTRACKER_PERSONAL=1` 下逐个断言路径的测试。本轮没有动手，等用户决定是否单独出 1.5.22。
- **其他需要知道的**
  - 官方小组件的沙盒容器 `~/Library/Containers/com.tokentracker.bar.widget` 里的数据已删，只剩一个 32 KB 的空壳（容器元数据受系统保护，终端无权删除），需要在 Finder 里手动删除。
  - 已经开着的 Claude Code 会话在重启前，每轮结束时可能提示一次找不到旧 hook 脚本（启动时已读入旧配置）；重开会话后消失。
  - 测试会泄漏偏好文件：`test/codex-reset-bank-native.test.js` 与 pet-reset 用例各留下一个空的 `tokentracker.test.*` 偏好域，当天跑测试就新增了两个。删掉的 170 个下次跑全量测试还会再出现，直到用例补上清理。
  - 被删除的官方目录里有 2026-12-01 的 `fork-history/` 与 `session.queue.jsonl`，说明当时有开发实例在兼容模式下用过旧目录。

## 上一轮：官方更新评估 + 本机体检（2026-12-21 上午，Mac 侧，只读评估、未改源码）

> 以下为评估当时的记录。第 1 条（会话明细冻结）与第 3 条（1.5.20 草稿悬空）已在 personal-v1.5.21 处理，见上一节；第 2、5 条的清理仍待用户确认。

- **本轮范围**：用户要求查看官方近期更新、判断哪些值得跟进，并检查本机应用近期运行情况、判断有没有需要修复的问题。本轮只做评估：仓库源码未改（HEAD `2433e50b`），未提交、未构建、未发布，没有动已安装的应用与真实数据目录。探针与候选补丁都在 `/tmp` 的导出树和数据副本上运行，结束后已删除；本文件与 `UPSTREAM.md` 的更新是本轮对仓库的唯一改动。
- **官方更新结论**（逐项证据见 `UPSTREAM.md` 同日条目）：`git fetch upstream` 到 `c4dab886`（官方 v1.5.62 之后），相对出货线已对齐的 `c9e59b63` 新增 25 个提交。
  - 建议纳入：GLM-5.4 / GLM-5.3-FlashX / Gemini Helium / step-5 / MiMo V2.6 官方定价（`e993d1a6`、`a4f93d30`、`03919eec`、`5ad11b29`、`20dec409`）；#1315 会话扫描复用（`5425dd0b`）；#1302 Codex 配置注释容错（`f31e9edf`）；`cf76a3ca` 里的 #1128 / #1242；#1305 菜单栏图标需手工移植。
  - 不纳入：#1304（fork 已有有界解码）、Wrapped 官方云五个提交、GitHub 星标两个提交、官方账号修复、发布与 CI 提交。FreePi 采集器（`4266a2ef`）下轮带上。
  - 官方价格已对照 docs.z.ai 与 Google 定价页核对，与上游取值一致。
- **补记 personal-v1.5.20（2026-12-18，另一会话，当时未留文档）**：
  - 源码：出货线 `346714f1` 以内容对齐方式带入上游 `2febc51c..c9e59b63` 的统计层（536 个文件，+109,837 / −9,261），随后四个提交修复合并造成的损坏：`9b2be8aa`（Windows 托盘）、`da48575f`（macOS 工作流先装根依赖）、`7abcea9c`（UpdateChecker 尾部与缺失的 `#endif`）、`2433e50b`（启动条件、菜单栏图标路径、动画开关）。版本三处一致为 1.5.20。`c9e59b63` 不是 HEAD 的祖先。
  - 远端：分支与轻量标签 `personal-v1.5.20` → `2433e50b` 已推送；release 487355217 **仍是草稿**（2026-12-18T03:22:15Z 创建，未发布），latest 仍是 1.5.19。草稿资产：`SHA256SUMS.txt`（212 B）、macOS DMG 81,812,522 B（`1a2a2da5…68d8b`）、Windows Setup 386,448,629 B（`3d1c797e…082a`）。个人 macOS 工作流前三次失败（run 50213633646 / 50214309923 / 50215052267），第四次 run 50216653948（`2433e50b`）成功。
  - 本轮核实的代码层状态（HEAD，临时导出树）：Node 全量 5424：5400 过 / 7 失败 / 17 跳过 / 0 取消——7 项是临时导出树固有失败，逐个文件在真实检出里单独运行都通过；dashboard typecheck、lint 通过，vitest 1569：1560 过 / 9 失败（`api.account-cache` 7、`SettingsPage` 1、`MenuBarSection` 1，均为既有基线）；guardrails、versions（v1.5.20）、copy 2638、locale、ui-hardcode、bot-frames 通过；§2 移除项在位（dashboard 6 个页面，`dashboard/src` 不引用 InsForge SDK / Sentry / PostHog）。
  - 草稿 DMG：SHA-256 与 `SHA256SUMS.txt` 一致，`hdiutil verify` VALID，ad-hoc 签名完整，包内 `src` / `bin` / `package.json` 与 HEAD 零差异，包内 Node 22.22.2；隔离 HOME `:17897` 冒烟约 1 秒就绪，首页 / revision / summary / sessions / usage-limits / machine-id 均 200，WebDAV 状态端点要求鉴权（401，符合预期）。应用本体比已安装的 1.5.19 大 12 MB，`node_modules` 多 9 MB，全部来自 Sentry 系列依赖增长（32.20 → 41.24 MB），而 fork 不接 Sentry。
  - **未验证**：没有找到 macOS 原生应用在真机启动过的记录——工作流前三次失败（"合并损坏"）、第四次只做了编译与产物断言，四个修复提交没有实机证据，本轮也只对包内服务做了冒烟；草稿里的 Windows 安装包本轮没有下载和验证；1.5.20 新增的 Antigravity 会话分析没有做验收。
- **本机体检（已安装的 1.5.19，只读）**：
  - 正常：应用进程自 2026-12-13 13:05 连续运行近 8 天，无崩溃报告（11 月以来 DiagnosticReports 里没有 TokenTracker 条目），CPU 累计应用 15 分钟 / 服务进程 60 分钟；服务只监听 `127.0.0.1:17680`，首页约 10 ms、汇总约 93 ms。WebDAV 已配置且正常：30 分钟间隔，最近一次成功 2026-12-21 11:48（用时约 19 秒），无失败、无退避、非部分成功；12 月上传 50.5 MB / 下载 137.6 MB；另一台 Windows 设备最近在 2026-12-21 09:54 同步。采集新鲜：Codex / Claude / Antigravity 到当天上午的桶；ZCode 数据库里 30 天已完结请求与本地 API 逐项相等（8886 条 → 非缓存输入 54,239,144 / 输出 9,106,289 / 缓存读 2,673,349,760）。近 30 天本机 51.8 亿 token / $1178（全部设备 90.0 亿 / $1797，按订阅 API 等价估算）。
  - 额度：Codex Plus、Antigravity Pro（4 窗口）、ZCode Pro（已存 Key）读取正常；Claude 走自定义后端（`https://open.bigmodel.cn`），额度不适用、费用未知；Cursor 报 "session expired"（本机未装 Cursor.app）；WorkBuddy 未启动。
- **发现的问题（按优先级）**：
  1. **P1 会话明细长期存储被冻结（fork 自有缺陷，1.5.19 与 1.5.20 都有）**。`fork-history/sessions.json` 与 sidecar 重合的 700 个会话里有 363 个停在第一次见到时的数值（Claude 7 / Codex 79 / ZCode 277），这 363 个的 Token 合计长期存储 44.3 亿、sidecar 84.9 亿；例如 `sess_1768da7d…` 长期存储 14 次调用 / 765,802 token，sidecar 是 918 次 / 4.75 亿。长期存储经 WebDAV 会话同步传给另一台机器。仪表盘总量不受影响（来自 `queue.jsonl`）。
     - **根因（三层）**：
       ① 本机有两个超大的 Codex 归档（`~/.codex/sessions/2026/10/15/rollout-2026-10-15T20-04-16-….jsonl.zst` 327,943,657 B、`~/.codex/archived_sessions/rollout-2026-09-12T17-26-00-….jsonl.zst` 122,464,713 B），解压后超过 256 MiB 的读取上限，会话扫描每次都跳过它们（sidecar 元数据 `skipped_files: 2`，`source_health.codex.failed_units: 2`）；
       ② `src/lib/fork-view.js` 的 `collectSessions` 只要扫描有任何跳过文件，就不更新任何已有记录——本意是防止不完整读取把长期记录改小，结果是这两个文件冻结了全部 363 条（journal 里 156 个会话哈希各只写入过一次）；
       ③ `src/lib/fork-journal.js` 的 `writeUnlocked` 在单笔事务超过压缩预算时直接重写 base，却没有清空旧 journal，而 `load()` 会把 journal 全部重放到新 base 上，旧值覆盖新值。平时不触发（base 自 2026-10-31 没有重写过），但修复 ② 之后第一次重建会一次改写两百多条，正好落进这条路径。
     - **候选修复（只在隔离数据副本上验证，未写入仓库）**：A. 守卫收窄为"扫描不完整时只阻止向下修正"——新总量小于长期记录才跳过；B. 直接重写 base 时同时清空 journal。结果：只上 A，363 → 158（其余被 ③ 挡回）；A + B，**363 → 30**（Claude 4 / Codex 10 / ZCode 16，都是"长期记录偏大、向下修正被阻止"），base 重写为 16.08 MB，journal 清空，耗时 30–35 秒。两处改动的全文（未应用、未提交）：

       ```diff
       --- a/src/lib/fork-view.js
       +++ b/src/lib/fork-view.js
       @@ -315,14 +315,19 @@
            durable.withTransaction([file, snapshot], async () => {
              const prior = await durable.read(file, {});
              const before = JSON.stringify(prior);
       +      const scanIncomplete = Boolean(observed.skippedFiles || observed.incompleteDirs?.length);
              for (const [key, rows] of groups) {
       -        // Incomplete reads cannot revise a durable record downward.
       +        const row = rows[0];
       +        const oldRow = prior[key]?.[0];
       +        // Incomplete reads cannot revise a durable record downward. A skipped or
       +        // partially read file only affects its own session, so rows that did scan
       +        // may still grow (or be re-priced) while unrelated files stay unreadable.
                if (
       -          (observed.skippedFiles || observed.incompleteDirs?.length) &&
       -          prior[key]
       +          scanIncomplete &&
       +          oldRow &&
       +          (Number(row.total_tokens) || 0) < (Number(oldRow.total_tokens) || 0)
                )
                  continue;
       -        const row = rows[0];
                // Ignore pricing-only changes when deciding whether usage was revised.
                const signature = JSON.stringify({
                  tokens: row.tokens,
       --- a/src/lib/fork-journal.js
       +++ b/src/lib/fork-journal.js
       @@ -176,7 +176,12 @@
          // A transaction at least as large as the compaction budget would append and
          // then rewrite the base anyway; write the base once instead.
          if (lineBytes >= compactionBudget(Number(base.size))) {
       -    await atomicWrite(file, data); invalidate(file); return;
       +    // The new base already contains every earlier journal transaction. The old
       +    // journal must go with it: replaying it over the new base would revert each
       +    // key it touches to its older journal value.
       +    await atomicWrite(file, data);
       +    await atomicWrite(file + '.journal', '', true);
       +    invalidate(file); return;
          }
          // Open without O_APPEND: on Windows an append-mode handle lacks the access
          // rights for SetEndOfFile, so truncating a torn tail would always fail with
       ```
     - **"剩余 30 个"的更正（发布轮复核）**：评估时以为这些记录需要一次完整扫描来"向下修正"，这个判断不对。这类记录是长期存储大于当前扫描值（按当时数据 24 个：Claude 2 / Codex 6 / ZCode 16；长期存储合计 30.1 亿 token，sidecar 4.3 亿），在扫描不完整期间保持不改小正是守卫该起的作用——其中 2 个 Claude 会话的 sidecar 缓存行本身就是严重欠读的旧值（6.6 万 / 754 万 token，而用 HEAD 扫描器直读同一个文件得到 13.3 亿 / 2.4 亿；文件一有改动重扫后缓存行才恢复），若允许向下修正会把保留的历史改没。ZCode 的 16 个各只差一次调用（合计 42 万 token）。所以不给"超限归档"设豁免；让扫描真正完整的办法（流式解析超限归档）留作后续。
     - **未做**：只验证了一次重建；"连续两次采集不重复 / 源日志删除后历史保留"回归、Windows 机器是否同样受影响、会话同步到另一台机器后如何收敛，都没有验证。
     - **界面看不到这个不完整**：本地 API 的 `sessions` 响应里 `skipped_files` 恒为 0、`partial` 恒为 false——`fork-view.js` 的 `sessions()` 返回的是长期存储快照，不带扫描元数据，而 sidecar 元数据是 `skipped_files: 2`。
  2. **P1 官方 TokenTracker 残留仍在运行（清理需用户授权）**。三个工具的 hook 仍指向旧官方运行时 `~/.tokentracker/bin/notify.cjs`（2026-10-05，运行时 `tokentracker-cli` 1.1.11）：`~/.claude/settings.json`（Stop、SessionEnd）、`~/.gemini/settings.json`（SessionEnd）、`~/.codex/config.toml` 的 notify 链（挂在 Computer Use 客户端的 `--previous-notify` 里）。个人版不依赖 hook（服务进程定时跑后台 sync），这些 hook 只是让旧运行时在每轮结束后继续解析并写它自己的 `queue.jsonl`（2026-12-21 10:25 仍在写）；旧运行时每天一次的匿名心跳也还在发（内容是机器标识哈希、应用版本、平台，不含用量），2026-12-21 09:50 成功发往官方 InsForge 主机。`cloud-device-token.json` 仍在磁盘，但运行时解析不到 deviceToken，上传状态文件自 2026-10-24 没有变化——没有发现用量上传。另有一个官方小组件僵尸进程（PID 37076，2026-10-12 起，应用本体已删除）与 `~/.tokentracker` 102 MB。AGENTS.md §2 要求成品运行路径真正去掉，本机还差这一步。
  3. **P2 1.5.20 草稿悬空**：未发布、原生应用没有真机验证、当时没有留文档。建议先在真机验证 macOS 应用，再决定发布还是并入下一批。
  4. **P3 回环 IPv6 连接被拒的日志噪音**：应用用 `localhost:17680`，服务只绑 `127.0.0.1`，系统日志两天里约 770 条 `::1:17680` 连接被拒（每小时 9–34 条），随即回退 IPv4，功能正常。改 origin 会换掉 WebView 的 localStorage 来源，不建议为此改动。
  5. **可清理项（需用户确认）**：`~/Library/Application Support/TokenTrackerPersonal/Backups` 623 MB（10 月的 1.4.12 / 1.4.13 / 1.4.17 备份）、同级 `TokenTrackerPersonal-install-backup-1.4.20.noindex` 142 MB、`~/Library/Preferences` 里 168 个 `tokentracker.test.*` plist、个人数据目录里的遗留 `cursors.json`（23.7 MB，2026-11-06）与半个 MB 的 `session.queue.jsonl.69899.…tmp`（2026-10-27）、`windows-host.log`（2026-12-18 跑 Windows 测试时经 Wine 写进了真实目录）、一台已失联的导入设备（Windows，最近同步 2026-11-02）。**2026-12-21 晚更正**：`cursors.json` 不是遗留文件，当前代码仍在读它，不应删除；plist 在清理时是 170 个，测试每跑一次还会新增。其余各项已按用户授权清理，见上面的"本机清理"条目。
  6. **测试环境陷阱**：在 Claude Code 的 shell 里跑 `npm test` 会继承 `ANTHROPIC_BASE_URL`，使 44 项 `usage-limits` 用例误报失败，要先取消该变量；机器标识在隔离 HOME 下退化为硬件指纹，与真实应用相同——测试实例绝不能指向真实 WebDAV。
  7. 会话同步日志里 2026-11-21 有两次上传失败（`webdav payload publish failed with 409`），之后的上传正常，没有复现。

## 上一轮：personal-v1.5.19 — 对话同步列表显示 Antigravity IDE 会话名（2026-12-13，Mac 侧）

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
| 2026-12-27 | `1.5.23` 同步子进程整轮失败可见：发布源码 `af2b7d71` 全量 Node（三次 + 一次满载）；Wine 打包内 node.exe 七个 fork 用例文件；dotnet；全部校验；dashboard（19:51 之后源码未改）；双平台重建、事故重演与真机隔离启动 | Node 5546：5511 过 / 0 失败 / 35 跳过 ×3；满载（负载 41）5510 过 / 1 失败（上游 Qoder 计时用例，单跑 3/3）；零真实钥匙串请求；Wine：sync-health 13/13、guard 2/2、native-paths 2/2、personal-paths 4/4、edition-hooks 16 过/4 跳/0 败、notify-editions 13/13、profile 1/1；`dotnet test` 193/193；校验器 + agent-docs-alignment 8/8；dashboard vitest 1562 过 / 9 既有基线 + typecheck/lint/build；DMG 76,021,604 B sha256 19e49902…、hdiutil VALID、codesign OK、fork-artifacts 通过；隔离真机启动在 `ff977a99` 构建上（与最终包只差 `fork-sync-health.js`，原生二进制去签名后相同）：应用自己的 5 分钟节奏走完"健康 → 崩溃 → 提示 → 恢复"；Windows Setup 381,925,383 B sha256 f1d58471…、verify 392/2966、ISCC 6.7.3 |
| 2026-12-23 | `1.5.22` 数据目录隔离 + 钥匙串弹窗治理：发布源码 `6716044d` 全量 Node（三次）；Wine 打包内 node.exe 七个 fork 用例文件；dotnet；全部校验；双平台重建与验证；DMG 隔离真机启动 | Node 5533：5498 过 / 0 失败 / 35 跳过 ×3（此前 3 次在高负载机器上出现 46 条预算饿死，单文件与拆分全过，见本轮条目）；零真实钥匙串请求；Wine：guard 2/2、native 2/2、personal-paths 4/4、keychain-refusal 6 过/3 跳/0 败、edition-hooks 16 过/4 跳/0 败、notify-editions 13/13、profile 1/1；`dotnet test` 193/193；校验器 + agent-docs-alignment 8/8；dashboard vitest 1560 过 / 9 既有基线 + typecheck/lint/build；DMG 77,066,769 B sha256 89c00315…、hdiutil VALID、codesign OK、fork-artifacts 通过（含包内个人根额度冒烟）；隔离真机启动：回环监听、官方目录哨兵 ABSENT、真实数据目录零打开文件、Doubao 行 configured:false 无弹窗、正常退出；Windows Setup 381,886,665 B sha256 3e94bc34…、verify 391/2965 |
| 2026-12-21 | `1.5.21` 会话明细冻结修复 + 上游批次 + 定价纠正：发布源码 `451d2c8c` 全量 Node；dashboard 全量（在 `7794256b` 上，之后 dashboard 未改）；双平台重建、冒烟与真机隔离启动 | Node 5483：5448 过 / 0 失败 / 0 取消 / 35 跳过；dashboard vitest 1569：1560 过 / 9 既有基线，typecheck / lint / build 通过；`dotnet test` 193/193；macOS DMG `hdiutil verify` VALID、真机隔离启动通过、包内载荷与工作区一致；Windows `verify-windows-package` 389 项一致，打包内 `node.exe` 在 Wine 下 44 项（首跑 43，其后 12 次 44/44），打包内服务隔离冒烟通过；真实数据副本：会话欠旧 339 → 3，账本 226 条改估、第二遍无变化 |
| 2026-12-21 | 只读评估（未改源码）：HEAD `2433e50b`（1.5.20 草稿）临时导出树上的 Node 全量、dashboard 全量与校验器；上游区间新用例 229 项；候选补丁套用后的临时副本；草稿 DMG 挂载冒烟；隔离数据副本上的会话冻结复现 | Node 5424：5400 过 / 7 临时树固有（逐个单独运行均过）/ 17 跳过 / 0 取消；dashboard vitest 1569：1560 过 / 9 既有基线，typecheck / lint 通过；guardrails / versions / copy 2638 / locale / ui-hardcode / bot-frames 通过；上游用例 181 过 / 48 失败，套用建议补丁后剩 22 项官方云用例；草稿 DMG 内服务 `1.5.20` 冒烟各端点 200；冻结修复 A + B 在隔离副本上 363 → 30（剩余 30 个待定方案） |
| 2026-12-13 | `1.5.19` Antigravity 会话名：合并树全量 `npm test` + 定向 vitest + 全部校验 + 双平台重建冒烟 | Node 4341：4322 过 / 2 既有遗留 / 0 取消；UsageLimitsPanel 69 + SessionSyncPanel 7 = 76/76；校验器与 lint/typecheck/build 全绿；`dotnet test` 186/186；真机 38 个 Antigravity 会话标题全可辨认（0 无标题 / 0 泄漏）；macOS DMG 挂载冒烟 `1.5.19` + Wine win-x64 `node.exe` 17/17 + 打包内服务端隔离冒烟 `1.5.19` |
| 2026-12-10 | `1.5.18` ZCode 手动 Key 入口：全量 `npm test` + dashboard 全量 vitest + 全部校验 + 双端冒烟 + Windows 实机应用内升级 | Node 4342：4291 过 / 2 既有遗留 / 0 取消 / 49 跳过；dashboard 1416：1410 过 / 6 既有基线；校验器与 lint/typecheck/build 全绿；`dotnet test` 185 过 / 1 跳过；打包内 win-x64 `node.exe` 后端定向 324（322 过 / 2 跳过）+ 服务端隔离冒烟 `1.5.18`；macOS run 48536657758 成功；Windows 实机：更新器下载 → SHA256 校验 → 静默安装 → 自动重启到 1.5.18 |
| 2026-12-06 | `1.5.17` 今日用量一致化：全量 `npm test` + dashboard 全量 vitest + 全部校验 + 隔离端到端 + 双端冒烟 | Node 4340：4320 过 / 2 既有遗留 / 1 超时取消（单独重跑 3/3）；dashboard 1414：1406 过 / 7 既有基线 + 1 超时抖动（单独重跑 7/7）；校验器与 lint/typecheck/build 全绿；`dotnet test` 186/186；隔离端到端写入后 2–3 秒自动重读；macOS `:17897` 冒烟 `1.5.17` + Wine win-x64 `node.exe` 13/13 |
| 2026-12-03 | `1.5.16` Antigravity 本地优先回归 + 全部校验 + 双端冒烟 | usage-limits 194/194（新增本地优先 + 套餐名补全 2 项）+ macOS 契约 3/3；copy/locale/ui-hardcode/guardrails/versions/bot-frames/typecheck/lint/build 全绿；真机端到端返回实时 4 窗口；macOS `:17897` 冒烟 `1.5.16` + Wine win-x64 `node.exe` 194/197（1 项为仅真实 Windows 可测探针） |
| 2026-12-03 | `1.5.15` 定向回归 + 全部校验 + dashboard typecheck/lint/build + 双端冒烟 | 后端定向 135/135 + usage-limits 手动 Key + UI ZCode 3/3 全绿；copy/locale(2449/2449)/ui-hardcode/guardrails/versions/bot-frames/typecheck/lint/build 全绿；macOS `:17896` 冒烟 `1.5.15` + Wine win-x64 `node.exe` 126/126 通过 |
| 2026-12-01 | 出货线合并后 `npm run ci:local` | **4326 tests / 4309 pass / 0 fail** + 全部校验 + eslint + vite build 全绿 |
| 2026-12-01 | 真实数据双次 sync（合并树） | 剔除当前半小时窗口后历史桶 keys 3657→3657 全等 ✓ 零漂移 |
| 2026-12-01 | 双平台冒烟 | macOS 17891 / Windows(wine) 17892 均 serverVersion=1.5.13 HTTP 200 |

## 下一步（按优先级）

0. **等用户操作 / 决定（2026-12-27 更新后）**：
   - 在应用内"检查更新"把本机 Mac 和 Windows 机器升到 `1.5.23`。本机 Mac 现为 1.5.22（12-27 19:09 以干净环境重启，采集与 WebDAV 正常）；当前实例的环境里没有 `NODE_OPTIONS`，应用内更新的自动重启会继承这份干净环境。Windows 上次记录为 1.5.18（12-10）；**Windows 更新一次后宠物显隐/位置与额度小组件的选择/位置会重置**（1.5.22 的目录迁移），用过后重新设置即可。
   - `~/.tokentracker`（官方目录）在 12-22 至 12-25 又出现一套 52 MB 的数据，不是已安装应用写的（12-25 之后零写入，里面只有用量元数据）。要不要删除请用户定；`~/Library/Application Support/TokenTrackerPersonal-cleanup-backup-20261221.noindex/` 同样可删；官方小组件容器的 32 KB 空壳需在 Finder 里手动删除。
   - 旧版 `cursors.json`（23.7 MB，11-06）是一个长期的回退开关：任何让它换 inode 的操作都会让 Codex 游标回退到 11-06 并重算之后的账本。要不要处理（例如把它的前缀并进 `cursor-store-v2` 后归档）请用户定，本轮没有动。
1. **（已完成 2026-12-23，见本轮条目）路径隔离 + 钥匙串弹窗治理 + 双版本互链**；遗留：双版本互链未在真实双版本机器上验证，Windows 实机未验收。
2. **下一轮上游候选**：上游已到 `6f6a2bcf`（v1.5.70，比上次集成的 `c43500fe` 多 51 个提交），清单见 `UPSTREAM.md` 的 2026-12-27 检查点——优先看 Antigravity 计费口径（`575d0dfc`、`652ac3a7`）、半写记录计入（`9a02bce1`、`cdb7a9a3`），以及上游自己给 macOS 加的"屏幕关闭时后台同步继续运行"（`c57bdfd0`，与本轮修的是同一类"后台采集悄悄停摆"）。1.5.22 那轮记下的 FreePi 采集器、#1305 菜单栏图标、#1313 / #1293 / #1287 仍在候选里。
3. **两个超限的 Codex 归档**（解压后超过 256 MiB 的读取上限）仍读不了：它们的会话在明细里缺失，也让本机的扫描始终"不完整"。可行的办法是流式解析超限归档；在那之前长期记录只增不减。
4. **会话明细的已知残留**（独立审阅列出，都不影响升级用户，记下备查）：
   - `sessions` 接口的 `skipped_files` 恒为 0、`partial` 恒为 false（返回的是长期存储快照），界面看不到"有文件读不了"。
   - `fork-view.js` 先写 `session-groups.json` 再写 `sessions.json`，两步之间被中断时，后者要等某个会话变化才会补齐。
   - 旧账本里没有 `priced` 标记、"估值为 0 而模型现在有价格"的记录会被重估一次——多数本来就该补；只给 `total_tokens` 的提供方重估后仍是 0。
5. **Wine 下 session-sync 整组测试首跑偶发失败 1 次**（"upload from A, refresh+import on B, continue, upload back"：B 设备的上传项没拿到修订号），之后 12 次未复现，根因未明；这条路径不经过 1.5.21 改动的 journal 写入逻辑。下次在 Windows 实机上做"上传 → 另一台导入 → 续写 → 回传"时留意。
6. **测试卫生**：`dotnet test` 在 Mac 上运行会往真实的 `~/Library/Application Support/TokenTrackerPersonal/windows-host.log` 追加日志（`TokenTrackerWin/Diag.cs` 用的是真实的 LocalApplicationData 目录），应改成隔离路径。
7. **既有测试失败单独处理**：dashboard 9 条（`api.account-cache` 7、`SettingsPage` 1、`MenuBarSection` 1）。
8. **官方云遗留文件**：`dashboard/edge-patches/*.ts`、`cloudflare/worker/src/{account-deletion,auth-apple,device-limits}.ts` 不进构建，但会让上游的官方价比对用例无法运行；可以清掉。
9. dashboard/原生端按 M2c/M2d 清单切除残留云 UI；M3/M4 剩余（device 过滤、pricing reload 入口需对齐检查）。
10. 可选清理（需用户确认后再删）：Windows 本机安装目录里的死文件（嵌套 `EmbeddedServer\EmbeddedServer` 2312 个文件 / 131.5 MB、历史 `main-*.js`），以及仓库里的旧草稿 release `personal-v1.4.17`。两者都不被引用。
11. 下游候选：Antigravity 额度读取路径（2026-12-05 起待决）。

## 阻塞与依赖用户事项

- 用户决定：Antigravity 额度读取路径是否跟进上游（官方 CLI）。
- 用户决定：何时删除清理留下的备份文件夹与 `~/.tokentracker`（1.5.22 之后两者都可删；`~/.tokentracker` 在 12-22 至 12-25 又出现了一套 52 MB 的开发/测试残留）。旧版 `cursors.json` 的回退风险要不要处理。超限归档的处理办法（流式解析）尚未排期。
- 用户操作：Mac 与 Windows 机器都在应用内更新到 `1.5.23`（Mac 现为 1.5.22，12-27 以干净环境重启；Windows 上次记录为 1.5.18）。Windows 更新后宠物/小组件设置会重置一次；Windows 实机：ZCode 卡片展开后有"使用 API Key"；本机自动读取 ZCode 遗留 Key 目前可用，是否改填专用 Key 由用户决定。
- 坚果云：Mac 端 WebDAV 已配置且正常（2026-12-27 核实：应用以干净环境重启后 19:23 恢复上传，`last_failure` 清空；停摆期间从 12-27 00:30 起没有成功过）；Windows 本机同步正常（2026-12-21 09:54 仍有同步）。
- 未授权项不变：npm、上游写入、Actions 开关、手动覆盖安装本机应用。


