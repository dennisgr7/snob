# The website's design

What the site at `snob.dennisgr7.dev` looks like and why. A change to the look starts here;
`src/pages/design-system` shows every token and component live.

## Who it is for

Two people read the page, in this order:

1. **Someone curious**, often arriving from a phone, who wants to know who does not
   follow them back or to keep a story. The top of the page has to hook them and get
   them to install.
2. **Someone who lives in a terminal**, who wants to see real commands, real output
   and how the tool behaves before trusting it with an account.

So the page shows before it tells: the trailer first, then the app, the agent, the
automations and the command line, each on a band of its own with one picture and few
words. The reference (every flag, exit code and webhook header) is in `docs/user/`, one
link away from the band it belongs to. The wink is in the name, never in the facts.

## Identity

The site looks like the trailer and the app, which share one look: quiet pastel grounds,
white cards that float, big tight headlines and small mono labels.

- **Mark**: *snob.* set in IBM Plex Mono bold italic, with the period in the accent
  color: the nose turned up, and the last word on the matter. Beside it in the bar, the
  app's icon: *s.* on a magenta tile.
- **Accent**: magenta. It says "Instagram" without borrowing Instagram's gradient or
  logo, which the site never uses.
- **Type**: Inter for headlines and reading, the app's own face, bold and set tight for a
  headline. IBM Plex Mono for the mark, navigation, labels, stickers and commands: the
  terminal is still where snob comes from.
- **Bands**: each part of the page sits on a tint of its own (pink, blue, cream,
  lavender), as each scene of the trailer does. The command line's band is dark in both
  themes, and the page ends on the brand's magenta, as the trailer does.
- **Stickers**: a tilted mono label, one to a band at most, for the aside a headline has
  no room for.
- **Quiet around them**: the bar has one button, Download; Roadmap and Star are text.
  A band has one small capital label at most, over its headline. A fact about a system or
  a client is mono text, never a chip, and a shadow is neutral and soft.

## Theme

The page follows the system (`prefers-color-scheme`). There is no toggle, so there
is no script and nothing to remember.

Every text pair passes WCAG AA on the page and on every tint; the weakest is the accent
on the light lavender tint, 5.65:1 (computed from the tokens of `src/styles/global.css`).
The names of the app's screens not picked are `faint`, 3.16:1 at its weakest, and only
ever set large and bold.

**Terminal blocks are dark in both themes**, as a terminal is, in the palette the TUI
itself uses for states (`--color-term-*` in `global.css`).

## Motion

Nothing moves on scroll. The cursor blinks and hovers take 150 ms; under
`prefers-reduced-motion: reduce` nothing moves at all. The trailer has sound, so it never
starts by itself: it waits for its play button.

## The page

**How it behaves**: the site always says what the README says, that there is no
official API, that this is outside Instagram's Terms, and that the usual consequence is
a verification check. It never hides it.

### Showing the tool

Commands and output are real text in HTML: selectable, copyable, indexed and readable
by an agent.

The app is shown by its own approved screenshots (`apps/desktop/tests/approved/`), read
at build time, light or dark with the page: a picture on the site is what the app's tests
hold it to, on invented accounts. The screens are a group of radio buttons, so picking one
needs no script.

The trailer (`pnpm trailer` encodes `video/trailer/trailer.mp4` for the page) and the
terminal recording both run on an invented Instagram, never a real account. The trailer
names the clients it was filmed in; the page names a client in text alone, never by
its logo.

### Download

A page of its own, reached from the bar and from both ends of the home page. Three cards,
one a system, each with the latest release and the install script, which installs the
app too; the card of the visitor's system comes first. Below them, every other way to
install, which a package manager's reader looks for by name. Linux gets the install
script because many Linux machines have no Homebrew.

### The roadmap

A page of its own, reached from the bar by a link beside Star in the same shape. It is
a short board of two columns: being built, and planned. Each goal opens on a still of the
product (built to the stageshow rules in plain HTML: quiet
bars, real words only on what the goal is about, the frame cut by the card), so the page
stays one screen of reading. What is released is on the home page, so a plan is never read
as a release.

## Behavior and its limits

- **Everything works without JavaScript**; the copy buttons stay hidden then, because
  they could not copy anything.
- **Accessibility**: a skip link, `header`, `nav`, `main` and `footer`, a label on every
  terminal, the TUI's box drawing hidden from screen readers, everything reachable by
  keyboard, nothing that needs hover.
- **Speed**: the largest paint is the headline, which is text. Neither video loads a byte
  before it plays, and a screenshot not on show is not fetched.
