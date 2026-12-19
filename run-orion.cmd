@echo off
title Orion OS launcher
powershell.exe -NoProfile -ExecutionPolicy Bypass -File "%~dp0run-orion.ps1" %*
echo.
pause
