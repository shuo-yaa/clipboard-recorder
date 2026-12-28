@echo off
rem Copy built exe to ..\dist\ with the Chinese product name.
rem ASCII-only on purpose so any codepage works.
setlocal
set SRC=%~dp0src-tauri\target\release\clipboard-recorder.exe
if not exist "%SRC%" (
  echo Missing %SRC%
  exit /b 1
)
if not exist "%~dp0..\dist" mkdir "%~dp0..\dist"
copy /Y "%SRC%" "%~dp0..\dist\¼ôÇÐ°å¼ÇÂ¼Æ÷.exe" >nul
if errorlevel 1 exit /b 1
echo copied to dist
