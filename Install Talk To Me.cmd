@echo off
setlocal
title Talk To Me installer
cd /d "%~dp0"
if not exist "%~dp0install.ps1" goto notextracted

rem Runs install.ps1 for this one run only. If your company blocks PowerShell scripts through
rem Group Policy, Windows ignores this and the installer stops with a message saying so.
powershell.exe -NoProfile -ExecutionPolicy Bypass -File "%~dp0install.ps1"
set rc=%errorlevel%
echo.
if "%rc%"=="0" goto done
echo Something went wrong; see the red message above.
echo If it says running scripts is disabled on this system, your company blocks
echo PowerShell scripts. Ask IT to allow it, or to install Talk To Me for you.
echo.
pause
exit /b %rc%

:done
echo All done. You can close this window.
pause
exit /b 0

:notextracted
echo.
echo Please extract the zip first: right-click the zip file, choose Extract All,
echo then open the extracted folder and double-click Install Talk To Me.
echo.
pause
exit /b 1
