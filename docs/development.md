# 开发、构建与验证

控制台使用 Tauri 2、React 19、TypeScript、Vite 与 Rust。界面走类型化 IPC，原生层按设备能力使用内置 DCHU 传输、PawnIO、NVML 和 NVAPI。

项目介绍站位于 `website/`，独立构建为静态前端。 [本地预览与 Vercel 配置](../website/README.md)

## 开发环境

从 Windows x64 仓库根目录执行，准备 Node.js 24 和 Rustup。仓库通过 `rust-toolchain.toml` 选择 Windows GNU 工具链。运行桌面窗口需要 WebView2。

```powershell
npm ci
npm run build
cargo check --workspace --locked
npm run verify-notes
```

前端构建会检查类型、组件与 IPC 边界和桌面图标资产。修改 `src-tauri/icons/icon.svg` 后，运行 `npm run generate:icons` 重新生成桌面图标和浏览器图标。

在允许操作硬件的开发机上，可用 `npm run tauri dev` 启动完整控制台。验证 UI 时可直接使用下文的模拟宿主。

## 构建 Windows 安装包

安装包构建另需 PowerShell 7、7-Zip 命令行、MSBuild 和 .NET Framework 4.8.1 WPF targeting pack。

```powershell
npm run build:installer
```

- 对外安装包位于 `target/release/bundle/installer/ColorfulControlCenter_<版本>_x64-setup.exe`。在同目录的 `verification.json` 查看版本、大小和安装包、NSIS 引擎、内嵌主程序的 SHA-256。
- Tauri 生成的 NSIS 引擎位于 `target/release/bundle/nsis/`。WPF 向导封装该引擎，发布前核对内嵌资源（含官方 PawnIO 安装器、许可证和对应源码）与实际内嵌主程序。安装后的 `third-party\pawnio\` 保留 PawnIO 许可与源码材料。替换产物失败时恢复上一份安装包及校验记录。
- 通过 `npm run check:installer` 在隔离夹具中检查安装、卸载、失败重试及摘要校验。日志与截图保存在 `target/installer-check/`。正式包安装、WebView2 准备和更新路径另有 [真机验收清单](acceptance-checklist.md)。
- 安装向导实现见 [installer](../installer/)，插画来源见 [SOURCES.md](../installer/assets/SOURCES.md)。

### 发布核对

Windows 版本资源和安装包名取自 `src-tauri/tauri.conf.json`。npm 清单与锁文件、Rust 应用清单和工作区根目录的 `Cargo.lock` 采用同一应用版本。属于本版的变更归入对应版本节，该节正文同时供 GitHub Release、更新清单和应用内日志读取。 [更新日志](../CHANGELOG.md)

1. 构建前将候选标签传给版本预检。运行 `./scripts/stage-windows-release.ps1 -Tag v3.0.5 -CheckVersionOnly` 核对配置版本和更新日志。
2. 构建后核对 `target/release/bundle/installer/verification.json` 中的版本、文件名和大小。用 `Get-FileHash -Algorithm SHA256` 核对最终安装包与记录一致。
3. 用同一个候选包按 [真机验收清单](acceptance-checklist.md) 记录安装、更新、卸载和硬件验证结果。隔离检查结果随候选包记录。
4. 推送与版本一致的 `v<版本>` 标签触发 [Windows installer 工作流](../.github/workflows/windows-release.yml)。工作流构建 Windows x64 安装向导、签名并把安装包、校验文件与更新说明上传至 Release 草稿。核验附件后发布为 Latest。

可在 GitHub Actions 手动运行 **Windows installer** 下载验证用安装包。手动构建产物在运行详情的 Artifacts 中。标签构建在上传草稿前重新核对摘要。发布后检查旧版更新和公开下载，再切换官网生产部署。

### 应用内更新发布

- 仓库变量 `TAURI_UPDATER_PUBLIC_KEY` 将项目公钥嵌入 Windows 主程序。标签构建用仓库密钥 `TAURI_SIGNING_PRIVATE_KEY` 和 `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` 为最终 WPF 安装包签名。私钥及解锁信息由维护者保管。
- 发布同时上传安装包、`.sig`、`SHA256SUMS.txt` 和 `latest.json`。应用使用 `releases/latest/download/latest.json`。清单中的更新说明取对应版本的 CHANGELOG，签名绑定版本和安装包内容。
- 未配置公钥的本地构建可通过应用内的 GitHub 发布页入口手动更新。验收覆盖升级时，先安装支持更新的旧版，再从「设置 → 关于」检查、取消、重新下载并确认升级，核对退出恢复、安装路径、启动后的版本以及已有偏好。

## 隔离验证

| 命令 | 验证范围 |
| --- | --- |
| `npm run check:controls` | 控件所有权、样式边界与下拉菜单定位。 |
| `npm run check:ui -- navigation.spec.mjs` | 用 Windows Edge 和模拟 IPC 验证实际 React 工作区。按改动替换测试文件。 |
| `npm run check:ui:native` | 用独立 WebView2 宿主验证原生渲染。首次构建需要已缓存的 Rust 依赖，产物在 `target/ui-webview2-build/`。 |
| `cargo test -p ccc-core --lib` | 共享领域逻辑。 |
| `cargo test -p colorful-control-center --lib fanctl:: -- --test-threads=1` | 风扇域。按改动选择 `powerctl::`、`profiles::`、`storage::` 或 `startup::` 等过滤条件。 |

浏览器和 WebView2 检查都使用本地 1450 端口，WebView2 宿主还需要 9450 端口。分别运行，浏览数据、日志与截图保存在 `target/ui-check/`。

Windows GNU 构建会把 Tauri 生成的 `WebView2Loader.dll` 同步到当前配置的 `deps` 测试目录。缺失后重新执行 `cargo test` 即可，不需要修改系统 PATH。运行 `cargo test --locked -p colorful-control-center --lib window_lifecycle::tests::silent_start_and_hidden_webview_policy_round_trip -- --ignored --exact` 可在临时目录中用隐藏空白窗口验证 WebView2 可见性和内存目标，不启动硬件服务。`npm run check:ui -- window-activity.spec` 覆盖前端暂停、恢复与首次导航。

`tools/control-sim` 将生产领域逻辑接到内存传输和私有临时状态，通过子进程、管道和控制权租约验证故障与恢复。根据改动选择单个入口。

```powershell
cargo test --locked --manifest-path tools/control-sim/Cargo.toml --test controller_lease_process -- --test-threads=1
```

可选入口包括 `controller_lease_process`、`storage_process`、`display_process`、`gpu_power_process`、`gpu_session_process` 和 `lan_authorization_process`。模拟进程结果和真机效果分别记录。

### README 截图

中英文 README 共用一组图片。先执行 `npm run build`，再在隔离 Chromium 中加载同一次构建。在应用加载前注入模拟 IPC，页面请求限定在本机回环地址。准备温度历史、风扇曲线、键盘灯区、电池和档案等场景，等读数与字体加载后导出 PNG。逐张核对标题栏标识、展示状态及两份 README 的图片说明。 [图片清单](screenshots/README.md) · [模拟 IPC](../tools/ui-check/mock-ipc.mjs) · [正式 Logo](../src-tauri/icons/icon.svg)

## 硬件探测与契约

- `cargo build --release --locked --manifest-path tools/probe-cli/Cargo.toml` 生成 `tools/probe-cli/target/release/ccc-probe.exe`。运行前可用 `--help` 查看参数。批量探测默认只读，电压写入测试需显式传入 `-ExecuteVoltageTest`。`ccc-probe charge` 核对充电保护阈值：默认只读；`--execute` 写入 60%–80% 的测试范围，回读后恢复原值并复核，结果写入 JSON 且不覆盖已有文件，数据包与校验直接编入桌面应用的源码。[原厂程序集核对](../tools/research/README.md) · [EC 离线比对](../tools/probe/ec-diff-guide.md)
- PawnIO 只由安装程序部署；`ccc-probe` 的 `status` 只查询服务状态，运行时复用桌面 HAL 的设备通道，不再提供第二套驱动安装入口。
- 硬件传输、恢复事务与验证范围见 [硬件架构](design.md)。接口细节见 [DCHU](oem-dchu-contract.md)、[原厂设备](oem-device-contract.md)、[NVAPI](nvapi-contract.md)、[键盘](keyboard-contract.md)、[电池](battery-contract.md)、[触摸板](touchpad-contract.md)、[麦克风](microphone-contract.md)、[屏幕亮度](screen-brightness-contract.md) 和 [供电档案规则](power-profile-policy-contract.md)。
- 页面结构和组件所有权见 [DESIGN.md](../DESIGN.md)，接入及提交前检查见 [AGENTS.md](../AGENTS.md)。
