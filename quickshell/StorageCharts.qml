pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import "format.js" as Format
import "translations.js" as Translations

// Graphical storage overview. The device list in Storage.qml is the detailed
// (tabular) view of the same data.
ColumnLayout {
    id: charts
    required property Theme theme
    required property string language
    required property var devices
    property string selectedId: ""
    property string chartType: "pie"
    signal picked(var entry)

    spacing: 14

    // Categorical slots validated for the light and dark Cleanit surfaces.
    readonly property var series: theme.light
        ? ["#257de0", "#f47230", "#00b894", "#f2a600", "#ee7fac", "#008a17"]
        : ["#338ced", "#e76624", "#00a888", "#d28e05", "#e24d8b", "#0aac23"]
    readonly property int maxSlices: series.length

    // Mounted block-device volumes with known usage, largest first.
    readonly property var volumes: devices
        .filter(item => String(item.device || "").startsWith("/dev/") && item.mountpoint
            && Number(item.capacity_bytes) > 0 && item.used_bytes !== null && item.used_bytes !== undefined)
        .slice()
        .sort((a, b) => Number(b.capacity_bytes) - Number(a.capacity_bytes))
    readonly property real totalCapacity: volumes.reduce((sum, item) => sum + Number(item.capacity_bytes), 0)
    readonly property real totalUsed: volumes.reduce((sum, item) => sum + Number(item.used_bytes), 0)
    readonly property real totalFree: volumes.reduce((sum, item) => sum + Math.max(0, Number(item.available_bytes ?? (Number(item.capacity_bytes) - Number(item.used_bytes)))), 0)

    function tr(source) { return Translations.screen(language, source) }
    function size(value) { return Format.bytes(value, language) }
    function percent(part, whole) { return whole > 0 ? Math.round(part / whole * 100) : 0 }
    function ratio(item) {
        return Number(item?.capacity_bytes) > 0
            ? Math.max(0, Math.min(1, Number(item.used_bytes) / Number(item.capacity_bytes))) : 0
    }
    function volumeName(item) {
        return item?.mountpoint || String(item?.device || item?.source || "").split("/").pop() || "—"
    }
    // Last path component, used when the full mount point does not fit.
    function volumeShort(item) {
        const path = String(item?.mountpoint || "")
        return path === "/" || !path ? volumeName(item) : path.split("/").filter(Boolean).pop()
    }
    function partitionName(item) {
        return String(item?.device || item?.source || "").split("/").pop() || "—"
    }
    // Color follows the volume: its slot is its position in the stable volume order.
    function colorFor(item) {
        const index = volumes.findIndex(volume => volume.id === item?.id)
        return index >= 0 && index < maxSlices ? series[index] : theme.secondary
    }
    function nearlyFull(item) { return ratio(item) >= 0.85 }

    // Pie slices: used space per volume (small ones folded into "Other") plus free space.
    readonly property var slices: {
        const rows = []
        const shown = volumes.slice(0, maxSlices - 1)
        const rest = volumes.slice(maxSlices - 1)
        for (const item of (rest.length === 1 ? volumes : shown))
            rows.push({ entry: item, label: volumeName(item), value: Number(item.used_bytes), color: colorFor(item) })
        if (rest.length > 1)
            rows.push({ entry: null, label: tr("Other volumes"), value: rest.reduce((s, i) => s + Number(i.used_bytes), 0),
                        color: theme.secondary })
        rows.push({ entry: null, label: tr("Free"), value: totalFree, color: theme.track, free: true })
        return rows.filter(row => row.value > 0)
    }

    // Physical disks with their partitions, including unmounted ones.
    function diskOf(item) {
        const group = String(item.group || item.device || "")
        const nvme = /^(\/dev\/(?:nvme\d+n\d+|mmcblk\d+|loop\d+))p\d+$/.exec(group)
        if (nvme) return nvme[1]
        const scsi = /^(\/dev\/(?:sd|vd|hd|xvd)[a-z]+)\d+$/.exec(group)
        return scsi ? scsi[1] : group
    }
    readonly property var disks: {
        const map = {}
        const order = []
        for (const item of devices) {
            if (!String(item.device || "").startsWith("/dev/") || !(Number(item.capacity_bytes) > 0))
                continue
            const key = diskOf(item)
            if (!map[key]) {
                map[key] = { key, model: item.model || "", capacity: 0, parts: [] }
                order.push(key)
            }
            map[key].parts.push(item)
            map[key].model = map[key].model || item.model || ""
            if (item.group === key && Number(item.parent_capacity_bytes) > 0)
                map[key].capacity = Number(item.parent_capacity_bytes)
        }
        return order.map(key => {
            const disk = map[key]
            const allocated = disk.parts.reduce((s, p) => s + Number(p.capacity_bytes), 0)
            disk.capacity = Math.max(disk.capacity, allocated)
            disk.unallocated = disk.capacity - allocated
            // Mapped volumes (LUKS, LVM) sort by the partition they live on.
            const position = item => String(item.group && item.group !== disk.key ? item.group : item.device)
            disk.parts.sort((a, b) => position(a).localeCompare(position(b), undefined, { numeric: true }))
            return disk
        })
        // Tiny unmounted devices (firmware namespaces, empty readers) only add noise.
        .filter(disk => disk.capacity >= 1e9 || disk.parts.some(part => Boolean(part.mountpoint)))
        .sort((a, b) => b.capacity - a.capacity)
    }

    // Treemap: split the list in two halves of similar total size along the longer side.
    function treemap(items, x, y, w, h) {
        if (!items.length) return []
        if (items.length === 1) return [{ item: items[0].item, x, y, w, h }]
        const total = items.reduce((s, i) => s + i.value, 0)
        let acc = 0, cut = 1
        for (let i = 0; i < items.length - 1; ++i) {
            acc += items[i].value
            cut = i + 1
            if (acc >= total / 2) break
        }
        const first = items.slice(0, cut), second = items.slice(cut)
        const share = first.reduce((s, i) => s + i.value, 0) / total
        return w >= h
            ? treemap(first, x, y, w * share, h).concat(treemap(second, x + w * share, y, w * (1 - share), h))
            : treemap(first, x, y, w, h * share).concat(treemap(second, x, y + h * share, w, h * (1 - share)))
    }

    // The chart type selector lives in the Storage header (`chartType` is set from there).

    Caption {
        visible: charts.volumes.length === 0
        theme: charts.theme
        muted: true
        text: charts.tr("No mounted volumes with known usage.")
    }

    Loader {
        Layout.fillWidth: true
        visible: charts.volumes.length > 0
        sourceComponent: charts.chartType === "bars" ? barsChart
            : charts.chartType === "disks" ? disksChart
            : charts.chartType === "map" ? mapChart : pieChart
    }

    Caption {
        Layout.fillWidth: true
        theme: charts.theme
        muted: true
        wrapMode: Text.Wrap
        font.pixelSize: 12
        text: charts.chartType === "pie" ? charts.tr("Share of the total capacity used by each volume, and the space still free.")
            : charts.chartType === "bars" ? charts.tr("Used and free space of each mounted volume.")
            : charts.chartType === "disks" ? charts.tr("How each physical disk is split into partitions, sized by capacity.")
            : charts.tr("Every volume as an area proportional to its capacity, filled up to its usage.")
    }

    GridLayout {
        Layout.fillWidth: true
        columns: 3
        uniformCellWidths: true
        columnSpacing: 12
        Repeater {
            model: [
                [charts.tr("Used"), charts.totalUsed, charts.percent(charts.totalUsed, charts.totalCapacity) + " %"],
                [charts.tr("Available"), charts.totalFree, charts.percent(charts.totalFree, charts.totalCapacity) + " %"],
                [charts.tr("Total"), charts.totalCapacity, charts.volumes.length + " " + charts.tr("volumes")]
            ]
            delegate: ColumnLayout {
                id: tile
                required property var modelData
                Layout.fillWidth: true
                spacing: 2
                Caption { theme: charts.theme; text: tile.modelData[0]; muted: true; font.pixelSize: 12 }
                Caption { theme: charts.theme; text: charts.size(tile.modelData[1]); font.bold: true; font.pixelSize: charts.width < 420 ? 16 : 20 }
                Caption { theme: charts.theme; text: tile.modelData[2]; muted: true; font.pixelSize: 11 }
            }
        }
    }

    // ------------------------------------------------------------------- pie

    Component {
        id: pieChart
        GridLayout {
            id: pie
            columns: width >= 480 ? 2 : 1
            columnSpacing: 24
            rowSpacing: 16
            property int hovered: -1
            readonly property real total: charts.slices.reduce((s, row) => s + row.value, 0)

            Item {
                readonly property real side: Math.min(240, Math.max(170, pie.width * (pie.columns === 2 ? 0.4 : 0.6)))
                Layout.preferredWidth: side
                Layout.preferredHeight: side
                Layout.alignment: Qt.AlignHCenter | Qt.AlignTop
                Canvas {
                    id: canvas
                    anchors.fill: parent
                    antialiasing: true
                    readonly property var rows: charts.slices
                    onRowsChanged: requestPaint()
                    Connections {
                        target: pie
                        function onHoveredChanged() { canvas.requestPaint() }
                    }
                    Connections {
                        target: charts.theme
                        function onLightChanged() { canvas.requestPaint() }
                    }
                    onPaint: {
                        const ctx = getContext("2d")
                        ctx.reset()
                        const cx = width / 2, cy = height / 2
                        const outer = Math.min(width, height) / 2 - 6
                        const inner = outer * 0.62
                        let angle = -Math.PI / 2
                        for (let i = 0; i < rows.length; ++i) {
                            const sweep = pie.total > 0 ? rows[i].value / pie.total * Math.PI * 2 : 0
                            const grow = i === pie.hovered ? 5 : 0
                            ctx.beginPath()
                            ctx.arc(cx, cy, outer + grow, angle, angle + sweep, false)
                            ctx.arc(cx, cy, inner, angle + sweep, angle, true)
                            ctx.closePath()
                            ctx.fillStyle = rows[i].color
                            ctx.fill()
                            ctx.lineWidth = 2
                            ctx.strokeStyle = charts.theme.background
                            ctx.stroke()
                            angle += sweep
                        }
                    }
                }
                ColumnLayout {
                    anchors.centerIn: parent
                    spacing: 0
                    Caption {
                        Layout.alignment: Qt.AlignHCenter
                        theme: charts.theme
                        font.bold: true
                        font.pixelSize: 24
                        text: charts.percent(charts.totalUsed, charts.totalCapacity) + " %"
                    }
                    Caption {
                        Layout.alignment: Qt.AlignHCenter
                        theme: charts.theme
                        muted: true
                        font.pixelSize: 11
                        text: charts.tr("used")
                    }
                }
                MouseArea {
                    id: pieArea
                    anchors.fill: parent
                    hoverEnabled: true
                    function sliceAt(x, y) {
                        const dx = x - width / 2, dy = y - height / 2
                        const distance = Math.sqrt(dx * dx + dy * dy)
                        const outer = Math.min(width, height) / 2 - 6
                        if (distance < outer * 0.62 || distance > outer + 6) return -1
                        let angle = Math.atan2(dy, dx) + Math.PI / 2
                        if (angle < 0) angle += Math.PI * 2
                        let start = 0
                        for (let i = 0; i < charts.slices.length; ++i) {
                            start += charts.slices[i].value / pie.total * Math.PI * 2
                            if (angle <= start) return i
                        }
                        return -1
                    }
                    onPositionChanged: mouse => pie.hovered = sliceAt(mouse.x, mouse.y)
                    onExited: pie.hovered = -1
                    cursorShape: pie.hovered >= 0 && charts.slices[pie.hovered]?.entry ? Qt.PointingHandCursor : Qt.ArrowCursor
                    onClicked: mouse => {
                        const row = charts.slices[sliceAt(mouse.x, mouse.y)]
                        if (row?.entry) charts.picked(row.entry)
                    }
                    ToolTip.visible: pie.hovered >= 0
                    ToolTip.text: {
                        const row = charts.slices[pie.hovered]
                        return row ? row.label + " · " + charts.size(row.value) + " · "
                            + charts.percent(row.value, pie.total) + " %" : ""
                    }
                }
            }

            ColumnLayout {
                Layout.fillWidth: true
                Layout.alignment: Qt.AlignTop
                spacing: 4
                Repeater {
                    model: charts.slices
                    delegate: AbstractButton {
                        id: legendRow
                        required property var modelData
                        required property int index
                        Layout.fillWidth: true
                        implicitHeight: 30
                        hoverEnabled: true
                        onHoveredChanged: pie.hovered = hovered ? index : -1
                        onClicked: if (modelData.entry) charts.picked(modelData.entry)
                        background: Rectangle {
                            color: legendRow.modelData.entry && legendRow.modelData.entry.id === charts.selectedId
                                ? charts.theme.selected : pie.hovered === legendRow.index ? charts.theme.surface : "transparent"
                        }
                        contentItem: RowLayout {
                            spacing: 10
                            Rectangle {
                                implicitWidth: 12; implicitHeight: 12; radius: 3
                                color: legendRow.modelData.color
                                border.color: charts.theme.border
                                border.width: legendRow.modelData.free ? 1 : 0
                            }
                            FitLabel {
                                theme: charts.theme
                                full: legendRow.modelData.label
                                brief: legendRow.modelData.entry ? charts.volumeShort(legendRow.modelData.entry) : full
                                font.pixelSize: 12
                            }
                            Caption {
                                theme: charts.theme
                                text: charts.size(legendRow.modelData.value)
                                font.pixelSize: 12
                            }
                            Caption {
                                theme: charts.theme
                                muted: true
                                text: charts.percent(legendRow.modelData.value, pie.total) + " %"
                                horizontalAlignment: Text.AlignRight
                                Layout.preferredWidth: 44
                                font.pixelSize: 12
                            }
                        }
                    }
                }
            }
        }
    }

    // ------------------------------------------------------------------ bars

    Component {
        id: barsChart
        ColumnLayout {
            spacing: 6
            Repeater {
                model: charts.volumes
                delegate: AbstractButton {
                    id: bar
                    required property var modelData
                    readonly property real used: charts.ratio(modelData)
                    Layout.fillWidth: true
                    implicitHeight: 48
                    hoverEnabled: true
                    onClicked: charts.picked(modelData)
                    ToolTip.visible: hovered
                    ToolTip.text: charts.volumeName(modelData) + " · " + charts.size(modelData.used_bytes) + " "
                        + charts.tr("used") + " · " + charts.size(modelData.available_bytes) + " " + charts.tr("free")
                    background: Rectangle {
                        color: bar.modelData.id === charts.selectedId ? charts.theme.selected
                            : bar.hovered ? charts.theme.surface : "transparent"
                    }
                    contentItem: ColumnLayout {
                        spacing: 4
                        RowLayout {
                            Layout.fillWidth: true
                            spacing: 8
                            Rectangle { implicitWidth: 10; implicitHeight: 10; radius: 2; color: charts.colorFor(bar.modelData) }
                            FitLabel {
                                theme: charts.theme
                                full: charts.volumeName(bar.modelData)
                                brief: charts.volumeShort(bar.modelData)
                                font.pixelSize: 12
                                font.bold: true
                            }
                            Caption {
                                theme: charts.theme
                                visible: charts.nearlyFull(bar.modelData)
                                text: bar.width < 420 ? "⚠" : "⚠ " + charts.tr("Almost full")
                                color: charts.theme.warning
                                font.pixelSize: 11
                            }
                            Caption {
                                theme: charts.theme
                                text: (bar.width < 360 ? "" : charts.size(bar.modelData.used_bytes) + charts.tr(" of ")
                                    + charts.size(bar.modelData.capacity_bytes) + " · ") + Math.round(bar.used * 100) + " %"
                                font.pixelSize: 11
                            }
                        }
                        Rectangle {
                            Layout.fillWidth: true
                            implicitHeight: 14
                            radius: 4
                            color: charts.theme.track
                            Rectangle {
                                width: Math.max(bar.used > 0 ? 4 : 0, parent.width * bar.used)
                                height: parent.height
                                radius: 4
                                color: charts.colorFor(bar.modelData)
                            }
                        }
                    }
                }
            }
        }
    }

    // ----------------------------------------------------------------- disks

    Component {
        id: disksChart
        ColumnLayout {
            spacing: 18
            Repeater {
                model: charts.disks
                delegate: ColumnLayout {
                    id: disk
                    required property var modelData
                    Layout.fillWidth: true
                    spacing: 6
                    Caption {
                        theme: charts.theme
                        font.bold: true
                        font.pixelSize: 13
                        text: (disk.modelData.model || disk.modelData.key) + " · " + charts.size(disk.modelData.capacity)
                        Layout.fillWidth: true
                        elide: Text.ElideRight
                    }
                    Item {
                        id: strip
                        Layout.fillWidth: true
                        implicitHeight: 44
                        readonly property var segments: disk.modelData.parts.concat(disk.modelData.unallocated > disk.modelData.capacity * 0.005
                            ? [{ unallocated: true, capacity_bytes: disk.modelData.unallocated }] : [])
                        readonly property real gap: 2
                        readonly property real usable: width - gap * Math.max(0, segments.length - 1)
                        Row {
                            anchors.fill: parent
                            spacing: strip.gap
                            Repeater {
                                model: strip.segments
                                delegate: Rectangle {
                                    id: segment
                                    required property var modelData
                                    readonly property bool mounted: Boolean(modelData.mountpoint) && modelData.used_bytes !== null
                                        && modelData.used_bytes !== undefined
                                    readonly property color tone: modelData.unallocated ? "transparent"
                                        : mounted ? charts.colorFor(modelData) : charts.theme.track
                                    width: Math.max(3, strip.usable * Number(modelData.capacity_bytes) / disk.modelData.capacity)
                                    height: strip.height
                                    radius: 4
                                    color: modelData.unallocated ? "transparent"
                                        : mounted ? Qt.rgba(Qt.color(tone).r, Qt.color(tone).g, Qt.color(tone).b, 0.3) : charts.theme.track
                                    border.width: modelData.unallocated || modelData.id === charts.selectedId ? 1 : 0
                                    border.color: modelData.id === charts.selectedId ? charts.theme.accent : charts.theme.border
                                    clip: true
                                    Rectangle {
                                        visible: segment.mounted
                                        anchors.bottom: parent.bottom
                                        width: parent.width
                                        height: parent.height * charts.ratio(segment.modelData)
                                        radius: 4
                                        color: segment.tone
                                    }
                                    Rectangle {
                                        anchors.centerIn: parent
                                        visible: parent.width > 56
                                        width: Math.min(segmentLabel.implicitWidth + 10, parent.width - 6)
                                        height: segmentLabel.implicitHeight + 4
                                        radius: 3
                                        color: segment.modelData.unallocated ? "transparent" : charts.theme.background
                                        opacity: 0.85
                                    }
                                    Caption {
                                        id: segmentLabel
                                        anchors.centerIn: parent
                                        width: Math.min(implicitWidth, parent.width - 16)
                                        visible: parent.width > 56
                                        elide: Text.ElideRight
                                        theme: charts.theme
                                        muted: segment.modelData.unallocated === true
                                        font.pixelSize: 11
                                        text: segment.modelData.unallocated ? charts.tr("Unallocated")
                                            : charts.partitionName(segment.modelData)
                                    }
                                    MouseArea {
                                        id: segmentArea
                                        anchors.fill: parent
                                        hoverEnabled: true
                                        cursorShape: segment.modelData.unallocated ? Qt.ArrowCursor : Qt.PointingHandCursor
                                        onClicked: if (!segment.modelData.unallocated) charts.picked(segment.modelData)
                                        ToolTip.visible: containsMouse
                                        ToolTip.text: segment.modelData.unallocated
                                            ? charts.tr("Unallocated") + " · " + charts.size(segment.modelData.capacity_bytes)
                                            : charts.partitionName(segment.modelData) + " · " + (segment.modelData.filesystem || "—")
                                              + " · " + charts.size(segment.modelData.capacity_bytes)
                                              + (segment.mounted ? " · " + segment.modelData.mountpoint + " · "
                                                  + Math.round(charts.ratio(segment.modelData) * 100) + " % " + charts.tr("used")
                                                  : " · " + charts.tr("Unmounted"))
                                    }
                                }
                            }
                        }
                    }
                    Flow {
                        Layout.fillWidth: true
                        spacing: 14
                        Repeater {
                            model: disk.modelData.parts
                            delegate: RowLayout {
                                id: chip
                                required property var modelData
                                readonly property bool mounted: Boolean(modelData.mountpoint) && modelData.used_bytes !== null
                                    && modelData.used_bytes !== undefined
                                spacing: 6
                                Rectangle {
                                    implicitWidth: 10; implicitHeight: 10; radius: 2
                                    color: chip.mounted ? charts.colorFor(chip.modelData) : charts.theme.track
                                    border.width: chip.mounted ? 0 : 1
                                    border.color: charts.theme.border
                                }
                                Caption {
                                    theme: charts.theme
                                    font.pixelSize: 11
                                    text: charts.partitionName(chip.modelData) + " · " + charts.size(chip.modelData.capacity_bytes)
                                        + (chip.mounted ? " · " + chip.modelData.mountpoint : " · " + charts.tr("Unmounted"))
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    // ------------------------------------------------------------------- map

    Component {
        id: mapChart
        Item {
            id: map
            implicitHeight: Math.max(260, Math.min(420, width * 0.55))
            readonly property var tiles: charts.treemap(
                charts.volumes.map(item => ({ item, value: Number(item.capacity_bytes) })), 0, 0, width, height)
            Repeater {
                model: map.tiles
                delegate: Rectangle {
                    id: tile
                    required property var modelData
                    readonly property var entry: modelData.item
                    readonly property color tone: charts.colorFor(entry)
                    x: modelData.x + 1
                    y: modelData.y + 1
                    width: Math.max(0, modelData.w - 2)
                    height: Math.max(0, modelData.h - 2)
                    radius: 4
                    clip: true
                    color: Qt.rgba(Qt.color(tone).r, Qt.color(tone).g, Qt.color(tone).b, 0.3)
                    border.width: entry.id === charts.selectedId || tileArea.containsMouse ? 2 : 0
                    border.color: charts.theme.accent
                    Rectangle {
                        anchors.bottom: parent.bottom
                        width: parent.width
                        height: parent.height * charts.ratio(tile.entry)
                        radius: 4
                        color: tile.tone
                    }
                    Rectangle {
                        visible: label.visible
                        x: 6; y: 6
                        width: label.implicitWidth + 10
                        height: label.implicitHeight + 6
                        radius: 3
                        color: charts.theme.background
                        opacity: 0.85
                    }
                    Caption {
                        id: label
                        x: 11; y: 9
                        visible: tile.width > 90 && tile.height > 44
                        width: Math.min(implicitWidth, tile.width - 22)
                        elide: Text.ElideMiddle
                        theme: charts.theme
                        font.pixelSize: 11
                        text: (tile.width < 160 ? charts.volumeShort(tile.entry) : charts.volumeName(tile.entry)) + "\n" + charts.size(tile.entry.capacity_bytes)
                            + " · " + Math.round(charts.ratio(tile.entry) * 100) + " %"
                    }
                    MouseArea {
                        id: tileArea
                        anchors.fill: parent
                        hoverEnabled: true
                        cursorShape: Qt.PointingHandCursor
                        onClicked: charts.picked(tile.entry)
                        ToolTip.visible: containsMouse
                        ToolTip.text: charts.volumeName(tile.entry) + " · " + charts.size(tile.entry.used_bytes) + charts.tr(" of ")
                            + charts.size(tile.entry.capacity_bytes) + " · " + Math.round(charts.ratio(tile.entry) * 100) + " %"
                    }
                }
            }
        }
    }
}
