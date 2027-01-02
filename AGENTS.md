# Fwoop: notes for coding agents

Fwoop moves files, folders and text straight between one person's own computers, over the local network or
at an address they give. The goal is the least possible friction: pair once, then copy here and paste there. See `README.md`
for how people use it.

## Layout
- `core/`: Rust. One program, `fwoop`, that is both the command line tool and the app's background helper.
  - `config.rs`: this computer's key, settings and paired computers, stored in `~/.fwoop`
  - `secure.rs`: encrypted connections (Noise protocol, through the `snow` crate)
  - `lan.rs`: finding and reaching computers, on the local network or at an address
  - `pair.rs`: pairing by one-time code
  - `wire.rs`: messages, comparing and sending. Works over any two-way stream.
  - `receive.rs`: receiving, and offering what's already here so it isn't sent again
  - `staging.rs`: the hidden folder things arrive in, which outlives a dropped connection
  - `land.rs`: putting what arrived in its folder: exact copies, numbered names, replacing and the Trash
  - `send.rs`: getting something to another computer, across dropped connections
  - `later.rs`: what's waiting for a computer that's away, in `~/.fwoop/waiting.json`
  - `serve.rs`: the long-running helper
- `mac/`: Swift and AppKit menu bar app. `mac/Sources/App.swift` ties it together.
  - `PairWindow.swift`: showing and entering codes, with an address if it needs one
  - `Computers.swift`: the paired list, and whether each one answers
  - `Moves.swift`: progress, beside the menu bar icon and at the top of the menu
  - `Waiting.swift`: the menu's lines for what's waiting to be sent
  - `Tiles.swift`: the drop zone, with a tile for each computer
  - `Sounds.swift`: plays the fwoop. `mac/Sounds/make.py` makes the two sound files; run it after changing it.
  - `Updates.swift`: asks GitHub for the newest version when someone chooses Check for Updates
  - `Shell.swift`: opens a Terminal window for a command from another computer
  - `CommandLineTool.swift`: links `fwoop` into a folder on the path
  - `AutoPaste.swift`: presses ⌘V after a paste arrives, when the Accessibility permission allows it
  - `MenuIcon.swift`: draws the menu bar icon in code: not paired, paired, moving and problem
  - `mac/Icon/`: the app icon, and the README's pictures of the menu bar icon and of how Fwoop works (`Tour.swift`).
    `social.png` (also `Tour.swift`) is for shared links. GitHub only takes a new one by hand, under Settings > Social preview.
    Run `mac/Icon/make.sh` after changing `AppIcon.svg`, `MenuIcon.swift`, or how the menu, tiles or note window look.
- `windows/`: C# and Windows Forms app for the area by the clock. It does the same as the Mac app, in Windows' words, so
  change both together. It uses .NET Framework 4.8, which is part of Windows 10 and 11, so there's nothing to install and
  no packages. `Sources/App.cs` ties it together.
  - `Core.cs`, `Json.cs`: running the core and reading its answers
  - `Dialogs.cs`: the pairing and note windows, and questions
  - `Moves.cs`, `Computers.cs`, `DropZone.cs`, `TrayIcon.cs`: as on the Mac
  - `Explorer.cs`: the folder someone is looking at, and pressing Ctrl+V where a paste was asked for
  - `Toast.cs`: its own notifications, because a file can't be dragged out of Windows' own
  - `Shell.cs`: opens a PowerShell window for a command from another computer
  - `Win.cs`, `Ui.cs`, `Theme.cs`: calls to Windows, timers and shortcuts, and light and dark mode
  - `Tests/Tests.cs`: the app's code against the real core. At GitHub it also uses the real clipboard, keyboard and Explorer.
- `tests/`: end-to-end tests. `run.py` works on a Mac and on Windows.
- `docs/protocol.md`: why Fwoop doesn't use croc's protocol, and what to try for computers on different networks. Read it before
  changing how computers connect.
- `.github/workflows/tests.yml`: runs everything on a Mac and on Windows after each push that changes code. The Windows
  run keeps the built app and pictures of its windows, as `Fwoop for Windows`.

