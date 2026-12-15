#!/usr/bin/env python3
"""Exercise the production QML and Rust binary with disposable XDG data."""
import os
from pathlib import Path
import shutil
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[1]
FIXTURE = r"""

    Timer {
        interval: 100
        running: true
        repeat: true
        property int phase: 0
        property int step: 0
        property var explorer: null
        function findControl(item, name) {
            if (item.objectName === name)
                return item
            for (const child of item.children || []) {
                const control = findControl(child, name)
                if (control)
                    return control
            }
            return null
        }
        onTriggered: {
            const cleaning = root.cleaningScreen
            switch (phase) {
            case 0:
                if (!storagePage.devices.length)
                    return
                if (step === 1) {
                    // The folder summary appears in the sidebar, not in a new page.
                    const panel = findControl(storagePage, "folder-panel")
                    if (!panel?.listing || panel.scanning)
                        return
                    if (storagePage.exploring !== null)
                        throw new Error("exploring a folder should not leave the overview")
                    if (panel.listing.path !== Quickshell.env("HOME") || panel.listing.summary.files !== 3)
                        throw new Error("home summary failed " + JSON.stringify(panel.listing))
                    const videos = panel.entries.find(entry => entry.name === "Videos")
                    if (!videos || videos.type !== "folder" || videos.files !== 1)
                        throw new Error("panel folder sizes failed " + JSON.stringify(panel.entries))
                    findControl(panel, "explorer-detail").click()
                    if (storagePage.exploring?.path !== Quickshell.env("HOME"))
                        throw new Error("view detail did not open the explorer")
                    step = 2
                    return
                }
                if (step === 2) {
                    explorer = findControl(storagePage, "folder-explorer")
                    if (!explorer?.listing || explorer.scanning)
                        return
                    explorer.enter(explorer.entries.find(entry => entry.name === "Videos"))
                    step = 3
                    return
                }
                if (step === 3) {
                    if (explorer.listing.name !== "Videos")
                        return
                    if (explorer.entries[0]?.name !== "video.mp4" || explorer.listing.breadcrumbs.length !== 2)
                        throw new Error("explorer navigation failed " + JSON.stringify(explorer.listing))
                    findControl(explorer, "explorer-up").click()
                    step = 4
                    return
                }
                if (step === 4) {
                    if (explorer.listing.name === "Videos")
                        return
                    if (!explorer.atIndexRoot)
                        throw new Error("explorer up failed")
                    findControl(explorer, "explorer-back").click()
                    if (storagePage.exploring !== null || storagePage.preview === null)
                        throw new Error("explorer back should return to the folder summary")
                    console.log("SMOKE explorer")
                    root.section = 1
                    break
                }
                console.log("SMOKE inventory " + storagePage.devices.length)
                if (storagePage.overviewMode !== "chart")
                    throw new Error("storage should open in the chart view")
                for (const type of ["bars", "disks", "map", "pie"]) {
                    findControl(storagePage, "storage-chart-" + type).click()
                    if (storagePage.chartType !== type)
                        throw new Error("chart switch failed: " + type)
                }
                findControl(storagePage, "storage-view-detail").click()
                if (storagePage.overviewMode !== "detail")
                    throw new Error("detailed view switch failed")
                findControl(storagePage, "storage-view-chart").click()
                console.log("SMOKE storage charts")
                findControl(storagePage, "storage-explore-home").click()
                step = 1
                return
            case 1:
                if (!cleaning?.visible)
                    return
                if (cleaning.loadingPersonalFolders)
                    return
                const home = Quickshell.env("HOME")
                const expected = ["Documentos", "Imagenes", "Videos", "Descargas"].map(dir => home + "/" + dir)
                if (JSON.stringify(cleaning.personalFolders) !== JSON.stringify(expected))
                    throw new Error("unexpected default folders " + JSON.stringify(cleaning.personalFolders))
                break
            case 2:
                cleaning.analyzeGroups()
                break
            case 3:
                if (cleaning.busy)
                    return
                if (cleaning.groups.length !== 4 || cleaning.selectedGroupCount !== 0)
                    throw new Error("grouped scan fixture failed " + JSON.stringify(cleaning.error))
                const continueButton = findControl(cleaning, "continue-group-cleanup")
                findControl(cleaning, "cleanup-group-Documentos").click()
                if (cleaning.selectedGroupCount !== 1 || cleaning.cleanupGroups.length !== 0)
                    throw new Error("empty folder should be selectable without adding files")
                for (const name of ["Imagenes", "Videos", "Descargas"])
                    findControl(cleaning, "cleanup-group-" + name).click()
                if (cleaning.selectedGroupCount !== 4 || cleaning.cleanupGroups.length !== 3)
                    throw new Error("unexpected selection for grouped cleanup")
                if (!continueButton.enabled)
                    throw new Error("continue button stayed disabled")
                continueButton.click()
                break
            case 4:
                if (cleaning.busy)
                    return
                if (cleaning.preview?.items !== 3 || cleaning.preview?.previews?.length !== 3)
                    throw new Error("grouped preview fixture failed " + JSON.stringify(cleaning.error))
                cleaning.apply()
                break
            case 5:
                if (cleaning.busy)
                    return
                if (cleaning.receipt?.trashed !== 3)
                    throw new Error("grouped cleanup fixture failed " + JSON.stringify(cleaning.error))
                console.log("SMOKE cleaning")
                cleaning.switchCategory("agent-history")
                break
            case 6:
                if (!cleaning.locations.length)
                    return
                if (cleaning.categoryName() !== "Historial de agentes" || cleaning.locations[0]?.name !== "Pi")
                    throw new Error("agent history category failed")
                cleaning.analyzeGroups()
                break
            case 7:
                if (cleaning.busy)
                    return
                if (cleaning.groups[0]?.scan?.totals?.files !== 1 || cleaning.selectedGroupCount !== 0)
                    throw new Error("agent history scan failed " + JSON.stringify(cleaning.groups))
                findControl(cleaning, "cleanup-group-Pi").click()
                findControl(cleaning, "continue-group-cleanup").click()
                break
            case 8:
                if (cleaning.busy)
                    return
                if (cleaning.preview?.items !== 1 || cleaning.preview?.permanent_count !== 0)
                    throw new Error("agent history preview failed " + JSON.stringify(cleaning.error))
                cleaning.apply()
                break
            case 9:
                if (cleaning.busy)
                    return
                if (cleaning.receipt?.trashed !== 1)
                    throw new Error("agent history cleanup failed " + JSON.stringify(cleaning.error))
                console.log("SMOKE agent history")
                cleaning.switchCategory("llm-history")
                break
            case 10:
                if (cleaning.categoryName() !== "Servidores LLM")
                    throw new Error("local server category failed")
                findControl(cleaning, "find-local-servers").click()
                break
            case 11:
                if (cleaning.busy)
                    return
                const logs = Quickshell.env("XDG_STATE_HOME") + "/llama-server"
                const server = cleaning.groups.find(group => group.name === "llama-server" && group.path === logs)
                if (server?.scan?.entries?.[0]?.relative_path !== "server.log" || cleaning.selectedGroupCount !== 0)
                    throw new Error("local server discovery failed " + JSON.stringify(cleaning.error || cleaning.groups))
                const journal = findControl(cleaning, "open-cleanup-group-Ollama")
                if (!journal?.enabled || findControl(cleaning, "cleanup-group-Ollama").visible)
                    throw new Error("the shared journal must be inspectable without a cleanup checkbox")
                journal.click()
                const details = findControl(cleaning, "server-log-details")
                if (cleaning.focusedGroup?.note !== "server_log_journal" || !details?.visible || cleaning.cleanupGroups.length)
                    throw new Error("shared journal preview failed")
                cleaning.showGroupDetails = false
                cleaning.setGroup(server, true)
                findControl(cleaning, "continue-group-cleanup").click()
                break
            case 12:
                if (cleaning.busy)
                    return
                if (cleaning.preview?.items !== 1 || cleaning.preview?.permanent_count !== 0)
                    throw new Error("server log preview failed " + JSON.stringify(cleaning.error))
                cleaning.apply()
                break
            case 13:
                if (cleaning.busy)
                    return
                if (cleaning.receipt?.trashed !== 1)
                    throw new Error("server log cleanup failed " + JSON.stringify(cleaning.error || cleaning.receipt))
                console.log("SMOKE LLM servers")
                root.section = 2
                break
            case 14:
                if (!root.schedulingScreen?.visible)
                    return
                console.log("SMOKE scheduling")
                root.selectedLanguage = "en"
                break
            case 15:
                if (root.language !== "en" || root.sections[0] !== "Storage")
                    throw new Error("language switch failed")
                console.log("SMOKE English")
                languageMenu.open()
                let serviceMenu = null
                for (let index = 0; index < languageMenu.count; index++) {
                    const item = languageMenu.itemAt(index)
                    if (item?.objectName === "open-cleanit-service-settings")
                        serviceMenu = item
                }
                if (!serviceMenu)
                    throw new Error("service settings are missing from the menu")
                serviceMenu.click()
                break
            case 16:
                if (root.serviceBusy)
                    return
                const serviceCheckbox = findControl(serviceSettings.contentItem, "cleanit-service-enabled")
                if (!serviceSettings.visible || !serviceCheckbox?.enabled || serviceCheckbox.checked)
                    throw new Error("service checkbox failed")
                serviceCheckbox.click()
                break
            case 17:
                if (root.serviceBusy)
                    return
                const enabledCheckbox = findControl(serviceSettings.contentItem, "cleanit-service-enabled")
                const status = findControl(serviceSettings.contentItem, "cleanit-service-status")
                if (!enabledCheckbox.checked || !root.serviceActive || status.text !== "Service running")
                    throw new Error("service did not enable " + JSON.stringify(root.serviceState))
                enabledCheckbox.click()
                break
            case 18:
                if (root.serviceBusy)
                    return
                const disabledCheckbox = findControl(serviceSettings.contentItem, "cleanit-service-enabled")
                if (disabledCheckbox.checked || root.serviceActive || !root.serviceState.installed)
                    throw new Error("service did not stop " + JSON.stringify(root.serviceState))
                console.log("SMOKE service")
                Qt.quit()
                break
            }
            phase += 1
        }
    }
}
"""


