<p align="center"><img src="src-tauri/icons/128x128@2x.png" width="96" height="96" alt=""></p>

<h1 align="center">Colorful Control Center</h1>

<p align="center">An unofficial, open-source Windows control center for Colorful gaming laptops</p>
<p align="center"><strong>3.0.4</strong></p>
<p align="center"><a href="https://github.com/y4Nkk/colorful-control-center/releases/latest">Download for Windows x64</a> · <a href="README.md">简体中文</a></p>

Monitor your CPU, GPU, fans, battery and storage. Tune supported performance, cooling, lighting and display settings, then save the combinations you use as local profiles.

## Download and compatibility

The app targets Windows x64 on Colorful gaming laptops based on Clevo or LCFC chassis. The development reference is the Colorful 将星 X15 AT 23. Available controls vary by model, firmware and drivers. Setup bundles official PawnIO and installs it when missing. OEM controls load `InsydeDCHU.dll` from the installed `CCDCHUService` driver package supplied by Windows Update or an OEM package; key mapping still requires the separately licensed OEM filter driver package.

Download `ColorfulControlCenter_3.0.4_x64-setup.exe` from the [latest release](https://github.com/y4Nkk/colorful-control-center/releases/latest) and verify it against `SHA256SUMS.txt`. Setup requires .NET Framework 4.8.1 and can download WebView2 when needed. Existing users can check for updates in Settings → About.

## Screenshots

The desktop screenshots were captured from a 3.0.0 build using simulated hardware data and profiles. [Capture notes](docs/screenshots/README.md)

### Overview

![Current mode and live CPU and GPU readings](docs/screenshots/system-overview.png)

[Memory and storage](docs/screenshots/overview-capacity.png)

### Performance and cooling

![Performance presets, CPU and GPU tuning, and power allocation](docs/screenshots/performance.png)

[Cooling controls](docs/screenshots/fan-control.png) · [Fan curve editor](docs/screenshots/fan-curve.png)

### Keyboard and lighting

![Zone lighting and keyboard settings](docs/screenshots/keyboard-lighting.png)

### Power and profiles

![Battery status, Windows power plans, energy schedules and profile rules](docs/screenshots/power.png)

[Profile presets and preview](docs/screenshots/profiles.png)

### Device settings and peripheral batteries

![Display, graphics and input settings](docs/screenshots/device-configuration.png)

[Peripheral batteries](docs/screenshots/peripheral-battery.png) · [Appearance and application settings](docs/screenshots/settings.png)

## Documentation

- [Installation, upgrades and common questions (Chinese)](docs/getting-started.md)
- [3.0.4 release notes (Chinese)](CHANGELOG.md)
- [Hardware and installer validation checklist](docs/acceptance-checklist.md)
- [Development and builds](docs/development.md) · [UI design](DESIGN.md) · [Hardware architecture](docs/design.md)
- [Report an issue](https://github.com/y4Nkk/colorful-control-center/issues/new/choose) · [GPL-3.0 license](LICENSE)
