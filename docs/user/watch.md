# Watching accounts and webhooks

`snob watch` reads the accounts you name on a schedule and reports who followed, who left, who was renamed and what was posted. The app's automations do the same from a canvas.

| Command | Does |
|---|---|
| `snob watch --webhook <url>` | posts each report as JSON; `--webhook-format slack\|discord\|ntfy\|text` sends a summary in that service's shape |
| `snob watch --days 1,15 --at 09:00` | runs on days of the month; `--days "first mon"` and `--months jan,jul` too |
| `snob watch unit --install` | installs a systemd timer, launch agent or scheduled task that runs what is due every 15 minutes |
| `snob watch automations` | lists `watch.toml`'s automation and the app's, with their next run and how their last runs went |
| `snob watch start <id>` | starts a run of one now |
| `snob watch deliver` | sends what a receiver that was down is still owed |

In `watch.toml`, `[account.posts]` reports each new post of an account, and `save_to = '<directory>'` keeps its photos and videos.

## What a webhook receives

Each report is one POST, sent again until a 2xx comes back (for a week, once a run), so **deduplicate on `run.id`**, also sent as the `X-Snob-Delivery` header.

- `X-Snob-Event`: `watch.changes`, `watch.heartbeat`, or `watch.preflight` from `snob watch check`
- `X-Snob-Attempt`: which try this is
- `X-Snob-Signature: sha256=<hex>`: with a signing key, the HMAC-SHA256 of the exact body
- `User-Agent`: `snob/<version>`

With `format = "json"`, the default, the body is the report below plus a `summary`; the other formats send the summary alone.

```json
{
  "schema": 1,
  "event": "watch.changes",
  "run": {
    "id": "f1e2d3c4b5a69788-42",
    "at": 1763196400,
    "at_iso": "2025-11-15T08:46:40Z",
    "looked": true,
    "requests": 6,
    "lists": [
      { "kind": "followers", "skipped": null },
      { "kind": "following", "skipped": null }
    ],
    "posts": { "skipped": null },
    "due_at": 1763190000,
    "due_at_iso": "2025-11-15T07:00:00Z",
    "began_at": 1763196380,
    "began_at_iso": "2025-11-15T08:46:20Z",
    "ended_at": 1763196400,
    "ended_at_iso": "2025-11-15T08:46:40Z",
    "late_by": 6380,
    "late": true,
    "tool": { "name": "snob", "version": "0.9.0" }
  },
  "viewer": { "pk": 42, "username": "me" },
  "account": { "pk": 42, "username": "me", "is_self": true },
  "lists": {
    "followers": {
      "basis": "compared",
      "since": 1763110000,
      "since_iso": "2025-11-14T08:46:40Z",
      "until": 1763196400,
      "until_iso": "2025-11-15T08:46:40Z",
      "count": 310
    },
    "following": null
  },
  "posts": {
    "basis": "compared",
    "since": 1763110000,
    "since_iso": "2025-11-14T08:46:40Z",
    "until": 1763196400,
    "until_iso": "2025-11-15T08:46:40Z",
    "pages_read": 1,
    "complete": true
  },
  "counts": {
    "followers_gained": 1,
    "followers_lost": 0,
    "following_gained": 0,
    "following_lost": 0,
    "renamed": 0,
    "posts_new": 1,
    "total": 1
  },
  "events": {
    "followers_gained": [
      { "pk": 1001, "username": "someone", "profile_url": "https://www.instagram.com/someone/" }
    ],
    "followers_lost": [],
    "following_gained": [],
    "following_lost": [],
    "renamed": [],
    "posts_new": [
      {
        "pk": "3800000000000000001",
        "code": "DSs0gAAAAAB",
        "url": "https://www.instagram.com/p/DSs0gAAAAAB/",
        "kind": "photo",
        "taken_at": 1763190000,
        "taken_at_iso": "2025-11-15T07:00:00Z",
        "pinned": false,
        "item_count": 1,
        "caption": "Open day this Friday",
        "saved": null
      }
    ]
  }
}
```

- `counts.total` counts the lists' changes and renames; `counts.posts_new` counts the new posts beside it.
- A list or the posts that could not be read say why in `run.lists[].skipped` and `run.posts.skipped`, so an empty report is told from one that could not look.
- `due_at` is `null` for a run started by hand; `late` says a run began more than half an hour past its moment.
- New fields may be added; `schema` changes only when one is removed or changes meaning.
