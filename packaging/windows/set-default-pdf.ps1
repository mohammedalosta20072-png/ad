<#
.SYNOPSIS
    Registers PdfCraft as a PDF handler on Windows so clicking a PDF in WhatsApp Desktop opens it in PdfCraft.
#>
param(
    [string]$ExePath = (Join-Path $PSScriptRoot "pdfcraft.exe")
)

if (-not (Test-Path $ExePath)) {
    Write-Error "pdfcraft.exe not found at: $ExePath"
    exit 1
}

$exe = (Resolve-Path $ExePath).Path

# Register ProgID for current user (no Admin required)
$progId = "HKCU:\Software\Classes\PdfCraft.Document"
New-Item -Path "$progId\DefaultIcon" -Force | Out-Null
New-Item -Path "$progId\shell\open\command" -Force | Out-Null
Set-ItemProperty -Path $progId -Name "(Default)" -Value "PDF Document (PdfCraft)"
Set-ItemProperty -Path "$progId\DefaultIcon" -Name "(Default)" -Value "`"$exe`",-2"
Set-ItemProperty -Path "$progId\shell\open\command" -Name "(Default)" -Value "`"$exe`" `"%1`""

# Add to OpenWithProgids for .pdf
$pdfKey = "HKCU:\Software\Classes\.pdf\OpenWithProgids"
New-Item -Path $pdfKey -Force | Out-Null
New-ItemProperty -Path $pdfKey -Name "PdfCraft.Document" -Value ([byte[]]@()) -PropertyType Binary -Force | Out-Null

# Register under RegisteredApplications so it appears in Windows Settings -> Default apps
$capKey = "HKCU:\Software\PdfCraft\Capabilities"
New-Item -Path "$capKey\FileAssociations" -Force | Out-Null
Set-ItemProperty -Path $capKey -Name "ApplicationName" -Value "PdfCraft"
Set-ItemProperty -Path $capKey -Name "ApplicationDescription" -Value "PdfCraft PDF Reader & Batch Printer"
Set-ItemProperty -Path "$capKey\FileAssociations" -Name ".pdf" -Value "PdfCraft.Document"

$regApps = "HKCU:\Software\RegisteredApplications"
New-Item -Path $regApps -Force | Out-Null
Set-ItemProperty -Path $regApps -Name "PdfCraft" -Value "Software\PdfCraft\Capabilities"

# Force Chrome and Edge to download/open PDFs externally in Windows default PDF app (PdfCraft)
foreach ($policy in @("HKCU:\Software\Policies\Google\Chrome", "HKCU:\Software\Policies\Microsoft\Edge")) {
    try {
        New-Item -Path $policy -Force | Out-Null
        Set-ItemProperty -Path $policy -Name "AlwaysOpenPdfExternally" -Value 1 -Type DWord
        Write-Host "Configured external PDF opening for: $policy" -ForegroundColor Green
    } catch {
        Write-Warning "Could not set policy $policy (may require admin or group policy): $_"
    }
}

Write-Host "PdfCraft registered for .pdf files." -ForegroundColor Green
Write-Host "Opening Windows Default Apps - choose PdfCraft for .pdf so WhatsApp and Chrome Downloads open PDFs directly in PdfCraft." -ForegroundColor Cyan
Start-Process "ms-settings:defaultapps"
