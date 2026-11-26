#include "application/AppController.h"
#include "application/sftp/SftpBrowsePane.h"
#include "application/sftp/SftpSession.h"
#include "application/workbench/LocalFileBrowserController.h"
#include "application/workbench/RemoteShellHistoryReader.h"

#include "core/security/SensitiveByteArray.h"

#include <QByteArray>
#include <QDir>
#include <QFile>
#include <QSignalSpy>
#include <QTemporaryDir>
#include <QtTest/QTest>

#include <algorithm>
#include <atomic>
#include <condition_variable>
#include <map>
#include <memory>
#include <mutex>
#include <string>
#include <vector>

namespace
{

struct FakeState final
{
    std::mutex mutex;
    std::condition_variable_any available;
    std::atomic_bool slowListEntered = false;
    std::atomic_bool releaseSlowList = false;
    std::atomic_bool slowReadEntered = false;
    std::vector<std::string> listed;
    std::vector<std::string> created;
    std::vector<std::string> createdFiles;
    std::vector<std::pair<std::string, std::string>> renamed;
    std::vector<std::pair<std::string, bool>> removed;
    std::string openedPath;
    std::string fileContents = "hello world";
    std::map<std::string, std::string> historyFiles;
    std::vector<std::string> openedFiles;
    std::size_t readOffset = 0;
};

class FakeSftpClient final : public ztermy::sftp::SftpClient
{
public:
    explicit FakeSftpClient(std::shared_ptr<FakeState> state) : m_state(std::move(state)) {}

    std::expected<std::string, ztermy::ssh::SshTransportError> canonicalizePath(const std::string_view remotePath,
                                                                                const std::stop_token &) override
    {
        return remotePath == "." ? std::string("/home/tester") : std::string(remotePath);
    }

    std::expected<std::vector<ztermy::sftp::DirectoryEntry>, ztermy::ssh::SshTransportError>
    listDirectory(const std::string_view remotePath, const std::stop_token &stopToken) override
    {
        {
            std::scoped_lock lock(m_state->mutex);
            m_state->listed.emplace_back(remotePath);
        }
        if (remotePath == "/slow")
        {
            m_state->slowListEntered.store(true);
            m_state->available.notify_all();
            std::unique_lock lock(m_state->mutex);
            if (!m_state->available.wait(lock, stopToken, [this] {
                    return m_state->releaseSlowList.load();
                }))
            {
                return std::unexpected(ztermy::ssh::SshTransportError{
                    .kind = ztermy::ssh::SshTransportErrorKind::Cancelled,
                });
            }
        }
        return std::vector<ztermy::sftp::DirectoryEntry>{ztermy::sftp::DirectoryEntry{
            .name = "entry",
            .remotePath = std::string(remotePath) + "/entry",
            .type = ztermy::sftp::EntryType::RegularFile,
            .size = 42,
        }};
    }

    std::expected<std::optional<ztermy::sftp::DirectoryEntry>, ztermy::ssh::SshTransportError>
    statEntry(const std::string_view remotePath, const std::stop_token &) override
    {
        return std::optional<ztermy::sftp::DirectoryEntry>{
            ztermy::sftp::DirectoryEntry{.name = "file",
                                         .remotePath = std::string(remotePath),
                                         .type = remotePath == "/link" ? ztermy::sftp::EntryType::SymbolicLink
                                                                       : ztermy::sftp::EntryType::RegularFile,
                                         .size = static_cast<std::uint64_t>(m_state->fileContents.size())}};
    }

    std::expected<void, ztermy::ssh::SshTransportError> createDirectory(const std::string_view remotePath,
                                                                        const std::stop_token &) override
    {
        std::scoped_lock lock(m_state->mutex);
        m_state->created.emplace_back(remotePath);
        return {};
    }

    std::expected<void, ztermy::ssh::SshTransportError> renameEntry(const std::string_view sourcePath,
                                                                    const std::string_view destinationPath, const bool,
                                                                    const std::stop_token &) override
    {
        std::scoped_lock lock(m_state->mutex);
        m_state->renamed.emplace_back(sourcePath, destinationPath);
        return {};
    }

    std::expected<void, ztermy::ssh::SshTransportError>
    removeEntry(const std::string_view remotePath, const bool directory, const std::stop_token &) override
    {
        std::scoped_lock lock(m_state->mutex);
        m_state->removed.emplace_back(remotePath, directory);
        return {};
    }

    std::expected<void, ztermy::ssh::SshTransportError> openFileForRead(const std::string_view remotePath,
                                                                        const std::stop_token &) override
    {
        std::scoped_lock lock(m_state->mutex);
        m_state->openedPath = remotePath;
        m_state->openedFiles.emplace_back(remotePath);
        if (!m_state->historyFiles.empty())
        {
            const auto file = m_state->historyFiles.find(std::string(remotePath));
            if (file == m_state->historyFiles.end())
                return std::unexpected(
                    ztermy::ssh::SshTransportError{.kind = ztermy::ssh::SshTransportErrorKind::InvalidState});
            m_state->fileContents = file->second;
        }
        m_state->readOffset = 0;
        return {};
    }

