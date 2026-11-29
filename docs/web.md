# The website

> First draft, 2026-11-29: the sections below `Moved from the old AGENTS.md` were moved
> here whole and not yet rewritten. Where one of them and the code differ, the code is right.

---

Moved from the old AGENTS.md:

`web/`: a static Astro site (Tailwind 4) on Cloudflare Workers from `dist/`
(`wrangler.jsonc`, `snob.dennisgr7.dev`). `web/worker/index.ts` runs for the
hero's videos only, to answer byte ranges, and sets its own headers. Workers
Builds deploys `main` and previews every other branch. Node `24.22.3`, pnpm
`12.18.0` via Corepack, exact versions, a 24 h release quarantine and an
install-script allowlist (`web/pnpm-workspace.yaml`).

`.github/workflows/web.yml`, on changes under `web/`:

```bash
cd web
pnpm install --frozen-lockfile
pnpm exec playwright install --with-deps chromium
pnpm check && pnpm build && pnpm test   # Playwright against `wrangler dev` serving dist/
```

- `web/DESIGN.md` is the reasoning behind the look; a change to the look starts
  there.
- **Every word on the page is in `web/src/lib/content.ts`** (shared by the HTML,
  `llms.txt` and `index.md`), and **it may promise nothing the README and
  `--help` do not.** The version is read from `Cargo.toml`; never copy it.
- Scripts are hashed into the CSP: no `is:inline` code, no `style` attributes;
  everything works without JavaScript.
- `pnpm brand` regenerates `public/` images; `bash web/video/record.sh` then
  `pnpm video` re-film the hero (both committed) when a view it shows changes.
