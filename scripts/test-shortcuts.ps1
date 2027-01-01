#Requires -Version 7.2
# Shared by the disposable Windows installer and companion smoke tests.
param([Parameter(Mandatory)][ValidateSet('Free','Registered')][string]$Expected)
$ErrorActionPreference = 'Stop'
if (!('AuraShortcutProbe' -as [type])) {
    Add-Type -TypeDefinition @'
using System;
using System.ComponentModel;
using System.Runtime.InteropServices;
public static class AuraShortcutProbe {
    [DllImport("user32", SetLastError = true)]
    static extern bool RegisterHotKey(IntPtr window, int id, uint mods, uint key);
    [DllImport("user32", SetLastError = true)]
    static extern bool UnregisterHotKey(IntPtr window, int id);
    public static bool Taken(uint key) {
        const int id = 27851;
        const uint ctrlAltShift = 7;
        if (!RegisterHotKey(IntPtr.Zero, id, ctrlAltShift, key)) {
            int error = Marshal.GetLastWin32Error();
            if (error == 1409) return true; // ERROR_HOTKEY_ALREADY_REGISTERED
            throw new Win32Exception(error);
        }
        if (!UnregisterHotKey(IntPtr.Zero, id)) throw new Win32Exception();
        return false;
    }
}
'@
}
# Probe only these two chords; never synthesize a keypress or release any
# registration other than one acquired by the probe itself.
foreach ($n in 9, 10) {
    if ([AuraShortcutProbe]::Taken(0x70 + $n - 1) -ne ($Expected -eq 'Registered')) {
        throw "Expected Ctrl+Alt+Shift+F$n to be $Expected."
    }
}
