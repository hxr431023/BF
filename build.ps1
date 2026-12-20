# 构建并打包整条流水线：
#   BFText.exe   图形/命令行前端
#   BF-IR.dll    BF  -> IR      （bfc_version / bfc_compile / bfc_free）
#   IRMC.dll     IR  -> OBJ     （一条 IR 一个 .bfo）
#   MCRT.dll     OBJ -> BFX     （打包 + 运行）
# 用法： powershell -ExecutionPolicy Bypass -File build.ps1

$ErrorActionPreference = 'Stop'
Set-Location -LiteralPath $PSScriptRoot

Write-Output '[1/5] cargo build --release --workspace'
cargo build --release --workspace
if ($LASTEXITCODE -ne 0) { throw 'cargo build 失败' }

Write-Output '[2/5] 收集产物到 dist\'
$dist = Join-Path $PSScriptRoot 'dist'
New-Item -ItemType Directory -Force -Path $dist | Out-Null

Copy-Item -LiteralPath 'target\release\bftext.exe' -Destination (Join-Path $dist 'BFText.exe') -Force
Copy-Item -LiteralPath 'target\release\bf_ir.dll'  -Destination (Join-Path $dist 'BF-IR.dll')   -Force
Copy-Item -LiteralPath 'target\release\irmc.dll'   -Destination (Join-Path $dist 'IRMC.dll')    -Force
Copy-Item -LiteralPath 'target\release\mcrt.dll'   -Destination (Join-Path $dist 'MCRT.dll')    -Force
Copy-Item -LiteralPath 'include\BF-IR.h'           -Destination (Join-Path $dist 'BF-IR.h')     -Force

# 语言文件：lang\*.lerf -> dist\lang\
$langDist = Join-Path $dist 'lang'
New-Item -ItemType Directory -Force -Path $langDist | Out-Null
Copy-Item -Path 'lang\*.lerf' -Destination $langDist -Force

# lerf.dll：优先 %HDLL%\tools\lerf.dll，其次开发目录里的副本
$lerfCandidates = @()
if ($env:HDLL) { $lerfCandidates += (Join-Path $env:HDLL 'tools\lerf.dll') }
$lerfCandidates += 'C:\wpjc\md\dist\HDLL\tools\lerf.dll'
$lerfSrc = $lerfCandidates | Where-Object { Test-Path -LiteralPath $_ } | Select-Object -First 1
if ($lerfSrc) {
    Copy-Item -LiteralPath $lerfSrc -Destination (Join-Path $dist 'lerf.dll') -Force
    Write-Output "    lerf.dll <- $lerfSrc"
} else {
    Write-Output '    未找到 lerf.dll，程序将回退到内置英文文案'
}

# 清掉历史名字的产物
Remove-Item -LiteralPath (Join-Path $dist 'bfc.exe'),(Join-Path $dist 'BF.exe') -Force -ErrorAction SilentlyContinue

Write-Output '[3/5] 生成 .def 与 .h'
$defs = [ordered]@{
    'BF-IR' = @('bfc_version','bfc_compile','bfc_free')
    'IRMC'  = @('irmc_version','irmc_emit','irmc_obj_count','irmc_free')
    'MCRT'  = @('mcrt_version','mcrt_pack','mcrt_run_file','mcrt_run_dir','mcrt_free')
}
foreach ($name in $defs.Keys) {
    $body = "LIBRARY $name`r`nEXPORTS`r`n"
    foreach ($fn in $defs[$name]) { $body += "    $fn`r`n" }
    Set-Content -LiteralPath (Join-Path $dist "$name.def") -Value $body -Encoding ascii -NoNewline
}

$h_irmc = @'
#pragma once
/* IRMC.dll — IR text -> object files (.bfo, one per instruction).
   All strings are UTF-8. Free error strings with irmc_free(). */
#ifdef __cplusplus
extern "C" {
#endif
__declspec(dllimport) const char* __cdecl irmc_version(void);
__declspec(dllimport) int  __cdecl irmc_emit(const char* ir, const char* out_dir, char** out_err);
__declspec(dllimport) int  __cdecl irmc_obj_count(const char* dir);
__declspec(dllimport) void __cdecl irmc_free(char* p);
#ifdef __cplusplus
}
#endif
'@
Set-Content -LiteralPath (Join-Path $dist 'IRMC.h') -Value $h_irmc -Encoding ascii

$h_mcrt = @'
#pragma once
/* MCRT.dll — object files -> .bfx image (link) and run.
   All strings are UTF-8. Free error strings with mcrt_free(). */
#ifdef __cplusplus
extern "C" {
#endif
__declspec(dllimport) const char* __cdecl mcrt_version(void);
__declspec(dllimport) int  __cdecl mcrt_pack(const char* obj_dir, const char* out_file, char** out_err);
__declspec(dllimport) int  __cdecl mcrt_run_file(const char* image_file, char** out_err);
__declspec(dllimport) int  __cdecl mcrt_run_dir(const char* obj_dir, char** out_err);
__declspec(dllimport) void __cdecl mcrt_free(char* p);
#ifdef __cplusplus
}
#endif
'@
Set-Content -LiteralPath (Join-Path $dist 'MCRT.h') -Value $h_mcrt -Encoding ascii

Write-Output '[4/5] 生成 .lib（需要 MSVC lib.exe）'
$libExe = $null
$vswhere = "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe"
if (Test-Path $vswhere) {
    $libExe = & $vswhere -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -find "VC\Tools\MSVC\*\bin\Hostx64\x64\lib.exe" | Select-Object -First 1
}
if (-not $libExe) {
    $onPath = Get-Command lib.exe -ErrorAction SilentlyContinue
    if ($onPath) { $libExe = $onPath.Source }
}
if ($libExe) {
    Write-Output "    使用 $libExe"
    Push-Location $dist
    try {
        foreach ($name in $defs.Keys) {
            & $libExe /nologo "/def:$name.def" /machine:x64 "/out:$name.lib" | Out-Null
            if (Test-Path "$name.lib") {
                Write-Output "    $name.lib 已生成"
                Remove-Item -LiteralPath "$name.exp" -Force -ErrorAction SilentlyContinue
            } else {
                Write-Output "    $name.lib 生成失败，跳过"
            }
        }
    } finally {
        Pop-Location
    }
} else {
    Write-Output '    未找到 lib.exe，跳过 .lib'
    Write-Output '    （仍可用 LoadLibrary / DllImport / ctypes 直接调用三个 DLL）'
}

Write-Output '[5/5] 目录结构'
$dirs = 'IR','OBJ','MC'
foreach ($d in $dirs) { New-Item -ItemType Directory -Force -Path (Join-Path $dist $d) | Out-Null }

Write-Output ''
Write-Output '=== dist ==='
Get-ChildItem $dist | Select-Object Name, Length | Format-Table -AutoSize
