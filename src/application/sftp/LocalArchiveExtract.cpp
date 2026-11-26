#include "LocalArchiveExtract.h"
#include "platform/windows/WindowsArchiveConversion.h"

#include <QDir>
#include <QFile>
#include <QFileInfo>
#include <QStringView>
#include <QTemporaryDir>

#include <algorithm>

namespace ztermy::sftp
{
namespace
{
constexpr std::uint64_t inputLimit = 16ULL * 1024 * 1024 * 1024;
constexpr std::uint64_t outputLimit = 64ULL * 1024 * 1024 * 1024;

class LocalTree final : public ArchiveSink
{
public:
    explicit LocalTree(const QString &root) : m_dir(root) {}

    ExtractResult begin(const std::string_view path, const bool directory) override
    {
        const auto name = QString::fromUtf8(path.data(), static_cast<qsizetype>(path.size()));
        const auto parts = QStringView(name).split(u'/');
        if (!std::ranges::all_of(parts, platform::validWindowsArchiveComponent))
            return std::unexpected(ExtractError::UnsafePath);
        if (directory)
            return m_dir.mkdir(name) ? ExtractResult{} : std::unexpected(ExtractError::LocalIo);
        m_file.setFileName(m_dir.absoluteFilePath(name));
        return m_file.open(QIODevice::WriteOnly | QIODevice::NewOnly) ? ExtractResult{}
                                                                      : std::unexpected(ExtractError::LocalIo);
    }
    ExtractResult write(const std::span<const char> bytes) override
    {
        const auto size = static_cast<qint64>(bytes.size());
        return m_file.write(bytes.data(), size) == size ? ExtractResult{} : std::unexpected(ExtractError::LocalIo);
    }
    ExtractResult finishFile() override
    {
        const bool flushed = m_file.flush();
        m_file.close();
        return flushed ? ExtractResult{} : std::unexpected(ExtractError::LocalIo);
    }

private:
    QDir m_dir;
    QFile m_file;
};
} // namespace

ExtractResult extractLocalArchive(const QString &source, const QString &folderName, const std::stop_token &token)
{
    if (token.stop_requested())
        return std::unexpected(ExtractError::Cancelled);
    const QFileInfo archive(source);
    if (!archive.isFile() || archive.isSymLink() || !platform::validWindowsArchiveComponent(folderName))
        return std::unexpected(ExtractError::InvalidSelection);
    if (archive.size() > static_cast<qint64>(inputLimit))
        return std::unexpected(ExtractError::LimitExceeded);
    const auto parent = archive.absoluteDir();
    const auto destination = parent.absoluteFilePath(folderName);
    if (const QFileInfo target(destination); target.exists() || target.isSymLink())
        return std::unexpected(ExtractError::DestinationExists);
    QTemporaryDir stage(parent.absoluteFilePath(QStringLiteral(".ztermy-extract-XXXXXX")));
    if (!stage.isValid())
        return std::unexpected(ExtractError::LocalIo);
    {
        LocalTree sink(stage.path());
        const auto unpacked =
            readArchive(std::filesystem::path(archive.absoluteFilePath().toStdWString()), sink, token, outputLimit);
        if (!unpacked)
            return unpacked;
    }
    if (token.stop_requested())
        return std::unexpected(ExtractError::Cancelled);
    if (const auto published = platform::publishWindowsArchiveDirectory(stage.path(), destination); !published)
        return std::unexpected(published.error() == platform::WindowsArchivePublishError::DestinationExists
                                   ? ExtractError::DestinationExists
                                   : ExtractError::LocalIo);
    stage.setAutoRemove(false);
    return {};
}
} // namespace ztermy::sftp
