#include "domain/sftp/TransferQueue.h"

#include <algorithm>
#include <stdexcept>
#include <string>
#include <utility>

namespace ztermy::sftp
{

TransferQueue::TransferQueue(const std::size_t concurrencyLimit) : m_concurrencyLimit(concurrencyLimit)
{
    if (concurrencyLimit == 0)
    {
        throw std::invalid_argument("transfer queue concurrency must be positive");
    }
}

std::size_t TransferQueue::concurrencyLimit() const noexcept
{
    return m_concurrencyLimit;
}

std::size_t TransferQueue::runningCount() const noexcept
{
    return static_cast<std::size_t>(std::ranges::count_if(m_tasks, [](const TransferTask &task) {
        return task.status == TransferStatus::Running || task.status == TransferStatus::Pausing
               || task.status == TransferStatus::Cancelling;
    }));
}

const std::vector<TransferTask> &TransferQueue::tasks() const noexcept
{
    return m_tasks;
}

const TransferTask *TransferQueue::find(const std::string_view taskId) const noexcept
{
    const auto found = std::ranges::find(m_tasks, taskId, &TransferTask::id);
    return found == m_tasks.end() ? nullptr : &*found;
}

std::expected<void, TransferQueueError> TransferQueue::enqueue(TransferTask task)
{
    if (!validTransferTask(task) || task.status != TransferStatus::Queued)
    {
        return std::unexpected(TransferQueueError::InvalidTask);
    }
    if (find(task.id) != nullptr)
    {
        return std::unexpected(TransferQueueError::DuplicateTask);
    }
    m_tasks.push_back(std::move(task));
    return {};
}

std::expected<void, TransferQueueError> TransferQueue::restoreInterrupted(TransferTask task)
{
    if (!validTransferTask(task)
        || (task.status != TransferStatus::Paused
            && (task.status != TransferStatus::Failed || !task.retryable || task.errorCode != "interrupted")))
    {
        return std::unexpected(TransferQueueError::InvalidTask);
    }
    if (find(task.id) != nullptr)
    {
        return std::unexpected(TransferQueueError::DuplicateTask);
    }
    m_tasks.push_back(std::move(task));
    return {};
}

std::optional<TransferTask> TransferQueue::takeNext(const std::int64_t startedUtcMs)
{
    if (runningCount() >= m_concurrencyLimit)
    {
        return std::nullopt;
    }
    const auto queued = std::ranges::find(m_tasks, TransferStatus::Queued, &TransferTask::status);
    if (queued == m_tasks.end())
    {
        return std::nullopt;
    }
    queued->status = TransferStatus::Running;
    queued->startedUtcMs = startedUtcMs;
    queued->finishedUtcMs.reset();
    queued->errorCode.clear();
    return *queued;
}

std::expected<void, TransferQueueError> TransferQueue::updateProgress(const std::string_view taskId,
                                                                      const std::uint64_t transferredBytes,
                                                                      const std::uint64_t totalBytes,
                                                                      const std::uint64_t bytesPerSecond)
{
    TransferTask *task = findMutable(taskId);
    if (task == nullptr)
    {
        return std::unexpected(TransferQueueError::TaskNotFound);
    }
    if (task->status != TransferStatus::Running)
    {
        return std::unexpected(TransferQueueError::InvalidTransition);
    }
    if (totalBytes != 0 && transferredBytes > totalBytes)
    {
        return std::unexpected(TransferQueueError::InvalidProgress);
    }
    if (task->totalBytes != 0 && totalBytes != 0 && task->totalBytes != totalBytes)
    {
        return std::unexpected(TransferQueueError::InvalidProgress);
    }
    if (transferredBytes < task->transferredBytes)
    {
        return std::unexpected(TransferQueueError::InvalidProgress);
    }
    task->totalBytes = totalBytes;
    task->transferredBytes = transferredBytes;
    task->bytesPerSecond = bytesPerSecond;
    return {};
}

std::expected<void, TransferQueueError> TransferQueue::complete(const std::string_view taskId,
                                                                const std::int64_t finishedUtcMs,
                                                                const std::string_view committedDestination)
{
    TransferTask *task = findMutable(taskId);
    if (task == nullptr)
    {
        return std::unexpected(TransferQueueError::TaskNotFound);
    }
    if (!committedDestination.empty()
        && (task->direction != TransferDirection::LocalCopy
            || committedDestination.find('\0') != std::string_view::npos))
        return std::unexpected(TransferQueueError::InvalidTask);
    if (!committedDestination.empty()
        && (task->status == TransferStatus::Pausing || task->status == TransferStatus::Cancelling))
        task->status = TransferStatus::Completed; // The atomic commit won the race with the stop request.
    else if (auto changed = transition(*task, TransferStatus::Completed); !changed)
    {
        return changed;
    }
    if (!committedDestination.empty())
        task->destinationPath = committedDestination;
    if (task->totalBytes != 0)
    {
        task->transferredBytes = task->totalBytes;
    }
    task->bytesPerSecond = 0;
    task->finishedUtcMs = finishedUtcMs;
    return {};
}

std::expected<void, TransferQueueError> TransferQueue::fail(const std::string_view taskId,
                                                            const std::string_view errorCode, const bool retryable,
                                                            const std::int64_t finishedUtcMs)
{
    TransferTask *task = findMutable(taskId);
    if (task == nullptr)
    {
        return std::unexpected(TransferQueueError::TaskNotFound);
    }
    if (errorCode.empty() || errorCode.find('\0') != std::string_view::npos)
    {
        return std::unexpected(TransferQueueError::InvalidTask);
    }
    auto changed = transition(*task, TransferStatus::Failed);
    if (!changed)
    {
        return changed;
    }
    task->errorCode = errorCode;
    task->retryable = retryable;
    task->bytesPerSecond = 0;
    task->finishedUtcMs = finishedUtcMs;
    return {};
}

std::expected<void, TransferQueueError> TransferQueue::needsAttention(const std::string_view taskId,
                                                                      const std::string_view reasonCode,
                                                                      const std::string_view conflictedDestination)
{
    TransferTask *task = findMutable(taskId);
    if (task == nullptr)
    {
        return std::unexpected(TransferQueueError::TaskNotFound);
    }
    if (reasonCode.empty() || reasonCode.find('\0') != std::string_view::npos)
    {
        return std::unexpected(TransferQueueError::InvalidTask);
    }
    if (!conflictedDestination.empty()
        && (task->direction != TransferDirection::LocalCopy
            || conflictedDestination.find('\0') != std::string_view::npos))
        return std::unexpected(TransferQueueError::InvalidTask);
    auto changed = transition(*task, TransferStatus::NeedsAttention);
    if (!changed)
    {
        return changed;
    }
    task->errorCode = reasonCode;
    if (!conflictedDestination.empty())
    {
        task->destinationPath = conflictedDestination;
        task->transferredBytes = 0;
    }
    task->bytesPerSecond = 0;
    return {};
}

std::expected<void, TransferQueueError> TransferQueue::cancel(const std::string_view taskId,
                                                              const std::int64_t finishedUtcMs)
{
    TransferTask *task = findMutable(taskId);
    if (task == nullptr)
    {
        return std::unexpected(TransferQueueError::TaskNotFound);
    }
    const TransferStatus destination =
        task->status == TransferStatus::Running ? TransferStatus::Cancelling : TransferStatus::Cancelled;
    auto changed = transition(*task, destination);
    if (!changed)
    {
        return changed;
    }
    task->bytesPerSecond = 0;
    if (destination == TransferStatus::Cancelled)
    {
        task->finishedUtcMs = finishedUtcMs;
    }
    return {};
}

std::expected<void, TransferQueueError> TransferQueue::pause(const std::string_view taskId)
{
    TransferTask *task = findMutable(taskId);
    if (task == nullptr)
    {
        return std::unexpected(TransferQueueError::TaskNotFound);
    }
    const TransferStatus destination =
        task->status == TransferStatus::Running ? TransferStatus::Pausing : TransferStatus::Paused;
    auto changed = transition(*task, destination);
    if (!changed)
    {
        return changed;
    }
    task->bytesPerSecond = 0;
    return {};
}

std::expected<void, TransferQueueError> TransferQueue::markPaused(const std::string_view taskId,
                                                                  const std::uint64_t transferredBytes)
{
    TransferTask *task = findMutable(taskId);
    if (task == nullptr)
    {
        return std::unexpected(TransferQueueError::TaskNotFound);
    }
    if (task->totalBytes != 0 && transferredBytes > task->totalBytes)
    {
        return std::unexpected(TransferQueueError::InvalidProgress);
    }
    auto changed = transition(*task, TransferStatus::Paused);
    if (!changed)
    {
        return changed;
    }
    task->transferredBytes = transferredBytes;
    task->bytesPerSecond = 0;
    task->finishedUtcMs.reset();
    return {};
}

std::expected<void, TransferQueueError> TransferQueue::resume(const std::string_view taskId)
{
    TransferTask *task = findMutable(taskId);
    if (task == nullptr)
    {
        return std::unexpected(TransferQueueError::TaskNotFound);
    }
    auto changed = transition(*task, TransferStatus::Queued);
    if (!changed)
    {
        return changed;
    }
    task->bytesPerSecond = 0;
    task->startedUtcMs.reset();
    task->finishedUtcMs.reset();
    task->errorCode.clear();
    return {};
}

std::expected<void, TransferQueueError> TransferQueue::retry(const std::string_view taskId)
{
    TransferTask *task = findMutable(taskId);
    if (task == nullptr)
    {
        return std::unexpected(TransferQueueError::TaskNotFound);
    }
    if (!task->retryable)
    {
        return std::unexpected(TransferQueueError::InvalidTransition);
    }
    auto changed = transition(*task, TransferStatus::Queued);
    if (!changed)
    {
        return changed;
    }
    if (task->errorCode == "invalid-task" || task->direction == TransferDirection::RemoteCopy
        || task->direction == TransferDirection::LocalCopy)
    {
        task->transferredBytes = 0;
    }
    task->bytesPerSecond = 0;
    task->startedUtcMs.reset();
    task->finishedUtcMs.reset();
    task->errorCode.clear();
    return {};
}

std::expected<void, TransferQueueError> TransferQueue::dismiss(const std::string_view taskId)
{
    const auto position = std::ranges::find(m_tasks, taskId, &TransferTask::id);
    if (position == m_tasks.end())
    {
        return std::unexpected(TransferQueueError::TaskNotFound);
    }
    if (position->status != TransferStatus::Completed && position->status != TransferStatus::Failed
        && position->status != TransferStatus::Cancelled)
    {
        return std::unexpected(TransferQueueError::InvalidTransition);
    }
    m_tasks.erase(position);
    return {};
}

std::size_t TransferQueue::dismissFinished()
{
    return std::erase_if(m_tasks, [](const TransferTask &task) {
        return task.status == TransferStatus::Completed || task.status == TransferStatus::Failed
               || task.status == TransferStatus::Cancelled;
    });
}

TransferTask *TransferQueue::findMutable(const std::string_view taskId) noexcept
{
    const auto found = std::ranges::find(m_tasks, taskId, &TransferTask::id);
    return found == m_tasks.end() ? nullptr : &*found;
}

std::expected<void, TransferQueueError> TransferQueue::transition(TransferTask &task, const TransferStatus status)
{
    if (!canTransition(task.status, status))
    {
        return std::unexpected(TransferQueueError::InvalidTransition);
    }
    task.status = status;
    return {};
}

} // namespace ztermy::sftp
