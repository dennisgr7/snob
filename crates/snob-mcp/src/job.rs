//! What a job's document is told back to the client as: the walk's answer
//! once it has one, and otherwise how the job stands and how to ask again.
//!
//! **A finished job answers as the call would have** ([`finished_of`],
//! [`walk_kind_of`]): through `answer::from_walk`, keyed on the tool and limit
//! the job recorded.

use serde_json::{Value, json};

use super::answer::{self, Answer, WalkKind};
use super::child::Finished;
use super::pages::Whole;
use crate::exit::ExitCode;

/// The document a `snob __job` child printed: an object with a job's id, from a
/// child that exited 0.
pub fn document(finished: Finished) -> Result<Value, Box<Finished>> {
    let is_one = finished.code == ExitCode::Ok
        && finished
            .json
            .as_ref()
            .and_then(|doc| doc.get("job_id"))
            .is_some_and(Value::is_string);
    match finished.json {
        Some(doc) if is_one => Ok(doc),
        json => Err(Box::new(Finished { json, ..finished })),
    }
}

/// The walk's answer a job's document carries under `finished`, as a call's
/// child is read (`child.rs`): `None` while the walk has not ended.
pub fn finished_of(doc: &Value) -> Option<Finished> {
    let finished = doc
        .get("finished")
        .filter(|finished| finished.is_object())?;
    let number = finished
        .get("exit_number")
        .and_then(Value::as_i64)
        .and_then(|number| i32::try_from(number).ok());
    let code = match number {
        Some(number) => crate::exit::outcome_of(number).unwrap_or(ExitCode::Error),
        // Killed past its grace after being asked to stop: stopped, as a
        // call's child killed the same way is read.
        None if matches!(
            doc.get("status").and_then(Value::as_str),
            Some("canceled" | "stopped")
        ) =>
        {
            ExitCode::Interrupted
        }
        None => ExitCode::Error,
    };
    // What the walk printed, as `jobs::show::finished` read it: JSON, or the
    // text it was when it was not.
    let (json, text) = match finished.get("output") {
        None | Some(Value::Null) => (None, String::new()),
        Some(Value::String(text)) => (None, text.clone()),
        Some(output) => (Some(output.clone()), String::new()),
    };
    Some(Finished {
        code,
        json,
        text,
        error: finished
            .get("error")
            .filter(|error| error.is_object())
            .cloned(),
        said: finished
            .get("said")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        served: finished
            .get("served")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default(),
    })
}

/// Whether a finished walk's result was swept already (`jobs::sweep`, a day
/// after it ended): it exited 0 and its output is gone.
pub fn result_gone(walk: &Finished) -> bool {
    walk.code == ExitCode::Ok && walk.json.is_none() && walk.text.trim().is_empty()
}

/// Derives the [`WalkKind`] and pagination parameters from a job document and
/// requested `offset`.
pub fn walk_kind_of(doc: &Value, offset: usize) -> WalkKind {
    let limit = doc
        .get("arguments")
        .and_then(|a| a.get("limit"))
        .and_then(Value::as_u64)
        .and_then(|n| usize::try_from(n).ok());
    walk_kind_for(doc.get("tool").and_then(Value::as_str), offset, limit)
}

/// The [`WalkKind`] of a walk started by `tool`, handed back from `offset`
/// under the call's `limit`: a scan's for `snob_scan`, a list's otherwise.
pub fn walk_kind_for(tool: Option<&str>, offset: usize, limit: Option<usize>) -> WalkKind {
    match tool {
        Some("snob_scan") => WalkKind::Scan,
        _ => WalkKind::List {
            offset,
            limit,
            paginate: true,
        },
    }
}

/// What `snob __job start` printed when it failed with no job to show (no
/// session, a walk refused before it started), as the call `tool` that
/// started it is answered: **read as that call's walk**, a list's under its
/// `offset` and `limit`, never as a scan's.
pub fn refused_start(tool: &str, offset: usize, limit: Option<usize>, failed: Finished) -> Answer {
    answer::from_walk(walk_kind_for(Some(tool), offset, limit), failed)
}

/// The walk's answer, with the job it ran as beside it.
pub fn with_id(mut told: Answer, doc: &Value) -> Answer {
    if let (Some(body), Some(id)) = (
        told.body.as_object_mut(),
        doc.get("job_id").and_then(Value::as_str),
    ) {
        body.insert("job_id".into(), json!(id));
    }
    told
}

