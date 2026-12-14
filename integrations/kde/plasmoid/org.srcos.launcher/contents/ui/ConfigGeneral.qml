import QtQuick
import QtQuick.Controls as QQC2
import QtQuick.Layouts
import org.kde.kirigami as Kirigami

Kirigami.FormLayout {
    id: page

    property alias cfg_appsDir: appsDirField.text
    property alias cfg_showIds: showIdsBox.checked
    property alias cfg_compactRows: compactBox.checked

    QQC2.TextField {
        id: appsDirField
        Kirigami.FormData.label: "Manifest directory:"
        placeholderText: "~/.srcos/apps (default)"
    }

    QQC2.CheckBox {
        id: showIdsBox
        Kirigami.FormData.label: "Show app ids:"
        text: "Display the reverse-DNS identifier under each name"
    }

    QQC2.CheckBox {
        id: compactBox
        Kirigami.FormData.label: "Density:"
        text: "Compact rows"
    }

    QQC2.Label {
        text: "Leave the directory empty unless you keep manifests somewhere other than ~/.srcos/apps."
        font: Kirigami.Theme.smallFont
        opacity: 0.7
        wrapMode: Text.Wrap
    }
}
