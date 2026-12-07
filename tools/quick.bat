@echo off
rem Quick build of your own copy: rebuilds MultiZilla without installer and replaces the
rem installed program (%LOCALAPPDATA%\MultiZilla), then starts it. Output: tools\quick.log
rem The first time compiles all libraries (several minutes); after that a change takes
rem a minute or two. For installers to hand out: tools\build.bat.
cd /d "%~dp0.."
if not defined CARGO_TARGET_DIR set CARGO_TARGET_DIR=%LOCALAPPDATA%\MultiZilla-build
set EXE=%CARGO_TARGET_DIR%\quick\multizilla.exe
if not exist node_modules\.package-lock.json call npm install --legacy-peer-deps
echo started %date% %time% > tools\quick.log
if exist "%EXE%" del "%EXE%"
call npx tauri build --no-bundle -- --profile quick >> tools\quick.log 2>&1
if not exist "%EXE%" (
  echo BUILD FAILED >> tools\quick.log
  exit /b 1
)
taskkill /im multizilla.exe /f >nul 2>&1
timeout /t 1 /nobreak >nul
copy /y "%EXE%" "%LOCALAPPDATA%\MultiZilla\multizilla.exe" >> tools\quick.log
start "" "%LOCALAPPDATA%\MultiZilla\multizilla.exe"
echo DONE %date% %time% >> tools\quick.log
