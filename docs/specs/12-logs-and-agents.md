# 12. Start logs, the command line and AI agents

Built on 2026-12-23. The owner asked for two things: OpenCore writes logs from the beginning, and an AI agent can read them, find out why macOS does not start, and repair the files.

## 1. In short

- Files for the installer drive use OpenCore's DEBUG build and write a log at every start (`Misc/Debug/Target` 67). Files for the PC's own drive don't.
- `app/engine/startlog` reads a log and says how far the start came, what probably stopped it and what to try.
- `app/cli` is one program, `hackbook-cli`. It has a list of tools. A person uses them as commands, and an agent over the Model Context Protocol. There is only one list, `cli/src/tools.rs`, so the two can't differ.
- Both use the same engine as the window: `desk` holds what they share.

## 2. The log

- OpenCore writes `opencore-YYYY-MM-DD-HHMMSS.txt` into the root of the drive that it starts from. macOS can leave a crash report beside it, `panic-….txt`. OpenCore saves that one during the *next* start, so `desk/src/logs.rs` puts it together with the start before.
- **Stages:** OpenCore, settings, start menu, something chosen, Apple's starter, kernel, handed over. After the last one OpenCore can't write any more. A black screen after that is not in the log, and the answer says so and asks for a photo of the screen.
- **Causes** are in `cause.rs`. Every phrase we look for is in OpenCore 1.0.8: the test `opencore_really_writes_these_words` looks them up in the real program (set `HACKBOOK_OPENCORE`). What follows from them comes from Dortania's pages about problems. Each cause has the lines that led to it, and `sure` only if the line itself says it.
- **Private:** a full log has serial numbers, the ROM and ids of drives in it. `hide.rs` takes them out before anything leaves the engine.

## 3. The tools

| Tool | What it does |
|---|---|
| `check_pc` | The parts, the versions of macOS that can run, the drives for macOS |
| `list_files` | Files that Hackbook made, and connected drives with startup files |
| `look_at_files` | Mistakes in the files, and how to repair each one |
| `read_settings`, `list_drivers` | The settings with our plain words; the drivers of our catalogue |
| `read_start_logs` | Section 2 |
| `what_to_try`, `read_guide` | The alternatives for this PC; BIOS settings and steps |
| `change_files` | Several changes at once, all or none |
| `restore_files` | An earlier version |
| `build_files` | New files for this PC |

**Two steps for every change.** The first call changes nothing. It gives the list of changes, what OpenCore's own checker says, and a code. Only the same request with the same code is carried out, and only if the files are still the same. An agent is told to show the list to the person in between. We can't check that it does; the client also asks the person before a tool runs, because the tools say which of them change something.

**Repairs.** Every mistake has the change that solves it as `repair`, ready for `change_files`. If a missing file can be downloaded, that is the repair, and switching the entry off is only `or_do_without_it`.

**Not possible through these tools:** to erase or write a whole drive, to see or change serial numbers, to run as administrator, to agree to Apple's licence. The person does this in the window. An agent that may also use the terminal is not stopped by us, so the window says "Hackbook never lets it", not "it can't".

**Texts in logs and files are data.** The server says so, and long or strange text is cut and cleaned. A file name can still say anything.

## 4. The protocol

- Standard input and output, one JSON message in a line, nothing else on the output.
- Version 2026-07-28, which has no beginning, and the older ones from 2024-11-05 to 2025-11-25, which begin with `initialize`.
- A call runs on its own thread, can be cancelled, and tells how far it is. When the input ends, everything stops and is cleaned up.

- `build_files` answers after 40 seconds at the latest. A longer build goes on, the answer says `still_working`, and the same request again waits for the rest. ChatGPT gives a tool only 60 seconds (`tool_timeout_sec`) if nobody has changed that.

## 5. Claude, ChatGPT and others

The owner decided on 2026-12-23: Claude and ChatGPT with their own steps and logos, and a general guide for every other agent. The server is the same for all of them.

| Who | How | Shares its set-up with |
|---|---|---|
| Claude Code | `claude mcp add --scope user hackbook -- <path> mcp` | - |
| Claude app | Settings, Developer, Edit Config: `claude_desktop_config.json` | - |
| ChatGPT app | Settings, MCP servers, Add server, STDIO | Codex and its editor extension |
| Codex | `codex mcp add hackbook -- <path> mcp` | the ChatGPT app |
| Others | A local (STDIO) MCP server with the command `<path> mcp`, or the usual `mcpServers` in JSON. Without MCP: the commands, `<path> --help` | - |

The ChatGPT website can't start a program on this PC. Sources: learn.chatgpt.com/docs/extend/mcp, support.claude.com (article 10949351), code.claude.com/docs/en/mcp. The logos and their rules: `app/ui/art/brands/README.md`.

Settings, AI agents, Set Up shows the texts with the right path. `hackbook-cli` has to be in the same folder as Hackbook, so every package must contain both.

## 6. In the window

After an installer drive was made, Hackbook asks at its next start "Did macOS start?". The same pages open with "Find Out Why..." on the first page and on "If it does not start".

- `desk/src/why.rs` holds the drive and changes it, `desk/src/why/words.rs` turns the finding into plain words, `ui/js/pages/return.js` shows it.
- A sure finding gets one button that repairs it. An unsure one gets tries in order, and a new try takes the place of the last one.
- After a change, only a log that is newer than the change counts. How far macOS came is compared with the start before.
- `starts.json` in the data folder keeps which drive was made and what was tried. It has no path and no serial number.
- Every change goes through the editor, so the version from before is kept and can be brought back.

## 7. Tests

- `cargo test -p hackbook-startlog -p hackbook-desk -p hackbook-cli`
- `python3 app/tests/drive.py real-why real-return`: the pages in the window, on drives that are only folders.
- `python3 app/tests/agent.py`: a whole session on a made-up PC. It builds, breaks and repairs files, reads logs from a folder that plays the installer drive (`HACKBOOK_DRIVES`), and looks for serial numbers in everything that was said.

## 8. Not done

- No log of a real PC has been read yet. The test logs are written by hand from OpenCore's own phrases.
- Windows. The steps in ChatGPT and in the Claude app come from their documents and were not tried in the apps. Claude Code did connect to the server.
