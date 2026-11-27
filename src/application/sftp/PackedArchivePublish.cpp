#include "PackedArchivePublish.h"
#include "PackedBatchManifest.h"
#include "platform/windows/WindowsArchiveConversion.h"

#include <QDir>
#include <QFile>
#include <QFileInfo>
#include <QTemporaryDir>

#include <algorithm>

namespace ztermy::sftp
{
namespace
{
constexpr std::uint64_t outputLimit = 64ULL * 1024 * 1024 * 1024;

QString utf8(const std::string_view path)
{
    return QString::fromUtf8(path.data(), static_cast<qsizetype>(path.size()));
}

class LocalStage final : public ArchiveSink
{
public:
    explicit LocalStage(const QString &root) : m_dir(root) {}
    ExtractResult begin(const std::string_view path, const bool directory) override
    {
        const auto name = utf8(path);
        if (!std::ranges::all_of(QStringView(name).split(u'/'), platform::validWindowsArchiveComponent))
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
        const auto flushed = m_file.flush();
        m_file.close();
        return flushed ? ExtractResult{} : std::unexpected(ExtractError::LocalIo);
    }

private:
    QDir m_dir;
    QFile m_file;
};
} // namespace

std::expected<PackedPublication, ExtractError>
publishPackedArchive(const QString &archive, const QString &destination,
                     const std::span<const PackedDownloadPlan::Root> roots, const std::stop_token &token,
                     const TransferBatch &expectedBatch)
{
    if (token.stop_requested())
        return std::unexpected(ExtractError::Cancelled);
    const QDir target(destination);
    if (!target.exists() || roots.empty())
        return std::unexpected(ExtractError::InvalidSelection);
    for (const auto &root : roots)
    {
        const auto name = utf8(root.name);
        if (!platform::validWindowsArchiveComponent(name))
            return std::unexpected(ExtractError::UnsafePath);
        const QFileInfo existing(target.absoluteFilePath(name));
        if (existing.exists() || existing.isSymLink())
            return std::unexpected(ExtractError::DestinationExists);
    }
    const QTemporaryDir stage(target.absoluteFilePath(QStringLiteral(".ztermy-pack-XXXXXX")));
    if (!stage.isValid())
        return std::unexpected(ExtractError::LocalIo);
    {
        LocalStage output(stage.path());
        const std::filesystem::path source(archive.toStdWString());
        PackedBatchManifest guard(output, expectedBatch);
        if (const auto decoded = readArchive(source, guard, token, outputLimit); !decoded)
            return std::unexpected(decoded.error());
        if (!guard.complete())
            return std::unexpected(ExtractError::InvalidArchive);
    }

    PackedPublication result;
    const QDir staged(stage.path());
    for (const auto &root : roots)
    {
        if (token.stop_requested())
        {
            result.failure = ExtractError::Cancelled;
            break;
        }
        const auto name = utf8(root.name);
        const auto published =
            platform::publishWindowsArchiveDirectory(staged.absoluteFilePath(name), target.absoluteFilePath(name));
        if (!published)
        {
            result.failure = published.error() == platform::WindowsArchivePublishError::DestinationExists
                                 ? ExtractError::DestinationExists
                                 : ExtractError::LocalIo;
            break;
        }
        ++result.published;
    }
    return result;
}
} // namespace ztermy::sftp
