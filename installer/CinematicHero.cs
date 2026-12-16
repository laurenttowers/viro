using System;
using System.ComponentModel;
using System.Diagnostics;
using System.Windows;
using System.Windows.Media;

// Director's Cut motion for the first-run installer. This decorative scene
// does not control installation, delay input, or calculate progress.
public sealed class CinematicHero : FrameworkElement
{
    private static readonly Color Ink = C(11, 10, 17);
    private static readonly Color Paper = C(244, 239, 229);
    private const double OpeningEnd = .92, IdleEnd = 4.45;
    private static readonly double Pi = Math.PI;
    private readonly Stopwatch clock = new Stopwatch();
    private readonly bool reducedMotion, forceMotionPreview;
    private readonly Track paper = new Track(0), gather = new Track(0),
        chroma = new Track(1), scale = new Track(1), roomLight = new Track(.44);
    private bool listening, observing;
    private double t, previousFrame = -1, lastDraw = -1;
    private double revealAt = -1, phaseAt = -1, gatherAt = -1;
    private int stage, phase = -1;

    public CinematicHero(bool reducedMotion, bool forceMotionPreview = false)
    {
        this.reducedMotion = reducedMotion;
        this.forceMotionPreview = forceMotionPreview;
        ClipToBounds = true;
        IsHitTestVisible = false;
        Focusable = false;
        Loaded += delegate
        {
            if (!observing)
            {
                SystemParameters.StaticPropertyChanged += OnSystemChange;
                observing = true;
            }
            ApplyPreferences();
        };
        Unloaded += delegate
        {
            if (observing) SystemParameters.StaticPropertyChanged -= OnSystemChange;
            observing = false;
            StopClock();
        };
        IsVisibleChanged += delegate { RefreshClock(); };
    }

    // 0 ready, 1 working, 2 complete, 3 error, 4 restart needed.
    public void SetStage(int value)
    {
        value = Math.Max(0, Math.Min(4, value));
        if (value == stage) return;
        stage = value;
        bool still = Still;
        var qs = new[] { 0.0, .42, .95, .27, .44 };
        var colors = new[] { 1.0, 1.0, .91, .12, .51 };
        var sizes = new[] { 1.0, 1.025, .895, .94, .964 };
        var luminance = new[] { .44, .68, .37, .15, .31 };
        paper.Go(stage == 2 ? 1 : 0, t, still ? 0 : .88);
        gather.Go(qs[stage], t, still ? 0 : .82);
        chroma.Go(colors[stage], t, still ? 0 : .58);
        scale.Go(sizes[stage], t, still ? 0 : .85);
        roomLight.Go(luminance[stage], t, still ? 0 : .78);
        phase = -1;
        phaseAt = -1;
        revealAt = stage == 2 && !still ? t : -1;
        gatherAt = stage == 1 && !still ? t : -1;
        RefreshClock();
        InvalidateVisual();
    }

    // Authoritative backend milestones, not a count and not a progress bar:
    // 0 preparing, 1 verifying payload, 2 installing, 3 finishing/restart.
    public void SetPhase(int value)
    {
        if (stage != 1) return;
        value = Math.Max(0, Math.Min(3, value));
        if (value == phase) return;
        phase = value;
        bool still = Still;
        phaseAt = still ? -1 : t;
        gather.Go(new[] { .42, .63, .79, .87 }[phase], t, still ? 0 : .75);
        roomLight.Go(new[] { .62, .67, .75, .57 }[phase], t, still ? 0 : .62);
        RefreshClock();
        InvalidateVisual();
    }

#if QA
    // QA-only. Replays just the decorative entry, never restarts Setup.
    public void ReplayArrival()
    {
        if (stage != 0 || Still) return;
        StopClock();
        t = 0;
        revealAt = phaseAt = gatherAt = -1;
        paper.Go(0, t, 0);
        gather.Go(0, t, 0);
        chroma.Go(1, t, 0);
        scale.Go(1, t, 0);
        roomLight.Go(.44, t, 0);
        InvalidateVisual();
        RefreshClock();
    }
#endif

