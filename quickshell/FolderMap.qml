pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls

// Squarified treemap of the current folder: area is size on disk and color is
// the main file type. Clicking a folder opens it.
Item {
    id: map
    required property var explorer
    readonly property int maxTiles: 48
    clip: true

    // Largest items get their own tile; the rest are grouped in one.
    readonly property var items: {
        const all = (explorer.listing?.entries || [])
            .filter(entry => explorer.bytesOf(entry) > 0 && (explorer.showHidden || !entry.hidden))
            .slice()
            .sort((a, b) => explorer.bytesOf(b) - explorer.bytesOf(a))
        const shown = all.slice(0, maxTiles).map(entry => ({ entry, value: explorer.bytesOf(entry) }))
        const rest = all.slice(maxTiles)
        const restBytes = rest.reduce((sum, entry) => sum + explorer.bytesOf(entry), 0)
        if (restBytes > 0)
            shown.push({ entry: null, value: restBytes, count: rest.length })
        return shown
    }
    readonly property real total: items.reduce((sum, item) => sum + item.value, 0)
    readonly property var tiles: layout(items, total, 0, 0, width, height)

    function worst(row, side, sum) {
        let max = 0, min = Infinity
        for (const value of row) {
            max = Math.max(max, value)
            min = Math.min(min, value)
        }
        const s2 = sum * sum, w2 = side * side
        return Math.max(w2 * max / s2, s2 / (w2 * min))
    }

    function layout(source, total, x, y, w, h) {
        if (!source.length || w <= 0 || h <= 0 || !(total > 0))
            return []
        const scale = w * h / total
        const areas = source.map(item => item.value * scale)
        const out = []
        let i = 0
        while (i < source.length) {
            const side = Math.min(w, h)
            const row = [areas[i]]
            let sum = areas[i]
            let j = i + 1
            while (j < source.length) {
                const next = sum + areas[j]
                if (worst(row.concat(areas[j]), side, next) > worst(row, side, sum))
                    break
                row.push(areas[j])
                sum = next
                ++j
            }
            if (w >= h) {
                const columnWidth = sum / h
                let offset = y
                for (let k = i; k < j; ++k) {
                    const tileHeight = areas[k] / columnWidth
                    out.push(Object.assign({ x, y: offset, w: columnWidth, h: tileHeight }, source[k]))
                    offset += tileHeight
                }
                x += columnWidth
                w -= columnWidth
            } else {
                const rowHeight = sum / w
                let offset = x
                for (let k = i; k < j; ++k) {
                    const tileWidth = areas[k] / rowHeight
                    out.push(Object.assign({ x: offset, y, w: tileWidth, h: rowHeight }, source[k]))
                    offset += tileWidth
                }
                y += rowHeight
                h -= rowHeight
            }
            i = j
        }
        return out
    }

    Rectangle {
        anchors.fill: parent
        color: "transparent"
        border.color: map.explorer.theme.border
        visible: map.tiles.length === 0
        radius: 4
        Caption {
            anchors.centerIn: parent
            width: parent.width - 32
            horizontalAlignment: Text.AlignHCenter
            wrapMode: Text.Wrap
            theme: map.explorer.theme
            muted: true
            text: map.explorer.scanning ? map.explorer.tr("Analyzing…")
                : map.explorer.listing ? map.explorer.tr("Nothing here takes up space.") : ""
        }
    }

    Repeater {
        model: map.tiles
        delegate: Rectangle {
            id: tile
            required property var modelData
            readonly property var entry: modelData.entry
            readonly property bool grouped: entry === null
            readonly property bool folder: !grouped && entry.type === "folder"
            readonly property color tone: grouped ? map.explorer.theme.muted : map.explorer.kindColor(entry.kind)
            readonly property bool roomy: width > 70 && height > 34
            x: modelData.x + 1
            y: modelData.y + 1
            width: Math.max(0, modelData.w - 2)
            height: Math.max(0, modelData.h - 2)
            radius: 4
            clip: true
            // Folders are solid, files lighter, the grouped rest is neutral.
            color: Qt.rgba(Qt.color(tone).r, Qt.color(tone).g, Qt.color(tone).b,
                           grouped ? 0.18 : folder ? (area.containsMouse ? 0.95 : 0.78) : (area.containsMouse ? 0.6 : 0.42))
            border.width: area.containsMouse ? 2 : 0
            border.color: map.explorer.theme.text

            Rectangle {
                visible: label.visible
                x: 5
                y: 5
                width: Math.min(label.implicitWidth, tile.width - 20) + 10
                height: label.implicitHeight + 6
                radius: 3
                color: map.explorer.theme.background
                opacity: 0.88
            }
            Caption {
                id: label
                x: 10
                y: 8
                visible: tile.roomy
                width: Math.min(implicitWidth, tile.width - 20)
                elide: Text.ElideMiddle
                theme: map.explorer.theme
                font.pixelSize: 11
                font.bold: tile.folder
                text: (tile.grouped ? map.explorer.tr("%1 more items").replace("%1", tile.modelData.count)
                        : tile.entry.name + (tile.folder ? "/" : ""))
                    + (tile.height > 50 ? "\n" + map.explorer.size(tile.modelData.value)
                        + " · " + map.explorer.percentText(tile.modelData.value, map.total) : "")
            }

            // Preview of the largest subfolders; the rest of the tile is the
            // folder's own files and smaller subfolders.
            Item {
                id: inner
                readonly property bool shown: tile.folder && (tile.entry.children?.length || 0) > 0
                    && tile.width > 110 && tile.height > 90
                visible: shown
                x: 5
                y: tile.height > 50 ? 46 : 30
                width: tile.width - 10
                height: tile.height - y - 5
                z: 1
                readonly property var parts: {
                    if (!shown) return []
                    const children = tile.entry.children.map(child => ({ entry: child, value: Number(child.allocated_bytes) }))
                    const rest = Math.max(0, tile.modelData.value - children.reduce((sum, child) => sum + child.value, 0))
                    const items = rest > 0 ? children.concat({ entry: null, value: rest }) : children
                    items.sort((a, b) => b.value - a.value)
                    return map.layout(items, tile.modelData.value, 0, 0, width, height)
                }
                Repeater {
                    model: inner.parts
                    delegate: Rectangle {
                        id: part
                        required property var modelData
                        readonly property bool rest: modelData.entry === null
                        readonly property color tone: rest ? map.explorer.theme.background : map.explorer.kindColor(modelData.entry.kind)
                        x: modelData.x + 1
                        y: modelData.y + 1
                        width: Math.max(0, modelData.w - 2)
                        height: Math.max(0, modelData.h - 2)
                        radius: 3
                        clip: true
                        color: rest ? "transparent" : Qt.rgba(Qt.color(tone).r, Qt.color(tone).g, Qt.color(tone).b, partArea.containsMouse ? 1 : 0.85)
                        border.width: rest ? 0 : partArea.containsMouse ? 2 : 1
                        border.color: partArea.containsMouse ? map.explorer.theme.text : map.explorer.theme.background
                        Caption {
                            visible: !part.rest && part.width > 60 && part.height > 22
                            x: 5
                            y: 4
                            width: part.width - 10
                            elide: Text.ElideMiddle
                            theme: map.explorer.theme
                            color: map.explorer.theme.light ? "#ffffff" : "#16161e"
                            font.pixelSize: 10
                            font.bold: true
                            text: part.rest ? "" : part.modelData.entry.name + (part.height > 38 ? "\n" + map.explorer.size(part.modelData.value) : "")
                        }
                        MouseArea {
                            id: partArea
                            anchors.fill: parent
                            enabled: !part.rest
                            hoverEnabled: true
                            cursorShape: Qt.PointingHandCursor
                            onClicked: map.explorer.enter(Object.assign({ type: "folder" }, part.modelData.entry))
                            ToolTip.visible: containsMouse
                            ToolTip.delay: 300
                            ToolTip.text: part.rest ? "" : tile.entry.name + "/" + part.modelData.entry.name + " · "
                                + map.explorer.size(part.modelData.value) + " · "
                                + map.explorer.percentText(part.modelData.value, map.total) + map.explorer.tr(" of this folder")
                        }
                    }
                }
            }

            MouseArea {
                id: area
                anchors.fill: parent
                hoverEnabled: true
                cursorShape: tile.folder ? Qt.PointingHandCursor : Qt.ArrowCursor
                onClicked: if (!tile.grouped) map.explorer.enter(tile.entry)
                onDoubleClicked: if (!tile.grouped && !tile.folder) map.explorer.openLocation(tile.entry)
                ToolTip.visible: containsMouse
                ToolTip.delay: 300
                ToolTip.text: (tile.grouped ? map.explorer.tr("%1 more items").replace("%1", tile.modelData.count)
                        : tile.entry.name + " · " + (tile.folder ? map.explorer.tr("Folder") : map.explorer.kindLabel(tile.entry.kind)))
                    + " · " + map.explorer.size(tile.modelData.value) + " · " + map.explorer.percentText(tile.modelData.value, map.total)
            }
        }
    }
}
