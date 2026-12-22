@echo off
setlocal DisableDelayedExpansion
if "%~1"=="" goto usage
if not "%~3"=="" goto usage
if not "%~2"=="" if /i not "%~2"=="--no-browser" goto usage
if not exist "%~dp0foliodelta.exe" goto nobin
echo FolioDelta offline reader. Keep this window open. Ctrl+C stops the reader.
if /i "%~2"=="--no-browser" goto headless
"%~dp0foliodelta.exe" open-zim "%~f1" --open
exit /b %errorlevel%
:headless
"%~dp0foliodelta.exe" open-zim "%~f1"
exit /b %errorlevel%
:usage
echo Drag one .zim file onto this launcher or use:
echo open-zim-windows.cmd "C:\Books\My archive.zim" [--no-browser]
exit /b 2
:nobin
echo Missing foliodelta.exe. Extract the complete Windows package first.
exit /b 1