    private bool Still
    {
        get { return reducedMotion || SystemParameters.HighContrast || (!forceMotionPreview && !SystemParameters.ClientAreaAnimation); }
    }

    private void OnSystemChange(object sender, PropertyChangedEventArgs args)
    {
        if (args.PropertyName != "HighContrast" && args.PropertyName != "ClientAreaAnimation") return;
        if (!Dispatcher.CheckAccess())
        {
            Dispatcher.BeginInvoke(new Action(ApplyPreferences));
            return;
        }
        ApplyPreferences();
    }

    private void ApplyPreferences()
    {
        if (Still)
        {
            // A system preference change may cut motion short. Advance to the
            // resolved look rather than replaying the transition if re-enabled.
            t = Math.Max(t + 1.1, IdleEnd);
            StopClock();
        }
        RefreshClock();
        InvalidateVisual();
    }

    private bool Transitioning()
    {
        return t < IdleEnd || paper.Running(t) || gather.Running(t) ||
            chroma.Running(t) || scale.Running(t) || roomLight.Running(t) ||
            (revealAt >= 0 && t - revealAt < .95) ||
            (phaseAt >= 0 && t - phaseAt < .72) ||
            (gatherAt >= 0 && t - gatherAt < .95);
    }

    private void RefreshClock()
    {
        if (Still || !IsLoaded || !IsVisible || !Transitioning())
        {
            StopClock();
            return;
        }
        if (listening) return;
        listening = true;
        previousFrame = -1;
        lastDraw = -1;
        clock.Restart();
        CompositionTarget.Rendering += Tick;
    }

    private void StopClock()
    {
        if (!listening) return;
        CompositionTarget.Rendering -= Tick;
        clock.Stop();
        listening = false;
    }

    private void Tick(object sender, EventArgs args)
    {
        double elapsed = clock.Elapsed.TotalSeconds;
        if (previousFrame >= 0) t += Math.Min(.065, elapsed - previousFrame);
        previousFrame = elapsed;
        bool active = Transitioning();
        if (!active || elapsed - lastDraw > (stage == 0 && t > OpeningEnd ? .027 : .0145))
        {
            lastDraw = elapsed;
            InvalidateVisual();
        }
        if (!active) StopClock();
    }

