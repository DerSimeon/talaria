# Talaria design

Status: **waiting for approval.** No interface code is written until one direction is picked.

Round one (Postmark, Poste, Slipstream) was rejected for its colours, layouts and account selection.
Round two is in `design/`: open `tree.html`, `focus.html` or `rail.html` through any local web server.

## The three directions

| | Tree | Focus | Rail |
|---|---|---|---|
| Accounts | Listed under each folder in the sidebar | Menu in the top left | Column of large buttons on the far left |
| Opened message | Pane on the right or below | Fills the window | Pane on the right |
| Folders | Sidebar | Tabs along the top | Sidebar for the chosen account |
| Colour | Greys, one blue accent | Near-monochrome, iris accent | Greys; accent and frame follow the account |
| Type | Segoe UI Variable | Geist | Onest |
| Best for | Many accounts, mouse and keyboard | Keyboard users, small windows | Keeping two to six accounts apart |

**Recommended: Tree.** Every account is one click away with its unread count, it scales past six
accounts, and it is the only one of the three that supports the reading pane positions in the spec
without a second layout.

## Shared by all three

**Colour.** Neutral greys carry the frame. The accent marks only the primary button, the selection and
unread mail. Each account has its own colour, always shown with its name or in a labelled place, so
colour is never the only signal. All text meets WCAG AA in light and dark.

**Type.** 15 px base, adjustable. Subject 24 to 26 px. Nothing under 13 px. Lines of mail stop at 66 characters.

**Density.** Compact, regular and roomy change row padding only.

**Motion.** Only `transform` and `opacity`. Off when the system or the user asks for reduced motion.

| Moment | Movement | Time |
|---|---|---|
| Open a message | Rise 8 to 12 px, fade in | 150 to 160 ms |
| Archive, delete, undo | Remaining rows slide to their new place | 180 ms |
| Composer | Enter from its docked edge, fade in | 200 ms |
| Undo send | Bar shrinks over the chosen delay, with the seconds as text | 5 to 60 s |

**States.** Loading shows row outlines. Empty says why and offers one action. Offline, expired sign-in
and connection errors appear as one bar above the mail, naming the account and the fix; the other
accounts keep working.

**Keyboard.** Every action has a key, `?` lists them, `Ctrl 1` to `Ctrl 9` switch accounts, and focus is always visible.
