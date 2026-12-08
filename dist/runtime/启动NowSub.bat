@echo off
chcp 65001 >nul
rem ============================================
rem  NowSub 启动脚本
rem  会同时打开「设置窗口」和「字幕浮窗」
rem  字幕浮窗上右键 = 内置菜单（设置/皮肤/翻译…）
rem  设置 → 本地模型 / 在线模型 里可选择：
rem    · 字幕翻译加速：CPU / 显卡（NLLB）
rem    · 语音识别加速：CPU / 显卡（CUDA）
rem ============================================
start "" "%~dp0NowSub.exe" --show-settings