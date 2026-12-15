# PawnIO 随安装包分发的组件

安装后的 `third-party\pawnio\` 目录保留本说明、许可证和对应源码。

## 安装器与驱动

- `PawnIO_setup.exe` 是 PawnIO Setup 2.2.0 官方发布文件，原样使用，不修改。
  - 来源：https://github.com/namazso/PawnIO.Setup/releases/download/2.2.0/PawnIO_setup.exe
  - SHA-256：`1f519a22e47187f70a1379a48ca604981c4fcf694f4e65b734aaa74a9fba3032`
  - Authenticode 签名有效，签名者为 `namazso.eu`。
  - 安装器声明 “This installer can be redistributed unmodified.”
  - 安装器内置 PawnIO 2.2.0 的 `PawnIO.sys`、`PawnIOLib.dll` 和 `PawnIOUtil.exe`。

## 对应源码

- `PawnIO-2.2.0-source.zip`：PawnIO 2.2.0（提交 `5cdf470831fdfff3f7f1d06363ca6b230f3bf35a`）源码，来自
  https://github.com/namazso/PawnIO/archive/refs/tags/2.2.0.zip 。编译前把下一个归档解压到其中的 `PawnPP/` 目录。
- `PawnPP-e64e4c37b2d8ba0d8ee57205faf8183aee12c438-source.zip`：PawnIO 2.2.0 声明的 PawnPP 子模块源码，来自
  https://github.com/namazso/PawnPP/archive/e64e4c37b2d8ba0d8ee57205faf8183aee12c438.zip 。
- `PawnIO.Modules-0.2.11-source.zip`：PawnIO.Modules 0.2.11 源码，来自
  https://github.com/namazso/PawnIO.Modules/archive/refs/tags/0.2.11.zip 。应用内嵌的 `src-tauri/assets/IntelMSR.bin`
  由其中的 `IntelMSR.p` 编译。

## 许可证

- `COPYING-PawnIO.txt` 与 `README-PawnIO.md`：PawnIO 的 GPL-2.0-or-later 文本及附加链接例外。
- `COPYING-IntelMSR.txt` 与 `README-PawnIO-Modules.md`：IntelMSR 模块的 LGPL-2.1-or-later 文本。
- `LICENSE-PawnPP.txt`：PawnIO 使用的 PawnPP 子模块的 MPL-2.0 文本。
