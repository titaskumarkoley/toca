<p align="center"><img src=".github/images/toca.png" width="104" alt="Toca’s mark: a folded T in white and red"></p>
<h1 align="center">Toca</h1>
<p align="center">
  <strong>Two keys. One voice.</strong><br>
  One key writes what you say. The other does what you say.<br>
  For Windows, in any app. Free and open source.
</p>
<p align="center">
  <a href="https://github.com/titaskumarkoley/toca/releases/latest"><strong>Download for Windows</strong></a>
</p>

<p align="center"><img src=".github/images/write.webp" width="820" alt="Five bars move with a voice. “Um, can we move the, uh, review to Friday at three” appears in Toca’s bar and lands in a chat, without its “um” and “uh”."></p>

## One key writes

Hold <kbd>Ctrl</kbd> <kbd>Space</kbd>, talk, let go. Your words stand where the cursor is. If you
tap the keys instead, Toca listens hands-free until you tap them again.

- **On your own computer.** Speech becomes text there, in 25 European languages. No sound leaves it.
- **Without the noise.** “Um” and “uh” stay out. “New line”, “new paragraph” and “scratch that” are
  done, not written.
- **Names spelled right.** Toca looks for them in the window you are in. You can teach it words of
  your own, and short phrases that stand for long texts.
- **SQL in SQL apps.** Say a question in a query editor, and Claude writes the query at your cursor,
  with the table names it finds in the window. Toca never runs it. Tried in Azure Data Studio and
  VS Code; SQL Server Management Studio, DBeaver, DataGrip, HeidiSQL, MySQL Workbench and pgAdmin
  are on the list too.

## The other does

Hold <kbd>Ctrl</kbd> <kbd>Shift</kbd> <kbd>Space</kbd> and say what you want.

| You say | What happens |
| --- | --- |
| “Volume to 30”, “pause the music”, “snap this window to the left” | It is done at once, without Claude. |
| “Open Word, Excel and github.com” | They open. |
| “Remind me in 20 minutes to call Ann” | You are reminded, even after a restart. |
| “Make this friendlier” | The text you have selected is rewritten, in any app. |
| “Answer this mail” | Toca reads the whole conversation and writes a draft. You press Send. |

<p align="center"><img src=".github/images/do.webp" width="820" alt="“Answer Maya”: Toca reads a mail thread, finds the room, and writes the answer. A person presses Send."></p>

<p align="center"><sub>Both moving pictures are from Toca’s launch film. The bar is the app’s own, only larger. The windows around it are made up, and waiting times are shortened.</sub></p>

**It asks first.** Toca uses the mouse and the keyboard only if you allow it, and only while it
carries out something you said. It asks before it sends, pays, deletes or runs something, and only
your own click or key press counts as a yes. <kbd>Esc</kbd> twice stops it. It stays out of password
managers, and out of every app and site that you put on its list.

<p align="center"><img src=".github/images/window.png" width="820" alt="Toca’s window with the settings for how the bar looks and where it stands."></p>

## Install

1. Download `toca-setup.exe` (14 MB) from the
   [latest release](https://github.com/titaskumarkoley/toca/releases/latest) and open it. It needs no
   administrator.
2. Windows says that it does not know the program, because the installer is not signed yet. *More
   info* leads to *Run anyway*. This proves beforehand that GitHub built the file from this source
   (with the [GitHub CLI](https://cli.github.com)):

   ```powershell
   gh attestation verify toca-setup.exe --repo titaskumarkoley/toca
   ```
3. Toca opens and shows you the rest in four steps: the two keys, the speech model (672 MB, once),
   Claude if you want it, and whether Toca may use your mouse and keyboard.

You need 64-bit Windows 11. Windows 10 from version 2004 on should work too, but nobody has tried it
yet. Toca takes about 60 MB of memory while it waits and up to 1 GB while you talk; five minutes
later it gives that back.

To remove it, go to *Settings > Apps*. The uninstaller asks whether your settings and history should
go as well.

## Do I need Claude?

Not for writing, and not for the simple commands, which Toca understands in English. Claude writes
SQL, corrects and changes texts, and works out everything else you ask for. There are two ways to
connect it:

- **Your Claude account.** Toca asks through Anthropic’s own `claude` program, which you install once;
  the app shows you where. What it does counts towards your plan. You sign in with Anthropic, and
  Toca never sees your password.
- **An API key** from the [Claude Console](https://platform.claude.com/settings/keys). Anthropic
  bills what Toca uses, and you set how much a single command may cost.

## What goes where

| | Stays on your computer | Goes to Claude |
| --- | --- | --- |
| Voice to text | everything | nothing |
| “Correct with Claude”, off until you turn it on | the sound | the text |
| SQL in SQL apps | the sound, values, results | what you said, the names of tables and columns, the query without its values |
| Voice to action | the sound, password fields, private apps | what you said, pictures of your screens, the text of the window in front, the titles of the others |
| Simple commands | everything | nothing |

There is no account, no server and no telemetry. When it starts, Toca asks GitHub whether there is a
newer version; you can turn that off. All of it is in the [privacy policy](PRIVACY.md).

## Build it yourself

You need [Rust](https://rustup.rs) and the
[Visual Studio Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/) with
“Desktop development with C++”.

```powershell
git clone https://github.com/titaskumarkoley/toca
cd toca
cargo run --release -p toca
```

[CONTRIBUTING.md](CONTRIBUTING.md) has the way around in the code and how to make the installer.

## Help

- Something does not work, or something is missing: [open an issue](https://github.com/titaskumarkoley/toca/issues/new/choose).
- You found a way to make Toca do harm: please write in private, as [SECURITY.md](SECURITY.md) says.
- You want to help: [CONTRIBUTING.md](CONTRIBUTING.md). We treat each other
  [with respect](CODE_OF_CONDUCT.md).

## Author

Toca is made by **Titas Kumar Koley**:
[github.com/titaskumarkoley](https://github.com/titaskumarkoley), <titaskrkoley@gmail.com>

## Licence

The code is free to use, change and pass on under the [MIT licence](LICENSE-MIT) or the
[Apache License 2.0](LICENSE-APACHE), whichever you prefer. The [terms of use](TERMS.md) say what to
keep in mind when you use the app.

Toca contains work of other people, under their own licences. Their notices are in
[packaging/about.hbs](packaging/about.hbs) and, with those of every library, in the app under *About >
Licences*. The speech model is [Parakeet TDT 0.6B v3](https://huggingface.co/nvidia/parakeet-tdt-0.6b-v3)
by NVIDIA, [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/), in the
[smaller form](https://huggingface.co/csukuangfj/sherpa-onnx-nemo-parakeet-tdt-0.6b-v3-int8) made for
[sherpa-onnx](https://github.com/k2-fsa/sherpa-onnx).

Toca is an independent project. It is not made, endorsed or supported by Anthropic, NVIDIA,
Microsoft, Zoho or any other company named here. Their names belong to them.
