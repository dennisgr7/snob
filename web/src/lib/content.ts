import { SITE } from './site.ts';
import type { TerminalLine } from './terminal.ts';
import { VERSION } from './version.ts';


export type Platform = 'windows' | 'macos' | 'linux' | 'mobile';

export interface InstallBlock {
  label?: string;
  commands: readonly string[];
}

export interface TextLink {
  text: string;
  href: string;
}

export function splitAround(line: string, link: TextLink | undefined): [string, string] | undefined {
  if (!link) return undefined;
  const at = line.indexOf(link.text);
  return at < 0 ? undefined : [line.slice(0, at), line.slice(at + link.text.length)];
}

export interface InstallMethod {
  id: string;
  name: string;
  note: string;
  tool?: TextLink;
  blocks: readonly InstallBlock[];
  link?: { label: string; href: string };
}

const RELEASES = `${SITE.repository}/releases/latest`;

export const INSTALL = [
  {
    id: 'homebrew',
    name: 'macOS · Linux',
    note: 'With Homebrew.',
    tool: { text: 'Homebrew', href: 'https://brew.sh/' },
    blocks: [{ commands: [`brew tap dennisgr7/snob ${SITE.repository}`, 'brew install snob'] }],
  },
  {
    id: 'installer',
    name: 'Windows',
    note: 'The setup.exe for your architecture, from the releases page: the app with the command line, or the command line alone, for your account and without administrator rights.',
    blocks: [],
    link: { label: 'Releases', href: RELEASES },
  },
  {
    id: 'scoop',
    name: 'Windows · Scoop',
    note: 'With Scoop, on Windows 11.',
    tool: { text: 'Scoop', href: 'https://scoop.sh/' },
    blocks: [{ commands: [`scoop bucket add snob ${SITE.repository}`, 'scoop install snob'] }],
  },
  {
    id: 'deb',
    name: 'Debian · Ubuntu',
    note: 'The .deb for your architecture, downloaded from the releases page.',
    blocks: [
      { label: 'x86_64', commands: [`sudo apt install ./snob-v${VERSION}-x86_64-unknown-linux-musl.deb`] },
      { label: 'ARM64', commands: [`sudo apt install ./snob-v${VERSION}-aarch64-unknown-linux-musl.deb`] },
    ],
    link: { label: 'Releases', href: RELEASES },
  },
  {
    id: 'script',
    name: 'Script',
    note: 'Without a package manager.',
    blocks: [
      {
        label: 'macOS · Linux',
        commands: [`curl -fsSL ${SITE.raw}/packaging/install.sh | sh`],
      },
      {
        label: 'Windows 11 · PowerShell',
        commands: [`irm ${SITE.raw}/packaging/install.ps1 | iex`],
      },
    ],
  },
  {
    id: 'source',
    name: 'From source',
    note: 'With Rust and a C compiler.',
    blocks: [{ commands: [`cargo install --locked --git ${SITE.repository} snob-cli`] }],
  },
] as const satisfies readonly InstallMethod[];

type InstallId = (typeof INSTALL)[number]['id'];

const method = (id: InstallId): InstallMethod => INSTALL.find((m) => m.id === id)!;

export const HERO_TAB: Record<Platform, InstallId> = {
  macos: 'homebrew',
  windows: 'installer',
  linux: 'script',
  mobile: 'homebrew',
};

export const ON_A_PHONE = 'Snob runs on your computer: Windows 11, macOS and Linux.';

export interface System {
  id: Exclude<Platform, 'mobile'>;
  name: string;
  arches: readonly string[];
  carries: string;
  script: InstallBlock;
}

const [unixScript, windowsScript] = method('script').blocks as [InstallBlock, InstallBlock];

export const SYSTEMS: readonly System[] = [
  {
    id: 'windows',
    name: 'Windows 11',
    arches: ['x86_64', 'ARM64'],
    carries: 'The app as an installer.',
    script: windowsScript,
  },
  {
    id: 'macos',
    name: 'macOS',
    arches: ['Apple Silicon'],
    carries: 'The app as a .dmg.',
    script: unixScript,
  },
  {
    id: 'linux',
    name: 'Linux',
    arches: ['x86_64', 'ARM64'],
    carries: 'The app as an archive, and the command line as a .deb.',
    script: unixScript,
  },
];

