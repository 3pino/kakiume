# Run from "x64 Native Tools Command Prompt for VS 2022" (PowerShell inside it).
# -Arch x86: run from "x86 Native Tools Command Prompt" (or vcvarsall x64_x86) to build the
# 32-bit DLLs that 32-bit applications (e.g. Office) load. Output: build/windows-x86.
param([switch]$NoZenz, [switch]$NoTool, [ValidateSet('cpu', 'cuda', 'vulkan')][string]$Backend = 'cpu', [ValidateSet('x64', 'x86')][string]$Arch = 'x64')
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path (Join-Path $PSScriptRoot '../..')).ProviderPath
if (-not (Get-Command cl.exe -ErrorAction SilentlyContinue)) { throw 'Open an x64 Native Tools Command Prompt for Visual Studio first.' }
$target = if ($Arch -eq 'x86') { 'i686-pc-windows-msvc' } else { 'x86_64-pc-windows-msvc' }
& rustup target add $target
if ($LASTEXITCODE -ne 0) { throw 'rustup target add failed' }
$cargoOptions = @()
if ($NoZenz) {
    $cargoOptions += '--no-default-features'
} else {
    if (-not (Get-Command cmake -ErrorAction SilentlyContinue)) { throw 'zenz needs CMake on PATH (or use -NoZenz).' }
    if (-not $env:LIBCLANG_PATH) {
        $llvm = Join-Path $env:ProgramFiles 'LLVM/bin'
        if (Test-Path (Join-Path $llvm 'libclang.dll')) { $env:LIBCLANG_PATH = $llvm }
    }
    if ($Backend -ne 'cpu') { $cargoOptions += @('--features', $Backend) }
}
# Link the C/C++ runtime statically: the DLLs then run on a PC without the Visual C++ Redistributable
# (the release zip is unpacked on machines that never had Visual Studio).
$savedRustflags = $env:RUSTFLAGS
$env:RUSTFLAGS = (@($env:RUSTFLAGS, '-C target-feature=+crt-static') | Where-Object { $_ }) -join ' '
$env:LLAMA_STATIC_CRT = '1'
$env:CMAKE_MSVC_RUNTIME_LIBRARY = 'MultiThreaded' # llama.cpp's CMake picks /MD otherwise
& cargo build --release --manifest-path (Join-Path $root 'core/Cargo.toml') --target $target @cargoOptions
$env:RUSTFLAGS = $savedRustflags
Remove-Item Env:LLAMA_STATIC_CRT, Env:CMAKE_MSVC_RUNTIME_LIBRARY -ErrorAction SilentlyContinue
if ($LASTEXITCODE -ne 0) { throw 'cargo build failed' }
# zenz (llama.cpp/MSBuild) fails under a WSL UNC target directory; set
# CARGO_TARGET_DIR to a local Windows path in that case.
$targetDir = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $root 'core/target' }
$rustOut = Join-Path $targetDir "$target/release"
$out = Join-Path $root "build/windows-$Arch"
New-Item -ItemType Directory -Force $out | Out-Null
# The icons (input profile, taskbar mode button) are resources of the DLL.
$resource = Join-Path $out 'kakiume.res'
& rc.exe /nologo /fo $resource (Join-Path $PSScriptRoot 'kakiume.rc')
if ($LASTEXITCODE -ne 0) { throw 'rc.exe failed' }
& cl.exe /nologo /std:c++17 /EHsc /utf-8 /MT /LD /Fo:"$(Join-Path $out 'tsf.obj')" /I"$(Join-Path $root 'include')" `
    "$(Join-Path $PSScriptRoot 'tsf.cpp')" /link /DEF:"$(Join-Path $PSScriptRoot 'tsf.def')" `
    /IMPLIB:"$(Join-Path $out 'kakiume_tsf.lib')" /OUT:"$(Join-Path $out 'kakiume_tsf.dll')" `
    "$(Join-Path $rustOut 'kakiume_core.dll.lib')" $resource uuid.lib ole32.lib oleaut32.lib advapi32.lib user32.lib gdi32.lib
if ($LASTEXITCODE -ne 0) { throw 'cl.exe failed' }
Copy-Item (Join-Path $rustOut 'kakiume_core.dll') $out -Force
Copy-Item (Join-Path $rustOut 'kakiume-dict.exe') $out -Force
& cl.exe /nologo /std:c++17 /EHsc /utf-8 /I"$(Join-Path $root 'include')" `
    /Fo:"$(Join-Path $out 'ffi_smoke.obj')" /Fe:"$(Join-Path $out 'ffi_smoke.exe')" `
    "$(Join-Path $root 'tests/ffi_smoke.cpp')" /link "$(Join-Path $rustOut 'kakiume_core.dll.lib')"
if ($LASTEXITCODE -ne 0) { throw 'C++ smoke test build failed' }
& (Join-Path $out 'ffi_smoke.exe')
if ($LASTEXITCODE -ne 0) { throw 'Windows C++ smoke test failed' }
& cl.exe /nologo /std:c++17 /EHsc /utf-8 /I"$(Join-Path $root 'include')" `
    /Fo:"$(Join-Path $out 'windows_display_attributes.obj')" /Fe:"$(Join-Path $out 'windows_display_attributes.exe')" `
    "$(Join-Path $root 'tests/windows_display_attributes.cpp')"
if ($LASTEXITCODE -ne 0) { throw 'Display attribute test build failed' }
& (Join-Path $out 'windows_display_attributes.exe')
if ($LASTEXITCODE -ne 0) { throw 'Display attribute test failed' }
& cl.exe /nologo /std:c++17 /EHsc /utf-8 /I"$(Join-Path $root 'include')" `
    /Fo:"$(Join-Path $out 'windows_key_events.obj')" /Fe:"$(Join-Path $out 'windows_key_events.exe')" `
    "$(Join-Path $root 'tests/windows_key_events.cpp')" /link user32.lib
if ($LASTEXITCODE -ne 0) { throw 'Key event test build failed' }
& (Join-Path $out 'windows_key_events.exe')
if ($LASTEXITCODE -ne 0) { throw 'Key event test failed' }
& cl.exe /nologo /std:c++17 /EHsc /utf-8 /Fo:"$(Join-Path $out 'windows_candidate_layout.obj')" `
    /Fe:"$(Join-Path $out 'windows_candidate_layout.exe')" "$(Join-Path $root 'tests/windows_candidate_layout.cpp')" /link user32.lib gdi32.lib advapi32.lib
