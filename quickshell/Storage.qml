pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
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
    property var folder: null
    property var scan: null
    property var cache: ({})
    property var error: null
    property bool busy: false
    property bool narrow: width < 850
    property bool showDetail: false
    // "chart" is the default graphical overview; "detail" is the device list.
    property string overviewMode: "chart"
    property string chartType: "pie"
    property string search: ""
    property string age: ""
    property string minimumSize: ""
    property string fileType: ""
    property string order: "size"
    property bool includeExternal: false
    property var mountingWatcher: null
    readonly property var entries: scan?.entries || []
    property int pageRequest: 0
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

    function selectFolder(item) {
        folder = item
        scan = cache[item.path] || null
        ++pageRequest
        filters.stop()
        search = ""
        age = ""
        minimumSize = ""
        fileType = ""
        includeExternal = false
        showDetail = true
    }

    function analyze() {
        if (!folder || busy)
            return
        const target = folder.path
        busy = true
        error = null
        busyState(true, tr("Folder analysis"))
        engine.call("clean.scan", { root: target, root_bytes_hex: folder.path_bytes_hex,
                        category: "analysis", page_size: 100, include_external: includeExternal }, (data, failure) => {
            busy = false
            busyState(false, "")
            if (failure) {
                error = failure
                return
            }
            const result = Object.assign({}, data, {scanned_at: Math.floor(Date.now() / 1000)})
            cache[target] = result
            if (folder?.path === target)
                scan = result
        })
    }

    function fetchPage(append) {
        if (!scan?.manifest_id || (append && scan.next_cursor === null))
            return
        const previous = scan
        const serial = ++pageRequest
        const payload = { manifest_id: scan.manifest_id, cursor: append ? scan.next_cursor : 0,
                          page_size: 100, query: search.trim(), order }
        if (age.length)
            payload.older_than_days = Number(age)
        if (minimumSize.length)
            payload.min_bytes = Math.floor(Number(minimumSize) * 1000000)
        if (fileType.trim().length)
            payload.type = fileType.trim()
        engine.call("clean.page", payload, (data, failure) => {
            if (serial !== pageRequest || scan !== previous)
                return
            if (failure)
                error = failure
            else
                scan = Object.assign({}, previous, data, {
                    entries: append ? previous.entries.concat(data.entries || []) : data.entries || []
                })
        })
    }

    Timer {
        id: filters
        interval: 250
        onTriggered: page.fetchPage(false)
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
    Shortcut { sequence: "F5"; enabled: page.visible; onActivated: page.refresh() }
    Shortcut { sequence: "Escape"; enabled: page.visible && page.narrow && page.showDetail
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
                        selectFolder(data.folder)
                })
            }
        })
    }

    RowLayout {
        anchors.fill: parent
        spacing: 0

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
                    selectedId: page.folder === null ? page.selected?.id || "" : ""
                    chartType: page.chartType
                    onPicked: entry => {
                        page.selected = entry
                        page.folder = null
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
                                    page.selected = entry
                                    page.folder = null
                                    page.showDetail = true
                                }
                                background: Rectangle {
                                    color: page.folder === null && page.selected?.id === partition.entry.id
                                        ? page.theme.selected : partition.hovered ? page.theme.surface : "transparent"
                                    border.width: partition.visualFocus ? 2 : page.selected?.id === partition.entry.id && !page.folder ? 1 : 0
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
                    Caption { theme: page.theme; text: page.tr("Analysis is always on demand."); muted: true }
                }
                GridLayout {
                    Layout.fillWidth: true
                    Layout.leftMargin: page.narrow ? 14 : 24
                    Layout.rightMargin: page.narrow ? 14 : 24
                    Layout.bottomMargin: 18
                    columns: page.narrow ? 2 : 4
                    rowSpacing: 8
                    columnSpacing: 8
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
                            onClicked: page.selectFolder(modelData)
                        }
                    }
                    CleanButton {
                        theme: page.theme
                        Layout.fillWidth: true
                        iconPath: "M12 5v14M5 12h14"
                        alignLeft: true
                        text: page.tr("Choose folder…")
                        Layout.columnSpan: 2
                        Layout.preferredHeight: 38
                        onClicked: page.openFolderChooser()
                    }
                }
            }
        }

        Rectangle {
            visible: (!page.narrow || page.showDetail) && (page.selected !== null || page.folder !== null)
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
                        Caption {
                            theme: page.theme
                            muted: true
                            text: page.folder ? page.tr("Folders › ") + page.folderName(page.folder)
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
                        spacing: 10
                        Caption {
                            theme: page.theme
                            font.pixelSize: 18
                            font.bold: true
                            text: page.folder ? page.folderName(page.folder)
                                : (page.selected?.device || page.selected?.source || "").split("/").pop()
                        }
                        Rectangle {
                            visible: !page.folder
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
                        Layout.fillWidth: true
                        sourceComponent: page.folder ? folderDetail : partitionDetail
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
                visible: (page.selected?.connection === "network" || page.selected?.removable === true)
                    && Boolean(page.selected?.mountpoint)
                theme: page.theme
                text: page.tr("Include this time only")
                onClicked: {
                    page.selectFolder({ path: page.selected.mountpoint, path_bytes_hex: page.selected.mountpoint_bytes_hex,
                                        id: "custom", custom: true })
                    page.includeExternal = true
                    page.analyze()
                }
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

    function consumerType(item) {
        const extension = String(item.relative_path || item.path || "").split(".").pop().toLowerCase()
        switch (extension) {
        case "iso": return tr("Disk image")
        case "mp4": case "mkv": case "webm": case "mov": return tr("Video")
        case "zip": case "gz": case "xz": case "zst": case "tar": return tr("Archive")
        case "csv": case "json": return tr("Data")
        case "pdf": case "odt": case "txt": return tr("Document")
        default: return tr("File")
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

    Component {
        id: folderDetail
        ColumnLayout {
            spacing: 12
            Caption {
                theme: page.theme
                text: page.folder?.path || ""
                muted: true
                Layout.fillWidth: true
                wrapMode: Text.WrapAnywhere
            }
            GridLayout {
                columns: page.narrow ? 2 : 4
                Layout.fillWidth: true
                rowSpacing: 8
                columnSpacing: 8
                Repeater {
                    model: [
                        page.tr("Logical size"), page.size(page.scan?.totals?.logical_bytes),
                        page.tr("On disk"), page.size(page.scan?.totals?.allocated_bytes),
                        page.tr("Files"), String(page.scan?.totals?.files ?? "—"),
                        page.tr("Subcarpetas", "Folders"), String(page.scan?.totals?.directories ?? "—"),
                        page.tr("Modified"), Format.at(page.folder?.modified_unix_seconds, page.language),
                        page.narrow ? page.tr("Last calculation") : page.tr("Type"),
                        page.narrow ? Format.at(page.scan?.scanned_at, page.language)
                            : page.folder?.custom ? page.tr("Custom") : "XDG"
                    ]
                    delegate: Caption {
                        required property int index
                        required property string modelData
                        theme: page.theme
                        text: modelData
                        muted: index % 2 === 0
                        Layout.fillWidth: index % 2 === 1
                        font.pixelSize: 11
                        wrapMode: Text.Wrap
                    }
                }
            }
            RowLayout {
                Layout.fillWidth: true
                CleanButton {
                    theme: page.theme
                    text: page.busy ? page.tr("Cancel scan")
                        : page.scan ? page.tr("Scan again") : page.tr("Analyze folder")
                    onClicked: page.busy ? page.engine.call("work.cancel", {}, null) : page.analyze()
                }
                CleanButton {
                    theme: page.theme
                    text: page.tr("Open location")
                    onClicked: page.engine.call("open-location", page.folder.path_bytes_hex ? {path_bytes_hex: page.folder.path_bytes_hex}
                        : {path: page.folder.path}, (_, failure) => { if (failure) page.error = failure })
                }
            }
            Caption {
                theme: page.theme
                visible: page.error !== null || (page.scan?.state === "partial" || page.scan?.state === "cancelled")
                color: page.theme.warning
                Layout.fillWidth: true
                wrapMode: Text.WrapAnywhere
                text: page.error?.detail || (page.scan?.state === "cancelled" ? page.tr("Scan cancelled")
                    : page.tr("Partial result"))
            }
            Caption { theme: page.theme; font.bold: true; text: page.tr("Top consumers"); visible: page.scan !== null }
            RowLayout {
                visible: page.scan !== null
                Layout.fillWidth: true
                TextField {
                    Layout.fillWidth: true
                    color: page.theme.text
                    placeholderTextColor: page.theme.muted
                    font.family: page.theme.font
                    background: Rectangle { color: page.theme.raised; border.color: parent.activeFocus ? page.theme.accent : page.theme.border }
                    placeholderText: page.tr("Filter by name")
                    text: page.search
                    onTextEdited: { page.search = text; filters.restart() }
                }
                ComboBox {
                    font.family: page.theme.font
                    palette.text: page.theme.text
                    palette.buttonText: page.theme.text
                    palette.base: page.theme.raised
                    palette.button: page.theme.raised
                    palette.highlight: page.theme.selected
                    palette.highlightedText: page.theme.text
                    model: [page.tr("Size"), page.tr("Name"), page.tr("Date")]
                    onActivated: index => { page.order = ["size", "name", "date"][index]; page.fetchPage(false) }
                }
            }
            RowLayout {
                Layout.fillWidth: true
                visible: page.scan !== null
                TextField {
                    Layout.fillWidth: true
                    color: page.theme.text
                    placeholderTextColor: page.theme.muted
                    font.family: page.theme.font
                    background: Rectangle { color: page.theme.raised; border.color: parent.activeFocus ? page.theme.accent : page.theme.border }
                    placeholderText: page.tr("Older than … days")
                    text: page.age
                    validator: IntValidator { bottom: 0 }
                    inputMethodHints: Qt.ImhDigitsOnly
                    onTextEdited: { page.age = text; filters.restart() }
                }
                TextField {
                    Layout.fillWidth: true
                    color: page.theme.text
                    placeholderTextColor: page.theme.muted
                    font.family: page.theme.font
                    background: Rectangle { color: page.theme.raised; border.color: parent.activeFocus ? page.theme.accent : page.theme.border }
                    placeholderText: page.tr("Min. size MB")
                    text: page.minimumSize
                    validator: IntValidator { bottom: 0 }
                    inputMethodHints: Qt.ImhDigitsOnly
                    onTextEdited: { page.minimumSize = text; filters.restart() }
                }
                TextField {
                    Layout.fillWidth: true
                    color: page.theme.text
                    placeholderTextColor: page.theme.muted
                    font.family: page.theme.font
                    background: Rectangle { color: page.theme.raised; border.color: parent.activeFocus ? page.theme.accent : page.theme.border }
                    placeholderText: page.tr("Extension")
                    text: page.fileType
                    onTextEdited: { page.fileType = text; filters.restart() }
                }
            }
            Caption {
                theme: page.theme
                muted: true
                visible: page.scan !== null && page.entries.length === 0
                text: page.tr("No files match the filters")
            }
            Repeater {
                model: page.entries
                delegate: RowLayout {
                    id: consumer
                    required property var modelData
                    Layout.fillWidth: true
                    Layout.preferredHeight: 40
                    Glyph { color: page.theme.secondary; path: "M6 3h8l4 4v14H6z M14 3v5h4" }
                    ColumnLayout {
                        Layout.fillWidth: true
                        spacing: 2
                        Caption {
                            theme: page.theme
                            text: String(consumer.modelData.relative_path || consumer.modelData.name || consumer.modelData.path || "")
                            elide: Text.ElideRight
                            Layout.fillWidth: true
                        }
                        Caption {
                            theme: page.theme
                            text: page.consumerType(consumer.modelData) + " · " + Format.at(consumer.modelData.modified_unix, page.language)
                            elide: Text.ElideRight
                            Layout.fillWidth: true
                            muted: true
                            font.pixelSize: 11
                        }
                    }
                    Caption { theme: page.theme; muted: true; text: page.size(consumer.modelData.logical_bytes || consumer.modelData.size_bytes) }
                    CleanButton {
                        theme: page.theme
                        text: ""
                        iconPath: "M13 4h7v7m0-7L9 15m-4 4h14v-5M5 19V5h5"
                        Accessible.name: page.tr("Open location")
                        onClicked: {
                            const item = consumer.modelData
                            page.engine.call("open-location", item.path_bytes_hex ? {path_bytes_hex: item.path_bytes_hex} : {path: item.path},
                                (_, failure) => { if (failure) page.error = failure })
                        }
                    }
                }
            }
            CleanButton { theme: page.theme; visible: Boolean(page.scan?.next_cursor); text: page.tr("Show more"); onClicked: page.fetchPage(true) }
        }
    }
}
