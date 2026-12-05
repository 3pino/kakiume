# -Arch x86 registers the 32-bit DLL for 32-bit applications (e.g. 32-bit Office). It runs
# in 32-bit PowerShell, so the COM registration lands in the 32-bit registry view.
param([switch]$Unregister, [switch]$Update, [ValidateSet('x64', 'x86')][string]$Arch = 'x64')
if ($Unregister -and $Update) { throw 'Use only one of -Unregister and -Update.' }
$ErrorActionPreference = 'Stop'
if ($Arch -eq 'x86' -and [Environment]::Is64BitProcess) {
    $wow = Join-Path $env:WINDIR 'SysWOW64\WindowsPowerShell\v1.0\powershell.exe'
    $forward = @('-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', $PSCommandPath, '-Arch', 'x86')
    if ($Unregister) { $forward += '-Unregister' }
    if ($Update) { $forward += '-Update' }
    & $wow @forward
    exit $LASTEXITCODE
}
# The release zip keeps x64/ and x86/ next to this script; a source tree has build/windows-<arch>.
function Build-Directory($arch) {
    $packaged = Join-Path $PSScriptRoot $arch
    if (Test-Path $packaged) { return $packaged }
    return Join-Path $PSScriptRoot "../../build/windows-$arch"
}
$source = (Resolve-Path (Build-Directory $Arch)).ProviderPath
$destination = Join-Path $env:LOCALAPPDATA 'kakiume'
if ($Arch -eq 'x86') { $destination = Join-Path $destination 'x86' }
# The 32-bit DLL starts the 64-bit editor that sits next to it.
$tool = Join-Path (Build-Directory 'x64') 'kakiume-tool.exe'
function Copy-Tool($directory) {
    if ($Arch -eq 'x86') { if (Test-Path $tool) { Copy-Item $tool $directory -Force } }
    else { Copy-Item (Join-Path $source 'kakiume-tool.exe') $directory }
}
# Already registered: running apps may have the DLLs loaded (they cannot be overwritten in place),
# so install like an update: a new folder, then point COM at it.
if (-not $Unregister -and -not $Update) {
    $existing = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey(
        'Software\Classes\CLSID\{409A49A3-D87C-4712-A15A-191D31F1D130}\InprocServer32')
    if ($null -ne $existing) {
        $existing.Close()
        $Update = $true
        Write-Host 'kakiume is already registered: installing it as an update (restart the running apps afterwards).'
    }
}
if ($Update) {
    $key = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey(
        'Software\Classes\CLSID\{409A49A3-D87C-4712-A15A-191D31F1D130}\InprocServer32', $true)
    if ($null -eq $key) { throw 'kakiume is not registered for the current user.' }
    try {
        # A running TSF host locks its DLLs. Deploy to a new directory instead.
        $release = Join-Path $destination ("releases\" + [guid]::NewGuid().ToString('N'))
        New-Item -ItemType Directory -Force $release | Out-Null
        Copy-Item (Join-Path $source 'kakiume_core.dll') $release
        Copy-Item (Join-Path $source 'kakiume_tsf.dll') $release
        Copy-Tool $release
        $key.SetValue('', (Join-Path $release 'kakiume_tsf.dll'), [Microsoft.Win32.RegistryValueKind]::String)
        Write-Host 'Updated COM path. Restart the application to load the new DLL.'
    } finally { $key.Close() }
    # Categories (e.g. the taskbar indicator support) live under HKLM: an
    # elevated update also re-registers, pointing at the new release.
    $admin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole(
        [Security.Principal.WindowsBuiltInRole]::Administrator)
    if ($admin) {
        $dll = Join-Path $release 'kakiume_tsf.dll'
    } else {
        Write-Host 'Not elevated: TSF categories were not updated. Run -Update from an elevated PowerShell once after upgrading from a version without the taskbar indicator.'
        return
    }
}
if (-not $Unregister -and -not $Update) {
    New-Item -ItemType Directory -Force $destination | Out-Null
    Copy-Item (Join-Path $source 'kakiume_core.dll') $destination -Force
    Copy-Item (Join-Path $source 'kakiume_tsf.dll') $destination -Force
    Copy-Tool $destination
}
if (-not $Update) { $dll = Join-Path $destination 'kakiume_tsf.dll' }
Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class KakiumeRegistration {
    [DllImport("kernel32", EntryPoint="LoadLibraryExW", CharSet=CharSet.Unicode, SetLastError=true)]
    public static extern IntPtr LoadLibraryEx(string path, IntPtr file, uint flags);
    [DllImport("kernel32", SetLastError=true)]
    public static extern IntPtr GetProcAddress(IntPtr module, string name);
    [DllImport("kernel32", SetLastError=true)]
    public static extern bool FreeLibrary(IntPtr module);
    [UnmanagedFunctionPointer(CallingConvention.StdCall)]
    public delegate int RegisterCall();
}
'@
$module = [KakiumeRegistration]::LoadLibraryEx($dll, [IntPtr]::Zero, 0x1100)
if ($module -eq [IntPtr]::Zero) { throw "LoadLibrary failed: Win32 error $([Runtime.InteropServices.Marshal]::GetLastWin32Error())" }
try {
    $name = if ($Unregister) { 'DllUnregisterServer' } else { 'DllRegisterServer' }
    $address = [KakiumeRegistration]::GetProcAddress($module, $name)
    if ($address -eq [IntPtr]::Zero) { throw "GetProcAddress($name) failed" }
    $function = [Runtime.InteropServices.Marshal]::GetDelegateForFunctionPointer($address, [KakiumeRegistration+RegisterCall])
    $hr = $function.Invoke()
    if ($hr -lt 0) { throw ('{0} failed: HRESULT 0x{1:X8}' -f $name, ([uint32]([int64]$hr -band 0xffffffffL))) }
    Write-Host "$name succeeded"
} finally {
    [void][KakiumeRegistration]::FreeLibrary($module)
}
