# The website's design

What the site at `snob.dennisgr7.dev` looks like and why, settled with the
maintainer before any of it was built. A change to the look starts here;
`src/pages/design-system` shows every token and component live.

## Who it is for

Two people read the page, in this order:

1. **Someone curious**, often arriving from a phone, who wants to know who does not
   follow them back or to keep a story. The top of the page has to hook them and get
   them to install.
2. **Someone who lives in a terminal**, who wants to see real commands, real output
   and how the tool behaves before trusting it with an account.

So the hero winks and everything below it is technical and direct: the joke is in
the name and the headline, never in the facts.

## Identity

- **Mark**: *snob.* set in IBM Plex Mono bold italic, with the period in the accent
  color: the nose turned up, and the last word on the matter.
- **Accent**: magenta. It says "Instagram" without borrowing Instagram's gradient or
  logo, which the site never uses.
- **Type**: IBM Plex Mono for headlines, navigation, labels and a command set apart from
  the sentence around it; IBM Plex Sans for reading. Plex has a humanist, slightly editorial
  touch that suits the name and stays technical.

## Theme

The page follows the system (`prefers-color-scheme`). There is no toggle, so there
is no script and nothing to remember.

Every text pair passes WCAG AA; the weakest is the accent on the light page
background, 5.78:1 (computed from the tokens of `src/styles/global.css`).

**Terminal blocks are dark in both themes**, as a terminal is, in the palette the TUI
itself uses for states (`--color-term-*` in `global.css`).

## Motion

Nothing moves on scroll. The cursor blinks and hovers take 150 ms; under
`prefers-reduced-motion: reduce` nothing moves at all.

## The page

**How it behaves**: the site always says what the README says, that there is no
official API, that this is outside Instagram's Terms, and that the usual consequence is
a verification check. It never hides it.

### Showing the tool

Commands and output are real text in HTML: selectable, copyable, indexed and readable
by an agent.

The chat in the hero's recording is any agent's client, no vendor's, and it runs on an
invented Instagram, never a real account.

### Install in the hero

Linux gets the install script because many Linux machines have no Homebrew.

### The roadmap

A page of its own, reached from the bar by a control beside Star in the same shape. The
big goal leads, outlined in the accent; every goal wears a chip saying where it stands,
and the page ends on what is installable today, so a plan is never read as a release.

## Behavior and its limits

- **Everything works without JavaScript**; the copy buttons stay hidden then, because
  they could not copy anything.
- **Accessibility**: a skip link, `header`, `nav`, `main` and `footer`, a label on every
  terminal, the TUI's box drawing hidden from screen readers, everything reachable by
  keyboard, nothing that needs hover.
- **Speed**: the largest paint is the headline, which is text.
