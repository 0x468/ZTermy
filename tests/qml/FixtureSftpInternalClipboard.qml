pragma Singleton

import QtQuick

QtObject {
    signal cutFinished(var session, string source, string target, bool complete)

    function captureCut(session, directory, paths) {
        return false;
    }

    function pasteCut(session, target) {
        return "native";
    }
}
