# If macOS does not start

It often takes more than one try. Nothing is broken, and you don't need to begin again.

![The page that finds out why macOS did not start](images/app/why-light.webp)

## Let Hackbook look

1. Turn the PC off, start your usual system and plug the installer drive in again. That is the USB stick, or the external drive, that you started from.
2. Open Hackbook and choose **Find Out Why...**.
3. It reads the log that OpenCore wrote on the drive. If the reason is clear, one button repairs it. If not, it offers things to try, the most likely one first.
4. Start from the drive again.

The version from before is always kept, so a try that made it worse can be taken back.

## If the log has no answer

OpenCore's log ends when macOS takes over, after a good start too. If the installer appeared, all is well: choose **None of These** and then **The installer appeared**, and change nothing. If the start stops after that, Hackbook can't see the reason, but you can. It then asks: **What did the screen show last?**

<p>
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="images/cards-dark.webp">
  <img alt="Eight small pictures of a screen: text that ends at EXITBS, text that stopped, a circle with a line, Still waiting for root device, a bar that stands still, a black screen, a restart, and text with the word panic" src="images/cards-light.webp" width="560">
</picture>
</p>

1. Choose the picture that looks most like your screen. If you can read the last line, type it too. It says more than the picture. A photo of the screen helps.
2. Hackbook shows **one** change to try and what comes after it. Some it makes in the startup files. Others only you can make, for example another USB socket or a setting in the BIOS. **Restart into the BIOS...** brings you there, if your PC allows it.
3. Start from the drive again and come back.
4. If it still stops, open Hackbook and plug the drive in again. After a change that Hackbook made, answer the question about the screen once more. Hackbook compares: a change that helped stays, and otherwise the next one takes its place. After something that you did yourself, choose **It Did Not Help**, or **Choose...** beside **It shows something else now?** if the screen has changed. That is often a step forward.

The order comes from [Dortania's guide](https://dortania.github.io/OpenCore-Install-Guide/troubleshooting/troubleshooting.html), Apple and the manual of OpenCore. Nobody has gone this way with Hackbook on a real PC yet.

If nothing fits, **None of These** leads on, for example to [an AI agent](ai-agents.md) that can look at your photo.

In short:

| What you see | What to do |
|---|---|
| The installer is not in the menu | Let Hackbook read the USB stick, as above. It finds out if the stick was not finished or a file is missing |
| The text ends with `EXITBS:START` | Choose this picture in Hackbook. It suggests the changes in order. The usual reasons are settings for memory and the clock of the processor (on some laptops the driver CpuTscSync helps) |
| The text stops in the middle | Take a photo, choose this picture and type the last line. Unplug everything that you don't need. In the BIOS, a setting with the name **Above 4G Decoding** can be the reason |
| **Still waiting for root device**, or a circle with a line through it | macOS does not find its drive. Plug the USB stick into another socket, directly on the PC and not into a hub. If you have chosen the USB ports yourself, use one that you left on |
| Disk Utility does not show the drive | Often RAID or Intel VMD is still on in the BIOS. On many Acer laptops this setting is hidden: press Ctrl and S on the page **Main** of the BIOS, and it appears |
| Windows says **You need to format the disk** | Choose **Cancel**. Windows can't read the drive of macOS and takes it for empty. Formatting would delete macOS |
| A black screen after the text | Plug the screen into another socket. If the PC has a graphics card, use the sockets on the card |
| A black screen after the text, with a Radeon RX 6300 to 6500 XT, RX 6700 or RX 6750 | These cards run with our test driver. In Hackbook, open your startup files and turn on **A plain picture, without the Radeon driver**. Then [tell us](https://github.com/aalmamunsikder/hackbook-radeon/issues/new/choose) what you saw |
| A bar that stands still, or a restart | Choose this picture in Hackbook. It can turn on text at the start, so that the screen shows more |
| Text with the word `panic`, or a screen full of driver names | macOS has crashed. Start from the stick once more, wait for the start menu, turn the PC off and plug the stick in here: the reason is then on it, if your PC has kept it. Files from Hackbook 1.4.0 and older can't save it yet. Choose this picture, and Hackbook changes that first. If you can read the line with `panic`, you can also type it. The names of drivers at the end are only a list, and none of them is to blame |
| macOS runs, but the PC wakes up right after you put it to sleep | Try the change **Only the power button wakes the PC**, if Hackbook offers it for your PC |
| macOS runs, but the PC does not wake up after a long sleep | Open **Sleep** in [Hackbook inside macOS](your-hackintosh.md#sleep) |

Hackbook adds CpuTscSync by itself where we know that a PC needs it, and that is not every one. If you added it by hand and then build new files, look whether it is still there.

## Tell us

Choose **Tell Others How It Went...**, also if macOS still does not start. Hackbook fills in what it knows, without serial numbers, and only you send it. Then the next person with this PC doesn't have to search. [More about reports](../CONTRIBUTING.md)

## In a terminal

```bash
hackbook-cli read-start-logs
```

```bash
hackbook-cli look-at-files
```

```bash
hackbook-cli what-to-try --seen root --last-line "Still waiting for root device"
```

Without `--seen`, the last command lists every change that Hackbook knows for this PC. [All words for `--seen`](ai-agents.md#when-the-log-ends-too-early)
