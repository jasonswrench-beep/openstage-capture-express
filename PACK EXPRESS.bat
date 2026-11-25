@echo off
setlocal
chcp 65001 >nul
title OpenStage Capture Express - make the portable zip
cd /d "%~dp0"

echo.
echo ============================================================
echo   OpenStage Capture Express: make the portable zip
echo ============================================================
echo.
echo This builds the program and puts it, with its licence and a short
echo guide, in a folder and a zip inside the folder dist. Nothing there
echo is ever replaced. A full log is saved here as pack-log.txt.
echo.

call "%~dp0rust-setup.bat"
if errorlevel 1 goto no_rust

rem A signed release is built from a tagged commit with nothing uncommitted: checked here, before the build, and again before
rem anything is signed (tools\check-release-commit.ps1; it signs nothing).
set "SIGNARG="
if /i "%~1"=="sign" set "SIGNARG=-Sign"
if not defined SIGNARG goto release_ok
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0tools\check-release-commit.ps1"
if errorlevel 1 goto not_releasable
:release_ok

echo Building the program. Please wait...
if exist "pack-log.txt" del "pack-log.txt"
rem A release keeps this computer's folder names out of the program, and knows which release it is: see tools\release-flags.ps1.
for /f "usebackq delims=" %%F in (`powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0tools\release-flags.ps1"`) do set "CARGO_ENCODED_RUSTFLAGS=%%F"
set /p OPENSTAGE_RELEASE=<"%~dp0installer\release.txt"
call "%~dp0cargo-run.bat" "pack-log.txt" build --release --locked -p openstage-express-app
if errorlevel 1 goto failed

echo.
rem PACK EXPRESS.bat sign signs the program in the zip (tools\sign_windows.py says what signing needs).
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0tools\pack.ps1" -OutDir "%~dp0dist" %SIGNARG% >> "%~dp0pack-log.txt" 2>&1
set "RESULT=%ERRORLEVEL%"
type "%~dp0pack-log.txt" | findstr /i /c:"Made the folder" /c:"and the zip" /c:"already in" /c:"is missing"
if not "%RESULT%"=="0" goto failed

echo.
echo ------------------------------------------------------------
echo   Done. The zip is in the folder dist.
echo ------------------------------------------------------------
if not defined EXPRESS_NO_OPEN start "" "%~dp0dist"
goto done

:not_releasable
echo.
echo ------------------------------------------------------------
echo   Nothing was built or signed: this is not a release commit.
echo ------------------------------------------------------------
echo.
echo The lines above say why. Commit everything, and tag that commit
echo v plus the release label in installer\release.txt, then try again.
goto done

:no_rust
echo ------------------------------------------------------------
echo   Rust is not installed on this computer yet.
echo ------------------------------------------------------------
echo.
echo Please double-click BUILD EXPRESS.bat first. It explains how to
echo install Rust, which is free.
goto done

:failed
echo.
echo ------------------------------------------------------------
echo   The zip was NOT made.
echo ------------------------------------------------------------
echo.
echo Please send me the file pack-log.txt from this folder. The last
echo lines are shown below.
echo.
powershell -NoProfile -Command "if (Test-Path -LiteralPath 'pack-log.txt') { Get-Content -LiteralPath 'pack-log.txt' -Tail 25 }"

:done
echo.
pause
endlocal
