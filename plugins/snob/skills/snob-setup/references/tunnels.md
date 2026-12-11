# A public HTTPS tunnel to snob

snob's server listens on the computer's loopback (`127.0.0.1:8750` below). A tunnel gives
it a public `https` address, `<URL>`, which the server is told with `--public-url <URL>`
and the client is given as `<URL>/mcp`.

**Prefer Tailscale Funnel.** It ends TLS on the person's own computer: Tailscale's relay
servers pass the encrypted bytes on and cannot read them. cloudflared and ngrok end TLS at
their provider, which then reads everything that passes ([What every tunnel
means](#what-every-tunnel-means)).

Check in this order: Funnel first, then a tunnel the person already has. Propose
installing one only when none is there, and then Tailscale. Each product's own
documentation is the reference for its commands: check `--help` when one below is
refused.

## Tailscale Funnel (recommended)

- Check: `tailscale status` answers, and `tailscale funnel status` says whether Funnel is
  on.
- Start: `tailscale funnel 8750`. It prints the address, `https://<machine>.<tailnet>.ts.net`,
  which stays the same.
- **Funnel, not Serve.** `tailscale serve` and the machine's tailnet address reach only
  the person's own devices. A remote connector is not one of them.
- Funnel has to be allowed for the tailnet. When the command says it is not, it prints a
  link the person opens to allow it.
- TLS ends in Tailscale on this computer, with a certificate Tailscale provisions for the
  `ts.net` name: <https://tailscale.com/kb/1223/funnel> ("How Funnel works").
- Funnel is in beta, serves the public on ports 443, 8443 and 10000 only (the command
  above forwards 443 to 8750), and on macOS needs Tailscale from the App Store or its
  standalone download for a port.

## cloudflared

- Check: `cloudflared --version`, and `cloudflared tunnel list` for a named tunnel the
  person already runs.
- A named tunnel with a hostname of the person's own keeps one address: point its ingress
  at `http://127.0.0.1:8750`.
- Without an account, `cloudflared tunnel --url http://127.0.0.1:8750` prints a random
  `https://<words>.trycloudflare.com` address that changes at every start. Start the
  tunnel first, then the server with that address, and expect to reconnect the client
  after each restart.
- For a hostname served this way, TLS ends at Cloudflare's edge, which decrypts each
  request before passing it on through the tunnel.

## ngrok

- Check: `ngrok version`, and `ngrok config check` for a configured account.
- Start: `ngrok http 8750`. It prints the address. A free account's address may change
  between starts unless the person has a reserved domain.
- `ngrok http` ends TLS at ngrok's edge. ngrok can end it on the person's computer
  instead, with a `tls://` endpoint and a certificate the person provisions and renews
  (<https://ngrok.com/docs/gateway/domains/tls-termination>); the client's cloud must
  trust that certificate. Leave it to a person who already runs one.

## What every tunnel means

- Where TLS ends at the provider (cloudflared, ngrok's `http`), the provider sees every
  answer in plain text, other people's names and lists included, the key when one is
  used, and what the person types on snob's sign-in page when they choose to sign in
  through a link. Say so before starting one. With Funnel, only the person's computer
  and the client see them.
- Where the tunnel offers an access layer of its own, the remote connector has to pass it
  too. Most cannot, so leave it off unless the person knows their client can.
- The server refuses a request whose `Host` is not the loopback address or the one
  `--public-url` names. An address that changed means restarting the server with the new
  one.
- Start order: the tunnel, then `snob mcp --listen 127.0.0.1:8750 --public-url <URL>`
  (with `--oauth` where the client supports it), then the client.
