# Visual Connect

A simple desktop app for Windows, macOS and Linux that shows which of your computers are online and moves files between them and your phone. No networking knowledge required.

> **Status:** early development. The app is available in English and German.

## What it does today

- **See what is online.** Every check covers all of your devices, at startup, once a minute and on demand.
- **Know why something is missing.** The app tells apart a computer that does not answer and one that answers but has SSH turned off.
- **Copy the exact address** of any device with one click. If your router gives a computer a new address, the app finds it again by its identity.
- **Write instructions for your AI agent.** Pick the devices, type the program to install and copy the finished text. It is plain text, so it works with any agent. The selected devices are checked again right before copying.
- **Find computers on your home network.** The app looks for devices where SSH answers. It only reads the server's greeting and never tries to log in.
- **Transfer files and folders** in both directions over SFTP, with progress and cancel. Type a path, search in subfolders, sort, and pin your own folders with a right-click. Existing files are only replaced after you confirm. Drag files into the window, send to several computers at once, create, rename and delete folders, continue an interrupted transfer and look up in the history what went where.
- **Connect a phone or tablet with a QR code.** Android, iPhone and iPad, nothing to install. Send photos, videos, files, texts and links in both directions over your Wi-Fi. Each device gets its own folder in `Downloads/Visual Connect Mobile`.
- **Send a text or link** to the app on another computer.
- **Set up access once.** The app uses your existing SSH keys. If none fits, you enter the password once on the device card, and the app sets up its own key.
- **Let another computer in without a password.** Tick "allowed to access this computer" to accept the key of the app on that computer, and untick it to take the access back. This also works for Windows accounts that have no password.
- **Control SSH on this computer.** See your own address, turn the SSH server on or off, choose whether it starts with the computer, and install it if it is missing. The system asks for administrator rights itself. On macOS the app opens the matching system setting.
- **Make it yours.** Light, dark or like your system, larger text, an icon in the taskbar, and your device list copied from another computer.
- **Stay up to date.** The app looks for new versions on GitHub and installs them only when you click. Every update is checked against a signature.
- **See who connected to you.** The search also lists computers that logged in to this one over SSH, even if their own SSH server does not answer.
- **Import existing connections** from `~/.ssh/config`. The file is only read, never changed.

"Online" means that an SSH server answers. When a device comes online, the app tries once to log in with your keys, so it can tell you whether files are ready.

## Planned

- Restart and shut down other computers, and a simple terminal

## Privacy

Your device list stays on your computer. The app does not store passwords, remembers the identity of each computer and warns you if it changes. The private SSH key it creates never leaves your computer. The app sends no data about you or your devices to any online service. It only asks GitHub whether there is a new version. It contacts the devices you add. It contacts the other addresses in your private home network (SSH port only) when you start a search, and at most every 15 minutes while a device you added is missing, to see whether it has a new address. During a search it also reads the open SSH connections and, on Linux, the login history of this computer. This information stays on your computer.

### Phones and tablets

Once you connect a mobile device, the app serves a small page on port 48215, only to private addresses in your network and only while the app is running. Files go directly from the device to your computer. Everything except the page itself is encrypted with a key that is only in the QR code (XChaCha20-Poly1305). You confirm every device on the computer, and a device only sees what you put out for it.

The page is loaded over plain HTTP, because browsers do not trust certificates of computers at home. This keeps out people who listen on your network or do not have the QR code. It does not protect against someone who can change traffic in your network while you open the page. Use it on networks you trust.

## Development

You need [Node.js](https://nodejs.org) 22 or newer, [Rust](https://rustup.rs) and the [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/) for your system.

```sh
npm ci
npm run tauri dev      # run the app (the phone page needs a build)
npm run tauri build    # create an installer for your system
cd src-tauri && cargo test
```

The login and file transfer test needs a real SSH server and is described in `src-tauri/src/live_tests.rs`.

### Releasing

Raise the version in `package.json`, `src-tauri/Cargo.toml` and `src-tauri/tauri.conf.json`, then start the **Release** workflow under Actions, or push a matching tag such as `v0.4.0`. Pull requests only run the tests, so the installers are built once per version. GitHub builds all systems into a draft release. Download and try the files from the draft before you publish it. If a release or draft for that version already exists, nothing is built; delete the draft first to build it again. Users get the update once the draft is published.

Built with Tauri 2, Rust, React and TypeScript.
