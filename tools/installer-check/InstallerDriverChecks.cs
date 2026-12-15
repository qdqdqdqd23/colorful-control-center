using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Threading.Tasks;
using System.Windows;
using System.Windows.Controls;
using ColorfulControlCenter.Installer;

internal static partial class InstallerChecks
{
    private static Task<bool> IsolatedDriverProvisioning(string setupPath, IProgress<InstallProgress> progress,
        StreamWriter log)
    {
        Assert(File.Exists(setupPath) && InstallerEngine.Hash(setupPath) == Product.PawnIoSetupSha256,
            "Extracted PawnIO installer matches the pinned digest");
        log.WriteLine("Isolated installer check skipped system driver provisioning.");
        return Task.FromResult(false);
    }

    private static void CheckDriverProvisioning()
    {
        string setup = Path.Combine(root, "PawnIO-fixture.exe");
        File.WriteAllText(setup, "isolated PawnIO fixture");
        var messages = new List<string>();
        bool installed = false;
        int calls = 0;
        int exitCode = 0;
        Func<bool> serviceInstalled = delegate { return installed; };
        Func<string, int> install = delegate(string path) {
            calls++;
            Assert(path == setup, "Provisioning passes the extracted PawnIO installer");
            installed = true;
            return exitCode;
        };

        bool restart = PawnIoProvisioner.Ensure(setup, serviceInstalled, install, messages.Add);
        Assert(!restart && calls == 1 && installed && messages.Any(value => value.Contains("Installing PawnIO")),
            "Missing PawnIO service installs once");
        restart = PawnIoProvisioner.Ensure(setup, serviceInstalled, install, messages.Add);
        Assert(!restart && calls == 1 && messages.Any(value => value.Contains("already installed")),
            "Existing PawnIO service skips setup");

        installed = false;
        exitCode = Product.PawnIoRebootRequiredExitCode;
        restart = PawnIoProvisioner.Ensure(setup, serviceInstalled, install, messages.Add);
        Assert(restart && installed, "PawnIO reboot-required result remains successful and requests a restart");

        installed = false;
        exitCode = 23;
        bool rejected = false;
        try { PawnIoProvisioner.Ensure(setup, serviceInstalled, install, messages.Add); }
        catch (IOException error) { rejected = error.Message.Contains("23"); }
        Assert(rejected, "Unexpected PawnIO exit code fails installation");

        installed = false;
        exitCode = 0;
        rejected = false;
        Func<bool> serviceMissing = delegate { return false; };
        try { PawnIoProvisioner.Ensure(setup, serviceMissing, install, messages.Add); }
        catch (IOException error) { rejected = error.Message.Contains("未找到 PawnIO 服务"); }
        Assert(rejected, "Missing PawnIO service after install fails installation");

        CheckDriverFailure();
        CheckRestartCompletion();
    }

    private static void CheckDriverFailure()
    {
        var failing = new InstallerEngine(delegate(string setupPath, IProgress<InstallProgress> progress, StreamWriter log) {
            Assert(File.Exists(setupPath) && InstallerEngine.Hash(setupPath) == Product.PawnIoSetupSha256,
                "Failing provisioning still verifies the embedded PawnIO installer");
            return Task.FromException<bool>(new IOException("模拟 CPU 调校驱动安装失败"));
        });
        string target = Path.Combine(root, "driver-failure");
        var window = new InstallerWindow(null, failing.Run, path => { throw new Exception("Must not launch"); }) {
            ShowActivated = false, ShowInTaskbar = false, Left = -20000, Top = -20000,
            WindowStartupLocation = WindowStartupLocation.Manual,
        };
        window.Show();
        Pump();
        SelectLocation(window, target);
        Click(window, "primary");
        Wait(window);
        Assert(Stage(window) == InstallerStep.Install && window.ExitCode != 0,
            "Driver failure never marks the overall installation complete");
        var failure = Field<Exception>(window, "failure") as InstallFailure;
        Assert(failure != null && failure.Message.Contains("模拟 CPU 调校驱动安装失败")
            && File.ReadAllText(failure.LogPath).Contains("模拟 CPU 调校驱动安装失败"),
            "Driver failure preserves its message and diagnostic log");
        Assert(File.Exists(Path.Combine(target, Product.ApplicationFileStem + ".exe")),
            "Driver failure occurs after the application payload was installed");
        window.Close();
    }

    private static void CheckRestartCompletion()
    {
        var completion = new TaskCompletionSource<bool>();
        IProgress<InstallProgress> report = null;
        var window = Window(null, delegate { throw new Exception("Must not launch"); },
            delegate(InstallationRequest request, IProgress<InstallProgress> progress, Func<bool> confirm) {
                report = progress;
                return completion.Task;
            });
        SelectLocation(window, Path.Combine(root, "driver-restart"));
        Click(window, "primary");
        report.Report(new InstallProgress { Phase = "安装完成", RestartRequired = true });
        Pump();
        completion.SetResult(true);
        Wait(window);
        Assert(Stage(window) == InstallerStep.Complete && window.ExitCode == 0,
            "Restart-required driver installation still completes");
        var body = Field<StackPanel>(window, "body");
        Assert(body.Children.OfType<TextBlock>().Any(text => text.Text == "重启电脑后即可使用 CPU 实时调校。"),
            "Completion explains the pending restart");
        window.Close();
    }
}
