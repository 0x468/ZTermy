#include "application/sftp/TransferExecutor.h"

#include <QDateTime>
#include <QDir>
#include <QFile>
#include <QFileInfo>
#include <QScopeGuard>
#include <QTemporaryFile>

#ifdef Q_OS_WIN
#include <Windows.h>
#endif

#include <array>
#include <chrono>
#include <cstdio>
#include <memory>
#include <utility>

namespace ztermy::sftp
{
namespace
{
QString localPath(const std::string_view raw)
{
    const auto text = QString::fromUtf8(raw.data(), static_cast<qsizetype>(raw.size()));
    return QDir::isAbsolutePath(text) && !text.contains(QChar::Null) ? QDir::cleanPath(text) : QString{};
}

EntryType localType(const QFileInfo &entry)
{
    if (entry.isSymbolicLink() || entry.isJunction())
        return EntryType::SymbolicLink;
    if (entry.isFile())
        return EntryType::RegularFile;
    return entry.isDir() ? EntryType::Directory : EntryType::Other;
}

bool isOccupied(const QFileInfo &entry)
{
    return entry.exists() || entry.isSymbolicLink() || entry.isJunction();
}

TransferExecutionResult failure(const TransferExecutionErrorKind kind)
{
    return {.kind = TransferExecutionResultKind::Failed, .error = kind};
}

TransferExecutionResult conflictResult(const LocalCopyFile &file, const QFileInfo &source, const QFileInfo &destination)
{
    return {.kind = TransferExecutionResultKind::NeedsAttention,
            .conflict = FileConflict{
                .taskId = file.id,
                .sourcePath = file.sourcePath,
                .destinationPath = destination.absoluteFilePath().toUtf8().toStdString(),
                .sourceType = EntryType::RegularFile,
                .destinationType = localType(destination),
                .sourceSize = static_cast<std::uint64_t>(source.size()),
                .destinationSize = static_cast<std::uint64_t>(destination.size()),
                .sourceModifiedUtcSeconds = source.lastModified().toSecsSinceEpoch(),
                .destinationModifiedUtcSeconds = destination.lastModified().toSecsSinceEpoch(),
            }};
}

bool commitLocalCopy(const QString &staging, const QString &destination, const bool replace)
{
#ifdef Q_OS_WIN
    const QString from = QDir::toNativeSeparators(staging);
    const QString to = QDir::toNativeSeparators(destination);
    const DWORD flags = replace ? MOVEFILE_WRITE_THROUGH | MOVEFILE_REPLACE_EXISTING : MOVEFILE_WRITE_THROUGH;
    return MoveFileExW(reinterpret_cast<LPCWSTR>(from.utf16()), reinterpret_cast<LPCWSTR>(to.utf16()), flags) != FALSE;
#else
    return replace
               ? std::rename(QFile::encodeName(staging).constData(), QFile::encodeName(destination).constData()) == 0
               : QFile::rename(staging, destination);
#endif
}
} // namespace

TransferExecutionResult executeLocalCopy(const LocalCopyFile &file, const TransferExecutionOptions &options,
                                         const TransferProgressCallback &progress, const std::stop_token &stopToken,
                                         const TransferPauseRequestedCallback &pauseRequested)
{
    using enum TransferExecutionResultKind;
    using enum TransferExecutionErrorKind;
    if (stopToken.stop_requested() || options.conflictAction == ConflictAction::Cancel)
        return {.kind = Cancelled};
    if (options.conflictAction == ConflictAction::Skip)
        return {.kind = Skipped};
    const QFileInfo source(localPath(file.sourcePath));
    const QFileInfo proposed(localPath(file.destinationPath));
    if (localType(source) != EntryType::RegularFile || proposed.filePath().isEmpty() || source == proposed)
        return failure(InvalidTask);
    const auto total = static_cast<std::uint64_t>(source.size());
    const auto sourceModified = source.lastModified();
    if ((file.expectedSize && *file.expectedSize != total)
        || (file.expectedModifiedUtcSeconds && *file.expectedModifiedUtcSeconds != sourceModified.toSecsSinceEpoch()))
        return failure(InvalidTask);

    QFileInfo destination = proposed;
    bool replace = false;
    if (options.conflictAction == ConflictAction::Rename)
    {
        const QFileInfo renamed(localPath(options.renamedDestinationPath));
        if (renamed.filePath().isEmpty() || renamed.absolutePath() != proposed.absolutePath() || renamed == source
            || renamed == proposed || isOccupied(renamed))
            return failure(InvalidConflictRename);
        destination = renamed;
    }
    else if (isOccupied(destination))
    {
        if (!options.conflictAction)
            return conflictResult(file, source, destination);
        if (localType(destination) != EntryType::RegularFile)
            return failure(IncompatibleConflict);
        replace = true;
    }
    const auto replacementSize = replace ? destination.size() : 0;
    const auto replacementModified = replace ? destination.lastModified() : QDateTime{};

    QFile input(source.absoluteFilePath());
    if (!input.open(QIODevice::ReadOnly))
        return failure(LocalIo);
    auto output = std::make_unique<QTemporaryFile>(
        QDir(destination.absolutePath()).filePath(QStringLiteral(".ztermy-local-copy-XXXXXX")));
    if (!output->open())
        return failure(LocalIo);

    std::array<char, std::size_t{256} * 1024> buffer{};
    constexpr auto progressInterval = std::chrono::milliseconds(50);
    const auto started = std::chrono::steady_clock::now();
    auto lastProgress = started;
    std::uint64_t copied = 0;
    for (;;)
    {
        if (stopToken.stop_requested())
            return {.kind = Cancelled};
        if (pauseRequested && pauseRequested())
            return {.kind = Paused};
        const auto count = input.read(buffer.data(), static_cast<qint64>(buffer.size()));
        if (count < 0)
            return failure(LocalIo);
        if (count == 0)
            break;
        if (static_cast<std::uint64_t>(count) > total - copied)
            return failure(InvalidTask);
        if (output->write(buffer.data(), count) != count)
            return failure(LocalIo);
        copied += static_cast<std::uint64_t>(count);
        const auto now = std::chrono::steady_clock::now();
        if (progress && (copied == total || now - lastProgress >= progressInterval))
        {
            const auto elapsed = std::chrono::duration_cast<std::chrono::milliseconds>(now - started).count();
            progress(copied, total, elapsed > 0 ? copied * 1000 / static_cast<std::uint64_t>(elapsed) : 0);
            lastProgress = now;
        }
    }
    if (copied != total)
        return failure(InvalidTask);
    if (!output->flush())
        return failure(LocalIo);
    if (stopToken.stop_requested())
        return {.kind = Cancelled};
    if (pauseRequested && pauseRequested())
        return {.kind = Paused};

    const QFileInfo latestSource(source.absoluteFilePath());
    if (localType(latestSource) != EntryType::RegularFile || latestSource.size() != source.size()
        || latestSource.lastModified() != sourceModified)
        return failure(InvalidTask);
    const QFileInfo latest(destination.absoluteFilePath());
    if (replace && isOccupied(latest)
        && (localType(latest) != EntryType::RegularFile || latest.size() != replacementSize
            || latest.lastModified() != replacementModified))
        return conflictResult(file, source, latest);
    const QString staged = output->fileName();
    auto discard = qScopeGuard([&staged] {
        QFile::remove(staged);
    });
    output->setAutoRemove(false);
    output.reset();
    if (!commitLocalCopy(staged, destination.absoluteFilePath(), replace))
    {
        const QFileInfo current(destination.absoluteFilePath());
        if (!replace && isOccupied(current))
            return conflictResult(file, source, current);
        return failure(CommitFailed);
    }
    discard.dismiss();
    return {.kind = Completed,
            .transferredBytes = copied,
            .finalDestinationPath = destination.absoluteFilePath().toUtf8().toStdString()};
}

} // namespace ztermy::sftp
