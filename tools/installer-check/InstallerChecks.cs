using System;
using System.Diagnostics;
using System.IO;
using System.Linq;
using System.Reflection;
using System.Security.AccessControl;
using System.Security.Principal;
using System.Threading;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Media;
using System.Windows.Media.Imaging;
using System.Windows.Threading;
using ColorfulControlCenter.Installer;

internal static partial class InstallerChecks
{
    private static string root;
    private static int assertions;

    [STAThread]
    private static int Main(string[] arguments)
    {
        root = Path.GetFullPath(arguments[0]);
        Environment.SetEnvironmentVariable("CCC_INSTALLER_CHECK_ROOT", root);
        string temporary = Path.Combine(root, "temp");
        Directory.CreateDirectory(temporary);
        Environment.SetEnvironmentVariable("TEMP", temporary);
        Environment.SetEnvironmentVariable("TMP", temporary);
        var app = new Application { ShutdownMode = ShutdownMode.OnExplicitShutdown };
        System.Threading.SynchronizationContext.SetSynchronizationContext(new DispatcherSynchronizationContext());
        try
        {
            CheckTransitions();
            CheckCompactLocation();
            CheckReplacementConfirmation();
            if (arguments.Length > 1 && arguments[1] == "render")
            {
                CheckLayout();
                File.WriteAllText(Path.Combine(root, "result.json"),
                    "{\"passed\":true,\"renderOnly\":true,\"assertions\":" + assertions + "}");
                return 0;
            }
            CheckPaths();
            CheckDriverProvisioning();
            CheckWizard();
            CheckUnavailableLocation();
            CheckRecoveredLocation();
            CheckFailure("failure");
            CheckFailure("check-failed");
            CheckFailure("missing");
            CheckFailure("tampered");
            CheckControllerShutdown();
            CheckControllerVeto();
            CheckElevatedExitScope();
            CheckNativeUninstall();
            CheckFixtureBoundary();
            File.WriteAllText(Path.Combine(root, "result.json"),
                "{\"passed\":true,\"assertions\":" + assertions + ",\"engine\":\"isolated NSIS\",\"realInstallation\":false}");
            return 0;
        }
        catch (Exception error)
        {
            File.WriteAllText(Path.Combine(root, "failure.txt"), error.ToString());
            return 1;
        }
        finally { app.Shutdown(); }
    }

