#include "application/sftp/SftpArchive.h"
#include "application/sftp/SftpClient.h"
#include "application/sftp/SftpExternalEdit.h"
#include "application/sftp/SftpSession.h"
#include "application/sftp/SftpTextEdit.h"
#include "application/sftp/TransferBatchCoordinator.h"
#include "application/sftp/TransferredSourceTrees.h"

#include <QDir>
#include <QElapsedTimer>
#include <QFile>
#include <QFileInfo>
#include <QScopeGuard>
#include <QSignalSpy>
#include <QTemporaryDir>
#include <QTest>
#include <QUuid>

#include <algorithm>
#include <atomic>
#include <mutex>
#include <optional>
#include <ranges>
#include <span>
#include <string>
#include <type_traits>
#include <unordered_map>
#include <unordered_set>
#include <utility>
#include <vector>

namespace
{

static_assert(std::is_nothrow_move_constructible_v<ztermy::sftp::TransferBatchReceipt>);

struct RemoteState final
{
    std::mutex mutex;
    std::unordered_set<std::string> directories{"/"};
    std::unordered_set<std::string> symlinks;
    std::unordered_map<std::string, std::vector<char>> files;
};

class BatchClient final : public ztermy::sftp::SftpClient
{
public:
    explicit BatchClient(std::shared_ptr<RemoteState> state) : m_state(std::move(state)) {}

    std::expected<std::string, ztermy::ssh::SshTransportError> canonicalizePath(const std::string_view remotePath,
                                                                                const std::stop_token &) override
    {
        return std::string(remotePath);
    }
    std::expected<std::vector<ztermy::sftp::DirectoryEntry>, ztermy::ssh::SshTransportError>
    listDirectory(const std::string_view path, const std::stop_token &) override
    {
        using namespace ztermy::sftp;
        std::scoped_lock lock(m_state->mutex);
        std::vector<DirectoryEntry> entries;
        const auto append = [&](const std::string &child, const EntryType type, const std::size_t size) {
            if (child != path && parentRemotePath(child) == path)
                entries.push_back({.name = child.substr(child.find_last_of('/') + 1),
                                   .remotePath = child,
                                   .type = type,
                                   .size = size});
        };
        for (const auto &child : m_state->directories)
            append(child, EntryType::Directory, 0);
        for (const auto &child : m_state->symlinks)
            append(child, EntryType::SymbolicLink, 0);
        for (const auto &[child, bytes] : m_state->files)
            append(child, EntryType::RegularFile, bytes.size());
        return entries;
    }
    std::expected<std::optional<ztermy::sftp::DirectoryEntry>, ztermy::ssh::SshTransportError>
    statEntry(const std::string_view remotePath, const std::stop_token &) override
    {
        std::scoped_lock lock(m_state->mutex);
        const std::string path(remotePath);
        if (m_state->directories.contains(path))
        {
            return ztermy::sftp::DirectoryEntry{.remotePath = path, .type = ztermy::sftp::EntryType::Directory};
        }
        if (const auto file = m_state->files.find(path); file != m_state->files.end())
        {
            return ztermy::sftp::DirectoryEntry{.remotePath = path,
                                                .type = ztermy::sftp::EntryType::RegularFile,
                                                .size = file->second.size()};
        }
        return std::optional<ztermy::sftp::DirectoryEntry>{};
    }
    std::expected<void, ztermy::ssh::SshTransportError> createDirectory(const std::string_view remotePath,
                                                                        const std::stop_token &) override
    {
        std::scoped_lock lock(m_state->mutex);
        m_state->directories.emplace(remotePath);
        return {};
    }
    std::expected<void, ztermy::ssh::SshTransportError> renameEntry(const std::string_view sourcePath,
                                                                    const std::string_view destinationPath, bool,
                                                                    const std::stop_token &) override
    {
        std::scoped_lock lock(m_state->mutex);
        const auto source = m_state->files.find(std::string(sourcePath));
        if (source == m_state->files.end())
        {
            return std::unexpected(
                ztermy::ssh::SshTransportError{.kind = ztermy::ssh::SshTransportErrorKind::ProtocolError});
        }
        m_state->files.insert_or_assign(std::string(destinationPath), std::move(source->second));
        m_state->files.erase(source);
        return {};
    }
    std::expected<void, ztermy::ssh::SshTransportError> removeEntry(const std::string_view remotePath, bool directory,
                                                                    const std::stop_token &) override
    {
        std::scoped_lock lock(m_state->mutex);
        if (directory)
        {
            m_state->directories.erase(std::string(remotePath));
        }
        else
        {
            m_state->files.erase(std::string(remotePath));
        }
        return {};
    }
    std::expected<void, ztermy::ssh::SshTransportError> openFileForRead(const std::string_view remotePath,
                                                                        const std::stop_token &) override
    {
        std::scoped_lock lock(m_state->mutex);
        m_openPath = std::string(remotePath);
        m_offset = 0;
        return {};
    }
    std::expected<void, ztermy::ssh::SshTransportError> openFileForWrite(const std::string_view remotePath, bool,
                                                                         const std::stop_token &) override
    {
        m_openPath = std::string(remotePath);
        m_buffer.clear();
        m_offset = 0;
        return {};
    }
    std::expected<std::size_t, ztermy::ssh::SshTransportError> readFile(const std::span<char> output,
                                                                        const std::stop_token &) override
    {
        std::scoped_lock lock(m_state->mutex);
        const auto file = m_state->files.find(m_openPath);
        if (file == m_state->files.end())
        {
            return 0U;
        }
        const std::size_t count = std::min(output.size(), file->second.size() - m_offset);
        std::ranges::copy_n(file->second.begin() + static_cast<std::ptrdiff_t>(m_offset),
                            static_cast<std::ptrdiff_t>(count), output.begin());
        m_offset += count;
        return count;
    }
    std::expected<void, ztermy::ssh::SshTransportError> writeFile(const std::span<const char> input,
                                                                  const std::stop_token &) override
    {
        m_buffer.insert(m_buffer.end(), input.begin(), input.end());
        return {};
    }
    std::expected<void, ztermy::ssh::SshTransportError> closeFile(const std::stop_token &) override
    {
        if (!m_openPath.empty() && !m_buffer.empty())
        {
            std::scoped_lock lock(m_state->mutex);
            m_state->files.insert_or_assign(m_openPath, m_buffer);
        }
        m_openPath.clear();
        m_buffer.clear();
        return {};
    }

private:
    std::shared_ptr<RemoteState> m_state;
    std::string m_openPath;
    std::vector<char> m_buffer;
    std::size_t m_offset = 0;
};

[[nodiscard]] ztermy::sftp::SftpClientFactory factory(const std::shared_ptr<RemoteState> &state)
{
    return [state](ztermy::ssh::SshConnectionRequest &, const ztermy::ssh::SshConnectionCallbacks &,
                   const std::stop_token &)
               -> std::expected<std::unique_ptr<ztermy::sftp::SftpClient>, ztermy::ssh::SshBootstrapError> {
        return std::make_unique<BatchClient>(state);
    };
}

[[nodiscard]] ztermy::sftp::TransferRequestProvider provider()
{
    return []() -> std::expected<ztermy::ssh::SshConnectionRequest, ztermy::sftp::TransferCredentialError> {
        return ztermy::ssh::SshConnectionRequest{};
    };
}

struct RealHostConfiguration final
{
    QString host;
    QString username;
    QString privateKeyPath;
    QString expectedFingerprint;
    std::uint16_t port = 22;
};

[[nodiscard]] std::optional<RealHostConfiguration> realHostConfiguration()
{
    if (qEnvironmentVariable("ZTERMY_TEST_SFTP_RECURSIVE") != QStringLiteral("1"))
    {
        return std::nullopt;
    }

    const QString host = qEnvironmentVariable("ZTERMY_TEST_SSH_HOST");
    const QString username = qEnvironmentVariable("ZTERMY_TEST_SSH_USERNAME");
    const QString privateKeyPath = qEnvironmentVariable("ZTERMY_TEST_SSH_PRIVATE_KEY");
    const QString expectedFingerprint = qEnvironmentVariable("ZTERMY_TEST_SSH_EXPECTED_FINGERPRINT");
    if (host.isEmpty() || username.isEmpty() || privateKeyPath.isEmpty() || expectedFingerprint.isEmpty())
    {
        return std::nullopt;
    }

    bool validPort = false;
    const int configuredPort = qEnvironmentVariableIntValue("ZTERMY_TEST_SSH_PORT", &validPort);
    return RealHostConfiguration{
        .host = host,
        .username = username,
        .privateKeyPath = privateKeyPath,
        .expectedFingerprint = expectedFingerprint,
        .port = validPort && configuredPort > 0 && configuredPort <= 65'535 ? static_cast<std::uint16_t>(configuredPort)
                                                                            : std::uint16_t{22},
    };
}

[[nodiscard]] ztermy::sftp::TransferRequestProvider realHostProvider(const RealHostConfiguration &configuration,
                                                                     const QString &knownHostsPath)
{
    return
        [configuration,
         knownHostsPath]() -> std::expected<ztermy::ssh::SshConnectionRequest, ztermy::sftp::TransferCredentialError> {
            return ztermy::ssh::SshConnectionRequest{
                .host = configuration.host,
                .port = configuration.port,
                .username = configuration.username,
                .authentication = ztermy::ssh::SshAuthenticationMethod::PrivateKey,
                .privateKeyPath = configuration.privateKeyPath,
                .knownHostsPath = knownHostsPath,
            };
        };
}

[[nodiscard]] ztermy::sftp::SftpClientFactory
realHostFactory(const QString &expectedFingerprint, const std::shared_ptr<std::atomic_bool> &fingerprintMismatch)
{
    return [expectedFingerprint, fingerprintMismatch](ztermy::ssh::SshConnectionRequest &request,
                                                      const ztermy::ssh::SshConnectionCallbacks &,
                                                      const std::stop_token &stopToken) {
        const ztermy::ssh::SshConnectionCallbacks callbacks{
            .phaseChanged = {},
            .confirmUnknownHostKey =
                [expectedFingerprint, fingerprintMismatch](const QString &, const QString &,
                                                           const QString &fingerprint) {
                    if (fingerprint != expectedFingerprint)
                    {
                        fingerprintMismatch->store(true);
                        return ztermy::ssh::UnknownHostKeyDecision::Reject;
                    }
                    return ztermy::ssh::UnknownHostKeyDecision::AcceptOnce;
                },
            .hostKeyChanged = {},
        };
        auto client = ztermy::sftp::createSftpClient(request, callbacks, stopToken);
        if (!client)
        {
            qInfo() << "SFTP client bootstrap failed: failure" << static_cast<int>(client.error().failure) << "reason"
                    << static_cast<int>(client.error().reason);
        }
        return client;
    };
}

[[nodiscard]] std::optional<ztermy::sftp::TransferBatchStatus>
batchStatus(const ztermy::sftp::TransferBatchCoordinator &coordinator, const std::string_view batchId)
{
    const auto batches = coordinator.snapshot();
    const auto batch = std::ranges::find(*batches, batchId, &ztermy::sftp::TransferBatch::id);
    if (batch == batches->end())
    {
        return std::nullopt;
    }
    return batch->status;
}

[[nodiscard]] std::optional<ztermy::sftp::TransferBatchStatus>
waitForBatchTerminalStatus(const ztermy::sftp::TransferBatchCoordinator &coordinator, const std::string_view batchId,
                           const int timeoutMilliseconds)
{
    QElapsedTimer timer;
    timer.start();
    auto status = batchStatus(coordinator, batchId);
    while (timer.elapsed() < timeoutMilliseconds
           && (!status
               || (*status != ztermy::sftp::TransferBatchStatus::Completed
                   && *status != ztermy::sftp::TransferBatchStatus::Failed)))
    {
        QTest::qWait(25);
        status = batchStatus(coordinator, batchId);
    }
    return status;
}

void reportBatchFailure(const ztermy::sftp::TransferBatchCoordinator &coordinator, const std::string_view batchId)
{
    const auto batches = coordinator.snapshot();
    const auto batch = std::ranges::find(*batches, batchId, &ztermy::sftp::TransferBatch::id);
    if (batch == batches->end())
    {
        qInfo() << "Missing transfer batch";
        return;
    }
    qInfo() << "Transfer batch status" << static_cast<int>(batch->status) << "entries" << batch->entries.size();
    for (const auto &entry : batch->entries)
    {
        if (!entry.errorCode.empty() || entry.status != ztermy::sftp::TransferPlanEntryStatus::Completed)
        {
            qInfo().noquote() << "Entry" << QString::fromStdString(entry.relativePath) << "status"
                              << static_cast<int>(entry.status) << "error" << QString::fromStdString(entry.errorCode);
        }
    }
}

} // namespace

