# Install

Download Cirrus from the
[Releases page](https://github.com/eugeniomoreira-iaud/project-cirrus/releases)
of the project repository. Each release has three files:

| File | For |
|---|---|
| `cirrus-<version>-x86_64-pc-windows-msvc-setup.exe` | Windows installer |
| `cirrus-<version>-x86_64-pc-windows-msvc.zip` | Windows portable copy |
| `cirrus-<version>-universal-apple-darwin.dmg` | macOS, Apple Silicon and Intel |

Cirrus draws on the graphics card, so keep its drivers up to date.

## Updating

**Help > Check for updates…** asks GitHub for the latest release and, when it
is newer than yours, links to its download page. Cirrus checks only when you
choose the command, and installs nothing by itself. Download the new file and
install it as below; your scenes and settings are kept.

## Windows

**Installer.** Run the `-setup.exe` file. It installs Cirrus for the current
user and does not need administrator rights.

**Portable zip.** Unzip the archive anywhere and double-click
`cirrus-app.exe`. Nothing is installed.

The builds are not code-signed, so on first launch Windows SmartScreen may
show "Windows protected your PC". Click **More info**, then **Run anyway**.

## macOS

Open the `.dmg` file and drag Cirrus into the Applications folder.

The builds are not code-signed, so Gatekeeper may say that Cirrus "cannot be
opened" or comes from an "unidentified developer". To open it:

1. In Finder, open Applications, right-click Cirrus and choose **Open**, then
   confirm.
2. On macOS 15 and later, the right-click route may not be offered. Try to
   open Cirrus once, then go to **System Settings > Privacy & Security**,
   scroll to the message about Cirrus and click **Open Anyway**.

Alternatively, remove the quarantine flag in Terminal:

```
xattr -dr com.apple.quarantine /Applications/Cirrus.app
```

On macOS every shortcut written as **Ctrl** in this guide uses the
**Command** key instead.

## Running from source

You need Git and the Rust toolchain from [rustup.rs](https://rustup.rs). The
repository pins the Rust version in `rust-toolchain.toml`, and rustup installs
it on the first build.

```
git clone https://github.com/eugeniomoreira-iaud/project-cirrus.git
cd project-cirrus
cargo build --locked --release
```

The program is `target/release/cirrus-app` (`cirrus-app.exe` on Windows).
Run it directly, or build and run in one step:

```
cargo run --release -p cirrus-app
```

Always use a release build for real data. A debug build is many times slower.

## Debug mode and logs

If you need to report a problem, turn on **Debug mode** (Help > Diagnostics,
or the switch in the status bar). Cirrus then records a usage log for each
session: the app version, system details, events and frame timings. The
setting is remembered. **Open log folder** shows the files:

- Windows: `%LOCALAPPDATA%\Cirrus\logs`
- macOS: `~/Library/Application Support/Cirrus/logs`

Send the `.jsonl` files from that folder with your report.