    protected override void OnRender(DrawingContext dc)
    {
        base.OnRender(dc);
        double w = RenderSize.Width, h = RenderSize.Height;
        if (w < 2 || h < 2) return;

        var bounds = new Rect(0, 0, w, h);
        if (SystemParameters.HighContrast)
        {
            // The art is redundant with shell text; omit it in contrast themes.
            dc.DrawRectangle(SystemColors.WindowBrush, null, bounds);
            return;
        }
        dc.PushClip(new RectangleGeometry(bounds));
        bool still = Still;
        double pap = paper.At(t, still), sat = chroma.At(t, still);
        double level = roomLight.At(t, still), tension = gather.At(t, still);
        double intro = still ? 1 : Unit(t / OpeningEnd);
        double floatTime = still ? 1 : Unit(t / IdleEnd);
        double motion = Ease(floatTime);
        double settle = 1 - motion;
        double pulse = stage == 2 ? Wave(revealAt, .90, still) :
            (stage == 1 ? Math.Max(Wave(phaseAt, .65, still) * .45, Wave(gatherAt, .92, still) * .51) : 0);
        double sweep = stage == 2 ? Sweep(revealAt, .90, still) :
            (stage == 1 && phaseAt >= 0 ? Sweep(phaseAt, .65, still) : Lerp(.08, .93, Ease(intro)));
        double flash = stage == 0 ? Math.Pow(Math.Sin(intro * Pi), 1.50) : pulse;
        // The post-intro drift is one asymmetric ease, not endless rocking.
        double xDrift = .022 * motion + .008 * Math.Sin(floatTime * 1.36 * Pi) * settle;
        double yDrift = -.013 * motion + .005 * Math.Sin(floatTime * 1.8 * Pi) * settle;
        double x = w * Lerp(.497 + xDrift, .510, pap);
        double y = h * Lerp(.461 + yDrift, .461, pap);
        double size = Math.Min(w * .252, h * .245) * scale.At(t, still);
        double roll = Lerp(-7.5 + 3.8 * motion, -.8, pap) + (stage == 2 ? -3.1 * pulse : 0);
        double yaw = Lerp(.41 + .42 * motion, .30, pap) - (stage == 2 ? .24 * pulse : 0);
        double tilt = Lerp(.88 - .39 * motion, .28, pap);

        // The success field matches MainWindow's #F4EFE5 with just a trace of
        // warm directionality in the hero. The crystal never fades out.
        dc.DrawRectangle(Gradient(new Point(.07, .02), new Point(.95, 1),
            S(0, Blend(C(23, 21, 31), C(251, 248, 241), pap)),
            S(.57, Blend(C(18, 15, 29), Paper, pap)),
            S(1, Blend(Ink, Paper, pap))), null, bounds);
        if (pap > .001)
        {
            Glow(dc, w * .16, h * .86, w * .57, h * .47, C(177, 149, 160, (int)(33 * pap)), null);
            Glow(dc, w * .20, h * .26, w * .49, h * .55, C(255, 251, 236, (int)(84 * pap)), null);
        }
        double dusk = 1 - pap;
        if (dusk > .001)
        {
            Glow(dc, w * .52, h * .48, w * .72, h * .63,
                Blend(C(82, 81, 99, (int)(26 * dusk)), C(106, 60, 187, (int)((36 + 25 * level) * dusk)), sat), null);
            Glow(dc, w * .79, h * .64, w * .42, h * .44, C(102, 49, 218, (int)((36 + 35 * level) * sat * dusk)), null);
        }

        // Prepare/verify/install only compact the cloth around the prism.
        // They never encode time remaining or numerical completion.
        double silk = dusk * dusk * (.10 + .90 * sat);
        if (silk > .003)
        {
            dc.PushOpacity(silk);
            double sweepBias = .12 + .77 * motion + .41 * tension;
            DrawRibbon(dc, w, h, sweepBias, level, tension, false);
            DrawRibbon(dc, w, h, sweepBias, level, tension, true);
            dc.Pop();
        }
        if (flash > .002 && stage == 0)
        {
            double opacity = flash * .13;
            dc.DrawRectangle(Specular(sweep, opacity, true), null, bounds);
        }

        Glow(dc, x + size * .18, y + size * 1.01, size * 1.33, size * .44,
            Blend(C(5, 4, 11, 116), C(86, 64, 62, 38), pap), null);
        if (dusk > .001)
            Glow(dc, x + size * .28, y + size * .64, size * 1.19, size * 1.10,
                C(109, 51, 249, (int)((30 + 34 * level) * dusk * sat)), null);

        DrawCrystal(dc, x, y, size, yaw, tilt, roll, level, sweep, flash, pap, sat);
        if (dusk > .005)
        {
            var vignette = new RadialGradientBrush
            {
                Center = new Point(.52, .43), GradientOrigin = new Point(.52, .43),
                RadiusX = .72, RadiusY = .73,
            };
            vignette.GradientStops.Add(S(0, C(5, 4, 10, 0)));
            vignette.GradientStops.Add(S(.50, C(5, 4, 10, 0)));
            vignette.GradientStops.Add(S(1, C(5, 4, 10, (int)(73 * dusk))));
            dc.DrawRectangle(vignette, null, bounds);
        }
        dc.Pop();
    }

    private double Wave(double started, double duration, bool still)
    {
        if (still || started < 0) return 0;
        return Math.Pow(Math.Sin(Unit((t - started) / duration) * Pi), 1.3);
    }

    private double Sweep(double started, double duration, bool still)
    {
        if (still || started < 0) return .52;
        return Lerp(.13, .88, Ease(Unit((t - started) / duration)));
    }