export const ARM = {
  label: 'ARM ready',
  text: 'A native ARM64 build on every system, nothing emulated: Apple Silicon Macs, Windows 11 on ARM laptops, and ARM64 Linux, Raspberry Pi included.',
} as const;

export const STAR = {
  label: 'Star',
  where: 'on GitHub',
  line: 'Useful to you? A star on GitHub helps other people find it.',
  link: 'Star it on GitHub',
} as const;

export const ROADMAP_LINK = { href: '/roadmap/', label: 'Roadmap' } as const;
export const DOWNLOAD_LINK = { href: '/download/', label: 'Download' } as const;

export const NAV = {
  label: 'Sections',
  home: `${SITE.name}, home`,
  links: [
    { href: '/#app', label: 'app' },
    { href: '/#agents', label: 'agents' },
    { href: '/#automations', label: 'automations' },
    { href: '/#command-line', label: 'command line' },
  ],
} as const;

export const FOOTER = {
  disclaimer: 'Not affiliated with Instagram or Meta.',
  license: 'MIT',
  source: 'GitHub',
  docs: 'Docs',
  index: 'llms.txt',
  by: 'by',
} as const;

export type Sample = readonly TerminalLine[];

export interface Point {
  term: string;
  means: string;
}

export const TAGLINE = 'Instagram on your desktop. Tools for you and your AI agents.';

export const HERO = {
  title: 'Instagram, on your',
  accent: 'desktop.',
  lead: "A native Instagram client with the tools Instagram does not give you: who doesn't follow you back, automations, a command line, and an MCP server for your AI agent.",
  source: 'View on GitHub',
  facts: [...SYSTEMS.map((system) => system.name), 'MIT licensed'],
} as const;

export const HOME_TITLE = `${SITE.name}, a native ${SITE.category}, with tools for you and your AI agents`;

export const OG_ALT = `${SITE.name}: who doesn't follow you back?`;

export const TRAILER = {
  mp4: '/video/trailer.mp4',
  poster: '/video/trailer.webp',
  play: 'Play the trailer',
  description:
    'The snob trailer, on invented accounts. An AI agent reads the posts and stories of two football clubs through snob and compares their design with a third; another sets up an automation that saves new posts every Monday; one in a terminal answers "who doesn\'t follow me back?"; another checks whether what a reel says is true. Then the desktop app: a profile, Home, a post with its comments, Reels and an automation on its canvas. Then the command line, listing the accounts that do not follow back.',
} as const;

export interface Screen {
  id: 'home' | 'profiles' | 'lists' | 'reels' | 'automations';
  name: string;
  text: string;
  alt: string;
}

export const APP = {
  id: 'app',
  eyebrow: 'The desktop app',
  title: 'Made for the',
  accent: 'big screen.',
  lead: 'A native window on your desktop, with several accounts, a command palette, notifications, and light and dark themes.',
  screensLabel: 'Screens of the app',
  screens: [
    {
      id: 'home',
      name: 'Home',
      text: 'The stories of who you follow, your feed, and a summary of your last scan.',
      alt: 'Home in the snob app: the stories of who you follow, the feed and the last scan',
    },
    {
      id: 'profiles',
      name: 'Profiles',
      text: 'Posts, reels, stories and highlights, and a download of every photo and video.',
      alt: 'A profile in the snob app, on its reels',
    },
    {
      id: 'lists',
      name: 'Lists',
      text: 'Followers, following, who does not follow you back, fans and friends. Scan once, then see who joined, left or was renamed.',
      alt: 'A follower list in the snob app',
    },
    {
      id: 'reels',
      name: 'Reels',
      text: 'A Reels section, at the pace you watch.',
      alt: 'The Reels section of the snob app',
    },
    {
      id: 'automations',
      name: 'Automations',
      text: 'Built on a canvas: on a schedule or by hand, reporting to you, another app or a webhook.',
      alt: 'An automation on its canvas in the snob app: a schedule, a read, a filter and a webhook',
    },
  ] as readonly Screen[],
  sticker: 'stories, in Incognito by default',
  note: "The pictures come from the app's test suite, with invented accounts.",
} as const;

