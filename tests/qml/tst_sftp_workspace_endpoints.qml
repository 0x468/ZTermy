import QtQuick
import QtTest
import Ztermy

TestCase {
    id: fixture

    name: "SftpWorkspaceEndpoints"
    visible: true
    width: 880
    height: 540
    when: windowShown

    component MockConnection: QtObject {
        property var directoryModel: null
        property var previewSession: null
        property string status: "Connecting"
        property string path: ""
        property string homePath: "/"
        property string filenameEncoding: "utf-8"
        property bool mutationFailed: false
        property bool mutationPending: false
        property int closeCount: 0
        signal changed
        signal hostKeyConfirmationRequired(string endpoint, string algorithm, string fingerprint)
        signal hostKeyChanged(string endpoint, string algorithm, string fingerprint)

        function close() {
            ++closeCount;
        }
    }

    MockConnection {
        id: hostA
    }
    MockConnection {
        id: hostB
    }
    MockConnection {
        id: redecoded
        filenameEncoding: "gb18030"
    }
    MockConnection {
        id: handoff
    }
    MockConnection {
        id: terminalA
    }
    MockConnection {
        id: terminalB
    }

    component MockLocalBrowser: QtObject {
        property string path
        property string error: ""
        property bool busy: false
        property bool canGoBack: false
        property bool canGoForward: false
        property string lastNavigation: ""
        property var entries: []
        property string openedPath: ""
        property bool mutationPending: false
        property var lastMutation: null
        signal mutationFinished(string directory, string reason)

        function goBack() {
            lastNavigation = "back";
        }
        function goForward() {
            lastNavigation = "forward";
        }
        function goHome() {
            lastNavigation = "home";
        }
        function createEntry(directory, name, folder) {
            lastMutation = { directory, name, folder };
            return true;
        }
        function renameEntry(directory, path, name) {
            lastMutation = { directory, path, name };
            return true;
        }
        function trashEntries(directory, paths) {
            lastMutation = { directory, paths };
            return true;
        }

        function openPath(pathToOpen) {
            openedPath = pathToOpen;
            return true;
        }
    }

    Component {
        id: localFactory
        MockLocalBrowser {}
    }

    MockLocalBrowser {
        id: leftLocal
        path: "C:/left"
    }
    MockLocalBrowser {
        id: rightLocal
        path: "C:/right"
    }

    QtObject {
        id: backend

        property var hostProfiles: [
            {
                id: "a",
                name: "Fixture A",
                host: "a.invalid"
            },
            {
                id: "b",
                name: "Fixture B",
                host: "b.invalid"
            },
            {
                id: "fail",
                name: "Unavailable",
                host: "unavailable.invalid"
            }
        ]
        property var sftpTerminalSources: []
        property string activeTerminalTabId: ""
        property int terminalActivations: 0
        property string credentialOperationError: ""
        property string lastOpened: ""
        property bool lastFromTerminal: false
        property int batches: 0
        property var lastCopySource: null
        property var lastCopyTarget: null
        property string lastCopyPath: ""
        property var lastBatch: null
        property var lastDuplicate: null
        property var lastExternal: null
        property var lastCopiedPaths: null
        property int leftLocalCount: 0
        property int rightLocalCount: 0
        function createSftpLocalPane(owner) {
            const left = owner.selectorName === "sftpWorkspaceLeftEndpoint";
            const count = left ? ++leftLocalCount : ++rightLocalCount;
            if (count === 1)
                return left ? leftLocal : rightLocal;
            return localFactory.createObject(owner, {
                path: "C:/fresh"
            });
        }

        function openSftpBrowsePane(id, fromTerminal) {
            lastOpened = id;
            lastFromTerminal = fromTerminal;
            if (fromTerminal)
                return id === "session-a" ? terminalA : id === "session-b" ? terminalB : handoff;
            return id === "a" ? hostA : id === "b" ? hostB : null;
        }

        function reopenSftpBrowsePane(current, encoding) {
            return current === hostB && encoding === "gb18030" ? redecoded : null;
        }

        function activateTerminalTab(id) {
            ++terminalActivations;
            activeTerminalTabId = id;
        }

        function enqueueSftpWorkspaceRemoteCopy(source, target, path) {
            lastCopySource = source;
            lastCopyTarget = target;
            lastCopyPath = path;
            return true;
        }
        function enqueueSftpExternalFiles(target, directory, urls) {
            lastExternal = { target, directory, urls: Array.from(urls) };
            return true;
        }
        function copySftpPaths(paths, local) {
            lastCopiedPaths = { paths: Array.from(paths), local };
            return true;
        }
        function enqueueSftpWorkspaceBatch(source, target, directory, destination, paths) {
            ++batches;
            lastBatch = {
                source,
                target,
                directory,
                destination,
                paths
            };
            return true;
        }
        function enqueueSftpDuplicate(endpoint, paths) {
            lastDuplicate = {
                endpoint,
                paths
            };
            return true;
        }
    }

    SftpWorkspacePane {
        id: workspace

        anchors.fill: parent
        controller: backend
    }

    QtObject {
        id: internalFileClipboard

        property var copied: ({})
        property var cut: ({})
        property var pastedCut: ({})
        signal cutFinished(var owner, string source, string target, bool complete)
        signal crossCutFinished(var owner, string directory, bool complete, var paths)

        function captureCopy(owner, session, directory, paths) {
            copied = { owner, session, directory, paths };
            return true;
        }
        function captureCut(owner, session, directory, paths) {
            cut = { owner, session, directory, paths };
            return true;
        }
        function pasteCut(owner, target, destination, controller) {
            if (cut.owner) {
                pastedCut = { destination, target, controller };
                return "";
            }
            return copied.owner ? "copy" : "native";
        }
        function copySelection() {
            return copied;
        }
    }

    function choose(picker, index) {
        picker.currentIndex = index;
        picker.activated(index);
    }

    function test_filenameEncodingOnlyReplacesItsOwnEndpoint() {
        const left = findChild(workspace, "sftpWorkspaceLeftEndpoint");
        const right = findChild(workspace, "sftpSavedHostPicker");
        const aBefore = hostA.closeCount;
        const bBefore = hostB.closeCount;
        const variantBefore = redecoded.closeCount;
        try {
            hostB.status = "Ready";
            hostB.path = "/fixture";
            choose(left, 1);
            choose(right, 2);
            const remote = findChild(workspace, "sftpWorkspaceRightRemoteFiles");
            const view = findChild(remote, "sftpWorkspaceViewOptions");
            const menu = findChild(remote, "sftpWorkspaceRemoteViewMenu");
            mouseClick(view);
            tryCompare(menu, "opened", true);
            findChild(remote, "sftpWorkspaceEncodingGb18030").triggered();
            tryCompare(workspace, "fileConnection", redecoded);
            compare(right.currentIndex, 2);
            compare(hostA.closeCount, aBefore);
            compare(hostB.closeCount, bBefore + 1);
        } finally {
            choose(left, 0);
            choose(right, 0);
            hostA.closeCount = aBefore;
            hostB.closeCount = bBefore;
            redecoded.closeCount = variantBefore;
            hostB.status = "Connecting";
            hostB.path = "";
        }
    }

    function test_connectionOwnership() {
        failOnWarning(/TypeError|ReferenceError|Binding loop|Unable to assign/);
        const left = findChild(workspace, "sftpWorkspaceLeftEndpoint");
        const right = findChild(workspace, "sftpSavedHostPicker");
        const local = findChild(workspace, "localFileList");
        verify(left && right && local);
        compare(local.visible, true);

        choose(right, 2);
        compare(backend.lastOpened, "b");
        compare(workspace.fileConnection, hostB);
        compare(right.currentIndex, 2);
        choose(left, 1);
        compare(backend.lastOpened, "a");
        compare(local.visible, false);
        compare(workspace.fileConnection, hostB);
        compare(hostB.closeCount, 0);
        workspace.queueRemoteCopy(hostA, hostB, "/from/fixture.txt");
        compare(backend.lastCopySource, hostA);
        compare(backend.lastCopyTarget, hostB);
        compare(backend.lastCopyPath, "/from/fixture.txt");
        const batchesBefore = backend.batches;
        workspace.queueBatch(hostB, hostA, "/from", "/to", ["/from/fixture.txt", "/from/folder"]);
        compare(backend.lastBatch.source, hostB);
        compare(backend.lastBatch.target, hostA);
        compare(backend.lastBatch.paths, ["/from/fixture.txt", "/from/folder"]);

        choose(left, 3);
        compare(backend.lastOpened, "fail");
        compare(left.currentIndex, 1);
        compare(hostA.closeCount, 0);
        compare(hostB.closeCount, 0);

        workspace.openFromTerminal("fixture-terminal", "Test terminal");
        compare(workspace.fileConnection, handoff);
        compare(backend.lastFromTerminal, true);
        compare(right.valueAt(right.currentIndex), "@terminal:fixture-terminal");
        compare(hostB.closeCount, 1);
        compare(hostA.closeCount, 0);
        choose(left, 0);
        compare(local.visible, true);
        compare(hostA.closeCount, 1);
        compare(handoff.closeCount, 0);
        choose(right, 0);
        compare(workspace.fileConnection, null);
        compare(handoff.closeCount, 1);
        compare(backend.batches, batchesBefore + 1);
    }

    function test_duplicateUsesTheSelectedLocalRowsAndTheirEndpoint() {
        failOnWarning(/TypeError|ReferenceError|Binding loop|Unable to assign/);
        const local = findChild(workspace, "sftpWorkspaceLeftLocalFiles");
        const list = findChild(local, "localFileList");
        leftLocal.entries = ["file.txt", "folder"].map(name => ({
                    name,
                    path: leftLocal.path + "/" + name,
                    directory: name === "folder",
                    size: 0
                }));
        tryVerify(() => !!list.itemAtIndex(1));
        mouseClick(list.itemAtIndex(0), 24, 20);
        mouseClick(list.itemAtIndex(1), 24, 20, Qt.LeftButton, Qt.ControlModifier);
        mouseClick(list.itemAtIndex(1), 24, 20, Qt.RightButton);
        const menu = findChild(local, "sftpWorkspaceLocalEntryMenu");
        tryCompare(menu, "visible", true);
        findChild(local, "sftpWorkspaceLocalDuplicateEntry").triggered();
        compare(backend.lastDuplicate.endpoint, leftLocal);
        compare(backend.lastDuplicate.paths, [leftLocal.path + "/file.txt", leftLocal.path + "/folder"]);
        menu.close();
        tryCompare(menu, "visible", false);
        leftLocal.entries = [];
    }

    function test_localMutationMenusCaptureTheOriginalDirectory() {
        failOnWarning(/TypeError|ReferenceError|Binding loop|Unable to assign/);
        const local = findChild(workspace, "sftpWorkspaceLeftLocalFiles");
        const path = leftLocal.path;
        const menu = findChild(local, "sftpWorkspaceLocalEntryMenu");
        const name = findChild(local, "sftpLocalNameDialog");
        const trash = findChild(local, "sftpLocalTrashDialog");
        const list = findChild(local, "localFileList");
        leftLocal.lastMutation = null;
        leftLocal.entries = [{ name: "file.txt", path: path + "/file.txt", directory: false, size: 4 }];
        try {
            findChild(local, "sftpLocalNewFolder").triggered();
            tryCompare(name, "opened", true);
            name.nameSubmitted("fresh");
            compare(leftLocal.lastMutation.directory, path);
            compare(leftLocal.lastMutation.name, "fresh");
            compare(leftLocal.lastMutation.folder, true);
            tryCompare(name, "visible", false);

            tryVerify(() => !!list.itemAtIndex(0));
            mouseClick(list.itemAtIndex(0), 24, 20, Qt.RightButton);
            tryCompare(menu, "opened", true);
            findChild(local, "sftpLocalRename").triggered();
            menu.close();
            tryCompare(name, "opened", true);
            leftLocal.path = path + "/elsewhere";
            name.nameSubmitted("ignored.txt");
            compare(leftLocal.lastMutation.name, "fresh");
            tryCompare(name, "visible", false);
            leftLocal.path = path;

            mouseClick(list.itemAtIndex(0), 24, 20, Qt.RightButton);
            tryCompare(menu, "opened", true);
            findChild(local, "sftpLocalTrash").triggered();
            menu.close();
            tryCompare(trash, "opened", true);
            compare(leftLocal.lastMutation.name, "fresh");
            mouseClick(findChild(trash, "sftpLocalTrashAccept"));
            compare(leftLocal.lastMutation.directory, path);
            compare(leftLocal.lastMutation.paths, [path + "/file.txt"]);
            tryCompare(trash, "visible", false);
        } finally {
            menu.close();
            name.close();
            trash.close();
            leftLocal.path = path;
            leftLocal.entries = [];
            leftLocal.lastMutation = null;
        }
    }

    function test_fileDragUsesTheFolderUnderThePointer() {
        failOnWarning(/TypeError|ReferenceError|Binding loop|Unable to assign/);
        const right = findChild(workspace, "sftpSavedHostPicker");
        choose(right, right.indexOfValue("@local"));
        const leftFiles = findChild(workspace, "sftpWorkspaceLeftLocalFiles");
        const rightFiles = findChild(workspace, "sftpWorkspaceRightLocalFiles");
        leftLocal.entries = [
            {
                name: "source.txt",
                path: "C:/left/source.txt",
                directory: false,
                size: 4
            },
            {
                name: "second.txt",
                path: "C:/left/second.txt",
                directory: false,
                size: 4
            }
        ];
        rightLocal.entries = [
            {
                name: "folder",
                path: "C:/right/folder",
                directory: true,
                size: 0
            }
        ];
        const leftList = findChild(leftFiles, "localFileList");
        const rightList = findChild(rightFiles, "localFileList");
        tryVerify(() => !!leftList.itemAtIndex(1) && !!rightList.itemAtIndex(0));
        const source = leftList.itemAtIndex(0).mapToItem(workspace, 30, 24);
        const second = leftList.itemAtIndex(1).mapToItem(workspace, 30, 24);
        const target = rightList.itemAtIndex(0).mapToItem(workspace, 40, 24);

        mouseClick(workspace, source.x, source.y);
        mouseClick(workspace, second.x, second.y, Qt.LeftButton, Qt.ControlModifier);
        compare(leftFiles.selectedPaths, ["C:/left/source.txt", "C:/left/second.txt"]);
        mousePress(workspace, source.x, source.y);
        mouseMove(workspace, source.x + 30, source.y, 15, Qt.LeftButton);
        tryVerify(() => workspace.fileDrag !== null);
        leftFiles.selectRow(1, Qt.NoModifier);
        mouseMove(workspace, target.x, target.y, 15, Qt.LeftButton);
        tryCompare(rightFiles.workspacePage, "dropHighlightPath", "C:/right/folder");
        mouseRelease(workspace, target.x, target.y);
        tryVerify(() => backend.lastBatch !== null);
        compare(backend.lastBatch.source, leftLocal);
        compare(backend.lastBatch.target, rightLocal);
        compare(backend.lastBatch.directory, "C:/left");
        compare(backend.lastBatch.destination, "C:/right/folder");
        compare(backend.lastBatch.paths, ["C:/left/source.txt", "C:/left/second.txt"]);
        compare(rightFiles.workspacePage.dropHighlightPath, "");

        leftLocal.entries = [];
        rightLocal.entries = [];
        choose(right, 0);
    }

    function test_fileClipboardCopiesBetweenLocalPanesWithListFocus() {
        failOnWarning(/TypeError|ReferenceError|Binding loop|Unable to assign/);
        const right = findChild(workspace, "sftpSavedHostPicker");
        choose(right, right.indexOfValue("@local"));
        const leftFiles = findChild(workspace, "sftpWorkspaceLeftLocalFiles");
        const rightFiles = findChild(workspace, "sftpWorkspaceRightLocalFiles");
        const leftClipboard = findChild(leftFiles, "sftpWorkspaceLocalClipboard");
        const rightClipboard = findChild(rightFiles, "sftpWorkspaceLocalClipboard");
        leftClipboard.internalClipboard = internalFileClipboard;
        rightClipboard.internalClipboard = internalFileClipboard;
        internalFileClipboard.copied = ({});
        internalFileClipboard.cut = ({});
        leftLocal.entries = [{ name: "file.txt", path: "C:/left/file.txt", directory: false, size: 4 }];
        rightLocal.entries = [{ name: "folder", path: "C:/right/folder", directory: true, size: 0 }];
        const leftList = findChild(leftFiles, "localFileList");
        const rightList = findChild(rightFiles, "localFileList");
        try {
            tryVerify(() => !!leftList.itemAtIndex(0) && !!rightList.itemAtIndex(0));
            const leftInput = findChild(leftFiles, "sftpWorkspaceLocalPath");
            verify(leftFiles.focusPath());
            tryCompare(leftInput, "activeFocus", true);
            keyClick(Qt.Key_C, Qt.ControlModifier);
            keyClick(Qt.Key_X, Qt.ControlModifier);
            verify(!internalFileClipboard.copied.owner);
            verify(!internalFileClipboard.cut.owner);
            mouseClick(leftList.itemAtIndex(0), 28, 24);
            keyClick(Qt.Key_C, Qt.ControlModifier);
            compare(internalFileClipboard.copied.owner, leftLocal);
            compare(internalFileClipboard.copied.session, null);
            compare(internalFileClipboard.copied.paths, ["C:/left/file.txt"]);
            mouseClick(rightList.itemAtIndex(0), 28, 24);
            keyClick(Qt.Key_V, Qt.ControlModifier);
            compare(backend.lastBatch.source, leftLocal);
            compare(backend.lastBatch.target, rightLocal);
            compare(backend.lastBatch.destination, "C:/right/folder");
            compare(backend.lastBatch.paths, ["C:/left/file.txt"]);
            mouseClick(leftList.itemAtIndex(0), 28, 24);
            keyClick(Qt.Key_X, Qt.ControlModifier);
            compare(internalFileClipboard.cut.owner, leftLocal);
            compare(internalFileClipboard.cut.session, null);
            compare(internalFileClipboard.cut.paths, ["C:/left/file.txt"]);
            mouseClick(rightList.itemAtIndex(0), 28, 24);
            keyClick(Qt.Key_V, Qt.ControlModifier);
            compare(internalFileClipboard.pastedCut.destination, rightLocal);
            compare(internalFileClipboard.pastedCut.target, "C:/right/folder");
            compare(internalFileClipboard.pastedCut.controller, backend);
        } finally {
            leftClipboard.internalClipboard = SftpInternalClipboard;
            rightClipboard.internalClipboard = SftpInternalClipboard;
            internalFileClipboard.copied = ({});
            internalFileClipboard.cut = ({});
            internalFileClipboard.pastedCut = ({});
            leftLocal.entries = [];
            rightLocal.entries = [];
            choose(right, 0);
        }
    }

    function test_rightLocalOwnsPathAndTransferDirection() {
        failOnWarning(/TypeError|ReferenceError|Binding loop|Unable to assign/);
        const left = findChild(workspace, "sftpWorkspaceLeftEndpoint");
        const right = findChild(workspace, "sftpSavedHostPicker");
        choose(right, right.indexOfValue("@local"));
        const leftFiles = findChild(workspace, "sftpWorkspaceLeftLocalFiles");
        const rightFiles = findChild(workspace, "sftpWorkspaceRightLocalFiles");
        verify(leftFiles && rightFiles);
        verify(leftFiles.visible && rightFiles.visible);
        compare(leftFiles.fileBrowser.path, "C:/left");
        compare(rightFiles.fileBrowser.path, "C:/right");
        rightLocal.path = "C:/right/next";
        compare(leftFiles.fileBrowser.path, "C:/left");

        hostA.path = "/remote";
        choose(left, left.indexOfValue("a"));
        const remoteFiles = findChild(workspace, "sftpWorkspaceLeftRemoteFiles");
        verify(remoteFiles?.canDownload);
        remoteFiles.downloadRequested(["/remote/file.txt"]);
        compare(backend.lastBatch.source, hostA);
        compare(backend.lastBatch.target, rightLocal);
        compare(backend.lastBatch.destination, "C:/right/next");
        compare(backend.lastBatch.paths, ["/remote/file.txt"]);
        rightFiles.uploadRequested(["C:/right/next/file.txt"]);
        compare(backend.lastBatch.source, rightLocal);
        compare(backend.lastBatch.target, hostA);
        compare(backend.lastBatch.destination, "/remote");
        compare(backend.lastBatch.paths, ["C:/right/next/file.txt"]);

        choose(right, 0);
        verify(!rightFiles.visible);
        choose(right, right.indexOfValue("@local"));
        compare(rightFiles.fileBrowser.path, "C:/right/next");
        choose(left, 0);
        choose(right, 0);
    }

    function test_pathKeysAffectOnlyTheFocusedFilePane() {
        failOnWarning(/TypeError|ReferenceError|Binding loop|Unable to assign/);
        const left = findChild(workspace, "sftpWorkspaceLeftSide");
        const right = findChild(workspace, "sftpWorkspaceRightSide");
        const leftPicker = findChild(left.activePage, "sftpWorkspaceLeftEndpoint");
        const rightPicker = findChild(right.activePage, "sftpSavedHostPicker");
        choose(rightPicker, rightPicker.indexOfValue("@local"));
        const leftPath = findChild(left.activePage, "sftpWorkspaceLocalPath");
        const rightPath = findChild(right.activePage, "sftpWorkspaceLocalPath");
        verify(leftPath && rightPath);

        leftPicker.forceActiveFocus();
        keyClick(Qt.Key_L, Qt.ControlModifier);
        verify(leftPath.activeFocus);
        compare(leftPath.selectedText, leftLocal.path);
        compare(rightPath.activeFocus, false);
        keyClick(Qt.Key_X);
        verify(leftPath.text !== leftLocal.path);
        keyClick(Qt.Key_Escape);
        compare(leftPath.text, leftLocal.path);
        compare(leftPath.activeFocus, false);
        compare(rightPath.text, rightLocal.path);

        rightPicker.forceActiveFocus();
        keyClick(Qt.Key_L, Qt.ControlModifier);
        verify(rightPath.activeFocus);
        compare(rightPath.selectedText, rightLocal.path);
        compare(leftPath.activeFocus, false);
        keyClick(Qt.Key_Escape);
        compare(rightPath.activeFocus, false);
        choose(rightPicker, 0);
    }

    function test_localCopyButtonsUseTheOtherActivePane() {
        failOnWarning(/TypeError|ReferenceError|Binding loop|Unable to assign/);
        const left = findChild(workspace, "sftpWorkspaceLeftSide");
        const right = findChild(workspace, "sftpWorkspaceRightSide");
        const rightPicker = findChild(right.activePage, "sftpSavedHostPicker");
        choose(rightPicker, rightPicker.indexOfValue("@local"));
        leftLocal.entries = [
            {
                name: "fixture.txt",
                path: leftLocal.path + "/fixture.txt",
                directory: false,
                size: 7
            }
        ];
        rightLocal.entries = [
            {
                name: "Folder",
                path: rightLocal.path + "/Folder",
                directory: true,
                size: 0
            }
        ];
        const closeRows = () => {
            leftLocal.entries = [];
            rightLocal.entries = [];
            choose(rightPicker, 0);
        };
        const clickCopy = page => {
            const address = findChild(page, "sftpWorkspaceLocalPath");
            let button;
            tryVerify(() => {
                button = findChild(page, "sftpCopyLocalToOtherPane");
                return button?.visible && button.mapToItem(workspace, 0, 0).y > address.mapToItem(workspace, 0, address.height).y;
            });
            mouseClick(button);
        };

        clickCopy(left.activePage);
        compare(backend.lastBatch.source, leftLocal);
        compare(backend.lastBatch.target, rightLocal);
        compare(backend.lastBatch.paths, [leftLocal.path + "/fixture.txt"]);

        clickCopy(right.activePage);
        compare(backend.lastBatch.source, rightLocal);
        compare(backend.lastBatch.target, leftLocal);
        compare(backend.lastBatch.paths, [rightLocal.path + "/Folder"]);
        closeRows();
    }

    function test_localSelectionQueuesOnlyTheRequestedGroup() {
        failOnWarning(/TypeError|ReferenceError|Binding loop|Unable to assign/);
        const left = findChild(workspace, "sftpWorkspaceLeftSide");
        const right = findChild(workspace, "sftpWorkspaceRightSide");
        const picker = findChild(right.activePage, "sftpSavedHostPicker");
        choose(picker, picker.indexOfValue("@local"));
        const view = findChild(left.activePage, "sftpWorkspaceLeftLocalFiles");
        const list = findChild(view, "localFileList");
        const originalDirectory = leftLocal.path;
        leftLocal.entries = ["a.txt", "b.txt", "c.txt"].map(name => ({
                    name: name,
                    path: originalDirectory + "/" + name,
                    directory: false,
                    size: 7
                }));
        function rowAt(index) {
            tryVerify(() => !!list.itemAtIndex(index));
            return list.itemAtIndex(index);
        }
        const a = originalDirectory + "/a.txt";
        const b = originalDirectory + "/b.txt";
        const c = originalDirectory + "/c.txt";

        mouseClick(rowAt(0), 35, 20);
        compare(view.selectedPaths, [a]);
        compare(leftLocal.openedPath, "");
        mouseClick(rowAt(2), 35, 20, Qt.LeftButton, Qt.ControlModifier);
        compare(view.selectedPaths, [a, c]);
        mouseClick(rowAt(1), 35, 20, Qt.LeftButton, Qt.ShiftModifier);
        compare(view.selectedPaths, [b, c]);

        const selectedCopy = findChild(rowAt(1), "sftpCopyLocalToOtherPane");
        mouseClick(selectedCopy);
        compare(backend.lastBatch.paths, [b, c]);
        mouseClick(findChild(rowAt(0), "sftpCopyLocalToOtherPane"));
        compare(backend.lastBatch.paths, [a]);
        compare(view.selectedPaths, [b, c]);

        mouseClick(rowAt(0), 35, 20);
        keyClick(Qt.Key_A, Qt.ControlModifier);
        compare(view.selectedPaths, [a, b, c]);
        mouseDoubleClickSequence(rowAt(1), 35, 20);
        compare(leftLocal.openedPath, b);
        leftLocal.path = originalDirectory + "/other";
        compare(view.selectedPaths, []);

        leftLocal.path = originalDirectory;
        leftLocal.entries = [];
        choose(picker, 0);
    }

    function test_sshSelectionDoesNotActivateTerminal() {
        failOnWarning(/TypeError|ReferenceError|Binding loop|Unable to assign/);
        const left = findChild(workspace, "sftpWorkspaceLeftEndpoint");
        const right = findChild(workspace, "sftpSavedHostPicker");
        const a = {
            id: "tab-a",
            sessionId: "session-a",
            title: "A",
            identity: "a.invalid"
        };
        const b = {
            id: "tab-b",
            sessionId: "session-b",
            title: "B",
            identity: "b.invalid"
        };
        backend.activeTerminalTabId = "other-tab";
        backend.sftpTerminalSources = [a, b];
        verify(left.indexOfValue("@terminal:session-a") >= 0);
        choose(left, left.indexOfValue("@terminal:session-a"));
        compare(backend.lastOpened, "session-a");
        compare(backend.lastFromTerminal, true);
        choose(right, right.indexOfValue("@terminal:session-b"));
        compare(backend.lastOpened, "session-b");
        compare(workspace.fileConnection, terminalB);
        compare(terminalA.closeCount, 0);
        compare(backend.activeTerminalTabId, "other-tab");
        compare(backend.terminalActivations, 0);

        backend.sftpTerminalSources = [a];
        compare(right.valueAt(right.currentIndex), "@terminal:session-b");
        compare(workspace.fileConnection, terminalB);
        compare(terminalB.closeCount, 0);
        choose(left, 0);
        compare(terminalA.closeCount, 1);
        compare(terminalB.closeCount, 0);
        choose(right, 0);
        compare(terminalB.closeCount, 1);
        backend.sftpTerminalSources = [];
    }

    function test_localCopyPathsUsesTheOriginalWindowSelection() {
        const left = findChild(workspace, "sftpWorkspaceLeftSide").activePage;
        const pane = findChild(left, "sftpWorkspaceLeftLocalFiles");
        const list = findChild(pane, "localFileList");
        const menu = findChild(pane, "sftpWorkspaceLocalEntryMenu");
        const directory = left.localBrowser.path;
        const a = directory + "/one.txt";
        const b = directory + "/两 个.txt";
        const previousBatches = backend.batches;
        left.localBrowser.entries = [{ name: "one.txt", path: a, size: 2 }, { name: "两 个.txt", path: b, size: 3 }];
        try {
            tryVerify(() => !!list.itemAtIndex(1));
            mouseClick(list.itemAtIndex(0), 30, 20);
            mouseClick(list.itemAtIndex(1), 30, 20, Qt.LeftButton, Qt.ControlModifier);
            mouseClick(list.itemAtIndex(1), 30, 20, Qt.RightButton);
            tryCompare(menu, "opened", true);
            const action = findChild(menu, "sftpWorkspaceLocalCopyPaths");
            verify(action.enabled);
            left.localBrowser.path = directory + "/other";
            verify(!action.enabled);
            left.localBrowser.path = directory;
            verify(action.enabled);
            action.triggered();
            compare(backend.lastCopiedPaths.paths, [a, b]);
            compare(backend.lastCopiedPaths.local, true);
            compare(backend.batches, previousBatches);
        } finally {
            menu.close();
            tryCompare(menu, "visible", false);
            left.localBrowser.path = directory;
            left.localBrowser.entries = [];
            backend.lastCopiedPaths = null;
        }
    }

    function test_localExternalDropAndClipboardCopyKeepTheirTarget() {
        const left = findChild(workspace, "sftpWorkspaceLeftSide").activePage;
        const pane = findChild(left, "sftpWorkspaceLeftLocalFiles");
        const list = findChild(pane, "localFileList");
        const area = findChild(pane, "sftpWorkspaceLocalExternalDrop");
        const clipboard = findChild(pane, "sftpWorkspaceLocalClipboard");
        const directory = left.localBrowser.path;
        const folder = directory + "/Folder";
        const url = "file:///C:/fixtures/%E5%A4%96%E9%83%A8%20%23.txt";
        left.localBrowser.entries = [{ name: "Folder", path: folder, directory: true, size: 0 }];
        try {
            tryVerify(() => area.visible && !!list.itemAtIndex(0));
            const point = list.itemAtIndex(0).mapToItem(area, 24, 20);
            const drop = {
                x: point.x,
                y: point.y,
                urls: [url],
                hasUrls: true,
                supportedActions: Qt.CopyAction | Qt.MoveAction,
                action: null,
                accept(action) {
                    this.action = action;
                }
            };
            area.finishDrop(drop);
            compare(drop.action, Qt.CopyAction);
            compare(backend.lastExternal.target, left.localBrowser);
            compare(backend.lastExternal.directory, folder);
            compare(backend.lastExternal.urls, [url]);
            backend.lastExternal = null;
            verify(clipboard.requestPaste(folder, ""));
            clipboard.fileClipboard.filesReady([{ label: "外部 #.txt", url }], "");
            tryCompare(clipboard, "opened", true);
            compare(clipboard.targetDirectory, folder);
            left.localBrowser.path = directory + "/different";
            verify(!clipboard.originAvailable);
            clipboard.submit();
            compare(backend.lastExternal, null);
            clipboard.close();
            tryCompare(clipboard, "visible", false);

            left.localBrowser.path = directory;
            verify(clipboard.requestPaste(directory, ""));
            clipboard.fileClipboard.filesReady([{ label: "外部 #.txt", url }], "");
            tryCompare(clipboard, "opened", true);
            clipboard.submit();
            compare(backend.lastExternal.target, left.localBrowser);
            compare(backend.lastExternal.directory, directory);
            compare(backend.lastExternal.urls, [url]);
        } finally {
            clipboard.close();
            tryCompare(clipboard, "visible", false);
            left.localBrowser.path = directory;
            left.localBrowser.entries = [];
            backend.lastExternal = null;
        }
    }

    function test_localFilterLimitsSelectionWithoutChangingDirectory() {
        const left = findChild(workspace, "sftpWorkspaceLeftSide").activePage;
        const pane = findChild(left, "sftpWorkspaceLeftLocalFiles");
        const list = findChild(pane, "localFileList");
        const search = findChild(pane, "sftpWorkspaceLocalSearch");
        const options = findChild(pane, "sftpWorkspaceLocalViewOptions");
        const menu = findChild(pane, "sftpWorkspaceLocalViewMenu");
        const directory = left.localBrowser.path;
        const note = directory + "/Note.txt";
        const report = directory + "/Report.txt";
        const hidden = directory + "/.hidden";
        left.localBrowser.entries = [{ name: "Note.txt", path: note, size: 1 }, { name: "Report.txt", path: report, size: 1 }, { name: ".hidden", path: hidden, size: 1, hidden: true }];
        try {
            tryCompare(list, "count", 2);
            list.forceActiveFocus();
            keyClick(Qt.Key_A, Qt.ControlModifier);
            compare(pane.selectedPaths, [note, report]);
            mouseClick(search);
            const filter = findChild(pane, "sftpWorkspaceLocalFilter");
            tryCompare(filter, "activeFocus", true);
            keyClick(Qt.Key_N);
            tryCompare(list, "count", 1);
            compare(pane.selectedPaths, [note]);
            keyClick(Qt.Key_Escape);
            tryCompare(list, "count", 2);
            compare(pane.selectedPaths, [note]);
            mouseClick(options);
            tryCompare(menu, "opened", true);
            findChild(pane, "sftpLocalShowHidden").triggered();
            tryCompare(list, "count", 3);
            menu.close();
            tryCompare(menu, "visible", false);
            mouseClick(options);
            tryCompare(menu, "opened", true);
            findChild(pane, "sftpLocalCompactRows").triggered();
            verify(pane.compactRows);
            compare(left.localBrowser.path, directory);
        } finally {
            menu.close();
            pane.filterVisible = false;
            pane.filterText = "";
            pane.showHidden = false;
            pane.compactRows = false;
            left.localBrowser.entries = [];
        }
    }

    function test_localNavigationTargetsOnlyTheOwningPane() {
        const left = findChild(workspace, "sftpWorkspaceLeftSide").activePage;
        const right = findChild(workspace, "sftpWorkspaceRightSide").activePage;
        const back = findChild(left, "sftpWorkspaceLocalBack");
        const forward = findChild(left, "sftpWorkspaceLocalForward");
        verify(back && forward);
        verify(!back.enabled && !forward.enabled);
        left.localBrowser.canGoBack = true;
        left.localBrowser.canGoForward = true;
        mouseClick(back);
        compare(left.localBrowser.lastNavigation, "back");
        mouseClick(forward);
        compare(left.localBrowser.lastNavigation, "forward");
        compare(right.localBrowser.lastNavigation, "");
        left.localBrowser.canGoBack = false;
        left.localBrowser.canGoForward = false;
        left.localBrowser.lastNavigation = "";
    }

    function test_tabsKeepTheirOwnConnectionsAndTrustPrompt() {
        failOnWarning(/TypeError|ReferenceError|Binding loop|Unable to assign/);
        const left = findChild(workspace, "sftpWorkspaceLeftSide");
        const right = findChild(workspace, "sftpWorkspaceRightSide");
        const first = left.activePage;
        const firstPicker = findChild(first, "sftpWorkspaceLeftEndpoint");
        const firstLocal = first.localBrowser;
        const originalPath = firstLocal.path;
        const rightBefore = right.activePage;
        const oldA = hostA.closeCount;
        const oldB = hostB.closeCount;
        choose(firstPicker, firstPicker.indexOfValue("a"));

        const newTabButton = findChild(left, "sftpNewFileTab");
        verify(newTabButton && newTabButton.visible);
        mouseClick(newTabButton);
        compare(left.tabCount, 2);
        const second = left.activePage;
        verify(second !== first && second.localBrowser !== firstLocal);
        compare(second.localBrowser.path, "C:/fresh");
        compare(first.localBrowser.path, originalPath);
        compare(first.visible, false);
        compare(right.activePage, rightBefore);
        const secondPicker = findChild(second, "sftpWorkspaceLeftEndpoint");
        choose(secondPicker, secondPicker.indexOfValue("b"));

        hostA.hostKeyConfirmationRequired("a.invalid", "mock", "fixture fingerprint");
        const prompt = findChild(first, "hostKeyPromptPanel");
        verify(prompt);
        compare(prompt.visible, false);
        compare(hostA.closeCount, oldA);
        left.selectTab(0);
        compare(left.activePage, first);
        tryCompare(prompt, "visible", true);
        compare(second.visible, false);
        compare(hostB.closeCount, oldB);

        tryCompare(findChild(left, "sftpFileTabStrip"), "contentX", 0);
        const closeFirst = findChild(left, "sftpCloseFileTab0");
        verify(closeFirst && closeFirst.visible);
        const closeSecond = findChild(left, "sftpCloseFileTab1");
        verify(closeSecond && closeSecond.visible);
        tryVerify(() => closeSecond.mapToItem(fixture, 14, 14).x > closeFirst.mapToItem(fixture, 14, 14).x);
        mouseClick(closeFirst);
        tryCompare(hostA, "closeCount", oldA + 1);
        compare(hostB.closeCount, oldB);
        compare(left.activePage, second);
        mouseClick(findChild(left, "sftpCloseFileTab0"));
        compare(left.tabCount, 1);
        verify(left.activePage !== second);
        compare(left.activePage.connection, null);
        tryCompare(hostB, "closeCount", oldB + 1);
        compare(right.activePage, rightBefore);
    }
}
