#pragma once

class QString;

namespace ztermy::platform
{
// Apply attachment policy to a local copy of a remote document before handing it
// to the Windows shell. Call prepare on a background worker.
[[nodiscard]] bool prepareExternalDocument(const QString &localPath);
[[nodiscard]] bool openExternalDocument(const QString &localPath, bool chooseApplication);
} // namespace ztermy::platform
