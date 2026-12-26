# Design system

What the desktop app is drawn with: the tokens, the components and the rule for each. For
whoever adds a screen to `apps/desktop` or changes one. What each screen does is in
docs/app.md; the app icon is in docs/icons.md. Paths here start at `apps/desktop/src`
unless they name another folder.

A screen that draws one of these things by hand is a leftover, never a second pattern: copy
the component named here, not the screen. "The guard" below holds it. To see what there is:

```bash
cd apps/desktop
grep -n 'pub const' src/theme/tokens.rs src/theme/motion.rs
grep -n 'pub fn' src/ui/parts.rs src/ui/parts/*.rs
```

## The guard

`crates/snob-core/tests/design.rs` reads every view, which is all of `ui/` but the parts in
its `KIT`, and says the token or the part to use beside each line it stops:

```bash
cargo test --locked -p snob-core --test design
```

- **Never in a view**: a color made there, a `.shadow_*`, a choice by `Scheme`, a duration
  without a name. A drawing with a reason of its own has a row in `ROWS`.
- **Fewer each time**: spaces, text sizes, weights, tints, radii, buttons, hovers and
  headings written by hand. `LEFT` holds how many each file still has. A file that is not
  there has none, so a new view starts clean. More fails; fewer asks for the lower number.
- A measure that belongs to one screen, such as the height of its rows, is a `const` with a
  name in that screen.

## Where each thing lives

| What | File |
|---|---|
| Colors, radii, sizes, spaces, opacities, type roles, page measures | `theme/tokens.rs` |
| What each color is for, in the look in force | `theme/semantic.rs` (`Theme`) |
| Durations, curves, reduced motion | `theme/motion.rs` |
| Typefaces | `theme/fonts.rs`, `assets/fonts/` in `apps/desktop` |
| The look in force: theme, palette, scheme, system settings, texts | `ui/look.rs` (`Look`) |
| Buttons, fields, chips, badges, menus, rings, avatars | `ui/parts.rs` |
| Dialogs, glass, key caps | `ui/parts/dialog.rs`, `ui/parts/glass.rs`, `ui/parts/kbd.rs` |
| Hover, press and turn-on motion | `ui/lively.rs`, `ui/turns.rs`, `state/touch.rs` |
| Dialogs and menus coming and going | `ui/arrive.rs` |
| Toasts, headings that stay, pictures, light around media | `ui/toast.rs`, `ui/scroll.rs`, `ui/pictures.rs`, `ui/glow.rs` |
| Icons | `ui/assets.rs`, `assets/icons/` in `apps/desktop` |
| The band and the rail | `ui/frame.rs`, `ui/rail.rs`, `state/frame.rs` |
| Keyboard shortcuts | `ui/keys.rs` |
| Screens | `ui/screens/`, with what they do in `ui/shell/` |

Measures and motion a test can check without a window go in `state/`, which names no window
(`crates/snob-core/tests/app_layers.rs`); `ui/` only draws them.

## Theme

- Read the look with `Look::now(cx)` and take every color from `look.theme`. It is `Copy`,
  and its colors go to GPUI as they are: `.bg(look.theme.fill.hover)`. Never branch on
  `look.scheme` to choose one: `Theme::of` has already chosen.
- What changes with the look is in `Theme`. What does not, such as a space or a radius, is a
  constant of `theme/tokens.rs`.
- `Palette` holds the colors `Theme` is made from. Most views still read `look.palette`:
  bring the ones you touch over.
- There are four palettes: light and dark, each with a version for more contrast. They
  follow the system or the person's choice (`Look::chosen`).
- `wear` passes the theme on to `gpui-kit`'s own components. A new token one of them needs
  is set there.
- Transparency is drawn only when `look.translucent()`, which is false under more contrast
  or reduced transparency. `fill.hover`, `fill.selected` and `fill.waiting` are opaque then;
  anything else see-through needs an opaque form of its own.
- `look.tr`, `look.tr_with` and `look.tr_count` give every word shown. A literal word never
  reaches the screen.

### Roles

