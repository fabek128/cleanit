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
        onTriggered: {
            const cleaning = root.cleaningScreen
            switch (phase) {
            case 0:
                if (!storagePage.devices.length)
                    return
                console.log("SMOKE inventory " + storagePage.devices.length)
                root.section = 1
                break
            case 1:
                if (!cleaning?.visible)
                    return
                cleaning.switchCategory("cache")
                break
            case 2:
                if (!cleaning.locations?.length)
                    return
                cleaning.analyzeGroups()
                break
            case 3:
                if (cleaning.busy)
                    return
                if (cleaning.groups.length !== 1)
                    throw new Error("grouped scan fixture failed " + JSON.stringify(cleaning.error))
                cleaning.setGroup(cleaning.groups[0], true)
                cleaning.prepareGroups()
                break
            case 4:
                if (cleaning.busy)
                    return
                if (cleaning.preview?.items !== 1 || !cleaning.preview?.previews?.length)
                    throw new Error("grouped preview fixture failed " + JSON.stringify(cleaning.error))
                cleaning.apply()
                break
            case 5:
                if (cleaning.busy)
                    return
                if (cleaning.receipt?.trashed !== 1)
                    throw new Error("grouped cleanup fixture failed " + JSON.stringify(cleaning.error))
                console.log("SMOKE cleaning")
                root.section = 2
                break
            case 6:
                if (!root.schedulingScreen?.visible)
                    return
                console.log("SMOKE scheduling")
                root.selectedLanguage = "en"
                break
            case 7:
                if (root.language !== "en" || root.sections[0] !== "Storage")
                    throw new Error("language switch failed")
                console.log("SMOKE English")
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
        group = path / "cache/fontconfig"
        group.mkdir()
        sample = group / "isolated.cache"
        sample.write_text("Temporary generated fixture.", encoding="utf-8")
        ui = path / "ui"
        shutil.copytree(ROOT / "quickshell", ui)
        env = os.environ.copy()
        env.pop("WAYLAND_DISPLAY", None)
        env.update({
            "HOME": str(path / "home"),
            "XDG_CONFIG_HOME": str(path / "config"),
            "XDG_DATA_HOME": str(path / "data"),
            "XDG_CACHE_HOME": str(path / "cache"),
            "XDG_STATE_HOME": str(path / "state"),
            "XDG_RUNTIME_DIR": str(path / "runtime"),
            "QT_QPA_PLATFORM": "offscreen",
            "QT_QUICK_BACKEND": "software",
            "CLEANIT_BIN": str(binary),
            "CLEANIT_LANG": "es_AR.UTF-8",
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
        for marker in ("inventory", "cleaning", "scheduling", "English"):
            assert f"SMOKE {marker}" in output, output
        for failure in ("TypeError", "Unable to assign", "ReferenceError"):
            assert failure not in output, output
        assert not sample.exists(), output
        assert (path / "data/Trash/files/isolated.cache").is_file(), output
        print("Quickshell verified inventory, grouped cleanup, scheduling and language switching.")


if __name__ == "__main__":
    main()
