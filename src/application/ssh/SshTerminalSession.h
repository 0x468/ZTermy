#pragma once

#include "application/ssh/SshConnectionBootstrap.h"
#include "application/ssh/SshConnectionRequest.h"
#include "core/diagnostics/LatencyHistogram.h"
#include "domain/ssh/SshConnectionState.h"
#include "domain/telemetry/RemoteTelemetry.h"
#include "domain/terminal/TerminalEngine.h"
#include "domain/terminal/TerminalOutputSink.h"
#include "infrastructure/ssh/WindowsTcpSocket.h"
#include "platform/windows/WindowsTerminalTextCodec.h"

#include <QByteArray>
#include <QObject>
#include <QString>
#include <QTimer>

#include <atomic>
#include <chrono>
#include <condition_variable>
#include <cstdint>
#include <deque>
#include <memory>
#include <mutex>
#include <optional>
#include <system_error>
#include <thread>
#include <variant>

namespace ztermy::terminal
{
class GhosttyTerminalEngine;
class SemanticTerminalObserver;
} // namespace ztermy::terminal

namespace ztermy::ssh
{

[[nodiscard]] QString sshFailureStatus(SshFailureKind failure);

class SshTerminalSession final : public QObject
{
    Q_OBJECT

public:
    explicit SshTerminalSession(QObject *parent = nullptr);
    ~SshTerminalSession() override;

    SshTerminalSession(const SshTerminalSession &) = delete;
    SshTerminalSession &operator=(const SshTerminalSession &) = delete;

