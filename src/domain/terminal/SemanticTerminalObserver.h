#pragma once

#include "domain/terminal/CommandBlockAssembler.h"
#include "domain/terminal/CommandBlockStore.h"
#include "domain/terminal/ShellIntegrationDecoder.h"

#include <chrono>
#include <cstddef>
#include <cstdint>
#include <functional>
#include <mutex>
#include <optional>
#include <span>
#include <string>
#include <vector>

namespace ztermy::terminal
{

struct SemanticTerminalSnapshot final
{
    std::vector<CommandBlock> commandBlocks;
    std::optional<CommandBlockStoreError> lastStoreError;
    std::uint64_t rawStreamOffset = 0;
    std::uint64_t outputStreamOffset = 0;
    bool richCapabilityClaimed = false;
    bool internalFailure = false;
    bool finished = false;
};

struct TerminalPromptInputMarker final
{
    std::uint64_t generation = 0;
    std::chrono::steady_clock::time_point observedAt{};
};

class SemanticTerminalObserver final
{
public:
    using Clock = std::function<std::int64_t()>;

    SemanticTerminalObserver(CommandBlockSessionContext context, std::string expectedNonce,
                             CommandBlockStoreLimits storeLimits = {}, ShellIntegrationDecoderLimits decoderLimits = {},
                             Clock clock = {});

    void append(std::span<const std::byte> bytes) noexcept;
    void observeFallbackCommand(std::string command) noexcept;
    void finish(CommandCompletionReason reason = CommandCompletionReason::disconnect) noexcept;

    [[nodiscard]] SemanticTerminalSnapshot snapshot() const;
    [[nodiscard]] bool promptInputMarked() const;
    [[nodiscard]] std::uint64_t promptInputGeneration() const;
    [[nodiscard]] TerminalPromptInputMarker promptInputMarker() const;
    [[nodiscard]] std::expected<CommandOutputArtifactPage, CommandOutputArtifactError>
    readCommandOutput(CommandBlockId id, std::uint64_t afterCursor, std::size_t maximumBytes) const;
    [[nodiscard]] const std::string &expectedNonce() const noexcept;

private:
    [[nodiscard]] static std::int64_t currentUtcMs() noexcept;
    void record(std::expected<void, CommandBlockStoreError> result) noexcept;

    mutable std::mutex m_mutex;
    std::string m_expectedNonce;
    Clock m_clock;
    ShellIntegrationDecoder m_decoder;
    CommandBlockStore m_store;
    CommandBlockAssembler m_assembler;
    std::optional<CommandBlockStoreError> m_lastStoreError;
    ShellIntegrationProtocol m_pendingPrompt = ShellIntegrationProtocol::none;
    std::uint64_t m_promptInputGeneration = 0;
    std::chrono::steady_clock::time_point m_promptInputObservedAt{};
    bool m_promptInputMarked = false;
    bool m_internalFailure = false;
    bool m_finished = false;
};

} // namespace ztermy::terminal
