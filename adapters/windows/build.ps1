# Run from "x64 Native Tools Command Prompt for VS 2022" (PowerShell inside it).
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path (Join-Path $PSScriptRoot '../..')).ProviderPath
if (-not (Get-Command cl.exe -ErrorAction SilentlyContinue)) { throw 'Open an x64 Native Tools Command Prompt for Visual Studio first.' }
$target = 'x86_64-pc-windows-msvc'
& rustup target add $target
if ($LASTEXITCODE -ne 0) { throw 'rustup target add failed' }
& cargo build --release --manifest-path (Join-Path $root 'core/Cargo.toml') --target $target
if ($LASTEXITCODE -ne 0) { throw 'cargo build failed' }
$rustOut = Join-Path $root "core/target/$target/release"
$out = Join-Path $root 'build/windows-x64'
New-Item -ItemType Directory -Force $out | Out-Null
& cl.exe /nologo /std:c++17 /EHsc /utf-8 /LD /Fo:"$(Join-Path $out 'tsf.obj')" /I"$(Join-Path $root 'include')" `
    "$(Join-Path $PSScriptRoot 'tsf.cpp')" /link /DEF:"$(Join-Path $PSScriptRoot 'tsf.def')" `
    /IMPLIB:"$(Join-Path $out 'kakiume_tsf.lib')" /OUT:"$(Join-Path $out 'kakiume_tsf.dll')" `
    "$(Join-Path $rustOut 'kakiume_core.dll.lib')" uuid.lib ole32.lib oleaut32.lib advapi32.lib user32.lib
if ($LASTEXITCODE -ne 0) { throw 'cl.exe failed' }
Copy-Item (Join-Path $rustOut 'kakiume_core.dll') $out -Force
Copy-Item (Join-Path $rustOut 'kakiume-dict.exe') $out -Force
& cl.exe /nologo /std:c++17 /EHsc /utf-8 /I"$(Join-Path $root 'include')" `
    /Fo:"$(Join-Path $out 'ffi_smoke.obj')" /Fe:"$(Join-Path $out 'ffi_smoke.exe')" `
    "$(Join-Path $root 'tests/ffi_smoke.cpp')" /link "$(Join-Path $rustOut 'kakiume_core.dll.lib')"
if ($LASTEXITCODE -ne 0) { throw 'C++ smoke test build failed' }
& (Join-Path $out 'ffi_smoke.exe')
if ($LASTEXITCODE -ne 0) { throw 'Windows C++ smoke test failed' }
Write-Host "Built: $out\kakiume_tsf.dll"
Write-Host 'Register from an elevated Windows PowerShell: adapters/windows/register.ps1'
