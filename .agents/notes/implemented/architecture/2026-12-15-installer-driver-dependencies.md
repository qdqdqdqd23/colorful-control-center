# Agent Note: 安装包驱动依赖与 OEM 授权边界

Status: implemented

## 问题

安装包原先只分发应用，实时 CPU 调校依赖用户另行安装 PawnIO。原厂 DCHU 功能依赖 Control Center 安装目录中的扩展版 `DCHU\InsydeDCHU.dll`；本机 Windows Update 提供的 `acpibridge1.inf` 驱动包虽在 `CCDCHUService` 服务映像目录携带同名 `InsydeDCHU.dll`，但该 DLL 及 Control Center 根目录的通用版均缺少原厂双向包传输导出 `SetDCHU_DataEx`。键鼠映射还依赖 Control Center 安装的 `HKKbdFltr.sys`、`HKMouFltr.sys` 和 `HKFltrLib.dll`，这些闭源组件没有可再分发授权。

## 决定

- PawnIO 官方 2.2.0 安装器原样嵌入安装包，固定 SHA-256 为 `1f519a22e47187f70a1379a48ca604981c4fcf694f4e65b734aaa74a9fba3032`；构建时校验摘要和 Authenticode 签名，运行时释放后再次校验摘要。安装时仅在 `PawnIO` 服务不存在时请求管理员授权并执行 `-install -silent`，接受退出码 `0` 或 `3010`，随后核对服务存在。PawnIO 是共享系统组件，卸载控制台不删除它。
- PawnIO 安装器允许原样再分发，驱动使用 GPL-2.0-or-later，内置 IntelMSR 模块使用 LGPL-2.1-or-later。许可文本、说明和对应源码随应用安装到 `third-party\pawnio\`，并由清单固定每份材料的摘要。
- PawnIO 驱动与许可材料在 `.gitattributes` 中标记为 `-text`，禁止 Git 按平台转换换行；安装包构建在 Windows 检出后仍按清单校验原始字节摘要。
- DCHU 用户态传输内置，见 2026-12-16-native-dchu-transport.md。InsydeDCHU、AcpiBridge 和原厂键鼠过滤驱动不进入安装包。
- 删除探测 CLI 的第二套 PawnIO 安装入口和 `msr-driver-rs` 依赖；`status` 只查询服务，MSR 读写复用桌面 HAL 的 PawnIO 设备通道。

## 影响

- 新系统无需预装 Control Center 即可在安装阶段部署 PawnIO。DCHU 需要适配机型的 AcpiBridge 驱动，键鼠映射由应用执行，见 2026-12-16-local-keymap.md。
- 隔离安装器检查覆盖 PawnIO 缺失安装、已存在跳过、重启退出码、失败诊断与重启完成提示；本机静态核对确认 `ControlCenter\DCHU\InsydeDCHU.dll` 含全部六个导出，DriverStore 与 ControlCenter 根目录通用版缺少 `SetDCHU_DataEx`。独立干净系统的物理安装、UAC 授权、重启后生效和真实硬件写入尚未验收。

## 备选方案

- 只加载 Windows Update / DriverStore 的通用版 `InsydeDCHU.dll`：该版本缺少 `SetDCHU_DataEx`，会使所有双向包功能不可用，已否决。
- 把 Control Center 的 `InsydeDCHU.dll`、`AcpiBridge1.sys` 或键鼠过滤驱动直接复制进安装包：没有权利方再分发许可，放弃。
- 让应用首次需要 MSR 时临时安装 PawnIO：不能覆盖安装阶段的系统依赖状态，且增加运行时失败路径；改为安装器统一管理。
- 保留探测 CLI 独立安装 PawnIO：形成第二套安装路径与依赖来源，已删除。
