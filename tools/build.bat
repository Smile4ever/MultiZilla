@echo off
rem Builds the MultiZilla installers into src-tauri\target\release\bundle (msi and nsis).
cd /d "%~dp0.."
if not exist node_modules call npm install --legacy-peer-deps || goto :fail
call npm run tauri build
if errorlevel 1 goto :fail
explorer src-tauri\target\release\bundle
exit /b 0
:fail
echo.
echo Something went wrong; see the messages above.
pause
exit /b 1
