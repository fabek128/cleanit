# Cleanit

![Cleanit storage view with the pie chart](docs/screenshots/storage-charts-pie.png)

> **Pre-alpha.** Cleanit is under development and should not be used in production environments.

Cleanit is a native maintenance application for Omarchy. It uses Rust to inspect and process files and Quickshell/QML for the interface.

| Section | Features |
| --- | --- |
| Storage | Charts of storage use (pie, bars, disks and partitions, treemap) with a detailed list of devices, partitions, and mounts. A folder explorer analyzes any folder or volume once and then lets you browse it at any depth: a map of the current folder with its largest subfolders nested inside, a summary with size, counts and file types, and the list of folders and files with their sizes. |
| Cleaning | Review temporary files, agent history, local LLM logs, recognized caches, personal files, development artifacts, and items in the Trash. |
| Scheduling | Scheduled scans, folder cleanup rules, simulations, history, and notification preferences. |

### Folder explorer

![Cleanit folder explorer](docs/screenshots/storage-explorer.png)

Pick **Home folder**, any folder button, **Choose folder…**, or **Explore contents** on a mounted volume: the sidebar shows the folder's size, file and folder counts, file types, and what takes up the most space. **View detail** opens the full explorer shown above, and clicking a folder in the sidebar opens it there directly. Cleanit walks the folder once, on its own volume only and without following links, and keeps the result: reopening the folder, or any folder inside an analyzed one, shows it at once. Click a folder in the list or the map to go deeper, and use the breadcrumbs, **↑**, or Backspace to go back up. **Largest files** lists the biggest files anywhere below the current folder. The list can be filtered (Ctrl+F), limited to folders or files, and sorted by size, name, date, or number of items. Sizes are space used on disk. Nothing in the explorer modifies files: use **Open location** or **Copy path** to act on what you find.

More screens are in [docs/screenshots](docs/screenshots/README.md). The visual references, specification, and [five-phase implementation plan](docs/plan-implementacion.md) are in `docs/`.

## Build and launch

Building Cleanit requires Rust and Cargo. The interface requires Quickshell and its Qt 6 modules. Cleanit uses `lsblk` for additional device information and `xdg-open` to open locations when available. Scheduling uses the systemd user manager, and notifications use `notify-send`.

```sh
cargo fmt --check
cargo test
cargo build --release
CLEANIT_BIN="$PWD/target/release/cleanit" quickshell -p "$PWD/quickshell/shell.qml"
```

If you omit `CLEANIT_BIN`, the window looks for `cleanit` on your `PATH`. To verify that the interface loads without a desktop session, launch Quickshell with `QT_QPA_PLATFORM=offscreen` and `QT_QUICK_BACKEND=software`, and point the XDG directories to a temporary location. In the window, press **1**, **2**, or **3** to switch sections. Press **F5** to refresh Storage, or to analyze the explored folder again. In the explorer, Backspace goes up a level and Esc returns to the folder summary.

While Cleanit is running, a trash-can icon appears in the system tray on desktops that support StatusNotifierItem. Click it to show or hide the window, or right-click it for **Show or hide Cleanit** and **Quit Cleanit**. In standalone mode, closing the window hides it when there is a tray icon and quits otherwise.

Open **Cleanit → Cleanit service** and check **Run Cleanit as a service** to install and start `cleanit.service` in your systemd user session. The service starts at login and keeps the tray icon available after the window closes. Clear the checkbox to stop it and disable startup at login. Scheduled task timers run independently. Use `systemctl --user status cleanit.service` to check the unit from a terminal.

To reopen a hidden window from a launcher, call the running instance first and start Cleanit only if none is running:

```sh
quickshell ipc -p "$PWD/quickshell/shell.qml" call cleanit open \
  || CLEANIT_BIN="$PWD/target/release/cleanit" quickshell --no-duplicate --daemonize -p "$PWD/quickshell/shell.qml"
```

## Languages

Open the Cleanit menu or press **Ctrl+,** to choose **Spanish**, **English**, or **System language**. The choice takes effect immediately and is saved in `$XDG_CONFIG_HOME/cleanit/preferences.ini`, which defaults to `~/.config/cleanit/preferences.ini`.

With **System language** selected, Cleanit checks `CLEANIT_LANG`, `LC_ALL`, `LC_MESSAGES`, and `LANG` in that order. A locale such as `es_AR.UTF-8` selects Spanish. English is the fallback language. The command-line diagnostics also use these environment variables.

