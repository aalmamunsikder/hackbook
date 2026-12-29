# When macOS runs

A hackintosh is a PC that runs macOS. Hackbook also runs there, on the PC that it has set up. It checks the parts, tells you which updates fit, repairs what does not work and keeps copies of the startup files.

Nobody has tried this on a real hackintosh yet. It works in our tests, with a stand-in for macOS. [What was tried](tested.md)

It is made for every hackintosh that starts with OpenCore, also with one that you have made in another way. It needs macOS Catalina 10.15 or newer. For High Sierra and Mojave, use Hackbook in Windows or Linux.

![The first page of Hackbook in macOS](images/app/hackintosh-light.webp)

## Open it

Double-click **Open Hackbook** on your USB stick. It gets the newest Hackbook from GitHub, checks it, puts it into Applications and opens it. Sticks from before version 1.3 don't have this file: build again and update the stick.

You can also get `Hackbook-…-macos-x64.zip` from the [releases](https://github.com/aalmamunsikder/hackbook/releases/latest). macOS then says that it can't check the app, because Hackbook is free and not registered with Apple. Close the message with **Done**, open **System Settings > Privacy & Security**, scroll down to Security and choose **Open Anyway**. macOS asks only the first time.

## The pages

| Page | What it is for |
|---|---|
| Overview | Seven parts: picture, sound, Wi-Fi and Bluetooth, USB sockets, sleep, Apple Account and the start without the stick. Hackbook checks what it can by itself and asks you about the rest. **Tell Others How It Went...** is here too. |
| Updates | OpenCore, drivers and macOS, compared with the parts of your PC. Hackbook says when it is better to wait. It never starts an update of macOS. |
| Startup | How long the start menu waits, how it looks, and whether it keeps a log. If your files have another look, you can switch to Hackbook's own one there, and back. |
| Repairs | You choose what is wrong. Hackbook looks for the reason and offers one thing at a time. |
| Backups | Copies of the startup files from before every change, and which of them have started macOS. Here you also bring the stick and the drive to the same files. |

The [editor](getting-started.md) is there too, for everything else.

An AI agent can help you here as well. **Repairs, Connect an AI Agent...** shows how to connect Claude, ChatGPT, OpenCode or another one. It has the same repairs as the window and is told to ask you before every change. [What it can do](ai-agents.md#on-your-hackintosh)

![Updates that fit the PC, and a newer macOS where it is better to wait](images/app/updates-light.webp)

![What woke the PC at night, and a repair to try on the stick first](images/app/sleep-light.webp)

## Sleep

Open **Repairs** and choose **It does not sleep well**. There are two different problems:

**It wakes up by itself.** Hackbook reads in the log of macOS what woke the PC, and offers a repair, for example that only the power button wakes it.

If the PC wakes up at once, Hackbook needs its hardware tables for the repair, and newer versions of macOS no longer give them out. So Hackbook 1.5.0 puts this repair into the startup files when it builds them, switched off, and here it only switches it on. Are your files older? Build them again in Windows or Linux on the same PC. Start that system from the PC's own start menu (F8, F11 or F12), not from the menu of OpenCore.

**It does not wake up.** During a long sleep, macOS can save its memory to the drive and turn the PC off. This is called hibernation, and many hackintoshes don't come back from it. macOS does not write down that it failed, so Hackbook can only show that no waking was written down. If you know that the PC did not wake up:

1. Choose **It Does Not Wake Up**, then **Change Sleep Settings...**. macOS asks for your password.
2. Let the PC sleep for a night. Save your work first.
3. Open Hackbook and say if it helped.

This changes up to three settings of macOS and not the startup files. Hackbook keeps the values from before, and **Undo** brings them back. One thing to know: if a laptop sleeps without hibernating and its battery runs empty, unsaved work is lost. On a PC without a battery, a power cut does the same.

Some laptops have only the light sleep of Windows, and macOS needs deep sleep. Hackbook says so in its check on Windows or Linux. Some BIOSes can turn deep sleep on. If yours can't, shut the PC down instead of closing the lid.

## From the stick to the drive

After a repair or with new startup files, the stick can have better files than the drive. Start macOS from the stick and see if everything works. Then open **Backups** and choose **Copy to the Drive...**. macOS then starts like that without the stick too.

The button is there only if macOS was started from the stick, with the files that are on it now, and if the files on the drive are different. The files from before are kept. **Update the Stick...** does the same in the other direction.

## How changes are made

- The startup files are in a protected place, so macOS asks for your password. Hackbook never sees it.
- Before every change, Hackbook makes a copy. In **Backups** you can go back to each of them.
- If your USB stick is plugged in, a repair goes on the stick first. Start from it and see if it helps. Then Hackbook makes the same change on the drive.
- The copies hold the serial numbers of your PC. Don't share them.

## If macOS does not start any more

Start from your USB stick, open Hackbook and go back in **Backups**. If the stick does not start either, open Hackbook in Windows or Linux and read [If macOS does not start](if-macos-does-not-start.md).