class TransferBatchCoordinatorTests final : public QObject
{
    Q_OBJECT

private slots:
    void plansMaterializesAndCompletesRecursiveUpload();
    void copiesMultipleRemoteRootsIncludingEmptyDirectories();
    void copiesLocalFolderAndFileRootsWithoutConnecting();
    void deliversCancellationOnceForTheRequestedBatch();
    void verifiesRemoteContentAtTheCommittedDestination();
    void refusesToCopyFolderIntoItself();
    void rejectsInvalidAndDuplicateBatchRequests();
    void recursivelyUploadsAndDownloadsOnRealHost();
    void copiesBetweenLoopbackSftpServers();
    void packedDownloadsUseExistingBatchQueue();
};

void TransferBatchCoordinatorTests::copiesLocalFolderAndFileRootsWithoutConnecting()
{
    using namespace ztermy::sftp;
    QTemporaryDir fixture;
    QVERIFY(fixture.isValid());
    const QString source = fixture.filePath(QStringLiteral("from"));
    const QString target = fixture.filePath(QStringLiteral("to"));
    QVERIFY(QDir().mkpath(source + QStringLiteral("/项目/empty")));
    QVERIFY(QDir().mkpath(target + QStringLiteral("/项目")));
    const auto write = [](const QString &path, const QByteArray &bytes) {
        QFile file(path);
        return file.open(QIODevice::WriteOnly) && file.write(bytes) == bytes.size();
    };
    const auto read = [](const QString &path) {
        QFile file(path);
        return file.open(QIODevice::ReadOnly) ? file.readAll() : QByteArray{};
    };
    QVERIFY(write(source + QStringLiteral("/项目/资料.txt"), "local fixture"));
    QVERIFY(write(source + QStringLiteral("/single.txt"), "another root"));
    QVERIFY(write(target + QStringLiteral("/项目/资料.txt"), "keep original"));
    std::atomic_int connections = 0;
    const SftpClientFactory noSsh =
        [&connections](auto &, const auto &,
                       const auto &) -> std::expected<std::unique_ptr<SftpClient>, ztermy::ssh::SshBootstrapError> {
        ++connections;
        return std::unexpected(ztermy::ssh::SshBootstrapError{});
    };
    TransferManager manager(1, noSsh);
    TransferBatchCoordinator coordinator(manager, noSsh);
    QSignalSpy conflicts(&manager, &TransferManager::conflictRequired);
    std::vector<TransferBatchReceipt> receipts;
    QVERIFY(coordinator.enqueue({.batchId = "local-batch",
                                 .displayName = "Copy two roots",
                                 .destinationRoot = target.toUtf8().toStdString(),
                                 .sourceRoots = {(source + QStringLiteral("/项目")).toUtf8().toStdString(),
                                                 (source + QStringLiteral("/single.txt")).toUtf8().toStdString()},
                                 .direction = TransferBatchDirection::LocalCopy},
                                {}, "utf-8", {}, "utf-8", [&receipts](const TransferBatchReceipt &receipt) {
                                    receipts.push_back(receipt);
                                }));
    QTRY_COMPARE(conflicts.size(), 1);
    QVERIFY(receipts.empty());
    QCOMPARE(read(target + QStringLiteral("/项目/资料.txt")), QByteArrayLiteral("keep original"));
    const QString fixed = target + QStringLiteral("/项目/副本.txt");
    manager.resolveConflict(conflicts.front().at(0).toString(), ConflictAction::Rename, fixed);
    QTRY_COMPARE(coordinator.snapshot()->front().status, TransferBatchStatus::Completed);
    QTRY_COMPARE(receipts.size(), 1U);
    const auto &receipt = receipts.front();
    QCOMPARE(receipt.batch.id, std::string("local-batch"));
    QCOMPARE(receipt.batch.status, TransferBatchStatus::Completed);
    QCOMPARE(summarizeTransferBatch(receipt.batch).completedCount, receipt.batch.entries.size());
    QCOMPARE(receipt.writtenFiles.size(), 2U);
    QVERIFY(std::ranges::any_of(receipt.writtenFiles, [&fixed](const auto &destination) {
        return destination == fixed.toUtf8().toStdString();
    }));
    QCOMPARE(read(fixed), QByteArrayLiteral("local fixture"));
    QCOMPARE(read(target + QStringLiteral("/single.txt")), QByteArrayLiteral("another root"));
    QVERIFY(QDir(target + QStringLiteral("/项目/empty")).exists());
    QCOMPARE(connections.load(), 0);
    QCOMPARE(manager.snapshot()->size(), 2U);
    QCOMPARE(coordinator.snapshot()->front().direction, TransferBatchDirection::LocalCopy);
    auto verified = verifyWrittenTransferTrees(receipt, nullptr, nullptr, {});
    QCOMPARE(verified.size(), 2U);
    QVERIFY(write(fixed, "changed value")); // Same length as "local fixture".
    verified = verifyWrittenTransferTrees(receipt, nullptr, nullptr, {});
    QCOMPARE(verified.size(), 1U);
    QCOMPARE(verified.front().root, (source + QStringLiteral("/single.txt")).toUtf8().toStdString());
    QVERIFY(write(fixed, "local fixture"));
    QVERIFY(QDir().rmdir(target + QStringLiteral("/项目/empty")));
    QCOMPARE(verifyWrittenTransferTrees(receipt, nullptr, nullptr, {}).size(), 1U);
    const auto cleanup = finishTransferredLocalMove(receipt, nullptr, {});
    QCOMPARE(cleanup.removedRoots, std::vector<std::string>{(source + QStringLiteral("/single.txt")).toStdString()});
    QVERIFY(cleanup.recoveryPaths.empty());
    QVERIFY(QFile::exists(source + QStringLiteral("/项目/资料.txt")));
    QVERIFY(!QFile::exists(source + QStringLiteral("/single.txt")));
    QCOMPARE(read(target + QStringLiteral("/single.txt")), QByteArrayLiteral("another root"));
}

