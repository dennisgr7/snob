# Security

snob keeps Instagram sessions on your computer and can serve an MCP server over HTTP, so a flaw in it can expose an account. Thank you for reporting one privately.

## Reporting a vulnerability

**Do not open a public issue.** Report it through GitHub instead:

1. Open the repository's [**Security** tab](https://github.com/dennisgr7/snob/security).
2. Choose **Report a vulnerability**.
3. Say what you found, how to reproduce it, and which version (`snob --version`).

Only the maintainers see the report. You can write in English or Spanish.

## What happens next

- You get an answer in the report itself, through GitHub.
- Once it is confirmed, the fix ships in a release, and the advisory is published with it, crediting you if you want.
- Please keep it private until then.

## What counts

For example:

- a session (`sessionid`), an MCP key or a password leaving the machine, or written where it should not be
- the MCP server answering without its key, or from an address that is not loopback
- an agent doing what its settings forbid: writing without a yes, writing a file outside `--downloads-dir`
- an update installed without matching the release's `SHA256SUMS`

Instagram asking an account to verify itself is not a vulnerability in snob; see [Use it with care](docs/user/care.md).

## Supported versions

Only the latest release gets fixes. `snob update` brings you to it.
