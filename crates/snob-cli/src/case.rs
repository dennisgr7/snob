//! How a command runs a use case of `snob_engine::api`: the call made from
//! this run's account and front, its failure kept as the command line's error
//! chain, and its document printed as `--json` prints it (`to_json`).

use snob_engine::Engine;
use snob_engine::api::{Call, Document, Failure, UseCase, Who, Yes};

/// Builds the [`Call`] for a use case from this run's caller and front.
pub fn call(who: Who, progress: bool, yes: Option<Yes>) -> Call {
    Call {
        who,
        front: crate::front::front(progress),
        yes,
        by: crate::front::by(),
    }
}

/// Runs `U` on this run's engine, as the account it acts as, with the bars
/// and the terminal's question, and `yes` when one was given ahead (`-y`).
pub async fn run<U: UseCase>(request: U::Request, yes: Option<Yes>) -> anyhow::Result<U::Out> {
    run_with::<U>(crate::front::who(), true, yes, request).await
}

/// Runs `U` on this run's engine, as the account it acts as, with no progress
/// bar and no advance yes.
pub async fn run_quiet<U: UseCase>(request: U::Request) -> anyhow::Result<U::Out> {
    run_with::<U>(crate::front::who(), false, None, request).await
}

/// Runs `U` on this run's engine with an explicit `who`, progress setting and
/// `yes`, turning its failure into the command line's error chain.
pub async fn run_with<U: UseCase>(
    who: Who,
    progress: bool,
    yes: Option<Yes>,
    request: U::Request,
) -> anyhow::Result<U::Out> {
    try_run_with::<U>(who, progress, yes, request)
        .await
        .map_err(Failure::into_error)
}

/// Runs `U` on this run's engine, keeping the structured [`Failure`] so a
/// command can reword a known reason (`ConsentRequired`, `Incomplete`).
pub async fn try_run_with<U: UseCase>(
    who: Who,
    progress: bool,
    yes: Option<Yes>,
    request: U::Request,
) -> Result<U::Out, Failure> {
    crate::front::engine()
        .run::<U>(call(who, progress, yes), request)
        .await
}

/// Runs `U` on an explicit `engine` (used by commands with testable entry
/// points such as `purge::run_on`).
pub async fn run_on<U: UseCase>(
    engine: &Engine,
    who: Who,
    progress: bool,
    yes: Option<Yes>,
    request: U::Request,
) -> anyhow::Result<U::Out> {
    engine
        .run::<U>(call(who, progress, yes), request)
        .await
        .map_err(Failure::into_error)
}

/// `out` as `--json` prints it, on standard output.
pub fn print_json(out: &impl Document) -> anyhow::Result<()> {
    crate::ui::say!("{}", serde_json::to_string_pretty(&out.to_json())?);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use snob_core::outcome::Outcome;
    use snob_engine::api::{
        About, Ahead, AskAt, Before, By, Cx, Fronts, Question, Run, Sends, Spec, WhenHeld, Who,
    };
    use snob_engine::foundations::exit::exit_code_for;
    use snob_engine::local::paths::AppPaths;
    use snob_engine::local::secrets::SecretStore;
    use snob_engine::{Engine, EngineConfig, Layout, Transport};

    /// Settles ahead with who it was called as and by, or, asked to, needs a
    /// yes before it runs.
    struct Probe;

    #[derive(Debug, PartialEq)]
    struct Seen {
        signed_in: bool,
        by: Option<By>,
    }

    impl Document for Seen {
        const NAME: &'static str = "seen";
        fn to_json(&self) -> serde_json::Value {
            json!({ "signed_in": self.signed_in, "agent": self.by == Some(By::Agent) })
        }
    }

    impl UseCase for Probe {
        const SPEC: Spec = Spec {
            name: "probe",
            sends: Sends::Nothing,
            held: WhenHeld::Answer,
            fronts: Fronts::ALL,
        };
        /// Whether it needs a yes.
        type Request = bool;
        type Out = Seen;
        fn ahead(before: &Before<'_>, asks: &bool) -> Result<Ahead<Seen>, Failure> {
            Ok(if *asks {
                Ahead::Ask {
                    question: Question {
                        text: "go on?".into(),
                        warning: None,
                        about: About::Walk,
                    },
                    at: AskAt::Now,
                }
            } else {
                Ahead::Settled(Seen {
                    signed_in: before.viewer().is_some(),
                    by: Some(before.by()),
                })
            })
        }
        fn run(cx: Cx, _: bool) -> Run<Seen> {
            let signed_in = cx.viewer().is_some();
            Box::pin(async move {
                Ok(Seen {
                    signed_in,
                    by: None,
                })
            })
        }
    }

    #[tokio::test]
    async fn a_use_case_runs_as_the_caller_the_run_was_given_with_its_yes() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(tmp.path());
        paths.ensure_dirs().unwrap();
        let secrets = SecretStore::new(paths.clone(), true)
            .with_service(&format!("snob-ig-test-cli-case-{}", std::process::id()));
        let opened = Engine::open(EngineConfig {
            transport: Transport::Nothing,
            layout: Layout::LeaveAsIs,
            ..EngineConfig::new(paths, secrets)
        })
        .await
        .unwrap();
        crate::front::set_engine(opened.engine);

        crate::front::set_caller(Who::Active, By::Agent);
        let seen = run::<Probe>(false, None).await.unwrap();
        assert_eq!(
            seen,
            Seen {
                signed_in: false,
                by: Some(By::Agent)
            }
        );
        assert_eq!(seen.to_json(), json!({ "signed_in": false, "agent": true }));
        crate::front::set_caller(Who::Active, By::Person);

        // With no terminal to ask at, no yes is refused with the command
        // line's exit; with one, it runs. Run at a terminal, it would ask.
        if !crate::ui::can_be_asked() {
            let refused = run::<Probe>(true, None).await.unwrap_err();
            assert_eq!(exit_code_for(&refused), Outcome::Interrupted, "{refused:#}");
        }
        let ran = run::<Probe>(true, Some(Yes::Person)).await.unwrap();
        assert_eq!(ran.by, None, "it ran");
    }
}
