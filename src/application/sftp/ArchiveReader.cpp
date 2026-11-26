#include "ArchiveReader.h"

#include <archive.h>
#include <archive_entry.h>

#include <array>
#include <memory>
#include <optional>
#include <string>
#include <unordered_map>
#include <utility>

namespace ztermy::sftp
{
namespace
{
constexpr std::size_t entryLimit = 20'000;
constexpr std::size_t pathLimit = 4'096;
constexpr std::size_t depthLimit = 64;
constexpr std::size_t chunkSize = std::size_t{64} * 1024;

std::optional<std::string> memberPath(std::string_view name)
{
    if (name.empty() || name.size() > pathLimit || name.front() == '/'
        || name.find_first_of("\\:") != std::string_view::npos)
        return std::nullopt;
    std::string path;
    std::size_t depth = 0;
    while (!name.empty())
    {
        const auto separator = name.find('/');
        const auto part = name.substr(0, separator);
        if (part == "..")
            return std::nullopt;
        if (!part.empty() && part != ".")
        {
            if (++depth > depthLimit)
                return std::nullopt;
            if (!path.empty())
                path.push_back('/');
            path.append(part);
        }
        if (separator == std::string_view::npos)
            break;
        name.remove_prefix(separator + 1);
    }
    return path;
}

enum class Kind : std::uint8_t
{
    ImplicitDirectory,
    Directory,
    File
};

struct MemberTree
{
    std::unordered_map<std::string, Kind> paths;

    ExtractResult admit(const std::string &path, const Kind kind, ArchiveSink &sink)
    {
        for (auto slash = path.find('/'); slash != std::string::npos; slash = path.find('/', slash + 1))
        {
            const auto [it, inserted] = paths.try_emplace(path.substr(0, slash), Kind::ImplicitDirectory);
            if (it->second == Kind::File)
                return std::unexpected(ExtractError::UnsafePath);
            if (paths.size() > entryLimit)
                return std::unexpected(ExtractError::LimitExceeded);
            if (inserted)
                if (const auto result = sink.begin(it->first, true); !result)
                    return result;
        }
        const auto [it, inserted] = paths.try_emplace(path, kind);
        if (!inserted)
        {
            if (it->second != Kind::ImplicitDirectory || kind != Kind::Directory)
                return std::unexpected(ExtractError::UnsafePath);
            it->second = Kind::Directory;
            return {};
        }
        if (paths.size() > entryLimit)
            return std::unexpected(ExtractError::LimitExceeded);
        return sink.begin(path, kind == Kind::Directory);
    }
};
} // namespace

ExtractResult readArchive(const std::filesystem::path &source, ArchiveSink &sink, const std::stop_token &token,
                          const std::uint64_t expandedLimit)
{
    if (token.stop_requested())
        return std::unexpected(ExtractError::Cancelled);
    std::unique_ptr<archive, decltype(&archive_read_free)> input(archive_read_new(), archive_read_free);
    if (!input || archive_read_support_filter_gzip(input.get()) != ARCHIVE_OK
        || archive_read_support_format_tar(input.get()) != ARCHIVE_OK
        || archive_read_support_format_zip_seekable(input.get()) != ARCHIVE_OK
        || archive_read_open_filename_w(input.get(), source.c_str(), chunkSize) != ARCHIVE_OK)
        return std::unexpected(ExtractError::InvalidArchive);

    std::size_t entries = 0;
    std::uint64_t total = 0;
    MemberTree tree;
    std::array<char, chunkSize> bytes{};
    archive_entry *entry = nullptr;
    for (;;)
    {
        if (token.stop_requested())
            return std::unexpected(ExtractError::Cancelled);
        const auto status = archive_read_next_header(input.get(), &entry);
        if (status == ARCHIVE_EOF)
            break;
        if (status != ARCHIVE_OK)
            return std::unexpected(ExtractError::InvalidArchive);
        if (++entries > entryLimit)
            return std::unexpected(ExtractError::LimitExceeded);
        const auto type = archive_entry_filetype(entry);
        if ((type != AE_IFREG && type != AE_IFDIR) || archive_entry_hardlink(entry) || archive_entry_symlink(entry)
            || archive_entry_is_encrypted(entry))
            return std::unexpected(ExtractError::UnsupportedMember);
        const auto kind = type == AE_IFDIR ? Kind::Directory : Kind::File;
        const auto *raw = archive_entry_pathname_utf8(entry);
        const auto path = raw ? memberPath(raw) : std::nullopt;
        if (!path || (path->empty() && kind == Kind::File))
            return std::unexpected(ExtractError::UnsafePath);
        const auto declared = archive_entry_size(entry);
        if (!archive_entry_size_is_set(entry) || declared < 0 || (kind == Kind::Directory && declared != 0))
            return std::unexpected(ExtractError::InvalidArchive);
        const auto size = static_cast<std::uint64_t>(declared);
        if (size > expandedLimit - total)
            return std::unexpected(ExtractError::LimitExceeded);
        if (!path->empty())
            if (const auto result = tree.admit(*path, kind, sink); !result)
                return result;
        if (kind == Kind::Directory)
            continue;
        auto remaining = size;
        for (;;)
        {
            if (token.stop_requested())
                return std::unexpected(ExtractError::Cancelled);
            const auto count = archive_read_data(input.get(), bytes.data(), bytes.size());
            if (count < 0 || std::cmp_greater(count, remaining))
                return std::unexpected(ExtractError::InvalidArchive);
            if (count == 0)
                break;
            const auto length = static_cast<std::size_t>(count);
            if (const auto result = sink.write(std::span<const char>(bytes).first(length)); !result)
                return result;
            remaining -= length;
        }
        if (remaining != 0)
            return std::unexpected(ExtractError::InvalidArchive);
        if (const auto result = sink.finishFile(); !result)
            return result;
        total += size;
    }
    if (archive_read_close(input.get()) != ARCHIVE_OK)
        return std::unexpected(ExtractError::InvalidArchive);
    return {};
}
} // namespace ztermy::sftp
