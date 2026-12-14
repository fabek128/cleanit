#!/usr/bin/env python3
"""Capture deterministic Quickshell fixtures and compare them with the UI PDF.

Usage: python3 tests/visual_check.py [OUTPUT_DIR] [--binary PATH]
Requires quickshell, pdftoppm, ImageMagick, and a built cleanit binary. Images
are written only to OUTPUT_DIR (default: /tmp/cleanit-visual-check).
Pages 14 and 15 use representative catalogs of real QML components because
their examples are spread across application views. The script records comparisons
and does not certify visual equivalence. Modal captures composite the real popup
over a reconstructed centered, 50% black backdrop; backdrop opacity is approximate.
"""
import argparse
import os
from pathlib import Path
import shutil
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[1]
PDF = ROOT / "docs/Cleanit — UI para Omarchy.pdf"

FIXTURE = r'''
    // Fills the folder explorer with a fixed listing of ~/Downloads.
    function fixtureExplorer() {
        function find(item, name) {
            if (item.objectName === name) return item
            for (const child of item.children || []) { const found = find(child, name); if (found) return found }
            return null
        }
        const explorer = find(windowFrame, "folder-explorer")
        const base = "/home/user/Downloads"
        const hex = text => Array.from(text).map(c => c.charCodeAt(0).toString(16).padStart(2, "0")).join("")
        const folder = (name, bytes, files, dirs, kind, children) => ({ type: "folder", name, path: base + "/" + name,
            path_bytes_hex: hex(base + "/" + name), allocated_bytes: String(bytes), logical_bytes: String(bytes), files,
            directories: dirs, kind, newest_unix: 1797149120, modified_unix: 1797149120,
            children: (children || []).map(([child, size, childKind]) => ({ name: child, allocated_bytes: String(size), kind: childKind,
                path_bytes_hex: hex(base + "/" + name + "/" + child) })) })
        const file = (name, bytes, kind, age) => ({ type: "file", name, path: base + "/" + name, path_bytes_hex: hex(base + "/" + name),
            allocated_bytes: String(bytes), logical_bytes: String(bytes), kind, modified_unix: 1797149120 - 1440200 * age })
        const entries = [
            folder("Fotos viaje", 6200000000, 2140, 12, "images", [["2025", 3900000000, "images"], ["2024", 1700000000, "images"], ["Videos", 520000000, "video"]]),
            folder("Proyectos", 4100000000, 18340, 1520, "code", [["app-movil", 2300000000, "code"], ["sitio-web", 900000000, "code"], ["datos", 620000000, "documents"]]),
            file("archlinux-2026.11.01-x86_64.iso", 1400000000, "archives", 1),
            file("grabacion-pantalla-marzo.mp4", 1100000000, "video", 2),
            file("respaldo-fotos-2024.tar.zst", 980000000, "archives", 3),
            folder("Música", 860000000, 412, 31, "audio", [["Discos", 610000000, "audio"]]),
            file("Proyecto final (render).mkv", 742000000, "video", 4),
            folder("Facturas", 415000000, 380, 24, "documents", []),
            file("steam-installer.tar.gz", 128000000, "archives", 5),
            file("manual-impresora.pdf", 112000000, "documents", 6)]
        const total = 17900000000
        explorer.scanning = false
        explorer.error = null
        explorer.indexId = "fixture"
        explorer.listing = { index_id: "fixture", root: base, path: base, name: "Downloads", path_bytes_hex: hex(base),
            root_bytes_hex: hex(base), parent_bytes_hex: null, scanned_at: 1797149120, state: "complete", partial_reasons: [],
            breadcrumbs: [{ name: "Downloads", path_bytes_hex: hex(base) }], unreadable: false, total_entries: entries.length,
            next_cursor: null, entries,
            summary: { allocated_bytes: String(total), logical_bytes: "18400000000", files: 21284, directories: 1637,
                newest_unix: 1797149120, unreadable: false, share_of_root: 1,
                kinds: { images: "5900000000", video: "2800000000", audio: "860000000", documents: "720000000",
                         archives: "2600000000", code: "4100000000", other: "920000000" } },
            largest: entries.filter(entry => entry.type === "file").map(entry => Object.assign({ relative_path: entry.name }, entry)) }
    }

    function grabDialog(name) {
        const target = Quickshell.env("CLEANIT_VISUAL_OUTPUT") + "/" + name
        windowFrame.grabToImage(result => result.saveToFile(target + ".png"))
        const page = name === "schedule-simulation" ? root.schedulingScreen : root.cleaningScreen
        page.fixtureGrabOverlay(target + "-overlay.png")
    }
    Timer {
        interval: 800; running: true; repeat: true
        property int phase: 0
        property var exampleGroups: []
        onTriggered: {
            if (phase === 0) {
                root.ensureSection(1)
                root.ensureSection(2)
                const devices = [
                    {id:"efi", source:"/dev/nvme0n1", device:"/dev/nvme0n1p1", mountpoint:"/boot", filesystem:"vfat", model:"Samsung 980 PRO", capacity_bytes:1000000000, used_bytes:310000000, available_bytes:690000000},
                    {id:"root", source:"/dev/nvme0n1", device:"/dev/nvme0n1p2", mountpoint:"/", filesystem:"btrfs", model:"Samsung 980 PRO", capacity_bytes:931000000000, used_bytes:612000000000, available_bytes:319000000000, sharedMembers:[{root:"@",path:"/"},{root:"@home",path:"/home"},{root:"@log",path:"/var/log"},{root:"@pkg",path:"/var/cache/pacman/pkg"}]},
                    {id:"wd", source:"/dev/sdb", device:"/dev/sdb1", mountpoint:"", filesystem:"ext4", model:"WD Blue", mounted:false, capacity_bytes:2000000000000},
                    {id:"usb", source:"/dev/sda", device:"/dev/sda1", mountpoint:"/run/media/user/USB", filesystem:"vfat", model:"SanDisk Ultra", removable:true, readonly:true, capacity_bytes:59600000000, used_bytes:54800000000, available_bytes:4800000000},
                    {id:"lvm", source:"/dev/mapper/vg0", device:"/dev/mapper/vg0-data", mountpoint:"/mnt/data", filesystem:"ext4", model:"vg0", capacity_bytes:500000000000, used_bytes:190000000000, available_bytes:310000000000},
                    {id:"nas", source:"nas.local", device:"nas.local:/share", mountpoint:"/mnt/nas", filesystem:"nfs", model:"nas.local", connection:"network", capacity_bytes:4000000000000, used_bytes:2800000000000, available_bytes:1200000000000}]
                storagePage.devices = devices; storagePage.selected = devices[1]; storagePage.error = null
                storagePage.overviewMode = "detail"
                storagePage.folders = [{id:"desktop",path:"/home/user/Desktop",available:true},{id:"documents",path:"/home/user/Documents",available:true},{id:"downloads",path:"/home/user/Downloads",available:true},{id:"pictures",path:"/home/user/Pictures",available:true},{id:"music",path:"/home/user/Music",available:true},{id:"videos",path:"/home/user/Videos",available:true}]
                root.section = 0
            } else if (phase === 1) {
                windowFrame.grabToImage(result => result.saveToFile(Quickshell.env("CLEANIT_VISUAL_OUTPUT") + "/storage-" + Quickshell.env("CLEANIT_APPEARANCE") + ".png"))
            } else if (phase === 2) {
                cleanPage.category = "cache"; cleanPage.rootPath = "/home/user/.cache/firefox"
                cleanPage.locations = [{name:"Firefox",path:"/home/user/.cache/firefox"}]
                const entries = []
                for (let i = 1; i <= 8; ++i) entries.push({id:"item"+i, path:"/home/user/.cache/firefox/cache-"+i, relative_path:"cache-"+i, logical_bytes:String(i*12000000), modified_unix:1760000000})
                const referenceGroups = [
                    ["Mozilla Firefox", "mozilla", 1842, 1600000000, "Caché HTTP (cache2)"],
                    ["Chromium", "chromium", 2310, 1100000000, "Caché de disco y GPU"],
                    ["Miniaturas", "thumbnails", 9410, 640000000, "Miniaturas de más de 30 días"],
                    ["Spotify", "spotify", 88, 620000000, "Audio en caché"],
                    ["pip", "pip", 312, 410000000, "Caché de paquetes"],
                    ["Mesa (shaders)", "mesa_shader_cache", 640, 180000000, "Shaders compilados"],
                    ["fontconfig", "fontconfig", 24, 12000000, "Caché de fuentes"]
                ]
                exampleGroups = referenceGroups.map((group, index) => ({
                    name:group[0], path:"/home/user/.cache/" + group[1],
                    estimate_bytes:String(group[3]), rule:{label:group[4]},
                    scan:{manifest_id:"fixture" + index, state:"complete", totals:{files:group[2], logical_bytes:String(group[3])},
                          entries:index === 0 ? entries : [], next_cursor:index === 0 ? 8 : null}
                }))
                cleanPage.groups = exampleGroups
                cleanPage.focusGroup(exampleGroups[0])
                for (let index=0; index < exampleGroups.length; ++index)
                    if (index !== 3) cleanPage.setGroup(exampleGroups[index], true)
                root.section = 1
            } else if (phase === 3) {
                windowFrame.grabToImage(result => result.saveToFile(Quickshell.env("CLEANIT_VISUAL_OUTPUT") + "/cleaning-" + Quickshell.env("CLEANIT_APPEARANCE") + ".png"))
            } else if (phase === 4) {
                schedulePage.schedules = [
                    {id:"scan-fixture",kind:"scan",name:"Escaneo semanal",scope:"~/Descargas y /datos",frequency:"weekly",time:"10:00",timezone:"local",enabled:true,run_state:"running",
                     last_result:{status:"complete",started_at:1796551440,result:{totals:{logical_bytes:"9400000000"}}}},
                    {id:"rule-fixture",kind:"rule",name:"Temporales de /tmp",locations:["/tmp"],minimum_age_days:7,exclusions:["*.sock","*.lock"],
                     frequency:"daily",time:"03:00",timezone:"local",enabled:true,run_state:"idle",timer:{next_run_unix_seconds:1797217200},
                     last_result:{status:"complete",started_at:1797130800,result:{trashed_bytes:"1100000000"}}},
                    {id:"var-rule-fixture",kind:"rule",name:"Temporales de /var/tmp",locations:["/var/tmp"],minimum_age_days:30,
                     frequency:"daily",time:"03:00",timezone:"local",enabled:false,run_state:"idle"}
                ]
                schedulePage.activeWork = {operation:"schedule.run:scan-fixture"}
                schedulePage.jobProgress = {files:12840}
                schedulePage.history = [
                    {id:"rule-fixture",started_at:1797130800,kind:"rule",status:"complete",result:{trashed_bytes:"1100000000"}},
                    {id:"rule-fixture",started_at:1797044400,kind:"rule",status:"complete",result:{trashed_bytes:"86000000"}},
                    {id:"rule-fixture",started_at:1796958000,kind:"rule",status:"partial",result:{trashed_bytes:"40000000"}},
                    {id:"scan-fixture",started_at:1796551440,kind:"scan",status:"complete",result:{totals:{logical_bytes:"9400000000"}}},
                    {id:"scan-fixture",started_at:1795946400,kind:"scan",status:"partial"}]
                schedulePage.notifications = {enabled:true,include_names:false}
                root.currentWork = "1 trabajo de disco en curso"; root.section = 2
            } else if (phase === 5) {
                windowFrame.grabToImage(result => result.saveToFile(Quickshell.env("CLEANIT_VISUAL_OUTPUT") + "/scheduling-" + Quickshell.env("CLEANIT_APPEARANCE") + ".png"))
            } else if (phase === 6 && Quickshell.env("CLEANIT_APPEARANCE") === "dark") {
                root.currentWork = ""
                storagePage.exploring = {path:"/home/user/Downloads", path_bytes_hex:"2f686f6d652f757365722f446f776e6c6f616473"}
                root.section = 0
            } else if (phase === 7 && Quickshell.env("CLEANIT_APPEARANCE") === "dark") {
                fixtureExplorer()
            } else if (phase === 8 && Quickshell.env("CLEANIT_APPEARANCE") === "dark") {
                windowFrame.grabToImage(result => result.saveToFile(Quickshell.env("CLEANIT_VISUAL_OUTPUT") + "/folder-dark.png"))
            } else if (phase === 9 && Quickshell.env("CLEANIT_APPEARANCE") === "dark") {
                // Keep frames separate before changing the view.
            } else if (phase === 10 && Quickshell.env("CLEANIT_APPEARANCE") === "dark") {
                window.implicitWidth = 1280; window.implicitHeight = 800; root.section = 1
                cleanPage.groups = []; cleanPage.scan = null; cleanPage.busy = true; cleanPage.progress = {files:2847, logical_bytes:"2300000000"}
            } else if (phase === 11 && Quickshell.env("CLEANIT_APPEARANCE") === "dark") {
                windowFrame.grabToImage(result => result.saveToFile(Quickshell.env("CLEANIT_VISUAL_OUTPUT") + "/cleaning-progress.png"))
            } else if (phase === 12 && Quickshell.env("CLEANIT_APPEARANCE") === "dark") {
                cleanPage.groups = exampleGroups; cleanPage.focusGroup(exampleGroups[0]); cleanPage.busy = false
                cleanPage.preview = {items:14538, estimate_bytes:"3900000000",available_count:14538,unavailable_count:0}; cleanPage.fixtureConfirm()
            } else if (phase === 13 && Quickshell.env("CLEANIT_APPEARANCE") === "dark") {
                grabDialog("cleaning-confirm")
            } else if (phase === 14 && Quickshell.env("CLEANIT_APPEARANCE") === "dark") {
                cleanPage.fixtureCloseConfirm(); cleanPage.preview = {items:14538, available_count:14226, unavailable_count:312, estimate_bytes:"3900000000"}; cleanPage.fixtureConfirm()
            } else if (phase === 15 && Quickshell.env("CLEANIT_APPEARANCE") === "dark") {
                grabDialog("trash-unavailable")
            } else if (phase === 16 && Quickshell.env("CLEANIT_APPEARANCE") === "dark") {
                cleanPage.fixtureCloseConfirm(); cleanPage.error = null; cleanPage.stage = "summary"; cleanPage.receipt = {trashed:3,omitted:1,results:[{id:"item4",status:"omitted",reason:"trash_unavailable"}]}
            } else if (phase === 17 && Quickshell.env("CLEANIT_APPEARANCE") === "dark") {
                windowFrame.grabToImage(result => result.saveToFile(Quickshell.env("CLEANIT_VISUAL_OUTPUT") + "/cleaning-summary.png"))
            } else if (phase === 18 && Quickshell.env("CLEANIT_APPEARANCE") === "dark") {
                root.section = 2
                schedulePage.selected = schedulePage.schedules.find(item => item.id === "var-rule-fixture")
                schedulePage.simulation = {candidate_count:46,estimated_bytes:"380000000",partial_reasons:[],
                    sample:[["build-ana-4f2c",210000000],["flatpak-cache-x81",96000000],
                            ["render-preview.exr",48000000],["pip-unpack-2k1a",14000000]]
                            .map(([name,bytes])=>({relative_path:name,logical_bytes:String(bytes)}))}
                schedulePage.fixtureSimulation()
            } else if (phase === 19 && Quickshell.env("CLEANIT_APPEARANCE") === "dark") {
                grabDialog("schedule-simulation")
            } else Qt.quit()
            phase++
        }
    }
'''


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", nargs="?", type=Path, default=Path("/tmp/cleanit-visual-check"))
    parser.add_argument("--binary", type=Path, default=ROOT / "target/release/cleanit")
    args = parser.parse_args()
    output = args.output.expanduser().resolve()
    binary = args.binary.expanduser().resolve()
    if not binary.is_file() or not os.access(binary, os.X_OK):
        parser.error(f"executable not found: {binary}; build it or pass --binary")
    for command in ("quickshell", "pdftoppm", "magick"):
        if not shutil.which(command):
            parser.error(f"missing dependency: {command}")
    output.mkdir(parents=True, exist_ok=True)
    references = {"storage-dark": 1, "storage-light": 2, "cleaning-dark": 5,
                  "cleaning-light": 6, "scheduling-dark": 11, "scheduling-light": 12, "folder-dark": 3, "folder-narrow": 4,
                  "cleaning-progress": 7, "cleaning-confirm": 8, "trash-unavailable": 9,
                  "cleaning-summary": 10, "schedule-simulation": 13,
                  "error-catalog": 14, "theme-catalog": 15}
    with tempfile.TemporaryDirectory(prefix="cleanit-visual-") as temporary:
        tmp = Path(temporary)
        ui = tmp / "ui"
        shutil.copytree(ROOT / "quickshell", ui)
        cleaning = ui / "Cleaning.qml"
        cleaning_source = cleaning.read_text().replace("    id: page", "    id: page\n    function fixtureConfirm() { confirm.open() }\n    function fixtureCloseConfirm() { confirm.close() }\n    function fixtureGrabOverlay(path) { if (!confirm.visible) throw new Error('Confirmation is not visible'); confirm.contentItem.parent.grabToImage(result => result.saveToFile(path)) }", 1)
        cleaning.write_text(cleaning_source)
        scheduling = ui / "Scheduling.qml"
        scheduling_source = scheduling.read_text().replace("    id: page", "    id: page\n    function fixtureSimulation() { simulationDialog.open() }\n    function fixtureGrabOverlay(path) { if (!simulationDialog.visible) throw new Error('Simulation is not visible'); simulationDialog.contentItem.parent.grabToImage(result => result.saveToFile(path)) }", 1)
        scheduling.write_text(scheduling_source)
        shell = ui / "shell.qml"
        source = shell.read_text()
        source = source.replace("            id: windowFrame", "            id: windowFrame\n            property alias visualAnchor: windowFrame", 1)
        fixture = FIXTURE.replace("cleanPage.", "root.cleaningScreen.").replace("schedulePage.", "root.schedulingScreen.")
        for component, identity in (("Storage", "storagePage"),):
            needle = component + " {"
            if needle not in source:
                raise RuntimeError(f"Could not locate {needle} in shell.qml")
            source = source.replace(needle, needle + "\n                        id: " + identity, 1)
        if "id: windowFrame" not in source:
            raise RuntimeError("Could not locate shell client rectangle")
        end = source.rfind("\n}")
        if end < 0:
            raise RuntimeError("Could not locate shell root")
        shell.write_text(source[:end] + fixture + source[end:])
        for directory in ("runtime", "home", "config", "state", "data", "cache"):
            (tmp / directory).mkdir(mode=0o700)
        env = os.environ.copy()
        env.pop("WAYLAND_DISPLAY", None)
        env.update({"QT_QPA_PLATFORM": "offscreen", "QT_QUICK_BACKEND": "software",
                    "XDG_RUNTIME_DIR": str(tmp / "runtime"), "HOME": str(tmp / "home"),
                    "XDG_CONFIG_HOME": str(tmp / "config"), "XDG_STATE_HOME": str(tmp / "state"),
                    "XDG_DATA_HOME": str(tmp / "data"), "XDG_CACHE_HOME": str(tmp / "cache"),
                    "CLEANIT_BIN": str(binary), "CLEANIT_LANG": "es",
                    "CLEANIT_VISUAL_OUTPUT": str(output)})
        for name in ("cleaning-confirm", "trash-unavailable", "schedule-simulation"):
            (output / f"{name}-overlay.png").unlink(missing_ok=True)
        for appearance in ("dark", "light"):
            env["CLEANIT_APPEARANCE"] = appearance
            try:
                result = subprocess.run(["quickshell", "-p", str(shell)], env=env, text=True,
                                        capture_output=True, timeout=30, check=True)
            except subprocess.TimeoutExpired as exc:
                raise RuntimeError(f"Quickshell timed out; stdout={exc.stdout!r}; stderr={exc.stderr!r}") from exc
            if "ReferenceError" in (result.stdout + result.stderr) or "TypeError" in (result.stdout + result.stderr):
                raise RuntimeError(result.stdout + result.stderr)
        narrow_fixture = r'''

    // Fills the folder explorer with a fixed listing of ~/Downloads.
    function fixtureExplorer() {
        function find(item, name) {
            if (item.objectName === name) return item
            for (const child of item.children || []) { const found = find(child, name); if (found) return found }
            return null
        }
        const explorer = find(windowFrame, "folder-explorer")
        const base = "/home/user/Downloads"
        const hex = text => Array.from(text).map(c => c.charCodeAt(0).toString(16).padStart(2, "0")).join("")
        const folder = (name, bytes, files, dirs, kind, children) => ({ type: "folder", name, path: base + "/" + name,
            path_bytes_hex: hex(base + "/" + name), allocated_bytes: String(bytes), logical_bytes: String(bytes), files,
            directories: dirs, kind, newest_unix: 1797149120, modified_unix: 1797149120,
            children: (children || []).map(([child, size, childKind]) => ({ name: child, allocated_bytes: String(size), kind: childKind,
                path_bytes_hex: hex(base + "/" + name + "/" + child) })) })
        const file = (name, bytes, kind, age) => ({ type: "file", name, path: base + "/" + name, path_bytes_hex: hex(base + "/" + name),
            allocated_bytes: String(bytes), logical_bytes: String(bytes), kind, modified_unix: 1797149120 - 1440200 * age })
        const entries = [
            folder("Fotos viaje", 6200000000, 2140, 12, "images", [["2025", 3900000000, "images"], ["2024", 1700000000, "images"], ["Videos", 520000000, "video"]]),
            folder("Proyectos", 4100000000, 18340, 1520, "code", [["app-movil", 2300000000, "code"], ["sitio-web", 900000000, "code"], ["datos", 620000000, "documents"]]),
            file("archlinux-2026.11.01-x86_64.iso", 1400000000, "archives", 1),
            file("grabacion-pantalla-marzo.mp4", 1100000000, "video", 2),
            file("respaldo-fotos-2024.tar.zst", 980000000, "archives", 3),
            folder("Música", 860000000, 412, 31, "audio", [["Discos", 610000000, "audio"]]),
            file("Proyecto final (render).mkv", 742000000, "video", 4),
            folder("Facturas", 415000000, 380, 24, "documents", []),
            file("steam-installer.tar.gz", 128000000, "archives", 5),
            file("manual-impresora.pdf", 112000000, "documents", 6)]
        const total = 17900000000
        explorer.scanning = false
        explorer.error = null
        explorer.indexId = "fixture"
        explorer.listing = { index_id: "fixture", root: base, path: base, name: "Downloads", path_bytes_hex: hex(base),
            root_bytes_hex: hex(base), parent_bytes_hex: null, scanned_at: 1797149120, state: "complete", partial_reasons: [],
            breadcrumbs: [{ name: "Downloads", path_bytes_hex: hex(base) }], unreadable: false, total_entries: entries.length,
            next_cursor: null, entries,
            summary: { allocated_bytes: String(total), logical_bytes: "18400000000", files: 21284, directories: 1637,
                newest_unix: 1797149120, unreadable: false, share_of_root: 1,
                kinds: { images: "5900000000", video: "2800000000", audio: "860000000", documents: "720000000",
                         archives: "2600000000", code: "4100000000", other: "920000000" } },
            largest: entries.filter(entry => entry.type === "file").map(entry => Object.assign({ relative_path: entry.name }, entry)) }
    }

    Timer {
        interval: 800; running: true; repeat: true; property int phase: 0
        onTriggered: {
            if (phase === 0) {
                root.section = 0; storagePage.error = null
                storagePage.exploring = {path:"/home/user/Downloads", path_bytes_hex:"2f686f6d652f757365722f446f776e6c6f616473"}
            } else if (phase === 1) {
                fixtureExplorer()
            } else if (phase === 2) {
                windowFrame.grabToImage(result => result.saveToFile(Quickshell.env("CLEANIT_VISUAL_OUTPUT") + "/folder-narrow.png"))
            } else Qt.quit()
            phase++
        }
    }
'''
        narrow_source = source[:end] + narrow_fixture + source[end:]
        narrow_source = narrow_source.replace("implicitWidth: 1280", "implicitWidth: 480", 1).replace("implicitHeight: 800", "implicitHeight: 860", 1)
        shell.write_text(narrow_source)
        env["CLEANIT_APPEARANCE"] = "dark"
        result = subprocess.run(["quickshell", "-p", str(shell)], env=env, text=True, capture_output=True, timeout=15, check=True)
        if "ReferenceError" in (result.stdout + result.stderr) or "TypeError" in (result.stdout + result.stderr):
            raise RuntimeError(result.stdout + result.stderr)
        catalog = ui / "catalog.qml"
        catalog.write_text((ROOT / "tests/ReferenceCatalog.qml").read_text().replace('import "../quickshell" as App', 'import "." as App'))
        for mode, name in (("errors", "error-catalog"), ("theme", "theme-catalog")):
            catalog_env = {**env, "CLEANIT_CATALOG_MODE": mode,
                           "CLEANIT_CATALOG_CAPTURE": str(output / f"{name}.png")}
            result = subprocess.run(["quickshell", "-p", str(catalog)], env=catalog_env,
                                    text=True, capture_output=True, timeout=15, check=True)
            if "ReferenceError" in (result.stdout + result.stderr) or "TypeError" in (result.stdout + result.stderr):
                raise RuntimeError(result.stdout + result.stderr)
        scores = ["page\tscenario\tpixels_within_rgb8_percent"]
        for name, page in references.items():
            reference = tmp / f"reference-{name}"
            subprocess.run(["pdftoppm", "-f", str(page), "-l", str(page), "-singlefile", "-r", "96", "-png", str(PDF), str(reference)], check=True, stdout=subprocess.DEVNULL)
            capture = output / f"{name}.png"
            if not capture.is_file():
                raise RuntimeError(f"Capture not produced: {capture}")
            overlay = output / f"{name}-overlay.png"
            if name in ("cleaning-confirm", "trash-unavailable", "schedule-simulation") and not overlay.is_file():
                raise RuntimeError(f"Modal overlay not produced: {overlay}")
            if overlay.is_file():
                subprocess.run(["magick", str(capture), "-fill", "rgba(0,0,0,0.5)",
                                "-draw", "rectangle 0,0 1279,799", str(overlay), "-gravity", "center",
                                "-compose", "over", "-composite", str(capture)], check=True)
            geometry = {"folder-narrow": "480x860+2+2", "theme-catalog": "1440x1100+2+2"}.get(name, "1280x800+2+2")
            subprocess.run(["magick", "montage", str(reference) + ".png", str(capture),
                            "-geometry", geometry, "-tile", "2x1", "-background", "#303030",
                            str(output / f"compare-{name}.png")], check=True)
            score = subprocess.check_output([
                "magick", str(reference) + ".png", str(capture), "-alpha", "off",
                "-compose", "difference", "-composite", "-separate", "-evaluate-sequence",
                "Max", "-threshold", "3.13725490196%", "-format", "%[fx:100*(1-mean)]", "info:"
            ], text=True).strip()
            scores.append(f"{page}\t{name}\t{score}")
            print(f"{name}: PDF page {page} | {score}% within RGB tolerance | {output / ('compare-' + name + '.png')}")
        (output / "pixel-scores.tsv").write_text("\n".join(scores) + "\n")
    print("Reference is on the left; capture is on the right. Viewport: 1280×800; narrow: 480×860; theme catalog: 1440×1100.")


if __name__ == "__main__":
    main()