export const DOCS = {
  agents: { text: 'Every tool and setting', href: `${SITE.docs}/agents.md` },
  watch: { text: 'Schedules, and what a webhook receives', href: `${SITE.docs}/watch.md` },
  commandLine: { text: 'Every command, format and exit code', href: `${SITE.docs}/command-line.md` },
  care: { text: 'Use it with care', href: `${SITE.docs}/care.md` },
  install: { text: 'Install, update and remove', href: `${SITE.docs}/install.md` },
} as const satisfies Record<string, TextLink>;

export const AGENTS = {
  id: 'agents',
  eyebrow: 'The MCP server',
  title: 'Now hand it to',
  accent: 'your agent.',
  lead: "snob mcp serves the same client to your AI agent. It reads freely, asks you before it reads another account's lists or goes past the day's budget, and writes only when you allow it, each time after your yes. It never signs in for you.",
  asksLabel: 'Ask it things like',
  asks: [
    "Who doesn't follow me back?",
    'Watch this reel and check online whether what it says is true.',
    'Back up all my posts and stories.',
  ],
  clientsLabel: 'Works with',
  clients: ['Claude Code', 'Claude Desktop', 'ChatGPT', 'Codex', 'Cursor', 'VS Code', 'Antigravity'],
  others: 'and others',
  sample: {
    label: 'Printing the MCP configuration for Claude Code',
    lines: [
      { command: 'snob mcp config claude-code' },
      { output: '{' },
      { output: [{ text: '  "mcpServers"', tone: 'info' }, ': {'] },
      { output: [{ text: '    "snob"', tone: 'info' }, ': {'] },
      { output: [{ text: '      "args"', tone: 'info' }, ': ["mcp"],'] },
      { output: [{ text: '      "command"', tone: 'info' }, ': "…/snob"'] },
      { output: '    }' },
      { output: '  }' },
      { output: '}' },
      { output: [{ text: 'also agy, claude-desktop, codex, cursor and vscode', tone: 'dim' }] },
    ] as Sample,
  },
  connect: 'Or connect it from the app, in Settings › Agents (MCP) › Connect an app.',
} as const;

export interface Step {
  name: string;
  note: string;
}

export const AUTOMATIONS = {
  id: 'automations',
  eyebrow: 'Automations',
  title: 'Set a schedule,',
  accent: 'and get told what changed.',
  lead: 'Built on a canvas in the app or in watch.toml: snob reads the accounts you name on a schedule and reports who followed, who left, who was renamed and what was posted.',
  flowLabel: 'An automation, step by step',
  flow: [
    { name: 'On a schedule', note: 'Every 6 hours' },
    { name: 'Followers and following', note: 'Your account' },
    { name: 'Only what changed', note: 'Since the last run' },
    { name: 'Send to a webhook', note: 'A server of yours' },
  ] as readonly Step[],
  sticker: 'trigger → action → output',
  outputs:
    'Each report goes to you, to another app or to a webhook: a server of yours, signed when you give it a key, or Slack, Discord or ntfy as a message.',
  sample: {
    label: 'One run of the monitor',
    lines: [
      { command: 'snob watch once' },
      { output: 'Changes for @me since Aug 14 at 09:12' },
      { output: [{ text: '  followers gained: 1', tone: 'ok' }] },
      { output: [{ text: '  followers lost: 1', tone: 'error' }] },
    ] as Sample,
  },
} as const;

export interface Command {
  command: string;
  means: string;
}

