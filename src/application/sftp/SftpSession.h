#pragma once

#include "domain/sftp/RemoteMovePlan.h"

#include "application/sftp/SftpExternalEdit.h"
#include "application/sftp/SftpTextEdit.h"

#include <QByteArray>
#include <QObject>
#include <QString>
#include <QStringList>

#include <atomic>
#include <condition_variable>
#include <cstdint>
#include <deque>
#include <memory>
#include <mutex>
#include <optional>
#include <stop_token>
#include <system_error>
#include <thread>
#include <unordered_map>
#include <variant>

namespace ztermy::sftp
{

struct SftpExternalWorkingCopy;
struct SftpTransferredMoveRequest;

enum class SftpOperationKind : std::uint8_t
{
    ListDirectory,
    CreateDirectory,
    CreateFile,
    RenameEntry,
    RemoveFile,
    RemoveDirectory,
    SetEntryMode,
    MoveEntries,
};

using DirectoryListing = std::vector<DirectoryEntry>;
using DirectoryListingPtr = std::shared_ptr<const DirectoryListing>;
using FileReadBytesPtr = std::shared_ptr<const QByteArray>;
using SftpTextSnapshotPtr = std::shared_ptr<const SftpTextSnapshot>;
using SftpExternalResult = std::expected<SftpExternalSnapshot, SftpExternalEditError>;
using SftpExternalCompletion = std::function<void(SftpExternalResult)>;
struct SftpExternalDelivery final
{
    SftpExternalCompletion completion;
    SftpExternalResult result;
};
using SftpExternalDeliveryPtr = std::shared_ptr<SftpExternalDelivery>;

class SftpSession final : public QObject
{
    Q_OBJECT

public:
    explicit SftpSession(SftpClientFactory clientFactory = {}, QObject *parent = nullptr);
    ~SftpSession() override;

    SftpSession(const SftpSession &) = delete;
    SftpSession &operator=(const SftpSession &) = delete;

