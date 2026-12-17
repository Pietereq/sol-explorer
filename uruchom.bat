@echo off
REM Buduje i uruchamia Eksplorator (wersja release).
cd /d "%~dp0"
REM Dzialajacy Eksplorator (takze w tle, dla Win+E) blokuje plik programu.
taskkill /im eksplorator.exe /f >nul 2>&1
cargo build --release -p ek-app
if errorlevel 1 (
  pause
  exit /b 1
)
start "" "target\release\eksplorator.exe"
