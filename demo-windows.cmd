@echo off
setlocal
cd /d "%~dp0"
if not exist "foliodelta.exe" goto nobin
set "STATE=%TEMP%\foliodelta-demo-%RANDOM%-%RANDOM%-%RANDOM%"
if exist "%STATE%\" goto failed
mkdir "%STATE%" || goto failed
echo FolioDelta - offline demo. Keep this window open while reading.
echo 1/4: Opening the original ZIM. Nothing is uploaded.
"foliodelta.exe" init "fixtures\base.zim" "%STATE%" || goto failed
echo 2/4: Applying update 1.
set /p HASH1=<"demo\edition-1.sha256"
"foliodelta.exe" apply "%STATE%" "demo\edition-1.fdp" "%HASH1%" || goto failed
echo 3/4: Applying update 2.
set /p HASH2=<"demo\edition-2.sha256"
"foliodelta.exe" apply "%STATE%" "demo\edition-2.fdp" "%HASH2%" || goto failed
echo 4/4: Building the tiny demo search index.
"foliodelta.exe" index "%STATE%"
if errorlevel 1 echo Index unavailable. Linear search still works.
echo Starting a local reader. Ctrl+C stops it.
"foliodelta.exe" serve "%STATE%" 0 --open
if errorlevel 1 goto failed
exit /b 0
:nobin
echo Missing foliodelta.exe. Use the Windows package, or build with cargo.
pause
exit /b 1
:failed
echo The demo could not start. See the line above. Your original archive was not changed.
pause
exit /b 1
