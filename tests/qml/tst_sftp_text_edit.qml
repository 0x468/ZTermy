import QtQuick
import QtTest
import Ztermy

TestCase {
    id: fixture

    name: "SftpTextEditDialog"
    visible: true
    width: 840
    height: 600
    when: windowShown

    QtObject {
        id: original

        property int saves: 0
        property int closes: 0
        property string submitted: ""
        signal textEditReady(string text)
        signal textEditFailed(string reason)
        signal textEditSaved
        signal runningChanged(bool running)

        function beginTextEdit(path) {
            return path === "/fixture/notes";
        }
        function saveTextEdit(text) {
            ++saves;
            submitted = text;
            return true;
        }
        function closeTextEdit() {
            ++closes;
        }
    }

    SftpTextEditDialog {
        id: dialog

        session: original
    }

    function test_keepsDraftAndNeverRetargetsSave() {
        failOnWarning(/TypeError|ReferenceError|Binding loop|Unable to assign/);
        dialog.present("/fixture/notes", "notes");
        tryCompare(dialog, "opened", true);
        original.textEditReady("original");
        const draft = findChild(dialog.contentItem, "sftpTextDraft");
        verify(draft);
        compare(draft.text, "original");
        compare(original.saves, 0);
        draft.text = "my draft";
        verify(dialog.modified);

        dialog.save();
        compare(original.saves, 1);
        compare(original.submitted, "my draft");
        original.textEditFailed("changed");
        compare(draft.text, "my draft");
        verify(dialog.modified);
        compare(dialog.saving, false);

        dialog.session = null;
        dialog.save();
        compare(original.saves, 1);
        dialog.requestDismiss();
        const prompt = findChild(dialog, "sftpEditDiscardPrompt");
        verify(prompt);
        tryCompare(prompt, "opened", true);
        prompt.reject();
        tryCompare(prompt, "visible", false);
        compare(draft.text, "my draft");
        dialog.requestDismiss();
        tryCompare(prompt, "opened", true);
        prompt.accept();
        tryCompare(dialog, "visible", false);
        compare(original.closes, 1);
        compare(original.saves, 1);
    }
}