if ($LASTEXITCODE -ne 0) { throw 'Candidate layout test build failed' }
# The folder gets candidates-light.bmp and candidates-dark.bmp: the window as it is drawn.
& (Join-Path $out 'windows_candidate_layout.exe') $out
if ($LASTEXITCODE -ne 0) { throw 'Candidate layout test failed' }
if ($Arch -eq 'x64') {
    # kakiume-preview: the window with the shared theme, for the tool and for whoever writes a theme.
    & cl.exe /nologo /std:c++17 /EHsc /utf-8 /I"$(Join-Path $root 'include')" `
        /Fo:"$(Join-Path $out 'preview.obj')" /Fe:"$(Join-Path $out 'kakiume-preview.exe')" `
        "$(Join-Path $PSScriptRoot 'preview.cpp')" /link "$(Join-Path $rustOut 'kakiume_core.dll.lib')" user32.lib gdi32.lib gdiplus.lib advapi32.lib
    if ($LASTEXITCODE -ne 0) { throw 'kakiume-preview build failed' }
    # It follows the theme of the folder THREEPINO_WORKS_HOME names, and writes a picture (candidates-preview.png).
    $works = Join-Path $out 'preview-works'
    New-Item -ItemType Directory -Force (Join-Path $works 'shared/themes') | Out-Null
    Set-Content -Encoding ascii (Join-Path $works 'shared/themes/test.css') ':root[data-app=kakiume] { --accent: #8a2be2; }'
    Set-Content -Encoding ascii (Join-Path $works 'shared/settings.jsonc') '{"themes":["test"]}'
    $savedHome = $env:THREEPINO_WORKS_HOME
    $env:THREEPINO_WORKS_HOME = $works
    $report = & (Join-Path $out 'kakiume-preview.exe') --values -o (Join-Path $out 'candidates-preview.png')
    $previewExit = $LASTEXITCODE
    $env:THREEPINO_WORKS_HOME = $savedHome
    if ($previewExit -ne 0 -or ($report -join "`n") -notmatch '#8a2be2') { throw "kakiume-preview failed: $report" }
}
& cl.exe /nologo /std:c++17 /EHsc /utf-8 /Fo:"$(Join-Path $out 'windows_composition_text.obj')" `
    /Fe:"$(Join-Path $out 'windows_composition_text.exe')" "$(Join-Path $root 'tests/windows_composition_text.cpp')"
if ($LASTEXITCODE -ne 0) { throw 'Composition text test build failed' }
& (Join-Path $out 'windows_composition_text.exe')
if ($LASTEXITCODE -ne 0) { throw 'Composition text test failed' }
& cl.exe /nologo /std:c++17 /EHsc /utf-8 /Fo:"$(Join-Path $out 'windows_language_bar.obj')" `
    /Fe:"$(Join-Path $out 'windows_language_bar.exe')" "$(Join-Path $root 'tests/windows_language_bar.cpp')" /link $resource user32.lib gdi32.lib advapi32.lib oleaut32.lib shell32.lib
if ($LASTEXITCODE -ne 0) { throw 'Language bar test build failed' }
& (Join-Path $out 'windows_language_bar.exe')
if ($LASTEXITCODE -ne 0) { throw 'Language bar test failed' }
if ($Arch -eq 'x86') {
    # The editor is a separate 64-bit program; the 32-bit DLL starts the one from the x64 build.
    Write-Host "Built: $out\kakiume_tsf.dll"
    Write-Host 'Register with: adapters/windows/register.ps1 -Arch x86'
    return
}
if ($NoTool) {
    Write-Host "Built: $out (without kakiume-tool)"
    return
}
# The pages are built first (Node.js and npm are needed); cargo embeds tool/dist in the executable.
Push-Location (Join-Path $root 'tool')
try {
    & npm ci
    if ($LASTEXITCODE -ne 0) { throw 'kakiume-tool npm ci failed' }
    & npm run build
    if ($LASTEXITCODE -ne 0) { throw 'kakiume-tool page build failed' }
} finally { Pop-Location }
& cargo build --release --features custom-protocol --manifest-path (Join-Path $root 'tool/src-tauri/Cargo.toml') --target $target
if ($LASTEXITCODE -ne 0) { throw 'kakiume-tool build failed' }
$toolTarget = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $root 'tool/src-tauri/target' }
Copy-Item (Join-Path $toolTarget "$target/release/kakiume-tool.exe") $out -Force
Write-Host "Built: $out\kakiume_tsf.dll"
Write-Host 'Register from an elevated Windows PowerShell: adapters/windows/register.ps1'
