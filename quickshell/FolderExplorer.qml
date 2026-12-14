pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import "format.js" as Format
import "translations.js" as Translations

// Folder explorer: one recursive analysis, then free navigation at any depth.
// Left: a map of the current folder. Right: its summary and below it the
// list of folders and files with their sizes.
Item {
    id: explorer
    required property Theme theme
    required property Engine engine
    required property string language
    // "full" fills the page; "panel" is the compact summary for the Storage sidebar.
    property string mode: "full"
    readonly property bool panel: mode === "panel"
    // { path, path_bytes_hex, includeExternal, focus_hex }
    property var start: null
    // A folder chosen while an analysis was still running; opened once it stops.
    property var pending: null
    property var listing: null
    property string indexId: ""
    property bool scanning: false
    property var progress: null
    property var error: null
    property string order: "size"
    property string show: "all"
    property string query: ""
    property bool showHidden: true
    property string tab: "content"
    property int request: 0
    property bool loadingMore: false
    readonly property bool wide: width >= 980
    readonly property var entries: (listing?.entries || []).filter(entry => showHidden || !entry.hidden)
    readonly property real folderBytes: Number(listing?.summary?.allocated_bytes || 0)
    readonly property bool atIndexRoot: !listing?.parent_bytes_hex
    signal closed()
    // Panel mode: open the full explorer at this folder.
    signal detailRequested(string hex)
    implicitHeight: panel ? panelColumn.implicitHeight : 0
    signal busyState(bool active, string label)

    function tr(source) { return Translations.screen(language, source) }
    function size(value) { return Format.bytes(value, language) }
    function bytesOf(entry) { return Number(entry?.allocated_bytes || 0) }
    function percentText(part, whole) {
        if (!(whole > 0)) return ""
        const value = part / whole * 100
        return value > 0 && value < 1 ? "<1 %" : Math.round(value) + " %"
    }

    // Categorical slots validated for the light and dark Cleanit surfaces
    // (shared with StorageCharts); "other" stays neutral.
    readonly property var kinds: ["images", "video", "audio", "documents", "archives", "code", "other"]
    readonly property var series: theme.light
        ? ["#257de0", "#f47230", "#00b894", "#f2a600", "#ee7fac", "#008a17"]
        : ["#338ced", "#e76624", "#00a888", "#d28e05", "#e24d8b", "#0aac23"]
    function kindColor(kind) {
        const index = kinds.indexOf(kind)
        return index >= 0 && index < series.length ? series[index] : theme.muted
    }
    function kindLabel(kind) {
        switch (kind) {
        case "images": return tr("Images")
        case "video": return tr("Video")
        case "audio": return tr("Audio")
        case "documents": return tr("Documents")
        case "archives": return tr("Archives")
        case "code": return tr("Code")
        default: return tr("Other")
        }
    }
    readonly property var composition: {
        const kindsBytes = listing?.summary?.kinds || {}
        return kinds.map(kind => ({ kind, bytes: Number(kindsBytes[kind] || 0) }))
            .filter(row => row.bytes > 0)
            .sort((a, b) => b.bytes - a.bytes)
    }

    function count(value, one, many) {
        const number = Number(value || 0)
        return number.toLocaleString(Qt.locale(language), "f", 0) + " " + (number === 1 ? tr(one) : tr(many))
    }
    function parentHex(hex) {
        for (let i = hex.length - 2; i > 0; i -= 2) {
            if (hex.substr(i, 2) === "2f")
                return hex.slice(0, i)
        }
        return hex
    }
    function reasonText(reason) {
        switch (reason) {
        case "permission_denied": return tr("some folders could not be read")
        case "mount_boundary": return tr("other volumes are not included")
        case "entry_limit": return tr("too many folders, the rest was skipped")
        case "cancelled": return tr("analysis cancelled")
        default: return tr("some items changed or could not be read")
        }
    }

    // ---------------------------------------------------------------- engine

    function open(target) {
        if (scanning) {
            pending = target
            cancel()
            return
        }
        start = target
        listing = null
        indexId = ""
        error = null
        query = ""
        tab = "content"
        engine.call("explore.recent", {}, (data, failure) => {
            if (start !== target)
                return
            const items = (data?.items || []).filter(item => item.state !== "cancelled")
            const root = String(target.path || "").replace(/\/$/, "")
            // Reuse the newest analysis of this folder or of one containing it.
            const hit = items.find(item => item.root === (root || "/"))
                || items.find(item => (root + "/").startsWith(item.root.replace(/\/$/, "") + "/"))
            if (hit) {
                indexId = hit.index_id
                navigate(target.focus_hex || target.path_bytes_hex, true)
            } else {
                scan()
            }
        })
    }

    function scan() {
        if (scanning || !start)
            return
        const keep = listing?.path_bytes_hex
        scanning = true
        progress = null
        error = null
        busyState(true, tr("Folder analysis"))
        engine.call("explore.scan", { root: start.path, root_bytes_hex: start.path_bytes_hex,
                    include_external: start.includeExternal === true, limit: 500, largest: 50 }, (data, failure) => {
            scanning = false
            busyState(false, "")
            if (pending) {
                const next = pending
                pending = null
                open(next)
                return
            }
            if (failure) {
                error = failure
                return
            }
            indexId = data.index_id
            if (keep && keep !== data.path_bytes_hex && keep.startsWith(data.root_bytes_hex))
                navigate(keep)
            else
                show_(data)
        }, update => progress = update)
    }

    function statusText() {
        if (error)
            return error.detail
        if (scanning) {
            const p = progress
            return tr("Analyzing…") + (p ? " " + count(p.files, "file", "files")
                + " · " + size(p.allocated_bytes) + (p.current ? " · " + p.current : "") : "")
        }
        if (!listing)
            return tr("Looking for a previous analysis…")
        const reasons = (listing.partial_reasons || []).map(reason => reasonText(reason))
        return tr("Analyzed ") + Format.at(listing.scanned_at, language)
            + (reasons.length ? " · " + tr("partial: ") + reasons.join(", ") : "")
            + " · " + tr("sizes are space used on disk")
    }

    function cancel() {
        engine.call("work.cancel", {}, null)
    }

    function show_(data) {
        if (data.path_bytes_hex !== listing?.path_bytes_hex)
            list.currentIndex = -1
        listing = data
    }

    function navigate(hex, fallbackToScan) {
        if (!indexId)
            return
        const serial = ++request
        error = null
        const payload = { index_id: indexId, order, show, query: query.trim(), limit: 500, largest: 50 }
        if (hex)
            payload.path_bytes_hex = hex
        engine.call("explore.list", payload, (data, failure) => {
            if (serial !== request)
                return
            if (failure) {
                if (failure.technical === "index_not_found" || fallbackToScan) {
                    indexId = ""
                    scan()
                } else {
                    error = failure
                }
                return
            }
            show_(data)
        })
    }

    function loadMore() {
        if (loadingMore || listing?.next_cursor === null || listing?.next_cursor === undefined)
            return
        const previous = listing
        const serial = ++request
        loadingMore = true
        engine.call("explore.list", { index_id: indexId, path_bytes_hex: previous.path_bytes_hex, order, show,
                     query: query.trim(), limit: 500, cursor: previous.next_cursor, largest: 50 }, (data, failure) => {
            loadingMore = false
            if (serial !== request || listing !== previous)
                return
            if (failure)
                error = failure
            else
                listing = Object.assign({}, data, { entries: previous.entries.concat(data.entries || []) })
        })
    }

    function enter(entry) {
        if (entry?.type !== "folder" || entry.allocated_bytes === null || entry.allocated_bytes === undefined)
            return false
        if (panel) {
            detailRequested(entry.path_bytes_hex)
            return true
        }
        query = ""
        filter.text = ""
        navigate(entry.path_bytes_hex)
        return true
    }

    function up() {
        if (listing?.parent_bytes_hex) {
            query = ""
            filter.text = ""
            navigate(listing.parent_bytes_hex)
        }
    }

    function reload() { navigate(listing?.path_bytes_hex) }

    function openLocation(entry) {
        engine.call("open-location", { path_bytes_hex: entry.path_bytes_hex }, (_, failure) => {
            if (failure)
                error = failure
        })
    }

    function copyPath(entry) {
        clipboard.text = entry.path
        clipboard.selectAll()
        clipboard.copy()
        copied.text = tr("Path copied")
        copied.restart()
    }

    TextEdit { id: clipboard; visible: false }
    Timer {
        id: copied
        property string text: ""
        interval: 1800
        onTriggered: text = ""
    }
    Timer {
        id: filterDelay
        interval: 250
        onTriggered: explorer.reload()
    }

    Shortcut { sequences: ["Backspace", "Alt+Left", "Alt+Up"]; enabled: explorer.visible && !explorer.panel && !filter.activeFocus; onActivated: explorer.up() }
    Shortcut { sequence: "Ctrl+F"; enabled: explorer.visible && !explorer.panel; onActivated: { explorer.tab = "content"; filter.forceActiveFocus() } }
    Shortcut {
        sequence: "Escape"
        enabled: explorer.visible && !explorer.panel
        onActivated: {
            if (filter.text.length) {
                filter.text = ""
                explorer.query = ""
                explorer.reload()
            } else {
                explorer.closed()
            }
        }
    }
    Shortcut { sequence: "F5"; enabled: explorer.visible && !explorer.panel && !explorer.scanning; onActivated: explorer.scan() }

    // ---------------------------------------------------------------- layout

    // ------------------------------------------------------------ panel mode

    ColumnLayout {
        id: panelColumn
        visible: explorer.panel
        width: explorer.width
        spacing: 12

        FolderSummary {
            Layout.fillWidth: true
            explorer: explorer
            compact: true
        }
        RowLayout {
            Layout.fillWidth: true
            spacing: 8
            Rectangle {
                visible: explorer.scanning
                implicitWidth: 8
                implicitHeight: 8
                radius: 4
                color: explorer.theme.accent
                SequentialAnimation on opacity {
                    running: explorer.scanning && explorer.panel
                    loops: Animation.Infinite
                    NumberAnimation { to: 0.25; duration: 600 }
                    NumberAnimation { to: 1; duration: 600 }
                }
            }
            Caption {
                Layout.fillWidth: true
                theme: explorer.theme
                color: explorer.error ? explorer.theme.warning : explorer.theme.muted
                font.pixelSize: 12
                wrapMode: Text.Wrap
                maximumLineCount: 3
                elide: Text.ElideRight
                text: explorer.statusText()
            }
        }
        Caption {
            visible: explorer.entries.length > 0
            theme: explorer.theme
            font.bold: true
            text: explorer.tr("What takes up the most space")
        }
        ColumnLayout {
            Layout.fillWidth: true
            spacing: 0
            Repeater {
                model: explorer.panel ? explorer.entries.slice(0, 5) : []
                delegate: EntryRow {
                    explorer: explorer
                    Layout.fillWidth: true
                }
            }
        }
        Caption {
            visible: (explorer.listing?.total_entries || 0) > 5
            theme: explorer.theme
            muted: true
            font.pixelSize: 12
            text: explorer.listing?.total_entries === 6 ? explorer.tr("1 more item")
                : explorer.tr("%1 more items").replace("%1",
                    Number(explorer.listing?.total_entries - 5).toLocaleString(Qt.locale(explorer.language), "f", 0))
        }
        Caption {
            visible: explorer.listing !== null && explorer.entries.length === 0
            theme: explorer.theme
            muted: true
            text: explorer.listing?.unreadable ? explorer.tr("Cleanit cannot read this folder.") : explorer.tr("This folder is empty.")
        }
        CleanButton {
            objectName: "explorer-detail"
            Layout.fillWidth: true
            theme: explorer.theme
            primary: true
            iconPath: "M4 4h16v16H4zM4 9h16M9 9v11"
            text: explorer.tr("View detail")
            enabled: explorer.listing !== null && !explorer.scanning
            onClicked: explorer.detailRequested(explorer.listing.path_bytes_hex)
        }
        RowLayout {
            Layout.fillWidth: true
            spacing: 8
            CleanButton {
                Layout.fillWidth: true
                theme: explorer.theme
                iconPath: explorer.scanning ? "M6 6l12 12M18 6 6 18" : "M20 11a8 8 0 1 0-2.3 5.7M20 4v7h-7"
                text: explorer.scanning ? explorer.tr("Cancel") : explorer.tr("Analyze again")
                enabled: explorer.start !== null
                onClicked: explorer.scanning ? explorer.cancel() : explorer.scan()
            }
            CleanButton {
                Layout.fillWidth: true
                theme: explorer.theme
                iconPath: "M13 4h7v7m0-7L9 15m-4 4h14v-5M5 19V5h5"
                text: explorer.tr("Open location")
                enabled: explorer.listing !== null
                onClicked: explorer.openLocation(explorer.listing)
            }
        }
    }

    // ------------------------------------------------------------- full mode

    ColumnLayout {
        anchors.fill: parent
        visible: !explorer.panel
        spacing: 0

        // Toolbar: back to drives, up, breadcrumbs and actions.
        ColumnLayout {
            Layout.fillWidth: true
            Layout.margins: 16
            Layout.bottomMargin: 10
            spacing: 8

            RowLayout {
                Layout.fillWidth: true
                spacing: 8
                CleanButton {
                    objectName: "explorer-back"
                    theme: explorer.theme
                    text: explorer.wide ? explorer.tr("‹ Drives") : "‹"
                    Accessible.name: explorer.tr("Back to drives")
                    onClicked: explorer.closed()
                }
                CleanButton {
                    objectName: "explorer-up"
                    theme: explorer.theme
                    text: ""
                    iconPath: "M12 19V5m-6 6 6-6 6 6"
                    enabled: Boolean(explorer.listing?.parent_bytes_hex)
                    Accessible.name: explorer.tr("Up one level")
                    ToolTip.visible: hovered
                    ToolTip.text: explorer.tr("Up one level") + " (Backspace)"
                    onClicked: explorer.up()
                }
                // Breadcrumbs: long paths keep the first crumb and the last three.
                Item {
                    Layout.fillWidth: true
                    implicitHeight: 32
                    clip: true
                    Row {
                        id: crumbsRow
                        anchors.verticalCenter: parent.verticalCenter
                        anchors.right: width > parent.width ? parent.right : undefined
                        spacing: 2
                        Repeater {
                            model: {
                                const crumbs = explorer.listing?.breadcrumbs || []
                                return crumbs.length > 5 ? [crumbs[0], null].concat(crumbs.slice(-3)) : crumbs
                            }
                            delegate: Row {
                                id: crumb
                                required property var modelData
                                required property int index
                                readonly property bool last: index === (explorer.listing?.breadcrumbs?.length > 5 ? 4
                                    : (explorer.listing?.breadcrumbs?.length || 0) - 1)
                                spacing: 2
                                Caption {
                                    visible: crumb.index > 0
                                    theme: explorer.theme
                                    muted: true
                                    text: "›"
                                    anchors.verticalCenter: parent.verticalCenter
                                }
                                Rectangle {
                                    implicitWidth: crumbLabel.implicitWidth + 12
                                    implicitHeight: 26
                                    radius: 4
                                    color: crumbArea.containsMouse && !crumb.last && crumb.modelData ? explorer.theme.selected : "transparent"
                                    Caption {
                                        id: crumbLabel
                                        anchors.centerIn: parent
                                        theme: explorer.theme
                                        text: crumb.modelData ? crumb.modelData.name : "…"
                                        font.bold: crumb.last
                                        muted: !crumb.last
                                    }
                                    MouseArea {
                                        id: crumbArea
                                        anchors.fill: parent
                                        hoverEnabled: true
                                        enabled: Boolean(crumb.modelData) && !crumb.last
                                        cursorShape: Qt.PointingHandCursor
                                        onClicked: {
                                            explorer.query = ""
                                            filter.text = ""
                                            explorer.navigate(crumb.modelData.path_bytes_hex)
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                CleanButton {
                    objectName: "explorer-rescan"
                    theme: explorer.theme
                    text: explorer.scanning ? explorer.tr("Cancel") : explorer.wide ? explorer.tr("Analyze again") : ""
                    iconPath: explorer.scanning ? "M6 6l12 12M18 6 6 18" : "M20 11a8 8 0 1 0-2.3 5.7M20 4v7h-7"
                    Accessible.name: explorer.scanning ? explorer.tr("Cancel") : explorer.tr("Analyze again")
                    enabled: explorer.start !== null
                    onClicked: explorer.scanning ? explorer.cancel() : explorer.scan()
                }
                CleanButton {
                    theme: explorer.theme
                    text: explorer.wide ? explorer.tr("Open location") : ""
                    iconPath: "M13 4h7v7m0-7L9 15m-4 4h14v-5M5 19V5h5"
                    Accessible.name: explorer.tr("Open location")
                    enabled: explorer.listing !== null
                    onClicked: explorer.openLocation(explorer.listing)
                }
            }

            // Status: progress while indexing, otherwise when and how complete.
            RowLayout {
                Layout.fillWidth: true
                spacing: 10
                Rectangle {
                    visible: explorer.scanning
                    implicitWidth: 8
                    implicitHeight: 8
                    radius: 4
                    color: explorer.theme.accent
                    SequentialAnimation on opacity {
                        running: explorer.scanning
                        loops: Animation.Infinite
                        NumberAnimation { to: 0.25; duration: 600 }
                        NumberAnimation { to: 1; duration: 600 }
                    }
                }
                Caption {
                    Layout.fillWidth: true
                    theme: explorer.theme
                    muted: !explorer.error
                    color: explorer.error ? explorer.theme.warning : explorer.theme.muted
                    font.pixelSize: 12
                    elide: Text.ElideMiddle
                    text: explorer.statusText()
                }
                Caption {
                    visible: copied.text.length > 0
                    theme: explorer.theme
                    color: explorer.theme.success
                    font.pixelSize: 12
                    text: copied.text
                }
            }
        }

        Rectangle { Layout.fillWidth: true; implicitHeight: 1; color: explorer.theme.border }

        GridLayout {
            Layout.fillWidth: true
            Layout.fillHeight: true
            columns: explorer.wide ? 2 : 1
            rowSpacing: 0
            columnSpacing: 0

            // ------------------------------------------------------- map
            ColumnLayout {
                // On short, narrow windows the list matters more than the map.
                visible: explorer.wide || explorer.height >= 700
                Layout.fillWidth: true
                Layout.fillHeight: explorer.wide
                Layout.preferredHeight: explorer.wide ? -1 : Math.max(140, Math.min(230, explorer.height * 0.2))
                Layout.margins: 16
                spacing: 10

                RowLayout {
                    Layout.fillWidth: true
                    Caption {
                        theme: explorer.theme
                        font.bold: true
                        text: explorer.tr("Map")
                    }
                    Caption {
                        Layout.fillWidth: true
                        theme: explorer.theme
                        muted: true
                        font.pixelSize: 12
                        elide: Text.ElideRight
                        text: explorer.tr("area = size · color = main file type · click a folder to open it")
                    }
                }
                FolderMap {
                    id: map
                    Layout.fillWidth: true
                    Layout.fillHeight: true
                    explorer: explorer
                }
            }

            // ------------------------------------------- summary + list
            Rectangle {
                Layout.fillWidth: !explorer.wide
                Layout.fillHeight: true
                Layout.preferredWidth: explorer.wide ? Math.round(Math.max(440, Math.min(640, explorer.width * 0.47))) : -1
                color: explorer.wide ? explorer.theme.surface : explorer.theme.background
                Rectangle { visible: explorer.wide; width: 1; height: parent.height; color: explorer.theme.border }
                Rectangle { visible: !explorer.wide; width: parent.width; height: 1; color: explorer.theme.border }

                ColumnLayout {
                    anchors.fill: parent
                    anchors.margins: 16
                    spacing: 12

                    FolderSummary {
                        Layout.fillWidth: true
                        explorer: explorer
                        compact: explorer.wide ? explorer.height < 620 : explorer.height < 1000
                    }

                    // Tabs and filters.
                    RowLayout {
                        Layout.fillWidth: true
                        spacing: 6
                        Repeater {
                            model: [["content", explorer.tr("Contents")], ["largest", explorer.tr("Largest files")]]
                            delegate: CleanButton {
                                required property var modelData
                                objectName: "explorer-tab-" + modelData[0]
                                theme: explorer.theme
                                primary: explorer.tab === modelData[0]
                                text: modelData[1] + (modelData[0] === "content" && explorer.listing
                                    ? " · " + Number(explorer.listing.total_entries).toLocaleString(Qt.locale(explorer.language), "f", 0) : "")
                                onClicked: explorer.tab = modelData[0]
                            }
                        }
                        Item { Layout.fillWidth: true }
                        CleanCheck {
                            visible: explorer.tab === "content"
                            theme: explorer.theme
                            text: explorer.tr("Hidden")
                            checked: explorer.showHidden
                            onToggled: explorer.showHidden = checked
                        }
                    }
                    RowLayout {
                        Layout.fillWidth: true
                        visible: explorer.tab === "content"
                        spacing: 6
                        TextField {
                            id: filter
                            objectName: "explorer-filter"
                            Layout.fillWidth: true
                            Layout.minimumWidth: 80
                            color: explorer.theme.text
                            placeholderTextColor: explorer.theme.muted
                            font.family: explorer.theme.font
                            font.pixelSize: 12
                            background: Rectangle { color: explorer.theme.raised; border.color: filter.activeFocus ? explorer.theme.accent : explorer.theme.border }
                            placeholderText: explorer.tr("Filter this folder (Ctrl+F)")
                            onTextEdited: { explorer.query = text; filterDelay.restart() }
                            Keys.onDownPressed: { list.forceActiveFocus(); list.currentIndex = 0 }
                        }
                        Repeater {
                            model: [["all", explorer.tr("All")], ["folders", explorer.tr("Folders")], ["files", explorer.tr("Files")]]
                            delegate: CleanButton {
                                required property var modelData
                                theme: explorer.theme
                                primary: explorer.show === modelData[0]
                                text: modelData[1]
                                leftPadding: 8
                                rightPadding: 8
                                onClicked: { explorer.show = modelData[0]; explorer.reload() }
                            }
                        }
                        ComboBox {
                            id: orderBox
                            objectName: "explorer-order"
                            Layout.preferredWidth: 118
                            font.family: explorer.theme.font
                            font.pixelSize: 12
                            palette.text: explorer.theme.text
                            palette.buttonText: explorer.theme.text
                            palette.base: explorer.theme.raised
                            palette.button: explorer.theme.raised
                            palette.window: explorer.theme.raised
                            palette.highlight: explorer.theme.selected
                            palette.highlightedText: explorer.theme.text
                            readonly property var keys: ["size", "name", "date", "items"]
                            model: [explorer.tr("Size"), explorer.tr("Name"), explorer.tr("Date"), explorer.tr("Items")]
                            currentIndex: keys.indexOf(explorer.order)
                            onActivated: index => { explorer.order = keys[index]; explorer.reload() }
                        }
                    }

                    // Contents of the current folder.
                    ListView {
                        id: list
                        objectName: "explorer-list"
                        Layout.fillWidth: true
                        Layout.fillHeight: true
                        Layout.minimumHeight: 120
                        visible: explorer.tab === "content"
                        clip: true
                        model: explorer.entries
                        currentIndex: -1
                        keyNavigationEnabled: true
                        highlightMoveDuration: 0
                        boundsBehavior: Flickable.StopAtBounds
                        ScrollBar.vertical: ScrollBar {}
                        Keys.onReturnPressed: explorer.enter(explorer.entries[currentIndex])
                        Keys.onEnterPressed: explorer.enter(explorer.entries[currentIndex])
                        Keys.onRightPressed: explorer.enter(explorer.entries[currentIndex])
                        Keys.onLeftPressed: explorer.up()
                        onAtYEndChanged: if (atYEnd && count > 0) explorer.loadMore()
                        delegate: EntryRow {
                            explorer: explorer
                            width: ListView.view.width
                            current: ListView.isCurrentItem
                            onPicked: { list.currentIndex = index; list.forceActiveFocus() }
                        }
                        Caption {
                            anchors.centerIn: parent
                            width: parent.width - 40
                            horizontalAlignment: Text.AlignHCenter
                            wrapMode: Text.Wrap
                            visible: explorer.listing !== null && list.count === 0
                            theme: explorer.theme
                            muted: true
                            text: explorer.listing?.unreadable ? explorer.tr("Cleanit cannot read this folder.")
                                : explorer.query.length ? explorer.tr("Nothing matches the filter.")
                                : explorer.tr("This folder is empty.")
                        }
                    }

                    // Largest files anywhere below the current folder.
                    ListView {
                        id: largest
                        objectName: "explorer-largest"
                        Layout.fillWidth: true
                        Layout.fillHeight: true
                        Layout.minimumHeight: 120
                        visible: explorer.tab === "largest"
                        clip: true
                        model: explorer.listing?.largest || []
                        boundsBehavior: Flickable.StopAtBounds
                        ScrollBar.vertical: ScrollBar {}
                        delegate: EntryRow {
                            explorer: explorer
                            width: ListView.view.width
                            showRelative: true
                        }
                        Caption {
                            anchors.centerIn: parent
                            visible: explorer.listing !== null && largest.count === 0
                            theme: explorer.theme
                            muted: true
                            text: explorer.tr("No files below this folder.")
                        }
                    }
                }
            }
        }
    }

    // ---------------------------------------------------------------- pieces

    component EntryRow: Rectangle {
        id: row
        required property var explorer
        required property var modelData
        required property int index
        property bool current: false
        property bool showRelative: false
        signal picked()
        readonly property var entry: modelData
        readonly property bool folder: entry.type === "folder"
        readonly property bool known: entry.allocated_bytes !== null && entry.allocated_bytes !== undefined
        readonly property bool enterable: folder && known
        readonly property real share: explorer.folderBytes > 0 ? explorer.bytesOf(entry) / explorer.folderBytes : 0
        implicitHeight: 48
        color: current ? explorer.theme.selected : rowArea.containsMouse ? explorer.theme.raised : "transparent"
        radius: 4

        MouseArea {
            id: rowArea
            anchors.fill: parent
            hoverEnabled: true
            acceptedButtons: Qt.LeftButton
            cursorShape: row.enterable ? Qt.PointingHandCursor : Qt.ArrowCursor
            onClicked: {
                row.picked()
                if (row.showRelative)
                    row.explorer.navigate(row.explorer.parentHex(row.entry.path_bytes_hex))
                else
                    row.explorer.enter(row.entry)
            }
            onDoubleClicked: if (!row.folder) row.explorer.openLocation(row.entry)
        }

        RowLayout {
            anchors.fill: parent
            anchors.leftMargin: 8
            anchors.rightMargin: 8
            spacing: 10

            Glyph {
                implicitWidth: 18
                implicitHeight: 18
                width: 18
                height: 18
                color: row.entry.type === "link" ? row.explorer.theme.muted : row.explorer.kindColor(row.entry.kind)
                path: row.folder ? "M3 6h7l2 2h9v11H3z"
                    : row.entry.type === "link" ? "M10 14a4 4 0 0 0 5.7 0l3-3a4 4 0 0 0-5.7-5.7l-1 1M14 10a4 4 0 0 0-5.7 0l-3 3a4 4 0 0 0 5.7 5.7l1-1"
                    : "M6 3h8l4 4v14H6z M14 3v5h4"
            }

            ColumnLayout {
                Layout.fillWidth: true
                Layout.minimumWidth: 0
                spacing: 3
                Caption {
                    Layout.fillWidth: true
                    theme: row.explorer.theme
                    text: row.entry.name
                    font.bold: row.folder
                    elide: Text.ElideMiddle
                }
                // Share of the current folder.
                Rectangle {
                    visible: !row.showRelative
                    Layout.fillWidth: true
                    implicitHeight: 3
                    radius: 2
                    color: row.explorer.theme.track
                    Rectangle {
                        height: parent.height
                        radius: 2
                        width: row.known ? Math.max(row.share > 0 ? 2 : 0, parent.width * row.share) : 0
                        color: row.entry.type === "link" ? row.explorer.theme.muted : row.explorer.kindColor(row.entry.kind)
                    }
                }
                Caption {
                    Layout.fillWidth: true
                    theme: row.explorer.theme
                    muted: true
                    font.pixelSize: 11
                    elide: Text.ElideMiddle
                    text: {
                        const e = row.entry
                        const date = Format.at(e.newest_unix || e.modified_unix, row.explorer.language)
                        if (row.showRelative)
                            return e.relative_path
                        if (e.type === "link")
                            return row.explorer.tr("Link · not followed")
                        if (row.folder && !row.known)
                            return e.not_indexed === "other_volume" ? row.explorer.tr("Other volume · not included")
                                : e.not_indexed === "new_since_scan" ? row.explorer.tr("New since the analysis · analyze again")
                                : row.explorer.tr("Not analyzed")
                        if (row.folder)
                            return row.explorer.count(e.files, "file", "files") + " · "
                                + row.explorer.count(e.directories, "folder", "folders") + " · " + date
                                + (e.unreadable ? " · " + row.explorer.tr("no permission") : "")
                        return row.explorer.kindLabel(e.kind) + " · " + date
                    }
                }
            }

            ColumnLayout {
                spacing: 2
                Layout.alignment: Qt.AlignVCenter
                Caption {
                    Layout.alignment: Qt.AlignRight
                    theme: row.explorer.theme
                    font.bold: true
                    text: row.known ? row.explorer.size(row.entry.allocated_bytes) : "—"
                }
                Caption {
                    Layout.alignment: Qt.AlignRight
                    theme: row.explorer.theme
                    muted: true
                    font.pixelSize: 11
                    text: row.showRelative ? Format.at(row.entry.modified_unix, row.explorer.language)
                        : row.known ? row.explorer.percentText(row.explorer.bytesOf(row.entry), row.explorer.folderBytes) : ""
                }
            }

            // Actions appear on hover or selection.
            Row {
                visible: !row.explorer.panel
                spacing: 2
                opacity: rowArea.containsMouse || row.current || copyButton.hovered || locationButton.hovered ? 1 : 0
                CleanButton {
                    id: copyButton
                    theme: row.explorer.theme
                    text: ""
                    flat: true
                    implicitWidth: 30
                    leftPadding: 7
                    rightPadding: 7
                    iconPath: "M8 8h11v13H8zM5 16V3h11"
                    Accessible.name: row.explorer.tr("Copy path")
                    ToolTip.visible: hovered
                    ToolTip.text: row.explorer.tr("Copy path")
                    onClicked: row.explorer.copyPath(row.entry)
                }
                CleanButton {
                    id: locationButton
                    theme: row.explorer.theme
                    text: ""
                    implicitWidth: 30
                    leftPadding: 7
                    rightPadding: 7
                    iconPath: "M13 4h7v7m0-7L9 15m-4 4h14v-5M5 19V5h5"
                    Accessible.name: row.explorer.tr("Open location")
                    ToolTip.visible: hovered
                    ToolTip.text: row.explorer.tr("Open location")
                    onClicked: row.explorer.openLocation(row.entry)
                }
            }
            Caption {
                visible: !row.showRelative
                Layout.preferredWidth: 10
                theme: row.explorer.theme
                muted: true
                text: row.enterable ? "›" : ""
            }
        }
    }
}
