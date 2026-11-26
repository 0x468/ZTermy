#pragma once

#include <cstdint>
#include <expected>
#include <filesystem>
#include <span>
#include <stop_token>
#include <string_view>

namespace ztermy::sftp
{
enum class ExtractError : std::uint8_t
{
    Cancelled,
    InvalidSelection,
    InvalidArchive,
    UnsupportedMember,
    UnsafePath,
    LimitExceeded,
    DestinationExists,
    LocalIo,
    RemoteIo,
};

using ExtractResult = std::expected<void, ExtractError>;

class ArchiveSink
{
public:
    virtual ~ArchiveSink() = default;
    [[nodiscard]] virtual ExtractResult begin(std::string_view path, bool directory) = 0;
    [[nodiscard]] virtual ExtractResult write(std::span<const char> bytes) = 0;
    [[nodiscard]] virtual ExtractResult finishFile() = 0;
};

// Reads member bytes without interpreting their names as local paths.
[[nodiscard]] ExtractResult readArchive(const std::filesystem::path &source, ArchiveSink &sink,
                                        const std::stop_token &token, std::uint64_t expandedLimit);
} // namespace ztermy::sftp