## Build and test
```sh
mac/build.sh                     # builds the core and mac/build/Fwoop.app
(cd core && cargo test --release)
tests/run.py                     # finding, addresses, transfers, security and speed; needs a built core
tests/run.py lan                 # one part: pair, lan, address, many, later, shell or speed
tests/app.sh                     # the Mac app's code against the real core
tests/app.sh some/folder         # also saves pictures of its windows
(cd core && cargo check --target x86_64-pc-windows-gnu)   # keep Windows compiling
```
On Windows, `windows\build.ps1` makes `windows\build\Fwoop` and a zip of it, and `windows\Tests` is built with `dotnet build`.
A Mac can't build that app, so push a branch, let GitHub test it, and look at the pictures it took.

Run all of these after changing `core/`, and check that GitHub's Mac and Windows runs pass too. Everything works with Apple's command line tools; Xcode isn't needed.

## Versions and releases
- `version` in `core/Cargo.toml` is the only version number, for every platform. `mac/build.sh` puts it in the app, and
  `fwoop version` prints it. Releases are tagged `v` and that number, with one download per platform.
- Whether two computers can talk is separate: that's `VERSION` in `wire.rs`, which only changes when the messages do.
- To release: raise the version, run every test, commit and push, run `mac/release.sh`, then make a GitHub release with
  its zip. Only when the owner asks. Never replace the files of a published release; raise the version instead.
- Use `mac/build.sh` or `mac/release.sh` for anything given out. A plain `cargo build` leaves this Mac's folder names in
  the program. `core/licenses.py` collects the libraries' license notices, which have to go with every copy.

## Design rules
- **The core has no clipboard, hotkey or window code.** The native app owns those. `fwoop serve --app` and the
  app swap JSON lines over stdin and stdout, so a Windows app can use the same core. Guard any
  system-specific code in the core with `cfg`, and keep it small.
- **One conversation, any connection.** Everything goes through `wire.rs`, however the other computer was reached.
- **Local network first.** Then, after a short head start, the address someone gave and the place the other computer last
  connected from. `Ping` says how to get back, so an address entered on one computer usually works for both.
- **One port.** Everything arrives at 47801, including pairing by address: the helper passes a caller with a code to the
  program that's showing one. So there's only ever one port to forward or allow.
- **There's no SSH, on purpose.** It only worked in one direction and needed a login. Don't add it back.
- **Send only what's missing.** The sender lists everything first. The receiver answers with SHA-256 hashes of what it has:
  part of an interrupted transfer, or files of the same size in a copy that's already there. The sender checks each hash
  against its own file and sends the rest. Nothing is reused without a matching hash. Files are never patched in place:
  a complete new folder is built from clones and new files, and then put in place as usual.
- **Retry only what can carry on.** A `Lost` error means the connection failed, so `fwoop send` and `fwoop paste` try again
  if there's a list. A `Refused` error is the other side's answer and is final. Never answer a `Lost` with an `Error`
  message, or the other side won't try again. Never send any message in the middle of a file's data.
- **What can't go yet, waits.** Files and notes for a computer that can't be reached are listed by the core, and the helper
  sends them when it can, for up to a week. `Away` marks the errors that waiting may fix. Never use it for one where sending
  again could add something twice. Text for the other clipboard never waits, because by then it could replace something
  else. A computer that wakes says hello to the others, so nobody has to keep asking. Written notes always come back if they
  can't go or are cancelled.
- **Copying sends nothing.** Content leaves a computer only when someone sends it, or pastes it or peeks at it elsewhere.
- **A command runs at most once, now or never.** It's a single message, so half of one can't run. It's never retried,
  because a lost answer doesn't say whether it ran, and it never waits for a computer that's away. It always runs in a
  window that says who it's from. **Shell** doesn't stay chosen, and text that wasn't written as a command never ends up as one.
- **`fwoop paste` prints exactly the text**, with nothing added, because it may be piped somewhere. Only in a terminal does it end
  with a newline. `fwoop peek` hangs up after the list, which always comes before any file.
- **No accept dialogs between paired computers.** Pairing is the permission.
- **Pairing always says what's happening.** The window stays open while it waits, shows success, failure or a
  code running out, and closes itself only after a success. Each result also gets a notification.
