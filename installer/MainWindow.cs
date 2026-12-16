using System;
using System.ComponentModel;
using System.Threading.Tasks;
using System.Windows;
using System.Windows.Automation;
using System.Windows.Automation.Peers;
using System.Windows.Controls;
using System.Windows.Data;
using System.Windows.Input;
using System.Windows.Media;
using System.Windows.Media.Animation;
using System.Windows.Shell;
using System.Windows.Threading;

// The visual shell owns presentation only. The backend owns every install effect.
public sealed class SetupWindow : Window
{
    private const string Display = "Segoe UI Variable Display, Segoe UI";
    private const string TextFace = "Segoe UI Variable Text, Segoe UI";
    private readonly bool qa;
    private readonly Func<InstallChoices, IProgress<string>, Task<InstallOutcome>> install;
    private bool userPath, desktop, customizing;
    private Button customizeButton;
    private InstallOutcome finished;
    private readonly Action openApp;
    private readonly bool highContrast;
    private readonly bool reduceMotion;
    private readonly bool compact;
    private readonly Color canvas, ink, quiet, accent, fineLine, action, actionInk;
    private static readonly Color Paper = Hex(0xF4EFE5);
    private static readonly Color PaperDeep = Hex(0x201A24);
    private static readonly Color PaperQuiet = Hex(0x56474A);
    private static readonly Color PaperRule = Hex(0xD8CBB8);
    private readonly SolidColorBrush bodySurface;
    private readonly SolidColorBrush frameRule;
    private readonly SolidColorBrush successInk;
    private readonly SolidColorBrush successQuiet;
    private readonly SolidColorBrush successRule;
    private Border ambientVeil;
    private Border artVignette;
    private StackPanel artCaption;
    private StackPanel brandLockup;
    private Button minimizeButton;
    private bool paperMode;
    private bool trackingPaper;
    private int installPhase = -1;
    private readonly Grid frame;
    private readonly Border sceneHost;
    private readonly CinematicHero hero;
    private readonly Button closeButton;
    private Button focusAfterTransition;
    private TextBlock status;
    private bool installing;
    private bool opening;
    private int sceneGeneration;
#if QA
    private int currentStage;
#endif

    public SetupWindow(bool qa, Func<InstallChoices, IProgress<string>, Task<InstallOutcome>> install,
        Action openApp, bool forceMotionPreview, InstallChoices previous)
        : this(qa, install, openApp, forceMotionPreview, previous, null) { }