| Role | Used for |
|---|---|
| `surface.panel`, `surface.frame`, `surface.floating` | What is drawn on; `floating` is the glass of menus and dialogs |
| `edge.quiet`, `edge.control` | An edge that only separates; the edge of what can be pressed |
| `ink.primary`, `ink.secondary`, `ink.disabled`, `ink.on_accent`, `ink.emphasis` | Text and icons |
| `fill.hover`, `fill.press`, `fill.selected` | A row or a flat control under the pointer, pressed, selected |
| `fill.waiting`, `fill.disabled` | The place of what has not come; a control that is off |
| `accent.solid`, `accent.mark` | The primary button; under a word or beside what is selected |
| `accent.soft`, `accent.chosen`, `accent.chosen_hover` | Behind an icon; a row ticked, and under the pointer |
| `accent.selection` | Text selected |
| `status.error`, `status.liked`, `status.verified` | What each says |
| `focus.outer`, `focus.inner` | The two lines of the focus ring |

## Colors

`Palette` in `theme/tokens.rs`. The contrast versions change the values, never the roles.

| Token | Light | Dark | Used for |
|---|---|---|---|
| `panel` | `ffffff` | `000000` | What a screen is drawn on, and the fill of controls |
| `frame` | `eeeeee` | `1a1e24` | Band, rail, the trough of a segmented control |
| `hover` | `eeeeee` | `1a1e24` | A bordered control under the pointer |
| `text` | `111111` | `e6e8ec` | What is read first, and icons that act |
| `secondary` | `52525b` | `9aa1ab` | What is read second |
| `line` | `e4e4e7` | `23272f` | Edges of cards and dividers: nothing to press |
| `control_line` | `85858f` | `6b7280` | Edges of what can be pressed or typed in |
| `accent` | `f472b6` | `f472b6` | The primary button, the selected mark, focus, rings |
| `on_accent` | `0b0d10` | `0b0d10` | Text and icons over `accent` |
| `emphasis` | `111111` | `f472b6` | A word that stands out in a sentence |
| `underline` | `f472b6` | `f472b6` | Under a username, and the edge of a friend's badge |
| `focus_inner` | `111111` | `000000` | The thin inner line of the focus ring |
| `disabled_fill`, `disabled_text` | `e4e4e7`, `52525b` | `23272f`, `9aa1ab` | A control that is off |
| `error` | `b42318` | `ff8a80` | What failed, what destroys, an account lost |
| `liked` | `ff3040` | `ff3040` | The heart, on |
| `verified` | `0095f6` | `0095f6` | The verified badge |
| `backdrop` | `e6e6e6` at 90% | `1a1e24` at 92% | The frame over the window's material |

- `rgb(0x…)` in a screen is wrong, and so is a `color_at` with a number: a strength that is
  missing is a new role of `Theme`.
- The accent never carries text in the light palette: it does not reach 4.5:1 on white. Use
  `text` with the accent as an underline, a bar or a fill.
- Color never says something alone. A state also has an icon, a word or a shape.
- Over a photo or a video use the `media` module, which is the same in every theme: `INK`,
  `SUBTLE`, `SHADE`, `LIKED`, `STAGE`, `SURFACE`, and the opacities `CONTROL_FILL` 0.12,
  `CONTROL_HOVER` 0.22, `SCRIM` 0.55, `SCRIM_STRONG` 0.78, `BACKDROP` 0.86. Text or an icon
  over a picture always has a scrim under it.
- A new color goes in all four palettes, with its contrast in that file's tests: 4.5:1 for
  text, 3:1 for marks and edges of controls.
- A new role goes in `Theme` with what is read on it in that file's tests, over the panel.

Check: `cargo test --locked --lib theme::` in `apps/desktop`.

## Typography

Inter (`SANS`) for everything read, in Regular, Medium, SemiBold and Bold. IBM Plex Mono
(`MONO`) for code, addresses to copy and the brand. No other face is shipped.

`Words` in `theme/tokens.rs` sets the size, the line and the weight at once:
`.worded(Words::Body)`, from `ui/look.rs`.

