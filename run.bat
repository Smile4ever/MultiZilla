@echo off
rem Starts your own copy of MultiZilla (%LOCALAPPDATA%\MultiZilla\multizilla.exe).
rem   run.bat           built less than 2 minutes ago: just start it; otherwise quick build
rem                     first (tools\build.bat replaces the program and starts it)
rem   run.bat build     always the quick build first, however new the program is
rem   run.bat nobuild   only start the installed copy, however old
rem   run.bat dev       Vite and the app from source (hot reload of src\)
rem   run.bat release   installer (NSIS)
rem Each also with dashes: --build, --nobuild, --dev, --release (or -build and so on).
rem Build output: tools\build.log
setlocal
set APP=%LOCALAPPDATA%\MultiZilla\multizilla.exe
if "%~1"=="" goto :auto
set ARG=%~1
rem "--build" and "-build" mean "build"
if "%ARG:~0,2%"=="--" set ARG=%ARG:~2%
if "%ARG:~0,1%"=="-" set ARG=%ARG:~1%
if /i "%ARG%"=="nobuild" goto :start
if /i "%ARG%"=="build" goto :quick
if /i "%ARG%"=="dev" goto :other
if /i "%ARG%"=="release" goto :other
echo Unknown: %1. Use nothing, build, nobuild, dev or release ^(with or without --^).
exit /b 1
:auto
set FRESH=0
if exist "%APP%" for /f %%a in ('powershell -NoProfile -Command "[int](((Get-Date) - (Get-Item $env:APP).LastWriteTime).TotalSeconds -lt 120)"') do set FRESH=%%a
if "%FRESH%"=="1" goto :start
:quick
call "%~dp0tools\build.bat"
if errorlevel 1 pause
exit /b
:other
call "%~dp0tools\build.bat" %ARG%
if errorlevel 1 pause
exit /b
:start
rem already running: this only brings the window forward (single instance)
start "" "%APP%"
