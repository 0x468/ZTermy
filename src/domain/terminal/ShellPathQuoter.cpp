#include "domain/terminal/ShellPathQuoter.h"

#include <algorithm>

namespace ztermy::terminal
{

std::string quoteShellPath(const std::string_view path, const ShellDialect dialect)
{
    std::string result;
    result.reserve(path.size() + 8U);
    if (dialect == ShellDialect::Cmd)
    {
        result.push_back('"');
        for (const char value : path)
        {
            if (value == '"')
            {
                result.push_back('"');
            }
            result.push_back(value);
        }
        result.push_back('"');
        return result;
    }

    result.push_back('\'');
    for (const char value : path)
    {
        if (value != '\'')
        {
            result.push_back(value);
            continue;
        }
        if (dialect == ShellDialect::PowerShell)
        {
            result.append("''");
        }
        else
        {
            result.append("'\\''");
        }
    }
    result.push_back('\'');
    return result;
}

std::string quoteShellPaths(const std::span<const std::string> paths, const ShellDialect dialect)
{
    std::string result;
    for (const std::string &path : paths)
    {
        if (!result.empty())
        {
            result.push_back(' ');
        }
        result.append(quoteShellPath(path, dialect));
    }
    return result;
}

std::optional<std::string> quoteRemoteUnixPathForPaste(const std::string_view path)
{
    if (!path.starts_with('/'))
        return std::nullopt;
    if (path.size() >= 3 && path[2] == ':' && ((path[1] >= 'A' && path[1] <= 'Z') || (path[1] >= 'a' && path[1] <= 'z'))
        && (path.size() == 3 || path[3] == '/' || path[3] == '\\'))
        return std::nullopt;
    for (std::size_t index = 0; index < path.size(); ++index)
    {
        const auto value = static_cast<unsigned char>(path[index]);
        const auto suffix = path.substr(index);
        if (value <= 0x1FU || value == 0x7FU
            || (suffix.size() >= 2 && value == 0xC2U && static_cast<unsigned char>(suffix[1]) >= 0x80U
                && static_cast<unsigned char>(suffix[1]) <= 0x9FU)
            || suffix.starts_with("\xE2\x80\xA8") || suffix.starts_with("\xE2\x80\xA9"))
            return std::nullopt;
    }

    std::string result;
    result.reserve(path.size() + 2U);
    result.push_back('\'');
    for (const char value : path)
    {
        // Outside single quotes, both POSIX shells and fish treat these
        // escapes as literal characters.
        if (value == '\'' || value == '\\')
        {
            result.append("'\\");
            result.push_back(value);
            result.push_back('\'');
        }
        else
            result.push_back(value);
    }
    result.push_back('\'');
    return result;
}

} // namespace ztermy::terminal