export const COMMAND_LINE = {
  id: 'command-line',
  title: 'And a',
  accent: 'command line.',
  lead: 'Every list, profile, post and story as a full-screen view in the terminal, or as JSON, CSV or a spreadsheet for your scripts.',
  sticker: '--format json',
  view: {
    label: 'The unfollowers view on a terminal',
    twin: 'On a terminal, the view (its frame left out):',
    lines: [
      { command: 'snob unfollowers' },
      { output: [{ text: '╭ unfollowers of @me — 3 accounts', tone: 'dim' }], art: true },
      { output: [{ text: '> ', tone: 'prompt' }, 'anna.example    Anna Example'] },
      { output: '  bob_builds      Bob' },
      { output: ['  camille.k       Camille     ', { text: 'verified', tone: 'dim' }] },
      { output: [{ text: '╰ ↑↓ move · enter open profile · / filter · q quit', tone: 'dim' }], art: true },
    ] as Sample,
  },
  commandsLabel: 'A few of its commands',
  commands: [
    { command: 'snob login', means: 'sign in through a window snob opens' },
    { command: 'snob unfollowers', means: 'you follow them, they do not follow you back' },
    { command: 'snob profile someone', means: 'the profile page: counts, bio, mutuals, highlights' },
    { command: 'snob post <link> -d all', means: 'one post by its link, every photo and video in it' },
    { command: 'snob watch --webhook <url>', means: 'watch on a schedule and post each report as JSON' },
  ] as readonly Command[],
} as const;

export const RECORDING = {
  webm: '/video/hero.webm',
  mp4: '/video/hero.mp4',
  poster: '/video/hero.webp',
  pause: { text: '[pause]', label: 'Pause the recording' },
  play: { text: '[play]', label: 'Play the recording' },
  caption: '# the command line and the MCP server at work, on an invented account',
  description:
    'A recording of two of snob’s tools, the command line and the MCP server, on an invented Instagram account. In the terminal, snob scan shows how its followers and following cross, opens the 14 accounts it follows that do not follow it back, and the profile of one of them; snob profile shows another account, its two stories up, and keeps one. Then, in a chat, an AI agent answers "Who doesn’t follow me back?" through snob’s MCP server, and unfollows one account once the person ticks "Go ahead" in the form snob asks with.',
} as const;

export const BEHAVIOR = {
  id: 'behavior',
  eyebrow: 'How it behaves',
  title: 'A light client,',
  accent: 'on purpose.',
  lead: "snob signs in as you and sends its requests from a Chrome, Edge, Brave or Chromium already on your machine, at a human pace. It never stores your password, and it never reads your own browser's cookies.",
  honest:
    "There is no official API for most of this, so snob uses the same web API instagram.com uses, signed in as you. That is outside Instagram's Terms of Use, and the usual consequence is that Instagram asks the account to verify itself. snob keeps to modest volumes, sends only the web app's own requests, and stops at the first sign of push-back. Use it from the connection you normally browse from.",
  label: 'How snob behaves',
  checks: [
    { output: [{ text: '✓ ', tone: 'ok' }, '12 accounts a page, 1 to 3 seconds apart'] },
    { output: [{ text: '✓ ', tone: 'ok' }, 'a rest of 5 to 15 minutes every 40 pages'] },
    { output: [{ text: '✓ ', tone: 'ok' }, "five writes, ever: follow, unfollow, a like, a post's save and its repost, each on your own act"] },
    { output: [{ text: '✓ ', tone: 'ok' }, 'only the app marks anything as seen: its Reels, and its stories with Incognito off'] },
    { output: [{ text: '✓ ', tone: 'ok' }, 'the session is stored on your machine, in the system keyring when there is one'] },
    { output: [{ text: '! ', tone: 'warn' }, 'the first push-back stops it, and it cools down'] },
  ] as Sample,
} as const;

