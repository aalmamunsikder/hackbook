# Get started

You need the PC, a USB stick that may be erased, and internet for the downloads. 4 GB are enough for the stick. For an installation without internet it has to have 16 or 32 GB. Hackbook runs on Linux and Windows. Get it from the [Releases page](https://github.com/aalmamunsikder/hackbook/releases), or [build it yourself](building.md).

> [!WARNING]
> Installing a system can cost you your files if you choose the wrong drive. **Make a backup first**, on a drive that you then unplug.

![Hackbook after the check of a PC](images/app/check-light.webp)

## 1. Check this PC

Hackbook reads which parts your PC has. It changes nothing. Then it says whether macOS can run, and what won't work, for example a Wi-Fi card or a second graphics chip. Click a part to read more.

If the answer is no, it says which part is the reason. If two graphics chips can show macOS, you can choose which one it uses.

You can also look at another PC: **Open a Report** takes a report that Hackbook saved there, or the `Report.json` of Hardware Sniffer, which OpCore Simplify uses. The startup files themselves have to be made on the PC they are for.

## 2. Choose macOS

It marks the version that fits best. Newer is not always better: an older version can support more of your parts.

Choose the drive for macOS here too. A second, empty drive is the safest choice. If you choose the one with Windows on it, Hackbook asks you again.

## 3. Build

It gets OpenCore and the drivers and puts them together with settings for your parts. Linux may ask for your password, because the hardware tables of a PC are protected there. OpenCore's own checking program has the last word.

Your files are kept in one folder. **Don't share them**, because they hold serial numbers.

**USB ports.** macOS can use only 15 ports of each USB controller. Hackbook makes a map of the right ones. If the BIOS of your PC names its sockets, this happens by itself. While Hackbook is open, it also remembers which sockets you use, and those come first. On a PC with very many sockets, a few that you have never used can be slower in macOS, and Hackbook tells you which kind. If the BIOS does not name them, you plug a stick into each socket once, or skip that and do it later.

Nothing lifts the limit of 15 safely. If you need more fast sockets, a USB hub counts as one, and a USB card that works in macOS brings 15 ports of its own.

## 4. Make the USB stick

First you choose how to install macOS:

| | With internet on the PC | Without internet |
|---|---|---|
| Download now | Under 1 GB | All of macOS, 13 to 20 GB |
| USB stick | 4 GB | 16 GB, and 32 GB from Sonoma on |
| While it installs | The PC needs a network cable, or Wi-Fi that works in the installer | No internet |
| For | High Sierra to Tahoe | Big Sur to Tahoe |

Both come straight from Apple. You can stop the download, and it goes on from there next time.

Hackbook then shows the sticks that fit. **Everything on the one you choose is erased**, after you say yes. Every file is read back and compared.

Windows asks once whether Hackbook may make changes: choose Yes, because only administrators can erase drives there. Linux asks for your password only if all of macOS goes on the stick.

To use an external hard drive or SSD, allow it in Settings first.

## 5. Install

The guide lists the BIOS settings for your PC. The same guide is on the stick as `START HERE.html`, so you can open it on your phone or another PC.

1. Change the BIOS settings.
2. Start the PC from the stick and choose the macOS installer.
3. In Disk Utility, erase **only** the drive for macOS.
4. Install. The PC restarts a few times. Choose the installer or the new drive each time the menu appears.

With internet, the rest of macOS comes from Apple during step 4. A network cable is best.

Without internet, close Disk Utility after step 3 and choose Utilities, then Terminal. Type this line and press Return:

```
/Volumes/Hackbook/go
```

The installer opens after a minute.

## After that

Hackbook asks at its next start whether macOS started. If it did not, go on with [If macOS does not start](if-macos-does-not-start.md).

If it did, the page **After Installing** goes through seven things with you: picture, sound, Wi-Fi and Bluetooth, USB sockets, sleep, the Apple Account and the start without the stick. Say what works. For the rest, Hackbook offers what helps, for example other sound settings that it writes right on the stick. The same list is on the stick as `CHECK IN MACOS.html`.

It is easier with Hackbook in macOS: double-click `Open Hackbook` on the stick. It checks most of this by itself, and helps later with updates, repairs and copies of the startup files. [When macOS runs](your-hackintosh.md)

Some graphics cards need one more step, because Apple removed their driver or never made one. Hackbook then says so and shows each click. Double-click `Set up the graphics` on the stick to begin.

At first, macOS starts only with the stick. When everything works, open the stick **in macOS** and double-click `Start without the stick`. It copies the startup files to the small start area of the drive with macOS, and compares every file. Keep the stick for emergencies. A stick made with Hackbook 0.1.0 doesn't have this file yet: build again and update the stick.

**Is Windows or Linux on the same drive?** Its files stay as they are. The PC only has to learn that macOS is there too:

1. Start Windows or Linux, open Hackbook, and go to **After Installing**.
2. Open **Start without the stick** and choose **No, It Doesn't**.
3. Choose **Try Once...**. Only the next start is different. If it goes wrong, turn the PC off and on, and your other system starts.
4. If macOS started, come back and choose **Every Time...**. From then on the start menu comes first, with macOS and Windows in it. Linux is not always in that menu: then use the key for the list of drives.

**Take Out...** on the same page puts everything back. If Windows encrypts your drive, have the [recovery key](https://aka.ms/myrecoverykey) ready, because Windows may ask for it once. This way needs a PC that starts with UEFI.

If the drive already has another OpenCore or Clover, Hackbook changes nothing and says so.

## A newer OpenCore

Open your startup files with **Edit Startup Files...**. If there is a newer OpenCore, the first page says so. **Update...** changes OpenCore and the drivers together, keeps your settings and keeps the version from before. Do it on the stick first and start from it once. If everything works, open `Start without the stick` in macOS again.

If everything works already, you don't have to update.
