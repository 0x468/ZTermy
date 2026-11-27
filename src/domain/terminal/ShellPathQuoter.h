#pragma once

#include <cstdint>
#include <optional>
#include <span>
#include <string>
#include <string_view>

namespace ztermy::terminal
{

enum class ShellDialect : std::uint8_t
{
    PowerShell,
    Posix,
    Cmd,
};

[[nodiscard]] std::string quoteShellPath(std::string_view path, ShellDialect dialect);
[[nodiscard]] std::string quoteShellPaths(std::span<const std::string> paths, ShellDialect dialect);
[[nodiscard]] std::optional<std::string> quoteRemoteUnixPathForPaste(std::string_view path);

} // namespace ztermy::terminal
