#include "application/sftp/TransferManager.h"
#include "infrastructure/sftp/TransferRecoveryStore.h"

#include "core/security/SensitiveByteArray.h"

#include <QByteArray>
#include <QFile>
#include <QSignalSpy>
#include <QTemporaryDir>
#include <QtTest/QTest>

#include <algorithm>
#include <atomic>
#include <condition_variable>
#include <memory>
#include <mutex>
#include <optional>
#include <span>
#include <stop_token>
#include <string>
#include <vector>

namespace
{

struct ManagerFakeState final
{
    std::mutex mutex;
    std::condition_variable_any available;
    std::atomic_int activeClients = 0;
    std::atomic_int maximumActiveClients = 0;
    std::atomic_bool releaseWrites = false;
    bool holdWrites = false;
    std::atomic_bool failWrites = false;
    std::atomic_bool destinationExists = false;
    std::atomic_int removeCalls = 0;
    std::atomic_size_t writtenBytes = 0;
    bool readableFixture = false;
};

ztermy::ssh::SshTransportError cancelledError()
{
    return ztermy::ssh::SshTransportError{.kind = ztermy::ssh::SshTransportErrorKind::Cancelled};
}

class ManagerFakeClient final : public ztermy::sftp::SftpClient
{
public:
    explicit ManagerFakeClient(std::shared_ptr<ManagerFakeState> state) : m_state(std::move(state))
    {
        const int active = m_state->activeClients.fetch_add(1) + 1;
        int maximum = m_state->maximumActiveClients.load();
        while (active > maximum && !m_state->maximumActiveClients.compare_exchange_weak(maximum, active))
        {
        }
    }

    std::expected<std::string, ztermy::ssh::SshTransportError> canonicalizePath(const std::string_view remotePath,
                                                                                const std::stop_token &) override
    {
        return std::string(remotePath);
    }

    ~ManagerFakeClient() override
    {
        m_state->activeClients.fetch_sub(1);
        m_state->available.notify_all();
    }

    std::expected<std::vector<ztermy::sftp::DirectoryEntry>, ztermy::ssh::SshTransportError>
    listDirectory(const std::string_view, const std::stop_token &) override
    {
        return std::vector<ztermy::sftp::DirectoryEntry>{};
    }

    std::expected<std::optional<ztermy::sftp::DirectoryEntry>, ztermy::ssh::SshTransportError>
    statEntry(const std::string_view remotePath, const std::stop_token &) override
    {
        if (!m_state->destinationExists.load() || remotePath.find(".ztermy-part-") != std::string_view::npos)
        {
            return std::optional<ztermy::sftp::DirectoryEntry>{};
        }
        return std::optional<ztermy::sftp::DirectoryEntry>{ztermy::sftp::DirectoryEntry{
            .name = "existing.txt",
            .remotePath = std::string(remotePath),
            .type = ztermy::sftp::EntryType::RegularFile,
            .size = 3,
        }};
    }

    std::expected<void, ztermy::ssh::SshTransportError> createDirectory(const std::string_view,
                                                                        const std::stop_token &) override
    {
        return {};
    }

    std::expected<void, ztermy::ssh::SshTransportError> renameEntry(const std::string_view, const std::string_view,
                                                                    const bool, const std::stop_token &) override
    {
        return {};
    }

    std::expected<void, ztermy::ssh::SshTransportError> removeEntry(const std::string_view, const bool,
                                                                    const std::stop_token &) override
    {
        m_state->removeCalls.fetch_add(1);
        return {};
    }

    std::expected<void, ztermy::ssh::SshTransportError> openFileForRead(const std::string_view,
                                                                        const std::stop_token &) override
    {
        m_read = false;
        return {};
    }

    std::expected<void, ztermy::ssh::SshTransportError> openFileForWrite(const std::string_view, const bool,
                                                                         const std::stop_token &) override
    {
        return {};
    }

    std::expected<std::size_t, ztermy::ssh::SshTransportError> readFile(const std::span<char> output,
                                                                        const std::stop_token &) override
    {
        if (m_state->readableFixture && !m_read)
        {
            constexpr std::string_view payload = "src";
            std::ranges::copy(payload, output.begin());
            m_read = true;
            return payload.size();
        }
        return std::size_t{0};
    }