    private static void CheckLayout()
    {
        var completion = new System.Threading.Tasks.TaskCompletionSource<bool>();
        IProgress<InstallProgress> report = null;
        var window = Window(null, path => { throw new Exception("Preview must not launch"); }, (request, progress, confirm) => {
            report = progress;
            progress.Report(new InstallProgress { Phase = "正在准备安装文件", Fraction = 0.35 });
            return completion.Task;
        });
        var size = new Size(window.ActualWidth, window.ActualHeight);
        var previewPath = SummaryPath(window);
        previewPath.Text = @"C:\Apps\Colorful Control Center";
        previewPath.ToolTip = previewPath.Text;
        Capture(window, "01-confirm");
        CheckButtonCorners(Field<Button>(window, "primary"), (CornerRadius)window.FindResource("ActionCorner"));
        CheckButtonCorners(Field<Button>(window, "changeLocation"), (CornerRadius)window.FindResource("ControlCorner"));
        CheckGlassButtons(window);
        CheckBundledFonts(window);
        CheckFooter(window);
        SelectLocation(window, "relative");
        Click(window, "primary");
        CheckLocationDisclosure(window);
        Capture(window, "02-directory-error-expanded");
        Field<TextBox>(window, "directoryBox").Text = Path.Combine(root, "中文安装位置-用于验证长路径省略");
        Assert(!Field<Expander>(window, "locationErrorDetails").IsVisible, "Editing clears the previous directory error button");
        Capture(window, "02-edit-location");
        CheckFixedSize(window, size);
        Click(window, "primary");
        Capture(window, "03-installing");
        CheckFixedSize(window, size);
        Assert(Field<TextBlock>(window, "heading").Text == "正在准备安装文件"
            && Field<TextBlock>(window, "progressValue").Text == "35%", "Real percentage is scoped to file preparation");
        var bar = Field<ProgressBar>(window, "progressBar");
        var track = (FrameworkElement)bar.Template.FindName("PART_Track", bar);
        var fill = (FrameworkElement)bar.Template.FindName("PART_Indicator", bar);
        Assert(track.ActualWidth > 0 && Math.Abs(fill.ActualWidth / track.ActualWidth - 0.35) < 0.01,
            "Rendered progress bar advances by the reported amount");
        report.Report(new InstallProgress { Phase = "正在安装程序" });
        Capture(window, "03-installing-indeterminate");
        completion.SetResult(true);
        Wait(window);
        Capture(window, "04-complete");
        CheckButtonCorners(Field<Button>(window, "secondary"), (CornerRadius)window.FindResource("ActionCorner"));
        CheckFooter(window, hasSecondary: true);
        CheckFixedSize(window, size);
        window.Close();
        var failure = Window(null, path => { throw new Exception("Preview must not launch"); }, (request, progress, confirm) => {
            var task = new System.Threading.Tasks.TaskCompletionSource<bool>();
            task.SetException(new InstallFailure(new IOException("安装被中断，请确认目录权限后重试。"),
                Path.Combine(root, "preview-install.log")));
            return task.Task;
        });
        SelectLocation(failure, Path.Combine(root, "failure-preview"));
        Click(failure, "primary");
        Capture(failure, "05-failure");
        CheckFooter(failure, hasSecondary: true);
        CheckFixedSize(failure, size);
        var errorDetails = Field<StackPanel>(failure, "body").Children.OfType<Expander>().Single();
        OpenErrorDetails(errorDetails);
        Capture(failure, "06-diagnostics");
        CheckFooter(failure, hasSecondary: true);
        ToggleErrorDetails(errorDetails);
        Assert(!errorDetails.IsExpanded && !((FrameworkElement)errorDetails.Content).IsVisible,
            "The same information button hides the diagnostics again");
        CheckFixedSize(failure, size);
        failure.Close();
    }

    private static void CheckFixedSize(InstallerWindow window, Size size)
    {
        Assert(window.SizeToContent == SizeToContent.Manual && window.MinWidth == window.MaxWidth
            && window.MinHeight == window.MaxHeight, "The installer fixes its window bounds at startup");
        Assert(new Size(window.ActualWidth, window.ActualHeight) == size,
            "Window size remains unchanged at " + Field<TextBlock>(window, "heading").Text);
    }

    private static void CheckButtonCorners(Button button, CornerRadius requested)
    {
        var surface = (Border)button.Template.FindName("Surface", button);
        var focusRing = (Border)button.Template.FindName("FocusRing", button);
        var expected = new CornerRadius(Math.Min(requested.TopLeft, Math.Min(surface.ActualWidth, surface.ActualHeight) / 2));
        Assert(surface.CornerRadius == expected && focusRing.CornerRadius == expected,
            "The button surface and focus ring use the shared radius within rendered bounds: " + button.Content);
    }

    private static void CheckPaths()
    {
        foreach (string invalid in new[] { "", "relative", @"C:relative", @"C:\", "C:\\bad\nfolder",
            "C:\\quoted\"folder", @"C:\bad.\folder", @"C:\bad:folder", @"\\server\share\folder" })
        {
            bool rejected = false;
            try { InstallationRequest.Create(invalid); }
            catch (ArgumentException) { rejected = true; }
            Assert(rejected, "Invalid path rejected: " + invalid);
        }
        string occupied = Path.Combine(root, "unrelated");
        Directory.CreateDirectory(occupied);
        File.WriteAllText(Path.Combine(occupied, "keep.txt"), "untouched");
        bool refused = false;
        try { InstallationRequest.Create(occupied); } catch (ArgumentException) { refused = true; }
        Assert(refused && File.ReadAllText(Path.Combine(occupied, "keep.txt")) == "untouched", "Unrelated folder preserved");
        var request = InstallationRequest.Create(Path.Combine(root, "中文 安装路径"));
        Assert(request.EngineArguments() == "/S /D=" + request.Directory, "NSIS directory is last and unquoted");
        Assert(!Directory.Exists(request.Directory), "Confirming a new path does not create it");
        RejectPath(Path.Combine(occupied, "keep.txt", "child"), "包含文件");
        RejectPath(Path.Combine(root, new string('x', 220 - root.Length)), "220 个字符");
        var drives = DriveInfo.GetDrives();
        var unused = Enumerable.Range('D', 'Z' - 'D' + 1).Select(letter => (char)letter)
            .FirstOrDefault(letter => !drives.Any(drive => Char.ToUpperInvariant(drive.Name[0]) == letter));
        if (unused != '\0') RejectPath(unused + @":\ColorfulControlCenter", "安装磁盘不可用");
        CheckWriteAccess();
    }

