#include "application/AppController.h"
#include "application/ApplicationInstance.h"
#include "application/ai/AiConversationHistoryModel.h"
#include "application/ai/AiConversationModel.h"
#include "application/logging/ConnectionHistoryController.h"
#include "core/config/ApplicationSettings.h"
#include "infrastructure/security/PortableCredentialVault.h"
#include "infrastructure/ssh/SshProfileStore.h"
#include "infrastructure/workbench/WorkspaceStateStore.h"
#include "platform/windows/WindowsCredentialVault.h"
#include "ui/terminal/TerminalKeywordHighlighter.h"

#include <QColor>
#include <QCoreApplication>
#include <QDateTime>
#include <QDir>
#include <QFile>
#include <QFileInfo>
#include <QHostAddress>
#include <QImage>
#include <QJsonArray>
#include <QJsonDocument>
#include <QProcess>
#include <QScopeGuard>
#include <QSet>
#include <QSignalSpy>
#include <QTcpServer>
#include <QTcpSocket>
#include <QTemporaryDir>
#include <QTest>
#include <QTimer>
#include <QTranslator>
#include <QUrl>
#include <QUuid>
#include <QVariantMap>

#include <array>
#include <future>
#include <ranges>
#include <span>
#include <vector>

namespace
{

struct FakeLocalSessionState final
{
    QList<ztermy::terminal::LocalTerminalLaunchSpec> launchSpecs;
    int starts = 0;
    int stops = 0;
    QList<QByteArray> inputs;
    std::vector<ztermy::terminal::TerminalKeyEvent> keyEvents;
    std::vector<ztermy::terminal::TerminalMouseEvent> mouseEvents;
    std::vector<bool> focusEvents;
    QList<QByteArray> pastes;
    QString selectedText;
    QString searchQuery;
    std::vector<std::string> scrollbackLines{"fake scrollback line"};
    std::size_t scrollbackLineCount = 0;
    std::shared_ptr<ztermy::terminal::TerminalOutputSink> outputSink;
    int selectedTextRequests = 0;
    int searchRequests = 0;
    bool deferSelectedText = false;
    bool searchBackwards = false;
    bool searchCaseSensitive = false;
    std::error_code startError;
    std::vector<ztermy::terminal::TerminalGeometry> startGeometries;
    int colorSchemes = 0;
    int historyLines = 10000;
};

class FakeLocalTerminalSession final : public ztermy::terminal::LocalTerminalSessionBackend
{
public:
    explicit FakeLocalTerminalSession(std::shared_ptr<FakeLocalSessionState> state) : m_state(std::move(state)) {}
    void setLaunchSpec(const ztermy::terminal::LocalTerminalLaunchSpec &spec) override
    {
        m_state->launchSpecs.push_back(spec);
    }

    [[nodiscard]] std::error_code start(const ztermy::terminal::TerminalGeometry geometry) override
    {
        ++m_state->starts;
        m_state->startGeometries.push_back(geometry);
        if (m_state->startError)
            return m_state->startError;
        m_running = true;
        emit statusChanged(QStringLiteral("Fake local terminal connected"));
        emit runningChanged(true);
        return {};
    }

    void stop() noexcept override
    {
        if (!m_running)
        {
            return;
        }
        m_running = false;
        ++m_state->stops;
        emit runningChanged(false);
    }

    void finish()
    {
        if (!m_running)
            return;
        m_running = false;
        emit statusChanged(QStringLiteral("Fake local terminal ended"));
        emit runningChanged(false);
    }

    void queueInput(const QByteArray &bytes) override { m_state->inputs.append(bytes); }
    void queueKeyEvent(const ztermy::terminal::TerminalKeyEvent &event) override
    {
        m_state->keyEvents.push_back(event);
    }
    void queueMouseEvent(const ztermy::terminal::TerminalMouseEvent &event) override
    {
        m_state->mouseEvents.push_back(event);
    }
    void queueFocusEvent(const bool focused) override { m_state->focusEvents.push_back(focused); }
    void queuePaste(const QByteArray &bytes) override { m_state->pastes.append(bytes); }
    void setOutputSink(const std::shared_ptr<ztermy::terminal::TerminalOutputSink> &sink) override
    {
        m_state->outputSink = sink;
    }
    void requestResize(quint16, quint16, quint32, quint32) override {}
    void requestScroll(int) override {}
    void requestSelection(quint16, quint16, quint16, quint16, bool) override {}
    void requestSelectionGesture(const ztermy::terminal::TerminalSelectionGesture &) override {}
    void requestCopyModeAction(const ztermy::terminal::TerminalCopyModeAction &) override {}
    void selectAll() override {}
    void clearSelection() override {}
    void copySelection() override {}
    void setColorScheme(const ztermy::terminal::TerminalColorScheme &) override { ++m_state->colorSchemes; }
    void setHistoryLines(const int lines) override { m_state->historyLines = lines; }
    void requestSelectedText() override
    {
        ++m_state->selectedTextRequests;
        const QString selectedText = m_state->selectedText;
        if (m_state->deferSelectedText)
        {
            QTimer::singleShot(0, this, [this, selectedText] {
                emit selectedTextReady(selectedText);
            });
            return;
        }
        emit selectedTextReady(selectedText);
    }
    void search(const QString &query, const bool backwards, const bool caseSensitive) override
    {
        ++m_state->searchRequests;
        m_state->searchQuery = query;
        m_state->searchBackwards = backwards;
        m_state->searchCaseSensitive = caseSensitive;
        emit searchResultReady(query, 1, 3, false);
    }
    void clearSearch() override {}
    [[nodiscard]] std::expected<ztermy::terminal::TerminalScrollbackPage, std::error_code>
    scrollbackPage(const ztermy::terminal::TerminalScrollbackRequest request) const override
    {
        ztermy::terminal::TerminalScrollbackPage page;
        page.totalLines = m_state->scrollbackLines.size();
        page.scrollbackLines = std::min(m_state->scrollbackLineCount, page.totalLines);
        std::size_t end;
        if (request.anchor == ztermy::terminal::TerminalScrollbackAnchor::head)
        {
            page.firstLine = request.offset;
            end = page.firstLine < page.totalLines
                      ? page.firstLine + std::min(request.lineCount, page.totalLines - page.firstLine)
                      : page.firstLine;
        }
        else
        {
            end = request.offset < page.totalLines ? page.totalLines - request.offset : 0;
            page.firstLine = end > request.lineCount ? end - request.lineCount : 0;
        }
        for (std::size_t index = page.firstLine; index < end && index < page.totalLines; ++index)
        {
            page.lines.push_back(m_state->scrollbackLines[index]);
        }
        return page;
    }

private:
    std::shared_ptr<FakeLocalSessionState> m_state;
    bool m_running = false;
};

class WindowsCredentialCleanupGuard final
{
public:
    explicit WindowsCredentialCleanupGuard(ztermy::security::CredentialKey key) : m_key(std::move(key)) {}

    ~WindowsCredentialCleanupGuard()
    {
        ztermy::security::WindowsCredentialVault vault;
        const auto removed = vault.remove(m_key);
        (void)removed;
    }

    WindowsCredentialCleanupGuard(const WindowsCredentialCleanupGuard &) = delete;
    WindowsCredentialCleanupGuard &operator=(const WindowsCredentialCleanupGuard &) = delete;

private:
    ztermy::security::CredentialKey m_key;
};

} // namespace

namespace ztermy
{
class AppControllerTestAccess
{
public:
    static auto &active(AppController &controller) { return *controller.activeTab(); }
    static void wireSsh(AppController &controller)
    {
        auto &tab = active(controller);
        tab.ssh = std::make_unique<ssh::SshTerminalSession>();
        controller.connectSshTabSignals(tab);
    }
    static void wireSftp(AppController &controller) { controller.connectSftpTabSignals(active(controller)); }
    static void bind(AppController &controller, const ssh::SshConnectionRequest &request)
    {
        controller.bindSshConnectionContext(active(controller), request);
    }
    static auto remoteRequest(AppController &controller)
    {
        return controller.sftpConnectionRequest(active(controller));
    }
    static bool start(AppController &controller, ssh::SshConnectionRequest request, const QString &profile)
    {
        return controller.startSshConnection(std::move(request), profile);
    }
    static void historyResult(AppController &controller, quint64 generation, ShellHistoryEntries entries)
    {
        controller.applyTerminalHistoryTaskResult(active(controller).id, generation, std::move(entries), {});
    }
};
} // namespace ztermy

class AppControllerTests final : public QObject
{
    Q_OBJECT

private slots:
    void freezesEndedSessionClock_data();
    void freezesEndedSessionClock();
    void sidebarRefreshRestoresTreeOnlyInTheSameDirectory();
    void sidebarPathInsertionStaysWithTheOriginatingSshSession();
    void persistsMultipleShortcutBindings();
    void scopesMultilinePasteConfirmationWithoutLosingSettings();
    void preservesPasteConfirmationWhenSavingFails();
    void appliesHistorySettingsToExistingAndNewSessions();
    void publishesProgressAndDeduplicatesTerminalNotifications_data();
    void publishesProgressAndDeduplicatesTerminalNotifications();
    void keepsManualTitlesSeparateFromProgramTitles();
    void instanceOwnershipIsScopedToDataDirectory();
    void savesUpdatesReloadsAndDeletesProfiles();
    void persistsAndPreservesSessionOptions();
    void managesExplicitProxyProfilesAndCredentials();
    void managesOrderedJumpHostProfiles();
    void managesPortForwardingRules();
    void rejectsInvalidProfiles();
    void agentProfilesNeverStoreCredentials();
    void managesSavedCredentialsAndPortableVault();
    void sessionCredentialDoesNotAppearStoredAfterRestart();
    void installedControllerPersistsCredentialAcrossRestart();
    void portableControllerPersistsCredentialAcrossRestart();
    void saveAndConnectPersistsBeforeConnectionOutcome();
    void usesContextualSshTabTitles();
    void rejectsIncompleteConnections();
    void fileWorkspaceDoesNotOpenTerminalForMissingCredentials();
    void persistsApplicationSettings();
    void refreshesConfiguredAiModelsAtStartup();
    void refreshesConfiguredAiModelsInBackground();
    void clearsAiModelCatalogWhenProviderChangesOrChatGptSignsOut();
    void routesAiModelDiscoveryThroughCustomProxy();
    void managesMcpServerConfiguration();
    void managesActionShortcutsAndDispatchContext();
    void reconnectActionOnlyTargetsAnEndedSavedSshPane();
    void preservesShortcutsWhenGlobalRegistrationFails();
    void configuresExplorerShellsAndPreservesLiteralDirectories();
    void launchRequestsDetachLocalAndQueueCredentialPrompts();
    void credentialFileLaunchRejectsMalformedAndMissingFiles();
    void retranslatesPreviouslyReadActions();
    void restoresCompleteAgentPresentationFromHistory();
    void exposesProviderFailureRecoveryActions();
    void retriesProviderResponseWithoutRepeatingCompletedTool_data();
    void retriesProviderResponseWithoutRepeatingCompletedTool();
    void compactsConversationContextWithoutDeletingTranscript();
    void managesMultipleLocalTerminalTabs();
    void usesUnnumberedLocalShellTitles();
    void managesTerminalSessionLifecyclePreferences();
    void restoresDetachedOwnershipOnlyWhenEnabled();
    void restoresLegacyDetachedTabsAsSeparateWindows();
    void coalescesWindowPlacementUntilLayoutSave();
    void unifiesThemePolicyAndSystemAppearance();
    void closesMultipleWorkspacesWithReentrantObservers();
    void tracksTemporaryTerminalWorkspacePins();
    void routesTerminalSelectionActionsToOwningTab();
    void createsKeywordHighlightFromSshSelection();
    void managesFreshTerminalTabWorkflows();
    void managesPersistentTerminalWorkspaceSplits();
    void preservesSessionRoutingForNoOpPaneMove();
    void transfersTerminalTreesWithoutRestartingSessions();
    void groupsAndTransfersDetachedTabsWithoutRestartingSessions();
    void closingDetachedWorkspacePreservesMainSelection();
    void closingDetachedTabKeepsItsWindowSuccessor();
    void scopesTabCommandsToTheirOwningWindow();
    void bulkClosePublishesOnlyTheFinalWorkspace();
    void resolvesWorkspaceIdsAfterOriginalSessionMoves();
    void importsExportsAndQuarantinesFailedWorkspaceRestore();
    void importsOpenSshProfilesAndJumpRoutes();
    void restoresSavedLocalShellProfile();
    void restoresSavedSshWorkspaceWithoutConnecting();
    void managesSessionAppearanceAndStructuredRecording();
    void orderlyShutdownStopsAllLocalTabsOnce();
    void exposesAndDismissesStartupRecoveryNotice();
    void persistsQuickCommandsAndPerTabWorkbenchState();
    void refreshesShellHistoryWithoutInputAndPreservesSnapshotOnFailure();
    void bindsRemoteRequestsAndHistoryToConnectionIdentity();
    void persistsConnectionHistorySwitchWithoutStoppingSessions();
    void persistsAiQuickMessages();
    void scansAndExposesAiUserSkills();
    void importsAndExportsScriptLibraryWithoutOverwritingIds();
    void rendersAndRunsScriptAgainstFixedTerminal();
    void loadsRecentProfilesAndParsesQuickTargets();
    void reconnectsSavedKeyProfileOnRealHost();
};

void AppControllerTests::sidebarRefreshRestoresTreeOnlyInTheSameDirectory()
{
    using namespace ztermy::sftp;
    QTemporaryDir directory;
    auto state = std::make_shared<FakeLocalSessionState>();
    ztermy::AppController controller(directory.filePath("profiles.json"), directory.filePath("known_hosts.json"),
                                     directory.filePath("settings.json"), [state] {
                                         return std::make_unique<FakeLocalTerminalSession>(state);
                                     });
    QVERIFY(!controller.startLocalTerminal().isEmpty());
    using Access = ztermy::AppControllerTestAccess;
    auto &tab = Access::active(controller);
    tab.sftpModel = std::make_unique<SftpDirectoryModel>();
    tab.sftpSession = std::make_unique<SftpSession>();
    Access::wireSftp(controller);
    auto &model = *tab.sftpModel;
    model.setViewMode(QStringLiteral("tree"));
    QSignalSpy requests(&model, &SftpDirectoryModel::treeDirectoryRequested);
    const auto listing = std::make_shared<const DirectoryListing>(
        DirectoryListing{DirectoryEntry{.name = "branch", .remotePath = "/branch", .type = EntryType::Directory}});
    const auto publishDirectory = [&](const QString &path, const DirectoryListingPtr &entries) {
        ++tab.sftpRequestId;
        emit tab.sftpSession->directoryReady(tab.sftpRequestId, tab.sftpGeneration, path, entries);
    };

    publishDirectory(QStringLiteral("/"), listing);
    QVERIFY(model.toggleExpanded(0));
    requests.clear();
    publishDirectory(QStringLiteral("/"), listing);
    QCOMPARE(requests.size(), 1);
    QCOMPARE(requests.takeFirst().at(0).toString(), QStringLiteral("/branch"));

    publishDirectory(QStringLiteral("/other"), std::make_shared<const DirectoryListing>());
    publishDirectory(QStringLiteral("/"), listing);
    QVERIFY(requests.isEmpty());
}

void AppControllerTests::sidebarPathInsertionStaysWithTheOriginatingSshSession()
{
    const QString python = qEnvironmentVariable("ZTERMY_TEST_SSH_FIXTURE_PYTHON");
    if (python.isEmpty())
        QSKIP("Set ZTERMY_TEST_SSH_FIXTURE_PYTHON to a Python environment with AsyncSSH");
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
    const auto knownHosts = directory.filePath(QStringLiteral("known_hosts.json"));
    ztermy::AppController controller(directory.filePath(QStringLiteral("profiles.json")), knownHosts,
                                     directory.filePath(QStringLiteral("settings.json")));
    controller.setTerminalTelemetryVisible(false);
    using Access = ztermy::AppControllerTestAccess;
    QVERIFY(Access::start(controller,
                          {.host = QStringLiteral("127.0.0.1"),
                           .port = port,
                           .username = QStringLiteral("fixture"),
                           .authentication = ztermy::ssh::SshAuthenticationMethod::Password,
                           .secret = ztermy::security::SensitiveByteArray(QByteArrayLiteral("fixture-only")),
                           .knownHostsPath = knownHosts},
                          {}));
    QTRY_VERIFY_WITH_TIMEOUT(controller.hostKeyPromptVisible(), 10000);
    controller.acceptHostKey(false);
    auto &tab = Access::active(controller);
    QTRY_VERIFY_WITH_TIMEOUT(tab.running && tab.semanticObserver && tab.semanticObserver->promptInputMarked(), 10000);
    // The loopback server only implements the terminal stream. Simulate a
    // populated file sidebar without opening an additional SSH connection.
    auto closedSidebar = std::make_unique<ztermy::sftp::SftpSession>();
    tab.sftpSession = std::make_unique<ztermy::sftp::SftpSession>();
    tab.sftpState = QStringLiteral("ready");
    tab.sftpPath = QStringLiteral("/fixture");
    const QString path = QStringLiteral("/fixture/file name");
    QVERIFY(!controller.insertSftpPath(closedSidebar.get(), tab.sftpPath, path));
    QVERIFY(!controller.insertSftpPath(tab.sftpSession.get(), QStringLiteral("/old-directory"), path));
    QVERIFY(!controller.insertSftpPath(tab.sftpSession.get(), tab.sftpPath, QStringLiteral("/outside/file")));
    tab.inputHistoryBuffer = QByteArrayLiteral("open 'unfinished ");
    QVERIFY(!controller.insertSftpPath(tab.sftpSession.get(), tab.sftpPath, path));
    tab.inputHistoryBuffer = QByteArrayLiteral("open ");
    QVERIFY(controller.insertSftpPath(tab.sftpSession.get(), tab.sftpPath, path));
    QTRY_VERIFY_WITH_TIMEOUT(serverEvents.contains("PASTE_VERIFIED_NO_RETURN"), 10000);
    tab.ssh->stop();
    QTRY_VERIFY_WITH_TIMEOUT(server.state() == QProcess::NotRunning, 10000);
    QVERIFY2(server.exitCode() == 0, server.readAllStandardError().constData());
}

void AppControllerTests::freezesEndedSessionClock_data()
{
    QTest::addColumn<bool>("ssh");
    QTest::newRow("local") << false;
    QTest::newRow("ssh") << true;
}

void AppControllerTests::freezesEndedSessionClock()
{
    QFETCH(bool, ssh);
    QTemporaryDir directory;
    auto state = std::make_shared<FakeLocalSessionState>();
    ztermy::AppController controller(directory.filePath("profiles.json"), directory.filePath("known_hosts.json"),
                                     directory.filePath("settings.json"), [state] {
                                         return std::make_unique<FakeLocalTerminalSession>(state);
                                     });
    QVERIFY(!controller.startLocalTerminal().isEmpty());
    auto &tab = ztermy::AppControllerTestAccess::active(controller);
    if (ssh)
        ztermy::AppControllerTestAccess::wireSsh(controller);
    const auto setRunning = [&](bool running) {
        if (ssh)
            emit tab.ssh->runningChanged(running);
        else
            emit tab.local->runningChanged(running);
    };
    tab.connectedUtcMs = QDateTime::currentMSecsSinceEpoch() - 120000;
    setRunning(false);
    const auto ended = tab.disconnectedUtcMs;
    QVERIFY(ended >= tab.connectedUtcMs + 120000);
    setRunning(false);
    QCOMPARE(tab.disconnectedUtcMs, ended);
    QCoreApplication::processEvents();
    QCOMPARE(controller.terminalTabs().first().toMap().value("disconnectedUtcMs").toLongLong(), ended);
    setRunning(true);
    QCOMPARE(tab.disconnectedUtcMs, 0);
    QVERIFY(tab.connectedUtcMs >= ended);
    setRunning(false);
    QVERIFY(tab.disconnectedUtcMs >= ended);
}

void AppControllerTests::persistsMultipleShortcutBindings()
{
    QTemporaryDir directory;
    const auto profiles = directory.filePath("profiles.json");
    const auto settings = directory.filePath("settings.json");
    const auto hosts = directory.filePath("known_hosts.json");
    const auto state = std::make_shared<FakeLocalSessionState>();
    const auto factory = [state] {
        return std::make_unique<FakeLocalTerminalSession>(state);
    };
    ztermy::AppController controller(profiles, hosts, settings, factory);
    const auto bindings = [](const ztermy::AppController &owner) {
        for (const auto &action : owner.actions())
            if (action.toMap().value("id") == "terminal.paste")
                return action.toMap().value("shortcuts").toStringList();
        return QStringList{};
    };
    QVERIFY(controller.setActionShortcuts("terminal.paste", {"Ctrl+V", "Shift+Ins"}).value("valid").toBool());
    QVERIFY(
        controller.editActionShortcutFromKey("terminal.paste", -1, Qt::Key_V, Qt::ControlModifier | Qt::ShiftModifier)
            .value("valid")
            .toBool());
    QCOMPARE(bindings(controller).size(), 3);
    ztermy::AppController reopened(profiles, hosts, settings, factory);
    QCOMPARE(bindings(reopened), bindings(controller));
    const auto before = bindings(controller);
    QVERIFY(!controller.setActionShortcuts("terminal.paste", {"Ctrl+V", "Ctrl+Shift+P"}).value("valid").toBool());
    QCOMPARE(bindings(controller), before);
    QFile blocked(settings);
    QVERIFY(blocked.open(QIODevice::WriteOnly | QIODevice::Truncate));
    blocked.write("{\"version\":9999}");
    blocked.close();
    QVERIFY(!controller.setActionShortcuts("terminal.paste", {}).value("valid").toBool());
    QCOMPARE(bindings(controller), before);
}

void AppControllerTests::fileWorkspaceDoesNotOpenTerminalForMissingCredentials()
{
    QTemporaryDir data;
    QVERIFY(data.isValid());
    ztermy::AppController controller(data.filePath(QStringLiteral("hosts.json")));
    QVERIFY(controller.saveHostProfile(QStringLiteral("sftp-only"), QStringLiteral("File host"),
                                       QStringLiteral("sftp.example.test"), 22, QStringLiteral("user"),
                                       QStringLiteral("password"), {}, false, {}));
    const auto terminalTabs = controller.terminalTabs();
    QVERIFY(controller.openSftpBrowsePane(QStringLiteral("sftp-only")) == nullptr);
    QVERIFY(!controller.credentialOperationError().isEmpty());
    QCOMPARE(controller.terminalTabs(), terminalTabs);
}

void AppControllerTests::savesUpdatesReloadsAndDeletesProfiles()
{
    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    const QString path = directory.filePath(QStringLiteral("profiles.json"));

    ztermy::AppController controller(path);
    QSignalSpy changes(&controller, &ztermy::AppController::hostProfilesChanged);
    QVERIFY(controller.hostProfiles().isEmpty());

    QVERIFY(controller.saveHostProfile({}, QStringLiteral("Lab"), QStringLiteral("server.example.test"), 22,
                                       QStringLiteral("developer"), QStringLiteral("private-key"),
                                       QStringLiteral(R"(C:\keys\id_ed25519)"), true, QStringLiteral("Development")));
    QCOMPARE(changes.count(), 1);
    QCOMPARE(controller.hostProfiles().size(), 1);

    const QVariantMap saved = controller.hostProfiles().constFirst().toMap();
    const QString id = saved.value(QStringLiteral("id")).toString();
    QVERIFY(!id.isEmpty());
    QCOMPARE(saved.value(QStringLiteral("name")).toString(), QStringLiteral("Lab"));
    QCOMPARE(saved.value(QStringLiteral("group")).toString(), QStringLiteral("Development"));
    QCOMPARE(saved.value(QStringLiteral("host")).toString(), QStringLiteral("server.example.test"));
    QCOMPARE(saved.value(QStringLiteral("port")).toInt(), 22);
    QCOMPARE(saved.value(QStringLiteral("authentication")).toString(), QStringLiteral("private-key"));
    QCOMPARE(saved.value(QStringLiteral("privateKeyPassphraseRequired")).toBool(), true);

    QVERIFY(controller.saveHostProfile(id, QStringLiteral("Updated"), QStringLiteral("new.example.test"), 2222,
                                       QStringLiteral("operator"), QStringLiteral("password"), {}, false,
                                       QStringLiteral("Production")));
    QCOMPARE(changes.count(), 2);
    QCOMPARE(controller.hostProfiles().size(), 1);
    QCOMPARE(controller.hostProfiles().constFirst().toMap().value(QStringLiteral("name")).toString(),
             QStringLiteral("Updated"));
    QCOMPARE(controller.hostProfiles().constFirst().toMap().value(QStringLiteral("authentication")).toString(),
             QStringLiteral("password"));
    QVERIFY(
        controller.hostProfiles().constFirst().toMap().value(QStringLiteral("privateKeyPath")).toString().isEmpty());
    QCOMPARE(controller.hostProfiles().constFirst().toMap().value(QStringLiteral("group")).toString(),
             QStringLiteral("Production"));

    QVERIFY(controller.duplicateHostProfile(id));
    QCOMPARE(changes.count(), 3);
    QCOMPARE(controller.hostProfiles().size(), 2);
    const QVariantMap duplicate = controller.hostProfiles().constLast().toMap();
    QVERIFY(duplicate.value(QStringLiteral("id")).toString() != id);
    QCOMPARE(duplicate.value(QStringLiteral("name")).toString(), QStringLiteral("Updated copy"));
    QCOMPARE(duplicate.value(QStringLiteral("group")).toString(), QStringLiteral("Production"));
    QVERIFY(controller.duplicateHostProfile(id));
    QCOMPARE(controller.hostProfiles().constLast().toMap().value(QStringLiteral("name")).toString(),
             QStringLiteral("Updated copy 2"));
    const QString duplicateId = duplicate.value(QStringLiteral("id")).toString();
    const QString secondDuplicateId =
        controller.hostProfiles().constLast().toMap().value(QStringLiteral("id")).toString();

    ztermy::AppController reloaded(path);
    QCOMPARE(reloaded.hostProfiles(), controller.hostProfiles());

    QVERIFY(reloaded.deleteHostProfile(id));
    QVERIFY(reloaded.deleteHostProfile(duplicateId));
    QVERIFY(reloaded.deleteHostProfile(secondDuplicateId));
    QVERIFY(reloaded.hostProfiles().isEmpty());
    QVERIFY(!reloaded.deleteHostProfile(id));

    ztermy::AppController emptyReload(path);
    QVERIFY(emptyReload.hostProfiles().isEmpty());
}

void AppControllerTests::managesPortForwardingRules()
{
    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    const QString path = directory.filePath(QStringLiteral("profiles.json"));

    ztermy::AppController controller(path);
    QVERIFY(controller.saveHostProfile({}, QStringLiteral("Forward host"), QStringLiteral("host.example.test"), 22,
                                       QStringLiteral("operator"), QStringLiteral("agent"), {}, false, {}));
    const QString profileId = controller.hostProfiles().constFirst().toMap().value(QStringLiteral("id")).toString();
    QVERIFY(!profileId.isEmpty());

    QSignalSpy changes(&controller, &ztermy::AppController::portForwardingRulesChanged);
    QVERIFY(controller.savePortForwardingRule({}, QStringLiteral("Database"), profileId, QStringLiteral("local"),
                                              QStringLiteral("127.0.0.1"), 15432, QStringLiteral("database.internal"),
                                              5432, false));
    QVERIFY(changes.count() >= 1);
    QCOMPARE(controller.portForwardingRules().size(), 1);
    const QVariantMap local = controller.portForwardingRules().constFirst().toMap();
    const QString localId = local.value(QStringLiteral("id")).toString();
    QVERIFY(!localId.isEmpty());
    QCOMPARE(local.value(QStringLiteral("profileName")).toString(), QStringLiteral("Forward host"));
    QCOMPARE(local.value(QStringLiteral("type")).toString(), QStringLiteral("local"));
    QCOMPARE(local.value(QStringLiteral("state")).toString(), QStringLiteral("stopped"));

    QVERIFY(controller.savePortForwardingRule({}, QStringLiteral("SOCKS"), profileId, QStringLiteral("dynamic"),
                                              QStringLiteral("127.0.0.1"), 11080, {}, 0, true));
    QCOMPARE(controller.portForwardingRules().size(), 2);
    const QString dynamicId =
        controller.portForwardingRules().constLast().toMap().value(QStringLiteral("id")).toString();
    QVERIFY(!dynamicId.isEmpty());

    QVERIFY(controller.duplicatePortForwardingRule(dynamicId));
    QCOMPARE(controller.portForwardingRules().size(), 3);
    const QVariantMap duplicate = controller.portForwardingRules().constLast().toMap();
    const QString duplicateId = duplicate.value(QStringLiteral("id")).toString();
    QVERIFY(!duplicateId.isEmpty());
    QVERIFY(duplicateId != dynamicId);
    QCOMPARE(duplicate.value(QStringLiteral("label")).toString(), QStringLiteral("SOCKS copy"));
    QCOMPARE(duplicate.value(QStringLiteral("autoStart")).toBool(), false);

    QVERIFY(!controller.savePortForwardingRule({}, QStringLiteral("Invalid"), profileId, QStringLiteral("remote"),
                                               QStringLiteral("127.0.0.1"), 2200, {}, 0, false));
    QVERIFY(!controller.portForwardingOperationError().isEmpty());
    QVERIFY(!controller.deleteHostProfile(profileId));

    ztermy::AppController reloaded(path);
    QCOMPARE(reloaded.portForwardingRules().size(), 3);
    QCOMPARE(reloaded.portForwardingRules().at(1).toMap().value(QStringLiteral("autoStart")).toBool(), true);

    QVERIFY(controller.deletePortForwardingRule(localId));
    QVERIFY(controller.deletePortForwardingRule(dynamicId));
    QVERIFY(controller.deletePortForwardingRule(duplicateId));
    QVERIFY(controller.deleteHostProfile(profileId));
}

void AppControllerTests::persistsAndPreservesSessionOptions()
{
    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    const QString path = directory.filePath(QStringLiteral("profiles.json"));
    ztermy::AppController controller(path);

    const QVariantMap options{
        {QStringLiteral("terminalType"), QStringLiteral("screen-256color")},
        {QStringLiteral("connectionTimeoutSeconds"), 25},
        {QStringLiteral("authenticationTimeoutSeconds"), 35},
        {QStringLiteral("terminalOpenTimeoutSeconds"), 50},
        {QStringLiteral("keepaliveIntervalSeconds"), 45},
        {QStringLiteral("keepaliveFailureThreshold"), 4},
        {QStringLiteral("startupCommand"), QStringLiteral("uname -a")},
        {QStringLiteral("startupCommandMode"), QStringLiteral("line-delay")},
        {QStringLiteral("startupLineDelayMilliseconds"), 125},
        {QStringLiteral("reconnectPolicy"), QStringLiteral("transport-failure")},
        {QStringLiteral("reconnectMaximumAttempts"), 5},
        {QStringLiteral("reconnectInitialBackoffMilliseconds"), 750},
        {QStringLiteral("environment"),
         QVariantList{QVariantMap{{QStringLiteral("name"), QStringLiteral("LANG")},
                                  {QStringLiteral("value"), QStringLiteral("C.UTF-8")}}}},
    };
    QVERIFY(controller.saveHostProfileWithCredential(
        {}, QStringLiteral("Advanced"), QStringLiteral("server.example.test"), 22, QStringLiteral("operator"),
        QStringLiteral("password"), {}, false, QStringLiteral("Lab"), {}, false, options));

    const QVariantMap saved = controller.hostProfiles().constFirst().toMap();
    const QString id = saved.value(QStringLiteral("id")).toString();
    const QVariantMap savedOptions = saved.value(QStringLiteral("sessionOptions")).toMap();
    QCOMPARE(savedOptions.value(QStringLiteral("terminalType")).toString(), QStringLiteral("screen-256color"));
    QCOMPARE(savedOptions.value(QStringLiteral("connectionTimeoutSeconds")).toInt(), 25);
    QCOMPARE(savedOptions.value(QStringLiteral("authenticationTimeoutSeconds")).toInt(), 35);
    QCOMPARE(savedOptions.value(QStringLiteral("terminalOpenTimeoutSeconds")).toInt(), 50);
    QCOMPARE(savedOptions.value(QStringLiteral("keepaliveIntervalSeconds")).toInt(), 45);
    QCOMPARE(savedOptions.value(QStringLiteral("startupCommandMode")).toString(), QStringLiteral("line-delay"));
    QCOMPARE(savedOptions.value(QStringLiteral("reconnectPolicy")).toString(), QStringLiteral("transport-failure"));
    QCOMPARE(savedOptions.value(QStringLiteral("reconnectMaximumAttempts")).toInt(), 5);
    QCOMPARE(
        savedOptions.value(QStringLiteral("environment")).toList().constFirst().toMap().value(QStringLiteral("value")),
        QStringLiteral("C.UTF-8"));

    QVERIFY(controller.saveHostProfile(id, QStringLiteral("Renamed"), QStringLiteral("server.example.test"), 22,
                                       QStringLiteral("operator"), QStringLiteral("password"), {}, false,
                                       QStringLiteral("Lab")));
    QCOMPARE(controller.hostProfiles().constFirst().toMap().value(QStringLiteral("sessionOptions")).toMap(),
             savedOptions);

    QVariantMap invalid = options;
    invalid.insert(QStringLiteral("connectionTimeoutSeconds"), 0);
    QVERIFY(!controller.saveHostProfileWithCredential(
        id, QStringLiteral("Invalid"), QStringLiteral("server.example.test"), 22, QStringLiteral("operator"),
        QStringLiteral("password"), {}, false, QStringLiteral("Lab"), {}, false, invalid));
    invalid = options;
    invalid.insert(QStringLiteral("authenticationTimeoutSeconds"), 0);
    QVERIFY(!controller.saveHostProfileWithCredential(
        id, QStringLiteral("Invalid"), QStringLiteral("server.example.test"), 22, QStringLiteral("operator"),
        QStringLiteral("password"), {}, false, QStringLiteral("Lab"), {}, false, invalid));
    invalid = options;
    invalid.insert(QStringLiteral("terminalOpenTimeoutSeconds"), 301);
    QVERIFY(!controller.saveHostProfileWithCredential(
        id, QStringLiteral("Invalid"), QStringLiteral("server.example.test"), 22, QStringLiteral("operator"),
        QStringLiteral("password"), {}, false, QStringLiteral("Lab"), {}, false, invalid));
    invalid = options;
    invalid.insert(QStringLiteral("keepaliveIntervalSeconds"), 4000);
    QVERIFY(!controller.saveHostProfileWithCredential(
        id, QStringLiteral("Invalid"), QStringLiteral("server.example.test"), 22, QStringLiteral("operator"),
        QStringLiteral("password"), {}, false, QStringLiteral("Lab"), {}, false, invalid));
    QCOMPARE(controller.hostProfiles().constFirst().toMap().value(QStringLiteral("name")).toString(),
             QStringLiteral("Renamed"));

    ztermy::AppController reloaded(path);
    QCOMPARE(reloaded.hostProfiles().constFirst().toMap().value(QStringLiteral("sessionOptions")).toMap(),
             savedOptions);
}

