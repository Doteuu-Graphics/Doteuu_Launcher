<#
.SYNOPSIS
  도트 런처 Windows 배포 파일을 만든다: 설치 파일(setup.exe)과 포터블 zip.

.DESCRIPTION
  먼저 `cargo build --release -p dl-app`으로 배포 빌드를 만든다(.cargo/config.toml 덕분에
  Visual C++ 런타임이 exe 안에 들어가 다른 PC에서 DLL 없이 실행된다).
  설치 파일은 NSIS(makensis)가 필요하다. PATH에 없으면 Tauri가 받아 둔 것
  (%LOCALAPPDATA%\tauri\NSIS)을 쓴다. NSIS가 없으면 포터블 zip만 만든다.

  결과: target\release\bundle\
    DotLauncher_<버전>_x64-setup.exe
    DotLauncher_<버전>_x64_portable.zip

.PARAMETER PortableOnly
  설치 파일은 건너뛰고 포터블 zip만 다시 만든다(릴리스 워크플로가 서명한 exe로 zip을 만들 때).
#>
param([switch]$PortableOnly)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$version = (Select-String -Path (Join-Path $root 'Cargo.toml') -Pattern '^version\s*=\s*"([^"]+)"' | Select-Object -First 1).Matches[0].Groups[1].Value
$exe = Join-Path $root 'target\release\dot-launcher.exe'
if (-not (Test-Path $exe)) { throw "배포 빌드가 없습니다: $exe (cargo build --release -p dl-app 먼저 실행)" }

$out = Join-Path $root 'target\release\bundle'
$stage = Join-Path $out 'stage'
if (Test-Path $stage) { Remove-Item $stage -Recurse -Force }
New-Item -ItemType Directory -Force $stage | Out-Null

Copy-Item $exe (Join-Path $stage 'dot-launcher.exe')
Copy-Item (Join-Path $root 'crates\dl-app\assets\dot-launcher.ico') (Join-Path $stage 'dot-launcher.ico')
# 메모장 호환: BOM 있는 UTF-8 + CRLF
function Write-Text($path, $text) {
  [System.IO.File]::WriteAllText($path, ($text -replace "`r?`n", "`r`n"), (New-Object System.Text.UTF8Encoding $true))
}
Write-Text (Join-Path $stage 'LICENSE.txt') (Get-Content (Join-Path $root 'LICENSE') -Raw -Encoding UTF8)
Write-Text (Join-Path $stage 'NOTICE.txt') (Get-Content (Join-Path $root 'NOTICE') -Raw -Encoding UTF8)

# ---- 설치 파일 ----
$makensis = (Get-Command makensis.exe -ErrorAction SilentlyContinue).Source
foreach ($candidate in @((Join-Path $env:LOCALAPPDATA 'tauri\NSIS\makensis.exe'), (Join-Path ${env:ProgramFiles(x86)} 'NSIS\makensis.exe'), (Join-Path $env:ProgramFiles 'NSIS\makensis.exe'))) {
  if (-not $makensis -and (Test-Path $candidate)) { $makensis = $candidate }
}
$setup = Join-Path $out "DotLauncher_${version}_x64-setup.exe"
if ($PortableOnly) {
  Write-Output '설치 파일은 건너뜁니다 (-PortableOnly).'
} elseif ($makensis) {
  & $makensis /V2 "/DVERSION=$version" "/DSRC=$stage" "/DOUTFILE=$setup" (Join-Path $root 'packaging\windows\installer.nsi')
  if ($LASTEXITCODE -ne 0) { throw "makensis 실패 ($LASTEXITCODE)" }
  Write-Output "설치 파일: $setup ($([math]::Round((Get-Item $setup).Length / 1MB, 2)) MB)"
} else {
  Write-Warning 'NSIS(makensis)를 찾지 못해 설치 파일은 건너뜁니다.'
}

# ---- 포터블 zip ----
$name = "DotLauncher_${version}_x64_portable"
$p = Join-Path $out $name
if (Test-Path $p) { Remove-Item $p -Recurse -Force }
New-Item -ItemType Directory -Force $p | Out-Null
Copy-Item (Join-Path $stage 'dot-launcher.exe') (Join-Path $p 'DotLauncher.exe')
Copy-Item (Join-Path $stage 'LICENSE.txt'), (Join-Path $stage 'NOTICE.txt') $p
# 이 파일이 exe 옆에 있으면 포터블 모드 (데이터를 exe 옆 data\ 에 저장)
[System.IO.File]::WriteAllBytes((Join-Path $p 'portable'), [byte[]]@())
Write-Text (Join-Path $p 'README.txt') @"
도트 런처 $version (포터블)
==========================

설치 없이 바로 실행하는 버전입니다.

실행
  DotLauncher.exe 를 실행하세요. 처음 화면에서 서버 관리자에게 받은
  서버 목록 주소(distribution.json)를 넣으면 서버가 보입니다.

데이터 위치
  게임 파일·설정은 이 폴더 안의 data\ 에 저장됩니다.
  ('portable' 파일을 지우면 설치형처럼 %APPDATA%\Doteuu\Dot Launcher 를 씁니다.)
  Microsoft 로그인 정보는 이 PC의 Windows 자격 증명 관리자에 저장되므로,
  다른 PC로 옮기면 다시 로그인하세요.

필요 조건
  Windows 10/11 64비트. 추가로 설치할 런타임은 없습니다.

참고
  - Minecraft 게임 파일은 Mojang/Microsoft 공식 서버에서 직접 받습니다.
  - NOT AN OFFICIAL MINECRAFT PRODUCT. NOT APPROVED BY OR ASSOCIATED WITH MOJANG OR MICROSOFT.
  - 라이선스: GPL-3.0-only (LICENSE.txt, NOTICE.txt)
"@
$zip = Join-Path $out "$name.zip"
if (Test-Path $zip) { Remove-Item $zip -Force }
Compress-Archive -Path (Join-Path $p '*') -DestinationPath $zip -CompressionLevel Optimal
Write-Output "포터블 zip: $zip ($([math]::Round((Get-Item $zip).Length / 1MB, 2)) MB)"
