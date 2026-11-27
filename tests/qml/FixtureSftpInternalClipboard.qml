pragma Singleton

import QtQuick

QtObject {
    signal cutFinished(var session, string source, string target, bool complete)
    signal crossCutFinished(var owner, string directory, bool complete, var paths)

    function captureCut(owner, session, directory, paths) {
        return false;
    }

    function pasteCut(session, target) {
        return "native";
    }
}
