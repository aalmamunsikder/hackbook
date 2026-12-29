<div align="center">

<p>
<b>Download&nbsp;for <a href="https://gethackbook.github.io/download/#windows">Windows</a></b> ·
<b><a href="https://gethackbook.github.io/download/#linux">Linux</a></b>
</p>

<p>
<a href="#will-it-work-on-my-pc">Will&nbsp;my&nbsp;PC&nbsp;work?</a> ·
<a href="docs/getting-started.md">Get&nbsp;started</a> ·
<a href="https://gethackbook.github.io/">Website</a>
</p>

<p><sub>On a phone? Open this page on the PC that you want to check.<br>Does it run macOS already? Take <a href="https://gethackbook.github.io/download/#macos">Hackbook&nbsp;for&nbsp;macOS</a>.</sub></p>

<p>
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/hero-dark.webp">
  <img alt="macOS on the PC you already own. Hackbook checks your parts, builds the startup files and makes the installer drive." src="docs/images/hero-light.webp" width="100%">
</picture>
</p>

<h1>Hackbook</h1>

<p><b>Check your PC, build the files that macOS needs to start on it, and make the installer drive.<br>In one app, in plain words.</b></p>

<p>
<a href="https://github.com/aalmamunsikder/hackbook/actions/workflows/build.yml"><img alt="Build" src="https://github.com/aalmamunsikder/hackbook/actions/workflows/build.yml/badge.svg"></a>
<img alt="Licence: BSD 3-Clause" src="https://img.shields.io/badge/licence-BSD_3--Clause-2f6fed">
<img alt="macOS 10.13 to 26" src="https://img.shields.io/badge/macOS-10.13_to_26-1d1d1f">
<img alt="Runs on Linux, Windows and macOS" src="https://img.shields.io/badge/runs_on-Linux,_Windows_and_macOS-1d1d1f">
<a href="https://github.com/aalmamunsikder/hackbook/releases/latest"><img alt="The latest version" src="https://img.shields.io/github/v/release/aalmamunsikder/hackbook?color=2f6fed&label=version"></a>
</p>

</div>

