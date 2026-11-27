#pragma once

#include <cstdint>
#include <expected>
#include <span>
#include <string>
#include <string_view>
#include <vector>

namespace ztermy::sftp
{
enum class RemoteMovePlanError : std::uint8_t
{
    InvalidSelection,
    AlreadyThere,
    IntoSource,
    NameCollision,
};

struct RemoteMoveEntry final
{
    std::string source;
    std::string destination;

    bool operator==(const RemoteMoveEntry &) const = default;
};

// The caller must verify endpoint identity before issuing server-side renames.
// This plans paths only. The actual worker still has to rename without replace.
[[nodiscard]] std::expected<std::vector<RemoteMoveEntry>, RemoteMovePlanError>
planRemoteMove(std::string_view sourceDirectory, std::string_view destinationDirectory,
               std::span<const std::string> selectedPaths);
} // namespace ztermy::sftp