    internal SetupWindow(bool qa, Func<InstallChoices, IProgress<string>, Task<InstallOutcome>> install,
        Action openApp, bool forceMotionPreview, InstallChoices previous, bool? reducedMotionOverride)
    {
        if (install == null) throw new ArgumentNullException("install");
        this.qa = qa;
        this.install = install;
        userPath = previous != null && previous.UserPath;
        desktop = previous != null && previous.Desktop;
        this.openApp = qa ? null : openApp;
        highContrast = SystemParameters.HighContrast;
        reduceMotion = highContrast || (reducedMotionOverride ??
            (!forceMotionPreview && !SystemParameters.ClientAreaAnimation));
        Rect work = SystemParameters.WorkArea;
        compact = work.Width < 830 || work.Height < 582;
        canvas = highContrast ? SystemColors.WindowColor : Hex(0x13121A);
        ink = highContrast ? SystemColors.WindowTextColor : Hex(0xF5F0FC);
        quiet = highContrast ? SystemColors.WindowTextColor : Hex(0xBEB6CD);
        accent = highContrast ? SystemColors.HighlightColor : Hex(0xC6A9F4);
        fineLine = highContrast ? SystemColors.WindowTextColor : Hex(0x3A3448);
        action = highContrast ? SystemColors.HighlightColor : Hex(0xDED0FF);
        actionInk = highContrast ? SystemColors.HighlightTextColor : Hex(0x242035);
        bodySurface = Brush(canvas);
        frameRule = Brush(fineLine);
        successInk = Brush(highContrast ? ink : PaperDeep);
        successQuiet = Brush(highContrast ? quiet : PaperQuiet);
        successRule = Brush(highContrast ? fineLine : PaperRule);

        Title = qa ? "Viro (test copy)" : "Viro";
        Width = Math.Max(400, Math.Min(926, work.Width - 28));
        Height = Math.Max(390, Math.Min(566, work.Height - 28));
        WindowStartupLocation = WindowStartupLocation.CenterScreen;
        WindowStyle = WindowStyle.None;
        ResizeMode = ResizeMode.CanMinimize;
        Background = bodySurface;
        UseLayoutRounding = true;
        SnapsToDevicePixels = true;
        FontFamily = new FontFamily(TextFace);
        Foreground = Brush(ink);
        AutomationProperties.SetName(this, Title);
        WindowChrome.SetWindowChrome(this, new WindowChrome
        {
            CaptionHeight = 0, ResizeBorderThickness = new Thickness(0),
            GlassFrameThickness = new Thickness(0), CornerRadius = new CornerRadius(9),
            UseAeroCaptionButtons = false
        });

        frame = new Grid { ClipToBounds = true, Background = bodySurface };
        bool showHero = !highContrast && work.Width > 680;
        frame.ColumnDefinitions.Add(new ColumnDefinition
        {
            Width = showHero ? new GridLength(compact ? 37 : 46, GridUnitType.Star) : new GridLength(0)
        });
        frame.ColumnDefinitions.Add(new ColumnDefinition
        {
            Width = new GridLength(compact ? 63 : 54, GridUnitType.Star)
        });

        if (showHero)
        {
            Grid art = new Grid { ClipToBounds = true, Background = Brush(Hex(0x0E0A18)), IsHitTestVisible = false };
            hero = new CinematicHero(reduceMotion, reducedMotionOverride.HasValue
                ? !reducedMotionOverride.Value : forceMotionPreview);
            art.Children.Add(hero);
            LinearGradientBrush vignette = new LinearGradientBrush();
            vignette.StartPoint = new Point(0, 0);
            vignette.EndPoint = new Point(0, 1);
            vignette.GradientStops.Add(new GradientStop(Color.FromArgb(144, 13, 9, 22), 0.00));
            vignette.GradientStops.Add(new GradientStop(Color.FromArgb(0, 13, 9, 22), 0.32));
            vignette.GradientStops.Add(new GradientStop(Color.FromArgb(0, 13, 9, 22), 0.64));
            vignette.GradientStops.Add(new GradientStop(Color.FromArgb(198, 13, 9, 22), 1.00));
            artVignette = new Border { Background = vignette };
            art.Children.Add(artVignette);
            artCaption = new StackPanel
            {
                Margin = new Thickness(34, 0, 22, compact ? 28 : 39),
                VerticalAlignment = VerticalAlignment.Bottom
            };
            TextBlock sub = Label("A quiet place to write.", compact ? 18 : 22, Hex(0xF2E8FC), FontWeights.Normal);
            artCaption.Children.Add(sub);
            art.Children.Add(artCaption);
            art.Children.Add(new Border
            {
                HorizontalAlignment = HorizontalAlignment.Right, Width = 1,
                Background = Brush(Color.FromArgb(52, 220, 195, 255))
            });
            frame.Children.Add(art);
        }

        Grid body = new Grid { Background = bodySurface };
        Grid.SetColumn(body, 1);
        frame.Children.Add(body);
        if (!highContrast)
        {
            LinearGradientBrush ambient = new LinearGradientBrush(
                Color.FromArgb(48, 60, 29, 94), Color.FromArgb(0, 60, 29, 94), 60);
            ambientVeil = new Border { Background = ambient, IsHitTestVisible = false };
            body.Children.Add(ambientVeil);
        }
        double side = compact ? 30 : 47;
        sceneHost = new Border
        {
            Margin = new Thickness(side, compact ? 60 : 81, side, compact ? 24 : 34),
            ClipToBounds = true
        };
        body.Children.Add(sceneHost);

        Grid chrome = new Grid
        {
            Height = 49, VerticalAlignment = VerticalAlignment.Top,
            Background = Brushes.Transparent
        };
        chrome.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        chrome.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        chrome.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        Border drag = new Border { Background = Brushes.Transparent };
        drag.MouseLeftButtonDown += delegate(object sender, MouseButtonEventArgs e)
        {
            if (e.ButtonState != MouseButtonState.Pressed) return;
            try { DragMove(); e.Handled = true; } catch (InvalidOperationException) { }
        };
        chrome.Children.Add(drag);

        brandLockup = new StackPanel
        {
            Orientation = Orientation.Horizontal, Margin = new Thickness(33, 0, 0, 0),
            VerticalAlignment = VerticalAlignment.Center
        };
        brandLockup.Children.Add(new Border
        {
            Width = 7, Height = 7, CornerRadius = new CornerRadius(2),
            Background = Brush(accent), RenderTransformOrigin = new Point(.5, .5),
            RenderTransform = new RotateTransform(45), Margin = new Thickness(0, 0, 11, 0)
        });
        drag.Child = brandLockup;

        minimizeButton = MakeButton("\u2212", "Minimize", false, true);
        minimizeButton.Click += delegate { WindowState = WindowState.Minimized; };
        Grid.SetColumn(minimizeButton, 1);
        chrome.Children.Add(minimizeButton);
        closeButton = MakeButton("\u00D7", "Close setup", false, true);
        closeButton.Click += delegate { Close(); };
        Grid.SetColumn(closeButton, 2);
        chrome.Children.Add(closeButton);
        Grid.SetColumnSpan(chrome, 2);
        Panel.SetZIndex(chrome, 4);
        frame.Children.Add(chrome);

        Content = new Border
        {
            BorderThickness = new Thickness(1), BorderBrush = frameRule,
            Background = bodySurface, Child = frame
        };
        Closing += KeepInstallRunning;
        Closed += delegate { StopTrackingPaper(); };
        PreviewKeyDown += OnWindowKeys;
        Loaded += delegate { ShowScene(Welcome(), 0, !reduceMotion); };
    }

