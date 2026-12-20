use snob_engine::Engine;
use snob_engine::api::{Call, Document, Failure, UseCase, Who, Yes};

pub fn call(who: Who, progress: bool, yes: Option<Yes>) -> Call {
    Call {
        who,
        front: crate::front::front(progress),
        yes,
        by: crate::front::by(),
    }
}

pub async fn run<U: UseCase>(request: U::Request, yes: Option<Yes>) -> anyhow::Result<U::Out> {
    run_with::<U>(crate::front::who(), true, yes, request).await
}

pub async fn run_quiet<U: UseCase>(request: U::Request) -> anyhow::Result<U::Out> {
    run_with::<U>(crate::front::who(), false, None, request).await
}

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

        if !crate::ui::can_be_asked() {
            let refused = run::<Probe>(true, None).await.unwrap_err();
            assert_eq!(exit_code_for(&refused), Outcome::Interrupted, "{refused:#}");
        }
        let ran = run::<Probe>(true, Some(Yes::Person)).await.unwrap();
        assert_eq!(ran.by, None, "it ran");
    }
}
