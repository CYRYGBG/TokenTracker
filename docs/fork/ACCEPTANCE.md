# 个人同步版验收矩阵

## 2026-10-28 用户实测事实补充

用户在接续会话明确反馈：Windows 已在前一晚安装测试，Mac 已出现同步过来的 Windows 记录。因此真实 Windows 安装与跨设备基础同步已有用户实测证据；下文历史“全部未验证”表述不能覆盖该事实。尚未逐项验证的本轮 Windows 升级/托盘/关窗后台/DPAPI 故障恢复，以及项目/会话/隐藏的全链路一致性仍保持原边界，不用构建或 Wine 代替。

更新时间：2026-10-27。接手基线 `main` / `bc5ad2f0`，当时工作区干净。本轮改动保留在工作区，没有推送、发布或覆盖安装。历史成功声明不作为本轮证据。

**验证通过**仅限列出的自动化/浏览器范围；**需外部条件验证**不能由语法解析或网页构建替代。

## 当前环境验证

| 需求 | 代码入口 | 验证方式 | 当前状态、证据和剩余 |
|---|---|---|---|
| 上游变化先核对 | `UPSTREAM.md` | 只读 fetch + 提交比较 | 验证通过：2026-10-27 fetch 到 `9dc925d89e7c526c9d5831b689a8bac427e7d8ea`；分项采纳 Qoder、Ultrafast、本地定价和 ZCode 原生额度修复，见 UPSTREAM.md |
| 全工具采集/归一化/去重 | `rollout.js`、`sync.js`、`pricing/` | Node 25 与嵌入式 Node 22 完整回归，保留统计测试 | 验证通过（夹具）：两轮均 3700 项，3683 通过、17 跳过；见 local/runtime-verification.json；没有逐工具真实账单核对 |
| 连续扫描、源删除、重启后保留 | `fork-view.js`、`fork-dsh-sessions.js` | DSH 日志夹具；两进程删源和重启 | 验证通过：`fork-prefs-pricing.test.js`、`fork-end-to-end.test.js`；未采集数据不会补造 |
| 桶/项目/会话/偏好双向链路 | `webdav/scheduler.js`、`sync-store/`、`local-api.js` | 两个 HOME、两个 Node 进程、真实 HTTP WebDAV 和 API | 验证通过：`fork-end-to-end.test.js`，导入文件实际被读取；不是坚果云或真实双机 |
| 重复/旧版本/版本冲突/原子导入 | `sync-store/importer.js`、`fork-store.js` | 重复周期、校验/身份/版本冲突、写失败 | 验证通过：不重复累计；缺前序或内容冲突不提交，失败保留历史 |
| 设备及备份恢复 | `scheduler.js`、`fork-backup.js`、`fork-view.js` | 删除临时状态、恢复、两次同步、重启；同总量模型修正 | 验证通过：自身恢复可经 API 读取；旧备份只补缺；导入不作为本机回传 |
| 离线/认证/限流/服务错误 | `webdav/client.js`、`scheduler.js` | 401、429 Retry-After、503、截断、损坏文件、篡改 | 验证通过：暂停/退避、部分失败可见，恢复后收敛；真实网络条件待验 |
| 变化触发和后台调度 | `serve.js`、`scheduler.js` | 调度回归、零变化请求检查、代码核对 | 验证通过（服务层）：30 秒防抖、5 分钟轮询，不依赖页面挂载；原生生命周期另列 |
| 项目归并/区分/拆分 | `privacy.js`、`fork-prefs.js` | 跨路径同 Git、同名不同仓库、非 Git、别名夹具 | 验证通过：仓库身份区分，非 Git 使用设备及路径哈希；别名保留来源 |
| 明细与设备范围 | `fork-view.js`、会话 API/UI | API 三范围、项目/会话/模型数据、生产页面 | 验证通过（API/网页）：远端无本地路径/恢复命令；原生面板待验 |
| 隐藏/取消隐藏不扣汇总 | `fork-prefs.js`、会话 API/UI | 双端隐藏/取消、显示隐藏项、重启、总量比较 | 验证通过：Lamport 事件收敛，列表筛选在汇总后执行 |
| 同进程价格刷新/离线回退 | `pricing/index.js`、`litellm-fetcher.js` | 两版价格、负缓存、离线获取时间回归 | 验证通过：来源/内容版本/获取时间可查，TTL=0 真正刷新 |
| 自定义价和历史估值 | `fork-costs.js`、`fork-prefs.js`、`fork-price-fixes.js` | 来源+模型、价格更新、跨设备合计、显式重估 | 验证通过：汇总和会话总费用保留首次观察依据；不是历史当时价格或账单；细分仍按上游能力。1.5.21 起，首次估算时模型没有价格、或落在纠正清单里（GLM-5.4、GLM-5.3-FlashX 曾套用旧档价格）的记录各重估一次，其余不动，见下方 1.5.21 一节 |
| 订阅/API消费/充值分开 | `fork-prefs.js`、`ForkSyncPage.jsx` | 双端 ID/编辑/去重/多货币；生产页面保存编辑重载 | 验证通过：充值不计支出，估值不加入支出；自动账单对账未实现且不宣称存在 |
| 官方功能退出运行入口 | `App.jsx`、sidebar、native bridge、两端菜单、Vite | 路由回归、构建、入口核对、浏览器联网 | 验证通过（自动化/网页）：无登录阻断和官方外发，旧路由回本地；原生实机另列；历史未引用源码和发布脚本保留 |
| API 防护和同步隐私 | `local-auth.js`、`privacy.js`、`fork-backup.js` | 安全回归、正文/路径/凭证 URL/嵌套恶意字段 | 验证通过：白名单；HTTPS（环回测试例外）；凭据不随重定向外发；不引入内容加密 |
| 备份/恢复与写失败 | `fork-backup.js`、`fork-store.js`、原生导出桥 | 隐私/补缺/幂等/原子写失败；浏览器下载恢复 | 验证通过：64 MB 上限，无密码；已有记录保留；真实 OS 凭证另列 |
| 旧手动导入共存 | `local-usage-transfer.js`、`fork-view.js` | 既有导入和读取回归 | 验证通过：同设备 WebDAV 优先避免重复；旧桶备份没有会话明细 |
| 个人身份/数据隔离 | `bin/personal.js`、`tracker-paths.js`、`fork-edition.js`、`fork-keychain-refusal.js`、两端配置 | 真实 CLI 临时 HOME 启动、旧配置哨兵、退出；逐模块路径探针（两种模式各一次，子进程）；打包产物的 CLI 冒烟 | 1.5.22 之前这项写得过满：个人版的额度缓存、Claude 分类缓存等约二十类文件仍写进官方目录 `~/.tokentracker`，原生端还有七处读官方目录。1.5.22 起全部经 `trackerRootDirName()` 解析，由 `fork-official-root-guard`、`fork-native-paths`、`fork-personal-paths` 三个测试守着；兼容模式（未设开关）路径与原来逐字相同。未迁移、未删除官方目录里已有的文件；Windows 原生端的目录名改动未经实机验证 |
| 网页主要流程 | `scripts/fork-ui-smoke.cjs` | 生产 assets + 真实 local-api + 测试 WebDAV | 验证通过：`evidence/ui-check.json` 和四张截图；设置/同步、支出编辑重载、备份恢复、远端会话与明细、隐藏/取消及三个范围，零页面错误/外部请求 |
| 前端回归/类型/校验/构建 | `scripts/fork-verify-local.cjs` | 全量套件和逐项校验 | 144 文件/1256 项；类型、copy、locale、guardrails、versions、UI hardcode、bot frames 和构建结果见 `evidence/local-verification.json` |