    private void KeepInstallRunning(object sender, CancelEventArgs e)
    {
        // Never terminate or cancel the installer while it may be writing data.
        if (installing) e.Cancel = true;
    }

    private void OnWindowKeys(object sender, KeyEventArgs e)
    {
#if QA
        if (qa && !installing && currentStage == 0 && hero != null && e.Key == Key.F5)
        {
            hero.ReplayArrival();
            e.Handled = true;
            return;
        }
#endif
        if (e.Key == Key.Escape && !installing)
        {
            e.Handled = true;
            if (customizing) ToggleCustomize(false);
            else Close();
        }
    }

    private Grid Welcome()
    {
        StackPanel content;
        StackPanel actions;
        Grid scene = NewScene(null, "Install Viro",
            "A workspace for your Markdown notes. Work with plain files and keep them in your own folders.",
            out content, out actions);

        MessageStrip(content, qa ? "Separate test copy" : "Install for this Windows account",
            qa ? "Your regular Viro setup and notes will not change." : "Adds Viro to Start and includes its read-only MCP companion. Setup does not configure the companion.");

        Button go = MakeButton("Install Viro", "Install Viro", true, false);
        go.Click += BeginInstall;
        go.IsDefault = true;
        go.Margin = new Thickness(0, 0, 12, 0);
        actions.Children.Add(go);
        customizeButton = MakeButton("Customize", "Customize installation", false, false);
        string selected = userPath && desktop ? "PATH and desktop shortcut selected" :
            userPath ? "PATH selected" : desktop ? "Desktop shortcut selected" : "Optional settings";
        AutomationProperties.SetHelpText(customizeButton, selected);
        customizeButton.Click += delegate { ToggleCustomize(true); };
        actions.Children.Add(customizeButton);
        if (userPath || desktop)
        {
            TextBlock summary = Label(selected, 12, accent, FontWeights.Medium);
            summary.Margin = new Thickness(0, 12, 0, 0);
            summary.TextWrapping = TextWrapping.Wrap;
            content.Children.Add(summary);
        }
        focusAfterTransition = go;
        return scene;
    }

    private void ToggleCustomize(bool show)
    {
        customizing = show;
        Grid next = show ? Customize() : Welcome();
        if (!show) focusAfterTransition = customizeButton;
        ShowScene(next, 0, !reduceMotion);
    }

    private Grid Customize()
    {
        StackPanel content, actions;
        Grid scene = NewScene(null, "Make it yours",
            "Optional changes for this Windows account.", out content, out actions);
        AddChoice(content, "Add Viro to PATH", "Use viro and viro-mcp from a new terminal.",
            userPath, value => userPath = value);
        AddChoice(content, "Desktop shortcut", "Put Viro on the desktop. It's already in Start.",
            desktop, value => desktop = value);

        Button go = MakeButton("Install Viro", "Install with selected options", true, false);
        go.IsDefault = true;
        go.Margin = new Thickness(0, 0, 12, 0);
        go.Click += BeginInstall;
        actions.Children.Add(go);
        Button back = MakeButton("Back", "Back to setup", false, false);
        back.Click += delegate { ToggleCustomize(false); };
        actions.Children.Add(back);
        focusAfterTransition = back;
        return scene;
    }

