# If macOS does not start

It often takes more than one try. Nothing is broken, and you don't need to begin again.

![The page that finds out why macOS did not start](images/app/why-light.webp)

## Let Hackbook look

1. Turn the PC off, start your usual system and plug the installer drive in again.
2. Open Hackbook and choose **Find Out Why...**.
3. It reads the log that OpenCore wrote on the drive. If the reason is clear, one button repairs it. If not, it offers things to try, the most likely one first.
4. Start from the drive again.

The version from before is always kept, so a try that made it worse can be taken back.

## If the log has no answer

OpenCore's log ends when macOS takes over. If the screen stops after that, take a photo of the last lines and compare them with [Dortania's list of problems](https://dortania.github.io/OpenCore-Install-Guide/troubleshooting/troubleshooting.html).

| What you see | Look at |
|---|---|
| The installer is not in the menu | The drive was not finished, or a driver is missing. Hackbook finds both |
| It stops at `EXITBS:START` | Settings for memory, or the processor's clock. On some laptops the driver **CpuTscSync** helps. Add it in the editor, or let an agent do it |
| It stops while the text runs | USB ports, graphics or a driver. The photo tells which |
| A black screen after the text | Graphics |
| macOS runs, but the PC wakes up right after you put it to sleep | The change **Only the power button wakes the PC**, if Hackbook offers it for your PC |

Hackbook adds CpuTscSync by itself where we know that a PC needs it, and that is not every one. If you added it by hand and then build new files, look whether it is still there.

## In a terminal

```bash
hackbook-cli read-start-logs
```

```bash
hackbook-cli look-at-files
```

```bash
hackbook-cli what-to-try
```

Or let [an AI agent](ai-agents.md) do it with you.

## Tell us

If you found what helped, please [report it](../CONTRIBUTING.md). Then the next person with this PC doesn't have to search.
