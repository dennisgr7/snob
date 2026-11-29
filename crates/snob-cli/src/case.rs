//! How a command runs a use case of `snob_engine::api`: the call made from
//! this run's account and front, its failure kept as the command line's error
//! chain, and its document printed as `--json` prints it (`to_json`).

use snob_engine::api::{Call, Document, Failure, UseCase, Yes};

/// Runs `U` on this run's engine, as the account it acts as, with the bars
/// and the terminal's question, and `yes` when one was given ahead (`-y`).
pub async fn run<U: UseCase>(request: U::Request, yes: Option<Yes>) -> anyhow::Result<U::Out> {
    let call = Call {
        who: crate::front::who(),
        front: crate::front::front(true),
        yes,
        by: crate::front::by(),
    };
    crate::front::engine()
        .run::<U>(call, request)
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
    use snob_engine::api::{
        About, Ahead, AskAt, Before, By, Cx, Fronts, Question, Run, Sends, Spec, WhenHeld, Who,
    };
    use snob_engine::runtime::exit::{ExitCode, exit_code_for};
    use snob_engine::runtime::paths::AppPaths;
    use snob_engine::runtime::secrets::SecretStore;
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
            assert_eq!(
                exit_code_for(&refused),
                ExitCode::Interrupted,
                "{refused:#}"
            );
        }
        let ran = run::<Probe>(true, Some(Yes::Person)).await.unwrap();
        assert_eq!(ran.by, None, "it ran");
    }
}
