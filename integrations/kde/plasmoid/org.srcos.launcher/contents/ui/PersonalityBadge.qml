import QtQuick
import QtQuick.Controls as QQC2
import QtQuick.Layouts
import org.kde.kirigami as Kirigami

// A small coloured chip naming the personality. Colours match
// integrations/shared/srcos-personalities.ini and the fastfetch logo.
Item {
    id: badge

    property string personality: ""

    readonly property var colours: ({
        "native": "#ebeef5",
        "linux": "#ffc400",
        "win32": "#0078d7",
        "darwin": "#c8d4e0",
        "android": "#3ddc84"
    })
    readonly property var labels: ({
        "native": "native",
        "linux": "linux",
        "win32": "windows",
        "darwin": "macOS",
        "android": "android"
    })
    readonly property var ink: ({
        "native": "#101014",
        "linux": "#101014",
        "win32": "#ffffff",
        "darwin": "#101014",
        "android": "#08210f"
    })
    readonly property color chipColour: colours[personality] || "#8a8a92"
    readonly property color inkColour: ink[personality] || "#ffffff"

    implicitWidth: label.implicitWidth + Kirigami.Units.smallSpacing * 2
    implicitHeight: label.implicitHeight + Kirigami.Units.smallSpacing

    Rectangle {
        anchors.fill: parent
        radius: height / 2
        color: badge.chipColour
        opacity: 0.92
    }

    QQC2.Label {
        id: label
        anchors.centerIn: parent
        text: labels[personality] || personality
        color: badge.inkColour
        font.pixelSize: Math.max(8, Kirigami.Theme.smallFont.pixelSize - 1)
        font.weight: Font.DemiBold
    }
}