    private static void CheckWriteAccess()
    {
        var directory = Directory.CreateDirectory(Path.Combine(root, "read-only-target"));
        var restricted = directory.GetAccessControl(AccessControlSections.Access);
        string original = restricted.GetSecurityDescriptorSddlForm(AccessControlSections.Access);
        using (var identity = WindowsIdentity.GetCurrent())
            restricted.AddAccessRule(new FileSystemAccessRule(identity.User,
                FileSystemRights.CreateFiles | FileSystemRights.CreateDirectories, AccessControlType.Deny));
        directory.SetAccessControl(restricted);
        try
        {
            RejectPath(directory.FullName, "无法写入此文件夹");
            RejectPath(Path.Combine(directory.FullName, "new", "installation"), "无法在上级目录新建");
            Assert(!directory.EnumerateFileSystemInfos().Any(), "Permission checks leave the target untouched");
        }
        finally
        {
            restricted.SetSecurityDescriptorSddlForm(original, AccessControlSections.Access);
            directory.SetAccessControl(restricted);
        }
        Assert(InstallationRequest.Create(directory.FullName).Directory == directory.FullName,
            "The same directory is accepted after write access is restored");
    }

    private static void RejectPath(string path, string message)
    {
        try { InstallationRequest.Create(path); }
        catch (ArgumentException error)
        {
            Assert(error.Message.Contains(message), "Path error identifies the problem: " + error.Message);
            return;
        }
        Assert(false, "Path unexpectedly passed validation: " + path);
    }

    private static InstallerWindow Window(string existing, Action<string> launch,
        Func<InstallationRequest, IProgress<InstallProgress>, Func<bool>, System.Threading.Tasks.Task<bool>> run = null,
        Size? workArea = null)
    {
        var window = new InstallerWindow(existing, run ?? new InstallerEngine(IsolatedDriverProvisioning).Run, launch, workArea) {
            ShowActivated = false, ShowInTaskbar = false, Left = -20000, Top = -20000,
            WindowStartupLocation = WindowStartupLocation.Manual,
        };
        window.Show();
        Pump();
        return window;
    }

