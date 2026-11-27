#include "PackedDownloadBatch.h"
#include "PackedArchivePublish.h"
#include "PackedArchiveReceive.h"

#include "platform/windows/WindowsArchiveConversion.h"

#include <QDir>
#include <QFileInfo>
#include <QTemporaryFile>

#include <algorithm>
#include <set>
#include <unordered_set>

namespace ztermy::sftp
{
namespace
{
constexpr std::size_t maximumPackedEntries = 20'000;
constexpr std::uint64_t maximumExpanded = 64ULL * 1024 * 1024 * 1024;

QString utf8(const std::string_view value)
{
    return QString::fromUtf8(value.data(), static_cast<qsizetype>(value.size()));
}

std::optional<PackedDownloadPlan> prepare(const TransferBatch &batch)
{
    if (batch.direction != TransferBatchDirection::Download || batch.sourceRoots.empty() || batch.entries.empty()
        || batch.entries.size() > maximumPackedEntries)
        return std::nullopt;
    const QDir destination(utf8(batch.destinationRoot));
    if (!destination.isAbsolute() || !destination.exists())
        return std::nullopt;
    std::uint64_t total = 0;
    std::set<QString> windowsNames;
    for (const auto &entry : batch.entries)
    {
        if ((entry.kind != TransferPlanEntryKind::Directory && entry.kind != TransferPlanEntryKind::RegularFile)
            || entry.status != TransferPlanEntryStatus::Pending || entry.totalBytes > maximumExpanded - total)
            return std::nullopt;
        const auto path = utf8(entry.relativePath);
        if (!std::ranges::all_of(QStringView(path).split(u'/'), platform::validWindowsArchiveComponent)
            || !windowsNames.insert(path.toCaseFolded()).second)
            return std::nullopt;
        total += entry.totalBytes;
    }
    const auto parent = parentRemotePath(batch.sourceRoots.front());
    std::vector<DirectoryEntry> roots;
    roots.reserve(batch.sourceRoots.size());
    for (const auto &path : batch.sourceRoots)
    {
        const auto entry = std::ranges::find(batch.entries, path, &TransferPlanEntry::sourcePath);
        if (entry == batch.entries.end() || entry->depth != 0 || parentRemotePath(path) != parent)
            return std::nullopt;
        const QFileInfo existing(destination.absoluteFilePath(utf8(entry->relativePath)));
        if (existing.exists() || existing.isSymLink())
            return std::nullopt;
        roots.push_back(
            {.name = entry->relativePath,
             .remotePath = path,
             .type = entry->kind == TransferPlanEntryKind::Directory ? EntryType::Directory : EntryType::RegularFile});
    }
    auto plan = makePackedDownloadPlan(parent, roots, PackedCodec::TarGzip);
    return plan ? std::optional(std::move(*plan)) : std::nullopt;
}

PackedBatchDisposition finish(TransferBatch &batch, const PackedDownloadPlan &plan, const std::size_t published,
                              const bool cancelled, const std::string_view error)
{
    std::unordered_set<std::string_view> completed;
    for (const auto &root : std::span(plan.roots).first(published))
        completed.insert(root.name);
    for (auto &entry : batch.entries)
    {
        const std::string_view path(entry.relativePath);
        if (completed.contains(path.substr(0, path.find('/'))))
        {
            entry.status = TransferPlanEntryStatus::Completed;
            entry.transferredBytes = entry.totalBytes;
        }
        else
        {
            entry.status = cancelled ? TransferPlanEntryStatus::Cancelled : TransferPlanEntryStatus::Failed;
            entry.errorCode = cancelled ? std::string{} : std::string(error);
        }
    }
    batch.status = cancelled       ? TransferBatchStatus::Cancelled
                   : error.empty() ? TransferBatchStatus::Completed
                                   : TransferBatchStatus::Failed;
    batch.discoveryErrorCode = cancelled ? std::string{} : std::string(error);
    return PackedBatchDisposition::Finished;
}
} // namespace

PackedBatchDisposition tryPackedDownloadBatch(TransferBatch &batch, const TransferRequestProvider &provider,
                                              const std::stop_token &token)
{
    using Result = PackedBatchDisposition;
    if (!provider)
        return Result::UseOrdinarySftp;
    const auto plan = prepare(batch);
    if (!plan)
        return Result::UseOrdinarySftp;
    if (token.stop_requested())
        return finish(batch, *plan, 0, true, "cancelled");
    auto request = provider();
    if (!request)
        return Result::UseOrdinarySftp;
    QTemporaryFile compressed;
    if (!compressed.open())
        return finish(batch, *plan, 0, false, "packed-local-io");
    const ssh::SshConnectionCallbacks callbacks{
        .confirmUnknownHostKey = [](const QString &, const QString &, const QString &) {
            return ssh::UnknownHostKeyDecision::Reject;
        }};
    const auto received = receivePackedArchive(*request, callbacks, *plan, compressed, token);
    if (!received)
    {
        using Error = PackedReceiveError;
        if (received.error() == Error::Unavailable)
            return Result::UseOrdinarySftp;
        const bool cancelled = received.error() == Error::Cancelled;
        return finish(batch, *plan, 0, cancelled, cancelled ? "cancelled" : "packed-receive");
    }
    if (!compressed.flush())
        return finish(batch, *plan, 0, false, "packed-local-io");
    const auto archive = compressed.fileName();
    compressed.close();
    const auto result = publishPackedArchive(archive, utf8(batch.destinationRoot), plan->roots, token, batch);
    if (!result)
    {
        if (result.error() == ExtractError::DestinationExists)
            return Result::UseOrdinarySftp;
        const bool stopped = result.error() == ExtractError::Cancelled;
        return finish(batch, *plan, 0, stopped, stopped ? "cancelled" : "packed-archive");
    }
    const bool cancelled = result->failure == ExtractError::Cancelled;
    return finish(batch, *plan, result->published, cancelled,
                  cancelled         ? "cancelled"
                  : result->failure ? "packed-publication"
                                    : "");
}
} // namespace ztermy::sftp
