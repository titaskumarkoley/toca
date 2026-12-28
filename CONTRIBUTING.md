# Helping with Toca

Reports, ideas and corrections are welcome.

## Reports and ideas

Use the [forms](https://github.com/titaskumarkoley/toca/issues/new/choose). A good report says what you
said, what Toca did, and which app was in front. Take private things out of pictures and of the log:
issues are public. Weak spots go to [SECURITY.md](SECURITY.md) instead.

Before you write a lot of code, open an issue and say what you have in mind. Not every idea fits, and it
would be a pity about your time.

## Building

You need Windows, [Rust](https://rustup.rs) and the
[Visual Studio Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/) with “Desktop
development with C++”. The right version of Rust comes by itself.

```powershell
cargo run -p toca                 # a build to try things with; it logs to the console
cargo run --release -p toca       # as people get it
```

A Toca that is running already has to be quit first. These variables help while you try things:

| Variable | What it does |
| --- | --- |
| `TOCA_CONFIG_DIR`, `TOCA_DATA_DIR` | other folders, so that your own settings and history stay as they are |
| `TOCA_LOG=debug` | a longer log |
| `TOCA_SHOW_IN_CAPTURE=1` | shows Toca’s bar in screenshots, which it otherwise keeps out of |

The installer:

```powershell
cargo install cargo-about --version 0.8.4 --locked
cargo run --release -p toca-setup --bin pack       # makes dist\toca-setup.exe
```

## The way around

| Folder | What is in it |
| --- | --- |
| `apps/toca` | The app: its window, the keys, and what happens to what was said |
| `apps/setup` | The installer, and `pack`, which makes it |
| `crates/toca-voice` | The microphone and the speech model |
| `crates/toca-agent` | Carries out a command: look, plan, act, check |
| `crates/toca-models` | Claude by account or by key, what it is told, and the mailbox |
| `crates/toca-safety` | What needs a yes, and what Toca stays out of |
| `crates/toca-input` | Mouse, keyboard, clipboard, starting apps |
| `crates/toca-capture`, `crates/toca-vision` | Pictures of the screen, and making them small |
| `crates/toca-a11y` | The controls, pages and windows of other programs |
| `crates/toca-overlay` | The bar, its light and the mark |
| `crates/toca-config`, `crates/toca-flightlog`, `crates/toca-core` | Settings and keys, the history, shared types |

## A change

- Keep it to one thing, as small as it can be.
- Both of these have to pass. GitHub runs them too, together with a check of the licences:

  ```powershell
  cargo fmt --all --check
  cargo clippy --workspace --all-targets --locked -- -D warnings
  ```
- Try it in the app, and say in the pull request what you tried.
- Every `unsafe` block has a `// SAFETY:` comment that says why it is sound.
- A new library has to earn its place, and needs a licence that is on the list in `deny.toml`.
- What the person reads is short and plain: what happens and what they can do, no technical words.
- When a change sends something new out of the computer, [PRIVACY.md](PRIVACY.md) and the *Privacy* page
  in the app change with it.

What you contribute comes under the same two licences as Toca, MIT and Apache 2.0, without further
conditions. Send only what you may pass on that way.

Please also read how we [treat each other](CODE_OF_CONDUCT.md).
