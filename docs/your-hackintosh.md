# When macOS runs

Hackbook also runs inside macOS, on the PC that it has set up. There it looks after the hackintosh: it checks the parts, tells you which updates fit, repairs what does not work and keeps copies of the startup files.

It works with every hackintosh that starts with OpenCore, also with one that you have made in another way. It needs macOS Catalina 10.15 or newer. For High Sierra and Mojave, use Hackbook in Windows or Linux.

![The first page of Hackbook in macOS](images/app/hackintosh-light.webp)

## Open it

Double-click **Open Hackbook** on your USB stick. It gets the newest Hackbook from GitHub, checks it, puts it into Applications and opens it. Sticks from before version 1.3 don't have this file: build again and update the stick.

You can also get `Hackbook-…-macos-x64.zip` from the [releases](https://github.com/aalmamunsikder/hackbook/releases/latest). macOS then says that it can't check the app, because Hackbook is free and not registered with Apple. Close the message with **Done**, open **System Settings > Privacy & Security**, scroll down to Security and choose **Open Anyway**. macOS asks only the first time.

## The pages

| Page | What it is for |
|---|---|
| Overview | Seven parts: picture, sound, Wi-Fi and Bluetooth, USB sockets, sleep, Apple Account and the start without the stick. Hackbook checks what it can by itself and asks you about the rest. |
| Updates | OpenCore, drivers and macOS, compared with the parts of your PC. Hackbook says when it is better to wait. It never starts an update of macOS. |
| Startup | How long the start menu waits, how it looks, and whether it keeps a log. If your files have another look, you can switch to Hackbook's own one there, and back. |
| Repairs | You choose what is wrong. Hackbook looks for the reason and offers one thing at a time. |
| Backups | Copies of the startup files from before every change, and which of them have started macOS. |

The [editor](getting-started.md) is there too, for everything else.

![Updates that fit the PC, and a newer macOS where it is better to wait](images/app/updates-light.webp)

![What woke the PC at night, and a repair to try on the stick first](images/app/sleep-light.webp)

## How changes are made

- The startup files are in a protected place, so macOS asks for your password. Hackbook never sees it.
- Before every change, Hackbook makes a copy. In **Backups** you can go back to each of them.
- If your USB stick is plugged in, a repair goes on the stick first. Start from it and see if it helps. Then Hackbook makes the same change on the drive.
- The copies hold the serial numbers of your PC. Don't share them.

## If macOS does not start any more

Start from your USB stick, open Hackbook and go back in **Backups**. If the stick does not start either, open Hackbook in Windows or Linux and read [If macOS does not start](if-macos-does-not-start.md).
