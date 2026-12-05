@echo off
rem Double-click to install kakiume (or run it with the options of register.ps1: -Arch x86, -Update, -Unregister).
rem It asks for administrator rights and runs register.ps1 without the PowerShell execution policy
rem getting in the way (a downloaded .ps1 cannot be run on a default Windows).
if /i "%~1"=="--elevated" goto run
net session >nul 2>&1
if %errorlevel%==0 goto run
powershell -NoProfile -Command "Start-Process -FilePath '%~f0' -ArgumentList '--elevated %*' -Verb RunAs"
exit /b
:run
if /i "%~1"=="--elevated" shift
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0register.ps1" %1 %2 %3 %4
echo.
if errorlevel 1 (echo Failed: see the message above.) else (echo Done.)
pause