void AppControllerTests::managesExplicitProxyProfilesAndCredentials()
{
    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    const QString profilesPath = directory.filePath(QStringLiteral("profiles.json"));
    ztermy::AppController controller(profilesPath);
    const QVariantMap proxy{{QStringLiteral("type"), QStringLiteral("socks5")},
                            {QStringLiteral("host"), QStringLiteral("proxy.example.test")},
                            {QStringLiteral("port"), 1080},
                            {QStringLiteral("username"), QStringLiteral("proxy-user")}};

    QVERIFY(controller.saveHostProfileWithCredential(
        QStringLiteral("proxied"), QStringLiteral("Proxied host"), QStringLiteral("server.example.test"), 22,
        QStringLiteral("operator"), QStringLiteral("password"), {}, false, QStringLiteral("Lab"),
        QStringLiteral("host-secret"), true, {}, proxy, QStringLiteral("proxy-secret"), true));
    QVariantMap saved = controller.hostProfiles().constFirst().toMap();
    const QVariantMap savedProxy = saved.value(QStringLiteral("proxy")).toMap();
    QCOMPARE(savedProxy.value(QStringLiteral("type")).toString(), QStringLiteral("socks5"));
    QCOMPARE(savedProxy.value(QStringLiteral("host")).toString(), QStringLiteral("proxy.example.test"));
    QCOMPARE(savedProxy.value(QStringLiteral("port")).toInt(), 1080);
    QCOMPARE(savedProxy.value(QStringLiteral("username")).toString(), QStringLiteral("proxy-user"));
    QVERIFY(savedProxy.value(QStringLiteral("credentialStored")).toBool());
    QCOMPARE(controller.readHostCredential(QStringLiteral("proxied")), QStringLiteral("host-secret"));
    QCOMPARE(controller.readProxyCredential(QStringLiteral("proxied")), QStringLiteral("proxy-secret"));

    QVERIFY(controller.saveProxyCredential(QStringLiteral("proxied"), QStringLiteral("updated-proxy-secret")));
    QCOMPARE(controller.readProxyCredential(QStringLiteral("proxied")), QStringLiteral("updated-proxy-secret"));

    QVERIFY(controller.saveHostProfileWithCredential(QStringLiteral("proxied"), QStringLiteral("Proxied host"),
                                                     QStringLiteral("server.example.test"), 22,
                                                     QStringLiteral("operator"), QStringLiteral("password"), {}, false,
                                                     QStringLiteral("Lab"), {}, true, {}, proxy, {}, true));
    saved = controller.hostProfiles().constFirst().toMap();
    QVERIFY(saved.value(QStringLiteral("proxy")).toMap().value(QStringLiteral("credentialStored")).toBool());

    const QVariantMap direct{{QStringLiteral("type"), QStringLiteral("none")}};
    QVERIFY(controller.saveHostProfileWithCredential(QStringLiteral("proxied"), QStringLiteral("Direct host"),
                                                     QStringLiteral("server.example.test"), 22,
                                                     QStringLiteral("operator"), QStringLiteral("password"), {}, false,
                                                     QStringLiteral("Lab"), {}, true, {}, direct, {}, false));
    saved = controller.hostProfiles().constFirst().toMap();
    QCOMPARE(saved.value(QStringLiteral("proxy")).toMap().value(QStringLiteral("type")).toString(),
             QStringLiteral("none"));
    QVERIFY(!saved.value(QStringLiteral("proxy")).toMap().value(QStringLiteral("credentialStored")).toBool());

    QFile persisted(profilesPath);
    QVERIFY(persisted.open(QIODevice::ReadOnly));
    const QByteArray contents = persisted.readAll();
    QVERIFY(!contents.contains("host-secret"));
    QVERIFY(!contents.contains("proxy-secret"));
    QVERIFY(!contents.contains("updated-proxy-secret"));
}

void AppControllerTests::managesOrderedJumpHostProfiles()
{
    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    const QString profilesPath = directory.filePath(QStringLiteral("profiles.json"));
    ztermy::AppController controller(profilesPath);

    QVERIFY(controller.saveHostProfile(QStringLiteral("jump-agent"), QStringLiteral("Edge"),
                                       QStringLiteral("edge.example.test"), 22, QStringLiteral("operator"),
                                       QStringLiteral("agent"), {}, false, QStringLiteral("Gateways")));
    QVERIFY(controller.saveHostProfileWithCredential(QStringLiteral("jump-password"), QStringLiteral("Inner"),
                                                     QStringLiteral("inner.example.test"), 2222,
                                                     QStringLiteral("developer"), QStringLiteral("password"), {}, false,
                                                     QStringLiteral("Gateways"), QStringLiteral("jump-secret"), true));

    const QVariantMap route{
        {QStringLiteral("jumpProfileIds"), QVariantList{QStringLiteral("jump-agent"), QStringLiteral("jump-password")}},
    };
    QVERIFY(controller.saveHostProfileWithCredential(QStringLiteral("target"), QStringLiteral("Target"),
                                                     QStringLiteral("target.example.test"), 22, QStringLiteral("root"),
                                                     QStringLiteral("agent"), {}, false, QStringLiteral("Servers"), {},
                                                     false, {}, {}, {}, false, route));

    const QVariantList profiles = controller.hostProfiles();
    const auto targetPosition = std::ranges::find(profiles, QStringLiteral("target"), [](const QVariant &value) {
        return value.toMap().value(QStringLiteral("id")).toString();
    });
    QVERIFY(targetPosition != profiles.end());
    const QVariantMap target = targetPosition->toMap();
    QCOMPARE(target.value(QStringLiteral("jumpProfileIds")).toList(),
             QVariantList({QStringLiteral("jump-agent"), QStringLiteral("jump-password")}));
    const QVariantList jumps = target.value(QStringLiteral("jumpProfiles")).toList();
    QCOMPARE(jumps.size(), 2);
    QCOMPARE(jumps.constFirst().toMap().value(QStringLiteral("name")).toString(), QStringLiteral("Edge"));
    QVERIFY(target.value(QStringLiteral("jumpProfilesReady")).toBool());
    QVERIFY(target.value(QStringLiteral("connectionCredentialStored")).toBool());

    QVERIFY(!controller.deleteHostProfile(QStringLiteral("jump-agent")));
    QVERIFY(controller.credentialOperationError().contains(QStringLiteral("Target")));
    QVERIFY(!controller.saveHostProfileWithCredential(
        QStringLiteral("target"), QStringLiteral("Target"), QStringLiteral("target.example.test"), 22,
        QStringLiteral("root"), QStringLiteral("agent"), {}, false, QStringLiteral("Servers"), {}, false, {}, {}, {},
        false, QVariantMap{{QStringLiteral("jumpProfileIds"), QVariantList{QStringLiteral("missing")}}}));

    QVERIFY(controller.saveHostProfileWithCredential(
        QStringLiteral("target"), QStringLiteral("Target"), QStringLiteral("target.example.test"), 22,
        QStringLiteral("root"), QStringLiteral("agent"), {}, false, QStringLiteral("Servers"), {}, false, {}, {}, {},
        false, QVariantMap{{QStringLiteral("jumpProfileIds"), QVariantList{}}}));
    QVERIFY(controller.deleteHostProfile(QStringLiteral("jump-agent")));

    ztermy::AppController reloaded(profilesPath);
    const QVariantList reloadedProfiles = reloaded.hostProfiles();
    const auto reloadedTarget =
        std::ranges::find(reloadedProfiles, QStringLiteral("target"), [](const QVariant &value) {
            return value.toMap().value(QStringLiteral("id")).toString();
        });
    QVERIFY(reloadedTarget != reloadedProfiles.end());
    QVERIFY(reloadedTarget->toMap().value(QStringLiteral("jumpProfileIds")).toList().isEmpty());
}

void AppControllerTests::rejectsInvalidProfiles()
{
    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    ztermy::AppController controller(directory.filePath(QStringLiteral("profiles.json")));
    QSignalSpy changes(&controller, &ztermy::AppController::hostProfilesChanged);

    QVERIFY(controller.saveHostProfile({}, {}, QStringLiteral("host"), 22, QStringLiteral("user"),
                                       QStringLiteral("private-key"), QStringLiteral("key"), false, {}));
    QCOMPARE(controller.hostProfiles().front().toMap().value(QStringLiteral("name")).toString(),
             QStringLiteral("host"));
    QVERIFY(!controller.saveHostProfile({}, QStringLiteral("Name"), {}, 22, QStringLiteral("user"),
                                        QStringLiteral("private-key"), QStringLiteral("key"), false, {}));
    QVERIFY(!controller.saveHostProfile({}, QStringLiteral("Name"), QStringLiteral("host"), 0, QStringLiteral("user"),
                                        QStringLiteral("private-key"), QStringLiteral("key"), false, {}));
    QVERIFY(!controller.saveHostProfile({}, QStringLiteral("Name"), QStringLiteral("host"), 22, {},
                                        QStringLiteral("private-key"), {}, false, {}));
    QVERIFY(controller.saveHostProfile({}, QStringLiteral("Agent"), QStringLiteral("agent-host"), 22,
                                       QStringLiteral("user"), QStringLiteral("agent"), {}, false, {}));
    QVERIFY(!controller.duplicateHostProfile(QStringLiteral("missing")));
    QCOMPARE(changes.count(), 2);
    QCOMPARE(controller.hostProfiles().size(), 2);
}

void AppControllerTests::agentProfilesNeverStoreCredentials()
{
    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    ztermy::AppController controller(directory.filePath(QStringLiteral("profiles.json")));
    const QString id = QStringLiteral("agent-profile");

    QVERIFY(controller.saveHostProfileWithCredential(
        id, QStringLiteral("Password profile"), QStringLiteral("server.example.test"), 22, QStringLiteral("developer"),
        QStringLiteral("password"), {}, false, QStringLiteral("Lab"), QStringLiteral("saved-password"), true));
    QCOMPARE(controller.readHostCredential(id), QStringLiteral("saved-password"));

    QVERIFY(controller.saveHostProfileWithCredential(
        id, QStringLiteral("Agent profile"), QStringLiteral("server.example.test"), 22, QStringLiteral("developer"),
        QStringLiteral("agent"), QStringLiteral("must-be-cleared"), true, QStringLiteral("Lab"),
        QStringLiteral("must-not-be-stored"), true));
    const QVariantMap profile = controller.hostProfiles().constFirst().toMap();
    QCOMPARE(profile.value(QStringLiteral("authentication")).toString(), QStringLiteral("agent"));
    QVERIFY(profile.value(QStringLiteral("privateKeyPath")).toString().isEmpty());
    QVERIFY(!profile.value(QStringLiteral("privateKeyPassphraseRequired")).toBool());
    QVERIFY(!profile.value(QStringLiteral("credentialStored")).toBool());
    QVERIFY(controller.readHostCredential(id).isEmpty());
    QVERIFY(!controller.saveHostCredential(id, QStringLiteral("must-not-be-stored")));
}

void AppControllerTests::managesSavedCredentialsAndPortableVault()
{
    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    ztermy::AppController controller(directory.filePath(QStringLiteral("profiles.json")));
    const QString id = QStringLiteral("credential-profile");

    QVERIFY(controller.saveHostProfileWithCredential(id, {}, QStringLiteral("server.example.test"), 22,
                                                     QStringLiteral("developer"), QStringLiteral("password"), {}, false,
                                                     QStringLiteral("Lab"), QStringLiteral("saved-password"), true));
    QCOMPARE(controller.hostProfiles().front().toMap().value(QStringLiteral("credentialStored")).toBool(), true);
    QCOMPARE(controller.readHostCredential(id), QStringLiteral("saved-password"));
    QVERIFY(controller.credentialOperationError().isEmpty());

    QVERIFY(controller.duplicateHostProfile(id));
    QCOMPARE(controller.hostProfiles().at(1).toMap().value(QStringLiteral("credentialStored")).toBool(), false);
    QVERIFY(controller.forgetHostCredential(id));
    QCOMPARE(controller.hostProfiles().front().toMap().value(QStringLiteral("credentialStored")).toBool(), false);

    QVERIFY(controller.saveHostProfileWithCredential(id, {}, QStringLiteral("server.example.test"), 22,
                                                     QStringLiteral("developer"), QStringLiteral("password"), {}, false,
                                                     QStringLiteral("Lab"), QStringLiteral("replacement"), true));
    QVERIFY(controller.initializePortableCredentialVault(QStringLiteral("correct horse battery staple")));
    QVERIFY(controller.migrateCredentialStorage(QStringLiteral("portable"), true));
    QCOMPARE(controller.effectiveCredentialStorage(), QStringLiteral("portable"));
    controller.lockPortableCredentialVault();
    QVERIFY(controller.portableVaultLocked());
    QVERIFY(controller.readHostCredential(id).isEmpty());
    QVERIFY(controller.credentialOperationError().contains(QStringLiteral("Unlock"), Qt::CaseInsensitive));
    QVERIFY(!controller.connectHostProfile(id, {}));
    QVERIFY(!controller.unlockPortableCredentialVault(QStringLiteral("wrong password")));
    QVERIFY(controller.unlockPortableCredentialVault(QStringLiteral("correct horse battery staple")));
    QCOMPARE(controller.readHostCredential(id), QStringLiteral("replacement"));
    QVERIFY(controller.deleteHostProfile(id));
}

void AppControllerTests::sessionCredentialDoesNotAppearStoredAfterRestart()
{
    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    const QString profilesPath = directory.filePath(QStringLiteral("profiles.json"));
    const QString id = QStringLiteral("session-credential-profile");

    {
        ztermy::AppController controller(profilesPath);
        QVERIFY(controller.saveHostProfileWithCredential(
            id, {}, QStringLiteral("server.example.test"), 22, QStringLiteral("developer"), QStringLiteral("password"),
            {}, false, QStringLiteral("Lab"), QStringLiteral("session-password"), true));
        QCOMPARE(controller.hostProfiles().front().toMap().value(QStringLiteral("credentialStored")).toBool(), true);
    }

    ztermy::AppController reopened(profilesPath);
    QCOMPARE(reopened.hostProfiles().front().toMap().value(QStringLiteral("credentialStored")).toBool(), false);
    QVERIFY(reopened.saveHostCredential(id, QStringLiteral("replacement-session-password")));
    QCOMPARE(reopened.hostProfiles().front().toMap().value(QStringLiteral("credentialStored")).toBool(), true);
}

void AppControllerTests::installedControllerPersistsCredentialAcrossRestart()
{
    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    const QString profilesPath = directory.filePath(QStringLiteral("profiles.json"));
    const QString knownHostsPath = directory.filePath(QStringLiteral("known_hosts.json"));
    const QString settingsPath = directory.filePath(QStringLiteral("settings.json"));
    const QString credentialsPath = directory.filePath(QStringLiteral("credentials.zvlt"));
    const QString id = QUuid::createUuid().toString(QUuid::WithoutBraces);
    const ztermy::security::CredentialKey key{.profileId = id.toStdString(),
                                              .kind = ztermy::security::CredentialKind::Password};
    const WindowsCredentialCleanupGuard cleanup(key);

    {
        ztermy::AppController controller(profilesPath, knownHostsPath, settingsPath, credentialsPath,
                                         ztermy::config::StorageMode::installed);
        const bool saved = controller.saveHostProfileWithCredential(
            id, {}, QStringLiteral("server.example.test"), 22, QStringLiteral("developer"), QStringLiteral("password"),
            {}, false, QStringLiteral("Lab"), QStringLiteral("unverified-password"), true);
        if (!saved
            && controller.credentialOperationError().contains(QStringLiteral("unavailable"), Qt::CaseInsensitive))
        {
            QSKIP("Windows Credential Manager is unavailable in this logon session");
        }
        QVERIFY(saved);
        QCOMPARE(controller.effectiveCredentialStorage(), QStringLiteral("system"));
        QVERIFY(controller.saveHostCredential(id, QStringLiteral("intentionally-wrong-password")));
    }

    ztermy::security::WindowsCredentialVault vault;
    auto persisted = vault.read(key);
    QVERIFY(persisted);
    QCOMPARE(QByteArray(persisted->view().data(), static_cast<qsizetype>(persisted->view().size())),
             QByteArrayLiteral("intentionally-wrong-password"));

    ztermy::AppController reopened(profilesPath, knownHostsPath, settingsPath, credentialsPath,
                                   ztermy::config::StorageMode::installed);
    QCOMPARE(reopened.effectiveCredentialStorage(), QStringLiteral("system"));
    QCOMPARE(reopened.hostProfiles().front().toMap().value(QStringLiteral("credentialStored")).toBool(), true);
    QVERIFY(reopened.initializePortableCredentialVault(QStringLiteral("residual cleanup master password")));
    QVERIFY(reopened.migrateCredentialStorage(QStringLiteral("portable"), false));
    QVERIFY(reopened.clearCredentialStorage(QStringLiteral("system")));
    const auto clearedInactiveCopy = vault.read(key);
    QVERIFY(!clearedInactiveCopy);
    QCOMPARE(clearedInactiveCopy.error(), ztermy::security::CredentialVaultError::NotFound);
    QCOMPARE(reopened.hostProfiles().front().toMap().value(QStringLiteral("credentialStored")).toBool(), true);
    QVERIFY(reopened.migrateCredentialStorage(QStringLiteral("system"), false));
    QVERIFY(reopened.forgetHostCredential(id));
    QCOMPARE(reopened.hostProfiles().front().toMap().value(QStringLiteral("credentialStored")).toBool(), false);
    const auto removed = vault.read(key);
    QVERIFY(!removed);
    QCOMPARE(removed.error(), ztermy::security::CredentialVaultError::NotFound);
}

void AppControllerTests::portableControllerPersistsCredentialAcrossRestart()
{
    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    const QString profilesPath = directory.filePath(QStringLiteral("profiles.json"));
    const QString knownHostsPath = directory.filePath(QStringLiteral("known_hosts.json"));
    const QString settingsPath = directory.filePath(QStringLiteral("settings.json"));
    const QString credentialsPath = directory.filePath(QStringLiteral("credentials.zvlt"));
    const QString id = QStringLiteral("portable-controller-profile");

    {
        ztermy::AppController controller(profilesPath, knownHostsPath, settingsPath, credentialsPath,
                                         ztermy::config::StorageMode::portable);
        QCOMPARE(controller.effectiveCredentialStorage(), QStringLiteral("portable"));
        QVERIFY(!controller.portableVaultInitialized());
        QVERIFY(controller.clearCredentialStorage(QStringLiteral("portable")));
        QVERIFY(controller.migrateCredentialStorage(QStringLiteral("session"), true));
        QCOMPARE(controller.effectiveCredentialStorage(), QStringLiteral("session"));
        QCOMPARE(controller.credentialStoragePreference(), QStringLiteral("session"));
        QVERIFY(controller.migrateCredentialStorage(QStringLiteral("portable"), true));
        QCOMPARE(controller.effectiveCredentialStorage(), QStringLiteral("portable"));
        QVERIFY(!controller.saveHostProfileWithCredential(
            id, {}, QStringLiteral("server.example.test"), 22, QStringLiteral("developer"), QStringLiteral("password"),
            {}, false, QStringLiteral("Lab"), QStringLiteral("unverified-portable-secret"), true));
        QVERIFY(controller.credentialOperationError().contains(QStringLiteral("Create the portable credential vault")));
        QVERIFY(controller.hostProfiles().isEmpty());
        QVERIFY(!controller.setAiConversationHistoryEnabled(true));
        QVERIFY(controller.initializePortableCredentialVault(QStringLiteral("original portable password")));
        QVERIFY(controller.setAiConversationHistoryEnabled(true));
        QVERIFY(controller.aiConversationHistoryEnabled());
        QFile historyEnvelope(directory.filePath(QStringLiteral("ai_conversations.enc")));
        QVERIFY(historyEnvelope.open(QIODevice::WriteOnly));
        QCOMPARE(historyEnvelope.write("encrypted-history-placeholder"), 29);
        historyEnvelope.close();
        QVERIFY(!controller.migrateCredentialStorage(QStringLiteral("session"), true));
        QVERIFY(controller.credentialOperationError().contains(QStringLiteral("Delete encrypted AI history")));
        QVERIFY(controller.saveHostProfileWithCredential(
            id, {}, QStringLiteral("server.example.test"), 22, QStringLiteral("developer"), QStringLiteral("password"),
            {}, false, QStringLiteral("Lab"), QStringLiteral("unverified-portable-secret"), true));
    }

    {
        ztermy::AppController reopened(profilesPath, knownHostsPath, settingsPath, credentialsPath,
                                       ztermy::config::StorageMode::portable);
        QVERIFY(reopened.portableVaultInitialized());
        QVERIFY(reopened.portableVaultLocked());
        QVERIFY(reopened.aiConversationHistoryEnabled());
        QCOMPARE(reopened.hostProfiles().front().toMap().value(QStringLiteral("credentialStored")).toBool(), true);
        QVERIFY(!reopened.unlockPortableCredentialVault(QStringLiteral("wrong portable password")));
        QVERIFY(reopened.portableVaultLocked());
        QVERIFY(reopened.unlockPortableCredentialVault(QStringLiteral("original portable password")));
        QVERIFY(reopened.changePortableVaultMasterPassword(QStringLiteral("replacement portable password")));
    }

    ztermy::AppController finalController(profilesPath, knownHostsPath, settingsPath, credentialsPath,
                                          ztermy::config::StorageMode::portable);
    QVERIFY(!finalController.unlockPortableCredentialVault(QStringLiteral("original portable password")));
    QVERIFY(finalController.unlockPortableCredentialVault(QStringLiteral("replacement portable password")));
    QVERIFY(finalController.clearCredentialStorage(QStringLiteral("portable")));
    QCOMPARE(finalController.hostProfiles().front().toMap().value(QStringLiteral("credentialStored")).toBool(), false);
    QVERIFY(finalController.deleteHostProfile(id));
    QVERIFY(finalController.hostProfiles().isEmpty());

    ztermy::security::PortableCredentialVault audit(credentialsPath);
    QVERIFY(audit.unlock(ztermy::security::SensitiveByteArray(QByteArrayLiteral("replacement portable password"))));
    QVERIFY(audit.listKeys()->empty());
}

void AppControllerTests::saveAndConnectPersistsBeforeConnectionOutcome()
{
    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    ztermy::AppController controller(directory.filePath(QStringLiteral("profiles.json")));

    QVERIFY(controller.saveAndConnectHostProfile(
        {}, {}, QStringLiteral("127.0.0.1"), 1, QStringLiteral("connection-test"), QStringLiteral("password"), {},
        false, QStringLiteral("Tests"), QStringLiteral("pre-auth-secret"), true));
    QCOMPARE(controller.hostProfiles().size(), 1);
    QCOMPARE(controller.hostProfiles().front().toMap().value(QStringLiteral("name")).toString(),
             QStringLiteral("127.0.0.1"));
    QCOMPARE(controller.hostProfiles().front().toMap().value(QStringLiteral("credentialStored")).toBool(), true);

    const QVariantMap initialTab = controller.terminalTabs().constFirst().toMap();
    QCOMPARE(initialTab.value(QStringLiteral("connectionPhase")).toString(), QStringLiteral("resolving"));
    QCOMPARE(initialTab.value(QStringLiteral("connectionStage")).toString(), QStringLiteral("transport"));
    QCOMPARE(initialTab.value(QStringLiteral("connectionStageIndex")).toInt(), 0);
    QCOMPARE(initialTab.value(QStringLiteral("connectionStageCount")).toInt(), 3);
    QVERIFY(!initialTab.value(QStringLiteral("connectionInteractionRequired")).toBool());

    QTRY_VERIFY_WITH_TIMEOUT(!controller.terminalTabs().isEmpty()
                                 && controller.terminalTabs().front().toMap().value(QStringLiteral("failed")).toBool(),
                             5000);
    const QVariantMap failedTab = controller.terminalTabs().constFirst().toMap();
    QCOMPARE(failedTab.value(QStringLiteral("connectionPhase")).toString(), QStringLiteral("failed"));
    QCOMPARE(failedTab.value(QStringLiteral("connectionStage")).toString(), QStringLiteral("failed"));
    QCOMPARE(failedTab.value(QStringLiteral("connectionStageIndex")).toInt(), -1);
    QCOMPARE(failedTab.value(QStringLiteral("connectionStageCount")).toInt(), 3);
    QVERIFY(!failedTab.value(QStringLiteral("connectionInteractionRequired")).toBool());
    QCOMPARE(controller.hostProfiles().front().toMap().value(QStringLiteral("credentialStored")).toBool(), true);
    controller.shutdown();
}

void AppControllerTests::usesContextualSshTabTitles()
{
    QTemporaryDir savedDirectory;
    QVERIFY(savedDirectory.isValid());
    ztermy::AppController savedController(savedDirectory.filePath(QStringLiteral("profiles.json")));

    QVERIFY(savedController.saveAndConnectHostProfile(
        {}, QStringLiteral("Production gateway"), QStringLiteral("127.0.0.1"), 1, QStringLiteral("saved-user"),
        QStringLiteral("password"), {}, false, QStringLiteral("Tests"), QStringLiteral("pre-auth-secret"), false));
    QVERIFY(!savedController.terminalTabs().isEmpty());
    QCOMPARE(savedController.terminalTabs().constFirst().toMap().value(QStringLiteral("title")).toString(),
             QStringLiteral("Production gateway"));
    savedController.shutdown();

    QTemporaryDir quickDirectory;
    QVERIFY(quickDirectory.isValid());
    ztermy::AppController quickController(quickDirectory.filePath(QStringLiteral("profiles.json")));

    QVERIFY(quickController.connectQuick(QStringLiteral("quick-user@127.0.0.1:1"), QStringLiteral("password"), {},
                                         false, QStringLiteral("pre-auth-secret"), false, {}, {}));
    QVERIFY(!quickController.terminalTabs().isEmpty());
    QCOMPARE(quickController.terminalTabs().constFirst().toMap().value(QStringLiteral("title")).toString(),
             QStringLiteral("quick-user@127.0.0.1"));
    quickController.shutdown();
}

void AppControllerTests::rejectsIncompleteConnections()
{
    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    ztermy::AppController controller(directory.filePath(QStringLiteral("profiles.json")));

    QVERIFY(
        !controller.connectPrivateKey(QStringLiteral("host"), 22, QStringLiteral("   "), QStringLiteral("key"), {}));
    QVERIFY(
        !controller.connectPrivateKey(QStringLiteral("host"), 22, QStringLiteral("user"), QStringLiteral("   "), {}));
    QVERIFY(!controller.connectPassword(QStringLiteral("host"), 22, QStringLiteral("user"), {}));
    QVERIFY(!controller.connectHostProfile(QStringLiteral("missing"), QStringLiteral("unused")));
}

void AppControllerTests::loadsRecentProfilesAndParsesQuickTargets()
{
    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    const QString path = directory.filePath(QStringLiteral("profiles.json"));
    const std::array profiles{
        ztermy::ssh::SshProfile{
            .id = "older",
            .name = "Older host",
            .group = "Lab",
            .host = "older.example.test",
            .username = "alice",
            .authentication = ztermy::ssh::SshAuthenticationMethod::PrivateKey,
            .privateKeyPath = "key",
            .lastConnectedUtcMs = 1000,
        },
        ztermy::ssh::SshProfile{
            .id = "newer",
            .name = "Newer host",
            .group = "Work",
            .host = "newer.example.test",
            .username = "bob",
            .authentication = ztermy::ssh::SshAuthenticationMethod::Password,
            .lastConnectedUtcMs = 2000,
        },
        ztermy::ssh::SshProfile{
            .id = "never",
            .name = "Never connected",
            .group = "lab",
            .host = "never.example.test",
            .username = "carol",
            .authentication = ztermy::ssh::SshAuthenticationMethod::PrivateKey,
            .privateKeyPath = "key",
        },
    };
    const ztermy::ssh::SshProfileStore store(path);
    QVERIFY(store.save(profiles));

    ztermy::AppController controller(path);
    const QVariantList recent = controller.recentHostProfiles();
    QCOMPARE(recent.size(), 2);
    QCOMPARE(recent.at(0).toMap().value(QStringLiteral("id")).toString(), QStringLiteral("newer"));
    QCOMPARE(recent.at(1).toMap().value(QStringLiteral("id")).toString(), QStringLiteral("older"));
    QCOMPARE(recent.at(0).toMap().value(QStringLiteral("lastConnectedUtcMs")).toLongLong(), 2000);
    QCOMPARE(controller.hostProfileGroups(), QStringList({QStringLiteral("Lab"), QStringLiteral("Work")}));

    const QVariantMap parsed = controller.parseQuickConnectTarget(QStringLiteral("dora@[2001:db8::1]:2222"));
    QVERIFY(parsed.value(QStringLiteral("valid")).toBool());
    QCOMPARE(parsed.value(QStringLiteral("username")).toString(), QStringLiteral("dora"));
    QCOMPARE(parsed.value(QStringLiteral("host")).toString(), QStringLiteral("2001:db8::1"));
    QCOMPARE(parsed.value(QStringLiteral("port")).toInt(), 2222);

    const QVariantMap invalid = controller.parseQuickConnectTarget(QStringLiteral("dora@2001:db8::1"));
    QVERIFY(!invalid.value(QStringLiteral("valid")).toBool());
    QVERIFY(invalid.value(QStringLiteral("error")).toString().contains(QStringLiteral("brackets")));

    QVERIFY(controller.saveHostProfile(QStringLiteral("newer"), QStringLiteral("Renamed"),
                                       QStringLiteral("newer.example.test"), 22, QStringLiteral("bob"),
                                       QStringLiteral("password"), {}, false, {}));
    QCOMPARE(controller.recentHostProfiles().constFirst().toMap().value(QStringLiteral("id")).toString(),
             QStringLiteral("newer"));
    QVERIFY(controller.duplicateHostProfile(QStringLiteral("newer")));
    QCOMPARE(controller.recentHostProfiles().size(), 2);
    QVERIFY(controller.setHostSectionCollapsed(QStringLiteral("recent"), true));
    QVERIFY(controller.setHostSectionCollapsed(QStringLiteral("group:Lab"), true));
    QCOMPARE(controller.collapsedHostSections(), QStringList({QStringLiteral("recent"), QStringLiteral("group:Lab")}));
    QVERIFY(controller.setHostSectionCollapsed(QStringLiteral("recent"), false));
    QCOMPARE(controller.collapsedHostSections(), QStringList({QStringLiteral("group:Lab")}));
    QVERIFY(controller.clearRecentHostProfiles());
    QVERIFY(controller.recentHostProfiles().isEmpty());

    std::vector<ztermy::ssh::SshProfile> cappedProfiles;
    cappedProfiles.reserve(8);
    for (std::int64_t index = 0; index < 8; ++index)
    {
        cappedProfiles.push_back({
            .id = "capped-" + std::to_string(index),
            .name = "Capped " + std::to_string(index),
            .host = "capped.example.test",
            .username = "tester",
            .authentication = ztermy::ssh::SshAuthenticationMethod::Password,
            .lastConnectedUtcMs = 10'000 + index,
        });
    }
    QVERIFY(store.save(cappedProfiles));
    ztermy::AppController cappedController(path);
    const QVariantList cappedRecent = cappedController.recentHostProfiles();
    QCOMPARE(cappedRecent.size(), 6);
    QCOMPARE(cappedRecent.constFirst().toMap().value(QStringLiteral("id")).toString(), QStringLiteral("capped-7"));
    QCOMPARE(cappedRecent.constLast().toMap().value(QStringLiteral("id")).toString(), QStringLiteral("capped-2"));
}

void AppControllerTests::scopesMultilinePasteConfirmationWithoutLosingSettings()
{
    QTemporaryDir directory;
    const auto path = directory.filePath(QStringLiteral("settings.json"));
    ztermy::config::ApplicationSettings settings;
    settings.terminalHistoryLines = 23456;
    QVERIFY(ztermy::config::ApplicationSettingsStore(path).save(settings));
    const auto read = [&] {
        QFile file(path);
        return file.open(QIODevice::ReadOnly) ? file.readAll() : QByteArray{};
    };
    const auto makeController = [&] {
        return std::make_unique<ztermy::AppController>(directory.filePath(QStringLiteral("profiles.json")),
                                                       directory.filePath(QStringLiteral("known_hosts.json")), path);
    };
    auto controller = makeController();
    const auto original = read();
    QVERIFY(!original.isEmpty());
    QSignalSpy promptChanged(controller.get(), &ztermy::AppController::multilinePastePromptChanged);
    QVERIFY(controller->multilinePasteConfirmationRequired());
    QVERIFY(controller->applyMultilinePastePromptChoice(QStringLiteral("once")));
    QVERIFY(!controller->applyMultilinePastePromptChoice(QStringLiteral("invalid")));
    QCOMPARE(read(), original);
    QVERIFY(controller->applyMultilinePastePromptChoice(QStringLiteral("run")));
    QVERIFY(controller->confirmMultilinePaste());
    QVERIFY(!controller->multilinePasteConfirmationRequired());
    QCOMPARE(promptChanged.count(), 1);
    QVERIFY(controller->applyMultilinePastePromptChoice(QStringLiteral("run")));
    QCOMPARE(promptChanged.count(), 1);
    QCOMPARE(read(), original);
    // An unrelated settings save must not cancel the in-memory choice.
    QVERIFY(controller->saveLocalShellPreference(QStringLiteral("commandPrompt")));
    QVERIFY(!controller->multilinePasteConfirmationRequired());
    controller.reset();
    controller = makeController();
    QVERIFY(controller->multilinePasteConfirmationRequired());
    auto expected = QJsonDocument::fromJson(read()).object();
    expected.insert(QStringLiteral("confirmMultilinePaste"), false);
    QVERIFY(controller->applyMultilinePastePromptChoice(QStringLiteral("never")));
    QVERIFY(!controller->confirmMultilinePaste());
    QVERIFY(!controller->multilinePasteConfirmationRequired());
    QCOMPARE(QJsonDocument::fromJson(read()).object(), expected);
    controller.reset();
    controller = makeController();
    QVERIFY(!controller->multilinePasteConfirmationRequired());
    QVERIFY(controller->resetApplicationSettings());
    QVERIFY(controller->multilinePasteConfirmationRequired());
}