    std::expected<void, ztermy::ssh::SshTransportError> openFileForWrite(const std::string_view remotePath, const bool,
                                                                         const std::stop_token &) override
    {
        std::scoped_lock lock(m_state->mutex);
        m_state->createdFiles.emplace_back(remotePath);
        return {};
    }

    std::expected<std::size_t, ztermy::ssh::SshTransportError> readFile(const std::span<char> output,
                                                                        const std::stop_token &stopToken) override
    {
        if (m_state->openedPath == "/slow-file")
        {
            m_state->slowReadEntered.store(true);
            m_state->available.notify_all();
            std::unique_lock lock(m_state->mutex);
            if (!m_state->available.wait(lock, stopToken, [] {
                    return false;
                }))
            {
                return std::unexpected(
                    ztermy::ssh::SshTransportError{.kind = ztermy::ssh::SshTransportErrorKind::Cancelled});
            }
        }
        std::scoped_lock lock(m_state->mutex);
        const std::size_t remaining = m_state->fileContents.size() - m_state->readOffset;
        const std::size_t count = std::min(output.size(), remaining);
        std::ranges::copy_n(m_state->fileContents.data() + m_state->readOffset, static_cast<std::ptrdiff_t>(count),
                            output.data());
        m_state->readOffset += count;
        return count;
    }

    std::expected<void, ztermy::ssh::SshTransportError> writeFile(const std::span<const char>,
                                                                  const std::stop_token &) override
    {
        return std::unexpected(
            ztermy::ssh::SshTransportError{.kind = ztermy::ssh::SshTransportErrorKind::InvalidState});
    }

