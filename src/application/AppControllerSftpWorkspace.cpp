#include "application/AppController.h"
#include "application/sftp/SftpBrowsePane.h"
#include "application/workbench/LocalFileBrowserController.h"

#include <QDir>
#include <QFileInfo>
#include <QUuid>

#include <utility>
#include <vector>

namespace ztermy
{
namespace
{
std::string utf8String(const QString &value)
{
    return value.toUtf8().toStdString();
}

sftp::SftpBrowsePane *readyPane(QObject *object, const QObject *owner)
{
    auto *pane = qobject_cast<sftp::SftpBrowsePane *>(object);
    return pane && pane->parent() == owner && pane->state() == sftp::SftpBrowsePane::State::Ready ? pane : nullptr;
}

const workbench::LocalFileBrowserController *readyLocalPane(QObject *object)
{
    const auto *pane = qobject_cast<workbench::LocalFileBrowserController *>(object);
    return pane && !pane->busy() && pane->error().isEmpty() && QDir::isAbsolutePath(pane->path()) ? pane : nullptr;
}

bool directLocalChild(const QString &directory, const QString &path)
{
    return QDir::isAbsolutePath(path) && !path.contains(QChar::Null)
           && QFileInfo(QDir::cleanPath(path)).absolutePath() == directory;
}
} // namespace

QVariantList AppController::sftpTerminalSources() const
{
    QVariantList sources;
    for (const auto &tab : m_tabs)
    {
        if (tab->kind != TerminalTabKind::Ssh || !tab->running)
            continue;
        sources.push_back(
            QVariantMap{{QStringLiteral("sessionId"), tab->id},
                        {QStringLiteral("title"), tab->displayTitle(m_settings.allowTerminalTitleChanges)},
                        {QStringLiteral("identity"), tab->identity}});
    }
    return sources;
}

QObject *AppController::createSftpLocalPane(QObject *owner)
{
    return owner ? new workbench::LocalFileBrowserController(owner) : nullptr;
}

bool AppController::enqueueSftpWorkspaceTransfer(QObject *connection, QObject *localBrowser,
                                                 const QStringList &localSources)
{
    auto *pane = readyPane(connection, this);
    const auto *local = readyLocalPane(localBrowser);
    if (!pane || !local || !m_transferBatchCoordinator)
        return false;
    const QString localDirectory = local->path();

    const auto &endpoint = pane->transferEndpoint();
    if (endpoint.profileId.isEmpty() || !endpoint.requestProvider)
        return false;
    const bool uploading = !localSources.isEmpty();
    const QStringList selection = uploading ? localSources : pane->directoryModel()->selectedPaths();
    if (selection.isEmpty() || selection.size() > static_cast<qsizetype>(sftp::maximumTransferSourceRoots))
        return false;

    const auto remoteDirectory = sftp::normalizeRemotePath(utf8String(pane->path()));
    if (!remoteDirectory)
        return false;

    std::vector<std::string> roots;
    roots.reserve(static_cast<std::size_t>(selection.size()));
    for (const QString &path : selection)
    {
        if (uploading)
        {
            if (!directLocalChild(localDirectory, path))
                return false;
            roots.push_back(utf8String(path));
        }
        else
        {
            auto normalized = sftp::normalizeRemotePath(utf8String(path));
            if (!normalized || *normalized == "/")
                return false;
            roots.push_back(std::move(*normalized));
        }
    }

    const auto count = static_cast<qulonglong>(roots.size());
    const QString label = uploading ? tr("Upload %1 items").arg(count) : tr("Download %1 items").arg(count);
    sftp::TransferPlanRequest request{
        .batchId = utf8String(QUuid::createUuid().toString(QUuid::WithoutBraces)),
        .endpointId = utf8String(endpoint.profileId),
        .displayName = utf8String(label),
        .destinationRoot = uploading ? *remoteDirectory : utf8String(localDirectory),
        .sourceRoots = std::move(roots),
        .direction = uploading ? sftp::TransferBatchDirection::Upload : sftp::TransferBatchDirection::Download,
    };
    return m_transferBatchCoordinator
        ->enqueue(std::move(request), endpoint.requestProvider, utf8String(endpoint.filenameEncoding))
        .has_value();
}

bool AppController::enqueueSftpWorkspaceLocalCopy(QObject *source, QObject *target, const QStringList &paths)
{
    const auto *from = readyLocalPane(source);
    const auto *to = readyLocalPane(target);
    if (!from || !to || !m_transferBatchCoordinator || paths.isEmpty()
        || paths.size() > static_cast<qsizetype>(sftp::maximumTransferSourceRoots))
        return false;
    const QString sourceDirectory = from->path();
    const QString targetDirectory = to->path();
    if (sourceDirectory == targetDirectory)
        return false;
    std::vector<std::string> roots;
    roots.reserve(static_cast<std::size_t>(paths.size()));
    for (const QString &path : paths)
    {
        if (!directLocalChild(sourceDirectory, path))
            return false;
        roots.push_back(utf8String(path));
    }
    sftp::TransferPlanRequest request{
        .batchId = utf8String(QUuid::createUuid().toString(QUuid::WithoutBraces)),
        .displayName = utf8String(tr("Copy %1 items").arg(paths.size())),
        .destinationRoot = utf8String(targetDirectory),
        .sourceRoots = std::move(roots),
        .direction = sftp::TransferBatchDirection::LocalCopy,
    };
    return m_transferBatchCoordinator->enqueue(std::move(request), {}, "utf-8").has_value();
}

bool AppController::enqueueSftpWorkspaceRemoteCopy(QObject *source, QObject *target, const QString &path)
{
    const auto *from = readyPane(source, this);
    const auto *to = readyPane(target, this);
    if (!from || !to || from == to || !m_transferManager)
        return false;
    const auto sourcePath = sftp::normalizeRemotePath(utf8String(path));
    if (!sourcePath || *sourcePath == "/" || sftp::parentRemotePath(*sourcePath) != utf8String(from->path()))
        return false;
    const auto name = sourcePath->substr(sourcePath->find_last_of('/') + 1);
    const auto destination = sftp::joinRemotePath(utf8String(to->path()), name);
    const auto &origin = from->transferEndpoint();
    const auto &recipient = to->transferEndpoint();
    if (!destination || (origin.profileId == recipient.profileId && *sourcePath == *destination))
        return false;
    return m_transferManager
        ->enqueueRemoteCopy({.id = utf8String(QUuid::createUuid().toString(QUuid::WithoutBraces)),
                             .endpointId = utf8String(origin.profileId),
                             .displayName = name,
                             .sourcePath = *sourcePath,
                             .destinationPath = *destination,
                             .filenameEncoding = utf8String(origin.filenameEncoding),
                             .destinationEndpointId = utf8String(recipient.profileId),
                             .destinationFilenameEncoding = utf8String(recipient.filenameEncoding),
                             .direction = sftp::TransferDirection::RemoteCopy},
                            origin.requestProvider, recipient.requestProvider)
        .has_value();
}

bool AppController::enqueueSftpWorkspaceRemoteBatch(QObject *source, QObject *target, const QStringList &paths)
{
    const auto *from = readyPane(source, this);
    const auto *to = readyPane(target, this);
    if (!from || !to || from == to || !m_transferBatchCoordinator || paths.isEmpty()
        || paths.size() > static_cast<qsizetype>(sftp::maximumTransferSourceRoots))
        return false;
    const auto &origin = from->transferEndpoint();
    const auto &recipient = to->transferEndpoint();
    const auto targetDirectory = sftp::normalizeRemotePath(utf8String(to->path()));
    if (!targetDirectory)
        return false;

    std::vector<std::string> roots;
    roots.reserve(static_cast<std::size_t>(paths.size()));
    const auto currentSource = utf8String(from->path());
    for (const auto &path : paths)
    {
        auto root = sftp::normalizeRemotePath(utf8String(path));
        if (!root || *root == "/" || sftp::parentRemotePath(*root) != currentSource)
            return false;
        if (origin.profileId == recipient.profileId
            && (*targetDirectory == currentSource || *targetDirectory == *root
                || targetDirectory->starts_with(*root + '/')))
            return false;
        roots.push_back(std::move(*root));
    }
    sftp::TransferPlanRequest request{
        .batchId = utf8String(QUuid::createUuid().toString(QUuid::WithoutBraces)),
        .endpointId = utf8String(origin.profileId),
        .destinationEndpointId = utf8String(recipient.profileId),
        .displayName = utf8String(tr("Copy %1 items").arg(static_cast<qulonglong>(roots.size()))),
        .destinationRoot = *targetDirectory,
        .sourceRoots = std::move(roots),
        .direction = sftp::TransferBatchDirection::RemoteCopy,
    };
    return m_transferBatchCoordinator
        ->enqueue(std::move(request), origin.requestProvider, utf8String(origin.filenameEncoding),
                  recipient.requestProvider, utf8String(recipient.filenameEncoding))
        .has_value();
}

} // namespace ztermy
