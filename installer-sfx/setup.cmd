@echo off
chcp 65001 >nul
title NowSub 安装程序
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0install.ps1"
exit /b %errorlevel%
