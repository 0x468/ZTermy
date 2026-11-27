#pragma once

#include <ghostty/vt.h>
#include "domain/terminal/TerminalInput.h"

#include <cstddef>
#include <expected>
#include <span>
#include <system_error>
#include <vector>

namespace ztermy::terminal::detail
{
[[nodiscard]] GhosttyKey ghosttyKey(TerminalKey key) noexcept;
[[nodiscard]] GhosttyKeyAction ghosttyKeyAction(TerminalKeyAction action) noexcept;
[[nodiscard]] GhosttyMouseAction ghosttyMouseAction(TerminalMouseAction action) noexcept;
[[nodiscard]] GhosttyMouseButton ghosttyMouseButton(TerminalMouseButton button) noexcept;
[[nodiscard]] std::expected<std::vector<std::byte>, std::error_code>
encodeGhosttyPaste(GhosttyTerminal terminal, std::span<const std::byte> bytes, TerminalPasteTarget target);
} // namespace ztermy::terminal::detail
