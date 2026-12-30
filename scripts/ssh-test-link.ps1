Add-Type -TypeDefinition @'
using System;
using System.IO;
using System.Net.Sockets;
using System.Threading;
using System.Threading.Tasks;

public sealed class SshTestLink : IDisposable {
    readonly TcpClient client, server;
    int disposed, uploadBytesLeft;
    long discardedBytes;
    volatile bool silent, serverHeld;
    TaskCompletionSource<bool> replyGate;
    volatile bool holdingReply;
    int passReplies;

    public SshTestLink(TcpClient client, TcpClient server) {
        this.client = client;
        this.server = server;
        Completion = Task.WhenAll(Forward(client.GetStream(), server.GetStream(), true),
            Forward(server.GetStream(), client.GetStream(), false));
    }

    public Task Completion { get; private set; }
    public long DiscardedBytes { get { return Interlocked.Read(ref discardedBytes); } }
    public volatile int PacketDelayMs;
    public void CutUploadAfter(int bytes) { Interlocked.Exchange(ref uploadBytesLeft, bytes); }
    public void StopForwarding() { silent = true; }
    // Simulate a lost network path: only the local endpoint observes a disconnect.
    public void DropLocalClient() {
        serverHeld = true;
        silent = true;
        client.Client.Shutdown(SocketShutdown.Both);
    }
    public bool HoldingReply { get { return holdingReply; } }
    public void HoldReplies() { HoldReplies(0); }
    public void HoldReplies(int pass) {
        passReplies = pass;
        holdingReply = false;
        Volatile.Write(ref replyGate, new TaskCompletionSource<bool>(TaskCreationOptions.RunContinuationsAsynchronously));
    }
    public void ResumeReplies() {
        var gate = Interlocked.Exchange(ref replyGate, null);
        if (gate != null) gate.TrySetResult(true);
    }

    async Task Forward(Stream input, Stream output, bool upload) {
        byte[] buffer = new byte[16384];
        try {
            int count;
            while ((count = await input.ReadAsync(buffer, 0, buffer.Length).ConfigureAwait(false)) != 0) {
                if (silent) {
                    Interlocked.Add(ref discardedBytes, count);
                    continue;
                }
                var gate = upload ? null : Volatile.Read(ref replyGate);
                if (gate != null && passReplies-- == 0) {
                    holdingReply = true;
                    await gate.Task.ConfigureAwait(false);
                }
                var delay = PacketDelayMs;
                if (delay > 0) await Task.Delay(delay).ConfigureAwait(false);
                await output.WriteAsync(buffer, 0, count).ConfigureAwait(false);
                if (upload && Volatile.Read(ref uploadBytesLeft) > 0 &&
                    Interlocked.Add(ref uploadBytesLeft, -count) <= 0) break;
            }
        } catch (IOException) {
            // The test deliberately resets live streams.
        } catch (ObjectDisposedException) {
            // The pump in the other direction already closed the link.
        } finally { if (!serverHeld) Dispose(); }
    }

    public void Dispose() {
        if (Interlocked.Exchange(ref disposed, 1) != 0) return;
        ResumeReplies();
        client.Client.LingerState = new LingerOption(true, 0);
        client.Close();
        server.Close();
    }
}
'@

function Accept-TestClient {
    $accept = $listener.AcceptTcpClientAsync()
    $null = Wait-For { $accept.IsCompleted } 'client opening a new SSH connection'
    $accept.GetAwaiter().GetResult()
}

function Accept-TestLink {
    $client = Accept-TestClient
    $server = [Net.Sockets.TcpClient]::new()
    try {
        $server.Connect($fixture.host, [int]$fixture.port)
        [SshTestLink]::new($client, $server)
    } catch {
        $client.Dispose()
        $server.Dispose()
        throw
    }
}
