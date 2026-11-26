#include "application/sftp/SftpSession.h"
#include "platform/windows/WindowsExternalDocument.h"

#include <QDir>
#include <QRegularExpression>
#include <QTemporaryDir>

#include <utility>

namespace ztermy::sftp
{

struct SftpExternalWorkingCopy final
{
    QString fileName;
    QString localPath;
    std::unique_ptr<QTemporaryDir> directory;
};

namespace
{
QString errorName(SftpExternalEditError error)
{
    switch (error)
    {
        case SftpExternalEditError::Changed:
            return QStringLiteral("changed");
        case SftpExternalEditError::Blocked:
            return QStringLiteral("blocked");
        default:
            return QStringLiteral("failed");
    }
}
} // namespace

bool SftpSession::beginExternalEdit(const QString &path)
{
    if (!running() || m_externalEditId != 0)
        return false;
    static const QRegularExpression extension(QStringLiteral(R"(\.[A-Za-z0-9]{1,16}$)"));
    auto copy = std::make_shared<SftpExternalWorkingCopy>();
    copy->fileName = QStringLiteral("working-copy") + extension.match(path).captured(0);
    const auto id = nextFileReadRequestId();
    if (enqueue(ExternalFileCommand{
            .operation = path.toUtf8().toStdString(),
            .completion =
                [this, id, copy](SftpExternalResult result) {
                    if (m_externalEditId != id)
                        return;
                    if (!result)
                    {
                        closeExternalEdit();
                        emit externalEditFailed(errorName(result.error()));
                        return;
                    }
                    m_externalSnapshot = std::move(*result);
                    // Once shown to the user, keep it available to external applications
                    // and to the user even if the original browser is disconnected.
                    copy->directory->setAutoRemove(false);
                    emit externalEditReady(copy->localPath);
                },
            .workingCopy = copy,
        })
        != EnqueueResult::Accepted)
        return false;
    m_externalEditId = id;
    m_externalWorkingCopy = std::move(copy);
    return true;
}

bool SftpSession::launchExternalEdit(const bool chooseApplication)
{
    return m_externalSnapshot && m_externalWorkingCopy
           && platform::openExternalDocument(m_externalWorkingCopy->localPath, chooseApplication);
}

bool SftpSession::uploadExternalEdit()
{
    if (!running() || !m_externalSnapshot || !m_externalWorkingCopy || m_externalEditSaving)
        return false;
    const auto id = m_externalEditId;
    if (!saveExternalFile(*m_externalSnapshot, m_externalWorkingCopy->localPath, [this, id](SftpExternalResult result) {
            if (m_externalEditId != id)
                return;
            m_externalEditSaving = false;
            if (result)
            {
                m_externalSnapshot = std::move(*result);
                emit externalEditSaved();
            }
            else
                emit externalEditFailed(errorName(result.error()));
        }))
        return false;
    m_externalEditSaving = true;
    return true;
}

void SftpSession::closeExternalEdit()
{
    m_externalEditId = 0;
    m_externalEditSaving = false;
    m_externalSnapshot.reset();
    m_externalWorkingCopy.reset();
}

bool SftpSession::loadExternalFile(const QString &remotePath, const QString &localPath,
                                   SftpExternalCompletion completion)
{
    return completion
           && enqueue(ExternalFileCommand{.localPath = localPath,
                                          .operation = remotePath.toUtf8().toStdString(),
                                          .completion = std::move(completion)})
                  == EnqueueResult::Accepted;
}

bool SftpSession::saveExternalFile(const SftpExternalSnapshot &original, const QString &localPath,
                                   SftpExternalCompletion completion)
{
    return completion
           && enqueue(ExternalFileCommand{.localPath = localPath,
                                          .operation = original,
                                          .completion = std::move(completion)})
                  == EnqueueResult::Accepted;
}

void SftpSession::externalFileOnWorker(SftpClient &client, ExternalFileCommand command, const std::stop_token &token)
{
    auto result = [&]() -> SftpExternalResult {
        if (auto &copy = command.workingCopy)
        {
            copy->directory =
                std::make_unique<QTemporaryDir>(QDir::temp().filePath(QStringLiteral("ztermy-sftp-XXXXXX")));
            if (!copy->directory->isValid())
                return std::unexpected(SftpExternalEditError::LocalIo);
            copy->localPath = copy->directory->filePath(copy->fileName);
            command.localPath = copy->localPath;
        }
        if (const auto *path = std::get_if<std::string>(&command.operation))
        {
            auto snapshot = copySftpFileForExternalOpen(client, *path, command.localPath, token);
            if (snapshot && command.workingCopy && !platform::prepareExternalDocument(command.localPath))
                return std::unexpected(SftpExternalEditError::Blocked);
            return snapshot;
        }
        return saveSftpExternalFile(client, std::get<SftpExternalSnapshot>(command.operation), command.localPath,
                                    token);
    }();
    const auto delivery = std::make_shared<SftpExternalDelivery>(std::move(command.completion), std::move(result));
    if (!QMetaObject::invokeMethod(this, "deliverExternalFile", Qt::QueuedConnection,
                                   Q_ARG(ztermy::sftp::SftpExternalDeliveryPtr, delivery)))
        qWarning("SFTP external edit completion could not be queued to its owner thread");
}

void SftpSession::deliverExternalFile(const SftpExternalDeliveryPtr &delivery)
{
    delivery->completion(std::move(delivery->result));
}

} // namespace ztermy::sftp
