@echo off
title MoliCompressor
cd /d "%~dp0"

where cargo >nul 2>nul
if errorlevel 1 (
    echo ERRORE: Rust non e' installato. Installa rustup da https://rustup.rs e riprova.
    pause
    exit /b 1
)

set EXE=src-tauri\target\debug\molicompressor.exe
if not exist "%EXE%" set EXE=src-tauri\target\x86_64-pc-windows-gnu\debug\molicompressor.exe

if not exist "%EXE%" (
    echo Compilazione in corso ^(la prima volta richiede qualche minuto^)...
    pushd src-tauri
    rem Senza Visual Studio il linker MSVC non c'e': si compila con la toolchain GNU,
    rem che e' quella installata qui. Su Linux vale il default.
    if not defined RUSTUP_TOOLCHAIN set RUSTUP_TOOLCHAIN=stable-x86_64-pc-windows-gnu
    cargo build
    popd
    set EXE=src-tauri\target\debug\molicompressor.exe
    if not exist "%EXE%" set EXE=src-tauri\target\x86_64-pc-windows-gnu\debug\molicompressor.exe
    if not exist "%EXE%" (
        echo.
        echo ERRORE durante la compilazione.
        pause
        exit /b 1
    )
)

start "" "%EXE%"
