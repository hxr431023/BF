param(
    [string]$Lang = 'en',
    [string]$Prefix = 'shot'
)

$root = 'C:\wpjc\my bf'
$dist = Join-Path $root 'dist'
$Exe = Join-Path $dist 'BFText.exe'

Add-Type -AssemblyName System.Drawing
Add-Type -Namespace U -Name W -MemberDefinition @'
[DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int cmd);
[DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetWindowTextW(IntPtr h, System.Text.StringBuilder s, int n);
[DllImport("user32.dll")] public static extern bool EnumWindows(EnumProc cb, IntPtr p);
public delegate bool EnumProc(IntPtr h, IntPtr p);
[DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern IntPtr FindWindowW(string cls, string title);
[DllImport("user32.dll")] public static extern IntPtr GetDlgItem(IntPtr h, int id);
[DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern IntPtr SendMessageW(IntPtr h, uint msg, IntPtr w, System.Text.StringBuilder l);
[DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern IntPtr SendMessageW(IntPtr h, uint msg, IntPtr w, string l);
[DllImport("user32.dll")] public static extern IntPtr SendMessageW(IntPtr h, uint msg, IntPtr w, IntPtr l);
[DllImport("user32.dll")] public static extern bool PostMessageW(IntPtr h, uint msg, IntPtr w, IntPtr l);
[DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
[DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr h, IntPtr after, int x, int y, int cx, int cy, uint flags);
[DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
[DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
public struct RECT { public int Left, Top, Right, Bottom; }
'@
[void][U.W]::SetProcessDPIAware()

function Shot([IntPtr]$h, [string]$path) {
    $r = New-Object U.W+RECT
    [void][U.W]::GetWindowRect($h, [ref]$r)
    $w = $r.Right - $r.Left; $ht = $r.Bottom - $r.Top
    $bmp = New-Object System.Drawing.Bitmap($w, $ht)
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.CopyFromScreen($r.Left, $r.Top, 0, 0, (New-Object System.Drawing.Size($w, $ht)))
    $bmp.Save($path, [System.Drawing.Imaging.ImageFormat]::Png)
    $g.Dispose(); $bmp.Dispose()
    Write-Output "  shot -> $path"
}

function Get-Status([IntPtr]$h) {
    $sb = New-Object System.Text.StringBuilder 4096
    [void][U.W]::SendMessageW(([U.W]::GetDlgItem($h, 1003)), 0x000D, [IntPtr]4096, $sb)
    return $sb.ToString()
}

$env:BFIR_LANG = $Lang
$proc = Start-Process -FilePath $Exe -PassThru
for ($i = 0; $i -lt 60; $i++) {
    Start-Sleep -Milliseconds 100
    $proc.Refresh()
    if ($proc.MainWindowHandle -ne [IntPtr]::Zero) { break }
}
$h = $proc.MainWindowHandle
if ($h -eq [IntPtr]::Zero) { throw '窗口没起来' }
[void][U.W]::SetWindowPos($h, [IntPtr]::Zero, 40, 20, 880, 720, 0x0040)
[void][U.W]::SetForegroundWindow($h)
Start-Sleep -Milliseconds 300

# 源码（19_hello：一格一格加出来打印，不依赖 [<] 这类「移动直到 0」的写法）
$code = [System.IO.File]::ReadAllText((Join-Path $root 'tests\samples\19_hello.bf')).Trim()
[void][U.W]::SendMessageW(([U.W]::GetDlgItem($h, 1001)), 0x000C, [IntPtr]::Zero, $code)
Start-Sleep -Milliseconds 200

# 1) Compile
[void][U.W]::PostMessageW($h, 0x0111, [IntPtr]2001, [IntPtr]::Zero)
Start-Sleep -Milliseconds 400
Write-Output ("Compile  : " + (Get-Status $h))
Shot $h (Join-Path $root "$Prefix-1-compile.png")

# 2) Assemble
[void][U.W]::PostMessageW($h, 0x0111, [IntPtr]2005, [IntPtr]::Zero)
Start-Sleep -Milliseconds 600
Write-Output ("Assemble : " + (Get-Status $h))
Shot $h (Join-Path $root "$Prefix-2-assemble.png")

# 3) Pack & Run
[void][U.W]::PostMessageW($h, 0x0111, [IntPtr]2006, [IntPtr]::Zero)
Start-Sleep -Milliseconds 1200
Write-Output ("Pack&Run : " + (Get-Status $h))
# 控制台窗口：按标题找，标题里带 BF-IR 但不带 Brainfuck 的那个
$con = [IntPtr]::Zero
$cb = [U.W+EnumProc]{
    param($wh, $lp)
    $sb = New-Object System.Text.StringBuilder 512
    [void][U.W]::GetWindowTextW($wh, $sb, 512)
    $t = $sb.ToString()
    if ($t -like '*BF-IR*' -and $t -notlike '*Brainfuck*') {
        $script:con = $wh
    }
    return $true
}
[void][U.W]::EnumWindows($cb, [IntPtr]::Zero)
if ($con -ne [IntPtr]::Zero) {
    [void][U.W]::SetWindowPos($con, [IntPtr]::Zero, 60, 60, 700, 260, 0x0040)
    [void][U.W]::SetForegroundWindow($con)
    Start-Sleep -Milliseconds 400
    Shot $con (Join-Path $root "$Prefix-4-console.png")
    # 只藏起来，不关：关掉控制台窗口会连带结束整个 GUI 进程
    [void][U.W]::ShowWindow($con, 0)
} else {
    Write-Output '  控制台窗口没找到'
}
Start-Sleep -Milliseconds 400
[void][U.W]::SetForegroundWindow($h)
Start-Sleep -Milliseconds 300
Shot $h (Join-Path $root "$Prefix-3-packrun.png")

# 4) Help
[void][U.W]::PostMessageW($h, 0x0111, [IntPtr]2003, [IntPtr]::Zero)
$capEN = [IntPtr]::Zero
for ($i = 0; $i -lt 10; $i++) {
    Start-Sleep -Milliseconds 300
    foreach ($t in @('Help — BF-IR', '帮助 —— BF-IR', 'Help - BF-IR')) {
        $dlg = [U.W]::FindWindowW('#32770', $t)
        if ($dlg -ne [IntPtr]::Zero) { $capEN = $dlg; break }
    }
    if ($capEN -ne [IntPtr]::Zero) { break }
}
if ($capEN -ne [IntPtr]::Zero) {
    Shot $capEN (Join-Path $root "$Prefix-5-help.png")
    [void][U.W]::PostMessageW($capEN, 0x0111, [IntPtr]1, [IntPtr]::Zero)  # IDOK
} else {
    Write-Output '  help 对话框没找到'
}
Start-Sleep -Milliseconds 400

# 5) Clear 对话框（只截图，点“否”，不真删）
[void][U.W]::PostMessageW($h, 0x0111, [IntPtr]2002, [IntPtr]::Zero)
$clear = [IntPtr]::Zero
for ($i = 0; $i -lt 10; $i++) {
    Start-Sleep -Milliseconds 300
    foreach ($t in @('Clear IR / OBJ / MC', '清空 IR / OBJ / MC')) {
        $clear = [U.W]::FindWindowW('#32770', $t)
        if ($clear -ne [IntPtr]::Zero) { break }
    }
    if ($clear -ne [IntPtr]::Zero) { break }
}
if ($clear -ne [IntPtr]::Zero) {
    Shot $clear (Join-Path $root "$Prefix-6-clear.png")
    [void][U.W]::PostMessageW($clear, 0x0111, [IntPtr]7, [IntPtr]::Zero)   # IDNO
} else {
    Write-Output '  clear 对话框没找到'
}

Write-Output ''
Write-Output '--- dist\OBJ ---'
Get-ChildItem (Join-Path $dist 'OBJ') -Directory -ErrorAction SilentlyContinue |
    Select-Object Name, @{n = 'bfo'; e = { (Get-ChildItem $_.FullName -Filter *.bfo).Count } } |
    Format-Table -AutoSize
Write-Output '--- dist\MC ---'
Get-ChildItem (Join-Path $dist 'MC') -ErrorAction SilentlyContinue | Select-Object Name, Length | Format-Table -AutoSize
Write-Output '--- dist\IR ---'
Get-ChildItem (Join-Path $dist 'IR') -ErrorAction SilentlyContinue | Select-Object -Last 3 Name, Length | Format-Table -AutoSize

[void][U.W]::PostMessageW($h, 0x0010, [IntPtr]::Zero, [IntPtr]::Zero)
Start-Sleep -Milliseconds 300
if (-not $proc.HasExited) { $proc.Kill() }
