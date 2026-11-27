import QtQuick
import QtTest
import Ztermy

TestCase {
    id: fixture

    name: "SftpLocalListView"
    width: 710
    height: 480
    visible: true
    when: windowShown

    QtObject {
        id: browser
        property string path: "C:/test"
        property string error: ""
        property bool busy: false
        property bool canGoBack: false
        property bool canGoForward: false
        property var places: null
        property string lastNavigation: ""
        property var entries: [
            { name: "folder", path: "C:/test/folder", directory: true, size: 0, modifiedUtcMs: 1672531200000 },
            { name: "a.log", path: "C:/test/a.log", directory: false, size: 32, modifiedUtcMs: 1704067200000 },
            { name: "b.txt", path: "C:/test/b.txt", directory: false, size: 4, modifiedUtcMs: 1735689600000 },
            { name: "z.zip", path: "C:/test/z.zip", directory: false, size: 12, modifiedUtcMs: 1672531200000 }
        ]

        function navigate(target) {
            lastNavigation = target;
        }

        function toggleCurrentBookmark() {
            places.bookmarkedPaths = places.bookmarkedPaths.includes(path) ? [] : [path];
        }
    }

    QtObject {
        id: localPlaces
        property var bookmarkedPaths: []
        property var recentPaths: ["C:/test/previous"]
    }

    LocalFilesPane {
        id: pane

        width: 680
        height: parent.height
        fileBrowser: browser
    }

    function init() {
        pane.width = 680;
        pane.sortColumn = "name";
        pane.sortAscending = true;
        pane.directoriesFirst = true;
        pane.selection = new Set();
        pane.selectionAnchor = "";
    }

    function names() {
        return pane.entries.map(entry => entry.name);
    }

    function test_localBookmarksAndRecentsAreAccessibleInNarrowPane() {
        pane.width = 360;
        const bookmark = findChild(pane, "sftpWorkspaceLocalBookmark");
        const recent = findChild(pane, "sftpWorkspaceLocalRecent");
        const bookmarksMenu = findChild(pane, "sftpWorkspaceLocalBookmarksMenu");
        const recentMenu = findChild(pane, "sftpWorkspaceLocalRecentMenu");
        verify(!bookmark.visible);
        browser.places = localPlaces;
        try {
            tryVerify(() => bookmark.visible && bookmark.enabled && bookmark.x > 0 && recent.x > bookmark.x && recent.mapToItem(pane, recent.width, 0).x <= pane.width);
            mouseClick(bookmark);
            compare(localPlaces.bookmarkedPaths, ["C:/test"]);
            mouseClick(bookmark);
            tryCompare(bookmarksMenu, "opened", true);
            compare(bookmarksMenu.itemAt(2).text, "C:/test");
            bookmarksMenu.itemAt(0).triggered();
            compare(localPlaces.bookmarkedPaths, []);
            bookmarksMenu.close();
            tryCompare(bookmarksMenu, "visible", false);
            mouseClick(recent);
            tryCompare(recentMenu, "opened", true);
            recentMenu.itemAt(0).triggered();
            compare(browser.lastNavigation, "C:/test/previous");
        } finally {
            localPlaces.bookmarkedPaths = [];
            browser.places = null;
            bookmarksMenu.close();
            recentMenu.close();
            tryCompare(recentMenu, "visible", false);
        }
    }

    function test_wideHeadersSortWithoutMovingTheSelectionAnchor() {
        const list = findChild(pane, "localFileList");
        const header = findChild(pane, "sftpLocalColumnHeading");
        const size = findChild(pane, "sftpLocalSortSize");
        verify(header.visible);
        verify(waitForPolish(pane));
        tryVerify(() => {
            const column = size.mapToItem(pane, 0, 0);
            return !!list.itemAtIndex(2) && size.width > 0 && column.x > 300 && column.y + size.height <= list.mapToItem(pane, 0, 0).y;
        });
        mouseClick(list.itemAtIndex(2), 50, 23);
        compare(pane.selectedPaths, ["C:/test/b.txt"]);
        mouseClick(size);
        tryCompare(pane, "sortColumn", "size");
        compare(names(), ["folder", "b.txt", "z.zip", "a.log"]);
        compare(pane.selectedPaths, ["C:/test/b.txt"]);
        mouseClick(size);
        tryCompare(pane, "sortAscending", false);
        compare(names(), ["folder", "a.log", "z.zip", "b.txt"]);
        tryVerify(() => list.itemAtIndex(2)?.modelData.name === "z.zip");
        mouseClick(list.itemAtIndex(2), 50, 23, Qt.LeftButton, Qt.ShiftModifier);
        compare(pane.selectedPaths, ["C:/test/z.zip", "C:/test/b.txt"]);
    }

    function test_narrowViewRetainsSortInItsMenu() {
        pane.width = 360;
        const header = findChild(pane, "sftpLocalColumnHeading");
        const viewOptions = findChild(pane, "sftpWorkspaceLocalViewOptions");
        const viewMenu = findChild(pane, "sftpWorkspaceLocalViewMenu");
        tryCompare(header, "visible", false);
        verify(waitForPolish(pane));
        tryVerify(() => viewOptions.width > 0 && viewOptions.mapToItem(pane, 0, 0).x < pane.width);
        mouseClick(viewOptions);
        tryCompare(viewMenu, "opened", true);
        findChild(viewMenu, "sftpLocalSortMenu-modified").triggered();
        tryCompare(pane, "sortColumn", "modified");
        compare(names(), ["folder", "z.zip", "a.log", "b.txt"]);
        viewMenu.close();
        tryCompare(viewMenu, "visible", false);
    }
}
