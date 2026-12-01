-- What snob records of its own use, in data/telemetry/telemetry.db: its own
-- file and its own migration chain, apart from every other database, so a
-- damaged one is removed and started again without touching anything a
-- rule reads.
--
-- One row per event. `body` is the event's JSON, a `snob_core::telemetry`
-- value that holds no name, address, path or free text; `kind` and `grade`
-- are copied out of it to be counted and searched by. `run` is the random
-- number of the process that recorded it, `seq` its place in that run.
CREATE TABLE events (
  id    INTEGER PRIMARY KEY,
  at_ms INTEGER NOT NULL,
  run   INTEGER NOT NULL,
  seq   INTEGER NOT NULL,
  kind  TEXT    NOT NULL,   -- `EventKind`'s token
  grade INTEGER NOT NULL,   -- 0 normal, 1 performance, 2 failure, 3 crash
  body  TEXT    NOT NULL
) STRICT;

CREATE INDEX events_at ON events (at_ms);

-- Unique: a panic's record and the events before it are written by the
-- next process from the file the panic left, and some may be here already.
CREATE UNIQUE INDEX events_run ON events (run, seq);

-- The structure of an answer, once however often it was met: `id` is its
-- `ShapeId`, `shape` its `Skeleton`'s JSON, `op` the call first met with it.
CREATE TABLE shapes (
  id       INTEGER PRIMARY KEY,
  op       TEXT    NOT NULL,
  shape    TEXT    NOT NULL,
  first_ms INTEGER NOT NULL,
  last_ms  INTEGER NOT NULL,
  times    INTEGER NOT NULL
) STRICT;

CREATE INDEX shapes_last ON shapes (last_ms);

CREATE TABLE meta (
  key   TEXT PRIMARY KEY,
  value TEXT NOT NULL
) STRICT;
