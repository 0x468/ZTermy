import QtQuick
import QtTest
import Ztermy

TestCase {
    id: fixture

    name: "SftpArchiveDialog"
    visible: true
    width: 840
    height: 600
    when: windowShown

    QtObject {
        id: owner

        property var lastPaths: []
        property string lastName: ""
        property int cancelled: 0
        property int requests: 0
        signal runningChanged(bool running)
        signal archiveFinished(double id, string reason)
        function beginArchive(paths, name) {
            lastPaths = paths;
            lastName = name;
            ++requests;
            return 17;
        }
        function cancelArchive(requestId) {
            cancelled = requestId;
        }
    }
    QtObject {
        id: replacement
    }
    SftpArchiveDialog {
        id: dialog

        session: owner
        directory: "/fixture"
    }
    SignalSpy {
        id: refreshed

        target: dialog
        signalName: "archiveCreated"
    }

    function init() {
        dialog.session = owner;
        dialog.directory = "/fixture";
        owner.requests = 0;
        owner.cancelled = 0;
        refreshed.clear();
    }

    function test_cancelUsesOriginalRequestAndRetainsTheName() {
        failOnWarning(/TypeError|ReferenceError|Binding loop|Unable to assign/);
        verify(!dialog.canArchive(["/fixture/a", "/another/b"]));
        const paths = ["/fixture/a", "/fixture/b"];
        dialog.present(paths, "a");
        tryCompare(dialog, "opened", true);
        paths[0] = "/another/a";
        const field = findChild(dialog.contentItem, "sftpTarNameField");
        const create = findChild(dialog.contentItem, "sftpTarCreate");
        const cancel = findChild(dialog.contentItem, "sftpTarCancel");
        verify(field && create && cancel);
        field.text = "review.tar.gz";
        mouseClick(create);
        compare(owner.lastPaths, ["/fixture/a", "/fixture/b"]);
        compare(owner.lastName, "review.tar.gz");
        verify(!create.enabled);
        owner.archiveFinished(99, "");
        verify(dialog.busy);
        mouseClick(cancel);
        compare(owner.cancelled, 17);
        verify(!cancel.enabled);
        owner.archiveFinished(17, "cancelled");
        verify(!dialog.busy && create.enabled);
        compare(field.text, "review.tar.gz");
        compare(refreshed.count, 0);
        mouseClick(cancel);
        tryCompare(dialog, "visible", false);
    }

    function test_formatChangePreservesNameAndFixesExtension() {
        dialog.present(["/fixture/a"], "a");
        tryCompare(dialog, "opened", true);
        const field = findChild(dialog.contentItem, "sftpTarNameField");
        const format = findChild(dialog.contentItem, "sftpArchiveFormat");
        compare(field.text, "a.tar.gz");
        field.text = "中文 archive.tar.gz";
        format.currentIndex = 1;
        format.activated(1);
        compare(field.text, "中文 archive.zip");
        dialog.submit();
        compare(owner.lastName, "中文 archive.zip");
        verify(!format.enabled);
        owner.archiveFinished(17, "compression-unavailable");
        verify(format.enabled);
        format.currentIndex = 2;
        format.activated(2);
        compare(field.text, "中文 archive.tar");
        dialog.submit();
        compare(owner.lastName, "中文 archive.tar");
        owner.archiveFinished(17, "");
        tryCompare(dialog, "visible", false);
    }

    function test_neverRetargetsAndRefreshesOnlyTheOriginalView() {
        dialog.present(["/fixture/a"], "a");
        tryCompare(dialog, "opened", true);
        dialog.session = replacement;
        dialog.submit();
        compare(owner.requests, 0);
        dialog.session = owner;
        dialog.submit();
        compare(owner.requests, 1);
        dialog.directory = "/another";
        owner.archiveFinished(17, "");
        tryCompare(dialog, "visible", false);
        compare(refreshed.count, 0);

        dialog.directory = "/fixture";
        dialog.present(["/fixture/b"], "b");
        tryCompare(dialog, "opened", true);
        dialog.submit();
        owner.archiveFinished(17, "");
        tryCompare(dialog, "visible", false);
        compare(refreshed.count, 1);
    }
}
