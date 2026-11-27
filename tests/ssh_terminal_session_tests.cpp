#ifndef NOMINMAX
#define NOMINMAX
#endif
#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#include <Windows.h>

#include "application/ssh/SshTerminalSession.h"
#include "application/ssh/TerminalEnvironment.h"
#include "core/terminal/TerminalIdentity.h"
#include "domain/terminal/GhosttyTerminalEngine.h"
#include "domain/terminal/SemanticTerminalObserver.h"
#include "domain/terminal/TerminalOutputSink.h"

#include <QCoreApplication>
#include <QFileInfo>
#include <QGlobalStatic>
#include <QHostAddress>
#include <QMutex>
#include <QProcess>
#include <QSet>
#include <QSignalSpy>
#include <QStringList>
#include <QTcpServer>
#include <QTcpSocket>
#include <QTemporaryDir>
#include <QTest>
#include <QThread>

#include <algorithm>
#include <array>
#include <atomic>
#include <chrono>
#include <cstddef>
#include <cstdio>
#include <expected>
#include <optional>
#include <type_traits>
#include <utility>

using namespace std::chrono_literals;

namespace ztermy::ssh
{
class SshTerminalSessionTestPeer
{
public:
    static void queueExitBeforeMouse(SshTerminalSession &session, const terminal::TerminalMouseEvent &mouse)
    {
        std::scoped_lock lock(session.m_commandMutex);
        session.m_commands.emplace_back(std::in_place_type<SshTerminalSession::InputCommand>,
                                        QByteArrayLiteral("EXIT\r"), std::chrono::steady_clock::now());
        session.m_commands.emplace_back(std::in_place_type<SshTerminalSession::InputCommand>,
                                        QByteArray(qsizetype{512} * 1024, 'P'), std::chrono::steady_clock::now());
        session.m_commands.emplace_back(std::in_place_type<SshTerminalSession::MouseCommand>, mouse);
        session.m_queuedInputBytes += 512 * 1024 + 5;
        session.signalCommandWake();
    }

    static bool finishWithPendingOutput(SshTerminalSession &session, const bool oldModes = false,
                                        const int historyRows = 0)
    {
        auto engine = terminal::GhosttyTerminalEngine::create({.columns = 80, .rows = 24});
        if (!engine)
            return false;
        session.m_engine = std::move(*engine);
        session.m_running.store(true);
        session.m_viewAvailable.store(true);
        if (oldModes)
        {
            constexpr std::string_view modes = "\x1b[?1003h\x1b[?1006h\x1b[?2004h";
            if (session.m_engine->feed(std::as_bytes(std::span(modes))))
                return false;
        }
        constexpr std::string_view output = "\x1b[?2026hLAST FRAME";
        if (session.m_engine->feed(std::as_bytes(std::span(output))))
            return false;
        session.m_engineDirty.store(true);
        for (int row = 0; row < historyRows; ++row)
        {
            constexpr std::string_view line = "history row\r\n";
            if (session.m_engine->feed(std::as_bytes(std::span(line))))
                return false;
        }
        session.finishWorker(QStringLiteral("closed"), SshConnectionPhase::Disconnected);
        session.m_worker = std::jthread([&session](const std::stop_token &token) {
            session.readOnlyLoop(token);
        });
        return true;
    }

    static bool hasFreshModes(SshTerminalSession &session)
    {
        constexpr std::string_view text = "test";
        const auto paste = session.m_engine->encodePaste(std::as_bytes(std::span(text)));
        return paste && paste->size() == text.size() && !session.m_engine->synchronizedOutput();
    }

    static bool prepareBracketedPaste(SshTerminalSession &session)
    {
        auto engine = terminal::GhosttyTerminalEngine::create({.columns = 80, .rows = 24});
        if (!engine)
            return false;
        session.m_engine = std::move(*engine);
        session.m_running.store(true);
        constexpr std::string_view enable = "\x1b[?2004h";
        return !session.m_engine->feed(std::as_bytes(std::span(enable)));
    }

    static std::optional<std::string> encodeLastQueuedPaste(SshTerminalSession &session)
    {
        if (session.m_commands.empty())
            return std::nullopt;
        const auto *paste = std::get_if<SshTerminalSession::PasteCommand>(&session.m_commands.back());
        if (!paste)
            return std::nullopt;
        const auto encoded = session.encodeQueuedPaste(*paste);
        if (!encoded)
            return std::nullopt;
        return std::string(reinterpret_cast<const char *>(encoded->data()), encoded->size());
    }

    static void noteTerminalInput(SshTerminalSession &session, const std::string_view bytes)
    {
        session.notePromptControlInput(std::span(bytes));
    }
};
} // namespace ztermy::ssh

namespace
{

Q_GLOBAL_STATIC(QMutex, capturedMessageMutex)
Q_GLOBAL_STATIC(QStringList, capturedMessages)
QtMessageHandler previousMessageHandler = nullptr;

class ScopedConsoleMode final
{
public:
    explicit ScopedConsoleMode(const HANDLE handle) : m_handle(handle)
    {
        m_valid = m_handle != nullptr && m_handle != INVALID_HANDLE_VALUE
                  && GetConsoleMode(m_handle, &m_originalMode) != FALSE;
    }

    ~ScopedConsoleMode()
    {
        if (m_changed)
        {
            SetConsoleMode(m_handle, m_originalMode);
        }
    }

    ScopedConsoleMode(const ScopedConsoleMode &) = delete;
    ScopedConsoleMode &operator=(const ScopedConsoleMode &) = delete;

    [[nodiscard]] bool hideEcho()
    {
        if (!m_valid)
        {
            return false;
        }
        m_changed = SetConsoleMode(m_handle, m_originalMode & ~(ENABLE_ECHO_INPUT | ENABLE_PROCESSED_INPUT)) != FALSE;
        return m_changed;
    }

private:
    HANDLE m_handle = INVALID_HANDLE_VALUE;
    DWORD m_originalMode = 0;
    bool m_valid = false;
    bool m_changed = false;
};

void drainConsoleLine(const HANDLE input) noexcept
{
    std::array<wchar_t, 128> discard{};
    for (;;)
    {
        DWORD charactersRead = 0;
        const BOOL read =
            ReadConsoleW(input, discard.data(), static_cast<DWORD>(discard.size()), &charactersRead, nullptr);
        const auto inputEnd = discard.begin() + static_cast<std::ptrdiff_t>(charactersRead);
        const bool reachedLineEnd = std::ranges::any_of(discard.begin(), inputEnd, [](const wchar_t character) {
            return character == L'\r' || character == L'\n';
        });
        SecureZeroMemory(discard.data(), sizeof(discard));
        if (read == FALSE || reachedLineEnd)
        {
            return;
        }
    }
}

[[nodiscard]] std::expected<ztermy::security::SensitiveByteArray, QString> readHiddenConsolePassword()
{
    constexpr DWORD maximumPasswordCharacters = 1024;
    std::array<wchar_t, maximumPasswordCharacters + 2> utf16Password{};
    const HANDLE input = GetStdHandle(STD_INPUT_HANDLE);
    ScopedConsoleMode consoleMode(input);
    if (!consoleMode.hideEcho())
    {
        return std::unexpected(QStringLiteral("Password gate requires an interactive Windows console"));
    }

    std::fputs("SSH test password (input hidden): ", stdout);
    std::fflush(stdout);
    DWORD charactersRead = 0;
    const BOOL read =
        ReadConsoleW(input, utf16Password.data(), static_cast<DWORD>(utf16Password.size()), &charactersRead, nullptr);
    std::fputc('\n', stdout);
    std::fflush(stdout);
    if (read == FALSE)
    {
        SecureZeroMemory(utf16Password.data(), sizeof(utf16Password));
        return std::unexpected(QStringLiteral("Could not read the password from the Windows console"));
    }

    const auto inputEnd = utf16Password.begin() + static_cast<std::ptrdiff_t>(charactersRead);
    const bool cancelled = std::ranges::find(utf16Password.begin(), inputEnd, L'\x0003') != inputEnd;
    const bool completeLine =
        charactersRead > 0
        && (utf16Password.at(charactersRead - 1) == L'\r' || utf16Password.at(charactersRead - 1) == L'\n');
    if (cancelled)
    {
        SecureZeroMemory(utf16Password.data(), sizeof(utf16Password));
        return std::unexpected(QStringLiteral("Password input was cancelled"));
    }
    if (!completeLine)
    {
        drainConsoleLine(input);
    }

    while (charactersRead > 0
           && (utf16Password.at(charactersRead - 1) == L'\r' || utf16Password.at(charactersRead - 1) == L'\n'))
    {
        --charactersRead;
    }
    if (!completeLine || charactersRead > maximumPasswordCharacters)
    {
        SecureZeroMemory(utf16Password.data(), sizeof(utf16Password));
        return std::unexpected(QStringLiteral("The password is too long"));
    }
    if (charactersRead == 0)
    {
        SecureZeroMemory(utf16Password.data(), sizeof(utf16Password));
        return std::unexpected(QStringLiteral("The password cannot be empty"));
    }

    const int utf8Size = WideCharToMultiByte(CP_UTF8, WC_ERR_INVALID_CHARS, utf16Password.data(),
                                             static_cast<int>(charactersRead), nullptr, 0, nullptr, nullptr);
    if (utf8Size <= 0)
    {
        SecureZeroMemory(utf16Password.data(), sizeof(utf16Password));
        return std::unexpected(QStringLiteral("The password is not valid Unicode"));
    }

    QByteArray utf8Password(utf8Size, Qt::Uninitialized);
    const int converted =
        WideCharToMultiByte(CP_UTF8, WC_ERR_INVALID_CHARS, utf16Password.data(), static_cast<int>(charactersRead),
                            utf8Password.data(), utf8Size, nullptr, nullptr);
    SecureZeroMemory(utf16Password.data(), sizeof(utf16Password));
    if (converted != utf8Size)
    {
        SecureZeroMemory(utf8Password.data(), static_cast<SIZE_T>(utf8Password.size()));
        return std::unexpected(QStringLiteral("Could not convert the password to UTF-8"));
    }

    return ztermy::security::SensitiveByteArray(std::move(utf8Password));
}

void captureMessage(const QtMsgType, const QMessageLogContext &, const QString &message)
{
    // This handler is also called by the SSH worker. Forwarding into QtTest's
    // process-global handler from that thread races its test-function logger.
    const QMutexLocker locker(capturedMessageMutex());
    capturedMessages->append(message);
}

class ScopedMessageCapture final
{
public:
    ScopedMessageCapture()
    {
        {
            const QMutexLocker locker(capturedMessageMutex());
            capturedMessages->clear();
        }
        previousMessageHandler = qInstallMessageHandler(&captureMessage);
    }

    ~ScopedMessageCapture()
    {
        qInstallMessageHandler(previousMessageHandler);
        previousMessageHandler = nullptr;
    }

    ScopedMessageCapture(const ScopedMessageCapture &) = delete;
    ScopedMessageCapture &operator=(const ScopedMessageCapture &) = delete;

    [[nodiscard]] QStringList messages() const
    {
        const QMutexLocker locker(capturedMessageMutex());
        return *capturedMessages;
    }
};

} // namespace

class SshTerminalSessionTests final : public QObject
{
    Q_OBJECT

private slots:
    void guardedPathPasteDoesNotRollForwardToANewPrompt();
    void guardedPathPasteWritesOnlyLiteralTextOverLoopback();
    void mergesIdentityHintsWithoutOverwritingConfiguredEnvironment();
    void advertisesIdentityOverLoopbackSsh_data();
    void advertisesIdentityOverLoopbackSsh();
    void detectsSilentConnectionLoss_data();
    void detectsSilentConnectionLoss();
    void connectsThroughLoopbackJumps_data();
    void connectsThroughLoopbackJumps();
    void appliesHistoryLimitsToDisconnectedViews();
    void synchronizesOutputOverLoopbackSsh();
    void stopsQueuedMouseAfterRemoteExit_data();
    void stopsQueuedMouseAfterRemoteExit();
    void retainsViewportSizeDuringConnectionAndReconnect();
    void coalescesImagesOverLoopbackSshWhileGuiIsStalled();
    void deliversFinalSynchronizedFrameBeforeDisconnect();
    void retainsReadOnlyInteractionAfterDisconnect();
    void reconnectHistoryIsOptInAndResetsModes();
    void rejectsInvalidStartupConfiguration();
    void presentsDistinctFailureStatuses();
    void reportsConnectionRefusalFromLiveSocket();
    void reportsHandshakeTimeoutFromSilentPeer();
    void sensitiveCredentialsAreMoveOnlyAndClearable();
    void doesNotExposeCredentialsInStatusOrLogs();
    void ignoresTerminalInteractionWhileDisconnected();
    void connectsAfterExplicitHostKeyConfirmation();
    void collectsRemoteTelemetryOnRealHost();
    void switchesTerminalEncodingOnRealHost();
    void appliesSessionOptionsOnRealHost();
    void reportsAuthenticationRejectionOnRealHost();
    void reportsRemoteCloseOnRealHost();
    void authenticatesWithInteractivePasswordOnRealHost();
    void reportsUnavailableAgentOnRealHost();
    void authenticatesWithAgentOnRealHost();
    void measuresInteractiveInputQueueLatency();
    void survivesRepeatedConnectDisconnectCycles();
};

