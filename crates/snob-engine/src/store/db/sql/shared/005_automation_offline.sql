-- A run that ended for want of a network, before Instagram answered: no DNS,
-- no route, no connection (`automations::run::offline`). The newest run of an
-- automation so marked does not count as its schedule's run, so the next
-- look of a timer runs it again (`Shared::newest_run_offline`). 0 in the rows
-- from before it.
ALTER TABLE automation_runs ADD COLUMN offline INTEGER NOT NULL DEFAULT 0;
