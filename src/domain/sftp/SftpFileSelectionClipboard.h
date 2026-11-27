#pragma once

#include <algorithm>
#include <cstdint>
#include <optional>
#include <span>
#include <string>
#include <utility>
#include <vector>

namespace ztermy::sftp
{
enum class FileClipboardOperation : std::uint8_t
{
    Copy,
    Cut,
};

struct FileClipboardSelection final
{
    std::string sourceInstance;
    std::string directory;
    std::vector<std::string> paths;
    FileClipboardOperation operation = FileClipboardOperation::Copy;
};

struct FileClipboardSnapshot final
{
    std::uint64_t version;
    FileClipboardSelection selection;
};

// Application-owned, in-memory state. Endpoint instances are opaque identities,
// not credentials. Paths are canonical with slash separators. Workers use
// copies and report which source roots actually moved.
class FileSelectionClipboard final
{
public:
    bool capture(FileClipboardSelection selection)
    {
        if (selection.sourceInstance.empty() || selection.directory.empty() || selection.paths.empty())
        {
            return false;
        }
        m_current.emplace(FileClipboardSnapshot{.version = ++m_version, .selection = std::move(selection)});
        m_pendingCut.reset();
        return true;
    }

    [[nodiscard]] std::optional<FileClipboardSnapshot> snapshot() const { return m_current; }

    [[nodiscard]] std::optional<std::uint64_t> beginCut(const std::uint64_t version)
    {
        if (!m_current || m_current->version != version || m_current->selection.operation != FileClipboardOperation::Cut
            || m_pendingCut)
        {
            return std::nullopt;
        }
        m_pendingCut = ++m_version;
        return m_pendingCut;
    }

    bool finishCut(const std::uint64_t ticket, const std::span<const std::string> movedPaths)
    {
        if (!m_current || m_pendingCut != ticket)
        {
            return false;
        }
        m_pendingCut.reset();
        auto &paths = m_current->selection.paths;
        std::erase_if(paths, [&](const std::string &path) {
            return std::ranges::any_of(movedPaths, [&](const std::string &moved) {
                return path == moved
                       || (path.size() > moved.size() && path.starts_with(moved) && path[moved.size()] == '/');
            });
        });
        if (paths.empty())
        {
            m_current.reset();
        }
        return true;
    }

private:
    std::uint64_t m_version = 0;
    std::optional<FileClipboardSnapshot> m_current;
    std::optional<std::uint64_t> m_pendingCut;
};
} // namespace ztermy::sftp
