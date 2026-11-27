#pragma once

#include "ArchiveReader.h"
#include "domain/sftp/TransferBatch.h"

#include <map>

namespace ztermy::sftp
{
// Validate the entire discovery snapshot, not just selected top-level names.
// This records only accepted members; the actual writer still stages privately.
class PackedBatchManifest final : public ArchiveSink
{
public:
    PackedBatchManifest(ArchiveSink &sink, const TransferBatch &batch);
    [[nodiscard]] ExtractResult begin(std::string_view path, bool directory) override;
    [[nodiscard]] ExtractResult write(std::span<const char> bytes) override;
    [[nodiscard]] ExtractResult finishFile() override;
    [[nodiscard]] bool complete() const noexcept;

private:
    struct Entry final
    {
        TransferPlanEntryKind kind;
        std::uint64_t bytes;
        bool accepted = false;
    };
    ArchiveSink &m_sink;
    std::map<std::string_view, Entry, std::less<>> m_entries;
    Entry *m_open = nullptr;
    std::uint64_t m_remaining = 0;
};
} // namespace ztermy::sftp
