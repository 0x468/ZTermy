import QtQuick
import QtTest
import Ztermy

TestCase {
    id: fixture

    name: "SftpExternalEditDialog"
    visible: true
    width: 840
    height: 600
    when: windowShown

    QtObject {
        id: origin

        property int opens: 0
        property int uploads: 0
        property int closes: 0
        property bool chooser: false
        property bool refuse: false
        signal externalEditReady(string path)
        signal externalEditFailed(string reason)
        signal externalEditSaved
        signal runningChanged(bool running)

        function beginExternalEdit(path) {
            return !refuse && path === "/fixture/file.txt";
        }
        function launchExternalEdit(choose) {
            ++opens;
            chooser = choose;
            return true;
        }
        function uploadExternalEdit() {
            ++uploads;
            return true;
        }
        function closeExternalEdit() {
            ++closes;
        }
    }
    QtObject {
        id: replacement
    }

    SftpExternalEditDialog {
        id: dialog

        session: origin
    }

    function test_opensWithChooserButUploadsOnlyOnRequest() {
        failOnWarning(/TypeError|ReferenceError|Binding loop|Unable to assign/);
        dialog.present("/fixture/file.txt", "file.txt", true);
        tryCompare(dialog, "opened", true);
        verify(dialog.loading);
        compare(origin.opens, 0);
        origin.externalEditReady("C:/isolated/working-copy.txt");
        compare(origin.opens, 1);
        compare(origin.chooser, true);
        compare(origin.uploads, 0);

        const button = findChild(dialog.contentItem, "sftpExternalUpload");
        verify(button);
        mouseClick(button);
        compare(origin.uploads, 1);
        verify(dialog.saving);
        origin.externalEditFailed("changed");
        compare(dialog.errorReason, "changed");
        compare(dialog.localPath, "C:/isolated/working-copy.txt");
        verify(button.enabled);

        dialog.session = replacement;
        verify(!button.enabled);
        dialog.upload();
        compare(origin.uploads, 1);
        origin.runningChanged(false);
        compare(dialog.localPath, "C:/isolated/working-copy.txt");
        compare(origin.opens, 1);
        dialog.close();
        tryCompare(dialog, "visible", false);
        compare(origin.closes, 0);
    }

    function test_rejectedStartDoesNotCloseAnotherDraft() {
        dialog.session = origin;
        origin.refuse = true;
        dialog.present("/fixture/file.txt", "file.txt", false);
        tryCompare(dialog, "opened", true);
        compare(dialog.errorReason, "failed");
        dialog.close();
        tryCompare(dialog, "visible", false);
        compare(origin.closes, 0);
        origin.refuse = false;
    }
}
