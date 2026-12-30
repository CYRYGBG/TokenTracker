# 个人版启动与外部验收

## 当前安装包

当前修复版统一位于 `dist/reviewed/`：macOS Apple Silicon 使用 `TokenTrackerPersonal-macOS-arm64.dmg`，Windows x64 使用 `TokenTrackerPersonal-Windows-x64-Setup.exe`。旧 `dist/personal/` 和旧 `TokenTrackerWin/installer/Output/` 尚未包含全部审核后修复，不作为本次交付版本。最终校验见 SHA256SUMS.txt 和 `evidence/artifacts.json`。macOS 最终包已完成页面、指标设置、关窗驻留、重开、正常退出/自有 Node 清理；Keychain 用临时测试凭据完成真实存储回归。Windows 实机/DPAPI 与真实坚果云/双机仍未验证。

macOS 是个人本地 ad-hoc 签名产物，未做开发者公证。Windows 安装包包含 .NET、Node 和 WebView2 离线运行时；不需要另外安装 Node。两者均未自动覆盖安装到你的应用目录，实机验证范围见 STATUS.md。

Apple Silicon Mac 上可用 CLT 复现完整构建：先装 Node.js >=20 和 Apple Command Line Tools（`xcode-select --install`），运行 `python3 scripts/build-personal-macos.py --check` 检查环境，再运行 `python3 scripts/build-personal-macos.py --prepare`，自动安装前端依赖、构建 dashboard、打包 EmbeddedServer、编译和生成 DMG。已有完整 staging 时仍可不带参数运行。无需切换系统 Xcode；脚本编译 project.yml 相同 pinned Vortex 真实源码，检查下载校验和并记录所有 native 源码哈希。

Windows/WSL 不能直接运行这套 AppKit/签名/DMG 构建链，安装 Windows Swift 不能补齐 Apple SDK。只有 Windows 时，可从 Windows 发起 GitHub 托管 macOS 构建，下载构建附件再验收与发布。个人工作流 `release-personal-macos.yml` 仅手动触发，使用 `macos-15` arm64；`version` 必须等于所选分支 package.json。选择个人发布分支，不能使用仍保留上游内容的 main。它只上传 DMG 与构建清单，不发布 Release/npm、不安装应用。仓库 Actions 曾被用户禁用，恢复需用户明确授权；恢复时仅启用个人构建工作流，继续禁用上游排行榜/云/发布工作流，避免缺官方 secret 的定时失败邮件。`macos-14` 正在退役，不能继续依赖。GitHub 排队没有分配 runner（无步骤）与编译步骤失败要分别诊断，不用反复切换旧标签或安装本机工具处理远端排队。

构建工具回归：`python test/macos-build.test.py`（可在 Windows 运行，不冒充原生编译）。

2026-10-30 已按授权恢复个人 macOS 工作流，并禁用其他 11 个工作流，实际构建通过（见 STATUS）。Windows 上已配置 GitHub CLI 登录后可运行：`gh workflow run release-personal-macos.yml --repo CYRYGBG/TokenTracker --ref codex/personal-release-20261027 -f version=1.4.19`（版本随分支当前 package.json 更新）；在 Actions 页等待成功后下载 `TokenTrackerPersonal-macos-<版本>` 附件。必须显式 `--repo`，避免 gh 默认把 fork 的上游当作目标。构建不创建公开 Release，不改应用内更新渠道；发布仍需对应授权与双平台校验。

这是 WebDAV 个人同步 fork，功能和限制以 REQUIREMENTS.md、STATUS.md、ACCEPTANCE.md 为准。不会自动发布或覆盖原官方应用。

## 本地启动

```bash
npm run dashboard:build
node bin/personal.js serve --no-open
```

访问 `http://127.0.0.1:17680`。同步与设备：`/devices`；会话：`/sessions`；基础设置与旧手动导入导出：`/settings`。首次采集可能需要等待。`--no-sync` 只跳过启动采集，后台进程仍负责后续采集；关闭网页不退出进程。Ctrl-C 正常退出。

个人入口使用 `~/.tokentracker-personal`。`bin/tracker.js` 是兼容引擎入口，单独直接运行且没有 `TOKENTRACKER_PERSONAL=1` 时仍会使用旧目录；日常使用请走 personal.js。旧应用的 7680 和新个人服务的 17680 分离。

