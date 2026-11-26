#include "application/sftp/SftpTextEdit.h"
#include "application/sftp/TransferExecutor.h"

#include <QCryptographicHash>
#include <QDir>
#include <QFile>
#include <QTemporaryDir>
#include <QtTest/QTest>

#include <algorithm>
#include <functional>
#include <map>
#include <optional>
#include <span>
#include <stop_token>
#include <string>
#include <utility>
#include <vector>

namespace
{

ztermy::ssh::SshTransportError invalidState()
{
    return ztermy::ssh::SshTransportError{.kind = ztermy::ssh::SshTransportErrorKind::InvalidState};
}

class MemorySftpClient final : public ztermy::sftp::SftpClient
{
public:
    std::expected<std::string, ztermy::ssh::SshTransportError> canonicalizePath(const std::string_view remotePath,
                                                                                const std::stop_token &) override
    {
        return std::string(remotePath);
    }

    std::map<std::string, std::vector<char>> files;
    std::map<std::string, std::uint32_t> modes;
    bool refuseReplace = false;
    std::vector<std::string> removedPaths;

    std::expected<std::vector<ztermy::sftp::DirectoryEntry>, ztermy::ssh::SshTransportError>
    listDirectory(const std::string_view remotePath, const std::stop_token &) override
    {
        std::vector<ztermy::sftp::DirectoryEntry> result;
        const std::string prefix = remotePath == "/" ? "/" : std::string(remotePath) + "/";
        for (const auto &[path, contents] : files)
        {
            if (!path.starts_with(prefix))
            {
                continue;
            }
            const std::string name = path.substr(prefix.size());
            if (name.find('/') != std::string::npos)
            {
                continue;
            }
            result.push_back(ztermy::sftp::DirectoryEntry{
                .name = name,
                .remotePath = path,
                .type = ztermy::sftp::EntryType::RegularFile,
                .size = contents.size(),
            });
        }
        return result;
    }

    std::expected<std::optional<ztermy::sftp::DirectoryEntry>, ztermy::ssh::SshTransportError>
    statEntry(const std::string_view remotePath, const std::stop_token &) override
    {
        const auto found = files.find(std::string(remotePath));
        if (found == files.end())
        {
            return std::optional<ztermy::sftp::DirectoryEntry>{};
        }
        const std::size_t separator = found->first.find_last_of('/');
        return std::optional<ztermy::sftp::DirectoryEntry>{ztermy::sftp::DirectoryEntry{
            .name = found->first.substr(separator + 1),
            .remotePath = found->first,
            .type = ztermy::sftp::EntryType::RegularFile,
            .size = found->second.size(),
            .permissions = modes.contains(found->first) ? modes.at(found->first) : 0644U,
            .ownerId = 1001,
            .groupId = 1002,
        }};
    }

    std::expected<void, ztermy::ssh::SshTransportError> createDirectory(const std::string_view,
                                                                        const std::stop_token &) override
    {
        return {};
    }

    std::expected<void, ztermy::ssh::SshTransportError> renameEntry(const std::string_view sourcePath,
                                                                    const std::string_view destinationPath,
                                                                    const bool replace,
                                                                    const std::stop_token &) override
    {
        const auto source = files.find(std::string(sourcePath));
        if (source == files.end() || (replace && refuseReplace)
            || (!replace && files.contains(std::string(destinationPath))))
        {
            return std::unexpected(invalidState());
        }
        files[std::string(destinationPath)] = std::move(source->second);
        if (const auto mode = modes.find(source->first); mode != modes.end())
        {
            modes[std::string(destinationPath)] = mode->second;
            modes.erase(mode);
        }
        files.erase(source);
        return {};
    }

    std::expected<void, ztermy::ssh::SshTransportError> removeEntry(const std::string_view remotePath, const bool,
                                                                    const std::stop_token &) override
    {
        removedPaths.emplace_back(remotePath);
        files.erase(std::string(remotePath));
        modes.erase(std::string(remotePath));
        return {};
    }

    std::expected<void, ztermy::ssh::SshTransportError> openFileForRead(const std::string_view remotePath,
                                                                        const std::stop_token &) override
    {
        if (m_open || !files.contains(std::string(remotePath)))
        {
            return std::unexpected(invalidState());
        }
        m_open = true;
        m_writing = false;
        m_path = remotePath;
        m_offset = 0;
        return {};
    }

