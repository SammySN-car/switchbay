# Design

The visual rules for the native window in `app/native`. The Svelte window follows [docs/09](docs/09-monitor-ui.md).

- **Product and user:** a desktop monitor for people who run several coding agents at once and look over now and then.
- **The one thing each main screen must do:** Fleet shows which session needs you. A session shows its terminal and what it waits for.
- **Character in three words:** calm, exact, warm.
- **Leading signature:** bento. The session that most needs a person gets the large tile.

## Tokens

They live in `app/native/src/theme.rs`.

| Token | Value | Why |
| --- | --- | --- |
| Hue | 85 | The warm hue of the accent, faint in every neutral |
| Accent | `#82601a` light, `#d4b46a` dark | Champagne gold, the same as the first release |
| Type | 13, 16 and 22 px in Inter | 13 keeps dense rows readable, 22 is for one heading per screen |
| Terminal type | 13 px, the system mono font | Lines up with body text |
| Radius | 10 control, 18 tile, 24 panel | An inner corner is always tighter than the one around it |

## Components and patterns

- Gold means "needs you", the main action, a quota close to its limit, or the terminal cursor. Nothing else is gold.
- A state is always an icon and a word. Only the icon has colour.
- A tile is one button. A thumbnail inside it has no box of its own and fades out at the right edge.
- Glass is only for things that float, such as the menu in a narrow window.
- Below 760 px the sidebar becomes that menu. Tiles go from three columns to two at 900 px of page width, and to one at 560.

## Exceptions

- Terminal output uses its own 16 colours. All are at least 4.5:1 on a tile.

## Decisions

| Date | Decision | Why |
| --- | --- | --- |
| 2026-12-31 | Keep champagne gold | People already know the app by it |
| 2026-12-31 | Sessions in the sidebar on every screen | One press from anywhere to any session |
