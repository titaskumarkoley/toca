# Privacy policy

Last changed: 28 December 2026

**In short:** Your voice becomes text on your own computer. The sound is never sent and never saved.
Toca has no account, no server and no telemetry, so nothing about you reaches its author. What you
ask Claude to do goes to Anthropic, the company that makes Claude. This page says what exactly.

## What stays on your computer

| What | Where |
| --- | --- |
| **Sound.** It is in memory while you speak and until it has become text. | nowhere on the disk |
| **History.** Your last 50 texts, and your last 50 commands with their steps. Dictated passwords are not in it. The file is not encrypted: whoever can use your Windows account can read it. | `%LOCALAPPDATA%\Toca\flightlog.db` |
| **Settings.** Also your words, phrases, commands and reminders, and the places Toca stays out of. | `%APPDATA%\Toca\settings.json` |
| **Log.** What went wrong and how long things took, not your texts. About 2 MB at most. | `%LOCALAPPDATA%\Toca\logs` |
| **Speech model.** | `%LOCALAPPDATA%\Toca\models` |
| **Keys.** Your Anthropic API key and the address of your Zoho Mail connection, if you use them. | Windows Credential Manager, as `toca:claude` and `toca:mail` |

You can turn the history off and delete it under *Privacy* in the app.

While Toca reads your mailbox, the address of the connection is also in a file in
`%LOCALAPPDATA%\Toca\claude`. The file is deleted right after.

To put in a long text, Toca borrows the clipboard for about half a second. It marks the text so that
Windows keeps it out of the clipboard history, and then puts back what was there.

## What goes to Claude

Only if you have connected Claude, and only then:

| When | What goes along |
| --- | --- |
| **Voice to action**, when Toca needs Claude for it | What you said. Your last commands from the past half hour, up to six, and what came of them. Pictures of your screen, at the first step of all your monitors. The controls and the text of the window in front, and the titles of up to 15 open windows. If the command needs it, the whole text of the page, mail or document in front, also the part you do not see. |
| **Changing a selected text** | What you said, the text, and the name of the app. |
| **“Correct with Claude”**, off until you turn it on | The text you dictated. |
| **SQL in SQL apps** | What you said, the name of the app, the names of tables and columns in its window, the query round your cursor without its values and remarks, and today’s date. |
| **Zoho Mail**, off until you connect it | The conversation that the open mail belongs to. Toca reads it through the Zoho Mail connection of your Claude account and only lets reading through: nothing is sent, changed or deleted. |

Commands that Toca understands by itself, such as “volume to 30” or “open Notepad”, send nothing.

**What Toca leaves out:** password and code fields, password managers, and every app, window title and
site on your list under *Voice to action > Stay out of*. They are blacked out in the pictures. Toca can
only black out what it recognises. Close what nobody should see before you give a command.

**How it gets there:** with *Claude account*, through Anthropic’s own `claude` program on your computer
and under your own account. With *API key*, straight to Anthropic, encrypted. What Anthropic does with it is in
[its privacy policy](https://www.anthropic.com/legal/privacy) and in the terms of your plan or API
account.

## Who else is asked

- **GitHub**, whether there is a newer version: when Toca starts, unless you turn that off under
  *About*, and when you press *Check now*.
- **Hugging Face**, for the speech model: once, when you press *Download*.

Like every website, both see your internet address when they are asked. Toca tells them nothing else
about you. Their policies: [GitHub](https://docs.github.com/en/site-policy/privacy-policies/github-general-privacy-statement),
[Hugging Face](https://huggingface.co/privacy).

## What the author gets

Nothing, unless you write a mail or open an issue on GitHub. Issues are public. Take names, mails and
other private things out of texts, pictures and logs before you post them.

## Other people’s data

Your screen may show things about other people: mails, customers, colleagues. When you give Toca a
command that needs Claude, you decide to show them to Anthropic. Make sure that you may. At work, ask
the person who looks after data protection.

## Deleting it all

Remove Toca under *Settings > Apps* and tick *Delete those too*. That takes the settings, the history,
the speech model and the keys with it. What is stored at Anthropic you delete there.

## Changes and questions

When something changes here, the [history of this file](https://github.com/titaskumarkoley/toca/commits/main/PRIVACY.md)
shows it. Questions go to Titas Kumar Koley, <titaskrkoley@gmail.com>.
