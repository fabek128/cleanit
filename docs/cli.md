# Cleanit command-line interface

The `cleanit` binary has a command-line interface for people and for agents such as Claude Code or Codex. It gives access to the same engine as the Cleanit window: storage information, scheduled tasks, and manual cleanup.

Run `cleanit help` (or `cleanit --help`) for a summary of every command.

## Conventions

### Output

Commands print readable text by default. Add `--json` to any command to get exactly one JSON object on stdout:

```json
{"ok":true,"command":"schedule list","data":{...}}
{"ok":false,"command":"clean apply","error":{"code":"confirmation_required","message":"add --yes to move 2 files to the Trash"}}
```

- `data` holds the result of the command. Its fields are the same as those of the engine operation it wraps.
- `error.code` is stable and meant for programs. `error.message` is meant for people and can tell you what to run next.
- Without `--json`, errors go to stderr, prefixed with `cleanit:`.
- Long operations stay silent until they finish. Add `--progress` to stream progress events as NDJSON on stderr. Stdout is not affected.

### Exit codes

| Code | Meaning |
| --- | --- |
| `0` | Success. |
| `1` | The operation failed, for example because a task or plan was not found or another Cleanit operation is running. |
| `2` | Invalid usage: an unknown command or option, a missing argument, or an option that the command doesn't accept. |
| `3` | Nothing was changed because a confirmation (`--yes`) or a current plan (`--plan`) is required. The message says what to run. |

### Language

Readable output follows `CLEANIT_LANG`, `LC_ALL`, `LC_MESSAGES`, or `LANG`, and supports English and Spanish. Help text, field labels in `schedule show`, JSON keys, and error codes are always in English so that they stay stable.

### Sizes and times

- Sizes use decimal units (1 KB = 1000 bytes).
- Estimates such as `would be moved to Trash` count the disk space the files use, so they can be larger than the file contents.
- Times are shown in local time as `YYYY-MM-DD HH:MM`. JSON output uses Unix timestamps.

## Safety model

Anything that moves files takes two steps:

1. **Preview.** `schedule simulate` or `clean scan` looks at the files and returns a **plan**. Nothing is changed.
2. **Apply.** `schedule run`, `schedule activate`, or `clean apply` needs that plan and `--yes`.

If either is missing, the command exits with code `3` and changes nothing.

- A plan is valid for 24 hours.
- A scheduled task's plan is its current revision, so editing the task invalidates the plan.
- A manual cleanup plan can be applied only once.
- Before moving each file, the engine checks it again. Files that changed since the preview are skipped and reported as `skipped`.
- Files are always moved to the Trash. Nothing is deleted permanently.
- `cleanit trash empty` is rejected on purpose: emptying the Trash is only available in the Cleanit window.

## Read-only commands

These commands never change files or settings.

| Command | Shows |
| --- | --- |
| `cleanit status` | Engine state, version, and operating system as `key=value` lines. |
| `cleanit --version` | Binary version. |
| `cleanit storage` | Disks, mounts, and usage. |
| `cleanit folders` | Personal folders (Documents, Pictures, and so on) and their sizes. |
| `cleanit trash list [--limit N]` | Items in the Trash and their total size. Shows 50 items by default. |
| `cleanit work status` | The Cleanit operation that is currently running, if any. |
| `cleanit history [--limit N]` | Recent executions of scheduled tasks. Shows 10 by default. |

`storage`, `folders`, and `work status` print the engine data as formatted JSON even without `--json`.

## Scheduled tasks

Scheduled tasks are either **scans**, which only measure a folder, or **cleanup rules**, which move files older than a minimum age to the Trash. New tasks are always inactive.

Wherever a command takes `TASK`, you can give the task id (for example `s-1797221682-555310`) or its exact name, ignoring case. If several tasks have the same name, use the id.

### List and inspect

```console
$ cleanit schedule list
ID                     KIND  STATE    NEXT RUN         PLAN              NAME
s-1797221682-555310    rule  inactive -                fd5f8c05d4a0eb95  Photos

$ cleanit schedule show Photos
id: s-1797221682-555310
name: Photos
kind: rule
folder: /home/user/Pictures
state: inactive
schedule: weekly 10:00 Sun
next run: -
minimum age: 30 days
notify execution: off
notify result: on
plan: fd5f8c05d4a0eb95
last run: 2026-12-14 01:14 complete
```

`STATE` is `active`, `paused`, or `inactive`. `PLAN` shows the current plan, or `-` if the task needs a new simulation.

### Create

```sh
cleanit schedule create --kind rule --folder ~/Pictures --name Photos \
    --min-age-days 30 --frequency weekly --weekday Sun --time 10:00 --notify-result

cleanit schedule create --kind scan --folder ~/Downloads --frequency daily --time 08:00
```

| Option | Values | Default |
| --- | --- | --- |
| `--kind` | `scan` or `rule` | required |
| `--folder` | Any folder. Relative paths are resolved from the current folder. | required |
| `--name` | Display name | the folder path |
| `--frequency` | `daily`, `weekly`, or `monthly` | `weekly` |
| `--time` | `HH:MM`, local time | `09:00` |
| `--weekday` | `Mon` … `Sun`, for weekly tasks | `Mon` |
| `--day` | `1`–`28`, for monthly tasks | `1` |
| `--min-age-days` | Days since the last change. Rules only. | required for rules |
| `--exclude` | A path relative to the folder. Can be repeated. Rules only. | none |
| `--notify-execution` | Send a desktop notification when the task starts. | off |
| `--notify-result` | Send a desktop notification with the result. | off |

### Simulate

