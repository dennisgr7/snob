# The command line

## Get started

```bash
snob login      # sign in through a window snob opens, or paste a sessionid
snob whoami
```

Over SSH, `snob login --remote` prints an `ssh` tunnel and a link: you sign in from your own computer, and the session stays on the machine snob runs on.

## Commands

```bash
snob unfollowers                 # you follow them, they do not follow you back
snob fans                        # they follow you, you do not follow them
snob friends                     # you follow each other
snob followers someone           # any list, yours or another account's
snob profile someone             # the profile page: counts, bio, mutuals, highlights
snob pfp someone                 # the profile picture at full size
snob stories someone -d all      # save every story an account has up
snob highlights someone 2 -d all # save everything in its second highlight
snob posts someone               # the posts on its grid
snob posts someone --tab reels   # its reels; or tagged, or reposts
snob post <link> -d all          # one post by its link, every photo and video in it
snob post <link> --comments 5    # the post and five pages of its comments
snob post <link> --replies 3     # and the replies under the first three that have more
snob post <link> --replies-of <comment-pk>  # the replies under one comment, by its id
snob reel <link> -d all          # the same for a reel
snob likers <link>               # who liked a post, as many as Instagram shows
snob tray                        # who you follow has stories up, unseen first; marks nothing seen
snob tray --state unseen         # only those with something new since you last looked
snob feed --pages 3              # your home feed, three pages of it, ads left out
snob feed --no-suggested         # only the posts of accounts you follow
snob fetch <cdn-address>         # one file by its address, no account needed
snob follow someone
snob unfollow someone
snob like <link>                 # like a reel by its link or code (posts are refused)
snob unlike <link>               # take back your like of a reel
snob watch                       # keep watching on a schedule, report changes and new posts
snob status                      # budget left, cooldown, stored lists, agents; sends nothing to Instagram
snob snapshots                   # the captures of your lists stored here; sends nothing to Instagram
snob changes --since 7d          # who joined, left or was renamed between two of them
snob scans                       # every account scanned here, yours first, and what moved since the scan before
snob followers --background      # walk as a job and get its id at once; any list command
snob jobs                        # walks left running, and "snob jobs cancel <id>"
```

On a terminal most commands open a full-screen view you move through with the arrow keys. `snob --help` and `snob <command> --help` list everything.

## Scripts

Every command can print instead, in a stable form a program can read:

- `--format json|ndjson|csv|xlsx|md|table` and `-o <file>`; `--json` for status commands and the writes.
- Down a pipe, output is JSON by default; `--no-interactive` always prints.
- `-o -` is standard output, a downloaded file included: `snob reel <link> -d 1 -o - | ffmpeg -i - ...`
- `-y` answers a command's one confirmation in advance.
- `--dry-run` on a list says what it would cost, and sends nothing; `--max-wait <duration>` stops rather than wait longer for the budget.

## Exit codes

Exit codes are stable. When the output was going to be JSON, a failure is also one JSON object on the last line of standard error.

| Code | Means |
|---|---|
| 0 | worked |
| 1 | failed |
| 2 | bad command line |
| 3 | log in again |
| 4 | the account needs verifying |
| 5 | rate limited or cooling down |
| 130 | stopped |

## List fields, the budget and video quality

- A list's accounts say whether you follow them or asked to (`you_follow`, `you_requested`) and whether they keep Instagram's default picture (`pfp_anonymous`). A post says `views` beside `plays` where Instagram counts views, and `ai_label` where it labels a post as made with AI; a comment says `edited`.
- A list Instagram shows only part of is said to be incomplete, exits 1, and is never compared against.
- `snob status --budget` says what can still be sent today, and exits 5 while cooling down. `snob status --answers` says how long Instagram took to answer; when it is slow, snob waits longer, never shorter.
- **Videos at their best.** With [ffmpeg](https://ffmpeg.org/) (bundled with the app; otherwise `winget install Gyan.FFmpeg`, `scoop install ffmpeg` or `brew install ffmpeg`), a video is saved at its best, usually 1080 wide, without re-encoding. That picture is VP9, which QuickTime does not play: `--quality compat` saves a 720-wide MP4, as snob does without ffmpeg. `--ffmpeg <path>` or `SNOB_FFMPEG` names another ffmpeg.
