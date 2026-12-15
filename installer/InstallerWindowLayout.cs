using System;
using System.Reflection;
using System.Windows;
using System.Windows.Automation;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Media;
using System.Windows.Media.Imaging;
using System.Windows.Shapes;
using System.Windows.Shell;
using System.Windows.Threading;

namespace ColorfulControlCenter.Installer
{
    internal sealed partial class InstallerWindow
    {
        private ScrollViewer bodyScroll;
        private Image brand;
        private bool compact;

        private Brush Brush(string key) { return (Brush)FindResource(key); }
        private double Measure(string key) { return (double)FindResource(key); }

        private Border BuildLayout()
        {
            compact = Width < 520 || Height < 440;
            double inset = compact ? 16 : 28;
            var workspace = new Grid {
                Margin = new Thickness(inset, 52, inset, compact ? 24 : 44),
                MaxWidth = 440, VerticalAlignment = VerticalAlignment.Center,
            };
            workspace.RowDefinitions.Add(new RowDefinition());
            workspace.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
            body = new StackPanel { RenderTransform = bodyOffset };
            brand = new Image { Source = Image("CCC.Icon"), Width = compact ? 56 : 84, Height = compact ? 56 : 84,
                Margin = new Thickness(0, 0, 0, compact ? 12 : 16), HorizontalAlignment = HorizontalAlignment.Center };
            RenderOptions.SetBitmapScalingMode(brand, BitmapScalingMode.HighQuality);
            bodyScroll = new ScrollViewer { Content = body, Style = (Style)FindResource("BodyScroll"),
                VerticalScrollBarVisibility = ScrollBarVisibility.Auto,
                HorizontalScrollBarVisibility = ScrollBarVisibility.Disabled, Focusable = false };
            workspace.Children.Add(bodyScroll);
            actions = BuildFooter();
            Grid.SetRow(actions, 1);
            workspace.Children.Add(actions);
            var layout = new Grid { ClipToBounds = true, Children = { workspace, BuildHeader() } };
            var artwork = SystemParameters.HighContrast ? null
                : new ImageBrush(Image("CCC.Artwork")) { Stretch = Stretch.UniformToFill, AlignmentY = AlignmentY.Bottom };
            if (artwork != null)
            {
                var backdrop = new ButtonBackdrop(layout, artwork, Measure("ButtonBlurRadius"));
                bodyOffset.Changed += delegate { backdrop.Refresh(); };
            }
            return new Border {
                Background = (Brush)artwork ?? Brush("Surface"),
                BorderBrush = Brush("Hairline"), BorderThickness = new Thickness(1),
                CornerRadius = (CornerRadius)FindResource("WindowCorner"),
                Child = layout,
            };
        }

        private StackPanel BuildHeader()
        {
            var minimize = ChromeAction("M 3,8 L 13,8", delegate { WindowState = WindowState.Minimized; }, "最小化");
            close = ChromeAction("M 4,4 L 12,12 M 12,4 L 4,12", delegate { Close(); }, "关闭安装向导");
            close.Margin = new Thickness(4, 0, 0, 0);
            return new StackPanel { Orientation = Orientation.Horizontal, HorizontalAlignment = HorizontalAlignment.Right,
                VerticalAlignment = VerticalAlignment.Top, Margin = new Thickness(0, 8, 10, 0),
                Children = { minimize, close } };
        }

        private Button ChromeAction(string lines, RoutedEventHandler handler, string name)
        {
            var button = Action(String.Empty, handler, name);
            button.Style = (Style)FindResource("GlassIcon");
            button.ToolTip = name;
            button.Content = new Path { Width = 16, Height = 16, Data = Geometry.Parse(lines),
                Stroke = Brush("Ink"), StrokeThickness = 1.5, StrokeStartLineCap = PenLineCap.Round,
                StrokeEndLineCap = PenLineCap.Round };
            return button;
        }

