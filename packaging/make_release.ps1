param(
    [switch]$SkipBuild
)
$ErrorActionPreference = 'Stop'

$root = Split-Path -Parent $PSScriptRoot
Push-Location $root
try {
    if (-not $SkipBuild) {
        Write-Host '==> cargo build --release'
        cargo build --release
        if ($LASTEXITCODE -ne 0) { throw 'cargo build --release failed' }
    }

    $cargoToml = Get-Content -Raw (Join-Path $root 'Cargo.toml')
    if ($cargoToml -match '(?m)^version\s*=\s*"([^"]+)"') { $version = $Matches[1] } else { $version = '0.0.0' }

    $releaseDir = Join-Path $root 'Release'
    $srcExe = Join-Path $root 'target\release\mtool-translator.exe'
    if (-not (Test-Path -LiteralPath $srcExe)) { throw "未找到 $srcExe，请先执行 cargo build --release" }
    New-Item -ItemType Directory -Force -Path $releaseDir | Out-Null

    # 1) 单 exe 同步到 Release 根目录
    $directExe = Join-Path $releaseDir 'mtool-translator.exe'
    Copy-Item -LiteralPath $srcExe -Destination $directExe -Force

    # 2) 绿色包目录
    $pkgName = "MTool-Translator-v$version-win64"
    $dist = Join-Path $releaseDir $pkgName
    if (Test-Path -LiteralPath $dist) { Remove-Item -LiteralPath $dist -Recurse -Force }
    New-Item -ItemType Directory -Force -Path $dist | Out-Null
    Copy-Item -LiteralPath $srcExe -Destination (Join-Path $dist 'mtool-translator.exe') -Force

    # 插件模板（原生命令插件协议）
    $tplDir = Join-Path $dist 'plugins\example_engine'
    New-Item -ItemType Directory -Force -Path $tplDir | Out-Null
    @'
{
  "id": "example_engine",
  "name": "示例插件引擎",
  "version": "1.0.0",
  "description": "外部命令插件示例：读取 stdin 一行 JSON，向 stdout 输出 {\"translation\":\"...\"}",
  "kind": "engine",
  "command": "python",
  "args": ["example_engine.py"],
  "timeout_secs": 60
}
'@ | Set-Content -LiteralPath (Join-Path $tplDir 'plugin.json') -Encoding UTF8
    @'
import json
import sys

def main():
    line = sys.stdin.readline()
    req = json.loads(line)
    text = req.get("text", "")
    # TODO: 在这里调用你自己的翻译逻辑
    print(json.dumps({"translation": "[译]" + text}, ensure_ascii=False))

if __name__ == "__main__":
    main()
'@ | Set-Content -LiteralPath (Join-Path $tplDir 'example_engine.py') -Encoding UTF8

    # 文档
    $docsDir = Join-Path $dist 'docs'
    New-Item -ItemType Directory -Force -Path $docsDir | Out-Null
    if (Test-Path -LiteralPath (Join-Path $root 'docs\RUST_REWRITE.md')) {
        Copy-Item -LiteralPath (Join-Path $root 'docs\RUST_REWRITE.md') -Destination $docsDir -Force
    }

    @"
MTool Translator v$version (Rust + GPUI 重构版, Windows x64)
==========================================================
1. 直接双击 mtool-translator.exe 运行（绿色免安装）。
2. 可选安装：右键 install.ps1 -> 使用 PowerShell 运行，会在
   %LOCALAPPDATA%\Programs\MTool-Translator 安装并创建桌面/开始菜单快捷方式，
   同时在当前用户注册表登记卸载项（可从「设置 -> 应用」卸载）。
3. 配置保存在 %APPDATA%\MTool-Translator\config.json（API Key 经 Windows DPAPI 加密）。
4. 自定义插件：在 exe 同级 plugins\<目录>\plugin.json 声明外部命令插件，
   引擎插件 protocol：stdin {"action":"translate","text":"...","source_lang":"ja","target_lang":"zh-CN"}
   stdout {"translation":"..."}。详见 docs\RUST_REWRITE.md。
"@ | Set-Content -LiteralPath (Join-Path $dist 'README.txt') -Encoding UTF8

    @'
$ErrorActionPreference = 'Stop'
$src = Split-Path -Parent $MyInvocation.MyCommand.Path
$target = Join-Path $env:LOCALAPPDATA 'Programs\MTool-Translator'
New-Item -ItemType Directory -Force -Path $target | Out-Null
Copy-Item -Path (Join-Path $src '*') -Destination $target -Recurse -Force
$exe = Join-Path $target 'mtool-translator.exe'
$shell = New-Object -ComObject WScript.Shell
foreach ($dir in @([Environment]::GetFolderPath('Desktop'), (Join-Path $env:APPDATA 'Microsoft\Windows\Start Menu\Programs'))) {
    $lnk = $shell.CreateShortcut((Join-Path $dir 'MTool Translator.lnk'))
    $lnk.TargetPath = $exe
    $lnk.WorkingDirectory = $target
    $lnk.Description = 'MTool Translator (Rust + GPUI)'
    $lnk.Save()
}
$uninstall = Join-Path $target 'uninstall.ps1'
@"
`$ErrorActionPreference = 'SilentlyContinue'
`$target = '$target'
Remove-Item -LiteralPath (Join-Path ([Environment]::GetFolderPath('Desktop')) 'MTool Translator.lnk') -Force
Remove-Item -LiteralPath (Join-Path `$env:APPDATA 'Microsoft\Windows\Start Menu\Programs\MTool Translator.lnk') -Force
Remove-Item -LiteralPath 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\MTool-Translator' -Recurse -Force
Remove-Item -LiteralPath `$target -Recurse -Force
"@ | Set-Content -LiteralPath $uninstall -Encoding UTF8
$reg = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\MTool-Translator'
New-Item -Path $reg -Force | Out-Null
Set-ItemProperty -Path $reg -Name DisplayName -Value 'MTool Translator'
Set-ItemProperty -Path $reg -Name DisplayVersion -Value '__VERSION__'
Set-ItemProperty -Path $reg -Name InstallLocation -Value $target
Set-ItemProperty -Path $reg -Name DisplayIcon -Value $exe
Set-ItemProperty -Path $reg -Name UninstallString -Value "powershell -ExecutionPolicy Bypass -File `"$uninstall`""
Set-ItemProperty -Path $reg -Name NoModify -Value 1 -Type DWord
Set-ItemProperty -Path $reg -Name NoRepair -Value 1 -Type DWord
Write-Host "Installed to $target and created shortcuts."
'@.Replace('__VERSION__', $version) | Set-Content -LiteralPath (Join-Path $dist 'install.ps1') -Encoding UTF8

    # 3) 压缩 zip
    $zip = Join-Path $releaseDir "$pkgName.zip"
    if (Test-Path -LiteralPath $zip) { Remove-Item -LiteralPath $zip -Force }
    Compress-Archive -Path (Join-Path $dist '*') -DestinationPath $zip -Force

    Write-Host ''
    Write-Host "Release exe : $directExe ($((Get-Item -LiteralPath $directExe).Length) bytes)"
    Write-Host "Package dir : $dist"
    Write-Host "Package zip : $zip ($((Get-Item -LiteralPath $zip).Length) bytes)"
}
finally {
    Pop-Location
}