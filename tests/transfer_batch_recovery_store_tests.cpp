#include "infrastructure/sftp/TransferBatchRecoveryStore.h"

#include <QFile>
#include <QJsonDocument>
#include <QJsonObject>
#include <QTemporaryDir>
#include <QtTest>

namespace
{

[[nodiscard]] ztermy::sftp::TransferBatch batch(const ztermy::sftp::TransferBatchStatus status)
{
    using namespace ztermy::sftp;
    return TransferBatch{
        .id = "batch-1",
        .endpointId = "profile-1",
        .displayName = "Download workspace",
        .destinationRoot = "C:/Downloads",
        .sourceRoots = {"/srv/workspace"},
        .entries =
            {
                TransferPlanEntry{.id = "root",
                                  .relativePath = "workspace",
                                  .sourcePath = "/srv/workspace",
                                  .kind = TransferPlanEntryKind::Directory,
                                  .status = TransferPlanEntryStatus::Completed},
                TransferPlanEntry{.id = "file",
                                  .parentId = "root",
                                  .relativePath = "workspace/readme.txt",
                                  .sourcePath = "/srv/workspace/readme.txt",
                                  .childTaskId = "batch-1:file",
                                  .kind = TransferPlanEntryKind::RegularFile,
                                  .status = TransferPlanEntryStatus::Running,
                                  .totalBytes = 100,
                                  .transferredBytes = 40,
                                  .depth = 1},
            },
        .direction = TransferBatchDirection::Download,
        .status = status,
        .conflictPolicy = TransferConflictPolicy::Rename,
    };
}

class TransferBatchRecoveryStoreTests final : public QObject
{
    Q_OBJECT

private slots:
    void roundTripsRecoverableBatchAsInterrupted();
    void excludesTerminalBatchHistory();
    void rejectsUnsupportedDocument();
    void migratesVersionOneAndPersistsSecondEndpoint();
    void migratesVersionTwoAndRestoresLocalBatch();
};

void TransferBatchRecoveryStoreTests::migratesVersionOneAndPersistsSecondEndpoint()
{
    using namespace ztermy::sftp;
    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    const auto path = directory.filePath(QStringLiteral("batches.json"));
    QFile file(path);
    QVERIFY(file.open(QIODevice::WriteOnly));
    QVERIFY(
        file.write(
            R"({"version":1,"batches":[{"id":"existing","endpointId":"source","displayName":"Fixture","destinationRoot":"C:/Downloads","sourceRoots":["/srv/data"],"entries":[],"direction":1,"conflictPolicy":0,"applyConflictPolicyToRemaining":false}]})")
        > 0);
    file.close();
    TransferBatchRecoveryStore store(path);
    auto restored = store.load();
    QVERIFY(restored);
    QCOMPARE(restored->size(), 1U);
    QVERIFY(restored->front().destinationEndpointId.empty());
    QCOMPARE(restored->front().direction, TransferBatchDirection::Download);
    auto copy = restored->front();
    copy.id = "dual";
    copy.direction = TransferBatchDirection::RemoteCopy;
    copy.destinationEndpointId = "target";
    copy.destinationRoot = "/to";
    restored->push_back(copy);
    QVERIFY(store.save(*restored));
    QVERIFY(file.open(QIODevice::ReadOnly));
    QCOMPARE(QJsonDocument::fromJson(file.readAll()).object().value(QStringLiteral("version")).toInt(), 3);
    QCOMPARE(store.load().value(), *restored);
}

void TransferBatchRecoveryStoreTests::migratesVersionTwoAndRestoresLocalBatch()
{
    using namespace ztermy::sftp;
    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    const QString path = directory.filePath(QStringLiteral("batches.json"));
    QFile file(path);
    QVERIFY(file.open(QIODevice::WriteOnly));
    const QByteArray versionTwo =
        R"json({"version":2,"batches":[{"id":"old","endpointId":"source","destinationEndpointId":"target","displayName":"Remote copy","destinationRoot":"/to","sourceRoots":["/from"],"entries":[],"direction":2,"conflictPolicy":0,"applyConflictPolicyToRemaining":false}]})json";
    QCOMPARE(file.write(versionTwo), versionTwo.size());
    file.close();
    TransferBatchRecoveryStore store(path);
    auto restored = store.load();
    QVERIFY(restored.has_value());
    QCOMPARE(restored->size(), 1U);
    QCOMPARE(restored->front().direction, TransferBatchDirection::RemoteCopy);
    QCOMPARE(restored->front().endpointId, std::string("source"));
    QCOMPARE(restored->front().destinationEndpointId, std::string("target"));
    auto local = batch(TransferBatchStatus::Running);
    local.direction = TransferBatchDirection::LocalCopy;
    local.endpointId.clear();
    local.sourceRoots = {"C:/source/workspace"};
    local.entries.at(0).sourcePath = "C:/source/workspace";
    local.entries.at(1).sourcePath = "C:/source/workspace/readme.txt";
    restored->push_back(local);
    QVERIFY(store.save(*restored));
    const auto upgraded = store.load();
    QVERIFY(upgraded.has_value());
    QCOMPARE(upgraded->size(), 2U);
    QCOMPARE(upgraded->front(), restored->front());
    QCOMPARE(upgraded->back().direction, TransferBatchDirection::LocalCopy);
    QCOMPARE(upgraded->back().status, TransferBatchStatus::Interrupted);
    QCOMPARE(upgraded->back().sourceRoots, local.sourceRoots);
    QCOMPARE(upgraded->back().entries.at(1).transferredBytes, 0U);
    QVERIFY(upgraded->back().endpointId.empty());
}

void TransferBatchRecoveryStoreTests::roundTripsRecoverableBatchAsInterrupted()
{
    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    ztermy::sftp::TransferBatchRecoveryStore store(directory.filePath(QStringLiteral("batches.json")));
    const std::vector batches{batch(ztermy::sftp::TransferBatchStatus::Running)};

    QVERIFY(store.save(batches).has_value());
    const auto restored = store.load();
    QVERIFY(restored.has_value());
    QCOMPARE(restored->size(), std::size_t{1});
    QCOMPARE(restored->front().status, ztermy::sftp::TransferBatchStatus::Interrupted);
    QCOMPARE(restored->front().entries.at(0).status, ztermy::sftp::TransferPlanEntryStatus::Completed);
    QCOMPARE(restored->front().entries.at(1).status, ztermy::sftp::TransferPlanEntryStatus::Interrupted);
    QCOMPARE(restored->front().entries.at(1).transferredBytes, std::uint64_t{40});
    QVERIFY(ztermy::sftp::validTransferBatch(restored->front()));
}

void TransferBatchRecoveryStoreTests::excludesTerminalBatchHistory()
{
    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    ztermy::sftp::TransferBatchRecoveryStore store(directory.filePath(QStringLiteral("batches.json")));
    const std::vector batches{batch(ztermy::sftp::TransferBatchStatus::Completed)};

    QVERIFY(store.save(batches).has_value());
    const auto restored = store.load();
    QVERIFY(restored.has_value());
    QVERIFY(restored->empty());
}

void TransferBatchRecoveryStoreTests::rejectsUnsupportedDocument()
{
    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    const QString path = directory.filePath(QStringLiteral("batches.json"));
    QFile file(path);
    QVERIFY(file.open(QIODevice::WriteOnly));
    QVERIFY(file.write(R"({"version":99,"batches":[]})") > 0);
    file.close();

    ztermy::sftp::TransferBatchRecoveryStore store(path);
    const auto restored = store.load();
    QVERIFY(!restored.has_value());
    QCOMPARE(restored.error(), ztermy::sftp::TransferBatchRecoveryError::UnsupportedVersion);
}

} // namespace

QTEST_GUILESS_MAIN(TransferBatchRecoveryStoreTests)

#include "transfer_batch_recovery_store_tests.moc"
