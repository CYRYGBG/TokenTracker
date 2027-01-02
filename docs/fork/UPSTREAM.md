# UPSTREAM 跟踪与 Fork 改动地图

## 2027-01-02 `rust` 分支（`personal-v1.6.0`）已集成上游更新

在 `upstream/main`（`01cb90e5`）只读评估基础上，已于独立 `rust` 分支（发布提交 `391f4f49`，tag `personal-v1.6.0`）在 Rust 后端 `rust-core/` 与前端 `dashboard/` 中完成以下集成，其余不建议跟进条目继续保持排除状态：

- **已采纳并实现**：`205e512a`（#1417 Codex 流式 `.jsonl.zst` 解压至 8 GiB）、`01cb90e5`（#1434 `useDayKey` + 跨午夜/`focus`/`visibilitychange` + 热力图刷新）、`#1400/#1402/#1418/#1419/#1420`（`curated-overrides.json` + Rust 分段定价/价格匹配）、`54493a5b`（#1384 Pi `compaction`/`branch_summary`/非子代理 `usage` 采集）、`5286a0ec`（#1393 Kimi 月额度 `usages` + 菜单栏显示增强）。
- **未跟进**：`61cd3cae`（重置雷达依赖官方云/桌宠与液态玻璃）、`ff8121ab`（未启用的 Antigravity CLI 路径）、`078ebd4d`（官方自托管账号）、官方发布提交 `v1.5.74–v1.5.77` 与 3 个非安全 Dependabot 分支。

## 2027-01-02 官方近期更新评估（只读基线档案）

按规范执行 `git fetch upstream --tags`：`upstream/main` 由 2026-12-30 检查点 `1a4962ab`（v1.5.73）前移至 `01cb90e5`（v1.5.77 及之后 5 个提交，最新提交 2027-01-02 08:26 +0800），共新增 **16 个提交**（其中 4 个为发布提交 `v1.5.74`–`v1.5.77`，12 个实质提交）。当前本地 HEAD `b2dfbe4d`（`personal-v1.5.25` 之后仅文档提交），本轮仅做全量阅读与只读评估，未改动任何源码、未构建、未发布。

### 建议跟进（按优先级）

| 优先级 | 上游提交 / PR | 内容 | 本 fork / 本机核实证据与移植要点 |
|---|---|---|---|
| **P0** | `205e512a` / #1417 | Codex 超过 256 MiB 的 `.jsonl.zst` 压缩归档改为逐行流式解压（基于 Node 22.15+ 内置 `zlib.createZstdDecompress`，8 GiB 炸弹上限；单会话多文件场景维持跳过防 OOM），同步修复 `rollout.js` 与 `codex-rollout-parser.js` | **直接命中用户核心工具与本机真实数据**：本机 `~/.codex/archived_sessions/` 有 259 个 `.jsonl.zst`，最大文件压缩 116.79 MiB、实测解压 **266.87 MiB**（另有 251.03 MiB 文件紧贴阈值）。fork 此前只在 `rollout.js` 临时把上限拉到 512 MiB，但 `codex-rollout-parser.js:46` 仍为 256 MiB，Sessions 页面仍跳过该归档。打包内置 Node 为 22.22.2 支持流式 zstd。`rollout.js` 有 1 处小冲突，移植时需**保留 `codexCollectionGaps` 缺口记录**并做双跑幂等 + 源删保史回归。 |
| **P1** | `01cb90e5` / #1434 | Dashboard 跨本地午夜自动翻日（午夜定时器 + `focus`/`visibilitychange` 触发），同时刷新 `range` 与 `useActivityHeatmap` | **补齐 fork 既有 `useDayKey` 的真实遗漏**：fork 在 1.5.11 已有 `useDayKey`（60s 轮询）驱动 `from/to`，因此补丁在 `DashboardPage.jsx` 冲突；但核查确认 `useActivityHeatmap`（`DashboardPage.jsx:745`）仍传静态 `now: mockNow`（生产为 `null`），跨午夜后 52 周热力图不会前进，且休眠唤醒不能即时校日。建议增强 `useDayKey`（加午夜定时 + `focus`/`visibilitychange`）并接入 `useActivityHeatmap`，附上游 `DashboardPage.day-rollover.test.jsx`。 |
| **P1–P2** | `0b239127` #1400、`49d5f29e` #1402、`d241b063` #1418、`aaa771ef` #1419、`49dcde43` #1420 | 官方价批次：LongCat-2.5 & Hy4.1 Flash；Gemini 3.6/3.7/3.8 Flash 2027 按使用时间分段定价（引入 `price_change` 调度）；腾讯 Hy4 5 折延续至 2027-03-31；Grok 5 Beta / 576k；BuildItOmi Arka | 本机个人账本已有 `workbuddy :: hy4`（5 桶 / 1.76M tokens）及大量 Gemini/Codex/GLM/DSH 用量。`#1400`、`#1419` 的 `src/` 干净套用；`#1402 → #1418 → #1420` 需按序合入并跳过 `cloudflare/worker/`、`dashboard/edge-patches/`、`migrations/` 及纯官方云对账测试。注意 `#1402` 在 `pricing/index.js`（fork 自定义价/版本字段）与 `skill-usage.js` 有小冲突；结合 `fork-costs.js` 冻结机制，新价自动作用于新观测记录、不静默改写历史。 |
| **P2** | `54493a5b` / #1384 | Pi 会话与增量采集补计 `compaction`、`branch_summary` 与非 subagent `usage` 条目，`PI_USAGE_VERSION = 1` | 本机未用 pi，但符合"保留上游全部工具采集正确性"原则。仅 `session-analytics.js:129` 邻近一行上下文冲突，成本很低，适合采集批顺带纳入。 |
| **P2（可选）** | `5286a0ec` / #1393 | Kimi 额度优先读 `usages`，月额度套餐不再显示卡在 0% 的虚假周额度，第三窗口文案改为 Monthly/月 | 本机未用 Kimi；`src/` 干净套用，UI 侧仅两处测试与已排除的 `WidgetSnapshotWriter.swift` 冲突（夹带的 `test/cloud-billing-*` 月末修复忽略）。可按需在额度/采集集成轮顺带收入。 |

### 不建议跟进 / 暂缓

| 上游提交 / 分支 | 内容 | 结论 |
|---|---|---|
| `61cd3cae` | 重置雷达（Reset Radar）+ 渐进式液态玻璃（Progressive Liquid Glass），+9233 行 | **不跟进**。重置雷达默认请求官方云 `api.tokentracker.cc/functions/tokentracker-reset-radar`（回退第三方公开站）并深度绑定桌宠气泡/灵动岛/庆祝动画，违背本 fork 移除官方云与装饰功能的边界（AGENTS.md §2）；渐进式液态玻璃属大改动纯视觉（与上轮已暂缓的 `eac7cb70` 同类），维护成本高。 |
| `ff8121ab` / #1415 | `antigravity-cli-limits.js` 兼容 macOS `antigravity usage` 帮助文案 | **暂不跟进**。fork 当前走本地 IDE RPC 优先 + 仅展示 Gemini（REQUIREMENTS §15），本机未装 `agy`，此路径未启用；若日后改走官方 CLI 再一并纳入。 |
| `078ebd4d` / #1378 | 自托管实例侧边栏显示账号名 | **不跟进**。官方账号/自托管路径已移除。 |
| `6eb0cb54`、`a556ab3f`、`84099b57`、`9e48209a` | 发布提交 v1.5.74–v1.5.77（含宠物测试正则小修） | **不跟进**。fork 版本独立、宠物路径已移除。 |
| 3 个未合入 Dependabot 分支 | `@sentry/node`、`@electric-sql/pglite`、`dashboard-dependencies`（`@sentry/react`/`posthog-js`/`lucide-react`/`three`） | **不急于跟进**。均非安全通告修复，其中 sentry/posthog 在 fork 跳过，其余可留到下轮集成顺带更新。 |

## 2026-12-30 personal-v1.5.25 集成检查点

发布前 `git fetch upstream`：`upstream/main` 由 `c2340f51` 前移到 `1a4962ab`（v1.5.73，7 个提交），本轮已一并评估。集成基线 `4346546c`（main，1.5.24 之后），发布源码 `16677d06`（标签 `personal-v1.5.25`）。

**采纳（按内容套用，保留上游作者；三组并行移植后并入 main）**：

| 上游 | 内容 | fork 提交 | 验证 |
|---|---|---|---|
| `9a02bce1` #1341、`cdb7a9a3` #1339 | Copilot/CodeBuddy/Kimi：同步期间只写一半的记录也计入 | `c3264197`、`7f699a5f` | 上游用例全过 |
| `4106eede` #1333、`56a75653`、`652ac3a7`、`36d80fcd` 的 rollout 部分 | Antigravity：fork 与 `/btw` 会话不再为继承历史计费（extractor rev 3→4、session version 2→3）、孤儿 generation、借用已完成步骤排除 | `4ad7849d`、`aea382bc`、`f0ba4290`、`f9d88a26` | 核心函数与上游逐行一致（程序化 diff）；rollout-parser Antigravity 55/55 |
| `d6895fe0` | Codex 归档用带 stat 缓存的清单做后台扫描；**`codexArchiveBackfill_2026_10_fork` 键保留**（降级为"完成过完整归档扫描"的标记） | `c561995c` | 新 `codex-archive-inventory` 6/6、codex-source-scoped-cache 26/26 |
| `4266a2ef` #1189 | FreePi CLI 采集器（前两轮登记的"下轮带上"） | `27f486f2` | 上游用例 21/21 + parser 7/7；README 登记 49 工具 |
| `c57bdfd0` + `36d80fcd` 的 macOS 部分 | 熄屏/锁屏（机器醒着）只保留 5 分钟采集同步，暂停 UI/额度轮询；睡眠全停 | `7c0a076f`、`0ac37054` | `BackgroundRefreshPolicyTests` 29 项（CLT 站桩）+ fork 守卫用例 |
| `754f943c` | 远程徽章图片不再拖住加载遮罩（内容感知揭示 + 3 秒兜底） | `331e421a` | `macos-dashboard-reveal` 3/3 |
| `10c02c72` #1326、`82b263e3` #1330、`fa0f2e4d` #1354 | 官方价：Claude 新一代、GPT-6.3 Astra Law、Kimi K3.2 Flash、OpenAI Cyber、Spark-X2.6 | `c94597a5`、`981986cd`、`462f697d` | 定价批 318 项 295 过/23 跳（全为官方云比对）；官方定价页逐项核对 |
| `3c3cb322` #1325 | 热路径记忆化（定价正缓存、LiteLLM 预索引、时区日键、运行时 HTML） | `64986571` | `hot-path-memoization` 5/5；"手动刷新换表 / 冻结估值不动"有专钉用例；删除清理点即红（变异验证）；matcher 差分 252,288 次查找 0 不一致 |
| `db3f2dc8` #1338 | dashboard 依赖组（收窄：跳过 sentry/posthog） | `41e33ac8` | vitest 与升级前逐条相同；逐路由像素对照 0 差异 |
| `9f8c39d1` #1371 | 语言选择器用母语名（fork 本就有 fr locale，干净套用） | `b8b391be` | 上游用例 7/7 |

**评估后不采纳**：`b6781df2`（CLI 新版本提示，指向官方渠道）、`c0159e37`/`17af2c04`/`6aaf1604`（官方云）、`7feb9a00`（自部署站点）、`73ce21e8`（排行榜徽章）、`7227b139`/`7c1d9727`/`20db2500`/`e43be26b`/`0eb73373`/`d7a02fc8`（OpenKodo/Doubao/Qoder：本机未用，下次额度集成轮一并评估）、`eac7cb70`（Liquid Glass 视觉打磨，改动面大、收益纯视觉，留待下轮单独评估）、`cbaf8b10`（菜单栏图标 Core Animation 动画，同上）、`4d728375`/`b07a4fc1`/`d1142440`/`0494729e`/`658cdff7`/`e0578907`（官方账号视图与趋势重设计，fork 视图分叉）、`31b91aa0`/`6f6a2bcf`（outcomes 质量每美元，fork 未启用该面）。`575d0dfc`/`7112f176` 为合并提交，内容已按上面四行入。

**本轮顺带对照**：本机 Codex 额度停摆的直接原因（进程启动早于代理出现、之后一直直连）**上游同样存在**（`proxy-env.js` 与 fork 相同，只决定一次），上游自己的 issue 区未见同报。fork 修法（`syncProxyDispatcher` 每轮额度读取/同步周期重对齐）是 fork 自有改动。

## 2026-12-28 检查点（personal-v1.5.24 开发前 fetch；未集成）

按规范在动手前 `git fetch upstream`：`upstream/main` 由 2026-12-27 复核时的 `6f6a2bcf` 前移到 `c2340f51`（2026-12-27 21:46，3 个提交，新标签 v1.5.71）。

| 上游 | 内容 | 备注 |
|---|---|---|
| `c0159e37` | cloud：对齐 Worker v92、准备退掉 InsForge（`cloudflare/` 与隐私页） | 官方云运营，fork 已整体移除该面，不适用 |
| `b6781df2` | CLI：有新版本时提示（新 `src/lib/update-notice.js` + `serve.js` 接入 + `test/update-notice.test.js`） | 指向官方发布渠道的提示；fork 的更新走自己的 personal release 检查（§8），不适用。下次若借"启动时轻量版本比较"的形态，必须换成 CYRYGBG 的 personal 渠道 |
| `c2340f51` | chore(release): v1.5.71 | 发布提交，不适用 |

**本轮顺带对照**：本轮自身改动（Antigravity 额度只显示 Gemini）没有对应的上游提交——上游 `usage-limits.js` 的 normalizer 在更早已移入 `src/lib/antigravity-*.js`，且上游界面仍是 Cl/Gm 四行，等于 fork 继续独立演化这一块。`requestLocalJson` 缺 `node:http` / `node:https` 导入这一缺陷**上游同样存在**（`c2340f51` 上 grep 仍无 require），但上游已不依赖本地 RPC 路径，所以不构成上游 bug；fork 保留本地路径，必须带这个修复。


## 2026-12-27 检查点（本机统计停摆排查；未集成）

用户报告本机当天不再统计。排查结论是运行环境问题，不是采集代码缺陷（见 STATUS.md 同日条目）。**本轮没有改源码，也没有集成任何上游提交**；按规范在动手前 `git fetch upstream`：`upstream/main` 由 `139bde7e` 前移到 `6f6a2bcf`（2026-12-27 13:04，51 个提交，新标签 v1.5.67–v1.5.70）。

下表**按提交标题归类，没有逐个读 diff**，是下一轮的评估清单而不是结论：

| 上游 | 内容 | 备注 |
|---|---|---|
| `575d0dfc` #1333、`652ac3a7`、`839d7255`、`f5ec0fc9` #1312、`7112f176` | Antigravity：fork 与 `/btw` 会话不再为继承的历史计费、`nativeSteps` 排除借用的已完成步骤、退出登录回退与手动刷新的并发栅栏、发现官方 CLI 与额度回滚 | **统计正确性相关，优先评估**（`839d7255`、`f5ec0fc9` 偏额度） |
| `9a02bce1` #1341、`cdb7a9a3` #1339 | Copilot / CodeBuddy / Kimi：同步期间只写了一半的记录也计入 | 统计正确性相关 |
| `c57bdfd0` | macOS 屏幕关闭时后台同步继续运行（`BackgroundRefreshPolicy.swift`、`TokenTrackerBarApp.swift`、`DashboardViewModel.swift`，附 Swift 测试与 `test/macos-idle-energy-policy.test.js`） | 原生层，属于"后台采集悄悄停摆"同一类问题；合并后需要 xcodebuild 与真机验证 |
| `d6895fe0` | Codex 后台同步用带 stat 缓存的清单扫描 `archived_sessions` | 改的是 `sync.js` 的 Codex sources 段，正是 fork 的 `codexArchiveBackfill_2026_10_fork` 所在位置，合并时保留该键 |
| `36d80fcd` | PR #1340 评审整改：Doubao 缓存、macOS sync-only、Antigravity 元数据、Windows 外观 | 需逐项看；涉及钥匙串与 Antigravity 采集 |
| `e43be26b` #1348 | Doubao 钥匙串提示只保留一个，直到被回答 | 与 fork 的 `fork-keychain-refusal.js` 改同一块代码 |
| `7c1d9727` #1295 | 可选的 Doubao 桌面端用量采集 | 新采集器，是否纳入看是否使用 |
| `fa0f2e4d` #1354、`10c02c72` #1326 | 官方价：讯飞 MaaS Spark-X2.6 系列；Claude / GPT 新型号定价（上轮已记） | 数据更新；#1326 改动面大，见下一节 |
| `4d728375` #1329、`b07a4fc1` #1342、`d1142440`、`0494729e`、`658cdff7`、`e0578907`、`73ce21e8` | 仪表盘：可见时每 5 分钟刷新账号级用量、周期选择写入 URL、用量趋势曲线、对比度与窄屏布局、排行榜徽章提示 | 纯界面；#1329 面向官方账号视图，要先判断对 fork 的设备视图是否适用 |
| `41c6a057` #1328、`f8e8c469`、`e454dc37` | Windows：关闭即退出改为可选、隐藏宠物时释放 WebView2、经典模式禁用 Acrylic | 原生层 |
| 其余 | 官方云 D1 / Worker / 徽章、登录错误页、发布提交 | 不适用，不集成 |

