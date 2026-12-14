pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import "format.js" as Format

// Summary of the folder being explored: size, counts, share of the analyzed
// root and what kinds of files take up the space.
ColumnLayout {
    id: summary
    required property var explorer
    property bool compact: false
    readonly property var info: explorer.listing?.summary || null
    readonly property real bytes: Number(info?.allocated_bytes || 0)
    spacing: compact ? 8 : 12

    RowLayout {
        Layout.fillWidth: true
        spacing: 10
        Glyph {
            implicitWidth: 20
            implicitHeight: 20
            width: 20
            height: 20
            color: summary.explorer.theme.accent
            path: "M3 6h7l2 2h9v11H3z"
        }
        Caption {
            objectName: "explorer-title"
            Layout.fillWidth: true
            theme: summary.explorer.theme
            font.pixelSize: 18
            font.bold: true
            elide: Text.ElideMiddle
            text: summary.explorer.listing?.name || summary.explorer.start?.path || ""
            MouseArea {
                id: titleArea
                anchors.fill: parent
                hoverEnabled: true
                ToolTip.visible: containsMouse
                ToolTip.text: summary.explorer.listing?.path || ""
            }
        }
        Rectangle {
            visible: summary.explorer.listing?.state === "partial" || summary.explorer.listing?.state === "cancelled"
            color: "transparent"
            border.color: summary.explorer.theme.warning
            implicitWidth: partialLabel.implicitWidth + 14
            implicitHeight: partialLabel.implicitHeight + 4
            Caption {
                id: partialLabel
                anchors.centerIn: parent
                theme: summary.explorer.theme
                color: summary.explorer.theme.warning
                font.pixelSize: 11
                text: summary.explorer.tr("Partial")
            }
        }
    }

    GridLayout {
        Layout.fillWidth: true
        columns: 3
        uniformCellWidths: true
        columnSpacing: 12
        Repeater {
            model: [
                [summary.explorer.tr("On disk"), summary.info ? summary.explorer.size(summary.info.allocated_bytes) : "—"],
                [summary.explorer.tr("Files"), summary.info ? Number(summary.info.files).toLocaleString(Qt.locale(summary.explorer.language), "f", 0) : "—"],
                [summary.explorer.tr("Folders"), summary.info ? Number(summary.info.directories).toLocaleString(Qt.locale(summary.explorer.language), "f", 0) : "—"]
            ]
            delegate: ColumnLayout {
                required property var modelData
                Layout.fillWidth: true
                spacing: 2
                Caption { theme: summary.explorer.theme; muted: true; font.pixelSize: 12; text: parent.modelData[0] }
                FitLabel { theme: summary.explorer.theme; font.bold: true; font.pixelSize: summary.compact ? 16 : 20; full: parent.modelData[1] }
            }
        }
    }

    // Share of the analyzed root (for subfolders) and the last change.
    ColumnLayout {
        visible: summary.info !== null
        Layout.fillWidth: true
        spacing: 4
        Caption {
            Layout.fillWidth: true
            theme: summary.explorer.theme
            muted: true
            font.pixelSize: 12
            elide: Text.ElideMiddle
            text: (summary.explorer.atIndexRoot ? ""
                    : summary.explorer.percentText(summary.info?.share_of_root || 0, 1) + summary.explorer.tr(" of ")
                        + (summary.explorer.listing?.breadcrumbs?.[0]?.name || "") + " · ")
                + summary.explorer.tr("Last change: ") + Format.at(summary.info?.newest_unix, summary.explorer.language)
                + (summary.compact ? "" : " · " + summary.explorer.tr("Logical size: ") + summary.explorer.size(summary.info?.logical_bytes))
        }
        Rectangle {
            visible: !summary.explorer.atIndexRoot
            Layout.fillWidth: true
            implicitHeight: 6
            radius: 3
            color: summary.explorer.theme.track
            Rectangle {
                height: parent.height
                radius: 3
                width: Math.max(2, parent.width * Math.min(1, summary.info?.share_of_root || 0))
                color: summary.explorer.theme.accent
            }
        }
    }

    // Composition by file type: one stacked bar plus a legend.
    ColumnLayout {
        visible: summary.explorer.composition.length > 0
        Layout.fillWidth: true
        spacing: 6
        Caption {
            theme: summary.explorer.theme
            font.pixelSize: 12
            muted: true
            text: summary.explorer.tr("By file type") + (summary.compact && summary.explorer.composition.length
                ? ": " + summary.explorer.kindLabel(summary.explorer.composition[0].kind) + " "
                    + summary.explorer.percentText(summary.explorer.composition[0].bytes, summary.bytes) : "")
        }
        // Stacked bar with a 2 px gap between segments.
        Item {
            id: stack
            Layout.fillWidth: true
            implicitHeight: 12
            readonly property var segments: {
                const rows = summary.explorer.composition
                const total = rows.reduce((sum, row) => sum + row.bytes, 0)
                const usable = Math.max(0, width - 2 * Math.max(0, rows.length - 1))
                let x = 0
                return rows.map(row => {
                    const w = Math.max(2, usable * row.bytes / Math.max(1, total))
                    const segment = { kind: row.kind, bytes: row.bytes, x, w }
                    x += w + 2
                    return segment
                })
            }
            Repeater {
                model: stack.segments
                delegate: Rectangle {
                    id: segment
                    required property var modelData
                    x: modelData.x
                    width: Math.min(modelData.w, Math.max(0, stack.width - modelData.x))
                    height: 12
                    radius: 2
                    color: summary.explorer.kindColor(modelData.kind)
                    MouseArea {
                        anchors.fill: parent
                        hoverEnabled: true
                        ToolTip.visible: containsMouse
                        ToolTip.text: summary.explorer.kindLabel(segment.modelData.kind) + " · "
                            + summary.explorer.size(segment.modelData.bytes) + " · "
                            + summary.explorer.percentText(segment.modelData.bytes, summary.bytes)
                    }
                }
            }
        }
        Flow {
            visible: !summary.compact
            Layout.fillWidth: true
            spacing: 12
            Repeater {
                model: summary.explorer.composition
                delegate: Row {
                    required property var modelData
                    spacing: 6
                    Rectangle {
                        width: 9
                        height: 9
                        radius: 2
                        anchors.verticalCenter: parent.verticalCenter
                        color: summary.explorer.kindColor(parent.modelData.kind)
                    }
                    Caption {
                        theme: summary.explorer.theme
                        font.pixelSize: 11
                        text: summary.explorer.kindLabel(parent.modelData.kind) + " "
                    }
                    Caption {
                        theme: summary.explorer.theme
                        font.pixelSize: 11
                        muted: true
                        text: summary.explorer.size(parent.modelData.bytes) + " · "
                            + summary.explorer.percentText(parent.modelData.bytes, summary.bytes)
                    }
                }
            }
        }
    }
}
