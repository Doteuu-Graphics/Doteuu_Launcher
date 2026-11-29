# Code signing policy

Free code signing provided by [SignPath.io](https://about.signpath.io), certificate by [SignPath Foundation](https://signpath.org)

> Status: applied to the SignPath Foundation open source program. Releases are signed from the
> first release after approval; until then the installers are unsigned.
> (SignPath Foundation 무료 서명을 신청했어요. 승인된 뒤 릴리스부터 서명돼요.)

## What is signed

Only release files built by this repository's GitHub Actions workflow
([`.github/workflows/release.yml`](.github/workflows/release.yml)) from the tagged source:
the Windows installer and the portable executable. Every signing request is approved by hand.

## Team roles

- Committers and reviewers: [K-SeongWon](https://github.com/K-SeongWon)
- Approvers: [K-SeongWon](https://github.com/K-SeongWon)

All team members use multi-factor authentication for GitHub and SignPath.

## Privacy

This program will not transfer any information to other networked systems unless specifically
requested by the user or the person installing or operating it.

What it connects to, and when:
- **Microsoft, Xbox Live and Minecraft services** — only when the player signs in or starts the
  game (sign-in, game ownership and profile check). The sign-in token is kept in the operating
  system's credential store on this PC.
- **Mojang / Microsoft download servers** — game files, libraries and the Java runtime when the
  player presses Play.
- **The server list address the player enters** (`distribution.json`) and the addresses it lists:
  the server's mods, settings, notices and images. New download hosts are shown to the player for
  approval first.
- **The listed Minecraft servers** — a status check (online, players) while the home screen shows
  them.
- **The system browser** opens only links the player clicks.

No analytics, telemetry or advertising. No data is sent to Doteuu.
