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
| OpenCode | `opencode mcp add hackbook --global -- hackbook-cli mcp`. It counts for the OpenCode app too. Start it again afterwards. OpenCode may use a tool without asking you first, so read what it shows. Its settings have permissions for that |
| Others | A local (STDIO) server with the command `hackbook-cli mcp`, or the JSON below |

```json
{ "mcpServers": { "hackbook": { "command": "hackbook-cli", "args": ["mcp"] } } }
```

In macOS, `hackbook-cli` is inside the app: `/Applications/Hackbook.app/Contents/MacOS/hackbook-cli`. Move Hackbook into the folder Applications before you connect an agent.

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
| `what_to_try` | `what-to-try` | Other ways for this PC. With `seen`, what to try after a start that stopped, in order |
| `look_up` | `look-up` | What is known about a problem: the cause, the steps, how sure it is and the source. No internet needed |
| `check_usb_ports` | `check-usb-ports` | The USB sockets, and which of them macOS will use. With `watch` it sees what is plugged in. It says if you have chosen them by hand, and if that choice does not fit any more. Only you can change that, in the window |
| `read_guide` | `read-guide` | BIOS settings and the steps |
| `prepare_report` | `prepare-report` | Writes a short report about how it went. It sends nothing |
| `change_files` | `change-files` | Changes several things at once, all or none |
| `restore_files` | `restore-files` | Goes back to an earlier version |
| `build_files` | `build-files` | Builds new files for this PC |

`hackbook-cli <command> --help` shows everything a command takes. `--json` gives an answer for scripts.

### Knowledge without a web search

An agent that searches the web for every error line is slow, and it uses up your plan. So Hackbook brings about 670 facts with it: error lines and what they mean, BIOS settings by maker, graphics, sound, Wi-Fi, sleep, two and three systems on one PC, and what changed in macOS 26. An answer has at most three facts in full and only the titles of others.

```bash
hackbook-cli look-up --question "OCB: StartImage failed - Already started"
hackbook-cli look-up --topic usb
```

The facts are in our own words and come from the manual of OpenCore, from guides and from reports of other people. We have not tried them all, so each one says how sure it is (`certain`, `likely` or `possible`) and names its source. Steps that can erase something are marked. Your question stays on your PC. The state is December 2026.

### On your hackintosh

When macOS runs on your PC, open Hackbook there and connect the agent in the same way. **Repairs, Connect an AI Agent...** leads to the same texts. The agent can then use what you see under [Your Hackintosh](your-hackintosh.md). Say it in your own words:

> My hackintosh does not sleep well. Find out why, and show me what you want to change first.

| Tool | Command | What it does |
|---|---|---|
| `check_hackintosh` | `check-hackintosh` | What works, what does not, and what only you can say |
| `check_updates` | `check-updates` | Updates that fit, and where it is better to wait |
| `find_repair` | `find-repair` | The reason of one problem, the next thing to try and what was tried already |
| `make_repair` | `make-repair` | Makes one repair, on the USB stick first if it is plugged in |
| `tell_result` | `tell-result` | Keeps your answer: did it help? After a no, the change is taken back |
| `copy_files` | `copy-files` | Brings the stick and the drive to the same startup files |

These six are only there in macOS. The tools for startup files work there too, with the name `hackintosh` for the files that this Mac starts with. Checking a PC and building new files need Windows or Linux.

- **Your password.** The startup files are in a protected place. macOS asks for your password in its own window, usually once until the next restart. If you close the window, nothing is changed, and the agent is told so. A change of how macOS sleeps asks each time.
- **One at a time.** If another agent or the Hackbook window is changing the same files, or macOS asks for the password already, the second one is told so and changes nothing.
- **You restart.** A change of the startup files counts from the next restart. Hackbook has no tool that restarts the PC, puts it to sleep or starts an update of macOS.
- **Your answers.** Only you can say if you hear the sound or if messages arrive. The agent is told to ask you and not to guess.
- **In the window only.** How the start menu looks, what it starts first and a copy of the files in another folder. You find these on the pages Startup and Backups. An agent can change the waiting time and the logs.

Nobody has tried this on a real hackintosh yet. It works in our tests, with a stand-in for macOS.

### When the log ends too early

OpenCore's log ends when macOS takes over. After that, only you know what was on the screen. The agent asks you for it, best with a photo of the last lines, and gives it to `what_to_try`:

| Input | What it is |
|---|---|
| `seen` | What the screen showed last, one word from the list below |
| `last_line` | The last line on the screen, as you read it. It counts more than `seen` |
| `did_not_help` | The ids of steps that were tried and did not help. `:missing` after an id means that the BIOS does not have this setting |
| `place` | The full path of the installer drive, only if several are connected |

The last three work only together with `seen`.

| `seen` | The screen |
|---|---|
| `exitbs` | Text that ends with `EXITBS:START` |
| `stopped` | Other text that stopped |
| `circle` | A circle with a line through it |
| `root` | `Still waiting for root device` |
| `bar` | The bar stands still |
| `black` | No picture |
| `restarted` | The PC restarted by itself |
| `panic` | Text with the word `panic`, or a screen full of driver names |
| `installer` | The list of languages, the installer or macOS appeared, so the start was good |

The answer has the steps in their order, each with its source and with who does it. If the log or the last line names the reason, that comes first. The agent puts a change into the files with `change_files` after your yes. A BIOS setting or another USB socket is up to you. One step at a time.

In a terminal:

```bash
hackbook-cli what-to-try --seen exitbs --did-not-help otherMemorySettings
```

### Telling others

`prepare_report` needs `how_far`: `runs`, `installer`, `text`, `menu` or `no_menu`. `last_line` and `pc` (maker and model) are optional. The answer has the lines and an address that opens the form on GitHub with the lines filled in. The agent shows them to you, and only you send them.

## An example with ChatGPT

<picture>
  <source media="(prefers-reduced-motion: reduce) and (prefers-color-scheme: dark)" srcset="images/demo-chatgpt-dark-still.webp">
  <source media="(prefers-reduced-motion: reduce)" srcset="images/demo-chatgpt-light-still.webp">
  <source media="(prefers-color-scheme: dark)" srcset="images/demo-chatgpt-dark.webp">
  <img alt="Demo: ChatGPT checks a PC with Hackbook, shows which parts work in macOS, asks, and builds the startup files" src="images/demo-chatgpt-light.webp" width="100%">
</picture>

<sub>An illustration with an example conversation, not a recording. The check of the PC is what Hackbook really answers on a made-up PC in <a href="../app/tests/agent.py">our tests</a>.</sub>

## What keeps you safe

- **Two steps for every change.** The first call only shows what would change, lets OpenCore's program check it and gives a code. Only the same request with that code is saved. If the files were changed in between, the code does not fit any more. It works only once, also if you take the change back. The agent is told to ask you in between.
- **A way back.** The files from before are kept.
- **What these tools can't do:** erase or write a whole drive, show or change serial numbers, agree to Apple's licence, or send a report. You do that yourself.
- **Private data.** Serial numbers, hardware addresses and drive ids are taken out of the logs before an agent sees them. The names of your parts are not. If the sound goes to headphones or a screen, the agent hears only what kind of device it is, because its name can be yours. What an agent reads goes to its company, under the terms you have with it.

Two limits to know. An agent that may also use your terminal can do what you can do there, and Hackbook can't stop it. And an agent can be wrong: read the changes before you say yes.
