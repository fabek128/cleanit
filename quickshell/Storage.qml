pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import Quickshell
import "format.js" as Format
import "translations.js" as Translations

Item {
    id: page
    required property Theme theme
    required property Engine engine
    required property string language
    property var devices: []
    property var folders: []
    property var selected: null
    // Folder summarized in the sidebar ({ path, path_bytes_hex, includeExternal, fromPartition }).
    property var preview: null
    // Folder open in the full-page explorer (the preview plus `focus_hex`), or null.
    property var exploring: null
    property var error: null
    property bool narrow: width < 850
    property bool showDetail: false
    // "chart" is the default graphical overview; "detail" is the device list.
    property string overviewMode: "chart"
    property string chartType: "pie"
    property var mountingWatcher: null
    signal busyState(bool active, string label)

    function tr(es, en) { return en === undefined ? Translations.screen(language, es)
            : language === "es" ? es : Translations.screen(language, en) }
    function size(value) { return Format.bytes(value, language) }
    function ratio(item) {
        return item && Number(item.capacity_bytes) > 0
            ? Math.max(0, Math.min(1, Number(item.used_bytes) / Number(item.capacity_bytes))) : 0
    }

    function refresh() {
        error = null
        engine.call("inventory", {}, (data, failure) => {
            if (failure) {
                error = failure
                return
            }
            const currentId = selected?.id
            const rows = []
            for (const item of data.items || []) {
                if (!item.shared || item.filesystem !== "btrfs") {
                    rows.push(item)
                    continue
                }
                const previous = rows.findIndex(row => row.filesystem_id === item.filesystem_id
                    && row.device === item.device)
                const member = { root: item.mount_root || "", path: item.mountpoint }
                if (previous < 0) {
                    rows.push(Object.assign({}, item, { sharedMembers: [member] }))
                } else {
                    const main = item.mountpoint === "/" ? item : rows[previous]
                    rows[previous] = Object.assign({}, main, {
                        sharedMembers: rows[previous].sharedMembers.concat(member)
                    })
                }
            }
            devices = rows
            selected = devices.find(item => item.id === currentId) || devices.find(item => item.mountpoint === "/")
                || devices[0] || null
        })
        engine.call("folders", {}, (data, failure) => {
            if (!failure)
                folders = data.items || []
        })
    }

    // Shows a folder's summary in the sidebar; "View detail" opens the explorer.
    function explore(item) {
        preview = { path: item.path, path_bytes_hex: item.path_bytes_hex, includeExternal: item.includeExternal === true,
                    fromPartition: item.fromPartition === true }
        showDetail = true
        if (sidebarLoader.item?.panel)
            sidebarLoader.item.open(preview)
    }

    function openDetail(hex) {
        exploring = Object.assign({}, preview, { focus_hex: hex || "" })
    }

    // Leaving the folder summary cancels its analysis if it is still running.
    function closePreview() {
        if (sidebarLoader.item?.panel && sidebarLoader.item.scanning) {
            sidebarLoader.item.cancel()
            busyState(false, "")
        }
        preview = null
    }

    function watchMounts() {
        if (!visible || mountingWatcher)
            return
        mountingWatcher = engine.call("inventory.watch", {}, (data, failure) => {
            mountingWatcher = null
            if (visible && data?.changed) {
                refresh()
                Qt.callLater(watchMounts)
            }
        })
    }

    onVisibleChanged: {
        if (visible)
            watchMounts()
        else if (mountingWatcher)
            mountingWatcher.running = false
    }
    Component.onCompleted: {
        refresh()
        watchMounts()
    }
    Shortcut { sequence: "F5"; enabled: page.visible && !page.exploring; onActivated: page.refresh() }
    Shortcut { sequence: "Escape"; enabled: page.visible && !page.exploring && page.narrow && page.showDetail
        onActivated: page.showDetail = false
    }

    Loader { id: chooseFolder }
    function openFolderChooser() {
        chooseFolder.source = ""
        chooseFolder.setSource("FolderChooser.qml", {
            title: tr("Choose folder"),
            chosen: path => {
                engine.call("folder-info", {path}, (data, failure) => {
                    if (failure)
                        error = failure
                    else
                        explore(data.folder)
                })
            }
        })
    }

    Loader {
        id: explorerLoader
        anchors.fill: parent
        active: page.exploring !== null
        visible: active
        sourceComponent: FolderExplorer {
            objectName: "folder-explorer"
            theme: page.theme
            engine: page.engine
            language: page.language
            onClosed: {
                // Leaving cancels a running analysis instead of leaving it orphaned.
                if (scanning) {
                    cancel()
                    page.busyState(false, "")
                }
                page.exploring = null
            }
            onBusyState: (active, label) => page.busyState(active, label)
            Component.onCompleted: open(page.exploring)
        }
    }

    RowLayout {
        anchors.fill: parent
        spacing: 0
        visible: page.exploring === null

        ScrollView {
            id: overview
            Layout.fillWidth: true
            Layout.fillHeight: true
            visible: !page.narrow || !page.showDetail
            contentWidth: availableWidth
            clip: true

            ColumnLayout {
                width: overview.availableWidth
                spacing: 12

                GridLayout {
                    id: overviewHeader
                    // Title and controls share a row only when there is room for both.
                    readonly property bool compact: overview.availableWidth < 760
                    Layout.fillWidth: true
                    Layout.topMargin: 18
                    Layout.leftMargin: page.narrow ? 14 : 24
                    Layout.rightMargin: page.narrow ? 14 : 24
                    columns: 1
                    columnSpacing: 14
                    rowSpacing: 10
                    RowLayout {
                        Layout.fillWidth: true
                        spacing: 14
                        Caption {
                            theme: page.theme
                            text: overviewHeader.compact ? page.tr("Drives and\npartitions").replace("\n", " ")
                                : page.tr("Drives and\npartitions")
                            font.bold: true
                            font.pixelSize: 15
                        }
                        Caption {
                            theme: page.theme
                            text: page.tr("Quick metadata · no recursive scan")
                            muted: true
                            font.pixelSize: 12
                            Layout.fillWidth: true
                            Layout.preferredWidth: 1
                            Layout.minimumWidth: 0
                            elide: Text.ElideRight
                        }
                        CleanButton {
                            theme: page.theme
                            text: overviewHeader.compact ? "F5" : page.tr("Refresh F5")
                            iconPath: "M20 12a8 8 0 1 1-2.3-5.6M20 4v5h-5"
                            alignLeft: true
                            Accessible.name: page.tr("Refresh F5")
                            onClicked: page.refresh()
                        }
                    }
                    Flow {
                        Layout.fillWidth: true
                        spacing: 6
                        CleanButton {
                            objectName: "storage-view-chart"
                            theme: page.theme
                            text: page.tr("Chart")
                            primary: page.overviewMode === "chart"
                            onClicked: page.overviewMode = "chart"
                        }
                        CleanButton {
                            objectName: "storage-view-detail"
                            theme: page.theme
                            text: page.tr("Detailed")
                            primary: page.overviewMode === "detail"
                            onClicked: page.overviewMode = "detail"
                        }
                        Rectangle {
                            visible: page.overviewMode === "chart"
                            width: 1
                            height: 30
                            color: page.theme.border
                        }
                        Repeater {
                            model: page.overviewMode === "chart"
                                ? [["pie", page.tr("Pie")], ["bars", page.tr("Bars")], ["disks", page.tr("Disks")], ["map", page.tr("Map")]] : []
                            delegate: CleanButton {
                                required property var modelData
                                objectName: "storage-chart-" + modelData[0]
                                theme: page.theme
                                text: modelData[1]
                                primary: page.chartType === modelData[0]
                                onClicked: page.chartType = modelData[0]
                            }
                        }
                    }
                }

                Rectangle {
                    Layout.fillWidth: true
                    Layout.leftMargin: 18
                    Layout.rightMargin: 18
                    visible: page.error !== null
                    implicitHeight: errorRow.implicitHeight + 16
                    color: page.theme.surface
                    border.color: page.theme.danger
                    RowLayout {
                        id: errorRow
                        anchors.left: parent.left; anchors.right: parent.right; anchors.margins: 8
                        Caption {
                            theme: page.theme
                            text: page.error?.code === "engine-unavailable"
                                ? page.tr("Could not start the engine")
                                : page.error?.detail || ""
                            Layout.fillWidth: true
                            wrapMode: Text.Wrap
                        }
                        CleanButton { theme: page.theme; text: page.tr("Retry"); onClicked: page.refresh() }
                        CleanButton { theme: page.theme; text: "×"; onClicked: page.error = null }
                    }
                }

                StorageCharts {
                    id: storageCharts
                    visible: page.overviewMode === "chart"
                    Layout.fillWidth: true
                    Layout.leftMargin: page.narrow ? 14 : 24
                    Layout.rightMargin: page.narrow ? 14 : 24
                    theme: page.theme
                    language: page.language
                    devices: page.devices
                    selectedId: page.selected?.id || ""
                    chartType: page.chartType
                    onPicked: entry => {
                        page.closePreview()
                        page.selected = entry
                        page.showDetail = true
                    }
                }

                ColumnLayout {
                    visible: page.overviewMode === "detail"
                    Layout.fillWidth: true
                    spacing: 0
                    Repeater {
                        model: page.devices
                        delegate: ColumnLayout {
                            id: device
                            required property var modelData
                            readonly property bool firstDevice: index === 0 || (page.devices[index - 1]?.group || page.devices[index - 1]?.source) !== (modelData.group || modelData.source)
                            required property int index
                            Layout.fillWidth: true
                            Layout.leftMargin: page.narrow ? 14 : 24
                            Layout.rightMargin: page.narrow ? 14 : 24
                            Layout.topMargin: device.index > 0 && device.firstDevice ? 10 : 0
                            spacing: 0
                            RowLayout {
                                visible: device.firstDevice
                                Layout.fillWidth: true
                                Layout.preferredHeight: 26
                                spacing: 10
                                Glyph {
                                    color: page.theme.secondary
                                    path: "M3 6h18v12H3z M7 14h4m5 0h1"
                                }
                                Caption {
                                    theme: page.theme
                                    text: (device.modelData.model || device.modelData.group || device.modelData.source || "—")
                                        + (device.modelData.parent_capacity_bytes ? " · " + page.size(device.modelData.parent_capacity_bytes) : "")
                                    font.bold: true
                                    elide: Text.ElideRight
                                }
                                Rectangle {
                                    color: "transparent"
                                    border.color: page.theme.border
                                    implicitWidth: connection.implicitWidth + 14
                                    implicitHeight: connection.implicitHeight + 4
                                    Caption {
                                        id: connection
                                        anchors.centerIn: parent
                                        theme: page.theme
                                        text: page.connection(device.modelData)
                                        font.pixelSize: 11
                                    }
                                }
                                Caption {
                                    theme: page.theme
                                    text: device.modelData.group || device.modelData.source || ""
                                    Layout.fillWidth: true
                                    muted: true
                                    font.pixelSize: 12
                                    elide: Text.ElideRight
                                }
                            }
                            AbstractButton {
                                id: partition
                                readonly property var entry: device.modelData
                                readonly property real used: page.ratio(entry)
                                Layout.fillWidth: true
                                implicitHeight: 42
                                leftPadding: page.narrow ? 8 : 28
                                rightPadding: 10
                                hoverEnabled: true
                                Accessible.name: entry.mountpoint || entry.source || ""
                                onClicked: {
                                    page.closePreview()
                                    page.selected = entry
                                    page.showDetail = true
                                }
                                background: Rectangle {
                                    color: page.selected?.id === partition.entry.id
                                        ? page.theme.selected : partition.hovered ? page.theme.surface : "transparent"
                                    border.width: partition.visualFocus ? 2 : page.selected?.id === partition.entry.id ? 1 : 0
                                    border.color: page.theme.accent
                                }
                                contentItem: RowLayout {
                                    // Below this width the row drops the bar and shortens the size column.
                                    readonly property bool tight: overview.availableWidth < 760
                                    spacing: 14
                                    Caption {
                                        theme: page.theme
                                        text: (partition.entry.device || partition.entry.source || "").split("/").pop()
                                            + (partition.entry.sharedMembers?.length > 1 ? page.tr("  Shared ×")
                                               + partition.entry.sharedMembers.length : "")
                                            + "\n" + (partition.entry.mountpoint || page.tr("Unmounted"))
                                            + (partition.entry.readonly ? page.tr("  · Read only") : "")
                                        Layout.preferredWidth: parent.tight ? 1 : 238
                                        Layout.minimumWidth: 0
                                        Layout.fillWidth: page.narrow || parent.tight
                                        elide: Text.ElideRight
                                        font.pixelSize: 12
                                    }
                                    Caption {
                                        theme: page.theme
                                        text: partition.entry.filesystem || "—"
                                        Layout.preferredWidth: 62
                                        muted: true
                                    }
                                    Rectangle {
                                        visible: !page.narrow && !parent.tight && Boolean(partition.entry.used_bytes)
                                        Layout.fillWidth: true
                                        implicitHeight: 4
                                        color: page.theme.track
                                        Rectangle {
                                            width: parent.width * partition.used
                                            height: parent.height
                                            color: partition.used >= 0.85 ? page.theme.warning : page.theme.accent
                                        }
                                    }
                                    Item { Layout.fillWidth: true; visible: !page.narrow && !parent.tight && !partition.entry.used_bytes }
                                    Caption {
                                        visible: !page.narrow
                                        theme: page.theme
                                        text: parent.tight
                                            ? (partition.entry.capacity_bytes ? page.size(partition.entry.capacity_bytes)
                                               + (partition.entry.used_bytes ? " · " + Math.round(partition.used * 100) + " %" : "") : "—")
                                            : partition.entry.capacity_bytes && partition.entry.used_bytes
                                            ? page.size(partition.entry.used_bytes) + page.tr(" of ")
                                                + page.size(partition.entry.capacity_bytes) + " · " + Math.round(partition.used * 100) + " %"
                                            : partition.entry.capacity_bytes ? page.tr("Size ") + page.size(partition.entry.capacity_bytes)
                                            : page.tr("Usage unknown")
                                        horizontalAlignment: Text.AlignRight
                                        Layout.preferredWidth: parent.tight ? 112 : 196
                                        elide: Text.ElideRight
                                        font.pixelSize: 11
                                    }
                                }
                            }
                        }
                    }

                }

                Rectangle { Layout.fillWidth: true; Layout.leftMargin: 18; Layout.rightMargin: 18; implicitHeight: 1; color: page.theme.border }
                RowLayout {
                    Layout.leftMargin: 18
                    spacing: 12
                    Caption { theme: page.theme; text: page.tr("Folders"); font.bold: true; font.pixelSize: 15 }
                    Caption { theme: page.theme; text: page.tr("Open any folder and explore it level by level."); muted: true }
                }
                GridLayout {
                    Layout.fillWidth: true
                    Layout.leftMargin: page.narrow ? 14 : 24
                    Layout.rightMargin: page.narrow ? 14 : 24
                    Layout.bottomMargin: 18
                    columns: page.narrow ? 2 : 4
                    rowSpacing: 8
                    columnSpacing: 8
                    CleanButton {
                        objectName: "storage-explore-home"
                        theme: page.theme
                        Layout.fillWidth: true
                        iconPath: "M3 11 12 4l9 7v9H3z"
                        alignLeft: true
                        text: page.tr("Home folder")
                        Layout.preferredHeight: 38
                        onClicked: page.engine.call("folder-info", { path: Quickshell.env("HOME") }, (data, failure) => {
                            if (failure)
                                page.error = failure
                            else
                                page.explore(data.folder)
                        })
                    }
                    Repeater {
                        model: page.folders
                        delegate: CleanButton {
                            required property var modelData
                            theme: page.theme
                            Layout.fillWidth: true
                            iconPath: "M3 6h7l2 2h9v11H3z"
                            alignLeft: true
                            text: page.folderName(modelData)
                            Layout.preferredHeight: 38
                            enabled: modelData.available
                            onClicked: page.explore(modelData)
                        }
                    }
                    CleanButton {
                        theme: page.theme
                        Layout.fillWidth: true
                        iconPath: "M12 5v14M5 12h14"
                        alignLeft: true
                        text: page.tr("Choose folder…")
                        Layout.columnSpan: 1
                        Layout.preferredHeight: 38
                        onClicked: page.openFolderChooser()
                    }
                }
            }
        }

        Rectangle {
            visible: (!page.narrow || page.showDetail) && (page.selected !== null || page.preview !== null)
            // The detail panel gives way to the charts on smaller windows.
            Layout.preferredWidth: Math.round(Math.max(320, Math.min(420, page.width * 0.38)))
            Layout.fillWidth: page.narrow
            Layout.fillHeight: true
            color: page.narrow ? page.theme.background : page.theme.surface

            Rectangle { anchors.left: parent.left; width: 1; height: parent.height; color: page.theme.border; visible: !page.narrow }
            ScrollView {
                id: detail
                anchors.fill: parent
                anchors.topMargin: 18
                anchors.bottomMargin: 18
                anchors.leftMargin: 20
                anchors.rightMargin: 20
                clip: true
                contentWidth: availableWidth

                ColumnLayout {
                    width: detail.availableWidth
                    spacing: 12
                    RowLayout {
                        Layout.fillWidth: true
                        spacing: 8
                        CleanButton { theme: page.theme; visible: page.narrow; text: page.tr("‹ Back"); onClicked: page.showDetail = false }
                        CleanButton {
                            objectName: "storage-preview-back"
                            theme: page.theme
                            visible: page.preview?.fromPartition === true
                            text: "‹ " + (page.selected?.device || page.selected?.source || "").split("/").pop()
                            Accessible.name: page.tr("Back to the partition")
                            onClicked: page.closePreview()
                        }
                        Caption {
                            theme: page.theme
                            muted: true
                            text: page.preview ? (page.preview.fromPartition ? page.tr("Contents") : page.tr("Folders"))
                                : (page.selected?.model || page.selected?.group || page.selected?.source || "")
                                    + (page.selected?.device ? " › " + page.selected.device.split("/").pop() : "")
                            font.pixelSize: 12
                            Layout.fillWidth: true
                            elide: Text.ElideRight
                        }
                        Caption { theme: page.theme; visible: page.narrow; muted: true; text: "Esc"; font.pixelSize: 11 }
                    }
                    Rectangle {
                        visible: page.narrow
                        Layout.fillWidth: true
                        implicitHeight: 1
                        color: page.theme.border
                    }
                    RowLayout {
                        visible: !page.preview
                        spacing: 10
                        Caption {
                            theme: page.theme
                            font.pixelSize: 18
                            font.bold: true
                            text: (page.selected?.device || page.selected?.source || "").split("/").pop()
                        }
                        Rectangle {
                            color: "transparent"
                            border.color: badge.color
                            implicitWidth: badge.implicitWidth + 14
                            implicitHeight: badge.implicitHeight + 4
                            Caption {
                                id: badge
                                anchors.centerIn: parent
                                theme: page.theme
                                text: page.selected?.mounted === false ? page.tr("Unmounted")
                                    : page.selected?.readonly ? page.tr("Read only") : page.tr("Mounted")
                                color: page.selected?.readonly ? page.theme.warning : page.theme.success
                                font.pixelSize: 11
                            }
                        }
                    }

                    Loader {
                        id: sidebarLoader
                        Layout.fillWidth: true
                        sourceComponent: page.preview ? folderPanel : partitionDetail
                    }
                }
            }
        }
    }

    function folderName(item) {
        switch (item?.id) {
        case "desktop": return tr("Desktop")
        case "documents": return tr("Documents")
        case "download":
        case "downloads": return tr("Downloads")
        case "pictures": return tr("Pictures")
        case "music": return tr("Music")
        case "videos": return tr("Videos")
        default: return item?.path?.split("/").filter(Boolean).pop() || item?.label || ""
        }
    }

    Component {
        id: folderPanel
        FolderExplorer {
            objectName: "folder-panel"
            mode: "panel"
            theme: page.theme
            engine: page.engine
            language: page.language
            onBusyState: (active, label) => page.busyState(active, label)
            onDetailRequested: hex => page.openDetail(hex)
            Component.onCompleted: open(page.preview)
        }
    }

    Component {
        id: partitionDetail
        ColumnLayout {
            spacing: 12
            GridLayout {
                Layout.fillWidth: true
                columns: 3
                uniformCellWidths: true
                columnSpacing: 12
                Repeater {
                    model: [
                        [page.tr("Used"), page.selected?.used_bytes],
                        [page.tr("Available"), page.selected?.available_bytes],
                        [page.tr("Total"), page.selected?.capacity_bytes]
                    ]
                    delegate: ColumnLayout {
                        required property var modelData
                        Layout.fillWidth: true
                        Caption { theme: page.theme; text: parent.modelData[0]; muted: true; font.pixelSize: 12 }
                        Caption { theme: page.theme; text: page.size(parent.modelData[1]); font.bold: true; font.pixelSize: 20 }
                    }
                }
            }
            Rectangle {
                Layout.fillWidth: true
                implicitHeight: 10
                color: page.theme.track
                Rectangle {
                    height: parent.height
                    width: parent.width * page.ratio(page.selected)
                    color: page.ratio(page.selected) >= 0.85 ? page.theme.warning : page.theme.accent
                }
            }
            Caption {
                theme: page.theme
                text: page.selected?.capacity_bytes
                    ? Math.round(page.ratio(page.selected) * 100) + page.tr(" % used · ")
                        + Math.round((1 - page.ratio(page.selected)) * 100) + page.tr(" % free")
                    : page.tr("Usage unknown")
                muted: true
            }
            GridLayout {
                columns: 2
                Layout.fillWidth: true
                columnSpacing: 16
                rowSpacing: 8

                Repeater {
                    model: [
                        page.tr("Mount point"), page.selected?.mountpoint || "—",
                        page.tr("Format"), page.selected?.filesystem || "—",
                        page.tr("Label"), page.selected?.label || "—",
                        page.tr("Device"), page.selected?.device || page.selected?.source || "—",
                        page.tr("Connection"), page.connection(page.selected)
                    ]
                    delegate: Caption {
                        required property string modelData
                        required property int index
                        theme: page.theme
                        text: modelData
                        muted: index % 2 === 0
                        Layout.fillWidth: index % 2 === 1
                        wrapMode: Text.WrapAnywhere
                    }
                }
            }
            Rectangle {
                visible: (page.selected?.sharedMembers?.length || 0) > 1
                Layout.fillWidth: true
                implicitHeight: sharedColumn.implicitHeight + 24
                color: page.theme.selected
                border.color: page.theme.accent
                ColumnLayout {
                    id: sharedColumn
                    anchors.left: parent.left
                    anchors.right: parent.right
                    anchors.top: parent.top
                    anchors.margins: 12
                    spacing: 8
                    Caption {
                        theme: page.theme
                        font.bold: true
                        font.pixelSize: 12
                        Layout.fillWidth: true
                        wrapMode: Text.Wrap
                        text: page.tr("Capacity shared by ")
                            + (page.selected?.sharedMembers?.length || 0) + page.tr(" subvolumes")
                    }
                    Caption {
                        theme: page.theme
                        font.pixelSize: 12
                        Layout.fillWidth: true
                        wrapMode: Text.Wrap
                        text: page.tr("These paths share the same ")
                            + page.size(page.selected?.capacity_bytes)
                            + page.tr(". Cleanit counts it once.")
                    }
                    Repeater {
                        model: page.selected?.sharedMembers || []
                        delegate: RowLayout {
                            required property var modelData
                            Layout.fillWidth: true
                            Caption {
                                theme: page.theme
                                text: parent.modelData.root.replace(/^\//, "") || "—"
                                muted: true
                                font.pixelSize: 12
                                Layout.preferredWidth: 70
                            }
                            Caption {
                                theme: page.theme
                                text: parent.modelData.path || "—"
                                font.pixelSize: 12
                                Layout.fillWidth: true
                                wrapMode: Text.WrapAnywhere
                            }
                        }
                    }
                }
            }
            Caption {
                visible: page.selected?.connection === "network"
                theme: page.theme
                text: page.tr("Network drive excluded")
                color: page.theme.warning
            }
            CleanButton {
                objectName: "storage-explore-volume"
                visible: Boolean(page.selected?.mountpoint) && page.selected?.mounted !== false
                theme: page.theme
                primary: true
                iconPath: "M3 6h7l2 2h9v11H3z"
                text: (page.selected?.connection === "network" || page.selected?.removable === true)
                    ? page.tr("Explore this time only") : page.tr("Explore contents")
                onClicked: page.explore({ path: page.selected.mountpoint, path_bytes_hex: page.selected.mountpoint_bytes_hex, fromPartition: true,
                                          includeExternal: page.selected.connection === "network" || page.selected.removable === true })
            }
            Caption {
                theme: page.theme
                text: page.tr("Information only: Cleanit does not mount or partition volumes.")
                muted: true
                Layout.fillWidth: true
                wrapMode: Text.Wrap
            }
        }
    }

    function connection(item) {
        switch (item?.connection) {
        case "network": return tr("Network")
        case "removable": return tr("Removable")
        case "local": return tr("Internal") + (item.transport ? " · " + item.transport.toUpperCase() : "")
        case "virtual": return tr("Virtual")
        default: return "—"
        }
    }
}
