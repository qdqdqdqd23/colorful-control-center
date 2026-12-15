# Agent Note: 安装包驱动依赖与 OEM 授权边界

Status: implemented

## 问题

安装包原先只分发应用，实时 CPU 调校依赖用户另行安装 PawnIO；原厂 DCHU 功能硬编码加载 `C:\Program Files (x86)\ControlCenter\DCHU\InsydeDCHU.dll`。本机 Windows Update 已提供 Microsoft 签名的 `acpibridge1.inf` 驱动包，其中 `InsydeDCHU.dll` 位于 `CCDCHUService` 服务映像所在目录。键鼠映射还依赖 Control Center 安装的 `HKKbdFltr.sys`、`HKMouFltr.sys` 和 `HKFltrLib.dll`，这些闭源组件没有可再分发授权。

## 决定

- PawnIO 官方 2.2.0 安装器原样嵌入安装包，固定 SHA-256 为 `1f519a22e47187f70a1379a48ca604981c4fcf694f4e65b734aaa74a9fba3032`；构建时校验摘要和 Authenticode 签名，运行时释放后再次校验摘要。安装时仅在 `PawnIO` 服务不存在时请求管理员授权并执行 `-install -silent`，接受退出码 `0` 或 `3010`，随后核对服务存在。PawnIO 是共享系统组件，卸载控制台不删除它。
- PawnIO 安装器允许原样再分发，驱动使用 GPL-2.0-or-later，内置 IntelMSR 模块使用 LGPL-2.1-or-later。许可文本、说明和对应源码随应用安装到 `third-party\pawnio\`，并由清单固定每份材料的摘要。
- PawnIO 驱动与许可材料在 `.gitattributes` 中标记为 `-text`，禁止 Git 按平台转换换行；安装包构建在 Windows 检出后仍按清单校验原始字节摘要。
- DCHU 的唯一来源改为 SCM 中 `CCDCHUService` 的服务映像同目录，只加载该目录下的 `InsydeDCHU.dll`，删除 Control Center 固定路径及双路径回退。Windows Update 或其他合法驱动安装提供的 `CCDCHUService` 驱动包可直接使用。
- InsydeDCHU、AcpiBridge 和原厂键鼠过滤驱动未取得再分发授权，不进入安装包。系统缺少这些驱动包时，对应能力明确报告不可用，不复制 Control Center 文件或猜测替代路径。
- 删除探测 CLI 的第二套 PawnIO 安装入口和 `msr-driver-rs` 依赖；`status` 只查询服务，MSR 读写复用桌面 HAL 的 PawnIO 设备通道。

## 影响

- 新系统无需预装 Control Center 即可在安装阶段部署 PawnIO；系统已有 `CCDCHUService` 驱动包时，DCHU 不再依赖 Control Center 默认安装目录。
- 键鼠映射仍需原厂过滤驱动包；系统未通过 Windows Update 或 OEM 驱动包提供 `CCDCHUService` 时，DCHU 功能仍不可用。完整脱离 OEM 组件需权利方授权相应驱动包，或另行实现这些设备能力。
- 隔离安装器检查覆盖 PawnIO 缺失安装、已存在跳过、重启退出码、失败诊断与重启完成提示；只读探测确认可从 DriverStore 服务路径加载 DCHU。独立干净系统的物理安装、UAC 授权、重启后生效和真实硬件写入尚未验收。

## 备选方案

- 把 Control Center 的 `InsydeDCHU.dll`、`AcpiBridge1.sys` 或键鼠过滤驱动直接复制进安装包：没有权利方再分发许可，放弃。
- 继续要求用户安装完整 Control Center：保留应用目录外前置依赖，与目标不符。
- 让应用首次需要 MSR 时临时安装 PawnIO：不能覆盖安装阶段的系统依赖状态，且增加运行时失败路径；改为安装器统一管理。
- 保留探测 CLI 独立安装 PawnIO：形成第二套安装路径与依赖来源，已删除。