## 构建与外部条件

| 需求 | 代码/步骤 | 当前状态 | 证据与准确限制 |
|---|---|---|---|
| macOS 工程和 Swift 语法 | XcodeGen + icon patch、Swift parser | 验证通过 | Widget target 已移除；语法解析不做完整类型检查 |
| EmbeddedServer arm64 | `TokenTrackerBar/scripts/bundle-node.sh --arch arm64` | 验证通过 | `evidence/artifacts.json` 记录 Node 22.22.2、源码和资源哈希一致性及隔离启动/退出；不是 `.app` |
| macOS app 完整编译/签名/运行 | build-personal-macos.py | 编译、签名、只读卷启动验证通过 | CLT 完整 Release 构建；最终 DMG 原生页面、关窗驻留、重开和正常退出通过；未公证，未覆盖安装 |
| Windows 原生完整构建 | `TokenTrackerWin.csproj` | 构建通过 | .NET 8 + WindowsDesktop targets，自包含 win-x64 publish；ISCC 安装器通过；Wine 运行时检查不等于 Windows 实机 |
| 原生范围/菜单/生命周期 | 两端 ServerManager/面板/菜单 | macOS 部分实测通过 | 最终 DMG 设置桥/指标保存/关窗驻留/重开/菜单退出及自有 Node 清理通过；唤醒、开机启动、Windows 实机仍待验证 |
| Keychain / DPAPI | `webdav/credential-store.js` | macOS Keychain 实测通过；DPAPI 待验 | 真实 Keychain 临时测试凭据写入/读取、URL 隔离及删除后不可读通过；未用真实网盘凭据，Windows DPAPI 需实机 |
| 真实坚果云 HTTPS | 应用 `/devices` 设置 | 需外部条件验证 | 需在应用内安全配置；协议夹具不能证明坚果云兼容性 |
| 真实 Mac↔Windows 双机 | README 双机步骤 | 需外部条件验证 | 需第二台设备及两端原生产物；不复制原始对话目录 |

