@echo off
chcp 65001 >nul
powershell -NoProfile -ExecutionPolicy Bypass -Command "$s=Get-Content -LiteralPath '%~f0' -Raw -Encoding UTF8; iex $s.Substring($s.IndexOf('PS'+'BEGIN')+7)"
if errorlevel 1 pause
exit /b
PSBEGIN
$code = @'
using System;
using System.IO;
using System.IO.Compression;
using System.Text;
using System.Threading;
using System.Diagnostics;
using System.Runtime.InteropServices;
public class CanalBreezeWall {
    [DllImport("kernel32.dll")] static extern IntPtr GetStdHandle(int n);
    [DllImport("kernel32.dll")] static extern bool GetConsoleMode(IntPtr h, out int m);
    [DllImport("kernel32.dll")] static extern bool SetConsoleMode(IntPtr h, int m);

    static int SW, SH;
    static byte[] baseRgb;
    static int W, H, PH;
    static int[] pix;
    static int[] baseScaled;
    static int[] prevFg;
    static int[] prevBg;
    static bool[] rowDirty;
    static int cachedW = -1, cachedH = -1;
    static int cachedTop, cachedBot;
    static string fpsPath = Path.Combine(
        Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData),
        "ttywall\\fps.txt");
    static int targetFps = 30;
    static double nextFpsCheck = 0.0;

    static void PollFps(double now) {
        if (now < nextFpsCheck) return;
        nextFpsCheck = now + 0.4;
        try {
            if (File.Exists(fpsPath)) {
                string txt = File.ReadAllText(fpsPath).Trim();
                targetFps = (txt == "60") ? 60 : 30;
            }
        } catch {}
    }

    static void PaceFrame(Stopwatch sw, double frameStartMs) {
        int budget = (targetFps >= 60) ? 16 : 33;
        int spent = (int)(sw.Elapsed.TotalMilliseconds - frameStartMs);
        int sleepMs = budget - spent;
        if (sleepMs > 0) Thread.Sleep(sleepMs);
    }

    static void LoadBase(string b64, int sw, int sh) {
        SW = sw; SH = sh;
        byte[] comp = Convert.FromBase64String(b64);
        baseRgb = new byte[sw * sh * 3];
        using (var ms = new MemoryStream(comp))
        using (var ds = new DeflateStream(ms, CompressionMode.Decompress)) {
            int off = 0;
            while (off < baseRgb.Length) {
                int n = ds.Read(baseRgb, off, baseRgb.Length - off);
                if (n <= 0) break;
                off += n;
            }
        }
    }

    static int Pack(int r, int g, int b) {
        r = r < 0 ? 0 : (r > 255 ? 255 : (r & 252));
        g = g < 0 ? 0 : (g > 255 ? 255 : (g & 252));
        b = b < 0 ? 0 : (b > 255 ? 255 : (b & 252));
        return (r << 16) | (g << 8) | b;
    }

    static int Mix(int c1, int c2, double t) {
        if (t <= 0) return c1;
        if (t >= 1) return c2;
        int r1 = (c1 >> 16) & 255, g1 = (c1 >> 8) & 255, b1 = c1 & 255;
        int r2 = (c2 >> 16) & 255, g2 = (c2 >> 8) & 255, b2 = c2 & 255;
        return Pack((int)(r1 + (r2 - r1) * t), (int)(g1 + (g2 - g1) * t), (int)(b1 + (b2 - b1) * t));
    }

    static int SampleBase(double nx, double ny) {
        if (nx < 0) nx = 0; if (nx > 1) nx = 1;
        if (ny < 0) ny = 0; if (ny > 1) ny = 1;
        int sx = Math.Min(SW - 1, (int)(nx * SW));
        int sy = Math.Min(SH - 1, (int)(ny * SH));
        int o = (sy * SW + sx) * 3;
        return Pack(baseRgb[o], baseRgb[o + 1], baseRgb[o + 2]);
    }

    static bool PrepareScaledCache(out int imgTop, out int imgBot) {
        bool resized = false;
        if (cachedW != W || cachedH != H || baseScaled == null) {
            resized = true;
            cachedW = W;
            cachedH = H;
            PH = H * 2;
            pix = new int[W * PH];
            baseScaled = new int[W * PH];
            prevFg = new int[W * H];
            prevBg = new int[W * H];
            rowDirty = new bool[H];
            for (int i = 0; i < prevFg.Length; i++) {
                prevFg[i] = -1;
                prevBg[i] = -1;
            }
            for (int r = 0; r < H; r++) rowDirty[r] = true;

            double srcAspect = SW / (double)SH;
            double dstAspect = W / (double)PH;
            double u0 = 0.0, u1 = 1.0, v0 = 0.0, v1 = 1.0;
            if (dstAspect < srcAspect) {
                double keep = dstAspect / srcAspect;
                double pad = (1.0 - keep) * 0.5;
                u0 = pad; u1 = 1.0 - pad;
            } else if (dstAspect > srcAspect) {
                double keepV = srcAspect / dstAspect;
                double padV = (1.0 - keepV) * 0.5;
                v0 = padV; v1 = 1.0 - padV;
            }
            cachedTop = 0;
            cachedBot = PH;

            for (int py = 0; py < PH; py++) {
                double ny = v0 + (py / (double)Math.Max(1, PH - 1)) * (v1 - v0);
                int rowOff = py * W;
                for (int px = 0; px < W; px++) {
                    double nx = u0 + (px / (double)Math.Max(1, W - 1)) * (u1 - u0);
                    baseScaled[rowOff + px] = SampleBase(nx, ny);
                }
            }
            Array.Copy(baseScaled, pix, pix.Length);
            Console.Write("\u001b[?7l\u001b[0m\u001b[2J");
        }
        imgTop = cachedTop;
        imgBot = cachedBot;
        return resized;
    }

    static void RestoreBand(int py0, int py1) {
        if (py0 < 0) py0 = 0;
        if (py1 >= PH) py1 = PH - 1;
        if (py1 < py0) return;
        int start = py0 * W;
        int count = (py1 - py0 + 1) * W;
        Array.Copy(baseScaled, start, pix, start, count);
        int r0 = py0 / 2;
        int r1 = py1 / 2;
        for (int r = r0; r <= r1; r++) rowDirty[r] = true;
    }

    static double Hash(int a, int b, int c) {
        double v = Math.Sin(a * 12.9898 + b * 78.233 + c * 37.719) * 43758.5453;
        return v - Math.Floor(v);
    }

    static void EmitFrame(StringBuilder sb) {
        sb.Clear();
        sb.Append("\u001b[?2026h");
        int lastFg = -1, lastBg = -1;
        int curR = -1, curC = -1;

        for (int r = 0; r < H; r++) {
            if (!rowDirty[r]) continue;
            rowDirty[r] = false;
            int topOff = (r * 2) * W;
            int botOff = (r * 2 + 1) * W;
            int cellRow = r * W;

            for (int c = 0; c < W; c++) {
                int ci = cellRow + c;
                int fg = pix[topOff + c];
                int bg = pix[botOff + c];
                if (fg == prevFg[ci] && bg == prevBg[ci]) {
                    continue;
                }
                prevFg[ci] = fg;
                prevBg[ci] = bg;

                if (r != curR || c != curC) {
                    sb.Append("\u001b[").Append(r + 1).Append(';').Append(c + 1).Append('H');
                }

                if (fg == bg) {
                    if (bg != lastBg) {
                        sb.Append("\u001b[48;2;").Append((bg >> 16) & 255).Append(';').Append((bg >> 8) & 255).Append(';').Append(bg & 255).Append('m');
                        lastBg = bg;
                    }
                    sb.Append(' ');
                } else {
                    if (fg != lastFg) {
                        sb.Append("\u001b[38;2;").Append((fg >> 16) & 255).Append(';').Append((fg >> 8) & 255).Append(';').Append(fg & 255).Append('m');
                        lastFg = fg;
                    }
                    if (bg != lastBg) {
                        sb.Append("\u001b[48;2;").Append((bg >> 16) & 255).Append(';').Append((bg >> 8) & 255).Append(';').Append(bg & 255).Append('m');
                        lastBg = bg;
                    }
                    sb.Append('\u2580');
                }
                curR = r;
                curC = c + 1;
            }
        }
        sb.Append("\u001b[0m\u001b[?2026l");
        if (sb.Length > 20) {
            Console.Write(sb.ToString());
        }
    }
    public static void Run() {
        IntPtr h = GetStdHandle(-11);
        int mode = 0;
        if (GetConsoleMode(h, out mode)) SetConsoleMode(h, mode | 4);
        Console.OutputEncoding = new UTF8Encoding(false);
        Console.CursorVisible = false;

        LoadBase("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", 512, 288);

        StringBuilder sb = new StringBuilder(65536);
        Stopwatch sw = new Stopwatch();
        sw.Start();
        Console.Write("\u001b[?7l\u001b[2J");

        try {
            while (true) {
                double frameStartMs = sw.Elapsed.TotalMilliseconds;
                double t = frameStartMs * 0.001;
                PollFps(t);

                int cw = 144, ch = 62;
                try {
                    cw = Math.Max(60, Console.WindowWidth);
                    ch = Math.Max(24, Console.WindowHeight);
                } catch {}
                W = cw; H = ch;

                int top, bot;
                bool full = PrepareScaledCache(out top, out bot);
                int dh = Math.Max(1, bot - top);

                int wX0 = (int)(0.04 * W), wX1 = (int)(0.38 * W);
                int wY0 = top + (int)(0.22 * dh), wY1 = top + (int)(0.64 * dh);
                int watY0 = top + (int)(0.858 * dh);

                if (!full) {
                    RestoreBand(wY0, Math.Max(wY1, top + (int)(0.83 * dh)));
                    RestoreBand(watY0, PH - 1);
                }

                // 1. Clean non-smearing willow branch sway (12.0s seamless loop)
                for (int y = wY0; y <= wY1; y++) {
                    double ry = (y - wY0) / (double)Math.Max(1, wY1 - wY0);
                    int shift = (int)Math.Round(Math.Sin(t * 1.57079632679 - ry * 3.0) * (0.4 + ry * 0.8));
                    if (shift == 0) continue;
                    for (int x = wX0; x <= wX1; x++) {
                        int sx = Math.Max(wX0, Math.Min(wX1, x - shift));
                        int srcC = baseScaled[y * W + sx];
                        int curC = baseScaled[y * W + x];
                        bool srcLeaf = (((srcC >> 16) & 255) < 165 && ((srcC >> 8) & 255) < 180);
                        bool curLeaf = (((curC >> 16) & 255) < 165 && ((curC >> 8) & 255) < 180);
                        if (srcLeaf) {
                            pix[y * W + x] = srcC;
                        } else if (curLeaf) {
                            pix[y * W + x] = Pack(228, 236, 224);
                        }
                    }
                }

                // 2. Horizontal canal water ripples (12.0s seamless loop)
                for (int y = watY0; y < PH; y++) {
                    double wy = (y - watY0) / (double)Math.Max(1, PH - watY0);
                    int wave = (int)Math.Round(Math.Sin(y * 1.15 - t * 2.617993878) * (0.45 + wy * 0.95));
                    for (int x = 0; x < W; x++) {
                        int sx = Math.Max(0, Math.Min(W - 1, x + wave));
                        int col = baseScaled[y * W + sx];
                        double hl = Math.Sin(x * 0.08 + t * 2.094395102) * Math.Sin(y * 1.7 - t * 3.141592654);
                        if (hl > 0.88 && (y % 2 == 0)) {
                            col = Mix(col, Pack(186, 218, 212), 0.24);
                        }
                        pix[y * W + x] = col;
                    }
                }

                // 3. Drifting willow leaves (exact integer laps per 12.0s)
                double spanX = Math.Max(1.0, W * 0.65);
                double spanY = Math.Max(8.0, 0.58 * dh);
                for (int i = 0; i < 12; i++) {
                    double lapsX = 1.0 + (i % 3);
                    double lapsY = 1.0 + (i % 2);
                    double px = ((i * 29.0 + t * (lapsX * spanX / 12.0)) % spanX);
                    double py = top + (0.25 * dh) + ((i * 11.0 + t * (lapsY * spanY / 12.0) + Math.Sin(t * 2.094395102 + i) * 2.0 + spanY) % spanY);
                    int ix = Math.Max(0, Math.Min(W - 1, (int)px));
                    int iy = Math.Max(0, Math.Min(PH - 1, (int)py));
                    pix[iy * W + ix] = Pack(128, 166, 128);
                    rowDirty[iy / 2] = true;
                }

                EmitFrame(sb);
                PaceFrame(sw, frameStartMs);
            }
        } finally {
            Console.Write("\u001b[0m");
            Console.CursorVisible = true;
        }
    }
}
'@;
Add-Type -TypeDefinition $code;
[CanalBreezeWall]::Run();
