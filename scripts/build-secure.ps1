# 加密版打包辅助脚本（package.json 里的 tauri:release 也能直接跑，但要有 MSVC/PATH 才稳）
# 作用：只在这次进程里把 Strawberry Perl 与 MSVC 的 nmake 目录补进 PATH，再带 sqlcipher 打包。
# 用法：pwsh -File scripts/build-secure.ps1        # 加密版 release 打包
#       pwsh -File scripts/build-secure.ps1 -Dev   # 加密版 dev 运行
# 注意：脚本是 UTF-8 中文，必须用 pwsh（PowerShell 7）跑，Windows PowerShell 5.1 会按 ANSI 解析报错。
param([switch]$Dev)

$ErrorActionPreference = "Stop"
Set-Location (Split-Path -Parent $PSScriptRoot)

# 1) 让 vendored OpenSSL 找到 Perl
$perl = Get-Command perl -ErrorAction SilentlyContinue
if ($perl) {
  $perlDir = Split-Path -Parent $perl.Source
  $env:PATH = "$perlDir;$env:PATH"
}

# 2) 让 OpenSSL 的 nmake 构建找到 MSVC 工具链
#    只挑真正装了 HostX64 工具集的版本（有些 VS 里留有空的版本目录）
$vswhere = "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe"
if (Test-Path $vswhere) {
  $vsPath = & $vswhere -latest -property installationPath
  $msvc = Get-ChildItem (Join-Path $vsPath "VC\Tools\MSVC") -Directory |
    Sort-Object Name -Descending |
    Where-Object { Test-Path (Join-Path $_.FullName "bin\HostX64\x64\nmake.exe") } |
    Select-Object -First 1
  if ($msvc) {
    $bin = Join-Path $msvc.FullName "bin\HostX64\x64"
    $env:PATH = "$bin;$env:PATH"
  }
}

Write-Host "perl : $((Get-Command perl -ErrorAction SilentlyContinue).Source)" -ForegroundColor Cyan
Write-Host "nmake: $((Get-Command nmake -ErrorAction SilentlyContinue).Source)" -ForegroundColor Cyan
Write-Host "首次构建会下载并编译 SQLCipher + OpenSSL，耗时较长；之后走缓存。" -ForegroundColor Yellow

# 3) 代码签名（可选）：只有配了证书才签，没配就静默跳过，不影响打包
#    证书到位后这样跑：
#      $env:DDC_SIGN_PFX = "D:\certs\DesktopDocs.pfx"
#      $env:DDC_SIGN_PASSWORD = "pfx 密码"
#    签名工具 signtool.exe 随 Windows SDK 装，找不到会自动跳过并提示。
function Invoke-Sign([string]$path) {
  if (-not (Test-Path $path)) { return }
  $pfx = $env:DDC_SIGN_PFX
  if (-not $pfx -or -not (Test-Path $pfx)) { return }
  $signtool = (Get-Command signtool.exe -ErrorAction SilentlyContinue).Source
  if (-not $signtool) {
    $signtool = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\*\x64\signtool.exe" -ErrorAction SilentlyContinue |
      Sort-Object FullName -Descending | Select-Object -First 1 -ExpandProperty FullName
  }
  if (-not $signtool) {
    Write-Warning "找不到 signtool.exe（装 Windows SDK 或 VS 的桌面 C++ 组件），本次跳过签名：$path"
    return
  }
  Write-Host "sign : $path" -ForegroundColor Cyan
  & $signtool sign /fd SHA256 /f $pfx /p $env:DDC_SIGN_PASSWORD /tr http://timestamp.digicert.com /td SHA256 $path
  if ($LASTEXITCODE -ne 0) { throw "签名失败：$path" }
  & $signtool verify /pa $path | Out-Null
}

if ($Dev) {
  pnpm tauri dev --features sqlcipher
} else {
  pnpm tauri build --features sqlcipher

  $exe = "src-tauri\target\release\DesktopDocs.exe"
  Invoke-Sign $exe
  Get-ChildItem "src-tauri\target\release\bundle\nsis\*.exe" -ErrorAction SilentlyContinue |
    ForEach-Object { Invoke-Sign $_.FullName }
}
