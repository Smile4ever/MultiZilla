@echo off
rem Builds the MultiZilla installers into src-tauri\target\release\bundle (msi and nsis).
cd /d "%~dp0.."
rem The Rust build folder outside the project: Dropbox and virus scanners lock files in it
if not defined CARGO_TARGET_DIR set CARGO_TARGET_DIR=%LOCALAPPDATA%\MultiZilla-build
rem In Dropbox or OneDrive: don't sync the build folders (gigabytes, rebuilt anyway)
for %%d in (node_modules dist src-tauri\target) do if not exist %%d mkdir %%d
powershell -NoProfile -Command "foreach ($d in 'node_modules','dist','src-tauri\target') { Set-Content -Path $d -Stream com.dropbox.ignored -Value 1 }" >nul 2>&1
if not exist node_modules\.package-lock.json call npm install --legacy-peer-deps || goto :fail
call npm run tauri build
if errorlevel 1 goto :fail
explorer "%CARGO_TARGET_DIR%\release\bundle"
exit /b 0
:fail
echo.
echo Something went wrong; see the messages above.
pause
exit /b 1