void SshTerminalSessionTests::appliesHistoryLimitsToDisconnectedViews()
{
    ztermy::ssh::SshTerminalSession session;
    QVERIFY(ztermy::ssh::SshTerminalSessionTestPeer::finishWithPendingOutput(session, false, 1000));
    auto page = session.scrollbackPage({});
    QVERIFY(page);
    QVERIFY(page->scrollbackLines > 900);
    session.setHistoryLines(0);
    QTRY_VERIFY_WITH_TIMEOUT(session.scrollbackPage({})->scrollbackLines == 0, 3000);
    session.stop();
}

void SshTerminalSessionTests::retainsReadOnlyInteractionAfterDisconnect()
{
    ztermy::ssh::SshTerminalSession session;
    QSignalSpy copied(&session, &ztermy::ssh::SshTerminalSession::clipboardTextReady);
    QSignalSpy selected(&session, &ztermy::ssh::SshTerminalSession::selectedTextReady);
    QSignalSpy search(&session, &ztermy::ssh::SshTerminalSession::searchResultReady);
    QSignalSpy frames(&session, &ztermy::ssh::SshTerminalSession::snapshotReady);
    QVERIFY(ztermy::ssh::SshTerminalSessionTestPeer::finishWithPendingOutput(session));
    session.requestResize(100, 20, 8, 16);
    QTRY_VERIFY_WITH_TIMEOUT(
        !frames.isEmpty()
            && qvariant_cast<ztermy::terminal::TerminalSnapshotPtr>(frames.constLast().constFirst())->columns == 100,
        3000);
    session.selectAll();
    session.copySelection();
    session.requestSelectedText();
    QTRY_COMPARE_WITH_TIMEOUT(copied.size(), 1, 3000);
    QTRY_COMPARE_WITH_TIMEOUT(selected.size(), 1, 3000);
    QVERIFY(copied.constFirst().constFirst().toString().contains(QStringLiteral("LAST FRAME")));
    QCOMPARE(copied.constFirst().constFirst(), selected.constFirst().constFirst());
    session.search(QStringLiteral("LAST FRAME"), false, true);
    QTRY_COMPARE_WITH_TIMEOUT(search.size(), 1, 3000);
    QCOMPARE(search.constFirst()[2].toUInt(), 1U);
    session.queueInput(QByteArrayLiteral("SHOULD_NOT_RUN\r"));
    session.queuePaste(QByteArrayLiteral("SHOULD_NOT_PASTE"));
    const auto history = session.scrollbackPage({.lineCount = 100});
    QVERIFY(history);
    session.stop();
    QVERIFY(!session.scrollbackPage({.lineCount = 10}));
    const auto count = copied.size();
    session.copySelection();
    QTest::qWait(30);
    QCOMPARE(copied.size(), count);
}

void SshTerminalSessionTests::reconnectHistoryIsOptInAndResetsModes()
{
    for (const bool retain : {false, true})
    {
        QTemporaryDir directory;
        ztermy::ssh::SshTerminalSession session;
        QSignalSpy phases(&session, &ztermy::ssh::SshTerminalSession::phaseChanged);
        QSignalSpy copied(&session, &ztermy::ssh::SshTerminalSession::clipboardTextReady);
        QSignalSpy search(&session, &ztermy::ssh::SshTerminalSession::searchResultReady);
        QVERIFY(ztermy::ssh::SshTerminalSessionTestPeer::finishWithPendingOutput(session, true));
        QTcpServer server;
        QVERIFY(server.listen(QHostAddress::LocalHost));
        connect(&server, &QTcpServer::newConnection, &server, [&] {
            while (auto *socket = server.nextPendingConnection())
            {
                socket->abort();
                socket->deleteLater();
            }
        });
        for (int cycle = 0; cycle < 2; ++cycle)
        {
            phases.clear();
            ztermy::ssh::SshConnectionRequest request{
                .host = QStringLiteral("127.0.0.1"),
                .port = server.serverPort(),
                .username = QStringLiteral("fixture"),
                .authentication = ztermy::ssh::SshAuthenticationMethod::PrivateKey,
                .privateKeyPath = QStringLiteral("unused-test-key"),
                .knownHostsPath = directory.filePath(QStringLiteral("known_hosts.json")),
            };
            QVERIFY(!session.start(std::move(request), {.columns = 90, .rows = 20}, retain));
            QTRY_VERIFY_WITH_TIMEOUT(std::ranges::any_of(phases,
                                                         [](const auto &args) {
                                                             return qvariant_cast<ztermy::ssh::SshConnectionPhase>(
                                                                        args.constFirst())
                                                                    == ztermy::ssh::SshConnectionPhase::Failed;
                                                         }),
                                     5000);
            session.search(QStringLiteral("LAST FRAME"), false, true);
            QTRY_VERIFY_WITH_TIMEOUT(!search.isEmpty(), 3000);
            QCOMPARE(search.constLast()[2].toUInt(), retain ? 1U : 0U);
            search.clear();
            QVERIFY(ztermy::ssh::SshTerminalSessionTestPeer::hasFreshModes(session));
            copied.clear();
            session.selectAll();
            session.copySelection();
            if (retain)
            {
                QTRY_VERIFY_WITH_TIMEOUT(!copied.isEmpty(), 3000);
                const auto text = copied.constLast().constFirst().toString();
                QVERIFY(text.contains(QStringLiteral("LAST FRAME")));
                QCOMPARE(text.count(QStringLiteral("--- New SSH connection ---")), cycle + 1);
            }
        }
        session.stop();
        QVERIFY(!session.scrollbackPage({.lineCount = 10}));
    }
}

void SshTerminalSessionTests::mergesIdentityHintsWithoutOverwritingConfiguredEnvironment()
{
    const auto defaults = ztermy::ssh::terminalEnvironment({});
    QCOMPARE(defaults.size(), std::size_t{3});
    for (const auto &entry : defaults)
        QVERIFY(!entry.required);
    const std::vector<ztermy::ssh::SshEnvironmentVariable> configured{
        {.name = "TERM_PROGRAM", .value = "profile-identity"},
        {.name = "LANG", .value = "C"}};
    const auto merged = ztermy::ssh::terminalEnvironment(configured);
    QCOMPARE(merged.size(), std::size_t{4});
    QCOMPARE(std::ranges::count_if(merged,
                                   [](const auto &entry) {
                                       return entry.name == "TERM_PROGRAM";
                                   }),
             1);
    QCOMPARE(merged[0].name, std::string_view{"TERM_PROGRAM_VERSION"});
    QCOMPARE(merged[0].value, ztermy::terminal::programVersion);
    QCOMPARE(merged[2].name, std::string_view{"TERM_PROGRAM"});
    QCOMPARE(merged[2].value, std::string_view{"profile-identity"});
    QVERIFY(merged[2].required);
    QVERIFY(merged[3].required);
}

void SshTerminalSessionTests::advertisesIdentityOverLoopbackSsh_data()
{
    QTest::addColumn<QString>("policy");
    QTest::addColumn<bool>("requiredFailure");
    QTest::newRow("accept-identity") << QStringLiteral("accept") << false;
    QTest::newRow("reject-optional-identity") << QStringLiteral("reject-defaults") << false;
    QTest::newRow("reject-required-user-variable") << QStringLiteral("reject-all") << true;
}

void SshTerminalSessionTests::advertisesIdentityOverLoopbackSsh()
{
    QFETCH(QString, policy);
    QFETCH(bool, requiredFailure);
    const auto python = qEnvironmentVariable("ZTERMY_TEST_SSH_FIXTURE_PYTHON");
    if (python.isEmpty())
        QSKIP("Set ZTERMY_TEST_SSH_FIXTURE_PYTHON to a Python environment with Paramiko");
    QProcess server;
    QByteArray events;
    connect(&server, &QProcess::readyReadStandardOutput, this, [&] {
        events += server.readAllStandardOutput();
    });
    server.start(python, {QFINDTESTDATA("fixtures/terminal_identity_ssh_server.py"), policy});
    QVERIFY(server.waitForStarted(5000));
    QTRY_VERIFY_WITH_TIMEOUT(events.contains('\n'), 10000);
    bool validPort = false;
    const auto port = events.split('\n').first().toUShort(&validPort);
    QVERIFY(validPort && port != 0);
    QTemporaryDir directory;
    ztermy::ssh::SshTerminalSession session;
    QSignalSpy hostKey(&session, &ztermy::ssh::SshTerminalSession::hostKeyConfirmationRequired);
    QSignalSpy running(&session, &ztermy::ssh::SshTerminalSession::runningChanged);
    QSignalSpy failures(&session, &ztermy::ssh::SshTerminalSession::failureOccurred);
    ztermy::ssh::SshConnectionRequest request{
        .host = QStringLiteral("127.0.0.1"),
        .port = port,
        .username = QStringLiteral("fixture"),
        .authentication = ztermy::ssh::SshAuthenticationMethod::Password,
        .secret = ztermy::security::SensitiveByteArray(QByteArrayLiteral("fixture-only")),
        .knownHostsPath = directory.filePath(QStringLiteral("known_hosts.json")),
        .sessionOptions = {.environment = {{.name = "LANG", .value = "C"}}},
    };
    QVERIFY(
        !session.start(std::move(request), {.columns = 80, .rows = 24, .cellWidthPixels = 8, .cellHeightPixels = 16}));
    QTRY_COMPARE_WITH_TIMEOUT(hostKey.count(), 1, 10000);
    session.confirmHostKey(false);
    if (requiredFailure)
    {
        QTRY_VERIFY_WITH_TIMEOUT(!failures.isEmpty(), 10000);
        QVERIFY(!std::ranges::any_of(running, [](const auto &args) {
            return args.first().toBool();
        }));
        QVERIFY(events.contains("ENV LANG=C REJECT"));
        QVERIFY(std::ranges::none_of(events.split('\n'), [](const auto &line) {
            return line.trimmed() == "SHELL";
        }));
    }
    else
    {
        QTRY_VERIFY_WITH_TIMEOUT(events.contains("REPLIES "), 10000);
        QVERIFY(std::ranges::any_of(running, [](const auto &args) {
            return args.first().toBool();
        }));
        QVERIFY(failures.isEmpty());
        const QByteArray outcome = policy == QStringLiteral("accept") ? " ACCEPT" : " REJECT";
        QVERIFY(events.contains(QByteArrayLiteral("ENV TERM_PROGRAM=ztermy") + outcome));
        QVERIFY(events.contains(QByteArrayLiteral("ENV TERM_PROGRAM_VERSION=" ZTERMY_VERSION_STRING) + outcome));
        QVERIFY(events.contains(QByteArrayLiteral("ENV COLORTERM=truecolor") + outcome));
        QVERIFY(events.contains("ENV LANG=C ACCEPT"));
        const QByteArray expectedVersion("\x1bP>|ztermy(" ZTERMY_VERSION_STRING ")\x1b\\");
        QVERIFY(events.contains(expectedVersion.toHex()));
        QVERIFY(!events.contains("67686f73747479")); // No backend brand in the identity response.
    }
    server.write(QByteArrayLiteral("finish\n"));
    QTRY_VERIFY_WITH_TIMEOUT(server.state() == QProcess::NotRunning, 10000);
    QCOMPARE(server.exitCode(), 0);
    session.stop();
}

void SshTerminalSessionTests::detectsSilentConnectionLoss_data()
{
    QTest::addColumn<QString>("mode");
    QTest::addColumn<int>("interval");
    QTest::addColumn<int>("threshold");
    QTest::newRow("unanswered-probes") << QStringLiteral("blackhole") << 2 << 3;
    QTest::newRow("silent-shell-responds") << QStringLiteral("healthy") << 2 << 3;
    QTest::newRow("explicitly-disabled") << QStringLiteral("blackhole") << 0 << 3;
    QTest::newRow("one-second-libssh2-clamp") << QStringLiteral("healthy") << 1 << 3;
    QTest::newRow("one-probe-threshold") << QStringLiteral("healthy") << 2 << 1;
}