```console
$ cleanit schedule simulate Photos
Photos: 2 files (8.2 KB) would be moved to Trash
        7 B  IMG_0001.jpg
        7 B  IMG_0002.jpg
plan: fd5f8c05d4a0eb95
Next: cleanit schedule run s-1797221682-555310 --plan fd5f8c05d4a0eb95 --yes
```

The simulation doesn't modify files. It shows up to 10 example files. `--limit N` shows fewer, but never more than 10. The JSON output includes `candidate_count`, `estimated_bytes`, `sample`, `partial_reasons`, and `plan`.

### Run now

```sh
cleanit schedule run Photos --plan fd5f8c05d4a0eb95 --yes
```

| Task | What `run` requires |
| --- | --- |
| Scan | Nothing. Scans don't modify files. |
| Active cleanup rule | `--yes` |
| Inactive or paused folder rule | `--plan PLAN --yes`, with a plan from a current simulation |

Running a task sends the desktop notifications enabled for it. The result appears in `cleanit history` and in the Cleanit window.

### Activate and manage

```sh
cleanit schedule activate Photos --plan fd5f8c05d4a0eb95 --yes   # rules need --yes
cleanit schedule pause Photos
cleanit schedule resume Photos
cleanit schedule cancel Photos        # stop a run in progress
cleanit schedule deactivate Photos
cleanit schedule delete Photos --yes  # only inactive tasks
```

`activate` installs a systemd user timer for the revision you simulated. The command line has no command to edit a task. Edit it in the Cleanit window, or deactivate or delete it and create a new one. In both cases, simulate and activate it again.

### Notifications

```sh
cleanit schedule notify Photos --execution on --result off
```

Pass `--execution` and/or `--result`, each set to `on` or `off`. Changing notifications doesn't invalidate the plan.

## Manual cleanup

Manual cleanup works on one of three categories:

| Category | Locations |
| --- | --- |
| `cache` | The cache locations that Cleanit supports. |
| `temporary` | The temporary file locations that Cleanit supports. |
| `personal` | The folders you pass with `--folder`. At least one is required. |

### 1. Scan

```console
$ cleanit clean scan personal --folder ~/Downloads
2 files (8.2 KB) would be moved to Trash
  [Downloads] 2 files, 8.2 KB  /home/user/Downloads
            2 B  setup.iso  (d90fbee59031ac489c90b25242c55adb:0)
            2 B  notes.txt  (d90fbee59031ac489c90b25242c55adb:1)
plan: 4c706ba6ce6831febffcac4949c66b53
Next: cleanit clean files 4c706ba6ce6831febffcac4949c66b53 | cleanit clean apply 4c706ba6ce6831febffcac4949c66b53 --yes
```

The scan creates a plan that selects every file found and shows up to 10 example files per group (`--limit N` changes this). Each file has an id in parentheses, which you use to exclude it. In the JSON output, `data.totals.items` and `data.totals.estimate_bytes` give the size of the plan, and `data.groups[]` lists each scanned folder.

### 2. Review

```console
$ cleanit clean files 4c706ba6ce6831febffcac4949c66b53
[Downloads] /home/user/Downloads
          2 B  2026-12-14 01:14  setup.iso  (d90fbee59031ac489c90b25242c55adb:0)
          2 B  2026-12-14 01:14  notes.txt  (d90fbee59031ac489c90b25242c55adb:1)
```

- `--limit N` sets the page size (50 by default, at most 500). When there are more files, the last line gives the `--cursor` value for the next page.
- If the plan has more than one group, choose one with `--group NAME`.
- Excluded files are marked with `x`.

### 3. Exclude (optional)

```sh
cleanit clean preview PLAN --exclude d90fbee59031ac489c90b25242c55adb:0
cleanit clean preview PLAN --exclude-group Downloads
```

`preview` recomputes the plan. Each call replaces the previous exclusions, so pass every exclusion you want each time. Calling it with no exclusions selects everything again. The plan id doesn't change.

### 4. Apply

```console
$ cleanit clean apply 4c706ba6ce6831febffcac4949c66b53 --yes
1 sent to Trash, 0 skipped
```

After it is applied, the plan is removed. Run `clean scan` again to clean more files.

## Using Cleanit from an agent

Suggested workflow for an agent:

1. Use `--json` for every command and parse the single object on stdout.
2. Check the exit code:
   - `0`: continue.
   - `3`: show the plan to the user and ask for approval before adding `--yes`.
   - `1` or `2`: read `error.code` and `error.message`.
3. Before any `run`, `activate`, or `apply`, show the user what will happen: the `schedule simulate` result, or `clean scan` / `clean files` for manual cleanup.
4. If `cleanit work status` shows another operation running, wait or cancel that task with `schedule cancel`. Don't start a second one.

To set up permissions, allow read-only commands and require approval for the ones that move files:

| Always safe | Needs approval |
| --- | --- |
| `cleanit status`, `storage`, `folders`, `history`, `trash list`, `work status` | `cleanit schedule run` (rules), `schedule activate` |
| `cleanit schedule list`, `show`, `simulate` | `cleanit clean apply` |
| `cleanit clean scan`, `files`, `preview` | `cleanit schedule delete` |
| | `cleanit schedule create`, `notify`, `pause`, `resume`, `deactivate`, `cancel` (they change settings but don't move files) |

Example of a complete, approved cleanup:

```sh
cleanit schedule simulate Photos --json        # show the files and plan to the user
cleanit schedule run Photos --plan PLAN --yes --json
cleanit history --limit 1 --json
```

## Engine API

The Cleanit window uses a lower-level interface, `cleanit api OPERATION [JSON|-]`. It is versioned for the interface and has no plan or `--yes` checks beyond the engine's own. Use the commands above instead. The README describes the API.
