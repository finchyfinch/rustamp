# Capture each RustAmp window by its own handle.
#
# Screenshotting the whole desktop is unreliable when another application is in
# front; PrintWindow renders a window's own content regardless of what covers
# it. All three player windows belong to one process, so this enumerates every
# top-level window rather than using MainWindowHandle.
#
#   powershell -File capture-windows.ps1 -OutDir target\shots -Match RustAmp

param(
    [string]$OutDir = "target\shots",
    [string]$Match = "RustAmp"
)

Add-Type -AssemblyName System.Drawing

Add-Type @"
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Text;

public class WinCap {
    public delegate bool EnumProc(IntPtr hwnd, IntPtr param);

    [DllImport("user32.dll")]
    public static extern bool EnumWindows(EnumProc cb, IntPtr param);
    [DllImport("user32.dll")]
    public static extern bool IsWindowVisible(IntPtr hwnd);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    public static extern int GetWindowTextW(IntPtr hwnd, StringBuilder text, int count);
    [DllImport("user32.dll")]
    public static extern bool PrintWindow(IntPtr hwnd, IntPtr hdc, uint flags);
    [DllImport("user32.dll")]
    public static extern bool GetWindowRect(IntPtr hwnd, out RECT rect);

    [StructLayout(LayoutKind.Sequential)]
    public struct RECT { public int Left, Top, Right, Bottom; }

    public static List<IntPtr> Handles = new List<IntPtr>();
    public static List<string> Titles = new List<string>();
    public static string Filter = "";

    public static void Collect(string filter) {
        Filter = filter;
        Handles.Clear();
        Titles.Clear();
        EnumWindows(new EnumProc(Callback), IntPtr.Zero);
    }

    static bool Callback(IntPtr hwnd, IntPtr param) {
        if (!IsWindowVisible(hwnd)) return true;
        StringBuilder sb = new StringBuilder(512);
        GetWindowTextW(hwnd, sb, sb.Capacity);
        string title = sb.ToString();
        if (title.Length > 0 && title.IndexOf(Filter, StringComparison.OrdinalIgnoreCase) >= 0) {
            Handles.Add(hwnd);
            Titles.Add(title);
        }
        return true;
    }
}
"@

New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
[WinCap]::Collect($Match)

if ([WinCap]::Handles.Count -eq 0) {
    Write-Output "no window matching '$Match' found"
    exit 1
}

for ($i = 0; $i -lt [WinCap]::Handles.Count; $i++) {
    $hwnd = [WinCap]::Handles[$i]
    $title = [WinCap]::Titles[$i]
    $r = New-Object WinCap+RECT
    [void][WinCap]::GetWindowRect($hwnd, [ref]$r)
    $w = $r.Right - $r.Left
    $h = $r.Bottom - $r.Top
    if ($w -le 0 -or $h -le 0) { continue }

    $bmp = New-Object System.Drawing.Bitmap($w, $h)
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $hdc = $g.GetHdc()
    # Flag 2 = PW_RENDERFULLCONTENT, needed for composited windows.
    [void][WinCap]::PrintWindow($hwnd, $hdc, 2)
    $g.ReleaseHdc($hdc)

    $safe = ($title -replace '[^A-Za-z0-9]', '_')
    $path = Join-Path $OutDir "win_${i}_$safe.png"
    $bmp.Save($path, [System.Drawing.Imaging.ImageFormat]::Png)
    $g.Dispose(); $bmp.Dispose()
    Write-Output "$path  ($title) ${w}x${h}"
}