void SshTerminalSessionTests::detectsSilentConnectionLoss()
{
    QFETCH(QString, mode);
    QFETCH(int, interval);
    QFETCH(int, threshold);
    const auto python = qEnvironmentVariable("ZTERMY_TEST_SSH_FIXTURE_PYTHON");
    if (python.isEmpty())
        QSKIP("Set ZTERMY_TEST_SSH_FIXTURE_PYTHON to a Python environment with Paramiko");
    QCOMPARE(ztermy::ssh::SshSessionOptions{}.keepaliveIntervalSeconds, 30);
    QProcess server;
    QByteArray events;
    connect(&server, &QProcess::readyReadStandardOutput, this, [&] {
        events += server.readAllStandardOutput();
    });
    server.start(python, {QFINDTESTDATA("fixtures/keepalive_ssh_server.py"), mode});
    QVERIFY(server.waitForStarted(5000));
    QTRY_VERIFY_WITH_TIMEOUT(events.contains('\n'), 10000);
    bool validPort = false;
    const auto port = events.split('\n').first().toUShort(&validPort);
    QVERIFY(validPort && port != 0);
    QTemporaryDir directory;
    ztermy::ssh::SshTerminalSession session;
    QSignalSpy hostKey(&session, &ztermy::ssh::SshTerminalSession::hostKeyConfirmationRequired);
    QSignalSpy running(&session, &ztermy::ssh::SshTerminalSession::runningChanged);
    QSignalSpy failures(&session, &ztermy::ssh::SshTerminalSession::failureOccurred);
    ztermy::ssh::SshConnectionRequest request{
        .host = QStringLiteral("127.0.0.1"),
        .port = port,
        .username = QStringLiteral("fixture"),
        .authentication = ztermy::ssh::SshAuthenticationMethod::Password,
        .secret = ztermy::security::SensitiveByteArray(QByteArrayLiteral("fixture-only")),
        .knownHostsPath = directory.filePath(QStringLiteral("known_hosts.json")),
        .sessionOptions = {.keepaliveIntervalSeconds = static_cast<std::uint16_t>(interval),
                           .keepaliveFailureThreshold = static_cast<std::uint8_t>(threshold)},
    };
    QVERIFY(!session.start(std::move(request), {.columns = 80, .rows = 24}));
    QTRY_COMPARE_WITH_TIMEOUT(hostKey.count(), 1, 10000);
    session.confirmHostKey(false);
    QTRY_VERIFY_WITH_TIMEOUT(!running.isEmpty() && running.constLast().constFirst().toBool(), 10000);
    QTRY_VERIFY_WITH_TIMEOUT(events.contains(mode == QStringLiteral("blackhole") ? "BLACKHOLE" : "RESPONDING"), 5000);
    if (mode == QStringLiteral("blackhole") && interval > 0)
    {
        // A successful local write must not reset the receive deadline.
        session.queueInput(QByteArrayLiteral("fixture-input\r"));
        QTRY_VERIFY_WITH_TIMEOUT(!failures.isEmpty(), 8500);
        QCOMPARE(qvariant_cast<ztermy::ssh::SshFailureKind>(failures.first().first()),
                 ztermy::ssh::SshFailureKind::TimedOut);
        QTRY_VERIFY_WITH_TIMEOUT(!running.constLast().constFirst().toBool(), 1000);
    }
    else
    {
        QTest::qWait(7500);
        QVERIFY(failures.isEmpty());
        QVERIFY(running.constLast().constFirst().toBool());
    }
    server.write(QByteArrayLiteral("finish\n"));
    QTRY_VERIFY_WITH_TIMEOUT(server.state() == QProcess::NotRunning, 5000);
    QCOMPARE(server.exitCode(), 0);
    session.stop();
}

void SshTerminalSessionTests::connectsThroughLoopbackJumps_data()
{
    QTest::addColumn<QString>("mode");
    QTest::addColumn<int>("hops");
    QTest::newRow("one-hop-pty") << QStringLiteral("success") << 1;
    QTest::newRow("two-hop-pty") << QStringLiteral("success") << 2;
    QTest::newRow("forward-refused") << QStringLiteral("refuse") << 1;
    QTest::newRow("target-auth-rejected") << QStringLiteral("auth-failure") << 1;
    QTest::newRow("target-key-rejected") << QStringLiteral("reject-key") << 1;
}

void SshTerminalSessionTests::connectsThroughLoopbackJumps()
{
    QFETCH(QString, mode);
    QFETCH(int, hops);
    const auto python = qEnvironmentVariable("ZTERMY_TEST_SSH_FIXTURE_PYTHON");
    if (python.isEmpty())
        QSKIP("Set ZTERMY_TEST_SSH_FIXTURE_PYTHON to a Python environment with Paramiko");
    QProcess server;
    QByteArray events;
    connect(&server, &QProcess::readyReadStandardOutput, this, [&] {
        events += server.readAllStandardOutput();
    });
    server.start(python, {QFINDTESTDATA("fixtures/jump_ssh_server.py"), mode});
    QVERIFY(server.waitForStarted(5000));
    QTRY_VERIFY_WITH_TIMEOUT(events.contains('\n'), 10000);
    const auto ports = events.split('\n').first().split(' ');
    QCOMPARE(ports.size(), 3);
    QTemporaryDir directory;
    ztermy::ssh::SshTerminalSession session;
    QSignalSpy keys(&session, &ztermy::ssh::SshTerminalSession::hostKeyConfirmationRequired);
    QSignalSpy running(&session, &ztermy::ssh::SshTerminalSession::runningChanged);
    QSignalSpy failures(&session, &ztermy::ssh::SshTerminalSession::failureOccurred);
    int confirmations = 0;
    connect(&session, &ztermy::ssh::SshTerminalSession::hostKeyConfirmationRequired, &session, [&] {
        ++confirmations;
        if (mode == QStringLiteral("reject-key") && confirmations > hops)
            session.rejectHostKey();
        else
            session.confirmHostKey(false);
    });
    ztermy::ssh::SshConnectionRequest request{
        .host = QStringLiteral("127.0.0.1"),
        .port = ports[2].toUShort(),
        .username = QStringLiteral("fixture"),
        .authentication = ztermy::ssh::SshAuthenticationMethod::Password,
        .secret = ztermy::security::SensitiveByteArray(QByteArrayLiteral("fixture-only")),
        .knownHostsPath = directory.filePath(QStringLiteral("known_hosts.json")),
    };
    for (int index = 2 - hops; index < 2; ++index)
        request.jumpHosts.push_back(
            {.profileId = QString::number(index),
             .displayName = QStringLiteral("Fixture jump"),
             .host = QStringLiteral("127.0.0.1"),
             .port = ports[index].toUShort(),
             .username = QStringLiteral("fixture"),
             .authentication = ztermy::ssh::SshAuthenticationMethod::Password,
             .secret = ztermy::security::SensitiveByteArray(QByteArrayLiteral("fixture-only"))});
    QVERIFY(!session.start(std::move(request), {.columns = 80, .rows = 24}));
    if (mode == QStringLiteral("success"))
    {
        QTRY_VERIFY_WITH_TIMEOUT(events.contains("PTY_READY"), 15000);
        QTRY_VERIFY_WITH_TIMEOUT(!running.isEmpty() && running.last().first().toBool(), 5000);
        QCOMPARE(confirmations, hops + 1);
        QVERIFY(failures.isEmpty());
    }
    else
    {
        QTRY_VERIFY_WITH_TIMEOUT(!failures.isEmpty(), 15000);
        QVERIFY(std::ranges::none_of(running, [](const auto &args) {
            return args.first().toBool();
        }));
    }
    session.stop();
    server.write(QByteArrayLiteral("finish\n"));
    QTRY_VERIFY_WITH_TIMEOUT(server.state() == QProcess::NotRunning, 5000);
    QCOMPARE(server.exitCode(), 0);
}

void SshTerminalSessionTests::retainsViewportSizeDuringConnectionAndReconnect()
{
    const QString python = qEnvironmentVariable("ZTERMY_TEST_SSH_FIXTURE_PYTHON");
    if (python.isEmpty())
        QSKIP("Set ZTERMY_TEST_SSH_FIXTURE_PYTHON to a Python environment with Paramiko");
    ztermy::ssh::SshTerminalSession session;
    QSignalSpy hostKey(&session, &ztermy::ssh::SshTerminalSession::hostKeyConfirmationRequired);
    QSignalSpy running(&session, &ztermy::ssh::SshTerminalSession::runningChanged);
    QSignalSpy searches(&session, &ztermy::ssh::SshTerminalSession::searchResultReady);
    ztermy::terminal::TerminalSnapshotPtr latest;
    connect(&session, &ztermy::ssh::SshTerminalSession::snapshotReady, this,
            [&](ztermy::terminal::TerminalSnapshotPtr snapshot) {
                latest = std::move(snapshot);
            });
    for (int cycle = 0; cycle < 2; ++cycle)
    {
        QProcess server;
        server.start(python, {QFINDTESTDATA("fixtures/synchronized_ssh_server.py")});
        QVERIFY(server.waitForStarted(5000));
        QByteArray events;
        connect(&server, &QProcess::readyReadStandardOutput, this, [&] {
            events += server.readAllStandardOutput();
        });
        QTRY_VERIFY_WITH_TIMEOUT(events.contains('\n'), 10000);
        bool validPort = false;
        const auto port = events.split('\n').first().toUShort(&validPort);
        QVERIFY(validPort && port != 0);
        QTemporaryDir directory;
        QVERIFY(directory.isValid());
        latest.reset();
        hostKey.clear();
        running.clear();
        session.requestResize(77, 11, 8, 16); // A disconnected request must not leak into the next session.
        ztermy::ssh::SshConnectionRequest request{
            .host = QStringLiteral("127.0.0.1"),
            .port = port,
            .username = QStringLiteral("fixture"),
            .authentication = ztermy::ssh::SshAuthenticationMethod::Password,
            .secret = ztermy::security::SensitiveByteArray(QByteArrayLiteral("fixture-only")),
            .knownHostsPath = directory.filePath(QStringLiteral("known_hosts.json")),
        };
        QVERIFY(!session.start(std::move(request), {.columns = 100, .rows = 30}, cycle > 0));
        QTRY_COMPARE_WITH_TIMEOUT(hostKey.count(), 1, 10000);
        QCOMPARE(running.count(), 0);
        session.requestResize(150, 40, 8, 16);
        const auto columns = static_cast<quint16>(180 + cycle * 20);
        session.requestResize(columns, 45, 8, 16);
        session.requestResize(0, 0, 8, 16); // Invalid geometry must not replace the latest valid size.
        session.confirmHostKey(false);
        const QByteArray expectedPty = "PTY " + QByteArray::number(columns) + " 45";
        QTRY_VERIFY_WITH_TIMEOUT(events.contains(expectedPty), 10000);
        QTRY_VERIFY_WITH_TIMEOUT(latest && latest->columns == columns && latest->rows == 45, 10000);
        QTRY_VERIFY_WITH_TIMEOUT(!running.isEmpty() && running.last().first().toBool(), 5000);
        if (cycle > 0)
        {
            session.search(QStringLiteral("BYE"), false, true);
            QTRY_VERIFY_WITH_TIMEOUT(!searches.isEmpty(), 3000);
            QCOMPARE(searches.constLast()[2].toUInt(), 1U);
            session.clearSearch();
        }
        // There was no resize after readiness: both the remote PTY and first viewport already agree.
        server.write(QByteArrayLiteral("exit\n"));
        QTRY_VERIFY_WITH_TIMEOUT(!running.isEmpty() && !running.last().first().toBool(), 5000);
        QVERIFY(server.waitForFinished(5000) || server.state() == QProcess::NotRunning);
        QCOMPARE(server.exitCode(), 0);
    }
    session.stop();
}

void SshTerminalSessionTests::stopsQueuedMouseAfterRemoteExit_data()
{
    QTest::addColumn<bool>("fragmented");
    QTest::newRow("whole-reset") << false;
    QTest::newRow("bytewise-reset") << true;
}

void SshTerminalSessionTests::stopsQueuedMouseAfterRemoteExit()
{
    QFETCH(bool, fragmented);
    const QString python = qEnvironmentVariable("ZTERMY_TEST_SSH_FIXTURE_PYTHON");
    if (python.isEmpty())
        QSKIP("Set ZTERMY_TEST_SSH_FIXTURE_PYTHON to a Python environment with Paramiko");
    for (int trial = 0; trial < 3; ++trial)
    {
        QProcess server;
        QByteArray serverEvents;
        connect(&server, &QProcess::readyReadStandardOutput, this, [&] {
            serverEvents += server.readAllStandardOutput();
        });
        server.start(python, {QFINDTESTDATA("fixtures/mouse_exit_ssh_server.py"),
                              fragmented ? QStringLiteral("bytewise") : QStringLiteral("whole")});
        QVERIFY(server.waitForStarted(5000));
        QTRY_VERIFY_WITH_TIMEOUT(serverEvents.contains('\n'), 10000);
        bool portValid = false;
        const auto port = serverEvents.split('\n').first().toUShort(&portValid);
        QVERIFY(portValid && port != 0);
        QTemporaryDir directory;
        QVERIFY(directory.isValid());
        ztermy::ssh::SshTerminalSession session;
        connect(&session, &ztermy::ssh::SshTerminalSession::hostKeyConfirmationRequired, &session, [&] {
            session.confirmHostKey(false);
        });
        bool tracking = false;
        connect(&session, &ztermy::ssh::SshTerminalSession::snapshotReady, this,
                [&](const ztermy::terminal::TerminalSnapshotPtr &snapshot) {
                    tracking = snapshot->mouseTrackingActive;
                });
        ztermy::ssh::SshConnectionRequest request{
            .host = QStringLiteral("127.0.0.1"),
            .port = port,
            .username = QStringLiteral("fixture"),
            .authentication = ztermy::ssh::SshAuthenticationMethod::Password,
            .secret = ztermy::security::SensitiveByteArray(QByteArrayLiteral("fixture-only")),
            .knownHostsPath = directory.filePath(QStringLiteral("known_hosts.json")),
        };
        QVERIFY(!session.start(std::move(request),
                               {.columns = 120, .rows = 60, .cellWidthPixels = 8, .cellHeightPixels = 16}));
        QTRY_VERIFY_WITH_TIMEOUT(tracking, 10000);
        ztermy::terminal::TerminalMouseEvent mouse{
            .action = ztermy::terminal::TerminalMouseAction::motion,
            .button = ztermy::terminal::TerminalMouseButton::none,
            .positionX = 10,
            .positionY = 10,
            .screenWidthPixels = 960,
            .screenHeightPixels = 960,
            .cellWidthPixels = 8,
            .cellHeightPixels = 16,
        };
        session.queueMouseEvent(mouse);
        QTRY_VERIFY_WITH_TIMEOUT(serverEvents.contains("TRACKED_MOUSE"), 5000);
        mouse.positionX = 21 * 8 + 1;
        mouse.positionY = 13 * 16 + 1;
        ztermy::ssh::SshTerminalSessionTestPeer::queueExitBeforeMouse(session, mouse);
        QTRY_VERIFY_WITH_TIMEOUT(serverEvents.contains("RESET_SENT"), 5000);
        QTRY_VERIFY_WITH_TIMEOUT(!tracking, 5000);
        mouse.positionX += 8;
        session.queueMouseEvent(mouse);
        mouse.action = ztermy::terminal::TerminalMouseAction::press;
        mouse.button = ztermy::terminal::TerminalMouseButton::left;
        session.queueMouseEvent(mouse);
        session.queueInput(QByteArrayLiteral("POST_EXIT\r"));
        QTRY_VERIFY_WITH_TIMEOUT(serverEvents.contains("KEYBOARD_AFTER_EXIT"), 5000);
        server.write(QByteArrayLiteral("finish\n"));
        QTRY_VERIFY_WITH_TIMEOUT(server.state() == QProcess::NotRunning, 5000);
        serverEvents += server.readAllStandardOutput();
        QVERIFY2(!serverEvents.contains("MOUSE_AFTER_EXIT"), serverEvents.constData());
        QVERIFY(serverEvents.contains("DONE reports_after_exit=0"));
        QCOMPARE(server.exitCode(), 0);
        session.stop();
    }
}

