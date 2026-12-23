# Get started

You need the PC, a USB stick that may be erased, and internet. Hackbook runs on Linux and Windows. Get it from the [Releases page](https://github.com/aalmamunsikder/hackbook/releases), or [build it yourself](building.md).

> [!WARNING]
> Installing a system can cost you your files if you choose the wrong drive. **Make a backup first**, on a drive that you then unplug.

![Hackbook after the check of a PC](images/app/check-light.webp)

## 1. Check this PC

Hackbook reads which parts your PC has. It changes nothing. Then it says whether macOS can run, and what won't work, for example a Wi-Fi card or a second graphics chip. Click a part to read more.

If the answer is no, it says which part is the reason.

## 2. Choose macOS

It marks the version that fits best. Newer is not always better: an older version can support more of your parts.

Choose the drive for macOS here too. A second, empty drive is the safest choice. If you choose the one with Windows on it, Hackbook asks you again.

## 3. Build

It gets OpenCore and the drivers and puts them together with settings for your parts. Linux may ask for your password, because the hardware tables of a PC are protected there. OpenCore's own checking program has the last word.

Your files are kept in one folder. **Don't share them**, because they hold serial numbers.

**USB ports.** macOS can use only a limited number of ports. In the port check, you plug a stick into each socket once, and Hackbook makes the map. You can do this later.

## 4. Make the USB stick

Hackbook shows the sticks that fit. **Everything on the one you choose is erased**, after you say yes. It then gets the installer from Apple and writes both to the stick. Windows asks once whether Hackbook may make changes: choose Yes, because only administrators can erase drives there.

To use an external hard drive or SSD, allow it in Settings first.

## 5. Install

The guide lists the BIOS settings for your PC. The same guide is on the stick as `START HERE.html`, so you can open it on your phone or another PC.

1. Change the BIOS settings.
2. Start the PC from the stick and choose the macOS installer.
3. In Disk Utility, erase **only** the drive for macOS.
4. Install. The PC restarts a few times. Choose the installer or the new drive each time the menu appears.

The rest of macOS comes from Apple during the installation, so you need internet there. A network cable or a supported Wi-Fi card is best.

## After that

Hackbook asks at its next start whether macOS started. If it did not, go on with [If macOS does not start](if-macos-does-not-start.md).
