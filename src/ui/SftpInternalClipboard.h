#pragma once

#include "domain/sftp/SftpFileSelectionClipboard.h"

#include <QObject>
#include <QPointer>
#include <QStringList>
#include <QVariantMap>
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
    Q_INVOKABLE bool captureCopy(QObject *owner, QObject *session, const QString &directory, const QStringList &paths);
    [[nodiscard]] Q_INVOKABLE QVariantMap copySelection() const;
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
    bool capture(QObject *owner, QObject *session, const QString &directory, const QStringList &paths,
                 sftp::FileClipboardOperation operation);
    [[nodiscard]] bool sourceAvailable() const;
    void finishMove(QObject *session, const QStringList &moved, bool complete);

    sftp::FileSelectionClipboard m_clipboard;
    QPointer<sftp::SftpSession> m_source;
    QPointer<QObject> m_sourceOwner;
    bool m_sourceIsLocal = false;
    QMetaObject::Connection m_sourceStopped;
    std::uint32_t m_systemSequence = 0;
    std::optional<Move> m_move;
};
} // namespace ztermy::ui
