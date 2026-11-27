#pragma once

#include "domain/sftp/SftpTypes.h"

#include <expected>
#include <span>
#include <string>
#include <vector>

namespace ztermy::sftp
{
enum class PackedCodec : std::uint8_t
{
    Tar,
    TarGzip
};
enum class PackedPlanError : std::uint8_t
{
    InvalidSelection,
    UnsupportedEntry,
    RequestTooLong
};

struct PackedDownloadPlan
{
    std::string command;
    struct Root
    {
        std::string name;
        bool directory = false;
        bool operator==(const Root &) const = default;
    };
    std::vector<Root> roots;
};

// This plan is for an explicit read-only packed download on a POSIX endpoint,
// never the interactive terminal channel. Validate returned member roots
// independently before publishing files.
[[nodiscard]] std::expected<PackedDownloadPlan, PackedPlanError>
makePackedDownloadPlan(std::string_view directory, std::span<const DirectoryEntry> selection, PackedCodec codec);
} // namespace ztermy::sftp
