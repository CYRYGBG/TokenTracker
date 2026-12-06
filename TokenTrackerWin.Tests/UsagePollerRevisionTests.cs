using System.Collections.Concurrent;
using System.Net;
using System.Net.Sockets;
using System.Text;
using System.Text.Json;
using Xunit;

namespace TokenTrackerWin.Tests;

/// <summary>
/// The tray shows "today" from its own one-minute poll while the dashboard beside it
/// re-reads as soon as the server's usage fingerprint moves, so during a busy
/// session the two could disagree for most of a minute. The poller now checks the
/// stat-only fingerprint inside its wait and re-reads as soon as it differs from the
/// one its published figures were read under. These drive the real
/// <see cref="UsagePoller"/> against a loopback server whose fingerprint the test
/// moves.
/// </summary>
public sealed class UsagePollerRevisionTests
{
    private const string SummaryPath = "/functions/tokentracker-usage-summary";
    private const string RevisionPath = "/functions/tokentracker-usage-revision";

    /// <summary>
    /// A loopback HTTP/1.1 server on a raw socket (no HTTP.sys URL ACL, same on
    /// every runner). One request per connection keeps the parsing trivial.
    /// </summary>
    private sealed class FakeLocalServer : IDisposable
    {
        private readonly TcpListener _listener = new(IPAddress.Loopback, 0);
        private readonly CancellationTokenSource _stop = new();

        public string BaseUrl { get; }
        public volatile int SummaryTokens = 1_000;
        /// <summary>Fingerprint the summary claims to describe; null = an unstamped server.</summary>
        public volatile string? SummaryRevision;
        /// <summary>Fingerprint the revision endpoint publishes; null = it publishes none.</summary>
        public volatile string? Revision;

        public FakeLocalServer()
        {
            _listener.Start();
            BaseUrl = $"http://127.0.0.1:{((IPEndPoint)_listener.LocalEndpoint).Port}";
            _ = Task.Run(AcceptLoopAsync);
        }

        private async Task AcceptLoopAsync()
        {
            while (!_stop.IsCancellationRequested)
            {
                TcpClient client;
                try { client = await _listener.AcceptTcpClientAsync(_stop.Token); }
                catch { return; }
                _ = Task.Run(() => ServeOneAsync(client));
            }
        }

        private async Task ServeOneAsync(TcpClient client)
        {
            using (client)
            {
                try
                {
                    using var stream = client.GetStream();
                    var path = await ReadRequestPathAsync(stream);
                    var body = path switch
                    {
                        SummaryPath => SummaryJson(),
                        RevisionPath when Revision is not null => "{\"revision\":\"" + Revision + "\"}",
                        _ => "{}",
                    };
                    var payload = Encoding.UTF8.GetBytes(body);
                    var head = "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n"
                               + "Content-Length: " + payload.Length + "\r\nConnection: close\r\n\r\n";
                    await stream.WriteAsync(Encoding.ASCII.GetBytes(head));
                    await stream.WriteAsync(payload);
                    await stream.FlushAsync();
                }
                catch
                {
                    // A client that hung up mid-response is not a test failure.
                }
            }
        }

        private static async Task<string> ReadRequestPathAsync(NetworkStream stream)
        {
            var buffer = new byte[4096];
            var read = 0;
            while (read < buffer.Length)
            {
                var n = await stream.ReadAsync(buffer.AsMemory(read, buffer.Length - read));
                if (n == 0) break;
                read += n;
                if (Encoding.ASCII.GetString(buffer, 0, read).Contains("\r\n\r\n")) break;
            }
            var requestLine = Encoding.ASCII.GetString(buffer, 0, read).Split("\r\n")[0];
            var target = requestLine.Split(' ') is [_, var t, ..] ? t : "";
            var query = target.IndexOf('?');
            return query >= 0 ? target[..query] : target;
        }

        private string SummaryJson()
        {
            var buffer = new MemoryStream();
            using (var writer = new Utf8JsonWriter(buffer))
            {
                writer.WriteStartObject();
                if (SummaryRevision is not null) writer.WriteString("data_revision", SummaryRevision);
                writer.WriteStartObject("totals");
                writer.WriteNumber("total_tokens", SummaryTokens);
                writer.WriteNumber("conversation_count", 3);
                writer.WriteString("total_cost_usd", "1.25");
                writer.WriteEndObject();
                writer.WriteEndObject();
            }
            return Encoding.UTF8.GetString(buffer.ToArray());
        }

        public void Dispose()
        {
            _stop.Cancel();
            try { _listener.Stop(); } catch { }
            _stop.Dispose();
        }
    }

    private static async Task WaitUntilAsync(Func<bool> condition, TimeSpan timeout, string what)
    {
        var deadline = DateTime.UtcNow.Add(timeout);
        while (!condition())
        {
            if (DateTime.UtcNow > deadline) throw new TimeoutException($"timed out waiting for {what}");
            await Task.Delay(20);
        }
    }

