# Connecting Grok Bot to snob

Grok Bot reaches a remote MCP server from its own cloud, so the address has to be public
(`<URL>` from the tunnel). Its own computer is a cloud computer every Bot of the account
shares, which is why snob on it is the last resort.

Grok Bot installs plugins from the marketplace it shows under **Connect apps**, which does
not list snob. So the person adds snob as a custom connector, by hand, as below.

## Remote, on the person's computer (recommended)

1. The tunnel and the server are running: `snob mcp --listen 127.0.0.1:8750 --public-url
   <URL> --oauth`.
2. The person adds the connector themselves, in the desktop app: **Connect apps**, then
   **Add a custom connector** at the bottom. **Name**: `snob`. **Type**: **Remote
   HTTPS**. **Server URL**: `<URL>/mcp`. Then **Add plugin**.
3. With OAuth, leave the headers and the client id empty. Connecting opens a page that
   shows a code, and the person runs `snob mcp grants approve <CODE>` in a terminal on
   their own computer. The question there names Grok and the host the code goes to.
4. With the key instead, the person adds an **HTTP header** in that form:
   `Authorization` with the value `Bearer <key>`, pasted by them. Never in the chat.
5. A team whose admin restricts MCP servers may refuse to save the connector: the admin
   allows it.

Over the remote connection Grok Bot shows snob's questions as approval cards. `snob_login`
opens snob's window on the person's computer; where Grok shows snob's form, the person may
choose a link instead, which Grok shows them to open.

## On the Bot's own computer (last resort)

Only after the person's explicit yes to the risks the skill lists.

1. Install snob and a Chromium-based browser on the Bot's computer.
2. The person adds the connector: **Connect apps**, **Add a custom connector**, **Type**:
   **Command**, **Command**: `snob`, **Arguments**: `mcp`. Then **Add plugin**.
3. It is available to every Bot of the account, as the stored Instagram session is.
4. `snob_login` opens snob's login window on that computer's screen. The person opens the
   computer's view and signs in themselves; you never type there for them.
5. No card is drawn for a command connector: a yes to a write is asked in the chat.

## Running commands on the person's computer

Each command you run there is shown to the person for approval. Say what it does first,
run one at a time, and never chain an install with something else.