在同步页填 HTTPS WebDAV 服务地址、用户名、应用密码、目录、设备名，保存并测试，再启用自动同步。真实坚果云密码不发聊天。标题可选择不同步；此前已上传的标题可能仍保留在网盘历史版本/备份中，关闭开关不承诺擦除旧版本。

订阅付款、API 实际消费和充值在同页手动记录；金额不能由 Token 倒推。充值不进入支出合计，模型估值也不加进支出。自定义单价单位是 USD / 百万 Token，仅作用于填写的工具来源与模型。刷新价格表不会自动重写历史估值；“重新估算汇总”是明确的重估动作。

## 隔离自动验证

```bash
node scripts/fork-verify-local.cjs
node scripts/fork-ui-smoke.cjs
node scripts/fork-artifacts.cjs
```

第一条执行完整 Node/Dashboard 回归、类型/文案/架构/版本校验及生产构建，日志写临时目录，索引写 `evidence/local-verification.json`。第二条需要 Playwright 浏览器，可用 `TOKENTRACKER_BROWSER_EXECUTABLE` 指定 Chromium；使用临时 HOME、真实 local-api 和协议夹具检查远端会话、范围、隐藏等，截图写 `evidence/`。第三条需要先运行下述 EmbeddedServer 打包，核对源代码及资源哈希，并用打包的 Node 启动隔离个人 CLI。都不访问真实会话/网盘，不代替原生 app 或坚果云验证。

## 备份与迁移

新版“导出备份”包含统计、项目、会话和偏好，最大 64 MB，不含应用密码、原始对话和本地绝对路径。恢复只补缺失记录，不覆盖现有记录。另一设备的备份作为独立设备导入，不冒充本机。恢复后的远端/无源会话没有可在本机执行的恢复命令。

旧版导入导出只覆盖其原本支持的用量桶，不能声称它能找回未采集的会话明细。旧源日志还在时，个人版会重新扫描；没有原始日志或之前保留的明细时不能补造。

## macOS 验收（Xcode 工程方式；CLT 构建见文首）

```bash
npm run dashboard:build
HTTP_PROXY=http://127.0.0.1:7897 HTTPS_PROXY=http://127.0.0.1:7897 bash TokenTrackerBar/scripts/bundle-node.sh --arch arm64
cd TokenTrackerBar
xcodegen generate
ruby scripts/patch-pbxproj-icon.rb
xcodebuild -project TokenTrackerBar.xcodeproj -scheme TokenTrackerBar -configuration Debug -derivedDataPath /tmp/tokentracker-personal-derived CODE_SIGNING_ALLOWED=NO build
```

产物应为 `/tmp/tokentracker-personal-derived/Build/Products/Debug/TokenTrackerPersonal.app`。先直接运行独立产物，不拖入覆盖安装。检查菜单栏、面板、统计窗口共用范围；关窗后修改测试源，再等待采集和 WebDAV；唤醒后确认继续采集；退出后确认服务退出；验证开机启动设置刷新。实际 Keychain 存取及系统授权提示单独记录，未通过不得写通过。

### 在已安装应用旁边隔离运行一份构建（1.5.21 起）

应用端口固定为 17680。显式设置 `TOKENTRACKER_PERSONAL_PORT` 时，这份副本的服务与页面源一起改用该端口；正常启动不受影响。配合重定向 `HOME`，可以在已安装应用继续运行时验证一份新构建：不停已安装应用，不碰真实数据目录。

```bash
# 隔离 HOME：只放用量账本与冻结估值，不含 WebDAV、会话同步、API Key 等任何凭证
T=$(mktemp -d); mkdir -p "$T/.tokentracker-personal/tracker"
cp -c ~/.tokentracker-personal/tracker/{queue.jsonl,queue.state.json,project.queue.jsonl,project.queue.state.json,fork-cost-basis.json,fork-cost-basis.json.journal} "$T/.tokentracker-personal/tracker/"
cp -Rc ~/.tokentracker-personal/tracker/fork-history "$T/.tokentracker-personal/tracker/fork-history"
# 从只读挂载的 DMG 启动：不在 /Applications 下，静默更新检查按路径保护自动跳过
hdiutil attach -nobrowse -readonly dist/reviewed/TokenTrackerPersonal-macOS-arm64.dmg
HOME="$T" TOKENTRACKER_PERSONAL_PORT=17897 "/Volumes/TokenTracker Personal/TokenTrackerPersonal.app/Contents/MacOS/TokenTrackerPersonal" &
```