void SshTerminalSessionTests::synchronizesOutputOverLoopbackSsh()
{
    const QString python = qEnvironmentVariable("ZTERMY_TEST_SSH_FIXTURE_PYTHON");
    if (python.isEmpty())
        QSKIP("Set ZTERMY_TEST_SSH_FIXTURE_PYTHON to a Python environment with Paramiko");
    QProcess server;
    server.start(python, {QFINDTESTDATA("fixtures/synchronized_ssh_server.py")});
    QVERIFY(server.waitForStarted(5000));
    QByteArray serverEvents;
    connect(&server, &QProcess::readyReadStandardOutput, this, [&] {
        serverEvents += server.readAllStandardOutput();
    });
    QTRY_VERIFY_WITH_TIMEOUT(serverEvents.contains('\n'), 10000);
    bool portValid = false;
    const auto port = serverEvents.split('\n').first().toUShort(&portValid);
    QVERIFY(portValid && port != 0);
    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    ztermy::ssh::SshTerminalSession session;
    connect(&session, &ztermy::ssh::SshTerminalSession::hostKeyConfirmationRequired, &session, [&] {
        session.confirmHostKey(false);
    });
    ztermy::ssh::SshConnectionRequest request{
        .host = QStringLiteral("127.0.0.1"),
        .port = port,
        .username = QStringLiteral("fixture"),
        .authentication = ztermy::ssh::SshAuthenticationMethod::Password,
        .secret = ztermy::security::SensitiveByteArray(QByteArrayLiteral("fixture-only")),
        .knownHostsPath = directory.filePath(QStringLiteral("known_hosts.json")),
    };
    std::u32string latest;
    quint16 columns = 0;
    bool partialWasVisible = false;
    bool stopped = false;
    connect(&session, &ztermy::ssh::SshTerminalSession::snapshotReady, this,
            [&](const ztermy::terminal::TerminalSnapshotPtr &snapshot) {
                latest.clear();
                for (const auto &cell : snapshot->cells)
                    latest.append(cell.grapheme);
                columns = snapshot->columns;
                partialWasVisible |=
                    latest.find(U"PARTIAL") != std::u32string::npos && latest.find(U"FINAL") == std::u32string::npos;
            });
    connect(&session, &ztermy::ssh::SshTerminalSession::runningChanged, this, [&](bool running) {
        stopped |= !running;
    });
    QVERIFY(!session.start(std::move(request), {.columns = 80, .rows = 24}));
    QTRY_VERIFY_WITH_TIMEOUT(latest.find(U"BASE") != std::u32string::npos, 10000);
    server.write(QByteArrayLiteral("begin\n"));
    QTRY_VERIFY_WITH_TIMEOUT(serverEvents.contains("CPR"), 5000);
    QTest::qWait(100);
    QVERIFY(!partialWasVisible);
    server.write(QByteArrayLiteral("end\n"));
    QTRY_VERIFY_WITH_TIMEOUT(latest.find(U"PARTIALFINAL") != std::u32string::npos, 5000);
    QVERIFY(!partialWasVisible);
    server.write(QByteArrayLiteral("orphan\n"));
    QTRY_VERIFY_WITH_TIMEOUT(serverEvents.contains("ORPHAN"), 5000);
    QTRY_VERIFY_WITH_TIMEOUT(latest.find(U"ORPHAN") != std::u32string::npos, 1500);
    server.write(QByteArrayLiteral("next\n"));
    QTRY_VERIFY_WITH_TIMEOUT(serverEvents.contains("NEXT"), 5000);
    QTest::qWait(100);
    QVERIFY(latest.find(U"NEXT") == std::u32string::npos);
    session.requestResize(90, 25, 8, 16);
    QTRY_VERIFY_WITH_TIMEOUT(serverEvents.contains("RESIZE"), 5000);
    QTRY_VERIFY_WITH_TIMEOUT(columns == 90 && latest.find(U"NEXT") != std::u32string::npos, 300);
    server.write(QByteArrayLiteral("exit\n"));
    QTRY_VERIFY_WITH_TIMEOUT(stopped, 5000);
    QVERIFY(latest.find(U"BYE") != std::u32string::npos);
    session.stop();
    QVERIFY(server.waitForFinished(5000) || server.state() == QProcess::NotRunning);
    QCOMPARE(server.exitCode(), 0);
}

void SshTerminalSessionTests::coalescesImagesOverLoopbackSshWhileGuiIsStalled()
{
    const QString python = qEnvironmentVariable("ZTERMY_TEST_SSH_FIXTURE_PYTHON");
    if (python.isEmpty())
        QSKIP("Set ZTERMY_TEST_SSH_FIXTURE_PYTHON to a Python environment with Paramiko");
    QProcess server;
    server.start(python, {QFINDTESTDATA("fixtures/synchronized_ssh_server.py")});
    QVERIFY(server.waitForStarted(5000));
    QByteArray serverEvents;
    connect(&server, &QProcess::readyReadStandardOutput, this, [&] {
        serverEvents += server.readAllStandardOutput();
    });
    QTRY_VERIFY_WITH_TIMEOUT(serverEvents.contains('\n'), 10000);
    bool portValid = false;
    const auto port = serverEvents.split('\n').first().toUShort(&portValid);
    QVERIFY(portValid && port != 0);
    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    ztermy::ssh::SshTerminalSession session;
    connect(&session, &ztermy::ssh::SshTerminalSession::hostKeyConfirmationRequired, &session, [&] {
        session.confirmHostKey(false);
    });
    ztermy::terminal::TerminalSnapshotPtr latest;
    std::size_t deliveries = 0;
    connect(&session, &ztermy::ssh::SshTerminalSession::snapshotReady, this,
            [&](ztermy::terminal::TerminalSnapshotPtr snapshot) {
                latest = std::move(snapshot);
                ++deliveries;
            });
    ztermy::ssh::SshConnectionRequest request{
        .host = QStringLiteral("127.0.0.1"),
        .port = port,
        .username = QStringLiteral("fixture"),
        .authentication = ztermy::ssh::SshAuthenticationMethod::Password,
        .secret = ztermy::security::SensitiveByteArray(QByteArrayLiteral("fixture-only")),
        .knownHostsPath = directory.filePath(QStringLiteral("known_hosts.json")),
    };
    QVERIFY(
        !session.start(std::move(request), {.columns = 80, .rows = 24, .cellWidthPixels = 8, .cellHeightPixels = 16}));
    QTRY_VERIFY_WITH_TIMEOUT(latest, 10000);
    server.write(QByteArrayLiteral("image-seed\n"));
    QTRY_VERIFY_WITH_TIMEOUT(latest && !latest->images.empty(), 5000);
    QCOMPARE(latest->images.front().image->pixels.front(), std::uint8_t{1});
    std::weak_ptr<const ztermy::terminal::TerminalImage> original = latest->images.front().image;
    const auto before = deliveries;
    server.write(QByteArrayLiteral("image-burst\n"));
    // QProcess's blocking wait services this pipe, not the GUI event loop.
    // A CPR round-trip proves the SSH worker parsed the entire burst while
    // snapshot delivery was stalled; merely writing server bytes cannot do so.
    QElapsedTimer elapsed;
    elapsed.start();
    while (!serverEvents.contains("IMAGES_DONE") && elapsed.elapsed() < 10000)
        server.waitForReadyRead(100);
    QVERIFY2(serverEvents.contains("IMAGES_DONE"), server.readAllStandardError().constData());
    QCOMPARE(deliveries, before);
    QVERIFY(!original.expired());
    QTRY_VERIFY_WITH_TIMEOUT(
        latest && !latest->images.empty() && latest->images.front().image->pixels.front() == std::uint8_t{81}, 3000);
    std::u32string text;
    for (const auto &cell : latest->cells)
        text.append(cell.grapheme);
    QVERIFY(text.find(U"SSH_IMAGE_BURST_COMPLETE") != std::u32string::npos);
    QTRY_VERIFY(original.expired());
    QVERIFY2(deliveries - before <= 2, "GUI recovery replayed stale image frames instead of coalescing");
    qInfo() << "SSH image GUI stall: replacements=80 recoveryDeliveries=" << deliveries - before
            << "burstMilliseconds=" << elapsed.elapsed();
    server.write(QByteArrayLiteral("exit\n"));
    QVERIFY(server.waitForFinished(5000) || server.state() == QProcess::NotRunning);
    QCOMPARE(server.exitCode(), 0);
    session.stop();
}

void SshTerminalSessionTests::deliversFinalSynchronizedFrameBeforeDisconnect()
{
    ztermy::ssh::SshTerminalSession session;
    QStringList events;
    std::u32string finalText;
    connect(&session, &ztermy::ssh::SshTerminalSession::snapshotReady, this,
            [&events, &finalText](const ztermy::terminal::TerminalSnapshotPtr &snapshot) {
                events.append(QStringLiteral("frame"));
                for (const auto &cell : snapshot->cells)
                    finalText.append(cell.grapheme);
            });
    connect(&session, &ztermy::ssh::SshTerminalSession::runningChanged, this, [&events](bool running) {
        if (!running)
            events.append(QStringLiteral("stopped"));
    });
    QVERIFY(ztermy::ssh::SshTerminalSessionTestPeer::finishWithPendingOutput(session));
    QTRY_VERIFY(events.contains(QStringLiteral("stopped")));
    QCOMPARE(events, QStringList({QStringLiteral("frame"), QStringLiteral("stopped")}));
    QVERIFY(finalText.find(U"LAST FRAME") != std::u32string::npos);
}

void SshTerminalSessionTests::rejectsInvalidStartupConfiguration()
{
    ztermy::ssh::SshTerminalSession session;

    auto invalidProfile = session.start({}, {.columns = 80, .rows = 24});
    QCOMPARE(invalidProfile, std::make_error_code(std::errc::invalid_argument));

    ztermy::ssh::SshConnectionRequest profile{
        .host = QStringLiteral("server.example.test"),
        .port = 22,
        .username = QStringLiteral("user"),
        .authentication = ztermy::ssh::SshAuthenticationMethod::PrivateKey,
        .privateKeyPath = QStringLiteral("key"),
        .knownHostsPath = QStringLiteral("known_hosts.json"),
    };
    auto invalidGeometry = session.start(std::move(profile), {.columns = 0, .rows = 24});
    QCOMPARE(invalidGeometry, std::make_error_code(std::errc::invalid_argument));

    ztermy::ssh::SshConnectionRequest emptyPassword{
        .host = QStringLiteral("server.example.test"),
        .port = 22,
        .username = QStringLiteral("user"),
        .authentication = ztermy::ssh::SshAuthenticationMethod::Password,
        .knownHostsPath = QStringLiteral("known_hosts.json"),
    };
    QCOMPARE(session.start(std::move(emptyPassword), {.columns = 80, .rows = 24}),
             std::make_error_code(std::errc::invalid_argument));

    ztermy::ssh::SshConnectionRequest excessiveStartupLines{
        .host = QStringLiteral("server.example.test"),
        .port = 22,
        .username = QStringLiteral("user"),
        .authentication = ztermy::ssh::SshAuthenticationMethod::PrivateKey,
        .privateKeyPath = QStringLiteral("key"),
        .knownHostsPath = QStringLiteral("known_hosts.json"),
    };
    excessiveStartupLines.sessionOptions.startupCommand.assign(256, '\n');
    QCOMPARE(session.start(std::move(excessiveStartupLines), {.columns = 80, .rows = 24}),
             std::make_error_code(std::errc::invalid_argument));
}