    [[nodiscard]] std::error_code start(SshConnectionRequest request, terminal::TerminalGeometry geometry,
                                        bool retainHistory = false);
    void stop() noexcept;
    void requestStop();
    [[nodiscard]] bool stopFinished() const noexcept { return m_stopFinished.load(); }
    void setOutputSink(const std::shared_ptr<terminal::TerminalOutputSink> &sink);
    void setColorScheme(const terminal::TerminalColorScheme &scheme);
    void setHistoryLines(int lines);
    [[nodiscard]] bool queueShellPath(const QString &path,
                                      const std::shared_ptr<terminal::SemanticTerminalObserver> &observer);
    [[nodiscard]] diagnostics::LatencySummary inputQueueLatencySummary() const noexcept;

public slots:
    void confirmHostKey(bool remember);
    void rejectHostKey();
    void queueInput(const QByteArray &bytes);
    void queueKeyEvent(const ztermy::terminal::TerminalKeyEvent &event);
    void queueMouseEvent(const ztermy::terminal::TerminalMouseEvent &event);
    void queueFocusEvent(bool focused);
    void queuePaste(const QByteArray &bytes);
    void requestResize(quint16 columns, quint16 rows, quint32 cellWidthPixels, quint32 cellHeightPixels);
    void requestScroll(int rows);
    void requestSelection(quint16 startColumn, quint16 startRow, quint16 endColumn, quint16 endRow, bool rectangular);
    void requestSelectionGesture(const ztermy::terminal::TerminalSelectionGesture &gesture);
    void requestCopyModeAction(const ztermy::terminal::TerminalCopyModeAction &action);
    void selectAll();
    void clearSelection();
    void copySelection();
    void requestSelectedText();
    void search(const QString &query, bool backwards, bool caseSensitive);
    void clearSearch();
    [[nodiscard]] std::expected<ztermy::terminal::TerminalScrollbackPage, std::error_code>
    scrollbackPage(ztermy::terminal::TerminalScrollbackRequest request) const;
    void setEncoding(const QString &encoding);
    void setRemoteTelemetryVisible(bool visible);
    void refreshRemoteTelemetry();

signals:
    void snapshotReady(ztermy::terminal::TerminalSnapshotPtr snapshot);
    void clipboardTextReady(const QString &text);
    void selectedTextReady(const QString &text);
    void statusChanged(const QString &status);
    void runningChanged(bool running);
    void phaseChanged(ztermy::ssh::SshConnectionPhase phase);
    void failureOccurred(ztermy::ssh::SshFailureKind failure);
    void hostKeyConfirmationRequired(const QString &endpoint, const QString &algorithm, const QString &fingerprint);
    void hostKeyChanged(const QString &endpoint, const QString &algorithm, const QString &fingerprint);
    void searchResultReady(const QString &query, quint32 current, quint32 total, bool wrapped);
    void remoteTelemetryReady(const ztermy::telemetry::Sample &sample);
    void remoteTelemetryStateChanged(const QString &state);

private slots:
    void scheduleLatestSnapshotDelivery();
    void deliverLatestSnapshot();
    void deliverStatus(const QString &status);
    void deliverPhase(ztermy::ssh::SshConnectionPhase phase);
    void deliverFailure(ztermy::ssh::SshFailureKind failure);
    void deliverRunning(bool running);
    void deliverHostKeyConfirmation(const QString &endpoint, const QString &algorithm, const QString &fingerprint);
    void deliverHostKeyChange(const QString &endpoint, const QString &algorithm, const QString &fingerprint);
    void deliverClipboardText(const QString &text);
    void deliverSelectedText(const QString &text);
    void deliverSearchResult(const QString &query, quint32 current, quint32 total, bool wrapped);
    void deliverRemoteTelemetry(const ztermy::telemetry::Sample &sample);
    void deliverRemoteTelemetryState(const QString &state);

private:
    friend class SshTerminalSessionTestPeer;
    struct InputCommand final
    {
        QByteArray bytes;
        std::chrono::steady_clock::time_point enqueuedAt;
    };
    struct PasteCommand final
    {
        QByteArray bytes;
        std::shared_ptr<terminal::SemanticTerminalObserver> promptObserver;
        std::uint64_t promptGeneration = 0;
    };
    struct KeyCommand final
    {
        terminal::TerminalKeyEvent event;
        std::chrono::steady_clock::time_point enqueuedAt;
    };
    struct MouseCommand final
    {
        terminal::TerminalMouseEvent event;
    };
    struct FocusCommand final
    {
        bool focused = false;
    };
    struct ScrollCommand final
    {
        int rows = 0;
    };
    struct SelectionCommand final
    {
        std::optional<terminal::TerminalSelection> selection;
    };
    struct SelectionGestureCommand final
    {
        terminal::TerminalSelectionGesture gesture;
    };
    struct CopyModeCommand final
    {
        terminal::TerminalCopyModeAction action;
    };
    struct SelectAllCommand final
    {
    };
    struct CopyCommand final
    {
    };
    struct SelectedTextCommand final
    {
    };
    struct SearchCommand final
    {
        QByteArray query;
        terminal::TerminalSearchDirection direction = terminal::TerminalSearchDirection::forward;
        bool caseSensitive = false;
    };
    struct ClearSearchCommand final
    {
    };
    struct ColorSchemeCommand final
    {
        terminal::TerminalColorScheme scheme;
    };
    struct HistoryLimitCommand final
    {
        int lines = 10000;
    };
    struct EncodingCommand final
    {
        terminal::TerminalEncoding encoding = terminal::TerminalEncoding::Utf8;
    };
    struct TelemetryVisibilityCommand final
    {
        bool visible = false;
    };
    struct TelemetryRefreshCommand final
    {
    };
    // Queued by the delivery timer when output arrived while a snapshot was
    // still waiting for delivery; the worker builds the next frame off the
    // timer cadence instead of once per socket read.
    struct SnapshotRequestCommand final
    {
    };

    using Command = std::variant<InputCommand, PasteCommand, KeyCommand, MouseCommand, FocusCommand,
                                 terminal::TerminalGeometry, ScrollCommand, SelectionCommand, SelectionGestureCommand,
                                 CopyModeCommand, SelectAllCommand, CopyCommand, SelectedTextCommand, SearchCommand,
                                 ClearSearchCommand, ColorSchemeCommand, HistoryLimitCommand, EncodingCommand,
                                 TelemetryVisibilityCommand, TelemetryRefreshCommand, SnapshotRequestCommand>;

