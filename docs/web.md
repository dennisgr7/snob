# The website

`web/`: a static Astro site (Tailwind 4) on Cloudflare Workers, served from `dist/`
(`wrangler.jsonc`, `snob.dennisgr7.dev`). `web/worker/index.ts` runs for the hero's videos
only, to answer byte ranges, and sets its own headers. Workers Builds deploys `main` and
previews every other branch.

## Toolchain

Node `24.22.3` and pnpm `12.18.0` through Corepack, exact versions, a 24 h release
quarantine and an install-script allowlist (`web/pnpm-workspace.yaml`). `bash
tools/setup.sh --web` installs them (docs/testing.md, "Setting up a checkout").

`.github/workflows/web.yml` runs on changes under `web/`:

```bash
cd web
pnpm install --frozen-lockfile
pnpm exec playwright install --with-deps chromium
pnpm check && pnpm build && pnpm test   # Playwright against `wrangler dev` serving dist/
```

## Rules

- **`web/DESIGN.md` is the reasoning behind the look**; a change to the look starts
  there.
- **Every word on the page is in `web/src/lib/content.ts`** (shared by the HTML,
  `llms.txt` and `index.md`), and **it may promise nothing the README and `--help` do
  not.** The version is read from `Cargo.toml`; never copy it.
- **Scripts are hashed into the CSP**: no `is:inline` code, no `style` attributes;
  everything works without JavaScript.
- **Generated media is committed**: `pnpm brand` regenerates `public/og.png` and,
  through `apps/desktop/assets/app/generate.py`, the favicons (docs/icons.md).
  `bash web/video/record.sh` then `pnpm video` film the hero again when a view it
  shows changes.