/// The whole list a finished job's answer is a page of, taken out of `told`
/// to be held (`pages.rs`), saying on every later page which job it is.
/// **A job that ended is never run again under its id** (`jobs::id`), so
/// what is held cannot go stale.
pub fn whole_of(told: &mut Answer, doc: &Value) -> Option<Whole> {
    let mut whole = told.whole.take()?;
    whole
        .about
        .insert("job_id".into(), doc.get("job_id")?.clone());
    Some(whole)
}

/// The page at `offset` of a finished job's list the server holds, as the
/// child that reads the job's file answers it: capped by the `limit` of the
/// call that started the job, and naming the job in a refusal too.
pub fn held(whole: &Whole, offset: usize) -> Answer {
    let mut told = answer::held(whole, offset, whole.limit, false);
    if let (Some(body), Some(id)) = (told.body.as_object_mut(), whole.about.get("job_id")) {
        body.entry("job_id").or_insert_with(|| id.clone());
    }
    told
}

/// Whether the job's walk is still to come or going on: queued or running.
pub fn going(doc: &Value) -> bool {
    matches!(
        doc.get("status").and_then(Value::as_str),
        Some("queued" | "running")
    )
}

/// Whether a lost job's walk was ever started, so that it may still hold
/// its lists: its document dates when that claim frees, and leaves it
/// null for a job whose walk never started (`jobs::Seen::claim_frees_at`).
fn walked(doc: &Value) -> bool {
    doc.get("claim_frees_at").is_some_and(|at| !at.is_null())
}

/// What a lost job's failure says, the same for `snob_job` and a task
/// (`tasks::detailed`): **a job whose walk never started read nothing and
/// holds nothing**, and is not told as a walk that will continue.
pub fn lost_message(doc: &Value) -> &'static str {
    if walked(doc) {
        "the job's walk stopped without ending (the machine slept or signed out, or the \
         client that started it closed and took it along); what it read is stored, and the \
         next walk of the list continues from it"
    } else {
        "the job's walk never started (its supervisor did not come in time: the machine slept \
         or was busy, or the client that started it closed and took it along); nothing was \
         read, and its lists can be walked again at once"
    }
}

/// A job that has not ended, or one whose walk never ran: how it stands, and a
/// sentence on what to do next.
pub fn standing(doc: &Value, cancel: bool) -> (Answer, String) {
    let status = doc.get("status").and_then(Value::as_str).unwrap_or("lost");
    let going = going(doc);
    let id = doc
        .get("job_id")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let field = |key: &str| doc.get(key).cloned().unwrap_or(Value::Null);
    let mut body = json!({
        "status": status,
        "done": !going,
        "job_id": id,
        "command": field("command"),
        "account": field("account"),
        "created_at": field("created_at"),
        "stop_asked": field("stop_asked"),
        "progress": field("progress"),
        "eta_seconds": field("eta_seconds"),
        "detached": field("detached"),
        "started_by": field("started_by"),
    });
    if let Some(reused) = doc.get("reused") {
        body["reused"] = reused.clone();
    }
    if going {
        body["poll_with"] = json!("snob_job");
        body["poll_after_seconds"] = json!(poll_after(doc));
        body["wait_seconds_max"] = json!(crate::tools::MOST_WAIT_SECONDS);
    }

    // Lost: its supervisor went away with the walk unfinished, or before it
    // started it. A failure, with the moment the list it held is free again.
    if status == "lost" {
        let body = json!({
            "exit": "error",
            "job_id": id,
            "error": {
                "code": "job_lost",
                "message": lost_message(doc),
                "claim_frees_at": field("claim_frees_at"),
            },
        });
        let said = if walked(doc) {
            "The job is lost. The list it walked can be read again once its claim frees \
             (claim_frees_at); a snob_list or snob_scan call before then is refused as \
             walked_elsewhere."
        } else {
            "The job is lost before its walk started. Nothing was read and its lists are free: \
             a snob_list or snob_scan call starts a new walk now."
        }
        .to_string();
        return (
            Answer {
                failed: true,
                body: answer::cleaned(body),
                whole: None,
                pictures: Vec::new(),
            },
            said,
        );
    }

    // A job on its way out is never told as one that goes on, whoever
    // asked it to stop.
    let stopping = doc.get("stop_asked") == Some(&Value::Bool(true));
    let said = if going && (cancel || stopping) {
        format!(
            "Job {id} was asked to stop and is stopping; what it read is kept. snob_job tells \
             when it has stopped."
        )
    } else if cancel {
        if stopping {
            format!(
                "Job {id} has stopped ({status}); what it read is kept, and the next walk of \
                 the list continues from it. snob_job with its job_id gives what it read."
            )
        } else {
            format!(
                "Job {id} had already ended ({status}); snob_job with its job_id gives its result."
            )
        }
    } else if going {
        let left = doc
            .get("eta_seconds")
            .and_then(|eta| Some((eta.get("least")?.as_u64()?, eta.get("most")?.as_u64()?)))
            .map(|(least, most)| {
                format!(", with {} left", crate::sentences::time_left(least, most))
            })
            .unwrap_or_default();
        let mut said = format!(
            "The walk goes on as job {id}{left}. Leave it and come back: do not start the walk \
             again, and do something else meanwhile. In about {after} s, call snob_job with \
             \"job_id\": \"{id}\" to hear how it is going; with wait_seconds, up to {most}, it \
             waits that long for the walk to end, and once it has ended it answers with its \
             result, which is kept for a day. In a later conversation, snob_jobs lists it. \
             snob_job_cancel stops it and keeps what it read. The same call made again is \
             answered with this job; another walk of this account is refused while it runs.",
            after = poll_after(doc),
            most = crate::tools::MOST_WAIT_SECONDS,
        );
        if doc.get("detached").and_then(Value::as_str)
            == Some(crate::jobs::Detached::InClientJob.as_str())
        {
            said.push_str(
                " Closing this client ends the walk: the client keeps the processes it starts \
                 together, and this one could not leave them.",
            );
        }
        said
    } else {
        format!("Job {id} has ended ({status}).")
    };
    (
        Answer {
            failed: false,
            body: answer::cleaned(body),
            whole: None,
            pictures: Vec::new(),
        },
        snob_core::model::printable(&said),
    )
}

