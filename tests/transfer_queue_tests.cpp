#include "domain/sftp/TransferQueue.h"

#include <QtTest/QTest>

#include <stdexcept>
#include <string>

namespace
{

ztermy::sftp::TransferTask task(const std::string &id)
{
    return ztermy::sftp::TransferTask{
        .id = id,
        .endpointId = "host-1",
        .displayName = id + ".txt",
        .sourcePath = "/remote/" + id,
        .destinationPath = "C:/local/" + id,
    };
}

class TransferQueueTests final : public QObject
{
    Q_OBJECT

private slots:
    void requiresPositiveConcurrency();
    void schedulesFifoWithinConcurrencyLimit();
    void validatesMonotonicProgressAndCompletion();
    void supportsFailureAttentionCancellationAndRetry();
    void keepsRunningCancellationActiveUntilWorkerFinishes();
    void dismissesOnlyFinishedTransfers();
    void restoresOnlyExplicitInterruptedTasks();
    void pausesAndResumesWithoutLosingProgress();
    void keepsACommittedLocalCopyWhenCancellationRaces();
};

void TransferQueueTests::keepsACommittedLocalCopyWhenCancellationRaces()
{
    using namespace ztermy::sftp;
    TransferQueue queue;
    auto local = task("local-copy");
    local.direction = TransferDirection::LocalCopy;
    local.endpointId.clear();
    local.sourcePath = "C:/source/original";
    QVERIFY(queue.enqueue(local));
    QVERIFY(queue.takeNext(100).has_value());
    QVERIFY(queue.updateProgress(local.id, 100, 100, 10));
    QVERIFY(queue.cancel(local.id, 101));
    QCOMPARE(queue.find(local.id)->status, TransferStatus::Cancelling);
    QVERIFY(queue.complete(local.id, 102, "C:/local/renamed"));
    const auto *completed = queue.find(local.id);
    QCOMPARE(completed->status, TransferStatus::Completed);
    QCOMPARE(completed->destinationPath, std::string("C:/local/renamed"));
    QCOMPARE(completed->transferredBytes, 100U);
}

void TransferQueueTests::requiresPositiveConcurrency()
{
    QVERIFY_THROWS_EXCEPTION(std::invalid_argument, ztermy::sftp::TransferQueue(0));
}

void TransferQueueTests::schedulesFifoWithinConcurrencyLimit()
{
    ztermy::sftp::TransferQueue queue(2);
    QVERIFY(queue.enqueue(task("one")));
    QVERIFY(queue.enqueue(task("two")));
    QVERIFY(queue.enqueue(task("three")));
    QCOMPARE(queue.enqueue(task("one")).error(), ztermy::sftp::TransferQueueError::DuplicateTask);

    const auto first = queue.takeNext(100);
    const auto second = queue.takeNext(101);
    QVERIFY(first.has_value());
    QVERIFY(second.has_value());
    QCOMPARE(first ? first->id : std::string{}, std::string("one"));
    QCOMPARE(second ? second->id : std::string{}, std::string("two"));
    QVERIFY(!queue.takeNext(102).has_value());
    QCOMPARE(queue.runningCount(), std::size_t{2});

    QVERIFY(queue.complete("one", 200));
    const auto third = queue.takeNext(201);
    QVERIFY(third.has_value());
    QCOMPARE(third ? third->id : std::string{}, std::string("three"));
}

void TransferQueueTests::validatesMonotonicProgressAndCompletion()
{
    ztermy::sftp::TransferQueue queue;
    QVERIFY(queue.enqueue(task("download")));
    QVERIFY(queue.takeNext(100).has_value());
    QVERIFY(queue.updateProgress("download", 40, 100, 20));
    QCOMPARE(queue.updateProgress("download", 39, 100, 20).error(), ztermy::sftp::TransferQueueError::InvalidProgress);
    QCOMPARE(queue.updateProgress("download", 101, 100, 20).error(), ztermy::sftp::TransferQueueError::InvalidProgress);

    QVERIFY(queue.complete("download", 150));
    const auto *completed = queue.find("download");
    QVERIFY(completed != nullptr);
    QCOMPARE(completed->status, ztermy::sftp::TransferStatus::Completed);
    QCOMPARE(completed->transferredBytes, std::uint64_t{100});
    QCOMPARE(completed->bytesPerSecond, std::uint64_t{0});
    QCOMPARE(completed->finishedUtcMs, std::optional<std::int64_t>{150});
}

void TransferQueueTests::supportsFailureAttentionCancellationAndRetry()
{
    ztermy::sftp::TransferQueue queue;
    QVERIFY(queue.enqueue(task("failed")));
    QVERIFY(queue.enqueue(task("attention")));
    QVERIFY(queue.enqueue(task("cancelled")));

    QVERIFY(queue.takeNext(1).has_value());
    QVERIFY(queue.fail("failed", "connection-lost", true, 2));
    QVERIFY(queue.retry("failed"));
    QCOMPARE(queue.find("failed")->status, ztermy::sftp::TransferStatus::Queued);
    QVERIFY(queue.find("failed")->errorCode.empty());

    QVERIFY(queue.needsAttention("attention", "credential-locked"));
    QVERIFY(queue.retry("attention"));
    QCOMPARE(queue.find("attention")->status, ztermy::sftp::TransferStatus::Queued);

    QVERIFY(queue.cancel("cancelled", 3));
    QCOMPARE(queue.find("cancelled")->status, ztermy::sftp::TransferStatus::Cancelled);
    QCOMPARE(queue.retry("cancelled").error(), ztermy::sftp::TransferQueueError::InvalidTransition);
}

void TransferQueueTests::keepsRunningCancellationActiveUntilWorkerFinishes()
{
    ztermy::sftp::TransferQueue queue;
    QVERIFY(queue.enqueue(task("running")));
    QVERIFY(queue.takeNext(1).has_value());

    QVERIFY(queue.cancel("running", 2));
    QCOMPARE(queue.find("running")->status, ztermy::sftp::TransferStatus::Cancelling);
    QCOMPARE(queue.runningCount(), std::size_t{1});

    QVERIFY(queue.cancel("running", 3));
    QCOMPARE(queue.find("running")->status, ztermy::sftp::TransferStatus::Cancelled);
    QCOMPARE(queue.runningCount(), std::size_t{0});
}

void TransferQueueTests::dismissesOnlyFinishedTransfers()
{
    ztermy::sftp::TransferQueue queue;
    QVERIFY(queue.enqueue(task("queued")));
    QVERIFY(queue.enqueue(task("done")));
    QVERIFY(queue.takeNext(1).has_value());
    QVERIFY(queue.complete("queued", 2));

    QVERIFY(queue.dismiss("queued"));
    QVERIFY(queue.find("queued") == nullptr);
    QCOMPARE(queue.dismiss("done").error(), ztermy::sftp::TransferQueueError::InvalidTransition);
    QCOMPARE(queue.dismissFinished(), std::size_t{0});
}

void TransferQueueTests::restoresOnlyExplicitInterruptedTasks()
{
    ztermy::sftp::TransferQueue queue;
    auto interrupted = task("interrupted");
    interrupted.status = ztermy::sftp::TransferStatus::Failed;
    interrupted.errorCode = "interrupted";
    interrupted.retryable = true;
    interrupted.transferredBytes = 40;
    interrupted.totalBytes = 100;

    QVERIFY(queue.restoreInterrupted(interrupted));
    QCOMPARE(queue.find("interrupted")->status, ztermy::sftp::TransferStatus::Failed);
    QVERIFY(queue.retry("interrupted"));
    QCOMPARE(queue.find("interrupted")->status, ztermy::sftp::TransferStatus::Queued);
    QCOMPARE(queue.restoreInterrupted(interrupted).error(), ztermy::sftp::TransferQueueError::DuplicateTask);

    interrupted.id = "ordinary-failure";
    interrupted.errorCode = "remote-io";
    QCOMPARE(queue.restoreInterrupted(interrupted).error(), ztermy::sftp::TransferQueueError::InvalidTask);
}

void TransferQueueTests::pausesAndResumesWithoutLosingProgress()
{
    ztermy::sftp::TransferQueue queue;
    QVERIFY(queue.enqueue(task("paused")));
    QVERIFY(queue.takeNext(1).has_value());
    QVERIFY(queue.updateProgress("paused", 40, 100, 20));
    QVERIFY(queue.pause("paused"));
    QCOMPARE(queue.find("paused")->status, ztermy::sftp::TransferStatus::Pausing);
    QVERIFY(queue.markPaused("paused", 40));
    QCOMPARE(queue.find("paused")->status, ztermy::sftp::TransferStatus::Paused);
    QVERIFY(queue.resume("paused"));
    QCOMPARE(queue.find("paused")->status, ztermy::sftp::TransferStatus::Queued);
    QCOMPARE(queue.find("paused")->transferredBytes, std::uint64_t{40});
}

} // namespace

QTEST_GUILESS_MAIN(TransferQueueTests)

#include "transfer_queue_tests.moc"