    private void AddChoice(StackPanel content, string title, string detail, bool initial, Action<bool> changed)
    {
        StackPanel copy = new StackPanel { Margin = new Thickness(9, 0, 1, 0) };
        TextBlock name = Label(title, 14, ink, FontWeights.SemiBold);
        name.TextWrapping = TextWrapping.Wrap;
        copy.Children.Add(name);
        TextBlock description = Label(detail, 12, quiet, FontWeights.Normal);
        description.TextWrapping = TextWrapping.Wrap;
        description.Margin = new Thickness(0, 4, 0, 0);
        copy.Children.Add(description);
        CheckBox choice = new CheckBox {
            Content = copy, IsChecked = initial, Padding = new Thickness(0),
            Foreground = Brush(ink), VerticalContentAlignment = VerticalAlignment.Center
        };
        AutomationProperties.SetName(choice, title);
        AutomationProperties.SetHelpText(choice, detail);
        choice.Checked += delegate { changed(true); };
        choice.Unchecked += delegate { changed(false); };
        content.Children.Add(new Border {
            Child = choice, Background = Brush(highContrast ? canvas : Hex(0x211C2D)),
            BorderBrush = Brush(fineLine), BorderThickness = new Thickness(1),
            CornerRadius = new CornerRadius(8), Padding = new Thickness(12, 10, 12, 10),
            Margin = new Thickness(0, 0, 0, 8)
        });
    }

    private async void BeginInstall(object sender, RoutedEventArgs e)
    {
        if (installing) return;
        InstallChoices choices = new InstallChoices(userPath, desktop);
        customizing = false;
        installing = true;
        closeButton.IsEnabled = false;
        installPhase = -1;
        SetInstallPhase(0);
        ShowScene(Installing(), 1, !reduceMotion);
        InstallOutcome result = default(InstallOutcome);
        bool callbackFailed = false;
        try
        {
            result = await install(choices, new Progress<string>(UpdateProgress));
        }
        catch (Exception)
        {
            callbackFailed = true;
        }
        finally
        {
            installing = false;
            closeButton.IsEnabled = true;
        }
        if (callbackFailed || (object)result == null)
            ShowScene(Failure("Setup could not finish. You can try again."), 3, !reduceMotion);
        else if (result.Success)
        {
            finished = result;
            if (!result.RestartRequired) SetInstallPhase(3);
            ShowScene(Complete(result.RestartRequired, false), result.RestartRequired ? 4 : 2, !reduceMotion);
        }
        else
            ShowScene(Failure(result.Message), 3, !reduceMotion);
    }

    private Grid Installing()
    {
        StackPanel content;
        StackPanel actions;
        Grid scene = NewScene("SETUP IN PROGRESS", "Installing Viro",
            "Setup is adding Viro to this PC. Your notes are not being moved or edited.",
            out content, out actions);
        status = Label("Preparing app files\u2026", 14, quiet, FontWeights.Normal);
        status.TextWrapping = TextWrapping.Wrap;
        status.Margin = new Thickness(0, 8, 0, 10);
        AutomationProperties.SetLiveSetting(status, AutomationLiveSetting.Polite);
        content.Children.Add(status);
        content.Children.Add(NewProgressRail());
        actions.Children.Add(Label("You can minimize this window while setup runs.", 12, quiet, FontWeights.Normal));
        focusAfterTransition = null;
        return scene;
    }

    private void UpdateProgress(string message)
    {
        if (!installing || status == null || string.IsNullOrWhiteSpace(message)) return;
        string clean = SafeCopy(message, "Installing Viro\u2026");
        switch (clean)
        {
            case "Preparing installation": SetInstallPhase(0); break;
            case "Checking installer files": SetInstallPhase(1); break;
            case "Installing Viro":
            case "Windows is still installing Viro. Leave Setup open.": SetInstallPhase(2); break;
            case "Checking installed files": SetInstallPhase(3); break;
        }
        if (status.Text == clean) return;
        status.Text = clean;
        var peer = UIElementAutomationPeer.FromElement(status) ??
                   UIElementAutomationPeer.CreatePeerForElement(status);
        if (peer != null) peer.RaiseAutomationEvent(AutomationEvents.LiveRegionChanged);
    }

    private void SetInstallPhase(int phase)
    {
        if (phase <= installPhase) return;
        installPhase = phase;
        if (hero != null) hero.SetPhase(phase);
    }

