#include "infrastructure/sftp/TransferRecoveryStore.h"

#include <QFile>
#include <QJsonDocument>
#include <QJsonObject>
#include <QTemporaryDir>
#include <QtTest/QTest>

#include <array>
#include <string>
#include <vector>

namespace
{

ztermy::sftp::TransferTask transfer(const std::string &id, const ztermy::sftp::TransferStatus status)
{
    return ztermy::sftp::TransferTask{
        .id = id,
        .endpointId = "profile-1",
        .displayName = id + ".txt",
        .sourcePath = "/remote/" + id,
        .destinationPath = "C:/Downloads/" + id,
        .direction = ztermy::sftp::TransferDirection::Download,
        .status = status,
        .totalBytes = 100,
        .transferredBytes = 40,
        .startedUtcMs = 123,
        .errorCode = status == ztermy::sftp::TransferStatus::Failed ? "interrupted" : "",
        .retryable = true,
    };
}

} // namespace

class TransferRecoveryStoreTests final : public QObject
{
    Q_OBJECT

private slots:
    void persistsOnlyRecoverableTasks();
    void rejectsCorruptAndUnsupportedDocuments();
    void supportsUnknownTotals();
    void upgradesVersionTwoWithoutChangingDownload();
    void recoversBothRemoteCopyEndpoints();
};

void TransferRecoveryStoreTests::upgradesVersionTwoWithoutChangingDownload()
{
    using namespace ztermy::sftp;
    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    const auto path = directory.filePath(QStringLiteral("transfer_recovery.json"));
    const QByteArray versionTwo =
        R"json({"version":2,"tasks":[{"id":"old","endpointId":"old-profile","displayName":"资料","sourcePath":"/remote/资料","destinationPath":"C:/Downloads/资料","filenameEncoding":"gb18030","direction":"download","status":"paused","totalBytes":"100","transferredBytes":"40","startedUtcMs":"123","sourceModifiedUtcSeconds":"321"}]})json";
    QFile file(path);
    QVERIFY(file.open(QIODevice::WriteOnly));
    QCOMPARE(file.write(versionTwo), versionTwo.size());
    file.close();

    TransferRecoveryStore store(path);
    const auto existing = store.load();
    QVERIFY(existing);
    QCOMPARE(existing->size(), 1U);
    const auto &task = existing->front();
    QCOMPARE(task.direction, TransferDirection::Download);
    QCOMPARE(task.filenameEncoding, std::string("gb18030"));
    QCOMPARE(task.transferredBytes, 40U);
    QVERIFY(task.destinationEndpointId.empty());
    QVERIFY(store.save(*existing));
    QVERIFY(file.open(QIODevice::ReadOnly));
    QCOMPARE(QJsonDocument::fromJson(file.readAll()).object().value(QStringLiteral("version")).toInt(), 3);
    QCOMPARE(store.load().value(), *existing);
}

void TransferRecoveryStoreTests::recoversBothRemoteCopyEndpoints()
{
    using namespace ztermy::sftp;
    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    TransferRecoveryStore store(directory.filePath(QStringLiteral("transfer_recovery.json")));
    auto task = transfer("copy", TransferStatus::Paused);
    task.direction = TransferDirection::RemoteCopy;
    task.destinationEndpointId = "target-profile";
    task.destinationFilenameEncoding = "gb18030";
    task.destinationPath = "/target/file";
    QVERIFY(store.save(std::span{&task, 1}));
    QCOMPARE(store.load().value(), std::vector{task});
    task.destinationEndpointId.clear();
    QVERIFY(!store.save(std::span{&task, 1}));
}

void TransferRecoveryStoreTests::persistsOnlyRecoverableTasks()
{
    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    ztermy::sftp::TransferRecoveryStore store(directory.filePath(QStringLiteral("transfer_recovery.json")));
    const std::array tasks{
        transfer("running", ztermy::sftp::TransferStatus::Running),
        transfer("interrupted", ztermy::sftp::TransferStatus::Failed),
        transfer("paused", ztermy::sftp::TransferStatus::Paused),
        transfer("completed", ztermy::sftp::TransferStatus::Completed),
    };

    QVERIFY(store.save(tasks));
    const auto loaded = store.load();
    QVERIFY(loaded.has_value());
    QCOMPARE(loaded->size(), std::size_t{3});
    QCOMPARE(loaded->at(0).status, ztermy::sftp::TransferStatus::Failed);
    QCOMPARE(loaded->at(1).status, ztermy::sftp::TransferStatus::Failed);
    QCOMPARE(loaded->at(2).status, ztermy::sftp::TransferStatus::Paused);
    QCOMPARE(loaded->at(2).transferredBytes, std::uint64_t{40});
}

void TransferRecoveryStoreTests::rejectsCorruptAndUnsupportedDocuments()
{
    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    const QString path = directory.filePath(QStringLiteral("transfer_recovery.json"));
    ztermy::sftp::TransferRecoveryStore store(path);
    QFile file(path);
    QVERIFY(file.open(QIODevice::WriteOnly));
    QCOMPARE(file.write("not-json"), qint64{8});
    file.close();
    QCOMPARE(store.load().error(), ztermy::sftp::TransferRecoveryError::InvalidData);

    QVERIFY(file.open(QIODevice::WriteOnly | QIODevice::Truncate));
    QVERIFY(file.write("{\"version\":99,\"tasks\":[]}") > 0);
    file.close();
    QCOMPARE(store.load().error(), ztermy::sftp::TransferRecoveryError::UnsupportedVersion);
}

void TransferRecoveryStoreTests::supportsUnknownTotals()
{
    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    ztermy::sftp::TransferRecoveryStore store(directory.filePath(QStringLiteral("transfer_recovery.json")));
    auto task = transfer("unknown-total", ztermy::sftp::TransferStatus::Queued);
    task.totalBytes = 0;
    task.transferredBytes = 17;

    QVERIFY(store.save(std::span(&task, std::size_t{1})));
    const auto loaded = store.load();
    QVERIFY(loaded.has_value());
    QCOMPARE(loaded->front().totalBytes, std::uint64_t{0});
    QCOMPARE(loaded->front().transferredBytes, std::uint64_t{17});
}

QTEST_GUILESS_MAIN(TransferRecoveryStoreTests)

#include "transfer_recovery_store_tests.moc"
