import QtQuick
import QtQuick.Layouts

// Shows `full` when it fits and the abbreviated `brief` otherwise.
Caption {
    id: label
    property string full: ""
    property string brief: full
    Layout.fillWidth: true
    Layout.preferredWidth: 1
    Layout.minimumWidth: 0
    elide: Text.ElideRight
    text: metrics.advanceWidth <= width ? full : brief
    TextMetrics { id: metrics; font: label.font; text: label.full }
}