**上游对照（本轮顺带）**：上游的 `/functions/tokentracker-local-sync` 同样是"发射后不管"（立即回 `{ok:true}`，子进程失败只 `console.warn`），内嵌服务的 stdout / stderr 同样指向 `/dev/null`（`ServerManager.swift`）。同步子进程失败不可见这一点**没有现成的上游改进可以复用**，要做就是 fork 自有改动。当天晚上按用户指示以 personal-v1.5.23 发布了 fork 自有的修法（`src/lib/fork-sync-health.js`，见 STATUS.md）；上游这批提交仍未集成，下次合并 `local-api.js` 的这个端点时保留 fork 的结局记录。

## 2026-12-22 personal-v1.5.22 检查点（数据目录隔离、钥匙串弹窗）

1.5.21 发布后的本机清理里发现个人版仍在重建 `~/.tokentracker`，用户授权"那就修掉，发个 1.5.22 吧"。这是只含 fork 自有修复的补丁版，**没有集成任何上游提交**。

**上游状态**（`git fetch upstream`，2026-12-22 15:30）：`upstream/main` 由 `c43500fe` 前移到 `139bde7e`（19 个提交，新标签 v1.5.65、v1.5.66）。

| 上游 | 内容 | 处理 |
|---|---|---|
| `10c02c72` #1326 | 官方价：Claude Opus 5.5 Fast、Fable 5.1、Opus 5.6 / 5.6 Fast、Sonnet 5.6、GPT-6.3 Astra Law。未收录前 `claude-opus-5-6` 落到 Opus 5 档（5/25，官方 4/20），Sonnet 5.6 与 GPT-6.3 Astra Law 无价 | **未集成，下一轮优先评估。** 改动面包括匹配规则、Antigravity 转录里的 fast 标记、五份 InsForge edge 副本和 Worker，不是单纯的数据更新 |
| 其余 18 个 | 官方云 D1 写入预算、徽章处理、小时历史存储、维护读的 OIDC、v85 定价构建对账、Worker 发布校验 | 不适用（官方云后端），不集成 |

**本轮顺带做的上游对照**：上游同样在 `tracker-paths.js` 和约 33 处写死 `.tokentracker`，没有集中解析根目录的做法；上游的钥匙串读取（`readMacosKeychainGenericPassword*`、`readAntigravityKeychainRaw`）每次调用都直接执行 `security`，没有"被拒绝后不再重试"的逻辑；上游测试 `devin-limits*.test.js` 直接读真实钥匙串（macOS 上会弹密码框）。

**fork 自有改动（随本版发布）**：
- 根目录解析：`src/lib/tracker-paths.js` 新增 `trackerRootDirName()` / `trackerRootDir()`，每次调用时读开关。CLI 里 29 行写死的官方根目录改为经它解析，涉及 `limits-cache`、`usage-limits`、`zcode-limits`、`deepseek-limits`、`provider-api-key-store`、`cursor-login`、`doubao-limits`、`qoder-limits`、`outcomes-engine`、`git-outcomes`、`pet-packages`、`skill-usage`、`skills-manager`、`claude-backend`、`claude-categorizer`、`mlx-hook`、`omp-hook`、`codex-config`、`commands/init`、`commands/uninstall`。
- 新模块：`src/lib/fork-edition.js`（写进其他工具的钩子脚本带版本标记；个人版没有 npm 包，不回退到公共包）、`src/lib/fork-keychain-refusal.js`（钥匙串项读不到之后不再自动重试，用户手动同步时才再问一次）。
- 热文件上的最小改动：`src/lib/usage-limits.js` 的三个钥匙串读取函数和 `fetchUsageLimitsUncached` 开头；`init.js`、`openclaw-hook.js`、`openclaw-session-plugin.js` 的生成模板。
- 原生：macOS 两处（`AgentActivity.swift`、`DesktopPetWindowController.swift`），Windows 五处（三个 `%LOCALAPPDATA%` 目录名、两个 pets 根目录）。
- 守卫：`test/fork-official-root-guard.test.js`（CLI 不得写死官方根目录）、`test/fork-native-paths.test.js`（原生不得使用官方目录）；`AGENTS.md` §5 增加三条约定。

**合并提示**：上游在这些文件里新增的 `".tokentracker"` 路径会在合并后的全量测试里被 `fork-official-root-guard` 报出来，按提示改成 `trackerRootDirName()` 即可；新增的钩子模板要用 `editionEnv()` / `fallbackPackageName()`。

## 2026-12-21 personal-v1.5.21 集成检查点

用户在只读评估（下一节）之后授权"按你推荐的来吧，然后发布双系统新版本"。发布源码 `451d2c8c`（标签 `personal-v1.5.21`），出货线由 `2433e50b`（1.5.20 草稿）前移 17 个提交。`c9e59b63` 仍不是 HEAD 的祖先：统计层对齐靠的是 1.5.20 的内容对齐，本轮沿用同一做法。

**采纳（统计层与后端，按内容套用，保留上游作者）**：

| 上游 | 内容 | fork 提交 | 验证 |
|---|---|---|---|
| `f31e9edf` #1302 | Codex `config.toml` 的 `notify` 数组里的注释不再导致解析失败 | `a0c5caae` | 上游用例 |
| `5425dd0b` #1315 | serve 启动时不再重复解析没改过的 Codex transcript | `e979e311` | 上游用例；真实数据副本上第二次会话构建 0.6–1.3 秒 |
| `a4f93d30` #1318 | Gemini Helium 官方价 | `d055db2e` | 对照 ai.google.dev |
| `e993d1a6` #1319 | GLM-5.4、GLM-5.3-FlashX 官方价 | `62e365a8` | 对照 docs.z.ai |
| `03919eec` #1320 | `Gemini4Helium` 别名 | `88a8a7ad` | 上游用例 |
| `5ad11b29` #1323 | StepFun step-5 / step-5-preview 官方价 | `140d5045` | 上游用例 |
| `20dec409` #1324 | Xiaomi MiMo V2.6 官方价 | `1f968472` | 上游用例 |
| `cf76a3ca` 的 #1128 / #1242 后端部分 | 过期的 Cursor 会话如实报告、带 BOM 的 Cursor CSV 能读、Qoder 数据读不了时报告 | `ab53a1a9` | 上游用例 |

定价用例的处理（`aed3310c`）：上游的官方价比对同时对照本地匹配器与官方 Cloudflare worker。fork 没有 `cloudflare/worker/src/report-pricing.ts`，`dashboard/edge-patches` 里也没有这批新价格，所以 17 项纯官方云比对显式跳过（`test/helpers/official-cloud.js`），5 项混合用例只保留本地断言。独立复核逐个与上游原文比对：只去掉了 `account` / `pub` / `loadEdgePricing` 相关断言，本地价格断言一条没删。

**未采纳**：
- `cf76a3ca` 的 #1305（菜单栏图标在外观切换时刷新）：它把 3 个 Swift 文件的状态栏更新重构成 `MenuBarStatusItemMutationPlan` / `compositeImageCache`，收益只是外观切换时的一次刷新，留待手工移植。同一提交里的 #1313 / #1293 / #1287 仍待评估。
- #1304（fork 已有有界解码）、Wrapped 官方云五个提交、GitHub 星标两个提交、官方账号修复 `a1eabef5`、发布与 CI 提交。FreePi 采集器 `4266a2ef` 留下一轮。
- 本轮开始时的 `71ae946b`、`df902f23`、`85f7b695`（Wrapped 托管回顾、发布提交、dashboard 云同步偏好存储）。

**fork 自有改动（随本版发布）**：
- 会话明细长期存储：`bf2b1b16`（守卫收窄）、`451d2c8c`（用量相同但结束更早的读数不落盘）、`7e964c2f`（超长事务先记 journal 再并入 base）。`08551003` 的"重写 base 后清空 journal"已被 `7e964c2f` 的单一写入路径取代。
- 定价纠正：`6d3dd83e`，新模块 `src/lib/fork-price-fixes.js`。
- macOS：`eda4220e`，`TOKENTRACKER_PERSONAL_PORT` 只用于隔离验证，不设时行为不变。

**评估条目里的两处更正已在原处写明**，以更正后的为准：定价与冻结估值的口径（下一节"定价与冻结费用"一条），以及"冻结修复后剩余 30 个需要向下修正"（它们是长期记录大于当前扫描值的会话，保留原值正是守卫该做的，见 STATUS 评估条目）。

**按规范的回归**：
- 连续两次采集不重复：真实数据副本上第二次会话构建除正在使用的会话外无变化；账本重估第二遍无变化。
- 源日志删除后历史保留：`test/fork-session-history-incomplete.test.js` 与既有 `fork-end-to-end`、`fork-prefs-pricing` 用例覆盖；真实数据上 31 个当前扫描值更小的会话保留原值。
- 真实 WebDAV 双机、Windows 实机：未验证（见 STATUS）。

**发布时的上游位置**：`git fetch upstream` 到 `c43500fe`（v1.5.64），比本轮开始时的 `85f7b695` 又多 7 个提交。按改动文件看，它们只动 `src/lib/local-api.js` 的官方云排空与账号视图选择器、dashboard 的云同步偏好与一处搜索框样式、`cloudflare/` Worker 与迁移、CI 与发布版本号，没有碰统计层（`rollout.js`、`session-analytics`、`pricing/`、`commands/`）和两端原生应用代码。本 fork 没有要跟进的，下一轮评估从这里开始。

## 2026-12-21 官方近期更新评估（未集成）

用户要求查看官方近期更新并判断哪些值得跟进，同时体检本机应用（见 STATUS 同日条目）。按规范 `git fetch upstream` 成功：upstream/main 由出货线已对齐的 `c9e59b63`（官方 v1.5.58，2026-12-17）前移到 `c4dab8866a60cf341f0cef43bb9f5c86e4c87509`（2026-12-21 20:28 +0800），新增 25 个提交（无 merge）；GitHub latest 为 v1.5.62。区间内无撤回。同日发布轮开始前再 fetch 一次，upstream/main 已到 `85f7b695`（v1.5.63），又增 3 个提交——`71ae946b`（Wrapped 托管回顾与关闭记录）、`df902f23`（发布提交）、`85f7b695`（dashboard 云同步偏好的存储写入）——前两个属 Wrapped 官方云，第三个是官方云偏好存储，**均不纳入**。评估对象是出货线 HEAD `2433e50b`（版本 1.5.20，**草稿、未发布**）。`c9e59b63` 不是 HEAD 的祖先——1.5.20 的 `346714f1`（2026-12-18）以内容对齐方式带入 `2febc51c..c9e59b63`（140 个提交，v1.5.36–v1.5.58），不是 merge。

**补记（1.5.20 对齐轮未在本文件留记录）**：`346714f1` 的提交说明列明带入了 Codex 时区符号修复（UTC 以东恢复会话计数）、Cursor / Grok / Claude SDK / Grok 历史恢复 / Antigravity ledger 对账、Ollama + MLX-LM / 多根 OpenCode / Gemini JSONL / Orca 采集器、额度与定价更新、macOS 睡眠暂停刷新、Windows EPERM 重试等；Antigravity 额度保留 fork 的"本地 IDE 优先"路径，没有采纳上游只走官方 CLI 的切换（仍待用户决定）。因此 2026-12-13 条目登记的三项候选（Orca 采集 `7a2b2ad4` 等、UTC 以东 Codex `e2d9310c`、macOS 睡眠暂停刷新 `9dfa3c0c`）已在出货线代码里。本轮只核对了相关符号在位，**没有逐项复核行为，也没有做"连续两次采集不重复 / 源日志删除后历史保留"回归**。

**方法与边界**：只做评估。仓库源码未改、未提交、未构建、未发布。补丁适用性用 `git apply --check` 对 HEAD 导出树干跑；上游用例取自 `git show`，放进 HEAD 导出树的临时目录运行；候选补丁只套在临时副本上。官方价格于 2026-12-21 对照官方定价页核对。

### 建议纳入（按优先级）

| 提交 / PR | 价值 | fork 现状与证据 |
|---|---|---|
| `e993d1a6` / #1319（GLM-5.4、GLM-5.3-FlashX 官方价）、`a4f93d30` / #1318 与 `03919eec` / #1320（Gemini Helium 官方价与别名）、`5ad11b29` / #1323（step-5）、`20dec409` / #1324（MiMo V2.6） | **定价正确性，与本机直接相关** | 离线定价探针（仅 curated 表、不联网）：fork HEAD 对 `GLM-5.4` 走 `curated:fuzzy`，落到 **GLM-5 的价 $1 / $3.2 / 缓存 $0.2**（表里没有 GLM-5.4 条目）；`glm-5.3-flashx` 落到 GLM-5.3-Flash 的价 $0.15 / $0.50 / $0.03；`gemini-4-helium` 及别名 `Gemini4Helium` 未计价。套用后分别为 $1.4 / $4.4 / $0.26、$0.37 / $1.25 / $0.075、$1.5 / $7.5 / $0.075。**官方核对**：docs.z.ai 定价页（页面最后修改 2026-12-02）GLM-5.4 = $1.4 / 缓存 $0.26 / $4.4，GLM-5.3-FlashX = $0.37 / $0.075 / $1.25；Google 定价页 Gemini Helium 付费档 = $1.50 / $7.50 / 隐式缓存 $0.075——与上游取值一致。**对本机的影响**（运行中 1.5.19 的本地接口，全部设备，11-21 至 12-21）：zcode `GLM-5.4` 显示 $715.23，按官方价约 $939.69（+31%）；claude `glm-5.4` $14.39 → 约 $18.95；`gemini-4-helium` 888 万 token 显示 $0 → 约 $2.23；该区间总费用 $1907.37 → 约 $2138.62（+12.1%）。GLM-5.4 两个来源合计 31.6 亿 token，其中缓存读 30.8 亿。**适用性**：`src/` 与 `test/` 部分按 `f31e9edf → 5425dd0b → a4f93d30 → e993d1a6 → 03919eec → 5ad11b29 → 20dec409` 顺序全部套用通过（`03919eec`、`20dec409` 依赖前序定价补丁）；这些提交里另有官方云 Worker 与 edge 文件的改动，fork 树里没有 `cloudflare/worker/src/report-pricing.ts`，那部分不取。 |
| `5425dd0b` / #1315 会话扫描复用未变化的 rollout | **启动性能；与 fork 的会话明细冻结问题相关** | 本机 327 个 Codex rollout（约 1.29 GB），`session_index.jsonl` 当天仍在变，现 HEAD 每次 serve 启动都全量重解析。补丁干净套用（`codex-rollout-parser.js`、`session-analytics.js`），套用后上游 `session-analytics.test.js` 47/47。它改了扫描缓存与"未变化"判定，**须与 STATUS 同日条目里 `fork-view.js` 的冻结修复合并设计**，不宜先单独上。 |
| `f31e9edf` / #1302 Codex `config.toml` 多行 notify 带注释 | 采集健壮性 | 干净套用（`codex-config.js`）；套用后上游用例 15/15。 |
| `cf76a3ca` 的 #1128（Cursor CSV 去 UTF-8 BOM、401/403 认 AUTH_EXPIRED、`resolveCursorCacheIdentity` 带 trackerDir）与 #1242（Qoder 库不可读时告警） | 健壮性 | 该提交整体对 HEAD 有 15 处冲突，需拆开移植：`cursor-config.js` + 测试、`sync.js` / `status.js` / `rollout.js` 片段在临时副本套用通过，`cursor-config` 64/64。本机未装 Cursor.app，当前不受益。 |
| `cf76a3ca` 的 #1305 菜单栏图标补 `iconStyle` 与外观缓存维度 | macOS 小修，手工移植 | fork 的 `StatusBarController.swift` 图标缓存签名没有外观维度；需手工移植并在真机验证。 |

