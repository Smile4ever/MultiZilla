@echo off
rem Starts MultiZilla from source: Vite and the app, changes in src\ reload at once.
rem Needs Rust (rustup), the Visual Studio Build Tools and Node.js: see docs\development.md.
cd /d "%~dp0.."
rem The Rust build folder outside the project: Dropbox and virus scanners lock files in it
if not defined CARGO_TARGET_DIR set CARGO_TARGET_DIR=%LOCALAPPDATA%\MultiZilla-build
rem In Dropbox or OneDrive: don't sync the build folders (gigabytes, rebuilt anyway)
for %%d in (node_modules dist src-tauri\target) do if not exist %%d mkdir %%d
powershell -NoProfile -Command "foreach ($d in 'node_modules','dist','src-tauri\target') { Set-Content -Path $d -Stream com.dropbox.ignored -Value 1 }" >nul 2>&1
if not exist node_modules\.package-lock.json call npm install --legacy-peer-deps || goto :fail
call npm run tauri dev
if errorlevel 1 goto :fail
exit /b 0
:fail
echo.
echo Something went wrong; see the messages above.
pause
exit /b 1
