# Agent Note: 插电功耗分配与平台平均目标

Status: implemented

## 问题

七彩虹游戏本已有 CPU 封装、NVIDIA 独显和 Intel Psys 平台功耗读数。用户需要在已选的原厂预设下限制 CPU，为独显留出余量，同时知道哪些机型允许直接指定独显瓦数。

## 决策

在「性能与散热」的 CPU 和 GPU 调校卡下方设置通栏「功耗分配」，设备分配共用一次预览和确认。会话绑定交流供电、原厂预设和所选硬件。CPU 通过已有签名 PawnIO 模块设置和回读 PL1、PL2，保留功率字段以外的数据。GPU 使用同一 UUID 的 NVML 请求上限和可设置范围；执行上限用于展示。实际设置调用明确不支持时，该连接保留读数并转为只读。[NVML 功耗字段](https://docs.nvidia.com/deploy/nvml-api/latest/api/group__nvmlFieldValueEnums.html) · [NVML 设置功耗上限](https://docs.nvidia.com/deploy/nvml-api/latest/api/group__nvmlDeviceCommands.html)

可配置的瓦数均在功耗分配卡通过滑块设置。锁定 CPU 与 GPU 合计时，以整数毫瓦固定 CPU 持续上限与 GPU 请求上限之和，双向移动只在两台设备的共同可调范围内分配。PL2 仍控制瞬时突发，整机平均目标仍使用独立的平台读数。拖动只改变草稿，统一预览和确认后才写入设备。

通栏卡直接呈现整机平均功耗目标、CPU 和 GPU 上限，宽窗三列，中等窗口并排的 CPU 和 GPU 共用同一组网格行，窄窗按阅读顺序回流。并排时分别对齐标题、回读或模式、开关、状态说明、主调节值和滑轨。整机合计瓦数归读数行，三个开关各自左置标签、右置开关并共用一行。长提示在开关下方独立换行，短时上限和确认条目位于主滑轨下方。卡头用铜色渐变和静态等轴测供电板插画，板上的铜绕组、电容与连接器参照公开的实物结构。下方三组用暖铜、CPU 紫与 GPU 青绿的浅色表面区分，沿用全局操作控件。插画不参与状态和输入。CPU 功耗区的一组 PL1、PL2 用于普通即时值、本次分配值或保存值。CPU 和 GPU 调校卡头各显示同一监控快照的实时频率和功耗，卡内各自调节电压偏移与频率偏移。CPU 电压和上限共用底层回读，独立选择应用方式、预览和提交字段。成功应用一个区域后，保留另一区域基线未变的草稿。GPU 执行上限和请求上限均在通栏卡查看，驱动提供完整范围时直接显示滑块。整机功耗区直接呈现两端的合计锁定与合计瓦数，整机平均目标选填。通栏卡底提供预览与停止恢复。

可选整机平均目标由原生后台根据 Psys 能量差调节 CPU，退到托盘继续运行。确认写入后重建采样基线，反馈逐次实读寄存器。每个约五秒的窗口按各读数实际覆盖的区间累计能量，预览和展示缓存不进入反馈。偏差超过 2 W 或目标的 2% 两者中的较大值时，逐步降低 CPU 上限，连续两窗有充足余量时小步回升。调整范围止于用户确认的两个上限。达到下限仍超出目标时明确报告。窗口和步长是本程序的控制策略。[Intel 平台功耗控制](https://edc.intel.com/content/www/us/en/design/products/platforms/details/raptor-lake-s/13th-generation-core-processors-datasheet-volume-1-of-2/015/platform-power-control/)

整机平均功耗目标取自用户草稿或会话确认值。滑轨采用 0.1–300 W 的固定编辑刻度，步长 0.1 W。未设置时只呈现空轨，点击、拖动、键盘调节或输入瓦数才生成草稿。输入框接受有效的正瓦数，超出刻度时显示精确值和范围提示。确认写入等待设备回读期间保留草稿显示，收到会话后显示生效目标。实测平均功耗在会话摘要独立刷新。

拖动整机平均功耗目标时，滑杆用共享提示浮层说明量程、精确输入、适配器额定功率和固件上限的含义。松开或取消拖动后收起提示，原生滑杆提供同一段可访问描述。

GPU 只有读数且无待编辑草稿时，整机与 CPU 成对排列，GPU 执行上限及不可调原因呈现为下方的紧凑摘要。驱动有可调请求值和范围时使用完整调节区。

每次写入先记录预期状态，写后回读。停止、异常、退出和重启恢复只处理仍归本会话的字段。原供电或档位不可确认时保留恢复记录。CPU 恢复先合并当前外部字段与本会话持有字段的原值，再校验合并结果。CPU 即时调节和档案在同一硬件写锁内核对逐字段归属。GPU 应用与恢复均记录实际回读值，回读不一致时保留归属并报告失败。若一次待确认写入只能读到来源不明的值，保留记录并提示恢复原请求值。可确认的外部改动从恢复范围中释放。

## 影响与验证

原生隔离测试覆盖新鲜样本、缺测、目标不可达、设备身份、供电和预设变化、单字段恢复、部分写入及进程中断。浏览器使用模拟 IPC 核对通栏卡的联合预览、独立分配、精确毫瓦、调校读数、宽窄窗布局和分区提交。

X15 AT 23 的 RTX 4060 Laptop 使用驱动 560.94、BIOS `1.07.16TCOLO2`、VBIOS `95.07.16.40.fe`。本机 NVML 返回 140 W 执行上限、115 W 默认上限及 5–140 W 范围。`nvmlDeviceGetPowerManagementMode`、`nvmlDeviceGetPowerManagementLimit` 和请求字段 192 都返回 `NVML_ERROR_NOT_SUPPORTED`。`nvmlDeviceSetPowerManagementLimit_v2` 符号存在，读取结果无法确认它在这张卡上的写入能力。此次设备核对为只读，实际限额写入、持续负载下平台功耗与游戏表现仍待真机验证。

## 笔记本手动 GPU 上限的接入条件

NVIDIA 官方的 NVML 接口区分软件请求、实际执行以及启动默认上限。写入接口要求支持该功能的设备和管理员权限。CCC 已实现 NVML 原值读取、目标校验、写后回读及恢复。5–140 W 的范围或导出的函数符号只能证明对应信息可读取，缺少请求值时无法建立可恢复的基线。[NVML 功耗字段](https://docs.nvidia.com/deploy/nvml-api/latest/api/group__nvmlFieldValueEnums.html) · [NVML v2 设置接口](https://docs.nvidia.com/deploy/nvml-api/620/api/group__nvmlDeviceQueries.html)

本机 NVAPI 可以初始化并枚举独显。`ClientPowerPoliciesGetInfo` 和 `ClientPowerPoliciesGetStatus` 均成功返回空表。系统中的 `ACPI\NVDA0820\NPCF` 已启动，但 Lenovo Legion Toolkit 封装所用的 `GetMasterInfo` 在本机驱动中不可解析，`Mode1Initialize(1)` 返回 `NVAPI_NVIDIA_DEVICE_NOT_FOUND`。因此这两个路径也未提供当前设定、目标范围及可验证恢复的组合。[NVAPIWrapper 功耗策略读取](https://github.com/falahati/NvAPIWrapper/blob/master/NvAPIWrapper/GPU/GPUPerformanceControl.cs) · [Lenovo Legion Toolkit NVPCF 封装](https://github.com/LenovoLegionToolkit-Team/NvAPIWrapper/blob/master/NvAPIWrapper/GPU/PcfPowerController.cs)

系统注册表的 DSDT 与此前反编译的表 SHA-256 一致。DSDT 两个模式入口会把档位表中的值写入当前预算字段，设置 CTGP、DTGP 等授权位并通知 NPCF。已核对的入口以模式为参数。NVIDIA Linux 开源驱动的 `PlatformRequestHandler` 从 SBIOS 读取平台模式及预算，这段实现可用于核对固件与驱动职责。[NVIDIA PlatformRequestHandler](https://github.com/NVIDIA/open-gpu-kernel-modules/blob/main/src/nvidia/src/kernel/platform/platform_request_handler_ctrl.c) · [Clevo 社区协议](https://github.com/SilverKurali/clevo-acpi-control/blob/main/docs/PROTOCOL.md)

后续只有在匹配的机型、固件及驱动上确认一条能读取原值、声明有效范围、写入后复查并恢复的接口，才接入现有预览、会话和恢复入口。验收包含一个低于原上限的目标、执行上限与持续负载下的变化，以及退出时恢复原请求。执行值和启动默认值各自仍为独立读数。

2026-12-03 本机自动试验在管理员权限下再次确认 NVML 请求值仍返回 `NVML_ERROR_NOT_SUPPORTED`。本次未发出原生功耗上限写入。NVAPI 频率控制在管理员下可写，普通权限试写返回 `NVAPI_INVALID_USER_PRIVILEGE`。四轮等节奏低占空比 CUDA 负载中，540 MHz 两轮的 GPU 平均功耗分别为 44.37 W、47.10 W，750 MHz 两轮分别为 42.03 W、44.11 W。低频轮的总体 GPU 利用率更高。该对照否定了在当前测试条件下把降低锁频当成必然降功耗的前提。核心偏移 −150 MHz 能写入并回读，对照开始即触发本次 86 °C 停测线，功耗效果没有得到验证。

原生限额继续作为正式的 GPU 瓦数设置路径。这一机型保持原生限额只读，固定锁频反馈方案暂不接入。所有临时锁频和偏移已逐字段恢复，独立复读确认核心和显存偏移均为 0 MHz、无锁频，执行上限为 140 W。

## 备选方案

签名模块开放 Psys 能量寄存器的读取，未开放平台限额寄存器 0x65C。社区在另一款 P15 23 上测得切换原厂档位会改变 CPU 和 GPU 功耗上限。型号间的档位与瓦数映射不可直接复用，原厂预设沿用本机回读。[PawnIO IntelMSR 模块](https://github.com/namazso/PawnIO.Modules/blob/0.2.11/IntelMSR.p) · [P15 23 社区实测](https://github.com/SilverKurali/clevo-acpi-control/releases)