def main():
    binary = ROOT / "target/release/cleanit"
    if not binary.is_file():
        raise SystemExit("Build Cleanit with cargo build --release first.")
    with tempfile.TemporaryDirectory(prefix="cleanit-ui-test-") as temporary:
        path = Path(temporary)
        for name in ("runtime", "config", "data", "cache", "state", "home"):
            (path / name).mkdir(mode=0o700)
        samples = []
        (path / "config/user-dirs.dirs").write_text(
            'XDG_DOCUMENTS_DIR="$HOME/Documentos"\n'
            'XDG_PICTURES_DIR="$HOME/Imagenes"\n'
            'XDG_VIDEOS_DIR="$HOME/Videos"\n'
            'XDG_DOWNLOAD_DIR="$HOME/Descargas"\n', encoding="utf-8"
        )
        (path / "home/Documentos").mkdir()
        for folder, filename in (("Imagenes", "picture.png"),
                                 ("Videos", "video.mp4"), ("Descargas", "download.txt")):
            directory = path / "home" / folder
            directory.mkdir()
            sample = directory / filename
            sample.write_text("Temporary generated fixture.", encoding="utf-8")
            samples.append(sample)
        ui = path / "ui"
        shutil.copytree(ROOT / "quickshell", ui)
        pi_home = path / "pi"
        pi_session = pi_home / "sessions/fixture/agent-session.jsonl"
        pi_session.parent.mkdir(parents=True)
        pi_session.write_text('{"type":"session"}\n', encoding="utf-8")
        server_log = path / "state/llama-server/server.log"
        server_log.parent.mkdir()
        server_log.write_text("Generated server log.\n", encoding="utf-8")
        fixture_bin = path / "bin"
        fixture_bin.mkdir()
        systemctl = fixture_bin / "systemctl"
        systemctl.write_text(
            '#!/bin/sh\n'
            'if [ "$1" = "--user" ] && [ "$2" = "show" ]; then\n'
            "  printf '%s\\n' Id=ollama.service LoadState=loaded StandardOutput=journal\n"
            'fi\n', encoding="utf-8",
        )
        systemctl.chmod(0o700)
        engine = fixture_bin / "cleanit"
        engine.write_text(
            '''#!/usr/bin/env python3
import json
import os
from pathlib import Path
import sys

operation = sys.argv[2]
if operation not in ("service.status", "service.set"):
    binary = os.environ["CLEANIT_TEST_ENGINE"]
    os.execv(binary, [binary, *sys.argv[1:]])

state_file = Path(os.environ["XDG_RUNTIME_DIR"]) / "fixture-service"
if operation == "service.set":
    payload = json.loads(sys.argv[3])
    assert Path(payload["shell"]).is_file(), payload
    state_file.write_text("running" if payload["enabled"] else "stopped")
installed = state_file.exists()
running = installed and state_file.read_text() == "running"
print(json.dumps({"version": 1, "ok": True, "operation": operation,
                  "data": {"available": True, "installed": installed, "managed": installed,
                           "enabled": running, "active": running}}))
''',
            encoding="utf-8",
        )
        engine.chmod(0o700)
        env = os.environ.copy()
        for name in ("WAYLAND_DISPLAY", "CODEX_HOME", "CODEX_SQLITE_HOME", "CLAUDE_CONFIG_DIR",
                     "OPENCODE_DB", "PI_CODING_AGENT_SESSION_DIR", "GEMINI_CLI_HOME", "LLAMA_ARG_LOG_FILE"):
            env.pop(name, None)
        env.update({
            "HOME": str(path / "home"),
            "PATH": str(fixture_bin) + os.pathsep + env["PATH"],
            "XDG_CONFIG_HOME": str(path / "config"),
            "XDG_DATA_HOME": str(path / "data"),
            "XDG_CACHE_HOME": str(path / "cache"),
            "XDG_STATE_HOME": str(path / "state"),
            "XDG_RUNTIME_DIR": str(path / "runtime"),
            "QT_QPA_PLATFORM": "offscreen",
            "QT_QUICK_BACKEND": "software",
            "CLEANIT_BIN": str(engine),
            "CLEANIT_TEST_ENGINE": str(binary),
            "CLEANIT_LANG": "es_AR.UTF-8",
            "PI_CODING_AGENT_DIR": str(pi_home),
        })
        shell = ui / "shell.qml"
        source = shell.read_text().replace("Storage {", "Storage {\n                        id: storagePage", 1)
        shell.write_text(source.rstrip()[:-1] + FIXTURE)
        try:
            result = subprocess.run(
                ["quickshell", "-p", str(shell)], env=env, capture_output=True,
                text=True, timeout=20, check=False,
            )
        except subprocess.TimeoutExpired as failure:
            raise AssertionError(failure.stdout or failure.stderr) from failure
        output = result.stdout + result.stderr
        assert result.returncode == 0, output
        for marker in ("inventory", "storage charts", "explorer", "cleaning", "agent history", "LLM servers", "scheduling", "English", "service"):
            assert f"SMOKE {marker}" in output, output
        for failure in ("TypeError", "Unable to assign", "ReferenceError"):
            assert failure not in output, output
        for sample in [*samples, pi_session, server_log]:
            assert not sample.exists(), output
            assert (path / "data/Trash/files" / sample.name).is_file(), output
        print("Quickshell verified inventory, folder exploration, grouped cleanup, agent history, LLM servers, scheduling, language and service settings.")


if __name__ == "__main__":
    main()
