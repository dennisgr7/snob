# The website

## Rules

- **Read `web/DESIGN.md` before changing the look**: it is the reasoning behind it.
- **Every word on the page is in `web/src/lib/content.ts`, and it may promise nothing the
  README, `docs/user/` and `--help` do not.** The one exception is the roadmap
  (`/roadmap/`, `ROADMAP`): it speaks of what is not built, marks every item as a plan and
  names no date.
- **No install command names a version.** Workers Builds rebuilds the site only on a push
  that touches `web/`, which a release commit does not, and the version in `Cargo.toml`
  can be ahead of the published release; so the `.deb` commands match the file downloaded
  from the releases page (`snob-v*-<target>.deb`) instead of spelling out its version.