    [[nodiscard]] std::error_code start(ssh::SshConnectionRequest request);
    void setFilenameEncoding(QString encoding);
    void requestStop() noexcept;
    void stop() noexcept;
    [[nodiscard]] bool running() const noexcept;
    [[nodiscard]] bool workerFinished() const noexcept;
    [[nodiscard]] static quint64 nextFileReadRequestId() noexcept;
    [[nodiscard]] bool loadExternalFile(const QString &remotePath, const QString &localPath,
                                        SftpExternalCompletion completion);
    [[nodiscard]] bool saveExternalFile(const SftpExternalSnapshot &original, const QString &localPath,
                                        SftpExternalCompletion completion);
    Q_INVOKABLE bool requestPreview(const QString &path);
    Q_INVOKABLE void cancelPreview();
    Q_INVOKABLE bool beginTextEdit(const QString &path);
    Q_INVOKABLE bool saveTextEdit(const QString &text);
    Q_INVOKABLE void closeTextEdit();
    Q_INVOKABLE bool beginExternalEdit(const QString &path);
    Q_INVOKABLE bool launchExternalEdit(bool chooseApplication);
    Q_INVOKABLE bool uploadExternalEdit();
    Q_INVOKABLE void closeExternalEdit();
    Q_INVOKABLE bool setEntryMode(const QString &remotePath, int mode);
    Q_INVOKABLE bool moveEntriesToParent(const QStringList &paths, const QString &anchorPath);
    Q_INVOKABLE quint64 beginMoveEntries(const QStringList &paths, const QString &sourceDirectory,
                                         const QString &destinationDirectory);
    [[nodiscard]] quint64 finishTransferredMove(std::shared_ptr<const SftpTransferredMoveRequest> request,
                                                quint64 requestId = 0);
    [[nodiscard]] quint64 connectionEpoch() const noexcept;
    Q_INVOKABLE quint64 beginArchive(const QStringList &paths, const QString &name);
    Q_INVOKABLE quint64 beginExtraction(const QString &path, const QString &name);
    Q_INVOKABLE void cancelArchive(quint64 requestId);

public slots:
    void confirmHostKey(bool remember);
    void rejectHostKey();
    void requestDirectory(quint64 requestId, quint64 generation, const QString &remotePath);
    void requestTreeDirectory(quint64 requestId, quint64 generation, const QString &remotePath);
    void requestCreateDirectory(quint64 requestId, const QString &remotePath);
    void requestCreateFile(quint64 requestId, const QString &remotePath);
    void requestRenameEntry(quint64 requestId, const QString &sourcePath, const QString &destinationPath);
    void requestRemoveEntry(quint64 requestId, const QString &remotePath, bool directory);
    Q_INVOKABLE bool beginRemoveSelection(const QString &directory, const QStringList &paths);
    void requestReadFile(quint64 requestId, quint64 generation, const QString &remotePath, quint32 maximumBytes);
    void cancelReadFile(quint64 requestId);

signals:
    void archiveFinished(quint64 requestId, const QString &reason);
    void moveEntriesFinished(quint64 requestId, const QStringList &movedSources, bool complete);
    void transferredMoveFinished(quint64 requestId, const QStringList &movedSources, const QStringList &recoveryPaths);
    void previewReady(const QString &text, bool truncated);
    void previewFailed();
    void textEditReady(const QString &text);
    void textEditSaved();
    void textEditFailed(const QString &reason);
    void externalEditReady(const QString &localPath);
    void externalEditSaved();
    void externalEditFailed(const QString &reason);
    void runningChanged(bool running);
    void workerFinishedChanged();
    void homeDirectoryReady(const QString &remotePath);
    void sshPhaseChanged(ztermy::ssh::SshConnectionPhase phase);
    void connectionFailed(ztermy::ssh::SshFailureKind failure);
    void hostKeyConfirmationRequired(const QString &endpoint, const QString &algorithm, const QString &fingerprint);
    void hostKeyChanged(const QString &endpoint, const QString &algorithm, const QString &fingerprint);
    void directoryReady(quint64 requestId, quint64 generation, const QString &remotePath,
                        ztermy::sftp::DirectoryListingPtr entries);
    void treeDirectoryReady(quint64 requestId, quint64 generation, const QString &remotePath,
                            ztermy::sftp::DirectoryListingPtr entries);
    void treeDirectoryFailed(quint64 requestId, quint64 generation, const QString &remotePath,
                             ztermy::ssh::SshTransportErrorKind error);
    void operationSucceeded(quint64 requestId, ztermy::sftp::SftpOperationKind operation);
    void operationFailed(quint64 requestId, ztermy::sftp::SftpOperationKind operation,
                         ztermy::ssh::SshTransportErrorKind error);
    void fileReadReady(quint64 requestId, quint64 generation, const QString &remotePath,
                       ztermy::sftp::FileReadBytesPtr bytes, bool truncated);
    void fileReadFailed(quint64 requestId, quint64 generation, const QString &remotePath,
                        ztermy::ssh::SshTransportErrorKind error);

private slots:
    void deliverRunning(bool running);
    void deliverWorkerFinished();
    void deliverHomeDirectory(const QString &remotePath);
    void deliverPhase(ztermy::ssh::SshConnectionPhase phase);
    void deliverConnectionFailure(ztermy::ssh::SshFailureKind failure);
    void deliverHostKeyConfirmation(const QString &endpoint, const QString &algorithm, const QString &fingerprint);
    void deliverHostKeyChange(const QString &endpoint, const QString &algorithm, const QString &fingerprint);
    void deliverDirectory(quint64 requestId, quint64 generation, const QString &remotePath,
                          ztermy::sftp::DirectoryListingPtr entries);
    void deliverTreeDirectory(quint64 requestId, quint64 generation, const QString &remotePath,
                              ztermy::sftp::DirectoryListingPtr entries);
    void deliverTreeDirectoryFailure(quint64 requestId, quint64 generation, const QString &remotePath,
                                     ztermy::ssh::SshTransportErrorKind error);
    void deliverOperationSucceeded(quint64 requestId, ztermy::sftp::SftpOperationKind operation);
    void deliverOperationFailed(quint64 requestId, ztermy::sftp::SftpOperationKind operation,
                                ztermy::ssh::SshTransportErrorKind error);
    void deliverFileRead(quint64 requestId, quint64 generation, const QString &remotePath,
                         ztermy::sftp::FileReadBytesPtr bytes, bool truncated);
    void deliverFileReadFailure(quint64 requestId, quint64 generation, const QString &remotePath,
                                ztermy::ssh::SshTransportErrorKind error);
    void deliverTextLoad(quint64 id, ztermy::sftp::SftpTextSnapshotPtr snapshot, const QString &error);
    void deliverTextSave(quint64 id, const QString &error);
    void deliverExternalFile(const ztermy::sftp::SftpExternalDeliveryPtr &delivery);
    void deliverArchive(quint64 id, const QString &reason);

private:
    struct ListDirectoryCommand final
    {
        quint64 requestId = 0;
        quint64 generation = 0;
        std::string remotePath;
    };
    struct CreateDirectoryCommand final
    {
        quint64 requestId = 0;
        std::string remotePath;
    };
    struct ListTreeDirectoryCommand final
    {
        quint64 requestId = 0;
        quint64 generation = 0;
        std::string remotePath;
    };
    struct CreateFileCommand final
    {
        quint64 requestId = 0;
        std::string remotePath;
    };
    struct RenameEntryCommand final
    {
        quint64 requestId = 0;
        std::string sourcePath;
        std::string destinationPath;
    };
    struct RemoveEntryCommand final
    {
        quint64 requestId = 0;
        std::string remotePath;
        bool directory = false;
    };
    struct RemoveSelectionCommand final
    {
        quint64 requestId = 0;
        std::string directory;
        std::vector<std::string> paths;
    };
    struct SetEntryModeCommand final
    {
        quint64 requestId = 0;
        std::string remotePath;
        std::uint32_t mode = 0;
    };
    struct MoveEntriesCommand final
    {
        quint64 requestId = 0;
        std::vector<RemoteMoveEntry> moves;
    };
    struct FinishTransferredMoveCommand final
    {
        quint64 requestId;
        std::shared_ptr<const SftpTransferredMoveRequest> request;
    };
    struct ReadFileCommand final
    {
        quint64 requestId = 0;
        quint64 generation = 0;
        std::string remotePath;
        std::size_t maximumBytes = 0;
        std::shared_ptr<std::stop_source> cancellation;
    };
    struct LoadTextCommand final
    {
        quint64 id;
        std::string path;
    };
    struct SaveTextCommand final
    {
        quint64 id;
        SftpTextSnapshotPtr original;
        QByteArray edited;
    };
    struct ExternalFileCommand final
    {
        QString localPath;
        std::variant<std::string, SftpExternalSnapshot> operation;
        SftpExternalCompletion completion;
        std::shared_ptr<SftpExternalWorkingCopy> workingCopy;
    };
    using ArchiveSources = std::variant<std::vector<std::string>, std::string>;
    struct ArchiveCommand final
    {
        quint64 id;
        ArchiveSources sources;
        std::string destination;
        std::shared_ptr<std::stop_source> cancellation;
    };
    using Command = std::variant<ListDirectoryCommand, ListTreeDirectoryCommand, CreateDirectoryCommand,
                                 CreateFileCommand, RenameEntryCommand, RemoveEntryCommand, RemoveSelectionCommand,
                                 SetEntryModeCommand, MoveEntriesCommand, FinishTransferredMoveCommand, ReadFileCommand,
                                 LoadTextCommand, SaveTextCommand, ExternalFileCommand, ArchiveCommand>;