### 不纳入

| 提交 | 内容 | 结论 |
|---|---|---|
| `cd5cdf3f` / #1304 | DSH zstd 解码预检帧上界 | fork 已有自己的有界解码器（`src/lib/zstd-bounded.js`；`rollout.js` 的 `inspectDshZstdFrames` 逐帧检查，128 MiB 上限），补丁对 `rollout.js` 冲突；本机 DSH 数据未发现被上界检查误拒的帧。上游为它写的 2 项用例在 fork 上失败，属预期。 |
| `8c2a0e0b`、`a5041759`、`90fc08b1`、`c772759c`、`f398bf50` | Wrapped 年度报告：托管分享、推荐转化、OAuth 回跳、3D 加载动画 | 官方云 / 营销 / 装饰（AGENTS.md §2）。 |
| `5346a723`、`c4dab886` | 已加星时只显示 GitHub 星标数 | 营销入口。 |
| `cf76a3ca` 的 #1313、#1293 | #1313 四件事：Dashboard 原生限额偏好同步、Doubao 钥匙串单飞与冷却、云端 401/402/403 清缓存与受限提示；#1293 云连接 4xx 鉴权错误透传 | 云端部分是官方账号路径，不适用；原生限额偏好同步与 Doubao 部分没有单独评估，下轮拆看。 |
| `cf76a3ca` 的 #1287 | WrappedBanner 常驻轨道动画改为 hover / focus 触发 | fork 的 dashboard 里没有 `WrappedBanner` 组件。 |
| `a1eabef5` / #1308 | Command Code 月度额度 | 不优先：本机未使用；补丁对 `UsageLimitsPanel.test` 冲突。 |
| `4266a2ef` / #1189 | FreePi CLI 采集器（`rollout.js` +948 行，带 i18n、图标与 pricing 接线） | **下轮带上**：本机未安装、无数据可验证；按"保留上游全部采集能力"不应长期缺位。 |
| `a49edd99` / #1311、`7dd9b4ae` / #1310 | dashboard 依赖（lucide-react 1.92、posthog-js、@types/react 19.3.4）、pglite | 例行：随下次集成轮升级并跑 dashboard 全量；fork 不接遥测，`posthog-js` / `pglite` 在 fork 侧的运行时用途需先确认。 |
| `572433ba`、`a5041759`、`32744258`、`a31f352d` | 发布提交 v1.5.59–v1.5.62 | fork 版本独立。 |
| `2320ed39` / #1317、`4d57bf0a` / #1309 | CI 拆分、dependabot 忽略项 | 不适用。 |

### 未合并的 PR（只登记）

#1325（CLI 缓存定价 / 日期键 / 运行时 HTML）、#1316（iPhone 横幅）、#1314 与 #1312（Antigravity 会话标题 / 子代理归属 / 官方 CLI 发现）、#1307（OpenKodo）、#1295（Doubao 选测）、#1280（Token Lab）。

### 测试基线差

上游区间内新增或改写的用例在 fork HEAD 上共 229 项：181 过、48 失败——`gemini-helium-pricing` 12、`gemini4helium-alias-pricing` 8、`step-5-pricing` 9、`glm-5-4-pricing` 6、`mimo-v2-6-pricing` 5、`session-analytics` 4、`deepseek-harness` 2（#1304）、`codex-config` 1、`cursor-config` 1。在临时副本按上述顺序套用定价与 #1302 / #1315 / #1128 / #1242 后，失败只剩 5 个新定价测试文件里的 22 项，日志里 `Could not resolve …/cloudflare/worker/src/report-pricing.ts` 恰好出现 22 次——这些用例引用 fork 树里已不存在的官方云 Worker 文件（`dashboard/edge-patches/` 下的账号端点补丁同样引用它），正式集成时裁掉这批用例。套用后 Node 全量 5472 项：5426 过 / 29 失败 / 17 跳过 / 0 取消，29 = 上述 22 项 + 7 项临时导出树固有失败（见 STATUS 测试记录）。本批建议纳入的提交不含 dashboard 改动（#1305 是 Swift）。

### 接入前要先定的两件事

- **定价与冻结费用（评估时的写法有误，发布轮更正）**：个人版的桶级费用**不是**读取时现算——每个用量行带首次观测时冻结的估值（`src/lib/fork-costs.js` 写入 `fork-cost-basis.json`，`computeRowCost` 直接返回 `fork_estimated_cost_usd`，注释写明"当前价格表的变化不得改写历史"）；会话明细同样冻结（`fork_frozen_cost_usd`），只有在用量变化时按当时价格重冻。所以只合入官方定价**不会修正历史**：GLM-5.4 已有的桶仍是按 GLM-5 价冻结的估值，只有升级后新观测的记录用新价。上表"按官方价约 $939.69 / $2138.62"说明的是偏差规模，不是合入后的自动结果。处理办法见 STATUS 的发布条目：对"首次估算时价格错误或缺失"的记录做一次定向重估，其余历史不动；经 WebDAV 导入的他机行带着他机冻结的估值，由那台机器升级时各自重估。
- **#1315 与会话明细冻结修复**：两者都改会话扫描路径，见上表。

2026-12-05 条目的待决事项不变：Antigravity 额度读取路径仍等用户决定，fork 保留本地 RPC + OAuth 回退，本机未装 `agy`。

## 2026-12-13 发布前复核（personal-v1.5.19，未集成）

开发 1.5.19（Antigravity 对话同步标题修复）前按规范 `git fetch upstream`：upstream/main 由 2026-12-06 复核时的 `c8ec37c7` 前移到 `248d4f2e`，新增 19 个提交（含发布提交 v1.5.43–v1.5.48 与若干功能/修复；其中 v1.5.43–v1.5.45 已被 2026-12-10 条目逐项核对过）。**没有任何提交触及 `src/lib/session-sync/`**（对话同步模块零重叠），与本轮修复无冲突；本轮为聚焦修复不做集成。值得下轮评估时留意的（未评估、仅登记存在）：

| 提交 | 主题 | 初步关系 |
|---|---|---|
| `7a2b2ad4` / #1258、`f44588ae`、`353100ad`、`62888ec6`、`f5b49906` | Antigravity/Orca：追踪 Orca 启动的会话；复制会话只计一次；数据库-only 副本继续可读；ledger/cursor 移动保护 | 触及 `rollout.js` 的 Antigravity 采集路径，**与 fork 无冲突**（session-sync 不在改动面），下一轮集成评估的重点候选 |
| `e2d9310c` / #1256 | UTC 以东时区恢复的 Codex 会话计数 | 采集正确性，下轮评估 |
| `d3c31e37` / #1262–#1263、`7b41c4c8` | 本地 dashboard 支持自定义回环主机名/别名 | 与 fork 无关的本地服务改进，可选 |
| `9dfa3c0c`、`62a5d503` / #1265、`aa3ef598` | macOS 睡眠/锁屏时暂停后台刷新；隔离 reset 弹窗 | macOS 常驻能耗方向，下轮评估 |
| `248d4f2e`、`f09a0562` 等 | 官方云（iPhone 账号、单设备用量、榜单） | fork 已移除官方云，不适用 |

2026-12-05 评估的两项待用户决定事项（Antigravity 额度读取路径、第一批集成范围）仍未决定，均未带入 1.5.19。

## 2026-12-10 发布前核对（personal-v1.5.18，未集成）

本轮在 Windows 开发机上按规范 `git fetch upstream`：upstream/main 由 2026-12-06 复核时的 `c8ec37c7` 前移到 `9e863dde`（提交信息为 v1.5.45；本地拉到的最新 tag 为 v1.5.44），新增 14 个提交（无 merge），共 101 个文件。区间内没有任何提交涉及 ZCode 额度、`provider-api-key-store.js`、`UsageLimitsPanel.jsx` 或 `usage-limits-provider-specs.js`（已用 `git diff --name-only c8ec37c7 upstream/main` 核对），与本轮"ZCode 手动 API Key 入口在已连接卡片上可达"的修复无关，全部未集成：

