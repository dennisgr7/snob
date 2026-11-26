-- Whether the walk that made a capture was told by Instagram that it shows
-- only part of the list (`should_limit_list_of_followers` or
-- `_followings` true on a page, `snob_ig::pager::Limited`). Such a capture
-- is never complete; this says why, for what is said of it later (the
-- warning before the next walk, `watch status`). 0 for every capture made
-- before, which no walk was told that of.
ALTER TABLE snapshots ADD COLUMN limited INTEGER NOT NULL DEFAULT 0
  CHECK (limited IN (0, 1));
