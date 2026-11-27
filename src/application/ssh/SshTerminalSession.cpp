#include "application/ssh/SshTerminalSession.h"
#include "application/ssh/TerminalEnvironment.h"

#include "domain/ssh/SshHostKey.h"
#include "domain/terminal/GhosttyTerminalEngine.h"
#include "domain/terminal/SemanticTerminalObserver.h"
#include "domain/terminal/ShellPathQuoter.h"
#include "infrastructure/ssh/KnownHostsStore.h"
#include "infrastructure/ssh/Libssh2Session.h"
#include "infrastructure/ssh/WindowsTcpSocket.h"

#include <QCoreApplication>
#include <QLoggingCategory>
#include <QMetaObject>
#include <QThread>

#include <algorithm>
#include <array>
#include <chrono>
#include <expected>
#include <span>
#include <string>
#include <utility>
#include <vector>

using namespace std::chrono_literals;

Q_LOGGING_CATEGORY(sshSessionLog, "ztermy.ssh.session")

namespace
{

[[nodiscard]] std::vector<QByteArray> startupCommandFrames(const ztermy::ssh::SshSessionOptions &options)
{
    if (options.startupCommand.empty())
    {
        return {};
    }

    QByteArray normalized = QByteArray::fromStdString(options.startupCommand);
    normalized.replace("\r\n", "\n");
    normalized.replace('\r', '\n');
    if (options.startupCommandMode == ztermy::ssh::SshStartupCommandMode::Paste)
    {
        normalized.replace('\n', '\r');
        if (!normalized.endsWith('\r'))
        {
            normalized.append('\r');
        }
        return {std::move(normalized)};
    }

    std::vector<QByteArray> frames;
    const QList<QByteArray> lines = normalized.split('\n');
    frames.reserve(static_cast<std::size_t>(lines.size()));
    for (qsizetype index = 0; index < lines.size(); ++index)
    {
        if (index + 1 == lines.size() && lines[index].isEmpty())
        {
            break;
        }
        QByteArray frame = lines[index];
        frame.append('\r');
        frames.push_back(std::move(frame));
    }
    return frames;
}

[[nodiscard]] bool waitForStartupLineDelay(const std::chrono::milliseconds delay, const std::stop_token &stopToken)
{
    const auto deadline = std::chrono::steady_clock::now() + delay;
    while (!stopToken.stop_requested())
    {
        const auto remaining =
            std::chrono::duration_cast<std::chrono::milliseconds>(deadline - std::chrono::steady_clock::now());
        if (remaining <= 0ms)
        {
            return true;
        }
        QThread::msleep(static_cast<unsigned long>(std::min(remaining, 25ms).count()));
    }
    return false;
}

[[nodiscard]] QString failureStatus(const ztermy::ssh::SshFailureKind failure)
{
    using ztermy::ssh::SshFailureKind;

    switch (failure)
    {
        case SshFailureKind::NameResolutionFailed:
            return QCoreApplication::translate("SshTerminalSession", "SSH host name resolution failed");
        case SshFailureKind::ConnectionRefused:
            return QCoreApplication::translate("SshTerminalSession", "SSH connection was refused");
        case SshFailureKind::TimedOut:
            return QCoreApplication::translate("SshTerminalSession", "SSH operation timed out");
        case SshFailureKind::TransportError:
            return QCoreApplication::translate("SshTerminalSession", "SSH transport failed");
        case SshFailureKind::HostKeyChanged:
            return QCoreApplication::translate("SshTerminalSession", "SSH host key changed");
        case SshFailureKind::HostKeyInvalid:
            return QCoreApplication::translate("SshTerminalSession", "SSH host key could not be verified");
        case SshFailureKind::AuthenticationRejected:
            return QCoreApplication::translate("SshTerminalSession", "SSH authentication was rejected");
        case SshFailureKind::AuthenticationUnavailable:
            return QCoreApplication::translate("SshTerminalSession", "SSH authentication method is unavailable");
        case SshFailureKind::ChannelOpenFailed:
            return QCoreApplication::translate("SshTerminalSession", "SSH terminal channel could not be opened");
        case SshFailureKind::RemoteClosed:
            return QCoreApplication::translate("SshTerminalSession", "SSH remote host closed the connection");
        case SshFailureKind::Cancelled:
            return QCoreApplication::translate("SshTerminalSession", "SSH connection cancelled");
        case SshFailureKind::ProtocolError:
            return QCoreApplication::translate("SshTerminalSession", "SSH protocol error");
    }
    return QCoreApplication::translate("SshTerminalSession", "SSH connection failed");
}

[[nodiscard]] const char *connectionPhaseName(const ztermy::ssh::SshConnectionPhase phase) noexcept
{
    using enum ztermy::ssh::SshConnectionPhase;
    switch (phase)
    {
        case Disconnected:
            return "disconnected";
        case Resolving:
            return "resolving";
        case Connecting:
            return "connecting";
        case Handshaking:
            return "handshaking";
        case VerifyingHostKey:
            return "verifying-host-key";
        case AwaitingHostKeyConfirmation:
            return "awaiting-host-key-confirmation";
        case Authenticating:
            return "authenticating";
        case OpeningChannel:
            return "opening-channel";
        case Connected:
            return "connected";
        case Closing:
            return "closing";
        case Failed:
            return "failed";
    }
    return "unknown";
}

[[nodiscard]] bool sshTimingInfoEnabled() noexcept
{
    static const bool enabled = qEnvironmentVariableIntValue("ZTERMY_SSH_TIMING") > 0;
    return enabled;
}

void logConnectionTiming(const ztermy::ssh::SshConnectionPhase phase,
                         const ztermy::ssh::SshConnectionPhase previousPhase, const std::chrono::milliseconds delta,
                         const std::chrono::milliseconds elapsed)
{
    if (sshTimingInfoEnabled())
    {
        qCInfo(sshSessionLog) << "SSH connection timing"
                              << "phase=" << connectionPhaseName(phase)
                              << "previousPhase=" << connectionPhaseName(previousPhase)
                              << "previousPhaseMs=" << delta.count() << "elapsedMs=" << elapsed.count();
        return;
    }
    qCDebug(sshSessionLog) << "SSH connection timing"
                           << "phase=" << connectionPhaseName(phase)
                           << "previousPhase=" << connectionPhaseName(previousPhase)
                           << "previousPhaseMs=" << delta.count() << "elapsedMs=" << elapsed.count();
}

void requireStateTransition(const std::expected<void, ztermy::ssh::SshStateError> &result, const char *operation)
{
    if (!result)
    {
        qFatal("Invalid SSH connection state transition while %s", operation);
    }
}

void startState(ztermy::ssh::SshConnectionState &state)
{
    requireStateTransition(state.start(), "starting");
}

void advanceState(ztermy::ssh::SshConnectionState &state, const ztermy::ssh::SshConnectionPhase phase)
{
    requireStateTransition(state.advanceTo(phase), "advancing");
}

void failState(ztermy::ssh::SshConnectionState &state, const ztermy::ssh::SshFailureKind failure)
{
    requireStateTransition(state.fail(failure), "failing");
}

void requestClose(ztermy::ssh::SshConnectionState &state)
{
    requireStateTransition(state.requestClose(), "requesting close");
}

void completeClose(ztermy::ssh::SshConnectionState &state)
{
    requireStateTransition(state.completeClose(), "completing close");
}

} // namespace

