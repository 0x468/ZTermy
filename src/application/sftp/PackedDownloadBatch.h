#pragma once

#include "application/sftp/TransferManager.h"
#include "domain/sftp/TransferBatch.h"

namespace ztermy::sftp
{
enum class PackedBatchDisposition : std::uint8_t
{
    UseOrdinarySftp,
    Finished
};

// Called only for an explicit packed choice, after ordinary SFTP discovery
// has snapshotted the entries. Finished leaves a terminal batch outcome;
// fallback leaves the original plan untouched for ordinary materialization.
[[nodiscard]] PackedBatchDisposition
tryPackedDownloadBatch(TransferBatch &batch, const TransferRequestProvider &provider, const std::stop_token &token);
} // namespace ztermy::sftp