- `HOME` 重定向只隔离数据目录。**偏好不隔离**：macOS 的偏好经系统的 `cfprefsd` 读写，副本与已安装应用读的是同一份 `com.cyrygbg.tokentracker.personal`（往隔离 HOME 的 `Library/Preferences` 里放 plist 没有用）。所以不要在副本里改设置；它正常启动时最多刷新"额度最近一次成功结果"这一个缓存键，已安装应用下次刷新会覆盖回去。
- 不要点"检查更新"：手动检查不看路径，会替换 /Applications 里的应用。不要切换"登录时启动"。
- 登录项：偏好里没有 `LaunchAtLoginAutoEnabled` 时，应用首次启动会把自己注册成登录项。已安装应用启动过一次后这个标记就在共享偏好里，副本因此不会去注册；在一台从没装过个人版的机器上不要用这个办法。
- WebKit 的 XPC 进程不继承 `HOME`，缓存仍在 `~/Library/Caches/com.cyrygbg.tokentracker.personal/WebKit/` 下按来源（端口）区分。
- 退出用应用的正常退出（如 `NSRunningApplication.terminate`），子服务随之结束、端口释放。
- 上面这份隔离 HOME 不带游标（`cursors.json`、`cursor-store-v2/`），所以是全量重扫。要连**游标状态**一起复制来验证恢复或增量行为时，不要只 `cp -R`：副本里的 `cursors.json` 会换 inode，`openCursorStore` 把它当成"旧版游标变了"，把 11-06 的旧快照重新导入成新一代（`core.json`），同步在回退后的游标上跑——2026-12-27 的表现是重写 188 个 Codex 历史桶、其中 27 个变小。真实目录里 inode 没变，不会触发。复制后先把副本 `cursor-store-v2/manifest.json` 的 `legacyFingerprint` 改成副本里 `cursors.json` 的真实指纹（`dev` / `ino` / `size` / `mtimeNs`），再跑；跑完确认没有新生成 `core.json` 的一代。
- 给探针写 `NODE_OPTIONS --require` 预载守卫时，如果包了 `child_process.execFile`，要保留 Node 挂在上面的 `util.promisify.custom`，否则 `promisify(execFile)` 只返回 stdout 字符串，`readSqliteJsonRowsAsync` 把它当成空结果（Antigravity 59 个会话库会全部报 "Unsupported Antigravity conversation schema"，是假象）。
- **不要给已安装的应用临时注入 `NODE_OPTIONS` 守卫。** 应用内更新的自动重启是 `open -n` 由旧实例拉起的，会继承这个变量；`/tmp` 里的预载文件一消失，同步子进程就全部在启动时崩溃，而失败在界面上完全不可见（2026-12-27 的事故，见 STATUS.md）。确实需要时，事后要以干净环境显式重启应用，不能等"下次重启"。
- **隔离副本要能看到源日志，符号链接真实源目录即可**：`ln -sfn ~/.codex ~/.claude ~/.zcode ~/.gemini $隔离HOME/`（Antigravity 的 brain 在 `~/.gemini` 下），macOS 端再把 `~/Library/Application Support` 下的相关目录链过去。不链的话所有采集器静默跳过，回归等于没做（2026-12-30 一轮三轮 0.1 秒"全零变化"就是这一坑）。
- **账本搬迁（换 HOME/换机器整目录复制）会让 Antigravity 桶在首次同步翻倍**：文件游标以源日志的**绝对路径**为键，搬走 tracker 目录不影响源路径，但任何让游标键失配的搬迁形态都会把已计入的会话按 0 重读叠加（2026-12-30 实测：426 桶 +1,812,806,835，新旧解析器行为一致）。真实升级（路径不变）不触发。`legacyFingerprint` 只管 `cursors.json` 的 inode 指纹，挡不住这一面；修法未排期。
- 没有屏幕录制与辅助功能授权时，可以这样取证：`lsof -nP -iTCP:17897`（服务监听与 WebView 连接）、CoreGraphics 窗口列表（仪表盘窗口在屏上）、上述 NetworkCache 的 `Records` 里出现该端口的 `assets/main-*.js` 与厂商图标（说明页面已渲染出厂商卡片）。
- 用**打包后的服务**重演"同步子进程启动即崩溃"（删掉 `NODE_OPTIONS --require` 指向的占位文件）时，预载里要同时挂上拒绝 `security` 的守卫和那份会被删掉的占位文件（`--require <守卫> --require <占位>`）。只挂占位文件的话，恢复后的那一轮同步会真的去读钥匙串（2026-12-27 在隔离 HOME 里留下了 `keychain-refused.json` 的 `gemini` 一项）。

