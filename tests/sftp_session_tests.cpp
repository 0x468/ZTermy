#include "application/AppController.h"
#include "application/sftp/SftpBrowsePane.h"
#include "application/sftp/SftpRemoveTree.h"
#include "application/sftp/SftpSession.h"
#include "application/workbench/LocalFileBrowserController.h"
#include "application/workbench/RemoteShellHistoryReader.h"

#include "core/security/SensitiveByteArray.h"
#include "infrastructure/ssh/SshProfileStore.h"

#include <QByteArray>
#include <QDir>
#include <QFile>
#include <QSignalSpy>
#include <QStorageInfo>
#include <QTemporaryDir>
#include <QUrl>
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
    std::map<std::string, std::vector<ztermy::sftp::DirectoryEntry>, std::less<>> listings;
    std::map<std::string, std::string, std::less<>> canonicalPaths;
    std::vector<std::pair<std::string, std::uint32_t>> changedModes;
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
        if (const auto found = m_state->canonicalPaths.find(remotePath); found != m_state->canonicalPaths.end())
            return found->second;
        return remotePath == "." ? std::string("/home/tester") : std::string(remotePath);
    }

    std::expected<std::vector<ztermy::sftp::DirectoryEntry>, ztermy::ssh::SshTransportError>
    listDirectory(const std::string_view remotePath, const std::stop_token &stopToken) override
    {
        {
            std::scoped_lock lock(m_state->mutex);
            m_state->listed.emplace_back(remotePath);
        }
        if (const auto found = m_state->listings.find(remotePath); found != m_state->listings.end())
            return found->second;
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
        if (m_state->listings.contains(remotePath))
            return ztermy::sftp::DirectoryEntry{.remotePath = std::string(remotePath),
                                                .type = ztermy::sftp::EntryType::Directory};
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

    std::expected<void, ztermy::ssh::SshTransportError>
    setEntryMode(const std::string_view path, const std::uint32_t mode, const std::stop_token &) override
    {
        std::scoped_lock lock(m_state->mutex);
        m_state->changedModes.emplace_back(path, mode);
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
    void removesDirectoryTreesWithoutFollowingLinksOrEscapingTheSelection();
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
    void workspaceLocalCutDoesNotReplaceAConflict();
    void workspaceLocalCutUsesVerifiedCopyAcrossVolumes();
    void workspaceDropUsesTheDragSourceAndDroppedFolder();
    void workspaceDropsRouteAcrossLoopbackEndpoints();
    void workspaceRemoteCopyKeepsBothEndpointsAndPaths();
    void independentPaneMutationsStayInTheCurrentDirectory();
    void independentTreeMutationsUseTheListedParent();
    void independentPaneQueuesModeChangeAndRefreshesItsDirectory();
    void independentPanePresentationSurvivesRefreshWithoutAffectingAnotherPane();
    void filePlacesStayWithTheBoundHost();
    void previewsBoundedUtf8WithoutConsumingOtherReads();
};

void SftpSessionTests::removesDirectoryTreesWithoutFollowingLinksOrEscapingTheSelection()
{
    using ztermy::sftp::EntryType;
    using ztermy::sftp::removeRemoteSelection;
    auto state = std::make_shared<FakeState>();
    state->listings["/fixture"] = {{.name = "remove", .type = EntryType::Directory},
                                   {.name = "single", .type = EntryType::RegularFile}};
    state->listings["/fixture/remove"] = {
        {.name = "nested", .type = EntryType::Directory},
        {.name = "link", .remotePath = "/outside/important", .type = EntryType::SymbolicLink}};
    state->listings["/fixture/remove/nested"] = {{.name = "data", .type = EntryType::RegularFile}};
    FakeSftpClient client(state);
    const std::vector<std::string> paths{"/fixture/remove", "/fixture/single", "/fixture/remove/nested/data"};
    const std::vector<std::string> outside{"/outside/file"};
    const std::vector<std::string> self{"/"};
    QVERIFY(!removeRemoteSelection(client, "/", self, {}));
    QVERIFY(!removeRemoteSelection(client, "/fixture", outside, {}));
    state->canonicalPaths["/fixture/remove/nested"] = "/outside";
    QVERIFY(!removeRemoteSelection(client, "/fixture", paths, {}));
    QVERIFY(state->removed.empty());
    state->canonicalPaths.clear();
    state->listings["/fixture/remove/nested"].push_back({.name = "../escape", .type = EntryType::RegularFile});
    QVERIFY(!removeRemoteSelection(client, "/fixture", paths, {}));
    QVERIFY(state->removed.empty());
    state->listings["/fixture/remove/nested"].pop_back();
    state->listed.clear();
    QVERIFY(removeRemoteSelection(client, "/fixture", paths, {}).has_value());
    const std::vector<std::pair<std::string, bool>> expected{{"/fixture/remove/nested/data", false},
                                                             {"/fixture/remove/nested", true},
                                                             {"/fixture/remove/link", false},
                                                             {"/fixture/remove", true},
                                                             {"/fixture/single", false}};
    QVERIFY(state->removed == expected);
    QCOMPARE(state->listed.size(), std::size_t{3});
}

void SftpSessionTests::independentPaneQueuesModeChangeAndRefreshesItsDirectory()
{
    using Pane = ztermy::sftp::SftpBrowsePane;
    const auto state = std::make_shared<FakeState>();
    Pane pane(fakeFactory(state));
    QVERIFY(pane.open(validRequest(), QStringLiteral("/fixture")));
    QTRY_COMPARE(pane.state(), Pane::State::Ready);
    QVERIFY(!pane.setEntryMode(QStringLiteral("/elsewhere/entry"), 0750));
    QVERIFY(!pane.setEntryMode(QStringLiteral("/fixture/entry"), 01750));
    QVERIFY(pane.setEntryMode(QStringLiteral("/fixture/entry"), 0750));
    QVERIFY(pane.mutationPending());
    QTRY_VERIFY(!pane.mutationPending() && pane.state() == Pane::State::Ready);
    QVERIFY(!pane.mutationFailed());
    const std::scoped_lock lock(state->mutex);
    QCOMPARE(state->changedModes.size(), std::size_t{1});
    QCOMPARE(state->changedModes.front().first, std::string("/fixture/entry"));
    QCOMPARE(state->changedModes.front().second, std::uint32_t{0750});
    QCOMPARE(std::ranges::count(state->listed, "/fixture"), std::ptrdiff_t{2});
}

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

void SftpSessionTests::independentTreeMutationsUseTheListedParent()
{
    using namespace ztermy::sftp;
    const auto state = std::make_shared<FakeState>();
    state->listings["/fixture"] = {
        DirectoryEntry{.name = "nested", .remotePath = "/fixture/nested", .type = EntryType::Directory},
        DirectoryEntry{.name = "root.txt", .remotePath = "/fixture/root.txt", .type = EntryType::RegularFile},
    };
    state->listings["/fixture/nested"] = {
        DirectoryEntry{.name = "child.txt", .remotePath = "/fixture/nested/child.txt", .type = EntryType::RegularFile},
    };
    SftpBrowsePane pane(fakeFactory(state));
    QVERIFY(pane.open(validRequest(), QStringLiteral("/fixture")));
    QTRY_COMPARE(pane.state(), SftpBrowsePane::State::Ready);
    auto *model = pane.directoryModel();
    const auto child = QStringLiteral("/fixture/nested/child.txt");
    QVERIFY(!pane.renameEntry(child, QStringLiteral("renamed.txt")));
    model->setViewMode(QStringLiteral("tree"));
    QCOMPARE(model->entry(1).value(QStringLiteral("remotePath")).toString(), QStringLiteral("/fixture/nested"));
    QVERIFY(model->toggleExpanded(1));
    QTRY_VERIFY(model->isVisibleTreeEntry("/fixture/nested/child.txt"));
    QVERIFY(!pane.renameEntry(QStringLiteral("/fixture/nested/unlisted.txt"), QStringLiteral("renamed.txt")));
    QVERIFY(!pane.moveEntriesToParent({child, QStringLiteral("/fixture/root.txt")}, child));
    QVERIFY(!pane.moveEntriesToDirectory({child}, QStringLiteral("/another"), QStringLiteral("/elsewhere")));
    QVERIFY(model->toggleExpanded(1));
    QVERIFY(!pane.renameEntry(child, QStringLiteral("renamed.txt")));
    QVERIFY(model->toggleExpanded(1));
    QVERIFY(pane.renameEntry(child, QStringLiteral("renamed.txt")));
    QTRY_VERIFY(!pane.mutationPending() && pane.state() == SftpBrowsePane::State::Ready);
    QTRY_VERIFY(model->isVisibleTreeEntry("/fixture/nested/child.txt"));
    QCOMPARE(pane.path(), QStringLiteral("/fixture"));
    std::scoped_lock lock(state->mutex);
    QCOMPARE(state->renamed, (std::vector<std::pair<std::string, std::string>>{
                                 {"/fixture/nested/child.txt", "/fixture/nested/renamed.txt"}}));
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

void SftpSessionTests::filePlacesStayWithTheBoundHost()
{
    using Pane = ztermy::sftp::SftpBrowsePane;
    QStringList bookmarks;
    QStringList recent;
    int recentWrites = 0;
    const auto read = [&](bool bookmark) {
        return bookmark ? bookmarks : recent;
    };
    const auto write = [&](const QString &path, bool bookmark) {
        if (bookmark)
        {
            if (bookmarks.removeAll(path) == 0)
                bookmarks.prepend(path);
        }
        else
        {
            ++recentWrites;
            recent.removeAll(path);
            recent.prepend(path);
        }
        return true;
    };
    const auto factory = fakeFactory(std::make_shared<FakeState>());
    Pane left(factory);
    Pane sameHost(factory);
    Pane unsaved(factory);
    left.bindPlaces(read, write);
    sameHost.bindPlaces(read, write);
    QVERIFY(left.placesAvailable());
    QVERIFY(!unsaved.placesAvailable());
    QVERIFY(!left.toggleCurrentBookmark());
    QVERIFY(left.open(validRequest(), QStringLiteral("/fixture")));
    QTRY_COMPARE(left.state(), Pane::State::Ready);
    QCOMPARE(sameHost.recentPaths(), QStringList{QStringLiteral("/fixture")});
    QCOMPARE(recentWrites, 1);
    QVERIFY(left.toggleCurrentBookmark());
    QCOMPARE(sameHost.bookmarkedPaths(), QStringList{QStringLiteral("/fixture")});
    QVERIFY(unsaved.bookmarkedPaths().isEmpty());
    QVERIFY(!unsaved.toggleCurrentBookmark());
    left.navigate(left.path());
    QTRY_COMPARE(left.state(), Pane::State::Ready);
    QCOMPARE(recentWrites, 1);
    left.navigate(QStringLiteral("/fixture/archive"));
    QTRY_COMPARE(left.state(), Pane::State::Ready);
    QCOMPARE(sameHost.recentPaths(), (QStringList{QStringLiteral("/fixture/archive"), QStringLiteral("/fixture")}));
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
    QVERIFY(!controller.enqueueSftpWorkspaceBatch(downloadTo, &pane, localDestination, pane.path(), {uploadRoot}));
    QVERIFY(controller.enqueueSftpWorkspaceBatch(&pane, downloadTo, pane.path(), localDestination,
                                                 pane.directoryModel()->selectedPaths()));
    QVERIFY(controller.enqueueSftpWorkspaceBatch(uploadFrom, &pane, localSource, pane.path(), {uploadRoot}));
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
    QVERIFY(!controller.enqueueSftpWorkspaceBatch(left, right, source, target, {later + QStringLiteral("/outside")}));
    QVERIFY(controller.enqueueSftpWorkspaceBatch(left, right, source, target, {input.fileName()}));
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

void SftpSessionTests::workspaceLocalCutDoesNotReplaceAConflict()
{
    using Browser = ztermy::workbench::LocalFileBrowserController;
    QTemporaryDir fixture;
    QVERIFY(fixture.isValid());
    const auto origin = fixture.filePath(QStringLiteral("source"));
    const auto destination = fixture.filePath(QStringLiteral("target"));
    QVERIFY(QDir().mkpath(origin + QStringLiteral("/empty")));
    QVERIFY(QDir().mkpath(destination));
    const auto write = [](const QString &path, const QByteArray &bytes) {
        QFile file(path);
        return file.open(QIODevice::WriteOnly) && file.write(bytes) == bytes.size();
    };
    const auto collision = origin + QStringLiteral("/same.txt");
    const auto file = origin + QStringLiteral("/中文.txt");
    QVERIFY(write(collision, "source"));
    QVERIFY(write(destination + QStringLiteral("/same.txt"), "target"));
    QVERIFY(write(file, "native move"));
    ztermy::AppController controller(fixture.filePath(QStringLiteral("hosts.json")));
    QObject owner;
    auto *left = qobject_cast<Browser *>(controller.createSftpLocalPane(&owner));
    auto *right = qobject_cast<Browser *>(controller.createSftpLocalPane(&owner));
    QVERIFY(left && right);
    left->navigate(origin);
    right->navigate(destination);
    QTRY_VERIFY(!left->busy() && !right->busy());
    QSignalSpy finished(left, &Browser::transferredMoveFinished);
    QVERIFY(controller.enqueueSftpWorkspaceBatch(left, right, origin, destination,
                                                 {file, collision, origin + QStringLiteral("/empty")}, false, 1));
    QTRY_COMPARE(finished.size(), 1);
    QCOMPARE(finished.front().at(1).toStringList(), (QStringList{file, origin + QStringLiteral("/empty")}));
    QVERIFY(finished.front().at(2).toStringList().isEmpty());
    QVERIFY(!QFile::exists(file) && QFile::exists(collision));
    QVERIFY(QDir(destination + QStringLiteral("/empty")).exists());
    QVERIFY(!QDir(origin + QStringLiteral("/empty")).exists());
    QFile retained(destination + QStringLiteral("/same.txt"));
    QVERIFY(retained.open(QIODevice::ReadOnly));
    QCOMPARE(retained.readAll(), QByteArray("target"));
    QFile moved(destination + QStringLiteral("/中文.txt"));
    QVERIFY(moved.open(QIODevice::ReadOnly));
    QCOMPARE(moved.readAll(), QByteArray("native move"));
    QVERIFY(controller.transferBatches().empty());
}

void SftpSessionTests::workspaceLocalCutUsesVerifiedCopyAcrossVolumes()
{
    using Browser = ztermy::workbench::LocalFileBrowserController;
    const auto extra = qEnvironmentVariable("ZTERMY_TEST_LOCAL_MOVE_OTHER_VOLUME");
    if (extra.isEmpty())
        QSKIP("No disposable second volume requested");
    QTemporaryDir from;
    QTemporaryDir to(QDir(extra).filePath(QStringLiteral("ztermy-cross-volume-XXXXXX")));
    QVERIFY(from.isValid() && to.isValid());
    if (QStorageInfo(from.path()).device() == QStorageInfo(to.path()).device())
        QSKIP("The disposable roots are on the same volume");
    const auto original = from.filePath(QStringLiteral("cross-volume.txt"));
    QFile input(original);
    QVERIFY(input.open(QIODevice::WriteOnly));
    QCOMPARE(input.write("cross-volume fixture"), qint64{20});
    input.close();

    ztermy::AppController controller(from.filePath(QStringLiteral("hosts.json")));
    QObject owner;
    auto *left = qobject_cast<Browser *>(controller.createSftpLocalPane(&owner));
    auto *right = qobject_cast<Browser *>(controller.createSftpLocalPane(&owner));
    QVERIFY(left && right);
    left->navigate(from.path());
    right->navigate(to.path());
    QTRY_VERIFY(!left->busy() && !right->busy());
    QSignalSpy finished(left, &Browser::transferredMoveFinished);
    QVERIFY(controller.enqueueSftpWorkspaceBatch(left, right, from.path(), to.path(), {original}, false, 1));
    QTRY_COMPARE_WITH_TIMEOUT(finished.size(), 1, 15'000);
    QCOMPARE(finished.front().at(1).toStringList(), QStringList{original});
    QVERIFY(finished.front().at(2).toStringList().isEmpty());
    QCOMPARE(controller.transferBatches().size(), 1);
    QVERIFY(!QFile::exists(original));
    QFile moved(to.filePath(QStringLiteral("cross-volume.txt")));
    QVERIFY(moved.open(QIODevice::ReadOnly));
    QCOMPARE(moved.readAll(), QByteArray("cross-volume fixture"));
}

void SftpSessionTests::workspaceDropUsesTheDragSourceAndDroppedFolder()
{
    using LocalBrowser = ztermy::workbench::LocalFileBrowserController;
    QTemporaryDir fixture;
    QVERIFY(fixture.isValid());
    const QString origin = fixture.filePath(QStringLiteral("origin"));
    const QString displayed = fixture.filePath(QStringLiteral("displayed"));
    const QString receiver = fixture.filePath(QStringLiteral("receiver"));
    const QString folder = receiver + QStringLiteral("/dropped-on");
    for (const QString &path : {origin, displayed, folder})
        QVERIFY(QDir().mkpath(path));
    QFile input(origin + QStringLiteral("/file.txt"));
    QVERIFY(input.open(QIODevice::WriteOnly));
    QCOMPARE(input.write("drag"), qint64{4});
    input.close();

    ztermy::AppController controller(fixture.filePath(QStringLiteral("hosts.json")));
    QObject owner;
    auto *source = qobject_cast<LocalBrowser *>(controller.createSftpLocalPane(&owner));
    auto *target = qobject_cast<LocalBrowser *>(controller.createSftpLocalPane(&owner));
    QVERIFY(source && target);
    source->navigate(displayed);
    target->navigate(receiver);
    QTRY_VERIFY(!source->busy() && !target->busy());
    QCOMPARE(source->path(), displayed);
    QCOMPARE(target->path(), receiver);

    QVERIFY(!controller.enqueueSftpWorkspaceBatch(source, target, displayed, folder, {input.fileName()}));
    QVERIFY(!controller.enqueueSftpWorkspaceBatch(source, target, origin, displayed, {input.fileName()}));
    QVERIFY(controller.enqueueSftpWorkspaceBatch(source, target, origin, folder, {input.fileName()}));
    QTRY_COMPARE(controller.transferBatches().size(), 1);
    QTRY_COMPARE(controller.transferBatches().front().toMap().value(QStringLiteral("status")).toString(),
                 QStringLiteral("completed"));
    QCOMPARE(controller.transferBatches().front().toMap().value(QStringLiteral("destinationRoot")).toString(), folder);
    QFile copied(folder + QStringLiteral("/file.txt"));
    QVERIFY(copied.open(QIODevice::ReadOnly));
    QCOMPARE(copied.readAll(), QByteArrayLiteral("drag"));
    QVERIFY(!QFile::exists(receiver + QStringLiteral("/file.txt")));

    QFile external(origin + QStringLiteral("/外部 #.txt"));
    QVERIFY(external.open(QIODevice::WriteOnly));
    QCOMPARE(external.write("explorer copy"), qint64{13});
    external.close();
    const auto url = QUrl::fromLocalFile(external.fileName()).toString(QUrl::FullyEncoded);
    QVERIFY(!controller.enqueueSftpExternalFiles(target, origin, {url}));
    QVERIFY(!controller.enqueueSftpExternalFiles(target, folder, {url, QStringLiteral("https://example.invalid")}));
    QVERIFY(controller.enqueueSftpExternalFiles(target, folder, {url}));
    const auto imported = folder + QStringLiteral("/外部 #.txt");
    QTRY_VERIFY(QFile::exists(imported));
    QFile importedFile(imported);
    QVERIFY(importedFile.open(QIODevice::ReadOnly));
    QCOMPARE(importedFile.readAll(), QByteArrayLiteral("explorer copy"));
    importedFile.close();
    QVERIFY(QFile::exists(external.fileName()));
    QVERIFY(!QFile::exists(receiver + QStringLiteral("/外部 #.txt")));

    QTRY_VERIFY(!target->busy());
    const auto duplicateUrl = QUrl::fromLocalFile(imported).toString(QUrl::FullyEncoded);
    QVERIFY(controller.enqueueSftpExternalFiles(target, folder, {duplicateUrl}));
    QTRY_COMPARE(QDir(folder).entryList(QDir::Files).size(), 3);
    QVERIFY(QFile::exists(imported));
}

void SftpSessionTests::workspaceDropsRouteAcrossLoopbackEndpoints()
{
    using Pane = ztermy::sftp::SftpBrowsePane;
    using LocalBrowser = ztermy::workbench::LocalFileBrowserController;
    if (qEnvironmentVariable("ZTERMY_TEST_SFTP_DUAL_LOOPBACK") != QStringLiteral("1"))
        QSKIP("Run tests/fixtures/sftp_dual_loopback.py with --workspace-test-exe");

    QTemporaryDir fixture;
    QVERIFY(fixture.isValid());
    const auto knownHosts = fixture.filePath(QStringLiteral("known_hosts.json"));
    const auto key = qEnvironmentVariable("ZTERMY_LOOPBACK_CLIENT_KEY");
    QVERIFY(QFile::exists(key));
    const auto fromPort = qEnvironmentVariableIntValue("ZTERMY_LOOPBACK_SOURCE_PORT");
    const auto toPort = qEnvironmentVariableIntValue("ZTERMY_LOOPBACK_TARGET_PORT");
    QVERIFY(fromPort > 1024 && fromPort <= 65535 && toPort > 1024 && toPort <= 65535 && fromPort != toPort);
    const auto provider = [&](const int port) -> ztermy::sftp::TransferRequestProvider {
        return
            [port, key,
             knownHosts]() -> std::expected<ztermy::ssh::SshConnectionRequest, ztermy::sftp::TransferCredentialError> {
                return ztermy::ssh::SshConnectionRequest{
                    .host = QStringLiteral("127.0.0.1"),
                    .port = static_cast<std::uint16_t>(port),
                    .username = QStringLiteral("fixture"),
                    .authentication = ztermy::ssh::SshAuthenticationMethod::PrivateKey,
                    .privateKeyPath = key,
                    .knownHostsPath = knownHosts,
                };
            };
    };
    const auto fromProvider = provider(fromPort);
    const auto toProvider = provider(toPort);

    const auto profilesFile = fixture.filePath(QStringLiteral("hosts.json"));
    const std::vector profiles{
        ztermy::ssh::SshProfile{.id = "loopback-source",
                                .name = "Fixture source",
                                .host = "127.0.0.1",
                                .port = static_cast<std::uint16_t>(fromPort),
                                .username = "fixture",
                                .privateKeyPath = key.toStdString()},
        ztermy::ssh::SshProfile{.id = "loopback-target",
                                .name = "Fixture target",
                                .host = "127.0.0.1",
                                .port = static_cast<std::uint16_t>(toPort),
                                .username = "fixture",
                                .privateKeyPath = key.toStdString()},
    };
    QVERIFY(ztermy::ssh::SshProfileStore(profilesFile).save(profiles));
    ztermy::AppController controller(profilesFile);
    QObject owner;
    const auto localDirectory = fixture.filePath(QStringLiteral("local"));
    const auto localDrop = localDirectory + QStringLiteral("/drop");
    QVERIFY(QDir().mkpath(localDrop));
    QFile upload(localDirectory + QStringLiteral("/upload.txt"));
    QVERIFY(upload.open(QIODevice::WriteOnly));
    QCOMPARE(upload.write("workspace upload"), qint64{16});
    upload.close();
    QFile explorerFile(localDirectory + QStringLiteral("/外部 drop.txt"));
    QVERIFY(explorerFile.open(QIODevice::WriteOnly));
    QCOMPARE(explorerFile.write("explorer upload"), qint64{15});
    explorerFile.close();
    QFile outgoingMove(localDirectory + QStringLiteral("/upload-cut.txt"));
    QVERIFY(outgoingMove.open(QIODevice::WriteOnly));
    QCOMPARE(outgoingMove.write("upload move fixture"), qint64{19});
    outgoingMove.close();
    auto *local = qobject_cast<LocalBrowser *>(controller.createSftpLocalPane(&owner));
    QVERIFY(local);
    local->navigate(localDirectory);
    QTRY_COMPARE(local->path(), localDirectory);

    Pane source({}, &controller);
    Pane target({}, &controller);
    source.bindTransferEndpoint({.profileId = QStringLiteral("loopback-source"), .requestProvider = fromProvider});
    target.bindTransferEndpoint({.profileId = QStringLiteral("loopback-target"), .requestProvider = toProvider});
    QSignalSpy sourceTrust(&source, &Pane::hostKeyConfirmationRequired);
    QSignalSpy targetTrust(&target, &Pane::hostKeyConfirmationRequired);
    QVERIFY(source.open(*fromProvider(), QStringLiteral("/source")));
    QTRY_COMPARE(sourceTrust.size(), 1);
    QCOMPARE(sourceTrust.front().at(2).toString(), qEnvironmentVariable("ZTERMY_LOOPBACK_SOURCE_FINGERPRINT"));
    source.confirmHostKey(true);
    QTRY_COMPARE(source.state(), Pane::State::Ready);
    QVERIFY(target.open(*toProvider(), QStringLiteral("/target")));
    QTRY_COMPARE(targetTrust.size(), 1);
    QCOMPARE(targetTrust.front().at(2).toString(), qEnvironmentVariable("ZTERMY_LOOPBACK_TARGET_FINGERPRINT"));
    target.confirmHostKey(true);
    QTRY_COMPARE(target.state(), Pane::State::Ready);

    auto *savedSource = qobject_cast<Pane *>(controller.openSftpBrowsePane(QStringLiteral("loopback-source"), false));
    auto *savedTarget = qobject_cast<Pane *>(controller.openSftpBrowsePane(QStringLiteral("loopback-target"), false));
    QVERIFY(savedSource);
    QVERIFY(savedTarget);
    QTRY_COMPARE(savedSource->state(), Pane::State::Ready);
    QTRY_COMPARE(savedTarget->state(), Pane::State::Ready);
    QVERIFY(savedSource->placesAvailable());
    QVERIFY(savedTarget->placesAvailable());
    const auto savedSourceHome = savedSource->path();
    const auto savedTargetHome = savedTarget->path();
    QCOMPARE(savedSource->recentPaths(), QStringList{savedSourceHome});
    QCOMPARE(savedTarget->recentPaths(), QStringList{savedTargetHome});
    QVERIFY(savedSource->toggleCurrentBookmark());
    QCOMPARE(savedSource->bookmarkedPaths(), QStringList{savedSourceHome});
    QVERIFY(savedTarget->bookmarkedPaths().isEmpty());
    QVERIFY(savedTarget->toggleCurrentBookmark());
    QCOMPARE(savedTarget->bookmarkedPaths(), QStringList{savedTargetHome});
    QVERIFY(savedSource->toggleCurrentBookmark());
    QVERIFY(savedSource->bookmarkedPaths().isEmpty());
    QCOMPARE(savedTarget->bookmarkedPaths(), QStringList{savedTargetHome});
    QCOMPARE(savedSource->filenameEncoding(), QStringLiteral("utf-8"));
    QVERIFY(!controller.reopenSftpBrowsePane(savedSource, QStringLiteral("invalid")));
    auto *redecoded = qobject_cast<Pane *>(controller.reopenSftpBrowsePane(savedSource, QStringLiteral("gb18030")));
    QVERIFY(redecoded && redecoded != savedSource);
    QTRY_COMPARE(redecoded->state(), Pane::State::Ready);
    QCOMPARE(redecoded->path(), savedSourceHome);
    QCOMPARE(redecoded->filenameEncoding(), QStringLiteral("gb18030"));
    QCOMPARE(savedSource->filenameEncoding(), QStringLiteral("utf-8"));
    QCOMPARE(savedTarget->filenameEncoding(), QStringLiteral("utf-8"));
    redecoded->close();
    savedSource->close();
    savedTarget->close();

    auto *sourceSession = qobject_cast<ztermy::sftp::SftpSession *>(source.previewSession());
    QVERIFY(sourceSession);
    QSignalSpy moves(sourceSession, &ztermy::sftp::SftpSession::moveEntriesFinished);
    const auto sourceDirectory = QStringLiteral("/source");
    const auto cutFolder = QStringLiteral("/source/cut-folder");
    const auto cutFile = QStringLiteral("/source/cut-éxample.txt");
    QVERIFY(sourceSession->beginMoveEntries({cutFolder}, sourceDirectory, cutFolder) == 0);
    const auto moveId = sourceSession->beginMoveEntries(
        {QStringLiteral("/source/cut-conflict.txt"), cutFolder + QStringLiteral("/child.txt"), cutFolder, cutFile},
        sourceDirectory, QStringLiteral("/source/cut-destination"));
    QVERIFY(moveId != 0);
    QTRY_COMPARE_WITH_TIMEOUT(moves.size(), 1, 8000);
    QCOMPARE(moves.front().at(0).toULongLong(), moveId);
    QCOMPARE(moves.front().at(1).toStringList(), (QStringList{cutFolder, cutFile}));
    QVERIFY(!moves.front().at(2).toBool());

    QVERIFY(target.setEntryMode(QStringLiteral("/target/mode-link"), 0600));
    QTRY_VERIFY(!target.mutationPending() && target.mutationFailed());
    QCOMPARE(target.state(), Pane::State::Ready);
    QVERIFY(target.setEntryMode(QStringLiteral("/target/mode.txt"), 0600));
    QTRY_VERIFY(!target.mutationPending() && target.state() == Pane::State::Ready);
    QVERIFY(!target.mutationFailed());

    const auto collision = QStringLiteral("/target/occupied.txt");
    const auto moveFile = QStringLiteral("/target/move-me.txt");
    const auto moveDirectory = QStringLiteral("/target/to move");
    QVERIFY(!target.moveEntriesToParent({QStringLiteral("/outside/file")}, collision));
    QVERIFY(target.moveEntriesToParent({collision, moveFile, moveDirectory}, collision));
    QTRY_VERIFY(!target.mutationPending() && target.state() == Pane::State::Ready);
    QVERIFY(target.mutationFailed());
    QStringList visibleAfterMove;
    for (int row = 0; row < target.directoryModel()->rowCount(); ++row)
        visibleAfterMove.push_back(target.directoryModel()->entry(row).value(QStringLiteral("remotePath")).toString());
    QVERIFY(visibleAfterMove.contains(collision));
    QVERIFY(!visibleAfterMove.contains(moveFile));
    QVERIFY(!visibleAfterMove.contains(moveDirectory));

    const auto explicitMove = QStringLiteral("/target/move-to-path.txt");
    const auto selectedFolder = QStringLiteral("/target/drop");
    QVERIFY(!target.moveEntriesToDirectory({explicitMove}, QStringLiteral("/stale"), selectedFolder));
    QVERIFY(target.moveEntriesToDirectory({explicitMove}, target.path(), selectedFolder));
    QTRY_VERIFY(!target.mutationPending() && target.state() == Pane::State::Ready);
    QVERIFY(!target.mutationFailed());
    QVERIFY(target.removeSelection(target.path(), {QStringLiteral("/target/delete-fixture"),
                                                   QStringLiteral("/target/delete-fixture/nested/数据.txt"),
                                                   QStringLiteral("/target/delete-batch-file.txt")}));
    QTRY_VERIFY(!target.mutationPending() && target.state() == Pane::State::Ready);
    QVERIFY(!target.mutationFailed());

    const auto remoteFile = QStringLiteral("/source/readme.txt");
    const auto remoteDrop = QStringLiteral("/target/drop");
    QVERIFY(!controller.enqueueSftpDuplicate(&source, {QStringLiteral("/outside/file")}));
    QVERIFY(controller.enqueueSftpDuplicate(&source, {remoteFile, QStringLiteral("/source/项目")}));
    QVERIFY(controller.enqueueSftpDuplicate(local, {upload.fileName()}));
    QVERIFY(!controller.enqueueSftpWorkspaceBatch(&source, &source, source.path(), source.path(), {remoteFile}));
    QVERIFY(controller.enqueueSftpWorkspaceBatch(&source, &source, source.path(),
                                                 QStringLiteral("/source/cut-destination"), {remoteFile}));
    QVERIFY(controller.enqueueSftpWorkspaceBatch(&source, &target, source.path(), remoteDrop, {remoteFile}));
    QVERIFY(controller.enqueueSftpWorkspaceBatch(&source, local, source.path(), localDrop, {remoteFile}));
    QVERIFY(controller.enqueueSftpWorkspaceBatch(local, &target, localDirectory, remoteDrop, {upload.fileName()}));
    const auto fileUrl = QUrl::fromLocalFile(explorerFile.fileName()).toString(QUrl::FullyEncoded);
    QVERIFY(!controller.enqueueSftpExternalFiles(&target, QStringLiteral("/outside"), {fileUrl}));
    QVERIFY(!controller.enqueueSftpExternalFiles(&target, remoteDrop,
                                                 {fileUrl, QStringLiteral("https://example.invalid/file")}));
    QVERIFY(!controller.enqueueSftpExternalFiles(target.previewSession(), remoteDrop, {fileUrl}));
    QVERIFY(controller.enqueueSftpExternalFiles(&target, remoteDrop, {fileUrl}));
    QSignalSpy transferred(sourceSession, &ztermy::sftp::SftpSession::transferredMoveFinished);
    const auto remoteMove = ztermy::sftp::SftpSession::nextFileReadRequestId();
    const auto localMove = ztermy::sftp::SftpSession::nextFileReadRequestId();
    QVERIFY(controller.enqueueSftpWorkspaceBatch(&source, &target, source.path(), remoteDrop,
                                                 {QStringLiteral("/source/routed-remote.txt")}, false, remoteMove));
    QVERIFY(controller.enqueueSftpWorkspaceBatch(&source, local, source.path(), localDrop,
                                                 {QStringLiteral("/source/routed-local.txt")}, false, localMove));
    QTRY_COMPARE_WITH_TIMEOUT(transferred.size(), 2, 15'000);
    const auto moved = [&transferred](quint64 id) {
        for (const auto &result : transferred)
            if (result.at(0).toULongLong() == id && result.at(2).toStringList().isEmpty())
                return result.at(1).toStringList();
        return QStringList{};
    };
    QCOMPARE(moved(remoteMove), QStringList{QStringLiteral("/source/routed-remote.txt")});
    QCOMPARE(moved(localMove), QStringList{QStringLiteral("/source/routed-local.txt")});
    QFile localMoved(localDrop + QStringLiteral("/routed-local.txt"));
    QVERIFY(localMoved.open(QIODevice::ReadOnly));
    QCOMPARE(localMoved.readAll(), QByteArrayLiteral("local move fixture"));
    QSignalSpy uploadedMove(local, &LocalBrowser::transferredMoveFinished);
    const auto uploadMove = ztermy::sftp::SftpSession::nextFileReadRequestId();
    QVERIFY(controller.enqueueSftpWorkspaceBatch(local, &target, localDirectory, remoteDrop, {outgoingMove.fileName()},
                                                 false, uploadMove));
    QTRY_COMPARE_WITH_TIMEOUT(uploadedMove.size(), 1, 15'000);
    QCOMPARE(uploadedMove.front().at(0).toULongLong(), uploadMove);
    QCOMPARE(uploadedMove.front().at(1).toStringList(), QStringList{outgoingMove.fileName()});
    QVERIFY(uploadedMove.front().at(2).toStringList().isEmpty());
    QVERIFY(!QFile::exists(outgoingMove.fileName()));

    const auto expand = [](ztermy::sftp::SftpDirectoryModel *model, const QString &path) {
        for (int i = 0; i < model->rowCount(); ++i)
            if (model->entry(i).value(QStringLiteral("remotePath")).toString() == path)
                return model->toggleExpanded(i);
        return false;
    };
    auto *sourceTree = source.directoryModel();
    auto *targetTree = target.directoryModel();
    sourceTree->setViewMode(QStringLiteral("tree"));
    targetTree->setViewMode(QStringLiteral("tree"));
    const auto treeChild = QStringLiteral("/source/tree-source/tree-child.txt");
    const auto treeTarget = QStringLiteral("/target/drop/tree-target");
    QVERIFY(!controller.enqueueSftpWorkspaceBatch(&source, &target, source.path(), remoteDrop, {treeChild}));
    QVERIFY(expand(sourceTree, QStringLiteral("/source/tree-source")));
    QVERIFY(expand(sourceTree, QStringLiteral("/source/项目")));
    QVERIFY(expand(targetTree, remoteDrop));
    QTRY_VERIFY(sourceTree->isVisibleTreeEntry("/source/tree-source/tree-child.txt"));
    QTRY_VERIFY(sourceTree->isVisibleTreeEntry("/source/项目/数据.bin"));
    QTRY_VERIFY(targetTree->isVisibleTreeEntry("/target/drop/tree-target", true));
    QVERIFY(!controller.enqueueSftpWorkspaceBatch(&source, &target, source.path(), treeTarget,
                                                  {QStringLiteral("/source/tree-source/unlisted.txt")}));
    QVERIFY(controller.enqueueSftpWorkspaceBatch(
        &source, &target, source.path(), treeTarget,
        {treeChild, QStringLiteral("/source/项目"), QStringLiteral("/source/项目/数据.bin")}));
    const QStringList moveTreeSelection{QStringLiteral("/source/tree-move-root.txt"),
                                        QStringLiteral("/source/tree-source/tree-move-child.txt")};
    const auto moveTarget = QStringLiteral("/source/cut-destination");
    QVERIFY(!source.moveEntriesToDirectory(moveTreeSelection, QStringLiteral("/target"), moveTarget));
    QVERIFY(source.moveEntriesToDirectory(moveTreeSelection, source.path(), moveTarget));
    QTRY_VERIFY(!source.mutationPending() && source.state() == Pane::State::Ready);
    QVERIFY(!source.mutationFailed());
    QTRY_VERIFY(sourceTree->isVisibleTreeEntry("/source/tree-source/tree-child.txt"));
    QVERIFY(!sourceTree->isVisibleTreeEntry("/source/tree-source/tree-move-child.txt"));
    source.close();
    target.close();
    QTRY_COMPARE(controller.transferBatches().size(), 11);
    const auto completed = [&controller] {
        return std::ranges::all_of(controller.transferBatches(), [](const QVariant &batch) {
            return batch.toMap().value(QStringLiteral("status")).toString() == QStringLiteral("completed");
        });
    };
    QTRY_VERIFY_WITH_TIMEOUT(completed(), 15'000);
    QFile downloaded(localDrop + QStringLiteral("/readme.txt"));
    QVERIFY(downloaded.open(QIODevice::ReadOnly));
    QCOMPARE(downloaded.readAll(), QByteArrayLiteral("source fixture"));
    QVERIFY(!QFile::exists(localDirectory + QStringLiteral("/readme.txt")));
    QFile localCopy(localDirectory + QStringLiteral("/upload (copy).txt"));
    QVERIFY(localCopy.open(QIODevice::ReadOnly));
    QCOMPARE(localCopy.readAll(), QByteArrayLiteral("workspace upload"));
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