新增归档错误后恢复、权限错误诊断、旧包不一致与源码重建的复核见 ZCODE_REVIEW.md。当前安装产物仅使用 dist/reviewed/，旧 dist/personal/ 不作为修复版。

原生检查结果另见 `evidence/native-checks.json`。没有创建额外后台服务/定时任务，未覆盖安装、清理或重置真实历史。首次原生隔离验证发现 HOME 覆盖后已退出修复；ZCode 此前可能误停实例的操作见 ZCODE_REVIEW.md。跨夜休眠导致超时/取消的旧日志已废弃为通过证据；本表引用随后限制并发完整运行的结果。

2026-10-27 解锁后补验：真实 macOS Keychain 的临时测试凭据写入/读取、URL 隔离和清理通过，见 `evidence/keychain-check.json`；DPAPI 未实测。原生设置的小组件死链与退出残留已修复并重建最终包，见 `native-checks.json` 与 `native-app-settings.png`。

2026-10-27 用户授权 GitHub 分发已完成：`personal-v1.4.11` Release 正式公开，macOS/Windows 两附件和校验和远端 digest 一致，匿名下载均 HTTP 200，见 `evidence/release.json`。发布不改变未实测的平台/真实网盘验收状态。


## 1.4.12 新增验收

| 项目 | 结果 |
|---|---|
| WebDAV 左列设备卡 | 原生三设备合计 750，远端 600，清除恢复 750，空闲设备保留；真实 API 回归通过 |
| 账号级用量 | 卡片与合并桶总量一致，Cursor 跨设备 MAX 不相加 |
| 五小时指标 | 无凭据仍可选择 Codex 五小时，原生偏好保存 codex5h；不伪造额度 |
| 更新校验 | macOS 精确 URL/标签、SHA、真实签名 bundle 原子替换及拒绝坏包；Windows 172 项通过 |
| 原生桥 | 自动更新 on/off 保存并恢复关闭，检查中按钮禁用 |
| 完整回归 | Node 3685 pass / 17 skip，Dashboard 1260 pass，发布前检查通过 |
| 实机边界 | Windows 升级、真实坚果云/物理双机、未来发布的无人值守升级尚未实测 |

## 1.5.21 新增验收（2026-12-21）

| 项目 | 结果 |
|---|---|
| 会话明细长期存储不再被一个读不了的文件冻结 | 验证通过：`test/fork-session-history-incomplete.test.js` 5 项。真实数据副本（隔离 HOME，不含任何凭证）上，长期记录欠旧的 339 个会话全部追上用量；剩 3 个用量相同、只是结束时间差几毫秒到几分钟，按设计保留原记录。第二次构建无变化。macOS 发布包自己的服务进程在真机启动时得到同样结果 |
| 不完整的扫描不能把长期记录改小 | 验证通过：用量更少、或用量相同但结束更早的读数不落盘；用量更多的读数即使结束更早也落盘；扫描完整后真实的修正照常落盘。真实数据上 31 个"长期记录大于当前扫描值"的会话保持原值 |
| 长期存储的提交被中断 | 验证通过：`test/fork-journal-store.test.js` 18 项，含在两处文件替换的任一处被杀：留下的要么是完整的旧状态，要么是完整的新状态，下一次提交照常落盘 |
| 首次估算是错价或没有价格的记录纠正一次 | 验证通过：`test/fork-price-fixes.test.js` 4 项。真实账本副本上 226 条改估（合计 +$138.04），没有记录丢失，第二遍无变化 |
| 官方新价格 | GLM-5.4、GLM-5.3-FlashX、Gemini Helium、StepFun step-5、Xiaomi MiMo V2.6 进本地价格表，已对照官方定价页核对。上游里只与官方云价比对的 17 项用例在本 fork 显式跳过（fork 不带官方云端价格） |
| macOS 发布包真机启动 | 验证通过（1.5.21 起）：从只读挂载的 DMG、隔离 HOME、端口 17897 启动，已安装的应用全程运行。仪表盘窗口在屏上，页面从自己的服务加载，两个进程对真实数据目录零引用，正常退出，更新检查与登录项未被触碰。未验证：像素级外观（本会话没有屏幕录制与辅助功能授权） |
| Windows 包 | 本机交叉构建；包内 389 个输入与工作区一致，打包内服务在 Wine 下隔离冒烟通过，打包内 `node.exe` 跑相关测试 44 项通过。Windows 实机仍未验收 |

