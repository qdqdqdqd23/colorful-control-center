using System;
using System.ComponentModel;
using System.Diagnostics;
using System.IO;
using Microsoft.Win32;

namespace ColorfulControlCenter.Installer
{
    internal static class PawnIoProvisioner
    {
        private const int AccessCancelled = 1223;
        private const string ServiceRegistryKey = @"SYSTEM\CurrentControlSet\Services\PawnIO";

        internal static bool IsServiceInstalled()
        {
            using (var key = Registry.LocalMachine.OpenSubKey(ServiceRegistryKey, false))
                return key != null;
        }

        internal static int InstallElevated(string setupPath)
        {
            var launch = new ProcessStartInfo(setupPath) {
                UseShellExecute = true,
                Verb = "runas",
                Arguments = Product.PawnIoInstallArguments,
                WorkingDirectory = Path.GetDirectoryName(setupPath),
            };
            Process process;
            try { process = Process.Start(launch); }
            catch (Win32Exception error)
            {
                if (error.NativeErrorCode == AccessCancelled)
                    throw new IOException("需要管理员授权才能安装 CPU 调校驱动。", error);
                throw new IOException("无法启动 CPU 调校驱动安装程序：" + error.Message, error);
            }
            if (process == null) throw new IOException("CPU 调校驱动安装程序未能启动。");
            using (process)
            {
                process.WaitForExit();
                return process.ExitCode;
            }
        }

        internal static bool Ensure(string setupPath, Func<bool> isInstalled, Func<string, int> install,
            Action<string> log)
        {
            if (isInstalled())
            {
                log("PawnIO service already installed.");
                return false;
            }
            log("Installing PawnIO " + Product.PawnIoVersion + ".");
            int code = install(setupPath);
            if (code == 0)
                log("PawnIO installer completed.");
            else if (code == Product.PawnIoRebootRequiredExitCode)
                log("PawnIO installer completed; a restart is required.");
            else
                throw new IOException("CPU 调校驱动安装失败（退出码 " + code + "）。");
            if (!isInstalled()) throw new IOException("CPU 调校驱动安装后未找到 PawnIO 服务。");
            return code == Product.PawnIoRebootRequiredExitCode;
        }
    }
}
