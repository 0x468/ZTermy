#include "domain/terminal/SemanticTerminalObserver.h"

#include <chrono>
#include <utility>

namespace ztermy::terminal
{

SemanticTerminalObserver::SemanticTerminalObserver(CommandBlockSessionContext context, std::string expectedNonce,
                                                   CommandBlockStoreLimits storeLimits,
                                                   ShellIntegrationDecoderLimits decoderLimits, Clock clock)
    : m_expectedNonce(std::move(expectedNonce)),
      m_clock(std::move(clock)),
      m_decoder(m_expectedNonce, decoderLimits),
      m_store(storeLimits),
      m_assembler(m_store, std::move(context))
{
    if (!m_clock)
    {
        m_clock = &SemanticTerminalObserver::currentUtcMs;
    }
}

void SemanticTerminalObserver::append(const std::span<const std::byte> bytes) noexcept
{
    if (bytes.empty())
    {
        return;
    }
    try
    {
        std::scoped_lock lock(m_mutex);
        if (m_finished)
        {
            return;
        }
        const std::vector<ShellIntegrationEvent> events = m_decoder.append(bytes);
        for (const auto &event : events)
        {
            switch (event.type)
            {
                case ShellIntegrationEventType::promptStart:
                    m_pendingPrompt = event.protocol;
                    m_promptInputMarked = false;
                    break;
                case ShellIntegrationEventType::commandStart:
                    m_promptInputMarked =
                        m_pendingPrompt != ShellIntegrationProtocol::none && m_pendingPrompt == event.protocol;
                    if (m_promptInputMarked)
                    {
                        ++m_promptInputGeneration;
                        m_promptInputObservedAt = std::chrono::steady_clock::now();
                    }
                    m_pendingPrompt = ShellIntegrationProtocol::none;
                    break;
                case ShellIntegrationEventType::commandExecuted:
                case ShellIntegrationEventType::commandFinished:
                case ShellIntegrationEventType::decoderError:
                    m_pendingPrompt = ShellIntegrationProtocol::none;
                    m_promptInputMarked = false;
                    break;
                default:
                    break;
            }
        }
        record(m_assembler.observe(events, m_clock()));
    }
    catch (...)
    {
        std::scoped_lock lock(m_mutex);
        m_internalFailure = true;
    }
}

void SemanticTerminalObserver::observeFallbackCommand(std::string command) noexcept
{
    try
    {
        std::scoped_lock lock(m_mutex);
        if (!m_finished)
        {
            m_pendingPrompt = ShellIntegrationProtocol::none;
            m_promptInputMarked = false;
            m_assembler.observeFallbackCommand(std::move(command));
        }
    }
    catch (...)
    {
        std::scoped_lock lock(m_mutex);
        m_internalFailure = true;
    }
}

void SemanticTerminalObserver::finish(const CommandCompletionReason reason) noexcept
{
    try
    {
        std::scoped_lock lock(m_mutex);
        if (m_finished)
        {
            return;
        }
        const std::int64_t now = m_clock();
        const std::vector<ShellIntegrationEvent> trailing = m_decoder.finish();
        record(m_assembler.observe(trailing, now));
        record(m_assembler.finishActive(reason, now));
        m_finished = true;
    }
    catch (...)
    {
        std::scoped_lock lock(m_mutex);
        m_internalFailure = true;
        m_finished = true;
    }
}

bool SemanticTerminalObserver::promptInputMarked() const
{
    return promptInputGeneration() != 0;
}

std::uint64_t SemanticTerminalObserver::promptInputGeneration() const
{
    return promptInputMarker().generation;
}

TerminalPromptInputMarker SemanticTerminalObserver::promptInputMarker() const
{
    const std::scoped_lock lock(m_mutex);
    if (!m_promptInputMarked || m_finished || m_internalFailure)
        return {};
    return {.generation = m_promptInputGeneration, .observedAt = m_promptInputObservedAt};
}

SemanticTerminalSnapshot SemanticTerminalObserver::snapshot() const
{
    std::scoped_lock lock(m_mutex);
    const auto &blocks = m_store.blocks();
    return SemanticTerminalSnapshot{
        .commandBlocks = std::vector<CommandBlock>(blocks.begin(), blocks.end()),
        .lastStoreError = m_lastStoreError,
        .rawStreamOffset = m_decoder.rawStreamOffset(),
        .outputStreamOffset = m_decoder.outputStreamOffset(),
        .richCapabilityClaimed = m_assembler.richCapabilityClaimed(),
        .internalFailure = m_internalFailure,
        .finished = m_finished,
    };
}

std::expected<CommandOutputArtifactPage, CommandOutputArtifactError>
SemanticTerminalObserver::readCommandOutput(const CommandBlockId id, const std::uint64_t afterCursor,
                                            const std::size_t maximumBytes) const
{
    std::scoped_lock lock(m_mutex);
    return m_store.readOutputArtifact(id, afterCursor, maximumBytes);
}

const std::string &SemanticTerminalObserver::expectedNonce() const noexcept
{
    return m_expectedNonce;
}

std::int64_t SemanticTerminalObserver::currentUtcMs() noexcept
{
    return std::chrono::duration_cast<std::chrono::milliseconds>(std::chrono::system_clock::now().time_since_epoch())
        .count();
}

void SemanticTerminalObserver::record(std::expected<void, CommandBlockStoreError> result) noexcept
{
    if (!result)
    {
        m_lastStoreError = result.error();
    }
}

} // namespace ztermy::terminal
