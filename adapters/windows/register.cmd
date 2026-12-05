@echo off
rem Double-click to install kakiume (or run it with the options of register.ps1: -Arch x86, -Update, -Unregister).
rem It asks for administrator rights and runs register.ps1 without the PowerShell execution policy
rem getting in the way (a downloaded .ps1 cannot be run on a default Windows).
rem Keep this folder first: SHIFT also moves %0, so %~dp0 must not be used after it.
set "HERE=%~dp0"
if /i "%~1"=="--elevated" goto run
net session >nul 2>&1
if %errorlevel%==0 goto run
powershell -NoProfile -Command "Start-Process -FilePath '%~f0' -ArgumentList '--elevated %*' -Verb RunAs"
exit /b
:run
if /i "%~1"=="--elevated" shift /1
if not exist "%HERE%register.ps1" (
  echo register.ps1 was not found next to register.cmd: %HERE%
  echo Extract the whole zip first, then run register.cmd from the extracted folder.
  set "RC=1"
  goto finish
)
powershell -NoProfile -ExecutionPolicy Bypass -File "%HERE%register.ps1" %1 %2 %3 %4
set "RC=%errorlevel%"
:finish
echo.
if not "%RC%"=="0" (echo Failed ^(exit code %RC%^): see the message above.) else (echo Done.)
pause
exit /b %RC%
