@echo off
cd /d "%~dp0"
if not exist tinybat.exe (
  echo Put probe.bat in the same folder as tinybat.exe, then run it again.
  pause
  exit /b
)
start "" tinybat.exe --probe