| Role | Size, line | Weight | Used for |
|---|---|---|---|
| `Title` | 26, 34 | Bold | The one title of a screen, `parts::title` |
| `Number` | 20, 26 | Bold | A count that is the point of its card |
| `Dialog` | 18, 26 | Bold | A dialog's title, set by `Dialog` |
| `Heading` | 17, 24 | SemiBold | A section of a screen |
| `Body` | 15, 22 | Regular | What is read: a caption, a paragraph, a row's name |
| `Label` | 14, 20 | Medium | Buttons, menu rows, a card's heading |
| `Text` | 14, 20 | Regular | A line inside a card, a value beside its label |
| `Small` | 13, 18 | Regular | Small buttons, chips, a row's second line |
| `Caption` | 12, 16 | Regular | Times, counts, badges |

- Never a size alone. Most screens still write the numbers: bring the ones you touch over to
  the role, which can move a line by one or two pixels.
- `shape::MIN_TEXT` (12) is the smallest text there is.
- `parts::title` centers its text. A screen whose content starts at the left calls
  `.text_left()` on it.
- One heading of level 1 for each screen, level 2 for its sections and for a dialog.
- An `@username` that opens a profile is `parts::username`. A text that can be cut takes
  `.min_w_0()` and `.truncate()`, and its whole form in the accessible label.

## Sizes and spacing

- `sp(n)` grows with the system's text size; `px(n)` does not. Text, its line, the height
  of a control, an icon and the space around text are `sp`. Edges, radii, focus, media and
  the measures of the frame are `px`.
- What has to be measured in `px` beside text multiplies by `look.settings.text_scale()`.
- Every size has to hold at twice the text size and in the smallest window, 800 by 600
  (`MIN_WIDTH`, `MIN_HEIGHT` in `state/prefs.rs`). The first window is 1100 by 760.

| Measure | Token | Value |
|---|---|---|
| A screen's top and side | `page::TOP`, `page::SIDE` | 32 |
| The widest a list grows | `page::LIST` | 760 |
| A list row, above and below | `page::ROW_PAD` | 10 |
| Smallest target | `shape::MIN_TARGET` | 24 |
| Button, menu row | `shape::BUTTON_HEIGHT`, `shape::MENU_ROW` | 40 |
| Field, small field | `parts::FIELD_HEIGHT`, `parts::SMALL_FIELD_HEIGHT` | 44, 32 |
| Icon button over media | `shape::ICON_BUTTON`, `shape::ICON_BUTTON_LARGE` | 32, 40 |

Gaps and paddings are `space` in `theme/tokens.rs`, already in `sp`: `.gap(space::M)`.

| Token | Value | Used for |
|---|---|---|
| `HAIR` | 2 | Two lines of one row |
| `XS` | 4 | Lines of a group |
| `SNUG` | 6 | A small icon and its word, badges in line |
| `S` | 8 | An icon and its label, one button and the next |
| `M` | 12 | Rows, cards, the parts of a card |
| `L` | 16 | Inside a card |
| `XL` | 24 | Inside a dialog, between sections |
| `XXL` | 32 | A page's edge |

A 10, a 14 or an 18 goes to the step beside it, 8 or 12, 12 or 16, 16: the one its
neighbors use.

## Radii

| Token | Value | Used for |
|---|---|---|
| `shape::TILE_RADIUS` | 4 | A tile of a grid |
| `shape::CONTROL_RADIUS` | 6 | Buttons, fields, menu rows |
| `shape::POPUP_RADIUS` | 8 | The list of a `Select` or of suggestions |
| `shape::CARD_RADIUS` | 10 | Cards, toasts |
| `glass::RADIUS` | 12 | Dialogs and menus, set by `glass::surface` |
| `shape::MEDIA_RADIUS` | 12 | A photo, a video, a highlight |
| `frame::PANEL_RADIUS` | 22 | The panel's corner beside the rail |

Avatars, chips, badges and controls over media are `.rounded_full()`. GPUI does not clip a
child to its parent's round corners: `.overflow_hidden()` cuts square. Put the radius on the
picture itself as well as on what holds it.

## Surfaces and elevation

From the back to the front:

1. The frame: `palette.backdrop` over the window's material, or `palette.frame` without it.
2. The panel: `palette.panel`, flat. Screens are drawn here.
3. Cards: the same `panel` with a `line` edge and no shadow.
4. Menus, dialogs, the palette of commands: `glass::surface`, or `glass::layer` for what
   arrives with motion. They bring the fill, the edge, the radius and the shadow.