    std::expected<void, ztermy::ssh::SshTransportError>
    openFileForWrite(const std::string_view remotePath, const bool replace, const std::stop_token &) override
    {
        if (m_open || (!replace && files.contains(std::string(remotePath))))
        {
            return std::unexpected(invalidState());
        }
        m_open = true;
        m_writing = true;
        m_path = remotePath;
        m_pending.clear();
        return {};
    }

    std::expected<void, ztermy::ssh::SshTransportError> openPrivateFile(const std::string_view path,
                                                                        const std::stop_token &stopToken) override
    {
        auto opened = openFileForWrite(path, false, stopToken);
        if (opened)
            modes[std::string(path)] = 0600;
        return opened;
    }

    std::expected<void, ztermy::ssh::SshTransportError>
    setOpenFilePermissions(const ztermy::sftp::DirectoryEntry &entry, const std::stop_token &) override
    {
        if (!m_open || !m_writing || entry.ownerId != 1001 || entry.groupId != 1002)
            return std::unexpected(invalidState());
        modes[m_path] = entry.permissions & 0777;
        return {};
    }

    std::expected<void, ztermy::ssh::SshTransportError> openFileForResume(const std::string_view remotePath,
                                                                          const std::stop_token &) override
    {
        if (m_open || !files.contains(std::string(remotePath)))
        {
            return std::unexpected(invalidState());
        }
        m_open = true;
        m_writing = true;
        m_path = remotePath;
        m_pending = files.at(m_path);
        m_offset = m_pending.size();
        return {};
    }

    std::expected<void, ztermy::ssh::SshTransportError> seekFile(const std::uint64_t offset) override
    {
        if (!m_open || (m_writing && offset != m_pending.size()) || (!m_writing && offset > files.at(m_path).size()))
        {
            return std::unexpected(invalidState());
        }
        m_offset = static_cast<std::size_t>(offset);
        return {};
    }

    std::expected<std::size_t, ztermy::ssh::SshTransportError> readFile(const std::span<char> output,
                                                                        const std::stop_token &) override
    {
        if (!m_open || m_writing)
        {
            return std::unexpected(invalidState());
        }
        const auto &contents = files.at(m_path);
        const std::size_t count = std::min(output.size(), contents.size() - m_offset);
        std::ranges::copy_n(contents.begin() + static_cast<std::ptrdiff_t>(m_offset),
                            static_cast<std::ptrdiff_t>(count), output.begin());
        m_offset += count;
        return count;
    }

    std::expected<void, ztermy::ssh::SshTransportError> writeFile(const std::span<const char> input,
                                                                  const std::stop_token &) override
    {
        if (!m_open || !m_writing)
        {
            return std::unexpected(invalidState());
        }
        m_pending.insert(m_pending.end(), input.begin(), input.end());
        return {};
    }