void SshTerminalSessionTests::presentsDistinctFailureStatuses()
{
    using ztermy::ssh::SshFailureKind;

    constexpr std::array failures = {
        SshFailureKind::NameResolutionFailed,
        SshFailureKind::ConnectionRefused,
        SshFailureKind::TimedOut,
        SshFailureKind::TransportError,
        SshFailureKind::HostKeyChanged,
        SshFailureKind::HostKeyInvalid,
        SshFailureKind::AuthenticationRejected,
        SshFailureKind::AuthenticationUnavailable,
        SshFailureKind::ChannelOpenFailed,
        SshFailureKind::RemoteClosed,
        SshFailureKind::Cancelled,
        SshFailureKind::ProtocolError,
    };

    QSet<QString> statuses;
    for (const SshFailureKind failure : failures)
    {
        const QString status = ztermy::ssh::sshFailureStatus(failure);
        QVERIFY2(!status.isEmpty(), "Every SSH failure must have a user-visible status");
        QVERIFY2(!statuses.contains(status), "SSH failure statuses must remain distinct");
        statuses.insert(status);
    }

    QCOMPARE(ztermy::ssh::sshFailureStatus(SshFailureKind::ConnectionRefused),
             QStringLiteral("SSH connection was refused"));
    QCOMPARE(ztermy::ssh::sshFailureStatus(SshFailureKind::TimedOut), QStringLiteral("SSH operation timed out"));
    QCOMPARE(ztermy::ssh::sshFailureStatus(SshFailureKind::AuthenticationRejected),
             QStringLiteral("SSH authentication was rejected"));
    QCOMPARE(ztermy::ssh::sshFailureStatus(SshFailureKind::RemoteClosed),
             QStringLiteral("SSH remote host closed the connection"));
}

void SshTerminalSessionTests::reportsConnectionRefusalFromLiveSocket()
{
    QTcpServer portReservation;
    QVERIFY(portReservation.listen(QHostAddress::LocalHost, 0));
    const quint16 refusedPort = portReservation.serverPort();
    portReservation.close();

    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    ztermy::ssh::SshTerminalSession session;
    QSignalSpy failureSpy(&session, &ztermy::ssh::SshTerminalSession::failureOccurred);
    QSignalSpy statusSpy(&session, &ztermy::ssh::SshTerminalSession::statusChanged);
    ztermy::ssh::SshConnectionRequest request{
        .host = QStringLiteral("127.0.0.1"),
        .port = refusedPort,
        .username = QStringLiteral("unused"),
        .authentication = ztermy::ssh::SshAuthenticationMethod::PrivateKey,
        .privateKeyPath = QStringLiteral("unused"),
        .knownHostsPath = directory.filePath(QStringLiteral("known_hosts.json")),
    };

    QVERIFY(!session.start(std::move(request), {.columns = 80, .rows = 24}));
    QTRY_VERIFY_WITH_TIMEOUT(std::ranges::any_of(failureSpy,
                                                 [](const QList<QVariant> &arguments) {
                                                     return !arguments.isEmpty()
                                                            && qvariant_cast<ztermy::ssh::SshFailureKind>(
                                                                   arguments.constFirst())
                                                                   == ztermy::ssh::SshFailureKind::ConnectionRefused;
                                                 }),
                             5s);
    QVERIFY(!statusSpy.isEmpty());
    QCOMPARE(statusSpy.constLast().constFirst().toString(),
             ztermy::ssh::sshFailureStatus(ztermy::ssh::SshFailureKind::ConnectionRefused));
    session.stop();
}

void SshTerminalSessionTests::reportsHandshakeTimeoutFromSilentPeer()
{
    QTcpServer silentServer;
    QVERIFY(silentServer.listen(QHostAddress::LocalHost, 0));

    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    ztermy::ssh::SshTerminalSession session;
    QSignalSpy failureSpy(&session, &ztermy::ssh::SshTerminalSession::failureOccurred);
    QSignalSpy statusSpy(&session, &ztermy::ssh::SshTerminalSession::statusChanged);
    std::atomic_bool failureEmittedOnOwnerThread = false;
    QObject::connect(
        &session, &ztermy::ssh::SshTerminalSession::failureOccurred, &session,
        [&session, &failureEmittedOnOwnerThread] {
            failureEmittedOnOwnerThread.store(QThread::currentThread() == session.thread());
        },
        Qt::DirectConnection);
    ztermy::ssh::SshConnectionRequest request{
        .host = QStringLiteral("127.0.0.1"),
        .port = silentServer.serverPort(),
        .username = QStringLiteral("unused"),
        .authentication = ztermy::ssh::SshAuthenticationMethod::PrivateKey,
        .privateKeyPath = QStringLiteral("unused"),
        .knownHostsPath = directory.filePath(QStringLiteral("known_hosts.json")),
    };

    QVERIFY(!session.start(std::move(request), {.columns = 80, .rows = 24}));
    QTRY_VERIFY_WITH_TIMEOUT(silentServer.hasPendingConnections(), 2s);
    std::unique_ptr<QTcpSocket> silentPeer(silentServer.nextPendingConnection());
    QVERIFY(silentPeer);
    QTRY_VERIFY_WITH_TIMEOUT(std::ranges::any_of(failureSpy,
                                                 [](const QList<QVariant> &arguments) {
                                                     return !arguments.isEmpty()
                                                            && qvariant_cast<ztermy::ssh::SshFailureKind>(
                                                                   arguments.constFirst())
                                                                   == ztermy::ssh::SshFailureKind::TimedOut;
                                                 }),
                             12s);
    QVERIFY(!statusSpy.isEmpty());
    QCOMPARE(statusSpy.constLast().constFirst().toString(),
             ztermy::ssh::sshFailureStatus(ztermy::ssh::SshFailureKind::TimedOut));
    QVERIFY(failureEmittedOnOwnerThread.load());
    session.stop();
}

void SshTerminalSessionTests::sensitiveCredentialsAreMoveOnlyAndClearable()
{
    static_assert(!std::is_copy_constructible_v<ztermy::security::SensitiveByteArray>);
    static_assert(!std::is_copy_assignable_v<ztermy::security::SensitiveByteArray>);

    ztermy::security::SensitiveByteArray secret(QByteArrayLiteral("temporary-secret"));
    QVERIFY(secret.view() == std::string_view("temporary-secret"));

    ztermy::security::SensitiveByteArray moved(std::move(secret));
    QVERIFY(moved.view() == std::string_view("temporary-secret"));
    moved.clear();
    QVERIFY(moved.empty());
}

void SshTerminalSessionTests::doesNotExposeCredentialsInStatusOrLogs()
{
    constexpr auto passwordSentinel = "ztermy-password-sentinel-7d9f8c2a";
    constexpr auto passphraseSentinel = "ztermy-passphrase-sentinel-41e6b3d0";
    const std::array sentinelTexts = {
        QString::fromLatin1(passwordSentinel),
        QString::fromLatin1(passphraseSentinel),
    };

    QTemporaryDir directory;
    QVERIFY(directory.isValid());

    QStringList messages;
    QList<QList<QVariant>> statuses;
    {
        ScopedMessageCapture capture;
        ztermy::ssh::SshTerminalSession session;
        QSignalSpy statusSpy(&session, &ztermy::ssh::SshTerminalSession::statusChanged);
        QSignalSpy phaseSpy(&session, &ztermy::ssh::SshTerminalSession::phaseChanged);
        const auto runFailedRequest = [&](ztermy::ssh::SshConnectionRequest request) {
            statusSpy.clear();
            phaseSpy.clear();
            QVERIFY(!session.start(std::move(request), {.columns = 80, .rows = 24}));
            QTRY_VERIFY_WITH_TIMEOUT(std::ranges::any_of(phaseSpy,
                                                         [](const QList<QVariant> &arguments) {
                                                             return !arguments.isEmpty()
                                                                    && qvariant_cast<ztermy::ssh::SshConnectionPhase>(
                                                                           arguments.constFirst())
                                                                           == ztermy::ssh::SshConnectionPhase::Failed;
                                                         }),
                                     12s);
            session.stop();
            for (const QList<QVariant> &arguments : statusSpy)
            {
                statuses.append(arguments);
            }
        };

        runFailedRequest({
            .host = QStringLiteral("127.0.0.1"),
            .port = 1,
            .username = QStringLiteral("sentinel-user"),
            .authentication = ztermy::ssh::SshAuthenticationMethod::Password,
            .secret = ztermy::security::SensitiveByteArray(QByteArray(passwordSentinel)),
            .knownHostsPath = directory.filePath(QStringLiteral("known_hosts.json")),
        });

        runFailedRequest({
            .host = QStringLiteral("127.0.0.1"),
            .port = 1,
            .username = QStringLiteral("sentinel-user"),
            .authentication = ztermy::ssh::SshAuthenticationMethod::PrivateKey,
            .privateKeyPath = QStringLiteral("sentinel-key-path"),
            .secret = ztermy::security::SensitiveByteArray(QByteArray(passphraseSentinel)),
            .knownHostsPath = directory.filePath(QStringLiteral("known_hosts.json")),
        });

        messages = capture.messages();
    }

    QVERIFY(std::ranges::any_of(messages, [](const QString &message) {
        return message.contains(QStringLiteral("SSH connection timing"));
    }));
    QVERIFY(std::ranges::any_of(messages, [](const QString &message) {
        return message.contains(QStringLiteral("TCP connection timing"));
    }));

    for (const QString &sentinelText : sentinelTexts)
    {
        for (const QList<QVariant> &arguments : statuses)
        {
            QVERIFY(!arguments.constFirst().toString().contains(sentinelText));
        }
        for (const QString &message : messages)
        {
            QVERIFY(!message.contains(sentinelText));
        }
    }
}

void SshTerminalSessionTests::ignoresTerminalInteractionWhileDisconnected()
{
    ztermy::ssh::SshTerminalSession session;
    QSignalSpy snapshotSpy(&session, &ztermy::ssh::SshTerminalSession::snapshotReady);
    QSignalSpy clipboardSpy(&session, &ztermy::ssh::SshTerminalSession::clipboardTextReady);

    session.queueInput(QByteArrayLiteral("input"));
    session.queuePaste(QByteArrayLiteral("paste"));
    session.requestScroll(-3);
    session.requestSelection(0, 0, 4, 0, false);
    session.clearSelection();
    session.copySelection();

    QCOMPARE(snapshotSpy.count(), 0);
    QCOMPARE(clipboardSpy.count(), 0);
}

void SshTerminalSessionTests::connectsAfterExplicitHostKeyConfirmation()
{
    const QByteArray host = qgetenv("ZTERMY_TEST_SSH_HOST");
    const QByteArray username = qgetenv("ZTERMY_TEST_SSH_USERNAME");
    const QByteArray privateKey = qgetenv("ZTERMY_TEST_SSH_PRIVATE_KEY");
    const QByteArray expectedFingerprint = qgetenv("ZTERMY_TEST_SSH_EXPECTED_FINGERPRINT");
    if (host.isEmpty() || username.isEmpty() || privateKey.isEmpty() || expectedFingerprint.isEmpty())
    {
        QSKIP("Set the real-host private-key gate variables to run the SSH application session test");
    }

    QTemporaryDir directory;
    QVERIFY(directory.isValid());

    ztermy::ssh::SshTerminalSession session;
    QSignalSpy confirmationSpy(&session, &ztermy::ssh::SshTerminalSession::hostKeyConfirmationRequired);
    QSignalSpy runningSpy(&session, &ztermy::ssh::SshTerminalSession::runningChanged);
    QSignalSpy snapshotSpy(&session, &ztermy::ssh::SshTerminalSession::snapshotReady);
    session.confirmHostKey(true);

    const QString knownHostsPath = directory.filePath(QStringLiteral("known_hosts.json"));
    const auto request = [&] {
        return ztermy::ssh::SshConnectionRequest{
            .host = QString::fromUtf8(host),
            .port = 22,
            .username = QString::fromUtf8(username),
            .authentication = ztermy::ssh::SshAuthenticationMethod::PrivateKey,
            .privateKeyPath = QString::fromUtf8(privateKey),
            .knownHostsPath = knownHostsPath,
        };
    };
    QVERIFY(!session.start(request(), {.columns = 80, .rows = 24}));
    QTRY_COMPARE_WITH_TIMEOUT(confirmationSpy.count(), 1, 10s);

    const QList<QVariant> confirmation = confirmationSpy.takeFirst();
    QCOMPARE(confirmation.at(2).toString(), QString::fromLatin1(expectedFingerprint));
    session.confirmHostKey(true);

    QTRY_VERIFY_WITH_TIMEOUT(
        [&runningSpy] {
            for (const QList<QVariant> &arguments : runningSpy)
            {
                if (arguments.at(0).toBool())
                {
                    return true;
                }
            }
            return false;
        }(),
        15s);
    QTRY_VERIFY_WITH_TIMEOUT(snapshotSpy.count() > 0, 5s);

    const auto snapshotSelectionMatches = [&snapshotSpy](const bool expected) {
        if (snapshotSpy.isEmpty())
        {
            return false;
        }
        const auto snapshot =
            qvariant_cast<ztermy::terminal::TerminalSnapshotPtr>(snapshotSpy.constLast().constFirst());
        if (!snapshot)
        {
            return false;
        }
        for (std::uint16_t column = 0; column < 6; ++column)
        {
            if (snapshot->cell(column, 0).selected != expected)
            {
                return false;
            }
        }
        return true;
    };

    snapshotSpy.clear();
    session.requestSelection(0, 0, 5, 0, false);
    QTRY_VERIFY_WITH_TIMEOUT(snapshotSelectionMatches(true), 5s);
    const auto selectedSnapshot =
        qvariant_cast<ztermy::terminal::TerminalSnapshotPtr>(snapshotSpy.constLast().constFirst());
    QVERIFY(selectedSnapshot);
    for (std::uint16_t column = 0; column <= 5; ++column)
    {
        QVERIFY(selectedSnapshot->cell(column, 0).selected);
    }

    session.copySelection();
    snapshotSpy.clear();
    session.clearSelection();
    QTRY_VERIFY_WITH_TIMEOUT(snapshotSelectionMatches(false), 5s);
    const auto clearedSnapshot =
        qvariant_cast<ztermy::terminal::TerminalSnapshotPtr>(snapshotSpy.constLast().constFirst());
    QVERIFY(clearedSnapshot);
    for (std::uint16_t column = 0; column <= 5; ++column)
    {
        QVERIFY(!clearedSnapshot->cell(column, 0).selected);
    }

    session.requestScroll(-1);
    session.requestResize(100, 30, 8, 16);
    session.stop();

    QVERIFY(QFileInfo::exists(knownHostsPath));
    confirmationSpy.clear();
    runningSpy.clear();
    snapshotSpy.clear();

    QVERIFY(!session.start(request(), {.columns = 80, .rows = 24}));
    QTRY_VERIFY_WITH_TIMEOUT(
        [&runningSpy] {
            for (const QList<QVariant> &arguments : runningSpy)
            {
                if (arguments.at(0).toBool())
                {
                    return true;
                }
            }
            return false;
        }(),
        15s);
    QCOMPARE(confirmationSpy.count(), 0);
    QTRY_VERIFY_WITH_TIMEOUT(snapshotSpy.count() > 0, 5s);
    session.stop();
}

