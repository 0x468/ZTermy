#include "application/sftp/SftpExternalEdit.h"

#include <QCryptographicHash>
#include <QDateTime>
#include <QFile>
#include <QFileInfo>
#include <QSaveFile>
#include <QScopeGuard>
#include <QUuid>

#include <array>
#include <utility>

namespace ztermy::sftp
{
namespace
{
using Error = SftpExternalEditError;
constexpr std::size_t transferChunkSize = std::size_t{64} * 1024;

Error remoteError(const ssh::SshTransportError &error)
{
    return error.kind == ssh::SshTransportErrorKind::Cancelled ? Error::Cancelled : Error::RemoteIo;
}

bool samePermissions(const DirectoryEntry &a, const DirectoryEntry &b)
{
    return a.type == b.type && a.ownerId == b.ownerId && a.groupId == b.groupId
           && (a.permissions & 07777) == (b.permissions & 07777);
}

bool sameRevision(const DirectoryEntry &a, const DirectoryEntry &b)
{
    return samePermissions(a, b) && a.size == b.size && a.modifiedUtcSeconds == b.modifiedUtcSeconds;
}

std::expected<DirectoryEntry, Error> regularFile(SftpClient &client, const std::string_view path,
                                                 const std::stop_token &token)
{
    if (token.stop_requested())
        return std::unexpected(Error::Cancelled);
    auto entry = client.statEntry(path, token);
    if (!entry)
        return std::unexpected(remoteError(entry.error()));
    if (!*entry || (*entry)->type != EntryType::RegularFile)
        return std::unexpected(Error::UnsupportedFile);
    return std::move(**entry);
}

std::expected<QByteArray, Error> readRemote(SftpClient &client, const std::string_view path,
                                            const DirectoryEntry &expected, QIODevice *destination,
                                            const std::stop_token &token)
{
    if (const auto opened = client.openFileForRead(path, token); !opened)
        return std::unexpected(remoteError(opened.error()));
    auto close = qScopeGuard([&] {
        [[maybe_unused]] const auto closed = client.closeFile({});
    });
    std::array<char, transferChunkSize> buffer{};
    QCryptographicHash hash(QCryptographicHash::Sha256);
    std::uint64_t copied{};
    for (;;)
    {
        const auto read = client.readFile(buffer, token);
        if (!read)
            return std::unexpected(remoteError(read.error()));
        if (*read == 0)
            break;
        if (*read > expected.size - copied)
            return std::unexpected(Error::Changed);
        const auto bytes = static_cast<qsizetype>(*read);
        if (destination && destination->write(buffer.data(), bytes) != bytes)
            return std::unexpected(Error::LocalIo);
        hash.addData(QByteArrayView(buffer.data(), bytes));
        copied += *read;
    }
    if (const auto closed = client.closeFile(token); !closed)
        return std::unexpected(remoteError(closed.error()));
    close.dismiss();
    const auto observed = regularFile(client, path, token);
    if (!observed)
        return std::unexpected(observed.error() == Error::UnsupportedFile ? Error::Changed : observed.error());
    if (copied != expected.size || !sameRevision(expected, *observed))
        return std::unexpected(Error::Changed);
    return hash.result();
}
} // namespace

std::expected<QByteArray, SftpExternalEditError> fingerprintSftpFile(SftpClient &client,
                                                                     const std::string_view remotePath,
                                                                     const std::uint64_t expectedSize,
                                                                     const std::stop_token &token)
{
    const auto path = normalizeRemotePath(remotePath);
    if (!path)
        return std::unexpected(Error::UnsupportedFile);
    const auto entry = regularFile(client, *path, token);
    if (!entry)
        return std::unexpected(entry.error());
    if (entry->size != expectedSize)
        return std::unexpected(Error::Changed);
    return readRemote(client, *path, *entry, nullptr, token);
}

std::expected<SftpExternalSnapshot, SftpExternalEditError>
copySftpFileForExternalOpen(SftpClient &client, const std::string_view remotePath, const QString &localPath,
                            const std::stop_token &token)
{
    auto path = normalizeRemotePath(remotePath);
    if (!path || *path == "/")
        return std::unexpected(Error::UnsupportedFile);
    auto original = regularFile(client, *path, token);
    if (!original)
        return std::unexpected(original.error());
    const QFileInfo target(localPath);
    if (target.exists() || target.isSymbolicLink())
        return std::unexpected(Error::LocalIo);
    QSaveFile destination(localPath);
    if (!destination.open(QIODevice::WriteOnly))
        return std::unexpected(Error::LocalIo);
    auto digest = readRemote(client, *path, *original, &destination, token);
    if (!digest)
        return std::unexpected(digest.error());
    if (token.stop_requested())
        return std::unexpected(Error::Cancelled);
    if (!destination.commit())
        return std::unexpected(Error::LocalIo);
    return SftpExternalSnapshot{.remotePath = std::move(*path),
                                .metadata = std::move(*original),
                                .digest = std::move(*digest)};
}

std::expected<SftpExternalSnapshot, SftpExternalEditError> saveSftpExternalFile(SftpClient &client,
                                                                                const SftpExternalSnapshot &original,
                                                                                const QString &localPath,
                                                                                const std::stop_token &token)
{
    if (token.stop_requested())
        return std::unexpected(Error::Cancelled);
    const auto &metadata = original.metadata;
    if (metadata.type != EntryType::RegularFile || !metadata.ownerId || !metadata.groupId
        || (metadata.permissions & 07000) != 0)
        return std::unexpected(Error::UnsupportedFile);

    const QFileInfo before(localPath);
    QFile local(localPath);
    if (!before.isFile() || before.isSymbolicLink() || !local.open(QIODevice::ReadOnly))
        return std::unexpected(Error::LocalIo);
    const auto localSize = local.size();
    const auto localModified = before.lastModified();
    const auto temporary = joinRemotePath(parentRemotePath(original.remotePath),
                                          ".ztermy-edit-" + QUuid::createUuid().toString(QUuid::Id128).toStdString());
    if (!temporary)
        return std::unexpected(Error::UnsupportedFile);
    if (const auto opened = client.openPrivateFile(*temporary, token); !opened)
        return std::unexpected(remoteError(opened.error()));
    bool handleOpen = true;
    auto discard = qScopeGuard([&] {
        if (handleOpen)
        {
            [[maybe_unused]] const auto closed = client.closeFile({});
        }
        [[maybe_unused]] const auto removed = client.removeEntry(*temporary, false, {});
    });
    QCryptographicHash hash(QCryptographicHash::Sha256);
    std::array<char, transferChunkSize> buffer{};
    qint64 copied{};
    for (;;)
    {
        if (token.stop_requested())
            return std::unexpected(Error::Cancelled);
        const auto count = local.read(buffer.data(), static_cast<qint64>(buffer.size()));
        if (count < 0 || count > localSize - copied)
            return std::unexpected(Error::LocalIo);
        if (count == 0)
            break;
        if (const auto written = client.writeFile(std::span(buffer).first(static_cast<std::size_t>(count)), token);
            !written)
            return std::unexpected(remoteError(written.error()));
        copied += count;
        hash.addData(QByteArrayView(buffer.data(), count));
    }
    const QFileInfo after(localPath);
    if (copied != localSize || after.size() != localSize || after.lastModified() != localModified)
        return std::unexpected(Error::LocalIo);
    const auto editedDigest = hash.result();
    if (editedDigest == original.digest)
        return original;
    if (const auto mode = client.setOpenFilePermissions(metadata, token); !mode)
        return std::unexpected(remoteError(mode.error()));
    if (const auto closed = client.closeFile(token); !closed)
        return std::unexpected(remoteError(closed.error()));
    handleOpen = false;
    auto staged = regularFile(client, *temporary, token);
    if (!staged)
        return std::unexpected(staged.error());
    if (!samePermissions(metadata, *staged) || std::cmp_not_equal(staged->size, copied))
        return std::unexpected(Error::UnsupportedFile);
    const auto current = regularFile(client, original.remotePath, token);
    if (!current)
        return std::unexpected(current.error() == Error::UnsupportedFile ? Error::Changed : current.error());
    if (!sameRevision(metadata, *current))
        return std::unexpected(Error::Changed);
    const auto digest = readRemote(client, original.remotePath, *current, nullptr, token);
    if (!digest)
        return std::unexpected(digest.error());
    if (*digest != original.digest)
        return std::unexpected(Error::Changed);
    // SFTP does not offer a conditional rename; keep the recheck adjacent to
    // the atomic replacement, and never fall back to removing the original.
    if (const auto committed = client.renameEntry(*temporary, original.remotePath, true, token); !committed)
        return std::unexpected(remoteError(committed.error()));
    discard.dismiss();
    staged->name = metadata.name;
    staged->remotePath = metadata.remotePath;
    return SftpExternalSnapshot{.remotePath = original.remotePath,
                                .metadata = std::move(*staged),
                                .digest = editedDigest};
}

} // namespace ztermy::sftp