    private Grid Complete(bool restart, bool launchFailed)
    {
        StackPanel content;
        StackPanel actions;
        bool paper = !restart && !highContrast;
        string next = restart ? "Restart Windows before opening Viro." :
            qa ? "The isolated test copy is installed. Your regular Viro setup and notes were not changed." :
            launchFailed ? "Viro was installed, but Setup couldn\u2019t open it. Open Viro from the Start menu instead." :
            "Viro is installed. Open it now, or find it in the Start menu later.";
        Grid scene = NewScene(restart ? "RESTART NEEDED" : "SETUP COMPLETE",
            restart ? "Restart required" : paper ? "Viro" : "Viro is installed",
            paper ? "Markdown notes for Windows" : next, out content, out actions, paper);
        if (paper)
        {
            content.Children.Add(new Border
            {
                Height = 1, Background = successRule,
                Margin = new Thickness(0, 0, 0, 15)
            });
            TextBlock detail = Label(next, compact ? 14 : 15, PaperQuiet, FontWeights.Normal);
            detail.TextWrapping = TextWrapping.Wrap;
            detail.LineHeight = compact ? 22 : 24;
            detail.Foreground = successQuiet;
            content.Children.Add(detail);
        }
        if (!restart && finished != null)
        {
            if (!string.IsNullOrEmpty(finished.OptionNotice))
            {
                TextBlock notice = Label(finished.OptionNotice, 12, quiet, FontWeights.Medium);
                if (paper) notice.Foreground = successQuiet;
                notice.TextWrapping = TextWrapping.Wrap;
                notice.Margin = new Thickness(0, 8, 0, 0);
                content.Children.Add(notice);
            }
            if (!string.IsNullOrEmpty(finished.ClientConfig))
            {
                Button copy = MakeButton("Copy MCP config", "Copy MCP client configuration", false, false, paper);
                copy.HorizontalAlignment = HorizontalAlignment.Left;
                copy.Padding = new Thickness(11, 0, 11, 0);
                copy.Height = 32;
                copy.Margin = new Thickness(0, 14, 0, 3);
                TextBlock copyStatus = Label(qa ? "Test snippet only. No client settings are changed." :
                    "For compatible clients. Replace the example notes folder.", 12, quiet, FontWeights.Normal);
                if (paper) copyStatus.Foreground = successQuiet;
                copyStatus.TextWrapping = TextWrapping.Wrap;
                AutomationProperties.SetLiveSetting(copyStatus, AutomationLiveSetting.Polite);
                copy.Click += delegate
                {
                    try
                    {
                        Clipboard.SetDataObject(finished.ClientConfig, true);
                        copyStatus.Text = "Copied. Replace the example notes folder before using.";
                    }
                    catch (System.Runtime.InteropServices.ExternalException)
                    {
                        copyStatus.Text = "Clipboard busy. Select Copy again.";
                    }
                    var peer = UIElementAutomationPeer.FromElement(copyStatus) ??
                        UIElementAutomationPeer.CreatePeerForElement(copyStatus);
                    if (peer != null) peer.RaiseAutomationEvent(AutomationEvents.LiveRegionChanged);
                };
                content.Children.Add(copy);
                content.Children.Add(copyStatus);
            }
        }
        if (!restart && !launchFailed && openApp != null)
        {
            Button open = MakeButton("Open Viro", "Open Viro", true, false, paper);
            open.Margin = new Thickness(0, 0, 11, 0);
            open.Click += delegate
            {
                if (opening) return;
                opening = true;
                open.IsEnabled = false;
                try { openApp(); Close(); }
                catch (Exception) { ShowScene(Complete(false, true), 2, !reduceMotion); }
                finally { opening = false; }
            };
            actions.Children.Add(open);
        }
        Button done = MakeButton("Done", "Done", restart || launchFailed || openApp == null, false, paper);
        AutomationProperties.SetHelpText(done, "Closes setup without opening Viro.");
        done.IsDefault = true;
        done.Click += delegate { Close(); };
        actions.Children.Add(done);
        focusAfterTransition = done;
        return scene;
    }

    private Grid Failure(string message)
    {
        StackPanel content;
        StackPanel actions;
        Grid scene = NewScene("SETUP STOPPED", "Couldn\u2019t install Viro",
            SafeCopy(message, "Setup did not complete. Try again, or close Setup and try later."),
            out content, out actions);
        Button retry = MakeButton("Try again", "Try installation again", true, false);
        retry.Margin = new Thickness(0, 0, 10, 0);
        retry.Click += BeginInstall;
        actions.Children.Add(retry);
        Button exit = MakeButton("Close", "Close setup", false, false);
        exit.IsDefault = true;
        exit.Click += delegate { Close(); };
        actions.Children.Add(exit);
        focusAfterTransition = exit;
        return scene;
    }

