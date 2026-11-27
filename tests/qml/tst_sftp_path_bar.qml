import QtQuick
import QtTest
import Ztermy

TestCase {
    id: fixture

    name: "SftpPathBar"
    width: 640
    height: 360
    visible: true
    when: windowShown

    SftpPathBar {
        id: bar

        width: 320
        path: "/"
        inputObjectName: "fixturePath"
        inputLabel: "Path"
    }

    SignalSpy {
        id: navigation
        target: bar
        signalName: "navigate"
    }

    function init() {
        bar.path = "/";
        bar.localPath = false;
        bar.width = 320;
        navigation.clear();
    }

    function test_localRootsAndRemoteBackslashes() {
        bar.localPath = true;
        bar.path = "C:/some/folder";
        compare(bar.segments.map(segment => segment.path), ["C:/", "C:/some", "C:/some/folder"]);
        bar.path = "\\\\host\\share\\project";
        compare(bar.segments.map(segment => segment.path), ["//host/share", "//host/share/project"]);
        bar.localPath = false;
        bar.path = "/a\\b/目录";
        compare(bar.segments.map(segment => segment.path), ["/", "/a\\b", "/a\\b/目录"]);
    }

    function test_clicksParentAndKeepsDeepAncestorsAtNarrowWidth() {
        bar.path = "/home/目录/files";
        let crumb;
        tryVerify(() => !!(crumb = findChild(bar, "fixturePathSegment1")));
        compare(crumb.text, "目录");
        const tail = findChild(bar, "fixturePathSegment2");
        tryVerify(() => crumb.width > 0 && crumb.x + crumb.width <= tail.x);
        mouseClick(crumb);
        compare(navigation.count, 1);
        compare(navigation.signalArguments[0][0], "/home/目录");

        bar.width = 136;
        const overflow = findChild(bar, "fixturePathParents");
        const menu = findChild(bar, "fixturePathParentsMenu");
        tryCompare(overflow, "visible", true);
        tryVerify(() => {
            const leaf = findChild(bar, "fixturePathSegment0");
            return overflow.width > 0 && overflow.height > 0 && leaf.x >= overflow.x + overflow.width;
        });
        mouseClick(overflow);
        tryCompare(menu, "opened", true);
        tryCompare(menu, "count", 3);
        menu.itemAt(0).triggered();
        compare(navigation.signalArguments[1][0], "/");
        menu.close();
        tryCompare(menu, "visible", false);
    }

    function test_editAndCancelDoNotNavigateImplicitly() {
        bar.path = "/original";
        verify(bar.focusPath());
        const editor = findChild(bar, "fixturePath");
        tryCompare(editor, "activeFocus", true);
        compare(editor.selectedText, "/original");
        editor.text = "/discard";
        keyClick(Qt.Key_Escape);
        compare(navigation.count, 0);
        compare(editor.text, "/original");
        verify(!editor.visible);

        mouseClick(findChild(bar, "fixturePathEdit"));
        tryCompare(editor, "activeFocus", true);
        editor.text = "/chosen";
        keyClick(Qt.Key_Return);
        compare(navigation.count, 1);
        compare(navigation.signalArguments[0][0], "/chosen");
    }
}
