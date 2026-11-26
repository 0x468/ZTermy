#include "application/sftp/SftpTextEdit.h"

#include <QScopeGuard>
#include <QStringConverter>
#include <QUuid>

#include <algorithm>
#include <array>
#include <utility>

namespace ztermy::sftp
{
namespace
{
SftpTextEditError remoteError(const ssh::SshTransportError &error)
{
    return error.kind == ssh::SshTransportErrorKind::Cancelled ? SftpTextEditError::Cancelled
                                                               : SftpTextEditError::RemoteIo;
}

bool editableText(const QByteArray &bytes)
{
    if (bytes.size() > maximumEditableSftpBytes || bytes.contains('\0'))
        return false;
    QStringDecoder decoder(QStringConverter::Utf8, QStringConverter::Flag::Stateless);
    [[maybe_unused]] const QString decoded = decoder(bytes);
    return !decoder.hasError();
}

bool supportsMetadata(const DirectoryEntry &entry)
{
    return entry.type == EntryType::RegularFile && entry.ownerId && entry.groupId && (entry.permissions & 07000) == 0;
}

bool sameModeAndOwner(const DirectoryEntry &first, const DirectoryEntry &second)
{
    return first.type == second.type && first.ownerId == second.ownerId && first.groupId == second.groupId
           && (first.permissions & 07777) == (second.permissions & 07777);
}
} // namespace

std::expected<SftpTextSnapshot, SftpTextEditError> loadSftpText(SftpClient &client, const std::string_view path,
                                                                const std::stop_token &token)
{
    if (token.stop_requested())
        return std::unexpected(SftpTextEditError::Cancelled);
    auto normal = normalizeRemotePath(path);
    if (!normal || *normal == "/")
        return std::unexpected(SftpTextEditError::UnsupportedFile);
    auto entry = client.statEntry(*normal, token);
    if (!entry)
        return std::unexpected(remoteError(entry.error()));
    if (!*entry || !supportsMetadata(**entry))
        return std::unexpected(SftpTextEditError::UnsupportedFile);
    if ((*entry)->size > static_cast<std::uint64_t>(maximumEditableSftpBytes))
        return std::unexpected(SftpTextEditError::InvalidText);
    if (const auto opened = client.openFileForRead(*normal, token); !opened)
        return std::unexpected(remoteError(opened.error()));
    auto close = qScopeGuard([&] {
        [[maybe_unused]] const auto closed = client.closeFile({});
    });
    QByteArray bytes;
    std::array<char, 8192> buffer{};
    while (bytes.size() <= maximumEditableSftpBytes)
    {
        const auto remaining = static_cast<std::size_t>(maximumEditableSftpBytes + 1 - bytes.size());
        const auto read = client.readFile(std::span(buffer).first(std::min(buffer.size(), remaining)), token);
        if (!read)
            return std::unexpected(remoteError(read.error()));
        if (*read == 0)
            break;
        bytes.append(buffer.data(), static_cast<qsizetype>(*read));
    }
    if (const auto closed = client.closeFile(token); !closed)
        return std::unexpected(remoteError(closed.error()));
    close.dismiss();
    if (!editableText(bytes))
        return std::unexpected(SftpTextEditError::InvalidText);
    return SftpTextSnapshot{.path = std::move(*normal), .bytes = std::move(bytes), .metadata = std::move(**entry)};
}

std::expected<void, SftpTextEditError> saveSftpText(SftpClient &client, const SftpTextSnapshot &original,
                                                    const QByteArray &edited, const std::stop_token &token)
{
    if (token.stop_requested())
        return std::unexpected(SftpTextEditError::Cancelled);
    if (!editableText(edited))
        return std::unexpected(SftpTextEditError::InvalidText);
    if (!supportsMetadata(original.metadata))
        return std::unexpected(SftpTextEditError::UnsupportedFile);
    const auto path = normalizeRemotePath(original.path);
    if (!path || *path == "/")
        return std::unexpected(SftpTextEditError::UnsupportedFile);
    if (original.bytes == edited)
        return {};

    const auto temporary = joinRemotePath(parentRemotePath(*path),
                                          ".ztermy-edit-" + QUuid::createUuid().toString(QUuid::Id128).toStdString());
    if (!temporary)
        return std::unexpected(SftpTextEditError::UnsupportedFile);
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
    if (!edited.isEmpty())
    {
        const auto input = std::span(edited.constData(), static_cast<std::size_t>(edited.size()));
        if (const auto written = client.writeFile(input, token); !written)
            return std::unexpected(remoteError(written.error()));
    }
    if (const auto mode = client.setOpenFilePermissions(original.metadata, token); !mode)
        return std::unexpected(remoteError(mode.error()));
    if (const auto closed = client.closeFile(token); !closed)
        return std::unexpected(remoteError(closed.error()));
    handleOpen = false;
    const auto staged = client.statEntry(*temporary, token);
    if (!staged)
        return std::unexpected(remoteError(staged.error()));
    if (!*staged || !sameModeAndOwner(original.metadata, **staged))
        return std::unexpected(SftpTextEditError::UnsupportedFile);

    // SFTP has no conditional rename. Check the original immediately before
    // committing, but do not claim a transaction against concurrent clients.
    const auto current = loadSftpText(client, *path, token);
    if (!current)
        return std::unexpected(current.error() == SftpTextEditError::UnsupportedFile
                                       || current.error() == SftpTextEditError::InvalidText
                                   ? SftpTextEditError::Changed
                                   : current.error());
    if (current->bytes != original.bytes || !sameModeAndOwner(original.metadata, current->metadata)
        || current->metadata.modifiedUtcSeconds != original.metadata.modifiedUtcSeconds)
        return std::unexpected(SftpTextEditError::Changed);
    if (const auto committed = client.renameEntry(*temporary, *path, true, token); !committed)
        return std::unexpected(remoteError(committed.error()));
    discard.dismiss();
    return {};
}

} // namespace ztermy::sftp
