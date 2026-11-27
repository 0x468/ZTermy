#include "application/sftp/SftpRemoveTree.h"

#include "domain/sftp/TransferBatch.h"

#include <ranges>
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

std::expected<void, ssh::SshTransportError> removeRemoteTree(SftpClient &client, const std::string_view path,
                                                             const std::stop_token &stopToken)
{
    const auto chosen = normalizeRemotePath(path);
    if (!chosen || *chosen == "/")
        return std::unexpected(Error{.kind = ErrorKind::InvalidArgument});
    const auto parent = client.canonicalizePath(parentRemotePath(*chosen), stopToken);
    if (!parent)
        return std::unexpected(parent.error());
    const auto root = joinRemotePath(*parent, std::string_view(*chosen).substr(chosen->find_last_of('/') + 1));
    if (!root)
        return std::unexpected(Error{.kind = ErrorKind::InvalidArgument});
    const auto info = client.statEntry(*root, stopToken);
    if (!info)
        return std::unexpected(info.error());
    if (!*info || (*info)->type != EntryType::Directory)
        return std::unexpected(Error{.kind = ErrorKind::InvalidState});

    // Discover first, so an invalid name, unreadable directory or traversal limit causes no deletion.
    std::vector<DirectoryRemoval> folders{{.path = *root}};
    std::size_t entriesSeen = 1;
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
    return {};
}

} // namespace ztermy::sftp