    private Grid NewScene(string eyebrow, string heading, string copy,
        out StackPanel content, out StackPanel actions, bool paper = false)
    {
        Grid scene = new Grid { Focusable = true };
        scene.RowDefinitions.Add(new RowDefinition { Height = new GridLength(1, GridUnitType.Star) });
        scene.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
        content = new StackPanel { Margin = new Thickness(0, compact ? 10 : 14, 9, 18) };
        ScrollViewer scroll = new ScrollViewer
        {
            VerticalScrollBarVisibility = ScrollBarVisibility.Auto,
            HorizontalScrollBarVisibility = ScrollBarVisibility.Disabled,
            Focusable = true, Content = content
        };
        scroll.ScrollChanged += delegate { scroll.IsTabStop = scroll.ScrollableHeight > 0; };
        scroll.IsTabStop = false;
        scene.Children.Add(scroll);
        if (!string.IsNullOrEmpty(eyebrow))
        {
            TextBlock key = Label(eyebrow, 10.5, highContrast ? ink : accent, FontWeights.SemiBold);
            if (paper) key.Foreground = successQuiet;
            key.Margin = new Thickness(0, 0, 0, compact ? 10 : 15);
            content.Children.Add(key);
        }
        TextBlock title = Label(heading, paper ? (compact ? 52 : 67) : (compact ? 39 : 52),
            ink, paper ? FontWeights.Normal : FontWeights.Light);
        if (paper) title.Foreground = successInk;
        title.FontFamily = new FontFamily(Display);
        title.TextWrapping = TextWrapping.Wrap;
        title.Margin = new Thickness(0, 0, 0, compact ? 11 : 14);
        content.Children.Add(title);
        TextBlock detail = Label(copy, compact ? 15 : 16, quiet, FontWeights.Normal);
        detail.TextWrapping = TextWrapping.Wrap;
        detail.LineHeight = compact ? 23 : 25;
        if (paper) detail.Foreground = successQuiet;
        detail.Margin = new Thickness(0, 0, 0, paper ? 20 : (compact ? 14 : 22));
        content.Children.Add(detail);

        actions = new StackPanel
        {
            Orientation = Orientation.Horizontal,
            Margin = new Thickness(0, 0, 0, compact ? 0 : 4)
        };
        Grid.SetRow(actions, 1);
        scene.Children.Add(actions);
        return scene;
    }

    private void MessageStrip(StackPanel parent, string heading, string detail)
    {
        Border box = new Border
        {
            Margin = new Thickness(0, 1, 0, 0), Padding = new Thickness(14, 10, 14, 11),
            BorderBrush = Brush(fineLine), BorderThickness = new Thickness(1),
            Background = Brush(highContrast ? canvas : Color.FromArgb(139, 32, 25, 44)),
            CornerRadius = new CornerRadius(8)
        };
        StackPanel stack = new StackPanel();
        stack.Children.Add(Label(heading, 12, ink, FontWeights.SemiBold));
        TextBlock text = Label(detail, 12, quiet, FontWeights.Normal);
        text.Margin = new Thickness(0, 3, 0, 0);
        text.TextWrapping = TextWrapping.Wrap;
        stack.Children.Add(text);
        box.Child = stack;
        parent.Children.Add(box);
    }

    private ProgressBar NewProgressRail()
    {
        ProgressBar progress = new ProgressBar
        {
            IsIndeterminate = true, Height = 6, Focusable = false,
            Background = Brush(fineLine), Foreground = Brush(accent),
            Margin = new Thickness(0, 0, 0, 15)
        };
        AutomationProperties.SetName(progress, "Viro installation in progress");
        FrameworkElementFactory root = new FrameworkElementFactory(typeof(Border));
        root.SetValue(Border.BackgroundProperty, new TemplateBindingExtension(Control.BackgroundProperty));
        root.SetValue(Border.CornerRadiusProperty, new CornerRadius(3));
        root.SetValue(UIElement.ClipToBoundsProperty, true);
        FrameworkElementFactory pulse = new FrameworkElementFactory(typeof(Border), "ViroPulse");
        pulse.SetValue(Border.BackgroundProperty, new TemplateBindingExtension(Control.ForegroundProperty));
        pulse.SetValue(Border.CornerRadiusProperty, new CornerRadius(3));
        pulse.SetValue(FrameworkElement.HorizontalAlignmentProperty, HorizontalAlignment.Left);
        pulse.SetValue(FrameworkElement.WidthProperty, 98.0);
        root.AppendChild(pulse);
        progress.Template = new ControlTemplate(typeof(ProgressBar)) { VisualTree = root };
        progress.Loaded += delegate
        {
            Border p = progress.Template.FindName("ViroPulse", progress) as Border;
            if (p == null) return;
            if (reduceMotion) { p.Visibility = Visibility.Collapsed; return; }
            TranslateTransform x = new TranslateTransform(-98, 0);
            p.RenderTransform = x;
            DoubleAnimation glide = new DoubleAnimation(-98, Math.Max(98, progress.ActualWidth), TimeSpan.FromMilliseconds(1180));
            glide.RepeatBehavior = RepeatBehavior.Forever;
            x.BeginAnimation(TranslateTransform.XProperty, glide);
            progress.Unloaded += delegate { x.BeginAnimation(TranslateTransform.XProperty, null); };
        };
        return progress;
    }