        private WrapPanel BuildFooter()
        {
            var footer = new WrapPanel { HorizontalAlignment = HorizontalAlignment.Center, Margin = new Thickness(0, 20, 0, 0) };
            secondary = Action("关闭", delegate {
                if (step == InstallerStep.Complete) Close();
                else EditLocation();
            }, "关闭");
            primary = Action("", OnPrimary, "");
            primary.Style = (Style)FindResource("Primary");
            primary.MinWidth = 156;
            foreach (var button in new[] { secondary, primary })
            {
                button.Margin = new Thickness(6, 0, 6, 4);
                footer.Children.Add(button);
            }
            return footer;
        }

        private void RenderBody()
        {
            body.Children.Clear();
            directoryBox = null;
            locationError = null;
            locationErrorDetails = null;
            changeLocation = null;
            progressValue = null;
            progressBar = null;
            string action = Updating ? "更新" : "安装";
            string title = step == InstallerStep.Confirm ? action + " " + Product.ControllerWindowTitle
                : step == InstallerStep.Complete ? action + "完成"
                : busy ? "正在准备" + action : action + "未完成";
            if (step == InstallerStep.Confirm && recoveryReason != null) title = "重新安装控制台";
            body.Children.Add(brand);
            heading = Text(title, compact ? 21 : 28);
            heading.FontWeight = FontWeights.SemiBold;
            heading.LineHeight = compact ? 30 : 38;
            heading.TextAlignment = TextAlignment.Center;
            heading.Focusable = true;
            KeyboardNavigation.SetIsTabStop(heading, false);
            AutomationProperties.SetHeadingLevel(heading, AutomationHeadingLevel.Level1);
            body.Children.Add(heading);
            if (step == InstallerStep.Complete && restartRequired && failure == null)
            {
                var restart = Text("重启电脑后即可使用 CPU 实时调校。", 14, "Muted", new Thickness(0, 8, 0, 0));
                restart.TextAlignment = TextAlignment.Center;
                body.Children.Add(restart);
            }
            if (step == InstallerStep.Confirm) BuildLocation();
            else if (busy) BuildProgress();
            if (failure != null) BuildError();
        }

        private bool ConfirmControllerClose()
        {
            var dialog = new Window { Owner = this, Title = Product.ControllerWindowTitle,
                ShowInTaskbar = false, WindowStartupLocation = WindowStartupLocation.CenterOwner,
                Width = Math.Min(440, SystemParameters.WorkArea.Width - 32), SizeToContent = SizeToContent.Height,
                ResizeMode = ResizeMode.NoResize, Background = Brush("Surface"), FontFamily = FontFamily };
            dialog.Resources.MergedDictionaries.Add(Resources);
            var content = new StackPanel();
            string action = Updating ? "更新" : "安装";
            var title = Text("关闭控制台后" + action, 21);
            title.FontWeight = FontWeights.SemiBold;
            content.Children.Add(title);
            content.Children.Add(Text("Windows 可能会请求管理员授权。", 14, "Muted", new Thickness(0, 8, 0, 20)));
            var actions = new StackPanel { Orientation = Orientation.Horizontal, HorizontalAlignment = HorizontalAlignment.Right };
            var cancel = Action("取消", delegate { dialog.DialogResult = false; }, "取消");
            cancel.IsCancel = true;
            var confirm = Action("关闭并" + action, delegate { dialog.DialogResult = true; }, "关闭并" + action);
            confirm.Style = (Style)FindResource("Primary");
            confirm.Margin = new Thickness(10, 0, 0, 0);
            actions.Children.Add(cancel);
            actions.Children.Add(confirm);
            content.Children.Add(actions);
            dialog.Content = new Border { Padding = new Thickness(24), Background = Brush("Surface"), Child = content };
            dialog.Loaded += delegate { cancel.Focus(); };
            return dialog.ShowDialog() == true;
        }