namespace ztermy::ssh
{

QString sshFailureStatus(const SshFailureKind failure)
{
    return failureStatus(failure);
}

SshTerminalSession::SshTerminalSession(QObject *parent) : QObject(parent)
{
    qRegisterMetaType<SshConnectionPhase>();
    qRegisterMetaType<SshFailureKind>();
    qRegisterMetaType<telemetry::Sample>();
    m_snapshotDeliveryTimer.setInterval(8);
    m_snapshotDeliveryTimer.setSingleShot(true);
    QObject::connect(&m_snapshotDeliveryTimer, &QTimer::timeout, this, &SshTerminalSession::deliverLatestSnapshot);
}

SshTerminalSession::~SshTerminalSession()
{
    stop();
}

diagnostics::LatencySummary SshTerminalSession::inputQueueLatencySummary() const noexcept
{
    return m_inputQueueLatency.summary();
}

std::error_code SshTerminalSession::start(SshConnectionRequest request, const terminal::TerminalGeometry geometry,
                                          const bool retainHistory)
{
    if (!validSshConnectionRequest(request) || !geometry.valid())
    {
        return std::make_error_code(std::errc::invalid_argument);
    }
    if (!m_commandWakeEvent.valid())
    {
        return std::make_error_code(std::errc::not_enough_memory);
    }

    auto engine =
        terminal::GhosttyTerminalEngine::create(geometry, {.lines = static_cast<std::size_t>(m_historyLines)});
    if (!engine)
    {
        return engine.error();
    }

    // Stop and join before transferring ownership. Text extraction/replay is
    // performed by the new worker, never by the GUI or render thread.
    stopImpl(!retainHistory);
    auto previous = std::move(m_engine);
    m_engine = std::move(*engine);
    m_synchronizedOutputStartedNanoseconds.store(0, std::memory_order_release);
    if (m_colorScheme)
    {
        if (const std::error_code error = m_engine->setColorScheme(*m_colorScheme))
        {
            qCWarning(sshSessionLog) << "SSH terminal color scheme was not applied:" << error.message();
        }
    }
    resetMetrics();
    if (!m_commandWakeEvent.reset())
    {
        m_engine.reset();
        return std::make_error_code(std::errc::io_error);
    }
    {
        std::scoped_lock lock(m_hostKeyMutex);
        m_hostKeyDecision.reset();
        m_awaitingHostKey = false;
    }
    postPhase(SshConnectionPhase::Resolving);
    postStatus(tr("Resolving SSH host"));
    m_viewAvailable.store(true);

    {
        std::scoped_lock lock(m_commandMutex);
        m_requestedGeometry = geometry;
        m_acceptingResize = true;
    }

    m_worker = std::jthread([this, request = std::move(request), geometry,
                             previous = std::move(previous)](const std::stop_token &stopToken) mutable {
        try
        {
            if (previous && !importRetainedHistory(*previous, geometry))
            {
                m_engine = std::move(previous);
                finishWorker(tr("Previous SSH output could not be retained"), SshConnectionPhase::Failed);
                readOnlyLoop(stopToken);
                return;
            }
            previous.reset();
            run(request, geometry, stopToken);
            if (!stopToken.stop_requested())
                readOnlyLoop(stopToken);
        }
        catch (...)
        {
            finishWorker(tr("SSH worker failed unexpectedly"), SshConnectionPhase::Failed);
        }
    });
    return {};
}

void SshTerminalSession::requestStop()
{
    m_viewAvailable.store(false);
    {
        std::scoped_lock lock(m_commandMutex);
        m_acceptingResize = false;
    }
    if (m_stopThread.joinable())
        return;
    m_snapshotDeliveryTimer.stop();
    m_worker.request_stop();
    m_viewCommandAvailable.notify_all();
    (void)m_commandWakeEvent.signal();
    m_hostKeyAvailable.notify_all();
    m_stopFinished.store(false);
    m_stopThread = std::jthread([this] {
        if (m_worker.joinable())
            m_worker.join();
        m_stopFinished.store(true);
    });
}

void SshTerminalSession::stop() noexcept
{
    stopImpl(true);
}

void SshTerminalSession::stopImpl(const bool discardHistory) noexcept
{
    m_viewAvailable.store(false);
    {
        std::scoped_lock lock(m_commandMutex);
        m_acceptingResize = false;
    }
    if (m_stopThread.joinable())
        m_stopThread.join();
    else if (m_worker.joinable())
    {
        m_worker.request_stop();
        m_viewCommandAvailable.notify_all();
        (void)m_commandWakeEvent.signal();
        m_hostKeyAvailable.notify_all();
        m_worker.join();
    }
    m_stopFinished.store(true);

    {
        std::scoped_lock lock(m_commandMutex);
        m_commands.clear();
        m_queuedInputBytes = 0;
    }
    {
        std::scoped_lock lock(m_snapshotMutex);
        m_pendingSnapshot.reset();
    }
    m_snapshotDeliveryTimer.stop();
    m_snapshotDeliveryScheduled.store(false);
    m_engineDirty.store(false);
    m_synchronizedOutputStartedNanoseconds.store(0, std::memory_order_release);
    if (discardHistory)
        m_engine.reset();

    if (m_running.exchange(false))
    {
        emit runningChanged(false);
    }
}

void SshTerminalSession::setOutputSink(const std::shared_ptr<terminal::TerminalOutputSink> &sink)
{
    m_outputSink = sink;
}

void SshTerminalSession::confirmHostKey(const bool remember)
{
    {
        std::scoped_lock lock(m_hostKeyMutex);
        if (!m_awaitingHostKey || m_hostKeyDecision.has_value())
        {
            return;
        }
        m_hostKeyDecision = remember ? UnknownHostKeyDecision::AcceptAndRemember : UnknownHostKeyDecision::AcceptOnce;
    }
    m_hostKeyAvailable.notify_all();
}

void SshTerminalSession::rejectHostKey()
{
    {
        std::scoped_lock lock(m_hostKeyMutex);
        if (!m_awaitingHostKey || m_hostKeyDecision.has_value())
        {
            return;
        }
        m_hostKeyDecision = UnknownHostKeyDecision::Reject;
    }
    m_hostKeyAvailable.notify_all();
}

void SshTerminalSession::queueInput(const QByteArray &bytes)
{
    if (bytes.isEmpty() || !m_running.load())
    {
        return;
    }
    queueByteCommand(InputCommand{.bytes = bytes, .enqueuedAt = std::chrono::steady_clock::now()},
                     static_cast<std::size_t>(bytes.size()));
}

void SshTerminalSession::queueKeyEvent(const terminal::TerminalKeyEvent &event)
{
    if (!m_running.load())
    {
        return;
    }
    bool queueFull = false;
    {
        std::scoped_lock lock(m_commandMutex);
        if (m_commands.size() >= maximumQueuedEvents)
        {
            queueFull = true;
        }
        else
        {
            m_commands.emplace_back(KeyCommand{.event = event, .enqueuedAt = std::chrono::steady_clock::now()});
        }
    }
    if (queueFull)
    {
        postStatus(tr("SSH input queue is full"));
        return;
    }
    signalCommandWake();
}

void SshTerminalSession::queueMouseEvent(const terminal::TerminalMouseEvent &event)
{
    if (!m_running.load())
    {
        return;
    }
    bool queueFull = false;
    {
        std::scoped_lock lock(m_commandMutex);
        auto *pending = m_commands.empty() ? nullptr : std::get_if<MouseCommand>(&m_commands.back());
        if (pending != nullptr && pending->event.action == terminal::TerminalMouseAction::motion
            && event.action == terminal::TerminalMouseAction::motion)
        {
            pending->event = event;
        }
        else if (m_commands.size() < maximumQueuedEvents)
        {
            m_commands.emplace_back(MouseCommand{.event = event});
        }
        else
        {
            queueFull = true;
        }
    }
    if (queueFull)
    {
        postStatus(tr("SSH input queue is full"));
        return;
    }
    signalCommandWake();
}

void SshTerminalSession::queueFocusEvent(const bool focused)
{
    if (!m_running.load())
    {
        return;
    }
    {
        std::scoped_lock lock(m_commandMutex);
        if (auto *pending = m_commands.empty() ? nullptr : std::get_if<FocusCommand>(&m_commands.back()))
        {
            pending->focused = focused;
        }
        else if (m_commands.size() < maximumQueuedEvents)
        {
            m_commands.emplace_back(FocusCommand{.focused = focused});
        }
        else
        {
            return;
        }
    }
    signalCommandWake();
}

void SshTerminalSession::queuePaste(const QByteArray &bytes)
{
    if (bytes.isEmpty() || !m_running.load())
    {
        return;
    }
    queueByteCommand(PasteCommand{.bytes = bytes}, static_cast<std::size_t>(bytes.size()));
}

bool SshTerminalSession::queueShellPath(const QString &path,
                                        const std::shared_ptr<terminal::SemanticTerminalObserver> &observer)
{
    if (!m_running.load() || !observer)
        return false;
    const auto generation = observer->promptInputGeneration();
    if (generation == 0)
        return false;
    const auto quoted = terminal::quoteRemoteUnixPathForPaste(path.toUtf8().toStdString());
    return quoted
           && queueByteCommand(PasteCommand{.bytes = QByteArray::fromStdString(*quoted),
                                            .promptObserver = observer,
                                            .promptGeneration = generation},
                               quoted->size());
}

std::expected<std::vector<std::byte>, std::error_code> SshTerminalSession::encodeQueuedPaste(const PasteCommand &paste)
{
    if (!pasteStillAtOriginalPrompt(paste))
        return std::unexpected(std::make_error_code(std::errc::operation_not_permitted));
    const auto bytes = std::as_bytes(std::span(paste.bytes.constData(), static_cast<std::size_t>(paste.bytes.size())));
    return m_engine->encodePaste(bytes, paste.promptObserver ? terminal::TerminalPasteTarget::shellPrompt
                                                             : terminal::TerminalPasteTarget::ordinary);
}

bool SshTerminalSession::pasteStillAtOriginalPrompt(const PasteCommand &paste) const
{
    if (!paste.promptObserver)
        return true;
    const auto marker = paste.promptObserver->promptInputMarker();
    return marker.generation == paste.promptGeneration && marker.observedAt > m_lastPromptControlInput;
}

void SshTerminalSession::notePromptControlInput(const std::span<const char> bytes)
{
    if (std::ranges::any_of(bytes, [](const char ch) {
            const auto code = static_cast<unsigned char>(ch);
            return code < 0x20 || code == 0x7f;
        }))
        m_lastPromptControlInput = std::chrono::steady_clock::now();
}

bool SshTerminalSession::queueByteCommand(Command command, const std::size_t byteCount)
{
    std::scoped_lock lock(m_commandMutex);
    if (byteCount > maximumQueuedInputBytes - std::min(m_queuedInputBytes, maximumQueuedInputBytes))
    {
        postStatus(tr("SSH input queue is full"));
        return false;
    }
    m_queuedInputBytes += byteCount;
    m_commands.emplace_back(std::move(command));
    signalCommandWake();
    return true;
}

void SshTerminalSession::requestResize(const quint16 columns, const quint16 rows, const quint32 cellWidthPixels,
                                       const quint32 cellHeightPixels)
{
    const terminal::TerminalGeometry geometry{
        .columns = columns,
        .rows = rows,
        .cellWidthPixels = cellWidthPixels,
        .cellHeightPixels = cellHeightPixels,
    };
    if (!geometry.valid())
    {
        return;
    }

    std::scoped_lock lock(m_commandMutex);
    if (!m_acceptingResize)
        return;
    m_requestedGeometry = geometry;
    if (!m_commands.empty() && std::holds_alternative<terminal::TerminalGeometry>(m_commands.back()))
    {
        m_commands.back() = geometry;
    }
    else
    {
        m_commands.emplace_back(geometry);
    }
    signalCommandWake();
}

void SshTerminalSession::requestScroll(const int rows)
{
    if (rows == 0 || (!m_viewAvailable.load() && !m_running.load()))
    {
        return;
    }

    std::scoped_lock lock(m_commandMutex);
    if (!m_commands.empty())
    {
        if (auto *pending = std::get_if<ScrollCommand>(&m_commands.back()))
        {
            pending->rows += rows;
            signalCommandWake();
            return;
        }
    }
    m_commands.emplace_back(ScrollCommand{.rows = rows});
    signalCommandWake();
}

void SshTerminalSession::requestSelection(const quint16 startColumn, const quint16 startRow, const quint16 endColumn,
                                          const quint16 endRow, const bool rectangular)
{
    if (!m_viewAvailable.load() && !m_running.load())
    {
        return;
    }

    SelectionCommand command{
        .selection =
            terminal::TerminalSelection{
                .start = {.column = startColumn, .row = startRow},
                .end = {.column = endColumn, .row = endRow},
                .rectangular = rectangular,
            },
    };
    std::scoped_lock lock(m_commandMutex);
    if (!m_commands.empty() && std::holds_alternative<SelectionCommand>(m_commands.back()))
    {
        m_commands.back() = command;
        signalCommandWake();
        return;
    }
    m_commands.emplace_back(command);
    signalCommandWake();
}

void SshTerminalSession::requestSelectionGesture(const terminal::TerminalSelectionGesture &gesture)
{
    if (!m_viewAvailable.load() && !m_running.load())
    {
        return;
    }

    SelectionGestureCommand command{.gesture = gesture};
    std::scoped_lock lock(m_commandMutex);
    auto *pending = m_commands.empty() ? nullptr : std::get_if<SelectionGestureCommand>(&m_commands.back());
    if (pending != nullptr && pending->gesture.type == gesture.type
        && (gesture.type == terminal::TerminalSelectionGestureType::drag
            || gesture.type == terminal::TerminalSelectionGestureType::autoscrollTick))
    {
        if (gesture.type == terminal::TerminalSelectionGestureType::autoscrollTick)
        {
            const bool sameDirection = pending->gesture.scrollRows != 0 && gesture.scrollRows != 0
                                       && ((pending->gesture.scrollRows > 0) == (gesture.scrollRows > 0));
            if (sameDirection)
            {
                command.gesture.scrollRows = std::clamp(pending->gesture.scrollRows + gesture.scrollRows, -64, 64);
            }
        }
        *pending = std::move(command);
    }
    else
    {
        m_commands.emplace_back(std::move(command));
    }
    signalCommandWake();
}

void SshTerminalSession::requestCopyModeAction(const terminal::TerminalCopyModeAction &action)
{
    queueCommand(CopyModeCommand{.action = action});
}

void SshTerminalSession::setColorScheme(const terminal::TerminalColorScheme &scheme)
{
    if (m_colorScheme == scheme)
    {
        return;
    }
    m_colorScheme = scheme;
    queueCommand(ColorSchemeCommand{.scheme = scheme});
}

void SshTerminalSession::setHistoryLines(const int lines)
{
    if (lines < 0 || lines > 1000000 || m_historyLines == lines)
        return;
    m_historyLines = lines;
    queueCommand(HistoryLimitCommand{.lines = lines});
}

void SshTerminalSession::queueCommand(Command command)
{
    if (!m_viewAvailable.load() && !m_running.load())
    {
        return;
    }
    std::scoped_lock lock(m_commandMutex);
    m_commands.emplace_back(std::move(command));
    signalCommandWake();
}

void SshTerminalSession::selectAll()
{
    queueCommand(SelectAllCommand{});
}

void SshTerminalSession::clearSelection()
{
    queueCommand(SelectionCommand{});
}

void SshTerminalSession::copySelection()
{
    queueCommand(CopyCommand{});
}

void SshTerminalSession::requestSelectedText()
{
    queueCommand(SelectedTextCommand{});
}

void SshTerminalSession::search(const QString &query, const bool backwards, const bool caseSensitive)
{
    queueCommand(SearchCommand{
        .query = query.toUtf8(),
        .direction =
            backwards ? terminal::TerminalSearchDirection::backward : terminal::TerminalSearchDirection::forward,
        .caseSensitive = caseSensitive,
    });
}

std::expected<ztermy::terminal::TerminalScrollbackPage, std::error_code>
SshTerminalSession::scrollbackPage(const ztermy::terminal::TerminalScrollbackRequest request) const
{
    if ((!m_viewAvailable.load() && !m_running.load()) || m_engine == nullptr)
    {
        return std::unexpected(std::make_error_code(std::errc::not_connected));
    }
    return m_engine->scrollbackPage(request);
}

void SshTerminalSession::clearSearch()
{
    queueCommand(ClearSearchCommand{});
}

void SshTerminalSession::setEncoding(const QString &encoding)
{
    const auto parsed = terminal::terminalEncodingFromToken(encoding);
    if (!parsed || !m_running.load())
    {
        return;
    }
    queueByteCommand(EncodingCommand{.encoding = *parsed}, 0);
}

void SshTerminalSession::setRemoteTelemetryVisible(const bool visible)
{
    m_telemetryRequestedVisible.store(visible);
    if (!m_running.load())
    {
        return;
    }
    std::scoped_lock lock(m_commandMutex);
    m_commands.emplace_back(TelemetryVisibilityCommand{.visible = visible});
    signalCommandWake();
}

void SshTerminalSession::refreshRemoteTelemetry()
{
    if (!m_running.load())
    {
        return;
    }
    std::scoped_lock lock(m_commandMutex);
    m_commands.emplace_back(TelemetryRefreshCommand{});
    signalCommandWake();
}

void SshTerminalSession::run(SshConnectionRequest &request, const terminal::TerminalGeometry geometry,
                             const std::stop_token &stopToken)
{
    SshConnectionState state;
    const auto connectionStartedAt = std::chrono::steady_clock::now();
    auto previousPhaseAt = connectionStartedAt;
    auto previousPhase = SshConnectionPhase::Resolving;
    auto tracePhase = [&previousPhaseAt, &previousPhase, connectionStartedAt](const SshConnectionPhase phase) mutable {
        const auto now = std::chrono::steady_clock::now();
        logConnectionTiming(phase, previousPhase,
                            std::chrono::duration_cast<std::chrono::milliseconds>(now - previousPhaseAt),
                            std::chrono::duration_cast<std::chrono::milliseconds>(now - connectionStartedAt));
        previousPhaseAt = now;
        previousPhase = phase;
    };
    tracePhase(SshConnectionPhase::Resolving);
    const auto finishFailure = [this, &state, &tracePhase](const SshFailureKind failure,
                                                           const QString &status = QString{}) {
        failState(state, failure);
        tracePhase(state.phase());
        postFailure(failure);
        finishWorker(status.isEmpty() ? sshFailureStatus(failure) : status, state.phase());
    };

    startState(state);
    const SshConnectionCallbacks callbacks{
        .phaseChanged =
            [this, &state, &tracePhase](const SshConnectionPhase phase) {
                advanceState(state, phase);
                tracePhase(state.phase());
                postPhase(state.phase());
                switch (phase)
                {
                    case SshConnectionPhase::Connecting:
                        postStatus(tr("Connecting to SSH host"));
                        break;
                    case SshConnectionPhase::Handshaking:
                        postStatus(tr("Negotiating SSH connection"));
                        break;
                    case SshConnectionPhase::VerifyingHostKey:
                        postStatus(tr("Verifying SSH host key"));
                        break;
                    case SshConnectionPhase::AwaitingHostKeyConfirmation:
                        postStatus(tr("SSH host key confirmation required"));
                        break;
                    case SshConnectionPhase::Authenticating:
                        postStatus(tr("Authenticating SSH session"));
                        break;
                    case SshConnectionPhase::Disconnected:
                    case SshConnectionPhase::Resolving:
                    case SshConnectionPhase::OpeningChannel:
                    case SshConnectionPhase::Connected:
                    case SshConnectionPhase::Closing:
                    case SshConnectionPhase::Failed:
                        break;
                }
            },
        .confirmUnknownHostKey = [this, &stopToken](const QString &endpoint, const QString &algorithm,
                                                    const QString &fingerprint) -> UnknownHostKeyDecision {
            {
                std::scoped_lock lock(m_hostKeyMutex);
                m_hostKeyDecision.reset();
                m_awaitingHostKey = true;
            }
            postHostKeyConfirmation(endpoint, algorithm, fingerprint);

            std::unique_lock lock(m_hostKeyMutex);
            const bool decided = m_hostKeyAvailable.wait(lock, stopToken, [this] {
                return m_hostKeyDecision.has_value();
            });
            m_awaitingHostKey = false;
            return decided ? *m_hostKeyDecision : UnknownHostKeyDecision::Reject;
        },
        .hostKeyChanged =
            [this](const QString &endpoint, const QString &algorithm, const QString &fingerprint) {
                postHostKeyChange(endpoint, algorithm, fingerprint);
            },
    };

    auto connection = establishAuthenticatedSshConnection(request, callbacks, stopToken);
    if (!connection)
    {
        const QString status = connection.error().reason == SshBootstrapErrorReason::KnownHostsSaveFailed
                                   ? tr("SSH host key could not be saved")
                                   : QString{};
        finishFailure(connection.error().failure, status);
        return;
    }
    auto transport = std::move(connection->transport);
    auto session = std::move(connection->session);
    terminal::WindowsTerminalTextCodec textCodec;

    const auto environment = terminalEnvironment(request.sessionOptions.environment);

    if (request.sessionOptions.keepaliveIntervalSeconds > 0)
    {
        auto configured = session->configureKeepalive(request.sessionOptions.keepaliveIntervalSeconds);
        if (!configured)
        {
            finishFailure(sshFailureFromTransport(configured.error()));
            return;
        }
    }

    advanceState(state, SshConnectionPhase::OpeningChannel);
    tracePhase(state.phase());
    postPhase(state.phase());
    postStatus(tr("Opening SSH terminal"));
    auto openingGeometry = geometry;
    {
        std::scoped_lock lock(m_commandMutex);
        openingGeometry = m_requestedGeometry;
    }
    if (const std::error_code error = m_engine->resize(openingGeometry))
    {
        finishFailure(SshFailureKind::ProtocolError, tr("SSH terminal state resize failed"));
        return;
    }
    auto open = session->openTerminal(
        *transport, openingGeometry.columns, openingGeometry.rows, request.sessionOptions.terminalType, environment,
        std::chrono::seconds(request.sessionOptions.terminalOpenTimeoutSeconds), stopToken);
    if (!open)
    {
        const SshFailureKind failure = sshFailureFromTransport(open.error(), true);
        finishFailure(failure);
        return;
    }

    const std::vector<QByteArray> startupFrames = startupCommandFrames(request.sessionOptions);
    for (std::size_t index = 0; index < startupFrames.size(); ++index)
    {
        const auto encoded = textCodec.encodeRemote(startupFrames[index]);
        if (!encoded)
        {
            finishFailure(SshFailureKind::ProtocolError, tr("SSH startup command could not be encoded"));
            return;
        }
        const auto bytes = std::span(encoded->constData(), static_cast<std::size_t>(encoded->size()));
        auto written = session->writeTerminal(*transport, bytes, 10s, stopToken);
        if (!written)
        {
            finishFailure(sshFailureFromTransport(written.error()), tr("SSH startup command failed"));
            return;
        }
        if (request.sessionOptions.startupCommandMode == SshStartupCommandMode::LineDelay
            && index + 1 < startupFrames.size()
            && !waitForStartupLineDelay(std::chrono::milliseconds(request.sessionOptions.startupLineDelayMilliseconds),
                                        stopToken))
        {
            finishFailure(SshFailureKind::Cancelled);
            return;
        }
    }

    advanceState(state, SshConnectionPhase::Connected);
    tracePhase(state.phase());
    postPhase(state.phase());
    postStatus(tr("SSH terminal connected"));
    m_running.store(true);
    postRunning(true);
    publishSnapshot();

    std::array<char, std::size_t{64} * 1024U> readBuffer{};
    std::array<char, std::size_t{64} * 1024U> auxiliaryBuffer{};
    telemetry::Scheduler telemetryScheduler;
    telemetry::Accumulator telemetryAccumulator;
    bool activeTelemetry = false;
    bool activeTelemetryIncludesDetails = false;
    QByteArray remoteTelemetryOutput;
    std::chrono::steady_clock::time_point remoteTelemetryStarted{};
    std::chrono::steady_clock::time_point remoteTelemetryDeadline{};
    const auto connectedAt = std::chrono::steady_clock::now();
    // libssh2 clamps one second to two seconds; use the same interval for the deadline.
    const auto keepaliveInterval =
        std::chrono::seconds((std::max)(request.sessionOptions.keepaliveIntervalSeconds, std::uint16_t{2}));
    const auto keepaliveTimeout = keepaliveInterval * request.sessionOptions.keepaliveFailureThreshold;
    auto nextKeepalive = connectedAt;
    auto lastKeepaliveReceive = session->lastReceivedAt();
    std::optional<std::chrono::steady_clock::time_point> unansweredKeepaliveSince;
    std::uint8_t consecutiveKeepaliveFailures = 0;
    telemetryScheduler.setVisible(m_telemetryRequestedVisible.load(), std::chrono::steady_clock::now());
    postRemoteTelemetryState(telemetryScheduler.visible() ? QStringLiteral("loading") : QStringLiteral("paused"));

    const auto consumeOutput = [&](const std::span<const char> output) {
        const QByteArray decodedBytes = textCodec.decodeRemote(std::as_bytes(output));
        const auto bytes =
            std::as_bytes(std::span(decodedBytes.constData(), static_cast<std::size_t>(decodedBytes.size())));
        if (m_outputSink)
            m_outputSink->append(bytes);
        if (const std::error_code error = m_engine->feed(bytes))
        {
            finishFailure(SshFailureKind::ProtocolError, tr("SSH terminal parser failed"));
            return false;
        }
        const std::vector<std::byte> ptyWrite = m_engine->takePtyWrite();
        if (!ptyWrite.empty())
        {
            const auto response = std::span(reinterpret_cast<const char *>(ptyWrite.data()), ptyWrite.size());
            if (auto written = session->writeTerminal(*transport, response, 10s, stopToken); !written)
            {
                finishFailure(sshFailureFromTransport(written.error()));
                return false;
            }
        }
        if (std::optional<std::string> clipboardWrite = m_engine->takeClipboardWrite())
            emit clipboardTextReady(QString::fromUtf8(*clipboardWrite));
        if (m_engine->synchronizedOutput())
        {
            if (m_synchronizedOutputStartedNanoseconds.load(std::memory_order_relaxed) == 0)
            {
                const auto started = std::chrono::duration_cast<std::chrono::nanoseconds>(
                                         std::chrono::steady_clock::now().time_since_epoch())
                                         .count();
                m_synchronizedOutputStartedNanoseconds.store(started, std::memory_order_release);
                scheduleSynchronizedOutputFallback(started);
            }
        }
        else
            m_synchronizedOutputStartedNanoseconds.store(0, std::memory_order_release);
        publishSnapshot(false);
        return true;
    };
    const auto drainPendingOutput = [&] {
        // Never wait for future output or let a continuously printing peer
        // starve keyboard input. Parse ready mode changes before mouse encoding.
        for (std::size_t reads = 0; reads < 32; ++reads)
        {
            const auto read = session->pollTerminal(*transport, readBuffer, stopToken);
            if (!read)
            {
                finishFailure(sshFailureFromTransport(read.error()));
                return false;
            }
            if (!*read)
                return true;
            if (**read == 0)
            {
                finishFailure(SshFailureKind::RemoteClosed);
                return false;
            }
            if (!consumeOutput(std::span(readBuffer).first(**read)))
                return false;
        }
        return true;
    };

    while (!stopToken.stop_requested())
    {
        if (!drainPendingOutput())
            return;
        std::deque<Command> commands;
        {
            std::scoped_lock lock(m_commandMutex);
            commands.swap(m_commands);
            m_queuedInputBytes = 0;
            if (!m_commandWakeEvent.reset())
            {
                finishFailure(SshFailureKind::ProtocolError, tr("SSH command wake event failed"));
                return;
            }
        }

        for (const Command &command : commands)
        {
            if (std::holds_alternative<SnapshotRequestCommand>(command))
            {
                publishSnapshotIfDirty();
                continue;
            }
            if (const auto *encoding = std::get_if<EncodingCommand>(&command))
            {
                textCodec.setEncoding(encoding->encoding);
                continue;
            }
            if (const auto *input = std::get_if<InputCommand>(&command))
            {
                m_inputQueueLatency.record(std::chrono::steady_clock::now() - input->enqueuedAt);
                const std::error_code selectionError = m_engine->setSelection(std::nullopt);
                m_engine->scrollToBottom();
                if (selectionError)
                {
                    postStatus(tr("SSH terminal selection clear failed: %1")
                                   .arg(QString::fromStdString(selectionError.message())));
                }
                publishSnapshot();

                const auto encodedInput = textCodec.encodeRemote(input->bytes);
                if (!encodedInput)
                {
                    postStatus(tr("Terminal input could not be converted to the selected encoding."));
                    continue;
                }
                const auto bytes = std::span(encodedInput->constData(), static_cast<std::size_t>(encodedInput->size()));
                notePromptControlInput(bytes);
                auto written = session->writeTerminal(*transport, bytes, 10s, stopToken);
                if (!written)
                {
                    const SshFailureKind failure = sshFailureFromTransport(written.error());
                    finishFailure(failure);
                    return;
                }
                continue;
            }

            if (const auto *key = std::get_if<KeyCommand>(&command))
            {
                m_inputQueueLatency.record(std::chrono::steady_clock::now() - key->enqueuedAt);
                auto encoded = m_engine->encodeKey(key->event);
                if (!encoded)
                {
                    postStatus(tr("SSH terminal key encoding failed: %1")
                                   .arg(QString::fromStdString(encoded.error().message())));
                    continue;
                }
                if (encoded->empty())
                {
                    continue;
                }
                const std::error_code selectionError = m_engine->setSelection(std::nullopt);
                m_engine->scrollToBottom();
                if (selectionError)
                {
                    postStatus(tr("SSH terminal selection clear failed: %1")
                                   .arg(QString::fromStdString(selectionError.message())));
                }
                publishSnapshot();
                const QByteArray utf8(reinterpret_cast<const char *>(encoded->data()),
                                      static_cast<qsizetype>(encoded->size()));
                const auto remote = textCodec.encodeRemote(utf8);
                if (!remote)
                {
                    postStatus(tr("Terminal input could not be converted to the selected encoding."));
                    continue;
                }
                const auto bytes = std::span(remote->constData(), static_cast<std::size_t>(remote->size()));
                notePromptControlInput(bytes);
                auto written = session->writeTerminal(*transport, bytes, 10s, stopToken);
                if (!written)
                {
                    finishFailure(sshFailureFromTransport(written.error()));
                    return;
                }
                continue;
            }

            if (const auto *mouse = std::get_if<MouseCommand>(&command))
            {
                // A preceding key/paste can make a TUI exit. Its reset may
                // already be buffered by libssh2 while writing that input.
                if (!drainPendingOutput())
                    return;
                auto encoded = m_engine->encodeMouse(mouse->event);
                if (!encoded)
                {
                    postStatus(tr("SSH terminal mouse encoding failed: %1")
                                   .arg(QString::fromStdString(encoded.error().message())));
                    continue;
                }
                if (encoded->empty())
                {
                    continue;
                }
                const auto bytes = std::span(reinterpret_cast<const char *>(encoded->data()), encoded->size());
                auto written = session->writeTerminal(*transport, bytes, 10s, stopToken);
                if (!written)
                {
                    finishFailure(sshFailureFromTransport(written.error()));
                    return;
                }
                continue;
            }

            if (const auto *focus = std::get_if<FocusCommand>(&command))
            {
                auto encoded = m_engine->encodeFocus(focus->focused);
                if (!encoded)
                {
                    postStatus(tr("SSH terminal focus encoding failed: %1")
                                   .arg(QString::fromStdString(encoded.error().message())));
                    continue;
                }
                if (encoded->empty())
                {
                    continue;
                }
                const auto bytes = std::span(reinterpret_cast<const char *>(encoded->data()), encoded->size());
                auto written = session->writeTerminal(*transport, bytes, 10s, stopToken);
                if (!written)
                {
                    finishFailure(sshFailureFromTransport(written.error()));
                    return;
                }
                continue;
            }

            if (const auto *paste = std::get_if<PasteCommand>(&command))
            {
                if (!pasteStillAtOriginalPrompt(*paste))
                    continue;
                const std::error_code selectionError = m_engine->setSelection(std::nullopt);
                m_engine->scrollToBottom();
                if (selectionError)
                {
                    postStatus(tr("SSH terminal selection clear failed: %1")
                                   .arg(QString::fromStdString(selectionError.message())));
                }
                auto encoded = encodeQueuedPaste(*paste);
                if (!encoded)
                {
                    postStatus(
                        tr("SSH terminal paste failed: %1").arg(QString::fromStdString(encoded.error().message())));
                    continue;
                }
                publishSnapshot();

                const QByteArray utf8Paste(reinterpret_cast<const char *>(encoded->data()),
                                           static_cast<qsizetype>(encoded->size()));
                const auto remotePaste = textCodec.encodeRemote(utf8Paste);
                if (!remotePaste)
                {
                    postStatus(tr("Terminal paste could not be converted to the selected encoding."));
                    continue;
                }
                const auto encodedBytes =
                    std::span(remotePaste->constData(), static_cast<std::size_t>(remotePaste->size()));
                notePromptControlInput(
                    std::span(paste->bytes.constData(), static_cast<std::size_t>(paste->bytes.size())));
                auto written = session->writeTerminal(*transport, encodedBytes, 10s, stopToken);
                if (!written)
                {
                    const SshFailureKind failure = sshFailureFromTransport(written.error());
                    finishFailure(failure);
                    return;
                }
                continue;
            }

            if (handleViewCommand(command))
                continue;

            if (const auto *colorScheme = std::get_if<ColorSchemeCommand>(&command))
            {
                if (const std::error_code error = m_engine->setColorScheme(colorScheme->scheme))
                {
                    postStatus(tr("SSH terminal color scheme failed: %1").arg(QString::fromStdString(error.message())));
                    continue;
                }
                const std::vector<std::byte> ptyWrite = m_engine->takePtyWrite();
                if (!ptyWrite.empty())
                {
                    const auto response = std::span(reinterpret_cast<const char *>(ptyWrite.data()), ptyWrite.size());
                    if (auto written = session->writeTerminal(*transport, response, 10s, stopToken); !written)
                    {
                        finishFailure(sshFailureFromTransport(written.error()));
                        return;
                    }
                }
                publishSnapshot();
                continue;
            }

            if (const auto *visibility = std::get_if<TelemetryVisibilityCommand>(&command))
            {
                if (!visibility->visible && activeTelemetry)
                {
                    session->cancelAuxiliaryCommand();
                    activeTelemetry = false;
                    remoteTelemetryOutput.clear();
                }
                telemetryScheduler.setVisible(visibility->visible, std::chrono::steady_clock::now());
                postRemoteTelemetryState(visibility->visible ? QStringLiteral("loading") : QStringLiteral("paused"));
                continue;
            }

            if (std::holds_alternative<TelemetryRefreshCommand>(command))
            {
                if (activeTelemetry)
                {
                    session->cancelAuxiliaryCommand();
                    activeTelemetry = false;
                    remoteTelemetryOutput.clear();
                }
                telemetryScheduler.reset(std::chrono::steady_clock::now());
                postRemoteTelemetryState(QStringLiteral("loading"));
                continue;
            }

            const auto requested = std::get<terminal::TerminalGeometry>(command);
            auto resized = session->resizeTerminal(*transport, requested.columns, requested.rows, 5s, stopToken);
            if (!resized)
            {
                const SshFailureKind failure = sshFailureFromTransport(resized.error());
                finishFailure(failure);
                return;
            }
            if (const std::error_code error = m_engine->resize(requested))
            {
                finishFailure(SshFailureKind::ProtocolError, tr("SSH terminal state resize failed"));
                return;
            }
            publishSnapshot();
        }

        const auto telemetryNow = std::chrono::steady_clock::now();
        if (!activeTelemetry && !session->auxiliaryCommandActive() && telemetryScheduler.due(telemetryNow))
        {
            activeTelemetryIncludesDetails = telemetryScheduler.detailsDue(telemetryNow);
            const std::string_view command = telemetry::linuxRemoteTelemetryCommand(activeTelemetryIncludesDetails);
            auto started = session->startAuxiliaryCommand(command);
            if (!started)
            {
                telemetryScheduler.markFailed(telemetryNow);
                postRemoteTelemetryState(telemetryScheduler.suspended() ? QStringLiteral("suspended")
                                                                        : QStringLiteral("unavailable"));
            }
            else
            {
                telemetryScheduler.markStarted(telemetryNow);
                activeTelemetry = true;
                remoteTelemetryOutput.clear();
                remoteTelemetryStarted = telemetryNow;
                remoteTelemetryDeadline = telemetryNow + telemetry::Scheduler::probeTimeout;
                postRemoteTelemetryState(QStringLiteral("loading"));
            }
        }

        if (activeTelemetry)
        {
            const auto now = std::chrono::steady_clock::now();
            if (now >= remoteTelemetryDeadline)
            {
                session->cancelAuxiliaryCommand();
                activeTelemetry = false;
                remoteTelemetryOutput.clear();
                telemetryScheduler.markFailed(now);
                postRemoteTelemetryState(telemetryScheduler.suspended() ? QStringLiteral("suspended")
                                                                        : QStringLiteral("unavailable"));
            }
            else
            {
                auto polled = session->pollAuxiliaryCommand(auxiliaryBuffer);
                if (!polled)
                {
                    session->cancelAuxiliaryCommand();
                    activeTelemetry = false;
                    remoteTelemetryOutput.clear();
                    telemetryScheduler.markFailed(now);
                    postRemoteTelemetryState(telemetryScheduler.suspended() ? QStringLiteral("suspended")
                                                                            : QStringLiteral("unavailable"));
                }
                else if (polled->progress == AuxiliaryCommandProgress::Output)
                {
                    const auto bytesRead = static_cast<qsizetype>(polled->bytesRead);
                    const auto maximumBytes = static_cast<qsizetype>(telemetry::maximumProtocolBytes);
                    if (bytesRead > maximumBytes - remoteTelemetryOutput.size())
                    {
                        session->cancelAuxiliaryCommand();
                        activeTelemetry = false;
                        remoteTelemetryOutput.clear();
                        telemetryScheduler.markFailed(now);
                        postRemoteTelemetryState(telemetryScheduler.suspended() ? QStringLiteral("suspended")
                                                                                : QStringLiteral("unavailable"));
                    }
                    else
                    {
                        remoteTelemetryOutput.append(auxiliaryBuffer.data(), bytesRead);
                    }
                }
                else if (polled->progress == AuxiliaryCommandProgress::Completed)
                {
                    activeTelemetry = false;
                    const auto source = std::string_view(remoteTelemetryOutput.constData(),
                                                         static_cast<std::size_t>(remoteTelemetryOutput.size()));
                    auto parsed = telemetry::parseRemoteTelemetry(source);
                    if (!parsed || polled->exitStatus != 0)
                    {
                        telemetryScheduler.markFailed(now);
                        postRemoteTelemetryState(telemetryScheduler.suspended() ? QStringLiteral("suspended")
                                                                                : QStringLiteral("unavailable"));
                    }
                    else
                    {
                        const auto elapsed =
                            std::chrono::duration_cast<std::chrono::milliseconds>(now - remoteTelemetryStarted).count();
                        const auto latency = static_cast<std::uint32_t>(std::clamp<std::int64_t>(elapsed, 0, 60'000));
                        telemetry::Sample sample = telemetryAccumulator.consume(std::move(*parsed), latency, now);
                        telemetryScheduler.markSucceeded(now, activeTelemetryIncludesDetails);
                        postRemoteTelemetry(sample);
                        postRemoteTelemetryState(QStringLiteral("ready"));
                    }
                    remoteTelemetryOutput.clear();
                }
            }
        }

        if (session->lastReceivedAt() > lastKeepaliveReceive)
        {
            lastKeepaliveReceive = session->lastReceivedAt();
            unansweredKeepaliveSince.reset();
        }
        if (unansweredKeepaliveSince
            && std::chrono::steady_clock::now() - *unansweredKeepaliveSince >= keepaliveTimeout)
        {
            finishFailure(SshFailureKind::TimedOut, tr("SSH server did not respond to keepalive probes"));
            return;
        }

        if (request.sessionOptions.keepaliveIntervalSeconds > 0 && std::chrono::steady_clock::now() >= nextKeepalive)
        {
            const auto now = std::chrono::steady_clock::now();
            if (!unansweredKeepaliveSince)
                unansweredKeepaliveSince = now;
            auto keepalive = session->sendKeepalive();
            if (!keepalive)
            {
                ++consecutiveKeepaliveFailures;
                if (consecutiveKeepaliveFailures >= request.sessionOptions.keepaliveFailureThreshold)
                {
                    finishFailure(sshFailureFromTransport(keepalive.error()), tr("SSH keepalive failed"));
                    return;
                }
                nextKeepalive = now + keepaliveInterval;
            }
            else
            {
                consecutiveKeepaliveFailures = 0;
                nextKeepalive = now + std::chrono::seconds((std::max)(*keepalive, 1));
            }
        }

        auto read = session->readTerminal(*transport, readBuffer, 25ms, stopToken, m_commandWakeEvent.nativeHandle());
        if (!read)
        {
            if (read.error().kind == SshTransportErrorKind::TimedOut)
            {
                continue;
            }
            if (read.error().kind == SshTransportErrorKind::Cancelled && stopToken.stop_requested())
            {
                break;
            }
            if (read.error().kind == SshTransportErrorKind::Cancelled)
            {
                continue;
            }
            const SshFailureKind failure = sshFailureFromTransport(read.error());
            finishFailure(failure);
            return;
        }
        if (*read == 0)
        {
            finishFailure(SshFailureKind::RemoteClosed);
            return;
        }

        if (!consumeOutput(std::span(readBuffer).first(*read)))
            return;
    }

    requestClose(state);
    postPhase(state.phase());
    if (session->terminalOpen())
    {
        const auto close = session->closeTerminal(*transport, 2s);
        if (!close)
        {
            postStatus(tr("SSH terminal closed without a complete channel shutdown"));
        }
    }
    completeClose(state);
    finishWorker(tr("SSH terminal disconnected"), state.phase());
}

void SshTerminalSession::postStatus(const QString &status)
{
    if (QThread::currentThread() == thread())
    {
        deliverStatus(status);
        return;
    }
    if (!QMetaObject::invokeMethod(this, "deliverStatus", Qt::QueuedConnection, Q_ARG(QString, status)))
    {
        qCWarning(sshSessionLog) << "SSH status could not be queued to its owner thread";
    }
}

void SshTerminalSession::postPhase(const SshConnectionPhase phase)
{
    if (QThread::currentThread() == thread())
    {
        deliverPhase(phase);
        return;
    }
    if (!QMetaObject::invokeMethod(this, "deliverPhase", Qt::QueuedConnection,
                                   Q_ARG(ztermy::ssh::SshConnectionPhase, phase)))
    {
        qCWarning(sshSessionLog) << "SSH phase could not be queued to its owner thread";
    }
}

void SshTerminalSession::postFailure(const SshFailureKind failure)
{
    if (QThread::currentThread() == thread())
    {
        deliverFailure(failure);
        return;
    }
    if (!QMetaObject::invokeMethod(this, "deliverFailure", Qt::QueuedConnection,
                                   Q_ARG(ztermy::ssh::SshFailureKind, failure)))
    {
        qCWarning(sshSessionLog) << "SSH failure could not be queued to its owner thread";
    }
}

void SshTerminalSession::postRunning(const bool running)
{
    if (QThread::currentThread() == thread())
    {
        deliverRunning(running);
        return;
    }
    if (!QMetaObject::invokeMethod(this, "deliverRunning", Qt::QueuedConnection, Q_ARG(bool, running)))
    {
        qCWarning(sshSessionLog) << "SSH running state could not be queued to its owner thread";
    }
}

void SshTerminalSession::postHostKeyConfirmation(const QString &endpoint, const QString &algorithm,
                                                 const QString &fingerprint)
{
    if (QThread::currentThread() == thread())
    {
        deliverHostKeyConfirmation(endpoint, algorithm, fingerprint);
        return;
    }
    if (!QMetaObject::invokeMethod(this, "deliverHostKeyConfirmation", Qt::QueuedConnection, Q_ARG(QString, endpoint),
                                   Q_ARG(QString, algorithm), Q_ARG(QString, fingerprint)))
    {
        qCWarning(sshSessionLog) << "SSH host-key confirmation could not be queued to its owner thread";
    }
}

void SshTerminalSession::postHostKeyChange(const QString &endpoint, const QString &algorithm,
                                           const QString &fingerprint)
{
    if (QThread::currentThread() == thread())
    {
        deliverHostKeyChange(endpoint, algorithm, fingerprint);
        return;
    }
    if (!QMetaObject::invokeMethod(this, "deliverHostKeyChange", Qt::QueuedConnection, Q_ARG(QString, endpoint),
                                   Q_ARG(QString, algorithm), Q_ARG(QString, fingerprint)))
    {
        qCWarning(sshSessionLog) << "SSH host-key change could not be queued to its owner thread";
    }
}

void SshTerminalSession::postClipboardText(const QString &text)
{
    if (QThread::currentThread() == thread())
    {
        deliverClipboardText(text);
        return;
    }
    if (!QMetaObject::invokeMethod(this, "deliverClipboardText", Qt::QueuedConnection, Q_ARG(QString, text)))
    {
        qCWarning(sshSessionLog) << "SSH clipboard text could not be queued to its owner thread";
    }
}

void SshTerminalSession::postSelectedText(const QString &text)
{
    if (QThread::currentThread() == thread())
    {
        deliverSelectedText(text);
        return;
    }
    if (!QMetaObject::invokeMethod(this, "deliverSelectedText", Qt::QueuedConnection, Q_ARG(QString, text)))
    {
        qCWarning(sshSessionLog) << "SSH selected text could not be queued to its owner thread";
    }
}

void SshTerminalSession::postSearchResult(const QString &query, const quint32 current, const quint32 total,
                                          const bool wrapped)
{
    if (QThread::currentThread() == thread())
    {
        deliverSearchResult(query, current, total, wrapped);
        return;
    }
    if (!QMetaObject::invokeMethod(this, "deliverSearchResult", Qt::QueuedConnection, Q_ARG(QString, query),
                                   Q_ARG(quint32, current), Q_ARG(quint32, total), Q_ARG(bool, wrapped)))
    {
        qCWarning(sshSessionLog) << "SSH search result could not be queued to its owner thread";
    }
}

void SshTerminalSession::postRemoteTelemetry(const telemetry::Sample &sample)
{
    if (QThread::currentThread() == thread())
    {
        deliverRemoteTelemetry(sample);
        return;
    }
    if (!QMetaObject::invokeMethod(this, "deliverRemoteTelemetry", Qt::QueuedConnection,
                                   Q_ARG(ztermy::telemetry::Sample, sample)))
    {
        qCWarning(sshSessionLog) << "SSH telemetry result could not be queued to its owner thread";
    }
}

void SshTerminalSession::postRemoteTelemetryState(const QString &state)
{
    if (QThread::currentThread() == thread())
    {
        deliverRemoteTelemetryState(state);
        return;
    }
    if (!QMetaObject::invokeMethod(this, "deliverRemoteTelemetryState", Qt::QueuedConnection, Q_ARG(QString, state)))
    {
        qCWarning(sshSessionLog) << "SSH telemetry state could not be queued to its owner thread";
    }
}

void SshTerminalSession::finishWorker(const QString &status, const SshConnectionPhase phase)
{
    {
        std::scoped_lock lock(m_commandMutex);
        m_acceptingResize = m_viewAvailable.load();
    }
    logMetrics();
    // Last output before the disconnect may only be a dirty flag; the engine
    // is still owned by this worker, so build the final frame here.
    if (m_engine && m_engineDirty.load(std::memory_order_acquire))
    {
        buildSnapshot(true);
    }
    terminal::TerminalSnapshotPtr finalSnapshot;
    {
        std::scoped_lock lock(m_snapshotMutex);
        finalSnapshot = std::move(m_pendingSnapshot);
    }
    if (m_running.exchange(false))
    {
        // Normal delivery discards pending frames once running becomes false.
        // Transfer the last frame into the same owner-thread event as the exit.
        QTimer::singleShot(0, this, [this, finalSnapshot = std::move(finalSnapshot)] {
            if (finalSnapshot)
                emit snapshotReady(finalSnapshot);
            emit runningChanged(false);
        });
    }
    postPhase(phase);
    postStatus(status);
}

void SshTerminalSession::deliverStatus(const QString &status)
{
    emit statusChanged(status);
}

void SshTerminalSession::deliverPhase(const SshConnectionPhase phase)
{
    emit phaseChanged(phase);
}

void SshTerminalSession::deliverFailure(const SshFailureKind failure)
{
    emit failureOccurred(failure);
}

void SshTerminalSession::deliverRunning(const bool running)
{
    emit runningChanged(running);
}

void SshTerminalSession::deliverHostKeyConfirmation(const QString &endpoint, const QString &algorithm,
                                                    const QString &fingerprint)
{
    emit hostKeyConfirmationRequired(endpoint, algorithm, fingerprint);
}

void SshTerminalSession::deliverHostKeyChange(const QString &endpoint, const QString &algorithm,
                                              const QString &fingerprint)
{
    emit hostKeyChanged(endpoint, algorithm, fingerprint);
}

void SshTerminalSession::deliverClipboardText(const QString &text)
{
    emit clipboardTextReady(text);
}

void SshTerminalSession::deliverSelectedText(const QString &text)
{
    emit selectedTextReady(text);
}

void SshTerminalSession::deliverSearchResult(const QString &query, const quint32 current, const quint32 total,
                                             const bool wrapped)
{
    emit searchResultReady(query, current, total, wrapped);
}

void SshTerminalSession::deliverRemoteTelemetry(const telemetry::Sample &sample)
{
    emit remoteTelemetryReady(sample);
}

void SshTerminalSession::deliverRemoteTelemetryState(const QString &state)
{
    emit remoteTelemetryStateChanged(state);
}

void SshTerminalSession::signalCommandWake() noexcept
{
    m_viewCommandAvailable.notify_one();
    if (!m_commandWakeEvent.signal())
    {
        qCWarning(sshSessionLog) << "SSH command wake event could not be signaled";
    }
}

void SshTerminalSession::resetMetrics() noexcept
{
    m_inputQueueLatency.reset();
}

void SshTerminalSession::logMetrics() const
{
    const diagnostics::LatencySummary inputQueueLatency = m_inputQueueLatency.summary();
    qCInfo(sshSessionLog) << "SSH session metrics"
                          << "inputQueueSamples=" << inputQueueLatency.count
                          << "inputQueueP50Us=" << inputQueueLatency.p50UpperBoundMicroseconds
                          << "inputQueueP95Us=" << inputQueueLatency.p95UpperBoundMicroseconds
                          << "inputQueueP99Us=" << inputQueueLatency.p99UpperBoundMicroseconds
                          << "inputQueueMaxUs=" << inputQueueLatency.maxMicroseconds;
}

} // namespace ztermy::ssh