    std::expected<void, ztermy::ssh::SshTransportError> writeFile(const std::span<const char> bytes,
                                                                  const std::stop_token &stopToken) override
    {
        if (m_state->failWrites.load())
        {
            return std::unexpected(
                ztermy::ssh::SshTransportError{.kind = ztermy::ssh::SshTransportErrorKind::ConnectionLost});
        }
        if (m_state->holdWrites)
        {
            std::unique_lock lock(m_state->mutex);
            if (!m_state->available.wait(lock, stopToken, [this] {
                    return m_state->releaseWrites.load();
                }))
            {
                return std::unexpected(cancelledError());
            }
        }
        m_state->writtenBytes.fetch_add(bytes.size());
        return {};
    }

    std::expected<void, ztermy::ssh::SshTransportError> closeFile(const std::stop_token &) override { return {}; }

private:
    std::shared_ptr<ManagerFakeState> m_state;
    bool m_read = false;
};

ztermy::sftp::SftpClientFactory clientFactory(const std::shared_ptr<ManagerFakeState> &state)
{
    return [state](ztermy::ssh::SshConnectionRequest &request, const ztermy::ssh::SshConnectionCallbacks &,
                   const std::stop_token &)
               -> std::expected<std::unique_ptr<ztermy::sftp::SftpClient>, ztermy::ssh::SshBootstrapError> {
        request.secret.clear();
        return std::unique_ptr<ztermy::sftp::SftpClient>(std::make_unique<ManagerFakeClient>(state));
    };
}

ztermy::sftp::TransferRequestProvider requestProvider()
{
    return []() -> std::expected<ztermy::ssh::SshConnectionRequest, ztermy::sftp::TransferCredentialError> {
        return ztermy::ssh::SshConnectionRequest{
            .host = QStringLiteral("example.test"),
            .port = 22,
            .username = QStringLiteral("tester"),
            .authentication = ztermy::ssh::SshAuthenticationMethod::Password,
            .secret = ztermy::security::SensitiveByteArray(QByteArray("secret")),
            .knownHostsPath = QStringLiteral("known_hosts"),
        };
    };
}

bool writeLocal(const QString &path)
{
    QFile file(path);
    return file.open(QIODevice::WriteOnly) && file.write("payload") == 7;
}

ztermy::sftp::TransferTask uploadTask(const std::string &id, const QString &source)
{
    return ztermy::sftp::TransferTask{
        .id = id,
        .endpointId = "host-1",
        .displayName = id + ".txt",
        .sourcePath = source.toUtf8().toStdString(),
        .destinationPath = "/remote/" + id + ".txt",
        .direction = ztermy::sftp::TransferDirection::Upload,
    };
}

const ztermy::sftp::TransferTask *findTask(const ztermy::sftp::TransferTasksPtr &tasks, const std::string &id)
{
    const auto found = std::ranges::find(*tasks, id, &ztermy::sftp::TransferTask::id);
    return found == tasks->end() ? nullptr : &*found;
}

class TransferManagerTests final : public QObject
{
    Q_OBJECT

private slots:
    void initTestCase();
    void enforcesConnectionLimitAndBackfillsAfterCancellation();
    void exposesLockedCredentialsAsNeedsAttention();
    void resumesExplicitConflictDecision();
    void restoresInterruptedTransferForExplicitRetry();
    void orderlyShutdownPreservesInterruptedTransferForRetry();
    void destructionCancelsInFlightWorkers();
    void pausesAndResumesInFlightTransfer();
    void dismissingFailedUploadCleansRemotePartial();
    void restoredRemoteCopyUsesBothStoredEndpoints();
    void localCopyConflictRenamesWithoutConnecting();
    void localCopyCanResumeAfterRecoveryWithoutCredentials();
};

void TransferManagerTests::localCopyConflictRenamesWithoutConnecting()
{
    using namespace ztermy::sftp;
    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    const auto source = directory.filePath(QStringLiteral("source"));
    const auto destination = directory.filePath(QStringLiteral("target"));
    const auto alternate = directory.filePath(QStringLiteral("copy"));
    QVERIFY(writeLocal(source));
    QVERIFY(writeLocal(destination));
    std::atomic_int connections = 0;
    TransferManager manager(1,
                            [&connections](auto &, const auto &, const auto &)
                                -> std::expected<std::unique_ptr<SftpClient>, ztermy::ssh::SshBootstrapError> {
                                ++connections;
                                return std::unexpected(ztermy::ssh::SshBootstrapError{});
                            });
    const TransferTask task{.id = "local-copy",
                            .displayName = "source",
                            .sourcePath = source.toUtf8().toStdString(),
                            .destinationPath = destination.toUtf8().toStdString(),
                            .direction = TransferDirection::LocalCopy};
    QSignalSpy conflicts(&manager, &TransferManager::conflictRequired);
    QVERIFY(manager.enqueueLocalCopy(task));
    QTRY_COMPARE(conflicts.size(), 1);
    manager.resolveConflict(QStringLiteral("local-copy"), ConflictAction::Rename, alternate);
    QTRY_COMPARE(manager.snapshot()->front().status, TransferStatus::Completed);
    QCOMPARE(manager.snapshot()->front().destinationPath, alternate.toUtf8().toStdString());
    QCOMPARE(connections.load(), 0);
    QFile copied(alternate);
    QVERIFY(copied.open(QIODevice::ReadOnly));
    QCOMPARE(copied.readAll(), QByteArrayLiteral("payload"));
}

void TransferManagerTests::localCopyCanResumeAfterRecoveryWithoutCredentials()
{
    using namespace ztermy::sftp;
    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    const QString recovery = directory.filePath(QStringLiteral("recovery.json"));
    const QString source = directory.filePath(QStringLiteral("from"));
    const QString destination = directory.filePath(QStringLiteral("to"));
    QVERIFY(writeLocal(source));
    const TransferTask task{.id = "paused-local",
                            .displayName = "from",
                            .sourcePath = source.toUtf8().toStdString(),
                            .destinationPath = destination.toUtf8().toStdString(),
                            .direction = TransferDirection::LocalCopy,
                            .status = TransferStatus::Paused,
                            .totalBytes = 7,
                            .transferredBytes = 3};
    QVERIFY(TransferRecoveryStore(recovery).save(std::span(&task, 1)));
    TransferManager manager;
    manager.enableRecovery(recovery, {});
    const auto snapshot = manager.snapshot();
    const auto *paused = findTask(snapshot, "paused-local");
    QVERIFY(paused);
    QCOMPARE(paused->status, TransferStatus::Paused);
    QCOMPARE(paused->transferredBytes, 0U);
    QVERIFY(!QFile::exists(destination));
    manager.resume(QStringLiteral("paused-local"));
    QTRY_COMPARE(manager.snapshot()->front().status, TransferStatus::Completed);
    QFile copied(destination);
    QVERIFY(copied.open(QIODevice::ReadOnly));
    QCOMPARE(copied.readAll(), QByteArrayLiteral("payload"));
}

void TransferManagerTests::restoredRemoteCopyUsesBothStoredEndpoints()
{
    using namespace ztermy::sftp;
    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    const auto path = directory.filePath(QStringLiteral("recovery.json"));
    const TransferTask task{.id = "copy",
                            .endpointId = "source",
                            .displayName = "fixture",
                            .sourcePath = "/source/file",
                            .destinationPath = "/target/file",
                            .destinationEndpointId = "target",
                            .direction = TransferDirection::RemoteCopy,
                            .status = TransferStatus::Running,
                            .totalBytes = 3,
                            .transferredBytes = 2};
    QVERIFY(TransferRecoveryStore(path).save(std::span(&task, 1)));
    const auto source = std::make_shared<ManagerFakeState>();
    source->destinationExists = true;
    source->readableFixture = true;
    const auto target = std::make_shared<ManagerFakeState>();
    TransferManager manager(1, [source, target](auto &request, const auto &callbacks, const auto &stopToken) {
        return clientFactory(request.host == QStringLiteral("source") ? source : target)(request, callbacks, stopToken);
    });
    manager.enableRecovery(path, [](const std::string &endpoint) -> TransferRequestProvider {
        return [host = QString::fromStdString(endpoint)] {
            auto request = requestProvider()();
            request->host = host;
            return request;
        };
    });
    QCOMPARE(manager.snapshot()->front().status, TransferStatus::Failed);
    QCOMPARE(manager.snapshot()->front().transferredBytes, 2U);
    manager.retry(QStringLiteral("copy"));
    QTRY_COMPARE(manager.snapshot()->front().status, TransferStatus::Completed);
    QCOMPARE(manager.snapshot()->front().transferredBytes, 3U);
    QCOMPARE(source->writtenBytes.load(), 0U);
    QCOMPARE(target->writtenBytes.load(), 3U);
    QCOMPARE(source->maximumActiveClients.load(), 1);
    QCOMPARE(target->maximumActiveClients.load(), 1);
}

void TransferManagerTests::initTestCase()
{
    qRegisterMetaType<ztermy::sftp::TransferTasksPtr>();
    qRegisterMetaType<ztermy::sftp::FileConflictPtr>();
    qRegisterMetaType<ztermy::sftp::ConflictAction>();
}

void TransferManagerTests::enforcesConnectionLimitAndBackfillsAfterCancellation()
{
    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    const QString source = directory.filePath(QStringLiteral("source.txt"));
    QVERIFY(writeLocal(source));
    const auto state = std::make_shared<ManagerFakeState>();
    state->holdWrites = true;
    ztermy::sftp::TransferManager manager(2, clientFactory(state));

    QVERIFY(manager.enqueue(uploadTask("one", source), requestProvider()));
    QVERIFY(manager.enqueue(uploadTask("two", source), requestProvider()));
    QVERIFY(manager.enqueue(uploadTask("three", source), requestProvider()));
    QTRY_COMPARE(state->activeClients.load(), 2);
    QCOMPARE(state->maximumActiveClients.load(), 2);

    manager.cancel(QStringLiteral("one"));
    QTRY_VERIFY(findTask(manager.snapshot(), "one")->status == ztermy::sftp::TransferStatus::Cancelled);
    QTRY_COMPARE(state->activeClients.load(), 2);
    QCOMPARE(state->maximumActiveClients.load(), 2);

    state->releaseWrites.store(true);
    state->available.notify_all();
    QTRY_VERIFY_WITH_TIMEOUT(manager.snapshot()->at(1).status == ztermy::sftp::TransferStatus::Completed
                                 && manager.snapshot()->at(2).status == ztermy::sftp::TransferStatus::Completed,
                             5000);
    QCOMPARE(state->maximumActiveClients.load(), 2);
}

void TransferManagerTests::destructionCancelsInFlightWorkers()
{
    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    const QString source = directory.filePath(QStringLiteral("source.txt"));
    QVERIFY(writeLocal(source));
    const auto state = std::make_shared<ManagerFakeState>();
    state->holdWrites = true;

    {
        ztermy::sftp::TransferManager manager(2, clientFactory(state));
        QVERIFY(manager.enqueue(uploadTask("shutdown", source), requestProvider()));
        QTRY_COMPARE(state->activeClients.load(), 1);
    }

    QTRY_COMPARE(state->activeClients.load(), 0);
}

void TransferManagerTests::pausesAndResumesInFlightTransfer()
{
    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    const QString source = directory.filePath(QStringLiteral("source.txt"));
    QVERIFY(writeLocal(source));
    const auto state = std::make_shared<ManagerFakeState>();
    state->holdWrites = true;
    ztermy::sftp::TransferManager manager(1, clientFactory(state));

    QVERIFY(manager.enqueue(uploadTask("pause-resume", source), requestProvider()));
    QTRY_COMPARE(state->activeClients.load(), 1);
    manager.pause(QStringLiteral("pause-resume"));
    QTRY_VERIFY(findTask(manager.snapshot(), "pause-resume")->status == ztermy::sftp::TransferStatus::Paused);
    QTRY_COMPARE(state->activeClients.load(), 0);

    state->holdWrites = false;
    manager.resume(QStringLiteral("pause-resume"));
    QTRY_VERIFY(findTask(manager.snapshot(), "pause-resume")->status == ztermy::sftp::TransferStatus::Completed);
}

void TransferManagerTests::dismissingFailedUploadCleansRemotePartial()
{
    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    const QString source = directory.filePath(QStringLiteral("source.txt"));
    QVERIFY(writeLocal(source));
    const auto state = std::make_shared<ManagerFakeState>();
    state->failWrites.store(true);
    ztermy::sftp::TransferManager manager(1, clientFactory(state));

    QVERIFY(manager.enqueue(uploadTask("failed-cleanup", source), requestProvider()));
    QTRY_VERIFY(findTask(manager.snapshot(), "failed-cleanup")->status == ztermy::sftp::TransferStatus::Failed);
    manager.dismiss(QStringLiteral("failed-cleanup"));

    QTRY_VERIFY(findTask(manager.snapshot(), "failed-cleanup") == nullptr);
    QTRY_COMPARE(state->removeCalls.load(), 1);
}

void TransferManagerTests::orderlyShutdownPreservesInterruptedTransferForRetry()
{
    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    const QString source = directory.filePath(QStringLiteral("source.txt"));
    QVERIFY(writeLocal(source));
    const QString recoveryPath = directory.filePath(QStringLiteral("transfer_recovery.json"));
    const auto state = std::make_shared<ManagerFakeState>();
    state->holdWrites = true;

    ztermy::sftp::TransferManager manager(1, clientFactory(state));
    manager.enableRecovery(recoveryPath, [](const std::string &) {
        return requestProvider();
    });
    QVERIFY(manager.enqueue(uploadTask("orderly-shutdown", source), requestProvider()));
    QTRY_COMPARE(state->activeClients.load(), 1);

    manager.requestStop();
    manager.shutdown();
    manager.shutdown();
    QCOMPARE(state->activeClients.load(), 0);
    const auto rejected = manager.enqueue(uploadTask("late", source), requestProvider());
    QVERIFY(!rejected);
    QCOMPARE(rejected.error(), ztermy::sftp::TransferQueueError::InvalidTask);

    ztermy::sftp::TransferRecoveryStore store(recoveryPath);
    const auto interrupted = store.load();
    QVERIFY(interrupted.has_value());
    QCOMPARE(interrupted->size(), std::size_t{1});
    QCOMPARE(interrupted->front().id, std::string("orderly-shutdown"));
    QCOMPARE(interrupted->front().status, ztermy::sftp::TransferStatus::Failed);
    QCOMPARE(interrupted->front().errorCode, std::string("interrupted"));
}

void TransferManagerTests::exposesLockedCredentialsAsNeedsAttention()
{
    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    const QString source = directory.filePath(QStringLiteral("source.txt"));
    QVERIFY(writeLocal(source));
    const auto state = std::make_shared<ManagerFakeState>();
    ztermy::sftp::TransferManager manager(1, clientFactory(state));
    const ztermy::sftp::TransferRequestProvider locked = [] {
        return std::expected<ztermy::ssh::SshConnectionRequest, ztermy::sftp::TransferCredentialError>(
            std::unexpected(ztermy::sftp::TransferCredentialError::Locked));
    };

    QVERIFY(manager.enqueue(uploadTask("locked", source), locked));

    QTRY_VERIFY(findTask(manager.snapshot(), "locked")->status == ztermy::sftp::TransferStatus::NeedsAttention);
    QCOMPARE(findTask(manager.snapshot(), "locked")->errorCode, std::string("credential-locked"));
    QCOMPARE(state->activeClients.load(), 0);
}

void TransferManagerTests::resumesExplicitConflictDecision()
{
    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    const QString source = directory.filePath(QStringLiteral("source.txt"));
    QVERIFY(writeLocal(source));
    const auto state = std::make_shared<ManagerFakeState>();
    state->destinationExists.store(true);
    ztermy::sftp::TransferManager manager(1, clientFactory(state));
    QSignalSpy conflictSpy(&manager, &ztermy::sftp::TransferManager::conflictRequired);

    QVERIFY(manager.enqueue(uploadTask("conflict", source), requestProvider()));
    QTRY_COMPARE(conflictSpy.count(), 1);
    QTRY_VERIFY(findTask(manager.snapshot(), "conflict")->status == ztermy::sftp::TransferStatus::NeedsAttention);

    manager.resolveConflict(QStringLiteral("conflict"), ztermy::sftp::ConflictAction::Skip);

    QTRY_VERIFY(findTask(manager.snapshot(), "conflict")->status == ztermy::sftp::TransferStatus::Completed);
}

void TransferManagerTests::restoresInterruptedTransferForExplicitRetry()
{
    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    const QString source = directory.filePath(QStringLiteral("source.txt"));
    QVERIFY(writeLocal(source));
    const QString recoveryPath = directory.filePath(QStringLiteral("transfer_recovery.json"));
    auto interrupted = uploadTask("recovered", source);
    interrupted.status = ztermy::sftp::TransferStatus::Running;
    interrupted.totalBytes = 7;
    interrupted.transferredBytes = 3;
    ztermy::sftp::TransferRecoveryStore store(recoveryPath);
    QVERIFY(store.save(std::span(&interrupted, std::size_t{1})));

    const auto state = std::make_shared<ManagerFakeState>();
    ztermy::sftp::TransferManager manager(1, clientFactory(state));
    manager.enableRecovery(recoveryPath, [](const std::string &) {
        return requestProvider();
    });

    const auto recoveredSnapshot = manager.snapshot();
    const auto *restored = findTask(recoveredSnapshot, "recovered");
    QVERIFY(restored != nullptr);
    QCOMPARE(restored->status, ztermy::sftp::TransferStatus::Failed);
    QCOMPARE(restored->errorCode, std::string("interrupted"));
    manager.retry(QStringLiteral("recovered"));
    QTRY_VERIFY(findTask(manager.snapshot(), "recovered")->status == ztermy::sftp::TransferStatus::Completed);
    const auto remaining = store.load();
    QVERIFY(remaining.has_value());
    QVERIFY(remaining->empty());
}

} // namespace

QTEST_GUILESS_MAIN(TransferManagerTests)

#include "transfer_manager_tests.moc"