    bool queueByteCommand(Command command, std::size_t byteCount);
    [[nodiscard]] std::expected<std::vector<std::byte>, std::error_code> encodeQueuedPaste(const PasteCommand &paste);
    [[nodiscard]] bool pasteStillAtOriginalPrompt(const PasteCommand &paste) const;
    void notePromptControlInput(std::span<const char> bytes);
    void queueCommand(Command command);
    void run(SshConnectionRequest &request, terminal::TerminalGeometry geometry, const std::stop_token &stopToken);
    void readOnlyLoop(const std::stop_token &stopToken);
    void stopImpl(bool discardHistory) noexcept;
    [[nodiscard]] bool importRetainedHistory(const terminal::GhosttyTerminalEngine &previous,
                                             terminal::TerminalGeometry geometry);
    [[nodiscard]] bool handleViewCommand(const Command &command);
    void publishSnapshot(bool hostInteraction = true);
    void publishSnapshotIfDirty();
    void buildSnapshot(bool force = false);
    void scheduleSynchronizedOutputFallback(std::int64_t startedNanoseconds);
    void postStatus(const QString &status);
    void postPhase(SshConnectionPhase phase);
    void postFailure(SshFailureKind failure);
    void postRunning(bool running);
    void postHostKeyConfirmation(const QString &endpoint, const QString &algorithm, const QString &fingerprint);
    void postHostKeyChange(const QString &endpoint, const QString &algorithm, const QString &fingerprint);
    void postClipboardText(const QString &text);
    void postSelectedText(const QString &text);
    void postSearchResult(const QString &query, quint32 current, quint32 total, bool wrapped);
    void postRemoteTelemetry(const telemetry::Sample &sample);
    void postRemoteTelemetryState(const QString &state);
    void finishWorker(const QString &status, SshConnectionPhase phase);
    void signalCommandWake() noexcept;
    void resetMetrics() noexcept;
    void logMetrics() const;

    static constexpr std::size_t maximumQueuedInputBytes = std::size_t{1024} * 1024;
    static constexpr std::size_t maximumQueuedEvents = 4096;

    std::unique_ptr<terminal::GhosttyTerminalEngine> m_engine;
    std::shared_ptr<terminal::TerminalOutputSink> m_outputSink;
    std::chrono::steady_clock::time_point m_lastPromptControlInput = std::chrono::steady_clock::time_point::min();
    std::optional<terminal::TerminalColorScheme> m_colorScheme;
    int m_historyLines = 10000;
    std::jthread m_worker;
    std::jthread m_stopThread;
    std::atomic_bool m_stopFinished = true;

    std::mutex m_commandMutex;
    std::condition_variable_any m_viewCommandAvailable;
    std::deque<Command> m_commands;
    // Resize is meaningful during bootstrap too; ordinary terminal input is not.
    bool m_acceptingResize = false;
    terminal::TerminalGeometry m_requestedGeometry;
    std::size_t m_queuedInputBytes = 0;
    WindowsWaitEvent m_commandWakeEvent;

    std::mutex m_hostKeyMutex;
    std::condition_variable_any m_hostKeyAvailable;
    std::optional<UnknownHostKeyDecision> m_hostKeyDecision;
    bool m_awaitingHostKey = false;

    std::mutex m_snapshotMutex;
    terminal::TerminalSnapshotPtr m_pendingSnapshot;
    QTimer m_snapshotDeliveryTimer;
    std::atomic_bool m_snapshotDeliveryScheduled = false;
    std::atomic_bool m_engineDirty = false;
    std::atomic<std::int64_t> m_synchronizedOutputStartedNanoseconds = 0;
    std::atomic_bool m_running = false;
    std::atomic_bool m_viewAvailable = false;
    std::atomic_bool m_telemetryRequestedVisible = false;
    diagnostics::LatencyHistogram m_inputQueueLatency;
};

} // namespace ztermy::ssh

Q_DECLARE_METATYPE(ztermy::ssh::SshConnectionPhase)
Q_DECLARE_METATYPE(ztermy::telemetry::Sample)