    private static void CheckWizard()
    {
        int launches = 0;
        var window = Window(null, path => {
            launches++;
            if (launches == 1) throw new IOException("模拟启动失败");
        });
        Capture(window, "01-confirm");
        Assert(Stage(window) == InstallerStep.Confirm && (string)Field<Button>(window, "primary").Content == "安装"
            && Field<TextBox>(window, "directoryBox") == null, "First page presents a direct install action and folder summary");
        string target = Path.Combine(root, "中文 安装位置");
        SelectLocation(window, "relative");
        Click(window, "primary");
        CheckLocationDisclosure(window);
        Capture(window, "02-invalid-path");
        Field<TextBox>(window, "directoryBox").Text = target;
        Assert(!Field<Expander>(window, "locationErrorDetails").IsVisible, "Editing clears stale path feedback");
        Capture(window, "03-location");
        Environment.SetEnvironmentVariable("CCC_INSTALLER_CHECK_GATE", "wait");
        Click(window, "primary");
        Assert(Field<bool>(window, "busy") && !Field<Button>(window, "primary").IsEnabled,
            "Install locks duplicate action; state=" + Stage(window) + "; " + Field<Exception>(window, "failure"));
        Assert(!Field<Button>(window, "primary").IsVisible && !Field<Button>(window, "secondary").IsVisible,
            "Installing exposes only status and progress");
        window.Close();
        Assert(window.IsVisible, "Closing is blocked while engine is active");
        Capture(window, "04-installing");
        File.WriteAllText(Path.Combine(root, "release-engine"), "continue isolated engine");
        Environment.SetEnvironmentVariable("CCC_INSTALLER_CHECK_GATE", null);
        Wait(window);
        Assert(Stage(window) == InstallerStep.Complete && window.ExitCode == 0, "Real fixture process reaches completion");
        Assert(launches == 0, "Completion never launches automatically");
        Assert(!Field<Button>(window, "primary").IsDefault && !Field<Button>(window, "secondary").IsDefault
            && (string)Field<Button>(window, "secondary").Content == "关闭", "Completion acts only on the focused button");
        Assert(File.Exists(Path.Combine(target, "colorful-control-center.exe")), "Native NSIS honors /D with spaces and Chinese");
        Capture(window, "05-complete");
        Click(window, "primary");
        Assert(launches == 1 && window.IsVisible && window.ExitCode == 0, "Launch failure preserves installed success and retry");
        Capture(window, "06-launch-failed");
        Click(window, "primary");
        Assert(launches == 2 && !window.IsVisible, "Explicit launch can retry");
        var update = Window(target, path => { throw new Exception("Must not launch"); }, workArea: new Size(760, 500));
        Assert(Field<TextBox>(update, "directoryBox") == null && (string)Field<Button>(update, "primary").Content == "更新"
            && FindButton((DependencyObject)update.Content, "打开目录") != null, "Existing installation keeps its location");
        Capture(update, "07-existing-small", 1.5);
        update.Close();
        File.WriteAllText(Path.Combine(target, "colorful-control-center.exe"), "changed");
        bool mismatch = false;
        try { InstallerEngine.VerifyInstallation(target); } catch (IOException) { mismatch = true; }
        Assert(mismatch, "Stale or changed executable cannot pass completion verification");
    }

    private static void CheckUnavailableLocation()
    {
        string old = Directory.CreateDirectory(Path.Combine(root, "unavailable-location")).FullName;
        string keep = Path.Combine(old, "keep.txt");
        File.WriteAllText(keep, "unrelated");
        var window = Window(old, path => { throw new Exception("Must not launch"); });
        var box = Field<TextBox>(window, "directoryBox");
        Assert(!box.IsReadOnly && box.Text.Length == 0 && FindButton((DependencyObject)window.Content, "浏览…") != null,
            "An unavailable registered location offers a different directory");
        Capture(window, "location-recovery");
        box.Text = old;
        Click(window, "primary");
        Assert(Stage(window) == InstallerStep.Confirm && Field<TextBlock>(window, "locationError").Text.Contains("空文件夹"),
            "Recovery will not reuse a directory containing unrelated files");
        string target = Path.Combine(root, "恢复 中文目录");
        box.Text = target;
        Click(window, "primary");
        Wait(window);
        Assert(window.ExitCode == 0 && File.Exists(Path.Combine(target, Product.ApplicationFileStem + ".exe"))
            && File.ReadAllText(keep) == "unrelated", "Recovery installs into the confirmed location and preserves old files");
        window.Close();
    }

    private static void CheckRecoveredLocation()
    {
        string old = Path.Combine(root, "restored-location");
        SeedInstalledFiles(old);
        int calls = 0;
        var window = Window(old, path => { throw new Exception("Must not launch"); }, (request, progress, confirm) => {
            calls++;
            Assert(request.Directory == old, "Restored installation receives an in-place update");
            return System.Threading.Tasks.Task.FromResult(false);
        });
        Assert(Field<TextBox>(window, "directoryBox") == null, "Usable registered location is read-only");
        File.Delete(Path.Combine(old, Product.ApplicationFileStem + ".exe"));
        Click(window, "primary");
        Assert(calls == 0 && Field<TextBox>(window, "directoryBox") != null,
            "A location lost before confirmation becomes editable without submitting");
        SeedInstalledFiles(old);
        Field<TextBox>(window, "directoryBox").Text = Path.Combine(root, "alternative");
        Click(window, "primary");
        Assert(calls == 0 && Field<string>(window, "selectedDirectory") == old
            && Field<TextBox>(window, "directoryBox") == null, "Recovery rechecks the original before accepting a replacement");
        Click(window, "primary");
        Assert(calls == 1, "Updating the restored location requires explicit confirmation");
        window.Close();
    }