        private void BuildLocation()
        {
            var version = Text("v" + Product.Version, 14, "Muted", new Thickness(0, 2, 0, 0));
            version.TextAlignment = TextAlignment.Center;
            body.Children.Add(version);
            var label = Text("安装位置", 14, "Muted", new Thickness(0, 16, 0, 4));
            body.Children.Add(label);
            if (editingLocation) BuildLocationEditor(label);
            else BuildLocationSummary();
            if (replacementDirectory != null)
                body.Children.Add(Text("继续将替换目录中的控制台程序文件。", 14, "Muted", new Thickness(0, 8, 0, 0)));
        }

        private void BuildLocationSummary()
        {
            var row = new Grid();
            row.ColumnDefinitions.Add(new ColumnDefinition());
            row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            var path = Text(selectedDirectory, 14, "Ink", new Thickness(12, 0, 4, 0));
            path.FontFamily = (FontFamily)FindResource("PathFont");
            path.VerticalAlignment = VerticalAlignment.Center;
            path.TextWrapping = TextWrapping.NoWrap;
            path.TextTrimming = TextTrimming.CharacterEllipsis;
            path.ToolTip = selectedDirectory;
            row.Children.Add(new Border { Background = Brush("MutedSurface"), BorderBrush = Brush("Hairline"),
                BorderThickness = new Thickness(1), CornerRadius = (CornerRadius)FindResource("ControlCorner"),
                Margin = new Thickness(0, 0, 8, 0), Child = path });
            changeLocation = Updating ? QuietAction("打开目录", Browse) :
                QuietAction("更改…", delegate { EditLocation(); });
            AutomationProperties.SetName(changeLocation, Updating ? "打开安装目录" : "更改安装位置");
            Grid.SetColumn(changeLocation, 1);
            row.Children.Add(changeLocation);
            body.Children.Add(row);
        }

        private void BuildLocationEditor(TextBlock label)
        {
            var row = new Grid();
            row.ColumnDefinitions.Add(new ColumnDefinition());
            row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            directoryBox = new TextBox { Text = selectedDirectory, TextWrapping = TextWrapping.NoWrap,
                HorizontalScrollBarVisibility = ScrollBarVisibility.Hidden,
                Margin = new Thickness(0, 0, 8, 0), MinHeight = Measure("ControlHeight") };
            AutomationProperties.SetLabeledBy(directoryBox, label);
            row.Children.Add(directoryBox);
            var browse = QuietAction("浏览…", Browse);
            AutomationProperties.SetName(browse, "浏览安装文件夹");
            Grid.SetColumn(browse, 1);
            browse.VerticalAlignment = VerticalAlignment.Center;
            row.Children.Add(browse);
            body.Children.Add(row);
            locationError = Text(String.Empty, 14, "Error");
            locationErrorDetails = ErrorDetails("查看安装位置错误", locationError);
            locationErrorDetails.HorizontalContentAlignment = HorizontalAlignment.Right;
            AutomationProperties.SetLiveSetting(locationErrorDetails, AutomationLiveSetting.Polite);
            body.Children.Add(locationErrorDetails);
            SetLocationError(null);
            directoryBox.TextChanged += delegate {
                selectedDirectory = directoryBox.Text;
                if (directoryBox.Tag != null) SetLocationError(null);
            };
        }

        private void SetLocationError(string message)
        {
            directoryBox.Tag = message == null ? null : "invalid";
            locationError.Text = message ?? (recoveryReason == null ? String.Empty : "原安装位置不可用。" + recoveryReason);
            locationErrorDetails.IsExpanded = false;
            locationErrorDetails.Visibility = locationError.Text.Length == 0 ? Visibility.Collapsed : Visibility.Visible;
            AutomationProperties.SetName(locationErrorDetails, message == null ? "原安装位置不可用" : "安装位置无效");
        }

