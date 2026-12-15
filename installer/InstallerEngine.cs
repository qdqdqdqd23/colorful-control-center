using System;
using System.Diagnostics;
using System.IO;
using System.Reflection;
using System.Security.Cryptography;
using System.Text;
using System.Threading.Tasks;

namespace ColorfulControlCenter.Installer
{
    internal sealed class InstallProgress
    {
        internal string Phase { get; set; }
        internal double? Fraction { get; set; }
        internal bool RestartRequired { get; set; }
    }

    internal sealed class InstallerEngine
    {
        private readonly Func<string, IProgress<InstallProgress>, StreamWriter, Task<bool>> provisionDriver;

        internal InstallerEngine()
            : this(ProvisionDriver) { }

        internal InstallerEngine(Func<string, IProgress<InstallProgress>, StreamWriter, Task<bool>> provisionDriver)
        {
            this.provisionDriver = provisionDriver;
        }

        internal async Task<bool> Run(InstallationRequest request, IProgress<InstallProgress> progress,
            Func<bool> confirmClose)
        {
            string staging = Path.Combine(Path.GetTempPath(), "ccc-setup-" + Guid.NewGuid().ToString("N"));
            Directory.CreateDirectory(staging);
            string logPath = Path.Combine(staging, "install.log");
            string engine = Path.Combine(staging, "engine.exe");
            string pawnIo = Path.Combine(staging, "PawnIO_setup.exe");
            using (var log = new StreamWriter(logPath, false, new UTF8Encoding(false)) { AutoFlush = true })
            {
                log.WriteLine(DateTimeOffset.Now + " | " + Product.Version + " | " + request.Directory);
                try
                {
                    await ExtractResource("CCC.Engine", engine, progress, "正在准备安装文件", true);
                    VerifyResource(engine, Product.EngineSha256, "安装引擎校验失败，请重新下载安装包。");
                    await ExtractResource("CCC.PawnIO", pawnIo, progress, "正在准备 CPU 调校驱动", false);
                    VerifyResource(pawnIo, Product.PawnIoSetupSha256, "CPU 调校驱动安装器校验失败，请重新下载安装包。");
                    log.WriteLine("Payloads verified.");
                    int? code = await InstallFilesWithRecovery(engine, request, progress, log, confirmClose);
                    if (!code.HasValue) return false;
                    if (code.Value != 0) throw new EngineExitFailure(code.Value);
                    progress.Report(new InstallProgress { Phase = "正在核对安装文件" });
                    VerifyInstallation(request.Directory);
                    log.WriteLine("Application hash and uninstaller verified.");
                    bool restartRequired = await provisionDriver(pawnIo, progress, log);
                    if (restartRequired)
                        progress.Report(new InstallProgress { Phase = "安装完成", RestartRequired = true });
                    log.WriteLine("Installation complete.");
                    return true;
                }
                catch (Exception error)
                {
                    log.WriteLine(InstallerDiagnostics.Describe(error));
                    throw new InstallFailure(error, logPath);
                }
                finally
                {
                    DeleteStagingFile(engine, log);
                    DeleteStagingFile(pawnIo, log);
                }
            }
        }

        private static async Task<int?> InstallFilesWithRecovery(string engine, InstallationRequest request,
            IProgress<InstallProgress> progress, StreamWriter log, Func<bool> confirmClose)
        {
            log.WriteLine("Starting NSIS.");
            progress.Report(new InstallProgress { Phase = "正在安装程序" });
            int code = await RunProcess(engine, request.EngineArguments());
            log.WriteLine("NSIS exit code: " + code);
            if (code != Product.ControllerRunningExitCode) return code;
            progress.Report(new InstallProgress { Phase = "等待确认关闭控制台" });
            if (!confirmClose())
            {
                log.WriteLine("User canceled before requesting controller exit.");
                return null;
            }
            progress.Report(new InstallProgress { Phase = "正在关闭控制台" });
            if (!await ReleaseController(request, log))
            {
                log.WriteLine("User canceled administrator authorization.");
                return null;
            }
            code = await RunProcess(engine, request.EngineArguments());
            log.WriteLine("NSIS exit code: " + code);
            return code;
        }

