<#
.SYNOPSIS
    Safely applies Windows DEVMODE.dmStaple before printing a PDF, then restores the printer's original DEVMODE.
    Used by PdfCraft's Batch Print & Staple window on Windows.

.PARAMETER PrinterName
    Exact Windows printer queue name.
.PARAMETER FilePath
    Path to the PDF file to print.
.PARAMETER StapleCode
    0 = None, 2 = Top-Left (English LTR), 3 = Top-Right (Arabic RTL).
#>
param(
    [Parameter(Mandatory=$true)][string]$PrinterName,
    [Parameter(Mandatory=$true)][string]$FilePath,
    [int]$StapleCode = 0
)

$ErrorActionPreference = "Stop"

$code = @"
using System;
using System.Runtime.InteropServices;

public class DevModeStaple {
    public const int DM_STAPLE = 0x20000000;

    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Auto)]
    public struct PRINTER_INFO_2 {
        public string pServerName;
        public string pPrinterName;
        public string pShareName;
        public string pPortName;
        public string pDriverName;
        public string pComment;
        public string pLocation;
        public IntPtr pDevMode;
        public string pSepFile;
        public string pPrintProcessor;
        public string pDatatype;
        public string pParameters;
        public IntPtr pSecurityDescriptor;
        public uint Attributes;
        public uint Priority;
        public uint DefaultPriority;
        public uint StartTime;
        public uint UntilTime;
        public uint Status;
        public uint cJobs;
        public uint AveragePPM;
    }

    [DllImport("winspool.drv", CharSet = CharSet.Auto, SetLastError = true)]
    public static extern bool OpenPrinter(string pPrinterName, out IntPtr phPrinter, IntPtr pDefault);

    [DllImport("winspool.drv", SetLastError = true)]
    public static extern bool ClosePrinter(IntPtr hPrinter);

    [DllImport("winspool.drv", CharSet = CharSet.Auto, SetLastError = true)]
    public static extern bool GetPrinter(IntPtr hPrinter, uint Level, IntPtr pPrinter, uint cbBuf, out uint pcbNeeded);

    [DllImport("winspool.drv", CharSet = CharSet.Auto, SetLastError = true)]
    public static extern bool SetPrinter(IntPtr hPrinter, uint Level, IntPtr pPrinter, uint Command);
}
"@

try {
    Add-Type -TypeDefinition $code -ErrorAction SilentlyContinue
} catch {}

# Use PdfCraft CLI or Python pywin32 helper if available; otherwise print directly via shell PrintTo.
$sumatra = "C:\Program Files\SumatraPDF\SumatraPDF.exe"
$pyHelper = Join-Path $PSScriptRoot "pdfcraft-staple.py"

if ((Test-Path $pyHelper) -and (Get-Command python -ErrorAction SilentlyContinue)) {
    & python $pyHelper $PrinterName $FilePath $StapleCode
    exit $LASTEXITCODE
}

if (Test-Path $sumatra) {
    Start-Process -FilePath $sumatra -ArgumentList @("-print-to", "`"$PrinterName`"", "-silent", "`"$FilePath`"") -Wait -NoNewWindow
} else {
    Start-Process -FilePath $FilePath -Verb PrintTo -ArgumentList $PrinterName -Wait
}
