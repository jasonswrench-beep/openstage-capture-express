@echo off
setlocal
chcp 65001 >nul
title OpenStage Capture Express - make the signed installer
cd /d "%~dp0"

echo.
echo ============================================================
echo   OpenStage Capture Express: make the SIGNED installer
echo ============================================================
echo.
echo This does what MAKE EXPRESS INSTALLER.bat does, and signs the
echo program, the uninstaller and the setup file (each with a
echo timestamp). The setup file goes in its own folder inside dist,
echo named after the release in installer\release.txt, so nothing
echo from an earlier release is touched or replaced.
echo.
echo Signing is the owner's step. Start this yourself, at the keyboard:
echo before anything is built or signed it asks you to type the
echo release label, and it refuses unless everything is committed and
echo the commit is tagged with the release.
echo.

rem Check that signing can work BEFORE the program is built, so a missing sign-in costs seconds and not minutes.
where python >nul 2>nul
if errorlevel 1 goto no_python
python "%~dp0tools\sign_windows.py" --ready
if errorlevel 1 goto not_ready

rem The release: its label, and the commit it must be built from (committed, and tagged v plus the label).
set "LABEL="
set /p LABEL=<"%~dp0installer\release.txt"
if not defined LABEL goto no_label
where git >nul 2>nul
if errorlevel 1 goto no_git
set "DIRTY="
for /f "delims=" %%S in ('git status --porcelain 2^>nul') do set "DIRTY=1"
if defined DIRTY goto not_committed
set "TAG="
for /f "delims=" %%T in ('git describe --exact-match --tags HEAD 2^>nul') do set "TAG=%%T"
set "TAGGED="
if "%TAG%"=="v%LABEL%" set "TAGGED=1"
if not defined TAGGED goto not_tagged
set "COMMIT="
for /f "delims=" %%C in ('git rev-parse --short HEAD 2^>nul') do set "COMMIT=%%C"

echo.
echo Release %LABEL%, built from commit %COMMIT%, tag %TAG%.
echo The setup file will be in dist\%LABEL%
echo.
rem Only a typed label goes on: anything else, or no input at all, stops here and nothing is built or signed.
set "TYPED="
set /p TYPED=Type the release label (%LABEL%) to build and sign it, or press Enter to stop:
set "CONFIRMED="
if "%TYPED%"=="%LABEL%" set "CONFIRMED=1"
if not defined CONFIRMED goto not_confirmed

set "EXPRESS_OUTDIR=%~dp0dist\%LABEL%"
call "%~dp0MAKE EXPRESS INSTALLER.bat" sign
echo.
echo When you have finished signing, end the sign-in: open a Command
echo Prompt and type  az logout
goto done

:no_python
echo ------------------------------------------------------------
echo   Signing needs Python, and it was not found.
echo ------------------------------------------------------------
echo.
echo Python is free (https://www.python.org/downloads/). Install it,
echo then try again.
goto stop

:not_ready
echo.
echo ------------------------------------------------------------
echo   Signing cannot start yet, so nothing was built.
echo ------------------------------------------------------------
echo.
echo The lines above say what is missing. If the sign-in has run out,
echo open a Command Prompt, type  az login  and sign in, then
echo double-click this file again. docs\installer.md (Signing) has
echo the whole list.
goto stop

:no_label
echo ------------------------------------------------------------
echo   installer\release.txt has no release label, so nothing was
echo   built or signed.
echo ------------------------------------------------------------
goto stop

:no_git
echo ------------------------------------------------------------
echo   Git was not found, so this cannot tell which commit the
echo   program would be built from. Nothing was built or signed.
echo ------------------------------------------------------------
goto stop

:not_committed
echo.
echo ------------------------------------------------------------
echo   Not signing: some changes are not committed yet.
echo ------------------------------------------------------------
echo.
echo Commit everything (git status must show nothing), tag that
echo commit v%LABEL%, then run this again. A release is built from
echo the tagged commit, so its tag names the exact source.
goto stop

:not_tagged
echo.
echo ------------------------------------------------------------
echo   Not signing: this commit is not tagged v%LABEL%.
echo ------------------------------------------------------------
echo.
echo Tag the commit you are on (git tag v%LABEL%), or check out the
echo tagged commit, then run this again. A release is built from
echo the tagged commit, so its tag names the exact source.
goto stop

:not_confirmed
echo.
echo ------------------------------------------------------------
echo   The label was not typed, so nothing was built or signed.
echo ------------------------------------------------------------
goto stop

:stop
echo.
pause

:done
endlocal