    std::expected<void, ztermy::ssh::SshTransportError> closeFile(const std::stop_token &) override
    {
        if (!m_open)
        {
            return std::unexpected(invalidState());
        }
        if (m_writing)
        {
            files[m_path] = std::move(m_pending);
        }
        m_open = false;
        m_writing = false;
        m_path.clear();
        return {};
    }

private:
    std::string m_path;
    std::vector<char> m_pending;
    std::size_t m_offset = 0;
    bool m_open = false;
    bool m_writing = false;
};

std::vector<char> bytes(const std::string_view text)
{
    return {text.begin(), text.end()};
}

bool writeLocal(const QString &path, const QByteArray &contents)
{
    QFile file(path);
    return file.open(QIODevice::WriteOnly) && file.write(contents) == contents.size();
}

QByteArray readLocal(const QString &path)
{
    QFile file(path);
    if (!file.open(QIODevice::ReadOnly))
    {
        return {};
    }
    return file.readAll();
}

ztermy::sftp::TransferTask downloadTask(const QString &destination)
{
    return ztermy::sftp::TransferTask{
        .id = "download-1",
        .endpointId = "host-1",
        .displayName = "file.txt",
        .sourcePath = "/remote/file.txt",
        .destinationPath = destination.toUtf8().toStdString(),
        .direction = ztermy::sftp::TransferDirection::Download,
    };
}

ztermy::sftp::TransferTask uploadTask(const QString &source)
{
    return ztermy::sftp::TransferTask{
        .id = "upload-1",
        .endpointId = "host-1",
        .displayName = "file.txt",
        .sourcePath = source.toUtf8().toStdString(),
        .destinationPath = "/remote/file.txt",
        .direction = ztermy::sftp::TransferDirection::Upload,
    };
}

class TransferExecutorTests final : public QObject
{
    Q_OBJECT

private slots:
    void reportsDownloadConflictWithoutTouchingDestination();
    void atomicallyReplacesDownloadAndReportsProgress();
    void cancellationPreservesExistingDownload();
    void uploadsThroughTemporaryRemotePath();
    void uploadConflictWaitsForExplicitDecision();
    void cancelledUploadRemovesTemporaryRemoteFile();
    void retryRemovesStaleTemporaryUpload();
    void pausesAndResumesDownloadFromPreservedPartial();
    void pausesAndResumesUploadFromPreservedPartial();
    void streamsRemoteCopyAndOnlyReplacesWithPermission();
    void cancelledRemoteCopyRemovesOnlyItsPartial();
    void remoteCopyDoesNotReplaceDestinationCreatedDuringTransfer();
    void localCopyWaitsForExplicitReplacementOrRename();
    void localCopyDoesNotOverwriteLateConflicts();
    void localCopyInterruptionsRemoveTheStagedFile();
    void savesRemoteUtf8WithoutChangingMode();
    void refusesToOverwriteChangedRemoteText();
    void failedAtomicTextSaveKeepsOriginal();
};

void TransferExecutorTests::localCopyWaitsForExplicitReplacementOrRename()
{
    using namespace ztermy::sftp;
    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    const QString source = directory.filePath(QStringLiteral("原文.bin"));
    const QString target = directory.filePath(QStringLiteral("target.bin"));
    const QString alternate = directory.filePath(QStringLiteral("copy.bin"));
    const QByteArray contents(600'000, 'x');
    QVERIFY(writeLocal(source, contents));
    QVERIFY(writeLocal(target, QByteArrayLiteral("original")));
    LocalCopyFile file{.id = "local-copy",
                       .sourcePath = source.toUtf8().toStdString(),
                       .destinationPath = target.toUtf8().toStdString()};
    const auto pending = executeLocalCopy(file, {}, {}, {});
    QCOMPARE(pending.kind, TransferExecutionResultKind::NeedsAttention);
    const auto size = pending.conflict.transform([](const FileConflict &conflict) {
        return conflict.destinationSize;
    });
    QCOMPARE(size, std::optional<std::uint64_t>{8});
    QCOMPARE(readLocal(target), QByteArrayLiteral("original"));

    const auto renamed = executeLocalCopy(
        file, {.conflictAction = ConflictAction::Rename, .renamedDestinationPath = alternate.toUtf8().toStdString()},
        {}, {});
    QCOMPARE(renamed.kind, TransferExecutionResultKind::Completed);
    QCOMPARE(readLocal(alternate), contents);
    QCOMPARE(readLocal(target), QByteArrayLiteral("original"));
    const auto replaced = executeLocalCopy(file, {.conflictAction = ConflictAction::Replace}, {}, {});
    QCOMPARE(replaced.kind, TransferExecutionResultKind::Completed);
    QCOMPARE(readLocal(target), contents);

    file.destinationPath = file.sourcePath;
    QCOMPARE(executeLocalCopy(file, {.conflictAction = ConflictAction::Replace}, {}, {}).error,
             std::optional{TransferExecutionErrorKind::InvalidTask});
    QCOMPARE(readLocal(source), contents);
}

void TransferExecutorTests::localCopyDoesNotOverwriteLateConflicts()
{
    using namespace ztermy::sftp;
    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    const QString source = directory.filePath(QStringLiteral("source.bin"));
    const QString target = directory.filePath(QStringLiteral("target.bin"));
    QVERIFY(writeLocal(source, QByteArray(600'000, 'x')));
    const LocalCopyFile file{.id = "local-late-conflict",
                             .sourcePath = source.toUtf8().toStdString(),
                             .destinationPath = target.toUtf8().toStdString()};
    const auto first = executeLocalCopy(file, {},
                                        [&](std::uint64_t written, std::uint64_t total, std::uint64_t) {
                                            if (written == total)
                                                QVERIFY(writeLocal(target, QByteArrayLiteral("created while copying")));
                                        },
                                        {});
    QCOMPARE(first.kind, TransferExecutionResultKind::NeedsAttention);
    QCOMPARE(readLocal(target), QByteArrayLiteral("created while copying"));
    const auto retry = executeLocalCopy(file, {.conflictAction = ConflictAction::Replace},
                                        [&](std::uint64_t written, std::uint64_t total, std::uint64_t) {
                                            if (written == total)
                                                QVERIFY(writeLocal(target, QByteArrayLiteral("changed again")));
                                        },
                                        {});
    QCOMPARE(retry.kind, TransferExecutionResultKind::NeedsAttention);
    QCOMPARE(readLocal(target), QByteArrayLiteral("changed again"));
    QVERIFY(QDir(directory.path())
                .entryList({QStringLiteral(".ztermy-local-copy-*")}, QDir::Files | QDir::Hidden)
                .isEmpty());
}

void TransferExecutorTests::localCopyInterruptionsRemoveTheStagedFile()
{
    using namespace ztermy::sftp;
    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    const QString source = directory.filePath(QStringLiteral("source.bin"));
    const QString target = directory.filePath(QStringLiteral("target.bin"));
    const QByteArray contents(600'000, 'x');
    QVERIFY(writeLocal(source, contents));
    const LocalCopyFile file{.id = "local-interruption",
                             .sourcePath = source.toUtf8().toStdString(),
                             .destinationPath = target.toUtf8().toStdString()};
    std::stop_source stop;
    const auto cancelled = executeLocalCopy(
        file, {},
        [&](std::uint64_t, std::uint64_t, std::uint64_t) {
            stop.request_stop();
        },
        stop.get_token());
    QCOMPARE(cancelled.kind, TransferExecutionResultKind::Cancelled);
    QVERIFY(!QFile::exists(target));

    bool pause = false;
    const auto paused = executeLocalCopy(
        file, {},
        [&](std::uint64_t, std::uint64_t, std::uint64_t) {
            pause = true;
        },
        {},
        [&] {
            return pause;
        });
    QCOMPARE(paused.kind, TransferExecutionResultKind::Paused);
    QCOMPARE(paused.transferredBytes, std::uint64_t{0});
    QVERIFY(!QFile::exists(target));
    QCOMPARE(readLocal(source), contents);
    QVERIFY(QDir(directory.path())
                .entryList({QStringLiteral(".ztermy-local-copy-*")}, QDir::Files | QDir::Hidden)
                .isEmpty());
}

void TransferExecutorTests::savesRemoteUtf8WithoutChangingMode()
{
    using namespace ztermy::sftp;
    MemorySftpClient server;
    server.files["/fixture/notes"] = bytes("原文\r\n");
    server.modes["/fixture/notes"] = 0640;
    const auto loaded = loadSftpText(server, "/fixture/notes", {});
    QVERIFY(loaded);
    QCOMPARE(loaded->bytes, QByteArray("原文\r\n"));
    QVERIFY(saveSftpText(server, *loaded, QByteArray("修改后\r\n"), {}));
    QCOMPARE(server.files.at("/fixture/notes"), bytes("修改后\r\n"));
    QCOMPARE(server.modes.at("/fixture/notes"), 0640U);
    QCOMPARE(server.files.size(), 1U);
    QVERIFY(server.removedPaths.empty());
}

void TransferExecutorTests::refusesToOverwriteChangedRemoteText()
{
    using namespace ztermy::sftp;
    MemorySftpClient server;
    server.files["/fixture/notes"] = bytes("old");
    const auto loaded = loadSftpText(server, "/fixture/notes", {});
    QVERIFY(loaded);
    server.files["/fixture/notes"] = bytes("new");
    const auto saved = saveSftpText(server, *loaded, QByteArray("edit"), {});
    QVERIFY(!saved);
    QCOMPARE(saved.error(), SftpTextEditError::Changed);
    QCOMPARE(server.files.at("/fixture/notes"), bytes("new"));
    QCOMPARE(server.files.size(), 1U);
    QVERIFY(server.removedPaths.front().starts_with("/fixture/.ztermy-edit-"));
}

void TransferExecutorTests::failedAtomicTextSaveKeepsOriginal()
{
    using namespace ztermy::sftp;
    MemorySftpClient server;
    server.files["/fixture/notes"] = bytes("keep");
    server.refuseReplace = true;
    const auto loaded = loadSftpText(server, "/fixture/notes", {});
    QVERIFY(loaded);
    const auto saved = saveSftpText(server, *loaded, QByteArray(), {});
    QVERIFY(!saved);
    QCOMPARE(saved.error(), SftpTextEditError::RemoteIo);
    QCOMPARE(server.files.at("/fixture/notes"), bytes("keep"));
    QCOMPARE(server.files.size(), 1U);
}

void TransferExecutorTests::streamsRemoteCopyAndOnlyReplacesWithPermission()
{
    using namespace ztermy::sftp;
    MemorySftpClient source;
    MemorySftpClient target;
    const RemoteCopyFile file{.id = "remote-copy",
                              .sourcePath = "/from/file.txt",
                              .destinationPath = "/to/file.txt",
                              .expectedSize = 700'000};
    const std::vector<char> payload(700'000, 'r');
    source.files[file.sourcePath] = payload;
    target.files[file.destinationPath] = bytes("existing");
    const auto pending = executeRemoteCopy(source, target, file, {}, {}, {});
    QCOMPARE(pending.kind, TransferExecutionResultKind::NeedsAttention);
    const auto destinationSize = pending.conflict.transform([](const auto &conflict) {
        return conflict.destinationSize;
    });
    QCOMPARE(destinationSize, std::optional<std::uint64_t>{8});
    QCOMPARE(target.files.size(), 1U);
    QVERIFY(target.removedPaths.empty());

    const auto invalidRename = executeRemoteCopy(
        source, target, file,
        {.conflictAction = ConflictAction::Rename, .renamedDestinationPath = "/different/file.txt"}, {}, {});
    QCOMPARE(invalidRename.error, std::optional{TransferExecutionErrorKind::InvalidConflictRename});
    const auto renamed =
        executeRemoteCopy(source, target, file,
                          {.conflictAction = ConflictAction::Rename, .renamedDestinationPath = "/to/copy.txt"}, {}, {});
    QCOMPARE(renamed.kind, TransferExecutionResultKind::Completed);
    QCOMPARE(target.files.at(renamed.finalDestinationPath), payload);
    QCOMPARE(target.files.at(file.destinationPath), bytes("existing"));

    std::uint64_t lastProgress = 0;
    const auto replaced = executeRemoteCopy(source, target, file, {.conflictAction = ConflictAction::Replace},
                                            [&](const std::uint64_t written, const std::uint64_t total, std::uint64_t) {
                                                lastProgress = written;
                                                QCOMPARE(total, payload.size());
                                                QCOMPARE(target.files.at(file.destinationPath), bytes("existing"));
                                            },
                                            {});
    QCOMPARE(replaced.kind, TransferExecutionResultKind::Completed);
    QCOMPARE(replaced.transferredBytes, payload.size());
    QCOMPARE(lastProgress, payload.size());
    QCOMPARE(source.files.at(file.sourcePath), payload);
    QCOMPARE(target.files.at(file.destinationPath), payload);
    QVERIFY(!target.files.contains(remoteTransferPartialPath(file.destinationPath, file.id)));
}

void TransferExecutorTests::cancelledRemoteCopyRemovesOnlyItsPartial()
{
    using namespace ztermy::sftp;
    MemorySftpClient source;
    MemorySftpClient target;
    const RemoteCopyFile file{.id = "cancel-copy", .sourcePath = "/from/file", .destinationPath = "/to/file"};
    source.files[file.sourcePath] = bytes("source");
    target.files[file.destinationPath] = bytes("keep");
    std::stop_source cancellation;
    const auto result = executeRemoteCopy(
        source, target, file, {.conflictAction = ConflictAction::Replace},
        [&](std::uint64_t, std::uint64_t, std::uint64_t) {
            cancellation.request_stop();
        },
        cancellation.get_token());
    QCOMPARE(result.kind, TransferExecutionResultKind::Cancelled);
    QCOMPARE(source.files.at(file.sourcePath), bytes("source"));
    QCOMPARE(target.files.at(file.destinationPath), bytes("keep"));
    QCOMPARE(target.files.size(), 1U);
    QCOMPARE(target.removedPaths, (std::vector{remoteTransferPartialPath(file.destinationPath, file.id)}));
}

void TransferExecutorTests::remoteCopyDoesNotReplaceDestinationCreatedDuringTransfer()
{
    using namespace ztermy::sftp;
    MemorySftpClient source;
    MemorySftpClient target;
    const RemoteCopyFile file{.id = "racing-copy", .sourcePath = "/from/file", .destinationPath = "/to/file"};
    source.files[file.sourcePath] = bytes("source");
    const auto result = executeRemoteCopy(source, target, file, {},
                                          [&](std::uint64_t, std::uint64_t, std::uint64_t) {
                                              target.files[file.destinationPath] = bytes("other");
                                          },
                                          {});
    QCOMPARE(result.kind, TransferExecutionResultKind::Failed);
    QCOMPARE(target.files.at(file.destinationPath), bytes("other"));
    QCOMPARE(target.files.size(), 1U);
}

void TransferExecutorTests::reportsDownloadConflictWithoutTouchingDestination()
{
    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    const QString destination = directory.filePath(QStringLiteral("file.txt"));
    QVERIFY(writeLocal(destination, QByteArray("old")));
    MemorySftpClient client;
    client.files["/remote/file.txt"] = bytes("new");

    const auto result = ztermy::sftp::executeTransfer(client, downloadTask(destination), {}, {}, {});

    QCOMPARE(result.kind, ztermy::sftp::TransferExecutionResultKind::NeedsAttention);
    QVERIFY(result.conflict.has_value());
    QCOMPARE(readLocal(destination), QByteArray("old"));
}

void TransferExecutorTests::atomicallyReplacesDownloadAndReportsProgress()
{
    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    const QString destination = directory.filePath(QStringLiteral("file.txt"));
    QVERIFY(writeLocal(destination, QByteArray("old")));
    MemorySftpClient client;
    client.files["/remote/file.txt"] = bytes("new contents");
    std::uint64_t reported = 0;

    const auto result = ztermy::sftp::executeTransfer(
        client, downloadTask(destination), {.conflictAction = ztermy::sftp::ConflictAction::Replace},
        [&reported](const std::uint64_t transferred, const std::uint64_t, const std::uint64_t) {
            reported = transferred;
        },
        {});

    QCOMPARE(result.kind, ztermy::sftp::TransferExecutionResultKind::Completed);
    QCOMPARE(readLocal(destination), QByteArray("new contents"));
    QCOMPARE(reported, std::uint64_t{12});
}

void TransferExecutorTests::cancellationPreservesExistingDownload()
{
    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    const QString destination = directory.filePath(QStringLiteral("file.txt"));
    QVERIFY(writeLocal(destination, QByteArray("old")));
    MemorySftpClient client;
    client.files["/remote/file.txt"] = std::vector<char>(600000, 'x');
    std::stop_source cancellation;

    const auto result = ztermy::sftp::executeTransfer(
        client, downloadTask(destination), {.conflictAction = ztermy::sftp::ConflictAction::Replace},
        [&cancellation](const std::uint64_t, const std::uint64_t, const std::uint64_t) {
            cancellation.request_stop();
        },
        cancellation.get_token());

    QCOMPARE(result.kind, ztermy::sftp::TransferExecutionResultKind::Cancelled);
    QCOMPARE(readLocal(destination), QByteArray("old"));
}

void TransferExecutorTests::uploadsThroughTemporaryRemotePath()
{
    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    const QString source = directory.filePath(QStringLiteral("source.txt"));
    QVERIFY(writeLocal(source, QByteArray("uploaded")));
    MemorySftpClient client;
    client.files["/remote/file.txt"] = bytes("old");

    const auto result = ztermy::sftp::executeTransfer(
        client, uploadTask(source), {.conflictAction = ztermy::sftp::ConflictAction::Replace}, {}, {});

    QCOMPARE(result.kind, ztermy::sftp::TransferExecutionResultKind::Completed);
    QCOMPARE(client.files.at("/remote/file.txt"), bytes("uploaded"));
    QCOMPARE(client.files.size(), std::size_t{1});
}

void TransferExecutorTests::uploadConflictWaitsForExplicitDecision()
{
    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    const QString source = directory.filePath(QStringLiteral("source.txt"));
    QVERIFY(writeLocal(source, QByteArray("uploaded")));
    MemorySftpClient client;
    client.files["/remote/file.txt"] = bytes("old");

    const auto result = ztermy::sftp::executeTransfer(client, uploadTask(source), {}, {}, {});

    QCOMPARE(result.kind, ztermy::sftp::TransferExecutionResultKind::NeedsAttention);
    QCOMPARE(client.files.at("/remote/file.txt"), bytes("old"));
    QCOMPARE(client.files.size(), std::size_t{1});
}

void TransferExecutorTests::cancelledUploadRemovesTemporaryRemoteFile()
{
    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    const QString source = directory.filePath(QStringLiteral("source.bin"));
    QVERIFY(writeLocal(source, QByteArray(600000, 'x')));
    MemorySftpClient client;
    std::stop_source cancellation;

    const auto result = ztermy::sftp::executeTransfer(
        client, uploadTask(source), {},
        [&cancellation](const std::uint64_t, const std::uint64_t, const std::uint64_t) {
            cancellation.request_stop();
        },
        cancellation.get_token());

    QCOMPARE(result.kind, ztermy::sftp::TransferExecutionResultKind::Cancelled);
    QVERIFY(client.files.empty());
    QCOMPARE(client.removedPaths.size(), std::size_t{1});
    QVERIFY(client.removedPaths.front().starts_with("/remote/file.txt.ztermy-part-"));
}

void TransferExecutorTests::retryRemovesStaleTemporaryUpload()
{
    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    const QString source = directory.filePath(QStringLiteral("upload.txt"));
    QVERIFY(writeLocal(source, QByteArrayLiteral("replacement")));
    const auto task = uploadTask(source);
    const std::string temporaryPath =
        task.destinationPath + ".ztermy-part-"
        + QCryptographicHash::hash(QByteArray::fromStdString(task.id), QCryptographicHash::Sha256)
              .toHex()
              .first(16)
              .toStdString();
    MemorySftpClient client;
    client.files[temporaryPath] = bytes("stale-partial");

    const auto result = ztermy::sftp::executeTransfer(client, task, {}, {}, {});

    QCOMPARE(result.kind, ztermy::sftp::TransferExecutionResultKind::Completed);
    QCOMPARE(client.files.at(task.destinationPath), bytes("replacement"));
    QVERIFY(std::ranges::find(client.removedPaths, temporaryPath) != client.removedPaths.end());
    QVERIFY(!client.files.contains(temporaryPath));
}

void TransferExecutorTests::pausesAndResumesDownloadFromPreservedPartial()
{
    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    const QString destination = directory.filePath(QStringLiteral("resume.bin"));
    MemorySftpClient client;
    client.files["/remote/file.txt"] = std::vector<char>(600000, 'd');
    auto task = downloadTask(destination);
    task.totalBytes = 600000;
    std::stop_source pause;

    const auto paused = ztermy::sftp::executeTransfer(
        client, task, {},
        [&pause](const std::uint64_t, const std::uint64_t, const std::uint64_t) {
            pause.request_stop();
        },
        pause.get_token(),
        [] {
            return true;
        });
    QCOMPARE(paused.kind, ztermy::sftp::TransferExecutionResultKind::Paused);
    QVERIFY(paused.transferredBytes > 0);
    QVERIFY(!QFileInfo::exists(destination));

    task.transferredBytes = paused.transferredBytes;
    const auto completed = ztermy::sftp::executeTransfer(client, task, {}, {}, {});
    QCOMPARE(completed.kind, ztermy::sftp::TransferExecutionResultKind::Completed);
    QCOMPARE(readLocal(destination), QByteArray(600000, 'd'));
}

void TransferExecutorTests::pausesAndResumesUploadFromPreservedPartial()
{
    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    const QString source = directory.filePath(QStringLiteral("resume.bin"));
    QVERIFY(writeLocal(source, QByteArray(600000, 'u')));
    MemorySftpClient client;
    auto task = uploadTask(source);
    task.totalBytes = 600000;
    std::stop_source pause;

    const auto paused = ztermy::sftp::executeTransfer(
        client, task, {},
        [&pause](const std::uint64_t, const std::uint64_t, const std::uint64_t) {
            pause.request_stop();
        },
        pause.get_token(),
        [] {
            return true;
        });
    QCOMPARE(paused.kind, ztermy::sftp::TransferExecutionResultKind::Paused);
    QVERIFY(paused.transferredBytes > 0);

    task.transferredBytes = paused.transferredBytes;
    const auto completed = ztermy::sftp::executeTransfer(client, task, {}, {}, {});
    QCOMPARE(completed.kind, ztermy::sftp::TransferExecutionResultKind::Completed);
    QCOMPARE(client.files.at(task.destinationPath), std::vector<char>(600000, 'u'));
}

} // namespace

QTEST_GUILESS_MAIN(TransferExecutorTests)

#include "transfer_executor_tests.moc"