    private void ShowScene(Grid next, int stage, bool animate)
    {
        int generation = ++sceneGeneration;
#if QA
        currentStage = stage;
#endif
        if (hero != null) hero.SetStage(stage);
        if (stage == 2 && !highContrast) EnterPaper(animate);

        // Swap interaction targets immediately. No file operation or button
        // waits for presentation, and reduced motion bypasses it entirely.
        sceneHost.Child = next;
        Button focus = focusAfterTransition;
        if (animate && stage != 2)
        {
            var rise = new TranslateTransform(0, 8);
            next.RenderTransform = rise;
            var settle = new DoubleAnimation(8, 0, TimeSpan.FromMilliseconds(270));
            settle.EasingFunction = new QuarticEase { EasingMode = EasingMode.EaseOut };
            rise.BeginAnimation(TranslateTransform.YProperty, settle);
        }
        Dispatcher.BeginInvoke(DispatcherPriority.Input, new Action(delegate
        {
            if (generation != sceneGeneration || !IsActive) return;
            if (focus != null) focus.Focus();
            else next.Focus();
        }));
    }

    private void EnterPaper(bool animate)
    {
        if (paperMode) return;
        paperMode = true;
        Color before = bodySurface.Color;
        // Ambient glows and editorial captions are decorative; fade them
        // away while the component handles its own warm paper cut.
        FadeAway(ambientVeil, animate, 100);
        FadeAway(artVignette, animate, 410);
        FadeAway(artCaption, animate, 115);
        FadeAway(brandLockup, animate, 115);
        frameRule.Color = PaperRule;

        if (animate)
        {
            var grade = new ColorAnimation(before, Paper, TimeSpan.FromMilliseconds(540))
            {
                EasingFunction = new CubicEase { EasingMode = EasingMode.EaseInOut },
                FillBehavior = FillBehavior.Stop
            };
            grade.Completed += delegate { StopTrackingPaper(); ApplyPaperReadability(); };
            bodySurface.BeginAnimation(SolidColorBrush.ColorProperty, grade);
            bodySurface.Color = Paper;
            trackingPaper = true;
            CompositionTarget.Rendering += TrackPaper;
        }
        else bodySurface.Color = Paper;
        ApplyPaperReadability();
    }

    private static void FadeAway(UIElement element, bool animate, double millis)
    {
        if (element == null) return;
        element.IsHitTestVisible = false;
        if (!animate) { element.Visibility = Visibility.Collapsed; return; }
        var fade = new DoubleAnimation(1, 0, TimeSpan.FromMilliseconds(millis));
        fade.Completed += delegate { element.Visibility = Visibility.Collapsed; };
        element.BeginAnimation(OpacityProperty, fade);
    }

    private void TrackPaper(object sender, EventArgs args) { ApplyPaperReadability(); }

    private void StopTrackingPaper()
    {
        if (!trackingPaper) return;
        CompositionTarget.Rendering -= TrackPaper;
        trackingPaper = false;
    }

    private void ApplyPaperReadability()
    {
        Color background = bodySurface.Color;
        successInk.Color = ReadableAgainst(PaperDeep, background);
        successQuiet.Color = ReadableAgainst(PaperQuiet, background);
        successRule.Color = Contrast(PaperRule, background) > 1.4
            ? PaperRule : Color.FromArgb(82, successInk.Color.R, successInk.Color.G, successInk.Color.B);
        minimizeButton.Foreground = successInk;
        closeButton.Foreground = successInk;
    }

    private static Color ReadableAgainst(Color desired, Color background)
    {
        if (Contrast(desired, background) >= 4.6) return desired;
        return Contrast(Colors.Black, background) >= Contrast(Colors.White, background) ? Colors.Black : Colors.White;
    }

    private static double Contrast(Color a, Color b)
    {
        double x = Luminance(a), y = Luminance(b);
        return (Math.Max(x, y) + .05) / (Math.Min(x, y) + .05);
    }

    private static double Luminance(Color v)
    {
        return .2126 * Linear(v.R / 255.0) + .7152 * Linear(v.G / 255.0) + .0722 * Linear(v.B / 255.0);
    }

    private static double Linear(double v)
    {
        return v <= .04045 ? v / 12.92 : Math.Pow((v + .055) / 1.055, 2.4);
    }