void AppControllerTests::preservesPasteConfirmationWhenSavingFails()
{
    QTemporaryDir directory;
    const auto path = directory.filePath(QStringLiteral("settings.json"));
    QVERIFY(ztermy::config::ApplicationSettingsStore(path).save({}));
    ztermy::AppController controller(directory.filePath(QStringLiteral("profiles.json")),
                                     directory.filePath(QStringLiteral("known_hosts.json")), path);
    QFile file(path);
    QVERIFY(file.open(QIODevice::ReadOnly));
    auto future = QJsonDocument::fromJson(file.readAll()).object();
    file.close();
    future.insert(QStringLiteral("version"), future.value(QStringLiteral("version")).toInt() + 1);
    const auto bytes = QJsonDocument(future).toJson();
    QVERIFY(file.open(QIODevice::WriteOnly | QIODevice::Truncate));
    QCOMPARE(file.write(bytes), bytes.size());
    file.close();
    QSignalSpy notification(&controller, &ztermy::AppController::terminalNotificationRequested);
    QVERIFY(!controller.applyMultilinePastePromptChoice(QStringLiteral("never"), QStringLiteral("owned-window")));
    QVERIFY(controller.confirmMultilinePaste());
    QVERIFY(controller.multilinePasteConfirmationRequired());
    QCOMPARE(notification.count(), 1);
    QCOMPARE(notification.front().front().toMap().value(QStringLiteral("windowId")).toString(),
             QStringLiteral("owned-window"));
    QVERIFY(file.open(QIODevice::ReadOnly));
    QCOMPARE(file.readAll(), bytes);
}

void AppControllerTests::appliesHistorySettingsToExistingAndNewSessions()
{
    QTemporaryDir directory;
    const auto settingsPath = directory.filePath(QStringLiteral("settings.json"));
    ztermy::config::ApplicationSettings settings;
    settings.terminalHistoryLines = 12000;
    QVERIFY(ztermy::config::ApplicationSettingsStore(settingsPath).save(settings));
    std::vector<std::shared_ptr<FakeLocalSessionState>> sessions;
    ztermy::AppController controller(directory.filePath(QStringLiteral("profiles.json")),
                                     directory.filePath(QStringLiteral("known_hosts.json")), settingsPath, [&] {
                                         auto state = std::make_shared<FakeLocalSessionState>();
                                         sessions.push_back(state);
                                         return std::make_unique<FakeLocalTerminalSession>(state);
                                     });
    QVERIFY(!controller.startLocalTerminalWithShell(QStringLiteral("commandPrompt")).isEmpty());
    QCOMPARE(sessions.size(), std::size_t{1});
    QCOMPARE(sessions[0]->historyLines, 12000);
    QVERIFY(controller.saveApplicationSettings(
        QStringLiteral("system"), 1.0, QStringLiteral("solid"), QStringLiteral("ztermy"), QStringLiteral("#22C55E"), {},
        QStringLiteral("Cascadia Mono"), 14, false, true, 0.0, QStringLiteral("terminal"), true, false, false, true,
        QStringLiteral("system"), false, true, false, false, QStringLiteral("context-menu"), QStringLiteral("disabled"),
        settings.terminalWordDelimiters, 3, 23000));
    QCOMPARE(sessions[0]->historyLines, 23000);
    QVERIFY(!controller.startLocalTerminalWithShell(QStringLiteral("commandPrompt")).isEmpty());
    QCOMPARE(sessions.size(), std::size_t{2});
    QCOMPARE(sessions[1]->historyLines, 23000);
    QVERIFY(controller.resetApplicationSettings());
    QCOMPARE(sessions[0]->historyLines, 10000);
    QCOMPARE(sessions[1]->historyLines, 10000);
    controller.shutdown();
}

void AppControllerTests::persistsApplicationSettings()
{
    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    const QString profilesPath = directory.filePath(QStringLiteral("profiles.json"));
    const QString knownHostsPath = directory.filePath(QStringLiteral("known_hosts.json"));
    const QString settingsPath = directory.filePath(QStringLiteral("settings.json"));

    ztermy::AppController controller(profilesPath, knownHostsPath, settingsPath);
    QSignalSpy settingsChanged(&controller, &ztermy::AppController::applicationSettingsChanged);
    QCOMPARE(controller.themePreference(), QStringLiteral("system"));
    QCOMPARE(controller.backdropOpacity(), 1.0);
    QCOMPARE(controller.backdropPreference(), QStringLiteral("acrylic"));
    QCOMPARE(controller.accentPreference(), QStringLiteral("ztermy"));
    QCOMPARE(controller.customAccent(), QStringLiteral("#22C55E"));
    QVERIFY(controller.uiFontFamily().isEmpty());
    QVERIFY(!controller.showAllTerminalFonts());
    QVERIFY(controller.terminalLigatures());
    QCOMPARE(controller.terminalBackgroundOpacity(), 0.0);
    QCOMPARE(controller.localShellPreference(), QStringLiteral("automatic"));
    QVERIFY(controller.availableLocalShells().size() >= 4);
    QCOMPARE(controller.languagePreference(), QStringLiteral("system"));
    QCOMPARE(controller.aiProviderPreference(), QStringLiteral("openai-responses"));
    QVERIFY(controller.aiWebSearchAvailable());
    QVERIFY(!controller.aiChatGptConfigured());
    QCOMPARE(controller.aiChatGptAuthState(), QStringLiteral("signed-out"));
    QVERIFY(controller.aiChatGptAccountId().isEmpty());
    QVERIFY(controller.aiChatGptAuthError().isEmpty());
    QVERIFY(controller.aiChatGptDeviceCode().isEmpty());
    QCOMPARE(controller.aiBaseUrl(), QStringLiteral("https://api.openai.com/v1"));
    QVERIFY(controller.aiEndpointPath().isEmpty());
    QVERIFY(controller.aiModel().isEmpty());
    QVERIFY(!controller.aiAutomaticContext());
    QCOMPARE(controller.aiPermissionPreference(), QStringLiteral("ask"));
    QCOMPARE(controller.aiProxyPreference(), QStringLiteral("system"));
    QVERIFY(controller.aiProxyUrl().isEmpty());
    QVERIFY(controller.aiProxyUsername().isEmpty());
    QVERIFY(!controller.aiProxyPasswordConfigured());
    QCOMPARE(controller.aiProviderEndpointPreview(
                 QStringLiteral("gemini"), QStringLiteral("https://generativelanguage.googleapis.com/v1beta/openai/")),
             QStringLiteral("https://generativelanguage.googleapis.com/v1beta/openai/chat/completions"));
    QCOMPARE(controller.aiProviderEndpointPreview(QStringLiteral("openrouter"),
                                                  QStringLiteral("https://openrouter.ai/api/v1")),
             QStringLiteral("https://openrouter.ai/api/v1/chat/completions"));
    QCOMPARE(controller.aiProviderEndpointPreview(QStringLiteral("qwen"),
                                                  QStringLiteral("https://dashscope.aliyuncs.com/compatible-mode/v1")),
             QStringLiteral("https://dashscope.aliyuncs.com/compatible-mode/v1/chat/completions"));
    QCOMPARE(
        controller.aiReasoningCapabilities(QStringLiteral("gemini"), QStringLiteral("gemini-3.7-flash"))
            .value(QStringLiteral("tokens"))
            .toStringList(),
        QStringList({QStringLiteral("auto"), QStringLiteral("low"), QStringLiteral("medium"), QStringLiteral("high")}));
    QCOMPARE(controller.aiReasoningCapabilities(QStringLiteral("openrouter"), QStringLiteral("openai/gpt-latest"))
                 .value(QStringLiteral("tokens"))
                 .toStringList(),
             QStringList({QStringLiteral("auto"), QStringLiteral("off"), QStringLiteral("low"),
                          QStringLiteral("medium"), QStringLiteral("high"), QStringLiteral("max")}));
    QCOMPARE(controller.aiReasoningCapabilities(QStringLiteral("qwen"), QStringLiteral("qwen3.7-plus"))
                 .value(QStringLiteral("tokens"))
                 .toStringList(),
             QStringList({QStringLiteral("auto"), QStringLiteral("off")}));

    QVERIFY(controller.saveAiProviderConfiguration(
        QStringLiteral("openai-chatgpt"), QStringLiteral("https://chatgpt.com/backend-api/codex"),
        QStringLiteral("gpt-5.4"), false, QStringLiteral("ask"), {}, false, QStringLiteral("high")));
    QCOMPARE(controller.aiProviderPreference(), QStringLiteral("openai-chatgpt"));
    QVERIFY(controller.aiWebSearchAvailable());
    QVERIFY(controller.signOutAiChatGpt());
    QCOMPARE(controller.aiChatGptAuthState(), QStringLiteral("signed-out"));
    QVERIFY(controller.aiChatGptDeviceCode().isEmpty());

    QVERIFY(controller.saveAiProviderConfiguration(QStringLiteral("openai-compatible"),
                                                   QStringLiteral("https://gateway.example.test/v1"),
                                                   QStringLiteral("saved-model"), false, QStringLiteral("auto"),
                                                   QStringLiteral("test-api-key"), false, QStringLiteral("auto")));
    QCOMPARE(controller.aiProviderPreference(), QStringLiteral("openai-compatible"));
    QCOMPARE(controller.aiBaseUrl(), QStringLiteral("https://gateway.example.test/v1"));
    QCOMPARE(controller.aiModel(), QStringLiteral("saved-model"));
    QVERIFY(controller.aiApiKeyConfigured());

    QVERIFY(controller.saveAiProviderSettings(QStringLiteral("ollama"), QStringLiteral("http://127.0.0.1:11434"),
                                              QStringLiteral("/api/chat"), QStringLiteral("qwen3"), false,
                                              QStringLiteral("auto")));
    QCOMPARE(controller.aiProviderPreference(), QStringLiteral("ollama"));
    QVERIFY(!controller.aiWebSearchAvailable());
    QCOMPARE(controller.aiBaseUrl(), QStringLiteral("http://127.0.0.1:11434"));
    QCOMPARE(controller.aiEndpointPath(), QStringLiteral("/api/chat"));
    QCOMPARE(controller.aiModel(), QStringLiteral("qwen3"));
    QVERIFY(!controller.aiAutomaticContext());
    QCOMPARE(controller.aiPermissionPreference(), QStringLiteral("auto"));
    QVERIFY(!controller.saveAiProviderSettings(QStringLiteral("unknown"), QStringLiteral("https://example.test"), {},
                                               QStringLiteral("model"), true, QStringLiteral("read-only")));
    QVERIFY(!controller.saveAiProviderSettings(QStringLiteral("ollama"), QStringLiteral("file:///tmp/model"), {},
                                               QStringLiteral("model"), true, QStringLiteral("read-only")));
    QVERIFY(controller.saveAiProxySettings(QStringLiteral("custom"), QStringLiteral("http://127.0.0.1:7890"),
                                           QStringLiteral("proxy-user"), {}));
    QCOMPARE(controller.aiProxyPreference(), QStringLiteral("custom"));
    QCOMPARE(controller.aiProxyUrl(), QStringLiteral("http://127.0.0.1:7890"));
    QCOMPARE(controller.aiProxyUsername(), QStringLiteral("proxy-user"));
    QVERIFY(!controller.aiProxyPasswordConfigured());
    QVERIFY(!controller.saveAiProxySettings(QStringLiteral("invalid"), {}, {}, {}));
    QVERIFY(controller.saveLocalShellPreference(QStringLiteral("gitBash")));
    QVERIFY(!controller.saveLocalShellPreference(QStringLiteral("unknown")));
    QVERIFY(controller.terminalSelectionPopupEnabled());
    QVariantList selectionActions = controller.terminalSelectionActions();
    QCOMPARE(selectionActions.size(), 5);
    QVariantMap searchAction = selectionActions.takeAt(2).toMap();
    searchAction.insert(QStringLiteral("primary"), true);
    searchAction.insert(QStringLiteral("retainSelection"), false);
    selectionActions.prepend(searchAction);
    QVERIFY(controller.saveTerminalSelectionPopupSettings(false, selectionActions));
    QVERIFY(!controller.terminalSelectionPopupEnabled());
    QCOMPARE(controller.terminalSelectionActions().constFirst().toMap().value(QStringLiteral("id")).toString(),
             QStringLiteral("search"));
    QVERIFY(controller.terminalSelectionActions().constFirst().toMap().value(QStringLiteral("primary")).toBool());
    QVERIFY(
        !controller.terminalSelectionActions().constFirst().toMap().value(QStringLiteral("retainSelection")).toBool());
    QVERIFY(!controller.saveTerminalSelectionPopupSettings(true, QVariantList{}));
    QVERIFY(controller.saveEffectsTier(QStringLiteral("reduced")));
    QVERIFY(controller.saveTerminalTheme(QStringLiteral("nord")));
    settingsChanged.clear();

    QVERIFY(controller.saveApplicationSettings(
        QStringLiteral("light"), 0.8, QStringLiteral("micaAlt"), QStringLiteral("custom"), QStringLiteral("#3366cc"),
        QStringLiteral("Microsoft YaHei UI"), QStringLiteral("Cascadia Code"), 18, true, false, 0.45,
        QStringLiteral("bar"), false, true, true, false, QStringLiteral("zh_CN"), true, false, true, true,
        QStringLiteral("copy-paste"), QStringLiteral("paste"), QStringLiteral(" |,"), 7, 25000));
    QCOMPARE(settingsChanged.count(), 1);
    QCOMPARE(controller.themePreference(), QStringLiteral("light"));
    QCOMPARE(controller.backdropOpacity(), 0.8);
    QCOMPARE(controller.backdropPreference(), QStringLiteral("micaAlt"));
    QCOMPARE(controller.accentPreference(), QStringLiteral("custom"));
    QCOMPARE(controller.customAccent(), QStringLiteral("#3366CC"));
    QCOMPARE(controller.uiFontFamily(), QStringLiteral("Microsoft YaHei UI"));
    QCOMPARE(controller.terminalFontFamily(), QStringLiteral("Cascadia Code"));
    QCOMPARE(controller.terminalFontSize(), 18);
    QVERIFY(controller.showAllTerminalFonts());
    QVERIFY(!controller.terminalLigatures());
    QCOMPARE(controller.terminalBackgroundOpacity(), 0.45);
    QCOMPARE(controller.cursorPreference(), QStringLiteral("bar"));
    QVERIFY(!controller.cursorBlink());
    QVERIFY(controller.copyOnSelect());
    QVERIFY(controller.keepSelectionAfterCopy());
    QVERIFY(!controller.confirmMultilinePaste());
    QCOMPARE(controller.terminalRightClickBehavior(), QStringLiteral("copy-paste"));
    QCOMPARE(controller.terminalMiddleClickBehavior(), QStringLiteral("paste"));
    QCOMPARE(controller.terminalWordDelimiters(), QStringLiteral(" |,"));
    QCOMPARE(controller.terminalScrollRows(), 7);
    QCOMPARE(controller.terminalHistoryLines(), 25000);
    QVERIFY(controller.sftpShowHiddenFiles());
    QVERIFY(!controller.sftpConfirmDelete());
    QVERIFY(controller.closeToTray());
    QVERIFY(controller.performanceMode());
    QCOMPARE(controller.languagePreference(), QStringLiteral("zh_CN"));
    // Fields saved through their own invokables must survive a full save (UI V2 regression).
    QCOMPARE(controller.effectsTier(), QStringLiteral("reduced"));
    QCOMPARE(controller.terminalThemeId(), QStringLiteral("nord"));
    QCOMPARE(controller.aiProviderPreference(), QStringLiteral("ollama"));
    QCOMPARE(controller.aiModel(), QStringLiteral("qwen3"));

    QVERIFY(!controller.saveApplicationSettings(
        QStringLiteral("unknown"), 0.8, QStringLiteral("mica"), QStringLiteral("system"), QStringLiteral("#3366CC"), {},
        QStringLiteral("Cascadia Code"), 18, false, true, 0.45, QStringLiteral("bar"), false, true, false, false,
        QStringLiteral("zh_CN"), false, true));
    QVERIFY(!controller.saveApplicationSettings(
        QStringLiteral("light"), 0.8, QStringLiteral("mica"), QStringLiteral("system"), QStringLiteral("#3366CC"), {},
        QStringLiteral("Cascadia Code"), 18, false, true, 0.45, QStringLiteral("bar"), false, true, false, false,
        QStringLiteral("zh_CN"), false, true, false, false, QStringLiteral("unsupported")));
    QVERIFY(!controller.saveApplicationSettings(
        QStringLiteral("light"), 0.8, QStringLiteral("mica"), QStringLiteral("system"), QStringLiteral("#3366CC"), {},
        QStringLiteral("Cascadia Code"), 18, false, true, 0.45, QStringLiteral("bar"), false, true, false, false,
        QStringLiteral("unsupported"), false, true));
    QVERIFY(!controller.saveApplicationSettings(
        QStringLiteral("light"), 0.8, QStringLiteral("mica"), QStringLiteral("custom"), QStringLiteral("invalid"), {},
        QStringLiteral("Cascadia Code"), 18, false, true, 0.45, QStringLiteral("bar"), false, true, false, false,
        QStringLiteral("zh_CN"), false, true));
    QCOMPARE(settingsChanged.count(), 1);

    ztermy::AppController reloaded(profilesPath, knownHostsPath, settingsPath);
    QCOMPARE(reloaded.themePreference(), QStringLiteral("light"));
    QCOMPARE(reloaded.backdropOpacity(), 0.8);
    QCOMPARE(reloaded.backdropPreference(), QStringLiteral("micaAlt"));
    QCOMPARE(reloaded.accentPreference(), QStringLiteral("custom"));
    QCOMPARE(reloaded.customAccent(), QStringLiteral("#3366CC"));
    QCOMPARE(reloaded.uiFontFamily(), QStringLiteral("Microsoft YaHei UI"));
    QCOMPARE(reloaded.terminalFontFamily(), QStringLiteral("Cascadia Code"));
    QVERIFY(reloaded.showAllTerminalFonts());
    QVERIFY(!reloaded.terminalLigatures());
    QCOMPARE(reloaded.terminalBackgroundOpacity(), 0.45);
    QVERIFY(reloaded.copyOnSelect());
    QVERIFY(reloaded.keepSelectionAfterCopy());
    QCOMPARE(reloaded.terminalRightClickBehavior(), QStringLiteral("copy-paste"));
    QCOMPARE(reloaded.terminalMiddleClickBehavior(), QStringLiteral("paste"));
    QCOMPARE(reloaded.terminalWordDelimiters(), QStringLiteral(" |,"));
    QCOMPARE(reloaded.terminalScrollRows(), 7);
    QVERIFY(!reloaded.terminalSelectionPopupEnabled());
    QCOMPARE(reloaded.terminalSelectionActions().constFirst().toMap().value(QStringLiteral("id")).toString(),
             QStringLiteral("search"));
    QCOMPARE(reloaded.localShellPreference(), QStringLiteral("gitBash"));
    QVERIFY(reloaded.sftpShowHiddenFiles());
    QVERIFY(!reloaded.sftpConfirmDelete());
    QVERIFY(reloaded.closeToTray());
    QVERIFY(reloaded.performanceMode());
    QCOMPARE(reloaded.languagePreference(), QStringLiteral("zh_CN"));
    QCOMPARE(reloaded.effectsTier(), QStringLiteral("reduced"));
    QCOMPARE(reloaded.terminalThemeId(), QStringLiteral("nord"));
    QCOMPARE(reloaded.aiProviderPreference(), QStringLiteral("ollama"));
    QVERIFY(!reloaded.aiWebSearchAvailable());
    QCOMPARE(reloaded.aiBaseUrl(), QStringLiteral("http://127.0.0.1:11434"));
    QCOMPARE(reloaded.aiModel(), QStringLiteral("qwen3"));
    QVERIFY(!reloaded.aiAutomaticContext());
    QCOMPARE(reloaded.aiProxyPreference(), QStringLiteral("custom"));
    QCOMPARE(reloaded.aiProxyUrl(), QStringLiteral("http://127.0.0.1:7890"));
    QCOMPARE(reloaded.aiProxyUsername(), QStringLiteral("proxy-user"));

    QVERIFY(reloaded.resetApplicationSettings());
    QCOMPARE(reloaded.themePreference(), QStringLiteral("system"));
    QCOMPARE(reloaded.backdropOpacity(), 1.0);
    QCOMPARE(reloaded.backdropPreference(), QStringLiteral("acrylic"));
    QVERIFY(!reloaded.performanceMode());
    QCOMPARE(reloaded.accentPreference(), QStringLiteral("ztermy"));
    QCOMPARE(reloaded.customAccent(), QStringLiteral("#22C55E"));
    QCOMPARE(reloaded.terminalFontFamily(), QStringLiteral("Cascadia Mono"));
    QCOMPARE(reloaded.terminalBackgroundOpacity(), 0.0);
    QVERIFY(!reloaded.keepSelectionAfterCopy());
    QCOMPARE(reloaded.localShellPreference(), QStringLiteral("automatic"));
    QCOMPARE(reloaded.languagePreference(), QStringLiteral("system"));
    QVERIFY(!reloaded.closeToTray());
    QVERIFY(reloaded.aiWebSearchAvailable());
}

void AppControllerTests::retranslatesPreviouslyReadActions()
{
    class ActionTranslator final : public QTranslator
    {
    public:
        [[nodiscard]] bool isEmpty() const override { return false; }
        QString translate(const char *context, const char *source, const char *, int) const override
        {
            if (QByteArray(context) == "ActionRegistry" && QByteArray(source) == "Command palette")
                return QStringLiteral("Translated command palette");
            return {};
        }
    } translator;
    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    ztermy::AppController controller(directory.filePath(QStringLiteral("profiles.json")),
                                     directory.filePath(QStringLiteral("known_hosts.json")));
    const auto paletteLabel = [&] {
        for (const auto &value : controller.actions())
        {
            const auto action = value.toMap();
            if (action.value(QStringLiteral("id")) == QStringLiteral("application.commandPalette"))
                return action.value(QStringLiteral("label")).toString();
        }
        return QString{};
    };
    const QString initial = paletteLabel();
    QVERIFY(!initial.isEmpty());
    QVERIFY(QCoreApplication::installTranslator(&translator));
    const auto removeTranslator = qScopeGuard([&] {
        QCoreApplication::removeTranslator(&translator);
    });
    controller.retranslateUiState();
    QCOMPARE(paletteLabel(), QStringLiteral("Translated command palette"));
    QCoreApplication::removeTranslator(&translator);
    controller.retranslateUiState();
    QCOMPARE(paletteLabel(), initial);
}

void AppControllerTests::managesActionShortcutsAndDispatchContext()
{
    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    const QString profilesPath = directory.filePath(QStringLiteral("profiles.json"));
    const QString knownHostsPath = directory.filePath(QStringLiteral("known_hosts.json"));
    const QString settingsPath = directory.filePath(QStringLiteral("settings.json"));
    const auto sessionState = std::make_shared<FakeLocalSessionState>();
    const auto factory = [sessionState] {
        return std::make_unique<FakeLocalTerminalSession>(sessionState);
    };

    ztermy::AppController controller(profilesPath, knownHostsPath, settingsPath, factory);
    QSignalSpy registryChanged(&controller, &ztermy::AppController::actionRegistryChanged);
    QSignalSpy actionRequested(&controller, &ztermy::AppController::actionRequested);

    const auto findAction = [&controller] {
        for (const QVariant &entry : controller.actions())
        {
            const QVariantMap action = entry.toMap();
            if (action.value(QStringLiteral("id")) == QStringLiteral("terminal.find"))
            {
                return action;
            }
        }
        return QVariantMap{};
    };

    QVERIFY(!findAction().value(QStringLiteral("enabled")).toBool());
    QVERIFY(!controller.triggerAction(QStringLiteral("terminal.find")));
    QVERIFY(controller.triggerAction(QStringLiteral("application.hosts")));
    QCOMPARE(actionRequested.count(), 1);
    QCOMPARE(actionRequested.constFirst().constFirst().toString(), QStringLiteral("application.hosts"));

    const QVariantMap conflict =
        controller.setActionShortcut(QStringLiteral("terminal.find"), QStringLiteral("Ctrl+Shift+P"));
    QVERIFY(!conflict.value(QStringLiteral("valid")).toBool());
    QVERIFY(!conflict.value(QStringLiteral("error")).toString().isEmpty());

    const QVariantMap changed =
        controller.setActionShortcut(QStringLiteral("terminal.find"), QStringLiteral("Ctrl+Alt+F"));
    QVERIFY(changed.value(QStringLiteral("valid")).toBool());
    QCOMPARE(findAction().value(QStringLiteral("shortcut")).toString(), QStringLiteral("Ctrl+Alt+F"));
    QVERIFY(registryChanged.count() >= 1);

    QVERIFY(!controller.startLocalTerminal().isEmpty());
    QVERIFY(findAction().value(QStringLiteral("enabled")).toBool());
    QVERIFY(controller.triggerAction(QStringLiteral("terminal.find")));
    QCOMPARE(actionRequested.constLast().constFirst().toString(), QStringLiteral("terminal.find"));

    ztermy::AppController reloaded(profilesPath, knownHostsPath, settingsPath, factory);
    QVariantMap reloadedFind;
    for (const QVariant &entry : reloaded.actions())
    {
        const QVariantMap action = entry.toMap();
        if (action.value(QStringLiteral("id")) == QStringLiteral("terminal.find"))
        {
            reloadedFind = action;
            break;
        }
    }
    QCOMPARE(reloadedFind.value(QStringLiteral("shortcut")).toString(), QStringLiteral("Ctrl+Alt+F"));
    QVERIFY(reloaded.resetActionShortcut(QStringLiteral("terminal.find")));
    for (const QVariant &entry : reloaded.actions())
    {
        const QVariantMap action = entry.toMap();
        if (action.value(QStringLiteral("id")) == QStringLiteral("terminal.find"))
        {
            QCOMPARE(action.value(QStringLiteral("shortcut")).toString(), QStringLiteral("Ctrl+Shift+F"));
        }
    }
}

void AppControllerTests::reconnectActionOnlyTargetsAnEndedSavedSshPane()
{
    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    QTcpServer server;
    QVERIFY(server.listen(QHostAddress::LocalHost));
    const QString profilesPath = directory.filePath(QStringLiteral("profiles.json"));
    const QString knownHostsPath = directory.filePath(QStringLiteral("known_hosts.json"));
    const QString settingsPath = directory.filePath(QStringLiteral("settings.json"));
    const std::array profiles{
        ztermy::ssh::SshProfile{.id = "reconnect-shortcut",
                                .name = "Loopback fixture",
                                .host = "127.0.0.1",
                                .port = server.serverPort(),
                                .username = "fixture",
                                .authentication = ztermy::ssh::SshAuthenticationMethod::PrivateKey,
                                .privateKeyPath = "unused-test-key"}};
    QVERIFY(ztermy::ssh::SshProfileStore(profilesPath).save(profiles));
    const auto state = std::make_shared<FakeLocalSessionState>();
    const auto factory = [state] {
        return std::make_unique<FakeLocalTerminalSession>(state);
    };
    ztermy::AppController controller(profilesPath, knownHostsPath, settingsPath, factory);
    const QString actionId = QStringLiteral("terminal.reconnect");
    const auto action = [&] {
        for (const auto &entry : controller.actions())
            if (entry.toMap().value(QStringLiteral("id")) == actionId)
                return entry.toMap();
        return QVariantMap{};
    };
    QVERIFY(!action().value(QStringLiteral("enabled")).toBool());
    QVERIFY(!controller.triggerAction(actionId));
    const auto local = controller.startLocalTerminal();
    QVERIFY(!local.isEmpty());
    QVERIFY(!controller.triggerAction(actionId));
    QVERIFY(!action().value(QStringLiteral("enabled")).toBool());

    using Access = ztermy::AppControllerTestAccess;
    QVERIFY(Access::start(controller,
                          {.host = QStringLiteral("127.0.0.1"),
                           .port = server.serverPort(),
                           .username = QStringLiteral("fixture"),
                           .privateKeyPath = QStringLiteral("unused-test-key"),
                           .knownHostsPath = knownHostsPath},
                          QStringLiteral("reconnect-shortcut")));
    auto &tab = Access::active(controller);
    tab.ssh->stop(); // No authentication or remote command is performed.
    tab.running = false;
    using Phase = ztermy::ssh::SshConnectionPhase;
    for (const auto phase : {Phase::Resolving, Phase::Connecting, Phase::Handshaking, Phase::VerifyingHostKey,
                             Phase::AwaitingHostKeyConfirmation, Phase::Authenticating, Phase::OpeningChannel,
                             Phase::Connected, Phase::Closing})
    {
        tab.sshPhase = phase;
        const auto generation = tab.reconnectGeneration;
        QVERIFY(!action().value(QStringLiteral("enabled")).toBool());
        QVERIFY(!controller.triggerAction(actionId));
        QVERIFY(!controller.reconnectTerminalTab(tab.id));
        QCOMPARE(tab.reconnectGeneration, generation);
    }
    for (const auto phase : {Phase::Disconnected, Phase::Failed})
    {
        tab.sshPhase = phase;
        QVERIFY(action().value(QStringLiteral("enabled")).toBool());
    }
    tab.reconnectPending = true;
    QVERIFY(!controller.triggerAction(actionId));
    tab.reconnectPending = false;
    tab.running = true;
    QVERIFY(!controller.triggerAction(actionId));
    tab.running = false;
    tab.sourceProfileId = QStringLiteral("deleted-profile");
    QVERIFY(!action().value(QStringLiteral("enabled")).toBool());
    QVERIFY(!controller.triggerAction(actionId));
    tab.sourceProfileId = QStringLiteral("reconnect-shortcut");
    const auto generation = tab.reconnectGeneration;
    QVERIFY(controller.triggerAction(actionId));
    QCOMPARE(tab.reconnectGeneration, generation + 1);
    QVERIFY(!controller.triggerAction(actionId));
    QCOMPARE(tab.reconnectGeneration, generation + 1);
    tab.ssh->stop();

    QVERIFY(
        controller.setActionShortcut(actionId, QStringLiteral("Ctrl+Alt+R")).value(QStringLiteral("valid")).toBool());
    ztermy::AppController reloaded(profilesPath, knownHostsPath, settingsPath, factory);
    for (const auto &entry : reloaded.actions())
        if (entry.toMap().value(QStringLiteral("id")) == actionId)
            QCOMPARE(entry.toMap().value(QStringLiteral("shortcut")).toString(), QStringLiteral("Ctrl+Alt+R"));
}

void AppControllerTests::configuresExplorerShellsAndPreservesLiteralDirectories()
{
    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    const auto state = std::make_shared<FakeLocalSessionState>();
    const auto factory = [state] {
        return std::make_unique<FakeLocalTerminalSession>(state);
    };
    ztermy::AppController controller(directory.filePath(QStringLiteral("profiles.json")),
                                     directory.filePath(QStringLiteral("known_hosts.json")),
                                     directory.filePath(QStringLiteral("settings.json")), factory);
    auto choices = controller.windowsIntegrationSettings();
    choices[QStringLiteral("menuMode")] = QStringLiteral("submenu");
    choices[QStringLiteral("singleShell")] = QStringLiteral("commandPrompt");
    choices[QStringLiteral("submenuShells")] =
        QVariantList{QStringLiteral("automatic"), QStringLiteral("commandPrompt")};
    QVERIFY(controller.saveWindowsIntegrationSettings(choices));
    const auto snapshot = controller.explorerMenuConfiguration();
    QCOMPARE(snapshot.size(), 16);
    QCOMPARE(static_cast<unsigned char>(snapshot[8]), 1);
    QCOMPARE(static_cast<unsigned char>(snapshot[9]), 3);
    QCOMPARE(static_cast<unsigned char>(snapshot[10]), (1U << 0) | (1U << 3));
    const auto path = directory.filePath(QStringLiteral("中文 space & % !"));
    QVERIFY(QDir().mkpath(path));
    QVERIFY(!controller.openLocalDirectory(path, QStringLiteral("commandPrompt")).isEmpty());
    QVERIFY(!state->launchSpecs.empty());
    QCOMPARE(state->launchSpecs.back().id, QStringLiteral("commandPrompt"));
    QCOMPARE(state->launchSpecs.back().workingDirectory, path);
    QVERIFY(!state->launchSpecs.back().arguments.contains(path));
    const auto starts = state->starts;
    QVERIFY(controller.openLocalDirectory(path, QStringLiteral("arbitrary.exe")).isEmpty());
    QCOMPARE(state->starts, starts);
    auto invalid = choices;
    invalid[QStringLiteral("submenuShells")] = QStringList{QStringLiteral("evil.exe")};
    QVERIFY(!controller.saveWindowsIntegrationSettings(invalid));
    QCOMPARE(controller.windowsIntegrationSettings(), choices);
    ztermy::AppController reloaded(directory.filePath(QStringLiteral("profiles.json")),
                                   directory.filePath(QStringLiteral("known_hosts.json")),
                                   directory.filePath(QStringLiteral("settings.json")), factory);
    QCOMPARE(reloaded.windowsIntegrationSettings(), choices);
    for (const auto &entry : controller.availableLocalShells())
    {
        const auto shell = entry.toMap();
        if (!shell.value(QStringLiteral("available")).toBool())
            QVERIFY(controller.openLocalDirectory(path, shell.value(QStringLiteral("id")).toString()).isEmpty());
    }
}