void TransferBatchCoordinatorTests::deliversCancellationOnceForTheRequestedBatch()
{
    using namespace ztermy::sftp;
    QTemporaryDir fixture;
    QVERIFY(fixture.isValid());
    const QString source = fixture.filePath(QStringLiteral("source"));
    QVERIFY(QDir().mkpath(source));
    TransferManager manager;
    TransferBatchCoordinator coordinator(manager);
    std::vector<TransferBatchReceipt> receipts;
    QVERIFY(coordinator.enqueue({.batchId = "cancel-copy",
                                 .displayName = "Cancel fixture",
                                 .destinationRoot = fixture.path().toStdString(),
                                 .sourceRoots = {source.toStdString()},
                                 .direction = TransferBatchDirection::LocalCopy},
                                {}, "utf-8", {}, "utf-8", [&receipts](const TransferBatchReceipt &receipt) {
                                    receipts.push_back(receipt);
                                }));
    coordinator.cancel(QStringLiteral("cancel-copy"));
    QTRY_COMPARE(receipts.size(), 1U);
    QCOMPARE(receipts.front().batch.id, std::string("cancel-copy"));
    QCOMPARE(receipts.front().batch.status, TransferBatchStatus::Cancelled);
    QVERIFY(receipts.front().writtenFiles.empty());
    coordinator.retry(QStringLiteral("cancel-copy"));
    coordinator.cancel(QStringLiteral("cancel-copy"));
    QCoreApplication::sendPostedEvents(&coordinator, QEvent::MetaCall);
    QCOMPARE(receipts.size(), 1U);
}

void TransferBatchCoordinatorTests::refusesToCopyFolderIntoItself()
{
    using namespace ztermy::sftp;
    QTemporaryDir fixture;
    QVERIFY(fixture.isValid());
    const QString source = fixture.filePath(QStringLiteral("folder"));
    const QString target = fixture.filePath(QStringLiteral("folder/sub"));
    QVERIFY(QDir().mkpath(target));
    TransferManager manager;
    TransferBatchCoordinator coordinator(manager);
    QVERIFY(coordinator.enqueue({.batchId = "self-copy",
                                 .displayName = "Copy folder",
                                 .destinationRoot = target.toUtf8().toStdString(),
                                 .sourceRoots = {source.toUtf8().toStdString()},
                                 .direction = TransferBatchDirection::LocalCopy},
                                {}, "utf-8"));
    QTRY_COMPARE(coordinator.snapshot()->front().status, TransferBatchStatus::Failed);
    QCOMPARE(coordinator.snapshot()->front().discoveryErrorCode, std::string("local-copy-target"));
    QVERIFY(manager.snapshot()->empty());
    QVERIFY(!QFileInfo::exists(target + QStringLiteral("/folder")));
}

