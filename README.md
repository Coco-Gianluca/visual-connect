# Visual Connect

A simple desktop app for Windows, macOS and Linux that shows which of your computers are reachable over SSH. No networking knowledge required.

> **Status:** early development. The app interface is currently in German.

## What it does today

- **See what is online.** Every check covers all of your devices, at startup, once a minute and on demand.
- **Know why something is missing.** The app tells apart a computer that does not answer and one that answers but has SSH turned off.
- **Copy the exact address** of any device with one click.
- **Write instructions for your AI agent.** Pick the devices, type the program to install and copy the finished text. It is plain text, so it works with any agent. The selected devices are checked again right before copying.
- **Find computers on your home network.** The app looks for devices where SSH answers. It only reads the server's greeting and never tries to log in.
- **Transfer files and folders** in both directions over SFTP, with progress and cancel. Type a path, search in subfolders, sort, and pin your own folders with a right-click. Existing files are only replaced after you confirm.
- **Set up access once.** The app uses your existing SSH keys. If none fits, you enter the password once on the device card, and the app sets up its own key.
- **Let another computer in without a password.** Tick "allowed to access this computer" to accept the key of the app on that computer, and untick it to take the access back. This also works for Windows accounts that have no password.
- **Control SSH on this computer.** See your own address, turn the SSH server on or off, choose whether it starts with the computer, and install it if it is missing. The system asks for administrator rights itself. On macOS the app opens the matching system setting.
- **Stay up to date.** The app looks for new versions on GitHub and installs them only when you click. Every update is checked against a signature.
- **See who connected to you.** The search also lists computers that logged in to this one over SSH, even if their own SSH server does not answer.
- **Import existing connections** from `~/.ssh/config`. The file is only read, never changed.

"Online" means that an SSH server answers. When a device comes online, the app tries once to log in with your keys, so it can tell you whether files are ready.

## Planned

- Restart and shut down other computers, and a simple terminal

## Privacy

Your device list stays on your computer. The app does not store passwords, remembers the identity of each computer and warns you if it changes. The private SSH key it creates never leaves your computer. The app sends no data about you or your devices to any online service. It only asks GitHub whether there is a new version. It contacts the devices you add. Only when you start a search does it also contact the other addresses in your private home network (port 22). During a search it also reads the open SSH connections and, on Linux, the login history of this computer. This information stays on your computer.

## Development

You need [Node.js](https://nodejs.org) 22 or newer, [Rust](https://rustup.rs) and the [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/) for your system.

```sh
npm ci
npm run tauri dev      # run the app
npm run tauri build    # create an installer for your system
cd src-tauri && cargo test
```

The login and file transfer test needs a real SSH server and is described in `src-tauri/src/live_tests.rs`.

### Releasing

Raise the version in `package.json`, `src-tauri/Cargo.toml` and `src-tauri/tauri.conf.json`, then start the **Release** workflow under Actions, or push a matching tag such as `v0.4.0`. GitHub builds all systems into a draft release. If a release or draft for that version already exists, nothing is built; delete the draft first to build it again. Users get the update once the draft is published.

Built with Tauri 2, Rust, React and TypeScript.