void AppControllerTests::preservesShortcutsWhenGlobalRegistrationFails()
{
    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    const QString profiles = directory.filePath(QStringLiteral("profiles.json"));
    const QString hosts = directory.filePath(QStringLiteral("known_hosts.json"));
    const QString settings = directory.filePath(QStringLiteral("settings.json"));
    ztermy::AppController controller(profiles, hosts, settings);
    bool acceptsRegistration = true;
    QString registered;
    controller.setGlobalShortcutHandler([&](const QString &shortcut, bool) {
        if (!acceptsRegistration)
            return false;
        registered = shortcut;
        return true;
    });
    const auto effective = [&] {
        return controller.windowInteractionSettings().value(QStringLiteral("globalShortcut")).toString();
    };
    QVERIFY(controller.setGlobalShortcutFromKey(Qt::Key_F23, Qt::ControlModifier | Qt::AltModifier));
    QCOMPARE(effective(), QStringLiteral("Ctrl+Alt+F23"));
    QCOMPARE(registered, effective());
    QVERIFY(controller.setActionShortcut(QStringLiteral("terminal.find"), QStringLiteral("Ctrl+Alt+F"))
                .value(QStringLiteral("valid"))
                .toBool());
    acceptsRegistration = false;
    QVERIFY(!controller.setGlobalShortcutFromKey(Qt::Key_F23, Qt::ControlModifier | Qt::AltModifier));
    QVERIFY(!controller.setGlobalShortcutFromKey(Qt::Key_F22, Qt::ControlModifier | Qt::AltModifier));
    QVERIFY(!controller.resetAllActionShortcuts());
    QCOMPARE(effective(), QStringLiteral("Ctrl+Alt+F23"));
    QCOMPARE(registered, effective());
    for (const auto &entry : controller.actions())
    {
        const auto action = entry.toMap();
        if (action.value(QStringLiteral("id")).toString() == QStringLiteral("terminal.find"))
            QCOMPARE(action.value(QStringLiteral("shortcut")).toString(), QStringLiteral("Ctrl+Alt+F"));
    }
    acceptsRegistration = true;
    // Applying an unrelated window draft must not overwrite a shortcut saved in its own panel.
    QVERIFY(controller.saveWindowInteractionSettings({{QStringLiteral("tabWidthMode"), QStringLiteral("active")}}));
    QCOMPARE(effective(), QStringLiteral("Ctrl+Alt+F23"));
    ztermy::AppController reloaded(profiles, hosts, settings);
    QCOMPARE(reloaded.windowInteractionSettings().value(QStringLiteral("globalShortcut")).toString(), effective());
    QVERIFY(controller.resetAllActionShortcuts());
    QVERIFY(effective().isEmpty());
    QVERIFY(registered.isEmpty());
    ztermy::AppController resetReloaded(profiles, hosts, settings);
    QVERIFY(resetReloaded.windowInteractionSettings().value(QStringLiteral("globalShortcut")).toString().isEmpty());
    for (const auto &entry : resetReloaded.actions())
    {
        const auto action = entry.toMap();
        if (action.value(QStringLiteral("id")).toString() == QStringLiteral("terminal.find"))
            QCOMPARE(action.value(QStringLiteral("shortcut")).toString(), QStringLiteral("Ctrl+Shift+F"));
    }
    QVERIFY(controller.setGlobalShortcutFromKey(Qt::Key_F22, Qt::ControlModifier | Qt::AltModifier));
    acceptsRegistration = false;
    QVERIFY(!controller.resetApplicationSettings());
    QCOMPARE(effective(), QStringLiteral("Ctrl+Alt+F22"));
    acceptsRegistration = true;
    // An actual persistence failure must restore the native registration, not only the settings value.
    QVERIFY(QFile::remove(settings));
    QVERIFY(QDir().mkpath(settings));
    QVERIFY(!controller.resetApplicationSettings());
    QCOMPARE(effective(), QStringLiteral("Ctrl+Alt+F22"));
    QCOMPARE(registered, effective());
    QVERIFY(QDir().rmdir(settings));
    QVERIFY(controller.resetApplicationSettings());
    QVERIFY(effective().isEmpty());
    QVERIFY(registered.isEmpty());
}

