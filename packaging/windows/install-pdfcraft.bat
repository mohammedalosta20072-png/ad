@echo off
chcp 65001 >nul
echo ===================================================
echo   PdfCraft Installer (Reader + Batch Print/Staple)
echo ===================================================

set "SRC=%~dp0"
set "DEST=%LOCALAPPDATA%\Programs\PdfCraft"

if not exist "%SRC%pdfcraft.exe" (
    echo [ERROR] pdfcraft.exe not found next to this installer.
    pause
    exit /b 1
)

echo [1/3] Installing files to %DEST% ...
if not exist "%DEST%" mkdir "%DEST%"
copy /Y "%SRC%pdfcraft.exe" "%DEST%\pdfcraft.exe" >nul
if exist "%SRC%pdfcraft-staple.ps1" copy /Y "%SRC%pdfcraft-staple.ps1" "%DEST%\pdfcraft-staple.ps1" >nul
if exist "%SRC%pdfcraft-staple.py" copy /Y "%SRC%pdfcraft-staple.py" "%DEST%\pdfcraft-staple.py" >nul
if exist "%SRC%set-default-pdf.ps1" copy /Y "%SRC%set-default-pdf.ps1" "%DEST%\set-default-pdf.ps1" >nul

echo [2/3] Creating Desktop and Start Menu shortcuts ...
powershell -NoProfile -ExecutionPolicy Bypass -Command "$ws = New-Object -ComObject WScript.Shell; $s = $ws.CreateShortcut([Environment]::GetFolderPath('Desktop') + '\PdfCraft.lnk'); $s.TargetPath = '%DEST%\pdfcraft.exe'; $s.WorkingDirectory = '%DEST%'; $s.Save(); $sm = $ws.CreateShortcut([Environment]::GetFolderPath('StartMenu') + '\Programs\PdfCraft.lnk'); $sm.TargetPath = '%DEST%\pdfcraft.exe'; $sm.WorkingDirectory = '%DEST%'; $sm.Save()"

echo [3/3] Setting PdfCraft as default PDF reader (WhatsApp + Chrome Downloads) ...
powershell -NoProfile -ExecutionPolicy Bypass -File "%DEST%\set-default-pdf.ps1" -ExePath "%DEST%\pdfcraft.exe"

echo.
echo Done! Choose "PdfCraft" in the Default Apps window that just opened.
pause
