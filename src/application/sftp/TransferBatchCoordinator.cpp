#include "application/sftp/TransferBatchCoordinator.h"

#include "application/sftp/PackedDownloadBatch.h"
#include "application/sftp/SftpFilenameCodec.h"
#include "application/sftp/TransferBatchMaterializer.h"
#include "application/sftp/TransferSourceAdapters.h"

#include <QDir>
#include <QFileInfo>

#include <algorithm>
#include <limits>
#include <ranges>
#include <utility>

namespace ztermy::sftp
{
namespace
{

bool permitsLocalCopy(const TransferPlanRequest &request)
{
    const QDir root(QString::fromStdString(request.destinationRoot));
    const QString canonicalRoot = root.canonicalPath();
    if (!root.isAbsolute() || canonicalRoot.isEmpty())
        return false;
#ifdef Q_OS_WIN
    constexpr auto pathCase = Qt::CaseInsensitive;
#else
    constexpr auto pathCase = Qt::CaseSensitive;
#endif
    return std::ranges::all_of(request.sourceRoots, [&](const std::string &path) {
        const QFileInfo source(QString::fromStdString(path));
        if (!source.isAbsolute())
            return false;
        if (source.isSymbolicLink() || source.isJunction() || !source.isDir())
            return true;
        const QString folder = source.canonicalFilePath();
        const QString prefix = folder.endsWith('/') ? folder : folder + '/';
        const QString target = QFileInfo(root.filePath(source.fileName())).canonicalFilePath();
        return !folder.isEmpty() && canonicalRoot.compare(folder, pathCase) != 0
               && !canonicalRoot.startsWith(prefix, pathCase) && target.compare(folder, pathCase) != 0;
    });
}

[[nodiscard]] TransferPlanEntryStatus entryStatus(const TransferStatus status) noexcept
{
    switch (status)
    {
        case TransferStatus::Queued:
            return TransferPlanEntryStatus::Queued;
        case TransferStatus::Running:
        case TransferStatus::Pausing:
            return TransferPlanEntryStatus::Running;
        case TransferStatus::Paused:
            return TransferPlanEntryStatus::Paused;
        case TransferStatus::Cancelling:
            return TransferPlanEntryStatus::Running;
        case TransferStatus::NeedsAttention:
            return TransferPlanEntryStatus::NeedsAttention;
        case TransferStatus::Completed:
            return TransferPlanEntryStatus::Completed;
        case TransferStatus::Failed:
            return TransferPlanEntryStatus::Failed;
        case TransferStatus::Cancelled:
            return TransferPlanEntryStatus::Cancelled;
    }
    return TransferPlanEntryStatus::Failed;
}

void updateBatchStatus(TransferBatch &batch)
{
    bool queuedOrRunning = false;
    bool paused = false;
    bool needsAttention = false;
    bool failed = false;
    bool cancelled = false;
    bool incomplete = false;
    for (const TransferPlanEntry &entry : batch.entries)
    {
        if (entry.kind != TransferPlanEntryKind::RegularFile)
        {
            continue;
        }
        queuedOrRunning = queuedOrRunning || entry.status == TransferPlanEntryStatus::Queued
                          || entry.status == TransferPlanEntryStatus::Running;
        paused = paused || entry.status == TransferPlanEntryStatus::Paused;
        needsAttention = needsAttention || entry.status == TransferPlanEntryStatus::NeedsAttention;
        failed = failed || entry.status == TransferPlanEntryStatus::Failed;
        cancelled = cancelled || entry.status == TransferPlanEntryStatus::Cancelled;
        incomplete =
            incomplete
            || (entry.status != TransferPlanEntryStatus::Completed && entry.status != TransferPlanEntryStatus::Skipped);
    }
    if (needsAttention)
    {
        batch.status = TransferBatchStatus::NeedsAttention;
    }
    else if (queuedOrRunning)
    {
        batch.status = TransferBatchStatus::Running;
    }
    else if (paused)
    {
        batch.status = TransferBatchStatus::Paused;
    }
    else if (failed)
    {
        batch.status = TransferBatchStatus::Failed;
    }
    else if (cancelled && incomplete)
    {
        batch.status = TransferBatchStatus::Cancelled;
    }
    else
    {
        batch.status = TransferBatchStatus::Completed;
    }
}

} // namespace

TransferBatchCoordinator::TransferBatchCoordinator(TransferManager &transferManager, SftpClientFactory clientFactory,
                                                   QObject *parent)
    : QObject(parent),
      m_transferManager(transferManager),
      m_clientFactory(clientFactory ? std::move(clientFactory) : createSftpClient)
{
    qRegisterMetaType<TransferBatchesPtr>();
    qRegisterMetaType<TransferBatchPlanningOutcomePtr>();
    connect(&m_transferManager, &TransferManager::tasksChanged, this, &TransferBatchCoordinator::applyTaskSnapshot);
    connect(this, &TransferBatchCoordinator::planningCompleted, this, &TransferBatchCoordinator::completePlanning,
            Qt::QueuedConnection);
    m_recoveryTimer.setSingleShot(true);
    m_recoveryTimer.setInterval(750);
    connect(&m_recoveryTimer, &QTimer::timeout, this, &TransferBatchCoordinator::persistRecovery);
}

TransferBatchCoordinator::~TransferBatchCoordinator()
{
    requestStop();
    m_planners.clear();
    persistRecovery();
}

std::expected<std::string, TransferBatchCoordinatorError>
TransferBatchCoordinator::enqueue(TransferPlanRequest request, TransferRequestProvider requestProvider,
                                  std::string filenameEncoding, TransferRequestProvider targetProvider,
                                  std::string targetEncoding, TransferBatchCompletion completion)
{
    TransferBatch placeholder{.id = request.batchId,
                              .endpointId = request.endpointId,
                              .destinationEndpointId = request.destinationEndpointId,
                              .displayName = request.displayName,
                              .destinationRoot = request.destinationRoot,
                              .sourceRoots = request.sourceRoots,
                              .direction = request.direction,
                              .conflictPolicy = request.conflictPolicy};
    if (m_stopRequested || (request.direction != TransferBatchDirection::LocalCopy && !requestProvider)
        || filenameEncoding.empty() || !validTransferBatch(placeholder)
        || (request.direction == TransferBatchDirection::RemoteCopy
            && (!targetProvider || (targetEncoding != "utf-8" && targetEncoding != "gb18030"))))
    {
        return std::unexpected(TransferBatchCoordinatorError::InvalidRequest);
    }
    if (m_batches.size() >= maximumTransferBatches || m_planners.contains(request.batchId)
        || findBatch(request.batchId) != nullptr)
    {
        return std::unexpected(TransferBatchCoordinatorError::Capacity);
    }

    std::string batchId = request.batchId;
    if (completion)
        m_completions.emplace(batchId, std::move(completion));
    m_batches.push_back(std::move(placeholder));
    publishSnapshot();
    std::jthread planner([this, request = std::move(request), requestProvider = std::move(requestProvider),
                          filenameEncoding = std::move(filenameEncoding), targetProvider = std::move(targetProvider),
                          targetEncoding = std::move(targetEncoding)](const std::stop_token &stopToken) mutable {
        auto outcome = std::make_shared<TransferBatchPlanningOutcome>();
        outcome->batchId = request.batchId;
        outcome->requestProvider = requestProvider;
        outcome->targetProvider = targetProvider;
        try
        {
            std::unique_ptr<SftpClient> client;
            const bool localCopy = request.direction == TransferBatchDirection::LocalCopy;
            if (localCopy && !request.duplicateInPlace && !permitsLocalCopy(request))
            {
                outcome->errorCode = "local-copy-target";
            }
            else if (request.direction != TransferBatchDirection::Upload && !localCopy)
            {
                auto connection = requestProvider();
                if (!connection)
                {
                    outcome->errorCode = "credentials-unavailable";
                }
                else
                {
                    const ssh::SshConnectionCallbacks callbacks{
                        .phaseChanged = {},
                        .confirmUnknownHostKey =
                            [](const QString &, const QString &, const QString &) {
                                return ssh::UnknownHostKeyDecision::Reject;
                            },
                        .hostKeyChanged = {},
                    };
                    auto created = m_clientFactory(*connection, callbacks, stopToken);
                    connection->secret.clear();
                    if (created)
                    {
                        client = withFilenameEncoding(std::move(*created), filenameEncoding);
                        RemoteTransferSourceTree source(*client);
                        auto planned = planTransferTree(request, source, stopToken);
                        if (planned)
                        {
                            outcome->batch = std::move(*planned);
                        }
                    }
                    if (!client || !outcome->batch)
                    {
                        outcome->errorCode = stopToken.stop_requested() ? "cancelled" : "remote-planning";
                    }
                }
            }
            else
            {
                LocalTransferSourceTree source;
                auto planned = planTransferTree(request, source, stopToken);
                if (planned)
                {
                    outcome->batch = std::move(*planned);
                }
                else
                {
                    outcome->errorCode = stopToken.stop_requested() ? "cancelled" : "local-planning";
                }
            }

            if (outcome->batch && request.direction != TransferBatchDirection::Download && !localCopy)
            {
                const bool remoteCopy = request.direction == TransferBatchDirection::RemoteCopy;
                client.reset();
                auto connection = remoteCopy ? targetProvider() : requestProvider();
                if (!connection)
                {
                    outcome->errorCode = "credentials-unavailable";
                    outcome->batch.reset();
                }
                else
                {
                    const ssh::SshConnectionCallbacks callbacks{
                        .phaseChanged = {},
                        .confirmUnknownHostKey =
                            [](const QString &, const QString &, const QString &) {
                                return ssh::UnknownHostKeyDecision::Reject;
                            },
                        .hostKeyChanged = {},
                    };
                    auto created = m_clientFactory(*connection, callbacks, stopToken);
                    connection->secret.clear();
                    if (created)
                    {
                        client =
                            withFilenameEncoding(std::move(*created), remoteCopy ? targetEncoding : filenameEncoding);
                    }
                    else
                    {
                        outcome->errorCode = "remote-materialization";
                        outcome->batch.reset();
                    }
                }
            }
            if (outcome->batch && request.preferPacked && filenameEncoding == "utf-8"
                && tryPackedDownloadBatch(*outcome->batch, requestProvider, stopToken)
                       == PackedBatchDisposition::Finished)
            {
                outcome->packedFinished = true;
                emit planningCompleted(std::move(outcome));
                return;
            }
            if (outcome->batch)
            {
                auto tasks = materializeTransferBatch(*outcome->batch, client.get(), filenameEncoding, stopToken,
                                                      targetEncoding, request.duplicateInPlace);
                if (tasks)
                {
                    outcome->tasks = std::move(*tasks);
                }
                else
                {
                    outcome->errorCode = stopToken.stop_requested() ? "cancelled" : "materialization";
                }
            }
        }
        catch (...)
        {
            outcome->batch.reset();
            outcome->tasks.clear();
            outcome->errorCode = "planning-exception";
        }
        emit planningCompleted(std::move(outcome));
    });
    m_planners.emplace(batchId, std::move(planner));
    return batchId;
}

TransferBatchesPtr TransferBatchCoordinator::snapshot() const
{
    return std::make_shared<const std::vector<TransferBatch>>(m_batches);
}

bool TransferBatchCoordinator::ownsChildTask(const std::string_view taskId) const
{
    return std::ranges::any_of(m_batches, [taskId](const TransferBatch &batch) {
        return std::ranges::any_of(batch.entries, [taskId](const TransferPlanEntry &entry) {
            return entry.childTaskId == taskId;
        });
    });
}

std::optional<TransferConflictPolicy>
TransferBatchCoordinator::automaticConflictPolicy(const std::string_view taskId) const
{
    const auto batch = std::ranges::find_if(m_batches, [taskId](const TransferBatch &candidate) {
        return std::ranges::any_of(candidate.entries, [taskId](const TransferPlanEntry &entry) {
            return entry.childTaskId == taskId;
        });
    });
    if (batch == m_batches.end() || !batch->applyConflictPolicyToRemaining
        || (batch->conflictPolicy != TransferConflictPolicy::Replace
            && batch->conflictPolicy != TransferConflictPolicy::Skip))
    {
        return std::nullopt;
    }
    return batch->conflictPolicy;
}

void TransferBatchCoordinator::setConflictPolicyForChild(const std::string_view taskId,
                                                         const TransferConflictPolicy policy,
                                                         const bool applyToRemaining)
{
    const auto batch = std::ranges::find_if(m_batches, [taskId](const TransferBatch &candidate) {
        return std::ranges::any_of(candidate.entries, [taskId](const TransferPlanEntry &entry) {
            return entry.childTaskId == taskId;
        });
    });
    if (batch == m_batches.end())
    {
        return;
    }
    batch->conflictPolicy = policy;
    batch->applyConflictPolicyToRemaining =
        applyToRemaining && (policy == TransferConflictPolicy::Replace || policy == TransferConflictPolicy::Skip);
    publishSnapshot();
}

void TransferBatchCoordinator::enableRecovery(QString path)
{
    if (m_stopRequested)
    {
        return;
    }
    m_recoveryStore = std::make_unique<TransferBatchRecoveryStore>(std::move(path));
    auto recovered = m_recoveryStore->load();
    if (!recovered)
    {
        m_recoveryStore.reset();
        emit recoveryError(QStringLiteral("batch-recovery-load-failed"));
        return;
    }
    m_batches = std::move(*recovered);
    m_completions.clear();
    applyTaskSnapshot(m_transferManager.snapshot());
    publishSnapshot();
}

void TransferBatchCoordinator::requestStop() noexcept
{
    m_stopRequested = true;
    m_completions.clear();
    m_recoveryTimer.stop();
    for (auto &[id, planner] : m_planners)
    {
        (void)id;
        planner.request_stop();
    }
}

void TransferBatchCoordinator::pause(const QString &batchId)
{
    if (const TransferBatch *batch = findBatch(batchId.toStdString()))
    {
        forEachChild(*batch, [this](const QString &taskId) {
            m_transferManager.pause(taskId);
        });
    }
}

void TransferBatchCoordinator::resume(const QString &batchId)
{
    if (const TransferBatch *batch = findBatch(batchId.toStdString()))
    {
        forEachChild(*batch, [this](const QString &taskId) {
            m_transferManager.resume(taskId);
        });
    }
}

void TransferBatchCoordinator::cancel(const QString &batchId)
{
    const std::string id = batchId.toStdString();
    if (auto planner = m_planners.find(id); planner != m_planners.end())
    {
        planner->second.request_stop();
    }
    if (TransferBatch *batch = findBatch(id))
    {
        batch->status = TransferBatchStatus::Cancelled;
        deliverCompletion(*batch);
        forEachChild(*batch, [this](const QString &taskId) {
            m_transferManager.cancel(taskId);
        });
        publishSnapshot();
    }
}

void TransferBatchCoordinator::retry(const QString &batchId)
{
    if (const TransferBatch *batch = findBatch(batchId.toStdString()))
    {
        forEachChild(*batch, [this](const QString &taskId) {
            m_transferManager.retry(taskId);
        });
    }
}

void TransferBatchCoordinator::dismiss(const QString &batchId)
{
    const std::string id = batchId.toStdString();
    const auto found = std::ranges::find(m_batches, id, &TransferBatch::id);
    if (found == m_batches.end() || m_planners.contains(id)
        || (found->status != TransferBatchStatus::Completed && found->status != TransferBatchStatus::Failed
            && found->status != TransferBatchStatus::Cancelled && found->status != TransferBatchStatus::Interrupted))
    {
        return;
    }
    forEachChild(*found, [this](const QString &taskId) {
        m_transferManager.dismiss(taskId);
    });
    m_batches.erase(found);
    publishSnapshot();
}

void TransferBatchCoordinator::pauseAll()
{
    m_pauseAllRequested = true;
    for (const TransferBatch &batch : m_batches)
    {
        forEachChild(batch, [this](const QString &taskId) {
            m_transferManager.pause(taskId);
        });
    }
}

void TransferBatchCoordinator::resumeAll()
{
    m_pauseAllRequested = false;
    for (const TransferBatch &batch : m_batches)
    {
        forEachChild(batch, [this](const QString &taskId) {
            m_transferManager.resume(taskId);
        });
    }
}

void TransferBatchCoordinator::cancelAll()
{
    std::vector<QString> ids;
    ids.reserve(m_batches.size());
    for (const TransferBatch &batch : m_batches)
    {
        ids.push_back(QString::fromStdString(batch.id));
    }
    for (const QString &id : ids)
    {
        cancel(id);
    }
}

void TransferBatchCoordinator::completePlanning(const TransferBatchPlanningOutcomePtr &outcome)
{
    m_planners.erase(outcome->batchId);
    TransferBatch *placeholder = findBatch(outcome->batchId);
    if (placeholder == nullptr || (placeholder->status == TransferBatchStatus::Cancelled && !outcome->packedFinished))
    {
        return;
    }
    if (!outcome->batch || !outcome->errorCode.empty())
    {
        placeholder->status =
            outcome->errorCode == "cancelled" ? TransferBatchStatus::Cancelled : TransferBatchStatus::Failed;
        placeholder->discoveryErrorCode = outcome->errorCode;
        publishSnapshot();
        return;
    }
    *placeholder = std::move(*outcome->batch);
    for (TransferTask &task : outcome->tasks)
    {
        const std::string childId = task.id;
        auto queued = task.direction == TransferDirection::LocalCopy
                          ? m_transferManager.enqueueLocalCopy(std::move(task))
                      : task.direction == TransferDirection::RemoteCopy
                          ? m_transferManager.enqueueRemoteCopy(std::move(task), outcome->requestProvider,
                                                                outcome->targetProvider)
                          : m_transferManager.enqueue(std::move(task), outcome->requestProvider, {});
        if (!queued)
        {
            const auto entry = std::ranges::find(placeholder->entries, childId, &TransferPlanEntry::childTaskId);
            if (entry != placeholder->entries.end())
            {
                entry->status = TransferPlanEntryStatus::Failed;
                entry->errorCode = "queue-rejected";
            }
            placeholder->status = TransferBatchStatus::Failed;
        }
        else if (m_pauseAllRequested)
        {
            m_transferManager.pause(QString::fromStdString(childId));
        }
    }
    publishSnapshot();
}

void TransferBatchCoordinator::applyTaskSnapshot(const TransferTasksPtr &tasks)
{
    bool changed = false;
    for (TransferBatch &batch : m_batches)
    {
        if (batch.status == TransferBatchStatus::Discovering || batch.entries.empty())
        {
            continue;
        }
        std::uint64_t bytesPerSecond = 0;
        bool matchedTask = false;
        for (TransferPlanEntry &entry : batch.entries)
        {
            if (entry.childTaskId.empty())
            {
                continue;
            }
            const auto task = std::ranges::find(*tasks, entry.childTaskId, &TransferTask::id);
            if (task == tasks->end())
            {
                continue;
            }
            matchedTask = true;
            auto status = entryStatus(task->status);
            if (status == TransferPlanEntryStatus::Completed)
            {
                const auto *outcome = m_transferManager.fileOutcome(entry.childTaskId);
                if ((outcome && outcome->kind == TransferExecutionResultKind::Skipped)
                    || (!outcome && entry.status == TransferPlanEntryStatus::Skipped))
                    status = TransferPlanEntryStatus::Skipped;
            }
            bytesPerSecond = task->bytesPerSecond > std::numeric_limits<std::uint64_t>::max() - bytesPerSecond
                                 ? std::numeric_limits<std::uint64_t>::max()
                                 : bytesPerSecond + task->bytesPerSecond;
            const std::string errorCode = status == TransferPlanEntryStatus::Failed ? task->errorCode : std::string{};
            const auto transferred = status == TransferPlanEntryStatus::Skipped ? 0 : task->transferredBytes;
            if (entry.status != status || entry.transferredBytes != transferred
                || entry.errorCode != errorCode)
            {
                entry.status = status;
                entry.transferredBytes = transferred;
                entry.errorCode = errorCode;
                changed = true;
            }
        }
        if (batch.bytesPerSecond != bytesPerSecond)
        {
            batch.bytesPerSecond = bytesPerSecond;
            changed = true;
        }
        if (!matchedTask)
        {
            continue;
        }
        const TransferBatchStatus previous = batch.status;
        updateBatchStatus(batch);
        changed = changed || previous != batch.status;
    }
    if (changed)
    {
        publishSnapshot();
    }
}

void TransferBatchCoordinator::publishSnapshot()
{
    if (!m_completions.empty())
    {
        for (const auto &batch : m_batches)
            deliverCompletion(batch);
    }
    emit batchesChanged(snapshot());
    if (m_recoveryStore && !m_stopRequested)
    {
        m_recoveryTimer.start();
    }
}

void TransferBatchCoordinator::deliverCompletion(const TransferBatch &batch)
{
    const auto pending = m_completions.find(batch.id);
    if (pending == m_completions.end())
        return;
    // A batch may report Failed while it is still admitting or executing other
    // children. Make the one-shot receipt wait for those entries to settle.
    using Status = TransferPlanEntryStatus;
    const bool stopped =
        batch.status == TransferBatchStatus::Cancelled || batch.status == TransferBatchStatus::Interrupted;
    const bool settled = (batch.status == TransferBatchStatus::Completed || batch.status == TransferBatchStatus::Failed)
                         && std::ranges::all_of(batch.entries, [](const TransferPlanEntry &entry) {
                                return entry.status == Status::Completed || entry.status == Status::Skipped
                                       || entry.status == Status::Failed || entry.status == Status::Cancelled
                                       || entry.status == Status::Interrupted;
                            });
    if (!stopped && !settled)
        return;

    auto completion = std::move(pending->second);
    m_completions.erase(pending);
    TransferBatchReceipt receipt{.batch = batch};
    if (!stopped)
    {
        for (const auto &entry : batch.entries)
        {
            if (entry.status != Status::Completed || entry.childTaskId.empty())
                continue;
            const auto *outcome = m_transferManager.fileOutcome(entry.childTaskId);
            if (outcome && outcome->kind == TransferExecutionResultKind::Completed && !outcome->destination.empty())
                receipt.writtenFiles.emplace(entry.childTaskId, outcome->destination);
        }
    }
    QMetaObject::invokeMethod(
        this,
        [this, completion = std::move(completion), receipt = std::move(receipt)] {
            if (!m_stopRequested)
                completion(receipt);
        },
        Qt::QueuedConnection);
}

void TransferBatchCoordinator::persistRecovery()
{
    if (m_recoveryStore)
    {
        const auto saved = m_recoveryStore->save(m_batches);
        if (!saved)
        {
            emit recoveryError(QStringLiteral("batch-recovery-save-failed"));
        }
    }
}

TransferBatch *TransferBatchCoordinator::findBatch(const std::string_view batchId)
{
    const auto found = std::ranges::find(m_batches, batchId, &TransferBatch::id);
    return found == m_batches.end() ? nullptr : &*found;
}

const TransferBatch *TransferBatchCoordinator::findBatch(const std::string_view batchId) const
{
    const auto found = std::ranges::find(m_batches, batchId, &TransferBatch::id);
    return found == m_batches.end() ? nullptr : &*found;
}

void TransferBatchCoordinator::forEachChild(const TransferBatch &batch,
                                            const std::function<void(const QString &)> &operation)
{
    for (const TransferPlanEntry &entry : batch.entries)
    {
        if (!entry.childTaskId.empty())
        {
            operation(QString::fromStdString(entry.childTaskId));
        }
    }
}

} // namespace ztermy::sftp