    // A cadence far longer than any test, so whatever publishes was triggered
    // by the fingerprint and not by the timer.
    private static readonly TimeSpan Cadence = TimeSpan.FromMinutes(5);
    private static readonly TimeSpan Publishes = TimeSpan.FromSeconds(10);

    [Fact]
    public void RevisionMovedNeedsTwoKnownDifferentFingerprints()
    {
        using var moved = JsonDocument.Parse("{\"revision\":\"r2\"}");
        using var same = JsonDocument.Parse("{\"revision\":\"r1\"}");
        using var none = JsonDocument.Parse("{}");
        using var empty = JsonDocument.Parse("{\"revision\":\"\"}");
        using var notAnObject = JsonDocument.Parse("\"r2\"");
        Assert.True(UsagePoller.RevisionMoved("r1", moved.RootElement));
        Assert.False(UsagePoller.RevisionMoved("r1", same.RootElement));
        Assert.False(UsagePoller.RevisionMoved("r1", none.RootElement));
        Assert.False(UsagePoller.RevisionMoved("r1", empty.RootElement));
        Assert.False(UsagePoller.RevisionMoved("r1", notAnObject.RootElement));
        Assert.False(UsagePoller.RevisionMoved(null, moved.RootElement));
        Assert.False(UsagePoller.RevisionMoved("", moved.RootElement));
    }

    [Fact]
    public async Task TrayRefetchesBeforeTheCadenceOnceTheFingerprintMoves()
    {
        using var server = new FakeLocalServer { SummaryRevision = "r1", Revision = "r1" };
        using var poller = new UsagePoller(() => server.BaseUrl, Cadence, TimeSpan.FromMilliseconds(20), TimeSpan.Zero);
        var published = new ConcurrentQueue<long>();
        poller.StatsUpdated += stats => published.Enqueue(stats.TodayTokens);
        poller.Start();
        await WaitUntilAsync(() => !published.IsEmpty, Publishes, "the first read");
        Assert.Equal(1_000, published.First());

        // A sync publishes rows. On the cadence alone the tray would keep
        // 1,000 for a minute while the dashboard already shows the new total.
        server.SummaryTokens = 2_000;
        server.SummaryRevision = "r2";
        server.Revision = "r2";
        await WaitUntilAsync(() => published.Count >= 2, TimeSpan.FromSeconds(5), "the fingerprint-triggered read");
        Assert.Equal(new long[] { 1_000, 2_000 }, published.ToArray());

        // Nothing newer has been published: the tray holds instead of looping.
        await Task.Delay(300);
        Assert.Equal(2, published.Count);
    }

    [Fact]
    public async Task AServerWithoutFingerprintsKeepsTheCadence()
    {
        using var server = new FakeLocalServer();
        using var poller = new UsagePoller(() => server.BaseUrl, Cadence, TimeSpan.FromMilliseconds(20), TimeSpan.Zero);
        var published = 0;
        poller.StatsUpdated += _ => Interlocked.Increment(ref published);
        poller.Start();
        await WaitUntilAsync(() => Volatile.Read(ref published) >= 1, Publishes, "the first read");
        await Task.Delay(400);
        Assert.Equal(1, Volatile.Read(ref published));
    }

    [Fact]
    public async Task FingerprintTriggeredReadsKeepTheirMinimumGap()
    {
        var minGap = TimeSpan.FromMilliseconds(500);
        using var server = new FakeLocalServer { SummaryRevision = "r1", Revision = "r1" };
        using var poller = new UsagePoller(() => server.BaseUrl, Cadence, TimeSpan.FromMilliseconds(20), minGap);
        var published = new ConcurrentQueue<Publication>();
        poller.StatsUpdated += stats => published.Enqueue(new Publication(stats.TodayTokens, DateTime.UtcNow));
        poller.Start();
        await WaitUntilAsync(() => published.Count >= 1, Publishes, "the first read");

        server.SummaryTokens = 2_000;
        server.SummaryRevision = "r2";
        server.Revision = "r2";
        await WaitUntilAsync(() => published.Count >= 2, TimeSpan.FromSeconds(5), "the second read");

        // A second sync lands right after: a sync writing in bursts must not
        // turn the tray into a tight loop.
        server.SummaryTokens = 3_000;
        server.SummaryRevision = "r3";
        server.Revision = "r3";
        await WaitUntilAsync(() => published.Count >= 3, TimeSpan.FromSeconds(5), "the third read");
        var reads = published.ToArray();
        Assert.Equal(new long[] { 1_000, 2_000, 3_000 }, reads.Select(read => read.Tokens).ToArray());
        Assert.True(reads[2].At - reads[1].At >= minGap - TimeSpan.FromMilliseconds(60),
            $"third read came {(reads[2].At - reads[1].At).TotalMilliseconds} ms after the second");
    }

    private readonly record struct Publication(long Tokens, DateTime At);
}