5. Toasts, over everything.

- Only what floats has a shadow, and it comes from `glass::shadows`. Never `shadow_sm`,
  `shadow_md` or `shadow_lg`.
- GPUI blurs nothing behind an element inside the window, and long gradients show bands.
  Glass is a dense flat fill with a frost drawn beforehand (`ui/glow.rs`).
- The veil behind a dialog is `Arrival::veil` (`frame::DIALOG_VEIL`, 0.72). Behind a viewer
  of photos it is `media::BACKDROP`.
- A heading that stays while its list scrolls uses `scroll::stays`, `Stays::over` and
  `Stays::under`, with `frame::VEIL`.

## Borders

- One pixel, `.border_1()`. `line` for what only separates; `control_line` for what can be
  pressed. A card that is a button takes `control_line`.
- A control that is off has a dashed `control_line` edge over `disabled_fill`. An edge never
  changes its thickness with a state: it would move what is beside it.
- Inside glass, a divider is `glass::edge(look)`; in a menu, `parts::menu_separator`.
- The mark of what is selected is `parts::selected_bar`, `shape::SELECTED_BAR` (3) wide.

## Icons

- One file in `assets/icons/` and one line in `icons!` in `ui/assets.rs`. Draw it with
  `parts::icon(assets::NAME, size)` and tint it with `.text_color`.
- 14 in a small button or in line with text, 16 in a menu row or a control over media, 18 in
  `parts::icon_button`, 20 in the rail.
- An icon alone is a button with an accessible name and a tooltip with the same words:
  `parts::tip`, or `parts::tip_with_keys` when `ui/keys.rs` has a shortcut for it.
- An outline is off and a fill is on: `HEART` and `HEART_FILLED`, `BOOKMARK` and
  `BOOKMARK_FILLED`.
- Marks of other products keep the source and the license that `assets/icons/README.md`
  gives them.

## Navigation shell

- The band is `frame::BAND` (42) high: back, the brand, the status, the account and the
  window's buttons. A screen adds nothing to it.
- The rail is `frame::RAIL` (64) wide with buttons of `frame::RAIL_BUTTON` (40). Its places
  are `Place::ALL` in `state/frame.rs`; a new place is added there.
- The panel fills the rest. Content that scrolls passes under the band, so a screen leaves
  its top free with `Stays` or `page::TOP`.
- Draw order in `ui/frame.rs`: panel, band, what is closing, what is over (viewers,
  settings, questions, menus, the palette of commands), toasts.
- Back and Escape close the topmost thing first. A new shortcut goes in `ui/keys.rs`, which
  tooltips and the palette of commands read.

## Buttons and controls

| Need | Use |
|---|---|
| The one main action of a screen or a dialog | `parts::button` with `Kind::Primary` |
| Another action | `parts::button` with `Kind::Secondary` |
| Something that destroys | `Kind::Danger`, or `parts::small_danger_button` |
| An action inside a card or a row | `parts::small_button`, `parts::small_icon_button` (30 high) |
| An icon alone | `parts::icon_button` (44) |
| Close | `parts::close_button` (28) |
| An action under way | `parts::working_button`, with its ring |
| One of a few | `parts::segmented` with `parts::segment` or `parts::icon_segment` |
| One of many | `parts::Select` and `parts::select` |
| Several of a few | `parts::chips` and `parts::chip`, or `parts::checkbox` |
| On or off at once | `parts::switch` |
| A number | `parts::stepper` |
| A word about an account | `parts::badge` with `Tone::Plain`, `Tone::Verified` or `Tone::Friend` |

At most one `Kind::Primary` in sight. States, for every control:

- **Pointer over it**: a `Lively` child, never `.hover(|s| s.bg(…))`. `Lively::on_panel` for a
  bordered control, `Lively::flat(&look.theme)` for a flat one, in a menu too,
  `Lively::on_accent` over the accent, `Lively::over(media::INK)` over a photo; `.round()` or
  `.radius()` for its corners. The wash is painted over the fill: replacing an opaque fill
  with a tint lets what is behind show through.
