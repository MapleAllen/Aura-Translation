#Requires -Version 7.2
# Invoked by stage4.ps1 for an in-memory preview only. Never capture the desktop.
param(
    [Parameter(Mandatory)][Diagnostics.Process]$Child,
    [Parameter(Mandatory)][string]$Directory
)
$ErrorActionPreference='Stop'
if ($Child.StartInfo.ArgumentList[0] -cne '--center-preview' -or
    $Child.Path -ne (Join-Path $Directory 'aura-desktop.exe')) { throw 'Expected the preview child.' }
Add-Type -AssemblyName System.Drawing
if (!('AuraPreviewCapture' -as [type])) {
    Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class AuraPreviewCapture {
    [StructLayout(LayoutKind.Sequential)] public struct Rect { public int left,top,right,bottom; }
    [DllImport("user32")] public static extern uint GetWindowThreadProcessId(IntPtr h, out int pid);
    [DllImport("user32")] public static extern bool GetClientRect(IntPtr h, out Rect r);
    [DllImport("user32")] public static extern uint GetDpiForWindow(IntPtr h);
    [DllImport("user32")] public static extern bool PrintWindow(IntPtr h,IntPtr dc,uint flags);
    [DllImport("user32")] public static extern bool PostMessageW(IntPtr h,int m,IntPtr w,IntPtr l);
}
'@
}
$null=$Child.WaitForExit(450)
$Child.Refresh()
$hwnd=$Child.MainWindowHandle
function Assert-Preview {
    $owner=0
    if (!$hwnd -or $Child.HasExited -or
        ![AuraPreviewCapture]::GetWindowThreadProcessId($hwnd,[ref]$owner) -or
        $owner -ne $Child.Id -or $Child.MainWindowTitle -cne 'Aura Translation · Preview') {
        throw 'The preview window is unavailable.'
    }
}
Assert-Preview
$rect=[AuraPreviewCapture+Rect]::new()
if (![AuraPreviewCapture]::GetClientRect($hwnd,[ref]$rect)) { throw 'Missing client area.' }
$scale=[AuraPreviewCapture]::GetDpiForWindow($hwnd)/96
$pages='overview','profiles','apps','history','settings'
foreach ($index in 0..4) {
    $x=[int](36*$scale)
    $y=[int]($rect.bottom/2+($index-2)*62*$scale)
    foreach ($msg in 0x200,0x201,0x202) {
        Assert-Preview
        if (![AuraPreviewCapture]::PostMessageW($hwnd,$msg,[int]($msg -eq 0x201),($y -shl 16)+$x)) {
            throw 'Page selection failed.'
        }
        $null=$Child.WaitForExit(35)
    }
    $null=$Child.WaitForExit(350)
    Assert-Preview
    $bitmap=[Drawing.Bitmap]::new($rect.right,$rect.bottom)
    try {
        $graphics=[Drawing.Graphics]::FromImage($bitmap)
        $dc=$graphics.GetHdc()
        try {
            if (![AuraPreviewCapture]::PrintWindow($hwnd,$dc,3)) { throw 'Preview capture failed.' }
        } finally { $graphics.ReleaseHdc($dc); $graphics.Dispose() }
        if ($bitmap.GetPixel([int]$scale,$y).ToArgb() -ne [Drawing.Color]::FromArgb(255,40,128,240).ToArgb()) {
            throw "Unexpected page: $($pages[$index])"
        }
        $bitmap.Save((Join-Path $Directory "$($pages[$index]).png"),[Drawing.Imaging.ImageFormat]::Png)
    } finally { $bitmap.Dispose() }
}
Assert-Preview
$null=[AuraPreviewCapture]::PostMessageW($hwnd,0x10,0,0)
if (!$Child.WaitForExit(5000) -or $Child.ExitCode) { throw 'Preview did not close normally.' }
