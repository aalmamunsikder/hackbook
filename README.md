<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/hero-dark.webp">
  <img alt="macOS on the PC you already own. Hackbook checks your parts, builds the startup files and makes the installer drive." src="docs/images/hero-light.webp" width="100%">
</picture>

<h1>Hackbook</h1>

<p><b>Check your PC, build its OpenCore files and make the macOS installer drive.<br>In one app, in plain words.</b></p>

<p>
<a href="docs/getting-started.md">Get started</a> ·
<a href="docs/your-hackintosh.md">When macOS runs</a> ·
<a href="docs/if-macos-does-not-start.md">If macOS does not start</a> ·
<a href="docs/ai-agents.md">AI agents</a> ·
<a href="docs/README.md">All documents</a>
</p>

<p>
<a href="https://github.com/aalmamunsikder/hackbook/actions/workflows/build.yml"><img alt="Build" src="https://github.com/aalmamunsikder/hackbook/actions/workflows/build.yml/badge.svg"></a>
<img alt="Licence: BSD 3-Clause" src="https://img.shields.io/badge/licence-BSD_3--Clause-2f6fed">
<img alt="macOS 10.13 to 26" src="https://img.shields.io/badge/macOS-10.13_to_26-1d1d1f">
<img alt="Runs on Linux, Windows and macOS" src="https://img.shields.io/badge/runs_on-Linux,_Windows_and_macOS-1d1d1f">
<a href="https://github.com/aalmamunsikder/hackbook/releases/latest"><img alt="The latest version" src="https://img.shields.io/github/v/release/aalmamunsikder/hackbook?color=2f6fed&label=version"></a>
</p>

</div>

A PC needs OpenCore and a set of files made for its exact parts before macOS can start on it. Making them by hand means days of guides. Hackbook reads your hardware, tells you honestly what will and won't work, and does the rest with you, step by step.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/steps-dark.webp">
  <img alt="The steps: check this PC, choose macOS, build the files, make the USB stick, install" src="docs/images/steps-light.webp" width="100%">
</picture>

> [!IMPORTANT]
> **Make a backup before you install anything.** Every PC is different, and Hackbook has been on few real ones so far. macOS has started with it on one, an Intel laptop. [What was tried and what was not](docs/tested.md)

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/app-dark.webp">
  <img alt="The window of Hackbook after it has checked a PC: five parts work, and Wi-Fi works after installing" src="docs/images/app-light.webp" width="100%">
</picture>

<a href="https://github.com/aalmamunsikder/hackbook/releases/tag/v1.3.1"><img alt="What's new in Hackbook 1.3.1: the offline installer is fixed, and a stick from 1.3.0 or older has to be made again. Laptops with a Ryzen processor as an experiment, a USB map with the port names of macOS Tahoe, a start menu that shows only what can start, and more drivers" src="docs/images/whats-new.webp" width="100%"></a>

**Did you make a stick "Without internet" with 1.3.0 or older?** Make it again with 1.3.1. On the old one, macOS says that the installer is damaged.