export const DOWNLOAD = {
  pageTitle: `Download · ${SITE.name}`,
  description: `Download ${SITE.name} for Windows 11, macOS and Linux: the latest release, or one command in a terminal.`,
  title: 'Download',
  accent: 'snob.',
  lead: 'For Windows 11, macOS and Linux. snob sells nothing, and there is no account to make.',
  release: { label: 'Latest release', where: 'on GitHub', href: RELEASES },
  yours: 'your system',
  systemsLabel: 'Systems',
  script: 'Or with the install script, the app included:',
  editions: {
    title: 'Two editions, one release',
    points: [
      { term: 'Desktop', means: 'the app, the command line and a minimal build of ffmpeg' },
      { term: 'Command line', means: 'snob alone, with the MCP server and the monitor in it' },
    ] as readonly Point[],
  },
  needs: {
    title: 'What it needs',
    points: [
      { term: 'A Chromium-based browser', means: 'Chrome, Edge, Brave or Chromium; no window is ever shown' },
      { term: 'On Linux', means: 'the app also needs libasound.so.2 (ALSA)' },
    ] as readonly Point[],
  },
  after: {
    title: 'Afterwards',
    points: [
      { term: 'snob update', means: 'updates snob the way it was installed' },
      { term: 'snob purge', means: 'removes everything snob stored on the machine, sessions included; run it before uninstalling' },
    ] as readonly Point[],
  },
  ways: {
    id: 'ways',
    title: 'Every way',
    accent: 'to install it.',
    lead: 'Homebrew, Scoop, the .deb and cargo install the command line, which carries the MCP server and the monitor. The Windows installer and the install script install the app with it where the release has one for your machine.',
  },
} as const;

export const CLOSING = {
  label: 'Download snob',
  tagline: TAGLINE,
} as const;

export interface Goal {
  id: string;
  name: string;
  description: string;
  tag?: string;
  parts?: readonly Point[];
}

export const ROADMAP = {
  title: 'Roadmap',
  lead: 'What comes next for snob: what is being built now, and what is planned after it. Plans, not releases: nothing here has a date, and what you can install today is on the home page.',
  pageTitle: `Roadmap · ${SITE.name}`,
  description: `What comes next for ${SITE.name}: an engine of its own in Rust and a smart search being built, and a native Android app with its own MCP server.`,
  next: {
    title: 'Planned',
    goals: [
      {
        id: 'android',
        name: 'snob for Android',
        tag: 'the big one',
        description: 'The same client in your pocket, on the same engine and the same light pace toward Instagram.',
        parts: [
          { term: 'Native', means: 'an Android app of its own, not a web page in a frame' },
          { term: 'Every screen', means: 'phones, tablets, foldables, folded or open' },
          { term: 'Its own MCP server', means: 'built in, for an AI agent on the same device' },
        ],
      },
    ] as readonly Goal[],
  },
  building: {
    title: 'Being built',
    goals: [
      {
        id: 'rust-engine',
        name: 'An engine of its own, in Rust',
        tag: 'under the hood',
        description:
          'Today snob talks to Instagram through a headless Chromium behind it. That engine is being moved to Rust, so snob sends the same requests itself.',
      },
      {
        id: 'smart-search',
        name: 'Smart search in the app',
        description: 'One search box in the desktop app for accounts, lists, posts and saved media, found by what you mean, not only by the exact name.',
      },
    ] as readonly Goal[],
  },
  still: {
    query: 'who stopped following me this week',
    results: [
      { name: 'anna.example', note: 'left Tuesday' },
      { name: 'bob_builds', note: 'left Sunday' },
    ],
    mcp: 'MCP on',
    engine: { today: 'today', next: 'next', from: 'snob', through: 'Chromium', to: 'Instagram', own: 'Rust' },
  },
  ideas: 'Something you would like to see here?',
  ideasLink: 'Open an issue on GitHub',
  releases: 'Releases',
} as const;

export const LLMS = {
  home: 'what snob is, what its app, its MCP server, its automations and its command line do, how it behaves, and where to get it.',
  download: 'the latest release, every way to install snob, what it needs, and how to update and remove it.',
  roadmap: 'what comes next: an engine of its own in Rust and a smart search in the desktop app, then a native Android app with its own MCP server.',
  repository: 'source code, releases and the README.',
} as const;
