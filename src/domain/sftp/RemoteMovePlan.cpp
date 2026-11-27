#include "RemoteMovePlan.h"

#include "domain/sftp/SftpTypes.h"
#include "domain/sftp/TransferBatch.h"

#include <unordered_set>
#include <utility>

namespace ztermy::sftp
{
namespace
{
bool isDescendant(const std::string_view path, const std::string_view root)
{
    return path.size() > root.size() && path.starts_with(root) && (root == "/" || path[root.size()] == '/');
}
} // namespace

std::expected<std::vector<RemoteMoveEntry>, RemoteMovePlanError>
planRemoteMove(const std::string_view sourceDirectory, const std::string_view destinationDirectory,
               const std::span<const std::string> selectedPaths)
{
    const auto origin = normalizeRemotePath(sourceDirectory);
    const auto target = normalizeRemotePath(destinationDirectory);
    if (!origin || !target || selectedPaths.empty() || selectedPaths.size() > maximumTransferSourceRoots)
    {
        return std::unexpected(RemoteMovePlanError::InvalidSelection);
    }

    std::vector<std::string> sources;
    sources.reserve(selectedPaths.size());
    std::unordered_set<std::string> selected;
    for (const auto &spelling : selectedPaths)
    {
        auto path = normalizeRemotePath(spelling);
        if (!path || !isDescendant(*path, *origin))
        {
            return std::unexpected(RemoteMovePlanError::InvalidSelection);
        }
        if (selected.insert(*path).second)
        {
            sources.push_back(std::move(*path));
        }
    }

    std::vector<RemoteMoveEntry> moves;
    moves.reserve(sources.size());
    std::unordered_set<std::string> destinations;
    for (auto &path : sources)
    {
        auto parent = parentRemotePath(path);
        if (parent == *target)
        {
            continue;
        }
        while (parent != *origin && !selected.contains(parent))
        {
            parent = parentRemotePath(parent);
        }
        if (parent != *origin)
        {
            continue;
        }
        if (*target == path || isDescendant(*target, path))
        {
            return std::unexpected(RemoteMovePlanError::IntoSource);
        }
        auto destination = joinRemotePath(*target, std::string_view(path).substr(path.find_last_of('/') + 1));
        if (!destination || !destinations.insert(*destination).second)
        {
            return std::unexpected(RemoteMovePlanError::NameCollision);
        }
        moves.push_back({.source = std::move(path), .destination = std::move(*destination)});
    }
    if (moves.empty())
    {
        return std::unexpected(RemoteMovePlanError::AlreadyThere);
    }
    return moves;
}
} // namespace ztermy::sftp