To add a language, register its code and name in `quickshell/translations.js`, add its translations to `messages`, `screens`, and `errors`, and register the same code in `src/i18n.rs`.

## Maintenance operations

- Scans run on demand. Personal Files starts with your configured Documents, Pictures, Videos, and Downloads folders when available. You can add or remove folders before scanning. Overlapping selections are scanned once. Review the results before confirming which items to move to the Trash.
- The temporary file and cache categories show the locations the engine supports. You can select an entire group or exclude individual items. For development artifacts, choose a `target` or `node_modules` directory in a project with the corresponding project file.
- **Temporary files** also finds supported OpenCode, Codex, and Claude Code caches and logs. The existing age rule applies.
- **Agent history** scans local chats and saved context from OpenCode, Codex, Claude Code, Pi, and Gemini CLI. You can select everything or review each group. Close the agents before cleaning their history. Files go to the Trash. Selected database history is deleted permanently after confirmation, using `sqlite3` for database access and the `opencode` command for OpenCode session deletion.
- **LLM servers** finds known local installations and services, including llama-server, Ollama, LM Studio, vLLM, SGLang, LocalAI, Open WebUI, llama-swap, LiteLLM, Text Generation Inference, and KoboldCpp. It checks standard log directories and running servers' configured log files and redirects. You can also add log files from another server. Supported files include Ollama's local CLI history and LM Studio conversation files. Selected files you own go to the Trash after confirmation. Shared journals, container-managed logs, and application chat databases appear for reference when detected.
- Permanently deleting selected items from the user's Trash requires a separate confirmation. When moving files to the Trash, Cleanit looks for a safe destination on the same volume and skips items on volumes without one.
- Scheduling is disabled by default. Create a task, preview it in a simulation, and activate the revision you reviewed. For automatic cleanup, choose a folder and set a minimum age and any exclusions. The rule moves eligible files you own to Trash, including personal files in that folder. Each scheduled scan or cleanup rule can send a desktop notification when it starts, when the result is ready, or both. These preferences also apply to **Run now**. You can run an inactive folder rule once after simulating and confirming it. Timers are stored as Cleanit systemd user units.

## Command line

`cleanit help` lists every command, and the [command-line guide](docs/cli.md) explains each one with examples and the recommended workflow for agents. Commands print readable text by default and one JSON object with `--json`, so people and agents can use the same interface. TASK is a scheduled task id or its exact name.

```sh
cleanit status
cleanit storage | folders | history | trash list | work status
cleanit schedule list
cleanit schedule show Fotos
cleanit schedule simulate Fotos              # dry run, prints a PLAN
cleanit schedule run Fotos --plan PLAN --yes
cleanit schedule create --kind rule --folder ~/Pictures --name Fotos --min-age-days 30
cleanit schedule notify Fotos --execution on --result on
cleanit clean scan personal --folder ~/Downloads   # prints a PLAN
cleanit clean files PLAN
cleanit clean preview PLAN --exclude FILE_ID
cleanit clean apply PLAN --yes
```

Anything that moves files takes two steps. First, a simulation or scan returns a plan. Then the run or apply command needs that plan and `--yes`. A plan expires after 24 hours, and a scheduled task's plan also expires when the task changes. Files always go to the Trash. Emptying the Trash, which deletes files permanently, is only available in the Cleanit window. With `--json`, stdout holds exactly one object, either `{"ok":true,"command":...,"data":...}` or `{"ok":false,"command":...,"error":{"code":...,"message":...}}`. Progress goes to stderr as NDJSON only with `--progress`. Exit codes: `0` success, `1` operation failed, `2` invalid usage, `3` a confirmation or current plan is required.

The interface calls the engine directly with `cleanit api OPERATION [JSON|-]`. Pass `-` to read the JSON object from standard input. Responses identify the version, operation, and result. Long-running operations may emit NDJSON events before the final response. The `status` command preserves the `state`, `version`, and `os` keys.

## Reproducible visual comparison

After building the binary and installing `pdftoppm` and ImageMagick, run:

```sh
python3 tests/visual_check.py /tmp/cleanit-comparisons
```

The script compares all 15 design reference pages with screenshots captured in an isolated environment. The [validation record](docs/validacion.md) documents the tests, measurements, and remaining differences. Pages 14 and 15 are compared with representative catalogs of states and components. The `pixel-scores.tsv` file records the raw percentage of pixels with a difference of at most 8 in each RGB channel. The score includes differences in text rendering and fixture data.
