# STATUS — 当前阶段与事实状态

> 每次任务结束时更新。区分"设计完成 / 代码完成 / 测试通过 / 平台构建通过 / 真实网盘与双机实测通过"。

**更新时间**：2026-12-01（上游核对会话；上次实质工作见 git log）
**当前阶段**：M2 后半——CLI 侧云切除**代码完成+测试通过**；WebDAV 同步核心**代码完成+模拟双设备测试通过**；dashboard/原生端切除**未开始**（用量中断，见阻塞）。

## 提交记录（本地 main，未推送）

| SHA | 内容 |
|---|---|
| `12a4a6dc` | M1 规范文档（AGENTS.md 唯一权威 + docs/fork 四件套） |
| `cfbdd832` | WebDAV 同步核心（client/credential-store/scheduler + sync-store format/exporter/importer + 34 项测试） |
| `16ac2e60` | M2a CLI 数据外发斩断 + local-api 云端点切除（含子代理手术：local-api.js 3699→2356 行）+ 62 个云测试删除 |
| `e6176de0` | WebDAV 接入 serve（调度器随 serve 启停）+ `/api/webdav/*` 四端点 + 测试语义对齐 |
| （最新） | init 首次同步去 --drain、serve CORS 清理、剩余测试对齐 fork 语义 |

## 已完成并验证 ✅

### M1 基线与规范
- fork 基线 = upstream `b7ae2660`（2026-10-26，快进合入 3 个上游提交：TRAE CN 目录修复、OpenSquilla 采集器、Windows OAuth 窗口重构）。
- 依赖安装（需代理 127.0.0.1:7897）、dashboard 构建通过。
- 上游基线测试：4396 测试，唯一真实失败 = `local-device-token-cache`（官方云功能，已随 M2 删除）；`init-local-runtime-reinstall`/`serve-port-hint` 为缺 dashboard/dist 的环境前置，构建后通过。

### M2a/M2b CLI 侧官方云切除（代码完成 + 测试通过）
- 数据外发路径全部斩断：`drainQueueToCloud`、telemetry 心跳（serve+sync）、star-cta、device-login 命令、Sentry 初始化、init 云配置持久化（--base-url/--anon-key/--link-code 等旗标移除）。
- local-api.js：auth 反代/relay cookies/device-token 签发/cloud-session/cloud-usage-reset/user-status/provider-key/cloud-sync-pref/telemetry-pref/account 视图全部删除；`/api/runtime-config.js` 恒空描述符；`local-sync` 换纯本地版（保留严格布尔 spawn 契约）。
- status/doctor/diagnostics 的云状态展示移除；doctor 不再探测官方后端。
- 测试清理：删除约 70 个云功能测试文件；改写 status/doctor/diagnostics/commandcode/account-usage-dedup/dumate/serve-port-hint 钉 fork 语义。

### M2e/M2f WebDAV 同步核心（代码完成 + 模拟测试通过；**未做坚果云实测**）
- `src/lib/webdav/client.js`：标准 WebDAV 客户端（PROPFIND/MKCOL/PUT/MOVE 原子发布+直接 PUT 回退、Retry-After 解析、能力探测）。
- `src/lib/webdav/credential-store.js`：应用密码入 macOS Keychain / Windows DPAPI（0600 文件兜底）；可注入平台测试。
- `src/lib/sync-store/format.js`：自校验 JSONL 文档（header sha256 + 尾行），半文件/篡改/未来版本均拒绝。
- `src/lib/sync-store/exporter.js`：queue/project 去重视图（last-wins）、凭证嗅探脱敏、TRAE CN 会话状态随行。
- `src/lib/sync-store/importer.js`：每设备导入存储（per-kind 高水位幂等）+ 跨设备合并（per-device 求和 / cursor 整行 MAX / trae-cn LWW 聚合——复用上游 account-usage-dedup）。
- `src/lib/webdav/scheduler.js`：内容哈希变化检测（无变化零上传）、不可变分段+周期性 re-base（段≥20）、有界历史清理（保留 3 个 base）、指数退避、401 暂停自动重试、HTTPS 强制（本地测试豁免）。
- serve.js 启动调度器；`/api/webdav/{config,test,sync-now,status}` 端点（local-auth 防护）。
- **双设备隔离集成测试 5/5 通过**（内存 WebDAV 服务）：双向一致（1500=1500）、重复周期不重复累计、无变化仅 2 次 device.json 上传、cursor 账号 MAX 去重（1300 两端一致）、向下修正覆盖（400）、设备恢复 re-base（seq≥2）、http 非本地拒绝。

