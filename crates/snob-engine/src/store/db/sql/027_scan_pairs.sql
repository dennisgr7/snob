-- A pair of whole captures that a scan or a crossing read as one moment,
-- whatever their own times: both lists were walked then, or their counters
-- were polled then and had not moved (`engine::cross`). A stored scan is the
-- newest pair (`snapshots::pairs`): one of these, or two captures taken
-- close enough together to be of one moment. Before this, only the latter
-- were pairs, so a scan that found both lists unchanged since they were read
-- apart stored none.
CREATE TABLE scan_pairs (
  followers_id INTEGER NOT NULL REFERENCES snapshots(id) ON DELETE CASCADE,
  following_id INTEGER NOT NULL REFERENCES snapshots(id) ON DELETE CASCADE,
  crossed_at   INTEGER NOT NULL,
  PRIMARY KEY (followers_id, following_id)
) STRICT, WITHOUT ROWID;

CREATE INDEX scan_pairs_by_following ON scan_pairs (following_id);