void SshTerminalSessionTests::collectsRemoteTelemetryOnRealHost()
{
    const QByteArray host = qgetenv("ZTERMY_TEST_SSH_HOST");
    const QByteArray username = qgetenv("ZTERMY_TEST_SSH_USERNAME");
    const QByteArray privateKey = qgetenv("ZTERMY_TEST_SSH_PRIVATE_KEY");
    const QByteArray expectedFingerprint = qgetenv("ZTERMY_TEST_SSH_EXPECTED_FINGERPRINT");
    if (host.isEmpty() || username.isEmpty() || privateKey.isEmpty() || expectedFingerprint.isEmpty())
    {
        QSKIP("Set the real-host private-key gate variables to run remote telemetry");
    }

    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    ztermy::ssh::SshTerminalSession session;
    QSignalSpy confirmationSpy(&session, &ztermy::ssh::SshTerminalSession::hostKeyConfirmationRequired);
    QSignalSpy runningSpy(&session, &ztermy::ssh::SshTerminalSession::runningChanged);
    QSignalSpy telemetrySpy(&session, &ztermy::ssh::SshTerminalSession::remoteTelemetryReady);
    session.setRemoteTelemetryVisible(true);

    ztermy::ssh::SshConnectionRequest request{
        .host = QString::fromUtf8(host),
        .port = 22,
        .username = QString::fromUtf8(username),
        .authentication = ztermy::ssh::SshAuthenticationMethod::PrivateKey,
        .privateKeyPath = QString::fromUtf8(privateKey),
        .knownHostsPath = directory.filePath(QStringLiteral("known_hosts.json")),
    };
    QVERIFY(!session.start(std::move(request), {.columns = 80, .rows = 24}));
    QTRY_COMPARE_WITH_TIMEOUT(confirmationSpy.count(), 1, 10s);
    QCOMPARE(confirmationSpy.constFirst().at(2).toString(), QString::fromLatin1(expectedFingerprint));
    session.confirmHostKey(true);
    QTRY_VERIFY_WITH_TIMEOUT(std::ranges::any_of(runningSpy,
                                                 [](const QList<QVariant> &arguments) {
                                                     return !arguments.isEmpty() && arguments.constFirst().toBool();
                                                 }),
                             20s);
    QTRY_VERIFY_WITH_TIMEOUT(telemetrySpy.count() >= 1, 10s);
    const auto first = qvariant_cast<ztermy::telemetry::Sample>(telemetrySpy.constFirst().constFirst());
    QCOMPARE(first.osName, std::string("Linux"));
    QVERIFY(first.cpuCoreCount > 0);
    QVERIFY(first.memory.totalKiB > 0);
    QVERIFY(!first.disks.empty());

    session.setRemoteTelemetryVisible(false);
    QTest::qWait(150);
    const qsizetype pausedCount = telemetrySpy.count();
    QTest::qWait(5500);
    QCOMPARE(telemetrySpy.count(), pausedCount);
    session.stop();
}

void SshTerminalSessionTests::switchesTerminalEncodingOnRealHost()
{
    if (qgetenv("ZTERMY_TEST_SSH_ENCODING") != QByteArrayLiteral("1"))
    {
        QSKIP("Set ZTERMY_TEST_SSH_ENCODING=1 to run the SSH encoding gate");
    }

    const QByteArray host = qgetenv("ZTERMY_TEST_SSH_HOST");
    const QByteArray username = qgetenv("ZTERMY_TEST_SSH_USERNAME");
    const QByteArray privateKey = qgetenv("ZTERMY_TEST_SSH_PRIVATE_KEY");
    const QByteArray expectedFingerprint = qgetenv("ZTERMY_TEST_SSH_EXPECTED_FINGERPRINT");
    if (host.isEmpty() || username.isEmpty() || privateKey.isEmpty() || expectedFingerprint.isEmpty())
    {
        QSKIP("Set the real-host private-key gate variables to run the SSH encoding gate");
    }

    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    ztermy::ssh::SshTerminalSession session;
    QSignalSpy confirmationSpy(&session, &ztermy::ssh::SshTerminalSession::hostKeyConfirmationRequired);
    QSignalSpy runningSpy(&session, &ztermy::ssh::SshTerminalSession::runningChanged);
    QSignalSpy snapshotSpy(&session, &ztermy::ssh::SshTerminalSession::snapshotReady);
    ztermy::ssh::SshConnectionRequest request{
        .host = QString::fromUtf8(host),
        .port = 22,
        .username = QString::fromUtf8(username),
        .authentication = ztermy::ssh::SshAuthenticationMethod::PrivateKey,
        .privateKeyPath = QString::fromUtf8(privateKey),
        .knownHostsPath = directory.filePath(QStringLiteral("known_hosts.json")),
    };

    QVERIFY(!session.start(std::move(request), {.columns = 80, .rows = 24}));
    QTRY_COMPARE_WITH_TIMEOUT(confirmationSpy.count(), 1, 10s);
    QCOMPARE(confirmationSpy.constFirst().at(2).toString(), QString::fromLatin1(expectedFingerprint));
    session.confirmHostKey(true);
    QTRY_VERIFY_WITH_TIMEOUT(std::ranges::any_of(runningSpy,
                                                 [](const QList<QVariant> &arguments) {
                                                     return !arguments.isEmpty() && arguments.constFirst().toBool();
                                                 }),
                             20s);

    const auto snapshotsContain = [&snapshotSpy](const QString &needle) {
        return std::ranges::any_of(snapshotSpy, [&needle](const QList<QVariant> &arguments) {
            const auto snapshot = qvariant_cast<ztermy::terminal::TerminalSnapshotPtr>(arguments.constFirst());
            if (!snapshot)
            {
                return false;
            }
            QString text;
            for (const ztermy::terminal::TerminalCell &cell : snapshot->cells)
            {
                text += QString::fromStdU32String(cell.grapheme);
            }
            return text.contains(needle);
        });
    };

    session.setEncoding(QStringLiteral("gb18030"));
    session.queueInput(QByteArrayLiteral("printf '\\304\\343\\272\\303\\n'\r"));
    QTRY_VERIFY_WITH_TIMEOUT(snapshotsContain(QStringLiteral("你好")), 10s);

    session.setEncoding(QStringLiteral("utf-8"));
    session.queueInput(QByteArrayLiteral("printf '\\344\\270\\226\\347\\225\\214\\n'\r"));
    QTRY_VERIFY_WITH_TIMEOUT(snapshotsContain(QStringLiteral("世界")), 10s);
    session.stop();
}

void SshTerminalSessionTests::appliesSessionOptionsOnRealHost()
{
    if (qgetenv("ZTERMY_TEST_SSH_SESSION_OPTIONS") != QByteArrayLiteral("1"))
    {
        QSKIP("Set ZTERMY_TEST_SSH_SESSION_OPTIONS=1 to run the SSH session-options gate");
    }

    const QByteArray host = qgetenv("ZTERMY_TEST_SSH_HOST");
    const QByteArray username = qgetenv("ZTERMY_TEST_SSH_USERNAME");
    const QByteArray privateKey = qgetenv("ZTERMY_TEST_SSH_PRIVATE_KEY");
    const QByteArray expectedFingerprint = qgetenv("ZTERMY_TEST_SSH_EXPECTED_FINGERPRINT");
    if (host.isEmpty() || username.isEmpty() || privateKey.isEmpty() || expectedFingerprint.isEmpty())
    {
        QSKIP("Set the real-host private-key gate variables to run the SSH session-options gate");
    }

    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    ztermy::ssh::SshTerminalSession session;
    QSignalSpy confirmationSpy(&session, &ztermy::ssh::SshTerminalSession::hostKeyConfirmationRequired);
    QSignalSpy runningSpy(&session, &ztermy::ssh::SshTerminalSession::runningChanged);
    QSignalSpy snapshotSpy(&session, &ztermy::ssh::SshTerminalSession::snapshotReady);
    ztermy::ssh::SshConnectionRequest request{
        .host = QString::fromUtf8(host),
        .port = 22,
        .username = QString::fromUtf8(username),
        .authentication = ztermy::ssh::SshAuthenticationMethod::PrivateKey,
        .privateKeyPath = QString::fromUtf8(privateKey),
        .knownHostsPath = directory.filePath(QStringLiteral("known_hosts.json")),
        .sessionOptions = {.terminalType = "xterm-256color",
                           .keepaliveIntervalSeconds = 2,
                           .keepaliveFailureThreshold = 2,
                           .startupCommand = R"(printf 'ZTERMY-SESSION-OPTIONS:%s\n' "$LANG")",
                           .startupCommandMode = ztermy::ssh::SshStartupCommandMode::LineDelay,
                           .startupLineDelayMilliseconds = 25,
                           .environment = {{.name = "LANG", .value = "C"}}},
    };

    QVERIFY(!session.start(std::move(request), {.columns = 80, .rows = 24}));
    QTRY_COMPARE_WITH_TIMEOUT(confirmationSpy.count(), 1, 10s);
    QCOMPARE(confirmationSpy.constFirst().at(2).toString(), QString::fromLatin1(expectedFingerprint));
    session.confirmHostKey(true);
    QTRY_VERIFY_WITH_TIMEOUT(std::ranges::any_of(runningSpy,
                                                 [](const QList<QVariant> &arguments) {
                                                     return !arguments.isEmpty() && arguments.constFirst().toBool();
                                                 }),
                             20s);

    const auto snapshotsContain = [&snapshotSpy](const QString &needle) {
        return std::ranges::any_of(snapshotSpy, [&needle](const QList<QVariant> &arguments) {
            const auto snapshot = qvariant_cast<ztermy::terminal::TerminalSnapshotPtr>(arguments.constFirst());
            if (!snapshot)
            {
                return false;
            }
            QString text;
            for (const ztermy::terminal::TerminalCell &cell : snapshot->cells)
            {
                text += QString::fromStdU32String(cell.grapheme);
            }
            return text.contains(needle);
        });
    };
    QTRY_VERIFY_WITH_TIMEOUT(snapshotsContain(QStringLiteral("ZTERMY-SESSION-OPTIONS:C")), 10s);
    QTest::qWait(2500);
    QVERIFY(!runningSpy.isEmpty());
    QVERIFY(runningSpy.constLast().constFirst().toBool());
    session.stop();
}

void SshTerminalSessionTests::reportsAuthenticationRejectionOnRealHost()
{
    const QByteArray host = qgetenv("ZTERMY_TEST_SSH_HOST");
    const QByteArray privateKey = qgetenv("ZTERMY_TEST_SSH_PRIVATE_KEY");
    const QByteArray expectedFingerprint = qgetenv("ZTERMY_TEST_SSH_EXPECTED_FINGERPRINT");
    if (host.isEmpty() || privateKey.isEmpty() || expectedFingerprint.isEmpty())
    {
        QSKIP("Set the real-host private-key gate variables to run authentication rejection");
    }

    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    ztermy::ssh::SshTerminalSession session;
    QSignalSpy confirmationSpy(&session, &ztermy::ssh::SshTerminalSession::hostKeyConfirmationRequired);
    QSignalSpy failureSpy(&session, &ztermy::ssh::SshTerminalSession::failureOccurred);
    QSignalSpy statusSpy(&session, &ztermy::ssh::SshTerminalSession::statusChanged);
    ztermy::ssh::SshConnectionRequest request{
        .host = QString::fromUtf8(host),
        .port = 22,
        .username = QStringLiteral("ztermy-intentional-unknown-user"),
        .authentication = ztermy::ssh::SshAuthenticationMethod::PrivateKey,
        .privateKeyPath = QString::fromUtf8(privateKey),
        .knownHostsPath = directory.filePath(QStringLiteral("known_hosts.json")),
    };

    QVERIFY(!session.start(std::move(request), {.columns = 80, .rows = 24}));
    QTRY_COMPARE_WITH_TIMEOUT(confirmationSpy.count(), 1, 10s);
    QCOMPARE(confirmationSpy.constFirst().at(2).toString(), QString::fromLatin1(expectedFingerprint));
    session.confirmHostKey(true);
    QTRY_VERIFY_WITH_TIMEOUT(
        std::ranges::any_of(failureSpy,
                            [](const QList<QVariant> &arguments) {
                                return !arguments.isEmpty()
                                       && qvariant_cast<ztermy::ssh::SshFailureKind>(arguments.constFirst())
                                              == ztermy::ssh::SshFailureKind::AuthenticationRejected;
                            }),
        20s);
    QVERIFY(!statusSpy.isEmpty());
    QCOMPARE(statusSpy.constLast().constFirst().toString(),
             ztermy::ssh::sshFailureStatus(ztermy::ssh::SshFailureKind::AuthenticationRejected));
    session.stop();
}