- **Text pasted in Finder or Explorer becomes a file**, because they have nowhere to put it: `fwoop paste --file`, with the
  folder in front. It goes on the clipboard too, and only there, with the reason, if the folder can't be written to.
- **Never press ⌘V in the wrong place.** Only in the app the paste was asked from, and only within 5 seconds.
  Everything must still work without the Accessibility permission: it waits on the clipboard.
- **Gray out only what can't work.** A blocked local network may not matter to a computer that has an address. Shortcuts still
  try, and then give the reason. Never lose what someone wrote because it didn't send.
- **Menu words.** Short, and no computer names in actions: the checkmark or submenu says which one. End with … only when choosing the item isn't
  the last step: it needs more from the person, or always asks them to confirm. Only **Make Active** changes the active computer.
  A raised hand marks items that need a macOS permission.
  A computer's **Address:** row opens the dialog that changes it, but has no …, because that would look like a cut-off address.
- **The icon tells the truth.** Its warning clears by itself once the problem is gone. Check any change to it at
  18 by 18, in light and dark: stripes need thick bars and thin gaps to still look like an F.
- **Progress lives in the menu.** A percentage beside the icon and a line at the top of the menu, with no extra window.
  The first `Dir` or `File` message carries the total. Older copies leave it out, so 0 means unknown.
- **Notifications show who they're from.** Fwoop's icon, with a yellow warning on it for problems. Files that arrived show
  their own icon, because that's what gets dragged.
- **Sounds are for good news.** Up when something has been sent, down when something lands here, silent for problems. Keep
  them to about a quarter of a second. Nothing may depend on hearing one.
- **No internet unless asked.** Only choosing **Check for Updates** contacts anything outside your own computers. It never
  happens by itself, and never sends anything about the person or their computers.
- **Say the real reason.** A blocked network, a refused connection and a wrong code are different messages.

## Security rules
- A computer is its public key. IP addresses and names are only hints and must never grant access.
- Unpaired callers get no answer, not even an error. While a code is showing, someone who might have it gets one step of
  the handshake, and each wrong try counts.
- Running commands is off for each paired computer until someone turns it on at the computer that will run them, and it only
  works one way. The core checks that, by key, for each command. Nothing another computer sends may turn it on.
- A command, and the name of the computer it's from, must never become part of the script around it. Quote them for the
  shell on a Mac, and read them from a file in PowerShell, where curly quotes end a string too.
- Never put names, keys or content in network searches. That's why a computer's `.local` name is only shown and never
  looked up. An address someone typed is their choice.
- Only remember where a computer is after checking its key. For one that connected here, that means after its first
  message, because the start of a handshake can be copied and sent again by someone else.
- Treat every received path as hostile: go through `safe_parts`, never follow links, never overwrite.
  Replacing is off unless the receiving computer turned it on, and moves the old one to the Trash first. If that
  fails, both stay. Only whole transfers replace anything.
- What's sent to someone's home folder loses the dot that hides it (`unhide` in `receive.rs`), because files like
  `.ssh/authorized_keys` are settings there. Pasting keeps names, because someone at that computer asked for it.
- Received items stay in a hidden staging folder until the transfer is complete. It's deleted afterwards, except when the
  connection was lost during a transfer of 10 MB or more. Those are listed in `~/.fwoop/unfinished.json` and deleted after
  a week. Only delete folders that pass `is_ours`.
- Only offer hashes of files under the names being sent, in the folder they're going to. Never follow links there.
- A damaged `identity.json` is an error. Never replace it silently, because that breaks every pairing.
- Changing the handshake, `PROLOGUE`, `MAGIC`, `HELLO` or `Msg` can stop older copies from connecting. Say so.
  `Push` and `Pull` carry a version, `v`. Copies from before lists say nothing, and get and send everything.
- Use `snow` and the existing crates. Don't write new cryptography.

## Testing rules
- Never use the real `~/.fwoop` or clipboard in tests. Set `FWOOP_HOME`, `FWOOP_PORT` and
  `FWOOP_FIND_PORT`, use a private named pasteboard and a stand-in for the sounds. Computers with different
  `FWOOP_FIND_PORT`s can't find each other, which stands in for different networks.
