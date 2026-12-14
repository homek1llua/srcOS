import QtQuick
import QtQuick.Controls as QQC2
import QtQuick.Layouts
import org.kde.plasma.core as PlasmaCore
import org.kde.plasma.plasmoid
import org.kde.kirigami as Kirigami

// The srcOS launcher: every installed `.srcapp`, its personality, and a click
// that routes through `srcos://app/<id>` (so the same path works for KRunner,
// the URL handler and the task bar).
PlasmoidItem {
    id: root

    readonly property string runtime: "/opt/srcOS/bin/srcos-runtime"
    property var apps: []
    property string errorText: ""
    property bool loading: false

    preferredRepresentation: fullRepresentation
    toolTipMainText: "srcOS Apps"
    toolTipSubText: apps.length + " installed"

    function shellQuote(value) {
        return "'" + String(value).replace(/'/g, "'\\''") + "'";
    }

    function iconFor(personality) {
        switch (personality) {
        case "win32":
            return "application-x-ms-dos-executable";
        case "darwin":
            return "application-x-mach-binary";
        case "android":
            return "application-vnd.android.package-archive";
        default:
            return "application-x-executable";
        }
    }

    function refresh() {
        var directory = String(plasmoid.configuration.appsDir || "");
        var command = runtime + " apps --json";
        if (directory.length > 0) {
            if (directory.charAt(0) === "~") {
                command += " --dir $HOME" + shellQuote(directory.slice(1));
            } else {
                command += " --dir " + shellQuote(directory);
            }
        }
        root.loading = true;
        appsSource.connectSource(command);
    }

    PlasmaCore.DataSource {
        id: appsSource
        engine: "executable"
        connectedSources: []

        onNewData: function (sourceName, data) {
            appsSource.disconnectSource(sourceName);
            root.loading = false;
            var code = data["exit code"];
            if (code !== 0 && code !== undefined) {
                root.errorText = data.stderr || ("srcos-runtime exited with " + code);
                return;
            }
            try {
                root.apps = JSON.parse(data.stdout);
                root.errorText = "";
            } catch (e) {
                root.errorText = "cannot read the app list: " + e;
            }
        }
    }

    Component.onCompleted: refresh()

    compactRepresentation: MouseArea {
        id: compact

        implicitWidth: Kirigami.Units.iconSizes.smallMedium
        implicitHeight: Kirigami.Units.iconSizes.smallMedium
        hoverEnabled: true

        onClicked: root.expanded = !root.expanded

        PlasmaCore.IconItem {
            anchors.fill: parent
            source: "srcos"
            active: compact.containsMouse
        }
    }

    fullRepresentation: Item {
        implicitWidth: Kirigami.Units.gridUnit * 21
        implicitHeight: Kirigami.Units.gridUnit * 26

        ColumnLayout {
            anchors.fill: parent
            anchors.margins: Kirigami.Units.smallSpacing
            spacing: Kirigami.Units.smallSpacing

            RowLayout {
                Layout.fillWidth: true
                spacing: Kirigami.Units.smallSpacing

                Kirigami.Heading {
                    level: 3
                    text: "srcOS"
                    Layout.fillWidth: true
                }

                QQC2.Label {
                    text: root.apps.length
                    opacity: 0.6
                }

                QQC2.ToolButton {
                    icon.name: "view-refresh"
                    display: QQC2.AbstractButton.IconOnly
                    enabled: !root.loading
                    onClicked: root.refresh()
                    QQC2.ToolTip.visible: hovered
                    QQC2.ToolTip.text: "Reload installed apps"
                }
            }

            QQC2.TextField {
                id: search
                Layout.fillWidth: true
                placeholderText: "Search apps…"
                clearButtonEnabled: true
            }

            QQC2.ScrollView {
                Layout.fillWidth: true
                Layout.fillHeight: true
                clip: true

                ListView {
                    id: appList
                    model: {
                        var query = search.text.toLowerCase();
                        if (query.length === 0) {
                            return root.apps;
                        }
                        return root.apps.filter(function (app) {
                            return String(app.name).toLowerCase().indexOf(query) >= 0
                                || String(app.id).toLowerCase().indexOf(query) >= 0
                                || String(app.personality).toLowerCase().indexOf(query) >= 0;
                        });
                    }
                    spacing: 1

                    delegate: QQC2.ItemDelegate {
                        id: row
                        width: appList.width
                        height: plasmoid.configuration.compactRows
                            ? Kirigami.Units.gridUnit * 2
                            : Kirigami.Units.gridUnit * 2.6

                        contentItem: RowLayout {
                            spacing: Kirigami.Units.smallSpacing

                            PlasmaCore.IconItem {
                                source: root.iconFor(modelData.personality)
                                Layout.preferredWidth: Kirigami.Units.iconSizes.medium
                                Layout.preferredHeight: Kirigami.Units.iconSizes.medium
                                Layout.alignment: Qt.AlignVCenter
                            }

                            ColumnLayout {
                                Layout.fillWidth: true
                                spacing: 0

                                QQC2.Label {
                                    Layout.fillWidth: true
                                    text: modelData.name || modelData.id
                                    elide: Text.ElideRight
                                    font.weight: Font.DemiBold
                                }

                                QQC2.Label {
                                    Layout.fillWidth: true
                                    visible: plasmoid.configuration.showIds
                                    text: modelData.id
                                    opacity: 0.6
                                    elide: Text.ElideRight
                                    font: Kirigami.Theme.smallFont
                                }
                            }

                            PersonalityBadge {
                                personality: modelData.personality
                                Layout.alignment: Qt.AlignVCenter
                            }
                        }

                        onClicked: Qt.openUrlExternally("srcos://app/" + modelData.id)
                    }
                }
            }

            QQC2.BusyIndicator {
                Layout.alignment: Qt.AlignHCenter
                running: root.loading
                visible: running
            }

            QQC2.Label {
                Layout.fillWidth: true
                visible: !root.loading && appList.count === 0
                horizontalAlignment: Text.AlignHCenter
                wrapMode: Text.Wrap
                opacity: 0.7
                text: root.errorText.length > 0
                    ? root.errorText
                    : "No apps installed.\nOpen a .exe, .app or .apk to install one."
            }

            QQC2.Label {
                Layout.fillWidth: true
                text: "srcos://app/<id> opens an app from anywhere"
                font: Kirigami.Theme.smallFont
                opacity: 0.5
                elide: Text.ElideRight
            }
        }
    }
}