## 最新测试记录

| 日期 | 范围 | 结果 |
|---|---|---|
| 2026-10-26 | 上游基线 `npm test` @ `b7ae2660` | 4396 tests / 4376 pass；真实失败仅 local-device-token-cache（云功能，后删） |
| 2026-10-26 | M2 中期 | 3688 / 3669 pass，3 失败（后修 2） |
| 2026-10-26 | **M2 收尾全量**（@ `52b9a302`） | **3688 tests / 3671 pass / 1 fail / 16 skip**；唯一失败 `native-qa-server`（上游基线即失败，环境相关，非 fork 引入） |

## 下一步（按优先级）

0. **上游跟进（2026-12-01 核对完毕，详见 UPSTREAM.md §6）**：36 天新增 246 提交（upstream/main=`2febc51c`），**已评估、未合并**。建议先做批次 1（采集修复 + 价格表 + DSH sessions，fork 对 rollout.js/pricing/session-analytics 零改动，预计低冲突；DSH=DeepSeek Harness 与 zcode 的修复直接影响主要工具的数字正确性），批次 2 整块 limits 管线择机，批次 3 等 M2c 后。不合入 Cloudflare auth/leaderboard/billing/灵动岛/SEO。
1. **M2c dashboard 切除**（未开始——今日子代理因账号用量上限中断，未产生任何文件改动；限额 18:48 重置后重跑）：删登录/排行榜/云付费/自部署页面与路由、InsforgeAuthContext、@insforge/sdk 依赖、PostHog/Sentry、api.ts 云函数块；地图见 UPSTREAM.md §3.2。
2. **M2d 原生端**：macOS/Windows OAuth 深链与窗口、灵动岛/宠物入口、WidgetKit target 排除。
3. **M3 读取层接入**：usage/sessions/projects 端点加 `device=local|all|<id>` 过滤（合并器已就绪）；sessions 明细导出（白名单脱敏）+ 隐藏/别名 prefs。
4. **M4 价格**：pricing reload 入口（修上游常驻内存不刷新缺口）、来源/时间透明、自定义价格、手动费用记录。
5. **M5**：应用标识隔离（Bundle ID/AppId/URL scheme/数据目录）、双端更新器禁用、macOS 本地构建 + Windows 构建级检查、验收清单过一遍。

## 阻塞与依赖用户事项

- **今日会话用量上限**（18:48 重置）：M2c dashboard 手术中断，需在下一会话继续（本文件与 UPSTREAM.md 即交接）。
- 坚果云实测：需用户在应用设置填应用密码（不经聊天）。当前所有同步验证基于本地模拟 WebDAV，**不宣称坚果云实测**。
- Windows 实机：无；仅构建级检查。
- 推送/发布：未授权；全部工作在本地提交。

## 尚未验证 / 已知问题

- `test/native-qa-server.test.js`：上游基线即失败（90 秒重沙箱隔离测试，环境相关），非 fork 引入；记录在案，不为此改动。
- dashboard 未手术前：云页面 UI 仍在但后端端点已 404（fail-closed，无数据出站）；正式移除在 M2c。
- WebDAV 同步当前只覆盖 buckets/projects 两类文档；sessions 明细与 prefs（隐藏/别名/自定义价格）文档类型设计已定（SYNC_DESIGN §3.3/3.5）但实现排期在 M3。
- /tmp/tt-final.log 已回填至上方测试记录表。

## 已作出的实现决策（默认，可被用户推翻）

- fork 基线取 upstream HEAD（快进）而非 fork 原 HEAD。
- `~/.tokentracker` 与官方版共用（保历史数据；不双开同写）。
- wrapped 年度回顾保留（纯本地统计）；IpCheckPage/官方 statuspage 引用在 M2c/M2d 处理。
- 会话标题（agent 自撰）默认随同步导出，设置提供"标题不同步"开关。
- 手动费用记录随 prefs 同步（金额/日期/周期/备注，无凭证）。
- WebDAV 文档类型 buckets/projects 先行（汇总里程碑），sessions/prefs 在 M3 补齐——中间态明确标注，不当作完成。
