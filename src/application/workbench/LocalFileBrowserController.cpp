#include "application/workbench/LocalFileBrowserController.h"
#include "application/sftp/LocalArchiveExtract.h"
#include "application/sftp/SftpFilenameCodec.h"
#include "application/sftp/TransferredSourceTrees.h"
#include "platform/windows/WindowsArchiveConversion.h"
#include "platform/windows/WindowsFileMove.h"

#include <QDesktopServices>
#include <QDir>
#include <QFile>
#include <QFileInfo>
#include <QPointer>
#include <QTimer>
#include <QUrl>

#include <algorithm>
#include <utility>

namespace
{

bool directChild(const QString &directory, const QString &path)
{
    if (!QDir::isAbsolutePath(path) || path.contains(QChar::Null) || QDir::cleanPath(path) != path)
        return false;
    const QFileInfo entry(path);
    return entry.absolutePath() == directory && ztermy::platform::validWindowsArchiveComponent(entry.fileName());
}

[[nodiscard]] QString localPath(const QString &pathOrUrl)
{
    const QUrl url(pathOrUrl);
    return QDir::cleanPath(url.isLocalFile() ? url.toLocalFile() : pathOrUrl);
}

QString extractionReason(const ztermy::sftp::ExtractError error)
{
    using Error = ztermy::sftp::ExtractError;
    switch (error)
    {
        case Error::Cancelled:
            return QStringLiteral("cancelled");
        case Error::InvalidSelection:
            return QStringLiteral("invalid");
        case Error::InvalidArchive:
            return QStringLiteral("invalid-archive");
        case Error::UnsupportedMember:
        case Error::UnsafePath:
            return QStringLiteral("unsafe-archive");
        case Error::LimitExceeded:
            return QStringLiteral("archive-limit");
        case Error::DestinationExists:
            return QStringLiteral("exists");
        case Error::LocalIo:
        case Error::RemoteIo:
            return QStringLiteral("local-extract");
    }
    return QStringLiteral("local-extract");
}

} // namespace

