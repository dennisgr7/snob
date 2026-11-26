-- When each page of a walk was saved, so a follow, an unfollow or a request
-- made through snob while the walk ran is set on the rows read before it
-- and not on those read after, which show it (`own_writes::stand`). A walk
-- resumed a day later keeps its first pages' times.
--
-- One row a page that added accounts, keyed by the ordinal of its first, so
-- a row's page is the one with the greatest `first_ordinal` at or below its
-- own: a row a page of 8 to 12 accounts, not a column on every member row
-- of the table 010 measured. A capture from before this has none, and its
-- rows stand by the writes since it was taken.
CREATE TABLE snapshot_pages (
  snapshot_id   INTEGER NOT NULL REFERENCES snapshots(id) ON DELETE CASCADE,
  first_ordinal INTEGER NOT NULL,
  read_at       INTEGER NOT NULL,
  PRIMARY KEY (snapshot_id, first_ordinal)
) STRICT, WITHOUT ROWID;
