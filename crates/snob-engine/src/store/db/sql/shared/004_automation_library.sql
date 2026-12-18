-- What each automation keeps of its runs: its library
-- (`automation::automations::results`), files under
-- `automations/<id>/library/` and those it points at in a folder the person
-- chose.
--
-- `kind` is `picture`, `media` or `accounts`. `owned` is 1 for a file in the
-- library's own folder, which the library removes, and 0 for one in the
-- person's folder, which it never removes. `digest` is a picture's, what
-- tells a new one; `count` how many accounts a result of accounts holds.
CREATE TABLE automation_library (
    id INTEGER PRIMARY KEY,
    automation TEXT NOT NULL,
    node INTEGER NOT NULL,
    kind TEXT NOT NULL,
    account TEXT,
    at INTEGER NOT NULL,
    path TEXT NOT NULL,
    owned INTEGER NOT NULL,
    bytes INTEGER NOT NULL,
    digest TEXT,
    count INTEGER
) STRICT;
CREATE INDEX automation_library_by_automation ON automation_library (automation, at);
