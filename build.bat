@echo off
setlocal
cd /d "%~dp0"

where cargo >nul 2>nul
if errorlevel 1 (
    if exist "%USERPROFILE%\.cargo\bin\cargo.exe" (
        set "PATH=%USERPROFILE%\.cargo\bin;%PATH%"
    )
)

where cargo >nul 2>nul
if errorlevel 1 (
    echo [ttywall] Rust/Cargo not found. Attempting install via winget...
    winget install --id Rustlang.Rustup -e --accept-source-agreements --accept-package-agreements
    if exist "%USERPROFILE%\.cargo\bin\cargo.exe" (
        set "PATH=%USERPROFILE%\.cargo\bin;%PATH%"
    )
)

where cargo >nul 2>nul
if errorlevel 1 (
    echo [ERROR] Cargo still not found. Install Rust from https://rustup.rs and re-run build.bat
    pause
    exit /b 1
)

echo [ttywall] Building single standalone ttywall.exe...
cargo build --release
if errorlevel 1 (
    echo [ERROR] Build failed. Make sure Visual Studio C++ Build Tools are installed.
    pause
    exit /b 1
)

copy /y "target\release\ttywall.exe" "ttywall.exe" >nul
echo [OK] Ready: %~dp0ttywall.exe
pause
