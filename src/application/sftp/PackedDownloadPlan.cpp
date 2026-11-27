#include "PackedDownloadPlan.h"

#include <algorithm>
#include <unordered_set>

namespace ztermy::sftp
{
namespace
{
constexpr std::size_t maxRoots = 1000;
constexpr std::size_t maxCommand = std::size_t{16} * 1024;

std::string quote(const std::string_view value)
{
    std::string result = "'";
    for (const char c : value)
    {
        if (c == '\'')
            result += "'\"'\"'";
        else
            result += c;
    }
    result += '\'';
    return result;
}

bool canRepresent(const std::string_view value)
{
    return std::ranges::none_of(value, [](const char c) {
        return static_cast<unsigned char>(c) < 32;
    });
}
} // namespace

std::expected<PackedDownloadPlan, PackedPlanError>
makePackedDownloadPlan(const std::string_view directory, const std::span<const DirectoryEntry> selection,
                       const PackedCodec codec)
{
    if (const auto normalized = normalizeRemotePath(directory); !normalized || *normalized != directory
                                                                || selection.empty() || selection.size() > maxRoots
                                                                || !canRepresent(directory))
        return std::unexpected(PackedPlanError::InvalidSelection);
    PackedDownloadPlan plan;
    plan.command = "LC_ALL=C tar -C " + quote(directory);
    plan.command += codec == PackedCodec::TarGzip ? " -czf - --" : " -cf - --";
    std::unordered_set<std::string_view> seen;
    plan.roots.reserve(selection.size());
    for (const auto &entry : selection)
    {
        if (entry.type != EntryType::Directory && entry.type != EntryType::RegularFile)
            return std::unexpected(PackedPlanError::UnsupportedEntry);
        const auto path = joinRemotePath(directory, entry.name);
        if (!path || *path != entry.remotePath || !canRepresent(entry.name) || !seen.insert(entry.name).second)
            return std::unexpected(PackedPlanError::InvalidSelection);
        plan.command += ' ';
        plan.command += quote("./" + entry.name);
        if (plan.command.size() > maxCommand)
            return std::unexpected(PackedPlanError::RequestTooLong);
        plan.roots.push_back({.name = entry.name, .directory = entry.type == EntryType::Directory});
    }
    return plan;
}
} // namespace ztermy::sftp
