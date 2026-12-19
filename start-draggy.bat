@echo off
title DRAGGY Launcher
cd /d "%~dp0"
if exist "target\release\draggy-client.exe" (
    start "" "target\release\draggy-client.exe"
) else if exist "target\debug\draggy-client.exe" (
    start "" "target\debug\draggy-client.exe"
) else (
    echo [DRAGGY] Binary not found. Run: cargo build -p draggy-client --features tauri/custom-protocol
    pause
)
