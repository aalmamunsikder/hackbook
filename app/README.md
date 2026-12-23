# Hackbook

Hackbook checks a PC, prepares the startup files that macOS needs on it, and makes the installer drive. It is made for people without technical knowledge.

This is an early version. macOS has started with it on one real PC so far, after one driver was added by hand. It has not been tried on Windows. The [README of the project](../README.md) and [the documents](../docs/README.md) say more.

## Parts

| Folder | What it is |
|---|---|
| `src-tauri`, `ui` | The program with the window |
| `cli` | `hackbook-cli`: the same work in a terminal, and the server for AI agents (MCP) |
| `desk`, `core`, `host`, `engine` | The work itself, used by both |
| `tools`, `tests` | The list of downloads, and the tests of the window and of a whole agent session |

A release must have `hackbook-cli` in the same folder as the program. Without it, the window can't connect an AI agent and says so.

## AI agents

In the window: Settings, Get help from an AI agent, Set Up. It has the steps for Claude, for ChatGPT and for every other agent.

An agent can check the PC, read the start logs, and build, repair and restore startup files. It can't erase a drive and never gets a serial number.

## Thanks

- [OpenCore](https://github.com/acidanthera/OpenCorePkg) and the drivers by acidanthera and many others. Hackbook downloads them from their authors.
- The start menu has the theme [BsxM1](https://github.com/blackosx/BsxM1) by blackosx, and letters from [OcBinaryData](https://github.com/acidanthera/OcBinaryData). Neither has a licence, so they are not part of this project: every PC downloads them from their authors.

Hackbook does not belong to Apple, Anthropic or OpenAI. Their names and logos are theirs. The logos of Claude and ChatGPT are not in this repository, see `ui/art/brands/README.md`. Without them the window shows the names.
