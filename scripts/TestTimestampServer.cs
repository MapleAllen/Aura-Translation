// One loopback RFC 3161 response per disposable SignTool invocation. No external
// service, persistent certificates, or Windows trust-store changes.
using System;
using System.Formats.Asn1;
using System.IO;
using System.Net;
using System.Net.Sockets;
using System.Security.Cryptography;
using System.Security.Cryptography.Pkcs;
using System.Security.Cryptography.X509Certificates;
using System.Text;
using System.Threading.Tasks;

public sealed class TestTimestampServer : IDisposable
{
    private readonly TcpListener listener = new TcpListener(IPAddress.Loopback, 0);
    public string Url { get; }
    public Task Completion { get; }

    public TestTimestampServer(X509Certificate2 certificate)
    {
        listener.Start(1);
        Url = $"http://127.0.0.1:{((IPEndPoint)listener.LocalEndpoint).Port}/{Guid.NewGuid():N}";
        Completion = Respond(certificate);
    }

    private async Task Respond(X509Certificate2 certificate)
    {
        using var client = await listener.AcceptTcpClientAsync().ConfigureAwait(false);
        client.ReceiveTimeout = client.SendTimeout = 10000;
        using var stream = client.GetStream();
        var header = new StringBuilder();
        while (header.Length < 16384)
        {
            int ch = stream.ReadByte();
            if (ch < 0) throw new EndOfStreamException();
            header.Append((char)ch);
            if (ch == '\n' && header.ToString().EndsWith("\r\n\r\n")) break;
        }
        var lines = header.ToString().Split("\r\n");
        if (!lines[0].StartsWith("POST " + new Uri(Url).AbsolutePath + " HTTP/"))
            throw new InvalidDataException("Unexpected timestamp request.");
        int length = 0;
        foreach (var line in lines)
        {
            if (line.StartsWith("Content-Length:", StringComparison.OrdinalIgnoreCase))
                length = int.Parse(line.Substring("Content-Length:".Length).Trim());
            if (line.Equals("Expect: 100-continue", StringComparison.OrdinalIgnoreCase))
                stream.Write(Encoding.ASCII.GetBytes("HTTP/1.1 100 Continue\r\n\r\n"));
        }
        if (length < 1 || length > 4096) throw new InvalidDataException("Invalid query length.");
        var query = new BinaryReader(stream).ReadBytes(length);
        var reply = Timestamp(query, certificate);
        stream.Write(Encoding.ASCII.GetBytes("HTTP/1.1 200 OK\r\nContent-Type: application/timestamp-reply\r\n" +
            $"Content-Length: {reply.Length}\r\nConnection: close\r\n\r\n"));
        stream.Write(reply);
    }

    private static byte[] Timestamp(byte[] bytes, X509Certificate2 certificate)
    {
        if (!Rfc3161TimestampRequest.TryDecode(bytes, out var request, out int read) || read != bytes.Length ||
            request.HashAlgorithmId.Value != "2.16.840.1.101.3.4.2.1")
            throw new InvalidDataException("Expected an RFC 3161 SHA-256 request.");
        var serial = RandomNumberGenerator.GetBytes(16);
        serial[0] = 1; // A positive, minimally encoded ASN.1 INTEGER.
        var info = new Rfc3161TimestampTokenInfo(new Oid("1.3.6.1.4.1.32473.1"), request.HashAlgorithmId,
            request.GetMessageHash(), serial, DateTimeOffset.UtcNow, nonce: request.GetNonce());
        var cms = new SignedCms(new ContentInfo(new Oid("1.2.840.113549.1.9.16.1.4"), info.Encode()));
        var signer = new CmsSigner(certificate) { IncludeOption = X509IncludeOption.EndCertOnly };
        var attr = new AsnWriter(AsnEncodingRules.DER);
        using (attr.PushSequence()) // SigningCertificateV2
        using (attr.PushSequence()) // certs
        using (attr.PushSequence()) // ESSCertIDv2
            attr.WriteOctetString(certificate.GetCertHash(HashAlgorithmName.SHA256));
        signer.SignedAttributes.Add(new AsnEncodedData(new Oid("1.2.840.113549.1.9.16.2.47"), attr.Encode()));
        cms.ComputeSignature(signer);
        var response = new AsnWriter(AsnEncodingRules.DER);
        using (response.PushSequence())
        {
            using (response.PushSequence()) response.WriteInteger(0);
            response.WriteEncodedValue(cms.Encode());
        }
        return response.Encode();
    }

    public void Dispose() => listener.Stop();
}
