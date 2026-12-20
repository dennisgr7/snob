# Use it with care

snob is not affiliated with, endorsed by or sponsored by Meta or Instagram. Instagram is a trademark of Meta Platforms, Inc.

## It is unofficial

snob speaks the same web API instagram.com uses, signed in as you. That is outside Instagram's Terms of Use. The usual consequence is that Instagram asks the account to verify itself; it can be worse. Use it on an account you can afford that risk on.

- **Never share your `sessionid`.** It is your signed-in account. snob keeps it in the system keyring.
- **Go slowly.** snob never retries against push-back and never goes faster than a person would. If Instagram asks you to verify, stop, verify in the official app, and wait before using snob again.

## Keep snob at home

Instagram watches where requests come from. A server in a data center, or a sudden change of country, looks like someone else using your account.

- Run snob on your own computer, on the connection you normally use Instagram from.
- Let a cloud agent reach it through a tunnel to your home (Tailscale, `ssh -L`, or a VPN into your network), rather than running snob on the cloud machine.
- If snob has to run elsewhere, send its traffic home through a VPN.

## Agents that run on their own

An agent left to work unattended can make many calls in a row. snob keeps its pace and its daily budget whoever asks, but:

- keep the writes on "ask" in your client's tool permissions; snob cannot tell whether a yes in the chat was yours or the agent's,
- give an unattended agent the reads it needs and nothing else (no `--allow-writes`, no `--any-account`),
- check `snob status --agents` now and then.

## A tunnel sees what passes through it

Where the tunnel's provider ends TLS, as cloudflared and ngrok do, it sees the key, every answer (other people's names and lists included) and what you type when you sign in through a link. Tailscale ends TLS on your own computer, which is why it is the one to prefer. Serve over HTTP only on a machine where nobody else runs code, and revoke the key if you are unsure.