| 提交 | 内容 | 结论 |
|---|---|---|
| `50cd630f` fix(kiro): find kiro-cli in ~/.local/bin for GUI-launched macOS app (#1252) | Finder / 登录项启动的 macOS 应用 PATH 很短，`which kiro-cli` 找不到 `~/.local/bin` 下的安装；非 win32 增加对公共 bin 目录的可执行文件探测（`usage-limits.js` +33 行）。 | **未纳入**：与 ZCode 无关；下次额度相关集成轮一并评估。 |
| `a3494756` fix(local-api): handle read errors on the pet spritesheet stream (#1240) | 宠物贴图流的读错误未处理会让进程崩溃（`local-api.js`）。 | **不纳入**：fork 已移除宠物运行路径。 |
| `7dae1b2b` feat(pet): live Claude Code activity in the pet (#1214) | 宠物的 Claude Code 实时活动状态（新增 `/functions/tokentracker-agent-activity`）。 | **不纳入**：宠物功能已移除。 |
| `467814c3` fix(antigravity): accept Windows agy.exe usage help (#1235) | 放宽对 Windows `agy.exe usage` 帮助文本的识别。 | **暂不纳入**：属于官方 CLI 读取路径，等 Antigravity 额度读取路径的决定（见 2026-12-05 条目）。 |
| `d0ff085b` feat(local-models): count Ollama and MLX-LM tokens (#1215) | 新增本地模型采集面。 | **未评估**：新采集器，按需另立评估轮。 |
| `4ed7acc9` feat(i18n): add French locale (#1213) | 新增法语 locale。 | **暂不纳入**：fork 当前维护 en + zh / zh-TW / ja / ko / de。 |
| `d4373890` (#1236)、`4a7f4a91` (#1237) | 定价：Antigravity `-control` / `-tiered` / parity 变体；MiniMax-M4 与 MiniMax-M3.1-Flash 官方价格（即 2026-12-06 条目提到的 MiniMax 分支，现已入 main）。 | **未纳入**：本轮不涉及定价；下次定价集成轮带上。 |
| `9aec1084` perf(linux) (#1239) | Linux 上保持 WebKit 加速渲染（NVIDIA / Wayland 除外）。 | **不纳入**：Linux 非目标平台。 |
| `55075692` (#1248)、`5ef6f2fe` (#1247) | 测试稳定性：Windows 临时目录 EBUSY 重试；notify 链测试预置 `sync.throttle`。 | **暂不纳入**：测试提交，随相关集成轮一起取。 |
| `9e863dde`、`a5b6c3af`、`39f7361c` | 发布提交 v1.5.45 / v1.5.44 / v1.5.43。 | **不纳入**：fork 版本独立。 |

2026-12-05 条目的两项待用户决定事项（Antigravity 额度读取路径、第一批是否集成）不变，未带入 1.5.18。

## 2026-12-06 发布前复核（personal-v1.5.17，未集成）

开发 1.5.17 前按规范 `git fetch upstream`：upstream/main 由 2026-12-05 评估时的 `5ffa474f` 前移到 `c8ec37c7`，新增 2 个提交；另出现未入 main 的分支 `fix/pricing-minimax-m4-m3.1-flash-20261205`（MiniMax 定价，未评估）。两个提交都与本轮"今日用量一致性"修复无关，未集成：

| 提交 / PR | 内容 | 结论 |
|---|---|---|
| `c8ec37c7` fix(macos): honor Used/Remaining limits display mode in desktop widget (#1231) | 小组件快照同步限额"已用/剩余"显示模式：`WidgetSnapshot.swift`、`WidgetSnapshotWriter.swift`、`UsageLimitsWidget.swift`，`DashboardViewModel.swift` 在启动与设置变更时调用 `WidgetSnapshotWriter.syncDisplayMode`。 | **不纳入**：fork 构建已排除 WidgetKit target，没有 `WidgetSnapshotWriter`；对 `DashboardViewModel.swift` 的 16 行改动只是给小组件同步显示模式，不涉及统计或弹窗刷新。 |
| `3a7e8fd3` fix(i18n): localize Antigravity menu bar metric labels (#1234) | `copy.csv` 与 6 个 locale 各 +4 键，`WidgetsPage.jsx` 的 Antigravity 指标标签本地化，配 `WidgetsPage.test.jsx`。 | **暂不纳入**：标签属于小组件配置页；等 Antigravity 额度读取路径（见 2026-12-05 条目）定下后一并处理。 |

2026-12-05 条目的其余结论与两项待用户决定的事项（Antigravity 额度读取路径、第一批是否集成）不变，均未带入 1.5.17。

## 2026-12-05 官方近期更新评估（未集成）

已读 REQUIREMENTS/UPSTREAM/STATUS，经仓库代理成功 `git fetch upstream`。上次评估基准是 2026-12-01 的 `9a8c9297`；其间出货线已于 2026-12-01 以内容合并方式带入 `2febc51c` 的统计层（合并提交 `036e75e6`）。上一轮评估的第一批里抽样核对的 #1177 `mustContain`、#1167 `claude_dedup_version`、#1172 `gemini:antigravity`、#1159 `resolveAntigravityHubDiscovery`、#1179 定价键、#1170 `react-router-dom ^7.18.6` 均已在位；#1175、#1130 未逐项复核。本轮评估区间 `2febc51c..upstream/main`，upstream/main 到 `5ffa474fcf4b91455a5fa0d4364e2ade6af79311`（官方 v1.5.42），新增 27 个提交（无 merge），其中 7 个为发布提交（v1.5.36–v1.5.42；GitHub Release API 显示 v1.5.37、v1.5.39 没有对应发布），其余 20 个见下表。区间内无撤回。GitHub latest 为 [v1.5.42](https://github.com/xiufengsun/TokenTracker/releases/tag/v1.5.42)。当前个人版 1.5.16，HEAD `fa1c169a`，开始与结束时工作区干净。

### 需要用户决定的一项：Antigravity 额度读取路径

上游在 `8b03d1b7`（v1.5.37 发布提交之后入库）把 Antigravity 额度的 OAuth 远端直连与本地私有 RPC 两条读取路径整体删除（`usage-limits.js` 净减约 2000 行，连带删除 keyring、Windows 凭据共三份测试），`e3bec749` 再把官方 CLI 设为默认。现状是：① 默认执行官方 CLI `agy usage --json`（新模块 `antigravity-cli-limits.js`，先用 `usage --help` 确认命令存在，12 秒超时，找不到 CLI 时仪表盘给出安装命令）；② 官方 CLI 状态栏快照文件兜底（新模块 `antigravity-statusline.js`，快照 30 分钟过期）；③ `4929b0f1` / #1223 给窗口补 `limit_window_seconds` 以显示进度标记。动机是 issue #1181：复用 OAuth 凭证加伪装 UA 直连 `v1internal` 有封号风险，本地私有 RPC 被报告者称为灰色地带。已核对 [Antigravity 附加条款](https://antigravity.google/terms) 第 6 条原文：禁止 "using entitlements or credentials (such as OAuth tokens) provided by the Antigravity service directly within third-party software, tools, or services outside the official Antigravity runtime" 与 "modifying or bypassing the Antigravity runtime"，违规可致 Antigravity 访问被暂停（有申诉通道，不影响 Google 账号其余部分）；通过官方支持的界面运行未改动的 harness（含 CLI headless）是允许的。

个人版 1.5.16（`25e6dc79`）的架构正好相反：本地私有 RPC 为主（`src/lib/usage-limits.js:4533`–`4865`），OAuth 远端为回退（`:4193`–`4531`）。每次额度刷新都会先读一次钥匙串里的 Antigravity 凭证（`:4563`，本机读取，不发网络请求）；按代码路径，IDE 未运行时会改走 refresh token → `daily-cloudcode-pa…/v1internal` 并带 `ANTIGRAVITY_USER_AGENT`，即 issue 点名的那条。2026-12-05 真机只读探针：116 ms 返回实时 4 窗口与套餐 `Pro`。fork 没有 `antigravity-statusline.js`、`antigravity-cli-limits.js`；上游补丁对 fork 的 `usage-limits.js` 不适用（该文件相对上游基准 +376/−134），`usage-limits-provider-specs.js` 可干净套用，`UsageLimitsView.swift` 冲突（1.5.16 手工调过行序，4 行手工移植）。本机未安装官方 CLI（`~/.local/bin/agy` 不存在），Antigravity.app 为 2.38.0。未合入 main 的分支 `fix/1232-antigravity-windows-agy-exe-help`（`a1339b2d`，2026-12-05）只放宽 Windows `agy.exe usage` 帮助文本的识别（1 行正则加测试），跟进时一并带上。读取本地 transcript 与会话数据库的**用量采集**不涉及凭证，不受此项影响。

### 其余提交

| 提交 / PR | 价值与结论 | 当前 fork 证据 / 接入边界 |
|---|---|---|
| `e84abc32` fix(antigravity): recover recorded token usage | **建议纳入（统计正确性，干净套用）**：新版 Antigravity 可能不再导出 transcript，用量只记录在会话数据库 `steps` 表。上游改为读取其中逐步记录的 token（`step_type=15 AND status=3`）与 transcript 自带的 token 字段，发现只有数据库的会话，识别 `transcript_full.jsonl`，数据库步骤与 transcript 行互相去重；`ANTIGRAVITY_EXTRACTOR_REVISION` 1→2，升级后重建一次 Antigravity 会话状态。 | 补丁对 fork `rollout.js` 可干净套用；`findAntigravityTranscript`、`extractAntigravityStepInfo`、`hasNativeSteps` 等新符号均不存在；上游新增测试在 fork 上失败（`Cannot read properties of undefined (reading 'totals')`）。本机结构探针（只取文件名、条数、键名）：31 个会话都有 `transcript.jsonl`，每个 `PLANNER_RESPONSE` 都带 token 字段（3145/3145），没有"只有数据库"的会话，34 个会话的 transcript 步数均不少于数据库步数——**当前没有用量丢失**。在隔离目录对真实数据各做一次全量扫描（队列写在临时目录）：fork 解析器合计 782.33M token（输入 110.58M／输出 1.79M／推理 2.46M），上游解析器 775.37M（105.24M／2.46M／1.78M），即总量 −0.9%、输入 −4.8%，输出与推理两项近乎互换。纳入会重述 2026-11-16 起的 Antigravity 历史（现队列 187 个有效桶、约 238M token）；两种口径哪个更贴近厂商账单未核实。接入须验证连续两次采集不重复、源日志删除后历史保留，并确认重述经 fork 历史存储与 WebDAV 的传播方式。 |
| `37f982bf` fix(claude): count SDK usage unless matched to an OmO response | **建议同批（去重语义，干净套用）**：fork 目前一刀切跳过所有 `entrypoint=sdk-ts & userType=external` 的 Claude 行（#788）。上游改为除非同一条响应已被 OmO 记过才跳过（按响应 ID 双向匹配，OmO 先于 Claude 采集）；历史 SDK 行只在"此前没有任何记账"的半小时窗口里补回一次，游标记 `claudeSdkRecoveryDone`。 | `rollout.js`、`sync.js` 补丁均可干净套用（含把 OmO 段挪到 Claude 之前）；上游 3 项新测试在 fork 上失败。本机 216 份 Claude transcript、18,881 条 usage 行里 `sdk-ts\|external` 为 0 行，且无 `~/.omo`——对本机当前数据无影响，属保持采集器正确的例行跟进。 |
| `ca47ab44` fix(grok): keep ingesting new sessions during history recovery | **建议同批（干净套用）**：Grok 历史日志缺失期间新会话仍然入库、旧总量保留，日志回来后再重建。 | `rollout.js`、`sync.js` 可干净套用。上游改写后的 2 个 Grok 用例在 fork 上失败（`Grok usage rebuild deferred: previously counted sessions are unavailable`；fork 自有的旧版用例通过）。本机无 `~/.grok`，队列无 grok 行。 |
| `95a3a4df` / #1218 fix(dashboard): request-only notice | **建议同批（纯界面）**："仅请求数"提示固定在厂商卡片网格正下方并加信息图标。 | `UsageOverview.jsx` 可干净套用；上游 dashboard 测试未运行。 |
| `4e3ed9b9` / #1222 fix(cursor): 保留自动同步的用量导出诊断 | **可选小修**：Cursor 用量导出读不到或缺列时给出明确诊断（原来静默当空），自动同步也写入日志。 | `cursor-config.js`、`init.js`、`serve.js` 可干净套用，`sync.js` 冲突需手工移植；上游 4 项用例在 fork 上失败。本机 `~/.cursor` 存在但未装 Cursor.app、队列无 cursor 行，当前不受益。 |
| `10c6cb88` fix(sessions): price pi usage by its routed backend | **可选（手工移植）**：pi 会话按实际路由的后端计价，保留按分钟的归属；sidecar 版本 32→33。 | `claude-backend.js`、`pi-session.js`、`pricing/index.js`、`rollout.js` 可干净套用；`session-analytics.js` 冲突（fork 已分叉）。上游 `session-analytics-pi` 32 项中 10 项、`pricing` 1 项、`claude-backend` 1 项、`session-analytics-dsh` 1 项在 fork 上失败。本机无 `~/.pi`。 |
| `b6b3e7c0` / #1216、`6052e6bc` / #1208（Qoder） | **不优先（用户不用 Qoder，移植面大）**：Qoder 国际版 Teams 额度改读组织配额包与 CLI 登录态，缓存／身份／套餐边界收紧，Windows 残留锁恢复；共享额度不再把套餐到期时间当作重置时间。 | fork 缺 `qoder-cli-limits.js`、`qoder-lock-liveness.js`；`qoder-limits.js`、`qoder-cn-cli-limits.js`、`limits-cache.js`、`dashboard/vite.config.js` 可干净套用，`usage-limits.js`、`local-api.js` 冲突；还引入 `publicUsageLimitsSnapshot`（公开报表投影，fork 已移除公开报表），需适配。上游 `qoder-limits` 57 项中 9 项失败、1 项取消，`qoder-cn-cli-limits` 因缺模块无法加载。测试提交 `ba8ef3bb`、`00ccdac3`、`f10177dd`、`6cb11c73` 随本组一起取。本机无 `~/.qoder`。 |
| `21cec82e` / #1224 fix(limits): retain valid custom credit readings | **不相关（按需）**：自定义网关额度在网关故障期间保留最近 12 小时内的有效读数并标记为缓存。 | fork 有该功能的基础版（`src/lib/custom-credits.js` 355 行），没有故障保留；`custom-credits.js` 可干净套用，其余 6 个文件冲突。上游 `custom-credits` 27 项中 16 项、`usage-limits-singleflight` 1 项在 fork 上失败，另有 1 项对 fork 的 local-api 挂起约 305 秒后失败（未分析）。本机未配置自定义网关（数据目录无相关文件）。 |
| `03e4c3e3` / #1219（依赖） | **例行，无安全动机**：`undici` 8.13.1→8.14.0，发布说明均为缺陷修复（带请求体的请求不去重、SOCKS5 IPv6 字面量、HTTP/1 出错时销毁套接字、HTTP/2 取消流等）；`@sentry/node` 不适用。 | fork 为 8.13.1。下次集成轮顺带升级并跑网络／代理／WebDAV 回归。 |
| `29cfeca9` / #1184、`e33fc305` / #1204、`329e9bdd` | **不纳入** | 依次为：桌面小组件按模型组显示 Antigravity 5h/7d（fork 构建已排除 WidgetKit target，改动只是 `AntigravityLimits.widgetLimitProviders`，三个文件虽可干净套用但无收益）；官方云 InsForge→Cloudflare 迁移时保留上传游标（fork 不上传官方云，`drainQueueToCloud` 已断开）；改 CI 工作流（fork 保持 Actions 禁用）。 |

### 顺带发现（不在本区间）：Claude 自定义后端来源

上游自 #1033 起在 Claude hook 的 notify 处理器里捕获 `ANTHROPIC_BASE_URL`（上游 `src/commands/init.js:1469` 引入 `captureClaudeBackend`），走自定义后端的行带上 `backend_usage`，费用按未知处理，也不再查询 Anthropic 官方额度。fork 的 `buildNotifyHandler`（`src/commands/init.js:1394`）没有这段接线，上游用例 "generated notify captures before throttle…" 在 fork 上失败（得到 `backend: 'unknown'`）。本机 `~/.claude/settings.json` 设置了 `ANTHROPIC_BASE_URL` 与 `ANTHROPIC_AUTH_TOKEN`（只核对了键是否存在），队列 888 行 Claude 记录中带 `backend_usage` 的为 0。对 Claude 费用与额度卡的实际影响未核实；按 2026-11-06 评估的结论，纳入前仍需先为 WebDAV 白名单与冻结费用做设计。

### 验证边界

本轮只做评估与文档记录，没有集成、构建、发布，也没有改应用源码、版本或依赖。上游测试在系统临时目录隔离执行（`src`、`node_modules` 等以符号链接指向当前仓库，`git archive upstream/main test` 取上游测试树，隔离 HOME，工作目录在仓库之外）：`rollout-parser` 315 项 311 过 4 败、`grok-parser` 20 项 18 过 2 败、`claude-backend` 32 项 30 过 2 败、`pricing` 81 项 80 过 1 败、`session-analytics-pi` 32 项 22 过 10 败、`session-analytics-dsh` 18 项 17 过 1 败、`qoder-limits` 57 项 47 过 9 败 1 取消、`cursor-config` 59 项 55 过 4 败、`localization-regressions` 11 项 10 过 1 败、`custom-credits` 27 项 11 过 16 败、`usage-limits-singleflight` 7 项 6 过 1 败，`qoder-cn-cli-limits` 无法加载。fork 自有的同名 9 个测试文件 564 项全部通过。失败用于确认当前缺口，不是集成后的回归失败。`git apply --check` 只做干跑。真实数据探针只输出文件名、条数、键名与汇总 token 数，不输出对话内容；两次解析对比的队列写在临时目录。

未核实：本地私有 RPC 是否违反第 6 条（条款原文没有点名这种情形）；官方 Antigravity CLI 在本机的安装与登录流程；两种 Antigravity 解析口径哪个更贴近厂商账单；Claude 自定义后端对当前费用与额度显示的实际影响；Windows 实机。

下一步建议：Antigravity 额度读取路径先由用户决定（见 STATUS）。代码侧第一批建议 `e84abc32`、`37f982bf`、`ca47ab44`、`95a3a4df`，连同 undici 升级，按规则做定向回归并验证连续两次采集不重复、源日志删除后历史保留；`4e3ed9b9`、`10c6cb88` 可选；Qoder 与自定义网关额度留到有对应工具时再取。以上均未获授权，等待用户确认范围。

## 2026-12-01 官方近期更新评估（未集成）

已读 REQUIREMENTS/UPSTREAM/STATUS，经仓库代理成功 `git fetch upstream`。相对上次已检查/摘取基准 `5c9f575bdfc9f267362b97f2f2ad169b85235680`（官方 v1.5.25），upstream/main 到 `9a8c929762745f88e51c74e24a72058a65af1bd1`（2026-12-01 10:19:28 +0800）新增 39 提交（38 个非 merge 提交），区间内无撤回。GitHub Release API 确认最新稳定版 [v1.5.35](https://github.com/xiufengsun/TokenTracker/releases/tag/v1.5.35)，2026-11-29T02:20:00Z 发布，标签提交 `a7236702af99cd4e77aafb9bed86acade96073b8`；main 在该标签之后还有 8 个未发布提交（7 个非 merge）。当前个人版 1.5.12，HEAD `91b4e4ae`。

发布脉络：v1.5.26 Antigravity 2.34 额度修复（#1159）；v1.5.27 费用覆盖与 Grok 迁移（#1158）；v1.5.28 Cursor Grok Bot 成本；v1.5.29–v1.5.30 官方分发（Cloudflare 迁移、macOS 公证）；v1.5.31 统计修复集中（#1175、#1177、#1179，以及 #1180 内的 #1161/#1167/#1172）；v1.5.32 官方安装器保留会话；v1.5.33 #1152/#1153、#1162、Codex legacy 桶、Antigravity 重置、#1164；v1.5.34 趋势→会话（#1186）；v1.5.35 自定义网关额度（#1188）、静默启动（#901）、灵动岛（#1182）、两组依赖升级（#1168/#1170）。未发布的 7 个提交是排行榜 ×3、`T3CODE_HOME`（#1195）、macOS 系统证书（#1203）、kiro `--v2`（#1205）和土耳其语 README。没有中间方案被撤回，可以按提交逐项判断。

| 提交 / PR | 价值与结论 | 当前 fork 证据 / 接入边界 |
|---|---|---|
| `bd27768a` / [#1175](https://github.com/xiufengsun/TokenTracker/pull/1175) | **优先（统计性能）**：单个 Codex 归档不可读时，不再让整个会话缓存失效 | fork `session-analytics.js` 仍是 `incompleteCodexUsage` 旧逻辑，没有 `readLegacyCodexRows`。上游测试在当前 fork 隔离运行 5 项中 1 项失败（`10 !== 999`）。需手工移植（改动很小），测试文件干净套用。上游给出的耗时数字（TTL 内 56s→0.74s，刷新 80s→4.28s）是官方数据，不是个人版实测。 |
| `78ac3efa` / [#1180](https://github.com/xiufengsun/TokenTracker/pull/1180) 内的 #1167 | **优先（去重）**：Claude cli 与 sdk-cli 对同一响应各留一份记录（同 `message.id`，cli 带 `requestId`，sdk-cli 不带），此前被计两次 | fork `rollout.js` 的 `claudeMessageDedupKey()` 仍是单键判定。上游测试在当前 fork 隔离运行 6 项中 4 项失败（`2 !== 1`、`1 !== 0`、`2240 !== 1120`、`999 !== 500`）。移植面：`rollout.js`（多键去重，需移植）、`claude-categorizer.js` 与 `commands/sync.js`（干净套用）、`session-analytics.js`（以 `claude_dedup_version` 让旧缓存失效，需移植），外加新测试 `claude-cli-sdk-cli-dedup`。队列结构不变，WebDAV 白名单不用改。**用户真实数据是否受影响未核实**（未读取真实转录）；已计入的历史重复不会自动修正。接入后按规则验证连续两次采集不重复、源日志删除后历史保留。 |
| `5d0b3a2c` / #1130 | **优先（小修）**：Codex 只写了部分内容的旧游标，升级时不再重发陈旧行 | `rollout.js` 与测试干净套用。上游测试在当前 fork 隔离运行 3 项中 1 项失败（`2 !== 0`）。对已完成升级的设备是空操作，保护的是恢复/迁移路径（重装、恢复备份、导入）。 |
| `ba3d29d0` / [#1177](https://github.com/xiufengsun/TokenTracker/pull/1177) | **建议同批**：omp 采集先判断记录是否含 `usage` 再解码（`jsonl-lines.js` 新增 `mustContain`） | fork 没有 `mustContain`。干净套用（`jsonl-lines.js`、`rollout.js`、测试）。上游测试在当前 fork 隔离运行 26 项中 1 项失败（缺 `mustContain`）。纯性能，不改统计结果。 |
| `79980fae` / [#1159](https://github.com/xiufengsun/TokenTracker/pull/1159)（issue #1156）+ `78ac3efa` 内的 #1172 | **优先（与本机直接相关）**：Antigravity 2.34 起移除 `GetUnleashData`，额度显示“端口探测失败：找不到可用 API 端口”（用量采集不受影响）；#1172 增加 Windows 凭据管理器 `gemini:antigravity` 凭据与 HTTPS 探测回退 | 本机已装 Antigravity 2.36.0。fork `usage-limits.js` 的 `probeAntigravityPort` 仍只探测 `GetUnleashData`，大概率同样失效——**未实测**（没有查询运行中的应用或凭证）。需手工移植（fork 该文件已分叉），必须保留隐藏厂商零请求、零子进程、零凭证读取的门控。#1159 的测试改动干净套用，#1172 的测试需移植。 |
| `b6f4bc33` / #1162、`90fdf1ca` | **建议同批（小修）**：额度面板 5h 排在 7d 之上；等 Antigravity 重置期限到了再提示 | 均可干净套用。 |
| `b37fc286` / [#1179](https://github.com/xiufengsun/TokenTracker/pull/1179) | **建议同批（定价）**：GPT-6.2 Healthcare（`gpt-6.2-astra-healthcare`、`gpt-6.2-sol-healthcare`）、`qwen4-max-preview`（2026-11-25 退役，按 qwen4-max 费率；带日期的快照不定价）、`grok-4.7-latest` | 只读探针显示这四个模型名在当前 fork 均为未定价。`curated-overrides.json` 干净套用；`matcher.js` 需移植（依赖 #1158 引入的辅助变量）；测试部分需移植（按惯例剔除云端 edge 用例）。 |
| `2a48e412` / [#1170](https://github.com/xiufengsun/TokenTracker/pull/1170) | **建议同批（安全）**：dashboard 依赖组，其中 `react-router-dom` ^7.18.4→^7.18.6 | 公告针对的包是 `react-router`（fork 经 `react-router-dom ^7.18.4` 引入，已安装 7.18.4），落在 2026-12-01 公告 GHSA-2rq8-3rm6-2w8f / CVE-2026-139995（high，SSR 文档渲染时路由清单路径无界展开导致拒绝服务，≥7.0.0 <7.18.5）与 GHSA-qhgm-jj2j-75wj / CVE-2026-139996（high，内置 turbo-stream 反序列化原型污染，<7.18.5）范围内；GHSA-mjj8-rxh9-q8f5 / CVE-2026-139994（medium XSS）在 7.18.4 已修复。首个修复版 7.18.5，npm 上已有 7.18.5/7.18.6/7.18.7。fork dashboard 是纯客户端 SPA（`createBrowserRouter` + `RouterProvider`，源码内无 SSR 或 turbo-stream 用法），**实际可利用性未验证**。建议升到 ≥7.18.5 并做 dashboard 全量回归。同组其余升级（lucide-react、tailwind-merge、autoprefixer、@testing-library/user-event）属例行；sentry/posthog 依赖 fork 没有。 |
| `b54bf279` / #1168 | **例行，无安全动机**：undici 8.12.4→8.13.1 | fork 为 8.12.3。GitHub 公告里 undici 的各项均已在 ≤8.12.2 修复。 |
| `432156a1` / [#1158](https://github.com/xiufengsun/TokenTracker/pull/1158) + `cb02b713` | **另批专项评审**：费用覆盖语义。队列新增 `cost_coverage` 字段；`GROK_CURSOR_VERSION` 5→6 的重建迁移（带守卫）；Cursor 上报成本；Cursor `grok-bot-*` 归 `cursor_subscription`；未命中价格时 `refreshPricing` 单飞 + 60 秒冷却自动刷新（与 fork 自己的价格重载重叠）；`validateCatalog` 与 0600 原子写缓存（可单独摘取的加固） | 匹配语义会变：Batch/Flex 改为未定价，而 fork 目前给 `gpt-6-astra-flex`（curated 模糊匹配 $10/$50）和 `claude-fable-5-2-flex` 定价；提供方有歧义的裸模型 ID 改为未定价，而 fork 的种子快照里有 224 个裸 ID 在 ≥2 家厂商定价不同。fork 已对 `grok-build-free` 给 $0，也没有 `src/lib/usage-health.js`。直接移植需要先为 WebDAV 白名单、`fork_frozen_cost_usd` 和跨设备一致性做设计（与 #1033 暂缓同理）。 |
| `c638d187` / #1188 | **由用户决定**：自定义网关额度跟踪（约 1500 行新功能） | 灵动岛部分不适用。 |
| `82ae81ce` / #1186 | **由用户决定**：用量趋势下钻到会话 | dashboard 功能；T3 Code 额度不适用。 |
| `d3212357` / #1203（未发布） | **按需**：macOS 设置里可选“使用系统证书”，内置 Node 以 `NODE_USE_SYSTEM_CA=1` 启动；另修复过期的子进程退出不再把状态翻成失败 | 上游写明适用于 Node 22.19–22.x 或 24.6+；个人版内置 Node v22.22.2 的 `--help` 含 `--use-system-ca`。fork 的 `ServerManager`/`StatusBarController`/`serve.js` 需移植。有自签或企业代理证书的环境才用得上。 |
| `b0aa1363` / #901 | **可选**：静默启动开关（三平台）、开发变体隔离（Debug 构建名为 "TokenTracker Dev"、端口 7681、关闭更新）、`parseServeScriptPath` 带空格路径修复 | fork 已有独立的个人版身份与安静登录启动。 |
| `d4a6241a` / #1152/#1153；`e5e7edce` / #1195；`9a8c9297` / #1205；#1161；`1bd6bc72` / #1182、`1bb082b4` / #1164、`1abc717b`；`8482cc49`、`ec27e830`、`e9c9a89f`、`07ab68af`、`633d4654`；`7ebf354a`、`c2c90bbd`、`1dcc4b9d` 与 4 个版本提交；`79e5218c` / #1187、`2970caeb`、`e01a599e`；`3af6b73e` | **不纳入** | 前三项分别是：fork 自 1.5.11 已含（逐字节一致）；fork 未采用 `antigravity-discovery.js`/T3 模块；本机未装 kiro（改动可干净套用，下次顺手再取）。#1161 的两个文件可干净套用，但个人模式不安装 hook。其余为灵动岛、账号视图、官方安装器、Cloudflare/web、官方发布、排行榜、CLI 升级提示和文档，对应功能已移除或不适用。 |

未合入 main 的分支：`fix/1201-account-view-cutover-replay`（云上传队列与账号视图回放，16 个文件，不适用）；`26cbb786`（Windows 8.3 短路径 hook）不在 main 内。`fix/1156-…`、`fix/pricing-gpt-6-2-healthcare-…`、`fix/1199-…`、`fix/1183-…`、`fix/daily-…-rebase` 等分支已全部进入 main，与对应的 squash 提交一致。

验证边界：本轮只做评估与文档记录，没有集成、构建、发布，也没有改应用源码。上游测试文件提取到系统临时目录执行（`src`、`node_modules` 以符号链接指向当前仓库，隔离 HOME，工作目录在不可信目录之外）：4 个文件共 40 项，33 通过、7 失败（#1175 5 项中 1 失败、#1167 6 项中 4 失败、#1130 3 项中 1 失败、#1177 26 项中 1 失败）。失败用于确认当前缺口，不是集成后的回归失败。定价结论来自只读探针（只用内置 curated 表与种子快照，不联网）。`git apply --check` 与 `git merge-tree --write-tree` 只做干跑，没有产生工作区改动。

未核实：Antigravity 额度在本机的实际表现；用户真实 Claude 转录里是否存在 cli/sdk-cli 重复（没有读取真实数据目录）；react-router 公告在纯客户端 SPA 中的实际可利用性；Windows 实机。

下一步建议：第一批纳入 #1175、#1167、#1130、#1177、#1159/#1172（连同 #1162 与 `90fdf1ca`）、#1179、#1170，按规则做定向回归并验证连续两次采集不重复、源日志删除后历史保留；#1158 另批做设计；#1188、#1186、#901 等用户决定。以上均未获授权，等待用户确认范围。

## 2026-11-23 personal-v1.5.11 集成检查点（含用户报告 bug 修复）

基线说明：上次 fork 检查点为 `3f728610`（1.5.6），但 fork 主线已由并行会话推进至 1.5.10（session-sync 系列，见 STATUS）。本轮 fetch upstream 至 `5c9f575b`（官方 v1.5.25：DeepAI Code `5b0a5a2e` + 发布提交）+ 分支 `fix/1152-windows-maximize-taskbar`（`b48c6337`，未合入 main）。摘取：

- **DeepAI Code 采集器 `5b0a5a2e`**（fork 第 48 个工具）：rollout.js（parseDeepaiCodeIncremental，pi 格式会话 + 独立 `deepai` 游标命名空间）、status/init/sync 清单、provider-display、ProviderIcon（DeepaiIcon + DEEPAI/DEEPAI-CODE 两键，fork 行号偏移手工套用）、agent-logos、copy.csv + i18n zh/zh-TW core、locale 校验 allowlist 加 deepai、发现面（README×5、dashboard/index.html、public/llms.txt 全部同步 48 工具——discovery-metadata 测试强制一致）、parser/discovery 测试。package.json 描述为 fork 自有文案，不采纳上游 48 工具描述。
- **Windows 最大化工作区 `b48c6337`**（分支整体）：DashboardWindow.cs 增加 WM_GETMINMAXINFO 处理（最大化约束在当前显示器 rcWork，PerMonitorV2 设备像素，auto-hide 任务栏自然回退），新模块 MaximizedWorkArea.cs（纯函数 TryCompute），C# 测试 + node 源码契约测试。5 文件干净套用。

**用户报告 bug 修复（非上游）**：仪表盘"每日细目"停在挂载当日（用户截图：11-23 时只显示到 11-21）。根因排查：本地 queue 与 fork-view 合并、运行中服务器 /usage-daily 均正确返回 11-22/11-23（匿名实测命中），瓶颈在前端——DashboardPage 的 `todayKey` 与 `range` useMemo 依赖里无时间源，`new Date()` 挂载时求值一次即冻结；托盘 WebView 跨天不重挂载，from/to 停在挂载日，手动刷新同用旧范围被服务端 `d.day <= to` 过滤。修复：新增 `useDayKey` hook（60 秒核对本地日键，跨午夜翻转触发 range 重算与用量 hooks 重取；mock 模式冻结），DashboardPage 接入，range memo 以 todayKey 为显式重算触发。测试 use-day-key.test.tsx 4 项（假计时器跨午夜/稳定不抖/mock 冻结/时区标签）。注意 offsetMinutes 为东经语义（UTC+8=+480）。ReportsPage 原有 60 秒自刷新模式不受影响。

不纳入：无（本轮上游仅 1 个功能提交 + 发布提交 + 分支修复，全部相关）。

验证：Node 全量 3976 项（唯一失败 = 新 hook 的 TS 严格类型报错，修正 null→undefined 后复验通过；其余 3932 通过/43 跳过）；dashboard 153 文件/1341 项（首跑出现 jsdom window.scrollTo 环境性 unhandled error 致 exit=1，复跑 exit=0 全绿，非本轮引入）；tsc 0 错；生产构建；copy（2348 条）/locale/guardrails/versions（1.5.11）/ui-hardcode/bot-frames/architecture 全绿；TokenTrackerWin.Tests 182 项（181 过、1 跳过、0 失败，含最大化新测试）；主工程 dotnet build 0 错误。

## 2026-11-19 personal-v1.5.6 集成检查点 personal-v1.5.6 集成检查点

用户授权"按推荐跟进并发布双平台新版本"。相对上次基准 `6e1dae77`，upstream/main 前进至 `3f728610`（官方 v1.5.21–v1.5.24 共 21 个非 merge 提交，其中 4 个发布提交）；另有 2 个云账单 release 分支（不适用）。无撤回陷阱。按文件摘取 9 项：

- **更新器并发加固 `eaad1644`**（#1115 合入版较 1.5.5 摘的分支头多出的收尾）：`_operationLock` 使"忙状态检查→置忙"原子化——更新工作移到工作线程后不再被 UI 上下文天然串行，定时器与手动点击并发触发可能同时通过状态检查。手工套用（fork 区域有适配注释）。
- **macOS 静默更新重启进托盘 `26638f9e`**（#1096）：Windows 侧 `--startup` 1.5.5 已随分支带上；本轮补 macOS 侧——`LoginLaunchPresentationPolicy.shouldOpenDashboardOnLaunch` 增加 `launchedWithStartupArgument` 参数（机械套用），`TokenTrackerBarApp` 传 `ProcessInfo` 参数（机械套用 + 新增测试机械套用），fork 的 `UpdateChecker.relaunch` 是 `/bin/sh` 等待循环而非上游直开 `open -n`，手工在循环内 `open -n "$2"` 后追加 `--args --startup`。
- **Qoder auto 模型归属 `bf256b72`**：runtime-config 行记录显式模型而助手行写 "auto"，按时间戳取最近一次配置（Auto 会话保持 auto、无日期配置不参与排序），已有队列行由 subtract-on-change 路径下次解析重归类。机械套用（fork 1.5.5 的 qoder 区域同源）。
- **Trae CN/TRAE SOLO CN 数据库发现 `ca2690b2`**：resolveTraeDbPaths 根目录数组加 CN 变体。机械套用。
- **定价四连 `c58cf512`/`ce771c64`/`c2e0585e`/`fea3574b`**：Gemini 4 Carbon/Hydrogen + Muse Wonder 1.0 + Grok Bot 订阅归属（matcher 新增 effort 变体归一与 contained-miss 防护，index 加 grok-bot-* unpriced）；GPT-6.2 Astra/Sol 官方费率 + Ultrafast 促销期保留用量日期（session-analytics.js 新增 sessionModelCost：complete buckets 按桶计价，否则回退 row 时间戳；fork 该文件 503 行分叉，四处手工套用，fork 的 fork_frozen_cost_usd 早退分支保留）；qwen4-max + Claude Mythos 官方费率（matcher 重构）；Gemini 4 Neon Standard 费率（neon 正解 + Cline 网关零价）。cloud edge-patches 一律不纳入。
- **主成本去下界符号 `87e8d3bd`**：新增 summary-cost.js（unpriced 零值显示"Unpriced"，移除 `≥` 前缀），DashboardPage 换用之。fork 无 dashboard/preview 基建，其 preview 部分不纳入。

测试适配：4 个定价测试文件中的云 edge 平行用例（读 `dashboard/edge-patches/*.ts`）按既有政策剔除——cursor（2 块）、neon（slug 循环）、gpt-6.2（slugs 常量 + 模型循环内 per-slug 测试 + Specialist 测试内 slug 行，保留离线断言）、qwen（slugs/loadEdgePricing/两个 edge-only 测试）；未用的 vm/transformSync require 一并清理。copy.csv/i18n×5 的 2 个订阅用量键手工插入（fork 邻键上下文不同；zh/zh-TW 追加在对象尾部）。dashboard/edge-patches 目录 fork 本就不存在，符合预期。

不纳入：Pro 会员状态/通知（3 项）、billing 修复（1 项）与 2 个云账单 release 分支（官方云/支付，永不）、Sentry 升级（遥测已切除）、3 个依赖组升级（例行维护）、7 个发布提交、`87e8d3bd` 的 preview 基建。

验证：定向回归 164 项（163 过、1 跳过 CN 语料、0 失败）；TokenTrackerWin.Tests 174 项（173 过、1 跳过、0 失败）；主工程 dotnet build 0 错误；dashboard 151 文件/1328 项（含新 summary-cost 8 项）、tsc strict、生产构建；copy/locale/ui-hardcode/guardrails/bot-frames/architecture 全绿；Node 全量见 STATUS 同日条目。

## 2026-11-15 personal-v1.5.5 集成检查点

用户授权"按建议纳入并发布双系统新版本"。相对上次基准 `a2483443`，upstream/main 前进至 `6e1dae77`（官方 v1.5.19–v1.5.20 共 7 个非 merge 提交，其中 2 个发布提交）；另有分支 `fix/1115-windows-update-crash-loop`（3 提交，基于 `6e7d287a`，当时尚未合入 main）与 `feat/ios-product-redesign`（iOS 专属，不适用）。无撤回陷阱。按文件摘取 3 项（分支按头 `8a8ac3cc` 整体摘取）：

- **Windows 更新崩溃循环 #1115**（`06e9a1d2` + `d5a3d534` + `8a8ac3cc`）：① `UpdateChecker.CheckAsync`/`DownloadAndInstallAsync` 入口加 SynchronizationContext 防护（UI 线程发起的 await 经 Control.BeginInvoke 恢复，宿主拆除后抛 InvalidOperationException 中止更新）并全程 `ConfigureAwait(false)`；② 托盘 4 处调用改 `Task.Run`（tick/启动/手动确认/自动安装）；③ 提取 `BuildSilentInstallerArguments`（`/FORCECLOSEAPPLICATIONS` + `&&` 仅成功后重启 + `--startup` 托盘重启）；④ Inno `[Setup]` 改 `CloseApplications=force`（`ForceCloseApplications` 非 [Setup] 指令，Inno 6.7.1 拒绝）。fork 适配：fallback exe 名改 `TokenTrackerPersonal.exe`（fork 改名后 LaunchSilentInstaller 兜底路径仍指旧名的潜在错）；fork 此前已有 `&&`（无失败重启）与 fail-closed 校验，保留。新增 test/windows-silent-update.test.js 与 TokenTrackerWin.Tests/UpdateCheckerSilentInstallTests.cs（fork 的 TokenTrackerWin.Tests 同样不含 LaunchAtStartup.cs，`--startup` 字面量约束成立）；fork 版 scheduling 测试断言更新为 Task.Run 形式。
- **Qoder 缓存双计 `8dbf8d8e`**：remote-chat 路线把含缓存的 prompt_tokens 原样记入 input_tokens（缓存读被计两次）；以 `context_usage_ratio` 存在且 cache+creation ≤ input 判定 cache-inclusive 行，input 拆分为普通输入+缓存。re-sync 用例验证旧版本产生的双计桶在重扫时被修正。fork rollout.js 与测试文件干净套用（fork 的 corpus 测试 usageTokens 镜像同步更新）。
- **固定主题防劫持 `6e7d287a`**：原生外观推送不再无条件写 `.dark`（注入 JS 与 bridge 监听均按 `tokentracker-theme === system` 门控，钉住时仅刷新缓存）；ThemeProvider 对钉住主题在每次原生推送后显式重申 `applyThemeToDOM`。fork 三文件（DashboardWindowController.swift / native-bridge.js / ThemeProvider.jsx）干净套用。

不纳入：`e089e4ad`（Claude unknown provenance $0 修复——修的是上游 #1033 引入的回归，fork 从未集成 claude-backend.js，无此 bug）、`31c542d5` + `bda5b6a7`（云重建期间 account view 回退本地——官方云账号视图，fork 已整体移除）、`feat/ios-product-redesign`（无 iOS 目标）、2 个发布提交。

验证：目标回归 36 通过（windows-silent-update/scheduling/qoder-new-parser，CN 语料项本机无跳过）；TokenTrackerWin.Tests 174 项（173 通过、1 项符号链接跳过、0 失败，含新 C# 单测 2 项）；主工程 `dotnet build` 0 错误；Node 全量与 dashboard 全量、校验器、双平台构建见 STATUS 同日条目。

## 2026-11-12 personal-v1.5.3 集成检查点

用户授权"按建议纳入并发布双平台新版本"。相对上次基准 `45bba935`，upstream/main 前进至 `a2483443`（官方 v1.5.10–v1.5.18 共 41 个非 merge 提交，其中 6 个发布提交）。该区间无撤回陷阱（上轮 1.5.7→1.5.8 那类 revert 不存在）。按文件摘取/适配 13 个提交（提交 d02a99c9）：

- Codex `c3b8643c`：repair 扁平化 legacy unknown 桶升级时不再重发 unknown 兄弟行/清零 stale alignedModel，仅清除标记；preserveCodexModelBuckets 增加 groupModels 映射与 flattenedLegacyGroups 判定。干净套用（fork 1.5.2 已同源 ae64e97c），codex-daily-models/model-attribution/observed-model-attribution/fork-codex-model-upgrade/session-revision/session-ledger-parity 全过。
- DSH `f1fdd150` + `cf29548d`（含 `f20ce9aa`/`70e5bce6` 夹具测试）：历史去重 + 安全 repair + 保留未识别历史用量；sync.js 在 cursors.dsh 存在但源文件为空时仍执行解析段，延迟迁移提示文案改进。test/sync-upload-batching.test.js 为 fork 已删除文件，不恢复（其行为由 fork-journal/fork-store 覆盖）。
- WorkBuddy `d7228d0b` + `529227df`（含 `6e0afb8b`）：同步保留不完整 JSONL 尾部；恢复中断读取与无效时间戳。
- Cursor `e0a5bf04`：legacy cursors.json 写入检测忽略 ctime。
- Antigravity `775d525f`：Insiders brain 目录纳入会话扫描（resolveAntigravityBrainDirs + status 双路径 + 解析测试）。
- 定价 `31929b8f`/`42102e02`/`6a0a1a76`：Claude Fable 5.2 + fast mode；停止把 Antigravity Gemini 3.x Flash 重映射到 2.5 Flash（matcher.js 正则收紧 + curated 增 gemini-3.5/3.8/3.7/3.6-flash 四键）；gemini-4-argon 后端变体（含点拼写）。只取 curated-overrides.json + matcher.js + pricing.test.js；supabase edge-patches 与 edge-parity 测试不纳入（云镜像不使用）。42102e02 的 curated hunk 依赖 fork 未引入的 #943 条目上下文，四键按语义插入 Gemini 区域，JSON 解析与 79 项定价测试通过。
- 启动 `a704de6b`：runtime 维护（installLocalTrackerApp/repairRuntimeIntegrations）与可选启动 sync 移到 listen 之后；init.js 安装锁（openLock 120s 等待窗口）+ copyRuntimeTree 增量复制 + 新模块 runtime-copy.js；copyRuntimeDependencies 源缺失时清空目标。fork 适配边界：保留 fork 的 first-run 前置结构与 personal 模式跳过 hook runtime 的分支；listen-order 测试改写为 fork 断言（first-run 在 listen 前、refresh/sync 在 listen 后、personal 跳过分支位于 post-listen 块）；responsive 测试完成信号从 fork 已删除的 star CTA 改挂 post-listen sync（cmdSync 同时发 sync+complete，fixture 同步改写）。
- 同步 `04ffbc6f`：fork 的 local-sync 端点本为 fire-and-forget，但 runSyncCommand 内部 120s SIGTERM 仍在杀扫描子进程（#1055 在 fork 的等价问题）——移除内部 kill 计时器与 SYNC_TIMEOUT 分支；子进程持有 sync 锁直到整轮扫描完成提交游标，常量注释改为 fork 语义。上游 503 SYNC_RUNNING 响应与账号中止路径不适用于 fork 端点，不引入。C#/Swift 注释、windows-server-manager-lifecycle 与 macos-background-sync-source 断言更新；local-api-background.test.js 为 fork 已删除文件，新增 fork 回归（local-api-security.test.js）：mock 定时器推进 130s 断言子进程未被杀、端点立即应答契约不变。
- 桌面启动 `6ec5473b`：parseArgs open 默认值改为 APP_SHELL 感知（macos/windows/linux 不再弹浏览器）；macOS zsh 回退路径补 --no-open（直接 exec 路径 fork 已有）。Windows ServerManager.cs fork 早已传 --no-open 且设 APP_SHELL=windows，无需改动。

不纳入：限额 last-good 共享管线系列（d54f1650 + 5 个迁移 + 配套修复，±1400 行重构；fork 已有 ZCode 自研缓存兜底与 hidden-provider 门控，按既有策略留待有实际厂商额度丢失痛点时专项评审）、pi 会话支持（a2483443）、DSH 性能指标（0397a2cd/47dd7775）、官方云 auth rotating refresh（ba0114b3，路径已切除）、Linux 打包修复（295b629d）、6 个发布提交。

## 2026-11-06 personal-v1.5.2 集成检查点

用户授权“跟着更新并继续发布双系统新版本”，按下节建议摘取 `559d7c7f` (#1014)、`ae64e97c` (#1031)、`17b8ac09` (#1027)、`669e989f` (#1009)、`dc0c5ff5` (#1016)、`d6542abf` (#1028)、`a3079685` (#1037)。重新 fetch upstream/main 仍为 `45bba9352cd26383289011d8509ecdba2beb5a52`（fetch 同时取得 v1.5.10 标签；其官方 checkout 改动不纳入）。没有合并整条上游主线、云端 SQL、官方账号或依赖升级。

- Codex 默认 observed 模型归属；游标保留真实命名模型与 unknown，首次升级回写旧桶/收回旧对齐行，不依赖重放源日志；repair 保存 schema version 与 policy。新增 fork 集成用例覆盖源日志不存在时从游标修订、冻结估值保持/修订、两设备导入替换与重放幂等；原有会话源删保史回归通过。
- ZCode 解析补 providerId fallback，仍排除 bundled 子代理且保持 legacy/native 时间分界。fork 的 SQL 投影本已保留 providerId；另给 ZCode 会话摘要加独立 usage version，升级时让 TTL/总体签名/单文件 stat 缓存一并失效，只重扫 ZCode，不重建其他工具。新增不变数据库升级缓存、连续采集无重复、删除数据库后长期会话保留用例。
- macOS 采用同屏直接 status-item 定位，跨屏锚点一次性创建/关闭丢弃，保留个人文字指标与动画门控。CLT 无 XCTest 模块，以原测试方法配合 precondition 断言 harness 验证 13 项（不是 Xcode XCTest 执行）；全屏双屏交互仍需实机验收。
- Grok 仅补显式 curated 键，不修改冻结历史或云端价格镜像；Cursor 同时放开 CSV 与 incremental 请求行门槛；TRAE 增加脱敏诊断与 junction 读错提示，不改变显式 opt-in、不回显服务端凭证。
- 验证：Node 全量 3853 项（3837 通过、16 跳过、0 失败）+ 新增 fork 模型升级集成 1 项通过；dashboard 150 文件/1320 项通过，tsc strict、生产构建、copy/locale/ui-hardcode/guardrails/versions/bot-frames/architecture 全部通过。双平台构建、包内 Node 22 和发布记录见 STATUS 后续条目；不以构建冒充 Windows 实机验证。

交付：personal-v1.5.2 已于 2026-11-06 10:47:58 Asia/Shanghai 公开并设 latest，tag/双平台构建源码 `b74c4f07`。安装包、SHA256SUMS 的远端 digest/匿名下载验证及旧版两平台更新器公网识别均通过，证据见 `evidence/release-1.5.2.json` 与 `evidence/verification-1.5.2.json`。Actions 状态未变、未安装本机应用、未向上游或 npm 写入。

## 2026-11-06 官方近期更新评估（未集成）

已读 REQUIREMENTS/UPSTREAM/STATUS，经仓库代理成功 `git fetch upstream`。相对上次已检查/摘取基准 `ce8bc2da3d341d3280a5a86a2525b185835f1410`，upstream/main 到 `45bba9352cd26383289011d8509ecdba2beb5a52` 新增 44 提交（37 个非 merge 提交）。GitHub Release API 确认最新稳定版 [v1.5.9](https://github.com/xiufengsun/TokenTracker/releases/tag/v1.5.9)，2026-11-05 21:26:57 Asia/Shanghai 发布，标签提交 `6c5c8a56d3148c0392669c370c1f26d1b1f702ac`；main 的 package.json 已写 1.5.10，但新增内容是未发布的官方 checkout 恢复，不能称为已发布版本。当前个人版 1.5.1，HEAD `c593989d70051a26ba99807f26c6c3b3f53b9fc6`，开始时工作区干净。

发布脉络：1.5.5/1.5.6 主要为 ZCode 字段、Cursor 请求数、Grok 定价、Antigravity 免费账户、Gemini 缓存和官方设备筛选；1.5.7 集中 Codex 模型归属、macOS 全屏面板、TRAE 诊断、Claude 自定义后端及更多厂商额度缓存；1.5.8 撤回 Cursor Safe Storage 解密；1.5.9 改为显式浏览器连接 Cursor。1.5.7 的灵动岛定位调整也在同版发布前撤回。不得按中间提交标题盲目摘取。

| 提交 / PR | 价值与结论 | 当前 fork 证据 / 接入边界 |
|---|---|---|
| `559d7c7f` / [#1014](https://github.com/xiufengsun/TokenTracker/pull/1014) | **优先**：ZCode 旧历史读取兼容小写 d 的 `providerId` | `opencodeMessageProvider()` 仍只读 `providerID` / `model.providerID`；fork 的 metadata SQL 已保留新字段，所以缺口在解析判定。上游夹具在当前 fork 复现 `legacy-renamed-field` 被漏掉。影响 native model_usage 首条记录以前的 legacy message 历史，不能说全部当前 ZCode 请求都漏计。接入须保留 anthropic/openai/google 子代理排除、native 历史分界和缓存输入失效，验证补扫不重复。 |
| `ae64e97c` / [#1031](https://github.com/xiufengsun/TokenTracker/pull/1031) | **优先**：Codex 同半小时多模型和 unknown 保持独立，修复无版本游标及 repair 状态保存 | fork 虽有 observed 可选策略，普通采集未默认启用，也没有 preserveCodexModelBuckets；repair 仍丢 hourly.version / policy。直接用上游新增 codex-daily-models 的 8 个隔离用例测当前 fork，8 个均未通过：5 类模型只留 4 行、unknown 被分摊、旧游标模型折叠、repair version 缺失。不是重复采纳 1.5.0 的 ledger/session 修复。接入必须覆盖零行收回、连续两次采集/重启幂等、源删保史、长期历史向下修订与跨设备汇总，不能清空历史重建了事。 |
| `17b8ac09` / [#1027](https://github.com/xiufengsun/TokenTracker/pull/1027)（issue #866） | **优先**：macOS 全屏 Space 下状态栏面板不再被旧锚点窗口卡住 | fork 仍使用 `popoverAnchorWindow ?? makePopoverAnchorWindow()`。适配直接 status item 定位及一次性跨屏锚点，保留个人版文字指标、动画门控和窗口行为。上游单元测试/源码证据尚不等于个人版全屏/双屏实测。 |
| `669e989f` / [#1009](https://github.com/xiufengsun/TokenTracker/pull/1009) | **建议同批**：为裸 `grok-4.7` / `grok-4.7-build-fast` 补显式 curated 定价 | 当前 curated 只有 cursor 前缀键。已核对 [xAI 定价](https://docs.x.ai/developers/pricing)：普通/fast 短上下文单价与上游一致；官方另有 200k 长上下文档，上游此次只是平价表，不是完整分档修复。历史估值按 fork 冻结策略保留，不后台静默重估；也不能仅凭 curated 缺键断言本机 LiteLLM 回退必然为 $0。云 edge 镜像不纳入。 |
| `dc0c5ff5` / [#1016](https://github.com/xiufengsun/TokenTracker/pull/1016) | **建议同批小修**：Cursor CSV 保留有模型的 0-token/1-request 行及只有缓存 Token 的行 | 上游请求数夹具在当前 fork 复现 eventsAggregated=0（应为 1）；无模型且全零的对照通过。需同时改 CSV 入口与 incremental 门槛，不伪造 Token，保留账号级去重。 |
| `d6542abf` / [#1028](https://github.com/xiufengsun/TokenTracker/pull/1028) + `a3079685` / [#1037](https://github.com/xiufengsun/TokenTracker/pull/1037) | **建议同批小修**：TRAE CN 授权失败安全诊断、Windows junction 不可读不再静默当未安装 | 不把 401/403 称作“登录成功”，不输出凭证/原始服务端错误；保持现有显式 opt-in。用户主工具收益次于前述项，但符合保留全部采集器的要求；Windows 实机仍需另验。 |
| `0bb9ffd5` / [#1033](https://github.com/xiufengsun/TokenTracker/pull/1033) | **另批专项**：Claude 自定义后端来源追踪、官方额度不适用提示、未知费用 | 不仅是文案：新增 hook 字节范围来源账本、backend_usage 子集和 unknown/custom 不计入已知费用。fork WebDAV 白名单不承载该子集，fork-costs 冻结前的导出清洗也会丢字段；直接移植会使本地/远端费用语义脱节。需独立设计“不同步 endpoint origin、可同步必要费用状态”、旧历史不重标、缓存失效、个人版 hook 安装路径；当前主工具无直接共同收益，暂缓整体纳入。 |
| `f2fd7938` / [#1049](https://github.com/xiufengsun/TokenTracker/pull/1049) | **按使用需要专项接入**：新版 Cursor 加密本地 token 后改用浏览器连接 | #1029 的 Safe Storage/钥匙串解密已由 #1046 撤回，不能纳入那个中间方案。最终方案使用 Cursor 内部客户端 PKCE/poll 端点，非公开第三方 OAuth；上游本地 0600 token 文件须适配个人数据目录、本地认证与账号缓存，绝不进入 WebDAV。属于厂商授权，不是恢复 TokenTracker 官方账号；但新增授权界面/凭证生命周期，不为本轮核心统计修复扩大范围。 |
| `56c5f27c` / #1013；`d157a1f7` / #996、`cade07fd` / #993、`ab16dcde` / #994、`6fcb3bff` / #995 | **第二批按需**：Antigravity 免费账户配额、Gemini/Kiro/Copilot/Devin 最后成功额度缓存 | 有对应工具时有用；不直接改进 Codex/ZCode/DSH 的共同采集。缓存保持身份绑定/凭证代际/TTL/重置过期/stale 显示和认证失败直出；沿用 fork 隐藏厂商零查询契约，不能把缓存当实时额度。 |
| `06065f6c` / #1020、`9669388c` / #1035、`663cea94` / #1048、`094c53f2` / #1024 | **不优先**：官方账号/设备统一筛选、Factory/WorkBuddy 图标、Grok Bot 名称、额度卡样式 | fork 已有全部/本机/指定 WebDAV 设备共享筛选，不能引入 AccountView/官方云；纯图标与名称可后续顺手摘取，不单独推动版本。 |
| `cec3e164` / #1015、`cf888f41` / #1026、`1a41bec9` / #1036、`45bba935`；灵动岛调整/撤回、发布/文档/依赖版本提交 | **不纳入本轮** | DeepSeek 改动是云端 SQL 与本地分时口径对齐，本地计价此次无变更；DSH 采集器此次无新增修复。徽章、排行榜、checkout、灵动岛均已移除。sql.js/SCIP/pglite 开发依赖、图标库升级单独按使用路径评估，本轮未发现必须因此整体升级的安全证据。 |

验证边界：本轮仅评估和文档记录；上游测试文件提取到系统临时目录，src/dashboard/node_modules 链接当前仓库，在临时夹具上执行，未改变源码或真实数据。新增行为探针共 11 项：Codex 8 失败、ZCode 1 失败、Cursor 请求行 1 失败/全零占位对照 1 通过；失败用于确认当前缺口，不是已集成修复失败。当前仓库既有 `codex-observed-model-attribution`、`codex-session-revision`、`fork-zcode-metadata` 共 6 项通过。没有执行全量集成、构建、发布或实机验收。下一步建议先做 3 项高优先修复，附带 Grok 定价 + Cursor/TRAE 小修；Claude 与 Cursor 新授权另批评审。

## 2026-11-03 personal-v1.5.1 集成检查点

用户授权"按建议纳入并发布双系统新版本"后,按文件摘取/适配 upstream 至 `ce8bc2da3d341d3280a5a86a2525b185835f1410`(含发布后的 #1006 macOS 12 兼容修复;91457a45 之后的其余依赖更新仍不纳入)。本轮集成内容与 fork 适配边界:

| 上游改动 | 纳入方式与 fork 适配 |
|---|---|
| `5afb70b0`/#982 + `196eaf36`/#988 会话页性能 | 会话浏览器端点增加响应缓存(`fork-session-cache.js` 以文件身份(fork-history/webdav imports/journal/prefs/价格 revision)派生 key,TTL 60s、LRU 8 条/32MB 原始字节预算,gzip/brotli 惰性压缩副本);key 规范化剔除 `refresh`(刷新响应可被普通请求复用);`accept-encoding.js` 共享静态文件与 JSON 的 q 值协商,static-server 对可压缩资产缓存压缩体;dashboard 会话页默认 `include_buckets=0&include_model_detail=0` + 服务端日期范围/facets。未改回仅本机 sidecar:缓存 key 覆盖设备范围、导入视图、隐藏/别名、价格版本,incomplete(坏 sidecar/漏扫/部分同步)一律不落缓存。 |
| `e88027c6`/#970 隐藏厂商额度门控 | `usage-limits.js` hiddenSet 门控(无 fetch/无子进程/无凭证读取),`normalizeHiddenProviders` 归一化(未知 id 丢弃、只窄不宽);内存缓存按 hidden 集合分区,凭证替换代际失效保留;`hidden=<csv>` 参数仅接受本地认证请求(401 返回裸错误体,不携带 machine_id 等 fork 元数据)。fork 保留 WorkBuddy 双版本合并为一行的契约:AI 版本仅在显式 hidden 时发布 `{configured:false}` sentinel,正常失败路径不发布顶层 `workbuddyAi` 键(与上游拆分发布不同,测试双向锁定)。 |
| `1f9486e5`/#1005 + `ce8bc2da`/#1006 Mac 安静自启 | `LoginLaunchPresentationPolicy.swift` 纯函数策略 + 单元测试;SMAppService.mainApp 登录启动(无 launch Apple Event)保持安静,Finder/Dock 打开仍弹主窗口;`#available(macOS 13, *)` 守卫兼容 12.0 部署目标。 |
| `1782f9a2`/#984 + `9549cdda`/#968 缺价与仅请求数显示 | model-breakdown 线程化 `conversation_count`,`unpriced` 显式标识(不把未知价格当免费);UsageOverview 仅请求数来源行以 copy 键展示。 |
| `fc70e520`/#978 DeepSeek 余额卡 | `deepseek-limits.js`:DEEPSEEK_API_KEY 或应用保存的 Key,官方 balance 端点按货币展示余额/赠费,TTL 磁盘缓存带 key 指纹绑定,认证失败不走旧缓存;凭证不进 WebDAV。dashboard 卡片/设置与 LimitsSettingsStore 同步接入。 |
| `2af6ec08`/#975 Codex 速度档明细 | `computeRowTierCosts` + priority/ultrafast 子集列求和,pricing info 透出 `priority_multiplier`/`ultrafast_multiplier`;dashboard 速度档行展示 Standard/Fast/Ultrafast token 与估算费用,总量恒等、不将子集重复求和、与 fork 冻结历史估值一致(codex-tier-breakdown 测试锁定)。 |

未纳入(维持 11-03 评估):#964 ZCode 跨区域快照、#972 Windows 启动、#983/#986 账号切换、云/排行榜/遥测相关。验证:`npm test` 3823 通过/0 失败(新增 session-response-cache、session-browser-facets、usage-limits-visibility-gating、deepseek-limits、codex-tier-breakdown、accept-encoding、local-api-zero-token-visibility、LoginLaunchPresentationPolicyTests)、dashboard vitest 1320 通过、tsc strict、dashboard 构建、validate:copy/locale/ui-hardcode/guardrails/bot-versions/architecture 全绿。剩余风险:会话缓存收益与压缩 CPU 为实验室数据,未做真实数据量对照;Windows 实机验证归发布轮。

## 2026-11-03 只读评估检查点（未集成）

经代理 fetch upstream/origin：upstream/main `91457a45867536d9e12dc030cd9510792482ea4f`，相对上次 `a9ef316f` 新增 28 个提交。GitHub latest API 确认官方稳定版 `v1.5.4`（2026-11-03 10:55:17 Asia/Shanghai 发布）；main 还有发布后的依赖更新。个人版当前 HEAD/origin 发布分支均为 `687f76f2a8499fd00d42359619be06ec11bbd598`，产品 1.5.0。本轮仅读源码/提交/发布元数据与更新文档，不改应用、不集成、不构建、不发布。（后续：用户授权后,同日完成集成,见上检查点。）

| 提交 / PR | 评估 | 适配边界 |
|---|---|---|
| `5afb70b0` / #982 + `196eaf36` / #988 | 优先：会话 API 响应/sidecar 缓存、资源压缩、列表精简字段、服务端范围与 facets、recheck 增量刷新及坏 sidecar/漏扫重试 | 当前 fork 会话端点使用 fork-view.sessions，不能改回仅本机 sidecar；缓存须覆盖设备范围、导入视图/本地 journal、隐藏/别名、价格版本与不完整状态。保留源删历史与远端无恢复命令。压缩要复用缓存并测 CPU，不用上游性能数字冒充个人版实测。 |
| `e88027c6` / #970 | 优先：隐藏厂商不再发额度请求/启动查询子进程/读取凭证 | 仅额度查询门控，不影响所有工具的用量采集；网页/原生设置、订阅展示例外、缓存分区/在途失效与本地认证一并适配。 |
| `1f9486e5` / #1005 | 建议：SMAppService 开机登录启动保持安静 | fork 仍使用旧 currentAppleEvent 判定，存在同样条件；保留 Finder/Dock 主动打开及 reopen 行为，不引入新后台服务。 |
| `fc70e520` / #978 | 功能建议：DeepSeek 官方预付余额卡 | 上游只读取 DEEPSEEK_API_KEY 或应用保存的 Key，未自动取 Harness 凭证。需要用户单独配置，按货币展示余额/缓存时间、认证失败不冒用旧账号；不是实际消费账单。凭证不进入 WebDAV。 |
| `2af6ec08` / #975 | 功能按需：Codex Standard/Fast/Ultrafast 分档 Token 和估算费用 | 当前计价已处理 priority/ultrafast premium；这次主要是可解释展示，不能宣称修复了当前漏计费用。保持总量恒等及 fork 冻结估值/报表口径，不将子集重复求和。 |
| `1782f9a2` / #984 + `9549cdda` / #968 | 建议顺带：模型缺价标识、只有请求数的来源仍显示 | 不将未知价格显示成免费；不编造未提供的 Token；账号级去重与当前设备范围仍保留。 |
| `904bc4d0` / #964 | 暂不原样采纳：ZCode 跨区域日志快照持久化 | 依赖此前尚未纳入的 #939/#942/#950；新 log-snapshot 分区明确无 login 身份和硬 TTL，仅信息展示。fork 已有外层账号隔离缓存，需先设计账户/区域/陈旧度边界，避免叠加缓存或换号展示旧信息。 |
| `f837be28` / #954、`a30a1556` / #985、`4805c9f8` / #991、`b259723f` / #1003、`a626e8b4` / #957、`6b676306` / #976 | 按对应工具实际使用再评估：WorkBuddy/Cursor/Kimi/Grok 离线缓存、Qoder 明细、WorkBuddy 到期信息 | 不是当前 Codex/ZCode/DSH 的共同瓶颈；缓存需按凭证身份隔离，不能把 stale 当实时。 |
| `2e89e6f6` / #972 | Qoder fresh-cache 来源修复可专项摘取；Windows 启动部分先不原样纳入 | fork 个人模式已跳过 cmdInit/runtime repair，官方首次 init 阻塞监听的触发路径不同；当前 Windows 仍为 20 秒启动预算，若实测慢启动再针对实际流程调整，不能只将其改为 90 秒就声称修复。 |
| `76abf261` / #983、`17ac6226` / #986 | 不照搬官方账号/本机切换 | 个人版已经有全部/本机/指定 WebDAV 设备范围，账号级来源另有去重；可评估纯提示，不恢复官方账号视图。 |
| `cf4e113c` / #971、`7acee565` / #973、`c1a46aef` / #967、`3e4aa1fb` / #997、`41b881bb` / #999、版本提交、`91a65ca4` / #969 | 不作为本轮重点：已删除服务状态页/官方云/付款运维，或轻微图标与发布元数据 | 不恢复已退出路径的页面/商业功能。 |
| `91457a45` / #1000 + `f74cc242` / #1002 | 依赖升级单独按使用路径评估 | 不恢复 PostHog/Sentry React 等已删依赖；wa-sqlite/路由/样式等升级需回归。本轮未核实存在紧急安全漏洞，不将普通版本升级说成必修安全更新。 |

下一步建议分两组：先移植会话性能、额度查询门控、Mac 安静自启及轻量数据展示修复；DeepSeek 余额/Codex 速度档作为可选功能组。以上是静态评估，尚无个人版性能对照或集成回归结论，等待用户决定范围。

## 2026-10-31 personal-v1.5.0 实施检查点

经代理 fetch upstream/main 仍为 `a9ef316fbe58cf594dbefa7cdbfd5f71cfa212f1`,与上一检查点一致,无新增需要摘取的采集/计价/安全修复。本轮实施:
- 按文件摘取 `0258ac0b` 的 Codex ledger/session 一致性修复(reset sentinel 谓词移入 codex-usage-record.js 共享;session-analytics 仅使 Codex 摘要缓存失效,新增 codex_usage_version 元数据;observed 模型归属策略进入 hourly cursor)。
- fork 独立实现(非上游内容):fork-journal 增量存储、WebDAV 差异 seg+发布基线、共享快照读取与 /api/fork/report 聚合、失败退避分离与上传瞬时重试、凭证存在性缓存。origin/main 上的 5 个 CI 探测提交(4a10250f..c54ac652)不纳入发布分支。

## 2026-10-31 常驻性能与同步请求时限检查点

经代理 fetch upstream/main 至 `e28c90dd`（完整 SHA 见构建/发布证据）；相对 `2ea40108` 的 #932/#933/#935 均为官网徽标与链接，不涉及本轮 SQLite/历史构建/WebDAV 超时，不采纳。origin 分支新增的 `10a0995a`、`beb600c9`、`799038a2` 构建修复已快进复用，保留既有发布历史；本轮在 Mac 本地双平台构建，不发起或修改 Actions。

性能适配放在独立 `fork-zcode-metadata.js` 与 `fork-session-worker.js`：复用上游 ZCode/OpenCode 读取、归一化、去重与历史分界，仅减少 SQL 载荷、显式 opt-in Node 只读读取和扫描调度；Harness 缓存仅保存统计元数据。rollout.js 只透传查询适配选项，其他 provider 默认 SQLite 路径不变。WebDAV 请求默认 180 秒并统一正文错误分类，不更改字段白名单或导入去重。

## 2026-10-30 Windows → macOS 构建修复检查点

本轮开始已 `git fetch upstream`，最新仍为 `2ea4010899cc6681670110f2691c07fd7bbf8ce6`，与下节记录一致。本轮不集成统计/额度变更，仅修个人构建链。`scripts/build-personal-macos.py` 增加宿主/SDK 前检、完整准备入口与可恢复的校验下载；个人 workflow 使用受支持 macos-15 arm64。旧 `ClawdCompanionView.swift` 的 macOS26 glassEffect 分支移除，统一沿用已有 material fallback，避免 SDK15 编译未知 API；不恢复宠物入口。实际 GitHub Swift Release/DMG 签名及下载哈希验证通过，证据见 STATUS 与 macos-build-repair-2026-10-30.json。官方后台/发布 workflow 继续禁用。

## 2026-10-30 个人报表与同步提示修复检查点

经代理 fetch 核对 upstream/main 为 `2ea4010899cc6681670110f2691c07fd7bbf8ce6`。相对 f80ed15a 新增 #924 官网徽标、#930 Devin/Factory 状态卡、#923 Qoder 附加额度与空窗口、#928 WorkBuddy CN/AI 额度分开。均不提供本轮个人报表或同步状态刷新修复；本轮不混入，额度适配留待专项回归后纳入，官网营销不采纳。

报表只读复用现有本地汇总/日/模型/项目与 WebDAV 设备接口，不改采集器、去重或定价。同步只调整状态刷新、失败事实与部分成功展示；双设备/幂等/历史保留继续回归。不恢复任何官方账号、云或遥测。

## 2026-10-29 已授权集成：personal-v1.4.18

本轮再次经代理 fetch，upstream/main 仍为 `f80ed15a0976f076a3f41ccdd9a202ac7d09d409`。用户明确要求按建议集成并发布双平台，原只读评估转为本轮实施范围：

- 分项复用 `061a73a58a3bbce5ba16bbe8c6774d102f9685eb`：网页/原生 ZCode 空重置权益区和零数量条目隐藏，网页真正返回 null 以恢复无数据占位；保留 fork 本地化失败提示与按账号隔离的缓存。
- 分项复用 `c30d1e3b13b92b5681265076c5ad26fbf4e9d01f` 的 qoder-limits.js 和全部新增回归：新版 Qoder Desktop 目录、main.log 元数据额度扫描、有界尾读、过期拒绝和失败/空扫描缓存；未带入官网营销、官方版本和发布流程，不改 Token 采集及同步身份。
- 仅将实际使用的 Undici 精确升级为 8.12.3，根锁文件变更仅此包及个人版版本号；不整体复制上游锁文件。网络/代理/WebDAV 回归须通过后分发。wa-sqlite 此次仅 PowerSync core extension 更新，个人版未使用该扩展能力；lucide/postcss 当前收益有限，均保留原版本。不恢复 Sentry React/PostHog 或遥测入口。
- Node 全量 3722（3705 通过、17 跳过、0 失败），Dashboard 146 文件/1276 项通过，定向 Qoder 34/额度面板 59 项通过；类型/全部项目校验通过。随后 Node 22 网络/代理/WebDAV、Qoder、历史及解压 105 项通过；本地完整双平台构建、Mac 签名/镜像和包内运行时冒烟通过。验证层级及 Windows 实机/安装器解包工具限制见本轮 STATUS 与 evidence。


## 2026-10-29 只读评估记录（历史，随后已授权集成）

首次 fetch 遇到 SSL 连接失败，显式使用仓库代理和 HTTP/1.1 重试成功；官方 API 同时核对 main 为 `f80ed15a0976f076a3f41ccdd9a202ac7d09d409`（v1.5.1）。相对上次 c30d1e3b 新增三个提交：

- `040d3b2c` / #908：wa-sqlite 2.0.7→2.0.8、undici 8.12.2→8.12.3，锁文件更新 Sentry Node。依赖官方发布说明：wa-sqlite 仅更新 PowerSync SQLite core extension；undici 修复 HTTP/2 超时后无响应连接替换及排队请求 async context，不能据此保证个人版 WebDAV 更快。后续仅选择实际使用的依赖更新并回归代理/联网和 TRAE 读取。
- `f2fa8654` / #910：lucide-react 1.59→1.61、postcss 8.5.30→8.5.31，另有官方遥测依赖 Sentry React/PostHog 更新。PostCSS 为源码映射修复，图标库升级不是当前必需；个人版不重新引入遥测依赖，不整抄官方锁文件。
- `f80ed15a`：官方版本发布元数据，无新增运行时功能，不跟随改个人版本/更新渠道。

此前待适配的 #919 ZCode 零权益/空分区隐藏（需保留 fork 可恢复错误）最贴近用户；#921 Qoder Desktop 0.4.x 额度兼容有助于保留全部工具支持，直接收益取决于是否使用 Qoder。官方 SEO/目录验证改动仍不适用。

本轮只有审查记录，未合并/cherry-pick，未改应用源码、依赖、版本、安装或发布；用户明确要求先汇报并等待决定，全部采纳建议尚未执行。


## 最新检查点：2026-10-29 两处界面精简

经代理 `git fetch upstream` 到 `c30d1e3b13b92b5681265076c5ad26fbf4e9d01f`，相对上轮 `f15b3f64` 已核对新增提交：

- `061a73a5`：ZCode 重置权益过滤零数量条目及空分区；涉及额度面板，未包含本轮付款提示条/菜单栏前缀图标的对应修改，留待单独适配。
- `c30d1e3b`：Qoder Desktop 0.4.x 数据目录和 main.log 额度读取兼容（有界倒序扫描、过期快照及失败/空扫描缓存）；列为后续额度兼容适配项，本轮仅按用户要求改展示，不夹带该读取行为变化。
- 其余新增提交为官方站点 SEO、目录验证和 README 徽标，不采纳。

本轮只修改 fork 的付款提示展示与 macOS 菜单栏图片组合，不改采集、去重、存储、价格或厂商查询。不合并上游发布/营销文件。


## 最新检查点：2026-10-28 Windows 轮（泄漏修复发布前核对）

经代理 fetch 到 `f15b3f643a2df5119724cc77f797ac9aa0cb2052`（#911）。相对上一检查点 `b2c2eb85` 仅新增此一个主线提交：`fix(dashboard): reject partial community metrics cache`，只改 `dashboard/src/hooks/use-community-stats.js` 及其测试。该 hook 在 fork 运行路径中已无存活调用方（引用它的 LeaderboardPage / MarketingLanding 均已移出路由，文件按依赖清理原则保留为死代码），**不采纳**，后续若恢复任何社区统计入口再重新评估。

# 上一检查点：2026-10-28 第二次 ZCode 接续审查

经代理 fetch 到 `b2c2eb8545cee15d517f4fd6e783191c2ba30117`。

- 采纳 `e20958ce`（#902/#888）：原生 ZCode 重置权益倒计时条、网页折叠区、同到期批次提示、五语文案及测试；保留 fork 的可恢复错误提示，折叠时也可见。
- `74254ace` 是 #899 官方账号视图测试，`7dedbeba` 是排行榜修复；相关功能已移除，不采纳。版本发布提交不合入。
- 已审查 `64bbaa5d`（#900）DSH 会话分析。新上游将 `session-<id>` 归一为 `<id>`；fork 已保存并跨设备导出旧身份，直接替换会改变 session_hash，导致新扫描与旧历史重复保留。因此暂缓整体移植，须先设计可恢复的旧身份/远端快照迁移；保留现有 fork-dsh-sessions 对上游解码器的复用。试验夹具通过不代替迁移验收，本轮未改采集、去重和会话存储。
- 独立修复：选择项仅提交字段补丁；设备卡片与下拉共用页面状态、项目请求补 device_id；轮询/文件变化/重启按持久化 last_attempt_at 统一节流；ZCode 缓存按本机账号/套餐/团队指纹隔离，不保存凭证。不恢复官方云功能。

> 记录与上游 [xiufengsun/TokenTracker](https://github.com/xiufengsun/TokenTracker) 的关系：已检查/已合入 SHA、采纳决策、本 fork 各行为的改动位置。
> 每次 fetch upstream、合并、cherry-pick、或大改动落盘后更新本文件。

## 1. 基线记录

| 项目 | SHA | 日期 | 说明 |
|---|---|---|---|
| fork origin/main（克隆时） | `905a54e89b8bf42b0dd19bcd0bfb40d3fca92e3d` | 2026-10-25 | fix(pricing): Kimi K3.1 Pro rates (#875) |
| upstream/main 首次检查 | `b7ae26604241b5dcdbe86fd0c7901e3f4d0d3aeb` | 2026-10-26 | fix(windows): dedicated OAuth login window (#882) |
| 共同基线（merge-base） | `905a54e8` | — | fork 零独有提交 |
| **本 fork 工作基线** | `b7ae2660` | 2026-10-26 | 本地 main 已快进至 upstream HEAD（fork 改动开始前对齐，避免日后冲突） |
| 上次核对时间 | `9dc925d8`（完整 SHA 见末尾） | 2026-10-27 | 经代理再次 fetch；已分项采纳统计、价格和原生修复，未合并发布版本 |
| 出货线已对齐到的 upstream/main | `c9e59b63` | 2026-12-18 | personal-v1.5.20（草稿）以内容对齐方式带入 `2febc51c..c9e59b63`，非 merge |
| 最近核对 upstream/main | `c4dab8866a60cf341f0cef43bb9f5c86e4c87509`（官方 v1.5.62 之后） | 2026-12-21 | 经代理 fetch 成功；只读评估，未集成，逐项结论见本文件同日条目 |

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

## 3. Fork 改动地图（2026-10-27）

| 范围 | 当前入口与差异 | 验证 |
|---|---|---|
| CLI / 官方外发断开 | 既有 sync/serve/local-api 云切除保留；无遥测初始化 | Node 回归、生产页面网络检查 |
| 个人身份 | bin/personal.js；tracker-paths/local-api/session-analytics/machine-id/proxy-env；原生标识、scheme、Windows mutex/pipe/安装器 | 隔离 CLI 实际启动，不改旧配置 |
| 后台同步 | webdav/scheduler.js、client.js、credential-store.js；共享实例+进程锁，变更防抖/退避；serve 内生命周期 | 双进程 HTTP 故障及幂等测试 |
| 数据导入 | sync-store/importer.js，校验/白名单/同版本冲突；每 kind 单 JSON 原子提交行+高水位，兼容旧 JSONL | 截断、冲突、回退、备份、写失败 |
| 读取层 / 历史 | fork-store.js / fork-view.js / fork-dsh-sessions.js；local-api 小范围接入，原生范围头；自己远端恢复视图，旧手动导入可共存 | 实际 local-api + 独立进程重启 |
| 项目 / 隐藏 / 支出 | fork-prefs.js；稳定事件 ID + Lamport 序号；session UI 与 ForkSyncPage | 跨设备合并/拆分/隐藏/付款去重 |
| 估值 / 价格 | fork-costs.js；pricing/index.js 新 reload/自定义规则与版本；litellm-fetcher 的 TTL=0 修复及获取时间 | 同进程刷新、离线缓存、历史依据 |
| 元数据备份 | fork-backup.js / /api/fork/backup；浏览器及原生本地导出桥 | 白名单、自身/其他设备恢复、保留现有行 |
| 网页精简 | App、Sidebar、SettingsPage；移除官方 SDK/遥测依赖、云预加载、实验卡 | Dashboard 全量、UI 冒烟、生产构建 |
| 原生精简 | 两端 OAuth 注册/深链/宠物入口断开；Widget target 排除；个人 GitHub 更新渠道（默认自动更新关闭） | CLT 完整 Swift 构建、Windows 自包含 publish、安装器编译；实机层级见 STATUS |

热点统计引擎保留：rollout.js 复用原解析器，增加既有项目解析导出、归档读取诊断与上游 Qoder 格式兼容；sync.js 接入长期明细与首次后台归档回填；session-analytics.js 导出已有 fragment merge，并保留 fork 已保存的会话费用依据；pricing 保留上游匹配、Token 归一化、长上下文/速度/DeepSeek 规则。未重写采集器。

原生代码已有改动不等于实机通过，详细层级见 STATUS.md / ACCEPTANCE.md。历史未接通功能的“计划中”旧地图已移除，避免继续误判。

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

- **serve 内存价格表不自动刷新**：`ensurePricingLoaded` 仅加载一次（`state.loaded` 门控），磁盘缓存更新后常驻进程不感知。上游现状；本轮通过 reload 和 TTL=0 修复，并完成同进程回归。
- **session sidecar 不保留已删除源文件的会话**：sidecar 按发现文件整体重建（5min TTL）。上游现状；fork 的 fork-history 长期明细存储已解决，源删除与重启已回归。
- **queue.jsonl 桶行对"源删除"保留**（append-only 无例行删除，修复有 GUARD）——上游 0.26.3 曾因误清 Claude jsonl 丢 21.7 亿 token 后回滚（sync.js:255-268 注释）。fork 同样不得引入此类清理。
- **`project.queue.jsonl` 无 model 列**——项目视图按 source 聚合不含模型分解，上游现状，fork 同步格式如实沿用（不扩列，避免重写上游聚合）。
- 上游云的 `cloud-usage-reset`（清空设备用量整队列重放）语义与 fork"历史保留"原则冲突——fork 不移植该行为。

## 2026-10-26 接续核对

- 工作区开始时 main / `bc5ad2f0d8e65aebebd223183a5115d27c0c53c4`，无未提交修改。
- 经仓库代理成功 `git fetch upstream`；最新 `8d32a956181bf52fae449c89b8f6520253566283`，相对已检查 `b7ae2660` 仅版本发布 #884。无采集/计价/安全修复需要摘取；暂不整合官方发布版本，保持本地版本三处一致。
- 发现旧地图把尚未移除的 dashboard/native 写为已移除，事实以 ACCEPTANCE.md 为准。

## 2026-10-27 复核

- 跨夜继续工作后再次经仓库代理 `git fetch upstream` 成功。HEAD 仍为 `8d32a956181bf52fae449c89b8f6520253566283`，与前次一致。
- 相对工作基线 `b7ae2660` 只有 #884 发布版本提交；不合并官方发布流程或改动个人版版本。
- 本轮修复上游当前没有对应新提交：常驻价格刷新及 TTL=0、长期会话保留为 fork 独立适配。回归包括连续两次采集、重启、源删除、自己的远端恢复。

## 2026-10-27 ZCode 接续审核后复核

- fetch 到 `9dc925d89e7c526c9d5831b689a8bac427e7d8ea`，本轮固定此检查点，不跟随发布流程。
- 采纳 `2f19cd46` 的 rollout Qoder 格式兼容及针对性回归：credits-only 活动、子代理归属、格式漂移；不抄版本号修改。
- 采纳 `d04b9132` 的旧手动传输与会话筛选 Ultrafast 字段修复及测试；WebDAV 白名单原已保留相关数值字段。
- 采纳 `2e774e82` 的本地 GPT-6.1 Terra 定价和匹配修复，仅引入本地测试，不接回云函数。已对照 [官方模型页](https://developers.openai.com/api/docs/models/gpt-6.1-terra) 与 [官方价格页](https://developers.openai.com/api/docs/pricing) 核对标准价和速度/长上下文规则。
- 采纳 `8b49cd2b` 的 macOS ZCode Reset Credits / Start Plan 模型、文案和面板及测试源；没有恢复官方 TokenTracker 账号功能。
- 暂不采纳 `9f09f6e8`、`e212fd26` 的额外会话骨架/列布局，避免本轮审计夹带页面结构变化；可在后续 UI 任务单独评估。`9dc925d8` 仅发布提交，不采纳。
- 新增 fork 修复：归档回填在 soft-skip 后继续重试；open/stat 失败进入本地诊断台账，台账原子写入。复现从 165 Token 卡住 → 修复后后台恢复 465，连续采集幂等及源缺失保史按相关测试验证。

- 解锁后原生验收修复：菜单栏指标设置退出已移除的小组件页，直接使用官方 SettingsRow/Select 和既有指标归一化；退出时对自有 Node 显式 SIGTERM 并限时等待，最终 DMG 复验宿主/子进程/端口均结束。再次 fetch 仍为上述 SHA。

- 2026-10-27 本机重复图标清理前再次 fetch：upstream/main 仍为 9dc925d89e7c526c9d5831b689a8bac427e7d8ea，无新增主线提交。本轮仅调整构建目录/临时产物清理和对应校验路径，不改采集或已发布二进制。

## 2026-10-28 接续交付

本轮开始再次 fetch，upstream/main 仍为 `9dc925d89e7c526c9d5831b689a8bac427e7d8ea`，没有新主线修复需要移植。复用上游 DeviceUsageCard、菜单栏指标和原生下载/安装流程，增加独立 PersonalUpdateChannel / PersonalUpdateInstaller。首页设备分布此前读取旧手动导入通道而没有接 WebDAV，本轮经 fork-view/local-api 的独立 device-usage 适配恢复。没有改采集器、去重和迁移。

用户明确要求应用内更新后恢复自己的发布渠道：仅 CYRYGBG/TokenTracker、personal-vX.Y.Z 稳定标签、精确资产和必须的 SHA-256。macOS 替换前检查个人 bundle 身份/版本/签名；Windows 复用既有安装 GUID，校验失败不启动安装器。状态栏 Codex/Claude 五小时指标可在未取得额度时配置，不再因可用性筛选而找不到入口。


## 2026-10-28 状态栏故障前核对

再次 fetch 到 upstream/main 0c279d967169232b0cc92d7f170c290f5ebe710a。相对 9dc925d8 仅 #899：让官方账号云视图慢请求在后台完成并填充缓存。个人版已移除官方账号云读取路径，本轮不采纳，未涉及采集/定价/迁移修复。当前故障为 fork 移除账号接口后遗漏修改 macOS 健康检查，已在独立 LocalServerHealth 及 APIClient 最小接线修复，不恢复官方端点。


## 2026-10-28 ZCode 面板修复前核对

再次 fetch，upstream/main 前进到 `4cf3e212`（v1.4.15 发布提交）。相对上次记录 `0c279d96` 新增两项：

- `34397349` fix(limits): Grok 配额池跟随剩余模式（#904，#885 维护者跟进）——上一轮会话已在本工作树独立实现同一修复（provider-specs、web 面板、Swift 视图、五语文案 `limits.grok.shares_are_used`），本轮与上游逐文件比对：实现与文案键**逐字一致**，差异仅为 fork 有意保留的增量（离线提示去官方 CLI 引用、ZCode 重置权益文案、设置页个人版措辞）。无需再合并；后续合并该区域冲突时应以双方同源为准。工作树遗留的一处 `limitRow(productPool:)` 旧签名调用（Start-plan 授权区块）本轮已按上游清理。
- `4cf3e212` 仅 v1.4.15 发布提交，不采纳。

`0c279d96`（#899 官方账号云视图后台完成）维持上轮"不采纳"结论：fork 已无该代码路径。

本轮新增 fork 修复：ZCode 限额磁盘缓存兜底（`zcode-usage-limits-cache.json`，trackerDir 优先同 OpenCode Go）——ZCode 配额端点瞬时失败不再使整个分区从状态栏消失，改为显示上次成功数据并带 `stale` 标记；Swift `ZcodeLimits` 解码 `stale`/`cached_at` 并如 Codex 一样透传数据年龄。未动采集器、去重与迁移。

## 2026-11-21 personal-v1.5.7 发布检查点

本轮无上游集成（session-sync 为 fork 独立功能）。发布前经代理确认无需摘取的上游新修复参与本版；upstream 跟踪状态不变（上次检查点 2026-11-19，`3f728610`）。改动地图新增：`src/lib/session-sync/*`（对话同步独立模块）、local-api `/api/session-sync/*` 路由、sync.js zcode 读取过滤、webdav/client.js getBinary、dashboard 会话页同步视图。发布事实见 STATUS 同日条目。

## 2026-11-21 personal-v1.5.8 热修复检查点

无上游内容（fork 自身 UI 缺陷修复：对话同步面板不再回放持久化旧任务的错误）。upstream 跟踪状态不变。

## 2026-11-21 personal-v1.5.9 检查点

无上游内容（fork 自身：session-sync 本地使用日志）。upstream 跟踪状态不变。

## 2026-11-23 personal-v1.5.12 热修复检查点

无上游内容（fork 自身：1.5.11 DashboardPage todayKey TDZ 崩溃热修复 + lint/回归测试加固）。upstream 跟踪状态不变（上次检查点 2026-11-23 v1.5.25 集成轮）。改动地图新增：`dashboard/src/pages/DashboardPage.render.test.jsx`（首个 DashboardPage 渲染回归测试）；`dashboard/.eslintrc.cjs` 启用 no-use-before-define 并接入 ci:local。
