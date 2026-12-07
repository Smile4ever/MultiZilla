@echo off
rem Test helper: closes running MultiZilla instances (python/pythonw with MultiZilla.pyw,
rem dc_test.pyw or -m multizilla) and starts tools\dc_test.pyw again (logs to tools\dc_test.log).
powershell -NoProfile -Command "Get-CimInstance Win32_Process | Where-Object { $_.Name -match '^pythonw?\.exe$' -and $_.CommandLine -match 'MultiZilla\.pyw|dc_test\.pyw|-m multizilla' } | ForEach-Object { Stop-Process -Id $_.ProcessId -Force }"
timeout /t 2 /nobreak >nul
start "" "%~dp0dc_test.pyw"
