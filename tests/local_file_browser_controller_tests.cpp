#include "application/AppController.h"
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
    void navigatesOnlyCommittedDirectoriesInEachBrowser();
    void sharesLocalPlacesAndKeepsThemAcrossControllers();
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
    QFile dotfile(directory.filePath(QStringLiteral(".hidden")));
    QVERIFY(dotfile.open(QIODevice::WriteOnly));
    dotfile.close();

    ztermy::workbench::LocalFileBrowserController controller;
    controller.navigate(directory.path());
    QTRY_VERIFY_WITH_TIMEOUT(!controller.busy(), 2'000);
    QCOMPARE(controller.error(), QString{});
    QCOMPARE(controller.path(), QDir::cleanPath(directory.path()));
    QCOMPARE(controller.entries().size(), 3);
    QCOMPARE(controller.entries().front().toMap().value(QStringLiteral("name")).toString(), QStringLiteral("folder"));
    QVERIFY(controller.entries().front().toMap().value(QStringLiteral("directory")).toBool());
    QVERIFY(controller.entries().at(1).toMap().value(QStringLiteral("hidden")).toBool());
}

void LocalFileBrowserControllerTests::reportsUnavailableDirectories()
{
    ztermy::workbench::LocalFileBrowserController controller;
    controller.navigate(QStringLiteral("Z:/ztermy-path-that-does-not-exist"));
    QTRY_VERIFY(!controller.busy());
    QVERIFY(!controller.error().isEmpty());
}

void LocalFileBrowserControllerTests::navigatesOnlyCommittedDirectoriesInEachBrowser()
{
    QTemporaryDir fixture;
    QVERIFY(fixture.isValid());
    QVERIFY(QDir(fixture.path()).mkpath(QStringLiteral("a")));
    QVERIFY(QDir(fixture.path()).mkpath(QStringLiteral("b")));
    const auto a = fixture.filePath(QStringLiteral("a"));
    const auto b = fixture.filePath(QStringLiteral("b"));
    using ztermy::workbench::LocalFileBrowserController;
    LocalFileBrowserController left, right;
    left.navigate(a);
    right.navigate(b);
    QTRY_COMPARE(left.path(), a);
    QTRY_COMPARE(right.path(), b);
    left.navigate(QStringLiteral("../b"));
    QTRY_COMPARE(left.path(), b);
    QVERIFY(left.canGoBack());
    left.refresh();
    QTRY_VERIFY(!left.busy());
    left.goBack();
    QTRY_COMPARE(left.path(), a);
    QVERIFY(left.canGoForward());
    left.navigate(fixture.filePath(QStringLiteral("missing")));
    QTRY_VERIFY(!left.busy());
    QVERIFY(!left.error().isEmpty());
    QCOMPARE(left.path(), a);
    QVERIFY(left.canGoForward());
    left.goForward();
    QTRY_COMPARE(left.path(), b);
    QVERIFY(!left.canGoForward());
    left.navigateUp();
    QTRY_COMPARE(left.path(), fixture.path());
    QCOMPARE(right.path(), b);
    QVERIFY(!right.canGoForward());
}

void LocalFileBrowserControllerTests::sharesLocalPlacesAndKeepsThemAcrossControllers()
{
    QTemporaryDir fixture;
    QVERIFY(fixture.isValid());
    const auto first = fixture.filePath(QStringLiteral("常用目录"));
    const auto second = fixture.filePath(QStringLiteral("directory two"));
    QVERIFY(QDir().mkpath(first));
    QVERIFY(QDir().mkpath(second));
    const auto profiles = fixture.filePath(QStringLiteral("hosts.json"));
    using ztermy::workbench::LocalFileBrowserController;
    {
        ztermy::AppController app(profiles);
        QObject owner;
        auto *left = qobject_cast<LocalFileBrowserController *>(app.createSftpLocalPane(&owner));
        QVERIFY(left && left->places());
        left->navigate(first);
        QTRY_COMPARE(left->path(), first);
        left->toggleCurrentBookmark();
        auto *right = qobject_cast<LocalFileBrowserController *>(app.createSftpLocalPane(&owner));
        QVERIFY(right);
        QCOMPARE(left->places(), right->places());
        QCOMPARE(right->places()->bookmarkedPaths(), QStringList{first});
        right->navigate(second);
        QTRY_COMPARE(right->path(), second);
        QCOMPARE(left->places()->recentPaths(), (QStringList{second, first}));
        left->refresh();
        QTRY_VERIFY(!left->busy());
        left->navigate(fixture.filePath(QStringLiteral("missing")));
        QTRY_VERIFY(!left->busy());
        QVERIFY(!left->error().isEmpty());
        QCOMPARE(left->places()->recentPaths(), (QStringList{second, first}));
        QCOMPARE(right->path(), second);
    }
    {
        ztermy::AppController app(profiles);
        QObject owner;
        auto *pane = qobject_cast<LocalFileBrowserController *>(app.createSftpLocalPane(&owner));
        QVERIFY(pane && pane->places());
        QCOMPARE(pane->places()->bookmarkedPaths(), QStringList{first});
        QCOMPARE(pane->places()->recentPaths(), (QStringList{second, first}));
        pane->navigate(first);
        QTRY_COMPARE(pane->path(), first);
        pane->toggleCurrentBookmark();
        QVERIFY(pane->places()->bookmarkedPaths().isEmpty());
    }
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
    QTRY_COMPARE(browser.path(), origin);
    const auto id = browser.beginExtraction(inputPath, QStringLiteral("unpacked"));
    QVERIFY(id != 0);
    QCOMPARE(browser.beginExtraction(inputPath, QStringLiteral("another")), quint64{0});
    browser.navigate(other);
    QTRY_COMPARE(extracted.size(), 1);
    QCOMPARE(extracted.front().at(0).toULongLong(), id);
    QCOMPARE(extracted.takeFirst().at(1).toString(), QString{});
    QTRY_COMPARE(browser.path(), other);
    QVERIFY(!QFileInfo::exists(QDir(other).filePath(QStringLiteral("unpacked"))));
    QFile result(QDir(origin).filePath(QStringLiteral("unpacked/dir/note.txt")));
    QVERIFY(result.open(QIODevice::ReadOnly));
    QCOMPARE(result.readAll(), QByteArray("abc"));
    result.close();

    QCOMPARE(browser.beginExtraction(inputPath, QStringLiteral("elsewhere")), quint64{0});
    browser.navigate(origin);
    QTRY_COMPARE(browser.path(), origin);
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
    QTRY_COMPARE(browser.path(), other);
    QVERIFY(!browser.createEntry(origin, QStringLiteral("stale.txt"), false));
    QVERIFY(QFile::exists(renamed));
    QVERIFY(!QFile::exists(newFile));
    QVERIFY(original.open(QIODevice::ReadOnly));
    QCOMPARE(original.readAll(), QByteArray("do not overwrite"));
}

QTEST_GUILESS_MAIN(LocalFileBrowserControllerTests)

#include "local_file_browser_controller_tests.moc"
