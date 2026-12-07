@echo off
setlocal
title Uninstall Talk To Me
echo This removes Talk To Me, its shortcuts and its settings from this computer.
choice /m "Continue"
if errorlevel 2 exit /b 0
powershell.exe -NoProfile -ExecutionPolicy Bypass -Command "Get-CimInstance Win32_Process | Where-Object { ($_.Name -like 'python*' -or $_.Name -eq 'TalkToMe.exe') -and $_.CommandLine -like '*talktome.py*' } | ForEach-Object { Stop-Process -Id $_.ProcessId -Force }; foreach ($f in 'Startup','Programs','Desktop') { Remove-Item -Force -ErrorAction SilentlyContinue (Join-Path ([Environment]::GetFolderPath($f)) 'Talk To Me.lnk') }"
timeout /t 2 /nobreak >nul
if exist "%USERPROFILE%\TalkToMe" rmdir /s /q "%USERPROFILE%\TalkToMe"
echo.
echo Talk To Me has been removed.
echo The speech models stay in %USERPROFILE%\.cache\huggingface. Delete that folder to free about 2 GB.
pause
