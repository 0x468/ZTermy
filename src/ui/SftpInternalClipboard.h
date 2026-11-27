#pragma once

#include "domain/sftp/SftpFileSelectionClipboard.h"

#include <QObject>
#include <QPointer>
#include <QStringList>
#include <QtQmlIntegration/qqmlintegration.h>

namespace ztermy::sftp
{
class SftpSession;
}

namespace ztermy::ui
{
class SftpInternalClipboard : public QObject
{
    Q_OBJECT
    QML_ELEMENT
    QML_SINGLETON

public:
    explicit SftpInternalClipboard(QObject *parent = nullptr);
    Q_INVOKABLE bool captureCut(QObject *session, const QString &directory, const QStringList &paths);
    Q_INVOKABLE QString pasteCut(QObject *session, const QString &target);

signals:
    void cutFinished(QObject *session, const QString &source, const QString &target, bool complete);

private:
    struct Move
    {
        std::uint64_t ticket;
        QString source;
        QString target;
        QMetaObject::Connection result;
        QMetaObject::Connection stopped;
        QMetaObject::Connection destroyed;
    };
    void finishMove(QObject *session, const QStringList &moved, bool complete);

    sftp::FileSelectionClipboard m_clipboard;
    QPointer<sftp::SftpSession> m_source;
    QMetaObject::Connection m_sourceStopped;
    std::uint32_t m_systemSequence = 0;
    std::optional<Move> m_move;
};
} // namespace ztermy::ui
