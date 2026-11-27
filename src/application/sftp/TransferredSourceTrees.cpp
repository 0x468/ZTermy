#include "TransferredSourceTrees.h"

#include "application/sftp/SftpExternalEdit.h"
#include "application/sftp/TransferSourceAdapters.h"
#include "platform/windows/WindowsFileMove.h"

#include <QCryptographicHash>
#include <QDir>
#include <QFile>
#include <QFileInfo>
#include <QUuid>

#include <algorithm>
#include <array>
#include <memory>
#include <ranges>
#include <unordered_map>

namespace ztermy::sftp
{
namespace
{
std::string_view relativeRoot(const std::string_view path)
{
    return path.substr(0, path.find('/'));
}

bool matches(const TransferPlanEntry &expected, const TransferPlanEntry &observed)
{
    return expected.kind == observed.kind && expected.depth == observed.depth
           && expected.sourceModifiedUtcSeconds == observed.sourceModifiedUtcSeconds
           && (expected.kind == TransferPlanEntryKind::Directory || expected.totalBytes == observed.totalBytes);
}

std::unique_ptr<TransferSourceTree> fileTree(SftpClient *client)
{
    if (client)
        return std::make_unique<RemoteTransferSourceTree>(*client);
    return std::make_unique<LocalTransferSourceTree>();
}

std::optional<QByteArray> fingerprint(SftpClient *remote, TransferSourceTree &tree, const std::string &path,
                                      std::uint64_t size, const std::stop_token &stopToken)
{
    if (remote)
    {
        auto digest = fingerprintSftpFile(*remote, path, size, stopToken);
        return digest ? std::optional(std::move(*digest)) : std::nullopt;
    }

    const auto original = tree.stat(path, stopToken);
    QFile file(QString::fromStdString(path));
    if (!original || original->type != EntryType::RegularFile || original->size != size
        || !file.open(QIODevice::ReadOnly))
        return std::nullopt;
    std::array<char, 64UZ * 1024> buffer{};
    QCryptographicHash hash(QCryptographicHash::Sha256);
    std::uint64_t readBytes = 0;
    while (!stopToken.stop_requested())
    {
        const auto read = file.read(buffer.data(), static_cast<qint64>(buffer.size()));
        if (read < 0 || static_cast<std::uint64_t>(read) > size - readBytes)
            return std::nullopt;
        if (read == 0)
            break;
        readBytes += static_cast<std::uint64_t>(read);
        hash.addData(QByteArrayView(buffer.data(), read));
    }
    const auto current = tree.stat(path, stopToken);
    if (stopToken.stop_requested() || readBytes != size || !current || current->type != EntryType::RegularFile
        || current->size != size || current->modifiedUtcSeconds != original->modifiedUtcSeconds)
        return std::nullopt;
    return hash.result();
}
} // namespace

std::vector<MatchingTransferredSourceTree> matchingTransferredSourceTrees(const TransferBatch &completed,
                                                                          TransferSourceTree &current,
                                                                          const std::stop_token &stopToken)
{
    const auto roots = deliveredTransferSourceRoots(completed);
    if (roots.empty())
        return {};
    std::unordered_map<std::string_view, std::string_view> aliases;
    for (const auto &entry : completed.entries)
        if (entry.depth == 0 && std::ranges::contains(roots, entry.sourcePath))
            aliases.emplace(entry.relativePath, entry.sourcePath);
    std::unordered_map<std::string_view, std::vector<const TransferPlanEntry *>> expectedTrees;
    for (const auto &entry : completed.entries)
        if (const auto alias = aliases.find(relativeRoot(entry.relativePath)); alias != aliases.end())
            expectedTrees[alias->second].push_back(&entry);

    std::vector<MatchingTransferredSourceTree> candidates;
    for (const auto &root : roots)
    {
        if (stopToken.stop_requested())
            return {};
        const TransferPlanRequest latestRequest{
            .batchId = completed.id,
            .endpointId = completed.endpointId,
            .destinationEndpointId = completed.destinationEndpointId,
            .displayName = completed.displayName,
            .destinationRoot = completed.destinationRoot,
            .sourceRoots = {root},
            .direction = completed.direction,
        };
        const auto observed = planTransferTree(latestRequest, current, stopToken);
        const auto &expected = expectedTrees.at(root);
        if (!observed || observed->entries.size() != expected.size())
            continue;
        std::unordered_map<std::string_view, const TransferPlanEntry *> byPath;
        for (const auto &entry : observed->entries)
            byPath.emplace(entry.sourcePath, &entry);
        if (!std::ranges::all_of(expected, [&](const TransferPlanEntry *old) {
                const auto now = byPath.find(old->sourcePath);
                return now != byPath.end() && matches(*old, *now->second);
            }))
            continue;

        MatchingTransferredSourceTree matching{.root = root};
        matching.entries.reserve(expected.size());
        for (const auto *entry : expected | std::views::reverse)
            matching.entries.push_back(*entry);
        candidates.push_back(std::move(matching));
    }
    if (stopToken.stop_requested())
        return {};
    return candidates;
}

std::vector<MatchingTransferredSourceTree> verifyWrittenTransferTrees(const TransferBatchReceipt &receipt,
                                                                      SftpClient *source, SftpClient *target,
                                                                      const std::stop_token &stopToken)
{
    const auto direction = receipt.batch.direction;
    if ((source != nullptr)
            != (direction == TransferBatchDirection::RemoteCopy || direction == TransferBatchDirection::Download)
        || (target != nullptr)
               != (direction == TransferBatchDirection::RemoteCopy || direction == TransferBatchDirection::Upload))
        return {};

    auto sourceTree = fileTree(source);
    auto targetTree = fileTree(target);
    auto candidates = matchingTransferredSourceTrees(receipt.batch, *sourceTree, stopToken);
    const std::string root = receipt.batch.destinationRoot.ends_with('/') ? receipt.batch.destinationRoot
                                                                          : receipt.batch.destinationRoot + '/';
    std::erase_if(candidates, [&](const MatchingTransferredSourceTree &tree) {
        return !std::ranges::all_of(tree.entries, [&](const TransferPlanEntry &entry) {
            if (stopToken.stop_requested())
                return false;
            if (entry.kind == TransferPlanEntryKind::Directory)
            {
                const auto destination = targetTree->stat(root + entry.relativePath, stopToken);
                return destination && destination->type == EntryType::Directory;
            }
            const auto destination = receipt.writtenFiles.constFind(entry.childTaskId);
            if (destination == receipt.writtenFiles.cend())
                return false;
            const auto before = fingerprint(source, *sourceTree, entry.sourcePath, entry.totalBytes, stopToken);
            if (!before)
                return false;
            const auto after = fingerprint(target, *targetTree, destination.value(), entry.totalBytes, stopToken);
            return after && *before == *after;
        });
    });
    if (stopToken.stop_requested())
        return {};
    return candidates;
}
namespace
{
SftpMoveCleanupResult finishTransferredMove(const TransferBatchReceipt &receipt, SftpClient *source, SftpClient *target,
                                            const std::stop_token &stopToken)
{
    SftpMoveCleanupResult result;
    const auto direction = source ? (target ? TransferBatchDirection::RemoteCopy : TransferBatchDirection::Download)
                                  : (target ? TransferBatchDirection::Upload : TransferBatchDirection::LocalCopy);
    if (receipt.batch.direction != direction)
        return result;

    auto original = fileTree(source);
    const auto rename = [source](const std::string &from, const std::string &to, const std::stop_token &token) {
        using Error = ssh::SshTransportErrorKind;
        if (source)
            return source->renameEntry(from, to, false, token);
        if (token.stop_requested())
            return std::expected<void, ssh::SshTransportError>(
                std::unexpected(ssh::SshTransportError{.kind = Error::Cancelled}));
        if (platform::renameWindowsFileNoReplace(QString::fromStdString(from), QString::fromStdString(to))
            != platform::FileRenameResult::Moved)
            return std::expected<void, ssh::SshTransportError>(
                std::unexpected(ssh::SshTransportError{.kind = Error::ProtocolError}));
        return std::expected<void, ssh::SshTransportError>{};
    };
    for (auto &tree : matchingTransferredSourceTrees(receipt.batch, *original, stopToken))
    {
        if (stopToken.stop_requested())
            break;
        const auto name = ".ztermy-move-" + QUuid::createUuid().toString(QUuid::WithoutBraces).toStdString();
        std::string parked;
        if (source)
        {
            const auto joined = joinRemotePath(parentRemotePath(tree.root), name);
            if (joined)
                parked = *joined;
        }
        else
        {
            parked =
                QFileInfo(QString::fromStdString(tree.root)).dir().filePath(QString::fromStdString(name)).toStdString();
        }
        if (parked.empty())
            continue;
        const auto prefix = tree.root + '/';
        if (!std::ranges::all_of(tree.entries, [&](const auto &entry) {
                return entry.sourcePath == tree.root || entry.sourcePath.starts_with(prefix);
            }))
            continue;

        TransferBatchReceipt staged{
            .batch = {.id = receipt.batch.id,
                      .endpointId = receipt.batch.endpointId,
                      .destinationEndpointId = receipt.batch.destinationEndpointId,
                      .displayName = receipt.batch.displayName,
                      .destinationRoot = receipt.batch.destinationRoot,
                      .sourceRoots = {parked},
                      .direction = receipt.batch.direction,
                      .status = TransferBatchStatus::Completed},
        };
        for (auto &entry : tree.entries | std::views::reverse)
        {
            entry.sourcePath = parked + entry.sourcePath.substr(tree.root.size());
            if (const auto written = receipt.writtenFiles.constFind(entry.childTaskId);
                written != receipt.writtenFiles.cend())
                staged.writtenFiles.insert(written.key(), written.value());
            staged.batch.entries.push_back(std::move(entry));
        }

        const auto renamed = rename(tree.root, parked, stopToken);
        if (!renamed)
        {
            using Error = ssh::SshTransportErrorKind;
            if (renamed.error().kind == Error::ConnectionLost || renamed.error().kind == Error::TimedOut
                || renamed.error().kind == Error::Cancelled)
                result.recoveryPaths.push_back(parked);
            continue;
        }
        // Two endpoints can be aliases. Verify after parking: if the destination
        // disappears along with the source pathname, there was only one copy.
        const auto verified = verifyWrittenTransferTrees(staged, source, target, stopToken);
        const bool removed = !verified.empty() && std::ranges::all_of(verified.front().entries, [&](const auto &entry) {
            if (stopToken.stop_requested())
                return false;
            const bool isDirectory = entry.kind == TransferPlanEntryKind::Directory;
            auto parent = entry.sourcePath;
            while (parent != parked)
            {
                parent = parentRemotePath(parent);
                const auto ancestor = original->stat(parent, stopToken);
                if (!ancestor || ancestor->type != EntryType::Directory)
                    return false;
            }
            const auto observed = original->stat(entry.sourcePath, stopToken);
            if (!observed || observed->type != (isDirectory ? EntryType::Directory : EntryType::RegularFile)
                || (!isDirectory
                    && (observed->size != entry.totalBytes
                        || observed->modifiedUtcSeconds != entry.sourceModifiedUtcSeconds)))
                return false;
            if (source)
                return source->removeEntry(entry.sourcePath, isDirectory, stopToken).has_value();
            const auto localPath = QString::fromStdString(entry.sourcePath);
            return isDirectory ? QDir().rmdir(localPath) : QFile::remove(localPath);
        });
        if (removed)
            result.removedRoots.push_back(std::move(tree.root));
        else if (!rename(parked, tree.root, {}))
            result.recoveryPaths.push_back(std::move(parked));
    }
    return result;
}
} // namespace

SftpMoveCleanupResult finishTransferredRemoteMove(const TransferBatchReceipt &receipt, SftpClient &source,
                                                  SftpClient *target, const std::stop_token &stopToken)
{
    return finishTransferredMove(receipt, &source, target, stopToken);
}

SftpMoveCleanupResult finishTransferredLocalMove(const TransferBatchReceipt &receipt, SftpClient *target,
                                                 const std::stop_token &stopToken)
{
    return finishTransferredMove(receipt, nullptr, target, stopToken);
}

LocalRenameResult renameLocalMoveCandidates(const QStringList &paths, const QString &sourceDirectory,
                                            const QString &targetDirectory, const std::stop_token &stopToken)
{
    LocalRenameResult result;
    const QDir destination(targetDirectory);
    if (!destination.isAbsolute() || !destination.exists()
        || sourceDirectory.compare(targetDirectory, Qt::CaseInsensitive) == 0)
        return result;
    LocalTransferSourceTree original;
    for (const auto &path : paths)
    {
        if (stopToken.stop_requested())
            break;
        const QFileInfo entry(path);
        if (!entry.isAbsolute() || entry.absolutePath().compare(sourceDirectory, Qt::CaseInsensitive) != 0)
            continue;
        const auto observed = original.stat(path.toStdString(), stopToken);
        if (!observed || (observed->type != EntryType::RegularFile && observed->type != EntryType::Directory))
            continue;
        switch (platform::renameWindowsFileNoReplace(path, destination.filePath(entry.fileName())))
        {
            case platform::FileRenameResult::Moved:
                result.moved.push_back(path);
                break;
            case platform::FileRenameResult::DifferentVolume:
                result.needsCopy.push_back(path);
                break;
            case platform::FileRenameResult::Failed:
                break;
        }
    }
    return result;
}
} // namespace ztermy::sftp