void SshTerminalSessionTests::reportsRemoteCloseOnRealHost()
{
    const QByteArray host = qgetenv("ZTERMY_TEST_SSH_HOST");
    const QByteArray username = qgetenv("ZTERMY_TEST_SSH_USERNAME");
    const QByteArray privateKey = qgetenv("ZTERMY_TEST_SSH_PRIVATE_KEY");
    const QByteArray expectedFingerprint = qgetenv("ZTERMY_TEST_SSH_EXPECTED_FINGERPRINT");
    if (host.isEmpty() || username.isEmpty() || privateKey.isEmpty() || expectedFingerprint.isEmpty())
    {
        QSKIP("Set the real-host private-key gate variables to run remote close");
    }

    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    ztermy::ssh::SshTerminalSession session;
    QSignalSpy confirmationSpy(&session, &ztermy::ssh::SshTerminalSession::hostKeyConfirmationRequired);
    QSignalSpy runningSpy(&session, &ztermy::ssh::SshTerminalSession::runningChanged);
    QSignalSpy failureSpy(&session, &ztermy::ssh::SshTerminalSession::failureOccurred);
    QSignalSpy statusSpy(&session, &ztermy::ssh::SshTerminalSession::statusChanged);
    ztermy::ssh::SshConnectionRequest request{
        .host = QString::fromUtf8(host),
        .port = 22,
        .username = QString::fromUtf8(username),
        .authentication = ztermy::ssh::SshAuthenticationMethod::PrivateKey,
        .privateKeyPath = QString::fromUtf8(privateKey),
        .knownHostsPath = directory.filePath(QStringLiteral("known_hosts.json")),
    };

    QVERIFY(!session.start(std::move(request), {.columns = 80, .rows = 24}));
    QTRY_COMPARE_WITH_TIMEOUT(confirmationSpy.count(), 1, 10s);
    QCOMPARE(confirmationSpy.constFirst().at(2).toString(), QString::fromLatin1(expectedFingerprint));
    session.confirmHostKey(true);
    QTRY_VERIFY_WITH_TIMEOUT(std::ranges::any_of(runningSpy,
                                                 [](const QList<QVariant> &arguments) {
                                                     return !arguments.isEmpty() && arguments.constFirst().toBool();
                                                 }),
                             20s);

    session.queueInput(QByteArrayLiteral("exit\r"));
    QTRY_VERIFY_WITH_TIMEOUT(std::ranges::any_of(failureSpy,
                                                 [](const QList<QVariant> &arguments) {
                                                     return !arguments.isEmpty()
                                                            && qvariant_cast<ztermy::ssh::SshFailureKind>(
                                                                   arguments.constFirst())
                                                                   == ztermy::ssh::SshFailureKind::RemoteClosed;
                                                 }),
                             15s);
    QVERIFY(!statusSpy.isEmpty());
    QCOMPARE(statusSpy.constLast().constFirst().toString(),
             ztermy::ssh::sshFailureStatus(ztermy::ssh::SshFailureKind::RemoteClosed));
    session.stop();
}

void SshTerminalSessionTests::authenticatesWithInteractivePasswordOnRealHost()
{
    const bool invokedDirectly =
        QCoreApplication::arguments().contains(QStringLiteral("authenticatesWithInteractivePasswordOnRealHost"));
    if (!invokedDirectly || qgetenv("ZTERMY_TEST_SSH_PASSWORD_INTERACTIVE") != QByteArrayLiteral("1"))
    {
        QSKIP("Set ZTERMY_TEST_SSH_PASSWORD_INTERACTIVE=1 and invoke this test directly");
    }

    const QByteArray host = qgetenv("ZTERMY_TEST_SSH_HOST");
    const QByteArray username = qgetenv("ZTERMY_TEST_SSH_USERNAME");
    const QByteArray expectedFingerprint = qgetenv("ZTERMY_TEST_SSH_EXPECTED_FINGERPRINT");
    if (host.isEmpty() || username.isEmpty() || expectedFingerprint.isEmpty())
    {
        QSKIP("Set the real-host identity variables to run interactive password authentication");
    }

    auto password = readHiddenConsolePassword();
    if (!password)
    {
        QFAIL(qPrintable(password.error()));
    }

    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    ztermy::ssh::SshTerminalSession session;
    QSignalSpy confirmationSpy(&session, &ztermy::ssh::SshTerminalSession::hostKeyConfirmationRequired);
    QSignalSpy runningSpy(&session, &ztermy::ssh::SshTerminalSession::runningChanged);
    ztermy::ssh::SshConnectionRequest request{
        .host = QString::fromUtf8(host),
        .port = 22,
        .username = QString::fromUtf8(username),
        .authentication = ztermy::ssh::SshAuthenticationMethod::Password,
        .secret = std::move(*password),
        .knownHostsPath = directory.filePath(QStringLiteral("known_hosts.json")),
    };

    QVERIFY(!session.start(std::move(request), {.columns = 80, .rows = 24}));
    QTRY_COMPARE_WITH_TIMEOUT(confirmationSpy.count(), 1, 10s);
    QCOMPARE(confirmationSpy.constFirst().at(2).toString(), QString::fromLatin1(expectedFingerprint));
    session.confirmHostKey(true);
    QTRY_VERIFY_WITH_TIMEOUT(std::ranges::any_of(runningSpy,
                                                 [](const QList<QVariant> &arguments) {
                                                     return !arguments.isEmpty() && arguments.constFirst().toBool();
                                                 }),
                             20s);
    runningSpy.clear();
    session.stop();
    QTRY_VERIFY_WITH_TIMEOUT(std::ranges::any_of(runningSpy,
                                                 [](const QList<QVariant> &arguments) {
                                                     return !arguments.isEmpty() && !arguments.constFirst().toBool();
                                                 }),
                             5s);
}

void SshTerminalSessionTests::authenticatesWithAgentOnRealHost()
{
    const bool invokedDirectly =
        QCoreApplication::arguments().contains(QStringLiteral("authenticatesWithAgentOnRealHost"));
    if (!invokedDirectly || qgetenv("ZTERMY_TEST_SSH_AGENT_INTERACTIVE") != QByteArrayLiteral("1"))
    {
        QSKIP("Set ZTERMY_TEST_SSH_AGENT_INTERACTIVE=1 and invoke this test directly");
    }

    const QByteArray host = qgetenv("ZTERMY_TEST_SSH_HOST");
    const QByteArray username = qgetenv("ZTERMY_TEST_SSH_USERNAME");
    const QByteArray expectedFingerprint = qgetenv("ZTERMY_TEST_SSH_EXPECTED_FINGERPRINT");
    if (host.isEmpty() || username.isEmpty() || expectedFingerprint.isEmpty())
    {
        QSKIP("Set the real-host identity variables to run SSH-agent authentication");
    }

    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    ztermy::ssh::SshTerminalSession session;
    QSignalSpy confirmationSpy(&session, &ztermy::ssh::SshTerminalSession::hostKeyConfirmationRequired);
    QSignalSpy runningSpy(&session, &ztermy::ssh::SshTerminalSession::runningChanged);
    ztermy::ssh::SshConnectionRequest request{
        .host = QString::fromUtf8(host),
        .port = 22,
        .username = QString::fromUtf8(username),
        .authentication = ztermy::ssh::SshAuthenticationMethod::Agent,
        .knownHostsPath = directory.filePath(QStringLiteral("known_hosts.json")),
    };

    QVERIFY(!session.start(std::move(request), {.columns = 80, .rows = 24}));
    QTRY_COMPARE_WITH_TIMEOUT(confirmationSpy.count(), 1, 10s);
    QCOMPARE(confirmationSpy.constFirst().at(2).toString(), QString::fromLatin1(expectedFingerprint));
    session.confirmHostKey(true);
    QTRY_VERIFY_WITH_TIMEOUT(std::ranges::any_of(runningSpy,
                                                 [](const QList<QVariant> &arguments) {
                                                     return !arguments.isEmpty() && arguments.constFirst().toBool();
                                                 }),
                             20s);
    runningSpy.clear();
    session.stop();
    QTRY_VERIFY_WITH_TIMEOUT(std::ranges::any_of(runningSpy,
                                                 [](const QList<QVariant> &arguments) {
                                                     return !arguments.isEmpty() && !arguments.constFirst().toBool();
                                                 }),
                             5s);
}

void SshTerminalSessionTests::reportsUnavailableAgentOnRealHost()
{
    const bool invokedDirectly =
        QCoreApplication::arguments().contains(QStringLiteral("reportsUnavailableAgentOnRealHost"));
    if (!invokedDirectly || qgetenv("ZTERMY_TEST_SSH_AGENT_EXPECT_UNAVAILABLE") != QByteArrayLiteral("1"))
    {
        QSKIP("Set ZTERMY_TEST_SSH_AGENT_EXPECT_UNAVAILABLE=1 and invoke this test directly");
    }

    const QByteArray host = qgetenv("ZTERMY_TEST_SSH_HOST");
    const QByteArray username = qgetenv("ZTERMY_TEST_SSH_USERNAME");
    const QByteArray expectedFingerprint = qgetenv("ZTERMY_TEST_SSH_EXPECTED_FINGERPRINT");
    if (host.isEmpty() || username.isEmpty() || expectedFingerprint.isEmpty())
    {
        QSKIP("Set the real-host identity variables to run the unavailable-agent gate");
    }

    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    ztermy::ssh::SshTerminalSession session;
    QSignalSpy confirmationSpy(&session, &ztermy::ssh::SshTerminalSession::hostKeyConfirmationRequired);
    QSignalSpy failureSpy(&session, &ztermy::ssh::SshTerminalSession::failureOccurred);
    QSignalSpy statusSpy(&session, &ztermy::ssh::SshTerminalSession::statusChanged);
    ztermy::ssh::SshConnectionRequest request{
        .host = QString::fromUtf8(host),
        .port = 22,
        .username = QString::fromUtf8(username),
        .authentication = ztermy::ssh::SshAuthenticationMethod::Agent,
        .knownHostsPath = directory.filePath(QStringLiteral("known_hosts.json")),
    };

    QVERIFY(!session.start(std::move(request), {.columns = 80, .rows = 24}));
    QTRY_COMPARE_WITH_TIMEOUT(confirmationSpy.count(), 1, 10s);
    QCOMPARE(confirmationSpy.constFirst().at(2).toString(), QString::fromLatin1(expectedFingerprint));
    session.confirmHostKey(true);
    QTRY_VERIFY_WITH_TIMEOUT(
        std::ranges::any_of(failureSpy,
                            [](const QList<QVariant> &arguments) {
                                return !arguments.isEmpty()
                                       && qvariant_cast<ztermy::ssh::SshFailureKind>(arguments.constFirst())
                                              == ztermy::ssh::SshFailureKind::AuthenticationUnavailable;
                            }),
        20s);
    QVERIFY(!statusSpy.isEmpty());
    QCOMPARE(statusSpy.constLast().constFirst().toString(),
             ztermy::ssh::sshFailureStatus(ztermy::ssh::SshFailureKind::AuthenticationUnavailable));
    session.stop();
}