    private static LinearGradientBrush Specular(double at, double strength, bool wide)
    {
        var span = wide ? .22 : .26;
        return Gradient(new Point(.00, .02), new Point(.97, .91),
            S(0, C(255, 249, 251, 0)),
            S(Math.Max(0, at - span), C(255, 249, 251, 0)),
            S(at, C(255, 249, 251, (int)(255 * Unit(strength)))),
            S(Math.Min(1, at + span * .76), C(216, 196, 255, 0)),
            S(1, C(216, 196, 255, 0)));
    }

    private sealed class Track
    {
        private double start, finish, time, duration;
        public Track(double value) { start = finish = value; }
        public bool Running(double now) { return time + duration > now; }
        public double At(double now, bool still)
        {
            if (still || duration <= 0 || now >= time + duration) return finish;
            return Lerp(start, finish, Ease(Unit((now - time) / duration)));
        }
        public void Go(double value, double now, double seconds)
        {
            start = At(now, false);
            finish = value;
            time = now;
            duration = seconds;
        }
    }

    private static double Ease(double x) { return x * x * (3 - 2 * x); }

    private static void DrawRibbon(DrawingContext dc, double w, double h, double bias, double pulse, double tension, bool front)
    {
        const int count = 39;
        var mesh = new Point[count];
        var wings = new double[count];

        double phase = .67 * bias + (front ? 0 : 1.05 - .57 * tension);
        for (int i = 0; i < count; i++)
        {
            double u = i / (double)(count - 1);
            // A single low-to-high S; a shallow trough under the point of the
            // crystal lets the folded trajectories continue offscreen.
            double wave = Math.Sin(u * 2.15 * Pi + phase + .50)
                * (.045 + .047 * Math.Sin(u * Pi));
            double pinch = Math.Pow(Math.Sin(u * Pi), 2) * tension;
            double level = (front ? .749 : .826) - (.39 * u) + wave * (1 - .32 * pinch)
                + pinch * (front ? -.058 : -.090);
            double swell = Math.Pow(Math.Sin(Pi * u), 2);
            mesh[i] = new Point(w * (u * 1.31 - .15), h * level);
            wings[i] = h * (.015 + (front ? .090 : .047) * swell)
                * (.80 + .20 * Math.Sin(u * 1.5 * Pi - .77 * phase)) * (1 - .52 * pinch);
        }

        var fill = new Point[count * 2];
        for (int i = 0; i < count; i++)
        {
            fill[i] = Fold(mesh, wings, i, -1, phase);
            fill[fill.Length - i - 1] = Fold(mesh, wings, i, 1, phase);
        }
        var brush = Gradient(new Point(.05, .40), new Point(.93, .75),
            S(0, C(121, 120, 151, 7)),
            S(.23, C(119, 116, 157, front ? 30 : 15)),
            S(.51, C(107, 70, 191, front ? 61 : 23)),
            S(.77, C(168, 132, 243, (int)((front ? 69 : 34) + 34 * pulse))),
            S(1, C(57, 32, 119, 8)));
        dc.DrawGeometry(brush, null, Path(fill, true));
        var strands = front ? 11 : 7;
        var strand = new Point[count];
        for (int j = 0; j < strands; j++)
        {
            double v = -1 + j * (2.0 / (strands - 1));
            for (int i = 0; i < count; i++) strand[i] = Fold(mesh, wings, i, v, phase);
            bool rim = j == strands - 1;
            var wire = Gradient(new Point(0, .57), new Point(1, .35),
                S(0, C(130, 128, 177, 0)),
                S(.24, C(162, 152, 195, rim ? 48 : 14)),
                S(.55, C(158, 124, 237, rim ? 83 : 23)),
                S(.81, C(197, 169, 255, (int)((rim ? 114 : 31) + 22 * pulse))),
                S(1, C(120, 74, 219, 6)));
            dc.DrawGeometry(null, Stroke(wire, rim ? 1.05 : .64), Path(strand, false));
        }
    }

    private static Point Fold(Point[] points, double[] width, int i, double v, double phase)
    {
        var p = points[i];
        var u = i / (double)(points.Length - 1);
        double spread = width[i];
        double roll = Math.Sin(phase * .9 + u * Pi * 2.0);
        return new Point(p.X + v * spread * (.08 + .20 * roll),
            p.Y + v * spread * (.51 + .27 * Math.Cos(u * 1.8 * Pi - .7 * phase)) + v * v * spread * .17 * roll);
    }