        private void BuildProgress()
        {
            AutomationProperties.SetLiveSetting(heading, AutomationLiveSetting.Polite);
            progressBar = new ProgressBar { Minimum = 0, Maximum = 1, IsIndeterminate = true,
                MaxWidth = 360, Margin = new Thickness(0, 24, 0, 0), Tag = MotionAllowed ? null : "static" };
            AutomationProperties.SetName(progressBar, "安装进行中");
            body.Children.Add(progressBar);
            progressValue = Text(String.Empty, 15, "Muted", new Thickness(0, 10, 0, 0));
            progressValue.TextAlignment = TextAlignment.Center;
            progressValue.FontFamily = (FontFamily)FindResource("PathFont");
            progressValue.Visibility = Visibility.Hidden;
            body.Children.Add(progressValue);
        }

        private void BuildError()
        {
            string message = step == InstallerStep.Complete ? "控制台未能打开。可重试，或稍后从开始菜单打开。"
                : failure.Message;
            var description = Text(message, 14, "Error", new Thickness(0, 0, 0, 8));
            description.TextAlignment = TextAlignment.Center;
            var details = new StackPanel { Children = { description } };
            var installFailure = failure as InstallFailure;
            if (installFailure != null)
            {
                var log = Text(installFailure.LogPath, 14, "Muted", new Thickness(0, 0, 0, 8));
                log.TextAlignment = TextAlignment.Center;
                details.Children.Add(log);
            }
            var feedback = Text("", 14, "Muted");
            feedback.TextAlignment = TextAlignment.Center;
            feedback.Visibility = Visibility.Collapsed;
            AutomationProperties.SetLiveSetting(feedback, AutomationLiveSetting.Polite);
            var copy = QuietAction("复制诊断", delegate {
                try { Clipboard.SetText(InstallerDiagnostics.Describe(failure)); feedback.Text = "已复制诊断。"; }
                catch (Exception) { feedback.Text = "无法复制诊断，请重试。"; }
                feedback.Visibility = Visibility.Visible;
                Announce(feedback);
            });
            details.Children.Add(copy);
            details.Children.Add(feedback);
            body.Children.Add(ErrorDetails("查看错误详情", details));
        }

        private Expander ErrorDetails(string label, FrameworkElement content)
        {
            var details = new Expander { Header = label, Content = content, Style = (Style)FindResource("ErrorDetails"),
                Focusable = false, Margin = new Thickness(0, 8, 0, 0) };
            details.Expanded += delegate {
                Dispatcher.BeginInvoke(DispatcherPriority.Loaded, new Action(delegate {
                    if (details.IsExpanded && details.IsVisible) content.BringIntoView();
                }));
            };
            return details;
        }

        private Button QuietAction(string label, RoutedEventHandler handler)
        {
            var button = Action(label, handler, label);
            button.Style = (Style)FindResource("Quiet");
            button.HorizontalAlignment = HorizontalAlignment.Center;
            return button;
        }

        private TextBlock Text(string text, double size, string color = "Ink", Thickness? margin = null)
        {
            return new TextBlock { Text = text, FontSize = size, Foreground = Brush(color),
                Margin = margin ?? new Thickness(0), TextWrapping = TextWrapping.Wrap };
        }

        private Button Action(string label, RoutedEventHandler handler, string name)
        {
            var button = new Button { Content = label };
            AutomationProperties.SetName(button, name);
            WindowChrome.SetIsHitTestVisibleInChrome(button, true);
            button.Click += handler;
            return button;
        }

        private static BitmapImage Image(string name)
        {
            using (var input = Assembly.GetExecutingAssembly().GetManifestResourceStream(name))
            {
                var bitmap = new BitmapImage();
                bitmap.BeginInit();
                bitmap.CacheOption = BitmapCacheOption.OnLoad;
                bitmap.StreamSource = input;
                bitmap.EndInit();
                bitmap.Freeze();
                return bitmap;
            }
        }
    }

}
