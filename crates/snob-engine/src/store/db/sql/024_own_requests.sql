-- A follow that became a request is written down too (`own_writes.rs`), as
-- `request`, so a stored row stands as requested until the next walk reads
-- it. Rebuilt by create, copy, drop and rename, since the check on `verb`
-- cannot be altered in place.
CREATE TABLE own_writes_new (
  id        INTEGER PRIMARY KEY,
  at        INTEGER NOT NULL,
  target_pk INTEGER NOT NULL,
  verb      TEXT NOT NULL CHECK (verb IN ('follow', 'unfollow', 'request'))
) STRICT;

INSERT INTO own_writes_new (id, at, target_pk, verb)
  SELECT id, at, target_pk, verb FROM own_writes;

DROP TABLE own_writes;

ALTER TABLE own_writes_new RENAME TO own_writes;

CREATE INDEX own_writes_at ON own_writes (at);
