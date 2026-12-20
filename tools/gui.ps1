# 抓图 + 点按钮的小工具（不改源码，只做 GUI 自动化验证）
param(
    [string]$Exe = 'C:\wpjc\my bf\dist\BFText.exe',
    [string]$Lang = 'en',
    [string]$Shot = 'C:\wpjc\my bf\shot.png'
)

Add-Type -AssemblyName System.Drawing
Add-Type -Namespace U -Name W -MemberDefinition @'
[DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern IntPtr FindWindowW(string cls, string title);
[DllImport("user32.dll")] public static extern IntPtr GetDlgItem(IntPtr h, int id);
[DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern IntPtr SendMessageW(IntPtr h, uint msg, IntPtr w, string l);
[DllImport("user32.dll")] public static extern IntPtr SendMessageW(IntPtr h, uint msg, IntPtr w, IntPtr l);
[DllImport("user32.dll")] public static extern bool PostMessageW(IntPtr h, uint msg, IntPtr w, IntPtr l);
[DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
[DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr h, IntPtr after, int x, int y, int cx, int cy, uint flags);
[DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
[DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
[DllImport("user32.dll")] public static extern void mouse_event(uint f, int x, int y, uint d, IntPtr e);
[DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
public struct RECT { public int Left, Top, Right, Bottom; }
'@

function Shot-Window([IntPtr]$h, [string]$path) {
    $r = New-Object U.W+RECT
    [void][U.W]::GetWindowRect($h, [ref]$r)
    $w = $r.Right - $r.Left; $ht = $r.Bottom - $r.Top
    $bmp = New-Object System.Drawing.Bitmap($w, $ht)
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.CopyFromScreen($r.Left, $r.Top, 0, 0, (New-Object System.Drawing.Size($w, $ht)))
    $bmp.Save($path, [System.Drawing.Imaging.ImageFormat]::Png)
    $g.Dispose(); $bmp.Dispose()
}

$env:BFIR_LANG = $Lang
$p = Start-Process -FilePath $Exe -PassThru
for ($i = 0; $i -lt 40; $i++) {
    Start-Sleep -Milliseconds 150
    if ($p.MainWindowHandle -ne [IntPtr]::Zero) { break }
    $p.Refresh()
}
$h = $p.MainWindowHandle
[void][U.W]::SetWindowPos($h, [IntPtr]::Zero, 40, 20, 880, 720, 0x0040)
[void][U.W]::SetForegroundWindow($h)
Start-Sleep -Milliseconds 400
Write-Output "hwnd=$h title=$($p.MainWindowTitle)"
# 把句柄留给下一个脚本
Set-Content -LiteralPath 'C:\wpjc\my bf\.gui_pid.txt' -Value $p.Id -Encoding ascii
