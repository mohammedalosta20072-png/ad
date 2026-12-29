<#
.SYNOPSIS
    Complete one-step Windows installer for Custom PdfCraft:
    - Finds or builds pdfcraft.exe (release)
    - Installs to %LOCALAPPDATA%\Programs\PdfCraft
    - Copies staple helpers (DEVMODE.dmStaple for Arabic/English)
    - Creates Desktop & Start Menu shortcuts
    - Registers PdfCraft as default .pdf app (WhatsApp + Chrome/Edge Downloads)
#>

$ErrorActionPreference = "Stop"

try {
    Write-Host "=====================================================" -ForegroundColor Cyan
    Write-Host "  Custom PdfCraft - Full Windows Installer" -ForegroundColor Cyan
    Write-Host "=====================================================" -ForegroundColor Cyan

    $ScriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
    # Locate repo root (either script is in repo root or packaging\windows)
    $RepoRoot = $ScriptDir
    if (-not (Test-Path (Join-Path $RepoRoot "Cargo.toml"))) {
        $MaybeRoot = Resolve-Path (Join-Path $ScriptDir "..\..") -ErrorAction SilentlyContinue
        if ($MaybeRoot -and (Test-Path (Join-Path $MaybeRoot.Path "Cargo.toml"))) {
            $RepoRoot = $MaybeRoot.Path
        }
    }

    $Dest = Join-Path $env:LOCALAPPDATA "Programs\PdfCraft"
    $ExeCandidate1 = Join-Path $ScriptDir "pdfcraft.exe"
    $ExeCandidate2 = Join-Path $RepoRoot "target\release\pdfcraft.exe"
    $BuiltExe = $null

    if (Test-Path $ExeCandidate1) {
        $BuiltExe = $ExeCandidate1
    } elseif (Test-Path $ExeCandidate2) {
        $BuiltExe = $ExeCandidate2
    } elseif (Test-Path (Join-Path $RepoRoot "Cargo.toml")) {
        Write-Host "[1/4] pdfcraft.exe not found yet - building from source..." -ForegroundColor Yellow

        if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
            Write-Host "Installing Rust (rustup)..." -ForegroundColor Yellow
            $RustupInit = Join-Path $env:TEMP "rustup-init.exe"
            Invoke-WebRequest -Uri "https://win.rustup.rs/x86_64" -OutFile $RustupInit
            Start-Process -FilePath $RustupInit -ArgumentList "-y" -Wait
            $env:Path = "$env:USERPROFILE\.cargo\bin;$env:Path"
        }

        if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
            throw "Rust/Cargo is still not available. Please restart PowerShell and run this script again."
        }

        Write-Host "Running: cargo build --release --bin pdfcraft (first build may take several minutes)..." -ForegroundColor Yellow
        Push-Location $RepoRoot
        try {
            & cargo build --release --bin pdfcraft
            if ($LASTEXITCODE -ne 0) {
                throw "Build failed. Make sure 'Desktop development with C++' (Visual Studio Build Tools) is installed."
            }
        } finally {
            Pop-Location
        }
        $BuiltExe = $ExeCandidate2
    } else {
        throw "Could not find pdfcraft.exe or Cargo.toml. Run this script inside the unzipped pdfcraft folder."
    }

    Write-Host "[2/4] Installing files to $Dest ..." -ForegroundColor Green
    New-Item -ItemType Directory -Force -Path $Dest | Out-Null
    Copy-Item -Path $BuiltExe -Destination (Join-Path $Dest "pdfcraft.exe") -Force

    foreach ($Helper in @("pdfcraft-staple.ps1", "pdfcraft-staple.py", "set-default-pdf.ps1")) {
        $SrcHelper1 = Join-Path $ScriptDir $Helper
        $SrcHelper2 = Join-Path $RepoRoot "packaging\windows\$Helper"
        if (Test-Path $SrcHelper1) {
            Copy-Item -Path $SrcHelper1 -Destination (Join-Path $Dest $Helper) -Force
        } elseif (Test-Path $SrcHelper2) {
            Copy-Item -Path $SrcHelper2 -Destination (Join-Path $Dest $Helper) -Force
        }
    }

    Write-Host "[3/4] Creating Desktop & Start Menu shortcuts..." -ForegroundColor Green
    $Wsh = New-Object -ComObject WScript.Shell
    $DesktopLnk = $Wsh.CreateShortcut((Join-Path ([Environment]::GetFolderPath("Desktop")) "PdfCraft.lnk"))
    $DesktopLnk.TargetPath = Join-Path $Dest "pdfcraft.exe"
    $DesktopLnk.WorkingDirectory = $Dest
    $DesktopLnk.Save()

    $StartMenuLnk = $Wsh.CreateShortcut((Join-Path ([Environment]::GetFolderPath("StartMenu")) "Programs\PdfCraft.lnk"))
    $StartMenuLnk.TargetPath = Join-Path $Dest "pdfcraft.exe"
    $StartMenuLnk.WorkingDirectory = $Dest
    $StartMenuLnk.Save()

    Write-Host "[4/4] Registering PdfCraft as default PDF viewer (WhatsApp + Chrome/Edge)..." -ForegroundColor Green
    $ExePath = Join-Path $Dest "pdfcraft.exe"

    $ProgId = "HKCU:\Software\Classes\PdfCraft.Document"
    New-Item -Path "$ProgId\DefaultIcon" -Force | Out-Null
    New-Item -Path "$ProgId\shell\open\command" -Force | Out-Null
    Set-ItemProperty -Path $ProgId -Name "(Default)" -Value "PDF Document (PdfCraft)"
    Set-ItemProperty -Path "$ProgId\DefaultIcon" -Name "(Default)" -Value "`"$ExePath`",-2"
    Set-ItemProperty -Path "$ProgId\shell\open\command" -Name "(Default)" -Value "`"$ExePath`" `"%1`""

    $PdfKey = "HKCU:\Software\Classes\.pdf\OpenWithProgids"
    New-Item -Path $PdfKey -Force | Out-Null
    New-ItemProperty -Path $PdfKey -Name "PdfCraft.Document" -Value ([byte[]]@()) -PropertyType Binary -Force | Out-Null

    $CapKey = "HKCU:\Software\PdfCraft\Capabilities"
    New-Item -Path "$CapKey\FileAssociations" -Force | Out-Null
    Set-ItemProperty -Path $CapKey -Name "ApplicationName" -Value "PdfCraft"
    Set-ItemProperty -Path $CapKey -Name "ApplicationDescription" -Value "PdfCraft PDF Reader & Batch Printer"
    Set-ItemProperty -Path "$CapKey\FileAssociations" -Name ".pdf" -Value "PdfCraft.Document"

    $RegApps = "HKCU:\Software\RegisteredApplications"
    New-Item -Path $RegApps -Force | Out-Null
    Set-ItemProperty -Path $RegApps -Name "PdfCraft" -Value "Software\PdfCraft\Capabilities"

    # Force Chrome & Edge to open PDFs externally in Windows default PDF app
    foreach ($Policy in @("HKCU:\Software\Policies\Google\Chrome", "HKCU:\Software\Policies\Microsoft\Edge")) {
        try {
            New-Item -Path $Policy -Force | Out-Null
            Set-ItemProperty -Path $Policy -Name "AlwaysOpenPdfExternally" -Value 1 -Type DWord
        } catch {
            Write-Warning "Could not set $Policy: $_"
        }
    }

    Write-Host ""
    Write-Host "Installation complete!" -ForegroundColor Green
    Write-Host "Choose 'PdfCraft' for .pdf in the Windows Default Apps window opening now." -ForegroundColor Cyan
    Start-Process "ms-settings:defaultapps"
} catch {
    Write-Host ""
    Write-Host "[ERROR] $($_.Exception.Message)" -ForegroundColor Red
}

Write-Host ""
Read-Host "Press Enter to exit"