## Windows 验收（需要 Windows + .NET 8 WindowsDesktop SDK）

```powershell
dotnet build TokenTrackerWin/TokenTrackerWin.csproj
npm run dashboard:build
powershell -File TokenTrackerWin/scripts/bundle-node.ps1
```

按脚本实际输出目录检查 EmbeddedServer 中的 Node、src 和 dashboard 版本。不要执行正式发布或安装覆盖操作。先运行独立 Debug 产物，检查托盘、完整窗口、关窗驻留、同步范围、退出/重启、DPAPI 当前用户绑定、URL scheme 和开机启动。`TokenTrackerPersonal.exe` 及安装器 AppId 与官方版分离。本轮已在 macOS 上完成跨平台 publish 与安装器编译；这些构建和 Wine 冒烟不能代替 Windows 实机操作。

### 在 Mac 上交叉构建 Windows 包（2026-12-27 补记）

- **dotnet 用官方 SDK**：`~/dotnet-official-8/dotnet`（8.0.132，自带 WindowsDesktop targets）。Homebrew 的 `dotnet@8` 是源码构建，没有 `Sdks/Microsoft.NET.Sdk.WindowsDesktop`，直接 publish 会报 `MSB4019`。要让 PATH 上的 Homebrew dotnet 也能用，运行 `HTTP_PROXY=http://127.0.0.1:7897 HTTPS_PROXY=http://127.0.0.1:7897 zsh scripts/ensure-windowsdesktop-sdk.sh`：它从同版本的官方 SDK 包里只取这一个目录，按官方 SHA-512 校验后放到 `~/.cache/tokentracker-build/`，再链接进 SDK，除此之外不碰 SDK 里的任何东西。这个目录以前放在 `/tmp` 下，被系统清理掉之后交叉构建就断了（和 2026-12-27 的采集停摆是同一类问题）：构建输入不要放 `/tmp`。
- **步骤**：
  1. `npm run dashboard:build`。
  2. 按 `TokenTrackerWin/scripts/bundle-node.ps1` 的第 2–4 步在 Mac 上准备 `TokenTrackerWin/EmbeddedServer`：官方 win-x64 `node.exe`（22.22.2，与 nodejs.org 的压缩包核对 SHA-256）、`tokentracker/bin`、`src`、`dashboard/dist`、`package.json`、`package-lock.json`；在其下 `npm ci --omit=dev --no-optional --ignore-scripts`；删掉 `node_modules/.bin` 的符号链接；按脚本裁剪文档、类型声明和示例目录，再跑 `node scripts/trim-embedded-deps.cjs <node_modules>`。生产依赖是纯 JS，这样得到的 `node_modules` 与 macOS 包逐字节相同。
  3. 删掉旧的 `TokenTrackerWin/publish`，再 `dotnet publish TokenTrackerWin/TokenTrackerWin.csproj -c Release -r win-x64 --self-contained true -p:EnableWindowsTargeting=true -o TokenTrackerWin/publish`；把 `EmbeddedServer` 整个拷进 `publish/`。
  4. `node scripts/verify-windows-package.cjs TokenTrackerWin/publish docs/fork/evidence/windows-package-<版本>.json`（包内 `src`、`bin`、`dashboard/dist` 与工作区逐字节一致，`sourceSha` 是发布提交）。
  5. Inno Setup 6.7.3 在 CrossOver 瓶颈 `tt-inno10` 的 `C:\InnoSetup673\ISCC.exe`：往瓶颈的 `drive_c\Temp` 写一个 `.bat`（`cd /d "Y:\Code\Token Tracker\TokenTrackerWin\installer"`，`ISCC.exe /DMyAppVersion=<版本> TokenTracker.iss`，输出重定向到文件），用 `wine --bottle tt-inno10 cmd /c` 运行；直接把带空格的路径传给 `wine` 会被拆开。瓶颈内仓库映射在 `Y:`（`dosdevices/y:` → 用户主目录）。产物改名放进 `dist/reviewed/TokenTrackerPersonal-Windows-x64-Setup.exe`。
  6. Wine 瓶颈 `tt-smoke64`：打包内 `node.exe` 跑 fork 相关测试文件（仓库同样在 `Y:\Code\Token Tracker`；**记得 `env -u ANTHROPIC_BASE_URL -u ANTHROPIC_AUTH_TOKEN`**——2026-12-30 的冒烟服务把这个会话的 bigmodel 环境变量带了进去，claude 卡片在隔离 HOME 里读出了真实自定义后端），再用打包内服务在隔离的 `HOME`/`USERPROFILE` 和独立端口上做服务冒烟。跑完停掉自己拉起的 Wine 进程，删掉放进瓶颈的守卫文件。
