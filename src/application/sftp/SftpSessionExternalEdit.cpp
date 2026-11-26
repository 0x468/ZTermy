#include "application/sftp/SftpSession.h"

#include <utility>

namespace ztermy::sftp
{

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
    const auto *path = std::get_if<std::string>(&command.operation);
    auto result = path ? copySftpFileForExternalOpen(client, *path, command.localPath, token)
                       : saveSftpExternalFile(client, std::get<SftpExternalSnapshot>(command.operation),
                                              command.localPath, token);
    if (!QMetaObject::invokeMethod(
            this,
            [completion = std::move(command.completion), result = std::move(result)]() mutable {
                completion(std::move(result));
            },
            Qt::QueuedConnection))
        qWarning("SFTP external edit completion could not be queued to its owner thread");
}

} // namespace ztermy::sftp
