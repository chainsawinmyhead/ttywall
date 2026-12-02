@echo off
chcp 65001 >nul
powershell -NoProfile -ExecutionPolicy Bypass -Command "$s=Get-Content -LiteralPath '%~f0' -Raw; iex $s.Substring($s.IndexOf('PS'+'BEGIN')+7)"
if errorlevel 1 pause
exit /b
PSBEGIN
$code = '
using System;
using System.Text;
using System.Threading;
using System.Diagnostics;
using System.Runtime.InteropServices;

public class CmdRose3D {
    [StructLayout(LayoutKind.Sequential)]
    struct COORD {
        public short X;
        public short Y;
    }

    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    struct CONSOLE_FONT_INFOEX {
        public uint cbSize;
        public uint nFont;
        public COORD dwFontSize;
        public int FontFamily;
        public int FontWeight;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 32)]
        public string FaceName;
    }

    [DllImport("kernel32.dll")] static extern IntPtr GetStdHandle(int n);
    [DllImport("kernel32.dll")] static extern bool GetConsoleMode(IntPtr h, out int m);
    [DllImport("kernel32.dll")] static extern bool SetConsoleMode(IntPtr h, int m);
    [DllImport("kernel32.dll", SetLastError = true)] static extern bool GetCurrentConsoleFontEx(IntPtr h, bool maxWin, ref CONSOLE_FONT_INFOEX info);
    [DllImport("kernel32.dll", SetLastError = true)] static extern bool SetCurrentConsoleFontEx(IntPtr h, bool maxWin, ref CONSOLE_FONT_INFOEX info);
    [DllImport("kernel32.dll")] static extern COORD GetLargestConsoleWindowSize(IntPtr h);

    static int W;
    static int H;
    static double[] zb;
    static byte[] cellCh;
    static byte[] cellR;
    static byte[] cellG;
    static byte[] cellB;
    static string ramp = " .,:;-=+*#%@";
    static int rampLen;

    const int SN = 10;
    const int WN = 9;
    static double[] vx = new double[SN * WN];
    static double[] vy = new double[SN * WN];
    static double[] vz = new double[SN * WN];
    static double[] sx = new double[SN * WN];
    static double[] sy = new double[SN * WN];
    static double[] vLum = new double[SN * WN];
    static byte[] vR = new byte[SN * WN];
    static byte[] vG = new byte[SN * WN];
    static byte[] vB = new byte[SN * WN];

    static double Smooth(double x) {
        if (x <= 0.0) return 0.0;
        if (x >= 1.0) return 1.0;
        return x * x * (3.0 - 2.0 * x);
    }

    static double Hash3(int a, int b, int c) {
        double v = Math.Sin(a * 12.9898 + b * 78.233 + c * 37.719) * 43758.5453;
        return v - Math.Floor(v);
    }

    static void EvalRoseColor(double lum, double seedGlow, out byte cr, out byte cg, out byte cb) {
        if (lum < 0.02) lum = 0.02;
        if (lum > 1.18) lum = 1.18;
        int r, g, b;
        if (lum < 0.30) {
            double u = lum / 0.30;
            r = (int)(30 + 88 * u);
            g = (int)(8 + 26 * u);
            b = (int)(20 + 46 * u);
        } else if (lum < 0.72) {
            double u = (lum - 0.30) / 0.42;
            r = (int)(118 + 102 * u);
            g = (int)(34 + 94 * u);
            b = (int)(66 + 92 * u);
        } else {
            double u = (lum - 0.72) / 0.46;
            r = (int)(220 + 35 * u);
            g = (int)(128 + 120 * u);
            b = (int)(158 + 94 * u);
        }
        if (seedGlow > 0.01) {
            double sg = seedGlow * 0.82;
            r = (int)(r + (255 - r) * sg);
            g = (int)(g + (248 - g) * sg);
            b = (int)(b + (252 - b) * sg);
        }
        cr = (byte)(r < 0 ? 0 : (r > 255 ? 255 : r));
        cg = (byte)(g < 0 ? 0 : (g > 255 ? 255 : g));
        cb = (byte)(b < 0 ? 0 : (b > 255 ? 255 : b));
    }

    static void PlotCell(int x, int y, double z, int chI, int r, int g, int b) {
        if (x < 0 || x >= W || y < 0 || y >= H) return;
        int idx = y * W + x;
        if (z > zb[idx]) {
            zb[idx] = z;
            cellCh[idx] = (byte)(chI < 1 ? 1 : (chI >= rampLen ? rampLen - 1 : chI));
            cellR[idx] = (byte)(r < 0 ? 0 : (r > 255 ? 255 : r));
            cellG[idx] = (byte)(g < 0 ? 0 : (g > 255 ? 255 : g));
            cellB[idx] = (byte)(b < 0 ? 0 : (b > 255 ? 255 : b));
        }
    }

    static void RasterTri(int i0, int i1, int i2, double seedGlow) {
        double x0 = sx[i0], y0 = sy[i0], z0 = vz[i0], l0 = vLum[i0];
        double x1 = sx[i1], y1 = sy[i1], z1 = vz[i1], l1 = vLum[i1];
        double x2 = sx[i2], y2 = sy[i2], z2 = vz[i2], l2 = vLum[i2];

        double area = (x1 - x0) * (y2 - y0) - (x2 - x0) * (y1 - y0);
        if (Math.Abs(area) < 0.08) {
            int cx0 = (int)Math.Round((x0 + x1 + x2) * 0.333333);
            int cy0 = (int)Math.Round((y0 + y1 + y2) * 0.333333);
            if (cx0 >= 0 && cx0 < W && cy0 >= 0 && cy0 < H) {
                double zc = (z0 + z1 + z2) * 0.333333;
                int idc = cy0 * W + cx0;
                if (zc > zb[idc]) {
                    zb[idc] = zc;
                    double lc = (l0 + l1 + l2) * 0.333333;
                    byte cr, cg, cb;
                    EvalRoseColor(lc, seedGlow, out cr, out cg, out cb);
                    int chI = (int)(lc * (rampLen - 1.0));
                    if (chI < 1) chI = 1;
                    if (chI >= rampLen) chI = rampLen - 1;
                    cellCh[idc] = (byte)chI;
                    cellR[idc] = cr; cellG[idc] = cg; cellB[idc] = cb;
                }
            }
            return;
        }

        int minX = (int)Math.Floor(Math.Min(x0, Math.Min(x1, x2)));
        int maxX = (int)Math.Ceiling(Math.Max(x0, Math.Max(x1, x2)));
        int minY = (int)Math.Floor(Math.Min(y0, Math.Min(y1, y2)));
        int maxY = (int)Math.Ceiling(Math.Max(y0, Math.Max(y1, y2)));

        if (maxX < 0 || minX >= W || maxY < 0 || minY >= H) return;
        if (minX < 0) minX = 0;
        if (maxX >= W) maxX = W - 1;
        if (minY < 0) minY = 0;
        if (maxY >= H) maxY = H - 1;

        double invArea = 1.0 / area;
        for (int py = minY; py <= maxY; py++) {
            double fy = py + 0.5;
            int rowOff = py * W;
            for (int px = minX; px <= maxX; px++) {
                double fx = px + 0.5;
                double w0 = ((x1 - fx) * (y2 - fy) - (x2 - fx) * (y1 - fy)) * invArea;
                if (w0 < -0.025) continue;
                double w1 = ((x2 - fx) * (y0 - fy) - (x0 - fx) * (y2 - fy)) * invArea;
                if (w1 < -0.025) continue;
                double w2 = 1.0 - w0 - w1;
                if (w2 < -0.025) continue;

                double z = w0 * z0 + w1 * z1 + w2 * z2;
                int idx = rowOff + px;
                if (z > zb[idx]) {
                    zb[idx] = z;
                    double lum = w0 * l0 + w1 * l1 + w2 * l2;
                    byte cr, cg, cb;
                    EvalRoseColor(lum, seedGlow, out cr, out cg, out cb);
                    int chI = (int)(lum * (rampLen - 1.0));
                    if (chI < 1) chI = 1;
                    if (chI >= rampLen) chI = rampLen - 1;
                    cellCh[idx] = (byte)chI;
                    cellR[idx] = cr; cellG[idx] = cg; cellB[idx] = cb;
                }
            }
        }
    }

    public static void Run() {
        IntPtr h = GetStdHandle(-11);
        int mode = 0;
        if (GetConsoleMode(h, out mode)) { SetConsoleMode(h, mode | 4); }
        Console.OutputEncoding = new UTF8Encoding(false);
        Console.CursorVisible = false;

        CONSOLE_FONT_INFOEX origFont = new CONSOLE_FONT_INFOEX();
        origFont.cbSize = (uint)Marshal.SizeOf(typeof(CONSOLE_FONT_INFOEX));
        bool hasOrigFont = GetCurrentConsoleFontEx(h, false, ref origFont);

        bool fontChanged = false;
        if (hasOrigFont) {
            CONSOLE_FONT_INFOEX smallFont = new CONSOLE_FONT_INFOEX();
            smallFont.cbSize = (uint)Marshal.SizeOf(typeof(CONSOLE_FONT_INFOEX));
            smallFont.nFont = 0;
            smallFont.dwFontSize = new COORD { X = 0, Y = 9 };
            smallFont.FontFamily = 54;
            smallFont.FontWeight = 700;
            smallFont.FaceName = "Consolas";
            fontChanged = SetCurrentConsoleFontEx(h, false, ref smallFont);
        }

        double aspect = 2.0;
        CONSOLE_FONT_INFOEX curFont = new CONSOLE_FONT_INFOEX();
        curFont.cbSize = (uint)Marshal.SizeOf(typeof(CONSOLE_FONT_INFOEX));
        if (GetCurrentConsoleFontEx(h, false, ref curFont) && curFont.dwFontSize.X > 0 && curFont.dwFontSize.Y > 0) {
            aspect = (double)curFont.dwFontSize.Y / (double)curFont.dwFontSize.X;
            if (aspect < 1.3) aspect = 1.3;
            if (aspect > 2.6) aspect = 2.6;
        }

        W = 144;
        H = 62;
        try {
            W = Math.Max(40, Console.WindowWidth);
            H = Math.Max(20, Console.WindowHeight);
        } catch {}
        int size = W * H;
        zb = new double[size];
        cellCh = new byte[size];
        cellR = new byte[size];
        cellG = new byte[size];
        cellB = new byte[size];
        rampLen = ramp.Length;

        double cx = W * 0.50;
        double cy = H * 0.50;
        double scaleY = Math.Min(H * 0.36, (W / aspect) * 0.36);
        double scaleX = scaleY * aspect;
        double pScaleX = W / 143.0;
        double pScaleY = H / 62.0;
        double camDist = 4.4;

        int[] ringCnt = new int[] { 5, 6, 7, 6, 5 };
        double[] ringOff = new double[] { 0.20, 0.72, 0.15, 0.58, 0.05 };
        double[] ringLen = new double[] { 0.40, 0.56, 0.74, 0.92, 1.12 };
        double[] ringWid = new double[] { 0.34, 0.48, 0.62, 0.78, 0.98 };
        double[] ringBaseR = new double[] { 0.02, 0.05, 0.09, 0.14, 0.18 };
        double[] ringBaseY = new double[] { -0.10, -0.14, -0.18, -0.22, -0.26 };
        double[] ringOpenA = new double[] { 0.22, 0.50, 0.82, 1.14, 1.42 };
        double[] ringDelay = new double[] { 0.48, 0.36, 0.24, 0.12, 0.00 };

        int totalPetals = 29;
        int[] pRing = new int[totalPetals];
        double[] pPhi = new double[totalPetals];
        double[] pJit = new double[totalPetals];
        int pi = 0;
        for (int rg = 0; rg < 5; rg++) {
            int cnt = ringCnt[rg];
            for (int k = 0; k < cnt; k++) {
                pRing[pi] = rg;
                pPhi[pi] = ringOff[rg] + k * (6.2831853 / cnt) + (Hash3(rg, k, 1) - 0.5) * 0.10;
                pJit[pi] = (Hash3(rg, k, 2) - 0.5) * 0.07;
                pi++;
            }
        }

        double[] sArr = new double[SN];
        double[] sProf = new double[SN];
        for (int i = 0; i < SN; i++) {
            double s = i / (double)(SN - 1);
            sArr[i] = s;
            double sp = Math.Sin(Math.PI * Math.Pow(s, 0.64));
            sProf[i] = sp > 0.0 ? Math.Pow(sp, 0.56) : 0.0;
        }
        double[] wArr = new double[WN];
        for (int i = 0; i < WN; i++) {
            wArr[i] = -1.0 + 2.0 * i / (double)(WN - 1);
        }

        int quadsPerPetal = (SN - 1) * (WN - 1);
        bool[] quadDet = new bool[totalPetals * quadsPerPetal];

        int coreLat = 12;
        int coreLon = 24;
        bool[] coreDet = new bool[coreLat * coreLon];

        int maxPart = 10000;
        double[] pPx = new double[maxPart];
        double[] pPy = new double[maxPart];
        double[] pPz = new double[maxPart];
        double[] pVx = new double[maxPart];
        double[] pVy = new double[maxPart];
        double[] pAge = new double[maxPart];
        double[] pMax = new double[maxPart];
        double[] pSeed = new double[maxPart];
        byte[] pR = new byte[maxPart];
        byte[] pG = new byte[maxPart];
        byte[] pB = new byte[maxPart];
        byte[] pKind = new byte[maxPart];
        int partCount = 0;

        double lx = -0.32, ly = 0.54, lz = 0.78;
        double ll = Math.Sqrt(lx * lx + ly * ly + lz * lz);
        lx /= ll; ly /= ll; lz /= ll;

        StringBuilder sb = new StringBuilder(size * 18);
        byte[] prevCi = new byte[size];
        int[] prevKey = new int[size];
        for (int i = 0; i < size; i++) prevKey[i] = -2;
        string fpsPath = System.IO.Path.Combine(
            Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData),
            "ttywall\\fps.txt");
        int targetFps = 30;
        double nextFpsCheck = 0.0;
        Stopwatch sw = new Stopwatch();
        sw.Start();
        double lastTime = 0.0;
        double cycleT = 0.0;
        double cycleDur = 10.4;

        Console.Write("\u001b[?7l\u001b[0m\u001b[2J");
        try {
            while (true) {
                if (Console.KeyAvailable) {
                    ConsoleKey k = Console.ReadKey(true).Key;
                    if (k == ConsoleKey.Escape || k == ConsoleKey.Q) break;
                }

                double frameStartMs = sw.Elapsed.TotalMilliseconds;
                double now = frameStartMs * 0.001;
                if (now >= nextFpsCheck) {
                    nextFpsCheck = now + 0.4;
                    try {
                        if (System.IO.File.Exists(fpsPath)) {
                            string txt = System.IO.File.ReadAllText(fpsPath).Trim();
                            targetFps = (txt == "60") ? 60 : 30;
                        }
                    } catch {}
                }
                int curW = W, curH = H;
                try {
                    curW = Math.Max(40, Console.WindowWidth);
                    curH = Math.Max(20, Console.WindowHeight);
                } catch {}
                if (curW != W || curH != H) {
                    W = curW;
                    H = curH;
                    size = W * H;
                    zb = new double[size];
                    cellCh = new byte[size];
                    cellR = new byte[size];
                    cellG = new byte[size];
                    cellB = new byte[size];
                    prevCi = new byte[size];
                    prevKey = new int[size];
                    for (int i = 0; i < size; i++) prevKey[i] = -2;
                    sb.EnsureCapacity(size * 18);
                    cx = W * 0.50;
                    cy = H * 0.50;
                    scaleY = Math.Min(H * 0.36, (W / aspect) * 0.36);
                    scaleX = scaleY * aspect;
                    pScaleX = W / 144.0;
                    pScaleY = H / 62.0;
                    Console.Write("\u001b[?7l\u001b[0m\u001b[2J");
                }

                double dt = now - lastTime;
                if (dt > 0.05) dt = 0.05;
                if (dt < 0.001) dt = 0.001;
                lastTime = now;
                cycleT += dt;

                if (cycleT >= cycleDur) {
                    cycleT -= cycleDur;
                    Array.Clear(quadDet, 0, quadDet.Length);
                    Array.Clear(coreDet, 0, coreDet.Length);
                    partCount = 0;
                }

                for (int i = 0; i < size; i++) {
                    zb[i] = -1e9;
                    cellCh[i] = 0;
                }

                double grow = Smooth(cycleT / 2.1);
                double flowerScale = 0.02 + 0.98 * Math.Pow(grow, 0.80);
                double seedGlow = 1.0 - Smooth(cycleT / 1.0);
                double bloom = Smooth((cycleT - 1.5) / 4.2);

                double yaw = cycleT * 0.44;
                double camTilt = 0.74 + 0.30 * bloom + 0.06 * Math.Sin(cycleT * 0.55);
                double roll = 0.06 * Math.Sin(cycleT * 0.45);

                double cY = Math.Cos(yaw), sY = Math.Sin(yaw);
                double cT = Math.Cos(camTilt), sT = Math.Sin(camTilt);
                double cR = Math.Cos(roll), sR = Math.Sin(roll);

                if (cycleT < 0.85) {
                    double pulse = Smooth(cycleT / 0.20) * (1.0 - Smooth((cycleT - 0.30) / 0.55));
                    if (pulse > 0.01) {
                        int gx0 = (int)Math.Round(cx);
                        int gy0 = (int)Math.Round(cy);
                        for (int dy = -1; dy <= 1; dy++) {
                            for (int dx = -4; dx <= 4; dx++) {
                                double d = Math.Sqrt(dx * dx * 0.14 + dy * dy * 1.4);
                                double iv = Math.Max(0.0, 1.0 - d * 0.65) * pulse;
                                if (iv > 0.08) {
                                    int chI = (int)(iv * (rampLen - 1.0));
                                    PlotCell(gx0 + dx, gy0 + dy, 5.0, chI, (int)(255 * iv), (int)(244 * iv), (int)(250 * iv));
                                }
                            }
                        }
                    }
                }

                if (cycleT < 9.2) {
                    for (int p = 0; p < totalPetals; p++) {
                        int rg = pRing[p];
                        double rf = rg / 4.0;
                        double phi = pPhi[p];
                        double cPhi = Math.Cos(phi), sPhi = Math.Sin(phi);

                        double dly = ringDelay[rg];
                        double pb = Smooth((bloom - dly) / (1.0 - dly));

                        double pLen = ringLen[rg] * (1.0 + pJit[p]);
                        double pWid = ringWid[rg] * (1.0 + pJit[p] * 0.6);
                        double rBase = ringBaseR[rg] * (0.45 + 0.55 * pb);
                        double yBase = ringBaseY[rg];
                        double oA = ringOpenA[rg];
                        double sinO = Math.Sin(oA), cosO = Math.Cos(oA);
                        double curlFac = 0.10 + 0.48 * pb * Math.Pow(rf, 0.75);
                        double pTint = pJit[p] * 0.8;

                        for (int isIdx = 0; isIdx < SN; isIdx++) {
                            double s = sArr[isIdx];
                            double pr = sProf[isIdx];
                            double s2 = s * s;
                            double s3 = s2 * s;

                            double budR = rBase + pLen * (0.42 * Math.Sin(s * 2.25) * (0.50 + 0.50 * rf));
                            double budY = yBase + pLen * (0.86 * Math.Pow(s, 0.84));

                            double curl = curlFac * s3;
                            double openR = rBase + pLen * (s * sinO + curl * 0.52);
                            double openY = yBase + pLen * (s * cosO - curl * 0.44);

                            double spR = budR * (1.0 - pb) + openR * pb;
                            double spY = budY * (1.0 - pb) + openY * pb;
                            double halfW = pWid * (0.52 + 0.48 * pb) * pr * 0.55;
                            double cupDepth = halfW * (0.42 * (1.0 - pb) + 0.26 * pb * (1.0 - 0.58 * s2));
                            double edgeLift = halfW * 0.11 * (1.0 - 0.80 * s) * pb;

                            for (int iw = 0; iw < WN; iw++) {
                                double w = wArr[iw];
                                double ww = w * w;
                                double tanC = w * halfW;
                                double ruffle = 0.022 * Math.Sin(w * 3.14159 + p * 1.4) * s2 * pb;
                                double radC = spR - cupDepth * ww + ruffle;
                                double upC = spY + edgeLift * ww - 0.045 * halfW * ww * s2 * pb * rf;

                                double x0 = (radC * cPhi - tanC * sPhi) * flowerScale;
                                double z0 = (radC * sPhi + tanC * cPhi) * flowerScale;
                                double y0 = upC * flowerScale;

                                double x1 = x0 * cY + z0 * sY;
                                double z1 = -x0 * sY + z0 * cY;
                                double xr = x1 * cR - y0 * sR;
                                double yr = x1 * sR + y0 * cR;
                                double y2 = yr * cT - z1 * sT;
                                double z2 = yr * sT + z1 * cT;

                                int vi = isIdx * WN + iw;
                                vx[vi] = xr; vy[vi] = y2; vz[vi] = z2;
                                double persp = camDist / (camDist - z2);
                                sx[vi] = cx + xr * persp * scaleX;
                                sy[vi] = cy - y2 * persp * scaleY;
                            }
                        }

                        for (int isIdx = 0; isIdx < SN; isIdx++) {
                            double s = sArr[isIdx];
                            double baseAO = 0.12 + 0.88 * Math.Pow(s, 0.78);
                            double layerAO = 0.36 + 0.64 * Math.Pow(rf, 0.50);
                            double tipLip = Math.Pow(s, 3.5) * 0.28;
                            int isPrev = isIdx > 0 ? isIdx - 1 : 0;
                            int isNext = isIdx < SN - 1 ? isIdx + 1 : SN - 1;

                            for (int iw = 0; iw < WN; iw++) {
                                int iwPrev = iw > 0 ? iw - 1 : 0;
                                int iwNext = iw < WN - 1 ? iw + 1 : WN - 1;
                                int vi = isIdx * WN + iw;

                                int vS0 = isPrev * WN + iw;
                                int vS1 = isNext * WN + iw;
                                int vW0 = isIdx * WN + iwPrev;
                                int vW1 = isIdx * WN + iwNext;

                                double ux = vx[vS1] - vx[vS0];
                                double uy = vy[vS1] - vy[vS0];
                                double uz = vz[vS1] - vz[vS0];
                                double wx = vx[vW1] - vx[vW0];
                                double wy = vy[vW1] - vy[vW0];
                                double wz = vz[vW1] - vz[vW0];

                                double nx = uy * wz - uz * wy;
                                double ny = uz * wx - ux * wz;
                                double nz = ux * wy - uy * wx;
                                double nLen = Math.Sqrt(nx * nx + ny * ny + nz * nz) + 1e-6;
                                nx /= nLen; ny /= nLen; nz /= nLen;
                                if (nz < 0.0) { nx = -nx; ny = -ny; nz = -nz; }

                                double diff = nx * lx + ny * ly + nz * lz;
                                if (diff < 0.0) diff = 0.0;
                                double rim = Math.Pow(1.0 - nz, 1.85) * 0.42 * (0.28 + 0.72 * s);
                                double wCur = wArr[iw];
                                double lum = baseAO * layerAO * (0.20 + 0.88 * diff) + rim + tipLip * (1.0 - 0.25 * wCur * wCur) + pTint + seedGlow * 0.55;
                                vLum[vi] = lum;
                                EvalRoseColor(lum, seedGlow, out vR[vi], out vG[vi], out vB[vi]);
                            }
                        }

                        int qBase = p * quadsPerPetal;
                        for (int isIdx = 0; isIdx < SN - 1; isIdx++) {
                            for (int iw = 0; iw < WN - 1; iw++) {
                                int qIdx = qBase + isIdx * (WN - 1) + iw;
                                if (quadDet[qIdx]) continue;

                                int i00 = isIdx * WN + iw;
                                int i10 = (isIdx + 1) * WN + iw;
                                int i01 = isIdx * WN + (iw + 1);
                                int i11 = (isIdx + 1) * WN + (iw + 1);

                                if (cycleT >= 6.65) {
                                    double mx = (vx[i00] + vx[i11]) * 0.5;
                                    double normX = (mx + 1.15) / 2.30;
                                    if (normX < 0.0) normX = 0.0;
                                    if (normX > 1.0) normX = 1.0;
                                    double h1 = Hash3(p, isIdx, iw);
                                    double tTrig = 6.65 + (1.0 - normX) * 0.88 + (1.0 - rf) * 0.22 + h1 * 0.30;
                                    if (cycleT >= tTrig) {
                                        quadDet[qIdx] = true;
                                        for (int sp = 0; sp < 2; sp++) {
                                            if (partCount >= maxPart) break;
                                            double h2 = Hash3(iw + sp * 11, p, isIdx + 17);
                                            double h3 = Hash3(isIdx + 5, iw + 19, p + sp * 7);
                                            pPx[partCount] = (sx[i00] + sx[i11]) * 0.5 + (h2 - 0.5) * 1.6;
                                            pPy[partCount] = (sy[i00] + sy[i11]) * 0.5 + (h3 - 0.5) * 1.2;
                                            pPz[partCount] = (vz[i00] + vz[i11]) * 0.5;
                                            pVx[partCount] = (28.0 + h1 * 34.0 + h2 * 14.0) * pScaleX;
                                            pVy[partCount] = (-3.5 + (h3 - 0.5) * 10.0) * pScaleY;
                                            pAge[partCount] = 0.0;
                                            pMax[partCount] = 0.90 + h2 * 0.65;
                                            pSeed[partCount] = h3 * 6.28318;
                                            pR[partCount] = vR[i11];
                                            pG[partCount] = vG[i11];
                                            pB[partCount] = vB[i11];
                                            pKind[partCount] = 0;
                                            partCount++;
                                        }
                                        continue;
                                    }
                                }

                                RasterTri(i00, i10, i11, seedGlow);
                                RasterTri(i00, i11, i01, seedGlow);
                            }
                        }
                    }

                    if (cycleT >= 6.65) {
                        double coreVis = Smooth((cycleT - 6.65) / 0.50);
                        for (int il = 0; il < coreLat; il++) {
                            double vf = (il + 0.5) / (double)coreLat;
                            double th = vf * Math.PI;
                            double rad = 0.22 * Math.Sin(th) * flowerScale;
                            double yBaseC = (-0.20 + 0.16 * Math.Cos(th)) * flowerScale;
                            for (int io = 0; io < coreLon; io++) {
                                int cIdxDet = il * coreLon + io;
                                if (coreDet[cIdxDet]) continue;

                                double ph = io * (6.2831853 / coreLon);
                                double x0 = rad * Math.Cos(ph);
                                double z0 = rad * Math.Sin(ph);
                                double y0 = yBaseC;

                                double x1 = x0 * cY + z0 * sY;
                                double z1 = -x0 * sY + z0 * cY;
                                double xr = x1 * cR - y0 * sR;
                                double yr = x1 * sR + y0 * cR;
                                double y2 = yr * cT - z1 * sT;
                                double z2 = yr * sT + z1 * cT;

                                double diff = Math.Max(0.0, (Math.Cos(ph) * cY + Math.Sin(ph) * sY) * lx + 0.48 * ly + (-Math.Cos(ph) * sY + Math.Sin(ph) * cY) * lz);
                                double lum = (0.35 + 0.72 * diff) * coreVis;
                                int cr = (int)(140 + 115 * lum);
                                int cg = (int)(92 + 130 * lum);
                                int cb = (int)(12 + 65 * lum * lum);
                                if (cr > 255) cr = 255;
                                if (cg > 255) cg = 255;
                                if (cb > 255) cb = 255;

                                double persp = camDist / (camDist - z2);
                                double fx = cx + xr * persp * scaleX;
                                double fy = cy - y2 * persp * scaleY;

                                if (cycleT >= 8.00) {
                                    double h1 = Hash3(il, io, 91);
                                    double normX = (xr + 0.24) / 0.48;
                                    if (normX < 0.0) normX = 0.0;
                                    if (normX > 1.0) normX = 1.0;
                                    double tTrig = 8.00 + (1.0 - normX) * 0.40 + h1 * 0.25;
                                    if (cycleT >= tTrig) {
                                        coreDet[cIdxDet] = true;
                                        for (int sp = 0; sp < 2; sp++) {
                                            if (partCount >= maxPart) break;
                                            double h2 = Hash3(io + sp * 7, il, 53);
                                            double h3 = Hash3(il + 3, io + 13, sp + 29);
                                            pPx[partCount] = fx + (h2 - 0.5) * 1.4;
                                            pPy[partCount] = fy + (h3 - 0.5) * 1.1;
                                            pPz[partCount] = z2;
                                            pVx[partCount] = (30.0 + h1 * 32.0) * pScaleX;
                                            pVy[partCount] = (-2.5 + (h2 - 0.5) * 9.0) * pScaleY;
                                            pAge[partCount] = 0.0;
                                            pMax[partCount] = 0.85 + h3 * 0.55;
                                            pSeed[partCount] = h1 * 6.28318;
                                            pR[partCount] = (byte)cr;
                                            pG[partCount] = (byte)cg;
                                            pB[partCount] = (byte)cb;
                                            pKind[partCount] = 1;
                                            partCount++;
                                        }
                                        continue;
                                    }
                                }

                                int chI = (int)(lum * (rampLen - 1.0));
                                PlotCell((int)Math.Round(fx), (int)Math.Round(fy), z2, chI, cr, cg, cb);
                            }
                        }
                    }
                }

                for (int k = 0; k < partCount; k++) {
                    double age = pAge[k] + dt;
                    pAge[k] = age;
                    double maxA = pMax[k];
                    if (age >= maxA) continue;

                    double vxP = pVx[k] + 28.0 * pScaleX * dt;
                    pVx[k] = vxP;
                    double turb = Math.Sin(age * 6.8 + pSeed[k] + pPx[k] * 0.10) * 6.5 * pScaleY;
                    double px = pPx[k] + vxP * dt;
                    double py = pPy[k] + (pVy[k] + turb) * dt;
                    pPx[k] = px;
                    pPy[k] = py;

                    double f = age / maxA;
                    double fade = (1.0 - f) * (1.0 - f);
                    int rr, gg, bb;
                    if (pKind[k] == 0) {
                        rr = (int)(pR[k] * fade);
                        gg = (int)(pG[k] * fade * (1.0 - 0.58 * f));
                        bb = (int)(pB[k] * fade * (1.0 + 0.18 * f));
                    } else {
                        rr = (int)(pR[k] * fade * 1.05);
                        gg = (int)(pG[k] * fade * (1.0 - 0.18 * f));
                        bb = (int)(pB[k] * fade * (1.0 - 0.55 * f));
                    }
                    if (rr > 255) rr = 255;
                    if (gg > 255) gg = 255;
                    if (bb > 255) bb = 255;

                    int chI = (int)(fade * (rampLen - 2.0)) + 1;
                    int gxP = (int)Math.Round(px);
                    int gyP = (int)Math.Round(py);
                    if (gxP >= 0 && gxP < W && gyP >= 0 && gyP < H) {
                        int idx = gyP * W + gxP;
                        if (pPz[k] > zb[idx] - 0.15) {
                            zb[idx] = pPz[k];
                            cellCh[idx] = (byte)(chI < 1 ? 1 : (chI >= rampLen ? rampLen - 1 : chI));
                            cellR[idx] = (byte)rr;
                            cellG[idx] = (byte)gg;
                            cellB[idx] = (byte)bb;
                        }
                    }
                }

                sb.Clear();
                sb.Append("\u001b[?2026h");
                int lastKey = -1;
                int curR = -1, curC = -1;
                for (int r = 0; r < H; r++) {
                    int rowOff = r * W;
                    for (int c = 0; c < W; c++) {
                        int idx = rowOff + c;
                        byte ci = cellCh[idx];
                        int key = -1;
                        if (ci != 0) {
                            int r1 = cellR[idx] & 252;
                            int g1 = cellG[idx] & 252;
                            int b1 = cellB[idx] & 252;
                            key = (r1 << 16) | (g1 << 8) | b1;
                        }
                        if (ci == prevCi[idx] && key == prevKey[idx]) {
                            continue;
                        }
                        prevCi[idx] = ci;
                        prevKey[idx] = key;

                        if (r != curR || c != curC) {
                            sb.Append("\u001b[").Append(r + 1).Append(";").Append(c + 1).Append("H");
                        }
                        if (ci == 0) {
                            if (lastKey != -1) {
                                sb.Append("\u001b[0m");
                                lastKey = -1;
                            }
                            sb.Append(" ");
                        } else {
                            if (key != lastKey) {
                                int r1 = (key >> 16) & 255;
                                int g1 = (key >> 8) & 255;
                                int b1 = key & 255;
                                sb.Append("\u001b[38;2;").Append(r1).Append(";").Append(g1).Append(";").Append(b1).Append("m");
                                lastKey = key;
                            }
                            sb.Append(ramp[ci]);
                        }
                        curR = r;
                        curC = c + 1;
                    }
                }
                sb.Append("\u001b[0m\u001b[?2026l");
                if (sb.Length > 20) {
                    Console.Write(sb.ToString());
                }
                int budgetMs = (targetFps >= 60) ? 16 : 33;
                int spentMs = (int)(sw.Elapsed.TotalMilliseconds - frameStartMs);
                int sleepMs = budgetMs - spentMs;
                if (sleepMs > 0) Thread.Sleep(sleepMs);
            }
        } finally {
            Console.Write("\u001b[0m");
            Console.CursorVisible = true;
            if (hasOrigFont && fontChanged) {
                SetCurrentConsoleFontEx(h, false, ref origFont);
            }
        }
    }
}
';
Add-Type -TypeDefinition $code;
[CmdRose3D]::Run();