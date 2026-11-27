#include "application/workbench/LocalFileBrowserController.h"

#include <QFile>
#include <QTemporaryDir>
#include <QtTest>

class LocalFileBrowserControllerTests final : public QObject
{
    Q_OBJECT

private slots:
    void listsDirectoriesAndFilesWithoutBlocking();
    void reportsUnavailableDirectories();
    void extractsIntoTheOriginFolderWithoutReplacing();
    void editsOnlyDirectChildrenWithoutReplacingExistingFiles();
};

void LocalFileBrowserControllerTests::listsDirectoriesAndFilesWithoutBlocking()
{
    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    QVERIFY(QDir().mkpath(directory.filePath(QStringLiteral("folder"))));
    QFile file(directory.filePath(QStringLiteral("notes.txt")));
    QVERIFY(file.open(QIODevice::WriteOnly));
    QCOMPARE(file.write("ztermy"), qint64{6});
    file.close();

    ztermy::workbench::LocalFileBrowserController controller;
    controller.navigate(directory.path());
    QTRY_VERIFY_WITH_TIMEOUT(!controller.busy(), 2'000);
    QCOMPARE(controller.error(), QString{});
    QCOMPARE(controller.path(), QDir::cleanPath(directory.path()));
    QCOMPARE(controller.entries().size(), 2);
    QCOMPARE(controller.entries().front().toMap().value(QStringLiteral("name")).toString(), QStringLiteral("folder"));
    QVERIFY(controller.entries().front().toMap().value(QStringLiteral("directory")).toBool());
}

void LocalFileBrowserControllerTests::reportsUnavailableDirectories()
{
    ztermy::workbench::LocalFileBrowserController controller;
    controller.navigate(QStringLiteral("Z:/ztermy-path-that-does-not-exist"));
    QVERIFY(!controller.error().isEmpty());
}

void LocalFileBrowserControllerTests::extractsIntoTheOriginFolderWithoutReplacing()
{
    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    const auto origin = directory.filePath(QStringLiteral("origin"));
    const auto other = directory.filePath(QStringLiteral("other"));
    QVERIFY(QDir().mkpath(origin));
    QVERIFY(QDir().mkpath(other));
    const auto inputPath = QDir(origin).filePath(QStringLiteral("fixture.zip"));
    QFile archive(inputPath);
    const auto zip =
        QByteArray::fromHex("504b030414000000000000002100c241243503000000030000000c0000006469722f6e6f74652e747874616263"
                            "504b0102140014000000000000002100c241243503000000030000000c00000000000000000000008001000000"
                            "006469722f6e6f74652e747874504b050600000000010001003a0000002d0000000000");
    QVERIFY(archive.open(QIODevice::WriteOnly));
    QCOMPARE(archive.write(zip), zip.size());
    archive.close();

    using ztermy::workbench::LocalFileBrowserController;
    LocalFileBrowserController browser;
    QSignalSpy extracted(&browser, &LocalFileBrowserController::archiveFinished);
    browser.navigate(origin);
    const auto id = browser.beginExtraction(inputPath, QStringLiteral("unpacked"));
    QVERIFY(id != 0);
    QCOMPARE(browser.beginExtraction(inputPath, QStringLiteral("another")), quint64{0});
    browser.navigate(other);
    QTRY_COMPARE(extracted.size(), 1);
    QCOMPARE(extracted.front().at(0).toULongLong(), id);
    QCOMPARE(extracted.takeFirst().at(1).toString(), QString{});
    QCOMPARE(browser.path(), other);
    QVERIFY(!QFileInfo::exists(QDir(other).filePath(QStringLiteral("unpacked"))));
    QFile result(QDir(origin).filePath(QStringLiteral("unpacked/dir/note.txt")));
    QVERIFY(result.open(QIODevice::ReadOnly));
    QCOMPARE(result.readAll(), QByteArray("abc"));
    result.close();

    QCOMPARE(browser.beginExtraction(inputPath, QStringLiteral("elsewhere")), quint64{0});
    browser.navigate(origin);
    const auto conflict = browser.beginExtraction(inputPath, QStringLiteral("unpacked"));
    QVERIFY(conflict != 0);
    QTRY_COMPARE(extracted.size(), 1);
    QCOMPARE(extracted.front().at(0).toULongLong(), conflict);
    QCOMPARE(extracted.takeFirst().at(1).toString(), QStringLiteral("exists"));
    QVERIFY(QDir(origin).entryList({QStringLiteral(".ztermy-extract-*")}, QDir::Dirs | QDir::Hidden).isEmpty());
    QVERIFY(result.open(QIODevice::ReadOnly));
    QCOMPARE(result.readAll(), QByteArray("abc"));
}

void LocalFileBrowserControllerTests::editsOnlyDirectChildrenWithoutReplacingExistingFiles()
{
    QTemporaryDir fixture;
    QVERIFY(fixture.isValid());
    const auto origin = fixture.filePath(QStringLiteral("origin"));
    const auto other = fixture.filePath(QStringLiteral("other"));
    QVERIFY(QDir().mkpath(origin));
    QVERIFY(QDir().mkpath(other));
    const auto oldName = QDir(origin).filePath(QStringLiteral("occupied.txt"));
    QFile original(oldName);
    QVERIFY(original.open(QIODevice::WriteOnly));
    QCOMPARE(original.write("do not overwrite"), qint64{16});
    original.close();

    ztermy::workbench::LocalFileBrowserController browser;
    browser.navigate(origin);
    QTRY_VERIFY(!browser.busy());
    QSignalSpy done(&browser, &ztermy::workbench::LocalFileBrowserController::mutationFinished);
    QVERIFY(browser.createEntry(origin, QStringLiteral("Folder"), true));
    QTRY_COMPARE(done.size(), 1);
    QVERIFY(done.takeFirst().at(1).toString().isEmpty());
    QVERIFY(QDir(QDir(origin).filePath(QStringLiteral("Folder"))).exists());
    QTRY_VERIFY(!browser.busy());
    QVERIFY(browser.createEntry(origin, QStringLiteral("NUL.txt"), false));
    QTRY_COMPARE(done.size(), 1);
    QCOMPARE(done.takeFirst().at(1).toString(), QStringLiteral("invalid-name"));
    QTRY_VERIFY(!browser.busy());
    QVERIFY(browser.createEntry(origin, QStringLiteral("occupied.txt"), false));
    QTRY_COMPARE(done.size(), 1);
    QCOMPARE(done.takeFirst().at(1).toString(), QStringLiteral("exists"));
    QTRY_VERIFY(!browser.busy());
    QVERIFY(browser.createEntry(origin, QStringLiteral("中文.txt"), false));
    QTRY_COMPARE(done.size(), 1);
    QVERIFY(done.takeFirst().at(1).toString().isEmpty());
    QTRY_VERIFY(!browser.busy());
    const auto newFile = QDir(origin).filePath(QStringLiteral("中文.txt"));
    const auto renamed = QDir(origin).filePath(QStringLiteral("renamed.txt"));
    QVERIFY(browser.renameEntry(origin, newFile, QStringLiteral("occupied.txt")));
    QTRY_COMPARE(done.size(), 1);
    QCOMPARE(done.takeFirst().at(1).toString(), QStringLiteral("exists"));
    QVERIFY(QFile::exists(newFile));
    QTRY_VERIFY(!browser.busy());
    QVERIFY(!browser.trashEntries(origin, {QDir(other).filePath(QStringLiteral("outside.txt"))}));
    QVERIFY(!browser.trashEntries(origin, {QDir(origin).filePath(QStringLiteral("Folder/../../other"))}));
    QVERIFY(browser.renameEntry(origin, newFile, QStringLiteral("renamed.txt")));
    browser.navigate(other);
    QTRY_COMPARE(done.size(), 1);
    QCOMPARE(done.front().at(0).toString(), origin);
    QVERIFY(done.front().at(1).toString().isEmpty());
    QCOMPARE(browser.path(), other);
    QVERIFY(!browser.createEntry(origin, QStringLiteral("stale.txt"), false));
    QVERIFY(QFile::exists(renamed));
    QVERIFY(!QFile::exists(newFile));
    QVERIFY(original.open(QIODevice::ReadOnly));
    QCOMPARE(original.readAll(), QByteArray("do not overwrite"));
}

QTEST_GUILESS_MAIN(LocalFileBrowserControllerTests)

#include "local_file_browser_controller_tests.moc"
