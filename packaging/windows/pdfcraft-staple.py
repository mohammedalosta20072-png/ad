"""Safely apply Windows DEVMODE.dmStaple for a single print job, then restore original DEVMODE."""
import os
import subprocess
import sys

DM_STAPLE = 0x20000000


def main() -> int:
    if len(sys.argv) < 4:
        print("Usage: pdfcraft-staple.py <printer_name> <pdf_path> <staple_code>", file=sys.stderr)
        return 2

    printer_name = sys.argv[1]
    pdf_path = sys.argv[2]
    staple_code = int(sys.argv[3])

    if not os.path.exists(pdf_path):
        print(f"File not found: {pdf_path}", file=sys.stderr)
        return 1

    import win32api
    import win32print

    original_devmode = None
    handle = None
    try:
        handle = win32print.OpenPrinter(printer_name)
        attrs = win32print.GetPrinter(handle, 2)
        original_devmode = win32api.GetPrinter(handle, 2)["pDevMode"]
        devmode = attrs["pDevMode"]
        if devmode and (devmode.dmFields & DM_STAPLE):
            devmode.dmStaple = staple_code
            attrs["pDevMode"] = devmode
            win32print.SetPrinter(handle, 2, attrs, 0)
    finally:
        if handle:
            win32print.ClosePrinter(handle)

    try:
        sumatra = r"C:\Program Files\SumatraPDF\SumatraPDF.exe"
        if os.path.exists(sumatra):
            subprocess.run(
                [sumatra, "-print-to", printer_name, "-silent", pdf_path],
                check=True,
                creationflags=subprocess.CREATE_NO_WINDOW,
            )
        else:
            win32api.ShellExecute(0, "printto", pdf_path, f'"{printer_name}"', ".", 0)
    finally:
        if original_devmode:
            handle = None
            try:
                handle = win32print.OpenPrinter(printer_name)
                attrs = win32print.GetPrinter(handle, 2)
                attrs["pDevMode"] = original_devmode
                win32print.SetPrinter(handle, 2, attrs, 0)
            except Exception:
                pass
            finally:
                if handle:
                    win32print.ClosePrinter(handle)

    return 0


if __name__ == "__main__":
    raise SystemExit(main())
