# Security

Toca listens, sees the screen and can use the mouse and the keyboard. Weak spots matter here.

## Tell it in private

Please do not open a public issue for a weak spot. Use one of these instead:

- [Report a vulnerability](https://github.com/titaskumarkoley/toca/security/advisories/new) on GitHub
- a mail to Titas Kumar Koley, <titaskrkoley@gmail.com>, with “Toca security” in the subject

Say which version you have (it is under *About*), what happens, and how to make it happen again. You get
an answer, and your name in the notes of the version that closes the hole, if you like. Please give
the correction some time before you write about it in public.

Only the newest version gets corrections.

## What counts

Above all:

- Something on the screen, such as a web page or a mail, makes Toca do what the person did not ask for.
- Toca sends, pays, deletes or runs something without asking, or takes something else than the person’s
  own click or key press for a yes.
- Toca shows Claude a password field, a password manager or a place that is on the person’s list.
- A key, a text or a picture ends up where the [privacy policy](PRIVACY.md) says it does not.
- Another program on the computer can use Toca to get at more than it could reach by itself.

That speech was misheard, or that Claude wrote something wrong, is a normal
[issue](https://github.com/titaskumarkoley/toca/issues/new/choose).

## How Toca protects you

- Every click and key press needs a permit from a gate with fixed rules
  ([`crates/toca-safety`](crates/toca-safety/src/lib.rs)). The model cannot issue one, and what it reads
  on the screen cannot either.
- The gate knows sending, paying, deleting, running and passwords in several languages, and asks before
  them. The question shows what will really be done, whatever the model says about it.
- Toca does not act in its own window, so no command can change its rules.
- Anthropic’s `claude` program, which it starts for your account, gets no tools, so it can only answer.
  For Zoho Mail it gets one, and Toca lets nothing but reading through.
- The speech model comes from one fixed version, and each file is checked against its SHA-256.
- Keys are kept in Windows Credential Manager. Every connection is encrypted.
- Toca runs with your own rights, never as administrator.

None of this is perfect. Stay at the screen while it works.

## Checking a download

The installer is built by GitHub from the source of its version, and GitHub signs a record of that:

```powershell
gh attestation verify toca-setup.exe --repo titaskumarkoley/toca
```
