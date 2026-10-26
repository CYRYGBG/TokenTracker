# STATUS — 当前阶段与事实状态

> 每次任务结束时更新。区分"设计完成 / 代码完成 / 测试通过 / 平台构建通过 / 真实网盘与双机实测通过"。

**更新时间**：2026-10-26
**当前阶段**：M1 完成（基线+文档），M2 进行中（断开官方数据外发）

## 已完成

### M1 基线与规范 ✅

- 克隆 fork（origin），配置 upstream；本地 main 快进至 upstream HEAD `b7ae2660`（2026-10-26；fork 原 HEAD `905a54e8`，merge-base 相同，零冲突）。
- 依赖安装完成（根 + dashboard；需代理 127.0.0.1:7897，`@mongodb-js/zstd` 原生模块经代理安装成功）。
- 规范落盘：`AGENTS.md` 重构为唯一权威（用户确认 CLAUDE.md 停用，已改为指针）；`docs/fork/REQUIREMENTS.md`、`SYNC_DESIGN.md`、`UPSTREAM.md`、本文件。
- 代码结构调查完成（4 份探索报告结论已并入 UPSTREAM.md 改动地图与 SYNC_DESIGN.md）：
  - 官方数据外发唯一路径：`sync.js` `drainQueueToCloud()`（需 deviceToken）+ `telemetry.js` 心跳（serve 启动 + 每 6h，sync 末尾）。
  - 数据模型：`queue.jsonl`（半小时桶，最后一条 per key 胜）、`project.queue.jsonl`（本地专用不上传）、`session.queue.jsonl`（整文件重写、含本地敏感字段、源文件删除后不保留）、`local-usage-transfer.js`（v1 跨设备导入，无项目/会话明细，≤5MB/100k 行/32 设备）。
  - 定价：`ensurePricingLoaded` 仅进程启动加载一次（常驻 serve 内存表不随磁盘缓存更新——上游已知缺口，M4 修）；无用户自定义价格机制；`subscription-manager` 无金额字段。
  - 更新器：macOS `UpdateChecker.swift` / Windows `UpdateReleaseClient.cs` 均硬编码官方 repo，启动静默检查+覆盖安装——个人版必须首先禁用（M5，但 M2 先断网路径时一并处理更新检查的 GitHub API 请求可留到 M5）。

## 基线测试结果

- `npm test`（209 文件）于 upstream `b7ae2660`、Node 25.9.0、本机首跑：结果见下方"最新测试记录"。此前两轮跑受 dashboard 依赖缺失（网络代理）影响出现过 `vite-pet-api` 假失败，依赖修复后以最新一轮为准。

## 进行中

### M2（当前）：断开官方账号/上传 + WebDAV 基础模块

顺序：
1. CLI 侧断开：sync.js 上传块、telemetry、serve 心跳、device-login、cloud-* 运行路径、local-api.js 云端点。
2. Dashboard 侧断开：登录/排行榜/云付费/自部署页面与路由、InsforgeAuthContext stub、api.ts 云函数块、insforge-config + SDK 依赖、PostHog/analytics。
3. 原生端断开：macOS/Windows OAuth 深链与窗口、灵动岛/宠物入口（按需求）、WidgetKit 构建排除。
4. 新模块落地：`src/lib/webdav/`（client/scheduler/credential-store）+ `src/lib/sync-store/`（exporter/importer/merge）+ 内存 WebDAV 模拟测试。

## 下一步

1. M2 上述 1–4 按序实施，每步跑针对性回归（cloud-* 测试随移除调整，统计核心测试必须保持绿）。
2. M2 收尾：两份隔离 HOME 的双设备模拟同步集成测试。
3. M3：设备/项目/会话同步进读取层与界面（device 过滤、隐藏、别名、项目归并）。
4. M4：价格 reload/来源透明/自定义价格/实际支出。
5. M5：应用标识隔离、更新器禁用、本地构建（macOS 实机构建 + Windows 仅构建级检查）、验收清单过一遍。

## 阻塞与依赖用户事项

- 坚果云实测：需要用户在应用设置中填应用密码（不在聊天传）。当前用本地模拟 WebDAV 服务验证，**不宣称坚果云实测**。
- Windows 实机：无。仅能 CI/交叉构建级检查，最终验收待用户在 Windows 实机执行。
- 发布/推送：未授权；所有工作在本地提交。

## 尚未验证 / 风险

- Windows 构建（.NET 8）未跑过；macOS Swift 构建未跑过（M5 处理）。
- 上游 `session.queue.jsonl` schema 版本会随上游演进（当前 v27）；fork 导出层需容忍 schema 升级（白名单字段缺失按可缺失处理）。
- 坚果云 WebDAV 具体限流阈值未知——设计已按保守请求频率（默认 5 分钟周期）处理，实测时校准。

## 已作出的实现决策（默认，可被用户推翻）

- fork 工作基线 = upstream HEAD（快进而非在 fork 原 HEAD 上开发）。
- `~/.tokentracker` 数据目录首版与官方版共用（保留历史数据可用性）；风险=不得双开同写，验收注意。
- wrapped 年度回顾保留（纯本地统计）；ServiceStatusPage 厂商状态部分保留、官方 statuspage 引用删；IpCheckPage 首版移除。
- 会话标题（agent 自撰）默认随同步导出，设置提供"标题不同步"开关。
- 手动费用记录随 prefs 同步（金额/日期/周期/备注，无凭证）。
- M2 先断数据外发路径（安全优先），界面移除随后分批，保持每步可运行。

## 最新测试记录

| 日期 | 范围 | 结果 |
|---|---|---|
| 2026-10-26 | `npm test` 基线 @ `b7ae2660` | 待本文件同轮更新时填写（见 /tmp/tt-baseline-test.log，若缺失则重跑） |