/// How many seconds to leave a running job before asking about it again:
/// the poll interval a task of it would give (`tasks::poll_interval`).
fn poll_after(doc: &Value) -> u64 {
    crate::tasks::poll_interval(doc).as_secs()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A job's document as `__job start` and `__job show` print it.
    fn doc(status: &str, finished: Value) -> Value {
        json!({
            "job_id": "j0000000000000000000000000",
            "status": status,
            "command": "followers",
            "account": "someone",
            "tool": "snob_list",
            "arguments": {"list": "followers", "account": "someone"},
            "stop_asked": false,
            "progress": {"event": "page", "accounts": 24, "of": 300},
            "eta_seconds": {"least": 100, "most": 400},
            "detached": "left_job",
            "finished": finished,
        })
    }

    fn child(code: ExitCode, json: Option<Value>) -> Finished {
        Finished {
            code,
            json,
            text: String::new(),
            error: None,
            said: String::new(),
            served: Vec::new(),
        }
    }

    #[test]
    fn only_a_document_with_a_job_id_from_a_child_that_worked_is_a_jobs() {
        let one = doc("running", Value::Null);
        assert!(document(child(ExitCode::Ok, Some(one.clone()))).is_ok());
        for refused in [
            child(ExitCode::Error, Some(one)),
            child(ExitCode::Ok, Some(json!({"jobs": []}))),
            child(ExitCode::Ok, Some(json!([1, 2]))),
            child(ExitCode::NoSession, None),
        ] {
            let code = refused.code;
            let back = document(refused).unwrap_err();
            assert_eq!(back.code, code, "handed back as it was");
        }
    }

    #[test]
    fn a_finished_walk_is_read_as_a_calls_child_is() {
        let walked = finished_of(&doc(
            "succeeded",
            json!({"exit": "ok", "exit_number": 0, "output": [{"username": "a"}],
                   "error": null, "said": ""}),
        ))
        .unwrap();
        assert_eq!(walked.code, ExitCode::Ok);
        assert_eq!(walked.json, Some(json!([{"username": "a"}])));
        assert!(!result_gone(&walked));

        let throttled = finished_of(&doc(
            "failed",
            json!({"exit": "rate_limited", "exit_number": 5, "output": null,
                   "error": {"error": {"code": "rate_limited"}}, "said": "slow down"}),
        ))
        .unwrap();
        assert_eq!(throttled.code, ExitCode::RateLimited);
        assert_eq!(throttled.error.unwrap()["error"]["code"], "rate_limited");
        assert_eq!(throttled.said, "slow down");

        // Killed past its grace once asked to stop: stopped, not a crash.
        let killed = finished_of(&doc(
            "canceled",
            json!({"exit": "error", "exit_number": null, "output": null}),
        ))
        .unwrap();
        assert_eq!(killed.code, ExitCode::Interrupted);

        // Swept a day after: nothing to hand back, and said so.
        let swept = finished_of(&doc(
            "succeeded",
            json!({"exit": "ok", "exit_number": 0, "output": null}),
        ))
        .unwrap();
        assert!(result_gone(&swept));

        assert!(finished_of(&doc("running", Value::Null)).is_none());
    }

    #[test]
    fn a_finished_job_answers_as_the_call_that_started_it_would_have() {
        let accounts: Vec<Value> = (0..450)
            .map(|n| json!({"pk": n, "username": format!("user{n}")}))
            .collect();
        let doc = doc(
            "succeeded",
            json!({"exit": "ok", "exit_number": 0, "output": accounts, "said": ""}),
        );
        let kind = walk_kind_of(&doc, 200);
        let told = with_id(answer::from_walk(kind, finished_of(&doc).unwrap()), &doc);
        assert!(!told.failed);
        assert_eq!(told.body["count"], 450);
        assert_eq!(told.body["offset"], 200);
        assert_eq!(told.body["items"][0]["username"], "user200");
        assert_eq!(told.body["job_id"], "j0000000000000000000000000");

        // A record no call made is still read as a list.
        let bare = json!({"job_id": "j1", "finished": {"exit_number": 0, "output": [1]}});
        let kind = walk_kind_of(&bare, 0);
        assert_eq!(
            answer::from_walk(kind, finished_of(&bare).unwrap()).body["count"],
            1
        );
    }

    /// A start that failed with what it read is answered as the call that
    /// made it: a list's partial page under the call's limit, a scan's
    /// document bounded as a scan's is.
    #[test]
    fn a_failed_start_is_read_as_the_walk_of_the_call_that_made_it() {
        let accounts: Vec<Value> = (0..5)
            .map(|n| json!({"pk": n, "username": format!("user{n}")}))
            .collect();
        let failed = |json: Value| Finished {
            error: Some(json!({"error": {"code": "error", "message": "x"}})),
            ..child(ExitCode::Error, Some(json))
        };
        let list = refused_start("snob_list", 0, Some(2), failed(json!(accounts)));
        assert!(list.failed);
        let partial = &list.body["error"]["partial"];
        assert_eq!(partial["count"], 2, "{partial}");
        assert_eq!(partial["items"].as_array().map(Vec::len), Some(2));

        let people: Vec<Value> = (0..300)
            .map(|n| json!({"pk": n, "username": format!("user{n}")}))
            .collect();
        let scan = refused_start(
            "snob_scan",
            0,
            None,
            failed(json!({"followed_by": {"count": 300, "accounts": people}})),
        );
        let partial = &scan.body["error"]["partial"];
        assert!(partial["followed_by"]["cut"].is_string(), "{partial}");
    }

    #[test]
    fn a_running_job_says_how_it_stands_and_how_to_ask_again() {
        let (told, said) = standing(&doc("running", Value::Null), false);
        assert!(!told.failed);
        assert_eq!(told.body["status"], "running");
        assert_eq!(told.body["done"], false);
        assert_eq!(told.body["poll_with"], "snob_job");
        assert_eq!(told.body["poll_after_seconds"], 10);
        assert_eq!(told.body["wait_seconds_max"], 50);
        assert_eq!(told.body["eta_seconds"]["most"], 400);
        assert!(said.contains("snob_job with \"job_id\": \"j0000"), "{said}");
        assert!(said.contains("Leave it and come back"), "{said}");
        assert!(said.contains("In about 10 s"), "{said}");
        assert!(said.contains("with about 2 to 7 minutes left"), "{said}");
        assert!(!said.contains("Closing this client"), "{said}");

        let mut held = doc("running", Value::Null);
        held["detached"] = json!("in_client_job");
        let (_, said) = standing(&held, false);
        assert!(said.contains("Closing this client ends the walk"), "{said}");

        let mut walked = doc("lost", Value::Null);
        walked["claim_frees_at"] = json!(1_800_000_600);
        let (lost, said) = standing(&walked, false);
        assert!(lost.failed);
        assert_eq!(lost.body["error"]["code"], "job_lost");
        assert_eq!(lost.body["error"]["claim_frees_at"], 1_800_000_600);
        assert!(said.contains("walked_elsewhere"), "{said}");

        // One whose walk never started holds nothing, and says so.
        let (never, said) = standing(&doc("lost", Value::Null), false);
        assert!(never.failed);
        assert_eq!(never.body["error"]["code"], "job_lost");
        let message = never.body["error"]["message"].as_str().unwrap();
        assert!(message.contains("never started"), "{message}");
        assert!(!message.contains("continues"), "{message}");
        assert!(!said.contains("walked_elsewhere"), "{said}");
    }

    /// The answer to a walk still going, as an agent reads it: a contract.
    #[test]
    fn a_running_job_serializes_to_the_contract_shape() {
        let mut running = doc("running", Value::Null);
        running["created_at"] = json!(1_800_000_000);
        running["started_by"] = json!("mcp");
        let (told, _) = standing(&running, false);
        insta::assert_snapshot!(serde_json::to_string_pretty(&told.body).unwrap());
    }

    /// An agent without tasks is told to come back when a task's client would
    /// be told to poll: one number, whatever the walk has left.
    #[test]
    fn a_job_is_polled_when_its_task_would_be() {
        for eta in [
            json!({"least": 3, "most": 9}),
            json!({"least": 100, "most": 400}),
            json!({"least": 3000, "most": 4000}),
            Value::Null,
        ] {
            let mut running = doc("running", Value::Null);
            running["eta_seconds"] = eta;
            let (told, _) = standing(&running, false);
            let task = crate::tasks::task(&running);
            assert_eq!(
                told.body["poll_after_seconds"].as_u64().map(|s| s * 1000),
                task.poll_interval_ms,
                "{running}"
            );
        }
    }

    #[test]
    fn a_cancel_says_whether_the_walk_has_stopped() {
        let mut asked = doc("running", Value::Null);
        asked["stop_asked"] = json!(true);
        let (told, said) = standing(&asked, true);
        assert_eq!(told.body["done"], false);
        assert!(said.contains("is stopping"), "{said}");

        asked["status"] = json!("canceled");
        let (told, said) = standing(&asked, true);
        assert_eq!(told.body["done"], true);
        assert!(told.body.get("poll_with").is_none());
        assert!(told.body.get("poll_after_seconds").is_none());
        assert!(told.body.get("wait_seconds_max").is_none());
        assert!(said.contains("has stopped (canceled)"), "{said}");

        let (_, said) = standing(&doc("succeeded", Value::Null), true);
        assert!(said.contains("had already ended (succeeded)"), "{said}");
    }

    /// A later page handed back from the held list is the page the job's
    /// file gives, a refusal past the end included, under the limit of the
    /// call that started the job.
    #[test]
    fn a_page_of_a_held_job_is_the_page_its_file_gives() {
        let accounts: Vec<Value> = (0..450)
            .map(|n| json!({"pk": n, "username": format!("user{n}"), "pfp_url": "https://x/y"}))
            .collect();
        for limit in [None, Some(300)] {
            let mut doc = doc(
                "succeeded",
                json!({"exit": "ok", "exit_number": 0, "output": accounts, "said": ""}),
            );
            if let Some(limit) = limit {
                doc["arguments"]["limit"] = json!(limit);
            }
            let from_the_file = |offset: usize| {
                with_id(
                    answer::from_walk(walk_kind_of(&doc, offset), finished_of(&doc).unwrap()),
                    &doc,
                )
            };
            let mut first = from_the_file(0);
            let whole = whole_of(&mut first, &doc).expect("held for its later pages");
            assert_eq!(whole.limit, limit);
            assert!(first.whole.is_none(), "taken out to be held");
            for offset in [200, 299, 300, 400, 449, 450, 9_999] {
                let told = held(&whole, offset);
                let read = from_the_file(offset);
                assert_eq!(told.body, read.body, "{offset} {limit:?}");
                assert_eq!(told.failed, read.failed, "{offset} {limit:?}");
                assert_eq!(told.body["job_id"], "j0000000000000000000000000");
            }
        }
    }

    /// Only a walk that ended with its list is held: one stopped or failed
    /// has no list to page through.
    #[test]
    fn a_walk_that_did_not_end_with_its_list_leaves_nothing_to_hold() {
        for (status, number) in [("stopped", 130), ("failed", 5)] {
            let doc = doc(
                status,
                json!({"exit_number": number, "output": null, "said": ""}),
            );
            let mut told = with_id(
                answer::from_walk(walk_kind_of(&doc, 0), finished_of(&doc).unwrap()),
                &doc,
            );
            assert!(told.failed, "{status}");
            assert!(whole_of(&mut told, &doc).is_none(), "{status}");
        }
    }
}
