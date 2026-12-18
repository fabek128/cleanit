pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import QtQuick.Dialogs
import "format.js" as Format
import "translations.js" as Translations

Item {
    id: page
    required property Theme theme
    required property Engine engine
    required property string language
    signal busyState(bool active, string label)
    property string category: "personal"
    property string rootPath: ""
    property var personalFolders: []
    property bool loadingPersonalFolders: true
    property bool showGroupDetails: false
    readonly property bool compactGroupDetails: (category === "personal" || agentHistory || llmHistory) && width < 1000 && showGroupDetails
    property var locations: []
    property var groups: []
    property var groupSelections: ({})
    property var focusedGroup: null
    readonly property bool agentHistory: category === "agent-history"
    readonly property bool llmHistory: category === "llm-history"
    readonly property bool serverDetails: llmHistory && !!focusedGroup?.note
    readonly property bool canCleanGroups: !llmHistory || groups.some(group => (group.scan?.totals?.files || 0) > 0)
    readonly property bool supportsGroups: category === "cache" || category === "temporary" || category === "personal" || agentHistory || llmHistory
    property var logFiles: []
    property bool llmAnalyzed: false
    readonly property bool grouped: groups.length > 0
    readonly property int selectedGroupCount: Object.keys(groupSelections).filter(id => {
        const selection = groupSelections[id]
        return selection.all || selection.selected_ids.length > 0
    }).length
    readonly property var cleanupGroups: groups.filter(group => {
        const choice = selectionFor(group)
        return choice.all ? (group.scan?.totals?.files || 0) > choice.excluded_ids.length
            : choice.selected_ids.length > 0
    }).map(group => Object.assign({manifest_id: group.scan.manifest_id}, selectionFor(group)))
    property var trash: null
    property var scan: null
    property var selected: []
    property var preview: null
    property bool usePermanentDelete: false
    property var receipt: null
    property var error: null
    property var progress: ({})
    property var groupProgress: []
    property double started: 0
    readonly property int elapsedSeconds: started && busy ? Math.max(0, Math.floor(((progress.timestamp || Date.now()) - started) / 1000)) : 0
    property var focusedEntry: null
    property bool busy: false
    property bool cancelling: false
    property string stage: "review"
    readonly property var categories: [
        { id: "temporary", en: "Temporary files", detail: "Your files in recognized locations, subject to an age rule." },
        { id: "agent-history", en: "Agent history", detail: "Local chats and saved context." },
        { id: "llm-history", en: "LLM servers", detail: "Logs and chat history from local servers." },
        { id: "cache", en: "Regenerable caches", detail: "Application caches can be rebuilt. Profiles and sessions are excluded." },
        { id: "personal", en: "Personal files", detail: "Start with an empty selection. Review each file before moving it." },
        { id: "trash", en: "Trash", detail: "Emptying Trash is permanent and is confirmed separately." },
        { id: "development", en: "Development caches", detail: "Generated artifacts from projects you choose." }
    ]
    function tr(es, en) { return en === undefined ? Translations.screen(language, es)
            : language === "es" ? es : Translations.screen(language, en) }
    readonly property int step: preview || stage === "summary" ? 2 : scan || grouped ? 1 : 0
    function size(n) { return Format.bytes(n, language) }
    function resultPath(id) {
        const group = groups.find(group => group.scan?.manifest_id === id.split(":")[0])
        const entries = group ? group.scan.entries : scan?.entries
        const entry = entries?.find(item => item.id === id)
        return entry?.relative_path || group?.display_path || group?.path || id
    }
    function categoryName() {
        const c = categories.find(x => x.id === category)
        return c ? tr(c.en) : ""
    }
    function switchCategory(id) {
        if (busy || category === id) return
        category = id; focusedEntry = null; rootPath = ""; locations = []; scan = null; selected = []; preview = null; receipt = null; error = null; stage = "review"
        groups = []; groupSelections = ({}); focusedGroup = null; showGroupDetails = false; llmAnalyzed = false
        if (id === "cache" || id === "temporary" || id === "agent-history")
            engine.call("clean.locations", {category: id}, (data, failure) => {
                if (category !== id) return
                if (failure) error = failure; else locations = data.items || []
            })
        if (id === "trash") loadTrash()
    }
    function loadTrash() { engine.call("trash.list", {}, (data, failure) => { if (failure) error = failure; else { trash = data; selected = [] } }) }
    function emptyTrash() {
        busy = true; busyState(true, tr("Emptying Trash"))
        engine.call("trash.empty", {ids:selected, confirmed:true}, (data, failure) => { busy = false; busyState(false, ""); if (failure) error = failure; else { receipt = data; stage = "summary"; trash = null } })
    }
    function updateProgress(data) {
        progress = Object.assign({}, progress, data, {timestamp: Date.now()})
        if (data.group)
            groupProgress = groupProgress.concat(data.group)
    }

    function setPersonalFolders(folders) {
        personalFolders = folders
        groups = []; groupSelections = ({}); focusedGroup = null; showGroupDetails = false
        scan = null; selected = []; receipt = null; preview = null; error = null; stage = "review"
    }

    function addPersonalFolder(path) {
        if (!personalFolders.includes(path))
            setPersonalFolders(personalFolders.concat(path))
    }

    Component.onCompleted: {
        engine.call("folders", {}, (data, failure) => {
            loadingPersonalFolders = false
            if (failure)
                return
            const defaults = ["documents", "pictures", "videos", "downloads"]
                .map(id => data.items.find(folder => folder.id === id))
                .filter(folder => folder?.available && folder.type === "directory")
                .map(folder => folder.path)
            personalFolders = Array.from(new Set(defaults))
        })
    }

    function analyzeGroups() {
        if (busy || !supportsGroups || (category === "personal" && !personalFolders.length))
            return
        showGroupDetails = false
        busy = true; cancelling = false; progress = ({}); groups = []; focusedGroup = null
        groupProgress = []; started = Date.now()
        groupSelections = ({}); scan = null; error = null; preview = null; receipt = null; stage = "review"
        busyState(true, tr("Analyzing files"))
        const input = {category}
        if (category === "personal")
            input.roots = personalFolders
        else if (llmHistory)
            input.log_files = logFiles
        engine.call("clean.groups.scan", input, (data, failure) => {
            busy = false; cancelling = false; busyState(false, "")
            if (failure) {
                error = failure
                return
            }
            groups = data.groups || []
            llmAnalyzed = llmHistory
            const first = groups.find(group => !!group.scan?.manifest_id) || (llmHistory ? groups[0] : null)
            if (first)
                focusGroup(first)
        }, data => { updateProgress(data) })
    }

    function focusGroup(group) {
        focusedGroup = group
        scan = group.scan || null
        focusedEntry = scan?.entries?.[0] || null
    }

    TextEdit { id: clipboard; visible: false }

    function selectionFor(group) {
        return groupSelections[group?.scan?.manifest_id] || {all: false, selected_ids: [], excluded_ids: []}
    }

    function setGroup(group, selectedNow) {
        const manifest = group?.scan?.manifest_id
        if (!manifest || ((agentHistory || llmHistory) && selectedNow && !group.scan.totals.files))
            return
        const next = Object.assign({}, groupSelections)
        if (selectedNow)
            next[manifest] = {all: true, selected_ids: [], excluded_ids: []}
        else
            delete next[manifest]
        groupSelections = next
    }

    function groupSelected(group, id) {
        const selection = selectionFor(group)
        return selection.all ? !selection.excluded_ids.includes(id) : selection.selected_ids.includes(id)
    }

    function toggleGroupEntry(group, id) {
        const manifest = group?.scan?.manifest_id
        if (!manifest)
            return
        const selection = Object.assign({}, selectionFor(group))
        const key = selection.all ? "excluded_ids" : "selected_ids"
        const list = selection[key]
        selection[key] = list.includes(id) ? list.filter(candidate => candidate !== id) : list.concat(id)
        groupSelections = Object.assign({}, groupSelections, {[manifest]: selection})
    }

    function prepareGroups() {
        if (busy || cleanupGroups.length === 0)
            return
        busy = true; error = null; busyState(true, tr("Preparing confirmation"))
        engine.call("clean.groups.preview", {groups: cleanupGroups, destination: page.usePermanentDelete ? "permanent" : "trash"}, (data, failure) => {
            busy = false; busyState(false, "")
            if (failure)
                error = failure
            else {
                preview = Object.assign({}, data, data.totals || {})
                page.usePermanentDelete = false
                confirm.open()
            }
        })
    }

    function analyze() {
        if (busy || !rootPath || category === "trash") return
        busy = true; cancelling = false; progress = ({}); scan = null; selected = []; preview = null; receipt = null; error = null; stage = "review"
        groupProgress = []; started = Date.now()
        groups = []; groupSelections = ({}); focusedGroup = null
        busyState(true, tr("Analyzing files"))
        engine.call("clean.scan", { root: rootPath, category: category, page_size: 100 }, (data, failure) => {
            busy = false; cancelling = false; busyState(false, "")
            if (failure) error = failure
            else scan = data
        }, data => { updateProgress(data) })
    }
    function cancel() {
        if (!busy || cancelling) return
        cancelling = true
        engine.call("clean.cancel", {}, (data, failure) => { if (failure) { error = failure; cancelling = false } })
    }
    function more() {
        if (!scan || scan.next_cursor === null || scan.next_cursor === undefined || busy) return
        const previous = scan
        busy = true; busyState(true, tr("Loading results"))
        engine.call("clean.page", { manifest_id: previous.manifest_id, cursor: previous.next_cursor, page_size: 100 }, (data, failure) => {
            busy = false; busyState(false, "")
            if (failure) error = failure
            else if (scan === previous) {
                scan = Object.assign({}, previous, { entries: previous.entries.concat(data.entries || []), next_cursor: data.next_cursor })
                if (focusedGroup)
                    focusedGroup.scan = scan
            }
        })
    }
    function toggle(id) {
        selected = selected.includes(id) ? selected.filter(x => x !== id) : selected.concat([id])
        preview = null
    }
    function prepare() {
        if (!scan || !selected.length || busy) return
        busy = true; error = null; busyState(true, tr("Preparing confirmation"))
        engine.call("clean.preview", { manifest_id: scan.manifest_id, selected_ids: selected, destination: page.usePermanentDelete ? "permanent" : "trash" }, (data, failure) => {
            busy = false; busyState(false, "")
            if (failure) error = failure
            else { preview = data; page.usePermanentDelete = false; confirm.open() }
        })
    }
    function retryOmitted() {
        if (!receipt || busy)
            return
        const groupedRetry = Array.isArray(receipt.groups)
        busy = true
        const operation = groupedRetry ? "clean.groups.retry" : "clean.retry"
        const payload = groupedRetry ? {manifests: receipt.groups.map(group => group.manifest_id)}
            : {manifest_id: receipt.manifest_id}
        engine.call(operation, payload, (data, failure) => {
            busy = false
            if (failure) {
                error = failure
                return
            }
            if (groupedRetry) {
                const next = {}
                for (const group of data.groups || [])
                    next[group.manifest_id] = {all: false, selected_ids: group.selected_ids, excluded_ids: []}
                groupSelections = next
                if (selectedGroupCount)
                    prepareGroups()
            } else {
                selected = data.retry_ids || []
                if (selected.length)
                    prepare()
            }
        })
    }
    function apply() {
        if (!preview || busy) return
        const p = preview
        busy = true; progress = ({}); error = null
        busyState(true, tr(agentHistory ? "Clearing agent history" : "Moving to Trash"))
        const operation = p.previews ? "clean.groups.apply" : "clean.apply"
        const permanent = page.usePermanentDelete
        const payload = p.previews ? {
            previews: p.previews.map(item => {
                if (item.error) return item
                const next = Object.assign({}, item)
                if (permanent) next.destination = "permanent"
                return next
            }).filter(item => !item.error),
            confirmed: true
        } : {
            manifest_id: p.manifest_id, revision: p.revision, selected_ids: p.selected_ids,
            destination: permanent ? "permanent" : "trash",
            confirmation_token: p.confirmation_token, confirmed: true
        }
        engine.call(operation, payload, (data, failure) => {
            busy = false; busyState(false, "")
            if (failure) error = failure
            else {
                receipt = data.groups ? Object.assign({}, data, data.totals || {}, {
                    results: data.groups.reduce((rows, group) => rows.concat(group.receipt?.results || []), [])
                }) : data
                stage = "summary"
            }
        }, data => { updateProgress(data) })
    }
    Shortcut { sequence: "Escape"; enabled: page.visible && page.busy; onActivated: page.cancel() }
    FolderDialog {
        id: folderDialog
        title: page.tr("Choose a folder to analyze")
        onAccepted: {
            const path = decodeURIComponent(String(selectedFolder).replace(/^file:\/\//, ""))
            if (page.category === "personal")
                page.addPersonalFolder(path)
            else {
                page.rootPath = path; page.scan = null; page.selected = []; page.receipt = null; page.stage = "review"
            }
        }
    }
    FileDialog {
        id: logDialog
        title: page.tr("Choose server log files")
        fileMode: FileDialog.OpenFiles
        nameFilters: [page.tr("Log files") + " (*.log *.log.* *.jsonl *.out *.err *.txt *.json history)"]
        onAccepted: {
            const paths = Array.from(selectedFiles, url => decodeURIComponent(String(url).replace(/^file:\/\//, "")))
            page.logFiles = Array.from(new Set(page.logFiles.concat(paths)))
            page.analyzeGroups()
        }
    }
    Dialog {
        id: emptyConfirm; parent: Overlay.overlay; anchors.centerIn: parent; modal: true; width: Math.min(560, parent ? parent.width - 32 : 560)
        background: Rectangle { color: page.theme.surface; border.color: page.theme.danger }
        header: Caption { theme: page.theme; font.bold: true; padding: 18; text: page.tr("Delete from Trash") }
        contentItem: ColumnLayout {
            Caption { theme: page.theme; Layout.fillWidth: true; wrapMode: Text.Wrap; text: page.tr("This permanently deletes the selected items and cannot be undone.") }
            RowLayout { Layout.alignment: Qt.AlignRight; CleanButton { theme: page.theme; text: page.tr("Cancel"); onClicked: emptyConfirm.close() } CleanButton { theme: page.theme; primary: true; destructive: true; text: page.tr("Delete ") + page.selected.length; onClicked: { emptyConfirm.close(); page.emptyTrash() } } }
        }
    }
    Dialog {
        id: confirm
        onRejected: { page.preview = null; page.usePermanentDelete = false }
        parent: Overlay.overlay
        anchors.centerIn: parent
        modal: true
        width: Math.min(560, parent ? parent.width - 32 : 560)
        title: page.usePermanentDelete ? page.tr("Confirm permanent deletion")
            : page.agentHistory ? page.tr("Confirm agent history cleanup")
            : page.preview?.unavailable_count > 0 ? page.tr("Some items cannot be moved to Trash")
            : page.tr("Confirm move to Trash")
        background: Rectangle { color: page.theme.surface; border.color: page.theme.border }
        header: Caption { theme: page.theme; text: confirm.title; font.bold: true; font.pixelSize: 17; padding: 18 }
        contentItem: ColumnLayout {
            spacing: 14
            Caption { theme: page.theme; Layout.fillWidth: true; wrapMode: Text.Wrap; text: page.usePermanentDelete
                ? page.tr("This permanently deletes the selected items and cannot be undone.")
                : page.tr(page.llmHistory
                    ? "Close the servers or chat clients using the selected files before moving them to Trash."
                    : page.agentHistory
                    ? "Close the selected agents before clearing their history. Selected files go to Trash where available."
                    : "Review your selection before continuing. Files will be moved to Trash where available.") }
            RowLayout {
                visible: page.category !== "personal"
                spacing: 10
                CheckBox {
                    text: page.tr("Delete permanently (skip Trash)")
                    checked: page.usePermanentDelete
                    onToggled: page.usePermanentDelete = checked
                    Layout.fillWidth: true
                    wrapMode: Text.Wrap
                }
            }
            Caption { theme: page.theme; font.bold: true; text: (page.preview?.items || 0) + page.tr(page.agentHistory ? " items · " : " files · ") + page.size(page.preview?.estimate_bytes) }
            Caption {
                theme: page.theme; Layout.fillWidth: true; wrapMode: Text.Wrap
                visible: (page.preview?.permanent_count || 0) > 0
                color: page.theme.warning
                text: page.tr("History in the selected databases will be permanently deleted.")
            }
            Rectangle {
                visible: page.preview?.unavailable_count > 0
                color: page.theme.raised
                border.color: page.theme.warning
                Layout.fillWidth: true
                implicitHeight: unavailable.implicitHeight + 22
                Caption {
                    id: unavailable
                    theme: page.theme
                    anchors.fill: parent
                    anchors.margins: 10
                    wrapMode: Text.Wrap
                    color: page.theme.warning
                    text: (page.preview?.unavailable_count || 0) + page.tr(" items cannot be moved to Trash from their volume. These items will be skipped.")
                }
            }
            Caption { theme: page.theme; muted: true; Layout.fillWidth: true; wrapMode: Text.Wrap; text: page.tr("Space is not reclaimed until Trash is emptied. Changed files and files that cannot be moved will be skipped.") }
            Caption {
                visible: page.preview?.partial === true
                theme: page.theme
                Layout.fillWidth: true
                wrapMode: Text.Wrap
                color: page.theme.warning
                text: page.tr("Some groups could not be prepared and will be skipped.")
            }
            RowLayout {
                Layout.alignment: Qt.AlignRight
                CleanButton { theme: page.theme; text: page.tr("Cancel"); onClicked: { confirm.close(); page.preview = null } }
                CleanButton { theme: page.theme; primary: true; destructive: true
                    text: page.usePermanentDelete
                        ? page.tr("Delete permanently") + " · " + (page.preview?.available_count ?? page.preview?.items ?? 0)
                        : page.agentHistory ? page.tr("Clear selected history")
                            : (page.preview?.unavailable_count > 0 ? page.tr("Continue with ") : page.tr("Move to Trash") + " · ")
                                + (page.preview?.available_count ?? page.preview?.items ?? 0)
                    enabled: (page.preview?.available_count ?? page.preview?.items ?? 0) > 0
                    onClicked: { confirm.close(); page.apply() } }
            }
        }
    }
    Rectangle {
        id: steps
        anchors.top: parent.top
        anchors.left: parent.left; anchors.right: parent.right
        height: 48
        color: page.theme.background
        Rectangle { anchors.bottom: parent.bottom; width: parent.width; height: 1; color: page.theme.border }
        RowLayout {
            anchors.fill: parent
            anchors.leftMargin: 20; anchors.rightMargin: 20
            spacing: 12
            Repeater {
                model: [page.tr("Analyze"), page.tr("Review selection"), page.tr("Clean")]
                delegate: RowLayout {
                    id: stepRow
                    required property int index
                    required property string modelData
                    spacing: 10
                    Rectangle {
                        implicitWidth: 24; implicitHeight: 24
                        color: stepRow.index === page.step ? page.theme.accent : "transparent"
                        border.color: stepRow.index <= page.step ? page.theme.accent : page.theme.border
                        Caption {
                            anchors.centerIn: parent
                            theme: page.theme
                            font.pixelSize: 12
                            font.bold: true
                            color: stepRow.index === page.step ? page.theme.accentText : page.theme.muted
                            text: stepRow.index < page.step ? "✓" : String(stepRow.index + 1)
                        }
                    }
                    Caption {
                        theme: page.theme
                        text: stepRow.modelData
                        font.bold: stepRow.index === page.step
                        muted: stepRow.index !== page.step
                    }
                    Rectangle {
                        visible: stepRow.index < 2 && page.width >= 640
                        implicitWidth: 48; implicitHeight: 1
                        color: page.theme.border
                    }
                }
            }
            Item { Layout.fillWidth: true }
            Caption {
                visible: page.width >= 900
                theme: page.theme; muted: true; font.pixelSize: 12
                text: page.tr("Files are never removed without confirmation")
            }
        }
    }
    RowLayout {
        anchors.top: steps.bottom
        anchors.bottom: parent.bottom
        anchors.left: parent.left
        anchors.right: parent.right
        spacing: 0
        Rectangle {
            Layout.preferredWidth: page.width < 760 ? 190 : 290
            Layout.fillHeight: true
            color: page.theme.surface
            Rectangle { anchors.right: parent.right; height: parent.height; width: 1; color: page.theme.border }
            ColumnLayout {
                anchors.fill: parent; anchors.margins: 12; spacing: 4
                Caption { theme: page.theme; text: page.tr("Categories"); muted: true; font.pixelSize: 12; Layout.bottomMargin: 6; Layout.leftMargin: 8 }
                Repeater {
                    model: page.categories
                    delegate: AbstractButton {
                        id: cat
                        required property var modelData
                        Layout.fillWidth: true; implicitHeight: catLabels.implicitHeight + 20; enabled: !page.busy; hoverEnabled: true
                        leftPadding: 10; rightPadding: 10; topPadding: 10; bottomPadding: 10
                        Accessible.name: page.tr(modelData.en)
                        onClicked: page.switchCategory(modelData.id)
                        background: Rectangle {
                            color: page.category === cat.modelData.id ? page.theme.selected : cat.hovered ? page.theme.raised : "transparent"
                            border.color: cat.visualFocus || page.category === cat.modelData.id ? page.theme.accent : "transparent"
                        }
                        contentItem: ColumnLayout {
                            id: catLabels
                            spacing: 2
                            Caption { theme: page.theme; Layout.fillWidth: true; text: page.tr(cat.modelData.en); elide: Text.ElideRight; font.bold: true }
                            Caption { theme: page.theme; Layout.fillWidth: true; text: page.tr(cat.modelData.detail); muted: true; font.pixelSize: 11; wrapMode: Text.Wrap }
                        }
                    }
                }
                Item { Layout.fillHeight: true }

            }
        }
        ScrollView {
            id: content
            visible: !page.compactGroupDetails
            Layout.fillWidth: true; Layout.fillHeight: true; clip: true; contentWidth: availableWidth
            ColumnLayout {
                width: content.availableWidth; spacing: 14
                RowLayout {
                    Layout.fillWidth: true; Layout.margins: 20
                    ColumnLayout {
                        Layout.fillWidth: true
                        Caption { theme: page.theme; text: page.categoryName(); font.bold: true; font.pixelSize: 18 }
                    }
                }
                Rectangle { Layout.fillWidth: true; Layout.preferredHeight: 1; color: page.theme.border }
                ColumnLayout {
                    Layout.fillWidth: true; Layout.leftMargin: 20; Layout.rightMargin: 20; Layout.bottomMargin: 20; spacing: 12
                    Rectangle {
                        visible: page.error !== null; Layout.fillWidth: true; implicitHeight: errorText.implicitHeight + 20; color: page.theme.surface; border.color: page.theme.danger
                        Caption { id: errorText; theme: page.theme; anchors.fill: parent; anchors.margins: 10; wrapMode: Text.Wrap; text: page.tr("The operation could not be completed: ") + (page.error?.detail || page.error?.code || "") }
                    }
                    ColumnLayout {
                        visible: page.llmHistory && page.stage !== "summary"
                        Layout.fillWidth: true
                        spacing: 8
                        RowLayout {
                            Layout.fillWidth: true
                            CleanButton {
                                theme: page.theme; primary: !page.grouped; enabled: !page.busy; visible: !page.grouped
                                objectName: "find-local-servers"
                                text: page.tr("Find local servers")
                                onClicked: page.analyzeGroups()
                            }
                            CleanButton {
                                theme: page.theme; enabled: !page.busy
                                text: page.tr("Add log files…")
                                onClicked: logDialog.open()
                            }
                        }
                        Repeater {
                            model: page.llmHistory ? page.logFiles : []
                            delegate: RowLayout {
                                required property string modelData
                                Layout.fillWidth: true
                                Caption { theme: page.theme; Layout.fillWidth: true; elide: Text.ElideMiddle; text: parent.modelData }
                                CleanButton {
                                    theme: page.theme; enabled: !page.busy; text: page.tr("Remove")
                                    onClicked: {
                                        page.logFiles = page.logFiles.filter(path => path !== parent.modelData)
                                        page.analyzeGroups()
                                    }
                                }
                            }
                        }
                        Caption {
                            theme: page.theme; muted: true; Layout.fillWidth: true; wrapMode: Text.Wrap
                            visible: page.llmAnalyzed && !page.grouped && !page.busy
                            text: page.tr("No supported local servers or log files found.")
                        }
                    }
                    ColumnLayout {
                        visible: page.category === "personal" && page.stage !== "summary"
                        Layout.fillWidth: true
                        spacing: 8
                        RowLayout {
                            Layout.fillWidth: true
                            Caption { theme: page.theme; Layout.fillWidth: true; text: page.tr("Folders") }
                            CleanButton { theme: page.theme; enabled: !page.busy && !page.loadingPersonalFolders; text: page.tr("Add folder…"); onClicked: folderDialog.open() }
                        }
                        Repeater {
                            model: page.personalFolders
                            delegate: RowLayout {
                                required property string modelData
                                Layout.fillWidth: true
                                Caption { theme: page.theme; text: parent.modelData; elide: Text.ElideMiddle; Layout.fillWidth: true }
                                CleanButton {
                                    theme: page.theme; text: page.tr("Remove"); enabled: !page.busy
                                    onClicked: page.setPersonalFolders(page.personalFolders.filter(path => path !== parent.modelData))
                                }
                            }
                        }
                    }
                    ColumnLayout {
                        visible: page.category !== "trash" && page.stage !== "summary" && !page.grouped; Layout.fillWidth: true; spacing: 12
                        Caption { theme: page.theme; visible: !page.llmHistory; Layout.fillWidth: true; wrapMode: Text.Wrap; muted: true; text: page.category === "development" ? page.tr("Choose a target or node_modules artifact folder inside a project.") : page.category === "personal" ? page.tr("Add the folders to scan, then select the files you want to move to Trash.") : page.agentHistory ? page.tr("Find local chats and saved context from OpenCode, Codex, Claude Code, Pi, and Gemini CLI.") : page.tr("Choose a recognized location to analyze its files.") }
                        RowLayout {
                            Layout.fillWidth: true; visible: !page.llmHistory
                            Caption { theme: page.theme; visible: page.category !== "personal"; Layout.fillWidth: true; elide: Text.ElideMiddle; text: page.rootPath || page.tr("No folder selected"); muted: !page.rootPath }
                            CleanButton { theme: page.theme; visible: page.category === "development"; enabled: !page.busy; text: page.tr("Choose folder…"); onClicked: folderDialog.open() }
                            CleanButton { theme: page.theme; primary: true; enabled: !page.busy && (page.category === "personal" ? page.personalFolders.length > 0
                                : page.supportsGroups ? page.locations.length > 0 : !!page.rootPath); text: page.tr("Analyze"); onClicked: page.supportsGroups ? page.analyzeGroups() : page.analyze() }
                        }
                        Repeater {
                            model: page.agentHistory ? [] : page.locations
                            delegate: CleanButton { required property var modelData; theme: page.theme; Layout.fillWidth: true; enabled: !page.busy; text: modelData.name + "  ·  " + modelData.path; onClicked: { page.rootPath = modelData.path; page.scan = null; page.selected = [] } }
                        }
                        Repeater {
                            model: page.agentHistory ? page.locations : []
                            delegate: Caption { required property var modelData; theme: page.theme; Layout.fillWidth: true; elide: Text.ElideMiddle; text: modelData.name + "  ·  " + modelData.path }
                        }
                        Caption { theme: page.theme; visible: page.supportsGroups && !page.llmHistory && page.category !== "personal" && page.locations.length === 0; muted: true; Layout.fillWidth: true; wrapMode: Text.Wrap; text: page.tr("No recognized locations available.") }
                        ColumnLayout {
                            visible: page.busy
                            Layout.fillWidth: true
                            spacing: 12
                            RowLayout {
                                Layout.fillWidth: true
                                Caption {
                                    theme: page.theme; Layout.fillWidth: true; font.bold: true; font.pixelSize: 16
                                    text: page.tr("Analyzing files")
                                }
                                CleanButton { theme: page.theme; destructive: true; enabled: !page.cancelling; text: page.cancelling ? page.tr("Cancelling…") : page.tr("Cancel"); onClicked: page.cancel() }
                            }
                            ProgressBar {
                                id: scanProgress
                                Layout.fillWidth: true
                                indeterminate: true
                                implicitHeight: 6
                                background: Rectangle { color: page.theme.track }
                                contentItem: Item {
                                    clip: true
                                    Rectangle {
                                        id: pulse
                                        width: parent.width * 0.23
                                        height: parent.height
                                        color: page.theme.accent
                                        NumberAnimation on x {
                                            from: -pulse.width
                                            to: scanProgress.width
                                            duration: 1250
                                            loops: Animation.Infinite
                                            running: page.busy && page.visible
                                        }
                                    }
                                }
                            }
                            Caption {
                                theme: page.theme; muted: true; Layout.fillWidth: true; wrapMode: Text.WrapAnywhere
                                text: page.tr("The total is unknown while the scan is running.")
                            }
                            GridLayout {
                                Layout.fillWidth: true; columns: page.width >= 900 ? 4 : 2
                                uniformCellWidths: true
                                Repeater {
                                    model: [
                                        [page.tr("Files visited"), String(page.progress.files || page.progress.processed || 0)],
                                        [page.tr("Groups found"), String(page.groupProgress.length || 0)],
                                        [page.tr("Space detected"), page.size(page.progress.logical_bytes)],
                                        [page.tr("Time elapsed"), Math.floor(page.elapsedSeconds / 60) + ":" + String(page.elapsedSeconds % 60).padStart(2, "0")]
                                    ]
                                    delegate: Rectangle {
                                        required property var modelData
                                        Layout.fillWidth: true; implicitHeight: 58
                                        color: page.theme.surface; border.color: page.theme.border
                                        ColumnLayout {
                                            anchors.fill: parent; anchors.margins: 8; spacing: 1
                                            Caption { theme: page.theme; text: parent.parent.modelData[0]; muted: true; font.pixelSize: 11 }
                                            Caption { theme: page.theme; text: parent.parent.modelData[1]; font.pixelSize: 16; font.bold: true }
                                        }
                                    }
                                }
                            }
                            Caption { theme: page.theme; visible: !!page.rootPath; text: page.rootPath; muted: true; Layout.fillWidth: true; elide: Text.ElideMiddle }
                            Repeater {
                                model: page.groupProgress
                                delegate: Caption {
                                    required property var modelData
                                    theme: page.theme
                                    Layout.fillWidth: true
                                    text: modelData.name + " · " + page.size(modelData.estimate_bytes)
                                    color: page.theme.success
                                    elide: Text.ElideRight
                                }
                            }
                        }
                        RowLayout {
                            visible: page.scan !== null; Layout.fillWidth: true
                            Caption { theme: page.theme; Layout.fillWidth: true; font.bold: true; text: page.scan ? (page.scan.totals?.files || 0) + page.tr(" files found · ") + page.size(page.scan.totals?.logical_bytes) : "" }
                            CleanButton { theme: page.theme; enabled: !page.busy; text: page.tr("Select visible"); onClicked: { const ids = page.scan.entries.map(x => x.id); page.selected = Array.from(new Set(page.selected.concat(ids))) } }
                            CleanButton { theme: page.theme; enabled: !page.busy; text: page.tr("None"); onClicked: page.selected = [] }
                        }
                        Caption { theme: page.theme; visible: page.scan?.state === "partial" || page.scan?.state === "cancelled"; color: page.theme.warning; Layout.fillWidth: true; wrapMode: Text.Wrap; text: page.tr("Partial analysis: ") + (page.scan?.partial_reasons || []).map(reason => Translations.error(page.language, reason)).join(" ") }
                        Caption { theme: page.theme; visible: page.scan && !page.scan.entries.length && !page.busy; muted: true; text: page.tr("No files found.") }
                        RowLayout {
                            visible: page.scan !== null; Layout.fillWidth: true; spacing: 8
                            Caption { theme: page.theme; Layout.fillWidth: true; muted: true; font.pixelSize: 11; text: page.tr("FILE") }
                            Caption { theme: page.theme; muted: true; font.pixelSize: 11; text: page.tr("SIZE") }
                        }
                        Rectangle { visible: page.scan !== null; Layout.fillWidth: true; Layout.preferredHeight: 1; color: page.theme.border }
                        Repeater {
                            model: page.scan?.entries || []
                            delegate: CheckBox {
                                id: fileRow
                                required property var modelData
                                Layout.fillWidth: true; enabled: !page.busy
                                checked: page.selected.includes(modelData.id)
                                indicator: Rectangle {
                                    x: 0; y: (fileRow.height - height) / 2; width: 16; height: 16
                                    color: fileRow.checked ? page.theme.accent : page.theme.raised
                                    border.color: fileRow.visualFocus ? page.theme.accent : page.theme.border
                                    Text { anchors.centerIn: parent; text: fileRow.checked ? "✓" : ""; color: page.theme.accentText; font.pixelSize: 12 }
                                }
                                onToggled: { page.focusedEntry = modelData; page.toggle(modelData.id) }
                                contentItem: RowLayout {
                                    Item { Layout.preferredWidth: fileRow.indicator.width + fileRow.spacing }
                                    Caption { theme: page.theme; Layout.fillWidth: true; text: fileRow.modelData.relative_path || fileRow.modelData.path; elide: Text.ElideMiddle }
                                    Caption { theme: page.theme; muted: true; text: page.size(fileRow.modelData.logical_bytes) }
                                }
                            }
                        }
                        CleanButton { theme: page.theme; visible: page.scan && page.scan.next_cursor !== null && page.scan.next_cursor !== undefined; enabled: !page.busy; text: page.tr("Load more"); onClicked: page.more() }
                        Rectangle { visible: page.scan !== null; Layout.fillWidth: true; Layout.preferredHeight: 1; color: page.theme.border }
                        RowLayout {
                            visible: page.scan !== null; Layout.fillWidth: true
                            Caption { theme: page.theme; Layout.fillWidth: true; text: page.selected.length + page.tr(" selected") }
                            CleanButton { theme: page.theme; primary: true; enabled: page.selected.length > 0 && !page.busy; text: page.tr("Continue to clean"); onClicked: page.prepare() }
                        }
                    }
                    ColumnLayout {
                        visible: page.grouped && page.stage !== "summary"
                        Layout.fillWidth: true
                        spacing: 8
                        Caption {
                            theme: page.theme; Layout.fillWidth: true; wrapMode: Text.Wrap
                            muted: true
                            text: page.tr(page.canCleanGroups
                                ? "Select groups or review individual files in the detail panel."
                                : "Open a server to see where its logs are stored.")
                        }
                        RowLayout {
                            Layout.fillWidth: true
                            CleanButton {
                                theme: page.theme; text: page.tr("Select all")
                                visible: page.canCleanGroups
                                onClicked: { for (const group of page.groups) page.setGroup(group, true) }
                            }
                            CleanButton { theme: page.theme; visible: page.canCleanGroups; text: page.tr("None"); onClicked: page.groupSelections = ({}) }
                            Item { Layout.fillWidth: true }
                            Caption { theme: page.theme; muted: true; text: page.groups.length + page.tr(" groups") }
                        }
                        ColumnLayout {
                            Layout.fillWidth: true
                            spacing: 0
                            RowLayout {
                                Layout.fillWidth: true
                                Caption { theme: page.theme; muted: true; text: page.tr("Sel."); Layout.preferredWidth: 40 }
                                Caption { theme: page.theme; muted: true; text: page.category === "personal" ? page.tr("Folder") : page.tr("Application"); Layout.fillWidth: true }
                                Caption { theme: page.theme; muted: true; text: page.tr("Rule"); Layout.preferredWidth: 138; visible: page.width >= 1140 && page.category !== "personal" }
                                Caption { theme: page.theme; muted: true; text: page.tr("Items"); Layout.preferredWidth: 78 }
                                Caption { theme: page.theme; muted: true; text: page.tr("Estimate"); Layout.preferredWidth: 78 }
                            }
                            Repeater {
                                model: page.groups
                                delegate: Rectangle {
                                    id: groupRow
                                    required property var modelData
                                    readonly property string issue: modelData.error
                                        || ((page.agentHistory || page.llmHistory) ? modelData.scan?.partial_reasons?.[0] || "" : "")
                                    Layout.fillWidth: true
                                    implicitHeight: modelData.note || (page.llmHistory && issue) ? 62 : 48
                                    color: page.focusedGroup === modelData
                                        ? page.theme.selected : "transparent"
                                    border.color: color === page.theme.selected ? page.theme.accent : "transparent"
                                    Rectangle { anchors.bottom: parent.bottom; width: parent.width; height: 1; color: page.theme.border }
                                    RowLayout {
                                        anchors.fill: parent; anchors.leftMargin: 8; anchors.rightMargin: 8
                                        Item { visible: !!groupRow.modelData.note; Layout.preferredWidth: 31 }
                                        CleanCheck {
                                            theme: page.theme
                                            visible: !groupRow.modelData.note
                                            Layout.preferredWidth: 31
                                            checkState: {
                                                const choice = page.selectionFor(groupRow.modelData)
                                                if (choice.all)
                                                    return choice.excluded_ids.length ? Qt.PartiallyChecked : Qt.Checked
                                                return choice.selected_ids.length ? Qt.PartiallyChecked : Qt.Unchecked
                                            }
                                            enabled: !page.busy && !!groupRow.modelData.scan
                                                && (!(page.agentHistory || page.llmHistory) || groupRow.modelData.scan.totals.files > 0)
                                            nextCheckState: () => checkState === Qt.Checked ? Qt.Unchecked : Qt.Checked
                                            onClicked: {
                                                const choice = page.selectionFor(groupRow.modelData)
                                                page.setGroup(groupRow.modelData, !choice.all || choice.excluded_ids.length > 0)
                                            }
                                            objectName: "cleanup-group-" + groupRow.modelData.name
                                            Accessible.name: groupRow.modelData.name
                                        }
                                        AbstractButton {
                                            id: appGroup
                                            objectName: "open-cleanup-group-" + groupRow.modelData.name
                                            Layout.fillWidth: true; Layout.fillHeight: true
                                            hoverEnabled: true
                                            enabled: !!groupRow.modelData.scan || !!groupRow.modelData.note
                                            onClicked: {
                                                page.focusGroup(groupRow.modelData)
                                                if (page.category === "personal" || page.agentHistory || page.llmHistory)
                                                    page.showGroupDetails = true
                                            }
                                            Accessible.name: groupRow.modelData.name
                                            contentItem: ColumnLayout {
                                                spacing: 2
                                                Caption { theme: page.theme; text: groupRow.modelData.note || page.llmHistory ? page.tr(groupRow.modelData.name) : groupRow.modelData.name; Layout.fillWidth: true; elide: Text.ElideRight }
                                                Caption {
                                                    theme: page.theme
                                                    text: groupRow.issue && !page.llmHistory
                                                        ? Translations.error(page.language, groupRow.issue)
                                                        : groupRow.modelData.display_path || groupRow.modelData.path
                                                    Layout.fillWidth: true; elide: Text.ElideMiddle; muted: true; font.pixelSize: 11
                                                }
                                                Caption {
                                                    theme: page.theme; muted: true; font.pixelSize: 11
                                                    readonly property string reason: groupRow.modelData.note || (page.llmHistory ? groupRow.issue : "")
                                                    visible: !!reason
                                                    Layout.fillWidth: true; elide: Text.ElideRight
                                                    text: reason ? Translations.error(page.language, reason) : ""
                                                }
                                            }
                                        }
                                        Caption { theme: page.theme; text: page.tr(groupRow.modelData.rule?.label || (page.category === "cache" ? "Regenerable cache" : page.agentHistory || page.llmHistory ? "Local history" : "Age rule")); Layout.preferredWidth: 138; visible: page.width >= 1140 && page.category !== "personal" && !groupRow.modelData.note; elide: Text.ElideRight; muted: true; font.pixelSize: 11 }
                                        Caption {
                                            theme: page.theme
                                            readonly property var count: groupRow.modelData.scan?.totals?.files
                                            text: count === 0 ? page.tr("No files") : String(count ?? "—")
                                            muted: count === 0
                                            Layout.preferredWidth: 78
                                            wrapMode: Text.Wrap
                                        }
                                        Caption { theme: page.theme; text: page.size(groupRow.modelData.estimate_bytes); Layout.preferredWidth: 78 }
                                    }
                                }
                            }
                        }
                        RowLayout {
                            Layout.fillWidth: true
                            Caption { theme: page.theme; text: page.canCleanGroups ? page.selectedGroupCount + page.tr(" groups selected") : page.tr("No files available to clean."); Layout.fillWidth: true; muted: true; wrapMode: Text.Wrap }
                            CleanButton { theme: page.theme; text: page.tr("Analyze again"); enabled: !page.busy; onClicked: page.analyzeGroups() }
                            CleanButton { theme: page.theme; primary: true; visible: page.canCleanGroups; objectName: "continue-group-cleanup"; text: page.tr("Continue to clean"); enabled: page.cleanupGroups.length > 0 && !page.busy; onClicked: page.prepareGroups() }
                        }
                    }
                    ColumnLayout {
                        visible: page.category === "trash"; Layout.fillWidth: true; spacing: 12
                        Caption { theme: page.theme; Layout.fillWidth: true; wrapMode: Text.Wrap; muted: true; text: page.tr("Emptying Trash is permanent. Select the items you want to delete.") }
                        Caption { theme: page.theme; visible: page.stage !== "summary"; text: page.tr("Occupied: ") + page.size(page.trash?.total_bytes) }
                        Repeater { model: page.trash?.items || []; delegate: CheckBox { required property var modelData; Layout.fillWidth: true; enabled: !page.busy; checked: page.selected.includes(modelData.id); text: modelData.name + "  ·  " + page.size(modelData.bytes); onToggled: page.toggle(modelData.id) } }
                        Caption { theme: page.theme; visible: page.trash?.partial === true; color: page.theme.warning; Layout.fillWidth: true; wrapMode: Text.Wrap; text: page.tr("Trash inventory is incomplete.") }
                        Caption { theme: page.theme; visible: page.trash && !page.trash.items.length; muted: true; text: page.tr("Trash is empty.") }
                        RowLayout { visible: page.stage !== "summary"; CleanButton { theme: page.theme; text: page.tr("Select all"); enabled: !!page.trash?.items?.length && !page.busy; onClicked: page.selected = page.trash.items.map(x => x.id) } CleanButton { theme: page.theme; text: page.tr("None"); onClicked: page.selected = [] } CleanButton { theme: page.theme; destructive: true; enabled: page.selected.length > 0 && !page.busy; text: page.tr("Delete selected"); onClicked: emptyConfirm.open() } }
                        Caption { theme: page.theme; visible: page.stage === "summary"; text: (page.receipt?.removed || 0) + page.tr(" deleted · ") + (page.receipt?.omitted || 0) + page.tr(" skipped") }
                        CleanButton { theme: page.theme; visible: page.stage === "summary"; text: page.tr("Done"); onClicked: { page.stage = "review"; page.receipt = null; page.loadTrash() } }
                    }
                    ColumnLayout {
                        visible: page.stage === "summary" && page.category !== "trash"; Layout.fillWidth: true; spacing: 12
                        Caption { theme: page.theme; font.bold: true; font.pixelSize: 17; text: page.tr("Cleaning summary") }
                        Caption { theme: page.theme; text: (page.receipt?.trashed || 0) + page.tr(" moved to Trash") }
                        Caption { theme: page.theme; visible: (page.receipt?.deleted || 0) > 0; text: (page.receipt?.deleted || 0) + page.tr(" deleted permanently") }
                        Caption { theme: page.theme; visible: (page.receipt?.cleared || 0) > 0; text: (page.receipt?.cleared || 0) + page.tr(" databases cleared") }
                        Caption { theme: page.theme; text: (page.receipt?.omitted || 0) + page.tr(" skipped") }
                        Repeater {
                            model: (page.receipt?.groups || []).filter(group => !!group.error)
                            delegate: Caption {
                                required property var modelData
                                theme: page.theme
                                Layout.fillWidth: true; wrapMode: Text.Wrap
                                color: page.theme.warning
                                text: Translations.error(page.language, modelData.error)
                            }
                        }
                        Caption { theme: page.theme; visible: (page.receipt?.trashed || 0) > 0; muted: true; Layout.fillWidth: true; wrapMode: Text.Wrap; text: page.tr("Moved files remain in Trash; their space has not yet been reclaimed.") }
                        Repeater { model: (page.receipt?.results || []).filter(x => x.status === "omitted"); delegate: Caption { required property var modelData; theme: page.theme; Layout.fillWidth: true; wrapMode: Text.Wrap; text: page.resultPath(modelData.id)
                            + ": " + Translations.error(page.language, modelData.reason) } }
                        RowLayout {
                            CleanButton {
                                theme: page.theme
                                visible: (page.receipt?.omitted || 0) > 0 || ((page.agentHistory || page.llmHistory) && page.receipt?.partial === true)
                                text: page.tr(page.agentHistory ? "Analyze again" : "Retry skipped items")
                                onClicked: page.agentHistory ? page.analyzeGroups() : page.retryOmitted()
                            }
                            CleanButton {
                                theme: page.theme
                                text: page.tr("Open Trash")
                                onClicked: page.engine.call("trash.open", {}, (_, failure) => { if (failure) page.error = failure })
                            }
                            CleanButton { theme: page.theme; primary: true; text: page.tr("Done"); onClicked: { page.scan = null; page.selected = []; page.receipt = null; page.stage = "review"; page.groups = []; page.groupSelections = ({}); page.focusedGroup = null } }
                        }
                    }
                }
            }
        }
        Rectangle {
            visible: (page.width >= 1000 || page.compactGroupDetails) && (page.scan !== null || page.serverDetails) && page.category !== "trash" && page.stage !== "summary"
            Layout.preferredWidth: 330; Layout.fillWidth: page.compactGroupDetails; Layout.fillHeight: true; color: page.theme.surface
            Rectangle { anchors.left: parent.left; width: 1; height: parent.height; color: page.theme.border }
            ColumnLayout {
                anchors.fill: parent; anchors.margins: 18; spacing: 10
                CleanButton { theme: page.theme; visible: page.compactGroupDetails; text: page.tr(page.agentHistory || page.llmHistory ? "Back to groups" : "Back to folders"); onClicked: page.showGroupDetails = false }
                Caption { theme: page.theme; visible: !page.serverDetails; text: page.grouped ? page.tr("GROUP PREVIEW") : page.tr("FILE PREVIEW"); muted: true; font.bold: true; font.pixelSize: 11 }
                Caption { theme: page.theme; Layout.fillWidth: true; font.bold: true; font.pixelSize: 16; wrapMode: Text.Wrap; text: page.focusedGroup?.name || page.focusedEntry?.relative_path || page.tr("Review your selection") }
                Caption { theme: page.theme; visible: !page.serverDetails || !!page.focusedGroup?.path; Layout.fillWidth: true; wrapMode: Text.Wrap; muted: true; text: page.focusedGroup?.display_path || page.focusedGroup?.path || page.focusedEntry?.path || page.tr("Select a file to see its details.") }
                Rectangle { Layout.fillWidth: true; Layout.preferredHeight: 1; color: page.theme.border }
                ColumnLayout {
                    visible: page.serverDetails
                    Layout.fillWidth: true
                    spacing: 10
                    Caption {
                        theme: page.theme; Layout.fillWidth: true; wrapMode: Text.Wrap
                        objectName: "server-log-details"
                        text: page.focusedGroup?.note === "server_log_journal"
                            ? page.tr("Systemd stores logs from multiple services in the same journal. Journal cleanup removes whole files.")
                            : page.focusedGroup?.note ? Translations.error(page.language, page.focusedGroup.note) : ""
                    }
                    CleanButton {
                        theme: page.theme
                        visible: page.focusedGroup?.note === "server_log_journal" || page.focusedGroup?.note === "server_log_container"
                        text: page.tr("Copy log command")
                        onClicked: {
                            clipboard.text = page.focusedGroup.path
                            clipboard.selectAll()
                            clipboard.copy()
                        }
                    }
                    CleanButton {
                        theme: page.theme
                        visible: page.focusedGroup?.note === "server_log_journal" || page.focusedGroup?.note === "server_no_logs"
                        text: page.tr("Open agent history")
                        onClicked: page.switchCategory("agent-history")
                    }
                }
                Caption { theme: page.theme; visible: !!page.focusedEntry && !page.grouped; text: page.tr("Size  ") + page.size(page.focusedEntry?.logical_bytes) }
                Caption { theme: page.theme; visible: !!page.focusedEntry && !page.grouped; text: page.tr("Modified  ") + Format.at(page.focusedEntry?.modified_unix, page.language) }
                Caption { theme: page.theme; visible: !page.serverDetails; Layout.fillWidth: true; wrapMode: Text.Wrap; muted: true; text: page.tr(page.agentHistory
                    ? "Files go to Trash. Database history is deleted permanently."
                    : "Destination: Trash. Files are checked again before moving.") }
                Caption {
                    visible: page.grouped && page.scan?.totals?.files === 0
                    theme: page.theme
                    muted: true
                    Layout.fillWidth: true
                    wrapMode: Text.Wrap
                    text: page.tr("No files found.")
                }
                ListView {
                    visible: page.grouped && !page.serverDetails
                    Layout.fillWidth: true
                    Layout.fillHeight: true
                    clip: true
                    model: page.scan?.entries || []
                    delegate: CleanCheck {
                        id: entryBox
                        theme: page.theme
                        required property var modelData
                        width: ListView.view.width
                        checked: page.groupSelected(page.focusedGroup, modelData.id)
                        onToggled: page.toggleGroupEntry(page.focusedGroup, modelData.id)
                        text: modelData.relative_path + (modelData.kind === "agent-database" ? " · " + page.tr("Delete database history") : "")
                        font.family: page.theme.font
                        palette.windowText: page.theme.text
                        contentItem: Caption {
                            theme: page.theme
                            text: entryBox.text
                            elide: Text.ElideMiddle
                            verticalAlignment: Text.AlignVCenter
                            leftPadding: entryBox.indicator ? entryBox.indicator.width + entryBox.spacing : 0
                        }
                    }
                }
                CleanButton {
                    visible: page.grouped && page.scan?.next_cursor != null
                    theme: page.theme; text: page.tr("Show more"); enabled: !page.busy; onClicked: page.more()
                }
                Item { Layout.fillHeight: true; visible: !page.grouped || page.serverDetails }
                Caption { theme: page.theme; muted: true; visible: !page.grouped; text: page.selected.length + page.tr(" selected") }
            }
        }
    }
}