- **Pressed**: the same `Lively` flashes, and dips the icon given with `.glyph()`.
- **On**: `.on(true)` makes the icon grow and settle. Every like, save and repost uses it.
- **Focused from the keyboard**: `.focus_visible(parts::focus_ring(&palette))`, or
  `parts::focus_ring_inside` where the edge would cut it. A list that clips takes
  `parts::room_for_focus`.
- **Off**: `.disabled(true)` and the dashed edge described under Borders. No pointer cursor and no
  `Lively`. `shape::DIMMED` is for media beside the one shown, not for a control.

## Cards

- Fill `panel`, edge `line`, radius `shape::CARD_RADIUS`, 16 inside, 12 between its parts, no
  shadow. `summary_card` and `card_heading` in `ui/screens/home.rs` are the ones to follow.
- A heading at the left with its time or its action at the right, then the content, then the
  actions as small buttons.
- A card that opens something is one `Button` with a `control_line` edge and a `Lively` with
  the card's radius. It holds no other button.

## Dialogs

Use `Dialog` in `ui/parts/dialog.rs`; never build one by hand.

- It is 460 wide unless `.width()` says otherwise, with 24 at its sides. The title is at the
  left, the close button at the right and `.answers()` at the foot, to the right, the main
  one last.
- `.close()` does what Cancel does. `.outside()` lets a press on the veil close it: leave it
  out when something typed would be lost.
- `.alert()` for what cannot be undone and `.asks_first()` for a question. The focus starts on
  the answer that changes nothing.
- A body that can outgrow the window takes `.max_height()` and `.scrolls()`.
- `Card`, in the same file, is the bare surface, for a layout of its own such as the settings.

## Menus

- `parts::menu` holds `parts::menu_item` rows (an icon of 16 and its label) or
  `parts::menu_row_of` where a row can be off. `parts::menu_separator` goes before what
  destroys or leaves.
- `parts::menu_beside` opens it beside its button, `parts::menu_at` where the pointer is, and
  `parts::menu_backdrop` closes it from outside. `parts::menu_arrows` gives it the arrow keys
  and `parts::menu_items` keeps the focus in.
- It arrives with `arrive::menu_since`, given when it was opened, or with `arrive::menu` where
  nobody kept that, and leaves its glass behind.
- The button is `MORE` with the tooltip that names what it is about, always at the end of its
  row.

## Sheets

The app has no sheets that slide over a screen. More about what is shown goes in a panel
beside it that takes its own width: the comments of a post (`post::PANEL`, 380) and of a reel
(`ui/screens/reels_comments.rs`). A question or a form goes in a `Dialog`.

## Lists

- A row has a circle at the left, a name in Medium over one line in `secondary`, and its
  actions at the right. `shape::CONTROL_RADIUS` and a `Lively::flat` for the whole row.
- `page::LIST` is the widest a list of rows grows.
- A list with no known end draws only what is in sight, as `ui/screens/people.rs`,
  `ui/screens/profile.rs` and `ui/screens/feed.rs` do.
- `parts::scrollbar` for its bar, or `parts::scrollbar_round_room` with
  `parts::room_for_focus`. `parts::keep_in_sight` follows the focus.
- The next page is asked for by a person scrolling near the end, one at a time, under the
  pace of docs/instagram.md. A list never reads on alone.

## Loading, empty and failed

- **Loading**: `parts::ring(shape::RING)` in the middle of what waits, or `shape::RING_SMALL` in
  line, with a word for a screen reader. Where the shape of what comes is known, it is held
  with `fill.waiting`, so nothing moves when it arrives. What was already shown stays.
- **Empty**: what is missing in one sentence, and what to do about it as a button when there
  is something. In the middle of the place it would fill, `BODY` in `secondary`; inside a
  card, at the left.
- **Failed**: the same place and shape, with a word of the app's own and `error-retry` as a
  small secondary button. A retry is a person's press, never a timer, and it is off
  while Instagram's pause lasts. What had been read stays shown.
- **A press that failed or ended** is a toast (`ui/toast.rs`): 3.2 s, or 6 s with an action
  such as Undo. It is also said to a screen reader.

## Pictures and video

