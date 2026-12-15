<p align="center"><img src="src-tauri/icons/128x128@2x.png" width="96" height="96" alt=""></p>

<h1 align="center">Colorful Control Center</h1>

<p align="center">七彩虹游戏本的非官方开源 Windows 控制台</p>
<p align="center"><strong>3.0.4</strong></p>
<p align="center"><a href="https://github.com/y4Nkk/colorful-control-center/releases/latest">下载 Windows x64</a> · <a href="docs/getting-started.md">安装与使用</a> · <a href="README.en.md">English</a></p>

查看 CPU、GPU、风扇、电池和存储的当前状态。根据当前供电和使用场景调整性能、散热、灯光与显示，把常用组合保存成档案。

## 下载与设备支持

这是一个面向采用蓝天或联宝模具的七彩虹游戏本的 Windows x64 项目。开发基准机为将星 X15 AT 23。可用功能由机型、固件和驱动决定。安装向导会内置并在缺失时部署官方 PawnIO；原厂控制从系统已安装的 `CCDCHUService` 驱动包加载 `InsydeDCHU.dll`（可由 Windows Update 或 OEM 驱动包提供），按键映射仍需要单独授权的原厂过滤驱动包。

在 [最新版本](https://github.com/y4Nkk/colorful-control-center/releases/latest) 下载 `ColorfulControlCenter_3.0.4_x64-setup.exe` 并核对同页的 `SHA256SUMS.txt`。安装向导需要 .NET Framework 4.8.1，可联网准备 WebView2。已有版本可从「设置 → 关于」检查更新。

## 界面预览

以下截图来自 3.0.0 的构建。桌面读数和档案使用模拟数据。[截图说明](docs/screenshots/README.md)

### 概览

![概览的当前模式和 CPU、GPU 实时读数](docs/screenshots/system-overview.png)

[查看内存与本地存储](docs/screenshots/overview-capacity.png)

### 性能与散热

![性能预设、CPU 与 GPU 调校以及功耗分配](docs/screenshots/performance.png)

[查看散热控制](docs/screenshots/fan-control.png) · [查看风扇曲线编辑器](docs/screenshots/fan-curve.png)

### 键盘与灯光

![分区灯光和键盘设置](docs/screenshots/keyboard-lighting.png)

### 电源与档案

![电池主卡、Windows 电源计划、定时节能和档案应用](docs/screenshots/power.png)

[查看配置档案](docs/screenshots/profiles.png)

### 设备配置与外设电量

![屏幕、显卡和输入设备设置](docs/screenshots/device-configuration.png)

[查看外设电量](docs/screenshots/peripheral-battery.png) · [查看外观与运行设置](docs/screenshots/settings.png)

## 文档

- [安装、升级与常见问题](docs/getting-started.md)
- [3.0.4 发布说明](CHANGELOG.md)
- [设备与安装验收清单](docs/acceptance-checklist.md)
- [开发与构建](docs/development.md) · [界面设计](DESIGN.md) · [硬件架构](docs/design.md)
- [提交问题](https://github.com/y4Nkk/colorful-control-center/issues/new/choose) · [GPL-3.0 许可证](LICENSE)