void AppControllerTests::refreshesConfiguredAiModelsAtStartup()
{
    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    QTcpServer provider;
    QVERIFY(provider.listen(QHostAddress::LocalHost, 0));
    int requestCount = 0;
    connect(&provider, &QTcpServer::newConnection, &provider, [&] {
        while (provider.hasPendingConnections())
        {
            QTcpSocket *socket = provider.nextPendingConnection();
            QVERIFY(socket != nullptr);
            auto request = std::make_shared<QByteArray>();
            connect(socket, &QTcpSocket::readyRead, socket, [socket, request, &requestCount] {
                request->append(socket->readAll());
                if (!request->contains("\r\n\r\n"))
                {
                    return;
                }
                ++requestCount;
                const QByteArray body = QByteArrayLiteral(R"({"models":[{"name":"qwen3"},{"name":"gemma3"}]})");
                QByteArray response = QByteArrayLiteral(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nConnection: close\r\nContent-Length: ");
                response += QByteArray::number(body.size());
                response += QByteArrayLiteral("\r\n\r\n");
                response += body;
                socket->write(response);
                socket->disconnectFromHost();
            });
        }
    });

    const QString profilesPath = directory.filePath(QStringLiteral("profiles.json"));
    const QString knownHostsPath = directory.filePath(QStringLiteral("known_hosts.json"));
    const QString settingsPath = directory.filePath(QStringLiteral("settings.json"));
    auto settings = ztermy::config::ApplicationSettings{};
    settings.aiProvider = ztermy::config::AiProviderPreference::ollama;
    settings.aiBaseUrl = QStringLiteral("http://127.0.0.1:%1").arg(provider.serverPort());
    settings.aiModel = QStringLiteral("qwen3");
    QVERIFY(ztermy::config::ApplicationSettingsStore(settingsPath).save(settings));
    const auto sessionState = std::make_shared<FakeLocalSessionState>();
    ztermy::AppController controller(profilesPath, knownHostsPath, settingsPath, [sessionState] {
        return std::make_unique<FakeLocalTerminalSession>(sessionState);
    });

    QTRY_COMPARE_WITH_TIMEOUT(controller.aiAvailableModels(),
                              QStringList({QStringLiteral("gemma3"), QStringLiteral("qwen3")}), 5'000);
    QCOMPARE(requestCount, 1);
    QVERIFY(controller.aiModelsError().isEmpty());
}

void AppControllerTests::refreshesConfiguredAiModelsInBackground()
{
    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    QTcpServer provider;
    QVERIFY(provider.listen(QHostAddress::LocalHost, 0));
    int requestCount = 0;
    connect(&provider, &QTcpServer::newConnection, &provider, [&] {
        while (provider.hasPendingConnections())
        {
            QTcpSocket *socket = provider.nextPendingConnection();
            QVERIFY(socket != nullptr);
            auto request = std::make_shared<QByteArray>();
            connect(socket, &QTcpSocket::readyRead, socket, [socket, request, &requestCount] {
                request->append(socket->readAll());
                if (!request->contains("\r\n\r\n"))
                {
                    return;
                }
                ++requestCount;
                const bool fail = requestCount >= 4;
                const QByteArray body = fail ? QByteArrayLiteral(R"({"error":"temporary catalog failure"})")
                                             : QByteArrayLiteral(R"({"data":[{"id":"model-a"},{"id":"model-b"}]})");
                QByteArray response =
                    fail ? QByteArrayLiteral("HTTP/1.1 500 Internal Server Error\r\nContent-Type: "
                                             "application/json\r\nConnection: close\r\nContent-Length: ")
                         : QByteArrayLiteral("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nConnection: "
                                             "close\r\nContent-Length: ");
                response += QByteArray::number(body.size());
                response += QByteArrayLiteral("\r\n\r\n");
                response += body;
                socket->write(response);
                socket->disconnectFromHost();
            });
        }
    });

    const QString profilesPath = directory.filePath(QStringLiteral("profiles.json"));
    const QString knownHostsPath = directory.filePath(QStringLiteral("known_hosts.json"));
    const QString settingsPath = directory.filePath(QStringLiteral("settings.json"));
    const auto sessionState = std::make_shared<FakeLocalSessionState>();
    ztermy::AppController controller(profilesPath, knownHostsPath, settingsPath, [sessionState] {
        return std::make_unique<FakeLocalTerminalSession>(sessionState);
    });
    const QString endpoint = QStringLiteral("http://127.0.0.1:%1/v1").arg(provider.serverPort());
    QVERIFY(controller.saveAiProviderConfiguration(QStringLiteral("openai-compatible"), endpoint,
                                                   QStringLiteral("model-a"), false, QStringLiteral("auto"),
                                                   QStringLiteral("test-api-key"), false, QStringLiteral("auto")));
    QVERIFY(!controller.aiModelsLoading());

    QTRY_COMPARE_WITH_TIMEOUT(controller.aiAvailableModels(),
                              QStringList({QStringLiteral("model-a"), QStringLiteral("model-b")}), 5'000);
    QCOMPARE(requestCount, 1);
    QVERIFY(controller.aiModelsError().isEmpty());

    QSignalSpy modelsChanged(&controller, &ztermy::AppController::aiModelsChanged);
    QVERIFY(!controller.startLocalTerminal().isEmpty());
    QTRY_VERIFY_WITH_TIMEOUT(modelsChanged.count() >= 1, 5'000);
    QCOMPARE(requestCount, 2);
    modelsChanged.clear();
    QVERIFY(controller.toggleTerminalWorkbench(QStringLiteral("ai")));
    QTRY_VERIFY_WITH_TIMEOUT(modelsChanged.count() >= 1, 5'000);
    QCOMPARE(requestCount, 3);
    QCOMPARE(controller.aiAvailableModels(), QStringList({QStringLiteral("model-a"), QStringLiteral("model-b")}));
    QVERIFY(controller.aiModelsError().isEmpty());

    QVERIFY(controller.toggleTerminalWorkbench(QStringLiteral("ai")));
    QVERIFY(controller.toggleTerminalWorkbench(QStringLiteral("ai")));
    QTRY_COMPARE_WITH_TIMEOUT(requestCount, 4, 5'000);
    QTest::qWait(50);
    QCOMPARE(controller.aiAvailableModels(), QStringList({QStringLiteral("model-a"), QStringLiteral("model-b")}));
    QVERIFY(controller.aiModelsError().isEmpty());
}

void AppControllerTests::clearsAiModelCatalogWhenProviderChangesOrChatGptSignsOut()
{
    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    QTcpServer provider;
    QVERIFY(provider.listen(QHostAddress::LocalHost, 0));
    connect(&provider, &QTcpServer::newConnection, &provider, [&] {
        while (provider.hasPendingConnections())
        {
            QTcpSocket *socket = provider.nextPendingConnection();
            QVERIFY(socket != nullptr);
            auto request = std::make_shared<QByteArray>();
            connect(socket, &QTcpSocket::readyRead, socket, [socket, request] {
                request->append(socket->readAll());
                if (!request->contains("\r\n\r\n"))
                {
                    return;
                }
                const QByteArray body = QByteArrayLiteral(R"({"data":[{"id":"stale-model"}]})");
                QByteArray response = QByteArrayLiteral(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nConnection: close\r\nContent-Length: ");
                response += QByteArray::number(body.size());
                response += QByteArrayLiteral("\r\n\r\n");
                response += body;
                socket->write(response);
                socket->disconnectFromHost();
            });
        }
    });

    const QString profilesPath = directory.filePath(QStringLiteral("profiles.json"));
    const QString knownHostsPath = directory.filePath(QStringLiteral("known_hosts.json"));
    const QString settingsPath = directory.filePath(QStringLiteral("settings.json"));
    const auto sessionState = std::make_shared<FakeLocalSessionState>();
    ztermy::AppController controller(profilesPath, knownHostsPath, settingsPath, [sessionState] {
        return std::make_unique<FakeLocalTerminalSession>(sessionState);
    });
    const QString endpoint = QStringLiteral("http://127.0.0.1:%1/v1").arg(provider.serverPort());

    controller.refreshAiModels(QStringLiteral("openai-compatible"), endpoint, QStringLiteral("test-api-key"));
    QTRY_COMPARE_WITH_TIMEOUT(controller.aiAvailableModels(), QStringList({QStringLiteral("stale-model")}), 5'000);

    QVERIFY(controller.saveAiProviderConfiguration(
        QStringLiteral("openai-chatgpt"), QStringLiteral("https://chatgpt.com/backend-api/codex"),
        QStringLiteral("gpt-5.3-codex"), false, QStringLiteral("ask"), {}, false, QStringLiteral("auto")));
    QVERIFY(controller.aiAvailableModels().isEmpty());
    QVERIFY(!controller.aiModelsLoading());
    QVERIFY(controller.aiModelsError().isEmpty());

    controller.refreshAiModels(QStringLiteral("openai-compatible"), endpoint, QStringLiteral("test-api-key"));
    QTRY_COMPARE_WITH_TIMEOUT(controller.aiAvailableModels(), QStringList({QStringLiteral("stale-model")}), 5'000);
    QVERIFY(controller.signOutAiChatGpt());
    QVERIFY(controller.aiAvailableModels().isEmpty());
    QVERIFY(!controller.aiModelsLoading());
    QVERIFY(controller.aiModelsError().isEmpty());
}

void AppControllerTests::routesAiModelDiscoveryThroughCustomProxy()
{
    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    QTcpServer proxy;
    QVERIFY(proxy.listen(QHostAddress::LocalHost, 0));
    int requestCount = 0;
    QByteArray receivedRequest;
    connect(&proxy, &QTcpServer::newConnection, &proxy, [&] {
        while (proxy.hasPendingConnections())
        {
            QTcpSocket *socket = proxy.nextPendingConnection();
            QVERIFY(socket != nullptr);
            auto request = std::make_shared<QByteArray>();
            connect(socket, &QTcpSocket::readyRead, socket, [socket, request, &requestCount, &receivedRequest] {
                request->append(socket->readAll());
                if (!request->contains("\r\n\r\n"))
                {
                    return;
                }
                ++requestCount;
                receivedRequest = *request;
                const QByteArray body = QByteArrayLiteral(R"({"data":[{"id":"proxy-model"}]})");
                QByteArray response = QByteArrayLiteral(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nConnection: close\r\nContent-Length: ");
                response += QByteArray::number(body.size());
                response += QByteArrayLiteral("\r\n\r\n");
                response += body;
                socket->write(response);
                socket->disconnectFromHost();
            });
        }
    });

    const QString profilesPath = directory.filePath(QStringLiteral("profiles.json"));
    const QString knownHostsPath = directory.filePath(QStringLiteral("known_hosts.json"));
    const QString settingsPath = directory.filePath(QStringLiteral("settings.json"));
    const auto sessionState = std::make_shared<FakeLocalSessionState>();
    ztermy::AppController controller(profilesPath, knownHostsPath, settingsPath, [sessionState] {
        return std::make_unique<FakeLocalTerminalSession>(sessionState);
    });
    const QString proxyUrl = QStringLiteral("http://127.0.0.1:%1").arg(proxy.serverPort());
    QVERIFY(controller.saveAiProxySettings(QStringLiteral("custom"), proxyUrl, {}, {}));
    QVERIFY(controller.saveAiProviderConfiguration(QStringLiteral("openai-compatible"),
                                                   QStringLiteral("http://models.example.test/v1"),
                                                   QStringLiteral("proxy-model"), false, QStringLiteral("auto"),
                                                   QStringLiteral("test-api-key"), false, QStringLiteral("auto")));

    QTRY_COMPARE_WITH_TIMEOUT(controller.aiAvailableModels(), QStringList({QStringLiteral("proxy-model")}), 5'000);
    QCOMPARE(requestCount, 1);
    QVERIFY(receivedRequest.startsWith("GET http://models.example.test/v1/models "));
    QVERIFY(receivedRequest.toLower().contains("\r\nhost: models.example.test\r\n"));
    QVERIFY(controller.aiModelsError().isEmpty());
}

void AppControllerTests::managesMcpServerConfiguration()
{
    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    const QString profiles = directory.filePath(QStringLiteral("profiles.json"));
    const QString knownHosts = directory.filePath(QStringLiteral("known_hosts.json"));
    const QString settings = directory.filePath(QStringLiteral("settings.json"));
    const auto factory = [] {
        return std::make_unique<FakeLocalTerminalSession>(std::make_shared<FakeLocalSessionState>());
    };

    {
        ztermy::AppController controller(profiles, knownHosts, settings, factory);
        QSignalSpy changes(&controller, &ztermy::AppController::mcpConfigurationChanged);
        QVERIFY(controller.saveMcpServer(QStringLiteral("local-test"), QStringLiteral("local_test"),
                                         QCoreApplication::applicationFilePath(), {}, {}, QStringLiteral("observe"),
                                         false));
        QVERIFY(changes.count() > 0);
        QCOMPARE(controller.mcpServers().size(), 1);
        const QVariantMap server = controller.mcpServers().constFirst().toMap();
        QCOMPARE(server.value(QStringLiteral("namespace")).toString(), QStringLiteral("local_test"));
        QCOMPARE(server.value(QStringLiteral("state")).toString(), QStringLiteral("disabled"));
        QVERIFY(controller.mcpTools().isEmpty());
        QVERIFY(controller.restartMcpServer(QStringLiteral("local-test")));
        QVERIFY(!controller.setMcpToolApproved(QStringLiteral("local-test"), QStringLiteral("missing"),
                                               QString(64, QLatin1Char('a')), true));
    }

    ztermy::AppController reloaded(profiles, knownHosts, settings, factory);
    QCOMPARE(reloaded.mcpServers().size(), 1);
    QVERIFY(reloaded.removeMcpServer(QStringLiteral("local-test")));
    QVERIFY(reloaded.mcpServers().isEmpty());
}

void AppControllerTests::restoresCompleteAgentPresentationFromHistory()
{
    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    const auto sessionState = std::make_shared<FakeLocalSessionState>();
    ztermy::AppController controller(
        directory.filePath(QStringLiteral("profiles.json")), directory.filePath(QStringLiteral("known_hosts.json")),
        directory.filePath(QStringLiteral("settings.json")), directory.filePath(QStringLiteral("credentials.zvlt")),
        ztermy::config::StorageMode::portable, [sessionState] {
            return std::make_unique<FakeLocalTerminalSession>(sessionState);
        });
    QVERIFY(controller.initializePortableCredentialVault(QStringLiteral("agent history password")));
    QVERIFY(controller.setAiConversationHistoryEnabled(true));
    QVERIFY(!controller.startLocalTerminal().isEmpty());

    auto *history = qobject_cast<ztermy::ai::AiConversationHistoryModel *>(controller.aiConversationHistory());
    QVERIFY(history != nullptr);
    const QString conversationId = QStringLiteral("agent-presentation-history");
    ztermy::ai::AiStoredConversation stored{
        .id = conversationId,
        .title = QStringLiteral("Inspect disks"),
        .updatedAtUtc = QDateTime::currentDateTimeUtc(),
        .messages = {
            {.role = QStringLiteral("user"), .text = QStringLiteral("Inspect disk usage")},
            {.role = QStringLiteral("assistant"),
             .text = QStringLiteral("Disk usage is healthy."),
             .reasoning = QStringLiteral("Inspect the filesystem table first."),
             .toolActivities = {{.id = "tool-1",
                                 .name = "run_command",
                                 .summary = "df -h",
                                 .argumentsJson = R"({"command":"df -h"})",
                                 .resultJson = R"({"ok":true,"output":"disk table"})",
                                 .state = "succeeded",
                                 .resultCode = "ok",
                                 .sideEffecting = true}},
             .usage = ztermy::ai::AiTokenUsage{.inputTokens = 30, .outputTokens = 9, .reasoningTokens = 4},
             .metrics =
                 ztermy::ai::AiTurnMetrics{.wallTimeMilliseconds = 680, .firstTokenMilliseconds = 125, .retryCount = 1},
             .estimatedCostUsd = 0.00051,
             .costCatalogDate = QStringLiteral("2026-08-15"),
             .longContextRates = true}}};
    history->persist(stored);
    QTRY_COMPARE(history->rowCount(), 1);
    QTRY_VERIFY(!history->busy());

    QVERIFY(controller.restoreAiConversationHistory(conversationId));
    auto *conversation = qobject_cast<ztermy::ai::AiConversationModel *>(controller.activeAiConversation());
    QVERIFY(conversation != nullptr);
    QCOMPARE(conversation->rowCount(), 2);
    QCOMPARE(conversation->data(conversation->index(1), ztermy::ai::AiConversationModel::ReasoningRole).toString(),
             QStringLiteral("Inspect the filesystem table first."));
    const QVariantList activities =
        conversation->data(conversation->index(1), ztermy::ai::AiConversationModel::ToolActivitiesRole).toList();
    QCOMPARE(activities.size(), 1);
    QCOMPARE(activities.constFirst().toMap().value(QStringLiteral("summary")).toString(), QStringLiteral("df -h"));
    QCOMPARE(activities.constFirst().toMap().value(QStringLiteral("argumentsJson")).toString(),
             QStringLiteral(R"({"command":"df -h"})"));
    QCOMPARE(activities.constFirst().toMap().value(QStringLiteral("resultJson")).toString(),
             QStringLiteral(R"({"ok":true,"output":"disk table"})"));
    QCOMPARE(conversation->data(conversation->index(1), ztermy::ai::AiConversationModel::InputTokensRole).toULongLong(),
             qulonglong{30});
    QCOMPARE(conversation->data(conversation->index(1), ztermy::ai::AiConversationModel::WallTimeMillisecondsRole)
                 .toULongLong(),
             qulonglong{680});
    QVERIFY(
        conversation->data(conversation->index(1), ztermy::ai::AiConversationModel::EstimatedCostKnownRole).toBool());
}

void AppControllerTests::exposesProviderFailureRecoveryActions()
{
    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    const auto sessionState = std::make_shared<FakeLocalSessionState>();
    ztermy::AppController controller(directory.filePath(QStringLiteral("profiles.json")),
                                     directory.filePath(QStringLiteral("known_hosts.json")),
                                     directory.filePath(QStringLiteral("settings.json")), [sessionState] {
                                         return std::make_unique<FakeLocalTerminalSession>(sessionState);
                                     });
    QVERIFY(!controller.startLocalTerminal().isEmpty());

    QTcpServer provider;
    QVERIFY(provider.listen(QHostAddress::LocalHost, 0));
    QObject::connect(&provider, &QTcpServer::newConnection, &controller, [&provider] {
        while (QTcpSocket *socket = provider.nextPendingConnection())
        {
            QObject::connect(socket, &QTcpSocket::readyRead, socket, [socket] {
                QByteArray request = socket->property("requestBuffer").toByteArray();
                request += socket->readAll();
                socket->setProperty("requestBuffer", request);
                if (!request.contains("\r\n\r\n") || socket->property("responseSent").toBool())
                {
                    return;
                }
                socket->setProperty("responseSent", true);
                const QByteArray body =
                    R"({"error":{"message":"Invalid API key","type":"authentication_error","code":"invalid_api_key"}})";
                QByteArray response = "HTTP/1.1 401 Unauthorized\r\nContent-Type: application/json\r\nConnection: "
                                      "close\r\nContent-Length: ";
                response += QByteArray::number(body.size());
                response += "\r\n\r\n";
                response += body;
                socket->write(response);
                socket->disconnectFromHost();
            });
        }
    });

    const QString endpoint = QStringLiteral("http://127.0.0.1:%1").arg(provider.serverPort());
    QVERIFY(controller.saveAiProviderSettings(QStringLiteral("ollama"), endpoint, QStringLiteral("/api/chat"),
                                              QStringLiteral("qwen3"), false, QStringLiteral("ask")));
    QVERIFY(controller.sendAiMessage(QStringLiteral("Summarize the current terminal.")));
    QTRY_COMPARE_WITH_TIMEOUT(controller.activeAiState(), QStringLiteral("error"), 5'000);

    const QVariantMap recovery = controller.activeAiErrorRecovery();
    QCOMPARE(recovery.value(QStringLiteral("code")).toString(), QStringLiteral("authentication"));
    QVERIFY(recovery.value(QStringLiteral("messageAnchored")).toBool());
    QVERIFY(recovery.value(QStringLiteral("retryAvailable")).toBool());
    QVERIFY(recovery.value(QStringLiteral("settingsAvailable")).toBool());
    QVERIFY(!recovery.value(QStringLiteral("newConversationAvailable")).toBool());
    QVERIFY(recovery.value(QStringLiteral("hint")).toString().contains(QStringLiteral("API key")));

    controller.clearAiConversation();
    QCOMPARE(controller.activeAiState(), QStringLiteral("idle"));
    QVERIFY(controller.activeAiErrorRecovery().isEmpty());
}

void AppControllerTests::retriesProviderResponseWithoutRepeatingCompletedTool_data()
{
    QTest::addColumn<QString>("command");
    QTest::newRow("short") << QStringLiteral("echo retry-once");
    QTest::newRow("long-multiline") << QStringLiteral("cat <<'ZTERMY_TEST'\n")
                                           + QStringLiteral("long command fixture row\n").repeated(120)
                                           + QStringLiteral("ZTERMY_TEST");
}

void AppControllerTests::retriesProviderResponseWithoutRepeatingCompletedTool()
{
    QFETCH(QString, command);
    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    const auto sessionState = std::make_shared<FakeLocalSessionState>();
    ztermy::AppController controller(directory.filePath(QStringLiteral("profiles.json")),
                                     directory.filePath(QStringLiteral("known_hosts.json")),
                                     directory.filePath(QStringLiteral("settings.json")), [sessionState] {
                                         return std::make_unique<FakeLocalTerminalSession>(sessionState);
                                     });
    QVERIFY(!controller.startLocalTerminal().isEmpty());

    QTcpServer provider;
    QVERIFY(provider.listen(QHostAddress::LocalHost, 0));
    QList<QByteArray> requestBodies;
    QObject::connect(&provider, &QTcpServer::newConnection, &controller, [&provider, &requestBodies, command] {
        while (QTcpSocket *socket = provider.nextPendingConnection())
        {
            QObject::connect(socket, &QTcpSocket::readyRead, socket, [socket, &requestBodies, command] {
                QByteArray request = socket->property("requestBuffer").toByteArray();
                request += socket->readAll();
                socket->setProperty("requestBuffer", request);
                if (socket->property("responseSent").toBool())
                {
                    return;
                }
                const qsizetype headerEnd = request.indexOf("\r\n\r\n");
                if (headerEnd < 0)
                {
                    return;
                }
                qsizetype contentLength = 0;
                const QList<QByteArray> headerLines = request.first(headerEnd).split('\n');
                for (QByteArray line : headerLines)
                {
                    line = line.trimmed();
                    if (line.toLower().startsWith("content-length:"))
                    {
                        contentLength = line.sliced(qsizetype{15}).trimmed().toLongLong();
                        break;
                    }
                }
                const qsizetype bodyOffset = headerEnd + qsizetype{4};
                if (request.size() - bodyOffset < contentLength)
                {
                    return;
                }

                socket->setProperty("responseSent", true);
                if (request.startsWith("GET "))
                {
                    const QByteArray body = R"({"models":[{"name":"qwen3"}]})";
                    QByteArray response =
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nConnection: close\r\nContent-Length: ";
                    response += QByteArray::number(body.size());
                    response += "\r\n\r\n";
                    response += body;
                    socket->write(response);
                    socket->disconnectFromHost();
                    return;
                }
                requestBodies.push_back(request.sliced(bodyOffset, contentLength));
                QByteArray body;
                if (requestBodies.size() == 1)
                {
                    const QJsonObject function{
                        {QStringLiteral("name"), QStringLiteral("run_command")},
                        {QStringLiteral("arguments"),
                         QJsonObject{{QStringLiteral("command"), command}, {QStringLiteral("timeout_ms"), 1}}}};
                    body = QJsonDocument(
                               QJsonObject{
                                   {QStringLiteral("message"),
                                    QJsonObject{{QStringLiteral("content"), QString{}},
                                                {QStringLiteral("tool_calls"),
                                                 QJsonArray{QJsonObject{{QStringLiteral("function"), function}}}}}},
                                   {QStringLiteral("done"), true}})
                               .toJson(QJsonDocument::Compact)
                           + '\n';
                }
                else if (requestBodies.size() == 2)
                {
                    body = R"({"error":"temporary upstream failure"})"
                           "\n";
                }
                else
                {
                    body =
                        R"({"message":{"content":"continued without rerunning"},"done":true,"prompt_eval_count":9,"eval_count":3})"
                        "\n";
                }
                QByteArray response = "HTTP/1.1 200 OK\r\nContent-Type: application/x-ndjson\r\nConnection: close\r\n"
                                      "Content-Length: ";
                response += QByteArray::number(body.size());
                response += "\r\n\r\n";
                response += body;
                socket->write(response);
                socket->disconnectFromHost();
            });
        }
    });

    const QString endpoint = QStringLiteral("http://127.0.0.1:%1").arg(provider.serverPort());
    QVERIFY(controller.saveAiProviderSettings(QStringLiteral("ollama"), endpoint, QStringLiteral("/api/chat"),
                                              QStringLiteral("qwen3"), false, QStringLiteral("yolo")));
    QByteArray expectedInput = command.toUtf8();
    expectedInput.replace('\n', '\r');
    const auto commandDispatchCount = [&sessionState, &expectedInput] {
        return std::ranges::count_if(sessionState->inputs, [&expectedInput](const QByteArray &input) {
            return input.trimmed() == expectedInput;
        });
    };
    QCOMPARE(commandDispatchCount(), 0);
    QVERIFY(controller.sendAiMessage(QStringLiteral("Inspect disk usage")));
    QTRY_COMPARE_WITH_TIMEOUT(controller.activeAiState(), QStringLiteral("error"), 5'000);
    QCOMPARE(commandDispatchCount(), 1);

    QVERIFY(controller.retryAiMessage());
    QCOMPARE(commandDispatchCount(), 1);
    QTRY_COMPARE_WITH_TIMEOUT(controller.activeAiState(), QStringLiteral("complete"), 5'000);
    QCOMPARE(commandDispatchCount(), 1);
    QCOMPARE(requestBodies.size(), 3);

    const QJsonArray retryMessages =
        QJsonDocument::fromJson(requestBodies.at(2)).object().value(QStringLiteral("messages")).toArray();
    int originalPromptCount = 0;
    bool foundToolEvidence = false;
    bool foundRetryContinuation = false;
    for (const auto &value : retryMessages)
    {
        const QString content = value.toObject().value(QStringLiteral("content")).toString();
        originalPromptCount += content == QStringLiteral("Inspect disk usage") ? 1 : 0;
        foundToolEvidence = foundToolEvidence || content.contains(command.section(QChar{'\n'}, 0, 0));
        foundRetryContinuation =
            foundRetryContinuation || content.contains(QStringLiteral("do not repeat side-effecting actions"));
    }
    QCOMPARE(originalPromptCount, 1);
    QVERIFY(foundToolEvidence);
    QVERIFY(foundRetryContinuation);

    auto *conversation = qobject_cast<ztermy::ai::AiConversationModel *>(controller.activeAiConversation());
    QVERIFY(conversation != nullptr);
    QCOMPARE(conversation->rowCount(), 3);
    QCOMPARE(conversation->data(conversation->index(0), ztermy::ai::AiConversationModel::MessageRole).toString(),
             QStringLiteral("user"));
    QCOMPARE(conversation->data(conversation->index(1), ztermy::ai::AiConversationModel::StateRole).toString(),
             QStringLiteral("failed"));
    QCOMPARE(conversation->data(conversation->index(2), ztermy::ai::AiConversationModel::TextRole).toString(),
             QStringLiteral("continued without rerunning"));
    const QVariantList commandActivities =
        conversation->data(conversation->index(1), ztermy::ai::AiConversationModel::ToolActivitiesRole).toList();
    QCOMPARE(commandActivities.size(), 1);
    const QVariantMap commandActivity = commandActivities.constFirst().toMap();
    QCOMPARE(commandActivity.value(QStringLiteral("state")).toString(), QStringLiteral("failed"));
    QCOMPARE(commandActivity.value(QStringLiteral("resultCode")).toString(), QStringLiteral("timeout"));
    QCOMPARE(QJsonDocument::fromJson(commandActivity.value(QStringLiteral("argumentsJson")).toString().toUtf8())
                 .object()
                 .value(QStringLiteral("command"))
                 .toString(),
             command);
}

void AppControllerTests::compactsConversationContextWithoutDeletingTranscript()
{
    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    const auto sessionState = std::make_shared<FakeLocalSessionState>();
    ztermy::AppController controller(directory.filePath(QStringLiteral("profiles.json")),
                                     directory.filePath(QStringLiteral("known_hosts.json")),
                                     directory.filePath(QStringLiteral("settings.json")), [sessionState] {
                                         return std::make_unique<FakeLocalTerminalSession>(sessionState);
                                     });
    QVERIFY(!controller.startLocalTerminal().isEmpty());
    auto *conversation = qobject_cast<ztermy::ai::AiConversationModel *>(controller.activeAiConversation());
    QVERIFY(conversation != nullptr);

    const QString verbosePayload(2'000, QLatin1Char('x'));
    for (int index = 0; index < 6; ++index)
    {
        QVERIFY(conversation->appendUserMessage(QStringLiteral("request-%1 ").arg(index) + verbosePayload) != 0);
        const auto assistantId = conversation->beginAssistantMessage();
        QVERIFY(assistantId != 0);
        QVERIFY(conversation->appendAssistantDelta(assistantId,
                                                   QStringLiteral("response-%1 ").arg(index) + verbosePayload));
        QVERIFY(conversation->completeAssistantMessage(assistantId));
    }
    QCOMPARE(conversation->rowCount(), 12);

    QVERIFY(controller.compactAiConversation());
    QCOMPARE(conversation->rowCount(), 12);
    const QVariantMap compaction = controller.activeAiCompaction();
    QVERIFY(compaction.value(QStringLiteral("visible")).toBool());
    QVERIFY(compaction.value(QStringLiteral("compacted")).toBool());
    QVERIFY(compaction.value(QStringLiteral("manual")).toBool());
    QCOMPARE(compaction.value(QStringLiteral("itemCount")).toULongLong(), qulonglong{8});
    QVERIFY(compaction.value(QStringLiteral("removedBytes")).toULongLong() > 0);
    QVERIFY(compaction.value(QStringLiteral("estimatedInputTokens")).toULongLong() > 0);

    controller.dismissAiCompactionNotice();
    QCOMPARE(controller.activeAiCompaction(), QVariantMap{});

    controller.clearAiConversation();
    QCOMPARE(conversation->rowCount(), 0);
    QCOMPARE(controller.activeAiCompaction(), QVariantMap{});
    QVERIFY(!controller.compactAiConversation());
    QVERIFY(!controller.activeAiError().isEmpty());
}

void AppControllerTests::persistsConnectionHistorySwitchWithoutStoppingSessions()
{
    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    const QString profiles = directory.filePath(QStringLiteral("profiles.json"));
    const QString hosts = directory.filePath(QStringLiteral("known_hosts.json"));
    const QString settings = directory.filePath(QStringLiteral("settings.json"));
    const auto state = std::make_shared<FakeLocalSessionState>();
    {
        ztermy::AppController controller(profiles, hosts, settings, [state] {
            return std::make_unique<FakeLocalTerminalSession>(state);
        });
        auto *history = qobject_cast<ztermy::logging::ConnectionHistoryController *>(controller.connectionHistory());
        QVERIFY(history);
        QVERIFY(controller.connectionHistoryEnabled());
        QVERIFY(controller.setConnectionHistoryEnabled(false));
        QVERIFY(!controller.startLocalTerminal().isEmpty());
        QVERIFY(history->entries().isEmpty());
        QVERIFY(controller.setConnectionHistoryEnabled(true));
        QVERIFY(history->entries().isEmpty());
        QVERIFY(!controller.startLocalTerminal().isEmpty());
        QCOMPARE(history->entries().size(), 1);
        QVERIFY(controller.setConnectionHistoryEnabled(false));
        QCOMPARE(history->entries().front().toMap().value(QStringLiteral("phase")).toString(),
                 QStringLiteral("recording-stopped"));
        QVERIFY(controller.saveLocalShellPreference(QStringLiteral("windowsPowerShell")));
        QVERIFY(!controller.connectionHistoryEnabled());
        QTRY_COMPARE(state->starts, 2);
        QCOMPARE(state->stops, 0);
    }
    {
        ztermy::AppController reopened(profiles, hosts, settings, [state] {
            return std::make_unique<FakeLocalTerminalSession>(state);
        });
        QVERIFY(!reopened.connectionHistoryEnabled());
        auto *history = qobject_cast<ztermy::logging::ConnectionHistoryController *>(reopened.connectionHistory());
        QVERIFY(history);
        const auto existing = history->entries();
        QVERIFY(!reopened.startLocalTerminal().isEmpty());
        QCOMPARE(history->entries(), existing);
        QVERIFY(reopened.resetApplicationSettings());
        QVERIFY(reopened.connectionHistoryEnabled());
        QCOMPARE(reopened.effectsTier(), QStringLiteral("full"));
        QVERIFY(!reopened.saveEffectsTier(QStringLiteral("shiny")));
        QVERIFY(reopened.saveEffectsTier(QStringLiteral("reduced")));
        QCOMPARE(reopened.effectsTier(), QStringLiteral("reduced"));
        QVERIFY(reopened.resetApplicationSettings());
        QCOMPARE(reopened.effectsTier(), QStringLiteral("full"));
        QCOMPARE(reopened.terminalThemeId(), QStringLiteral("ztermy-dark"));
        QVERIFY(reopened.terminalThemes().size() >= 4);
        QVERIFY(!reopened.saveTerminalTheme(QStringLiteral("no-such-theme")));
        const int schemesBefore = state->colorSchemes;
        const auto tabCount = static_cast<int>(reopened.terminalTabs().size());
        QVERIFY(tabCount >= 1);
        QVERIFY(reopened.saveTerminalTheme(QStringLiteral("nord")));
        QCOMPARE(reopened.terminalThemeId(), QStringLiteral("nord"));
        QCOMPARE(reopened.terminalThemeColors().value(QStringLiteral("background")).toString(),
                 QStringLiteral("#2E3440"));
        QCOMPARE(state->colorSchemes, schemesBefore + tabCount);
        reopened.previewTerminalTheme(QStringLiteral("dracula"));
        QCOMPARE(reopened.terminalThemeId(), QStringLiteral("dracula"));
        reopened.endTerminalThemePreview();
        QCOMPARE(reopened.terminalThemeId(), QStringLiteral("nord"));
        QCOMPARE(state->colorSchemes, schemesBefore + (3 * tabCount));
        QVERIFY(reopened.resetApplicationSettings());
        QCOMPARE(reopened.terminalThemeId(), QStringLiteral("ztermy-dark"));
        // Per-row reset (UI V2 chapter 5) compares drafts against these tokens.
        const QVariantMap defaults = reopened.applicationSettingsDefaults();
        QCOMPARE(defaults.size(), 41);
        QCOMPARE(defaults.value(QStringLiteral("windowInteraction")).toMap(), reopened.windowInteractionSettings());
        QCOMPARE(defaults.value(QStringLiteral("closeToTray")).toBool(), reopened.closeToTray());
        QCOMPARE(defaults.value(QStringLiteral("performanceMode")).toBool(), reopened.performanceMode());
        QCOMPARE(defaults.value(QStringLiteral("terminalHistoryLines")).toInt(), 10000);
        QCOMPARE(defaults.value(QStringLiteral("windowsIntegration")).toMap(),
                 ztermy::config::WindowsIntegrationSettings{}.toJson().toVariantMap());
        QCOMPARE(defaults.value(QStringLiteral("terminalTheme")).toString(), QStringLiteral("ztermy-dark"));
        QCOMPARE(defaults.value(QStringLiteral("theme")).toString(), reopened.themePreference());
        QCOMPARE(defaults.value(QStringLiteral("effectsTier")).toString(), QStringLiteral("full"));
        QCOMPARE(defaults.value(QStringLiteral("terminalFontSize")).toDouble(), reopened.terminalFontSize());
        QCOMPARE(defaults.value(QStringLiteral("terminalFontWeight")).toInt(), reopened.terminalFontWeight());
        QCOMPARE(defaults.value(QStringLiteral("terminalLineHeight")).toDouble(), reopened.terminalLineHeight());
        QCOMPARE(defaults.value(QStringLiteral("terminalCellWidth")).toDouble(), reopened.terminalCellWidth());
        QCOMPARE(defaults.value(QStringLiteral("terminalWordDelimiters")).toString(),
                 reopened.terminalWordDelimiters());
        QVERIFY(defaults.value(QStringLiteral("confirmMultilinePaste")).toBool());
        QVERIFY(!defaults.value(QStringLiteral("closePaneOnSessionEnd")).toBool());
        QVERIFY(defaults.value(QStringLiteral("preserveTerminalSessions")).toBool());
        QVERIFY(defaults.value(QStringLiteral("reopenLocalSessions")).toBool());
        QVERIFY(!defaults.value(QStringLiteral("reconnectRemoteSessions")).toBool());
        QFile futureSettings(settings);
        QVERIFY(futureSettings.open(QIODevice::WriteOnly | QIODevice::Truncate));
        QVERIFY(futureSettings.write("{\"version\":9999}") > 0);
        futureSettings.close();
        QVERIFY(!reopened.setConnectionHistoryEnabled(false));
        QVERIFY(reopened.connectionHistoryEnabled()); // Failed persistence cannot change runtime policy.
        reopened.previewTerminalTheme(QStringLiteral("nord"));
        QVERIFY(!reopened.saveTerminalTheme(QStringLiteral("nord")));
        QCOMPARE(reopened.terminalThemeId(), QStringLiteral("nord"));
        reopened.endTerminalThemePreview();
        QCOMPARE(reopened.terminalThemeId(), QStringLiteral("ztermy-dark"));
    }
}

void AppControllerTests::bindsRemoteRequestsAndHistoryToConnectionIdentity()
{
    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    QTcpServer firstServer;
    QTcpServer secondServer;
    QVERIFY(firstServer.listen(QHostAddress::LocalHost));
    QVERIFY(secondServer.listen(QHostAddress::LocalHost));
    const QString profilesPath = directory.filePath(QStringLiteral("profiles.json"));
    const std::array profiles{
        ztermy::ssh::SshProfile{.id = "bound-session",
                                .name = "Fixture",
                                .host = "127.0.0.1",
                                .port = firstServer.serverPort(),
                                .username = "first-user",
                                .authentication = ztermy::ssh::SshAuthenticationMethod::PrivateKey,
                                .privateKeyPath = "unused-test-key"}};
    QVERIFY(ztermy::ssh::SshProfileStore(profilesPath).save(profiles));
    ztermy::AppController controller(profilesPath, directory.filePath(QStringLiteral("known_hosts.json")));
    using Access = ztermy::AppControllerTestAccess;
    QVERIFY(Access::start(controller,
                          {.host = QStringLiteral("127.0.0.1"),
                           .port = firstServer.serverPort(),
                           .username = QStringLiteral("first-user"),
                           .privateKeyPath = QStringLiteral("unused-test-key"),
                           .knownHostsPath = directory.filePath(QStringLiteral("known_hosts.json"))},
                          QStringLiteral("bound-session")));
    auto &tab = Access::active(controller);
    tab.ssh->stop(); // The loopback fixture never authenticates or executes a Shell command.
    tab.running = false;
    // Model the settled end state rather than leaving the previous queued
    // connecting phase on this manually stopped fixture.
    tab.sshPhase = ztermy::ssh::SshConnectionPhase::Disconnected;
    const quint64 previousGeneration = tab.historyRequestId;
    Access::historyResult(controller, previousGeneration, {{.command = "first-user-only"}});
    tab.capturedHistory.push_back({.command = "session-only"});
    tab.inputHistoryBuffer = "partial-input";
    auto oldCancellation = std::make_shared<std::stop_source>();
    tab.historyCancellation = oldCancellation;
    tab.pendingDropLocalFiles = {QStringLiteral("pending-old-upload")};
    tab.terminalWorkingDirectory = QStringLiteral("/old-user-directory");
    tab.sftpSession = std::make_unique<ztermy::sftp::SftpSession>();
    Access::wireSftp(controller);
    auto queuedOldSignal = std::async(std::launch::async, [source = tab.sftpSession.get()] {
        emit source->homeDirectoryReady(QStringLiteral("/old-user-home"));
    });
    queuedOldSignal.get();
    const auto queuedBeforeReconnect = tab.remoteRequestProvider;
    QCOMPARE(tab.history.size(), std::size_t{1});

    QVERIFY(controller.saveHostProfileWithCredential(QStringLiteral("bound-session"), QStringLiteral("Edited"),
                                                     QStringLiteral("127.0.0.1"), secondServer.serverPort(),
                                                     QStringLiteral("second-user"), QStringLiteral("private-key"),
                                                     QStringLiteral("unused-test-key"), false, {}, {}, false, {}, {},
                                                     {}, false, {{QStringLiteral("identityReference"), QString{}}}));
    auto beforeReconnect = Access::remoteRequest(controller);
    QVERIFY(beforeReconnect.has_value());
    QCOMPARE(beforeReconnect->port, firstServer.serverPort());
    QCOMPARE(beforeReconnect->username, QStringLiteral("first-user"));

    QVERIFY(controller.reconnectTerminalTab(tab.id));
    tab.ssh->stop();
    tab.sftpSession = std::make_unique<ztermy::sftp::SftpSession>();
    tab.sftpHomePath = QStringLiteral("/new-user-home");
    QCoreApplication::sendPostedEvents(nullptr, QEvent::MetaCall);
    QCOMPARE(tab.sftpHomePath, QStringLiteral("/new-user-home"));
    auto afterReconnect = Access::remoteRequest(controller);
    QVERIFY(afterReconnect.has_value());
    QCOMPARE(afterReconnect->port, secondServer.serverPort());
    QCOMPARE(afterReconnect->username, QStringLiteral("second-user"));
    QVERIFY(oldCancellation->stop_requested());
    QVERIFY(tab.history.empty());
    QVERIFY(tab.capturedHistory.empty());
    QVERIFY(tab.inputHistoryBuffer.isEmpty());
    QVERIFY(tab.pendingDropLocalFiles.isEmpty());
    QVERIFY(tab.terminalWorkingDirectory.isEmpty());
    const auto alreadyQueued = queuedBeforeReconnect();
    QVERIFY(alreadyQueued.has_value());
    QCOMPARE(alreadyQueued->port, firstServer.serverPort());
    QCOMPARE(alreadyQueued->username, QStringLiteral("first-user"));
    QVERIFY(tab.historyRequestId > previousGeneration);
    Access::historyResult(controller, previousGeneration, {{.command = "late-first-user-result"}});
    QVERIFY(tab.history.empty());
    Access::historyResult(controller, tab.historyRequestId, {{.command = "second-user-only"}});
    QCOMPARE(tab.history.size(), std::size_t{1});
    QCOMPARE(tab.history.front().command, std::string("second-user-only"));
    tab.remoteRequestProvider = {};
    QVERIFY(!Access::remoteRequest(controller).has_value());
    Access::bind(controller, {.host = QStringLiteral("127.0.0.1"),
                              .port = firstServer.serverPort(),
                              .username = QStringLiteral("mismatched-user")});
    QVERIFY(!Access::remoteRequest(controller).has_value());
}

void AppControllerTests::refreshesShellHistoryWithoutInputAndPreservesSnapshotOnFailure()
{
    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    const bool hadAppData = qEnvironmentVariableIsSet("APPDATA");
    const QByteArray originalAppData = qgetenv("APPDATA");
    const auto restoreEnvironment = qScopeGuard([&] {
        if (hadAppData)
            qputenv("APPDATA", originalAppData);
        else
            qunsetenv("APPDATA");
    });
    qputenv("APPDATA", directory.path().toUtf8());
    const QString historyPath =
        directory.filePath(QStringLiteral("Microsoft/Windows/PowerShell/PSReadLine/ConsoleHost_history.txt"));
    QVERIFY(QDir{}.mkpath(QFileInfo(historyPath).absolutePath()));
    QFile history(historyPath);
    QVERIFY(history.open(QIODevice::WriteOnly));
    QCOMPARE(history.write("Get-Date\n"), 9);
    history.close();
    const auto state = std::make_shared<FakeLocalSessionState>();
    ztermy::AppController controller(directory.filePath(QStringLiteral("profiles.json")),
                                     directory.filePath(QStringLiteral("known_hosts.json")), [state] {
                                         return std::make_unique<FakeLocalTerminalSession>(state);
                                     });
    const QString first = controller.startLocalTerminalWithShell(QStringLiteral("windowsPowerShell"));
    QVERIFY(!first.isEmpty());
    QSignalSpy completed(&controller,
                         SIGNAL(terminalHistoryTaskCompleted(QString, quint64, ShellHistoryEntries, QString)));
    QVERIFY(completed.isValid());
    controller.refreshTerminalHistory();
    controller.refreshTerminalHistory();
    QTRY_COMPARE(controller.terminalHistoryState(), QStringLiteral("ready"));
    QCOMPARE(completed.count(), 1);
    QCOMPARE(controller.terminalHistory().size(), 1);
    QCOMPARE(controller.terminalHistory().constFirst().toMap().value(QStringLiteral("command")).toString(),
             QStringLiteral("Get-Date"));
    QVERIFY(history.open(QIODevice::Append));
    QCOMPARE(history.write("Get-Location\n"), 13);
    history.close();
    controller.refreshTerminalHistory();
    QCOMPARE(controller.terminalHistory().size(), 1); // Old snapshot stays visible while reading.
    QTRY_COMPARE(controller.terminalHistoryState(), QStringLiteral("ready"));
    QCOMPARE(completed.count(), 2);
    QCOMPARE(controller.terminalHistory().size(), 2);
    const auto snapshot = controller.terminalHistory();
    // A directory at the file path is a deterministic I/O failure, not an empty history file.
    QVERIFY(history.remove());
    QVERIFY(QDir{}.mkpath(historyPath));
    controller.refreshTerminalHistory();
    QTRY_COMPARE(controller.terminalHistoryState(), QStringLiteral("error"));
    QCOMPARE(controller.terminalHistory(), snapshot);
    QVERIFY(!controller.terminalHistoryError().isEmpty());
    const QString second = controller.startLocalTerminalWithShell(QStringLiteral("windowsPowerShell"));
    QVERIFY(!second.isEmpty());
    QVERIFY(controller.terminalHistory().isEmpty());
    QVERIFY(controller.activateTerminalTab(first));
    QCOMPARE(controller.terminalHistory(), snapshot);
    QVERIFY(state->inputs.isEmpty());
    QVERIFY(state->pastes.isEmpty());
}

void AppControllerTests::unifiesThemePolicyAndSystemAppearance()
{
    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    ztermy::AppController controller(directory.filePath(QStringLiteral("profiles.json")),
                                     directory.filePath(QStringLiteral("known_hosts")),
                                     directory.filePath(QStringLiteral("settings.json")));
    controller.setSystemDarkMode(true);
    QVERIFY(controller.saveThemePolicy(QStringLiteral("system"), QStringLiteral("nord"),
                                       QStringLiteral("solarized-light"), QStringLiteral("dracula")));
    QCOMPARE(controller.terminalThemeId(), QStringLiteral("dracula"));
    controller.setSystemDarkMode(false);
    QCOMPARE(controller.terminalThemeId(), QStringLiteral("solarized-light"));
    controller.previewTerminalTheme(QStringLiteral("nord"));
    controller.setSystemDarkMode(true);
    QCOMPARE(controller.terminalThemeId(), QStringLiteral("nord"));
    controller.endTerminalThemePreview();
    QCOMPARE(controller.terminalThemeId(), QStringLiteral("dracula"));
    QVERIFY(!controller.saveThemePolicy(QStringLiteral("system"), QStringLiteral("nord"), QStringLiteral("dracula"),
                                        QStringLiteral("solarized-light")));
    QCOMPARE(controller.terminalThemeId(), QStringLiteral("dracula"));
    QVERIFY(controller.saveThemePolicy(QStringLiteral("fixed"), QStringLiteral("nord"),
                                       QStringLiteral("solarized-light"), QStringLiteral("dracula")));
    controller.setSystemDarkMode(false);
    QCOMPARE(controller.terminalThemeId(), QStringLiteral("nord"));
    QCOMPARE(controller.themePolicy().value(QStringLiteral("light")).toString(), QStringLiteral("solarized-light"));
}

void AppControllerTests::usesUnnumberedLocalShellTitles()
{
    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    const auto state = std::make_shared<FakeLocalSessionState>();
    ztermy::AppController controller(directory.filePath(QStringLiteral("profiles.json")),
                                     directory.filePath(QStringLiteral("known_hosts.json")), [state] {
                                         return std::make_unique<FakeLocalTerminalSession>(state);
                                     });

    const QString first = controller.startLocalTerminalWithShell(QStringLiteral("commandPrompt"));
    const QString second = controller.startLocalTerminalWithShell(QStringLiteral("commandPrompt"));
    QVERIFY(!first.isEmpty());
    QVERIFY(!second.isEmpty());
    QCOMPARE(controller.terminalTabs().at(0).toMap().value(QStringLiteral("title")).toString(),
             QStringLiteral("Command Prompt"));
    QCOMPARE(controller.terminalTabs().at(1).toMap().value(QStringLiteral("title")).toString(),
             QStringLiteral("Command Prompt"));

    QVERIFY(controller.closeTerminalTab(first));
    QVERIFY(controller.closeTerminalTab(second));
    QVERIFY(controller.terminalTabs().isEmpty());
    QVERIFY(!controller.startLocalTerminalWithShell(QStringLiteral("commandPrompt")).isEmpty());
    QCOMPARE(controller.terminalTabs().constFirst().toMap().value(QStringLiteral("title")).toString(),
             QStringLiteral("Command Prompt"));
}

void AppControllerTests::managesTerminalSessionLifecyclePreferences()
{
    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    const QString profilesPath = directory.filePath(QStringLiteral("profiles.json"));
    const QString settingsPath = directory.filePath(QStringLiteral("settings.json"));
    QList<FakeLocalTerminalSession *> sessions;
    const auto state = std::make_shared<FakeLocalSessionState>();
    ztermy::AppController controller(profilesPath, directory.filePath(QStringLiteral("known_hosts.json")), settingsPath,
                                     [&sessions, state] {
                                         auto session = std::make_unique<FakeLocalTerminalSession>(state);
                                         sessions.push_back(session.get());
                                         return session;
                                     });

    QVERIFY(controller.saveSessionLifecycleSettings(false, true, true, false));
    QVERIFY(!controller.retainHistoryOnReconnect());
    QVERIFY(controller.saveSessionLifecycleSettings(false, true, true, false, true));
    QVERIFY(controller.retainHistoryOnReconnect());
    QVERIFY(ztermy::config::ApplicationSettingsStore(settingsPath).load()->retainHistoryOnReconnect);
    QVERIFY(controller.preserveTerminalSessions());
    QVERIFY(controller.reopenLocalSessions());
    QVERIFY(!controller.reconnectRemoteSessions());
    const QString tabId = controller.startLocalTerminal();
    QVERIFY(!tabId.isEmpty());
    QCOMPARE(state->starts, 1);
    QCOMPARE(sessions.size(), 1);

    sessions.constFirst()->finish();
    QTRY_VERIFY(controller.terminalTabs().constFirst().toMap().value(QStringLiteral("canReopen")).toBool());
    QVERIFY(controller.reopenLocalTerminalTab(tabId));
    QCOMPARE(state->starts, 2);

    QVERIFY(controller.saveSessionLifecycleSettings(true, false, false, true));
    QVERIFY(!controller.retainHistoryOnReconnect());
    QVERIFY(controller.closePaneOnSessionEnd());
    QVERIFY(!controller.preserveTerminalSessions());
    QVERIFY(!controller.reopenLocalSessions());
    QVERIFY(controller.reconnectRemoteSessions());
    sessions.constFirst()->finish();
    QTRY_VERIFY(controller.terminalTabs().isEmpty());
}

void AppControllerTests::restoresDetachedOwnershipOnlyWhenEnabled()
{
    for (const bool preserve : {false, true})
        for (const bool detached : {false, true})
        {
            QTemporaryDir directory;
            const auto settingsPath = directory.filePath(QStringLiteral("settings.json"));
            ztermy::config::ApplicationSettings settings;
            settings.preserveTerminalSessions = preserve;
            settings.restoreDetachedWindows = detached;
            settings.reopenLocalSessions = false;
            QVERIFY(ztermy::config::ApplicationSettingsStore(settingsPath).save(settings));
            ztermy::workbench::WorkspaceState workspace;
            auto tab = ztermy::workbench::makeSinglePaneTerminalWorkspace(
                "saved-tab", "saved-pane", {.id = "local-intent", .profileId = "commandPrompt", .title = "CMD"});
            tab.windowId = "saved-window";
            tab.manualTitle = "Pinned tab";
            workspace.terminalWorkspaces.push_back(tab);
            workspace.activeTerminalWorkspaceId = tab.id;
            workspace.terminalWindows.push_back({.id = tab.windowId, .selectedWorkspaceId = tab.id, .maximized = true});
            QVERIFY(ztermy::workbench::WorkspaceStateStore(directory.filePath(QStringLiteral("workspace_state.json")))
                        .save(workspace));
            const auto session = std::make_shared<FakeLocalSessionState>();
            ztermy::AppController controller(directory.filePath(QStringLiteral("profiles.json")),
                                             directory.filePath(QStringLiteral("known_hosts.json")), settingsPath,
                                             [session] {
                                                 return std::make_unique<FakeLocalTerminalSession>(session);
                                             });
            QCOMPARE(controller.windowInteractionSettings().value(QStringLiteral("restoreDetachedWindows")).toBool(),
                     detached);
            QCOMPARE(session->starts, 0);
            if (preserve)
            {
                QCOMPARE(controller.terminalTabs().size(), 1);
                const auto restored = controller.terminalWorkspace(QStringLiteral("saved-tab"));
                QCOMPARE(restored.value(QStringLiteral("windowId")).toString(),
                         detached ? QStringLiteral("saved-window") : QStringLiteral("main"));
                QCOMPARE(restored.value(QStringLiteral("title")).toString(), QStringLiteral("Pinned tab"));
                QCOMPARE(restored.value(QStringLiteral("activePaneId")).toString(), QStringLiteral("saved-pane"));
            }
            else
                QVERIFY(controller.terminalTabs().isEmpty());
            QVERIFY(controller.saveWindowInteractionSettings({{QStringLiteral("restoreDetachedWindows"), !detached}}));
            QCOMPARE(ztermy::config::ApplicationSettingsStore(settingsPath).load()->restoreDetachedWindows, !detached);
            QCOMPARE(session->starts, 0);
        }
}

void AppControllerTests::restoresLegacyDetachedTabsAsSeparateWindows()
{
    QTemporaryDir directory;
    const auto settingsPath = directory.filePath(QStringLiteral("settings.json"));
    ztermy::config::ApplicationSettings settings;
    settings.reopenLocalSessions = false;
    QVERIFY(ztermy::config::ApplicationSettingsStore(settingsPath).save(settings));
    ztermy::workbench::WorkspaceState saved;
    for (const auto *id : {"first", "second"})
    {
        const std::string workspaceId(id);
        auto layout = ztermy::workbench::makeSinglePaneTerminalWorkspace(
            workspaceId, workspaceId + "-pane",
            {.id = workspaceId + "-intent", .profileId = "commandPrompt", .title = "CMD"});
        layout.windowId = "old-window";
        layout.manualTitle = workspaceId + " title";
        saved.terminalWorkspaces.push_back(std::move(layout));
    }
    saved.activeTerminalWorkspaceId = "second";
    saved.terminalWindows.push_back({.id = "old-window",
                                     .selectedWorkspaceId = "second",
                                     .screenName = "saved-screen",
                                     .x = 100,
                                     .y = 120,
                                     .width = 900,
                                     .height = 600,
                                     .maximized = true});
    QVERIFY(
        ztermy::workbench::WorkspaceStateStore(directory.filePath(QStringLiteral("workspace_state.json"))).save(saved));
    const auto session = std::make_shared<FakeLocalSessionState>();
    ztermy::AppController controller(directory.filePath(QStringLiteral("profiles.json")),
                                     directory.filePath(QStringLiteral("known_hosts.json")), settingsPath, [session] {
                                         return std::make_unique<FakeLocalTerminalSession>(session);
                                     });
    QCOMPARE(controller.terminalTabs().size(), 2);
    const auto first = controller.terminalWorkspace(QStringLiteral("first"));
    const auto second = controller.terminalWorkspace(QStringLiteral("second"));
    const auto firstOwner = first.value(QStringLiteral("windowId")).toString();
    const auto secondOwner = second.value(QStringLiteral("windowId")).toString();
    QCOMPARE(secondOwner, QStringLiteral("old-window"));
    QVERIFY(!firstOwner.isEmpty() && secondOwner != firstOwner && firstOwner != QStringLiteral("main"));
    QCOMPARE(first.value(QStringLiteral("activePaneId")).toString(), QStringLiteral("first-pane"));
    QCOMPARE(second.value(QStringLiteral("activePaneId")).toString(), QStringLiteral("second-pane"));
    QCOMPARE(second.value(QStringLiteral("title")).toString(), QStringLiteral("second title"));
    for (const auto &owner : {firstOwner, secondOwner})
    {
        const auto placement = controller.terminalWindowState(owner);
        QCOMPARE(placement.value(QStringLiteral("width")).toInt(), 900);
        QCOMPARE(placement.value(QStringLiteral("height")).toInt(), 600);
        QVERIFY(placement.value(QStringLiteral("maximized")).toBool());
    }
    QCOMPARE(controller.activeTerminalTabId(), QStringLiteral("second"));
    QCOMPARE(session->starts, 0);
}

void AppControllerTests::coalescesWindowPlacementUntilLayoutSave()
{
    QTemporaryDir directory;
    const auto path = directory.filePath(QStringLiteral("workspace_state.json"));
    const auto session = std::make_shared<FakeLocalSessionState>();
    ztermy::AppController controller(directory.filePath(QStringLiteral("profiles.json")),
                                     directory.filePath(QStringLiteral("known_hosts.json")), [session] {
                                         return std::make_unique<FakeLocalTerminalSession>(session);
                                     });
    const auto tab = controller.startLocalTerminal();
    QVERIFY(!tab.isEmpty());
    QFile file(path);
    QVERIFY(file.open(QIODevice::ReadOnly));
    const auto initial = file.readAll();
    file.close();
    QVariantMap state{{QStringLiteral("id"), QStringLiteral("main")},
                      {QStringLiteral("selectedWorkspaceId"), tab},
                      {QStringLiteral("x"), -1600},
                      {QStringLiteral("y"), 80},
                      {QStringLiteral("width"), 900},
                      {QStringLiteral("height"), 600},
                      {QStringLiteral("maximized"), false}};
    for (int step = 0; step < 100; ++step)
    {
        state[QStringLiteral("x")] = -1600 + step;
        QVERIFY(controller.rememberTerminalWindow(state));
    }
    QVERIFY(file.open(QIODevice::ReadOnly));
    QCOMPARE(file.readAll(), initial);
    file.close();
    const auto last = controller.terminalWindowState(QStringLiteral("main"));
    QCOMPARE(last.value(QStringLiteral("x")).toInt(), -1501);
    auto invalid = state;
    invalid[QStringLiteral("id")] = QStringLiteral("missing-window");
    QVERIFY(!controller.rememberTerminalWindow(invalid));
    invalid = state;
    invalid[QStringLiteral("width")] = 0;
    QVERIFY(!controller.rememberTerminalWindow(invalid));
    QCOMPARE(controller.terminalWindowState(QStringLiteral("main")), last);
    connect(&controller, &ztermy::AppController::terminalWindowStateRequested, &controller, [&] {
        state[QStringLiteral("maximized")] = true;
        QVERIFY(controller.rememberTerminalWindow(state));
    });
    controller.shutdown();
    const auto saved = ztermy::workbench::WorkspaceStateStore(path).load();
    QVERIFY(saved);
    QCOMPARE(saved->terminalWindows.size(), std::size_t{1});
    QCOMPARE(saved->terminalWindows.front().x, -1501);
    QVERIFY(saved->terminalWindows.front().maximized);
    QCOMPARE(session->starts, 1);
}

void AppControllerTests::managesMultipleLocalTerminalTabs()
{
    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    const auto sessionState = std::make_shared<FakeLocalSessionState>();
    ztermy::AppController controller(directory.filePath(QStringLiteral("profiles.json")),
                                     directory.filePath(QStringLiteral("known_hosts.json")), [sessionState] {
                                         return std::make_unique<FakeLocalTerminalSession>(sessionState);
                                     });
    QSignalSpy tabsChanged(&controller, &ztermy::AppController::terminalTabsChanged);
    QSignalSpy activeChanged(&controller, &ztermy::AppController::activeTerminalTabChanged);
    QCOMPARE(controller.activeRemoteTelemetry().value(QStringLiteral("state")).toString(), QStringLiteral("paused"));
    QVERIFY(!controller.activeRemoteTelemetry().value(QStringLiteral("available")).toBool());

    const QString first = controller.startLocalTerminal();
    QVERIFY(!first.isEmpty());
    QCOMPARE(controller.terminalTabs().size(), 1);
    QCOMPARE(controller.activeTerminalTabId(), first);
    const QVariantMap initialLocalTab = controller.terminalTabs().constFirst().toMap();
    QCOMPARE(initialLocalTab.value(QStringLiteral("connectionPhase")).toString(), QStringLiteral("disconnected"));
    QCOMPARE(initialLocalTab.value(QStringLiteral("connectionStage")).toString(), QStringLiteral("idle"));
    QCOMPARE(initialLocalTab.value(QStringLiteral("connectionStageIndex")).toInt(), -1);
    QCOMPARE(initialLocalTab.value(QStringLiteral("connectionStageCount")).toInt(), 3);
    QVERIFY(!initialLocalTab.value(QStringLiteral("connectionInteractionRequired")).toBool());
    QVERIFY(controller.activeAiConversation() != nullptr);
    auto *aiConversation = qobject_cast<ztermy::ai::AiConversationModel *>(controller.activeAiConversation());
    QVERIFY(aiConversation != nullptr);
    QVERIFY(aiConversation->appendUserMessage(QStringLiteral("Show disk usage")));
    const auto assistantId = aiConversation->beginAssistantMessage();
    QVERIFY(assistantId != 0);
    QVERIFY(aiConversation->appendAssistantDelta(assistantId, QStringLiteral("Use `df -h`.")));
    QVERIFY(aiConversation->completeAssistantMessage(assistantId));
    const QString conversationExport = directory.filePath(QStringLiteral("conversation.md"));
    QVERIFY(controller.exportAiConversation(QUrl::fromLocalFile(conversationExport).toString()));
    QFile conversationFile(conversationExport);
    QVERIFY(conversationFile.open(QIODevice::ReadOnly));
    const QByteArray conversationMarkdown = conversationFile.readAll();
    QVERIFY(conversationMarkdown.contains("## User"));
    QVERIFY(conversationMarkdown.contains("Show disk usage"));
    QVERIFY(conversationMarkdown.contains("## Assistant"));
    QVERIFY(conversationMarkdown.contains("Use `df -h`."));
    QCOMPARE(controller.activeAiState(), QStringLiteral("idle"));
    QCOMPARE(controller.activeAiCompaction(), QVariantMap{});
    QVERIFY(controller.activeAiContextItems().isEmpty());
    QVERIFY(controller.activeAiToolApproval().isEmpty());
    QVERIFY(!controller.approveAiTool());
    QVERIFY(!controller.denyAiTool());
    QVERIFY(controller.toggleTerminalWorkbench(QStringLiteral("ai")));
    QCOMPARE(controller.terminalTabs().constFirst().toMap().value(QStringLiteral("workbenchPage")).toString(),
             QStringLiteral("ai"));
    sessionState->selectedText = QStringLiteral("selected terminal evidence");
    QVERIFY(controller.attachAiSelection());
    QVERIFY(std::ranges::any_of(controller.activeAiContextItems(), [](const QVariant &item) {
        return item.toMap().value(QStringLiteral("kind")).toString() == QStringLiteral("attachment");
    }));
    QVERIFY(controller.activeAiContextPreview().contains(QStringLiteral("selected terminal evidence")));

    const QString attachmentPath = directory.filePath(QStringLiteral("agent-context.md"));
    QFile attachmentFile(attachmentPath);
    QVERIFY(attachmentFile.open(QIODevice::WriteOnly));
    QCOMPARE(attachmentFile.write("# Deployment note\nUse the staging cluster.\n"), qint64{43});
    attachmentFile.close();
    QVERIFY(controller.attachAiTextFiles(QStringList{QUrl::fromLocalFile(attachmentPath).toString()}));
    QTRY_VERIFY_WITH_TIMEOUT(controller.activeAiContextPreview().contains(QStringLiteral("Deployment note")), 2'000);
    QVERIFY(std::ranges::any_of(controller.activeAiContextItems(), [](const QVariant &item) {
        const QVariantMap value = item.toMap();
        return value.value(QStringLiteral("kind")).toString() == QStringLiteral("attachment")
               && value.value(QStringLiteral("title")).toString() == QStringLiteral("agent-context.md")
               && value.value(QStringLiteral("preview")).toString().contains(QStringLiteral("Deployment note"));
    }));

    const QString imagePath = directory.filePath(QStringLiteral("terminal-screenshot.png"));
    QImage image(64, 48, QImage::Format_ARGB32_Premultiplied);
    image.fill(QColor(QStringLiteral("#2457d6")));
    QVERIFY(image.save(imagePath, "PNG"));
    QVERIFY(controller.attachAiImageFiles(QStringList{QUrl::fromLocalFile(imagePath).toString()}));
    QTRY_VERIFY_WITH_TIMEOUT(
        std::ranges::any_of(controller.activeAiContextItems(),
                            [](const QVariant &item) {
                                const QVariantMap value = item.toMap();
                                return value.value(QStringLiteral("kind")).toString() == QStringLiteral("image")
                                       && value.value(QStringLiteral("title")).toString()
                                              == QStringLiteral("terminal-screenshot.png")
                                       && value.value(QStringLiteral("previewUrl"))
                                              .toString()
                                              .startsWith(QStringLiteral("data:image/png;base64,"));
                            }),
        2'000);

    sessionState->selectedText.clear();
    QVERIFY(controller.attachAiSelection());
    QVERIFY(!controller.activeAiError().isEmpty());
    QVERIFY(!controller.sendAiMessage(QStringLiteral("Explain the terminal")));
    QVERIFY(!controller.activeAiError().isEmpty());
    QVERIFY(controller.toggleTerminalWorkbench(QStringLiteral("ai")));
    QVERIFY(controller.toggleTerminalWorkbench(QStringLiteral("history")));
    QVERIFY(controller.toggleTerminalWorkbench(QStringLiteral("history")));
    controller.setTerminalTelemetryVisible(true);
    controller.refreshRemoteTelemetry();
    QCOMPARE(controller.activeRemoteTelemetry().value(QStringLiteral("state")).toString(), QStringLiteral("paused"));
    QVERIFY(!controller.activeRemoteTelemetry().value(QStringLiteral("available")).toBool());
    QVERIFY(!controller.terminalTabs().constFirst().toMap().value(QStringLiteral("connected")).toBool());
    QVERIFY(controller.transferTasks().isEmpty());
    QCOMPARE(controller.activeTransferCount(), 0);
    QVERIFY(!controller.toggleTerminalWorkbench(QStringLiteral("sftp")));
    QVERIFY(!controller.enqueueSftpUpload(
        QUrl::fromLocalFile(directory.filePath(QStringLiteral("upload.txt"))).toString()));
    QVERIFY(!controller.enqueueSftpDownload(
        QStringLiteral("/remote.txt"), QUrl::fromLocalFile(directory.filePath(QStringLiteral("remote.txt"))).toString(),
        1));
    QVERIFY(!controller.terminalTabs().constFirst().toMap().value(QStringLiteral("workbenchOpen")).toBool());
    QCOMPARE(controller.terminalTabs().constFirst().toMap().value(QStringLiteral("workbenchPage")).toString(),
             QStringLiteral("history"));
    QCOMPARE(controller.terminalTabs().constFirst().toMap().value(QStringLiteral("workbenchSide")).toString(),
             QStringLiteral("left"));
    QCOMPARE(controller.terminalTabs().constFirst().toMap().value(QStringLiteral("workbenchWidth")).toDouble(), 520.0);
    QVERIFY(!controller.terminalTabs().constFirst().toMap().value(QStringLiteral("composerOpen")).toBool());
    QCOMPARE(controller.terminalTabs().constFirst().toMap().value(QStringLiteral("composerHeight")).toDouble(), 132.0);
    QVERIFY(controller.toggleTerminalWorkbench(QStringLiteral("history")));
    controller.setTerminalWorkbenchWidth(700.0);
    controller.moveTerminalWorkbench();
    controller.toggleTerminalComposer();
    controller.setTerminalComposerHeight(240.0);
    QVERIFY(controller.terminalTabs().constFirst().toMap().value(QStringLiteral("workbenchOpen")).toBool());
    QCOMPARE(controller.terminalTabs().constFirst().toMap().value(QStringLiteral("workbenchSide")).toString(),
             QStringLiteral("right"));
    QCOMPARE(controller.terminalTabs().constFirst().toMap().value(QStringLiteral("workbenchWidth")).toDouble(), 700.0);
    QVERIFY(controller.terminalTabs().constFirst().toMap().value(QStringLiteral("composerOpen")).toBool());
    QCOMPARE(controller.terminalTabs().constFirst().toMap().value(QStringLiteral("composerHeight")).toDouble(), 240.0);
    const QVariantList historyBeforeInsert = controller.terminalHistory();
    QVERIFY(controller.insertTerminalCommand(QStringLiteral("Get-Date")));
    QCOMPARE(controller.terminalHistory(), historyBeforeInsert);
    QCOMPARE(sessionState->pastes.constLast(), QByteArray("Get-Date"));
    QVERIFY(controller.runTerminalCommand(QStringLiteral("Get-Date")));
    QCOMPARE(sessionState->inputs.constLast(), QByteArray("Get-Date\r"));
    const QVariantList firstTabHistory = controller.terminalHistory();
    QVERIFY(!firstTabHistory.isEmpty());
    QCOMPARE(firstTabHistory.constFirst().toMap().value(QStringLiteral("command")).toString(),
             QStringLiteral("Get-Date"));
    QVERIFY(controller.attachAiRecentCommands(1));
    QVERIFY(controller.activeAiContextPreview().contains(QStringLiteral("Get-Date")));
    QVERIFY(controller.activeAiContextPreview().contains(QStringLiteral("Approximate terminal context")));
    QVERIFY(controller.activeAiContextPreview().contains(QStringLiteral("fake scrollback line")));
    QVERIFY(controller.runTerminalCommand(QStringLiteral("Write-Output one\r\nWrite-Output two")));
    QCOMPARE(sessionState->inputs.constLast(), QByteArray("Write-Output one\rWrite-Output two\r"));
    QVERIFY(!controller.runTerminalCommand(QStringLiteral("  \n  ")));
    QVERIFY(!controller.runTerminalCommand(QString::fromLatin1("echo\x1b[2J")));
    QVERIFY(!controller.insertTerminalCommand(QString(65537, QLatin1Char('x'))));
    QCOMPARE(controller.terminalTabs().constFirst().toMap().value(QStringLiteral("kind")).toString(),
             QStringLiteral("local"));
    QVERIFY(controller.terminalTabs().constFirst().toMap().value(QStringLiteral("running")).toBool());
    QVERIFY(!controller.terminalTabs().constFirst().toMap().value(QStringLiteral("connecting")).toBool());
    QVERIFY(!controller.terminalTabs().constFirst().toMap().value(QStringLiteral("failed")).toBool());
    QVERIFY(!controller.terminalTabs().constFirst().toMap().value(QStringLiteral("remoteClosed")).toBool());
    QCOMPARE(controller.terminalTabs().constFirst().toMap().value(QStringLiteral("status")).toString(),
             QStringLiteral("Fake local terminal connected"));
    controller.retranslateUiState();
    QCOMPARE(controller.terminalTabs().constFirst().toMap().value(QStringLiteral("status")).toString(),
             QStringLiteral("Local PowerShell connected"));

    const QString second = controller.startLocalTerminal();
    QVERIFY(!second.isEmpty());
    QVERIFY(second != first);
    QCOMPARE(controller.terminalTabs().size(), 2);
    QCOMPARE(controller.activeTerminalTabId(), second);
    QVERIFY(!controller.terminalTabs().at(1).toMap().value(QStringLiteral("workbenchOpen")).toBool());
    QVERIFY(controller.toggleTerminalWorkbench(QStringLiteral("scripts")));
    QCOMPARE(controller.terminalTabs().at(1).toMap().value(QStringLiteral("workbenchPage")).toString(),
             QStringLiteral("scripts"));
    QVERIFY(!controller.toggleTerminalWorkbench(QStringLiteral("notes")));
    QCOMPARE(controller.terminalTabs().at(1).toMap().value(QStringLiteral("workbenchPage")).toString(),
             QStringLiteral("scripts"));
    QVERIFY(controller.runTerminalCommand(QStringLiteral("Write-Output second-tab")));
    const QVariantList globalHistory = controller.terminalHistory();
    QCOMPARE(globalHistory.size(), 1);
    const QVariantMap newestGlobalEntry = globalHistory.constFirst().toMap();
    QCOMPARE(newestGlobalEntry.value(QStringLiteral("command")).toString(), QStringLiteral("Write-Output second-tab"));
    QVERIFY(!newestGlobalEntry.value(QStringLiteral("sourceLabel")).toString().isEmpty());

    QVERIFY(controller.activateTerminalTab(first));
    QCOMPARE(controller.activeTerminalTabId(), first);
    QVERIFY(controller.terminalTabs().constFirst().toMap().value(QStringLiteral("workbenchOpen")).toBool());
    QCOMPARE(controller.terminalTabs().constFirst().toMap().value(QStringLiteral("workbenchSide")).toString(),
             QStringLiteral("right"));
    QCOMPARE(controller.terminalTabs().constFirst().toMap().value(QStringLiteral("workbenchWidth")).toDouble(), 700.0);
    QVERIFY(controller.terminalTabs().constFirst().toMap().value(QStringLiteral("composerOpen")).toBool());
    QCOMPARE(controller.terminalTabs().constFirst().toMap().value(QStringLiteral("composerHeight")).toDouble(), 240.0);
    controller.closeTerminalWorkbench();
    QVERIFY(!controller.terminalTabs().constFirst().toMap().value(QStringLiteral("workbenchOpen")).toBool());
    QVERIFY(!controller.activateTerminalTab(QStringLiteral("missing")));

    QVERIFY(controller.closeTerminalTab(first));
    QCOMPARE(controller.terminalTabs().size(), 1);
    QCOMPARE(controller.activeTerminalTabId(), second);
    QVERIFY(controller.closeTerminalTab(second));
    QVERIFY(controller.terminalTabs().isEmpty());
    QVERIFY(controller.activeTerminalTabId().isEmpty());
    QVERIFY(!controller.closeTerminalTab(second));
    QCOMPARE(sessionState->starts, 2);
    QCOMPARE(sessionState->stops, 2);
    QVERIFY(tabsChanged.count() >= 4);
    QVERIFY(activeChanged.count() >= 4);
}

void AppControllerTests::tracksTemporaryTerminalWorkspacePins()
{
    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    const auto sessionState = std::make_shared<FakeLocalSessionState>();
    ztermy::AppController controller(directory.filePath(QStringLiteral("profiles.json")),
                                     directory.filePath(QStringLiteral("known_hosts.json")), [sessionState] {
                                         return std::make_unique<FakeLocalTerminalSession>(sessionState);
                                     });
    QSignalSpy pinnedChanged(&controller, &ztermy::AppController::activeTerminalTabPinnedChanged);

    QVERIFY(!controller.activeTerminalTabPinned());
    QVERIFY(!controller.toggleActiveTerminalTabPinned());

    const QString first = controller.startLocalTerminal();
    QVERIFY(!first.isEmpty());
    QVERIFY(!controller.activeTerminalTabPinned());
    QVERIFY(!controller.terminalTabs().constFirst().toMap().value(QStringLiteral("pinned")).toBool());
    QVERIFY(controller.toggleActiveTerminalTabPinned());
    QVERIFY(controller.activeTerminalTabPinned());
    QVERIFY(controller.terminalTabs().constFirst().toMap().value(QStringLiteral("pinned")).toBool());

    const QString second = controller.startLocalTerminal();
    QVERIFY(!second.isEmpty());
    QVERIFY(!controller.activeTerminalTabPinned());
    QCOMPARE(controller.terminalTabs().at(0).toMap().value(QStringLiteral("id")).toString(), first);
    QVERIFY(controller.terminalTabs().at(0).toMap().value(QStringLiteral("pinned")).toBool());
    QVERIFY(!controller.terminalTabs().at(1).toMap().value(QStringLiteral("pinned")).toBool());

    QVERIFY(controller.moveTerminalTab(first, 1));
    QCOMPARE(controller.terminalTabs().at(1).toMap().value(QStringLiteral("id")).toString(), first);
    QVERIFY(controller.terminalTabs().at(1).toMap().value(QStringLiteral("pinned")).toBool());
    QVERIFY(controller.activateTerminalTab(first));
    QVERIFY(controller.activeTerminalTabPinned());
    QVERIFY(controller.activateTerminalTab(second));
    QVERIFY(!controller.activeTerminalTabPinned());

    QVERIFY(controller.closeTerminalTab(first));
    QVERIFY(!controller.activeTerminalTabPinned());
    QVERIFY(controller.reopenLastClosedTerminalTab());
    QVERIFY(!controller.activeTerminalTabPinned());
    QVERIFY(!controller.terminalTabs().constLast().toMap().value(QStringLiteral("pinned")).toBool());
    QVERIFY(pinnedChanged.count() >= 5);
}

void AppControllerTests::routesTerminalSelectionActionsToOwningTab()
{
    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    const auto firstState = std::make_shared<FakeLocalSessionState>();
    const auto secondState = std::make_shared<FakeLocalSessionState>();
    int createdSessions = 0;
    ztermy::AppController controller(
        directory.filePath(QStringLiteral("profiles.json")), directory.filePath(QStringLiteral("known_hosts.json")),
        [&createdSessions, firstState, secondState] {
            return std::make_unique<FakeLocalTerminalSession>(createdSessions++ == 0 ? firstState : secondState);
        });

    const QString first = controller.startLocalTerminal();
    QVERIFY(!first.isEmpty());
    firstState->selectedText = QStringLiteral("AI terminal evidence");
    QVERIFY(controller.attachAiSelection());
    QCOMPARE(firstState->selectedTextRequests, 1);
    QVERIFY(controller.activeAiContextPreview().contains(QStringLiteral("AI terminal evidence")));

    firstState->selectedText = QStringLiteral("  Search Needle  ");
    firstState->deferSelectedText = true;
    QVERIFY(controller.searchTerminalSelection());
    QVERIFY(!controller.searchTerminalSelection());
    QCOMPARE(firstState->selectedTextRequests, 2);

    const QString second = controller.startLocalTerminal();
    QVERIFY(!second.isEmpty());
    QCoreApplication::processEvents();
    QCOMPARE(firstState->searchRequests, 1);
    QCOMPARE(firstState->searchQuery, QStringLiteral("Search Needle"));
    QVERIFY(!firstState->searchBackwards);
    QVERIFY(!firstState->searchCaseSensitive);
    QCOMPARE(secondState->searchRequests, 0);
    QVERIFY(controller.terminalSearchQuery().isEmpty());
    QVERIFY(!controller.highlightTerminalSelection());

    QVERIFY(controller.activateTerminalTab(first));
    QCOMPARE(controller.terminalSearchQuery(), QStringLiteral("Search Needle"));
    QCOMPARE(controller.terminalSearchCurrent(), 1);
    QCOMPARE(controller.terminalSearchTotal(), 3);
    QVERIFY(!controller.terminalSearchCaseSensitive());
    const QVariantMap activeSearchTab =
        controller.activeTerminalWorkspace().value(QStringLiteral("root")).toMap().value(QStringLiteral("tab")).toMap();
    QCOMPARE(activeSearchTab.value(QStringLiteral("searchQuery")).toString(), QStringLiteral("Search Needle"));
    QVERIFY(!activeSearchTab.value(QStringLiteral("searchCaseSensitive")).toBool());
    QVERIFY(controller.activeAiContextPreview().contains(QStringLiteral("AI terminal evidence")));
    QVERIFY(!controller.activeAiContextPreview().contains(QStringLiteral("Search Needle")));
}

void AppControllerTests::createsKeywordHighlightFromSshSelection()
{
    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    const QString profilesPath = directory.filePath(QStringLiteral("profiles.json"));
    const QString knownHostsPath = directory.filePath(QStringLiteral("known_hosts.json"));
    const QString settingsPath = directory.filePath(QStringLiteral("settings.json"));
    const QString credentialsPath = directory.filePath(QStringLiteral("credentials.json"));

    const std::array profiles{ztermy::ssh::SshProfile{
        .id = "selection-highlight-ssh",
        .name = "Selection highlight SSH",
        .host = "192.0.2.45",
        .username = "operator",
        .authentication = ztermy::ssh::SshAuthenticationMethod::PrivateKey,
        .privateKeyPath = "unused-test-key",
        .keywordHighlightEnabled = false,
    }};
    QVERIFY(ztermy::ssh::SshProfileStore(profilesPath).save(profiles));

    ztermy::workbench::WorkspaceState persisted;
    persisted.terminalWorkspaces.push_back(ztermy::workbench::makeSinglePaneTerminalWorkspace(
        "selection-highlight-workspace", "selection-highlight-pane",
        ztermy::workbench::TerminalRestoreIntent{
            .id = "selection-highlight-intent",
            .profileId = "selection-highlight-ssh",
            .title = "Selection highlight SSH",
            .kind = ztermy::workbench::TerminalRestoreKind::SshProfile,
        }));
    persisted.activeTerminalWorkspaceId = "selection-highlight-workspace";
    QVERIFY(ztermy::workbench::WorkspaceStateStore(directory.filePath(QStringLiteral("workspace_state.json")))
                .save(persisted));

    const auto localState = std::make_shared<FakeLocalSessionState>();
    ztermy::AppController controller(profilesPath, knownHostsPath, settingsPath, credentialsPath,
                                     ztermy::config::StorageMode::installed, [localState] {
                                         return std::make_unique<FakeLocalTerminalSession>(localState);
                                     });
    const QString sessionId =
        controller.terminalTabs().constFirst().toMap().value(QStringLiteral("sessionId")).toString();
    QVERIFY(!sessionId.isEmpty());

    const auto deliverSelection = [&controller, &sessionId](const QString &selection) {
        return QMetaObject::invokeMethod(&controller, "handleTerminalSelectedTextReady", Qt::DirectConnection,
                                         Q_ARG(QString, sessionId), Q_ARG(QString, selection));
    };
    QSignalSpy highlightAdded(&controller, &ztermy::AppController::terminalKeywordHighlightAdded);
    QVERIFY(controller.highlightTerminalSelection());
    QVERIFY(deliverSelection(QStringLiteral("  docker  ")));
    QVariantMap tab = controller.terminalTabs().constFirst().toMap();
    QVERIFY(tab.value(QStringLiteral("keywordHighlightEnabled")).toBool());
    QVariantList rules = tab.value(QStringLiteral("keywordHighlightRules")).toList();
    QCOMPARE(rules.size(), 1);
    QCOMPARE(rules.constFirst().toMap().value(QStringLiteral("pattern")).toString(), QStringLiteral("docker"));
    QCOMPARE(rules.constFirst().toMap().value(QStringLiteral("foreground")).toString(), QStringLiteral("#FFFFFF"));
    QCOMPARE(rules.constFirst().toMap().value(QStringLiteral("background")).toString(), QStringLiteral("#D13438"));
    QVERIFY(rules.constFirst().toMap().value(QStringLiteral("enabled")).toBool());
    QVERIFY(!rules.constFirst().toMap().value(QStringLiteral("caseSensitive")).toBool());
    QCOMPARE(highlightAdded.count(), 1);
    const QString firstRuleId = highlightAdded.constFirst().at(1).toString();
    QCOMPARE(highlightAdded.constFirst().at(2).toString(), QStringLiteral("docker"));
    QVERIFY(controller.undoTerminalKeywordHighlight(sessionId, firstRuleId));
    QVERIFY(controller.terminalTabs()
                .constFirst()
                .toMap()
                .value(QStringLiteral("keywordHighlightRules"))
                .toList()
                .isEmpty());

    QVERIFY(controller.highlightTerminalSelection());
    QVERIFY(deliverSelection(QStringLiteral("docker")));
    QCOMPARE(highlightAdded.count(), 2);

    QVERIFY(controller.highlightTerminalSelection());
    QVERIFY(deliverSelection(QStringLiteral("DOCKER")));
    QCOMPARE(
        controller.terminalTabs().constFirst().toMap().value(QStringLiteral("keywordHighlightRules")).toList().size(),
        1);

    const QString maximumPattern(ztermy::ui::maximumKeywordPatternLength, QLatin1Char('x'));
    QVERIFY(controller.highlightTerminalSelection());
    QVERIFY(deliverSelection(maximumPattern));
    QCOMPARE(
        controller.terminalTabs().constFirst().toMap().value(QStringLiteral("keywordHighlightRules")).toList().size(),
        2);

    QVERIFY(controller.unhighlightTerminalSelection());
    QVERIFY(deliverSelection(maximumPattern));
    QCOMPARE(
        controller.terminalTabs().constFirst().toMap().value(QStringLiteral("keywordHighlightRules")).toList().size(),
        1);
    QVERIFY(controller.highlightTerminalSelection());
    QVERIFY(deliverSelection(maximumPattern));

    QVERIFY(controller.highlightTerminalSelection());
    QVERIFY(deliverSelection(maximumPattern + QLatin1Char('x')));
    QVERIFY(controller.highlightTerminalSelection());
    QVERIFY(deliverSelection(QStringLiteral("first\nsecond")));
    QCOMPARE(
        controller.terminalTabs().constFirst().toMap().value(QStringLiteral("keywordHighlightRules")).toList().size(),
        2);

    const auto reloadedProfiles = ztermy::ssh::SshProfileStore(profilesPath).load();
    QVERIFY(reloadedProfiles.has_value());
    QCOMPARE(reloadedProfiles->size(), std::size_t{1});
    QCOMPARE(reloadedProfiles->front().keywordHighlightRules.size(), std::size_t{2});
    QVERIFY(reloadedProfiles->front().keywordHighlightEnabled);
}

void AppControllerTests::publishesProgressAndDeduplicatesTerminalNotifications_data()
{
    QTest::addColumn<bool>("detached");
    QTest::newRow("main") << false;
    QTest::newRow("detached") << true;
}

void AppControllerTests::publishesProgressAndDeduplicatesTerminalNotifications()
{
    QFETCH(bool, detached);
    QTemporaryDir directory;
    FakeLocalTerminalSession *backend = nullptr;
    ztermy::AppController controller(directory.filePath(QStringLiteral("profiles.json")),
                                     directory.filePath(QStringLiteral("known_hosts.json")), [&] {
                                         auto session = std::make_unique<FakeLocalTerminalSession>(
                                             std::make_shared<FakeLocalSessionState>());
                                         backend = session.get();
                                         return session;
                                     });
    const auto workspaceId = controller.startLocalTerminal();
    QVERIFY(!workspaceId.isEmpty());
    if (detached)
        QVERIFY(controller.detachTerminalWorkspace(workspaceId));
    const auto owner = controller.terminalWorkspace(workspaceId).value(QStringLiteral("windowId")).toString();
    QVERIFY(!owner.isEmpty());
    QCOMPARE(owner == QStringLiteral("main"), !detached);
    if (detached)
    {
        auto *sourceBackend = backend;
        const auto otherWorkspace = controller.startLocalTerminal();
        QVERIFY(!otherWorkspace.isEmpty());
        QVERIFY(controller.activateTerminalTab(otherWorkspace));
        QCOMPARE(controller.terminalWorkspace(otherWorkspace).value(QStringLiteral("windowId")).toString(),
                 QStringLiteral("main"));
        backend = sourceBackend;
    }
    QSignalSpy notifications(&controller, &ztermy::AppController::terminalNotificationRequested);
    auto snapshot = std::make_shared<ztermy::terminal::TerminalSnapshot>();
    snapshot->progress = {.state = ztermy::terminal::TerminalProgressState::active, .percentage = 42};
    auto notification = std::make_shared<ztermy::terminal::TerminalNotification>();
    notification->sequence = 1;
    notification->title = "Build";
    notification->body = "Finished";
    snapshot->notification = notification;
    emit backend->snapshotReady(snapshot);
    QCOMPARE(notifications.count(), 1);
    QCOMPARE(notifications.first().first().toMap().value(QStringLiteral("windowId")).toString(), owner);
    QCOMPARE(notifications.first().first().toMap().value(QStringLiteral("message")).toString(),
             QStringLiteral("Build: Finished"));
    QCOMPARE(controller.terminalTabs().first().toMap().value(QStringLiteral("progressPercentage")).toInt(), 42);
    for (int i = 0; i < 10; ++i)
        emit backend->snapshotReady(std::make_shared<ztermy::terminal::TerminalSnapshot>(*snapshot));
    QCOMPARE(notifications.count(), 1);
    snapshot = std::make_shared<ztermy::terminal::TerminalSnapshot>(*snapshot);
    snapshot->progress = {.state = ztermy::terminal::TerminalProgressState::paused, .percentage = 60};
    emit backend->snapshotReady(snapshot);
    QCOMPARE(controller.terminalTabs().first().toMap().value(QStringLiteral("progressState")).toInt(), 4);
    QCOMPARE(notifications.count(), 1);
    backend->stop();
    QCOMPARE(controller.terminalTabs().first().toMap().value(QStringLiteral("progressState")).toInt(), 0);
}

void AppControllerTests::keepsManualTitlesSeparateFromProgramTitles()
{
    QTemporaryDir directory;
    FakeLocalTerminalSession *backend = nullptr;
    const auto factory = [&backend] {
        auto session = std::make_unique<FakeLocalTerminalSession>(std::make_shared<FakeLocalSessionState>());
        backend = session.get();
        return session;
    };
    auto controller =
        std::make_unique<ztermy::AppController>(directory.filePath(QStringLiteral("profiles.json")),
                                                directory.filePath(QStringLiteral("known_hosts.json")), factory);
    const QString id = controller->startLocalTerminal();
    QVERIFY(!id.isEmpty());
    const auto title = [&] {
        return controller->terminalTabs().first().toMap().value(QStringLiteral("title")).toString();
    };
    const QString defaultTitle = title();
    auto snapshot = std::make_shared<ztermy::terminal::TerminalSnapshot>();
    snapshot->windowTitle = "build / remote";
    emit backend->snapshotReady(snapshot);
    QCOMPARE(title(), QStringLiteral("build / remote"));
    QVERIFY(controller->saveWindowInteractionSettings({{QStringLiteral("allowTerminalTitleChanges"), false}}));
    QCOMPARE(title(), defaultTitle);
    QVERIFY(controller->setTerminalTabTitle(id, QStringLiteral("Pinned")));
    QVERIFY(controller->saveWindowInteractionSettings({{QStringLiteral("allowTerminalTitleChanges"), true}}));
    QCOMPARE(title(), QStringLiteral("Pinned"));
    snapshot = std::make_shared<ztermy::terminal::TerminalSnapshot>();
    snapshot->windowTitle = "new program";
    emit backend->snapshotReady(snapshot);
    QCOMPARE(title(), QStringLiteral("Pinned"));
    QVERIFY(controller->setTerminalTabTitle(id, QStringLiteral("  ")));
    QCOMPARE(title(), QStringLiteral("new program"));
    QVERIFY(controller->setTerminalTabTitle(id, QStringLiteral("Restored name")));
    controller.reset();
    controller =
        std::make_unique<ztermy::AppController>(directory.filePath(QStringLiteral("profiles.json")),
                                                directory.filePath(QStringLiteral("known_hosts.json")), factory);
    QCOMPARE(title(), QStringLiteral("Restored name"));
    emit backend->snapshotReady(snapshot);
    QCOMPARE(title(), QStringLiteral("Restored name"));
    QVERIFY(controller->setTerminalTabTitle(id, QString{}));
    QCOMPARE(title(), QStringLiteral("new program"));
    snapshot = std::make_shared<ztermy::terminal::TerminalSnapshot>();
    emit backend->snapshotReady(snapshot);
    QCOMPARE(title(), defaultTitle);
    const QString firstPane = controller->activeTerminalWorkspace().value(QStringLiteral("activePaneId")).toString();
    QVERIFY(controller->splitActiveTerminal(QStringLiteral("horizontal"), true));
    snapshot = std::make_shared<ztermy::terminal::TerminalSnapshot>();
    snapshot->windowTitle = "second pane";
    emit backend->snapshotReady(snapshot);
    QCOMPARE(title(), QStringLiteral("second pane"));
    QVERIFY(controller->activateTerminalPane(firstPane));
    QCOMPARE(title(), defaultTitle);
    const auto saved =
        ztermy::workbench::WorkspaceStateStore(directory.filePath(QStringLiteral("workspace_state.json"))).load();
    QVERIFY(saved);
    QCOMPARE(saved->terminalWorkspaces.size(), std::size_t{1});
    QCOMPARE(saved->terminalWorkspaces.front().restoreIntents.size(), std::size_t{2});
    for (const auto &workspace : saved->terminalWorkspaces)
    {
        QVERIFY(workspace.manualTitle.empty());
        for (const auto &intent : workspace.restoreIntents)
        {
            QVERIFY(intent.manualTitle.empty());
            QVERIFY(intent.title != "second pane" && intent.title != "new program");
        }
    }
}

void AppControllerTests::managesFreshTerminalTabWorkflows()
{
    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    const auto sessionState = std::make_shared<FakeLocalSessionState>();
    ztermy::AppController controller(directory.filePath(QStringLiteral("profiles.json")),
                                     directory.filePath(QStringLiteral("known_hosts.json")), [sessionState] {
                                         return std::make_unique<FakeLocalTerminalSession>(sessionState);
                                     });

    const QString first = controller.startLocalTerminal();
    const QString second = controller.startLocalTerminal();
    QVERIFY(!first.isEmpty());
    QVERIFY(!second.isEmpty());
    QCOMPARE(controller.terminalTabs().size(), 2);
    QVERIFY(controller.setTerminalTabTitle(second, QStringLiteral("Build shell")));
    QCOMPARE(controller.terminalTabs().at(1).toMap().value(QStringLiteral("title")).toString(),
             QStringLiteral("Build shell"));

    QVERIFY(controller.moveTerminalTab(second, 0));
    QCOMPARE(controller.terminalTabs().constFirst().toMap().value(QStringLiteral("id")).toString(), second);
    QCOMPARE(controller.terminalTabs().constFirst().toMap().value(QStringLiteral("canMoveLeft")).toBool(), false);
    QVERIFY(controller.terminalTabs().constFirst().toMap().value(QStringLiteral("canMoveRight")).toBool());

    QVERIFY(controller.duplicateTerminalTab(second));
    QCOMPARE(controller.terminalTabs().size(), 3);
    const QString duplicate = controller.activeTerminalTabId();
    QVERIFY(duplicate != second);
    QCOMPARE(controller.terminalTabs().constLast().toMap().value(QStringLiteral("title")).toString(),
             QStringLiteral("Build shell"));

    QVERIFY(controller.closeTerminalTabsToRight(first));
    QCOMPARE(controller.terminalTabs().size(), 2);
    QVERIFY(controller.canReopenClosedTerminalTab());
    QVERIFY(controller.reopenLastClosedTerminalTab());
    QCOMPARE(controller.terminalTabs().size(), 3);
    QCOMPARE(controller.terminalTabs().constLast().toMap().value(QStringLiteral("title")).toString(),
             QStringLiteral("Build shell"));

    QVERIFY(controller.closeOtherTerminalTabs(second));
    QCOMPARE(controller.terminalTabs().size(), 1);
    QCOMPARE(controller.terminalTabs().constFirst().toMap().value(QStringLiteral("id")).toString(), second);
    QVERIFY(controller.closeTerminalTab(second));
    QVERIFY(controller.terminalTabs().isEmpty());
    QVERIFY(controller.reopenLastClosedTerminalTab());
    QCOMPARE(controller.terminalTabs().size(), 1);
    QCOMPARE(controller.terminalTabs().constFirst().toMap().value(QStringLiteral("title")).toString(),
             QStringLiteral("Build shell"));
    QCOMPARE(sessionState->starts, 5);
}

void AppControllerTests::instanceOwnershipIsScopedToDataDirectory()
{
    QTemporaryDir installed;
    QTemporaryDir portable;
    ztermy::ApplicationInstance first;
    ztermy::ApplicationInstance second;
    ztermy::ApplicationInstance other;
    QSignalSpy activated(&first, &ztermy::ApplicationInstance::activationRequested);
    using Result = ztermy::ApplicationInstance::Result;
    QCOMPARE(first.claim(installed.path()), Result::Primary);
    first.setReady();
    auto launch = std::async(std::launch::async, [path = installed.path()] {
        ztermy::ApplicationInstance nextLaunch;
        return nextLaunch.claim(path);
    });
    QTRY_COMPARE(activated.count(), 1);
    QCOMPARE(launch.get(), Result::Existing);
    QCOMPARE(other.claim(portable.path()), Result::Primary);
    first.release();
    QCOMPARE(second.claim(installed.path()), Result::Primary);
}

void AppControllerTests::managesPersistentTerminalWorkspaceSplits()
{
    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    const QString profilesPath = directory.filePath(QStringLiteral("profiles.json"));
    const QString knownHostsPath = directory.filePath(QStringLiteral("known_hosts.json"));
    const QString settingsPath = directory.filePath(QStringLiteral("settings.json"));
    const auto firstState = std::make_shared<FakeLocalSessionState>();

    {
        ztermy::AppController controller(profilesPath, knownHostsPath, settingsPath, [firstState] {
            return std::make_unique<FakeLocalTerminalSession>(firstState);
        });
        const QString workspaceId = controller.startLocalTerminal();
        QVERIFY(!workspaceId.isEmpty());
        QCOMPARE(controller.terminalTabs().size(), 1);
        QCOMPARE(controller.activeTerminalWorkspace().value(QStringLiteral("paneCount")).toInt(), 1);

        QVERIFY(controller.splitActiveTerminal(QStringLiteral("horizontal"), false));
        QCOMPARE(controller.terminalTabs().size(), 1);
        QCOMPARE(firstState->starts, 2);
        QCOMPARE(firstState->launchSpecs.size(), 2);
        QCOMPARE(firstState->launchSpecs[0].id, firstState->launchSpecs[1].id);
        QVariantMap workspace = controller.activeTerminalWorkspace();
        QCOMPARE(workspace.value(QStringLiteral("paneCount")).toInt(), 2);
        QVariantMap root = workspace.value(QStringLiteral("root")).toMap();
        QCOMPARE(root.value(QStringLiteral("kind")).toString(), QStringLiteral("split"));
        QCOMPARE(root.value(QStringLiteral("orientation")).toString(), QStringLiteral("horizontal"));
        const QString firstPaneId = root.value(QStringLiteral("first")).toMap().value(QStringLiteral("id")).toString();
        const QString secondPaneId =
            root.value(QStringLiteral("second")).toMap().value(QStringLiteral("id")).toString();
        QCOMPARE(workspace.value(QStringLiteral("activePaneId")).toString(), secondPaneId);
        QVERIFY(controller.moveTerminalPane(firstPaneId, secondPaneId, QStringLiteral("swap"), false));
        QCOMPARE(firstState->starts, 2);
        QVERIFY(controller.moveTerminalPane(secondPaneId, firstPaneId, QStringLiteral("swap"), false));
        QCOMPARE(firstState->starts, 2);
        QVERIFY(controller.activateTerminalPane(secondPaneId));

        QVERIFY(controller.focusRelativeTerminalPane(-1));
        QCOMPARE(controller.activeTerminalWorkspace().value(QStringLiteral("activePaneId")).toString(), firstPaneId);
        QVERIFY(controller.setTerminalSplitRatio(root.value(QStringLiteral("id")).toString(), 0.37));
        QCOMPARE(controller.activeTerminalWorkspace()
                     .value(QStringLiteral("root"))
                     .toMap()
                     .value(QStringLiteral("ratio"))
                     .toDouble(),
                 0.37);
        QVERIFY(controller.swapActiveTerminalPane(1));
        QVERIFY(controller.closeActiveTerminalPane());
        QCOMPARE(controller.activeTerminalWorkspace().value(QStringLiteral("paneCount")).toInt(), 1);
        QCOMPARE(firstState->stops, 1);

        QVERIFY(controller.splitActiveTerminal(QStringLiteral("vertical"), false));
        workspace = controller.activeTerminalWorkspace();
        root = workspace.value(QStringLiteral("root")).toMap();
        QCOMPARE(root.value(QStringLiteral("orientation")).toString(), QStringLiteral("vertical"));
        const QString restoredFirstPane =
            root.value(QStringLiteral("first")).toMap().value(QStringLiteral("id")).toString();
        const QString restoredSecondPane =
            root.value(QStringLiteral("second")).toMap().value(QStringLiteral("id")).toString();
        QVERIFY(
            controller.moveTerminalPane(restoredSecondPane, restoredFirstPane, QStringLiteral("horizontal"), false));
        QCOMPARE(controller.activeTerminalWorkspace()
                     .value(QStringLiteral("root"))
                     .toMap()
                     .value(QStringLiteral("orientation"))
                     .toString(),
                 QStringLiteral("horizontal"));
        QVERIFY(controller.moveTerminalPane(restoredSecondPane, restoredFirstPane, QStringLiteral("vertical"), true));
        root = controller.activeTerminalWorkspace().value(QStringLiteral("root")).toMap();
        QVERIFY(controller.setTerminalSplitRatio(root.value(QStringLiteral("id")).toString(), 0.42));
        QCOMPARE(firstState->starts, 3);
    }
    QCOMPARE(firstState->stops, 3);

    const auto restoredState = std::make_shared<FakeLocalSessionState>();
    ztermy::AppController restored(profilesPath, knownHostsPath, settingsPath, [restoredState] {
        return std::make_unique<FakeLocalTerminalSession>(restoredState);
    });
    QCOMPARE(restored.terminalTabs().size(), 1);
    QCOMPARE(restoredState->starts, 2);
    const QVariantMap restoredWorkspace = restored.activeTerminalWorkspace();
    QCOMPARE(restoredWorkspace.value(QStringLiteral("paneCount")).toInt(), 2);
    const QVariantMap restoredRoot = restoredWorkspace.value(QStringLiteral("root")).toMap();
    QCOMPARE(restoredRoot.value(QStringLiteral("kind")).toString(), QStringLiteral("split"));
    QCOMPARE(restoredRoot.value(QStringLiteral("orientation")).toString(), QStringLiteral("vertical"));
    QCOMPARE(restoredRoot.value(QStringLiteral("ratio")).toDouble(), 0.42);
    QVERIFY(restored.closeTerminalTab(restored.activeTerminalTabId()));
    QVERIFY(restored.terminalTabs().isEmpty());
    QCOMPARE(restoredState->stops, 2);
}

void AppControllerTests::importsExportsAndQuarantinesFailedWorkspaceRestore()
{
    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    const QString exportedPath = directory.filePath(QStringLiteral("exported.ztermy-workspace.json"));
    const auto sourceState = std::make_shared<FakeLocalSessionState>();
    {
        ztermy::AppController source(directory.filePath(QStringLiteral("source/profiles.json")),
                                     directory.filePath(QStringLiteral("source/known_hosts.json")),
                                     directory.filePath(QStringLiteral("source/settings.json")), [sourceState] {
                                         return std::make_unique<FakeLocalTerminalSession>(sourceState);
                                     });
        QVERIFY(!source.startLocalTerminal().isEmpty());
        QVERIFY(source.exportWorkspace(QUrl::fromLocalFile(exportedPath).toString()));
        QCOMPARE(source.workspaceOperationMessage(), QStringLiteral("Workspace exported."));
    }

    const auto importedState = std::make_shared<FakeLocalSessionState>();
    ztermy::AppController imported(directory.filePath(QStringLiteral("imported/profiles.json")),
                                   directory.filePath(QStringLiteral("imported/known_hosts.json")),
                                   directory.filePath(QStringLiteral("imported/settings.json")), [importedState] {
                                       return std::make_unique<FakeLocalTerminalSession>(importedState);
                                   });
    QVERIFY(imported.importWorkspace(QUrl::fromLocalFile(exportedPath).toString()));
    QCOMPARE(imported.terminalTabs().size(), 1);
    QCOMPARE(importedState->starts, 1);
    QVERIFY(!imported.importWorkspace(QUrl::fromLocalFile(exportedPath).toString()));

    const QString quarantineDirectory = directory.filePath(QStringLiteral("quarantine"));
    QVERIFY(QDir().mkpath(quarantineDirectory));
    ztermy::workbench::WorkspaceState workspaceState;
    workspaceState.terminalWorkspaces.push_back(ztermy::workbench::makeSinglePaneTerminalWorkspace(
        "workspace", "pane", {.id = "intent", .title = "Recovered PowerShell"}));
    workspaceState.activeTerminalWorkspaceId = "workspace";
    workspaceState.restoreAttemptIntentId = "intent";
    QVERIFY(ztermy::workbench::WorkspaceStateStore(quarantineDirectory + QStringLiteral("/workspace_state.json"))
                .save(workspaceState));

    const auto quarantineState = std::make_shared<FakeLocalSessionState>();
    quarantineState->startError = std::make_error_code(std::errc::io_error);
    ztermy::AppController quarantined(quarantineDirectory + QStringLiteral("/profiles.json"),
                                      quarantineDirectory + QStringLiteral("/known_hosts.json"),
                                      quarantineDirectory + QStringLiteral("/settings.json"), [quarantineState] {
                                          return std::make_unique<FakeLocalTerminalSession>(quarantineState);
                                      });
    QCOMPARE(quarantineState->starts, 0);
    const QVariantMap quarantinedTab = quarantined.terminalTabs().constFirst().toMap();
    QVERIFY(quarantinedTab.value(QStringLiteral("restoreQuarantined")).toBool());
    const QString paneId = quarantinedTab.value(QStringLiteral("paneId")).toString();
    QVERIFY(!quarantined.retryQuarantinedTerminalPane(paneId));
    QCOMPARE(quarantineState->starts, 1);
    quarantineState->startError.clear();
    QVERIFY(quarantined.retryQuarantinedTerminalPane(paneId));
    QCOMPARE(quarantineState->starts, 2);
    QVERIFY(!quarantined.terminalTabs().constFirst().toMap().value(QStringLiteral("restoreQuarantined")).toBool());
}

void AppControllerTests::importsOpenSshProfilesAndJumpRoutes()
{
    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    const QString configPath = directory.filePath(QStringLiteral("config"));
    QFile config(configPath);
    QVERIFY(config.open(QIODevice::WriteOnly));
    config.write(
        "Host gateway\n HostName 192.168.1.22\n User root\n"
        "Host app\n HostName app.example.test\n User deploy\n IdentityFile ./id_ed25519\n ProxyJump gateway\n");
    config.close();

    ztermy::AppController controller(directory.filePath(QStringLiteral("profiles.json")));
    QSignalSpy changed(&controller, &ztermy::AppController::workspaceOperationChanged);
    QVERIFY(controller.importOpenSshConfig(QUrl::fromLocalFile(configPath).toString()));
    QTRY_VERIFY_WITH_TIMEOUT(changed.count() >= 2, 2'000);
    QCOMPARE(controller.hostProfiles().size(), 2);

    const auto profileByName = [&controller](const QString &name) {
        const QVariantList profiles = controller.hostProfiles();
        const auto position = std::ranges::find(profiles, name, [](const QVariant &value) {
            return value.toMap().value(QStringLiteral("name")).toString();
        });
        return position == profiles.end() ? QVariantMap{} : position->toMap();
    };
    const QVariantMap gateway = profileByName(QStringLiteral("gateway"));
    const QVariantMap app = profileByName(QStringLiteral("app"));
    QCOMPARE(gateway.value(QStringLiteral("group")).toString(), QStringLiteral("OpenSSH"));
    QCOMPARE(app.value(QStringLiteral("authentication")).toString(), QStringLiteral("private-key"));
    QCOMPARE(app.value(QStringLiteral("jumpProfileIds")).toList().size(), 1);
    QCOMPARE(app.value(QStringLiteral("jumpProfileIds")).toList().front().toString(),
             gateway.value(QStringLiteral("id")).toString());
}

void AppControllerTests::preservesSessionRoutingForNoOpPaneMove()
{
    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    std::vector<std::shared_ptr<FakeLocalSessionState>> sessions;
    ztermy::AppController controller(directory.filePath(QStringLiteral("profiles.json")),
                                     directory.filePath(QStringLiteral("known_hosts.json")), [&] {
                                         auto state = std::make_shared<FakeLocalSessionState>();
                                         sessions.push_back(state);
                                         return std::make_unique<FakeLocalTerminalSession>(std::move(state));
                                     });
    QVERIFY(!controller.startLocalTerminal().isEmpty());
    QVERIFY(controller.splitActiveTerminal(QStringLiteral("horizontal"), true));
    QCOMPARE(sessions.size(), std::size_t{2});
    auto root = controller.activeTerminalWorkspace().value(QStringLiteral("root")).toMap();
    const QString a = root.value(QStringLiteral("first")).toMap().value(QStringLiteral("id")).toString();
    const QString b = root.value(QStringLiteral("second")).toMap().value(QStringLiteral("id")).toString();
    QVERIFY(controller.setTerminalSplitRatio(root.value(QStringLiteral("id")).toString(), 0.63));
    root = controller.activeTerminalWorkspace().value(QStringLiteral("root")).toMap();
    QVERIFY(controller.moveTerminalPane(b, a, QStringLiteral("horizontal"), true));
    QCOMPARE(controller.activeTerminalWorkspace().value(QStringLiteral("root")).toMap(), root);
    QVERIFY(controller.activateTerminalPane(a));
    QVERIFY(controller.insertTerminalCommand(QStringLiteral("session-a-marker")));
    QCOMPARE(sessions[0]->pastes, QList<QByteArray>{"session-a-marker"});
    QVERIFY(sessions[1]->pastes.isEmpty());
    QVERIFY(controller.moveTerminalPane(a, b, QStringLiteral("horizontal"), false));
    QVERIFY(controller.activateTerminalPane(b));
    QVERIFY(controller.insertTerminalCommand(QStringLiteral("session-b-marker")));
    QCOMPARE(sessions[1]->pastes, QList<QByteArray>{"session-b-marker"});
    QCOMPARE(sessions[0]->pastes.size(), 1);
    QCOMPARE(sessions[0]->starts, 1);
    QCOMPARE(sessions[1]->starts, 1);
}

void AppControllerTests::resolvesWorkspaceIdsAfterOriginalSessionMoves()
{
    QTemporaryDir directory;
    ztermy::AppController controller(directory.filePath(QStringLiteral("profiles.json")),
                                     directory.filePath(QStringLiteral("known_hosts.json")), [] {
                                         return std::make_unique<FakeLocalTerminalSession>(
                                             std::make_shared<FakeLocalSessionState>());
                                     });
    const auto original = controller.startLocalTerminal();
    const auto pane = controller.activeTerminalWorkspace().value(QStringLiteral("activePaneId")).toString();
    QVERIFY(controller.splitActiveTerminal(QStringLiteral("horizontal"), true));
    const auto detached = controller.detachTerminalPane(pane);
    QVERIFY(!detached.isEmpty());
    QVERIFY(controller.activateTerminalTab(original));
    QCOMPARE(controller.activeTerminalTabId(), original);
    QVERIFY(controller.setTerminalTabTitle(original, QStringLiteral("Original workspace")));
    QCOMPARE(controller.terminalWorkspace(original).value(QStringLiteral("title")).toString(),
             QStringLiteral("Original workspace"));
    QVERIFY(controller.insertTerminalWorkspace(detached, 0));
    QCOMPARE(controller.terminalTabs().first().toMap().value(QStringLiteral("id")).toString(), detached);
    QVERIFY(controller.activateTerminalTab(original));
    QCOMPARE(controller.activeTerminalTabId(), original);
    QVERIFY(controller.closeTerminalTab(original));
    QVERIFY(controller.terminalWorkspace(original).isEmpty());
    QVERIFY(!controller.terminalWorkspace(detached).isEmpty());
}

void AppControllerTests::closingDetachedWorkspacePreservesMainSelection()
{
    QTemporaryDir directory;
    ztermy::AppController controller(directory.filePath(QStringLiteral("profiles.json")),
                                     directory.filePath(QStringLiteral("known_hosts.json")), [] {
                                         return std::make_unique<FakeLocalTerminalSession>(
                                             std::make_shared<FakeLocalSessionState>());
                                     });
    const auto a = controller.startLocalTerminal();
    const auto b = controller.startLocalTerminal();
    QVERIFY(controller.splitActiveTerminal(QStringLiteral("horizontal"), true));
    const auto c = controller.startLocalTerminal();
    for (const auto &selected : {b, a})
    {
        QVERIFY(controller.activateTerminalTab(b));
        QVERIFY(controller.splitActiveTerminal(QStringLiteral("horizontal"), true));
        const auto pane = controller.activeTerminalWorkspace().value(QStringLiteral("activePaneId")).toString();
        const auto detached = controller.detachTerminalPane(pane);
        QVERIFY(!detached.isEmpty());
        QVERIFY(controller.activateTerminalTab(detached));
        QSignalSpy changes(&controller, &ztermy::AppController::activeTerminalTabChanged);
        QVERIFY(controller.closeTerminalTab(detached, selected));
        QCOMPARE(controller.activeTerminalTabId(), selected);
        QCOMPARE(changes.count(), 1);
        QCOMPARE(controller.terminalTabs().size(), 3);
        QCOMPARE(controller.terminalWorkspace(b).value(QStringLiteral("paneCount")).toInt(), 2);
    }
    QVERIFY(controller.activateTerminalTab(a));
    QVERIFY(controller.closeTerminalTab(c, b));
    QCOMPARE(controller.activeTerminalTabId(), a); // Closing an inactive workspace must not change focus.
    QVERIFY(controller.closeTerminalTab(a, QStringLiteral("missing")));
    QCOMPARE(controller.activeTerminalTabId(), b);
}

void AppControllerTests::closingDetachedTabKeepsItsWindowSuccessor()
{
    QTemporaryDir directory;
    ztermy::AppController controller(directory.filePath(QStringLiteral("profiles.json")),
                                     directory.filePath(QStringLiteral("known_hosts.json")), [] {
                                         return std::make_unique<FakeLocalTerminalSession>(
                                             std::make_shared<FakeLocalSessionState>());
                                     });
    const auto a = controller.startLocalTerminal();
    const auto b = controller.startLocalTerminal();
    const auto main = controller.startLocalTerminal();
    QVERIFY(controller.detachTerminalWorkspace(a));
    const auto owner = controller.terminalWorkspace(a).value(QStringLiteral("windowId")).toString();
    QVERIFY(controller.insertTerminalWorkspace(b, 1, owner));
    QVERIFY(controller.activateTerminalTab(b));
    QVERIFY(controller.closeTerminalTab(b, a));
    QCOMPARE(controller.activeTerminalTabId(), a);
    QCOMPARE(controller.activeTerminalWorkspace().value(QStringLiteral("windowId")).toString(), owner);
    QVERIFY(!controller.terminalWorkspace(main).isEmpty());
}

void AppControllerTests::transfersTerminalTreesWithoutRestartingSessions()
{
    QTemporaryDir directory;
    std::vector<std::shared_ptr<FakeLocalSessionState>> sessions;
    ztermy::AppController controller(directory.filePath(QStringLiteral("profiles.json")),
                                     directory.filePath(QStringLiteral("known_hosts.json")), [&] {
                                         auto state = std::make_shared<FakeLocalSessionState>();
                                         sessions.push_back(state);
                                         return std::make_unique<FakeLocalTerminalSession>(std::move(state));
                                     });
    const auto first = controller.startLocalTerminal();
    QVERIFY(controller.splitActiveTerminal(QStringLiteral("vertical"), true));
    const auto firstRoot = controller.activeTerminalWorkspace().value(QStringLiteral("root")).toMap();
    const auto a = firstRoot.value(QStringLiteral("first")).toMap().value(QStringLiteral("id")).toString();
    const auto b = firstRoot.value(QStringLiteral("second")).toMap().value(QStringLiteral("id")).toString();
    const auto second = controller.startLocalTerminal();
    const auto c = controller.activeTerminalWorkspace().value(QStringLiteral("activePaneId")).toString();
    QVERIFY(controller.mergeTerminalWorkspace(first, c, QStringLiteral("horizontal"), true));
    QCOMPARE(controller.terminalTabs().size(), 1);
    QCOMPARE(controller.activeTerminalTabId(), second);
    QCOMPARE(controller.activeTerminalWorkspace().value(QStringLiteral("paneCount")).toInt(), 3);
    QVERIFY(controller.moveTerminalPane(b, a, QStringLiteral("swap"), true));
    QVERIFY(controller.activateTerminalPane(a));
    QVERIFY(controller.insertTerminalCommand(QStringLiteral("a-after-swap")));
    QCOMPARE(sessions[0]->pastes, QList<QByteArray>{"a-after-swap"});
    QVERIFY(sessions[1]->pastes.isEmpty());
    const auto extracted = controller.extractTerminalPaneToTab(b);
    QVERIFY(!extracted.isEmpty());
    QVERIFY(extracted != second);
    QCOMPARE(controller.terminalTabs().size(), 2);
    QVERIFY(controller.insertTerminalCommand(QStringLiteral("b-after-extract")));
    QCOMPARE(sessions[1]->pastes, QList<QByteArray>{"b-after-extract"});
    QVERIFY(controller.moveTerminalPane(b, c, QStringLiteral("vertical"), false));
    QCOMPARE(controller.terminalTabs().size(), 1);
    QVERIFY(controller.insertTerminalCommand(QStringLiteral("b-after-return")));
    QCOMPARE(sessions[1]->pastes.size(), 2);
    const auto detached = controller.detachTerminalPane(b);
    QVERIFY(!detached.isEmpty());
    QVERIFY(detached != second);
    QVERIFY(controller.terminalWorkspace(detached).value(QStringLiteral("windowId")).toString()
            != QStringLiteral("main"));
    QCOMPARE(controller.terminalWorkspace(second).value(QStringLiteral("paneCount")).toInt(), 2);
    QVERIFY(controller.terminalWorkspaceHasActiveSessions(detached));
    QVERIFY(controller.reattachTerminalWorkspace(detached));
    QCOMPARE(controller.activeTerminalTabId(), second);
    QCOMPARE(controller.terminalWorkspace(second).value(QStringLiteral("paneCount")).toInt(), 3);
    QVERIFY(controller.terminalWorkspace(detached).isEmpty());
    const auto beforeDetach = controller.terminalWorkspace(second).value(QStringLiteral("root"));
    QVERIFY(controller.detachTerminalWorkspace(second));
    QCOMPARE(controller.terminalWorkspace(second).value(QStringLiteral("paneCount")).toInt(), 3);
    QCOMPARE(controller.terminalWorkspace(second).value(QStringLiteral("root")), beforeDetach);
    QVERIFY(controller.terminalWorkspace(second).value(QStringLiteral("windowId")).toString()
            != QStringLiteral("main"));
    QVERIFY(controller.moveTerminalPane(a, c, QStringLiteral("swap"), false));
    QVERIFY(controller.moveTerminalPane(c, a, QStringLiteral("swap"), false));
    QVERIFY(controller.reattachTerminalWorkspace(second));
    QCOMPARE(controller.terminalWorkspace(second).value(QStringLiteral("windowId")).toString(), QStringLiteral("main"));
    for (const auto &session : sessions)
    {
        QCOMPARE(session->starts, 1);
        QCOMPARE(session->stops, 0);
    }
    QVERIFY(!controller.mergeTerminalWorkspace(first, c, QStringLiteral("horizontal"), true));
    QCOMPARE(controller.activeTerminalWorkspace().value(QStringLiteral("paneCount")).toInt(), 3);
    const auto orphan = controller.detachTerminalPane(b);
    QVERIFY(!orphan.isEmpty());
    QVERIFY(controller.closeTerminalTab(second));
    QVERIFY(controller.reattachTerminalWorkspace(orphan));
    QCOMPARE(controller.activeTerminalTabId(), orphan);
    QCOMPARE(controller.terminalTabs().size(), 1);
    QCOMPARE(sessions[1]->starts, 1);
    QCOMPARE(sessions[1]->stops, 0);
    const auto beforeFailedSave = controller.terminalWorkspace(orphan);
    QFile future(directory.filePath(QStringLiteral("workspace_state.json")));
    QVERIFY(future.open(QIODevice::WriteOnly));
    QVERIFY(future.write(R"({"schemaVersion":999})") > 0);
    future.close();
    QVERIFY(!controller.detachTerminalWorkspace(orphan));
    QCOMPARE(controller.terminalWorkspace(orphan), beforeFailedSave);
}

void AppControllerTests::groupsAndTransfersDetachedTabsWithoutRestartingSessions()
{
    QTemporaryDir directory;
    std::vector<std::shared_ptr<FakeLocalSessionState>> sessions;
    ztermy::AppController controller(directory.filePath(QStringLiteral("profiles.json")),
                                     directory.filePath(QStringLiteral("known_hosts.json")), [&] {
                                         auto state = std::make_shared<FakeLocalSessionState>();
                                         sessions.push_back(state);
                                         return std::make_unique<FakeLocalTerminalSession>(std::move(state));
                                     });
    const auto a = controller.startLocalTerminal();
    const auto paneA = controller.activeTerminalWorkspace().value(QStringLiteral("activePaneId")).toString();
    QVERIFY(controller.setTerminalTabTitle(a, QStringLiteral("Pinned A")));
    const auto b = controller.startLocalTerminal();
    QVERIFY(controller.splitActiveTerminal(QStringLiteral("vertical"), true));
    const auto rootB = controller.activeTerminalWorkspace().value(QStringLiteral("root"));
    const auto paneB = controller.activeTerminalWorkspace().value(QStringLiteral("activePaneId")).toString();
    const auto c = controller.startLocalTerminal();
    QVERIFY(controller.detachTerminalWorkspace(b));
    const auto window = controller.terminalWorkspace(b).value(QStringLiteral("windowId")).toString();
    QVERIFY(controller.insertTerminalWorkspace(a, 0, window));
    QCOMPARE(controller.terminalWorkspace(a).value(QStringLiteral("windowId")).toString(), window);
    QCOMPARE(controller.terminalWorkspace(a).value(QStringLiteral("title")).toString(), QStringLiteral("Pinned A"));
    QCOMPARE(controller.terminalWorkspace(b).value(QStringLiteral("root")), rootB);
    QCOMPARE(controller.terminalWorkspace(c).value(QStringLiteral("windowId")).toString(), QStringLiteral("main"));
    QCOMPARE(controller.activeTerminalTabId(), a);
    QCOMPARE(controller.terminalTabs().first().toMap().value(QStringLiteral("id")).toString(), a);
    QVERIFY(controller.insertTerminalWorkspace(a, 1, window));
    QCOMPARE(controller.terminalTabs().first().toMap().value(QStringLiteral("id")).toString(), b);

    const auto beforeInvalid = controller.terminalTabs();
    QVERIFY(!controller.insertTerminalWorkspace(a, 0, QStringLiteral("missing-window")));
    QVERIFY(!controller.insertTerminalWorkspace(a, -1, window));
    QCOMPARE(controller.terminalTabs(), beforeInvalid);

    // Tearing one tab out of a detached group creates a new window, not a no-op.
    QVERIFY(controller.detachTerminalWorkspace(a));
    const auto tornOwner = controller.terminalWorkspace(a).value(QStringLiteral("windowId")).toString();
    QVERIFY(tornOwner != window && tornOwner != QStringLiteral("main"));
    QCOMPARE(controller.terminalWorkspace(b).value(QStringLiteral("windowId")).toString(), window);
    QVERIFY(controller.detachTerminalWorkspace(a));
    QCOMPARE(controller.terminalWorkspace(a).value(QStringLiteral("windowId")).toString(), tornOwner);
    QVERIFY(controller.insertTerminalWorkspace(a, 1, window));

    // Merge into the chosen leaf of a detached multi-pane tab, not its active-window substitute.
    QVERIFY(controller.mergeTerminalWorkspace(a, paneB, QStringLiteral("horizontal"), false));
    QVERIFY(controller.terminalWorkspace(a).isEmpty());
    QCOMPARE(controller.terminalWorkspace(b).value(QStringLiteral("paneCount")).toInt(), 3);
    QCOMPARE(controller.terminalWorkspace(b).value(QStringLiteral("windowId")).toString(), window);
    QCOMPARE(controller.activeTerminalWorkspace().value(QStringLiteral("activePaneId")).toString(), paneA);
    QVERIFY(controller.insertTerminalCommand(QStringLiteral("same-session-after-window-transfer")));
    QCOMPARE(sessions[0]->pastes, QList<QByteArray>{"same-session-after-window-transfer"});
    for (const auto &session : sessions)
    {
        QCOMPARE(session->starts, 1);
        QCOMPARE(session->stops, 0);
    }

    // An unreadable future document must make the complete membership/order update atomic.
    const auto beforeFailedSave = controller.terminalTabs();
    QFile future(directory.filePath(QStringLiteral("workspace_state.json")));
    QVERIFY(future.open(QIODevice::WriteOnly));
    QVERIFY(future.write(R"({"schemaVersion":999})") > 0);
    future.close();
    QVERIFY(!controller.insertTerminalWorkspace(c, 0, window));
    QCOMPARE(controller.terminalTabs(), beforeFailedSave);
}

void AppControllerTests::restoresSavedLocalShellProfile()
{
    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    const QString profilesPath = directory.filePath(QStringLiteral("profiles.json"));
    const QString knownHostsPath = directory.filePath(QStringLiteral("known_hosts.json"));
    const QString settingsPath = directory.filePath(QStringLiteral("settings.json"));
    const QString workspacePath = directory.filePath(QStringLiteral("workspace_state.json"));

    {
        const auto state = std::make_shared<FakeLocalSessionState>();
        ztermy::AppController controller(profilesPath, knownHostsPath, settingsPath, [state] {
            return std::make_unique<FakeLocalTerminalSession>(state);
        });
        QVERIFY(!controller.startLocalTerminalWithShell(QStringLiteral("commandPrompt")).isEmpty());
        QCOMPARE(state->launchSpecs.constLast().id, QStringLiteral("commandPrompt"));
    }

    const auto persisted = ztermy::workbench::WorkspaceStateStore(workspacePath).load();
    QVERIFY(persisted.has_value());
    QCOMPARE(persisted->terminalWorkspaces.front().restoreIntents.front().profileId, std::string("commandPrompt"));

    const auto restoredState = std::make_shared<FakeLocalSessionState>();
    {
        ztermy::AppController restored(profilesPath, knownHostsPath, settingsPath, [restoredState] {
            return std::make_unique<FakeLocalTerminalSession>(restoredState);
        });
        QCOMPARE(restoredState->starts, 1);
        QCOMPARE(restoredState->launchSpecs.size(), 1);
        QCOMPARE(restoredState->launchSpecs.constFirst().id, QStringLiteral("commandPrompt"));
    }

    auto settings = ztermy::config::ApplicationSettingsStore(settingsPath).load();
    QVERIFY(settings);
    settings->reopenLocalSessions = false;
    QVERIFY(ztermy::config::ApplicationSettingsStore(settingsPath).save(*settings));
    const auto pausedState = std::make_shared<FakeLocalSessionState>();
    {
        ztermy::AppController paused(profilesPath, knownHostsPath, settingsPath, [pausedState] {
            return std::make_unique<FakeLocalTerminalSession>(pausedState);
        });
        QCOMPARE(pausedState->starts, 0);
        QVERIFY(paused.terminalTabs().constFirst().toMap().value(QStringLiteral("canReopen")).toBool());
        QVERIFY(paused.reopenLocalTerminalTab(
            paused.terminalTabs().constFirst().toMap().value(QStringLiteral("sessionId")).toString()));
        QCOMPARE(pausedState->starts, 1);
    }
    settings->reopenLocalSessions = true;
    QVERIFY(ztermy::config::ApplicationSettingsStore(settingsPath).save(*settings));

    ztermy::workbench::WorkspaceState legacy;
    legacy.terminalWorkspaces.push_back(ztermy::workbench::makeSinglePaneTerminalWorkspace(
        "legacy-workspace", "legacy-pane",
        {.id = "legacy-intent", .title = "Command Prompt 9", .kind = ztermy::workbench::TerminalRestoreKind::Local}));
    legacy.activeTerminalWorkspaceId = "legacy-workspace";
    QVERIFY(ztermy::workbench::WorkspaceStateStore(workspacePath).save(legacy));

    const auto legacyState = std::make_shared<FakeLocalSessionState>();
    ztermy::AppController restoredLegacy(profilesPath, knownHostsPath, settingsPath, [legacyState] {
        return std::make_unique<FakeLocalTerminalSession>(legacyState);
    });
    QCOMPARE(legacyState->starts, 1);
    QCOMPARE(legacyState->launchSpecs.constFirst().id, QStringLiteral("commandPrompt"));
    const auto migrated = ztermy::workbench::WorkspaceStateStore(workspacePath).load();
    QVERIFY(migrated.has_value());
    QCOMPARE(migrated->terminalWorkspaces.front().restoreIntents.front().profileId, std::string("commandPrompt"));

    settings->preserveTerminalSessions = false;
    QVERIFY(ztermy::config::ApplicationSettingsStore(settingsPath).save(*settings));
    const auto discardedState = std::make_shared<FakeLocalSessionState>();
    ztermy::AppController discarded(profilesPath, knownHostsPath, settingsPath, [discardedState] {
        return std::make_unique<FakeLocalTerminalSession>(discardedState);
    });
    QVERIFY(discarded.terminalTabs().isEmpty());
    QCOMPARE(discardedState->starts, 0);
    const auto discardedWorkspace = ztermy::workbench::WorkspaceStateStore(workspacePath).load();
    QVERIFY(discardedWorkspace);
    QVERIFY(discardedWorkspace->terminalWorkspaces.empty());
}

void AppControllerTests::restoresSavedSshWorkspaceWithoutConnecting()
{
    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    const QString profilesPath = directory.filePath(QStringLiteral("profiles.json"));
    const QString knownHostsPath = directory.filePath(QStringLiteral("known_hosts.json"));
    const QString settingsPath = directory.filePath(QStringLiteral("settings.json"));
    const QString credentialsPath = directory.filePath(QStringLiteral("credentials.json"));

    const std::array profiles{ztermy::ssh::SshProfile{
        .id = "saved-ssh",
        .name = "Saved SSH",
        .host = "192.0.2.44",
        .username = "operator",
        .authentication = ztermy::ssh::SshAuthenticationMethod::PrivateKey,
        .privateKeyPath = "unused-test-key",
        .iconName = "security",
    }};
    QVERIFY(ztermy::ssh::SshProfileStore(profilesPath).save(profiles));

    ztermy::workbench::WorkspaceState persisted;
    persisted.terminalWorkspaces.push_back(ztermy::workbench::makeSinglePaneTerminalWorkspace(
        "ssh-workspace", "ssh-pane",
        ztermy::workbench::TerminalRestoreIntent{
            .id = "ssh-intent",
            .profileId = "saved-ssh",
            .title = "Saved SSH",
            .kind = ztermy::workbench::TerminalRestoreKind::SshProfile,
        }));
    persisted.activeTerminalWorkspaceId = "ssh-workspace";
    QVERIFY(ztermy::workbench::WorkspaceStateStore(directory.filePath(QStringLiteral("workspace_state.json")))
                .save(persisted));

    const auto localState = std::make_shared<FakeLocalSessionState>();
    ztermy::AppController controller(profilesPath, knownHostsPath, settingsPath, credentialsPath,
                                     ztermy::config::StorageMode::installed, [localState] {
                                         return std::make_unique<FakeLocalTerminalSession>(localState);
                                     });
    QCOMPARE(localState->starts, 0);
    QCOMPARE(controller.terminalTabs().size(), 1);
    QCOMPARE(controller.activeTerminalTabId(), QStringLiteral("ssh-workspace"));
    QCOMPARE(controller.activeTerminalWorkspace().value(QStringLiteral("paneCount")).toInt(), 1);
    QVariantMap tab = controller.terminalTabs().constFirst().toMap();
    QCOMPARE(tab.value(QStringLiteral("kind")).toString(), QStringLiteral("ssh"));
    QCOMPARE(tab.value(QStringLiteral("iconName")).toString(), QStringLiteral("security"));
    QVERIFY(!tab.value(QStringLiteral("running")).toBool());
    QVERIFY(!tab.value(QStringLiteral("connecting")).toBool());
    QVERIFY(!tab.value(QStringLiteral("reconnecting")).toBool());
    QVERIFY(tab.value(QStringLiteral("canReconnect")).toBool());
    QVERIFY(tab.value(QStringLiteral("status")).toString().contains(QStringLiteral("reconnect"), Qt::CaseInsensitive));
    QVERIFY(!controller.hostKeyPromptVisible());

    const QString originalIdentity = tab.value(QStringLiteral("identity")).toString();
    QCOMPARE(originalIdentity, QStringLiteral("operator@192.0.2.44:22"));
    QVERIFY(controller.saveHostProfile(QStringLiteral("saved-ssh"), QStringLiteral("Saved SSH"),
                                       QStringLiteral("192.0.2.44"), 22, QStringLiteral("operator"),
                                       QStringLiteral("private-key"), QStringLiteral("unused-test-key"), false, {}));
    QCOMPARE(controller.terminalTabs().first().toMap().value(QStringLiteral("iconName")).toString(),
             QStringLiteral("security"));
    QVERIFY(controller.detachTerminalWorkspace(QStringLiteral("ssh-workspace")));
    const auto detachedOwner =
        controller.terminalWorkspace(QStringLiteral("ssh-workspace")).value(QStringLiteral("windowId")).toString();
    const auto saveIcon = [&](const QString &icon) {
        return controller.saveHostProfileWithCredential(
            QStringLiteral("saved-ssh"), QStringLiteral("Saved SSH"), QStringLiteral("192.0.2.44"), 22,
            QStringLiteral("operator"), QStringLiteral("private-key"), QStringLiteral("unused-test-key"), false, {}, {},
            false, {}, {}, {}, false, {{QStringLiteral("iconName"), icon}});
    };
    QSignalSpy iconChanged(&controller, &ztermy::AppController::terminalTabsChanged);
    QVERIFY(saveIcon(QStringLiteral("network")));
    QVERIFY(iconChanged.count() > 0);
    QCOMPARE(controller.terminalTabs().first().toMap().value(QStringLiteral("iconName")).toString(),
             QStringLiteral("network"));
    QVERIFY(!saveIcon(QStringLiteral("../invalid")));
    QCOMPARE(controller.terminalTabs().first().toMap().value(QStringLiteral("iconName")).toString(),
             QStringLiteral("network"));
    QVERIFY(controller.activateTerminalTab(QStringLiteral("ssh-workspace")));
    QVERIFY(controller.splitActiveTerminal(QStringLiteral("horizontal"), true));
    QCOMPARE(controller.activeTerminalWorkspace().value(QStringLiteral("windowId")).toString(), detachedOwner);
    const QVariantMap splitRoot = controller.activeTerminalWorkspace().value(QStringLiteral("root")).toMap();
    for (const auto *side : {"first", "second"})
    {
        QCOMPARE(splitRoot.value(QLatin1StringView{side})
                     .toMap()
                     .value(QStringLiteral("tab"))
                     .toMap()
                     .value(QStringLiteral("identity"))
                     .toString(),
                 originalIdentity);
    }

    QSignalSpy workspaceChanged(&controller, &ztermy::AppController::terminalWorkspaceChanged);
    QVERIFY(!controller.startLocalTerminal().isEmpty());
    QVERIFY(workspaceChanged.count() >= 1);
    QTRY_COMPARE(localState->starts, 1);
}

void AppControllerTests::scopesTabCommandsToTheirOwningWindow()
{
    QTemporaryDir directory;
    std::vector<std::shared_ptr<FakeLocalSessionState>> sessions;
    ztermy::AppController controller(directory.filePath(QStringLiteral("profiles.json")),
                                     directory.filePath(QStringLiteral("known_hosts.json")), [&] {
                                         auto state = std::make_shared<FakeLocalSessionState>();
                                         sessions.push_back(state);
                                         return std::make_unique<FakeLocalTerminalSession>(state);
                                     });
    const auto a = controller.startLocalTerminal();
    const auto b = controller.startLocalTerminal();
    const auto c = controller.startLocalTerminal();
    QVERIFY(controller.detachTerminalWorkspace(b));
    QVERIFY(controller.moveTerminalTab(c, 0));
    QCOMPARE(controller.terminalTabs().front().toMap().value(QStringLiteral("id")).toString(), c);
    QCOMPARE(controller.terminalTabs()[1].toMap().value(QStringLiteral("id")).toString(), b);
    QVERIFY(controller.closeOtherTerminalTabs(c));
    QVERIFY(controller.terminalWorkspace(a).isEmpty());
    QVERIFY(!controller.terminalWorkspace(b).isEmpty());
    QVERIFY(!controller.closeTerminalTabsToRight(c));
    QCOMPARE(sessions[0]->stops, 1);
    QCOMPARE(sessions[1]->stops, 0);
    QCOMPARE(sessions[2]->stops, 0);
    QVERIFY(controller.reattachTerminalWorkspace(b));
    QVERIFY(controller.closeTerminalTabsToRight(c));
    QCOMPARE(sessions[1]->stops, 1);
    QCOMPARE(sessions[2]->stops, 0);
}

void AppControllerTests::bulkClosePublishesOnlyTheFinalWorkspace()
{
    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    const auto state = std::make_shared<FakeLocalSessionState>();
    ztermy::AppController controller(directory.filePath(QStringLiteral("profiles.json")),
                                     directory.filePath(QStringLiteral("known_hosts.json")), [state] {
                                         return std::make_unique<FakeLocalTerminalSession>(state);
                                     });
    const auto kept = controller.startLocalTerminal();
    const auto detached = controller.startLocalTerminal();
    QVERIFY(controller.detachTerminalWorkspace(detached));
    const auto closedFirst = controller.startLocalTerminal();
    const auto closedLast = controller.startLocalTerminal();
    QVERIFY(controller.setTerminalTabTitle(closedFirst, QStringLiteral("first closed")));
    QVERIFY(controller.setTerminalTabTitle(closedLast, QStringLiteral("last closed")));
    QSignalSpy tabsChanged(&controller, &ztermy::AppController::terminalTabsChanged);
    QStringList observedActive;
    const auto observation = connect(&controller, &ztermy::AppController::terminalTabsChanged, &controller, [&] {
        observedActive.push_back(controller.activeTerminalTabId());
        QVERIFY(controller.terminalWorkspace(closedFirst).isEmpty());
        QVERIFY(controller.terminalWorkspace(closedLast).isEmpty());
    });
    const auto stopObserving = qScopeGuard([observation] {
        QObject::disconnect(observation);
    });

    QVERIFY(controller.closeOtherTerminalTabs(kept));
    disconnect(observation);
    QCOMPARE(tabsChanged.count(), 1);
    QCOMPARE(observedActive, QStringList{kept});
    QCOMPARE(controller.terminalTabs().size(), 2);
    QVERIFY(!controller.terminalWorkspace(detached).isEmpty());
    QCOMPARE(state->stops, 2);
    const auto persisted =
        ztermy::workbench::WorkspaceStateStore(directory.filePath(QStringLiteral("workspace_state.json"))).load();
    QVERIFY(persisted.has_value());
    QCOMPARE(persisted->terminalWorkspaces.size(), std::size_t{2});
    QCOMPARE(persisted->activeTerminalWorkspaceId, kept.toStdString());
}

void AppControllerTests::managesSessionAppearanceAndStructuredRecording()
{
    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    const auto sessionState = std::make_shared<FakeLocalSessionState>();
    ztermy::AppController controller(directory.filePath(QStringLiteral("profiles.json")),
                                     directory.filePath(QStringLiteral("known_hosts.json")), [sessionState] {
                                         return std::make_unique<FakeLocalTerminalSession>(sessionState);
                                     });

    QVERIFY(!controller.startLocalTerminal().isEmpty());
    QVERIFY(!controller.setActiveTerminalEncoding(QStringLiteral("gb18030")));
    QVERIFY(controller.setActiveTerminalAppearance(QStringLiteral("Cascadia Mono"), 11.25, false, 0.55,
                                                   QStringLiteral("bar"), QStringLiteral("#FFEEDD"),
                                                   QStringLiteral("#112233"), 600, 1.25, 1.1));

    QVariantMap tab = controller.terminalTabs().constFirst().toMap();
    QCOMPARE(tab.value(QStringLiteral("sessionFontFamily")).toString(), QStringLiteral("Cascadia Mono"));
    QCOMPARE(tab.value(QStringLiteral("sessionFontSize")).toDouble(), 11.25);
    QCOMPARE(tab.value(QStringLiteral("sessionFontWeight")).toInt(), 600);
    QCOMPARE(tab.value(QStringLiteral("sessionLineHeight")).toDouble(), 1.25);
    QCOMPARE(tab.value(QStringLiteral("sessionCellWidth")).toDouble(), 1.1);
    QVERIFY(!tab.value(QStringLiteral("sessionLigatures")).toBool());
    QCOMPARE(tab.value(QStringLiteral("sessionBackgroundOpacity")).toDouble(), 0.55);
    QCOMPARE(tab.value(QStringLiteral("sessionCursor")).toString(), QStringLiteral("bar"));
    QCOMPARE(tab.value(QStringLiteral("sessionForeground")).toString(), QStringLiteral("#ffeedd"));
    QCOMPARE(tab.value(QStringLiteral("sessionBackground")).toString(), QStringLiteral("#112233"));
    QVERIFY(controller.setActiveTerminalAppearance(QStringLiteral("Cascadia Mono"), 12.0, true, 0.55,
                                                   QStringLiteral("terminal"), {}, {}));
    tab = controller.terminalTabs().constFirst().toMap();
    QVERIFY(tab.value(QStringLiteral("sessionForeground")).toString().isEmpty());
    QVERIFY(tab.value(QStringLiteral("sessionBackground")).toString().isEmpty());
    QVERIFY(!controller.setActiveTerminalAppearance(QStringLiteral("Cascadia Mono"), 12.0, true, 0.55,
                                                    QStringLiteral("terminal"), QStringLiteral("invalid"), {}));
    QVERIFY(!controller.setActiveTerminalAppearance(QString(), 16, false, 0.55, QStringLiteral("bar"),
                                                    QStringLiteral("#FFEEDD"), QStringLiteral("#112233")));
    QVERIFY(!controller.setActiveTerminalAppearance(QStringLiteral("Cascadia Mono"), 16, false, 1.1,
                                                    QStringLiteral("bar"), QStringLiteral("#FFEEDD"),
                                                    QStringLiteral("#112233")));
    QVERIFY(controller.resetActiveTerminalAppearance());
    tab = controller.terminalTabs().constFirst().toMap();
    QVERIFY(tab.value(QStringLiteral("sessionFontFamily")).toString().isEmpty());
    QCOMPARE(tab.value(QStringLiteral("sessionFontSize")).toInt(), 0);
    QCOMPARE(tab.value(QStringLiteral("sessionBackgroundOpacity")).toDouble(), -1.0);

    QVERIFY(controller.startTerminalScriptRecording());
    QVERIFY(controller.runTerminalCommand(QStringLiteral("Get-Process")));
    QVERIFY(controller.pauseTerminalScriptRecording());
    QVERIFY(controller.runTerminalCommand(QStringLiteral("not-recorded-while-paused")));
    QVERIFY(controller.resumeTerminalScriptRecording());
    QVERIFY(controller.runTerminalCommand(QStringLiteral("Get-Date")));
    QVERIFY(controller.stopTerminalScriptRecording());

    tab = controller.terminalTabs().constFirst().toMap();
    QCOMPARE(tab.value(QStringLiteral("scriptRecordingState")).toString(), QStringLiteral("review"));
    const QVariantList steps = tab.value(QStringLiteral("scriptRecordingSteps")).toList();
    QCOMPARE(steps.size(), 2);
    QCOMPARE(steps.at(0).toMap().value(QStringLiteral("command")).toString(), QStringLiteral("Get-Process"));
    QCOMPARE(steps.at(1).toMap().value(QStringLiteral("command")).toString(), QStringLiteral("Get-Date"));
    QCOMPARE(sessionState->inputs.size(), 3);

    QVERIFY(controller.saveTerminalScriptRecordingAsScript(QStringLiteral("Recorded maintenance"),
                                                           QStringLiteral("Captured from the composer")));
    QCOMPARE(controller.quickCommands().size(), 1);
    const QVariantMap recordedScript = controller.quickCommands().constFirst().toMap();
    QCOMPARE(recordedScript.value(QStringLiteral("name")).toString(), QStringLiteral("Recorded maintenance"));
    const QVariantList recordedSteps = recordedScript.value(QStringLiteral("steps")).toList();
    QCOMPARE(recordedSteps.size(), 2);
    QCOMPARE(recordedSteps.at(0).toMap().value(QStringLiteral("command")).toString(), QStringLiteral("Get-Process"));
    QCOMPARE(recordedSteps.at(1).toMap().value(QStringLiteral("command")).toString(), QStringLiteral("Get-Date"));

    controller.clearTerminalScriptRecording();
    tab = controller.terminalTabs().constFirst().toMap();
    QCOMPARE(tab.value(QStringLiteral("scriptRecordingState")).toString(), QStringLiteral("idle"));
    QVERIFY(tab.value(QStringLiteral("scriptRecordingSteps")).toList().isEmpty());
}

void AppControllerTests::orderlyShutdownStopsAllLocalTabsOnce()
{
    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    const auto sessionState = std::make_shared<FakeLocalSessionState>();
    ztermy::AppController controller(directory.filePath(QStringLiteral("profiles.json")),
                                     directory.filePath(QStringLiteral("known_hosts.json")), [sessionState] {
                                         return std::make_unique<FakeLocalTerminalSession>(sessionState);
                                     });

    QVERIFY(!controller.startLocalTerminal().isEmpty());
    QVERIFY(!controller.startLocalTerminal().isEmpty());
    QCOMPARE(sessionState->starts, 2);

    controller.shutdown();
    QCOMPARE(sessionState->stops, 2);
    QVERIFY(controller.terminalTabs().isEmpty());
    QVERIFY(controller.activeTerminalTabId().isEmpty());
    QVERIFY(controller.transferTasks().isEmpty());

    controller.shutdown();
    QCOMPARE(sessionState->stops, 2);
}

void AppControllerTests::exposesAndDismissesStartupRecoveryNotice()
{
    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    const QString profilesPath = directory.filePath(QStringLiteral("profiles.json"));
    ztermy::ssh::SshProfile first{
        .id = "recoverable-profile",
        .name = "Last known good",
        .host = "192.0.2.44",
        .username = "operator",
        .authentication = ztermy::ssh::SshAuthenticationMethod::PrivateKey,
        .privateKeyPath = "unused-test-key",
    };
    auto second = first;
    second.name = "Damaged generation";
    const std::array firstGeneration{first};
    const std::array secondGeneration{second};
    const ztermy::ssh::SshProfileStore store(profilesPath);
    QVERIFY(store.save(firstGeneration));
    QVERIFY(store.save(secondGeneration));

    QFile primary(profilesPath);
    QVERIFY(primary.open(QIODevice::WriteOnly | QIODevice::Truncate));
    QCOMPARE(primary.write("{truncated"), qint64{10});
    primary.close();

    ztermy::AppController controller(profilesPath);
    QCOMPARE(controller.hostProfiles().size(), 1);
    QCOMPARE(controller.hostProfiles().constFirst().toMap().value(QStringLiteral("name")).toString(),
             QStringLiteral("Last known good"));
    QVERIFY(!controller.startupRecoveryNotice().isEmpty());
    QSignalSpy noticeChanged(&controller, &ztermy::AppController::startupRecoveryNoticeChanged);
    controller.dismissStartupRecoveryNotice();
    QVERIFY(controller.startupRecoveryNotice().isEmpty());
    QCOMPARE(noticeChanged.count(), 1);
}

void AppControllerTests::persistsQuickCommandsAndPerTabWorkbenchState()
{
    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    const QString profilesPath = directory.filePath(QStringLiteral("profiles.json"));

    QString firstId;
    {
        ztermy::AppController controller(profilesPath);
        QSignalSpy changes(&controller, &ztermy::AppController::quickCommandsChanged);
        QVERIFY(controller.quickCommands().isEmpty());
        QVERIFY(controller.saveQuickCommand({}, QStringLiteral("List services"), QStringLiteral("systemctl --failed"),
                                            QStringLiteral("Failed services"), QStringLiteral("posix")));
        QVERIFY(controller.saveQuickCommand({}, QStringLiteral("PowerShell version"),
                                            QStringLiteral("$PSVersionTable.PSVersion"), {},
                                            QStringLiteral("powershell")));
        QCOMPARE(controller.quickCommands().size(), 2);
        firstId = controller.quickCommands().constFirst().toMap().value(QStringLiteral("id")).toString();
        QVERIFY(!firstId.isEmpty());
        QVERIFY(controller.saveQuickCommand(firstId, QStringLiteral("List failed services"),
                                            QStringLiteral("systemctl --failed\r\n"), QStringLiteral("Updated"),
                                            QStringLiteral("posix")));
        QCOMPARE(controller.quickCommands().constFirst().toMap().value(QStringLiteral("command")).toString(),
                 QStringLiteral("systemctl --failed\n"));
        QVERIFY(controller.moveQuickCommand(firstId, 1));
        QCOMPARE(controller.quickCommands().constLast().toMap().value(QStringLiteral("id")).toString(), firstId);
        QVERIFY(changes.count() >= 4);

        QVERIFY(!controller.saveQuickCommand({}, QStringLiteral("Unsafe"), QStringLiteral("echo\x1b[2J"), {},
                                             QStringLiteral("any")));
        QVERIFY(!controller.quickCommandOperationError().isEmpty());
    }

    ztermy::AppController reloaded(profilesPath);
    QCOMPARE(reloaded.quickCommands().size(), 2);
    QCOMPARE(reloaded.quickCommands().constLast().toMap().value(QStringLiteral("id")).toString(), firstId);
    QVERIFY(reloaded.deleteQuickCommand(firstId));
    QCOMPARE(reloaded.quickCommands().size(), 1);
}

void AppControllerTests::persistsAiQuickMessages()
{
    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    const QString profilesPath = directory.filePath(QStringLiteral("profiles.json"));

    QString firstId;
    {
        ztermy::AppController controller(profilesPath);
        QSignalSpy changes(&controller, &ztermy::AppController::aiQuickMessagesChanged);
        QVERIFY(controller.aiQuickMessages().isEmpty());
        QVERIFY(controller.saveAiQuickMessage({}, QStringLiteral("Service status"), QStringLiteral(" Service Status "),
                                              QStringLiteral("Inspect failed services and summarize causes."),
                                              QStringLiteral("Diagnose service failures")));
        QCOMPARE(controller.aiQuickMessages().size(), 1);
        const QVariantMap first = controller.aiQuickMessages().constFirst().toMap();
        QCOMPARE(first.value(QStringLiteral("slug")).toString(), QStringLiteral("service-status"));
        firstId = first.value(QStringLiteral("id")).toString();
        QVERIFY(!firstId.isEmpty());
        QVERIFY(!controller.saveAiQuickMessage({}, QStringLiteral("Reserved"), QStringLiteral("new"),
                                               QStringLiteral("Reserved prompt"), {}));
        QVERIFY(!controller.aiQuickMessageError().isEmpty());
        QVERIFY(!controller.saveAiQuickMessage({}, QStringLiteral("Duplicate"), QStringLiteral("service-status"),
                                               QStringLiteral("Duplicate prompt"), {}));
        QVERIFY(controller.saveAiQuickMessage(firstId, QStringLiteral("Service health"),
                                              QStringLiteral("service-health"),
                                              QStringLiteral("Inspect service health.\r\nExplain failures."), {}));
        QCOMPARE(controller.aiQuickMessages().constFirst().toMap().value(QStringLiteral("content")).toString(),
                 QStringLiteral("Inspect service health.\nExplain failures."));
        QVERIFY(changes.count() >= 3);
    }

    ztermy::AppController reloaded(profilesPath);
    QCOMPARE(reloaded.aiQuickMessages().size(), 1);
    QCOMPARE(reloaded.aiQuickMessages().constFirst().toMap().value(QStringLiteral("slug")).toString(),
             QStringLiteral("service-health"));
    QVERIFY(reloaded.deleteAiQuickMessage(firstId));
    QVERIFY(reloaded.aiQuickMessages().isEmpty());
}

void AppControllerTests::scansAndExposesAiUserSkills()
{
    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    const QString profilesPath = directory.filePath(QStringLiteral("profiles.json"));
    const QString skillDirectory = directory.filePath(QStringLiteral("Skills/service-diagnostics"));
    QVERIFY(QDir().mkpath(skillDirectory));
    QFile skill(QDir(skillDirectory).filePath(QStringLiteral("SKILL.md")));
    QVERIFY(skill.open(QIODevice::WriteOnly));
    const QByteArray contents = QByteArrayLiteral(
        "---\nname: service-diagnostics\ndescription: Diagnose service failures.\n---\nInspect status and logs.\n");
    QCOMPARE(skill.write(contents), contents.size());
    skill.close();

    ztermy::AppController controller(profilesPath);
    QCOMPARE(controller.aiUserSkillsState(), QStringLiteral("idle"));
    QCOMPARE(controller.aiUserSkillsPath(), QDir::toNativeSeparators(directory.filePath(QStringLiteral("Skills"))));
    QSignalSpy changes(&controller, &ztermy::AppController::aiUserSkillsChanged);
    controller.ensureAiUserSkillsLoaded();
    QTRY_COMPARE_WITH_TIMEOUT(controller.aiUserSkillsState(), QStringLiteral("ready"), 5000);
    QVERIFY(changes.count() >= 2);
    QCOMPARE(controller.aiUserSkills().size(), 1);
    const QVariantMap exposed = controller.aiUserSkills().constFirst().toMap();
    QCOMPARE(exposed.value(QStringLiteral("id")).toString(), QStringLiteral("service-diagnostics"));
    QVERIFY(exposed.value(QStringLiteral("ready")).toBool());
    QVERIFY(exposed.value(QStringLiteral("warnings")).toStringList().isEmpty());
}

void AppControllerTests::importsAndExportsScriptLibraryWithoutOverwritingIds()
{
    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    const QString sourceProfiles = directory.filePath(QStringLiteral("source/profiles.json"));
    const QString targetProfiles = directory.filePath(QStringLiteral("target/profiles.json"));
    const QString libraryPath = directory.filePath(QStringLiteral("library.json"));
    const QString libraryUrl = QUrl::fromLocalFile(libraryPath).toString();

    ztermy::AppController source(sourceProfiles);
    QVERIFY(source.saveQuickCommand({}, QStringLiteral("Disk usage"), QStringLiteral("df -h"),
                                    QStringLiteral("Show mounted filesystems"), QStringLiteral("posix")));
    QVERIFY(source.saveQuickCommand({}, QStringLiteral("Processes"), QStringLiteral("Get-Process"), {},
                                    QStringLiteral("powershell")));
    QVERIFY(source.exportQuickCommands(libraryUrl));

    QVERIFY(source.importQuickCommands(libraryUrl));
    QCOMPARE(source.quickCommands().size(), 4);
    QSet<QString> sourceIds;
    for (const QVariant &value : source.quickCommands())
    {
        sourceIds.insert(value.toMap().value(QStringLiteral("id")).toString());
    }
    QCOMPARE(sourceIds.size(), 4);

    ztermy::AppController target(targetProfiles);
    QVERIFY(target.importQuickCommands(libraryUrl));
    QCOMPARE(target.quickCommands().size(), 2);
    QCOMPARE(target.quickCommands().constFirst().toMap().value(QStringLiteral("name")).toString(),
             QStringLiteral("Disk usage"));
    QVERIFY(target.quickCommandOperationError().isEmpty());
}

void AppControllerTests::rendersAndRunsScriptAgainstFixedTerminal()
{
    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    QList<std::shared_ptr<FakeLocalSessionState>> sessions;
    ztermy::AppController controller(directory.filePath(QStringLiteral("profiles.json")),
                                     directory.filePath(QStringLiteral("known_hosts.json")),
                                     directory.filePath(QStringLiteral("settings.json")), [&sessions] {
                                         auto state = std::make_shared<FakeLocalSessionState>();
                                         sessions.append(state);
                                         return std::make_unique<FakeLocalTerminalSession>(std::move(state));
                                     });

    QVERIFY(!controller.startLocalTerminal().isEmpty());
    const QString firstSessionId =
        controller.terminalTabs().constFirst().toMap().value(QStringLiteral("sessionId")).toString();
    QVERIFY(!controller.startLocalTerminal().isEmpty());
    QCOMPARE(sessions.size(), 2);

    const QVariantMap script{
        {QStringLiteral("name"), QStringLiteral("Readiness gate")},
        {QStringLiteral("description"), QStringLiteral("Waits for output before continuing")},
        {QStringLiteral("shell"), QStringLiteral("any")},
        {QStringLiteral("variables"), QVariantList{QVariantMap{{QStringLiteral("name"), QStringLiteral("target")},
                                                               {QStringLiteral("label"), QStringLiteral("Target")},
                                                               {QStringLiteral("type"), QStringLiteral("text")},
                                                               {QStringLiteral("defaultValue"), QString{}},
                                                               {QStringLiteral("choices"), QVariantList{}},
                                                               {QStringLiteral("required"), true}}}},
        {QStringLiteral("steps"),
         QVariantList{
             QVariantMap{{QStringLiteral("command"), QStringLiteral("echo ${target}")},
                         {QStringLiteral("continuation"), QStringLiteral("literal-output")},
                         {QStringLiteral("outputMarker"), QStringLiteral("READY:${target}")},
                         {QStringLiteral("timeoutMs"), 5000}},
             QVariantMap{{QStringLiteral("command"), QStringLiteral("echo done")},
                         {QStringLiteral("continuation"), QStringLiteral("immediate")},
                         {QStringLiteral("outputMarker"), QString{}},
                         {QStringLiteral("timeoutMs"), 30000}},
         }},
    };
    QVERIFY(controller.saveScript(script));
    const QVariantMap saved = controller.quickCommands().constFirst().toMap();
    const QString scriptId = saved.value(QStringLiteral("id")).toString();
    QVERIFY(!scriptId.isEmpty());
    QVERIFY(!controller.renderScript(scriptId, {}).value(QStringLiteral("ok")).toBool());
    const QVariantMap variables{{QStringLiteral("target"), QStringLiteral("ztermy")}};
    const QVariantMap preview = controller.renderScript(scriptId, variables);
    QVERIFY(preview.value(QStringLiteral("ok")).toBool());
    QCOMPARE(preview.value(QStringLiteral("steps")).toList().size(), 2);
    QVERIFY(!controller.runScript(scriptId, variables, QStringLiteral("missing-session")));

    QVERIFY(controller.runScript(scriptId, variables, firstSessionId));
    QCOMPARE(sessions.at(0)->inputs, QList<QByteArray>{QByteArray("echo ztermy\r")});
    QVERIFY(sessions.at(1)->inputs.isEmpty());
    const auto firstTab = [&controller, &firstSessionId] {
        const QVariantList tabs = controller.terminalTabs();
        const auto found = std::ranges::find(tabs, firstSessionId, [](const QVariant &value) {
            return value.toMap().value(QStringLiteral("sessionId")).toString();
        });
        return found == tabs.end() ? QVariantMap{} : found->toMap();
    };
    QCOMPARE(firstTab().value(QStringLiteral("scriptExecutionState")).toString(), QStringLiteral("waiting-output"));
    QVERIFY(!controller.runScript(scriptId, variables, firstSessionId));
    QVERIFY(sessions.at(0)->outputSink != nullptr);
    const QByteArray prefix("REA");
    sessions.at(0)->outputSink->append(std::span<const std::byte>(
        reinterpret_cast<const std::byte *>(prefix.constData()), static_cast<std::size_t>(prefix.size())));
    const QByteArray suffix("DY:ztermy");
    sessions.at(0)->outputSink->append(std::span<const std::byte>(
        reinterpret_cast<const std::byte *>(suffix.constData()), static_cast<std::size_t>(suffix.size())));
    QTRY_COMPARE(sessions.at(0)->inputs.size(), 2);
    QCOMPARE(sessions.at(0)->inputs.constLast(), QByteArray("echo done\r"));
    QCOMPARE(firstTab().value(QStringLiteral("scriptExecutionState")).toString(), QStringLiteral("completed"));

    QVERIFY(controller.runScript(scriptId, variables, firstSessionId));
    QVERIFY(controller.cancelScript(firstSessionId));
    QCOMPARE(firstTab().value(QStringLiteral("scriptExecutionState")).toString(), QStringLiteral("cancelled"));
    QVERIFY(!controller.cancelScript(firstSessionId));
}

void AppControllerTests::reconnectsSavedKeyProfileOnRealHost()
{
    if (qEnvironmentVariable("ZTERMY_TEST_SSH_RECONNECT_INTERACTIVE") != QStringLiteral("1"))
    {
        QSKIP("Set ZTERMY_TEST_SSH_RECONNECT_INTERACTIVE=1 to run the real-host reconnect gate.");
    }
    const QString host = qEnvironmentVariable("ZTERMY_TEST_SSH_HOST");
    const QString username = qEnvironmentVariable("ZTERMY_TEST_SSH_USERNAME");
    const QString keyPath = qEnvironmentVariable("ZTERMY_TEST_SSH_KEY_PATH");
    const QString expectedFingerprint = qEnvironmentVariable("ZTERMY_TEST_SSH_EXPECTED_FINGERPRINT");
    QVERIFY(!host.isEmpty());
    QVERIFY(!username.isEmpty());
    QVERIFY(!keyPath.isEmpty());
    QVERIFY(!expectedFingerprint.isEmpty());

    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    ztermy::AppController controller(directory.filePath(QStringLiteral("profiles.json")));
    const QVariantMap options{
        {QStringLiteral("terminalType"), QStringLiteral("xterm-256color")},
        {QStringLiteral("keepaliveIntervalSeconds"), 0},
        {QStringLiteral("keepaliveFailureThreshold"), 3},
        {QStringLiteral("startupCommand"), QStringLiteral("exit")},
        {QStringLiteral("startupCommandMode"), QStringLiteral("paste")},
        {QStringLiteral("startupLineDelayMilliseconds"), 100},
        {QStringLiteral("environment"), QVariantList{}},
        {QStringLiteral("reconnectPolicy"), QStringLiteral("transport-failure")},
        {QStringLiteral("reconnectMaximumAttempts"), 2},
        {QStringLiteral("reconnectInitialBackoffMilliseconds"), 250},
    };
    QVERIFY(controller.saveHostProfileWithCredential({}, QStringLiteral("Reconnect gate"), host, 22, username,
                                                     QStringLiteral("private-key"), keyPath, false, {}, {}, false,
                                                     options));
    const QString profileId = controller.hostProfiles().constFirst().toMap().value(QStringLiteral("id")).toString();
    QVERIFY(controller.connectHostProfile(profileId, {}));

    bool fingerprintMismatch = false;
    const auto reconnectBudgetExhausted = [&] {
        if (controller.hostKeyPromptVisible())
        {
            if (controller.hostKeyFingerprint() != expectedFingerprint)
            {
                fingerprintMismatch = true;
                controller.rejectHostKey();
                return true;
            }
            controller.acceptHostKey(false);
        }
        const QVariantList tabs = controller.terminalTabs();
        if (tabs.isEmpty())
        {
            return false;
        }
        const QVariantMap tab = tabs.constFirst().toMap();
        return tab.value(QStringLiteral("reconnectAttempt")).toInt() == 2
               && !tab.value(QStringLiteral("reconnecting")).toBool()
               && (tab.value(QStringLiteral("failed")).toBool() || tab.value(QStringLiteral("remoteClosed")).toBool());
    };
    QTRY_VERIFY_WITH_TIMEOUT(reconnectBudgetExhausted(), 20'000);
    QVERIFY(!fingerprintMismatch);
}

void AppControllerTests::closesMultipleWorkspacesWithReentrantObservers()
{
    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    auto state = std::make_shared<FakeLocalSessionState>();
    ztermy::AppController controller(directory.filePath(QStringLiteral("profiles.json")),
                                     directory.filePath(QStringLiteral("known_hosts.json")), [state] {
                                         return std::make_unique<FakeLocalTerminalSession>(state);
                                     });
    QObject::connect(&controller, &ztermy::AppController::terminalTabsChanged, &controller, [&controller] {
        for (const auto &entry : controller.terminalTabs())
            QVERIFY(!entry.toMap().value(QStringLiteral("id")).toString().isEmpty());
        static_cast<void>(controller.activeTerminalWorkspace());
        static_cast<void>(controller.terminalHistory());
    });
    QStringList ids;
    for (int index = 0; index < 8; ++index)
    {
        ids.append(controller.startLocalTerminal());
        QVERIFY(!ids.back().isEmpty());
        QVERIFY(controller.splitActiveTerminal(QStringLiteral("horizontal"), true));
    }
    for (const QString &id : ids)
        QVERIFY(controller.closeTerminalTab(id));
    QVERIFY(controller.terminalTabs().isEmpty());
    QCOMPARE(state->starts, 16);
    QCOMPARE(state->stops, 16);
    QTest::qWait(40);
    controller.shutdown();
    QCOMPARE(state->stops, 16);
}

void AppControllerTests::launchRequestsDetachLocalAndQueueCredentialPrompts()
{
    QTemporaryDir directory;
    const auto state = std::make_shared<FakeLocalSessionState>();
    ztermy::AppController controller(directory.filePath(QStringLiteral("profiles.json")),
                                     directory.filePath(QStringLiteral("known_hosts.json")),
                                     directory.filePath(QStringLiteral("settings.json")), [state] {
                                         return std::make_unique<FakeLocalTerminalSession>(state);
                                     });
    QSignalSpy opened(&controller, &ztermy::AppController::launchOpened);
    QSignalSpy prompts(&controller, &ztermy::AppController::launchAuthenticationRequested);
    const auto local = ztermy::config::ApplicationLaunchRequest::fromArguments(
        {QStringLiteral("ztermy"), QStringLiteral("--open-directory"), directory.path(),
         QStringLiteral("--local-shell=commandPrompt"), QStringLiteral("--window=detached")});
    QVERIFY(local);
    QVERIFY(controller.openLaunchRequest(*local));
    QCOMPARE(opened.count(), 1);
    QCOMPARE(opened.first().at(1).toBool(), true);
    QVERIFY(controller.activeTerminalWorkspace().value(QStringLiteral("windowId")) != QStringLiteral("main"));
    QCOMPARE(state->launchSpecs.back().id, QStringLiteral("commandPrompt"));
    QCOMPARE(state->launchSpecs.back().workingDirectory, directory.path());
    const auto ssh = ztermy::config::ApplicationLaunchRequest::fromArguments(
        {QStringLiteral("ztermy"), QStringLiteral("--ssh=user@127.0.0.1:1")});
    QVERIFY(ssh);
    QVERIFY(controller.openLaunchRequest(*ssh));
    QVERIFY(controller.openLaunchRequest(*ssh));
    QTRY_COMPARE(prompts.count(), 1);
    QCOMPARE(controller.terminalTabs().size(), 1); // No throwaway session before authentication.
    QVERIFY(controller.completeLaunchAuthentication({}, {}, true));
    QTRY_COMPARE(prompts.count(), 2);
    QVERIFY(controller.completeLaunchAuthentication({}, {}, true));
    QVERIFY(controller.hostProfiles().isEmpty());
    QVERIFY(!controller.completeLaunchAuthentication({}, {}, true));
}

void AppControllerTests::credentialFileLaunchRejectsMalformedAndMissingFiles()
{
    QTemporaryDir directory;
    ztermy::AppController controller(directory.filePath(QStringLiteral("profiles.json")));
    QSignalSpy failures(&controller, &ztermy::AppController::launchFailed);
    QSignalSpy prompts(&controller, &ztermy::AppController::launchAuthenticationRequested);
    for (const auto &bytes :
         {QByteArray{}, QByteArrayLiteral("first\nsecond"), QByteArray(4097, 'x'), QByteArray("a\0b", 3)})
    {
        QFile file(directory.filePath(QStringLiteral("credential.txt")));
        QVERIFY(file.open(QIODevice::WriteOnly));
        QCOMPARE(file.write(bytes), bytes.size());
        file.close();
        const auto request = ztermy::config::ApplicationLaunchRequest::fromArguments(
            {QStringLiteral("ztermy"), QStringLiteral("--ssh=user@127.0.0.1:1"), QStringLiteral("--password-file"),
             file.fileName()});
        QVERIFY(request);
        const auto before = failures.count();
        QVERIFY(controller.openLaunchRequest(*request));
        QTRY_COMPARE(failures.count(), before + 1);
    }
    const auto missing = ztermy::config::ApplicationLaunchRequest::fromArguments(
        {QStringLiteral("ztermy"), QStringLiteral("--ssh=user@127.0.0.1:1"), QStringLiteral("--password-file"),
         directory.filePath(QStringLiteral("missing.txt"))});
    QVERIFY(missing);
    QVERIFY(controller.openLaunchRequest(*missing));
    QTRY_COMPARE(failures.count(), 5);
    QCOMPARE(prompts.count(), 0);
    QVERIFY(controller.terminalTabs().isEmpty());
    QVERIFY(controller.hostProfiles().isEmpty());
}

QTEST_GUILESS_MAIN(AppControllerTests)

#include "app_controller_tests.moc"
