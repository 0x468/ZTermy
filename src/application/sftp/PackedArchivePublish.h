#pragma once

#include "ArchiveReader.h"
#include "PackedDownloadPlan.h"
#include "domain/sftp/TransferBatch.h"

#include <QString>

#include <optional>

namespace ztermy::sftp
{
struct PackedPublication
{
    // Completed roots must not be queued again by a partial-failure handoff.
    std::size_t published = 0;
    std::optional<ExtractError> failure;
};

[[nodiscard]] std::expected<PackedPublication, ExtractError>
publishPackedArchive(const QString &archive, const QString &destination,
                     std::span<const PackedDownloadPlan::Root> roots, const std::stop_token &token,
                     const TransferBatch &expectedBatch);
} // namespace ztermy::sftp