    private Button MakeButton(string label, string name, bool primary, bool chrome, bool paper = false)
    {
        Color idle = paper ? (primary ? Hex(0x312632) : Hex(0xF4EFE5)) :
            (primary ? action : chrome ? Colors.Transparent :
            highContrast ? SystemColors.WindowColor : Hex(0x211C2D));
        Color hover = highContrast ? idle : paper ? (primary ? Hex(0x483748) : Hex(0xEDE4D6))
            : chrome ? Color.FromArgb(27, 118, 102, 133) : primary ? Hex(0xEFE4FF) : Hex(0x3A2B4E);
        Color pressed = highContrast ? idle : paper ? (primary ? Hex(0x282028) : Hex(0xE6DBCD))
            : chrome ? Color.FromArgb(43, 118, 102, 133) : primary ? Hex(0xCAB1F6) : Hex(0x4B375F);
        Color line = primary || chrome ? Colors.Transparent : paper ? Hex(0xAC9E90) : fineLine;
        var fill = Brush(idle);
        var stroke = Brush(line);
        var button = new Button
        {
            Content = label, FontFamily = new FontFamily(TextFace),
            FontSize = chrome ? 19 : 14, FontWeight = chrome ? FontWeights.Normal : FontWeights.SemiBold,
            Background = fill, Foreground = Brush(paper ? (primary ? Hex(0xF8F0E9) : PaperDeep)
                : primary ? actionInk : ink),
            BorderBrush = stroke, BorderThickness = new Thickness(chrome ? 2 : 1.5),
            Height = chrome ? 44 : 47, MinWidth = chrome ? 48 : primary ? 140 : 87,
            Padding = chrome ? new Thickness(0) : new Thickness(19, 0, 19, 0),
            Cursor = Cursors.Hand, FocusVisualStyle = null, VerticalAlignment = VerticalAlignment.Top
        };
        AutomationProperties.SetName(button, name);

        FrameworkElementFactory edge = new FrameworkElementFactory(typeof(Border));
        edge.SetValue(Border.BackgroundProperty, new TemplateBindingExtension(Control.BackgroundProperty));
        edge.SetValue(Border.BorderBrushProperty, new TemplateBindingExtension(Control.BorderBrushProperty));
        edge.SetValue(Border.BorderThicknessProperty, new TemplateBindingExtension(Control.BorderThicknessProperty));
        edge.SetValue(Border.CornerRadiusProperty, new CornerRadius(chrome ? 4 : 8));
        edge.SetValue(Border.PaddingProperty, new TemplateBindingExtension(Control.PaddingProperty));
        FrameworkElementFactory presenter = new FrameworkElementFactory(typeof(ContentPresenter));
        presenter.SetValue(FrameworkElement.HorizontalAlignmentProperty, HorizontalAlignment.Center);
        presenter.SetValue(FrameworkElement.VerticalAlignmentProperty, VerticalAlignment.Center);
        presenter.SetValue(ContentPresenter.RecognizesAccessKeyProperty, true);
        edge.AppendChild(presenter);
        button.Template = new ControlTemplate(typeof(Button)) { VisualTree = edge };

        Action update = delegate
        {
            Color target = button.IsPressed ? pressed : button.IsMouseOver ? hover : idle;
            if (reduceMotion) fill.Color = target;
            else fill.BeginAnimation(SolidColorBrush.ColorProperty,
                new ColorAnimation(target, TimeSpan.FromMilliseconds(105)));
            Color focusColor = highContrast ? (primary ? actionInk : ink) :
                paper ? (primary ? Hex(0xE8C5DE) : Hex(0x49354B)) :
                (chrome && paperMode ? successInk.Color : (primary ? Hex(0x45316F) : Hex(0xCDB5F9)));
            stroke.Color = button.IsKeyboardFocused ? focusColor : line;
            button.Opacity = button.IsEnabled ? 1 : .48;
        };
        button.MouseEnter += delegate { update(); };
        button.MouseLeave += delegate { update(); };
        button.PreviewMouseLeftButtonDown += delegate { Dispatcher.BeginInvoke(DispatcherPriority.Input, update); };
        button.PreviewMouseLeftButtonUp += delegate { Dispatcher.BeginInvoke(DispatcherPriority.Input, update); };
        button.GotKeyboardFocus += delegate { update(); };
        button.LostKeyboardFocus += delegate { update(); };
        button.IsEnabledChanged += delegate { update(); };
        return button;
    }

    private static TextBlock Label(string text, double size, Color color, FontWeight weight)
    {
        return new TextBlock
        {
            Text = text, FontFamily = new FontFamily(TextFace), FontSize = size,
            FontWeight = weight, Foreground = Brush(color)
        };
    }

    private static string SafeCopy(string message, string fallback)
    {
        if (string.IsNullOrWhiteSpace(message) || message.IndexOf(":\\", StringComparison.Ordinal) >= 0 ||
            message.IndexOf("\\\\", StringComparison.Ordinal) >= 0 || message.Length > 240)
            return fallback;
        return message.Trim();
    }

    private static Color Hex(int value)
    {
        return Color.FromRgb((byte)(value >> 16), (byte)(value >> 8), (byte)value);
    }

    private static SolidColorBrush Brush(Color color) { return new SolidColorBrush(color); }
}
