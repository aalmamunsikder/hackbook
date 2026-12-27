# How it is built

```
   the window                    a terminal or an AI agent
   app/ui, app/src-tauri         app/cli
            \                       /
             \                     /
                   app/desk              what both have in common
                      |
        app/core      |      app/host    the demo / this computer
                      |
                 app/engine              the decisions and the work
```

| Folder | What it is |
|---|---|
| `app/ui` | The window: plain JavaScript modules, no framework. |
| `app/src-tauri` | The program around it, with [Tauri 2](https://tauri.app/) |
| `app/cli` | `hackbook-cli`: commands and the MCP server, from one list of tools |
| `app/desk` | Work that the window and the tools share |
| `app/core` | Shared state, and the made-up PC of the demo |
| `app/host` | What a build needs from this computer: hardware tables, administrator rights, the checking program |
| `app/engine` | Seventeen crates that read, decide, download, build and write. [Read more](../app/engine/README.md) |
| `app/tests` | Tests of the real window and of an agent session |
| `app/tools` | Keeps the list of downloads, looks every day if they are still there, and makes the list of reports from real PCs. Not part of the app |

## From a PC to a stick

1. **detect** reads the parts and makes a profile. Every fact can be *not known*.
2. **compat** compares the profile with all nine versions of macOS.
3. **smbios**, **acpi**, **kexts** and **config** plan the Mac model, the tables, the drivers and the settings.
4. **fetch** downloads what the plan needs and compares checksums.
   **offline** reads Apple's whole installer and plans a Mac volume with it, for an installation without internet.
5. **build** puts the folder together, and OpenCore's `ocvalidate` checks it.
6. **usb** writes the drive.
7. **startlog** reads what OpenCore wrote at the start, and the circle begins again with a repair.

## Rules

- **Planning is pure.** The crates that decide don't read files or the network. The same profile always gives the same plan, so a test needs only made-up data.
- **One owner for each decision.** No fact is decided in two places.
- **Few parts can do harm.** Only `usb` writes to a drive. Only `fetch` uses the network.
- **Unknown fields survive.** The editor changes only what you change and keeps the rest of a file byte for byte.
- **No panics** outside of tests. A fault becomes a sentence that says what to do.