    private static void CheckReplacementConfirmation()
    {
        string folder = Path.Combine(root, "unregistered-installation");
        SeedInstalledFiles(folder);
        int submits = 0;
        var window = Window(null, path => { throw new Exception("Must not launch"); }, (request, progress, confirm) => {
            submits++;
            Assert(request.Directory == folder && request.ReplacesInstallation, "Explicit replacement targets the reviewed folder");
            return System.Threading.Tasks.Task.FromResult(false);
        });
        SelectLocation(window, folder);
        Click(window, "primary");
        Assert(submits == 0 && Stage(window) == InstallerStep.Confirm
            && (string)Field<Button>(window, "primary").Content == "替换并安装", "Existing files require an explicit replacement action");
        Click(window, "primary");
        Assert(submits == 1, "Confirming the replacement invokes the installer once");
        window.Close();
    }

    private static void SeedInstalledFiles(string folder)
    {
        Directory.CreateDirectory(folder);
        File.WriteAllText(Path.Combine(folder, Product.ApplicationFileStem + ".exe"), "installed controller fixture");
        File.WriteAllText(Path.Combine(folder, "uninstall.exe"), "installed uninstaller fixture");
    }

    private static void CheckFailure(string mode)
    {
        Environment.SetEnvironmentVariable("CCC_INSTALLER_CHECK_RESULT", mode);
        var window = Window(null, path => { throw new Exception("Must not launch"); });
        SelectLocation(window, Path.Combine(root, mode));
        Click(window, "primary");
        Wait(window);
        Assert(Stage(window) == InstallerStep.Install && window.ExitCode != 0, mode + " is never completed");
        var error = Field<Exception>(window, "failure") as InstallFailure;
        Assert(error != null && File.Exists(error.LogPath), mode + " preserves structured log location");
        if (mode == "failure") Assert(error.EngineExitCode == 23, "Unclassified engine failure retains its exit code");
        if (mode == "check-failed")
        {
            Assert(error.EngineExitCode == Product.ProcessCheckFailedExitCode, "Check failures retain their dedicated code");
            Assert(Field<TextBlock>(window, "heading").Text == "安装未完成", "Check failure differs from a running controller");
        }
        if (mode == "tampered")
        {
            string log = File.ReadAllText(error.LogPath);
            Assert(log.Contains("ExpectedSHA256") && log.Contains("ActualSHA256") && log.Contains("ApplicationPath"),
                "Checksum failure retains exact expected/actual digest and target path");
            string diagnostic = InstallerDiagnostics.Describe(error);
            Assert(diagnostic.Contains("ExpectedSHA256") && diagnostic.Contains("ActualSHA256"),
                "Copied diagnostic retains structured details without parsing UI copy");
        }
        Assert(Directory.GetFiles(Path.Combine(root, "temp"), "install.log", SearchOption.AllDirectories).Length > 0,
            mode + " writes diagnostic log");
        Capture(window, "08-" + mode);
        Environment.SetEnvironmentVariable("CCC_INSTALLER_CHECK_RESULT", null);
        if (mode == "missing")
        {
            Click(window, "secondary");
            Assert(Field<TextBox>(window, "directoryBox").Text == Path.Combine(root, mode), "Return keeps partial-install target");
        }
        Click(window, "primary");
        Wait(window);
        Assert(Stage(window) == InstallerStep.Complete && window.ExitCode == 0, mode + " retries successfully");
        Click(window, "secondary");
        Assert(!window.IsVisible, "Finish closes without application launch");
    }