New since [version 1.3](https://github.com/aalmamunsikder/hackbook/releases/tag/v1.3.0):

<p align="center">
<img alt="It checks your hackintosh by itself: seven parts, from the picture to the start without the stick, and one of them needs a look" src="docs/images/new-in-1.3/inside-macos.webp" width="32.5%">
<img alt="Safe to update? OpenCore 1.0.8 and macOS Sequoia 15.8.5 fit this PC. With macOS Tahoe it is better to wait" src="docs/images/new-in-1.3/updates.webp" width="32.5%">
<img alt="See what wakes your PC at night: something on USB, three times. The repair lets only the power button wake it" src="docs/images/new-in-1.3/sleep.webp" width="32.5%">
<img alt="Something broke? Go back. There is a copy of the startup files from before every change" src="docs/images/new-in-1.3/backups.webp" width="32.5%">
<img alt="macOS is installed. What now? The new last step on Windows and Linux goes through seven parts and helps with each" src="docs/images/new-in-1.3/after-installing.webp" width="32.5%">
<img alt="macOS and Windows on one drive: the start menu comes first, then you choose" src="docs/images/new-in-1.3/next-to-windows.webp" width="32.5%">
</p>

These are real pages of the app, with a made-up PC. Nobody has tried these new parts on a real hackintosh yet. [What was tried and what was not](docs/tested.md)

## What it does

<table>
<tr>
<td width="50%" valign="top">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/feature-choose-dark.webp">
  <img alt="Three versions of macOS: Sequoia is recommended, Sonoma works, Tahoe is experimental" src="docs/images/feature-choose-light.webp" width="100%">
</picture>

### Shows what fits your PC
From High Sierra to Tahoe. Each version says what works on your parts, what needs more steps, and what never will.

</td>
<td width="50%" valign="top">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/feature-build-dark.webp">
  <img alt="A PC and what its parts get: WhateverGreen for the graphics, AppleALC for the sound, RealtekRTL8111 for the network, and a map of its USB ports" src="docs/images/feature-build-light.webp" width="100%">
</picture>

### Builds files for your parts
Drivers, settings, hardware tables and a fitting Mac model. Everything is downloaded while it builds and checked by OpenCore's own program.

</td>
</tr>
<tr>
<td width="50%" valign="top">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/feature-usb-dark.webp">
  <img alt="A USB stick with macOS Sequoia, straight from Apple. Every file is read back" src="docs/images/feature-usb-light.webp" width="100%">
</picture>

### Makes the installer drive
It gets the installer from Apple and writes the USB stick. If you like, all of macOS goes on it, and the installation needs no internet. External hard drives and SSDs work too, once you allow them in Settings.

</td>
<td width="50%" valign="top">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/feature-why-dark.webp">
  <img alt="One line stands out in a long start log: a driver can't be found. Hackbook offers the repair" src="docs/images/feature-why-light.webp" width="100%">
</picture>

### Finds out why macOS did not start
OpenCore writes a log at every start. Hackbook reads it, says in plain words what went wrong and offers the repair.

</td>
</tr>
<tr>
<td width="50%" valign="top">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/feature-editor-dark.webp">
  <img alt="Drivers in the editor, each with a switch and a sentence that says what it does" src="docs/images/feature-editor-light.webp" width="100%">
</picture>

### Edits every setting
No build is right for every PC. The editor explains the settings, finds mistakes, updates drivers and always keeps the version from before.

</td>
<td width="50%" valign="top">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/feature-agent-dark.webp">
  <img alt="hackbook-cli reading a start log in a terminal" src="docs/images/feature-agent-light.webp" width="100%">
</picture>

### Works in a terminal too
`hackbook-cli` uses the same engine: check, build, read logs, change and restore.

</td>
</tr>
</table>

## And when macOS runs

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/hackintosh-dark.webp">
  <img alt="Hackbook inside macOS: four of seven parts work, and sleep needs a look, because the PC woke up by itself three times last night" src="docs/images/hackintosh-light.webp" width="100%">
</picture>

Hackbook runs inside macOS too. Double-click **Open Hackbook** on your USB stick. It checks what works, says which updates fit your PC, repairs sleep and sound, and keeps copies of the startup files, so you can always go back. [How it works](docs/your-hackintosh.md)

Hackbook also makes the map of your USB ports, by itself if the BIOS of your PC names the sockets, and otherwise while you try them. There is a guide with the BIOS settings for your PC, and a small program on the stick that lets macOS start without it later.

## Let an AI agent help

Hackbook has a built-in MCP server. Claude, ChatGPT or another agent can read the start log, find the fault and repair the files, and it is told to ask you before it saves anything.

**Claude**

<picture>
  <source media="(prefers-reduced-motion: reduce) and (prefers-color-scheme: dark)" srcset="docs/images/demo-claude-dark-still.webp">
  <source media="(prefers-reduced-motion: reduce)" srcset="docs/images/demo-claude-light-still.webp">
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/demo-claude-dark.webp">
  <img alt="Demo: the macOS installer is missing in the start menu. Claude reads the start log with Hackbook, finds two faults, asks, and repairs the files. Then the installer is there" src="docs/images/demo-claude-light.webp" width="100%">
</picture>

**ChatGPT**

<picture>
  <source media="(prefers-reduced-motion: reduce) and (prefers-color-scheme: dark)" srcset="docs/images/demo-chatgpt-dark-still.webp">
  <source media="(prefers-reduced-motion: reduce)" srcset="docs/images/demo-chatgpt-light-still.webp">
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/demo-chatgpt-dark.webp">
  <img alt="Demo: ChatGPT checks a PC with Hackbook, shows which parts work in macOS, asks, and builds the startup files" src="docs/images/demo-chatgpt-light.webp" width="100%">
</picture>

<sub>Illustrations with example conversations, not recordings. The check of the PC, the log, the two faults and the repair are what Hackbook really answers on a made-up PC in <a href="app/tests/agent.py">our tests</a>.</sub>

Connect it once:

```bash
claude mcp add --scope user hackbook -- hackbook-cli mcp
```

```bash
codex mcp add hackbook -- hackbook-cli mcp
```

Through Hackbook, an agent can't erase a drive and never sees your serial numbers. [How it works, and how to set up other agents](docs/ai-agents.md)

## Will it work on my PC?

The app gives the real answer for your exact parts. As a rough guide:

| Part | Good | Experiment | Not possible |
|---|---|---|---|
| Processor | Intel Core up to 10th generation, AMD Ryzen desktop | Newer Intel, first Core i3, i5 and i7, small Intel processors, AMD Ryzen laptops | Very old processors without SSE4 |
| Graphics | Intel graphics up to 10th generation, most AMD Radeon RX 400 to RX 6900 | Intel graphics of the 11th to 14th generation, Radeon graphics inside a Ryzen processor up to the 5000 series and its 7030 relatives, some older Radeon cards that Apple dropped | Radeon RX 6400, 6500 XT, 6700 and 6750, RX 7000 or newer, Intel Arc, Radeon graphics inside newer Ryzen processors |
| NVIDIA | Older cards up to GTX 10, on old versions of macOS or with extra steps | GTX 16 and all RTX cards, on macOS Sequoia and Tahoe | The same newer cards on older versions |
| Laptop | Intel graphics that show the picture | AMD Ryzen laptops, Microsoft Surface, and laptops whose screen hangs on the graphics card | Laptops with only the graphics of a newer AMD processor |
| Wi-Fi | Most Intel cards | Newer Realtek cards, Atheros, and Broadcom on the newest macOS | MediaTek and Qualcomm cards, Wi-Fi sticks for USB |

An experiment can work, but nobody promises it. Hackbook says so before you choose it. Newer Intel processors can work together with a supported graphics card. Hackbook tells you for each part of your PC.

## Try it

**[Get Hackbook for Windows, Linux or macOS](https://github.com/aalmamunsikder/hackbook/releases/latest)**

To change it, build it yourself. For that you need [Rust](https://rustup.rs/). On Windows also the C++ Build Tools of Visual Studio, on Linux the developer files of GTK 3 and WebKitGTK 4.1. For Ubuntu or Debian:

```bash
sudo apt install build-essential pkg-config libgtk-3-dev libwebkit2gtk-4.1-dev
```

```bash
git clone https://github.com/aalmamunsikder/hackbook.git
```

```bash
cd hackbook/app && cargo build --release -p hackbook -p hackbook-cli
```

```bash
./target/release/hackbook
```

To look around without touching anything, start it with `HACKBOOK_DEMO=ready`. More in [Build and test](docs/building.md).

## Safe by design

- **Nothing is erased without your yes.** You see the drive's name, size and what is on it first. The drive that your system runs from is never offered.
- **Every change can be undone.** The files from before are kept.
- **Your PC's data stays with you.** There is no account and no tracking. Hackbook goes online for downloads, from GitHub and from Apple, and once a day it asks GitHub whether there is a new version. You can turn that off in Settings.
- **It doesn't promise.** What nobody has tested is called untested.

## Take part

What helps most is a report from a real PC, whether macOS started or not. [How to report and how to contribute](CONTRIBUTING.md)

## Thanks

Hackbook stands on the work of others: [OpenCore](https://github.com/acidanthera/OpenCorePkg) and many drivers by [acidanthera](https://github.com/acidanthera), the guides by [Dortania](https://dortania.github.io/), [OpCore Simplify](https://github.com/lzhoang2801/OpCore-Simplify) by lzhoang2801, which gave the idea, [USBToolBox](https://github.com/USBToolBox/tool), [OCAT](https://github.com/ic005k/OCAuxiliaryTools), the theme [BsxM1](https://github.com/blackosx/BsxM1) by blackosx, and the authors of every driver it downloads. The engine is our own. [All sources and licences](THIRD_PARTY.md)

## Licence

[BSD 3-Clause](LICENSE) for our own work. Pictures of macOS versions belong to Apple and are not covered by it.

Apple's licence allows macOS only on Apple computers. Whether you may use it on your PC is for you to decide. Hackbook contains no part of macOS. It is not connected to Apple, Anthropic or OpenAI, and their names and marks are theirs.