- Give `App` its own `Updates` when a test chooses Check for Updates. Tests never contact GitHub or open a browser.
- Give `App` its own `Shell` when a test runs a command, with a home folder of its own, so no window opens and your shell's
  settings aren't used. Only GitHub's Windows run opens a real one.
- When a test pastes in the Mac `App`, set its `board`, `folderInFront` and `showInFinder`. Without a folder it could press
  ⌘V in whatever is in front.
- `FWOOP_TRASH` is a folder to use in place of the Trash. Always set it when a test replaces files.
- `FWOOP_CODE_SECONDS` makes pairing codes run out sooner, never later. `FWOOP_RETRY_SECONDS` does the same for
  reconnecting, `FWOOP_KEEP_SECONDS` for keeping interrupted transfers and what's waiting, and `FWOOP_LATER_SECONDS` for how
  often waiting things are tried.
- A new way to fail needs a test that shows nothing is left behind.

## Gotchas
- macOS asks before an app reads the clipboard unless it's set to Allow in System Settings.
- Without the hidden menu in `EditMenu.swift`, ⌘V does nothing in any text field.
- macOS asks before Fwoop uses the local network or Downloads. The app is only signed for this Mac, so it may
  ask again after each rebuild.
- Local network permission belongs to the app that starts Fwoop. `fwoop` run from a terminal can be blocked
  while the app works, and the other way round. A blocked app can still search by broadcast and get
  answers, but its connections fail with "no route to host".
- The app can't see what other copies of the program do. After changing the paired list, call `serve::tell_app` with
  `PeersChanged`, or the icon and menu stay out of date.
- One computer can answer a search from several addresses. Try a pairing code once per computer, not per address.
- The Accessibility permission belongs to one exact build. After a rebuild its switch still looks on but does nothing,
  so `AutoPaste.ask` clears Fwoop's own entry before asking again.
- From macOS 27, menus hide pictures unless the item asks for them. Use `NSMenuItem.show(_:)`, not `image`, and check a
  real open menu: a menu drawn in code shows pictures that people never see.
- In Swift, return to the main thread with `onMain`. `DispatchQueue.main` stalls while a dialog is open.
- `Core.run` puts `--json` first, because everything after `--` is a file name.
- On Windows, use `config::full_path`, not `canonicalize`: its `\\?\` paths don't open in many programs. A file's date only
  changes if it's opened with permission for that, a dot doesn't hide a folder, and `HOME` can't be trusted.
- `core/.cargo/config.toml` turns on hardware encryption for ARM. Without it, LAN transfers are several times slower.

- Windows ignores case, so `Fwoop.exe` and `fwoop.exe` can't share a folder. That's why the core is in `cli`.
- On Windows, what's piped to a program may start with a byte order mark, even from the app, if that PC uses UTF-8. The core
  leaves it out with `without_mark`.
- Windows doesn't say when a drag starts. The app listens for the small `SysDragImage` window that appears then.
- The Windows shortcuts are Win+Alt, because Ctrl+Alt types letters on many keyboards. Letting go of Win or Alt would open a
  menu, so the app presses a key that does nothing first.
- Text is `\n` between computers and `\r\n` on Windows' clipboard.

## Not done yet
- Pairing and connecting have worked between two real Macs on one Wi-Fi network. Hotkeys, the drop zone and
  pasting into Finder are untested by hand.
- Connecting by address has only been tested between copies on one Mac, not over Tailscale or a forwarded port.
- The Windows app passes its tests at GitHub, but nobody has used it on a real PC, where the firewall asks before letting it
  receive. It hasn't been tried with several screens or sizes other than 100%, and it expects Downloads to be in its usual
  place. It isn't signed, isn't in a release, and doesn't put `fwoop` on the path.
- A command's output stays in the window over there. Nothing sends it back.
- Nothing wakes a sleeping computer: things only wait for it. There's no picker for 3 or more.
- No direct Mac-to-Mac Wi-Fi, for networks that keep devices apart.
- No independent security review.
