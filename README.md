<p align="center"><img src="mac/Icon/AppIcon.svg" width="160" alt=""></p>

# Fwoop

Sends files, folders and text straight between your own computers, on the same network or at an address you choose.

<img src="mac/Icon/tour.png" alt="Four things Fwoop does. Copy on one Mac, then press Control-Option-V to paste on another. Drag a folder to the drop zone at the screen edge. Write a note that arrives as a file or on the other clipboard. See a transfer's percentage in the menu bar, with details in the menu.">

## Install on two Macs
1. Download the zip from [the latest release](https://github.com/adraffy/fwoop/releases/latest) and open it. It's for
   Macs with Apple silicon and macOS 13 or later. For an Intel Mac, [build it yourself](#build-it-yourself).
2. Move `Fwoop.app` to `/Applications` on each Mac before opening it. It isn't from a registered developer, so macOS
   blocks it at first: open it once, then choose Open Anyway in System Settings > Privacy & Security.
3. Click the F in the menu bar and choose **Pair** on both. Type or paste the code from one
   into the other. The window says what it's waiting for and closes itself once they're paired.
4. On both, choose **Allow Pasting From Here** and allow Fwoop.

## Windows
There's an early Windows app too, for 64-bit Windows 10 and 11. It isn't in a release yet, so you have to
[build it](#build-it-yourself). To set it up:

1. Put the whole `Fwoop` folder somewhere it can stay, and open `Fwoop.exe` in it. It isn't from a registered developer, so
   Windows may say it protected your PC: choose **More info**, then **Run anyway**.
2. When the firewall asks about `fwoop.exe`, allow it. Otherwise this PC can send and paste, but nothing can reach it.
3. The F is by the clock, or behind the arrow there. Drag it out to keep it in sight. The first time, the **Pair** window
   opens by itself.

It works like the Mac app, except that the shortcuts are Windows-Alt-V and Windows-Alt-N, and pasting in one step needs no
permission. For the command line, use `cli\fwoop.exe` in the same folder.

## Use
| Do this | Result |
|---|---|
| Copy on one Mac, press Control-Option-V on the other | Files land in the Finder folder you're looking at. Text becomes a text file there, and goes on your clipboard too. In other apps, it's pasted where you're typing. |
| Drag files to the drop zone at the screen edge | They arrive in Downloads. Change that with **Change Folder**, and move the zone with **Drop Zone**. |
| Press Control-Option-N | Type or paste a note or picture. It arrives as a file. With **Clipboard** chosen, it goes on the other clipboard. |
| Press Control-Option-N and choose **Shell** | What you type runs in a terminal on the other computer, once you've [allowed it there](#run-commands-on-another-computer). |

Nothing you have is lost. An exact copy of something that's already there isn't added again. Anything else with the
same name gets a number, like `report 2.pdf`. If you'd rather have the new one take its place, turn on
**Replace Existing Files**, and the old one goes to the Trash. Each computer has its own setting, for the files it
receives and the ones you paste into its Finder folders. If the Trash isn't available, both are kept.

If the other computer is asleep or out of reach, files and notes wait, and go once it's back. The top of the menu lists
them, and can cancel them. They wait for up to a week, even if you restart, and files are sent as they are by then. Text
for the other clipboard doesn't wait, because by then you might be using that clipboard for something else.

Only what's missing is sent. If the other computer already has most of a folder, Fwoop compares the two and sends
the files that changed. If the connection drops, it carries on from where it was. A paste
gives up after 2 minutes, but pasting again carries on. The part that arrived is kept in a hidden folder for a week.
Transfers under 10 MB start over instead. Both computers need this version; with an older one, everything is sent each time.

To paste in one step, choose **Enable One-Step Paste** and switch on Fwoop under Accessibility in System Settings.
Without it, Fwoop puts things on your clipboard and you press Command-V. You also do that if you switch apps
while it's fetching, or if it takes more than 5 seconds. Each new build needs this switched on again.

The menu lists your paired computers and shows a green dot beside each one it can reach on this network, or **Offline**.
Each one's submenu shows where it is, to help find out what's wrong.
The one with the checkmark is active: the shortcuts use it. To switch, choose **Make Active** under another one.

The menu bar icon shows how things are:

| Icon | Meaning |
|---|---|
| <picture><source media="(prefers-color-scheme: dark)" srcset="mac/Icon/menu/not-paired-dark.png"><img src="mac/Icon/menu/not-paired-light.png" width="32" alt="Striped F"></picture> | No computers paired yet |
| <picture><source media="(prefers-color-scheme: dark)" srcset="mac/Icon/menu/paired-dark.png"><img src="mac/Icon/menu/paired-light.png" width="32" alt="Solid F"></picture> | Paired and ready |
| <picture><source media="(prefers-color-scheme: dark)" srcset="mac/Icon/menu/moving-dark.png"><img src="mac/Icon/menu/moving-light.png" width="32" alt="F with moving lines"></picture> | Something is being sent or received. Larger transfers show a percentage beside it, and the menu shows the details. |
| <picture><source media="(prefers-color-scheme: dark)" srcset="mac/Icon/menu/problem-dark.png"><img src="mac/Icon/menu/problem-light.png" width="32" alt="F with an exclamation mark"></picture> | Something's wrong, such as macOS blocking the local network. Point at the icon to see what. |

A short fwoop goes up when something has been sent, and comes down when something arrives. Problems are silent. To turn
it off, uncheck **Sounds** in the menu.

If macOS is blocking the local network, the menu grays out what can't work and offers **Allow Local Network**.
Computers that have an address stay usable. A note that doesn't send comes back, so you don't lose it.

If macOS won't let Fwoop use Downloads, files go to a `Fwoop` folder in your home folder instead.

To see if there's a newer version, choose **Check for Updates**, which also shows the one you have. If there is one, it offers to open the download page.

## Run commands on another computer
No computer can do this until you allow it. On the one that should run the commands, open the submenu of the computer they'll come
from and choose **Allow Shell Commands**. That lets whoever is using that computer do anything you can do on this one, so
only allow a computer that nobody else uses. It works in one direction, and you can turn it off in the same place.

Then choose **Write** on the other computer, choose **Shell**, and type a command. It opens a new Terminal window, or
PowerShell on Windows, runs right away and leaves the window open. The output stays there and isn't sent back. A command
never waits for a computer that's away. If the connection drops, Fwoop doesn't try again, because it may already have run.

Both computers need a version after 0.1.4.

## Command line
Choose **Install Command Line Tool** to use `fwoop` in Terminal, with the same paired computers as the app:

```sh
fwoop send report.pdf Photos      # files and folders
fwoop send --wait report.pdf      # if the other computer is asleep, send it when it's back
fwoop waiting                     # what's still waiting, and how to cancel it
fwoop paste                       # what's on the other computer's clipboard, into this folder
fwoop paste --text | wc -w        # only text, and it fails if there isn't any
fwoop paste --file                # save text as a file too, named after its first line
fwoop peek                        # what's there, and how big, without fetching any files
echo "hello" | fwoop send --text  # typed or piped text, as a file
echo "ls" | fwoop send --shell    # run it in a terminal there, if that computer allows it
fwoop peers --check               # who's reachable, and where
fwoop address macbook NAME        # where to find it on other networks
```

With more than one computer paired, add `--to NAME` or `--from NAME`. Run `fwoop help` for the rest. macOS may ask
to let Terminal use the local network the first time.

## On different networks
On the same network, Fwoop finds your other computers by itself. Anywhere else, it needs a name or IP address that leads
to the other computer. [Tailscale](https://tailscale.com) is the easiest way to get one, because it works from anywhere
without changing your router.

- **Already paired:** choose **Add Address** in that computer's submenu. To change or remove
  it later, choose the address there.
- **Not paired yet:** choose **Pair**, then **It's on another network**, and enter the address with the code.
  Both need a version after 0.1.2.

The local network is still tried first. You usually need to do this on only one of the two: once it has connected, the
other one knows the way back.

Fwoop uses port 47801 for everything. If you forward it through a router instead, forward TCP port 47801 to the computer.
If you had to choose a different port, add it to the address, like `home.example.com:5000`.

## Security
- Pairing saves each computer's public key. Addresses are only hints about where to look.
- Local connections use the Noise protocol (X25519, AES-256-GCM, SHA-256). Unpaired computers get no answer.
- The pairing code works once, for 3 minutes, and stops after 5 wrong tries.
- Searching the network sends random-looking data, not names or keys. Someone on the same network
  can still tell that Fwoop is running.
- Notes waiting to be sent are kept in your home folder, where other accounts on the computer can't read them. They aren't
  encrypted there.
- An address you add is looked up like any other name, so the network you're on can see it. Fwoop still checks the
  other computer's key, so a wrong or hijacked address can't get in or read anything.
- Fwoop contacts the internet only when you choose **Check for Updates**, which asks GitHub for the newest version. It
  never checks by itself.
- Paired computers can read your clipboard and send you files without asking. Only pair your own.
- A computer you allow to run commands can do anything you can. This is off for every computer until you turn it on, and off
  again if you forget that computer and pair it once more.
- If you choose your home folder for received files, hidden ones arrive without the dot that hides them, so `.ssh` becomes
  `ssh`. That way, nobody can add to your settings there unseen. Things you paste keep their names.
- When a paired computer sends something, it learns which of those files are already in your folder for received files.
- Nobody has independently reviewed this code.

## Build it yourself
**On a Mac:** run `mac/build.sh`, which makes `mac/build/Fwoop.app`. It needs [Rust](https://rustup.rs) and Apple's command
line tools (`xcode-select --install`). The app only runs on Macs with the same kind of chip as the one that built it.

**On Windows:** run `windows\build.ps1` in PowerShell, which makes the folder `windows\build\Fwoop`. It needs
[Rust](https://rustup.rs), [Python](https://www.python.org) and the [.NET SDK](https://dotnet.microsoft.com/download).
The app itself needs nothing extra.

## Layout
- `core/`: Rust. Pairing, encryption, connections and files. Also a command line tool; run `fwoop help`.
- `mac/`: Swift. Menu bar, shortcuts, drop zone, note window and clipboard. It runs the core and swaps JSON lines
  with it.
- `windows/`: C#. The same for Windows, on the .NET Framework that comes with it.
- `tests/run.py` checks the core. `tests/app.sh` checks the Mac app, and `windows/Tests` the Windows app.

## License

[MIT](LICENSE)
