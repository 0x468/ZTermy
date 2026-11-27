#include "SftpFileClipboard.h"

#include "domain/sftp/TransferBatch.h"

#include <QFileInfo>
#include <QPromise>
#include <QThreadPool>
#include <QUrl>

namespace ztermy::ui
{
namespace
{
QString errorText(const platform::FileClipboardError error)
{
    switch (error)
    {
        case platform::FileClipboardError::Unavailable:
            return QStringLiteral("unavailable");
        case platform::FileClipboardError::TooManyFiles:
            return QStringLiteral("limit");
        case platform::FileClipboardError::InvalidFileList:
            return QStringLiteral("invalid");
    }
    return {};
}
} // namespace

SftpFileClipboard::SftpFileClipboard(QObject *parent) : QObject(parent)
{
    connect(&m_read, &QFutureWatcher<platform::FileClipboardResult>::finished, this, [this] {
        const auto result = m_read.result();
        m_pending = false;
        if (!result)
        {
            emit filesReady({}, errorText(result.error()));
            return;
        }
        QVariantList files;
        files.reserve(result->size());
        for (const QString &path : *result)
        {
            const auto name = QFileInfo(path).fileName();
            files.push_back(
                QVariantMap{{QStringLiteral("label"), name.isEmpty() ? path : name},
                            {QStringLiteral("url"), QUrl::fromLocalFile(path).toString(QUrl::FullyEncoded)}});
        }
        emit filesReady(files, {});
    });
}

bool SftpFileClipboard::requestRead()
{
    if (m_pending)
    {
        return false;
    }
    m_pending = true;
    QPromise<platform::FileClipboardResult> promise;
    promise.start();
    m_read.setFuture(promise.future());
    QThreadPool::globalInstance()->start([promise = std::move(promise)]() mutable {
        promise.addResult(platform::readWindowsClipboardFiles(static_cast<unsigned>(sftp::maximumTransferSourceRoots)));
        promise.finish();
    });
    return true;
}
} // namespace ztermy::ui
