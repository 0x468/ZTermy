#pragma once

#include "ArchiveReader.h"

#include <QString>

namespace ztermy::sftp
{
[[nodiscard]] ExtractResult extractLocalArchive(const QString &source, const QString &folderName,
                                                const std::stop_token &token);
}
