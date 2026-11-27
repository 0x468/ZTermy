#include "application/sftp/SftpRemoveTree.h"

#include "domain/sftp/TransferBatch.h"

#include <map>
#include <ranges>
#include <unordered_set>
#include <utility>

namespace ztermy::sftp
{
namespace
{
using Error = ssh::SshTransportError;
using ErrorKind = ssh::SshTransportErrorKind;
using Result = std::expected<void, Error>;

struct DirectoryRemoval final
{
    std::string path;
    std::vector<std::string> leaves;
    std::uint32_t depth = 0;
};

Result checkDirectory(SftpClient &client, const std::string_view path, const std::stop_token &stopToken)
{
    if (stopToken.stop_requested())
        return std::unexpected(Error{.kind = ErrorKind::Cancelled});
    const auto resolved = client.canonicalizePath(path, stopToken);
    if (!resolved)
        return std::unexpected(resolved.error());
    const auto normalized = normalizeRemotePath(*resolved);
    if (!normalized || *normalized != path)
        return std::unexpected(Error{.kind = ErrorKind::InvalidState});
    return {};
}
} // namespace

std::expected<void, ssh::SshTransportError> removeRemoteSelection(SftpClient &client, const std::string_view directory,
                                                                  const std::span<const std::string> paths,
                                                                  const std::stop_token &stopToken)
{
    const auto origin = normalizeRemotePath(directory);
    if (!origin || paths.empty() || paths.size() > maximumTransferSourceRoots)
        return std::unexpected(Error{.kind = ErrorKind::InvalidArgument});
    const auto prefix = *origin == "/" ? *origin : *origin + '/';
    std::unordered_set<std::string> selection;
    for (const auto &path : paths)
    {
        const auto normalized = normalizeRemotePath(path);
        if (!normalized || !normalized->starts_with(prefix) || normalized->size() <= prefix.size())
            return std::unexpected(Error{.kind = ErrorKind::InvalidArgument});
        selection.insert(*normalized);
    }
    const auto resolved = client.canonicalizePath(*origin, stopToken);
    if (!resolved)
        return std::unexpected(resolved.error());
    const auto canonicalOrigin = normalizeRemotePath(*resolved);
    if (!canonicalOrigin)
        return std::unexpected(Error{.kind = ErrorKind::InvalidArgument});
    const auto canonicalPrefix = *canonicalOrigin == "/" ? *canonicalOrigin : *canonicalOrigin + '/';

    std::map<std::string, std::unordered_set<std::string>> byParent;
    for (const auto &path : selection)
    {
        auto ancestor = parentRemotePath(path);
        while (ancestor != *origin && !selection.contains(ancestor))
            ancestor = parentRemotePath(ancestor);
        if (ancestor != *origin)
            continue;
        const auto full = canonicalPrefix + path.substr(prefix.size());
        byParent[parentRemotePath(full)].insert(full.substr(full.find_last_of('/') + 1));
    }

    // Discover first, so an invalid name, unreadable directory or traversal limit causes no deletion.
    std::vector<DirectoryRemoval> folders;
    std::map<std::string, std::vector<std::string>> individualLeaves;
    for (auto &[parent, names] : byParent)
    {
        if (const auto checked = checkDirectory(client, parent, stopToken); !checked)
            return checked;
        const auto listing = client.listDirectory(parent, stopToken);
        if (!listing)
            return std::unexpected(listing.error());
        for (const auto &entry : *listing)
        {
            if (!names.erase(entry.name))
                continue;
            auto root = joinRemotePath(parent, entry.name);
            if (!root)
                return std::unexpected(Error{.kind = ErrorKind::InvalidArgument});
            if (entry.type == EntryType::Directory)
                folders.push_back({.path = std::move(*root)});
            else
                individualLeaves[parent].push_back(std::move(*root));
        }
        if (!names.empty())
            return std::unexpected(Error{.kind = ErrorKind::InvalidState});
    }
    std::size_t entriesSeen = selection.size();
    for (std::size_t index = 0; index < folders.size(); ++index)
    {
        const auto directory = folders[index].path;
        const auto depth = folders[index].depth;
        if (const auto checked = checkDirectory(client, directory, stopToken); !checked)
            return checked;
        const auto listing = client.listDirectory(directory, stopToken);
        if (!listing)
            return std::unexpected(listing.error());
        for (const auto &entry : *listing)
        {
            if (entry.name == "." || entry.name == "..")
                continue;
            auto child = joinRemotePath(directory, entry.name);
            if (!child || ++entriesSeen > maximumTransferPlanEntries)
                return std::unexpected(Error{.kind = ErrorKind::InvalidArgument});
            if (entry.type == EntryType::Directory)
            {
                if (depth == maximumTransferTreeDepth)
                    return std::unexpected(Error{.kind = ErrorKind::InvalidArgument});
                folders.push_back({.path = std::move(*child), .depth = depth + 1});
            }
            else
            {
                folders[index].leaves.push_back(std::move(*child));
            }
        }
    }

    for (const auto &folder : std::views::reverse(folders))
    {
        if (const auto checked = checkDirectory(client, folder.path, stopToken); !checked)
            return checked;
        for (const auto &leaf : folder.leaves)
        {
            if (stopToken.stop_requested())
                return std::unexpected(Error{.kind = ErrorKind::Cancelled});
            if (const auto removed = client.removeEntry(leaf, false, stopToken); !removed)
                return removed;
        }
        if (const auto removed = client.removeEntry(folder.path, true, stopToken); !removed)
            return removed;
    }
    for (const auto &[parent, leaves] : individualLeaves)
    {
        if (const auto checked = checkDirectory(client, parent, stopToken); !checked)
            return checked;
        for (const auto &leaf : leaves)
            if (const auto removed = client.removeEntry(leaf, false, stopToken); !removed)
                return removed;
    }
    return {};
}

} // namespace ztermy::sftp
