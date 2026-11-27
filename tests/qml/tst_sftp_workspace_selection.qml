import QtQuick
import QtTest
import Ztermy

TestCase {
    id: fixture

    name: "SftpWorkspaceSelection"
    visible: true
    width: 640
    height: 450
    when: windowShown

    ListModel {
        id: files

        property bool canGoBack: false
        property bool canGoForward: false
        property bool directoriesFirst: true
        property bool showHidden: false
        property bool sortAscending: true
        property string sortColumn: "name"
        property string viewMode: "list"
        property string filterText: ""
        property int selectedCount: 0

        function entry(index) {
            return index >= 0 && index < count ? get(index) : {};
        }

        function visibleDirectoryPaths() {
            return Array.from({
                length: count
            }, (_, index) => get(index)).filter(item => item.entryType === "directory").map(item => item.remotePath);
        }

        function toggleExpanded(index) {
            setProperty(index, "expanded", !entry(index).expanded);
        }

        function selectedPaths() {
            const result = [];
            for (let row = 0; row < count; ++row) {
                if (get(row).selected)
                    result.push(get(row).remotePath);
            }
            return result;
        }

        function setSelected(index, selected) {
            if (entry(index).name === "..")
                return;
            setProperty(index, "selected", selected);
            selectedCount = selectedPaths().length;
        }

        function clearSelection() {
            for (let row = 1; row < count; ++row)
                setProperty(row, "selected", false);
            selectedCount = 0;
        }

        function selectRange(first, last, clear) {
            const low = Math.min(first, last);
            const high = Math.max(first, last);
            for (let row = 1; row < count; ++row) {
                if (row >= low && row <= high)
                    setProperty(row, "selected", true);
                else if (clear)
                    setProperty(row, "selected", false);
            }
            selectedCount = selectedPaths().length;
        }

        ListElement {
            name: ".."
            remotePath: "/"
            entryType: "directory"
            selected: false
            size: 0
            modifiedUtcSeconds: 0
            depth: 0
            expanded: false
            expandable: false
            loading: false
            loadError: ""
        }
        ListElement {
            name: "a"
            remotePath: "/fixture/a"
            ownerId: 0
            groupId: 42
            entryType: "file"
            selected: false
            size: 1
            modifiedUtcSeconds: 0
            depth: 0
            expanded: false
            expandable: false
            loading: false
            loadError: ""
        }
        ListElement {
            name: "b"
            remotePath: "/fixture/b"
            entryType: "directory"
            selected: false
            size: 0
            modifiedUtcSeconds: 0
            depth: 0
            expanded: false
            expandable: false
            loading: false
            loadError: ""
        }
        ListElement {
            name: "c"
            remotePath: "/fixture/c"
            entryType: "file"
            selected: false
            size: 1
            modifiedUtcSeconds: 0
            depth: 0
            expanded: false
            expandable: false
            loading: false
            loadError: ""
        }
    }

    QtObject {
        id: mockConnection
        property var directoryModel: files
        property var previewSession: null
        property string status: "Ready"
        property string path: "/fixture"
        property string homePath: "/fixture"
        property bool mutationFailed: false
        property bool mutationPending: false
        property bool placesAvailable: false
        property var bookmarkedPaths: []
        property var recentPaths: []
        property string lastNavigation: ""
        property var lastMove: null
        property var lastRemoval: null
        signal hostKeyConfirmationRequired(string endpoint, string algorithm, string fingerprint)
        signal hostKeyChanged(string endpoint, string algorithm, string fingerprint)

        function toggleCurrentBookmark() {
            bookmarkedPaths = bookmarkedPaths.includes(path) ? [] : [path];
        }

        function navigate(target) {
            lastNavigation = target;
        }

        function moveEntriesToParent(paths, anchor) {
            lastMove = {
                paths: Array.from(paths),
                anchor
            };
            return true;
        }

        function moveEntriesToDirectory(paths, origin, destination) {
            lastMove = { paths: Array.from(paths), origin, destination };
            return destination.startsWith("/");
        }

        function beginMoveEntries(paths, origin, destination) {
            return moveEntriesToDirectory(paths, origin, destination) ? 1 : 0;
        }
        function removeEntry(path, folder) {
            lastRemoval = { path, folder };
            return true;
        }
        function removeSelection(directory, paths) {
            lastRemoval = { directory, paths: Array.from(paths) };
            return true;
        }
        function beginRemoveSelection(directory, paths) {
            return removeSelection(directory, paths);
        }
    }

    QtObject {
        id: externalSession

        property string lastPath: ""
        property var lastChoice: null
        property int closes: 0
        signal externalEditReady(string path)
        signal externalEditFailed(string reason)
        signal externalEditSaved
        signal runningChanged(bool running)

        function beginExternalEdit(path) {
            lastPath = path;
            return true;
        }
        function launchExternalEdit(choose) {
            lastChoice = choose;
            return true;
        }
        function closeExternalEdit() {
            ++closes;
        }
    }

    SftpWorkspaceRemotePane {
        id: remote
        anchors.fill: parent
        connection: mockConnection
        canDownload: true
        canCopyToOtherPane: true
        enqueueExternalUpload: (urls, directory) => sidebarBackend.recordUpload(mockConnection, directory, urls)
        onDuplicateRequested: paths => sidebarBackend.enqueueSftpDuplicate(mockConnection, paths)
    }

    ListModel {
        id: otherModel

        property bool canGoBack: false
        property bool canGoForward: false
        property bool showHidden: false
        property string filterText: ""
        property int selectedCount: 0

        function entry(index) {
            return {};
        }
    }

    QtObject {
        id: sidebarBackend

        property var activeSftpDirectoryModel: files
        property var activeSftpPreviewSession: null
        property string activeSftpState: "ready"
        property string activeSftpPath: "/fixture"
        property string activeSftpHomePath: "/fixture"
        property string activeSftpError: ""
        property string activeSftpFilenameEncoding: "utf-8"
        property bool activeSftpDirectoriesFirst: true
        property bool activeSftpFollowTerminalDirectory: false
        property bool activeSftpPathBookmarked: false
        property bool activeSftpShowModifiedColumn: false
        property bool activeSftpShowSizeColumn: false
        property bool activeSftpShowTypeColumn: false
        property bool activeSftpSortAscending: true
        property string activeSftpSortColumn: "name"
        property string activeSftpViewMode: "list"
        property string activeTerminalWorkingDirectory: "/fixture"
        property var bookmarkedSftpPaths: []
        property var recentSftpPaths: []
        property bool sftpConfirmDelete: true
        property int downloadCalls: 0
        property var lastDownloadPaths: []
        property bool lastDownloadPacked: false
        property var lastUpload: null
        property bool rejectUpload: false
        property var lastCopiedPaths: null
        property var lastInsertedPath: null
        property var lastDuplicate: null
        signal sftpChanged

        function enqueueSftpDownloadBatch(paths, destination, preferPacked) {
            ++downloadCalls;
            lastDownloadPaths = Array.from(paths);
            lastDownloadPacked = preferPacked === true;
            return true;
        }

        function enqueueSftpExternalFiles(session, directory, urls) {
            return recordUpload(session, directory, urls);
        }

        function enqueueSftpDuplicate(session, paths) {
            lastDuplicate = {
                session,
                paths: Array.from(paths)
            };
            return true;
        }

        function recordUpload(session, directory, urls) {
            if (rejectUpload)
                return false;
            lastUpload = {
                session,
                directory,
                urls: Array.from(urls)
            };
            return true;
        }

        function copySftpPaths(paths, local) {
            lastCopiedPaths = { paths: Array.from(paths), local };
            return true;
        }

        function insertSftpPath(session, directory, path) {
            lastInsertedPath = { session, directory, path };
            return true;
        }
    }

    SftpBrowser {
        id: sidebar

        anchors.fill: parent
        controller: sidebarBackend
        visible: false
    }

    SignalSpy {
        id: copyBatch
        target: remote
        signalName: "copyBatchToOtherPaneRequested"
    }

    SignalSpy {
        id: packedDownload
        target: remote
        signalName: "packedDownloadRequested"
    }

    SignalSpy {
        id: copyOne
        target: remote
        signalName: "copyToOtherPaneRequested"
    }
    SignalSpy {
        id: copyPathText
        target: remote
        signalName: "copyPathTextRequested"
    }

    function rowAt(index) {
        const list = findChild(remote, "sftpWorkspaceRemoteList");
        tryVerify(() => !!list.itemAtIndex(index));
        return list.itemAtIndex(index);
    }

    function copyDrop(position) {
        return {
            x: position.x,
            y: position.y,
            hasUrls: true,
            urls: ["file:///C:/fixture/item%20file.txt"],
            supportedActions: Qt.CopyAction | Qt.MoveAction,
            accepted: false,
            accept(action){
                this.accepted = action === Qt.CopyAction;
            }
        };
    }

    function test_ownershipColumnsKeepRootIdAndHideInNarrowPanes() {
        const row = Array.from({ length: files.count }, (_, index) => index).find(index => files.entry(index).remotePath === "/fixture/a");
        verify(row !== undefined);
        const oldWidth = fixture.width;
        const cell = (list, prefix, column) => {
            const item = list.itemAtIndex(row);
            return item ? findChild(item.contentItem ?? item, prefix + column) : null;
        };
        const list = findChild(remote, "sftpWorkspaceRemoteList");
        const sideList = findChild(sidebar, "sftpFileList");
        try {
            fixture.width = 640;
            tryVerify(() => cell(list, "sftpWorkspaceOwnership-", 0)?.visible);
            compare(cell(list, "sftpWorkspaceOwnership-", 0).text, "0");
            compare(cell(list, "sftpWorkspaceOwnership-", 1).text, "42");
            fixture.width = 470;
            tryVerify(() => !cell(list, "sftpWorkspaceOwnership-", 0)?.visible);

            remote.visible = false;
            sidebar.visible = true;
            fixture.width = 640;
            tryVerify(() => cell(sideList, "sftpSidebarOwnership-", 0)?.visible);
            compare(cell(sideList, "sftpSidebarOwnership-", 0).text, "0");
            compare(cell(sideList, "sftpSidebarOwnership-", 1).text, "42");
            fixture.width = 470;
            tryVerify(() => !cell(sideList, "sftpSidebarOwnership-", 0)?.visible);
        } finally {
            fixture.width = oldWidth;
            sidebar.visible = false;
            remote.visible = true;
        }
    }

    function test_treeDisclosureKeepsTheCurrentDirectory() {
        const view = findChild(remote, "sftpWorkspaceViewOptions");
        const menu = findChild(remote, "sftpWorkspaceRemoteViewMenu");
        const toggle = findChild(remote, "sftpWorkspaceToggleTreeView");
        const branch = Array.from({ length: files.count }, (_, index) => index).find(index => files.entry(index).remotePath === "/fixture/b");
        verify(branch !== undefined);
        files.setProperty(branch, "expandable", true);
        mockConnection.lastNavigation = "";
        try {
            mouseClick(view);
            tryCompare(menu, "opened", true);
            verify(toggle.enabled);
            toggle.triggered();
            menu.close();
            tryCompare(menu, "visible", false);
            tryCompare(files, "viewMode", "tree");
            tryVerify(() => {
                const row = rowAt(branch);
                const disclosure = row ? findChild(row.contentItem, "sftpWorkspaceTreeBranch-b") : null;
                return disclosure?.visible && disclosure.width > 0;
            });
            const disclosure = findChild(rowAt(branch).contentItem, "sftpWorkspaceTreeBranch-b");
            mouseClick(disclosure);
            tryVerify(() => files.entry(branch).expanded);
            compare(mockConnection.path, "/fixture");
            compare(mockConnection.lastNavigation, "");
        } finally {
            menu.close();
            files.setProperty(branch, "expanded", false);
            files.setProperty(branch, "expandable", false);
            files.viewMode = "list";
        }
    }

    function test_savedEndpointPlaces() {
        const bookmark = findChild(remote, "sftpWorkspaceBookmark");
        const recent = findChild(remote, "sftpWorkspaceRecent");
        const bookmarksMenu = findChild(remote, "sftpWorkspaceBookmarksMenu");
        const recentMenu = findChild(remote, "sftpWorkspaceRecentMenu");
        verify(!bookmark.visible);
        verify(!recent.visible);
        mockConnection.placesAvailable = true;
        mockConnection.recentPaths = ["/fixture/archive"];
        try {
            tryVerify(() => bookmark.visible && bookmark.enabled && bookmark.x > 0 && recent.x > bookmark.x);
            mouseClick(bookmark, bookmark.width / 2, bookmark.height / 2, Qt.LeftButton);
            compare(mockConnection.bookmarkedPaths, ["/fixture"]);
            mouseClick(bookmark, bookmark.width / 2, bookmark.height / 2, Qt.LeftButton);
            tryCompare(bookmarksMenu, "opened", true);
            compare(bookmarksMenu.itemAt(2).text, "/fixture");
            findChild(remote, "sftpWorkspaceToggleBookmark").triggered();
            compare(mockConnection.bookmarkedPaths, []);
            bookmarksMenu.close();
            tryCompare(bookmarksMenu, "visible", false);
            mouseClick(recent, recent.width / 2, recent.height / 2, Qt.LeftButton);
            tryCompare(recentMenu, "opened", true);
            recentMenu.itemAt(0).triggered();
            compare(mockConnection.lastNavigation, "/fixture/archive");
        } finally {
            bookmarksMenu.close();
            recentMenu.close();
            mockConnection.placesAvailable = false;
            mockConnection.bookmarkedPaths = [];
            mockConnection.recentPaths = [];
            tryCompare(recentMenu, "visible", false);
        }
    }

    function test_contextCopyPathsDoesNotEnqueueAFileTransfer() {
        copyPathText.clear();
        copyBatch.clear();
        files.selectRange(1, 2, true);
        const workspaceMenu = findChild(remote, "sftpWorkspaceEntryMenu");
        mouseClick(rowAt(2), 60, 15, Qt.RightButton);
        tryCompare(workspaceMenu, "opened", true);
        const workspaceCopy = findChild(remote, "sftpWorkspaceRemoteCopyPaths");
        verify(workspaceCopy.enabled);
        workspaceCopy.triggered();
        compare(copyPathText.count, 1);
        compare(copyPathText.signalArguments[0][0], ["/fixture/a", "/fixture/b"]);
        compare(copyBatch.count, 0);
        workspaceMenu.close();
        tryCompare(workspaceMenu, "visible", false);

        remote.visible = false;
        sidebar.visible = true;
        sidebarBackend.activeSftpPreviewSession = mockConnection;
        const sidebarList = findChild(sidebar, "sftpFileList");
        const sidebarMenu = findChild(sidebar, "sftpSidebarEntryMenu");
        try {
            tryVerify(() => !!sidebarList.itemAtIndex(3));
            mouseClick(sidebarList.itemAtIndex(3), 60, 15, Qt.RightButton);
            tryCompare(sidebarMenu, "opened", true);
            const sidebarCopy = findChild(sidebar, "sftpSidebarCopyPaths");
            verify(sidebarCopy.enabled);
            sidebarCopy.triggered();
            compare(sidebarBackend.lastCopiedPaths.paths, ["/fixture/c"]);
            compare(sidebarBackend.lastCopiedPaths.local, false);
            const insert = findChild(sidebar, "sftpSidebarInsertPath");
            verify(insert.enabled);
            sidebarBackend.activeSftpPath = "/other-directory";
            verify(!insert.enabled);
            sidebarBackend.activeSftpPath = "/fixture";
            verify(insert.enabled);
            insert.triggered();
            compare(sidebarBackend.lastInsertedPath.session, mockConnection);
            compare(sidebarBackend.lastInsertedPath.directory, "/fixture");
            compare(sidebarBackend.lastInsertedPath.path, "/fixture/c");
        } finally {
            sidebarMenu.close();
            tryCompare(sidebarMenu, "visible", false);
            sidebarBackend.lastCopiedPaths = null;
            sidebarBackend.lastInsertedPath = null;
            sidebarBackend.activeSftpPath = "/fixture";
            sidebarBackend.activeSftpPreviewSession = null;
            sidebar.visible = false;
            remote.visible = true;
        }
    }

    function test_duplicateUsesContextSelectionInBothRemoteBrowsers() {
        failOnWarning(/TypeError|ReferenceError|Binding loop|Unable to assign/);
        files.selectRange(1, 2, true);
        const remoteMenu = findChild(remote, "sftpWorkspaceEntryMenu");
        mouseClick(rowAt(2), 60, 15, Qt.RightButton);
        tryCompare(remoteMenu, "visible", true);
        findChild(remote, "sftpWorkspaceDuplicateEntry").triggered();
        compare(sidebarBackend.lastDuplicate.session, mockConnection);
        compare(sidebarBackend.lastDuplicate.paths, ["/fixture/a", "/fixture/b"]);
        remoteMenu.close();
        tryCompare(remoteMenu, "visible", false);

        remote.visible = false;
        sidebar.visible = true;
        sidebarBackend.activeSftpPreviewSession = mockConnection;
        const list = findChild(sidebar, "sftpFileList");
        const menu = findChild(sidebar, "sftpSidebarEntryMenu");
        tryVerify(() => !!list.itemAtIndex(3));
        mouseClick(list.itemAtIndex(3), 60, 15, Qt.RightButton);
        tryCompare(menu, "visible", true);
        findChild(sidebar, "sftpSidebarDuplicateEntry").triggered();
        compare(sidebarBackend.lastDuplicate.session, mockConnection);
        compare(sidebarBackend.lastDuplicate.paths, ["/fixture/c"]);
        menu.close();
        tryCompare(menu, "visible", false);
        sidebar.visible = false;
        sidebarBackend.activeSftpPreviewSession = null;
        remote.visible = true;
    }

    function test_externalOpenUsesBothRemoteContextMenus() {
        failOnWarning(/TypeError|ReferenceError|Binding loop|Unable to assign/);
        try {
            exerciseExternalOpenMenus();
        } finally {
            sidebarBackend.activeSftpPreviewSession = null;
            mockConnection.previewSession = null;
            sidebar.visible = false;
            remote.visible = true;
        }
    }

    function exerciseExternalOpenMenus() {
        mockConnection.previewSession = externalSession;
        const workspaceMenu = findChild(remote, "sftpWorkspaceEntryMenu");
        mouseClick(rowAt(1), 60, 15, Qt.RightButton);
        tryCompare(workspaceMenu, "visible", true);
        const openWith = findChild(remote, "sftpWorkspaceExternalChoose");
        verify(openWith.enabled);
        workspaceMenu.close();
        tryCompare(workspaceMenu, "visible", false);
        openWith.triggered();
        compare(externalSession.lastPath, "/fixture/a");
        externalSession.externalEditReady("C:/fixture/local.txt");
        compare(externalSession.lastChoice, true);
        tryVerify(() => {
            if (externalSession.closes < 1)
                keyClick(Qt.Key_Escape);
            return externalSession.closes === 1;
        });
        mockConnection.previewSession = null;

        remote.visible = false;
        sidebar.visible = true;
        sidebarBackend.activeSftpPreviewSession = externalSession;
        const list = findChild(sidebar, "sftpFileList");
        const sidebarMenu = findChild(sidebar, "sftpSidebarEntryMenu");
        tryVerify(() => !!list.itemAtIndex(3));
        tryVerify(() => {
            if (!sidebarMenu.visible)
                mouseClick(list.itemAtIndex(3), 60, 15, Qt.RightButton);
            return sidebarMenu.visible;
        });
        const openDefault = findChild(sidebar, "sftpSidebarExternalOpen");
        verify(openDefault.enabled);
        sidebarMenu.close();
        tryCompare(sidebarMenu, "visible", false);
        openDefault.triggered();
        compare(externalSession.lastPath, "/fixture/c");
        externalSession.externalEditReady("C:/fixture/local.txt");
        compare(externalSession.lastChoice, false);
        tryVerify(() => {
            if (externalSession.closes < 2)
                keyClick(Qt.Key_Escape);
            return externalSession.closes === 2;
        });
        // The close request has run, but the modal intentionally shields
        // other panes until its exit transition completes.
        wait(Motion.exit + 50);
    }

    function test_externalDropUsesRemoteFolderRowsAndEmptySidebar() {
        failOnWarning(/TypeError|ReferenceError|Binding loop|Unable to assign/);
        const remoteArea = findChild(remote, "sftpWorkspaceUploadDropArea");
        verify(remoteArea.visible);
        const folderDrop = copyDrop(rowAt(2).mapToItem(remoteArea, 24, 20));
        remoteArea.updateHover(folderDrop);
        compare(remoteArea.hoveredDirectory, "/fixture/b");
        remoteArea.finishDrop(folderDrop);
        verify(folderDrop.accepted);
        compare(sidebarBackend.lastUpload.session, mockConnection);
        compare(sidebarBackend.lastUpload.directory, "/fixture/b");
        compare(sidebarBackend.lastUpload.urls, folderDrop.urls);

        sidebar.visible = true;
        sidebarBackend.activeSftpPreviewSession = mockConnection;
        const sidebarArea = findChild(sidebar, "sftpSidebarUploadDropArea");
        const sidebarList = findChild(sidebar, "sftpFileList");
        tryVerify(() => !!sidebarList.itemAtIndex(2) && sidebarArea.visible);
        const sidebarFolderDrop = copyDrop(sidebarList.itemAtIndex(2).mapToItem(sidebarArea, 24, 20));
        sidebarArea.finishDrop(sidebarFolderDrop);
        verify(sidebarFolderDrop.accepted);
        compare(sidebarBackend.lastUpload.directory, "/fixture/b");

        sidebarBackend.activeSftpDirectoryModel = otherModel;
        sidebarBackend.activeSftpPath = "/empty";
        tryCompare(sidebarList, "count", 0);
        verify(sidebarArea.visible && sidebarArea.height > 30);
        const emptyDrop = copyDrop(Qt.point(30, 20));
        sidebarArea.finishDrop(emptyDrop);
        verify(emptyDrop.accepted);
        compare(sidebarBackend.lastUpload.session, mockConnection);
        compare(sidebarBackend.lastUpload.directory, "/empty");

        sidebar.visible = false;
        sidebarBackend.activeSftpDirectoryModel = files;
        sidebarBackend.activeSftpPath = "/fixture";
        sidebarBackend.activeSftpPreviewSession = null;
    }

    function test_modifiersAndContextMenuRespectTheSelectedRows() {
        failOnWarning(/TypeError|ReferenceError|Binding loop|Unable to assign/);
        mouseClick(rowAt(1), 60, 15);
        compare(files.selectedPaths(), ["/fixture/a"]);
        mouseClick(rowAt(3), 60, 15, Qt.LeftButton, Qt.ControlModifier);
        compare(files.selectedPaths(), ["/fixture/a", "/fixture/c"]);
        mouseClick(rowAt(2), 60, 15, Qt.LeftButton, Qt.ShiftModifier);
        compare(files.selectedPaths(), ["/fixture/b", "/fixture/c"]);
        keyClick(Qt.Key_A, Qt.ControlModifier);
        compare(files.selectedPaths(), ["/fixture/a", "/fixture/b", "/fixture/c"]);
        verify(!files.get(0).selected);

        const menu = findChild(remote, "sftpWorkspaceEntryMenu");
        const action = findChild(remote, "sftpWorkspaceCopyEntry");
        mouseClick(rowAt(3), 60, 15, Qt.RightButton);
        tryCompare(menu, "visible", true);
        action.triggered();
        compare(copyBatch.count, 1);
        compare(copyBatch.signalArguments[0][0], ["/fixture/a", "/fixture/b", "/fixture/c"]);
        menu.close();
        tryCompare(menu, "visible", false);

        files.setSelected(3, false);
        mouseClick(rowAt(3), 60, 15, Qt.RightButton);
        tryCompare(menu, "visible", true);
        action.triggered();
        compare(copyOne.count, 1);
        compare(copyOne.signalArguments[0][0], "/fixture/c");
        compare(files.selectedPaths(), ["/fixture/a", "/fixture/b"]);
        menu.close();
    }

    function test_removeTreeAlwaysConfirmsAndKeepsItsOriginalPane() {
        failOnWarning(/TypeError|ReferenceError|Binding loop|Unable to assign/);
        mockConnection.lastRemoval = null;
        files.selectRange(1, 2, true);
        const remoteMenu = findChild(remote, "sftpWorkspaceEntryMenu");
        const remoteDialog = findChild(remote, "sftpWorkspaceDeleteDialog");
        mouseClick(rowAt(2), 60, 15, Qt.RightButton);
        tryCompare(remoteMenu, "visible", true);
        findChild(remote, "sftpWorkspaceDeleteEntry").triggered();
        remoteMenu.close();
        tryCompare(remoteDialog, "opened", true);
        verify(remoteDialog.acceptEnabled);
        compare(remoteDialog.selection.paths, ["/fixture/a", "/fixture/b"]);
        mockConnection.path = "/different";
        verify(!remoteDialog.acceptEnabled);
        remoteDialog.accept();
        compare(mockConnection.lastRemoval, null);
        tryCompare(remoteDialog, "visible", false);
        mockConnection.path = "/fixture";

        remote.visible = false;
        sidebar.visible = true;
        sidebarBackend.activeSftpPreviewSession = mockConnection;
        sidebarBackend.sftpConfirmDelete = false;
        const sidebarDialog = findChild(sidebar, "sftpSidebarDeleteDialog");
        try {
            sidebar.requestDelete("/fixture/b", "b", true, sidebar);
            tryCompare(sidebarDialog, "opened", true);
            verify(sidebarDialog.acceptEnabled);
            compare(mockConnection.lastRemoval, null);
            sidebarDialog.accept();
            compare(mockConnection.lastRemoval.directory, "/fixture");
            compare(mockConnection.lastRemoval.paths, ["/fixture/a", "/fixture/b"]);
            tryCompare(sidebarDialog, "visible", false);
        } finally {
            sidebarDialog.close();
            tryCompare(sidebarDialog, "visible", false);
            sidebarBackend.sftpConfirmDelete = true;
            sidebarBackend.activeSftpPreviewSession = null;
            sidebar.visible = false;
            remote.visible = true;
        }
    }

    function test_treeMoveToFolderKeepsTheMixedDepthSelection() {
        const rootIndex = Array.from({
            length: files.count
        }, (_, index) => index).find(index => files.entry(index).remotePath === "/fixture/a");
        verify(rootIndex !== undefined);
        const nestedIndex = files.count;
        files.append({
            name: "nested",
            remotePath: "/fixture/b/nested",
            entryType: "file",
            selected: false,
            size: 1,
            modifiedUtcSeconds: 0,
            depth: 1,
            expanded: false,
            expandable: false,
            loading: false,
            loadError: ""
        });
        const menu = findChild(remote, "sftpWorkspaceEntryMenu");
        const popup = findChild(remote, "sftpWorkspaceMoveToFolderPopup");
        try {
            files.viewMode = "tree";
            files.clearSelection();
            files.setSelected(rootIndex, true);
            files.setSelected(nestedIndex, true);
            mouseClick(rowAt(rootIndex), 90, 15, Qt.RightButton);
            tryCompare(menu, "opened", true);
            const move = findChild(remote, "sftpWorkspaceMoveToFolder");
            verify(move.enabled);
            verify(!findChild(remote, "sftpWorkspaceMoveToParent").enabled);
            move.triggered();
            menu.close();
            tryCompare(popup, "opened", true);
            popup.nameSubmitted("/destination");
            compare(mockConnection.lastMove.origin, "/fixture");
            compare(mockConnection.lastMove.paths, ["/fixture/a", "/fixture/b/nested"]);
            compare(mockConnection.lastMove.destination, "/destination");
            tryCompare(popup, "visible", false);
        } finally {
            menu.close();
            popup.close();
            files.clearSelection();
            files.remove(nestedIndex);
            files.viewMode = "list";
        }
    }

    function test_nativeUploadPickerDoesNotRedirectAfterNavigation() {
        const picker = findChild(remote, "sftpWorkspaceNativeUpload");
        verify(picker);
        const paths = ["file:///C:/fixture/one.txt", "file:///C:/fixture/folder"];
        sidebarBackend.lastUpload = null;
        try {
            verify(picker.capture(""));
            compare(sidebarBackend.lastUpload, null);
            verify(picker.submit(paths));
            compare(sidebarBackend.lastUpload.session, mockConnection);
            compare(sidebarBackend.lastUpload.directory, "/fixture");
            compare(sidebarBackend.lastUpload.urls, paths);

            verify(picker.capture("/fixture/b"));
            verify(picker.submit(["file:///C:/fixture/folder"]));
            compare(sidebarBackend.lastUpload.directory, "/fixture/b");

            sidebarBackend.lastUpload = null;
            verify(picker.capture("/fixture/b"));
            mockConnection.path = "/new-directory";
            verify(!picker.submit(paths));
            compare(sidebarBackend.lastUpload, null);
            compare(remote.uploadError, "");

            sidebarBackend.rejectUpload = true;
            verify(picker.capture(""));
            verify(!picker.submit(paths));
            verify(remote.uploadError.length > 0);
            verify(picker.capture(""));
            compare(remote.uploadError, "");
        } finally {
            picker.clear();
            sidebarBackend.rejectUpload = false;
            mockConnection.path = "/fixture";
        }
    }

    function test_sidebarUploadPickerKeepsItsOriginalSessionAndDirectory() {
        remote.visible = false;
        sidebar.visible = true;
        sidebarBackend.activeSftpPreviewSession = mockConnection;
        const picker = findChild(sidebar, "sftpSidebarNativeUpload");
        const list = findChild(sidebar, "sftpFileList");
        const menu = findChild(sidebar, "sftpSidebarEntryMenu");
        const uploadHere = findChild(sidebar, "sftpSidebarUploadFolderHere");
        verify(picker);
        const paths = ["file:///C:/fixture/folder"];
        try {
            sidebarBackend.lastUpload = null;
            verify(picker.capture(""));
            compare(sidebarBackend.lastUpload, null);
            verify(picker.submit(paths));
            compare(sidebarBackend.lastUpload.session, mockConnection);
            compare(sidebarBackend.lastUpload.directory, "/fixture");
            compare(sidebarBackend.lastUpload.urls, paths);

            const folderRow = Array.from({ length: files.count }, (_, index) => index).find(index => files.entry(index).remotePath === "/fixture/b");
            verify(folderRow !== undefined);
            tryVerify(() => !!list.itemAtIndex(folderRow));
            mouseClick(list.itemAtIndex(folderRow), 90, 15, Qt.RightButton);
            tryCompare(menu, "opened", true);
            verify(uploadHere.visible && uploadHere.enabled);
            verify(picker.capture(menu.filePath));
            sidebarBackend.activeSftpPath = "/another-directory";
            verify(!uploadHere.enabled);
            sidebarBackend.activeSftpPath = "/fixture";
            menu.close();
            tryCompare(menu, "visible", false);
            verify(picker.submit(paths));
            compare(sidebarBackend.lastUpload.directory, "/fixture/b");

            sidebarBackend.lastUpload = null;
            verify(picker.capture(""));
            sidebarBackend.activeSftpPath = "/another-directory";
            verify(!picker.submit(paths));
            compare(sidebarBackend.lastUpload, null);
            sidebarBackend.activeSftpPath = "/fixture";

            verify(picker.capture(""));
            sidebarBackend.activeSftpPreviewSession = null;
            verify(!picker.submit(paths));
            compare(sidebarBackend.lastUpload, null);
        } finally {
            menu.close();
            tryCompare(menu, "visible", false);
            picker.clear();
            sidebarBackend.activeSftpPath = "/fixture";
            sidebarBackend.activeSftpPreviewSession = null;
            sidebar.visible = false;
            remote.visible = true;
        }
    }

    function test_moveToFolderCapturesSelectionAndOriginInBothBrowsers() {
        failOnWarning(/TypeError|ReferenceError|Binding loop|Unable to assign/);
        mockConnection.lastMove = null;
        files.selectRange(1, 2, true);
        const menu = findChild(remote, "sftpWorkspaceEntryMenu");
        const action = findChild(remote, "sftpWorkspaceMoveToFolder");
        const popup = findChild(remote, "sftpWorkspaceMoveToFolderPopup");
        mouseClick(rowAt(2), 60, 15, Qt.RightButton);
        tryCompare(menu, "visible", true);
        verify(action.enabled);
        mockConnection.path = "/another-directory";
        compare(action.enabled, false);
        mockConnection.path = "/fixture";
        verify(action.enabled);
        action.triggered();
        menu.close();
        tryCompare(popup, "opened", true);
        const folders = findChild(popup, "sftpMoveDestinationSuggestions");
        verify(folders.visible);
        folders.activated(folders.model.indexOf("/fixture/b"));
        compare(findChild(popup, "sftpEntryNameInput").text, "/fixture/b");
        compare(mockConnection.lastMove, null);
        popup.nameSubmitted("relative");
        verify(popup.errorMessage.length > 0);
        popup.nameSubmitted("/destination");
        compare(mockConnection.lastMove.paths, ["/fixture/a", "/fixture/b"]);
        compare(mockConnection.lastMove.origin, "/fixture");
        compare(mockConnection.lastMove.destination, "/destination");
        tryCompare(popup, "visible", false);

        remote.visible = false;
        sidebar.visible = true;
        sidebarBackend.activeSftpPreviewSession = mockConnection;
        const sidebarList = findChild(sidebar, "sftpFileList");
        const sidebarMenu = findChild(sidebar, "sftpSidebarEntryMenu");
        const sidebarAction = findChild(sidebar, "sftpSidebarMoveToFolder");
        const sidebarPopup = findChild(sidebar, "sftpSidebarMoveToFolderPopup");
        try {
            tryVerify(() => sidebarList.visible && !!sidebarList.itemAtIndex(3));
            mouseClick(sidebarList.itemAtIndex(3), 60, 15, Qt.RightButton);
            tryCompare(sidebarMenu, "visible", true);
            verify(sidebarAction.enabled);
            sidebarBackend.activeSftpPath = "/another-directory";
            compare(sidebarAction.enabled, false);
            sidebarBackend.activeSftpPath = "/fixture";
            verify(sidebarAction.enabled);
            sidebarAction.triggered();
            sidebarMenu.close();
            tryCompare(sidebarPopup, "opened", true);
            mockConnection.lastMove = null;
            const sidebarFolders = findChild(sidebarPopup, "sftpMoveDestinationSuggestions");
            verify(sidebarFolders.visible);
            sidebarFolders.activated(sidebarFolders.model.indexOf("/fixture/b"));
            compare(findChild(sidebarPopup, "sftpEntryNameInput").text, "/fixture/b");
            compare(mockConnection.lastMove, null);
            sidebarPopup.nameSubmitted("/fixture/b");
            compare(mockConnection.lastMove.paths, ["/fixture/c"]);
            compare(mockConnection.lastMove.origin, "/fixture");
            compare(mockConnection.lastMove.destination, "/fixture/b");
            tryCompare(sidebarPopup, "visible", false);

            mouseClick(sidebarList.itemAtIndex(3), 60, 15, Qt.RightButton);
            tryCompare(sidebarMenu, "visible", true);
            sidebarAction.triggered();
            sidebarMenu.close();
            tryCompare(sidebarPopup, "opened", true);
            mockConnection.lastMove = null;
            sidebarBackend.activeSftpPreviewSession = null;
            tryCompare(sidebarPopup, "visible", false);
            sidebarPopup.nameSubmitted("/wrong-origin");
            compare(mockConnection.lastMove, null);
        } finally {
            sidebarMenu.close();
            sidebarPopup.close();
            sidebarBackend.activeSftpPreviewSession = null;
            sidebar.visible = false;
            remote.visible = true;
        }
    }

    function test_moveToParentUsesTheContextGroupInBothBrowsers() {
        failOnWarning(/TypeError|ReferenceError|Binding loop|Unable to assign/);
        files.selectRange(1, 2, true);
        const menu = findChild(remote, "sftpWorkspaceEntryMenu");
        const action = findChild(remote, "sftpWorkspaceMoveToParent");
        mouseClick(rowAt(2), 60, 15, Qt.RightButton);
        tryCompare(menu, "visible", true);
        verify(action.enabled);
        action.triggered();
        compare(mockConnection.lastMove.paths, ["/fixture/a", "/fixture/b"]);
        compare(mockConnection.lastMove.anchor, "/fixture/b");
        menu.close();
        tryCompare(menu, "visible", false);

        remote.visible = false;
        sidebar.visible = true;
        sidebarBackend.activeSftpPreviewSession = mockConnection;
        const sidebarList = findChild(sidebar, "sftpFileList");
        const sidebarMenu = findChild(sidebar, "sftpSidebarEntryMenu");
        const sidebarAction = findChild(sidebar, "sftpSidebarMoveToParent");
        tryVerify(() => sidebarList.visible && !!sidebarList.itemAtIndex(3));
        mouseClick(sidebarList.itemAtIndex(3), 60, 15, Qt.RightButton);
        tryCompare(sidebarMenu, "visible", true);
        verify(sidebarAction.enabled);
        sidebarAction.triggered();
        compare(mockConnection.lastMove.paths, ["/fixture/c"]);
        compare(mockConnection.lastMove.anchor, "/fixture/c");
        sidebarMenu.close();
        tryCompare(sidebarMenu, "visible", false);
        sidebarBackend.activeSftpPreviewSession = null;
        sidebar.visible = false;
        remote.visible = true;
    }

    function test_sortingCannotExtendFromAnUnrelatedRow() {
        mouseClick(rowAt(1), 60, 15);
        files.move(1, 3, 1);
        const list = findChild(remote, "sftpWorkspaceRemoteList");
        tryVerify(() => list.itemAtIndex(2)?.remotePath === "/fixture/c");
        mouseClick(rowAt(2), 60, 15, Qt.LeftButton, Qt.ShiftModifier);
        compare(files.selectedPaths(), ["/fixture/c"]);
    }

    QtObject {
        id: fileCut

        property var paths: []
        property string destination: ""
        signal cutFinished(var owner, string source, string target, bool complete)
        signal crossCutFinished(var owner, string directory, bool complete, var paths)

        function captureCut(owner, session, source, selection) {
            paths = selection;
            return true;
        }

        function pasteCut(owner, target) {
            if (!paths.length)
                return "native";
            destination = target;
            return "";
        }
    }

    function exerciseClipboardRouting(pane, listName, editorName, readerName, dialogName) {
        const reader = findChild(pane, readerName);
        const dialog = findChild(pane, dialogName);
        const input = findChild(pane, editorName);
        const list = findChild(pane, listName);
        verify(reader && dialog && input && list);
        sidebarBackend.lastUpload = null;
        const initialReads = reader.reads;
        mouseClick(findChild(input.parent, input.objectName + "Edit"));
        tryCompare(input, "activeFocus", true);
        keyClick(Qt.Key_V, Qt.ControlModifier);
        compare(reader.reads, initialReads);
        const folderRow = Array.from({
            length: files.count
        }, (_, index) => files.get(index).remotePath).indexOf("/fixture/b");
        verify(folderRow >= 0);
        files.setSelected(folderRow, true);
        list.currentIndex = folderRow;
        list.forceActiveFocus();
        tryCompare(list, "activeFocus", true);
        keyClick(Qt.Key_V, Qt.ControlModifier);
        compare(reader.reads, initialReads + 1);
        compare(sidebarBackend.lastUpload, null);
        reader.filesReady([
            {
                label: "local.txt",
                url: "file:///C:/fixture/local.txt"
            }
        ], "");
        tryCompare(dialog, "opened", true);
        mouseClick(findChild(dialog, "sftpClipboardUpload"));
        compare(sidebarBackend.lastUpload.session, mockConnection);
        compare(sidebarBackend.lastUpload.directory, "/fixture/b");
        compare(sidebarBackend.lastUpload.urls, ["file:///C:/fixture/local.txt"]);
        tryCompare(dialog, "visible", false);
    }

    function exerciseCutRouting(pane, listName, editorName, readerName, dialogName) {
        const reader = findChild(pane, readerName);
        const dialog = findChild(pane, dialogName);
        const input = findChild(pane, editorName);
        const list = findChild(pane, listName);
        dialog.cutSession = mockConnection;
        dialog.internalClipboard = fileCut;
        fileCut.paths = [];
        fileCut.destination = "";
        files.clearSelection();
        const initialReads = reader.reads;
        const fileRow = Array.from({ length: files.count }, (_, index) => files.get(index).remotePath).indexOf("/fixture/a");
        const targetRow = Array.from({ length: files.count }, (_, index) => files.get(index).remotePath).indexOf("/fixture/b");
        verify(fileRow >= 0 && targetRow >= 0);
        try {
            files.setSelected(fileRow, true);
            list.currentIndex = fileRow;
            mouseClick(findChild(input.parent, input.objectName + "Edit"));
            tryCompare(input, "activeFocus", true);
            keyClick(Qt.Key_X, Qt.ControlModifier);
            compare(fileCut.paths, []);
            list.forceActiveFocus();
            tryCompare(list, "activeFocus", true);
            keyClick(Qt.Key_X, Qt.ControlModifier);
            compare(fileCut.paths, ["/fixture/a"]);
            files.clearSelection();
            files.setSelected(targetRow, true);
            list.currentIndex = targetRow;
            keyClick(Qt.Key_V, Qt.ControlModifier);
            compare(fileCut.destination, "/fixture/b");
            compare(reader.reads, initialReads);
            verify(!dialog.visible);
        } finally {
            dialog.cutSession = Qt.binding(() => pane === remote ? mockConnection.previewSession ?? null : dialog.session);
            dialog.internalClipboard = SftpInternalClipboard;
            files.clearSelection();
        }
    }

    function test_cutShortcutsOnlyActInFocusedFileList() {
        exerciseCutRouting(remote, "sftpWorkspaceRemoteList", "sftpWorkspaceRemotePath", "sftpWorkspaceFileClipboard", "sftpWorkspaceClipboardUpload");
        remote.visible = false;
        sidebar.visible = true;
        sidebarBackend.activeSftpPreviewSession = mockConnection;
        try {
            exerciseCutRouting(sidebar, "sftpFileList", "sftpPathField", "sftpSidebarFileClipboard", "sftpSidebarClipboardUpload");
        } finally {
            sidebarBackend.activeSftpPreviewSession = null;
            sidebar.visible = false;
            remote.visible = true;
        }
    }

    function test_workspaceAndSidebarFilePasteOnlyActsInTheFileList() {
        files.clearSelection();
        exerciseClipboardRouting(remote, "sftpWorkspaceRemoteList", "sftpWorkspaceRemotePath", "sftpWorkspaceFileClipboard", "sftpWorkspaceClipboardUpload");
        remote.visible = false;
        sidebar.visible = true;
        sidebarBackend.activeSftpPreviewSession = mockConnection;
        try {
            exerciseClipboardRouting(sidebar, "sftpFileList", "sftpPathField", "sftpSidebarFileClipboard", "sftpSidebarClipboardUpload");
        } finally {
            files.clearSelection();
            sidebarBackend.activeSftpPreviewSession = null;
            sidebar.visible = false;
            remote.visible = true;
        }
    }

    function test_workspaceAndSidebarOfferPackedDownloadForTheSameSelection() {
        files.selectRange(1, 2, true);
        const selection = files.selectedPaths();
        const remoteMenu = findChild(remote, "sftpWorkspaceEntryMenu");
        const remoteItem = findChild(remote, "sftpWorkspacePackedDownload");
        mouseClick(rowAt(1), 60, 15, Qt.RightButton);
        tryCompare(remoteMenu, "visible", true);
        verify(remoteItem.visible && remoteItem.enabled);
        remoteItem.triggered();
        compare(packedDownload.count, 1);
        compare(packedDownload.signalArguments[0][0], selection);
        remoteMenu.close();
        tryCompare(remoteMenu, "visible", false);

        remote.visible = false;
        sidebar.visible = true;
        const list = findChild(sidebar, "sftpFileList");
        const menu = findChild(sidebar, "sftpSidebarEntryMenu");
        const chooser = findChild(sidebar, "sftpSidebarDownloadFolder");
        verify(chooser);
        const initialCalls = sidebarBackend.downloadCalls;
        try {
            tryVerify(() => list.visible && !!list.itemAtIndex(1));
            mouseClick(list.itemAtIndex(1), 60, 15, Qt.RightButton);
            tryCompare(menu, "visible", true);
            const item = findChild(sidebar, "sftpSidebarPackedDownload");
            verify(item.visible && item.enabled);
            item.triggered();
            compare(sidebar.pendingDownloadPaths, selection);
            verify(sidebar.pendingPackedDownload);
            verify(sidebar.submitBatchDownload("file:///C:/fixture"));
            compare(sidebarBackend.lastDownloadPaths, selection);
            verify(sidebarBackend.lastDownloadPacked);
            verify(!sidebar.pendingPackedDownload);
        } finally {
            chooser.close();
            menu.close();
            sidebarBackend.downloadCalls = initialCalls;
            files.clearSelection();
            sidebar.visible = false;
            remote.visible = true;
        }
    }

    function test_terminalSidebarKeepsContextSelectionAndDownloadOrigin() {
        failOnWarning(/TypeError|ReferenceError|Binding loop|Unable to assign/);
        remote.visible = false;
        sidebar.visible = true;
        files.selectRange(1, 2, true);
        const list = findChild(sidebar, "sftpFileList");
        const menu = findChild(sidebar, "sftpSidebarEntryMenu");
        tryVerify(() => list.visible && !!list.itemAtIndex(1));
        mouseClick(list.itemAtIndex(1), 60, 15, Qt.RightButton);
        tryCompare(menu, "visible", true);
        compare(menu.downloadPaths, files.selectedPaths());
        const captured = menu.downloadPaths;
        const origin = menu.origin;
        menu.close();
        tryCompare(menu, "visible", false);

        mouseClick(list.itemAtIndex(3), 60, 15, Qt.RightButton);
        tryCompare(menu, "visible", true);
        compare(menu.downloadPaths, [files.get(3).remotePath]);
        compare(files.selectedPaths(), captured);
        menu.close();
        tryCompare(menu, "visible", false);

        sidebar.pendingDownloadPaths = captured;
        sidebar.pendingDownloadOrigin = origin;
        sidebarBackend.activeSftpDirectoryModel = otherModel;
        verify(!sidebar.submitBatchDownload("file:///C:/fixture"));
        compare(sidebarBackend.downloadCalls, 0);
        sidebarBackend.activeSftpDirectoryModel = files;
        sidebar.pendingDownloadPaths = captured;
        sidebar.pendingDownloadOrigin = sidebar.downloadOrigin();
        verify(sidebar.submitBatchDownload("file:///C:/fixture"));
        compare(sidebarBackend.downloadCalls, 1);
        compare(sidebarBackend.lastDownloadPaths, captured);
        sidebar.visible = false;
        remote.visible = true;
    }
}
