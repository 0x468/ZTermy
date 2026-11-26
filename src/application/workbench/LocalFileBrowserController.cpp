#include "application/workbench/LocalFileBrowserController.h"
#include "application/sftp/LocalArchiveExtract.h"

#include <QDesktopServices>
#include <QDir>
#include <QFileInfo>
#include <QPointer>
#include <QUrl>

#include <algorithm>
#include <utility>

namespace
{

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
    m_extractionCancellation.request_stop();
    m_worker.clear();
    m_worker.waitForDone();
}

QString LocalFileBrowserController::path() const
{
    return m_path;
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

void LocalFileBrowserController::navigate(const QString &pathOrUrl)
{
    const QString requested = localPath(pathOrUrl);
    const QFileInfo info(requested);
    if (!info.exists() || !info.isDir())
    {
        m_error = tr("The local directory is unavailable.");
        emit changed();
        return;
    }
    m_path = info.absoluteFilePath();
    refresh();
}

void LocalFileBrowserController::navigateUp()
{
    navigate(QFileInfo(m_path).dir().absolutePath() + QStringLiteral("/.."));
}

void LocalFileBrowserController::refresh()
{
    const quint64 generation = ++m_generation;
    const QString requested = m_path;
    m_busy = true;
    m_error.clear();
    emit changed();
    const QPointer<LocalFileBrowserController> self(this);
    m_worker.start([self, generation, requested]() noexcept {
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
    m_path = std::move(path);
    m_entries = std::move(entries);
    m_error = error.isEmpty() ? QString{} : tr("The local directory could not be read.");
    m_busy = false;
    emit changed();
}

} // namespace ztermy::workbench
