@echo off
rem Builds MultiZilla on Windows. One script, three ways:
rem   tools\build.bat           quick build of your own copy: replaces the installed program
rem                             (%LOCALAPPDATA%\MultiZilla) and starts it. Use this to test.
rem   tools\build.bat release   checks and tests first, then the installer (NSIS)
rem   tools\build.bat dev       Vite and the app from source; changes in src\ show at once
rem Quick: profile "quick" (libraries optimised once, MultiZilla incremental, no LTO), TDLib as
rem tdjson.dll, Rust's own linker (rust-lld, link.exe as fallback). The first run compiles all
rem libraries (~12 min), after that a change takes a minute or two. Log: tools\build.log
setlocal
cd /d "%~dp0.."
rem The Rust build folder outside the project: Dropbox and virus scanners lock files in it
if not defined CARGO_TARGET_DIR set CARGO_TARGET_DIR=%LOCALAPPDATA%\MultiZilla-build
rem cargo: a window started before Rust was installed has an old PATH without it
where cargo >nul 2>&1 || if exist "%USERPROFILE%\.cargo\bin\cargo.exe" set "PATH=%USERPROFILE%\.cargo\bin;%PATH%"
where cargo >nul 2>&1 || (
  echo cargo not found: install Rust from https://rustup.rs
  exit /b 1
)
rem Dropbox: don't sync node_modules and dist
for %%d in (node_modules dist) do if not exist %%d mkdir %%d
powershell -NoProfile -Command "foreach ($d in 'node_modules','dist') { Set-Content -Path $d -Stream com.dropbox.ignored -Value 1 }" >nul 2>&1
rem every build carries its date and time (About, log); build.rs reads MZ_BUILD_TIME
for /f "delims=" %%t in ('powershell -NoProfile -Command "Get-Date -Format 'yyyy-MM-dd HH:mm'"') do set MZ_BUILD_TIME=%%t
rem new packages after a pull: npm install is quick when nothing changed
call npm install --legacy-peer-deps --no-audit --no-fund --loglevel=error || goto :fail
if /i "%~1"=="dev" goto :dev
if /i "%~1"=="release" goto :release
if not "%~1"=="" (
  echo Unknown: %1. Use nothing, "release" or "dev".
  exit /b 1
)

:quick
set OUT=%CARGO_TARGET_DIR%\quick
set EXE=%OUT%\multizilla.exe
set DEST=%LOCALAPPDATA%\MultiZilla
set LOG=tools\build.log
echo Building (log: %LOG%)...
echo quick build %MZ_BUILD_TIME% started %time% > %LOG%
if exist "%EXE%" del "%EXE%"
rem a readable log: no colour codes from Vite, npm or cargo
set NO_COLOR=1
set FORCE_COLOR=0
set CARGO_TERM_COLOR=never
rem The linker is chosen once and never changes between builds: cargo counts it in the
rem fingerprint of every build script and its libraries, so switching rebuilds all of them
rem (minutes). rust-lld comes with Rust's toolchain; link.exe only when it is missing.
set CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_LINKER=
for /f "delims=" %%s in ('rustc --print sysroot') do if exist "%%s\lib\rustlib\x86_64-pc-windows-msvc\bin\rust-lld.exe" set CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_LINKER=rust-lld.exe
if defined CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_LINKER (echo linker: rust-lld >> %LOG%) else (echo linker: link.exe, rust-lld not found >> %LOG%)
call npx tauri build --no-bundle -- --profile quick --no-default-features --features tdlib-download >> %LOG% 2>&1
rem link.exe again only when rust-lld itself failed: a compile error fails with either
if not exist "%EXE%" if defined CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_LINKER findstr /c:"linking with `rust-lld" %LOG% >nul 2>&1 && (
  echo == rust-lld failed, again with link.exe (rebuilds the build scripts) >> %LOG%
  set CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_LINKER=
  call npx tauri build --no-bundle -- --profile quick --no-default-features --features tdlib-download >> %LOG% 2>&1
)
if not exist "%EXE%" (
  echo BUILD FAILED >> %LOG%
  echo Build failed; see %LOG%.
  exit /b 1
)
echo built %time% >> %LOG%
taskkill /im multizilla.exe /f >nul 2>&1
if not exist "%DEST%" mkdir "%DEST%"
rem the killed copy lets go of its file a moment later: try for ten seconds
rem (ping as the pause: timeout refuses to run without a console)
set TRIES=0
:copyexe
copy /y "%EXE%" "%DEST%\multizilla.exe" >nul 2>&1 && goto :copied
set /a TRIES+=1
if %TRIES% geq 20 (
  echo COPY FAILED: %DEST%\multizilla.exe is in use >> %LOG%
  echo Could not replace %DEST%\multizilla.exe; is MultiZilla still running?
  exit /b 1
)
ping -n 1 -w 500 192.0.2.1 >nul 2>&1
goto :copyexe
:copied
echo installed %DEST%\multizilla.exe >> %LOG%
rem tdjson.dll with OpenSSL and zlib, from the TDLib download. Old build variants keep their
rem own copy: only the newest one, and only files that changed (xcopy /d).
set TDBIN=
for /f "delims=" %%d in ('powershell -NoProfile -Command "$f = Get-ChildItem -Path '%OUT%\build' -Recurse -Filter tdjson.dll -ErrorAction SilentlyContinue | Where-Object { $_.DirectoryName -like '*\tdlib\bin' } | Sort-Object LastWriteTime | Select-Object -Last 1; if ($f) { $f.DirectoryName }"') do set "TDBIN=%%d"
if not defined TDBIN (
  echo TDLIB MISSING: no tdjson.dll under %OUT%\build >> %LOG%
) else (
  xcopy /d /y /q "%TDBIN%\*.dll" "%DEST%\" > "%TEMP%\mz-xcopy.txt" 2>&1
  for /f "delims=" %%c in ('type "%TEMP%\mz-xcopy.txt"') do echo tdlib: %%c, from %TDBIN% >> %LOG%
  del "%TEMP%\mz-xcopy.txt" >nul 2>&1
)
start "" "%DEST%\multizilla.exe"
echo DONE %time% >> %LOG%
exit /b 0

:release
call npm run check || goto :fail
call npm test || goto :fail
call npm run i18n -- --check || goto :fail
call npm run tauri build || goto :fail
explorer "%CARGO_TARGET_DIR%\release\bundle"
exit /b 0

:dev
call npm run tauri dev || goto :fail
exit /b 0

:fail
echo.
echo Something went wrong; see the messages above.
pause
exit /b 1
