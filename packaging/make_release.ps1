param(
    [switch]$SkipBuild
)
$ErrorActionPreference = 'Stop'

$root = Split-Path -Parent $PSScriptRoot
Push-Location $root
try {
    if (-not $SkipBuild) {
        Write-Host '==> cargo build --release --workspace'
        cargo build --release --workspace
        if ($LASTEXITCODE -ne 0) { throw 'cargo build --release --workspace failed' }
    }

    $cargoToml = Get-Content -Raw (Join-Path $root 'Cargo.toml')
    if ($cargoToml -match '(?m)^version\s*=\s*"([^"]+)"') { $version = $Matches[1] } else { $version = '0.0.0' }

    $releaseDir = Join-Path $root 'Release'
    $srcExe = Join-Path $root 'target\release\mtool-translator.exe'
    if (-not (Test-Path -LiteralPath $srcExe)) { throw "未找到 $srcExe，请先执行 cargo build --release --workspace" }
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

    # Rust 原生插件（示例引擎 / 文本提取 / 内嵌汉化 / 万能本地化）+ XUnity 模板
    $pluginSrc = Join-Path $root 'plugins'
    $pluginsDist = Join-Path $dist 'plugins'
    New-Item -ItemType Directory -Force -Path $pluginsDist | Out-Null
    $pluginMap = @(
        @{ Dir = 'example_engine'; Exe = 'mtool-plugin-example.exe' },
        @{ Dir = 'text_extractor'; Exe = 'mtool-plugin-extract.exe' },
        @{ Dir = 'game_embedder'; Exe = 'mtool-plugin-embed.exe' },
        @{ Dir = 'universal_localizer'; Exe = 'mtool-plugin-localizer.exe' }
    )
    foreach ($item in $pluginMap) {
        $dstDir = Join-Path $pluginsDist $item.Dir
        New-Item -ItemType Directory -Force -Path $dstDir | Out-Null
        $built = Join-Path $root ('target\release\' + $item.Exe)
        if (-not (Test-Path -LiteralPath $built)) { throw "未找到 $built，请先执行 cargo build --release --workspace" }
        Copy-Item -LiteralPath $built -Destination (Join-Path $dstDir $item.Exe) -Force
        $manifest = Join-Path $pluginSrc (Join-Path $item.Dir 'plugin.json')
        if (-not (Test-Path -LiteralPath $manifest)) { throw "未找到插件清单 $manifest" }
        Copy-Item -LiteralPath $manifest -Destination (Join-Path $dstDir 'plugin.json') -Force
    }
    $tplSrc = Join-Path $pluginSrc 'xunity_template'
    if (Test-Path -LiteralPath $tplSrc) {
        Copy-Item -LiteralPath $tplSrc -Destination (Join-Path $pluginsDist 'xunity_template') -Recurse -Force
    }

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
4. 原生插件：plugins\ 下已内置 4 个 Rust 插件（示例引擎、文本提取、内嵌汉化/XUnity、万能本地化与 XP3），
   主界面「工具箱」页可直接调用；如需自写命令插件，在 plugins\<目录>\plugin.json 声明即可。
   引擎插件协议：stdin {"action":"translate","text":"...","source_lang":"ja","target_lang":"zh-CN"}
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