void TransferBatchCoordinatorTests::verifiesRemoteContentAtTheCommittedDestination()
{
    using namespace ztermy::sftp;
    const auto source = std::make_shared<RemoteState>();
    const auto target = std::make_shared<RemoteState>();
    source->directories.emplace("/input");
    target->directories.emplace("/output");
    source->files["/input/name"] = {'a', 'b'};
    target->files["/output/name"] = {'c', 'd'};
    target->files["/output/renamed"] = {'a', 'b'};
    BatchClient from(source);
    BatchClient to(target);
    const TransferBatchReceipt receipt{
        .batch = {.id = "verify",
                  .endpointId = "source",
                  .destinationEndpointId = "target",
                  .displayName = "Verify fixture",
                  .destinationRoot = "/output",
                  .sourceRoots = {"/input/name"},
                  .entries = {{.id = "file",
                               .relativePath = "name",
                               .sourcePath = "/input/name",
                               .childTaskId = "verify:file",
                               .status = TransferPlanEntryStatus::Completed,
                               .totalBytes = 2,
                               .transferredBytes = 2}},
                  .direction = TransferBatchDirection::RemoteCopy,
                  .status = TransferBatchStatus::Completed},
        .writtenFiles = {{"verify:file", "/output/renamed"}},
    };
    QCOMPARE(verifyWrittenTransferTrees(receipt, &from, &to, {}).size(), 1U);
    source->files.at("/input/name") = {'x', 'y'}; // No size or modification-time change.
    QVERIFY(verifyWrittenTransferTrees(receipt, &from, &to, {}).empty());
    QCOMPARE(target->files.at("/output/renamed"), (std::vector<char>{'a', 'b'}));
    QVERIFY(verifyWrittenTransferTrees(receipt, &from, nullptr, {}).empty());

    const auto changed = finishTransferredRemoteMove(receipt, from, &to, {});
    QVERIFY(changed.removedRoots.empty() && changed.recoveryPaths.empty());
    QCOMPARE(source->files.size(), 1U);
    QCOMPARE(source->files.at("/input/name"), (std::vector<char>{'x', 'y'}));
    source->files.at("/input/name") = {'a', 'b'};

    // A separately authenticated endpoint can still resolve to the same file.
    auto aliasReceipt = receipt;
    aliasReceipt.writtenFiles.insert("verify:file", "/input/name");
    BatchClient alias(source);
    const auto aliased = finishTransferredRemoteMove(aliasReceipt, from, &alias, {});
    QVERIFY(aliased.removedRoots.empty() && aliased.recoveryPaths.empty());
    QCOMPARE(source->files.size(), 1U);
    QCOMPARE(source->files.at("/input/name"), (std::vector<char>{'a', 'b'}));

    const auto finished = finishTransferredRemoteMove(receipt, from, &to, {});
    QCOMPARE(finished.removedRoots, std::vector<std::string>{"/input/name"});
    QVERIFY(finished.recoveryPaths.empty());
    QVERIFY(source->files.empty());
    QCOMPARE(target->files.at("/output/renamed"), (std::vector<char>{'a', 'b'}));
}

void TransferBatchCoordinatorTests::copiesMultipleRemoteRootsIncludingEmptyDirectories()
{
    using namespace ztermy::sftp;
    const auto source = std::make_shared<RemoteState>();
    source->directories.insert({"/from", "/from/project", "/from/project/empty"});
    source->files["/from/project/data"] = {'d', 'a', 't', 'a'};
    source->files["/from/readme"] = {'o', 'k'};
    source->symlinks.insert("/from/project/link");
    const auto target = std::make_shared<RemoteState>();
    target->directories.insert("/to");
    target->files["/to/readme"] = {'o', 'l', 'd'};
    SftpClientFactory route = [source, target](auto &request, const auto &callbacks, const auto &stopToken) {
        return factory(request.host == QStringLiteral("source") ? source : target)(request, callbacks, stopToken);
    };
    const auto endpoint = [](const QString &host) -> TransferRequestProvider {
        return [host]() -> std::expected<ztermy::ssh::SshConnectionRequest, TransferCredentialError> {
            return ztermy::ssh::SshConnectionRequest{.host = host};
        };
    };
    TransferManager manager(1, route);
    TransferBatchCoordinator coordinator(manager, route);
    QSignalSpy conflicts(&manager, &TransferManager::conflictRequired);
    std::vector<TransferBatchReceipt> receipts;
    TransferPlanRequest request{.batchId = "dual-copy",
                                .endpointId = "source",
                                .destinationEndpointId = "target",
                                .displayName = "Copy fixture",
                                .destinationRoot = "/to",
                                .sourceRoots = {"/from/project", "/from/readme"},
                                .direction = TransferBatchDirection::RemoteCopy};
    QVERIFY(coordinator.enqueue(request, endpoint(QStringLiteral("source")), "utf-8",
                                endpoint(QStringLiteral("target")), "gb18030",
                                [&receipts](const TransferBatchReceipt &receipt) {
                                    receipts.push_back(receipt);
                                }));
    QTRY_COMPARE(conflicts.size(), 1);
    QVERIFY(receipts.empty());
    manager.resolveConflict(conflicts.front().at(0).toString(), ConflictAction::Skip);
    QTRY_COMPARE_WITH_TIMEOUT(coordinator.snapshot()->front().status, TransferBatchStatus::Completed, 5000);
    QTRY_COMPARE(receipts.size(), 1U);
    QCOMPARE(summarizeTransferBatch(receipts.front().batch).skippedCount, 2U);
    QCOMPARE(summarizeTransferBatch(receipts.front().batch).transferredBytes, 4U);
    QCOMPARE(receipts.front().writtenFiles.size(), 1U);
    QCOMPARE(receipts.front().writtenFiles.cbegin().value(), std::string("/to/project/data"));
    QVERIFY(deliveredTransferSourceRoots(receipts.front().batch).empty());
    const auto tasks = manager.snapshot();
    QCOMPARE(tasks->size(), 2U);
    for (const auto &task : *tasks)
    {
        QCOMPARE(task.direction, TransferDirection::RemoteCopy);
        QCOMPARE(task.destinationEndpointId, std::string("target"));
        QCOMPARE(task.destinationFilenameEncoding, std::string("gb18030"));
        QVERIFY(coordinator.ownsChildTask(task.id));
    }
    std::scoped_lock lock(source->mutex, target->mutex);
    QVERIFY(!source->directories.contains("/to/project"));
    QVERIFY(!target->directories.contains("/from/project"));
    QVERIFY(target->directories.contains("/to/project/empty"));
    QVERIFY(!target->files.contains("/to/project/link"));
    QCOMPARE(target->files.at("/to/project/data"), source->files.at("/from/project/data"));
    QCOMPARE(target->files.at("/to/readme"), (std::vector<char>{'o', 'l', 'd'}));
}

void TransferBatchCoordinatorTests::plansMaterializesAndCompletesRecursiveUpload()
{
    using namespace ztermy::sftp;
    QTemporaryDir temporary;
    QVERIFY(temporary.isValid());
    const QString root = temporary.filePath(QStringLiteral("project"));
    QVERIFY(QDir().mkpath(root + QStringLiteral("/empty")));
    QFile file(root + QStringLiteral("/data.txt"));
    QVERIFY(file.open(QIODevice::WriteOnly));
    QCOMPARE(file.write("recursive"), 9);
    file.close();

    const auto state = std::make_shared<RemoteState>();
    TransferManager manager(2, factory(state));
    TransferBatchCoordinator coordinator(manager, factory(state));
    TransferPlanRequest request{.batchId = "batch-upload",
                                .endpointId = "profile-1",
                                .displayName = "Upload project",
                                .destinationRoot = "/upload",
                                .sourceRoots = {root.toStdString()},
                                .direction = TransferBatchDirection::Upload};
    auto queued = coordinator.enqueue(std::move(request), provider(), "utf-8");
    QVERIFY(queued.has_value());
    QTRY_COMPARE_WITH_TIMEOUT(coordinator.snapshot()->front().status, TransferBatchStatus::Completed, 5000);

    const auto batch = coordinator.snapshot()->front();
    const auto child = std::ranges::find_if(batch.entries, [](const TransferPlanEntry &entry) {
        return !entry.childTaskId.empty();
    });
    QVERIFY(child != batch.entries.end());
    QVERIFY(coordinator.ownsChildTask(child->childTaskId));
    QVERIFY(!coordinator.automaticConflictPolicy(child->childTaskId).has_value());
    coordinator.setConflictPolicyForChild(child->childTaskId, TransferConflictPolicy::Skip, true);
    QCOMPARE(coordinator.automaticConflictPolicy(child->childTaskId), TransferConflictPolicy::Skip);

    std::scoped_lock lock(state->mutex);
    QVERIFY(state->directories.contains("/upload/project"));
    QVERIFY(state->directories.contains("/upload/project/empty"));
    const auto uploaded = state->files.find("/upload/project/data.txt");
    QVERIFY(uploaded != state->files.end());
    QCOMPARE(std::string(uploaded->second.begin(), uploaded->second.end()), "recursive");
    manager.shutdown();
}