- Draw a picture with `pictures::of(path)`, or `pictures::scaled(path, at_most, window, cx)`
  when the file is larger than its place. A screen never calls `img()` on a path itself:
  `ui/pictures.rs` counts what is drawn to let go of the rest (docs/app.md, "How it is put
  together").
- `at_most` is in the screen's own pixels, and is part of the key: the same file at two sizes
  is decoded twice. Use the size another screen already asked for when it serves.
- A place keeps its shape before its picture comes, from the width and height Instagram gives.
  Home cuts between 4:5 and 1.91:1 (`card_shape` in `state/home.rs`); the post viewer goes from
  9:16 to 1.91:1 (`state/post.rs`).
- A picture fades in over `motion::PICTURE_ARRIVES`, only the first time.
- A picture is never drawn larger than it is: its edge blends with its neighbor's in GPUI's
  atlas.
- An account's picture is `parts::avatar`, which draws the initial while it waits or when it
  has none.
- A video has its sound as the person left it (`reels_muted` in `state/prefs.rs`, muted the
  first time) and its controls over a `media::SCRIM`. It is let go of when it is no longer
  shown.
- `Glow::under` lights what is around a photo or a video.

## Motion

`theme/motion.rs`. Every duration used in the app has its name there.

| Token | ms | What moves |
|---|---|---|
| `INTERACTION` | 180 | A hover, a switch, a tick |
| `PRESS`, `POP` | 280, 420 | The flash of a press; a like that grows |
| `SCREEN_EXIT`, `ENTER` | 120, 300 | One screen giving way to the next |
| `EXIT` | 250 | What leaves alone, such as a toast |
| `STAGGER`, `STAGGER_MOST` | 30, 340 | The wait of each row after the one before, `look.stagger(at)` |
| `MODAL_ENTER`, `MODAL_EXIT` | 380, 140 | A dialog |
| `MENU_ENTER`, `VEIL_LIFTS` | 220, 200 | A menu; the veil when it closes |
| `SLIDE`, `REEL_STEP` | 320, 340 | From one item to the next |
| `PICTURE_ARRIVES` | 260 | A picture decoded |
| `FRAME_OPEN`, `FRAME_CLOSE` | 520, 380 | The rail and the panel |
| `FADE` | 120 | Everything, under reduced motion |

- `ease_out` for what arrives, `ease_in` for a screen that leaves, `ease_in_out` for what
  crosses, `spring` for what lands.
- Pass what travels or grows through `look.moved(lasts, travels, scales)`: under reduced
  motion it answers `FADE`, no travel and no growth. `travels` is in pixels and `scales` is a
  factor, 1 for none.
- Dialogs and menus use `ui/arrive.rs`, which also draws them leaving. Do not animate one by
  hand.
- What moves asks for its own frames (`ui/frames.rs`) and stops asking when it ends. A screen
  at rest draws nothing. What moves by itself, such as the loading ring, asks
  `frames::ambient` first (docs/app.md, "The frame").
- What is animated is opacity, place and size of one layer. Do not animate what makes a list
  measure itself again.

**Shared elements.** What a press opens grows from where it was. `moved_picture` in
`state/profile.rs` gives the place at each moment, with `Rect::toward` and its `Way`. The
profile's picture uses it to its viewer and to its stories, and Home's tray to the stories.
A new one records the bounds of its origin when pressed, draws the picture already decoded
from the first frame, goes back the same way, and falls to a fade when its origin is out of
sight or motion is reduced. The post viewer has none: it rises 12 and fades.

## Accessibility

- Everything pressed has a role and a name; what is only drawn has neither. `parts::said` for
  a text that a screen reader reads.
- Everything a pointer does, the keyboard does. `parts::walk_focus` goes round a trap.
- The seven looks each screen is approved in are the least it holds: light, dark, both with
  more contrast, text at 200%, the smallest window and a large one.

## Checking a change

From `apps/desktop`, on Windows for the pictures (docs/app.md, "What is verified, and what is
not"):

```bash
cargo harness visual <screen>
cargo harness accessibility <screen>
cargo harness visual <screen> --approve
```

The approved pictures are `tests/approved/windows/<screen>.<look>.png`. A new screen or state
is a row of `SCREENS` in `examples/harness/suites.rs`. Look at the pictures before
`--approve`, then `cargo xtask affected` from the root (docs/testing.md, "The flows").

A change to a token, a component or a rule here changes this file in the same commit.
