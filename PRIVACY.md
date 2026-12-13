# wstrace Privacy Policy

Effective date: 2026-12-14

This policy applies to every version of wstrace distributed through GitHub Releases,
Scoop, WinGet, or built from this repository. wstrace is developed and maintained by
a single developer, gilnett ("I").

## Summary

wstrace is a local, offline Windows tracing tool. It has no servers, no accounts,
no telemetry, no analytics and no automatic updates. I do not receive any data from
wstrace. Trace data stays on your machine and is only written outside process memory
when you explicitly ask for it.

## Data wstrace accesses on your machine

To display a trace, wstrace reads system information about the processes you choose
to monitor (`run`, `attach`) or, in `all` mode, about all processes visible to your
account:

- Process and thread identifiers, process names and image paths
- Loaded modules (DLL paths)
- File system operations and file paths
- Registry operations and key/value names
- Network socket endpoints (local and remote addresses and ports) read from the
  local Windows TCP/UDP tables, where available
- Operation results, error codes and durations

This data can include personal information, for example user names inside file paths,
document names, or remote addresses contacted by a traced program. wstrace does not
read the memory contents of traced processes.

## In-memory buffering

Captured events are kept in a bounded in-memory ring buffer (`--buffer-size`,
50,000 events by default). When the buffer is full, the oldest events are dropped.
All buffered data is released when wstrace exits.

## Optional persistence (only when you request it)

wstrace writes trace data outside its own memory only through these explicit actions:

| Action | Destination |
|---|---|
| `--export-json <file>` | JSON file written when the session ends |
| `-o, --output <file>` | NDJSON file written continuously during the session |
| `--copy` (alias `--to-clipboard`) | Windows clipboard, when the session ends |
| TUI `Ctrl+C` / `Ctrl+A` | Windows clipboard (selected event / all filtered events) |
| `-m stream` | Standard output, which you may redirect yourself |

Files are created at the path you provide and inherit the permissions of that folder.
Content placed on the Windows clipboard can be read by other applications running in
your session, and may be kept or synced by Windows if you enabled Clipboard history or
cross-device clipboard sync. These Windows features are outside the control of wstrace.

## Transmission and sharing

wstrace makes no outbound network connections. It does not transmit, sell, or share
trace data or any other data with me or with any third party. If you share an exported
file or clipboard content, that is your own decision.

Downloading wstrace from GitHub is subject to the
[GitHub Privacy Statement](https://docs.github.com/site-policy/privacy-policies/github-privacy-statement).

## Retention and deletion

- In-memory data: deleted when wstrace exits.
- Exported files: kept until you delete them.
- Clipboard content: kept until it is overwritten or cleared (Windows: `Win+V`, then
  "Clear all").

wstrace keeps no log, cache or history of its own between sessions.

## Elevated and system-wide tracing

wstrace does not require administrator rights. Without elevation, tracing is limited by
your Windows session and Mandatory Integrity Control: higher-integrity processes cannot
be inspected.

If you run wstrace as administrator, especially with `wstrace all`, it can observe
processes of other users and system services, and, where available, start Windows
kernel ETW sessions system-wide. Only run elevated system-wide tracing on machines you
are authorized to monitor, and inform affected users where required by law or policy.

## Your controls

- Choose the scope: trace a single program (`run`, `attach`) instead of `all`.
- Narrow what is captured: `--include`, `--exclude`, `-c/--category`,
  `-f/--only-failures`, `-d/--duration`.
- Keep data in memory only: do not use `--export-json`, `--output`, `--copy` or the
  TUI copy shortcuts.
- Run without elevation to stay within your own session.
- Delete exported files and clear the clipboard when you are done.

## Children

wstrace is a developer and system administration tool and is not directed at children.
I do not knowingly receive any data from anyone through wstrace.

## Changes and contact

Changes to this policy are published in this file; its full history is available in
the repository's git history. Questions: open an issue at
https://github.com/gilnett/wstrace/issues. Security issues: follow
[SECURITY.md](.github/SECURITY.md).
