# STATUS — 当前阶段与事实状态

> 每次任务结束时更新。区分"设计完成 / 代码完成 / 测试通过 / 平台构建通过 / 真实网盘与双机实测通过"。

**更新时间**：2026-12-01（上游整体跟进 + zcode 账号切换修复会话末）
**当前阶段**：统计层 = upstream `2febc51c` 终态（2026-12-01 整体对齐）；**zcode 限额账号切换 bug 已修复**；M2 遗留的 sync.js/local-api.js 云切除需在新基线重做（见遗留）。

## 本会话做了什么（2026-12-01）

1. **上游核对**：36 天 246 提交（v1.4.12→v1.5.35），评估结论与执行记录见 UPSTREAM.md §6。
2. **上游整体跟进**：批次 1 cherry-pick（约 40 个：采集修复/价格/DSH sessions/新采集器）后改为**整体对齐**——fork 自有 16 文件外的 src/、dashboard/、test/、scripts/ 全部取 upstream/main 终态；随后 cherry-pick 原生簇 + serve 簇（静默启动、Keychain CA、SMAppService、Windows 窗口/静默升级、zcode reset-credits UI、先服务后维护等，详见 UPSTREAM.md §6）。
3. **zcode 限额账号切换 bug（用户报告）已修复**。根因链：ZCode 4.x 把凭据换成 `enc:v2:os:` 加密（fork/上游只解 enc:v1）→ `oauth:active_provider`/`user_info` 不可读 → login-scoped 守卫失效 → 兜底用了 **config.json（9-17 旧文件，切换前登录）里的 Lite 套餐 key**，主窗口一直显示旧账号额度。修复（重放在上游最终 zcode-limits.js 上）：ownership gate（per-account 布局中无人作保的旧 config key 不供数，全部被拒时报"账号已切换请重登"）+ ZCode 4.x team 凭据命名识别 + enc:vN 凭据不出站 + 业务层 401/403 → 重新登录提示（authError 标记）+ unknown 身份不写/读窗口缓存（防跨账号缓存泄漏）。**真实机器验证**：修复前抓到旧账号 "Lite 59%"，修复后为诚实错误；用户在 ZCode 重新登录后自动恢复正确显示。
4. **测试收敛**：全量失败 216 → 3。删 20 个（云子系统/deferred 簇/非目标），修复 diagnostics(trae 移植)/serve-port-hint/qoder 日期炸弹/scip 0.6.1 钉版/limits parity(Swift store 补 deepseek+customCredits)/serve 启动时序（a704de6b 移植 + fixture 适配 WebDAV 调度器）等 8 处。

## 最新测试记录

| 日期 | 范围 | 结果 |
|---|---|---|
| 2026-12-01 | 最终全量 `npm test` | **4264 tests / 4244 pass / 3 fail / 17 skip** |
| 2026-12-01 | zcode-limits 专项 | 112/112 pass |
| 2026-12-01 | dashboard `npm run dashboard:build` | 通过（deps 对齐后） |
| 2026-12-01 | 真实数据双次 sync | 第二次仅 +3 个当前半小时桶（本会话实时用量），历史桶聚合零变化 ✓ 无重复累计 |

**剩余 3 个失败（全部 native，挂 M2d，不阻塞统计层）**：`macos-server-owned-cleanup`（b0aa1363 真实进程 spawn 集成）、`macos-usage-limits-timeout`（StatusBarController 持久化流需 Swift 终态）、`native-qa-server`（M2 起既有环境失败）。

## 下一步（按优先级）

1. **sync.js / local-api.js / init.js 按上游终态重切云逻辑**（原 M2a 在新基线重做）：上游终态里这三个文件又带回了云端点/上传路径（fork 侧保留的是 M2 切除版），需手术重切；完成后可恢复 5 个 deferred 测试（claude-backend notify / codex-tier-breakdown / zero-token-visibility / session-response-cache / t3-quota-source）并接入成本 provenance 与 DSH 会话端点。
2. **M2c dashboard 切除**：dashboard 现为上游终态（含 Cloudflare auth/leaderboard 死 UI，端点 404 fail-closed）。
3. **M2d 原生端切除**（岛 UI/宠物入口等仍在）+ 收敛 3 个 native 失败。
4. **个人版 app 更新**：`TokenTrackerPersonal.app`（内嵌 serve :17680）与本机 hook 用的 npx CLI 仍是旧代码——要让本次修复（含 zcode 账号切换修复）落到日常使用，需重新 bundle EmbeddedServer 并更新安装（走个人发布流程，等用户授权）。
5. M3（device 过滤/sessions 明细导出）/ M4（pricing reload + 自定义价格）/ M5 剩余——里程碑内容见 UPSTREAM.md §3.2 与 SYNC_DESIGN.md。

## 阻塞与依赖用户事项

- **重新登录 ZCode**：限额卡片当前显示"请在 ZCode 重新登录"（旧 key 已被 gate 拒绝，这是预期行为）；重登后新 per-account key 会被自动读取。若重登后仍异常，把 ZCode 升到最新再看。
- 应用更新（第 4 条）需用户授权发布流程；坚果云实测仍待用户在应用设置填应用密码。
- Windows 实机无；推送/发布未授权，全部工作在本地提交。

## 尚未验证 / 已知问题

- 3 个 native 失败（上表）。
- deferred 簇的 src 侧（成本 provenance 端点、会话响应缓存等）在 local-api 重切前不可用；相关 5 个测试已删，恢复事项在第 1 条下一步。
- qoder-cn-cli-limits 的日期炸弹修复（2027-12-01）值得回报上游。
- 本日整体对齐把 dashboard/native 暂时带到上游终态（含待删云 UI/岛 UI）——这是**中间态**，不算 M2c/M2d 完成。

## 已作出的实现决策（默认，可被用户推翻）

- 整体对齐而非持续 cherry-pick：fork 自有面（16 文件）以外的统计层与上游终态保持一致，降低后续合并成本；fork 独有语义全部重放为显式加固（zcode ownership gate / unknown 身份缓存禁用 / trae 诊断 / serve 时序）。
- `~/.tokentracker` 数据目录继续与官方版共用；本日双次 sync 验证基于真实数据（22.9k 文件解析），历史桶零漂移。
- 沿用既有决策：wrapped 年度回顾保留、标题随同步导出、手动费用随 prefs 同步（见 SYNC_DESIGN/旧 STATUS 记录）。
