@echo off
setlocal
rem Clipboard Recorder Tauri release build (portable toolchain)
set ROOT=%~dp0
set BT=D:\AI²úÎï\toolss\.buildtools
set RUSTUP_HOME=%BT%\rust\rustup
set CARGO_HOME=%BT%\rust\cargo
set MSVC=D:\VS2022BuildTools\VC\Tools\MSVC\14.44.35207
set LIB=%MSVC%\lib\x64;%BT%\winsdk\c\um\x64;%BT%\winsdk\c\ucrt\x64
set RC=%BT%\sdkbt\bin\10.0.26100.0\x64\rc.exe
set PATH=%BT%\rust\cargo\bin;%MSVC%\bin\Hostx64\x64;%BT%\sdkbt\bin\10.0.26100.0\x64;%PATH%

cd /d "%ROOT%src-tauri"
cargo build --release
if errorlevel 1 exit /b 1

call "%ROOT%post_build.bat"
if errorlevel 1 exit /b 1
echo Done.
