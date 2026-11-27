#pragma once

#include <QObject>
#include <QStringList>
#include <QThreadPool>
#include <QVariantList>
#include <functional>
#include <memory>
#include <stop_token>

namespace ztermy::sftp
{
struct SftpTransferredMoveRequest;
struct LocalRenameResult;
} // namespace ztermy::sftp

namespace ztermy::workbench
{

class LocalFileBrowserController final : public QObject
{
    Q_OBJECT
    Q_PROPERTY(QString path READ path NOTIFY changed)
    Q_PROPERTY(QVariantList entries READ entries NOTIFY changed)
    Q_PROPERTY(bool busy READ busy NOTIFY changed)
    Q_PROPERTY(QString error READ error NOTIFY changed)

public:
    explicit LocalFileBrowserController(QObject *parent = nullptr);
    ~LocalFileBrowserController() override;

    [[nodiscard]] QString path() const;
    [[nodiscard]] QVariantList entries() const;
    [[nodiscard]] bool busy() const noexcept;
    [[nodiscard]] QString error() const;
    void finishTransferredMove(std::shared_ptr<const sftp::SftpTransferredMoveRequest> request, quint64 id);
    void renameMoveEntries(QStringList paths, QString source, QString target,
                           std::function<void(const sftp::LocalRenameResult &)> completed);

    Q_INVOKABLE void navigate(const QString &pathOrUrl);
    Q_INVOKABLE void navigateUp();
    Q_INVOKABLE void refresh();
    Q_INVOKABLE bool openPath(const QString &pathOrUrl);
    Q_INVOKABLE quint64 beginExtraction(const QString &pathOrUrl, const QString &folderName);
    Q_INVOKABLE void cancelArchive(quint64 requestId);

signals:
    void changed();
    void archiveFinished(quint64 requestId, const QString &reason);
    void transferredMoveFinished(quint64 requestId, const QStringList &movedSources, const QStringList &recoveryPaths);

private:
    Q_SIGNAL void listingReady(quint64 generation, QString path, QVariantList entries, QString error);
    Q_SIGNAL void extractionReady(quint64 requestId, const QString &reason);
    void applyListing(quint64 generation, QString path, QVariantList entries, const QString &error);
    void finishExtraction(quint64 requestId, const QString &reason);

    QString m_path;
    QVariantList m_entries;
    QString m_error;
    QThreadPool m_worker;
    quint64 m_generation = 0;
    quint64 m_nextExtractionId = 0;
    quint64 m_extractionId = 0;
    std::stop_source m_extractionCancellation{std::nostopstate};
    std::stop_source m_moveCancellation;
    bool m_busy = false;
};

} // namespace ztermy::workbench