    std::expected<void, ztermy::ssh::SshTransportError> closeFile(const std::stop_token &) override { return {}; }

private:
    std::shared_ptr<FakeState> m_state;
};

ztermy::ssh::SshConnectionRequest validRequest()
{
    return ztermy::ssh::SshConnectionRequest{
        .host = QStringLiteral("example.test"),
        .port = 22,
        .username = QStringLiteral("tester"),
        .authentication = ztermy::ssh::SshAuthenticationMethod::Password,
        .secret = ztermy::security::SensitiveByteArray(QByteArray("secret")),
        .knownHostsPath = QStringLiteral("known_hosts"),
    };
}

ztermy::sftp::SftpClientFactory fakeFactory(const std::shared_ptr<FakeState> &state)
{
    return [state](ztermy::ssh::SshConnectionRequest &request, const ztermy::ssh::SshConnectionCallbacks &,
                   const std::stop_token &)
               -> std::expected<std::unique_ptr<ztermy::sftp::SftpClient>, ztermy::ssh::SshBootstrapError> {
        request.secret.clear();
        return std::unique_ptr<ztermy::sftp::SftpClient>(std::make_unique<FakeSftpClient>(state));
    };
}

class SftpSessionTests final : public QObject
{
    Q_OBJECT

private slots:
    void initTestCase();
    void readsRemoteHistoryWithoutCommandsOrWrites();
    void rejectsInvalidConnectionRequests();
    void suppressesStaleDirectoryResults();
    void deliversIndependentTreeDirectoryResults();
    void serializesMutatingOperations();
    void stopsOutstandingDirectoryRequestsWithoutBlockingCaller();
    void survivesRepeatedStartAndDeferredStop();
    void boundsBackgroundTreeRequestsAndPrioritizesMutations();
    void dropsStaleTreeBacklogWhenRootGenerationChanges();
    void rejectsCommandsAfterStopBegins();
    void readsBoundedRegularFilesAndRejectsSymlinks();
    void cancelsActiveFileReads();
    void independentBrowsePanesOwnNavigationAndTrust();
    void workspaceTransfersUseThePaneAndDirectorySelectedAtEnqueue();
    void workspaceLocalCopyKeepsTheDestinationAfterPaneNavigation();
    void workspaceRemoteCopyKeepsBothEndpointsAndPaths();
    void independentPaneMutationsStayInTheCurrentDirectory();
    void independentPanePresentationSurvivesRefreshWithoutAffectingAnotherPane();
    void previewsBoundedUtf8WithoutConsumingOtherReads();
};

void SftpSessionTests::independentPaneMutationsStayInTheCurrentDirectory()
{
    using Pane = ztermy::sftp::SftpBrowsePane;
    const auto state = std::make_shared<FakeState>();
    Pane pane(fakeFactory(state));
    QVERIFY(pane.open(validRequest(), QStringLiteral("/fixture")));
    QTRY_COMPARE(pane.state(), Pane::State::Ready);
    QVERIFY(!pane.createEntry(QStringLiteral("../elsewhere"), true));
    QVERIFY(!pane.renameEntry(QStringLiteral("/elsewhere/entry"), QStringLiteral("renamed")));
    QVERIFY(!pane.removeEntry(QStringLiteral("/fixture/.."), true));
    QVERIFY(!pane.removeEntry(QStringLiteral("/elsewhere/entry"), false));
    QVERIFY(pane.createEntry(QStringLiteral("目录 space"), true));
    QVERIFY(pane.mutationPending());
    QVERIFY(!pane.createEntry(QStringLiteral("concurrent"), false));
    QTRY_VERIFY(pane.state() == Pane::State::Ready && !pane.mutationPending());
    QVERIFY(pane.createEntry(QStringLiteral("new.txt"), false));
    QTRY_VERIFY(pane.state() == Pane::State::Ready && !pane.mutationPending());
    QVERIFY(pane.renameEntry(QStringLiteral("/fixture/entry"), QStringLiteral("renamed")));
    QTRY_VERIFY(pane.state() == Pane::State::Ready && !pane.mutationPending());
    QVERIFY(pane.removeEntry(QStringLiteral("/fixture/renamed"), false));
    QTRY_VERIFY(pane.state() == Pane::State::Ready && !pane.mutationPending());
    QVERIFY(!pane.mutationFailed());
    QVERIFY(!pane.directoryModel()->canGoBack());
    std::scoped_lock lock(state->mutex);
    QCOMPARE(state->created, (std::vector<std::string>{"/fixture/目录 space"}));
    QCOMPARE(state->createdFiles, (std::vector<std::string>{"/fixture/new.txt"}));
    QCOMPARE(state->renamed,
             (std::vector<std::pair<std::string, std::string>>{{"/fixture/entry", "/fixture/renamed"}}));
    QCOMPARE(state->removed, (std::vector<std::pair<std::string, bool>>{{"/fixture/renamed", false}}));
}

void SftpSessionTests::independentPanePresentationSurvivesRefreshWithoutAffectingAnotherPane()
{
    using Pane = ztermy::sftp::SftpBrowsePane;
    Pane left(fakeFactory(std::make_shared<FakeState>()));
    Pane right(fakeFactory(std::make_shared<FakeState>()));
    QVERIFY(left.open(validRequest(), QStringLiteral("/fixture")));
    QVERIFY(right.open(validRequest(), QStringLiteral("/fixture")));
    QTRY_COMPARE(left.state(), Pane::State::Ready);
    QTRY_COMPARE(right.state(), Pane::State::Ready);

    left.directoryModel()->setFilterText(QStringLiteral("not-the-entry"));
    left.directoryModel()->setShowHidden(true);
    left.directoryModel()->setSortColumn(QStringLiteral("modified"));
    left.directoryModel()->setSortAscending(false);
    left.navigate(left.path());
    QTRY_COMPARE(left.state(), Pane::State::Ready);
    QCOMPARE(left.directoryModel()->filterText(), QStringLiteral("not-the-entry"));
    QVERIFY(left.directoryModel()->showHidden());
    QCOMPARE(left.directoryModel()->sortColumn(), QStringLiteral("modified"));
    QVERIFY(!left.directoryModel()->sortAscending());
    QVERIFY(!left.directoryModel()->canGoBack());

    QVERIFY(right.directoryModel()->filterText().isEmpty());
    QVERIFY(!right.directoryModel()->showHidden());
    QCOMPARE(right.directoryModel()->sortColumn(), QStringLiteral("name"));
    QVERIFY(right.directoryModel()->sortAscending());
}

void SftpSessionTests::previewsBoundedUtf8WithoutConsumingOtherReads()
{
    using Pane = ztermy::sftp::SftpBrowsePane;
    const auto state = std::make_shared<FakeState>();
    const std::string prefix(64 * 1024 - 1, 'x');
    state->historyFiles = {{"/fixture/text", "<b>文本</b>"},
                           {"/fixture/binary", std::string("x\0y", 3)},
                           {"/fixture/incomplete", "\xE6"},
                           {"/fixture/large", prefix + "文"}};
    Pane pane(fakeFactory(state));
    QVERIFY(pane.open(validRequest(), QStringLiteral("/fixture")));
    QTRY_COMPARE(pane.state(), Pane::State::Ready);
    auto *session = pane.previewSession();
    using ztermy::sftp::SftpSession;
    QSignalSpy ready(session, &SftpSession::previewReady);
    QSignalSpy failed(session, &SftpSession::previewFailed);
    QSignalSpy raw(session, &SftpSession::fileReadReady);
    QVERIFY(session->requestPreview(QStringLiteral("/fixture/text")));
    session->cancelPreview();
    const auto rawId = SftpSession::nextFileReadRequestId();
    session->requestReadFile(rawId, 7, QStringLiteral("/fixture/text"), 32);
    QVERIFY(session->requestPreview(QStringLiteral("/fixture/large")));
    QTRY_COMPARE(ready.size(), 1);
    QCOMPARE(ready.takeFirst(), (QVariantList{QString::fromStdString(prefix), true}));
    QVERIFY(!raw.isEmpty());
    QCOMPARE(raw.last().at(0).toULongLong(), rawId);
    QCOMPARE(raw.last().at(1).toULongLong(), 7U);
    QVERIFY(session->requestPreview(QStringLiteral("/fixture/binary")));
    QTRY_COMPARE(failed.size(), 1);
    QVERIFY(session->requestPreview(QStringLiteral("/fixture/incomplete")));
    QTRY_COMPARE(failed.size(), 2);
    QVERIFY(session->requestPreview(QStringLiteral("/fixture/text")));
    QTRY_COMPARE(ready.size(), 1);
    QCOMPARE(ready.takeFirst(), (QVariantList{QStringLiteral("<b>文本</b>"), false}));
}

void SftpSessionTests::workspaceTransfersUseThePaneAndDirectorySelectedAtEnqueue()
{
    using Pane = ztermy::sftp::SftpBrowsePane;
    QTemporaryDir fixture;
    QVERIFY(fixture.isValid());
    ztermy::AppController controller(fixture.filePath(QStringLiteral("hosts.json")));
    QObject owner;
    auto *uploadFrom =
        qobject_cast<ztermy::workbench::LocalFileBrowserController *>(controller.createSftpLocalPane(&owner));
    auto *downloadTo =
        qobject_cast<ztermy::workbench::LocalFileBrowserController *>(controller.createSftpLocalPane(&owner));
    QVERIFY(uploadFrom && downloadTo && uploadFrom != downloadTo);
    const QString localSource = fixture.filePath(QStringLiteral("source"));
    const QString localDestination = fixture.filePath(QStringLiteral("destination"));
    const QString uploadRoot = fixture.filePath(QStringLiteral("source/entry"));
    QVERIFY(QDir().mkpath(uploadRoot));
    QVERIFY(QDir().mkpath(localDestination));
    uploadFrom->navigate(localSource);
    downloadTo->navigate(localDestination);
    QTRY_VERIFY(!uploadFrom->busy() && !downloadTo->busy());
    QCOMPARE(uploadFrom->path(), localSource);
    QCOMPARE(downloadTo->path(), localDestination);
    const auto terminalTabs = controller.terminalTabs();

    Pane pane(fakeFactory(std::make_shared<FakeState>()), &controller);
    pane.bindTransferEndpoint(
        {.profileId = QStringLiteral("workspace-endpoint"),
         .requestProvider =
             []() -> std::expected<ztermy::ssh::SshConnectionRequest, ztermy::sftp::TransferCredentialError> {
             return std::unexpected(ztermy::sftp::TransferCredentialError::Unavailable);
         }});
    QVERIFY(pane.open(validRequest(), QStringLiteral("/initial")));
    QTRY_COMPARE(pane.state(), Pane::State::Ready);
    QCOMPARE(pane.directoryModel()->rowCount(), 2);
    QVERIFY(pane.directoryModel()->setSelected(1, true));
    QVERIFY(!controller.enqueueSftpWorkspaceTransfer(&pane, downloadTo, {uploadRoot}));
    QVERIFY(controller.enqueueSftpWorkspaceTransfer(&pane, downloadTo, {}));
    QVERIFY(controller.enqueueSftpWorkspaceTransfer(&pane, uploadFrom, {uploadRoot}));
    uploadFrom->navigate(fixture.path());
    downloadTo->navigate(fixture.path());
    pane.navigate(QStringLiteral("/changed"));
    QTRY_COMPARE(pane.path(), QStringLiteral("/changed"));
    QTRY_COMPARE(controller.transferBatches().size(), 2);

    const QVariantMap download = controller.transferBatches().at(0).toMap();
    QCOMPARE(download.value(QStringLiteral("endpointId")).toString(), QStringLiteral("workspace-endpoint"));
    QCOMPARE(download.value(QStringLiteral("destinationRoot")).toString(), localDestination);
    QCOMPARE(download.value(QStringLiteral("sourceRoots")).toStringList(),
             QStringList{QStringLiteral("/initial/entry")});
    const QVariantMap upload = controller.transferBatches().at(1).toMap();
    QCOMPARE(upload.value(QStringLiteral("endpointId")).toString(), QStringLiteral("workspace-endpoint"));
    QCOMPARE(upload.value(QStringLiteral("destinationRoot")).toString(), QStringLiteral("/initial"));
    QCOMPARE(upload.value(QStringLiteral("sourceRoots")).toStringList(), QStringList{uploadRoot});
    QCOMPARE(controller.terminalTabs(), terminalTabs);
}

void SftpSessionTests::workspaceLocalCopyKeepsTheDestinationAfterPaneNavigation()
{
    using LocalBrowser = ztermy::workbench::LocalFileBrowserController;
    QTemporaryDir fixture;
    QVERIFY(fixture.isValid());
    const QString source = fixture.filePath(QStringLiteral("source"));
    const QString target = fixture.filePath(QStringLiteral("target"));
    const QString later = fixture.filePath(QStringLiteral("later"));
    for (const QString &folder : {source, target, later})
        QVERIFY(QDir().mkpath(folder));
    QFile input(source + QStringLiteral("/file.txt"));
    QVERIFY(input.open(QIODevice::WriteOnly));
    QCOMPARE(input.write("fixture"), qint64{7});
    input.close();
    ztermy::AppController controller(fixture.filePath(QStringLiteral("hosts.json")));
    QObject owner;
    auto *left = qobject_cast<LocalBrowser *>(controller.createSftpLocalPane(&owner));
    auto *right = qobject_cast<LocalBrowser *>(controller.createSftpLocalPane(&owner));
    QVERIFY(left && right);
    left->navigate(source);
    right->navigate(target);
    QTRY_VERIFY(!left->busy() && !right->busy());
    QVERIFY(!controller.enqueueSftpWorkspaceLocalCopy(left, right, {later + QStringLiteral("/outside")}));
    QVERIFY(controller.enqueueSftpWorkspaceLocalCopy(left, right, {input.fileName()}));
    left->navigate(later);
    right->navigate(later);
    QTRY_COMPARE(controller.transferBatches().size(), 1);
    QTRY_COMPARE(controller.transferBatches().front().toMap().value(QStringLiteral("status")).toString(),
                 QStringLiteral("completed"));
    const auto batch = controller.transferBatches().front().toMap();
    QCOMPARE(batch.value(QStringLiteral("direction")).toString(), QStringLiteral("local-copy"));
    QCOMPARE(batch.value(QStringLiteral("destinationRoot")).toString(), target);
    QFile copied(target + QStringLiteral("/file.txt"));
    QVERIFY(copied.open(QIODevice::ReadOnly));
    QCOMPARE(copied.readAll(), QByteArrayLiteral("fixture"));
    QVERIFY(!QFile::exists(later + QStringLiteral("/file.txt")));
}

void SftpSessionTests::workspaceRemoteCopyKeepsBothEndpointsAndPaths()
{
    using Pane = ztermy::sftp::SftpBrowsePane;
    using ztermy::sftp::TransferCredentialError;
    QTemporaryDir fixture;
    QVERIFY(fixture.isValid());
    ztermy::AppController controller(fixture.filePath(QStringLiteral("hosts.json")));
    const auto unavailable = []() -> std::expected<ztermy::ssh::SshConnectionRequest, TransferCredentialError> {
        return std::unexpected(TransferCredentialError::Unavailable);
    };
    Pane source(fakeFactory(std::make_shared<FakeState>()), &controller);
    Pane target(fakeFactory(std::make_shared<FakeState>()), &controller);
    source.bindTransferEndpoint({.profileId = QStringLiteral("source-host"), .requestProvider = unavailable});
    target.bindTransferEndpoint({.profileId = QStringLiteral("target-host"), .requestProvider = unavailable});
    QVERIFY(source.open(validRequest(), QStringLiteral("/from")));
    QVERIFY(target.open(validRequest(), QStringLiteral("/to")));
    QTRY_COMPARE(source.state(), Pane::State::Ready);
    QTRY_COMPARE(target.state(), Pane::State::Ready);

    QVERIFY(!controller.enqueueSftpWorkspaceRemoteCopy(&source, &target, QStringLiteral("/other/entry")));
    QVERIFY(controller.enqueueSftpWorkspaceRemoteCopy(&source, &target, QStringLiteral("/from/entry")));
    target.navigate(QStringLiteral("/later"));
    QTRY_COMPARE(target.path(), QStringLiteral("/later"));
    QCOMPARE(controller.transferTasks().size(), 1);
    const auto task = controller.transferTasks().front().toMap();
    QCOMPARE(task.value(QStringLiteral("direction")).toString(), QStringLiteral("remote-copy"));
    QCOMPARE(task.value(QStringLiteral("endpointId")).toString(), QStringLiteral("source-host"));
    QCOMPARE(task.value(QStringLiteral("destinationEndpointId")).toString(), QStringLiteral("target-host"));
    QCOMPARE(task.value(QStringLiteral("sourcePath")).toString(), QStringLiteral("/from/entry"));
    QCOMPARE(task.value(QStringLiteral("destinationPath")).toString(), QStringLiteral("/to/entry"));
    QVERIFY(controller.terminalTabs().isEmpty());
}

void SftpSessionTests::independentBrowsePanesOwnNavigationAndTrust()
{
    using Pane = ztermy::sftp::SftpBrowsePane;
    const auto state = std::make_shared<FakeState>();
    const auto factory = [state](ztermy::ssh::SshConnectionRequest &request,
                                 const ztermy::ssh::SshConnectionCallbacks &callbacks, const std::stop_token &stopToken)
        -> std::expected<std::unique_ptr<ztermy::sftp::SftpClient>, ztermy::ssh::SshBootstrapError> {
        if (callbacks.confirmUnknownHostKey(request.host, QStringLiteral("test-key"),
                                            QStringLiteral("test-fingerprint"))
            == ztermy::ssh::UnknownHostKeyDecision::Reject)
            return std::unexpected(ztermy::ssh::SshBootstrapError{});
        return fakeFactory(state)(request, callbacks, stopToken);
    };
    Pane left(factory);
    Pane right(factory);
    QSignalSpy leftPrompt(&left, &Pane::hostKeyConfirmationRequired);
    QSignalSpy rightPrompt(&right, &Pane::hostKeyConfirmationRequired);
    QVERIFY(left.open(validRequest(), QStringLiteral("/explicit")));
    auto rightRequest = validRequest();
    rightRequest.host = QStringLiteral("other.example.test");
    QVERIFY(right.open(std::move(rightRequest)));
    QTRY_COMPARE(leftPrompt.count(), 1);
    QTRY_COMPARE(rightPrompt.count(), 1);
    QCOMPARE(rightPrompt.front().at(0).toString(), QStringLiteral("other.example.test"));

    left.confirmHostKey(false);
    QTRY_COMPARE(left.state(), Pane::State::Ready);
    QCOMPARE(left.path(), QStringLiteral("/explicit"));
    QCOMPARE(left.homePath(), QStringLiteral("/home/tester"));
    QCOMPARE(right.state(), Pane::State::Connecting);
    QVERIFY(right.path().isEmpty());

    left.navigate(QStringLiteral("/slow"));
    QTRY_VERIFY(state->slowListEntered.load());
    left.navigate(QStringLiteral("/latest"));
    state->releaseSlowList.store(true);
    state->available.notify_all();
    QTRY_COMPARE(left.path(), QStringLiteral("/latest"));
    QCOMPARE(left.directoryModel()->historyTarget(-1), QStringLiteral("/explicit"));
    left.directoryModel()->goBack();
    QTRY_COMPARE(left.path(), QStringLiteral("/explicit"));
    QVERIFY(!left.directoryModel()->canGoBack());
    QVERIFY(left.directoryModel()->canGoForward());

    right.close();
    QTRY_VERIFY(right.workerFinished());
    QCOMPARE(right.state(), Pane::State::Closed);
    QCOMPARE(left.state(), Pane::State::Ready);
    left.close();
    QTRY_VERIFY(left.workerFinished());
}

void SftpSessionTests::readsRemoteHistoryWithoutCommandsOrWrites()
{
    const auto state = std::make_shared<FakeState>();
    state->historyFiles = {{"/etc/passwd", "root:x:0:0::/root:/bin/bash\ntester:x:1000:1000::/home/tester:/bin/zsh\n"},
                           {"/home/tester/.zsh_history", ": 1700000000:0;echo correct-user\n"}};
    const auto original = state->historyFiles;
    FakeSftpClient client(state);
    const auto result = ztermy::workbench::readRemoteShellHistory(client, QStringLiteral("tester"), {});
    QVERIFY(result);
    QCOMPARE(result->size(), std::size_t{1});
    QCOMPARE(result->front().command, std::string("echo correct-user"));
    QCOMPARE(state->openedFiles, (std::vector<std::string>{"/etc/passwd", "/home/tester/.zsh_history"}));
    QCOMPARE(state->historyFiles, original);
    QVERIFY(state->created.empty());
    QVERIFY(state->renamed.empty());
    QVERIFY(state->removed.empty());
    state->openedFiles.clear();
    QVERIFY(!ztermy::workbench::readRemoteShellHistory(client, QStringLiteral("missing-user"), {}));
    QCOMPARE(state->openedFiles, (std::vector<std::string>{"/etc/passwd"}));
}

void SftpSessionTests::initTestCase()
{
    qRegisterMetaType<ztermy::sftp::DirectoryListingPtr>();
    qRegisterMetaType<ztermy::sftp::FileReadBytesPtr>();
    qRegisterMetaType<ztermy::sftp::SftpOperationKind>();
}

void SftpSessionTests::readsBoundedRegularFilesAndRejectsSymlinks()
{
    const auto state = std::make_shared<FakeState>();
    ztermy::sftp::SftpSession session(fakeFactory(state));
    QSignalSpy readySpy(&session, &ztermy::sftp::SftpSession::fileReadReady);
    QSignalSpy failedSpy(&session, &ztermy::sftp::SftpSession::fileReadFailed);

    QVERIFY(!session.start(validRequest()));
    QTRY_VERIFY(session.running());
    session.requestReadFile(50, 3, QStringLiteral("/file"), 5);
    QTRY_COMPARE(readySpy.count(), 1);
    const auto bytes = readySpy.front().at(3).value<ztermy::sftp::FileReadBytesPtr>();
    QVERIFY(bytes != nullptr);
    QCOMPARE(*bytes, QByteArray("hello"));
    QVERIFY(readySpy.front().at(4).toBool());

    session.requestReadFile(51, 3, QStringLiteral("/link"), 64);
    QTRY_COMPARE(failedSpy.count(), 1);
    QCOMPARE(failedSpy.front().at(3).value<ztermy::ssh::SshTransportErrorKind>(),
             ztermy::ssh::SshTransportErrorKind::InvalidArgument);
}

void SftpSessionTests::cancelsActiveFileReads()
{
    const auto state = std::make_shared<FakeState>();
    ztermy::sftp::SftpSession session(fakeFactory(state));
    QSignalSpy failedSpy(&session, &ztermy::sftp::SftpSession::fileReadFailed);

    QVERIFY(!session.start(validRequest()));
    QTRY_VERIFY(session.running());
    session.requestReadFile(52, 3, QStringLiteral("/slow-file"), 64);
    QTRY_VERIFY(state->slowReadEntered.load());
    session.cancelReadFile(52);
    QTRY_COMPARE(failedSpy.count(), 1);
    QCOMPARE(failedSpy.front().at(3).value<ztermy::ssh::SshTransportErrorKind>(),
             ztermy::ssh::SshTransportErrorKind::Cancelled);
    QVERIFY(session.running());
}

void SftpSessionTests::deliversIndependentTreeDirectoryResults()
{
    const auto state = std::make_shared<FakeState>();
    ztermy::sftp::SftpSession session(fakeFactory(state));
    QSignalSpy treeSpy(&session, &ztermy::sftp::SftpSession::treeDirectoryReady);
    QSignalSpy directorySpy(&session, &ztermy::sftp::SftpSession::directoryReady);

    QVERIFY(!session.start(validRequest()));
    QTRY_VERIFY(session.running());
    session.requestTreeDirectory(11, 4, QStringLiteral("/one"));
    session.requestTreeDirectory(12, 4, QStringLiteral("/two"));
    session.requestDirectory(20, 4, QStringLiteral("/active"));

    QTRY_COMPARE(treeSpy.count(), 2);
    QTRY_COMPARE(directorySpy.count(), 1);
    QCOMPARE(treeSpy.at(0).at(2).toString(), QStringLiteral("/one"));
    QCOMPARE(treeSpy.at(1).at(2).toString(), QStringLiteral("/two"));
    QCOMPARE(directorySpy.front().at(2).toString(), QStringLiteral("/active"));
}

void SftpSessionTests::rejectsInvalidConnectionRequests()
{
    ztermy::sftp::SftpSession session(fakeFactory(std::make_shared<FakeState>()));
    auto request = validRequest();
    request.host.clear();

    QCOMPARE(session.start(std::move(request)), std::make_error_code(std::errc::invalid_argument));
    QVERIFY(!session.running());
}

void SftpSessionTests::suppressesStaleDirectoryResults()
{
    const auto state = std::make_shared<FakeState>();
    ztermy::sftp::SftpSession session(fakeFactory(state));
    QSignalSpy directorySpy(&session, &ztermy::sftp::SftpSession::directoryReady);

    QVERIFY(!session.start(validRequest()));
    QTRY_VERIFY(session.running());
    session.requestDirectory(1, 1, QStringLiteral("/slow"));
    QTRY_VERIFY(state->slowListEntered.load());

    session.requestDirectory(2, 2, QStringLiteral("/new"));
    state->releaseSlowList.store(true);
    state->available.notify_all();

    QTRY_COMPARE(directorySpy.count(), 1);
    const QList<QVariant> arguments = directorySpy.takeFirst();
    QCOMPARE(arguments.at(0).toULongLong(), quint64{2});
    QCOMPARE(arguments.at(1).toULongLong(), quint64{2});
    QCOMPARE(arguments.at(2).toString(), QStringLiteral("/new"));
    const auto entries = qvariant_cast<ztermy::sftp::DirectoryListingPtr>(arguments.at(3));
    QVERIFY(entries != nullptr);
    QCOMPARE(entries->size(), std::size_t{1});
    QCOMPARE(entries->front().remotePath, std::string("/new/entry"));
}

void SftpSessionTests::serializesMutatingOperations()
{
    const auto state = std::make_shared<FakeState>();
    ztermy::sftp::SftpSession session(fakeFactory(state));
    QSignalSpy successSpy(&session, &ztermy::sftp::SftpSession::operationSucceeded);

    QVERIFY(!session.start(validRequest()));
    QTRY_VERIFY(session.running());
    session.requestCreateDirectory(10, QStringLiteral("/work"));
    session.requestCreateFile(11, QStringLiteral("/work/readme.txt"));
    session.requestRenameEntry(12, QStringLiteral("/work"), QStringLiteral("/renamed"));
    session.requestRemoveEntry(13, QStringLiteral("/renamed"), true);

    QTRY_COMPARE(successSpy.count(), 4);
    std::scoped_lock lock(state->mutex);
    QCOMPARE(state->created, std::vector<std::string>{"/work"});
    QCOMPARE(state->createdFiles, std::vector<std::string>{"/work/readme.txt"});
    QCOMPARE(state->renamed, (std::vector<std::pair<std::string, std::string>>{{"/work", "/renamed"}}));
    QCOMPARE(state->removed, (std::vector<std::pair<std::string, bool>>{{"/renamed", true}}));
}

void SftpSessionTests::stopsOutstandingDirectoryRequestsWithoutBlockingCaller()
{
    const auto state = std::make_shared<FakeState>();
    ztermy::sftp::SftpSession session(fakeFactory(state));
    QSignalSpy finishedSpy(&session, &ztermy::sftp::SftpSession::workerFinishedChanged);

    QVERIFY(!session.start(validRequest()));
    QTRY_VERIFY(session.running());
    session.requestDirectory(1, 1, QStringLiteral("/slow"));
    QTRY_VERIFY(state->slowListEntered.load());

    session.requestStop();
    QTRY_COMPARE(finishedSpy.count(), 1);
    QVERIFY(session.workerFinished());
    QTRY_VERIFY(!session.running());
}

void SftpSessionTests::survivesRepeatedStartAndDeferredStop()
{
    for (int iteration = 0; iteration < 25; ++iteration)
    {
        const auto state = std::make_shared<FakeState>();
        ztermy::sftp::SftpSession session(fakeFactory(state));
        QSignalSpy finishedSpy(&session, &ztermy::sftp::SftpSession::workerFinishedChanged);

        QVERIFY(!session.start(validRequest()));
        QTRY_VERIFY(session.running());
        session.requestDirectory(1, 1, QStringLiteral("/slow"));
        QTRY_VERIFY(state->slowListEntered.load());
        session.requestStop();
        QTRY_COMPARE(finishedSpy.count(), 1);
        QVERIFY(session.workerFinished());
    }
}

void SftpSessionTests::boundsBackgroundTreeRequestsAndPrioritizesMutations()
{
    const auto state = std::make_shared<FakeState>();
    ztermy::sftp::SftpSession session(fakeFactory(state));
    QSignalSpy treeReadySpy(&session, &ztermy::sftp::SftpSession::treeDirectoryReady);
    QSignalSpy treeFailedSpy(&session, &ztermy::sftp::SftpSession::treeDirectoryFailed);
    QSignalSpy operationSpy(&session, &ztermy::sftp::SftpSession::operationSucceeded);

    QVERIFY(!session.start(validRequest()));
    QTRY_VERIFY(session.running());
    session.requestDirectory(1, 1, QStringLiteral("/slow"));
    QTRY_VERIFY(state->slowListEntered.load());

    constexpr int requestCount = 160;
    for (int index = 0; index < requestCount; ++index)
    {
        session.requestTreeDirectory(quint64{100} + static_cast<quint64>(index), 1,
                                     QStringLiteral("/tree-%1").arg(index));
    }
    session.requestCreateDirectory(500, QStringLiteral("/priority"));
    QTRY_COMPARE(treeFailedSpy.count(), 32);

    state->releaseSlowList.store(true);
    state->available.notify_all();
    QTRY_COMPARE(operationSpy.count(), 1);
    {
        std::scoped_lock lock(state->mutex);
        QCOMPARE(state->created, std::vector<std::string>{"/priority"});
    }
    QTRY_COMPARE_WITH_TIMEOUT(treeReadySpy.count(), 128, 5000);
}

void SftpSessionTests::dropsStaleTreeBacklogWhenRootGenerationChanges()
{
    const auto state = std::make_shared<FakeState>();
    ztermy::sftp::SftpSession session(fakeFactory(state));
    QSignalSpy directorySpy(&session, &ztermy::sftp::SftpSession::directoryReady);

    QVERIFY(!session.start(validRequest()));
    QTRY_VERIFY(session.running());
    session.requestDirectory(1, 1, QStringLiteral("/slow"));
    QTRY_VERIFY(state->slowListEntered.load());
    for (int index = 0; index < 40; ++index)
    {
        session.requestTreeDirectory(quint64{100} + static_cast<quint64>(index), 1,
                                     QStringLiteral("/old-%1").arg(index));
    }
    session.requestDirectory(2, 2, QStringLiteral("/new-root"));

    state->releaseSlowList.store(true);
    state->available.notify_all();
    QTRY_COMPARE(directorySpy.count(), 1);
    QCOMPARE(directorySpy.front().at(2).toString(), QStringLiteral("/new-root"));
    QTest::qWait(100);
    {
        std::scoped_lock lock(state->mutex);
        QCOMPARE(state->listed, std::vector<std::string>({"/slow", "/new-root"}));
    }
}

void SftpSessionTests::rejectsCommandsAfterStopBegins()
{
    const auto state = std::make_shared<FakeState>();
    ztermy::sftp::SftpSession session(fakeFactory(state));
    QSignalSpy treeFailedSpy(&session, &ztermy::sftp::SftpSession::treeDirectoryFailed);
    QSignalSpy operationFailedSpy(&session, &ztermy::sftp::SftpSession::operationFailed);

    QVERIFY(!session.start(validRequest()));
    QTRY_VERIFY(session.running());
    session.requestDirectory(1, 1, QStringLiteral("/slow"));
    QTRY_VERIFY(state->slowListEntered.load());
    session.requestStop();
    session.requestTreeDirectory(2, 1, QStringLiteral("/late-tree"));
    session.requestCreateDirectory(3, QStringLiteral("/late-mutation"));

    QTRY_COMPARE(treeFailedSpy.count(), 1);
    QCOMPARE(qvariant_cast<ztermy::ssh::SshTransportErrorKind>(treeFailedSpy.front().at(3)),
             ztermy::ssh::SshTransportErrorKind::Cancelled);
    QTRY_COMPARE(operationFailedSpy.count(), 1);
    QCOMPARE(qvariant_cast<ztermy::ssh::SshTransportErrorKind>(operationFailedSpy.front().at(2)),
             ztermy::ssh::SshTransportErrorKind::Cancelled);
    QTRY_VERIFY(session.workerFinished());
}

} // namespace

QTEST_GUILESS_MAIN(SftpSessionTests)

#include "sftp_session_tests.moc"
