@echo off
rem Builds MultiZilla on Windows. One script, two ways:
rem   tools\build.bat           quick build of your own copy: replaces the installed program
rem                             (%LOCALAPPDATA%\MultiZilla) and starts it. Use this to test.
rem   tools\build.bat release   checks and tests first, then the installer (NSIS)
rem The Servo engine is in every Windows build: the setting "engine" chooses it at the start.
rem No "dev" (npm run tauri dev): it needs a debug build of its own (~30 GB, ~15 min) and
rem saves little over the half minute of a quick build.
rem Both ways build MultiZilla's own plugin programs (Telegram, Discord, IRC, Matrix) first:
rem tools\build-plugins.mjs, through Tauri's beforeBuildCommand.
rem Quick: profile "quick" (libraries optimised once, MultiZilla and the plugins unoptimised and
rem incremental, no LTO), TDLib as tdjson.dll next to the Telegram plugin, Rust's own linker
rem (rust-lld, link.exe as fallback). The first run compiles all libraries (~15 min), after
rem that a change takes about half a minute. Log: tools\build.log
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
rem Dropbox: don't sync node_modules and dist, nor the build folders a cargo run without
rem CARGO_TARGET_DIR makes (src-tauri\target, plugins\target: gigabytes)
for %%d in (node_modules dist src-tauri\target plugins\target) do if not exist %%d mkdir %%d
powershell -NoProfile -Command "foreach ($d in 'node_modules','dist','src-tauri\target','plugins\target') { Set-Content -Path $d -Stream com.dropbox.ignored -Value 1 }" >nul 2>&1
rem every build carries its date and time (About, log); build.rs reads MZ_BUILD_TIME
for /f "delims=" %%t in ('powershell -NoProfile -Command "Get-Date -Format 'yyyy-MM-dd HH:mm'"') do set MZ_BUILD_TIME=%%t
rem MultiZilla's Telegram API key, built into the Telegram plugin (plugins\telegram, option_env!).
rem A Windows user variable: read from the registry too, for a window opened before setx.
for %%v in (MZ_TELEGRAM_API_ID MZ_TELEGRAM_API_HASH) do if not defined %%v for /f "tokens=2,*" %%a in ('reg query HKCU\Environment /v %%v 2^>nul ^| findstr /b /c:"    %%v"') do set "%%v=%%b"
if not defined MZ_TELEGRAM_API_HASH echo No MZ_TELEGRAM_API_ID/MZ_TELEGRAM_API_HASH: Telegram asks for an API key at the first start.
rem new packages after a pull: npm install only when package.json or package-lock.json is
rem newer than what the last install left (node_modules\.package-lock.json)
set NPMI=1
if exist node_modules\.package-lock.json for /f %%a in ('powershell -NoProfile -Command "$i = (Get-Item node_modules\.package-lock.json).LastWriteTime; [int]((Get-Item package.json).LastWriteTime -gt $i -or (Get-Item package-lock.json).LastWriteTime -gt $i)"') do set NPMI=%%a
if "%NPMI%"=="1" call npm install --legacy-peer-deps --no-audit --no-fund --loglevel=error || goto :fail
if /i "%~1"=="release" goto :release
rem "servo" was a build of its own until Servo became a setting: now the quick build
if /i "%~1"=="servo" goto :quick
if not "%~1"=="" (
  echo Unknown: %1. Use nothing or "release".
  exit /b 1
)

