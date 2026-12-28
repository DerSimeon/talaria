# Talaria design

Status: **approved on 2026-12-28.** Built from phase 2 onwards.

Direction: **Mix** (`design/mix.html`, open through any local web server). It joins the top bar of
Focus with the account buttons and panels of Rail. Earlier rounds, for reference: Postmark, Poste and
Slipstream were rejected for colour, layout and account selection; Tree, Focus and Rail led to Mix.

## Layout is the user's choice

Three independent settings, 27 combinations. Each controls its own region and never reads the others.

| Part | Default | Second | Third |
|---|---|---|---|
| Accounts | **Buttons**: coloured column on the left | List: names and addresses | Menu: in the top bar |
| Folders | **Tabs**: in the top bar | Sidebar: icons and names | Icons: narrow column |
| Mail | **Split**: list beside the message | Stacked: list above the message | Full: message fills the panel |

The top bar always holds the account name, search, shortcuts, Customize and Write.

Customize opens as its own column, so each change is visible as it is made. It also sets theme, accent,
account colours, density, font, text size, sender initials, message preview, motion, the buttons shown when
pointing at a message, swipe actions, notifications and undo delay. Signatures and shortcuts open from there.
Saved settings are known before the first frame, so the window never flashes in the wrong colours.

Below 1000 px one mail panel shows at a time. Below 760 px List becomes Menu and Sidebar becomes Tabs.
The saved choice is kept and returns when the window is wide enough.

## Shared by every layout

**Colour.** Neutral greys carry the frame. With one account open, the accent and a light frame tint take
that account's colour; this can be turned off. The accent marks only the primary button, the selection and
unread mail. Each account has its own colour, shown with its name wherever there is room. Split rows
show only the dot; the name is in the open message and is read out by screen readers. All text meets WCAG AA in light and dark.

**Type.** Onest, bundled with the app. 15 px base, adjustable. Subject 24 to 26 px. Nothing under 13 px. Lines of mail stop at 66 characters.

**Density.** Compact, regular and roomy change row padding only.

**Motion.** Only `transform` and `opacity`. Three levels: full, fades only, off.
Always off when the system asks for reduced motion.

| Moment | Movement | Time |
|---|---|---|
| Open a message | Rise 8 to 12 px, fade in | 150 to 160 ms |
| Archive, delete, undo | Remaining rows slide to their new place | 180 ms |
| Composer | Enter from its docked edge, fade in; leave the same way | 200 ms, 140 ms |
| Preview | Rise 10 px, fade in | 160 ms |
| Customize | Enter from the right | 180 ms |
| Swipe | Row follows the finger; the colour behind it fills once letting go would act | none |
| Undo send | Bar shrinks over the chosen delay, with the seconds as text | 5 to 60 s |

**Conversations.** One list row per conversation, with the number of messages behind the name. The open
message is unfolded; the others are single lines around it. A new reply is added without moving what is
being read. Search lists single messages and opens the one that was found, inside its conversation.

**Signing in.** Setup asks for a password, or sends you to the browser when the provider wants that. An
expired sign-in never opens a browser by itself: the bar above the mail offers it. An imported profile
first says who signed it, then lists its accounts; passwords appear as dots only.

**States.** Loading shows row outlines. Empty says why and offers one action. Offline, expired sign-in
and connection errors appear as one bar above the mail, naming the account and the fix; the other
accounts keep working.

**Keyboard.** Every action has a key, `?` lists them and lets you change single keys (two actions swap, so none is lost), `Ctrl 1` to `Ctrl 9` switch accounts, and focus is always visible.

## Writing and sending

- **Composer:** a sheet above the mail, never a separate window. The text sits on white paper in both themes, because that is what recipients see. Closing never asks; what was written is in Drafts.
- **Undo send:** a dark bar at the bottom centre with the countdown and Undo (`Ctrl Z`). The same bar shows progress while sending. Messages that need a decision move to a banner above the mail.
- **Attachments:** chips above the send button. A thin accent line along the bottom shows copying progress. The size warning uses the banner colours.
- **Confirmations inside the composer** replace the button row instead of opening a dialog on top of it.

## Previews

- One dialog for every kind of file: name, size, Save as and Close stay in the same place. `Esc` goes back one level in an archive, then closes.
- Archives are a plain tree. Files hidden for safety are mentioned above it.
- What cannot be shown says why and offers Save as. Text and code use a monospace font with line numbers for code, without syntax colours.
- Markdown and mail stay on white paper in both themes.

## Icon, installer and updates

- The icon is the wing of a talaria, the winged sandal of Hermes: three white feathers on flat blue
  (`#1f4fa8`). Source: `design/icon.svg`. `bunx tauri icon design/icon.svg` makes the sizes; the
  installer's picture shows the same wing, cropped.
- The installer has one page with every choice, a progress page and an end page. It uses the app's
  font (Onest), white, and the blue only for the wing and the progress bar.
- Removing Talaria keeps the user's data unless they tick a box. The box says what would be lost.
- An update is one line above the mail with **What's new**, **Restart now** and **Later**. It never
  opens a window by itself and never takes the focus.

## Measured on 2026-12-28

Release build, 50,000 cached messages, Core i9-12900K, 143 Hz display.

| | Target | Median | Worst |
|---|---|---|---|
| Start to visible inbox (10 starts) | 1,000 ms | 664 ms | 829 ms |
| First start after installing (5) | 1,000 ms | 692 ms | 1,239 ms |
| Open a cached message (40) | 50 ms | 14 ms | 29 ms |
| Search, slowest word | 100 ms | 81 ms | 93 ms |
| Scrolling, frames slower than 60 fps | 0 | 1 of 849 | 21 ms |
| Fast fling, frames slower than 60 fps | 0 | 28 of 613 | 35 ms |

Search times are without the 100 ms pause that waits for the next key. A start right after a reboot,
with nothing in Windows' file cache, has not been measured.
