#include "infrastructure/sftp/TransferRecoveryStore.h"

#include <QFile>
#include <QJsonArray>
#include <QJsonDocument>
#include <QJsonObject>
#include <QSaveFile>

#include <cstdint>
#include <optional>
#include <string>
#include <utility>

namespace ztermy::sftp
{
namespace
{

constexpr int formatVersion = 4;
constexpr qsizetype maximumDocumentBytes = qsizetype{1024} * 1024;
constexpr qsizetype maximumRecoveredTasks = 100;

[[nodiscard]] QString qString(const std::string &value)
{
    return QString::fromUtf8(value.data(), static_cast<qsizetype>(value.size()));
}

[[nodiscard]] std::string utf8String(const QString &value)
{
    const QByteArray bytes = value.toUtf8();
    return {bytes.constData(), static_cast<std::size_t>(bytes.size())};
}

[[nodiscard]] bool boundedString(const QString &value, const qsizetype maximumBytes, const bool allowEmpty = false)
{
    const QByteArray bytes = value.toUtf8();
    return (allowEmpty || !bytes.isEmpty()) && bytes.size() <= maximumBytes && !value.contains(QChar::Null);
}

[[nodiscard]] std::optional<std::uint64_t> unsignedValue(const QJsonObject &object, const QString &key)
{
    const QJsonValue value = object.value(key);
    if (!value.isString())
    {
        return std::nullopt;
    }
    bool okay = false;
    const qulonglong parsed = value.toString().toULongLong(&okay);
    return okay ? std::optional{static_cast<std::uint64_t>(parsed)} : std::nullopt;
}

[[nodiscard]] std::optional<std::int64_t> signedValue(const QJsonObject &object, const QString &key)
{
    const QJsonValue value = object.value(key);
    if (value.isNull() || value.isUndefined())
    {
        return std::nullopt;
    }
    if (!value.isString())
    {
        return std::nullopt;
    }
    bool okay = false;
    const qlonglong parsed = value.toString().toLongLong(&okay);
    return okay ? std::optional{static_cast<std::int64_t>(parsed)} : std::nullopt;
}

[[nodiscard]] bool recoverable(const TransferTask &task)
{
    return task.status == TransferStatus::Queued || task.status == TransferStatus::Running
           || task.status == TransferStatus::Pausing || task.status == TransferStatus::Paused
           || task.status == TransferStatus::Cancelling || task.status == TransferStatus::NeedsAttention
           || (task.status == TransferStatus::Failed && task.retryable && task.errorCode == "interrupted");
}

[[nodiscard]] QJsonObject taskObject(const TransferTask &task)
{
    QJsonObject object{
        {QStringLiteral("id"), qString(task.id)},
        {QStringLiteral("endpointId"), qString(task.endpointId)},
        {QStringLiteral("displayName"), qString(task.displayName)},
        {QStringLiteral("sourcePath"), qString(task.sourcePath)},
        {QStringLiteral("destinationPath"), qString(task.destinationPath)},
        {QStringLiteral("filenameEncoding"), qString(task.filenameEncoding)},
        {QStringLiteral("direction"), QString::fromLatin1(transferDirectionToken(task.direction).data())},
        {QStringLiteral("status"),
         task.status == TransferStatus::Paused ? QStringLiteral("paused") : QStringLiteral("interrupted")},
        {QStringLiteral("totalBytes"), QString::number(task.totalBytes)},
        {QStringLiteral("transferredBytes"),
         QString::number(task.direction == TransferDirection::LocalCopy ? 0 : task.transferredBytes)},
    };
    if (task.direction == TransferDirection::RemoteCopy)
    {
        object.insert(QStringLiteral("destinationEndpointId"), qString(task.destinationEndpointId));
        object.insert(QStringLiteral("destinationFilenameEncoding"), qString(task.destinationFilenameEncoding));
    }
    object.insert(QStringLiteral("startedUtcMs"),
                  task.startedUtcMs ? QJsonValue(QString::number(*task.startedUtcMs)) : QJsonValue::Null);
    object.insert(QStringLiteral("sourceModifiedUtcSeconds"),
                  task.sourceModifiedUtcSeconds ? QJsonValue(QString::number(*task.sourceModifiedUtcSeconds))
                                                : QJsonValue::Null);
    return object;
}

[[nodiscard]] std::optional<TransferTask> parseTask(const QJsonValue &value, const int version)
{
    if (!value.isObject())
    {
        return std::nullopt;
    }
    const QJsonObject object = value.toObject();
    const QString id = object.value(QStringLiteral("id")).toString();
    const QString endpointId = object.value(QStringLiteral("endpointId")).toString();
    const QString displayName = object.value(QStringLiteral("displayName")).toString();
    const QString sourcePath = object.value(QStringLiteral("sourcePath")).toString();
    const QString destinationPath = object.value(QStringLiteral("destinationPath")).toString();
    const QString filenameEncoding = object.value(QStringLiteral("filenameEncoding")).toString(QStringLiteral("utf-8"));
    const QString direction = object.value(QStringLiteral("direction")).toString();
    const bool remoteCopy = direction == QStringLiteral("remote-copy");
    const bool localCopy = direction == QStringLiteral("local-copy");
    const QString destinationEndpoint = object.value(QStringLiteral("destinationEndpointId")).toString();
    const QString destinationEncoding =
        object.value(QStringLiteral("destinationFilenameEncoding")).toString(QStringLiteral("utf-8"));
    const auto totalBytes = unsignedValue(object, QStringLiteral("totalBytes"));
    const auto transferredBytes = unsignedValue(object, QStringLiteral("transferredBytes"));
    if (!boundedString(id, 128) || (localCopy ? !endpointId.isEmpty() : !boundedString(endpointId, 128))
        || !boundedString(displayName, 512) || !boundedString(sourcePath, 4096) || !boundedString(destinationPath, 4096)
        || (filenameEncoding != QStringLiteral("utf-8") && filenameEncoding != QStringLiteral("gb18030"))
        || (direction != QStringLiteral("download") && direction != QStringLiteral("upload") && !remoteCopy
            && !localCopy)
        || (remoteCopy && (version < 3 || !boundedString(destinationEndpoint, 128)))
        || (localCopy && (version < 4 || !destinationEndpoint.isEmpty())) || !totalBytes || !transferredBytes
        || (*totalBytes != 0 && *transferredBytes > *totalBytes))
    {
        return std::nullopt;
    }

    const QString status = object.value(QStringLiteral("status")).toString(QStringLiteral("interrupted"));
    if (status != QStringLiteral("interrupted") && status != QStringLiteral("paused"))
    {
        return std::nullopt;
    }
    TransferTask task{
        .id = utf8String(id),
        .endpointId = utf8String(endpointId),
        .displayName = utf8String(displayName),
        .sourcePath = utf8String(sourcePath),
        .destinationPath = utf8String(destinationPath),
        .filenameEncoding = utf8String(filenameEncoding),
        .destinationEndpointId = remoteCopy ? utf8String(destinationEndpoint) : std::string{},
        .destinationFilenameEncoding = remoteCopy ? utf8String(destinationEncoding) : std::string{"utf-8"},
        .direction = localCopy                                 ? TransferDirection::LocalCopy
                     : remoteCopy                              ? TransferDirection::RemoteCopy
                     : direction == QStringLiteral("download") ? TransferDirection::Download
                                                               : TransferDirection::Upload,
        .status = status == QStringLiteral("paused") ? TransferStatus::Paused : TransferStatus::Failed,
        .totalBytes = *totalBytes,
        .transferredBytes = localCopy ? 0 : *transferredBytes,
        .startedUtcMs = signedValue(object, QStringLiteral("startedUtcMs")),
        .sourceModifiedUtcSeconds = signedValue(object, QStringLiteral("sourceModifiedUtcSeconds")),
        .errorCode = status == QStringLiteral("paused") ? std::string{} : std::string{"interrupted"},
        .retryable = true,
    };
    return validTransferTask(task) ? std::optional{std::move(task)} : std::nullopt;
}

} // namespace

TransferRecoveryStore::TransferRecoveryStore(QString path) : m_path(std::move(path)) {}

const QString &TransferRecoveryStore::path() const noexcept
{
    return m_path;
}

std::expected<std::vector<TransferTask>, TransferRecoveryError> TransferRecoveryStore::load() const
{
    if (m_path.isEmpty() || !QFile::exists(m_path))
    {
        return std::vector<TransferTask>{};
    }
    QFile file(m_path);
    if (!file.open(QIODevice::ReadOnly) || file.size() > maximumDocumentBytes)
    {
        return std::unexpected(TransferRecoveryError::Io);
    }
    QJsonParseError parseError;
    const QJsonDocument document = QJsonDocument::fromJson(file.readAll(), &parseError);
    if (parseError.error != QJsonParseError::NoError || !document.isObject())
    {
        return std::unexpected(TransferRecoveryError::InvalidData);
    }
    const QJsonObject root = document.object();
    const int version = root.value(QStringLiteral("version")).toInt(-1);
    if (version < 1 || version > formatVersion)
    {
        return std::unexpected(TransferRecoveryError::UnsupportedVersion);
    }
    const QJsonValue tasksValue = root.value(QStringLiteral("tasks"));
    if (!tasksValue.isArray() || tasksValue.toArray().size() > maximumRecoveredTasks)
    {
        return std::unexpected(TransferRecoveryError::InvalidData);
    }
    const QJsonArray taskValues = tasksValue.toArray();
    std::vector<TransferTask> tasks;
    tasks.reserve(static_cast<std::size_t>(taskValues.size()));
    for (const auto value : taskValues)
    {
        auto task = parseTask(value, version);
        if (!task)
        {
            return std::unexpected(TransferRecoveryError::InvalidData);
        }
        tasks.push_back(std::move(*task));
    }
    return tasks;
}

std::expected<void, TransferRecoveryError> TransferRecoveryStore::save(const std::span<const TransferTask> tasks) const
{
    if (m_path.isEmpty())
    {
        return {};
    }
    QJsonArray values;
    for (const TransferTask &task : tasks)
    {
        if (!recoverable(task))
        {
            continue;
        }
        if (values.size() >= maximumRecoveredTasks || !validTransferTask(task))
        {
            return std::unexpected(TransferRecoveryError::InvalidData);
        }
        values.append(taskObject(task));
    }
    const QJsonDocument document(
        QJsonObject{{QStringLiteral("version"), formatVersion}, {QStringLiteral("tasks"), std::move(values)}});
    QSaveFile file(m_path);
    if (!file.open(QIODevice::WriteOnly) || file.write(document.toJson(QJsonDocument::Compact)) < 0 || !file.commit())
    {
        return std::unexpected(TransferRecoveryError::Io);
    }
    return {};
}

} // namespace ztermy::sftp