        private static async Task<bool> ReleaseController(InstallationRequest request, StreamWriter log)
        {
            try { return await Task.Run(() => ControllerShutdown.ReleaseExecutable(request.Directory, log.WriteLine)); }
            catch (Exception error) { throw new IOException(EngineExitFailure.ControllerExitInstructions, error); }
        }

        private static Task<bool> ProvisionDriver(string setupPath, IProgress<InstallProgress> progress, StreamWriter log)
        {
            progress.Report(new InstallProgress { Phase = "正在安装 CPU 调校驱动" });
            return Task.Run(() => PawnIoProvisioner.Ensure(setupPath, PawnIoProvisioner.IsServiceInstalled,
                PawnIoProvisioner.InstallElevated, delegate(string message) { log.WriteLine(message); }));
        }

        private static async Task ExtractResource(string resourceName, string outputPath,
            IProgress<InstallProgress> progress, string phase, bool showFraction)
        {
            using (var input = Assembly.GetExecutingAssembly().GetManifestResourceStream(resourceName))
            {
                if (input == null) throw new InvalidDataException("安装包缺少所需载荷，请重新下载。");
                if (!showFraction) progress.Report(new InstallProgress { Phase = phase });
                using (var output = File.Create(outputPath))
                {
                    var buffer = new byte[81920];
                    long copied = 0;
                    int count;
                    while ((count = await input.ReadAsync(buffer, 0, buffer.Length)) > 0)
                    {
                        await output.WriteAsync(buffer, 0, count);
                        copied += count;
                        if (showFraction)
                            progress.Report(new InstallProgress {
                                Phase = phase, Fraction = (double)copied / input.Length,
                            });
                    }
                }
            }
        }

        private static void VerifyResource(string path, string expected, string message)
        {
            if (!String.Equals(Hash(path), expected, StringComparison.OrdinalIgnoreCase))
                throw new IOException(message);
        }

        private static void DeleteStagingFile(string path, StreamWriter log)
        {
            try { if (File.Exists(path)) File.Delete(path); }
            catch (Exception error) { log.WriteLine("Payload cleanup: " + error.Message); }
        }

        private static Task<int> RunProcess(string executable, string arguments)
        {
            return Task.Run(() => {
                using (var process = Process.Start(new ProcessStartInfo(executable, arguments) {
                    UseShellExecute = false, CreateNoWindow = true,
                    WorkingDirectory = Path.GetDirectoryName(executable),
                }))
                {
                    if (process == null) throw new IOException("安装引擎未能启动。");
                    process.WaitForExit();
                    return process.ExitCode;
                }
            });
        }

        internal static void VerifyInstallation(string directory)
        {
            string executable = Path.Combine(directory, Product.ApplicationFileStem + ".exe");
            if (!File.Exists(executable)) throw new IOException("安装后未找到主程序，请重试安装。");
            if (!File.Exists(Path.Combine(directory, "uninstall.exe")))
                throw new IOException("安装后未找到卸载程序，请重试安装。");
            string actual = Hash(executable);
            if (String.Equals(actual, Product.ApplicationSha256, StringComparison.OrdinalIgnoreCase)) return;
            var error = new IOException("安装后的程序与安装包内容不一致，请重试安装。");
            error.Data["ApplicationPath"] = executable;
            error.Data["ExpectedSHA256"] = Product.ApplicationSha256;
            error.Data["ActualSHA256"] = actual;
            throw error;
        }

        internal static string Hash(string path)
        {
            using (var sha = SHA256.Create())
            using (var stream = File.OpenRead(path))
                return BitConverter.ToString(sha.ComputeHash(stream)).Replace("-", "").ToLowerInvariant();
        }
    }
}
