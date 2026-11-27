#pragma once

#include "application/sftp/TransferBatchCoordinator.h"

namespace ztermy::sftp
{
// Candidate trees are ordered child-first and contain exactly the paths
// observed during copy discovery. This metadata check cannot rule out a
// same-size rewrite within the timestamp resolution of an SFTP server.
struct MatchingTransferredSourceTree final
{
    std::string root;
    std::vector<TransferPlanEntry> entries;
};

[[nodiscard]] std::vector<MatchingTransferredSourceTree>
matchingTransferredSourceTrees(const TransferBatch &completed, TransferSourceTree &current,
                               const std::stop_token &stopToken);

// An absent remote client denotes a local endpoint. Compare actual written
// destination paths, not the original planned names. No endpoint is mutated.
[[nodiscard]] std::vector<MatchingTransferredSourceTree> verifyWrittenTransferTrees(const TransferBatchReceipt &receipt,
                                                                                    SftpClient *source,
                                                                                    SftpClient *target,
                                                                                    const std::stop_token &stopToken);
struct SftpMoveCleanupResult final
{
    std::vector<std::string> removedRoots;
    // A lost connection or a recreated original can prevent rollback.
    std::vector<std::string> recoveryPaths;
};

struct SftpTransferredMoveRequest final
{
    TransferBatchReceipt receipt;
    TransferRequestProvider target;
    std::string targetEncoding = "utf-8";
    QStringList completedDirectly;
};

[[nodiscard]] SftpMoveCleanupResult finishTransferredRemoteMove(const TransferBatchReceipt &receipt, SftpClient &source,
                                                                SftpClient *target, const std::stop_token &stopToken);
[[nodiscard]] SftpMoveCleanupResult finishTransferredLocalMove(const TransferBatchReceipt &receipt, SftpClient *target,
                                                               const std::stop_token &stopToken);

struct LocalRenameResult final
{
    QStringList moved;
    QStringList needsCopy;
};

[[nodiscard]] LocalRenameResult renameLocalMoveCandidates(const QStringList &paths, const QString &sourceDirectory,
                                                          const QString &targetDirectory,
                                                          const std::stop_token &stopToken);
} // namespace ztermy::sftp
