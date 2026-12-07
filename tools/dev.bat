@echo off
rem Starts MultiZilla from source: Vite and the app, changes in src\ reload at once.
rem Needs Rust (rustup), the Visual Studio Build Tools and Node.js: see docs\development.md.
cd /d "%~dp0.."
if not exist node_modules call npm install --legacy-peer-deps || goto :fail
call npm run tauri dev
if errorlevel 1 goto :fail
exit /b 0
:fail
echo.
echo Something went wrong; see the messages above.
pause
exit /b 1