- `dotnet test TokenTrackerWin.Tests` 在 Mac 上会往真实的 `~/Library/Application Support/TokenTrackerPersonal/windows-host.log` 追加日志；改 `$HOME` 挡不住（.NET 取的是真实用户目录），这一项还没修。

## 坚果云与真实双机

两端应用设置中安全填写同一个同步根目录及各自设备名；不要复制原始 AI 对话目录或 machineId 配置。A/B 各产生可辨认的测试用量，双向同步后核对设备、项目、会话与金额。对同一项目用不同本地路径，确认归并；不同仓库同名保持独立；归并/拆分、隐藏/取消隐藏应两端收敛且总量不变。重复同步、退出重开、断网恢复、旧备份恢复不能翻倍。全部设备/本机/指定设备数字在状态栏、托盘与网页应一致；失败应保持已存历史并显示错误。

真实网盘只做非破坏性测试，使用独立测试同步目录；不清理用户已有网盘数据。全部完成后再把 ACCEPTANCE.md 的对应项改为通过。

## GitHub 下载

本轮授权发布标签为 `personal-v1.4.11`，目标 [GitHub Release](https://github.com/CYRYGBG/TokenTracker/releases/tag/personal-v1.4.11)。macOS Apple Silicon 选择 DMG；Windows x64 选择 Setup.exe。二者均内含 Node 运行时，Windows 安装器含 WebView2 离线运行时。安装前可用同页 SHA256SUMS.txt 校验。macOS 打开 DMG 后拖入 Applications；WebDAV 凭据只在应用内填写。

## 避免本机出现重复应用图标

安装后日常只从 /Applications/TokenTrackerPersonal.app 启动。构建脚本将未安装的 .app 保留在 dist/personal-build.noindex，交付目录 dist/reviewed 只保留安装器与报告；DMG 临时目录完成后自动清理。不要从旧 dist/personal 目录运行。已有旧开发副本可先正常退出、注销对应应用登记，再移入不参与索引的备份目录；不要删除统计数据目录。

## 1.4.12 及后续更新

1. 从自己的 [GitHub Releases](https://github.com/CYRYGBG/TokenTracker/releases/latest) 下载：Apple Silicon Mac 用 `TokenTrackerPersonal-macOS-arm64.dmg`，Windows x64 用 `TokenTrackerPersonal-Windows-x64-Setup.exe`。
2. 1.4.11 首次升级：先在状态栏/托盘菜单正常退出。Mac 打开 DMG，将个人版拖进 Applications 并选择替换，随后弹出镜像、从 Applications 打开；Windows 运行新版 Setup，安装至原个人版目录。无需先卸载，不删除个人数据目录。
3. 从 1.4.12 开始，在「设置 → App → 检查更新」或原生菜单中检查；自动更新默认关闭，可在同页开启，启用后在启动及运行中每六小时检查。只接受自己的个人稳定发布，不进入官方更新渠道。网络、校验或权限失败时保留安装及数据，可重试或用同一发布页手动覆盖安装。
4. 自己继续开发时，递增版本并同步受管版本文件，测试/构建后发布 `personal-vX.Y.Z`（非草稿、非预发布）。每个发布同时附上上述两个固定文件名和 `SHA256SUMS.txt`；其中按标准 sha256sum 格式列出安装包哈希。设置为 latest。不要覆盖已发布标签或遗漏校验文件，否则更新器会拒绝安装。
5. 五小时额度：在「设置 → App」开启菜单栏统计，为第一个或第二个位置选择「Codex 5 小时限额」或「Claude 5 小时限额」；也可在状态栏右键菜单配置。横线表示本机无法取得对应账号额度，先在对应工具登录后刷新限额页；额度页中被主动隐藏的工具不会展示。

macOS 当前为 ad-hoc 签名、未公证；Windows 安装包未签名。Windows 实机升级、真实坚果云和物理双机仍需对应环境验证。