## 1.5.23 新增验收（2026-12-27）

| 项目 | 结果 |
|---|---|
| 本机同步子进程整轮没跑起来时可见 | 验证通过：`test/fork-sync-health.test.js` 13 项，macOS 与 Wine 下的打包内 `node.exe` 各 13/13。接口：健康应答不变 → 子进程启动即崩溃 → 下一次应答带 `local_sync_failed`（只有提示码，不含子进程报错原文）→ 恢复的那一轮在同一次应答里撤下；残留的同步锁报 `local_sync_skipped`，普通的锁竞争不报。最终 macOS 包与最终 Windows 包的打包内服务各重演一遍通过，打包内 CLI `status` 输出原因 |
| 这份记录自己不会丢 | 验证通过：两个子进程同时失败都落盘、不留临时文件；文件被别的程序短暂占用（EPERM / EACCES / EBUSY）时重试至多 5 次；一直被占用则有界地报错；数据目录不存在时不建回来 |
| 界面 | 网页仪表盘：真实浏览器截图 `evidence/sync-notice-1.5.23.png`（中文文案；英文文案另有渲染测试）。macOS 原生面板：只到"代码路径 + 契约测试 + 编译通过"，没有像素级验证。Windows：同一份网页仪表盘构建 |
| macOS 发布包隔离真机启动 | 验证通过（在 `ff977a99` 的构建上；最终包与它只差 `fork-sync-health.js`，原生二进制去掉 ad-hoc 签名后逐字节相同）：应用自己的 5 分钟同步节奏走完"健康 → 子进程崩溃 → 标记写入 → 下一轮带出提示 → 恢复后清除"；服务仅回环监听，官方目录哨兵 ABSENT，真实数据目录零打开文件，已安装应用全程运行，按 PID 正常退出 |
| Windows 包 | 本机交叉构建（官方 .NET SDK 8.0.132）；包内 392 个输入与工作区一致；打包内 `node.exe` 在 Wine 下跑七个 fork 用例文件全过（`fork-sync-health` 13/13，其余与 1.5.22 相同）；打包内服务在 Wine 下重演同步失败与恢复通过。Windows 实机仍未验收 |
| 回归 | Node 5546：5511 过 / 0 失败 / 35 跳过 ×3（满载另有 1 条上游计时用例，单跑通过）；`dotnet test` 193/193；dashboard vitest 1562 过 / 9 既有基线，typecheck / lint / build 通过 |

## 1.5.24 新增验收（2026-12-28）

