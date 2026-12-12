# Connecting Cursor and Grok Build to snob

Grok Build is Cursor's editor, its Agents Window and its terminal app; they read the same
plugins and the same MCP files.

## From the plugin, through a team marketplace

snob is not in the public marketplace. A team admin adds it under **Dashboard**,
**Plugins & MCPs**, **Team marketplaces**, **New marketplace**, **Import from a
repository**, with `https://github.com/dennisgr7/snob`. Teams and Enterprise plans only.

1. The plugin's server is the remote one. The admin sets its variable `SNOB_PUBLIC_URL`
   (under **Plugins**, **Configure**) to the tunnel's `<URL>`, without `/mcp`.
2. The tunnel and the server are running: `snob mcp --listen 127.0.0.1:8750 --public-url
   <URL> --oauth`.
3. Connecting opens a page that shows a code. The person runs `snob mcp grants approve
   <CODE>` in a terminal on the computer snob runs on.

The plugin's address is one for the whole team, so it suits a team that shares one snob.

## On the same computer as snob, by hand

No tunnel is needed: Cursor starts the server itself, over stdio.

1. `snob mcp config cursor` prints what to add and where.
2. With the plugin installed too, the person turns its `snob` server off in Cursor's MCP
   settings, so the tools are not offered twice.

To reach a server elsewhere, `snob mcp config cursor --remote <URL>/mcp` prints the
configuration.