    private static void DrawCrystal(DrawingContext dc, double x, double y, double size,
        double yaw, double tilt, double roll, double pulse, double sweep, double spark,
        double paper, double saturation)
    {
        dc.PushTransform(new TranslateTransform(x, y));
        dc.PushTransform(new RotateTransform(roll));
        // Six vertices of the recognition-critical V. The shear follows the
        // light rather than flipping the glyph on its axis.
        Point a = Project(-1.05, -.70, 0, size, yaw, tilt);
        Point b = Project(-.23, -.79, 0, size, yaw, tilt);
        Point f = Project(-.04, -.44, .04, size, yaw, tilt);
        Point c = Project(1.06, -.88, .04, size, yaw, tilt);
        Point m = Project(.087, -.012, .20, size, yaw, tilt);
        Point d = Project(.001, 1.12, .08, size, yaw, tilt);
        Point[][] facets = {
            new [] { a, b, m },
            new [] { a, m, d },
            new [] { f, c, m },
            new [] { m, c, d },
        };

        for (int layer = 4; layer > 0; layer--)
        {
            Vector depth = new Vector(size * .027 * layer, size * .018 * layer);
            Color metal = Blend(Blend(C(24, 22, 29), C(68, 54, 108), (1 - layer * .18) * saturation),
                Blend(C(148, 135, 149), C(114, 102, 136), layer / 5.0), paper);
            dc.DrawGeometry(Fill(metal), null, Path(Shift(new[] { a, b, m, f, c, d }, depth), true));
        }
        var seam = Fill(Blend(C(18, 15, 25), C(125, 118, 139), paper));
        for (int k = 0; k < facets.Length; k++)
            dc.DrawGeometry(seam, null, Path(facets[k], true));

        var silhouette = new Pen(Fill(Blend(C(187, 175, 223, 67), C(126, 115, 140, 101), paper)), .95);
        for (int k = 0; k < facets.Length; k++)
        {
            Point[] face = Shrink(facets[k], .965);
            var surf = Path(face, true);
            GradientStop[] shade;
            if (k == 0)
                shade = new[] { S(0, C(243, 242, 247)), S(.28, C(171, 170, 187)),
                    S(.66, C(91, 89, 111)), S(1, C(52, 50, 72)) };
            else if (k == 1)
                shade = new[] { S(0, C(238, 237, 248)), S(.27, C(181, 185, 209)),
                    S(.55, C(247, 247, 253)), S(1, C(140, 136, 170)) };
            else if (k == 2)
                shade = new[] { S(0, C(103, 104, 132)), S(.36, C(171, 167, 195)),
                    S(.72, C(241, 235, 251)), S(1, C(126, 112, 166)) };
            else
                shade = new[] { S(0, C(93, 60, 186)), S(.43, C(170, 145, 250)),
                    S(.72, C(125, 85, 228)), S(1, C(69, 34, 139)) };

            if (paper > 0 || saturation < 1)
            {
                for (int s = 0; s < shade.Length; s++)
                {
                    Color c0 = shade[s].Color;
                    var gray = (int)(c0.R * .22 + c0.G * .68 + c0.B * .10);
                    Color matte = k == 3 ? Blend(C(109, 85, 175), c0, .45) :
                        Blend(C(Math.Min(255, gray + 25), Math.Min(255, gray + 23), Math.Min(255, gray + 22)),
                            C(234, 230, 225), .19);
                    Color desat = C(gray, gray, Math.Min(255, gray + 9));
                    shade[s].Color = Blend(Blend(desat, c0, saturation), matte, paper);
                }
            }

            dc.DrawGeometry(Gradient(new Point(.03, .06), new Point(.82, .96), shade), silhouette, surf);
            if (spark > .003)
                dc.DrawGeometry(Specular(sweep, spark * (.19 + .16 * pulse), false), null, surf);

            // A restrained edge bevel naturally fades into the parent pane.
            var bevel = Gradient(new Point(0, .13), new Point(.98, .82),
                S(0, C(255, 254, 255, 158)), S(.42, C(228, 215, 255, 59)), S(1, C(188, 160, 251, 6)));
            var start = face[0];
            var end = face[1];
            var mid = PointBetween(start, end, .82);
            dc.DrawGeometry(null, Stroke(bevel, Math.Max(.8, size * .012)), Path(new[] { start, mid }, false));
        }
        dc.DrawGeometry(null, Stroke(Gradient(new Point(0, 0), new Point(1, 1),
            S(0, C(197, 180, 234, 56)), S(.38, C(244, 231, 255, 169)), S(1, C(170, 142, 245, 14))), 1.12),
            Path(new[] { PointBetween(m, d, .16), PointBetween(m, d, .91) }, false));
        dc.Pop();
        dc.Pop();
    }