| 项目 | 结果 |
|---|---|
| Antigravity 本地读取失效修复 | 验证通过：`test/fork-antigravity-quota.test.js` 20 项。新增回归对着真实回环 HTTP 服务跑本地探针链（不注入 `requestFn`，`346714f1` 删走的 `node:http`/`node:https` 导入由此有守卫）；真机隔离验证：fork 自己的 `getUsageLimits`（无注入 runner）对着本机运行中的 IDE 返回实时 Gemini 四窗口数据 |
| 只发布 Gemini 额度 | 验证通过：`getUsageLimits` 把 Gemini 周/5 小时窗口放进 primary/secondary 并打 `quota_scope:"gemini"`；只有 Claude/GPT 的结果（远端摘要、1.5.20–1.5.23 遗留缓存）不产生任何额度窗口；hidden 哨兵原样返回；macOS / Windows / 网页 / pet / 桌面额度小组件按标记读窗口 |
| 菜单栏指标迁移 | macOS：退役 `antigravityClaudeWeekly` / `antigravityClaude5h`（enum case 删除），`normalize` 把旧保存值迁到同时段 Gemini 指标；dashboard：`RETIRED_MENU_BAR_ITEM_IDS` 同语义迁移，WidgetsPage 测试覆盖（含原生仍报旧 id 的旧构建场景）；两侧测试 60/60（Swift 站桩 runner）+ vitest 全绿 |
| 重置庆祝不误判 | 验证通过：周报重置检测改用 `antigravity.geminiWeekly` / `.geminiFiveHour` 键；为退役 Claude 窗口保存的旧读数与 Gemini 读数不比较，不触发庆祝 |
| 新一代 Gemini 模型名 | 验证通过：元素代号（Gemini Neon / Carbon / Helium / Hydrogen、Orchestrator）归入 Gemini 家族；Pro/Flash 命名保持兼容；无 Gemini 模型时不产生 Gemini 窗口 |
| 界面证据 | macOS 原生面板：真实载荷离屏渲染 dark/light 两态均只有 `Antigravity · Gm 5h / Gm 7d`（`evidence/antigravity-gemini-panel-1.5.24-{light,dark}.png`）；网页仪表盘：真实 Chrome + 1.5.24 打包内服务显示 "实时 · Gm 5h 17% / Gm 7d 27%"（`evidence/antigravity-gemini-dashboard-1.5.24.png`） |
| macOS 包 | 验证通过：DMG `hdiutil verify` VALID、ad-hoc 签名完整、包内 `src`（含新模块）与工作区逐字节一致、打包内服务事故重演通过（隔离 HOME、:17897、双守卫） |
| Windows 包 | 本机交叉构建；`verify-windows-package` 393 输入一致；打包内 `node.exe` 在 Wine 下跑 8 个 fork 用例文件全过（`fork-antigravity-quota` 20/20）；打包内服务同步失败重演通过。**Windows 实机仍未验收** |
| 发布 | 验证通过：release 500260607 公开（2026-12-28T02:59:04Z，latest），三资产服务端 SHA-256 与本地、`SHA256SUMS.txt` 逐项一致；匿名 HEAD 200；匿名完整下载与本地逐字节一致（见 `evidence/release-1.5.24.json`） |
| 回归 | Node 5566：5531 过 / 0 失败 / 35 跳过；dashboard vitest 1568 过（9 既有基线 + 1 条满载抖动单跑通过）、typecheck / lint / build 通过；copy / locale / guardrails / ui-hardcode / bot-frames / versions 校验器全绿 |

## 1.6.0 新增验收（2027-01-02，`rust` 分支）

| 项目 | 结果 |
|---|---|
| 全量 Rust 后端与双平台编译 | 验证通过：`rust-core/`（Axum + Rustls + Bundled SQLite + Streaming Zstd），`cargo test` 12/12 通过；`aarch64-apple-darwin` 与 `x86_64-pc-windows-gnu` Release 双目标交叉编译通过 |
| 真实个人账本双端一致性与双跑零重复 | 验证通过（隔离副本，未改真实 `~/.tokentracker-personal`）：Summary / Daily (124d) / Breakdown (6 源) / Heatmap (193d) / Top-10 Projects / Devices (3 设备) / Report 与 JS 基准完全对齐（`30,942,157,304` tokens，`\$7,349.931932`，`delta = 0.000000`）；首次同步 18,677 文件（含 266.87 MiB `.zst`）写入 2,011 桶 + 1,541 项目桶（`skipped_files = 0`），第二次连续同步写入 0 条 |
| 上游核心更新集成 | 验证通过：`#1417` 流式 `.zst`、`#1434` 午夜翻日（`DashboardPage.day-rollover.test.jsx`）、`#1400/#1402/#1418/#1419/#1420` 分段定价、`#1384` Pi 补计、`#1393` Kimi `usages` 与菜单栏展示均通过对应单元测试与端到端校验 |
| macOS 安装包（零 Node.js 运行时） | 验证通过：DMG `14,259,057` bytes，ad-hoc 签名通过；`EmbeddedServer` 仅含 `tokentracker-server` + `dashboard/dist`；只读挂载、隔离 HOME `:17897` 启动返回 `serverVersion: "1.6.0"`、未建 `~/.tokentracker`、子进程 `SIGTERM` 0.2s 干净退出 |
| Windows 安装包（零 Node.js 运行时） | 构建与 Wine 冒烟通过：`.NET` 194/194（含 `ServerManagerRustTests`）；`verify-windows-package` 455 文件、零 Node 产物；ISCC 6.7.3 编译 `357,137,875` bytes Setup；Wine `tt-smoke64` 隔离冒烟 `:17898` 返回 `serverVersion: "1.6.0"` 及 HTTP 200。**Windows 实机安装升级待用户在真机点击更新验收** |
| 发布与匿名下载校验 | 验证通过：GitHub Release `507397221`（tag `personal-v1.6.0`，`latest`）公开，三资产大小精确匹配，匿名下载 `shasum -a 256 -c SHA256SUMS.txt` 逐字节通过（见 `evidence/release-1.6.0.json`） |