void TransferBatchCoordinatorTests::rejectsInvalidAndDuplicateBatchRequests()
{
    using namespace ztermy::sftp;
    const auto state = std::make_shared<RemoteState>();
    TransferManager manager(1, factory(state));
    TransferBatchCoordinator coordinator(manager, factory(state));
    TransferPlanRequest invalid;
    QCOMPARE(coordinator.enqueue(std::move(invalid), provider(), "utf-8").error(),
             TransferBatchCoordinatorError::InvalidRequest);

    TransferPlanRequest request{.batchId = "duplicate",
                                .endpointId = "profile-1",
                                .displayName = "Missing source",
                                .destinationRoot = "/upload",
                                .sourceRoots = {"Z:/ztermy-missing-source"},
                                .direction = TransferBatchDirection::Upload};
    QVERIFY(coordinator.enqueue(request, provider(), "utf-8").has_value());
    QCOMPARE(coordinator.enqueue(std::move(request), provider(), "utf-8").error(),
             TransferBatchCoordinatorError::Capacity);
    QTRY_VERIFY_WITH_TIMEOUT(coordinator.snapshot()->front().status == TransferBatchStatus::Failed, 5000);
    manager.shutdown();
}

void TransferBatchCoordinatorTests::recursivelyUploadsAndDownloadsOnRealHost()
{
    using namespace ztermy::sftp;
    const auto configuration = realHostConfiguration();
    if (!configuration)
    {
        QSKIP("Set ZTERMY_TEST_SFTP_RECURSIVE=1 and the real-host private-key variables to run this gate");
    }

    QTemporaryDir temporary;
    QVERIFY(temporary.isValid());
    const QString uniqueName = QStringLiteral("ztermy-v212-%1").arg(QUuid::createUuid().toString(QUuid::Id128));
    const QString sourceRoot = temporary.filePath(uniqueName);
    const QString unicodeDirectory = sourceRoot + QStringLiteral("/中文目录");
    QVERIFY(QDir().mkpath(unicodeDirectory));
    QVERIFY(QDir().mkpath(sourceRoot + QStringLiteral("/empty")));

    QFile rootFile(sourceRoot + QStringLiteral("/root.txt"));
    QVERIFY(rootFile.open(QIODevice::WriteOnly));
    QCOMPARE(rootFile.write("ztermy recursive root\n"), 22);
    rootFile.close();
    QFile unicodeFile(unicodeDirectory + QStringLiteral("/内容.txt"));
    QVERIFY(unicodeFile.open(QIODevice::WriteOnly));
    const QByteArray unicodePayload = QStringLiteral("递归 SFTP 往返\n").toUtf8();
    QCOMPARE(unicodeFile.write(unicodePayload), unicodePayload.size());
    unicodeFile.close();

    const auto mismatch = std::make_shared<std::atomic_bool>(false);
    const auto clientFactory = realHostFactory(configuration->expectedFingerprint, mismatch);
    const auto requestProvider =
        realHostProvider(*configuration, temporary.filePath(QStringLiteral("known_hosts.json")));
    const std::string remoteRoot = QStringLiteral("/tmp/%1").arg(uniqueName).toStdString();
    const std::string remoteUnicodeDirectory = remoteRoot + "/中文目录";

    auto cleanup = qScopeGuard([&] {
        auto request = requestProvider();
        if (!request)
        {
            return;
        }
        auto client = clientFactory(*request, {}, {});
        if (!client)
        {
            return;
        }
        const auto remove = [&client](const std::string_view path, const bool directory) {
            if (const auto removed = (*client)->removeEntry(path, directory, {}); !removed)
            {
                qInfo() << "Real-host fixture cleanup skipped an entry: kind" << static_cast<int>(removed.error().kind);
            }
        };
        remove(remoteUnicodeDirectory + "/内容.txt", false);
        remove(remoteRoot + "/root.txt", false);
        remove(remoteRoot + "/empty", true);
        remove(remoteUnicodeDirectory, true);
        remove(remoteRoot, true);
    });

    TransferManager manager(2, clientFactory);
    TransferBatchCoordinator coordinator(manager, clientFactory);
    QString planningError;
    connect(&coordinator, &TransferBatchCoordinator::planningCompleted, &coordinator,
            [&planningError](const TransferBatchPlanningOutcomePtr &outcome) {
                if (outcome && !outcome->errorCode.empty())
                {
                    planningError = QString::fromStdString(outcome->errorCode);
                }
            });
    TransferPlanRequest upload{
        .batchId = "real-upload",
        .endpointId = "real-host",
        .displayName = "Recursive real-host upload",
        .destinationRoot = "/tmp",
        .sourceRoots = {sourceRoot.toStdString()},
        .direction = TransferBatchDirection::Upload,
    };
    QVERIFY(coordinator.enqueue(std::move(upload), requestProvider, "utf-8").has_value());
    const auto uploadStatus = waitForBatchTerminalStatus(coordinator, "real-upload", 30'000);
    if (uploadStatus != TransferBatchStatus::Completed)
    {
        reportBatchFailure(coordinator, "real-upload");
        qInfo().noquote() << "Planning error" << planningError;
        QFAIL("Recursive real-host upload did not complete");
    }
    QVERIFY(!mismatch->load());

    const QString downloadRoot = temporary.filePath(QStringLiteral("download"));
    QVERIFY(QDir().mkpath(downloadRoot));
    TransferPlanRequest download{
        .batchId = "real-download",
        .endpointId = "real-host",
        .displayName = "Recursive real-host download",
        .destinationRoot = downloadRoot.toStdString(),
        .sourceRoots = {remoteRoot},
        .direction = TransferBatchDirection::Download,
    };
    planningError.clear();
    QVERIFY(coordinator.enqueue(std::move(download), requestProvider, "utf-8").has_value());
    const auto downloadStatus = waitForBatchTerminalStatus(coordinator, "real-download", 30'000);
    if (downloadStatus != TransferBatchStatus::Completed)
    {
        reportBatchFailure(coordinator, "real-download");
        qInfo().noquote() << "Planning error" << planningError;
        QFAIL("Recursive real-host download did not complete");
    }
    QVERIFY(!mismatch->load());

    QFile downloadedRoot(downloadRoot + QLatin1Char('/') + uniqueName + QStringLiteral("/root.txt"));
    QVERIFY(downloadedRoot.open(QIODevice::ReadOnly));
    QCOMPARE(downloadedRoot.readAll(), QByteArrayLiteral("ztermy recursive root\n"));
    QFile downloadedUnicode(downloadRoot + QLatin1Char('/') + uniqueName + QStringLiteral("/中文目录/内容.txt"));
    QVERIFY(downloadedUnicode.open(QIODevice::ReadOnly));
    QCOMPARE(downloadedUnicode.readAll(), unicodePayload);
    QVERIFY(QDir(downloadRoot + QLatin1Char('/') + uniqueName + QStringLiteral("/empty")).exists());
    manager.shutdown();
}

void TransferBatchCoordinatorTests::copiesBetweenLoopbackSftpServers()
{
    using namespace ztermy::sftp;
    if (qEnvironmentVariable("ZTERMY_TEST_SFTP_DUAL_LOOPBACK") != QStringLiteral("1"))
        QSKIP("Run tests/fixtures/sftp_dual_loopback.py to start the isolated endpoints");

    const auto fixtureEndpoint = [](const char *port, const char *fingerprint) {
        return RealHostConfiguration{.host = QStringLiteral("127.0.0.1"),
                                     .username = QStringLiteral("fixture"),
                                     .privateKeyPath = qEnvironmentVariable("ZTERMY_LOOPBACK_CLIENT_KEY"),
                                     .expectedFingerprint = qEnvironmentVariable(fingerprint),
                                     .port = static_cast<std::uint16_t>(qEnvironmentVariableIntValue(port))};
    };
    const auto source = fixtureEndpoint("ZTERMY_LOOPBACK_SOURCE_PORT", "ZTERMY_LOOPBACK_SOURCE_FINGERPRINT");
    const auto target = fixtureEndpoint("ZTERMY_LOOPBACK_TARGET_PORT", "ZTERMY_LOOPBACK_TARGET_FINGERPRINT");
    QVERIFY(source.port > 1024 && target.port > 1024 && source.port != target.port);
    QVERIFY(QFile::exists(source.privateKeyPath));
    QVERIFY(!source.expectedFingerprint.isEmpty() && !target.expectedFingerprint.isEmpty());
    QVERIFY(source.expectedFingerprint != target.expectedFingerprint);

    QTemporaryDir temporary;
    QVERIFY(temporary.isValid());
    const auto mismatch = std::make_shared<std::atomic_bool>(false);
    const auto sourceFactory = realHostFactory(source.expectedFingerprint, mismatch);
    const auto targetFactory = realHostFactory(target.expectedFingerprint, mismatch);
    SftpClientFactory connectToPort = [port = source.port, sourceFactory,
                                       targetFactory](auto &request, const auto &callbacks, const auto &stopToken) {
        return (request.port == port ? sourceFactory : targetFactory)(request, callbacks, stopToken);
    };
    TransferManager manager(2, connectToPort);
    TransferBatchCoordinator coordinator(manager, connectToPort);
    QString conflictingTask;
    connect(&manager, &TransferManager::conflictRequired, &manager,
            [&](const QString &id, const FileConflictPtr &conflict) {
                QCOMPARE(conflict->destinationPath, id == QStringLiteral("loopback-replace")
                                                        ? std::string("/target/replace.txt")
                                                        : std::string("/target/readme.txt"));
                conflictingTask = id;
            });
    const auto knownHostsPath = temporary.filePath(QStringLiteral("known_hosts.json"));
    std::optional<TransferBatchReceipt> copyReceipt;
    QVERIFY(coordinator.enqueue({.batchId = "loopback-copy",
                                 .endpointId = "loopback-source",
                                 .destinationEndpointId = "loopback-target",
                                 .displayName = "Loopback copy",
                                 .destinationRoot = "/target",
                                 .sourceRoots = {"/source/项目", "/source/readme.txt"},
                                 .direction = TransferBatchDirection::RemoteCopy},
                                realHostProvider(source, knownHostsPath), "utf-8",
                                realHostProvider(target, knownHostsPath), "utf-8",
                                [&copyReceipt](const TransferBatchReceipt &receipt) {
                                    copyReceipt = receipt;
                                }));
    QTRY_VERIFY_WITH_TIMEOUT(!conflictingTask.isEmpty(), 8000);
    manager.resolveConflict(conflictingTask, ConflictAction::Rename, QStringLiteral("/target/readme-copy.txt"));
    const auto status = waitForBatchTerminalStatus(coordinator, "loopback-copy", 15'000);
    if (status != TransferBatchStatus::Completed)
    {
        reportBatchFailure(coordinator, "loopback-copy");
        QFAIL("Loopback directory copy did not complete");
    }
    QVERIFY(!mismatch->load());
    QCOMPARE(summarizeTransferBatch(coordinator.snapshot()->front()).regularFileCount, 2U);

    conflictingTask.clear();
    QVERIFY(manager.enqueueRemoteCopy({.id = "loopback-replace",
                                       .endpointId = "loopback-source",
                                       .displayName = "Replace fixture file",
                                       .sourcePath = "/source/readme.txt",
                                       .destinationPath = "/target/replace.txt",
                                       .destinationEndpointId = "loopback-target",
                                       .direction = TransferDirection::RemoteCopy},
                                      realHostProvider(source, knownHostsPath),
                                      realHostProvider(target, knownHostsPath)));
    QTRY_COMPARE_WITH_TIMEOUT(conflictingTask, QStringLiteral("loopback-replace"), 8000);
    manager.resolveConflict(conflictingTask, ConflictAction::Replace);
    const auto replacementStatus = [&] {
        const auto tasks = manager.snapshot();
        return std::ranges::find(*tasks, "loopback-replace", &TransferTask::id)->status;
    };
    QTRY_VERIFY_WITH_TIMEOUT(
        replacementStatus() == TransferStatus::Completed || replacementStatus() == TransferStatus::Failed, 8000);
    QCOMPARE(replacementStatus(), qEnvironmentVariable("ZTERMY_LOOPBACK_NO_ATOMIC_RENAME") == QStringLiteral("1")
                                      ? TransferStatus::Failed
                                      : TransferStatus::Completed);

    // Use a separate direct SFTP connection for the editor, which never starts a shell.
    auto editRequest = realHostProvider(target, knownHostsPath)();
    QVERIFY(editRequest);
    auto editing = targetFactory(*editRequest, {}, {});
    QVERIFY(editing);
    auto verifySourceRequest = realHostProvider(source, knownHostsPath)();
    QVERIFY(verifySourceRequest);
    auto verifySource = sourceFactory(*verifySourceRequest, {}, {});
    QVERIFY(verifySource);
    QTRY_VERIFY(copyReceipt.has_value());
    const auto verified = verifyWrittenTransferTrees(*copyReceipt, verifySource->get(), editing->get(), {});
    QCOMPARE(verified.size(), 2U);
    QVERIFY(std::ranges::any_of(std::as_const(copyReceipt->writtenFiles), [](const auto &destination) {
        return destination == "/target/readme-copy.txt";
    }));
    std::optional<TransferBatchReceipt> moveReceipt;
    QVERIFY(coordinator.enqueue({.batchId = "loopback-move",
                                 .endpointId = "loopback-source",
                                 .destinationEndpointId = "loopback-target",
                                 .displayName = "Loopback move",
                                 .destinationRoot = "/target",
                                 .sourceRoots = {"/source/staged-move"},
                                 .direction = TransferBatchDirection::RemoteCopy},
                                realHostProvider(source, knownHostsPath), "utf-8",
                                realHostProvider(target, knownHostsPath), "utf-8",
                                [&moveReceipt](const TransferBatchReceipt &receipt) {
                                    moveReceipt = receipt;
                                }));
    QTRY_VERIFY_WITH_TIMEOUT(moveReceipt.has_value(), 8000);
    QCOMPARE(moveReceipt->batch.status, TransferBatchStatus::Completed);
    SftpSession moving(connectToPort);
    QSignalSpy moveFinished(&moving, &SftpSession::transferredMoveFinished);
    auto finishRequest = std::make_shared<SftpTransferredMoveRequest>(
        SftpTransferredMoveRequest{.receipt = *moveReceipt, .target = realHostProvider(target, knownHostsPath)});
    QCOMPARE(moving.finishTransferredMove(finishRequest), quint64{0});
    auto moveSourceRequest = realHostProvider(source, knownHostsPath)();
    QVERIFY(moveSourceRequest);
    QVERIFY(!moving.start(std::move(*moveSourceRequest)));
    QTRY_VERIFY(moving.running());
    const auto moveId = moving.finishTransferredMove(finishRequest);
    QVERIFY(moveId != 0);
    QTRY_COMPARE_WITH_TIMEOUT(moveFinished.size(), 1, 8000);
    QCOMPARE(moveFinished.front().at(0).toULongLong(), moveId);
    QCOMPARE(moveFinished.front().at(1).toStringList(), QStringList{QStringLiteral("/source/staged-move")});
    QVERIFY(moveFinished.front().at(2).toStringList().isEmpty());
    moving.stop();
    const std::vector<std::string> archiveSources{"/target/archive-input", "/target/readme.txt"};
    const auto outside = createRemoteSftpArchive(**editing, archiveSources, "/outside.tar", {});
    QVERIFY(!outside);
    QCOMPARE(outside.error(), SftpArchiveError::InvalidSelection);
    std::stop_source cancelled;
    cancelled.request_stop();
    const auto notStarted =
        createRemoteSftpArchive(**editing, archiveSources, "/target/cancelled.tar", cancelled.get_token());
    QVERIFY(!notStarted);
    QCOMPARE(notStarted.error(), SftpArchiveError::Cancelled);
    QVERIFY(createRemoteSftpArchive(**editing, archiveSources, "/target/selection.tar", {}));
    const auto duplicateArchive = createRemoteSftpArchive(**editing, archiveSources, "/target/selection.tar", {});
    QVERIFY(!duplicateArchive);
    QCOMPARE(duplicateArchive.error(), SftpArchiveError::DestinationExists);
    QVERIFY(!createRemoteSftpArchive(**editing, archiveSources, "/target/archive-race.tar", {}));
    const auto original = loadSftpText(**editing, "/target/notes.txt", {});
    QVERIFY(original);
    SftpSession editor(targetFactory);
    QSignalSpy opened(&editor, &SftpSession::homeDirectoryReady);
    QSignalSpy textReady(&editor, &SftpSession::textEditReady);
    QSignalSpy textSaved(&editor, &SftpSession::textEditSaved);
    QSignalSpy textFailed(&editor, &SftpSession::textEditFailed);
    auto editorRequest = realHostProvider(target, knownHostsPath)();
    QVERIFY(editorRequest);
    QVERIFY(!editor.start(std::move(*editorRequest)));
    QTRY_COMPARE(opened.size(), 1);
    QSignalSpy archiveFinished(&editor, &SftpSession::archiveFinished);
    QCOMPARE(editor.beginArchive({QStringLiteral("/target/readme.txt"), QStringLiteral("/outside")},
                                 QStringLiteral("wrong.tar")),
             quint64{0});
    QCOMPARE(editor.beginArchive({QStringLiteral("/target/readme.txt")}, QStringLiteral("../wrong.tar")), quint64{0});
    QCOMPARE(editor.beginArchive({QStringLiteral("/target/readme.txt")}, QStringLiteral("unknown.rar")), quint64{0});
    const QStringList archivePaths{QStringLiteral("/target/archive-input"), QStringLiteral("/target/readme.txt")};
    for (const auto &name : {QStringLiteral("menu-selection.tar"), QStringLiteral("menu-selection.tar.gz"),
                             QStringLiteral("menu-selection.zip")})
    {
        const auto archiveId = editor.beginArchive(archivePaths, name);
        QVERIFY(archiveId != 0);
        QCOMPARE(editor.beginArchive(archivePaths, QStringLiteral("another.tar")), quint64{0});
        QTRY_COMPARE(archiveFinished.size(), 1);
        const auto archiveResult = archiveFinished.takeFirst();
        QCOMPARE(archiveResult.value(0).toULongLong(), archiveId);
        QVERIFY2(archiveResult.value(1).toString().isEmpty(), qPrintable(archiveResult.value(1).toString()));
    }
    QCOMPARE(editor.beginExtraction(QStringLiteral("/target/readme.txt"), QStringLiteral("wrong")), quint64{0});
    QCOMPARE(editor.beginExtraction(QStringLiteral("/target/menu-selection.zip"), QStringLiteral("../outside")),
             quint64{0});
    const auto checkExtract = [&](const QString &archive, const QString &folder, const QString &reason) {
        const auto request = editor.beginExtraction(QStringLiteral("/target/") + archive, folder);
        QVERIFY(request != 0);
        QCOMPARE(editor.beginArchive(archivePaths, QStringLiteral("overlap.tar")), quint64{0});
        QTRY_COMPARE(archiveFinished.size(), 1);
        const auto completion = archiveFinished.takeFirst();
        QCOMPARE(completion.value(0).toULongLong(), request);
        QCOMPARE(completion.value(1).toString(), reason);
    };
    checkExtract(QStringLiteral("menu-selection.tar"), QStringLiteral("extract-tar"), {});
    checkExtract(QStringLiteral("menu-selection.tar.gz"), QStringLiteral("extract-gzip"), {});
    checkExtract(QStringLiteral("menu-selection.zip"), QStringLiteral("extract-zip"), {});
    checkExtract(QStringLiteral("menu-selection.zip"), QStringLiteral("extract-race"), QStringLiteral("exists"));
    checkExtract(QStringLiteral("invalid-members.tar"), QStringLiteral("extract-invalid"),
                 QStringLiteral("unsafe-archive"));
    QVERIFY(editor.beginTextEdit(QStringLiteral("/target/notes.txt")));
    QVERIFY(!editor.beginTextEdit(QStringLiteral("/target/readme.txt")));
    QTRY_COMPARE(textReady.size(), 1);
    QCOMPARE(textReady.takeFirst().at(0).toString(), QStringLiteral("original note\n"));
    QVERIFY(editor.saveTextEdit(QStringLiteral("编辑后的内容\n")));
    if (qEnvironmentVariable("ZTERMY_LOOPBACK_NO_ATOMIC_RENAME") == QStringLiteral("1"))
        QTRY_COMPARE(textFailed.size(), 1);
    else
        QTRY_COMPARE(textSaved.size(), 1);
    editor.closeTextEdit();
    const auto latest = loadSftpText(**editing, "/target/notes.txt", {});
    QVERIFY(latest);
    QCOMPARE(latest->metadata.permissions, original->metadata.permissions);
    QCOMPARE(latest->metadata.ownerId, original->metadata.ownerId);
    QCOMPARE(latest->metadata.groupId, original->metadata.groupId);

    const auto workingCopy = temporary.filePath(QStringLiteral("external-copy.bin"));
    std::optional<SftpExternalResult> openedExternal;
    QVERIFY(
        editor.loadExternalFile(QStringLiteral("/target/external.bin"), workingCopy, [&](SftpExternalResult result) {
            openedExternal.emplace(std::move(result));
        }));
    QTRY_VERIFY(openedExternal.has_value());
    const auto &external = *openedExternal;
    QVERIFY(external);
    QFile binary(workingCopy);
    QVERIFY(binary.open(QIODevice::ReadOnly));
    QByteArray file = binary.readAll();
    QCOMPARE(file.size(), 96 * 1024);
    QCOMPARE(file.front(), '\0');
    binary.close();
    QVERIFY(!copySftpFileForExternalOpen(**editing, "/target/external.bin", workingCopy, {}));
    file[0] = 'Z';
    QVERIFY(binary.open(QIODevice::WriteOnly | QIODevice::Truncate));
    QCOMPARE(binary.write(file), file.size());
    binary.close();

    std::optional<SftpExternalResult> savedExternal;
    QVERIFY(editor.saveExternalFile(*external, workingCopy, [&](SftpExternalResult result) {
        savedExternal.emplace(std::move(result));
    }));
    QTRY_VERIFY(savedExternal.has_value());
    const auto &saved = *savedExternal;
    if (qEnvironmentVariable("ZTERMY_LOOPBACK_NO_ATOMIC_RENAME") == QStringLiteral("1"))
    {
        QVERIFY(!saved);
        QCOMPARE(saved.error(), SftpExternalEditError::RemoteIo);
    }
    else
    {
        QVERIFY(saved);
        QCOMPARE(saved->metadata.permissions, external->metadata.permissions);
        QCOMPARE(saved->metadata.ownerId, external->metadata.ownerId);
        QCOMPARE(saved->metadata.groupId, external->metadata.groupId);
        auto stale = *external;
        stale.metadata = saved->metadata; // Force the same-metadata, changed-content case.
        const auto conflict = saveSftpExternalFile(**editing, stale, workingCopy, {});
        QVERIFY(!conflict);
        QCOMPARE(conflict.error(), SftpExternalEditError::Changed);
    }

    QSignalSpy externalReady(&editor, &SftpSession::externalEditReady);
    QSignalSpy externalError(&editor, &SftpSession::externalEditFailed);
    QVERIFY(editor.beginExternalEdit(QStringLiteral("/target/notes.txt")));
    QTRY_VERIFY(!externalReady.isEmpty() || !externalError.isEmpty());
    QVERIFY2(externalError.isEmpty(), qPrintable(externalError.value(0).value(0).toString()));
    QCOMPARE(externalReady.size(), 1);
    const QFileInfo prepared(externalReady.value(0).value(0).toString());
    QCOMPARE(prepared.fileName(), QStringLiteral("working-copy.txt"));
    QVERIFY(prepared.dir().dirName().startsWith(QStringLiteral("ztermy-sftp-")));
    const auto removePrepared = qScopeGuard([&] {
        QFile::remove(prepared.absoluteFilePath());
        QDir().rmdir(prepared.absolutePath());
    });
    QVERIFY(prepared.isFile());
    editor.closeExternalEdit();
    QVERIFY(QFile::exists(prepared.absoluteFilePath()));
    QVERIFY(!editor.uploadExternalEdit());

    QVERIFY(editor.beginExternalEdit(QStringLiteral("/target/blocked.exe")));
    QTRY_COMPARE(externalError.size(), 1);
    QCOMPARE(externalError.value(0).value(0).toString(), QStringLiteral("blocked"));
    QCOMPARE(externalReady.size(), 1);
}

void TransferBatchCoordinatorTests::packedDownloadsUseExistingBatchQueue()
{
    using namespace ztermy::sftp;
    const auto trust = qEnvironmentVariable("ZTERMY_PACKED_FIXTURE_TRUST");
    if (trust.isEmpty())
        QSKIP("Run tests/fixtures/sftp_packed_loopback.py to start the isolated endpoint");
    const auto port = qEnvironmentVariableIntValue("ZTERMY_PACKED_FIXTURE_PORT");
    QVERIFY(port > 1024 && port <= 65'535);
    const RealHostConfiguration source{.host = QStringLiteral("127.0.0.1"),
                                       .username = QStringLiteral("fixture"),
                                       .privateKeyPath = qEnvironmentVariable("ZTERMY_PACKED_FIXTURE_KEY"),
                                       .port = static_cast<std::uint16_t>(port)};
    QVERIFY(QFile::exists(source.privateKeyPath));
    QVERIFY(QFile::exists(trust));

    for (const std::string mode : {"complete", "no-tar", "extra", "extra-empty", "ordinary"})
    {
        QTemporaryDir target;
        QVERIFY(target.isValid());
        TransferManager manager(2);
        TransferBatchCoordinator coordinator(manager);
        const auto parent = "/fixture/" + mode;
        TransferPlanRequest request{.batchId = mode,
                                    .endpointId = "fixture",
                                    .displayName = "Packed fixture",
                                    .destinationRoot = target.path().toStdString(),
                                    .sourceRoots = {parent + "/folder", parent + "/note"},
                                    .direction = TransferBatchDirection::Download};
        request.preferPacked = mode != "ordinary";
        if (mode == "extra-empty")
            request.sourceRoots.pop_back();
        QVERIFY(coordinator.enqueue(std::move(request), realHostProvider(source, trust), "utf-8"));
        const auto status = waitForBatchTerminalStatus(coordinator, mode, 10'000);
        const auto batch = coordinator.snapshot()->front();
        QVERIFY(validTransferBatch(batch));
        if (mode == "extra" || mode == "extra-empty")
        {
            QCOMPARE(status, TransferBatchStatus::Failed);
            QCOMPARE(batch.discoveryErrorCode, std::string("packed-archive"));
            QVERIFY(manager.snapshot()->empty());
            QVERIFY(QDir(target.path()).entryList(QDir::AllEntries | QDir::Hidden | QDir::NoDotAndDotDot).empty());
            emit manager.tasksChanged(manager.snapshot());
            QCOMPARE(coordinator.snapshot()->front().status, TransferBatchStatus::Failed);
            continue;
        }
        if (status != TransferBatchStatus::Completed)
            reportBatchFailure(coordinator, mode);
        QCOMPARE(status, TransferBatchStatus::Completed);
        const auto summary = summarizeTransferBatch(batch);
        QCOMPARE(summary.entryCount, 4U);
        QCOMPARE(summary.completedCount, 4U);
        QCOMPARE(summary.transferredBytes, 7U);
        QCOMPARE(manager.snapshot()->size(), mode == "complete" ? 0U : 2U);
        QCOMPARE(QDir(target.filePath(QStringLiteral("folder"))).entryList(QDir::AllEntries | QDir::NoDotAndDotDot),
                 QStringList({QStringLiteral("data.bin"), QStringLiteral("empty")}));
        QFile data(target.filePath(QStringLiteral("folder/data.bin")));
        QFile note(target.filePath(QStringLiteral("note")));
        QVERIFY(data.open(QIODevice::ReadOnly));
        QVERIFY(note.open(QIODevice::ReadOnly));
        QCOMPARE(data.readAll(), QByteArray("abc"));
        QCOMPARE(note.readAll(), QByteArray("tail"));
        QCOMPARE(QDir(target.path()).entryList(QDir::AllEntries | QDir::Hidden | QDir::NoDotAndDotDot),
                 QStringList({QStringLiteral("folder"), QStringLiteral("note")}));
    }
}

QTEST_GUILESS_MAIN(TransferBatchCoordinatorTests)

#include "transfer_batch_coordinator_tests.moc"