    private static void Wait(InstallerWindow window)
    {
        var time = Stopwatch.StartNew();
        while (Field<bool>(window, "busy") && time.ElapsedMilliseconds < 90000) Pump();
        Assert(!Field<bool>(window, "busy"), "Engine completed within fixture timeout");
    }

    private static void Pump()
    {
        var frame = new DispatcherFrame();
        var timer = new DispatcherTimer(DispatcherPriority.Background) { Interval = TimeSpan.FromMilliseconds(20) };
        timer.Tick += delegate { timer.Stop(); frame.Continue = false; };
        timer.Start();
        Dispatcher.PushFrame(frame);
    }

    private static void CheckNativeUninstall()
    {
        string target = Path.Combine(root, "原生卸载 路径");
        var window = Window(null, path => { throw new Exception("Must not launch"); });
        SelectLocation(window, target);
        Click(window, "primary");
        Wait(window);
        Assert(window.ExitCode == 0, "Native uninstall fixture was installed and verified");
        Click(window, "secondary");
        string keep = Path.Combine(target, "keep.txt");
        File.WriteAllText(keep, "unrelated content");
        string uninstaller = Path.Combine(target, "uninstall.exe");
        using (var process = Process.Start(new ProcessStartInfo(uninstaller, "/S _?=" + target) {
            UseShellExecute = false, CreateNoWindow = true,
        }))
        {
            if (!process.WaitForExit(30000)) throw new Exception("Native uninstall fixture timed out");
            Assert(process.ExitCode == 0, "Real NSIS uninstaller completed");
        }
        Assert(!File.Exists(Path.Combine(target, "colorful-control-center.exe")), "Native uninstaller removed its application");
        Assert(File.ReadAllText(keep) == "unrelated content", "Native uninstall preserved unrelated data");
        File.Delete(uninstaller);
    }

    private static void CheckFixtureBoundary()
    {
        string outside = Path.Combine(Path.GetDirectoryName(root), "rejected-" + Guid.NewGuid().ToString("N"));
        using (var process = Process.Start(new ProcessStartInfo(Path.Combine(root, "engine-fixture.exe"), "/S /D=" + outside) {
            UseShellExecute = false, CreateNoWindow = true,
        }))
        {
            if (!process.WaitForExit(30000)) throw new Exception("Fixture boundary check timed out");
            Assert(process.ExitCode == 92, "NSIS fixture rejected a target outside its private root");
        }
        Assert(!Directory.Exists(outside), "Rejected target was never created");
    }

    private static void Capture(InstallerWindow window, string name, double scale = 1, bool settle = true)
    {
        if (settle) Settle(window);
        Pump();
        CaptureContent(window, name, scale);
        if (!Field<bool>(window, "busy"))
            Assert(Field<Button>(window, "primary").ActualHeight >= 40, "Action remains visible: " + name);
    }

    private static void CaptureContent(Window window, string name, double scale)
    {
        window.UpdateLayout();
        var content = (FrameworkElement)window.Content;
        var bitmap = new RenderTargetBitmap((int)(content.ActualWidth * scale), (int)(content.ActualHeight * scale),
            96 * scale, 96 * scale, PixelFormats.Pbgra32);
        bitmap.Render(content);
        var encoder = new PngBitmapEncoder();
        encoder.Frames.Add(BitmapFrame.Create(bitmap));
        using (var file = File.Create(Path.Combine(root, name + ".png"))) encoder.Save(file);
    }

    private static T Field<T>(object instance, string name)
    {
        return (T)instance.GetType().GetField(name, BindingFlags.Instance | BindingFlags.NonPublic).GetValue(instance);
    }

    private static InstallerStep Stage(InstallerWindow window)
    {
        return Field<InstallerStep>(window, "step");
    }

    private static void SelectLocation(InstallerWindow window, string directory)
    {
        Click(window, "changeLocation");
        Field<TextBox>(window, "directoryBox").Text = directory;
    }

    private static void Click(InstallerWindow window, string name)
    {
        Field<Button>(window, name).RaiseEvent(new RoutedEventArgs(Button.ClickEvent));
        Pump();
    }

    private static void Assert(bool passed, string description)
    {
        if (!passed) throw new Exception(description);
        assertions++;
    }
}
