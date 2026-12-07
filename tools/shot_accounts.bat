@echo off
rem Screenshots of the account center (demo mode, Dutch) -> docs\screenshots\accounts*.png
cd /d "%~dp0.."
where py >nul 2>&1 && (py -3 tools\screenshots.py wizard-networks --lang nl > tools\shot.log 2>&1) || (python tools\screenshots.py wizard-networks --lang nl > tools\shot.log 2>&1)
