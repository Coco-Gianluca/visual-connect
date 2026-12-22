# Visual Connect

A simple desktop app for Windows, macOS and Linux that shows which of your computers are reachable over SSH. No networking knowledge required.

> **Status:** early development. The app interface is currently in German.

## What it does today

- **See what is online.** Every check covers all of your devices, at startup, once a minute and on demand.
- **Know why something is missing.** The app tells apart a computer that does not answer and one that answers but has SSH turned off.
- **Copy the exact address** of any device with one click.
- **Write instructions for your AI agent.** Pick the devices, type the program to install and copy the finished text. It is plain text, so it works with any agent. The selected devices are checked again right before copying.
- **Find computers on your home network.** The app looks for devices where SSH answers. It only reads the server's greeting and never tries to log in.
- **Import existing connections** from `~/.ssh/config`. The file is only read, never changed.

"Online" means that an SSH server answers. The app does not log in yet.

## Planned

- File transfer between computers
- Guided login and SSH key setup
- Restart, shut down and a simple terminal
- Automatic updates

## Privacy

Your device list stays on your computer. The app does not store passwords and sends no data to any online service. It contacts the devices you add. Only when you start a search does it also contact the other addresses in your private home network (port 22).

## Development

You need [Node.js](https://nodejs.org) 22 or newer, [Rust](https://rustup.rs) and the [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/) for your system.

```sh
npm ci
npm run tauri dev      # run the app
npm run tauri build    # create an installer for your system
cd src-tauri && cargo test
```

Built with Tauri 2, Rust, React and TypeScript.