:quick
set OUT=%CARGO_TARGET_DIR%\quick
set EXE=%OUT%\multizilla.exe
set DEST=%LOCALAPPDATA%\MultiZilla
set LOG=tools\build.log
rem Everything shows here as it happens and goes into the log as well: TEE passes each line
rem on to this window and appends it to the log (UTF-8, as Vite and cargo write it).
set "TEE=powershell -NoProfile -Command "[Console]::InputEncoding = [Console]::OutputEncoding = [Text.Encoding]::UTF8; $input ^| ForEach-Object { $_; Add-Content -LiteralPath $env:LOG -Value $_ -Encoding UTF8 }""
echo quick build %MZ_BUILD_TIME% started %time% > %LOG%
echo Quick build %MZ_BUILD_TIME%, started %time% (also in %LOG%)
if exist "%EXE%" del "%EXE%"
rem a readable log: no colour codes from Vite, npm or cargo
set NO_COLOR=1
set FORCE_COLOR=0
set CARGO_TERM_COLOR=never
rem The linker never changes between builds: cargo counts it in the fingerprint of every
rem library, so switching rebuilds all of them (minutes). It is rust-lld, set for every cargo
rem run in .cargo\config.toml (so cargo test and clippy in the same build folder use it too);
rem link.exe only when rust-lld is missing.
set CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_LINKER=
set LLD=
for /f "delims=" %%s in ('rustc --print sysroot') do if exist "%%s\lib\rustlib\x86_64-pc-windows-msvc\bin\rust-lld.exe" set LLD=1
if not defined LLD set CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_LINKER=link.exe
if defined LLD (call :say linker: rust-lld) else (call :say linker: link.exe, rust-lld not found)
rem the plugin programs as well: profile quick, TDLib as tdjson.dll (tools\build-plugins.mjs)
set MZ_PLUGIN_PROFILE=quick
set MZ_TDLIB=dll
call npx tauri build --no-bundle -- --profile quick 2>&1 | %TEE%
rem link.exe again only when rust-lld itself failed: a compile error fails with either.
rem With goto, not a ( ) block: there an echo containing ")" ended the block early, so the
rem lines after it ran every time and every build was built a second time with link.exe,
rem which (the linker being part of cargo's fingerprint) rebuilt every library, both times.
if exist "%EXE%" goto :linked
if not defined LLD goto :linked
findstr /c:"linking with `rust-lld" %LOG% >nul 2>&1 || goto :linked
call :say == rust-lld failed, again with link.exe, which rebuilds every library
set CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_LINKER=link.exe
call npx tauri build --no-bundle -- --profile quick 2>&1 | %TEE%
:linked
if not exist "%EXE%" (
  call :say BUILD FAILED: see the messages above, or %LOG%
  exit /b 1
)
call :say built %time%
rem only now, with the new version built, the running copy closes (a failed build leaves it
rem running): MultiZilla and every plugin program (multizilla-<plugin>.exe; /im takes no
rem wildcard, /fi does)
taskkill /im multizilla.exe /f >nul 2>&1
taskkill /f /fi "imagename eq multizilla-*" >nul 2>&1
if not exist "%DEST%" mkdir "%DEST%"
rem the killed copy lets go of its file a moment later: try for ten seconds
rem (ping as the pause: timeout refuses to run without a console)
set TRIES=0
:copyexe
copy /y "%EXE%" "%DEST%\multizilla.exe" >nul 2>&1 && goto :copied
set /a TRIES+=1
if %TRIES% geq 20 (
  call :say COPY FAILED: %DEST%\multizilla.exe is in use; is MultiZilla still running?
  exit /b 1
)
ping -n 1 -w 500 192.0.2.1 >nul 2>&1
goto :copyexe
:copied
call :say installed %DEST%\multizilla.exe
rem MultiZilla's own plugin programs (Telegram with tdjson.dll, Discord, IRC, Matrix), built by
rem tools\build-plugins.mjs into build\plugins; /d copies only what changed, so an unchanged
rem plugin is never touched. A plugin killed above can hold on to its .exe a moment longer,
rem like multizilla.exe: try for ten seconds. xcopy's exit code 1 means nothing needed
rem copying; 2 and up is a real failure, and then xcopy's own message goes into the log.
if not exist build\plugins goto :noplugins
set TRIES=0
:copyplugins
xcopy /e /i /y /d /q build\plugins "%DEST%\plugins" > "%TEMP%\mz-xcopy.txt" 2>&1
if not errorlevel 2 goto :pluginscopied
set /a TRIES+=1
if %TRIES% lss 20 (
  rem a plugin program that outlived the first taskkill, such as a Discord plugin left from
  rem an earlier run, still holds its .exe: stop it again
  taskkill /f /fi "imagename eq multizilla-*" >nul 2>&1
  ping -n 1 -w 500 192.0.2.1 >nul 2>&1
  goto :copyplugins
)
call :say PLUGINS NOT COPIED to %DEST%\plugins, xcopy said:
for /f "delims=" %%c in ('type "%TEMP%\mz-xcopy.txt"') do call :say   %%c
goto :pluginsdone
:pluginscopied
for /f "delims=" %%c in ('type "%TEMP%\mz-xcopy.txt"') do call :say plugins: %%c, to %DEST%\plugins
goto :pluginsdone
:noplugins
call :say PLUGINS MISSING: no build\plugins
:pluginsdone
del "%TEMP%\mz-xcopy.txt" >nul 2>&1
rem TDLib's DLLs next to multizilla.exe are left from before Telegram became a plugin (0.5.0)
if exist build\plugins\telegram for %%f in (build\plugins\telegram\*.dll) do if exist "%DEST%\%%~nxf" del "%DEST%\%%~nxf" >nul 2>&1
start "" "%DEST%\multizilla.exe"
call :say DONE %time%
exit /b 0

rem One line here and in the log.
:say
echo %*
>> %LOG% echo %*
exit /b 0

:release
rem installers keep Microsoft's linker (TDLib linked in, thin LTO); profile release has a
rem folder of its own, so this doesn't touch the quick build's libraries
set CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_LINKER=link.exe
call npm run check || goto :fail
call npm test || goto :fail
call npm run i18n -- --check || goto :fail
call npm run tauri build || goto :fail
explorer "%CARGO_TARGET_DIR%\release\bundle"
exit /b 0

:fail
echo.
echo Something went wrong; see the messages above.
pause
exit /b 1
