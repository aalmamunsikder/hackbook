# Get started

You need the PC, a USB stick that may be erased, and internet for the downloads. 4 GB are enough for the stick. For an installation without internet it has to have 16 or 32 GB. You start with Hackbook on Windows or Linux. The file for macOS is for later, when macOS runs on the PC. Get it from the [download page](https://gethackbook.github.io/download/) or from [GitHub](https://github.com/aalmamunsikder/hackbook/releases/latest), or [build it yourself](building.md).

Does your system warn you about the file? [This is why, and what you can do](#if-your-system-warns-you).

> [!WARNING]
> Installing a system can cost you your files if you choose the wrong drive. **Make a backup first**, on a drive that you then unplug.

![Hackbook after the check of a PC](images/app/check-light.webp)

## 1. Check this PC

Hackbook reads which parts your PC has. It changes nothing. Then it says whether macOS can run, and what won't work, for example a Wi-Fi card or a second graphics chip. Click a part to read more. If a laptop has no deep sleep that macOS can use, it says that here too.

If the answer is no, it says which part is the reason. If two graphics chips can show macOS, you can choose which one it uses.

You can also look at another PC: **Open a Report** takes a report that Hackbook saved there, or the `Report.json` of Hardware Sniffer, which OpCore Simplify uses. The startup files themselves have to be made on the PC they are for.

## 2. Choose macOS

It marks the version that fits best. Newer is not always better: an older version can support more of your parts.

Choose the drive for macOS here too. A second, empty drive is the safest choice. If you choose the one with Windows on it, Hackbook asks you again.

## 3. Build

It gets OpenCore and the drivers and puts them together with settings for your parts. Linux may ask for your password, because the hardware tables of a PC are protected there. OpenCore's own checking program has the last word.

Your files are kept in one folder. **Don't share them**, because they hold serial numbers.

**USB ports.** macOS can use only 15 ports of each USB controller. Hackbook makes a map of the right ones. If the BIOS of your PC names its sockets, this happens by itself. While Hackbook is open, it also remembers which sockets you use, and those come first. On a PC with very many sockets, a few that you have never used can be slower in macOS, and Hackbook tells you which kind. If the BIOS does not name them, you plug a stick into each socket once, or skip that and do it later.

**Choose them yourself.** *Choose Yourself...* on the page USB Ports shows every socket in a table. Plug a stick in, and its row lights up. Give the socket a name, say what plug it is, and turn it on or off. Hackbook counts to 15 with you. What is off does nothing in macOS, although the start menu still reacts to it, so keep a socket on for your keyboard and for the installer stick. *Use Automatic* lets Hackbook choose again. Later you find the page in **Open Last Files**, under **If it does not start**.

Nothing lifts the limit of 15 safely. If you need more fast sockets, a USB hub counts as one, and a USB card that works in macOS brings 15 ports of its own.

## 4. Make the USB stick

First you choose how to install macOS. **With a network cable and good internet, take the way with internet:** the stick is made faster, and a small one is enough. **If your internet often breaks, or the PC has only Wi-Fi, take the way without internet.** In a virtual PC it went from the start menu to the desktop in 50 minutes. Nobody has finished it on a real PC yet.

| | With internet on the PC | Without internet |
|---|---|---|
| Download now | Under 1 GB | All of macOS, 13 to 20 GB |
| USB stick | 4 GB | 16 GB, and 32 GB from Sonoma on |
| While it installs | The PC needs a network cable, or Wi-Fi that works in the installer | No internet |
| For | High Sierra to Tahoe | Big Sur to Tahoe |

Both come straight from Apple. You can stop the download, and it goes on from there next time.

Did you make a stick "Without internet" with Hackbook 1.3.0 or older? Make it again with the newest version. On the old one, macOS says that the installer is damaged.

Hackbook then shows the sticks that fit. **Everything on the one you choose is erased**, after you say yes. Every file is read back and compared.

Windows asks once whether Hackbook may make changes: choose Yes, because only administrators can erase drives there. Writing the stick on Windows was only tried in tests so far, not on a real PC. Linux asks for your password only if all of macOS goes on the stick.

To use an external hard drive or SSD, allow it in Settings first.

## 5. Install

The guide lists the BIOS settings for your PC. The same guide is on the stick as `START HERE.html`, so you can open it on your phone or another PC.

> [!WARNING]
> **Does the PC have Windows?** Before you change anything in the BIOS, look up your [recovery key](https://aka.ms/myrecoverykey) and write it down. Many PCs encrypt the drive with Windows, and after a change in the BIOS Windows may ask for this key. Without it you can't get to your files.

1. Change the BIOS settings. **Restart into the BIOS...** brings you right there, if your PC allows it. If not, Hackbook shows the key to press. Take a photo of each setting before you change it.
2. Start the PC from the stick: turn it on and tap the key for the list of drives again and again, until the list appears. The guide names the key for your PC if Hackbook knows its maker. Often it is F12, F11, F9, F8 or Esc. Choose the stick, and then the macOS installer.
   If you had to turn off RAID or Intel VMD, Windows may not start with the new setting. So start from the stick right after you save the BIOS, and don't go back to Windows in between.
3. In Disk Utility, choose **View**, then **Show All Devices**, so that you see every drive. Erase **only** the one for macOS. Compare the name and the size with the drive that you chose in step 2 of this page. If you are not sure, stop and turn the PC off: nothing is lost until you erase. It is safest to unplug the other drives before, if you can.
4. Install. The PC restarts a few times. Each time, choose the stick again. In the menu, take **macOS Installer**, and when it is gone, **macOS**. Hackbook's menu has usually chosen the right one already, so you only press Enter. Don't take **Install macOS** again.

If you used the button and open Hackbook again within an hour, it looks whether Secure Boot is off, if the PC tells it. It can't see the other settings, so compare them with the list. Nobody has tried the button on a real PC yet.

With internet, the rest of macOS comes from Apple during step 4. That can take several hours, and a network cable is best. If the internet goes away for a moment, Apple's installer stops with an error such as `PKDownloadError`. Choose OK and start step 4 again. The download then begins again too. If your internet often breaks, make a stick "Without internet": Hackbook's own download waits and goes on.

Without internet, close Disk Utility after step 3 and choose Utilities, then Terminal. Type this line and press Return:

```
/Volumes/Hackbook/go
```

Lines with the word `failed` are normal here. The installer opens after a minute. This worked in a virtual PC, but nobody has done it on a real one yet. If it does not open, take a photo of the screen and [tell us](../CONTRIBUTING.md).

## After that

Hackbook asks at its next start whether macOS started. If it did not, go on with [If macOS does not start](if-macos-does-not-start.md).

If it did, the page **After Installing** goes through seven things with you: picture, sound, Wi-Fi and Bluetooth, USB sockets, sleep, the Apple Account and the start without the stick. Say what works. For the rest, Hackbook offers what helps, for example other sound settings that it writes right on the stick, or a change for screens without sound over HDMI. The same list is on the stick as `CHECK IN MACOS.html`.

It is easier with Hackbook in macOS: double-click `Open Hackbook` on the stick. It checks most of this by itself, and helps later with updates, repairs and copies of the startup files. Nobody has tried it on a real hackintosh yet. [When macOS runs](your-hackintosh.md)

Some graphics cards need one more step, because Apple removed their driver or never made one. Hackbook then says so and shows each click. Double-click `Set up the graphics` on the stick to begin.

At first, macOS starts only with the stick. When everything works, open the stick **in macOS** and double-click `Start without the stick`. It copies the startup files to the small start area of the drive with macOS, and compares every file. On the drive, the start menu waits 20 seconds and then starts macOS by itself. This worked in a virtual PC, but nobody has tried it on a real one yet, so keep the stick for emergencies. A stick made with Hackbook 0.1.0 doesn't have this file yet: build again and update the stick.

**Is Windows or Linux on the same drive?** Its files stay as they are. The PC only has to learn that macOS is there too. Nobody has tried this way on a real PC yet, so have a backup and your recovery key ready:

1. Start Windows or Linux, open Hackbook, and go to **After Installing**.
2. Open **Start without the stick** and choose **No, It Doesn't**.
3. Choose **Try Once...**. Only the next start is different. If it goes wrong, turn the PC off and on, and your other system starts.
4. If macOS started, come back and choose **Every Time...**. From then on the start menu comes first, with macOS and Windows in it. Linux is not always in that menu: then use the key for the list of drives.

**Take Out...** on the same page puts everything back. If Windows encrypts your drive, it may ask for the [recovery key](https://aka.ms/myrecoverykey) once. This way needs a PC that starts with UEFI.

If the drive already has another OpenCore or Clover, Hackbook changes nothing and says so.

## A newer OpenCore

Open your startup files with **Edit Startup Files...**. If there is a newer OpenCore, the first page says so. **Update...** changes OpenCore and the drivers together, keeps your settings and keeps the version from before. Do it on the stick first and start from it once. If everything works, open `Start without the stick` in macOS again.

If everything works already, you don't have to update. Nobody has tried an update on a real hackintosh yet.

## If your system warns you

- **On Windows:** choose **More info**, then **Run anyway**.
- **On macOS:** choose **Done**, and then **Open Anyway** in System Settings > Privacy & Security.

Do that only if the file came from the right place. The only right places are the [releases on GitHub](https://github.com/aalmamunsikder/hackbook/releases/latest) and the [download page](https://gethackbook.github.io/download/), which leads to the same files.

Why the warning? Hackbook is free, and it is not registered with Microsoft or Apple. A program that is registered has a signature, which proves who made it and usually costs money. Without it, Windows and macOS can't tell who made Hackbook. The warning does not say that something bad was found, and it does not say that everything is fine either.

### Windows says it does not know Hackbook

Your browser may say that the file is not often downloaded. Choose **Keep** there. In Edge, point at the file in the list of downloads, choose the three dots, then **Keep**, and if it asks once more, **Show more** and **Keep anyway**. The words can be a little different in your version. When you open it, a blue window says **Windows protected your PC**:

1. Click **More info**.
2. Look at the name of the file. It should be the one that you have just downloaded.
3. Click **Run anyway**.

If Windows or another program says that it found a virus, don't go on. [Tell us](https://github.com/aalmamunsikder/hackbook/issues/new/choose) the exact words and the version of Hackbook.

### Compare the checksum

A checksum is a long number that belongs to exactly one file. If yours is the same as the one on GitHub, your file is complete and nobody changed it on the way.

1. Open `SHA256SUMS.txt` from the [release on GitHub](https://github.com/aalmamunsikder/hackbook/releases/latest). It has one line for each file.
2. Let your PC work out the number of your file, in the folder where it is:
   - **Windows:** right-click an empty place in the folder, choose **Open in Terminal**, type this line and press Enter. On Windows 10, hold Shift while you right-click and choose **Open PowerShell window here**.
     ```
     Get-FileHash .\Hackbook* | Format-List
     ```
   - **Linux:** open a terminal in the folder and type:
     ```
     sha256sum hackbook*
     ```
   - **macOS:** open Terminal and type:
     ```
     shasum -a 256 ~/Downloads/Hackbook*.zip
     ```
     If it finds no such file, Safari has unpacked it already. The `.zip` is then in the Trash: move it back to Downloads.
3. Compare the whole number with the line of your file. Large and small letters don't matter. If it is different, delete the file and download it again.

### If the button Run anyway is missing

Then it is probably **Smart App Control**, a part of Windows 11. It blocks programs that are not signed and that Microsoft does not know, and [it has no exception for a single program](https://support.microsoft.com/en-us/windows/security/threat-malware-protection/smart-app-control-frequently-asked-questions). The `.zip` without installer is not signed either, so it does not help. You can see if it is on in **Windows Security**, under **App & browser control**.

Please don't turn this protection off for Hackbook. It protects you from other programs too. What you can do:

- **Use Linux on the same PC**, if you have it there. Hackbook does the same there. It has to be the same PC, because the startup files are made on the PC they are for. A Linux that runs from its own USB stick, without being installed, may do too, but nobody has tried that yet.
- **Wait.** Hackbook has no signature for Windows yet, and we can't promise a date. The [releases](https://github.com/aalmamunsikder/hackbook/releases) will say so when it has one.

On a PC from work or school, the people who look after it can block programs too. Ask them, and don't look for a way around it.

### Linux

Some software centers say that a package comes from somebody else or may not be safe, because it is not from the shop of your system. If the file is from the page above, you can go on. In a terminal it works like this, in the folder with the file:

| Your system | Command |
|---|---|
| Ubuntu, Debian, Linux Mint | `sudo apt install ./hackbook-*.deb` |
| Fedora and similar | `sudo dnf install ./hackbook-*.rpm` |

The `.tar.gz` needs no installation: unpack it and open `hackbook`.

### macOS

macOS says that it can't check the app, because it is not registered with Apple. Close the message with **Done**, open **System Settings > Privacy & Security**, scroll down to Security and choose **Open Anyway**. macOS asks only the first time. If you use **Open Hackbook** on your stick, it compares the checksum for you.