void SshTerminalSessionTests::guardedPathPasteWritesOnlyLiteralTextOverLoopback()
{
    const QString python = qEnvironmentVariable("ZTERMY_TEST_SSH_FIXTURE_PYTHON");
    if (python.isEmpty())
        QSKIP("Set ZTERMY_TEST_SSH_FIXTURE_PYTHON to a Python environment with AsyncSSH");
    using namespace ztermy;
    const auto observer =
        std::make_shared<terminal::SemanticTerminalObserver>(terminal::CommandBlockSessionContext{}, std::string{});
    struct ObserverSink final : terminal::TerminalOutputSink
    {
        explicit ObserverSink(std::shared_ptr<terminal::SemanticTerminalObserver> source) : observer(std::move(source))
        {
        }
        void append(std::span<const std::byte> bytes) noexcept override { observer->append(bytes); }
        std::shared_ptr<terminal::SemanticTerminalObserver> observer;
    };

    QProcess server;
    server.start(python, {QFINDTESTDATA("fixtures/sftp_path_paste_ssh_server.py")});
    QVERIFY(server.waitForStarted(5000));
    QByteArray serverEvents;
    connect(&server, &QProcess::readyReadStandardOutput, this, [&] {
        serverEvents += server.readAllStandardOutput();
    });
    QTRY_VERIFY_WITH_TIMEOUT(serverEvents.contains('\n'), 10000);
    bool portValid = false;
    const auto port = serverEvents.split('\n').first().toUShort(&portValid);
    QVERIFY(portValid && port != 0);
    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    ssh::SshTerminalSession session;
    QSignalSpy failures(&session, &ssh::SshTerminalSession::failureOccurred);
    session.setOutputSink(std::make_shared<ObserverSink>(observer));
    connect(&session, &ssh::SshTerminalSession::hostKeyConfirmationRequired, &session, [&] {
        session.confirmHostKey(false);
    });
    ssh::SshConnectionRequest request{
        .host = QStringLiteral("127.0.0.1"),
        .port = port,
        .username = QStringLiteral("fixture"),
        .authentication = ssh::SshAuthenticationMethod::Password,
        .secret = security::SensitiveByteArray(QByteArrayLiteral("fixture-only")),
        .knownHostsPath = directory.filePath(QStringLiteral("known_hosts.json")),
    };
    QVERIFY(!session.start(std::move(request), {.columns = 80, .rows = 24}));
    QTRY_VERIFY_WITH_TIMEOUT(observer->promptInputMarked(), 10000);
    QVERIFY(session.queueShellPath(QStringLiteral("/fixture/file name"), observer));
    QTRY_VERIFY_WITH_TIMEOUT(serverEvents.contains("PASTE_VERIFIED_NO_RETURN"), 10000);
    session.stop();
    QTRY_VERIFY_WITH_TIMEOUT(server.state() == QProcess::NotRunning, 10000);
    QVERIFY2(server.exitCode() == 0, server.readAllStandardError().constData());
    QVERIFY(failures.isEmpty());
}

void SshTerminalSessionTests::guardedPathPasteDoesNotRollForwardToANewPrompt()
{
    using ztermy::ssh::SshTerminalSession;
    using ztermy::ssh::SshTerminalSessionTestPeer;
    using ztermy::terminal::CommandBlockSessionContext;
    using ztermy::terminal::SemanticTerminalObserver;
    SshTerminalSession session;
    QVERIFY(SshTerminalSessionTestPeer::prepareBracketedPaste(session));
    auto observer = std::make_shared<SemanticTerminalObserver>(CommandBlockSessionContext{}, std::string{});
    const auto feed = [&](std::string_view output) {
        observer->append(std::as_bytes(std::span(output)));
    };
    QVERIFY(!session.queueShellPath(QStringLiteral("/tmp/file name"), observer));
    feed("\x1b]133;A\x07prompt$ \x1b]133;B\x07");
    QVERIFY(!session.queueShellPath(QStringLiteral("/tmp/unsafe\rpath"), observer));
    QVERIFY(session.queueShellPath(QStringLiteral("/tmp/file name"), observer));
    QCOMPARE(SshTerminalSessionTestPeer::encodeLastQueuedPaste(session),
             std::optional{std::string("\x1b[200~'/tmp/file name'\x1b[201~")});
    const auto generation = observer->promptInputGeneration();
    SshTerminalSessionTestPeer::noteTerminalInput(session, "ordinary draft");
    QVERIFY(SshTerminalSessionTestPeer::encodeLastQueuedPaste(session));
    SshTerminalSessionTestPeer::noteTerminalInput(session, "\r");
    QCOMPARE(observer->promptInputGeneration(), generation);
    QVERIFY(!SshTerminalSessionTestPeer::encodeLastQueuedPaste(session));
    feed("\x1b]133;C\x07\x1b]133;D;0\x07\x1b]133;A\x07prompt$ \x1b]133;B\x07");
    QVERIFY(!SshTerminalSessionTestPeer::encodeLastQueuedPaste(session));
    session.queuePaste(QByteArrayLiteral("ordinary"));
    QCOMPARE(SshTerminalSessionTestPeer::encodeLastQueuedPaste(session),
             std::optional{std::string("\x1b[200~ordinary\x1b[201~")});
}

void SshTerminalSessionTests::measuresInteractiveInputQueueLatency()
{
    if (qgetenv("ZTERMY_TEST_SSH_LATENCY") != QByteArrayLiteral("1"))
    {
        QSKIP("Set ZTERMY_TEST_SSH_LATENCY=1 to run the SSH input latency gate");
    }

    const QByteArray host = qgetenv("ZTERMY_TEST_SSH_HOST");
    const QByteArray username = qgetenv("ZTERMY_TEST_SSH_USERNAME");
    const QByteArray privateKey = qgetenv("ZTERMY_TEST_SSH_PRIVATE_KEY");
    const QByteArray expectedFingerprint = qgetenv("ZTERMY_TEST_SSH_EXPECTED_FINGERPRINT");
    if (host.isEmpty() || username.isEmpty() || privateKey.isEmpty() || expectedFingerprint.isEmpty())
    {
        QSKIP("Set the real-host private-key gate variables to run the SSH input latency gate");
    }

    QTemporaryDir directory;
    QVERIFY(directory.isValid());

    ztermy::ssh::SshTerminalSession session;
    QSignalSpy confirmationSpy(&session, &ztermy::ssh::SshTerminalSession::hostKeyConfirmationRequired);
    QSignalSpy runningSpy(&session, &ztermy::ssh::SshTerminalSession::runningChanged);
    const auto observedRunningState = [&runningSpy](const bool expected) {
        return std::ranges::any_of(runningSpy, [expected](const QList<QVariant> &arguments) {
            return !arguments.isEmpty() && arguments.constFirst().toBool() == expected;
        });
    };

    ztermy::ssh::SshConnectionRequest request{
        .host = QString::fromUtf8(host),
        .port = 22,
        .username = QString::fromUtf8(username),
        .authentication = ztermy::ssh::SshAuthenticationMethod::PrivateKey,
        .privateKeyPath = QString::fromUtf8(privateKey),
        .knownHostsPath = directory.filePath(QStringLiteral("known_hosts.json")),
    };
    QVERIFY(!session.start(std::move(request), {.columns = 80, .rows = 24}));
    QTRY_COMPARE_WITH_TIMEOUT(confirmationSpy.count(), 1, 10s);
    QCOMPARE(confirmationSpy.constFirst().at(2).toString(), QString::fromLatin1(expectedFingerprint));
    session.confirmHostKey(true);
    QTRY_VERIFY_WITH_TIMEOUT(observedRunningState(true), 15s);

    constexpr std::uint64_t sampleCount = 120;
    constexpr int simulatedKeyIntervalMilliseconds = 5;
    for (std::uint64_t sample = 0; sample < sampleCount; ++sample)
    {
        session.queueInput(QByteArrayLiteral(" "));
        QTest::qWait(simulatedKeyIntervalMilliseconds);
    }

    QTRY_VERIFY_WITH_TIMEOUT(session.inputQueueLatencySummary().count >= sampleCount, 5s);
    const ztermy::diagnostics::LatencySummary latency = session.inputQueueLatencySummary();
    QVERIFY2(latency.p95UpperBoundMicroseconds <= 16'000,
             qPrintable(QStringLiteral("SSH input queue P95 was %1 us across %2 samples")
                            .arg(latency.p95UpperBoundMicroseconds)
                            .arg(latency.count)));
    qInfo().noquote() << "SSH input latency gate:"
                      << "samples=" << latency.count << "p50Us=" << latency.p50UpperBoundMicroseconds
                      << "p95Us=" << latency.p95UpperBoundMicroseconds << "p99Us=" << latency.p99UpperBoundMicroseconds
                      << "maxUs=" << latency.maxMicroseconds;

    session.stop();
    QTRY_VERIFY_WITH_TIMEOUT(observedRunningState(false), 5s);
}

void SshTerminalSessionTests::survivesRepeatedConnectDisconnectCycles()
{
    if (qgetenv("ZTERMY_TEST_SSH_STRESS") != QByteArrayLiteral("1"))
    {
        QSKIP("Set ZTERMY_TEST_SSH_STRESS=1 to run the real-host lifecycle gate");
    }

    bool cycleCountIsValid = false;
    const int configuredCycleCount = qEnvironmentVariableIntValue("ZTERMY_TEST_SSH_STRESS_CYCLES", &cycleCountIsValid);
    const int cycleCount = cycleCountIsValid ? configuredCycleCount : 20;
    QVERIFY2(cycleCount >= 1 && cycleCount <= 100, "ZTERMY_TEST_SSH_STRESS_CYCLES must be between 1 and 100");

    const QByteArray host = qgetenv("ZTERMY_TEST_SSH_HOST");
    const QByteArray username = qgetenv("ZTERMY_TEST_SSH_USERNAME");
    const QByteArray privateKey = qgetenv("ZTERMY_TEST_SSH_PRIVATE_KEY");
    const QByteArray expectedFingerprint = qgetenv("ZTERMY_TEST_SSH_EXPECTED_FINGERPRINT");
    if (host.isEmpty() || username.isEmpty() || privateKey.isEmpty() || expectedFingerprint.isEmpty())
    {
        QSKIP("Set the real-host private-key gate variables to run the SSH lifecycle stress test");
    }

    QTemporaryDir directory;
    QVERIFY(directory.isValid());

    ztermy::ssh::SshTerminalSession session;
    QSignalSpy confirmationSpy(&session, &ztermy::ssh::SshTerminalSession::hostKeyConfirmationRequired);
    QSignalSpy runningSpy(&session, &ztermy::ssh::SshTerminalSession::runningChanged);
    QSignalSpy phaseSpy(&session, &ztermy::ssh::SshTerminalSession::phaseChanged);

    const QString knownHostsPath = directory.filePath(QStringLiteral("known_hosts.json"));
    const auto request = [&] {
        return ztermy::ssh::SshConnectionRequest{
            .host = QString::fromUtf8(host),
            .port = 22,
            .username = QString::fromUtf8(username),
            .authentication = ztermy::ssh::SshAuthenticationMethod::PrivateKey,
            .privateKeyPath = QString::fromUtf8(privateKey),
            .knownHostsPath = knownHostsPath,
        };
    };
    const auto observedRunningState = [](const QSignalSpy &spy, const bool expected) {
        return std::ranges::any_of(spy, [expected](const QList<QVariant> &arguments) {
            return !arguments.isEmpty() && arguments.constFirst().toBool() == expected;
        });
    };
    const auto observedPhase = [](const QSignalSpy &spy, const ztermy::ssh::SshConnectionPhase expected) {
        return std::ranges::any_of(spy, [expected](const QList<QVariant> &arguments) {
            return !arguments.isEmpty()
                   && qvariant_cast<ztermy::ssh::SshConnectionPhase>(arguments.constFirst()) == expected;
        });
    };

    QVERIFY(!session.start(request(), {.columns = 80, .rows = 24}));
    QTRY_COMPARE_WITH_TIMEOUT(confirmationSpy.count(), 1, 10s);
    QCOMPARE(confirmationSpy.constFirst().at(2).toString(), QString::fromLatin1(expectedFingerprint));
    session.confirmHostKey(true);
    QTRY_VERIFY_WITH_TIMEOUT(observedRunningState(runningSpy, true), 15s);
    session.stop();
    QTRY_VERIFY_WITH_TIMEOUT(observedRunningState(runningSpy, false), 5s);
    QTRY_VERIFY_WITH_TIMEOUT(observedPhase(phaseSpy, ztermy::ssh::SshConnectionPhase::Disconnected), 5s);

    DWORD baselineHandleCount = 0;
    QVERIFY(GetProcessHandleCount(GetCurrentProcess(), &baselineHandleCount));
    DWORD maximumHandleCount = baselineHandleCount;

    for (int cycle = 0; cycle < cycleCount; ++cycle)
    {
        confirmationSpy.clear();
        runningSpy.clear();
        phaseSpy.clear();

        QVERIFY2(!session.start(request(), {.columns = 80, .rows = 24}),
                 qPrintable(QStringLiteral("SSH cycle %1 failed to start").arg(cycle + 1)));
        QTRY_VERIFY_WITH_TIMEOUT(observedRunningState(runningSpy, true), 15s);
        QCOMPARE(confirmationSpy.count(), 0);

        session.stop();
        QTRY_VERIFY_WITH_TIMEOUT(observedRunningState(runningSpy, false), 5s);
        QTRY_VERIFY_WITH_TIMEOUT(observedPhase(phaseSpy, ztermy::ssh::SshConnectionPhase::Disconnected), 5s);

        DWORD currentHandleCount = 0;
        QVERIFY(GetProcessHandleCount(GetCurrentProcess(), &currentHandleCount));
        maximumHandleCount = std::max(maximumHandleCount, currentHandleCount);
    }

    DWORD finalHandleCount = 0;
    QVERIFY(GetProcessHandleCount(GetCurrentProcess(), &finalHandleCount));
    qInfo().noquote() << "SSH lifecycle handle counts"
                      << "cycles=" << cycleCount << "baseline=" << baselineHandleCount << "final=" << finalHandleCount
                      << "peak=" << maximumHandleCount;
    QVERIFY2(finalHandleCount <= baselineHandleCount + 4,
             qPrintable(QStringLiteral("Process handles grew from %1 to %2 (peak %3)")
                            .arg(baselineHandleCount)
                            .arg(finalHandleCount)
                            .arg(maximumHandleCount)));
}

QTEST_GUILESS_MAIN(SshTerminalSessionTests)

#include "ssh_terminal_session_tests.moc"