    private static Point Project(double x, double y, double z, double size, double yaw, double tilt)
    {
        double xx = x * (.98 + .04 * yaw) + .085 * y * yaw + z * yaw * .24;
        double yy = y + x * .04 * tilt - z * tilt * .10;
        return new Point(xx * size, yy * size);
    }

    private static Point[] Shift(Point[] points, Vector delta)
    {
        var moved = new Point[points.Length];
        for (int i = 0; i < points.Length; i++) moved[i] = points[i] + delta;
        return moved;
    }

    private static Point[] Shrink(Point[] points, double factor)
    {
        var center = new Point((points[0].X + points[1].X + points[2].X) / 3,
            (points[0].Y + points[1].Y + points[2].Y) / 3);
        return new[] { PointBetween(center, points[0], factor), PointBetween(center, points[1], factor),
            PointBetween(center, points[2], factor) };
    }

    private static StreamGeometry Path(Point[] points, bool close)
    {
        var g = new StreamGeometry();
        using (var ctx = g.Open())
        {
            ctx.BeginFigure(points[0], close, close);
            for (int i = 1; i < points.Length; i++) ctx.LineTo(points[i], true, false);
        }
        g.Freeze();
        return g;
    }

    private static void Glow(DrawingContext dc, double x, double y, double rx,
        double ry, Color inner, Pen pen)
    {
        var brush = new RadialGradientBrush();
        brush.GradientStops.Add(S(0, inner));
        brush.GradientStops.Add(S(.45, Color.FromArgb((byte)(inner.A * .45), inner.R, inner.G, inner.B)));
        brush.GradientStops.Add(S(1, Color.FromArgb(0, inner.R, inner.G, inner.B)));
        dc.DrawEllipse(brush, pen, new Point(x, y), rx, ry);
    }

    private static LinearGradientBrush Gradient(Point start, Point end, params GradientStop[] stops)
    {
        var b = new LinearGradientBrush { StartPoint = start, EndPoint = end };
        for (int i = 0; i < stops.Length; i++) b.GradientStops.Add(stops[i]);
        return b;
    }

    private static SolidColorBrush Fill(Color c) { return new SolidColorBrush(c); }
    private static Pen Stroke(Brush b, double radius)
    {
        return new Pen(b, radius) { StartLineCap = PenLineCap.Round, EndLineCap = PenLineCap.Round, LineJoin = PenLineJoin.Round };
    }

    private static GradientStop S(double pos, Color c) { return new GradientStop(c, pos); }
    private static Color C(int r, int g, int b, int a = 255) { return Color.FromArgb((byte)a, (byte)r, (byte)g, (byte)b); }
    private static double Unit(double x) { return Math.Max(0, Math.Min(1, x)); }
    private static double Lerp(double a, double b, double v) { return a + (b - a) * v; }
    private static Point PointBetween(Point a, Point b, double v) { return a + (b - a) * v; }
    private static Color Blend(Color a, Color b, double x)
    {
        return C((int)Lerp(a.R, b.R, x), (int)Lerp(a.G, b.G, x), (int)Lerp(a.B, b.B, x), (int)Lerp(a.A, b.A, x));
    }
}
