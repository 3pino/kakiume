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
# The 32-bit DLL starts the 64-bit editor that sits next to it. The editor is in x64/ (release zip, build tree)
# or next to this script (the installer).
function Find-Tool {
    foreach ($candidate in @((Join-Path (Build-Directory 'x64') 'kakiume-tool.exe'), (Join-Path $PSScriptRoot 'kakiume-tool.exe'))) {
        if (Test-Path $candidate) { return $candidate }
    }
    return $null
}
function Copy-Tool($directory) {
    $tool = Find-Tool
    if ($tool) { Copy-Item $tool $directory -Force }
    elseif ($Arch -ne 'x86') { throw 'kakiume-tool.exe was not found.' }
}
$clsidKey = 'Software\Classes\CLSID\{409A49A3-D87C-4712-A15A-191D31F1D130}\InprocServer32'
if (-not $Unregister) {
    # A running TSF host locks the DLLs it loaded, so they cannot be overwritten in place (a re-install and an
    # update both land here). Always deploy to a new folder; COM is pointed at it below.
    $release = Join-Path $destination ("releases\" + [guid]::NewGuid().ToString('N'))
    New-Item -ItemType Directory -Force $release | Out-Null
    Copy-Item (Join-Path $source 'kakiume_core.dll') $release
    Copy-Item (Join-Path $source 'kakiume_tsf.dll') $release
    Copy-Tool $release
    # The editor draws the candidate window with it. Only the 64-bit build has one: it loads the 64-bit core.
    $preview = Join-Path $source 'kakiume-preview.exe'
    if (Test-Path $preview) { Copy-Item $preview $release }
    $dll = Join-Path $release 'kakiume_tsf.dll'
    if ($Update) {
        $key = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey($clsidKey, $true)
        if ($null -eq $key) { throw 'kakiume is not registered for the current user.' }
        try {
            $key.SetValue('', $dll, [Microsoft.Win32.RegistryValueKind]::String)
            Write-Host 'Updated COM path. Restart the application to load the new DLL.'
        } finally { $key.Close() }
        # Categories (e.g. the taskbar indicator support) live under HKLM: an
        # elevated update also re-registers, pointing at the new release.
        $admin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole(
            [Security.Principal.WindowsBuiltInRole]::Administrator)
        if (-not $admin) {
            Write-Host 'Not elevated: TSF categories were not updated. Run -Update from an elevated PowerShell once after upgrading from a version without the taskbar indicator.'
            return
        }
    }
}
if ($Unregister) {
    # The registered DLL is in releases\<id> (or, from an older version, directly in $destination).
    $dll = Join-Path $destination 'kakiume_tsf.dll'
    $registered = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey($clsidKey)
    if ($null -ne $registered) {
        $path = $registered.GetValue('')
        $registered.Close()
        if ($path -and (Test-Path $path)) { $dll = $path }
    }
    if (-not $dll -or -not (Test-Path $dll)) { Write-Host "Nothing to unregister ($Arch)."; return }
}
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
if ($Unregister) {
    # Remove the copies (best effort: a DLL still loaded by a running app stays). The 32-bit copies
    # live in the x86 folder of the 64-bit one, which is kept while they are registered.
    Get-ChildItem $destination -Force -ErrorAction SilentlyContinue |
        Where-Object { $Arch -eq 'x86' -or $_.Name -ne 'x86' } |
        Remove-Item -Recurse -Force -ErrorAction SilentlyContinue
    if (-not (Get-ChildItem $destination -Force -ErrorAction SilentlyContinue)) { Remove-Item $destination -ErrorAction SilentlyContinue }
}
if (-not $Unregister) {
    # Older copies. An application which is open keeps the DLLs it loaded, and they start the editor which lies
    # beside them: such a folder stays and gets this version's editor, also where an earlier update removed it.
    # The other folders go (what cannot go stays until a later run).
    Get-ChildItem (Join-Path $destination 'releases') -Directory -ErrorAction SilentlyContinue |
        Where-Object { $_.FullName -ne $release } | ForEach-Object {
            $old = $_.FullName
            $loaded = Join-Path $old 'kakiume_tsf.dll'
            Remove-Item $loaded -Force -ErrorAction SilentlyContinue # A loaded DLL cannot be deleted.
            if (Test-Path $loaded) {
                try {
                    # Tells the editor started from here that an older Kakiume is loaded (core/src/layout_move.rs):
                    # it then leaves the files where that one reads them.
                    New-Item -ItemType File -Force (Join-Path $old 'superseded') | Out-Null
                    Copy-Tool $old
                }
                catch { Write-Host "kakiume-tool.exe was not renewed in ${old}: $_" } # It is running.
            } else {
                Remove-Item $old -Recurse -Force -ErrorAction SilentlyContinue
            }
        }
}
