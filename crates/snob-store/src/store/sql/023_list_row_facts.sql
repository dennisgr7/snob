-- Two facts a list row is answered with, kept where a list is shown from.
--
-- `users.pfp_anonymous` is Instagram's `has_anonymous_profile_picture`, the
-- latest known like `pfp_url`, and goes with the address it came with
-- (`users::upsert`). NULL is not known.
--
-- `snapshot_members.standing` is how the viewer stood with the row as of the
-- walk that read it (`show_many`): NULL not known, else bit 1 follows and
-- bit 2 requested. One column rather than two: about 1 byte a member row,
-- on the table 010 measured at 20 bytes a row. Every existing row is NULL,
-- read as unknown.
ALTER TABLE users ADD COLUMN pfp_anonymous INTEGER;

ALTER TABLE snapshot_members ADD COLUMN standing INTEGER
  CHECK (standing IS NULL OR standing BETWEEN 0 AND 3);