    void run(ssh::SshConnectionRequest &request, const std::stop_token &stopToken);
    void processCommand(SftpClient &client, Command command, const std::stop_token &stopToken);
    void finishTransferredMoveOnWorker(SftpClient &source, const FinishTransferredMoveCommand &command,
                                       const std::stop_token &stopToken);
    void loadTextOnWorker(SftpClient &client, const LoadTextCommand &command, const std::stop_token &token);
    void saveTextOnWorker(SftpClient &client, const SaveTextCommand &command, const std::stop_token &token);
    void externalFileOnWorker(SftpClient &client, ExternalFileCommand command, const std::stop_token &token);
    quint64 queueArchive(ArchiveSources sources, std::string destination);
    void archiveOnWorker(SftpClient &client, const ArchiveCommand &command, const std::stop_token &sessionToken);
    void clearArchive() noexcept;
    enum class EnqueueResult : std::uint8_t
    {
        Accepted,
        Stopped,
        LimitReached,
    };

    [[nodiscard]] EnqueueResult enqueue(Command command);
    [[nodiscard]] bool isCurrentDirectoryRequest(quint64 requestId, quint64 generation) const noexcept;
    void postRunning(bool running);
    void postWorkerFinished();
    void postHomeDirectory(const QString &remotePath);
    void postPhase(ssh::SshConnectionPhase phase);
    void postConnectionFailure(ssh::SshFailureKind failure);
    void postHostKeyConfirmation(const QString &endpoint, const QString &algorithm, const QString &fingerprint);
    void postHostKeyChange(const QString &endpoint, const QString &algorithm, const QString &fingerprint);
    void postDirectory(quint64 requestId, quint64 generation, const QString &remotePath, DirectoryListingPtr entries);
    void postTreeDirectory(quint64 requestId, quint64 generation, const QString &remotePath,
                           DirectoryListingPtr entries);
    void postTreeDirectoryFailure(quint64 requestId, quint64 generation, const QString &remotePath,
                                  ssh::SshTransportErrorKind error);
    void postOperationSucceeded(quint64 requestId, SftpOperationKind operation);
    void postOperationFailed(quint64 requestId, SftpOperationKind operation, ssh::SshTransportErrorKind error);
    void postFileRead(quint64 requestId, quint64 generation, const QString &remotePath, FileReadBytesPtr bytes,
                      bool truncated);
    void postFileReadFailure(quint64 requestId, quint64 generation, const QString &remotePath,
                             ssh::SshTransportErrorKind error);
    quint64 m_previewRequest = 0;
    quint64 m_textEditId = 0;
    quint64 m_textSaveId = 0;
    SftpTextSnapshotPtr m_textEdit;
    quint64 m_externalEditId = 0;
    quint64 m_archiveRequestId = 0;
    std::shared_ptr<std::stop_source> m_archiveCancellation;
    bool m_externalEditSaving = false;
    std::shared_ptr<SftpExternalWorkingCopy> m_externalWorkingCopy;
    std::optional<SftpExternalSnapshot> m_externalSnapshot;

