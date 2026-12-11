-- Which agent an act came from, as far as it can be checked: the kind the
-- OAuth grant its call came in under records (`grok`, `claude`, `chatgpt` or
-- `agent`, `snob_core::doc::mcp::AgentKind`). NULL for a call over standard
-- input and output or with the server's key, which no grant names, and for
-- every act recorded before this column.
ALTER TABLE mcp_acts ADD COLUMN agent TEXT;
