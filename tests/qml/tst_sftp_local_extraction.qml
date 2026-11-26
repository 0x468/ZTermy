import QtQuick
import QtTest
import Ztermy

TestCase {
    id: fixture

    name: "SftpLocalExtraction"
    width: 720
    height: 460
    visible: true
    when: windowShown

    QtObject {
        id: browser
        property string path: "C:/fixture"
        property var entries: [
            {
                name: "example.zip",
                path: "C:/fixture/example.zip",
                directory: false,
                size: 10
            }
        ]
        property int requests: 0
        property int reloads: 0
        property string source: ""
        property string folder: ""
        signal archiveFinished(double requestId, string reason)
        function beginExtraction(path, name) {
            source = path;
            folder = name;
            ++requests;
            return 31;
        }
        function cancelArchive(id) {
        }
        function refresh() {
            ++reloads;
        }
    }

    LocalFilesPane {
        id: pane
        anchors.fill: parent
        fileBrowser: browser
    }

    function test_rightClickSubmitsAndRefreshesOnlyThisBrowser() {
        failOnWarning(/TypeError|ReferenceError|Binding loop|Unable to assign|no signal of the target matches/);
        const list = findChild(pane, "localFileList");
        verify(list);
        tryVerify(() => !!list.itemAtIndex(0));
        const row = list.itemAtIndex(0);
        mouseClick(row, 30, row.height / 2, Qt.RightButton);
        const menu = findChild(pane, "sftpWorkspaceLocalEntryMenu");
        const extract = findChild(menu, "sftpWorkspaceLocalExtractArchive");
        tryCompare(menu, "opened", true);
        verify(extract.visible && extract.enabled);
        mouseClick(extract);
        const dialog = findChild(pane, "sftpWorkspaceLocalArchiveDialog");
        tryCompare(dialog, "opened", true);
        const action = findChild(dialog.contentItem, "sftpTarCreate");
        mouseClick(action);
        compare(browser.requests, 1);
        compare(browser.source, "C:/fixture/example.zip");
        compare(browser.folder, "example");
        browser.archiveFinished(31, "");
        tryCompare(browser, "reloads", 1);
    }
}
