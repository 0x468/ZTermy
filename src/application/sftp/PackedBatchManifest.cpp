#include "PackedBatchManifest.h"

#include <algorithm>

namespace ztermy::sftp
{
PackedBatchManifest::PackedBatchManifest(ArchiveSink &sink, const TransferBatch &batch) : m_sink(sink)
{
    for (const auto &entry : batch.entries)
        m_entries.emplace(entry.relativePath, Entry{.kind = entry.kind, .bytes = entry.totalBytes});
}

ExtractResult PackedBatchManifest::begin(std::string_view path, const bool directory)
{
    const auto found = m_entries.find(path);
    if (found == m_entries.end())
        return std::unexpected(ExtractError::UnsafePath);
    const auto kind = directory ? TransferPlanEntryKind::Directory : TransferPlanEntryKind::RegularFile;
    Entry &entry = found->second;
    if (entry.accepted || entry.kind != kind || m_open)
        return std::unexpected(ExtractError::InvalidArchive);
    if (const auto result = m_sink.begin(path, directory); !result)
        return result;
    if (directory)
        entry.accepted = true;
    else
    {
        m_open = &entry;
        m_remaining = entry.bytes;
    }
    return {};
}

ExtractResult PackedBatchManifest::write(std::span<const char> bytes)
{
    if (!m_open || bytes.size() > m_remaining)
        return std::unexpected(ExtractError::InvalidArchive);
    if (const auto result = m_sink.write(bytes); !result)
        return result;
    m_remaining -= bytes.size();
    return {};
}

ExtractResult PackedBatchManifest::finishFile()
{
    if (!m_open || m_remaining != 0)
        return std::unexpected(ExtractError::InvalidArchive);
    if (const auto result = m_sink.finishFile(); !result)
        return result;
    m_open->accepted = true;
    m_open = nullptr;
    return {};
}

bool PackedBatchManifest::complete() const noexcept
{
    return !m_open && std::ranges::all_of(m_entries, [](const auto &row) {
        return row.second.accepted;
    });
}
} // namespace ztermy::sftp