namespace ztermy::workbench
{

LocalDirectoryPlaces::LocalDirectoryPlaces(const QString &settingsPath, QObject *parent)
    : QObject(parent), m_settings(settingsPath, QSettings::IniFormat)
{
}

QStringList LocalDirectoryPlaces::bookmarkedPaths() const
{
    return m_settings.value(QStringLiteral("bookmarks")).toStringList();
}

QStringList LocalDirectoryPlaces::recentPaths() const
{
    return m_settings.value(QStringLiteral("recent")).toStringList();
}

void LocalDirectoryPlaces::toggleBookmark(const QString &path)
{
    auto paths = bookmarkedPaths();
    if (paths.removeAll(path) == 0)
        paths.prepend(path);
    m_settings.setValue(QStringLiteral("bookmarks"), paths);
    emit changed();
}

void LocalDirectoryPlaces::recordVisit(const QString &path)
{
    auto paths = recentPaths();
    if (!paths.isEmpty() && paths.front() == path)
        return;
    paths.removeAll(path);
    paths.prepend(path);
    constexpr qsizetype maximumRecentPaths = 12;
    if (paths.size() > maximumRecentPaths)
        paths.resize(maximumRecentPaths);
    m_settings.setValue(QStringLiteral("recent"), paths);
    emit changed();
}

LocalFileBrowserController::LocalFileBrowserController(QObject *parent) : QObject(parent), m_path(QDir::homePath())
{
    m_worker.setMaxThreadCount(1);
    m_worker.setExpiryTimeout(15'000);
    QObject::connect(this, &LocalFileBrowserController::listingReady, this, &LocalFileBrowserController::applyListing,
                     Qt::QueuedConnection);
    QObject::connect(this, &LocalFileBrowserController::extractionReady, this,
                     &LocalFileBrowserController::finishExtraction, Qt::QueuedConnection);
    refresh();
}

LocalFileBrowserController::~LocalFileBrowserController()
{
    m_moveCancellation.request_stop();
    m_extractionCancellation.request_stop();
    m_worker.clear();
    m_worker.waitForDone();
}

QString LocalFileBrowserController::path() const
{
    return m_path;
}

LocalDirectoryPlaces *LocalFileBrowserController::places() const noexcept
{
    return m_places.data();
}

void LocalFileBrowserController::bindPlaces(LocalDirectoryPlaces *places)
{
    m_places = places;
}

void LocalFileBrowserController::toggleCurrentBookmark()
{
    if (m_places && !m_busy && m_error.isEmpty())
        m_places->toggleBookmark(m_path);
}

QVariantList LocalFileBrowserController::entries() const
{
    return m_entries;
}

bool LocalFileBrowserController::busy() const noexcept
{
    return m_busy;
}

QString LocalFileBrowserController::error() const
{
    return m_error;
}

bool LocalFileBrowserController::mutationPending() const noexcept
{
    return m_mutationPending;
}

bool LocalFileBrowserController::queueMutation(const QString &directory,
                                               std::function<QString(const std::stop_token &)> operation)
{
    if (m_mutationPending || m_busy || !m_error.isEmpty() || directory != m_path)
        return false;
    m_mutationPending = true;
    emit changed();
    const QPointer<LocalFileBrowserController> self(this);
    m_worker.start([self, directory, token = m_moveCancellation.get_token(), operation = std::move(operation)] {
        QString reason;
        try
        {
            if (!token.stop_requested())
                reason = operation(token);
        }
        catch (...)
        {
            reason = QStringLiteral("failed");
        }
        if (self)
            QTimer::singleShot(0, self.data(), [self, directory, reason = std::move(reason)] {
                self->m_mutationPending = false;
                if (directory == self->m_path && !self->m_busy)
                    self->refresh();
                else
                    emit self->changed();
                emit self->mutationFinished(directory, reason);
            });
    });
    return true;
}

bool LocalFileBrowserController::createEntry(const QString &directory, const QString &name, bool folder)
{
    return queueMutation(directory, [directory, name, folder](const std::stop_token &) {
        if (!platform::validWindowsArchiveComponent(name))
            return QStringLiteral("invalid-name");
        const auto path = QDir(directory).filePath(name);
        QFile file(path);
        const bool created =
            folder ? QDir(directory).mkdir(name) : file.open(QIODevice::WriteOnly | QIODevice::NewOnly);
        return created ? QString{} : QFileInfo::exists(path) ? QStringLiteral("exists") : QStringLiteral("failed");
    });
}

bool LocalFileBrowserController::renameEntry(const QString &directory, const QString &path, const QString &name)
{
    return directChild(directory, path) && queueMutation(directory, [directory, path, name](const std::stop_token &) {
               if (!platform::validWindowsArchiveComponent(name))
                   return QStringLiteral("invalid-name");
               const auto destination = QDir(directory).filePath(name);
               if (path == destination)
                   return QString{};
               if (platform::renameWindowsFileNoReplace(path, destination) == platform::FileRenameResult::Moved)
                   return QString{};
               return QFileInfo::exists(destination) ? QStringLiteral("exists") : QStringLiteral("failed");
           });
}

bool LocalFileBrowserController::trashEntries(const QString &directory, const QStringList &paths)
{
    return !paths.empty() && paths.size() <= static_cast<qsizetype>(sftp::maximumTransferSourceRoots)
           && std::ranges::all_of(paths,
                                  [&](const auto &path) {
                                      return directChild(directory, path);
                                  })
           && queueMutation(directory, [paths](const std::stop_token &token) {
                  bool success = true;
                  for (const auto &path : paths)
                  {
                      if (token.stop_requested())
                          break;
                      if (!QFile::moveToTrash(path))
                          success = false;
                  }
                  return success ? QString{} : QStringLiteral("trash-failed");
              });
}

void LocalFileBrowserController::navigate(const QString &pathOrUrl)
{
    requestListing(QDir::cleanPath(QDir(m_path).absoluteFilePath(localPath(pathOrUrl))));
}

void LocalFileBrowserController::navigateUp()
{
    navigate(QStringLiteral(".."));
}

bool LocalFileBrowserController::canGoBack() const noexcept
{
    return m_historyIndex > 0;
}

bool LocalFileBrowserController::canGoForward() const noexcept
{
    return m_historyIndex + 1 < m_history.size();
}

void LocalFileBrowserController::goBack()
{
    if (canGoBack())
        requestListing(m_history.at(m_historyIndex - 1), m_historyIndex - 1);
}

void LocalFileBrowserController::goForward()
{
    if (canGoForward())
        requestListing(m_history.at(m_historyIndex + 1), m_historyIndex + 1);
}

void LocalFileBrowserController::goHome()
{
    navigate(QDir::homePath());
}

void LocalFileBrowserController::refresh()
{
    requestListing(m_path);
}

void LocalFileBrowserController::requestListing(QString requested, const qsizetype historyIndex)
{
    const quint64 generation = ++m_generation;
    m_requestedHistoryIndex = historyIndex;
    m_busy = true;
    m_error.clear();
    emit changed();
    const QPointer<LocalFileBrowserController> self(this);
    m_worker.start([self, generation, requested = std::move(requested)]() noexcept {
        QVariantList entries;
        QString error;
        try
        {
            const QDir directory(requested);
            if (!directory.exists())
                error = QStringLiteral("unavailable");
            else
            {
                const QFileInfoList listing =
                    directory.entryInfoList(QDir::AllEntries | QDir::NoDotAndDotDot | QDir::Hidden | QDir::System,
                                            QDir::DirsFirst | QDir::Name | QDir::IgnoreCase);
                entries.reserve(listing.size());
                for (const QFileInfo &entry : listing)
                {
                    entries.push_back(
                        QVariantMap{{QStringLiteral("name"), entry.fileName()},
                                    {QStringLiteral("path"), entry.absoluteFilePath()},
                                    {QStringLiteral("directory"), entry.isDir()},
                                    {QStringLiteral("hidden"), entry.isHidden() || entry.fileName().startsWith(u'.')},
                                    {QStringLiteral("size"), entry.size()},
                                    {QStringLiteral("modifiedUtcMs"), entry.lastModified().toMSecsSinceEpoch()}});
                }
            }
        }
        catch (...)
        {
            error = QStringLiteral("resource");
        }
        if (self)
            emit self->listingReady(generation, requested, std::move(entries), std::move(error));
    });
}

void LocalFileBrowserController::renameMoveEntries(QStringList paths, QString source, QString target,
                                                   std::function<void(const sftp::LocalRenameResult &)> completed)
{
    const QPointer<LocalFileBrowserController> self(this);
    m_worker.start([self, token = m_moveCancellation.get_token(), paths = std::move(paths), source = std::move(source),
                    target = std::move(target), completed = std::move(completed)] {
        auto result = sftp::renameLocalMoveCandidates(paths, source, target, token);
        if (self)
            QTimer::singleShot(0, self.data(), [completed, result = std::move(result)] {
                completed(result);
            });
    });
}

void LocalFileBrowserController::finishTransferredMove(std::shared_ptr<const sftp::SftpTransferredMoveRequest> request,
                                                       const quint64 id)
{
    const QPointer<LocalFileBrowserController> self(this);
    m_worker.start([self, token = m_moveCancellation.get_token(), request = std::move(request), id] {
        sftp::SftpMoveCleanupResult result;
        if (!token.stop_requested() && request->receipt.batch.direction == sftp::TransferBatchDirection::LocalCopy)
        {
            result = sftp::finishTransferredLocalMove(request->receipt, nullptr, token);
        }
        else if (!token.stop_requested() && request->target
                 && !sftp::deliveredTransferSourceRoots(request->receipt.batch).empty())
        {
            auto endpoint = request->target();
            if (endpoint)
            {
                const ssh::SshConnectionCallbacks callbacks{
                    .confirmUnknownHostKey =
                        [](const QString &, const QString &, const QString &) {
                            return ssh::UnknownHostKeyDecision::Reject;
                        },
                };
                auto client = sftp::createSftpClient(*endpoint, callbacks, token);
                endpoint->secret.clear();
                if (client)
                {
                    *client = sftp::withFilenameEncoding(std::move(*client), request->targetEncoding);
                    result = sftp::finishTransferredLocalMove(request->receipt, client->get(), token);
                }
            }
        }
        if (self)
        {
            QStringList moved = request->completedDirectly;
            QStringList recovery;
            for (const auto &path : result.removedRoots)
                moved.push_back(QString::fromStdString(path));
            for (const auto &path : result.recoveryPaths)
                recovery.push_back(QString::fromStdString(path));
            emit self->transferredMoveFinished(id, moved, recovery);
        }
    });
}

bool LocalFileBrowserController::openPath(const QString &pathOrUrl)
{
    const QString path = localPath(pathOrUrl);
    return !path.isEmpty() && QDesktopServices::openUrl(QUrl::fromLocalFile(path));
}

quint64 LocalFileBrowserController::beginExtraction(const QString &pathOrUrl, const QString &folderName)
{
    if (m_extractionId != 0 || folderName.isEmpty())
        return 0;
    const QString path = localPath(pathOrUrl);
    if (QFileInfo(path).absolutePath() != m_path
        || (!path.endsWith(QStringLiteral(".tar"), Qt::CaseInsensitive)
            && !path.endsWith(QStringLiteral(".tar.gz"), Qt::CaseInsensitive)
            && !path.endsWith(QStringLiteral(".tgz"), Qt::CaseInsensitive)
            && !path.endsWith(QStringLiteral(".zip"), Qt::CaseInsensitive)))
        return 0;
    m_extractionId = ++m_nextExtractionId;
    m_extractionCancellation = std::stop_source{};
    const auto token = m_extractionCancellation.get_token();
    const QPointer<LocalFileBrowserController> self(this);
    m_worker.start([self, token, path, folderName, id = m_extractionId] {
        const auto extracted = sftp::extractLocalArchive(path, folderName, token);
        if (self)
            emit self->extractionReady(id, extracted ? QString{} : extractionReason(extracted.error()));
    });
    return m_extractionId;
}

void LocalFileBrowserController::cancelArchive(const quint64 requestId)
{
    if (requestId != 0 && requestId == m_extractionId)
        m_extractionCancellation.request_stop();
}

void LocalFileBrowserController::finishExtraction(const quint64 requestId, const QString &reason)
{
    if (requestId != m_extractionId)
        return;
    m_extractionId = 0;
    emit archiveFinished(requestId, reason);
}

void LocalFileBrowserController::applyListing(const quint64 generation, QString path, QVariantList entries,
                                              const QString &error)
{
    if (generation != m_generation)
        return;
    if (error.isEmpty())
    {
        const bool visited = m_path != path;
        if (m_requestedHistoryIndex >= 0)
            m_historyIndex = m_requestedHistoryIndex;
        else if (m_historyIndex < 0 || m_history.at(m_historyIndex) != path)
        {
            constexpr qsizetype maximumHistory = 64;
            while (m_history.size() > m_historyIndex + 1)
                m_history.removeLast();
            if (m_history.size() == maximumHistory)
                m_history.removeFirst();
            m_history.append(path);
            m_historyIndex = m_history.size() - 1;
        }
        m_path = std::move(path);
        m_entries = std::move(entries);
        m_error.clear();
        if (visited && m_places)
            m_places->recordVisit(m_path);
    }
    else
        m_error = error == QStringLiteral("unavailable") ? tr("The local directory is unavailable.")
                                                         : tr("The local directory could not be read.");
    m_busy = false;
    emit changed();
}

} // namespace ztermy::workbench