    SftpClientFactory m_clientFactory;
    std::string m_filenameEncoding = "utf-8";
    std::jthread m_worker;
    std::atomic_bool m_running = false;
    quint64 m_connectionEpoch = 0;
    std::atomic_bool m_workerFinished = true;

    mutable std::mutex m_commandMutex;
    std::condition_variable_any m_commandAvailable;
    std::deque<Command> m_commands;
    static constexpr std::size_t maximumQueuedTreeCommands = 128;
    std::atomic_bool m_acceptingCommands = false;
    quint64 m_latestDirectoryRequestId = 0;
    quint64 m_latestDirectoryGeneration = 0;
    std::unordered_map<quint64, std::shared_ptr<std::stop_source>> m_readCancellations;

    std::mutex m_hostKeyMutex;
    std::condition_variable_any m_hostKeyAvailable;
    std::optional<ssh::UnknownHostKeyDecision> m_hostKeyDecision;
    bool m_awaitingHostKey = false;
};

} // namespace ztermy::sftp

Q_DECLARE_METATYPE(ztermy::sftp::DirectoryListingPtr)
Q_DECLARE_METATYPE(ztermy::sftp::FileReadBytesPtr)
Q_DECLARE_METATYPE(ztermy::sftp::SftpTextSnapshotPtr)
Q_DECLARE_METATYPE(ztermy::sftp::SftpExternalDeliveryPtr)
Q_DECLARE_METATYPE(ztermy::sftp::SftpOperationKind)
