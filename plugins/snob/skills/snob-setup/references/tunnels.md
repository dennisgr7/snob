# A public HTTPS tunnel to snob

snob's server listens on the computer's loopback (`127.0.0.1:8750` below). A tunnel gives
it a public `https` address, `<URL>`, which the server is told with `--public-url <URL>`
and the client is given as `<URL>/mcp`.

Use the tunnel the person already has. Check in this order, and propose installing one
only when none is there. Each product's own documentation is the reference for its
commands: check `--help` when one below is refused.

## Tailscale Funnel

- Check: `tailscale status` answers, and `tailscale funnel status` says whether Funnel is
  on.
- Start: `tailscale funnel 8750`. It prints the address, `https://<machine>.<tailnet>.ts.net`,
  which stays the same.
- **Funnel, not Serve.** `tailscale serve` and the machine's tailnet address reach only
  the person's own devices. A remote connector is not one of them.
- Funnel has to be allowed for the tailnet. When the command says it is not, it prints a
  link the person opens to allow it.

## cloudflared

- Check: `cloudflared --version`, and `cloudflared tunnel list` for a named tunnel the
  person already runs.
- A named tunnel with a hostname of the person's own keeps one address: point its ingress
  at `http://127.0.0.1:8750`.
- Without an account, `cloudflared tunnel --url http://127.0.0.1:8750` prints a random
  `https://<words>.trycloudflare.com` address that changes at every start. Start the
  tunnel first, then the server with that address, and expect to reconnect the client
  after each restart.

## ngrok

- Check: `ngrok version`, and `ngrok config check` for a configured account.
- Start: `ngrok http 8750`. It prints the address. A free account's address may change
  between starts unless the person has a reserved domain.

## What every tunnel means

- TLS ends at the tunnel. Its provider sees every answer in plain text, other people's
  names and lists included, the key when one is used, and what the person types on snob's
  sign-in page when they sign in through the link. Say so before starting one.
- Where the tunnel offers an access layer of its own, the remote connector has to pass it
  too. Most cannot, so leave it off unless the person knows their client can.
- The server refuses a request whose `Host` is not the loopback address or the one
  `--public-url` names. An address that changed means restarting the server with the new
  one.
- Start order: the tunnel, then `snob mcp --listen 127.0.0.1:8750 --public-url <URL>`
  (with `--oauth` where the client supports it), then the client.
