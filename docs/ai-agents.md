# AI agents

`hackbook-cli` is the same engine as the window, for a terminal and for agents. It speaks the [Model Context Protocol](https://modelcontextprotocol.io/) (MCP) over standard input and output.

## Connect

In the window, **Settings, Get help from an AI agent, Set Up** shows these texts with the right path for your PC. If `hackbook-cli` is not in your `PATH`, write its full path instead.

| Agent | How |
|---|---|
| Claude Code | `claude mcp add --scope user hackbook -- hackbook-cli mcp` |
| Claude app | Settings, Developer, Edit Config. Add the JSON below and start the app again |
| ChatGPT app | Settings, MCP servers, Add server, STDIO. The command is `hackbook-cli mcp`. The ChatGPT website can't start a program on your PC |
| Codex | `codex mcp add hackbook -- hackbook-cli mcp`. It counts for the ChatGPT app too |
| Others | A local (STDIO) server with the command `hackbook-cli mcp`, or the JSON below |

```json
{ "mcpServers": { "hackbook": { "command": "hackbook-cli", "args": ["mcp"] } } }
```

An agent without MCP that may use a terminal can run `hackbook-cli --help` and work with the commands.

## Ask

Plug the installer drive in and write in your own words:

> I started from the installer drive and the screen stopped. Find out why and repair it. Show me the changes first.

## What it can use

| Tool | Command | What it does |
|---|---|---|
| `check_pc` | `check-pc` | The parts, the versions that can run, the drives |
| `list_files` | `list-files` | Files that Hackbook made, and drives with startup files |
| `look_at_files` | `look-at-files` | Finds mistakes and gives the repair for each |
| `read_settings` | `read-settings` | The settings, with an explanation |
| `list_drivers` | `list-drivers` | Drivers that can be added |
| `read_start_logs` | `read-start-logs` | How far the start came, and what stopped it |
| `what_to_try` | `what-to-try` | Other ways for this PC, in order |
| `check_usb_ports` | `check-usb-ports` | The USB sockets, and which of them macOS will use. With `watch` it sees what is plugged in |
| `read_guide` | `read-guide` | BIOS settings and the steps |
| `change_files` | `change-files` | Changes several things at once, all or none |
| `restore_files` | `restore-files` | Goes back to an earlier version |
| `build_files` | `build-files` | Builds new files for this PC |

`hackbook-cli <command> --help` shows everything a command takes. `--json` gives an answer for scripts.

## What keeps you safe

- **Two steps for every change.** The first call only shows what would change, lets OpenCore's program check it and gives a code. Only the same request with that code is saved. The agent is told to ask you in between.
- **A way back.** The files from before are kept.
- **What these tools can't do:** erase or write a whole drive, show or change serial numbers, or agree to Apple's licence. You do that in the window.
- **Private data.** Serial numbers, hardware addresses and drive ids are taken out of the logs before an agent sees them. The names of your parts are not. What an agent reads goes to its company, under the terms you have with it.

Two limits to know. An agent that may also use your terminal can do what you can do there, and Hackbook can't stop it. And an agent can be wrong: read the changes before you say yes.
