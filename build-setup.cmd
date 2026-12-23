@echo off
rem Builds BedRock and the one setup file for other people: target\release\BedRock-Setup.exe
rem Needs Rust and the C++ build tools of Visual Studio. Close BedRock and the AI tools first.
cd /d "%~dp0"
set "VSWHERE=%ProgramFiles(x86)%\Microsoft Visual Studio\Installer\vswhere.exe"
for /f "usebackq delims=" %%i in (`"%VSWHERE%" -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath`) do set "VS=%%i"
if not defined VS set "VS=%ProgramFiles(x86)%\Microsoft Visual Studio\2022\BuildTools"
if not exist "%VS%\VC\Auxiliary\Build\vcvars64.bat" echo The C++ build tools of Visual Studio were not found. & exit /b 1
call "%VS%\VC\Auxiliary\Build\vcvars64.bat" >nul || exit /b 1
rem Keeps the name of the Windows user out of the programs.
set RUSTFLAGS=-Ctarget-feature=+crt-static -Clink-arg=/DEPENDENTLOADFLAG:0x800 --remap-path-prefix=%USERPROFILE%\.cargo=cargo --remap-path-prefix=%CD%=bedrock
cargo build --release -j 4 -p bedrock -p bedrock-cloud -p bedrock-mcp || exit /b 1
set BEDROCK_PROGRAMS=%CD%\target\release
cargo build --release -j 4 -p bedrock-setup || exit /b 1
echo Done: %CD%\target\release\BedRock-Setup.exe