**Proof so far:** two people have installed macOS with Hackbook on their laptops. On an HP EliteBook 9480m with macOS Ventura, everything works, also the start without the stick ([report](https://github.com/aalmamunsikder/hackbook/issues/6)). Nobody has reported a desktop PC or an AMD PC yet. [What was tried and what was not](docs/tested.md)

> [!IMPORTANT]
> **Make a backup before you install anything**, on a drive that you then unplug. Every PC is different, and the wrong drive in the installer can cost you your files.

OpenCore is the free program that starts macOS on a PC. It needs a folder of files, called EFI, that is made for the exact parts of that PC. Making it by hand means days of guides. Hackbook reads your hardware, tells you honestly what will and won't work, and does the rest with you, step by step.

<p>
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/steps-dark.webp">
  <img alt="The steps: check this PC, choose macOS, build the files, make the USB stick, install" src="docs/images/steps-light.webp" width="100%">
</picture>
</p>

New here? [Get started](docs/getting-started.md) goes through every step. If Windows, Linux or macOS warns you about the download, [this is why](docs/getting-started.md#if-your-system-warns-you). There are more pages in [All documents](docs/README.md).

<p>
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/app-dark.webp">
  <img alt="The window of Hackbook after it has checked a PC: five parts work, and Wi-Fi works after installing" src="docs/images/app-light.webp" width="100%">
</picture>
</p>

## Will it work on my PC?

The app gives the real answer for your exact parts, and the check changes nothing. This is a rough guide.

| Part | What to expect |
|---|---|
| Processor | **Good:** Intel Core of the 1st to 14th generation. In desktops also AMD Ryzen, AMD FX and Core Ultra 200<br>**Experiment:** AMD Ryzen in laptops, and small Intel processors such as the N100. Ventura and newer on Intel Core before the 4th generation and on AMD FX. High Sierra on the last Core 2 processors, if the PC starts with UEFI<br>**Not in Hackbook:** anything older, and new Intel Xeon processors (from Sapphire Rapids on) |
| Intel graphics | **Good:** up to the 10th generation. The older ones only in older versions of macOS, or with extra steps<br>**Experiment:** laptops of the 11th generation, and the 12th to 14th generation<br>**Not in Hackbook:** the graphics inside desktop processors of the 11th generation, inside Core Ultra and inside most Pentium and Celeron processors. Intel Arc cards |
| AMD graphics | **Good:** most Radeon RX 400 to RX 6900. Many cards from the HD 7000 to the R9 series, in older versions of macOS or with extra steps<br>**Experiment:** Radeon graphics inside a Ryzen processor up to the 5000 series and its 7030 relatives. Radeon RX 6300, 6400, 6500 XT, 6700 and 6750, only in macOS Sequoia: Hackbook adds [our own test driver](https://github.com/aalmamunsikder/hackbook-radeon), and no real card has been reported running yet<br>**Not in Hackbook:** Radeon RX 7000 and newer, and the graphics inside newer Ryzen processors |
| NVIDIA | **Good:** older cards up to GTX 10, in old versions of macOS or with extra steps<br>**Experiment:** most GTX 16 and RTX cards, in macOS Sequoia and Tahoe<br>**Not in Hackbook:** the same cards in older versions, and some models that the driver does not list, for example a few GTX 1650 and RTX 3060 for laptops |
| Laptop | **Good:** the screen runs on Intel graphics up to the 10th generation<br>**Experiment:** AMD Ryzen, Intel of the 11th to 14th generation, Microsoft Surface, and laptops whose screen runs on the graphics card<br>**Not in Hackbook:** laptops with only the graphics of a Core Ultra or a newer Ryzen |
| Wi-Fi | **Good:** most Intel cards. Many Broadcom cards up to Ventura<br>**Experiment:** newer Realtek cards and some Atheros cards. Some Broadcom cards from Sonoma on, with a driver that Hackbook offers after installing<br>**Not in Hackbook:** MediaTek and Qualcomm cards, and Wi-Fi sticks for USB. Other Broadcom cards from Sonoma on, unless your graphics need the tool OpenCore Legacy Patcher, which can bring them back in Sonoma and Sequoia |
| Bluetooth | **Good:** most Intel and Broadcom chips. Some Atheros chips up to Big Sur<br>**Experiment:** Realtek chips, with a driver that is new<br>**Not in Hackbook:** newer MediaTek and Qualcomm chips |

- **Good** means that others run macOS on such parts. It does not mean that somebody tried it with Hackbook.
- **An experiment** can work, but nobody promises it. Hackbook says so before you choose it. macOS Tahoe is one on every PC.
- **From the 11th generation of Intel on**, a desktop is only good with a graphics card that is good too. Few people have written down how macOS runs on Ryzen 9000 and Core Ultra 200. Take Sequoia there, and expect to try some settings.
- **Not in Hackbook** does not always mean never. Volunteers have early drivers for the Radeon RX 9000, for some of the newest built-in graphics, for some MediaTek cards and for many Realtek Wi-Fi sticks. Hackbook does not add them yet. For Radeon cards, [our own driver is planned for 1.6](#coming-in-16).

## What it does

### Shows what fits your PC

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/feature-choose-dark.webp">
  <img align="right" alt="Three versions of macOS: Sequoia is recommended, Sonoma works, Tahoe is experimental" src="docs/images/feature-choose-light.webp" width="440">
</picture>

From High Sierra to Tahoe. Each version says what works on your parts, what needs more steps, and what will not work.

<br clear="right">

### Builds the files for your parts

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/feature-build-dark.webp">
  <img align="right" alt="A PC and what its parts get: WhateverGreen for the graphics, AppleALC for the sound, RealtekRTL8111 for the network, and a map of its USB ports" src="docs/images/feature-build-light.webp" width="440">
</picture>

Drivers and settings for your PC, a map of its USB ports, and the Mac model that fits best. Everything is downloaded while it builds and checked by OpenCore's own program.

<br clear="right">

### Makes the installer drive

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/feature-usb-dark.webp">
  <img align="right" alt="A USB stick with macOS Sequoia, straight from Apple. Every file is read back" src="docs/images/feature-usb-light.webp" width="440">
</picture>

It gets the installer from Apple and writes the USB stick. All of macOS can go on it too, for a PC without internet, and that worked in a virtual PC, but nobody has finished it on a real one yet. External hard drives and SSDs work once you allow them in Settings.

<br clear="right">

### Finds out why macOS did not start

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/feature-why-dark.webp">
  <img align="right" alt="One line stands out in a long start log: a driver can't be found. Hackbook offers the repair" src="docs/images/feature-why-light.webp" width="440">
</picture>

OpenCore writes down what happens at every start. Hackbook reads that and says in plain words how far it came. If the reason is clear, it offers the repair.

<br clear="right">

### What did the screen show last?

What OpenCore writes down ends when macOS takes over. If the start stops after that, choose the picture that looks like your screen, and type the last line if you can read it. Hackbook then suggests one change after the other, and remembers what did not help.

<p>
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/help-dark.webp">
  <img alt="The page What did the screen show last? with eight small pictures: text that ends at EXITBS, text that stopped, a circle with a line, Still waiting for root device, a bar that stands still, a black screen, a restart, and text with the word panic. Below them is a field for the last line" src="docs/images/help-light.webp" width="100%">
</picture>
</p>

### And the small things that stop people

- **The BIOS**, the settings of the PC itself. The guide lists what to change. If your PC allows it, one button restarts it right into the BIOS, and afterwards Hackbook looks whether Secure Boot is off. Does the PC have Windows? Have your [recovery key](https://aka.ms/myrecoverykey) ready first, because Windows may ask for it after a change.
- **Sound over HDMI.** On PCs with Intel graphics, Hackbook sets the sockets up for sound where it can measure them. For the others there is a change to try, up to macOS Sequoia.
- **Touchpads.** Many ThinkPads, and laptops with Intel processors of the 11th to 14th generation, get the driver that fits their touchpad. If a ThinkPad does not work well with it, there is a way back to a simpler one.
- **Sleep.** If a laptop has no deep sleep that macOS can use, the check says so before you install.
- **Telling others.** A button fills in a short report about your PC, without serial numbers. You read it first, and only you send it.

Nobody has tried these five or the question about the screen on a real PC yet.

There is more for people who like to look deeper: an editor that explains every setting and finds mistakes, and [`hackbook-cli`](docs/ai-agents.md) for a terminal. [What is new in the latest version](https://github.com/aalmamunsikder/hackbook/releases/latest)

## Your Hackintosh

A hackintosh is a PC that runs macOS. Hackbook runs there too. Double-click **Open Hackbook** on your USB stick. It checks what works, says which updates fit your PC, helps with sound and sleep, and keeps copies of the startup files, so you can go back.

<p>
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/hackintosh-dark.webp">
  <img alt="Hackbook inside macOS: four of seven parts work, and sleep needs a look, because the PC woke up by itself three times last night" src="docs/images/hackintosh-light.webp" width="100%">
</picture>
</p>

Nobody has tried this part on a real hackintosh yet. The picture shows a made-up PC. [How it works](docs/your-hackintosh.md)

## Let an AI agent help

You can connect Hackbook to Claude, ChatGPT, OpenCode or another AI agent (through MCP). The agent can then read what happened at the start, find the fault and repair the files, and it is told to ask you before it saves anything.

<p>
<picture>
  <source media="(prefers-reduced-motion: reduce) and (prefers-color-scheme: dark)" srcset="docs/images/demo-agent-dark-still.webp">
  <source media="(prefers-reduced-motion: reduce)" srcset="docs/images/demo-agent-light-still.webp">
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/demo-agent-dark.webp">
  <img alt="Demo: the macOS installer is missing in the start menu. Claude reads the start log with Hackbook, finds two faults, asks, and repairs the files. Then the installer is there" src="docs/images/demo-agent-light.webp" width="100%">
</picture>
</p>

<sub>An illustration with an example conversation, not a recording. The log, the two faults and the repair are what Hackbook really answers on a made-up PC in <a href="app/tests/agent.py">our tests</a>. <a href="docs/ai-agents.md#an-example-with-chatgpt">The same with ChatGPT</a></sub>

Connect it once, for Claude, ChatGPT or OpenCode:

```bash
claude mcp add --scope user hackbook -- hackbook-cli mcp
```

```bash
codex mcp add hackbook -- hackbook-cli mcp
```

```bash
opencode mcp add hackbook --global -- hackbook-cli mcp
```

Through Hackbook, an agent can't erase a drive and never sees your serial numbers. [How it works, and how to set up other agents](docs/ai-agents.md)

## Safe by design

- **Nothing is erased without your yes.** You see the drive's name, size and what is on it first. The drive that your system runs from is never offered.
- **Every change to the startup files can be undone.** The files from before are kept.
- **Your PC's data stays with you.** There is no account and no tracking. Hackbook goes online for downloads, from GitHub and from Apple, and once a day it asks GitHub whether there is a new version. You can turn that off in Settings.
- **It doesn't promise.** What nobody has tested is called untested.

## Coming in 1.6

<p>
<img alt="Coming in 1.6: our own driver for AMD graphics. Radeon RX 6000: written, but no real card has run it yet. Radeon RX 7000: just begun. Radeon RX 9000: after the RX 7000. The goal of 1.6: stable, from end to end" src="docs/images/next.webp" width="100%">
</p>

macOS has no driver for many newer Radeon cards. We are writing one for all of them, free and open source like the rest. The first part, for the RX 6000, is in 1.5.1 as a test. Version 1.6.0 brings the driver for the others, and the versions after it, still in 1.6, make it stable. This is a plan, without a date, so please don't buy a card because of it yet. The graphics inside newer Ryzen processors are a goal for later.

Do you have one of the RX 6000 cards that macOS leaves out, such as the RX 6400, 6500 XT, 6700 XT or 6750 XT? Hackbook adds our test driver for them. [Tell us what you see](https://github.com/aalmamunsikder/hackbook-radeon/issues/new/choose). A black screen helps too.

## Take part

What helps most is a report from a real PC, whether macOS started or not. The button **Tell Others How It Went...** in Hackbook fills in most of it. [How to report and how to contribute](CONTRIBUTING.md)

To change Hackbook, [build it yourself](docs/building.md).

## Thanks

Hackbook stands on the work of others: [OpenCore](https://github.com/acidanthera/OpenCorePkg) and many drivers by [acidanthera](https://github.com/acidanthera), the guides by [Dortania](https://dortania.github.io/), [OpCore Simplify](https://github.com/lzhoang2801/OpCore-Simplify) by lzhoang2801, which gave the idea, [USBToolBox](https://github.com/USBToolBox/tool), [OCAT](https://github.com/ic005k/OCAuxiliaryTools) and the authors of every driver it downloads. The part of Hackbook that decides and builds is our own. [All sources and licences](THIRD_PARTY.md)

## Licence

[BSD 3-Clause](LICENSE) for our own work. Pictures of macOS versions belong to Apple and are not covered by it.

Apple's licence allows macOS only on Apple computers. Whether you may use it on your PC is for you to decide. Hackbook contains no part of macOS. It is not connected to Apple, Anthropic or OpenAI, and their names and marks are theirs.
