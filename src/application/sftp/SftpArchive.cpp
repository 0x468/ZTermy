#include "application/sftp/SftpArchive.h"
#include "application/sftp/TransferSourceAdapters.h"
#include "platform/windows/WindowsArchiveConversion.h"

#include <QFile>
#include <QScopeGuard>
#include <QTemporaryDir>
#include <QUuid>

#include <algorithm>
#include <array>
#include <numeric>
#include <utility>

namespace ztermy::sftp
{
namespace
{
using Error = SftpArchiveError;
constexpr std::size_t tarRecordSize = 512;
constexpr std::size_t archiveChunkSize = std::size_t{64} * 1024;
constexpr std::uint64_t maxTarOctal = 077777777777ULL;
constexpr std::array<char, 2 * tarRecordSize> zeroes{};

Error remoteError(const ssh::SshTransportError &error)
{
    return error.kind == ssh::SshTransportErrorKind::Cancelled ? Error::Cancelled : Error::RemoteIo;
}

bool write(QIODevice &output, const std::span<const char> data)
{
    const auto size = static_cast<qint64>(data.size());
    return output.write(data.data(), size) == size;
}

bool pad(QIODevice &output, std::uint64_t size)
{
    const auto remainder = static_cast<std::size_t>(size % tarRecordSize);
    return remainder == 0 || write(output, std::span(zeroes).first(tarRecordSize - remainder));
}

void setOctal(std::span<char> field, std::uint64_t value)
{
    const auto digits = QByteArray::number(static_cast<qulonglong>(value), 8);
    const auto width = field.size() - 1;
    std::fill_n(field.begin(), width, '0');
    std::ranges::copy(digits, field.begin() + static_cast<std::ptrdiff_t>(width) - digits.size());
    field.back() = '\0';
}

bool writeHeader(QIODevice &output, std::string_view name, const char type, std::uint64_t size, std::uint32_t mode,
                 std::uint64_t modified)
{
    std::array<char, tarRecordSize> header{};
    std::ranges::copy(name, header.begin());
    auto fields = std::span(header);
    setOctal(fields.subspan(100, 8), mode);
    setOctal(fields.subspan(108, 8), 0);
    setOctal(fields.subspan(116, 8), 0);
    setOctal(fields.subspan(124, 12), size);
    setOctal(fields.subspan(136, 12), modified);
    std::fill_n(header.begin() + 148, 8, ' ');
    header[156] = type;
    std::copy_n("ustar", 5, header.begin() + 257);
    std::copy_n("00", 2, header.begin() + 263);
    const auto checksum = std::accumulate(header.begin(), header.end(), std::uint64_t{}, [](auto sum, char byte) {
        return sum + static_cast<unsigned char>(byte);
    });
    setOctal(fields.subspan(148, 7), checksum);
    return write(output, header);
}

void appendPax(std::string &attributes, const std::string &attribute)
{
    const auto bodySize = attribute.size() + 2;
    std::size_t length = bodySize + 1;
    while (length != bodySize + std::to_string(length).size())
        length = bodySize + std::to_string(length).size();
    attributes += std::to_string(length) + ' ' + attribute + '\n';
}

bool writeMember(QIODevice &output, const TransferPlanEntry &entry, const DirectoryEntry &metadata,
                 const std::size_t ordinal)
{
    const bool directory = entry.kind == TransferPlanEntryKind::Directory;
    const std::string name = entry.relativePath + (directory ? "/" : "");
    const auto size = directory ? 0 : entry.totalBytes;
    const auto modified = metadata.modifiedUtcSeconds.value_or(0);
    const bool extendedName = name.size() >= 100 || std::ranges::any_of(name, [](char byte) {
                                  return static_cast<unsigned char>(byte) >= 128;
                              });
    const bool extendedSize = size > maxTarOctal;
    const bool extendedTime = modified < 0 || std::cmp_greater(modified, maxTarOctal);
    std::string attributes;
    if (extendedName)
        appendPax(attributes, "path=" + name);
    if (extendedSize)
        appendPax(attributes, "size=" + std::to_string(size));
    if (extendedTime)
        appendPax(attributes, "mtime=" + std::to_string(modified));
    const auto fallback = "PaxMember." + std::to_string(ordinal);
    if (!attributes.empty()
        && (!writeHeader(output, "PaxHeader." + std::to_string(ordinal), 'x', attributes.size(), 0600, 0)
            || !write(output, attributes) || !pad(output, attributes.size())))
        return false;
    return writeHeader(output, extendedName ? fallback : name, directory ? '5' : '0', extendedSize ? 0 : size,
                       metadata.permissions & 0777U, extendedTime ? 0 : static_cast<std::uint64_t>(modified));
}

std::expected<void, Error> streamMember(SftpClient &client, QIODevice &output, const TransferPlanEntry &entry,
                                        const std::stop_token &token)
{
    if (const auto opened = client.openFileForRead(entry.sourcePath, token); !opened)
        return std::unexpected(remoteError(opened.error()));
    auto close = qScopeGuard([&] {
        [[maybe_unused]] const auto ignored = client.closeFile({});
    });
    std::array<char, archiveChunkSize> buffer{};
    std::uint64_t remaining = entry.totalBytes;
    for (;;)
    {
        if (token.stop_requested())
            return std::unexpected(Error::Cancelled);
        const auto bytes = client.readFile(buffer, token);
        if (!bytes)
            return std::unexpected(remoteError(bytes.error()));
        if (*bytes == 0)
            break;
        if (*bytes > remaining)
            return std::unexpected(Error::SourceChanged);
        if (!write(output, std::span(buffer).first(*bytes)))
            return std::unexpected(Error::LocalIo);
        remaining -= *bytes;
    }
    if (const auto closed = client.closeFile(token); !closed)
        return std::unexpected(remoteError(closed.error()));
    close.dismiss();
    if (remaining != 0)
        return std::unexpected(Error::SourceChanged);
    if (!pad(output, entry.totalBytes))
        return std::unexpected(Error::LocalIo);
    return {};
}

std::expected<void, Error> pack(SftpClient &client, QIODevice &output, const TransferBatch &planned,
                                const std::stop_token &token)
{
    std::size_t ordinal{};
    for (const auto &entry : planned.entries)
    {
        if (token.stop_requested())
            return std::unexpected(Error::Cancelled);
        if (entry.kind != TransferPlanEntryKind::RegularFile && entry.kind != TransferPlanEntryKind::Directory)
            continue;
        if (entry.relativePath.find_first_of("\\:") != std::string::npos)
            return std::unexpected(Error::InvalidSelection);
        const auto metadata = client.statEntry(entry.sourcePath, token);
        if (!metadata)
            return std::unexpected(remoteError(metadata.error()));
        const bool directory = entry.kind == TransferPlanEntryKind::Directory;
        if (!*metadata || (*metadata)->type != (directory ? EntryType::Directory : EntryType::RegularFile)
            || (!directory
                && ((*metadata)->size != entry.totalBytes
                    || (*metadata)->modifiedUtcSeconds != entry.sourceModifiedUtcSeconds)))
            return std::unexpected(Error::SourceChanged);
        if (!writeMember(output, entry, **metadata, ++ordinal))
            return std::unexpected(Error::LocalIo);
        if (!directory)
            if (const auto streamed = streamMember(client, output, entry, token); !streamed)
                return streamed;
    }
    if (ordinal == 0)
        return std::unexpected(Error::InvalidSelection);
    if (!write(output, zeroes))
        return std::unexpected(Error::LocalIo);
    return {};
}

std::expected<void, Error> publish(SftpClient &client, QFile &input, const std::string &destination,
                                   const std::stop_token &token)
{
    const auto staging = joinRemotePath(parentRemotePath(destination),
                                        ".ztermy-archive-" + QUuid::createUuid().toString(QUuid::Id128).toStdString());
    if (!staging || !input.seek(0))
        return std::unexpected(Error::LocalIo);
    if (const auto opened = client.openPrivateFile(*staging, token); !opened)
        return std::unexpected(remoteError(opened.error()));
    bool handleOpen = true;
    auto discard = qScopeGuard([&] {
        if (handleOpen)
        {
            [[maybe_unused]] const auto closed = client.closeFile({});
        }
        [[maybe_unused]] const auto removed = client.removeEntry(*staging, false, {});
    });
    std::array<char, archiveChunkSize> buffer{};
    for (;;)
    {
        if (token.stop_requested())
            return std::unexpected(Error::Cancelled);
        const auto bytes = input.read(buffer.data(), static_cast<qint64>(buffer.size()));
        if (bytes < 0)
            return std::unexpected(Error::LocalIo);
        if (bytes == 0)
            break;
        if (const auto written = client.writeFile(std::span(buffer).first(static_cast<std::size_t>(bytes)), token);
            !written)
            return std::unexpected(remoteError(written.error()));
    }
    if (const auto closed = client.closeFile(token); !closed)
        return std::unexpected(remoteError(closed.error()));
    handleOpen = false;
    if (const auto renamed = client.renameEntry(*staging, destination, false, token); !renamed)
        return std::unexpected(remoteError(renamed.error()));
    discard.dismiss();
    return {};
}
} // namespace

std::expected<void, SftpArchiveError> createRemoteSftpArchive(SftpClient &client,
                                                              const std::vector<std::string> &sourcePaths,
                                                              const std::string_view destination,
                                                              const std::stop_token &token)
{
    if (token.stop_requested())
        return std::unexpected(Error::Cancelled);
    const auto target = normalizeRemotePath(destination);
    if (!target || sourcePaths.empty() || sourcePaths.size() > maximumTransferSourceRoots)
        return std::unexpected(Error::InvalidSelection);
    using Format = platform::WindowsArchiveFormat;
    const auto targetName = QString::fromUtf8(target->data(), static_cast<qsizetype>(target->size()));
    std::optional<Format> compression;
    if (targetName.endsWith(QStringLiteral(".tar.gz"), Qt::CaseInsensitive))
        compression = Format::TarGzip;
    else if (targetName.endsWith(QStringLiteral(".zip"), Qt::CaseInsensitive))
        compression = Format::Zip;
    else if (!targetName.endsWith(QStringLiteral(".tar"), Qt::CaseInsensitive))
        return std::unexpected(Error::InvalidSelection);
    const auto parent = parentRemotePath(*target);
    std::vector<std::string> selection;
    selection.reserve(sourcePaths.size());
    for (const auto &path : sourcePaths)
    {
        auto source = normalizeRemotePath(path);
        if (!source || *source == "/" || *source == *target || parentRemotePath(*source) != parent)
            return std::unexpected(Error::InvalidSelection);
        selection.push_back(std::move(*source));
    }
    const auto exists = client.statEntry(*target, token);
    if (!exists)
        return std::unexpected(remoteError(exists.error()));
    if (*exists)
        return std::unexpected(Error::DestinationExists);
    const TransferPlanRequest request{.batchId = "archive",
                                      .endpointId = "source",
                                      .displayName = "TAR",
                                      .destinationRoot = parent,
                                      .sourceRoots = std::move(selection),
                                      .direction = TransferBatchDirection::Download};
    RemoteTransferSourceTree tree(client);
    const auto planned = planTransferTree(request, tree, token);
    if (!planned)
        return std::unexpected(token.stop_requested() ? Error::Cancelled : Error::InvalidSelection);
    QTemporaryDir staging;
    if (!staging.isValid())
        return std::unexpected(Error::LocalIo);
    auto archivePath = staging.filePath(QStringLiteral("source.tar"));
    QFile output(archivePath);
    if (!output.open(QIODevice::WriteOnly | QIODevice::NewOnly))
        return std::unexpected(Error::LocalIo);
    if (const auto packed = pack(client, output, *planned, token); !packed)
        return packed;
    if (!output.flush())
        return std::unexpected(Error::LocalIo);
    output.close();
    if (compression)
    {
        auto converted = platform::convertStagedTar(staging.path(), *compression, token);
        if (!converted)
        {
            using ConversionError = platform::WindowsArchiveError;
            if (converted.error() == ConversionError::Cancelled)
                return std::unexpected(Error::Cancelled);
            return std::unexpected(converted.error() == ConversionError::Unavailable ? Error::CompressionUnavailable
                                                                                     : Error::CompressionFailed);
        }
        archivePath = std::move(*converted);
    }
    QFile completed(archivePath);
    if (!completed.open(QIODevice::ReadOnly))
        return std::unexpected(Error::LocalIo);
    return publish(client, completed, *target, token);
}
} // namespace ztermy::sftp
