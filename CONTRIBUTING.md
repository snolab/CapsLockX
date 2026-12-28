# Contributing to CapsLockX / 如何贡献本项目

Bug reports, ideas, translations and code are all welcome. 欢迎用中文提问和提交。

## Where to ask

- A bug, an idea or a question: [open an issue](https://github.com/snolab/CapsLockX/issues/new/choose).
- A security problem: please not in public, see [SECURITY.md](SECURITY.md).

For a larger change, open an issue first, so that nobody works in vain. [The roadmap](docs/Roadmap.md) and [TODO.md](TODO.md) show what is open.

## Get the code

```sh
git clone --filter=blob:none https://github.com/snolab/CapsLockX.git
```

The filter leaves out old large files. The download is then about 15 MB and not 165 MB.

## What is where

| Folder | What it is |
|---|---|
| `rs/` | CapsLockX 2.x in Rust: the engine, and one adapter for each system. Start with [rs/README.md](rs/README.md). |
| `docs/` | the pages for users; `docs/dev/` and `docs/agent/` are notes for developers |
| `lab/` | design notes and small tools as web pages. `bun lab/serve.ts` shows them on `http://localhost:4550/lab/`. |
| `scripts/` | setup, packaging and test scripts |
| `skills/` | the system prompt of `clx agent` |
| `lib/` | other repositories (submodules). The build does not need them. |
| `Core/`, `Modules/`, `Tools/`, `Data/` | CapsLockX 1.x in AutoHotkey, for Windows. It still works, but new functions go into `rs/`. |

## Build and test

You need [Rust](https://rustup.rs). [rs/README.md](rs/README.md) has every command for each system.

| System | Build | Test, in `rs/` |
|---|---|---|
| macOS | `./scripts/setup-mac.sh` the first time, then `./build.sh` | `cargo test -p clx-ipc -p capslockx-core -p capslockx-macos` |
| Windows | `cargo build -p capslockx-windows --release`, in `rs/` | `cargo test -p clx-ipc -p capslockx-core -p capslockx-windows` |
| Linux | `cargo build -p capslockx-linux --release`, in `rs/` | `cargo test -p clx-ipc -p capslockx-core -p capslockx-linux` |

The two macOS scripts also start CapsLockX, and it takes over your keyboard. A new CapsLockX ends the one that is already running. Know how to stop it before you try a change: [Help](docs/help.md) says how for each system.

To add or change a key, look at `rs/core/src/modules/`. Most keys can be tested there without a real keyboard; the tests in `rs/core/src/engine.rs` show how.

## Before you open a pull request

- Run `cargo fmt` on the files that you changed, and the tests above. Do not add new `cargo clippy` warnings.
- Say what you tried by hand, and on which system. Tests cannot see the screen or a real keyboard.
- Keep one change in one pull request, and start the title like the existing commits: `fix(windows): …`, `feat(macos): …`, `docs: …`.
- Never put real dictation, chats, logs or API keys into code, tests or examples. Invent a neutral example.
- [CLAUDE.md](CLAUDE.md) has the rules of the project in more detail, also for people who work with an AI assistant.

CapsLockX is under the [GPL-3.0](LICENSE.md), and so is what you add to it.
