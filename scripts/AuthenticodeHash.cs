// Obtain Windows' SHA-256 image digest for the particular file, excluding
// the mutable PE checksum, certificate directory and appended signature.
using System;
using System.ComponentModel;
using System.IO;
using System.Runtime.InteropServices;
public static class AuthenticodeHash {
    [DllImport("wintrust.dll", SetLastError = true, CharSet = CharSet.Unicode, ExactSpelling = true)]
    static extern bool CryptCATAdminAcquireContext2(out IntPtr ctx, IntPtr subsystem, string algorithm, IntPtr policy, uint flags);
    [DllImport("wintrust.dll", SetLastError = true)]
    static extern bool CryptCATAdminCalcHashFromFileHandle2(IntPtr ctx, Microsoft.Win32.SafeHandles.SafeFileHandle file, ref uint count, [Out] byte[] hash, uint flags);
    [DllImport("wintrust.dll")]
    static extern bool CryptCATAdminReleaseContext(IntPtr ctx, uint flags);
    public static byte[] Compute(string path) {
        if (!CryptCATAdminAcquireContext2(out IntPtr context, IntPtr.Zero, "SHA256", IntPtr.Zero, 0))
            throw new Win32Exception();
        try {
            using var file = File.OpenRead(path);
            uint length = 32;
            var hash = new byte[length];
            if (!CryptCATAdminCalcHashFromFileHandle2(context, file.SafeFileHandle, ref length, hash, 0) || length != 32)
                throw new Win32Exception();
            return hash;
        } finally { CryptCATAdminReleaseContext(context, 0); }
    }
}
