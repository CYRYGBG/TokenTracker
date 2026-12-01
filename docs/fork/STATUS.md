# STATUS — 当前阶段与事实状态

> 每次任务结束时更新。区分"设计完成 / 代码完成 / 测试通过 / 平台构建通过 / 真实网盘与双机实测通过"。

**更新时间**：2026-12-01（personal-v1.5.13 发布会话末）
**当前阶段**：**personal-v1.5.13 已发布**（release 464587328，latest）。出货线 = `codex/personal-release-20261027`，已整体合并 main（上游 2febc51c 统计层 + zcode 账号切换修复）。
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
| 2026-12-01 | 出货线合并后 `npm run ci:local` | **4326 tests / 4309 pass / 0 fail** + 全部校验 + eslint + vite build 全绿 |
| 2026-12-01 | 真实数据双次 sync（合并树） | 剔除当前半小时窗口后历史桶 keys 3657→3657 全等 ✓ 零漂移 |
| 2026-12-01 | 双平台冒烟 | macOS 17891 / Windows(wine) 17892 均 serverVersion=1.5.13 HTTP 200 |

## 下一步（按优先级）

1. **本机应用更新到 1.5.13**：用户在 Mac 应用内"检查更新"（旧版 1.5.12 → 1.5.13）；Windows 实机同走应用内更新。ZCode 重新登录后限额卡片恢复正确显示；Antigravity 卡片直接恢复真实窗口。
2. **Windows 实机安装/GUI 验收**（历史未验证项，本轮仅构建级 + wine 冒烟）。
3. dashboard/原生端按 M2c/M2d 清单切除残留云 UI（本轮 dashboard 暂取上游终态，云端点 fail-closed）。
4. M3/M4 剩余（device 过滤、pricing reload 入口已在出货线以 reloadPricing 形式存在，需对齐检查）。

## 阻塞与依赖用户事项

- 用户操作：两台机器应用内更新到 1.5.13；ZCode 重新登录。
- 坚果云实测仍待用户在应用设置填应用密码。
- 未授权项不变：npm、上游写入、覆盖安装本机应用。


