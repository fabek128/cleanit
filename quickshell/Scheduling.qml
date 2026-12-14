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
    property var schedules: []
    property var history: []
    property var error: null
    property var simulation: null
    property var selected: null
    property var activeWork: null
    property var observedWork: null
    property var jobProgress: ({})
    onObservedWorkChanged: {
        activeWork = observedWork
        if (!observedWork && visible)
            refresh()
    }
    property bool busy: false
    property string rootPath: ""
    property string editingId: ""
    property string editingKind: "scan"
    property var notifications: ({enabled:false, include_names:false})
    property string pendingId: ""
    property string runningSchedule: ""
    property var temporaryLocations: ["/tmp", "/var/tmp"]
    function simulationValid(item) { return !!item.simulation && item.simulation.revision === item.revision && Number(item.simulation.created_at) + 86400 >= Date.now() / 1000 }
    function saveNotifications() {
        engine.call("notifications.set", {enabled: notices.checked, include_names: names.checked}, (data, failure) => { if (failure) { error = failure; refresh() } else notifications = data })
    }
    function tr(es, en) { return en === undefined ? Translations.screen(language, es)
            : language === "es" ? es : Translations.screen(language, en) }
    function refresh() {
        engine.call("schedule.list", {}, (data, failure) => { if (failure) error = failure; else { schedules = data.schedules || []; activeWork = data.active_work } })
        engine.call("history.list", {}, (data, failure) => { if (!failure) history = data.entries || [] })
        engine.call("notifications.get", {}, (data, failure) => { if (failure) error = failure; else notifications = data })
    }
    function stopWork() {
        const task = runningSchedule || (activeWork?.operation || "").split(":")[1]
        engine.call(task ? "schedule.cancel" : "work.cancel", task ? {id:task}
            : activeWork ? {id:activeWork.id} : {}, (_, failure) => {
            if (failure)
                error = failure
        })
    }
    function jobTitle(item) {
        return item?.name || (item?.kind === "rule" ? tr("Automatic rule") : tr("Scan"))
    }
    function historyStatus(status) {
        switch (status) {
        case "complete": return tr("Completed")
        case "partial": return tr("Partial result")
        case "cancelled": return tr("Cancelled")
        case "skipped": return tr("Skipped")
        default: return tr("Never run")
        }
    }
    function resultAmount(entry) {
        return Format.bytes(entry?.result?.trashed_bytes || entry?.result?.totals?.logical_bytes, language)
    }
    function nextLabel(item) {
        if (item?.run_state === "running")
            return tr("Running now")
        if (item?.run_state === "waiting")
            return tr("Waiting for another job")
        if (item?.paused)
            return tr("Paused")
        if (!item?.enabled)
            return tr("Inactive")
        return Format.at(item.timer?.next_run_unix_seconds, language)
    }
    function frequencyLabel(value) {
        return value === "daily" ? tr("Daily") : value === "monthly" ? tr("Monthly") : tr("Weekly")
    }
    function perform(op, id) {
        if (busy) return
        busy = true; error = null; busyState(true, tr("Processing schedule"))
        runningSchedule = op === "schedule.run" ? id : ""
        jobProgress = ({})
        engine.call(op, op === "schedule.activate" ? {id: id, revision: schedules.find(x => x.id === id)?.simulation?.revision} : {id: id}, (data, failure) => {
            busy = false; busyState(false, "")
            runningSchedule = ""
            if (failure) error = failure
            else if (op === "schedule.simulate") { selected = schedules.find(item => item.id === id); simulation = data; simulationDialog.open() }
            refresh()
        }, data => { jobProgress = data })
    }
    function edit(item, kind) {
        editingKind = item?.kind || kind || "scan"
        editingId = item?.id || ""
        rootPath = editingKind === "rule" ? (item?.locations?.[0] || temporaryLocations[0]) : (item?.scope || "")
        tempPicker.currentIndex = Math.max(0, temporaryLocations.indexOf(rootPath))
        age.value = Number(item?.minimum_age_days || 7)
        excluded.text = (item?.exclusions || []).join(", ")
        weekday.currentIndex = Math.max(0, ["Mon","Tue","Wed","Thu","Fri","Sat","Sun"].indexOf(item?.weekday || "Mon"))
        monthday.value = Number(item?.day_of_month || 1)
        nameInput.text = item?.name || ""; timeInput.text = item?.time || "09:00"
        frequency.currentIndex = Math.max(0, ["daily", "weekly", "monthly"].indexOf(item?.frequency || "weekly"))
        form.open()
    }
    function save() {
        if (!rootPath || busy) return
        const payload = {kind:editingKind, name:nameInput.text, frequency:["daily","weekly","monthly"][frequency.currentIndex], time:timeInput.text, timezone:"local", weekday:["Mon","Tue","Wed","Thu","Fri","Sat","Sun"][weekday.currentIndex], day_of_month:monthday.value}
        if (editingKind === "rule") { payload.category = "temporary"; payload.locations = [rootPath]; payload.minimum_age_days = age.value; payload.exclusions = excluded.text.split(",").map(path => path.trim()).filter(Boolean) }
        else payload.scope = rootPath
        if (editingId) payload.id = editingId
        busy = true; error = null; busyState(true, tr("Saving schedule"))
        engine.call(editingId ? "schedule.update" : "schedule.create", payload, (data, failure) => {
            busy = false; busyState(false, "")
            if (failure) error = failure
            else { form.close(); refresh() }
        })
    }
    onVisibleChanged: { if (visible) refresh() }
    Component.onCompleted: {
        refresh()
        engine.call("clean.locations", {category:"temporary"}, (data, failure) => {
            if (!failure && data.items?.length)
                temporaryLocations = data.items.map(item => item.path)
        })
    }
    FolderDialog { id: folderPicker; title: page.tr("Choose folder"); onAccepted: page.rootPath = decodeURIComponent(String(selectedFolder).replace(/^file:\/\//, "")) }
    Dialog {
        id: form; parent: Overlay.overlay; anchors.centerIn: parent; modal: true; width: Math.min(560, parent ? parent.width - 32 : 560)
        title: page.editingKind === "rule" ? page.tr("Temporary files rule") : page.editingId ? page.tr("Edit scan") : page.tr("New scheduled scan")
        background: Rectangle { color: page.theme.surface; border.color: page.theme.border }
        header: Caption { theme: page.theme; text: form.title; font.bold: true; font.pixelSize: 17; padding: 18 }
        contentItem: ColumnLayout {
            spacing: 10
            Caption { theme: page.theme; Layout.fillWidth: true; wrapMode: Text.Wrap; muted: true; text: page.editingKind === "rule" ? page.tr("Only your own temporary files in recognized locations. Eligible files are moved to Trash after you simulate and activate this rule.") : page.tr("The scan saves a summary and does not delete files. It is initially saved inactive.") }
            Caption { theme: page.theme; text: page.tr("Name") }
            TextField { id: nameInput; Layout.fillWidth: true; placeholderText: page.tr("Folder scan"); color: page.theme.text; background: Rectangle { color: page.theme.raised; border.color: page.theme.border } }
            Caption { theme: page.theme; text: page.tr("Folder") }
            RowLayout { visible: page.editingKind === "scan"; Layout.fillWidth: true; Caption { theme: page.theme; Layout.fillWidth: true; text: page.rootPath || page.tr("Not selected"); elide: Text.ElideMiddle } CleanButton { theme: page.theme; text: page.tr("Choose…"); onClicked: folderPicker.open() } }
            ComboBox {
                id: tempPicker
                visible: page.editingKind === "rule"
                Layout.fillWidth: true
                model: page.temporaryLocations
                onActivated: index => {
                    page.rootPath = page.temporaryLocations[index]
                    age.value = Math.max(age.value, page.rootPath === "/var/tmp" ? 30 : 7)
                }
            }
            Caption { theme: page.theme; visible: page.editingKind === "rule"; Layout.fillWidth: true; wrapMode: Text.Wrap; muted: true; text: page.tr("The folder must exist. Other locations and files newer than the minimum age are excluded.") }
            RowLayout { visible: page.editingKind === "rule"; Caption { theme: page.theme; text: page.tr("Minimum age (days)") } SpinBox { id: age; from: page.rootPath === "/var/tmp" ? 30 : 7; to: 3650; value: 7; editable: true } }
            TextField {
                id: excluded
                visible: page.editingKind === "rule"
                Layout.fillWidth: true
                placeholderText: page.tr("Relative exclusions, separated by commas")
                color: page.theme.text
                background: Rectangle { color: page.theme.raised; border.color: page.theme.border }
            }
            Caption { theme: page.theme; text: page.tr("Frequency and local time") }
            RowLayout {
                ComboBox { id: frequency; Layout.fillWidth: true; model: [page.tr("Daily"), page.tr("Weekly"), page.tr("Monthly")] }
                TextField { id: timeInput; Layout.preferredWidth: 100; placeholderText: "09:00"; color: page.theme.text; background: Rectangle { color: page.theme.raised; border.color: page.theme.border } }
            }
            ComboBox { id: weekday; visible: frequency.currentIndex === 1; Layout.fillWidth: true; model: [page.tr("Monday"), page.tr("Tuesday"), page.tr("Wednesday"), page.tr("Thursday"), page.tr("Friday"), page.tr("Saturday"), page.tr("Sunday")] }
            RowLayout { visible: frequency.currentIndex === 2; Caption { theme: page.theme; text: page.tr("Day of month") } SpinBox { id: monthday; from: 1; to: 28; value: 1; editable: true } }
            RowLayout { Layout.alignment: Qt.AlignRight; CleanButton { theme: page.theme; text: page.tr("Cancel"); onClicked: form.close() } CleanButton { theme: page.theme; primary: true; enabled: !!page.rootPath && !page.busy; text: page.tr("Save"); onClicked: page.save() } }
        }
    }
    Dialog {
        id: simulationDialog; parent: Overlay.overlay; anchors.centerIn: parent; modal: true; width: Math.min(640, parent ? parent.width - 32 : 640)
        background: Rectangle { color: page.theme.surface; border.color: page.theme.border }
        header: Caption { theme: page.theme; text: page.tr("Simulation result"); font.bold: true; font.pixelSize: 17; padding: 18 }
        contentItem: ColumnLayout {
            spacing: 12
            Caption { theme: page.theme; text: (page.simulation?.candidate_count || 0) + page.tr(" files · ") + Format.bytes(page.simulation?.estimated_bytes, page.language) }
            Caption { theme: page.theme; visible: !!page.simulation?.totals; muted: true; text: page.tr("Total scanned size: ") + Format.bytes(page.simulation?.totals?.logical_bytes, page.language) }
            Caption { theme: page.theme; Layout.fillWidth: true; wrapMode: Text.Wrap; muted: true; text: page.tr("Simulation does not modify files. Review the scope before activating the schedule.") }
            Caption { theme: page.theme; Layout.fillWidth: true; wrapMode: Text.Wrap; visible: !!page.simulation?.partial_reasons?.length; text: page.tr("Partial result: ") + (page.simulation?.partial_reasons || []).map(reason => Translations.error(page.language, reason)).join(" "); color: page.theme.warning }
            Caption {
                theme: page.theme
                Layout.fillWidth: true
                wrapMode: Text.WrapAnywhere
                visible: !!page.selected
                text: (page.selected?.scope || page.selected?.locations?.[0] || "")
                    + "  ·  " + page.frequencyLabel(page.selected?.frequency) + " " + (page.selected?.time || "")
            }
            Repeater {
                model: (page.simulation?.sample || []).slice(0, 5)
                delegate: Caption {
                    required property var modelData
                    theme: page.theme
                    Layout.fillWidth: true
                    text: (modelData.relative_path || modelData.name || "") + " · " + Format.bytes(modelData.logical_bytes, page.language)
                    elide: Text.ElideMiddle
                }
            }
            RowLayout {
                Layout.alignment: Qt.AlignRight
                CleanButton { theme: page.theme; text: page.tr("Cancel"); onClicked: simulationDialog.close() }
                CleanButton {
                    theme: page.theme
                    text: page.tr("Adjust rule")
                    enabled: !!page.selected && !page.selected.enabled
                    onClicked: { simulationDialog.close(); page.edit(page.selected) }
                }
                CleanButton {
                    theme: page.theme
                    primary: true
                    enabled: !!page.selected && !page.selected.enabled
                    text: page.tr("Activate")
                    onClicked: { simulationDialog.close(); page.pendingId = page.selected.id; activateDialog.open() }
                }
            }
        }
    }
    Dialog {
        id: activateDialog; parent: Overlay.overlay; anchors.centerIn: parent; modal: true; width: Math.min(560, parent ? parent.width - 32 : 560); title: page.tr("Activate schedule"); standardButtons: Dialog.Cancel
        background: Rectangle { color: page.theme.surface; border.color: page.theme.border }
        contentItem: ColumnLayout { Caption { theme: page.theme; Layout.fillWidth: true; wrapMode: Text.Wrap; text: page.tr("The schedule will run automatically at the specified frequency. Rules move eligible temporary files to Trash.") } CleanButton { theme: page.theme; primary: true; text: page.tr("Activate"); onClicked: { activateDialog.close(); page.perform("schedule.activate", page.pendingId) } } }
    }
    Dialog {
        id: deleteDialog; parent: Overlay.overlay; anchors.centerIn: parent; modal: true; width: Math.min(560, parent ? parent.width - 32 : 560); title: page.tr("Delete schedule"); standardButtons: Dialog.Cancel
        background: Rectangle { color: page.theme.surface; border.color: page.theme.border }
        contentItem: CleanButton { theme: page.theme; destructive: true; text: page.tr("Delete schedule"); onClicked: { deleteDialog.close(); page.perform("schedule.delete", page.pendingId) } }
    }
    Dialog {
        id: historyDialog; parent: Overlay.overlay; anchors.centerIn: parent; modal: true; width: Math.min(560, parent ? parent.width - 32 : 560); title: page.tr("Clear history?"); standardButtons: Dialog.Cancel
        background: Rectangle { color: page.theme.surface; border.color: page.theme.border }
        contentItem: ColumnLayout { Caption { theme: page.theme; text: page.tr("Run records will be removed.") } CleanButton { theme: page.theme; destructive: true; text: page.tr("Clear history"); onClicked: { historyDialog.close(); page.perform("history.clear", "") } } }
    }
    Component {
        id: scheduleRow
        Rectangle {
            id: row; required property var modelData
            Layout.fillWidth: true; implicitHeight: rowContents.implicitHeight + 12
            color: "transparent"
            Rectangle { anchors.bottom: parent.bottom; width: parent.width; height: 1; color: page.theme.border }
            RowLayout {
                id: rowContents; anchors.left: parent.left; anchors.right: parent.right; anchors.top: parent.top; anchors.margins: 6; spacing: 6
                ColumnLayout {
                    Layout.fillWidth: true; spacing: 2
                    Caption { theme: page.theme; Layout.fillWidth: true; font.bold: true; font.pixelSize: 12; elide: Text.ElideRight; text: row.modelData.name || (row.modelData.kind === "rule" ? page.tr("Automatic rule") : page.tr("Scan")) }
                    Caption { theme: page.theme; Layout.fillWidth: true; muted: true; font.pixelSize: 10; elide: Text.ElideMiddle; text: (row.modelData.scope || (row.modelData.locations || []).join(", ")) + (row.modelData.kind === "rule" ? " · " + row.modelData.minimum_age_days + page.tr(" days") : "") }
                }
                ColumnLayout {
                    Layout.preferredWidth: 128
                    spacing: 2
                    Caption { theme: page.theme; font.pixelSize: 11; text: page.nextLabel(row.modelData); Layout.fillWidth: true; elide: Text.ElideRight }
                    Caption { theme: page.theme; visible: row.modelData.enabled === true; muted: true; font.pixelSize: 10; text: page.frequencyLabel(row.modelData.frequency) + " " + row.modelData.time }
                }
                ColumnLayout {
                    visible: page.width >= 1120
                    Layout.preferredWidth: 115
                    spacing: 2
                    Caption { theme: page.theme; font.pixelSize: 11; text: page.historyStatus(row.modelData.last_result?.status); Layout.fillWidth: true; elide: Text.ElideRight }
                    Caption { theme: page.theme; visible: !!row.modelData.last_result?.started_at; muted: true; font.pixelSize: 10; text: Format.at(row.modelData.last_result?.started_at, page.language) }
                }
                Caption {
                    visible: page.width >= 1120
                    theme: page.theme; Layout.preferredWidth: 82; font.pixelSize: 11
                    text: page.resultAmount(row.modelData.last_result)
                }
                CleanButton { theme: page.theme; implicitWidth: 32; leftPadding: 3; rightPadding: 3; text: "↻"; enabled: !page.busy && (row.modelData.kind === "scan" || (row.modelData.enabled && !row.modelData.paused)); Accessible.name: page.tr("Run now"); ToolTip.visible: hovered; ToolTip.text: Accessible.name; onClicked: page.perform("schedule.run", row.modelData.id) }
                CleanButton { theme: page.theme; implicitWidth: 32; leftPadding: 3; rightPadding: 3; text: "▷"; enabled: !page.busy; Accessible.name: page.tr("Simulate"); ToolTip.visible: hovered; ToolTip.text: Accessible.name; onClicked: page.perform("schedule.simulate", row.modelData.id) }
                CleanButton { theme: page.theme; implicitWidth: 32; leftPadding: 3; rightPadding: 3; text: row.modelData.enabled ? (row.modelData.paused ? "▶" : "Ⅱ") : "✓"; enabled: !page.busy && (row.modelData.enabled || page.simulationValid(row.modelData)); Accessible.name: row.modelData.enabled ? (row.modelData.paused ? page.tr("Resume") : page.tr("Pause")) : page.tr("Activate"); ToolTip.visible: hovered; ToolTip.text: Accessible.name; onClicked: { if (row.modelData.enabled) page.perform(row.modelData.paused ? "schedule.resume" : "schedule.pause", row.modelData.id); else { page.pendingId = row.modelData.id; activateDialog.open() } } }
                CleanButton { theme: page.theme; implicitWidth: 32; leftPadding: 3; rightPadding: 3; text: row.modelData.enabled ? "■" : "✎"; enabled: !page.busy; Accessible.name: row.modelData.enabled ? page.tr("Deactivate") : page.tr("Edit"); ToolTip.visible: hovered; ToolTip.text: Accessible.name; onClicked: { if (row.modelData.enabled) page.perform("schedule.deactivate", row.modelData.id); else page.edit(row.modelData) } }
                CleanButton { theme: page.theme; implicitWidth: 32; leftPadding: 3; rightPadding: 3; text: "×"; enabled: !page.busy && !row.modelData.enabled; destructive: true; Accessible.name: page.tr("Delete"); ToolTip.visible: hovered; ToolTip.text: Accessible.name; onClicked: { page.pendingId = row.modelData.id; deleteDialog.open() } }
            }
        }
    }
    RowLayout {
        anchors.fill: parent; spacing: 0
    ScrollView {
        id: view; Layout.fillWidth: true; Layout.fillHeight: true; clip: true; contentWidth: availableWidth
        ColumnLayout {
            width: view.availableWidth; spacing: 14
            ColumnLayout {
                Layout.fillWidth: true; Layout.margins: 20; spacing: 12
                Rectangle {
                    visible: (page.activeWork?.operation || "").startsWith("schedule.run") || page.busy
                    color: page.theme.surface
                    border.color: page.theme.accent
                    Layout.fillWidth: true
                    implicitHeight: jobBar.implicitHeight + 16
                    RowLayout {
                        id: jobBar
                        anchors.left: parent.left; anchors.right: parent.right; anchors.top: parent.top
                        anchors.margins: 8
                        Caption {
                            theme: page.theme
                            Layout.fillWidth: true
                            text: page.tr("Disk job running")
                                + (page.jobProgress.files || page.jobProgress.processed
                                    ? " · " + (page.jobProgress.files || page.jobProgress.processed) + page.tr(" files processed") : "")
                        }
                        CleanButton { theme: page.theme; destructive: true; text: page.tr("Cancel"); onClicked: page.stopWork() }
                    }
                }
                Rectangle { visible: page.error !== null; Layout.fillWidth: true; implicitHeight: err.implicitHeight + 20; color: page.theme.surface; border.color: page.theme.danger; Caption { id: err; theme: page.theme; anchors.fill: parent; anchors.margins: 10; wrapMode: Text.Wrap; text: page.tr("The operation could not be completed: ") + (page.error?.detail || page.error?.code || "") } }
                Caption {
                    theme: page.theme
                    Layout.fillWidth: true; wrapMode: Text.Wrap
                    muted: true
                    text: page.tr("Only one disk job runs at a time. Other scheduled jobs wait.")
                }
                RowLayout {
                    Layout.fillWidth: true
                    Caption { theme: page.theme; font.bold: true; font.pixelSize: 15; text: page.tr("Scheduled scans") }
                    Caption { theme: page.theme; muted: true; text: page.tr("Saves a summary only"); font.pixelSize: 11; Layout.fillWidth: true }
                    CleanButton { theme: page.theme; text: page.tr("+ New scan"); enabled: !page.busy; onClicked: page.edit(null, "scan") }
                }
                Caption { theme: page.theme; visible: !page.schedules.some(x => x.kind === "scan"); muted: true; text: page.tr("No scheduled scans.") }
                RowLayout {
                    Layout.fillWidth: true; visible: page.schedules.some(item => item.kind === "scan")
                    Caption { theme: page.theme; Layout.fillWidth: true; text: page.tr("TASK"); muted: true; font.pixelSize: 10 }
                    Caption { theme: page.theme; Layout.preferredWidth: 128; text: page.tr("Next run"); muted: true; font.pixelSize: 10 }
                    Caption { theme: page.theme; visible: page.width >= 1120; Layout.preferredWidth: 115; text: page.tr("Last result"); muted: true; font.pixelSize: 10 }
                    Caption { theme: page.theme; visible: page.width >= 1120; Layout.preferredWidth: 82; text: page.tr("Detected"); muted: true; font.pixelSize: 10 }
                    Caption { theme: page.theme; Layout.preferredWidth: 186; text: page.tr("Actions"); muted: true; font.pixelSize: 10 }
                }
                Repeater { model: page.schedules.filter(x => x.kind === "scan"); delegate: scheduleRow }
                Rectangle { Layout.fillWidth: true; Layout.preferredHeight: 1; color: page.theme.border; Layout.topMargin: 8 }
                RowLayout { Layout.fillWidth: true; Caption { theme: page.theme; Layout.fillWidth: true; font.bold: true; font.pixelSize: 15; text: page.tr("Automatic cleaning") } Caption { theme: page.theme; muted: true; font.pixelSize: 11; Layout.fillWidth: true; text: page.tr("Own temporary files only") } CleanButton { theme: page.theme; text: page.tr("+ New rule"); enabled: !page.busy; onClicked: page.edit(null, "rule") } }
                Caption { theme: page.theme; Layout.fillWidth: true; wrapMode: Text.Wrap; muted: true; text: page.tr("Each rule requires simulation and starts inactive.") }
                Caption { theme: page.theme; visible: !page.schedules.some(x => x.kind === "rule"); muted: true; text: page.tr("No automatic rules.") }
                RowLayout {
                    Layout.fillWidth: true; visible: page.schedules.some(item => item.kind === "rule")
                    Caption { theme: page.theme; Layout.fillWidth: true; text: page.tr("RULE"); muted: true; font.pixelSize: 10 }
                    Caption { theme: page.theme; Layout.preferredWidth: 128; text: page.tr("Next run"); muted: true; font.pixelSize: 10 }
                    Caption { theme: page.theme; visible: page.width >= 1120; Layout.preferredWidth: 115; text: page.tr("Last result"); muted: true; font.pixelSize: 10 }
                    Caption { theme: page.theme; visible: page.width >= 1120; Layout.preferredWidth: 82; text: page.tr("Moved"); muted: true; font.pixelSize: 10 }
                    Caption { theme: page.theme; Layout.preferredWidth: 186; text: page.tr("Actions"); muted: true; font.pixelSize: 10 }
                }
                Repeater { model: page.schedules.filter(x => x.kind === "rule"); delegate: scheduleRow }

            }
        }
    }
        Rectangle {
            Layout.fillHeight: true; Layout.maximumWidth: page.width < 900 ? 250 : 380; Layout.preferredWidth: page.width < 900 ? 250 : 380
            color: page.theme.surface
            Rectangle { anchors.left: parent.left; width: 1; height: parent.height; color: page.theme.border }
            ScrollView {
                id: sidebarView; anchors.fill: parent; anchors.margins: 18; clip: true; contentWidth: availableWidth
                ColumnLayout { width: sidebarView.availableWidth; spacing: 12
                Rectangle { Layout.fillWidth: true; Layout.preferredHeight: 1; color: page.theme.border }
                RowLayout { Layout.fillWidth: true; Caption { theme: page.theme; Layout.fillWidth: true; font.bold: true; font.pixelSize: 15; text: page.tr("Recent history") } CleanButton { theme: page.theme; destructive: true; enabled: page.history.length > 0 && !page.busy; text: page.tr("Clear history"); onClicked: historyDialog.open() } }
                Caption { theme: page.theme; visible: page.history.length === 0; muted: true; text: page.tr("No runs yet.") }
                Repeater {
                    model: page.history
                    delegate: RowLayout {
                        id: historyRow
                        required property var modelData
                        Layout.fillWidth: true
                        Layout.preferredHeight: 48
                        spacing: 12
                        Caption {
                            theme: page.theme
                            muted: true; font.pixelSize: 11
                            Layout.preferredWidth: 96
                            text: Format.at(historyRow.modelData.started_at, page.language)
                            wrapMode: Text.Wrap
                        }
                        ColumnLayout {
                            Layout.fillWidth: true
                            spacing: 2
                            Caption {
                                theme: page.theme; Layout.fillWidth: true
                                font.bold: true; font.pixelSize: 11; elide: Text.ElideRight
                                text: page.jobTitle(page.schedules.find(item => item.id === historyRow.modelData.id)
                                    || historyRow.modelData)
                            }
                            Caption {
                                theme: page.theme; Layout.fillWidth: true; font.pixelSize: 11
                                color: historyRow.modelData.status === "complete" ? page.theme.success : page.theme.warning
                                wrapMode: Text.Wrap
                                text: page.historyStatus(historyRow.modelData.status)
                                    + (page.resultAmount(historyRow.modelData) !== "—" ? " · " + page.resultAmount(historyRow.modelData) : "")
                            }
                        }
                    }
                }
                Rectangle { Layout.fillWidth: true; Layout.preferredHeight: 1; color: page.theme.border }
                Caption { theme: page.theme; font.bold: true; font.pixelSize: 15; text: page.tr("Notifications") }
                Caption { theme: page.theme; Layout.fillWidth: true; wrapMode: Text.Wrap; muted: true; text: page.tr("Preferences are saved; notification delivery is not implemented yet.") }
                CheckBox { id: notices; contentItem: Text { leftPadding: notices.indicator.width + notices.spacing; text: notices.text; color: page.theme.text; font.family: page.theme.font; font.pixelSize: 12; verticalAlignment: Text.AlignVCenter } text: page.tr("Enable notifications"); checked: page.notifications.enabled === true; onClicked: page.saveNotifications() }
                CheckBox { id: names; contentItem: Text { leftPadding: names.indicator.width + names.spacing; text: names.text; color: names.enabled ? page.theme.text : page.theme.muted; font.family: page.theme.font; font.pixelSize: 12; verticalAlignment: Text.AlignVCenter } text: page.tr("Include names in notifications"); enabled: notices.checked; checked: page.notifications.include_names === true; onClicked: page.saveNotifications() }
                }
            }
        }
    }
}
